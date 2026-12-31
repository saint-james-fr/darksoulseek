//! Story 6.2's cancel (the M4 deferral): stopping a download leaves the track missing again and stops slskd
//! downloading it, so it can be queued from another source.

use std::time::Duration;

use domain::{History, JobPayload, ReleaseId, ReleaseStatus};
use dss_core::slskd::SlskdError;
use dss_testkit::{FakePeer, World, release_tracks};

const TENDER_BUTTONS: &str = "Music\\Broadcast\\Tender Buttons";
const TRACKS: [&str; 2] = ["Paper Girl", "Microscopic"];

fn tender_buttons() -> dss_testkit::DiscogsRelease {
    release_tracks(
        1001,
        "Broadcast - Tender Buttons",
        &[("1", TRACKS[0]), ("2", TRACKS[1])],
    )
}

/// Downloads stay in flight, so the test can cancel one mid-transfer.
fn slow_downloads(w: &World) {
    w.slskd().set_transfer_polls_to_complete(50);
}

#[test]
fn cancelling_a_download_stops_it_and_frees_the_tracks() {
    let mut w = World::new();
    w.slskd()
        .add_peer(FakePeer::new("flac-full").sharing_album(TENDER_BUTTONS, &TRACKS, "flac"));
    let id = w.sync(&tender_buttons());
    slow_downloads(&w);
    w.user().hunt(id).unwrap();
    w.run_until_idle();
    w.user().download_tracks(id, &["1"]).unwrap();
    // Jobs only: the transfer monitor would finish the download before the test could cancel it.
    w.run_jobs_only();

    // One transfer is in flight.
    assert_eq!(
        w.view(id).summary.rollup.active_transfers,
        1,
        "the download is running"
    );

    w.user().cancel_transfers(id).unwrap();
    w.run_until_idle();

    let view = w.view(id);
    assert_eq!(
        view.summary.rollup.active_transfers, 0,
        "nothing is in flight"
    );
    assert_eq!(view.summary.rollup.filed, 0, "and nothing was filed");
    assert_eq!(
        view.summary.rollup.status(),
        ReleaseStatus::CandidatesFound,
        "the track is missing again, with its sources still known"
    );
    assert!(
        w.history(id)
            .iter()
            .any(|entry| matches!(entry, History::TransfersCancelled)),
        "the timeline says the user stopped it"
    );
}

#[test]
fn cancelling_leaves_a_filed_track_alone() {
    let mut w = World::new();
    w.slskd()
        .add_peer(FakePeer::new("flac-full").sharing_album(TENDER_BUTTONS, &TRACKS, "flac"));
    let id = w.sync(&tender_buttons());
    w.user().hunt(id).unwrap();
    w.run_until_idle();

    // One track is filed first, then the second is queued and cancelled mid-transfer.
    w.user().download_tracks(id, &["1"]).unwrap();
    w.run_until_idle();
    assert_eq!(w.view(id).summary.rollup.filed, 1);
    slow_downloads(&w);
    w.user().download_tracks(id, &["2"]).unwrap();
    w.run_jobs_only();
    w.user().cancel_transfers(id).unwrap();
    w.run_until_idle();

    assert_eq!(
        w.view(id).summary.rollup.filed,
        1,
        "cancelling never unfiles a track already in the library"
    );
}

#[test]
fn cancelling_with_nothing_running_is_refused() {
    let mut w = World::new();
    let id = w.sync(&tender_buttons());

    let result = w.user().cancel_transfers(id);

    assert!(
        result.is_err(),
        "there is nothing to cancel on an untouched release"
    );
}

/// Skip and untick mean no: the next peer is not asked, and nothing lands in the library.
#[test]
fn a_download_the_user_no_longer_wants_does_not_move_to_the_next_peer() {
    for skip in [true, false] {
        let mut w = World::new();
        for peer in ["alice", "bob"] {
            w.slskd()
                .add_peer(FakePeer::new(peer).sharing_album(TENDER_BUTTONS, &TRACKS, "flac"));
        }
        let id = w.sync(&tender_buttons());
        w.user().hunt(id).unwrap();
        w.run_until_idle();
        w.slskd().set_transfer_polls_to_complete(1000);
        w.user().download_tracks(id, &["1"]).unwrap();
        w.run_jobs_only();

        if skip {
            w.user().skip(id).unwrap();
        } else {
            w.user().untick(id, "1").unwrap();
        }
        w.slskd().set_transfer_polls_to_complete(1);
        for _ in 0..4 {
            w.run_jobs_only();
            w.advance(Duration::from_secs(16));
            w.poll_transfers();
        }

        let requests = w.slskd().requests();
        let downloads = requests
            .iter()
            .filter(|request| request.starts_with("download "));
        assert_eq!(downloads.count(), 1, "{requests:?}");
        assert!(w.library_files().is_empty());
    }
}

