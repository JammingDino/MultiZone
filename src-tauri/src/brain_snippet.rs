//! What a search result shows of a passage: a line or two of plain words from
//! where it matches best, without markdown, tables' pipes, formula source, code
//! or JSON. The agents' tool gets `passage` instead: the raw text, and more of it.

use regex::{Captures, Regex, Replacer};
use std::borrow::Cow;
use std::sync::LazyLock;

/// About two lines of a result.
const LEN: usize = 240;
/// What an agent reads of a passage.
const PASSAGE: usize = 600;

#[derive(Debug, Default, PartialEq)]
pub struct Shown {
    pub text: String,
    /// The words in the title and in `text` that matched, as they stand there, for highlighting.
    pub marks: Vec<String>,
}

macro_rules! re {
    ($name:ident, $re:expr) => {
        static $name: LazyLock<Regex> = LazyLock::new(|| Regex::new($re).unwrap());
    };
}
re!(BLOCK_MATH, r"(?s)\$\$.*?\$\$|\\\[.*?\\\]");
re!(INLINE_MATH, r"\\\((.+?)\\\)|\$([^\s$](?:[^$\n]*[^\s$])?)\$");
re!(TEX, r"\\(?:[,;!]|(?:frac|sum|int|left|right|begin|end|sqrt|cdot|times|infty|quad|text|math\w+|partial|nabla|theta|pi|alpha|beta|lambda|sigma|omega|bmod|approx|leq?|geq?|neq?|to|cos|sin|log|ln)\b)");
re!(JSON_LINE, r#"^\s*(?:[\[{].*"\s*:|"[^"]+"\s*:|[\s{}\[\](),;"]+$)"#);
re!(JSON_TAIL, r#"\[?\{\s*"[^"]+"\s*:.*$"#);
re!(TABLE_RULE, r"^[\s|:+-]*-{2,}[\s|:+-]*$");
re!(RULE, r"^\s*(?:[-*_=]\s*){3,}$");
re!(LEAD, r"^\s*(?:>\s*)*(?:#{1,6}\s+|[-*+•]\s+(?:\[[ xX]\]\s+)?|\d{1,3}[.)]\s+)?");
re!(LINK, r"!?\[([^\]]*)\]\((?:[^()\s]|\([^)]*\))*(?:\s+[^)]*)?\)");
re!(TAG, r"(?i)</?(?:br|b|i|u|p|div|span|details|summary|sub|sup|strong|em|a|img|kbd|li|ul|ol|table|thead|tbody|tr|td|th|h[1-6]|hr|code|pre)(?:\s[^>]*)?/?>|<!--.*?-->");
re!(STAR, r"(^|[\s(])\*([^*\s](?:[^*]*[^*\s])?)\*");
re!(UNDER, r"(^|[\s(])_{1,2}([^_\s](?:[^_]*[^_\s])?)_{1,2}($|[\s).,;:!?])");
re!(ESCAPED, r"\\([*_`$#|~\[\]()])");

/// One sentence, list item or table row in plain words.
struct Unit {
    text: String,
    you: bool,
}

/// `re` replaced in `s`, looked for only when `s` holds what every match must: most lines are plain already.
fn swap<'a>(s: Cow<'a, str>, needs: char, re: &Regex, with: impl Replacer) -> Cow<'a, str> {
    if !s.contains(needs) {
        return s;
    }
    match re.replace_all(&s, with) {
        Cow::Owned(new) => Cow::Owned(new),
        Cow::Borrowed(_) => s,
    }
}

fn formula(c: &Captures, line: &str) -> String {
    let whole = c.get(0).unwrap();
    let dollars = c.get(2);
    let m = c.get(1).or(dollars).unwrap().as_str().trim();
    // "$5 and $10" is money: a formula has its own signs, or is one short name.
    let formula = m.contains(['\\', '^', '_', '{', '=']) || (m.chars().count() <= 3 && m.chars().all(char::is_alphabetic));
    if dollars.is_some() && (!formula || line[whole.end()..].starts_with(|c: char| c.is_ascii_digit())) {
        return whole.as_str().to_string();
    }
    if m.contains(['\\', '^', '_', '{']) { "…".into() } else { m.into() }
}

