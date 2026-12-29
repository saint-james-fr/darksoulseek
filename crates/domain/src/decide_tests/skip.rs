//! Skip, Unskip and the Undo of a Skip.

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
    assert!(skipped.withdraw.contains(&JobPayload::ReleaseSearch {
        release: ReleaseId(1),
    }));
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
