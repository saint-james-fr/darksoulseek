//! `HttpSlskd` against a local server answering with recorded and built slskd payloads (see
//! `fixtures/slskd/README.md`).
#![cfg(test)]

use std::net::TcpListener;
use std::time::Duration;

use domain::PeerName;
use dss_core::jobs::JobId;
use dss_core::slskd::{
    HttpSlskd, SearchId, SearchProgress, SearchRequest, ServerStatus, Slskd, SlskdApiKey,
    SlskdError,
};
use reqwest::Url;
use wiremock::matchers::{body_json, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const KEY: &str = "contract-key";

fn fixture(name: &str) -> String {
    let file = format!("{}/tests/fixtures/slskd/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(&file).unwrap_or_else(|error| panic!("{file}: {error}"))
}

fn json(status: u16, name: &str) -> ResponseTemplate {
    ResponseTemplate::new(status).set_body_raw(fixture(name), "application/json; charset=utf-8")
}

fn slskd(server: &MockServer) -> HttpSlskd {
    HttpSlskd::new(Url::parse(&server.uri()).unwrap(), &SlskdApiKey::new(KEY)).unwrap()
}

fn download(transfer: &domain::TransferId, remote_path: &str) -> domain::Download {
    domain::Download {
        transfer: transfer.clone(),
        peer: "peer".into(),
        remote_path: remote_path.to_owned(),
    }
}

fn id() -> SearchId {
    SearchId::new(JobId(7), 1, 0)
}

async fn answering(response: ResponseTemplate) -> (MockServer, HttpSlskd) {
    let server = MockServer::start().await;
    Mock::given(wiremock::matchers::any())
        .respond_with(response)
        .mount(&server)
        .await;
    let slskd = slskd(&server);
    (server, slskd)
}

#[tokio::test]
async fn server_state_is_read_with_the_api_key() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/v0/server"))
        .and(header("x-api-key", KEY))
        .respond_with(json(200, "server_logged_out.json"))
        .expect(1)
        .mount(&server)
        .await;

    assert_eq!(
        slskd(&server).server().await.unwrap(),
        ServerStatus {
            connected: false,
            logged_in: false,
            signing_in: false,
            state: "None".into()
        }
    );
}

#[tokio::test]
async fn a_logged_in_server_says_so() {
    let (_server, slskd) = answering(json(200, "server_logged_in.json")).await;
    let status = slskd.server().await.unwrap();
    assert!(status.connected && status.logged_in && !status.signing_in);
    assert_eq!(status.state, "Connected, LoggedIn");
}

/// The `slskd-runtime` golden: a link on its way up is signing in, one being torn down is not.
#[tokio::test]
async fn signing_in_is_read_from_the_link_flags() {
    let cases = [
        (
            r#"{"state":"Connecting","isConnecting":true,"isTransitioning":true}"#,
            true,
        ),
        (
            r#"{"state":"Connected, LoggingIn","isConnected":true,"isLoggingIn":true}"#,
            true,
        ),
        (r#"{"state":"Disconnecting","isTransitioning":true}"#, false),
        (r#"{"state":"Disconnected","isTransitioning":false}"#, false),
        (
            r#"{"state":"Connected, LoggedIn","isConnected":true,"isLoggedIn":true,"isTransitioning":true}"#,
            false,
        ),
    ];
    for (body, signing_in) in cases {
        let (_server, slskd) =
            answering(ResponseTemplate::new(200).set_body_raw(body, "application/json")).await;
        assert_eq!(
            slskd.server().await.unwrap().signing_in,
            signing_in,
            "{body}"
        );
    }
}

#[tokio::test]
async fn a_search_starts_with_its_id_and_a_timeout_in_milliseconds() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/v0/searches"))
        .and(header("x-api-key", KEY))
        .and(body_json(serde_json::json!({
            "id": "00000001-0000-4000-8000-000000000007",
            "searchText": "daft punk discovery",
            "searchTimeout": 15_000,
            "responseLimit": 100,
            "fileLimit": 10_000,
            "filterResponses": false
        })))
        .respond_with(ResponseTemplate::new(200))
        .expect(1)
        .mount(&server)
        .await;
    let request = SearchRequest {
        id: id(),
        text: "daft punk discovery".into(),
        idle_timeout: Duration::from_secs(15),
        response_limit: 100,
        file_limit: 10_000,
    };

    slskd(&server).start_search(&request).await.unwrap();
}

#[tokio::test]
async fn search_progress_reads_state_and_counts() {
    let cases = [
        (
            "search_in_progress.json",
            SearchProgress {
                complete: false,
                state: "InProgress".into(),
                responses: 2,
                files: 4,
            },
        ),
        (
            "search_completed.json",
            SearchProgress {
                complete: true,
                state: "Completed, TimedOut".into(),
                responses: 2,
                files: 4,
            },
        ),
        (
            "search_refused_logged_out.json",
            SearchProgress {
                complete: true,
                state: "Completed, Errored".into(),
                responses: 0,
                files: 0,
            },
        ),
    ];
    for (name, expected) in cases {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path(format!("/api/v0/searches/{}", id())))
            .respond_with(json(200, name))
            .mount(&server)
            .await;
        assert_eq!(
            slskd(&server).search(&id()).await.unwrap(),
            expected,
            "{name}"
        );
    }
}

#[tokio::test]
async fn responses_become_peer_answers_with_locked_files_marked() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(format!("/api/v0/searches/{}/responses", id())))
        .respond_with(json(200, "responses.json"))
        .mount(&server)
        .await;

    let answers = slskd(&server).responses(&id()).await.unwrap();

    assert_eq!(answers.len(), 2);
    let flac = &answers[0];
    assert_eq!(flac.peer, PeerName::from("flac-keeper"));
    assert!(flac.free_slot);
    assert_eq!((flac.upload_speed, flac.queue_length), (2_365_440, 0));
    let locked: Vec<(&str, bool)> = flac
        .files
        .iter()
        .map(|file| {
            (
                file.path.rsplit('\\').next().unwrap_or_default(),
                file.locked,
            )
        })
        .collect();
    assert_eq!(
        locked,
        [
            ("01 - One More Time.flac", false),
            ("02 - Aerodynamic.flac", false),
            ("cover.jpg", false),
            ("03 - Digital Love.flac", true),
        ]
    );
    assert_eq!(flac.files[0].extension, "");
    assert_eq!(flac.files[0].bit_rate, None);
    assert_eq!(flac.files[0].length_secs, Some(320));
    let mp3 = &answers[1];
    assert_eq!(mp3.peer, PeerName::from("mp3 sharer"));
    assert_eq!(mp3.files[0].bit_rate, Some(320));
    assert_eq!(mp3.queue_length, 14);
}

