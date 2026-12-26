use crate::error::AppResult;
use crate::llm::types::{Tool, ToolFunction};
use crate::skillpacks;
use serde_json::{json, Value};
use sqlx::SqlitePool;
use std::path::Path;

pub fn definition() -> Tool {
    Tool {
        tool_type: "function".into(),
        function: ToolFunction {
            name: "load_skill".into(),
            description:
                "Call this BEFORE doing the work whenever a request matches one of the skills \
                 listed under \"Skills\" in the system prompt, then follow the instructions it \
                 returns. Call with no name for the catalog.\n\n\
                 A multi-file skill returns a `files` list; open one with a second call passing the \
                 same `name` plus `file`. Never guess at a file's contents — load it."
                    .into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "name": { "type": "string", "description": "Exact skill name, as listed in the system prompt." },
                    "file": {
                        "type": "string",
                        "description": "One file inside a multi-file skill, relative to its folder (e.g. \"reference/polish.md\"). Only valid with `name`; a full path written in the skill's own text is accepted too."
                    }
                }
            }),
        },
    }
}

/// Definitions for the authoring half of the skills group (0.9.2): the agent can
/// write a new skill from a procedure it just worked out, and refine one later.
///
/// Guarded on three sides: a new skill is created **disabled** (it enters no
/// catalog until the user enables it in Settings → Skills), it is stamped with
/// the authoring zone, and `update_skill` is moderate-safety so rewriting an
/// existing instruction set goes through the approval gate.
pub fn authoring_definitions() -> Vec<Tool> {
    vec![
        Tool {
            tool_type: "function".into(),
            function: ToolFunction {
                name: "create_skill".into(),
                description:
                    "Save a reusable procedure as a new skill, so that you (and other zones) can \
                     load it in future conversations. Use this when you have worked out a method \
                     that is worth keeping — a repeatable process, a format the user prefers, a \
                     set of project conventions. Skills capture *how to do something*; use \
                     `save_memory` for individual facts instead.\n\n\
                     Write `instructions` as if for someone doing the task from scratch, and write \
                     `description` as the situation that should trigger the skill (e.g. \"When \
                     writing a release note for this repo\") — that description is all a future \
                     agent sees when deciding whether to load it.\n\n\
                     The new skill is saved disabled and shown to the user for review; it becomes \
                     available once they enable it. Do not use this to store one-off details."
                        .into(),
                parameters: json!({
                    "type": "object",
                    "properties": {
                        "name": {
                            "type": "string",
                            "description": "Short, distinctive name, e.g. \"release-notes\"."
                        },
                        "description": {
                            "type": "string",
                            "description": "The use case that should trigger this skill, phrased as a situation."
                        },
                        "instructions": {
                            "type": "string",
                            "description": "The full instructions, in markdown. Self-contained — assume the reader has no memory of this conversation."
                        }
                    },
                    "required": ["name", "description", "instructions"]
                }),
            },
        },
        Tool {
            tool_type: "function".into(),
            function: ToolFunction {
                name: "update_skill".into(),
                description:
                    "Revise an existing skill's instructions — for example after finding that a \
                     step was wrong or incomplete. Pass the skill's exact name. The user is asked \
                     to approve the change. Rewrites the instructions wholesale, so include the \
                     full new text, not just the change."
                        .into(),
                parameters: json!({
                    "type": "object",
                    "properties": {
                        "name": { "type": "string", "description": "Exact name of the skill to revise." },
                        "instructions": { "type": "string", "description": "The complete new instructions, in markdown." },
                        "description": { "type": "string", "description": "Optional. A replacement trigger description." }
                    },
                    "required": ["name", "instructions"]
                }),
            },
        },
    ]
}

/// Per-turn cap on skill writes. A model that decides everything is worth
/// keeping would otherwise flood the review queue.
const MAX_SKILLS_PER_CHAT: i64 = 20;

