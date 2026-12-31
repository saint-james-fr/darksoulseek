#![cfg_attr(
    not(any(debug_assertions, feature = "testing")),
    expect(
        unreachable_pub,
        reason = "pub so `dss_core::testing` can re-export it"
    )
)]

use std::sync::LazyLock;
use std::time::Duration;

use domain::{JobPayload, ReleaseId, Timestamp, Withdraw};
use rusqlite::{Connection, OptionalExtension, named_params};

use super::kinds::{SLOT_GROUPS, meta, withdrawn_key};
use super::{ClaimedJob, JobError, JobId, Origin};
use crate::store::{StoreError, text_column};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Claim {
    Job(ClaimedJob),
    /// Nothing may run now. `next_due` is when that can change without anyone enqueuing or finishing a job: the next
    /// wait to end, the next lease to expire, or the schedule window's next opening.
    Idle {
        next_due: Option<Timestamp>,
    },
}

text_column!(origin_to_sql, origin_from_sql, "jobs.origin", Origin {
    User => "user",
    Auto => "auto",
    Background => "background",
});

const fn priority(origin: Origin) -> i64 {
    match origin {
        Origin::User => 0,
        Origin::Auto => 1,
        Origin::Background => 2,
    }
}

/// Adds a job. The same work (same dedupe key) is kept once: a queued copy takes the better origin and the earlier
/// start, so what the user asks for is not held back by the copy automation queued before. The same or a lower origin
/// leaves its wait alone, except for the user, who can end one. Returns `None` when nothing changed.
pub fn enqueue(
    conn: &Connection,
    payload: &JobPayload,
    origin: Origin,
    run_after: Timestamp,
) -> Result<Option<JobId>, StoreError> {
    let meta = meta(payload);
    let encoded = serde_json::to_value(payload)?;
    let kind = encoded["kind"].as_str().unwrap_or_default().to_owned();
    let id = conn
        .query_row(
            "INSERT INTO jobs (kind, release_id, payload, origin, priority, slot_group, serial_key, dedupe_key,
                 state, run_after, max_attempts)
             VALUES (:kind, :release_id, :payload, :origin, :priority, :slot_group, :serial_key, :dedupe_key,
                 'queued', :run_after, :max_attempts)
             ON CONFLICT (dedupe_key) WHERE dedupe_key IS NOT NULL AND state <> 'failed' DO UPDATE
                 SET origin = excluded.origin, priority = excluded.priority,
                     run_after = min(run_after, excluded.run_after)
                 WHERE state = 'queued'
                   AND (excluded.priority < priority
                        OR (excluded.origin = 'user' AND excluded.run_after < run_after))
             RETURNING id",
            named_params! {
                ":kind": kind,
                ":release_id": payload.release().map(|release| release.0),
                ":payload": encoded.to_string(),
                ":origin": origin_to_sql(origin),
                ":priority": priority(origin),
                ":slot_group": meta.slot_group,
                ":serial_key": meta.serial_key,
                ":dedupe_key": meta.dedupe_key,
                ":run_after": run_after.0,
                ":max_attempts": meta.max_attempts,
            },
            |row| row.get(0),
        )
        .optional()?;
    Ok(id.map(JobId))
}

/// Transfers whose request job is queued or running. Their release already shows them `Requested`, but slskd has
/// not seen them yet: the transfer monitor must not count that as a transfer slskd forgot.
pub(crate) fn pending_request_transfers(
    conn: &Connection,
) -> Result<std::collections::HashSet<domain::Download>, StoreError> {
    let mut statement = conn.prepare_cached(
        "SELECT payload FROM jobs WHERE kind = 'request_transfers' AND state IN ('queued', 'running')",
    )?;
    let rows = statement.query_map([], |row| row.get::<_, String>(0))?;
    let mut pending = std::collections::HashSet::new();
    for payload in rows {
        let payload: JobPayload = serde_json::from_str(&payload?)?;
        if let JobPayload::RequestTransfers {
            transfer,
            peer,
            remote_path,
            ..
        } = payload
        {
            pending.insert(domain::Download {
                transfer,
                peer,
                remote_path,
            });
        }
    }
    Ok(pending)
}

