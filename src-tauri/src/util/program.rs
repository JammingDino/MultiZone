//! Locating executables on PATH the way a shell would.
//!
//! `Command::new("foo")` bottoms out in `CreateProcess` on Windows, which does
//! *not* consult PATHEXT. A bare name therefore only ever matches `foo.exe` —
//! so anything shipped as a `.cmd`/`.bat` shim (npx, npm, pnpm, and most Node
//! CLIs, plus version-manager shims like pyenv-win) fails with "program not
//! found" even though it is installed and on PATH.
//!
//! On non-Windows the OS resolves PATH itself and there is nothing to do.

#[cfg(windows)]
use std::path::{Path, PathBuf};

#[cfg(windows)]
fn pathext() -> Vec<String> {
    std::env::var("PATHEXT")
        .unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into())
        .split(';')
        .map(|e| e.trim().to_ascii_lowercase())
        .filter(|e| !e.is_empty())
        .collect()
}

/// Find `program` on PATH, trying each PATHEXT extension in order.
///
/// Returns `None` when nothing matches, so callers can fall through to spawning
/// the bare name and surface the OS's own error.
#[cfg(windows)]
pub fn resolve(program: &str) -> Option<PathBuf> {
    // An explicit path needs no lookup.
    if program.contains('/') || program.contains('\\') {
        let p = Path::new(program);
        return p.is_file().then(|| p.to_path_buf());
    }

    let path_var = std::env::var_os("PATH")?;

    // An already-extensioned name is taken as-is.
    if Path::new(program).extension().is_some() {
        for dir in std::env::split_paths(&path_var) {
            let cand = dir.join(program);
            if cand.is_file() {
                return Some(cand);
            }
        }
    }

    // PATH order is outer so the first directory wins, matching shell behaviour.
    let exts = pathext();
    for dir in std::env::split_paths(&path_var) {
        for ext in &exts {
            let cand = dir.join(format!("{program}{ext}"));
            if cand.is_file() {
                return Some(cand);
            }
        }
    }
    None
}

/// Build a `tokio::process::Command` for `program`. A batch shim is spawned by its own path: std then runs `cmd.exe` itself
/// and escapes every argument for it. `cmd /C <shim> "an argument"` loses the outer quotes, so a shim under
/// `C:\Program Files` was not found.
pub fn command(program: &str) -> tokio::process::Command {
    #[cfg(windows)]
    return tokio::process::Command::new(resolve(program).unwrap_or_else(|| program.into()));
    #[cfg(not(windows))]
    tokio::process::Command::new(program)
}

/// No console window for a console program: the app has no console of its own, so Windows opens one for each it starts.
pub fn no_window(cmd: &mut std::process::Command) -> &mut std::process::Command {
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(cmd, 0x0800_0000); // CREATE_NO_WINDOW
    cmd
}

/// [`no_window`], on a new tokio command.
pub fn quiet(program: impl AsRef<std::ffi::OsStr>) -> tokio::process::Command {
    let mut c = tokio::process::Command::new(program);
    no_window(c.as_std_mut());
    c
}

/// Give a shell its arguments. What `cmd /C` is to run goes as it was written: std quotes for programs that read `\"` as a
/// quote, and cmd doesn't, so a command with quotes in it broke.
pub fn shell_args(cmd: &mut std::process::Command, prog: &str, args: &[String]) {
    match cmd_line(prog, args) {
        #[cfg(windows)]
        Some(line) => std::os::windows::process::CommandExt::raw_arg(cmd, line),
        _ => cmd.args(args),
    };
}

/// With `/S`, cmd takes off the first and the last quote and runs what is between.
fn cmd_line(prog: &str, args: &[String]) -> Option<String> {
    match args {
        [c, line] if prog == "cmd" && c == "/C" => Some(format!("/S /C \"{line}\"")),
        _ => None,
    }
}

/// Run a script for a test. On Windows with the `sh` that comes with git, which isn't on its PATH; a path in it goes in single
/// quotes, as `\` is an escape.
#[cfg(test)]
pub(crate) fn sh(dir: &std::path::Path, script: &str) {
    #[cfg(windows)]
    let sh = {
        let at = no_window(&mut std::process::Command::new("git")).arg("--exec-path").output().unwrap().stdout; // Git/mingw64/libexec/git-core
        Path::new(String::from_utf8_lossy(&at).trim()).ancestors().nth(3).unwrap().join("bin/sh.exe")
    };
    #[cfg(not(windows))]
    let sh = "sh";
    assert!(no_window(&mut std::process::Command::new(sh)).arg("-c").arg(script).current_dir(dir).status().unwrap().success(), "{script}");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cmd_gets_a_command_with_quotes_as_it_was_written() {
        let args = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(cmd_line("cmd", &args(&["/C", r#""C:\a b\t.exe" -k "x y""#])).unwrap(), r#"/S /C ""C:\a b\t.exe" -k "x y"""#);
        assert_eq!(cmd_line("bash", &args(&["-c", "x"])), None);
        assert_eq!(cmd_line("cmd", &args(&[])), None);
    }

    #[cfg(windows)]
    #[test]
    fn cmd_runs_a_command_with_quotes() {
        let mut c = std::process::Command::new("cmd");
        shell_args(no_window(&mut c), "cmd", &["/C".into(), r#"echo "a b"& echo "c""#.into()]);
        let out = String::from_utf8_lossy(&c.output().unwrap().stdout).into_owned();
        assert_eq!(out.split_whitespace().collect::<Vec<_>>(), ["\"a", "b\"", "\"c\""]);
    }

    /// The lines of a source file that start a program which may open a console window.
    fn bare_starts(text: &str) -> Vec<String> {
        const NOT_ON_WINDOWS: [&str; 6] = ["\"ps\"", "\"kill\"", "\"df\"", "\"ifconfig\"", "\"/usr/bin/", "\"sh\""];
        let lines: Vec<&str> = text.split("\nmod tests").next().unwrap().lines().collect();
        let starts = lines.iter().enumerate().filter_map(|(i, l)| {
            let program = l.split_once("Command::new(").filter(|_| !l.trim_start().starts_with("//"))?.1;
            let near = lines[i.saturating_sub(1)..lines.len().min(i + 30)].join("\n");
            let fine = ["creation_flags(", "no_window(", "#[cfg(not(windows))]", "// opens its own window"].iter().any(|s| near.contains(s));
            (!fine && !NOT_ON_WINDOWS.iter().any(|n| program.starts_with(n))).then(|| format!("{}: {}", i + 1, l.trim()))
        });
        starts.collect()
    }

    /// Every program started on Windows is started without a console window.
    #[test]
    fn no_console_window_is_left_to_chance() {
        fn rs(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
            for e in std::fs::read_dir(dir).unwrap().flatten() {
                match e.path() {
                    p if p.is_dir() => rs(&p, out),
                    p if p.extension().is_some_and(|x| x == "rs") => out.push(p),
                    _ => {}
                }
            }
        }
        assert_eq!(bare_starts("let o = Command::new(\"git\").output();\n").len(), 1);
        assert!(bare_starts("let mut c = Command::new(\"git\");\nno_window(&mut c);\n").is_empty());
        let mut files = Vec::new();
        rs(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut files);
        let bad: Vec<String> = files
            .iter()
            .flat_map(|f| {
                let text = std::fs::read_to_string(f).unwrap();
                bare_starts(&text).into_iter().map(|l| format!("{}: {l}", f.display())).collect::<Vec<_>>()
            })
            .collect();
        assert!(bad.is_empty(), "start these with program::quiet or no_window:\n{}", bad.join("\n"));
    }
}
