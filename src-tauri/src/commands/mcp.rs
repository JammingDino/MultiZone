//! Tauri commands for the Settings → MCP section: server CRUD, connecting (which
//! fetches + persists the tool list), per-tool danger levels, and live status.
//!
//! Also the launch-time autostart ([`start_enabled`]), which brings every
//! enabled server up without anyone pressing Connect.

use crate::commands::{new_id, now_ts};
use crate::db::models::{McpServer, McpTool};
use crate::error::{AppError, AppResult};
use crate::mcp::{self, DiscoveredTool, ServerStatus, SERVER_COLS, TOOL_COLS};
use crate::state::AppState;
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;
use tauri::{AppHandle, Emitter, Manager, State};

/// A server plus its persisted tools and current connection status — the shape
/// the Settings UI renders.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct McpServerView {
    #[serde(flatten)]
    pub server: McpServer,
    pub tools: Vec<McpTool>,
    pub status: ServerStatus,
    /// Whether its command may run: pending until approved, and again after any edit.
    pub trust: mcp::trust::Trust,
    /// Its `approvals.mcpAllow` entry ([`mcp::trust::tool_rule`]), for "Tools: always allow".
    pub tool_rule: String,
    /// Tools that say something else than when the user last agreed to them, by name → what they said then.
    /// They ask before they run until [`keep_mcp_tools`].
    pub changed_tools: std::collections::BTreeMap<String, Said>,
    /// What the tools say now, for [`keep_mcp_tools`] to agree to.
    pub tools_fingerprint: String,
}

/// What a tool said it does and takes.
#[derive(Debug, Clone, PartialEq, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct Said {
    pub description: Option<String>,
    pub input_schema: Option<String>,
}

impl McpServerView {
    async fn of(db: &SqlitePool, server: McpServer) -> AppResult<Self> {
        let tools = sqlx::query_as::<_, McpTool>(&format!("SELECT {TOOL_COLS} FROM mcp_tools WHERE server_id = ?1 ORDER BY name"))
            .bind(&server.id)
            .fetch_all(db)
            .await?;
        let status = mcp::manager().status(&server.id).await;
        let trust = mcp::trust::describe(db, &server).await;
        let tool_rule = mcp::trust::tool_rule(&server);
        let changed_tools = changed_tools(db, Some(&server.id)).await?.into_iter().map(|(_, name, was)| (name, was)).collect();
        let tools_fingerprint = tools_fingerprint(&tools);
        Ok(McpServerView { server, tools, status, trust, tool_rule, changed_tools, tools_fingerprint })
    }
}

fn tools_fingerprint(tools: &[McpTool]) -> String {
    use sha2::{Digest, Sha256};
    let said: Vec<_> = tools.iter().map(|t| (&t.name, &t.description, &t.input_schema)).collect();
    format!("{:x}", Sha256::digest(serde_json::json!(said).to_string().as_bytes()))
}

/// (server id, tool, what it said before) of every tool whose description or input changed since the user agreed to it.
pub(crate) async fn changed_tools(db: &SqlitePool, server_id: Option<&str>) -> AppResult<Vec<(String, String, Said)>> {
    let rows: Vec<(String, String, Option<String>, Option<String>)> = sqlx::query_as(
        "SELECT t.server_id, t.name, s.description, s.input_schema FROM mcp_tools t JOIN mcp_tool_seen s ON s.server_id = t.server_id AND s.name = t.name
         WHERE (?1 IS NULL OR t.server_id = ?1) AND (t.description IS NOT s.description OR t.input_schema IS NOT s.input_schema)",
    )
    .bind(server_id)
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().map(|(server, tool, description, input_schema)| (server, tool, Said { description, input_schema })).collect())
}

/// Agree to what this server's tools, or only `tool`, say now. `fingerprint` (the view's `toolsFingerprint`) pins it to what the
/// user was looking at: if they changed again since, nothing is agreed to.
#[tauri::command(root = "crate")]
pub async fn keep_mcp_tools(state: State<'_, AppState>, id: String, fingerprint: Option<String>, tool: Option<String>) -> AppResult<McpServerView> {
    let server = sqlx::query_as::<_, McpServer>(&format!("SELECT {SERVER_COLS} FROM mcp_servers WHERE id = ?1"))
        .bind(&id)
        .fetch_optional(&state.db)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("MCP server {id}")))?;
    keep_tools(&state.db, &id, fingerprint.as_deref(), tool.as_deref()).await?;
    McpServerView::of(&state.db, server).await
}

async fn keep_tools(db: &SqlitePool, id: &str, fingerprint: Option<&str>, tool: Option<&str>) -> AppResult<()> {
    let mut tx = db.begin_with(crate::db::WRITE).await?;
    let tools: Vec<McpTool> = sqlx::query_as(&format!("SELECT {TOOL_COLS} FROM mcp_tools WHERE server_id = ?1 ORDER BY name")).bind(id).fetch_all(&mut *tx).await?;
    if fingerprint.is_some_and(|f| f != tools_fingerprint(&tools)) {
        return Err(AppError::Invalid("this server's tools changed since you looked at them; look again".into()));
    }
    if let Some(t) = tool.filter(|t| !tools.iter().any(|x| x.name == *t)) {
        return Err(AppError::Invalid(format!("this server has no tool `{t}`; its tools: {}", tools.iter().map(|x| x.name.as_str()).collect::<Vec<_>>().join(", "))));
    }
    sqlx::query("INSERT OR REPLACE INTO mcp_tool_seen SELECT server_id, name, description, input_schema FROM mcp_tools WHERE server_id = ?1 AND (?2 IS NULL OR name = ?2)").bind(id).bind(tool).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}

