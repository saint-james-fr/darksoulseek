//! The maintenance hub's bulk commands over real files: a saved report is a request, and the library may have changed
//! since it was written.
#![cfg(test)]
#![expect(
    clippy::disallowed_methods,
    reason = "the library files are real: what happens to them is the behavior under test"
)]

use std::fs;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

use domain::{FileId, Input, Position, ReleaseId, TrackOutcome};
use dss_api::library_maintenance::{
    MaintenanceApplyOptions, apply_library_maintenance, library_maintenance,
    load_library_maintenance,
};
use dss_api::settings::{FoldersDto, save_folders, save_library_handoff};
use dss_api::tools::{
    AppliedTrackDto, BatchRowDto, MaintenanceAppliedDto, read_library_path_log, rename_tracks,
};
use dss_api::{Api, CommandError, Ports};
use dss_core::engine::PortCheck;
use dss_core::jobs::Origin;
use dss_testkit::{World, release_tracks};

#[derive(Debug)]
struct NoPort;

impl Ports for NoPort {
    fn check<'a>(&'a self, _port: u16) -> Pin<Box<dyn Future<Output = PortCheck> + Send + 'a>> {
        unreachable!("maintenance never checks a port")
    }
}

const EVERYTHING: MaintenanceApplyOptions = MaintenanceApplyOptions {
    retag: true,
    delete_copies: true,
    clear_stale_refs: true,
};

const NOTHING: MaintenanceApplyOptions = MaintenanceApplyOptions {
    retag: false,
    delete_copies: false,
    clear_stale_refs: false,
};

struct Library {
    world: World,
    api: Api<(), (), ()>,
    release: ReleaseId,
    album: PathBuf,
    log: PathBuf,
    _data: tempfile::TempDir,
}

fn song(path: &Path) {
    fs::create_dir_all(path.parent().expect("a folder")).expect("the folder");
    let status = Command::new("ffmpeg")
        .args(["-v", "error", "-y", "-f", "lavfi", "-i"])
        .arg("sine=frequency=440:duration=5")
        .arg(path)
        .status()
        .expect("ffmpeg runs");
    assert!(status.success(), "generated {}", path.display());
}

/// How many files were tagged, deleted and cleared.
fn counts(applied: &MaintenanceAppliedDto) -> (usize, usize, usize) {
    (
        applied.tagged.len(),
        applied.deleted.len(),
        applied.cleared.len(),
    )
}

impl Library {
    fn new(tracks: &[(&str, &str)]) -> Self {
        let mut world = World::new();
        let release = world.sync(&release_tracks(2001, "Broadcast - Tender Buttons", tracks));
        let data = tempfile::tempdir().expect("a data folder");
        let api = Api {
            app: world.app().clone(),
            paths: dss_runtime::Paths::daemon(data.path()),
            discogs: Arc::new(()),
            engine: Arc::new(()),
            connect: (),
            port: Arc::new(NoPort),
            build: dss_api::Build {
                version: "2.1.0".to_owned(),
                channel: dss_api::update::UpdateChannel::ServerGhcr,
            },
        };
        let album = world.library_root().join("Broadcast - Tender Buttons");
        let log = data.path().join("library-deletes.tsv");
        Self {
            world,
            api,
            release,
            album,
            log,
            _data: data,
        }
    }

    fn filed(&mut self, position: &str, name: &str) -> PathBuf {
        let path = self.album.join(name);
        song(&path);
        self.world
            .handle(
                self.release,
                Input::LocalFileFiled {
                    position: Position(position.to_owned()),
                    file: FileId(i64::try_from(name.len()).expect("short")),
                    album_folder: self.album.to_string_lossy().into_owned(),
                    path: path.to_string_lossy().into_owned(),
                },
                Origin::User,
            )
            .expect("filed");
        path
    }

    fn filed_at(&self, position: &str) -> Option<PathBuf> {
        let view = self.world.view(self.release);
        let track = view
            .tracks
            .iter()
            .find(|track| track.position.0 == position)
            .expect("the track");
        match &track.outcome {
            TrackOutcome::Filed { path, .. } => Some(PathBuf::from(path)),
            TrackOutcome::Missing => None,
        }
    }

    /// Scans, and returns the saved report and how many deletions it proposes.
    fn scan(&self) -> (String, u32) {
        let scan = self
            .world
            .block_on(library_maintenance(&self.api, None, |_| {}))
            .expect("the scan runs");
        (scan.json_path, scan.deletions)
    }

