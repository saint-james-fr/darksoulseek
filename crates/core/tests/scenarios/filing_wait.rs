//! Between "slskd finished" and "in the library": the track is spoken for, so nothing downloads or searches it again.

use std::time::Duration;

use domain::{DiscogsId, JobPayload, Lane, ReleaseId, ReleaseStatus};
use dss_core::settings::Preferences;
use dss_testkit::{FakePeer, HealthyAuto, World, release_tracks};

const TRACKS: [&str; 2] = ["Paper Girl", "Microscopic"];

/// Two tracks, one peer that holds both, and a finished hunt.
fn hunted() -> (World, ReleaseId) {
    let mut w = World::new();
    w.slskd().add_peer(FakePeer::new("peer").sharing_album(
        "Broadcast - Tender Buttons",
        &TRACKS,
        "flac",
    ));
    let id = w.sync(&release_tracks(
        1001,
        "Broadcast - Tender Buttons",
        &[("1", TRACKS[0]), ("2", TRACKS[1])],
    ));
    w.user().hunt(id).unwrap();
    w.run_until_idle();
    (w, id)
}

fn downloads(w: &World) -> usize {
    w.slskd()
        .requests()
        .iter()
        .filter(|request| request.starts_with("download "))
        .count()
}

fn auto_transfer(w: &mut World) {
    w.user()
        .save_preferences(Preferences {
            auto_transfer: true,
            ..Preferences::default()
        })
        .unwrap();
}

#[test]
fn automation_does_not_download_a_file_that_waits_to_be_filed() {
    let (mut w, id) = hunted();
    // slskd still copies the finished files, so filing waits.
    w.slskd().hold_completed_copy_at(1_000_000);
    w.user().download_best(id).unwrap();
    w.run_until_idle();
    assert_eq!(w.view(id).summary.rollup.filed, 0, "arranged");
    assert_eq!(
        w.view(id).summary.rollup.status(),
        ReleaseStatus::Transferring
    );
    let asked = downloads(&w);
    auto_transfer(&mut w);

    w.auto_pass(&HealthyAuto);
    w.run_until_idle();

    assert_eq!(downloads(&w), asked);
}

/// The runner claims beside a running job. One job at a time would hide this: the filing ends the hunt first.
#[test]
fn no_search_starts_beside_the_filing_of_the_last_files() {
    let (mut w, id) = hunted();
    w.advance(Duration::from_secs(1));
    w.user().download_best(id).unwrap();
    w.run_at_most(TRACKS.len());
    while w.poll_transfers() > 0 {}

    let claimed = w.claim_one().payload;
    assert!(
        matches!(claimed, JobPayload::FileTrack { .. }),
        "{claimed:?}"
    );
    assert_eq!(
        w.search_jobs("queued"),
        0,
        "a finished album is not searched"
    );
}

#[test]
fn a_filing_that_gave_up_frees_its_track_and_says_so() {
    let (mut w, id) = hunted();
    w.slskd().hold_completed_copy_at(1_000_000);
    w.user().download_best(id).unwrap();
    w.run_until_idle();
    auto_transfer(&mut w);
    let asked = downloads(&w);

    // Every attempt of the filing jobs is spent on a copy that never ends.
    for _ in 0..40 {
        w.advance(Duration::from_mins(1));
        w.run_until_idle();
    }
    assert_eq!(w.job_count("queued"), 0, "arranged");

    assert!(
        w.needs_you()
            .iter()
            .any(|entry| entry.lanes.iter().any(|lane| lane.lane == Lane::CantFile)),
        "{:?}",
        w.needs_you()
    );
    w.auto_pass(&HealthyAuto);
    w.run_until_idle();
    assert_eq!(downloads(&w), asked, "automation does not try again");

    w.slskd().finish_copies();
    w.slskd().hold_completed_copy_at(usize::MAX);
    w.user().download_best(id).unwrap();
    w.run_until_idle();
    assert_eq!(w.view(id).summary.rollup.filed, 2, "the user can");
}

/// The app stops while a file is being filed, and another pressing renumbers the track before the job runs again.
#[test]
fn a_filing_run_that_was_lost_files_the_track_under_its_new_position() {
    let (mut w, id) = hunted();
    w.discogs().add(&release_tracks(
        2002,
        "Broadcast - Tender Buttons",
        &[("A1", TRACKS[0]), ("A2", TRACKS[1])],
    ));
    w.user().download_tracks(id, &["1"]).unwrap();
    w.run_at_most(1);
    while w.poll_transfers() > 0 {}
    let claimed = w.claim_one().payload;
    assert!(
        matches!(claimed, JobPayload::FileTrack { .. }),
        "{claimed:?}"
    );

    w.repick_manual_release(id, DiscogsId(2002)).unwrap();
    w.advance(Duration::from_mins(6));
    w.run_until_idle();

    let view = w.view(id);
    assert_eq!(view.summary.rollup.filed, 1, "{:?}", view.failures);
    assert!(view.tracks[0].outcome.is_filed());
    assert_eq!(view.tracks[0].position.0, "A1");
    assert_eq!(w.job_count("failed"), 0);
    assert_eq!(downloads(&w), 1, "nothing is downloaded again");
}
