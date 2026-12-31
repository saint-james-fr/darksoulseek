//! Actions on the files behind a library page: every one that deletes, moves, files or clears, with the case it must
//! refuse beside the case it must do. The files are real audio, because lengths and damage decide.
#![expect(
    clippy::disallowed_methods,
    reason = "the fixture files are real: what happens to them is the behavior under test"
)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use domain::{FileId, Input, Position, ReleaseId, TrackOutcome};
use dss_core::jobs::Origin;
use dss_core::library::LocalFileError;
use dss_core::library::audit::AuditClass;
use dss_core::library::scan::LibraryScan;
use dss_core::library::tools::{CopyCandidate, CopyReason};
use dss_testkit::{World, release_tracks};

struct Shelf {
    world: World,
    release: ReleaseId,
    album: PathBuf,
    log: PathBuf,
}

fn song(path: &Path, secs: u32) {
    fs::create_dir_all(path.parent().expect("a folder")).expect("the folder");
    let status = Command::new("ffmpeg")
        .args(["-v", "error", "-y", "-f", "lavfi", "-i"])
        .arg(format!("sine=frequency=440:duration={secs}"))
        .arg(path)
        .status()
        .expect("ffmpeg runs");
    assert!(status.success(), "generated {path:?}");
}

fn at(position: &str) -> Position {
    Position(position.to_owned())
}

fn file_on(world: &mut World, release: ReleaseId, position: &str, path: &Path) {
    let number = i64::try_from(position.len()).expect("short") * 100 + release.0;
    world
        .handle(
            release,
            Input::LocalFileFiled {
                position: at(position),
                file: FileId(number),
                album_folder: path
                    .parent()
                    .expect("a folder")
                    .to_string_lossy()
                    .into_owned(),
                path: path.to_string_lossy().into_owned(),
            },
            Origin::User,
        )
        .expect("the filing is stored");
}

impl Shelf {
    fn new(tracks: &[(&str, &str)]) -> Self {
        let mut world = World::new();
        let release = world.sync(&release_tracks(2001, "Broadcast - Tender Buttons", tracks));
        let album = world.library_root().join("Broadcast - Tender Buttons");
        fs::create_dir_all(&album).expect("the album");
        let log = world
            .library_root()
            .parent()
            .expect("a parent")
            .join("library-deletes.tsv");
        Self {
            world,
            release,
            album,
            log,
        }
    }

    /// Writes a song into the album folder without telling the store.
    fn on_disk(&self, name: &str, secs: u32) -> PathBuf {
        let path = self.album.join(name);
        song(&path, secs);
        path
    }

    /// A song in the album folder that `position` is filed on.
    fn filed(&mut self, position: &str, name: &str, secs: u32) -> PathBuf {
        let path = self.on_disk(name, secs);
        file_on(&mut self.world, self.release, position, &path);
        path
    }

    fn filed_at(&self, position: &str) -> Option<PathBuf> {
        let view = self.world.view(self.release);
        let track = view
            .tracks
            .iter()
            .find(|track| track.position == at(position))
            .expect("the track");
        match &track.outcome {
            TrackOutcome::Filed { path, .. } => Some(PathBuf::from(path)),
            TrackOutcome::Missing => None,
        }
    }

    fn drop_copy(&self, keeper: &Path, drop: &Path) -> Result<(), LocalFileError> {
        self.world.block_on(self.world.app().drop_duplicate_copy(
            self.release,
            keeper,
            drop.to_path_buf(),
            &self.log,
        ))
    }

    fn delete_untracked(&self, path: &Path) -> Result<(), LocalFileError> {
        self.world.block_on(
            self.world
                .app()
                .delete_untracked(path.to_path_buf(), &self.log),
        )
    }

    fn delete_listed(&self, path: &Path, kept: &Path) -> Result<bool, LocalFileError> {
        let candidate = CopyCandidate {
            path: path.to_path_buf(),
            kept: kept.to_path_buf(),
            why: CopyReason::LossyCopy,
        };
        self.world
            .block_on(self.world.app().delete_listed_copy(&candidate, &self.log))
    }

    fn logged(&self) -> usize {
        fs::read_to_string(&self.log).map_or(0, |text| text.lines().count().saturating_sub(1))
    }

    fn scan(&self) -> LibraryScan {
        let scan = self.world.app().scan_library(None, || false, |_, _, _| {});
        let found = self.world.block_on(scan).expect("the library is there");
        found.expect("nobody stopped it")
    }

    /// Another release with a track of its own filed on `path`.
    fn filed_by_another_release(&mut self, path: &Path) {
        let other = self
            .world
            .sync(&release_tracks(2002, "Various - Hits", &[("9", "Hit")]));
        file_on(&mut self.world, other, "9", path);
    }
}

// --- dropping one copy of a duplicate ---

#[test]
fn dropping_a_copy_deletes_that_file_and_keeps_the_other() {
    let mut shelf = Shelf::new(&[("A1", "Paper Girl"), ("1", "Paper Girl")]);
    let keeper = shelf.filed("A1", "Paper Girl.flac", 5);
    let extra = shelf.filed("1", "01 Paper Girl.flac", 5);

    shelf.drop_copy(&keeper, &extra).expect("the copy goes");

    assert!(keeper.exists() && !extra.exists());
    assert_eq!(shelf.filed_at("A1"), Some(keeper));
    assert_eq!(shelf.filed_at("1"), None);
    assert_eq!(shelf.logged(), 1);
}