    fn apply(&self, report: String) -> MaintenanceAppliedDto {
        self.try_apply(report, EVERYTHING).expect("the pass runs")
    }

    fn try_apply(
        &self,
        report: String,
        options: MaintenanceApplyOptions,
    ) -> Result<MaintenanceAppliedDto, CommandError> {
        self.world.block_on(apply_library_maintenance(
            &self.api,
            report,
            options,
            |_| {},
        ))
    }

    fn delete_track(&self, position: &str) {
        self.world
            .block_on(self.world.app().delete_filed_track(
                self.release,
                Position(position.to_owned()),
                &self.log,
            ))
            .expect("deleted");
    }
}

#[test]
fn a_pass_tags_the_files_and_deletes_the_worse_copy() {
    let mut library = Library::new(&[("A1", "Paper Girl")]);
    let kept = library.filed("A1", "Paper Girl.flac");
    let copy = library.album.join("01 Paper Girl.mp3");
    song(&copy);
    let (report, deletions) = library.scan();
    assert_eq!(deletions, 1);

    let applied = library.apply(report);

    assert_eq!(counts(&applied), (1, 1, 0));
    assert_eq!(applied.failed, Vec::<String>::new());
    assert!(kept.exists() && !copy.exists());
    assert_eq!(library.filed_at("A1"), Some(kept));
    // The files the pass wrote are not read again by the next scan.
    let (report, deletions) = library.scan();
    assert_eq!(deletions, 0);
    assert_eq!(library.apply(report).tagged, []);
}

#[test]
fn an_old_report_never_deletes_the_last_copy() {
    let mut library = Library::new(&[("A1", "Paper Girl")]);
    let kept = library.filed("A1", "Paper Girl.flac");
    let copy = library.album.join("01 Paper Girl.mp3");
    song(&copy);
    library.scan();
    library.delete_track("A1");
    // The page opened again shows the report from before.
    let again = library
        .world
        .block_on(load_library_maintenance(&library.api, None))
        .expect("the saved report");
    assert_eq!(again.deletions, 1);

    let applied = library.apply(again.json_path);

    assert_eq!(applied.deleted, Vec::<String>::new());
    assert_eq!(applied.failed.len(), 1, "{:?}", applied.failed);
    assert!(!kept.exists() && copy.exists());
}

#[test]
fn an_old_report_never_deletes_a_file_filed_since() {
    let mut library = Library::new(&[("A1", "Paper Girl")]);
    library.filed("A1", "Paper Girl.flac");
    let copy = library.album.join("01 Paper Girl.mp3");
    song(&copy);
    let (report, _) = library.scan();
    library.delete_track("A1");
    library
        .world
        .block_on(library.world.app().file_local_file(
            library.release,
            Position("A1".into()),
            copy.clone(),
        ))
        .expect("the copy is the track now");

    let applied = library.apply(report);

    assert_eq!(applied.deleted, Vec::<String>::new());
    assert!(copy.exists());
    assert_eq!(library.filed_at("A1"), Some(copy));
}

#[test]
fn a_report_made_while_files_were_away_clears_nothing_once_they_are_back() {
    let mut library = Library::new(&[("A1", "Paper Girl"), ("A2", "Microscopic Blue")]);
    let first = library.filed("A1", "Paper Girl.flac");
    let second = library.filed("A2", "Microscopic Blue.flac");
    song(&library.world.library_root().join("Other/Song.flac"));
    let away = library.world.library_root().with_file_name("away");
    fs::rename(&library.album, &away).expect("moved out");
    let (report, _) = library.scan();
    fs::rename(&away, &library.album).expect("moved back");

    let applied = library.apply(report);

    assert_eq!((applied.cleared.len(), applied.failed.len()), (0, 2));
    assert_eq!(library.filed_at("A1"), Some(first));
    assert_eq!(library.filed_at("A2"), Some(second));
}

