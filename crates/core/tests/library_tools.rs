//! Library tools (`library-cleanup`, `repoint-library-root`, `retag_and_rename_library`): finding duplicate copies,
//! renaming files to what Discogs says, and repointing the library root.
#![cfg(test)]
#![expect(
    clippy::disallowed_methods,
    reason = "the fixture is a real file the rename exercises; a test may write it"
)]

use std::path::{Path, PathBuf};

use domain::FileId;
use domain::ReleaseId;
use domain::{ReleaseBuilder, TrackOutcome};
use dss_core::library::tools::{
    CopyReason, FiledTrack, Retagged, duplicates, filed_tracks, is_library_audio_name,
    is_untracked_junk, repointed, retag, same_track_name, scan_folder,
};
use dss_core::library::{FileLocks, FileTagWriter, LibraryFs, StdLibraryFs};
use dss_core::store::open_in_memory;
use dss_core::testing::save_release;

fn track(release: i64, file: i64, path: &str, title: &str) -> FiledTrack {
    FiledTrack {
        release: ReleaseId(release),
        file: FileId(file),
        path: PathBuf::from(path),
        artist: "Broadcast".into(),
        album: "Tender Buttons".into(),
        title: title.into(),
        position: "A1".into(),
        same_title_at: Vec::new(),
        shared: false,
        year: Some(2005),
        genres: vec!["Electronic".into()],
        styles: vec!["Synth-pop".into()],
        label: Some("Warp Records".into()),
        catalog_number: Some("WARP123".into()),
        tagged_size: None,
        tagged_at: None,
    }
}

/// One plays the song and the other credits its players, on the two sides of a record: two tracks, whatever the names and
/// the lengths say.
#[test]
fn two_sides_of_a_record_are_never_a_credited_pair() {
    let dir = tempfile::tempdir().unwrap();
    let plain = audio(dir.path(), "Synopsis One.flac", 9);
    let credited = audio(dir.path(), "The 24-Carat Black - Synopsis One.flac", 9);
    let one = track(1, 1, plain.to_str().unwrap(), "Synopsis One");
    let mut other = track(
        1,
        2,
        credited.to_str().unwrap(),
        "The 24-Carat Black - Synopsis One",
    );
    other.position = "1".into();
    assert_eq!(
        duplicates(&[one.clone(), other.clone()]).len(),
        1,
        "A1 and 1 can be one track"
    );

    other.position = "B1".into();
    assert_eq!(duplicates(&[one, other]), []);
}

#[test]
fn two_files_for_one_track_are_a_duplicate() {
    let dir = tempfile::tempdir().unwrap();
    let ours = dir.path().join("Broadcast - Tender Buttons");
    let theirs = dir.path().join("Broadcast - Haha Sound");
    let filed =
        |release, file, path: &Path, title| track(release, file, path.to_str().unwrap(), title);
    // The same song, filed twice: a re-download that landed beside the first copy.
    let first = audio(&ours, "01 Paper Girl.flac", 9);
    let second = audio(&ours, "Paper Girl (2).flac", 9);
    let tracks = vec![
        filed(1, 1, &first, "Paper Girl"),
        filed(1, 2, &second, "Paper Girl"),
        // A different track: not a duplicate however similar the folder.
        filed(1, 3, &audio(&ours, "02 Microscopic.flac", 9), "Microscopic"),
        // The same title on another release is another release's business.
        filed(2, 4, &audio(&theirs, "01 Paper Girl.flac", 9), "Paper Girl"),
    ];

    let found = duplicates(&tracks);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].title, "Paper Girl");
    assert_eq!(found[0].release, ReleaseId(1));
    assert!(!found[0].credited_variant);
    assert_eq!(
        found[0]
            .copies
            .iter()
            .map(|copy| copy.path.clone())
            .collect::<Vec<_>>(),
        [first, second]
    );
}

