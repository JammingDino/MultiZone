//! What a repository's own config may start in the git calls the app makes itself: nothing.
//!
//! Git runs programs its config names: a filter on every file it adds, a driver when it merges, one to sign a commit. A repository's
//! config comes with the project, and agents can write it. The user's own config (system, global, the environment) is theirs and goes on
//! as it is, Git LFS included. What only the repository names is switched off for that one call, with `-c`; no file is changed.

use crate::error::AppError;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

const LIMIT: Duration = Duration::from_secs(20);

/// Where git is told to look for hooks: inside something that is a file on this system, so there are none. (An empty value means the
/// root of the drive.)
pub(super) fn no_hooks() -> &'static str {
    static AT: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    AT.get_or_init(|| format!("core.hooksPath={}", if cfg!(windows) { own_program() } else { "/dev/null".into() }))
}

pub(super) fn own_program() -> String {
    std::env::current_exe().map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|_| "/dev/null".into())
}

/// The hooks the app's calls could set off, by event, as the newest git takes it; 2.54 knows only a hook's name ([`Off::of`]).
const HOOKS_OFF: [&str; 10] = [
    "hook.pre-commit.enabled=false", "hook.prepare-commit-msg.enabled=false", "hook.commit-msg.enabled=false", "hook.post-commit.enabled=false",
    "hook.pre-merge-commit.enabled=false", "hook.post-merge.enabled=false", "hook.post-checkout.enabled=false", "hook.post-index-change.enabled=false",
    "hook.reference-transaction.enabled=false", "hook.pre-auto-gc.enabled=false",
];

/// Filters that are fine whoever names them: Git LFS as `git lfs install --local` writes it, and a filter's usual "leave it as it is".
const FINE: [&str; 6] = ["git-lfs clean -- %f", "git-lfs smudge -- %f", "git-lfs smudge --skip -- %f", "git-lfs filter-process", "git-lfs filter-process --skip", "cat"];

/// Git's own way to merge a text, as a driver: one can't be unset, and an empty one keeps only one side. Any failure is a conflict.
const MERGE: &str = "git merge-file -L ours -L base -L theirs --marker-size=%L %A %O %B || exit 1";

/// Where a git call's own words start, after its `-c x` and `-C x`.
pub(super) fn settings_end(args: &[&str]) -> usize {
    (0..args.len()).step_by(2).find(|i| !["-c", "-C"].contains(&args[*i])).unwrap_or(0)
}

/// One value of git's config; `own` when it's the repository's.
struct Set {
    own: bool,
    key: String,
    value: Vec<u8>,
}

/// `git config --list -z`, with `--show-scope` or not (git before 2.26: then every value counts as the repository's).
fn parse(out: &[u8], scoped: bool) -> Result<Vec<Set>, String> {
    let mut parts = out.split(|b| *b == 0);
    let mut all = Vec::new();
    while let Some(first) = parts.next() {
        let (own, entry) = if scoped { (matches!(first, b"local" | b"worktree"), parts.next().unwrap_or_default()) } else { (true, first) };
        let (key, value) = entry.split_at(entry.iter().position(|b| *b == b'\n').unwrap_or(entry.len()));
        match std::str::from_utf8(key) {
            // Two names for one setting.
            Ok(k) if !k.is_empty() => all.push(Set { own, key: if k == "gpg.openpgp.program" { "gpg.program" } else { k }.into(), value: value.get(1..).unwrap_or_default().to_vec() }),
            Err(_) if own => return Err(cannot(&String::from_utf8_lossy(key))),
            _ => {}
        }
    }
    Ok(all)
}

fn cannot(key: &str) -> String {
    format!("This project's git settings (.git/config) have a name MultiZone can't switch off for its own git calls: {key}. Rename it, or remove it.")
}

/// What is switched off for a call.
#[derive(Default)]
pub(crate) struct Off {
    set: Vec<String>,
    /// Each filter with nothing to run any more: its name, and whether files need it on the way into git, and on the way out.
    filters: Vec<(String, bool, bool)>,
}

