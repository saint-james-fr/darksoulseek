use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use domain::{FailureReason, FileId, Input, Position, ReleaseId, TransferId, TransferState};
use tracing::warn;

use crate::App;
use crate::jobs::{ClaimedJob, JobError, Origin};
use crate::library::guard::guard_disk;
use crate::library::marker::mark_library;
use crate::library::{
    LibraryError, LocalFileError, SharedLibraryFs, SharedTagWriter, VolumeSpace,
    file_into_library_for_transfer, pick_album_folder,
};
use crate::release::HandleError;
use crate::release::store::{claimed_library_paths, load_release, next_file_id};
use crate::settings::read_settings;
use crate::store::StoreError;
use crate::volumes::{VolumeOffline, folders_listable};

const IO_RETRY: Duration = Duration::from_secs(30);

#[derive(Debug, thiserror::Error)]
#[error("release {0} not found")]
struct UnknownRelease(ReleaseId);

#[derive(Debug, thiserror::Error)]
#[error("folders are not configured")]
struct NoFolders;

/// The finished download a `FileTrack` job puts in the library.
#[derive(Clone, Copy)]
pub(crate) struct Filing<'a> {
    pub release: ReleaseId,
    pub transfer: &'a TransferId,
    pub position: &'a Position,
    pub remote_path: &'a str,
}

pub(crate) async fn run_file_track(
    app: &App,
    volume_space: &dyn VolumeSpace,
    library: &SharedLibraryFs,
    tagger: &SharedTagWriter,
    job: &ClaimedJob,
    filing: Filing<'_>,
) -> Result<(), JobError> {
    let filed = file(app, volume_space, library, tagger, job, filing).await;
    // Nothing files this download any more: the release has to say so, or it waits for a file nobody is writing.
    if let Err(error) = &filed
        && job.is_ended_by(error)
        && let Err(error) = give_up(app, filing, job.origin).await
    {
        warn!(%error, "could not record a download that was not filed");
    }
    filed
}

/// Marks the finished download as one the library could not take, unless the track has moved on to another file.
async fn give_up(app: &App, filing: Filing<'_>, origin: Origin) -> Result<(), HandleError> {
    let release = filing.release;
    let finished = app
        .read(move |conn| load_release(conn, release))
        .await?
        .and_then(|release| {
            release.transfers.into_iter().find(|row| {
                row.id == *filing.transfer
                    && row.remote_path == filing.remote_path
                    && row.state == TransferState::Completed
            })
        });
    let Some(finished) = finished else {
        return Ok(());
    };
    let failed = TransferState::Failed(FailureReason::LibraryWrite);
    app.observe_transfer(release, finished.download(), failed, origin)
        .await
}

async fn file(
    app: &App,
    volume_space: &dyn VolumeSpace,
    library: &SharedLibraryFs,
    tagger: &SharedTagWriter,
    job: &ClaimedJob,
    filing: Filing<'_>,
) -> Result<(), JobError> {
    let release_id = filing.release;
    let transfer_id = filing.transfer.clone();
    let remote_path = filing.remote_path.to_owned();

    // The user's own actions on this release's files wait their turn, and so does this one.
    let files = app.file_locks().hold(release_id).await;
    let (release_row, folders, disk_space) = app
        .read(move |conn| {
            let release_row = load_release(conn, release_id)?;
            let settings = read_settings(conn)?;
            Ok::<_, StoreError>((release_row, settings.folders, settings.disk_space))
        })
        .await?;

    let release_row = release_row.ok_or_else(|| JobError::permanent(UnknownRelease(release_id)))?;
    // Another pressing may have renumbered the track since this job was queued: the transfer knows where it belongs now.
    let position = release_row
        .transfers
        .iter()
        .find(|row| row.id == transfer_id)
        .map_or(filing.position, |row| &row.track)
        .clone();
    let folders = folders.ok_or_else(|| JobError::permanent(NoFolders))?;

    if !folders_listable(&folders) {
        return Err(JobError::retry_refunding(IO_RETRY, VolumeOffline));
    }
    if app
        .library_is_away(library.as_ref(), &folders.library)
        .await?
    {
        return Err(JobError::retry_refunding(
            IO_RETRY,
            LocalFileError::LibraryUnavailable(folders.library),
        ));
    }

    guard_disk(disk_space, Some(&folders), volume_space)?;

    // Two pressings of one album want one folder. The second waits until the store knows the first one's file, or it
    // would take that file for its own. Only then is it asked what others have.
    let catalog = &release_row.catalog;
    let album = pick_album_folder(
        &folders.library,
        &catalog.artist,
        &catalog.title,
        release_id,
        release_row.album_folder().map(Path::new),
        &HashSet::<PathBuf>::new(),
    );
    let folder = app.file_locks().hold_folder(&album).await;
    let claimed = app
        .read(move |conn| claimed_library_paths(conn, release_id))
        .await?;

    // S2: a file whose bytes contradict the track is not filed. The transfer is failed with `SizeCheckFailed`, which
    // `decide` turns into a failover to the next source — the same outcome slskd's own verdict on a bad file produces,
    // so the peer is marked and the release moves on rather than retrying the same wrong bytes.
    // Copying a whole song takes seconds on a busy disk. On the async threads, a few of them stop the whole app.
    // The copy goes on when this job is stopped, so it takes the locks along and hands them back.
    let (library, tagger, transfer) =
        (Arc::clone(library), Arc::clone(tagger), transfer_id.clone());
    let (filed, _locks) = tokio::task::spawn_blocking(move || {
        let filed = file_into_library_for_transfer(
            library.as_ref(),
            tagger.as_ref(),
            &folders,
            &release_row,
            release_id,
            &transfer,
            &position,
            &remote_path,
            false,
            &claimed,
        );
        if filed.is_ok() {
            mark_library(library.as_ref(), &folders.library);
        }
        (filed, (files, folder))
    })
    .await
    .map_err(|error| JobError::permanent(format!("the filing stopped: {error}")))?;
    let target = match filed {
        Ok(target) => target,
        Err(LibraryError::SizeCheckFailed) => {
            app.handle(
                release_id,
                Input::TransferObserved {
                    transfer: transfer_id,
                    state: TransferState::Failed(FailureReason::SizeCheckFailed),
                },
                job.origin,
            )
            .await?;
            // The decision failed the track over; this job is done either way.
            return Ok(());
        }
        // The bytes arrived but the library cannot read them: the tagger could not parse or repair the container.
        // That is the source's file, not a transient write, so the track fails over instead of being downloaded
        // again — the same outcome a size contradiction gets.
        Err(LibraryError::Io(error)) if error.kind() == std::io::ErrorKind::InvalidData => {
            app.handle(
                release_id,
                Input::TransferObserved {
                    transfer: transfer_id,
                    state: TransferState::Failed(FailureReason::FileUnusable),
                },
                job.origin,
            )
            .await?;
            return Ok(());
        }
        Err(other) => return Err(JobError::retry(IO_RETRY, other)),
    };

    let album_folder = target
        .parent()
        .map(|path| path.to_string_lossy().into_owned())
        .ok_or_else(|| JobError::permanent("file path has no parent"))?;
    let library_path = target.to_string_lossy().into_owned();

    let file: FileId = app.read(next_file_id).await?;
    app.handle(
        release_id,
        Input::TrackFiled {
            transfer: transfer_id,
            file,
            album_folder,
            path: library_path,
        },
        job.origin,
    )
    .await?;
    Ok(())
}
