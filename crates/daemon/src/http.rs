//! The HTTP surface: one POST per command, a login, and the session cookie that gates both.
//!
//! The command routes are generated from the same list as the desktop's Tauri commands, `dss_api::commands!`.

#![expect(
    clippy::disallowed_types,
    reason = "the HTTP edge parses untyped command arguments, the way the IPC edge does"
)]

use std::convert::Infallible;
use std::sync::Arc;

use std::path::Path;

use axum::extract::{ConnectInfo, Query, Request, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::middleware::Next;
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, middleware};
use dss_api::notice::Notice;
use dss_api::{Api, CommandError};
use dss_core::collection::HttpDiscogs;
use dss_core::engine::{EngineSlskd, HttpConnect};
use dss_core::slskd::HttpSlskd;
use futures_util::stream::{Stream, StreamExt as _};
use serde::Deserialize;
use serde_json::Value;
use tokio::io::{AsyncReadExt as _, AsyncSeekExt as _};
use tokio::sync::broadcast;
use tokio_stream::wrappers::BroadcastStream;
use tokio_util::io::ReaderStream;
use tokio_util::task::TaskTracker;

use crate::assets;
use crate::auth::{Auth, Login, Status};
use crate::cidr::Cidr;
use crate::events;

/// The daemon's command surface: the same `Api` the desktop manages, with the real clients.
pub(crate) type DaemonApi = Api<HttpDiscogs, EngineSlskd<HttpSlskd>, HttpConnect>;

/// What every route needs: the commands, and the login that gates them.
#[derive(Clone)]
pub(crate) struct Ctx {
    pub(crate) api: Arc<DaemonApi>,
    pub(crate) auth: Arc<Auth>,
    pub(crate) events: broadcast::Sender<events::Streamed>,
    /// The built SPA, when the operator pointed the daemon at one.
    pub(crate) assets: Option<std::path::PathBuf>,
    /// The networks whose `X-Forwarded-Proto` may be believed.
    pub(crate) trusted_proxies: Vec<Cidr>,
    /// Every command still running, browser or not: a shutdown waits for them.
    pub(crate) commands: TaskTracker,
}

impl Ctx {
    pub(crate) fn new(
        api: DaemonApi,
        auth: Arc<Auth>,
        events: broadcast::Sender<events::Streamed>,
        assets: Option<std::path::PathBuf>,
        trusted_proxies: Vec<Cidr>,
    ) -> Self {
        Self {
            api: Arc::new(api),
            auth,
            events,
            assets,
            trusted_proxies,
            commands: TaskTracker::new(),
        }
    }
}

/// One JSON error shape for both transports: `{ code, message }`.
#[derive(Debug)]
pub(crate) struct ApiError {
    status: StatusCode,
    code: &'static str,
    message: String,
}

impl ApiError {
    fn new(status: StatusCode, code: &'static str, message: impl Into<String>) -> Self {
        Self {
            status,
            code,
            message: message.into(),
        }
    }

    fn invalid(message: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, "invalid", message)
    }

    fn unauthorized(message: impl Into<String>) -> Self {
        Self::new(StatusCode::UNAUTHORIZED, "unauthorized", message)
    }

    fn too_many_requests(message: impl Into<String>) -> Self {
        Self::new(StatusCode::TOO_MANY_REQUESTS, "throttled", message)
    }

    fn internal(message: impl Into<String>) -> Self {
        Self::new(StatusCode::INTERNAL_SERVER_ERROR, "internal", message)
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (
            self.status,
            Json(serde_json::json!({ "code": self.code, "message": self.message })),
        )
            .into_response()
    }
}

impl From<CommandError> for ApiError {
    fn from(error: CommandError) -> Self {
        match error {
            CommandError::Invalid { message } => Self::invalid(message),
            CommandError::Unverified { message } => {
                Self::new(StatusCode::BAD_REQUEST, "unverified", message)
            }
            CommandError::Unavailable { message } => {
                Self::new(StatusCode::SERVICE_UNAVAILABLE, "unavailable", message)
            }
            CommandError::Internal { message } => Self::internal(message),
        }
    }
}

