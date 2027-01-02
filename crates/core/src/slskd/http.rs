#![expect(
    clippy::disallowed_types,
    reason = "peer answers are parsed one by one from untyped JSON, as the slskd adapter may"
)]

use std::collections::HashMap;
use std::time::Duration;

use domain::search::PeerAnswer;
use domain::{Download, PeerName, Timestamp, TransferId, TransferState};
use reqwest::header::{CONTENT_TYPE, HeaderName, HeaderValue};
use reqwest::{Client, Method, RequestBuilder, Response, StatusCode, Url};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use tokio::sync::Mutex;
use tracing::warn;

use super::enqueue_refusal::{self, EnqueueRefusal};
use super::payload::{self, EnqueueBatchBody, EnqueueFile, EnqueueOptions, SearchBody};
use super::transfer_state::map_slskd_transfer;
use super::{
    SearchId, SearchProgress, SearchRequest, ServerStatus, Slskd, SlskdApiKey, SlskdError,
};
use domain::FailureReason;

/// slskd is local and answers quickly; a slow answer means it's stuck.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
/// Enqueue is not a local read: slskd connects to the peer inside the request and can spend longer than
/// `REQUEST_TIMEOUT` doing it. Timing out early reports a healthy engine as unreachable and retries the same peer.
const ENQUEUE_TIMEOUT: Duration = Duration::from_mins(1);
/// The time to *reach* slskd, kept apart from the answer deadline. A busy machine can take seconds to complete a
/// loopback connect that normally costs microseconds; counting that against `REQUEST_TIMEOUT` reports a healthy
/// sidecar as unreachable.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);
const API_KEY: HeaderName = HeaderName::from_static("x-api-key");
/// slskd's words when a search needs the Soulseek link it doesn't have.
const NOT_LOGGED_IN: &str = "must be connected and logged in";

/// slskd's HTTP API (v0), at `base`: the sidecar on loopback, or the user's own instance in External mode.
#[derive(Debug)]
pub struct HttpSlskd {
    client: Client,
    base: Url,
    api_key: HeaderValue,
    /// slskd guards `POST /searches` with a one-slot semaphore and answers 429 instead of waiting. The POST
    /// returns once the search is under way, so searches still run side by side (the search slot group); only
    /// the starts take turns here. Other clients of an external slskd can still cause a 429.
    starting: Mutex<()>,
    /// The slskd batch of each download this client asked for or found again. Only a shortcut: what is missing here
    /// is looked up by peer and path. Never locked across a request.
    downloads: Mutex<HashMap<Download, String>>,
}

