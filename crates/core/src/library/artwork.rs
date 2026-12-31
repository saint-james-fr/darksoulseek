//! On-disk artwork for a filed release: embedded pictures and `cover.jpg`, deduplicated for the release page gallery.
#![expect(
    clippy::disallowed_methods,
    reason = "library artwork inspects the user's filed paths on disk"
)]

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use domain::{Position, ReleaseId};

use crate::App;
use crate::store::StoreError;

use super::cover::is_image_bytes;

const MAX_EMBED_BYTES: usize = 4 * 1024 * 1024;
const COVER_FILE: &str = "cover.jpg";
const SCAN_BUDGET: Duration = Duration::from_secs(8);

/// The last release read, so applying a cover does not read its files again. One entry: it holds whole pictures.
static LAST_SCAN: Mutex<Option<(ReleaseId, String, ScanReleaseArtwork)>> = Mutex::new(None);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArtworkSource {
    Embedded,
    CoverJpg,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtworkVariant {
    pub fingerprint: String,
    pub picture_bytes: Vec<u8>,
    pub thumb_jpeg: Vec<u8>,
    pub preview_jpeg: Vec<u8>,
    /// Width and height of the picture itself, when its header says.
    pub size: Option<(u32, u32)>,
    pub sources: Vec<ArtworkSource>,
    pub positions: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScanReleaseArtwork {
    pub variants: Vec<ArtworkVariant>,
    pub scanned_tracks: u32,
    pub total_tracks: u32,
}

/// Reads filed track paths and folder `cover.jpg`, deduplicates by picture bytes.
pub async fn scan_release(app: &App, release: ReleaseId) -> Result<ScanReleaseArtwork, StoreError> {
    let row = app
        .read(move |conn| crate::release::store::load_release(conn, release))
        .await?;
    let Some(row) = row else {
        return Ok(ScanReleaseArtwork {
            variants: Vec::new(),
            scanned_tracks: 0,
            total_tracks: 0,
        });
    };
    let filed: Vec<(Position, PathBuf)> = row
        .tracks
        .iter()
        .filter_map(|track| {
            let domain::TrackOutcome::Filed { path, .. } = &track.outcome else {
                return None;
            };
            Some((track.position.clone(), PathBuf::from(path)))
        })
        .collect();
    let Some(folder) = row.album_folder().map(str::to_owned) else {
        return Ok(ScanReleaseArtwork {
            variants: Vec::new(),
            scanned_tracks: 0,
            total_tracks: 0,
        });
    };
    let total = u32::try_from(filed.len()).unwrap_or(u32::MAX);
    if total == 0 {
        return Ok(ScanReleaseArtwork {
            variants: Vec::new(),
            scanned_tracks: 0,
            total_tracks: 0,
        });
    }
    let release_id = release;
    Ok(tokio::task::spawn_blocking(move || {
        scan_with_cache(release_id, &folder, &filed, total, SCAN_BUDGET)
    })
    .await
    .unwrap_or(ScanReleaseArtwork {
        variants: Vec::new(),
        scanned_tracks: 0,
        total_tracks: total,
    }))
}

/// One on-disk variant that already matches the catalog — hide the compare UI (usual post–Discogs embed).
///
/// Raw bytes often differ (CDN re-encode, thumb vs full). Compare normalized JPEGs from both sides the same way.
pub fn settled_with_catalog(scan: &ScanReleaseArtwork, catalog: &[u8]) -> bool {
    if scan.variants.len() != 1 {
        return false;
    }
    let variant = &scan.variants[0];
    if variant.fingerprint == fingerprint(catalog) {
        return true;
    }
    previews_match(catalog, &variant.picture_bytes)
}

fn previews_match(catalog: &[u8], on_disk: &[u8]) -> bool {
    for edge in [480_u32, 192] {
        let Some(catalog_norm) = resize_jpeg_scaled(catalog, edge) else {
            continue;
        };
        let Some(disk_norm) = resize_jpeg_scaled(on_disk, edge) else {
            continue;
        };
        if catalog_norm == disk_norm {
            return true;
        }
    }
    false
}

/// Replace embedded art (and `cover.jpg` when needed) with one on-disk variant the user picked.
pub async fn apply_variant_for_release(
    app: &App,
    release: ReleaseId,
    fingerprint: &str,
) -> Result<super::cover::CoverOutcome, StoreError> {
    let scan = scan_release(app, release).await?;
    let Some(bytes) = scan
        .variants
        .iter()
        .find(|variant| variant.fingerprint == fingerprint)
        .map(|variant| variant.picture_bytes.clone())
    else {
        return Ok(super::cover::CoverOutcome {
            skipped: 1,
            ..super::cover::CoverOutcome::default()
        });
    };
    super::cover::apply_image_for_release(app, release, bytes).await
}

fn scan_with_cache(
    release: ReleaseId,
    folder: &str,
    filed: &[(Position, PathBuf)],
    total: u32,
    budget: Duration,
) -> ScanReleaseArtwork {
    let key = disk_cache_key(folder, filed);
    let last = || LAST_SCAN.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((of, cached_key, scan)) = &*last()
        && *of == release
        && *cached_key == key
    {
        return scan.clone();
    }
    let (scan, complete) = scan_on_disk(folder, filed, total, budget);
    // A scan that ran out of time is shown but not kept, so the next look reads the rest.
    if complete {
        *last() = Some((release, key, scan.clone()));
    }
    scan
}

/// Cheap invalidation: album folder, filed paths, and newest `mtime` among tracks + `cover.jpg`.
fn disk_cache_key(folder: &str, filed: &[(Position, PathBuf)]) -> String {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    let mut newest = SystemTime::UNIX_EPOCH;
    folder.hash(&mut hasher);
    for (position, path) in filed {
        position.0.hash(&mut hasher);
        path.hash(&mut hasher);
        if let Ok(meta) = std::fs::metadata(path)
            && let Ok(modified) = meta.modified()
        {
            newest = newest.max(modified);
        }
    }
    let cover = Path::new(folder).join(COVER_FILE);
    if let Ok(meta) = std::fs::metadata(&cover)
        && let Ok(modified) = meta.modified()
    {
        newest = newest.max(modified);
    }
    let stamp = newest
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    format!("{:016x}-{stamp}", hasher.finish())
}

/// Reads the pictures, and says whether `budget` was enough to read them all.
fn scan_on_disk(
    folder: &str,
    filed: &[(Position, PathBuf)],
    total: u32,
    budget: Duration,
) -> (ScanReleaseArtwork, bool) {
    let started = Instant::now();
    let mut by_bytes: HashMap<Vec<u8>, (Vec<ArtworkSource>, Vec<String>)> = HashMap::new();
    let mut scanned = 0_u32;
    let mut complete = true;

    for (position, path) in filed {
        if started.elapsed() >= budget {
            complete = false;
            break;
        }
        if !path.is_file() {
            continue;
        }
        scanned = scanned.saturating_add(1);
        if let Some(bytes) = embedded_cover_bytes(path) {
            merge_variant(&mut by_bytes, bytes, ArtworkSource::Embedded, &position.0);
        }
    }

    if complete {
        let cover = Path::new(folder).join(COVER_FILE);
        if cover.is_file()
            && let Ok(bytes) = std::fs::read(&cover)
            && is_image_bytes(&bytes)
        {
            merge_variant(&mut by_bytes, bytes, ArtworkSource::CoverJpg, "folder");
        }
    }

    let mut variants: Vec<ArtworkVariant> = by_bytes
        .into_iter()
        .filter_map(|(bytes, (sources, positions))| {
            let thumb = resize_jpeg(&bytes, 192)?;
            let preview = resize_jpeg(&bytes, 480)?;
            Some(ArtworkVariant {
                fingerprint: fingerprint(&bytes),
                size: picture_size(&bytes),
                picture_bytes: bytes,
                thumb_jpeg: thumb,
                preview_jpeg: preview,
                sources,
                positions,
            })
        })
        .collect();
    variants.sort_by_key(|variant| std::cmp::Reverse(variant.positions.len()));

    let scan = ScanReleaseArtwork {
        variants,
        scanned_tracks: scanned,
        total_tracks: total,
    };
    (scan, complete)
}

fn picture_size(bytes: &[u8]) -> Option<(u32, u32)> {
    use lofty::picture::PictureInformation;
    PictureInformation::from_jpeg(bytes)
        .or_else(|_| PictureInformation::from_png(bytes))
        .ok()
        .map(|picture| (picture.width, picture.height))
        .filter(|(width, height)| *width > 0 && *height > 0)
}

fn merge_variant(
    map: &mut HashMap<Vec<u8>, (Vec<ArtworkSource>, Vec<String>)>,
    bytes: Vec<u8>,
    source: ArtworkSource,
    position: &str,
) {
    let entry = map.entry(bytes).or_insert_with(|| (Vec::new(), Vec::new()));
    if !entry.0.contains(&source) {
        entry.0.push(source);
    }
    if source != ArtworkSource::CoverJpg && !entry.1.iter().any(|p| p == position) {
        entry.1.push(position.to_owned());
    }
}

fn fingerprint(bytes: &[u8]) -> String {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    bytes.hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

pub(super) fn embedded_cover_bytes(path: &Path) -> Option<Vec<u8>> {
    use lofty::config::ParseOptions;
    use lofty::file::TaggedFileExt;
    use lofty::picture::PictureType;
    use lofty::probe::Probe;

    let tagged = Probe::open(path)
        .ok()?
        .options(ParseOptions::new().read_cover_art(true))
        .read()
        .ok()?;
    let tag = tagged.primary_tag().or_else(|| tagged.first_tag())?;
    tag.pictures()
        .iter()
        .find(|pic| pic.pic_type() == PictureType::CoverFront)
        .or_else(|| tag.pictures().first())
        .and_then(|pic| {
            let data = pic.data();
            (data.len() <= MAX_EMBED_BYTES).then(|| data.to_vec())
        })
}

/// Thumbnail fast path skips ffmpeg for tiny JPEGs; settled compare must run both sides through the same scale.
fn resize_jpeg_scaled(bytes: &[u8], max_edge: u32) -> Option<Vec<u8>> {
    let scale = format!("scale={max_edge}:{max_edge}:force_original_aspect_ratio=decrease");
    let mut child = Command::new(super::ffmpeg::binary())
        .args(["-v", "error", "-i", "pipe:0", "-an"])
        .args(["-vf", &scale])
        .args([
            "-frames:v",
            "1",
            "-f",
            "image2pipe",
            "-vcodec",
            "mjpeg",
            "pipe:1",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .ok()?;
    {
        let mut stdin = child.stdin.take()?;
        stdin.write_all(bytes).ok()?;
    }
    let output = child.wait_with_output().ok()?;
    output.status.success().then_some(output.stdout)
}

fn resize_jpeg(bytes: &[u8], max_edge: u32) -> Option<Vec<u8>> {
    if max_edge <= 192 && bytes.len() <= 96 * 1024 && is_image_bytes(bytes) {
        return Some(bytes.to_vec());
    }
    resize_jpeg_scaled(bytes, max_edge).or_else(|| {
        // Server images may ship without ffmpeg; still show a valid JPEG rather than empty gallery.
        is_image_bytes(bytes).then(|| bytes.to_vec())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resize_jpeg_keeps_a_valid_jpeg_when_ffmpeg_is_missing() {
        // Minimal JFIF so is_image_bytes accepts it; larger than the thumb fast-path so ffmpeg is tried.
        let mut jpeg = vec![0xFF, 0xD8, 0xFF, 0xE0];
        jpeg.extend(std::iter::repeat_n(0_u8, 100_000));
        jpeg.extend([0xFF, 0xD9]);
        let out = resize_jpeg(&jpeg, 480).expect("fallback keeps the jpeg");
        assert!(is_image_bytes(&out));
    }

    #[test]
    fn disk_cache_key_changes_when_paths_differ() {
        let a = disk_cache_key(
            "/album",
            &[(Position("1".into()), PathBuf::from("/a.flac"))],
        );
        let b = disk_cache_key(
            "/album",
            &[(Position("2".into()), PathBuf::from("/b.flac"))],
        );
        assert_ne!(a, b);
    }

    #[test]
    fn a_scan_that_ran_out_of_time_is_not_kept() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().to_string_lossy().into_owned();
        let filed = [(Position("1".into()), dir.path().join("1.flac"))];
        std::fs::write(&filed[0].1, b"no picture").unwrap();

        let (scan, complete) = scan_on_disk(&folder, &filed, 1, Duration::ZERO);
        assert_eq!((scan.scanned_tracks, complete), (0, false));
        let (scan, complete) = scan_on_disk(&folder, &filed, 1, SCAN_BUDGET);
        assert_eq!((scan.scanned_tracks, complete), (1, true));

        let cut_short = scan_with_cache(ReleaseId(1), &folder, &filed, 1, Duration::ZERO);
        assert_eq!(cut_short.scanned_tracks, 0);
        let next = scan_with_cache(ReleaseId(1), &folder, &filed, 1, SCAN_BUDGET);
        assert_eq!(next.scanned_tracks, 1, "the next look reads the rest");
        // Only the last release is kept, and it is not read again.
        scan_with_cache(ReleaseId(2), &folder, &filed, 1, SCAN_BUDGET);
        let kept = scan_with_cache(ReleaseId(2), &folder, &filed, 1, Duration::ZERO);
        assert_eq!(kept.scanned_tracks, 1);
        let last = LAST_SCAN.lock().unwrap();
        assert_eq!(
            last.as_ref().map(|(release, ..)| *release),
            Some(ReleaseId(2))
        );
    }

    #[test]
    fn a_picture_says_its_real_size() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["cover.jpg", "cover.png"] {
            let path = dir.path().join(name);
            let made = Command::new(super::super::ffmpeg::binary())
                .args(["-v", "error", "-f", "lavfi", "-i", "color=c=red:s=1200x900"])
                .args(["-frames:v", "1"])
                .arg(&path)
                .status()
                .unwrap();
            assert!(made.success());
            let bytes = std::fs::read(&path).unwrap();
            assert_eq!(picture_size(&bytes), Some((1200, 900)), "{name}");
        }
        assert_eq!(picture_size(b"GIF89a not measured"), None);
    }

    #[test]
    fn fingerprint_is_stable() {
        let a = fingerprint(b"same");
        let b = fingerprint(b"same");
        assert_eq!(a, b);
    }

    #[test]
    fn settled_when_one_variant_matches_catalog_bytes() {
        let bytes = b"\xFF\xD8\xFFcatalog".to_vec();
        let scan = ScanReleaseArtwork {
            variants: vec![ArtworkVariant {
                fingerprint: fingerprint(&bytes),
                picture_bytes: bytes.clone(),
                thumb_jpeg: bytes.clone(),
                preview_jpeg: bytes,
                size: None,
                sources: vec![ArtworkSource::Embedded],
                positions: vec!["1".into()],
            }],
            scanned_tracks: 1,
            total_tracks: 1,
        };
        assert!(settled_with_catalog(&scan, b"\xFF\xD8\xFFcatalog"));
        assert!(!settled_with_catalog(&scan, b"\xFF\xD8\xFFother"));
    }

    #[test]
    fn cover_jpg_merges_as_folder_source() {
        let mut map: HashMap<Vec<u8>, (Vec<ArtworkSource>, Vec<String>)> = HashMap::new();
        let bytes = b"\xFF\xD8\xFFfake".to_vec();
        merge_variant(&mut map, bytes.clone(), ArtworkSource::Embedded, "1");
        merge_variant(&mut map, bytes, ArtworkSource::CoverJpg, "folder");
        assert_eq!(map.len(), 1);
        assert!(
            map.values()
                .next()
                .unwrap()
                .0
                .contains(&ArtworkSource::CoverJpg)
        );
    }
}
