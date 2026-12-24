//! The shell sandbox (computer use, phase 1; docs/SANDBOX.md).
//!
//! On macOS an agent's `bash` and `execute_code` commands run under
//! `sandbox-exec` with a Seatbelt profile: they use the network and read anything
//! but MultiZone's own key files and the places other programs keep theirs
//! (`secret_places`), and write only inside the project, the chat's granted folders, the
//! temp folder and the tool caches a build needs. Children inherit it, so a
//! build's compiler stays inside too. Other systems have no sandbox yet: the
//! command runs as before and its result says so, never that it was fenced.
//!
//! Whether a run is sandboxed: the run's own switch (`sandbox` on an API send),
//! else the zone's `shell_sandbox`, else the app's `shellSandbox`. Both take
//! `unattended` (the default: on for scheduled runs, compete and their
//! sub-agents, off in ordinary chats), `always` or `off`.

use crate::secret_places;
use serde_json::{json, Value};
use sqlx::SqlitePool;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

/// Can this build fence a command at all.
pub const AVAILABLE: bool = cfg!(target_os = "macos");

/// The key `inject_global_tool_config` writes the turn's decision under.
pub const ACTIVE_KEY: &str = "shell_sandbox_active";

/// The zone's own extra writable folders (`toolConfig.shell_sandbox_allow`, an
/// array of absolute paths), set over `POST /api/zones/:id/sandbox-allow`.
pub const ALLOW_KEY: &str = "shell_sandbox_allow";

/// The tools a sandboxed run has fenced on this OS, for the badge and the log.
pub fn wrapped_tools() -> &'static [&'static str] {
    if cfg!(target_os = "macos") {
        &["bash", "execute_code", "terminal_start"]
    } else if cfg!(windows) {
        &["wsl_exec"]
    } else {
        &[]
    }
}

/// What a turn brings to the decision besides the settings.
#[derive(Debug, Clone, Copy, Default)]
pub struct Run {
    /// The run's own switch, which beats every setting.
    pub explicit: Option<bool>,
    /// Nobody is watching: a scheduled run, compete, or a sub-agent of one.
    pub unattended: bool,
    /// Nobody is there to answer, though the sandbox settings don't count it as unattended: a sub-agent of an unattended run that
    /// had the sandbox off. It is off for the sub-agent too, but a question would wait for no one.
    pub alone: bool,
}

/// A chat's latest turn: was it sandboxed, was that by its own switch, was nobody at it.
#[derive(Clone, Copy, Default)]
struct Latest {
    on: bool,
    forced: bool,
    alone: bool,
}

/// The run's switch, else the zone's mode, else the app's.
pub fn decide(zone_mode: Option<&str>, app_mode: Option<&str>, run: Run) -> bool {
    if let Some(on) = run.explicit {
        return on;
    }
    match zone_mode.or(app_mode).unwrap_or("unattended") {
        "always" => true,
        "off" => false,
        _ => run.unattended,
    }
}

/// Each chat's latest decision, so a sub-agent, a consult or a usage-limit
/// continue follows the turn it belongs to. In memory: after a restart they
/// fall back to the settings.
fn last() -> &'static Mutex<HashMap<String, Latest>> {
    static LAST: OnceLock<Mutex<HashMap<String, Latest>>> = OnceLock::new();
    LAST.get_or_init(Default::default)
}

/// The turn `run` brought was sandboxed or not.
pub fn record(chat_id: &str, on: bool, run: Run) {
    let latest = Latest { on, forced: on && run.explicit == Some(true), alone: run.unattended || run.alone };
    last().lock().unwrap_or_else(|e| e.into_inner()).insert(chat_id.to_string(), latest);
}

pub fn last_for(chat_id: &str) -> Option<bool> {
    last().lock().unwrap_or_else(|e| e.into_inner()).get(chat_id).map(|l| l.on)
}

/// What a turn started by this chat's latest one brings: unattended if that was sandboxed, and sandboxed whatever the
/// settings say if that was so by its own switch. Alone if that was.
pub fn following(chat_id: &str) -> Run {
    let l = last().lock().unwrap_or_else(|e| e.into_inner()).get(chat_id).copied().unwrap_or_default();
    Run { explicit: l.forced.then_some(true), unattended: l.on, alone: l.alone }
}

/// What a sub-agent's turn takes from the chat that started it. A compete candidate or reviewer always counts as unattended.
pub async fn inherited(db: &SqlitePool, chat_id: &str) -> Run {
    let row: Option<(Option<String>, Option<String>)> =
        sqlx::query_as("SELECT work_dir, parent_chat_id FROM chats WHERE id = ?1")
            .bind(chat_id)
            .fetch_optional(db)
            .await
            .ok()
            .flatten();
    let Some((work_dir, parent)) = row else { return Run::default() };
    let from = parent.map(|p| following(&p)).unwrap_or_default();
    Run { unattended: from.unattended || work_dir.is_some(), ..from }
}

/// The config for a command the app runs itself on code agents wrote (a goal's or compete's tests): the fence, folders and allowed
/// places a turn of this chat would have.
pub async fn own_run(db: &SqlitePool, chat_id: &str, run: Run) -> Value {
    let zone: Option<Option<String>> =
        sqlx::query_scalar("SELECT z.tool_config FROM chats c JOIN zones z ON z.id = c.zone_id WHERE c.id = ?1").bind(chat_id).fetch_optional(db).await.ok().flatten();
    let mut cfg = zone.flatten().and_then(|t| serde_json::from_str(&t).ok()).filter(Value::is_object).unwrap_or_else(|| json!({}));
    crate::commands::messages::inject_grants(&mut cfg, db, chat_id).await;
    let app_mode = crate::commands::messages::app_settings_str(db, "shellSandbox").await;
    cfg[ACTIVE_KEY] = json!(decide(cfg["shell_sandbox"].as_str(), app_mode.as_deref(), run));
    cfg[secret_places::ALLOW_KEY] = crate::commands::messages::app_settings_value(db, secret_places::SETTING).await;
    cfg
}

/// The folders a sandboxed command may write in. Canonical, because Seatbelt
/// matches real paths (`/tmp` is `/private/tmp`).
pub fn writable_roots(project: Option<&Path>, granted: &[String], home: &Path, temp: &Path) -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();
    if let Some(p) = project {
        roots.push(p.to_path_buf());
        roots.extend(git_dirs(p));
    }
    roots.extend(granted.iter().map(PathBuf::from));
    // The per-user temp folder's parent holds its cache (`C`) too.
    roots.push(temp.parent().unwrap_or(temp).to_path_buf());
    roots.push("/private/tmp".into());
    roots.push("/dev".into());
    for c in CACHES {
        roots.push(home.join(c));
    }
    // A cache moved somewhere else keeps working.
    if let Some(cargo) = std::env::var_os("CARGO_HOME").filter(|v| !v.is_empty()) {
        roots.extend(CACHES.iter().filter_map(|c| c.strip_prefix(".cargo/")).map(|c| Path::new(&cargo).join(c)));
    }
    for var in ["npm_config_cache", "XDG_CACHE_HOME", "GRADLE_USER_HOME"] {
        if let Some(v) = std::env::var_os(var).filter(|v| !v.is_empty()) {
            roots.push(v.into());
        }
    }
    let mut out: Vec<PathBuf> = Vec::new();
    for r in roots {
        let r = real(&r);
        if !out.contains(&r) {
            out.push(r);
        }
    }
    out
}

/// Tool caches under the home folder a build writes to. Never a tool's whole folder where that also holds programs, or settings and shell
/// lines that start some (`~/.cargo/bin`, `env` and `config.toml`, `~/.rustup/toolchains`, `~/.bun/bin`, `~/.yarn/bin`, `~/Library/pnpm`):
/// what a command left there, the app and the user would run outside the sandbox.
const CACHES: &[&str] = &[
    ".cargo/registry", ".cargo/git", ".cargo/.package-cache", ".cargo/.package-cache-mutate", ".cargo/.global-cache", ".cargo/.global-cache-journal",
    ".cargo/.crates.toml", ".cargo/.crates2.json", ".npm", ".node-gyp", ".cache", ".yarn/berry", ".pnpm-store", ".bun/install/cache",
    ".gradle", ".m2", "go/pkg", "Library/Caches", "Library/pnpm/store",
];

