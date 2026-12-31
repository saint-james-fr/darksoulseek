//! One hand at a time on a release's files, and on an album folder. The queue already runs a release's file jobs one
//! after the other; the user's own actions (retag, cover, rename, delete) are not jobs, so both sides hold this.
//!
//! The folder matters because two releases can share one: until the store knows a file, nothing else says that a name
//! on the disk is already somebody's song.

use std::hash::{DefaultHasher, Hash as _, Hasher as _};
use std::path::Path;
use std::sync::Arc;

use domain::ReleaseId;
use tokio::sync::{Mutex, OwnedMutexGuard};

use super::identity::file_fold_key;

const STRIPES: usize = 64;

/// Never hold two releases at once, nor two folders: they share stripes, so a second one can be the first one again.
/// Whoever needs both takes the release first.
#[derive(Debug, Clone)]
pub struct FileLocks {
    releases: Stripes,
    folders: Stripes,
}

type Stripes = Arc<[Arc<Mutex<()>>]>;

impl Default for FileLocks {
    fn default() -> Self {
        let stripes = || (0..STRIPES).map(|_| Arc::default()).collect();
        Self {
            releases: stripes(),
            folders: stripes(),
        }
    }
}

impl FileLocks {
    fn stripe(&self, release: ReleaseId) -> Arc<Mutex<()>> {
        let stripe =
            usize::try_from(release.0.unsigned_abs()).unwrap_or_default() % self.releases.len();
        Arc::clone(&self.releases[stripe])
    }

    /// Holds the album folder at `folder`, by its name alone: however its path is spelled, it is the same lock.
    pub(crate) async fn hold_folder(&self, folder: &Path) -> OwnedMutexGuard<()> {
        let mut hasher = DefaultHasher::new();
        file_fold_key(folder).hash(&mut hasher);
        let stripe = usize::try_from(hasher.finish() % STRIPES as u64).unwrap_or_default();
        Arc::clone(&self.folders[stripe]).lock_owned().await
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
