//! Files another program reads by their name (a system prompt, a picture, a patch, a page to print), gone with the work
//! they are for. What a crash or a kill leaves is removed at the next start ([`sweep`]). The app that wrote one keeps it
//! open, which ends with that app however it ends: so one that another instance is using is told from one nobody uses.

use std::fs::{File, Metadata, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

const PREFIX: &str = "multizone-temp-";
/// Versions before 0.23.16 held nothing. Theirs are read as the program starts, so a day is far past any use, also by one still running.
const OLD_AGE: Duration = Duration::from_secs(24 * 3600);

/// Deleted when dropped.
#[derive(Debug)]
pub struct TempFile {
    pub path: PathBuf,
    _held: File,
}

impl TempFile {
    /// Only the user's own account can read it.
    pub fn new(dir: &Path, ext: &str, bytes: &[u8]) -> std::io::Result<TempFile> {
        let path = dir.join(format!("{PREFIX}{}.{ext}", uuid::Uuid::new_v4()));
        let mut open = OpenOptions::new();
        open.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut open, 0o600);
        #[allow(unused_mut)]
        let mut file = TempFile { _held: open.open(&path)?, path };
        // Before there is anything in it: `sweep` leaves an empty one alone. The programs that read it ask for no lock.
        #[cfg(unix)]
        let _ = file._held.lock();
        (&file._held).write_all(bytes)?;
        // A program that opens it without allowing others to write would be refused while this can.
        #[cfg(windows)]
        {
            file._held = File::open(&file.path)?;
        }
        Ok(file)
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

/// Remove what apps that are gone left in `dir`. `pages`: it is the folder of pages to print, where older versions gave a bare id.
pub fn sweep(dir: &Path, pages: bool) -> usize {
    let Ok(entries) = std::fs::read_dir(dir) else { return 0 };
    entries.flatten().filter(|e| left_over(&e.path(), &e.file_name().to_string_lossy(), pages) && std::fs::remove_file(e.path()).is_ok()).count()
}

fn left_over(path: &Path, name: &str, pages: bool) -> bool {
    let new = name.strip_prefix(PREFIX).and_then(|n| n.split_once('.')).is_some_and(|(id, _)| is_id(id));
    if !new && !is_old(name, pages) {
        return false;
    }
    let Ok(m) = std::fs::symlink_metadata(path) else { return false };
    m.is_file() && ours(&m) && if new { unused(path) } else { m.modified().ok().and_then(|t| t.elapsed().ok()).is_some_and(|d| d > OLD_AGE) }
}

fn is_id(s: &str) -> bool {
    s.len() == 36 && uuid::Uuid::parse_str(s).is_ok()
}

/// A name an older version gave.
fn is_old(name: &str, pages: bool) -> bool {
    let Some((stem, ext)) = name.rsplit_once('.') else { return false };
    let after = |prefix: &str| stem.strip_prefix(prefix).is_some_and(is_id);
    match ext {
        "txt" => after("multizone-cli-"),
        "json" => after("multizone-mcp-"),
        "png" | "jpg" | "gif" | "webp" => after("multizone-image-"),
        "patch" => stem.strip_prefix("multizone-compete-").is_some_and(|s| s.len() == 6 && s.bytes().all(|b| b.is_ascii_alphanumeric())),
        "html" => pages && is_id(stem),
        _ => false,
    }
}

#[cfg(unix)]
fn ours(m: &Metadata) -> bool {
    extern "C" {
        fn geteuid() -> u32;
    }
    // SAFETY: takes nothing, changes nothing and can't fail.
    std::os::unix::fs::MetadataExt::uid(m) == unsafe { geteuid() }
}
/// The temporary folder is the user's own there.
#[cfg(not(unix))]
fn ours(_: &Metadata) -> bool {
    true
}

#[cfg(unix)]
fn unused(path: &Path) -> bool {
    File::open(path).is_ok_and(|f| f.try_lock().is_ok() && f.metadata().is_ok_and(|m| m.len() > 0))
}
/// Opened for nobody else beside: refused while anyone has it open.
#[cfg(windows)]
fn unused(path: &Path) -> bool {
    std::os::windows::fs::OpenOptionsExt::share_mode(OpenOptions::new().read(true), 0).open(path).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn aged(path: &Path, age: Duration) {
        std::fs::write(path, "x").unwrap();
        File::options().write(true).open(path).unwrap().set_modified(std::time::SystemTime::now() - age).unwrap();
    }

    #[test]
    fn it_is_gone_with_its_work_and_only_the_user_can_read_it() {
        let dir = tempfile::tempdir().unwrap();
        let f = TempFile::new(dir.path(), "txt", b"prompt").unwrap();
        assert_eq!(std::fs::read(&f.path).unwrap(), b"prompt", "read by its name while it is held");
        #[cfg(unix)]
        assert_eq!(std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(&f.path).unwrap().permissions()) & 0o777, 0o600);
        drop(f);
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    /// What this process holds stands for another instance's: a lock is by open file, not by process.
    #[test]
    fn a_start_removes_what_a_crash_left_and_nothing_else() {
        let dir = tempfile::tempdir().unwrap();
        let at = |name: &str| dir.path().join(name);
        let (id, day) = (uuid::Uuid::new_v4(), Duration::from_secs(25 * 3600));
        let live = TempFile::new(dir.path(), "txt", b"at work").unwrap();
        let mut gone = vec![at(&format!("{PREFIX}{id}.txt")), at(&format!("{PREFIX}{id}.patch"))];
        gone.iter().for_each(|p| std::fs::write(p, "left").unwrap());
        for name in [format!("multizone-cli-{id}.txt"), format!("multizone-mcp-{id}.json"), format!("multizone-image-{id}.png"), "multizone-compete-aB3xY9.patch".into()] {
            gone.push(at(&name));
            aged(&at(&name), day);
        }
        let kept = [
            format!("{PREFIX}{id}.json"),                           // another instance is about to write it
            format!("multizone-cli-{}.txt", uuid::Uuid::new_v4()),  // an older version may be at work with it
            format!("{id}.html"),                                   // some other program's
            format!("multizone-cli-{id}.txt.bak"),
            "multizone-cli-notes.txt".into(),
            "multizone-compete-toolong.patch".into(),
            "multizone.log".into(),
        ];
        aged(&at(&kept[1]), Duration::from_secs(3600));
        kept[2..].iter().for_each(|n| aged(&at(n), day));
        File::create(at(&kept[0])).unwrap();
        std::fs::create_dir(at(&format!("{PREFIX}{}.txt", uuid::Uuid::new_v4()))).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(at("multizone.log"), at(&format!("{PREFIX}{}.txt", uuid::Uuid::new_v4()))).unwrap();

        #[cfg(unix)]
        assert_eq!(sweep(dir.path(), false), gone.len());
        #[cfg(windows)]
        assert_eq!(sweep(dir.path(), false), gone.len() + 1, "an empty one nobody has open goes too");
        assert!(gone.iter().all(|p| !p.exists()));
        assert!(live.path.exists());
        #[cfg(unix)]
        assert!(at(&kept[0]).exists());
        assert!(kept[1..].iter().all(|n| at(n).exists()));
        #[cfg(unix)]
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), kept.len() + 3, "the live one, the folder and the link");
        assert_eq!(sweep(dir.path(), true), 1, "a page an older version left, in its own folder");
        assert_eq!(sweep(&at("no such folder"), false), 0);
    }
}
