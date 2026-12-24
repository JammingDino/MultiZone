//! Just enough of RFC 5322 / MIME to hand a run an email: the From, To,
//! Subject and Date headers (with encoded words decoded) and the text of the
//! body, preferring text/plain over HTML. Shared by IMAP and Gmail (whose
//! `format=raw` is the same message).

use base64::Engine;
use serde_json::{json, Value};

/// The most of a body a run is given.
const BODY_CAP: usize = 20_000;

fn split_head(raw: &[u8]) -> (&[u8], &[u8]) {
    for (sep, n) in [(&b"\r\n\r\n"[..], 4), (&b"\n\n"[..], 2)] {
        if let Some(i) = raw.windows(n).position(|w| w == sep) {
            return (&raw[..i], &raw[i + n..]);
        }
    }
    (raw, &[])
}

/// One part between two boundaries. It may have no headers at all: then it starts with the blank line that ends them.
fn split_part(chunk: &[u8]) -> (&[u8], &[u8]) {
    let line_end = |b: &'_ [u8]| if b.starts_with(b"\r\n") { 2 } else { b.starts_with(b"\n") as usize };
    let chunk = &chunk[line_end(chunk)..];
    match line_end(chunk) {
        0 => split_head(chunk),
        n => (&[], &chunk[n..]),
    }
}

/// Headers as (lowercase name, unfolded value).
fn headers(head: &[u8]) -> Vec<(String, String)> {
    let text = String::from_utf8_lossy(head);
    let mut out: Vec<(String, String)> = Vec::new();
    for line in text.split('\n') {
        let line = line.trim_end_matches('\r');
        if line.starts_with([' ', '\t']) {
            if let Some(last) = out.last_mut() {
                last.1.push(' ');
                last.1.push_str(line.trim());
            }
        } else if let Some((k, v)) = line.split_once(':') {
            out.push((k.trim().to_ascii_lowercase(), v.trim().to_string()));
        }
    }
    out
}

fn header<'a>(hs: &'a [(String, String)], name: &str) -> &'a str {
    hs.iter().find(|(k, _)| k == name).map_or("", |(_, v)| v.as_str())
}

/// A parameter of a header value: `charset` of `text/plain; charset="utf-8"`.
fn param(value: &str, name: &str) -> Option<String> {
    value.split(';').skip(1).find_map(|p| {
        let (k, v) = p.split_once('=')?;
        (k.trim().eq_ignore_ascii_case(name)).then(|| v.trim().trim_matches('"').to_string())
    })
}

fn decode_charset(bytes: &[u8], charset: &str) -> String {
    match encoding_rs::Encoding::for_label(charset.trim().as_bytes()) {
        Some(enc) => enc.decode(bytes).0.into_owned(),
        None => String::from_utf8_lossy(bytes).into_owned(),
    }
}

fn quoted_printable(s: &[u8], header_mode: bool) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len());
    let mut i = 0;
    while i < s.len() {
        match s[i] {
            b'=' if s.get(i + 1) == Some(&b'\r') && s.get(i + 2) == Some(&b'\n') => i += 3,
            b'=' if s.get(i + 1) == Some(&b'\n') => i += 2,
            b'=' if i + 2 < s.len() => {
                let hex = std::str::from_utf8(&s[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok());
                match hex {
                    Some(b) => { out.push(b); i += 3; }
                    None => { out.push(b'='); i += 1; }
                }
            }
            b'_' if header_mode => { out.push(b' '); i += 1; }
            c => { out.push(c); i += 1; }
        }
    }
    out
}

