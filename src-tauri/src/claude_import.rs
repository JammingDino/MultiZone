//! What is already set up for Claude Code on this machine (0.20.0), read so it
//! can be brought over rather than set up twice: its sub-agents
//! (`~/.claude/agents/*.md`) as zones, and its MCP servers (`~/.claude.json`,
//! user scope and every project's) as MCP entries. Each MultiZone project's
//! own folder is read too, as Claude Code reads it there: `.mcp.json` and
//! `.claude/agents/*.md`, labelled with the project's name.
//!
//! Only reads. The Settings dialog shows what was found and the user picks what
//! to import; the writes go through the ordinary zone and MCP commands.

use crate::error::AppResult;
use serde::Serialize;
use serde_json::Value;
use std::path::Path;

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ImportAgent {
    pub name: String,
    pub description: String,
    pub prompt: String,
    /// MultiZone tool ids the agent's Claude Code tools map to.
    pub tools: Vec<String>,
    /// Only reading tools were listed — import as a read-only zone.
    pub read_only: bool,
    /// Claude Code's model alias or id (`sonnet`, `opus`, `inherit`, …), or "".
    pub model: String,
    pub path: String,
    /// The MultiZone project whose folder it was found in; `None` for the home folder's.
    pub project: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ImportMcp {
    pub name: String,
    /// `stdio`, `http` or `sse`.
    pub transport: String,
    /// The command line, quoted where a part has spaces, as `shell_split` reads it.
    pub command: Option<String>,
    pub url: Option<String>,
    /// JSON objects, or null. May hold credentials — the dialog shows only keys.
    pub env: Option<String>,
    pub headers: Option<String>,
    /// "user", the project directory `~/.claude.json` configures it for, or
    /// the name of the MultiZone project whose `.mcp.json` it is in.
    pub scope: String,
    /// The MultiZone project whose folder it was found in; `None` for what the home folder's file sets up.
    pub project: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClaudeCodeSetup {
    pub agents: Vec<ImportAgent>,
    pub mcp_servers: Vec<ImportMcp>,
}

#[tauri::command(root = "crate")]
pub async fn scan_claude_code(state: tauri::State<'_, crate::state::AppState>) -> AppResult<ClaudeCodeSetup> {
    scan_for(&state.db).await
}

/// What `scan` finds in this machine's home folder and every project's directory.
pub async fn scan_for(db: &sqlx::SqlitePool) -> AppResult<ClaudeCodeSetup> {
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"));
    let projects: Vec<(String, std::path::PathBuf)> =
        sqlx::query_as::<_, (String, String)>("SELECT name, directory FROM projects WHERE directory IS NOT NULL AND directory != ''")
            .fetch_all(db)
            .await?
            .into_iter()
            .map(|(n, d)| (n, d.into()))
            .collect();
    let empty = || ClaudeCodeSetup { agents: vec![], mcp_servers: vec![] };
    Ok(tokio::task::spawn_blocking(move || match home {
        Some(h) => scan(Path::new(&h), &projects),
        None => empty(),
    })
    .await
    .unwrap_or_else(|_| empty()))
}

/// The setup as the API hands it out: every MCP env and header value blanked,
/// the names kept so whoever imports sees what is left to fill in.
/// shortcut: a key passed on the command line or in a URL's query is not caught; parse those if servers start doing it.
pub fn without_secrets(mut s: ClaudeCodeSetup) -> ClaudeCodeSetup {
    let blank = |json: &str| match serde_json::from_str::<serde_json::Map<String, Value>>(json) {
        Ok(m) => Value::Object(m.into_iter().map(|(k, _)| (k, Value::String(String::new()))).collect()).to_string(),
        Err(_) => "{}".to_string(),
    };
    for m in &mut s.mcp_servers {
        m.env = m.env.as_deref().map(blank);
        m.headers = m.headers.as_deref().map(blank);
    }
    s
}

/// Is it to be brought over, by the names asked for of its kind? With none asked for at all (`all`) only the user's own is: what is in a project's
/// folder came with that, so whoever made it wrote it, and is named one by one, as it is ticked in the window.
pub fn wanted(name: &str, project: Option<&str>, names: Option<&[Value]>, all: bool) -> bool {
    match names {
        Some(list) => list.iter().any(|v| v.as_str().is_some_and(|n| n.eq_ignore_ascii_case(name))),
        None => all && project.is_none(),
    }
}

/// `dir`'s `*.md` agent files, labelled with `project`.
fn read_agents(dir: &Path, project: Option<&str>, out: &mut Vec<ImportAgent>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let p = e.path();
        if p.extension().and_then(|x| x.to_str()) != Some("md") {
            continue;
        }
        if let Ok(text) = std::fs::read_to_string(&p) {
            // Claude Code reads only files with front matter; a README beside them is not an agent.
            if !text.trim_start_matches('\u{feff}').trim_start().starts_with("---") {
                continue;
            }
            let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("agent");
            out.push(ImportAgent { project: project.map(String::from), ..parse_agent(&text, stem, &p.to_string_lossy()) });
        }
    }
}

pub fn scan(home: &Path, projects: &[(String, std::path::PathBuf)]) -> ClaudeCodeSetup {
    let mut agents = Vec::new();
    read_agents(&home.join(".claude").join("agents"), None, &mut agents);
    for (name, dir) in projects {
        read_agents(&dir.join(".claude").join("agents"), Some(name), &mut agents);
    }
    agents.sort_by(|a, b| (&a.project, a.name.to_lowercase()).cmp(&(&b.project, b.name.to_lowercase())));
    // The name becomes the zone's: a project agent named like one before it
    // (the home folder's, or another project's) carries its project's name, so
    // importing both does not make two zones of one name.
    let mut seen = std::collections::HashSet::new();
    for a in &mut agents {
        if !seen.insert(a.name.to_lowercase()) {
            if let Some(p) = &a.project {
                a.name = format!("{} ({p})", a.name);
                seen.insert(a.name.to_lowercase());
            }
        }
    }

    let mut mcp_servers = Vec::new();
    if let Some(cfg) = std::fs::read_to_string(home.join(".claude.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
    {
        collect_mcp(cfg.get("mcpServers"), "user", None, &mut mcp_servers);
        if let Some(projects) = cfg.get("projects").and_then(Value::as_object) {
            for (dir, p) in projects {
                collect_mcp(p.get("mcpServers"), dir, Some(Path::new(dir)), &mut mcp_servers);
            }
        }
    }
    for (name, dir) in projects {
        if let Some(cfg) = std::fs::read_to_string(dir.join(".mcp.json")).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()) {
            let own = mcp_servers.len();
            collect_mcp(cfg.get("mcpServers"), name, Some(dir), &mut mcp_servers);
            mcp_servers[own..].iter_mut().for_each(|s| s.project = Some(name.clone()));
        }
    }
    // Different servers of one name (the same one twice was offered once
    // above): the later ones carry where they came from, as agents do.
    let mut seen = std::collections::HashSet::new();
    for s in &mut mcp_servers {
        if !seen.insert(s.name.to_lowercase()) {
            s.name = format!("{} ({})", s.name, s.scope);
            seen.insert(s.name.to_lowercase());
        }
    }
    ClaudeCodeSetup { agents, mcp_servers }
}

fn parse_agent(text: &str, fallback: &str, path: &str) -> ImportAgent {
    let (name, description, body) = crate::skillpacks::parse_frontmatter(text, fallback);
    let field = |key: &str| -> Option<String> {
        let fm = text.strip_prefix('\u{feff}').unwrap_or(text).strip_prefix("---")?;
        let fm = &fm[..fm.find("\n---").unwrap_or(fm.len())];
        let mut lines = fm.lines();
        let v = lines.find_map(|l| {
            let (k, v) = l.split_once(':')?;
            (k.trim().eq_ignore_ascii_case(key)).then(|| v.trim().trim_matches(['"', '\'']).to_string())
        })?;
        if !v.is_empty() { return Some(v); }
        // A list, one item to a line under it.
        Some(lines.map_while(|l| l.trim().strip_prefix("- ")).collect::<Vec<_>>().join(","))
    };
    let listed: Option<Vec<String>> = field("tools").filter(|t| !t.is_empty()).map(|t| {
        t.trim_matches(['[', ']'])
            .split(',')
            .map(|s| s.trim().trim_matches(['"', '\'']).to_string())
            .filter(|s| !s.is_empty())
            .collect()
    });
    let (tools, read_only) = map_tools(listed.as_deref());
    ImportAgent {
        name,
        description,
        prompt: body.trim().to_string(),
        tools,
        read_only,
        model: field("model").unwrap_or_default(),
        path: path.to_string(),
        project: None,
    }
}

/// Claude Code tool names → MultiZone tool ids. No list means Claude Code's
/// default, every tool, which maps to the Code preset.
fn map_tools(listed: Option<&[String]>) -> (Vec<String>, bool) {
    let Some(listed) = listed else {
        let code = crate::tools::presets::find("code").map(|p| p.tools).unwrap_or_default();
        return (code.into_iter().map(String::from).collect(), false);
    };
    let mut out: Vec<String> = Vec::new();
    let mut writes = false;
    for t in listed {
        // `mcp__server__tool` and `Bash(git:*)`-style patterns: the bare name decides.
        let bare = t.split('(').next().unwrap_or(t).trim();
        let ids: &[&str] = match bare {
            "Read" | "LS" => &["file_system"],
            "Write" | "Edit" | "MultiEdit" | "NotebookEdit" => {
                writes = true;
                &["file_system", "file_manage"]
            }
            "Grep" | "Glob" => &["file_search"],
            "Bash" | "PowerShell" => {
                writes = true;
                &["shell_exec"]
            }
            "WebSearch" => &["smart_search"],
            "WebFetch" => &["smart_fetch"],
            "Task" | "Agent" => {
                writes = true;
                &["subchat"]
            }
            "TodoWrite" => &["plan"],
            _ => &[],
        };
        for id in ids {
            if !out.iter().any(|o| o == id) {
                out.push(id.to_string());
            }
        }
    }
    // Reading without writing is a read-only agent: keep it that way here.
    let read_only = !writes && !out.is_empty();
    (out, read_only)
}

/// `part` made absolute when it names something in `base`. Claude Code starts a
/// project's servers in the project folder, so `node mcp/server.js` works
/// there; here a server starts in the app's folder and would not find it.
fn anchor(part: &str, base: Option<&Path>) -> String {
    match base {
        Some(b) if !part.starts_with('-') && Path::new(part).is_relative() && b.join(part).exists() => {
            b.join(part).to_string_lossy().into_owned()
        }
        _ => part.to_string(),
    }
}

/// `base` is the folder Claude Code starts these servers in, when known.
fn collect_mcp(servers: Option<&Value>, scope: &str, base: Option<&Path>, out: &mut Vec<ImportMcp>) {
    let Some(map) = servers.and_then(Value::as_object) else {
        return;
    };
    for (name, s) in map {
        let url = s.get("url").and_then(Value::as_str).map(String::from);
        let transport = match s.get("type").and_then(Value::as_str) {
            Some("sse") => "sse",
            Some("http") | Some("streamable-http") => "http",
            _ if url.is_some() => "http",
            _ => "stdio",
        }
        .to_string();
        let command = s.get("command").and_then(Value::as_str).map(|c| {
            let args = s.get("args").and_then(Value::as_array).cloned().unwrap_or_default();
            std::iter::once(c.to_string())
                .chain(args.iter().filter_map(|a| a.as_str().map(String::from)))
                .map(|p| quote(&anchor(&p, base)))
                .collect::<Vec<_>>()
                .join(" ")
        });
        let obj = |k: &str| s.get(k).filter(|v| v.as_object().is_some_and(|o| !o.is_empty())).map(Value::to_string);
        let entry = ImportMcp { name: name.clone(), transport, command, url, env: obj("env"), headers: obj("headers"), scope: scope.to_string(), project: None };
        // The same server configured in several projects is offered once.
        if !out.iter().any(|o| o.name == entry.name && o.command == entry.command && o.url == entry.url) {
            out.push(entry);
        }
    }
}

/// Quote one argument the way `mcp::shell_split` reads it back.
fn quote(part: &str) -> String {
    if part.is_empty() {
        "\"\"".into()
    } else if !part.chars().any(|c| c.is_whitespace() || c == '"' || c == '\'') {
        part.into()
    } else if part.contains('"') {
        // An apostrophe in it stands between two such pieces, in quotes of the other kind.
        format!("'{}'", part.replace('\'', r#"'"'"'"#))
    } else {
        format!("\"{part}\"")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_api_copy_keeps_env_and_header_names_but_no_values() {
        let s = without_secrets(ClaudeCodeSetup {
            agents: vec![],
            mcp_servers: vec![ImportMcp {
                name: "gh".into(),
                transport: "http".into(),
                command: None,
                url: Some("https://x".into()),
                env: Some(r#"{"GITHUB_TOKEN":"ghp_secret"}"#.into()),
                headers: Some(r#"{"Authorization":"Bearer sk-secret"}"#.into()),
                scope: "user".into(),
                project: None,
            }],
        });
        let m = &s.mcp_servers[0];
        assert_eq!(m.env.as_deref(), Some(r#"{"GITHUB_TOKEN":""}"#));
        assert_eq!(m.headers.as_deref(), Some(r#"{"Authorization":""}"#));
        assert!(!serde_json::to_string(&s).unwrap().contains("secret"));
    }

    #[test]
    fn an_agent_file_becomes_a_role() {
        let a = parse_agent(
            "---\nname: code-reviewer\ndescription: Reviews diffs.\ntools: Read, Grep, Glob\nmodel: sonnet\n---\n\nYou review code.\n",
            "fallback",
            "x.md",
        );
        assert_eq!(a.name, "code-reviewer");
        assert_eq!(a.description, "Reviews diffs.");
        assert_eq!(a.prompt, "You review code.");
        assert_eq!(a.tools, ["file_system", "file_search"]);
        assert!(a.read_only, "reading tools only is a read-only agent");
        assert_eq!(a.model, "sonnet");
    }

    #[test]
    fn writing_tools_are_not_read_only_and_no_list_means_code() {
        let (tools, ro) = map_tools(Some(&["Read".into(), "Edit".into(), "Bash(git:*)".into()]));
        assert_eq!(tools, ["file_system", "file_manage", "shell_exec"]);
        assert!(!ro);
        let (tools, ro) = map_tools(None);
        assert!(tools.contains(&"shell_exec".to_string()) && !ro);
    }

    #[test]
    fn a_command_with_spaces_survives_the_round_trip() {
        let mut out = Vec::new();
        let cfg = serde_json::json!({
            "cad": { "type": "stdio", "command": "C:\\Program Files\\Cad\\cli.exe", "args": ["--mcp", "a b"], "env": { "TOKEN": "x" } },
            "web": { "type": "http", "url": "https://example.com/mcp" },
        });
        collect_mcp(Some(&cfg), "user", None, &mut out);
        let cad = out.iter().find(|s| s.name == "cad").unwrap();
        assert_eq!(
            crate::mcp::shell_split(cad.command.as_deref().unwrap()),
            ["C:\\Program Files\\Cad\\cli.exe", "--mcp", "a b"]
        );
        assert_eq!(cad.env.as_deref(), Some(r#"{"TOKEN":"x"}"#));
        let web = out.iter().find(|s| s.name == "web").unwrap();
        assert_eq!((web.transport.as_str(), web.command.is_none()), ("http", true));
    }

    #[test]
    fn scans_a_home_folder_and_offers_a_shared_server_once() {
        let dir = std::env::temp_dir().join(format!("mz-cc-import-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join(".claude/agents")).unwrap();
        std::fs::write(dir.join(".claude/agents/explorer.md"), "---\nname: explorer\n---\nLook around.").unwrap();
        std::fs::write(dir.join(".claude/agents/notes.txt"), "not an agent").unwrap();
        std::fs::write(dir.join(".claude/agents/README.md"), "# My agents\nNotes, no front matter.").unwrap();
        let server = serde_json::json!({ "command": "uvx", "args": ["thing"] });
        std::fs::write(
            dir.join(".claude.json"),
            serde_json::json!({ "mcpServers": { "thing": server }, "projects": { "D:/p": { "mcpServers": { "thing": server, "other": { "command": "npx" } } } } }).to_string(),
        )
        .unwrap();
        let found = scan(&dir, &[]);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(found.agents.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), ["explorer"]);
        assert_eq!(found.mcp_servers.iter().map(|s| (s.name.as_str(), s.scope.as_str())).collect::<Vec<_>>(), [("thing", "user"), ("other", "D:/p")]);
        assert!(found.mcp_servers.iter().all(|s| s.project.is_none()), "set up by the user, also for one folder");
    }

    #[test]
    fn a_projects_own_folder_is_read_and_labelled_with_the_project() {
        let dir = std::env::temp_dir().join(format!("mz-cc-project-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (home, proj) = (dir.join("home"), dir.join("calc"));
        std::fs::create_dir_all(home.join(".claude/agents")).unwrap();
        std::fs::create_dir_all(proj.join(".claude/agents")).unwrap();
        std::fs::write(home.join(".claude/agents/explorer.md"), "---\nname: explorer\n---\nLook.").unwrap();
        std::fs::write(proj.join(".claude/agents/tester.md"), "---\nname: tester\ntools: Read, Bash\n---\nTest.").unwrap();
        std::fs::write(proj.join(".claude/agents/explorer.md"), "---\nname: Explorer\n---\nLook here.").unwrap();
        std::fs::write(proj.join(".mcp.json"), r#"{"mcpServers":{"db":{"command":"npx","args":["db-mcp"]},"docs":{"type":"http","url":"https://d.example/mcp"}}}"#).unwrap();
        // A project with no folder of its own on disk is skipped quietly.
        let found = scan(&home, &[("Calc".into(), proj.clone()), ("Gone".into(), dir.join("nowhere"))]);
        let _ = std::fs::remove_dir_all(&dir);
        let agents: Vec<_> = found.agents.iter().map(|a| (a.name.as_str(), a.project.as_deref())).collect();
        // The project's Explorer is named apart from the home folder's explorer.
        assert_eq!(agents, [("explorer", None), ("Explorer (Calc)", Some("Calc")), ("tester", Some("Calc"))]);
        let servers: Vec<_> = found.mcp_servers.iter().map(|s| (s.name.as_str(), s.scope.as_str(), s.transport.as_str())).collect();
        assert_eq!(servers, [("db", "Calc", "stdio"), ("docs", "Calc", "http")]);
        // "Everything" is the user's own; what came with the folder is named to be brought.
        let brought = |names: Option<&[Value]>| {
            let agents = found.agents.iter().map(|a| (&a.name, &a.project));
            agents.chain(found.mcp_servers.iter().map(|s| (&s.name, &s.project))).filter(|(n, p)| wanted(n, p.as_deref(), names, names.is_none())).map(|(n, _)| n.as_str()).collect::<Vec<_>>()
        };
        assert_eq!(brought(None), ["explorer"]);
        assert_eq!(brought(Some(&["Tester".into(), "docs".into()])), ["tester", "docs"]);
    }

    #[test]
    fn a_project_servers_relative_paths_are_made_absolute_in_its_folder() {
        let dir = std::env::temp_dir().join(format!("mz-cc-relative-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (home, proj) = (dir.join("home"), dir.join("my app"));
        std::fs::create_dir_all(proj.join("mcp")).unwrap();
        std::fs::create_dir_all(&home).unwrap();
        std::fs::write(proj.join("mcp/server.js"), "").unwrap();
        std::fs::write(proj.join("run.sh"), "").unwrap();
        std::fs::write(
            proj.join(".mcp.json"),
            r#"{"mcpServers":{"rel":{"command":"node","args":["mcp/server.js","--port","8080","missing.js"]},"script":{"command":"./run.sh"}}}"#,
        )
        .unwrap();
        let found = scan(&home, &[("App".into(), proj.clone())]);
        let cmd = |n: &str| found.mcp_servers.iter().find(|s| s.name == n).and_then(|s| s.command.clone()).unwrap();
        let abs = |p: &str| quote(&proj.join(p).to_string_lossy());
        // What exists in the folder is anchored there; the program on PATH, flags and other words are not.
        assert_eq!(cmd("rel"), format!("node {} --port 8080 missing.js", abs("mcp/server.js")));
        assert_eq!(cmd("script"), abs("./run.sh"));
        // Another project's different `db` server is named apart, not a second `db`.
        let other = dir.join("other");
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(other.join(".mcp.json"), r#"{"mcpServers":{"rel":{"command":"uvx","args":["db-mcp"]}}}"#).unwrap();
        std::fs::write(proj.join(".mcp.json"), r#"{"mcpServers":{"rel":{"command":"npx","args":["db-mcp"]}}}"#).unwrap();
        let twice = scan(&home, &[("App".into(), proj.clone()), ("Other".into(), other.clone()), ("Again".into(), proj.clone())]);
        let _ = std::fs::remove_dir_all(&dir);
        let names: Vec<_> = twice.mcp_servers.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["rel", "rel (Other)"], "the same server in two places is still offered once");
        let user = { let mut v = Vec::new(); collect_mcp(Some(&serde_json::json!({"u": {"command": "node", "args": ["mcp/server.js"]}})), "user", None, &mut v); v };
        assert_eq!(user[0].command.as_deref(), Some("node mcp/server.js"));
    }

    /// As YAML writes a list.
    #[test]
    fn tools_listed_one_to_a_line_are_the_tools_it_gets() {
        for eol in ["\n", "\r\n"] {
            let a = parse_agent(&"---\nname: r\ntools:\n  - Read\n  - \"Grep\"\nmodel: opus\n---\nReview.".replace('\n', eol), "f", "x.md");
            assert_eq!((a.tools.join(" ").as_str(), a.read_only, a.model.as_str()), ("file_system file_search", true, "opus"));
        }
        assert!(parse_agent("---\nname: r\ntools:\nmodel: opus\n---\nx", "f", "x.md").tools.contains(&"shell_exec".to_string()), "an empty list is no list");
    }

    #[test]
    fn an_argument_with_both_kinds_of_quote_survives_the_round_trip() {
        for part in [r#"{"name":"it's"}"#, "it's", r#"say "hi""#, ""] {
            assert_eq!(crate::mcp::shell_split(&format!("node {}", quote(part))), ["node", part]);
        }
    }
}
