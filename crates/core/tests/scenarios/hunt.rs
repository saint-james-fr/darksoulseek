use domain::{History, JobPayload, Rejected, ReleaseStatus};
use dss_core::release::HandleError;
use dss_testkit::{FakePeer, World, release, release_tracks};

#[test]
fn hunting_a_release_runs_its_search_once() {
    let mut w = World::new();
    let id = w.sync(&release(1001, "Broadcast - Tender Buttons", &["1", "2"]));

    w.user().hunt(id).unwrap();
    w.user().hunt(id).unwrap();

    assert_eq!(w.view(id).summary.rollup.status(), ReleaseStatus::Hunting);
    assert_eq!(
        w.run_until_idle(),
        [
            JobPayload::ReleaseSearch { release: id },
            JobPayload::TrackSearch {
                release: id,
                track: "1".into()
            },
            JobPayload::TrackSearch {
                release: id,
                track: "2".into()
            },
        ],
        "nobody shares it, so each missing track gets its own search"
    );
    assert_eq!(w.run_until_idle(), []);
}

#[test]
fn stopping_a_hunt_withdraws_its_queued_search() {
    let mut w = World::new();
    let id = w.sync(&release(1002, "Broadcast - Haha Sound", &["1", "2"]));
    w.user().hunt(id).unwrap();

    w.user().stop_hunt(id).unwrap();

    assert_eq!(w.view(id).summary.rollup.status(), ReleaseStatus::NotHunted);
    assert_eq!(w.run_until_idle(), []);
    assert_eq!(w.history(id).last(), Some(&History::HuntStopped));
}

#[test]
fn a_release_with_nothing_wanted_cannot_be_hunted() {
    let mut w = World::new();
    let id = w.sync(&release(7, "Stereolab - Dots and Loops", &["A1"]));
    w.user().untick(id, "A1").unwrap();

    let result = w.user().hunt(id);

    assert!(matches!(
        result,
        Err(HandleError::Rejected(Rejected::NothingToHunt))
    ));
    assert_eq!(w.run_until_idle(), []);
}

/// The library's "Hunt selected" is allowed to mean "I want this release": it wants every track first, then
/// sends the ordinary hunt. The domain still refuses a bare hunt of a nothing-wanted release, above.
#[test]
fn hunting_a_nothing_wanted_selection_wants_it_first() {
    let mut w = World::new();
    let id = w.sync(&release(8, "Stereolab - Dots and Loops", &["A1", "A2"]));
    w.user().untick(id, "A1").unwrap();
    w.user().untick(id, "A2").unwrap();
    assert_eq!(
        w.view(id).summary.rollup.status(),
        ReleaseStatus::NothingWanted
    );

    let started = w.user().hunt_selected(&[id]).unwrap();

    assert_eq!(started, 1);
    let view = w.view(id);
    assert!(view.tracks.iter().all(|track| track.wanted));
    assert_eq!(view.summary.rollup.status(), ReleaseStatus::Hunting);
}

/// The skip withdrew the queued search, so undoing it has to queue one again.
#[test]
fn undoing_a_skip_hunts_again_for_the_ticked_tracks_only() {
    let mut w = World::new();
    let id = w.sync(&release(
        1003,
        "Broadcast - The Noise Made by People",
        &["1", "2"],
    ));
    w.user().untick(id, "2").unwrap();
    w.user().hunt(id).unwrap();
    w.user().skip(id).unwrap();

    w.user().undo_skip(id, &["1"], true).unwrap();

    assert_eq!(w.view(id).summary.rollup.status(), ReleaseStatus::Hunting);
    assert_eq!(
        w.run_until_idle(),
        [
            JobPayload::ReleaseSearch { release: id },
            JobPayload::TrackSearch {
                release: id,
                track: "1".into()
            },
        ]
    );
}

/// One release a peer shares, hunted once, so its source is known, then stopped so it can be hunted again.
fn hunted() -> (World, domain::ReleaseId) {
    let mut w = World::new();
    let titles = ["Paper Girl", "Microscopic"];
    w.slskd().add_peer(FakePeer::new("alice").sharing_album(
        "Music\\Broadcast\\Tender Buttons",
        &titles,
        "flac",
    ));
    let id = w.sync(&release_tracks(
        1001,
        "Broadcast - Tender Buttons",
        &[("1", titles[0]), ("2", titles[1])],
    ));
    w.user().hunt(id).unwrap();
    w.run_until_idle();
    assert_eq!(w.candidate_peers(id), ["alice"]);
    w.user().stop_hunt(id).unwrap();
    w.advance(std::time::Duration::from_secs(1));
    (w, id)
}

/// slskd marks a search complete, then writes its answers a moment later. Read in between, a good release looked as if
/// nobody shared it any more and lost its sources.
#[test]
fn a_hunt_waits_out_the_gap_between_complete_and_its_answers() {
    for lag in [1, 3] {
        let (mut w, id) = hunted();
        w.slskd().lag_responses_after_completion(lag);

        w.user().hunt(id).unwrap();
        assert!(!w.run_until_idle().is_empty(), "it searched");

        assert_eq!(w.candidate_peers(id), ["alice"], "{lag} empty reads");
    }
}

#[test]
fn a_hunt_whose_search_broke_keeps_its_sources_and_searches_again() {
    let (mut w, id) = hunted();
    w.slskd().break_next_search();
    w.user().hunt(id).unwrap();
    w.run_until_idle();
    assert_eq!(w.candidate_peers(id), ["alice"]);
    assert_eq!(w.job_count("queued"), 1, "the search waits to run again");

    w.advance(std::time::Duration::from_mins(1));
    w.run_until_idle();

    assert_eq!(w.candidate_peers(id), ["alice"]);
    assert_eq!(w.job_count("queued"), 0);
}