impl HttpSlskd {
    pub fn new(base: Url, api_key: &SlskdApiKey) -> Result<Self, SlskdError> {
        // The process-start install (`core::crypto`), called here so a client built before it is never left
        // without a provider — that reads as `Unreachable` on every request.
        crate::crypto::install_crypto_provider();
        #[expect(
            clippy::disallowed_methods,
            reason = "the slskd adapter owns its HTTP client"
        )]
        let client = Client::builder()
            .tls_backend_rustls()
            .no_proxy()
            .connect_timeout(CONNECT_TIMEOUT)
            .timeout(REQUEST_TIMEOUT)
            .build()
            .map_err(|error| SlskdError::Unreachable(error.to_string()))?;
        let mut api_key =
            HeaderValue::from_str(api_key.expose()).map_err(|_| SlskdError::Unauthorized)?;
        api_key.set_sensitive(true);
        Ok(Self {
            client,
            base,
            api_key,
            starting: Mutex::new(()),
            downloads: Mutex::default(),
        })
    }

    async fn poll_batch(&self, batch_id: &str) -> Result<payload::DownloadBatch, SlskdError> {
        let what = format!("download batch {batch_id}");
        self.get(&["transfers", "downloads", "batches", batch_id], &what)
            .await
    }

    /// Map an enqueue failure onto a transfer outcome when the reason is about the peer or an
    /// already-tracked download; otherwise return the error for the job runner.
    async fn enqueue_error(
        &self,
        download: &Download,
        error: SlskdError,
    ) -> Result<TransferState, SlskdError> {
        let reason = match &error {
            SlskdError::Unreachable(text) | SlskdError::Refused(text) => text.as_str(),
            SlskdError::NotFound { reason, .. } => reason.as_str(),
            // Auth / rate / malformed are not peer enqueue refusals.
            SlskdError::Unauthorized
            | SlskdError::ReadOnlyKey
            | SlskdError::NotLoggedIn(_)
            | SlskdError::RateLimited
            | SlskdError::TakenByAnother
            | SlskdError::Malformed(_) => return Err(error),
        };
        match enqueue_refusal::classify(reason) {
            EnqueueRefusal::PeerOffline => Ok(TransferState::Failed(FailureReason::PeerOffline)),
            EnqueueRefusal::AlreadyQueued => {
                match self.attach_existing_download(download).await {
                    Ok(Some(state)) if state.is_active() => Ok(state),
                    // slskd downloads a file from a peer once at a time, and it lands in the folder of whoever asked
                    // first: following that one would end with nothing to file here.
                    Ok(_) if !self.rows_of(download).await?.is_empty() => {
                        Err(SlskdError::TakenByAnother)
                    }
                    // A short "busy" says nothing about the peer.
                    Err(error @ (SlskdError::RateLimited | SlskdError::Unreachable(_))) => {
                        Err(error)
                    }
                    // slskd said it already has the file, but we cannot see it — fail over rather than
                    // invent a QueuedAtPeer the monitor would declare lost.
                    Ok(_) | Err(_) => Ok(TransferState::Failed(FailureReason::TransferLost)),
                }
            }
            EnqueueRefusal::Other => Err(error),
        }
    }

    /// slskd's rows for this file from this peer, whoever asked: the one under way first, then the newest. slskd keeps
    /// finished rows, so an earlier download of the same file can sit beside the one that runs now.
    async fn rows_of(
        &self,
        download: &Download,
    ) -> Result<Vec<payload::DownloadTransfer>, SlskdError> {
        let users: Vec<payload::DownloadUser> =
            self.get(&["transfers", "downloads"], "downloads").await?;
        let mut rows: Vec<_> = users
            .into_iter()
            .filter(|user| user.username == download.peer.0)
            .flat_map(|user| user.directories)
            .flat_map(|directory| directory.files)
            .filter(|file| file.filename == download.remote_path)
            .collect();
        rows.sort_by(|a, b| {
            (is_under_way(b), &b.requested_at).cmp(&(is_under_way(a), &a.requested_at))
        });
        Ok(rows)
    }

    /// The first of those rows that lands in this transfer's folder. Two releases can want one file from one peer.
    async fn find_download(
        &self,
        download: &Download,
    ) -> Result<Option<payload::DownloadTransfer>, SlskdError> {
        let own = crate::transfer::staging_dir(&download.transfer);
        for row in self.rows_of(download).await? {
            let folder = if row.batch_id.is_empty() {
                None
            } else {
                match self.poll_batch(&row.batch_id).await {
                    Ok(batch) => batch.options.destination,
                    Err(SlskdError::NotFound { .. }) => None,
                    Err(error) => return Err(error),
                }
            };
            // A row that names no folder cannot be told apart, and is taken for this transfer's.
            if folder.is_none_or(|folder| folder == own) {
                return Ok(Some(row));
            }
        }
        Ok(None)
    }

    /// Finds a download this client did not ask for itself, and starts tracking its batch id: the app restarted, or
    /// the engine supervisor built a new client, while slskd kept downloading.
    async fn attach_existing_download(
        &self,
        download: &Download,
    ) -> Result<Option<TransferState>, SlskdError> {
        let Some(file) = self.find_download(download).await? else {
            return Ok(None);
        };
        let state = map_slskd_transfer(&file.state, file.bytes_transferred);
        if !file.batch_id.is_empty() {
            self.downloads
                .lock()
                .await
                .insert(download.clone(), file.batch_id);
        }
        Ok(Some(state))
    }

    async fn batch_of(&self, download: &Download) -> Option<String> {
        self.downloads.lock().await.get(download).cloned()
    }

    fn url(&self, segments: &[&str]) -> Result<Url, SlskdError> {
        let mut url = self.base.clone();
        url.path_segments_mut()
            .map_err(|()| SlskdError::Malformed(format!("{} is not a base URL", self.base)))?
            .pop_if_empty()
            .extend(["api", "v0"])
            .extend(segments);
        Ok(url)
    }

    fn request(&self, method: Method, segments: &[&str]) -> Result<RequestBuilder, SlskdError> {
        Ok(self
            .client
            .request(method, self.url(segments)?)
            .timeout(REQUEST_TIMEOUT)
            .header(API_KEY, self.api_key.clone()))
    }

    async fn get<T: DeserializeOwned>(
        &self,
        segments: &[&str],
        what: &str,
    ) -> Result<T, SlskdError> {
        let response = send(self.request(Method::GET, segments)?, what).await?;
        let body = response
            .bytes()
            .await
            .map_err(|error| SlskdError::Unreachable(error.to_string()))?;
        serde_json::from_slice(&body)
            .map_err(|error| SlskdError::Malformed(format!("{what}: {error}")))
    }
}

