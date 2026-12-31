//! A release or track search on slskd: walk the query ladder, wait for the answers, report them through
//! `handle`, and leave nothing behind in slskd.

use std::time::Duration;

use domain::search::MatchRules;
use domain::{FinishedSearch, Input, Position, ReleaseId, SearchTarget, plan_search, sources_from};
use rusqlite::OptionalExtension;
use tracing::warn;

use crate::App;
use crate::jobs::{ClaimedJob, JobError};
use crate::release::HandleError;
use crate::release::store::load_release;
use crate::slskd::{SearchId, Slskd, SlskdError};

use super::run::{Patience, run_one};

/// Nobody is waiting in front of a hunt, so it hears the whole window out.
const PATIENCE: Patience = Patience {
    idle_timeout: Duration::from_secs(15),
    deadline: Duration::from_secs(40),
    stop_when_quiet: false,
};

/// The query ladder for one release or track. Later queries are tried only when no peer answered at all: a
/// long credit line narrows the peers, while answers that don't match say the release isn't shared.
pub(crate) async fn run_search(
    app: &App,
    slskd: &impl Slskd,
    job: &ClaimedJob,
    release: ReleaseId,
    target: SearchTarget,
) -> Result<(), JobError> {
    let Some(loaded) = app.read(move |conn| load_release(conn, release)).await? else {
        return Err(JobError::permanent(HandleError::UnknownRelease(release)));
    };
    let Some(plan) = plan_search(&loaded, &target) else {
        return Ok(());
    };
    clean_up_earlier_attempts(slskd, job, plan.rungs.len()).await;

    let mut found = None;
    for (rung, step) in plan.rungs.iter().enumerate() {
        let id = SearchId::new(job.id, job.attempt, rung_number(rung));
        let answers = run_one(app, slskd, id, &step.query, PATIENCE, None).await?;
        let last = rung + 1 == plan.rungs.len();
        if !answers.is_empty() || last {
            found = Some((step, answers));
            break;
        }
    }
    let Some((step, answers)) = found else {
        return Ok(());
    };
    let sources = sources_from(&loaded, &target, step, &answers, MatchRules::default());
    let retried_track = match &target {
        SearchTarget::Track(position) => Some(position.clone()),
        SearchTarget::Release => None,
    };
    let finished = FinishedSearch {
        target,
        query: step.query.clone(),
        typed: step.typed,
        sources,
    };
    app.handle(
        release,
        Input::SearchFinished(Box::new(finished)),
        job.origin,
    )
    .await?;
    // 10.4: a track whose retry budget the caller just spent gets one fresh release search, above the floor.
    if let Some(position) = retried_track
        && retries_were_spent(app, release, &position).await?
    {
        app.handle(release, Input::RetriesExhausted { position }, job.origin)
            .await?;
    }
    Ok(())
}

/// Whether this run was the last automatic retry the track had: the caller has already advanced the budget, so
/// the wait is gone and the attempts reached the cap.
async fn retries_were_spent(
    app: &App,
    release: ReleaseId,
    position: &Position,
) -> Result<bool, JobError> {
    let position = position.clone();
    let spent = app
        .read(move |conn| {
            let row: Option<(i64, Option<i64>)> = conn
                .query_row(
                    "SELECT retry_attempts, retry_next_try_at FROM tracks
                     WHERE release_id = ?1 AND position = ?2",
                    (release.0, position.0),
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()?;
            Ok(row.is_some_and(|(attempts, next)| {
                next.is_none()
                    && u32::try_from(attempts).unwrap_or(0) >= domain::TrackRetry::MAX_ATTEMPTS
            }))
        })
        .await?;
    Ok(spent)
}

/// A run that ended without cleaning up (a crash, an expired lease) left its searches in slskd under the ids of
/// its attempt. Best effort: nothing depends on them being gone.
async fn clean_up_earlier_attempts(slskd: &impl Slskd, job: &ClaimedJob, rungs: usize) {
    for attempt in 1..=job.attempt {
        for rung in 0..rungs {
            let id = SearchId::new(job.id, attempt, rung_number(rung));
            match slskd.delete_search(&id).await {
                Ok(()) | Err(SlskdError::NotFound { .. }) => {}
                Err(error) => warn!(search = %id, %error, "could not delete an earlier search"),
            }
        }
    }
}

fn rung_number(rung: usize) -> u16 {
    u16::try_from(rung).unwrap_or(u16::MAX)
}