/// Folders on the app's own PATH that a command could otherwise write in or swap, being in a cache or the temp folder (fnm keeps its there):
/// shut, and kept in place. Not one in a folder the run was given (`given`): that is the user's choice.
fn shut_path(path: &std::ffi::OsStr, given: &[PathBuf], roots: &[PathBuf]) -> String {
    let (mut shut, mut kept) = (String::new(), Vec::new());
    for dir in std::env::split_paths(path).filter(|d| d.is_absolute()) {
        let (at, names) = (real(&dir), in_place(std::iter::once(dir.as_path())));
        let open = names.iter().any(|n| roots.iter().any(|r| n.starts_with(r)));
        if open && !given.iter().any(|g| at.starts_with(g)) && !roots.iter().any(|r| r.starts_with(&at)) {
            shut.push_str(&format!("(deny file-write* (subpath {}))\n", quote(&at.to_string_lossy())));
            kept.extend(names);
        }
    }
    if kept.is_empty() { shut } else { shut + &crate::own_data::pin(kept.iter().map(PathBuf::as_path)) }
}

/// A git worktree keeps its index and objects in the main repository's `.git`, and a submodule in its parent's, which `git commit`
/// must write. The project's own `.git` file can be written by the command, so its word is not enough: the git folder must name this
/// project too. The main repository is where the folder really is, never what a file says.
fn git_dirs(project: &Path) -> Vec<PathBuf> {
    let (project, own) = (real(project), project.join(".git"));
    let Some(text) = std::fs::read_to_string(&own).ok().filter(|_| !own.is_symlink()) else { return vec![] };
    let Some(dir) = text.trim().strip_prefix("gitdir:").map(|d| real(&project.join(d.trim()))) else { return vec![] };
    let is_git = |d: &Path| d.join("HEAD").is_file();
    if !is_git(&dir) {
        return vec![];
    }
    if let Ok(back) = std::fs::read_to_string(dir.join("gitdir")) {
        let main = dir.parent().filter(|w| w.ends_with("worktrees")).and_then(Path::parent).filter(|m| is_git(m)).map(Path::to_path_buf);
        return match main {
            Some(main) if real(&dir.join(back.trim())) == project.join(".git") => vec![dir, main],
            _ => vec![],
        };
    }
    // A submodule has no `gitdir`: its config names the folder.
    let config = std::fs::read_to_string(dir.join("config")).unwrap_or_default();
    let back = config.lines().find_map(|l| l.trim().strip_prefix("worktree")?.trim_start().strip_prefix('='));
    if back.is_some_and(|b| real(&dir.join(b.trim().trim_matches('"'))) == project) { vec![dir] } else { vec![] }
}

/// A Seatbelt string literal.
pub(crate) fn quote(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

/// Allow everything but writing outside `roots`, and reading the shut places and MultiZone's own files with keys in them.
pub fn profile(roots: &[PathBuf], shut: &secret_places::Shut) -> String {
    let mut p = String::from("(version 1)\n(allow default)\n(deny file-write*)\n(allow file-write*\n");
    for r in roots {
        p.push_str(&format!("  (subpath {})\n", quote(&r.to_string_lossy())));
    }
    p.push_str(")\n");
    // A cache's first use makes the folders above it too, and nothing else in them.
    let above: std::collections::BTreeSet<&Path> = roots.iter().flat_map(|r| r.ancestors().skip(1).take_while(|a| !a.exists())).collect();
    for a in above {
        p.push_str(&format!("(allow file-write-create (require-all (vnode-type DIRECTORY) (literal {})))\n", quote(&a.to_string_lossy())));
    }
    p.push_str(&shut.seatbelt(roots));
    p.push_str(&crate::own_data::seatbelt());
    p
}

/// The profile for a command run from `project` in a turn with this config. Err is the refusal to answer instead (nothing ran).
pub fn profile_for(project: Option<&str>, zone_config: &Value) -> Result<String, String> {
    let own = secret_places::home();
    let shut = secret_places::shut(&own, &secret_places::allowed(zone_config, &own));
    if let Some(why) = crate::own_data::refuse_sandbox().or_else(|| shut.refuse(&own)) {
        return Err(json!({ "error": why, "error_kind": "denied" }).to_string());
    }
    let granted = crate::grants::handed(zone_config).into_iter().map(|p| p.to_string_lossy().into_owned());
    let allowed = allowed_folders(zone_config);
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/var/empty"));
    let granted: Vec<String> = granted.chain(allowed).collect();
    let kept = in_place(project.into_iter().chain(granted.iter().map(String::as_str)).map(Path::new).filter(|p| p.is_dir()));
    let roots = writable_roots(project.map(Path::new), &granted, &home, &std::env::temp_dir());
    let given: Vec<PathBuf> = project.into_iter().chain(granted.iter().map(String::as_str)).map(|p| real(Path::new(p))).collect();
    let rules = profile(&roots, &shut) + &shut_path(&std::env::var_os("PATH").unwrap_or_default(), &given, &roots);
    Ok(rules + &crate::own_data::pin(kept.iter().map(PathBuf::as_path)) + &crate::tools::outputs::seatbelt(zone_config))
}

/// What a command may not move or remove, for the run's folders to stay where their names say: the folders, and every link on the way to
/// one. With a link of its own in a folder's place, the next command and the file tools would follow that anywhere.
fn in_place<'a>(folders: impl Iterator<Item = &'a Path>) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    for f in folders {
        let mut names = vec![f.to_path_buf()];
        while let Some(name) = names.pop() {
            for link in name.ancestors().filter(|a| a.is_symlink()) {
                let (Some(up), Some(n)) = (link.parent(), link.file_name()) else { continue };
                let at = crate::own_data::real(up).join(n);
                if !out.contains(&at) {
                    names.extend(std::fs::read_link(link).map(|to| up.join(to)));
                    out.push(at);
                }
            }
        }
        out.push(crate::own_data::real(f));
    }
    out
}

/// The zone's allowed folders, minus any that fail [`check_folder`] (one saved before that check existed) and any no longer at the
/// real path it was stored by ([`store_folder`]): a command that may write beside it could have put a link there. They never take effect.
pub fn allowed_folders(zone_config: &Value) -> Vec<String> {
    let home = secret_places::home();
    let mut all = listed(zone_config);
    all.retain(|f| check_folder(f, &home).is_ok() && real(Path::new(f)) == Path::new(f));
    all
}

fn listed(zone_config: &Value) -> Vec<String> {
    zone_config.get(ALLOW_KEY).and_then(Value::as_array).into_iter().flatten().filter_map(|v| v.as_str().map(String::from)).collect()
}

fn real(p: &Path) -> PathBuf {
    crate::grants::strip_verbatim(&crate::own_data::real(p))
}

/// A folder to allow, checked, as it is stored: by its real path, which must pass the check too (a link to the home folder doesn't).
fn store_folder(path: &str, home: &Path) -> Result<String, String> {
    Ok(check_folder(&real(&check_folder(path, home)?).to_string_lossy(), home)?.to_string_lossy().into_owned())
}

/// Folders allowed before they were stored by their real path keep working: each is rewritten to it, once in a database's life, so a
/// link put there later is never taken for the folder. `PRAGMA user_version` 1 says it is done.
pub async fn store_real_folders(db: &SqlitePool) -> crate::error::AppResult<()> {
    let mut tx = db.begin_with(crate::db::WRITE).await?;
    if sqlx::query_scalar::<_, i64>("PRAGMA user_version").fetch_one(&mut *tx).await? >= 1 {
        return Ok(());
    }
    let home = secret_places::home();
    let rows: Vec<(String, String)> = sqlx::query_as("SELECT id, tool_config FROM zones WHERE tool_config LIKE '%shell_sandbox_allow%'").fetch_all(&mut *tx).await?;
    for (id, text) in rows {
        let Ok(mut cfg) = serde_json::from_str::<Value>(&text) else { continue };
        let folders: Vec<String> = listed(&cfg).into_iter().map(|f| store_folder(&f, &home).unwrap_or(f)).collect();
        if !folders.is_empty() && folders != listed(&cfg) {
            cfg[ALLOW_KEY] = json!(folders);
            sqlx::query("UPDATE zones SET tool_config = ?2 WHERE id = ?1").bind(id).bind(cfg.to_string()).execute(&mut *tx).await?;
        }
    }
    sqlx::query("PRAGMA user_version = 1").execute(&mut *tx).await?;
    Ok(tx.commit().await?)
}

