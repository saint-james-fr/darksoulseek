//! Filing with real audio and the real tag writer: which file a download may share, and what a refused one leaves.
#![cfg(test)]
#![expect(
    clippy::disallowed_methods,
    reason = "real files are what filing decides about, so the fixtures are real files"
)]

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use domain::{Catalog, Position, Release, ReleaseBuilder, ReleaseId, TransferId};
use dss_core::library::{
    FileTagWriter, LibraryError, StdLibraryFs, file_into_library_for_transfer, is_damaged,
    read_audio,
};
use dss_core::settings::Folders;

fn song(path: &Path, secs: u32) {
    fs::create_dir_all(path.parent().expect("a folder")).expect("the folder");
    let status = Command::new("ffmpeg")
        .args(["-v", "error", "-y", "-f", "lavfi", "-i"])
        .arg(format!("anoisesrc=duration={secs}:seed={secs}"))
        .arg(path)
        .status()
        .expect("ffmpeg runs");
    assert!(status.success(), "generated {path:?}");
}

fn secs(path: &Path) -> Option<u32> {
    read_audio(path).and_then(|truth| truth.duration_secs)
}

struct Shelf {
    _dir: tempfile::TempDir,
    folders: Folders,
    release: Release,
    taken_elsewhere: HashSet<PathBuf>,
}

impl Shelf {
    fn new(tracks: &[(&str, &str)]) -> Self {
        let dir = tempfile::tempdir().expect("a temp dir");
        let folders = Folders {
            downloads: dir.path().join("downloads"),
            incomplete: dir.path().join("incomplete"),
            library: dir.path().join("library"),
            shared: None,
        };
        for folder in [&folders.downloads, &folders.incomplete, &folders.library] {
            fs::create_dir_all(folder).expect("a folder");
        }
        let positions: Vec<&str> = tracks.iter().map(|(position, _)| *position).collect();
        let mut release = ReleaseBuilder::new(ReleaseId(1))
            .catalog(Catalog {
                artist: "Ornette Coleman".into(),
                title: "Free Jazz".into(),
                ..Catalog::default()
            })
            .tracks(&positions);
        for (position, title) in tracks {
            release = release.track_title(position, title);
        }
        Self {
            _dir: dir,
            folders,
            release: release.build().expect("a release"),
            taken_elsewhere: HashSet::new(),
        }
    }

    fn album(&self) -> PathBuf {
        self.folders.library.join("Ornette Coleman - Free Jazz")
    }

    fn land(&self, name: &str, secs: u32) -> PathBuf {
        let path = self.folders.downloads.join(name);
        song(&path, secs);
        path
    }

    fn file(&self, position: &str, remote: &str) -> Result<PathBuf, LibraryError> {
        file_into_library_for_transfer(
            &StdLibraryFs,
            &FileTagWriter,
            &self.folders,
            &self.release,
            ReleaseId(1),
            &TransferId(format!("1:{position}")),
            &Position(position.into()),
            remote,
            false,
            &self.taken_elsewhere,
        )
    }

    fn library_files(&self) -> usize {
        fs::read_dir(self.album()).map_or(0, Iterator::count)
    }
}

#[test]
fn equal_titles_and_numbered_titles_get_a_file_each() {
    for (first, second) in [
        ("Free Jazz (Part 1)", "Free Jazz (Part 2)"),
        ("Etude 1", "Etude 2"),
        ("Etude", "Etude (2)"),
        ("Untitled", "Untitled"),
        ("7 Ways", "Ways"),
    ] {
        let shelf = Shelf::new(&[("A1", first), ("B1", second)]);
        shelf.land("A1 one.flac", 3);
        shelf.land("B1 two.flac", 9);

        let one = shelf.file("A1", "A1 one.flac").expect("the first");
        let two = shelf.file("B1", "B1 two.flac").expect("the second");

        assert_eq!(secs(&one), Some(3), "{first} / {second}");
        assert_eq!(secs(&two), Some(9), "{first} / {second}");
        assert_eq!(shelf.library_files(), 2, "{first} / {second}");
        // The job can run again after the file moved and before the store learned of it.
        assert_eq!(shelf.file("A1", "A1 one.flac").expect("again"), one);
        assert_eq!(shelf.file("B1", "B1 two.flac").expect("again"), two);
        assert_eq!(shelf.library_files(), 2, "{first} / {second}");
    }
}

#[test]
fn two_tracks_of_one_title_and_one_length_keep_their_own_files() {
    let shelf = Shelf::new(&[("A1", "Untitled"), ("B1", "Untitled")]);
    shelf.land("one.flac", 5);
    shelf.land("two.flac", 5);

    let one = shelf.file("A1", "one.flac").expect("the first");
    let two = shelf.file("B1", "two.flac").expect("the second");

    assert_ne!(one, two);
}

