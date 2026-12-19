//! A calendar feed (an ICS link or file) as a trigger source: polled, and a run
//! starts `minutesBefore` an event begins. No sign-in. Each event fires once,
//! remembered as `uid@start` (a repeating event by occurrence).
//!
//! shortcut: a TZID is read as this computer's time zone (no zone database is
//! installed); only FREQ=DAILY and WEEKLY repeat (INTERVAL, COUNT, UNTIL, BYDAY,
//! EXDATE); upgrade with chrono-tz and more of RRULE if feeds need it.

use super::Found;
use crate::error::{AppError, AppResult};
use chrono::{Datelike, Local, NaiveDate, NaiveDateTime, TimeZone};
use serde_json::{json, Value};

const MAX_BYTES: usize = 8 << 20;

#[derive(Debug, Default, Clone)]
pub struct Event {
    pub uid: String,
    pub summary: String,
    pub location: String,
    pub description: String,
    pub start: i64,
    pub end: Option<i64>,
    pub all_day: bool,
    rule: Option<Rule>,
    exdates: Vec<i64>,
    /// RECURRENCE-ID: this replaces the occurrence that was at that time.
    replaces: Option<i64>,
    cancelled: bool,
    local_start: Option<NaiveDateTime>,
    utc: bool,
}

#[derive(Debug, Clone, Default)]
struct Rule {
    weekly: bool,
    interval: i64,
    count: Option<usize>,
    until: Option<i64>,
    days: Vec<u32>, // 0 = Monday
}

/// Lines with their folds undone (a line starting with space or tab continues the one before).
fn unfold(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for l in text.lines() {
        if let (Some(rest), Some(last)) = (l.strip_prefix([' ', '\t']), out.last_mut()) {
            last.push_str(rest);
        } else {
            out.push(l.to_string());
        }
    }
    out
}

fn unescape(v: &str) -> String {
    let mut out = String::new();
    let mut it = v.chars();
    while let Some(c) = it.next() {
        if c != '\\' { out.push(c); continue }
        match it.next() {
            Some('n' | 'N') => out.push('\n'),
            Some(o) => out.push(o),
            None => {}
        }
    }
    out
}

fn to_ms(n: NaiveDateTime, utc: bool) -> i64 {
    if utc { return n.and_utc().timestamp_millis() }
    // A time that does not exist (the clocks went forward) is read an hour later.
    Local.from_local_datetime(&n).earliest().or_else(|| Local.from_local_datetime(&(n + chrono::Duration::hours(1))).earliest()).map(|d| d.timestamp_millis()).unwrap_or(0)
}

/// `20261224`, `20261224T090000`, `20261224T090000Z` → (local time, is UTC, is a whole day).
fn when(v: &str) -> Option<(NaiveDateTime, bool, bool)> {
    let v = v.trim();
    if v.len() == 8 {
        return NaiveDate::parse_from_str(v, "%Y%m%d").ok().map(|d| (d.and_hms_opt(0, 0, 0).unwrap(), false, true));
    }
    let utc = v.ends_with('Z');
    NaiveDateTime::parse_from_str(v.trim_end_matches('Z'), "%Y%m%dT%H%M%S").ok().map(|n| (n, utc, false))
}

fn rule(v: &str) -> Option<Rule> {
    let mut r = Rule { interval: 1, ..Default::default() };
    let mut freq = "";
    for p in v.split(';') {
        let Some((k, val)) = p.split_once('=') else { continue };
        match k.to_ascii_uppercase().as_str() {
            "FREQ" => freq = if val.eq_ignore_ascii_case("DAILY") { "d" } else if val.eq_ignore_ascii_case("WEEKLY") { "w" } else { "" },
            "INTERVAL" => r.interval = val.parse::<i64>().unwrap_or(1).max(1),
            "COUNT" => r.count = val.parse().ok(),
            "UNTIL" => r.until = when(val).map(|(n, u, d)| if d { to_ms(n + chrono::Duration::days(1), false) } else { to_ms(n, u) }),
            "BYDAY" => r.days = val.split(',').filter_map(|d| {
                // Ordinals ("1MO") are read as plain days.
                ["MO", "TU", "WE", "TH", "FR", "SA", "SU"].iter().position(|n| d.to_ascii_uppercase().ends_with(n)).map(|i| i as u32)
            }).collect(),
            _ => {}
        }
    }
    r.weekly = freq == "w";
    (!freq.is_empty()).then_some(r)
}

