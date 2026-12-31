//! The library tools (14.3, P9/P10): find duplicate copies, retag the library from Discogs data, and repoint the
//! library root. The scan and the pass that acts on it share every decision.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use domain::{FileId, ReleaseId};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};

use crate::library::identity::{behind_links, holds, path_key, strip_root};
use crate::library::track_title::file_key;
use crate::library::{LibraryFs as _, StdLibraryFs, clean_file_name, read_audio};
use crate::store::StoreError;

mod duplicates;
mod names;
mod retag;
mod shared;
pub use duplicates::{DuplicateCopy, Duplicates, duplicates};
pub(super) use names::position_in_front;
pub use names::same_track_name;
pub use retag::{Retagged, retag};

/// One filed track, as the tools see it: where it is and what Discogs says it should be called.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FiledTrack {
    pub release: ReleaseId,
    pub file: FileId,
    pub path: PathBuf,
    pub artist: String,
    pub album: String,
    pub title: String,
    /// The Discogs position ("A1", "3"). The patch writes it as the track number.
    pub position: String,
    /// Where else on the release this title stands ("Untitled" on A1 and B1), filed or not.
    pub same_title_at: Vec<String>,
    /// Another track is filed on this very file. Filled by [`crate::App::filed_tracks`], which can ask the disk.
    pub shared: bool,
    pub year: Option<u16>,
    pub genres: Vec<String>,
    /// Discogs styles, which `STYLE` receives and `GENRE` takes its one value from.
    pub styles: Vec<String>,
    pub label: Option<String>,
    pub catalog_number: Option<String>,
    /// The size this app left the file at when it last wrote its tags, and when. `None` means never tagged by this
    /// app, so the file's tags are unknown and it is read.
    pub tagged_size: Option<i64>,
    pub tagged_at: Option<i64>,
}

/// How far the clock of a file server may run ahead of this machine's before a file looks changed.
const CLOCK_SKEW_MS: i64 = 2 * 60 * 1000;

impl FiledTrack {
    /// Whether this app wrote the file's tags and nothing has changed the file since.
    ///
    /// Another size, or a change later than that write, means another tool touched the file and its tags must be read
    /// again: an editor that reuses the padding keeps the size. Anything unreadable falls back to reading, never to
    /// assuming.
    #[must_use]
    pub fn already_tagged(&self) -> bool {
        let (Some(size), Some(at)) = (self.tagged_size, self.tagged_at) else {
            return false;
        };
        std::fs::metadata(&self.path).is_ok_and(|meta| {
            let modified = meta
                .modified()
                .ok()
                .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
                .and_then(|since| i64::try_from(since.as_millis()).ok());
            i64::try_from(meta.len()).ok() == Some(size)
                && modified.is_some_and(|modified| modified <= at.saturating_add(CLOCK_SKEW_MS))
        })
    }
}

/// A title as the comparison of file names sees it: without a number in front or a copy counter behind, so "Etude" and
/// "Etude (2)" are one name and neither proves the other a copy.
fn title_key(title: &str) -> String {
    file_key(&clean_file_name(&format!("{title}.flac")))
}

/// Every title of every release, with the positions that have it.
fn positions_by_title(
    conn: &Connection,
) -> Result<HashMap<(ReleaseId, String), Vec<String>>, StoreError> {
    let mut statement = conn.prepare_cached("SELECT release_id, position, title FROM tracks")?;
    let rows = statement.query_map([], |row| {
        Ok((
            ReleaseId(row.get(0)?),
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
        ))
    })?;
    let mut positions: HashMap<_, Vec<String>> = HashMap::new();
    for row in rows {
        let (release, position, title) = row?;
        positions
            .entry((release, title_key(&title)))
            .or_default()
            .push(position);
    }
    Ok(positions)
}

