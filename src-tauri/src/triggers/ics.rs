//! A calendar feed (an ICS link or file) as a trigger source: polled, and a run
//! starts `minutesBefore` an event begins. No sign-in. Each event fires once,
//! remembered as `uid@start` (a repeating event by occurrence).
//!
//! A TZID names a zone (chrono-tz database), so the instant is right across
//! daylight-saving changes; Windows' own names (Outlook) are known too, and any
//! other name is read as this computer's zone.
//! DAILY, WEEKLY, MONTHLY and YEARLY repeat (INTERVAL, COUNT, UNTIL, BYDAY with
//! ordinals, BYMONTHDAY, BYMONTH, BYSETPOS, WKST, RDATE, EXDATE, RECURRENCE-ID).
//!
//! shortcut: BYWEEKNO, BYYEARDAY, hourly repeats and a daily or weekly rule's
//! BYSETPOS and BYMONTH are ignored; a yearly BYDAY with no BYMONTH is read
//! inside the start month.

use super::Found;
use crate::error::{AppError, AppResult};
use chrono::{Datelike, Local, NaiveDate, NaiveDateTime, TimeZone};
use chrono_tz::Tz;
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
    /// RDATE: starts on top of the rule's own.
    rdates: Vec<i64>,
    exdates: Vec<i64>,
    /// RECURRENCE-ID: this replaces the occurrence that was at that time.
    replaces: Option<i64>,
    cancelled: bool,
    local_start: Option<NaiveDateTime>,
    zone: Zone,
}

/// Where a wall-clock time is read: this computer, UTC, or a named zone.
#[derive(Debug, Default, Clone, Copy)]
enum Zone {
    #[default]
    Local,
    Utc,
    Named(Tz),
}

