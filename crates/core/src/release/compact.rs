//! S6's stored form: after 90 days, a run of same-kind attempts becomes one row, so a release's timeline stays
//! readable and bounded. The rule is the domain's (`domain::timeline`); this module only rewrites rows.
//!
//! Up to 2.5 a pass also deleted attempts that no summary stood for. Those rows are gone and the summaries written then
//! count too few; nothing left in the store says by how much, so they are kept as they are.

use domain::timeline::{FULL_DETAIL_MS, Summary, TimelineRow, timeline};
use domain::{History, ReleaseId, Timestamp};
use rusqlite::{Connection, TransactionBehavior, params};

use super::summary::history;
use crate::store::StoreError;

/// What one compaction pass did, for the caller to log or count.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Compacted {
    /// Attempt rows a summary now stands in for.
    pub removed: u32,
    /// Summary rows written.
    pub summaries: u32,
}

/// Compacts one release's timeline as of `now`, whole or not at all. Idempotent: a timeline already compacted produces
/// no summaries.
pub fn compact_release(
    conn: &mut Connection,
    release: ReleaseId,
    now: Timestamp,
) -> Result<Compacted, StoreError> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let mut result = Compacted::default();
    for (rows, summary) in old_runs(&tx, release, now)? {
        replace_run(&tx, &rows, summary)?;
        result.removed = result
            .removed
            .saturating_add(u32::try_from(rows.len()).unwrap_or(u32::MAX));
        result.summaries = result.summaries.saturating_add(1);
    }
    tx.commit()?;
    Ok(result)
}

/// Every release with a run left to compact. One whose timeline cannot be read is logged and passed over, so it does
/// not keep the others from their turn.
pub fn compactable_releases(
    conn: &Connection,
    now: Timestamp,
) -> Result<Vec<ReleaseId>, StoreError> {
    let cutoff = now.0.saturating_sub(FULL_DETAIL_MS);
    let mut ids = conn
        .prepare_cached(
            "SELECT release_id FROM release_history WHERE at < ?1 GROUP BY release_id HAVING count(*) > 1",
        )?
        .query_map([cutoff], |row| row.get(0).map(ReleaseId))?
        .collect::<Result<Vec<_>, _>>()?;
    ids.retain(|id| match old_runs(conn, *id, now) {
        Ok(runs) => !runs.is_empty(),
        Err(error) => {
            tracing::warn!(%error, release = id.0, "could not read a timeline to compact it");
            false
        }
    });
    Ok(ids)
}

/// The runs to replace, each with the ids of its rows, newest first. A run of one stays as it is: its summary would
/// take as much room and say less.
fn old_runs(
    conn: &Connection,
    release: ReleaseId,
    now: Timestamp,
) -> Result<Vec<(Vec<i64>, Summary)>, StoreError> {
    let (ids, entries): (Vec<i64>, Vec<(Timestamp, History)>) = history(conn, release)?
        .into_iter()
        .map(|row| (row.id, (row.at, row.entry)))
        .unzip();
    // `timeline` answers newest first and leaves nothing out, so walking the ids backwards beside it says exactly which
    // rows each summary stands for.
    let mut ids = ids.into_iter().rev();
    let mut runs = Vec::new();
    for row in timeline(&entries, now) {
        match row {
            TimelineRow::Entry { .. } => drop(ids.next()),
            TimelineRow::Compacted { summary, .. } => {
                let rows: Vec<i64> = ids.by_ref().take(summary.count as usize).collect();
                if rows.len() > 1 {
                    runs.push((rows, summary));
                }
            }
        }
    }
    Ok(runs)
}

/// The run's newest row becomes the summary, so it keeps its place among rows of the same instant; the others go.
fn replace_run(conn: &Connection, rows: &[i64], summary: Summary) -> Result<(), StoreError> {
    let Some((newest, older)) = rows.split_first() else {
        return Ok(());
    };
    let entry = History::Compacted {
        attempts: summary.count,
        line: summary.line,
    };
    conn.prepare_cached("UPDATE release_history SET entry = ?2 WHERE id = ?1")?
        .execute(params![newest, serde_json::to_string(&entry)?])?;
    let mut delete = conn.prepare_cached("DELETE FROM release_history WHERE id = ?1")?;
    for id in older {
        delete.execute([id])?;
    }
    Ok(())
}