/// The whole router: health and login are open, everything under `/api` needs a session.
pub(crate) fn router(ctx: Ctx) -> axum::Router {
    let protected = command_routes()
        .route("/api/logout", post(logout))
        .route("/api/change_credentials", post(change_credentials))
        .route("/events", get(events))
        .route("/library/audio", get(library_audio));
    axum::Router::new()
        .route("/healthz", get(healthz))
        .route("/auth/status", get(auth_status))
        .route("/login", post(login))
        .merge(protected.layer(middleware::from_fn_with_state(ctx.clone(), require_session)))
        // An unknown command is a JSON 404, not the SPA shell.
        .route("/api/{*rest}", axum::routing::any(no_command))
        .fallback(get(assets::serve))
        .layer(middleware::from_fn(security_headers))
        .with_state(ctx)
}

/// The headers a browser needs to treat this origin as an app and not as a document that may be framed, sniffed or
/// loaded from anywhere else. The CSP names the only sources the bundle uses.
async fn security_headers(request: Request, next: Next) -> Response {
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    headers.insert(
        header::HeaderName::from_static("x-content-type-options"),
        header::HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        header::REFERRER_POLICY,
        header::HeaderValue::from_static("same-origin"),
    );
    headers.insert(
        header::HeaderName::from_static("content-security-policy"),
        header::HeaderValue::from_static(
            // Covers are Discogs' own images (i.discogs.com); data: is the inline placeholder. `https:` alone would
            // let any origin serve an image into the page, so the host is named. Everything else stays same-origin.
            "default-src 'self'; img-src 'self' data: https://*.discogs.com; style-src 'self' 'unsafe-inline'; \
             script-src 'self'; worker-src 'self'; manifest-src 'self'; connect-src 'self'; media-src 'self'; \
             frame-ancestors 'none'; base-uri 'none'; form-action 'self'",
        ),
    );
    response
}

async fn no_command() -> ApiError {
    ApiError::new(StatusCode::NOT_FOUND, "not_found", "no such command")
}

#[derive(Deserialize)]
struct LibraryAudioQuery {
    path: String,
}

fn audio_mime(path: &Path) -> &'static str {
    let Some(ext) = path.extension().and_then(|extension| extension.to_str()) else {
        return "application/octet-stream";
    };
    if ext == "mp3" {
        "audio/mpeg"
    } else if ext == "flac" {
        "audio/flac"
    } else if ext == "ogg" || ext == "oga" {
        "audio/ogg"
    } else if ext == "m4a" {
        "audio/mp4"
    } else {
        "application/octet-stream"
    }
}

/// The library's files are large and players seek in them: the answer is streamed, and one byte range is honoured.
async fn library_audio(
    State(ctx): State<Ctx>,
    Query(query): Query<LibraryAudioQuery>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let unreadable = |error: std::io::Error| ApiError::internal(error.to_string());
    let path = dss_api::tools::resolve_library_audio_path(&ctx.api, &query.path)
        .await
        .map_err(ApiError::from)?;
    let mut file = tokio::fs::File::open(&path).await.map_err(unreadable)?;
    let size = file.metadata().await.map_err(unreadable)?.len();
    // No validator is ever sent, so an `If-Range` cannot match this file: it gets the whole of it.
    let asked = headers
        .get(header::RANGE)
        .filter(|_| !headers.contains_key(header::IF_RANGE))
        .and_then(|value| value.to_str().ok())
        .and_then(|range| byte_range(range, size));
    let (status, start, length) = match asked {
        None => (StatusCode::OK, 0, size),
        Some(range) if range.is_empty() => {
            return Ok((
                StatusCode::RANGE_NOT_SATISFIABLE,
                [(header::CONTENT_RANGE, format!("bytes */{size}"))],
            )
                .into_response());
        }
        Some(range) => (
            StatusCode::PARTIAL_CONTENT,
            range.start,
            range.end - range.start,
        ),
    };
    file.seek(std::io::SeekFrom::Start(start))
        .await
        .map_err(unreadable)?;
    let body = axum::body::Body::from_stream(ReaderStream::new(file.take(length)));
    let mut response = (
        status,
        [
            (header::CONTENT_TYPE, audio_mime(&path).to_owned()),
            (header::ACCEPT_RANGES, "bytes".to_owned()),
            (header::CONTENT_LENGTH, length.to_string()),
        ],
        body,
    )
        .into_response();
    if status == StatusCode::PARTIAL_CONTENT
        && let Ok(range) = format!("bytes {start}-{}/{size}", start + length - 1).parse()
    {
        response.headers_mut().insert(header::CONTENT_RANGE, range);
    }
    Ok(response)
}

