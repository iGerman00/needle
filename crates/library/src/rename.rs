//! Giving files new names. The one place Needle changes anything on disk among a
//! person's sounds, so it never replaces a file and never moves one elsewhere.

use std::io;
use std::path::{Path, PathBuf};

/// What is wrong with this as a file name without its extension, if anything. Goes by
/// the strictest system, as samples travel.
pub fn unfit(stem: &str) -> Option<&'static str> {
    const TAKEN: [&str; 4] = ["con", "prn", "aux", "nul"];
    let first = stem.split('.').next().unwrap_or_default().trim_end().to_ascii_lowercase();
    let port = |p| first.strip_prefix(p).is_some_and(|n: &str| n.len() == 1 && n.as_bytes()[0].is_ascii_digit());
    if stem.trim().is_empty() {
        Some("A name is needed")
    } else if stem.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|']) || stem.contains(char::is_control) {
        Some("A name can’t contain / \\ : * ? \" < > |")
    } else if stem.starts_with('.') {
        Some("A file starting with a dot is hidden")
    } else if stem.starts_with(' ') || stem.ends_with([' ', '.']) {
        Some("A name can’t start with a space, or end with a space or dot")
    } else if TAKEN.contains(&first.as_str()) || port("com") || port("lpt") {
        Some("Windows keeps this name for itself")
    } else if stem.len() > 240 {
        Some("This name is too long")
    } else {
        None
    }
}

/// Whether something else already has this name. Only changing capitals is fine, where
/// the disk takes both for the same file.
pub fn taken(from: &Path, to: &Path) -> bool {
    to.symlink_metadata().is_ok() && !same(from, to)
}

fn same(a: &Path, b: &Path) -> bool {
    let low = |p: &Path| p.to_string_lossy().to_lowercase();
    a == b || low(a) == low(b) && matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b)
}

/// The path a file had and the one it got.
pub type Move = (PathBuf, PathBuf);

/// Rename in order. Returns what was done, and what was not with the reason.
pub fn rename(steps: &[Move]) -> (Vec<Move>, Vec<(PathBuf, io::Error)>) {
    let (mut done, mut failed) = (Vec::new(), Vec::new());
    for (from, to) in steps {
        match one(from, to) {
            Ok(()) => done.push((from.clone(), to.clone())),
            Err(e) => failed.push((from.clone(), e)),
        }
    }
    (done, failed)
}

fn one(from: &Path, to: &Path) -> io::Result<()> {
    if from.parent() != to.parent() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "it would leave its folder"));
    }
    if taken(from, to) {
        return Err(io::Error::new(io::ErrorKind::AlreadyExists, "that name is taken"));
    }
    if to.symlink_metadata().is_err() {
        // Something may take the name between the look and the change. Linux can refuse
        // to replace it, though not on every disk.
        #[cfg(target_os = "linux")]
        match keep_both(from, to) {
            Err(e) if matches!(e.raw_os_error(), Some(libc::EINVAL | libc::ENOSYS | libc::EOPNOTSUPP)) => {}
            answer => return answer,
        }
    }
    std::fs::rename(from, to)
}

#[cfg(target_os = "linux")]
fn keep_both(from: &Path, to: &Path) -> io::Result<()> {
    use std::os::unix::ffi::OsStrExt;
    let c = |p: &Path| std::ffi::CString::new(p.as_os_str().as_bytes()).map_err(io::Error::other);
    let (from, to) = (c(from)?, c(to)?);
    // SAFETY: both are valid C strings that outlive the call.
    let answer = unsafe { libc::syscall(libc::SYS_renameat2, libc::AT_FDCWD, from.as_ptr(), libc::AT_FDCWD, to.as_ptr(), 1 as libc::c_uint) };
    if answer == 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_names_every_system_takes() {
        for good in ["pad 03 G#m 120bpm", "Конец", "kick.v2", "company", "com", "a🔥"] {
            assert_eq!(unfit(good), None, "{good}");
        }
        for bad in ["", "  ", "a/b", "what?", ".hidden", "end.", "end ", " start", "CON", "nul.x", "COM1", "a\nb", &"x".repeat(300)] {
            assert!(unfit(bad).is_some(), "{bad}");
        }
    }

    #[test]
    fn nothing_is_replaced_or_moved() {
        let dir = tempfile::tempdir().unwrap();
        let at = |n: &str| dir.path().join(n);
        std::fs::write(at("a.wav"), "a").unwrap();
        std::fs::write(at("b.wav"), "b").unwrap();
        std::fs::create_dir(at("in")).unwrap();
        let (done, failed) = rename(&[(at("a.wav"), at("b.wav")), (at("a.wav"), at("in/a.wav")), (at("gone.wav"), at("c.wav")), (at("a.wav"), at("A.wav"))]);
        assert_eq!((done.len(), failed.len()), (1, 3));
        assert_eq!(std::fs::read_to_string(at("b.wav")).unwrap(), "b");
        assert_eq!(std::fs::read_to_string(at("A.wav")).unwrap(), "a");
        #[cfg(target_os = "linux")]
        assert_eq!(keep_both(&at("A.wav"), &at("b.wav")).unwrap_err().kind(), io::ErrorKind::AlreadyExists);
    }
}
