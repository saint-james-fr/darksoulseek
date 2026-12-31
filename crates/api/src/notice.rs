//! What a client hears without asking, over the webview's event bridge or the daemon's event stream.

use domain::ReleaseId;
use serde::{Deserialize, Serialize};
use specta::Type;

use crate::manual::LookupProgress;
use crate::tools::MaintenanceProgress;

/// A payload both transports send, under the one name a client listens for.
pub trait Event: Clone + Serialize + Type + 'static {
    const NAME: &'static str;
}

impl Event for Notice {
    const NAME: &'static str = "notice";
}

impl Event for LookupProgress {
    const NAME: &'static str = "lookup-progress";
}

impl Event for MaintenanceProgress {
    const NAME: &'static str = "maintenance-progress";
}

/// What changed in the app. `InvalidateAll` when a client fell behind and some notices were lost.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Notice {
    ReleaseChanged {
        release: u32,
        /// Filed paths or album folder changed; on-disk artwork may differ.
        #[serde(default)]
        library_disk: bool,
    },
    /// Ask `get_engine_status` again.
    EngineChanged,
    /// The floor or the tier order changed: every release page's candidates rank differently.
    RankingChanged,
    /// The stored settings changed: every page that shows them rereads.
    SettingsChanged,
    /// Ask `get_needs_you` again.
    NeedsYouChanged,
    /// The menu asked for a page (story 2.3). The window is already open — the menu cannot reach a hidden one — so
    /// this only moves the router, which is the one thing a menu item can meaningfully ask for.
    ShowPage {
        page: String,
    },
    InvalidateAll,
}

impl From<dss_core::Notice> for Notice {
    fn from(notice: dss_core::Notice) -> Self {
        match notice {
            dss_core::Notice::ReleaseChanged {
                release,
                library_disk,
            } => release_changed(release, library_disk),
            // The client refetches the release either way; its search activity is part of the row.
            dss_core::Notice::JobsChanged(release) => release_changed(release, false),
            dss_core::Notice::EngineChanged => Self::EngineChanged,
            dss_core::Notice::RankingChanged => Self::RankingChanged,
            dss_core::Notice::SettingsChanged => Self::SettingsChanged,
            dss_core::Notice::NeedsYouChanged => Self::NeedsYouChanged,
        }
    }
}

/// A release id the wire cannot carry refreshes everything instead.
fn release_changed(release: ReleaseId, library_disk: bool) -> Notice {
    u32::try_from(release.0).map_or(Notice::InvalidateAll, |release| Notice::ReleaseChanged {
        release,
        library_disk,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The browser and the webview both read this JSON, so its keys are a contract.
    #[test]
    fn each_core_notice_has_one_wire_form() {
        let wire = |notice: dss_core::Notice| serde_json::to_string(&Notice::from(notice)).unwrap();

        assert_eq!(
            wire(dss_core::Notice::ReleaseChanged {
                release: ReleaseId(7),
                library_disk: true,
            }),
            r#"{"kind":"release_changed","release":7,"library_disk":true}"#
        );
        assert_eq!(
            wire(dss_core::Notice::JobsChanged(ReleaseId(7))),
            r#"{"kind":"release_changed","release":7,"library_disk":false}"#
        );
        assert_eq!(
            wire(dss_core::Notice::JobsChanged(ReleaseId(i64::MAX))),
            r#"{"kind":"invalidate_all"}"#
        );
        for (notice, kind) in [
            (dss_core::Notice::EngineChanged, "engine_changed"),
            (dss_core::Notice::RankingChanged, "ranking_changed"),
            (dss_core::Notice::SettingsChanged, "settings_changed"),
            (dss_core::Notice::NeedsYouChanged, "needs_you_changed"),
        ] {
            assert_eq!(wire(notice), format!(r#"{{"kind":"{kind}"}}"#));
        }
    }
}
