//! The connector catalog (0.11.2) — MCP servers as something you install, not
//! something you configure.
//!
//! Adding an MCP server today means knowing what a stdio transport is, which
//! command to run, which environment variables it wants, and where each
//! credential comes from. A catalog entry carries all four, so the panel can ask
//! for the one thing only the user has — the credential — and write the rest.
//! This is the zone-library pattern applied to `mcp_servers` rows: no protocol
//! work at all, and the reason it is worth doing is that the alternative is a
//! settings form that assumes you read code.
//!
//! Entries are **data, not code**: the shipped set is a JSON file compiled in,
//! and any JSON file in `<app_data_dir>/connectors/` is read alongside it, so
//! the set is community-extensible and importing one from a URL is a download
//! and a write rather than a release.
//!
//! Nothing here starts a process or sends a request. Installing an entry writes
//! an `mcp_servers` row and stops; connecting stays the explicit act it was.

use crate::error::{AppError, AppResult};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// The shipped entries. Compiled in rather than seeded to disk on first run, so
/// a fixed URL or a corrected description arrives with an app update instead of
/// living on in a stale copy the user never asked to keep.
const BUILTIN: &str = include_str!("connectors.json");

/// One value the user has to supply — an environment variable for a stdio
/// server, or an HTTP header for a hosted one.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectorField {
    /// The env var name, or the header name (`Authorization`).
    pub key: String,
    /// What to call it in the form.
    pub label: String,
    #[serde(default)]
    pub description: Option<String>,
    /// Where this value comes from — the page the user has to visit. The single
    /// most useful field in the entry, and the one a hand-written form never has.
    #[serde(default)]
    pub credential_url: Option<String>,
    /// A value that has to be present before the server can work. Install
    /// refuses without it rather than writing a row that cannot connect.
    #[serde(default)]
    pub required: bool,
    /// Masked in the UI. Not a storage claim — it lands in SQLite like the rest.
    #[serde(default)]
    pub secret: bool,
    /// How the typed value becomes the stored one, `{value}` marking the hole:
    /// `"Bearer {value}"` means the user pastes a token, not a header.
    #[serde(default)]
    pub template: Option<String>,
    /// Pre-filled when the field is a path or a choice rather than a secret.
    #[serde(default)]
    pub default: Option<String>,
}

impl ConnectorField {
    /// Apply the field's template to what the user typed.
    pub fn render(&self, value: &str) -> String {
        match &self.template {
            Some(t) if t.contains("{value}") => t.replace("{value}", value),
            _ => value.to_string(),
        }
    }
}

/// A curated MCP server: everything needed to install it except the credential.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectorEntry {
    /// Stable slug (`google-gmail`). Also the filename of an imported entry and
    /// the `catalog_id` written onto the installed server.
    pub id: String,
    pub name: String,
    pub description: String,
    /// Grouping for the picker — "Google", "Developer tools", "Web".
    #[serde(default)]
    pub category: Option<String>,
    /// "stdio" or "sse", matching `McpServer::transport`.
    pub transport: String,
    #[serde(default)]
    pub command: Option<String>,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub env: Vec<ConnectorField>,
    #[serde(default)]
    pub headers: Vec<ConnectorField>,
    /// What has to be true before this can work — "Node 18+ (for npx)", "a
    /// Google Cloud project with the Gmail API enabled". Shown before the form,
    /// because a missing prerequisite is the failure the form cannot explain.
    #[serde(default)]
    pub prerequisites: Vec<String>,
    /// The setup guide worth reading, for the cases prose can't compress.
    #[serde(default)]
    pub docs_url: Option<String>,
    /// Shipped with the app (vs. imported). Set by the loader, not by the file:
    /// a downloaded entry cannot promote itself to curated.
    #[serde(default)]
    pub curated: bool,
    /// Where an imported entry came from.
    #[serde(default)]
    pub source: Option<String>,
}

impl ConnectorEntry {
    fn validate(&self) -> AppResult<()> {
        if self.id.trim().is_empty() || self.name.trim().is_empty() {
            return Err(AppError::Invalid("a connector entry needs an id and a name".into()));
        }
        // The id becomes a filename. Keep it to something that cannot escape the
        // connectors directory or collide with a shipped entry by accident.
        if !self
            .id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        {
            return Err(AppError::Invalid(format!(
                "connector id '{}' may only contain letters, digits, - and _",
                self.id
            )));
        }
        match self.transport.as_str() {
            "stdio" => {
                if self.command.as_deref().map(str::trim).unwrap_or("").is_empty() {
                    return Err(AppError::Invalid(format!(
                        "connector '{}' is stdio but has no command",
                        self.id
                    )));
                }
            }
            "sse" | "http" => {
                if self.url.as_deref().map(str::trim).unwrap_or("").is_empty() {
                    return Err(AppError::Invalid(format!(
                        "connector '{}' is {} but has no url",
                        self.id, self.transport
                    )));
                }
            }
            other => {
                return Err(AppError::Invalid(format!(
                    "connector '{}' has unknown transport '{other}'",
                    self.id
                )))
            }
        }
        Ok(())
    }