#[test]
fn a_scan_is_refused_while_the_library_drive_is_away() {
    let mut library = Library::new(&[("A1", "Paper Girl")]);
    library.filed("A1", "Paper Girl.flac");
    let (before, _) = library.scan();
    let root = library.world.library_root();
    fs::rename(&root, root.with_file_name("away")).expect("unmounted");

    for mountpoint in [false, true] {
        if mountpoint {
            fs::create_dir(&root).expect("the empty folder a drive is mounted on");
        }
        library.world.advance(Duration::from_mins(1));
        let refused = library
            .world
            .block_on(library_maintenance(&library.api, None, |_| {}));
        let Err(CommandError::Invalid { message }) = refused else {
            panic!("the scan ran: {refused:?}");
        };
        assert!(message.contains("check that its drive is connected"));
    }
    // Nothing was saved, so the page still opens on the last real scan.
    let opened = library
        .world
        .block_on(load_library_maintenance(&library.api, None))
        .expect("the scan from before");
    assert_eq!(opened.json_path, before);
    assert_eq!(opened.health.summary.missing_file, 0);
}

#[test]
fn a_drive_that_goes_during_the_scan_leaves_no_report() {
    let mut library = Library::new(&[("A1", "Paper Girl")]);
    library.filed("A1", "Paper Girl.flac");
    let root = library.world.library_root();

    let refused =
        library
            .world
            .block_on(library_maintenance(&library.api, None, move |progress| {
                if progress.phase == "health" {
                    fs::rename(&root, root.with_file_name("away")).expect("unmounted");
                }
            }));

    assert!(matches!(refused, Err(CommandError::Invalid { .. })));
    let opened = library
        .world
        .block_on(load_library_maintenance(&library.api, None));
    assert!(opened.is_err(), "nothing was saved: {opened:?}");
}

#[test]
fn a_file_that_is_gone_is_not_a_file_to_tag() {
    let mut library = Library::new(&[("A1", "Paper Girl"), ("A2", "Microscopic")]);
    library.filed("A1", "Paper Girl.flac");
    let gone = library.filed("A2", "Microscopic.flac");
    fs::remove_file(gone).expect("deleted by hand");

    let scan = library
        .world
        .block_on(library_maintenance(&library.api, None, |_| {}))
        .expect("the scan runs");

    assert_eq!(scan.health.summary.missing_file, 1);
    assert_eq!(scan.tag_changes, 1);
}

#[test]
fn every_rename_is_logged_once() {
    let mut library = Library::new(&[("A1", "Paper Girl"), ("A2", "Microscopic")]);
    let files = [
        ("A1", library.filed("A1", "01 wrong.flac")),
        ("A2", library.filed("A2", "02 also wrong.flac")),
    ];
    let release = u32::try_from(library.release.0).expect("a small id");
    let rename = |rows: &[(&str, PathBuf)]| {
        let rows = rows.iter().map(|(position, path)| BatchRowDto {
            release,
            position: (*position).into(),
            path: path.to_string_lossy().into_owned(),
        });
        let batch = library
            .world
            .block_on(rename_tracks(&library.api, rows.collect()))
            .expect("renamed");
        assert_eq!((batch.failed.len(), batch.log_error), (0, None));
        batch.done.len()
    };

    assert_eq!(rename(&files[..1]), 1);
    // The first row has its name by now: nothing moves, so nothing is logged for it.
    assert_eq!(rename(&files), 2);

    let log = library
        .world
        .block_on(read_library_path_log(&library.api, "renames".into()))
        .expect("the log");
    assert_eq!(log.lines().count(), 3, "a header and two moves: {log}");
}

#[test]
fn each_part_of_a_pass_runs_only_when_it_is_asked_for() {
    let mut library = Library::new(&[("A1", "Paper Girl"), ("A2", "Microscopic")]);
    library.filed("A1", "Paper Girl.flac");
    let gone = library.filed("A2", "Microscopic.flac");
    let copy = library.album.join("01 Paper Girl.mp3");
    song(&copy);
    fs::remove_file(&gone).expect("deleted by hand");
    let (report, _) = library.scan();
    let did = |options| {
        let applied = library
            .try_apply(report.clone(), options)
            .expect("the pass runs");
        assert_eq!(applied.failed, Vec::<String>::new());
        counts(&applied)
    };

    assert_eq!(did(NOTHING), (0, 0, 0));
    assert!(copy.exists());
    assert_eq!(library.filed_at("A2"), Some(gone));
    assert_eq!(
        did(MaintenanceApplyOptions {
            clear_stale_refs: true,
            ..NOTHING
        }),
        (0, 0, 1)
    );
    assert_eq!(
        did(MaintenanceApplyOptions {
            delete_copies: true,
            ..NOTHING
        }),
        (0, 1, 0)
    );
    assert_eq!(
        did(MaintenanceApplyOptions {
            retag: true,
            ..NOTHING
        }),
        (1, 0, 0)
    );
}

