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

/// The first `max` characters of `s`, never ending inside a letter and its marks or inside an emoji (scripts.ts `cut`).
pub fn cut(s: &str, max: usize) -> &str {
    let Some((hard, _)) = s.char_indices().nth(max) else { return s };
    let mut at = hard;
    while at > 0 && joined(&s[..at], &s[at..]) {
        at -= s[..at].chars().next_back().map_or(1, char::len_utf8);
    }
    &s[..if at == 0 { hard } else { at }] // a pile of marks longer than the room is cut anyway
}

/// [`cut`] for what a model reads: what was cut says so, or it passes for the whole.
pub fn marked(s: &str, max: usize) -> String {
    let head = cut(s, max);
    if head.len() == s.len() { head.to_string() } else { format!("{head}… [cut]") }
}

/// The last `max` characters of `s`, never starting inside one.
pub fn cut_tail(s: &str, max: usize) -> &str {
    let mut at = s.char_indices().rev().take(max).last().map_or(s.len(), |(i, _)| i);
    while at > 0 && at < s.len() && joined(&s[..at], &s[at..]) {
        at += s[at..].chars().next().map_or(1, char::len_utf8);
    }
    &s[at..]
}

/// Do the two sides of a cut belong to one thing as it is seen?
fn joined(before: &str, after: &str) -> bool {
    static GOES_ON: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"^[\p{M}\x{200C}\x{200D}\x{1160}-\x{11FF}\x{0E33}\x{0EB3}\x{FF9E}\x{FF9F}\x{1F3FB}-\x{1F3FF}\x{E0020}-\x{E007F}]").unwrap());
    let Some(next) = after.chars().next() else { return false };
    let flag = |c: &char| matches!(*c, '\u{1F1E6}'..='\u{1F1FF}');
    GOES_ON.is_match(after)
        || before.ends_with('\u{200D}')
        // An Indian virama ties the next letter to the one before.
        || (next.is_alphabetic() && before.ends_with(['\u{94D}', '\u{9CD}', '\u{A4D}', '\u{ACD}', '\u{B4D}', '\u{C4D}', '\u{CCD}', '\u{D4D}', '\u{1039}', '\u{17D2}']))
        || (flag(&next) && before.chars().rev().take_while(flag).count() % 2 == 1)
}

/// A name inside the app's own sentence: whatever it is written in, the words round it keep their order (scripts.ts `isolated`).
/// `ltr` for a file or address, whose ending then stays at the right end.
pub fn isolated(name: &str, ltr: bool) -> String {
    if !name.chars().any(|c| matches!(c as u32, 0x0590..=0x08FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFC | 0x10800..=0x10FFF | 0x1E800..=0x1EFFF)) {
        return name.to_string();
    }
    let inner: String = name.chars().filter(|c| !matches!(c, '\u{2066}'..='\u{2069}')).collect();
    let inner = if ltr { inner.replace('/', "\u{200E}/").replace('\\', "\u{200E}\\") } else { inner };
    format!("{}{inner}\u{2069}", if ltr { '\u{2066}' } else { '\u{2068}' })
}

/// A title in any script as part of a file's or a branch's name (exportText.ts `fileSlug`), at most `max` characters and 150
/// bytes: ids and endings go after it. Empty when nothing of it is a letter or a number.
pub fn slug(title: &str, max: usize) -> String {
    static NOT_WORDS: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"(?:[^\p{L}\p{M}\p{N}]\p{M}*)+").unwrap());
    let all = NOT_WORDS.replace_all(&title.to_lowercase(), "-").into_owned();
    let mut s = cut(all.trim_matches('-'), max);
    while s.len() > 150 {
        s = cut(s, s.chars().count() - 1);
    }
    s.trim_end_matches('-').to_string()
}

/// `word` as typed and, for Korean, with its syllables whole and in their parts: text from a Mac's file names and some
/// documents holds the parts, a keyboard types the whole.
pub fn hangul(word: &str) -> [String; 3] {
    let (mut parts, mut whole) = (String::new(), String::new());
    for c in word.chars() {
        let n = c as u32;
        if (0xAC00..=0xD7A3).contains(&n) {
            let s = n - 0xAC00;
            parts.extend([0x1100 + s / 588, 0x1161 + s % 588 / 28].into_iter().chain((s % 28 > 0).then(|| 0x11A7 + s % 28)).filter_map(char::from_u32));
        } else {
            parts.push(c);
        }
        let last = whole.chars().next_back().map_or(0, |c| c as u32);
        let joined = match n {
            0x1161..=0x1175 if (0x1100..=0x1112).contains(&last) => Some(0xAC00 + (last - 0x1100) * 588 + (n - 0x1161) * 28),
            0x11A8..=0x11C2 if (0xAC00..=0xD7A3).contains(&last) && (last - 0xAC00) % 28 == 0 => Some(last + n - 0x11A7),
            _ => None,
        };
        match joined.and_then(char::from_u32) {
            Some(j) => { whole.pop(); whole.push(j) }
            None => whole.push(c),
        }
    }
    [word.to_string(), parts, whole]
}

/// Is `rel` a relative path of [`plain`] names, with `/` between them? A long one that is there already is one too.
pub fn is_plain_path(rel: &str) -> bool {
    rel.split('/').all(|n| plain_on(n, cfg!(windows)) == n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn korean_is_looked_for_whole_and_in_parts() {
        let parts = "\u{1109}\u{1165}\u{110B}\u{116E}\u{11AF}";
        assert_eq!(hangul("서울"), ["서울".to_string(), parts.to_string(), "서울".to_string()]);
        assert_eq!(hangul(parts)[2], "서울");
    }

    #[test]
    fn any_script_is_cut_whole_named_and_set_apart() {
        assert_eq!((cut("ab👨‍👩‍👧", 4), cut("ab👍🏽", 3), cut("कि", 1), cut("xक्ष", 3), cut("🇳🇿🇯🇵", 3)), ("ab", "ab", "क", "x", "🇳🇿"));
        assert_eq!((cut_tail("x👨‍👩‍👧z", 2), cut_tail("abc", 2)), ("z", "bc"));
        assert_eq!((slug("東京 の Plan!", 30), slug("❤️ list", 30), slug("🙂", 30)), ("東京-の-plan".into(), "list".into(), String::new()));
        assert_eq!((isolated("a.txt", true), isolated("א\u{2069}.txt", true)), ("a.txt".into(), "\u{2066}א.txt\u{2069}".into()));
    }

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