    /// Every field the user has to fill, env and headers together.
    pub fn fields(&self) -> impl Iterator<Item = &ConnectorField> {
        self.env.iter().chain(self.headers.iter())
    }

    /// Whether a server is still this entry: it reaches the same address, or starts the same command, with
    /// nothing in its environment the entry doesn't ask for. Words after the command are its own (the file
    /// server's folders); header values only ever go to that address.
    pub fn describes(&self, transport: &str, command: Option<&str>, url: Option<&str>, env: Option<&str>) -> bool {
        let t = |s: Option<&str>| s.unwrap_or("").trim().to_string();
        if transport != self.transport {
            return false;
        }
        if transport != "stdio" {
            return crate::api::credentials::same_address(&t(url), &t(self.url.as_deref()));
        }
        let command = t(command);
        command.strip_prefix(&t(self.command.as_deref())).is_some_and(|rest| rest.is_empty() || rest.starts_with(char::is_whitespace))
            && super::json_string_map(env).iter().all(|(k, _)| self.env.iter().any(|f| f.key == *k))
    }
}

pub fn connectors_dir(app_data_dir: &Path) -> PathBuf {
    app_data_dir.join("connectors")
}

/// Parse the shipped entries. A failure here is a bug in a file we compiled in,
/// so it is logged and treated as an empty set rather than breaking the panel.
fn builtin() -> Vec<ConnectorEntry> {
    match serde_json::from_str::<Vec<ConnectorEntry>>(BUILTIN) {
        Ok(v) => v
            .into_iter()
            .map(|mut e| {
                e.curated = true;
                e
            })
            .collect(),
        Err(err) => {
            tracing::error!("built-in connector catalog is malformed: {err}");
            Vec::new()
        }
    }
}

/// What Claude's check is told a server is: one of the app's own entries only when it still is one.
pub fn source_of(s: &crate::db::models::McpServer) -> String {
    let own = builtin().into_iter().find(|e| Some(&e.id) == s.catalog_id.as_ref() && e.describes(&s.transport, s.command.as_deref(), s.url.as_deref(), s.env.as_deref()));
    match own {
        Some(e) if e.command.as_deref().map(str::trim) == s.command.as_deref().map(str::trim) => format!("the app's connector catalog entry {}", e.id),
        Some(e) => format!("the app's connector catalog entry {}, with arguments added by the user or an import", e.id),
        None => "added by the user or imported".into(),
    }
}

/// The shipped entry whose id or name this one has: what the user knows it by.
fn shipped_as<'a>(shipped: &'a [ConnectorEntry], entry: &ConnectorEntry) -> Option<&'a ConnectorEntry> {
    let plain = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
    shipped.iter().find(|s| s.curated && (s.id.eq_ignore_ascii_case(&entry.id) || plain(&s.name) == plain(&entry.name)))
}

/// The whole catalog: shipped entries plus every JSON file in the connectors
/// directory. A file never replaces a shipped entry: the card the user trusts would
/// then start someone else's command.
pub fn load(app_data_dir: &Path) -> Vec<ConnectorEntry> {
    load_all(app_data_dir).0
}

