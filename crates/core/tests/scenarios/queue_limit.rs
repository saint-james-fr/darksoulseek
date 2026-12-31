//! Row 9.2's queue-limit half (M6-U9): a transfer that waits past the peer-queue limit gives up and the track moves to
//! the next source.
//!
//! The limit is what the Transfers page counts down to, so this test pins the two together: the deadline the user is
//! shown and the instant the app gives up must be the same one, or the countdown is decoration.

use std::time::Duration;

use domain::History;
use dss_core::release::{ActiveState, list_active_transfer_lines};
use dss_core::settings::Preferences;
use dss_core::testing::with_connection;
use dss_testkit::{FakePeer, World, release_tracks};

const FOLDER: &str = "Music\\Broadcast\\Tender Buttons";
const TRACKS: [&str; 2] = ["Paper Girl", "Microscopic"];

fn tender_buttons() -> dss_testkit::DiscogsRelease {
    release_tracks(
        1001,
        "Broadcast - Tender Buttons",
        &[("1", TRACKS[0]), ("2", TRACKS[1])],
    )
}

/// Downloads stay queued at the peer, so the limit has something to run out on.
fn slow_downloads(w: &World) {
    w.slskd().set_transfer_polls_to_complete(1_000);
}

#[test]
fn a_transfer_that_waited_too_long_moves_to_the_next_source() {
    let mut w = World::new();
    // Two peers hold the album; the first will keep the transfer queued forever.
    w.slskd()
        .add_peer(FakePeer::new("aaa-patient").sharing_album(FOLDER, &TRACKS, "flac"));
    w.slskd()
        .add_peer(FakePeer::new("zzz-ready").sharing_album(FOLDER, &TRACKS, "flac"));
    let id = w.sync(&tender_buttons());
    w.user().hunt(id).unwrap();
    w.run_until_idle();

    // Take the first peer's copy, which then sits in its queue.
    w.slskd().set_transfer_polls_to_complete(1_000);
    w.user()
        .queue_mix(
            id,
            &[("1", "aaa-patient", &format!("{FOLDER}\\01 Paper Girl.flac"))],
        )
        .unwrap();
    w.run_jobs_only();

    let view = w.view(id);
    assert_eq!(
        view.summary.rollup.status(),
        domain::ReleaseStatus::Transferring,
        "the track is queued at the peer"
    );

    // Not yet: the wait is inside the limit.
    w.advance(Duration::from_mins(4));
    w.run_jobs_only();
    assert!(
        w.view(id).summary.rollup.status() == domain::ReleaseStatus::Transferring,
        "four minutes is still inside the five-minute limit"
    );

    // Past the limit, the monitor gives up and the track moves on.
    w.advance(Duration::from_mins(2));
    w.run_until_idle();

    assert!(
        w.history(id)
            .iter()
            .any(|entry| matches!(entry, History::FailedOver { .. })),
        "the track failed over rather than waiting for ever"
    );
    assert!(
        w.view(id)
            .active_transfers
            .iter()
            .all(|transfer| transfer.peer.0 != "aaa-patient"),
        "and it no longer waits at that peer"
    );
}

#[test]
fn the_limit_is_what_the_countdown_shows() {
    let mut w = World::new();
    w.user()
        .save_preferences(Preferences {
            queue_wait_minutes: 20,
            ..Preferences::default()
        })
        .unwrap();
    w.slskd()
        .add_peer(FakePeer::new("aaa-patient").sharing_album(FOLDER, &TRACKS, "flac"));
    let id = w.sync(&tender_buttons());
    w.user().hunt(id).unwrap();
    w.run_until_idle();
    slow_downloads(&w);
    w.user()
        .queue_mix(
            id,
            &[("1", "aaa-patient", &format!("{FOLDER}\\01 Paper Girl.flac"))],
        )
        .unwrap();
    w.run_jobs_only();

    let ActiveState::Queued { since, moves_on_at } = w.view(id).active_transfers[0].state else {
        panic!("queued at the peer");
    };
    assert_eq!(
        moves_on_at,
        since.plus(Duration::from_mins(20)),
        "the page counts down to the wait the user set"
    );
    let lines = w.block_on(with_connection(w.app(), |conn| {
        list_active_transfer_lines(conn).unwrap()
    }));
    assert_eq!(
        lines[0].transfer.state,
        ActiveState::Queued { since, moves_on_at },
        "the Transfers page too"
    );
}