impl Off {
    fn of(all: &[Set]) -> Result<Self, String> {
        let mut off = Off::default();
        let mut seen = HashSet::new();
        for Set { own, key, .. } in all {
            let Some((section, rest)) = key.split_once('.') else { continue };
            let (sub, var) = rest.rsplit_once('.').unwrap_or(("", rest));
            // The user's own hooks aren't for the app's bookkeeping either.
            if section == "hook" && !sub.is_empty() && (*own || !key.contains('=')) && seen.insert(format!("hook.{sub}")) {
                if key.contains('=') {
                    return Err(cannot(key));
                }
                off.set.push(format!("hook.{sub}.enabled=false"));
            }
            if !own || !seen.insert(key.clone()) {
                continue;
            }
            let values = |own: bool| all.iter().filter(move |s| s.own == own && s.key == *key).map(|s| &s.value);
            if values(true).all(|v| values(false).any(|u| u == v)) {
                continue; // the user names it too
            }
            let instead = match (section, sub, var) {
                ("filter", _, "clean" | "smudge" | "process") if values(true).all(|v| FINE.iter().any(|f| f.as_bytes() == v)) => continue,
                ("filter", _, "clean" | "smudge" | "process") | ("core", "", "askpass") => "",
                // What Git LFS itself would start.
                ("lfs", _, "clean" | "smudge" | "path") => "",
                ("merge", _, "driver") => MERGE,
                ("gpg", "x509", "program") => "gpgsm",
                ("gpg", "ssh", "program") => "ssh-keygen",
                ("gpg", _, "program") => "gpg",
                ("gpg", "ssh", "defaultkeycommand") => "false",
                ("core", "", "editor" | "alternaterefscommand") => "true",
                // A repository cloned in part fetches a missing file in the middle of any call.
                ("core", "", "sshcommand") => "ssh",
                ("remote", _, "vcs") => "none",
                // The first of these counts, not the last, so they can't be put back: the kinds of address that use them are off instead.
                ("core", "", "gitproxy") => {
                    off.set.push("protocol.git.allow=never".into());
                    continue;
                }
                ("remote", _, "uploadpack") => {
                    off.set.extend(["protocol.file.allow=never".into(), "protocol.ssh.allow=never".into()]);
                    continue;
                }
                ("gc", "", "recentobjectshook") => {
                    off.set.extend(["gc.auto=0".into(), "maintenance.auto=false".into()]);
                    continue;
                }
                // A list: emptied, then the user's own again.
                ("credential", _, "helper") => {
                    if seen.insert("credential".into()) {
                        off.set.push("credential.helper=".into());
                        let theirs = all.iter().filter(|s| !s.own && s.key.starts_with("credential.") && s.key.ends_with(".helper") && !s.key.contains('='));
                        off.set.extend(theirs.map(|s| format!("{}={}", s.key, String::from_utf8_lossy(&s.value))));
                    }
                    continue;
                }
                _ => continue,
            };
            // `-c` ends the name at the first `=`.
            if key.contains('=') {
                return Err(cannot(key));
            }
            let theirs = values(false).last().map(|v| String::from_utf8_lossy(v).into_owned());
            if section == "filter" && theirs.is_none() {
                let (into, out) = (var != "smudge", var != "clean");
                match off.filters.iter_mut().find(|f| f.0 == sub) {
                    Some(f) => (f.1, f.2) = (f.1 || into, f.2 || out),
                    None => off.filters.push((sub.into(), into, out)),
                }
            }
            off.set.push(format!("{key}={}", theirs.as_deref().unwrap_or(instead)));
        }
        Ok(off)
    }

