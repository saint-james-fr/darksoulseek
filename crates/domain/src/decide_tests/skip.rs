//! Skip, Unskip and the Undo of a Skip, and the untick of one track.

use super::*;

#[test]
pub(super) fn skip_is_permanent_until_unskip() {
    let release = ReleaseBuilder::new(ReleaseId(1))
        .tracks(&["A1", "A2"])
        .hunting(Timestamp(1))
        .build()
        .unwrap();

    let skipped = decide(&release, Input::SkipRelease, &now_ctx()).unwrap();
    assert!(skipped.release.skipped_at.is_some());
    assert!(!skipped.release.is_hunting());
    assert!(skipped.release.tracks.iter().all(|track| !track.wanted));
    assert!(
        skipped
            .withdraw
            .contains(&Withdraw::ReleaseSearch(ReleaseId(1)))
    );
    assert_eq!(
        crate::Rollup::of(&skipped.release).status(),
        ReleaseStatus::NothingWanted
    );

    let unskipped = decide(&skipped.release, Input::UnskipRelease, &now_ctx()).unwrap();
    assert!(unskipped.release.skipped_at.is_none());
    assert!(unskipped.release.hunt_paused_at.is_none());
    assert!(unskipped.release.is_hunting());
    assert!(unskipped.release.tracks.iter().all(|track| track.wanted));
}

#[test]
pub(super) fn undo_skip_restores_the_ticks_and_the_hunt() {
    // (hunting, paused) as the release stood before the Skip.
    for (hunting, paused) in [(true, false), (false, true), (false, false)] {
        let mut release = ReleaseBuilder::new(ReleaseId(1))
            .tracks(&["A1", "A2", "A3"])
            .build()
            .unwrap();
        release.tracks[2].wanted = false;
        if hunting {
            release.hunt = HuntState::Hunting {
                since: Timestamp(1),
            };
        }
        release.hunt_paused_at = paused.then_some(Timestamp(1));
        let skipped = decide(&release, Input::SkipRelease, &now_ctx()).unwrap();

        let input = Input::UndoSkip {
            wanted: vec!["A1".into(), "A2".into()],
            hunting,
            paused,
        };
        let undone = decide(&skipped.release, input, &now_ctx()).unwrap();

        assert!(undone.release.skipped_at.is_none());
        assert_eq!(undone.release.tracks, release.tracks);
        assert_eq!(undone.release.is_hunting(), hunting);
        assert_eq!(undone.release.hunt_paused_at.is_some(), paused);
        let search = JobPayload::ReleaseSearch {
            release: ReleaseId(1),
        };
        assert_eq!(undone.jobs, if hunting { vec![search] } else { vec![] });
    }
}

#[test]
fn undo_skip_is_refused_when_the_release_is_not_skipped() {
    let release = synced(&["A1"]);
    let input = Input::UndoSkip {
        wanted: vec!["A1".into()],
        hunting: true,
        paused: false,
    };
    assert_eq!(
        decide(&release, input, &now_ctx()).unwrap_err(),
        Rejected::NotSkipped
    );
}

#[test]
fn a_track_nobody_wants_stops_waiting_for_its_retry() {
    let mut release = synced(&["A1"]);
    release.tracks[0].retry = Some(crate::TrackRetry {
        attempts: 1,
        next_try_at: Some(Timestamp(9)),
    });
    let untick = Input::SetTrackWanted {
        position: "A1".into(),
        wanted: false,
    };
    for input in [Input::SkipRelease, untick] {
        let decision = decide(&release, input, &now_ctx()).unwrap();
        assert_eq!(decision.release.tracks[0].retry, None);
    }
}

/// Alice is sending A1, bob also holds it.
fn downloading() -> Release {
    ReleaseBuilder::new(ReleaseId(1))
        .tracks(&["A1", "A2"])
        .source("alice", &["A1"])
        .source("bob", &["A1"])
        .transfer("t1", "A1", "alice", TransferState::InProgress { bytes: 10 })
        .hunting(Timestamp(1))
        .build()
        .unwrap()
}

#[test]
pub(super) fn untick_cancels_the_tracks_active_transfer() {
    let untick = Input::SetTrackWanted {
        position: "A1".into(),
        wanted: false,
    };
    for no_thanks in [untick, Input::SkipRelease] {
        let d = decide(&downloading(), no_thanks, &now_ctx()).unwrap();

        assert!(!d.release.track(&"A1".into()).unwrap().wanted);
        assert_eq!(
            d.jobs,
            [JobPayload::CancelTransfers {
                release: ReleaseId(1),
                downloads: vec![downloading().transfers[0].download()],
            }]
        );
        assert_eq!(
            d.release.transfers,
            [],
            "nobody is left to report it lost and hand it to bob"
        );
    }
}

/// A row an older version left behind, or a report that crossed the untick.
#[test]
fn a_failed_transfer_of_an_unwanted_track_goes_nowhere_else() {
    let mut release = downloading();
    release.tracks[0].wanted = false;

    let d = decide(
        &release,
        Input::TransferObserved {
            transfer: "t1".into(),
            state: TransferState::Failed(crate::FailureReason::TransferLost),
        },
        &now_ctx(),
    )
    .unwrap();

    assert_eq!(d.jobs, []);
    assert_eq!(d.release.transfers, []);
    assert_eq!(d.release.tracks[0].retry, None);
    assert_eq!(d.peer_signals, []);
    assert!(
        d.release
            .sources
            .iter()
            .all(|source| source.rejected_at.is_none()),
        "we stopped it, so the peer is not to blame"
    );
}

/// The bytes are here and the filing job may already be moving them: refusing its report would leave a file in the
/// library that no track owns.
#[test]
fn a_download_that_completed_before_the_untick_is_still_filed() {
    let mut release = downloading();
    release.transfers[0].state = TransferState::Completed;
    let unticked = decide(
        &release,
        Input::SetTrackWanted {
            position: "A1".into(),
            wanted: false,
        },
        &now_ctx(),
    )
    .unwrap()
    .release;

    let filed = decide(
        &unticked,
        Input::TrackFiled {
            transfer: "t1".into(),
            file: FileId(1),
            album_folder: "/library/Album".into(),
            path: "/library/Album/A1.flac".into(),
        },
        &now_ctx(),
    )
    .unwrap()
    .release;

    assert!(filed.tracks[0].outcome.is_filed());
    assert_eq!(filed.transfers, []);
}

#[test]
fn unskipping_an_album_that_is_complete_searches_nothing() {
    let mut release = ReleaseBuilder::new(ReleaseId(1))
        .tracks(&["1"])
        .filed("1", FileId(7))
        .unwanted("1")
        .build()
        .unwrap();
    release.skipped_at = Some(Timestamp(1));

    let d = decide(&release, Input::UnskipRelease, &now_ctx()).unwrap();
    assert_eq!(d.release.skipped_at, None);
    assert!(!d.release.is_hunting());
    assert_eq!(d.jobs, []);
}
