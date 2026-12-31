//! Deleting library files. Every delete the app offers ends in [`App::unlink`], the one place that removes a song, so
//! one set of guards holds for all of them:
//!
//! - the library is there: an unmounted drive looks like a library whose files all vanished;
//! - the path is inside it, links and `..` resolved;
//! - no track is filed on the file except the ones the caller is about to clear;
//! - what was deleted is logged, for the apps that still hold the path.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use domain::{Input, Position, Release, ReleaseId, TrackOutcome};

use crate::App;
use crate::jobs::Origin;
use crate::release::store::load_release;
use crate::settings::read_settings;
use crate::store::StoreError;

use super::fs::{LibraryFs, StdLibraryFs};
use super::identity::{holds, path_key, same_file};
use super::intact::is_damaged;
use super::local_file::{LocalFileError, blocked_by_transfer, handle_refusal, path_inside_library};
use super::path_log;
use super::tools::{CopyCandidate, FiledTrack, duplicates, filed_tracks, still_a_copy};

/// What [`App::unlink`] did.
#[derive(Debug)]
struct Unlinked {
    /// `false` when the file was already gone.
    deleted: bool,
    /// The file is gone but its log row could not be written.
    log_error: Option<LocalFileError>,
}

impl Unlinked {
    /// The result of a delete once the store was told. A file that is gone while the rest failed is a partial delete.
    fn settle(self, state: Result<(), LocalFileError>) -> Result<(), LocalFileError> {
        match state.err().or(self.log_error) {
            None => Ok(()),
            Some(error) if self.deleted => Err(LocalFileError::Partial {
                deleted: 1,
                error: error.to_string(),
            }),
            Some(error) => Err(error),
        }
    }
}

