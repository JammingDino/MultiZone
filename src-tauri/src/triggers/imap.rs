//! A small IMAP4rev1 client: log in with an app password, find messages newer
//! than the last one seen, fetch them whole. Enough for "new mail matching
//! from/subject in a folder"; not a mail client.

use crate::error::{AppError, AppResult};
use serde::Deserialize;
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImapConfig {
    pub host: String,
    #[serde(default)]
    pub port: Option<u16>,
    /// TLS from the first byte (993). Off only for a local test server.
    #[serde(default = "yes")]
    pub tls: bool,
    pub username: String,
    #[serde(default)]
    pub folder: Option<String>,
}

fn yes() -> bool {
    true
}

trait Stream: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Stream for T {}

/// The most one command's answer may weigh.
const MAX_ANSWER: usize = 50 << 20;
/// As much of a message as is asked for. The headers and the text come first: of a larger one only attachments are missing,
/// and one check gets through several on a slow line.
const MOST: usize = 10 << 20;
/// Seconds to wait for a line, or for a message on top of what its size takes.
const PATIENCE: u64 = if cfg!(test) { 1 } else { 60 };

struct Conn {
    io: BufReader<Box<dyn Stream>>,
    tag: u32,
    /// What is left of [`MAX_ANSWER`] for the command being answered.
    left: usize,
}

fn err(m: impl std::fmt::Display) -> AppError {
    AppError::Other(format!("IMAP: {m}"))
}

fn too_big() -> AppError {
    err("a message over 50 MB")
}