/// Removes a queued copy of the job. A running copy finishes; `decide` ignores a result nobody waits for any more.
/// Returns whether a job was removed.
pub(crate) fn withdraw(conn: &Connection, work: &Withdraw) -> Result<bool, StoreError> {
    let removed = conn
        .prepare_cached("DELETE FROM jobs WHERE dedupe_key = ?1 AND state = 'queued'")?
        .execute([withdrawn_key(work)])?;
    Ok(removed > 0)
}

/// Running jobs whose lease ran out (the app crashed, or a runner stopped renewing) go back to the queue,
/// or fail once they have used every attempt. This is all of crash recovery.
pub fn requeue_expired(conn: &Connection, now: Timestamp) -> Result<usize, StoreError> {
    let changed = conn.execute(
        "UPDATE jobs
         SET state = CASE WHEN attempts >= max_attempts THEN 'failed' ELSE 'queued' END,
             last_error = CASE WHEN attempts >= max_attempts THEN 'lease expired on the last attempt'
                          ELSE last_error END,
             waits_for = CASE WHEN attempts < max_attempts THEN waits_for END,
             lease_until = NULL
         WHERE state = 'running' AND lease_until <= ?1",
        [now.0],
    )?;
    Ok(changed)
}

/// What may start now besides each job's own rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Gates {
    /// The automation window is open now (S11). User work ignores it.
    pub window_open: bool,
    /// slskd answers and is logged in to Soulseek: search and transfer jobs may start.
    pub engine_ready: bool,
}

impl Gates {
    pub const OPEN: Self = Self {
        window_open: true,
        engine_ready: true,
    };
}

/// The automation window as the store sees it: open or closed now, and when it next opens (so a closed window
/// makes the runner sleep to the opening instead of polling).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Window {
    pub open: bool,
    pub opens_at: Option<Timestamp>,
}

impl Window {
    /// No schedule: automation always runs.
    pub const ALWAYS_OPEN: Self = Self {
        open: true,
        opens_at: None,
    };

    pub const fn gates(self, engine_ready: bool) -> Gates {
        Gates {
            window_open: self.open,
            engine_ready,
        }
    }
}

static CLAIM: LazyLock<String> = LazyLock::new(|| {
    let slots = SLOT_GROUPS
        .iter()
        .map(|slot| {
            format!(
                "('{}', {}, {}, {})",
                slot.name,
                slot.limit,
                i32::from(slot.needs_engine),
                i32::from(slot.scheduled)
            )
        })
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        "WITH slots (slot_group, slot_limit, needs_engine, scheduled) AS (VALUES {slots})
         UPDATE jobs SET state = 'running', lease_until = :lease_until, attempts = attempts + 1,
             last_attempt_at = :now
         WHERE id = (
             SELECT j.id FROM jobs j JOIN slots s ON s.slot_group = j.slot_group
             WHERE j.state = 'queued'
               AND j.run_after <= :now
               AND (j.origin = 'user' OR s.scheduled = 0 OR :window_open)
               AND (s.needs_engine = 0 OR :engine_ready)
               AND (j.serial_key IS NULL OR NOT EXISTS (
                   SELECT 1 FROM jobs r WHERE r.state = 'running' AND r.serial_key = j.serial_key))
               AND (SELECT count(*) FROM jobs r WHERE r.state = 'running' AND r.slot_group = j.slot_group)
                   < s.slot_limit
             ORDER BY j.priority, j.run_after, j.id
             LIMIT 1)
         RETURNING id, payload, origin, attempts"
    )
});

