//! The daemon's account: one username and password, hashed on disk, and sessions held in memory.
//!
//! There is no user table and no email: this is one person's tool on one person's box. The first account comes from
//! `--bootstrap-admin` or `darksoulseekd passwd`, never from the network. A file that is there but cannot be read is an
//! error everywhere, not "no account yet". Sessions die with the process, so a restart logs every browser out.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use anyhow::Context as _;
use argon2::Argon2;
use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use rand_core::OsRng;
use serde::{Deserialize, Serialize};

/// The file the account lives in, inside the data directory.
const FILE: &str = "password";

/// The name a legacy hash-only file (and `passwd` without a name) uses.
pub(crate) const DEFAULT_USERNAME: &str = "admin";

/// The shortest password a new account may have. Long enough to refuse `admin` itself, which the forced change is for.
const MIN_PASSWORD_CHARS: usize = 8;

/// How long a browser stays logged in. Restarting the daemon ends every session regardless.
const SESSION_TTL: Duration = Duration::from_hours(12);

/// How many failed attempts in the window before the daemon refuses to try, and for how long.
const FAILURE_LIMIT: usize = 5;
const FAILURE_WINDOW: Duration = Duration::from_mins(5);

/// What is stored: the name and the argon2 hash. The file is 0600.
#[derive(Debug, Serialize, Deserialize)]
struct Stored {
    username: String,
    hash: String,
    /// Written only by the `--bootstrap-admin` first start. The UI forces a credential change while it is true.
    #[serde(default)]
    default: bool,
}

/// What a login attempt did.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Login {
    /// The session token to put in the cookie.
    Accepted(String),
    WrongPassword,
    /// Too many wrong passwords too recently: the caller answers 429 and tries later.
    Throttled,
}

/// What the login page needs to know before it draws a form.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Status {
    pub username: Option<String>,
    /// True while the account is still the deployed `admin`/`admin` bootstrap, so the UI can refuse the app.
    pub default_account: bool,
}

/// A signed-in browser. It holds the hash it signed in with, so a password changed by any process ends it.
#[derive(Debug)]
struct Session {
    expiry: Instant,
    hash: String,
}

#[derive(Debug)]
pub(crate) struct Auth {
    path: PathBuf,
    sessions: Mutex<HashMap<String, Session>>,
    /// Wrong passwords by where they came from, so a stranger's guesses never lock the owner out.
    failures: Mutex<HashMap<IpAddr, Vec<Instant>>>,
}

impl Auth {
    pub(crate) fn new(data_dir: &Path) -> Self {
        Self {
            path: data_dir.join(FILE),
            sessions: Mutex::new(HashMap::new()),
            failures: Mutex::new(HashMap::new()),
        }
    }

    /// Whether an account exists at all. The daemon refuses to serve without one, or with one it cannot read.
    pub(crate) fn is_configured(&self) -> anyhow::Result<bool> {
        Ok(self.read()?.is_some())
    }

    pub(crate) fn status(&self) -> anyhow::Result<Status> {
        let account = self.read()?;
        Ok(Status {
            default_account: account.as_ref().is_some_and(|account| account.default),
            username: account.map(|account| account.username),
        })
    }

    /// The deployed first start: `admin`/`admin`, flagged so the UI can force a real account before the app loads.
    /// Returns whether it created anything; an existing account is never touched.
    pub(crate) fn bootstrap_admin(&self) -> anyhow::Result<bool> {
        if self.read()?.is_some() {
            return Ok(false);
        }
        self.write_account(DEFAULT_USERNAME, "admin", true)?;
        Ok(true)
    }

    /// Whether this password matches the stored account. Used by the authenticated change-credentials route.
    pub(crate) fn verify_current(&self, password: &str) -> anyhow::Result<bool> {
        self.read()?
            .map_or(Ok(false), |account| matches(&account, password))
    }

    /// Creates or replaces the account. Every session ends: a new password signs everyone out. The account is no
    /// longer the bootstrap one, so the UI stops forcing a change.
    pub(crate) fn set_account(&self, username: &str, password: &str) -> anyhow::Result<()> {
        anyhow::ensure!(
            password.trim().chars().count() >= MIN_PASSWORD_CHARS,
            "the password needs at least {MIN_PASSWORD_CHARS} characters"
        );
        self.write_account(username, password, false)
    }

