use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use domain::search::{PeerAnswer, SharedFile, fold};
use domain::{Download, FailureReason, PeerName, Timestamp, TransferId, TransferState};
use dss_core::engine::{Connect, Url};
use dss_core::slskd::{
    SearchId, SearchProgress, SearchRequest, ServerStatus, Slskd, SlskdApiKey, SlskdError,
};

/// slskd's words for a search it can't run, as recorded (`fixtures/slskd/`).
const NOT_LOGGED_IN: &str = "The server connection must be connected and logged in to perform a search \
     (currently: Disconnected)";
const BLANK_QUERY: &str =
    "The field SearchText can not be null, empty, or consist of only whitespace";
const REUSED_ID: &str = "searches: HTTP 500 Internal Server Error: An error occurred while saving the entity \
     changes. See the inner exception for details.";

/// A peer on the Soulseek network: what it shares and how it serves.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FakePeer {
    pub name: PeerName,
    pub files: Vec<SharedFile>,
    pub free_slot: bool,
    pub upload_speed: u64,
    pub queue_length: u32,
    /// An offline peer answers no search.
    pub online: bool,
}

impl FakePeer {
    pub fn new(name: &str) -> Self {
        Self {
            name: name.into(),
            files: Vec::new(),
            free_slot: true,
            upload_speed: 1_000_000,
            queue_length: 0,
            online: true,
        }
    }

    /// One file under `path`, a FLAC of four minutes unless the extension says otherwise (`mp3` is 320 kbps).
    #[must_use]
    pub fn sharing(self, path: &str) -> Self {
        self.sharing_with_length(path, 210)
    }

    /// One file with a specific peer-reported length. Tests that exercise the five-second match tolerance say the
    /// length instead of inheriting the four-minute default.
    #[must_use]
    pub fn sharing_with_length(mut self, path: &str, length_secs: u32) -> Self {
        let extension = path.rsplit('.').next().unwrap_or_default().to_lowercase();
        let (bit_rate, bit_depth, sample_rate, size) = match extension.as_str() {
            "mp3" => (Some(320), None, None, 9_600_000),
            _ => (None, Some(16), Some(44_100), 28_000_000),
        };
        self.files.push(SharedFile {
            path: path.to_owned(),
            size,
            extension: String::new(),
            bit_rate,
            bit_depth,
            sample_rate,
            length_secs: Some(length_secs),
            locked: false,
        });
        self
    }

    /// Every title as a file in `folder`, numbered, with `extension`.
    #[must_use]
    pub fn sharing_album(self, folder: &str, titles: &[&str], extension: &str) -> Self {
        self.sharing_album_with_length(folder, titles, extension, 210)
    }

    /// Every title as a file in `folder`, with the peer's reported length.
    #[must_use]
    pub fn sharing_album_with_length(
        self,
        folder: &str,
        titles: &[&str],
        extension: &str,
        length_secs: u32,
    ) -> Self {
        titles
            .iter()
            .enumerate()
            .fold(self, |peer, (index, title)| {
                peer.sharing_with_length(
                    &format!("{folder}\\{:02} {title}.{extension}", index + 1),
                    length_secs,
                )
            })
    }

    #[must_use]
    pub fn file(mut self, file: SharedFile) -> Self {
        self.files.push(file);
        self
    }

    #[must_use]
    pub fn busy(mut self, queue_length: u32) -> Self {
        self.free_slot = false;
        self.queue_length = queue_length;
        self
    }

    #[must_use]
    pub fn speed(mut self, upload_speed: u64) -> Self {
        self.upload_speed = upload_speed;
        self
    }