#[derive(Debug, Clone, Default)]
struct Rule {
    freq: char, // d, w, m, y
    interval: i64,
    count: Option<usize>,
    /// As written (time, is UTC, is a whole day): read in the event's own zone.
    until: Option<(NaiveDateTime, bool, bool)>,
    days: Vec<(i32, u32)>, // (ordinal or 0, weekday with 0 = Monday)
    month_days: Vec<i32>,
    months: Vec<u32>,
    /// Which of a month's or year's days count: 1 the first, -1 the last.
    set_pos: Vec<i32>,
    week_start: u32, // 0 = Monday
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

fn at_zone<T: TimeZone>(z: &T, n: NaiveDateTime) -> i64 {
    // A time that does not exist (the clocks went forward) is read an hour later.
    z.from_local_datetime(&n).earliest().or_else(|| z.from_local_datetime(&(n + chrono::Duration::hours(1))).earliest()).map(|d| d.timestamp_millis()).unwrap_or(0)
}

fn to_ms(n: NaiveDateTime, zone: Zone) -> i64 {
    match zone {
        Zone::Utc => n.and_utc().timestamp_millis(),
        Zone::Local => at_zone(&Local, n),
        Zone::Named(tz) => at_zone(&tz, n),
    }
}

/// The zone a TZID names, in the zone database's words or Windows'.
fn named(id: &str) -> Option<Tz> {
    let id = id.trim().trim_matches('"').trim();
    id.parse().ok().or_else(|| super::windows_zones::ZONES.iter().find(|(w, _)| w.eq_ignore_ascii_case(id)).and_then(|(_, z)| z.parse().ok()))
}

/// The zone of a date-time property: `Z` means UTC, else a known TZID, else this computer.
fn zone_of(utc: bool, params: &[&str]) -> Zone {
    if utc { return Zone::Utc }
    params.iter().find_map(|p| p.split_once('=').filter(|(k, _)| k.eq_ignore_ascii_case("TZID"))).and_then(|(_, v)| named(v)).map_or(Zone::Local, Zone::Named)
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

fn weekday(name: &str) -> Option<u32> {
    ["MO", "TU", "WE", "TH", "FR", "SA", "SU"].iter().position(|n| name.ends_with(n)).map(|i| i as u32)
}

fn rule(v: &str) -> Option<Rule> {
    let mut r = Rule { interval: 1, ..Default::default() };
    let mut freq = ' ';
    for p in v.split(';') {
        let Some((k, val)) = p.split_once('=') else { continue };
        match k.to_ascii_uppercase().as_str() {
            "FREQ" => freq = match val.to_ascii_uppercase().as_str() { "DAILY" => 'd', "WEEKLY" => 'w', "MONTHLY" => 'm', "YEARLY" => 'y', _ => ' ' },
            "INTERVAL" => r.interval = val.parse::<i64>().unwrap_or(1).clamp(1, 10_000),
            "COUNT" => r.count = val.parse().ok(),
            "UNTIL" => r.until = when(val),
            "BYDAY" => r.days = val.split(',').filter_map(|d| {
                let d = d.trim().to_ascii_uppercase();
                let wd = weekday(&d)?;
                Some((d[..d.len() - 2].parse().unwrap_or(0), wd))
            }).collect(),
            "BYMONTHDAY" => r.month_days = val.split(',').filter_map(|d| d.trim().parse().ok()).filter(|d| *d != 0).collect(),
            "BYSETPOS" => r.set_pos = val.split(',').filter_map(|d| d.trim().parse().ok()).collect(),
            "WKST" => r.week_start = weekday(&val.trim().to_ascii_uppercase()).unwrap_or(0),
            "BYMONTH" => r.months = val.split(',').filter_map(|d| d.trim().parse().ok()).collect(),
            _ => {}
        }
    }
    r.freq = freq;
    (freq != ' ').then_some(r)
}

pub fn parse(text: &str) -> Vec<Event> {
    let mut out = Vec::new();
    let mut cur: Option<Event> = None;
    // How deep inside something of the event's own (an alarm has a UID and a DESCRIPTION too).
    let mut inner = 0;
    for line in unfold(text) {
        let mut quoted = false;
        let Some((head, val)) = line.split_once(|c| { quoted ^= c == '"'; c == ':' && !quoted }) else { continue };
        let mut parts = head.split(';');
        let name = parts.next().unwrap_or("").to_ascii_uppercase();
        let params: Vec<&str> = parts.collect();
        let date_only = params.iter().any(|p| p.eq_ignore_ascii_case("VALUE=DATE"));
        // (ms, zone) of a date-time value in this property's zone.
        let ms_of = |v: &str| when(v).map(|(n, u, _)| to_ms(n, zone_of(u, &params)));
        match (name.as_str(), &mut cur) {
            ("BEGIN", _) if val.eq_ignore_ascii_case("VEVENT") => (cur, inner) = (Some(Event::default()), 0),
            ("END", _) if val.eq_ignore_ascii_case("VEVENT") => {
                if let Some(e) = cur.take().filter(|e| e.local_start.is_some() && (!e.cancelled || e.replaces.is_some())) {
                    out.push(e);
                }
            }
            (_, None) => {}
            ("BEGIN", _) => inner += 1,
            ("END", _) => inner -= 1,
            _ if inner > 0 => {}
            ("UID", Some(e)) => e.uid = val.trim().into(),
            ("SUMMARY", Some(e)) => e.summary = unescape(val),
            ("LOCATION", Some(e)) => e.location = unescape(val),
            ("DESCRIPTION", Some(e)) => e.description = unescape(val),
            ("STATUS", Some(e)) => e.cancelled = val.trim().eq_ignore_ascii_case("CANCELLED"),
            ("DTSTART", Some(e)) => {
                if let Some((n, utc, day)) = when(val) {
                    let z = zone_of(utc, &params);
                    (e.local_start, e.zone, e.all_day, e.start) = (Some(n), z, day || date_only, to_ms(n, z));
                }
            }
            ("DTEND", Some(e)) => e.end = ms_of(val),
            ("RRULE", Some(e)) => e.rule = rule(val),
            // A period (`start/end`) counts from its start.
            ("RDATE", Some(e)) => e.rdates.extend(val.split(',').filter_map(|v| ms_of(v.split('/').next().unwrap_or("")))),
            ("EXDATE", Some(e)) => e.exdates.extend(val.split(',').filter_map(ms_of)),
            ("RECURRENCE-ID", Some(e)) => e.replaces = ms_of(val),
            _ => {}
        }
    }
    out
}

fn month_len(y: i32, m: u32) -> u32 {
    let (ny, nm) = if m == 12 { (y + 1, 1) } else { (y, m + 1) };
    NaiveDate::from_ymd_opt(ny, nm, 1).and_then(|d| d.pred_opt()).map_or(28, |d| d.day())
}

/// The days of one month a MONTHLY/YEARLY rule picks, in order.
fn month_dates(r: &Rule, y: i32, m: u32, first_day: u32) -> Vec<NaiveDate> {
    let len = month_len(y, m) as i32;
    let wd = |d: u32| NaiveDate::from_ymd_opt(y, m, d).map_or(7, |x| x.weekday().num_days_from_monday());
    let mut days: Vec<u32> = if !r.month_days.is_empty() {
        let mut v: Vec<u32> = r.month_days.iter().map(|&d| if d > 0 { d } else { len + d + 1 }).filter(|d| (1..=len).contains(d)).map(|d| d as u32).collect();
        v.retain(|d| r.days.is_empty() || r.days.iter().any(|&(_, w)| w == wd(*d)));
        v
    } else if !r.days.is_empty() {
        let mut v = Vec::new();
        for &(n, w) in &r.days {
            let all: Vec<u32> = (1..=len as u32).filter(|&d| wd(d) == w).collect();
            match n {
                0 => v.extend(all),
                n if n > 0 => v.extend(all.get(n as usize - 1)),
                n => v.extend(all.len().checked_sub(n.unsigned_abs() as usize).and_then(|i| all.get(i))),
            }
        }
        v
    } else if (first_day as i32) <= len { vec![first_day] } else { vec![] };
    days.sort_unstable();
    days.dedup();
    days.into_iter().filter_map(|d| NaiveDate::from_ymd_opt(y, m, d)).collect()
}

/// Every start of this event up to `to` (ms), repeats included.
fn starts(e: &Event, to: i64) -> Vec<i64> {
    let (Some(first), Some(r)) = (e.local_start, &e.rule) else { return vec![e.start] };
    let mut out = Vec::new();
    let until = r.until.map(|(n, utc, day)| if day { to_ms(n + chrono::Duration::days(1), e.zone) - 1 } else { to_ms(n, if utc { Zone::Utc } else { e.zone }) });
    let done = |ms: i64, out: &Vec<i64>| ms > to || until.is_some_and(|u| ms > u) || r.count.is_some_and(|c| out.len() >= c);
    if r.freq == 'm' || r.freq == 'y' {
        let step = if r.freq == 'y' { 12 } else { 1 } * r.interval;
        let base = first.year() as i64 * 12 + first.month0() as i64;
        for k in 0..20_000i64 {
            let idx = base + k * step;
            let (y, m0) = ((idx / 12) as i32, (idx % 12) as u32);
            let period = NaiveDate::from_ymd_opt(y, if r.freq == 'y' { 1 } else { m0 + 1 }, 1).unwrap().and_time(first.time());
            if y > 9000 || done(to_ms(period, e.zone), &Vec::new()) { break }
            let mut months: Vec<u32> = match (r.freq, r.months.is_empty()) {
                ('y', true) => vec![first.month()],
                ('y', false) => r.months.clone(),
                (_, true) => vec![m0 + 1],
                (_, false) => r.months.iter().copied().filter(|&m| m == m0 + 1).collect(),
            };
            months.sort_unstable();
            let mut dates: Vec<NaiveDate> = months.into_iter().flat_map(|m| month_dates(r, y, m, first.day())).collect();
            if !r.set_pos.is_empty() {
                let len = dates.len() as i32;
                let mut i = 0;
                dates.retain(|_| { i += 1; r.set_pos.contains(&i) || r.set_pos.contains(&(i - 1 - len)) });
            }
            for d in dates {
                let n = d.and_time(first.time());
                if n < first { continue }
                let ms = to_ms(n, e.zone);
                if done(ms, &out) { return out }
                out.push(ms);
            }
        }
        return out;
    }
    let wd0 = first.weekday().num_days_from_monday();
    let into_week = ((wd0 + 7 - r.week_start) % 7) as i64;
    let days: Vec<u32> = if r.days.is_empty() && r.freq == 'w' { vec![wd0] } else { r.days.iter().map(|d| d.1).collect() };
    for d in 0..100_000i64 {
        let n = first + chrono::Duration::days(d);
        let ms = to_ms(n, e.zone);
        if done(ms, &out) { break }
        let wd = n.weekday().num_days_from_monday();
        let in_step = if r.freq == 'w' { (d + into_week) / 7 % r.interval == 0 } else { d % r.interval == 0 };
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
    for e in events.iter().filter(|e| !e.cancelled) {
        let list = if e.replaces.is_some() { vec![e.start] } else { [starts(e, now + ahead), e.rdates.clone()].concat() };
        for s in list {
            if s <= now || s > now + ahead { continue }
            let hidden = e.replaces.is_none() && (e.exdates.contains(&s) || replaced.contains(&(e.uid.as_str(), s)));
            let key = format!("{}@{s}", e.uid);
            if hidden || fired.contains(&key) || found.iter().any(|f| f.1 == key) { continue }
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

fn too_big() -> AppError {
    AppError::Other("That isn't a calendar (ICS) feed, or it is too big.".into())
}

/// The feed's text from a link or a file path. A link is asked over https first; one that says https is never asked in the open.
pub async fn fetch(http: &reqwest::Client, src: &str) -> AppResult<String> {
    let (src, http) = (src.trim(), crate::state::awake_http(http));
    let ask = |scheme: &str, rest: &str, seconds: u64| http.get(format!("{scheme}{rest}")).timeout(std::time::Duration::from_secs(seconds)).send();
    let (scheme, rest) = src.split_at(src.find(':').unwrap_or(0));
    match scheme.to_ascii_lowercase().as_str() {
        "https" => answer(ask("https", rest, 30).await).await,
        // Many of these have no secure address, or another site there: only a calendar is taken from it.
        "http" => match answer(ask("https", rest, 10).await).await {
            Ok(text) => Ok(text),
            Err(_) => answer(ask("http", rest, 30).await).await,
        },
        // `webcal` names no scheme: https, and the open one only where a server has no other.
        "webcal" | "webcals" => match ask("https", rest, 30).await {
            Err(e) if e.is_connect() => answer(ask("http", rest, 30).await).await,
            r => answer(r).await,
        },
        _ => {
            use tokio::io::AsyncReadExt;
            let f = tokio::fs::File::open(src.trim_start_matches("file://")).await.map_err(|e| AppError::Other(format!("Can't read the calendar file: {e}")))?;
            let mut buf = Vec::new();
            f.take(MAX_BYTES as u64 + 1).read_to_end(&mut buf).await.map_err(|e| AppError::Other(format!("Can't read the calendar file: {e}")))?;
            calendar(buf)
        }
    }
}

/// What a link answered. No error says the address: a private calendar's is all it takes to read it.
async fn answer(r: reqwest::Result<reqwest::Response>) -> AppResult<String> {
    let r = r.map_err(|e| AppError::Other(format!("The calendar link didn't answer: {}", e.without_url())))?;
    let mut r = crate::error::no_web_page(r, "The calendar link").await?;
    if !r.status().is_success() {
        return Err(AppError::Other(format!("The calendar link said {}.", r.status())));
    }
    if r.content_length().is_some_and(|n| n > MAX_BYTES as u64) {
        return Err(too_big());
    }
    let mut buf = Vec::new();
    while let Some(c) = r.chunk().await.map_err(|e| AppError::Other(format!("The calendar link broke off: {}", e.without_url())))? {
        buf.extend_from_slice(&c);
        if buf.len() > MAX_BYTES { return Err(too_big()) }
    }
    calendar(buf)
}

fn calendar(bytes: Vec<u8>) -> AppResult<String> {
    let text = String::from_utf8_lossy(&bytes).into_owned();
    if text.len() > MAX_BYTES || !text.contains("BEGIN:VCALENDAR") {
        return Err(too_big());
    }
    Ok(text)
}

/// Check and fill an ICS calendar trigger's settings.
pub fn check(o: &mut serde_json::Map<String, Value>, src: &str) -> Result<(), String> {
    let link = src.to_ascii_lowercase();
    let ok = ["http://", "https://", "webcal://"].iter().any(|s| link.starts_with(s)) || std::path::Path::new(src.trim_start_matches("file://")).is_absolute();
    if !ok {
        return Err("The calendar link (config.icsUrl) is a web link (https, http or webcal) or the full path of an .ics file.".into());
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
    // One that has begun can't fire again.
    fired.retain(|k| k.rsplit_once('@').and_then(|(_, s)| s.parse::<i64>().ok()).is_some_and(|s| s > now));
    Ok(Found { events: found, bookmark: json!({ "fired": fired }), ..Default::default() })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(s: &str) -> i64 {
        let (n, u, _) = when(s).unwrap();
        to_ms(n, if u { Zone::Utc } else { Zone::Local })
    }

    #[tokio::test]
    async fn a_hotels_page_is_not_called_a_bad_calendar() {
        let url = crate::error::bad_net::behind(crate::error::bad_net::Net::Hotel).await;
        let e = fetch(&reqwest::Client::new(), &url).await.unwrap_err().to_string();
        assert!(e.contains("sign in to it first"), "{e}");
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
    }

    fn tz(zone: &str, start: &str, rrule: &str, extra: &str) -> Event {
        parse(&format!("BEGIN:VEVENT\nUID:z\nDTSTART;TZID={zone}:{start}\nRRULE:{rrule}\n{extra}\nEND:VEVENT")).remove(0)
    }

    fn utc(s: &str) -> i64 {
        ms(&format!("{s}Z"))
    }

    #[test]
    fn a_named_zone_gives_the_right_instant_across_a_dst_change() {
        // Auckland is UTC+13 in January (summer), +12 in July; New York -5 / -4.
        let e = parse("BEGIN:VEVENT\nUID:a\nDTSTART;TZID=Pacific/Auckland:20300115T090000\nEND:VEVENT\nBEGIN:VEVENT\nUID:b\nDTSTART;TZID=Pacific/Auckland:20300715T090000\nEND:VEVENT\nBEGIN:VEVENT\nUID:c\nDTSTART;TZID=\"America/New_York\":20300715T090000\nEND:VEVENT");
        assert_eq!(e[0].start, utc("20300114T200000"));
        assert_eq!(e[1].start, utc("20300714T210000"));
        assert_eq!(e[2].start, utc("20300715T130000"));
        // A daily 09:00 New York event keeps 09:00 local over the US change (10 Mar 2030): -5 then -4.
        let d = starts(&tz("America/New_York", "20300309T090000", "FREQ=DAILY;COUNT=3", ""), utc("20301231T000000"));
        assert_eq!(d, vec![utc("20300309T140000"), utc("20300310T130000"), utc("20300311T130000")]);
        // EXDATE in the same zone matches.
        let x = tz("America/New_York", "20300309T090000", "FREQ=DAILY;COUNT=3", "EXDATE;TZID=America/New_York:20300310T090000");
        assert_eq!(x.exdates, vec![utc("20300310T130000")]);
    }

    #[test]
    fn monthly_by_day_and_by_nth_weekday() {
        let to = utc("20311231T000000");
        // The 31st skips short months.
        let m = starts(&one("FREQ=MONTHLY;BYMONTHDAY=31;COUNT=4", "").remove(0), to);
        assert_eq!(m, vec![utc("20300131T090000"), utc("20300331T090000"), utc("20300531T090000"), utc("20300731T090000")]);
        // Start is 7 Jan 2030, the first Monday; "2TU" is the second Tuesday, "-1FR" the last Friday.
        let t = starts(&one("FREQ=MONTHLY;BYDAY=2TU,-1FR;COUNT=4", "").remove(0), to);
        assert_eq!(t, vec![utc("20300108T090000"), utc("20300125T090000"), utc("20300212T090000"), utc("20300222T090000")]);
        // Every second month on the 7th (the start day), and the last day of the month.
        assert_eq!(starts(&one("FREQ=MONTHLY;INTERVAL=2;COUNT=3", "").remove(0), to), vec![utc("20300107T090000"), utc("20300307T090000"), utc("20300507T090000")]);
        let l = starts(&one("FREQ=MONTHLY;BYMONTHDAY=-1;UNTIL=20300401T000000Z", "").remove(0), to);
        assert_eq!(l, vec![utc("20300131T090000"), utc("20300228T090000"), utc("20300331T090000")]);
        // Every Monday of the month.
        assert_eq!(starts(&one("FREQ=MONTHLY;BYDAY=MO;COUNT=6", "").remove(0), to).len(), 6);
    }

    #[test]
    fn yearly_with_month_and_weekday() {
        let to = utc("20401231T000000");
        assert_eq!(starts(&one("FREQ=YEARLY;COUNT=3", "").remove(0), to), vec![utc("20300107T090000"), utc("20310107T090000"), utc("20320107T090000")]);
        // Third Thursday of November, every year (US Thanksgiving is the fourth).
        let t = starts(&one("FREQ=YEARLY;BYMONTH=11;BYDAY=4TH;COUNT=2", "").remove(0), to);
        assert_eq!(t, vec![utc("20301128T090000"), utc("20311127T090000")]);
        // Two months, every second year, on the 1st.
        let b = starts(&one("FREQ=YEARLY;INTERVAL=2;BYMONTH=3,9;BYMONTHDAY=1;COUNT=4", "").remove(0), to);
        assert_eq!(b, vec![utc("20300301T090000"), utc("20300901T090000"), utc("20320301T090000"), utc("20320901T090000")]);
        // 29 Feb start only comes in leap years.
        let e = parse("BEGIN:VEVENT\nUID:l\nDTSTART:20280229T090000Z\nRRULE:FREQ=YEARLY;COUNT=2\nEND:VEVENT").remove(0);
        assert_eq!(starts(&e, to), vec![utc("20280229T090000"), utc("20320229T090000")]);
    }

    #[test]
    fn monthly_exdate_and_moved_occurrence() {
        let evs = parse("BEGIN:VEVENT\nUID:m\nSUMMARY:M\nDTSTART:20300107T090000Z\nRRULE:FREQ=MONTHLY\nEXDATE:20300207T090000Z\nEND:VEVENT\nBEGIN:VEVENT\nUID:m\nSUMMARY:Moved\nRECURRENCE-ID:20300307T090000Z\nDTSTART:20300308T090000Z\nEND:VEVENT");
        let ten = 600_000;
        assert!(due(&evs, utc("20300207T090000") - ten, 900_000, &mut vec![]).is_empty());
        assert!(due(&evs, utc("20300307T090000") - ten, 900_000, &mut vec![]).is_empty());
        assert_eq!(due(&evs, utc("20300308T090000") - ten, 900_000, &mut vec![])[0].1["title"], "Moved");
        assert_eq!(due(&evs, utc("20300407T090000") - ten, 900_000, &mut vec![])[0].1["title"], "M");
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

    #[test]
    fn an_alarm_inside_an_event_does_not_change_the_event() {
        let e = parse("BEGIN:VEVENT\nUID:a\nSUMMARY:Dentist\nDESCRIPTION:Bring the card\nDTSTART:20300107T090000Z\nBEGIN:VALARM\nUID:alarm\nSUMMARY:Alarm\nDESCRIPTION:Reminder\nEND:VALARM\nLOCATION:Room 4\nEND:VEVENT").remove(0);
        assert_eq!((e.uid.as_str(), e.summary.as_str(), e.description.as_str(), e.location.as_str()), ("a", "Dentist", "Bring the card", "Room 4"));
    }

    #[test]
    fn one_occurrence_called_off_does_not_fire() {
        let evs = parse("BEGIN:VEVENT\nUID:m\nSUMMARY:Old\nDTSTART:20300107T090000Z\nRRULE:FREQ=DAILY\nEND:VEVENT\nBEGIN:VEVENT\nUID:m\nSTATUS:CANCELLED\nRECURRENCE-ID:20300108T090000Z\nDTSTART:20300108T090000Z\nEND:VEVENT");
        assert!(due(&evs, ms("20300108T085000Z"), 900_000, &mut vec![]).is_empty());
        assert_eq!(due(&evs, ms("20300109T085000Z"), 900_000, &mut vec![]).len(), 1);
    }

    #[test]
    fn a_repeat_ends_on_its_last_day_in_the_events_own_zone() {
        let to = utc("20301231T000000");
        let day = parse("BEGIN:VEVENT\nUID:d\nDTSTART;VALUE=DATE:20300107\nRRULE:FREQ=DAILY;UNTIL=20300109\nEND:VEVENT").remove(0);
        assert_eq!(starts(&day, to).len(), 3);
        for z in ["Pacific/Auckland", "America/Los_Angeles"] {
            assert_eq!(starts(&tz(z, "20300107T233000", "FREQ=DAILY;UNTIL=20300109", ""), to).len(), 3, "{z}");
            assert_eq!(starts(&tz(z, "20300107T233000", "FREQ=DAILY;UNTIL=20300109T233000", ""), to).len(), 3, "{z}");
        }
    }

    #[test]
    fn an_absurd_interval_is_not_a_crash() {
        for f in ["DAILY", "WEEKLY", "MONTHLY", "YEARLY"] {
            assert_eq!(starts(&one(&format!("FREQ={f};INTERVAL=9223372036854775807"), "")[0], utc("20301231T000000")).len(), 1, "{f}");
        }
    }

    #[test]
    fn a_fortnight_is_counted_from_the_weeks_own_first_day() {
        // Sunday 6 Jan 2030, every second week, Sunday and Tuesday; the week starts on Sunday: 6, 8, 20, 22.
        let e = parse("BEGIN:VEVENT\nUID:w\nDTSTART:20300106T090000Z\nRRULE:FREQ=WEEKLY;INTERVAL=2;WKST=SU;BYDAY=SU,TU;COUNT=4\nEND:VEVENT").remove(0);
        assert_eq!(starts(&e, utc("20301231T000000")), ["20300106T090000", "20300108T090000", "20300120T090000", "20300122T090000"].map(utc));
    }

    #[test]
    fn the_first_or_last_of_several_days_in_a_month() {
        let to = utc("20301231T000000");
        assert_eq!(starts(&one("FREQ=MONTHLY;BYDAY=MO;BYSETPOS=1;COUNT=3", "")[0], to), ["20300107T090000", "20300204T090000", "20300304T090000"].map(utc));
        // The last weekday of the month.
        assert_eq!(starts(&one("FREQ=MONTHLY;BYDAY=MO,TU,WE,TH,FR;BYSETPOS=-1;COUNT=3", "")[0], to), ["20300131T090000", "20300228T090000", "20300329T090000"].map(utc));
    }

    #[test]
    fn an_event_listed_twice_fires_once() {
        let twice = [one("FREQ=DAILY", ""), one("FREQ=DAILY", "")].concat();
        assert_eq!(due(&twice, ms("20300107T085000Z"), 900_000, &mut vec![]).len(), 1);
    }

    #[test]
    fn a_zone_name_with_a_colon_in_it_keeps_its_event() {
        let e = parse("BEGIN:VEVENT\nUID:x\nSUMMARY:At: ten\nDTSTART;TZID=\"(UTC+12:00) Auckland, Wellington\":20300107T100000\nEND:VEVENT");
        assert_eq!((e.len(), e.first().map(|e| e.summary.as_str())), (1, Some("At: ten")));
    }

    #[tokio::test]
    async fn a_busy_day_fires_each_event_once() {
        let start = chrono::Utc::now() + chrono::Duration::hours(10);
        let feed: String = (0..300).map(|i| format!("BEGIN:VEVENT\nUID:e{i}\nDTSTART:{}\nEND:VEVENT\n", start.format("%Y%m%dT%H%M%SZ"))).collect();
        let path = std::env::temp_dir().join(format!("mz-ics-busy-{}.ics", std::process::id()));
        std::fs::write(&path, format!("BEGIN:VCALENDAR\n{feed}END:VCALENDAR")).unwrap();
        let cfg = json!({ "icsUrl": path.to_string_lossy(), "minutesBefore": 1440 });
        let now = chrono::Utc::now().timestamp_millis();
        let first = poll(&reqwest::Client::new(), &cfg, &json!({}), now).await.unwrap();
        let again = poll(&reqwest::Client::new(), &cfg, &first.bookmark, now).await.unwrap();
        std::fs::remove_file(&path).unwrap();
        assert_eq!((first.events.len(), again.events.len()), (300, 0));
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
    fn a_zone_as_outlook_names_it_is_that_zone() {
        for (name, at) in [("New Zealand Standard Time", "20300114T200000"), ("\"Eastern Standard Time\"", "20300115T140000"), ("W. Europe Standard Time", "20300115T080000"), ("India Standard Time", "20300115T033000")] {
            let e = parse(&format!("BEGIN:VEVENT\nUID:o\nDTSTART;TZID={name}:20300115T090000\nEND:VEVENT"));
            assert_eq!(e[0].start, utc(at), "{name}");
        }
    }

    #[test]
    fn dates_added_to_a_repeat_fire_too() {
        let rdate = "RDATE;TZID=America/New_York:20300115T090000,20300116T090000\nRDATE;VALUE=PERIOD:20300118T140000Z/PT1H";
        for e in [tz("America/New_York", "20300107T090000", "FREQ=DAILY;COUNT=2", rdate), parse(&format!("BEGIN:VEVENT\nUID:z\nDTSTART:20300107T140000Z\n{rdate}\nEND:VEVENT")).remove(0)] {
            let fires = |at: &str| due(&[e.clone()], utc(at) - 600_000, 900_000, &mut vec![]).len();
            assert_eq!(["20300107T140000", "20300115T140000", "20300116T140000", "20300117T140000", "20300118T140000"].map(fires), [1, 1, 1, 0, 1]);
        }
    }

    /// A calendar's private address is its key: not sent in the open when the server speaks https, and not shown in an error.
    #[tokio::test]
    async fn a_webcal_link_asks_securely_first_and_errors_leave_the_address_out() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let firsts = seen.clone();
        tokio::spawn(async move {
            while let Ok((mut s, _)) = l.accept().await {
                let mut b = [0u8; 4096];
                let n = s.read(&mut b).await.unwrap_or(0);
                let tls = n > 0 && b[0] == 0x16;
                firsts.lock().unwrap().push(if tls { "tls" } else { "plain" });
                if !tls {
                    let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 15\r\nConnection: close\r\n\r\nBEGIN:VCALENDAR").await;
                }
            }
        });
        let http = reqwest::Client::builder().no_proxy().build().unwrap();
        assert!(fetch(&http, &format!("webcal://127.0.0.1:{port}/private-abc/cal.ics")).await.is_ok(), "a server with no https still answers");
        assert_eq!(*seen.lock().unwrap(), ["tls", "plain"]);
        let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        for scheme in ["http", "https", "webcal"] {
            let e = fetch(&http, &format!("{scheme}://127.0.0.1:{free}/private-abc/cal.ics")).await.unwrap_err().to_string();
            assert!(!e.contains("private-abc") && e.contains("didn't answer"), "{e}");
        }
    }

    /// An http link is asked securely first too, and goes on working where the secure address is no calendar's, or not there.
    #[tokio::test]
    async fn a_calendar_with_no_secure_connection_keeps_working() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let firsts = seen.clone();
        tokio::spawn(async move {
            while let Ok((mut s, _)) = l.accept().await {
                let mut b = [0u8; 4096];
                let n = s.read(&mut b).await.unwrap_or(0);
                let tls = n > 0 && b[0] == 0x16;
                firsts.lock().unwrap().push(if tls { "tls" } else { "plain" });
                if !tls {
                    let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 15\r\nConnection: close\r\n\r\nBEGIN:VCALENDAR").await;
                }
            }
        });
        let http = reqwest::Client::builder().no_proxy().build().unwrap();
        for scheme in ["http", "HTTP", "webcal"] {
            seen.lock().unwrap().clear();
            assert!(fetch(&http, &format!("{scheme}://127.0.0.1:{port}/cal.ics")).await.is_ok(), "{scheme}");
            assert_eq!(*seen.lock().unwrap(), ["tls", "plain"], "{scheme}");
        }
        // A link that says https is never asked in the open.
        seen.lock().unwrap().clear();
        assert!(fetch(&http, &format!("https://127.0.0.1:{port}/cal.ics")).await.is_err());
        assert_eq!(*seen.lock().unwrap(), ["tls"]);
    }

    #[test]
    fn settings_are_checked() {
        let mut o = json!({ "minutesBefore": 10, "pollMinutes": 30, "mode": "new" }).as_object().unwrap().clone();
        check(&mut o, "https://example.com/a.ics").unwrap();
        assert_eq!((o["mode"].clone(), o["pollMinutes"].clone()), (json!("soon"), json!(10)));
        assert!(check(&mut o, "HTTP://example.com/a.ics").is_ok());
        assert!(check(&mut o, "ftp://x").is_err());
        assert!(check(&mut o, "relative/a.ics").is_err());
    }
}
