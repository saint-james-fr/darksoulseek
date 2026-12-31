//! The Secrets port: tokens and passwords live in `<data>/secrets.json` at 0600 (`dss_runtime::secrets`), never in `SQLite` or a
//! webview.

use std::fmt::Debug;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SecretKey {
    DiscogsToken,
    SoulseekPassword,
    /// The key the bundled slskd is started with; generated once and kept.
    BundledSlskdKey,
    /// The key of the user's own slskd (External mode).
    ExternalSlskdKey,
}

impl SecretKey {
    /// Every key, for the moves that copy or check all of them at once.
    pub const ALL: [Self; 4] = [
        Self::DiscogsToken,
        Self::SoulseekPassword,
        Self::BundledSlskdKey,
        Self::ExternalSlskdKey,
    ];

    /// The entry's name.
    pub const fn name(self) -> &'static str {
        match self {
            Self::DiscogsToken => "discogs-token",
            Self::SoulseekPassword => "soulseek-password",
            Self::BundledSlskdKey => "slskd-api-key",
            Self::ExternalSlskdKey => "external-slskd-api-key",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("the saved tokens and passwords cannot be used: {0}")]
pub struct SecretError(pub String);

/// Synchronous, because file and keychain calls are; `App` calls it off the async threads.
pub trait SecretStore: Send + Sync + Debug + 'static {
    fn get(&self, key: SecretKey) -> Result<Option<String>, SecretError>;
    fn set(&self, key: SecretKey, value: &str) -> Result<(), SecretError>;
    fn delete(&self, key: SecretKey) -> Result<(), SecretError>;
}
