//! Filesystem port for library filing (P9/P10). Production uses the OS; tests swap in fakes.

use std::ffi::OsString;
use std::fmt::Debug;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use thiserror::Error;

use super::identity::{file_fold_key, path_key, same_file};
use super::rewrite::{Scratch, beside};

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
    /// Moves a file to a new name, on another volume too. Never onto another file: that is
    /// [`io::ErrorKind::AlreadyExists`], and both files are as they were. An empty file
    /// holds its name too: it can be one that somebody is about to fill.
    fn rename(&self, from: &Path, to: &Path) -> Result<(), io::Error>;
    /// Deletes one file.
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
        match move_on_volume(from, to) {
            Err(error) if error.kind() == io::ErrorKind::CrossesDevices => {
                move_across_devices(from, to, |from, partial| std::fs::copy(from, partial))
            }
            moved => moved,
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

/// The cross-device move: copy to a hidden name beside the target, sync it, give it the real name, then remove the
/// source. The real name only ever holds a whole file. The copy is injectable so a test can stop it halfway.
#[expect(
    clippy::disallowed_methods,
    reason = "core::library is where the app's file writes live"
)]
fn move_across_devices(
    from: &Path,
    to: &Path,
    copy: impl FnOnce(&Path, &Path) -> Result<u64, io::Error>,
) -> Result<(), io::Error> {
    // A name of its own: two files on their way to one name must not write into one copy.
    let partial = Scratch::file(beside(to));
    copy(from, &partial.path)?;
    let (wanted, written) = (
        std::fs::metadata(from)?.len(),
        std::fs::metadata(&partial.path)?.len(),
    );
    if wanted != written {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            format!("copied {written} of {wanted} bytes"),
        ));
    }
    sync_file(&partial.path)?;
    move_on_volume(&partial.path, to)?;
    std::fs::remove_file(from)
}

/// A move inside one volume that no other file can lose by. `rename` replaces whatever has the new name, and another
/// download, another process or another machine may have taken it a moment ago. A hard link refuses that itself.
fn move_on_volume(from: &Path, to: &Path) -> io::Result<()> {
    match link_or_reserve(from, to) {
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
            if two_names(from, to) {
                // A move that was cut short left both.
                drop_name(from, to)
            } else if one_entry(from, to) {
                rename_over(from, to)
            } else {
                Err(error)
            }
        }
        moved => moved,
    }
}

#[expect(
    clippy::disallowed_methods,
    reason = "core::library is where the app's file writes live"
)]
fn link_or_reserve(from: &Path, to: &Path) -> io::Result<()> {
    // Linking a link would follow it on some systems: a link is only ever renamed.
    if std::fs::symlink_metadata(from)?.is_file() {
        match std::fs::hard_link(from, to) {
            Ok(()) => {
                // The file has its new name. An old one that cannot go is a second name, not a failed move.
                if let Err(error) = drop_name(from, to) {
                    tracing::warn!(%error, file = %from.display(), "a moved file kept its old name as well");
                }
                return Ok(());
            }
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::AlreadyExists | io::ErrorKind::CrossesDevices
                ) =>
            {
                return Err(error);
            }
            // No hard links here: many network shares, and exFAT.
            Err(_) => {}
        }
    }
    // Creating a file is refused when the name exists, on every volume. After that the name is ours to replace.
    drop(std::fs::File::create_new(to)?);
    rename_over(from, to).inspect_err(|_| {
        if is_empty_file(to) {
            let _gone = std::fs::remove_file(to);
        }
    })
}

/// Only for a target that is this very file or a name just reserved: it replaces what is there.
#[expect(
    clippy::disallowed_methods,
    reason = "core::library is where the app's file writes live"
)]
fn rename_over(from: &Path, to: &Path) -> io::Result<()> {
    std::fs::rename(from, to)
}

fn is_empty_file(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|meta| meta.is_file() && meta.len() == 0)
}

/// Gives a file its new name and keeps the old one, so that whoever still knows the old name finds the file. `false`
/// when it was renamed outright and the old name is gone: the volume has no hard links, or takes the two names for one.
pub(super) fn add_name(from: &Path, to: &Path) -> io::Result<bool> {
    let linked = std::fs::symlink_metadata(from)?.is_file() && std::fs::hard_link(from, to).is_ok();
    // The second half: a rename that was cut short left both names.
    if linked || two_names(from, to) {
        return Ok(true);
    }
    StdLibraryFs.rename(from, to).map(|()| false)
}

/// The other half of [`add_name`]: drops one of a file's two names, after proof that the other one is a name of its
/// own. A link to the file, or the same name spelled another way, is not: dropping that would drop the song.
pub(super) fn drop_name(name: &Path, kept: &Path) -> io::Result<()> {
    if !two_names(name, kept) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{} is not another name of this file", kept.display()),
        ));
    }
    StdLibraryFs.remove_file(name)
}