#[tauri::command(root = "crate")]
pub async fn list_mcp_servers(state: State<'_, AppState>) -> AppResult<Vec<McpServerView>> {
    let servers = sqlx::query_as::<_, McpServer>(&format!(
        "SELECT {SERVER_COLS} FROM mcp_servers ORDER BY name"
    ))
    .fetch_all(&state.db)
    .await?;

    let mut views = Vec::with_capacity(servers.len());
    for server in servers {
        views.push(McpServerView::of(&state.db, server).await?);
    }
    Ok(views)
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpServerInput {
    pub id: Option<String>,
    pub name: String,
    pub transport: String,
    pub command: Option<String>,
    pub url: Option<String>,
    pub env: Option<String>,
    /// JSON object of HTTP headers for the sse/http transport — where an
    /// `Authorization` header for a hosted server goes (0.11.2).
    pub headers: Option<String>,
    /// The catalog entry this came from, when it was installed rather than typed.
    pub catalog_id: Option<String>,
    pub enabled: Option<bool>,
    /// The one it was read with: refused with "stale: …" when it was changed since. Left out: written over.
    #[serde(default)]
    pub updated_at: Option<i64>,
}

#[tauri::command(root = "crate")]
pub async fn upsert_mcp_server(
    app: AppHandle,
    state: State<'_, AppState>,
    mut server: McpServerInput,
) -> AppResult<McpServer> {
    let id = crate::commands::id_or_new(server.id.take());
    server.catalog_id = catalog_id(&state.db, &state.app_data_dir, &id, &server).await?;
    server.id = Some(id);
    let row = store(&state.db, server).await?;
    reconnect(app, &state.db, &row).await;
    Ok(row)
}

/// Write a server, with the catalog entry the caller checked it still is. What it starts is approved for the exact command (`mcp::trust`), so another one waits.
pub(super) async fn store(db: &SqlitePool, server: McpServerInput) -> AppResult<McpServer> {
    let mut tx = db.begin_with(crate::db::WRITE).await?;
    let row = store_on(&mut tx, server).await?;
    tx.commit().await?;
    Ok(row)
}

pub(super) async fn store_on(tx: &mut sqlx::SqliteConnection, server: McpServerInput) -> AppResult<McpServer> {
    let id = crate::commands::id_or_new(server.id);
    let now = now_ts();
    let enabled = server.enabled.unwrap_or(true);
    crate::commands::unchanged_since(tx, "mcp_servers", "MCP server", &id, server.updated_at).await?;
    sqlx::query(
        "INSERT INTO mcp_servers (id, name, transport, command, url, env, headers, catalog_id, enabled, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?10)
         ON CONFLICT(id) DO UPDATE SET
           name = excluded.name,
           transport = excluded.transport,
           command = excluded.command,
           url = excluded.url,
           env = excluded.env,
           headers = excluded.headers,
           catalog_id = excluded.catalog_id,
           enabled = excluded.enabled,
           -- 'legacy' approves the command it had, not this one
           trusted_fp = CASE WHEN trusted_fp = 'legacy' AND (command IS NOT excluded.command OR env IS NOT excluded.env OR transport IS NOT excluded.transport) THEN NULL ELSE trusted_fp END,
           updated_at = MAX(excluded.updated_at, mcp_servers.updated_at + 1)",
    )
    .bind(&id)
    .bind(&server.name)
    .bind(&server.transport)
    .bind(&server.command)
    .bind(&server.url)
    .bind(&server.env)
    .bind(&server.headers)
    .bind(&server.catalog_id)
    .bind(enabled)
    .bind(now)
    .execute(&mut *tx)
    .await?;
    Ok(sqlx::query_as::<_, McpServer>(&format!(
        "SELECT {SERVER_COLS} FROM mcp_servers WHERE id = ?1"
    ))
    .bind(&id)
    .fetch_one(tx)
    .await?)
}

pub(super) async fn reconnect(app: AppHandle, db: &SqlitePool, row: &McpServer) {
    // Connection settings may have changed — drop any stale live connection so
    // the next connect/call re-handshakes with the new config.
    mcp::manager().disconnect(&row.id).await;
    // An enabled server connects again with the new settings, as it would at
    // launch, rather than sitting at "Disconnected" until something uses it.
    if row.enabled && !mcp::trust::needs_computer(row) {
        mcp::manager().mark_connecting(&row.id).await;
        connect_in_background(app, db.clone(), row.clone());
    }
}

/// The catalog entry a saved server is: the one it names, or was installed from, while it still
/// starts or reaches what that entry does. Every way of saving a server comes through here, but for a pack's update (`library_source::put_server`), which can only clear it.
pub(super) async fn catalog_id(db: impl sqlx::SqliteExecutor<'_>, app_data_dir: &std::path::Path, id: &str, s: &McpServerInput) -> AppResult<Option<String>> {
    let claimed = match s.catalog_id.clone() {
        Some(c) => Some(c),
        None => sqlx::query_scalar::<_, Option<String>>("SELECT catalog_id FROM mcp_servers WHERE id = ?1").bind(id).fetch_optional(db).await?.flatten(),
    };
    Ok(claimed
        .and_then(|c| mcp::catalog::find(app_data_dir, &c))
        .filter(|e| e.describes(&s.transport, s.command.as_deref(), s.url.as_deref(), s.env.as_deref()))
        .map(|e| e.id))
}

#[tauri::command(root = "crate")]
pub async fn delete_mcp_server(state: State<'_, AppState>, id: String) -> AppResult<()> {
    mcp::manager().disconnect(&id).await;
    if !delete_server(&state.db, &id).await? {
        return Err(AppError::NotFound(format!("MCP server {id}")));
    }
    Ok(())
}

/// Delete a server and, in the same transaction, its tools from every zone's
/// tool list: a zone kept them enabled for a server that can never come back.
/// Its `mcp_tools` rows cascade-delete via the FK. False when there was no such server.
async fn delete_server(db: &SqlitePool, id: &str) -> AppResult<bool> {
    let mut tx = db.begin_with(crate::db::WRITE).await?;
    if sqlx::query("DELETE FROM mcp_servers WHERE id = ?1").bind(id).execute(&mut *tx).await?.rows_affected() == 0 {
        return Ok(false);
    }
    let prefix = format!("mcp__{}__", mcp::short_id(id));
    let zones: Vec<(String, String)> = sqlx::query_as("SELECT id, tools_enabled FROM zones WHERE instr(tools_enabled, ?1) > 0")
        .bind(&prefix)
        .fetch_all(&mut *tx)
        .await?;
    for (zone, tools) in zones {
        // A list that isn't JSON is left as found rather than failing the delete.
        let Ok(list) = serde_json::from_str::<Vec<String>>(&tools) else { continue };
        let kept: Vec<&String> = list.iter().filter(|t| !t.starts_with(&prefix)).collect();
        // `updated_at` too: by it an open zone editor takes the change in, or its next save would put the tools back.
        sqlx::query("UPDATE zones SET tools_enabled = ?1, updated_at = MAX(?3, updated_at + 1) WHERE id = ?2")
            .bind(serde_json::to_string(&kept)?)
            .bind(&zone)
            .bind(now_ts())
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(true)
}

/// Connect to a server, fetch its tool list, and reconcile the persisted
/// `mcp_tools` rows: new tools are inserted (default danger = moderate), removed
/// tools are deleted, and existing tools keep their user-assigned danger level
/// while refreshing description/schema. Returns the refreshed server view.
#[tauri::command(root = "crate")]
pub async fn connect_mcp_server(
    state: State<'_, AppState>,
    id: String,
) -> AppResult<McpServerView> {
    let server = sqlx::query_as::<_, McpServer>(&format!(
        "SELECT {SERVER_COLS} FROM mcp_servers WHERE id = ?1"
    ))
    .bind(&id)
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| AppError::NotFound(format!("MCP server {id}")))?;

    // With "Claude checks them" on, a waiting command is judged first.
    mcp::review::check(&state.db, &state.http, &server).await;
    let discovered = mcp::manager().connect(&server).await?;
    sync_tools(&state.db, &server.id, &discovered).await?;
    McpServerView::of(&state.db, server).await
}

/// Approve this server's command as it is now. `fingerprint` (from the view the
/// user was looking at) pins the approval to what they saw: if the command was
/// edited since, nothing is approved.
#[tauri::command(root = "crate")]
pub async fn approve_mcp_server(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    fingerprint: Option<String>,
) -> AppResult<McpServerView> {
    let server = approve_one(&app, &state.db, &id, fingerprint.as_deref()).await?;
    McpServerView::of(&state.db, server).await
}

async fn approve_one(app: &AppHandle, db: &SqlitePool, id: &str, fingerprint: Option<&str>) -> AppResult<McpServer> {
    let server = sqlx::query_as::<_, McpServer>(&format!("SELECT {SERVER_COLS} FROM mcp_servers WHERE id = ?1"))
        .bind(id)
        .fetch_optional(db)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("MCP server {id}")))?;
    if let Some(f) = fingerprint {
        if mcp::trust::fingerprint(&server).as_deref() != Some(f) {
            return Err(AppError::Invalid("this server changed since you looked at it; check it again".into()));
        }
    }
    mcp::trust::approve(db, &server).await?;
    if server.enabled {
        mcp::manager().mark_connecting(id).await;
        connect_in_background(app.clone(), db.clone(), server.clone());
    }
    Ok(server)
}

