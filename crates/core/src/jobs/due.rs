//! What the store says is due and no job covers yet. Each claim turns it into work through `decide`.
//!
//! Searches whose wait ended: the hunt loop (P8) and the retry ladder (10.2). The wait lives on the track row, so it
//! survives a restart, and each claim turns the due ones into jobs. Only `decide` moves a wait, in the transaction
//! that queues its search.

use domain::{FailureReason, Input, Position, ReleaseId, Timestamp, TransferId, TransferState};
use rusqlite::{Connection, named_params};
use tracing::warn;

use super::Origin;
use crate::app::Announcer;
use crate::clock::Clock;
use crate::release::handle_on_writer;
use crate::store::StoreError;

/// Each due search is a transaction of its own, and a claim holds the writer. After a long sleep a whole library can
/// be due at once; the next claims take the rest.
const PER_CLAIM: u32 = 32;

struct Due {
    release: ReleaseId,
    position: Position,
    origin: Origin,
}

pub(super) fn queue_due_searches(
    conn: &mut Connection,
    clock: &dyn Clock,
    announcer: &Announcer,
) -> Result<(), StoreError> {
    for due in due_searches(conn, clock.now())? {
        let input = Input::SearchDue {
            position: due.position,
        };
        // One unreadable release must not stop every other job from being claimed.
        if let Err(error) = handle_on_writer(conn, clock, announcer, due.release, input, due.origin)
        {
            warn!(%error, release = due.release.0, "could not queue a due search");
        }
    }
    Ok(())
}

/// Retries first. A track whose search is still queued or running is left alone: it would spend a try on a job the
/// queue already has. So is a track whose file is on its way or waits to be filed: its wait goes on once that failed.
fn due_searches(conn: &Connection, now: Timestamp) -> Result<Vec<Due>, StoreError> {
    let due = conn
        .prepare_cached(
            "SELECT t.release_id, t.position, t.retry_next_try_at IS NOT NULL AS retrying
             FROM tracks t JOIN releases r ON r.id = t.release_id
             WHERE t.wanted = 1 AND t.outcome = 'missing' AND r.hunt = 'hunting'
               AND COALESCE(t.retry_next_try_at, t.hunt_next_try_at) <= :now
               AND NOT EXISTS (
                   SELECT 1 FROM jobs j
                   WHERE j.dedupe_key = 'track-search:' || t.release_id || ':' || t.position
                     AND j.state <> 'failed')
               AND NOT EXISTS (
                   SELECT 1 FROM transfers x
                   WHERE x.release_id = t.release_id AND x.position = t.position AND x.state <> 'failed')
             ORDER BY retrying DESC, COALESCE(t.retry_next_try_at, t.hunt_next_try_at)
             LIMIT :limit",
        )?
        .query_map(
            named_params! { ":now": now.0, ":limit": PER_CLAIM },
            |row| {
                Ok(Due {
                    release: ReleaseId(row.get(0)?),
                    position: Position(row.get(1)?),
                    origin: if row.get(2)? {
                        Origin::Auto
                    } else {
                        Origin::Background
                    },
                })
            },
        )?
        .collect::<Result<_, _>>()?;
    Ok(due)
}

/// A finished download holds its track until it is filed. When its filing job is gone for good, nothing would ever let
/// go of the track: the transfer fails here, which shows it in Needs you and lets the user download it again.
pub(super) fn fail_abandoned_filings(
    conn: &mut Connection,
    clock: &dyn Clock,
    announcer: &Announcer,
) -> Result<(), StoreError> {
    for (release, transfer) in abandoned_filings(conn)? {
        let input = Input::TransferObserved {
            transfer,
            state: TransferState::Failed(FailureReason::LibraryWrite),
        };
        if let Err(error) =
            handle_on_writer(conn, clock, announcer, release, input, Origin::Background)
        {
            warn!(%error, release = release.0, "could not fail an abandoned filing");
        }
    }
    Ok(())
}

fn abandoned_filings(conn: &Connection) -> Result<Vec<(ReleaseId, TransferId)>, StoreError> {
    let abandoned = conn
        .prepare_cached(
            "SELECT t.release_id, t.id FROM transfers t
             WHERE t.state = 'completed'
               AND NOT EXISTS (
                   SELECT 1 FROM jobs j
                   WHERE j.dedupe_key = 'file-track:' || t.id AND j.state <> 'failed')",
        )?
        .query_map([], |row| {
            Ok((ReleaseId(row.get(0)?), TransferId(row.get(1)?)))
        })?
        .collect::<Result<_, _>>()?;
    Ok(abandoned)
}