    /// The files whose path holds every word of the query, as Soulseek matches.
    fn answer(&self, words: &[String]) -> Option<PeerAnswer> {
        let files: Vec<SharedFile> = self
            .files
            .iter()
            .filter(|file| {
                let path = fold(&file.path);
                let path: Vec<&str> = path.split(' ').collect();
                words.iter().all(|word| {
                    match word.strip_prefix('*') {
                        // A leading star is Soulseek's wildcard: the word may end with the rest ("*ichael").
                        Some(suffix) => path.iter().any(|part| part.ends_with(suffix)),
                        None => path.contains(&word.as_str()),
                    }
                })
            })
            .cloned()
            .collect();
        (self.online && !files.is_empty()).then(|| PeerAnswer {
            peer: self.name.clone(),
            // slskd lists unlocked files before locked ones.
            files: files
                .iter()
                .filter(|file| !file.locked)
                .chain(files.iter().filter(|file| file.locked))
                .cloned()
                .collect(),
            free_slot: self.free_slot,
            upload_speed: self.upload_speed,
            queue_length: self.queue_length,
        })
    }
}

/// Reaches the one `FakeSlskd` at whatever address it is given, and remembers the addresses.
#[derive(Debug, Clone)]
pub struct FakeConnect {
    slskd: Arc<FakeSlskd>,
    addresses: Arc<Mutex<Vec<String>>>,
}

impl FakeConnect {
    pub fn new(slskd: Arc<FakeSlskd>) -> Self {
        Self {
            slskd,
            addresses: Arc::default(),
        }
    }

    pub fn addresses(&self) -> Vec<String> {
        self.addresses
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

impl Connect for FakeConnect {
    type Client = FakeSlskd;

    fn connect(&self, base: &Url, _api_key: &SlskdApiKey) -> Result<Arc<FakeSlskd>, SlskdError> {
        self.addresses
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(base.to_string());
        Ok(Arc::clone(&self.slskd))
    }
}

/// slskd as a map of searches over scripted peers. A search finishes after `polls_to_finish` polls unless held.
///
/// Its responses are only readable once the search finishes, as slskd 0.26's are: it accumulates them in memory and
/// writes them at completion. A test that wants to see a page fill in asks for `expose_responses_while_running`; one
/// that exercises the completion race asks for `lag_responses_after_completion`.
#[derive(Debug)]
pub struct FakeSlskd {
    state: Mutex<FakeSlskdState>,
    /// Where completed requests write their file in a scenario, and any copy still held part-way there.
    sink: Mutex<DownloadSink>,
}

/// The fake downloads folder: where completed files land, and the copy-behind-completion timing slskd has when its
/// incomplete and downloads folders are separate mounts.
#[derive(Debug, Default)]
struct DownloadSink {
    destination: Option<(Arc<crate::library::FakeLibraryFs>, PathBuf)>,
    held_bytes: Option<usize>,
    pending: HashMap<PathBuf, usize>,
}

impl DownloadSink {
    /// Writes a completed transfer into the folder its enqueue named, or only the first `held_bytes` of it while the fake copy is held.
    fn land(&mut self, download: &Download, size: u64) {
        let Some((library, downloads)) = self.destination.as_ref() else {
            return;
        };
        let name = download.remote_path.rsplit(['\\', '/']).next();
        let path = downloads
            .join(dss_core::transfer::staging_dir(&download.transfer))
            .join(name.unwrap_or("download"));
        let library = Arc::clone(library);
        let full = usize::try_from(size).unwrap_or(usize::MAX);
        if let Some(held) = self.held_bytes
            && held < full
        {
            library.land(&path, held);
            self.pending.insert(path, full);
            return;
        }
        library.land(&path, full);
    }

    /// Lands the rest of every held copy at its announced size, and lets later completions land whole.
    fn finish_copies(&mut self) {
        self.held_bytes = None;
        let pending: Vec<(PathBuf, usize)> = self.pending.drain().collect();
        let Some((library, _)) = self.destination.as_ref() else {
            return;
        };
        for (path, size) in pending {
            library.land(&path, size);
        }
    }
}

#[derive(Debug)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "slskd modes are independent toggles"
)]
struct FakeSlskdState {
    up: bool,
    logged_in: bool,
    stuck_disconnecting: bool,
    peers: Vec<FakePeer>,
    searches: HashMap<SearchId, FakeSearch>,
    polls_to_finish: u32,
    held: bool,
    rate_limited_starts: u32,
    errored_searches: u32,
    failures: VecDeque<SlskdError>,
    requests: Vec<String>,
    stalled_peers: HashSet<PeerName>,
    offline_peers: HashSet<PeerName>,
    non_sharer_peers: HashSet<PeerName>,
    queue_timeout_peers: HashSet<PeerName>,
    /// Registered downloads stay in slskd's "Requested" state: a transfer that never reaches the peer.
    transfers_stay_requested: bool,
    /// Search texts the network answers nothing to, as Soulseek does for some phrases.
    silenced: Vec<String>,
    /// When set, every search answers exactly these peers: a captured corpus search, replayed.
    replay: Option<Vec<PeerAnswer>>,
    /// Whether responses are readable before the search finishes. slskd 0.26 does not expose them; a streaming test
    /// opts in.
    expose_responses: bool,
    /// How many `responses` reads still answer empty after the search completed: slskd writes the answers a moment
    /// after the complete flag.
    response_lag: u32,
    transfer_polls_to_complete: u32,
    /// How long one transfer poll takes, so a test can prove the monitor overlaps them.
    poll_pause: Duration,
    polls_in_flight: usize,
    max_polls_in_flight: usize,
    downloads: HashMap<Download, FakeDownload>,
}