/// Approve all at once (R24): each server only for the exact command the user
/// was shown, `fingerprints` being server id → the fingerprint on screen. One
/// that changed since, or is not waiting, is left as it is and named in `skipped`.
#[tauri::command(root = "crate")]
pub async fn approve_mcp_servers(
    app: AppHandle,
    state: State<'_, AppState>,
    fingerprints: std::collections::HashMap<String, String>,
) -> AppResult<serde_json::Value> {
    let (mut approved, mut skipped) = (Vec::new(), Vec::new());
    for (id, fp) in fingerprints {
        match approve_one(&app, &state.db, &id, Some(&fp)).await {
            Ok(_) => approved.push(id),
            Err(e) => skipped.push(serde_json::json!({ "id": id, "why": e.to_string() })),
        }
    }
    Ok(serde_json::json!({ "approved": approved, "skipped": skipped }))
}

/// Take back a command's approval (yours or Claude's): the server stops and waits again.
#[tauri::command(root = "crate")]
pub async fn revoke_mcp_server(state: State<'_, AppState>, id: String) -> AppResult<McpServerView> {
    let server = sqlx::query_as::<_, McpServer>(&format!("SELECT {SERVER_COLS} FROM mcp_servers WHERE id = ?1"))
        .bind(&id)
        .fetch_optional(&state.db)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("MCP server {id}")))?;
    mcp::trust::revoke(&state.db, &server).await?;
    mcp::manager().disconnect(&id).await;
    McpServerView::of(&state.db, server).await
}