#[tokio::test]
async fn a_peer_answer_it_cannot_read_is_skipped_and_nulls_read_as_defaults() {
    let body = r#"[
        { "files": [] },
        { "username": "odd", "files": null, "lockedFiles": null, "hasFreeUploadSlot": null,
          "queueLength": null, "uploadSpeed": null },
        { "username": "kept", "files": [{ "filename": "a\\b.flac", "size": null, "extension": null,
          "bitRate": null, "bitDepth": null, "sampleRate": null, "length": null }] }
    ]"#;
    let (_server, slskd) =
        answering(ResponseTemplate::new(200).set_body_raw(body, "application/json")).await;

    let answers = slskd.responses(&id()).await.unwrap();

    let peers: Vec<&str> = answers
        .iter()
        .map(|answer| answer.peer.0.as_str())
        .collect();
    assert_eq!(peers, ["odd", "kept"]);
    assert!(answers[0].files.is_empty());
    assert_eq!(answers[1].files[0].size, 0);
}

#[tokio::test]
async fn stop_and_delete_use_put_and_delete_on_the_search() {
    let server = MockServer::start().await;
    let search = format!("/api/v0/searches/{}", id());
    Mock::given(method("PUT"))
        .and(path(search.clone()))
        .respond_with(ResponseTemplate::new(200))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("DELETE"))
        .and(path(search))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&server)
        .await;
    let slskd = slskd(&server);

    slskd.stop_search(&id()).await.unwrap();
    slskd.delete_search(&id()).await.unwrap();
}

