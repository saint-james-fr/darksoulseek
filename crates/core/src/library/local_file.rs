//! Filing a file the folder already holds into a missing track.
//!
//! The library scan pairs a missing track with a file whose name starts with its position. This is the action that
//! makes such a pairing true: tag the file from the release's Discogs data, then file it through the release state.
//! Nothing is moved — the file is already in the release's folder — and the release handler remains the only writer.

use std::path::{Path, PathBuf};

use domain::{Input, Position, Release, ReleaseId, TrackOutcome, TransferState};

use crate::App;
use crate::jobs::Origin;
use crate::library::identity::{holds, strip_root};
use crate::library::{
    FileTagWriter, LibraryFs, StdLibraryFs, TagWriter, patch_for_track, read_audio,
};

use crate::release::HandleError;
use crate::release::store::{load_release, next_file_id};
use crate::settings::read_settings;
use crate::store::StoreError;

use super::unlink::{filed_rows, library_is_there};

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
    #[error("track {0} is already filed")]
    AlreadyFiled(Position),
    #[error("track {0} is already filed on this file")]
    FileInUse(Position),
    #[error("track {0} is not filed")]
    NotFiled(Position),
    #[error("the file is still referenced by a track")]
    Referenced,
    #[error("the library folder at {} is empty or not available; check that its drive is connected", .0.display())]
    LibraryUnavailable(PathBuf),
    #[error("deleting {path}: {error}")]
    Delete { path: String, error: String },
    #[error("logging the deletion to {}: {error}", path.display())]
    Log { path: PathBuf, error: String },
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
    /// Files `path` as `position` on `release`: the file is tagged with the release's catalog, then the release
    /// state marks the track filed and points at it.
    pub async fn file_local_file(
        &self,
        release: ReleaseId,
        position: Position,
        path: PathBuf,
    ) -> Result<(), LocalFileError> {
        let _files = self.file_locks().hold(release).await;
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
        if track.outcome.is_filed() {
            return Err(LocalFileError::AlreadyFiled(position));
        }
        // One file is one track: filing it twice would write the second title into the first track's file.
        if let Some((_, other, _)) = filed
            .iter()
            .find(|(_, _, filed)| holds([filed.as_path()], &path))
        {
            return Err(LocalFileError::FileInUse(other.clone()));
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
    /// Clears a filed track whose path is missing or unusable so the track is missing again.
    ///
    /// The finding comes from an earlier scan, so the file is looked at once more: a drive that was away then may be
    /// back now, and one that is away now makes every file look missing.
    pub async fn clear_stale_filed(
        &self,
        release: ReleaseId,
        position: Position,
    ) -> Result<(), LocalFileError> {
        let _files = self.file_locks().hold(release).await;
        let (row, folders) = self
            .read(move |conn| {
                let row = load_release(conn, release)?;
                let folders = read_settings(conn)?.folders;
                Ok::<_, StoreError>((row, folders))
            })
            .await?;
        let filed =
            row.as_ref()
                .and_then(|row| row.track(&position))
                .and_then(|track| match &track.outcome {
                    TrackOutcome::Filed { path, .. } => Some(PathBuf::from(path)),
                    TrackOutcome::Missing => None,
                });
        if let Some(path) = filed {
            if read_audio(&path).is_some() {
                return Err(LocalFileError::NotAllowed(format!(
                    "the file is there and can be read; scan again: {}",
                    path.display()
                )));
            }
            if let Some(folders) = folders
                && !library_is_there(&folders.library)
            {
                return Err(LocalFileError::LibraryUnavailable(folders.library));
            }
        }
        self.handle(release, Input::ClearStaleFile { position }, Origin::User)
            .await
            .map_err(|error| handle_refusal(&error))?;
        Ok(())
    }

    /// Renames a filed track's file to the title the store holds, and points the store at the new name.
    pub async fn rename_filed_track(
        &self,
        release: ReleaseId,
        position: Position,
    ) -> Result<String, LocalFileError> {
        let row = self
            .read(move |conn| load_release(conn, release))
            .await?
            .ok_or(LocalFileError::UnknownRelease(release))?;
        let track = row
            .track(&position)
            .ok_or_else(|| LocalFileError::UnknownTrack(position.clone()))?;
        let (_, current) = match &track.outcome {
            TrackOutcome::Filed { file, path } => (*file, path.clone()),
            TrackOutcome::Missing => {
                return Err(LocalFileError::NotFiled(position));
            }
        };
        let current_path = PathBuf::from(&current);
        if !current_path.is_file() {
            return Err(LocalFileError::NoFile(current));
        }
        let Some(folder) = current_path.parent() else {
            return Err(LocalFileError::NoFile(current));
        };
        let current_name = current_path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let desired = crate::library::library_track_file_name(&track.title, &current_name);
        let target = crate::library::unique_file_name(folder, &desired, |candidate| {
            candidate.exists() && candidate != current_path
        });
        if target == current_path {
            return Ok(current);
        }
        let from = current_path.clone();
        let to = target.clone();
        tokio::task::spawn_blocking(move || StdLibraryFs.rename(&from, &to))
            .await
            .map_err(|error| LocalFileError::Blocking(error.to_string()))?
            .map_err(|error| LocalFileError::Tag {
                path: current.clone(),
                error: error.to_string(),
            })?;
        let new_path = target.to_string_lossy().into_owned();
        self.handle(
            release,
            Input::TrackRepathed {
                position,
                path: new_path.clone(),
            },
            Origin::User,
        )
        .await
        .map_err(|error| LocalFileError::Refused(error.to_string()))?;
        Ok(new_path)
    }

    /// Writes the title/track tags the release says onto a filed file, without changing the store.
    pub async fn write_track_tags(
        &self,
        release: ReleaseId,
        position: Position,
    ) -> Result<(), LocalFileError> {
        let row = self
            .read(move |conn| load_release(conn, release))
            .await?
            .ok_or(LocalFileError::UnknownRelease(release))?;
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