/// Decode RFC 2047 encoded words (`=?UTF-8?B?…?=`) in a header value.
pub fn decode_words(value: &str) -> String {
    let mut out = String::new();
    let mut rest = value;
    let mut last_was_word = false;
    while let Some(start) = rest.find("=?") {
        let (before, tail) = rest.split_at(start);
        let parsed = (|| {
            let inner = &tail[2..];
            let (charset, inner) = inner.split_once('?')?;
            let (enc, inner) = inner.split_once('?')?;
            let end = inner.find("?=")?;
            let text = &inner[..end];
            let bytes = match enc.to_ascii_uppercase().as_str() {
                "B" => base64::engine::general_purpose::STANDARD.decode(text.trim()).ok()?,
                "Q" => quoted_printable(text.as_bytes(), true),
                _ => return None,
            };
            Some((decode_charset(&bytes, charset), 2 + charset.len() + 1 + enc.len() + 1 + end + 2))
        })();
        match parsed {
            Some((word, used)) => {
                // Whitespace between two encoded words is not part of the text.
                if !(last_was_word && before.trim().is_empty()) {
                    out.push_str(before);
                }
                out.push_str(&word);
                rest = &tail[used..];
                last_was_word = true;
            }
            None => {
                out.push_str(before);
                out.push_str("=?");
                rest = &tail[2..];
                last_was_word = false;
            }
        }
    }
    out.push_str(rest);
    out
}

fn strip_html(html: &str) -> String {
    let no_blocks = regex::Regex::new(r"(?is)<(script|style)[^>]*>.*?</(script|style)>").unwrap().replace_all(html, "");
    let breaks = regex::Regex::new(r"(?i)<br\s*/?>|</p>|</div>|</tr>").unwrap().replace_all(&no_blocks, "\n");
    let text = regex::Regex::new(r"(?s)<[^>]*>").unwrap().replace_all(&breaks, "");
    let text = text.replace("&nbsp;", " ").replace("&amp;", "&").replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&#39;", "'");
    regex::Regex::new(r"\n\s*\n\s*\n+").unwrap().replace_all(text.trim(), "\n\n").into_owned()
}

/// A part's bytes with its transfer encoding undone.
fn decode_body(hs: &[(String, String)], body: &[u8]) -> Vec<u8> {
    match header(hs, "content-transfer-encoding").to_ascii_lowercase().as_str() {
        "base64" => {
            let clean: Vec<u8> = body.iter().copied().filter(|c| !c.is_ascii_whitespace()).collect();
            base64::engine::general_purpose::STANDARD.decode(clean).unwrap_or_default()
        }
        "quoted-printable" => quoted_printable(body, false),
        _ => body.to_vec(),
    }
}

/// The text of one part: (is it plain text, the text), or None for a part
/// that isn't text (an attachment, an image).
fn part_text(hs: &[(String, String)], body: &[u8], depth: u8) -> Option<(bool, String)> {
    let ctype = header(hs, "content-type");
    let mime = ctype.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    if mime.starts_with("multipart/") && depth < 6 {
        let boundary = param(ctype, "boundary")?;
        let marker = format!("--{boundary}");
        let text = body;
        let mut best: Option<(bool, String)> = None;
        let mut chunks = split_on(text, marker.as_bytes()).into_iter().skip(1);
        for chunk in &mut chunks {
            if chunk.starts_with(b"--") {
                break;
            }
            let (h, b) = split_part(chunk);
            let disposition = header(&headers(h), "content-disposition").to_ascii_lowercase();
            if disposition.starts_with("attachment") {
                continue;
            }
            if let Some(found) = part_text(&headers(h), b, depth + 1).filter(|f| !f.1.is_empty()) {
                // The same words twice: the plain ones. Otherwise the first is the message, and what follows is a footer.
                if found.0 || mime != "multipart/alternative" {
                    return Some(found);
                }
                best.get_or_insert(found);
            }
        }
        return best;
    }
    if !(mime.is_empty() || mime.starts_with("text/")) {
        return None;
    }
    let bytes = decode_body(hs, body);
    let text = decode_charset(&bytes, &param(ctype, "charset").unwrap_or_else(|| "utf-8".into()));
    if mime == "text/html" {
        Some((false, strip_html(&text)))
    } else {
        Some((true, text.trim().to_string()))
    }
}

fn split_on<'a>(hay: &'a [u8], needle: &[u8]) -> Vec<&'a [u8]> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut i = 0;
    while i + needle.len() <= hay.len() {
        if &hay[i..i + needle.len()] == needle {
            out.push(&hay[start..i]);
            i += needle.len();
            start = i;
        } else {
            i += 1;
        }
    }
    out.push(&hay[start..]);
    out
}