#[test]
fn a_copy_is_only_dropped_for_a_copy_of_the_same_track() {
    let mut shelf = Shelf::new(&[
        ("A1", "Paper Girl"),
        ("1", "Paper Girl"),
        ("A2", "Etude 1"),
        ("A3", "Etude 2"),
    ]);
    let paper = shelf.filed("A1", "Paper Girl.flac", 5);
    let paper_copy = shelf.filed("1", "01 Paper Girl.flac", 5);
    let first = shelf.filed("A2", "Etude 1.flac", 5);
    let second = shelf.filed("A3", "Etude 2.flac", 5);

    // A keeper from another group, then two tracks that only look alike.
    for (keeper, gone) in [(&first, &paper), (&first, &paper_copy), (&first, &second)] {
        let refused = shelf.drop_copy(keeper, gone);
        assert!(
            matches!(refused, Err(LocalFileError::NotAllowed(_))),
            "{refused:?}"
        );
        assert!(gone.exists());
    }
    assert_eq!(shelf.logged(), 0);
}

#[test]
fn a_copy_another_release_uses_is_not_dropped() {
    let mut shelf = Shelf::new(&[("A1", "Paper Girl"), ("1", "Paper Girl")]);
    let keeper = shelf.filed("A1", "Paper Girl.flac", 5);
    let extra = shelf.filed("1", "01 Paper Girl.flac", 5);
    shelf.filed_by_another_release(&extra);

    let refused = shelf.drop_copy(&keeper, &extra);

    assert!(matches!(refused, Err(LocalFileError::Referenced)));
    assert!(extra.exists());
    assert_eq!(shelf.filed_at("1"), Some(extra), "the filing stands too");
}

#[test]
fn one_file_under_two_spellings_is_not_a_copy_of_itself() {
    let mut shelf = Shelf::new(&[("A1", "Intro Blue"), ("1", "INTRO BLUE")]);
    let file = shelf.filed("A1", "Intro Blue.flac", 5);
    let shouted = shelf.album.join("INTRO BLUE.flac");
    if !shouted.exists() {
        // A case-sensitive volume: reach the same file through a link instead.
        fs::hard_link(&file, &shouted).expect("the link");
    }
    file_on(&mut shelf.world, shelf.release, "1", &shouted);

    let refused = shelf.drop_copy(&file, &shouted);

    assert!(
        matches!(refused, Err(LocalFileError::NotAllowed(_))),
        "{refused:?}"
    );
    assert!(file.exists());
}

#[test]
fn a_copy_stays_while_the_file_to_keep_is_gone_or_damaged() {
    let mut shelf = Shelf::new(&[("A1", "Paper Girl"), ("1", "Paper Girl")]);
    let keeper = shelf.filed("A1", "Paper Girl.flac", 9);
    let extra = shelf.filed("1", "01 Paper Girl.flac", 9);

    // The header still says nine seconds.
    let bytes = fs::read(&keeper).expect("read");
    fs::write(&keeper, &bytes[..bytes.len() / 2]).expect("cut");
    let refused = shelf.drop_copy(&keeper, &extra);
    assert!(
        matches!(refused, Err(LocalFileError::NotAllowed(_))),
        "{refused:?}"
    );

    fs::remove_file(&keeper).expect("gone");
    let refused = shelf.drop_copy(&keeper, &extra);
    assert!(matches!(refused, Err(LocalFileError::NoFile(_))));
    assert!(extra.exists());
}

#[test]
fn two_tracks_of_one_title_are_never_copies_of_each_other() {
    let mut shelf = Shelf::new(&[("A1", "Untitled"), ("B1", "Untitled"), ("1", "Untitled")]);
    let first = shelf.filed("A1", "Untitled.flac", 5);
    let second = shelf.filed("B1", "Untitled (2).flac", 6);
    // It repeats A1 or B1, and nothing says which.
    let either = shelf.filed("1", "Untitled (3).flac", 5);
    // The bulk plan deletes without asking for each file.
    let lossy = shelf.on_disk("Untitled (2).mp3", 5);

    let found = shelf.scan();
    assert_eq!(found.duplicates, []);
    assert_eq!(found.plan.deletions(), 0, "{:?}", found.plan);

    for (keeper, gone) in [(&first, &second), (&second, &first), (&first, &either)] {
        let refused = shelf.drop_copy(keeper, gone);
        assert!(
            matches!(refused, Err(LocalFileError::NotAllowed(_))),
            "{refused:?}"
        );
    }
    let refused = shelf.delete_listed(&lossy, &first);
    assert!(
        matches!(refused, Err(LocalFileError::NotAllowed(_))),
        "{refused:?}"
    );
    assert_eq!(shelf.names().len(), 4);
}

#[test]
fn a_copy_of_a_title_that_stands_twice_must_say_which_one_it_is() {
    // B1 was never downloaded, so only the tracklist knows of it.
    let mut shelf = Shelf::new(&[("A1", "Untitled"), ("B1", "Untitled")]);
    let kept = shelf.filed("A1", "Untitled.flac", 5);
    shelf.on_disk("Untitled (2).mp3", 5);
    shelf.on_disk("B1 Untitled.mp3", 5);
    shelf.on_disk("01 Untitled.mp3", 5);
    let copy = shelf.on_disk("A1 Untitled.mp3", 5);

    let found = shelf.scan();

    let planned: Vec<_> = found
        .plan
        .releases
        .iter()
        .flat_map(|release| &release.candidates)
        .map(|candidate| (&candidate.path, &candidate.kept))
        .collect();
    assert_eq!(planned, [(&copy, &kept)]);
}