/// Every filed track with a known path, as the store has it. [`crate::App::filed_tracks`] also looks at the disk.
pub fn filed_tracks(conn: &Connection) -> Result<Vec<FiledTrack>, StoreError> {
    let same_title = positions_by_title(conn)?;
    let mut statement = conn.prepare_cached(
        "SELECT t.release_id, t.filed_file_id, t.filed_path, t.title, r.artist, r.title, r.year, r.genres,
                r.styles, r.label, r.catalog_number, t.position, t.tagged_size, t.tagged_at
         FROM tracks t JOIN releases r ON r.id = t.release_id
         WHERE t.outcome = 'filed' AND t.filed_file_id IS NOT NULL AND t.filed_path IS NOT NULL
         ORDER BY r.artist COLLATE NOCASE, r.title COLLATE NOCASE, t.ordinal",
    )?;
    let rows = statement
        .query_map([], |row| {
            Ok(FiledTrack {
                release: ReleaseId(row.get(0)?),
                file: FileId(row.get(1)?),
                path: PathBuf::from(row.get::<_, String>(2)?),
                title: row.get(3)?,
                artist: row.get(4)?,
                album: row.get(5)?,
                year: u16::try_from(row.get::<_, Option<i64>>(6)?.unwrap_or(0))
                    .ok()
                    .filter(|year| *year > 0),
                genres: serde_json::from_str(&row.get::<_, String>(7)?).unwrap_or_default(),
                styles: serde_json::from_str(&row.get::<_, String>(8)?).unwrap_or_default(),
                label: row.get(9)?,
                catalog_number: row.get(10)?,
                position: row.get(11)?,
                same_title_at: Vec::new(),
                shared: false,
                tagged_size: row.get(12)?,
                tagged_at: row.get(13)?,
            })
        })?
        .map(|track| {
            track.map(|mut track| {
                let key = (track.release, title_key(&track.title));
                track.same_title_at = same_title
                    .get(&key)
                    .into_iter()
                    .flatten()
                    .filter(|position| **position != track.position)
                    .cloned()
                    .collect();
                track
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

/// The folder a release's files belong in: the one it already has. A release's album folder is decided when its
/// first track is filed (`pick_album_folder`), so a rename never moves a whole album — the user may have organised
/// alongside it.
#[must_use]
pub fn album_folder(track: &FiledTrack) -> PathBuf {
    track
        .path
        .parent()
        .map_or_else(PathBuf::new, Path::to_path_buf)
}

/// The filed tracks by the folder they live in, one entry per folder however its name is spelled or reached.
#[must_use]
pub fn by_folder(tracks: &[FiledTrack]) -> Vec<(PathBuf, Vec<&FiledTrack>)> {
    let mut keys: HashMap<PathBuf, String> = HashMap::new();
    let mut folders: std::collections::BTreeMap<String, (PathBuf, Vec<&FiledTrack>)> =
        std::collections::BTreeMap::new();
    for track in tracks {
        let folder = album_folder(track);
        let key = keys
            .entry(folder.clone())
            .or_insert_with(|| folder_key(&folder))
            .clone();
        folders
            .entry(key)
            .or_insert_with(|| (folder, Vec::new()))
            .1
            .push(track);
    }
    folders.into_values().collect()
}

/// One key per folder on disk: a link or another spelling of its name gives the same one.
fn folder_key(folder: &Path) -> String {
    path_key(
        &folder
            .canonicalize()
            .unwrap_or_else(|_| folder.to_path_buf()),
    )
}

/// Formats that keep every sample, and ones that throw samples away. A lossy copy of a track the folder also holds
/// losslessly adds nothing but disk; the reverse is not true.
const LOSSLESS: &[&str] = &["flac", "wav", "aiff", "aif", "ape", "wv"];
const LOSSY: &[&str] = &["mp3", "m4a", "ogg", "opus"];

/// Which lossless copy to keep when a folder holds more than one, best first.
///
/// The legacy order (`cleanup.ts`), which was tuned on this library: FLAC is the same samples in half the space, so
/// an AIFF or WAV beside it is redundant. Formats absent from this list rank last, so a lossy file never outranks a
/// lossless one.
const KEEP_FORMAT_ORDER: &[&str] = &[".flac", ".ape", ".wv", ".aiff", ".aif", ".wav"];

/// Lower is better. An unknown extension ranks after every known one.
fn keep_rank(path: &Path) -> usize {
    let extension = format!(".{}", extension(path));
    KEEP_FORMAT_ORDER
        .iter()
        .position(|known| *known == extension)
        .unwrap_or(KEEP_FORMAT_ORDER.len())
}

/// A different rip of one performance, not two recordings. The legacy value: a WAV and a FLAC of the same take
/// differ by the encoder's padding; two takes differ by seconds to minutes.
const SAME_LENGTH_CROSS_FORMAT_SECS: u32 = 2;

/// Why a file is a deletion candidate. Reported per file so a deletion can be justified afterwards.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CopyReason {
    /// A lossy file whose track the folder also holds losslessly.
    LossyCopy,
    /// A lower-ranked lossless copy of a track the folder holds in a better format (`KEEP_FORMAT_ORDER`).
    WorseLossless,
}

impl CopyReason {
    /// The word the report uses.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            CopyReason::LossyCopy => "lossy copy of a lossless track",
            CopyReason::WorseLossless => "lossless copy in a lower-ranked format",
        }
    }
}

/// One file the pass would delete, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CopyCandidate {
    pub path: PathBuf,
    /// The file worth keeping.
    pub kept: PathBuf,
    pub why: CopyReason,
}

/// A release folder on disk that holds audio but has no filed track in the store (skipped import, legacy rip, …).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OrphanFolder {
    pub folder: PathBuf,
    pub paths: Vec<PathBuf>,
}