/// Whether these are two directory entries of one file, so that either can go and the file stays.
fn two_names(one: &Path, other: &Path) -> bool {
    match (Entry::of(one), Entry::of(other)) {
        (Some(one), Some(other)) => {
            (&one.folder, &one.name) != (&other.folder, &other.name)
                && linked_twice(&one.meta, &other.meta)
        }
        _ => false,
    }
}

/// Whether both paths open one directory entry: a volume that ignores case, or a character of the name.
fn one_entry(one: &Path, other: &Path) -> bool {
    let plain = |path: &Path| std::fs::symlink_metadata(path).is_ok_and(|meta| meta.is_file());
    plain(one) && plain(other) && !two_names(one, other) && same_file(one, other)
}

/// A file as its folder lists it.
struct Entry {
    folder: PathBuf,
    name: OsString,
    meta: std::fs::Metadata,
}

impl Entry {
    /// `None` when there is no such file, when it is a link, or when the folder does not list the name.
    fn of(path: &Path) -> Option<Self> {
        let meta = std::fs::symlink_metadata(path)
            .ok()
            .filter(std::fs::Metadata::is_file)?;
        let folder = path.parent()?.canonicalize().ok()?;
        let names: Vec<OsString> = std::fs::read_dir(&folder)
            .ok()?
            .flatten()
            .map(|entry| entry.file_name())
            .collect();
        let wanted = path.file_name()?;
        // The name itself, or else the entry this volume opens for it.
        let name = names
            .iter()
            .find(|name| *name == wanted)
            .or_else(|| {
                let key = path_key(Path::new(wanted));
                names.iter().find(|name| path_key(Path::new(name)) == key)
            })
            .or_else(|| {
                let key = file_fold_key(path);
                names
                    .iter()
                    .find(|name| file_fold_key(Path::new(name)) == key)
            })?;
        Some(Self {
            folder,
            name: name.clone(),
            meta,
        })
    }
}

#[cfg(unix)]
fn linked_twice(one: &std::fs::Metadata, other: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt as _;
    one.ino() != 0 && (one.dev(), one.ino()) == (other.dev(), other.ino()) && one.nlink() >= 2
}

