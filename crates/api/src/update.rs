//! Version check against the published `dist-manifest.json` (Help → About).

use std::collections::HashMap;
use std::time::Duration;

use serde::de::IgnoredAny;
use serde::{Deserialize, Serialize};
use specta::Type;

use crate::{Api, CommandError};

/// Where the latest manifest lives. The app fetches this; the UI never talks to GitHub.
const MANIFEST_URL: &str =
    "https://github.com/saint-james-fr/darksoulseek/releases/latest/download/dist-manifest.json";

const COMPOSE_HINT: &str = "docker compose pull && docker compose up -d";

/// Which artifact this process should offer. The shell picks it; the UI does not.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateChannel {
    DesktopMacosAarch64,
    DesktopMacosX64,
    DesktopWindowsNsis,
    DaemonLinuxX64,
    DaemonMacosArm64,
    DaemonMacosX64,
    DaemonWindowsX64,
    ServerGhcr,
}

impl UpdateChannel {
    /// The channel's name in the manifest.
    const fn key(self) -> &'static str {
        match self {
            Self::DesktopMacosAarch64 => "desktop-macos-aarch64",
            Self::DesktopMacosX64 => "desktop-macos-x64",
            Self::DesktopWindowsNsis => "desktop-windows-nsis",
            Self::DaemonLinuxX64 => "daemon-linux-x64",
            Self::DaemonMacosArm64 => "daemon-macos-arm64",
            Self::DaemonMacosX64 => "daemon-macos-x64",
            Self::DaemonWindowsX64 => "daemon-windows-x64",
            Self::ServerGhcr => "server-ghcr",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum UpdateStatusDto {
    UpToDate,
    Available,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum UpdateActionDto {
    OpenUrl { url: String },
    ShowPull { image: String, compose_hint: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct UpdateCheckDto {
    pub status: UpdateStatusDto,
    pub current: String,
    pub latest: Option<String>,
    pub notes_url: Option<String>,
    pub action: Option<UpdateActionDto>,
    /// Set when `status` is `unknown`: parse/network detail for diagnostics, not a toast.
    pub detail: Option<String>,
}

#[derive(Debug, Deserialize)]
struct Manifest {
    version: String,
    notes_url: String,
    channels: HashMap<String, Offer>,
}

/// What a channel offers: a file to download, or an image to pull.
#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum Offer {
    File {
        url: String,
    },
    Image {
        image: String,
    },
    /// A later version may publish something this one does not know; the rest of the manifest still counts.
    Other(IgnoredAny),
}

/// Soft check against the published manifest. Offline or a bad body → `unknown`, never an error.
pub async fn check_for_update<D, S, C>(api: &Api<D, S, C>) -> Result<UpdateCheckDto, CommandError> {
    Ok(check_at(MANIFEST_URL, &api.build.version, api.build.channel).await)
}

async fn check_at(url: &str, current: &str, channel: UpdateChannel) -> UpdateCheckDto {
    match fetch_manifest(url).await {
        Ok(body) => evaluate(current, channel, &body),
        Err(detail) => unknown(current, detail),
    }
}

fn unknown(current: &str, detail: String) -> UpdateCheckDto {
    UpdateCheckDto {
        status: UpdateStatusDto::Unknown,
        current: current.to_owned(),
        latest: None,
        notes_url: None,
        action: None,
        detail: Some(detail),
    }
}

#[expect(
    clippy::disallowed_methods,
    reason = "update check is shell ops against GitHub Releases, not a domain adapter"
)]
async fn fetch_manifest(url: &str) -> Result<String, String> {
    dss_core::crypto::install_crypto_provider();
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .build()
        .map_err(|error| error.to_string())?;
    let response = client
        .get(url)
        .send()
        .await
        .map_err(|error| error.to_string())?;
    if !response.status().is_success() {
        return Err(format!("manifest HTTP {}", response.status()));
    }
    response.text().await.map_err(|error| error.to_string())
}

/// Compare the running version to a manifest body. No I/O.
fn evaluate(current: &str, channel: UpdateChannel, body: &str) -> UpdateCheckDto {
    let current = current.trim().trim_start_matches('v');
    let parsed = match serde_json::from_str::<Manifest>(body) {
        Ok(manifest) => manifest,
        Err(error) => return unknown(current, format!("manifest: {error}")),
    };

    let latest = parsed.version.trim().trim_start_matches('v').to_owned();
    let Some(order) = cmp_semver(&latest, current) else {
        return UpdateCheckDto {
            status: UpdateStatusDto::Unknown,
            current: current.to_owned(),
            latest: Some(latest),
            notes_url: Some(parsed.notes_url),
            action: None,
            detail: Some("could not compare versions".to_owned()),
        };
    };

    if order != std::cmp::Ordering::Greater {
        return UpdateCheckDto {
            status: UpdateStatusDto::UpToDate,
            current: current.to_owned(),
            latest: Some(latest),
            notes_url: Some(parsed.notes_url),
            action: None,
            detail: None,
        };
    }

    let action = match channel_action(channel, &parsed.channels) {
        Ok(action) => Some(action),
        Err(detail) => {
            return UpdateCheckDto {
                status: UpdateStatusDto::Unknown,
                current: current.to_owned(),
                latest: Some(latest),
                notes_url: Some(parsed.notes_url),
                action: None,
                detail: Some(detail),
            };
        }
    };

    UpdateCheckDto {
        status: UpdateStatusDto::Available,
        current: current.to_owned(),
        latest: Some(latest),
        notes_url: Some(parsed.notes_url),
        action,
        detail: None,
    }
}

fn channel_action(
    channel: UpdateChannel,
    channels: &HashMap<String, Offer>,
) -> Result<UpdateActionDto, String> {
    match channels.get(channel.key()) {
        Some(Offer::File { url }) => Ok(UpdateActionDto::OpenUrl { url: url.clone() }),
        Some(Offer::Image { image }) => Ok(UpdateActionDto::ShowPull {
            image: image.clone(),
            compose_hint: COMPOSE_HINT.to_owned(),
        }),
        Some(Offer::Other(_)) | None => Err(format!("manifest missing channel {}", channel.key())),
    }
}

fn cmp_semver(left: &str, right: &str) -> Option<std::cmp::Ordering> {
    Some(parse_semver(left)?.cmp(&parse_semver(right)?))
}

fn parse_semver(value: &str) -> Option<(u64, u64, u64)> {
    let core = value.split(['-', '+']).next()?;
    let mut parts = core.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    let patch = parts.next()?.parse().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((major, minor, patch))
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURE: &str = r#"{
      "version": "2.2.0",
      "notes_url": "https://github.com/saint-james-fr/darksoulseek/releases/tag/v2.2.0",
      "channels": {
        "desktop-macos-aarch64": {
          "url": "https://github.com/saint-james-fr/darksoulseek/releases/download/v2.2.0/darksoulseek_2.2.0_aarch64.dmg",
          "sha256": "abc"
        },
        "server-ghcr": {
          "image": "ghcr.io/saint-james-fr/darksoulseek:2.2.0"
        }
      }
    }"#;

    #[test]
    fn available_opens_the_channel_url() {
        let result = evaluate("2.1.0", UpdateChannel::DesktopMacosAarch64, FIXTURE);
        assert_eq!(result.status, UpdateStatusDto::Available);
        assert_eq!(result.latest.as_deref(), Some("2.2.0"));
        assert_eq!(
            result.action,
            Some(UpdateActionDto::OpenUrl {
                url: "https://github.com/saint-james-fr/darksoulseek/releases/download/v2.2.0/darksoulseek_2.2.0_aarch64.dmg"
                    .to_owned()
            })
        );
    }

    #[test]
    fn server_channel_shows_pull() {
        let result = evaluate("2.1.0", UpdateChannel::ServerGhcr, FIXTURE);
        assert_eq!(result.status, UpdateStatusDto::Available);
        assert_eq!(
            result.action,
            Some(UpdateActionDto::ShowPull {
                image: "ghcr.io/saint-james-fr/darksoulseek:2.2.0".to_owned(),
                compose_hint: COMPOSE_HINT.to_owned(),
            })
        );
    }

    #[test]
    fn same_version_is_up_to_date() {
        let result = evaluate("2.2.0", UpdateChannel::DesktopMacosAarch64, FIXTURE);
        assert_eq!(result.status, UpdateStatusDto::UpToDate);
        assert!(result.action.is_none());
    }

    #[test]
    fn missing_channel_is_unknown() {
        let result = evaluate("2.1.0", UpdateChannel::DesktopWindowsNsis, FIXTURE);
        assert_eq!(result.status, UpdateStatusDto::Unknown);
        assert!(result.detail.is_some());
    }

    #[test]
    fn a_channel_of_a_later_version_does_not_spoil_the_manifest() {
        let manifest = FIXTURE.replace(r#""server-ghcr""#, r#""brew": ["later"], "server-ghcr""#);
        let result = evaluate("2.1.0", UpdateChannel::ServerGhcr, &manifest);
        assert_eq!(result.status, UpdateStatusDto::Available);
    }

    #[test]
    fn bad_json_is_unknown() {
        let result = evaluate("2.1.0", UpdateChannel::DesktopMacosAarch64, "{");
        assert_eq!(result.status, UpdateStatusDto::Unknown);
    }

    #[tokio::test]
    async fn a_manifest_nobody_serves_is_unknown() {
        // Port 1 on loopback: nothing listens there.
        let url = "http://127.0.0.1:1/dist-manifest.json";
        let result = check_at(url, "2.1.0", UpdateChannel::ServerGhcr).await;
        assert_eq!(result.status, UpdateStatusDto::Unknown);
        assert_eq!(result.current, "2.1.0");
        assert!(result.detail.is_some());
    }
}
