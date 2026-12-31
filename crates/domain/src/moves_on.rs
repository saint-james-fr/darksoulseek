//! When a queued transfer will move to the next source (story 6.3). Hedge is dropped in the rebuild.

use std::time::Duration;

use crate::values::Timestamp;

/// The instant a file queued at `since` will move on if nothing else happens first.
#[must_use]
pub fn moves_on_at(since: Timestamp, queue_wait_minutes: u32) -> Timestamp {
    since.plus(Duration::from_mins(u64::from(queue_wait_minutes)))
}
