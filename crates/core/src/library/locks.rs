//! One hand at a time on a release's files. The queue already runs a release's file jobs one after the other; the user's
//! own actions (retag, cover, rename, delete) are not jobs, so both sides hold this.

use std::sync::Arc;

use domain::ReleaseId;
use tokio::sync::{Mutex, OwnedMutexGuard};

const STRIPES: usize = 64;

/// Never hold two at once: releases share stripes, so a second one can be the first one again.
#[derive(Debug, Clone)]
pub struct FileLocks(Arc<[Arc<Mutex<()>>]>);

impl Default for FileLocks {
    fn default() -> Self {
        Self((0..STRIPES).map(|_| Arc::default()).collect())
    }
}

impl FileLocks {
    fn stripe(&self, release: ReleaseId) -> Arc<Mutex<()>> {
        let stripe = usize::try_from(release.0.unsigned_abs()).unwrap_or_default() % self.0.len();
        Arc::clone(&self.0[stripe])
    }

    pub async fn hold(&self, release: ReleaseId) -> OwnedMutexGuard<()> {
        self.stripe(release).lock_owned().await
    }

    /// For the worker threads of a bulk pass, which are not async.
    #[must_use]
    pub fn hold_blocking(&self, release: ReleaseId) -> OwnedMutexGuard<()> {
        self.stripe(release).blocking_lock_owned()
    }
}