#[tokio::test]
async fn statuses_map_to_errors_the_runner_can_act_on() {
    let not_found = || SlskdError::NotFound {
        what: format!("search {}", id()),
        reason: String::new(),
    };
    let cases = [
        (ResponseTemplate::new(401), SlskdError::Unauthorized),
        (ResponseTemplate::new(404), not_found()),
        (ResponseTemplate::new(429), SlskdError::RateLimited),
        (
            json(409, "start_search_logged_out_409.json"),
            SlskdError::NotLoggedIn(
                "The server connection must be connected and logged in to perform a search \
                 (currently: Disconnected)"
                    .into(),
            ),
        ),
        (
            json(400, "start_search_blank_400.json"),
            SlskdError::Refused(
                "The field SearchText can not be null, empty, or consist of only whitespace".into(),
            ),
        ),
        (
            ResponseTemplate::new(409),
            SlskdError::Refused(format!("search {}: HTTP 409 Conflict", id())),
        ),
    ];
    for (response, expected) in cases {
        let (_server, slskd) = answering(response).await;
        assert_eq!(slskd.search(&id()).await.unwrap_err(), expected);
    }
}

#[tokio::test]
async fn server_errors_are_unreachable_with_slskds_words_and_bad_bodies_malformed() {
    let (_server, slskd) = answering(json(500, "start_search_reused_id_500.json")).await;
    let error = slskd.search(&id()).await.unwrap_err();
    assert!(
        matches!(&error, SlskdError::Unreachable(text) if text.contains("saving the entity")),
        "{error:?}"
    );

    let (_server, slskd) =
        answering(ResponseTemplate::new(200).set_body_raw("<html>", "text/html")).await;
    let error = slskd.server().await.unwrap_err();
    assert!(matches!(error, SlskdError::Malformed(_)), "{error:?}");
}

#[tokio::test]
async fn a_closed_port_is_unreachable() {
    let port = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let base = Url::parse(&format!("http://127.0.0.1:{port}")).unwrap();
    let slskd = HttpSlskd::new(base, &SlskdApiKey::new(KEY)).unwrap();

    let error = slskd.server().await.unwrap_err();
    assert!(matches!(error, SlskdError::Unreachable(_)), "{error:?}");
}

#[tokio::test]
async fn a_base_url_with_a_path_keeps_it() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/slskd/api/v0/server"))
        .respond_with(json(200, "server_logged_in.json"))
        .expect(1)
        .mount(&server)
        .await;
    let base = Url::parse(&format!("{}/slskd/", server.uri())).unwrap();
    let slskd = HttpSlskd::new(base, &SlskdApiKey::new(KEY)).unwrap();

    slskd.server().await.unwrap();
}

#[tokio::test]
async fn search_starts_go_out_one_at_a_time() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_delay(Duration::from_millis(150)))
        .expect(2)
        .mount(&server)
        .await;
    let slskd = slskd(&server);
    let first = SearchRequest {
        id: SearchId::new(JobId(1), 1, 0),
        text: "first".into(),
        idle_timeout: Duration::from_secs(5),
        response_limit: 100,
        file_limit: 100,
    };
    let second = SearchRequest {
        id: SearchId::new(JobId(2), 1, 0),
        text: "second".into(),
        ..first.clone()
    };

    #[expect(
        clippy::disallowed_methods,
        reason = "measures wall time against the mock server's real delay"
    )]
    let started = std::time::Instant::now();
    let (a, b) = tokio::join!(slskd.start_search(&first), slskd.start_search(&second));
    a.unwrap();
    b.unwrap();

    assert!(
        started.elapsed() >= Duration::from_millis(300),
        "the two starts overlapped"
    );
}

