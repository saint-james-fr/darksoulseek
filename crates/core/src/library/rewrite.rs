//! Changing a file that is already in the library without ever risking its audio.
//!
//! Tag writers and ffmpeg change files in place or copy what they managed to read. Killed halfway, out of space, or
//! after one read error from a network share, that leaves a damaged file under the real name. So the change is made
//! on a copy, the copy's audio is compared with the original's, and only then does it take the original's place in
//! one rename. Any failure leaves the original as it was.
//!
//! The copy is worked on in the system's temp folder. On a network share that costs one read and one write of the
//! file, which is what the in-place change cost, and the comparison is local.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
#[cfg(unix)]
use std::time::Duration;
use std::time::SystemTime;

#[cfg(unix)]
use crate::engine::process_runs;

use super::fs::sync_file;
use super::intact::audio_digest;
use super::probe::read_audio;

#[derive(Debug)]
pub(super) enum RewriteError {
    /// The original could not be copied, or the new file could not be put in place: a full disk, a permission, a
    /// share that went away. It says nothing about the file's content.
    Files(io::Error),
    /// The change itself failed, or it altered the audio.
    Change(io::Error),
}

impl From<RewriteError> for io::Error {
    fn from(error: RewriteError) -> Self {
        match error {
            RewriteError::Files(error) | RewriteError::Change(error) => error,
        }
    }
}

/// Applies `change` to a copy of `path`, checks that the audio is still the same, and swaps the copy in.
pub(super) fn rewrite(
    path: &Path,
    change: impl FnOnce(&Path) -> io::Result<()>,
) -> Result<(), RewriteError> {
    use RewriteError::{Change, Files};

    // The file itself, not a link to it: the swap would replace the link.
    let path = path.canonicalize().map_err(Files)?;
    let before = Stamp::of(&path).map_err(Files)?;
    if before.read_only {
        return Err(Files(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "the file is read-only",
        )));
    }
    let work = working_copy(&path, before.len).map_err(Files)?;
    let evidence = Evidence::of(&work.path);
    change(&work.path).map_err(Change)?;
    if !evidence.still_holds(&work.path) {
        return Err(Change(io::Error::other(
            "the rewritten file no longer holds the same audio, so the original is kept",
        )));
    }

    let partial = Scratch::file(beside(&path));
    copy_whole(&work.path, &partial.path).map_err(Files)?;
    sync_file(&partial.path).map_err(Files)?;
    if Stamp::of(&path).map_err(Files)? != before {
        return Err(Files(io::Error::other(
            "the file changed while it was being rewritten",
        )));
    }
    replace(&partial.path, &path).map_err(Files)
}

/// What a file looked like, to notice another program writing it meanwhile.
#[derive(PartialEq, Eq)]
struct Stamp {
    len: u64,
    modified: Option<SystemTime>,
    read_only: bool,
}

impl Stamp {
    fn of(path: &Path) -> io::Result<Self> {
        let meta = std::fs::metadata(path)?;
        Ok(Self {
            len: meta.len(),
            modified: meta.modified().ok(),
            read_only: meta.permissions().readonly(),
        })
    }
}

/// What must be equal before and after: the audio packets, or without ffmpeg what the header says about them.
struct Evidence {
    digest: Option<String>,
    header: Option<super::probe::AudioTruth>,
    len: Option<u64>,
}

impl Evidence {
    fn of(path: &Path) -> Self {
        Self {
            digest: audio_digest(path),
            header: read_audio(path),
            len: std::fs::metadata(path).ok().map(|meta| meta.len()),
        }
    }

    fn still_holds(&self, path: &Path) -> bool {
        if self.digest.is_some() {
            return audio_digest(path) == self.digest;
        }
        let after = Self::of(path);
        let duration = |truth: &Option<super::probe::AudioTruth>| {
            truth.map(|truth| (truth.duration_secs, truth.sample_rate, truth.bit_depth))
        };
        // Tags are a small part of a file: losing a tenth of it is losing audio, whatever the header still claims.
        let kept_its_size = match (self.len, after.len) {
            (Some(before), Some(after)) => after.saturating_mul(10) >= before.saturating_mul(9),
            _ => false,
        };
        kept_its_size
            && after.header.is_some()
            && (self.header.is_none() || duration(&self.header) == duration(&after.header))
    }
}

/// A file or folder of ours that goes away with this value. Removing one that was already renamed is a no-op.
pub(super) struct Scratch {
    pub(super) path: PathBuf,
    folder: Option<PathBuf>,
}

impl Scratch {
    pub(super) fn file(path: PathBuf) -> Self {
        Self { path, folder: None }
    }
}

impl Drop for Scratch {
    #[expect(
        clippy::disallowed_methods,
        reason = "removes only the scratch file or folder this module made"
    )]
    fn drop(&mut self) {
        let _gone = std::fs::remove_file(&self.path);
        if let Some(folder) = &self.folder {
            let _gone = std::fs::remove_dir_all(folder);
        }
    }
}

static NEXT: AtomicUsize = AtomicUsize::new(0);