/// Largest attachment whose text is indexed, and the most text kept from one.
const ATTACHMENT_MAX_BYTES: usize = 200_000;
const ATTACHMENT_MAX_CHARS: usize = 20_000;

/// (file name, text) of each small text or PDF attachment; images, archives
/// and anything over `ATTACHMENT_MAX_BYTES` are left out.
pub fn attachment_texts(raw: &[u8]) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let (head, body) = split_head(raw);
    walk_attachments(&headers(head), body, 0, &mut out);
    out
}

fn walk_attachments(hs: &[(String, String)], body: &[u8], depth: u8, out: &mut Vec<(String, String)>) {
    let ctype = header(hs, "content-type");
    let mime = ctype.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    if mime.starts_with("multipart/") && depth < 6 {
        let Some(boundary) = param(ctype, "boundary") else { return };
        for chunk in split_on(body, format!("--{boundary}").as_bytes()).into_iter().skip(1) {
            if chunk.starts_with(b"--") {
                break;
            }
            let (h, b) = split_part(chunk);
            walk_attachments(&headers(h), b, depth + 1, out);
        }
        return;
    }
    let disposition = header(hs, "content-disposition");
    let name = param(disposition, "filename").or_else(|| param(ctype, "name"));
    if !disposition.to_ascii_lowercase().starts_with("attachment") && name.is_none() {
        return;
    }
    let is_pdf = mime == "application/pdf";
    if !(is_pdf || matches!(mime.as_str(), "text/plain" | "text/csv" | "text/markdown" | "text/html")) || body.len() > ATTACHMENT_MAX_BYTES * 2 {
        return;
    }
    let bytes = decode_body(hs, body);
    if bytes.len() > ATTACHMENT_MAX_BYTES {
        return;
    }
    // shortcut: pdf_extract runs inline (bytes are capped at 200 KB); move it to spawn_blocking if mail polling ever shares a hot path.
    let text = if is_pdf {
        std::panic::catch_unwind(|| pdf_extract::extract_text_from_mem(&bytes).unwrap_or_default()).unwrap_or_default()
    } else {
        let t = decode_charset(&bytes, &param(ctype, "charset").unwrap_or_else(|| "utf-8".into()));
        if mime == "text/html" { strip_html(&t) } else { t }
    };
    let text: String = text.trim().chars().take(ATTACHMENT_MAX_CHARS).collect();
    if !text.is_empty() {
        out.push((name.map(|n| decode_words(&n)).unwrap_or_else(|| "attachment".into()), text));
    }
}

