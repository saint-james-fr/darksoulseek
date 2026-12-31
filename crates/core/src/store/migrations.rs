use rusqlite::Connection;

use super::StoreError;

/// Append-only. A shipped migration is never edited; a change is a new file.
const MIGRATIONS: &[&str] = &[
    include_str!("migrations/0001_init.sql"),
    include_str!("migrations/0002_jobs.sql"),
    include_str!("migrations/0003_sources.sql"),
    include_str!("migrations/0004_source_rejected.sql"),
    include_str!("migrations/0005_peer_memory.sql"),
    include_str!("migrations/0006_library_path.sql"),
    include_str!("migrations/0007_track_hunt.sql"),
    include_str!("migrations/0008_track_retry.sql"),
    include_str!("migrations/0009_track_path.sql"),
    include_str!("migrations/0010_peer_reputation.sql"),
    include_str!("migrations/0011_transfer_samples.sql"),
    include_str!("migrations/0012_release_styles.sql"),
    include_str!("migrations/0013_track_tagged.sql"),
    include_str!("migrations/0014_release_skip.sql"),
    include_str!("migrations/0015_download_intent.sql"),
    include_str!("migrations/0016_download_intent_backfill.sql"),
    include_str!("migrations/0017_transfer_remote_path.sql"),
    include_str!("migrations/0018_job_attempt.sql"),
    include_str!("migrations/0019_job_failures.sql"),
    include_str!("migrations/0020_failed_job_retention.sql"),
    include_str!("migrations/0021_backfill_library_path.sql"),
    include_str!("migrations/0022_jobs_failed_searches.sql"),
    include_str!("migrations/0023_release_last_filed.sql"),
    include_str!("migrations/0024_transfers_file_unusable.sql"),
    include_str!("migrations/0025_releases_by_status_covers_counts.sql"),
    include_str!("migrations/0026_transfers_origin.sql"),
];

#[expect(clippy::cast_possible_wrap, reason = "a few dozen migrations at most")]
pub const LATEST_VERSION: i64 = MIGRATIONS.len() as i64;

/// Applies every migration newer than the database's `user_version`, each in its own transaction.
pub fn migrate(conn: &mut Connection) -> Result<(), StoreError> {
    apply(conn, MIGRATIONS)
}