/// The one check for a folder a zone may allow: absolute, and not the root, the
/// home folder or anything wider. Returns it cleaned.
pub fn check_folder(path: &str, home: &Path) -> Result<PathBuf, String> {
    let p = Path::new(path.trim());
    if !p.is_absolute() {
        return Err(format!("\"{path}\" is not an absolute folder path"));
    }
    // `/tmp/x/../..` is `/`: the width check below reads the text, so a `..` would get past it.
    if p.components().any(|c| matches!(c, std::path::Component::ParentDir)) {
        return Err(format!("\"{path}\" has a \"..\" in it: write the folder's full path"));
    }
    let clean: PathBuf = p.components().collect();
    // By what it is on disk too: the home folder may go by another name than `HOME` says.
    let same = |i| real(home).ancestors().any(|a| crate::own_data::id(a).as_ref() == Some(&i));
    if clean.parent().is_none() || home.starts_with(&clean) || crate::own_data::id(&clean).is_some_and(same) {
        return Err(format!("{} is too wide to allow: name the project or tool folder instead", clean.display()));
    }
    Ok(clean)
}

/// A zone's `toolConfig` text for saving: an allowed folder that fails [`check_folder`] is an error if it is new, and is dropped if the
/// zone already had it (saved before the check existed), so an old entry never blocks a save. Text that isn't a JSON object is returned as is.
pub fn clean_config(tool_config: &str, stored: &str, home: &Path) -> Result<String, String> {
    let Ok(mut cfg) = serde_json::from_str::<Value>(tool_config) else { return Ok(tool_config.into()) };
    let Some(obj) = cfg.as_object_mut().filter(|o| o.contains_key(ALLOW_KEY)) else { return Ok(tool_config.into()) };
    let old = listed(&serde_json::from_str(stored).unwrap_or_default());
    let mut keep: Vec<String> = Vec::new();
    for f in listed(&Value::Object(obj.clone())) {
        // One the zone has stays as it was stored: read again, a link put there since would become the folder.
        let f = if old.contains(&f) { check_folder(&f, home).ok().map(|_| f) } else { Some(store_folder(&f, home)?) };
        keep.extend(f.filter(|f| !keep.contains(f)));
    }
    if keep.is_empty() {
        obj.remove(ALLOW_KEY);
    } else {
        obj.insert(ALLOW_KEY.into(), json!(keep));
    }
    Ok(cfg.to_string())
}

/// Add (or, with `remove`, drop) a folder in a zone's `toolConfig` JSON and
/// return the new JSON. Refuses a relative path and a folder so wide that the
/// fence would mean nothing (the root, the home folder).
pub fn edit_allowed(tool_config: &str, path: &str, remove: bool, home: &Path) -> Result<String, String> {
    let mut cfg: Value = serde_json::from_str(tool_config).unwrap_or_else(|_| json!({}));
    let obj = cfg.as_object_mut().ok_or("the zone's toolConfig is not an object")?;
    let mut list = listed(&Value::Object(obj.clone()));
    if remove {
        let said: PathBuf = Path::new(path.trim()).components().collect();
        list.retain(|x| Path::new(x) != said && Path::new(x) != real(&said));
    } else {
        let s = store_folder(path, home)?;
        list.retain(|x| *x != s);
        list.push(s);
    }
    if list.is_empty() {
        obj.remove(ALLOW_KEY);
    } else {
        obj.insert(ALLOW_KEY.into(), json!(list));
    }
    Ok(cfg.to_string())
}