/// The bytes a `Range` header asks for, empty when the file has none of them. `None` for a header the daemon may
/// ignore: several ranges, another unit, or nonsense.
fn byte_range(header: &str, size: u64) -> Option<std::ops::Range<u64>> {
    let (first, last) = header.strip_prefix("bytes=")?.trim().split_once('-')?;
    if first.is_empty() {
        return Some(size.saturating_sub(last.parse().ok()?)..size);
    }
    let first: u64 = first.parse().ok()?;
    let end = if last.is_empty() {
        size
    } else {
        let last: u64 = last.parse().ok()?;
        if last < first {
            return None;
        }
        last.saturating_add(1).min(size)
    };
    Some(first..end)
}

async fn healthz() -> Json<Health> {
    Json(Health {
        status: "ok",
        version: env!("CARGO_PKG_VERSION"),
    })
}

#[derive(serde::Serialize)]
struct Health {
    status: &'static str,
    version: &'static str,
}

#[derive(Deserialize)]
struct Credentials {
    username: String,
    password: String,
}

fn credentials(body: &axum::body::Bytes) -> Result<Credentials, ApiError> {
    let body = decode(body)?;
    Ok(Credentials {
        username: take(&body, "username")?,
        password: take(&body, "password")?,
    })
}

/// Who may sign in, and whether the account is still the deployed one: what the login page draws.
async fn auth_status(State(ctx): State<Ctx>) -> Result<Json<Status>, ApiError> {
    ctx.auth.status().map(Json).map_err(account_unreadable)
}

/// The detail names a file on the server, so it goes to the log and not to a stranger.
#[expect(
    clippy::needless_pass_by_value,
    reason = "a `map_err` handler takes the error it answers"
)]
fn account_unreadable(failure: anyhow::Error) -> ApiError {
    tracing::error!(
        failure = format!("{failure:#}"),
        "the account cannot be used"
    );
    ApiError::internal("the account on this server cannot be read; its log says why")
}

/// The cookie that carries a token, `Secure` only where TLS is real and the proxy is one this deployment named.
fn signed_in(ctx: &Ctx, peer: std::net::SocketAddr, headers: &HeaderMap, token: &str) -> Response {
    let secure = trusted(ctx, peer)
        && headers
            .get("x-forwarded-proto")
            .and_then(|value| value.to_str().ok())
            .is_some_and(|scheme| scheme.eq_ignore_ascii_case("https"));
    let mut cookie = format!("session={token}; HttpOnly; SameSite=Strict; Path=/");
    if secure {
        cookie.push_str("; Secure");
    }
    ([(header::SET_COOKIE, cookie)], StatusCode::NO_CONTENT).into_response()
}

fn trusted(ctx: &Ctx, peer: std::net::SocketAddr) -> bool {
    ctx.trusted_proxies
        .iter()
        .any(|network| network.contains(peer.ip()))
}

/// Where a request came from: the peer, or behind a trusted proxy the last address, the one that proxy added itself.
fn client(ctx: &Ctx, peer: std::net::SocketAddr, headers: &HeaderMap) -> std::net::IpAddr {
    headers
        .get_all("x-forwarded-for")
        .iter()
        .next_back()
        .filter(|_| trusted(ctx, peer))
        .and_then(|value| value.to_str().ok()?.rsplit(',').next()?.trim().parse().ok())
        .unwrap_or(peer.ip())
}

async fn login(
    State(ctx): State<Ctx>,
    ConnectInfo(peer): ConnectInfo<std::net::SocketAddr>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    let credentials = match credentials(&body) {
        Ok(credentials) => credentials,
        Err(error) => return error.into_response(),
    };
    let from = client(&ctx, peer, &headers);
    match ctx
        .auth
        .login(from, &credentials.username, &credentials.password)
    {
        Ok(Login::Accepted(token)) => signed_in(&ctx, peer, &headers, &token),
        Ok(Login::WrongPassword) => {
            ApiError::unauthorized("wrong name or password").into_response()
        }
        Ok(Login::Throttled) => {
            ApiError::too_many_requests("too many attempts; wait a few minutes").into_response()
        }
        Err(error) => account_unreadable(error).into_response(),
    }
}

