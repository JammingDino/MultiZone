//! Child processes that must not outlive the app.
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
//!   its group. One that has ended and left its group behind (a shell ends with
//!   its input, the server it started does not) has no start time to go by: of
//!   such a group only what carries this very run's mark ([`mark`]) is ended.
//!   What Apple's own programs carry can't be read, so those are left.
//!   While the copy that wrote the file still runs, nothing in it is touched.
//! - Windows: each child joins a job object that kills its members when the job
//!   is closed, which the system does when the app's process ends for any
//!   reason. A command has a job of its own, let go once it has finished
//!   ([`Tree`]). Untested: written from the documented API, not run on Windows.

#[cfg(unix)]
use serde::{Deserialize, Serialize};
#[cfg(unix)]
use std::path::PathBuf;
use std::path::Path;
use std::process::Stdio;
#[cfg(unix)]
use std::sync::{Mutex, OnceLock};

#[cfg(unix)]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct Rec {
    pid: u32,
    /// Empty until it has been looked up.
    start: String,
}

/// `children.json`: what one run of the app started, and which run that was.
#[cfg(unix)]
#[derive(Default, Serialize, Deserialize)]
struct Kept {
    app: Rec,
    mark: String,
    children: Vec<Rec>,
}

#[cfg(unix)]
const MARK: &str = "MULTIZONE_RUN";
#[cfg(unix)]
static FILE: OnceLock<PathBuf> = OnceLock::new();
#[cfg(unix)]
static LIVE: Mutex<Vec<Rec>> = Mutex::new(Vec::new());
static ANOTHER_COPY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Everything the app starts inherits this run's own mark. First thing in `run()`: no other thread may read the environment yet.
pub fn mark() {
    #[cfg(unix)]
    std::env::set_var(MARK, uuid::Uuid::new_v4().to_string());
}

/// Another copy of the app is running on this same profile (two starts of one test profile): what it started is its own.
pub fn another_copy() -> bool {
    ANOTHER_COPY.load(std::sync::atomic::Ordering::SeqCst)
}

/// Reap what the last run left behind, then start recording into `dir`.
/// Returns how many were ended.
pub fn init(dir: &Path) -> usize {
    #[cfg(unix)]
    {
        let path = dir.join("children.json");
        let kept: Kept = std::fs::read(&path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let now = if kept.children.is_empty() { vec![] } else { table() };
        let running = now.iter().any(|p| p.pid == kept.app.pid && p.start == kept.app.start);
        ANOTHER_COPY.store(running, std::sync::atomic::Ordering::SeqCst);
        if running {
            return 0; // and the file stays that copy's
        }
        let reaped = kept.children.iter().filter(|r| reap(r, &now, &kept.mark)).count();
        if reaped > 0 {
            tracing::info!("stopped {reaped} program(s) left running when MultiZone last closed without quitting");
        }
        let _ = std::fs::remove_file(&path);
        let _ = FILE.set(path);
        reaped
    }
    #[cfg(not(unix))]
    {
        let _ = dir;
        0
    }
}

/// Record a child that has just started. Cheap to call; the bookkeeping runs on
/// its own thread.
pub fn track(pid: Option<u32>) {
    let Some(pid) = pid else { return };
    #[cfg(windows)]
    windows::assign(pid);
    #[cfg(unix)]
    {
        live().push(Rec { pid, start: String::new() });
        changed();
    }
}

#[cfg(unix)]
fn untrack(pid: u32) {
    live().retain(|r| r.pid != pid);
    changed();
}

#[cfg(unix)]
fn live() -> std::sync::MutexGuard<'static, Vec<Rec>> {
    LIVE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Have the records looked up and stored. One thread does both, so the file always ends as the list is.
#[cfg(unix)]
fn changed() {
    static TELL: OnceLock<std::sync::mpsc::Sender<()>> = OnceLock::new();
    let tell = TELL.get_or_init(|| {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut app = Rec { pid: std::process::id(), ..Default::default() };
            while rx.recv().is_ok() {
                while rx.try_recv().is_ok() {}
                let asked: Vec<u32> = live().iter().filter(|r| r.start.is_empty()).map(|r| r.pid).collect();
                if !asked.is_empty() {
                    let now = table();
                    if let Some(me) = now.iter().find(|p| p.pid == app.pid) {
                        app.start = me.start.clone();
                    }
                    look_up(&mut live(), &asked, &now);
                }
                let Some(path) = FILE.get() else { continue };
                let children = live().iter().filter(|r| !r.start.is_empty()).cloned().collect();
                let kept = Kept { app: app.clone(), mark: std::env::var(MARK).unwrap_or_default(), children };
                // Not synced to the disk: what a power cut loses, it has ended too.
                let part = path.with_extension("json.new");
                if let Ok(bytes) = serde_json::to_vec(&kept) {
                    let _ = std::fs::write(&part, bytes).and_then(|_| std::fs::rename(&part, path));
                }
            }
        });
        tx
    });
    let _ = tell.send(());
}