// --- copies a saved report lists ---

#[test]
fn a_listed_copy_goes_while_its_better_file_is_there() {
    let mut shelf = Shelf::new(&[("A1", "Paper Girl")]);
    let kept = shelf.filed("A1", "Paper Girl.flac", 5);
    let copy = shelf.on_disk("01 Paper Girl.mp3", 5);

    shelf.delete_listed(&copy, &kept).expect("the copy goes");

    assert!(kept.exists() && !copy.exists());
    assert_eq!(shelf.logged(), 1);
}

#[test]
fn a_listed_copy_stays_once_it_is_the_last_one() {
    // The better file was deleted since the scan.
    let mut shelf = Shelf::new(&[("A1", "Paper Girl")]);
    let kept = shelf.filed("A1", "Paper Girl.flac", 5);
    let copy = shelf.on_disk("01 Paper Girl.mp3", 5);
    fs::remove_file(&kept).expect("gone");
    let refused = shelf.delete_listed(&copy, &kept);
    assert!(
        matches!(refused, Err(LocalFileError::NotAllowed(_))),
        "{refused:?}"
    );
    assert!(copy.exists());

    // It is there, but it does not play to the end.
    let kept = shelf.on_disk("Paper Girl.flac", 5);
    let bytes = fs::read(&kept).expect("read");
    fs::write(&kept, &bytes[..bytes.len() / 2]).expect("cut");
    let refused = shelf.delete_listed(&copy, &kept);
    assert!(
        matches!(refused, Err(LocalFileError::NotAllowed(_))),
        "{refused:?}"
    );
    assert!(copy.exists());

    // It plays, but no track is filed on it any more.
    let kept = shelf.on_disk("Paper Girl.flac", 5);
    shelf
        .world
        .handle(
            shelf.release,
            Input::FiledFilesDeleted {
                positions: vec![at("A1")],
            },
            Origin::User,
        )
        .expect("cleared");
    let refused = shelf.delete_listed(&copy, &kept);
    assert!(
        matches!(refused, Err(LocalFileError::NotAllowed(_))),
        "{refused:?}"
    );
    assert!(copy.exists());
}

#[test]
fn a_listed_copy_stays_once_a_track_is_filed_on_it() {
    let mut shelf = Shelf::new(&[("A1", "Paper Girl"), ("1", "Paper Girl")]);
    let kept = shelf.filed("A1", "Paper Girl.flac", 5);
    let copy = shelf.filed("1", "01 Paper Girl.mp3", 5);

    let refused = shelf.delete_listed(&copy, &kept);

    assert!(matches!(refused, Err(LocalFileError::Referenced)));
    assert!(copy.exists());
}

// --- untracked files ---

#[test]
fn an_untracked_file_is_deleted_and_logged() {
    let mut shelf = Shelf::new(&[("A1", "Paper Girl")]);
    shelf.filed("A1", "Paper Girl.flac", 5);
    let stray = shelf.on_disk("Bonus.flac", 5);

    shelf.delete_untracked(&stray).expect("deleted");

    assert!(!stray.exists());
    assert_eq!(shelf.logged(), 1);
    assert!(matches!(
        shelf.delete_untracked(&stray),
        Err(LocalFileError::NoFile(_))
    ));
}

#[test]
fn a_filed_file_is_never_deleted_as_untracked_however_its_name_is_spelled() {
    let mut shelf = Shelf::new(&[("A1", "D\u{e9}j\u{e0} Vu")]);
    let filed = shelf.filed("A1", "D\u{e9}j\u{e0} Vu.flac", 5);
    let decomposed = shelf.album.join("De\u{301}ja\u{300} Vu.flac");
    if !decomposed.exists() {
        // A volume that keeps both spellings apart: a second file, still too close to a filed one to delete.
        fs::copy(&filed, &decomposed).expect("the second spelling");
    }

    for path in [&filed, &decomposed] {
        let refused = shelf.delete_untracked(path);
        assert!(
            matches!(refused, Err(LocalFileError::Referenced)),
            "{refused:?}"
        );
        assert!(path.exists());
    }

    let shouted = shelf.album.join("D\u{c9}J\u{c0} VU.flac");
    if shouted.exists() {
        assert!(matches!(
            shelf.delete_untracked(&shouted),
            Err(LocalFileError::Referenced)
        ));
    }
}

#[cfg(unix)]
#[test]
fn the_song_behind_a_filed_link_is_neither_untracked_nor_deleted() {
    let mut shelf = Shelf::new(&[("A1", "Paper Girl")]);
    // In its own folder, and in one no track is filed in.
    let elsewhere = shelf.world.library_root().join("Rips/a1_paper.flac");
    for real in [shelf.album.join("a1_paper.flac"), elsewhere] {
        song(&real, 5);
        let link = shelf.album.join("Paper Girl.flac");
        drop(fs::remove_file(&link));
        std::os::unix::fs::symlink(&real, &link).expect("the link");
        file_on(&mut shelf.world, shelf.release, "A1", &link);

        let found = shelf.scan();
        assert_eq!(found.untracked, []);
        assert_eq!(found.orphan_folders, []);
        assert!(matches!(
            shelf.delete_untracked(&real),
            Err(LocalFileError::Referenced)
        ));
        assert!(link.is_file(), "the song still plays");
        fs::remove_file(&real).expect("the next case");
    }
}

