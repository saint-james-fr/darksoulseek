use std::collections::HashSet;

use crate::acquire::{
    cancel_transfer, cancel_transfers, clear_stale_file, download_best, download_picks,
    download_tracks, drop_transfers, filed, stop_active, track_filed, track_repathed,
    transfer_observed,
};
use crate::decision::{Context, Decision, History, JobPayload, Rejected, Withdraw};
use crate::hunting::{all_searches, search_due, search_finished, search_track_now, stop_hunt};
use crate::input::{FetchedRelease, FetchedTrack, Input, ListedRelease, PickedFolder};
use crate::release::{HuntState, Release, Scope, Track, TrackOutcome, TransferState};
use crate::source::{FoundBy, Source};
use crate::values::{DiscogsId, Position};

/// All acquisition rules. Pure: the same release, input and context always give the same decision.
pub fn decide(release: &Release, input: Input, ctx: &Context) -> Result<Decision, Rejected> {
    let decision = match input {
        Input::ReleaseListed(listed) => list(release, &listed),
        Input::ReleaseFetched(fetched) => fetch(release, &fetched, true),
        Input::TracklistReplaced(fetched) => fetch(release, &fetched, false),
        Input::SetTrackWanted { position, wanted } => {
            set_track_wanted(release, &position, wanted, ctx)
        }
        Input::HuntRelease => hunt(release, ctx),
        Input::SkipRelease => Ok(skip_release(release, ctx)),
        Input::UnskipRelease => unskip_release(release, ctx),
        Input::UndoSkip {
            wanted,
            hunting,
            paused,
        } => undo_skip(release, &wanted, hunting, paused, ctx),
        Input::StopHunt { pause } => Ok(stop_hunt(release, pause, ctx)),
        Input::SearchFinished(finished) => Ok(search_finished(release, &finished, ctx)),
        Input::SearchTrackNow { position } => search_track_now(release, &position),
        Input::SearchDue { position } => search_due(release, &position, ctx),
        Input::ManualRelease(fetched) => manual_release(release, &fetched),
        Input::DiscogsMetadata(fetched) => Ok(discogs_metadata(release, &fetched)),
        Input::PickedFolder(picked) => picked_folder(release, &picked, ctx),
        Input::DownloadBest(taking) => download_best(release, ctx, taking),
        Input::CancelTransfers => cancel_transfers(release),
        Input::CancelTransfer { position } => cancel_transfer(release, &position),
        Input::DownloadTracks { positions } => download_tracks(release, &positions, ctx),
        Input::DownloadPicks {
            picks,
            whole_release,
        } => download_picks(release, &picks, whole_release, ctx),
        Input::TransferObserved { transfer, state } => {
            transfer_observed(release, &transfer, &state, ctx)
        }
        Input::TrackFiled {
            transfer,
            file,
            album_folder,
            path,
        } => track_filed(release, &transfer, file, &album_folder, &path, ctx.now),
        Input::LocalFileFiled {
            position,
            file,
            album_folder,
            path,
        } => filed(release, &position, file, &album_folder, &path, ctx.now),
        Input::TrackRepathed { position, path } => track_repathed(release, &position, &path),
        Input::ClearStaleFile { position } => clear_stale_file(release, &position),
        Input::RemoveTrack { position, file } => remove_track(release, &position, file),
        Input::FiledFilesDeleted { positions } => Ok(filed_files_deleted(release, &positions)),
    }?;
    let decision = end_hunt_when_nothing_is_missing(decision);
    debug_assert_eq!(decision.release.check_invariants(), Ok(()));
    Ok(decision)
}

impl Scope {
    /// Owning a release outranks wanting it; any Discogs scope replaces a manual "Other". A release never
    /// leaves the collection through sync: removals from Discogs are not tracked (S10 was dropped).
    fn merge(self, incoming: Self) -> Self {
        match (self, incoming) {
            (Self::Collection, _) | (_, Self::Collection) => Self::Collection,
            (Self::Wantlist, _) | (_, Self::Wantlist) => Self::Wantlist,
            (Self::Other, Self::Other) => Self::Other,
        }
    }
}

