//! Doctor and diagnostics (`doctor`, `diagnostics_bundle_contents`, `log-excerpt`, `slskd-log`): the checks catch a
//! store that disagrees with itself, and the bundle carries what a bug report needs.
#![cfg(test)]
#![expect(
    clippy::disallowed_methods,
    reason = "the fixtures are log files the bundle reads; a test is the one place that may write them"
)]

use std::path::PathBuf;

use domain::{ReleaseBuilder, ReleaseId};
use dss_core::doctor::{LOG_TAIL_LINES, bundle, health, log_tail};
use dss_core::store::open_in_memory;
use dss_core::testing::save_release;
use rusqlite::Connection;

fn store() -> Connection {
    let conn = open_in_memory().unwrap();
    let release = ReleaseBuilder::new(ReleaseId(1))
        .tracks(&["1", "2"])
        .filed("1", domain::FileId(1))
        .build()
        .unwrap();
    save_release(&conn, None, &release).unwrap();
    conn
}

fn temp_dir() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("dss-doctor-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn a_healthy_store_reports_ok() {
    let conn = store();
    let report = health(&conn).unwrap();

    assert!(report.ok(), "{:?}", report.checks);
    assert_eq!(report.checks.len(), 5, "every check ran");
    assert!(
        report.checks.iter().all(|check| !check.detail.is_empty()),
        "each check says what it found, not just a verdict"
    );
    assert!(
        report
            .checks
            .iter()
            .all(|check| !check.id.is_empty() && !check.hint.is_empty()),
        "each check can be acted on and explained"
    );
}

#[test]
fn a_rollup_that_disagrees_with_its_tracks_is_caught() {
    let conn = store();
    // Corrupt the stored rollup the way a half-written save would.
    conn.execute("UPDATE releases SET filed_count = 2 WHERE id = 1", [])
        .unwrap();

    let report = health(&conn).unwrap();

    assert!(!report.ok());
    let rollup = report
        .checks
        .iter()
        .find(|check| check.name == "Track counts")
        .unwrap();
    assert!(!rollup.ok);
    assert!(rollup.detail.contains('1'), "it names how many disagree");
}

#[test]
fn a_hunt_with_nothing_missing_is_caught() {
    let conn = open_in_memory().unwrap();
    // Everything wanted is filed, so nothing is missing; the release is then marked as hunting anyway.
    let release = ReleaseBuilder::new(ReleaseId(1))
        .tracks(&["1", "2"])
        .filed("1", domain::FileId(1))
        .filed("2", domain::FileId(2))
        .build()
        .unwrap();
    save_release(&conn, None, &release).unwrap();
    conn.execute(
        "UPDATE releases SET hunt = 'hunting', hunting_since = 1 WHERE id = 1",
        [],
    )
    .unwrap();

    let report = health(&conn).unwrap();
    let stuck = report
        .checks
        .iter()
        .find(|check| check.name == "Hunts")
        .unwrap();
    assert!(!stuck.ok, "{:?}", report.checks);
}

/// A store with `count` releases wrong in every way the doctor looks for. The schema refuses some of these, which is
/// the point: the checks are for a store something else wrote.
fn broken_store(count: i64) -> Connection {
    let conn = open_in_memory().unwrap();
    conn.execute_batch("PRAGMA ignore_check_constraints = ON")
        .unwrap();
    for id in 1..=count {
        let release = ReleaseBuilder::new(ReleaseId(id))
            .tracks(&["1"])
            .filed("1", domain::FileId(id))
            .build()
            .unwrap();
        save_release(&conn, None, &release).unwrap();
        conn.execute_batch(&format!(
            "UPDATE releases SET filed_count = 5, hunt = 'hunting', hunting_since = 1 WHERE id = {id};
             UPDATE tracks SET filed_file_id = NULL WHERE release_id = {id};
             INSERT INTO jobs (kind, payload, origin, priority, slot_group, state, run_after, lease_until,
                               max_attempts, last_error)
             VALUES ('cover_art', '{{}}', 'user', 0, 'x', 'running', 0, 0, 1, NULL),
                    ('cover_art', '{{}}', 'user', 0, 'x', 'failed', 0, NULL, 1, 'unreadable payload: x');"
        ))
        .unwrap();
    }
    conn
}

