//! Whether configured folder roots are reachable (NAS unmount, VPN drop).

mod reachable;

pub use reachable::folders_listable;

#[derive(Debug, thiserror::Error)]
#[error("library folders are unreadable")]
pub struct VolumeOffline;
