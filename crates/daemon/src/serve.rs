//! The daemon: one process owning the store, running the same loops as the desktop app, answering HTTP.

use std::future::IntoFuture as _;
use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;

use anyhow::Context as _;
use dss_api::Build;
use dss_api::update::UpdateChannel;
use dss_core::clock::{Clock, SystemClock};
use dss_core::collection::HttpDiscogs;
use dss_core::engine::{EngineSlskd, Host, HttpConnect, run_engine};
use dss_core::secrets::SecretStore;
use dss_core::store::Readers;
use dss_core::{App, Executor};
use dss_runtime::secrets::FileSecrets;
use dss_runtime::{Paths, Posture, backup};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;
use tracing::{error, info, warn};

use crate::args;
use crate::auth::Auth;
use crate::events::{self, BroadcastSink};
use crate::http::{self, Ctx, DaemonApi};
use crate::port::CheckedPort;

pub(crate) fn run(config: args::Serve) -> anyhow::Result<()> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .context("starting the tokio runtime")?;
    runtime.block_on(serve(config))
}

async fn serve(config: args::Serve) -> anyhow::Result<()> {
    // Before anything is written: a refused address must not migrate the store on its way out.
    check_bind(config.bind, config.insecure).map_err(|reason| anyhow::anyhow!(reason))?;
    // Held until the process exits: the folder belongs to this daemon while it runs, and to nobody after.
    let _owner = dss_runtime::posture::claim(&config.data_dir, Posture::Daemon)
        .context("claiming the data folder")?;
    // The store, the secrets, the password hash and the log all live here: nobody else needs to read the folder.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        if let Err(error) =
            std::fs::set_permissions(&config.data_dir, std::fs::Permissions::from_mode(0o700))
        {
            warn!(%error, "could not restrict the data folder");
        }
    }
    let paths = Paths::daemon(&config.data_dir);
    let (writer, backup) = backup::open_store(&paths.db()).context("opening the store")?;
    if let Some(folder) = backup {
        info!(folder = %folder.display(), "backed the store up before migrating");
    }
    let store = writer.clone();
    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
    let secrets: Arc<dyn SecretStore> = Arc::new(FileSecrets::new(paths.data_dir()));
    let app = App::new(writer, Arc::clone(&clock), secrets).with_readers(Readers::new(&paths.db()));

    let discogs = Arc::new(discogs(clock).context("building the Discogs client")?);
    let engine = Arc::new(EngineSlskd::default());
    let executor = Arc::new(Executor::new(
        app.clone(),
        Arc::clone(&discogs),
        Arc::clone(&engine),
    ));

    let auth = account(paths.data_dir(), config.bootstrap_admin)?;
    let api = DaemonApi {
        app: app.clone(),
        paths: paths.clone(),
        discogs: Arc::clone(&discogs),
        engine: Arc::clone(&engine),
        connect: HttpConnect,
        port: Arc::new(CheckedPort::new()),
        build: Build {
            version: env!("CARGO_PKG_VERSION").to_owned(),
            channel: update_channel(),
        },
    };
    let notices = events::channel();
    let ctx = Ctx::new(
        api,
        Arc::new(auth),
        notices.clone(),
        config.assets.clone(),
        config.trusted_proxies.clone(),
    );
    let commands = ctx.commands.clone();
    let router = http::router(ctx);

    let cancel = CancellationToken::new();
    // The daemon never spawns a sidecar: the engine is the box's own slskd, chosen in Settings. External mode
    // ignores the host, and the supervisor still watches the engine it names.
    let host = Host {
        binary: paths.data_dir().join("slskd"),
        app_dir: paths.data_dir().join("slskd"),
        spawn: false,
        parent: std::process::id(),
    };
    let tasks: Vec<dss_runtime::Task> = vec![
        Box::pin(dss_runtime::forward(
            app.clone(),
            Arc::new(BroadcastSink::new(notices.clone())),
            cancel.clone(),
        )),
        Box::pin({
            let app = app.clone();
            let engine = Arc::clone(&engine);
            let cancel = cancel.clone();
            async move {
                run_engine(app, host, HttpConnect, &engine, cancel).await;
            }
        }),
        Box::pin(dss_runtime::run_jobs(
            app.clone(),
            executor,
            cancel.clone(),
            async { false },
        )),
        Box::pin(dss_runtime::run_transfer_monitor(
            app.clone(),
            Arc::clone(&engine),
            cancel.clone(),
        )),
        Box::pin(dss_runtime::run_auto(app.clone(), cancel.clone())),
    ];
    let listener = TcpListener::bind(config.bind)
        .await
        .with_context(|| format!("binding {}", config.bind))?;
    let bind = listener.local_addr().context("reading the bound address")?;
    write_state(&paths, bind)?;
    info!(%bind, "serving");

    let outcome = run_until_stopped(
        listener,
        router,
        tasks,
        &app,
        &commands,
        cancel,
        shutdown_signal(),
    )
    .await;
    if let Err(failure) = store.checkpoint().await {
        warn!(%failure, "could not fold the write-ahead log into the store");
    }
    outcome
}