#[test]
fn a_file_outside_the_library_is_not_the_apps_to_delete() {
    let shelf = Shelf::new(&[("A1", "Paper Girl")]);
    let outside = shelf.log.with_file_name("outside.flac");
    fs::write(&outside, b"someone else's").expect("a file");

    for path in [
        outside.clone(),
        shelf.album.join("..").join("..").join("outside.flac"),
    ] {
        assert!(matches!(
            shelf.delete_untracked(&path),
            Err(LocalFileError::OutsideLibrary)
        ));
    }
    assert!(outside.exists());
}

// --- two tracks on one file, which a version before 2.6 could store ---

/// One file with `positions` filed on it.
fn filed_on_one(shelf: &mut Shelf, positions: &[&str], name: &str) -> PathBuf {
    let path = shelf.on_disk(name, 5);
    for position in positions {
        file_on(&mut shelf.world, shelf.release, position, &path);
    }
    path
}

#[test]
fn a_shared_file_goes_with_its_last_track_only() {
    let mut shelf = Shelf::new(&[("A1", "Intro"), ("B1", "Intro"), ("C1", "Intro")]);
    let path = filed_on_one(&mut shelf, &["A1", "B1", "C1"], "Intro.flac");
    let (world, app, log) = (&shelf.world, shelf.world.app(), &shelf.log);

    let deleted = world.block_on(app.delete_filed_track(shelf.release, at("A1"), log));
    assert!(!deleted.expect("the filing goes"), "but not the file");
    world
        .block_on(app.remove_track(shelf.release, at("B1"), log))
        .expect("the row goes");
    assert!(path.exists());
    assert_eq!(shelf.filed_at("A1"), None);
    assert_eq!(shelf.filed_at("C1"), Some(path.clone()));
    assert_eq!(shelf.logged(), 0, "other apps still find the file");

    let deleted = world.block_on(app.delete_filed_track(shelf.release, at("C1"), log));
    assert!(deleted.expect("the last one"));
    assert!(!path.exists());
    assert_eq!(shelf.logged(), 1);
}

#[test]
fn deleting_the_files_of_a_release_keeps_the_one_another_release_uses() {
    let mut shelf = Shelf::new(&[("A1", "Intro"), ("A2", "Outro")]);
    let shared = shelf.filed("A1", "Intro.flac", 5);
    let own = shelf.filed("A2", "Outro.flac", 5);
    shelf.filed_by_another_release(&shared);

    let deleted = shelf.world.block_on(
        shelf
            .world
            .app()
            .delete_release_files(shelf.release, &shelf.log),
    );

    assert_eq!(deleted.expect("both filings go"), 1);
    assert!(shared.exists() && !own.exists());
    assert_eq!((shelf.filed_at("A1"), shelf.filed_at("A2")), (None, None));
}

#[test]
fn a_shared_file_is_neither_renamed_nor_tagged_until_one_track_has_it() {
    let mut shelf = Shelf::new(&[("A1", "Intro"), ("B1", "Outro")]);
    let path = filed_on_one(&mut shelf, &["A1", "B1"], "whose.flac");
    let before = fs::read(&path).expect("read");
    let tag = |shelf: &Shelf, position| {
        shelf.world.block_on(
            shelf
                .world
                .app()
                .write_track_tags(shelf.release, at(position)),
        )
    };

    for position in ["A1", "B1"] {
        assert!(matches!(
            shelf.rename(position),
            Err(LocalFileError::Referenced)
        ));
        assert!(matches!(
            tag(&shelf, position),
            Err(LocalFileError::Referenced)
        ));
    }
    assert_eq!(fs::read(&path).expect("read"), before);

    // The user says that it is B1.
    shelf
        .world
        .block_on(shelf.world.app().clear_stale_filed(shelf.release, at("A1")))
        .expect("the file stays with the other track");
    assert_eq!(shelf.filed_at("A1"), None);
    tag(&shelf, "B1").expect("one track, one title");
    shelf.rename("B1").expect("and one name");
    assert_eq!(shelf.filed_at("B1"), Some(shelf.album.join("Outro.flac")));
    let again = shelf
        .world
        .block_on(shelf.world.app().clear_stale_filed(shelf.release, at("B1")));
    assert!(matches!(again, Err(LocalFileError::NotAllowed(_))));
}

