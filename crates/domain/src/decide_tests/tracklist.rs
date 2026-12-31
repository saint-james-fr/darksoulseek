//! A new tracklist over the one the release has: a Discogs refresh, another pressing, a picked folder.

use super::*;

#[test]
pub(super) fn a_tracklist_refresh_carries_a_filed_file_to_its_new_position() {
    let release = ReleaseBuilder::new(ReleaseId(1))
        .discogs(DiscogsId(42))
        .tracks(&["1", "2"])
        .track_title("1", "The Musician")
        .track_title("2", "Hello Again")
        .filed("1", FileId(7))
        .build()
        .unwrap();
    let fetched = FetchedRelease {
        discogs: DiscogsId(42),
        master_id: None,
        catalog: catalog("Musicmagic"),
        tracks: vec![
            FetchedTrack {
                position: "A1".into(),
                title: "The Musician".into(),
                duration: None,
            },
            FetchedTrack {
                position: "A2".into(),
                title: "Hello Again".into(),
                duration: None,
            },
        ],
    };
    let decision = decide(
        &release,
        Input::TracklistReplaced(Box::new(fetched)),
        &now_ctx(),
    )
    .unwrap();
    let positions: Vec<String> = decision
        .release
        .tracks
        .iter()
        .map(|track| track.position.0.clone())
        .collect();
    assert_eq!(positions, ["A1", "A2"]);
    let a1 = decision.release.track(&Position("A1".into())).unwrap();
    match &a1.outcome {
        TrackOutcome::Filed { file, path } => {
            assert_eq!(*file, FileId(7));
            assert_eq!(path, "/library/Album/1.flac");
        }
        TrackOutcome::Missing => panic!("the file must follow the title"),
    }
    assert_eq!(
        decision.history.first(),
        Some(&History::TracklistFetched {
            added: vec!["A1".into(), "A2".into()],
            removed: vec!["1".into(), "2".into()],
        })
    );
}

#[test]
fn re_picking_a_release_keeps_what_is_already_filed() {
    let fetched_first = decide(
        &Release::empty(ReleaseId(1)),
        fetch_input(&["A1", "A2"]),
        &now_ctx(),
    )
    .unwrap()
    .release;
    let mut owned = fetched_first;
    owned.scope = Scope::Collection;
    owned.tracks[0].outcome = TrackOutcome::Filed {
        file: FileId(1),
        path: "/library/Album/A1.flac".into(),
    };

    let repicked = decide(
        &owned,
        Input::ManualRelease(Box::new(fetched(&["A1", "A2", "A3"]))),
        &now_ctx(),
    )
    .unwrap()
    .release;

    assert_eq!(
        repicked.scope,
        Scope::Collection,
        "an owned release stays owned when it is picked again"
    );
    assert!(
        repicked.tracks[0].outcome.is_filed(),
        "re-picking never unfiles a track"
    );
    assert_eq!(repicked.tracks.len(), 3, "the new pressing's third track");
    assert!(repicked.tracks[2].wanted);
}

/// The same three songs under vinyl positions, as another pressing lists them.
fn vinyl() -> FetchedRelease {
    let mut vinyl = fetched(&["A1", "A2", "B1"]);
    for (track, title) in vinyl
        .tracks
        .iter_mut()
        .zip(["Track 1", "Track 2", "Track 3"])
    {
        title.clone_into(&mut track.title);
    }
    vinyl
}