pub(super) fn next_id() -> String {
    format!(
        "{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    )
}

/// A hidden name in the file's own folder, short whatever the file is called. The scans skip dot files.
pub(super) fn beside(path: &Path) -> PathBuf {
    let extension = path
        .extension()
        .map(|extension| format!(".{}", extension.to_string_lossy()))
        .unwrap_or_default();
    path.with_file_name(format!(".dss-{}{extension}", next_id()))
}

/// How long a scratch file must have been still. Another machine may be writing it on a shared library, and its
/// processes cannot be seen from here.
#[cfg(unix)]
const LEFTOVER_AFTER: Duration = Duration::from_hours(24);

/// Removes the scratch files a killed rewrite left beside the songs of `folder`: they are partial copies, their
/// originals were never touched. Only files named by [`beside`], whose process is gone.
#[cfg(unix)]
pub(super) fn sweep(folder: &Path, now: SystemTime) {
    use std::os::unix::fs::MetadataExt as _;

    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        let Some((pid, id)) = scratch_name(&entry.file_name().to_string_lossy()) else {
            continue;
        };
        // The time of the last change to the file here: a copy keeps the modification time of the song it came from.
        let still = entry.metadata().is_ok_and(|meta| {
            let changed = u64::try_from(meta.ctime()).map(Duration::from_secs);
            meta.is_file()
                && changed
                    .ok()
                    .and_then(|changed| now.duration_since(SystemTime::UNIX_EPOCH + changed).ok())
                    .is_some_and(|age| age >= LEFTOVER_AFTER)
        });
        // In a container every start has the same pid, so an id this run has not reached is an earlier run's.
        let runs = if pid == std::process::id() {
            id < NEXT.load(Ordering::Relaxed)
        } else {
            process_runs(pid)
        };
        if still && !runs {
            drop(Scratch::file(entry.path()));
            tracing::info!(file = %entry.path().display(), "removed what a stopped rewrite left behind");
        }
    }
}

/// ponytail: Windows keeps its leftovers. Add a process check there if anyone reports one.
#[cfg(not(unix))]
pub(super) fn sweep(_folder: &Path, _now: SystemTime) {}

/// The process and the number in a name [`beside`] made; `None` for any other name.
#[cfg(unix)]
fn scratch_name(name: &str) -> Option<(u32, usize)> {
    let rest = name.strip_prefix(".dss-")?;
    let (id, extension) = rest.split_once('.').unwrap_or((rest, "none"));
    let (pid, number) = id.split_once('-')?;
    let (pid, number) = (pid.parse().ok()?, number.parse().ok()?);
    // Written back, so that "+7" or "007" is not taken for a number of ours.
    (id == format!("{pid}-{number}") && !extension.is_empty() && !extension.contains('.'))
        .then_some((pid, number))
}

/// A whole private copy to work on: in the temp folder, or beside the file when that has no room for it.
fn working_copy(path: &Path, len: u64) -> io::Result<Scratch> {
    let folder = std::env::temp_dir().join(format!("darksoulseek-rewrite-{}", next_id()));
    if std::fs::create_dir(&folder).is_ok() {
        let work = Scratch {
            path: beside(&folder.join(path.file_name().unwrap_or_default())),
            folder: Some(folder),
        };
        if copy_whole(path, &work.path).is_ok_and(|copied| copied == len) {
            return Ok(work);
        }
    }
    let work = Scratch::file(beside(path));
    let copied = copy_whole(path, &work.path)?;
    if copied != len {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            format!("read {copied} of {len} bytes"),
        ));
    }
    Ok(work)
}

/// Copies and checks the length on disk: a copy that stops early must be an error, not a shorter song.
#[expect(
    clippy::disallowed_methods,
    reason = "core::library is where the app's file writes live"
)]
fn copy_whole(from: &Path, to: &Path) -> io::Result<u64> {
    std::fs::copy(from, to)?;
    let (wanted, written) = (std::fs::metadata(from)?.len(), std::fs::metadata(to)?.len());
    if wanted == written {
        Ok(written)
    } else {
        Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            format!("copied {written} of {wanted} bytes"),
        ))
    }
}

#[expect(
    clippy::disallowed_methods,
    reason = "core::library is where the app's file writes live"
)]
fn replace(partial: &Path, path: &Path) -> io::Result<()> {
    std::fs::rename(partial, path)
}

