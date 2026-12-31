//! Link an on-disk album folder (no filed tracks) to a Discogs release and file its audio.

use std::path::{Path, PathBuf};

use domain::{DiscogsId, Input, ListedRelease, Position, Scope, Timestamp, TrackOutcome};
use thiserror::Error;

use crate::App;
use crate::collection::Discogs;
use crate::jobs::Origin;
use crate::manual::ManualError;
use crate::release::HandleError;
use crate::release::store::load_release;
use crate::settings::read_settings;
use crate::store::StoreError;

use super::local_file::{LocalFileError, path_inside_library};
use super::tools::is_library_audio_name;
use super::track_title::{
    align_titles_either_way, file_key, file_key_of_title, match_titles_by_name,
};

#[derive(Debug, Error)]
pub enum OrphanAdoptError {
    #[error(transparent)]
    Manual(#[from] ManualError),
    #[error(transparent)]
    LocalFile(#[from] LocalFileError),
    #[error(transparent)]
    Handle(#[from] HandleError),
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error("{0}")]
    Refused(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OrphanAdoptOutcome {
    pub release_id: domain::ReleaseId,
    pub filed: u32,
    pub skipped: u32,
}

impl App {
    /// Creates or updates a release from Discogs, sets its shelf, then files audio already in `folder`.
    pub async fn adopt_orphan_folder(
        &self,
        discogs: &impl Discogs,
        discogs_id: DiscogsId,
        folder: PathBuf,
        scope: Scope,
    ) -> Result<OrphanAdoptOutcome, OrphanAdoptError> {
        let library_root = self
            .read(|conn| {
                read_settings(conn).map(|settings| settings.folders.map(|folders| folders.library))
            })
            .await?
            .ok_or(OrphanAdoptError::Refused(
                "library folders are not set".into(),
            ))?;
        if !folder.is_dir() {
            return Err(OrphanAdoptError::Refused(
                "folder is missing on disk".into(),
            ));
        }
        if !path_inside_library(&folder, &library_root) {
            return Err(OrphanAdoptError::Refused(
                "folder is outside the library root".into(),
            ));
        }
        let file_names = audio_file_names(&folder)?;
        if file_names.is_empty() {
            return Err(OrphanAdoptError::Refused(
                "folder has no audio files to file".into(),
            ));
        }

        let release_id = self.keep_manual_release(discogs, discogs_id).await?;

        if scope != Scope::Other {
            let now = self.clock().now();
            let row = self
                .read(move |conn| {
                    load_release(conn, release_id)?.ok_or(StoreError::Unsupported(
                        "release row missing after adopt".into(),
                    ))
                })
                .await?;
            let discogs = row.discogs.ok_or(OrphanAdoptError::Refused(
                "release has no Discogs id".into(),
            ))?;
            let listed = ListedRelease {
                discogs,
                scope,
                catalog: row.catalog.clone(),
                added_at: Some(Timestamp(now.0)),
            };
            self.handle(
                release_id,
                Input::ReleaseListed(Box::new(listed)),
                Origin::User,
            )
            .await?;
        }

        let row = self
            .read(move |conn| {
                load_release(conn, release_id)?.ok_or(StoreError::Unsupported(
                    "release row missing after adopt".into(),
                ))
            })
            .await?;

        let titles: Vec<String> = row.tracks.iter().map(|track| track.title.clone()).collect();
        let positions: Vec<Position> = row
            .tracks
            .iter()
            .map(|track| track.position.clone())
            .collect();
        let pairs = pair_files_to_positions(&folder, &file_names, &titles, &positions);

        let mut filed = 0u32;
        let mut skipped = 0u32;
        for (position, path) in pairs {
            let already = row
                .track(&position)
                .is_some_and(|track| matches!(track.outcome, TrackOutcome::Filed { .. }));
            if already {
                skipped += 1;
                continue;
            }
            match self.file_local_file(release_id, position, path).await {
                Ok(()) => filed += 1,
                Err(LocalFileError::AlreadyFiled(_) | LocalFileError::FileInUse(_)) => skipped += 1,
                Err(error) => return Err(error.into()),
            }
        }

        Ok(OrphanAdoptOutcome {
            release_id,
            filed,
            skipped,
        })
    }
}

fn audio_file_names(folder: &Path) -> Result<Vec<String>, OrphanAdoptError> {
    let read = std::fs::read_dir(folder)
        .map_err(|error| OrphanAdoptError::Refused(format!("reading folder: {error}")))?;
    let mut names: Vec<String> = read
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|t| t.is_file()))
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| is_library_audio_name(name))
        .collect();
    names.sort();
    Ok(names)
}

fn pair_files_to_positions(
    folder: &Path,
    file_names: &[String],
    titles: &[String],
    positions: &[Position],
) -> Vec<(Position, PathBuf)> {
    if file_names.is_empty() || titles.is_empty() || positions.len() != titles.len() {
        return Vec::new();
    }
    // The matcher compares folded keys: "01_paper_girl.flac" is "Paper Girl".
    let titles: Vec<String> = titles
        .iter()
        .map(|title| file_key_of_title(title))
        .collect();
    let file_keys: Vec<String> = file_names.iter().map(|name| file_key(name)).collect();
    let aligned = align_titles_either_way(&titles, &file_keys)
        .unwrap_or_else(|| match_titles_by_name(&titles, &file_keys));
    let mut out = Vec::new();
    for (file_index, title_index) in aligned.into_iter().enumerate() {
        let Some(title_index) = title_index else {
            continue;
        };
        if title_index >= positions.len() {
            continue;
        }
        let path = folder.join(&file_names[file_index]);
        if path.is_file() {
            out.push((positions[title_index].clone(), path));
        }
    }
    out
}
