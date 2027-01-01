//! Filing a file the folder already holds into a missing track.
//!
//! The library scan pairs a missing track with a file whose name starts with its position. This is the action that
//! makes such a pairing true: tag the file from the release's Discogs data, then file it through the release state.
//! Nothing is moved — the file is already in the release's folder — and the release handler remains the only writer.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use domain::{Input, Position, Release, ReleaseId, Track, TrackOutcome, TransferState};

use crate::App;
use crate::jobs::Origin;
use crate::library::identity::{holds, holds_knowing, path_key, same_file, strip_root};
use crate::library::{
    FileTagWriter, LibraryFs, StdLibraryFs, TagWriter, library_track_file_name, patch_for_track,
    path_log, read_audio, unique_file_name,
};

use crate::release::HandleError;
use crate::release::store::{load_release, next_file_id};
use crate::settings::read_settings;
use crate::store::StoreError;

use super::fs::{add_name, drop_name};
use super::present::missing_but_present;
use super::unlink::{filed_at, filed_rows, library_is_there, used_by_another};

#[derive(Debug, thiserror::Error)]
pub enum LocalFileError {
    #[error("release {0} not found")]
    UnknownRelease(ReleaseId),
    #[error("folders are not configured")]
    NoFolders,
    #[error("the file is not inside the library folder")]
    OutsideLibrary,
    #[error("no file at {0}")]
    NoFile(String),
    #[error("the release has no track at position {0}")]
    UnknownTrack(Position),
    #[error("track {0} is already filed on another file")]
    AlreadyFiled(Position),
    #[error("track {0} is already filed on this file")]
    FileInUse(Position),
    #[error("track {0} is not filed")]
    NotFiled(Position),
    #[error(
        "a track uses this file; if two tracks share it, scan again, then choose the one that keeps it in Library > Maintenance > Duplicates"
    )]
    Referenced,
    #[error("the library folder at {} is empty or not available; check that its drive is connected. If you emptied it yourself, put any file in it, or turn on \"Another app manages my albums\" in Settings > Folders (if it is already on, turn it off and on again)", .0.display())]
    LibraryUnavailable(PathBuf),
    #[error("deleting {path}: {error}")]
    Delete { path: String, error: String },
    #[error("logging the deletion to {}: {error}", path.display())]
    Log { path: PathBuf, error: String },
    #[error("renaming {path}: {error}")]
    Rename { path: String, error: String },
    #[error("tagging {path}: {error}")]
    Tag { path: String, error: String },
    #[error("{0}")]
    NotAllowed(String),
    #[error("the filing was refused: {0}")]
    Refused(String),
    #[error("deleted {deleted} file(s), then {error}")]
    Partial { deleted: u32, error: String },
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error("the file work stopped: {0}")]
    Blocking(String),
}

impl App {
    /// Files a file a scan paired with a track. The report may be old, or written by a version that paired by number
    /// alone, so the file's name must still say that it is this track.
    pub async fn file_local_file(
        &self,
        release: ReleaseId,
        position: Position,
        path: PathBuf,
    ) -> Result<(), LocalFileError> {
        self.file_as(release, position, path, true).await
    }

    /// Files `path` as `position` on `release`: the file is tagged with the release's catalog, then the release
    /// state marks the track filed and points at it. Nothing is left to do when the track is filed on that file.
    /// `by_name` asks the file's name again whether it is this track.
    pub(super) async fn file_as(
        &self,
        release: ReleaseId,
        position: Position,
        path: PathBuf,
        by_name: bool,
    ) -> Result<(), LocalFileError> {
        let _files = self.file_locks().hold(release).await;
        let _folder = self.hold_folder_of(&path).await;
        let (row, folders, filed) = self
            .read(move |conn| {
                let row = load_release(conn, release)?;
                let folders = read_settings(conn)?.folders;
                Ok::<_, StoreError>((row, folders, filed_rows(conn)?))
            })
            .await?;
        let row = row.ok_or(LocalFileError::UnknownRelease(release))?;
        let folders = folders.ok_or(LocalFileError::NoFolders)?;
        if !path_inside_library(&path, &folders.library) {
            return Err(LocalFileError::OutsideLibrary);
        }
        if !path.is_file() {
            return Err(LocalFileError::NoFile(path.display().to_string()));
        }
        let track = row
            .track(&position)
            .ok_or_else(|| LocalFileError::UnknownTrack(position.clone()))?;
        if let TrackOutcome::Filed { path: filed, .. } = &track.outcome {
            return if same_file(Path::new(filed), &path) {
                Ok(())
            } else {
                Err(LocalFileError::AlreadyFiled(position))
            };
        }
        // One file is one track: filing it twice would write the second title into the first track's file.
        if let Some((_, other, _)) = filed
            .iter()
            .find(|(_, _, filed)| holds([filed.as_path()], &path))
        {
            return Err(LocalFileError::FileInUse(other.clone()));
        }
        if by_name && !is_still_paired(&row, track, &path) {
            return Err(LocalFileError::NotAllowed(format!(
                "the file's name does not say that it is track {position}, \"{}\"; scan again: {}",
                track.title,
                path.display()
            )));
        }

        let patch = patch_for_track(
            &row.catalog.artist,
            &row.catalog.title,
            &row.catalog,
            &position.0,
            &track.title,
        );
        let tag_path = path.clone();
        tokio::task::spawn_blocking(move || FileTagWriter.apply(&tag_path, &patch))
            .await
            .map_err(|error| LocalFileError::Blocking(error.to_string()))?
            .map_err(|error| LocalFileError::Tag {
                path: path.display().to_string(),
                error: error.to_string(),
            })?;

        let file = self.read(next_file_id).await?;
        let album_folder = path
            .parent()
            .map(|folder| folder.to_string_lossy().into_owned())
            .ok_or_else(|| LocalFileError::NoFile(path.display().to_string()))?;
        self.handle(
            release,
            Input::LocalFileFiled {
                position,
                file,
                album_folder,
                path: path.to_string_lossy().into_owned(),
            },
            Origin::User,
        )
        .await
        .map_err(|error| LocalFileError::Refused(error.to_string()))?;
        Ok(())
    }
}