/// Claims the next job that may run now. Every scheduling rule is a clause here: due, not blocked by a
/// running job with the same serial key, a free slot in its group, the schedule window for non-user work, a
/// ready engine for slskd work, then user before auto before background, oldest first.
pub fn claim(
    conn: &Connection,
    now: Timestamp,
    lease: Duration,
    gates: Gates,
    window: Window,
) -> Result<Claim, StoreError> {
    requeue_expired(conn, now)?;
    enqueue_unsearched_hunts(conn, now)?;
    let mut statement = conn.prepare_cached(&CLAIM)?;
    loop {
        let claimed = statement
            .query_row(
                named_params! {
                    ":now": now.0,
                    ":lease_until": now.plus(lease).0,
                    ":window_open": gates.window_open,
                    ":engine_ready": gates.engine_ready,
                },
                |row| {
                    Ok((
                        JobId(row.get(0)?),
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, i64>(3)?,
                    ))
                },
            )
            .optional()?;
        let Some((id, payload, origin, attempts)) = claimed else {
            return Ok(Claim::Idle {
                next_due: next_due(conn, now, window)?,
            });
        };
        let attempt = u32::try_from(attempts).map_err(|_| StoreError::Corrupt {
            column: "jobs.attempts",
            value: attempts.to_string(),
        })?;
        match serde_json::from_str::<JobPayload>(&payload) {
            Ok(payload) => {
                return Ok(Claim::Job(ClaimedJob {
                    id,
                    payload,
                    origin: origin_from_sql(&origin)?,
                    attempt,
                }));
            }
            Err(error) => fail(
                conn,
                id,
                attempt,
                &format!("unreadable payload: {error}"),
                now,
            )?,
        }
    }
}

/// Records how a claimed run ended: done jobs are deleted, retries are rescheduled until `max_attempts`.
/// Ignored when `attempt` is no longer the job's current run (its lease expired and it was claimed again).
pub fn finish(
    conn: &Connection,
    id: JobId,
    attempt: u32,
    outcome: Result<(), JobError>,
    now: Timestamp,
) -> Result<(), StoreError> {
    match outcome {
        Ok(()) => {
            conn.execute(
                "DELETE FROM jobs WHERE id = ?1 AND attempts = ?2 AND state = 'running'",
                (id.0, attempt),
            )?;
        }
        Err(
            error @ JobError::Retry {
                after,
                refund_attempt,
                ..
            },
        ) => {
            let refund = i64::from(refund_attempt);
            conn.execute(
                "UPDATE jobs
                 SET attempts = attempts - :refund,
                     state = CASE WHEN (attempts - :refund) >= max_attempts THEN 'failed' ELSE 'queued' END,
                     run_after = :run_after, lease_until = NULL, last_error = :reason,
                     last_attempt_at = :now, waits_for = :waits_for
                 WHERE id = :id AND attempts = :attempt AND state = 'running'",
                named_params! {
                    ":id": id.0,
                    ":attempt": attempt,
                    ":refund": refund,
                    ":run_after": now.plus(after).0,
                    ":reason": error.describe(),
                    ":waits_for": error.waits_for(),
                    ":now": now.0,
                },
            )?;
            after_failure(conn, id, now);
        }
        Err(error @ JobError::Permanent(_)) => fail(conn, id, attempt, &error.describe(), now)?,
    }
    Ok(())
}

/// Pushes the leases of runs still in progress forward, so a long job is never claimed a second time.
pub fn renew(
    conn: &Connection,
    runs: &[(JobId, u32)],
    lease_until: Timestamp,
) -> Result<(), StoreError> {
    let mut statement = conn.prepare_cached(
        "UPDATE jobs SET lease_until = ?3 WHERE id = ?1 AND attempts = ?2 AND state = 'running'",
    )?;
    for (id, attempt) in runs {
        statement.execute((id.0, attempt, lease_until.0))?;
    }
    Ok(())
}

/// Hands runs abandoned at shutdown back to the queue now instead of when their leases expire. The attempt
/// they used is given back: they were stopped, they didn't fail.
pub fn release(conn: &Connection, runs: &[(JobId, u32)]) -> Result<(), StoreError> {
    let mut statement = conn.prepare_cached(
        "UPDATE jobs SET state = 'queued', lease_until = NULL, attempts = attempts - 1
         WHERE id = ?1 AND attempts = ?2 AND state = 'running'",
    )?;
    for (id, attempt) in runs {
        statement.execute((id.0, attempt))?;
    }
    Ok(())
}

