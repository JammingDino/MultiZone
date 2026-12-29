//! The clock for whatever protects something until a time is up: a lock, a code, the rest after wrong passwords.
//! It runs on while the computer sleeps, and nobody can set it.
//!
//! `std::time::Instant`, and tokio's timers on top of it, stand still in sleep on macOS (`CLOCK_UPTIME_RAW`), Linux and
//! Android (`CLOCK_MONOTONIC`). On Windows they run on: `QueryPerformanceCounter` counts sleep and hibernation
//! (https://learn.microsoft.com/windows/win32/sysinfo/acquiring-high-resolution-time-stamps).

use std::time::Duration;

/// A point in time, sleep counted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Moment(Duration);

impl Moment {
    pub fn now() -> Self {
        Moment(running() + pretended())
    }

    /// Zero where `earlier` is the later one.
    pub fn duration_since(self, earlier: Moment) -> Duration {
        self.0.saturating_sub(earlier.0)
    }
}

impl std::ops::Add<Duration> for Moment {
    type Output = Moment;
    fn add(self, d: Duration) -> Moment {
        Moment(self.0 + d)
    }
}

/// A clock that leaves sleep out, for showing what is left of an [`Awake`].
pub fn awake() -> Duration {
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        extern "system" {
            fn QueryUnbiasedInterruptTime(time: *mut u64) -> i32; // 100 ns each, "not in a sleep or hibernation"
        }
        let mut t = 0;
        // SAFETY: it writes one u64, which `t` is.
        unsafe { QueryUnbiasedInterruptTime(&mut t) };
        Duration::from_nanos(t * 100)
    }
    #[cfg(not(windows))]
    {
        static START: std::sync::LazyLock<std::time::Instant> = std::sync::LazyLock::new(std::time::Instant::now);
        START.elapsed()
    }
}

/// A wait or a limit is looked at this often: a sleep in between is then seen soon after it.
const STEP: Duration = Duration::from_millis(if cfg!(test) { 100 } else { 5_000 });

/// Over once `d` has passed, asleep or awake: for a wait until a time that was named. tokio's own goes on after a sleep
/// (macOS, Linux) with all it had left before.
pub async fn wait(d: Duration) {
    let end = Moment::now() + d;
    loop {
        let left = end.duration_since(Moment::now());
        if left.is_zero() {
            return;
        }
        tokio::time::sleep(left.min(STEP)).await;
    }
}

/// How long work or an answer may take while the computer is awake. On Windows a tokio timeout is over as the computer wakes,
/// and what the sleep interrupted would be ended for taking too long. A step counts for what it was meant to last.
pub struct Awake(pub Duration);

impl Awake {
    /// `None` once the time is up. What is left of it stays for a next wait.
    pub async fn within<F: std::future::Future>(&mut self, f: F) -> Option<F::Output> {
        tokio::pin!(f);
        loop {
            let (step, began) = (self.0.min(STEP), tokio::time::Instant::now());
            let done = tokio::time::timeout(step, &mut f).await;
            self.0 -= began.elapsed().min(step);
            match done {
                Ok(v) => return Some(v),
                Err(_) if step < STEP || self.0.is_zero() => return None,
                Err(_) => {}
            }
        }
    }
}

#[cfg(unix)]
fn running() -> Duration {
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    const CLOCK: libc::clockid_t = libc::CLOCK_MONOTONIC_RAW;
    #[cfg(any(target_os = "linux", target_os = "android"))]
    const CLOCK: libc::clockid_t = libc::CLOCK_BOOTTIME;
    let mut t = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: the clock writes one timespec, which `t` is.
    let read = unsafe { libc::clock_gettime(CLOCK, &mut t) };
    assert_eq!(read, 0, "this system has no clock that runs in sleep"); // both are older than anything the app runs on
    Duration::new(t.tv_sec as u64, t.tv_nsec as u32)
}

#[cfg(not(unix))]
fn running() -> Duration {
    static START: std::sync::LazyLock<std::time::Instant> = std::sync::LazyLock::new(std::time::Instant::now);
    START.elapsed()
}

