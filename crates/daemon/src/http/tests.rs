//! The router over a real loopback socket: the gates in front of the commands, and what a command still does after
//! the browser that asked for it has gone.

use std::io::{Read as _, Write as _};
use std::net::{SocketAddr, TcpStream};
use std::path::PathBuf;
use std::time::Duration;

use domain::{FileId, ReleaseBuilder, ReleaseId, TrackOutcome};
use dss_api::update::UpdateChannel;
use dss_core::App;
use dss_core::clock::SystemClock;
use dss_core::store::{Readers, Writer, open};
use dss_core::testing::{save_release, with_connection};
use dss_runtime::Paths;
use dss_runtime::secrets::FileSecrets;
use serde_json::json;
use tokio::net::TcpListener;

use super::*;
use crate::port::CheckedPort;

const PASSWORD: &str = "long enough";

/// A daemon without its background loops: the store, the router and the listener.
struct Daemon {
    dir: tempfile::TempDir,
    ctx: Ctx,
    address: SocketAddr,
}

struct Answer {
    status: u16,
    head: String,
    body: Vec<u8>,
}

impl Answer {
    fn json(&self) -> Value {
        serde_json::from_slice(&self.body).expect("a JSON body")
    }

    fn header(&self, name: &str) -> Option<&str> {
        self.head.lines().find_map(|line| {
            let (key, value) = line.split_once(':')?;
            key.eq_ignore_ascii_case(name).then(|| value.trim())
        })
    }
}

impl Daemon {
    async fn start() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::daemon(dir.path());
        let (writer, _thread) = Writer::spawn(open(&paths.db()).unwrap()).unwrap();
        let app = App::new(
            writer,
            Arc::new(SystemClock),
            Arc::new(FileSecrets::new(dir.path())),
        )
        .with_readers(Readers::new(&paths.db()));
        let api = DaemonApi {
            app,
            paths,
            discogs: Arc::new(HttpDiscogs::production(Arc::new(SystemClock)).unwrap()),
            engine: Arc::new(EngineSlskd::default()),
            connect: HttpConnect,
            port: Arc::new(CheckedPort::new()),
            build: dss_api::Build {
                version: "2.1.0".to_owned(),
                channel: UpdateChannel::ServerGhcr,
            },
        };
        let ctx = Ctx::new(
            api,
            Arc::new(Auth::new(dir.path())),
            events::channel(),
            None,
            Vec::new(),
        );
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let service = router(ctx.clone()).into_make_service_with_connect_info::<SocketAddr>();
        tokio::spawn(async move { axum::serve(listener, service).await });
        Self { dir, ctx, address }
    }

    /// The same daemon with the owner's own account, and the cookie of their session.
    async fn signed_in() -> (Self, String) {
        let daemon = Self::start().await;
        daemon.ctx.auth.set_account("owner", PASSWORD).unwrap();
        let cookie = daemon.session("owner", PASSWORD);
        (daemon, cookie)
    }

    fn session(&self, username: &str, password: &str) -> String {
        let Login::Accepted(token) = self
            .ctx
            .auth
            .login(self.address.ip(), username, password)
            .unwrap()
        else {
            panic!("expected a session");
        };
        format!("Cookie: session={token}")
    }

    /// Sends a request and hands back the open connection, so a test can read the answer or hang up instead.
    fn open(&self, method: &str, path: &str, headers: &[&str], body: &str) -> TcpStream {
        let mut stream = TcpStream::connect(self.address).unwrap();
        stream.set_read_timeout(Some(PATIENCE)).unwrap();
        let headers = headers.join("\r\n");
        let headers = if headers.is_empty() {
            headers
        } else {
            headers + "\r\n"
        };
        let request = format!(
            "{method} {path} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\nContent-Length: {}\r\n{headers}\r\n{body}",
            self.address,
            body.len()
        );
        // In one write: a route that answers without reading the body would reset a connection still being written to.
        stream.write_all(request.as_bytes()).unwrap();
        stream
    }

    fn send(&self, method: &str, path: &str, headers: &[&str], body: &str) -> Answer {
        let mut stream = self.open(method, path, headers, body);
        let mut bytes = Vec::new();
        stream.read_to_end(&mut bytes).unwrap();
        let split = bytes
            .windows(4)
            .position(|window| window == b"\r\n\r\n")
            .expect("a complete answer");
        let head = String::from_utf8(bytes[..split].to_vec()).unwrap();
        Answer {
            status: head.split(' ').nth(1).unwrap().parse().unwrap(),
            head,
            body: bytes[split + 4..].to_vec(),
        }
    }

    /// The library folder, made and saved in the settings.
    async fn library(&self) -> PathBuf {
        let library = self.dir.path().join("library");
        let elsewhere = self.dir.path().join("downloads");
        std::fs::create_dir_all(&library).unwrap();
        self.ctx
            .api
            .app
            .save_folders(dss_core::settings::Folders {
                downloads: elsewhere.clone(),
                incomplete: elsewhere,
                library: library.clone(),
                shared: None,
            })
            .await
            .unwrap();
        library
    }

    /// Files `path` as the only track of `release`.
    async fn file(&self, release: i64, path: &Path) {
        let mut built = ReleaseBuilder::new(ReleaseId(release))
            .tracks(&["1"])
            .filed("1", FileId(release))
            .build()
            .unwrap();
        built.tracks[0].outcome = TrackOutcome::Filed {
            file: FileId(release),
            path: path.to_string_lossy().into_owned(),
        };
        with_connection(&self.ctx.api.app, move |conn| {
            save_release(conn, None, &built).unwrap();
        })
        .await;
    }
}

