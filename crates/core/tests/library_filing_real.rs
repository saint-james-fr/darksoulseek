//! Filing with real audio and the real tag writer: which file a download may share, and what a refused one leaves.
#![cfg(test)]
#![expect(
    clippy::disallowed_methods,
    reason = "real files are what filing decides about, so the fixtures are real files"
)]

use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Barrier;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use domain::{
    Catalog, FileId, PeerName, Position, Release, ReleaseBuilder, ReleaseId, TrackOutcome,
    Transfer, TransferId, TransferState,
};
use dss_core::library::{
    FileTagWriter, LibraryError, LibraryFs, StdLibraryFs, file_into_library_for_transfer,
    is_damaged, read_audio,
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

    /// The library refuses the file: its album folder cannot be written.
    #[cfg(unix)]
    fn file_into_a_locked_album(&self, position: &str, remote: &str) {
        use std::os::unix::fs::PermissionsExt as _;
        fs::create_dir_all(self.album()).expect("the album");
        let allow = |mode| fs::set_permissions(self.album(), fs::Permissions::from_mode(mode));
        allow(0o555).expect("locked");
        let refused = self.file(position, remote);
        allow(0o755).expect("open again");
        assert!(matches!(refused, Err(LibraryError::Io(_))), "{refused:?}");
    }

    fn waiting(&self) -> usize {
        fs::read_dir(&self.folders.incomplete).map_or(0, Iterator::count)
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
        if error.kind() == io::ErrorKind::InvalidData));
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

// --- what an earlier choice for the track left behind ---

#[cfg(unix)]
#[test]
fn a_new_choice_is_filed_not_what_the_failed_one_left() {
    let shelf = Shelf::new(&[("A1", "Intro")]);
    shelf.land("bad take.flac", 5);
    shelf.file_into_a_locked_album("A1", "bad take.flac");
    assert_eq!(shelf.waiting(), 1, "tagged and ready");

    shelf.land("right take.flac", 9);
    let filed = shelf.file("A1", "right take.flac").expect("filed");

    assert_eq!(secs(&filed), Some(9));
    assert_eq!(shelf.waiting(), 0, "the first choice is not kept for ever");
}

#[cfg(unix)]
#[test]
fn a_filing_the_library_refused_is_finished_by_the_next_run() {
    let shelf = Shelf::new(&[("A1", "Intro")]);
    let landed = shelf.land("intro.flac", 5);
    shelf.file_into_a_locked_album("A1", "intro.flac");
    assert!(
        !landed.exists(),
        "there is nothing in the downloads any more"
    );

    let filed = shelf.file("A1", "intro.flac").expect("filed");
    assert_eq!(secs(&filed), Some(5));
}

#[cfg(unix)]
#[test]
fn the_same_file_name_of_another_peer_is_another_download() {
    let mut shelf = Shelf::new(&[("A1", "Intro")]);
    let from = |peer: &str| Transfer {
        id: TransferId("1:A1".into()),
        track: Position("A1".into()),
        peer: PeerName(peer.into()),
        remote_path: "intro.flac".into(),
        state: TransferState::Completed,
    };
    shelf.release.transfers = vec![from("first")];
    shelf.land("intro.flac", 5);
    shelf.file_into_a_locked_album("A1", "intro.flac");

    shelf.release.transfers = vec![from("second")];
    shelf.land("intro.flac", 9);
    let filed = shelf.file("A1", "intro.flac").expect("filed");

    assert_eq!(secs(&filed), Some(9));
}

/// A version before 2.6 moved the download to a name of its own in the incomplete folder.
#[test]
fn a_download_an_older_version_set_aside_is_filed() {
    let shelf = Shelf::new(&[("A1", "Intro")]);
    song(&shelf.folders.incomplete.join("1_A1-intro.flac"), 5);

    let filed = shelf.file("A1", "intro.flac").expect("filed");

    assert_eq!(secs(&filed), Some(5));
    assert_eq!(shelf.waiting(), 0);
}

/// Where there are no hard links a move reserves its new name with an empty file, and the app can die right there.
#[cfg(unix)]
#[test]
fn an_empty_leftover_among_the_waiting_downloads_stops_nothing() {
    let shelf = Shelf::new(&[("A1", "Intro")]);
    shelf.land("intro.flac", 5);
    shelf.file_into_a_locked_album("A1", "intro.flac");
    let waiting: Vec<PathBuf> = fs::read_dir(&shelf.folders.incomplete)
        .expect("the folder")
        .map(|entry| entry.expect("an entry").path())
        .collect();
    let [ready] = waiting.as_slice() else {
        unreachable!("one download waits: {waiting:?}")
    };
    let name = ready.file_name().expect("a name").to_string_lossy();
    let staged = ready.with_file_name(name.strip_prefix("ready-").expect("it was ready"));
    for empty in [ready, &staged] {
        fs::write(empty, b"").expect("the leftover");
    }
    shelf.land("intro.flac", 5);

    let filed = shelf.file("A1", "intro.flac").expect("filed");

    assert_eq!(secs(&filed), Some(5));
    assert_eq!(shelf.waiting(), 0);
}

