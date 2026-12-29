//! Named secrets for tool runs (docs/designs/secrets.md).
//!
//! The user saves `GITHUB_TOKEN = ghp_…`; the model only ever reads and writes
//! `<secret:GITHUB_TOKEN>`. [`prepare`] fills the value into a tool call's
//! arguments just before it runs (only for the tools in [`substitutes`], only a
//! name the zone allows, never in a guest's turn), and [`Loaded::redact`] turns
//! every stored value back into its placeholder in what the tool returned,
//! before the model, the window, history, events or exports see it.
//!
//! Values live in `secret_store` (the keychain on macOS); only the names sit in
//! the `settings` table. With no secrets saved every function here is a no-op.

use crate::error::{AppError, AppResult};
use base64::Engine;
use serde_json::Value;
use sqlx::SqlitePool;
use std::sync::{Arc, LazyLock, RwLock};

/// `settings` row holding the names, a JSON array. Never the values.
pub const NAMES_KEY: &str = "user_secrets";
/// Shorter text is never hidden: it would redact ordinary words out of every result.
const MIN_LEN: usize = 4;
/// What a new or changed value needs. Hiding shows where a value is, so a short one can be found
/// by printing every possibility; older, shorter ones keep working.
const MIN_NEW: usize = 8;
/// A multi-line value is hidden line by line too; a shorter line could be ordinary text.
const MIN_LINE: usize = 16;
const MAX_LEN: usize = 8192;

fn store_key(name: &str) -> String {
    format!("user_secret:{name}")
}

fn placeholder(name: &str) -> String {
    format!("<secret:{name}>")
}

static PLACEHOLDER: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"<secret:([A-Za-z0-9_]+)>").unwrap());

/// Upper-case letters, digits and `_`, starting with a letter, up to 64.
pub fn normalise_name(raw: &str) -> AppResult<String> {
    let n = raw.trim().to_uppercase();
    let ok = n.len() <= 64
        && n.starts_with(|c: char| c.is_ascii_uppercase())
        && n.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_');
    if ok {
        Ok(n)
    } else {
        Err(AppError::Invalid(format!(
            "\"{}\" can't be a secret name: use letters, digits and _, starting with a letter (like GITHUB_TOKEN)",
            raw.trim()
        )))
    }
}

fn check_value(v: &str) -> AppResult<String> {
    // A pasted value often carries the line break after it.
    let v = v.trim_end_matches(['\n', '\r']);
    if v.chars().count() < MIN_NEW {
        return Err(AppError::Invalid(format!("a secret's value needs at least {MIN_NEW} characters: an agent could find a shorter one by trying every possibility")));
    }
    if v.len() > MAX_LEN {
        return Err(AppError::Invalid("a secret's value can be at most 8 KB".into()));
    }
    Ok(v.to_string())
}

/// An error is not "none saved": the next save would write the list without the others.
pub async fn names(db: &SqlitePool) -> AppResult<Vec<String>> {
    let raw: Option<String> = sqlx::query_scalar("SELECT value FROM settings WHERE key = ?1").bind(NAMES_KEY).fetch_optional(db).await?;
    Ok(raw.map(|r| serde_json::from_str(&r)).transpose()?.unwrap_or_default())
}

/// Held from reading the names to writing them back: two changes at once would lose one's.
static CHANGING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

async fn save_names(db: &SqlitePool, names: &[String]) -> AppResult<()> {
    sqlx::query("INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value")
        .bind(NAMES_KEY)
        .bind(serde_json::to_string(names).unwrap_or_default())
        .execute(db)
        .await?;
    reload(db).await;
    Ok(())
}

/// Save a new secret, or a new value for one that exists. → the names.
pub async fn add(db: &SqlitePool, name: &str, value: &str) -> AppResult<Vec<String>> {
    let name = normalise_name(name)?;
    let value = check_value(value)?;
    let _one = CHANGING.lock().await;
    let mut all = names(db).await?;
    crate::secret_store::set(db, &store_key(&name), &value).await?;
    if !all.contains(&name) {
        all.push(name);
        all.sort();
    }
    save_names(db, &all).await?;
    Ok(all)
}

