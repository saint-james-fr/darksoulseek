//! The webview's contract: commands, their DTOs and the notice event. `just bindings` turns this module into
//! `web/src/shared/ipc/bindings.ts`; `just check` fails when the two differ.

use dss_api::manual::LookupProgress;
use dss_api::notice::{Event, Notice};
use dss_api::tools::MaintenanceProgress;
use serde::Serialize;
use specta::datatype::DataType;
use specta::{Type, Types};
use tauri::{AppHandle, Wry};
use tauri_specta::{Builder, Event as _, collect_commands, collect_events};
use tracing::warn;

mod auto;
mod diagnostics;
mod engine;
mod legacy;
mod library;
mod maintenance;
mod manual;
mod needs_you;
mod palette;
mod release;
mod report;
mod settings;
mod tools;

/// An event of `dss-api` on Tauri's bridge: that crate knows nothing of Tauri, and this one cannot implement a Tauri
/// trait on its types.
#[derive(Debug, Clone, Serialize)]
pub(crate) struct Emitted<E>(E);

impl<E: Event> Type for Emitted<E> {
    fn definition(types: &mut Types) -> DataType {
        E::definition(types)
    }
}

impl<E: Event> tauri_specta::Event for Emitted<E> {
    const NAME: &'static str = E::NAME;
}

/// Sends one event to the webview. A failure is logged: nobody is waiting for the answer.
pub(crate) fn emit<E: Event>(handle: &AppHandle, event: E) {
    if let Err(failure) = Emitted(event).emit(handle) {
        warn!(%failure, event = E::NAME, "could not send an event to the webview");
    }
}

pub use dss_api::CommandError;

/// What every Tauri command takes: the same surface the daemon's HTTP routes call.
pub(crate) type Api = dss_api::Api<crate::AppDiscogs, crate::AppEngine, crate::AppConnect>;

pub fn builder() -> Builder<Wry> {
    Builder::<Wry>::new()
        .commands(collect_commands![
            library::list_releases,
            release::list_active_transfers,
            release::get_release,
            release::hunt_release,
            release::skip_release,
            release::unskip_release,
            release::undo_skip,
            release::remove_release,
            release::apply_discogs_cover_art,
            release::scan_release_artwork,
            release::apply_on_disk_artwork_variant,
            release::stop_hunt,
            release::download_best,
            release::download_tracks,
            release::download_picks,
            release::search_track_now,
            release::set_track_wanted,
            release::hunt_track,
            release::hunt_selected,
            needs_you::get_needs_you,
            manual::search_discogs,
            manual::repick_manual_release,
            manual::apply_discogs_metadata,
            manual::lookup_soulseek,
            manual::download_suggestion,
            manual::download_suggestion_unverified,
            palette::palette_hits,
            auto::get_auto,
            diagnostics::get_statistics,
            diagnostics::get_diagnostics,
            diagnostics::get_jobs,
            diagnostics::clear_failed_jobs,
            diagnostics::repair_rollups,
            diagnostics::get_live,
            report::list_library_reports,
            report::clear_library_reports,
            report::save_report_copy,
            report::read_library_report,
            diagnostics::write_diagnostics,
            tools::file_local_file,
            tools::file_tracks,
            tools::delete_untracked,
            tools::delete_filed_track,
            tools::remove_track,
            tools::delete_release_files,
            tools::read_library_path_log,
            tools::library_maintenance,
            tools::load_library_maintenance,
            tools::apply_library_maintenance,
            tools::check_tracklist,
            tools::refresh_tracklist,
            tools::rename_track,
            tools::rename_tracks,
            tools::clear_stale_filed,
            tools::adopt_orphan_folder,
            tools::drop_duplicate_copy,
            tools::write_track_tags,
            tools::cancel_cleanup,
            tools::repoint_library_root,
            settings::save_auto_scope,
            auto::save_schedule,
            maintenance::get_running,
            maintenance::clear_search_queue,
            maintenance::cancel_all_downloads,
            maintenance::stop_all_automation,
            maintenance::get_connections,
            maintenance::get_app_info,
            maintenance::check_for_update,
            release::get_handling,
            release::cancel_transfers,
            release::cancel_transfer,
            release::retry_release,
            settings::get_settings,
            settings::save_folders,
            settings::connect_discogs,
            settings::disconnect_discogs,
            settings::sync_discogs,
            settings::save_preferences,
            settings::finish_onboarding,
            engine::get_engine_status,
            engine::save_soulseek_account,
            engine::use_external_engine,
            engine::use_bundled_engine,
            engine::check_listen_port,
            legacy::get_legacy_status,
            legacy::import_legacy,
        ])
        .events(collect_events![
            Emitted<Notice>,
            Emitted<LookupProgress>,
            Emitted<MaintenanceProgress>
        ])
        .disable_serde_phases()
        .mocks()
}
