//! Filesystem port for library filing (P9/P10). Production uses the OS; tests swap in fakes.

use std::fmt::Debug;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use thiserror::Error;

use super::identity::{file_fold_key, same_file};

#[derive(Debug, Error)]
pub enum LibraryError {
    #[error("library I/O failed")]
    Io(#[from] io::Error),
    #[error("folders are not configured")]
    NoFolders,
    #[error("release {0} not found")]
    UnknownRelease(domain::ReleaseId),
    #[error("track {0} not found on release")]
    UnknownTrack(domain::Position),
    /// Row S2's download half: the bytes that arrived contradict the quality they claim, so the file is not filed.
    #[error("the downloaded file is too small for the length it claims")]
    SizeCheckFailed,
    /// slskd reported the transfer finished but its whole file is not in the downloads folder: it says so before it
    /// has copied the file out of its incomplete folder. Never substitute a
    /// placeholder: that used to be filed as a 30-byte track and handed to ffmpeg, which cannot read it.
    #[error("the finished download is not in the downloads folder yet")]
    DownloadMissing,
}

/// Minimal surface for filing: existence, listing, mkdir, write, rename with cross-volume copy, and removal for the
/// cleanup pass.
pub trait LibraryFs: Send + Sync + Debug {
    fn exists(&self, path: &Path) -> bool;
    /// Size in bytes; `None` when there is no such file.
    fn file_len(&self, path: &Path) -> Option<u64>;
    fn file_names_in(&self, folder: &Path) -> Result<Vec<String>, io::Error>;
    fn create_dir_all(&self, folder: &Path) -> Result<(), io::Error>;
    fn write_bytes(&self, path: &Path, data: &[u8]) -> Result<(), io::Error>;
    fn rename(&self, from: &Path, to: &Path) -> Result<(), io::Error>;
    /// Deletes one file. The cleanup pass is the only caller; it never deletes without a report that listed the file.
    fn remove_file(&self, path: &Path) -> Result<(), io::Error>;
}

#[derive(Debug, Default, Clone, Copy)]
pub struct StdLibraryFs;

#[expect(
    clippy::disallowed_methods,
    reason = "StdLibraryFs is the production filesystem port for library filing"
)]
impl LibraryFs for StdLibraryFs {
    fn exists(&self, path: &Path) -> bool {
        path.exists()
    }

    fn file_len(&self, path: &Path) -> Option<u64> {
        std::fs::metadata(path).ok().map(|meta| meta.len())
    }

    fn file_names_in(&self, folder: &Path) -> Result<Vec<String>, io::Error> {
        let mut names = Vec::new();
        for entry in std::fs::read_dir(folder)? {
            let entry = entry?;
            if entry.file_type()?.is_file() {
                names.push(entry.file_name().to_string_lossy().into_owned());
            }
        }
        Ok(names)
    }

    fn create_dir_all(&self, folder: &Path) -> Result<(), io::Error> {
        std::fs::create_dir_all(folder)
    }

    fn write_bytes(&self, path: &Path, data: &[u8]) -> Result<(), io::Error> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let partial = partial_path(path);
        std::fs::write(&partial, data)?;
        std::fs::rename(&partial, path)
    }

    fn rename(&self, from: &Path, to: &Path) -> Result<(), io::Error> {
        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent)?;
        }
        match std::fs::rename(from, to) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::CrossesDevices => {
                move_across_devices(from, to, |from, partial| std::fs::copy(from, partial))
            }
            Err(error) => Err(error),
        }
    }

    fn remove_file(&self, path: &Path) -> Result<(), io::Error> {
        std::fs::remove_file(path)
    }
}

pub type SharedLibraryFs = Arc<dyn LibraryFs>;