#[cfg(test)]
mod tests {
    #![expect(
        clippy::disallowed_methods,
        reason = "the test damages real files, because surviving that is what is under test"
    )]

    use std::fs;

    use super::*;

    const PEER_FLAC: &[u8] = include_bytes!("../../tests/fixtures/tags/peer.flac");

    fn song(dir: &Path) -> PathBuf {
        let path = dir.join("Paper Girl.flac");
        fs::write(&path, PEER_FLAC).expect("the fixture");
        path
    }

    fn only_file_in(dir: &Path) -> PathBuf {
        let mut found: Vec<PathBuf> = fs::read_dir(dir)
            .expect("the folder")
            .map(|entry| entry.expect("an entry").path())
            .collect();
        assert_eq!(found.len(), 1, "a scratch file was left behind: {found:?}");
        found.remove(0)
    }

    #[test]
    fn audio_damaged_in_the_middle_never_replaces_the_original() {
        let dir = tempfile::tempdir().expect("a temp dir");
        let path = song(dir.path());

        // The length and the header stay right: only the packets differ, as after a write that stopped halfway.
        let outcome = rewrite(&path, |work| {
            let mut bytes = fs::read(work)?;
            let middle = bytes.len() / 2;
            for byte in &mut bytes[middle..middle + 400] {
                *byte = !*byte;
            }
            fs::write(work, bytes)
        });

        assert!(matches!(outcome, Err(RewriteError::Change(_))));
        assert_eq!(fs::read(only_file_in(dir.path())).expect("read"), PEER_FLAC);
    }

    #[test]
    fn a_change_that_stops_halfway_leaves_the_original() {
        let dir = tempfile::tempdir().expect("a temp dir");
        let path = song(dir.path());

        let outcome = rewrite(&path, |work| {
            fs::write(work, b"")?;
            Err(io::Error::from(io::ErrorKind::StorageFull))
        });

        assert!(matches!(outcome, Err(RewriteError::Change(error))
            if error.kind() == io::ErrorKind::StorageFull));
        assert_eq!(fs::read(only_file_in(dir.path())).expect("read"), PEER_FLAC);
    }

    #[test]
    fn a_shorter_song_never_replaces_the_original_even_when_the_change_says_ok() {
        let dir = tempfile::tempdir().expect("a temp dir");
        let path = song(dir.path());

        let outcome = rewrite(&path, |work| {
            fs::write(work, &PEER_FLAC[..PEER_FLAC.len() / 2])
        });

        assert!(outcome.is_err());
        assert_eq!(fs::read(&path).expect("read"), PEER_FLAC);
    }

    #[test]
    fn a_file_another_program_wrote_meanwhile_is_not_overwritten() {
        let dir = tempfile::tempdir().expect("a temp dir");
        let path = song(dir.path());

        let outcome = rewrite(&path, |_| fs::write(&path, b"someone else's version"));

        assert!(matches!(outcome, Err(RewriteError::Files(_))));
        assert_eq!(
            fs::read(only_file_in(dir.path())).expect("read"),
            b"someone else's version"
        );
    }

    #[test]
    fn without_a_digest_the_header_and_the_size_still_decide() {
        let dir = tempfile::tempdir().expect("a temp dir");
        let path = song(dir.path());
        let evidence = Evidence {
            digest: None,
            ..Evidence::of(&path)
        };
        assert!(evidence.still_holds(&path));

        fs::write(&path, &PEER_FLAC[..PEER_FLAC.len() / 2]).expect("cut");
        assert!(!evidence.still_holds(&path), "half the file is gone");
    }

    #[cfg(unix)]
    #[test]
    fn only_what_a_dead_rewrite_left_is_swept() {
        let dir = tempfile::tempdir().expect("a temp dir");
        let mut ended = std::process::Command::new("/bin/sh")
            .args(["-c", "exit 0"])
            .spawn()
            .expect("a process");
        ended.wait().expect("it ends");
        let (dead, me) = (ended.id(), std::process::id());
        let parent = std::os::unix::process::parent_id();
        let leftovers = [
            format!(".dss-{dead}-0.flac"),
            format!(".dss-{dead}-12"),
            // An earlier run with the same pid, as in a container.
            format!(".dss-{me}-999999.flac"),
        ];
        let kept = [
            format!(".dss-{parent}-0.flac"),
            format!(".dss-{dead}-0.flac.part"),
            format!(".dss-{dead}-0."),
            format!(".dss-0{dead}-0.flac"),
            format!(".dss-{dead}.flac"),
            format!("dss-{dead}-0.flac"),
            ".dss-notes.flac".to_owned(),
            "Paper Girl.flac".to_owned(),
        ];
        for name in leftovers.iter().chain(&kept) {
            fs::write(dir.path().join(name), PEER_FLAC).expect("the file");
        }
        let folder = dir.path().join(format!(".dss-{dead}-3"));
        fs::create_dir(&folder).expect("a folder");
        let there = |name: &String| dir.path().join(name).exists();
        let written = fs::metadata(dir.path().join(&leftovers[0]))
            .and_then(|meta| meta.modified())
            .expect("a time");

        sweep(dir.path(), written + LEFTOVER_AFTER / 2);
        assert!(leftovers.iter().all(there), "another machine may be on it");

        sweep(dir.path(), written + LEFTOVER_AFTER * 2);
        assert!(!leftovers.iter().any(there));
        assert!(kept.iter().all(there) && folder.is_dir());
    }

    #[cfg(unix)]
    #[test]
    fn a_link_keeps_pointing_at_the_rewritten_file() {
        let dir = tempfile::tempdir().expect("a temp dir");
        let away = tempfile::tempdir().expect("a temp dir");
        let path = song(away.path());
        let link = dir.path().join("Paper Girl.flac");
        std::os::unix::fs::symlink(&path, &link).expect("the link");

        rewrite(&link, |_| Ok(())).expect("the rewrite");

        assert!(fs::symlink_metadata(&link).expect("the link").is_symlink());
    }
}
