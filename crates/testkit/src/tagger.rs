//! Records tag patches applied during filing tests.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::ThreadId;

use dss_core::library::{TagPatch, TagWriter};

#[derive(Debug, Default)]
pub struct FakeTagger {
    applied: Mutex<Vec<(PathBuf, TagPatch)>>,
    failure: Mutex<Option<std::io::ErrorKind>>,
    threads: Mutex<Vec<ThreadId>>,
}

impl FakeTagger {
    pub fn new() -> Self {
        Self::default()
    }

    /// Make every later write fail with this kind, so a scenario can prove what a container the library cannot
    /// read does to the release.
    pub fn fail_with(&self, kind: std::io::ErrorKind) {
        *self.failure.lock().unwrap_or_else(PoisonError::into_inner) = Some(kind);
    }

    pub fn heal(&self) {
        *self.failure.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }

    /// The threads that wrote: a file is never worked on by the one that runs the app's async work.
    pub fn threads(&self) -> Vec<ThreadId> {
        self.threads
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub fn applied(&self) -> Vec<(PathBuf, TagPatch)> {
        self.applied
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

impl TagWriter for FakeTagger {
    fn apply(&self, path: &Path, patch: &TagPatch) -> Result<(), std::io::Error> {
        self.threads
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(std::thread::current().id());
        if let Some(kind) = *self.failure.lock().unwrap_or_else(PoisonError::into_inner) {
            return Err(std::io::Error::new(
                kind,
                "the tagger cannot read this container",
            ));
        }
        self.applied
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((path.to_path_buf(), patch.clone()));
        Ok(())
    }
}

pub(crate) fn shared_tagger(tagger: Arc<FakeTagger>) -> dss_core::library::SharedTagWriter {
    tagger
}
