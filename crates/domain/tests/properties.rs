//! Invariants checked over random sequences of inputs, from random reachable states.

#![expect(
    clippy::expect_used,
    reason = "a fixture that cannot be built has nothing to assert"
)]

use std::time::Duration;

use std::collections::HashSet;

use domain::{
    Catalog, Context, Decision, DiscogsId, Download, FailureReason, FetchedRelease, FetchedTrack,
    FileId, FinishedSearch, FoundBy, Input, JobPayload, ListedRelease, MAX_SOURCES, PickedFolder,
    Position, Release, ReleaseBuilder, ReleaseId, Scope, SearchTarget, Source, SourceFile, Taking,
    Timestamp, Track, TransferState, Withdraw, decide,
};
use proptest::prelude::*;
use proptest::test_runner::TestCaseError;

const POSITIONS: usize = 8;

fn position(index: usize) -> String {
    format!("P{index}")
}

#[derive(Debug, Clone)]
struct TrackSeed {
    present: bool,
    wanted: bool,
    filed: bool,
    transfer: Option<u8>,
}

fn transfer_state(seed: u8) -> TransferState {
    match seed % 7 {
        0 => TransferState::Requested,
        1 => TransferState::QueuedAtPeer {
            since: Timestamp(0),
        },
        2 => TransferState::InProgress { bytes: 1 },
        3 => TransferState::Completed,
        4 => TransferState::Failed(FailureReason::EngineUnreachable),
        5 => TransferState::Failed(FailureReason::LibraryWrite),
        _ => TransferState::Failed(FailureReason::Stalled),
    }
}

fn release_strategy() -> impl Strategy<Value = Release> {
    (
        prop::collection::vec(
            (
                any::<bool>(),
                any::<bool>(),
                any::<bool>(),
                prop::option::of(any::<u8>()),
            )
                .prop_map(|(present, wanted, filed, transfer)| TrackSeed {
                    present,
                    wanted,
                    filed,
                    transfer,
                }),
            POSITIONS,
        ),
        any::<bool>(),
    )
        .prop_filter_map("seeds always build a valid release", |(seeds, hunting)| {
            let mut builder = ReleaseBuilder::new(ReleaseId(1)).discogs(DiscogsId(42));
            for (index, seed) in seeds.iter().enumerate().filter(|(_, seed)| seed.present) {
                let pos = position(index);
                builder = builder.tracks(&[pos.as_str()]);
                if !seed.wanted {
                    builder = builder.unwanted(&pos);
                }
                if seed.filed {
                    builder = builder.filed(&pos, FileId(i64::try_from(index).unwrap_or_default()));
                }
                // Nothing is under way for a filed track, and nothing active for one the user does not want.
                if let Some(state) = seed.transfer.map(transfer_state)
                    && !seed.filed
                    && (seed.wanted || !state.is_active())
                {
                    builder = builder.transfer(&format!("1:{pos}"), &pos, "peer", state);
                }
            }
            if hunting {
                builder = builder.hunting(Timestamp(0));
            }
            builder.build().ok()
        })
}

fn catalog(renamed: bool) -> Catalog {
    Catalog {
        artist: "Artist".into(),
        title: if renamed {
            "Album (Remastered)"
        } else {
            "Album"
        }
        .into(),
        ..Catalog::default()
    }
}

fn listed(scope: Scope, renamed: bool) -> Input {
    Input::ReleaseListed(Box::new(ListedRelease {
        discogs: DiscogsId(42),
        scope,
        catalog: catalog(renamed),
        added_at: Some(Timestamp(7)),
    }))
}

/// Tracks named after their index, so the same song keeps its title whatever its position is called.
fn songs(positions: impl IntoIterator<Item = (usize, String)>) -> FetchedRelease {
    FetchedRelease {
        discogs: DiscogsId(42),
        master_id: None,
        catalog: catalog(false),
        tracks: positions
            .into_iter()
            .map(|(index, position)| FetchedTrack {
                title: format!("Track {}", self::position(index)),
                position: Position(position),
                duration: Some(Duration::from_mins(3)),
            })
            .collect(),
    }
}

fn fetched(positions: impl IntoIterator<Item = String>) -> Input {
    Input::ReleaseFetched(Box::new(songs(positions.into_iter().enumerate())))
}

