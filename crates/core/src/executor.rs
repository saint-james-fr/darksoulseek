use std::sync::Arc;
use std::time::Duration;

use domain::{Download, Input, JobPayload, SearchTarget};

use crate::App;
use crate::collection::{Discogs, DiscogsError, DiscogsToken, SyncRun};
use crate::jobs::{ClaimedJob, JobError, JobExecutor};
use crate::library::{
    FileTagWriter, SharedLibraryFs, SharedTagWriter, SharedVolumeSpace, StdLibraryFs,
    default_volume_space,
};
use crate::release::HandleError;
use crate::release::store::load_release;
use crate::search::run_search;
use crate::settings::read_settings;
use crate::slskd::Slskd;
use crate::store::StoreError;
use crate::transfer::{Filing, run_file_track, run_request_transfer};

/// Runs every job kind against the ports: the one place a payload meets I/O. A job's result goes back
/// through `handle`, which decides against the state at that time.
#[derive(Debug)]
pub struct Executor<D, S> {
    app: App,
    discogs: Arc<D>,
    slskd: Arc<S>,
    library: SharedLibraryFs,
    volume_space: SharedVolumeSpace,
    tagger: SharedTagWriter,
}

/// How long a job waits after the store or the keychain failed under it.
const STORE_RETRY: Duration = Duration::from_secs(30);

impl<D: Discogs, S: Slskd> Executor<D, S> {
    pub fn new(app: App, discogs: Arc<D>, slskd: Arc<S>) -> Self {
        Self::with_jobs_ports(
            app,
            discogs,
            slskd,
            Arc::new(StdLibraryFs),
            default_volume_space(),
            Arc::new(FileTagWriter),
        )
    }

    pub fn with_jobs_ports(
        app: App,
        discogs: Arc<D>,
        slskd: Arc<S>,
        library: SharedLibraryFs,
        volume_space: SharedVolumeSpace,
        tagger: SharedTagWriter,
    ) -> Self {
        Self {
            app,
            discogs,
            slskd,
            library,
            volume_space,
            tagger,
        }
    }
}

impl<D: Discogs, S: Slskd> Executor<D, S> {
    /// Without a token the job can't succeed until the user connects Discogs; the next sync lists the release
    /// again, which queues a new fetch.
    async fn discogs_token(&self) -> Result<DiscogsToken, JobError> {
        match self.app.discogs_token().await {
            Ok(Some(token)) => Ok(token),
            Ok(None) => Err(JobError::permanent(DiscogsError::Unauthorized)),
            Err(error) => Err(JobError::retry(STORE_RETRY, error)),
        }
    }

    async fn sync(&self, full: bool, job: &ClaimedJob) -> Result<(), JobError> {
        let token = self.discogs_token().await?;
        let username = self
            .app
            .read(read_settings)
            .await?
            .discogs_username
            .ok_or_else(|| JobError::permanent(DiscogsError::Unauthorized))?;
        let run = SyncRun {
            token: &token,
            username: &username,
            full,
            origin: job.origin,
        };
        self.app.sync_discogs_lists(&*self.discogs, run).await
    }
}

impl<D: Discogs, S: Slskd> JobExecutor for Executor<D, S> {
    async fn execute(&self, job: ClaimedJob) -> Result<(), JobError> {
        match &job.payload {
            JobPayload::FetchRelease { release, discogs } => {
                let token = self.discogs_token().await?;
                let fetched = self.discogs.release(&token, *discogs).await?;
                self.app
                    .handle(
                        *release,
                        Input::ReleaseFetched(Box::new(fetched)),
                        job.origin,
                    )
                    .await?;
                Ok(())
            }
            JobPayload::DiscogsSync { full } => self.sync(*full, &job).await,
            JobPayload::ReleaseSearch { release } => {
                run_search(
                    &self.app,
                    &*self.slskd,
                    &job,
                    *release,
                    SearchTarget::Release,
                )
                .await
            }
            JobPayload::TrackSearch { release, track } => {
                run_search(
                    &self.app,
                    &*self.slskd,
                    &job,
                    *release,
                    SearchTarget::Track(track.clone()),
                )
                .await
            }
            JobPayload::RequestTransfers {
                release,
                transfer,
                peer,
                remote_path,
                size,
            } => {
                let download = Download {
                    transfer: transfer.clone(),
                    peer: peer.clone(),
                    remote_path: remote_path.clone(),
                };
                run_request_transfer(
                    &self.app,
                    &*self.slskd,
                    self.volume_space.as_ref(),
                    &job,
                    *release,
                    download,
                    *size,
                )
                .await
            }
            JobPayload::CoverArt { release } => {
                crate::library::cover::ensure_for_release(&self.app, *release).await?;
                Ok(())
            }
            JobPayload::FileTrack {
                release,
                transfer,
                position,
                remote_path,
            } => {
                run_file_track(
                    &self.app,
                    self.volume_space.as_ref(),
                    self.library.as_ref(),
                    self.tagger.as_ref(),
                    &job,
                    Filing {
                        release: *release,
                        transfer,
                        position,
                        remote_path,
                    },
                )
                .await
            }
            // Story 6.2: the rows are already gone from the aggregate, so this only stops slskd downloading. A download
            // listed again was asked for again since, and is left running.
            JobPayload::CancelTransfers { release, downloads } => {
                let release = *release;
                let wanted = self
                    .app
                    .read(move |conn| load_release(conn, release))
                    .await?
                    .map_or_else(Vec::new, |release| release.transfers);
                let wanted_again = |download: &Download| {
                    wanted
                        .iter()
                        .any(|row| row.state.is_active() && row.download() == *download)
                };
                for download in downloads.iter().filter(|download| !wanted_again(download)) {
                    self.slskd.cancel_transfer(download).await?;
                }
                Ok(())
            }
        }
    }
}

impl From<HandleError> for JobError {
    fn from(error: HandleError) -> Self {
        match error {
            HandleError::Store(_) => Self::retry(STORE_RETRY, error),
            HandleError::Rejected(_) | HandleError::UnknownRelease(_) => Self::permanent(error),
        }
    }
}

impl From<StoreError> for JobError {
    fn from(error: StoreError) -> Self {
        Self::retry(STORE_RETRY, error)
    }
}