/// A folder holding noticeably more files than the release's index knows about: the signature of the whole album
/// sitting there twice under two naming conventions. Reported, never acted on by name — the names do not pair.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtraCopyFolder {
    pub folder: PathBuf,
    pub indexed: usize,
    pub on_disk: usize,
    pub untracked: usize,
    /// Audio files in the folder that no track row claims (same set that tripped the threshold).
    pub untracked_paths: Vec<PathBuf>,
}

/// What one release folder's scan found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FolderScan {
    pub candidates: Vec<CopyCandidate>,
    /// Files on disk with no `tracks` row. The import never recorded files it did not move itself.
    pub untracked: Vec<PathBuf>,
    /// Set when the folder holds materially more files than the index knows.
    pub extra_copies: Option<ExtraCopyFolder>,
}

/// Names that are never music untracked findings (covers, partial downloads, share temp files).
#[must_use]
pub fn is_untracked_junk(name: &str) -> bool {
    if name.starts_with('.') {
        return true;
    }
    let lower = name.to_ascii_lowercase();
    if lower.starts_with(".smbdelete") {
        return true;
    }
    if matches!(
        lower.as_str(),
        "cover.jpg" | "cover.jpeg" | "folder.jpg" | "folder.jpeg"
    ) {
        return true;
    }
    // Soulseek partials: `Track.flac.<token>` where token is an opaque suffix.
    let Some((stem, tail)) = lower.rsplit_once('.') else {
        return false;
    };
    if tail.len() >= 8
        && tail.chars().all(|ch| ch.is_ascii_alphanumeric())
        && stem.contains('.')
        && matches!(
            stem.rsplit_once('.').map(|(_, ext)| ext),
            Some("flac" | "mp3" | "wav" | "m4a")
        )
    {
        return true;
    }
    false
}

/// Whether a file name looks like an audio track the maintenance untracked lane should show.
#[must_use]
pub fn is_library_audio_name(name: &str) -> bool {
    if is_untracked_junk(name) {
        return false;
    }
    name.rsplit_once('.')
        .is_some_and(|(_, extension)| domain::search::is_audio_extension(extension))
}

/// Classifies one release folder against the tracks the database knows.
///
/// The database is the starting point, not the whole picture: the legacy import only recorded files it moved itself,
/// so a rip that was already in the folder has no row and `duplicates` (which reads rows) cannot see it. This lists
/// the folder instead, and pairs what it finds by the extent and duration rules the legacy app tuned on this library.
///
/// Nothing is deleted here. A candidate is a claim, and both the report and the user stand between it and a deletion.
#[must_use]
pub fn scan_folder(folder: &Path, known: &[&FiledTrack]) -> FolderScan {
    scan_folder_with(folder, known, &[])
}

/// [`scan_folder`] with what the filed links of the whole library open: such a song can be in any folder.
pub(in crate::library) fn scan_folder_with(
    folder: &Path,
    known: &[&FiledTrack],
    behind_links: &[PathBuf],
) -> FolderScan {
    let Ok(names) = StdLibraryFs.file_names_in(folder) else {
        return FolderScan::default();
    };
    let mut scan = FolderScan::default();

    let indexed: std::collections::HashSet<String> = known
        .iter()
        .map(|track| path_key(Path::new(track_name(&track.path))))
        .collect();
    for name in &names {
        if !is_library_audio_name(name) {
            continue;
        }
        let path = folder.join(name);
        // The listing may spell a filed name another way (macOS lists the accents of a network share decomposed).
        // Calling such a file untracked would offer the user's own track for deletion.
        if indexed.contains(&path_key(Path::new(name)))
            || holds(known.iter().map(|track| track.path.as_path()), &path)
            || holds(behind_links.iter().map(PathBuf::as_path), &path)
        {
            continue;
        }
        scan.candidates.extend(still_a_copy(&path, known));
        scan.untracked.push(path);
    }

    if !indexed.is_empty() {
        let threshold = std::cmp::max(3, indexed.len().div_ceil(2));
        if scan.untracked.len() >= threshold {
            scan.extra_copies = Some(ExtraCopyFolder {
                folder: folder.to_path_buf(),
                indexed: indexed.len(),
                on_disk: names.len(),
                untracked: scan.untracked.len(),
                untracked_paths: scan.untracked.clone(),
            });
        }
    }
    scan
}