/// One file slskd was asked for. It stays listed once finished, as slskd's own rows do.
#[derive(Debug)]
struct FakeDownload {
    size: u64,
    polls: u32,
}

impl FakeDownload {
    fn state(&self, polls_to_complete: u32) -> TransferState {
        if self.polls >= polls_to_complete {
            TransferState::Completed
        } else if self.polls == 0 {
            TransferState::QueuedAtPeer {
                since: Timestamp(0),
            }
        } else {
            TransferState::InProgress {
                bytes: u64::from(self.polls) * 1_000_000,
            }
        }
    }
}

#[derive(Debug, Clone)]
struct FakeSearch {
    text: String,
    polls: u32,
    response_limit: usize,
    /// `None` while running.
    ended: Option<&'static str>,
    answers: Vec<PeerAnswer>,
}

impl Default for FakeSlskd {
    fn default() -> Self {
        Self {
            state: Mutex::new(FakeSlskdState {
                up: true,
                logged_in: true,
                stuck_disconnecting: false,
                peers: Vec::new(),
                searches: HashMap::new(),
                polls_to_finish: 1,
                held: false,
                rate_limited_starts: 0,
                errored_searches: 0,
                failures: VecDeque::new(),
                requests: Vec::new(),
                stalled_peers: HashSet::new(),
                offline_peers: HashSet::new(),
                non_sharer_peers: HashSet::new(),
                queue_timeout_peers: HashSet::new(),
                transfers_stay_requested: false,
                silenced: Vec::new(),
                replay: None,
                expose_responses: false,
                response_lag: 0,
                transfer_polls_to_complete: 2,
                poll_pause: Duration::ZERO,
                polls_in_flight: 0,
                max_polls_in_flight: 0,
                downloads: HashMap::new(),
            }),
            sink: Mutex::new(DownloadSink::default()),
        }
    }
}

impl FakeSlskd {
    /// Where a completed request writes its file in a scenario (the in-memory library).
    pub fn write_downloads_into(
        &self,
        library: Arc<crate::library::FakeLibraryFs>,
        downloads: PathBuf,
    ) {
        self.sink
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .destination = Some((library, downloads));
    }

    /// Makes a completed transfer land only `bytes` of its file in the downloads folder: slskd says "Completed" while
    /// it is still copying out of its incomplete folder. `finish_copies` lands the rest.
    pub fn hold_completed_copy_at(&self, bytes: usize) {
        self.sink
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .held_bytes = Some(bytes);
    }

    /// Finishes every held copy at its announced size, and lets later completions land whole.
    pub fn finish_copies(&self) {
        self.sink
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .finish_copies();
    }