fn inline(line: &str) -> String {
    let mut s = Cow::Borrowed(line);
    if line.contains(['$', '\\']) {
        s = Cow::Owned(INLINE_MATH.replace_all(line, |c: &Captures| formula(c, line)).into_owned());
    }
    s = swap(s, '[', &LINK, "$1");
    s = swap(s, '<', &TAG, " ");
    s = swap(s, '{', &JSON_TAIL, "…");
    if s.contains(['*', '~', '`']) {
        s = Cow::Owned(s.replace("**", "").replace("~~", "").replace('`', ""));
    }
    s = swap(s, '*', &STAR, "$1$2");
    s = swap(s, '_', &UNDER, "$1$2$3");
    s = swap(s, '\\', &ESCAPED, "$1");
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn has_tex(s: &str) -> bool {
    s.contains('\\') && TEX.is_match(s)
}

/// A table row's cells, or None for any other line.
fn cells(line: &str) -> Option<String> {
    let t = line.trim();
    if !(t.starts_with('|') && t.len() > 1 || t.matches(" | ").count() >= 2) {
        return None;
    }
    let row: Vec<String> = t.split('|').map(inline).filter(|c| !c.is_empty()).collect();
    Some(row.join(", "))
}

fn sentences(line: &str, out: &mut Vec<Unit>, you: bool) {
    let mut from = 0;
    let mut prev = ' ';
    for (i, c) in line.char_indices() {
        if c == ' ' && matches!(prev, '.' | '!' | '?') && line[i + 1..].starts_with(|n: char| n.is_uppercase() || n.is_numeric() || n == '"' || n == '“') {
            // "e.g. 3" and "J. Smith" go on: a sentence's last word is longer than a letter.
            let last = line[from..i].rsplit(' ').next().unwrap_or("");
            if last.chars().filter(|c| c.is_alphanumeric()).count() > 2 {
                out.push(Unit { text: line[from..i].into(), you });
                from = i + 1;
            }
        }
        prev = c;
    }
    out.push(Unit { text: line[from..].into(), you });
}

/// A passage in plain words, and its lines of code apart (shown only when nothing else matches). `enough`: stop once a result is full.
fn plain(text: &str, kind: &str, title: &str, enough: bool) -> (Vec<Unit>, Vec<String>) {
    let text = if text.contains("$$") || text.contains("\\[") { BLOCK_MATH.replace_all(text, "\n") } else { Cow::Borrowed(text) };
    let lines: Vec<&str> = text.lines().collect();
    let fence = |l: &str| {
        let l = l.trim_start_matches("You: ").trim_start_matches("Assistant: ").trim_start();
        l.starts_with("```") || l.starts_with("~~~")
    };
    // A passage cut out of the middle of a code block starts in it: its first fence is a bare, closing one.
    let fences: Vec<&&str> = lines.iter().filter(|l| fence(l)).collect();
    let mut in_code = fences.len() % 2 == 1 && fences[0].trim().len() == 3;
    let (mut units, mut code) = (Vec::new(), Vec::new());
    let mut you = false;
    for (i, raw) in lines.iter().enumerate() {
        if enough && units.iter().map(|u: &Unit| u.text.len()).sum::<usize>() > 4 * LEN {
            break;
        }
        let mut line = *raw;
        if kind == "chat" {
            for (who, me) in [("You: ", true), ("Assistant: ", false)] {
                if let Some(rest) = line.strip_prefix(who) {
                    (line, you) = (rest, me);
                }
            }
        }
        if fence(line) {
            in_code = !in_code;
            continue;
        }
        if in_code {
            code.push(line.split_whitespace().collect::<Vec<_>>().join(" "));
            continue;
        }
        let ours = kind == "board" && (line.starts_with("Board: ") || line.starts_with("Pages: ") || (line.starts_with("PDF ") && line.ends_with(':')));
        if ours || (!line.starts_with(char::is_alphabetic) && (RULE.is_match(line) || TABLE_RULE.is_match(line) || JSON_LINE.is_match(line))) {
            continue;
        }
        if let Some(row) = cells(line) {
            let heads = lines.get(i + 1).is_some_and(|n| n.contains('|') && TABLE_RULE.is_match(n));
            if !heads && !row.is_empty() && !has_tex(&row) {
                units.push(Unit { text: row, you });
            }
            continue;
        }
        let line = if line.starts_with(char::is_alphabetic) { inline(line) } else { inline(&LEAD.replace(line, "")) };
        let said = line.chars().any(char::is_alphanumeric);
        if !said || has_tex(&line) || line.trim_end_matches(['.', ':']).eq_ignore_ascii_case(title.trim()) {
            continue;
        }
        sentences(&line, &mut units, you);
    }
    code.retain(|l| l.chars().any(char::is_alphanumeric));
    (units, code)
}

/// The query's stems as single words, as the index splits them.
fn parts(stems: &[String]) -> Vec<String> {
    stems.iter().flat_map(|s| s.split(|c: char| !c.is_alphanumeric())).filter(|s| s.chars().count() > 1).flat_map(crate::search::spellings).collect()
}

/// Whether `word` begins with `stem` (which is in lower case), whatever its own case.
fn begins(word: &str, stem: &str) -> bool {
    let mut w = word.chars().flat_map(char::to_lowercase);
    stem.chars().all(|c| w.next() == Some(c))
}

/// The words of `text` that begin with one of the stems: byte range and stem.
fn matches(text: &str, stems: &[String]) -> Vec<(usize, usize, usize)> {
    if stems.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut start = None;
    for (i, c) in text.char_indices().chain([(text.len(), ' ')]) {
        match (c.is_alphanumeric(), start) {
            (true, None) => start = Some(i),
            (false, Some(s)) => {
                let word = &text[s..i];
                if let Some(n) = stems.iter().position(|t| begins(word, t)) {
                    out.push((s, i, n));
                }
                start = None;
            }
            _ => {}
        }
    }
    out
}

fn distinct<'a>(m: impl Iterator<Item = &'a (usize, usize, usize)>) -> usize {
    m.map(|x| x.2).collect::<std::collections::HashSet<_>>().len()
}