#[tokio::test]
async fn a_peer_connection_failure_is_a_peer_offline_transfer() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/v0/transfers/downloads/batches"))
        .respond_with(ResponseTemplate::new(500).set_body_string(
            "Failed to connect to user peer: Failed to establish a direct or indirect message connection to peer \
             (203.0.113.7:51039)",
        ))
        .mount(&server)
        .await;

    let state = slskd(&server)
        .request_download(
            &domain::TransferId("2291:A".into()),
            &PeerName("peer".into()),
            "Music\\peer\\01.flac",
            47_000_000,
        )
        .await
        .unwrap();

    assert_eq!(
        state,
        domain::TransferState::Failed(domain::FailureReason::PeerOffline)
    );
}

#[tokio::test]
async fn enqueue_404_offline_is_peer_offline_not_missing_api() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/v0/transfers/downloads/batches"))
        .respond_with(
            ResponseTemplate::new(404).set_body_string(r#""User peer appears to be offline""#),
        )
        .mount(&server)
        .await;

    let state = slskd(&server)
        .request_download(
            &domain::TransferId("2291:A".into()),
            &PeerName("peer".into()),
            "Music\\peer\\01.flac",
            47_000_000,
        )
        .await
        .unwrap();

    assert_eq!(
        state,
        domain::TransferState::Failed(domain::FailureReason::PeerOffline)
    );
}

#[tokio::test]
async fn enqueue_404_without_offline_reason_stays_not_found() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/v0/transfers/downloads/batches"))
        .respond_with(ResponseTemplate::new(404))
        .mount(&server)
        .await;

    let error = slskd(&server)
        .request_download(
            &domain::TransferId("2291:A".into()),
            &PeerName("peer".into()),
            "Music\\peer\\01.flac",
            47_000_000,
        )
        .await
        .unwrap_err();

    assert!(matches!(
        error,
        SlskdError::NotFound {
            what,
            ..
        } if what == "enqueue download batch"
    ));
}

#[tokio::test]
async fn already_in_progress_attaches_the_existing_batch() {
    let server = MockServer::start().await;
    let remote_path = "Music\\peer\\01.flac";
    let batch_id = "aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee";
    Mock::given(method("POST"))
        .and(path("/api/v0/transfers/downloads/batches"))
        .respond_with(ResponseTemplate::new(404).set_body_string("Already in progress"))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v0/transfers/downloads"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(serde_json::json!([{
                "username": "peer",
                "directories": [{
                    "files": [{
                        "batchId": batch_id,
                        "filename": remote_path,
                        "state": "InProgress",
                        "bytesTransferred": 99
                    }]
                }]
            }])),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!(
            "/api/v0/transfers/downloads/batches/{batch_id}"
        )))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "transfers": [{
                "filename": remote_path,
                "state": "InProgress",
                "bytesTransferred": 150
            }]
        })))
        .mount(&server)
        .await;

    let slskd = slskd(&server);
    let transfer = domain::TransferId("2291:A".into());
    let state = slskd
        .request_download(&transfer, &PeerName("peer".into()), remote_path, 47_000_000)
        .await
        .unwrap();
    assert_eq!(
        state,
        domain::TransferState::InProgress { bytes: 99 },
        "attach returns the listed row's state"
    );
    assert_eq!(
        slskd
            .poll_transfer(&download(&transfer, remote_path))
            .await
            .unwrap(),
        Some(domain::TransferState::InProgress { bytes: 150 }),
        "TrackedDownload must be set so the monitor can poll"
    );
}

