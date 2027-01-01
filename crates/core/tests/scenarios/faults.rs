//! Faults on this side of the network: a disk that is away or full, an engine that refuses the app. They wait or are
//! reported, and never cost a peer its place.

use std::path::PathBuf;
use std::time::Duration;

use domain::{FailureReason, FileId, Input, Lane, ReleaseId, TransferState};
use dss_core::jobs::Origin;
use dss_core::library::GB_BYTES;
use dss_core::settings::Preferences;
use dss_core::slskd::SlskdError;
use dss_core::testing::{load_release, with_connection};
use dss_testkit::{FakePeer, HealthyAuto, World, release_tracks};

const FOLDER: &str = "Music\\Broadcast\\Tender Buttons";
const TRACKS: [&str; 2] = ["Paper Girl", "Microscopic"];

fn hunted(peers: &[&str]) -> (World, ReleaseId) {
    let mut w = World::new();
    for peer in peers {
        w.slskd()
            .add_peer(FakePeer::new(peer).sharing_album(FOLDER, &TRACKS, "flac"));
    }
    let id = w.sync(&release_tracks(
        1001,
        "Broadcast - Tender Buttons",
        &[("1", TRACKS[0]), ("2", TRACKS[1])],
    ));
    w.user().hunt(id).unwrap();
    w.run_until_idle();
    (w, id)
}

fn release(w: &World, id: ReleaseId) -> domain::Release {
    w.block_on(with_connection(w.app(), move |conn| {
        load_release(conn, id).unwrap().unwrap()
    }))
}

fn downloads(w: &World) -> usize {
    w.slskd()
        .requests()
        .iter()
        .filter(|request| request.starts_with("download "))
        .count()
}

/// Every due retry for five minutes, more than any job's attempts last.
fn wait_five_minutes(w: &mut World) {
    for _ in 0..10 {
        w.advance(Duration::from_secs(31));
        w.run_until_idle();
    }
}

#[test]
fn a_finished_download_waits_for_a_library_that_is_away() {
    let (mut w, id) = hunted(&["alice"]);
    w.slskd().hold_completed_copy_at(1);
    w.user().download_best(id).unwrap();
    w.run_until_idle();
    w.slskd().finish_copies();
    w.set_volumes_readable(false);
    wait_five_minutes(&mut w);
    assert_eq!(w.job_count("failed"), 0, "waiting is not a failure");

    w.set_volumes_readable(true);
    wait_five_minutes(&mut w);

    assert_eq!(w.view(id).summary.rollup.filed, 2);
    assert_eq!(downloads(&w), 2, "nothing is downloaded twice");
}

/// An unplugged drive can leave the folder it was mounted on. A file written there disappears once the drive is back.
#[test]
fn a_finished_download_is_not_filed_into_the_empty_folder_of_an_unplugged_drive() {
    let (mut w, id) = hunted(&["alice"]);
    w.user().download_tracks(id, &["1"]).unwrap();
    w.run_until_idle();
    assert_eq!(w.view(id).summary.rollup.filed, 1, "arranged");
    w.set_library_plugged(false);

    w.user().download_tracks(id, &["2"]).unwrap();
    wait_five_minutes(&mut w);
    assert_eq!(w.library_files(), Vec::<PathBuf>::new());
    assert_eq!(w.job_count("failed"), 0, "waiting is not a failure");

    w.set_library_plugged(true);
    wait_five_minutes(&mut w);
    assert_eq!(w.view(id).summary.rollup.filed, 2);
    assert_eq!(w.library_files().len(), 2);
}

/// The settings and the filed paths can spell the accents of the library folder two ways.
#[test]
fn a_library_whose_name_has_an_accent_is_seen_to_be_away_too() {
    for filed_as in ["Mus\u{e9}e", "Muse\u{301}e"] {
        let (mut w, id) = hunted(&["alice"]);
        let mut folders = w.folders();
        let parent = folders.library.parent().unwrap().to_path_buf();
        folders.library = parent.join("Mus\u{e9}e");
        std::fs::create_dir_all(&folders.library).unwrap();
        w.user().save_folders(folders).unwrap();
        let album = parent.join(filed_as).join("Album");
        w.handle(
            id,
            Input::LocalFileFiled {
                position: "1".into(),
                file: FileId(1),
                album_folder: album.to_string_lossy().into_owned(),
                path: album.join("One.flac").to_string_lossy().into_owned(),
            },
            Origin::User,
        )
        .unwrap();

        w.user().download_tracks(id, &["2"]).unwrap();
        wait_five_minutes(&mut w);

        assert_eq!(w.view(id).summary.rollup.filed, 1, "{filed_as}");
        assert_eq!(w.library_files(), Vec::<PathBuf>::new());
    }
}

#[test]
fn a_finished_download_waits_for_free_space() {
    let (mut w, id) = hunted(&["alice"]);
    w.slskd().hold_completed_copy_at(1);
    w.user().download_best(id).unwrap();
    w.run_until_idle();
    w.slskd().finish_copies();
    w.set_disk_free_bytes(GB_BYTES);
    wait_five_minutes(&mut w);
    wait_five_minutes(&mut w);
    assert_eq!(w.job_count("failed"), 0, "waiting is not a failure");

    w.set_disk_free_bytes(1000 * GB_BYTES);
    w.advance(Duration::from_mins(1));
    w.run_until_idle();

    assert_eq!(w.view(id).summary.rollup.filed, 2);
}

