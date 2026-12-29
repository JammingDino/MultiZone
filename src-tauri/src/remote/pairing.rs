//! Pairing: a short code on the desktop, a per-device token on the phone.
//!
//! The thing being replaced is a 32-character token, generated in Settings and
//! copy-pasted. That is a fine credential and a terrible enrolment ceremony —
//! it cannot be typed on a phone, it is the same secret everywhere it is
//! pasted, and rotating it signs out everything.
//!
//! What makes a six-digit code safe here is not its length. It is that the
//! window is small in every direction at once, and each of these is load-
//! bearing:
//!
//! - **It only exists while the user is looking at it.** There is no pairing
//!   window unless somebody opened the dialog on the desktop, so the attack
//!   surface is not "always" but "the two minutes you chose".
//! - **It expires**, on its own, without anyone remembering to close it.
//! - **It is single-use.** A redeemed code is gone, not merely unlikely.
//! - **It has a failure budget.** Five wrong guesses burn the window and the
//!   user is shown a new code. Guessing six digits inside five attempts is one
//!   in two hundred thousand *per window*, and the wrong guesses are written
//!   down where the user will see them.
//!
//! The last one is the part that is easy to leave out and is doing most of the
//! work: without it, a code that expires in two minutes is still a few thousand
//! guesses over a LAN.

use crate::commands::{new_id, now_ts};
use crate::error::{AppError, AppResult};
use crate::util::clock::Moment;
use rand::Rng;
use serde::Serialize;
use sqlx::SqlitePool;
use std::sync::Mutex;

use super::devices;

/// How long a code stays valid. Long enough to walk to the phone, short enough
/// that leaving the dialog open by accident is not a standing invitation.
///
/// Milliseconds, because `now_ts()` is — every timestamp in this app is epoch
/// millis and a lone seconds-based one here would expire codes 1000× early.
const CODE_TTL_MS: i64 = 180_000;

/// When a window opened now is over: `expires_at` is only what the dialog counts down to.
fn ends() -> Moment {
    Moment::now() + std::time::Duration::from_millis(CODE_TTL_MS as u64)
}

/// Wrong guesses before the window is burned and the user is shown a new code.
const MAX_FAILURES: u32 = 5;

/// The desktop's side of pairing, as a three-state machine (0.17.4).
///
/// It was two states — a code, or nothing — which forced the user to press a
/// button, read six digits, walk to the phone, and type them into a screen that
/// had no idea any of that had happened. The phone can ask, so it does: the
/// desktop is *armed* first, and the code only exists once a named device has
/// asked for one. That changes the code from a thing you go and fetch into a
/// thing that appears when you need it, and it lets the desktop say **who** is
/// asking, which is the question the person approving actually has.
///
/// The security property is unchanged and is the reason `Armed` exists at all:
/// no code is ever produced unless the user opened this screen and asked for a
/// device. An unarmed desktop refuses the request outright.
enum State {
    /// The user has asked to pair, and nothing has answered yet.
    Armed { expires_at: i64, ends: Moment },
    /// A code is on screen, for a device that asked for it.
    Offered {
        code: String,
        expires_at: i64,
        ends: Moment,
        failures: u32,
        /// `None` for a code produced by the desktop on its own — the QR path,
        /// where nothing has identified itself yet.
        requester: Option<Requester>,
    },
}

/// Who asked. Display text off the network, so it is cleaned before it is kept.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Requester {
    pub name: String,
    pub platform: String,
    pub address: String,
}

/// The one pairing window, if any.
///
/// Process-global rather than hung off `AppState` because the API's router and
/// the Tauri command layer both reach it and neither owns it — and because
/// there is exactly one desktop showing exactly one code. A `std::sync::Mutex`
/// is enough: every critical section here is a few comparisons and holds no
/// await point.
static WINDOW: Mutex<Option<State>> = Mutex::new(None);

/// A panic under the lock leaves the window as it was: every change to it is one assignment.
fn window() -> std::sync::MutexGuard<'static, Option<State>> {
    WINDOW.lock().unwrap_or_else(|p| p.into_inner())
}

/// What the desktop shows, and what the phone's wizard reacts to.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PairingOffer {
    /// `None` while armed and waiting: there is nothing to show yet, and a
    /// blank where the code goes is the honest rendering of that.
    pub code: Option<String>,
    pub expires_at: i64,
    /// Attempts left before this code is burned.
    pub attempts_remaining: u32,
    /// The device that asked, once one has.
    pub requester: Option<Requester>,
}

