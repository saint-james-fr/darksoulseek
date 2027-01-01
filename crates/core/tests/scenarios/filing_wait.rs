//! Between "slskd finished" and "in the library": the track is spoken for, so nothing downloads or searches it again.

use std::time::Duration;

use domain::{DiscogsId, JobPayload, Lane, ReleaseId, ReleaseStatus};
use dss_core::auto_hunt::AutoFacts as _;
use dss_core::library::GB_BYTES;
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

/// What Needs you and the release page both say about files that wait: the track, the file and the reason.
fn waiting(w: &World, id: ReleaseId) -> Vec<(String, String, String)> {
    let page = w.view(id).waiting;
    let entry = w
        .needs_you()
        .into_iter()
        .find(|entry| entry.release == id)
        .map(|entry| {
            let lanes: Vec<_> = entry
                .lanes
                .iter()
                .filter(|lane| lane.lane == Lane::WaitingToFile)
                .filter_map(|lane| lane.track.clone())
                .collect();
            let files: Vec<_> = entry
                .waiting
                .iter()
                .map(|file| file.track.clone())
                .collect();
            assert_eq!(lanes, files, "one line in the lane per file");
            entry.waiting
        })
        .unwrap_or_default();
    assert_eq!(page, entry, "both pages say the same");
    page.into_iter()
        .map(|file| (file.track.0, file.file, file.reason))
        .collect()
}

#[test]
fn a_file_that_waits_for_the_library_says_so_until_it_is_filed() {
    for reason in ["emptied or unplugged", "missing", "full"] {
        let (mut w, id) = hunted();
        w.user().download_tracks(id, &["1"]).unwrap();
        w.run_until_idle();
        let block = |w: &World, on: bool| match reason {
            "emptied or unplugged" => w.set_library_plugged(!on),
            "missing" => w.set_volumes_readable(!on),
            _ => w.set_disk_free_bytes(if on { GB_BYTES } else { 1000 * GB_BYTES }),
        };
        // The file arrives first: a drive that is away also holds back the request.
        w.user().download_tracks(id, &["2"]).unwrap();
        w.run_at_most(1);
        while w.poll_transfers() > 0 {}
        assert_eq!(waiting(&w, id), [], "{reason}: it was not tried yet");
        block(&w, true);

        for _ in 0..5 {
            w.run_until_idle();
            let said = waiting(&w, id);
            let [(track, file, why)] = said.as_slice() else {
                panic!("{reason}: {said:?}");
            };
            assert_eq!(
                (track.as_str(), file.as_str()),
                ("2", "02 Microscopic.flac")
            );
            let names_it = match reason {
                "emptied or unplugged" => {
                    why.contains(&w.library_root().display().to_string())
                        && why.contains("put any file in it")
                }
                "missing" => why.contains("check that its drive is connected"),
                _ => why.contains("not enough free disk space"),
            };
            assert!(names_it, "{reason}: {why}");
            assert!(!why.contains("retry in"), "{why}");
            w.advance(Duration::from_mins(1));
        }
        assert_eq!(w.needs_you_counts().badge, 1, "{reason}");
        assert_eq!(w.job_count("failed"), 0, "{reason}: waiting is no failure");
        assert_eq!(w.peer_burns("peer"), 0, "{reason}");

        block(&w, false);
        w.run_until_idle();
        assert_eq!(waiting(&w, id), [], "{reason}");
        assert_eq!(w.view(id).summary.rollup.filed, 2, "{reason}");
        assert_eq!(w.needs_you(), [], "{reason}");
    }
}

/// The track was unticked, or renumbered by another pressing, while its file waits. The file is still filed later.
#[test]
fn a_waiting_file_is_named_whatever_happened_to_its_track() {
    let (mut w, id) = hunted();
    w.discogs().add(&release_tracks(
        2002,
        "Broadcast - Tender Buttons",
        &[("A1", TRACKS[0]), ("A2", TRACKS[1])],
    ));
    w.user().download_tracks(id, &["1"]).unwrap();
    w.run_until_idle();
    w.user().download_tracks(id, &["2"]).unwrap();
    w.run_at_most(1);
    while w.poll_transfers() > 0 {}
    w.set_library_plugged(false);
    w.run_until_idle();

    w.user().untick(id, "2").unwrap();
    assert_eq!(waiting(&w, id).len(), 1);

    w.repick_manual_release(id, DiscogsId(2002)).unwrap();
    w.run_until_idle();
    assert_eq!(waiting(&w, id)[0].0, "A2");

    w.set_library_plugged(true);
    w.advance(Duration::from_mins(1));
    w.run_until_idle();
    assert_eq!(waiting(&w, id), []);
}