/// Deletes the failed jobs. History only: queued and running work is untouched, so a clean queue can be watched
/// from empty after a burst of old failures.
pub fn clear_failed(conn: &Connection) -> Result<u32, StoreError> {
    let removed = conn.execute("DELETE FROM jobs WHERE state = 'failed'", [])?;
    Ok(u32::try_from(removed).unwrap_or(u32::MAX))
}

fn fail(
    conn: &Connection,
    id: JobId,
    attempt: u32,
    reason: &str,
    now: Timestamp,
) -> Result<(), StoreError> {
    conn.execute(
        "UPDATE jobs SET state = 'failed', lease_until = NULL, last_error = ?3, last_attempt_at = ?4,
             waits_for = NULL
         WHERE id = ?1 AND attempts = ?2 AND state = 'running'",
        (id.0, attempt, reason, now.0),
    )?;
    after_failure(conn, id, now);
    Ok(())
}

/// Keeps the durable record and rotates the monitor. Neither may undo the fact that the job is failed, so a failure
/// here is logged rather than returned.
fn after_failure(conn: &Connection, id: JobId, now: Timestamp) {
    if let Err(error) = super::failures::record(conn, id, now) {
        tracing::warn!(%error, "could not keep a durable record of a failed job");
    }
    if let Err(error) = super::failures::prune(conn) {
        tracing::warn!(%error, "could not rotate the failed job monitor");
    }
}

/// A hunt that has never had a release search, and has no whole-folder source left, gets one. That is a manual
/// pick whose folder failed: per-track searches only rebuild a mix, while a release search finds another peer
/// holding the whole record. Excluded once any release-search job exists, so a failed search is not re-queued on
/// every claim.
fn enqueue_unsearched_hunts(conn: &Connection, now: Timestamp) -> Result<(), StoreError> {
    let unsearched = conn
        .prepare_cached(
            "SELECT r.id FROM releases r
             WHERE r.hunt = 'hunting'
               AND EXISTS (SELECT 1 FROM tracks t
                           WHERE t.release_id = r.id AND t.wanted = 1 AND t.outcome = 'missing')
               AND NOT EXISTS (SELECT 1 FROM jobs j
                           WHERE j.release_id = r.id AND j.kind = 'release_search')
               AND (
                   (r.last_search_at IS NULL
                    AND NOT EXISTS (SELECT 1 FROM sources s
                                WHERE s.release_id = r.id AND s.found_by = 'release_search'
                                  AND s.rejected_at IS NULL))
                   OR (r.download_requested_at IS NOT NULL
                       AND r.download_requested_at > COALESCE(r.last_search_at, 0)
                       AND NOT EXISTS (SELECT 1 FROM transfers t
                                   WHERE t.release_id = r.id
                                     AND t.state <> 'failed'))
               )",
        )?
        .query_map([], |row| row.get(0).map(ReleaseId))?
        .collect::<Result<Vec<_>, _>>()?;
    for release in unsearched {
        enqueue(
            conn,
            &JobPayload::ReleaseSearch { release },
            Origin::User,
            now,
        )?;
    }
    Ok(())
}

