use std::collections::BTreeMap;
use std::path::Path;

use super::{FiledTrack, filed_tracks, folder_key};
use crate::library::identity::{fold_key, same_file};
use crate::store::StoreError;

/// The files that several tracks are filed on, each with its tracks, and those tracks marked. A version before 2.6
/// could file two songs of one title on one file.
///
/// Nothing tells which of the songs the file holds, so no rule may rename it, tag it, delete it or keep it in place of
/// another copy. The user says which track it is.
pub(in crate::library) fn shared_files(tracks: &mut [FiledTrack]) -> Vec<Vec<FiledTrack>> {
    let mut folders = std::collections::HashMap::new();
    let mut by_name: BTreeMap<(String, String), Vec<usize>> = BTreeMap::new();
    for (index, track) in tracks.iter().enumerate() {
        let opened = track
            .path
            .is_symlink()
            .then(|| track.path.canonicalize().ok())
            .flatten();
        let path = opened.as_deref().unwrap_or(&track.path);
        let folder = path.parent().unwrap_or(Path::new("")).to_path_buf();
        let folder = folders
            .entry(folder)
            .or_insert_with_key(|folder| fold_key(&folder_key(folder)));
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        by_name
            .entry((folder.clone(), fold_key(&name)))
            .or_default()
            .push(index);
    }

    let mut shared = Vec::new();
    for mut group in by_name.into_values().filter(|group| group.len() > 1) {
        // A volume that tells cases apart can hold "Intro" and "INTRO": two files under one key.
        while let Some(&first) = group.first() {
            let (same, rest): (Vec<usize>, Vec<usize>) = group
                .into_iter()
                .partition(|&other| same_file(&tracks[first].path, &tracks[other].path));
            group = rest;
            if same.len() < 2 || !tracks[first].path.exists() {
                continue;
            }
            for &index in &same {
                tracks[index].shared = true;
            }
            shared.push(same.iter().map(|&index| tracks[index].clone()).collect());
        }
    }
    shared
}

impl crate::App {
    /// Every filed track, with the ones that share their file marked.
    pub async fn filed_tracks(&self) -> Result<Vec<FiledTrack>, StoreError> {
        self.filed_and_shared().await.map(|(tracks, _)| tracks)
    }

    /// [`Self::filed_tracks`] and what [`shared_files`] found in them.
    pub(in crate::library) async fn filed_and_shared(
        &self,
    ) -> Result<(Vec<FiledTrack>, Vec<Vec<FiledTrack>>), StoreError> {
        let mut tracks = self.read(filed_tracks).await?;
        // The disk is asked about each path, so not on the store's thread.
        tokio::task::spawn_blocking(move || {
            let shared = shared_files(&mut tracks);
            (tracks, shared)
        })
        .await
        .map_err(|error| StoreError::ReadPanicked(error.to_string()))
    }
}
