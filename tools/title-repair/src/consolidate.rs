//! Retag and rename the files whose title was repaired: the file takes the title the store now holds, its tags are
//! rewritten from the same data, and the old path is bound to the new one in `title_repairs.new_path`.
//!
//! This is the step the rename was deferred for. Renaming without the audit would lose the link between a Rekordbox
//! path and the file it points at; the `title_repairs` row is that link, and `new_path` is filled here.
//!
//! Dry run by default: it writes the plan as markdown and touches nothing. `--execute` writes the tags, renames the
//! file, and updates the store. A file whose name is already the title is still retagged, and its `new_path` is set to
//! the path it already had.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use domain::Catalog;
use dss_core::library::identity::holds;
use dss_core::library::{
    FileTagWriter, LibraryFs as _, StdLibraryFs, TagWriter, library_track_file_name,
    patch_for_track, unique_file_name,
};
use rusqlite::Connection;

use super::say;

/// One file to consolidate: the store's row, and the title it should carry.
struct Row {
    id: i64,
    release_id: i64,
    position: String,
    old_title: String,
    new_title: String,
    path: String,
    artist: String,
    album: String,
    year: Option<u16>,
    genres: Vec<String>,
    styles: Vec<String>,
    label: Option<String>,
    catalog_number: Option<String>,
}

#[expect(
    clippy::disallowed_methods,
    reason = "an operator tool: it opens the store it was pointed at and plans the files it names"
)]
pub(super) fn run(
    db: &Path,
    report_path: &Path,
    execute: bool,
    limit: Option<usize>,
    retag: bool,
    tags_only: bool,
) -> Result<usize, Box<dyn std::error::Error>> {
    // A dry run only reads, and the live store's `-shm` may not be ours to create: read a snapshot instead. An
    // execution writes, so it opens the store itself.
    let snapshot = if execute {
        None
    } else {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_secs();
        let path = std::env::temp_dir().join(format!("dss-consolidate-{stamp}.db"));
        std::fs::copy(db, &path)?;
        Some(path)
    };
    let conn = match &snapshot {
        Some(path) => dss_core::store::open_read_only(path)?,
        None => Connection::open(db)?,
    };
    conn.busy_timeout(std::time::Duration::from_secs(10))?;
    if tags_only {
        // The column is created on first use: the table predates the tag pass.
        conn.execute(
            "ALTER TABLE title_repairs ADD COLUMN retagged_at INTEGER",
            [],
        )
        .ok();
    }
    let mut rows = load(&conn, tags_only)?;
    if let Some(limit) = limit {
        rows.truncate(limit);
    }

    let mut report = String::new();
    let _ = writeln!(report, "# Consolidation des fichiers réparés\n");
    let _ = writeln!(
        report,
        "{} fichier(s) {}.\n",
        rows.len(),
        if execute {
            "retaggués et renommés"
        } else {
            "à retaguer et renommer"
        }
    );
    let _ = writeln!(
        report,
        "| Release | Piste | Ancien titre | Ancien chemin | Nouveau chemin |"
    );
    let _ = writeln!(report, "|---|---|---|---|---|");

    let writer = FileTagWriter;
    let mut done = 0;
    for row in &rows {
        let current = PathBuf::from(&row.path);
        let Some(folder) = current.parent() else {
            continue;
        };
        let target = if tags_only {
            current.clone()
        } else {
            let name = library_track_file_name(&row.new_title, &row.path);
            unique_file_name(folder, &name, |candidate| {
                candidate.exists() && candidate != current
            })
        };
        let _ = writeln!(
            report,
            "| {} | {} | {} | `{}` | `{}` |",
            row.release_id,
            row.position,
            row.old_title,
            row.path,
            target.display()
        );

        if !execute {
            continue;
        }
        // Another track on the same file would be left with this one's title and a path that is gone.
        if is_shared(&conn, row, &current)? {
            say(&format!(
                "skipped, another track uses this file too: {}",
                row.path
            ));
            continue;
        }
        let patch = patch_for_track(
            &row.artist,
            &row.album,
            &row.catalog(),
            &row.position,
            &row.new_title,
        );
        if retag && let Err(error) = writer.apply(&current, &patch) {
            say(&format!("tags {}: {error}", row.path));
            continue;
        }
        if target != current && !rename(&conn, row, &current, &target)? {
            continue;
        }
        if tags_only {
            conn.execute(
                "UPDATE title_repairs SET retagged_at = strftime('%s','now') WHERE id = ?1",
                [row.id],
            )?;
        } else {
            conn.execute(
                "UPDATE title_repairs SET new_path = ?1 WHERE id = ?2",
                rusqlite::params![target.to_string_lossy(), row.id],
            )?;
        }
        done += 1;
        if done % 25 == 0 {
            say(&format!("{done}/{}", rows.len()));
        }
    }

    std::fs::write(report_path, report)?;
    if !execute {
        say(&format!(
            "plan: {} ({} fichiers, rien n'a été touché)",
            report_path.display(),
            rows.len()
        ));
    }
    Ok(done)
}