/// Built once: one arm per priority, so each walks `jobs_claimable` in order and stops at its first row. A `min` over
/// the whole queue would read every queued job (1.4 ms against 0.03 ms with 50k of them). Each arm is a subquery
/// because `ORDER BY … LIMIT` cannot attach to a `UNION ALL` arm directly. The track arm keeps `min`: no index orders
/// `tracks` by their schedule.
static NEXT_DUE: LazyLock<String> = LazyLock::new(|| {
    let unscheduled = SLOT_GROUPS
        .iter()
        .filter(|slot| !slot.scheduled)
        .map(|slot| format!("'{}'", slot.name))
        .collect::<Vec<_>>()
        .join(", ");
    let queued = [Origin::User, Origin::Auto, Origin::Background]
        .map(|origin| {
            format!(
                "SELECT at FROM (
                     SELECT run_after AS at FROM jobs
                     WHERE state = 'queued' AND priority = {} AND run_after > :now
                       AND (:window_open OR origin = 'user' OR slot_group IN ({unscheduled}))
                     ORDER BY run_after LIMIT 1)",
                priority(origin)
            )
        })
        .join(" UNION ALL ");
    format!(
        "SELECT min(at) FROM (
             {queued}
             UNION ALL
             SELECT at FROM (
                 SELECT lease_until AS at FROM jobs WHERE state = 'running'
                     ORDER BY lease_until LIMIT 1)
             UNION ALL
             SELECT min(COALESCE(t.retry_next_try_at, t.hunt_next_try_at)) AS at
                 FROM tracks t JOIN releases r ON r.id = t.release_id
                 WHERE :window_open AND t.wanted = 1 AND t.outcome = 'missing' AND r.hunt = 'hunting'
                   AND COALESCE(t.retry_next_try_at, t.hunt_next_try_at) > :now
             UNION ALL
             SELECT :opens_at AS at)"
    )
});

/// When something can start without anyone enqueuing or finishing a job: the earliest wait that ends, among the work
/// the window lets through, or the window's next opening.
fn next_due(
    conn: &Connection,
    now: Timestamp,
    window: Window,
) -> Result<Option<Timestamp>, StoreError> {
    let due: Option<i64> = conn.prepare_cached(&NEXT_DUE)?.query_row(
        named_params! {
            ":now": now.0,
            ":window_open": window.open,
            ":opens_at": window.opens_at.map(|at| at.0),
        },
        |row| row.get(0),
    )?;
    Ok(due.map(Timestamp))
}

#[cfg(test)]
mod tests {
    use rusqlite::named_params;

    use super::{CLAIM, NEXT_DUE};
    use crate::store::open_in_memory;

    /// The claim must be a seek on `jobs_claimable` and not a scan. Timed in a test, this either fails on a busy
    /// machine or passes on one with a lost index; read from the query plan, it says the same thing every run.
    #[test]
    fn claim_is_a_seek_on_the_claimable_index() {
        let conn = open_in_memory().unwrap();
        let sql = format!("EXPLAIN QUERY PLAN {}", &*CLAIM);
        let mut statement = conn.prepare(&sql).unwrap();
        let plan = statement
            .query_map(
                named_params! {
                    ":now": i64::MIN,
                    ":lease_until": i64::MIN,
                    ":window_open": 0,
                    ":engine_ready": 0,
                },
                |row| row.get::<_, String>(3),
            )
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap()
            .join("\n");

        assert!(
            plan.contains("jobs_claimable"),
            "the claim walks the claimable index; a plan without it is a scan of every job:\n{plan}"
        );
        // The regression this guards: `ORDER BY` cannot be served from the scan, so SQLite sorts the whole queue.
        assert!(
            !plan.contains("TEMP B-TREE"),
            "the claim orders from the index rather than sorting the queue:\n{plan}"
        );
    }

    /// Every idle claim asks this, so it must not read the whole queue either.
    #[test]
    fn next_due_reads_one_row_per_priority() {
        let conn = open_in_memory().unwrap();
        let sql = format!("EXPLAIN QUERY PLAN {}", &*NEXT_DUE);
        let mut statement = conn.prepare(&sql).unwrap();
        let plan = statement
            .query_map(
                named_params! { ":now": 0, ":window_open": 1, ":opens_at": 0 },
                |row| row.get::<_, String>(3),
            )
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap()
            .join("\n");

        let seeks = plan
            .matches("jobs_claimable (priority=? AND run_after>?)")
            .count();
        assert_eq!(seeks, 3, "{plan}");
        assert!(!plan.contains("TEMP B-TREE"), "{plan}");
    }
}