    fn state(&self) -> MutexGuard<'_, FakeSlskdState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A peer joins (or replaces the peer of the same name).
    pub fn add_peer(&self, peer: FakePeer) {
        let mut state = self.state();
        state.peers.retain(|known| known.name != peer.name);
        state.peers.push(peer);
    }

    /// Every peer, in the order they joined.
    pub fn peers(&self) -> Vec<FakePeer> {
        self.state().peers.clone()
    }

    /// Changes the named peer. `false` when no peer has that name.
    pub fn update_peer(&self, name: &str, change: impl FnOnce(&mut FakePeer)) -> bool {
        let mut state = self.state();
        let Some(peer) = state.peers.iter_mut().find(|peer| peer.name.0 == name) else {
            return false;
        };
        change(peer);
        true
    }

    pub fn set_online(&self, peer: &str, online: bool) {
        for known in self
            .state()
            .peers
            .iter_mut()
            .filter(|known| known.name.0 == peer)
        {
            known.online = online;
        }
    }

    pub fn set_logged_in(&self, logged_in: bool) {
        self.state().logged_in = logged_in;
    }

    /// Logged out in the wedged state a torn-down disconnect leaves behind: `Disconnecting`, with no retry.
    pub fn set_stuck_disconnecting(&self, stuck: bool) {
        self.state().stuck_disconnecting = stuck;
    }

    /// Down: every request is unreachable, as when the process is gone.
    pub fn set_up(&self, up: bool) {
        self.state().up = up;
    }

    /// Answer every search with exactly these peers, as a captured corpus search did. The answers are replayed
    /// verbatim, whole folders included, instead of `FakePeer`'s word-by-word matching.
    pub fn replay(&self, answers: Vec<PeerAnswer>) {
        self.state().replay = Some(answers);
    }

    /// Make the network answer nothing to any search whose text contains `text`, as it does for some phrases.
    pub fn silence_query(&self, text: &str) {
        self.state().silenced.push(fold(text));
    }

    pub fn set_polls_to_finish(&self, polls: u32) {
        self.state().polls_to_finish = polls.max(1);
    }

    /// Serve responses before the search finishes, as a future slskd might: the page's "filling in" path.
    pub fn expose_responses_while_running(&self) {
        self.state().expose_responses = true;
    }

    /// Answer empty for this many `responses` reads after completion, as slskd 0.26 does for a moment.
    pub fn lag_responses_after_completion(&self, reads: u32) {
        self.state().response_lag = reads;
    }

    /// Searches started from now on stay in progress until `release_searches`.
    pub fn hold_searches(&self) {
        self.state().held = true;
    }

    /// Running searches finish on their next poll, and later ones run normally.
    pub fn release_searches(&self) {
        self.state().held = false;
    }

    /// The next `count` search starts answer 429.
    pub fn rate_limit_starts(&self, count: u32) {
        self.state().rate_limited_starts = count;
    }

    /// The next request fails with `error`, whatever it is.
    pub fn fail_next(&self, error: SlskdError) {
        self.state().failures.push_back(error);
    }

    /// The next search starts, then loses its Soulseek connection on the way.
    pub fn break_next_search(&self) {
        self.state().errored_searches += 1;
    }

    /// Downloads from this peer report stalled on enqueue, as when a transfer never moves.
    pub fn fail_downloads_from(&self, peer: &str) {
        self.state().stalled_peers.insert(PeerName::from(peer));
    }

    /// Downloads from this peer answer as if the peer were offline (R5: skip, not source rejection).
    pub fn offline_downloads_from(&self, peer: &str) {
        self.state().offline_peers.insert(PeerName::from(peer));
    }

    /// Downloads from this peer time out in its queue, as when the user waited past the limit (S7, row 9.2).
    pub fn time_out_downloads_from(&self, peer: &str) {
        self.state()
            .queue_timeout_peers
            .insert(PeerName::from(peer));
    }

    /// Downloads from this peer refuse non-sharers (S4b).
    pub fn refuse_non_sharers_from(&self, peer: &str) {
        self.state().non_sharer_peers.insert(PeerName::from(peer));
    }