/// Top-level library folders that hold audio but no filed track points into them. The list ends early once `stopped`
/// says so.
#[must_use]
pub fn orphan_folders(
    library: &Path,
    tracks: &[FiledTrack],
    stopped: &dyn Fn() -> bool,
) -> Vec<OrphanFolder> {
    let Ok(entries) = std::fs::read_dir(library) else {
        return Vec::new();
    };
    let known: std::collections::HashSet<String> = by_folder(tracks)
        .iter()
        .map(|(folder, _)| folder_key(folder))
        .collect();
    let behind_links = behind_links(tracks.iter().map(|track| track.path.as_path()));
    let mut out = Vec::new();
    for entry in entries.flatten() {
        if stopped() {
            break;
        }
        if !entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            continue;
        }
        let folder = entry.path();
        if known.contains(&folder_key(&folder)) {
            continue;
        }
        let Ok(files) = StdLibraryFs.file_names_in(&folder) else {
            continue;
        };
        let paths: Vec<PathBuf> = files
            .iter()
            .filter(|file| is_library_audio_name(file))
            .map(|file| folder.join(file))
            .filter(|path| !holds(behind_links.iter().map(PathBuf::as_path), path))
            .collect();
        if paths.is_empty() {
            continue;
        }
        out.push(OrphanFolder { folder, paths });
    }
    out
}

fn track_name(path: &Path) -> &str {
    path.file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default()
}

/// Whether `candidate` repeats a filed track the folder holds in a better format, and which one. The scan asks it to
/// build the report, and a delete asks it again, because the folder may have changed since.
///
/// The extension pair alone is not enough: a peer can ship an MP3 of something else under a similar name. Both files
/// must have a readable duration that agree within [`SAME_LENGTH_CROSS_FORMAT_SECS`], which is the deliberate
/// difference from the legacy `verdictFor` (it trusts the extension pair before reading a duration).
#[must_use]
pub fn still_a_copy(candidate: &Path, known: &[&FiledTrack]) -> Option<CopyCandidate> {
    let candidate_secs = duration(candidate)?;
    let candidate_ext = extension(candidate);
    let is_lossy = LOSSY.contains(&candidate_ext.as_str());
    let is_lossless = LOSSLESS.contains(&candidate_ext.as_str());
    if !is_lossy && !is_lossless {
        return None;
    }
    let candidate_rank = keep_rank(candidate);

    // The best copy of this same recording the folder holds in a *known* track, with its duration gap.
    let best = known
        .iter()
        .filter(|kept| {
            let kept_ext = extension(&kept.path);
            // A copy may only ever beat something better than itself. A lossy file is beaten by any lossless one; a
            // lossless file only by a strictly better-ranked lossless one, which is what stops two FLACs from
            // deleting each other.
            if is_lossy {
                LOSSLESS.contains(&kept_ext.as_str())
            } else {
                LOSSLESS.contains(&kept_ext.as_str()) && keep_rank(&kept.path) < candidate_rank
            }
        })
        // Duration alone is not evidence: two different tracks on one album can run the same length, and deleting on
        // that basis destroys audio. The names must agree first; duration only confirms.
        .filter(|kept| same_track_name(candidate, &kept.path))
        // A file of two tracks may hold the other one's song.
        .filter(|kept| !kept.shared && !names::is_another_track(candidate, kept))
        .filter_map(|kept| duration(&kept.path).map(|secs| (secs.abs_diff(candidate_secs), kept)))
        .filter(|(gap, _)| *gap <= SAME_LENGTH_CROSS_FORMAT_SECS)
        .min_by_key(|(gap, kept)| (*gap, keep_rank(&kept.path)));

    let (_, kept) = best?;
    let why = if is_lossy {
        CopyReason::LossyCopy
    } else {
        CopyReason::WorseLossless
    };
    Some(CopyCandidate {
        path: candidate.to_path_buf(),
        kept: kept.path.clone(),
        why,
    })
}

fn duration(path: &Path) -> Option<u32> {
    read_audio(path).and_then(|truth| truth.duration_secs)
}

fn extension(path: &Path) -> String {
    path.extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
}