#[test]
fn a_scan_names_the_tracks_of_a_shared_file_and_plans_nothing_for_it() {
    let mut shelf = Shelf::new(&[("A1", "Paper Girl"), ("1", "Paper Girl"), ("B1", "Tears")]);
    let path = filed_on_one(&mut shelf, &["A1", "B1"], "Paper Girl.flac");
    shelf.filed_by_another_release(&path);
    // Each looks like a copy of A1, whose file may well be the song of B1.
    let lossy = shelf.on_disk("A1 Paper Girl.mp3", 5);
    assert_eq!(shelf.scan().plan.deletions(), 0);
    let refused = shelf.delete_listed(&lossy, &path);
    assert!(matches!(refused, Err(LocalFileError::NotAllowed(_))));
    fs::remove_file(&lossy).expect("the test is done with it");
    let copy = shelf.filed("1", "01 Paper Girl.flac", 5);

    let found = shelf.scan();

    let shared: Vec<Vec<_>> = found
        .shared
        .iter()
        .map(|tracks| {
            tracks
                .iter()
                .map(|track| (track.release.0, track.position.as_str()))
                .collect()
        })
        .collect();
    assert_eq!(
        shared,
        [[(1, "A1"), (1, "B1"), (2, "9")]],
        "each track is named, whatever its release"
    );
    assert_eq!(found.duplicates, []);
    assert_eq!(found.plan.deletions(), 0);
    assert!(found.audit.rows.iter().all(|row| row.position == "1"));
    let planned = found.plan.releases.iter().flat_map(|one| &one.changes);
    assert_eq!(
        planned.map(|change| &change.path).collect::<Vec<_>>(),
        [&copy]
    );

    for (keeper, gone) in [(&path, &copy), (&copy, &path)] {
        let refused = shelf.drop_copy(keeper, gone);
        assert!(matches!(refused, Err(LocalFileError::Referenced)));
        assert!(gone.exists());
    }
}

#[test]
fn a_file_that_is_gone_is_missing_not_shared() {
    let mut shelf = Shelf::new(&[("A1", "Intro"), ("B1", "Outro"), ("C1", "Coda")]);
    let path = filed_on_one(&mut shelf, &["A1", "B1"], "Intro.flac");
    shelf.filed("C1", "Coda.flac", 5);
    fs::remove_file(&path).expect("gone");

    let found = shelf.scan();

    assert_eq!(found.shared, Vec::<Vec<_>>::new());
    assert_eq!(found.audit.count(AuditClass::MissingFile), 2);
}

// --- a library that is not there ---

#[test]
fn nothing_is_cleared_while_the_library_drive_is_away() {
    let mut shelf = Shelf::new(&[("A1", "Paper Girl"), ("A2", "Microscopic")]);
    let first = shelf.filed("A1", "Paper Girl.flac", 5);
    shelf.filed("A2", "Microscopic.flac", 5);
    // Unmounted: the folder it is mounted on is still there, empty.
    let root = shelf.world.library_root();
    let away = root.with_file_name("away");
    fs::rename(&root, &away).expect("unmounted");
    fs::create_dir(&root).expect("the mount point");

    let app = shelf.world.app();
    let unavailable = |result: Result<(), LocalFileError>| {
        assert!(
            matches!(result, Err(LocalFileError::LibraryUnavailable(_))),
            "{result:?}"
        );
    };
    let world = &shelf.world;
    unavailable(world.block_on(app.clear_stale_filed(shelf.release, at("A1"))));
    unavailable(
        world
            .block_on(app.delete_filed_track(shelf.release, at("A1"), &shelf.log))
            .map(drop),
    );
    unavailable(world.block_on(app.remove_track(shelf.release, at("A1"), &shelf.log)));
    unavailable(
        world
            .block_on(app.delete_release_files(shelf.release, &shelf.log))
            .map(drop),
    );

    fs::remove_dir(&root).expect("the mount point");
    fs::rename(&away, &root).expect("mounted again");
    assert_eq!(shelf.filed_at("A1"), Some(first));
}

#[test]
fn a_stale_filing_is_cleared_only_when_the_file_is_gone_or_unreadable() {
    let mut shelf = Shelf::new(&[("A1", "Paper Girl"), ("A2", "Microscopic")]);
    let first = shelf.filed("A1", "Paper Girl.flac", 5);
    let second = shelf.filed("A2", "Microscopic.flac", 5);
    let clear = |shelf: &Shelf, position| {
        shelf.world.block_on(
            shelf
                .world
                .app()
                .clear_stale_filed(shelf.release, at(position)),
        )
    };

    // The scan ran while the drive was away; it is back now.
    assert!(matches!(
        clear(&shelf, "A1"),
        Err(LocalFileError::NotAllowed(_))
    ));
    assert_eq!(shelf.filed_at("A1"), Some(first.clone()));

    fs::remove_file(&first).expect("gone");
    fs::write(&second, b"not audio").expect("unreadable");
    clear(&shelf, "A1").expect("the file is gone");
    clear(&shelf, "A2").expect("the file cannot be read");
    assert_eq!(shelf.filed_at("A1"), None);
    assert_eq!(shelf.filed_at("A2"), None);
    assert!(second.exists(), "clearing never deletes");
    clear(&shelf, "A1").expect("a reference that is gone already is cleared");
    clear(&shelf, "Z9").expect("and so is the one of a track that left the release");
}

// --- filing a file that is already there, tags ---