/// "Drop other copies" acts on these groups, so two tracks in one group is a lost song.
#[test]
fn tracks_that_share_a_name_are_not_copies_of_each_other() {
    let dir = tempfile::tempdir().unwrap();
    for (first, second, secs) in [
        // A number in the title, whatever the lengths say.
        (
            ("Etude 1.flac", "Etude 1"),
            ("Etude 2.flac", "Etude 2"),
            (9, 9),
        ),
        (
            ("Etude.flac", "Etude"),
            ("Etude (2).flac", "Etude (2)"),
            (9, 9),
        ),
        // One title twice on the record, as two recordings.
        (
            ("Untitled.flac", "Untitled"),
            ("Untitled (2).flac", "Untitled"),
            (9, 14),
        ),
    ] {
        let tracks = [
            track(
                1,
                1,
                audio(dir.path(), first.0, secs.0).to_str().unwrap(),
                first.1,
            ),
            track(
                1,
                2,
                audio(dir.path(), second.0, secs.1).to_str().unwrap(),
                second.1,
            ),
        ];
        assert_eq!(duplicates(&tracks), [], "{first:?} / {second:?}");
    }
    // A length nobody can read proves nothing either.
    let gone = [
        track(1, 1, "/nowhere/Paper Girl.flac", "Paper Girl"),
        track(1, 2, "/nowhere/Paper Girl (2).flac", "Paper Girl"),
    ];
    assert_eq!(duplicates(&gone), []);
}

#[test]
fn repointing_the_root_moves_every_path_under_it() {
    let from = Path::new("/Volumes/Old/library");
    let to = Path::new("/Users/me/Music");

    assert_eq!(
        repointed(
            Path::new("/Volumes/Old/library/Broadcast - Tender Buttons/01 Paper Girl.flac"),
            from,
            to
        ),
        Some(PathBuf::from(
            "/Users/me/Music/Broadcast - Tender Buttons/01 Paper Girl.flac"
        ))
    );
    assert_eq!(
        repointed(Path::new("/elsewhere/file.flac"), from, to),
        None,
        "a path outside the old root is not rewritten"
    );
}

/// The tools read what filing wrote: the query joins the track's path to its release's Discogs data.
#[test]
fn filed_tracks_come_with_their_release_metadata() {
    let conn = open_in_memory().unwrap();
    let release = ReleaseBuilder::new(ReleaseId(1))
        .tracks(&["1"])
        .track_title("1", "Paper Girl")
        .filed("1", FileId(7))
        .build()
        .unwrap();
    save_release(&conn, None, &release).unwrap();

    let tracks = filed_tracks(&conn).unwrap();

    assert_eq!(tracks.len(), 1);
    assert_eq!(tracks[0].file, FileId(7));
    assert_eq!(tracks[0].title, "Paper Girl");
    assert_eq!(tracks[0].artist, "Artist");
    assert!(
        tracks[0].path.is_absolute(),
        "the path is where the file is"
    );
    let Some(TrackOutcome::Filed { path, .. }) = Some(release.tracks[0].outcome.clone()) else {
        panic!("the fixture is filed");
    };
    assert_eq!(tracks[0].path, PathBuf::from(path));
}