    /// When true, enqueue returns `QueuedAtPeer` and `poll_transfer` drives progress (M3-U3 monitor).
    /// How many polls a download takes to finish; it lands in the downloads folder on the last one.
    pub fn set_transfer_polls_to_complete(&self, polls: u32) {
        self.state().transfer_polls_to_complete = polls.max(1);
    }

    /// Makes every transfer poll take `pause`, so a test can tell an overlapped poll wave from a sequential one.
    pub fn set_poll_pause(&self, pause: Duration) {
        self.state().poll_pause = pause;
    }

    /// The most transfer polls slskd ever had in flight at once.
    pub fn max_polls_in_flight(&self) -> usize {
        self.state().max_polls_in_flight
    }

    /// Registers a download slskd will report on without a `request_download` call (monitor unit tests).
    /// A download slskd already has, for a test that starts from a stored transfer instead of a request.
    pub fn start_download(&self, transfer: &TransferId, peer: &PeerName, remote_path: &str) {
        self.state().downloads.insert(
            Download {
                transfer: transfer.clone(),
                peer: peer.clone(),
                remote_path: remote_path.to_owned(),
            },
            FakeDownload { size: 1, polls: 0 },
        );
    }

    pub fn hold_transfers_as_requested(&self) {
        self.state().transfers_stay_requested = true;
    }

    pub fn allow_downloads_from(&self, peer: &str) {
        let name = PeerName::from(peer);
        let mut state = self.state();
        state.stalled_peers.remove(&name);
        state.offline_peers.remove(&name);
        state.non_sharer_peers.remove(&name);
    }

    /// Every request so far: `"server"`, `"start daft punk"`, `"poll daft punk"`, `"stop …"`, `"responses …"`,
    /// `"delete …"`, naming searches by their text.
    pub fn requests(&self) -> Vec<String> {
        self.state().requests.clone()
    }

    /// Texts of the searches still in progress, sorted.
    pub fn running(&self) -> Vec<String> {
        let mut texts: Vec<String> = self
            .state()
            .searches
            .values()
            .filter(|search| search.ended.is_none())
            .map(|search| search.text.clone())
            .collect();
        texts.sort();
        texts
    }

    /// Texts of the searches slskd still holds, sorted: what a job left behind.
    pub fn searches(&self) -> Vec<String> {
        let mut texts: Vec<String> = self
            .state()
            .searches
            .values()
            .map(|search| search.text.clone())
            .collect();
        texts.sort();
        texts
    }

    fn begin(&self, request: String) -> Result<MutexGuard<'_, FakeSlskdState>, SlskdError> {
        let mut state = self.state();
        state.requests.push(request);
        if !state.up {
            return Err(SlskdError::Unreachable("connection refused".into()));
        }
        if let Some(error) = state.failures.pop_front() {
            return Err(error);
        }
        Ok(state)
    }

    fn named(&self, verb: &str, id: &SearchId) -> String {
        let text = self
            .state()
            .searches
            .get(id)
            .map_or_else(|| id.to_string(), |search| search.text.clone());
        format!("{verb} {text}")
    }
}

impl FakeSlskdState {
    fn search(&mut self, id: &SearchId) -> Result<&mut FakeSearch, SlskdError> {
        self.searches
            .get_mut(id)
            .ok_or_else(|| SlskdError::NotFound {
                what: format!("search {id}"),
                reason: String::new(),
            })
    }

    fn answers(&self, text: &str, limit: usize) -> Vec<PeerAnswer> {
        if let Some(replay) = &self.replay {
            return replay.iter().take(limit).cloned().collect();
        }
        let folded = fold(text);
        if self
            .silenced
            .iter()
            .any(|phrase| !phrase.is_empty() && folded.contains(phrase))
        {
            return Vec::new();
        }
        let words: Vec<String> = text
            .split_whitespace()
            .map(|word| {
                let folded = fold(word);
                if word.starts_with('*') {
                    format!("*{folded}")
                } else {
                    folded
                }
            })
            .filter(|word| !word.is_empty())
            .collect();
        self.peers
            .iter()
            .filter_map(|peer| peer.answer(&words))
            .take(limit)
            .collect()
    }
}

