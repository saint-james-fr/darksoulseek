//! Manual search (P6): the three fields the user types, the optional Discogs link, and the answers Soulseek gives.
//!
//! A search writes nothing. Picking a result is what creates the "Other" release, and it downloads from the folder
//! the page showed rather than asking Soulseek again: answers differ between runs, so replaying the lookup could
//! download a different folder (or nothing) a minute after the user chose.

use dss_api::manual::{LookupDto, MatchDto};
use tauri::{AppHandle, State};

use super::{CommandError, emit};
use crate::ipc::Api;

/// Releases Discogs matches for these words, best first. Used by the link autocomplete and "not the release you
/// meant?".
#[tauri::command(rename_all = "camelCase")]
#[specta::specta]
pub(super) async fn search_discogs(
    api: State<'_, Api>,
    query: String,
    limit: Option<u32>,
) -> Result<Vec<MatchDto>, CommandError> {
    dss_api::manual::search_discogs(&api, query, limit).await
}

/// "Not the release you meant?" (story 13.3): swaps this release's catalog and tracklist for another Discogs
/// release, keeping the tracks already filed. Returns the release to open, which is the same row unless the pick is
/// a release the library already holds.
#[tauri::command(rename_all = "camelCase")]
#[specta::specta]
pub(super) async fn repick_manual_release(
    api: State<'_, Api>,
    release: u32,
    discogs_release: u32,
) -> Result<u32, CommandError> {
    dss_api::manual::repick_manual_release(&api, release, discogs_release).await
}

/// Use a matched Discogs release as metadata for an unlinked release: catalog, cover and track titles, without
/// linking it or changing what is downloaded. Returns how many filed files were retagged with the new values.
#[tauri::command(rename_all = "camelCase")]
#[specta::specta]
pub(super) async fn apply_discogs_metadata(
    api: State<'_, Api>,
    release: u32,
    discogs_release: u32,
) -> Result<u32, CommandError> {
    dss_api::manual::apply_discogs_metadata(&api, release, discogs_release).await
}

/// Asks Soulseek for the typed fields and returns what it answered, ranked. **Nothing is written**: no release exists
/// until a result is downloaded (P6).
///
/// The fields are sent apart because they mean different things: the artist and release title name the record, the
/// track (when given) narrows the search to one file. When a Discogs release is linked, its tracklist is what the
/// folders are judged against, and the results say which tracks each one holds.
#[tauri::command(rename_all = "camelCase")]
#[specta::specta]
pub(super) async fn lookup_soulseek(
    api: State<'_, Api>,
    handle: AppHandle,
    request_id: String,
    artist: String,
    title: String,
    track: String,
    discogs_release: Option<u32>,
) -> Result<LookupDto, CommandError> {
    dss_api::manual::lookup_soulseek(
        &api,
        request_id,
        artist,
        title,
        track,
        discogs_release,
        |progress| {
            emit(&handle, progress);
        },
    )
    .await
}

/// Downloads one result of a search: the folder becomes an "Other" release and its tracks are queued from it.
/// `positions` picks tracks (the catalog's, when a release was linked); empty downloads everything the folder holds.
///
/// No Discogs call and no second Soulseek search: the answer the page showed is the one downloaded, so this returns
/// quickly and the page can launch another at once.
#[tauri::command(rename_all = "camelCase")]
#[specta::specta]
pub(super) async fn download_suggestion(
    api: State<'_, Api>,
    search_id: u32,
    rank: u32,
    positions: Option<Vec<String>>,
) -> Result<u32, CommandError> {
    dss_api::manual::download_suggestion(&api, search_id, rank, positions).await
}

/// "Download anyway" on a result the strict download refused: the whole folder, without the title and length check.
#[tauri::command(rename_all = "camelCase")]
#[specta::specta]
pub(super) async fn download_suggestion_unverified(
    api: State<'_, Api>,
    search_id: u32,
    rank: u32,
) -> Result<u32, CommandError> {
    dss_api::manual::download_suggestion_unverified(&api, search_id, rank).await
}
