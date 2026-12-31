use domain::{Download, JobPayload, Rejected, TransferState};

use crate::App;
use crate::jobs::{ClaimedJob, JobError};
use crate::library::VolumeSpace;
use crate::library::guard::guard_disk;
use crate::release::HandleError;
use crate::release::store::load_release;
use crate::settings::read_settings;
use crate::slskd::Slskd;
use crate::store::StoreError;
use crate::volumes::{VolumeOffline, Volumes, folders_listable};

const STORE_RETRY: std::time::Duration = std::time::Duration::from_secs(30);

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

    let download = Download {
        transfer: transfer.clone(),
        peer: peer.clone(),
        remote_path: remote_path.clone(),
    };
    let release_id = *release;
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
                .find(|row| row.download() == download)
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
        None => return Ok(slskd.cancel_transfer(&download).await?),
    }

    let settings = app.read(read_settings).await.map_err(store_to_job)?;
    let folders = settings
        .folders
        .as_ref()
        .ok_or_else(|| JobError::permanent(crate::library::guard::NoFolders))?;
    if !volumes.readable() || !folders_listable(folders) {
        return Err(JobError::retry(STORE_RETRY, VolumeOffline));
    }
    guard_disk(settings.disk_space, Some(folders), volume_space)?;

    // slskd aborts a transfer whose real size differs from the expected one. Payloads queued before the size was
    // carried read it back from the source that held the file.
    let size = if *size > 0 {
        *size
    } else {
        stored
            .iter()
            .flat_map(|release| &release.sources)
            .filter(|source| source.peer == *peer)
            .flat_map(|source| &source.files)
            .find(|file| file.path == *remote_path)
            .map(|file| file.size)
            .ok_or_else(|| JobError::permanent("the source file has no size"))?
    };
    let state = slskd
        .request_download(transfer, peer, remote_path, size)
        .await?;
    match app
        .observe_transfer(release_id, download.clone(), state, job.origin)
        .await
    {
        // Cancelled, replaced or removed while slskd was asking the peer: the cancel ran too early to find it.
        Err(
            HandleError::Rejected(Rejected::UnknownTransfer(_)) | HandleError::UnknownRelease(_),
        ) => Ok(slskd.cancel_transfer(&download).await?),
        observed => Ok(observed?),
    }
}

fn store_to_job(error: StoreError) -> JobError {
    JobError::retry(STORE_RETRY, error)
}
