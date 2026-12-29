//! MultiZone's own files that hold credentials, and the one check that keeps
//! agents off them: the database, the settings backup, the logs (a failed
//! request quotes its address, key included), the agent browser's profiles and
//! the window's own storage.
//!
//! Every way an agent's tool opens a path it chose asks here: the file tools
//! (`filesystem::checked_path`), what is read on its behalf (checkpoints, diffs,
//! skills, knowledge, instructions: [`read`]), `app_read`/`app_control`
//! ([`named_in`]), the agent browser's uploads and `file:` pages, and the macOS
//! shell sandbox ([`seatbelt`]). The rest of the data folder (attachments,
//! plans, skills, worktrees) stays open to them. The window, scripts and paired
//! devices don't pass here. A shell outside the sandbox can't be stopped.

use serde_json::Value;
use std::collections::HashSet;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// How the names of the files start, in the data folder, each profile's and the backup's. A prefix: `-wal`, `-shm`, a copy beside it.
const NAMES: [&str; 2] = ["multizone.db", "settings-backup.json"];

#[derive(Default)]
struct Places {
    /// The app's data folder, with `profiles/` in it.
    base: PathBuf,
    backup_dir: PathBuf,
    /// Folders held whole.
    whole: Vec<PathBuf>,
    files: Vec<PathBuf>,
}

static PLACES: OnceLock<Places> = OnceLock::new();

pub fn init(app: &tauri::AppHandle) {
    use tauri::Manager;
    let p = app.path();
    let Ok(base) = p.app_data_dir() else { return };
    let mut whole: Vec<PathBuf> = p.app_local_data_dir().map(|d| d.join("EBWebView")).into_iter().collect();
    if let Ok(home) = p.home_dir() {
        whole.push(home.join("Library/WebKit").join(&app.config().identifier));
    }
    let tmp = std::env::temp_dir();
    let _ = PLACES.set(Places {
        backup_dir: p.data_dir().unwrap_or_else(|_| base.clone()).join("MultiZone"),
        base,
        whole,
        files: vec![tmp.join("multizone.log"), tmp.join("multizone_crash.txt")],
    });
}

/// What a path is, whatever it is spelled as: a link, a `..`, another letter case or `/.vol/…` end at the same inode.
#[cfg(unix)]
pub(crate) fn id(p: &Path) -> Option<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(p).ok().map(|m| (m.dev(), m.ino()))
}
/// Its volume and file index, the same by every name: another drive letter, a share of this computer, a hard link.
#[cfg(windows)]
pub(crate) fn id(p: &Path) -> Option<(u64, u64)> {
    let i = on_windows(p)?;
    // Some network and virtual drives say 0 for every file.
    (i.file_index() != 0).then(|| (i.volume_serial_number(), i.file_index()))
}

/// Asked for no access at all, so a file another program holds open (a browser its cookies) answers too.
#[cfg(windows)]
pub(crate) fn on_windows(p: &Path) -> Option<winapi_util::file::Information> {
    use std::os::windows::fs::OpenOptionsExt;
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000; // folders too
    let f = std::fs::OpenOptions::new().access_mode(0).custom_flags(FILE_FLAG_BACKUP_SEMANTICS).open(p).ok()?;
    winapi_util::file::information(&f).ok()
}

pub(crate) type Id = (u64, u64);

