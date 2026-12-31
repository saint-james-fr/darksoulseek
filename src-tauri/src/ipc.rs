//! The webview's contract: the commands of `dss-api` and the events it sends. `just bindings` turns this module into
//! `web/src/shared/ipc/bindings.ts`; `just check` fails when the two differ.

use dss_api::manual::LookupProgress;
use dss_api::notice::{Event, Notice};
use dss_api::tools::MaintenanceProgress;
use serde::Serialize;
use specta::datatype::DataType;
use specta::{Type, Types};
use tauri::{AppHandle, State, Wry};
use tauri_specta::{Builder, Event as _, collect_commands, collect_events};
use tracing::warn;

/// An event of `dss-api` on Tauri's bridge: that crate knows nothing of Tauri, and this one cannot implement a Tauri
/// trait on its types.
#[derive(Debug, Clone, Serialize)]
pub(crate) struct Emitted<E>(E);

impl<E: Event> Type for Emitted<E> {
    fn definition(types: &mut Types) -> DataType {
        E::definition(types)
    }
}

impl<E: Event> tauri_specta::Event for Emitted<E> {
    const NAME: &'static str = E::NAME;
}

/// Sends one event to the webview. A failure is logged: nobody is waiting for the answer.
pub(crate) fn emit<E: Event>(handle: &AppHandle, event: E) {
    if let Err(failure) = Emitted(event).emit(handle) {
        warn!(%failure, event = E::NAME, "could not send an event to the webview");
    }
}

pub use dss_api::CommandError;

/// What every Tauri command takes: the same surface the daemon's HTTP routes call.
pub(crate) type Api = dss_api::Api<crate::AppDiscogs, crate::AppEngine, crate::AppConnect>;

/// One Tauri command per line of [`dss_api::commands!`], and the builder that registers them all.
macro_rules! tauri_commands {
    ($(
        $(#[$doc:meta])*
        $kind:ident $module:ident :: $name:ident ( $( $arg:ident : $ty:ty ),* $(,)? ) -> $answer:ty;
    )*) => {
        $(
            $(#[$doc])*
            #[tauri::command]
            #[specta::specta]
            async fn $name(
                api: State<'_, Api>,
                _handle: AppHandle,
                $( $arg: $ty ),*
            ) -> Result<$answer, CommandError> {
                dss_api::run_command!(
                    $kind dss_api::$module::$name,
                    &api,
                    [$( $arg ),*],
                    move |event| emit(&_handle, event)
                )
            }
        )*

        pub fn builder() -> Builder<Wry> {
            Builder::<Wry>::new()
                .commands(collect_commands![$( $name ),*])
                .events(collect_events![
                    Emitted<Notice>,
                    Emitted<LookupProgress>,
                    Emitted<MaintenanceProgress>
                ])
                .disable_serde_phases()
                .mocks()
        }
    };
}

dss_api::commands!(tauri_commands);
