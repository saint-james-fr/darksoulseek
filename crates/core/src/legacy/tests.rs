//! `legacy.rs` tests, split out to keep the module under the size limit.

use super::{
    DOWNLOADED, GuessedTrack, LegacyRelease, existing, filed_by_position, import_into,
    legacy_scope, parse_env, parse_time, read_legacy, track_from_path, tracklist_for,
    tracklist_from_json, tracks_for,
};
use domain::Scope;

#[test]
fn a_numbered_file_becomes_a_track() {
    let track = track_from_path(
        "/music/library/Broadcast - Tender Buttons/01 Paper Girl.flac",
        0,
    )
    .expect("a track");
    assert_eq!(track.position, "1");
    assert_eq!(track.title, "Paper Girl");
    assert!(track.guessed);
}

#[test]
fn a_separator_after_the_number_is_dropped() {
    for (path, title) in [
        ("/x/02 - Microscopic.flac", "Microscopic"),
        ("/x/3. Black Cat.mp3", "Black Cat"),
        ("/x/04_Where Youth.flac", "Where Youth"),
    ] {
        assert_eq!(
            track_from_path(path, 0).expect("a track").title,
            title,
            "{path}"
        );
    }
}

#[test]
fn a_dotted_title_keeps_its_dots() {
    let track = track_from_path("/x/05 Mr. Tambourine Man.flac", 0).expect("a track");
    assert_eq!(track.title, "Mr. Tambourine Man");
}

#[test]
fn an_unnumbered_file_takes_its_place_in_the_folder() {
    let track = track_from_path("/x/Black Cat.flac", 4).expect("a track");
    assert_eq!(track.position, "5", "its place in the folder's order");
    assert_eq!(track.title, "Black Cat");
    assert!(
        track.guessed,
        "and the page can say it was read off the name"
    );
}

#[test]
fn a_bare_number_is_a_title_not_a_position() {
    let track = track_from_path("/x/1999.flac", 0).expect("a track");
    assert_eq!(track.position, "1");
    assert_eq!(track.title, "1999");
}

#[test]
fn a_tracklist_never_repeats_a_position() {
    let files = vec![
        "/x/01 First.flac".to_owned(),
        "/x/01 Second.flac".to_owned(),
        "/x/02 Third.flac".to_owned(),
    ];
    let (tracks, unreadable) = tracklist_for(&files);
    assert_eq!(unreadable, 0);
    let positions: Vec<&str> = tracks.iter().map(|t| t.position.as_str()).collect();
    let unique: std::collections::HashSet<&&str> = positions.iter().collect();
    assert_eq!(
        positions.len(),
        unique.len(),
        "no position twice: {positions:?}"
    );
}

#[test]
fn a_release_in_the_collection_is_a_collection_release() {
    let release = legacy_release(true, Some("2024-01-01T00:00:00Z"));
    assert_eq!(legacy_scope(&release), Scope::Collection);
}

#[test]
fn a_want_is_the_wantlist_even_when_not_owned() {
    let release = legacy_release(false, Some("2024-01-01T00:00:00Z"));
    assert_eq!(legacy_scope(&release), Scope::Wantlist);
}

#[test]
fn neither_owned_nor_wanted_is_an_other_release() {
    assert_eq!(legacy_scope(&legacy_release(false, None)), Scope::Other);
}

#[test]
fn times_are_read_the_way_the_old_app_wrote_them() {
    // 2024-03-01T12:34:56Z
    let at = parse_time("2024-03-01T12:34:56Z").expect("a time");
    assert_eq!(at.0, 1_709_296_496_000);
    assert_eq!(parse_time("not a date"), None);
    assert_eq!(
        parse_time(""),
        None,
        "a missing date is absent, not an error"
    );
}

#[test]
fn the_env_reader_handles_quotes_and_comments() {
    let pairs =
        parse_env("# a comment\nDISCOGS_TOKEN=abc123\nSOULSEEK_PASSWORD=\"p@ss word\"\n\nEMPTY=\n");
    assert_eq!(
        pairs,
        vec![
            ("DISCOGS_TOKEN".to_owned(), "abc123".to_owned()),
            ("SOULSEEK_PASSWORD".to_owned(), "p@ss word".to_owned()),
            ("EMPTY".to_owned(), String::new()),
        ]
    );
}

#[test]
fn a_stored_tracklist_is_the_tracklist() {
    let stored =
        r#"[{"position":"A1","title":"Loose Leaves"},{"position":"A2","title":"Song for You"}]"#;
    let tracks = tracklist_from_json(stored);
    assert_eq!(
        tracks,
        vec![
            GuessedTrack {
                position: "A1".into(),
                title: "Loose Leaves".into(),
                guessed: false
            },
            GuessedTrack {
                position: "A2".into(),
                title: "Song for You".into(),
                guessed: false
            },
        ]
    );
}

