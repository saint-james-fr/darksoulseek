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

    fn delete_listed(&self, path: &Path, kept: &Path) -> Result<(), LocalFileError> {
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
    unavailable(world.block_on(app.delete_filed_track(shelf.release, at("A1"), &shelf.log)));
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
    assert!(matches!(file("A1"), Err(LocalFileError::AlreadyFiled(_))));
    assert_eq!(shelf.filed_at("A1"), Some(path.clone()));
    assert_eq!(shelf.filed_at("B1"), None);
    assert_eq!(
        fs::read(&path).expect("read"),
        before,
        "the second title was never written into the first track's file"
    );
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
