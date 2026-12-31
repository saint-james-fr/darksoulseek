//! Retrying a failed download (story 10.1). A retry is the user's own click, so it starts the automatic
//! ladder over instead of waiting for the next rung.

use domain::{Input, Taking};

use crate::App;
use crate::jobs::Origin;
use crate::release::list::retrying;
use crate::release::{HandleError, ListQuery};
use crate::store::StoreError;

/// A release in Handling: the track that failed, which try is coming, and when.
pub use crate::release::list::Retrying;

impl App {
    /// Releases the app is still handling: a failed track with automatic tries left. Not Needs you, since nobody
    /// has to decide anything yet (10.3).
    pub async fn handling(&self) -> Result<Vec<Retrying>, StoreError> {
        let query = ListQuery {
            scope: Some(domain::Scope::Collection),
            ..ListQuery::default()
        };
        self.read(move |conn| retrying(conn, &query)).await
    }

    /// "Try now" on one release: clear its tracks' waits and queue the best source again. A release whose sources
    /// are all rejected gets them back (the user asked), so one failure never strands a peer for good.
    pub async fn retry_release(&self, release: domain::ReleaseId) -> Result<(), HandleError> {
        self.handle(release, Input::DownloadBest(Taking::Verified), Origin::User)
            .await
    }
}
