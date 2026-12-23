//! File names that come from outside (a pack, an upload, a page's title), as every system reads them alike.

use std::borrow::Cow;

/// A name Windows keeps for a device, with any ending: `con`, `NUL.txt`, `com1.tar.gz`.
fn device(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or("").trim_end().to_lowercase();
    let port = |p: &str| stem.strip_prefix(p).is_some_and(|n| n.chars().count() == 1 && n.contains(|c: char| c.is_ascii_digit() || "¹²³".contains(c)));
    ["con", "prn", "aux", "nul", "conin$", "conout$"].contains(&stem.as_str()) || port("com") || port("lpt")
}

/// `name` as the name of one file and nothing else on every system: no folder, no stream (`a:b`), nothing Windows drops from the end
/// (a dot, a space), no device; on Windows also none of the signs only it refuses (`what?.md`). Unchanged when it already is one.
pub fn plain(name: &str) -> Cow<'_, str> {
    plain_on(name, cfg!(windows))
}

fn plain_on(name: &str, windows: bool) -> Cow<'_, str> {
    let odd = |c: char| matches!(c, '/' | '\\' | ':') || c.is_control() || windows && matches!(c, '?' | '*' | '"' | '<' | '>' | '|');
    let end = name.trim_end_matches(['.', ' ']);
    let name = if end.contains(odd) { Cow::Owned(end.replace(odd, "-")) } else { Cow::Borrowed(end) };
    match &*name {
        "" => "file".into(),
        n if device(n) => format!("_{n}").into(),
        _ => name,
    }
}

/// Is `rel` a relative path of [`plain`] names, with `/` between them?
pub fn is_plain_path(rel: &str) -> bool {
    rel.split('/').all(|n| plain(n) == n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_from_outside_is_one_file_on_every_system() {
        for good in ["SKILL.md", ".env", "a b.txt", "ünï.md", "console.md", "com10.txt", "common", "auxiliary.py", "v1.2..3", "_con"] {
            assert_eq!(plain(good), good);
        }
        assert_eq!((plain_on("what?.md", false), plain_on("what?.md", true)), ("what?.md".into(), "what-.md".into()));
        assert_eq!(plain_on(r#"a<b>"c"|*.txt"#, true), "a-b--c---.txt");
        for (odd, is) in [
            ("a:b.txt", "a-b.txt"), ("a.md::$DATA", "a.md--$DATA"), (r"x\y", "x-y"), ("x/y", "x-y"), ("run.bat.", "run.bat"), ("run.bat . ", "run.bat"), ("a\nb", "a-b"),
            ("", "file"), ("..", "file"), (".", "file"), ("CON", "_CON"), ("nul.txt", "_nul.txt"), ("aux .md", "_aux .md"), ("Com1.tar.gz", "_Com1.tar.gz"), ("lpt².md", "_lpt².md"), ("CONIN$", "_CONIN$"),
        ] {
            assert_eq!(plain(odd), is, "{odd:?}");
            assert_eq!(plain(is), is, "{is:?} stays");
        }
        for good in ["SKILL.md", "scripts/go.sh", "a/b/.hidden"] {
            assert!(is_plain_path(good), "{good}");
        }
        for bad in ["", "/etc/x", "../x", "a/../../b", "a//b", "a/./b", "a/", "./a", r"scripts\go.sh", "C:/x", "C:x", "a.sh:x", "scripts /go", "nul/x"] {
            assert!(!is_plain_path(bad), "{bad}");
        }
    }
}
