//! The long-lived loops every posture runs: the job runner, the transfer monitor, the auto stages, and the
//! supervisor that owns them so a shell only has to cancel one token and wait once.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use dss_core::App;
use dss_core::auto_hunt::LiveAuto;
use dss_core::collection::Discogs;
use dss_core::jobs::{Origin, RunnerConfig};
use dss_core::library::StdLibraryFs;
use dss_core::slskd::Slskd;
use dss_core::transfer::{POLL_INTERVAL, tick as transfer_monitor_tick};
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;
use tracing::{error, warn};

/// How often the auto stages take a turn. Slower than the transfer monitor: it only enqueues, and a pass that finds
/// nothing to do costs one read.
const AUTO_INTERVAL: std::time::Duration = std::time::Duration::from_secs(30);

/// One background task. Boxed so a shell can hand a mixed list to [`supervise`].
pub type Task = Pin<Box<dyn Future<Output = ()> + Send + 'static>>;

/// Runs every task until each one returns, which on shutdown means after `cancel` fired.
///
/// One that ends before that, by returning or by a panic, is logged and does not take the others down, but the app is
/// now missing a part it cannot work without: `died` fires, so a shell that something restarts can stop.
pub async fn supervise(tasks: Vec<Task>, cancel: CancellationToken, died: CancellationToken) {
    let mut set = JoinSet::new();
    for task in tasks {
        set.spawn(task);
    }
    while let Some(done) = set.join_next().await {
        if let Err(failure) = &done {
            error!(%failure, "a background task stopped");
        }
        if !cancel.is_cancelled() {
            error!("a background task ended while the app was running");
            died.cancel();
        }
    }
}

/// Waits for the shell's preparation (onboarding, import), then runs jobs until shutdown. The launch work (the sync, old
/// timelines to shrink) goes on beside them: a large library takes seconds, and a click must not wait for that.
///
/// `prepare` returns whether it just onboarded: onboarding already queued the full sync, so an incremental one on
/// top would only repeat it.
pub async fn run_jobs<D, S>(
    app: App,
    executor: Arc<dss_core::Executor<D, S>>,
    cancel: CancellationToken,
    prepare: impl Future<Output = bool> + Send,
) where
    D: Discogs,
    S: Slskd,
{
    let just_onboarded = prepare.await;
    let launch = async {
        if !just_onboarded && let Err(failure) = app.on_launch().await {
            error!(%failure, "the launch work failed");
        }
    };
    let runner = app.runner(executor, RunnerConfig::default());
    let (_, ran) = tokio::join!(
        cancel.run_until_cancelled(launch),
        runner.run(cancel.clone())
    );
    if let Err(failure) = ran {
        error!(%failure, "the job runner stopped");
    }
}

/// Polls the engine for transfer progress at a steady interval. Each tick is one whole wave: the monitor reads every
/// active transfer and settles what moved.
pub async fn run_transfer_monitor<S: Slskd>(app: App, slskd: Arc<S>, cancel: CancellationToken) {
    let mut interval = tokio::time::interval(POLL_INTERVAL);
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tokio::select! {
            () = cancel.cancelled() => return,
            _ = interval.tick() => {
                if let Err(failure) = transfer_monitor_tick(&app, &*slskd, Origin::Background).await {
                    warn!(%failure, "transfer monitor tick failed");
                }
            }
        }
    }
}