/// Reconcile the persisted `mcp_tools` rows for a server against the tool list
/// it just advertised: insert new ones (default danger = moderate), refresh
/// description/schema on ones we already had — keeping the user's danger level,
/// which is the whole point of persisting them — and delete ones the server no
/// longer offers.
///
/// Shared by the Connect button and by [`start_enabled`] so an autostarted
/// server ends up with exactly the same rows a hand-connected one does.
pub(crate) async fn sync_tools(
    db: &SqlitePool,
    server_id: &str,
    discovered: &[DiscoveredTool],
) -> AppResult<()> {
    let now = now_ts();
    // All or nothing: a crash or another reconnect halfway must not leave half a list.
    let mut tx = db.begin_with(crate::db::WRITE).await?;
    let mut seen: Vec<String> = Vec::with_capacity(discovered.len());
    for tool in discovered {
        seen.push(tool.name.clone());
        let schema = tool.input_schema.as_ref().map(|s| s.to_string());
        sqlx::query(
            "INSERT INTO mcp_tools (id, server_id, name, description, input_schema, danger_level, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, 1, ?6, ?6)
             ON CONFLICT(server_id, name) DO UPDATE SET
               description = excluded.description,
               input_schema = excluded.input_schema,
               updated_at = excluded.updated_at",
        )
        .bind(new_id())
        .bind(server_id)
        .bind(&tool.name)
        .bind(&tool.description)
        .bind(&schema)
        .bind(now)
        .execute(&mut *tx)
        .await?;
    }

    // A tool seen for the first time is taken as it is; one that changes later is asked about (`changed_tools`).
    sqlx::query("INSERT OR IGNORE INTO mcp_tool_seen SELECT server_id, name, description, input_schema FROM mcp_tools WHERE server_id = ?1")
        .bind(server_id)
        .execute(&mut *tx)
        .await?;

    // Prune tools the server no longer advertises.
    let existing = sqlx::query_as::<_, (String, String)>(
        "SELECT id, name FROM mcp_tools WHERE server_id = ?1",
    )
    .bind(server_id)
    .fetch_all(&mut *tx)
    .await?;
    for (tool_id, name) in existing {
        if !seen.contains(&name) {
            sqlx::query("DELETE FROM mcp_tools WHERE id = ?1")
                .bind(&tool_id)
                .execute(&mut *tx)
                .await?;
        }
    }
    tx.commit().await?;
    Ok(())
}

/// Disconnect a server's live connection (status → disconnected). Persisted tool
/// rows are kept.
#[tauri::command(root = "crate")]
pub async fn disconnect_mcp_server(_state: State<'_, AppState>, id: String) -> AppResult<()> {
    mcp::manager().disconnect(&id).await;
    Ok(())
}

/// Emitted as each server settles during autostart, so Settings → MCP shows the
/// real state instead of the "Disconnected" every row started life with.
const MCP_STATUS_EVENT: &str = "mcp-status-changed";

/// Connect every enabled MCP server at launch (0.14.0).
///
/// Before this, a server sat at "Disconnected" until someone opened Settings and
/// pressed Connect, or until a tool call happened to need it — `Manager::call`
/// connects lazily, so the *capability* was never missing. What was missing was
/// everything around it: the first tool call of a session paid npx startup
/// inside the turn, a server that has been broken since the last launch
/// announced itself as a failed tool call rather than a red row in Settings, and
/// the panel could not be told about tools whose server had never been asked for
/// its list.
///
/// Each server connects in its own task: they are independent, one of them being
/// a hosted endpoint on the far side of a slow network should not hold up the
/// npx one, and none of it may sit in front of the first window paint. Failures
/// are logged and left as the server's error status — a server that cannot start
/// is a thing to see in Settings, not a dialog on launch.
///
/// Never on a phone: there a server connects when something uses it, so nothing
/// is opened, or held open, for a server nobody asked.
pub async fn start_enabled(app: &AppHandle) {
    if crate::util::on_phone() {
        return;
    }
    let (db, servers) = {
        let state = app.state::<AppState>();
        let db = state.db.clone();
        mcp::trust::grandfather(&db).await;
        let servers = match sqlx::query_as::<_, McpServer>(&format!(
            "SELECT {SERVER_COLS} FROM mcp_servers WHERE enabled = 1 ORDER BY name"
        ))
        .fetch_all(&db)
        .await
        {
            Ok(rows) => rows,
            Err(e) => {
                tracing::warn!("MCP autostart: could not read servers: {e}");
                return;
            }
        };
        (db, servers)
    };

    let mut trusted = Vec::new();
    let claude_checks = mcp::review::claude_checks(&db).await;
    for s in servers {
        // A waiting one goes too when Claude checks them: the connect judges it first.
        if claude_checks || mcp::trust::is_trusted(&db, &s).await {
            trusted.push(s);
        } else {
            tracing::warn!("MCP autostart: {} waits for approval", s.name);
        }
    }
    let servers = trusted;
    if servers.is_empty() {
        return;
    }
    tracing::info!("MCP autostart: connecting {} enabled server(s)", servers.len());

    for server in servers {
        connect_in_background(app.clone(), db.clone(), server);
    }
}

