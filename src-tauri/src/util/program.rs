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
    utf8_python(cmd);
    match cmd_line(prog, args) {
        #[cfg(windows)]
        Some(line) => std::os::windows::process::CommandExt::raw_arg(cmd, line),
        _ => cmd.args(args),
    };
}

/// Python prints to a pipe on Windows in the old Windows letters (its docs, `sys.stdout`): `é` came out broken, and `→` ended the script with an error.
pub fn utf8_python(cmd: &mut std::process::Command) {
    if std::env::var_os("PYTHONIOENCODING").is_none() {
        cmd.env("PYTHONIOENCODING", "utf-8");
    }
}

/// With `/S`, cmd takes off the first and the last quote and runs what is between. `chcp`: what it prints is UTF-8, not the console's old letters.
fn cmd_line(prog: &str, args: &[String]) -> Option<String> {
    match args {
        [c, line] if prog == "cmd" && c == "/C" => Some(format!("/S /C \"chcp 65001 >nul & {line}\"")),
        _ => None,
    }
}

/// What starts PowerShell for one whole script, which it reads as [`powershell_script`] gives it. With `-Command -` it reads a script as if
/// typed at its prompt (Microsoft's about_Pwsh): a block over several lines at the end, or with an empty line in it, was not
/// run at all and still ended well, and accents came in by the console's old letters.
pub const POWERSHELL: [&str; 4] = [
    "-NoProfile",
    "-NonInteractive",
    "-Command",
    "$OutputEncoding=[Console]::OutputEncoding=[Text.Encoding]::UTF8; . ([ScriptBlock]::Create([Regex]::Unescape([Console]::In.ReadToEnd())))",
];

/// `script` for the standard input of [`POWERSHELL`], ending with the exit code of its last command: plain ASCII, whatever letters the
/// console has, with the rest written as `[Regex]::Unescape` reads it. Not base64: virus scanners take that for something hidden.
pub fn powershell_script(script: &str) -> String {
    let whole = format!("{script}\n\nif ($?) {{ exit 0 }} elseif ($LASTEXITCODE) {{ exit $LASTEXITCODE }} else {{ exit 1 }}");
    whole.encode_utf16().fold(String::with_capacity(whole.len()), |mut out, unit| {
        match unit {
            0x5C => out.push_str(r"\\"),
            0x0A => out.push_str(r"\n"),
            0x0D => out.push_str(r"\r"),
            0x20..=0x7E => out.push(unit as u8 as char),
            _ => out.push_str(&format!("\\u{unit:04X}")),
        }
        out
    })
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
        assert_eq!(cmd_line("cmd", &args(&["/C", r#""C:\a b\t.exe" -k "x y""#])).unwrap(), r#"/S /C "chcp 65001 >nul & "C:\a b\t.exe" -k "x y"""#);
        assert_eq!(cmd_line("bash", &args(&["-c", "x"])), None);
        let mut c = std::process::Command::new("bash");
        shell_args(&mut c, "bash", &args(&["-c", "x"]));
        assert!(std::env::var_os("PYTHONIOENCODING").is_some() || c.get_envs().any(|(k, v)| k == "PYTHONIOENCODING" && v == Some("utf-8".as_ref())));
        assert_eq!(cmd_line("cmd", &args(&[])), None);
    }

    /// Run by PowerShell itself where there is one: always on Windows, elsewhere with `MZ_PWSH=<path of pwsh>`.
    #[test]
    fn powershell_runs_a_whole_script_and_says_how_it_ended() {
        use std::io::Write;
        let shell = std::env::var("MZ_PWSH").ok().or_else(|| cfg!(windows).then(|| "powershell".into()));
        let block = "if ($true) {\n  \"a é\"\n\n  \"b\"\n}";
        assert!(powershell_script("a\\b\r\n\té😀").starts_with(r"a\\b\r\n\u0009\u00E9\uD83D\uDE00\n\nif "));
        let Some(shell) = shell else { return };
        for (script, out, code) in [(block, "a é b", 0), ("exit 5", "", 5), ("\"x\"\nthrow 'no'", "x", 1), ("param($a = 3)\n\"a=$a\" # end", "a=3", 0), ("if (", "", 1),
            ("@'\n😀 \\u0041 \\n C:\\new\\table\\\n'@\n'\\\\x'", r"😀 \u0041 \n C:\new\table\ \\x", 0)] {
            let mut c = std::process::Command::new(&shell);
            no_window(&mut c).args(POWERSHELL).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null());
            let mut child = c.spawn().unwrap();
            child.stdin.take().unwrap().write_all(powershell_script(script).as_bytes()).unwrap();
            let o = child.wait_with_output().unwrap();
            let said = String::from_utf8(o.stdout).unwrap().split_whitespace().collect::<Vec<_>>().join(" ");
            assert_eq!((said.trim_start_matches('\u{feff}'), o.status.code()), (out, Some(code)), "{script}");
        }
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