/// How long a test waits for something that must happen. Only a failing test waits this long.
const PATIENCE: Duration = Duration::from_secs(10);

#[expect(
    clippy::disallowed_methods,
    reason = "the test waits on a real socket and a real file system, not on a clock the app reads"
)]
async fn pause() {
    tokio::time::sleep(Duration::from_millis(20)).await;
}

async fn eventually(what: &str, mut holds: impl FnMut() -> bool) {
    let waited = tokio::time::timeout(PATIENCE, async {
        while !holds() {
            pause().await;
        }
    })
    .await;
    assert!(waited.is_ok(), "never happened: {what}");
}

/// Hangs up, and gives the server the time to notice: that is when it drops the request.
async fn hang_up(connection: TcpStream) {
    drop(connection);
    for _ in 0..10 {
        pause().await;
    }
}

/// A bulk apply that lost its browser half way: the retagged file is recorded, the copy is deleted and in the log, and
/// the page that comes back is told the pass finished.
#[tokio::test(flavor = "multi_thread")]
#[expect(
    clippy::disallowed_methods,
    reason = "the test writes the library and the report a scan would have saved"
)]
async fn an_apply_finishes_its_records_after_the_browser_hangs_up() {
    let (daemon, cookie) = Daemon::signed_in().await;
    let mut events = daemon.ctx.events.subscribe();
    let library = daemon.library().await;
    let kept = library.join("Track.flac");
    let copy = library.join("Track.mp3");
    let gone = library.join("gone.flac");
    std::fs::copy(
        concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../core/tests/fixtures/tags/peer.flac"
        ),
        &kept,
    )
    .unwrap();
    // A real copy: a delete checks again that both files hold the same track.
    let encoded = std::process::Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .args([&kept, &copy])
        .status()
        .unwrap();
    assert!(encoded.success());
    daemon.file(1, &kept).await;
    daemon.file(2, &gone).await;
    let report = daemon.dir.path().join("reports/maintenance-1.json");
    std::fs::create_dir_all(report.parent().unwrap()).unwrap();
    std::fs::write(&report, report_json(&kept, &copy, &gone)).unwrap();

    // The pass records the files it tagged through the writer: holding the writer stops it exactly there.
    let untagged = std::fs::read(&kept).unwrap();
    let (release_writer, held) = std::sync::mpsc::channel::<()>();
    let app = daemon.ctx.api.app.clone();
    let holding = tokio::spawn(async move {
        with_connection(&app, move |_| held.recv().ok()).await;
    });
    let request = daemon.open(
        "POST",
        "/api/apply_library_maintenance",
        &[&cookie],
        &json!({
            "jsonPath": report,
            "options": { "retag": true, "deleteCopies": true, "clearStaleRefs": true },
        })
        .to_string(),
    );
    eventually("the file is retagged", || {
        std::fs::read(&kept).unwrap() != untagged
    })
    .await;
    hang_up(request).await;
    assert!(copy.exists(), "the pass is half way");
    release_writer.send(()).unwrap();
    holding.await.unwrap();

    eventually("the copy is deleted", || !copy.exists()).await;
    let log = daemon.dir.path().join("library-deletes.tsv");
    eventually("the delete log names the copy", || {
        std::fs::read_to_string(&log).is_ok_and(|text| text.contains("Track.mp3"))
    })
    .await;
    eventually("the page hears the end", || {
        std::iter::from_fn(|| events.try_recv().ok()).any(|event| {
            event.name == "maintenance-progress" && event.data.contains(r#""status":"done""#)
        })
    })
    .await;
    let tagged = with_connection(&daemon.ctx.api.app, |conn| {
        conn.query_row(
            "SELECT tagged_at IS NOT NULL FROM tracks WHERE release_id = 1",
            [],
            |row| row.get::<_, bool>(0),
        )
        .unwrap()
    })
    .await;
    assert!(tagged, "the store knows the file was retagged");
}