/// Hunting is only meaningful while a wanted track is missing; filing or unticking the last one ends it, so a
/// later re-tick or resync can start a new hunt.
fn end_hunt_when_nothing_is_missing(mut decision: Decision) -> Decision {
    if decision.release.is_hunting() && decision.release.wanted_missing().next().is_none() {
        decision.release.hunt = HuntState::NotHunted;
        decision.withdraw.extend(all_searches(&decision.release));
        decision.history.push(History::HuntEnded);
    }
    decision
}

/// The user removed a row from the release. A live or still-filing transfer refuses: cancelling is its own action,
/// and dropping the row underneath it would leave a job reporting on a track nobody lists.
fn remove_track(release: &Release, position: &Position, file: bool) -> Result<Decision, Rejected> {
    if release.track(position).is_none() {
        return Err(Rejected::UnknownTrack(position.clone()));
    }
    if release.transfers.iter().any(|transfer| {
        &transfer.track == position && !matches!(transfer.state, TransferState::Failed(_))
    }) {
        return Err(Rejected::TrackTransferring(position.clone()));
    }
    let mut next = release.clone();
    next.tracks.retain(|track| &track.position != position);
    // Only failed ones are left: they have no job.
    next.transfers
        .retain(|transfer| &transfer.track != position);
    next.sources.retain(
        |source| !matches!(&source.found_by, FoundBy::TrackSearch(found) if found == position),
    );
    Ok(Decision {
        release: next,
        jobs: Vec::new(),
        withdraw: vec![Withdraw::TrackSearch(release.id, position.clone())],
        peer_signals: Vec::new(),
        history: vec![History::TrackRemoved {
            position: position.clone(),
            file,
        }],
    })
}

/// The user deleted filed copies. Every listed position that is still filed becomes missing; the rows stay, wanted.
fn filed_files_deleted(release: &Release, positions: &[Position]) -> Decision {
    let mut next = release.clone();
    let mut cleared = Vec::new();
    for track in &mut next.tracks {
        if positions.contains(&track.position) && track.outcome.is_filed() {
            track.outcome = TrackOutcome::Missing;
            cleared.push(track.position.clone());
        }
    }
    if cleared.is_empty() {
        return Decision::unchanged(release);
    }
    // A completed download waiting to be filed would put the file back after the user deleted it.
    let (jobs, withdraw) = drop_transfers(&mut next, |transfer| cleared.contains(&transfer.track));
    Decision {
        release: next,
        jobs,
        withdraw,
        peer_signals: Vec::new(),
        history: vec![History::FiledFilesDeleted { positions: cleared }],
    }
}

fn check_discogs(release: &Release, incoming: DiscogsId) -> Result<(), Rejected> {
    match release.discogs {
        Some(linked) if linked != incoming => Err(Rejected::DiscogsMismatch {
            expected: linked,
            got: incoming,
        }),
        Some(_) | None => Ok(()),
    }
}

fn check_tracklist(fetched: &FetchedRelease) -> Result<(), Rejected> {
    check_positions(&fetched.tracks)
}

/// No blank position, no position twice. Read from a file list this can happen: two files whose names read as the
/// same track number.
fn check_positions<T: Positioned>(tracks: &[T]) -> Result<(), Rejected> {
    let mut seen = HashSet::new();
    for track in tracks {
        let position = track.position();
        if position.0.trim().is_empty() {
            return Err(Rejected::BlankPosition);
        }
        if !seen.insert(position) {
            return Err(Rejected::DuplicatePosition(position.clone()));
        }
    }
    Ok(())
}

/// What both a Discogs tracklist and a picked folder's file list have in common for the position check.
trait Positioned {
    fn position(&self) -> &Position;
}

impl Positioned for FetchedTrack {
    fn position(&self) -> &Position {
        &self.position
    }
}