#[tokio::test]
async fn enqueue_and_poll_a_download_batch() {
    let server = MockServer::start().await;
    let remote_path = "Music\\peer\\Album\\01.flac";
    let batch_id = "transfer-1";
    // The real failure this guards: slskd answered a batch without its `id`, and the app treated a successful
    // enqueue as unreadable. It polls with the id it generated, so the field is not required.
    let enqueue = serde_json::json!({
        "batch": {
            "transfers": [{ "filename": remote_path, "state": "Queued", "bytesTransferred": 0 }]
        },
        "failures": []
    });
    Mock::given(method("POST"))
        .and(path("/api/v0/transfers/downloads/batches"))
        .respond_with(ResponseTemplate::new(200).set_body_json(&enqueue))
        .mount(&server)
        .await;
    let in_progress = serde_json::json!({
        "id": batch_id,
        "transfers": [{
            "id": "0f0e0d0c-0b0a-4908-8706-050403020100",
            "filename": remote_path,
            "state": "InProgress",
            "bytesTransferred": 1024
        }]
    });
    // The batch id slskd receives is a GUID, not the app's transfer id: slskd refuses anything else.
    Mock::given(method("GET"))
        .and(wiremock::matchers::path_regex(
            r"^/api/v0/transfers/downloads/batches/[0-9a-f-]{36}$",
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(&in_progress))
        .mount(&server)
        .await;

    let slskd = slskd(&server);
    let transfer = domain::TransferId(batch_id.into());
    let state = slskd
        .request_download(&transfer, &PeerName("peer".into()), remote_path, 47_000_000)
        .await
        .unwrap();
    assert!(matches!(state, domain::TransferState::QueuedAtPeer { .. }));

    let post = server
        .received_requests()
        .await
        .unwrap()
        .into_iter()
        .find(|request| request.method == wiremock::http::Method::POST)
        .expect("the enqueue request");
    #[expect(
        clippy::disallowed_types,
        reason = "asserting on the untyped body the adapter sends"
    )]
    let body: serde_json::Value = serde_json::from_slice(&post.body).unwrap();
    let id = body["id"].as_str().expect("an id");
    assert_eq!(id.len(), 36, "a GUID, which slskd validates: {id}");
    assert!(
        id.chars().enumerate().all(|(index, character)| {
            if [8, 13, 18, 23].contains(&index) {
                character == '-'
            } else {
                character.is_ascii_hexdigit()
            }
        }),
        "not a GUID: {id}"
    );
    assert_eq!(
        body["options"]["destination"].as_str(),
        Some("rebuild-transfer-1"),
        "the download folder is derived from the transfer id, so filing can find it"
    );
    assert_eq!(
        body["options"]["externalId"].as_str(),
        Some("rebuild-transfer-1")
    );

    let polled = slskd
        .poll_transfer(&download(&transfer, remote_path))
        .await
        .unwrap()
        .unwrap();
    assert!(matches!(
        polled,
        domain::TransferState::InProgress { bytes: 1024 }
    ));

    // slskd cancels a file by the file's own id; given the batch's, it answers 204 and keeps downloading.
    slskd
        .cancel_transfer(&download(&transfer, remote_path))
        .await
        .unwrap();
    let requests = server.received_requests().await.unwrap();
    let delete = requests
        .iter()
        .find(|request| request.method == wiremock::http::Method::DELETE)
        .expect("the cancel request");
    assert_eq!(
        delete.url.path(),
        "/api/v0/transfers/downloads/peer/0f0e0d0c-0b0a-4908-8706-050403020100"
    );
}