fn quote(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

/// A server that takes the call and says nothing is given up.
async fn in_time<T>(step: impl std::future::Future<Output = std::io::Result<T>>) -> AppResult<T> {
    tokio::time::timeout(std::time::Duration::from_secs(PATIENCE), step).await.map_err(|_| err("the server stopped answering"))?.map_err(err)
}

impl Conn {
    async fn open(cfg: &ImapConfig) -> AppResult<Self> {
        let port = cfg.port.unwrap_or(if cfg.tls { 993 } else { 143 });
        let tcp = tokio::time::timeout(std::time::Duration::from_secs(20), tokio::net::TcpStream::connect((cfg.host.as_str(), port)))
            .await
            .map_err(|_| err(format!("{}:{port} didn't answer", cfg.host)))?
            .map_err(|e| err(format!("couldn't reach {}:{port}: {e}", cfg.host)))?;
        let stream: Box<dyn Stream> = if cfg.tls {
            let mut roots = tokio_rustls::rustls::RootCertStore::empty();
            roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
            let config = tokio_rustls::rustls::ClientConfig::builder_with_provider(Arc::new(
                tokio_rustls::rustls::crypto::ring::default_provider(),
            ))
            .with_safe_default_protocol_versions()
            .map_err(err)?
            .with_root_certificates(roots)
            .with_no_client_auth();
            let name = tokio_rustls::rustls::pki_types::ServerName::try_from(cfg.host.clone()).map_err(err)?;
            let greeted = tokio_rustls::TlsConnector::from(Arc::new(config)).connect(name, tcp);
            Box::new(in_time(greeted).await?)
        } else {
            Box::new(tcp)
        };
        let mut c = Conn { io: BufReader::new(stream), tag: 0, left: MAX_ANSWER };
        let greeting = c.line().await?;
        if !greeting.starts_with("* OK") && !greeting.starts_with("* PREAUTH") {
            return Err(err(format!("unexpected greeting: {}", greeting.trim())));
        }
        Ok(c)
    }

    async fn line(&mut self) -> AppResult<String> {
        let mut buf = Vec::new();
        let n = in_time((&mut self.io).take(self.left as u64).read_until(b'\n', &mut buf)).await?;
        self.left -= n;
        if self.left == 0 {
            return Err(too_big());
        }
        if n == 0 {
            return Err(err("the server closed the connection"));
        }
        Ok(String::from_utf8_lossy(&buf).into_owned())
    }

    /// The `n` bytes the server says come next. Room is made as they arrive, never on its word.
    async fn literal(&mut self, n: usize, into: &mut Vec<u8>) -> AppResult<()> {
        if n >= self.left {
            return Err(too_big());
        }
        self.left -= n;
        // Time for a big message on a slow line: 100 KB a second.
        let time = std::time::Duration::from_secs(PATIENCE + n as u64 / 100_000);
        let got = tokio::time::timeout(time, (&mut self.io).take(n as u64).read_to_end(into))
            .await
            .map_err(|_| err("the server stopped answering"))?
            .map_err(err)?;
        if got < n {
            return Err(err("the server closed the connection"));
        }
        Ok(())
    }

    /// Send a command; the untagged responses it produced, each with any
    /// literal (`{123}` and the bytes after it) read in place.
    async fn cmd(&mut self, command: &str) -> AppResult<Vec<(String, Vec<u8>)>> {
        self.tag += 1;
        self.left = MAX_ANSWER;
        let tag = format!("a{}", self.tag);
        let (io, line) = (self.io.get_mut(), format!("{tag} {command}\r\n"));
        in_time(async { io.write_all(line.as_bytes()).await?; io.flush().await }).await?;
        let mut out = Vec::new();
        loop {
            let mut text = self.line().await?;
            let mut literal = Vec::new();
            // A line ending `{n}` is followed by n bytes, then the rest of the line.
            while let Some(n) = text.trim_end().strip_suffix('}').and_then(|t| t.rsplit_once('{')).and_then(|(_, n)| n.parse::<usize>().ok()) {
                self.literal(n, &mut literal).await?;
                text = format!("{}{}", text.trim_end(), self.line().await?);
            }
            if let Some(rest) = text.strip_prefix(&format!("{tag} ")) {
                if rest.starts_with("OK") {
                    return Ok(out);
                }
                return Err(err(rest.trim()));
            }
            out.push((text, literal));
        }
    }
}

/// What a poll found: the new messages' raw bytes with their UIDs, and the
/// bookmark to keep (UIDVALIDITY, highest UID seen).
pub struct Poll {
    pub messages: Vec<(u32, Vec<u8>)>,
    pub uid_validity: u32,
    pub last_uid: u32,
    /// `poll_newest`: the headers of the wanted messages beyond `max`, newest first, and how many older ones were not looked at.
    pub left_out: Vec<Vec<u8>>,
    pub older: usize,
}

fn bracket_number(lines: &[(String, Vec<u8>)], key: &str) -> Option<u32> {
    lines.iter().find_map(|(l, _)| {
        let i = l.find(&format!("[{key} "))?;
        l[i + key.len() + 2..].split(']').next()?.trim().parse().ok()
    })
}

/// Log in, and fetch what arrived after `last` (validity, uid). With no
/// bookmark, or a folder whose UIDVALIDITY changed, nothing is fetched: the
/// bookmark is set at the newest message, so a new trigger doesn't fire for
/// the whole mailbox.
pub async fn poll(cfg: &ImapConfig, password: &str, last: Option<(u32, u32)>, max: usize) -> AppResult<Poll> {
    poll_from(cfg, password, last, max, None).await
}

/// The newest `max` messages since the bookmark that are `wanted`, oldest first, after a long gap; of the others only
/// the headers. It looks at no more than 100, and moves the bookmark past all of them.
pub async fn poll_newest(cfg: &ImapConfig, password: &str, last: Option<(u32, u32)>, max: usize, wanted: &(dyn Fn(&[u8]) -> bool + Sync)) -> AppResult<Poll> {
    search(cfg, password, last, max, None, Some(wanted)).await
}

/// `poll`, but with `backfill` (Everything's mail index) a missing or reset
/// bookmark fetches the mailbox from the start instead of noting its end:
/// `Some("")` all of it, `Some("01-Dec-2026")` what arrived since that day.
pub async fn poll_from(cfg: &ImapConfig, password: &str, last: Option<(u32, u32)>, max: usize, backfill: Option<&str>) -> AppResult<Poll> {
    search(cfg, password, last, max, backfill, None).await
}

async fn search(cfg: &ImapConfig, password: &str, last: Option<(u32, u32)>, max: usize, backfill: Option<&str>, newest: Option<&(dyn Fn(&[u8]) -> bool + Sync)>) -> AppResult<Poll> {
    let mut c = Conn::open(cfg).await?;
    c.cmd(&format!("LOGIN {} {}", quote(&cfg.username), quote(password))).await?;
    let folder = cfg.folder.clone().filter(|f| !f.trim().is_empty()).unwrap_or_else(|| "INBOX".into());
    let sel = c.cmd(&format!("SELECT {}", quote(&folder))).await?;
    let validity = bracket_number(&sel, "UIDVALIDITY").unwrap_or(0);
    let next = bracket_number(&sel, "UIDNEXT");
    let mut out = Poll { messages: Vec::new(), uid_validity: validity, last_uid: 0, left_out: vec![], older: 0 };
    let resume = match (last, backfill) {
        (Some((v, uid)), _) if v == validity => Some((uid, format!("UID SEARCH UID {}:*", uid + 1))),
        (_, Some("")) => Some((0, "UID SEARCH UID 1:*".to_string())),
        (_, Some(since)) => Some((0, format!("UID SEARCH SINCE {since}"))),
        _ => None,
    };
    match resume {
        Some((uid, search)) => {
            out.last_uid = uid;
            let found = c.cmd(&search).await?;
            let mut uids: Vec<u32> = found
                .iter()
                .filter_map(|(l, _)| l.strip_prefix("* SEARCH"))
                .flat_map(|l| l.split_whitespace().filter_map(|n| n.parse().ok()).collect::<Vec<u32>>())
                .filter(|u| *u > uid) // `n:*` always answers the newest message, even below n
                .collect();
            uids.sort_unstable();
            // A backfill that found nothing still moves the bookmark to the end.
            if backfill.is_some() && uids.is_empty() {
                out.last_uid = next.map(|n| n.saturating_sub(1)).unwrap_or(0);
            }
            if let Some(wanted) = newest {
                out.last_uid = uids.last().copied().unwrap_or(uid);
                let mut left = uids;
                for _ in 0..100 {
                    let Some(u) = left.pop() else { break };
                    let full = out.messages.len() >= max;
                    let got = c.cmd(&format!("UID FETCH {u} ({})", if full { "BODY.PEEK[HEADER]".into() } else { format!("BODY.PEEK[]<0.{MOST}>") })).await?;
                    let Some((_, raw)) = got.into_iter().find(|(_, lit)| !lit.is_empty()).filter(|(_, raw)| wanted(raw)) else { continue };
                    match full {
                        true => out.left_out.push(raw),
                        false => out.messages.push((u, raw)),
                    }
                }
                out.older = left.len();
                out.messages.reverse();
                let _ = c.cmd("LOGOUT").await;
                return Ok(out);
            }
            for u in uids.into_iter().take(max) {
                let got = c.cmd(&format!("UID FETCH {u} (BODY.PEEK[]<0.{MOST}>)")).await?;
                if let Some((_, raw)) = got.into_iter().find(|(_, lit)| !lit.is_empty()) {
                    out.messages.push((u, raw));
                }
                out.last_uid = u;
            }
        }
        _ => {
            out.last_uid = match next {
                Some(n) => n.saturating_sub(1),
                None => {
                    let found = c.cmd("UID SEARCH ALL").await?;
                    found.iter().filter_map(|(l, _)| l.strip_prefix("* SEARCH")).flat_map(|l| l.split_whitespace().filter_map(|n| n.parse::<u32>().ok()).collect::<Vec<_>>()).max().unwrap_or(0)
                }
            };
        }
    }
    let _ = c.cmd("LOGOUT").await;
    Ok(out)
}

/// Does a message match the trigger's from / subject filters (case-insensitive
/// substrings; empty matches all)?
pub fn matches(msg: &serde_json::Value, from: &str, subject: &str) -> bool {
    let has = |field: &str, want: &str| {
        want.trim().is_empty() || msg[field].as_str().unwrap_or("").to_lowercase().contains(&want.trim().to_lowercase())
    };
    has("from", from) && has("subject", subject)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::triggers::fakes;

    fn cfg(port: u16) -> ImapConfig {
        ImapConfig { host: "127.0.0.1".into(), port: Some(port), tls: false, username: "me@example.com".into(), folder: None }
    }

    #[tokio::test]
    async fn the_first_poll_bookmarks_and_later_ones_fetch_only_new_mail() {
        let f: fakes::Fake = Default::default();
        for i in 1..=3 {
            fakes::add_mail(&f, "Old <o@example.com>", &format!("old {i}"), "x");
        }
        let port = fakes::serve_imap(f.clone(), 0).await;
        let first = poll(&cfg(port), "secret", None, 10).await.unwrap();
        assert!(first.messages.is_empty());
        assert_eq!((first.uid_validity, first.last_uid), (7, 3));
        fakes::add_mail(&f, "Bank <b@bank.example>", "Statement", "Your statement");
        fakes::add_mail(&f, "Friend <f@example.com>", "Lunch?", "Noon {1} ok");
        let later = poll(&cfg(port), "secret", Some((7, 3)), 10).await.unwrap();
        assert_eq!(later.messages.iter().map(|m| m.0).collect::<Vec<_>>(), vec![4, 5]);
        assert_eq!(later.last_uid, 5);
        let second = crate::triggers::mail::parse(&later.messages[1].1);
        assert_eq!(second["body"], "Noon {1} ok");
        assert!(matches(&crate::triggers::mail::parse(&later.messages[0].1), "bank", ""));
        assert!(!matches(&second, "bank", ""));
        let none = poll(&cfg(port), "secret", Some((7, 5)), 10).await.unwrap();
        assert!(none.messages.is_empty(), "UID n:* answering the newest is not new mail");
        let bad = poll(&cfg(port), "wrong", None, 10).await.err().unwrap().to_string();
        assert!(bad.contains("bad password"), "{bad}");
        let reset = poll(&cfg(port), "secret", Some((6, 1)), 10).await.unwrap();
        assert!(reset.messages.is_empty(), "a changed UIDVALIDITY re-bookmarks");
    }

    /// A connection whose server answers any command with `reply`, then says nothing more.
    async fn answering(reply: &'static str) -> Conn {
        let (ours, mut theirs) = tokio::io::duplex(4096);
        tokio::spawn(async move {
            let _ = theirs.read(&mut [0; 100]).await;
            let _ = theirs.write_all(reply.as_bytes()).await;
            std::future::pending::<()>().await;
        });
        Conn { io: BufReader::new(Box::new(ours)), tag: 0, left: MAX_ANSWER }
    }

    #[tokio::test]
    async fn a_claimed_size_is_checked_first_and_waited_for_only_so_long() {
        // The most a server can claim, and a bit more than fits: refused on the spot.
        for claim in ["* 1 FETCH (BODY[] {18446744073709551615}\r\n", "* 1 FETCH (BODY[] {52428801}\r\n"] {
            let mut c = answering(claim).await;
            let e = c.cmd("X").await.unwrap_err().to_string();
            assert!(e.contains("over 50 MB"), "{e}");
        }
        // One that fits but never comes: given up, with no room made for it.
        let (mut c, mut got) = (answering("").await, Vec::new());
        let e = tokio::time::timeout(std::time::Duration::from_secs(20), c.literal(90_000, &mut got)).await.expect("gives up by itself").unwrap_err();
        assert!(e.to_string().contains("stopped answering") && got.capacity() < 90_000, "{e}");
    }

    /// Everything's mail waited for one without end, and with it all that is indexed.
    #[tokio::test]
    async fn a_server_that_never_begins_its_secure_connection_is_given_up() {
        let port = crate::error::bad_net::behind(crate::error::bad_net::Net::Silent).await.rsplit_once(':').unwrap().1.parse().unwrap();
        let cfg = ImapConfig { tls: true, ..cfg(port) };
        let e = crate::error::bad_net::ends(poll(&cfg, "secret", None, 10)).await.err().unwrap();
        assert!(e.to_string().contains("stopped answering"), "{e}");
    }

    /// It could not be read, so the place stayed before it, and no later mail was ever seen.
    #[tokio::test]
    async fn a_message_too_large_to_read_does_not_stand_in_the_way() {
        let f: fakes::Fake = Default::default();
        fakes::add_mail(&f, "Bank <b@bank.example>", "Film", &format!("See the film.{}", " ".repeat(MAX_ANSWER)));
        fakes::add_mail(&f, "Bank <b@bank.example>", "Next", "x");
        let port = fakes::serve_imap(f.clone(), 0).await;
        let got = poll(&cfg(port), "secret", Some((7, 0)), 20).await.unwrap();
        assert_eq!((got.messages.len(), got.last_uid), (2, 2));
        let film = crate::triggers::mail::parse(&got.messages[0].1);
        assert!(film["subject"] == "Film" && film["body"] == "See the film.", "{film}");
        let got = poll_newest(&cfg(port), "secret", Some((7, 0)), 5, &|_| true).await.unwrap();
        assert_eq!((got.messages.len(), got.last_uid), (2, 2));
    }

    #[tokio::test]
    async fn after_a_long_gap_the_newest_mail_is_fetched_first() {
        let f: fakes::Fake = Default::default();
        for i in 1..=8 {
            fakes::add_mail(&f, if i % 2 == 0 { "Bank <b@bank.example>" } else { "Spam <s@example.com>" }, &format!("m{i}"), "x");
        }
        let port = fakes::serve_imap(f.clone(), 0).await;
        let bank = |raw: &[u8]| matches(&crate::triggers::mail::parse(raw), "bank", "");
        let got = poll_newest(&cfg(port), "secret", Some((7, 1)), 2, &bank).await.unwrap();
        assert_eq!(got.messages.iter().map(|m| m.0).collect::<Vec<_>>(), [6, 8], "the two newest that match, oldest first");
        assert_eq!((got.last_uid, got.left_out.len(), got.older), (8, 2, 0), "the bank's 2 and 4 are only named");
        let none = poll_newest(&cfg(port), "secret", Some((7, 8)), 2, &bank).await.unwrap();
        assert_eq!((none.messages.len(), none.last_uid, none.older), (0, 8, 0));
    }
}
