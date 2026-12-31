//! P6's manual search, the I/O half: ask slskd the user's words, wait for the answers, and hand them to
//! `domain::lookup` to be judged. Nothing is written: no release exists until a suggestion is picked.
//!
//! This deliberately does not run as a job. A job is queued behind the hunts, and the user typing in the search box is
//! waiting in front of the screen; a lookup therefore takes a search slot of its own. The alternative — enqueueing it —
//! would make a manual search appear behind forty queued hunts, which is not what "ask Soulseek now" means.
//!
//! Two facts about slskd 0.26 shape the wait:
//!
//! - **Its responses are only readable once the search finishes.** The search accumulates them in memory and writes
//!   them to its record at completion, so the list cannot be painted file by file even though the command polls. The
//!   one live number is the peer count, which the page shows while it waits.
//! - **The search window is longer than most searches need.** A popular record has its answers within seconds, but
//!   the window stays open for the full timeout. A search whose answer count has stopped growing is therefore stopped
//!   early: the page gets its results in a few seconds instead of fifteen, and rare searches still get the full window.

use std::time::Duration;

use domain::lookup::{CatalogLink, Lookup, LookupMode, ManualQuery, lookup};
use domain::search::{MatchRules, PeerAnswer, RankRules};

use crate::App;
use crate::search::{Patience, SearchError, run_one};
use crate::settings::read_ranking;
use crate::slskd::{SearchId, SearchProgress, Slskd};

/// The user is waiting, so a search is stopped as soon as its answers stop growing.
const PATIENCE: Patience = Patience {
    idle_timeout: Duration::from_secs(15),
    deadline: Duration::from_secs(45),
    stop_when_quiet: true,
};
/// A retry gets a shorter window: the user already waited a full search window for the first attempt.
const RETRY: Patience = Patience {
    idle_timeout: Duration::from_secs(8),
    ..PATIENCE
};

/// What the peers have said so far, independent of whether the answers themselves are readable yet.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LookupTally {
    pub peers: u32,
    pub files: u32,
}

impl LookupTally {
    fn of(progress: &SearchProgress) -> Self {
        Self {
            peers: progress.responses,
            files: progress.files,
        }
    }

    fn of_answers(answers: &[PeerAnswer]) -> Self {
        Self {
            peers: u32::try_from(answers.len()).unwrap_or(u32::MAX),
            files: u32::try_from(
                answers
                    .iter()
                    .map(|answer| answer.files.len())
                    .sum::<usize>(),
            )
            .unwrap_or(u32::MAX),
        }
    }
}

/// The answers judged by the user's words, with the query actually sent kept for the page.
fn judged(
    query: &ManualQuery,
    mode: LookupMode,
    answers: &[PeerAnswer],
    rules: RankRules,
    catalog: Option<&CatalogLink>,
    sent: &str,
) -> Lookup {
    let mut found = lookup(
        &query.typed,
        mode,
        answers,
        rules,
        MatchRules::default(),
        catalog,
    );
    found.query = domain::lookup::lookup_query(sent).unwrap_or_default();
    found.retried = sent != query.words;
    found
}

/// Why a lookup could not run.
#[derive(Debug, thiserror::Error)]
pub enum LookupError {
    #[error("Soulseek is not ready: {0}")]
    Engine(String),
    #[error("Soulseek could not search: {0}")]
    Search(#[from] SearchError),
    #[error(transparent)]
    Store(#[from] crate::store::StoreError),
}

impl App {
    /// The user's words against Soulseek, judged and ranked. Nothing is stored.
    pub async fn lookup(
        &self,
        slskd: &impl Slskd,
        query: &ManualQuery,
        mode: LookupMode,
        catalog: Option<&CatalogLink>,
    ) -> Result<Lookup, LookupError> {
        self.lookup_with(slskd, query, mode, catalog, |_, _| {})
            .await
    }

    /// The same, reporting on every poll: the peer count always, and the judged answers when slskd exposes them
    /// before the search ends. The callback runs on the command's task, so it must not await or block.
    pub async fn lookup_with<F>(
        &self,
        slskd: &impl Slskd,
        query: &ManualQuery,
        mode: LookupMode,
        catalog: Option<&CatalogLink>,
        mut on_partial: F,
    ) -> Result<Lookup, LookupError>
    where
        F: FnMut(&Lookup, LookupTally) + Send,
    {
        let rules: RankRules = self.read(read_ranking).await?;
        if !self.engine_state().is_ready() {
            return Err(LookupError::Engine(self.engine_state().line().detail));
        }
        let words = query.words.trim();
        let mut report = |answers: &[PeerAnswer], progress: &SearchProgress| {
            on_partial(
                &judged(query, mode, answers, rules, catalog, &query.words),
                LookupTally::of(progress),
            );
        };
        let first = run_one(
            self,
            slskd,
            SearchId::fresh(),
            words,
            PATIENCE,
            Some(&mut report),
        )
        .await?;
        let mut answered = !first.is_empty();
        let mut found = judged(query, mode, &first, rules, catalog, &query.words);
        on_partial(&found, LookupTally::of_answers(&first));
        // Answers nobody can use are no better than silence: the words were too narrow either way. The blocked-phrase
        // variants are only for silence.
        let broader = query.broader.iter().map(|words| (words, false));
        let blocked = query.blocked.iter().map(|words| (words, true));
        for (words, only_if_silent) in broader.chain(blocked) {
            if !found.suggestions.is_empty() || (only_if_silent && answered) {
                break;
            }
            let answers =
                run_one(self, slskd, SearchId::fresh(), words.trim(), RETRY, None).await?;
            let next = judged(query, mode, &answers, rules, catalog, words);
            // With nothing to offer, the page reports the first search that was answered at all.
            if !next.suggestions.is_empty() || !answered {
                found = next;
            }
            answered |= !answers.is_empty();
        }
        Ok(found)
    }
}