#[test]
fn a_pass_tags_only_the_files_its_report_lists() {
    let mut library = Library::new(&[("A1", "Paper Girl"), ("A2", "Microscopic")]);
    library.filed("A1", "Paper Girl.flac");
    let (report, _) = library.scan();
    let since = library.filed("A2", "Microscopic.flac");
    let before = fs::read(&since).expect("the file");

    assert_eq!(library.apply(report).tagged.len(), 1);
    assert_eq!(fs::read(&since).expect("the file"), before);
}

#[test]
fn the_page_opens_on_the_newest_scan_of_the_whole_library() {
    let mut library = Library::new(&[("A1", "Paper Girl")]);
    library.filed("A1", "Paper Girl.flac");
    let open = |library: &Library| {
        library
            .world
            .block_on(load_library_maintenance(&library.api, None))
            .map(|loaded| loaded.json_path)
    };
    let scan_one_release = |library: &mut Library| {
        library.world.advance(Duration::from_mins(1));
        let release = u32::try_from(library.release.0).expect("a small id");
        library
            .world
            .block_on(library_maintenance(&library.api, Some(release), |_| {}))
            .expect("the scan runs");
    };

    assert!(open(&library).is_err(), "nothing was scanned yet");
    scan_one_release(&mut library);
    assert!(open(&library).is_err(), "one release is not the library");
    library.world.advance(Duration::from_mins(1));
    let (full, _) = library.scan();
    scan_one_release(&mut library);

    assert_eq!(open(&library).expect("the full scan"), full);
}

#[test]
fn only_a_report_in_the_data_folder_is_run() {
    let mut library = Library::new(&[("A1", "Paper Girl")]);
    library.filed("A1", "Paper Girl.flac");
    let (report, _) = library.scan();
    let elsewhere = tempfile::tempdir().expect("a folder");
    let name = Path::new(&report).file_name().expect("a name");
    let copy = elsewhere.path().join(name);
    fs::copy(&report, &copy).expect("a copy with the same name");

    for path in [copy, elsewhere.path().join("maintenance-1.json")] {
        let refused = library.try_apply(path.to_string_lossy().into_owned(), EVERYTHING);
        assert!(matches!(refused, Err(CommandError::Invalid { .. })));
    }
    assert_eq!(
        library.apply(report).tagged.len(),
        1,
        "the real one still runs"
    );
}

#[test]
fn a_pass_names_what_it_settled_and_leaves_what_failed_in_the_plan() {
    let tracks = [("A1", "Paper Girl"), ("A2", "Microscopic"), ("A3", "Echo")];
    let mut library = Library::new(&tracks);
    library.filed("A1", "Paper Girl.flac");
    let broken = library.filed("A2", "Microscopic.flac");
    let (report, _) = library.scan();
    fs::write(&broken, b"no longer audio").expect("the file is damaged");

    let applied = library.apply(report.clone());

    let at = |position: &str| AppliedTrackDto {
        release: u32::try_from(library.release.0).expect("a small id"),
        position: position.into(),
    };
    assert_eq!(applied.tagged, [at("A1")]);
    assert_eq!((applied.tag_changes_left, applied.failed.len()), (1, 1));
    // Run again, the file already done is not work left.
    let again = library.apply(report.clone());
    assert_eq!((again.tagged, again.tag_changes_left), (vec![], 1));
    let untouched = library.try_apply(report, NOTHING).expect("the pass runs");
    assert_eq!(untouched.tag_changes_left, 2);
}

#[test]
fn a_pass_names_the_references_it_cleared_when_another_was_refused() {
    let tracks = [("A1", "Paper Girl"), ("A2", "Microscopic"), ("A3", "Echo")];
    let mut library = Library::new(&tracks);
    let files = [
        library.filed("A1", "Paper Girl.flac"),
        library.filed("A2", "Microscopic.flac"),
        library.filed("A3", "Echo.flac"),
    ];
    song(&library.album.join("Something else.flac"));
    for file in &files {
        fs::remove_file(file).expect("deleted by hand");
    }
    let (report, _) = library.scan();
    song(&files[0]);

    let applied = library.apply(report);

    let cleared: Vec<_> = applied.cleared.iter().map(|row| &row.position).collect();
    assert_eq!(cleared, ["A2", "A3"]);
    assert_eq!(applied.failed.len(), 1);
}