#[test]
fn another_pressing_carries_files_ticks_and_downloads_to_its_positions() {
    let mut release = ReleaseBuilder::new(ReleaseId(1))
        .discogs(DiscogsId(1))
        .tracks(&["1", "2", "3"])
        .filed("1", FileId(7))
        .unwanted("2")
        .source("bob", &["3"])
        .transfer("1:3", "3", "bob", TransferState::InProgress { bytes: 1 })
        .build()
        .unwrap();
    release.sources[0].found_by = FoundBy::TrackSearch("3".into());
    let folder = PickedFolder {
        artist: "Artist".into(),
        title: "Album".into(),
        source: release.sources[0].clone(),
        tracks: vinyl().tracks,
    };

    for input in [
        Input::ManualRelease(Box::new(vinyl())),
        Input::PickedFolder(Box::new(folder)),
        Input::TracklistReplaced(Box::new(FetchedRelease {
            discogs: DiscogsId(1),
            ..vinyl()
        })),
    ] {
        let d = decide(&release, input, &now_ctx()).unwrap();

        let tracks = &d.release.tracks;
        assert_eq!(tracks.len(), 3);
        assert!(tracks[0].outcome.is_filed(), "the file follows its title");
        assert!(!tracks[1].wanted, "so does the tick");
        assert_eq!(d.release.transfers.len(), 1);
        assert_eq!(d.release.transfers[0].track, "B1".into());
        assert!(
            d.release
                .sources
                .iter()
                .any(|source| source.found_by == FoundBy::TrackSearch("B1".into()))
        );
        assert_eq!(d.jobs, [], "nothing is asked again or stopped");
        assert_eq!(
            d.history[0],
            History::TracklistFetched {
                added: vec!["A1".into(), "A2".into(), "B1".into()],
                removed: vec!["1".into(), "2".into(), "3".into()],
            }
        );
    }
}

#[test]
fn a_pressing_without_a_track_keeps_its_file_and_its_download() {
    let release = ReleaseBuilder::new(ReleaseId(1))
        .discogs(DiscogsId(1))
        .tracks(&["1", "2", "3", "4"])
        .filed("1", FileId(7))
        .transfer("1:2", "2", "bob", TransferState::InProgress { bytes: 1 })
        .transfer("1:3", "3", "bob", TransferState::Completed)
        .build()
        .unwrap();

    let d = decide(
        &release,
        Input::ManualRelease(Box::new(fetched(&["A1"]))),
        &now_ctx(),
    )
    .unwrap();

    let positions: Vec<&str> = d
        .release
        .tracks
        .iter()
        .map(|track| track.position.0.as_str())
        .collect();
    assert_eq!(positions, ["A1", "1", "2", "3"], "only the idle row goes");
    assert_eq!(d.release.transfers, release.transfers);
}

#[test]
fn replacing_the_tracklist_stops_the_downloads_of_the_rows_it_drops() {
    let release = ReleaseBuilder::new(ReleaseId(1))
        .discogs(DiscogsId(42))
        .tracks(&["1", "2"])
        .transfer("1:1", "1", "bob", TransferState::InProgress { bytes: 1 })
        .transfer("1:2", "2", "bob", TransferState::Completed)
        .build()
        .unwrap();

    let d = decide(
        &release,
        Input::TracklistReplaced(Box::new(fetched(&["A1"]))),
        &now_ctx(),
    )
    .unwrap();

    assert_eq!(d.release.transfers, []);
    assert_eq!(
        d.jobs,
        [JobPayload::CancelTransfers {
            release: ReleaseId(1),
            downloads: vec![release.transfers[0].download()],
        }]
    );
    assert_eq!(
        d.withdraw,
        [Withdraw::FileTrack("1:2".into())],
        "a file for a row that is gone would have no owner"
    );
}

/// The filing job of a finished download names the old position: it is queued again under the new one, and a copy
/// already running files the row its transfer moved to.
#[test]
fn a_finished_download_is_filed_at_its_new_position() {
    let mut release = ReleaseBuilder::new(ReleaseId(1))
        .discogs(DiscogsId(1))
        .tracks(&["1"])
        .transfer("1:1", "1", "bob", TransferState::Completed)
        .build()
        .unwrap();
    release.transfers[0].remote_path = "Music\\1.flac".into();
    let mut pressing = fetched(&["A1"]);
    pressing.tracks[0].title = "Track 1".into();

    let d = decide(
        &release,
        Input::ManualRelease(Box::new(pressing)),
        &now_ctx(),
    )
    .unwrap();
    assert_eq!(d.withdraw, [Withdraw::FileTrack("1:1".into())]);
    assert_eq!(
        d.jobs,
        [JobPayload::FileTrack {
            release: ReleaseId(1),
            transfer: "1:1".into(),
            position: "A1".into(),
            remote_path: "Music\\1.flac".into(),
        }]
    );

    let filed = decide(
        &d.release,
        Input::TrackFiled {
            transfer: "1:1".into(),
            file: FileId(3),
            album_folder: "/library/Album".into(),
            path: "/library/Album/1.flac".into(),
        },
        &now_ctx(),
    )
    .unwrap();
    assert!(filed.release.tracks[0].outcome.is_filed());
}