/// A tracklist with some of the songs, under the usual positions, another pressing's, or the usual ones the other way
/// round.
fn pressing_strategy() -> impl Strategy<Value = FetchedRelease> {
    (prop::collection::vec(any::<bool>(), POSITIONS), 0..3_u8).prop_map(|(keep, naming)| {
        songs(
            keep.into_iter()
                .enumerate()
                .filter(|(_, kept)| *kept)
                .map(|(index, _)| {
                    let position = match naming {
                        0 => position(index),
                        1 => format!("V{index}"),
                        _ => position(POSITIONS - 1 - index),
                    };
                    (index, position)
                }),
        )
    })
}

/// Discogs tracklists with headings or index tracks: repeated or blank positions.
fn malformed_sync_strategy() -> impl Strategy<Value = Input> {
    (
        0..POSITIONS,
        prop_oneof![Just(String::new()), Just(" ".to_owned())],
    )
        .prop_flat_map(|(index, blank)| {
            prop_oneof![
                Just(fetched([position(index), position(index)])),
                Just(fetched([position(index), blank])),
            ]
        })
}

/// A file named after a track (or not), honest about its size or claiming a bitrate it doesn't have.
fn file_strategy() -> impl Strategy<Value = SourceFile> {
    (0..POSITIONS + 2, any::<bool>(), any::<bool>(), 100..400_u32).prop_map(
        |(index, lossless, honest, length)| {
            let (extension, bit_rate, size) = if lossless {
                ("flac", None, 25_000_000)
            } else {
                ("mp3", Some(320), if honest { 8_000_000 } else { 600_000 })
            };
            SourceFile {
                path: format!("Music\\Album\\Track {}.{extension}", position(index)),
                size,
                extension: extension.into(),
                bit_rate,
                bit_depth: lossless.then_some(16),
                sample_rate: lossless.then_some(44_100),
                length_secs: Some(length),
            }
        },
    )
}

fn search_strategy() -> impl Strategy<Value = Input> {
    (
        prop::option::of(0..POSITIONS + 2),
        any::<bool>(),
        prop::collection::vec(
            (
                0..4_u8,
                prop::collection::vec(file_strategy(), 1..4),
                any::<u16>(),
            ),
            0..6,
        ),
    )
        .prop_map(|(track, typed, found)| {
            Input::SearchFinished(Box::new(FinishedSearch {
                target: track.map_or(SearchTarget::Release, |index| {
                    SearchTarget::Track(Position(position(index)))
                }),
                query: "Artist Album".into(),
                typed,
                sources: found
                    .into_iter()
                    .map(|(peer, files, speed)| Source {
                        peer: format!("peer{peer}").as_str().into(),
                        directory: "Music\\Album".into(),
                        files,
                        free_slot: speed % 2 == 0,
                        upload_speed: u64::from(speed),
                        queue_length: 0,
                        match_score: 1000,
                        found_by: FoundBy::ReleaseSearch,
                        rejected_at: None,
                    })
                    .collect(),
            }))
        })
}

/// One step of a sequence. Some name a transfer or a track by its place among those the step meets, since which there
/// are depends on what came before.
#[derive(Debug, Clone)]
enum Step {
    Input(Input),
    Transfer(usize, TransferState),
    Filed(usize),
    /// The search for a missing track found nothing: that is what makes the track wait.
    Missed(usize),
    /// The wait of a track ended.
    Due(usize),
}

impl Step {
    fn input(self, release: &Release, step: i64, now: Timestamp) -> Option<Input> {
        let transfer = |index: usize| {
            let count = release.transfers.len();
            (count > 0).then(|| release.transfers[index % count].clone())
        };
        match self {
            Self::Input(input) => Some(input),
            Self::Transfer(index, state) => transfer(index).map(|row| Input::TransferObserved {
                transfer: row.id,
                state,
            }),
            Self::Filed(index) => transfer(index)
                .filter(|row| row.state == TransferState::Completed)
                .map(|row| Input::TrackFiled {
                    transfer: row.id,
                    file: FileId(1_000 + step),
                    album_folder: "/library/Album".into(),
                    path: format!("/library/Album/{step}.flac"),
                }),
            Self::Missed(index) => {
                let missing: Vec<_> = release.wanted_missing().collect();
                (!missing.is_empty()).then(|| {
                    let track = missing[index % missing.len()].position.clone();
                    Input::SearchFinished(Box::new(FinishedSearch {
                        target: SearchTarget::Track(track),
                        query: "Artist Track".into(),
                        typed: false,
                        sources: Vec::new(),
                    }))
                })
            }
            Self::Due(index) => {
                let due: Vec<_> = release
                    .wanted_missing()
                    .filter(|track| next_try(track).is_some_and(|at| at <= now))
                    .collect();
                (!due.is_empty()).then(|| Input::SearchDue {
                    position: due[index % due.len()].position.clone(),
                })
            }
        }
    }
}

