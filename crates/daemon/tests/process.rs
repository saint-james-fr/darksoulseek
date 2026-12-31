//! The real binary, started and stopped the way a container does it: what it leaves in its data folder.

#![cfg(unix)]
#![expect(
    clippy::disallowed_methods,
    reason = "these tests start the daemon itself and look at the files it leaves"
)]
#![expect(
    clippy::unwrap_used,
    reason = "a test helper that cannot run fails the test"
)]

use std::io::{Read as _, Write as _};
use std::net::{SocketAddr, TcpStream};
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Output, Stdio};
use std::time::{Duration, Instant};

/// Long: macOS scans a freshly built binary the first time it runs, which can take 20 s on a busy machine.
const PATIENCE: Duration = Duration::from_mins(1);

fn command(args: &[&str], data: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_darksoulseekd"));
    command.args(args).arg("--data-dir").arg(data);
    command
}

fn run(args: &[&str], data: &Path) -> Output {
    command(args, data).output().unwrap()
}

fn text(output: &Output) -> String {
    String::from_utf8_lossy(&[output.stdout.clone(), output.stderr.clone()].concat()).into_owned()
}

/// Polls until `holds` answers, and fails the test when it never does.
fn eventually<T>(what: &str, mut holds: impl FnMut() -> Option<T>) -> T {
    let start = Instant::now();
    loop {
        if let Some(found) = holds() {
            return found;
        }
        assert!(start.elapsed() < PATIENCE, "never happened: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

struct Daemon {
    child: Child,
    address: SocketAddr,
}

impl Daemon {
    fn start(data: &Path) -> Self {
        std::fs::remove_file(data.join("daemon.json")).ok();
        let child = command(
            &["serve", "--bootstrap-admin", "--bind", "127.0.0.1:0"],
            data,
        )
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
        let address = eventually("the daemon says where it listens", || {
            let state = std::fs::read_to_string(data.join("daemon.json")).ok()?;
            let bind = state.split("\"bind\": \"").nth(1)?.split('"').next()?;
            bind.parse().ok()
        });
        Self { child, address }
    }

    fn post(&self, path: &str, cookie: &str, body: &str) -> String {
        let mut stream = TcpStream::connect(self.address).unwrap();
        write!(
            stream,
            "POST {path} HTTP/1.1\r\nHost: {}\r\nCookie: {cookie}\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
            self.address,
            body.len()
        )
        .unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).unwrap();
        answer
    }

    fn stop(mut self) -> ExitStatus {
        let pid = self.child.id().to_string();
        assert!(Command::new("kill").arg(pid).status().unwrap().success());
        eventually("the daemon stops", || self.child.try_wait().unwrap())
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        self.child.kill().ok();
        self.child.wait().ok();
    }
}

fn length(path: &Path) -> u64 {
    std::fs::metadata(path).map_or(0, |meta| meta.len())
}

/// `docker compose stop` leaves one complete file: nothing to lose when it is copied, nothing to clash with.
#[test]
fn a_stopped_daemon_leaves_its_whole_store_in_one_file() {
    let dir = tempfile::tempdir().unwrap();
    let daemon = Daemon::start(dir.path());
    assert!(length(&dir.path().join("app.db-wal")) > 0, "it was writing");

    assert!(daemon.stop().success());

    assert_eq!(length(&dir.path().join("app.db-wal")), 0);
    let status = run(&["status"], dir.path());
    assert!(status.status.success(), "{}", text(&status));
}

/// A restore cannot swap files under a running daemon, and works after a kill that left the journal behind.
#[test]
fn a_restore_waits_for_the_daemon_and_survives_its_journal() {
    let dir = tempfile::tempdir().unwrap();
    let mut daemon = Daemon::start(dir.path());
    let taken = run(&["backup"], dir.path());
    let snapshot = text(&taken)
        .split("wrote ")
        .nth(1)
        .unwrap()
        .trim()
        .to_owned();

    let refused = run(&["restore", &snapshot], dir.path());
    assert!(!refused.status.success(), "{}", text(&refused));

    let login = daemon.post("/login", "", r#"{"username":"admin","password":"admin"}"#);
    assert!(login.starts_with("HTTP/1.1 204"), "{login}");
    let cookie = login.split("session=").nth(1).unwrap();
    let cookie = format!("session={}", cookie.split(';').next().unwrap());
    let changed = daemon.post(
        "/api/change_credentials",
        &cookie,
        r#"{"currentPassword":"admin","username":"later","password":"long enough"}"#,
    );
    assert!(changed.starts_with("HTTP/1.1 204"), "{changed}");
    daemon.child.kill().unwrap();
    daemon.child.wait().unwrap();
    assert!(
        length(&dir.path().join("app.db-wal")) > 0,
        "a kill leaves the journal"
    );

    let restored = run(&["restore", &snapshot], dir.path());
    assert!(restored.status.success(), "{}", text(&restored));

    let daemon = Daemon::start(dir.path());
    let login = daemon.post("/login", "", r#"{"username":"admin","password":"admin"}"#);
    assert!(
        login.starts_with("HTTP/1.1 204"),
        "the account came back: {login}"
    );
    assert!(daemon.stop().success());
}

#[test]
fn a_refused_address_leaves_the_store_alone() {
    let dir = tempfile::tempdir().unwrap();

    let refused = run(
        &["serve", "--bootstrap-admin", "--bind", "0.0.0.0:0"],
        dir.path(),
    );

    assert!(!refused.status.success());
    assert!(text(&refused).contains("--insecure"), "{}", text(&refused));
    assert!(!dir.path().join("app.db").exists());
    assert!(!dir.path().join("password").exists());
}
