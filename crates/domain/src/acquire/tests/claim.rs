//! A finished download holds its track until it is filed.

use super::plan::plan_gaps;
use super::*;
use crate::values::FileId;
use crate::{
    GapPlan, PeerFilters, PrimaryKind, ReleaseStatus, Rollup, TrackProgress, primary_action,
};

fn with_transfer(state: TransferState) -> Release {
    release_with_source_on(
        ReleaseBuilder::new(ReleaseId(1))
            .tracks(&["1"])
            .transfer("1:1", "1", "keeper", state)
            .build()
            .unwrap(),
    )
}

#[test]
fn a_track_waiting_to_be_filed_is_not_downloaded_again() {
    let release = with_transfer(TransferState::Completed);
    let nothing = Err(Rejected::NothingToDownload(DownloadBlocked::NothingMissing));

    assert_eq!(
        decide(&release, Input::DownloadBest(Taking::Verified), &ctx()),
        nothing
    );
    assert_eq!(
        decide(&release, Input::DownloadBest(Taking::Automatic), &ctx()),
        nothing
    );
    let pick = MixPick {
        position: "1".into(),
        peer: "keeper".into(),
        remote_path: "Music\\Artist\\Album\\0 Track 1.flac".into(),
    };
    assert_eq!(
        decide(
            &release,
            Input::DownloadPicks {
                picks: vec![pick],
                whole_release: false
            },
            &ctx()
        ),
        nothing
    );
    assert_eq!(
        plan_gaps(&release, RankRules::DEFAULT, &PeerFilters::default()),
        GapPlan::default(),
        "the page offers nothing to download"
    );
}

#[test]
fn a_track_waiting_to_be_filed_counts_as_on_its_way() {
    let release = with_transfer(TransferState::Completed);
    let rollup = Rollup::of(&release);

    assert_eq!(rollup.status(), ReleaseStatus::Transferring);
    let progress = TrackProgress::ranked(&release, RankRules::DEFAULT, &PeerFilters::default());
    assert_eq!((progress.downloading, progress.found), (1, 0));
    let action = primary_action(rollup.status(), rollup, &GapPlan::default(), false);
    assert_eq!(
        action.kind,
        PrimaryKind::None,
        "slskd is done with it: there is nothing to cancel"
    );
}

/// The library refused the file, so the next copy would be refused too: automation would download it for ever.
#[test]
fn only_the_user_downloads_again_what_could_not_be_filed() {
    let release = with_transfer(TransferState::Failed(FailureReason::LibraryWrite));

    assert_eq!(
        decide(&release, Input::DownloadBest(Taking::Automatic), &ctx()),
        Err(Rejected::NothingToDownload(DownloadBlocked::NothingMissing))
    );
    let d = decide(&release, Input::DownloadBest(Taking::Verified), &ctx()).unwrap();
    assert_eq!(d.release.transfers.len(), 1, "the new try replaces the old");
    assert_eq!(d.release.transfers[0].state, TransferState::Requested);
}

/// A file the user already had is put on a track that waits for its next try, or that is downloading.
#[test]
fn filing_a_file_by_hand_ends_what_was_under_way_for_the_track() {
    let file = Input::LocalFileFiled {
        position: "1".into(),
        file: FileId(7),
        album_folder: "/library/Album".into(),
        path: "/library/Album/1.flac".into(),
    };
    let cover = JobPayload::CoverArt {
        release: ReleaseId(1),
    };

    let mut waiting = with_transfer(TransferState::Failed(FailureReason::Stalled));
    waiting.tracks[0].retry = Some(crate::retry::TrackRetry::after_failure(None, Timestamp(0)));
    let d = decide(&waiting, file.clone(), &ctx()).unwrap();
    assert_eq!(d.release.tracks[0].retry, None);
    assert_eq!(d.release.transfers, []);
    assert_eq!(d.jobs, std::slice::from_ref(&cover));

    let downloading = with_transfer(TransferState::InProgress { bytes: 1 });
    let d = decide(&downloading, file.clone(), &ctx()).unwrap();
    assert_eq!(d.release.transfers, []);
    assert_eq!(
        d.jobs,
        [
            JobPayload::CancelTransfers {
                release: ReleaseId(1),
                downloads: vec![downloading.transfers[0].download()],
            },
            cover.clone(),
        ]
    );

    let finished = with_transfer(TransferState::Completed);
    let d = decide(&finished, file, &ctx()).unwrap();
    assert_eq!(d.release.transfers, []);
    assert_eq!(d.jobs, [cover]);
    assert!(
        d.withdraw.contains(&Withdraw::FileTrack("1:1".into())),
        "the download would be filed beside the user's file"
    );
}

#[test]
fn a_late_progress_report_does_not_start_a_finished_download_again() {
    for ended in [
        TransferState::Completed,
        TransferState::Failed(FailureReason::Stalled),
    ] {
        let release = with_transfer(ended);
        let late = Input::TransferObserved {
            transfer: "1:1".into(),
            state: TransferState::InProgress { bytes: 9 },
        };
        assert_eq!(
            decide(&release, late, &ctx()),
            Ok(Decision::unchanged(&release))
        );
    }
}