/// Fill in when the `asked` started, and drop the records of which nothing is left. One added since `now` was read waits for its own turn.
#[cfg(unix)]
fn look_up(l: &mut Vec<Rec>, asked: &[u32], now: &[Proc]) {
    l.retain_mut(|r| {
        if r.start.is_empty() && !asked.contains(&r.pid) {
            return true;
        }
        match now.iter().find(|p| p.pid == r.pid) {
            Some(p) if r.start.is_empty() => r.start = p.start.clone(),
            Some(p) => return p.start == r.start,
            None if r.start.is_empty() => r.start = "ended".into(),
            None => {}
        }
        now.iter().any(|p| p.pid == r.pid || p.group == r.pid)
    });
}

#[cfg(unix)]
struct Proc {
    pid: u32,
    group: u32,
    start: String,
}

/// Every process there is, asked of `ps` at once.
#[cfg(unix)]
fn table() -> Vec<Proc> {
    // In plain English whatever the app was started with: the next start compares the dates.
    let Ok(out) = std::process::Command::new("ps").args(["-axo", "pid=,pgid=,lstart="]).env("LC_ALL", "C").output() else { return vec![] };
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|line| {
            let (pid, rest) = line.trim().split_once(' ')?;
            let (group, start) = rest.trim().split_once(' ')?;
            Some(Proc { pid: pid.parse().ok()?, group: group.parse().ok()?, start: start.trim().to_string() })
        })
        .collect()
}

/// Whether a process was started, at whatever remove, by the run with this mark.
#[cfg(unix)]
fn carries(pid: u32, mark: &str) -> bool {
    let out = std::process::Command::new("ps").args(["eww", "-o", "command=", "-p", &pid.to_string()]).output();
    !mark.is_empty() && out.is_ok_and(|o| String::from_utf8_lossy(&o.stdout).contains(&format!("{MARK}={mark}")))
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
    #[cfg(unix)]
    {
        let all = std::mem::take(&mut *live());
        let now = if all.is_empty() { vec![] } else { table() };
        let mark = std::env::var(MARK).unwrap_or_default();
        all.iter().for_each(|r| {
            reap(r, &now, &mark);
        });
    }
}