#[test]
fn an_unreadable_tracklist_falls_back_to_the_files() {
    assert!(tracklist_from_json("not json").is_empty());
    let release = LegacyRelease {
        files: vec!["/x/01 First.flac".into(), "/x/02 Second.flac".into()],
        tracklist: tracklist_from_json("not json"),
        ..legacy_release(true, None)
    };
    // The file names say the release has two tracks; the import must not invent a shape from a broken column.
    assert_eq!(tracks_for(&release).0.len(), 2);
}

#[test]
fn a_real_tracklist_keeps_the_tracks_no_file_holds() {
    let release = LegacyRelease {
        files: vec!["/x/01 First.flac".into(), "/x/02 Second.flac".into()],
        tracklist: tracklist_from_json(
            r#"[{"position":"A1","title":"First"},{"position":"A2","title":"Second"},
                {"position":"B1","title":"Third"},{"position":"B2","title":"Fourth"}]"#,
        ),
        ..legacy_release(true, None)
    };
    let (tracks, unreadable) = tracks_for(&release);
    assert_eq!(tracks.len(), 4);
    assert_eq!(unreadable, 0);
}

#[test]
fn a_file_is_matched_to_the_position_it_starts_with() {
    let release = LegacyRelease {
        files: vec![
            "/x/03 Third.flac".into(),
            "/x/01 First.flac".into(),
            "/x/02 Second.flac".into(),
        ],
        ..legacy_release(true, None)
    };
    assert_eq!(
        filed_by_position(&release, 1).map(String::as_str),
        Some("/x/02 Second.flac"),
        "the second track is the second file"
    );
    assert_eq!(
        filed_by_position(&release, 2).map(String::as_str),
        Some("/x/03 Third.flac"),
        "order in the table does not matter, the number does"
    );
    assert_eq!(filed_by_position(&release, 3), None, "no fourth file");
}

#[test]
fn a_replayed_tracklist_replaces_the_file_names() {
    let mut writer = crate::store::open_in_memory().unwrap();
    // The old app, in its own file: one release with Discogs' six-track tracklist and the two files it holds.
    let path = std::env::temp_dir().join(format!("legacy-replay-{}.db", std::process::id()));
    let mut legacy = crate::store::open(&path).unwrap();
    let tx = legacy.transaction().unwrap();
    tx.execute_batch(
        "DROP TABLE IF EXISTS releases;
         DROP TABLE IF EXISTS library_files;
         CREATE TABLE releases (release_id INTEGER PRIMARY KEY, artist TEXT NOT NULL, title TEXT NOT NULL,
             catalog_number TEXT NOT NULL, label TEXT, format TEXT, released_year INTEGER, date_added TEXT,
             in_collection INTEGER NOT NULL, wantlist_added_at TEXT, status TEXT NOT NULL, cover_url TEXT,
             thumb_url TEXT, tracklist TEXT);
         CREATE TABLE library_files (path TEXT PRIMARY KEY, release_id INTEGER NOT NULL);",
    )
    .unwrap();
    let tracklist = r#"[{"position":"A1","title":"Pulse"},{"position":"A2","title":"Morfe"},
        {"position":"B1","title":"Third"},{"position":"B2","title":"Fourth"},
        {"position":"C1","title":"Fifth"},{"position":"C2","title":"Sixth"}]"#;
    tx.execute(
        "INSERT INTO releases (release_id, artist, title, catalog_number, in_collection, status, tracklist)
         VALUES (12, 'Forme', 'Pulse Fiction', 'WARP123', 1, 'downloaded', ?1)",
        [tracklist],
    )
    .unwrap();
    for file in ["/x/01 Pulse.flac", "/x/02 Morfe.flac"] {
        tx.execute(
            "INSERT INTO library_files (path, release_id) VALUES (?1, 12)",
            [file],
        )
        .unwrap();
    }
    tx.commit().unwrap();

    // The import, with the fix: the release gets its six tracks and the two files are filed against them.
    let imported = import_into(&mut writer, &legacy).unwrap();
    assert_eq!(imported.releases, 1);
    let id = {
        let read = read_legacy(&legacy).unwrap();
        existing(&read[0], &writer).unwrap().unwrap()
    };
    let after = crate::release::store::load_release(&writer, id)
        .unwrap()
        .unwrap();
    assert_eq!(
        after.tracks.len(),
        6,
        "the real tracklist, not the two files"
    );
    assert_eq!(
        after
            .tracks
            .iter()
            .filter(|track| track.outcome.is_filed())
            .count(),
        2,
        "the two files still say which tracks are filed"
    );
    assert_eq!(
        domain::Rollup::of(&after).status(),
        domain::ReleaseStatus::NotHunted
    );
}

fn legacy_release(in_collection: bool, wanted_at: Option<&str>) -> LegacyRelease {
    LegacyRelease {
        discogs: 1,
        artist: "Broadcast".into(),
        title: "Tender Buttons".into(),
        catalog_number: "WARP123".into(),
        label: None,
        format: None,
        year: Some(2005),
        added_at: None,
        in_collection,
        wanted_at: wanted_at.and_then(parse_time),
        status: DOWNLOADED.into(),
        tracklist: Vec::new(),
        files: Vec::new(),
        cover_url: None,
        thumb_url: None,
    }
}