/// A failover keeps the transfer id. The next peer used to be answered with the previous peer's failure, without
/// being asked: one failed source used up all the others within a second.
#[tokio::test]
async fn a_failover_asks_the_next_peer_instead_of_repeating_the_old_failure() {
    let server = MockServer::start().await;
    let remote_path = "Music\\Album\\01.flac";
    Mock::given(method("POST"))
        .and(path("/api/v0/transfers/downloads/batches"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "batch": { "transfers": [] },
            "failures": []
        })))
        .expect(3)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "transfers": [{
                "filename": remote_path,
                "state": "Completed, Errored",
                "bytesTransferred": 0
            }]
        })))
        .mount(&server)
        .await;

    let slskd = slskd(&server);
    let transfer = domain::TransferId("908:A1".into());
    // The last request repeats the second one: asking again after a failure is a new download as well.
    for peer in ["first", "second", "second"] {
        let state = slskd
            .request_download(&transfer, &PeerName(peer.into()), remote_path, 47_000_000)
            .await
            .unwrap();
        assert!(
            matches!(state, domain::TransferState::QueuedAtPeer { .. }),
            "{peer} was not asked: {state:?}"
        );
    }
}

const TRACK: &str = "Music\\peer\\Album\\01.flac";

/// slskd as a new client finds it after a restart: `rows` are its downloads, and every batch holds the live one.
#[expect(clippy::disallowed_types, reason = "the stub's untyped slskd rows")]
async fn engine_that_kept_downloading(rows: serde_json::Value) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/v0/transfers/downloads"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(serde_json::json!([{
                "username": "peer",
                "directories": [{ "files": rows }]
            }])),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v0/transfers/downloads/batches/live"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(
                serde_json::json!({ "transfers": [row("live", "InProgress", 150)] }),
            ),
        )
        .mount(&server)
        .await;
    Mock::given(method("DELETE"))
        .respond_with(ResponseTemplate::new(204))
        .mount(&server)
        .await;
    server
}

#[expect(clippy::disallowed_types, reason = "the stub's untyped slskd rows")]
fn row(batch: &str, state: &str, bytes: u64) -> serde_json::Value {
    serde_json::json!({
        "id": format!("file-{batch}"),
        "batchId": batch,
        "filename": TRACK,
        "state": state,
        "bytesTransferred": bytes,
        "requestedAt": if batch == "live" { "2026-01-01T00:00:00" } else { "2026-01-02T00:00:00" },
    })
}

async fn deleted(server: &MockServer) -> Vec<String> {
    server
        .received_requests()
        .await
        .unwrap()
        .into_iter()
        .filter(|request| request.method == wiremock::http::Method::DELETE)
        .map(|request| request.url.path().rsplit('/').next().unwrap().to_owned())
        .collect()
}

#[tokio::test]
async fn a_new_client_finds_the_download_that_kept_running() {
    let server = engine_that_kept_downloading(serde_json::json!([
        row("live", "InProgress", 99),
        row("old", "Completed, Cancelled", 3),
    ]))
    .await;
    let slskd = slskd(&server);
    let wanted = download(&"1:A1".into(), TRACK);

    assert_eq!(
        slskd.poll_transfer(&wanted).await.unwrap(),
        Some(domain::TransferState::InProgress { bytes: 99 }),
        "the one under way, not a finished row of the same file"
    );
    assert_eq!(
        slskd.poll_transfer(&wanted).await.unwrap(),
        Some(domain::TransferState::InProgress { bytes: 150 }),
        "the next poll reads its batch"
    );
    assert_eq!(
        slskd
            .poll_transfer(&download(&"1:A1".into(), "Music\\peer\\other.flac"))
            .await
            .unwrap(),
        None,
        "a file slskd does not have stays unknown"
    );
}

#[tokio::test]
async fn a_new_client_cancels_the_download_that_kept_running() {
    let server = engine_that_kept_downloading(serde_json::json!([
        row("live", "InProgress", 99),
        row("old", "Completed, Succeeded", 100),
    ]))
    .await;

    slskd(&server)
        .cancel_transfer(&download(&"1:A1".into(), TRACK))
        .await
        .unwrap();

    assert_eq!(deleted(&server).await, ["file-live"]);
}