impl App {
    /// Clears a filed track whose path is missing or unusable, so the track is missing again. A track that is gone or
    /// not filed any more points at nothing, which is what was asked for.
    ///
    /// The finding comes from an earlier scan, so the file is looked at once more: a drive that was away then may be
    /// back now, and one that is away now makes every file look missing.
    pub async fn clear_stale_filed(
        &self,
        release: ReleaseId,
        position: Position,
    ) -> Result<(), LocalFileError> {
        self.clear_filing(release, position, None).await
    }

    /// Gives a file that several tracks are filed on to the one the user chose: the `others` become missing again, and
    /// the file gets the tags of the track that keeps it. The file itself stays.
    pub async fn keep_shared_file(
        &self,
        release: ReleaseId,
        position: Position,
        others: Vec<(ReleaseId, Position)>,
    ) -> Result<(), LocalFileError> {
        let row = self
            .read(move |conn| load_release(conn, release))
            .await?
            .ok_or(LocalFileError::UnknownRelease(release))?;
        let kept = filed_at(&row, &position)?.ok_or(LocalFileError::NotFiled(position.clone()))?;
        if !kept.is_file() {
            return Err(LocalFileError::NoFile(kept.display().to_string()));
        }
        for (of, at) in others {
            if (of, &at) != (release, &position) {
                self.clear_filing(of, at, Some(&kept)).await?;
            }
        }
        self.write_track_tags(release, position).await
    }

    /// `kept_by_another` is the file a chosen track keeps: only a filing on that very file is cleared. Without it, only
    /// a filing whose file is gone or cannot be read.
    async fn clear_filing(
        &self,
        release: ReleaseId,
        position: Position,
        kept_by_another: Option<&Path>,
    ) -> Result<(), LocalFileError> {
        let _files = self.file_locks().hold(release).await;
        let (row, settings) = self
            .read(move |conn| {
                let row = load_release(conn, release)?;
                Ok::<_, StoreError>((row, read_settings(conn)?))
            })
            .await?;
        let Some(TrackOutcome::Filed { path, .. }) = row
            .as_ref()
            .and_then(|row| row.track(&position))
            .map(|track| &track.outcome)
        else {
            return Ok(());
        };
        let path = PathBuf::from(path);
        let refused = match kept_by_another {
            Some(kept) if !same_file(kept, &path) => Some("the tracks no longer share this file"),
            None if read_audio(&path).is_some() => Some("the file is there and can be read"),
            _ => None,
        };
        if let Some(why) = refused {
            return Err(LocalFileError::NotAllowed(format!(
                "{why}; scan again: {}",
                path.display()
            )));
        }
        if let Some(folders) = settings.folders
            && !library_is_there(&folders.library)
        {
            return Err(LocalFileError::LibraryUnavailable(folders.library));
        }
        // Missing again means hunted again: Auto would download what the other app already has.
        if kept_by_another.is_none() && settings.library_handoff && !path.exists() {
            return Err(LocalFileError::NotAllowed(format!(
                "this file left the library, which is expected while another app manages your albums. To get the track \
                 again, choose \"Delete file from library\" in its menu on the release page: {}",
                path.display()
            )));
        }
        self.handle(release, Input::ClearStaleFile { position }, Origin::User)
            .await
            .map_err(|error| handle_refusal(&error))?;
        Ok(())
    }