impl App {
    /// Deletes one library file. `cleared` are the filings the caller clears afterwards; a file any other track is
    /// filed on is refused.
    async fn unlink(
        &self,
        path: &Path,
        cleared: &[(ReleaseId, Position)],
        log: &Path,
    ) -> Result<Unlinked, LocalFileError> {
        self.may_unlink(path, cleared).await?;
        let (target, log_file) = (path.to_path_buf(), log.to_path_buf());
        let at = self.clock().now().0;
        // Deleted and logged in one step that cannot be interrupted: a client that hangs up must not leave a deletion
        // no other app hears about.
        tokio::task::spawn_blocking(move || {
            match std::fs::metadata(&target) {
                Ok(meta) if meta.is_file() => StdLibraryFs.remove_file(&target)?,
                Ok(_) => return Err(std::io::Error::other("this is not a file")),
                Err(error)
                    if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) =>
                {
                    return Ok(Unlinked {
                        deleted: false,
                        log_error: None,
                    });
                }
                // The share failed to answer: that is not the same as the file being gone.
                Err(error) => return Err(error),
            }
            let log_error = path_log::log_delete(&log_file, at, &target)
                .err()
                .map(|error| LocalFileError::Log {
                    path: log_file,
                    error: error.to_string(),
                });
            Ok(Unlinked {
                deleted: true,
                log_error,
            })
        })
        .await
        .map_err(|error| LocalFileError::Blocking(error.to_string()))?
        .map_err(|error| LocalFileError::Delete {
            path: path.display().to_string(),
            error: error.to_string(),
        })
    }

    /// The guards of [`Self::unlink`], without the delete.
    async fn may_unlink(
        &self,
        path: &Path,
        cleared: &[(ReleaseId, Position)],
    ) -> Result<(), LocalFileError> {
        let (folders, filed) = self
            .read(|conn| {
                let folders = read_settings(conn)?.folders;
                Ok::<_, StoreError>((folders, filed_rows(conn)?))
            })
            .await?;
        let root = folders.ok_or(LocalFileError::NoFolders)?.library;
        if !library_is_there(&root) {
            return Err(LocalFileError::LibraryUnavailable(root));
        }
        if !path_inside_library(path, &root) {
            return Err(LocalFileError::OutsideLibrary);
        }
        let others = filed
            .iter()
            .filter(|(release, position, _)| {
                !cleared
                    .iter()
                    .any(|(of, at)| of == release && at == position)
            })
            .map(|(_, _, path)| path.as_path());
        if holds(others, path) {
            return Err(LocalFileError::Referenced);
        }
        Ok(())
    }

    /// Whether files were filed in the library and none of them is there: its drive is away, and a file written now
    /// would be hidden once it is back.
    pub(crate) async fn library_is_away(
        &self,
        library: &dyn LibraryFs,
        root: &Path,
    ) -> Result<bool, StoreError> {
        if library_is_there(root) {
            return Ok(false);
        }
        let mut filed = self
            .read(filed_rows)
            .await?
            .into_iter()
            .map(|(_, _, path)| path)
            .filter(|path| path.starts_with(root))
            .peekable();
        Ok(filed.peek().is_some() && !filed.any(|path| library.exists(&path)))
    }

    async fn release_row(&self, release: ReleaseId) -> Result<Release, LocalFileError> {
        self.read(move |conn| load_release(conn, release))
            .await?
            .ok_or(LocalFileError::UnknownRelease(release))
    }

    async fn clear_deleted(
        &self,
        release: ReleaseId,
        positions: Vec<Position>,
    ) -> Result<(), LocalFileError> {
        self.handle(
            release,
            Input::FiledFilesDeleted { positions },
            Origin::User,
        )
        .await
        .map(drop)
        .map_err(|error| handle_refusal(&error))
    }

    /// Deletes one filed track's file, logs the path, and clears the filing so the track is missing again.
    ///
    /// The file is unlinked first; even if the log then fails the filing is still cleared, so a broken data folder
    /// cannot leave the store pointing at a file that is already gone.
    pub async fn delete_filed_track(
        &self,
        release: ReleaseId,
        position: Position,
        log: &Path,
    ) -> Result<(), LocalFileError> {
        let _files = self.file_locks().hold(release).await;
        let row = self.release_row(release).await?;
        let path = filed_at(&row, &position)?.ok_or(LocalFileError::NotFiled(position.clone()))?;
        refuse_while_transferring(&row, &position)?;
        let unlinked = self
            .unlink(&path, &[(release, position.clone())], log)
            .await?;
        let state = self.clear_deleted(release, vec![position]).await;
        unlinked.settle(state)
    }

    /// Removes a row from the release. A filed track's file is deleted and logged first; a missing row is just dropped.
    pub async fn remove_track(
        &self,
        release: ReleaseId,
        position: Position,
        log: &Path,
    ) -> Result<(), LocalFileError> {
        let _files = self.file_locks().hold(release).await;
        let row = self.release_row(release).await?;
        let unlinked = match filed_at(&row, &position)? {
            Some(path) => {
                refuse_while_transferring(&row, &position)?;
                self.unlink(&path, &[(release, position.clone())], log)
                    .await?
            }
            None => Unlinked {
                deleted: false,
                log_error: None,
            },
        };
        let state = self
            .handle(
                release,
                Input::RemoveTrack {
                    position,
                    file: unlinked.deleted,
                },
                Origin::User,
            )
            .await
            .map(drop)
            .map_err(|error| handle_refusal(&error));
        unlinked.settle(state)
    }

    /// Deletes every filed file of a release, logging each path and clearing the filing. Returns how many files were
    /// actually deleted (a path already gone is cleared without a log row).
    pub async fn delete_release_files(
        &self,
        release: ReleaseId,
        log: &Path,
    ) -> Result<u32, LocalFileError> {
        let _files = self.file_locks().hold(release).await;
        let row = self.release_row(release).await?;
        let filed: Vec<(Position, PathBuf)> = filed_files(&row);
        let positions: Vec<(ReleaseId, Position)> = filed
            .iter()
            .map(|(position, _)| (release, position.clone()))
            .collect();
        // Refuse the whole action before deleting anything if one path is unsafe, referenced elsewhere, or busy.
        for (position, path) in &filed {
            refuse_while_transferring(&row, position)?;
            self.may_unlink(path, &positions).await?;
        }
        let mut cleared = Vec::new();
        let mut deleted = 0_u32;
        let mut first_error = None;
        for (position, path) in filed {
            match self.unlink(&path, &positions, log).await {
                Ok(unlinked) => {
                    deleted = deleted.saturating_add(u32::from(unlinked.deleted));
                    first_error = first_error.or(unlinked.log_error);
                    cleared.push(position);
                }
                Err(error) => {
                    first_error = first_error.or(Some(error));
                    break;
                }
            }
        }
        if !cleared.is_empty()
            && let Err(error) = self.clear_deleted(release, cleared).await
        {
            first_error = Some(error);
        }
        match first_error {
            None => Ok(deleted),
            Some(error) if deleted > 0 => Err(LocalFileError::Partial {
                deleted,
                error: error.to_string(),
            }),
            Some(error) => Err(error),
        }
    }

    /// Deletes a file in the library that no track points at (the scan's untracked list), logging it for the apps
    /// holding the old path.
    pub async fn delete_untracked(&self, path: PathBuf, log: &Path) -> Result<(), LocalFileError> {
        let unlinked = self.unlink(&path, &[], log).await?;
        if !unlinked.deleted {
            return Err(LocalFileError::NoFile(path.display().to_string()));
        }
        unlinked.settle(Ok(()))
    }

    /// Drops one duplicate copy: deletes `drop`, then clears every track of the release that was filed on it.
    ///
    /// The page showed a group from an earlier scan, so the group is found again here: both files must still be copies
    /// of one track, and the one that stays must still play.
    pub async fn drop_duplicate_copy(
        &self,
        release: ReleaseId,
        keeper: &Path,
        drop: PathBuf,
        log: &Path,
    ) -> Result<(), LocalFileError> {
        let _files = self.file_locks().hold(release).await;
        let row = self.release_row(release).await?;
        let filed = self.read(filed_tracks).await?;
        let (keep, gone) = (keeper.to_path_buf(), drop.clone());
        tokio::task::spawn_blocking(move || {
            let filed: Vec<FiledTrack> = filed
                .into_iter()
                .filter(|track| track.release == release)
                .collect();
            may_drop(&filed, &keep, &gone)
        })
        .await
        .map_err(|error| LocalFileError::Blocking(error.to_string()))??;

        let positions: Vec<Position> = filed_files(&row)
            .into_iter()
            .filter(|(_, path)| same_file(path, &drop))
            .map(|(position, _)| position)
            .collect();
        for position in &positions {
            refuse_while_transferring(&row, position)?;
        }
        let cleared: Vec<_> = positions
            .iter()
            .map(|position| (release, position.clone()))
            .collect();
        let unlinked = self.unlink(&drop, &cleared, log).await?;
        let state = self.clear_deleted(release, positions).await;
        unlinked.settle(state)
    }

    /// Deletes one copy a saved report listed. The report may be days old, so it is only a request: the file must still
    /// be a copy by today's rules, of a file that is filed and still plays, and no track may be filed on it. `false`
    /// when an earlier run or the user already deleted it.
    pub async fn delete_listed_copy(
        &self,
        candidate: &CopyCandidate,
        log: &Path,
    ) -> Result<bool, LocalFileError> {
        // Asked first: with the drive away every copy looks deleted.
        self.may_unlink(&candidate.path, &[]).await?;
        let folder = candidate.path.parent().map(path_key);
        let known: Vec<FiledTrack> = self
            .read(filed_tracks)
            .await?
            .into_iter()
            .filter(|track| track.path.parent().map(path_key) == folder)
            .collect();
        let path = candidate.path.clone();
        let there = tokio::task::spawn_blocking(move || {
            if path.try_exists().is_ok_and(|there| !there) {
                return Ok::<_, LocalFileError>(false);
            }
            let known: Vec<&FiledTrack> = known.iter().collect();
            let kept = still_a_copy(&path, &known).ok_or_else(|| {
                LocalFileError::NotAllowed(
                    "the library changed since the scan and this is no longer a copy; scan again"
                        .into(),
                )
            })?;
            refuse_damaged(&kept.kept)?;
            Ok(true)
        })
        .await
        .map_err(|error| LocalFileError::Blocking(error.to_string()))??;
        if there {
            let unlinked = self.unlink(&candidate.path, &[], log).await?;
            unlinked.settle(Ok(()))?;
        }
        Ok(there)
    }
}

