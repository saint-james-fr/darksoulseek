//! How core errors read to a client. One mapping for both transports: the Tauri wrapper and the HTTP route return
//! the same `{ code, message }`, so a page's error handling does not depend on how it reached the app.

use domain::{DownloadBlocked, Rejected};
use dss_core::manual::ManualError;
use dss_core::release::HandleError;
use dss_core::settings::SettingsError;

use crate::CommandError;

impl From<ManualError> for CommandError {
    fn from(error: ManualError) -> Self {
        match error {
            ManualError::NoToken => Self::Invalid {
                message: "Connect Discogs in Settings first".to_owned(),
            },
            ManualError::Discogs(error) => Self::Unavailable {
                message: error.to_string(),
            },
            // Not a failure the user has to fix: the release they picked is already theirs.
            ManualError::AlreadyHeld { release } => Self::Invalid {
                message: format!(
                    "That release is already in your library (release {}).",
                    release.0
                ),
            },
            ManualError::UnknownSearch | ManualError::UnknownSuggestion => Self::Invalid {
                message: error.to_string(),
            },
            ManualError::Store(error) => Self::from(error),
            ManualError::Release(error) => Self::from(error),
            ManualError::Tags(message) => Self::Internal { message },
        }
    }
}

impl From<HandleError> for CommandError {
    fn from(error: HandleError) -> Self {
        let message = error.to_string();
        match error {
            HandleError::Rejected(Rejected::NothingToDownload(
                DownloadBlocked::UnverifiedFile { .. },
            )) => Self::Unverified { message },
            HandleError::Rejected(_) | HandleError::UnknownRelease(_) => Self::Invalid { message },
            HandleError::Store(_) => Self::Internal { message },
        }
    }
}

impl From<SettingsError> for CommandError {
    fn from(error: SettingsError) -> Self {
        let message = error.to_string();
        match error {
            SettingsError::FolderNotAbsolute(_)
            | SettingsError::LibraryNotSeparate
            | SettingsError::SharedFolderRefused
            | SettingsError::TokenRequired
            | SettingsError::TokenRejected
            | SettingsError::FoldersMissing
            | SettingsError::DiscogsMissing
            | SettingsError::SoulseekMissing
            | SettingsError::UsernameRequired
            | SettingsError::DevLiveAccount
            | SettingsError::PasswordRequired
            | SettingsError::AccountSwapNeedsConfirm { .. }
            | SettingsError::EngineUrlInvalid
            | SettingsError::EngineKeyRequired
            | SettingsError::EngineKeyRejected => Self::Invalid { message },
            SettingsError::DiscogsUnavailable(_) | SettingsError::EngineUnavailable(_) => {
                Self::Unavailable { message }
            }
            SettingsError::Secret(_) | SettingsError::Store(_) => Self::Internal { message },
        }
    }
}

#[cfg(test)]
mod tests {
    use domain::{MatchProblem, Position, ReleaseId};

    use super::*;

    #[test]
    fn a_refused_release_command_reaches_the_page_without_type_names() {
        for (error, expected) in [
            (
                HandleError::Rejected(Rejected::TrackNotWanted(Position("A1".into()))),
                "track A1 is not wanted",
            ),
            (
                HandleError::UnknownRelease(ReleaseId(7)),
                "release 7 not found",
            ),
        ] {
            let CommandError::Invalid { message } = CommandError::from(error) else {
                panic!("a refused command is one the user can fix");
            };
            assert_eq!(message, expected);
        }
    }

    #[test]
    fn only_a_file_the_matcher_doubts_can_be_taken_anyway() {
        let refused = |blocked| {
            let error = HandleError::Rejected(Rejected::NothingToDownload(blocked));
            CommandError::from(ManualError::Release(error))
        };
        let position = Position("1".into());

        let doubted = refused(DownloadBlocked::UnverifiedFile {
            position: position.clone(),
            problem: MatchProblem::Length,
        });
        assert!(matches!(doubted, CommandError::Unverified { .. }));
        let absent = refused(DownloadBlocked::NoFileForTrack(position));
        assert!(matches!(absent, CommandError::Invalid { .. }));
    }
}
