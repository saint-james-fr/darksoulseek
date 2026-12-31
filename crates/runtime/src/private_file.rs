//! Small files only their owner may read: the account, the secrets, the daemon's state.

use std::io::{self, Write as _};
use std::path::Path;
use std::sync::{Mutex, PoisonError};

/// One write at a time in this process; another process has its own temporary name.
static WRITING: Mutex<()> = Mutex::new(());

/// Replaces `path` with `bytes`, readable by its owner only. The new content is complete on disk before it takes the
/// name, so a full disk or a crash leaves the previous file, never an empty one.
#[expect(
    clippy::disallowed_methods,
    reason = "this is the one place these files are written, and the rename is what makes it safe"
)]
pub fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let _one = WRITING.lock().unwrap_or_else(PoisonError::into_inner);
    let mut name = path
        .file_name()
        .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidFilename))?
        .to_owned();
    name.push(format!(".{}.tmp", std::process::id()));
    let staged = path.with_file_name(name);
    let written = stage(&staged, bytes).and_then(|()| std::fs::rename(&staged, path));
    if written.is_err() {
        std::fs::remove_file(&staged).ok();
    }
    written
}

fn stage(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    // Windows has no mode bits; the user's profile is the boundary there.
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

#[cfg(test)]
#[expect(
    clippy::disallowed_methods,
    reason = "the tests arrange the files the helper replaces"
)]
mod tests {
    use super::*;

    #[test]
    fn a_write_that_fails_leaves_the_previous_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("secrets.json");
        write(&path, b"first").unwrap();
        // A folder with the temporary name refuses the write, as a full disk would.
        let blocked = dir
            .path()
            .join(format!("secrets.json.{}.tmp", std::process::id()));
        std::fs::create_dir(&blocked).unwrap();

        assert!(write(&path, b"second").is_err());

        assert_eq!(std::fs::read(&path).unwrap(), b"first");
    }

    #[cfg(unix)]
    #[test]
    fn a_replaced_file_becomes_private_and_nothing_is_left_beside_it() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("password");
        std::fs::write(&path, "old").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();

        write(&path, b"new").unwrap();

        assert_eq!(std::fs::read(&path).unwrap(), b"new");
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}