/// The start of the `len` characters of `text` holding the most different stems, `lead` characters before the first of them.
fn best_start(text: &str, stems: &[String], len: usize, lead: usize) -> usize {
    let m = matches(text, stems);
    let mut best = (0, 0);
    for (i, a) in m.iter().enumerate() {
        let n = distinct(m[i..].iter().take_while(|b| b.1 - a.0 <= len - lead));
        if n > best.0 {
            best = (n, a.0);
        }
    }
    text[..best.1].char_indices().rev().take(lead).last().map_or(best.1, |c| c.0)
}

/// `text` from byte `from`, at most `len` characters, cut between words with "…" where something is left out.
fn cut(text: &str, from: usize, len: usize) -> String {
    let from = if from == 0 { 0 } else { text[from..].find(char::is_whitespace).map_or(from, |i| from + i + 1) };
    let rest = &text[from..];
    let lead = if from > 0 { "…" } else { "" };
    match rest.char_indices().nth(len) {
        None => format!("{lead}{rest}"),
        Some((end, _)) => {
            let end = rest[..end].rfind(char::is_whitespace).filter(|e| *e > end / 2).unwrap_or(end);
            format!("{lead}{}…", rest[..end].trim_end_matches([' ', ',', ';', ':']))
        }
    }
}

/// The line or two of `text` a result shows, from its best place for `stems` (its start with none).
pub fn shown(text: &str, kind: &str, title: &str, stems: &[String]) -> Shown {
    // An email keeps its opening line, which the page shows as who it is from.
    if let Some((head, body)) = text.split_once("\n\n").filter(|(h, _)| kind == "email" && h.starts_with("Email from ")) {
        let s = shown(body, "", title, stems);
        return Shown { text: format!("{head}\n\n{}", s.text), marks: s.marks };
    }
    let stems = parts(stems);
    let (units, code) = plain(text, kind, title, stems.is_empty());
    let score: Vec<usize> = units.iter().map(|u| distinct(matches(&u.text, &stems).iter())).collect();
    let best = (0..units.len()).max_by_key(|&i| (2 * score[i] + score.get(i + 1).copied().filter(|_| score[i] > 0).unwrap_or(0), std::cmp::Reverse(i)));
    let hit = best.is_some_and(|i| score[i] > 0);
    let mut out = String::new();
    let in_code = code.iter().find(|l| !hit && !matches(l, &stems).is_empty());
    if let Some(line) = in_code {
        out = cut(line, best_start(line, &stems, LEN, 60), LEN);
    } else if let Some(first) = best {
        let mine = hit && units[first].you;
        for u in &units[first..] {
            let left = LEN.saturating_sub(out.chars().count());
            if left < 24 || (mine && !u.you) {
                break;
            }
            if out.is_empty() {
                out = cut(&u.text, if u.text.chars().count() > LEN { best_start(&u.text, &stems, LEN, 60) } else { 0 }, LEN);
                continue;
            }
            out.push_str(if out.ends_with(['.', '!', '?', ':', ';', '…', ',']) { " " } else { " · " });
            out.push_str(&cut(&u.text, 0, left));
        }
        if mine {
            out.insert_str(0, "You: ");
        }
    } else if kind == "file" {
        out = cut(&text.split_whitespace().collect::<Vec<_>>().join(" "), 0, LEN);
    }
    let mut marks: Vec<String> = Vec::new();
    for text in [title, &out] {
        for (a, b, _) in matches(text, &stems) {
            if !marks.iter().any(|m| m == &text[a..b]) {
                marks.push(text[a..b].to_string());
            }
        }
    }
    Shown { text: out, marks }
}