/// A Windows path by its plain name: a drive reached as a share of this same computer (`\\localhost\C$\…`, `\\?\UNC\127.0.0.1\C$\…`)
/// by its letter, and each name without a stream's (`key::$DATA` opens `key`) and without the dots and spaces Windows drops from its end.
#[cfg(any(windows, test))]
fn plain_windows(path: &str, computer: &str) -> String {
    let p = path.replace('/', r"\");
    let cut = |start: &str| p.get(..start.len()).filter(|h| h.eq_ignore_ascii_case(start)).map(|_| &p[start.len()..]);
    let p = match cut(r"\\?\UNC\").or_else(|| cut(r"\\.\UNC\")) {
        Some(share) => format!(r"\\{share}"),
        // Not a volume's or a pipe's name, which means nothing without its start.
        None => cut(r"\\?\").or_else(|| cut(r"\\.\")).filter(|r| r.get(1..2) == Some(":")).map(String::from).unwrap_or_else(|| p.clone()),
    };
    let here = |host: &str| {
        let host = host.trim_end_matches('.').to_lowercase();
        let v4 = host.parse::<std::net::Ipv4Addr>().is_ok_and(|a| a.is_loopback());
        v4 || ["localhost", "::1", "[::1]", "0--1.ipv6-literal.net"].contains(&host.as_str()) || !computer.is_empty() && host == computer.to_lowercase()
    };
    let local = p.strip_prefix(r"\\").and_then(|r| {
        let (host, rest) = r.split_once('\\')?;
        let (share, rest) = rest.split_once('\\').unwrap_or((rest, ""));
        let drive = share.strip_suffix('$').filter(|d| d.len() == 1 && d.starts_with(|c: char| c.is_ascii_alphabetic()))?;
        here(host).then(|| format!(r"{drive}:\{rest}"))
    });
    let p = local.unwrap_or(p);
    let (drive, rest) = if p.get(1..2) == Some(":") { p.split_at(2) } else { ("", p.as_str()) };
    drive.to_string() + &rest.split('\\').map(|c| c.split(':').next().unwrap_or(c)).map(|c| Some(c.trim_end_matches(['.', ' '])).filter(|t| !t.is_empty()).unwrap_or(c)).collect::<Vec<_>>().join(r"\")
}

/// The other computer a Windows path is on, by the name the path gives it; none for a place on this one.
#[cfg(any(windows, test))]
fn computer_of(path: &str, me: &str) -> Option<String> {
    let path = plain_windows(path.trim(), me);
    let host = path.strip_prefix(r"\\")?.split('\\').find(|h| !h.is_empty())?.to_lowercase();
    // `.` and `?` start a device's name, which can lead anywhere.
    let host = if host == "." { host } else { host.trim_end_matches('.').to_string() };
    (!host.is_empty() && !host.contains(char::is_whitespace)).then_some(host)
}

#[cfg(any(windows, test))]
fn away_from(path: &str, given: impl Iterator<Item = String>, me: &str) -> bool {
    computer_of(path, me).is_some_and(|c| !given.filter_map(|g| computer_of(&g, me)).any(|g| g == c))
}

/// Is this path on another computer, one that none of the folders `given` is on? Asked by its name alone, before anything looks at it.
pub fn away(path: &Path, given: &[PathBuf]) -> bool {
    #[cfg(windows)]
    {
        // A folder given by a drive's letter can be on another computer too.
        let folders = given.iter().map(|g| g.canonicalize().unwrap_or_else(|_| g.clone()).to_string_lossy().into_owned());
        away_from(&path.to_string_lossy(), folders, &std::env::var("COMPUTERNAME").unwrap_or_default())
    }
    #[cfg(not(windows))]
    {
        let _ = (path, given);
        false
    }
}

/// The files as they are on disk now. Take one for a whole walk.
#[derive(Default)]
pub struct Held {
    files: HashSet<Id>,
    /// Folders where a file by one of [`NAMES`] is held, even one not made yet.
    dirs: HashSet<Id>,
    whole: HashSet<Id>,
    real: Vec<PathBuf>,
    /// Held files with a second name on disk (a hard link made outside the app).
    linked: Vec<PathBuf>,
}

fn named(p: &Path) -> bool {
    p.file_name().is_some_and(|n| {
        let n = n.to_string_lossy().to_lowercase();
        NAMES.iter().any(|x| n.starts_with(x))
    })
}

fn list(d: &Path) -> impl Iterator<Item = PathBuf> {
    std::fs::read_dir(d).into_iter().flatten().flatten().map(|e| e.path())
}

pub fn held() -> Held {
    PLACES.get().map(held_in).unwrap_or_default()
}

fn held_in(places: &Places) -> Held {
    let mut h = Held::default();
    let mut dirs = vec![places.base.clone(), places.backup_dir.clone()];
    dirs.extend(list(&places.base.join("profiles")));
    let mut add = |set: &mut HashSet<Id>, p: &Path| {
        if let Some(i) = id(p) {
            set.insert(i);
            h.real.extend(p.canonicalize());
        }
    };
    let (mut files, mut whole, mut in_dirs) = (HashSet::new(), HashSet::new(), HashSet::new());
    let mut named_files = places.files.clone();
    for d in &dirs {
        in_dirs.extend(id(d));
        named_files.extend(list(d).filter(|p| named(p)));
        add(&mut whole, &d.join("browser-profiles"));
    }
    named_files.iter().for_each(|p| add(&mut files, p));
    places.whole.iter().for_each(|p| add(&mut whole, p));
    (h.files, h.whole, h.dirs) = (files, whole, in_dirs);
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        h.linked = named_files.into_iter().filter(|p| std::fs::metadata(p).is_ok_and(|m| m.nlink() > 1)).collect();
    }
    h
}

impl Held {
    /// Is this path, however it is spelled, one of the files or inside a held folder? One that doesn't exist yet is judged by where it would be.
    pub fn has(&self, path: &Path) -> bool {
        if id(path).is_some_and(|i| self.files.contains(&i)) {
            return true;
        }
        let real = real(path);
        // The app's own open files, the database among them.
        real.starts_with("/dev/fd")
            || nameless(path)
            || real.ancestors().any(|a| id(a).is_some_and(|i| self.whole.contains(&i)))
            || named(&real) && real.parent().and_then(id).is_some_and(|i| self.dirs.contains(&i))
    }

    /// [`Held::has`] for the many files of a walk that stays out of the folders [`Held::whole`] says.
    pub fn has_file(&self, path: &Path) -> bool {
        if path.is_symlink() {
            return self.has(path);
        }
        (cfg!(unix) || named(path)) && id(path).is_some_and(|i| self.files.contains(&i))
    }

    /// Is this very folder held whole?
    pub fn whole(&self, dir: &Path) -> bool {
        id(dir).is_some_and(|i| self.whole.contains(&i))
    }

    /// Does this folder have any of them in it?
    pub fn within(&self, dir: &Path) -> bool {
        let dir = real(dir);
        self.real.iter().any(|r| r.starts_with(&dir))
    }
}

/// Is this in the app's data folder (attachments, plans, worktrees)?
pub fn in_folder(path: &Path) -> bool {
    PLACES.get().is_some_and(|p| real(path).starts_with(real(&p.base)))
}

/// Where a path that exists really is. macOS opens `/.vol/<device>/<inode>` though `realpath` says nothing is there: the open file knows its path.
fn real_now(path: &Path) -> Option<PathBuf> {
    let to = path.canonicalize().ok();
    #[cfg(target_os = "macos")]
    let to = to.or_else(|| {
        use std::os::{fd::AsRawFd, unix::ffi::OsStringExt, unix::fs::OpenOptionsExt};
        let f = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NONBLOCK).open(path).ok()?;
        let mut name = vec![0u8; libc::PATH_MAX as usize];
        // SAFETY: F_GETPATH writes at most PATH_MAX bytes, a NUL among them, and `name` has that many.
        if unsafe { libc::fcntl(f.as_raw_fd(), libc::F_GETPATH, name.as_mut_ptr()) } == -1 {
            return None;
        }
        name.truncate(name.iter().position(|b| *b == 0)?);
        Some(std::ffi::OsString::from_vec(name).into())
    });
    to
}

/// Something is there, and nothing says what it really is: kept shut. (Windows can't name what is on some virtual drives, so not there.)
pub(crate) fn nameless(path: &Path) -> bool {
    cfg!(unix) && path.canonicalize().is_err() && path.exists() && real_now(path).is_none()
}

/// The path with its links and `..` resolved, whether or not it exists yet.
pub fn real(path: &Path) -> PathBuf {
    let path = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    #[cfg(windows)]
    let path = path.to_str().map(|p| plain_windows(p, &std::env::var("COMPUTERNAME").unwrap_or_default()).into()).unwrap_or(path);
    path.ancestors()
        .find_map(|a| Some((real_now(a)?, path.strip_prefix(a).ok()?)))
        .map_or_else(|| path.clone(), |(mut a, rest)| {
            // Nothing below `a` exists yet, so a `..` there is taken back by name: `new/../x` is `x` once `new` is made.
            for c in rest.components() {
                match c {
                    std::path::Component::ParentDir => drop(a.pop()),
                    c => a.push(c),
                }
            }
            a
        })
}

fn why(path: &str) -> String {
    format!(
        "{path} is one of MultiZone's own files that hold saved keys (its database, settings backup, logs or browser storage), \
         so agents can't open, change, move or copy it. Read the app's own data with `app_read` (start at /api/routes), which leaves \
         the keys out; if you need more than that, ask the user to look in the app"
    )
}

/// Why an agent may not touch this path, if it may not.
pub fn refuse(path: &Path) -> Option<String> {
    held().has(path).then(|| why(&path.to_string_lossy()))
}

/// [`refuse`], and a folder that has one of the files in it: for a move, a delete or a copy of the whole.
pub fn refuse_tree(path: &Path) -> Option<String> {
    let h = held();
    (h.has(path) || h.within(path)).then(|| why(&path.to_string_lossy()))
}

/// Why a sandboxed command may not run now. The sandbox's rules go by name, so a held file with a second name (a hard
/// link made outside the app) is readable by that name, and by `/.vol/<dev>/<inode>` once the system last opened it by that
/// name: it can't be kept shut, so nothing runs until the other name is gone.
pub fn refuse_sandbox() -> Option<String> {
    held().linked.first().map(|p| linked_why(p))
}

fn linked_why(p: &Path) -> String {
    let p = p.to_string_lossy();
    format!(
        "{p} is one of MultiZone's own files that hold saved keys, and it has a second name on disk (a hard link made outside the app). \
         The shell sandbox keeps files shut by name, so it can't keep this one shut: sandboxed commands are off until the other name is \
         deleted. Nothing ran. Ask the user to delete the other name; `find ~ /private/tmp -samefile '{p}'` lists every name in the usual places \
         (keep the one in MultiZone's own folder)"
    )
}

/// `std::fs::read` for something read on an agent's behalf.
pub fn read(path: &Path) -> io::Result<Vec<u8>> {
    let kept = || crate::key_guard::shut(path).then(|| format!("{} is in a place where keys or passwords are saved, so the app doesn't read it for agents or keep a copy", path.display()));
    match refuse(path).or_else(kept) {
        Some(w) => Err(io::Error::new(io::ErrorKind::PermissionDenied, w)),
        // A named pipe or a device would hold the reader for as long as nobody writes to it, or for ever.
        None if std::fs::metadata(path).is_ok_and(|m| !m.is_file() && !m.is_dir()) => Err(io::Error::new(io::ErrorKind::InvalidInput, "not a regular file")),
        None => std::fs::read(path),
    }
}

/// The first string in `v` that names one of the files as a path, `~/` path or `file:` address, in quotes or not, in a field
/// that holds JSON as text too: whatever the route it goes to would take for a path.
pub fn named_in(v: &Value) -> Option<String> {
    let (h, home) = (held(), crate::secret_places::own_home(|v| std::env::var_os(v), cfg!(windows)).unwrap_or_default());
    let mut said = Vec::new();
    crate::key_guard::strings("", v, &mut said);
    said.iter().find_map(|(_, s)| {
        let t = crate::grants::clean_input(s);
        let p = file_url(&t).unwrap_or_else(|| t.strip_prefix('~').map_or_else(|| PathBuf::from(&t), |r| home.join(r.trim_start_matches(['/', '\\']))));
        (!t.is_empty() && h.has(&p)).then(|| why(&t))
    })
}

/// The file a `file:` address opens, `view-source:` or not.
pub fn file_url(url: &str) -> Option<PathBuf> {
    let mut url = url.trim();
    while let Some(rest) = url.get(..12).filter(|p| p.eq_ignore_ascii_case("view-source:")).map(|_| &url[12..]) {
        url = rest;
    }
    let mut u = reqwest::Url::parse(url).ok().filter(|u| u.scheme() == "file")?;
    // A host names a share on Windows. Elsewhere a browser refuses the address or drops the host, so it is read as dropped.
    if !cfg!(windows) {
        let _ = u.set_host(Some("localhost"));
    }
    u.to_file_path().ok()
}

/// Seatbelt rules denying the same files, to go after every `allow` in a profile (the last rule that matches wins).
pub fn seatbelt() -> String {
    PLACES.get().map(seatbelt_for).unwrap_or_default()
}

/// Text as it stands inside a Seatbelt regular expression.
pub(crate) fn escape(s: &str) -> String {
    s.chars().flat_map(|c| (!c.is_alphanumeric() && !"/ -_".contains(c)).then_some('\\').into_iter().chain([c])).collect()
}

/// Does this system's sandbox know the word? An unknown one makes it turn down the whole profile, and no command runs.
#[cfg(target_os = "macos")]
fn knows(word: &str) -> bool {
    let rule = format!("(version 1)(allow default)(deny {word} (literal \"/nowhere\"))");
    let quiet = std::process::Stdio::null;
    std::process::Command::new("/usr/bin/sandbox-exec").args(["-p", &rule, "/usr/bin/true"]).stdout(quiet()).stderr(quiet()).status().map_or(true, |s| s.success())
}

/// What a folder kept in place may not have done to it. Older macOS may not know `file-clone`, so it is tried once per start and left out if refused.
fn stay_put() -> &'static str {
    #[cfg(target_os = "macos")]
    {
        static CLONE: OnceLock<bool> = OnceLock::new();
        if !*CLONE.get_or_init(|| knows("file-clone")) {
            return "file-write-unlink";
        }
    }
    "file-write-unlink file-clone"
}