#[test]
fn a_file_on_disk_is_filed_once() {
    let shelf = Shelf::new(&[("A1", "Intro Blue"), ("B1", "Outro Red")]);
    let path = shelf.on_disk("A1 Intro Blue.flac", 5);
    let file = |position: &str| {
        shelf.world.block_on(shelf.world.app().file_local_file(
            shelf.release,
            at(position),
            path.clone(),
        ))
    };

    file("A1").expect("filed");
    let before = fs::read(&path).expect("read");

    assert!(matches!(file("B1"), Err(LocalFileError::FileInUse(position)) if position == at("A1")));
    file("A1").expect("the track already has this file");
    let other = shelf.on_disk("A1 Intro Blue (1).flac", 5);
    let taken = shelf.world.block_on(shelf.world.app().file_local_file(
        shelf.release,
        at("A1"),
        other,
    ));
    assert!(matches!(taken, Err(LocalFileError::AlreadyFiled(_))));
    assert_eq!(shelf.filed_at("A1"), Some(path.clone()));
    assert_eq!(shelf.filed_at("B1"), None);
    assert_eq!(
        fs::read(&path).expect("read"),
        before,
        "the second title was never written into the first track's file"
    );
}

#[test]
fn an_old_report_does_not_file_a_song_as_another_track() {
    // A version that paired by number alone took "A1 Intro" for B1.
    let shelf = Shelf::new(&[("A1", "Intro"), ("B1", "Outro")]);
    let path = shelf.on_disk("A1 Intro.flac", 5);
    let before = fs::read(&path).expect("read");
    let file = |position: &str| {
        shelf.world.block_on(shelf.world.app().file_local_file(
            shelf.release,
            at(position),
            path.clone(),
        ))
    };

    let refused = file("B1");
    assert!(
        matches!(&refused, Err(LocalFileError::NotAllowed(why)) if why.contains("scan again")),
        "{refused:?}"
    );
    assert_eq!(shelf.filed_at("B1"), None);
    assert_eq!(fs::read(&path).expect("read"), before, "nothing was tagged");

    file("A1").expect("the track its name says");
}

#[test]
fn tags_are_written_into_a_filed_file_only() {
    let mut shelf = Shelf::new(&[("A1", "Paper Girl"), ("A2", "Microscopic")]);
    let path = shelf.filed("A1", "Paper Girl.flac", 5);
    let write = |position: &str| {
        shelf.world.block_on(
            shelf
                .world
                .app()
                .write_track_tags(shelf.release, at(position)),
        )
    };

    write("A1").expect("tagged");
    let tags = dss_core::library::report::tag_snapshot(&path).expect("readable");
    assert_eq!(tags.album.as_deref(), Some("Tender Buttons"));

    assert!(matches!(write("A2"), Err(LocalFileError::NotFiled(_))));
    fs::remove_file(&path).expect("gone");
    assert!(matches!(write("A1"), Err(LocalFileError::NoFile(_))));
}

// --- renaming ---

impl Shelf {
    fn rename(&self, position: &str) -> Result<PathBuf, LocalFileError> {
        self.world
            .block_on(
                self.world
                    .app()
                    .rename_filed_track(self.release, at(position), &self.log),
            )
            .map(|renamed| {
                assert_eq!(renamed.log_error, None);
                renamed.path
            })
    }

    fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(&self.album)
            .expect("the album")
            .map(|entry| {
                let name = entry.expect("an entry").file_name();
                name.to_string_lossy().into_owned()
            })
            .collect();
        names.sort();
        names
    }
}

#[test]
fn a_rename_moves_the_file_tells_the_store_and_is_logged() {
    let mut shelf = Shelf::new(&[("A1", "Paper Girl")]);
    let old = shelf.filed("A1", "01 wrong.flac", 5);

    let new = shelf.rename("A1").expect("renamed");

    assert_eq!(new, shelf.album.join("Paper Girl.flac"));
    assert_eq!(shelf.names(), ["Paper Girl.flac"]);
    assert_eq!(shelf.filed_at("A1"), Some(new.clone()));
    let log = fs::read_to_string(&shelf.log).expect("the log");
    assert!(
        log.ends_with(&format!("\t{}\t{}\n", old.display(), new.display())),
        "{log}"
    );

    // Nothing moves the second time, so nothing is logged.
    assert_eq!(shelf.rename("A1").expect("nothing to do"), new);
    assert_eq!(shelf.logged(), 1);
}

#[test]
fn a_rename_cut_short_leaves_the_store_on_a_file_that_is_there() {
    let mut shelf = Shelf::new(&[("A1", "Paper Girl")]);
    shelf.filed("A1", "01 wrong.flac", 5);
    let new = shelf.album.join("Paper Girl.flac");

    // The app dies as soon as the new name is on the disk.
    shelf.world.block_on(async {
        let app = shelf.world.app();
        let on_disk = async {
            while !new.exists() {
                tokio::task::yield_now().await;
            }
        };
        tokio::select! {
            biased;
            () = on_disk => {}
            _ = app.rename_filed_track(shelf.release, at("A1"), &shelf.log) => {}
        }
    });

    let filed = shelf.filed_at("A1").expect("still filed");
    assert!(filed.is_file(), "the store points at {}", filed.display());
}

#[test]
fn a_rename_that_was_cut_short_is_finished_by_the_next_one() {
    let mut shelf = Shelf::new(&[("A1", "Paper Girl")]);
    let old = shelf.filed("A1", "01 wrong.flac", 5);
    let new = shelf.album.join("Paper Girl.flac");
    fs::hard_link(&old, &new).expect("both names, as a killed rename leaves them");

    assert_eq!(shelf.rename("A1").expect("renamed"), new);
    assert_eq!(shelf.names(), ["Paper Girl.flac"]);
}