/// A collection or wantlist page names the release. Until its tracklist arrives, every listing asks for it again:
/// the queue keeps one copy, and launch queues again the fetches that ran out of attempts.
fn list(release: &Release, listed: &ListedRelease) -> Result<Decision, Rejected> {
    check_discogs(release, listed.discogs)?;

    let mut next = release.clone();
    next.discogs = Some(listed.discogs);
    // List pages and release pages describe the same release slightly differently (cover sizes, for one). Once
    // fetched, the release page wins; a full sync refetches it, which is how Discogs edits arrive.
    if !release.tracklist_fetched {
        next.catalog.clone_from(&listed.catalog);
    }
    next.scope = release.scope.merge(listed.scope);
    if next.scope == listed.scope && listed.added_at.is_some() {
        // A collection can hold several copies of one release, each with its own date: the newest wins, so a sync
        // doesn't flip between them.
        let same_list = release.discogs.is_some() && release.scope == listed.scope;
        next.added_at = if same_list {
            release.added_at.max(listed.added_at)
        } else {
            listed.added_at
        };
    }

    let mut history = Vec::new();
    if release.discogs.is_none() || next.scope != release.scope {
        history.push(History::Listed { scope: next.scope });
    } else if next.catalog != release.catalog || next.added_at != release.added_at {
        history.push(History::CatalogChanged);
    }
    let jobs = if next.tracklist_fetched {
        Vec::new()
    } else {
        vec![JobPayload::FetchRelease {
            release: release.id,
            discogs: listed.discogs,
        }]
    };
    Ok(Decision {
        release: next,
        jobs,
        withdraw: Vec::new(),
        peer_signals: Vec::new(),
        history,
    })
}

/// What a new tracklist did to the release: the rows that came and went, and the work that follows.
struct MergedTracklist {
    added: Vec<Position>,
    removed: Vec<Position>,
    jobs: Vec<JobPayload>,
    withdraw: Vec<Withdraw>,
}

impl MergedTracklist {
    fn history(&self) -> History {
        History::TracklistFetched {
            added: self.added.clone(),
            removed: self.removed.clone(),
        }
    }
}

/// For each listed track, the row of the release that is the same song, if any: the one with its title, or else the one
/// at its position.
///
/// A title says more than a position, since two pressings may name their positions alike and order them differently. It
/// has to be unambiguous though. A repeated title ("Untitled") is matched in order when both lists have it as often, and
/// when there are more rows than places the ones with something to lose go first. With more places than rows, a row stays
/// at its position when the title is listed there, and any other match is a guess: `guess` allows it.
fn same_songs(release: &Release, incoming: &[FetchedTrack], guess: bool) -> Vec<Option<usize>> {
    let title_key = crate::search::normalize_for_match;
    let old = &release.tracks;
    let old_titles: Vec<String> = old.iter().map(|row| title_key(&row.title)).collect();
    let new_titles: Vec<String> = incoming.iter().map(|row| title_key(&row.title)).collect();
    let at_position = |index: usize| {
        old.iter()
            .position(|row| row.position == incoming[index].position)
    };

    let mut matched: Vec<Option<usize>> = vec![None; incoming.len()];
    let titles: HashSet<&String> = new_titles
        .iter()
        .filter(|title| !title.is_empty())
        .collect();
    for title in titles {
        let mut places: Vec<usize> = (0..incoming.len())
            .filter(|index| new_titles[*index] == *title)
            .collect();
        let mut rows: Vec<usize> = (0..old.len())
            .filter(|row| old_titles[*row] == *title)
            .collect();
        let stays = |index: usize| at_position(index).filter(|row| rows.contains(row));
        let staying: Vec<(usize, usize)> = places
            .iter()
            .filter_map(|index| Some((*index, stays(*index)?)))
            .collect();
        if rows.len() < places.len() || staying.len() == rows.len() {
            for (place, row) in staying {
                matched[place] = Some(row);
                places.retain(|index| *index != place);
                rows.retain(|index| *index != row);
            }
            if !guess {
                continue;
            }
        }
        rows.sort_by_key(|row| {
            let row = &old[*row];
            (
                !row.outcome.is_filed(),
                !release.is_claimed(&row.position),
                incoming.iter().all(|track| track.position != row.position),
            )
        });
        rows.truncate(places.len());
        rows.sort_unstable();
        for (place, row) in places.into_iter().zip(rows) {
            matched[place] = Some(row);
        }
    }
    // What is left by position alone is a title that was corrected, unless either title is in the other list.
    let listed = |titles: &[String], title: &String| !title.is_empty() && titles.contains(title);
    for index in 0..incoming.len() {
        if matched[index].is_none() && !listed(&old_titles, &new_titles[index]) {
            matched[index] = at_position(index).filter(|row| {
                !matched.contains(&Some(*row)) && !listed(&new_titles, &old_titles[*row])
            });
        }
    }
    matched
}