async fn send(request: RequestBuilder, what: &str) -> Result<Response, SlskdError> {
    let response = request
        .send()
        .await
        .map_err(|error| SlskdError::Unreachable(error.to_string()))?;
    check_status(response, what).await
}

fn with_json(request: RequestBuilder, body: &impl Serialize) -> Result<RequestBuilder, SlskdError> {
    let json =
        serde_json::to_vec(body).map_err(|error| SlskdError::Malformed(error.to_string()))?;
    Ok(request.header(CONTENT_TYPE, "application/json").body(json))
}

async fn check_status(response: Response, what: &str) -> Result<Response, SlskdError> {
    let status = response.status();
    if status.is_success() {
        return Ok(response);
    }
    let reason = payload::reason(&response.text().await.unwrap_or_default());
    Err(match status {
        StatusCode::UNAUTHORIZED => SlskdError::Unauthorized,
        StatusCode::FORBIDDEN => SlskdError::ReadOnlyKey,
        StatusCode::NOT_FOUND => SlskdError::NotFound {
            what: what.to_owned(),
            reason,
        },
        StatusCode::TOO_MANY_REQUESTS => SlskdError::RateLimited,
        StatusCode::CONFLICT if reason.contains(NOT_LOGGED_IN) => SlskdError::NotLoggedIn(reason),
        status if status.is_server_error() => {
            SlskdError::Unreachable(format!("{what}: HTTP {status}: {reason}"))
        }
        _ if reason.is_empty() => SlskdError::Refused(format!("{what}: HTTP {status}")),
        _ => SlskdError::Refused(reason),
    })
}

/// Each peer on its own: one this app can't read is skipped with a warning, and the others still count.
fn peer_answers(items: Vec<Value>) -> Vec<PeerAnswer> {
    items
        .into_iter()
        .filter_map(|item| {
            let peer = item.get("username").cloned();
            match serde_json::from_value::<payload::Response>(item) {
                Ok(response) => Some(response.into()),
                Err(error) => {
                    warn!(?peer, %error, "skipping a peer answer this app can't read");
                    None
                }
            }
        })
        .collect()
}

impl Slskd for HttpSlskd {
    async fn server(&self) -> Result<ServerStatus, SlskdError> {
        let server: payload::Server = self.get(&["server"], "server").await?;
        Ok(server.into())
    }

    async fn reconnect(&self) -> Result<(), SlskdError> {
        send(self.request(Method::PUT, &["server"])?, "reconnect")
            .await
            .map(drop)
    }

    async fn start_search(&self, request: &SearchRequest) -> Result<(), SlskdError> {
        let _one_at_a_time = self.starting.lock().await;
        let search = self.request(Method::POST, &["searches"])?;
        send(with_json(search, &SearchBody::of(request))?, "searches")
            .await
            .map(drop)
    }

    async fn search(&self, id: &SearchId) -> Result<SearchProgress, SlskdError> {
        let what = format!("search {id}");
        let search: payload::Search = self.get(&["searches", id.as_str()], &what).await?;
        Ok(search.into())
    }

    async fn stop_search(&self, id: &SearchId) -> Result<(), SlskdError> {
        let what = format!("search {id}");
        send(
            self.request(Method::PUT, &["searches", id.as_str()])?,
            &what,
        )
        .await
        .map(drop)
    }

    async fn responses(&self, id: &SearchId) -> Result<Vec<PeerAnswer>, SlskdError> {
        let what = format!("search {id}");
        let items: Vec<Value> = self
            .get(&["searches", id.as_str(), "responses"], &what)
            .await?;
        Ok(peer_answers(items))
    }

    async fn delete_search(&self, id: &SearchId) -> Result<(), SlskdError> {
        let what = format!("search {id}");
        send(
            self.request(Method::DELETE, &["searches", id.as_str()])?,
            &what,
        )
        .await
        .map(drop)
    }