#[test]
fn a_copy_deleted_since_the_scan_is_not_work_left() {
    let mut library = Library::new(&[("A1", "Paper Girl")]);
    library.filed("A1", "Paper Girl.flac");
    let copies = ["01 Paper Girl.mp3", "Paper Girl (1).mp3"].map(|name| library.album.join(name));
    for copy in &copies {
        song(copy);
    }
    let (report, deletions) = library.scan();
    assert_eq!(deletions, 2);
    fs::remove_file(&copies[0]).expect("deleted by hand");

    let applied = library.apply(report.clone());
    assert_eq!(applied.failed, Vec::<String>::new());
    assert_eq!(applied.deleted, [copies[1].to_string_lossy()]);
    assert_eq!(applied.deletions_left, 0);

    // With the drive away every copy looks deleted, and none of them is done.
    let root = library.world.library_root();
    fs::rename(&root, root.with_file_name("away")).expect("unmounted");
    let refused = library.apply(report);
    assert_eq!((refused.deletions_left, refused.deleted.len()), (2, 0));
}

#[test]
fn files_another_app_took_over_are_counted_not_reported() {
    let mut library = Library::new(&[("A1", "Paper Girl"), ("A2", "Microscopic")]);
    let taken = library.filed("A1", "Paper Girl.flac");
    let damaged = library.filed("A2", "Microscopic.flac");
    fs::remove_file(&taken).expect("moved to the other app");
    fs::write(&damaged, b"not audio").expect("damaged");
    let (report, _) = library.scan();
    let set = |on| {
        library
            .world
            .block_on(save_library_handoff(library.world.app(), on))
            .expect("saved");
    };
    let open = || {
        library
            .world
            .block_on(load_library_maintenance(&library.api, None))
            .expect("the saved report")
    };

    set(true);

    // The report from before the switch, then a new one.
    for scan in [open(), {
        library.scan();
        open()
    }] {
        assert_eq!(scan.handed_over, 1);
        assert_eq!(scan.health.summary.missing_file, 0);
        let classes: Vec<_> = scan.health.rows.iter().map(|row| &row.class).collect();
        assert_eq!(classes, ["unreadable"]);
    }
    // The damaged file goes too before the old report runs: it must not be hunted again either.
    fs::remove_file(&damaged).expect("moved to the other app");
    let applied = library.apply(report);
    assert_eq!(applied.cleared, []);
    assert_eq!(library.filed_at("A1"), Some(taken));
    assert_eq!(library.filed_at("A2"), Some(damaged));

    set(false);
    let again = open();
    assert_eq!(
        (again.handed_over, again.health.summary.missing_file),
        (0, 1)
    );
}

#[test]
fn a_library_emptied_by_hand_can_be_scanned() {
    let mut library = Library::new(&[("A1", "Paper Girl")]);
    library.filed("A1", "Paper Girl.flac");
    library
        .world
        .block_on(save_library_handoff(library.world.app(), true))
        .expect("saved, and the folder is marked");
    fs::remove_dir_all(&library.album).expect("emptied");

    let scan = library
        .world
        .block_on(library_maintenance(&library.api, None, |_| {}))
        .expect("the scan runs");

    assert_eq!((scan.handed_over, scan.health.rows.len()), (1, 0));
}

/// The albums are in the other app, so the new folder is empty: it must not be taken for an unplugged drive.
#[test]
fn a_new_library_folder_is_ready_when_another_app_has_the_albums() {
    let mut library = Library::new(&[("A1", "Paper Girl")]);
    library.filed("A1", "Paper Girl.flac");
    let world = &library.world;
    let old = world.library_root();
    let new = old.with_file_name("new-library");
    let text = |path: &Path| path.to_str().expect("utf-8 fixture path").to_owned();
    world
        .block_on(save_library_handoff(world.app(), true))
        .expect("saved");

    let folders = world.folders();
    world
        .block_on(save_folders(
            world.app(),
            FoldersDto {
                downloads: text(&folders.downloads),
                incomplete: text(&folders.incomplete),
                library: text(&new),
                shared: None,
            },
        ))
        .expect("the folder is saved");
    world
        .block_on(world.app().repoint_library_root(&old, &new))
        .expect("the filed paths follow");

    let scan = world
        .block_on(library_maintenance(&library.api, None, |_| {}))
        .expect("the scan runs");
    assert_eq!((scan.handed_over, scan.health.rows.len()), (1, 0));
}