/// Puts `incoming` in place of the release's tracklist without losing what the user has: a row goes where its song is
/// listed now (`same_songs`), along with its file, its tick, its downloads and the sources found for it.
/// `keep_unlisted` also keeps the rows nothing matches when they are filed or downloading, under a position of their
/// own. Every other row goes, and its downloads are stopped.
fn merge_tracklist(
    next: &mut Release,
    incoming: &[FetchedTrack],
    keep_unlisted: bool,
) -> MergedTracklist {
    let matched = same_songs(next, incoming, !keep_unlisted);
    let old = std::mem::take(&mut next.tracks);

    // A song nobody could tell from its namesakes is a new row, but one the user had turned off stays off.
    let title_key = crate::search::normalize_for_match;
    let unwanted = |title: &str| {
        let mut unmatched = old
            .iter()
            .enumerate()
            .filter(|(index, row)| {
                !matched.contains(&Some(*index)) && title_key(&row.title) == title_key(title)
            })
            .peekable();
        unmatched.peek().is_some() && unmatched.all(|(_, row)| !row.wanted)
    };

    let mut moved: Vec<(Position, Position)> = Vec::new();
    for (track, row) in incoming.iter().zip(&matched) {
        let row = row.map_or_else(
            || Track {
                position: track.position.clone(),
                title: String::new(),
                duration: None,
                wanted: !unwanted(&track.title),
                outcome: TrackOutcome::Missing,
                query_memory: None,
                hunt: None,
                retry: None,
            },
            |index| old[index].clone(),
        );
        if row.position != track.position {
            moved.push((row.position.clone(), track.position.clone()));
        }
        next.tracks.push(Track {
            position: track.position.clone(),
            title: track.title.clone(),
            duration: track.duration,
            ..row
        });
    }

    let mut dropped: Vec<Position> = Vec::new();
    for (index, row) in old.iter().enumerate() {
        if matched.contains(&Some(index)) {
            continue;
        }
        if !keep_unlisted || !(row.outcome.is_filed() || next.is_claimed(&row.position)) {
            dropped.push(row.position.clone());
            continue;
        }
        let mut kept = row.clone();
        // Another song may have its position now. The name it takes instead is no other row's either.
        while next.track(&kept.position).is_some()
            || (kept.position != row.position
                && old.iter().any(|other| other.position == kept.position))
        {
            kept.position.0.push('+');
        }
        if kept.position != row.position {
            moved.push((row.position.clone(), kept.position.clone()));
        }
        next.tracks.push(kept);
    }

    let gone = |position: &Position| dropped.contains(position);
    let (mut jobs, mut withdraw) = drop_transfers(next, |transfer| gone(&transfer.track));
    for transfer in &mut next.transfers {
        let Some((_, to)) = moved.iter().find(|(from, _)| *from == transfer.track) else {
            continue;
        };
        transfer.track = to.clone();
        if transfer.state == TransferState::Completed && !transfer.remote_path.is_empty() {
            // The queued filing job names the old position.
            withdraw.push(Withdraw::FileTrack(transfer.id.clone()));
            jobs.push(JobPayload::FileTrack {
                release: next.id,
                transfer: transfer.id.clone(),
                position: to.clone(),
                remote_path: transfer.remote_path.clone(),
            });
        }
    }
    next.sources.retain_mut(|source| {
        if let FoundBy::TrackSearch(position) = &mut source.found_by {
            if gone(position) {
                return false;
            }
            if let Some((_, to)) = moved.iter().find(|(from, _)| from == position) {
                *position = to.clone();
            }
        }
        true
    });

    let missing_from = |rows: &[Track], other: &[Track]| {
        rows.iter()
            .filter(|row| other.iter().all(|track| track.position != row.position))
            .map(|row| row.position.clone())
            .collect()
    };
    MergedTracklist {
        added: missing_from(&next.tracks, &old),
        removed: missing_from(&old, &next.tracks),
        jobs,
        withdraw,
    }
}