#[test]
pub(super) fn fetch_keeps_intent_adds_new_tracks_and_drops_unfiled_removed_ones() {
    let release = ReleaseBuilder::new(ReleaseId(1))
        .discogs(DiscogsId(42))
        .tracks(&["A1", "A2", "A3", "A4"])
        .unwanted("A1")
        .filed("A3", FileId(7))
        .build()
        .unwrap();

    let d = decide(&release, fetch_input(&["A1", "A2", "B1"]), &now_ctx()).unwrap();

    let positions: Vec<_> = d
        .release
        .tracks
        .iter()
        .map(|t| t.position.0.as_str())
        .collect();
    assert_eq!(positions, ["A1", "A2", "B1", "A3"]);
    assert!(!d.release.track(&"A1".into()).unwrap().wanted);
    assert!(d.release.track(&"B1".into()).unwrap().wanted);
    assert_eq!(
        d.history,
        [
            History::TracklistFetched {
                added: vec!["B1".into()],
                removed: vec!["A4".into()],
            },
            History::CatalogChanged,
        ]
    );
    assert!(d.jobs.is_empty());
}

#[test]
fn identical_fetch_is_a_noop() {
    let release = synced(&["A1", "A2"]);
    let d = decide(&release, fetch_input(&["A1", "A2"]), &now_ctx()).unwrap();
    assert!(d.is_noop(&release));
}

#[test]
fn tracklists_with_duplicate_or_blank_positions_are_rejected() {
    let release = synced(&[]);
    let cases = [
        (&["A1", "A1"][..], Rejected::DuplicatePosition("A1".into())),
        (&["A1", ""][..], Rejected::BlankPosition),
        (&["A1", "  "][..], Rejected::BlankPosition),
    ];
    for (positions, expected) in cases {
        assert_eq!(
            decide(&release, fetch_input(positions), &now_ctx()),
            Err(expected)
        );
    }
}

/// A pressing moves the download of `1` to `A1`; a later one lists another song as `1`.
#[test]
fn a_position_used_again_gets_a_transfer_of_its_own() {
    let mut release = ReleaseBuilder::new(ReleaseId(1))
        .tracks(&["A1", "1"])
        .source("bob", &["1"])
        .transfer("1:1", "A1", "bob", TransferState::InProgress { bytes: 1 })
        .build()
        .unwrap();
    release.sources[0].found_by = FoundBy::ReleaseSearch;

    let d = decide(
        &release,
        Input::DownloadTracks {
            positions: vec!["1".into()],
        },
        &now_ctx(),
    )
    .unwrap();

    let ids: Vec<&str> = d
        .release
        .transfers
        .iter()
        .map(|row| row.id.0.as_str())
        .collect();
    assert_eq!(ids, ["1:1", "1:1+"]);
}

fn pressing(tracks: &[(&str, &str)]) -> FetchedRelease {
    FetchedRelease {
        discogs: DiscogsId(1),
        master_id: None,
        catalog: catalog("Album"),
        tracks: tracks
            .iter()
            .map(|(position, title)| FetchedTrack {
                position: (*position).into(),
                title: (*title).into(),
                duration: None,
            })
            .collect(),
    }
}

/// A release with these tracks; the ones named in `filed` are filed at `/library/Album/<position>.flac`.
fn listing(tracks: &[(&str, &str)], filed: &[&str]) -> Release {
    let mut release = ReleaseBuilder::new(ReleaseId(1)).discogs(DiscogsId(1));
    for (position, title) in tracks {
        release = release.tracks(&[position]).track_title(position, title);
    }
    for (id, position) in (1..).zip(filed) {
        release = release.filed(position, FileId(id));
    }
    release.build().unwrap()
}

/// Each row as `position title`, and the position its file had before when it is filed.
fn rows(release: &Release) -> Vec<String> {
    release
        .tracks
        .iter()
        .map(|track| {
            let row = format!("{} {}", track.position.0, track.title);
            match &track.outcome {
                TrackOutcome::Filed { path, .. } => {
                    let name = path.rsplit('/').next().unwrap();
                    format!("{row} <- {}", name.trim_end_matches(".flac"))
                }
                TrackOutcome::Missing => row,
            }
        })
        .collect()
}

fn re_pick(release: &Release, tracks: &[(&str, &str)]) -> Decision {
    let input = Input::ManualRelease(Box::new(pressing(tracks)));
    decide(release, input, &now_ctx()).unwrap()
}

