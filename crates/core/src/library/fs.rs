//! Filesystem port for library filing (P9/P10). Production uses the OS; tests swap in fakes.

use std::fmt::Debug;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use thiserror::Error;

#[derive(Debug, Error)]
pub enum LibraryError {
    #[error("library I/O failed")]
    Io(#[from] io::Error),
    #[error("folders are not configured")]
    NoFolders,
    #[error("release {0:?} not found")]
    UnknownRelease(domain::ReleaseId),
    #[error("track {0:?} not found on release")]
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
    std::fs::File::open(&partial)?.sync_all()?;
    std::fs::rename(&partial, to)?;
    std::fs::remove_file(from)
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

    use super::{move_across_devices, partial_path};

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
}
