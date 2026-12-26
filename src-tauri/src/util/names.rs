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
    short(plain_on(name, cfg!(windows)))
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

/// At most 200 bytes (a file system takes 255, and copies and " (2)" need room), the ending kept.
fn short(name: Cow<'_, str>) -> Cow<'_, str> {
    if name.len() <= 200 {
        return name;
    }
    let ext = name.rfind('.').map(|i| &name[i..]).filter(|e| e.len() <= 20).unwrap_or("");
    let mut end = 200 - ext.len();
    while !name.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}{ext}", name[..end].trim_end_matches(['.', ' '])).into()
}

/// A name as it is shown, on one line: line breaks and control characters become a space, ends are trimmed, and a name with
/// nothing in it that can be seen (spaces, joiners, direction marks) is empty.
pub fn shown(name: &str) -> String {
    let unseen = |c: char| c.is_whitespace() || matches!(c as u32, 0x00AD | 0x034F | 0x061C | 0x115F | 0x1160 | 0x180E | 0x200B..=0x200F | 0x202A..=0x202E | 0x2060..=0x2064 | 0x2066..=0x206F | 0x2800 | 0x3164 | 0xFE00..=0xFE0F | 0xFEFF | 0xFFA0 | 0xE0000..=0xE0FFF);
    let line = name.replace("\r\n", " ").replace(|c: char| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'), " ");
    if line.chars().all(unseen) { String::new() } else { line.trim().to_string() }
}

/// Is `rel` a relative path of [`plain`] names, with `/` between them? A long one that is there already is one too.
pub fn is_plain_path(rel: &str) -> bool {
    rel.split('/').all(|n| plain_on(n, cfg!(windows)) == n)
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
        let long = plain(&format!("{}.pdf", "ก".repeat(100))).into_owned();
        assert!(long.len() <= 200 && long.ends_with("ก.pdf") && plain(&long) == long, "{long}");
        for blank in ["", "   ", "\u{200b}\u{200b}\u{2060}\u{200e}", "\u{3164}", "\n\t"] {
            assert_eq!(shown(blank), "", "{blank:?}");
        }
        assert_eq!(shown(" line one\r\nline two\nthree "), "line one line two three");
        for kept in ["👨\u{200d}👩\u{200d}👧", "❤\u{fe0f}", "می\u{200c}خواهم", ".env", "<b> & \"q\""] {
            assert_eq!(shown(kept), kept);
        }
        // One that is there already keeps its name, though a new one is made shorter.
        for good in ["SKILL.md", "scripts/go.sh", "a/b/.hidden", &format!("notes/{}.md", "ก".repeat(80))] {
            assert!(is_plain_path(good), "{good}");
        }
        for bad in ["", "/etc/x", "../x", "a/../../b", "a//b", "a/./b", "a/", "./a", r"scripts\go.sh", "C:/x", "C:x", "a.sh:x", "scripts /go", "nul/x"] {
            assert!(!is_plain_path(bad), "{bad}");
        }
    }
}