/// Serves with the background tasks beside it, until `stop` or until one of them dies. Then lets the running commands
/// finish their records.
async fn run_until_stopped(
    listener: TcpListener,
    router: axum::Router,
    tasks: Vec<dss_runtime::Task>,
    app: &App,
    commands: &TaskTracker,
    cancel: CancellationToken,
    stop: impl Future<Output = ()>,
) -> anyhow::Result<()> {
    let died = CancellationToken::new();
    let supervisor = tokio::spawn(dss_runtime::supervise(tasks, cancel.clone(), died.clone()));
    // Peer addresses are needed so a forwarded scheme is believed only from the networks asked for.
    let server = axum::serve(
        listener,
        router.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown({
        let cancel = cancel.clone();
        async move { cancel.cancelled().await }
    })
    .into_future();
    tokio::pin!(server);
    let mut served = false;
    tokio::select! {
        result = &mut server => {
            served = true;
            result.context("serving")?;
        }
        () = stop => info!("signal received, stopping"),
        () = died.cancelled() => error!("a background task stopped by itself; stopping with it"),
    }
    cancel.cancel();
    // A library pass stops at its next file, then writes its records like one the user stopped.
    app.cancel_cleanup();
    commands.close();
    // A browser holding the SSE stream never closes it by itself, and axum's graceful shutdown waits for every open
    // connection: without a bound, a restart with a tab open would hang forever. Close what is there, then stop.
    let stopped = tokio::time::timeout(SHUTDOWN_GRACE, async {
        let connections = async { if served { Ok(()) } else { server.await } };
        tokio::join!(connections, supervisor, commands.wait())
    })
    .await;
    match stopped {
        Ok((connections, supervisor, ())) => {
            connections.context("serving")?;
            supervisor.context("stopping the background tasks")?;
        }
        Err(_elapsed) => warn!("stopping with connections or tasks still open"),
    }
    // Non-zero, so the container's restart policy brings back a daemon that works.
    anyhow::ensure!(
        !died.is_cancelled(),
        "a background task stopped by itself; the log says which and why"
    );
    Ok(())
}

/// Discogs itself. A debug build follows `DSS_DISCOGS_URL`, which `scripts/dev.sh` points at its mock. A release build
/// has no such switch: the user's token goes to whatever answers there.
fn discogs(clock: Arc<dyn Clock>) -> anyhow::Result<HttpDiscogs> {
    #[cfg(debug_assertions)]
    {
        #[expect(
            clippy::disallowed_methods,
            reason = "startup is the one place the environment is read, and only scripts/dev.sh sets this"
        )]
        let mock = std::env::var("DSS_DISCOGS_URL");
        if let Ok(url) = mock {
            warn!(%url, "Discogs is a mock");
            let base = url.parse().context("DSS_DISCOGS_URL is not a URL")?;
            return Ok(HttpDiscogs::new(base, clock, std::time::Duration::ZERO)?);
        }
    }
    Ok(HttpDiscogs::production(clock)?)
}

/// The account the daemon serves with. No listener opens without one, so no route ever has to create it.
fn account(data_dir: &Path, bootstrap_admin: bool) -> anyhow::Result<Auth> {
    let auth = Auth::new(data_dir);
    if bootstrap_admin
        && auth
            .bootstrap_admin()
            .context("creating the first sign-in account")?
    {
        info!(
            "created the default admin account; the browser forces a credential change before the app loads"
        );
    }
    anyhow::ensure!(
        auth.is_configured()?,
        "no account yet: start with --bootstrap-admin for the first sign-in, or run `darksoulseekd passwd --data-dir {}`",
        data_dir.display()
    );
    Ok(auth)
}

/// The download a newer version would be. A container, or a platform with no download, pulls the image.
fn update_channel() -> UpdateChannel {
    if Path::new("/.dockerenv").exists() {
        return UpdateChannel::ServerGhcr;
    }
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "x86_64") => UpdateChannel::DaemonLinuxX64,
        ("macos", "aarch64") => UpdateChannel::DaemonMacosArm64,
        ("macos", "x86_64") => UpdateChannel::DaemonMacosX64,
        ("windows", "x86_64") => UpdateChannel::DaemonWindowsX64,
        _ => UpdateChannel::ServerGhcr,
    }
}

/// The state file `darksoulseekd health` reads to find a running daemon (pid, bind, version). There is no token:
/// sessions are cookies, and the CLI opens the store directly.
fn write_state(paths: &Paths, bind: SocketAddr) -> anyhow::Result<()> {
    #[derive(serde::Serialize)]
    struct State<'a> {
        pid: u32,
        bind: SocketAddr,
        version: &'a str,
    }

    let body = serde_json::to_vec_pretty(&State {
        pid: std::process::id(),
        bind,
        version: env!("CARGO_PKG_VERSION"),
    })?;
    dss_runtime::private_file::write(&paths.data_dir().join("daemon.json"), &body)
        .context("writing the daemon state file")
}