/// slskd still copies the file: an ordinary retry, over in a minute, asks nothing of the user.
#[test]
fn a_file_that_is_only_being_copied_is_not_shown_as_waiting() {
    let (mut w, id) = hunted();
    w.slskd().hold_completed_copy_at(1_000_000);
    w.user().download_tracks(id, &["1"]).unwrap();
    w.run_until_idle();
    assert_eq!(w.job_count("queued"), 1, "arranged");
    assert_eq!(waiting(&w, id), []);
}

/// On a busy disk, filing on the async threads stopped the whole daemon for seconds, health check included.
#[test]
fn a_file_is_not_put_in_the_library_by_the_thread_that_runs_the_app() {
    let (mut w, id) = hunted();

    w.user().download_best(id).unwrap();
    w.run_until_idle();

    let threads = w.tagger().threads();
    assert_eq!(threads.len(), TRACKS.len(), "arranged: both tracks filed");
    assert!(!threads.contains(&std::thread::current().id()));
}

/// Albums imported into another app, then deleted here. The hidden marker stays, so the folder is no unplugged drive.
#[test]
fn a_library_the_user_emptied_still_takes_files() {
    for handoff in [false, true] {
        let (mut w, id) = hunted();
        w.user().save_library_handoff(handoff).unwrap();
        w.user().download_tracks(id, &["1"]).unwrap();
        w.run_until_idle();
        w.empty_library();
        assert!(w.library_files().is_empty(), "arranged");

        assert!(w.live_auto().volumes_readable(), "handoff {handoff}");
        w.user().download_tracks(id, &["2"]).unwrap();
        w.run_until_idle();

        assert_eq!(waiting(&w, id), [], "handoff {handoff}");
        assert_eq!(w.library_files().len(), 1, "handoff {handoff}");
        assert_eq!(w.view(id).summary.rollup.filed, 2, "handoff {handoff}");
    }
}

/// The marker goes with its drive, and nothing the app does by itself puts one in the folder that is left.
#[test]
fn an_unplugged_drive_holds_files_back_when_another_app_takes_over_too() {
    let (mut w, id) = hunted();
    w.user().save_library_handoff(true).unwrap();
    w.user().download_tracks(id, &["1"]).unwrap();
    w.run_until_idle();
    w.set_library_plugged(false);

    w.user().download_tracks(id, &["2"]).unwrap();
    for _ in 0..3 {
        assert!(!w.live_auto().volumes_readable());
        w.run_until_idle();
        w.advance(Duration::from_mins(1));
    }

    assert!(w.library_files().is_empty());
    assert_eq!(waiting(&w, id).len(), 1);
}

/// A library emptied before the marker existed looks like an unplugged drive until the user says otherwise.
#[test]
fn saying_that_another_app_takes_over_files_what_waited() {
    let (mut w, id) = hunted();
    w.user().download_tracks(id, &["1"]).unwrap();
    w.run_until_idle();
    w.set_library_plugged(false);
    w.user().download_tracks(id, &["2"]).unwrap();
    w.run_until_idle();
    assert_eq!(waiting(&w, id).len(), 1, "arranged");

    w.user().save_library_handoff(true).unwrap();
    w.advance(Duration::from_mins(1));
    w.run_until_idle();

    assert_eq!(waiting(&w, id), []);
    assert_eq!(w.view(id).summary.rollup.filed, 2);
}

/// The albums are in the other app now: a file that left is still owned, so nothing looks for it again.
#[test]
fn automation_leaves_an_album_alone_once_another_app_has_it() {
    let (mut w, id) = hunted();
    w.user().save_library_handoff(true).unwrap();
    w.user().download_best(id).unwrap();
    w.run_until_idle();
    w.user()
        .save_preferences(Preferences {
            auto_search: true,
            auto_transfer: true,
            ..Preferences::default()
        })
        .unwrap();
    let asked = w.slskd().requests().len();
    w.empty_library();

    let facts = w.live_auto();
    let pass = w.auto_pass(&facts);
    w.run_until_idle();

    assert_eq!((pass.started, pass.paused), (0, None));
    assert_eq!(w.slskd().requests().len(), asked);
    assert_eq!(w.view(id).summary.rollup.status(), ReleaseStatus::Complete);
}
