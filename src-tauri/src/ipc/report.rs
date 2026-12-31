//! The library reports: what a pass found, one markdown for a person and one JSON for a tool, one pair per run.
//!
//! They land in `<data>/reports/<kind>-<ms>.md|json`.

use dss_api::report::ReportFileDto;
use tauri::State;

use super::CommandError;
use crate::ipc::Api;

/// Every report on disk, newest first.
#[tauri::command]
#[specta::specta]
pub(super) async fn list_library_reports(
    api: State<'_, Api>,
) -> Result<Vec<ReportFileDto>, CommandError> {
    dss_api::report::list_library_reports(&api).await
}

/// Deletes every report, both kinds and both formats, and says how many runs that was.
#[tauri::command]
#[specta::specta]
pub(super) async fn clear_library_reports(api: State<'_, Api>) -> Result<u32, CommandError> {
    dss_api::report::clear_library_reports(&api).await
}

/// Copies one report to where the user chose to save it. The source is built from the report's own id, which must
/// parse as one of ours, so the page cannot aim this at a file outside the reports folder.
#[tauri::command]
#[specta::specta]
pub(super) async fn save_report_copy(
    api: State<'_, Api>,
    id: String,
    format: String,
    destination: String,
) -> Result<String, CommandError> {
    dss_api::report::save_report_copy(&api, id, format, destination).await
}

#[tauri::command]
#[specta::specta]
pub(super) async fn read_library_report(
    api: State<'_, Api>,
    id: String,
    format: String,
) -> Result<String, CommandError> {
    dss_api::report::read_library_report(&api, id, format).await
}
