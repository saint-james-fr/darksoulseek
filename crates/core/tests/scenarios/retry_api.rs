//! Stories 10.1 and 10.4's pipeline: retrying a failure from the UI, and what happens when the automatic budget
//! runs out.

use std::time::Duration;

use domain::{History, JobPayload, TrackRetry};
use dss_testkit::{DiscogsRelease, FakePeer, World, release_tracks};

const TENDER_BUTTONS: &str = "Music\\Broadcast\\Tender Buttons";
const TRACKS: [&str; 2] = ["Paper Girl", "Microscopic"];

fn tender_buttons(discogs: i64, title: &str) -> DiscogsRelease {
    release_tracks(
        discogs,
        &format!("Broadcast - {title}"),
        &[("1", TRACKS[0]), ("2", TRACKS[1])],
    )
}

/// Hunts a release, then makes its first track fail so it lands in the retry ladder.
fn with_a_failed_track(w: &mut World, release: &DiscogsRelease) -> domain::ReleaseId {
    with_a_failed_track_at_length(w, release, 210)
}

fn with_a_failed_track_at_length(
    w: &mut World,
    release: &DiscogsRelease,
    length_secs: u32,
) -> domain::ReleaseId {
    w.slskd()
        .add_peer(FakePeer::new("flac-full").sharing_album_with_length(
            TENDER_BUTTONS,
            &TRACKS,
            "flac",
            length_secs,
        ));
    let id = w.sync(release);
    w.user().hunt(id).unwrap();
    w.run_until_idle();
    w.user().download_tracks(id, &["1"]).unwrap();
    w.slskd().fail_downloads_from("flac-full");
    w.run_until_idle();
    assert!(
        w.view(id).tracks[0].retry.is_some(),
        "the failed track waits for a retry"
    );
    id
}

/// 10.1: "Try now" retries one release at once, instead of waiting for the next rung of the ladder.
#[test]
fn retry_escalation_api() {
    let mut w = World::new();
    let id = with_a_failed_track(&mut w, &tender_buttons(1001, "Tender Buttons"));
    let wait = w.view(id).tracks[0].retry.expect("waiting").next_try_at;
    assert!(wait.is_some(), "the retry is on a wait");

    // The peer works again, and the user does not want to wait 30 minutes.
    w.slskd().allow_downloads_from("flac-full");
    w.user().retry_release(id).unwrap();
    w.run_until_idle();

    assert_eq!(
        w.view(id).summary.rollup.filed,
        2,
        "the retry downloaded the album without waiting"
    );
    assert_eq!(
        w.view(id).tracks[0].retry,
        None,
        "a filed track has no retry budget left"
    );
}

/// 10.4's pipeline: the automatic tries run out, so the release is searched again — and the timeline says why.
#[test]
fn retry_escalation_pipeline() {
    let mut w = World::new();
    let id = with_a_failed_track_at_length(&mut w, &tender_buttons(1001, "Tender Buttons"), 240);

    // Walk every rung of the ladder; the peer keeps failing.
    let mut searched_again = 0;
    for attempt in 1..=TrackRetry::MAX_ATTEMPTS {
        w.advance(TrackRetry::gap(attempt) + Duration::from_secs(1));
        let ran = w.run_until_idle();
        searched_again += ran
            .iter()
            .filter(|job| matches!(job, JobPayload::ReleaseSearch { .. }))
            .count();
    }

    assert!(
        searched_again >= 1,
        "after the last automatic try the release was searched again"
    );
    assert!(
        w.history(id)
            .iter()
            .any(|entry| matches!(entry, History::RetriesExhausted { .. })),
        "the timeline records why it searched again"
    );
    assert!(
        w.view(id).tracks[0]
            .retry
            .is_none_or(|retry| retry.exhausted()),
        "the budget is spent, not silently reset"
    );
}