#[tokio::test]
async fn a_cancel_that_failed_still_reaches_slskd_when_it_is_retried() {
    let server = MockServer::start().await;
    Mock::given(method("DELETE"))
        .respond_with(ResponseTemplate::new(500))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    Mock::given(method("DELETE"))
        .respond_with(ResponseTemplate::new(204))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "batch": { "transfers": [] }, "failures": []
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(wiremock::matchers::path_regex("/batches/"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(serde_json::json!({ "transfers": [row("live", "InProgress", 7)] })),
        )
        .mount(&server)
        .await;
    let slskd = slskd(&server);
    let running = download(&"1:A1".into(), TRACK);
    slskd
        .request_download(&running.transfer, &running.peer, TRACK, 1)
        .await
        .unwrap();

    slskd.cancel_transfer(&running).await.unwrap_err();
    slskd.cancel_transfer(&running).await.unwrap();

    assert_eq!(deleted(&server).await, ["file-live", "file-live"]);
}

#[tokio::test]
async fn a_slow_poll_does_not_hold_up_the_others() {
    let server = MockServer::start().await;
    for (batch, delay) in [("slow", 20), ("fast", 0)] {
        let filename = format!("{batch}.flac");
        let file =
            serde_json::json!({ "batchId": batch, "filename": filename, "state": "InProgress" });
        Mock::given(method("GET"))
            .and(path(format!("/api/v0/transfers/downloads/batches/{batch}")))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_delay(Duration::from_secs(delay))
                    .set_body_json(serde_json::json!({ "transfers": [file] })),
            )
            .mount(&server)
            .await;
    }
    Mock::given(method("GET"))
        .and(path("/api/v0/transfers/downloads"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(serde_json::json!([{
                "username": "peer",
                "directories": [{ "files": [
                    { "batchId": "slow", "filename": "slow.flac", "state": "InProgress" },
                    { "batchId": "fast", "filename": "fast.flac", "state": "InProgress" },
                ] }]
            }])),
        )
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(404).set_body_string("Already in progress"))
        .mount(&server)
        .await;
    let slskd = slskd(&server);
    for name in ["slow", "fast"] {
        slskd
            .request_download(&name.into(), &"peer".into(), &format!("{name}.flac"), 1)
            .await
            .unwrap();
    }

    let (slow, fast) = (
        download(&"slow".into(), "slow.flac"),
        download(&"fast".into(), "fast.flac"),
    );
    tokio::select! {
        biased;
        _ = slskd.poll_transfer(&slow) => panic!("the fast poll waited for the slow one"),
        polled = slskd.poll_transfer(&fast) => {
            assert_eq!(polled.unwrap(), Some(domain::TransferState::InProgress { bytes: 0 }));
        }
    }
}

#[tokio::test]
async fn a_restart_of_the_app_or_the_engine_keeps_a_running_download() {
    use dss_core::jobs::Origin;
    use dss_core::testing::{load_release, save_release, with_connection};
    use std::sync::Arc;

    let server =
        engine_that_kept_downloading(serde_json::json!([row("live", "InProgress", 99)])).await;
    let (writer, _thread) =
        dss_core::store::Writer::spawn(dss_core::store::open_in_memory().unwrap()).unwrap();
    let clock = Arc::new(dss_core::clock::ManualClock::new(domain::Timestamp(0)));
    let app = dss_core::App::new(
        writer,
        Arc::clone(&clock) as Arc<dyn dss_core::clock::Clock>,
        Arc::new(dss_testkit::MemorySecrets::default()),
    );
    let mut release = domain::ReleaseBuilder::new(domain::ReleaseId(1))
        .tracks(&["A1"])
        .transfer(
            "1:A1",
            "A1",
            "peer",
            domain::TransferState::InProgress { bytes: 5 },
        )
        .source("peer", &["A1"])
        .source("someone-else", &["A1"])
        .build()
        .unwrap();
    TRACK.clone_into(&mut release.transfers[0].remote_path);
    with_connection(&app, move |conn| {
        save_release(conn, None, &release).unwrap();
    })
    .await;

    // Each tick has a client that never asked for this download, well past the time an unknown one is given up.
    for _ in 0..7 {
        dss_core::transfer::tick(&app, &slskd(&server), Origin::Background)
            .await
            .unwrap();
        clock.advance(Duration::from_secs(5));
    }

    let release = with_connection(&app, |conn| {
        load_release(conn, domain::ReleaseId(1)).unwrap().unwrap()
    })
    .await;
    assert_eq!(release.transfers[0].peer.0, "peer");
    assert_eq!(
        release.transfers[0].state,
        domain::TransferState::InProgress { bytes: 99 }
    );
    assert_eq!(deleted(&server).await, [""; 0]);
}