fn next_try(track: &Track) -> Option<Timestamp> {
    track
        .retry
        .map_or(track.hunt.map(|hunt| hunt.next_try_at), |retry| {
            retry.next_try_at
        })
}

fn position_strategy() -> impl Strategy<Value = Position> {
    (0..POSITIONS + 1, any::<bool>()).prop_map(|(index, vinyl)| {
        Position(if vinyl {
            format!("V{index}")
        } else {
            position(index)
        })
    })
}

fn tracklist_strategy() -> impl Strategy<Value = Input> {
    (pressing_strategy(), 0..4_u8).prop_map(|(pressing, kind)| match kind {
        0 => Input::ReleaseFetched(Box::new(pressing)),
        1 => Input::TracklistReplaced(Box::new(pressing)),
        2 => Input::ManualRelease(Box::new(pressing)),
        _ => Input::PickedFolder(Box::new(PickedFolder {
            artist: "Artist".into(),
            title: "Album".into(),
            source: Source {
                peer: "picked".into(),
                directory: "Music\\Album".into(),
                files: Vec::new(),
                free_slot: true,
                upload_speed: 1,
                queue_length: 0,
                match_score: 1000,
                found_by: FoundBy::ReleaseSearch,
                rejected_at: None,
            },
            tracks: pressing.tracks,
        })),
    })
}

/// What the user clicks and what automation asks, about the whole release or one track.
fn command_strategy() -> impl Strategy<Value = Input> {
    prop_oneof![
        any::<bool>().prop_map(|pause| Input::StopHunt { pause }),
        Just(Input::HuntRelease),
        Just(Input::HuntRelease),
        Just(Input::SkipRelease),
        Just(Input::UnskipRelease),
        Just(Input::CancelTransfers),
        prop_oneof![
            Just(Taking::Verified),
            Just(Taking::Unverified),
            Just(Taking::Automatic)
        ]
        .prop_map(Input::DownloadBest),
        (position_strategy(), 0..9_u8).prop_map(|(position, kind)| match kind {
            0 => Input::SearchTrackNow { position },
            1 => Input::CancelTransfer { position },
            2 => Input::DownloadTracks {
                positions: vec![position],
            },
            3 => Input::RemoveTrack {
                position,
                file: false,
            },
            4 => Input::FiledFilesDeleted {
                positions: vec![position],
            },
            5 => Input::ClearStaleFile { position },
            6 => Input::LocalFileFiled {
                position,
                file: FileId(500),
                album_folder: "/library/Album".into(),
                path: "/library/Album/own.flac".into(),
            },
            _ => Input::SearchDue { position },
        }),
        (position_strategy(), any::<bool>())
            .prop_map(|(position, wanted)| Input::SetTrackWanted { position, wanted }),
    ]
}

fn step_strategy() -> impl Strategy<Value = Step> {
    prop_oneof![
        2 => search_strategy().prop_map(Step::Input),
        1 => malformed_sync_strategy().prop_map(Step::Input),
        1 => (
            prop_oneof![
                Just(Scope::Collection),
                Just(Scope::Wantlist),
                Just(Scope::Other)
            ],
            any::<bool>()
        )
            .prop_map(|(scope, renamed)| Step::Input(listed(scope, renamed))),
        2 => tracklist_strategy().prop_map(Step::Input),
        6 => command_strategy().prop_map(Step::Input),
        3 => (any::<usize>(), any::<u8>())
            .prop_map(|(index, state)| Step::Transfer(index, transfer_state(state))),
        1 => any::<usize>().prop_map(Step::Filed),
        3 => any::<usize>().prop_map(Step::Missed),
        3 => any::<usize>().prop_map(Step::Due),
    ]
}