impl FakeSearch {
    fn progress(&self) -> SearchProgress {
        let files = self
            .answers
            .iter()
            .map(|answer| answer.files.len())
            .sum::<usize>();
        let (responses, files) = if self.ended == Some("Completed, Errored") {
            (0, 0)
        } else {
            (self.answers.len(), files)
        };
        SearchProgress {
            complete: self.ended.is_some(),
            state: self.ended.unwrap_or("InProgress").to_owned(),
            responses: u32::try_from(responses).unwrap_or(u32::MAX),
            files: u32::try_from(files).unwrap_or(u32::MAX),
        }
    }
}

impl Slskd for FakeSlskd {
    async fn server(&self) -> Result<ServerStatus, SlskdError> {
        let state = self.begin("server".to_owned())?;
        Ok(if state.logged_in {
            ServerStatus {
                connected: true,
                logged_in: true,
                signing_in: false,
                state: "Connected, LoggedIn".into(),
            }
        } else if state.stuck_disconnecting {
            ServerStatus {
                connected: false,
                logged_in: false,
                signing_in: false,
                state: "Disconnecting".into(),
            }
        } else {
            ServerStatus {
                connected: false,
                logged_in: false,
                signing_in: false,
                state: "None".into(),
            }
        })
    }

    async fn reconnect(&self) -> Result<(), SlskdError> {
        let mut state = self.begin("reconnect".to_owned())?;
        // slskd's `PUT /server` starts the watchdog and moves the link out of the stuck state.
        state.stuck_disconnecting = false;
        Ok(())
    }

    async fn start_search(&self, request: &SearchRequest) -> Result<(), SlskdError> {
        let mut state = self.begin(format!("start {}", request.text))?;
        if request.text.trim().is_empty() {
            return Err(SlskdError::Refused(BLANK_QUERY.into()));
        }
        if state.searches.contains_key(&request.id) {
            return Err(SlskdError::Unreachable(REUSED_ID.into()));
        }
        if state.rate_limited_starts > 0 {
            state.rate_limited_starts -= 1;
            return Err(SlskdError::RateLimited);
        }
        let limit = usize::try_from(request.response_limit).unwrap_or(usize::MAX);
        let mut search = FakeSearch {
            text: request.text.clone(),
            polls: 0,
            response_limit: limit,
            ended: None,
            answers: Vec::new(),
        };
        if !state.logged_in {
            // slskd keeps the refused search, finished, until it is deleted.
            search.ended = Some("Completed, Errored");
            state.searches.insert(request.id.clone(), search);
            return Err(SlskdError::NotLoggedIn(NOT_LOGGED_IN.into()));
        }
        if state.errored_searches > 0 {
            state.errored_searches -= 1;
            search.ended = Some("Completed, Errored");
        }
        search.answers = state.answers(&request.text, limit);
        state.searches.insert(request.id.clone(), search);
        Ok(())
    }

    async fn search(&self, id: &SearchId) -> Result<SearchProgress, SlskdError> {
        let request = self.named("poll", id);
        let mut state = self.begin(request)?;
        let (held, polls_to_finish) = (state.held, state.polls_to_finish);
        let search = state.search(id)?;
        if search.ended.is_none() {
            search.polls += 1;
            if !held && search.polls >= polls_to_finish {
                search.ended = Some("Completed, TimedOut");
            }
        }
        Ok(search.progress())
    }

    async fn stop_search(&self, id: &SearchId) -> Result<(), SlskdError> {
        let request = self.named("stop", id);
        let mut state = self.begin(request)?;
        let search = state.search(id)?;
        search.ended.get_or_insert("Completed, Cancelled");
        Ok(())
    }