/// Arm the desktop: from now until it expires, one device may ask for a code.
pub fn arm() -> PairingOffer {
    let expires_at = now_ts() + CODE_TTL_MS;
    *window() = Some(State::Armed { expires_at, ends: ends() });
    tracing::info!("pairing armed for {}s", CODE_TTL_MS / 1000);
    PairingOffer { code: None, expires_at, attempts_remaining: MAX_FAILURES, requester: None }
}

/// Show a code without waiting to be asked — the QR path, and the fallback for
/// a client that cannot reach `/api/pair/request` (an older build, or a browser
/// somebody is typing into by hand).
pub fn open() -> PairingOffer {
    let expires_at = now_ts() + CODE_TTL_MS;
    let code = generate_code();
    *window() = Some(State::Offered {
        code: code.clone(),
        expires_at,
        ends: ends(),
        failures: 0,
        requester: None,
    });
    tracing::info!("pairing code shown, expires in {}s", CODE_TTL_MS / 1000);
    PairingOffer {
        code: Some(code),
        expires_at,
        attempts_remaining: MAX_FAILURES,
        requester: None,
    }
}

/// A device asks the armed desktop for a code.
///
/// Refused unless the desktop is armed, which is the whole guarantee: this
/// endpoint is unauthenticated, so without the arming step anyone on the network
/// could make a code appear on somebody else's screen.
pub fn request_code(requester: Requester) -> Result<PairingOffer, &'static str> {
    let mut guard = window();
    let now = Moment::now();

    match guard.as_ref() {
        Some(State::Armed { ends, .. }) if now < *ends => {}
        // The same device asking again (its wizard went Back and on, or reloaded), or a code shown by hand, which
        // is for whoever types it: that code still stands, so say so. Refused, the code field stayed shut until it ran out.
        Some(State::Offered { code, expires_at, ends, failures, requester: shown_for })
            if now < *ends && shown_for.as_ref().is_none_or(|r| r.address == requester.address && r.name == requester.name) =>
        {
            return Ok(PairingOffer {
                code: Some(code.clone()),
                expires_at: *expires_at,
                attempts_remaining: MAX_FAILURES.saturating_sub(*failures),
                requester: shown_for.clone(),
            });
        }
        // A code is already out for somebody else. Answering with a fresh one
        // would let a second device on the network cancel the first device's
        // pairing simply by asking.
        Some(State::Offered { ends, .. }) if now < *ends => {
            return Err("your computer is already showing a code for another device. Use that one, or wait for it to run out")
        }
        _ => {
            *guard = None;
            return Err(
                "your computer is not waiting for a device — open Settings → Phone & remote there and tap \"Pair a device\"",
            );
        }
    }

    let code = generate_code();
    let expires_at = now_ts() + CODE_TTL_MS;
    tracing::info!("pairing code issued to {} at {}", requester.name, requester.address);
    *guard = Some(State::Offered {
        code: code.clone(),
        expires_at,
        ends: ends(),
        failures: 0,
        requester: Some(requester.clone()),
    });
    Ok(PairingOffer {
        code: Some(code),
        expires_at,
        attempts_remaining: MAX_FAILURES,
        requester: Some(requester),
    })
}

/// Close the pairing window. Idempotent — closing the dialog and the code
/// expiring are the same outcome and should not be two code paths.
pub fn close() {
    *window() = None;
}

/// The live window, or `None`. Expiry is evaluated here rather than by a timer,
/// so a window nobody asked about simply is not open.
pub fn status() -> Option<PairingOffer> {
    let mut guard = window();
    if matches!(guard.as_ref(), Some(State::Armed { ends, .. } | State::Offered { ends, .. }) if Moment::now() >= *ends) {
        *guard = None;
    }
    match guard.as_ref() {
        Some(State::Armed { expires_at, .. }) => Some(PairingOffer {
            code: None,
            expires_at: *expires_at,
            attempts_remaining: MAX_FAILURES,
            requester: None,
        }),
        Some(State::Offered { code, expires_at, failures, requester, .. }) => Some(PairingOffer {
            code: Some(code.clone()),
            expires_at: *expires_at,
            attempts_remaining: MAX_FAILURES.saturating_sub(*failures),
            requester: requester.clone(),
        }),
        None => None,
    }
}

/// Six digits, uniform, leading zeros kept.
///
/// `random_range` over the whole space rather than six independent digits: the
/// two are equivalent here, and one call is one place to be wrong.
fn generate_code() -> String {
    let n: u32 = rand::rng().random_range(0..1_000_000);
    format!("{n:06}")
}

