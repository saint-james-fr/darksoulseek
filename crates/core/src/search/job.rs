//! A release or track search on slskd: walk the query ladder, wait for the answers, report them through
//! `handle`, and leave nothing behind in slskd.

use std::time::Duration;

use domain::search::MatchRules;
use domain::{FinishedSearch, Input, ReleaseId, SearchTarget, plan_search, sources_from};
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
    // The answers are matched to the tracklist of now: a refresh during the search may have put another song at this
    // position.
    let Some(loaded) = app.read(move |conn| load_release(conn, release)).await? else {
        return Err(JobError::permanent(HandleError::UnknownRelease(release)));
    };
    let sources = sources_from(&loaded, &target, step, &answers, MatchRules::default());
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
    Ok(())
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