/// Until M3, nothing queues a download without an explicit user command. A new `JobPayload` variant must opt in here.
fn assert_no_download_jobs(job: &JobPayload) -> Result<(), TestCaseError> {
    match job {
        JobPayload::FetchRelease { .. }
        | JobPayload::ReleaseSearch { .. }
        | JobPayload::TrackSearch { .. }
        | JobPayload::CancelTransfers { .. }
        | JobPayload::RequestTransfers { .. }
        | JobPayload::CoverArt { .. }
        | JobPayload::FileTrack { .. } => Ok(()),
        JobPayload::DiscogsSync { .. } => {
            prop_assert!(false, "decide asked for a Discogs sync");
            Ok(())
        }
    }
}

/// What each job kind may ask for, given the state before and after. Exhaustive so a new job kind has to answer.
fn check_job(job: &JobPayload, before: &Release, after: &Release) -> Result<(), TestCaseError> {
    assert_no_download_jobs(job)?;
    prop_assert_eq!(job.release(), Some(before.id));
    match job {
        JobPayload::FetchRelease { discogs, .. } => {
            prop_assert!(!after.tracklist_fetched, "fetched a tracklist twice");
            prop_assert_eq!(Some(*discogs), after.discogs);
        }
        JobPayload::ReleaseSearch { .. } => {
            prop_assert!(
                after.wanted_missing().next().is_some(),
                "searched with nothing missing"
            );
        }
        JobPayload::CoverArt { .. } => {
            prop_assert!(
                after.tracks.iter().any(|track| track.outcome.is_filed()),
                "asked for the cover of an empty folder"
            );
        }
        JobPayload::TrackSearch { track, .. } => {
            prop_assert!(after.is_hunting(), "searched a track outside a hunt");
            prop_assert!(
                after
                    .wanted_missing()
                    .any(|wanted| &wanted.position == track),
                "searched track {:?} that isn't wanted and missing",
                track
            );
        }
        JobPayload::DiscogsSync { .. } => unreachable!("caught by assert_no_download_jobs"),
        JobPayload::RequestTransfers { transfer, .. } => {
            let row = after.transfers.iter().find(|row| &row.id == transfer);
            prop_assert_eq!(row.map(|row| &row.state), Some(&TransferState::Requested));
            prop_assert!(
                row.and_then(|row| after.track(&row.track))
                    .is_some_and(|track| track.wanted && !track.outcome.is_filed()),
                "P9: queued download {transfer:?} for a track that is not wanted and missing"
            );
        }
        JobPayload::FileTrack {
            transfer, position, ..
        } => {
            let row = after.transfers.iter().find(|row| &row.id == transfer);
            prop_assert_eq!(row.map(|row| &row.state), Some(&TransferState::Completed));
            prop_assert_eq!(row.map(|row| &row.track), Some(position));
        }
        JobPayload::CancelTransfers { downloads, .. } => {
            let active = |release: &Release, download: &Download| {
                release
                    .transfers
                    .iter()
                    .any(|row| row.download() == *download && row.state.is_active())
            };
            for id in downloads {
                prop_assert!(active(before, id), "cancelled {id:?}, which was not active");
                prop_assert!(!active(after, id), "cancelled {id:?} and kept it");
            }
        }
    }
    Ok(())
}

/// A download never just disappears: slskd is told to stop an active one, and the filing of a finished one is taken
/// back. The exceptions are the two inputs that report how that very download ended.
fn check_no_lost_transfer(
    input: &Input,
    before: &Release,
    decision: &Decision,
) -> Result<(), TestCaseError> {
    let reported = if let Input::TransferObserved { transfer, .. }
    | Input::TrackFiled { transfer, .. } = input
    {
        Some(transfer)
    } else {
        None
    };
    for row in &before.transfers {
        let kept = decision
            .release
            .transfers
            .iter()
            .any(|after| after.id == row.id);
        if kept || reported == Some(&row.id) || !row.state.has_claim() {
            continue;
        }
        let answered = if row.state.is_active() {
            decision.jobs.iter().any(|job| {
                matches!(job, JobPayload::CancelTransfers { downloads, .. } if downloads.contains(&row.download()))
            })
        } else {
            decision
                .withdraw
                .contains(&Withdraw::FileTrack(row.id.clone()))
        };
        prop_assert!(answered, "{row:?} was dropped and nobody was told");
    }
    let ids: HashSet<_> = decision
        .release
        .transfers
        .iter()
        .map(|row| &row.id)
        .collect();
    prop_assert_eq!(ids.len(), decision.release.transfers.len(), "one id twice");
    Ok(())
}