/// Why a redemption was refused, in the words the attempt log stores and the
/// phone is shown. Every one of these is a thing the person holding the phone
/// can act on, which is the test for whether an error message is worth writing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Refusal {
    NoWindow,
    Expired,
    WrongCode,
    Burned,
}

impl Refusal {
    fn reason(self) -> &'static str {
        match self {
            Refusal::NoWindow => "your computer isn't showing a pairing code. Tap \"Pair a device\" there",
            Refusal::Expired => "the pairing code has run out. Show a new one on your computer",
            Refusal::WrongCode => "wrong pairing code",
            Refusal::Burned => "too many wrong codes, so this one no longer works. Show a new one on your computer",
        }
    }
}

/// Check a presented code against the open window and consume it on success.
///
/// Split out from [`redeem`] so the whole decision happens under one lock with
/// no await inside it: two phones racing the same code must not both win, and
/// the way that goes wrong is a check and a consume with a suspension point
/// between them.
fn take_window(presented: &str) -> Result<(), Refusal> {
    let mut guard = window();

    // Armed is not offered: the desktop is waiting to be asked, and nothing has
    // been. Reported as "no window" rather than "wrong code", because guessing
    // is not what has gone wrong.
    let Some(State::Offered { code, ends, failures, .. }) = guard.as_mut() else {
        return Err(Refusal::NoWindow);
    };
    if Moment::now() >= *ends {
        *guard = None;
        return Err(Refusal::Expired);
    }
    if !constant_time_eq(code.as_bytes(), presented.trim().as_bytes()) {
        *failures += 1;
        if *failures >= MAX_FAILURES {
            *guard = None;
            return Err(Refusal::Burned);
        }
        return Err(Refusal::WrongCode);
    }
    // Single use: the code is spent by being right, not by the device that used
    // it finishing whatever it does next.
    *guard = None;
    Ok(())
}

/// Compare without an early return on the first differing byte.
///
/// Almost certainly unnecessary against a six-digit code over a LAN, where the
/// noise floor is milliseconds and the whole space is a million. Written this
/// way anyway because the alternative is a reader having to reconstruct that
/// argument, and because the failure budget above is the protection that is
/// actually load-bearing.
pub(crate) fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b) {
        diff |= x ^ y;
    }
    diff == 0
}

/// A device redeeming a code. Everything but the code is display text.
pub struct PairingRequest<'a> {
    pub code: &'a str,
    pub device_name: &'a str,
    pub platform: &'a str,
    pub address: Option<&'a str>,
}

/// What a successful pairing hands back. The token appears here once and is
/// never readable again — the registry keeps only its hash.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PairingGrant {
    pub token: String,
    pub device_id: String,
    pub device_name: String,
}

/// Redeem a code for a per-device token.
///
/// Every outcome, accepted or refused, lands in `pairing_attempts`: pairing is
/// the only unauthenticated write on the surface, and a user who opens the
/// dialog and finds three failures from an address they do not recognise has
/// learned something a bare counter would not have told them.
pub async fn redeem(db: &SqlitePool, req: PairingRequest<'_>) -> AppResult<PairingGrant> {
    let address = req.address.unwrap_or("unknown");

    if let Err(refusal) = take_window(req.code) {
        record_attempt(db, address, Some(req.device_name), false, Some(refusal.reason())).await;
        tracing::warn!("pairing refused from {address}: {}", refusal.reason());
        return Err(AppError::Invalid(refusal.reason().to_string()));
    }

    let minted = devices::register(db, req.device_name, req.platform, req.address).await?;
    record_attempt(db, address, Some(&minted.device.name), true, None).await;
    tracing::info!("paired device {} ({})", minted.device.name, minted.device.id);

    Ok(PairingGrant {
        token: minted.token,
        device_id: minted.device.id,
        device_name: minted.device.name,
    })
}

/// One attempt at pairing, as the log records it.
#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct PairingAttempt {
    pub id: String,
    pub address: String,
    pub device_name: Option<String>,
    pub ok: bool,
    pub reason: Option<String>,
    pub created_at: i64,
}

async fn record_attempt(
    db: &SqlitePool,
    address: &str,
    device_name: Option<&str>,
    ok: bool,
    reason: Option<&str>,
) {
    // Best-effort, like the session event log: a record that can fail the thing
    // it observes is worse than no record. Anyone on the network can add to it, so
    // names are cut short and only the newest are kept (the dialog shows up to 200).
    let _ = sqlx::query(
        "INSERT INTO pairing_attempts (id, address, device_name, ok, reason, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
    )
    .bind(new_id())
    .bind(address)
    .bind(device_name.map(devices::clean_name))
    .bind(ok)
    .bind(reason)
    .bind(now_ts())
    .execute(db)
    .await;
    let _ = sqlx::query("DELETE FROM pairing_attempts WHERE id NOT IN (SELECT id FROM pairing_attempts ORDER BY created_at DESC, rowid DESC LIMIT 200)").execute(db).await;
}

