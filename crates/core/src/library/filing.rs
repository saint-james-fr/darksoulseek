//! Moves a completed transfer into the library folder (M3-U2).

use std::collections::HashSet;
use std::hash::{BuildHasher, DefaultHasher, Hash, Hasher as _};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use domain::{Position, Release, ReleaseId, TransferId};

use crate::settings::Folders;

use super::fs::{LibraryError, LibraryFs, base_name, staging_path};
use super::path::{library_track_file_name, pick_album_folder};
use super::tags::{TagWriter, patch_for_track};
use super::target::{Shelf, extension_of};

/// A track shorter than this has too little audio for its header to mean much.
const MIN_CHECKED_SECS: u64 = 30;
/// How far a real length may sit from the track's Discogs length before the file is refused. Generous on purpose:
/// rips of the same track vary slightly, and only a clear mismatch is evidence of the wrong file.
const LENGTH_TOLERANCE_PERCENT: u64 = 25;

/// Moves the completed download into staging and returns where it is, under the extension that landed. A run that got
/// further last time left it under [`READY`], already whole and checked.
///
/// The payload's remote path is what the app asked for, not necessarily what slskd stored: a failover reuses the
/// transfer id, so the completion can belong to a different source and a different file name. The transfer's own
/// staging folder names that file. One file is unambiguous; a folder with several unmatched files is not guessed at.
///
/// A file that is not whole yet counts as absent: slskd reports a transfer finished while it is still copying the
/// file into the downloads folder, and moving it then files the first part of the song.
fn stage_download(
    library: &dyn LibraryFs,
    folders: &Folders,
    release: &Release,
    transfer: &TransferId,
    remote_path: &str,
    scratch: &Scratch,
) -> Result<PathBuf, LibraryError> {
    let left_by_an_earlier_run = library
        .file_names_in(&folders.incomplete)
        .unwrap_or_default();
    for name in [scratch.ready(""), scratch.staged("")] {
        let waiting = left_by_an_earlier_run
            .iter()
            .filter(|known| Path::new(known).file_stem() == Some(name.as_ref()))
            .map(|known| folders.incomplete.join(known))
            .find(|path| library.file_len(path).is_some_and(|len| len > 0));
        if let Some(waiting) = waiting {
            return Ok(waiting);
        }
    }
    let expected = base_name(remote_path).to_owned();
    // slskd writes the finished file into the per-transfer folder the enqueue named. The flat downloads path is
    // kept as a fallback for an external slskd configured without a destination.
    let staged_dir = folders
        .downloads
        .join(crate::transfer::staging_dir(transfer));
    // The exact name may be absent: the file that landed may be the one a failover actually requested.
    let names = library.file_names_in(&staged_dir).unwrap_or_default();
    let only = match names.as_slice() {
        [only] => Some((staged_dir.join(only), only.clone())),
        _ => None,
    };
    let landed = [
        Some((staged_dir.join(&expected), expected.clone())),
        only,
        Some((folders.downloads.join(&expected), expected.clone())),
        // Where a version before 2.6 left it.
        Some((
            staging_path(&folders.incomplete, transfer, remote_path),
            expected,
        )),
    ]
    .into_iter()
    .flatten()
    .find(|(path, name)| is_whole(library, release, transfer, path, name));
    let Some((path, name)) = landed else {
        return Err(LibraryError::DownloadMissing);
    };
    let staging = folders.incomplete.join(scratch.staged(&name));
    set_aside(library, &path, &staging)?;
    Ok(staging)
}

/// Moves a download to one of its names in the incomplete folder. Nobody else uses these names, so an empty file there is
/// what an interrupted move left.
fn set_aside(library: &dyn LibraryFs, from: &Path, to: &Path) -> Result<(), LibraryError> {
    if library.file_len(to) == Some(0) {
        library.remove_file(to)?;
    }
    Ok(library.rename(from, to)?)
}

