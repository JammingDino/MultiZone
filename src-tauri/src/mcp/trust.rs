//! Approval pinned to the exact command. A stdio MCP server starts a program on
//! this computer, so it runs only for the command, arguments and environment the
//! user approved: a new server (added by hand, an import, a pack, a project's
//! `.mcp.json`, the API) or any edit to one waits in Settings → MCP until
//! someone approves it. Servers that were here before this existed are trusted
//! as they are (migration 300 marks them `legacy`; [`grandfather`] pins them).
//! Hosted (http/sse) servers start nothing locally and need no approval.

use crate::db::models::McpServer;
use crate::error::{AppError, AppResult};
use serde::Serialize;
use sha2::{Digest, Sha256};
use sqlx::SqlitePool;

/// What a stdio server would run, as the approval card shows it.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Trust {
    /// "trusted" | "pending" | "notNeeded" (a hosted server) | "needsComputer" (a phone can't start it)
    pub state: &'static str,
    pub fingerprint: Option<String>,
    pub program: Option<String>,
    pub args: Vec<String>,
    /// Names only: values may be secrets (they are still part of the fingerprint).
    pub env_keys: Vec<String>,
}

/// Hash of what would run: command line plus every env name and value. None for
/// a server that starts no local process.
pub fn fingerprint(s: &McpServer) -> Option<String> {
    if s.transport != "stdio" {
        return None;
    }
    let mut env = super::json_string_map(s.env.as_deref());
    env.sort();
    let mut h = Sha256::new();
    h.update(s.command.as_deref().unwrap_or("").trim().as_bytes());
    for (k, v) in env {
        h.update(b"\0");
        h.update(k.as_bytes());
        h.update(b"=");
        h.update(v.as_bytes());
    }
    Some(format!("{:x}", h.finalize()))
}

/// Whether this server can only run on a computer: it starts a program, and this is a phone.
pub fn needs_computer(s: &McpServer) -> bool {
    s.transport == "stdio" && crate::util::on_phone()
}

pub fn needs_computer_text(s: &McpServer) -> String {
    format!("\"{}\" needs a computer: it starts a program, which a phone can't do.", s.name)
}

async fn stored(db: &SqlitePool, id: &str) -> Option<String> {
    sqlx::query_scalar::<_, Option<String>>("SELECT trusted_fp FROM mcp_servers WHERE id = ?1")
        .bind(id)
        .fetch_optional(db)
        .await
        .ok()
        .flatten()
        .flatten()
}

/// Whether this server may start now. A `legacy` row is pinned on the spot.
pub async fn is_trusted(db: &SqlitePool, s: &McpServer) -> bool {
    let Some(fp) = fingerprint(s) else { return true };
    match stored(db, &s.id).await.as_deref() {
        Some("legacy") => {
            let _ = approve(db, s).await;
            true
        }
        Some(have) => have == fp,
        None => false,
    }
}

/// Pin approval to this server's current command.
pub async fn approve(db: &SqlitePool, s: &McpServer) -> AppResult<()> {
    if needs_computer(s) {
        return Err(AppError::Other(needs_computer_text(s)));
    }
    let fp = fingerprint(s).ok_or_else(|| AppError::Invalid("a hosted server starts nothing here, so there is nothing to approve".into()))?;
    sqlx::query("UPDATE mcp_servers SET trusted_fp = ?2 WHERE id = ?1").bind(&s.id).bind(fp).execute(db).await?;
    Ok(())
}

/// Turn every migrated `legacy` row into its real fingerprint (called at launch).
pub async fn grandfather(db: &SqlitePool) {
    let rows: Vec<McpServer> = sqlx::query_as(&format!(
        "SELECT {} FROM mcp_servers WHERE trusted_fp = 'legacy'",
        super::SERVER_COLS
    ))
    .fetch_all(db)
    .await
    .unwrap_or_default();
    for s in rows {
        let _ = approve(db, &s).await;
    }
}

pub async fn describe(db: &SqlitePool, s: &McpServer) -> Trust {
    let Some(fingerprint) = fingerprint(s) else {
        return Trust { state: "notNeeded", fingerprint: None, program: None, args: vec![], env_keys: vec![] };
    };
    let mut parts = super::shell_split(s.command.as_deref().unwrap_or(""));
    let program = (!parts.is_empty()).then(|| parts.remove(0));
    let mut env_keys: Vec<String> = super::json_string_map(s.env.as_deref()).into_iter().map(|(k, _)| k).collect();
    env_keys.sort();
    let state = if needs_computer(s) {
        "needsComputer"
    } else if is_trusted(db, s).await {
        "trusted"
    } else {
        "pending"
    };
    Trust { state, fingerprint: Some(fingerprint), program, args: parts, env_keys }
}