/// Kill `r`, with its group if it leads one, if it is still the process we started; if it has ended, those of its group that
/// carry `mark`. True when there was something to kill.
#[cfg(unix)]
fn reap(r: &Rec, now: &[Proc], mark: &str) -> bool {
    let targets: Vec<String> = match now.iter().find(|p| p.pid == r.pid) {
        Some(p) if p.start != r.start && !r.start.is_empty() => vec![],
        Some(p) if p.group == p.pid => vec![format!("-{}", p.pid)],
        Some(p) => vec![p.pid.to_string()],
        None => now.iter().filter(|p| p.group == r.pid && carries(p.pid, mark)).map(|p| p.pid.to_string()).collect(),
    };
    !targets.is_empty() && std::process::Command::new("kill").arg("-KILL").args(targets).status().is_ok_and(|s| s.success())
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

/// A running command and what it started: ended when dropped, so on a time limit, and when the call that ran the command is
/// itself dropped (Stop, 0.23.2); and with the app, however that ends. Declare it after the child, so that it goes first.
pub struct Tree {
    pid: Option<u32>,
    #[cfg(windows)]
    job: Option<windows::Job>,
}
impl Tree {
    /// `pid` has just started, on Unix leading its own group (`process_group(0)`).
    pub fn of(pid: Option<u32>) -> Self {
        #[cfg(unix)]
        track(pid);
        Tree {
            pid,
            #[cfg(windows)]
            job: pid.and_then(windows::Job::of),
        }
    }

    /// The command ended by itself: what it left running in the background is its to keep, also once the app has gone.
    pub fn finished(&mut self) {
        let _pid = self.pid.take();
        #[cfg(unix)]
        _pid.into_iter().for_each(untrack);
        #[cfg(windows)]
        if let Some(job) = &self.job {
            job.kills_on_close(false);
        }
    }
}
impl Drop for Tree {
    fn drop(&mut self) {
        if let Some(pid) = self.pid {
            kill_tree(pid);
            #[cfg(unix)]
            untrack(pid);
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

    pub struct Job(Handle);
    // The handle is only ever passed to the kernel, which is thread-safe for it.
    unsafe impl Send for Job {}
    unsafe impl Sync for Job {}

    impl Job {
        fn new() -> Option<Job> {
            let h = unsafe { CreateJobObjectW(std::ptr::null_mut(), std::ptr::null()) };
            if h.is_null() {
                return None;
            }
            let job = Job(h);
            job.kills_on_close(true).then_some(job)
        }

        /// A job of its own for a process just started.
        pub fn of(pid: u32) -> Option<Job> {
            let job = Job::new()?;
            job.take(pid).then_some(job)
        }

        pub fn kills_on_close(&self, on: bool) -> bool {
            let mut info = ExtendedLimits::default();
            info.basic.limit_flags = if on { JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE } else { 0 };
            let (at, len) = (&mut info as *mut _ as *mut c_void, std::mem::size_of::<ExtendedLimits>() as u32);
            unsafe { SetInformationJobObject(self.0, JOB_OBJECT_EXTENDED_LIMIT_INFORMATION_CLASS, at, len) != 0 }
        }

        fn take(&self, pid: u32) -> bool {
            unsafe {
                let p = OpenProcess(PROCESS_SET_QUOTA | PROCESS_TERMINATE, 0, pid);
                if p.is_null() {
                    return false;
                }
                let ok = AssignProcessToJobObject(self.0, p) != 0;
                CloseHandle(p);
                ok
            }
        }
    }

    impl Drop for Job {
        fn drop(&mut self) {
            unsafe { CloseHandle(self.0) };
        }
    }

    /// The app's job, created once and never closed: the system closes it when
    /// the process ends, and that is what kills the members.
    pub fn assign(pid: u32) {
        static J: OnceLock<Option<Job>> = OnceLock::new();
        if let Some(job) = J.get_or_init(Job::new) {
            job.take(pid);
        }
    }
}

/// End `pid` with the thread of the test that started it: a test that fails never gets to its own closing, and what it left
/// (a browser on a page stuck in a loop) went on using a whole core.
#[cfg(all(test, unix))]
pub fn ends_with_the_test(pid: Option<u32>) {
    struct Started(Vec<Rec>);
    impl Drop for Started {
        fn drop(&mut self) {
            let now = table();
            self.0.iter().for_each(|r| {
                reap(r, &now, "");
            });
        }
    }
    thread_local!(static STARTED: std::cell::RefCell<Started> = const { std::cell::RefCell::new(Started(vec![])) });
    let started = table().into_iter().find(|p| Some(p.pid) == pid).map(|p| Rec { pid: p.pid, start: p.start });
    STARTED.with_borrow_mut(|s| s.0.extend(started));
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn sleeper() -> std::process::Child {
        std::process::Command::new("sleep").arg("60").spawn().unwrap()
    }
    fn rec(pid: u32) -> Rec {
        Rec { pid, start: table().into_iter().find(|p| p.pid == pid).unwrap().start }
    }
    fn kept(dir: &Path, app: Rec, children: Vec<Rec>) {
        std::fs::write(dir.join("children.json"), serde_json::to_vec(&Kept { app, mark: "m-1".into(), children }).unwrap()).unwrap();
    }

    /// A recorded child matches what the next start will look for, and one that
    /// has ended is dropped as the next is added.
    #[test]
    fn records_the_living_and_drops_the_ended() {
        let (mut a, mut b) = (sleeper(), sleeper());
        let new = |c: &std::process::Child| Rec { pid: c.id(), start: String::new() };
        let mut l = vec![new(&a), new(&b)];
        look_up(&mut l, &[a.id()], &table());
        assert_eq!(l, [rec(a.id()), new(&b)], "one added since waits for its turn");
        let _ = (a.kill(), a.wait());
        look_up(&mut l, &[b.id()], &table());
        assert_eq!(l, [rec(b.id())]);
        assert!(reap(&l[0], &table(), ""));
        let _ = b.wait();
    }

    /// A live child of ours is reaped; a record whose start time no longer
    /// matches (the pid was reused) is left alone, and so is a dead pid.
    #[test]
    fn reaps_only_what_is_still_ours() {
        let (mut ours, mut other) = (sleeper(), sleeper());
        let reused = Rec { pid: other.id(), start: "Thu Jan  1 00:00:00 1970".into() };
        let dead = Rec { pid: 999_999, start: "x".into() };

        let dir = tempfile::tempdir().unwrap();
        // A second copy on the same profile, while the first still runs: this test stands in for that one.
        kept(dir.path(), rec(std::process::id()), vec![rec(ours.id())]);
        assert_eq!(init(dir.path()), 0);
        assert!(another_copy() && ours.try_wait().unwrap().is_none() && dir.path().join("children.json").exists());

        kept(dir.path(), dead.clone(), vec![rec(ours.id()), reused, dead]);
        assert_eq!(init(dir.path()), 1);
        assert!(!another_copy());
        assert!(ours.wait().unwrap().code().is_none(), "killed by a signal");
        assert!(other.try_wait().unwrap().is_none(), "a reused pid is not ours");
        assert!(!dir.path().join("children.json").exists());
        let _ = (other.kill(), other.wait());
    }

    /// The leader of a group has ended: what it left goes only when it carries the mark of the run that recorded it. Needs a
    /// program whose environment can be read, which Apple's own are not.
    #[test]
    fn a_group_without_its_leader_goes_by_the_mark() {
        use std::os::unix::process::CommandExt;
        let node = |mark: &str| {
            let out = std::process::Command::new("sh").args(["-c", "node -e 'setTimeout(() => {}, 60000)' >/dev/null 2>&1 & echo $!"]).env(MARK, mark).process_group(0).output().unwrap();
            String::from_utf8_lossy(&out.stdout).trim().parse::<u32>().unwrap()
        };
        let (ours, theirs) = (node("m-1"), node("m-2"));
        std::thread::sleep(std::time::Duration::from_millis(300));
        let now = table();
        let group = |pid: u32| now.iter().find(|p| p.pid == pid).map(|p| p.group);
        let (Some(a), Some(b)) = (group(ours), group(theirs)) else { return eprintln!("skipped: no node here") };
        assert!(now.iter().all(|p| p.pid != a && p.pid != b), "the leaders have ended");
        let ended = |pid| Rec { pid, start: "ended".into() };
        assert!(reap(&ended(a), &now, "m-1"));
        assert!(!reap(&ended(b), &now, "m-1"), "another run's");
        std::thread::sleep(std::time::Duration::from_millis(100));
        let left = table();
        assert!(left.iter().all(|p| p.pid != ours) && left.iter().any(|p| p.pid == theirs));
        kill_tree(b);
    }

    #[test]
    fn a_failing_test_leaves_nothing_it_started() {
        let (tx, rx) = std::sync::mpsc::channel();
        let failed = std::thread::spawn(move || {
            let child = sleeper();
            ends_with_the_test(Some(child.id()));
            tx.send(child).unwrap();
            std::panic::resume_unwind(Box::new("as a failed test does")); // says nothing in the log
        });
        assert!(failed.join().is_err());
        let mut child = rx.recv().unwrap();
        let ended = (0..40).any(|_| child.try_wait().unwrap().is_some() || { std::thread::sleep(std::time::Duration::from_millis(50)); false });
        let _ = child.kill();
        assert!(ended);
    }

    /// A finished command is not recorded any more, so nothing ends what it left running; one that is stopped isn't either.
    #[test]
    fn a_command_is_recorded_only_while_it_runs() {
        let mut child = sleeper();
        let there = || live().iter().any(|r| r.pid == child.id());
        let mut tree = Tree::of(Some(child.id()));
        assert!(there());
        tree.finished();
        assert!(!there());
        drop(tree);
        assert!(child.try_wait().unwrap().is_none());
        let _ = (child.kill(), child.wait());
    }
}