/// Whether a track other than the one of `row` is filed on `file`.
fn is_shared(conn: &Connection, row: &Row, file: &Path) -> Result<bool, rusqlite::Error> {
    let mut statement = conn.prepare_cached(
        "SELECT filed_path FROM tracks
         WHERE filed_path IS NOT NULL AND NOT (release_id = ?1 AND position = ?2)",
    )?;
    let others = statement
        .query_map(rusqlite::params![row.release_id, row.position], |other| {
            other.get(0).map(|path: String| PathBuf::from(path))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(holds(others.iter().map(PathBuf::as_path), file))
}

/// Renames the file and tells the store, or neither. `false` when it was left as it was.
fn rename(
    conn: &Connection,
    row: &Row,
    current: &Path,
    target: &Path,
) -> Result<bool, Box<dyn std::error::Error>> {
    if let Err(error) = StdLibraryFs.rename(current, target) {
        say(&format!("rename {}: {error}", row.path));
        return Ok(false);
    }
    let stored = conn.execute(
        "UPDATE tracks SET filed_path = ?1 WHERE release_id = ?2 AND position = ?3 AND filed_path = ?4",
        rusqlite::params![target.to_string_lossy(), row.release_id, row.position, row.path],
    );
    if matches!(stored, Ok(1)) {
        return Ok(true);
    }
    StdLibraryFs.rename(target, current)?;
    say(&format!(
        "the store did not take the new name of {}: {stored:?}",
        row.path
    ));
    Ok(false)
}

impl Row {
    fn catalog(&self) -> Catalog {
        Catalog {
            artist: self.artist.clone(),
            title: self.album.clone(),
            year: self.year,
            genres: self.genres.clone(),
            styles: self.styles.clone(),
            label: self.label.clone(),
            catalog_number: self.catalog_number.clone(),
            format: None,
            cover_url: None,
            thumb_url: None,
        }
    }
}

fn load(conn: &Connection, tags_only: bool) -> Result<Vec<Row>, rusqlite::Error> {
    let query = if tags_only {
        "SELECT tr.id, tr.release_id, tr.position, tr.old_title, tr.new_title, tr.new_path,
                r.artist, r.title, r.year, r.genres, r.styles, r.label, r.catalog_number
         FROM title_repairs tr
         JOIN releases r ON r.id = tr.release_id
         WHERE tr.new_path IS NOT NULL AND tr.retagged_at IS NULL
         ORDER BY tr.release_id, tr.position"
    } else {
        "SELECT tr.id, tr.release_id, tr.position, tr.old_title, tr.new_title, t.filed_path,
                r.artist, r.title, r.year, r.genres, r.styles, r.label, r.catalog_number
         FROM title_repairs tr
         JOIN tracks t ON t.release_id = tr.release_id AND t.position = tr.position
         JOIN releases r ON r.id = tr.release_id
         WHERE tr.new_path IS NULL AND t.filed_path IS NOT NULL
         ORDER BY tr.release_id, t.ordinal"
    };
    let mut statement = conn.prepare(query)?;
    let rows = statement
        .query_map([], |row| {
            Ok(Row {
                id: row.get(0)?,
                release_id: row.get(1)?,
                position: row.get(2)?,
                old_title: row.get(3)?,
                new_title: row.get(4)?,
                path: row.get(5)?,
                artist: row.get(6)?,
                album: row.get(7)?,
                year: u16::try_from(row.get::<_, Option<i64>>(8)?.unwrap_or(0))
                    .ok()
                    .filter(|year| *year > 0),
                genres: serde_json::from_str(&row.get::<_, String>(9)?).unwrap_or_default(),
                styles: serde_json::from_str(&row.get::<_, String>(10)?).unwrap_or_default(),
                label: row.get(11)?,
                catalog_number: row.get(12)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

#[cfg(test)]
mod tests {
    #![expect(
        clippy::disallowed_methods,
        reason = "the test renames real files, because where they end up is what is under test"
    )]

    use super::*;

    /// The columns the pass reads, and three files: one of its own, one that two tracks are filed on.
    fn library(folder: &Path) -> PathBuf {
        let db = folder.join("app.db");
        let conn = Connection::open(&db).expect("the store");
        conn.execute_batch(
            "CREATE TABLE releases (id, artist, title, year, genres, styles, label, catalog_number);
             CREATE TABLE tracks (release_id, position, ordinal, filed_path);
             CREATE TABLE title_repairs (id, release_id, position, old_title, new_title, new_path);
             INSERT INTO releases VALUES (1, 'Broadcast', 'Tender Buttons', 2005, '[]', '[]', NULL, NULL);",
        )
        .expect("the tables");
        for (number, name) in [(1, "own.flac"), (2, "shared.flac"), (3, "shared.flac")] {
            let path = folder.join(name);
            std::fs::write(&path, name).expect("the file");
            let path = path.to_string_lossy();
            conn.execute(
                "INSERT INTO tracks VALUES (1, ?1, ?1, ?2)",
                rusqlite::params![number, path],
            )
            .expect("the track");
        }
        conn.execute_batch(
            "UPDATE tracks SET position = 'A' || position;
             INSERT INTO title_repairs VALUES
                (1, 1, 'A1', 'own', 'Paper Girl', NULL),
                (2, 1, 'A2', 'shared', 'Tears', NULL),
                (3, 1, 'A3', 'shared', 'Microscopic', NULL);",
        )
        .expect("the repairs");
        db
    }

    fn filed(db: &Path) -> Vec<String> {
        let conn = Connection::open(db).expect("the store");
        let mut statement = conn
            .prepare("SELECT filed_path FROM tracks ORDER BY ordinal")
            .expect("the query");
        let paths = statement
            .query_map([], |row| row.get::<_, String>(0))
            .expect("the rows");
        paths
            .map(|path| {
                let path = PathBuf::from(path.expect("a path"));
                assert!(path.is_file(), "a track points at nothing: {path:?}");
                path.file_name()
                    .expect("a name")
                    .to_string_lossy()
                    .into_owned()
            })
            .collect()
    }

    #[test]
    fn a_file_two_tracks_use_keeps_its_name() {
        let dir = tempfile::tempdir().expect("a temp dir");
        let db = library(dir.path());

        let done = run(&db, &dir.path().join("plan.md"), true, None, false, false);

        assert_eq!(done.expect("the pass ran"), 1);
        assert_eq!(
            filed(&db),
            ["Paper Girl.flac", "shared.flac", "shared.flac"]
        );
    }

    #[test]
    fn a_name_the_store_did_not_take_is_undone() {
        let dir = tempfile::tempdir().expect("a temp dir");
        let db = library(dir.path());
        Connection::open(&db)
            .expect("the store")
            .execute_batch(
                "CREATE TRIGGER busy BEFORE UPDATE ON tracks BEGIN SELECT RAISE(ABORT, 'no'); END;",
            )
            .expect("the trigger");

        let done = run(&db, &dir.path().join("plan.md"), true, None, false, false);

        assert_eq!(done.expect("the pass ran"), 0);
        assert_eq!(filed(&db), ["own.flac", "shared.flac", "shared.flac"]);
    }
}