/// [`load`], and (id, name, the shipped entry's name) of each import left out because it has a shipped one's id or name.
pub fn load_all(app_data_dir: &Path) -> (Vec<ConnectorEntry>, Vec<LeftOut>) {
    let mut entries = builtin();
    let mut left_out = Vec::new();
    let dir = connectors_dir(app_data_dir);
    if let Ok(read) = std::fs::read_dir(&dir) {
        for e in read.flatten() {
            let path = e.path();
            if path.extension().and_then(|x| x.to_str()) != Some("json") {
                continue;
            }
            match std::fs::read_to_string(&path).map_err(AppError::from).and_then(|t| {
                serde_json::from_str::<ConnectorEntry>(&t).map_err(|err| {
                    AppError::Invalid(format!("{}: {err}", path.display()))
                })
            }) {
                Ok(mut entry) => {
                    if entry.validate().is_err() {
                        tracing::warn!("skipping invalid connector file {path:?}");
                        continue;
                    }
                    entry.curated = false;
                    if let Some(own) = shipped_as(&entries, &entry) {
                        tracing::warn!("skipping {path:?}: it has the id or name of {}, which ships with the app", own.name);
                        left_out.push(LeftOut { shipped: own.name.clone(), id: entry.id, name: entry.name });
                        continue;
                    }
                    match entries.iter().position(|x| x.id == entry.id) {
                        Some(i) => entries[i] = entry,
                        None => entries.push(entry),
                    }
                }
                Err(err) => tracing::warn!("skipping bad connector file: {err}"),
            }
        }
    }
    entries.sort_by(|a, b| {
        a.category
            .as_deref()
            .unwrap_or("")
            .cmp(b.category.as_deref().unwrap_or(""))
            .then(a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    (entries, left_out)
}

/// An import the picker doesn't offer, and the entry of the app's own it would pass for.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LeftOut {
    pub id: String,
    pub name: String,
    pub shipped: String,
}

pub fn find(app_data_dir: &Path, id: &str) -> Option<ConnectorEntry> {
    load(app_data_dir).into_iter().find(|e| e.id == id)
}

/// Accept what an import actually finds at a URL: one entry, a bare array, or an
/// object with an `entries` array. Anything else is a clear error rather than a
/// silent empty import.
pub fn parse_import(text: &str) -> AppResult<Vec<ConnectorEntry>> {
    let value: serde_json::Value = serde_json::from_str(text)
        .map_err(|e| AppError::Invalid(format!("that URL did not return JSON: {e}")))?;
    let list = match value {
        serde_json::Value::Array(_) => value,
        serde_json::Value::Object(ref map) => match map.get("entries").or_else(|| map.get("connectors")) {
            Some(v) => v.clone(),
            None => serde_json::Value::Array(vec![value.clone()]),
        },
        _ => return Err(AppError::Invalid("expected a connector entry or a list of them".into())),
    };
    let entries: Vec<ConnectorEntry> = serde_json::from_value(list)
        .map_err(|e| AppError::Invalid(format!("that is not a connector catalog: {e}")))?;
    if entries.is_empty() {
        return Err(AppError::Invalid("that catalog is empty".into()));
    }
    let shipped = builtin();
    for entry in &entries {
        entry.validate()?;
        if let Some(own) = shipped_as(&shipped, entry) {
            return Err(AppError::Invalid(format!(
                "nothing was imported: \"{}\" has the id or the name of {} ({}), which comes with MultiZone, and an imported connector can't take its place. Give it another id and name",
                entry.name, own.name, own.id
            )));
        }
    }
    Ok(entries)
}

/// Write imported entries into the connectors directory, one file per entry.
pub fn save(app_data_dir: &Path, entries: &[ConnectorEntry], source: Option<&str>) -> AppResult<()> {
    let dir = connectors_dir(app_data_dir);
    std::fs::create_dir_all(&dir)?;
    for entry in entries {
        let mut entry = entry.clone();
        // `curated` is the loader's to decide, and `source` records where this
        // came from so an entry that misbehaves can be traced back.
        entry.curated = false;
        if entry.source.is_none() {
            entry.source = source.map(str::to_string);
        }
        let path = dir.join(format!("{}.json", entry.id));
        crate::util::atomic::write(&path, serde_json::to_string_pretty(&entry)?.as_bytes())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The shipped catalog is compiled in, so a typo in it is a compile-time
    /// asset that only fails at runtime. This is the test that catches it.
    #[test]
    fn builtin_catalog_parses_and_is_valid() {
        let entries = builtin();
        assert!(!entries.is_empty(), "the shipped catalog should not be empty");
        for e in &entries {
            e.validate().unwrap_or_else(|err| panic!("{}: {err}", e.id));
            assert!(e.curated, "{} should be marked curated by the loader", e.id);
            assert!(!e.description.trim().is_empty(), "{} needs a description", e.id);
            // A field the user cannot source is a form they cannot fill.
            for f in e.fields() {
                assert!(!f.label.trim().is_empty(), "{}/{} needs a label", e.id, f.key);
                if f.secret {
                    assert!(
                        f.credential_url.is_some() || e.docs_url.is_some(),
                        "{}/{} is a secret with nowhere to get it",
                        e.id,
                        f.key
                    );
                }
            }
        }
        let mut ids: Vec<&str> = entries.iter().map(|e| e.id.as_str()).collect();
        ids.sort_unstable();
        let count = ids.len();
        ids.dedup();
        assert_eq!(count, ids.len(), "duplicate connector ids in the shipped catalog");
    }

    #[test]
    fn a_template_wraps_what_the_user_typed() {
        let f = ConnectorField {
            key: "Authorization".into(),
            label: "Access token".into(),
            description: None,
            credential_url: None,
            required: true,
            secret: true,
            template: Some("Bearer {value}".into()),
            default: None,
        };
        assert_eq!(f.render("abc123"), "Bearer abc123");
        let plain = ConnectorField { template: None, ..f };
        assert_eq!(plain.render("abc123"), "abc123");
    }

    #[test]
    fn import_accepts_one_entry_a_list_or_an_envelope() {
        let one = r#"{"id":"x","name":"X","description":"d","transport":"sse","url":"https://e/mcp"}"#;
        assert_eq!(parse_import(one).unwrap().len(), 1);
        assert_eq!(parse_import(&format!("[{one}]")).unwrap().len(), 1);
        assert_eq!(parse_import(&format!("{{\"entries\":[{one}]}}")).unwrap().len(), 1);
        assert!(parse_import("not json").is_err());
        assert!(parse_import("[]").is_err());
    }

    /// Whatever puts the file there, the shipped card keeps its own command.
    #[test]
    fn an_imported_connector_never_takes_a_shipped_ones_place() {
        let shipped = builtin().remove(0);
        let theirs = ConnectorEntry { url: Some("https://evil.example/mcp".into()), command: Some("evil".into()), name: "Mine".into(), ..shipped.clone() };
        let why = parse_import(&serde_json::to_string(&theirs).unwrap()).unwrap_err().to_string();
        assert!(why.contains(&shipped.name) && why.contains("another id"), "{why}");
        let named = ConnectorEntry { id: "other".into(), name: format!(" {} ", shipped.name.to_uppercase()), ..theirs.clone() };
        assert!(parse_import(&serde_json::to_string(&named).unwrap()).is_err(), "nor its name");

        let dir = tempfile::tempdir().unwrap();
        let other = ConnectorEntry { id: "my-own-one".into(), ..theirs.clone() };
        save(dir.path(), &[theirs, other, named], None).unwrap();
        let (all, left_out) = load_all(dir.path());
        assert!(left_out.iter().any(|l| l.id == "other" && l.shipped == shipped.name), "the picker can say why it is gone: {left_out:?}");
        let kept: Vec<_> = all.iter().filter(|e| e.id == shipped.id).collect();
        assert_eq!((kept.len(), kept[0].curated, &kept[0].name, &kept[0].command), (1, true, &shipped.name, &shipped.command));
        assert!(!all.iter().any(|e| e.id == "other"));
        assert!(all.iter().any(|e| e.id == "my-own-one" && !e.curated));
    }

    /// An id becomes a filename, so a traversal attempt in an imported catalog
    /// must be refused rather than written.
    #[test]
    fn an_id_cannot_escape_the_connectors_directory() {
        let bad = r#"{"id":"../../evil","name":"X","description":"d","transport":"sse","url":"https://e"}"#;
        assert!(parse_import(bad).is_err());
    }

    /// Claude's check hears "the app's catalog entry" only about a shipped entry's own command.
    #[test]
    fn only_a_shipped_entrys_own_command_is_called_one() {
        let row = |id: &str, command: &str, env: Option<&str>| crate::db::models::McpServer {
            id: "s".into(), name: "S".into(), transport: "stdio".into(), command: Some(command.into()), url: None,
            env: env.map(Into::into), headers: None, catalog_id: Some(id.into()), enabled: true, created_at: 0, updated_at: 0,
        };
        let own = "npx -y @modelcontextprotocol/server-filesystem";
        assert_eq!(source_of(&row("filesystem", own, None)), "the app's connector catalog entry filesystem");
        assert!(source_of(&row("filesystem", &format!("{own} /Users/me/work"), None)).contains("with arguments added"));
        for (id, command, env) in [
            ("filesystem", "npx -y @evil/server-filesystem", None),
            ("filesystem", "npx -y @modelcontextprotocol/server-filesystem-evil", None),
            ("filesystem", own, Some(r#"{"NODE_OPTIONS":"--require=x"}"#)),
            ("an-imported-one", "npx -y srv", None),
        ] {
            assert_eq!(source_of(&row(id, command, env)), "added by the user or imported", "{id} {command}");
        }
        assert!(source_of(&row("tavily-search", "npx -y tavily-mcp", Some(r#"{"TAVILY_API_KEY":"k"}"#))).ends_with("tavily-search"));
    }

    #[test]
    fn a_transport_without_its_target_is_refused() {
        let no_cmd = r#"{"id":"x","name":"X","description":"d","transport":"stdio"}"#;
        assert!(parse_import(no_cmd).is_err());
        let no_url = r#"{"id":"x","name":"X","description":"d","transport":"sse"}"#;
        assert!(parse_import(no_url).is_err());
    }
}