/// The release hunted, with one peer sharing it, and downloads that stay in flight once slskd has them.
fn hunted() -> (World, ReleaseId) {
    let mut w = World::new();
    w.slskd()
        .add_peer(FakePeer::new("flac-full").sharing_album(TENDER_BUTTONS, &TRACKS, "flac"));
    let id = w.sync(&tender_buttons());
    w.user().hunt(id).unwrap();
    w.run_until_idle();
    w.slskd().set_transfer_polls_to_complete(1000);
    (w, id)
}

/// What slskd was asked to start and stop, in order.
fn asked(w: &World) -> Vec<String> {
    w.slskd()
        .requests()
        .into_iter()
        .filter(|request| request.starts_with("download ") || request.starts_with("cancel "))
        .collect()
}

#[test]
fn a_cancel_that_overtakes_the_queued_requests_keeps_them_from_starting() {
    let (mut w, id) = hunted();
    w.user().download_best(id).unwrap();
    // The first request is with slskd, so the cancel runs before the others of the release.
    let first = w.claim_one();
    assert!(matches!(first.payload, JobPayload::RequestTransfers { .. }));
    w.user().cancel_transfers(id).unwrap();
    w.run_jobs_only();
    // The app died during the first one: its lease runs out and it runs again.
    w.advance(Duration::from_mins(6));
    w.run_jobs_only();

    let asked = asked(&w);
    assert!(
        !asked.iter().any(|request| request.starts_with("download ")),
        "slskd was asked for a cancelled download: {asked:?}"
    );
    assert_eq!(
        w.job_count("failed"),
        0,
        "a cancelled request is no failure"
    );
}

#[test]
fn removing_a_release_stops_its_downloads() {
    let (mut w, id) = hunted();
    w.user().download_best(id).unwrap();
    w.run_jobs_only();

    w.user().remove(id).unwrap();
    w.run_jobs_only();

    let cancelled: Vec<String> = asked(&w)
        .into_iter()
        .filter(|request| request.starts_with("cancel "))
        .collect();
    assert_eq!(cancelled, ["cancel transfer 1:1", "cancel transfer 1:2"]);
}

#[test]
fn a_late_cancel_leaves_a_download_asked_for_again_running() {
    let (mut w, id) = hunted();
    w.user().download_tracks(id, &["1"]).unwrap();
    w.run_jobs_only();
    w.user().cancel_transfers(id).unwrap();
    w.slskd().fail_next(SlskdError::Unreachable("busy".into()));
    w.run_jobs_only();
    assert_eq!(w.job_count("queued"), 1, "the cancel waits for its retry");

    w.user().download_tracks(id, &["1"]).unwrap();
    w.advance(Duration::from_mins(5));
    w.run_jobs_only();

    assert_eq!(w.job_count("queued"), 0);
    let last = asked(&w).pop();
    assert!(
        last.as_ref()
            .is_some_and(|request| request.starts_with("download ")),
        "the retried cancel stopped the new download: {last:?}"
    );
}

/// The engine is away, so the cancel waits. Removing the release drops its other queued work, never this.
#[test]
fn a_cancel_that_waits_for_the_engine_survives_the_removal_of_its_release() {
    for stopped_by in ["cancel", "skip", "untick"] {
        let (mut w, id) = hunted();
        slow_downloads(&w);
        w.user().download_tracks(id, &["1"]).unwrap();
        w.run_jobs_only();
        w.engine_down();
        match stopped_by {
            "cancel" => w.user().cancel_transfers(id).map(drop).unwrap(),
            "skip" => w.user().skip(id).map(drop).unwrap(),
            _ => w.user().untick(id, "1").map(drop).unwrap(),
        }

        w.user().remove(id).unwrap();
        w.run_jobs_only();
        w.engine_up();
        w.run_jobs_only();

        assert!(
            asked(&w).contains(&"cancel transfer 1:1".to_owned()),
            "{stopped_by}: slskd still downloads: {:?}",
            asked(&w)
        );
        assert_eq!(w.job_count("queued"), 0, "{stopped_by}");
    }
}

/// slskd turned the cancel down for good: nothing tries it again, so the entry goes with its release.
#[test]
fn a_cancel_that_failed_for_good_goes_with_its_release() {
    let (mut w, id) = hunted();
    slow_downloads(&w);
    w.user().download_tracks(id, &["1"]).unwrap();
    w.run_jobs_only();
    w.user().cancel_transfers(id).unwrap();
    w.slskd().fail_next(SlskdError::Refused("no".into()));
    w.run_jobs_only();
    assert_eq!(w.job_count("failed"), 1, "arranged");

    w.user().remove(id).unwrap();

    assert_eq!(w.job_count("failed"), 0);
}