/// Discogs is the source of truth for metadata and the tracklist. Intent and outcome of known tracks are kept;
/// a track Discogs dropped is removed unless it is filed or still transferring. On the first fetch every track is
/// new, so every track is wanted (P5).
fn fetch(
    release: &Release,
    fetched: &FetchedRelease,
    keep_unlisted: bool,
) -> Result<Decision, Rejected> {
    check_discogs(release, fetched.discogs)?;
    check_tracklist(fetched)?;

    let mut next = release.clone();
    next.discogs = Some(fetched.discogs);
    next.catalog.clone_from(&fetched.catalog);
    next.tracklist_fetched = true;

    let merged = merge_tracklist(&mut next, &fetched.tracks, keep_unlisted);

    let mut history = Vec::new();
    if !release.tracklist_fetched || next.tracks != release.tracks {
        history.push(merged.history());
    }
    if next.catalog != release.catalog {
        history.push(History::CatalogChanged);
    }
    Ok(Decision {
        release: next,
        jobs: merged.jobs,
        withdraw: merged.withdraw,
        peer_signals: Vec::new(),
        history,
    })
}

fn set_track_wanted(
    release: &Release,
    position: &Position,
    wanted: bool,
    ctx: &Context,
) -> Result<Decision, Rejected> {
    let Some(track) = release.track(position) else {
        return Err(Rejected::UnknownTrack(position.clone()));
    };
    if track.wanted == wanted {
        return Ok(Decision::unchanged(release));
    }

    let mut next = release.clone();
    for track in &mut next.tracks {
        if &track.position == position {
            track.wanted = wanted;
            // An unticked track is never searched, so it stops waiting too (P8).
            track.hunt = None;
            track.retry = None;
        }
    }

    if wanted {
        // Re-wanting a track is the start of wanting the release again; the hunt itself is a separate click.
        next.skipped_at = None;
    } else if next.tracks.iter().all(|track| !track.wanted) {
        // Unticking the last track is an explicit "I don't want this release": Skipped, not merely Never hunted.
        // Leave the hunt state alone: `end_hunt_when_nothing_is_missing` withdraws any queued searches and ends it.
        next.skipped_at = Some(ctx.now);
        next.hunt_paused_at = None;
    }

    let cancel = if wanted {
        None
    } else {
        stop_active(&mut next, |transfer| &transfer.track == position)
    };

    Ok(Decision {
        release: next,
        jobs: cancel.into_iter().collect(),
        withdraw: Vec::new(),
        peer_signals: Vec::new(),
        history: vec![History::TrackWantedChanged {
            position: position.clone(),
            wanted,
        }],
    })
}

/// Manual search picked a **peer's folder** (P6), with no catalog naming it. The folder's file names become the
/// tracklist, the folder becomes the release's only source, and the credit is read off the folder name. Nothing is
/// downloaded: the release is `NotHunted` until the user hunts or takes the source, exactly like a Discogs pick.
///
/// Linking Discogs afterwards goes through `manual_release`, which fills in the catalog and tracklist and keeps the
/// tracks already here (including anything filed, and the source).
fn picked_folder(
    release: &Release,
    picked: &PickedFolder,
    ctx: &Context,
) -> Result<Decision, Rejected> {
    let mut next = release.clone();
    if release.discogs.is_none() && release.tracks.is_empty() {
        next.scope = Scope::Other;
    }
    // A picked folder is a *release* the user chose: name it from the folder, since no catalog has.
    if picked.title.trim().is_empty() {
        return Err(Rejected::BlankPosition);
    }
    let title = picked.title.trim();
    if picked.artist.trim().is_empty() {
        title.clone_into(&mut next.catalog.title);
    } else {
        picked.artist.trim().clone_into(&mut next.catalog.artist);
        title.clone_into(&mut next.catalog.title);
    }
    // The format it was shared in, which is what the tags will be written from if no Discogs link ever comes (P10).
    if next.catalog.format.is_none()
        && let Some(first) = picked.source.files.first()
    {
        next.catalog.format = Some(first.extension.to_uppercase());
    }

    check_positions(&picked.tracks)?;
    let merged = merge_tracklist(&mut next, &picked.tracks, true);
    next.tracklist_fetched = true;

    // The picked folder is the release's source, so "Download" is one click away rather than a fresh hunt.
    let source = Source {
        found_by: FoundBy::ReleaseSearch,
        ..picked.source.clone()
    };
    if !next
        .sources
        .iter()
        .any(|held| held.peer == source.peer && held.directory == source.directory)
    {
        next.sources.push(source);
    }

    // Picking a folder is the user answering the search that just ran, so the release is now being pursued: that is
    // what lets a stalled file fail over to the folder's other files and lets the retry ladder run (P6: "same engine
    // as collection hunts"). No new search is queued — the picked folder *is* the answer — so the status is
    // `CandidatesFound` and the page offers Download, one click from here.
    let started_hunt = !next.is_hunting();
    if started_hunt {
        next.hunt = HuntState::Hunting { since: ctx.now };
    }

    let mut history = vec![merged.history()];
    if started_hunt {
        history.push(History::HuntStarted);
    }
    // A new release is `Release::empty`, which is already `Other`, so the scope test below would stay silent — but
    // the timeline still has to say where the release came from, and "found on Soulseek" is the first thing in it.
    if next.scope != release.scope || release.tracks.is_empty() {
        history.push(History::Listed { scope: next.scope });
    }
    Ok(Decision {
        release: next,
        jobs: merged.jobs,
        withdraw: merged.withdraw,
        peer_signals: Vec::new(),
        history,
    })
}