/// The auto stages' turn: a pass at a steady interval, which reads the stages, the window and the disk each time.
/// Nothing here reaches slskd directly; a pass only enqueues jobs, and the schedule window gates those in the claim.
pub async fn run_auto(app: App, cancel: CancellationToken) {
    let mut interval = tokio::time::interval(AUTO_INTERVAL);
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tokio::select! {
            () = cancel.cancelled() => return,
            _ = interval.tick() => {
                let facts = match LiveAuto::read(&app, Arc::new(StdLibraryFs)).await {
                    Ok(facts) => facts,
                    Err(failure) => {
                        warn!(%failure, "reading settings for the auto stages failed");
                        continue;
                    }
                };
                if let Err(failure) = app.auto_pass(&facts).await {
                    warn!(%failure, "an auto pass failed");
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dss_core::testing::with_connection;
    use dss_testkit::{FakeDiscogs, World, release};
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[tokio::test]
    async fn supervise_waits_for_every_task_after_the_cancel() {
        let cancel = CancellationToken::new();
        let done = Arc::new(AtomicUsize::new(0));
        let task = |token: CancellationToken, done: Arc<AtomicUsize>| -> Task {
            Box::pin(async move {
                token.cancelled().await;
                done.fetch_add(1, Ordering::SeqCst);
            })
        };
        let tasks = vec![
            task(cancel.clone(), Arc::clone(&done)),
            task(cancel.clone(), Arc::clone(&done)),
        ];

        let died = CancellationToken::new();
        let supervisor = tokio::spawn(supervise(tasks, cancel.clone(), died.clone()));
        cancel.cancel();
        supervisor.await.expect("the supervisor joins cleanly");

        assert_eq!(
            done.load(Ordering::SeqCst),
            2,
            "both tasks finished before it returned"
        );
        assert!(!died.is_cancelled(), "a shutdown is not a death");
    }

    #[tokio::test]
    async fn a_task_that_ends_early_is_reported_and_leaves_the_others_running() {
        for early in [
            Box::pin(async {}) as Task,
            Box::pin(async { std::iter::empty::<()>().next().expect("a bug") }) as Task,
        ] {
            let cancel = CancellationToken::new();
            let died = CancellationToken::new();
            let steady = cancel.clone();
            let tasks: Vec<Task> = vec![early, Box::pin(async move { steady.cancelled().await })];

            let supervisor = tokio::spawn(supervise(tasks, cancel.clone(), died.clone()));
            died.cancelled().await;

            assert!(!supervisor.is_finished(), "the other task still runs");
            cancel.cancel();
            supervisor.await.expect("the supervisor joins cleanly");
        }
    }

    /// The first launch after an upgrade can have thousands of old timelines to shrink. A click does not wait for them.
    #[test]
    fn a_job_runs_while_old_timelines_are_still_being_compacted() {
        const RELEASES: u32 = 400;
        const LEFT: &str =
            "SELECT count(*) FROM (SELECT 1 FROM release_history WHERE entry LIKE '%\"searched\"%'
            GROUP BY release_id HAVING count(*) > 1)";
        let mut w = World::new();
        let id = w.sync(&release(1001, "Broadcast - Tender Buttons", &["1"]));
        let old = w.now().0 - 150 * 24 * 60 * 60 * 1_000;
        w.block_on(with_connection(w.app(), move |conn| {
            for n in 1..=RELEASES {
                conn.execute(
                    "INSERT INTO releases (discogs_id, artist, title, genres, styles, scope, tracklist_fetched, hunt,
                        track_count, wanted_count, filed_count, wanted_missing_count, active_transfer_count,
                        source_count, status)
                     VALUES (90000 + ?1, 'Artist', 'Title', '[]', '[]', 'collection', 1, 'not_hunted', 0, 0, 0, 0, 0,
                        0, 'not_hunted')",
                    [n],
                )
                .expect("a release");
                conn.execute(
                    "INSERT INTO release_history (release_id, at, entry)
                     SELECT (SELECT max(id) FROM releases), ?1 + value,
                        '{\"kind\":\"searched\",\"track\":null,\"query\":\"q\",\"found\":1,\"hidden\":0}'
                     FROM json_each('[1, 2]')",
                    [old],
                )
                .expect("its old searches");
            }
        }));
        w.user().hunt(id).expect("the click");
        let left = || async {
            with_connection(w.app(), |conn| {
                conn.query_row(LEFT, [], |row| row.get::<_, u32>(0))
            })
            .await
            .expect("the backlog")
        };
        w.block_on(async {
            assert_eq!(left().await, RELEASES, "arranged");
        });
        let executor = Arc::new(dss_core::Executor::new(
            w.app().clone(),
            Arc::new(FakeDiscogs::default()),
            w.shared_slskd(),
        ));

        let cancel = CancellationToken::new();
        let still_to_do = w.block_on(async {
            let click_is_served = async {
                while w.slskd().requests().is_empty() {
                    tokio::task::yield_now().await;
                }
                let still_to_do = left().await;
                cancel.cancel();
                still_to_do
            };
            let loops = run_jobs(w.app().clone(), executor, cancel.clone(), async { false });
            tokio::join!(loops, click_is_served).1
        });

        assert!(still_to_do > 0, "the click waited for {RELEASES} timelines");
        let after_quitting = w.block_on(left());
        assert!(after_quitting > 0, "quitting waited for the rest of them");
    }
}