#[test]
fn a_rename_never_takes_a_name_that_is_in_use() {
    let mut shelf = Shelf::new(&[("A1", "Paper Girl"), ("B1", "Paper Girl")]);
    let first = shelf.filed("A1", "Paper Girl.flac", 5);
    shelf.filed("B1", "02 wrong.flac", 5);
    assert_eq!(
        shelf.rename("B1").expect("renamed"),
        shelf.album.join("Paper Girl (2).flac")
    );

    // The other track's file is away for a moment: its name is still not free.
    fs::rename(&first, shelf.log.with_file_name("away.flac")).expect("away");
    let kept = shelf.rename("B1").expect("nothing to do");
    assert_eq!(kept, shelf.album.join("Paper Girl (2).flac"));
}

#[cfg(unix)]
#[test]
fn a_rename_onto_a_link_to_the_song_keeps_the_song() {
    let mut shelf = Shelf::new(&[("A1", "Paper Girl")]);
    let real = shelf.filed("A1", "01 wrong.flac", 5);
    std::os::unix::fs::symlink(&real, shelf.album.join("Paper Girl.flac")).expect("the link");

    let new = shelf.rename("A1").expect("renamed");

    assert_eq!(new, shelf.album.join("Paper Girl (2).flac"));
    assert!(new.is_file() && !new.is_symlink());
    assert_eq!(shelf.filed_at("A1"), Some(new.clone()));
    assert_eq!(shelf.rename("A1").expect("nothing to do"), new);
}

#[cfg(unix)]
#[test]
fn renaming_a_filed_link_never_replaces_the_song_behind_it() {
    let mut shelf = Shelf::new(&[("A1", "Paper Girl")]);
    let real = shelf.on_disk("Paper Girl.flac", 5);
    let link = shelf.album.join("01 wrong.flac");
    std::os::unix::fs::symlink(&real, &link).expect("the link");
    file_on(&mut shelf.world, shelf.release, "A1", &link);

    let new = shelf.rename("A1").expect("renamed");

    assert!(real.is_file() && !real.is_symlink(), "the song itself");
    assert!(new.is_symlink() && new.is_file());
    assert_eq!(shelf.rename("A1").expect("nothing to do"), new);
}

/// macOS drops such a character when it looks a name up on an HFS+ volume. Everywhere else these are two names.
#[test]
fn a_rename_the_volume_does_not_see_keeps_the_song() {
    let mut shelf = Shelf::new(&[("A1", "Paper Girl")]);
    shelf.filed("A1", "Paper\u{200e} Girl.flac", 5);

    shelf.rename("A1").expect("renamed");

    assert!(shelf.filed_at("A1").expect("filed").is_file());
    assert_eq!(shelf.names().len(), 1);
}

#[test]
fn a_rename_that_only_changes_case_or_encoding_adds_no_number() {
    let mut shelf = Shelf::new(&[("A1", "Intro Blue"), ("A2", "D\u{e9}j\u{e0} Vu")]);
    shelf.filed("A1", "intro blue.flac", 5);
    let decomposed = shelf.filed("A2", "De\u{301}ja\u{300} Vu.flac", 5);

    shelf.rename("A1").expect("renamed");
    assert!(shelf.names().contains(&"Intro Blue.flac".to_owned()));
    assert_eq!(shelf.names().len(), 2);

    assert_eq!(shelf.rename("A2").expect("nothing to do"), decomposed);
}

#[test]
fn a_rename_is_refused_when_there_is_nothing_safe_to_move() {
    let mut shelf = Shelf::new(&[("A1", "Paper Girl"), ("A2", "Microscopic")]);
    assert!(matches!(
        shelf.rename("A2"),
        Err(LocalFileError::NotFiled(_))
    ));

    let path = shelf.filed("A1", "01 wrong.flac", 5);
    shelf.filed_by_another_release(&path);
    assert!(matches!(
        shelf.rename("A1"),
        Err(LocalFileError::Referenced)
    ));
    fs::remove_file(&path).expect("gone");
    assert!(matches!(shelf.rename("A1"), Err(LocalFileError::NoFile(_))));
    assert_eq!(shelf.logged(), 0);
}

// --- the scan, on a share that spells accents its own way ---

#[test]
fn a_scan_knows_a_filed_file_however_its_name_is_encoded() {
    let mut shelf = Shelf::new(&[("A1", "D\u{e9}j\u{e0} Vu")]);
    // The disk lists the name decomposed; the store holds it composed.
    let on_disk = shelf.on_disk("De\u{301}ja\u{300} Vu.flac", 5);
    let stored = shelf.album.join("D\u{e9}j\u{e0} Vu.flac");
    file_on(&mut shelf.world, shelf.release, "A1", &stored);
    let tracks = shelf
        .world
        .block_on(
            shelf
                .world
                .app()
                .read(dss_core::library::tools::filed_tracks),
        )
        .expect("the filed tracks");

    let known: Vec<_> = tracks.iter().collect();
    let scan = dss_core::library::tools::scan_folder(&shelf.album, &known);

    assert_eq!(scan.untracked, Vec::<PathBuf>::new());
    assert!(matches!(
        shelf.delete_untracked(&on_disk),
        Err(LocalFileError::Referenced)
    ));
}