/// How long a shutdown may wait for open connections and tasks before stopping anyway.
const SHUTDOWN_GRACE: std::time::Duration = std::time::Duration::from_secs(5);

/// A password over cleartext HTTP is a compromised password, so the only cleartext bind allowed is the loopback one.
/// Everything else needs a TLS proxy in front (bind 127.0.0.1) or an explicit `--insecure`.
fn check_bind(bind: SocketAddr, insecure: bool) -> Result<(), String> {
    if bind.ip().is_loopback() || insecure {
        return Ok(());
    }
    Err(format!(
        "refusing to listen on {bind}: the password would cross the network in cleartext.\n\
         Put a TLS proxy in front and bind 127.0.0.1, or pass --insecure to accept the risk."
    ))
}

/// Resolves on Ctrl-C or SIGTERM. A container sends the second; a person watching a terminal sends the first.
async fn shutdown_signal() {
    let interrupt = async {
        tokio::signal::ctrl_c().await.ok();
    };
    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut signal) => {
                signal.recv().await;
            }
            // No SIGTERM handler is unusual but not fatal: Ctrl-C still works, and a container's stop timeout
            // escalates to SIGKILL anyway.
            Err(error) => {
                tracing::error!(%error, "no SIGTERM handler");
                std::future::pending::<()>().await;
            }
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        () = interrupt => {}
        () = terminate => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[expect(
        clippy::disallowed_methods,
        reason = "the test empties the file the way an interrupted write did"
    )]
    fn a_daemon_never_serves_without_a_readable_account() {
        let dir = tempfile::tempdir().unwrap();
        assert!(account(dir.path(), false).is_err(), "no account");
        assert!(
            account(dir.path(), true).is_ok(),
            "the first start makes one"
        );

        std::fs::write(dir.path().join("password"), "").unwrap();
        assert!(
            account(dir.path(), true).is_err(),
            "an empty file is damage, not a first start"
        );
    }

    async fn run(
        tasks: Vec<dss_runtime::Task>,
        app: &App,
        commands: &TaskTracker,
        cancel: CancellationToken,
        stop: impl Future<Output = ()>,
    ) -> anyhow::Result<()> {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        run_until_stopped(
            listener,
            axum::Router::new(),
            tasks,
            app,
            commands,
            cancel,
            stop,
        )
        .await
    }

    fn app(dir: &Path) -> App {
        let (writer, _thread) =
            dss_core::store::Writer::spawn(dss_core::store::open(&dir.join("app.db")).unwrap())
                .unwrap();
        App::new(
            writer,
            Arc::new(SystemClock),
            Arc::new(FileSecrets::new(dir)),
        )
    }

    #[tokio::test]
    async fn a_background_task_that_dies_stops_the_daemon_with_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let cancel = CancellationToken::new();
        let other = cancel.clone();
        let tasks: Vec<dss_runtime::Task> = vec![
            Box::pin(async {}),
            Box::pin(async move { other.cancelled().await }),
        ];

        let (app, commands) = (app(dir.path()), TaskTracker::new());

        let ended = run(tasks, &app, &commands, cancel, std::future::pending());

        let ended = tokio::time::timeout(std::time::Duration::from_secs(20), ended).await;
        assert!(ended.expect("it stops").is_err());
    }

    #[tokio::test]
    #[expect(
        clippy::disallowed_methods,
        reason = "the test stands in for a library pass that takes real time"
    )]
    async fn a_stop_ends_the_running_library_pass_and_waits_for_its_records() {
        let dir = tempfile::tempdir().unwrap();
        let app = app(dir.path());
        let commands = TaskTracker::new();
        let stopped = app.start_cleanup();
        let pause = || tokio::time::sleep(std::time::Duration::from_millis(50));
        let pass = commands.spawn(async move {
            while !stopped.load(std::sync::atomic::Ordering::Relaxed) {
                pause().await;
            }
            pause().await;
        });

        run(
            Vec::new(),
            &app,
            &commands,
            CancellationToken::new(),
            std::future::ready(()),
        )
        .await
        .unwrap();

        assert!(pass.is_finished(), "the pass wrote its records");
    }

    #[test]
    fn the_loopback_is_the_only_address_a_password_may_cross_in_cleartext() {
        assert!(check_bind("127.0.0.1:6767".parse().unwrap(), false).is_ok());
        assert!(check_bind("[::1]:6767".parse().unwrap(), false).is_ok());
    }

    #[test]
    fn a_public_address_is_refused_until_the_risk_is_named() {
        let refused = check_bind("0.0.0.0:6767".parse().unwrap(), false).expect_err("refused");
        assert!(refused.contains("cleartext"), "{refused}");
        assert!(refused.contains("--insecure"), "{refused}");
        assert!(check_bind("0.0.0.0:6767".parse().unwrap(), true).is_ok());
    }
}