/// Rename and/or give a new value. A rename follows into every zone's allow list.
pub async fn update(db: &SqlitePool, name: &str, rename: Option<&str>, value: Option<&str>) -> AppResult<Vec<String>> {
    let name = normalise_name(name)?;
    let _one = CHANGING.lock().await;
    let mut all = names(db).await?;
    if !all.contains(&name) {
        return Err(AppError::NotFound(format!("no secret named {name}")));
    }
    // Both looked at before either is done: a refused rename changes nothing.
    let value = value.map(check_value).transpose()?;
    let rename = rename.map(normalise_name).transpose()?.filter(|to| *to != name);
    if let Some(to) = rename {
        if all.contains(&to) {
            return Err(AppError::Invalid(format!("there is already a secret named {to}")));
        }
        let v = match value {
            Some(v) => v,
            None => crate::secret_store::get(db, &store_key(&name)).await?.ok_or_else(|| AppError::Invalid(format!("{name} has no value any more: give it a new one first")))?,
        };
        crate::secret_store::set(db, &store_key(&to), &v).await?;
        crate::secret_store::delete(db, &store_key(&name)).await?;
        all.retain(|n| n != &name);
        all.push(to.clone());
        all.sort();
        save_names(db, &all).await?;
        rewrite_zone_lists(db, &name, Some(&to)).await?;
    } else if let Some(v) = value {
        crate::secret_store::set(db, &store_key(&name), &v).await?;
        reload(db).await;
    }
    Ok(all)
}

pub async fn remove(db: &SqlitePool, name: &str) -> AppResult<Vec<String>> {
    let name = normalise_name(name)?;
    let _one = CHANGING.lock().await;
    let mut all = names(db).await?;
    crate::secret_store::delete(db, &store_key(&name)).await?;
    all.retain(|n| n != &name);
    save_names(db, &all).await?;
    // Else a later secret of the same name would inherit the old one's zones.
    rewrite_zone_lists(db, &name, None).await?;
    Ok(all)
}

async fn rewrite_zone_lists(db: &SqlitePool, from: &str, to: Option<&str>) -> AppResult<()> {
    let mut tx = db.begin_with(crate::db::WRITE).await?;
    let rows: Vec<(String, String)> = sqlx::query_as("SELECT id, tool_config FROM zones WHERE tool_config LIKE ?1")
        .bind(format!("%\"{from}\"%"))
        .fetch_all(&mut *tx)
        .await?;
    for (id, tc) in rows {
        let Ok(mut v) = serde_json::from_str::<Value>(&tc) else { continue };
        let Some(list) = v.get_mut("secrets").and_then(Value::as_array_mut) else { continue };
        let before = list.len();
        list.retain(|n| n.as_str() != Some(from));
        if list.len() == before {
            continue;
        }
        if let Some(t) = to {
            list.push(Value::from(t));
        }
        // `updated_at` too: by it an open editor takes the change in, or its next save would put the old list back.
        sqlx::query("UPDATE zones SET tool_config = ?1, updated_at = MAX(?3, updated_at + 1) WHERE id = ?2").bind(v.to_string()).bind(id).bind(crate::commands::now_ts()).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(())
}

/// The names a zone may have filled in: its tool config's `secrets` array.
pub fn allowed(zone_config: &Value) -> Vec<String> {
    zone_config
        .get("secrets")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_uppercase)).collect())
        .unwrap_or_default()
}

/// `tool_config` with `stored`'s `secrets` list in place of its own: ticking a secret for a
/// zone is the user's, in the zone's settings, so a write by anyone else keeps what is there.
pub fn keep_list(tool_config: &str, stored: &str) -> String {
    let Ok(Value::Object(mut m)) = serde_json::from_str::<Value>(tool_config) else { return tool_config.to_string() };
    let mine = serde_json::from_str::<Value>(stored).ok().and_then(|v| v.get("secrets").cloned());
    if m.get("secrets") == mine.as_ref() {
        return tool_config.to_string();
    }
    match mine {
        Some(list) => m.insert("secrets".into(), list),
        None => m.remove("secrets"),
    };
    Value::Object(m).to_string()
}

/// [`keep_list`] against the zone as it is saved here (none yet: no secrets).
pub async fn keep_zone_list(db: impl sqlx::SqliteExecutor<'_>, zone_id: &str, tool_config: Option<&str>) -> AppResult<String> {
    let stored: Option<String> = sqlx::query_scalar("SELECT tool_config FROM zones WHERE id = ?1").bind(zone_id).fetch_optional(db).await?;
    Ok(keep_list(tool_config.unwrap_or("{}"), stored.as_deref().unwrap_or_default()))
}

/// The prompt line naming the secrets this zone may use; None when there are none.
pub async fn prompt_line(db: &SqlitePool, tool_config: &str) -> Option<String> {
    let zone: Value = serde_json::from_str(tool_config).unwrap_or(Value::Null);
    let ok = allowed(&zone);
    let usable: Vec<String> = names(db).await.unwrap_or_default().into_iter().filter(|n| ok.contains(n)).collect();
    if usable.is_empty() {
        return None;
    }
    Some(format!(
        "Saved secrets you can use: {}. Write `<secret:NAME>` where the value belongs in a shell command or its env, \
         code you run, an http_request header or body, a terminal, or an MCP tool's arguments; it is filled in when \
         the tool runs. You never see the values: results show `<secret:NAME>` instead. Don't ask the user for them, \
         and don't try to print, encode or send them anywhere they weren't meant for.",
        usable.iter().map(|n| placeholder(n)).collect::<Vec<_>>().join(", ")
    ))
}