#[cfg(unix)]
#[test]
fn a_scan_removes_what_a_killed_rewrite_left_in_the_library() {
    let mut shelf = Shelf::new(&[("A1", "Paper Girl"), ("A2", "Microscopic")]);
    shelf.filed("A1", "Paper Girl.flac", 5);
    let elsewhere = shelf.log.with_file_name("elsewhere").join("B-side.flac");
    song(&elsewhere, 5);
    file_on(&mut shelf.world, shelf.release, "A2", &elsewhere);
    let mut ended = Command::new("/bin/sh")
        .args(["-c", "exit 0"])
        .spawn()
        .expect("a process");
    ended.wait().expect("it ends");
    let leftover = format!(".dss-{}-0.flac", ended.id());
    fs::write(shelf.album.join(&leftover), b"half a song").expect("inside");
    fs::write(elsewhere.with_file_name(&leftover), b"half a song").expect("outside");
    let scan = |shelf: &Shelf| {
        let app = shelf.world.app();
        shelf
            .world
            .block_on(app.scan_library(None, || false, |_, _, _| {}))
            .expect("the library is there")
            .expect("nobody stopped it");
    };

    // The files carry the computer's time, whatever the world's clock says: far enough for both.
    scan(&shelf);
    assert!(shelf.album.join(&leftover).exists(), "it may be in use");
    shelf
        .world
        .advance(std::time::Duration::from_hours(24 * 365 * 100));
    scan(&shelf);

    assert_eq!(shelf.names(), ["Paper Girl.flac"]);
    assert!(
        elsewhere.with_file_name(&leftover).exists(),
        "nothing outside the library is touched"
    );
}

// --- moving the library ---

#[test]
fn a_moved_library_takes_the_album_folder_along() {
    let mut shelf = Shelf::new(&[("A1", "Paper Girl"), ("A2", "Microscopic")]);
    shelf.filed("A1", "Paper Girl.flac", 5);
    let elsewhere = shelf.log.with_file_name("elsewhere").join("B-side.flac");
    song(&elsewhere, 5);
    file_on(&mut shelf.world, shelf.release, "A2", &elsewhere);
    // The album folder is the one the last filing set.
    file_on(
        &mut shelf.world,
        shelf.release,
        "A1",
        &shelf.album.join("Paper Girl.flac"),
    );
    let old = shelf.world.library_root();
    let new = Path::new("/new/library");

    let app = shelf.world.app();
    let moved = shelf
        .world
        .block_on(app.repoint_library_root(&old, new))
        .expect("repointed");

    assert_eq!(moved, 1);
    let album = new.join("Broadcast - Tender Buttons");
    assert_eq!(shelf.filed_at("A1"), Some(album.join("Paper Girl.flac")));
    assert_eq!(shelf.filed_at("A2"), Some(elsewhere), "it was not under it");
    let release = shelf.release;
    let row = shelf
        .world
        .block_on(app.read(move |conn| dss_core::testing::load_release(conn, release)))
        .expect("read")
        .expect("the release");
    assert_eq!(
        row.album_folder().map(PathBuf::from),
        Some(album),
        "the next track is filed beside the first"
    );
}

// --- adopting a folder ---

#[test]
fn a_folder_of_plain_names_is_adopted() {
    let world = World::new();
    let release = release_tracks(
        2003,
        "Broadcast - Tender Buttons",
        &[
            ("1", "Paper Girl"),
            ("2", "S\u{e3}o Paulo"),
            ("3", "Black Cat"),
        ],
    );
    world.discogs().edit(&release);
    let folder = world.library_root().join("broadcast_tender_buttons");
    for name in [
        "01_paper_girl.flac",
        "02 - Sao Paulo.flac",
        "03 black cat.flac",
    ] {
        song(&folder.join(name), 5);
    }
    let adopt = |folder: &Path| {
        world.block_on(world.app().adopt_orphan_folder(
            world.discogs(),
            domain::DiscogsId(2003),
            folder.to_path_buf(),
            domain::Scope::Other,
        ))
    };

    let outcome = adopt(&folder).expect("adopted");
    assert_eq!((outcome.filed, outcome.skipped), (3, 0));
    let view = world.view(outcome.release_id);
    assert!(view.tracks.iter().all(|track| track.outcome.is_filed()));

    // The same folder again, then one that is not the library's.
    let again = adopt(&folder).expect("nothing left to file");
    assert_eq!((again.filed, again.skipped), (0, 3));
    let outside = world.library_root().with_file_name("outside");
    song(&outside.join("01 Paper Girl.flac"), 5);
    assert!(adopt(&outside).is_err());
}

#[test]
fn a_folder_no_track_is_filed_in_is_an_orphan() {
    let mut shelf = Shelf::new(&[("A1", "Paper Girl")]);
    shelf.filed("A1", "Paper Girl.flac", 5);
    let library = shelf.world.library_root();
    let stray = library.join("Nobody - Knows").join("01 One.ape");
    fs::create_dir_all(stray.parent().expect("a folder")).expect("the folder");
    fs::write(&stray, b"a song").expect("a file");
    fs::create_dir(library.join("Only scans")).expect("a folder");
    let tracks = shelf
        .world
        .block_on(
            shelf
                .world
                .app()
                .read(dss_core::library::tools::filed_tracks),
        )
        .expect("the filed tracks");

    let orphans = dss_core::library::tools::orphan_folders(&library, &tracks, &|| false);

    assert_eq!(orphans.len(), 1);
    assert_eq!(orphans[0].paths, [stray]);
}