/// Whether `drop` may go because `keeper` holds the same track.
fn may_drop(filed: &[FiledTrack], keeper: &Path, drop: &Path) -> Result<(), LocalFileError> {
    for path in [keeper, drop] {
        if !path.is_file() {
            return Err(LocalFileError::NoFile(path.display().to_string()));
        }
    }
    if same_file(keeper, drop) {
        return Err(LocalFileError::NotAllowed(
            "both paths are the same file".into(),
        ));
    }
    let one_track = duplicates(filed).iter().any(|group| {
        let paths = || group.copies.iter().map(|copy| copy.path.as_path());
        holds(paths(), keeper) && holds(paths(), drop)
    });
    if !one_track {
        return Err(LocalFileError::NotAllowed(
            "these files are not two copies of one track; scan again".into(),
        ));
    }
    refuse_damaged(keeper)
}

fn refuse_damaged(kept: &Path) -> Result<(), LocalFileError> {
    if is_damaged(kept) == Some(true) {
        return Err(LocalFileError::NotAllowed(format!(
            "the copy to keep is damaged: {}",
            kept.display()
        )));
    }
    Ok(())
}

fn refuse_while_transferring(row: &Release, position: &Position) -> Result<(), LocalFileError> {
    if blocked_by_transfer(row, position) {
        return Err(LocalFileError::NotAllowed(format!(
            "track {position} is still downloading; cancel it first"
        )));
    }
    Ok(())
}