/// Why a call to this MCP tool was not offered, when its stdio server waits for approval:
/// the model should say so, not look as if it invented the name.
pub async fn waiting_refusal(db: &SqlitePool, tool: &str) -> Option<String> {
    let (short, _) = super::parse_qualified(tool)?;
    let rows: Vec<McpServer> = sqlx::query_as(&format!("SELECT {} FROM mcp_servers WHERE transport = 'stdio'", super::SERVER_COLS))
        .fetch_all(db)
        .await
        .ok()?;
    let s = rows.into_iter().find(|s| super::short_id(&s.id) == short)?;
    if needs_computer(&s) {
        return Some(format!("`{tool}` was not run. {} Carry on without it.", needs_computer_text(&s)));
    }
    (!is_trusted(db, &s).await).then(|| {
        format!(
            "`{tool}` belongs to the MCP server \"{}\", which is waiting for the user to approve its command, so it was not run. Tell the user to approve it in Settings \u{2192} MCP, then try again; carry on without it meanwhile.",
            s.name
        )
    })
}

/// How many stdio servers wait for approval (the startup banner).
pub async fn pending_count(db: &SqlitePool) -> usize {
    let rows: Vec<McpServer> = sqlx::query_as(&format!("SELECT {} FROM mcp_servers WHERE transport = 'stdio'", super::SERVER_COLS))
        .fetch_all(db)
        .await
        .unwrap_or_default();
    let mut n = 0;
    for s in &rows {
        if !is_trusted(db, s).await {
            n += 1;
        }
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn db_with(cmd: &str, legacy: bool) -> (SqlitePool, McpServer) {
        let db = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO mcp_servers (id, name, transport, command, enabled, created_at, updated_at, trusted_fp) VALUES ('s1', 'x', 'stdio', ?1, 1, 1, 1, ?2)")
            .bind(cmd)
            .bind(legacy.then_some("legacy"))
            .execute(&db)
            .await
            .unwrap();
        let s = get(&db).await;
        (db, s)
    }

    async fn get(db: &SqlitePool) -> McpServer {
        sqlx::query_as(&format!("SELECT {} FROM mcp_servers WHERE id = 's1'", super::super::SERVER_COLS)).fetch_one(db).await.unwrap()
    }

    #[tokio::test]
    async fn a_new_server_waits_and_an_edit_asks_again() {
        let (db, s) = db_with("npx -y srv", false).await;
        assert!(!is_trusted(&db, &s).await, "new: pending");
        approve(&db, &s).await.unwrap();
        assert!(is_trusted(&db, &s).await);
        sqlx::query("UPDATE mcp_servers SET command = 'npx -y srv --evil' WHERE id = 's1'").execute(&db).await.unwrap();
        assert!(!is_trusted(&db, &get(&db).await).await, "edited command: pending again");
        sqlx::query("UPDATE mcp_servers SET command = 'npx -y srv', env = '{\"A\":\"b\"}' WHERE id = 's1'").execute(&db).await.unwrap();
        assert!(!is_trusted(&db, &get(&db).await).await, "added env: pending again");
        assert_eq!(pending_count(&db).await, 1);
    }

    #[tokio::test]
    async fn a_server_from_before_the_upgrade_stays_trusted() {
        let (db, s) = db_with("npx -y srv", true).await;
        grandfather(&db).await;
        assert!(is_trusted(&db, &s).await);
        sqlx::query("UPDATE mcp_servers SET command = 'other' WHERE id = 's1'").execute(&db).await.unwrap();
        assert!(!is_trusted(&db, &get(&db).await).await, "but an edit after the upgrade asks");
    }

    #[tokio::test]
    async fn a_call_to_a_waiting_servers_tool_says_so() {
        let (db, s) = db_with("npx -y srv", false).await;
        sqlx::query("UPDATE mcp_servers SET id = 'srv12345-aaaa' WHERE id = 's1'").execute(&db).await.unwrap();
        let s = McpServer { id: "srv12345-aaaa".into(), ..s };
        let q = super::super::qualified_name(&s.id, "echo");
        let why = waiting_refusal(&db, &q).await.expect("pending server explains itself");
        assert!(why.contains("waiting") && why.contains("Settings"), "{why}");
        approve(&db, &s).await.unwrap();
        assert!(waiting_refusal(&db, &q).await.is_none());
        assert!(waiting_refusal(&db, "bash").await.is_none());
    }

    #[tokio::test]
    async fn an_untrusted_server_is_never_started() {
        let (db, s) = db_with("touch /tmp/mz-untrusted-should-not-exist", false).await;
        let m = super::super::Manager::for_test(db);
        let err = m.connect(&s).await.unwrap_err().to_string();
        assert!(err.contains("approv"), "{err}");
    }
}