#[test]
fn a_download_that_cannot_be_filed_asks_the_user_and_is_not_downloaded_again() {
    let (mut w, id) = hunted(&["alice"]);
    // The copy never finishes, so every filing attempt fails.
    w.slskd().hold_completed_copy_at(1);
    w.user().download_tracks(id, &["1"]).unwrap();
    w.run_until_idle();
    for _ in 0..10 {
        w.advance(Duration::from_secs(31));
        w.run_jobs_only();
    }

    assert_eq!(
        release(&w, id).transfers[0].state,
        TransferState::Failed(FailureReason::LibraryWrite)
    );
    assert!(
        w.needs_you()
            .iter()
            .flat_map(|entry| &entry.lanes)
            .any(|entry| entry.lane == Lane::CantFile),
        "Needs you says so"
    );

    w.user()
        .save_preferences(Preferences {
            auto_transfer: true,
            ..Preferences::default()
        })
        .unwrap();
    w.auto_pass(&HealthyAuto);
    w.run_until_idle();
    let asked = w.slskd().requests();
    assert_eq!(
        asked
            .iter()
            .filter(|request| request.starts_with("download ") && request.contains(TRACKS[0]))
            .count(),
        1,
        "automation leaves the track to the user"
    );
}

#[test]
fn an_offline_library_never_rejects_a_peer_that_was_not_asked() {
    let (mut w, id) = hunted(&["alice", "bob"]);
    w.set_volumes_readable(false);
    w.user().download_tracks(id, &["1"]).unwrap();
    let first = release(&w, id).transfers[0].peer.clone();

    wait_five_minutes(&mut w);

    let waiting = release(&w, id);
    assert_eq!(downloads(&w), 0);
    assert_eq!(waiting.transfers[0].peer, first);
    assert!(
        waiting
            .sources
            .iter()
            .all(|source| source.rejected_at.is_none())
    );
    assert_eq!(w.peer_burns(&first.0), 0);

    w.set_volumes_readable(true);
    wait_five_minutes(&mut w);
    assert_eq!(w.view(id).summary.rollup.filed, 1);
}

#[test]
fn an_engine_that_keeps_refusing_the_app_blames_no_peer() {
    let (mut w, id) = hunted(&["alice", "bob"]);
    w.user().download_tracks(id, &["1"]).unwrap();
    for _ in 0..60 {
        w.slskd().fail_next(SlskdError::Unauthorized);
        w.run_until_idle();
        w.advance(Duration::from_mins(1));
    }

    let after = release(&w, id);
    assert_eq!(after.transfers[0].state, TransferState::Requested);
    assert!(
        after
            .sources
            .iter()
            .all(|source| source.rejected_at.is_none())
    );
    assert_eq!(downloads(&w), 60, "one try a minute");
    assert_eq!(w.job_count("failed"), 0, "it waits for the key");
}

#[test]
fn an_engine_that_makes_no_sense_blames_no_peer() {
    let (mut w, id) = hunted(&["alice", "bob"]);
    w.user().download_tracks(id, &["1"]).unwrap();
    w.slskd()
        .fail_next(SlskdError::Malformed("not JSON".into()));
    w.run_until_idle();
    w.advance(Duration::from_mins(5));
    w.run_until_idle();

    let after = release(&w, id);
    assert_eq!(
        after.transfers[0].state,
        TransferState::Failed(FailureReason::EngineUnreachable)
    );
    assert!(
        after
            .sources
            .iter()
            .all(|source| source.rejected_at.is_none())
    );
    assert!(
        after.tracks[0].retry.is_some(),
        "automation waits before it asks again"
    );
    assert_eq!(w.job_count("failed"), 1, "the reason is kept");
}

#[test]
fn a_peer_slskd_cannot_reach_loses_the_track_but_not_its_place() {
    let (mut w, id) = hunted(&["alice", "bob"]);
    w.user().download_tracks(id, &["1"]).unwrap();
    let first = release(&w, id).transfers[0].peer.clone();
    // slskd is up, and gives no answer about this peer on any attempt.
    for _ in 0..5 {
        w.slskd()
            .fail_next(SlskdError::Unreachable("timed out".into()));
        w.run_until_idle();
        w.advance(Duration::from_secs(31));
    }
    w.run_until_idle();

    let after = release(&w, id);
    assert_eq!(w.view(id).summary.rollup.filed, 1);
    let asked = w.slskd().requests();
    let last = asked
        .iter()
        .rfind(|request| request.starts_with("download "))
        .unwrap();
    assert!(
        !last.starts_with(&format!("download {} ", first.0)),
        "the other peer had it: {last}"
    );
    assert!(
        after
            .sources
            .iter()
            .all(|source| source.rejected_at.is_none()),
        "{first:?} may only be offline"
    );
}

