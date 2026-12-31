//! One slskd search, start to settled answers. The hunts' jobs and the manual lookup both run through here, so what
//! slskd needs to be waited for is known in one place; they differ only in how long they may wait.

use std::time::Duration;

use domain::search::PeerAnswer;
use tracing::warn;

use crate::App;
use crate::jobs::JobError;
use crate::slskd::{SearchId, SearchProgress, SearchRequest, Slskd, SlskdError};

/// slskd stops listening past this many peers. 100 dropped answers for common album names.
const RESPONSE_LIMIT: u32 = 250;
const FILE_LIMIT: u32 = 10_000;
/// How often slskd is asked whether a search finished.
const POLL: Duration = Duration::from_secs(1);
/// After a stop, slskd ends the search a moment later; its answers are complete only then.
const STOP_SETTLE: Duration = Duration::from_secs(5);
/// A search is not judged quiet before it has had this long to be heard.
const WARMUP: Duration = Duration::from_secs(3);
/// No new answers for this long, and the search is answered as far as the network cares.
const QUIET: Duration = Duration::from_secs(4);
/// slskd marks a search complete a moment before it writes the responses; reading the count it just wrote is the
/// signal to wait for them instead of returning "nothing found".
const RESPONSE_GRACE: Duration = Duration::from_secs(2);
const SETTLE_POLL: Duration = Duration::from_millis(250);
/// A search slskd ended in error lost its Soulseek connection on the way.
const ERRORED_RETRY: Duration = Duration::from_mins(1);

/// How long a search may take.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Patience {
    /// slskd ends a search once no answer came for this long.
    pub idle_timeout: Duration,
    /// slskd queues a search for 5 to 15 s before its window starts and keeps it open a little past its idle timeout;
    /// past this the search is stopped and the answers it has are kept.
    pub deadline: Duration,
    /// Stop as soon as the answers stop growing: someone is waiting in front of the screen.
    pub stop_when_quiet: bool,
}

/// Why a search gave no answer list.
#[derive(Debug, thiserror::Error)]
pub enum SearchError {
    #[error(transparent)]
    Slskd(#[from] SlskdError),
    #[error("Soulseek could not finish the search ({0})")]
    Errored(String),
}

impl From<SearchError> for JobError {
    fn from(error: SearchError) -> Self {
        match error {
            SearchError::Slskd(error) => error.into_search_job_error(),
            SearchError::Errored(_) => Self::retry_refunding(ERRORED_RETRY, error),
        }
    }
}

/// What is known on each poll: the answers, for slskd versions that expose them before the search ends, and the
/// progress. On 0.26 the count is the only live number.
pub(crate) type OnPoll<'a> = &'a mut (dyn FnMut(&[PeerAnswer], &SearchProgress) + Send);

/// Runs the search and deletes it whatever happened: slskd keeps every finished search until asked, and keeps even
/// one it refused (logged out).
pub(crate) async fn run_one(
    app: &App,
    slskd: &impl Slskd,
    id: SearchId,
    words: &str,
    patience: Patience,
    on_poll: Option<OnPoll<'_>>,
) -> Result<Vec<PeerAnswer>, SearchError> {
    let request = SearchRequest {
        id: id.clone(),
        text: words.to_owned(),
        idle_timeout: patience.idle_timeout,
        response_limit: RESPONSE_LIMIT,
        file_limit: FILE_LIMIT,
    };
    let answers = match slskd.start_search(&request).await {
        Ok(()) => wait_for_answers(app, slskd, &id, patience, on_poll).await,
        Err(error) => Err(error.into()),
    };
    match slskd.delete_search(&id).await {
        Ok(()) | Err(SlskdError::NotFound { .. }) => {}
        Err(error) => warn!(search = %id, %error, "could not delete a finished search from slskd"),
    }
    answers
}

/// slskd has no answers to give while a search runs, so one that outlives its patience is stopped first.
async fn wait_for_answers(
    app: &App,
    slskd: &impl Slskd,
    id: &SearchId,
    patience: Patience,
    mut on_poll: Option<OnPoll<'_>>,
) -> Result<Vec<PeerAnswer>, SearchError> {
    let clock = app.clock();
    let started = clock.now();
    let deadline = started.plus(patience.deadline);
    let mut last_growth = started;
    let mut last_peers = 0;
    let progress = loop {
        let progress = slskd.search(id).await?;
        if progress.complete {
            break progress;
        }
        if progress.responses > last_peers {
            last_peers = progress.responses;
            last_growth = clock.now();
        }
        if let Some(report) = on_poll.as_deref_mut() {
            let answers = if progress.responses > 0 {
                // A partial read that fails is not a failed search: the next poll tries again, and the final responses
                // are the ones that matter.
                slskd.responses(id).await.unwrap_or_default()
            } else {
                Vec::new()
            };
            report(&answers, &progress);
        }
        let quiet = patience.stop_when_quiet
            && last_peers > 0
            && clock.now() >= started.plus(WARMUP)
            && clock.now() >= last_growth.plus(QUIET);
        if quiet || clock.now() >= deadline {
            slskd.stop_search(id).await?;
            break wait_until_complete(app, slskd, id).await?;
        }
        clock.sleep_until(clock.now().plus(POLL)).await;
    };
    if progress.state.contains("Errored") {
        return Err(SearchError::Errored(progress.state));
    }
    settled_answers(app, slskd, id, &progress).await
}

/// After a stop, slskd settles the search a moment later. Returns the last state it saw.
async fn wait_until_complete(
    app: &App,
    slskd: &impl Slskd,
    id: &SearchId,
) -> Result<SearchProgress, SlskdError> {
    let clock = app.clock();
    let settled_by = clock.now().plus(STOP_SETTLE);
    loop {
        let progress = slskd.search(id).await?;
        if progress.complete || clock.now() >= settled_by {
            return Ok(progress);
        }
        clock.sleep_until(clock.now().plus(POLL)).await;
    }
}

/// The answers, waiting out slskd's short gap between "complete" and the responses being written. A search that
/// really got no answers is returned at once.
async fn settled_answers(
    app: &App,
    slskd: &impl Slskd,
    id: &SearchId,
    progress: &SearchProgress,
) -> Result<Vec<PeerAnswer>, SearchError> {
    let clock = app.clock();
    let deadline = clock.now().plus(RESPONSE_GRACE);
    loop {
        let answers = slskd.responses(id).await?;
        if !answers.is_empty() || progress.responses == 0 || clock.now() >= deadline {
            return Ok(answers);
        }
        clock.sleep_until(clock.now().plus(SETTLE_POLL)).await;
    }
}