#[test]
fn repeated_titles_keep_their_order_when_both_tracklists_have_as_many() {
    let release = listing(
        &[("1", "Untitled"), ("2", "Untitled"), ("3", "Untitled")],
        &["3"],
    );
    let vinyl = [("A1", "Untitled"), ("A2", "Untitled"), ("B1", "Untitled")];

    let after = re_pick(&release, &vinyl).release;

    assert_eq!(
        rows(&after),
        ["A1 Untitled", "A2 Untitled", "B1 Untitled <- 3"]
    );
}

#[test]
fn the_filed_row_goes_first_when_titles_repeat_and_one_has_to_go() {
    let release = listing(&[("1", "Intro"), ("2", "Song"), ("3", "Intro")], &["3"]);

    let after = re_pick(&release, &[("A1", "Intro"), ("A2", "Song")]).release;

    assert_eq!(rows(&after), ["A1 Intro <- 3", "A2 Song"]);
}

/// One "Untitled" is filed and the new tracklist has three: any of them would be a guess.
#[test]
fn a_file_that_could_stand_for_several_tracks_stays_where_it_was() {
    let release = listing(&[("1", "Untitled"), ("2", "Song")], &["1"]);
    let vinyl = [("A1", "Untitled"), ("A2", "Untitled"), ("B1", "Song")];

    let after = re_pick(&release, &vinyl).release;
    assert_eq!(
        rows(&after),
        ["A1 Untitled", "A2 Untitled", "B1 Song", "1 Untitled <- 1"]
    );

    // "Refresh tracklist" keeps no row Discogs does not list: a guess is better than a file nobody owns.
    let input = Input::TracklistReplaced(Box::new(pressing(&vinyl)));
    let after = decide(&release, input, &now_ctx()).unwrap().release;
    assert_eq!(rows(&after), ["A1 Untitled <- 1", "A2 Untitled", "B1 Song"]);
}

#[test]
fn a_song_keeps_its_file_when_the_other_pressing_plays_it_at_another_position() {
    let mut release = listing(&[("1", "Foo"), ("2", "Bar")], &["1"]);
    release.tracks[1].wanted = false;

    let d = re_pick(&release, &[("1", "Bar"), ("2", "Foo")]);

    assert_eq!(rows(&d.release), ["1 Bar", "2 Foo <- 1"]);
    assert!(!d.release.tracks[0].wanted, "the tick follows its song too");
    assert_eq!(
        d.history[0],
        History::TracklistFetched {
            added: Vec::new(),
            removed: Vec::new(),
        },
        "no position came or went"
    );
}

#[test]
fn a_download_follows_its_song_to_a_position_another_download_leaves() {
    let mut release = listing(&[("1", "Foo"), ("2", "Bar")], &[]);
    release.transfers = ReleaseBuilder::new(ReleaseId(1))
        .tracks(&["1", "2"])
        .transfer("1:1", "1", "bob", TransferState::InProgress { bytes: 1 })
        .transfer("1:2", "2", "bob", TransferState::Requested)
        .build()
        .unwrap()
        .transfers;

    let d = re_pick(&release, &[("1", "Bar"), ("2", "Foo")]);

    let tracks: Vec<&str> = d
        .release
        .transfers
        .iter()
        .map(|row| row.track.0.as_str())
        .collect();
    assert_eq!(tracks, ["2", "1"]);
    assert_eq!(d.jobs, []);
}

/// The kept file is not on the new tracklist, and another song has its position now.
#[test]
fn a_file_the_new_tracklist_does_not_list_moves_aside_for_the_song_at_its_position() {
    let release = listing(&[("1", "Foo"), ("2", "Bar")], &["1", "2"]);

    let after = re_pick(&release, &[("1", "Bar")]).release;

    assert_eq!(rows(&after), ["1 Bar <- 2", "1+ Foo <- 1"]);
}

/// Discogs corrected a title: the row is the same track.
#[test]
fn a_renamed_title_keeps_the_file_at_its_position() {
    let release = listing(&[("1", "Foo"), ("2", "Bar")], &["1"]);

    let after = re_pick(&release, &[("1", "Foo Fighters"), ("2", "Bar")]).release;

    assert_eq!(rows(&after), ["1 Foo Fighters <- 1", "2 Bar"]);
}