/// Placeholder bytes when slskd left nothing in incomplete (fakes and early wiring).
/// Writes a text file the app owns outside the library (the diagnostics bundle). Here rather than at the call site
/// because the app keeps every file write in `core::library`, and the shell is not allowed to write files.
#[expect(
    clippy::disallowed_methods,
    reason = "core::library is where the app's file writes live; this one writes a file the app owns"
)]
pub fn write_text_file(path: &Path, text: &str) -> Result<(), LibraryError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, text)?;
    Ok(())
}

pub fn base_name(remote_path: &str) -> &str {
    remote_path
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or(remote_path)
}

fn partial_path(dest: &Path) -> PathBuf {
    let file_name = dest
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("partial");
    dest.with_file_name(format!(".{file_name}.part"))
}

/// The cross-device move: copy to a `.part`, sync it, rename it into place, then remove the source. The real name only
/// ever holds a whole file. The copy is injectable so a test can stop it halfway.
#[expect(
    clippy::disallowed_methods,
    reason = "core::library is where the app's file writes live"
)]
fn move_across_devices(
    from: &Path,
    to: &Path,
    copy: impl FnOnce(&Path, &Path) -> Result<u64, io::Error>,
) -> Result<(), io::Error> {
    let partial = partial_path(to);
    copy(from, &partial)?;
    let (wanted, written) = (
        std::fs::metadata(from)?.len(),
        std::fs::metadata(&partial)?.len(),
    );
    if wanted != written {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            format!("copied {written} of {wanted} bytes"),
        ));
    }
    sync_file(&partial)?;
    std::fs::rename(&partial, to)?;
    std::fs::remove_file(from)
}

/// Gives a file its new name and keeps the old one, so that whoever still knows the old name finds the file. `false`
/// when it could only be renamed outright and the old name is gone: the volume has no hard links, or it may not tell
/// the two names apart.
pub(super) fn add_name(from: &Path, to: &Path) -> io::Result<bool> {
    if file_fold_key(from) != file_fold_key(to) {
        match std::fs::hard_link(from, to) {
            Ok(()) => return Ok(true),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                // A rename that was cut short left both names.
                return if same_file(from, to) {
                    Ok(true)
                } else {
                    Err(error)
                };
            }
            Err(_) => {}
        }
    }
    StdLibraryFs.rename(from, to).map(|()| false)
}

/// The other half of [`add_name`]: drops one of a file's two names. Never the last one.
pub(super) fn drop_name(name: &Path, kept: &Path) -> io::Result<()> {
    if !kept.is_file() {
        return Err(io::Error::from(io::ErrorKind::NotFound));
    }
    StdLibraryFs.remove_file(name)
}

/// Pushes a file's bytes to the disk. Windows flushes only through a handle that may write, so that is the one asked
/// for first. A volume that has no such call (some network shares) is not a reason to refuse the file.
pub(super) fn sync_file(path: &Path) -> io::Result<()> {
    let writable = std::fs::OpenOptions::new().write(true).open(path);
    let may_write = writable.is_ok();
    let file = writable.or_else(|_| std::fs::File::open(path))?;
    match file.sync_all() {
        Err(error) if sync_is_unsupported(&error) => Ok(()),
        // A read-only file: this handle was never allowed to flush.
        Err(error) if !may_write && error.kind() == io::ErrorKind::PermissionDenied => Ok(()),
        other => other,
    }
}

fn sync_is_unsupported(error: &io::Error) -> bool {
    // ENOTTY and macOS's ENOTSUP have no `ErrorKind` of their own.
    let raw = cfg!(unix) && matches!(error.raw_os_error(), Some(25 | 45));
    raw || matches!(
        error.kind(),
        io::ErrorKind::Unsupported | io::ErrorKind::InvalidInput
    )
}

pub fn staging_path(
    incomplete: &Path,
    transfer: &domain::TransferId,
    remote_path: &str,
) -> PathBuf {
    let base = base_name(remote_path);
    incomplete.join(format!("{}-{}", transfer.0.replace(':', "_"), base))
}