    /// The arguments for the call. Files a switched-off filter is for: a call that only looks (`keeps` false, or one like `status`)
    /// takes them as they are on disk. One that puts files into a commit or writes them out fails, because without its filter a file
    /// goes in or comes out wrong (git-crypt's would be committed readable).
    /// Long paths: a copy lies deep in the app's folder, and git on Windows stops at 260 characters unless told not to.
    pub(crate) fn args(&self, call: &[&str], keeps: bool) -> Vec<String> {
        let mut set: Vec<String> = ["core.fsmonitor=false", no_hooks(), "core.longpaths=true", "protocol.ext.allow=never", "submodule.recurse=false"].iter().chain(&HOOKS_OFF).map(|s| s.to_string()).collect();
        set.extend(self.set.iter().cloned());
        let at = settings_end(call);
        let (into, out) = match call.get(at) {
            Some(&("add" | "commit")) => (keeps, false),
            Some(&("merge" | "checkout")) => (false, keeps),
            Some(&"reset") => (false, keeps && call.contains(&"--hard")),
            _ => (false, false),
        };
        for (name, no_into, no_out) in &self.filters {
            if !into && !out || !no_into && !no_out {
                set.push(format!("filter.{name}.required=false"));
            } else if into && *no_into || out && *no_out {
                set.push(format!("filter.{name}.required=true"));
            }
        }
        let mut all: Vec<String> = set.into_iter().flat_map(|s| ["-c".into(), s]).collect();
        all.extend(call[..=at.min(call.len() - 1)].iter().map(|s| s.to_string()));
        // Nor does it start git inside a submodule, which has a config of its own.
        match call[at] {
            "diff" => all.extend(["--no-ext-diff", "--no-textconv", "--submodule=short", "--ignore-submodules=dirty"].map(String::from)),
            "status" => all.push("--ignore-submodules=dirty".into()),
            _ => {}
        }
        all.extend(call[at + 1..].iter().map(|s| s.to_string()));
        all
    }

    /// Said instead of git's error when a call failed for want of a filter.
    pub(super) fn explain(&self, stderr: &str) -> Option<AppError> {
        let (name, ..) = self.filters.iter().find(|(n, ..)| stderr.contains("filter") && stderr.contains(n.as_str()))?;
        Some(AppError::Invalid(format!(
            "This project's own git settings name a program for some of its files (the filter \"{name}\"). MultiZone doesn't run programs a project names, \
             and without it those files would be saved wrong. If you trust it, copy the filter's lines from .git/config into your own git settings (git config --global --edit)."
        )))
    }
}

fn list(dir: &Path) -> Result<Vec<Set>, String> {
    let read = |more: &[&str]| read(dir, &Off::default(), &[&["config", "--list", "-z"], more].concat());
    match read(&["--show-scope"]) {
        Some(out) => parse(&out, true),
        None => parse(&read(&[]).ok_or("Git could not read this project's settings.")?, false),
    }
}

/// A repository can say its files are in another folder (`core.worktree`), where the app would then write and delete. Only the folder its
/// `.git` is in will do; a submodule's settings name that one.
fn stays_home(dir: &Path, all: &[Set]) -> Result<(), String> {
    if !all.iter().any(|s| s.own && s.key == "core.worktree") {
        return Ok(());
    }
    let home = dir.canonicalize().ok().and_then(|d| d.ancestors().find(|a| a.join(".git").exists()).map(Path::to_path_buf));
    let top = read(dir, &Off::default(), &["rev-parse", "--show-toplevel"]).map(|o| String::from_utf8_lossy(&o).trim_end_matches(['\r', '\n']).to_string()).unwrap_or_default();
    if home.is_some() && Path::new(&top).canonicalize().ok() == home {
        return Ok(());
    }
    Err(format!("This project's git settings say its files are in another folder ({top}), so MultiZone doesn't use git here. If that is not meant, take it out: git config --unset core.worktree"))
}