    /// Renames a filed track's file to the title the store holds, points the store at the new name, and logs the move
    /// for the apps that hold the old path. `links` are the ones of [`Self::filed_links`].
    pub async fn rename_filed_track(
        &self,
        release: ReleaseId,
        position: Position,
        links: &FiledLinks,
        log: &Path,
    ) -> Result<Renamed, LocalFileError> {
        let _files = self.file_locks().hold(release).await;
        let row = self
            .read(move |conn| load_release(conn, release))
            .await?
            .ok_or(LocalFileError::UnknownRelease(release))?;
        let from = filed_at(&row, &position)?.ok_or(LocalFileError::NotFiled(position.clone()))?;
        // Until the store knows the new name, a filing in this folder would take it for a file of nobody.
        let _folder = self.hold_folder_of(&from).await;
        let filed = self.read(filed_rows).await?;
        let track = row
            .track(&position)
            .ok_or_else(|| LocalFileError::UnknownTrack(position.clone()))?;
        let others: Vec<PathBuf> = filed
            .into_iter()
            .filter(|(of, at, _)| (*of, at) != (release, &position))
            .map(|(_, _, path)| path)
            .collect();
        let (now, title, links) = (from.clone(), track.title.clone(), links.clone());
        // The disk is asked about many names, so not on the async threads.
        let to = tokio::task::spawn_blocking(move || {
            if !now.is_file() {
                return Err(LocalFileError::NoFile(now.display().to_string()));
            }
            // Another row on the same file would be left pointing at a name that is gone.
            if links.held_among(&others, &now) {
                return Err(LocalFileError::Referenced);
            }
            Ok(free_name(&now, &title, &others, &links))
        })
        .await
        .map_err(|error| LocalFileError::Blocking(error.to_string()))??;
        let Some(to) = to else {
            return Ok(Renamed {
                path: from,
                log_error: None,
            });
        };
        // Both names exist until the store knows the new one: whenever the app dies, the store's name is a file.
        let both = on_disk(&from, &to, add_name).await?;
        let stored = self
            .handle(
                release,
                Input::TrackRepathed {
                    position,
                    path: to.to_string_lossy().into_owned(),
                },
                Origin::User,
            )
            .await;
        if let Err(error) = stored {
            // The store still says the old name, so the file goes back to it.
            if both {
                on_disk(&to, &from, drop_name).await?;
            } else {
                on_disk(&to, &from, |to, from| StdLibraryFs.rename(to, from)).await?;
            }
            return Err(LocalFileError::Refused(error.to_string()));
        }
        // The track has its new name either way; an old name that stays is a copy the next scan lists.
        if both && let Err(error) = on_disk(&from, &to, drop_name).await {
            tracing::warn!(%error, "a renamed file kept its old name as well");
        }
        let log_error = path_log::log_rename(log, self.clock().now().0, &from, &to)
            .err()
            .map(|error| format!("writing {}: {error}", log.display()));
        Ok(Renamed {
            path: to,
            log_error,
        })
    }

    /// Writes the title/track tags the release says onto a filed file, without changing the store.
    pub async fn write_track_tags(
        &self,
        release: ReleaseId,
        position: Position,
    ) -> Result<(), LocalFileError> {
        let _files = self.file_locks().hold(release).await;
        let (row, filed) = self
            .read(move |conn| {
                Ok::<_, StoreError>((load_release(conn, release)?, filed_rows(conn)?))
            })
            .await?;
        let row = row.ok_or(LocalFileError::UnknownRelease(release))?;
        let track = row
            .track(&position)
            .ok_or_else(|| LocalFileError::UnknownTrack(position.clone()))?;
        let TrackOutcome::Filed { path, .. } = &track.outcome else {
            return Err(LocalFileError::NotFiled(position));
        };
        let patch = patch_for_track(
            &row.catalog.artist,
            &row.catalog.title,
            &row.catalog,
            &position.0,
            &track.title,
        );
        let path = PathBuf::from(path);
        if !path.is_file() {
            return Err(LocalFileError::NoFile(path.display().to_string()));
        }
        // One file has one title: writing this track's would take the other track's away.
        if used_by_another(&filed, &[(release, position.clone())], &path) {
            return Err(LocalFileError::Referenced);
        }
        let tag_path = path.clone();
        tokio::task::spawn_blocking(move || FileTagWriter.apply(&tag_path, &patch))
            .await
            .map_err(|error| LocalFileError::Blocking(error.to_string()))?
            .map_err(|error| LocalFileError::Tag {
                path: path.display().to_string(),
                error: error.to_string(),
            })?;
        Ok(())
    }
}

