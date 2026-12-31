//! Reads what earlier releases kept in the OS keychain (macOS Keychain, Windows Credential Manager), so the first
//! launch after the move to `secrets.json` can copy it. Nothing writes there any more. Release builds only.

use dss_core::secrets::{SecretError, SecretKey};

pub(crate) fn read(key: SecretKey) -> Result<Option<String>, SecretError> {
    match keyring::Entry::new("darksoulseek", key.name()).and_then(|entry| entry.get_password()) {
        Ok(value) => Ok(Some(value)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(error) => Err(SecretError(error.to_string())),
    }
}