fn apply(conn: &mut Connection, migrations: &[&str]) -> Result<(), StoreError> {
    let known = i64::try_from(migrations.len()).unwrap_or(i64::MAX);
    let found: i64 = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;
    if found > known {
        return Err(StoreError::NewerSchema { found, known });
    }
    for (version, sql) in (1..)
        .zip(migrations)
        .skip(usize::try_from(found).unwrap_or(0))
    {
        let tx = conn.transaction()?;
        tx.execute_batch(sql)?;
        tx.pragma_update(None, "user_version", version)?;
        tx.commit()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::open_in_memory;

    fn version(conn: &Connection) -> i64 {
        conn.pragma_query_value(None, "user_version", |row| row.get(0))
            .unwrap()
    }

    /// The whole schema in one reviewable file: `src/store/snapshots/`. Accept a change with
    /// `INSTA_UPDATE=always just test schema` after adding a migration.
    #[test]
    fn schema() {
        let conn = open_in_memory().unwrap();
        let mut statement = conn
            .prepare("SELECT sql FROM sqlite_schema WHERE sql IS NOT NULL AND name NOT LIKE 'sqlite_%' ORDER BY type, name")
            .unwrap();
        let schema: Vec<String> = statement
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        insta::assert_snapshot!(schema.join(";\n\n"));
        assert_eq!(version(&conn), LATEST_VERSION);
    }

    /// One hash per shipped file. A line is added with its migration and never changed: an edited migration runs on
    /// new stores only, and the two kinds of store drift apart.
    const SHIPPED: &[u64] = &[
        0x2d45_5afd_11fb_5263, // 0001
        0x0466_734e_eb40_cd68, // 0002
        0x9cfc_0dbf_ff79_6322, // 0003
        0x70e0_fca8_b4f5_66a9, // 0004
        0x517f_cedd_3cfb_032a, // 0005
        0x1fcd_d57e_1a0d_72f8, // 0006
        0x2631_8982_ec6d_8c5f, // 0007
        0x0161_cc9e_2d89_55ff, // 0008
        0x9479_effe_5d0a_31b3, // 0009
        0x7302_614e_845a_bc51, // 0010
        0xd37b_8aae_b974_dcdc, // 0011
        0x186a_69ef_36a1_611b, // 0012
        0x9fc2_96ec_bcd3_2029, // 0013
        0x94db_8c1f_3f16_4d06, // 0014
        0x6a30_cae3_211a_5d64, // 0015
        0x592d_e3fa_0c2d_c78a, // 0016
        0x5ffa_7a1d_5680_8a65, // 0017
        0x954b_66e2_1f96_938b, // 0018
        0xaa9a_c02a_4fae_5838, // 0019
        0x6aaf_2e1f_6391_494e, // 0020
        0x1630_b793_50d2_a9a6, // 0021
        0xbc5c_910a_8a77_5cc5, // 0022
        0xbbf5_b2d3_53f0_9545, // 0023
        0x6921_62cf_083c_fe2f, // 0024
        0xd6d2_e256_fd9d_00a9, // 0025
        0x19cd_8b60_72db_6f52, // 0026
    ];

    #[test]
    fn a_shipped_migration_is_never_edited() {
        // FNV-1a: std's hasher may change between Rust versions.
        let hashes: Vec<u64> = MIGRATIONS
            .iter()
            .map(|sql| {
                sql.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
                    (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
                })
            })
            .collect();
        for (version, (now, shipped)) in (1..).zip(hashes.iter().zip(SHIPPED)) {
            assert_eq!(
                now, shipped,
                "migration {version} was edited: add a new one"
            );
        }
        assert_eq!(
            hashes.get(SHIPPED.len()..),
            Some(&[][..]),
            "add the new migration's hash to SHIPPED: {:#x?}",
            hashes.last()
        );
    }

    /// Every table of version 23 with rows in it, before `0024` rebuilt `transfers`.
    const POPULATED: &str = r#"
        INSERT INTO releases (id, discogs_id, artist, title, year, genres, styles, scope, tracklist_fetched, hunt,
            track_count, wanted_count, filed_count, wanted_missing_count, active_transfer_count, source_count, status,
            library_path)
        VALUES
            (1, 1001, 'Artist', 'Album', 2005, '["Electronic"]', '["House"]', 'collection', 1, 'not_hunted',
             2, 2, 1, 1, 1, 1, 'transferring', '/library/Artist - Album'),
            (2, NULL, 'Other', 'Record', NULL, '[]', '[]', 'wantlist', 0, 'not_hunted',
             0, 0, 0, 0, 0, 0, 'no_tracks', NULL);
        INSERT INTO release_genres VALUES ('Electronic', 1);
        INSERT INTO release_styles VALUES ('House', 1);
        INSERT INTO tracks (release_id, position, ordinal, title, wanted, outcome, filed_file_id, filed_path) VALUES
            (1, 'A1', 0, 'First', 1, 'filed', 1, '/library/Artist - Album/First.flac'),
            (1, 'A2', 1, 'Second', 1, 'missing', NULL, NULL);
        INSERT INTO transfers (id, release_id, position, ordinal, peer, state, queued_since, bytes, failure, remote_path)
        VALUES
            ('t1', 1, 'A1', 0, 'peer', 'completed', NULL, NULL, NULL, 'music\first.flac'),
            ('t2', 1, 'A2', 1, 'peer', 'failed', NULL, NULL, 'queue_timeout', 'music\second.flac'),
            ('t3', 1, 'A2', 2, 'peer', 'in_progress', NULL, 42, NULL, 'music\second.flac');
        INSERT INTO transfer_samples VALUES ('t3', 10, 42);
        INSERT INTO release_history VALUES (1, 1, 10, '{}');
        INSERT INTO settings VALUES ('folders.library', '/library');
        INSERT INTO jobs (id, kind, release_id, payload, origin, priority, slot_group, state, run_after, max_attempts)
        VALUES (1, 'search', 1, '{}', 'user', 0, 'search', 'queued', 10, 3);
        INSERT INTO job_failures VALUES (1, 1, 'A2', 'search', 'auto', 3, 'timed out', 10);
        INSERT INTO sources VALUES (1, 1, 0, 'peer', 'music', 1, 100, 0, 90, 'release_search', NULL, NULL);
        INSERT INTO source_files VALUES (1, 0, 'music\second.flac', 42, 'flac', NULL, 16, 44100, 300);
        INSERT INTO peer_offline_skips VALUES ('peer', 5, 10);
        INSERT INTO peer_non_sharer VALUES ('peer', 10);
        INSERT INTO peer_queue_expiries VALUES ('peer', 1);
    "#;

    fn column(conn: &Connection, sql: &str) -> Vec<String> {
        conn.prepare(sql)
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "`store::open_in_memory` migrates to the latest version, and this needs an older one"
    )]
    #[test]
    fn a_store_with_a_library_in_it_keeps_every_row() {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.pragma_update(None, "foreign_keys", true).unwrap();
        apply(&mut conn, &MIGRATIONS[..23]).unwrap();
        conn.execute_batch(POPULATED).unwrap();
        // Each table with the columns it had then, as one query that reads whole rows back as JSON.
        let tables: Vec<(String, String)> = column(
            &conn,
            "SELECT name FROM sqlite_schema WHERE type = 'table' AND name NOT LIKE 'sqlite_%'
             AND name NOT LIKE 'releases_fts%'",
        )
        .into_iter()
        .map(|table| {
            let columns = column(
                &conn,
                &format!("SELECT name FROM pragma_table_info('{table}')"),
            );
            let rows = format!(
                "SELECT json_array({}) AS row FROM {table} ORDER BY row",
                columns.join(", ")
            );
            (table, rows)
        })
        .collect();
        let read = |conn: &Connection| -> Vec<(String, Vec<String>)> {
            tables
                .iter()
                .map(|(table, rows)| (table.clone(), column(conn, rows)))
                .collect()
        };
        let before = read(&conn);
        for (table, rows) in &before {
            assert!(
                !rows.is_empty(),
                "{table} is empty, so this proves nothing about it"
            );
        }

        migrate(&mut conn).unwrap();

        assert_eq!(read(&conn), before);
        assert_eq!(
            column(&conn, "SELECT \"table\" FROM pragma_foreign_key_check"),
            Vec::<String>::new()
        );
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "`store::open_in_memory` migrates to the latest version, and this needs an older one"
    )]
    #[test]
    fn a_filing_job_queued_by_an_older_version_stops_waiting_for_soulseek() {
        let mut conn = Connection::open_in_memory().unwrap();
        apply(&mut conn, &MIGRATIONS[..25]).unwrap();
        conn.execute_batch(
            "INSERT INTO jobs (kind, payload, origin, priority, slot_group, state, run_after, max_attempts) VALUES
                 ('file_track', '{}', 'user', 0, 'transfer', 'queued', 0, 5),
                 ('request_transfers', '{}', 'user', 0, 'transfer', 'queued', 0, 5)",
        )
        .unwrap();

        migrate(&mut conn).unwrap();

        assert_eq!(
            column(&conn, "SELECT kind || ' ' || slot_group FROM jobs"),
            ["file_track file", "request_transfers transfer"]
        );
    }

    #[test]
    fn migrating_twice_changes_nothing() {
        let mut conn = open_in_memory().unwrap();
        migrate(&mut conn).unwrap();
        assert_eq!(version(&conn), LATEST_VERSION);
    }

    #[test]
    fn a_newer_database_is_refused() {
        let mut conn = open_in_memory().unwrap();
        conn.pragma_update(None, "user_version", LATEST_VERSION + 1)
            .unwrap();
        assert!(matches!(
            migrate(&mut conn),
            Err(StoreError::NewerSchema { .. })
        ));
    }

    #[test]
    fn a_failing_migration_leaves_the_previous_version() {
        let mut conn = open_in_memory().unwrap();
        let mut broken = MIGRATIONS.to_vec();
        broken.push("CREATE TABLE half_done (id INTEGER); SELECT * FROM no_such_table;");
        assert!(apply(&mut conn, &broken).is_err());
        assert_eq!(version(&conn), LATEST_VERSION);
        let leaked: i64 = conn
            .query_row(
                "SELECT count(*) FROM sqlite_schema WHERE name = 'half_done'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(leaked, 0);
    }

    #[test]
    fn backfill_sets_library_path_from_filed_track_parents() {
        let conn = open_in_memory().unwrap();
        conn.execute(
            "INSERT INTO releases (id, artist, title, genres, styles, scope, tracklist_fetched, hunt,
                 track_count, wanted_count, filed_count, wanted_missing_count, active_transfer_count,
                 source_count, status, library_path)
             VALUES (1, 'Artist', 'Album', '[]', '[]', 'collection', 1, 'not_hunted',
                 1, 1, 1, 0, 0, 0, 'complete', NULL)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO tracks (release_id, position, ordinal, title, wanted, outcome, filed_file_id, filed_path)
             VALUES (1, 'A1', 0, 'Track', 1, 'filed', 1, '/library/Artist - Album/Track.flac')",
            [],
        )
        .unwrap();
        conn.execute_batch(include_str!("migrations/0021_backfill_library_path.sql"))
            .unwrap();
        let path: String = conn
            .query_row(
                "SELECT library_path FROM releases WHERE id = 1",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(path, "/library/Artist - Album");
    }
}
