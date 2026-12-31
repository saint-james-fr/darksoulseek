//! The command surface without a transport: the functions the Tauri IPC and the daemon's HTTP routes both call. A
//! wrapper and a route stay a few lines over the same function, so the two transports cannot drift.
//!
//! A command takes [`App`] when the store is all it needs, and [`Api`] when it reaches outside: Discogs, slskd, the
//! inbound port or the data folder.

pub mod auto;
mod commands;
pub mod diagnostics;
pub mod engine;
mod errors;
pub mod legacy;
pub mod library;
pub mod library_maintenance;
pub mod maintenance;
pub mod manual;
pub mod needs_you;
pub mod notice;
pub mod palette;
pub mod release;
pub mod report;
pub mod settings;
pub mod tools;
pub mod update;

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use dss_core::App;
use dss_core::engine::PortCheck;
use dss_core::store::StoreError;
use dss_runtime::Paths;
use serde::Serialize;
use specta::Type;

use crate::update::UpdateChannel;

/// What a command needs: the app, its paths, and the clients the shell built.
#[derive(Debug, Clone)]
pub struct Api<D, S, C> {
    pub app: App,
    pub paths: Paths,
    pub discogs: Arc<D>,
    pub engine: Arc<S>,
    pub connect: C,
    pub port: Arc<dyn Ports>,
    pub build: Build,
}

/// Which app this is: the version the Help page shows, and the download the update check offers.
#[derive(Debug, Clone)]
pub struct Build {
    pub version: String,
    pub channel: UpdateChannel,
}

impl<D, S, C> std::ops::Deref for Api<D, S, C> {
    type Target = App;

    fn deref(&self) -> &Self::Target {
        &self.app
    }
}

/// What the app asks about the inbound port. A trait because `just scratch` answers without the internet, and the
/// daemon might never ask at all.
pub trait Ports: Send + Sync + std::fmt::Debug + 'static {
    fn check<'a>(&'a self, port: u16) -> Pin<Box<dyn Future<Output = PortCheck> + Send + 'a>>;
}

#[derive(Debug, Clone, Serialize, Type)]
#[serde(tag = "code", rename_all = "snake_case")]
pub enum CommandError {
    /// The user can fix it: a field, a missing step, a refused token.
    Invalid {
        message: String,
    },
    /// The matcher doubts the title or the length of a file. The user may still ask for it as it is.
    Unverified {
        message: String,
    },
    /// Something outside the app (Discogs) didn't answer; trying again later may work.
    Unavailable {
        message: String,
    },
    Internal {
        message: String,
    },
}

impl From<StoreError> for CommandError {
    fn from(error: StoreError) -> Self {
        Self::Internal {
            message: error.to_string(),
        }
    }
}

/// A release id as the wire carries it. Fails only past 2^32 releases, which is a store too large to be real.
pub(crate) fn ipc_id(id: domain::ReleaseId) -> Result<u32, CommandError> {
    u32::try_from(id.0).map_err(|_| CommandError::Internal {
        message: format!("release id {} does not fit the IPC id type", id.0),
    })
}