pub fn parse(text: &str) -> Vec<Event> {
    let mut out = Vec::new();
    let mut cur: Option<Event> = None;
    for line in unfold(text) {
        let Some((head, val)) = line.split_once(':') else { continue };
        let mut parts = head.split(';');
        let name = parts.next().unwrap_or("").to_ascii_uppercase();
        let date_only = parts.any(|p| p.eq_ignore_ascii_case("VALUE=DATE"));
        match (name.as_str(), &mut cur) {
            ("BEGIN", _) if val.eq_ignore_ascii_case("VEVENT") => cur = Some(Event::default()),
            ("END", _) if val.eq_ignore_ascii_case("VEVENT") => {
                if let Some(e) = cur.take().filter(|e| e.local_start.is_some() && !e.cancelled) {
                    out.push(e);
                }
            }
            (_, None) => {}
            ("UID", Some(e)) => e.uid = val.trim().into(),
            ("SUMMARY", Some(e)) => e.summary = unescape(val),
            ("LOCATION", Some(e)) => e.location = unescape(val),
            ("DESCRIPTION", Some(e)) => e.description = unescape(val),
            ("STATUS", Some(e)) => e.cancelled = val.trim().eq_ignore_ascii_case("CANCELLED"),
            ("DTSTART", Some(e)) => {
                if let Some((n, utc, day)) = when(val) {
                    (e.local_start, e.utc, e.all_day, e.start) = (Some(n), utc, day || date_only, to_ms(n, utc));
                }
            }
            ("DTEND", Some(e)) => e.end = when(val).map(|(n, u, _)| to_ms(n, u)),
            ("RRULE", Some(e)) => e.rule = rule(val),
            ("EXDATE", Some(e)) => e.exdates.extend(val.split(',').filter_map(when).map(|(n, u, _)| to_ms(n, u))),
            ("RECURRENCE-ID", Some(e)) => e.replaces = when(val).map(|(n, u, _)| to_ms(n, u)),
            _ => {}
        }
    }
    out
}

/// Every start of this event up to `to` (ms), repeats included.
fn starts(e: &Event, to: i64) -> Vec<i64> {
    let (Some(first), Some(r)) = (e.local_start, &e.rule) else { return vec![e.start] };
    let wd0 = first.weekday().num_days_from_monday();
    let days: Vec<u32> = if r.days.is_empty() && r.weekly { vec![wd0] } else { r.days.clone() };
    let mut out = Vec::new();
    for d in 0..100_000i64 {
        let n = first + chrono::Duration::days(d);
        let ms = to_ms(n, e.utc);
        if ms > to || r.until.is_some_and(|u| ms > u) || r.count.is_some_and(|c| out.len() >= c) { break }
        let wd = n.weekday().num_days_from_monday();
        let in_step = if r.weekly { (d + wd0 as i64) / 7 % r.interval == 0 } else { d % r.interval == 0 };
        if in_step && (days.is_empty() || days.contains(&wd)) {
            out.push(ms);
        }
    }
    out
}

/// What is about to start: occurrences beginning in (now, now + ahead], each not yet in `fired`.
/// Returns (key, event as the run sees it, the line for the history) and puts the keys into `fired`.
pub fn due(events: &[Event], now: i64, ahead: i64, fired: &mut Vec<String>) -> Vec<(String, Value)> {
    let mut found: Vec<(i64, String, Value)> = Vec::new();
    let replaced: Vec<(&str, i64)> = events.iter().filter_map(|e| e.replaces.map(|r| (e.uid.as_str(), r))).collect();
    for e in events {
        let list = if e.replaces.is_some() { vec![e.start] } else { starts(e, now + ahead) };
        for s in list {
            let hidden = e.replaces.is_none() && (e.exdates.contains(&s) || replaced.contains(&(e.uid.as_str(), s)));
            let key = format!("{}@{s}", e.uid);
            if hidden || s <= now || s > now + ahead || fired.contains(&key) { continue }
            let at = |ms: i64| Local.timestamp_millis_opt(ms).single().map(|d| d.format(if e.all_day { "%a %-d %b" } else { "%a %-d %b %H:%M" }).to_string()).unwrap_or_default();
            let length = e.end.map(|end| end - e.start).unwrap_or(0);
            let ev = json!({
                "title": e.summary, "summary": e.summary, "start": at(s), "startAt": s, "end": (length > 0).then(|| at(s + length)),
                "location": e.location, "description": e.description, "allDay": e.all_day, "minutesAway": (s - now + 59_999) / 60_000, "uid": e.uid,
            });
            found.push((s, key, json!([format!("\"{}\" starts at {}", e.summary, at(s)), ev])));
        }
    }
    found.sort_by_key(|f| f.0);
    found.into_iter().map(|(_, key, v)| { fired.insert(0, key); (v[0].as_str().unwrap_or("").to_string(), v[1].clone()) }).collect()
}