/// Tools whose arguments get values. Others keep a placeholder as plain text,
/// so writing docs that mention `<secret:X>` stays literal.
pub fn substitutes(tool: &str) -> bool {
    crate::mcp::is_mcp_tool(tool)
        || matches!(tool, "bash" | "wsl_exec" | "execute_code" | "http_request" | "terminal_start" | "terminal_write")
}

// ─── Loaded values and redaction ──────────────────────────────────────────

#[derive(Default)]
pub struct Loaded {
    values: Vec<(String, String)>,
    /// Saved, but not readable now: name and why. No name: the list itself, so it may be any.
    unread: Vec<(String, String)>,
    /// (text to hide, its placeholder), longest first so a value inside another's encoding goes last.
    variants: Vec<(String, String)>,
}

static CACHE: RwLock<Option<Arc<Loaded>>> = RwLock::new(None);
/// Every value since the app started, those of now first: a terminal opened before one changed still holds the old one.
static EVER: RwLock<Option<Arc<Loaded>>> = RwLock::new(None);

/// What a terminal's output must not show ([`EVER`]), for its reader, on a task of its own.
pub fn current() -> Arc<Loaded> {
    EVER.read().ok().and_then(|c| c.clone()).unwrap_or_default()
}

fn keep(l: Arc<Loaded>) {
    if let Ok(mut ever) = EVER.write() {
        let mut values = l.values.clone();
        values.extend(ever.iter().flat_map(|e| &e.values).filter(|v| !l.values.contains(v)).cloned());
        *ever = Some(Arc::new(Loaded::from_values(values)));
    }
    if let Ok(mut c) = CACHE.write() {
        *c = Some(l);
    }
}

#[cfg(test)]
pub fn set_current(values: &[(&str, &str)]) {
    let values = values.iter().map(|(n, v)| (n.to_string(), v.to_string())).collect();
    keep(Arc::new(Loaded::from_values(values)));
}

/// encodeURIComponent's set: everything but A-Z a-z 0-9 - _ . ! ~ * ' ( ).
const URI: &percent_encoding::AsciiSet = &percent_encoding::NON_ALPHANUMERIC
    .remove(b'-').remove(b'_').remove(b'.').remove(b'!').remove(b'~').remove(b'*').remove(b'\'').remove(b'(').remove(b')');

impl Loaded {
    pub fn from_values(values: Vec<(String, String)>) -> Self {
        let mut variants: Vec<(String, String)> = Vec::new();
        for (name, v) in &values {
            let b64 = base64::engine::general_purpose::STANDARD.encode(v);
            // Results are JSON: a value with a quote or backslash appears escaped.
            let escaped = |s: &str| serde_json::to_string(s).map(|j| j[1..j.len() - 1].to_string()).unwrap_or_default();
            let mut forms = vec![
                v.clone(),
                escaped(v),
                b64.clone(),
                b64.trim_end_matches('=').to_string(),
                base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(v),
                percent_encoding::utf8_percent_encode(v, URI).to_string(),
            ];
            // `read` numbers lines and `grep` prefixes them, so a key file never shows as one block.
            // `-----BEGIN …-----` is the same in everyone's key.
            for l in v.lines().map(str::trim).filter(|l| v.contains('\n') && l.chars().count() >= MIN_LINE && !l.starts_with("-----")) {
                forms.extend([l.to_string(), escaped(l)]);
            }
            for f in forms {
                if f.chars().count() >= MIN_LEN && !variants.iter().any(|(x, _)| x == &f) {
                    variants.push((f, placeholder(name)));
                }
            }
        }
        variants.sort_by(|a, b| b.0.len().cmp(&a.0.len()));
        Loaded { values, unread: vec![], variants }
    }

    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    pub fn redact(&self, s: &str) -> String {
        let mut out = s.to_string();
        for (v, ph) in &self.variants {
            if out.contains(v.as_str()) {
                out = out.replace(v.as_str(), ph);
            }
        }
        out
    }

    fn value(&self, name: &str) -> Option<&str> {
        self.values.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
    }