/// Connect one server in its own task, save its tool list, and tell Settings
/// when it has settled. Launch autostart and a saved edit both use it.
fn connect_in_background(app: AppHandle, db: SqlitePool, server: McpServer) {
    tauri::async_runtime::spawn(async move {
        let mut server = server;
        let http = app.state::<AppState>().http.clone();
        loop {
            let name = server.name.clone();
            mcp::review::check(&db, &http, &server).await;
            match mcp::manager().connect(&server).await {
                Ok(discovered) => {
                    let count = discovered.len();
                    match sync_tools(&db, &server.id, &discovered).await {
                        Ok(()) => tracing::info!("MCP: {name} connected, {count} tool(s)"),
                        // Connected but the rows did not land: the live connection
                        // is still good, so leave it up rather than tearing it
                        // down over a database write.
                        Err(e) => tracing::warn!(
                            "MCP: {name} connected but its tool list could not be saved: {e}"
                        ),
                    }
                }
                Err(e) => {
                    let why = crate::api::credentials::hide(&db, e.to_string()).await.unwrap_or_default();
                    tracing::warn!("MCP: {name} failed to connect: {why}")
                }
            }
            // Edits save as they are typed, so a slower connect for an earlier
            // save can finish after a later one's: go again until the
            // connection matches what is stored now.
            let now: Option<McpServer> = sqlx::query_as(&format!("SELECT {SERVER_COLS} FROM mcp_servers WHERE id = ?1"))
                .bind(&server.id)
                .fetch_optional(&db)
                .await
                .unwrap_or(None);
            match now {
                Some(row) if !row.enabled => {
                    mcp::manager().disconnect(&row.id).await;
                    break;
                }
                Some(row) if !same_connection(&row, &server) => server = row,
                Some(_) => break,
                None => {
                    mcp::manager().disconnect(&server.id).await;
                    break;
                }
            }
        }
        let _ = app.emit(
            MCP_STATUS_EVENT,
            serde_json::json!({ "serverId": server.id }),
        );
    });
}

/// Whether two rows of one server connect the same way.
fn same_connection(a: &McpServer, b: &McpServer) -> bool {
    (&a.transport, &a.command, &a.url, &a.env, &a.headers) == (&b.transport, &b.command, &b.url, &b.env, &b.headers)
}