/// What an agent reads of a passage: its raw text around the best place, tables and code included.
pub fn passage(text: &str, stems: &[String]) -> String {
    if text.chars().count() <= PASSAGE {
        return text.to_string();
    }
    cut(text, best_start(text, &parts(stems), PASSAGE, 80), PASSAGE)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn see(text: &str, kind: &str, q: &str) -> Shown {
        shown(text, kind, "Weekend clock", &crate::brain::stems(q))
    }

    const CHAT: &str = "You: Plan a weekend project: a clock in the browser.\nAssistant: A good weekend size. Here is the plan.\n\n| Day | Task |\n|---|---|\n| Saturday | Draw the **face** |\n| Sunday | Styling |\n\nThe second hand's angle is all the maths you need:\n\n$$\\theta(t) = \\frac{\\pi}{30}\\,(t \\bmod 60)$$\n\n```js\nconst angle = (s / 60) * 360;\n```\n\nUse `Date.UTC` in the [fixture](https://example.com/a_(b)) for $\\theta_0$, and it costs $5 to $10.";

    #[test]
    fn a_result_reads_as_plain_words() {
        let s = see(CHAT, "chat", "");
        assert_eq!(s.text, "Plan a weekend project: a clock in the browser. A good weekend size. Here is the plan. Saturday, Draw the face · Sunday, Styling · The second hand's angle is all the maths you need: Use Date.UTC in the fixture for …, and it costs $5 to $10.");
        assert!(s.marks.is_empty());
        assert_eq!(see("# Heading\n- [x] Buy *two* bolts\n2. snake_case and __bold__\n---\n> quoted<br>line", "memory", "").text, "Heading · Buy two bolts · snake_case and bold · quoted line");
        assert_eq!(see("{\n  \"tool\": \"x\"\n}\nDone: it works. {\"a\": 1}", "chat", "").text, "Done: it works. …");
        assert_eq!(see("Board: Weekend clock\nPages: One, Two\nWeekend clock\nLED ring", "board", "").text, "LED ring");
        assert_eq!(see("{\"a\": 1}", "file", "").text, "{\"a\": 1}", "a JSON file has nothing else to show");
        assert_eq!(see("x^2 + \\frac{1}{2}", "chat", "").text, "", "never a formula's source");
    }

    #[test]
    fn it_starts_at_the_best_match_and_names_the_words() {
        let s = see(CHAT, "chat", "styling the angles");
        assert!(s.text.starts_with("Sunday, Styling · The second hand's angle"), "{}", s.text);
        assert_eq!(s.marks, ["Styling", "angle"]);
        assert_eq!(see(CHAT, "chat", "weekends clock").marks, ["Weekend", "clock", "weekend"], "the title's words too");
        assert_eq!(see(CHAT, "chat", "browser").text, "You: Plan a weekend project: a clock in the browser.", "your own words say so");
        assert_eq!(see(CHAT, "chat", "const").text, "const angle = (s / 60) * 360;", "code only when nothing else matches");
        let long = format!("{}the zeolite rule {}", "word ".repeat(200), "tail ".repeat(200));
        let s = see(&long, "memory", "zeolites");
        assert!(s.text.starts_with("…word") && s.text.contains("zeolite") && s.text.ends_with('…') && s.text.chars().count() < 260, "{}", s.text);
        assert_eq!(see("mid = 3;\n```\nThen é run it.", "chat", "").text, "Then é run it.", "a passage cut out of a code block");
        assert_eq!(see("You: Read it.\nAssistant: ```json\n{\"day\": 4}\n```\n\nThe wettest day.", "chat", "").text, "Read it. The wettest day.", "an answer that opens with code");
    }

    #[test]
    fn an_email_keeps_who_it_is_from_and_an_agent_keeps_the_raw_text() {
        let m = "Email from Sam <s@example.com> to me, Sat 12 Dec 2026. Subject: Shed\n\nThe **shed** arrives.";
        assert_eq!(see(m, "email", "shed").text, "Email from Sam <s@example.com> to me, Sat 12 Dec 2026. Subject: Shed\n\nThe shed arrives.");
        assert_eq!(passage(CHAT, &[]), CHAT.chars().take(600).collect::<String>());
        let long = format!("{}| zeolite | 4 |{}", "a ".repeat(500), " b".repeat(500));
        let p = passage(&long, &crate::brain::stems("zeolite"));
        assert!(p.contains("| zeolite | 4 |") && p.chars().count() <= 602, "{p}");
    }
}
