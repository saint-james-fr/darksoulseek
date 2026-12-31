//! Working through a list of library files several at a time.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};

/// How many files a pass touches at once.
///
/// Every read and every tag write is a `stat` plus a header open on a network share, where one costs tens of
/// milliseconds. Reading the library one file at a time took ten minutes; writing tags serially reached two folders in
/// an hour. Unbounded fan-out is worse rather than better on the same share (the Node app measured 4 of 120 probes
/// blocked at 120 parallel stats against 0 for a small fixed limit), so the bound is small.
const FILE_CONCURRENCY: usize = 8;

/// Runs `work` on every file and returns the results in the order of `files`. A file that was not reached before
/// `stopped` said so has none. `on_progress` hears `(done, total)`.
pub(super) fn each_file<T: Sync, R: Send + Sync>(
    files: &[T],
    stopped: &(dyn Fn() -> bool + Sync),
    on_progress: &(dyn Fn(u32, u32) + Sync),
    work: impl Fn(&T) -> R + Sync,
) -> Vec<Option<R>> {
    let results: Vec<OnceLock<R>> = files.iter().map(|_| OnceLock::new()).collect();
    let next = AtomicUsize::new(0);
    let finished = AtomicUsize::new(0);
    let total = u32::try_from(files.len()).unwrap_or(u32::MAX);
    let run = || {
        while !stopped() {
            let index = next.fetch_add(1, Ordering::Relaxed);
            let (Some(file), Some(result)) = (files.get(index), results.get(index)) else {
                break;
            };
            let _first = result.set(work(file));
            let done = finished.fetch_add(1, Ordering::Relaxed) + 1;
            on_progress(u32::try_from(done).unwrap_or(u32::MAX), total);
        }
    };
    std::thread::scope(|scope| {
        for _ in 0..FILE_CONCURRENCY.min(files.len()) {
            scope.spawn(run);
        }
    });
    results.into_iter().map(OnceLock::into_inner).collect()
}