/// Signed-in credential change: the first-run `admin`/`admin` becomes the user's own name and password, and the
/// Settings profile uses the same route later. The current password is required, every session is ended, and the
/// caller is signed back in under the new account so the page does not bounce to the login form.
async fn change_credentials(
    State(ctx): State<Ctx>,
    ConnectInfo(peer): ConnectInfo<std::net::SocketAddr>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    let body = match decode(&body) {
        Ok(body) => body,
        Err(error) => return error.into_response(),
    };
    let current: String = match take(&body, "current_password") {
        Ok(value) => value,
        Err(error) => return error.into_response(),
    };
    let username: String = match take(&body, "username") {
        Ok(value) => value,
        Err(error) => return error.into_response(),
    };
    let password: String = match take(&body, "password") {
        Ok(value) => value,
        Err(error) => return error.into_response(),
    };
    match ctx.auth.verify_current(&current) {
        Ok(true) => {}
        Ok(false) => {
            // Not a 401: that one means the session ended, and the page answers it by asking to sign in again.
            return ApiError::new(
                StatusCode::FORBIDDEN,
                "wrong_password",
                "the current password is wrong",
            )
            .into_response();
        }
        Err(error) => return account_unreadable(error).into_response(),
    }
    if let Err(error) = ctx.auth.set_account(&username, &password) {
        return ApiError::invalid(error.to_string()).into_response();
    }
    match ctx
        .auth
        .login(client(&ctx, peer, &headers), &username, &password)
    {
        Ok(Login::Accepted(token)) => signed_in(&ctx, peer, &headers, &token),
        Ok(_) => {
            ApiError::internal("the account changed but could not be signed in").into_response()
        }
        Err(error) => account_unreadable(error).into_response(),
    }
}

async fn logout(State(ctx): State<Ctx>, headers: HeaderMap) -> Response {
    if let Some(token) = session_token(&headers) {
        ctx.auth.logout(token);
    }
    (
        [(
            header::SET_COOKIE,
            "session=; HttpOnly; SameSite=Strict; Path=/; Max-Age=0".to_owned(),
        )],
        StatusCode::NO_CONTENT,
    )
        .into_response()
}

/// Every `/api` route: a live session, and an origin that matches this host. While the account is still the deployed
/// `admin`/`admin`, only the commands the setup screen needs are allowed: the app is unusable until the user chooses
/// their own credentials, even if someone skips the UI and calls the API directly.
async fn require_session(State(ctx): State<Ctx>, request: Request, next: Next) -> Response {
    if !same_origin(&request) {
        return ApiError::new(
            StatusCode::FORBIDDEN,
            "cross_origin",
            "cross-origin requests are refused",
        )
        .into_response();
    }
    let session = match session_token(request.headers()).map(|token| ctx.auth.session(token)) {
        Some(Ok(session)) => session,
        Some(Err(failure)) => return account_unreadable(failure).into_response(),
        None => None,
    };
    match session {
        Some(default_account) => {
            let path = request.uri().path();
            let setup_command = matches!(
                path,
                "/api/get_app_info" | "/api/logout" | "/api/change_credentials"
            );
            if default_account && !setup_command {
                return ApiError::new(
                    StatusCode::FORBIDDEN,
                    "setup_required",
                    "choose your own username and password first",
                )
                .into_response();
            }
            // The browser may leave before the answer (a closed tab, a client timeout), and hyper then drops this future.
            // A command that already moved or deleted files must still write its log and settle the store, so it runs in
            // a task of its own.
            ctx.commands
                .spawn(next.run(request))
                .await
                .unwrap_or_else(|failure| {
                    ApiError::internal(format!("the command stopped: {failure}")).into_response()
                })
        }
        None => ApiError::unauthorized("log in first").into_response(),
    }
}

/// A browser sends `Origin` on cross-origin requests, and `Sec-Fetch-Site` on all of them. A matching origin is the
/// only one allowed; a request with neither is a local client (the CLI) or a same-origin navigation.
fn same_origin(request: &Request) -> bool {
    origin_ok(request.headers())
}

