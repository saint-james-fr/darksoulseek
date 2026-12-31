//! S6 compaction of stored history (`timeline_compaction`): old runs of attempts become one row, and a second pass
//! changes nothing.
#![cfg(test)]

use std::sync::Arc;

use domain::{History, ReleaseId, Timestamp};
use dss_core::App;
use dss_core::clock::ManualClock;
use dss_core::release::{Compacted, compact_release, compactable_releases};
use dss_core::store::{Writer, open_in_memory};
use dss_testkit::MemorySecrets;
use rusqlite::Connection;

const DAY: i64 = 24 * 60 * 60 * 1_000;

fn store(rows: &[(i64, History)]) -> Connection {
    let conn = open_in_memory().unwrap();
    conn.execute(
        "INSERT INTO releases (discogs_id, artist, title, genres, styles, scope, tracklist_fetched, hunt,
            track_count, wanted_count, filed_count, wanted_missing_count, active_transfer_count, source_count, status)
         VALUES (1, 'Broadcast', 'Tender Buttons', '[]', '[]', 'collection', 1, 'not_hunted', 2, 2, 0, 2, 0, 0,
            'not_hunted')",
        [],
    )
    .unwrap();
    for (at, entry) in rows {
        conn.execute(
            "INSERT INTO release_history (release_id, at, entry) VALUES (1, ?1, ?2)",
            (*at, serde_json::to_string(entry).unwrap()),
        )
        .unwrap();
    }
    conn
}

fn searched(query: &str) -> History {
    History::Searched {
        track: None,
        query: query.to_owned(),
        found: 1,
        hidden: 0,
    }
}

fn queued(peer: &str) -> History {
    History::DownloadQueued { peer: peer.into() }
}

fn summary(attempts: u32, line: &str) -> History {
    History::Compacted {
        attempts,
        line: line.to_owned(),
    }
}

fn entries(conn: &Connection) -> Vec<History> {
    let mut statement = conn
        .prepare("SELECT entry FROM release_history ORDER BY at, id")
        .unwrap();
    statement
        .query_map([], |row| row.get::<_, String>(0))
        .unwrap()
        .map(|text| serde_json::from_str(&text.unwrap()).unwrap())
        .collect()
}

/// The instant of every row left, in the order the page shows them.
fn instants(conn: &Connection) -> Vec<i64> {
    conn.prepare("SELECT at FROM release_history ORDER BY at, id")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

#[test]
fn timeline_compaction() {
    let now = Timestamp(200 * DAY);
    let old = now.0 - 150 * DAY;
    let mut conn = store(&[
        (old, searched("one")),
        (old + DAY, searched("two")),
        (old + 2 * DAY, searched("three")),
        // A recent search stays whole.
        (now.0 - DAY, searched("recent")),
    ]);

    let done = compact_release(&mut conn, ReleaseId(1), now).unwrap();

    assert_eq!(done.summaries, 1, "one run of old searches");
    assert_eq!(done.removed, 3);
    let remaining = entries(&conn);
    assert_eq!(remaining.len(), 2, "the summary and the recent search");
    assert!(
        remaining
            .iter()
            .any(|entry| matches!(entry, History::Compacted { attempts, .. } if *attempts == 3)),
        "the summary says how many it stands for"
    );
    assert!(
        remaining
            .iter()
            .any(|entry| matches!(entry, History::Searched { query, .. } if query == "recent")),
        "a recent search keeps its own row"
    );
}

#[test]
fn a_second_pass_changes_nothing() {
    let now = Timestamp(200 * DAY);
    let old = now.0 - 150 * DAY;
    let mut conn = store(&[(old, searched("one")), (old + DAY, searched("two"))]);

    compact_release(&mut conn, ReleaseId(1), now).unwrap();
    let after_first = entries(&conn).len();
    let again = compact_release(&mut conn, ReleaseId(1), now).unwrap();

    assert_eq!(again.summaries, 0, "nothing left to compact");
    assert_eq!(again.removed, 0);
    assert_eq!(entries(&conn).len(), after_first);
}

#[test]
fn recent_history_is_left_alone() {
    let now = Timestamp(200 * DAY);
    let mut conn = store(&[
        (now.0 - DAY, searched("one")),
        (now.0, History::HuntStarted),
    ]);

    let done = compact_release(&mut conn, ReleaseId(1), now).unwrap();

    assert_eq!(done, Compacted::default(), "nothing is old enough");
    assert_eq!(entries(&conn).len(), 2);
}

#[test]
fn only_releases_with_a_run_left_to_compact_are_offered() {
    let now = Timestamp(200 * DAY);
    let old = now.0 - 150 * DAY;
    let mut conn = store(&[(old, searched("one")), (old + DAY, searched("two"))]);
    assert_eq!(compactable_releases(&conn, now).unwrap(), [ReleaseId(1)]);

    compact_release(&mut conn, ReleaseId(1), now).unwrap();
    assert_eq!(compactable_releases(&conn, now).unwrap(), []);

    let settled = store(&[(old, History::HuntStarted), (old, searched("alone"))]);
    assert_eq!(compactable_releases(&settled, now).unwrap(), []);
}

/// A library where hundreds of releases have old rows and nothing to compact, and one of them cannot be read.
#[tokio::test]
async fn every_release_gets_its_turn() {
    let now = Timestamp(200 * DAY);
    let old = now.0 - 150 * DAY;
    let conn = store(&[(old, searched("one")), (old, History::HuntStarted)]);
    let last = 300;
    for id in 2..=last {
        conn.execute(
            "INSERT INTO releases (discogs_id, artist, title, genres, styles, scope, tracklist_fetched, hunt,
                track_count, wanted_count, filed_count, wanted_missing_count, active_transfer_count, source_count,
                status)
             SELECT ?1, artist, title, genres, styles, scope, tracklist_fetched, hunt, track_count, wanted_count,
                filed_count, wanted_missing_count, active_transfer_count, source_count, status
             FROM releases WHERE id = 1",
            [id],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO release_history (release_id, at, entry)
             SELECT ?1, at, CASE ?1 WHEN 2 THEN '{\"kind\":\"from_the_future\"}' ELSE entry END
             FROM release_history WHERE release_id = 1",
            [id],
        )
        .unwrap();
    }
    conn.execute(
        "UPDATE release_history SET entry = ?2 WHERE release_id = ?1",
        (last, serde_json::to_string(&searched("last")).unwrap()),
    )
    .unwrap();
    let (writer, _thread) = Writer::spawn(conn).unwrap();
    let app = App::new(
        writer,
        Arc::new(ManualClock::new(now)),
        Arc::new(MemorySecrets::default()),
    );

    assert_eq!(app.compact_timelines().await.unwrap(), 2);
}

