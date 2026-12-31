use domain::{Download, FailureReason, JobPayload, Rejected, ReleaseId, TransferState};
use tracing::warn;

use crate::App;
use crate::jobs::{ClaimedJob, JobError};
use crate::library::VolumeSpace;
use crate::library::guard::guard_disk;
use crate::release::HandleError;
use crate::release::store::load_release;
use crate::settings::read_settings;
use crate::slskd::{Slskd, SlskdError};
use crate::store::StoreError;
use crate::volumes::{VolumeOffline, Volumes, folders_listable};

const STORE_RETRY: std::time::Duration = std::time::Duration::from_secs(30);
/// Before the same peer is asked again after slskd got no answer from it.
const PEER_RETRY: std::time::Duration = std::time::Duration::from_secs(30);

pub async fn run_request_transfer<S: Slskd>(
    app: &App,
    slskd: &S,
    volumes: &dyn Volumes,
    volume_space: &dyn VolumeSpace,
    job: &ClaimedJob,
    payload: &JobPayload,
) -> Result<(), JobError> {
    let JobPayload::RequestTransfers {
        release,
        transfer,
        peer,
        remote_path,
        size,
    } = payload
    else {
        return Err(JobError::permanent("wrong payload"));
    };
    let release = *release;
    let download = Download {
        transfer: transfer.clone(),
        peer: peer.clone(),
        remote_path: remote_path.clone(),
    };
    let requested = request(
        app,
        slskd,
        volumes,
        volume_space,
        job,
        release,
        &download,
        *size,
    )
    .await;
    // No run follows, and the peer had no part in it: without this verdict the monitor would find the request stuck and
    // reject the peer for it.
    if let Err(error) = &requested
        && job.is_ended_by(error)
    {
        let failed = TransferState::Failed(FailureReason::EngineUnreachable);
        if let Err(error) = app
            .observe_transfer(release, download, failed, job.origin)
            .await
        {
            warn!(%error, "could not record a request that failed");
        }
    }
    requested
}

#[expect(
    clippy::too_many_arguments,
    reason = "the ports of `run_request_transfer` and its payload, taken apart"
)]
async fn request<S: Slskd>(
    app: &App,
    slskd: &S,
    volumes: &dyn Volumes,
    volume_space: &dyn VolumeSpace,
    job: &ClaimedJob,
    release_id: ReleaseId,
    download: &Download,
    size: u64,
) -> Result<(), JobError> {
    let stored = app
        .read(move |conn| load_release(conn, release_id))
        .await
        .map_err(store_to_job)?;
    // The download may have been cancelled, replaced or removed since this job was queued, and an earlier run of the
    // job may already have asked slskd for it.
    match stored
        .as_ref()
        .and_then(|release| {
            release
                .transfers
                .iter()
                .find(|row| row.download() == *download)
        })
        .map(|row| &row.state)
    {
        Some(TransferState::Requested) => {}
        Some(
            TransferState::QueuedAtPeer { .. }
            | TransferState::InProgress { .. }
            | TransferState::Completed
            | TransferState::Failed(_),
        ) => return Ok(()),
        None => return Ok(slskd.cancel_transfer(download).await?),
    }

    let settings = app.read(read_settings).await.map_err(store_to_job)?;
    let folders = settings
        .folders
        .as_ref()
        .ok_or_else(|| JobError::permanent(crate::library::guard::NoFolders))?;
    if !volumes.readable() || !folders_listable(folders) {
        return Err(JobError::retry_refunding(STORE_RETRY, VolumeOffline));
    }
    guard_disk(settings.disk_space, Some(folders), volume_space)?;

    // slskd aborts a transfer whose real size differs from the expected one. Payloads queued before the size was
    // carried read it back from the source that held the file.
    let size = if size > 0 {
        size
    } else {
        stored
            .iter()
            .flat_map(|release| &release.sources)
            .filter(|source| source.peer == download.peer)
            .flat_map(|source| &source.files)
            .find(|file| file.path == download.remote_path)
            .map(|file| file.size)
            .ok_or_else(|| JobError::permanent("the source file has no size"))?
    };
    let state = match slskd
        .request_download(
            &download.transfer,
            &download.peer,
            &download.remote_path,
            size,
        )
        .await
    {
        Ok(state) => state,
        Err(error) => {
            let reason = peer_failure(error, app.engine_state().is_ready(), job)?;
            // slskd may still be asking the peer it stopped answering for.
            slskd.cancel_transfer(download).await?;
            TransferState::Failed(reason)
        }
    };
    match app
        .observe_transfer(release_id, download.clone(), state, job.origin)
        .await
    {
        // Cancelled, replaced or removed while slskd was asking the peer: the cancel ran too early to find it.
        Err(
            HandleError::Rejected(Rejected::UnknownTransfer(_)) | HandleError::UnknownRelease(_),
        ) => Ok(slskd.cancel_transfer(download).await?),
        observed => Ok(observed?),
    }
}

/// The peer's share in an enqueue that failed, or the job error when the fault is on this side: slskd down, logged out,
/// busy, or refusing the app itself. Those never move the track to another peer.
fn peer_failure(
    error: SlskdError,
    engine_ready: bool,
    job: &ClaimedJob,
) -> Result<FailureReason, JobError> {
    match error {
        SlskdError::Refused(_) => Ok(FailureReason::PeerRefused),
        SlskdError::NotFound { .. } if job.is_last_attempt() => Ok(FailureReason::PeerRefused),
        // slskd answers everything else, so it is this peer it cannot reach.
        SlskdError::Unreachable(_) if engine_ready => {
            if job.is_last_attempt() {
                Ok(FailureReason::PeerOffline)
            } else {
                Err(JobError::retry(PEER_RETRY, error))
            }
        }
        SlskdError::NotFound { .. }
        | SlskdError::Unreachable(_)
        | SlskdError::Unauthorized
        | SlskdError::NotLoggedIn(_)
        | SlskdError::RateLimited
        | SlskdError::Malformed(_) => Err(error.into()),
    }
}

fn store_to_job(error: StoreError) -> JobError {
    JobError::retry(STORE_RETRY, error)
}