    async fn responses(&self, id: &SearchId) -> Result<Vec<PeerAnswer>, SlskdError> {
        let request = self.named("responses", id);
        let mut state = self.begin(request)?;
        let expose = state.expose_responses;
        let lag = state.response_lag;
        let search = state.search(id)?;
        let ended = search.ended;
        if ended.is_none() && !expose {
            return Ok(Vec::new());
        }
        let answers: Vec<PeerAnswer> = if ended == Some("Completed, Errored") {
            Vec::new()
        } else {
            search
                .answers
                .iter()
                .take(search.response_limit)
                .cloned()
                .collect()
        };
        if ended.is_some() && lag > 0 {
            state.response_lag -= 1;
            return Ok(Vec::new());
        }
        Ok(answers)
    }

    async fn delete_search(&self, id: &SearchId) -> Result<(), SlskdError> {
        let request = self.named("delete", id);
        let mut state = self.begin(request)?;
        state
            .searches
            .remove(id)
            .map(drop)
            .ok_or_else(|| SlskdError::NotFound {
                what: format!("search {id}"),
                reason: String::new(),
            })
    }

    async fn request_download(
        &self,
        transfer: &TransferId,
        peer: &PeerName,
        remote_path: &str,
        size: u64,
    ) -> Result<TransferState, SlskdError> {
        let mut state = self.begin(format!("download {} {}", peer.0, remote_path))?;
        if state.stalled_peers.contains(peer) {
            return Ok(TransferState::Failed(FailureReason::Stalled));
        }
        if state.offline_peers.contains(peer) {
            return Ok(TransferState::Failed(FailureReason::PeerOffline));
        }
        if state.non_sharer_peers.contains(peer) {
            return Ok(TransferState::Failed(FailureReason::PeerRefusedNonSharer));
        }
        if state.queue_timeout_peers.contains(peer) {
            return Ok(TransferState::Failed(FailureReason::QueueTimeout));
        }
        let asked = Download {
            transfer: transfer.clone(),
            peer: peer.clone(),
            remote_path: remote_path.to_owned(),
        };
        let polls_to_complete = state.transfer_polls_to_complete;
        if let Some(running) = state.downloads.get(&asked) {
            let now = running.state(polls_to_complete);
            if now != TransferState::Completed {
                return Ok(now);
            }
        }
        // The adapter stops the download this one replaces, so a transfer id never runs twice.
        state.downloads.retain(|old, _| old.transfer != *transfer);
        state
            .downloads
            .insert(asked, FakeDownload { size, polls: 0 });
        Ok(TransferState::QueuedAtPeer {
            since: Timestamp(0),
        })
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "test fake: the pause is what lets a test see whether polls overlap"
    )]
    async fn poll_transfer(
        &self,
        download: &Download,
    ) -> Result<Option<TransferState>, SlskdError> {
        let pause = {
            let mut state = self.begin(format!("poll transfer {}", download.transfer.0))?;
            state.polls_in_flight = state.polls_in_flight.saturating_add(1);
            state.max_polls_in_flight = state.max_polls_in_flight.max(state.polls_in_flight);
            state.poll_pause
        };
        // The lock is released across the wait: holding it would serialize the polls this pause exists to measure.
        if !pause.is_zero() {
            tokio::time::sleep(pause).await;
        }
        let mut state = self.state();
        state.polls_in_flight = state.polls_in_flight.saturating_sub(1);
        let polls_to_complete = state.transfer_polls_to_complete;
        let stay_requested = state.transfers_stay_requested;
        let Some(running) = state.downloads.get_mut(download) else {
            return Ok(None);
        };
        if stay_requested {
            return Ok(Some(TransferState::Requested));
        }
        let before = running.state(polls_to_complete);
        running.polls = running.polls.saturating_add(1);
        let now = running.state(polls_to_complete);
        let size = running.size;
        drop(state);
        if now == TransferState::Completed && before != now {
            self.sink
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .land(download, size);
        }
        Ok(Some(now))
    }

    /// Cancel drops the download: slskd stops tracking it, so polling afterwards finds nothing.
    async fn cancel_transfer(&self, download: &Download) -> Result<(), SlskdError> {
        let mut state = self.begin(format!("cancel transfer {}", download.transfer.0))?;
        state.downloads.remove(download);
        Ok(())
    }
}