/// A search, a hunt change, another search: the usual order of a release's life.
#[test]
fn a_lone_old_attempt_between_state_changes_is_kept() {
    let now = Timestamp(200 * DAY);
    let old = now.0 - 150 * DAY;
    let rows = [
        (old, searched("one")),
        (old + DAY, History::HuntStarted),
        (old + 2 * DAY, searched("two")),
    ];
    let mut conn = store(&rows);

    let done = compact_release(&mut conn, ReleaseId(1), now).unwrap();

    assert_eq!(
        done,
        Compacted::default(),
        "one row for one row saves nothing"
    );
    assert_eq!(entries(&conn), rows.map(|(_, entry)| entry));
}

#[test]
fn each_run_is_replaced_by_its_own_summary_in_its_own_place() {
    let now = Timestamp(200 * DAY);
    let old = now.0 - 150 * DAY;
    let mut conn = store(&[
        (old, searched("one")),
        (old + DAY, searched("two")),
        // The same decision wrote both rows, so they share their instant.
        (old + DAY, queued("alice")),
        (old + 2 * DAY, queued("bob")),
        (old + 3 * DAY, searched("three")),
        (old + 4 * DAY, searched("four")),
        (old + 5 * DAY, searched("five")),
        (now.0 - DAY, searched("recent")),
    ]);

    let done = compact_release(&mut conn, ReleaseId(1), now).unwrap();

    assert_eq!(
        done,
        Compacted {
            removed: 7,
            summaries: 3
        }
    );
    assert_eq!(
        entries(&conn),
        [
            summary(2, "searched \"two\", 1 found"),
            summary(2, "queued from bob"),
            summary(3, "searched \"five\", 1 found"),
            searched("recent"),
        ]
    );
    assert_eq!(
        instants(&conn),
        [old + DAY, old + 2 * DAY, old + 5 * DAY, now.0 - DAY],
        "each summary stands where its run ended"
    );
}

/// A summary an earlier pass (or version) wrote stands for rows that are gone: it is kept as it is, and the attempts
/// after it get a summary of their own.
#[test]
fn a_stored_summary_is_kept_and_never_counted_again() {
    let now = Timestamp(200 * DAY);
    let old = now.0 - 150 * DAY;
    let earlier = summary(3, "searched \"zero\", 1 found");
    let mut conn = store(&[
        (old, earlier.clone()),
        (old + DAY, searched("one")),
        (old + 2 * DAY, searched("two")),
    ]);

    let done = compact_release(&mut conn, ReleaseId(1), now).unwrap();

    assert_eq!(done.removed, 2, "the summary is not one of the attempts");
    assert_eq!(
        entries(&conn),
        [earlier, summary(2, "searched \"two\", 1 found")]
    );
}

#[test]
fn a_pass_that_fails_halfway_leaves_the_timeline_as_it_was() {
    let now = Timestamp(200 * DAY);
    let old = now.0 - 150 * DAY;
    let rows = [
        (old, searched("one")),
        (old + DAY, searched("two")),
        (old + 2 * DAY, queued("alice")),
        (old + 3 * DAY, queued("bob")),
    ];
    let mut conn = store(&rows);
    // The newest run goes first, so the pass has already rewritten the downloads when it meets this one.
    conn.execute_batch(
        "CREATE TEMP TRIGGER refuse BEFORE DELETE ON release_history WHEN OLD.entry LIKE '%\"one\"%'
         BEGIN SELECT RAISE(ABORT, 'refused'); END;",
    )
    .unwrap();

    assert!(compact_release(&mut conn, ReleaseId(1), now).is_err());

    assert_eq!(entries(&conn), rows.map(|(_, entry)| entry));
}