#[test]
fn each_check_reads_right_for_none_one_and_several() {
    let cases = [
        (
            0,
            [
                "0 releases show the wrong counts",
                "0 tracks are marked as in your library but have no file",
                "0 releases are still hunting with no track missing",
                "0 jobs stopped without finishing",
                "0 jobs could not be read by this version",
            ],
        ),
        (
            1,
            [
                "1 release shows the wrong counts",
                "1 track is marked as in your library but has no file",
                "1 release is still hunting with no track missing",
                "1 job stopped without finishing",
                "1 job could not be read by this version",
            ],
        ),
        (
            2,
            [
                "2 releases show the wrong counts",
                "2 tracks are marked as in your library but have no file",
                "2 releases are still hunting with no track missing",
                "2 jobs stopped without finishing",
                "2 jobs could not be read by this version",
            ],
        ),
    ];
    for (count, expected) in cases {
        let details: Vec<String> = health(&broken_store(count))
            .unwrap()
            .checks
            .into_iter()
            .map(|check| check.detail)
            .collect();
        assert_eq!(details, expected, "{count} of each");
    }
}

#[test]
fn log_excerpt() {
    let dir = temp_dir();
    let log = dir.join("app.log");
    std::fs::write(&log, "one\ntwo\nthree\n").unwrap();

    assert_eq!(log_tail(&log, 2).as_deref(), Some("two\nthree"));
    assert_eq!(
        log_tail(&log, 99).as_deref(),
        Some("one\ntwo\nthree"),
        "asking for more lines than there are gives them all"
    );
    assert_eq!(log_tail(&dir.join("missing.log"), 10), None);
}

#[test]
fn diagnostics_bundle_contents() {
    let conn = store();
    let dir = temp_dir();
    let log = dir.join("app.log");
    let slskd_log = dir.join("slskd.log");
    std::fs::write(&log, "app line one\napp line two\n").unwrap();
    std::fs::write(&slskd_log, "slskd line\n").unwrap();

    let text = bundle(&conn, &dir, &log, &slskd_log).unwrap();

    assert!(
        text.contains("darksoulseek diagnostics"),
        "it says what it is"
    );
    assert!(text.contains("## health: ok"), "the verdict first");
    assert!(text.contains("## releases: 1"), "the release totals");
    assert!(text.contains("## jobs:"), "the job table section");
    assert!(text.contains("app line two"), "the app log tail");
    assert!(text.contains("slskd line"), "the slskd log tail");
    assert!(
        text.contains(&format!("{}", dir.display())),
        "where the data is"
    );
}

#[test]
fn a_bundle_without_log_files_says_so_rather_than_failing() {
    let conn = store();
    let dir = temp_dir();

    let text = bundle(
        &conn,
        &dir,
        &dir.join("gone.log"),
        &dir.join("gone-slskd.log"),
    )
    .unwrap();

    assert!(text.contains("(no log file)"));
    assert!(text.contains("(no slskd log file)"));
    assert!(
        text.contains("## health: ok"),
        "the rest of the bundle is still produced"
    );
}

#[test]
fn a_log_with_a_byte_that_is_not_text_is_still_shown() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("app.log");
    std::fs::write(&log, b"before\npeer \xff file\nafter").unwrap();

    let tail = log_tail(&log, 10).expect("the log is there");

    assert!(tail.starts_with("before\n"), "{tail}");
    assert!(tail.ends_with("\nafter"), "{tail}");
}

#[test]
fn the_tail_of_a_huge_log_starts_on_a_whole_line() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("app.log");
    let line = "x".repeat(99);
    std::fs::write(&log, format!("{line}\n").repeat(30_000)).unwrap();

    let tail = log_tail(&log, usize::MAX).expect("the log is there");

    assert!(tail.len() <= 1024 * 1024, "only the end is read");
    assert!(tail.lines().all(|found| found == line));
}

#[test]
fn the_log_tail_is_bounded() {
    let dir = temp_dir();
    let log = dir.join("long.log");
    let lines: Vec<String> = (0..(LOG_TAIL_LINES * 2))
        .map(|n| format!("line {n}"))
        .collect();
    std::fs::write(&log, lines.join("\n")).unwrap();

    let tail = log_tail(&log, LOG_TAIL_LINES).unwrap();

    assert_eq!(tail.lines().count(), LOG_TAIL_LINES);
    assert!(tail.contains(&format!("line {}", LOG_TAIL_LINES * 2 - 1)));
}