/// The feed's text from a link or a file path.
pub async fn fetch(http: &reqwest::Client, src: &str) -> AppResult<String> {
    let src = src.trim();
    let text = if src.starts_with("http://") || src.starts_with("https://") || src.starts_with("webcal") {
        let url = src.replacen("webcal", "http", 1);
        let r = http.get(&url).timeout(std::time::Duration::from_secs(30)).send().await.map_err(|e| AppError::Other(format!("The calendar link didn't answer: {e}")))?;
        if !r.status().is_success() {
            return Err(AppError::Other(format!("The calendar link said {}.", r.status())));
        }
        r.text().await.map_err(|e| AppError::Other(format!("The calendar link broke off: {e}")))?
    } else {
        let bytes = tokio::fs::read(src.trim_start_matches("file://")).await.map_err(|e| AppError::Other(format!("Can't read the calendar file: {e}")))?;
        String::from_utf8_lossy(&bytes).into_owned()
    };
    if text.len() > MAX_BYTES || !text.contains("BEGIN:VCALENDAR") {
        return Err(AppError::Other("That isn't a calendar (ICS) feed, or it is too big.".into()));
    }
    Ok(text)
}

/// Check and fill an ICS calendar trigger's settings.
pub fn check(o: &mut serde_json::Map<String, Value>, src: &str) -> Result<(), String> {
    let ok = src.starts_with("http://") || src.starts_with("https://") || src.starts_with("webcal://") || std::path::Path::new(src.trim_start_matches("file://")).is_absolute();
    if !ok {
        return Err("The calendar link (config.icsUrl) is an https link or the full path of an .ics file.".into());
    }
    o.insert("icsUrl".into(), json!(src));
    o.insert("mode".into(), json!("soon"));
    // Looking less often than the lead time would miss events.
    let before = o.get("minutesBefore").and_then(|v| v.as_i64()).unwrap_or(15);
    let every = o.get("pollMinutes").and_then(|v| v.as_i64()).unwrap_or(5);
    o.insert("pollMinutes".into(), json!(every.min(before).max(1)));
    Ok(())
}

