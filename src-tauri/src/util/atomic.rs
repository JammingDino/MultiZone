//! Writing a user's file without ever leaving it half written.
//!
//! A plain write truncates the file and then fills it, so a crash, a full disk
//! or a power cut in between leaves it empty or cut off. This writes a temp
//! file beside it, syncs it, and renames it over the original, so the file on
//! disk is always one whole version or the other.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// The file a write to `path` should change: a symlink's target, so the link
/// stays a link, else `path` itself.
fn target_of(path: &Path) -> PathBuf {
    let is_link = fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink());
    if !is_link {
        return path.to_path_buf();
    }
    fs::canonicalize(path).unwrap_or_else(|_| {
        // A dangling link: write where it points, relative to its own folder.
        let to = fs::read_link(path).unwrap_or_else(|_| path.to_path_buf());
        path.parent().map(|d| d.join(&to)).unwrap_or(to)
    })
}

/// Replace the contents of `path` with `bytes`, atomically where the platform
/// allows. Keeps the file's permissions and refuses a read-only file, as a
/// plain write would.
pub fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let (target, dir, tmp) = stage(path)?;
    let old = fs::metadata(&target).ok();
    let staged = (|| {
        let mut f = File::options().write(true).create_new(true).open(&tmp)?;
        f.write_all(bytes)?;
        if let Some(m) = &old {
            f.set_permissions(m.permissions())?;
        }
        f.sync_all()
    })();
    if let Err(e) = staged {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    if fs::rename(&tmp, &target).is_err() {
        // Windows refuses to replace a file another program holds open; a
        // plain write still works there, so do that rather than fail the edit.
        let _ = fs::remove_file(&tmp);
        return fs::write(&target, bytes);
    }
    // The rename is only durable once the folder is synced (Unix; a no-op error elsewhere).
    let _ = File::open(dir).and_then(|d| d.sync_all());
    Ok(())
}