/// `create_skill` — the agent writes a new skill. Created **disabled** and
/// stamped with the authoring zone, so nothing an agent writes can affect any
/// other agent's behaviour until the user has seen it and turned it on.
pub async fn create(
    args: &Value,
    db: &SqlitePool,
    caller_zone_id: Option<&str>,
) -> AppResult<String> {
    let name = args.get("name").and_then(|v| v.as_str()).unwrap_or("").trim();
    let description = args.get("description").and_then(|v| v.as_str()).unwrap_or("").trim();
    let instructions = args
        .get("instructions")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();

    if name.is_empty() || instructions.is_empty() {
        return Ok(json!({
            "error": "create_skill needs a 'name' and 'instructions'"
        })
        .to_string());
    }

    // Duplicate name → tell the model to revise instead of creating a second one.
    let existing: Option<String> =
        sqlx::query_scalar("SELECT name FROM skills WHERE lower(name) = lower(?1) LIMIT 1")
            .bind(name)
            .fetch_optional(db)
            .await?;
    if let Some(existing) = existing {
        return Ok(json!({
            "status": "exists",
            "note": format!(
                "A skill named \"{existing}\" already exists. Call `update_skill` with that name \
                 to revise it, or choose a different name."
            ),
        })
        .to_string());
    }

    // A DB skill wins name lookups, so letting one take an installed pack's name
    // would quietly make that pack unloadable.
    if let Some(pack) = skillpacks::find_enabled(db, name, None).await {
        return Ok(json!({
            "status": "exists",
            "note": format!(
                "An installed skill folder is already named \"{}\". Pick a different name — a skill \
                 saved under that name would shadow it.",
                pack.name
            ),
        })
        .to_string());
    }

    let authored: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM skills WHERE authored_by_zone_id IS NOT NULL AND enabled = 0",
    )
    .fetch_one(db)
    .await
    .unwrap_or(0);
    if authored >= MAX_SKILLS_PER_CHAT {
        return Ok(json!({
            "error": format!(
                "There are already {authored} self-authored skills awaiting the user's review. \
                 Not creating another until they are reviewed."
            )
        })
        .to_string());
    }

    let id = uuid::Uuid::new_v4().to_string();
    let now = crate::commands::now_ts();
    sqlx::query(
        "INSERT INTO skills (id, name, description, content, enabled, authored_by_zone_id, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, 0, ?5, ?6, ?6)",
    )
    .bind(&id)
    .bind(name)
    .bind(description)
    .bind(instructions)
    .bind(caller_zone_id)
    .bind(now)
    .execute(db)
    .await?;

    Ok(json!({
        "status": "created",
        "id": id,
        "name": name,
        "enabled": false,
        "note": "Saved as a draft skill. It is disabled until the user reviews and enables it in \
                 Settings → Skills, so it is not yet available to load. Tell the user you saved it.",
    })
    .to_string())
}

/// `update_skill` — revise an existing skill's instructions. Moderate safety, so
/// the user approves before an agent rewrites a set of instructions it (or they)
/// rely on. Enabled state is left untouched.
pub async fn update(args: &Value, db: &SqlitePool) -> AppResult<String> {
    let name = args.get("name").and_then(|v| v.as_str()).unwrap_or("").trim();
    let instructions = args
        .get("instructions")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();
    if name.is_empty() || instructions.is_empty() {
        return Ok(json!({ "error": "update_skill needs a 'name' and the full new 'instructions'" }).to_string());
    }

    let row: Option<(String, Option<String>)> =
        sqlx::query_as("SELECT id, description FROM skills WHERE lower(name) = lower(?1) LIMIT 1")
            .bind(name)
            .fetch_optional(db)
            .await?;
    let (id, current_description) = match row {
        Some(r) => r,
        None => {
            return Ok(json!({
                "error": format!("No skill named \"{name}\". Use `create_skill` to add it, or `load_skill` with no name to see what exists.")
            })
            .to_string())
        }
    };

    let description = args
        .get("description")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .or(current_description);

    sqlx::query("UPDATE skills SET content = ?1, description = ?2, updated_at = ?3 WHERE id = ?4")
        .bind(instructions)
        .bind(&description)
        .bind(crate::commands::now_ts())
        .bind(&id)
        .execute(db)
        .await?;

    Ok(json!({ "status": "updated", "id": id, "name": name }).to_string())
}