#[test]
fn a_file_slskd_refuses_to_queue_moves_on_at_once() {
    let (mut w, id) = hunted(&["alice", "bob"]);
    w.user().download_tracks(id, &["1"]).unwrap();
    let first = release(&w, id).transfers[0].peer.clone();
    w.slskd().fail_next(SlskdError::Refused("no".into()));
    w.run_until_idle();

    assert_eq!(w.view(id).summary.rollup.filed, 1);
    assert_eq!(w.peer_burns(&first.0), 0, "its queue was never reached");
}

#[test]
fn a_request_that_never_reached_the_queue_is_no_queue_timeout() {
    let (mut w, id) = hunted(&["alice", "bob"]);
    w.slskd().hold_transfers_as_requested();
    w.user().download_tracks(id, &["1"]).unwrap();
    let first = release(&w, id).transfers[0].peer.clone();
    w.run_jobs_only();
    for _ in 0..5 {
        w.poll_transfers();
        w.advance(Duration::from_secs(31));
    }

    assert_ne!(release(&w, id).transfers[0].peer, first, "it moved on");
    assert_eq!(w.peer_burns(&first.0), 0);
}

/// slskd answers "busy" or refuses the key for a moment (it restarts, or reads its configuration again), then is fine.
#[test]
fn a_short_refusal_by_the_engine_costs_a_download_a_minute_not_hours() {
    for (refusal, times) in [(SlskdError::Unauthorized, 1), (SlskdError::RateLimited, 8)] {
        let (mut w, id) = hunted(&["alice"]);
        w.user().download_tracks(id, &["1"]).unwrap();
        for _ in 0..times {
            w.slskd().fail_next(refusal.clone());
            assert_eq!(w.run_until_idle().len(), 1, "{refusal}: it never spins");
            w.advance(Duration::from_mins(1) / times);
        }
        w.run_until_idle();

        assert_eq!(w.view(id).summary.rollup.filed, 1, "{refusal}");
        assert_eq!(w.job_count("failed"), 0, "{refusal}");
    }
}

/// Another release is downloading the same file from the same peer. The track waits for its turn, but not for ever: that
/// download may have lost its owner, and never end.
#[test]
fn a_file_taken_by_another_release_is_waited_for_then_looked_for_elsewhere() {
    for (times, moves_on) in [(1, false), (5, true)] {
        let (mut w, id) = hunted(&["alice", "bob"]);
        w.user().download_tracks(id, &["1"]).unwrap();
        let first = release(&w, id).transfers[0].peer.clone();
        for _ in 0..times {
            w.slskd().fail_next(SlskdError::TakenByAnother);
            w.run_jobs_only();
            w.advance(Duration::from_mins(3));
        }
        w.run_jobs_only();

        let now = release(&w, id).transfers[0].peer.clone();
        assert_eq!(now != first, moves_on, "after {times} refusals");
        w.run_until_idle();
        assert_eq!(w.view(id).summary.rollup.filed, 1);
        assert_eq!(w.peer_burns(&first.0), 0, "the peer had no part in it");
    }
}

/// An API key with the read-only role: slskd looks healthy, and refuses every search and download for as long as the user
/// leaves it so. Waiting would never end, and nothing would say why.
#[test]
fn a_key_that_may_only_read_is_reported_not_retried_in_silence() {
    let (mut w, id) = hunted(&["alice"]);
    w.user().download_tracks(id, &["1"]).unwrap();
    w.slskd().fail_next(SlskdError::ReadOnlyKey);
    w.run_jobs_only();

    let told = |w: &World| {
        let failures = w.view(id).failures;
        failures.iter().any(|job| job.reason.contains("readwrite"))
    };
    assert!(told(&w), "{:?}", w.view(id).failures);
    let peer = &release(&w, id).sources[0];
    assert_eq!(peer.rejected_at, None, "the peer was never asked");

    w.user().hunt(id).unwrap();
    w.slskd().fail_next(SlskdError::ReadOnlyKey);
    w.run_jobs_only();
    assert!(told(&w));
    assert_eq!(w.job_count("queued"), 0);
}

/// slskd took the enqueue and never answered: it may still be asking the peer the track moves away from.
#[test]
fn an_enqueue_that_only_times_out_is_cancelled_before_another_peer_is_asked() {
    let (mut w, id) = hunted(&["alice", "bob"]);
    w.user().download_tracks(id, &["1"]).unwrap();
    for _ in 0..5 {
        w.slskd()
            .fail_next(SlskdError::Unreachable("timed out".into()));
        w.run_at_most(1);
        w.advance(Duration::from_secs(31));
    }
    w.run_until_idle();

    let asked: Vec<String> = w
        .slskd()
        .requests()
        .into_iter()
        .filter(|request| request.starts_with("download ") || request.starts_with("cancel "))
        .collect();
    let cancel = asked
        .iter()
        .position(|request| request.starts_with("cancel "));
    assert_eq!(cancel, Some(asked.len() - 2), "{asked:?}");
    assert!(asked[asked.len() - 1].starts_with("download "), "{asked:?}");
}