    async fn request_download(
        &self,
        transfer: &TransferId,
        peer: &PeerName,
        remote_path: &str,
        size: u64,
    ) -> Result<TransferState, SlskdError> {
        let download = Download {
            transfer: transfer.clone(),
            peer: peer.clone(),
            remote_path: remote_path.to_owned(),
        };
        // A later download of the same track reuses the transfer id. The tracked batch answers only while it is still
        // under way; its old verdict says nothing about a new request.
        if let Some(batch_id) = self.batch_of(&download).await
            && let Ok(batch) = self.poll_batch(&batch_id).await
            && let Some(row) = batch
                .transfers
                .iter()
                .find(|row| row.filename == remote_path)
            && is_under_way(row)
        {
            return Ok(map_slskd_transfer(&row.state, row.bytes_transferred));
        }
        // A replaced download that kept running would land next to the new one, in the same folder.
        let replaced: Vec<Download> = self
            .downloads
            .lock()
            .await
            .keys()
            .filter(|tracked| tracked.transfer == *transfer)
            .cloned()
            .collect();
        for old in &replaced {
            if let Err(error) = self.cancel_transfer(old).await {
                warn!(%error, transfer = %transfer.0, "could not cancel the replaced download");
            }
        }
        // slskd validates the batch id as a GUID; the app's transfer id is "2875:A1" and is not one. The download
        // folder stays derived from the transfer id, which is how filing finds the file later.
        let batch_id = crate::slskd::guid();
        let destination = crate::transfer::staging_dir(transfer);
        let body = EnqueueBatchBody {
            id: &batch_id,
            username: &peer.0,
            files: vec![EnqueueFile {
                filename: remote_path,
                // The peer's size, not a placeholder: slskd aborts a transfer whose real size differs.
                size,
            }],
            options: EnqueueOptions {
                destination: &destination,
                external_id: &destination,
            },
        };
        let request = self
            .request(Method::POST, &["transfers", "downloads", "batches"])?
            .timeout(ENQUEUE_TIMEOUT);
        let response = match send(with_json(request, &body)?, "enqueue download batch").await {
            Ok(response) => response,
            // Peer failures are transfer outcomes, not job retries: map once here onto PeerOffline.
            Err(error) => return self.enqueue_error(&download, error).await,
        };
        let body = response
            .bytes()
            .await
            .map_err(|error| SlskdError::Unreachable(error.to_string()))?;
        let parsed: payload::EnqueueResponse = serde_json::from_slice(&body)
            .map_err(|error| SlskdError::Malformed(format!("enqueue batch: {error}")))?;
        if parsed.batch.is_none() {
            let why = parsed
                .failures
                .iter()
                .map(|failure| format!("{}: {}", failure.filename, failure.message))
                .collect::<Vec<_>>()
                .join("; ");
            if why.is_empty() {
                return Err(SlskdError::Refused(
                    "slskd enqueued none of the files".to_owned(),
                ));
            }
            return self
                .enqueue_error(&download, SlskdError::Refused(why))
                .await;
        }
        self.downloads.lock().await.insert(download, batch_id);
        Ok(TransferState::QueuedAtPeer {
            since: Timestamp(0),
        })
    }

    async fn poll_transfer(
        &self,
        download: &Download,
    ) -> Result<Option<TransferState>, SlskdError> {
        if let Some(batch_id) = self.batch_of(download).await {
            match self.poll_batch(&batch_id).await {
                Ok(batch) => {
                    if let Some(file) = batch
                        .transfers
                        .iter()
                        .find(|file| file.filename == download.remote_path)
                    {
                        return Ok(Some(map_slskd_transfer(
                            &file.state,
                            file.bytes_transferred,
                        )));
                    }
                }
                Err(SlskdError::NotFound { .. }) => {}
                Err(error) => return Err(error),
            }
        }
        self.attach_existing_download(download).await
    }

    async fn cancel_transfer(&self, download: &Download) -> Result<(), SlskdError> {
        // slskd cancels one file at a time, by that file's id. It answers 204 to a batch id as well, and does nothing.
        let mut files = match self.batch_of(download).await {
            Some(batch_id) => match self.poll_batch(&batch_id).await {
                Ok(batch) => batch.transfers,
                Err(SlskdError::NotFound { .. }) => Vec::new(),
                Err(error) => return Err(error),
            },
            None => Vec::new(),
        };
        if files.is_empty() {
            files.extend(self.find_download(download).await?.filter(is_under_way));
        }
        for file in files.iter().filter(|file| !file.id.is_empty()) {
            let cancel = self.request(
                Method::DELETE,
                &["transfers", "downloads", &download.peer.0, &file.id],
            )?;
            match send(cancel, "cancel a download").await {
                // Already gone is the outcome cancel wants.
                Ok(_) | Err(SlskdError::NotFound { .. }) => {}
                Err(error) => return Err(error),
            }
        }
        // Forgotten only now: a retry after an error above still has to find the batch.
        self.downloads.lock().await.remove(download);
        Ok(())
    }
}

fn is_under_way(file: &payload::DownloadTransfer) -> bool {
    matches!(
        map_slskd_transfer(&file.state, file.bytes_transferred),
        TransferState::QueuedAtPeer { .. } | TransferState::InProgress { .. }
    )
}