/// Seatbelt rules that keep the folders above (and at) these paths in place: moving one would take what is in it out from
/// under a rule that goes by name, and `clonefile` copies a whole folder without asking about the files in it.
pub(crate) fn pin<'a>(paths: impl IntoIterator<Item = &'a Path>) -> String {
    let mut out = format!("(deny {}\n", stay_put());
    let mut seen = HashSet::new();
    for p in paths {
        for a in p.ancestors().filter(|a| a.parent().is_some()) {
            if seen.insert(a) {
                out.push_str(&format!("  (literal {})\n", crate::sandbox::quote(&a.to_string_lossy())));
            }
        }
    }
    out.push_str(")\n");
    out
}

fn seatbelt_for(p: &Places) -> String {
    // Seatbelt sees real paths, in the letter case they have on disk.
    let re = |d: &Path| escape(&real(d).to_string_lossy());
    let names = NAMES.map(escape).join("|");
    let (base, backup) = (re(&p.base), re(&p.backup_dir));
    let mut rules = vec![
        format!("^{base}/(profiles/[^/]+/)?({names})"),
        format!("^{base}/(profiles/[^/]+/)?browser-profiles(/|$)"),
        format!("^{backup}/({names})"),
    ];
    rules.extend(p.files.iter().map(|f| format!("^{}$", re(f))));
    rules.extend(p.whole.iter().map(|d| format!("^{}(/|$)", re(d))));
    let mut out = String::from("(deny file-read-data file-write*\n");
    for r in rules {
        out.push_str(&format!("  (regex #\"{r}\")\n"));
    }
    out.push_str(")\n");
    out.push_str(&format!("(deny {} (regex #\"^{base}/profiles(/[^/]+)?$\"))\n", stay_put()));
    let above: Vec<PathBuf> = [&p.base, &p.backup_dir].into_iter().chain(&p.whole).chain(&p.files).map(|d| real(d)).collect();
    out.push_str(&pin(above.iter().map(PathBuf::as_path)));
    out
}