/// State key: `fired`.
pub async fn poll(http: &reqwest::Client, cfg: &Value, state: &Value, now: i64) -> AppResult<Found> {
    let events = parse(&fetch(http, cfg["icsUrl"].as_str().unwrap_or("")).await?);
    let mut fired: Vec<String> = serde_json::from_value(state["fired"].clone()).unwrap_or_default();
    let found = due(&events, now, cfg["minutesBefore"].as_i64().unwrap_or(15) * 60_000, &mut fired);
    fired.truncate(200);
    Ok(Found { events: found, bookmark: json!({ "fired": fired }), ..Default::default() })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(s: &str) -> i64 {
        let (n, u, _) = when(s).unwrap();
        to_ms(n, u)
    }

    #[test]
    fn parses_folds_escapes_and_times() {
        let t = "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:a1\r\nSUMMARY:Plan\\, review\r\nDESCRIPTION:Line one\\nLine\r\n  two\r\nLOCATION:Room 4\r\nDTSTART:20300101T090000Z\r\nDTEND:20300101T100000Z\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nUID:a2\r\nDTSTART;TZID=Pacific/Auckland:20300102T090000\r\nSUMMARY:Local\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nUID:a3\r\nDTSTART;VALUE=DATE:20300103\r\nSUMMARY:Day\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nUID:a4\r\nDTSTART:20300104T090000Z\r\nSTATUS:CANCELLED\r\nEND:VEVENT\r\nEND:VCALENDAR";
        let e = parse(t);
        assert_eq!(e.len(), 3);
        assert_eq!((e[0].summary.as_str(), e[0].location.as_str(), e[0].description.as_str()), ("Plan, review", "Room 4", "Line one\nLine two"));
        assert_eq!((e[0].start, e[0].end), (ms("20300101T090000Z"), Some(ms("20300101T100000Z"))));
        assert_eq!(e[1].start, ms("20300102T090000"));
        assert!(e[2].all_day && !e[0].all_day);
    }

    fn one(rrule: &str, extra: &str) -> Vec<Event> {
        parse(&format!("BEGIN:VEVENT\nUID:r\nSUMMARY:S\nDTSTART:20300107T090000Z\nRRULE:{rrule}\n{extra}\nEND:VEVENT"))
    }

    #[test]
    fn repeats() {
        let day = 86_400_000;
        let to = ms("20301231T000000Z");
        let s = |e: &Event| starts(e, to);
        assert_eq!(s(&one("FREQ=DAILY;COUNT=3", "")[0]).len(), 3);
        let u = s(&one("FREQ=DAILY;INTERVAL=2;UNTIL=20300113T000000Z", "")[0]);
        assert_eq!((u.len(), u[1] - u[0]), (3, 2 * day));
        // 7 Jan 2030 is a Monday: Mon and Wed every second week, 3 times.
        let w = s(&one("FREQ=WEEKLY;INTERVAL=2;BYDAY=MO,WE;COUNT=3", "")[0]);
        assert_eq!(w, vec![ms("20300107T090000Z"), ms("20300109T090000Z"), ms("20300121T090000Z")]);
        assert_eq!(s(&one("FREQ=WEEKLY;COUNT=2", "")[0])[1], ms("20300114T090000Z"));
        assert_eq!(s(&one("FREQ=MONTHLY", "")[0]).len(), 1);
    }

    #[test]
    fn fires_once_per_occurrence_and_skips_excluded() {
        let evs = one("FREQ=DAILY", "EXDATE:20300108T090000Z");
        let start = ms("20300107T090000Z");
        let mut fired = vec![];
        let first = due(&evs, start - 10 * 60_000, 15 * 60_000, &mut fired);
        assert_eq!(first.len(), 1);
        assert_eq!(first[0].1["minutesAway"], 10);
        assert_eq!(first[0].1["title"], "S");
        // Same poll again, and a later one before the start: nothing.
        assert!(due(&evs, start - 10 * 60_000, 15 * 60_000, &mut fired).is_empty());
        assert!(due(&evs, start - 5 * 60_000, 15 * 60_000, &mut fired).is_empty());
        // Too early, and already begun.
        assert!(due(&evs, start - 20 * 60_000, 15 * 60_000, &mut vec![]).is_empty());
        assert!(due(&evs, start + 1, 15 * 60_000, &mut vec![]).is_empty());
        // The excluded day is skipped; the day after fires again.
        assert!(due(&evs, start + 86_400_000 - 600_000, 15 * 60_000, &mut fired).is_empty());
        assert_eq!(due(&evs, start + 2 * 86_400_000 - 600_000, 15 * 60_000, &mut fired).len(), 1);
    }

    #[test]
    fn a_moved_occurrence_replaces_the_old_time() {
        let evs = parse("BEGIN:VEVENT\nUID:m\nSUMMARY:Old\nDTSTART:20300107T090000Z\nRRULE:FREQ=DAILY\nEND:VEVENT\nBEGIN:VEVENT\nUID:m\nSUMMARY:Moved\nRECURRENCE-ID:20300108T090000Z\nDTSTART:20300108T120000Z\nEND:VEVENT");
        let day2 = ms("20300108T090000Z");
        assert!(due(&evs, day2 - 600_000, 900_000, &mut vec![]).is_empty());
        let moved = due(&evs, ms("20300108T120000Z") - 600_000, 900_000, &mut vec![]);
        assert_eq!(moved[0].1["title"], "Moved");
    }

    #[tokio::test]
    async fn polls_a_local_file_and_a_local_server() {
        let soon = chrono::Utc::now() + chrono::Duration::minutes(10);
        let feed = format!("BEGIN:VCALENDAR\nBEGIN:VEVENT\nUID:x\nSUMMARY:Brief\nLOCATION:Here\nDTSTART:{}\nEND:VEVENT\nEND:VCALENDAR", soon.format("%Y%m%dT%H%M%SZ"));
        let path = std::env::temp_dir().join(format!("mz-ics-{}.ics", std::process::id()));
        std::fs::write(&path, &feed).unwrap();
        let http = reqwest::Client::new();
        let cfg = json!({ "icsUrl": path.to_string_lossy(), "minutesBefore": 15 });
        let now = chrono::Utc::now().timestamp_millis();
        let got = poll(&http, &cfg, &json!({}), now).await.unwrap();
        assert_eq!(got.events.len(), 1);
        let again = poll(&http, &cfg, &got.bookmark, now).await.unwrap();
        assert!(again.events.is_empty(), "fires once");
        std::fs::remove_file(&path).unwrap();
        assert!(poll(&http, &cfg, &json!({}), now).await.is_err());

        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        tokio::spawn(async move {
            while let Ok((mut s, _)) = l.accept().await {
                let mut b = [0u8; 1024];
                let _ = s.read(&mut b).await;
                let _ = s.write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{feed}", feed.len()).as_bytes()).await;
            }
        });
        let cfg = json!({ "icsUrl": format!("http://127.0.0.1:{port}/cal.ics"), "minutesBefore": 15 });
        assert_eq!(poll(&http, &cfg, &json!({}), now).await.unwrap().events.len(), 1);
    }

    #[test]
    fn settings_are_checked() {
        let mut o = json!({ "minutesBefore": 10, "pollMinutes": 30, "mode": "new" }).as_object().unwrap().clone();
        check(&mut o, "https://example.com/a.ics").unwrap();
        assert_eq!((o["mode"].clone(), o["pollMinutes"].clone()), (json!("soon"), json!(10)));
        assert!(check(&mut o, "ftp://x").is_err());
        assert!(check(&mut o, "relative/a.ics").is_err());
    }
}