/// Windows shows no file number here. Two entries of one length and one write time, right after one was made from the
/// other, is all there is to see.
#[cfg(not(unix))]
fn linked_twice(one: &std::fs::Metadata, other: &std::fs::Metadata) -> bool {
    one.len() == other.len()
        && matches!((one.modified(), other.modified()), (Ok(one), Ok(other)) if one == other)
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
    use std::path::{Path, PathBuf};

    use tempfile::tempdir;

    use super::{
        LibraryFs as _, StdLibraryFs, add_name, drop_name, move_across_devices, sync_file,
    };

    fn temp_move() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let dir = tempdir().expect("a temp dir");
        let from = dir.path().join("source.flac");
        let to = dir.path().join("Album").join("Paper Girl.flac");
        std::fs::create_dir_all(to.parent().expect("the album folder")).expect("album folder");
        std::fs::write(&from, b"whole audio bytes").expect("the source");
        (dir, from, to)
    }

    fn names_beside(path: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(path.parent().expect("a folder"))
            .expect("the folder")
            .map(|entry| entry.expect("an entry").file_name())
            .map(|name| name.to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn a_cross_device_copy_moves_the_whole_file_and_leaves_nothing_else() {
        let (_dir, from, to) = temp_move();

        move_across_devices(&from, &to, |from, to| std::fs::copy(from, to))
            .expect("the copy succeeds");

        assert_eq!(
            std::fs::read(&to).expect("the target"),
            b"whole audio bytes"
        );
        assert!(!from.exists(), "the source is removed after the copy");
        assert_eq!(names_beside(&to), ["Paper Girl.flac"]);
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
        assert!(names_beside(&to).is_empty(), "nor does any other name");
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
    fn a_move_never_replaces_what_has_the_name() {
        let (dir, from, to) = temp_move();
        let across = |from: &Path, to: &Path| {
            move_across_devices(from, to, |from, partial| std::fs::copy(from, partial))
        };
        // Empty: a copy that is about to start.
        for other in [&b"another song"[..], b""] {
            std::fs::write(&to, other).expect("the other file");
            for refused in [StdLibraryFs.rename(&from, &to), across(&from, &to)] {
                let error = refused.expect_err("the name is taken");
                assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
            }
            assert_eq!(std::fs::read(&to).expect("read"), other);
            assert_eq!(names_beside(&to), ["Paper Girl.flac"]);
        }

        std::fs::remove_file(&to).expect("free again");
        StdLibraryFs.rename(&from, &to).expect("moved");
        assert_eq!(std::fs::read(&to).expect("read"), b"whole audio bytes");
        assert_eq!(names_beside(&to), ["Paper Girl.flac"]);
        assert_eq!(names_beside(dir.path().join("x").as_path()), ["Album"]);
    }

    #[test]
    fn many_moves_to_one_name_at_once_leave_one_winner_and_every_other_song() {
        let dir = tempdir().expect("a temp dir");
        let to = dir.path().join("Intro.flac");
        let songs: Vec<PathBuf> = (0..8)
            .map(|number| dir.path().join(format!("{number}.flac")))
            .collect();
        for round in 0..20 {
            for song in &songs {
                std::fs::write(song, song.to_string_lossy().as_bytes()).expect("a song");
            }
            std::thread::scope(|scope| {
                for song in &songs {
                    scope.spawn(|| drop(StdLibraryFs.rename(song, &to)));
                }
            });

            let left = songs.iter().filter(|song| song.exists()).count();
            assert_eq!(left, 7, "round {round}: one winner, and no song is gone");
            assert!(std::fs::read(&to).is_ok_and(|bytes| !bytes.is_empty()));
            drop(std::fs::remove_file(&to));
        }
    }

    #[test]
    fn a_name_is_dropped_only_while_the_file_has_another() {
        let (_dir, from, to) = temp_move();
        assert!(add_name(&from, &to).expect("linked"), "both names exist");
        drop_name(&from, &to).expect("one of two names");
        assert_eq!(std::fs::read(&to).expect("read"), b"whole audio bytes");

        drop_name(&to, &from).expect_err("the other name is gone");
        drop_name(&to, &to).expect_err("one name is not two");
        let copy = to.with_file_name("Copy.flac");
        std::fs::copy(&to, &copy).expect("a copy");
        drop_name(&to, &copy).expect_err("another file, whatever it holds");
        // Another name for the volume, or no name at all: never proof of a second one.
        drop_name(&to, &to.with_file_name("PAPER GIRL.flac")).expect_err("one entry");
        assert!(to.is_file());
    }

    #[cfg(unix)]
    #[test]
    fn a_link_to_the_song_is_not_another_name_of_it() {
        let (_dir, song, _to) = temp_move();
        let link = song.with_file_name("link.flac");
        std::os::unix::fs::symlink(&song, &link).expect("the link");

        drop_name(&song, &link).expect_err("the link would lead nowhere");
        for (from, to) in [(&song, &link), (&link, &song)] {
            let refused = add_name(from, to).expect_err("the name is taken");
            assert_eq!(refused.kind(), io::ErrorKind::AlreadyExists);
            StdLibraryFs
                .rename(from, to)
                .expect_err("the name is taken");
        }
        assert_eq!(std::fs::read(&link).expect("read"), b"whole audio bytes");

        // A link moves as a link.
        let moved = song.with_file_name("moved.flac");
        assert!(!add_name(&link, &moved).expect("renamed"));
        assert!(moved.is_symlink() && !link.is_symlink());
        assert_eq!(std::fs::read(&song).expect("read"), b"whole audio bytes");
    }

    #[test]
    fn two_copies_on_their_way_to_one_name_do_not_write_into_each_other() {
        let (dir, from, to) = temp_move();
        let other = dir.path().join("other.flac");
        std::fs::write(&other, b"another song").expect("the other");

        // The other copy starts and ends while this one is half done.
        let outcome = move_across_devices(&from, &to, |from, partial| {
            std::fs::write(partial, b"whole")?;
            move_across_devices(&other, &to, |other, partial| std::fs::copy(other, partial))?;
            std::fs::copy(from, partial)
        });

        let refused = outcome.expect_err("the name is taken");
        assert_eq!(refused.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read(&to).expect("read"), b"another song");
        assert_eq!(std::fs::read(&from).expect("read"), b"whole audio bytes");
        assert_eq!(names_beside(&to), ["Paper Girl.flac"]);
    }

    #[test]
    fn a_new_case_of_the_name_keeps_a_song_that_has_another_name_elsewhere() {
        for outright in [true, false] {
            let (_dir, elsewhere, to) = temp_move();
            let from = to.with_file_name("paper girl.flac");
            std::fs::hard_link(&elsewhere, &from).expect("a second name");

            if outright {
                StdLibraryFs.rename(&from, &to).expect("renamed");
            } else if add_name(&from, &to).expect("renamed") {
                drop_name(&from, &to).expect("one of three names");
            }

            assert_eq!(names_beside(&to), ["Paper Girl.flac"]);
            assert_eq!(std::fs::read(&to).expect("read"), b"whole audio bytes");
            assert!(elsewhere.is_file());
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_move_that_fails_gives_its_reserved_name_back() {
        use std::os::unix::fs::PermissionsExt as _;
        let (dir, song, to) = temp_move();
        let locked = dir.path().join("locked");
        std::fs::create_dir(&locked).expect("a folder");
        // A link is never hard linked: its new name is reserved first.
        let link = locked.join("link.flac");
        std::os::unix::fs::symlink(&song, &link).expect("the link");
        let allow = |mode| {
            std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(mode)).expect("mode");
        };

        allow(0o555);
        let refused = StdLibraryFs.rename(&link, &to);
        allow(0o755);

        refused.expect_err("nothing may leave the folder");
        assert!(names_beside(&to).is_empty(), "no empty file is left");
        assert!(link.is_file());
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
        assert!(!from.exists());
        assert_eq!(names_beside(&to), ["Paper Girl.flac"]);
    }
}