fn origin_ok(headers: &HeaderMap) -> bool {
    let host = headers
        .get(header::HOST)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default();
    if let Some(fetch_site) = headers.get("sec-fetch-site")
        && let Ok(site) = fetch_site.to_str()
        && site != "same-origin"
        && site != "none"
    {
        return false;
    }
    match headers.get(header::ORIGIN) {
        None => true,
        Some(origin) => origin
            .to_str()
            .ok()
            .and_then(|origin| origin.split_once("://").map(|(_, authority)| authority))
            .is_some_and(|authority| authority == host),
    }
}

fn session_token(headers: &HeaderMap) -> Option<&str> {
    headers
        .get(header::COOKIE)?
        .to_str()
        .ok()?
        .split(';')
        .find_map(|pair| pair.trim().strip_prefix("session="))
}

/// A command argument: the `camelCase` key the generated bindings send, or the `snake_case` one the Rust name
/// suggests.
/// A missing key is `null`, which deserializes to `None` for an optional argument and fails loudly for a required one.
fn take<T: serde::de::DeserializeOwned>(body: &Value, key: &str) -> Result<T, ApiError> {
    let camel = camel(key);
    let value = body
        .get(key)
        .or_else(|| body.get(&camel))
        .cloned()
        .unwrap_or(Value::Null);
    serde_json::from_value(value).map_err(|error| ApiError::invalid(format!("`{key}`: {error}")))
}

fn camel(snake: &str) -> String {
    let mut out = String::new();
    for (index, part) in snake.split('_').enumerate() {
        if index == 0 {
            out.push_str(part);
            continue;
        }
        let mut chars = part.chars();
        if let Some(first) = chars.next() {
            out.extend(first.to_uppercase());
            out.push_str(chars.as_str());
        }
    }
    out
}

/// The notice stream. Forwards each notice; a subscriber that falls behind is told to reset rather than being
/// handed a gap. There is no hello `invalidate_all`: a fresh browser already fetches once on mount, and a second
/// wave on connect duplicated every query (issue #78). The browser transport re-invalidates on SSE *reconnect*
/// so a late mid-session reset still lands.
async fn events(State(ctx): State<Ctx>) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    let live = BroadcastStream::new(ctx.events.subscribe()).map(|received| {
        let streamed = received.unwrap_or_else(|_| events::Streamed::new(&Notice::InvalidateAll));
        Ok(Event::default().event(streamed.name).data(streamed.data))
    });
    Sse::new(live).keep_alive(KeepAlive::default())
}

/// Decodes a command body: an empty body is "no arguments", anything else must be JSON.
fn decode(body: &axum::body::Bytes) -> Result<Value, ApiError> {
    if body.is_empty() {
        return Ok(Value::Null);
    }
    serde_json::from_slice(body)
        .map_err(|error| ApiError::invalid(format!("the arguments are not JSON: {error}")))
}

/// One `POST /api/<command>` per line of [`dss_api::commands!`]. The arguments are read under the names the list gives
/// them.
macro_rules! command_routes {
    ($(
        $(#[$doc:meta])*
        $kind:ident $module:ident :: $name:ident ( $( $arg:ident : $ty:ty ),* $(,)? ) -> $answer:ty;
    )*) => {
        fn command_routes() -> axum::Router<Ctx> {
            let mut router = axum::Router::new();
            $(
                router = router.route(
                    concat!("/api/", stringify!($name)),
                    post(|State(ctx): State<Ctx>, body: axum::body::Bytes| async move {
                        let _body: Value = decode(&body)?;
                        $( let $arg: $ty = take(&_body, stringify!($arg))?; )*
                        let answer: $answer = dss_api::run_command!(
                            $kind dss_api::$module::$name,
                            &ctx.api,
                            [$( $arg ),*],
                            move |event| {
                                ctx.events.send(events::Streamed::new(&event)).ok();
                            }
                        )?;
                        Ok::<_, ApiError>(Json(answer))
                    }),
                );
            )*
            router
        }
    };
}

dss_api::commands!(command_routes);

#[cfg(test)]
mod tests;