fn report_json(kept: &Path, copy: &Path, gone: &Path) -> String {
    let summary = json!({
        "filed": 2, "agree": 1, "nameWrong": 0, "titleWrong": 0, "tagWrong": 0, "noTitleTag": 0, "disagree": 0,
        "missingFile": 1, "unreadable": 0,
    });
    json!({
        "health": {
            "summary": summary,
            "rows": [{
                "release": 2, "artist": "Artist", "album": "Album", "position": "1", "stored": "Track",
                "tagTitle": null, "tagTrack": null, "file": "gone.flac", "path": gone, "class": "missing_file",
            }],
            "missingOnDisk": [], "untracked": [], "extraCopies": [], "duplicates": [], "deleteLogPath": "",
        },
        "plan": { "releases": [{
            "changes": [{ "path": kept, "fields": [] }],
            "candidates": [{ "path": copy, "kept": kept, "why": "lossy_copy" }],
        }]},
    })
    .to_string()
}

/// A scan that lost its browser still saves its report: an apply is only allowed from a saved one.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
#[expect(
    clippy::disallowed_methods,
    reason = "the test needs a file whose read blocks until it says so"
)]
async fn a_scan_saves_its_report_after_the_browser_hangs_up() {
    let (daemon, cookie) = Daemon::signed_in().await;
    let library = daemon.library().await;
    let slow = library.join("slow.flac");
    let made = std::process::Command::new("mkfifo").arg(&slow).status();
    assert!(made.unwrap().success());
    daemon.file(1, &slow).await;
    let mut events = daemon.ctx.events.subscribe();

    let request = daemon.open("POST", "/api/library_maintenance", &[&cookie], "{}");
    let started = tokio::time::timeout(PATIENCE, events.recv()).await;
    assert_eq!(started.unwrap().unwrap().name, "maintenance-progress");
    hang_up(request).await;
    // Every read of the pipe waits for a writer, and every writer that hangs up at once is an empty file.
    std::thread::spawn(move || {
        while let Ok(pipe) = std::fs::OpenOptions::new().write(true).open(&slow) {
            drop(pipe);
        }
    });

    let reports = daemon.dir.path().join("reports");
    eventually("the report is saved", || {
        std::fs::read_dir(&reports).is_ok_and(|entries| entries.count() == 2)
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_command_without_a_session_is_refused() {
    let (daemon, cookie) = Daemon::signed_in().await;

    let refused = daemon.send("POST", "/api/get_settings", &[], "");
    assert_eq!(refused.status, 401);
    assert_eq!(refused.json()["code"], "unauthorized");
    let forged = daemon.send("POST", "/api/get_settings", &["Cookie: session=guess"], "");
    assert_eq!(forged.status, 401);

    assert_eq!(
        daemon
            .send("POST", "/api/get_settings", &[&cookie], "")
            .status,
        200
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_default_account_reaches_only_the_setup_commands() {
    let daemon = Daemon::start().await;
    daemon.ctx.auth.bootstrap_admin().unwrap();
    let cookie = daemon.session("admin", "admin");

    for (method, path) in [
        ("POST", "/api/get_settings"),
        ("POST", "/api/library_maintenance"),
        ("GET", "/events"),
        ("GET", "/library/audio?path=/x.flac"),
    ] {
        let refused = daemon.send(method, path, &[&cookie], "");
        assert_eq!(refused.status, 403, "{path}");
        assert_eq!(refused.json()["code"], "setup_required", "{path}");
    }

    assert_eq!(
        daemon
            .send("POST", "/api/get_app_info", &[&cookie], "")
            .status,
        200
    );
    let changed = daemon.send(
        "POST",
        "/api/change_credentials",
        &[&cookie],
        r#"{"currentPassword":"admin","username":"owner","password":"long enough"}"#,
    );
    assert_eq!(changed.status, 204);
    let session = changed.header("set-cookie").unwrap();
    let cookie = format!("Cookie: {}", session.split(';').next().unwrap());
    assert_eq!(
        daemon
            .send("POST", "/api/get_settings", &[&cookie], "")
            .status,
        200
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_command_from_another_site_is_refused() {
    let (daemon, cookie) = Daemon::signed_in().await;
    let own = format!("Origin: http://{}", daemon.address);

    for foreign in [
        "Origin: https://elsewhere.example",
        "Sec-Fetch-Site: cross-site",
    ] {
        let refused = daemon.send("POST", "/api/get_settings", &[&cookie, foreign], "");
        assert_eq!(refused.status, 403, "{foreign}");
        assert_eq!(refused.json()["code"], "cross_origin", "{foreign}");
    }
    assert_eq!(
        daemon
            .send("POST", "/api/get_settings", &[&cookie, &own], "")
            .status,
        200
    );
}

#[test]
fn each_command_error_keeps_its_status_and_its_code() {
    let message = String::from("why");
    for (error, status, code) in [
        (
            CommandError::Invalid {
                message: message.clone(),
            },
            StatusCode::BAD_REQUEST,
            "invalid",
        ),
        (
            CommandError::Unverified {
                message: message.clone(),
            },
            StatusCode::BAD_REQUEST,
            "unverified",
        ),
        (
            CommandError::Unavailable {
                message: message.clone(),
            },
            StatusCode::SERVICE_UNAVAILABLE,
            "unavailable",
        ),
        (
            CommandError::Internal { message },
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
        ),
    ] {
        let answer = ApiError::from(error);
        assert_eq!((answer.status, answer.code), (status, code));
        assert_eq!(answer.message, "why");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refused_argument_and_an_unknown_command_answer_in_json() {
    let (daemon, cookie) = Daemon::signed_in().await;

    let refused = daemon.send(
        "POST",
        "/api/get_release",
        &[&cookie],
        r#"{"releaseId":"x"}"#,
    );
    assert_eq!(refused.status, 400);
    assert_eq!(refused.json()["code"], "invalid");
    let unknown = daemon.send("POST", "/api/no_such_command", &[&cookie], "");
    assert_eq!(unknown.status, 404);
    assert_eq!(unknown.json()["code"], "not_found");
}

/// A damaged account file closes the door: nobody signs in, and nobody becomes the owner.
#[tokio::test(flavor = "multi_thread")]
#[expect(
    clippy::disallowed_methods,
    reason = "the test damages the file the way an interrupted write did"
)]
async fn a_damaged_account_file_lets_nobody_in() {
    let (daemon, cookie) = Daemon::signed_in().await;
    let account = r#"{"username":"stranger","password":"long enough"}"#;
    assert_eq!(daemon.send("GET", "/auth/status", &[], "").status, 200);
    std::fs::write(daemon.dir.path().join("password"), "").unwrap();

    assert_eq!(daemon.send("GET", "/auth/status", &[], "").status, 500);
    assert_eq!(daemon.send("POST", "/login", &[], account).status, 500);
    assert_eq!(
        daemon
            .send("POST", "/api/get_settings", &[&cookie], "")
            .status,
        500
    );
    let created = daemon.send("POST", "/register", &[], account);
    assert_eq!(
        created.status, 405,
        "accounts are not made over the network"
    );
    assert_eq!(created.header("set-cookie"), None);
}

#[tokio::test(flavor = "multi_thread")]
async fn only_a_trusted_proxy_says_where_a_request_came_from() {
    let mut daemon = Daemon::start().await;
    let proxy: SocketAddr = "172.18.0.1:4000".parse().unwrap();
    let mut headers = HeaderMap::new();
    headers.insert("x-forwarded-for", "10.9.9.9, 192.168.1.20".parse().unwrap());

    assert_eq!(client(&daemon.ctx, proxy, &headers), proxy.ip());
    daemon.ctx.trusted_proxies = vec!["172.16.0.0/12".parse().unwrap()];
    assert_eq!(
        client(&daemon.ctx, proxy, &headers),
        "192.168.1.20".parse::<std::net::IpAddr>().unwrap(),
        "the first address is whatever the client claimed"
    );
    assert_eq!(client(&daemon.ctx, proxy, &HeaderMap::new()), proxy.ip());
}

#[test]
fn a_byte_range_is_read_the_way_players_send_it() {
    for (header, range) in [
        ("bytes=0-99", Some(0..100)),
        ("bytes=900-", Some(900..1000)),
        ("bytes=-100", Some(900..1000)),
        ("bytes=-5000", Some(0..1000)),
        ("bytes=990-5000", Some(990..1000)),
        ("bytes=0-0", Some(0..1)),
        ("bytes=5-2", None),
        ("bytes=0-1,5-6", None),
        ("bytes=-", None),
        ("bytes=x-", None),
        ("items=0-1", None),
    ] {
        assert_eq!(byte_range(header, 1000), range, "{header}");
    }
    for beyond in ["bytes=1000-", "bytes=5000-6000", "bytes=-0"] {
        assert!(byte_range(beyond, 1000).unwrap().is_empty(), "{beyond}");
    }
}

#[tokio::test(flavor = "multi_thread")]
#[expect(clippy::disallowed_methods, reason = "the test writes a library file")]
async fn audio_is_streamed_whole_or_by_range() {
    let (daemon, cookie) = Daemon::signed_in().await;
    let library = daemon.library().await;
    let path = library.join("track.flac");
    let audio: Vec<u8> = (0..200_000_u32).map(|n| (n % 251) as u8).collect();
    std::fs::write(&path, &audio).unwrap();
    let url = format!("/library/audio?path={}", path.display());

    let whole = daemon.send("GET", &url, &[&cookie], "");
    assert_eq!(whole.status, 200);
    assert_eq!(whole.header("accept-ranges"), Some("bytes"));
    assert_eq!(whole.header("content-length"), Some("200000"));
    assert!(whole.body == audio, "every byte arrives");

    let part = daemon.send("GET", &url, &[&cookie, "Range: bytes=70000-70099"], "");
    assert_eq!(part.status, 206);
    assert_eq!(
        part.header("content-range"),
        Some("bytes 70000-70099/200000")
    );
    assert_eq!(part.header("content-type"), Some("audio/flac"));
    assert_eq!(part.body, audio[70_000..70_100]);

    let beyond = daemon.send("GET", &url, &[&cookie, "Range: bytes=200000-"], "");
    assert_eq!(beyond.status, 416);
    assert_eq!(beyond.header("content-range"), Some("bytes */200000"));
}