/// The names one download has while it waits to be filed. They say which transfer, peer and remote file it is, so what
/// an earlier choice for the track left behind is never taken for this one, and they are short whatever the peer calls
/// its file.
struct Scratch {
    transfer: String,
    download: String,
}

/// Marks a staged download that is whole and passed its checks. From here its tags are written, so its size no longer
/// says whether it is whole.
const READY: &str = "ready-";

impl Scratch {
    fn new(release: &Release, transfer: &TransferId, remote_path: &str) -> Self {
        let peer = release
            .transfers
            .iter()
            .find(|known| known.id == *transfer && known.remote_path == remote_path)
            .map(|known| known.peer.0.as_str());
        Self {
            transfer: short_hash(&transfer.0),
            download: short_hash(&(peer, remote_path)),
        }
    }

    fn staged(&self, landed: &str) -> String {
        let extension = extension_of(landed);
        let dot = if extension.is_empty() { "" } else { "." };
        format!("{}-{}{dot}{extension}", self.transfer, self.download)
    }

    fn ready(&self, landed: &str) -> String {
        format!("{READY}{}", self.staged(landed))
    }

    /// Removes what earlier choices for this track left, now that it has its file.
    fn clean(&self, library: &dyn LibraryFs, incomplete: &Path) {
        for name in library.file_names_in(incomplete).unwrap_or_default() {
            let ours = name.strip_prefix(READY).unwrap_or(&name);
            let of_this_track = ours
                .strip_prefix(&self.transfer)
                .is_some_and(|rest| rest.starts_with('-'));
            if of_this_track && let Err(error) = library.remove_file(&incomplete.join(&name)) {
                tracing::warn!(%error, name, "an earlier download could not be removed");
            }
        }
    }
}

