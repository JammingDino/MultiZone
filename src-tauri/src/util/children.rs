//! Long-lived child processes that must not outlive a crash.
//!
//! A quit stops terminals, MCP servers, the Claude Code CLI, the WSL shell and
//! whisper-server on its way out; a crash or a kill -9 runs nothing, and they
//! carry on with no window left to stop them. So each one is recorded as it
//! starts, and the next start reaps those still alive.
//!
//! - Unix: the pid and the process's start time go in `children.json` in the
//!   profile's data folder. A pid only counts as ours if its start time still
//!   matches, so a pid the system has since handed to something else is never
//!   touched. A child leading its own process group (a terminal) is killed with
//!   its group. A command an agent is running is recorded too (0.23.9): left
//!   alone it would carry on beside the one its resumed turn starts.
//! - Windows: each child joins a job object that kills its members when the job
//!   is closed, which the system does when the app's process ends for any
//!   reason. Untested: written from the documented API, not run on Windows.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Mutex, OnceLock};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Rec {
    pid: u32,
    start: String,
}

fn file() -> &'static OnceLock<PathBuf> {
    static F: OnceLock<PathBuf> = OnceLock::new();
    &F
}

fn live() -> &'static Mutex<Vec<Rec>> {
    static L: OnceLock<Mutex<Vec<Rec>>> = OnceLock::new();
    L.get_or_init(Default::default)
}

/// Reap what the last run left behind, then start recording into `dir`.
/// Returns how many processes were killed.
pub fn init(dir: &Path) -> usize {
    let path = dir.join("children.json");
    let old: Vec<Rec> = std::fs::read(&path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    let reaped = old.iter().filter(|r| reap(r)).count();
    if reaped > 0 {
        tracing::info!("stopped {reaped} process(es) left running when MultiZone last closed without quitting");
    }
    let _ = std::fs::remove_file(&path);
    let _ = file().set(path);
    reaped
}

/// Record a child that has just started. Cheap to call; the bookkeeping runs on
/// its own thread.
pub fn track(pid: Option<u32>) {
    let Some(pid) = pid else { return };
    #[cfg(windows)]
    windows::assign(pid);
    #[cfg(unix)]
    std::thread::spawn(move || {
        let Some(path) = file().get() else { return };
        let Ok(mut l) = live().lock() else { return };
        record(&mut l, pid);
        if let Ok(bytes) = serde_json::to_vec(&*l) {
            let _ = crate::util::atomic::write(path, &bytes);
        }
    });
}

/// Add `pid`, and drop the records whose process has ended. One `ps` for both.
#[cfg(unix)]
fn record(l: &mut Vec<Rec>, pid: u32) {
    let pids: Vec<String> = l.iter().map(|r| r.pid).chain([pid]).map(|p| p.to_string()).collect();
    let Ok(out) = std::process::Command::new("ps").args(["-o", "pid=,lstart=", "-p", &pids.join(",")]).output() else { return };
    let now: Vec<Rec> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|line| {
            let (p, start) = line.trim().split_once(' ')?;
            Some(Rec { pid: p.parse().ok()?, start: start.trim().to_string() })
        })
        .collect();
    *l = now.into_iter().filter(|n| n.pid == pid || l.contains(n)).collect();
}

#[cfg(unix)]
fn ps(pid: u32, field: &str) -> Option<String> {
    let out = std::process::Command::new("ps").args(["-o", field, "-p", &pid.to_string()]).output().ok()?;
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (out.status.success() && !s.is_empty()).then_some(s)
}

static QUITTING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The app is on its way out: nothing a turn does from here on is to be begun, or kept as a result.
pub fn quitting() {
    QUITTING.store(true, std::sync::atomic::Ordering::SeqCst);
}

/// Never returns once the app is quitting: the turn stays where it was, as a crash would leave it.
pub async fn hold_if_quitting() {
    if QUITTING.load(std::sync::atomic::Ordering::SeqCst) {
        std::future::pending::<()>().await;
    }
}

/// On the way out: whatever is still running goes too, such as the command an agent was in the middle of.
pub fn stop_all() {
    let all = live().lock().map(|mut l| std::mem::take(&mut *l)).unwrap_or_default();
    all.iter().for_each(|r| {
        reap(r);
    });
}

#[cfg(unix)]
fn start_time(pid: u32) -> Option<String> {
    ps(pid, "lstart=")
}

/// Kill `r` if it is still the process we started. True when it was.
fn reap(r: &Rec) -> bool {
    #[cfg(unix)]
    {
        if start_time(r.pid).as_deref() != Some(r.start.as_str()) {
            return false;
        }
        let leads_group = ps(r.pid, "pgid=").is_some_and(|g| g == r.pid.to_string());
        let target = if leads_group { format!("-{}", r.pid) } else { r.pid.to_string() };
        std::process::Command::new("kill").args(["-KILL", &target]).status().is_ok_and(|s| s.success())
    }
    #[cfg(not(unix))]
    {
        let _ = r;
        false
    }
}

/// Kill a process and what it started, best effort. Call it while the process itself is still there: Windows has no process
/// groups, and `taskkill /T` finds the rest by the parent they name. On Unix the process leads its own group
/// (`process_group(0)`), which a negative pid stands for.
pub fn kill_tree(pid: u32) {
    #[cfg(windows)]
    let (program, args) = ("taskkill", ["/PID".into(), pid.to_string(), "/T".into(), "/F".into()]);
    #[cfg(not(windows))]
    let (program, args) = ("kill", ["-KILL".to_string(), format!("-{pid}")]);
    let mut cmd = std::process::Command::new(program);
    super::program::no_window(&mut cmd).args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    let _ = cmd.status();
}

