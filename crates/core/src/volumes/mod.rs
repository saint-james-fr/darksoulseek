//! Whether configured folder roots are reachable (NAS unmount, VPN drop).

mod reachable;

pub use reachable::folders_listable;

#[derive(Debug, thiserror::Error)]
#[error("the download or library folder cannot be read; check that its drive is connected")]
pub struct VolumeOffline;
