//! Moves a completed transfer into the library folder (M3-U2).

use std::collections::HashSet;
use std::hash::BuildHasher;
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

/// Moves the completed download into staging and says which file name actually landed. A run that got further last
/// time left it under [`READY`], already whole and checked.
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
) -> Result<(PathBuf, String), LibraryError> {
    let ready = ready_prefix(transfer);
    let waiting = library
        .file_names_in(&folders.incomplete)
        .unwrap_or_default()
        .into_iter()
        .find_map(|name| {
            let landed = name.strip_prefix(&ready)?.to_owned();
            let path = folders.incomplete.join(&name);
            (library.file_len(&path)? > 0).then_some((path, landed))
        });
    if let Some(waiting) = waiting {
        return Ok(waiting);
    }
    let expected = base_name(remote_path).to_owned();
    let assumed = staging_path(folders.incomplete.as_path(), transfer, remote_path);
    if is_whole(library, release, transfer, &assumed, &expected) {
        return Ok((assumed, expected));
    }
    // slskd writes the finished file into the per-transfer folder the enqueue named. The flat downloads path is
    // kept as a fallback for an external slskd configured without a destination.
    let staged_dir = folders
        .downloads
        .join(crate::transfer::staging_dir(transfer));
    let staged = staged_dir.join(&expected);
    if is_whole(library, release, transfer, &staged, &expected) {
        let staging = staging_path(folders.incomplete.as_path(), transfer, &expected);
        library.rename(&staged, &staging)?;
        return Ok((staging, expected));
    }
    // The exact name is absent: the file that landed may be the one a failover actually requested.
    let names = library.file_names_in(&staged_dir).unwrap_or_default();
    if let [only] = names.as_slice()
        && is_whole(library, release, transfer, &staged_dir.join(only), only)
    {
        let staging = staging_path(folders.incomplete.as_path(), transfer, only);
        library.rename(&staged_dir.join(only), &staging)?;
        return Ok((staging, only.clone()));
    }
    let flat = folders.downloads.join(&expected);
    if is_whole(library, release, transfer, &flat, &expected) {
        let staging = staging_path(folders.incomplete.as_path(), transfer, &expected);
        library.rename(&flat, &staging)?;
        return Ok((staging, expected));
    }
    Err(LibraryError::DownloadMissing)
}

/// Marks a staged download that is whole and passed its checks. From here its tags are written, so its size no longer
/// says whether it is whole.
const READY: &str = "ready";

fn ready_prefix(transfer: &TransferId) -> String {
    format!("{READY}-{}-", transfer.0.replace(':', "_"))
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

/// Staging is keyed by transfer id so parallel tracks do not clobber each other.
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

    let (staging, landed) = match stage_download(library, folders, release, transfer, remote_path) {
        Ok(staged) => staged,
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

    if !adding_second_source
        && let Some(own) = shelf.own_file(&[extension_of(&landed)], Some(&staging))
        && tagger.apply(&own, &patch).is_ok()
    {
        library.remove_file(&staging)?;
        return Ok(own);
    }

    // The tags are written before the file joins the library, so the library only ever holds finished files.
    let ready = folders
        .incomplete
        .join(format!("{}{landed}", ready_prefix(transfer)));
    if ready != staging {
        library.rename(&staging, &ready)?;
    }
    if let Err(error) = tagger.apply(&ready, &patch) {
        if error.kind() == std::io::ErrorKind::InvalidData {
            library.remove_file(&ready)?;
        }
        return Err(LibraryError::Io(error));
    }
    // The library name follows the file that actually landed, so a failover's mp3 is not filed with the FLAC
    // extension the old request recorded.
    let target = shelf.free_path(&library_track_file_name(&track.title, &landed));
    library.rename(&ready, &target)?;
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