/// [`kill_tree`] when dropped, unless disarmed (`.0 = None`): on a time limit, and when the call that ran the command is
/// itself dropped (Stop, 0.23.2). Declare it after the child, so that it goes first.
pub struct Tree(pub Option<u32>);
impl Drop for Tree {
    fn drop(&mut self) {
        if let Some(pid) = self.0 {
            kill_tree(pid);
        }
    }
}

#[cfg(windows)]
mod windows {
    //! A kill-on-close job object, by hand: the crate's `windows-core` has no
    //! job-object bindings, and this is four calls.
    use std::ffi::c_void;
    use std::sync::OnceLock;

    type Handle = *mut c_void;
    const JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE: u32 = 0x2000;
    const JOB_OBJECT_EXTENDED_LIMIT_INFORMATION_CLASS: i32 = 9;
    const PROCESS_SET_QUOTA: u32 = 0x0100;
    const PROCESS_TERMINATE: u32 = 0x0001;

    #[repr(C)]
    #[derive(Default)]
    struct BasicLimits {
        per_process_user_time_limit: i64,
        per_job_user_time_limit: i64,
        limit_flags: u32,
        minimum_working_set_size: usize,
        maximum_working_set_size: usize,
        active_process_limit: u32,
        affinity: usize,
        priority_class: u32,
        scheduling_class: u32,
    }

    #[repr(C)]
    #[derive(Default)]
    struct IoCounters {
        counts: [u64; 6],
    }

    #[repr(C)]
    #[derive(Default)]
    struct ExtendedLimits {
        basic: BasicLimits,
        io: IoCounters,
        process_memory_limit: usize,
        job_memory_limit: usize,
        peak_process_memory_used: usize,
        peak_job_memory_used: usize,
    }

    // JOBOBJECT_EXTENDED_LIMIT_INFORMATION is 144 bytes on 64-bit Windows.
    #[cfg(target_pointer_width = "64")]
    const _: () = assert!(std::mem::size_of::<ExtendedLimits>() == 144 && std::mem::size_of::<BasicLimits>() == 64);

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateJobObjectW(attributes: *mut c_void, name: *const u16) -> Handle;
        fn SetInformationJobObject(job: Handle, class: i32, info: *mut c_void, len: u32) -> i32;
        fn OpenProcess(access: u32, inherit: i32, pid: u32) -> Handle;
        fn AssignProcessToJobObject(job: Handle, process: Handle) -> i32;
        fn CloseHandle(h: Handle) -> i32;
    }

    struct Job(Handle);
    // The handle is only ever passed to the kernel, which is thread-safe for it.
    unsafe impl Send for Job {}
    unsafe impl Sync for Job {}

    /// The app's job, created once and never closed: the system closes it when
    /// the process ends, and that is what kills the members.
    fn job() -> Option<&'static Job> {
        static J: OnceLock<Option<Job>> = OnceLock::new();
        J.get_or_init(|| unsafe {
            let h = CreateJobObjectW(std::ptr::null_mut(), std::ptr::null());
            if h.is_null() {
                return None;
            }
            let mut info = ExtendedLimits::default();
            info.basic.limit_flags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let ok = SetInformationJobObject(
                h,
                JOB_OBJECT_EXTENDED_LIMIT_INFORMATION_CLASS,
                &mut info as *mut _ as *mut c_void,
                std::mem::size_of::<ExtendedLimits>() as u32,
            );
            (ok != 0).then_some(Job(h))
        })
        .as_ref()
    }

    pub fn assign(pid: u32) {
        let Some(job) = job() else { return };
        unsafe {
            let p = OpenProcess(PROCESS_SET_QUOTA | PROCESS_TERMINATE, 0, pid);
            if !p.is_null() {
                AssignProcessToJobObject(job.0, p);
                CloseHandle(p);
            }
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    /// A recorded child matches what the next start will look for, and one that
    /// has ended is dropped as the next is added.
    #[test]
    fn records_the_living_and_drops_the_ended() {
        let spawn = || std::process::Command::new("sleep").arg("60").spawn().unwrap();
        let (mut a, mut b) = (spawn(), spawn());
        let mut l = vec![];
        record(&mut l, a.id());
        assert_eq!(l, [Rec { pid: a.id(), start: start_time(a.id()).unwrap() }]);
        let _ = (a.kill(), a.wait());
        record(&mut l, b.id());
        assert_eq!(l.iter().map(|r| r.pid).collect::<Vec<_>>(), [b.id()]);
        assert!(reap(&l[0]));
        let _ = b.wait();
    }

    /// A live child of ours is reaped; a record whose start time no longer
    /// matches (the pid was reused) is left alone, and so is a dead pid.
    #[test]
    fn reaps_only_what_is_still_ours() {
        let mut ours = std::process::Command::new("sleep").arg("60").spawn().unwrap();
        let mut other = std::process::Command::new("sleep").arg("60").spawn().unwrap();
        let rec = |pid: u32| Rec { pid, start: start_time(pid).unwrap() };
        let reused = Rec { pid: other.id(), start: "Thu Jan  1 00:00:00 1970".into() };
        let dead = Rec { pid: 999_999, start: "x".into() };

        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("children.json"), serde_json::to_vec(&vec![rec(ours.id()), reused, dead]).unwrap()).unwrap();
        assert_eq!(init(dir.path()), 1);
        assert!(ours.wait().unwrap().code().is_none(), "killed by a signal");
        assert!(other.try_wait().unwrap().is_none(), "a reused pid is not ours");
        assert!(!dir.path().join("children.json").exists());
        let _ = other.kill();
    }
}