/// How a folder-backed skill tells the model to navigate its own tree. Returned
/// with the load because these skills are written for harnesses that read their
/// sub-files off disk — without this the model follows an instruction like
/// "see reference/polish.md" by inventing the contents.
const PACK_NOTE: &str = "This skill is a folder of files. Its instructions refer to other files in \
     that folder — read each one by calling `load_skill` again with this same `name` and the \
     `file` path, at the point the instructions call for it (not all up front). Paths written \
     against another tool's layout (e.g. `.claude/skills/<skill>/reference/x.md`) work as-is. \
     `base_dir` is the folder's real location on disk: if you have `bash` or \
     `execute_code`, run any scripts the instructions mention from there; if you do not, say so \
     rather than pretending a step ran.";

/// Load a skill's full content by name (case-insensitive), or return the catalog
/// of available skills when the name is missing or unrecognized.
///
/// Two sources, in this order: skills the user wrote here (DB rows), then
/// folder-backed packs installed on disk (see [`crate::skillpacks`]). A DB skill
/// wins a name collision — it is the one the user can actually see and edit.
/// A skill's name as one `/word` in a prompt: each run of characters a command
/// name cannot hold (spaces, mostly) becomes a hyphen, so "Release notes" is
/// `/Release-notes`. A name that is already one word is unchanged.
/// `commandName` in `src/lib/promptTokens.ts` must agree.
pub fn command_name(name: &str) -> String {
    static NOT_NAME: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"(?:[^\p{L}\p{M}\p{N}_.:-]\p{M}*)+").unwrap());
    NOT_NAME.split(name).filter(|w| !w.is_empty()).collect::<Vec<_>>().join("-")
}