/// A raw message as the fields a run's prompt can use.
pub fn parse(raw: &[u8]) -> Value {
    let (head, body) = split_head(raw);
    let hs = headers(head);
    let text = part_text(&hs, body, 0).map(|(_, t)| t).unwrap_or_default();
    let cut = text.chars().count() > BODY_CAP;
    let mut body: String = text.chars().take(BODY_CAP).collect();
    if cut {
        body.push_str("\n[… the rest of the message was cut]");
    }
    json!({
        "from": decode_words(header(&hs, "from")),
        "to": decode_words(header(&hs, "to")),
        "subject": decode_words(header(&hs, "subject")),
        "date": header(&hs, "date"),
        "messageId": header(&hs, "message-id"),
        "bulk": !header(&hs, "list-unsubscribe").is_empty() || ["bulk", "list", "junk"].contains(&header(&hs, "precedence").trim().to_lowercase().as_str()),
        "body": body,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headers_and_a_plain_body() {
        let raw = b"From: =?UTF-8?B?QmFuayDDqQ==?= <bank@example.com>\r\nSubject: =?utf-8?Q?Your_statement?=\r\n =?utf-8?Q?_is_ready?=\r\nDate: Sat, 12 Dec 2026 10:00:00 +1300\r\n\r\nHello\r\nthere";
        let v = parse(raw);
        assert_eq!(v["from"], "Bank \u{e9} <bank@example.com>");
        assert_eq!(v["subject"], "Your statement is ready");
        assert_eq!(v["body"], "Hello\r\nthere");
    }

    #[test]
    fn a_mailing_is_known_by_its_list_headers() {
        assert_eq!(parse(b"From: a@x.com\r\nList-Unsubscribe: <mailto:u@x.com>\r\n\r\nhi")["bulk"], true);
        assert_eq!(parse(b"From: a@x.com\r\nPrecedence: bulk\r\n\r\nhi")["bulk"], true);
        assert_eq!(parse(b"From: a@x.com\r\n\r\nhi")["bulk"], false);
    }

    #[test]
    fn multipart_prefers_plain_and_decodes_transfer_encodings() {
        let raw = "Subject: s\r\nContent-Type: multipart/alternative; boundary=\"b1\"\r\n\r\n--b1\r\nContent-Type: text/html\r\n\r\n<p>html</p>\r\n--b1\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Transfer-Encoding: quoted-printable\r\n\r\ncaf=C3=A9 soft=\r\nbreak\r\n--b1--\r\n";
        assert_eq!(parse(raw.as_bytes())["body"], "café softbreak");
        let html_only = "Content-Type: text/html\r\nContent-Transfer-Encoding: base64\r\n\r\nPGI+aGk8L2I+PGJyPnRoZXJl\r\n";
        assert_eq!(parse(html_only.as_bytes())["body"], "hi\nthere");
    }

    #[test]
    fn an_empty_plain_part_does_not_hide_the_html_one() {
        let raw = "Content-Type: multipart/alternative; boundary=b\r\n\r\n--b\r\nContent-Type: text/plain\r\n\r\n \r\n--b\r\nContent-Type: text/html\r\n\r\n<p>Your code is 42</p>\r\n--b--\r\n";
        assert_eq!(parse(raw.as_bytes())["body"], "Your code is 42");
    }

    #[test]
    fn a_part_with_no_headers_keeps_all_its_text() {
        let raw = "Content-Type: multipart/mixed; boundary=b\r\n\r\n--b\r\n\r\nFirst paragraph\r\n\r\nSecond\r\n--b--\r\n";
        assert_eq!(parse(raw.as_bytes())["body"], "First paragraph\r\n\r\nSecond");
    }

    /// Mailing lists add their footer as a plain part after the message.
    #[test]
    fn a_plain_footer_does_not_replace_an_html_message() {
        let raw = "Content-Type: multipart/mixed; boundary=b\r\n\r\n--b\r\nContent-Type: text/html\r\n\r\n<p>The message</p>\r\n--b\r\nContent-Type: text/plain\r\n\r\n____\r\nlist mailing list\r\n--b--\r\n";
        assert_eq!(parse(raw.as_bytes())["body"], "The message");
    }

    #[test]
    fn small_text_attachments_are_read_and_the_rest_left_out() {
        let note = base64::engine::general_purpose::STANDARD.encode("Invoice 42 is due on Friday");
        let big = base64::engine::general_purpose::STANDARD.encode("x".repeat(ATTACHMENT_MAX_BYTES + 10));
        let raw = format!("Subject: s\r\nContent-Type: multipart/mixed; boundary=\"b\"\r\n\r\n--b\r\nContent-Type: text/plain\r\n\r\nSee attached\r\n--b\r\nContent-Type: text/plain; name=\"notes.txt\"\r\nContent-Disposition: attachment; filename=\"notes.txt\"\r\nContent-Transfer-Encoding: base64\r\n\r\n{note}\r\n--b\r\nContent-Type: text/plain\r\nContent-Disposition: attachment; filename=\"huge.txt\"\r\nContent-Transfer-Encoding: base64\r\n\r\n{big}\r\n--b\r\nContent-Type: image/png\r\nContent-Disposition: attachment; filename=\"a.png\"\r\nContent-Transfer-Encoding: base64\r\n\r\nAAAA\r\n--b--\r\n");
        assert_eq!(attachment_texts(raw.as_bytes()), vec![("notes.txt".to_string(), "Invoice 42 is due on Friday".to_string())]);
        assert_eq!(parse(raw.as_bytes())["body"], "See attached");
    }
}