#[cfg(test)]
mod tests {
    #![expect(
        clippy::disallowed_methods,
        reason = "the test writes real files to exercise the cross-device move"
    )]

    use std::io::{self, Read as _, Write as _};
    use std::path::PathBuf;

    use tempfile::tempdir;

    use super::{LibraryFs as _, StdLibraryFs, move_across_devices, partial_path, sync_file};

    fn temp_move() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let dir = tempdir().expect("a temp dir");
        let from = dir.path().join("source.flac");
        let to = dir.path().join("Album").join("Paper Girl.flac");
        std::fs::create_dir_all(to.parent().expect("the album folder")).expect("album folder");
        std::fs::write(&from, b"whole audio bytes").expect("the source");
        (dir, from, to)
    }

    #[test]
    fn a_cross_device_copy_moves_the_whole_file_and_leaves_no_part() {
        let (_dir, from, to) = temp_move();

        move_across_devices(&from, &to, |from, to| std::fs::copy(from, to))
            .expect("the copy succeeds");

        assert_eq!(
            std::fs::read(&to).expect("the target"),
            b"whole audio bytes"
        );
        assert!(!from.exists(), "the source is removed after the copy");
        assert!(!partial_path(&to).exists(), "no .part is left behind");
    }

    #[test]
    fn an_interrupted_cross_device_copy_never_exposes_the_final_name() {
        let (_dir, from, to) = temp_move();

        let outcome = move_across_devices(&from, &to, |from, partial| -> io::Result<u64> {
            let mut target = std::fs::File::create(partial)?;
            let mut source = std::fs::File::open(from)?;
            let mut first = [0_u8; 4];
            source.read_exact(&mut first)?;
            target.write_all(&first)?;
            Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "the copy stopped",
            ))
        });

        assert!(outcome.is_err(), "the interrupted move fails");
        assert!(!to.exists(), "the final name never holds a partial file");
        assert_eq!(
            std::fs::read(partial_path(&to)).expect("the partial copy"),
            b"whol",
            "only the .part carries the bytes that arrived"
        );
        assert_eq!(
            std::fs::read(&from).expect("the source"),
            b"whole audio bytes",
            "the source stays whole until the copy finishes"
        );
    }

    #[test]
    fn a_copy_that_stopped_early_without_an_error_is_refused() {
        let (_dir, from, to) = temp_move();

        let outcome = move_across_devices(&from, &to, |_, partial| {
            std::fs::write(partial, b"whole")?;
            Ok(5)
        });

        assert!(outcome.is_err());
        assert!(!to.exists() && from.exists(), "the source is the only copy");
    }

    #[test]
    fn a_read_only_file_is_still_synced() {
        let (_dir, from, _to) = temp_move();
        let mut permissions = std::fs::metadata(&from).expect("metadata").permissions();
        permissions.set_readonly(true);
        std::fs::set_permissions(&from, permissions).expect("read-only");

        sync_file(&from).expect("a file without a writable handle is not refused");
    }

    /// The real move between two volumes, which one temp folder cannot show. `DSS_OTHER_VOLUME` names a folder on
    /// another volume than the temp folder; the Windows release job runs it across C: and D:.
    #[test]
    #[ignore = "needs a second volume: set DSS_OTHER_VOLUME"]
    fn a_file_moves_between_two_volumes() {
        let other = std::env::var_os("DSS_OTHER_VOLUME").expect("DSS_OTHER_VOLUME names a folder");
        let (_dir, from, _to) = temp_move();
        let away = tempfile::tempdir_in(other).expect("a folder on the other volume");
        let probe = std::fs::rename(&from, away.path().join("probe"));
        assert_eq!(
            probe.map_err(|error| error.kind()),
            Err(io::ErrorKind::CrossesDevices),
            "both folders are on one volume, so this proves nothing"
        );

        let to = away.path().join("Album").join("Paper Girl.flac");
        StdLibraryFs.rename(&from, &to).expect("the move");

        assert_eq!(
            std::fs::read(&to).expect("the target"),
            b"whole audio bytes"
        );
        assert!(!from.exists() && !partial_path(&to).exists());
    }
}