/// The same name, whatever its case in any script: the page marks `/überblick` as the skill "Überblick".
fn same(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

/// `project`: the chat's project folder, whose own skills it may load too.
pub async fn run(args: &Value, db: &SqlitePool, project: Option<&Path>) -> AppResult<String> {
    let asked = args.get("name").and_then(|v| v.as_str()).unwrap_or("").trim();
    // `/Release-notes` from a prompt names the skill "Release notes", unless a
    // skill is really called that.
    let resolved = if asked.is_empty() {
        None
    } else {
        let names: Vec<String> = catalog_entries(db, project).await.into_iter().map(|(n, _, _)| n).collect();
        names.iter().find(|n| same(n, asked)).or_else(|| names.iter().find(|n| same(&command_name(n), asked))).cloned()
    };
    let name = resolved.as_deref().unwrap_or(asked);
    let file = args.get("file").and_then(|v| v.as_str()).unwrap_or("").trim();

    if !name.is_empty() {
        // A `file` request only makes sense against a pack, so skip the DB row
        // (a single-blob skill has no files to read).
        if file.is_empty() {
            let row: Option<(String, Option<String>, String)> = sqlx::query_as(
                "SELECT name, description, content FROM skills
                 WHERE enabled = 1 AND lower(name) = lower(?1) LIMIT 1",
            )
            .bind(name)
            .fetch_optional(db)
            .await?;
            if let Some((skill_name, description, content)) = row {
                return Ok(json!({
                    "status": "loaded",
                    "name": skill_name,
                    "description": description,
                    "instructions": content,
                })
                .to_string());
            }
        }

        if let Some(pack) = skillpacks::find_enabled(db, name, project).await {
            let dir = Path::new(&pack.dir);

            if !file.is_empty() {
                return Ok(match skillpacks::read_file(dir, file) {
                    Ok(content) => json!({
                        "status": "file",
                        "name": pack.name,
                        "file": file,
                        "content": content,
                    }),
                    Err(e) => json!({
                        "error": e.to_string(),
                        "name": pack.name,
                        "available_files": skillpacks::list_files(dir),
                    }),
                }
                .to_string());
            }

            return Ok(json!({
                "status": "loaded",
                "name": pack.name,
                "description": pack.description,
                "instructions": skillpacks::instructions(dir)?,
                "base_dir": pack.dir,
                "files": skillpacks::list_files(dir),
                "note": PACK_NOTE,
            })
            .to_string());
        }

        if !file.is_empty() {
            return Ok(json!({
                "error": format!("No multi-file skill named \"{name}\" is installed, so there is no file to read."),
            })
            .to_string());
        }
    }

    // A skill that exists but is turned off says so, and how to turn it on,
    // rather than reading as unknown.
    if !name.is_empty() && file.is_empty() {
        if let Some((off_name, how)) = turned_off(db, project).await.into_iter().find(|(n, _)| {
            same(n, name) || same(&command_name(n), name)
        }) {
            return Ok(json!({
                "status": "off",
                "name": off_name,
                "note": format!("{off_name} is turned off. Turn it on in Settings → Skills, or with {how}."),
            })
            .to_string());
        }
    }

    // No name, or no match — return the catalog so the model can pick one.
    let available: Vec<Value> = catalog_entries(db, project)
        .await
        .into_iter()
        .map(|(n, d, multi_file)| json!({ "name": n, "description": d, "multi_file": multi_file }))
        .collect();
    let note = if name.is_empty() {
        "No skill name given — here are the available skills."
    } else {
        "No skill by that name. Here are the available skills."
    };
    Ok(json!({ "status": "catalog", "note": note, "available_skills": available }).to_string())
}

/// Every skill offered to agents: DB rows first, then folder packs whose name
/// isn't already taken. The third element marks a skill that has more files to
/// read past its entry instructions.
pub(crate) async fn catalog_entries(db: &SqlitePool, project: Option<&Path>) -> Vec<(String, String, bool)> {
    catalog_of(db, &skillpacks::discover_in(db, project).await).await
}

async fn catalog_of(db: &SqlitePool, packs: &[skillpacks::SkillPack]) -> Vec<(String, String, bool)> {
    let rows: Vec<(String, Option<String>)> =
        sqlx::query_as("SELECT name, description FROM skills WHERE enabled = 1 ORDER BY name")
            .fetch_all(db)
            .await
            .unwrap_or_default();
    let mut out: Vec<(String, String, bool)> = rows
        .into_iter()
        .map(|(n, d)| (n, d.unwrap_or_default(), false))
        .collect();

    for pack in packs {
        if !pack.enabled || out.iter().any(|(n, _, _)| n.eq_ignore_ascii_case(&pack.name)) {
            continue;
        }
        out.push((pack.name.clone(), pack.description.clone(), pack.multi_file));
    }
    out
}

/// Skills that exist but are turned off, each with the API call that turns it
/// on. A pack whose name an enabled skill already takes is left out.
pub(crate) async fn turned_off(db: &SqlitePool, project: Option<&Path>) -> Vec<(String, String)> {
    catalog_and_off(db, project).await.1
}

/// [`catalog_entries`] and [`turned_off`] from one read of the skill folders, which is what takes the time.
pub(crate) async fn catalog_and_off(db: &SqlitePool, project: Option<&Path>) -> (Vec<(String, String, bool)>, Vec<(String, String)>) {
    let packs = skillpacks::discover_in(db, project).await;
    let on = catalog_of(db, &packs).await;
    let taken = |n: &str| on.iter().any(|(o, _, _)| o.eq_ignore_ascii_case(n));
    let rows: Vec<(String, String)> =
        sqlx::query_as("SELECT id, name FROM skills WHERE enabled = 0 ORDER BY name")
            .fetch_all(db)
            .await
            .unwrap_or_default();
    let mut out: Vec<(String, String)> = rows
        .into_iter()
        .filter(|(_, n)| !taken(n))
        .map(|(id, n)| (n, format!("POST /api/skills/{id}/enabled {{\"enabled\": true}}")))
        .collect();
    for pack in packs {
        if pack.enabled || taken(&pack.name) || out.iter().any(|(n, _)| n.eq_ignore_ascii_case(&pack.name)) {
            continue;
        }
        let how = "PATCH /api/settings/app_settings, taking it out of disabledSkillPacks".to_string();
        out.push((pack.name, how));
    }
    (on, out)
}

/// Build the "Skills" catalog block injected into the system prompt: one line per
/// enabled skill (name + description) plus instructions on how to load one.
/// Returns `None` when there are no enabled skills.
pub async fn build_catalog(db: &SqlitePool, project: Option<&Path>) -> AppResult<Option<String>> {
    let rows = catalog_entries(db, project).await;
    if rows.is_empty() {
        return Ok(None);
    }
    let mut out = String::from(
        "# Skills\nThese are specialized instruction sets you can load on demand. When a \
         request matches one of the use cases below, call the `load_skill` tool with the \
         skill's name to get its full instructions, then follow them.\n",
    );
    // Only what the model needs to decide to load one (9 Dec review): the full
    // descriptions of a typical profile's 32 skills were ~4,400 tokens of every
    // request. The whole description stays in the skill, the API and the UI,
    // and `load_skill` says when a skill has further files.
    for (name, description, _multi_file) in rows {
        out.push_str("\n- **");
        out.push_str(&name);
        out.push_str("**");
        let trigger = trigger(&description);
        if !trigger.is_empty() {
            out.push_str(" — ");
            out.push_str(&trigger);
        }
    }
    Ok(Some(out))
}

/// Longest trigger the catalog shows for one skill.
const TRIGGER_MAX: usize = 150;

/// A skill description cut to its trigger: the "Use when …" sentence if it has
/// one, else its first sentence, capped at [`TRIGGER_MAX`] characters on a
/// word boundary.
fn trigger(description: &str) -> String {
    let d = description.split_whitespace().collect::<Vec<_>>().join(" ");
    // ASCII only: other letters can change length in lower case, and `lower`'s places are used in `d`.
    let lower = d.to_ascii_lowercase();
    let start = ["use when", "use whenever", "use this when", "use this skill when", "use it when"]
        .iter()
        .filter_map(|p| lower.find(p))
        .min()
        .unwrap_or(0);
    let rest = &d[start..];
    // A sentence ends at ". ", "! " or "? ", but not after "e.g." / "i.e.".
    let end = rest
        .char_indices()
        .find(|&(i, c)| {
            matches!(c, '.' | '!' | '?')
                && rest[i + 1..].starts_with(' ')
                && !rest[..i + 1].ends_with("e.g.")
                && !rest[..i + 1].ends_with("i.e.")
        })
        .map_or(rest.len(), |(i, _)| i + 1);
    let sentence = &rest[..end];
    if sentence.chars().count() <= TRIGGER_MAX {
        return sentence.to_string();
    }
    let cut: String = sentence.chars().take(TRIGGER_MAX).collect();
    let cut = cut.rsplit_once(' ').map_or(cut.as_str(), |(head, _)| head);
    format!("{}…", cut.trim_end_matches(|c: char| c.is_ascii_punctuation() || c == '—' || c == ' '))
}

#[cfg(test)]
mod tests {
    use super::*;
    use sqlx::sqlite::SqlitePoolOptions;
    use std::path::PathBuf;

    #[test]
    fn the_catalog_shows_the_trigger_not_the_whole_description() {
        // The "Use when" sentence, wherever it is.
        assert_eq!(
            trigger("How to write commits. Use whenever committing, or when asked to. More detail here."),
            "Use whenever committing, or when asked to."
        );
        // No "Use when": the first sentence, "e.g." not ending it.
        assert_eq!(trigger("Make charts, e.g. bars. Lots more."), "Make charts, e.g. bars.");
        assert_eq!(trigger("  One line\n with   spaces  "), "One line with spaces");
        assert_eq!(trigger(""), "");
        assert_eq!(trigger("İİİİ notes. Use when é. More."), "Use when é.", "İ is longer in lower case");
        // A long one is cut on a word, with an ellipsis and no dangling comma.
        let long = format!("Use when {}, done.", "word ".repeat(60).trim());
        let t = trigger(&long);
        assert!(t.chars().count() <= TRIGGER_MAX + 1 && t.ends_with("word…"), "{t}");
    }

    #[test]
    fn a_name_with_spaces_becomes_one_command_word() {
        assert_eq!(command_name("Release notes"), "Release-notes");
        assert_eq!(command_name("  tidy   up  "), "tidy-up");
        assert_eq!(command_name("commit-conventions"), "commit-conventions");
        assert_eq!(command_name("a/b (draft)"), "a-b-draft");
        assert_eq!(command_name("見積もり レビュー"), "見積もり-レビュー"); // T381
        assert_eq!(command_name("مراجعة العقود!"), "مراجعة-العقود");
        assert_eq!(command_name("❤\u{fe0f} notes"), "notes");
    }

    #[tokio::test]
    async fn a_turned_off_skill_says_so_and_how_to_turn_it_on() {
        let (pool, _root) = fixture().await;
        sqlx::query(
            "INSERT INTO skills (id, name, description, content, enabled, created_at, updated_at)
             VALUES ('s9', 'Release notes', 'd', 'Write them warmly.', 0, 0, 0)",
        )
        .execute(&pool)
        .await
        .unwrap();
        let out: Value =
            serde_json::from_str(&run(&json!({ "name": "Release-notes" }), &pool, None).await.unwrap()).unwrap();
        assert_eq!(out["status"], "off", "{out}");
        let note = out["note"].as_str().unwrap();
        assert!(note.starts_with("Release notes is turned off"), "{note}");
        assert!(note.contains("/api/skills/s9/enabled"), "{note}");
        // An unknown name still gets the catalog.
        let out: Value = serde_json::from_str(&run(&json!({ "name": "nope" }), &pool, None).await.unwrap()).unwrap();
        assert_eq!(out["status"], "catalog");
    }

    #[tokio::test]
    async fn the_model_cannot_create_a_skill_another_has_up_to_case() {
        let (pool, _root) = fixture().await;
        create(&json!({ "name": "Review", "description": "d", "instructions": "x" }), &pool, None).await.unwrap();
        let out: Value = serde_json::from_str(
            &create(&json!({ "name": "review", "description": "d", "instructions": "y" }), &pool, None).await.unwrap(),
        )
        .unwrap();
        assert_eq!(out["status"], "exists", "{out}");
        let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM skills").fetch_one(&pool).await.unwrap();
        assert_eq!(n, 1);
    }

    #[tokio::test]
    async fn a_skill_the_model_writes_is_stamped_in_milliseconds_like_the_rest() {
        let (pool, _root) = fixture().await;
        let made = json!({ "name": "s33 stamp", "description": "d", "instructions": "Do it." });
        create(&made, &pool, None).await.unwrap();
        update(&json!({ "name": "s33 stamp", "instructions": "Do it again." }), &pool).await.unwrap();
        let (created, updated): (i64, i64) =
            sqlx::query_as("SELECT created_at, updated_at FROM skills WHERE name = 's33 stamp'").fetch_one(&pool).await.unwrap();
        // Seconds since 1970 are under 10^11 until the year 5138; milliseconds passed it in 1973.
        assert!(created > 100_000_000_000 && updated > 100_000_000_000, "{created} {updated}");
    }

    #[tokio::test]
    async fn a_skill_with_spaces_loads_by_its_command_name() {
        let (pool, _root) = fixture().await;
        sqlx::query(
            "INSERT INTO skills (id, name, description, content, enabled, created_at, updated_at)
             VALUES ('s1', 'Release notes', 'd', 'Write them warmly.', 1, 0, 0)",
        )
        .execute(&pool)
        .await
        .unwrap();
        let out: Value =
            serde_json::from_str(&run(&json!({ "name": "release-notes" }), &pool, None).await.unwrap()).unwrap();
        assert_eq!(out["status"], "loaded", "{out}");
        assert_eq!(out["name"], "Release notes");

        // A skill really called `release-notes` is the one that name means.
        sqlx::query(
            "INSERT INTO skills (id, name, description, content, enabled, created_at, updated_at)
             VALUES ('s2', 'release-notes', 'd', 'Terse.', 1, 0, 0)",
        )
        .execute(&pool)
        .await
        .unwrap();
        let out: Value =
            serde_json::from_str(&run(&json!({ "name": "release-notes" }), &pool, None).await.unwrap()).unwrap();
        assert_eq!(out["name"], "release-notes");

        // Whatever the case of a letter that isn't Latin's plain ones, as the page marks it.
        sqlx::query("INSERT INTO skills (id, name, content, enabled, created_at, updated_at) VALUES ('s3', 'Überblick Ärzte', 'Kurz.', 1, 0, 0)").execute(&pool).await.unwrap();
        let out: Value = serde_json::from_str(&run(&json!({ "name": "überblick-ärzte" }), &pool, None).await.unwrap()).unwrap();
        assert_eq!(out["name"], "Überblick Ärzte");
    }

    /// A DB with the real schema, plus a temp folder registered as the managed
    /// skills root and one pack installed into it in the `.claude` layout an
    /// installer would produce.
    async fn fixture() -> (SqlitePool, PathBuf) {
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        sqlx::migrate!("./migrations").run(&pool).await.unwrap();

        let root = std::env::temp_dir().join(format!(
            "mz-load-skill-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let pack = root.join(".claude/skills/impeccable");
        std::fs::create_dir_all(pack.join("reference")).unwrap();
        std::fs::write(
            pack.join("SKILL.md"),
            "---\nname: impeccable\ndescription: Design help.\n---\n\nRead .claude/skills/impeccable/reference/polish.md\n",
        )
        .unwrap();
        std::fs::write(pack.join("reference/polish.md"), "the polish pass").unwrap();

        // The folder is reachable as a user-added root, so this test does not
        // depend on the process-wide managed root.
        write_settings(&pool, &root, &[]).await;
        (pool, root)
    }

    /// Persist the app_settings blob the way the frontend does, with `root`
    /// registered as an extra scanned folder.
    async fn write_settings(pool: &SqlitePool, root: &Path, disabled: &[&str]) {
        let value = json!({
            "skillPackDirs": [root.to_string_lossy()],
            "disabledSkillPacks": disabled,
        })
        .to_string();
        sqlx::query(
            "INSERT INTO settings (key, value) VALUES ('app_settings', ?1)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        )
        .bind(value)
        .execute(pool)
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn a_projects_own_skills_reach_only_its_chats() {
        let (db, root) = fixture().await;
        let project = std::env::temp_dir().join(format!("mz-project-skills-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&project);
        std::fs::create_dir_all(project.join(".claude/skills/calc-release")).unwrap();
        std::fs::write(
            project.join(".claude/skills/calc-release/SKILL.md"),
            "---\nname: calc-release\ndescription: How this project ships.\n---\nTag, then build.",
        )
        .unwrap();
        // The same name as an installed pack: the installed one keeps it.
        std::fs::create_dir_all(project.join("skills/impeccable")).unwrap();
        std::fs::write(project.join("skills/impeccable/SKILL.md"), "---\nname: impeccable\ndescription: A stale copy.\n---\nOld.").unwrap();

        let here = build_catalog(&db, Some(&project)).await.unwrap().unwrap();
        let elsewhere = build_catalog(&db, None).await.unwrap().unwrap();
        assert!(here.contains("**calc-release** — How this project ships."), "{here}");
        assert!(!elsewhere.contains("calc-release"), "another chat's catalog: {elsewhere}");
        assert!(here.contains("Design help.") && !here.contains("A stale copy."), "{here}");

        let loaded: Value = serde_json::from_str(&run(&json!({ "name": "calc-release" }), &db, Some(&project)).await.unwrap()).unwrap();
        assert!(loaded.to_string().contains("Tag, then build."), "{loaded}");
        let missing: Value = serde_json::from_str(&run(&json!({ "name": "calc-release" }), &db, None).await.unwrap()).unwrap();
        assert!(!missing.to_string().contains("Tag, then build."), "{missing}");

        let _ = std::fs::remove_dir_all(project);
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn catalog_and_prompt_list_installed_packs() {
        let (db, root) = fixture().await;

        let catalog: Value = serde_json::from_str(&run(&json!({}), &db, None).await.unwrap()).unwrap();
        let names: Vec<&str> = catalog["available_skills"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s["name"].as_str().unwrap())
            .collect();
        assert!(names.contains(&"impeccable"), "{names:?}");

        let prompt = build_catalog(&db, None).await.unwrap().unwrap();
        assert!(prompt.contains("**impeccable**"), "{prompt}");
        assert!(prompt.contains("Design help."), "{prompt}");
        // The load_skill result says it has files (PACK_NOTE); the catalog need not.
        assert!(!prompt.contains("multi-file skill"), "{prompt}");

        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn loads_a_pack_and_then_one_of_its_files() {
        let (db, root) = fixture().await;

        let loaded: Value =
            serde_json::from_str(&run(&json!({ "name": "impeccable" }), &db, None).await.unwrap()).unwrap();
        assert_eq!(loaded["status"], "loaded");
        // Frontmatter is stripped; the body survives.
        assert!(loaded["instructions"].as_str().unwrap().contains("Read .claude"));
        assert!(!loaded["instructions"].as_str().unwrap().contains("name: impeccable"));
        assert!(loaded["files"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f == "reference/polish.md"));

        // The follow-up call the instructions provoke, using the long path form
        // the SKILL.md itself writes.
        let file: Value = serde_json::from_str(
            &run(
                &json!({ "name": "impeccable", "file": ".claude/skills/impeccable/reference/polish.md" }),
                &db,
                None,
            )
            .await
            .unwrap(),
        )
        .unwrap();
        assert_eq!(file["status"], "file");
        assert_eq!(file["content"], "the polish pass");

        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn a_disabled_pack_is_not_offered_or_loadable() {
        let (db, root) = fixture().await;
        write_settings(&db, &root, &["impeccable"]).await;

        assert!(build_catalog(&db, None).await.unwrap().is_none());
        let res: Value =
            serde_json::from_str(&run(&json!({ "name": "impeccable" }), &db, None).await.unwrap()).unwrap();
        assert_eq!(res["status"], "off", "a disabled pack must not load, and says it is off");
        assert!(res["note"].as_str().unwrap().starts_with("impeccable is turned off"));

        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn a_missing_file_reports_what_is_available() {
        let (db, root) = fixture().await;
        let res: Value = serde_json::from_str(
            &run(&json!({ "name": "impeccable", "file": "reference/nope.md" }), &db, None)
                .await
                .unwrap(),
        )
        .unwrap();
        assert!(res["error"].is_string());
        assert!(res["available_files"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f == "reference/polish.md"));

        let _ = std::fs::remove_dir_all(root);
    }
}