#[cfg(unix)]
#[test]
fn a_position_that_starts_like_another_does_not_take_its_file() {
    let shelf = Shelf::new(&[("1", "Intro"), ("1-2", "Outro")]);
    shelf.land("outro.flac", 5);
    shelf.file_into_a_locked_album("1-2", "outro.flac");
    shelf.land("intro.flac", 9);

    let intro = shelf.file("1", "intro.flac").expect("filed");
    let outro = shelf.file("1-2", "outro.flac").expect("filed");

    assert_eq!((secs(&intro), secs(&outro)), (Some(9), Some(5)));
}

#[test]
fn a_name_of_any_length_a_peer_can_have_is_filed() {
    for len in [230, 244, 250, 255] {
        let mut shelf = Shelf::new(&[("A1", "Intro")]);
        shelf.release.id = ReleaseId(12_345_678);
        let name = format!("{}.flac", "x".repeat(len - 5));
        shelf.land(&name, 3);
        let filed = shelf.file("A1", &name).expect("filed");
        assert_eq!(filed.file_name(), Some("Intro.flac".as_ref()), "{len}");
    }
}

// --- two filings at the same moment ---

/// Holds the first two moves into the library until both are on their way: each has seen that the name is free.
#[derive(Debug)]
struct AtTheSameMoment {
    library: PathBuf,
    both: Barrier,
    moves: AtomicUsize,
}

impl LibraryFs for AtTheSameMoment {
    fn exists(&self, path: &Path) -> bool {
        StdLibraryFs.exists(path)
    }
    fn file_len(&self, path: &Path) -> Option<u64> {
        StdLibraryFs.file_len(path)
    }
    fn file_names_in(&self, folder: &Path) -> io::Result<Vec<String>> {
        StdLibraryFs.file_names_in(folder)
    }
    fn create_dir_all(&self, folder: &Path) -> io::Result<()> {
        StdLibraryFs.create_dir_all(folder)
    }
    fn write_bytes(&self, path: &Path, data: &[u8]) -> io::Result<()> {
        StdLibraryFs.write_bytes(path, data)
    }
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        if to.starts_with(&self.library) && self.moves.fetch_add(1, Ordering::SeqCst) < 2 {
            self.both.wait();
        }
        StdLibraryFs.rename(from, to)
    }
    fn remove_file(&self, path: &Path) -> io::Result<()> {
        StdLibraryFs.remove_file(path)
    }
}

#[test]
fn two_releases_filed_at_the_same_moment_keep_both_songs() {
    let shelf = Shelf::new(&[("A1", "Intro")]);
    shelf.land("one.flac", 3);
    shelf.land("two.flac", 9);
    let library = AtTheSameMoment {
        library: shelf.folders.library.clone(),
        both: Barrier::new(2),
        moves: AtomicUsize::new(0),
    };

    let file = |release: i64, remote: &str| {
        file_into_library_for_transfer(
            &library,
            &FileTagWriter,
            &shelf.folders,
            &shelf.release,
            ReleaseId(release),
            &TransferId(format!("{release}:A1")),
            &Position("A1".into()),
            remote,
            false,
            &shelf.taken_elsewhere,
        )
        .expect("filed")
    };
    let (one, two) = std::thread::scope(|scope| {
        let one = scope.spawn(|| file(1, "one.flac"));
        let two = scope.spawn(|| file(2, "two.flac"));
        (one.join().expect("one"), two.join().expect("two"))
    });

    assert_eq!((secs(&one), secs(&two)), (Some(3), Some(9)));
    assert_eq!(shelf.library_files(), 2);
}

// --- which file on the shelf is this track's ---

#[test]
fn a_file_a_sibling_is_filed_on_is_not_shared_even_when_its_name_is_this_title() {
    let mut shelf = Shelf::new(&[("A1", "Overture"), ("B1", "Etude 2")]);
    let theirs = shelf.album().join("Etude 2.flac");
    song(&theirs, 5);
    shelf.release.library_folder = Some(shelf.album().to_string_lossy().into_owned());
    shelf.release.tracks[0].outcome = TrackOutcome::Filed {
        file: FileId(1),
        path: theirs.to_string_lossy().into_owned(),
    };
    shelf.land("b1.flac", 6);

    let filed = shelf.file("B1", "b1.flac").expect("filed");

    assert_ne!(filed, theirs);
    assert_eq!((secs(&theirs), secs(&filed)), (Some(5), Some(6)));
}

#[test]
fn another_recording_of_the_title_does_not_swallow_the_download() {
    let shelf = Shelf::new(&[("A1", "Intro")]);
    let other = shelf.album().join("Intro.flac");
    song(&other, 9);
    shelf.land("intro.flac", 5);

    let filed = shelf.file("A1", "intro.flac").expect("filed");

    assert_eq!((secs(&other), secs(&filed)), (Some(9), Some(5)));
}

#[test]
fn an_mp3_with_rubbish_behind_its_last_frame_is_found_again() {
    let shelf = Shelf::new(&[("A1", "Intro")]);
    let landed = shelf.land("intro.mp3", 9);
    let mut bytes = fs::read(&landed).expect("read");
    bytes.extend_from_slice(&[0; 700]);
    bytes.extend_from_slice(b"rubbish rubbish rubbish");
    fs::write(&landed, bytes).expect("written");

    // The app dies after the move and before the store learns of it.
    let filed = shelf.file("A1", "intro.mp3").expect("filed");
    assert_eq!(shelf.file("A1", "intro.mp3").expect("found"), filed);
}
