//! Sources and the query memory: what searches leave on a release. Sources change as a whole (a release search
//! replaces them, a track search adds some), so a change rewrites them all.

use std::collections::HashMap;

use domain::{
    FoundBy, PeerName, Position, QueryMemory, Release, ReleaseId, Source, SourceFile, Timestamp,
};
use rusqlite::{Connection, Params, Row, named_params};

use super::columns::{from_i64, to_i64};
use crate::store::StoreError;

pub(super) fn save_sources(
    conn: &Connection,
    before: Option<&Release>,
    after: &Release,
) -> Result<(), StoreError> {
    if before.is_none_or(|old| old.sources != after.sources) {
        conn.prepare_cached("DELETE FROM sources WHERE release_id = ?1")?
            .execute([after.id.0])?;
        for (ordinal, source) in after.sources.iter().enumerate() {
            insert_source(conn, after.id, ordinal, source)?;
        }
    }
    Ok(())
}

pub(super) fn memory_to_sql(memory: Option<&QueryMemory>) -> Result<Option<String>, StoreError> {
    Ok(memory.map(serde_json::to_string).transpose()?)
}

pub(super) fn memory_from_sql(
    json: Option<String>,
    column: &'static str,
) -> Result<Option<QueryMemory>, StoreError> {
    json.map(|json| {
        serde_json::from_str(&json).map_err(|error| StoreError::Corrupt {
            column,
            value: format!("{json} ({error})"),
        })
    })
    .transpose()
}

fn insert_source(
    conn: &Connection,
    release: ReleaseId,
    ordinal: usize,
    source: &Source,
) -> Result<(), StoreError> {
    let (found_by, found_for) = match &source.found_by {
        FoundBy::ReleaseSearch => ("release_search", None),
        FoundBy::TrackSearch(position) => ("track_search", Some(&position.0)),
    };
    let id: i64 = conn
        .prepare_cached(
            "INSERT INTO sources (release_id, ordinal, peer, directory, free_slot, upload_speed, queue_length,
                 match_score, found_by, found_for, rejected_at)
             VALUES (:release_id, :ordinal, :peer, :directory, :free_slot, :upload_speed, :queue_length,
                 :match_score, :found_by, :found_for, :rejected_at)
             RETURNING id",
        )?
        .query_row(
            named_params! {
                ":release_id": release.0,
                ":ordinal": to_i64(ordinal, "sources.ordinal")?,
                ":peer": source.peer.0,
                ":directory": source.directory,
                ":free_slot": source.free_slot,
                ":upload_speed": to_i64(source.upload_speed, "sources.upload_speed")?,
                ":queue_length": source.queue_length,
                ":match_score": source.match_score,
                ":found_by": found_by,
                ":found_for": found_for,
                ":rejected_at": source.rejected_at.map(|at| at.0),
            },
            |row| row.get(0),
        )?;
    let mut insert = conn.prepare_cached(
        "INSERT INTO source_files (source_id, ordinal, path, size, extension, bit_rate, bit_depth, sample_rate,
             length_secs)
         VALUES (:source_id, :ordinal, :path, :size, :extension, :bit_rate, :bit_depth, :sample_rate, :length_secs)",
    )?;
    for (ordinal, file) in source.files.iter().enumerate() {
        insert.execute(named_params! {
            ":source_id": id,
            ":ordinal": to_i64(ordinal, "source_files.ordinal")?,
            ":path": file.path,
            ":size": to_i64(file.size, "source_files.size")?,
            ":extension": file.extension,
            ":bit_rate": file.bit_rate,
            ":bit_depth": file.bit_depth,
            ":sample_rate": file.sample_rate,
            ":length_secs": file.length_secs,
        })?;
    }
    Ok(())
}

/// Fills in the sources of the `loaded` releases, whose `ids` the `placeholders` bind.
pub(super) fn load_sources(
    conn: &Connection,
    loaded: &mut HashMap<ReleaseId, Release>,
    placeholders: &str,
    ids: impl Params,
) -> Result<(), StoreError> {
    let mut statement = conn.prepare_cached(&format!(
        "SELECT s.id, s.peer, s.directory, s.free_slot, s.upload_speed, s.queue_length, s.match_score, s.found_by,
             s.found_for, s.rejected_at, f.path, f.size, f.extension, f.bit_rate, f.bit_depth, f.sample_rate,
             f.length_secs, s.release_id AS release_id
         FROM sources s LEFT JOIN source_files f ON f.source_id = s.id
         WHERE s.release_id IN ({placeholders}) ORDER BY s.release_id, s.ordinal, f.ordinal"
    ))?;
    let release_id = statement.column_index("release_id")?;
    let mut rows = statement.query(ids)?;
    let mut current = None;
    while let Some(row) = rows.next()? {
        let Some(release) = loaded.get_mut(&ReleaseId(row.get(release_id)?)) else {
            continue;
        };
        let id: i64 = row.get(0)?;
        if current != Some(id) {
            current = Some(id);
            release.sources.push(source_from_row(row)?);
        }
        if let (Some(source), Some(path)) = (
            release.sources.last_mut(),
            row.get::<_, Option<String>>(10)?,
        ) {
            source.files.push(SourceFile {
                path,
                size: from_i64(row.get(11)?, "source_files.size")?,
                extension: row.get(12)?,
                bit_rate: row.get(13)?,
                bit_depth: row.get(14)?,
                sample_rate: row.get(15)?,
                length_secs: row.get(16)?,
            });
        }
    }
    Ok(())
}

fn source_from_row(row: &Row<'_>) -> Result<Source, StoreError> {
    let found_by: String = row.get(7)?;
    let found_by = match (found_by.as_str(), row.get::<_, Option<String>>(8)?) {
        ("release_search", None) => FoundBy::ReleaseSearch,
        ("track_search", Some(position)) => FoundBy::TrackSearch(Position(position)),
        (other, position) => {
            return Err(StoreError::Corrupt {
                column: "sources.found_by, sources.found_for",
                value: format!("{other}, {position:?}"),
            });
        }
    };
    Ok(Source {
        peer: PeerName(row.get(1)?),
        directory: row.get(2)?,
        files: Vec::new(),
        free_slot: row.get(3)?,
        upload_speed: from_i64(row.get(4)?, "sources.upload_speed")?,
        queue_length: row.get(5)?,
        match_score: row.get(6)?,
        found_by,
        rejected_at: match row.get::<_, Option<i64>>(9)? {
            None => None,
            Some(at) => Some(Timestamp(from_i64(at, "sources.rejected_at")?)),
        },
    })
}