/// Manual search picked a release (P6): it becomes an "Other" release with every track wanted and fetched. Listing
/// it through `list` first means a release the library already holds is recognised rather than duplicated, which is
/// how "Not the release you meant?" can also re-pick an existing one (story 13.3).
fn manual_release(release: &Release, fetched: &FetchedRelease) -> Result<Decision, Rejected> {
    // A brand-new release arrives as `Release::empty`, which is the scope `Other`. Anything else is a re-pick: it
    // keeps the scope it already had (an owned release stays owned).
    let mut next = release.clone();
    if release.discogs.is_none() && release.tracks.is_empty() {
        next.scope = Scope::Other;
    }

    check_tracklist(fetched)?;
    let merged = merge_tracklist(&mut next, &fetched.tracks, true);

    let mut history = Vec::new();
    let catalog_changed =
        next.catalog != fetched.catalog || release.discogs != Some(fetched.discogs);
    next.discogs = Some(fetched.discogs);
    next.catalog.clone_from(&fetched.catalog);
    next.tracklist_fetched = true;
    if !release.tracklist_fetched || next.tracks != release.tracks {
        history.push(merged.history());
    }
    if catalog_changed {
        history.push(History::CatalogChanged);
    }
    // The scope line belongs in the timeline: a manual release says how it arrived.
    if next.scope != release.scope {
        history.push(History::Listed { scope: next.scope });
    }
    Ok(Decision {
        release: next,
        jobs: merged.jobs,
        withdraw: merged.withdraw,
        peer_signals: Vec::new(),
        history,
    })
}

/// Use a Discogs release only as metadata: its catalog, cover and the titles/durations of the tracks already here.
/// The release stays unlinked and its tracklist stays as the file made it, so a single downloaded track is not
/// turned into a reason to hunt the rest of an album.
fn discogs_metadata(release: &Release, fetched: &FetchedRelease) -> Decision {
    let mut next = release.clone();
    let mut renamed = false;
    let single_track = next.tracks.len() == 1 && fetched.tracks.len() == 1;
    for track in &mut next.tracks {
        let wanted = crate::search::normalize_for_match(&track.title);
        let matched = fetched
            .tracks
            .iter()
            .find(|candidate| crate::search::normalize_for_match(&candidate.title) == wanted)
            .or_else(|| {
                // A one-file pick often has a bare position ("01 Track") rather than the catalog's title; with a
                // single track on each side there is nothing else the match could mean.
                single_track.then(|| &fetched.tracks[0])
            });
        if let Some(matched) = matched {
            if track.title != matched.title {
                track.title.clone_from(&matched.title);
                renamed = true;
            }
            track.duration = matched.duration;
        }
    }
    let catalog_changed = next.catalog != fetched.catalog;
    next.catalog.clone_from(&fetched.catalog);
    // Deliberately not `next.discogs = Some(fetched.discogs)`: the file keeps its metadata, not an album link that
    // would let a later sync replace its tracklist.
    let history = if catalog_changed || renamed {
        vec![History::CatalogChanged]
    } else {
        Vec::new()
    };
    Decision {
        release: next,
        jobs: Vec::new(),
        withdraw: Vec::new(),
        peer_signals: Vec::new(),
        history,
    }
}