/// Whether the name of the file still says `track`. Another missing track whose very title it is comes first.
fn is_still_paired(release: &Release, track: &Track, path: &Path) -> bool {
    let (Some(folder), Some(name)) = (path.parent(), path.file_name()) else {
        return false;
    };
    let others = release
        .tracks
        .iter()
        .filter(|other| !other.outcome.is_filed() && other.position != track.position);
    let tracks: Vec<(String, String)> = std::iter::once(track)
        .chain(others)
        .map(|track| (track.position.0.clone(), track.title.clone()))
        .collect();
    let name = [name.to_string_lossy().into_owned()];
    missing_but_present(release.id, folder, &tracks, &name)
        .iter()
        .any(|found| found.position == track.position.0)
}

/// Which filed paths are links. Asking the disk about each one takes a while on a network share, so a run of renames
/// asks once.
#[derive(Debug, Clone)]
pub struct FiledLinks(Arc<HashSet<PathBuf>>);

impl FiledLinks {
    fn held_among(&self, paths: &[PathBuf], wanted: &Path) -> bool {
        let paths = paths.iter().map(PathBuf::as_path);
        holds_knowing(paths, wanted, |path| self.0.contains(path))
    }
}

impl App {
    pub async fn filed_links(&self) -> Result<FiledLinks, LocalFileError> {
        let filed = self.read(filed_rows).await?;
        let links = tokio::task::spawn_blocking(move || {
            let paths = filed.into_iter().map(|(_, _, path)| path);
            paths.filter(|path| path.is_symlink()).collect()
        });
        let links = links
            .await
            .map_err(|error| LocalFileError::Blocking(error.to_string()))?;
        Ok(FiledLinks(Arc::new(links)))
    }
}

/// Where [`App::rename_filed_track`] left the file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Renamed {
    pub path: PathBuf,
    /// The file moved but the row for other apps could not be written.
    pub log_error: Option<String>,
}

/// The name `title` gives the file at `from`, with a number when another file or another track has it. `None` when the
/// file already has that name: the encoding of an accent is not a difference anyone can see.
fn free_name(from: &Path, title: &str, others: &[PathBuf], links: &FiledLinks) -> Option<PathBuf> {
    let folder = from.parent()?;
    let current = from.file_name()?.to_string_lossy();
    let wanted = library_track_file_name(title, &current);
    let to = unique_file_name(folder, &wanted, |candidate| {
        path_key(candidate) != path_key(from) && has_another(candidate, from)
            || links.held_among(others, candidate)
    });
    (path_key(&to) != path_key(from)).then_some(to)
}

/// Whether a name belongs to something else than the file at `from`. On a volume that ignores case, "intro.flac" is
/// already there under the name "Intro.flac"; a link to the file is a thing of its own.
fn has_another(name: &Path, from: &Path) -> bool {
    let is_link = |path: &Path| std::fs::symlink_metadata(path).map(|meta| meta.is_symlink());
    is_link(name).is_ok_and(|link| link || is_link(from).unwrap_or(true) || !same_file(name, from))
}

/// One step of a rename, off the async threads.
async fn on_disk<T: Send + 'static>(
    from: &Path,
    to: &Path,
    step: impl FnOnce(&Path, &Path) -> std::io::Result<T> + Send + 'static,
) -> Result<T, LocalFileError> {
    let (source, target) = (from.to_path_buf(), to.to_path_buf());
    tokio::task::spawn_blocking(move || step(&source, &target))
        .await
        .map_err(|error| LocalFileError::Blocking(error.to_string()))?
        .map_err(|error| LocalFileError::Rename {
            path: from.display().to_string(),
            error: error.to_string(),
        })
}

/// Lexical containment first, then a resolved check for paths that exist: a stored `..` or a symlinked folder must
/// not let a delete leave the library root.
pub(super) fn path_inside_library(path: &Path, root: &Path) -> bool {
    if strip_root(path, root).is_none() {
        return false;
    }
    if !path.exists() {
        // Nothing will be unlinked; clearing a filing for a vanished path is still safe.
        return true;
    }
    match (path.canonicalize(), root.canonicalize()) {
        (Ok(path), Ok(root)) => strip_root(&path, &root).is_some(),
        _ => false,
    }
}

/// A completed transfer that has not been filed yet still owns the track: its file job would run after ours.
pub(super) fn blocked_by_transfer(release: &Release, position: &Position) -> bool {
    release.transfers.iter().any(|transfer| {
        &transfer.track == position && !matches!(transfer.state, TransferState::Failed(_))
    })
}

pub(super) fn handle_refusal(error: &HandleError) -> LocalFileError {
    match error {
        HandleError::Rejected(_) => LocalFileError::NotAllowed(error.to_string()),
        HandleError::UnknownRelease(_) | HandleError::Store(_) => {
            LocalFileError::Refused(error.to_string())
        }
    }
}