#[test]
fn a_file_another_release_uses_is_never_taken_over() {
    let mut shelf = Shelf::new(&[("A1", "Lonely Woman")]);
    let theirs = shelf.album().join("Lonely Woman.flac");
    song(&theirs, 5);
    // Spelled the way another system would list it.
    shelf
        .taken_elsewhere
        .insert(shelf.album().join("LONELY WOMAN.flac"));
    let before = fs::read(&theirs).expect("read");
    shelf.land("A1 Lonely Woman.flac", 5);

    let filed = shelf.file("A1", "A1 Lonely Woman.flac").expect("filed");

    if shelf.album().join("LONELY WOMAN.flac").exists() {
        assert_ne!(filed, theirs, "on this volume both names are one file");
        assert_eq!(fs::read(&theirs).expect("read"), before);
    }
}

#[test]
fn a_track_downloaded_again_shares_the_file_it_already_has() {
    let shelf = Shelf::new(&[("A1", "Lonely Woman")]);
    let existing = shelf.album().join("01 - Lonely Woman.flac");
    song(&existing, 5);
    shelf.land("A1 Lonely Woman.flac", 5);

    let filed = shelf.file("A1", "A1 Lonely Woman.flac").expect("filed");

    assert_eq!(filed, existing);
    assert_eq!(shelf.library_files(), 1);
}

#[test]
fn a_file_an_interrupted_run_left_damaged_never_beats_the_whole_download() {
    for cut in [true, false] {
        let mut shelf = Shelf::new(&[("A1", "Lonely Woman")]);
        shelf.release.tracks[0].duration = Some(Duration::from_mins(1));
        let whole = shelf.land("A1 Lonely Woman.flac", 60);
        let mut bytes = fs::read(&whole).expect("read");
        if cut {
            bytes.truncate(bytes.len() / 3);
        } else {
            let middle = bytes.len() / 2;
            bytes[middle..middle + 9000].fill(0x55);
        }
        fs::create_dir_all(shelf.album()).expect("the album");
        fs::write(shelf.album().join("Lonely Woman.flac"), &bytes).expect("the leftover");

        let filed = shelf.file("A1", "A1 Lonely Woman.flac").expect("filed");

        assert_eq!(is_damaged(&filed), Some(false), "cut: {cut}");
        assert_eq!(secs(&filed), Some(60));
    }
}

#[test]
fn a_damaged_leftover_is_not_filed_when_the_download_is_gone() {
    let shelf = Shelf::new(&[("A1", "Lonely Woman")]);
    let leftover = shelf.album().join("Lonely Woman.flac");
    song(&leftover, 20);
    let bytes = fs::read(&leftover).expect("read");
    fs::write(&leftover, &bytes[..bytes.len() / 3]).expect("cut");

    let outcome = shelf.file("A1", "A1 Lonely Woman.flac");

    assert!(matches!(outcome, Err(LibraryError::DownloadMissing)));
}

#[test]
fn a_refused_download_does_not_stand_in_the_way_of_the_next_one() {
    // Not audio at all: the tag writer refuses it.
    let shelf = Shelf::new(&[("A1", "Lonely Woman")]);
    fs::write(
        shelf.folders.downloads.join("A1 Lonely Woman.flac"),
        b"not audio",
    )
    .expect("a bad download");
    let refused = shelf.file("A1", "A1 Lonely Woman.flac");
    assert!(matches!(refused, Err(LibraryError::Io(error))
        if error.kind() == std::io::ErrorKind::InvalidData));
    assert_eq!(shelf.library_files(), 0, "it never reached the library");

    shelf.land("A1 Lonely Woman.flac", 5);
    let filed = shelf.file("A1", "A1 Lonely Woman.flac").expect("the next");
    assert_eq!(filed, shelf.album().join("Lonely Woman.flac"));

    // The wrong length: refused before it is tagged.
    let mut shelf = Shelf::new(&[("A1", "Lonely Woman")]);
    shelf.release.tracks[0].duration = Some(Duration::from_secs(40));
    shelf.land("A1 Lonely Woman.flac", 5);
    let refused = shelf.file("A1", "A1 Lonely Woman.flac");
    assert!(matches!(refused, Err(LibraryError::SizeCheckFailed)));

    shelf.land("A1 Lonely Woman.flac", 40);
    let filed = shelf.file("A1", "A1 Lonely Woman.flac").expect("the next");
    assert_eq!(secs(&filed), Some(40));
    assert_eq!(
        fs::read_dir(&shelf.folders.incomplete)
            .expect("read")
            .count(),
        0
    );
}
