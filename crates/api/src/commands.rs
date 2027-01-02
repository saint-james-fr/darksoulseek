//! The one list of commands. Each shell expands it into its own transport, so a command cannot exist in one and not the
//! other, or answer under another name.

/// Hands the whole list to `$expand`, a macro of the calling shell.
///
/// A line is `kind module::command(argument: Type) -> Answer;`. The doc comment lands in the TypeScript bindings, and
/// the kind says how [`run_command!`](crate::run_command) calls the function.
#[macro_export]
macro_rules! commands {
    ($expand:ident) => {
        $expand! {
            call library::list_releases(request: $crate::library::ListRequest) -> $crate::library::LibraryPage;
            call release::list_active_transfers() -> Vec<$crate::release::ActiveTransferLineDto>;
            call release::get_release(release_id: u32) -> Option<$crate::release::ReleaseView>;
            /// Starts hunting: the release search is queued, and its state arrives as notices. A release whose tracks are all
            /// unticked has nothing to search for; Hunt means the user wants it, so those tracks are wanted first.
            call release::hunt_release(release_id: u32) -> ();
            /// Never hunt this release: every track is unwanted, and Auto ignores it until Unskip.
            call release::skip_release(release_id: u32) -> ();
            /// "Let's hunt": clear the skip, want every track, and start a hunt.
            call release::unskip_release(release_id: u32) -> ();
            /// Take back a Skip made just now, with the ticks and the hunt as the page showed them before it.
            call release::undo_skip(release_id: u32, wanted: Vec<String>, hunting: bool, paused: bool) -> ();
            /// Forget the release: remove it and everything the app stores about it. Files already filed stay on disk.
            call release::remove_release(release_id: u32) -> ();
            /// Replace on-disk cover art with the Discogs image for this release's library folder.
            call release::apply_discogs_cover_art(release_id: u32) -> $crate::release::CoverArtOutcomeDto;
            call release::scan_release_artwork(release_id: u32) -> $crate::release::ScanReleaseArtworkDto;
            /// Replace every filed file's embedded art (and `cover.jpg` when needed) with one scanned on-disk variant.
            call release::apply_on_disk_artwork_variant(
                release_id: u32,
                fingerprint: String,
            ) -> $crate::release::CoverArtOutcomeDto;
            /// Back to not hunted: queued searches are withdrawn, candidates already found stay.
            call release::stop_hunt(release_id: u32) -> ();
            /// Queue every wanted, missing track from the best ranked source.
            call release::download_best(release_id: u32) -> ();
            /// Queue downloads for these positions from the best source.
            call release::download_tracks(release_id: u32, positions: Vec<String>) -> ();
            /// The page's Download: the exact files it showed. `whole_release` records that the user asked for the album.
            call release::download_picks(
                release_id: u32,
                picks: Vec<$crate::release::PickDto>,
                whole_release: bool,
            ) -> ();
            /// "Search now" on one missing track: its search runs whatever wait it had (P8). A user click, so it also
            /// bypasses the automation window.
            call release::search_track_now(release_id: u32, position: String) -> ();
            /// Want or untick one track. Wanting clears a full-release skip; unticking the last wanted track skips the release.
            call release::set_track_wanted(release_id: u32, position: String, wanted: bool) -> ();
            /// Want one unticked track and hunt for it: start a release hunt, or force that track's search if already hunting.
            call release::hunt_track(release_id: u32, position: String) -> ();
            /// "Hunt these": the releases the user ticked in the list. Returns how many hunts started.
            ///
            /// A selected set is not a filter: the user picked rows, so the same command must work when the filter has changed or
            /// the rows are scattered across pages. Each id is decided on its own state, so one already hunted is skipped.
            call release::hunt_selected(release_ids: Vec<u32>) -> u32;
            /// Everything that asks for a person.
            call needs_you::get_needs_you() -> $crate::needs_you::NeedsYouView;
            /// Releases Discogs matches for these words, best first. Used by the link autocomplete and "not the release you
            /// meant?".
            call manual::search_discogs(query: String, limit: Option<u32>) -> Vec<$crate::manual::MatchDto>;
            /// One Discogs release by its id, for a release link pasted where its title goes.
            call manual::fetch_discogs_release(discogs_release: u32) -> $crate::manual::CatalogDto;
            /// "Not the release you meant?" (story 13.3): swaps this release's catalog and tracklist for another Discogs
            /// release, keeping the tracks already filed. Returns the release to open, which is the same row unless the pick is
            /// a release the library already holds.
            call manual::repick_manual_release(release: u32, discogs_release: u32) -> u32;
            /// Use a matched Discogs release as metadata for an unlinked release: catalog, cover and track titles, without
            /// linking it or changing what is downloaded. Returns how many filed files were retagged with the new values.
            call manual::apply_discogs_metadata(release: u32, discogs_release: u32) -> u32;
            /// Asks Soulseek for the typed fields and returns what it answered, ranked. **Nothing is written**: no release exists
            /// until a result is downloaded (P6).
            ///
            /// The fields are sent apart because they mean different things: the artist and release title name the record, the
            /// track (when given) narrows the search to one file. When a Discogs release is linked, its tracklist is what the
            /// folders are judged against, and the results say which tracks each one holds.
            stream manual::lookup_soulseek(
                request_id: String,
                artist: String,
                title: String,
                track: String,
                discogs_release: Option<u32>,
            ) -> $crate::manual::LookupDto;
            /// Downloads one result of a search: the folder becomes an "Other" release and its tracks are queued from it.
            /// `positions` picks tracks (the catalog's, when a release was linked); empty downloads everything the folder holds.
            ///
            /// No Discogs call and no second Soulseek search: the answer the page showed is the one downloaded, so this returns
            /// quickly and the page can launch another at once.
            call manual::download_suggestion(search_id: u32, rank: u32, positions: Option<Vec<String>>) -> u32;
            /// "Download anyway" on a result the strict download refused: the whole folder, without the title and length check.
            call manual::download_suggestion_unverified(search_id: u32, rank: u32) -> u32;
            /// Releases and tracks matching the typed words, best first.
            call palette::palette_hits(text: String, limit: Option<u32>) -> Vec<$crate::palette::PaletteHitDto>;
            /// The stages, the window, what blocks them, and what a pass would do.
            call auto::get_auto() -> $crate::auto::AutoView;
            /// The counts the Statistics page shows.
            call diagnostics::get_statistics() -> $crate::diagnostics::StatisticsView;
            /// Runs the integrity checks.
            call diagnostics::get_diagnostics() -> $crate::diagnostics::DiagnosticsView;
            /// The background queue as the Jobs page lists it: totals for the filters, and one row per release/kind/reason
            /// problem rather than one row per job.
            call diagnostics::get_jobs() -> $crate::diagnostics::JobsView;
            /// Deletes failed jobs. Queued and running work is untouched: this only clears the failed history a monitor shows.
            call diagnostics::clear_failed_jobs() -> u32;
            /// Rewrites the stored rollups the library list reads. Derived data only: no track, source or file is touched, and
            /// only releases whose rollup disagrees are written.
            call diagnostics::repair_rollups() -> $crate::diagnostics::RepairDto;
            /// What the app is doing right now and what it has been doing. `areas` and `level` filter the feed; an empty `areas`
            /// means every area.
            call diagnostics::get_live(
                areas: Vec<String>,
                level: Option<String>,
                limit: Option<u32>,
            ) -> $crate::diagnostics::LiveView;
            /// Every report on disk, newest first.
            call report::list_library_reports() -> Vec<$crate::report::ReportFileDto>;
            /// Deletes every report, both kinds and both formats, and says how many runs that was.
            call report::clear_library_reports() -> u32;
            /// Copies one report to where the user chose to save it. The source is built from the report's own id, which must
            /// parse as one of ours, so the page cannot aim this at a file outside the reports folder.
            call report::save_report_copy(id: String, format: String, destination: String) -> String;
            call report::read_library_report(id: String, format: String) -> String;
            /// Writes the diagnostics bundle to `<data dir>/diagnostics.txt` and returns where it went, so the page can offer to
            /// open the folder rather than pasting a wall of text.
            call diagnostics::write_diagnostics() -> String;
            /// Files the files behind `rows` into the missing tracks their names point at, one at a time.
            ///
            /// Filing tags the file and marks the track filed; it never moves it. The page chunks the list the same way it chunks
            /// a rename, so a long rescue list shows progress.
            call tools::file_tracks(rows: Vec<$crate::tools::BatchRowDto>) -> $crate::tools::BatchResultDto;
            /// Deletes a library file no track points at.
            call tools::delete_untracked(path: String) -> ();
            /// Deletes one filed track's file, appends it to the delete log, and returns the track to missing.
            call tools::delete_filed_track(release: u32, position: String) -> bool;
            /// Removes a row from a release, deleting and logging its file when the row is filed.
            call tools::remove_track(release: u32, position: String) -> ();
            /// Deletes every filed file of a release, logging each path. Returns how many files were removed.
            call tools::delete_release_files(release: u32) -> u32;
            /// Append-only delete/rename TSV for Rekordbox and other external libraries.
            call tools::read_library_path_log(kind: String) -> String;
            /// One maintenance scan: health findings and bulk plan, one saved report.
            stream tools::library_maintenance(release: Option<u32>) -> $crate::tools::MaintenanceDto;
            /// Hydrates a maintenance session from a saved report (newest on disk when the path is omitted).
            call tools::load_library_maintenance(json_path: Option<String>) -> $crate::tools::MaintenanceDto;
            /// Applies the bulk plan from a maintenance report JSON (no second scan).
            stream tools::apply_library_maintenance(
                json_path: String,
                options: $crate::tools::MaintenanceApplyOptions,
            ) -> $crate::tools::MaintenanceAppliedDto;
            /// Compares the store's tracklist with the linked Discogs pressing.
            call tools::check_tracklist(release: u32) -> $crate::tools::TracklistCheckDto;
            /// Makes the linked Discogs tracklist authoritative, carrying filed files to their new positions by title.
            call tools::refresh_tracklist(release: u32) -> ();
            /// Renames the files behind `rows`, one at a time, and reports every result.
            ///
            /// It goes through `rename_filed_track`, the one rename path: a free name is chosen first (`unique_file_name`) and the
            /// store is told the new path before the row is reported. The page sends chunks so it can show progress and stop
            /// between them, and one failure does not stop the rest. The log gets the moves that really happened, because it is
            /// what another app follows.
            call tools::rename_tracks(rows: Vec<$crate::tools::BatchRowDto>) -> $crate::tools::BatchResultDto;
            /// Clears a filed track whose library path is gone or unusable.
            call tools::clear_stale_filed(release: u32, position: String) -> ();
            /// Gives a file that several tracks use to `kept`: the `others` become missing again, and the file gets the tags of
            /// `kept`.
            call tools::keep_shared_file(
                kept: $crate::tools::AppliedTrackDto,
                others: Vec<$crate::tools::AppliedTrackDto>,
            ) -> ();
            /// Maps an orphan folder to a Discogs release and files its audio.
            call tools::adopt_orphan_folder(
                folder: String,
                discogs_release: u32,
                scope: $crate::library::ScopeDto,
            ) -> $crate::tools::AdoptOrphanFolderDto;
            /// Drops one duplicate copy after the user picked which path to keep.
            call tools::drop_duplicate_copy(release: u32, keeper_path: String, drop_path: String) -> ();
            /// Writes the release's title and track number into a filed file.
            call tools::write_track_tags(release: u32, position: String) -> ();
            /// Stops the running cleanup pass at its next file or folder. It writes nothing and its command reports
            /// `canceled: true`, so the page does not pretend a report exists.
            now tools::cancel_cleanup() -> ();
            /// Rewrites every filed path from the old library root to the new one. The files are assumed already moved (the
            /// user moved the folder); this only makes the store agree.
            call tools::repoint_library_root(from: String, to: String) -> u32;
            /// Saves the auto stages' library filter (story 7.2).
            call settings::save_auto_scope(scope: $crate::settings::AutoScopeDto) -> $crate::settings::SettingsDto;
            /// Saves the automation window (S11). Applies at the next claim, without a restart.
            call auto::save_schedule(schedule: $crate::auto::ScheduleDto) -> $crate::auto::AutoView;
            /// The counts the three danger-zone buttons are enabled by.
            call maintenance::get_running() -> $crate::maintenance::RunningDto;
            /// "Clear search queue": every hunt stops, the sources it found stay.
            call maintenance::clear_search_queue() -> $crate::maintenance::StoppedDto;
            /// "Cancel all downloads": every transfer in flight is cancelled on slskd.
            call maintenance::cancel_all_downloads() -> $crate::maintenance::StoppedDto;
            /// "Stop all automation": the stages off, the queue cleared, and the downloads when asked.
            call maintenance::stop_all_automation(cancel_downloads: bool) -> $crate::maintenance::StoppedDto;
            /// The connections table. The port is probed here rather than read, since only a request from outside tells the app
            /// whether peers can reach it; everything else is what the app already knows.
            call maintenance::get_connections() -> Vec<$crate::maintenance::ConnectionDto>;
            now maintenance::get_app_info() -> $crate::maintenance::AppInfoDto;
            /// Soft check against the published dist manifest. Offline or a bad body → `unknown`, never an error.
            call update::check_for_update() -> $crate::update::UpdateCheckDto;
            /// Releases the app is still handling: a failed track with automatic tries left. Not Needs you: nobody has to
            /// decide anything yet (10.3).
            call release::get_handling() -> Vec<$crate::release::HandlingRow>;
            /// Cancel the release's running downloads (story 6.2): the tracks go back to missing, and slskd stops them.
            call release::cancel_transfers(release_id: u32) -> ();
            /// Cancel one track's running download, leaving the release's other transfers alone.
            call release::cancel_transfer(release_id: u32, position: String) -> ();
            /// "Try now" on one release: the best source is queued again, whatever wait its tracks were on (10.1).
            call release::retry_release(release_id: u32) -> ();
            call settings::get_settings() -> $crate::settings::SettingsDto;
            /// Creates the folders that don't exist yet, then stores them.
            call settings::save_folders(folders: $crate::settings::FoldersDto) -> $crate::settings::SettingsDto;
            /// Another app takes the filed albums over: their missing files are no longer reported.
            call settings::save_library_handoff(on: bool) -> $crate::settings::SettingsDto;
            call settings::connect_discogs(token: String) -> $crate::settings::SettingsDto;
            call settings::disconnect_discogs() -> $crate::settings::SettingsDto;
            /// Queues a Discogs sync; `full` also refetches every tracklist. Releases arrive as notices.
            call settings::sync_discogs(full: bool) -> $crate::settings::SettingsDto;
            call settings::save_preferences(
                preferences: $crate::settings::PreferencesDto,
            ) -> $crate::settings::SettingsDto;
            call settings::finish_onboarding() -> $crate::settings::SettingsDto;
            /// The line the shell shows for Soulseek; `engine_changed` notices say when to ask again.
            now engine::get_engine_status() -> $crate::engine::EngineStatusDto;
            /// `confirmSwap` after the user agreed to sign the current account out; a blank password keeps the stored one
            /// for the same account.
            call engine::save_soulseek_account(
                username: String,
                password: String,
                confirm_swap: bool,
            ) -> $crate::settings::SettingsDto;
            call engine::use_external_engine(url: String, api_key: String) -> $crate::settings::SettingsDto;
            call engine::use_bundled_engine() -> $crate::settings::SettingsDto;
            /// Asks from outside whether peers can reach the Soulseek port (1.7).
            call engine::check_listen_port() -> $crate::engine::PortCheckDto;
            /// Whether there is anything to import, and how much, so the page can offer the button only when it would do
            /// something. Reading a database that is not there is not an error.
            call legacy::get_legacy_status() -> $crate::legacy::LegacyStatusDto;
            /// Imports today's app: releases, settings, the `.env`'s secrets, and the account, so the app opens
            /// on the migrated collection instead of on onboarding.
            call legacy::import_legacy() -> $crate::legacy::ImportedDto;
        }
    };
}

/// Runs one listed command by its kind: `call` is an async command, `now` answers at once and cannot fail, and `stream`
/// also sends events through `$send` while it works.
#[macro_export]
macro_rules! run_command {
    (call $command:path, $api:expr, [$($arg:ident),*], $send:expr) => {
        $command($api, $($arg),*).await
    };
    (now $command:path, $api:expr, [$($arg:ident),*], $send:expr) => {
        Ok::<_, $crate::CommandError>($command($api, $($arg),*))
    };
    (stream $command:path, $api:expr, [$($arg:ident),*], $send:expr) => {
        $command($api, $($arg,)* $send).await
    };
}