/// The path a track is filed at, `None` when it is missing.
fn filed_at(row: &Release, position: &Position) -> Result<Option<PathBuf>, LocalFileError> {
    let track = row
        .track(position)
        .ok_or_else(|| LocalFileError::UnknownTrack(position.clone()))?;
    Ok(match &track.outcome {
        TrackOutcome::Filed { path, .. } => Some(PathBuf::from(path)),
        TrackOutcome::Missing => None,
    })
}

fn filed_files(row: &Release) -> Vec<(Position, PathBuf)> {
    row.tracks
        .iter()
        .filter_map(|track| match &track.outcome {
            TrackOutcome::Filed { path, .. } => Some((track.position.clone(), path.into())),
            TrackOutcome::Missing => None,
        })
        .collect()
}

/// Every filing in the store, as `(release, position, path)`.
pub(super) fn filed_rows(
    conn: &rusqlite::Connection,
) -> Result<Vec<(ReleaseId, Position, PathBuf)>, StoreError> {
    let mut statement = conn.prepare_cached(
        "SELECT release_id, position, filed_path FROM tracks
         WHERE outcome = 'filed' AND filed_path IS NOT NULL",
    )?;
    let rows = statement
        .query_map([], |row| {
            Ok((
                ReleaseId(row.get(0)?),
                Position(row.get(1)?),
                PathBuf::from(row.get::<_, String>(2)?),
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

/// Whether the library folder is really there. The folder a drive is mounted on stays when the drive goes, empty, and
/// then every filed file looks deleted.
pub(super) fn library_is_there(root: &Path) -> bool {
    std::fs::read_dir(root).is_ok_and(|entries| {
        entries
            .flatten()
            .any(|entry| !entry.file_name().to_string_lossy().starts_with('.'))
    })
}