/// Cancel while slskd is still asking the peer: the cancel job finds nothing to stop, so the request has to.
#[tokio::test]
async fn a_cancel_during_the_enqueue_stops_the_download_it_started() {
    use dss_core::jobs::{ClaimedJob, JobId, Origin};
    use dss_core::testing::{save_release, with_connection};
    use std::sync::Arc;

    let server = engine_that_kept_downloading(serde_json::json!([])).await;
    Mock::given(method("GET"))
        .and(wiremock::matchers::path_regex("/batches/"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(serde_json::json!({ "transfers": [row("live", "InProgress", 7)] })),
        )
        .mount(&server)
        .await;
    let enqueued = Arc::new(tokio::sync::Notify::new());
    let arrived = Arc::clone(&enqueued);
    Mock::given(method("POST"))
        .respond_with(move |_: &wiremock::Request| {
            arrived.notify_one();
            ResponseTemplate::new(200)
                .set_delay(Duration::from_millis(500))
                .set_body_json(serde_json::json!({ "batch": { "transfers": [] }, "failures": [] }))
        })
        .mount(&server)
        .await;

    let tmp = tempfile::TempDir::new().unwrap();
    let folder = |name: &str| {
        let path = tmp.path().join(name);
        std::fs::create_dir_all(&path).unwrap();
        path
    };
    let (writer, _thread) =
        dss_core::store::Writer::spawn(dss_core::store::open_in_memory().unwrap()).unwrap();
    let app = dss_core::App::new(
        writer,
        Arc::new(dss_core::clock::ManualClock::new(domain::Timestamp(0))),
        Arc::new(dss_testkit::MemorySecrets::default()),
    );
    app.save_folders(dss_core::settings::Folders {
        downloads: folder("downloads"),
        incomplete: folder("incomplete"),
        library: folder("library"),
        shared: None,
    })
    .await
    .unwrap();
    let mut release = domain::ReleaseBuilder::new(domain::ReleaseId(1))
        .tracks(&["A1"])
        .transfer("1:A1", "A1", "peer", domain::TransferState::Requested)
        .build()
        .unwrap();
    TRACK.clone_into(&mut release.transfers[0].remote_path);
    with_connection(&app, move |conn| {
        save_release(conn, None, &release).unwrap();
    })
    .await;
    let payload = domain::JobPayload::RequestTransfers {
        release: domain::ReleaseId(1),
        transfer: "1:A1".into(),
        peer: "peer".into(),
        remote_path: TRACK.into(),
        size: 1,
    };
    let job = ClaimedJob {
        id: JobId(1),
        attempt: 1,
        payload: payload.clone(),
        origin: Origin::User,
    };

    let slskd = slskd(&server);
    let (requested, ()) = tokio::join!(
        dss_core::transfer::run_request_transfer(
            &app,
            &slskd,
            &dss_core::volumes::AlwaysReadable,
            &dss_core::library::UnknownVolumeSpace,
            &job,
            &payload,
        ),
        async {
            enqueued.notified().await;
            app.handle(
                domain::ReleaseId(1),
                domain::Input::CancelTransfers,
                Origin::User,
            )
            .await
            .unwrap();
        }
    );

    requested.unwrap();
    assert_eq!(deleted(&server).await, ["file-live"]);
}
