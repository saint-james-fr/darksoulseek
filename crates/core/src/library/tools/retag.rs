use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use rusqlite::Connection;

use super::{FiledTrack, catalog_of};
use crate::library::report::{FILE_CONCURRENCY, tag_change, tag_snapshot};
use crate::library::{FileLocks, TagWriter, patch_for_track};
use crate::store::StoreError;

/// What a retag pass did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Retagged {
    pub tagged: u32,
    /// Files that already said exactly what the patch wants, so nothing was written.
    pub unchanged: u32,
    /// The user stopped the pass before it finished.
    pub canceled: bool,
    /// `(path, size)` for each file that now carries the patch, so the store can remember it is tagged.
    pub files: Vec<(PathBuf, i64)>,
    /// Failures, so one file does not stop the rest. A file that failed is as it was.
    pub failed: Vec<String>,
}

enum Outcome {
    /// The path and the size the write left, or `None` when it could not be read back.
    Wrote(PathBuf, Option<i64>),
    /// The file already said everything the patch wants. It is still reported with its size, so the store can record
    /// it as tagged and a later pass skips reading it too.
    Unchanged(PathBuf, Option<i64>),
    Failed(String),
}

/// Writes the Discogs tags into every file of `tracks` that does not carry them yet. No path changes.
///
/// Files are done several at a time: each one is a read and a write of the whole file on a network share, and doing
/// them one by one reached two folders in an hour. `on_progress` hears `(done, total)`.
pub fn retag(
    tagger: &dyn TagWriter,
    locks: &FileLocks,
    tracks: &[FiledTrack],
    canceled: &AtomicBool,
    on_progress: &(dyn Fn(u32, u32) + Sync),
) -> Retagged {
    let next = AtomicUsize::new(0);
    let finished = AtomicUsize::new(0);
    let total = u32::try_from(tracks.len()).unwrap_or(u32::MAX);
    let work = || {
        let mut mine = Vec::new();
        while !canceled.load(Ordering::Relaxed) {
            let Some(track) = tracks.get(next.fetch_add(1, Ordering::Relaxed)) else {
                break;
            };
            mine.push(retag_one(tagger, locks, track));
            let done = finished.fetch_add(1, Ordering::Relaxed) + 1;
            on_progress(u32::try_from(done).unwrap_or(u32::MAX), total);
        }
        mine
    };
    let outcomes: Vec<Outcome> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..FILE_CONCURRENCY.min(tracks.len()))
            .map(|_| scope.spawn(work))
            .collect();
        handles
            .into_iter()
            .flat_map(|handle| handle.join().unwrap_or_default())
            .collect()
    });

    let mut result = Retagged {
        canceled: canceled.load(Ordering::Relaxed),
        ..Retagged::default()
    };
    for outcome in outcomes {
        match outcome {
            Outcome::Wrote(path, size) => {
                result.tagged = result.tagged.saturating_add(1);
                result.files.extend(size.map(|size| (path, size)));
            }
            Outcome::Unchanged(path, size) => {
                result.unchanged = result.unchanged.saturating_add(1);
                result.files.extend(size.map(|size| (path, size)));
            }
            Outcome::Failed(message) => result.failed.push(message),
        }
    }
    result
}

fn retag_one(tagger: &dyn TagWriter, locks: &FileLocks, track: &FiledTrack) -> Outcome {
    let _files = locks.hold_blocking(track.release);
    let patch = patch_for_track(
        &track.artist,
        &track.album,
        &catalog_of(track),
        &track.position,
        &track.title,
    );
    // Reading a file's tags is cheap; rewriting them copies the whole file. A file that already says what the patch
    // wants is left alone, which is what makes a second run cost minutes instead of hours.
    let already_correct = tag_snapshot(&track.path)
        .is_some_and(|current| tag_change(track.path.clone(), &current, &patch).is_none());
    if already_correct {
        return Outcome::Unchanged(track.path.clone(), size_of(&track.path));
    }
    match tagger.apply(&track.path, &patch) {
        Ok(()) => Outcome::Wrote(track.path.clone(), size_of(&track.path)),
        Err(error) => Outcome::Failed(format!("tag {}: {error}", track.path.display())),
    }
}

/// The size a later pass compares against to know the file is untouched since this app last wrote it.
fn size_of(path: &Path) -> Option<i64> {
    std::fs::metadata(path)
        .ok()
        .and_then(|meta| i64::try_from(meta.len()).ok())
}

/// Remembers when each file was tagged and at what size.
pub(super) fn record_tagged(
    conn: &Connection,
    tagged: &[(PathBuf, i64)],
    now: i64,
) -> Result<u32, StoreError> {
    let mut changed = 0_u32;
    for (path, size) in tagged {
        let rows = conn.execute(
            "UPDATE tracks SET tagged_at = ?1, tagged_size = ?2 WHERE filed_path = ?3",
            rusqlite::params![now, size, path.to_string_lossy().into_owned()],
        )?;
        changed = changed.saturating_add(u32::try_from(rows).unwrap_or(u32::MAX));
    }
    Ok(changed)
}
