//! Offline skip clock and non-sharer memory (stories 9.1, S4b).

mod store;

pub(crate) use store::{accrue_skips, apply_signals, read_peer_filters, store_now};

pub const DEFAULT_OFFLINE_SKIP_MS: u64 = 3_600_000;
pub const DEFAULT_NON_SHARER_MEMORY_MS: u64 = 30 * 24 * 3_600_000;