fn read(dir: &Path, off: &Off, call: &[&str]) -> Option<Vec<u8>> {
    let mut cmd = Command::new("git");
    crate::util::program::no_window(&mut cmd).arg("-C").arg(dir).args(off.args(call, false)).stdin(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    crate::turn_changes::run_within(cmd, LIMIT)
}

/// The repositories inside this one that git keeps by their commit only.
fn inner(dir: &Path, off: &Off) -> Result<Vec<PathBuf>, String> {
    let out = read(dir, off, &["ls-files", "-s", "-z"]).ok_or("Git could not list this project's files.")?;
    let path = |e: &[u8]| -> Option<PathBuf> {
        let name = &e.strip_prefix(b"160000 ")?[e.iter().position(|b| *b == b'\t')? - 6..];
        #[cfg(unix)]
        return Some(dir.join(<std::ffi::OsStr as std::os::unix::ffi::OsStrExt>::from_bytes(name)));
        #[cfg(not(unix))]
        Some(dir.join(String::from_utf8_lossy(name).as_ref()))
    };
    Ok(out.split(|b| *b == 0).filter_map(path).filter(|p| p.join(".git").exists()).collect())
}

/// What to switch off for `call` in `dir`, read now: one read for one thing the app does, so what an agent changed since the last counts.
/// Blocking.
pub(crate) fn look(dir: &Path, call: &[&str]) -> Result<Off, String> {
    let call = &call[settings_end(call)..];
    let word = call.first().copied().unwrap_or_default();
    // These read a name or a setting, and start nothing.
    if matches!(word, "config" | "init" | "symbolic-ref") || word == "rev-parse" && !call.iter().any(|a| a.contains(['^', '~', ':'])) {
        return Ok(Off::default());
    }
    let all = list(dir)?;
    stays_home(dir, &all)?;
    let mut off = Off::of(&all)?;
    // Two that ask inside a submodule whether it has changed, whatever they are told. Its settings are read there, under these.
    if matches!(word, "add" | "merge") {
        let mut seen = HashSet::new();
        let mut at = inner(dir, &off)?;
        while let Some(sub) = at.pop() {
            if !sub.canonicalize().is_ok_and(|p| seen.insert(p)) {
                continue;
            }
            let theirs = Off::of(&list(&sub)?)?;
            at.extend(inner(&sub, &theirs)?);
            off.set.extend(theirs.set);
            for (name, ..) in theirs.filters {
                // Only looked at there, unless this repository's own files go through a filter of that name.
                let here = all.iter().any(|s| s.key.starts_with(&format!("filter.{name}.")));
                off.filters.push((name, here, here));
            }
        }
    }
    Ok(off)
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    use super::super::{add_worktree, git, snapshot};
    use super::*;

    fn listed(sets: &[(&str, &str, &str)]) -> Vec<u8> {
        sets.iter().flat_map(|(scope, k, v)| format!("{scope}\0{k}\n{v}\0").into_bytes()).collect()
    }

    fn off(sets: &[(&str, &str, &str)]) -> Vec<String> {
        Off::of(&parse(&listed(sets), true).unwrap()).unwrap().set
    }

    #[test]
    fn only_what_the_repository_alone_names_is_switched_off() {
        let lfs = |scope| [(scope, "filter.lfs.clean", "git-lfs clean -- %f"), (scope, "filter.lfs.smudge", "git-lfs smudge -- %f"), (scope, "filter.lfs.process", "git-lfs filter-process"), (scope, "filter.lfs.required", "true")];
        assert!(off(&lfs("global")).is_empty() && off(&lfs("local")).is_empty() && off(&lfs("unknown")).is_empty());
        assert_eq!(off(&[("local", "filter.lfs.clean", "git-lfs clean -- %f; x")]), ["filter.lfs.clean="]);
        // The user's own, said again by the repository, and put back where the repository says otherwise.
        assert!(off(&[("global", "filter.a.clean", "mine"), ("local", "filter.a.clean", "mine")]).is_empty());
        assert_eq!(off(&[("system", "gpg.program", "/opt/gpg"), ("worktree", "gpg.openpgp.program", "x")]), ["gpg.program=/opt/gpg"]);
        assert_eq!(off(&[("global", "core.sshcommand", "ssh -i k"), ("local", "core.sshcommand", "x")]), ["core.sshcommand=ssh -i k"]);
        assert_eq!(off(&[("global", "credential.helper", "a"), ("global", "credential.https://h.helper", "b"), ("local", "credential.helper", "x"), ("local", "credential.https://i.helper", "y")]),
            ["credential.helper=", "credential.helper=a", "credential.https://h.helper=b"]);
        assert_eq!(off(&[("local", "filter.A.b.smudge", "x"), ("local", "user.name", "t"), ("local", "remote.o.url", "u"), ("local", "remote.o.vcs", "a/b"), ("local", "core.gitproxy", "x"), ("local", "gc.recentobjectshook", "x")]),
            ["filter.A.b.smudge=", "remote.o.vcs=none", "protocol.git.allow=never", "gc.auto=0", "maintenance.auto=false"]);
        // Hooks go whoever named them.
        assert_eq!(off(&[("global", "hook.mine.event", "pre-commit"), ("global", "hook.mine.command", "x"), ("local", "hook.b.command", "x")]), ["hook.mine.enabled=false", "hook.b.enabled=false"]);
    }

    #[test]
    fn a_name_that_cannot_be_switched_off_is_said() {
        for key in ["filter.a=b.clean", "hook.a=b.command"] {
            assert!(Off::of(&parse(&listed(&[("local", key, "x")]), true).unwrap()).err().unwrap().contains(key));
            assert!(off(&[("global", key, "x")]).is_empty(), "the user's own stay");
        }
        assert!(parse(b"local\0filter.\xff.clean\nx\0", true).is_err());
        assert!(parse(b"global\0user.name\n\xff\0", true).is_ok());
        // An older git doesn't say whose a value is: then none is the user's.
        assert_eq!(Off::of(&parse(b"filter.a.clean\nx\0filter.lfs.process\ngit-lfs filter-process\0", false).unwrap()).unwrap().set, ["filter.a.clean="]);
    }

    /// A repository whose settings name `touch <ran>/<what>` for all git may start.
    #[cfg(unix)]
    struct Trap(tempfile::TempDir);

    #[cfg(unix)]
    impl Trap {
        fn new() -> Self {
            let t = Trap(tempfile::tempdir().unwrap());
            std::fs::create_dir_all(t.at("ran")).unwrap();
            t
        }

        fn at(&self, p: &str) -> PathBuf {
            self.0.path().join(p)
        }

        /// `autocrlf` off whatever the computer says: a submodule is cloned before it has settings of its own, and a file that
        /// came out with other line ends differs in length, so git never reads it and its filter never runs.
        fn plain(&self, dir: &str, args: &[&str]) {
            let o = Command::new("git").arg("-C").arg(self.at(dir)).args(["-c", "user.name=t", "-c", "user.email=t@t", "-c", "protocol.file.allow=always", "-c", "core.autocrlf=false"]).args(args).output().unwrap();
            assert!(o.status.success(), "{args:?}: {}", String::from_utf8_lossy(&o.stderr));
        }

        fn repo(&self, dir: &str, files: &[(&str, &str)]) {
            std::fs::create_dir_all(self.at(dir)).unwrap();
            self.plain(dir, &["init", "-q", "-b", "main"]);
            self.plain(dir, &["config", "core.autocrlf", "false"]);
            self.commit(dir, files);
        }

        fn commit(&self, dir: &str, files: &[(&str, &str)]) {
            for (f, text) in files {
                std::fs::write(self.at(dir).join(f), text).unwrap();
            }
            self.plain(dir, &["add", "-A"]);
            self.plain(dir, &["commit", "-q", "-m", "x"]);
        }

        fn set(&self, dir: &str, key: &str) {
            self.plain(dir, &["config", key, &format!("touch '{}'; cat", self.at("ran").join(key.replace('/', "_")).display())]);
        }

        fn ran(&self) -> Vec<String> {
            let mut all: Vec<String> = std::fs::read_dir(self.at("ran")).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
            all.sort();
            all.iter().for_each(|f| std::fs::remove_file(self.at("ran").join(f)).unwrap());
            all
        }
    }

    #[cfg(unix)]
    const ID: [&str; 4] = ["-c", "user.name=t", "-c", "user.email=t@t"];

    #[cfg(unix)]
    #[tokio::test]
    async fn nothing_a_repository_names_runs_in_the_apps_own_calls() {
        let t = Trap::new();
        t.repo("lib", &[("l.txt", "1\n"), (".gitattributes", "*.txt filter=sub\n")]);
        t.repo("repo", &[("a.txt", "1\n2\n3\n4\n5\n"), (".gitattributes", "*.txt filter=f merge=m diff=d\n")]);
        t.plain("repo", &["submodule", "add", "-q", "../lib", "sub"]);
        t.commit("repo", &[("b.txt", "b\n")]);
        t.plain("repo", &["checkout", "-q", "-b", "side"]);
        t.commit("repo", &[("a.txt", "1\n2\n3\n4\nside\n")]);
        t.plain("repo", &["checkout", "-q", "main"]);
        t.commit("repo", &[("a.txt", "main\n2\n3\n4\n5\n")]);
        for key in ["filter.f.clean", "merge.m.driver", "diff.d.textconv", "diff.d.command", "diff.external", "core.fsmonitor", "core.editor", "core.pager", "core.sshCommand", "core.askPass", "credential.helper",
            "gpg.program", "gpg.ssh.program", "gpg.ssh.defaultKeyCommand", "gc.recentObjectsHook", "core.alternateRefsCommand", "sequence.editor", "interactive.diffFilter", "hook.h.command", "trailer.x.command"] {
            t.set("repo", key);
        }
        for (k, v) in [("hook.h.event", "pre-commit"), ("log.showSignature", "true"), ("status.submoduleSummary", "true"), ("diff.submodule", "diff"), ("submodule.recurse", "true"), ("gc.auto", "1")] {
            t.plain("repo", &["config", k, v]);
        }
        t.set("repo/sub", "filter.sub.clean");
        t.set("repo/sub", "filter.sub.process");
        // Holds in a new worktree only.
        std::fs::write(t.at("repo/.git/more"), format!("[filter \"f\"]\n smudge = \"touch '{}'; cat\"\n", t.at("ran/include").display())).unwrap();
        t.plain("repo", &["config", "includeIf.gitdir:**/worktrees/**.path", "more"]);
        let _ = t.ran();

        let (repo, wt) = (t.at("repo"), t.at("wt"));
        // As long as before, so git has to read them to know.
        std::fs::write(repo.join("b.txt"), "c\n").unwrap();
        std::fs::write(repo.join("sub/l.txt"), "2\n").unwrap();
        for args in [vec!["status", "--porcelain"], vec!["diff", "HEAD"], vec!["diff", "--shortstat", "HEAD~1", "HEAD"], vec!["log", "-1", "--format=%H"], vec!["show", "HEAD:a.txt"], vec!["ls-files", "--others"]] {
            git(&repo, &args).await.unwrap_or_else(|e| panic!("{args:?}: {e}"));
            assert_eq!(t.ran(), [""; 0], "{args:?}");
        }
        assert!(git(&repo, &["diff", "HEAD"]).await.unwrap().contains("+c\n"), "what it shows is the file as it is");
        snapshot(&repo).await.unwrap();
        crate::tools::lead::diff(repo.to_str()).await.unwrap();
        assert_eq!(t.ran(), [""; 0]);

        // What goes into a commit without its filter would be wrong there: said, and nothing committed.
        let e = git(&repo, &["add", "-A"]).await.unwrap_err();
        assert!(matches!(&e, AppError::Invalid(why) if why.contains("the filter \"f\"")), "{e}");
        let e = add_worktree(&repo, &wt, &["--detach", &wt.to_string_lossy(), "side"]).await.unwrap_err();
        assert!(e.to_string().contains("the filter \"f\"") && !wt.exists(), "{e}");
        assert_eq!(t.ran(), [""; 0]);

        // The files with no filter: added, committed, merged by git's own rules.
        t.plain("repo", &["config", "--unset", "filter.f.clean"]);
        std::fs::write(t.at("repo/.git/more"), "").unwrap();
        git(&repo, &["add", "-A"]).await.unwrap();
        assert_eq!(t.ran(), [""; 0], "nor in the submodule");
        git(&repo, &[&ID, &["commit", "-q", "-m", "y"][..]].concat()).await.unwrap();
        add_worktree(&repo, &wt, &["--detach", &wt.to_string_lossy(), "HEAD"]).await.unwrap();
        git(&wt, &[&ID, &["merge", "--no-ff", "--no-commit", "-q", "side"][..]].concat()).await.unwrap();
        assert_eq!(std::fs::read_to_string(wt.join("a.txt")).unwrap(), "main\n2\n3\n4\nside\n", "both sides");
        t.plain("repo", &["config", "commit.gpgSign", "true"]);
        let _ = git(&wt, &[&ID, &["commit", "-q", "-m", "z"][..]].concat()).await;
        assert_eq!(t.ran(), [""; 0]);

        // The traps do work.
        t.set("repo", "filter.f.clean");
        std::fs::write(repo.join("b.txt"), "d\n").unwrap();
        let _ = Command::new("git").arg("-C").arg(&repo).args(ID).args(["-c", "gpg.program=true", "commit", "-qam", "z"]).output();
        let ran = t.ran();
        assert!(ran.contains(&"filter.f.clean".into()) && ran.iter().any(|r| r.starts_with("filter.sub.")), "{ran:?}");
    }

    /// A repository's settings can say its files are in another folder (`core.worktree`): the app would write and delete there.
    #[cfg(unix)]
    #[tokio::test]
    async fn the_apps_own_calls_stay_in_the_projects_folder() {
        let t = Trap::new();
        t.repo("repo", &[("a.txt", "one\n")]);
        t.plain("repo", &["worktree", "add", "-q", "--detach", "../goal", "HEAD"]);
        t.plain("repo", &["branch", "side"]);
        std::fs::create_dir_all(t.at("outside")).unwrap();
        std::fs::write(t.at("outside/mine.txt"), "mine\n").unwrap();
        let outside = t.at("outside").display().to_string();
        let kept = || std::fs::read_dir(t.at("outside")).unwrap().flatten().map(|e| e.file_name().into_string().unwrap()).collect::<Vec<_>>();
        t.plain("repo", &["config", "extensions.worktreeConfig", "true"]);
        t.plain("goal", &["config", "--worktree", "core.worktree", &outside]);
        let merged = crate::goals::merge_item(&t.at("goal"), "side", None, LIMIT, &serde_json::Value::Null).await;
        assert_eq!(kept(), ["mine.txt"], "a goal's copy");
        assert!(merged.is_err_and(|e| e.to_string().contains("core.worktree")));
        t.plain("repo", &["config", "core.worktree", &outside]);
        for args in [&["reset", "-q", "--hard"][..], &["clean", "-fdq"], &["checkout", "-q", "side"]] {
            assert!(git(&t.at("repo"), args).await.is_err(), "{args:?}");
            assert_eq!(kept(), ["mine.txt"], "{args:?}");
        }
        // A submodule's settings name its folder too, and that one is right; a folder inside a project is in it.
        t.repo("lib", &[("l.txt", "1\n")]);
        t.repo("whole", &[("b.txt", "1\n")]);
        t.plain("whole", &["submodule", "add", "-q", "../lib", "sub"]);
        std::fs::create_dir(t.at("whole/sub/in")).unwrap();
        for dir in ["whole", "whole/sub", "whole/sub/in"] {
            git(&t.at(dir), &["status", "--porcelain"]).await.unwrap();
        }
    }

    /// A repository cloned in part fetches what it lacks in the middle of a call, by a program its settings may name.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_missing_file_is_fetched_by_gits_own_program_or_not_at_all() {
        let t = Trap::new();
        t.repo("src", &[("a.txt", "one\n")]);
        t.plain("src", &["config", "uploadpack.allowFilter", "true"]);
        t.plain("src", &["config", "uploadpack.allowAnySHA1InWant", "true"]);
        t.plain("", &["clone", "-q", "--no-checkout", "--filter=blob:none", &format!("file://{}", t.at("src").display()), "part"]);
        t.plain("", &["clone", "-q", "--no-checkout", "--filter=blob:none", &format!("file://{}", t.at("src").display()), "trap"]);
        t.set("trap", "remote.origin.uploadpack");
        assert!(git(&t.at("trap"), &["show", "HEAD:a.txt"]).await.is_err());
        assert_eq!(t.ran(), [""; 0]);
        assert_eq!(git(&t.at("part"), &["show", "HEAD:a.txt"]).await.unwrap(), "one\n");
        // `ext::` runs whatever the address says.
        t.plain("", &["clone", "-q", "--no-checkout", "--filter=blob:none", &format!("file://{}", t.at("src").display()), "ext"]);
        t.plain("ext", &["config", "remote.origin.url", &format!("ext::touch {}", t.at("ran/ext").display())]);
        t.plain("ext", &["config", "protocol.ext.allow", "always"]);
        assert!(git(&t.at("ext"), &["show", "HEAD:a.txt"]).await.is_err());
        assert_eq!(t.ran(), [""; 0]);
    }

    /// Git LFS set up in the repository, and a filter from the user's own config, by stand-ins.
    #[cfg(unix)]
    #[test]
    fn git_lfs_and_the_users_own_filters_go_on() {
        use std::os::unix::fs::PermissionsExt;
        let t = Trap::new();
        t.repo("repo", &[("a.bin", "big\n"), ("a.own", "own\n")]);
        std::fs::create_dir(t.at("bin")).unwrap();
        std::fs::write(t.at("bin/git-lfs"), "#!/bin/sh\necho \"lfs $1\"\n").unwrap();
        std::fs::set_permissions(t.at("bin/git-lfs"), std::fs::Permissions::from_mode(0o755)).unwrap();
        for (k, v) in [("filter.lfs.clean", "git-lfs clean -- %f"), ("filter.lfs.smudge", "git-lfs smudge -- %f"), ("filter.lfs.required", "true"), ("filter.own.clean", "echo theirs")] {
            t.plain("repo", &["config", k, v]);
        }
        std::fs::write(t.at("global"), "[filter \"own\"]\n clean = echo mine\n required = true\n").unwrap();
        std::fs::write(t.at("repo/.gitattributes"), "*.bin filter=lfs\n*.own filter=own\n").unwrap();
        // Changed in length, so `add` reads them again however long ago they were committed: a filter runs only on what is read.
        std::fs::write(t.at("repo/a.bin"), "bigger\n").unwrap();
        std::fs::write(t.at("repo/a.own"), "owned\n").unwrap();
        let path = format!("{}:{}", t.at("bin").display(), std::env::var("PATH").unwrap());
        let run = |args: &[String]| {
            let o = Command::new("git").arg("-C").arg(t.at("repo")).args(args).env("PATH", &path).env("GIT_CONFIG_GLOBAL", t.at("global")).output().unwrap();
            assert!(o.status.success(), "{args:?}: {}", String::from_utf8_lossy(&o.stderr));
            o.stdout
        };
        let off = Off::of(&parse(&run(&["config", "--list", "-z", "--show-scope"].map(String::from)), true).unwrap()).unwrap();
        run(&off.args(&["add", "-A"], true));
        assert_eq!(run(&["show", ":a.bin", ":a.own"].map(String::from)), b"lfs clean\nmine\n");
        std::fs::remove_file(t.at("repo/a.bin")).unwrap();
        run(&off.args(&[&ID, &["commit", "-q", "-m", "y"][..]].concat(), true));
        run(&off.args(&["reset", "-q", "--hard"], true));
        assert_eq!(std::fs::read_to_string(t.at("repo/a.bin")).unwrap(), "lfs smudge\n");
    }
}