fn refresh(release: &Release, tracks: &[(&str, &str)]) -> Release {
    let input = Input::ReleaseFetched(Box::new(pressing(tracks)));
    decide(release, input, &now_ctx()).unwrap().release
}

/// Two "Untitled" before and after, and only the places moved: the first one stays the first one.
#[test]
fn a_repeated_title_keeps_its_order_when_a_track_is_put_before_it() {
    let release = listing(&[("1", "Untitled"), ("2", "Untitled")], &["1"]);

    let after = refresh(
        &release,
        &[("1", "Intro"), ("2", "Untitled"), ("3", "Untitled")],
    );

    assert_eq!(rows(&after), ["1 Intro", "2 Untitled <- 1", "3 Untitled"]);
}

#[test]
fn a_repeated_title_listed_in_another_order_stays_at_its_position() {
    let release = listing(&[("1", "Untitled"), ("2", "Untitled")], &["1"]);

    let after = refresh(&release, &[("2", "Untitled"), ("1", "Untitled")]);

    assert_eq!(rows(&after), ["2 Untitled", "1 Untitled <- 1"]);
}

#[test]
fn a_tracklist_that_lists_a_title_once_keeps_the_row_with_the_file() {
    let release = listing(&[("1", "Untitled"), ("2", "Untitled")], &["2"]);

    let input = Input::TracklistReplaced(Box::new(pressing(&[("1", "Untitled")])));
    let after = decide(&release, input, &now_ctx()).unwrap().release;

    assert_eq!(rows(&after), ["1 Untitled <- 2"]);
}

#[test]
fn a_running_download_is_kept_before_an_idle_row_of_its_title() {
    let mut release = listing(&[("1", "Untitled"), ("2", "Untitled")], &[]);
    release.transfers.push(crate::release::Transfer {
        id: "1:1".into(),
        track: "2".into(),
        peer: "alice".into(),
        remote_path: "a\\untitled.flac".into(),
        state: TransferState::Requested,
    });

    let after = re_pick(&release, &[("A1", "Untitled")]).release;

    assert_eq!(after.transfers.len(), 1);
    assert_eq!(after.transfers[0].track, "A1".into());
}

#[test]
fn a_second_track_of_one_title_leaves_the_first_ones_file() {
    let release = listing(&[("1", "Untitled")], &["1"]);

    let after = refresh(&release, &[("1", "Untitled"), ("2", "Untitled")]);

    assert_eq!(rows(&after), ["1 Untitled <- 1", "2 Untitled"]);
}

/// Neither is a corrected title: the old one is listed elsewhere, or the new one is another row's.
#[test]
fn a_file_does_not_become_another_song_at_its_position() {
    let release = listing(&[("1", "Untitled")], &["1"]);
    let after = refresh(
        &release,
        &[("1", "Intro"), ("2", "Untitled"), ("3", "Untitled")],
    );
    assert_eq!(
        rows(&after),
        ["1 Intro", "2 Untitled", "3 Untitled", "1+ Untitled <- 1"]
    );

    let release = listing(&[("1", "Foo"), ("2", "Untitled")], &["1"]);
    let after = refresh(&release, &[("1", "Untitled"), ("2", "Untitled")]);
    assert_eq!(rows(&after), ["1 Untitled", "2 Untitled", "1+ Foo <- 1"]);
}

#[test]
fn a_row_that_moves_aside_takes_a_position_no_other_row_has() {
    let release = listing(&[("1", "Foo"), ("1+", "Bar")], &["1", "1+"]);

    let after = refresh(&release, &[("1", "Bar"), ("2", "Baz")]);

    assert_eq!(rows(&after), ["1 Bar <- 1+", "2 Baz", "1++ Foo <- 1"]);
}

#[test]
fn a_title_the_user_turned_off_stays_off_when_it_cannot_be_told_from_a_new_one() {
    let mut release = listing(&[("1", "Untitled"), ("2", "Foo")], &[]);
    release.tracks[0].wanted = false;

    let after = refresh(
        &release,
        &[("A1", "Untitled"), ("A2", "Foo"), ("B1", "Untitled")],
    );

    let wanted: Vec<bool> = after.tracks.iter().map(|track| track.wanted).collect();
    assert_eq!(wanted, [false, true, false]);
}
