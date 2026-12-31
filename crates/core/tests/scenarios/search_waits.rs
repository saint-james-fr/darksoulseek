//! A track has one wait at a time, and a due search always moves it: no track is searched without end.

use std::time::Duration;

use domain::{JobPayload, ReleaseId, Schedule, TrackRetry};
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

/// One peer holds the album, and its download of track 1 just failed: the track waits on its retry ladder.
fn one_failed_download() -> (World, ReleaseId) {
    let mut w = World::new();
    w.slskd()
        .add_peer(FakePeer::new("only").sharing_album(TENDER_BUTTONS, &TRACKS, "flac"));
    let id = w.sync(&tender_buttons());
    w.user().hunt(id).unwrap();
    w.run_until_idle();
    w.slskd().fail_downloads_from("only");
    w.user().download_tracks(id, &["1"]).unwrap();
    w.run_at_most(50);
    assert!(w.view(id).tracks[0].retry.is_some());
    (w, id)
}

fn searches_for(ran: &[JobPayload], release: ReleaseId, position: &str) -> usize {
    ran.iter()
        .filter(|job| {
            matches!(job, JobPayload::TrackSearch { release: searched, track }
                if *searched == release && track.0 == position)
        })
        .count()
}

#[test]
fn search_now_on_a_retrying_track_searches_once() {
    let (mut w, id) = one_failed_download();
    let waiting = w.view(id).tracks[0].retry;

    w.user().search_now(id, "1").unwrap();
    let ran = w.run_at_most(50);

    assert_eq!(searches_for(&ran, id, "1"), 1, "{ran:?}");
    assert_eq!(w.view(id).tracks[0].hunt, None, "it already has a wait");
    assert_eq!(
        w.view(id).tracks[0].retry,
        waiting,
        "asking now spends no automatic try"
    );
}

#[test]
fn a_download_that_fails_while_the_track_was_hunted_leaves_one_wait() {
    let (mut w, id) = one_failed_download();
    // Spend the ladder: the track goes back to the hunt loop.
    for attempt in 1..=TrackRetry::MAX_ATTEMPTS {
        w.advance(TrackRetry::gap(attempt) + Duration::from_secs(1));
        w.run_at_most(50);
    }
    assert!(w.view(id).tracks[0].hunt.is_some());

    // The user's Download ignores the rejection, and fails again.
    w.user().download_tracks(id, &["1"]).unwrap();
    w.run_at_most(50);
    let track = w.view(id).tracks[0].clone();
    assert_eq!((track.hunt, track.retry.is_some()), (None, true));

    w.advance(Duration::from_hours(24 * 7));
    let ran = w.run_at_most(50);
    assert_eq!(searches_for(&ran, id, "1"), 1, "{ran:?}");
}

#[test]
fn a_stopped_hunt_spends_no_retries_while_another_release_retries() {
    let (mut w, stopped) = one_failed_download();
    w.user().stop_hunt(stopped).unwrap();
    w.slskd().add_peer(FakePeer::new("other").sharing_album(
        "Music\\Broadcast\\Haha Sound",
        &["Colour Me In", "Pendulum"],
        "flac",
    ));
    let other = w.sync(&release_tracks(
        1002,
        "Broadcast - Haha Sound",
        &[("1", "Colour Me In"), ("2", "Pendulum")],
    ));
    w.user().hunt(other).unwrap();
    w.run_at_most(50);
    w.slskd().fail_downloads_from("other");
    w.user().download_tracks(other, &["1"]).unwrap();
    w.run_at_most(50);

    w.advance(Duration::from_hours(25));
    let ran = w.run_at_most(50);

    assert_eq!(searches_for(&ran, other, "1"), 1);
    assert_eq!(searches_for(&ran, stopped, "1"), 0);
    assert_eq!(
        w.view(other).tracks[0].retry.map(|retry| retry.attempts),
        Some(2)
    );
    assert_eq!(
        w.view(stopped).tracks[0].retry.map(|retry| retry.attempts),
        Some(1),
        "a release nobody hunts spends nothing"
    );
}

#[test]
fn a_search_refused_for_good_waits_before_it_runs_again() {
    let mut w = World::new();
    let id = w.sync(&tender_buttons());
    w.user().hunt(id).unwrap();
    w.run_until_idle();
    let hunt = w.view(id).tracks[0].hunt.expect("nobody shares it");

    w.set_now(hunt.next_try_at);
    for _ in 0..200 {
        w.slskd().fail_next(SlskdError::Refused("no".into()));
    }
    let ran = w.run_at_most(50);

    assert_eq!(searches_for(&ran, id, "1"), 1, "{ran:?}");
    let after = w.view(id).tracks[0].hunt.expect("still hunted");
    assert!(after.next_try_at > w.now(), "the wait moved on");
    assert_eq!(after.misses, hunt.misses, "an error is not a miss");
}

#[test]
fn a_search_still_in_the_queue_spends_no_second_try() {
    let (mut w, id) = one_failed_download();
    // The window opens at noon: the retry is queued when its wait ends, and held.
    w.user()
        .save_schedule(Schedule::new(12 * 60, 13 * 60, [true; 7]))
        .unwrap();
    w.advance(TrackRetry::gap(1));
    assert_eq!(w.run_at_most(50), []);
    let queued = w.view(id).tracks[0].retry.expect("on the ladder");
    assert_eq!(queued.attempts, 2);

    // Its next wait ends too, with that search still held.
    w.set_now(queued.next_try_at.expect("a second try"));
    assert_eq!(w.run_at_most(50), []);
    assert_eq!(w.view(id).tracks[0].retry, Some(queued));
}