/// Sleep that never was: a test's own ([`test::sleep`]), or, in a debug build, the seconds written in the file that
/// `MULTIZONE_SLEPT` names. It only ever ends a time sooner.
fn pretended() -> Duration {
    #[cfg(test)]
    return test::SLEPT.get();
    #[cfg(all(debug_assertions, not(test)))]
    {
        static FILE: std::sync::LazyLock<Option<std::ffi::OsString>> = std::sync::LazyLock::new(|| std::env::var_os("MULTIZONE_SLEPT"));
        let secs = FILE.as_ref().and_then(|f| std::fs::read_to_string(f).ok()).and_then(|s| s.trim().parse().ok());
        Duration::from_secs(secs.unwrap_or(0))
    }
    #[cfg(not(any(test, debug_assertions)))]
    Duration::ZERO
}

#[cfg(test)]
pub mod test {
    use super::*;

    thread_local! {
        pub static SLEPT: std::cell::Cell<Duration> = const { std::cell::Cell::new(Duration::ZERO) };
    }

    /// The computer slept for `d`, as this test's thread sees it: `Moment` has gone on, `Instant` has stood still.
    pub fn sleep(d: Duration) {
        SLEPT.set(SLEPT.get() + d);
    }

    #[test]
    fn a_moment_goes_on_in_sleep_and_an_instant_does_not() {
        let (m, i) = (Moment::now(), std::time::Instant::now());
        sleep(Duration::from_secs(8 * 3600));
        assert!(Moment::now().duration_since(m) >= Duration::from_secs(8 * 3600));
        assert!(i.elapsed() < Duration::from_secs(60));
        assert_eq!(m.duration_since(Moment::now()), Duration::ZERO, "never below nothing");
    }

    #[tokio::test]
    async fn a_wait_ends_with_the_sleep_that_outlasted_it() {
        let night = async {
            tokio::time::sleep(Duration::from_millis(50)).await;
            sleep(Duration::from_secs(8 * 3600));
        };
        let all = async { tokio::join!(wait(Duration::from_secs(3600)), night) };
        assert!(tokio::time::timeout(Duration::from_secs(20), all).await.is_ok());
    }

    /// A stopped process is what Windows makes of a sleep: its clock has run on, and it has done nothing.
    #[tokio::test]
    async fn a_limit_on_work_leaves_a_sleep_out() {
        let work = || async {
            tokio::time::sleep(Duration::from_millis(20)).await;
            std::thread::sleep(Duration::from_millis(1500)); // nothing in the process moves
            tokio::time::sleep(Duration::from_millis(50)).await;
        };
        assert!(tokio::time::timeout(Duration::from_secs(1), work()).await.is_err(), "what tokio's own does");
        assert!(Awake(Duration::from_secs(1)).within(work()).await.is_some());
        let mut worked = Awake(Duration::MAX);
        worked.within(work()).await;
        assert!(Duration::MAX - worked.0 < Duration::from_secs(1), "what a goal says its worker took");
        let mut limit = Awake(Duration::from_millis(60));
        assert!(limit.within(std::future::pending::<()>()).await.is_none());
        assert!(limit.within(std::future::pending::<()>()).await.is_none(), "used up");
    }

    /// The system's own words for the two clocks this rests on.
    #[cfg(target_os = "macos")]
    #[test]
    fn it_is_the_clock_that_macos_keeps_running_in_sleep() {
        extern "C" {
            fn mach_continuous_time() -> u64; // "continues to increment while the system is asleep" (mach_time.h)
            fn mach_timebase_info(info: *mut [u32; 2]) -> i32;
        }
        let mut base = [0u32; 2];
        // SAFETY: the second writes two u32, numerator then denominator.
        let ticks = unsafe { (mach_timebase_info(&mut base), mach_continuous_time()).1 };
        let there = Duration::from_nanos((u128::from(ticks) * u128::from(base[0]) / u128::from(base[1])) as u64);
        assert!(running().abs_diff(there) < Duration::from_secs(5), "{:?} {there:?}", running());
    }
}