/// Only what is asked for by name forgets a filed file, and only the user changes a tick. The one exception: a hunt of
/// a release with nothing ticked that nobody skipped wants all of it.
fn check_users_choices(
    input: &Input,
    before: &Release,
    after: &Release,
) -> Result<(), TestCaseError> {
    let forgets_files = matches!(
        input,
        Input::TracklistReplaced(_)
            | Input::RemoveTrack { .. }
            | Input::FiledFilesDeleted { .. }
            | Input::ClearStaleFile { .. }
            | Input::LocalFileFiled { .. }
    );
    let ticks = matches!(
        input,
        Input::SetTrackWanted { .. } | Input::SkipRelease | Input::UnskipRelease
    ) || (matches!(input, Input::HuntRelease)
        && before.skipped_at.is_none()
        && before.tracks.iter().all(|track| !track.wanted));
    for old in &before.tracks {
        let same_song = after.tracks.iter().filter(|new| new.title == old.title);
        // Its title is gone and its position has one nobody had before: Discogs corrected the title.
        let corrected = after
            .track(&old.position)
            .is_some_and(|new| before.tracks.iter().all(|row| row.title != new.title));
        if corrected {
            continue;
        }
        if !forgets_files && old.outcome.is_filed() {
            prop_assert!(
                same_song.clone().any(|new| new.outcome == old.outcome),
                "{:?} lost its file",
                old.position
            );
        }
        if !ticks {
            prop_assert!(
                same_song.clone().all(|new| new.wanted == old.wanted),
                "{:?} lost its tick",
                old.position
            );
        }
    }
    for row in &after.transfers {
        let track = after.track(&row.track);
        prop_assert!(
            !row.state.is_active() || track.is_some_and(|track| track.wanted),
            "{row:?} downloads a track the user does not want"
        );
        prop_assert!(
            track.is_some_and(|track| !track.outcome.is_filed()),
            "{row:?} is under way for a filed track"
        );
    }
    Ok(())
}

#[test]
fn nothing_downloads_without_a_click() {
    let release = ReleaseBuilder::new(ReleaseId(1))
        .discogs(DiscogsId(1))
        .tracks(&["1", "2", "3"])
        .build()
        .unwrap();
    let ctx = Context {
        ..Context::default()
    };
    let hunted = decide(&release, Input::HuntRelease, &ctx).unwrap();
    for job in &hunted.jobs {
        assert_no_download_jobs(job).unwrap();
    }
    assert!(
        hunted.release.transfers.is_empty(),
        "hunting alone must not open a transfer"
    );
}

/// Long enough for the short waits to end within a sequence.
const STEP: Duration = Duration::from_mins(20);

proptest! {
    #[test]
    fn every_decision_keeps_the_aggregate_consistent(
        start in release_strategy(),
        steps in prop::collection::vec(step_strategy(), 1..40),
    ) {
        let mut release = start;
        let mut now = Timestamp(0);
        for (index, step) in steps.into_iter().enumerate() {
            now = now.plus(STEP);
            let ctx = Context {
                now,
                ..Context::default()
            };
            let Some(input) = step.input(&release, i64::try_from(index).unwrap_or_default(), now) else {
                continue;
            };
            let Ok(decision) = decide(&release, input.clone(), &ctx) else { continue };
            let after = &decision.release;

            if matches!(input, Input::SearchFinished(_)) {
                if !release.is_hunting() {
                    prop_assert!(decision.is_noop(&release), "a search changed a release nobody is hunting");
                }
                prop_assert!(
                    release.download_requested_at.is_some()
                        || !decision.jobs.iter().any(|job| matches!(job, JobPayload::RequestTransfers { .. })),
                    "a search downloaded what nobody asked for"
                );
            }
            // Or the same track is searched again at once, for ever.
            if let Input::SearchDue { position } = &input
                && let Some(track) = after.track(position)
                && !decision.jobs.is_empty()
            {
                prop_assert!(next_try(track).is_none_or(|at| at > now), "a due search left its wait where it was");
            }
            let release_sources: Vec<_> = after
                .sources
                .iter()
                .filter(|source| source.found_by == FoundBy::ReleaseSearch)
                .collect();
            prop_assert!(release_sources.len() <= MAX_SOURCES + 1, "more than a search keeps, plus a picked folder");
            let peers: HashSet<_> = release_sources.iter().map(|source| &source.peer).collect();
            prop_assert_eq!(peers.len(), release_sources.len(), "two folders from one peer");

            prop_assert_eq!(after.check_invariants(), Ok(()));
            prop_assert_eq!(after.id, release.id);

            // A moved wait and a transfer's progress show on the page without a line in the timeline.
            if after != &release
                && !matches!(input, Input::SearchDue { .. } | Input::TransferObserved { .. })
            {
                prop_assert!(!decision.history.is_empty(), "a state change without history");
            }

            for job in &decision.jobs {
                check_job(job, &release, after)?;
            }
            check_no_lost_transfer(&input, &release, &decision)?;
            check_users_choices(&input, &release, after)?;

            release = decision.release;
        }
    }
}