/// Only names files that live for one filing: a hash that changes with a new version costs a second download.
fn short_hash(value: &impl Hash) -> String {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

/// Whether the file holds every byte the peer announced: slskd aborts a transfer whose size differs from the one asked
/// for, so a shorter file is one still being copied. Without a known size, only an empty file is refused.
fn is_whole(
    library: &dyn LibraryFs,
    release: &Release,
    transfer: &TransferId,
    path: &Path,
    name: &str,
) -> bool {
    let Some(len) = library.file_len(path).filter(|len| *len > 0) else {
        return false;
    };
    let requested = release
        .transfers
        .iter()
        .find(|known| known.id == *transfer && base_name(&known.remote_path) == name);
    let announced = requested.and_then(|requested| {
        release
            .sources
            .iter()
            .filter(|source| source.peer == requested.peer)
            .flat_map(|source| &source.files)
            .find(|file| file.path == requested.remote_path && file.size > 0)
    });
    announced.is_none_or(|file| len >= file.size)
}

/// Staging is keyed by the download, so parallel tracks do not clobber each other.
#[expect(
    clippy::too_many_arguments,
    reason = "filing context is one call site; bundling would obscure the job payload mapping"
)]
pub fn file_into_library_for_transfer<S: BuildHasher>(
    library: &dyn LibraryFs,
    tagger: &dyn TagWriter,
    folders: &Folders,
    release: &Release,
    release_id: ReleaseId,
    transfer: &TransferId,
    position: &Position,
    remote_path: &str,
    adding_second_source: bool,
    claimed_by_others: &HashSet<PathBuf, S>,
) -> Result<PathBuf, LibraryError> {
    let track = release
        .track(position)
        .ok_or_else(|| LibraryError::UnknownTrack(position.clone()))?;
    let artist = release.catalog.artist.as_str();
    let title = release.catalog.title.as_str();
    let own = release.album_folder().map(Path::new);
    let album = pick_album_folder(
        folders.library.as_path(),
        artist,
        title,
        release_id,
        own,
        claimed_by_others,
    );
    library.create_dir_all(&album)?;

    let patch = patch_for_track(artist, title, &release.catalog, &position.0, &track.title);
    let shelf = Shelf::new(library, &album, release, track, claimed_by_others);

    let scratch = Scratch::new(release, transfer, remote_path);
    let staged = stage_download(library, folders, release, transfer, remote_path, &scratch);
    let staging = match staged {
        Ok(staging) => staging,
        // The job may run again after the file was filed and before the store learned of it: then the track's own file
        // is on the shelf and there is no download any more.
        Err(LibraryError::DownloadMissing) => {
            let asked_for = release
                .transfers
                .iter()
                .filter(|known| known.id == *transfer)
                .map(|known| known.remote_path.as_str())
                .chain([remote_path])
                .map(extension_of)
                .collect::<Vec<_>>();
            let own = shelf
                .own_file(&asked_for, None)
                .ok_or(LibraryError::DownloadMissing)?;
            tagger.apply(&own, &patch)?;
            return Ok(own);
        }
        Err(other) => return Err(other),
    };
    // Row S2, the download half: before the file joins the library, the bytes that arrived are checked against the
    // length they claim. At search time the peer's own duration was the only evidence; now there is a real file.
    // A file that contradicts itself is refused here rather than filed and flagged, because a bad file in the
    // library is worse than a track that has to be fetched again. It is also removed: the next source's file would
    // wait behind it.
    if contradicts_itself(&staging, track.duration) {
        library.remove_file(&staging)?;
        return Err(LibraryError::SizeCheckFailed);
    }

    let landed = staging.to_string_lossy().into_owned();
    if !adding_second_source
        && let Some(own) = shelf.own_file(&[extension_of(&landed)], Some(&staging))
        && tagger.apply(&own, &patch).is_ok()
    {
        library.remove_file(&staging)?;
        scratch.clean(library, &folders.incomplete);
        return Ok(own);
    }

    // The tags are written before the file joins the library, so the library only ever holds finished files.
    let ready = folders.incomplete.join(scratch.ready(&landed));
    if ready != staging {
        set_aside(library, &staging, &ready)?;
    }
    if let Err(error) = tagger.apply(&ready, &patch) {
        if error.kind() == ErrorKind::InvalidData {
            library.remove_file(&ready)?;
        }
        return Err(LibraryError::Io(error));
    }
    // The library name follows the file that actually landed, so a failover's mp3 is not filed with the FLAC
    // extension the old request recorded.
    let name = library_track_file_name(&track.title, &landed);
    let mut refused = HashSet::new();
    let target = loop {
        let target = shelf.free_path(&name, &refused);
        match library.rename(&ready, &target) {
            Ok(()) => break target,
            // Somebody took the name since it was looked up: another release's filing, or another program.
            Err(error) if error.kind() == ErrorKind::AlreadyExists && refused.insert(target) => {}
            Err(error) => return Err(LibraryError::Io(error)),
        }
    };
    scratch.clean(library, &folders.incomplete);
    Ok(target)
}

/// Whether a file's real length contradicts the track it is meant to be.
///
/// Deliberately narrow: only a *clear* contradiction counts, because refusing a good download is worse than accepting a
/// doubtful one. A file with no readable header is unchecked, and a track whose Discogs duration is absent has nothing to
/// compare against.
pub(super) fn contradicts_itself(staging: &Path, expected: Option<std::time::Duration>) -> bool {
    let Some(expected) = expected.filter(|expected| expected.as_secs() >= MIN_CHECKED_SECS) else {
        return false;
    };
    let Some(truth) = super::probe::read_audio(staging) else {
        return false;
    };
    let Some(actual) = truth.duration_secs else {
        return false;
    };
    // A file that is wildly shorter or longer than the track it should be is not that track.
    let expected = expected.as_secs();
    let actual = u64::from(actual);
    actual.abs_diff(expected) * 100 > expected * LENGTH_TOLERANCE_PERCENT
}