    fn write_account(&self, username: &str, password: &str, default: bool) -> anyhow::Result<()> {
        let username = username.trim();
        anyhow::ensure!(!username.is_empty(), "the username cannot be empty");
        let salt = SaltString::generate(&mut OsRng);
        let hash = Argon2::default()
            .hash_password(password.as_bytes(), &salt)
            .map_err(|error| anyhow::anyhow!("hashing the password: {error}"))?
            .to_string();
        let stored = serde_json::to_vec_pretty(&Stored {
            username: username.to_owned(),
            hash,
            default,
        })?;
        dss_runtime::private_file::write(&self.path, &stored)
            .with_context(|| format!("writing {}", self.path.display()))?;
        self.sessions
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clear();
        self.failures
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clear();
        Ok(())
    }

    pub(crate) fn login(
        &self,
        from: IpAddr,
        username: &str,
        password: &str,
    ) -> anyhow::Result<Login> {
        let from = network_of(from);
        if self.throttled(from) {
            return Ok(Login::Throttled);
        }
        let Some(hash) = self.verify(username, password)? else {
            self.record_failure(from);
            return Ok(Login::WrongPassword);
        };
        Ok(Login::Accepted(self.mint(hash)?))
    }

    /// The live session this token names, as whether it belongs to the default account. `None` is "sign in first".
    #[expect(
        clippy::disallowed_methods,
        reason = "session expiry is wall-clock time, and the daemon has no clock port"
    )]
    pub(crate) fn session(&self, token: &str) -> anyhow::Result<Option<bool>> {
        let now = Instant::now();
        let hash = {
            let mut sessions = self
                .sessions
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            sessions.retain(|_, session| session.expiry > now);
            match sessions.get(token) {
                Some(session) => session.hash.clone(),
                None => return Ok(None),
            }
        };
        Ok(self
            .read()?
            .filter(|account| account.hash == hash)
            .map(|account| account.default))
    }

    pub(crate) fn logout(&self, token: &str) {
        self.sessions
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(token);
    }

    /// The stored account, or an error when the file is unreadable. A file that holds a bare hash (written before the
    /// account had a name) is read as `admin`'s.
    fn read(&self) -> anyhow::Result<Option<Stored>> {
        let text = match std::fs::read_to_string(&self.path) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => {
                return Err(error).with_context(|| format!("reading {}", self.path.display()));
            }
        };
        let text = text.trim();
        anyhow::ensure!(
            !text.is_empty(),
            "{} is empty; set the account again with `darksoulseekd passwd`",
            self.path.display()
        );
        if text.starts_with('{') {
            return Ok(Some(serde_json::from_str(text).with_context(|| {
                format!(
                    "parsing {}; set the account again with `darksoulseekd passwd`",
                    self.path.display()
                )
            })?));
        }
        Ok(Some(Stored {
            username: DEFAULT_USERNAME.to_owned(),
            hash: text.to_owned(),
            default: false,
        }))
    }

    /// The account's hash when the name and the password both match.
    fn verify(&self, username: &str, password: &str) -> anyhow::Result<Option<String>> {
        let Some(account) = self.read()? else {
            return Ok(None);
        };
        Ok(
            (account.username == username.trim() && matches(&account, password)?)
                .then_some(account.hash),
        )
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "attempt throttling is wall-clock time, and the daemon has no clock port"
    )]
    fn throttled(&self, from: IpAddr) -> bool {
        let now = Instant::now();
        let mut failures = self
            .failures
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        // Every address is pruned here, so the map holds five minutes of failures and nothing older.
        failures.retain(|_, attempts| {
            attempts.retain(|at| now.duration_since(*at) < FAILURE_WINDOW);
            !attempts.is_empty()
        });
        failures
            .get(&from)
            .is_some_and(|attempts| attempts.len() >= FAILURE_LIMIT)
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "attempt throttling is wall-clock time, and the daemon has no clock port"
    )]
    fn record_failure(&self, from: IpAddr) {
        self.failures
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .entry(from)
            .or_default()
            .push(Instant::now());
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "session expiry is wall-clock time, and the daemon has no clock port"
    )]
    fn mint(&self, hash: String) -> anyhow::Result<String> {
        let mut bytes = [0_u8; 32];
        getrandom::fill(&mut bytes)
            .map_err(|error| anyhow::anyhow!("the OS failed to supply randomness: {error}"))?;
        let mut token = String::with_capacity(64);
        for byte in bytes {
            let _ = write!(token, "{byte:02x}");
        }
        self.sessions
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(
                token.clone(),
                Session {
                    expiry: Instant::now() + SESSION_TTL,
                    hash,
                },
            );
        Ok(token)
    }
}