#[test]
fn a_renamed_file_uses_the_library_ports_rename() {
    // The port is what moves a file, so a fake can prove the source is gone and the target exists.
    let dir = std::env::temp_dir().join(format!("dss-tools-rename-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let from = dir.join("from.flac");
    std::fs::write(&from, b"audio").unwrap();
    let to = dir.join("to.flac");

    StdLibraryFs.rename(&from, &to).unwrap();

    assert!(!from.exists(), "the old name is gone");
    assert!(to.exists(), "the new name is there");
    std::fs::remove_dir_all(&dir).ok();
}

/// The 24-Carat Black folder: one album under two naming conventions, the second repeating the performer with a
/// "The" the release artist does not carry. The release says "24 Carat Black", the vinyl rip's files say "The
/// 24-Carat Black", so `library_stem` cannot strip the credit and the two spellings get different keys — which is
/// exactly what the credited-name pass is for.
fn two_rips(root: &Path) -> Vec<FiledTrack> {
    let durations = [
        (
            "01. Synopsis One In The Ghetto God Save The World.flac",
            519.0_f64,
        ),
        (
            "1. The 24-Carat Black - Synopsis One In The Ghetto God Save The World.flac",
            516.8,
        ),
        ("02. Poverty's Paradise.flac", 762.9),
        ("03. Brown-Baggin'.flac", 406.7),
        ("08. 24-Carat Black (Theme).flac", 435.0),
    ];
    std::fs::create_dir_all(root).unwrap();
    durations
        .iter()
        .enumerate()
        .map(|(index, (name, wanted))| {
            let path = root.join(name);
            // A real FLAC at the length the pair needs: the check reads the header, not a field.
            let status = std::process::Command::new("ffmpeg")
                .args(["-v", "quiet", "-y", "-f", "lavfi", "-i"])
                .arg(format!("sine=frequency=440:duration={wanted}"))
                .arg("-c:a")
                .arg("flac")
                .arg(&path)
                .status()
                .expect("ffmpeg writes the fixture");
            assert!(status.success(), "generated {name}");
            FiledTrack {
                release: ReleaseId(7),
                file: FileId(i64::try_from(index).unwrap()),
                path,
                artist: "24 Carat Black".into(),
                album: "Ghetto: Misfortune's Wealth".into(),
                title: name.to_string(),
                position: String::new(),
                same_title_at: Vec::new(),
                shared: false,
                year: Some(1973),
                genres: Vec::new(),
                styles: Vec::new(),
                label: None,
                catalog_number: None,
                tagged_size: None,
                tagged_at: None,
            }
        })
        .collect()
}

#[test]
fn two_naming_conventions_for_one_album_are_a_credited_duplicate() {
    let dir = std::env::temp_dir().join(format!("dss-tools-rips-{}", std::process::id()));
    let tracks = two_rips(&dir);

    let found = duplicates(&tracks);

    assert_eq!(found.len(), 1);
    assert_eq!(
        found[0].title,
        "01. Synopsis One In The Ghetto God Save The World.flac"
    );
    assert_eq!(found[0].release, ReleaseId(7));
    assert!(found[0].credited_variant);
    // The plainer name comes first: it is the one worth keeping.
    assert_eq!(
        found[0]
            .copies
            .iter()
            .map(|copy| copy.file)
            .collect::<Vec<_>>(),
        [FileId(0), FileId(1)]
    );

    std::fs::remove_dir_all(&dir).ok();
}
#[test]
fn a_credited_name_whose_length_disagrees_is_a_different_recording() {
    let dir = std::env::temp_dir().join(format!("dss-tools-takes-{}", std::process::id()));
    let mut tracks = two_rips(&dir);
    // The vinyl rip of the same title at three minutes instead of the digital five: two recordings, not a copy.
    let shorter =
        dir.join("1. The 24-Carat Black - Synopsis One In The Ghetto God Save The World.flac");
    let status = std::process::Command::new("ffmpeg")
        .args(["-v", "quiet", "-y", "-f", "lavfi", "-i"])
        .arg("sine=frequency=440:duration=180")
        .args(["-c:a", "flac", "-f", "flac", "-y"])
        .arg(&shorter)
        .status()
        .expect("ffmpeg rewrites the fixture");
    assert!(status.success());
    tracks[1].path = shorter;

    assert_eq!(duplicates(&tracks), [], "different lengths are two takes");
    std::fs::remove_dir_all(&dir).ok();
}

/// Writes a real audio file of `secs` seconds under `root`, so the scan reads a header rather than a field.
fn audio(root: &Path, name: &str, secs: u32) -> PathBuf {
    std::fs::create_dir_all(root).unwrap();
    let path = root.join(name);
    let codec = match name.rsplit('.').next().unwrap_or_default() {
        "mp3" => "libmp3lame",
        "aif" | "aiff" => "pcm_s16be",
        _ => "flac",
    };
    let status = std::process::Command::new("ffmpeg")
        .args(["-v", "quiet", "-y", "-f", "lavfi", "-i"])
        .arg(format!("sine=frequency=440:duration={secs}"))
        .args(["-c:a", codec])
        .arg(&path)
        .status()
        .expect("ffmpeg writes the fixture");
    assert!(status.success(), "generated {name}");
    path
}

/// `Release 1426`: six FLAC tracks the database knows, beside a lossy rip of the same takes it has no row for.
#[test]
fn a_lossy_copy_beside_its_lossless_track_is_a_candidate() {
    let dir = std::env::temp_dir().join(format!("dss-scan-lossy-{}", std::process::id()));
    drop(std::fs::remove_dir_all(&dir));
    audio(&dir, "01 - Give Some More.flac", 5);
    audio(&dir, "01 Give Some More.mp3", 5);

    let kept = track(
        1426,
        1,
        dir.join("01 - Give Some More.flac").to_str().unwrap(),
        "Give Some More",
    );
    let scan = scan_folder(&dir, &[&kept]);

    assert_eq!(scan.candidates.len(), 1);
    assert_eq!(scan.candidates[0].why, CopyReason::LossyCopy);
    assert!(scan.candidates[0].path.ends_with("01 Give Some More.mp3"));
    assert_eq!(scan.candidates[0].kept, kept.path);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn an_aif_beside_its_flac_is_a_candidate() {
    let dir = std::env::temp_dir().join(format!("dss-scan-aif-{}", std::process::id()));
    drop(std::fs::remove_dir_all(&dir));
    audio(&dir, "01 - Give Some More.flac", 5);
    audio(&dir, "01 Give Some More.aif", 5);

    let kept = track(
        1426,
        1,
        dir.join("01 - Give Some More.flac").to_str().unwrap(),
        "Give Some More",
    );
    let scan = scan_folder(&dir, &[&kept]);

    assert_eq!(
        scan.candidates.len(),
        1,
        "an AIF beside its FLAC is redundant"
    );
    assert_eq!(scan.candidates[0].why, CopyReason::WorseLossless);
    assert!(scan.candidates[0].path.ends_with("01 Give Some More.aif"));
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_flac_never_deletes_another_flac_of_the_same_length() {
    let dir = std::env::temp_dir().join(format!("dss-scan-flac2-{}", std::process::id()));
    drop(std::fs::remove_dir_all(&dir));
    audio(&dir, "01 - One.flac", 5);
    audio(&dir, "01 One (2).flac", 5);

    let kept = track(1, 1, dir.join("01 - One.flac").to_str().unwrap(), "One");
    let scan = scan_folder(&dir, &[&kept]);

    assert_eq!(
        scan.candidates,
        [],
        "an equally-ranked lossless copy is left alone: the folder may hold a genuine second copy"
    );
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_wav_is_redundant_beside_its_flac() {
    let dir = std::env::temp_dir().join(format!("dss-scan-wav-{}", std::process::id()));
    drop(std::fs::remove_dir_all(&dir));
    audio(&dir, "01 - One.flac", 5);
    audio(&dir, "01 One.wav", 5);

    let kept = track(1, 1, dir.join("01 - One.flac").to_str().unwrap(), "One");
    let scan = scan_folder(&dir, &[&kept]);

    assert_eq!(scan.candidates.len(), 1);
    assert_eq!(scan.candidates[0].why, CopyReason::WorseLossless);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn two_lossy_files_of_one_track_delete_neither() {
    let dir = std::env::temp_dir().join(format!("dss-scan-lossy2-{}", std::process::id()));
    drop(std::fs::remove_dir_all(&dir));
    audio(&dir, "01 - Paper Girl.flac", 5);
    audio(&dir, "01 Paper Girl.mp3", 5);
    audio(&dir, "01 Paper Girl (2).mp3", 5);

    let kept = track(
        1,
        1,
        dir.join("01 - Paper Girl.flac").to_str().unwrap(),
        "Paper Girl",
    );
    let scan = scan_folder(&dir, &[&kept]);

    assert_eq!(
        scan.candidates.len(),
        2,
        "both MP3s are lossy copies of the FLAC"
    );
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_folder_with_many_untracked_files_is_reported_and_still_yields_candidates() {
    let dir = std::env::temp_dir().join(format!("dss-scan-extra-{}", std::process::id()));
    drop(std::fs::remove_dir_all(&dir));
    // Six indexed tracks, as release 1426 has …
    let mut known = Vec::new();
    for index in 1..=6 {
        let path = audio(&dir, &format!("{index:02} - Track {index}.flac"), 3);
        known.push(track(
            1426,
            index,
            path.to_str().unwrap(),
            &format!("Track {index}"),
        ));
    }
    // … and thirteen files the index does not know, which crosses the report threshold.
    for index in 1..=6 {
        audio(&dir, &format!("{index:02} Track {index}.mp3"), 3);
    }
    for index in 1..=7 {
        audio(&dir, &format!("{index:02} Other {index}.mp3"), 11);
    }
    let refs: Vec<&FiledTrack> = known.iter().collect();

    let scan = scan_folder(&dir, &refs);

    let extra = scan
        .extra_copies
        .expect("thirteen untracked files cross the threshold");
    assert_eq!(extra.indexed, 6);
    assert_eq!(extra.untracked, 13);
    assert_eq!(extra.untracked_paths.len(), 13);
    assert_eq!(
        scan.candidates.len(),
        6,
        "the report does not suppress the lossy copies it can still recognise"
    );
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_file_whose_header_cannot_be_read_is_never_a_candidate() {
    let dir = std::env::temp_dir().join(format!("dss-scan-broken-{}", std::process::id()));
    drop(std::fs::remove_dir_all(&dir));
    audio(&dir, "01 - Paper Girl.flac", 5);
    // A truncated download: the name pairs, the bytes are not audio.
    std::fs::write(dir.join("01 Paper Girl.mp3"), b"not audio").unwrap();

    let kept = track(
        1,
        1,
        dir.join("01 - Paper Girl.flac").to_str().unwrap(),
        "Paper Girl",
    );
    let scan = scan_folder(&dir, &[&kept]);

    assert_eq!(
        scan.candidates,
        [],
        "R12: a duration that cannot be read is not evidence of a duplicate"
    );
    assert_eq!(scan.untracked.len(), 1, "it is still listed as untracked");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_same_length_file_with_a_different_name_is_not_a_candidate() {
    // This started as a test of "duration is the whole signal". It is not: a length coincidence destroyed audio on
    // the live library, so the names must agree first and the length only confirms.
    let dir = std::env::temp_dir().join(format!("dss-scan-ambiguous-{}", std::process::id()));
    drop(std::fs::remove_dir_all(&dir));
    audio(&dir, "01 - Paper Girl.flac", 3);
    audio(&dir, "07 Something Else.mp3", 3);

    let kept = track(
        1,
        1,
        dir.join("01 - Paper Girl.flac").to_str().unwrap(),
        "Paper Girl",
    );
    let scan = scan_folder(&dir, &[&kept]);

    assert_eq!(
        scan.candidates,
        [],
        "a different name is a different track, whatever its length"
    );
    std::fs::remove_dir_all(&dir).ok();
}

fn retag_all(tracks: &[FiledTrack]) -> Retagged {
    retag(
        &FileTagWriter,
        &FileLocks::default(),
        tracks,
        &std::sync::atomic::AtomicBool::new(false),
        &|_, _| {},
    )
}

#[test]
fn a_pass_writes_the_tags_discogs_knows() {
    let dir = tempfile::tempdir().unwrap();
    let path = audio(dir.path(), "01 - Paper Girl.flac", 5);
    let mut rich = track(1, 1, path.to_str().unwrap(), "Paper Girl");
    rich.styles = vec!["Fusion".into(), "Jazz-Funk".into()];
    rich.label = Some("The Rocket Record Company".into());

    let applied = retag_all(std::slice::from_ref(&rich));

    assert_eq!(
        applied.tagged.len(),
        1,
        "the track was retagged: {:?}",
        applied.failed
    );
    // Read the file back and confirm the fields landed, not just that the call returned.
    let current = dss_core::library::report::tag_snapshot(&rich.path).expect("a readable tag");
    assert_eq!(current.label.as_deref(), Some("The Rocket Record Company"));
    assert_eq!(current.album.as_deref(), Some("Tender Buttons"));
    assert!(
        dss_core::library::read_audio(&rich.path).is_some(),
        "still audio"
    );
}

/// One file has one title: two rows would write theirs over each other, for ever.
#[test]
fn a_pass_leaves_a_file_of_two_tracks_alone_and_says_so() {
    let dir = tempfile::tempdir().unwrap();
    let path = audio(dir.path(), "Untitled.flac", 5);
    let before = std::fs::read(&path).unwrap();
    let mut one = track(1, 1, path.to_str().unwrap(), "Untitled");
    one.shared = true;

    let applied = retag_all(&[one.clone(), one]);

    assert_eq!((applied.tagged.len(), applied.unchanged), (0, 0));
    assert_eq!(applied.failed.len(), 2);
    assert!(applied.failed[0].contains("several tracks use this file"));
    assert_eq!(std::fs::read(&path).unwrap(), before);
}

/// The name gate. Duration alone said yes to all of these; every one is a different track, and deleting on that
/// signal destroys audio. These are real pairs the dry run produced on the live library.
#[test]
fn two_different_tracks_of_the_same_length_are_never_a_pair() {
    let same_length = [
        ("10 Big T.mp3", "06 - Jade 4U - Rock It To The Bone.flac"),
        ("06 Big Brother.mp3", "10 I Am a Woman.flac"),
        ("10 I Am A Woman.mp3", "06 Big Brother.flac"),
        (
            "10. Whitey On The Moon.mp3",
            "04 No Knock (without Intro).aiff",
        ),
        ("06-Uptown Downtown.mp3", "04 - A Lotta Colada.flac"),
        (
            "Why Don't You.aiff",
            "Cleo Sol - Rose in the Dark - 05 - Rose in the Dark.flac",
        ),
        // Only the version is shared: every track of a house EP ends like this.
        ("Beta (Original Mix).mp3", "Alpha (Original Mix).flac"),
        ("02 Beta (Radio Edit).mp3", "01 Alpha (Radio Edit).flac"),
        ("Original Mix.mp3", "Artist - Alpha - Original Mix.flac"),
        ("Artist - Intro.mp3", "Intro.flac"),
        // One title inside another, with no credit between them.
        ("My Paper Girl.mp3", "Paper Girl.flac"),
        ("Not Tonight Love.mp3", "Tonight Love.flac"),
        ("Anti-Hero Song.mp3", "Hero Song.flac"),
        // One title at two places of the record.
        ("01 Interlude Blue.mp3", "11 Interlude Blue.flac"),
        ("A1 Untitled.mp3", "B1 Untitled.flac"),
        ("1-01 Interlude Blue.mp3", "2-01 Interlude Blue.flac"),
        ("Etude 1.mp3", "Etude 2.flac"),
        // Signs no fold can read are still a name.
        ("\u{6771}\u{4eac}.mp3", "\u{5927}\u{962a}.flac"),
    ];
    for (gone, kept) in same_length {
        assert!(
            !same_track_name(Path::new(gone), Path::new(kept)),
            "{gone} is not {kept}"
        );
    }
}

#[test]
fn the_same_track_under_two_decorations_is_one_track() {
    let pairs = [
        // Numbering that differs by a separator or a prefix.
        ("01 - Give Some More.flac", "01 Give Some More.aif"),
        ("01 Give Some More.aif", "1 01 - Give Some More.flac"),
        // A performer credit the other name leaves out.
        ("1-06 Easing.flac", "06 - george & glen miller - easing.mp3"),
        // A peer's site tag in the name.
        (
            "01-jimmy bennett x the family--hold that groove-5586de32.flac",
            "01 - Hold That Groove.mp3",
        ),
        ("Alpha (Original Mix).mp3", "01 - Alpha (Original Mix).flac"),
        ("A1 - Broadcast - Paper Girl.mp3", "Paper Girl.flac"),
        ("01-broadcast-paper_girl.mp3", "Paper Girl.flac"),
        ("Cafe\u{301} Noir.mp3", "Caf\u{e9} Noir.flac"),
    ];
    for (a, b) in pairs {
        assert!(
            same_track_name(Path::new(a), Path::new(b)),
            "{a} should pair with {b}"
        );
    }
}

#[test]
fn a_duration_match_alone_no_longer_pairs_two_different_tracks() {
    let dir = std::env::temp_dir().join(format!("dss-scan-names-{}", std::process::id()));
    drop(std::fs::remove_dir_all(&dir));
    // Same length, different songs: the fixture that used to produce a deletion.
    audio(&dir, "10 - I Am a Woman.flac", 5);
    audio(&dir, "06 Big Brother.mp3", 5);

    let kept = track(
        1,
        1,
        dir.join("10 - I Am a Woman.flac").to_str().unwrap(),
        "I Am a Woman",
    );
    let scan = scan_folder(&dir, &[&kept]);

    assert_eq!(
        scan.candidates,
        [],
        "the names disagree, so the length is a coincidence and nothing is deleted"
    );
    std::fs::remove_dir_all(&dir).ok();
}
/// A tagging pass must not move a file: every other app holding the old path stops resolving it.
#[test]
fn a_pass_leaves_every_path_exactly_as_it_was() {
    let dir = std::env::temp_dir().join(format!("dss-norename-{}", std::process::id()));
    drop(std::fs::remove_dir_all(&dir));
    std::fs::create_dir_all(&dir).unwrap();
    // A name the filing rules would never give it.
    let messy = audio(&dir, "01 - Broadcast - Paper Girl (2005).flac", 3);
    let before = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(Result::ok)
        .map(|e| e.file_name())
        .collect::<Vec<_>>();

    let track = track(1, 1, messy.to_str().unwrap(), "Paper Girl");
    assert_eq!(retag_all(&[track]).tagged.len(), 1);

    assert!(messy.exists(), "the file is still at its old path");
    let after = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(Result::ok)
        .map(|e| e.file_name())
        .collect::<Vec<_>>();
    assert_eq!(before, after, "the folder listing is unchanged");
    drop(std::fs::remove_dir_all(&dir));
}

#[test]
fn a_file_that_already_says_what_the_patch_wants_is_not_written_again() {
    let dir = std::env::temp_dir().join(format!("dss-unchanged-{}", std::process::id()));
    drop(std::fs::remove_dir_all(&dir));
    std::fs::create_dir_all(&dir).unwrap();
    let path = audio(&dir, "01 - Paper Girl.flac", 3);
    let track = track(1, 1, path.to_str().unwrap(), "Paper Girl");
    let tracks = [track];

    let first = retag_all(&tracks);
    assert_eq!(first.tagged.len(), 1, "the first pass writes the file");
    assert_eq!(first.unchanged, 0);

    // Read-only from here: a second write would fail rather than be skipped, so passing proves nothing was opened
    // for writing.
    let mut perms = std::fs::metadata(&path).unwrap().permissions();
    perms.set_readonly(true);
    std::fs::set_permissions(&path, perms).unwrap();

    let second = retag_all(&tracks);

    let mut perms = std::fs::metadata(&path).unwrap().permissions();
    #[expect(
        clippy::permissions_set_readonly_false,
        reason = "the temp directory has to be removable"
    )]
    perms.set_readonly(false);
    std::fs::set_permissions(&path, perms).unwrap();

    assert_eq!(second.tagged, [], "nothing was written");
    assert_eq!(second.unchanged, 1, "it is reported as already correct");
    assert!(
        second.failed.is_empty(),
        "an already-tagged file is not reopened for writing: {:?}",
        second.failed
    );
    assert_eq!(
        second.files.len(),
        1,
        "and its size is recorded, so the store can mark it tagged"
    );
    drop(std::fs::remove_dir_all(&dir));
}

#[test]
fn junk_names_are_not_listed_as_untracked() {
    assert!(is_untracked_junk("cover.jpg"));
    assert!(is_untracked_junk(".smbdeleteABC"));
    assert!(!is_library_audio_name("cover.jpg"));
    assert!(is_library_audio_name("01 - Paper Girl.flac"));

    let dir = std::env::temp_dir().join(format!("dss-scan-junk-{}", std::process::id()));
    drop(std::fs::remove_dir_all(&dir));
    let flac = audio(&dir, "01 - Paper Girl.flac", 3);
    std::fs::write(dir.join("cover.jpg"), b"jpeg").unwrap();
    std::fs::write(dir.join(".smbdeleteX"), b"x").unwrap();
    let kept = track(1, 1, flac.to_str().unwrap(), "Paper Girl");
    let scan = scan_folder(&dir, &[&kept]);
    assert_eq!(scan.untracked.len(), 0);
    drop(std::fs::remove_dir_all(&dir));
}
