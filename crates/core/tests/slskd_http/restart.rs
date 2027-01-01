//! Downloads slskd kept while the app or the engine restarted, and cancels that must still reach them.

use super::*;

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
        // Finding whose download it is reads the batch once, before the poll this test is about.
        Mock::given(method("GET"))
            .and(path(format!("/api/v0/transfers/downloads/batches/{batch}")))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({})))
            .up_to_n_times(1)
            .mount(&server)
            .await;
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
    let download = domain::Download {
        transfer: "1:A1".into(),
        peer: "peer".into(),
        remote_path: TRACK.into(),
    };
    let job = ClaimedJob {
        id: JobId(1),
        attempt: 1,
        payload: domain::JobPayload::RequestTransfers {
            release: domain::ReleaseId(1),
            transfer: download.transfer.clone(),
            peer: download.peer.clone(),
            remote_path: download.remote_path.clone(),
            size: 1,
        },
        origin: Origin::User,
    };

    let slskd = slskd(&server);
    let (requested, ()) = tokio::join!(
        dss_core::transfer::run_request_transfer(
            &app,
            &slskd,
            &dss_core::library::UnknownVolumeSpace,
            &job,
            domain::ReleaseId(1),
            download,
            1,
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

/// Two releases want one file from one peer. slskd runs it once, into the folder of the one that asked first, so the
/// other has nothing to file when it ends: it waits for its own turn, and never stops the first one's download.
#[tokio::test]
async fn a_file_downloading_for_another_release_is_waited_for_and_never_taken_over() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/v0/transfers/downloads"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(serde_json::json!([{
                "username": "peer",
                "directories": [{ "files": [row("live", "InProgress", 99)] }]
            }])),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v0/transfers/downloads/batches/live"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "options": { "destination": "rebuild-1--A1", "externalId": "rebuild-1--A1" },
            "transfers": [row("live", "InProgress", 99)]
        })))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "batch": null,
            "failures": [{ "filename": TRACK, "message": "Skipped: Already in progress" }]
        })))
        .mount(&server)
        .await;
    Mock::given(method("DELETE"))
        .respond_with(ResponseTemplate::new(204))
        .mount(&server)
        .await;
    let slskd = slskd(&server);
    let (first, second) = (
        download(&"1:A1".into(), TRACK),
        download(&"2:A1".into(), TRACK),
    );

    assert_eq!(
        slskd
            .request_download(&second.transfer, &second.peer, TRACK, 1)
            .await,
        Err(SlskdError::TakenByAnother)
    );
    assert_eq!(slskd.poll_transfer(&second).await.unwrap(), None);
    slskd.cancel_transfer(&second).await.unwrap();
    assert_eq!(deleted(&server).await, [""; 0]);

    assert_eq!(
        slskd
            .request_download(&first.transfer, &first.peer, TRACK, 1)
            .await
            .unwrap(),
        domain::TransferState::InProgress { bytes: 99 }
    );
    slskd.cancel_transfer(&first).await.unwrap();
    assert_eq!(deleted(&server).await, ["file-live"]);
}