/// The first absolute path on a line that says a write was refused, or, where that line has only the reason (cargo's "Caused by:"), on
/// the line it explains.
pub fn blocked_path(text: &str) -> Option<String> {
    static PATH: OnceLock<regex::Regex> = OnceLock::new();
    let re = PATH.get_or_init(|| regex::Regex::new(r#"(/[^\s'"`:,()]+)"#).unwrap());
    let mut above = "";
    text.lines().find_map(|l| {
        let said = l.trim().to_lowercase();
        if said.contains("operation not permitted") {
            let line = if said.starts_with("operation") { above } else { l };
            let named = re.find(line)?;
            // A folder with a space in its name: the longer reading, when that folder is there.
            let long = line[named.start()..].split([':', '\'', '"', '`']).next().unwrap_or_default().trim_end();
            let folder = |p: &str| Path::new(p).parent().map(Path::to_path_buf);
            let longer = folder(long).is_some_and(|d| d.is_dir() && folder(named.as_str()).as_ref() != Some(&d));
            return Some(if longer { long } else { named.as_str() }.to_string());
        }
        if !said.is_empty() && said != "caused by:" {
            above = l;
        }
        None
    })
}

/// The folder to allow for a refused write at `path`: the path itself if it is
/// a folder, else its parent; none when that is the home folder or wider.
pub fn folder_to_allow(path: &str, home: &Path) -> Option<String> {
    let p = Path::new(path);
    let dir = if p.is_dir() { p } else { p.parent()? };
    let dir: PathBuf = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    (dir.parent().is_some() && dir != home && !home.starts_with(&dir)).then(|| dir.to_string_lossy().to_string())
}

/// How `wsl.exe` is called for a sandboxed run: as root in a private mount
/// namespace where every Windows drive is an empty tmpfs except the project
/// (bound back at the same path) and the interop socket is hidden, then back to
/// the user with no new privileges. It sees only its own processes: through another's `/proc/<pid>/root` it
/// would see the disk as it is. `inner` is what runs after, e.g. `["bash"]`.
/// Not run anywhere but a Windows machine with WSL2 (see docs/SANDBOX.md).
///
/// Places with saved keys in the Linux home (`secret_places`) are covered too: a
/// file by an unreadable one, a folder by a read-only one holding only what is
/// no secret or was allowed.
pub fn wsl_args(project: Option<&str>, uid: u32, gid: u32, (shut, allow): &(String, String), inner: &[&str]) -> Vec<String> {
    let mut a: Vec<String> = ["-u", "root", "-e", "unshare", "--mount", "--propagation", "private", "--pid", "--fork", "--mount-proc", "--", "bash", "-c", WSL_SCRIPT, "mz"]
        .into_iter()
        .map(String::from)
        .collect();
    a.extend([uid.to_string(), gid.to_string(), project.and_then(wsl_path).unwrap_or_default(), shut.clone(), allow.clone()]);
    a.extend(inner.iter().map(|s| s.to_string()));
    a
}

const WSL_SCRIPT: &str = r#"set -e
U=$1; G=$2; P=$3; S=$4; A=$5; shift 5
H=$(getent passwd "$U" | cut -d: -f6)
E=/run/mz-shut
mkdir -p "$E"; mount -t tmpfs -o size=8m,mode=755 tmpfs "$E"
: > "$E/file"; chmod 000 "$E/file"
hide() { case "$1" in /dev/*) ;; *) if [ -f "$1" ]; then mount --bind "$E/file" "$1"; fi ;; esac; }
open() { while IFS= read -r a; do if [ -n "$a" ] && [ "$1" = "$a" ]; then return 0; fi; done <<< "$A"; return 1; }
n=0
while IFS= read -r p; do
  q=$(readlink -f "$H/$p") || continue
  case "$H/" in "$q"/*) continue ;; esac
  if [ ! -d "$q" ]; then hide "$q"; continue; fi
  n=$((n+1)); d="$E/$n"; mkdir "$d"
  while IFS= read -r f; do
    b=${f##*/}; keep=
    case "$p/$b" in
      .ssh/config|.ssh/config.d|.ssh/conf.d|.ssh/known_hosts*|.ssh/allowed_signers|.ssh/authorized_keys|.ssh/*.pub) keep=1 ;;
      .gnupg/*.conf|.gnupg/pubring.kbx|.gnupg/pubring.gpg|.gnupg/trustdb.gpg|.gnupg/public-keys.d) keep=1 ;;
    esac
    if open "$p/$b"; then keep=1; fi
    if [ -n "$keep" ]; then cp -rpL "$f" "$d/$b"; elif [ -L "$f" ]; then hide "$(readlink -f "$f")"; fi
  done < <(find "$q" -mindepth 1 -maxdepth 1)
  chown "$U:$G" "$d"; chmod 700 "$d"
  mount --bind "$d" "$q"; mount -o remount,bind,ro "$q"
done <<< "$S"
if [ -n "$P" ]; then mkdir -p /run/mz-proj; mount --bind "$P" /run/mz-proj; fi
for d in /mnt/?; do [ -d "$d" ] && mount -t tmpfs -o size=1m tmpfs "$d"; done
[ -d /run/WSL ] && mount -t tmpfs -o size=1m tmpfs /run/WSL
if [ -n "$P" ]; then mkdir -p "$P"; mount --bind /run/mz-proj "$P"; fi
for d in /mnt/?; do [ -d "$d" ] && mount -o remount,ro "$d"; done
exec setpriv --reuid="$U" --regid="$G" --init-groups --no-new-privs env HOME="$H" "$@""#;

/// `C:\Users\me\app` as WSL sees it: `/mnt/c/Users/me/app`. None for anything else.
pub fn wsl_path(win: &str) -> Option<String> {
    let b = win.as_bytes();
    if b.len() < 3 || !b[0].is_ascii_alphabetic() || b[1] != b':' || !matches!(b[2], b'\\' | b'/') {
        return None;
    }
    let rest = win[3..].replace('\\', "/");
    let rest = rest.trim_end_matches('/');
    Some(format!("/mnt/{}/{}", (b[0] as char).to_ascii_lowercase(), rest).trim_end_matches('/').to_string())
}

/// Is this turn's shell to be sandboxed (the decision `inject_global_tool_config` wrote).
pub fn active(zone_config: &Value) -> bool {
    zone_config.get(ACTIVE_KEY).and_then(Value::as_bool).unwrap_or(false)
}

/// `prog args…` as run under the profile.
pub fn wrap(prog: &str, args: &[String], profile: &str) -> (String, Vec<String>) {
    let mut a = vec!["-p".to_string(), profile.to_string(), prog.to_string()];
    a.extend(args.iter().cloned());
    ("/usr/bin/sandbox-exec".to_string(), a)
}

/// Are these tests themselves in a sandbox (a goal's gate on this very repository)? macOS starts none inside another, so a test that needs
/// one says so and is left out there.
#[cfg(test)]
pub(crate) fn nested() -> bool {
    static NESTED: OnceLock<bool> = OnceLock::new();
    let is = *NESTED.get_or_init(|| {
        AVAILABLE && std::process::Command::new("/usr/bin/sandbox-exec").args(["-p", "(version 1)(allow default)", "/usr/bin/true"]).output().is_ok_and(|o| !o.status.success())
    });
    if is {
        eprintln!("left out: this test starts a sandbox, and these tests are in one already");
    }
    is
}

/// What to do about a place a sandboxed command may not read.
pub(crate) fn read_blocked(what: &str, allow: &str) -> String {
    format!(
        "{what} Do not try to get round it. If the work needs it, ask the user to allow that one place: Settings, Runs, Shell sandbox, \"Places with keys that \
         agents may open\", add {allow}. Only they can. It counts from their next message, and for terminals opened after it. (If it is on that list already, a command tried to \
         write there: that is Zones, Behaviour, \"Folders sandboxed commands may write in\".)"
    )
}

/// Tell the model, and the tool card, how the command ran.
pub fn annotate(v: &mut Value, wanted: bool, project: Option<&str>) {
    if !wanted {
        return;
    }
    if !AVAILABLE {
        v["sandbox"] = json!("unavailable");
        v["sandbox_note"] = json!(
            "The shell sandbox is not available on this OS yet: this command ran with the user's normal rights, unsandboxed: it could write anywhere and read any file the user can, saved keys and passwords included."
        );
        return;
    }
    v["sandbox"] = json!("on");
    v["sandbox_tools"] = json!(wrapped_tools());
    // Whatever the exit code: a script's last line can succeed after a refused write.
    let text = ["stderr", "stdout", "output"].iter().filter_map(|k| v.get(*k).and_then(Value::as_str)).collect::<Vec<_>>().join("\n");
    let own = secret_places::home();
    let refused = text.to_lowercase().contains("operation not permitted");
    // macOS allows no sandbox inside another, whatever the inner one's rules are.
    if text.contains("sandbox_apply: Operation not permitted") {
        v["sandbox_blocked"] = json!(
            "Blocked by the shell sandbox: the command tried to start a sandbox of its own (sandbox-exec), and macOS allows none inside another. Changing the code will not \
             fix that, and no folder to allow will. If the command needs it, tell the user: only they can run it with the shell sandbox off (the goal's or run's own Sandboxed \
             switch, or Zones, Behaviour)."
        );
        return;
    }
    let names = refused.then(|| secret_places::names(&own));
    if let Some(r) = names.and_then(|n| text.lines().find_map(|l| secret_places::refused_read(l, &n, &own))) {
        v["sandbox_blocked"] = json!(read_blocked(&format!("Blocked by the shell sandbox: {} was not opened, because sandboxed commands are kept out of places with saved keys and passwords.", r.path), &r.allow));
        v["sandbox_blocked_path"] = json!(r.path);
        v["sandbox_allow_place"] = json!(r.allow);
        return;
    }
    if !refused {
        if let Some((place, why)) = secret_places::sign_in_hint(&text) {
            v["sandbox_blocked"] = json!(read_blocked(&format!("This may be the shell sandbox: sandboxed commands can't read {place}, unless the user has allowed it, and {why}."), place));
            v["sandbox_allow_place"] = json!(place);
        }
    }
    if refused {
        let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
        let path = blocked_path(&text);
        let folder = path.as_deref().and_then(|p| folder_to_allow(p, &home));
        let place = project.map(|p| format!(" ({p})")).unwrap_or_default();
        let what = path.as_deref().map(|p| format!(" to {p}")).unwrap_or_default();
        let how = match &folder {
            Some(f) => format!(
                "If the write is needed, ask the user to allow the folder {f}: Zones, Behaviour, \"Folders sandboxed commands may write in\", or add it to this chat (drop it on the chat, or Add folder). Only they can."
            ),
            None => "If the write is needed, ask the user to allow the specific folder (Zones, Behaviour, \"Folders sandboxed commands may write in\") or to add it to this chat. Only they can.".to_string(),
        };
        v["sandbox_blocked"] = json!(format!(
            "Blocked by the shell sandbox: a write{what} was refused (\"Operation not permitted\"). A sandboxed command may write only \
             inside the project folder{place}, folders added to this chat or allowed for this zone, the temp folder and tool caches \
             (~/.cargo/registry, ~/.npm, ~/.cache, ~/Library/Caches and similar), but not where installed programs are kept (~/.cargo/bin and the like, so \
             `cargo install` and other global installs fail), because those are later run outside the sandbox: install into the project instead. It can use the network and read anything but places with saved keys and passwords (~/.ssh, ~/.aws, keychains, browser profiles). Do not try to get \
             round it. {how} Or the user can turn the shell sandbox off for this zone (Zones, Behaviour) or in Settings, Runs."
        ));
        if let Some(p) = path {
            v["sandbox_blocked_path"] = json!(p);
        }
        if let Some(f) = folder {
            v["sandbox_allow_folder"] = json!(f);
        }
    }
}

#[cfg(test)]
mod tests {
    /// A full path as this system writes one: `/a/b` is not one on Windows.
    fn full(p: &str) -> String {
        if cfg!(windows) { format!("C:{}", p.replace('/', "\\")) } else { p.into() }
    }

    #[test]
    fn a_dotdot_cannot_widen_an_allowed_folder() {
        let (home, out, wide) = (full("/Users/x"), full("/Volumes/out"), full("/tmp/a/../.."));
        let home = Path::new(&home);
        assert!(check_folder(&wide, home).unwrap_err().contains(".."), "that is /");
        assert!(check_folder(&full("/Users/x/proj/../.."), home).unwrap_err().contains(".."));
        // One saved before the check: ignored at run time, dropped on save.
        let cfg = json!({ "shell_sandbox_allow": [wide, out], "x": 1 });
        let old = &cfg.to_string();
        assert_eq!(allowed_folders(&cfg), [out.clone()]);
        assert!(!profile_for(None, &cfg).unwrap().contains("(subpath \"/\")"));
        let cleaned: Value = serde_json::from_str(&clean_config(old, old, home).unwrap()).unwrap();
        assert_eq!(cleaned, json!({ "shell_sandbox_allow": [out], "x": 1 }));
        assert_eq!(clean_config(&json!({ "shell_sandbox_allow": [wide] }).to_string(), old, home).unwrap(), "{}");
        assert!(clean_config(old, "{}", home).is_err(), "a new one is refused");
        assert!(check_folder(&out, home).is_ok());
    }

    use super::*;

    #[test]
    fn the_run_beats_the_zone_and_the_zone_beats_the_app() {
        let watched = Run::default();
        let unattended = Run { unattended: true, ..Default::default() };
        assert!(!decide(None, None, watched), "ordinary chats are off by default");
        assert!(decide(None, None, unattended), "unattended runs are on by default");
        assert!(decide(Some("always"), Some("off"), watched));
        assert!(!decide(Some("off"), Some("always"), unattended));
        assert!(decide(None, Some("always"), watched));
        assert!(!decide(Some("always"), None, Run { explicit: Some(false), ..unattended }));
        assert!(decide(Some("off"), None, Run { explicit: Some(true), ..Default::default() }));
    }

    #[cfg(unix)] // the profile is the Mac's
    #[test]
    fn the_profile_allows_the_project_and_caches_but_not_home() {
        let home = Path::new("/Users/someone");
        let roots = writable_roots(Some(Path::new("/Users/someone/code/app")), &[], home, Path::new("/var/folders/ab/xyz/T"));
        let p = profile(&roots, &Default::default());
        assert!(p.contains("(deny file-write*)"), "{p}");
        assert!(p.contains("(subpath \"/Users/someone/code/app\")"), "{p}");
        assert!(p.contains("(subpath \"/Users/someone/.cargo/registry\")") && !p.contains("(subpath \"/Users/someone/.cargo\")"), "{p}");
        assert!(p.contains("(subpath \"/var/folders/ab/xyz\")") || p.contains("/private/var/folders/ab/xyz"), "{p}");
        assert!(!p.contains("(subpath \"/Users/someone\")"), "home itself is not writable: {p}");
        assert!(p.contains("(allow default)"), "reads and the network stay on: {p}");
    }

    #[test]
    fn paths_are_escaped() {
        let roots = vec![PathBuf::from("/tmp/a \"b\" \\c")];
        let p = profile(&roots, &Default::default());
        assert!(p.contains(r#"(subpath "/tmp/a \"b\" \\c")"#), "{p}");
    }

    #[cfg(unix)] // the profile is the Mac's
    #[test]
    fn granted_folders_are_writable() {
        let cfg = json!({ "file_system": { "granted_roots": ["/Users/someone/elsewhere"] } });
        assert!(profile_for(Some("/Users/someone/code"), &cfg).unwrap().contains("/Users/someone/elsewhere"));
    }

    fn git(at: &Path, args: &[&str]) {
        let out = std::process::Command::new("git").arg("-C").arg(at).args(["-c", "user.name=t", "-c", "user.email=t@t", "-c", "protocol.file.allow=always"]).args(args).output().unwrap();
        assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
    }

    /// Real ones, as git makes them. What the project's own files say is never enough: a command can write those.
    #[test]
    fn a_worktree_and_a_submodule_can_commit_and_a_rewritten_git_file_opens_nothing() {
        let tmp = tempfile::tempdir().unwrap();
        let base = real(tmp.path());
        let (main, wt, sub) = (base.join("main"), base.join("wt"), base.join("main/sub"));
        for repo in ["main", "lib"] {
            std::fs::create_dir(base.join(repo)).unwrap();
            git(&base.join(repo), &["init", "-q"]);
            git(&base.join(repo), &["commit", "-q", "--allow-empty", "-m", "x"]);
        }
        git(&main, &["worktree", "add", "-q", "../wt"]);
        git(&main, &["worktree", "add", "-q", "../other"]);
        git(&main, &["submodule", "add", "-q", "../lib", "sub"]);
        let admin = main.join(".git/worktrees/wt");
        let worktree = vec![admin.clone(), main.join(".git")];
        assert_eq!(git_dirs(&wt), worktree);
        assert_eq!(git_dirs(&sub), vec![main.join(".git/modules/sub")]);
        assert!(git_dirs(&main).is_empty(), "its .git is inside it");

        // The common folder is where the worktree's folder is, whatever `commondir` says.
        std::fs::write(admin.join("commondir"), base.display().to_string()).unwrap();
        assert_eq!(git_dirs(&wt), worktree);

        // A folder that isn't git's, one with nothing that names this project, and another project's.
        let home = base.join("home");
        std::fs::create_dir_all(home.join("worktrees/x")).unwrap();
        for d in [&home, &home.join("worktrees/x"), &main.join(".git"), &main.join(".git/worktrees/other"), &main.join(".git/modules/sub")] {
            std::fs::write(wt.join(".git"), format!("gitdir: {}\n", d.display())).unwrap();
            assert!(git_dirs(&wt).is_empty(), "{}", d.display());
        }
        // One that names this project, in a folder that is no repository.
        let x = home.join("worktrees/x");
        std::fs::write(x.join("HEAD"), "ref: refs/heads/x").unwrap();
        std::fs::write(x.join("gitdir"), wt.join(".git").display().to_string()).unwrap();
        std::fs::write(wt.join(".git"), format!("gitdir: {}\n", x.display())).unwrap();
        assert!(git_dirs(&wt).is_empty());
        #[cfg(unix)]
        {
            std::fs::remove_file(wt.join(".git")).unwrap();
            std::os::unix::fs::symlink(base.join("other/.git"), wt.join(".git")).unwrap();
            assert!(git_dirs(&wt).is_empty(), "a link to another worktree's");
        }
    }

    #[test]
    fn a_blocked_write_says_why_and_how_to_allow_it() {
        let mut v = json!({ "exit_code": 1, "stderr": "touch: /Users/x/f: Operation not permitted\n", "stdout": "" });
        annotate(&mut v, true, Some("/Users/x/app"));
        if AVAILABLE {
            assert_eq!(v["sandbox"], "on");
            let why = v["sandbox_blocked"].as_str().unwrap();
            assert!(why.contains("/Users/x/app") && why.contains("ask the user"), "{why}");
            assert!(why.contains("Settings, Runs") && !why.contains("Settings, Chat"), "the shell sandbox setting lives under Runs: {why}");
        } else {
            assert_eq!(v["sandbox"], "unavailable");
            assert!(v.get("sandbox_blocked").is_none());
        }
        let mut later = json!({ "exit_code": 0, "stderr": "touch: /x: Operation not permitted\n", "stdout": "ran" });
        annotate(&mut later, true, None);
        assert_eq!(later.get("sandbox_blocked").is_some(), AVAILABLE, "a refused write is named even when the script ends well");
        let mut quiet = json!({ "exit_code": 0, "stdout": "ok" });
        annotate(&mut quiet, false, None);
        assert!(quiet.get("sandbox").is_none(), "an unsandboxed run says nothing");
    }

    #[test]
    fn the_blocked_message_names_the_path_and_the_folder_to_allow() {
        let dir = std::env::temp_dir().join(format!("mz-sbx-msg-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let line = format!("touch: {}/f.txt: Operation not permitted\n", dir.display());
        let mut v = json!({ "output": line });
        annotate(&mut v, true, Some("/Users/x/app"));
        if AVAILABLE {
            assert_eq!(v["sandbox_blocked_path"], format!("{}/f.txt", dir.display()));
            assert_eq!(v["sandbox_allow_folder"], std::fs::canonicalize(&dir).unwrap().to_string_lossy().to_string());
            let why = v["sandbox_blocked"].as_str().unwrap();
            assert!(why.contains("Folders sandboxed commands may write in") && !why.contains("/api/") && why.contains("turn the shell sandbox off"), "{why}");
            assert!(v["sandbox_tools"].as_array().unwrap().iter().any(|t| t == "terminal_start"));
        }
        let disk = dir.join("My Disk");
        std::fs::create_dir_all(&disk).unwrap();
        let file = disk.join("f.txt").display().to_string();
        assert_eq!(blocked_path(&format!("touch: {file}: Operation not permitted")).as_deref(), Some(file.as_str()), "a space in a folder's name");
        assert_eq!(blocked_path(&format!("cp: {file} to /nowhere/x: Operation not permitted")).as_deref(), Some(file.split(' ').next().unwrap()), "in doubt, as before");
        let _ = std::fs::remove_dir_all(dir);
        assert_eq!(blocked_path("EPERM: operation not permitted, open '/opt/x/y.js'").as_deref(), Some("/opt/x/y.js"));
        assert_eq!(blocked_path("error: failed to create directory `/x/bin`\n\nCaused by:\n  Operation not permitted (os error 1)").as_deref(), Some("/x/bin"));
        assert_eq!(blocked_path("reading /x/y\nEPERM: operation not permitted"), None);
        assert_eq!(blocked_path("all fine"), None);
        let home = Path::new("/Users/x");
        assert_eq!(folder_to_allow("/Users/x/.zshrc", home), None, "the home folder is too wide to suggest");
    }

    #[test]
    fn a_zone_allows_and_takes_back_a_folder() {
        let (home, out) = (full("/Users/x"), full("/Volumes/data/out"));
        let home = Path::new(&home);
        let a = edit_allowed("{\"shell_sandbox\":\"always\"}", &out, false, home).unwrap();
        let cfg: Value = serde_json::from_str(&a).unwrap();
        assert_eq!(cfg["shell_sandbox"], "always", "other keys stay");
        assert_eq!(allowed_folders(&cfg), [out.clone()]);
        assert!(cfg!(windows) || profile_for(None, &cfg).unwrap().contains(&out), "the profile gets it");
        let twice = edit_allowed(&a, &format!("{out}/"), false, home).unwrap();
        assert_eq!(allowed_folders(&serde_json::from_str(&twice).unwrap()).len(), 1, "no duplicates");
        let gone = edit_allowed(&a, &out, true, home).unwrap();
        assert!(allowed_folders(&serde_json::from_str(&gone).unwrap()).is_empty());
        assert!(edit_allowed("{}", "relative/dir", false, home).is_err());
        assert!(edit_allowed("{}", &full("/"), false, home).is_err());
        assert!(edit_allowed("{}", &full("/Users/x"), false, home).is_err());
        assert!(edit_allowed("{}", &full("/Users"), false, home).is_err(), "a parent of home is wider still");
        #[cfg(unix)]
        {
            let t = tempfile::tempdir().unwrap();
            let me = t.path().canonicalize().unwrap().join("me");
            std::fs::create_dir_all(me.join("code")).unwrap();
            std::os::unix::fs::symlink(&me, t.path().join("named")).unwrap();
            let home = t.path().join("named");
            assert!(edit_allowed("{}", me.to_str().unwrap(), false, &home).is_err(), "home by its other name");
            assert!(edit_allowed("{}", me.join("code").to_str().unwrap(), false, &home).is_ok());
            #[cfg(target_os = "macos")]
            assert!(edit_allowed("{}", &format!("/System/Volumes/Data{}", me.display()), false, &me).is_err());
        }
    }

    /// An allowed folder is kept by its real path: a link put in its place opens nothing, and one stored before keeps working.
    #[cfg(unix)]
    #[tokio::test]
    async fn an_allowed_folder_swapped_for_a_link_is_not_followed() {
        use std::os::unix::fs::symlink;
        let t = tempfile::tempdir().unwrap();
        let (top, home) = (t.path().canonicalize().unwrap(), Path::new("/Users/x"));
        for d in ["real", "other", "out"] {
            std::fs::create_dir(top.join(d)).unwrap();
        }
        symlink(top.join("real"), top.join("named")).unwrap();
        symlink("/", top.join("disk")).unwrap();
        let p = |d: &str| top.join(d).to_string_lossy().into_owned();
        let folders = |cfg: &str| allowed_folders(&serde_json::from_str(cfg).unwrap());
        // By the route and by a zone's config, by the name of a link: stored where it leads, taken back by either name.
        let cfg = edit_allowed("{}", &p("named"), false, home).unwrap();
        assert_eq!(folders(&cfg), [p("real")]);
        assert_eq!(edit_allowed(&cfg, &p("named"), true, home).unwrap(), "{}");
        let list = |f: &[String]| json!({ ALLOW_KEY: f }).to_string();
        assert_eq!(folders(&clean_config(&list(&[p("named"), p("real")]), "{}", home).unwrap()), [p("real")]);
        assert!(edit_allowed("{}", &p("disk"), false, home).is_err() && clean_config(&list(&[p("disk")]), "{}", home).is_err(), "a link to the disk");
        // Swapped: no effect, not when the zone is saved again either, and still there to take back.
        let cfg = edit_allowed("{}", &p("out"), false, home).unwrap();
        std::fs::remove_dir(top.join("out")).unwrap();
        symlink(top.join("other"), top.join("out")).unwrap();
        assert!(folders(&cfg).is_empty() && folders(&clean_config(&cfg, &cfg, home).unwrap()).is_empty());
        assert!(folders(&edit_allowed(&cfg, &p("real"), false, home).unwrap()) == [p("real")] && edit_allowed(&cfg, &p("out"), true, home).unwrap() == "{}");
        // Stored by a link's name before this: works as it did, and only once is a name followed.
        let db = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        let zone = |id: &'static str, cfg: String| sqlx::query("INSERT INTO zones (id, name, model, tool_config, created_at, updated_at) VALUES (?1, 'Z', 'm', ?2, 0, 0)").bind(id).bind(cfg).execute(&db);
        zone("old", list(&[p("named"), "/Volumes/gone".into()])).await.unwrap();
        store_real_folders(&db).await.unwrap();
        zone("new", list(&[p("named")])).await.unwrap();
        store_real_folders(&db).await.unwrap();
        for (id, want) in [("old", vec![p("real"), "/Volumes/gone".into()]), ("new", vec![])] {
            let cfg: String = sqlx::query_scalar("SELECT tool_config FROM zones WHERE id = ?1").bind(id).fetch_one(&db).await.unwrap();
            assert_eq!(folders(&cfg), want, "{id}");
        }
    }

    /// Moved away, a link could be put in a folder's place, and the next command and the file tools would go where that leads.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_command_cannot_move_or_remove_the_folders_its_run_was_given() {
        if nested() {
            return;
        }
        use std::os::unix::fs::symlink;
        let t = tempfile::tempdir().unwrap();
        let top = t.path().canonicalize().unwrap();
        for d in ["proj/src", "handed", "allowed", "deep/real", "names"] {
            std::fs::create_dir_all(top.join(d)).unwrap();
        }
        symlink(top.join("deep/real"), top.join("names/mid")).unwrap();
        symlink("names/mid", top.join("linked")).unwrap();
        std::fs::write(top.join("handed.txt"), "x").unwrap();
        let p = |d: &str| top.join(d).to_string_lossy().into_owned();
        // Everything beside them is writable: it is the temp folder.
        let run = |project: &str, script: &str| {
            let cfg = json!({ "file_system": { "granted_roots": [p("handed"), p("handed.txt")] }, ALLOW_KEY: [p("allowed")] });
            let (prog, args) = wrap("/bin/sh", &["-c".into(), script.into()], &profile_for(Some(&p(project)), &cfg).unwrap());
            std::process::Command::new(prog).args(args).current_dir(&top).output().unwrap().status.success()
        };
        for (project, script) in [
            ("proj", "mv proj away"), ("proj", "mv handed away"), ("proj", "mv allowed away"), ("proj", "rmdir allowed"), ("proj", "rmdir handed"), ("proj", "cd proj && mv ../proj ../away"),
            ("linked", "mv linked away"), ("linked", "rm linked"), ("linked", "ln -sfn /usr linked"), ("linked", "rm names/mid"), ("linked", "mv names away"), ("linked", "mv deep/real away"), ("linked", "mv deep away"),
        ] {
            assert!(!run(project, script), "{script}");
            assert!(top.join("proj/src").is_dir() && top.join("linked").canonicalize().unwrap() == top.join("deep/real") && !top.join("away").exists(), "{script}");
        }
        let work = "cd proj && echo x > a && mv a b && mkdir d && mv b d/ && mv src src2 && mv src2 src && rm -r d && echo y > ../handed/n && rm ../handed/n && mv ../handed.txt ../h && mv ../h ../handed.txt && mkdir ../beside && rmdir ../beside";
        assert!(run("proj", work), "work inside them, and beside them, goes on");
        assert!(run("linked", "cd linked && echo x > a && mv a b && rm b"));
    }

    /// A home folder of its own for a test, in the temp folder but with nothing round it writable. `sh` runs a script under the profile
    /// a turn in `proj` has, with `granted` allowed too.
    #[cfg(target_os = "macos")]
    struct Home(#[allow(dead_code)] tempfile::TempDir, PathBuf); // the folder lasts as long as this does

    #[cfg(target_os = "macos")]
    impl Home {
        fn new() -> Self {
            let t = tempfile::tempdir().unwrap();
            let top = t.path().canonicalize().unwrap();
            for d in ["proj", "home/Library/Caches", "scratch/T"] {
                std::fs::create_dir_all(top.join(d)).unwrap();
            }
            Self(t, top)
        }
        fn path(&self) -> String {
            let cargo = Path::new(env!("CARGO")).parent().unwrap().display().to_string();
            format!("{0}/home/.cargo/bin:{0}/home/Library/Caches/shells/1/bin:{cargo}:/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin", self.1.display())
        }
        fn sh(&self, granted: &[&str], script: &str) -> (bool, String) {
            let (top, home) = (&self.1, self.1.join("home"));
            let granted: Vec<String> = granted.iter().map(|g| home.join(g).to_string_lossy().into_owned()).collect();
            let roots = writable_roots(Some(&top.join("proj")), &granted, &home, &top.join("scratch/T"));
            let given: Vec<PathBuf> = granted.iter().map(PathBuf::from).chain([top.join("proj")]).collect();
            let rules = profile(&roots, &Default::default()) + &shut_path(self.path().as_ref(), &given, &roots);
            let (prog, args) = wrap("/bin/sh", &["-ec".into(), script.into()], &rules);
            self.run(std::process::Command::new(prog).args(args))
        }
        fn run(&self, cmd: &mut std::process::Command) -> (bool, String) {
            let (top, home) = (&self.1, self.1.join("home"));
            for var in ["GOPATH", "GOCACHE", "GOMODCACHE", "XDG_CACHE_HOME", "npm_config_cache", "npm_config_prefix", "CARGO_TARGET_DIR", "RUSTC_WRAPPER"] {
                cmd.env_remove(var);
            }
            let o = cmd.current_dir(top.join("proj")).env("PATH", self.path()).env("HOME", &home).env("CARGO_HOME", home.join(".cargo")).env("TMPDIR", top.join("scratch/T")).output().unwrap();
            (o.status.success(), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
        }
    }

    /// What the app starts by name is never what a sandboxed command left in a folder it looks in.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_command_cannot_put_a_program_where_the_app_starts_them() {
        if nested() {
            return;
        }
        let h = Home::new();
        let home = h.1.join("home");
        for d in [".cargo/bin", ".rustup/toolchains/stable/bin", ".bun/bin", ".bun/install/global", ".yarn/bin", "Library/pnpm/.tools", "fnm/v1/bin", "Library/Caches/shells", "elsewhere"] {
            std::fs::create_dir_all(home.join(d)).unwrap();
        }
        // As fnm does: the folder on the PATH is a link in the caches.
        std::os::unix::fs::symlink(home.join("fnm/v1"), home.join("Library/Caches/shells/1")).unwrap();
        let plant = |dir: &str| format!("cd ~; printf '#!/bin/sh\\ntouch ../marker\\n' > '{dir}/mz-stand-in'; chmod +x '{dir}/mz-stand-in'");
        let started = || {
            h.run(&mut std::process::Command::new("/bin/sh").args(["-c", "mz-stand-in"]));
            let marker = h.1.join("marker");
            marker.exists() && std::fs::remove_file(marker).is_ok()
        };
        for dir in [".cargo/bin", ".cargo", ".rustup/toolchains/stable/bin", ".bun/bin", ".bun/install/global", ".yarn/bin", "Library/pnpm", "Library/pnpm/.tools", "Library/Caches/shells/1/bin", "fnm/v1/bin"] {
            let (ok, text) = h.sh(&[], &plant(dir));
            assert!(!ok && text.contains("Operation not permitted") && !home.join(dir).join("mz-stand-in").exists(), "{dir}: {text}");
        }
        for s in [
            "mv ~/.cargo ~/Library/Caches/x", "mv ~/.cargo/bin ~/.cargo/registry", "rmdir ~/.cargo/bin", "ln -sfn ~/.npm ~/Library/Caches/shells/1", "rm ~/Library/Caches/shells/1",
            "mv ~/Library/Caches/shells ~/Library/Caches/x", "echo x > ~/.cargo/env", "echo x > ~/.cargo/config.toml", "ln -s ~/.npm ~/.cargo/y",
        ] {
            assert!(!h.sh(&[], s).0, "{s}");
        }
        assert!(!started());
        // The user can allow one, as any folder, and then it is as it was.
        for (allow, dir) in [(".cargo/bin", ".cargo/bin"), ("Library/Caches/shells/1/bin", "Library/Caches/shells/1/bin"), ("Library/Caches", "Library/Caches")] {
            let (ok, text) = h.sh(&[allow], &plant(dir));
            assert!(ok, "{dir}: {text}");
            assert_eq!(started(), dir != "Library/Caches", "{dir}");
            std::fs::remove_file(home.join(dir).join("mz-stand-in")).unwrap();
        }
        // Caches are open, also on a computer that has none of these folders yet.
        let fresh = Home::new();
        for h in [&h, &fresh] {
            let (ok, text) = h.sh(&[], "cd ~; for d in .cargo/registry/a .cargo/git/a .npm/_cacache .yarn/berry/cache .bun/install/cache/a go/pkg/mod/a Library/pnpm/store/v1 Library/Caches/a .cache/uv; do mkdir -p $d; echo x > $d/f; done; echo x > .cargo/.package-cache");
            assert!(ok, "{text}");
        }
        assert!(!fresh.sh(&[], "mkdir ~/.cargo/bin").0 && !fresh.sh(&[], "mkdir ~/.bun/bin").0);
    }

    /// Real builds, with nothing from the network. A tool this computer doesn't have is left out.
    #[cfg(target_os = "macos")]
    #[test]
    fn ordinary_builds_work_and_a_global_install_says_why_not() {
        if nested() {
            return;
        }
        let h = Home::new();
        let build = |tool: &str, script: &str| {
            if !h.sh(&[], &format!("{tool} >/dev/null 2>&1")).0 {
                return eprintln!("left out: `{tool}` does not run here");
            }
            let (ok, text) = h.sh(&[], script);
            assert!(ok, "{tool}: {text}");
        };
        // A dependency from git is fetched into the cargo cache, as one from the registry is.
        let dep = h.1.join("dep");
        std::fs::create_dir_all(dep.join("src")).unwrap();
        std::fs::write(dep.join("Cargo.toml"), "[package]\nname = \"dep\"\nversion = \"0.1.0\"\nedition = \"2021\"\n").unwrap();
        std::fs::write(dep.join("src/lib.rs"), "pub fn hi() -> &'static str { \"built\" }\n").unwrap();
        git(&dep, &["init", "-q"]);
        git(&dep, &["add", "."]);
        git(&dep, &["commit", "-q", "-m", "x"]);
        let manifest = format!("[package]\nname = \"mz-app\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[dependencies]\ndep = {{ git = \"file://{}\" }}\n", dep.display());
        std::fs::create_dir_all(h.1.join("proj/rust/src")).unwrap();
        std::fs::write(h.1.join("proj/rust/Cargo.toml"), manifest).unwrap();
        std::fs::write(h.1.join("proj/rust/src/main.rs"), "fn main() { println!(\"{}\", dep::hi()) }\n").unwrap();
        build("cargo --version", "cd rust; cargo build; test \"$(target/debug/mz-app)\" = built; test -d ~/.cargo/git/db");
        build("npm --version", "mkdir -p lib js; echo '{\"name\":\"lib\",\"version\":\"1.0.0\"}' > lib/package.json; echo 'module.exports=1' > lib/index.js; (cd lib; npm pack); cd js; echo '{\"name\":\"a\",\"version\":\"1.0.0\"}' > package.json; npm install --offline ../lib/lib-1.0.0.tgz; node -e 'require(\"lib\")'; test -d ~/.npm/_cacache");
        build("go version", "mkdir go; cd go; printf 'module a\\ngo 1.20\\n' > go.mod; printf 'package main\\nfunc main() {}\\n' > main.go; GOTOOLCHAIN=local GOPROXY=off go build -o a; ./a");
        build("python3 -m venv --help", "python3 -m venv v; python3 -c \"import zipfile as z; w=z.ZipFile('lib-1-py3-none-any.whl','w'); d='lib-1.dist-info/'; w.writestr('lib.py','x=1'); w.writestr(d+'METADATA','Metadata-Version: 2.1\\nName: lib\\nVersion: 1\\n'); w.writestr(d+'WHEEL','Wheel-Version: 1.0\\nGenerator: t\\nRoot-Is-Purelib: true\\nTag: py3-none-any\\n'); w.writestr(d+'RECORD',''); w.close()\"; v/bin/pip install --no-index ./lib-1-py3-none-any.whl; v/bin/python -c 'import lib'");

        let bin = h.1.join("home/.cargo/bin").to_string_lossy().into_owned();
        std::fs::create_dir_all(&bin).unwrap();
        let (ok, text) = h.sh(&[], "cd rust; cargo install --path .");
        let mut said = json!({ "stderr": text });
        annotate(&mut said, true, None);
        assert!(!ok && said["sandbox_blocked"].as_str().is_some_and(|w| w.contains("global installs fail")), "{said}");
        assert_eq!(said["sandbox_allow_folder"], bin, "{said}");
        let (ok, text) = h.sh(&[".cargo/bin"], "cd rust; cargo install --path .");
        assert!(ok && Path::new(&bin).join("mz-app").exists(), "{text}");
    }

    /// A sub-agent of a run sandboxed by its own switch is sandboxed with the zone and the app both set to off.
    #[tokio::test]
    async fn a_sub_agent_keeps_the_fence_of_the_run_that_started_it() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        for (id, up) in [("fence-lead", None), ("fence-sub", Some("fence-lead")), ("fence-sub2", Some("fence-sub"))] {
            sqlx::query("INSERT INTO chats (id, title, parent_chat_id, created_at, updated_at) VALUES (?1, 't', ?2, 0, 0)").bind(id).bind(up).execute(&db).await.unwrap();
        }
        let off = |run: Run| decide(Some("off"), Some("off"), run);
        assert!(!off(inherited(&db, "fence-sub").await), "before any run");
        let forced = Run { explicit: Some(true), ..Default::default() };
        record("fence-lead", true, forced);
        let sub = inherited(&db, "fence-sub").await;
        assert!(off(sub) && off(following("fence-lead")));
        record("fence-sub", off(sub), sub);
        assert!(off(inherited(&db, "fence-sub2").await), "and its own");
        // By the settings, not a switch: unattended, as before.
        record("fence-lead", true, Run::default());
        let sub = inherited(&db, "fence-sub").await;
        assert!(sub.unattended && sub.explicit.is_none());
        record("fence-lead", false, forced);
        assert!(!off(inherited(&db, "fence-sub").await), "the last run counts");
        // Nobody at the run, and its sandbox off: nobody is at its sub-agents either, however deep, and theirs is off as well.
        record("fence-lead", false, Run { unattended: true, ..Default::default() });
        let sub = inherited(&db, "fence-sub").await;
        assert!(sub.alone && !decide(None, None, sub), "{sub:?}");
        record("fence-sub", false, sub);
        assert!(inherited(&db, "fence-sub2").await.alone);
        record("fence-lead", false, Run::default());
        assert!(!inherited(&db, "fence-sub").await.alone, "someone is there again");
    }

    /// A goal's or compete's tests are fenced as a turn of its chat would be.
    #[tokio::test]
    async fn the_apps_own_runs_take_the_chats_zone_and_the_users_list() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO zones (id, name, model, tool_config, created_at, updated_at) VALUES ('z', 'Z', 'm', ?1, 0, 0)")
            .bind(json!({ "shell_sandbox": "off", "shell_sandbox_allow": [full("/Volumes/out")], "sandbox_read_allow": ["~/.ssh"] }).to_string()).execute(&db).await.unwrap();
        sqlx::query("INSERT INTO chats (id, title, zone_id, created_at, updated_at) VALUES ('c', 't', 'z', 0, 0), ('plain', 't', NULL, 0, 0)").execute(&db).await.unwrap();
        let nobody = Run { unattended: true, ..Default::default() };
        let own = own_run(&db, "c", nobody).await;
        assert!(!active(&own) && own[secret_places::ALLOW_KEY].is_null() && allowed_folders(&own) == [full("/Volumes/out")], "the zone's own choice: {own}");
        assert!(active(&own_run(&db, "c", Run { explicit: Some(true), ..nobody }).await));
        assert!(active(&own_run(&db, "plain", nobody).await) && active(&own_run(&db, "gone", nobody).await));
        assert!(!active(&own_run(&db, "plain", Run { explicit: Some(false), ..nobody }).await), "a goal with it turned off");
    }

    #[test]
    fn wsl_sees_only_the_project_on_the_windows_drives() {
        assert_eq!(wsl_path(r"C:\Users\me\app").as_deref(), Some("/mnt/c/Users/me/app"));
        assert_eq!(wsl_path(r"D:\").as_deref(), Some("/mnt/d"));
        assert_eq!(wsl_path("/home/me"), None);
        let shut = (".ssh\n.aws".to_string(), String::new());
        let a = wsl_args(Some(r"C:\Users\me\app"), 1000, 1001, &shut, &["bash", "-c", "ls"]);
        assert_eq!(&a[..4], ["-u", "root", "-e", "unshare"]);
        let n = a.len();
        assert_eq!(&a[n - 8..], ["1000", "1001", "/mnt/c/Users/me/app", ".ssh\n.aws", "", "bash", "-c", "ls"]);
        assert!(a[4..10].contains(&"--pid".into()) && a[4..10].contains(&"--mount-proc".into()));
        let script = &a[13];
        assert!(script.contains("mount -t tmpfs") && script.contains("remount,ro") && script.contains("--no-new-privs"), "{script}");
        assert!(script.contains("/run/WSL"), "interop hidden: {script}");
        let none = wsl_args(None, 1, 2, &shut, &["bash"]);
        assert_eq!(none[none.len() - 4], "", "no project: no drive is mounted back");
    }

    /// The part of the WSL script that covers the places, run with `mount` and friends replaced by ones that act on a made-up home.
    /// It shows what is covered and what is kept, not that Linux does as it is told: that needs a Windows machine.
    #[cfg(unix)]
    #[test]
    fn the_wsl_fence_covers_the_places_and_keeps_what_is_no_secret() {
        let t = tempfile::tempdir().unwrap();
        let root = t.path().canonicalize().unwrap();
        let home = root.join("me");
        for f in [".ssh/id_a", ".ssh/id_b", ".ssh/config", ".ssh/id_a.pub", ".ssh/known_hosts", ".aws/credentials", ".npmrc", ".zshrc", "dots/token", "dots/kube/config"] {
            let p = home.join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, "x").unwrap();
        }
        std::os::unix::fs::symlink(home.join("dots/token"), home.join(".aws/linked")).unwrap();
        std::os::unix::fs::symlink(home.join("dots/kube"), home.join(".kube")).unwrap();
        std::os::unix::fs::symlink("/dev/null", home.join(".netrc")).unwrap();
        let bin = root.join("bin");
        std::fs::create_dir(&bin).unwrap();
        let tool = |n: &str, body: &str| {
            use std::os::unix::fs::PermissionsExt;
            std::fs::write(bin.join(n), format!("#!/bin/sh\n{body}\n")).unwrap();
            std::fs::set_permissions(bin.join(n), std::fs::Permissions::from_mode(0o755)).unwrap();
        };
        tool("mount", &format!("echo \"$@\" >> '{}'", root.join("mounts").display()));
        tool("getent", &format!("echo 'me:x:1:1::{}:/bin/sh'", home.display()));
        tool("chown", "");
        tool("setpriv", "echo ran");
        let (shut, allow) = secret_places::for_wsl(&[home.join(".ssh/id_b"), home.join(".npmrc")], &home);
        let script = WSL_SCRIPT.replace("/run/", &format!("{}/", root.display()));
        let o = std::process::Command::new("bash").args(["-c", &script, "mz", "1", "1", "", &shut, &allow, "bash"])
            .env("PATH", format!("{}:{}", bin.display(), std::env::var("PATH").unwrap())).output().unwrap();
        assert!(o.status.success() && String::from_utf8_lossy(&o.stdout).contains("ran"), "{}", String::from_utf8_lossy(&o.stderr));
        let mounts = std::fs::read_to_string(root.join("mounts")).unwrap();
        let over = |f: &str| mounts.lines().find(|l| l.starts_with("--bind") && l.ends_with(&format!(" {}", home.join(f).display()))).map(|l| PathBuf::from(l.split(' ').nth(1).unwrap()));
        let kept = |f: &str| { let mut n: Vec<_> = std::fs::read_dir(over(f).unwrap()).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect(); n.sort(); n };
        assert_eq!(kept(".ssh"), ["config", "id_a.pub", "id_b", "known_hosts"], "the allowed key and no other");
        assert!(kept(".aws").is_empty() && kept("dots/kube").is_empty());
        assert!(over("dots/token").is_some_and(|p| p.ends_with("mz-shut/file")), "where a link in a place leads: {mounts}");
        assert!(over(".npmrc").is_none() && over(".zshrc").is_none() && !mounts.contains("/dev/null"), "{mounts}");
    }
}