/// Never hunt this release: every track is unwanted, the hunt is withdrawn, and Auto will not pick it up.
fn skip_release(release: &Release, ctx: &Context) -> Decision {
    if release.skipped_at.is_some() {
        return Decision::unchanged(release);
    }
    let mut next = release.clone();
    next.skipped_at = Some(ctx.now);
    next.hunt_paused_at = None;
    next.download_requested_at = None;
    next.hunt = HuntState::NotHunted;
    for track in &mut next.tracks {
        track.wanted = false;
        track.hunt = None;
        track.retry = None;
    }
    let cancel = stop_active(&mut next, |_| true);
    Decision {
        release: next,
        jobs: cancel.into_iter().collect(),
        withdraw: all_searches(release),
        peer_signals: Vec::new(),
        history: vec![History::Skipped],
    }
}

/// "Let's hunt": unskip wants every track and starts a fresh hunt. It is the one action that means yes.
fn unskip_release(release: &Release, ctx: &Context) -> Result<Decision, Rejected> {
    if release.tracks.is_empty() {
        return Err(Rejected::NothingToHunt);
    }
    let mut next = release.clone();
    next.skipped_at = None;
    next.hunt_paused_at = None;
    next.hunt = HuntState::Hunting { since: ctx.now };
    for track in &mut next.tracks {
        track.wanted = true;
        track.hunt = None;
    }
    // A release whose every track is filed has nothing to search for.
    let missing = next.wanted_missing().next().is_some();
    let search = missing.then_some(JobPayload::ReleaseSearch {
        release: release.id,
    });
    Ok(Decision {
        release: next,
        jobs: search.into_iter().collect(),
        withdraw: Vec::new(),
        peer_signals: Vec::new(),
        history: vec![History::HuntStarted],
    })
}

/// The way back from a Skip made just now: only the ticks and the hunt return, never a download.
fn undo_skip(
    release: &Release,
    wanted: &[Position],
    hunting: bool,
    paused: bool,
    ctx: &Context,
) -> Result<Decision, Rejected> {
    if release.skipped_at.is_none() {
        return Err(Rejected::NotSkipped);
    }
    if let Some(unknown) = wanted.iter().find(|each| release.track(each).is_none()) {
        return Err(Rejected::UnknownTrack(unknown.clone()));
    }
    let mut next = release.clone();
    next.skipped_at = None;
    next.hunt_paused_at = paused.then_some(ctx.now);
    for track in &mut next.tracks {
        track.wanted = wanted.contains(&track.position);
    }
    let mut jobs = Vec::new();
    let mut history = vec![History::SkipUndone];
    if hunting && next.wanted_missing().next().is_some() {
        next.hunt = HuntState::Hunting { since: ctx.now };
        jobs.push(JobPayload::ReleaseSearch {
            release: release.id,
        });
        history.push(History::HuntStarted);
    }
    Ok(Decision {
        release: next,
        jobs,
        withdraw: Vec::new(),
        peer_signals: Vec::new(),
        history,
    })
}

fn hunt(release: &Release, ctx: &Context) -> Result<Decision, Rejected> {
    if release.is_hunting() {
        return Ok(Decision::unchanged(release));
    }

    let mut next = release.clone();
    // Not wanting a release is Skipped. Nothing ticked without a skip is nobody's choice, so the hunt wants it all.
    if next.skipped_at.is_none() && next.tracks.iter().all(|track| !track.wanted) {
        for track in &mut next.tracks {
            track.wanted = true;
        }
    }
    if next.wanted_missing().next().is_none() {
        return Err(Rejected::NothingToHunt);
    }
    next.hunt = HuntState::Hunting { since: ctx.now };
    next.hunt_paused_at = None;
    next.skipped_at = None;
    Ok(Decision {
        release: next,
        jobs: vec![JobPayload::ReleaseSearch {
            release: release.id,
        }],
        withdraw: Vec::new(),
        peer_signals: Vec::new(),
        history: vec![History::HuntStarted],
    })
}

#[cfg(test)]
#[path = "decide_tests.rs"]
mod tests;