/// Row 9.3: a release fails only when no source remains for any wanted track, and never while one does.
///
/// The claim is about a *claim*, so it is checked where the app makes one: after a transfer fails and the track cannot
/// be handed to another source, the release must not look finished — it waits for its retry, which is what keeps
/// "failed" meaning "there is nothing left to try". A release that reported itself done while a usable source sat unused
/// would be the bug this row exists to rule out.
///
/// The release is built with between one and three peers sharing the album, so there is always something to try at the
/// start; a release with no sources could not exercise a failover at all.
#[test]
fn a_release_fails_only_when_no_source_remains() {
    let cases = 32;
    for peer_count in 1..=3_u32 {
        for track_count in 1..=4_usize {
            for _ in 0..cases {
                let mut release = release_with_peers(track_count, peer_count);
                let ctx = Context::default();
                for _ in 0..6 {
                    let Some(transfer) = release
                        .transfers
                        .first()
                        .map(|transfer| transfer.id.clone())
                    else {
                        break;
                    };
                    let Ok(decision) = decide(
                        &release,
                        Input::TransferObserved {
                            transfer,
                            state: TransferState::Failed(FailureReason::TransferLost),
                        },
                        &ctx,
                    ) else {
                        continue;
                    };
                    release = decision.release;

                    if release.wanted_missing().next().is_none() {
                        break;
                    }
                    let waiting = release.tracks.iter().any(|track| track.retry.is_some());
                    let in_flight = !release.transfers.is_empty();
                    let searching = decision.jobs.iter().any(|job| {
                        matches!(
                            job,
                            JobPayload::ReleaseSearch { .. } | JobPayload::TrackSearch { .. }
                        )
                    });
                    assert!(
                        waiting || in_flight || searching,
                        "{track_count} tracks over {peer_count} peers left nothing to try"
                    );
                }
            }
        }
    }
}

/// A release whose `peers` peers each share every track, so a failure always has somewhere else to go at first.
fn release_with_peers(tracks: usize, peers: u32) -> Release {
    let positions: Vec<String> = (1..=tracks).map(|n| n.to_string()).collect();
    let names: Vec<&str> = positions.iter().map(String::as_str).collect();
    let mut release = ReleaseBuilder::new(ReleaseId(1))
        .tracks(&names)
        .hunting(Timestamp(0))
        .build()
        .expect("a built release");
    release.sources = (0..peers)
        .map(|peer| {
            let name = format!("peer-{peer}");
            Source {
                peer: domain::PeerName(name.clone()),
                directory: format!("Music\\{name}\\Album"),
                files: (0..tracks)
                    .map(|n| SourceFile {
                        path: format!("Music\\{name}\\Album\\{:02} Track.flac", n + 1),
                        size: 30_000_000,
                        extension: "flac".into(),
                        bit_rate: None,
                        bit_depth: Some(16),
                        sample_rate: Some(44_100),
                        length_secs: Some(240),
                    })
                    .collect(),
                free_slot: true,
                upload_speed: 1_000,
                queue_length: 0,
                match_score: 1000,
                found_by: FoundBy::ReleaseSearch,
                rejected_at: None,
            }
        })
        .collect();
    // One transfer in flight, so there is something to fail.
    release.transfers.push(domain::Transfer {
        id: "1:1".into(),
        track: Position(positions[0].clone()),
        peer: domain::PeerName("peer-0".into()),
        remote_path: String::new(),
        state: TransferState::Requested,
    });
    release
}