    /// The longest tail of `s` that could be the start of a hidden value.
    fn held_tail(&self, s: &str) -> usize {
        let max = self.variants.first().map_or(0, |(v, _)| v.len());
        let mut best = 0;
        for (i, _) in s.char_indices().rev() {
            let tail = &s[i..];
            if tail.len() >= max {
                break;
            }
            if self.variants.iter().any(|(v, _)| v.starts_with(tail)) {
                best = tail.len();
            }
        }
        best
    }
}

/// Every saved value, cached until one changes; one that couldn't be read is looked for again each time.
pub async fn loaded(db: &SqlitePool) -> Arc<Loaded> {
    // Tests share the process but not a database, so there only [`set_current`] fills the cache.
    if !cfg!(test) {
        if let Some(l) = CACHE.read().ok().and_then(|c| c.clone()).filter(|l| l.unread.is_empty()) {
            return l;
        }
    }
    reload(db).await
}

/// Read every value again. Called when one changes; the old set hides until the new one is in.
async fn reload(db: &SqlitePool) -> Arc<Loaded> {
    let (mut values, mut unread) = (Vec::new(), Vec::new());
    let names = names(db).await.unwrap_or_else(|e| {
        // The old set goes on hiding, and the next call looks again.
        values = CACHE.read().ok().and_then(|c| c.as_ref().map(|l| l.values.clone())).unwrap_or_default();
        unread.push((String::new(), e.to_string()));
        Vec::new()
    });
    for n in names {
        match crate::secret_store::get(db, &store_key(&n)).await {
            Ok(Some(v)) => values.push((n, v)),
            Ok(None) => {}
            Err(e) => unread.push((n, e.to_string())),
        }
    }
    let l = Arc::new(Loaded { unread, ..Loaded::from_values(values) });
    if !cfg!(test) {
        keep(l.clone());
    }
    l
}

/// Redacts output that arrives in pieces: a value split across two pieces is
/// still caught, because a tail that could begin one is held for the next.
pub struct Stream {
    set: Arc<Loaded>,
    held: String,
}

impl Stream {
    pub fn new(set: Arc<Loaded>) -> Self {
        Stream { set, held: String::new() }
    }

    /// [`Self::push`] with the values up to now: a long-lived stream outlives changes to them.
    pub fn push_current(&mut self, chunk: &str) -> String {
        self.set = current();
        self.push(chunk)
    }

    pub fn push(&mut self, chunk: &str) -> String {
        let joined = std::mem::take(&mut self.held) + chunk;
        if self.set.is_empty() {
            return joined;
        }
        let mut out = self.set.redact(&joined);
        let keep = self.set.held_tail(&out);
        self.held = out.split_off(out.len() - keep);
        out
    }

    /// The end of the output: whatever was held goes out.
    pub fn finish(&mut self) -> String {
        std::mem::take(&mut self.held)
    }
}

tokio::task_local! {
    /// The values a running tool call must keep out of what it writes: set by
    /// the turn around `tools::dispatch`, read where output is cut or parked.
    static ACTIVE: Arc<Loaded>;
}

pub async fn scope<F: std::future::Future>(set: Arc<Loaded>, f: F) -> F::Output {
    ACTIVE.scope(set, f).await
}

/// `s` redacted with the running call's values; unchanged outside a tool call.
pub fn redact_active(s: &str) -> String {
    ACTIVE.try_with(|l| l.redact(s)).unwrap_or_else(|_| s.to_string())
}

/// [`redact_active`] for text that was not read to its end: half a value there goes too.
pub fn redact_active_cut(s: &str) -> String {
    ACTIVE.try_with(|l| {
        // A character split by the end hides that the rest is a value's start.
        let mut out = l.redact(s.trim_end_matches('\u{fffd}'));
        out.truncate(out.len() - l.held_tail(&out));
        out
    }).unwrap_or_else(|_| s.to_string())
}

// ─── Substitution ─────────────────────────────────────────────────────────