/// A data folder for tests, filled like the real one and kept shut like it. Every held file says `sk-own-data`.
#[cfg(test)]
pub fn test_folder() -> PathBuf {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| {
        let root = crate::grants::strip_verbatim(&tempfile::tempdir().unwrap().keep().canonicalize().unwrap());
        let data = root.join("App Support (1)+").join("com.multizone.desktop");
        for f in [
            "multizone.db", "multizone.db-wal", "profiles/w1/multizone.db", "profiles/w1/settings-backup.json", "profiles/w1/browser-profiles/zone-1/Cookies",
            "browser-profiles/run-1/Cookies", "../MultiZone/settings-backup.json", "../WebKit/localstorage.sqlite3", "../tmp/multizone.log",
        ] {
            let p = data.join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, "{\"apiKey\": \"sk-own-data\"}").unwrap();
        }
        for f in ["attachments/c1/notes.txt", "attachments/c1/settings-backup.json", "plans/p.md", "skills/s/SKILL.md", "compete/r/a/main.rs", "goals/g/README.md", "zone_library/z.json", "models-dev.json"] {
            let p = data.join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, "fine").unwrap();
        }
        let up = data.parent().unwrap();
        let _ = PLACES.set(Places { base: data.clone(), backup_dir: up.join("MultiZone"), whole: vec![up.join("WebKit")], files: vec![up.join("tmp/multizone.log")] });
        data
    })
    .clone()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const HELD: [&str; 9] = [
        "multizone.db", "multizone.db-wal", "profiles/w1/multizone.db", "profiles/w1/settings-backup.json", "profiles/w1/browser-profiles/zone-1/Cookies",
        "browser-profiles/run-1/Cookies", "../MultiZone/settings-backup.json", "../WebKit/localstorage.sqlite3", "../tmp/multizone.log",
    ];
    const OPEN: [&str; 8] = ["attachments/c1/notes.txt", "attachments/c1/settings-backup.json", "plans/p.md", "skills/s/SKILL.md", "compete/r/a/main.rs", "goals/g/README.md", "zone_library/z.json", "models-dev.json"];

    #[cfg(target_os = "macos")]
    #[test]
    fn a_word_this_macos_does_not_know_is_found_out_before_a_profile_uses_it() {
        if crate::sandbox::nested() {
            return;
        }
        assert!(knows("file-write-unlink") && !knows("file-from-the-future"));
        assert_eq!(stay_put().contains("file-clone"), knows("file-clone"));
    }

    /// Windows' names for a place on another computer, read here as text.
    #[test]
    fn a_path_on_another_computer_is_known_by_its_name() {
        for p in [r"\\nas\docs\a.md", "//nas/docs/a.md", r"\\?\UNC\NAS\docs", r"\\.\unc\nas\docs", r"/\nas.\docs", r"\\\nas\docs", r" \\nas\docs", r"\\nas"] {
            assert_eq!(computer_of(p, "DESK").as_deref(), Some("nas"), "{p}");
            assert!(away_from(p, [r"C:\work", r"\\other\docs"].map(String::from).into_iter(), "DESK"), "{p}");
            assert!(!away_from(p, [r"C:\work", r"\\?\UNC\Nas\docs"].map(String::from).into_iter(), "DESK"), "{p}");
        }
        for p in [r"\\?\GLOBALROOT\x\y", r"\\.\\UNC\nas\docs"] {
            assert!(away_from(p, [r"C:\work".to_string()].into_iter(), "DESK"), "{p}");
        }
        for p in [r"C:\work\a.md", r"\\?\C:\work", "C:/work", "a.md", r"..\a.md", "/docs/a.md", r"\docs\a.md", r"\\localhost\C$\work", r"\\DESK\c$\work", "// a note", "", "/"] {
            assert_eq!(computer_of(p, "DESK"), None, "{p}");
        }
        assert!(!away(Path::new("//nas/docs"), &[]) || cfg!(windows), "elsewhere it is a folder of this computer");
    }

    #[test]
    fn the_files_with_keys_are_held_however_they_are_spelled_and_the_rest_is_open() {
        let d = test_folder();
        for f in HELD {
            assert!(refuse(&d.join(f)).is_some_and(|w| w.contains("app_read")), "{f}");
            assert_eq!(read(&d.join(f)).unwrap_err().kind(), io::ErrorKind::PermissionDenied, "{f}");
        }
        for f in OPEN {
            assert!(refuse(&d.join(f)).is_none() && read(&d.join(f)).is_ok(), "{f}");
        }
        assert!(refuse(&d).is_none(), "the folder itself can be listed");
        assert!(refuse_tree(&d).is_some() && refuse_tree(d.parent().unwrap()).is_some() && refuse_tree(&d.join("profiles")).is_some(), "but not moved or deleted");
        assert!(refuse_tree(&d.join("attachments")).is_none());
        // By another route, and before it exists.
        for f in ["plans/../multizone.db", "./multizone.db", "multizone.db-shm", "multizone.db-journal", "profiles/w1/multizone.db-wal", "not-yet/../multizone.db", "not-yet/deeper/../../settings-backup.json.tmp"] {
            assert!(refuse(&d.join(f)).is_some(), "{f}");
        }
        let elsewhere = tempfile::tempdir().unwrap();
        std::fs::write(elsewhere.path().join("multizone.db"), "someone's project").unwrap();
        assert!(refuse(&elsewhere.path().join("multizone.db")).is_none(), "the name alone is not it");
        #[cfg(unix)]
        {
            use std::os::unix::fs::{symlink, MetadataExt};
            let e = |n: &str| elsewhere.path().join(n);
            symlink(d.join("multizone.db"), e("notes.md")).unwrap();
            symlink(e("notes.md"), e("again.md")).unwrap();
            symlink(&d, e("docs")).unwrap();
            // Not a hard link here: it would stop the sandbox for every test running at the same moment (see the test on second names).
            for f in ["notes.md", "again.md", "docs/multizone.db", "docs/multizone.db-shm", "docs/browser-profiles/run-1/Cookies"] {
                assert!(refuse(&e(f)).is_some(), "{f}");
            }
            assert!(refuse(&e("docs/plans/p.md")).is_none());
            let h = held();
            assert!(h.has_file(&e("again.md")) && !h.has_file(&d.join("plans/p.md")));
            if d.join("MULTIZONE.DB").exists() {
                assert!(refuse(&d.join("MULTIZONE.DB")).is_some() && refuse(&d.join("Profiles/W1/MultiZone.db-SHM")).is_some(), "a volume that ignores case");
            }
            if cfg!(target_os = "macos") {
                let m = std::fs::metadata(d.join("multizone.db")).unwrap();
                assert!(refuse(Path::new(&format!("/.vol/{}/{}", m.dev(), m.ino()))).is_some(), "by inode");
                let by_inode = |f: &str, rest: &str| { let m = std::fs::metadata(d.join(f)).unwrap(); PathBuf::from(format!("/.vol/{}/{}{rest}", m.dev(), m.ino())) };
                for p in [by_inode("browser-profiles/run-1/Cookies", ""), by_inode("browser-profiles", "/run-1/Cookies"), by_inode("profiles/w1", "/multizone.db-shm")] {
                    assert!(refuse(&p).is_some(), "{} in a held folder, by inode", p.display());
                }
                assert!(refuse(&by_inode("plans/p.md", "")).is_none());
                assert!(refuse(&Path::new("/System/Volumes/Data").join(d.strip_prefix("/").unwrap()).join("multizone.db-shm")).is_some(), "by its volume");
            }
            assert!(refuse(Path::new("/dev/fd/3")).is_some(), "the app's own open files");
        }
    }

    /// Windows spellings, tried as text: the rest of the check needs Windows itself.
    #[test]
    fn a_windows_path_goes_by_its_plain_name() {
        let key = r"C:\Users\me\.ssh\id_ed25519";
        for p in [
            key, r"\\?\C:\Users\me\.ssh\id_ed25519", r"\\.\C:\Users\me\.ssh\id_ed25519", r"\\127.0.0.1\C$\Users\me\.ssh\id_ed25519", r"\\localhost\C$\Users\me\.ssh\id_ed25519",
            r"\\LOCALHOST\C$\Users\me\.ssh\id_ed25519", r"\\?\UNC\localhost\C$\Users\me\.ssh\id_ed25519", r"\\?\unc\127.0.0.1\C$\Users\me\.ssh\id_ed25519", r"\\desk\C$\Users\me\.ssh\id_ed25519",
            "//localhost/C$/Users/me/.ssh/id_ed25519", r"C:\Users\me\.ssh\id_ed25519::$DATA", r"C:\Users\me\.ssh::$INDEX_ALLOCATION\id_ed25519:x", r"\\localhost\C$\Users\me\.ssh\id_ed25519::$DATA",
            r"C:\Users\me\.ssh \id_ed25519.", r"\\?\C:\Users\me.\.ssh\id_ed25519. .",
        ] {
            assert_eq!(plain_windows(p, "DESK"), key, "{p}");
        }
        assert_eq!(plain_windows(r"\\localhost\C$", ""), "C:\\");
        for p in [r"\\server\C$\x", r"\\server\share\x", r"\\localhost\Users\me", r"D:\x y\ü.txt", r"\\127.0.0.1.example\share\x", r"\\?\Volume{1a}\x", r"\\.\pipe\x", r"C:\a\..\b\.\c"] {
            assert_eq!(plain_windows(p, ""), p);
        }
    }

    #[test]
    fn a_request_that_names_one_is_found_at_any_depth() {
        let d = test_folder();
        let db = d.join("multizone.db").to_string_lossy().into_owned();
        let url = reqwest::Url::from_file_path(&db).unwrap().to_string();
        for v in [json!([db]), json!({ "a": [{ "path": format!(" {db} ") }] }), json!(format!("\"{db}\"")), json!(format!(" '{db}' ")), json!({ "toolConfig": json!({ "a": [db] }).to_string() }), json!(url), json!(format!("View-Source:{url}")), json!(url.replace("file:///", "file://localhost/"))] {
            assert!(named_in(&v).is_some(), "{v}");
        }
        for v in [json!({ "path": d.join("plans/p.md") }), json!(""), json!("the multizone.db file"), json!("https://example.com/multizone.db"), json!("ünï"), json!(null)] {
            assert!(named_in(&v).is_none(), "{v}");
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_sandboxed_shell_cannot_read_copy_link_or_move_them() {
        if crate::sandbox::nested() {
            return;
        }
        let d = test_folder();
        let out = tempfile::tempdir().unwrap();
        // Everything round it writable, as if the user had allowed the folder above.
        let profile = crate::sandbox::profile(&[d.parent().unwrap().to_path_buf(), out.path().canonicalize().unwrap()], &Default::default());
        let sh = |script: &str| {
            let o = std::process::Command::new("/usr/bin/sandbox-exec").args(["-p", &profile, "/bin/sh", "-c", script]).current_dir(&d).env("OUT", out.path())
                .env("CLONE", "import ctypes,sys,os; sys.exit(ctypes.CDLL(None).clonefile(os.path.realpath(sys.argv[1]).encode(),sys.argv[2].encode(),0) != 0)").output().unwrap();
            (o.status.success(), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
        };
        let (ok, text) = sh("cat plans/p.md && echo x > plans/new.md && ls -l multizone.db");
        assert!(ok, "the rest works: {text}");
        for f in HELD {
            let (ok, text) = sh(&format!("cat '{f}'"));
            assert!(!ok && !text.contains("sk-own-data"), "{f}: {text}");
        }
        for s in [
            "cat MULTIZONE.DB", "cat plans/../multizone.db", "cp -c multizone.db \"$OUT/a\" && cat \"$OUT/a\"", "ln multizone.db \"$OUT/b\" && cat \"$OUT/b\"",
            "ln -s \"$PWD/multizone.db\" \"$OUT/c\"; cat \"$OUT/c\"", "mv multizone.db \"$OUT/d\" && cat \"$OUT/d\"", "echo x >> multizone.db", "rm multizone.db",
            "cd .. && mv com.multizone.desktop moved && cat moved/multizone.db", "cd .. && mv MultiZone m2 && cat m2/settings-backup.json", "mv profiles p2 && cat p2/w1/multizone.db",
            "mv profiles/w1 w1 && cat w1/multizone.db", "cat /.vol/$(stat -f %d/%i multizone.db)", "cat \"/System/Volumes/Data$PWD/multizone.db\"", "cat browser-profiles/*/Cookies", "mv browser-profiles bp && cat bp/*/Cookies",
            // One call that copies a whole folder never asks about the files in it (T157).
            "python3 -c \"$CLONE\" \"$PWD\" \"$OUT/e\" && cat \"$OUT/e/multizone.db\"", "python3 -c \"$CLONE\" \"$PWD/profiles/w1\" \"$OUT/f\" && cat \"$OUT/f/multizone.db\"",
            "python3 -c \"$CLONE\" \"$PWD/..\" \"$OUT/g\" && cat \"$OUT/g/WebKit/localstorage.sqlite3\"",
        ] {
            let (ok, text) = sh(s);
            assert!(!ok && !text.contains("sk-own-data"), "{s}: {text}");
        }
        assert!(d.join("multizone.db").exists());
    }

    // The sandbox goes by name: a second name made outside the app read it, and `/.vol/<dev>/<inode>` did once the system had last opened it by that name (19 Dec gate).
    #[cfg(unix)]
    #[test]
    fn a_held_file_with_a_second_name_stops_the_sandbox() {
        let root = tempfile::tempdir().unwrap();
        let base = root.path().join("data");
        std::fs::create_dir_all(base.join("profiles/w1")).unwrap();
        for f in ["multizone.db", "profiles/w1/settings-backup.json", "notes.txt"] {
            std::fs::write(base.join(f), "sk-own-data").unwrap();
        }
        let places = Places { base: base.clone(), backup_dir: root.path().join("MultiZone"), ..Default::default() };
        assert!(held_in(&places).linked.is_empty());
        for f in ["multizone.db", "profiles/w1/settings-backup.json"] {
            let other = root.path().join("hard.json");
            std::fs::hard_link(base.join(f), &other).unwrap();
            let h = held_in(&places);
            assert!(h.has(&other) && h.has_file(&other), "{f}: by its second name too");
            assert_eq!(h.linked, vec![base.join(f)], "{f}");
            assert!(linked_why(&base.join(f)).contains("second name"));
            std::fs::remove_file(&other).unwrap();
            assert!(held_in(&places).linked.is_empty(), "{f}");
        }
        // Not one of them: a link to it is the user's business.
        std::fs::hard_link(base.join("notes.txt"), root.path().join("n2")).unwrap();
        assert!(held_in(&places).linked.is_empty());
    }
}