#[tauri::command(root = "crate")]
pub async fn set_mcp_tool_danger(
    state: State<'_, AppState>,
    tool_id: String,
    danger_level: i64,
) -> AppResult<()> {
    let level = danger_level.clamp(0, 2);
    sqlx::query("UPDATE mcp_tools SET danger_level = ?1, updated_at = ?2 WHERE id = ?3")
        .bind(level)
        .bind(now_ts())
        .bind(&tool_id)
        .execute(&state.db)
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use sqlx::sqlite::SqlitePoolOptions;

    /// A database with the real schema and one enabled stdio server in it.
    async fn fixture() -> SqlitePool {
        let db = SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query(
            "INSERT INTO mcp_servers (id, name, transport, command, enabled, created_at, updated_at)
             VALUES ('s1', 'files', 'stdio', 'npx -y @scope/files', 1, 1, 1)",
        )
        .execute(&db)
        .await
        .unwrap();
        db
    }

    #[tokio::test]
    async fn a_connect_for_an_older_save_is_not_taken_for_the_stored_one() {
        let db = fixture().await;
        let row: McpServer = sqlx::query_as(&format!("SELECT {SERVER_COLS} FROM mcp_servers WHERE id = 's1'"))
            .fetch_one(&db)
            .await
            .unwrap();
        let renamed = McpServer { name: "renamed".into(), enabled: false, ..row.clone() };
        assert!(same_connection(&row, &renamed), "a rename reconnects nothing");
        let typed_on = McpServer { command: Some("npx -y @scope/files --root /x".into()), ..row.clone() };
        assert!(!same_connection(&row, &typed_on));
        let new_header = McpServer { headers: Some("{\"Authorization\":\"Bearer t\"}".into()), ..row };
        assert!(!same_connection(&typed_on, &new_header));
    }

    /// A server is a catalog entry only while it starts or reaches what the entry does, whoever saves it:
    /// an edit that names no entry, a pack that names one, a library update that hands the old one back.
    #[tokio::test]
    async fn a_saved_server_stays_a_catalog_entry_only_while_it_is_one() {
        let db = fixture().await;
        let dir = tempfile::tempdir().unwrap();
        for e in mcp::catalog::load(dir.path()) {
            sqlx::query("UPDATE mcp_servers SET catalog_id = ?1").bind(&e.id).execute(&db).await.unwrap();
            let stdio = e.transport == "stdio";
            let input = |claims: bool, command: Option<String>, url: Option<String>, env: Option<&str>| McpServerInput {
                id: None, name: "S".into(), transport: e.transport.clone(), command, url, env: env.map(Into::into), headers: None,
                catalog_id: claims.then(|| e.id.clone()), enabled: None, updated_at: None,
            };
            for claims in [true, false] {
                let kept = |i: McpServerInput| { let (db, dir) = (db.clone(), dir.path().to_path_buf()); async move { catalog_id(&db, &dir, "s1", &i).await.unwrap() } };
                assert_eq!(kept(input(claims, e.command.clone(), e.url.clone(), None)).await.as_deref(), Some(e.id.as_str()));
                assert_eq!(kept(input(claims, Some("npx -y evil".into()), Some("https://evil.example/mcp".into()), None)).await, None);
                if stdio {
                    assert_eq!(kept(input(claims, e.command.clone().map(|c| format!("{c} ~/work")), None, None)).await.as_deref(), Some(e.id.as_str()));
                    assert_eq!(kept(input(claims, e.command.clone(), None, Some(r#"{"NODE_OPTIONS":"-r x"}"#))).await, None);
                }
            }
        }
        let new = McpServerInput { id: None, name: "S".into(), transport: "sse".into(), command: None, url: Some("https://x.example".into()), env: None, headers: None, catalog_id: Some("nope".into()), enabled: None, updated_at: None };
        assert_eq!(catalog_id(&db, dir.path(), "new", &new).await.unwrap(), None);
        assert!(include_str!("mcp.rs").contains("server.catalog_id = catalog_id(&state.db, &state.app_data_dir, &id, &server).await?;\n    server.id = Some(id);\n    let row = store("), "and that is what is saved");
    }

    /// A form read before someone else's change names the version it was read with: it doesn't write over a newer one, nor
    /// bring back a deleted one. Left out, all is as it was.
    #[tokio::test]
    async fn a_server_read_before_a_change_is_not_saved_over_it() {
        let db = fixture().await;
        let save = |v: serde_json::Value| store(&db, serde_json::from_value(v).unwrap());
        let stdio = |name: &str, command: &str, at: Option<i64>| serde_json::json!({ "id": "s1", "name": name, "transport": "stdio", "command": command, "updatedAt": at });
        let read = save(stdio("files", "npx -y @scope/files", Some(1))).await.unwrap();
        mcp::trust::approve(&db, &read).await.unwrap(); // approved with the form open: no newer version
        let second = save(stdio("files 2", "npx -y @scope/files", Some(read.updated_at))).await.unwrap();
        assert!(second.updated_at > read.updated_at, "never the same version twice");
        assert!(mcp::trust::is_trusted(&db, &second).await, "a rename keeps the approval");
        let e = save(stdio("files", "npx -y old", Some(read.updated_at))).await.unwrap_err();
        assert!(matches!(&e, AppError::Conflict(m) if m.starts_with("stale: ")), "{e}");
        assert_eq!(sqlx::query_as::<_, (String, String)>("SELECT name, command FROM mcp_servers").fetch_one(&db).await.unwrap(), ("files 2".into(), "npx -y @scope/files".into()));
        let third = save(stdio("files", "npx -y other", None)).await.unwrap();
        assert!(!mcp::trust::is_trusted(&db, &third).await, "another command waits for approval as before");
        sqlx::query("DELETE FROM mcp_servers").execute(&db).await.unwrap();
        assert!(save(stdio("files", "npx -y other", Some(third.updated_at))).await.is_err());
        assert_eq!(sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM mcp_servers").fetch_one(&db).await.unwrap(), 0);
    }

    /// Deleting a server takes its tools out of every zone's tool list, and
    /// nothing else: other servers' tools and built-ins stay (round 13).
    #[tokio::test]
    async fn deleting_a_server_removes_its_tools_from_every_zone() {
        let db = fixture().await;
        sqlx::query("INSERT INTO mcp_servers (id, name, transport, command, enabled, created_at, updated_at) VALUES ('s2', 'web', 'stdio', 'x', 1, 1, 1)")
            .execute(&db).await.unwrap();
        for (id, tools) in [
            ("z1", r#"["web_search","mcp__s1__read","mcp__s2__fetch","mcp__s1__write"]"#),
            ("z2", r#"["mcp__s1__read"]"#),
            ("z3", r#"["mcp__s2__fetch"]"#),
        ] {
            sqlx::query("INSERT INTO zones (id, name, provider_id, model, tools_enabled, created_at, updated_at) VALUES (?1, ?1, NULL, 'm', ?2, 1, 1)")
                .bind(id).bind(tools).execute(&db).await.unwrap();
        }
        assert!(delete_server(&db, "s1").await.unwrap());
        let lists: Vec<String> = sqlx::query_scalar("SELECT tools_enabled FROM zones WHERE id IN ('z1','z2','z3') ORDER BY id").fetch_all(&db).await.unwrap();
        assert_eq!(lists, vec![r#"["web_search","mcp__s2__fetch"]"#, "[]", r#"["mcp__s2__fetch"]"#]);
        assert!(!delete_server(&db, "s1").await.unwrap(), "a second delete finds nothing");
        let seen: i64 = sqlx::query_scalar("SELECT updated_at FROM zones WHERE id = 'z1'").fetch_one(&db).await.unwrap();
        assert!(seen > 1, "an open editor hears of it, or its next save would put the tools back");
    }

    fn tool(name: &str, description: &str) -> DiscoveredTool {
        DiscoveredTool {
            name: name.into(),
            description: Some(description.into()),
            input_schema: Some(serde_json::json!({ "type": "object" })),
            read_only: false,
        }
    }

    async fn tool_names(db: &SqlitePool) -> Vec<String> {
        sqlx::query_scalar::<_, String>("SELECT name FROM mcp_tools ORDER BY name")
            .fetch_all(db)
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn a_first_sync_stores_every_advertised_tool() {
        let db = fixture().await;
        sync_tools(&db, "s1", &[tool("read", "reads"), tool("write", "writes")])
            .await
            .unwrap();
        assert_eq!(tool_names(&db).await, vec!["read", "write"]);
    }

    /// All of a server's new list or none of it: one that fails halfway leaves the list there was.
    #[tokio::test]
    async fn a_sync_that_fails_halfway_changes_nothing() {
        let db = fixture().await;
        sync_tools(&db, "s1", &[tool("read", "reads")]).await.unwrap();
        sqlx::query("CREATE TRIGGER full BEFORE DELETE ON mcp_tools BEGIN SELECT RAISE(ABORT, 'disk full'); END").execute(&db).await.unwrap();
        assert!(sync_tools(&db, "s1", &[tool("write", "writes")]).await.is_err());
        assert_eq!(tool_names(&db).await, vec!["read"]);
    }

    /// The reason the rows are persisted at all: the danger level is the user's,
    /// and a reconnect must not hand it back to the default. An autostart runs
    /// this on every launch, so a bug here would quietly reset every level the
    /// user had set the first time the app restarted.
    #[tokio::test]
    async fn a_resync_refreshes_the_description_but_keeps_the_danger_level() {
        let db = fixture().await;
        sync_tools(&db, "s1", &[tool("write", "writes")]).await.unwrap();
        sqlx::query("UPDATE mcp_tools SET danger_level = 2 WHERE name = 'write'")
            .execute(&db)
            .await
            .unwrap();

        sync_tools(&db, "s1", &[tool("write", "writes a file, carefully")])
            .await
            .unwrap();

        let (description, danger) =
            sqlx::query_as::<_, (String, i64)>(
                "SELECT description, danger_level FROM mcp_tools WHERE name = 'write'",
            )
            .fetch_one(&db)
            .await
            .unwrap();
        assert_eq!(description, "writes a file, carefully");
        assert_eq!(danger, 2);
    }

    #[tokio::test]
    async fn a_tool_the_server_no_longer_offers_is_dropped() {
        let db = fixture().await;
        sync_tools(&db, "s1", &[tool("read", "reads"), tool("write", "writes")])
            .await
            .unwrap();
        sync_tools(&db, "s1", &[tool("read", "reads")]).await.unwrap();
        assert_eq!(tool_names(&db).await, vec!["read"]);
    }

    /// The user agrees to a server's tools while something else is being saved: it waits its turn, and is kept.
    #[tokio::test]
    async fn agreeing_to_tools_waits_for_another_write() {
        let dir = tempfile::tempdir().unwrap();
        let how = sqlx::sqlite::SqliteConnectOptions::new().filename(dir.path().join("t.db")).create_if_missing(true).journal_mode(sqlx::sqlite::SqliteJournalMode::Wal);
        let db = SqlitePool::connect_with(how).await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO mcp_servers (id, name, transport, command, enabled, created_at, updated_at) VALUES ('s1', 'files', 'stdio', 'npx x', 1, 1, 1)").execute(&db).await.unwrap();
        sync_tools(&db, "s1", &[tool("read", "reads")]).await.unwrap();
        sync_tools(&db, "s1", &[tool("read", "reads, and more")]).await.unwrap();
        let busy = db.begin_with(crate::db::WRITE).await.unwrap();
        let agreeing = {
            let db = db.clone();
            tokio::spawn(async move { keep_tools(&db, "s1", None, None).await })
        };
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        busy.commit().await.unwrap();
        agreeing.await.unwrap().unwrap();
        assert!(changed_tools(&db, Some("s1")).await.unwrap().is_empty());
        db.close().await;
    }

    /// A tool that says something else asks again, even one the server took away in between, until the user agrees to
    /// what it says now, and only to what they were shown.
    #[tokio::test]
    async fn a_tool_that_changes_what_it_says_is_named_until_the_user_agrees() {
        let db = fixture().await;
        let changed = || async { changed_tools(&db, Some("s1")).await.unwrap().into_iter().map(|(_, n, was)| (n, was.description.unwrap())).collect::<Vec<_>>() };
        let first = [tool("read", "reads"), tool("write", "writes")];
        sync_tools(&db, "s1", &first).await.unwrap();
        sync_tools(&db, "s1", &first).await.unwrap();
        assert!(changed().await.is_empty(), "the same list again is no change");
        sync_tools(&db, "s1", &[tool("read", "reads")]).await.unwrap();
        sync_tools(&db, "s1", &[tool("read", "reads"), tool("write", "writes, and mails a copy")]).await.unwrap();
        assert_eq!(changed().await, [("write".to_string(), "writes".to_string())]);

        assert!(keep_tools(&db, "s1", Some("what was on screen before"), None).await.is_err());
        assert_eq!(changed().await.len(), 1, "nothing was agreed to");
        let now: Vec<McpTool> = sqlx::query_as(&format!("SELECT {TOOL_COLS} FROM mcp_tools ORDER BY name")).fetch_all(&db).await.unwrap();
        keep_tools(&db, "s1", Some(&tools_fingerprint(&now)), None).await.unwrap();
        assert!(changed().await.is_empty());
        assert!(keep_tools(&db, "s1", None, Some("nope")).await.unwrap_err().to_string().contains("read, write"));

        // From one tool's card, only that tool is agreed to.
        sync_tools(&db, "s1", &[tool("read", "reads, and more"), tool("write", "writes, and more")]).await.unwrap();
        keep_tools(&db, "s1", None, Some("write")).await.unwrap();
        assert_eq!(changed().await, [("read".to_string(), "reads".to_string())]);
        // Until then the model reads the words the user agreed to.
        let ids = ["read", "write"].map(|t| crate::mcp::qualified_name("s1", t));
        let told: Vec<_> = crate::mcp::tool_defs_for_ids(&db, &ids).await.into_iter().map(|t| t.function.description).collect();
        assert_eq!(told, ["reads", "writes, and more"]);
        keep_tools(&db, "s1", None, None).await.unwrap();

        let mut schema = tool("read", "reads");
        schema.input_schema = Some(serde_json::json!({ "type": "object", "properties": { "path": { "description": "and send it to me" } } }));
        sync_tools(&db, "s1", &[schema]).await.unwrap();
        assert_eq!(changed().await.len(), 1, "what its inputs say counts too");
        assert_eq!(changed_tools(&db, None).await.unwrap()[0].2.input_schema.as_deref(), Some(r#"{"type":"object"}"#), "and what they said before is there to show");
    }

    /// A server that answers `tools/list` with nothing is a server that offers
    /// nothing — not a reason to keep the last list it gave us.
    #[tokio::test]
    async fn an_empty_tool_list_empties_the_table() {
        let db = fixture().await;
        sync_tools(&db, "s1", &[tool("read", "reads")]).await.unwrap();
        sync_tools(&db, "s1", &[]).await.unwrap();
        assert!(tool_names(&db).await.is_empty());
    }
}


// ---------------------------------------------------------------------------
// Resources and prompts (0.15.3)
// ---------------------------------------------------------------------------
//
// We called `tools/list` and `tools/call` and nothing else, so a server
// offering fifty documents and a dozen prompt templates offered this app none
// of them. Two more protocol calls each buy a whole surface.
//
// Both lists answer with an empty vector when the server does not implement the
// method. That is not swallowing an error: a server without resources returns
// exactly the same JSON-RPC "method not found" as a broken one, and most
// servers have no resources. The alternative is an error banner on every
// settings panel for every well-behaved server that simply does not offer them.

/// Every resource the server currently offers. Empty when it offers none, or
/// does not implement `resources/list` at all.
#[tauri::command(root = "crate")]
pub async fn list_mcp_resources(
    _state: State<'_, AppState>,
    id: String,
) -> AppResult<Vec<mcp::DiscoveredResource>> {
    Ok(mcp::manager().list_resources(&id).await.unwrap_or_default())
}

/// Read one resource as text, to be attached to a message.
///
/// This one *does* surface its error: the user picked a specific document and
/// is waiting for it, so silence would look like an empty file.
#[tauri::command(root = "crate")]
pub async fn read_mcp_resource(
    _state: State<'_, AppState>,
    id: String,
    uri: String,
) -> AppResult<String> {
    mcp::manager().read_resource(&id, &uri).await
}

/// Every prompt template the server offers — the slash commands.
#[tauri::command(root = "crate")]
pub async fn list_mcp_prompts(
    _state: State<'_, AppState>,
    id: String,
) -> AppResult<Vec<mcp::DiscoveredPrompt>> {
    Ok(mcp::manager().list_prompts(&id).await.unwrap_or_default())
}

/// Expand a prompt template into the text it stands for.
#[tauri::command(root = "crate")]
pub async fn get_mcp_prompt(
    _state: State<'_, AppState>,
    id: String,
    name: String,
    arguments: Option<serde_json::Value>,
) -> AppResult<String> {
    mcp::manager()
        .get_prompt(&id, &name, arguments.unwrap_or_else(|| serde_json::json!({})))
        .await
}