/// The arguments to run `tool` with: placeholders filled in where allowed.
/// Err is the refusal to return instead of running (nothing ran).
pub fn prepare(set: &Loaded, tool: &str, arguments: &str, allowed: &[String], guest: bool) -> Result<String, String> {
    if !arguments.contains("<secret:") || !substitutes(tool) {
        return Ok(arguments.to_string());
    }
    let Ok(mut args) = serde_json::from_str::<Value>(arguments) else { return Ok(arguments.to_string()) };
    let mut wanted: Vec<String> = Vec::new();
    collect(&args, &mut wanted);
    if wanted.is_empty() {
        return Ok(arguments.to_string());
    }
    let refuse = |msg: String| Err(serde_json::json!({ "error": msg, "error_kind": "denied" }).to_string());
    if guest {
        return refuse("Saved secrets are never filled in for a guest's message in a shared chat, or in the chat of a board someone else shares, so this didn't run. Do it without the secret, or ask the host.".into());
    }
    for n in &wanted {
        let unread = set.unread.iter().find(|(u, _)| u == n || u.is_empty());
        if set.value(n).is_none() && unread.is_none() {
            let have: Vec<&str> = set.values.iter().map(|(n, _)| n.as_str()).filter(|n| allowed.iter().any(|a| a == n)).collect();
            return refuse(format!(
                "There is no saved secret named {n}, so this didn't run. {}",
                if have.is_empty() { "This zone has none to use.".to_string() } else { format!("This zone can use: {}.", have.join(", ")) }
            ));
        }
        if !allowed.iter().any(|a| a == n) {
            return refuse(format!(
                "This zone isn't allowed to use the secret {n}, so this didn't run. The user can allow it in the zone's settings, under Secrets."
            ));
        }
        if let Some((_, why)) = unread.filter(|_| set.value(n).is_none()) {
            return refuse(format!("The secret {n} is saved but couldn't be read, so this didn't run. Tell the user: {why}"));
        }
    }
    fill(&mut args, set);
    Ok(args.to_string())
}

fn collect(v: &Value, out: &mut Vec<String>) {
    match v {
        Value::String(s) => {
            for c in PLACEHOLDER.captures_iter(s) {
                let n = c[1].to_uppercase();
                if !out.contains(&n) {
                    out.push(n);
                }
            }
        }
        Value::Array(a) => a.iter().for_each(|x| collect(x, out)),
        Value::Object(o) => o.values().for_each(|x| collect(x, out)),
        _ => {}
    }
}