fn matches(account: &Stored, password: &str) -> anyhow::Result<bool> {
    let parsed = PasswordHash::new(&account.hash)
        .map_err(|error| anyhow::anyhow!("the stored password hash is unreadable: {error}"))?;
    Ok(Argon2::default()
        .verify_password(password.as_bytes(), &parsed)
        .is_ok())
}

/// One household is one source of guesses: an IPv6 machine picks any address of its /64, so the /64 is what counts.
fn network_of(address: IpAddr) -> IpAddr {
    match address.to_canonical() {
        IpAddr::V4(address) => address.into(),
        IpAddr::V6(address) => std::net::Ipv6Addr::from_bits(address.to_bits() >> 64 << 64).into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOME: IpAddr = IpAddr::V4(std::net::Ipv4Addr::LOCALHOST);

    fn auth() -> (tempfile::TempDir, Auth) {
        let dir = tempfile::tempdir().unwrap();
        let auth = Auth::new(dir.path());
        (dir, auth)
    }

    fn accepted(login: Login) -> String {
        let Login::Accepted(token) = login else {
            panic!("expected a session, got {login:?}");
        };
        token
    }

    #[test]
    fn an_account_is_hashed_and_signs_in() {
        let (_dir, auth) = auth();
        assert!(!auth.is_configured().unwrap());
        auth.set_account("admin", "correct horse").unwrap();
        assert!(auth.is_configured().unwrap());
        assert_eq!(auth.status().unwrap().username.as_deref(), Some("admin"));

        accepted(auth.login(HOME, "admin", "correct horse").unwrap());
        assert_eq!(
            auth.login(HOME, "admin", "wrong").unwrap(),
            Login::WrongPassword
        );
        assert_eq!(
            auth.login(HOME, "someone", "correct horse").unwrap(),
            Login::WrongPassword,
            "the name is part of the credential"
        );
    }

    #[test]
    fn a_session_lives_until_it_is_dropped() {
        let (_dir, auth) = auth();
        auth.set_account("admin", "long enough").unwrap();
        let token = accepted(auth.login(HOME, "admin", "long enough").unwrap());
        assert_eq!(auth.session(&token).unwrap(), Some(false));
        auth.logout(&token);
        assert_eq!(auth.session(&token).unwrap(), None);
    }

    #[test]
    fn a_new_password_ends_every_session() {
        let (_dir, auth) = auth();
        auth.set_account("admin", "long enough").unwrap();
        let token = accepted(auth.login(HOME, "admin", "long enough").unwrap());
        auth.set_account("admin", "another one").unwrap();
        assert_eq!(auth.session(&token).unwrap(), None);
    }

    #[test]
    fn too_many_wrong_passwords_are_refused() {
        let (_dir, auth) = auth();
        auth.set_account("admin", "long enough").unwrap();
        for _ in 0..FAILURE_LIMIT {
            assert_eq!(
                auth.login(HOME, "admin", "wrong").unwrap(),
                Login::WrongPassword
            );
        }
        assert_eq!(
            auth.login(HOME, "admin", "long enough").unwrap(),
            Login::Throttled
        );
    }

    #[test]
    fn empty_names_and_short_passwords_are_refused() {
        let (_dir, auth) = auth();
        assert!(auth.set_account("  ", "long enough").is_err());
        assert!(auth.set_account("admin", "         ").is_err());
        assert!(auth.set_account("admin", "7 chars").is_err());
    }

    #[test]
    fn the_forced_change_refuses_the_default_password() {
        let (_dir, auth) = auth();
        auth.bootstrap_admin().unwrap();
        assert!(auth.set_account("admin", "admin").is_err());
        assert!(auth.status().unwrap().default_account);
    }

    #[test]
    fn a_bootstrap_account_is_admin_and_flagged_for_the_forced_change() {
        let (_dir, auth) = auth();
        assert!(auth.bootstrap_admin().unwrap());
        let status = auth.status().unwrap();
        assert!(status.default_account);
        assert_eq!(status.username.as_deref(), Some("admin"));
        accepted(auth.login(HOME, "admin", "admin").unwrap());
        assert!(
            !auth.bootstrap_admin().unwrap(),
            "an existing account is never overwritten"
        );
    }

    #[test]
    fn setting_an_account_clears_the_default_flag_and_the_throttle() {
        let (_dir, auth) = auth();
        auth.bootstrap_admin().unwrap();
        for _ in 0..FAILURE_LIMIT {
            assert_eq!(
                auth.login(HOME, "admin", "wrong").unwrap(),
                Login::WrongPassword
            );
        }
        auth.set_account("maxence", "new password").unwrap();
        let status = auth.status().unwrap();
        assert!(!status.default_account);
        assert_eq!(status.username.as_deref(), Some("maxence"));
        assert!(auth.verify_current("new password").unwrap());
        assert!(!auth.verify_current("admin").unwrap());
        accepted(auth.login(HOME, "maxence", "new password").unwrap());
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "the test writes the hash-only file a pre-account daemon left"
    )]
    #[test]
    fn a_legacy_hash_only_file_signs_in_as_admin() {
        let dir = tempfile::tempdir().unwrap();
        let salt = SaltString::generate(&mut OsRng);
        let hash = Argon2::default()
            .hash_password(b"old", &salt)
            .unwrap()
            .to_string();
        std::fs::write(dir.path().join(FILE), hash).unwrap();
        let auth = Auth::new(dir.path());

        assert!(auth.is_configured().unwrap());
        assert_eq!(auth.status().unwrap().username.as_deref(), Some("admin"));
        accepted(auth.login(HOME, "admin", "old").unwrap());
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "the test damages the file the way an interrupted write did"
    )]
    #[test]
    fn a_damaged_account_file_is_an_error_and_never_a_free_seat() {
        for damaged in ["", "  \n", "{", r#"{"username":"owner"}"#] {
            let (dir, auth) = auth();
            auth.set_account("owner", "long enough").unwrap();
            let token = accepted(auth.login(HOME, "owner", "long enough").unwrap());
            std::fs::write(dir.path().join(FILE), damaged).unwrap();

            assert!(auth.is_configured().is_err(), "{damaged:?}");
            assert!(auth.status().is_err(), "{damaged:?}");
            assert!(auth.login(HOME, "owner", "long enough").is_err());
            assert!(auth.session(&token).is_err(), "{damaged:?}");
            assert!(auth.bootstrap_admin().is_err(), "{damaged:?}");
            assert_eq!(
                std::fs::read_to_string(dir.path().join(FILE)).unwrap(),
                damaged,
                "no admin/admin was written over it"
            );

            // The way out needs the machine itself.
            auth.set_account("owner", "a new start").unwrap();
            accepted(auth.login(HOME, "owner", "a new start").unwrap());
        }
    }

    #[test]
    fn a_password_set_by_another_process_ends_the_sessions() {
        let (dir, auth) = auth();
        auth.set_account("owner", "long enough").unwrap();
        let token = accepted(auth.login(HOME, "owner", "long enough").unwrap());

        // `darksoulseekd passwd` beside the running daemon.
        Auth::new(dir.path())
            .set_account("owner", "another one")
            .unwrap();

        assert_eq!(auth.session(&token).unwrap(), None);
    }

    #[test]
    fn a_stranger_guessing_does_not_lock_the_owner_out() {
        let (_dir, auth) = auth();
        auth.set_account("owner", "long enough").unwrap();
        let stranger = |last: u32| -> IpAddr { format!("2001:db8::{last:x}").parse().unwrap() };
        for last in 0..5 {
            assert_eq!(
                auth.login(stranger(last), "owner", "guess").unwrap(),
                Login::WrongPassword
            );
        }

        assert_eq!(
            auth.login(stranger(99), "owner", "long enough").unwrap(),
            Login::Throttled,
            "another address of the same network is the same guesser"
        );
        accepted(auth.login(HOME, "owner", "long enough").unwrap());
    }
}
