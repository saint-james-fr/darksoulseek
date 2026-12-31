//! The notice stream the browser listens to: the same events the desktop forwards to its webview, shaped for SSE.
//!
//! A subscriber that falls behind gets "invalidate everything" rather than a gap it cannot see, exactly as the
//! desktop bridge does.

use dss_api::notice::{Event, Notice};
use dss_runtime::Sink;
use tokio::sync::broadcast;

/// How many notices a lagging browser may fall behind before it is told to refetch instead.
const BUFFER: usize = 256;

/// One server-sent event: the name the browser listens for, and the payload as JSON.
#[derive(Debug, Clone)]
pub(crate) struct Streamed {
    pub(crate) name: &'static str,
    pub(crate) data: String,
}

impl Streamed {
    pub(crate) fn new<E: Event>(event: &E) -> Self {
        Self {
            name: E::NAME,
            // Every event is a plain DTO, which always serializes; a browser skips an event without data.
            data: serde_json::to_string(event).unwrap_or_default(),
        }
    }
}

/// Pushes core notices into the SSE broadcast.
#[derive(Debug, Clone)]
pub(crate) struct BroadcastSink {
    sender: broadcast::Sender<Streamed>,
}

impl BroadcastSink {
    pub(crate) fn new(sender: broadcast::Sender<Streamed>) -> Self {
        Self { sender }
    }
}

impl Sink for BroadcastSink {
    fn notice(&self, notice: dss_core::Notice) {
        self.sender.send(Streamed::new(&Notice::from(notice))).ok();
    }

    fn lost(&self) {
        self.sender.send(Streamed::new(&Notice::InvalidateAll)).ok();
    }
}

/// The channel every SSE connection subscribes to.
pub(crate) fn channel() -> broadcast::Sender<Streamed> {
    broadcast::channel(BUFFER).0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sink_hands_the_browser_a_named_event() {
        let (sender, mut receiver) = broadcast::channel(4);
        let sink = BroadcastSink::new(sender);
        sink.notice(dss_core::Notice::SettingsChanged);
        let streamed = receiver.try_recv().expect("one event");
        assert_eq!(streamed.name, "notice");
        assert_eq!(streamed.data, r#"{"kind":"settings_changed"}"#);

        sink.lost();
        let reset = receiver.try_recv().expect("the reset");
        assert_eq!(reset.name, "notice");
        assert_eq!(reset.data, r#"{"kind":"invalidate_all"}"#);
    }
}