/// Rewrites every filed path and every album folder from under `from` to under `to`, all of them or none. The files
/// are assumed already moved; this makes the store agree. Returns how many tracks changed.
///
/// The album folder counts as much as the files: it is where the next track of the release is filed.
pub fn rewrite_paths(conn: &mut Connection, from: &Path, to: &Path) -> Result<u32, StoreError> {
    // An empty root matches every path, and an empty replacement makes every one of them relative: refuse both
    // rather than rewrite the whole library into nonsense.
    if from.as_os_str().is_empty() || to.as_os_str().is_empty() {
        return Ok(0);
    }
    let change = conn.transaction()?;
    let mut updated = 0_u32;
    for (row, new_path) in paths_under(&change, FILED_PATHS, from, to)? {
        let rows = change.execute(
            "UPDATE tracks SET filed_path = ?1 WHERE rowid = ?2",
            rusqlite::params![new_path, row],
        )?;
        updated = updated.saturating_add(u32::try_from(rows).unwrap_or(u32::MAX));
    }
    for (row, new_path) in paths_under(&change, ALBUM_FOLDERS, from, to)? {
        change.execute(
            "UPDATE releases SET library_path = ?1 WHERE rowid = ?2",
            rusqlite::params![new_path, row],
        )?;
    }
    change.commit()?;
    Ok(updated)
}

const FILED_PATHS: &str = "SELECT rowid, filed_path FROM tracks WHERE filed_path IS NOT NULL";
const ALBUM_FOLDERS: &str =
    "SELECT rowid, library_path FROM releases WHERE library_path IS NOT NULL";

/// The rows of `query` whose path is under `from`, each with what the path becomes under `to`.
fn paths_under(
    conn: &Connection,
    query: &str,
    from: &Path,
    to: &Path,
) -> Result<Vec<(i64, String)>, StoreError> {
    let mut statement = conn.prepare(query)?;
    let paths = statement
        .query_map([], |row| Ok((row.get(0)?, row.get::<_, String>(1)?)))?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(paths
        .into_iter()
        .filter_map(|(row, path)| {
            let new_path = repointed(Path::new(&path), from, to)?;
            Some((row, new_path.to_string_lossy().into_owned()))
        })
        .collect())
}

/// `path` under `to` instead of `from`, or `None` when it is not under `from`, however its accents are encoded.
#[must_use]
pub fn repointed(path: &Path, from: &Path, to: &Path) -> Option<PathBuf> {
    strip_root(path, from).map(|rest| to.join(rest))
}

/// The tracks each release still calls `missing`, as `(position, title)`, so the report can check whether the folder
/// actually holds a file for them. A track the user does not want is not a gap, so only wanted ones are listed.
pub fn missing_tracks_by_release(
    conn: &Connection,
) -> Result<HashMap<ReleaseId, Vec<(String, String)>>, StoreError> {
    let mut statement = conn.prepare_cached(
        "SELECT release_id, position, title FROM tracks
         WHERE outcome = 'missing' AND wanted = 1
         ORDER BY release_id, ordinal",
    )?;
    let rows = statement.query_map([], |row| {
        Ok((
            ReleaseId(row.get::<_, i64>(0)?),
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
        ))
    })?;
    let mut map: HashMap<ReleaseId, Vec<(String, String)>> = HashMap::new();
    for row in rows {
        let (release, position, title) = row?;
        map.entry(release).or_default().push((position, title));
    }
    Ok(map)
}

/// The release catalog a `FiledTrack` row already carries, so the patch stays described in one place.
pub fn catalog_of(track: &FiledTrack) -> domain::Catalog {
    domain::Catalog {
        artist: track.artist.clone(),
        title: track.album.clone(),
        year: track.year,
        genres: track.genres.clone(),
        styles: track.styles.clone(),
        label: track.label.clone(),
        catalog_number: track.catalog_number.clone(),
        ..domain::Catalog::default()
    }
}

impl crate::App {
    /// Records which files a retag pass left tagged, and at what size, so the next pass skips them.
    pub async fn record_tagged(&self, tagged: Vec<(PathBuf, i64)>) -> Result<u32, StoreError> {
        let now = self.clock().now().0;
        self.writer()
            .call(move |conn| retag::record_tagged(conn, &tagged, now))
            .await
            .map_err(StoreError::from)?
    }

    /// Rewrites every filed path from one library root to another (14.3). The user moved the folder; this makes the
    /// store say so.
    ///
    /// One writer call after the filesystem work, like `record_tagged`: the store is the last thing to change.
    pub async fn repoint_library_root(&self, from: &Path, to: &Path) -> Result<u32, StoreError> {
        let from = from.to_path_buf();
        let to = to.to_path_buf();
        self.writer()
            .call(move |conn| rewrite_paths(conn, &from, &to))
            .await
            .map_err(StoreError::from)?
    }
}