/// The real target of a write to `path` (see [`target_of`]), its folder, and a
/// fresh temp name beside it. Refuses a read-only target, as a plain write would.
fn stage(path: &Path) -> io::Result<(PathBuf, PathBuf, PathBuf)> {
    static N: AtomicU64 = AtomicU64::new(0);
    let target = target_of(path);
    if fs::metadata(&target).is_ok_and(|m| m.permissions().readonly()) {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, format!("{} is read-only", target.display())));
    }
    let dir = target.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new(".")).to_path_buf();
    let name = target.file_name().ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "not a file path"))?;
    let tmp = dir.join(format!(".{}.mz-{}-{}.tmp", name.to_string_lossy(), std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
    Ok((target, dir, tmp))
}

/// Copy `src` over `dst` the way [`write`] writes: a whole new file or the old
/// one, never a half-copied one. Takes `src`'s permissions, as `fs::copy` does.
pub fn copy(src: &Path, dst: &Path) -> io::Result<u64> {
    let (target, dir, tmp) = stage(dst)?;
    // Windows flushes only through a handle opened for writing. The copy of a read-only file can't be
    // opened so: it is flushed where reading is enough, and lands unflushed on Windows.
    let staged = fs::copy(src, &tmp).and_then(|n| match File::options().write(true).open(&tmp) {
        Ok(f) => f.sync_all().map(|_| n),
        Err(_) => {
            let _ = File::open(&tmp).and_then(|f| f.sync_all());
            Ok(n)
        }
    });
    let n = match staged {
        Ok(n) => n,
        Err(e) => {
            let _ = fs::remove_file(&tmp);
            return Err(e);
        }
    };
    if fs::rename(&tmp, &target).is_err() {
        let _ = fs::remove_file(&tmp);
        return fs::copy(src, &target);
    }
    let _ = File::open(dir).and_then(|d| d.sync_all());
    Ok(n)
}

/// [`write`] off the async runtime.
pub async fn write_async(path: PathBuf, bytes: Vec<u8>) -> io::Result<()> {
    tokio::task::spawn_blocking(move || write(&path, &bytes))
        .await
        .map_err(|e| io::Error::other(e.to_string()))?
}

#[cfg(test)]
mod tests {
    use super::*;

    fn leftovers(dir: &Path) -> Vec<String> {
        fs::read_dir(dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().to_string()).filter(|n| n.ends_with(".tmp")).collect()
    }

    #[test]
    fn replaces_the_contents_and_leaves_no_temp_file() {
        let tmp = tempfile::tempdir().unwrap();
        let f = tmp.path().join("a.txt");
        write(&f, b"new file").unwrap();
        fs::write(&f, b"old contents that are longer").unwrap();
        write(&f, b"new").unwrap();
        assert_eq!(fs::read(&f).unwrap(), b"new");
        assert!(leftovers(tmp.path()).is_empty());
    }

    /// On every system: Windows refuses to flush a file opened for reading, which once failed every copy there.
    #[test]
    fn a_copy_lands_also_from_a_read_only_file() {
        let tmp = tempfile::tempdir().unwrap();
        let (src, dst, locked) = (tmp.path().join("s.txt"), tmp.path().join("d.txt"), tmp.path().join("l.txt"));
        fs::write(&src, b"new").unwrap();
        fs::write(&dst, b"old and longer").unwrap();
        assert_eq!(copy(&src, &dst).unwrap(), 3);
        assert_eq!(fs::read(&dst).unwrap(), b"new");
        let writable = fs::metadata(&src).unwrap().permissions();
        let mut read_only = writable.clone();
        read_only.set_readonly(true);
        fs::set_permissions(&src, read_only).unwrap();
        assert_eq!(copy(&src, &locked).unwrap(), 3);
        assert_eq!(fs::read(&locked).unwrap(), b"new");
        assert!(leftovers(tmp.path()).is_empty());
        for f in [&src, &locked] {
            fs::set_permissions(f, writable.clone()).unwrap();
        }
    }

    /// The test above can only fail on Windows, so the way of opening is checked here.
    #[test]
    fn nothing_flushes_a_copy_only_through_a_reading_handle() {
        let code = include_str!("atomic.rs").split("#[cfg(test)]").next().unwrap();
        assert!(code.contains("File::options().write(true).open(&tmp)"));
        assert!(!code.contains("File::open(&tmp)?.sync_all()"));
    }

    #[cfg(unix)]
    #[test]
    fn a_copy_replaces_the_target_whole_with_the_sources_mode() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let (src, dst) = (tmp.path().join("s.sh"), tmp.path().join("d.sh"));
        fs::write(&src, b"echo src\n").unwrap();
        fs::set_permissions(&src, fs::Permissions::from_mode(0o755)).unwrap();
        fs::write(&dst, b"old destination contents").unwrap();
        assert_eq!(copy(&src, &dst).unwrap(), 9);
        assert_eq!(fs::read(&dst).unwrap(), b"echo src\n");
        assert_eq!(fs::metadata(&dst).unwrap().permissions().mode() & 0o777, 0o755);
        assert!(leftovers(tmp.path()).is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn keeps_permissions_follows_symlinks_and_refuses_read_only() {
        use std::os::unix::fs::{symlink, PermissionsExt};
        let tmp = tempfile::tempdir().unwrap();
        let script = tmp.path().join("run.sh");
        fs::write(&script, b"echo old\n").unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
        write(&script, b"echo new\n").unwrap();
        assert_eq!(fs::metadata(&script).unwrap().permissions().mode() & 0o777, 0o755);

        let link = tmp.path().join("link.sh");
        symlink(&script, &link).unwrap();
        write(&link, b"echo via link\n").unwrap();
        assert!(fs::symlink_metadata(&link).unwrap().file_type().is_symlink(), "the link is still a link");
        assert_eq!(fs::read(&script).unwrap(), b"echo via link\n");

        let locked = tmp.path().join("locked.txt");
        fs::write(&locked, b"keep").unwrap();
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o444)).unwrap();
        assert_eq!(write(&locked, b"x").unwrap_err().kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(fs::read(&locked).unwrap(), b"keep");
        assert!(leftovers(tmp.path()).is_empty());
    }
}