fn fill(v: &mut Value, set: &Loaded) {
    match v {
        Value::String(s) => {
            if s.contains("<secret:") {
                *s = PLACEHOLDER
                    .replace_all(s, |c: &regex::Captures| set.value(&c[1].to_uppercase()).unwrap_or(&c[0]).to_string())
                    .into_owned();
            }
        }
        Value::Array(a) => a.iter_mut().for_each(|x| fill(x, set)),
        Value::Object(o) => o.values_mut().for_each(|x| fill(x, set)),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn set() -> Loaded {
        Loaded::from_values(vec![("DEMO".into(), "hunter2-xyz".into()), ("QUOTE".into(), "a\"b\\c-long".into())])
    }
    fn allow() -> Vec<String> {
        vec!["DEMO".into(), "QUOTE".into()]
    }

    #[test]
    fn fills_shell_env_http_and_mcp_arguments() {
        let s = set();
        let bash = prepare(&s, "bash", &json!({"command": "echo <secret:DEMO>", "env": {"TOKEN": "<secret:demo>"}}).to_string(), &allow(), false).unwrap();
        let v: Value = serde_json::from_str(&bash).unwrap();
        assert_eq!(v["command"], "echo hunter2-xyz");
        assert_eq!(v["env"]["TOKEN"], "hunter2-xyz");
        let http = prepare(&s, "http_request", &json!({"url": "https://x", "headers": {"Authorization": "Bearer <secret:QUOTE>"}}).to_string(), &allow(), false).unwrap();
        let v: Value = serde_json::from_str(&http).unwrap();
        assert_eq!(v["headers"]["Authorization"], "Bearer a\"b\\c-long", "a quote in the value survives JSON");
        let mcp = prepare(&s, "mcp__db__query", &json!({"dsn": ["pg://u:<secret:DEMO>@h"]}).to_string(), &allow(), false).unwrap();
        assert!(mcp.contains("pg://u:hunter2-xyz@h"));
    }

    #[test]
    fn other_tools_keep_the_placeholder_as_text() {
        let a = json!({"path": "README.md", "content": "set <secret:DEMO>"}).to_string();
        assert_eq!(prepare(&set(), "write", &a, &allow(), false).unwrap(), a);
    }

    #[test]
    fn a_zone_without_access_a_missing_name_and_a_guest_are_refused() {
        let a = json!({"command": "echo <secret:DEMO>"}).to_string();
        let e = prepare(&set(), "bash", &a, &[], false).unwrap_err();
        assert!(e.contains("isn't allowed to use the secret DEMO") && e.contains("didn't run"), "{e}");
        let e = prepare(&set(), "bash", &json!({"command": "<secret:NOPE>"}).to_string(), &allow(), false).unwrap_err();
        assert!(e.contains("no saved secret named NOPE"), "{e}");
        let e = prepare(&set(), "bash", &a, &allow(), true).unwrap_err();
        assert!(e.contains("guest"), "{e}");
        assert!(!e.contains("hunter2"));
    }

    #[test]
    fn redacts_the_value_and_its_cheap_encodings() {
        let s = set();
        let b64 = base64::engine::general_purpose::STANDARD.encode("hunter2-xyz");
        let out = s.redact(&format!("a hunter2-xyz b {b64} c hunter2-xyz"));
        assert_eq!(out, "a <secret:DEMO> b <secret:DEMO> c <secret:DEMO>");
        // As it appears inside a JSON result.
        let json = json!({"stdout": "a\"b\\c-long"}).to_string();
        assert_eq!(s.redact(&json), r#"{"stdout":"<secret:QUOTE>"}"#);
        assert_eq!(s.redact("x=a%22b%5Cc-long"), "x=<secret:QUOTE>");
        assert_eq!(Loaded::default().redact("hunter2-xyz"), "hunter2-xyz", "no secrets: unchanged");
    }

    #[test]
    fn a_value_split_across_chunks_is_still_redacted() {
        let mut st = Stream::new(Arc::new(set()));
        let mut seen = String::new();
        for chunk in ["out: hun", "ter", "2-x", "yz done\nhunter", "2-xyz"] {
            seen += &st.push(chunk);
        }
        seen += &st.finish();
        assert_eq!(seen, "out: <secret:DEMO> done\n<secret:DEMO>");
        let mut st = Stream::new(Arc::new(set()));
        assert_eq!(st.push("hun"), "", "a possible start is held");
        assert_eq!(st.push("gry"), "hungry", "and let go once it can't be one");
    }

    #[tokio::test]
    async fn a_bash_run_gets_the_value_and_its_result_shows_the_placeholder() {
        let s = Arc::new(set());
        let args = prepare(&s, "bash", &json!({"command": "echo \"[$T] <secret:DEMO>\"", "env": {"T": "<secret:DEMO>"}}).to_string(), &allow(), false).unwrap();
        let args: Value = serde_json::from_str(&args).unwrap();
        // Outside a call's scope nothing is hidden: the command really got the value, twice.
        let raw = crate::tools::shell::run(&args, &json!({}), None, None).await.unwrap();
        assert!(raw.contains("[hunter2-xyz] hunter2-xyz"), "{raw}");
        assert!(s.redact(&raw).contains("[<secret:DEMO>] <secret:DEMO>"));
        // Inside it (as the turn runs it), the result is already clean.
        let out = scope(s.clone(), crate::tools::shell::run(&args, &json!({}), None, None)).await.unwrap();
        assert!(out.contains("[<secret:DEMO>] <secret:DEMO>") && !out.contains("hunter2"), "{out}");
    }

    #[tokio::test]
    async fn output_cut_to_its_tail_hides_a_value_split_by_the_cut() {
        let s = Arc::new(set());
        // The cut keeps the last MAX_RETURN_CHARS characters: put the value across it.
        let tail = "x".repeat(crate::tools::shell::MAX_RETURN_CHARS - 5);
        let text = format!("{}hunter2-xyz{tail}", "a".repeat(100));
        let (kept, file) = scope(s, async { crate::tools::shell::spill(&text, "secret-test", Some("secret-t")) }).await;
        assert!(!kept.contains("2-xyz") && !kept.contains("hunter"), "no half value at the edge");
        let parked = std::fs::read_to_string(file.expect("parked").unwrap()).unwrap();
        assert!(parked.contains("<secret:DEMO>") && !parked.contains("hunter2"), "the parked file is redacted too");
    }

    #[tokio::test]
    async fn a_result_cut_in_the_middle_hides_a_value_split_by_the_cut() {
        let half = crate::tools::shell::MAX_RETURN_CHARS / 2;
        let text = format!("{}hunter2-xyz{}", "a".repeat(half - 5), "b".repeat(half * 3));
        let out = scope(Arc::new(set()), async { crate::mcp::fit(text, "secret-test", "secret-t") }).await;
        let _ = std::fs::remove_file(out.split("saved to ").nth(1).and_then(|r| r.split(';').next()).unwrap());
        assert!(!out.contains("hunte"), "{}", &out[half - 20..half + 40]);
    }

    #[test]
    fn names_follow_the_rules() {
        assert_eq!(normalise_name(" github_token ").unwrap(), "GITHUB_TOKEN");
        assert!(normalise_name("1ABC").is_err());
        assert!(normalise_name("A-B").is_err());
        assert_eq!(check_value("abcdefgh\n").unwrap(), "abcdefgh");
    }

    #[test]
    fn a_new_value_needs_eight_characters_and_an_older_shorter_one_still_works() {
        assert!(check_value("1234567").unwrap_err().to_string().contains("at least 8 characters"));
        let old = Loaded::from_values(vec![("PIN".into(), "4071".into())]);
        assert_eq!(old.redact("pin 4071"), "pin <secret:PIN>");
        assert!(prepare(&old, "bash", &json!({"command": "<secret:PIN>"}).to_string(), &["PIN".into()], false).unwrap().contains("4071"));
    }

    #[test]
    fn a_private_key_is_hidden_line_by_line() {
        let (a, b) = ("MIIEvQIBADANBgkqhkiG9w0BAQEFAASC", "BKcwggSjAgEAAoIBAQC7\"quoted\"line");
        let s = Loaded::from_values(vec![("KEY".into(), format!("-----BEGIN PRIVATE KEY-----\n{a}\n{b}\nshort\n-----END PRIVATE KEY-----\n"))]);
        let numbered = json!({ "content": format!("1|-----BEGIN PRIVATE KEY-----\n2|{a}\n3|{b}\n4|short") }).to_string();
        let out = s.redact(&numbered);
        assert!(!out.contains(a) && !out.contains("AgEAAoIBAQC7"), "{out}");
        assert!(out.contains("BEGIN PRIVATE KEY") && out.contains("short"), "ordinary text stays: {out}");
    }

    #[test]
    fn a_zones_secret_list_stays_as_the_user_ticked_it() {
        let v = |s: String| serde_json::from_str::<Value>(&s).unwrap();
        assert_eq!(v(keep_list(r#"{"a":1,"secrets":["GITHUB_TOKEN"]}"#, "{}")), json!({"a": 1}));
        assert_eq!(v(keep_list(r#"{"a":1,"secrets":["X"]}"#, r#"{"secrets":["MINE"]}"#)), json!({"a": 1, "secrets": ["MINE"]}));
        assert_eq!(v(keep_list("{}", r#"{"secrets":["MINE"]}"#)), json!({"secrets": ["MINE"]}), "leaving it out keeps it");
        assert_eq!(keep_list("", "{}"), "", "what isn't an object carries no list");
    }

    #[tokio::test]
    async fn add_rename_delete_keep_values_out_of_the_database_rows_and_follow_zones() {
        std::env::set_var("MULTIZONE_SECRETS", "db");
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        add(&db, "demo", "s3cret-value").await.unwrap();
        let line = prompt_line(&db, r#"{"secrets":["DEMO"]}"#).await.unwrap();
        assert!(line.contains("<secret:DEMO>") && !line.contains("s3cret-value"), "names only: {line}");
        assert_eq!(prompt_line(&db, "{}").await, None, "a zone with none ticked is told nothing");
        let settings: String = sqlx::query_scalar("SELECT group_concat(value) FROM settings").fetch_one(&db).await.unwrap();
        assert!(!settings.contains("s3cret-value"), "settings hold names only");
        sqlx::query("INSERT INTO zones (id, name, model, tool_config, created_at, updated_at) VALUES ('z', 'Z', 'm', '{\"secrets\":[\"DEMO\"]}', 0, 0)").execute(&db).await.unwrap();
        update(&db, "DEMO", Some("renamed"), None).await.unwrap();
        assert_eq!(names(&db).await.unwrap(), vec!["RENAMED".to_string()]);
        assert_eq!(loaded(&db).await.value("RENAMED"), Some("s3cret-value"));
        let tc: String = sqlx::query_scalar("SELECT tool_config FROM zones WHERE id = 'z'").fetch_one(&db).await.unwrap();
        assert!(tc.contains("RENAMED") && !tc.contains("\"DEMO\""), "{tc}");
        remove(&db, "RENAMED").await.unwrap();
        let tc: String = sqlx::query_scalar("SELECT tool_config FROM zones WHERE id = 'z'").fetch_one(&db).await.unwrap();
        assert!(!tc.contains("RENAMED"), "a deleted secret leaves every zone's list");
        assert!(names(&db).await.unwrap().is_empty());
        assert!(loaded(&db).await.is_empty());
    }

    #[tokio::test]
    async fn a_refused_secret_is_neither_renamed_away_nor_called_missing() {
        use crate::secret_store::fake::{keychain, Mood};
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        save_names(&db, &["DEMO".into()]).await.unwrap();
        for mood in [Mood::Refuses, Mood::Hangs] {
            let f = keychain(mood, &[("user_secret:DEMO", "s3cret-value")]);
            assert!(update(&db, "DEMO", Some("OTHER"), None).await.is_err());
            assert_eq!((f.holds("user_secret:DEMO").as_deref(), f.holds("user_secret:OTHER")), (Some("s3cret-value"), None));
            assert_eq!(names(&db).await.unwrap(), ["DEMO"]);
            let said = prepare(&*loaded(&db).await, "bash", r#"{"command":"echo <secret:DEMO>"}"#, &["DEMO".into()], false).unwrap_err();
            assert!(said.contains("DEMO is saved but couldn't be read") && !said.contains("no saved secret"), "{said}");
            f.mood(Mood::Refuses);
        }
        // Its value is really gone: still no empty one under the new name.
        let f = keychain(Mood::Opens, &[]);
        assert!(update(&db, "DEMO", Some("OTHER"), None).await.unwrap_err().to_string().contains("no value any more"));
        assert_eq!(f.holds("user_secret:OTHER"), None);
        // With a new value typed there is nothing to read.
        let f = keychain(Mood::Refuses, &[("user_secret:DEMO", "s3cret-value")]);
        assert_eq!(update(&db, "DEMO", Some("OTHER"), Some("a-new-value")).await.unwrap(), ["OTHER"]);
        assert_eq!((f.holds("user_secret:DEMO"), f.holds("user_secret:OTHER").as_deref()), (None, Some("a-new-value")));
    }

    /// The list there but unreadable (here: stored as bytes), which is not the same as no list.
    #[tokio::test]
    async fn a_list_that_cant_be_read_is_not_written_over() {
        let db = db().await;
        add(&db, "ONE", "value-one").await.unwrap();
        sqlx::query("UPDATE settings SET value = CAST(value AS BLOB) WHERE key = ?1").bind(NAMES_KEY).execute(&db).await.unwrap();
        assert!(add(&db, "TWO", "value-two").await.is_err());
        assert!(remove(&db, "ONE").await.is_err());
        let said = prepare(&*loaded(&db).await, "bash", r#"{"command":"<secret:ONE>"}"#, &["ONE".into()], false).unwrap_err();
        assert!(said.contains("couldn't be read") && !said.contains("no saved secret"), "{said}");
        sqlx::query("UPDATE settings SET value = CAST(value AS TEXT) WHERE key = ?1").bind(NAMES_KEY).execute(&db).await.unwrap();
        assert_eq!(loaded(&db).await.values, [("ONE".to_string(), "value-one".to_string())]);
    }

    #[tokio::test]
    async fn a_refused_rename_leaves_the_value_sent_with_it_unsaved() {
        let db = db().await;
        add(&db, "ONE", "value-one").await.unwrap();
        add(&db, "TWO", "value-two").await.unwrap();
        for to in ["TWO", "not a name"] {
            assert!(update(&db, "ONE", Some(to), Some("new-value")).await.is_err());
            assert_eq!(loaded(&db).await.value("ONE"), Some("value-one"), "{to}");
        }
        update(&db, "ONE", Some("one"), Some("new-value")).await.unwrap();
        assert_eq!(loaded(&db).await.value("ONE"), Some("new-value"), "the same name is no rename");
    }

    async fn db() -> SqlitePool {
        let db = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        db
    }

    #[tokio::test]
    async fn two_secrets_saved_at_once_are_both_listed() {
        let db = db().await;
        let (a, b) = tokio::join!(add(&db, "ONE", "value-one"), add(&db, "TWO", "value-two"));
        (a.unwrap(), b.unwrap());
        assert_eq!(names(&db).await.unwrap(), ["ONE", "TWO"]);
        let (a, b) = tokio::join!(update(&db, "ONE", Some("UNO"), None), add(&db, "THREE", "value-three"));
        (a.unwrap(), b.unwrap());
        assert_eq!(names(&db).await.unwrap(), ["THREE", "TWO", "UNO"]);
    }

    /// An open editor takes in a change it sees by `updated_at`; without that its next save puts the old list back.
    #[tokio::test]
    async fn a_renamed_secret_shows_as_a_change_to_the_zones_that_use_it() {
        let db = db().await;
        add(&db, "ONE", "value-one").await.unwrap();
        sqlx::query("INSERT INTO zones (id, name, model, tool_config, created_at, updated_at) VALUES ('z', 'Z', 'm', '{\"secrets\":[\"ONE\"],\"x\":1}', 1, 1), ('o', 'O', 'm', '{}', 1, 1)").execute(&db).await.unwrap();
        update(&db, "ONE", Some("UNO"), None).await.unwrap();
        let rows: Vec<(String, String, bool)> = sqlx::query_as("SELECT id, tool_config, updated_at > 1 FROM zones ORDER BY id").fetch_all(&db).await.unwrap();
        assert_eq!(rows, [("o".into(), "{}".into(), false), ("z".into(), "{\"secrets\":[\"UNO\"],\"x\":1}".into(), true)]);
    }
}
