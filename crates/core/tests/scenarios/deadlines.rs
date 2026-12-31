//! Server-side move-on deadlines (story 6.3): the UI counts down from these, not client timers.

use domain::{Timestamp, moves_on_at};
use std::time::Duration;

#[test]
fn countdown_from_deadline() {
    let since = Timestamp(1_767_225_600_000);
    assert_eq!(moves_on_at(since, 5), since.plus(Duration::from_mins(5)));
}