/// The recent attempt log, newest first — what the pairing dialog shows.
pub async fn recent_attempts(db: &SqlitePool, limit: i64) -> AppResult<Vec<PairingAttempt>> {
    Ok(sqlx::query_as::<_, PairingAttempt>(
        "SELECT id, address, device_name, ok, reason, created_at
         FROM pairing_attempts ORDER BY created_at DESC LIMIT ?1",
    )
    .bind(limit.clamp(1, 200))
    .fetch_all(db)
    .await?)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The static holds one window for the whole test binary, so these run
    /// under a lock rather than in parallel against each other.
    static SERIAL: Mutex<()> = Mutex::new(());

    fn guard() -> std::sync::MutexGuard<'static, ()> {
        SERIAL.lock().unwrap_or_else(|e| e.into_inner())
    }

    #[test]
    fn a_code_is_six_digits_including_leading_zeros() {
        for _ in 0..200 {
            let c = generate_code();
            assert_eq!(c.len(), 6, "{c}");
            assert!(c.chars().all(|ch| ch.is_ascii_digit()), "{c}");
        }
    }

    #[tokio::test]
    async fn refused_attempts_cannot_fill_the_log() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        for _ in 0..205 {
            record_attempt(&db, "10.0.0.9", Some(&"x\n".repeat(5000)), false, Some("no")).await;
        }
        let (rows, longest): (i64, i64) = sqlx::query_as("SELECT COUNT(*), MAX(LENGTH(device_name)) FROM pairing_attempts").fetch_one(&db).await.unwrap();
        assert_eq!((rows, longest), (200, 60));
    }

    #[test]
    fn there_is_no_window_until_the_desktop_opens_one() {
        let _g = guard();
        close();
        assert!(status().is_none());
        assert_eq!(take_window("000000"), Err(Refusal::NoWindow));
    }

    #[test]
    fn a_correct_code_works_exactly_once() {
        let _g = guard();
        let offer = open();
        assert!(take_window(offer.code.as_ref().unwrap()).is_ok());
        // The second device to present the same code finds nothing to present
        // it to — which is the difference between single-use and unlikely.
        assert_eq!(take_window(offer.code.as_ref().unwrap()), Err(Refusal::NoWindow));
    }

    /// The protection that is actually doing the work. Without it a code that
    /// lives for three minutes is still a few thousand guesses over a LAN.
    #[test]
    fn five_wrong_guesses_burn_the_window() {
        let _g = guard();
        let offer = open();
        for _ in 0..(MAX_FAILURES - 1) {
            assert_eq!(take_window("999999"), Err(Refusal::WrongCode));
        }
        assert_eq!(take_window("999999"), Err(Refusal::Burned));
        // And the real code no longer works either — burned means burned, not
        // "the attacker is locked out and the owner is not".
        assert_eq!(take_window(offer.code.as_ref().unwrap()), Err(Refusal::NoWindow));
    }

    #[test]
    fn remaining_attempts_are_visible_while_the_dialog_is_open() {
        let _g = guard();
        open();
        assert_eq!(status().unwrap().attempts_remaining, MAX_FAILURES);
        let _ = take_window("000000-not-a-code");
        assert_eq!(status().unwrap().attempts_remaining, MAX_FAILURES - 1);
        close();
    }

    #[test]
    fn an_expired_window_is_not_open() {
        let _g = guard();
        open();
        if let Some(State::Offered { ends, .. }) = window().as_mut() {
            *ends = Moment::now();
        }
        assert!(status().is_none(), "an expired code must not still be on offer");
    }

    #[test]
    fn reopening_replaces_the_code_rather_than_refusing() {
        let _g = guard();
        let first = open();
        let second = open();
        assert_eq!(take_window(first.code.as_ref().unwrap()), Err(Refusal::WrongCode));
        assert!(take_window(second.code.as_ref().unwrap()).is_ok());
    }

    /// Neither a sleeping computer nor a clock put back gives a code more time.
    #[test]
    fn a_code_runs_out_in_sleep_and_whatever_the_wall_clock_says() {
        let _g = guard();
        let offer = open();
        crate::util::clock::test::sleep(std::time::Duration::from_millis(CODE_TTL_MS as u64));
        assert_eq!(take_window(offer.code.as_ref().unwrap()), Err(Refusal::Expired));
        arm();
        crate::util::clock::test::sleep(std::time::Duration::from_millis(CODE_TTL_MS as u64));
        assert!(request_code(requester()).is_err());
    }

    fn requester() -> Requester {
        Requester {
            name: "Pixel 8".into(),
            platform: "android".into(),
            address: "192.168.1.42".into(),
        }
    }

    /// The guarantee the whole `Armed` state exists for. `/api/pair/request` is
    /// unauthenticated, so without this anybody on the network could make a code
    /// appear on somebody else's screen.
    #[test]
    fn an_unarmed_desktop_refuses_to_produce_a_code() {
        let _g = guard();
        close();
        let err = request_code(requester()).unwrap_err();
        assert!(err.contains("not waiting for a device"), "{err}");
        assert!(status().is_none());
    }

    #[test]
    fn arming_then_asking_produces_a_code_for_a_named_device() {
        let _g = guard();
        let armed = arm();
        assert!(armed.code.is_none(), "nothing to show until a device asks");

        let offered = request_code(requester()).unwrap();
        let code = offered.code.expect("a code");
        assert_eq!(offered.requester.unwrap().name, "Pixel 8");
        // And the desktop is now showing exactly that code.
        assert_eq!(status().unwrap().code.as_deref(), Some(code.as_str()));
        assert!(take_window(&code).is_ok());
    }

    /// Otherwise a second device on the network could cancel the first device's
    /// pairing just by asking, which is a denial of service with a friendly face.
    #[test]
    fn a_second_device_cannot_replace_a_code_already_out() {
        let _g = guard();
        arm();
        let first = request_code(requester()).unwrap().code.unwrap();
        let other = Requester { address: "192.168.1.77".into(), ..requester() };
        let err = request_code(other).unwrap_err();
        assert!(err.contains("already showing a code"), "{err}");
        assert_eq!(status().unwrap().code.as_deref(), Some(first.as_str()));
    }

    /// The asking device's wizard went Back and on, or reloaded: it is told its code still stands (the
    /// same one, not a new one), so it can type what the desktop shows (sweep 9).
    #[test]
    fn the_same_device_asking_again_keeps_its_code() {
        let _g = guard();
        arm();
        let first = request_code(requester()).unwrap().code.unwrap();
        let again = request_code(requester()).unwrap();
        assert_eq!(again.code.as_deref(), Some(first.as_str()));
        assert_eq!(status().unwrap().code.as_deref(), Some(first.as_str()));
        assert!(take_window(&first).is_ok());
    }

    /// "Show a code now instead": the device that then asks may type that code. It gets no other code, more time or tries.
    #[test]
    fn a_code_shown_by_hand_is_for_the_device_that_asks() {
        let _g = guard();
        let shown = open();
        let _ = take_window("not it");
        let asked = request_code(requester()).unwrap();
        assert_eq!((&asked.code, asked.expires_at, asked.attempts_remaining), (&shown.code, shown.expires_at, MAX_FAILURES - 1));
        assert!(status().unwrap().requester.is_none(), "asking doesn't make it that device's");
        assert!(take_window(shown.code.as_ref().unwrap()).is_ok());
    }

    #[test]
    fn a_panic_under_the_lock_does_not_end_pairing() {
        let _g = guard();
        let _ = std::thread::spawn(|| {
            let _held = window();
            panic!("on purpose");
        })
        .join();
        arm();
        assert!(status().is_some());
        close();
    }

    #[test]
    fn an_expired_arm_is_not_armed() {
        let _g = guard();
        arm();
        if let Some(State::Armed { ends, .. }) = window().as_mut() {
            *ends = Moment::now();
        }
        assert!(status().is_none());
        assert!(request_code(requester()).is_err());
    }

    /// Armed is not offered. A phone that guesses while the desktop is still
    /// waiting has not got the code wrong — there is no code — and telling it
    /// otherwise would burn attempts against a window that never existed.
    #[test]
    fn guessing_at_an_armed_window_is_not_a_wrong_code() {
        let _g = guard();
        arm();
        assert_eq!(take_window("123456"), Err(Refusal::NoWindow));
        assert!(status().is_some(), "and the arming survives it");
        close();
    }

    #[test]
    fn comparison_handles_lengths_and_content() {
        assert!(constant_time_eq(b"123456", b"123456"));
        assert!(!constant_time_eq(b"123456", b"12345"));
        assert!(!constant_time_eq(b"123456", b"123457"));
    }
}
