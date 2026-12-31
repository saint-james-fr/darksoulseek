//! Cover art for a release's library folder: inside the audio file when the container carries a picture, and
//! `cover.jpg` beside the audio when it cannot. Ported from the reference app's `library/cover-art.ts`.
//!
//! One pass is safe to run twice: a file that already carries art is left alone, an image already in the folder is
//! reused instead of fetched, and an existing `cover.jpg` is never overwritten — unless the user asks for Discogs art.
#![expect(
    clippy::disallowed_methods,
    reason = "this is core::library doing the folder's own I/O: it reads and writes files and runs ffmpeg for the picture stream"
)]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use domain::ReleaseId;

use crate::App;
use crate::store::StoreError;

use super::fs::{LibraryFs as _, StdLibraryFs};

/// Containers ffmpeg can attach a picture to. A folder with any other kind of song gets `cover.jpg`.
const PICTURE_CONTAINERS: &[&str] = &["flac", "mp3", "m4a"];
/// An image a previous pass or the user left in the folder wins over Discogs on the automatic pass.
const IMAGE_EXTENSIONS: &[&str] = &["jpg", "jpeg", "png", "webp", "gif", "bmp"];
const COVER_FILE: &str = "cover.jpg";
const MAX_COVER_BYTES: usize = 20 * 1024 * 1024;
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct CoverOutcome {
    pub embedded: u32,
    pub written: u32,
    pub skipped: u32,
    pub failed: u32,
}

impl CoverOutcome {
    /// Nothing to do: no folder yet, no song in it, or no picture to give it.
    const SKIPPED: Self = Self {
        embedded: 0,
        written: 0,
        skipped: 1,
        failed: 0,
    };
}

/// Ensures the release's folder carries its cover. No folder (not filed yet), no image and an unreadable folder are
/// all a quiet skip: cover art is a finish, not a reason to fail a download.
pub async fn ensure_for_release(app: &App, release: ReleaseId) -> Result<CoverOutcome, StoreError> {
    let Some(album) = album_of(app, release).await? else {
        return Ok(CoverOutcome::SKIPPED);
    };
    let image = fetch_catalog_image(album.cover_url, album.thumb_url).await;
    Ok(cover_pass(app, release, album.folder, image, false).await)
}

/// Discogs art over peer folder images and existing embedded pictures — the release page's explicit action.
pub async fn apply_discogs_cover_for_release(
    app: &App,
    release: ReleaseId,
) -> Result<CoverOutcome, StoreError> {
    let Some(album) = album_of(app, release).await? else {
        return Ok(CoverOutcome::SKIPPED);
    };
    let Some(image) = fetch_catalog_image(album.cover_url, album.thumb_url).await else {
        return Ok(CoverOutcome::SKIPPED);
    };
    Ok(cover_pass(app, release, album.folder, Some(image), true).await)
}

/// Chosen on-disk art, applied like Discogs: replaces existing embedded pictures and `cover.jpg`.
pub async fn apply_image_for_release(
    app: &App,
    release: ReleaseId,
    image: Vec<u8>,
) -> Result<CoverOutcome, StoreError> {
    let Some(album) = album_of(app, release).await? else {
        return Ok(CoverOutcome::SKIPPED);
    };
    Ok(cover_pass(app, release, album.folder, Some(image), true).await)
}

struct Album {
    folder: PathBuf,
    cover_url: Option<String>,
    thumb_url: Option<String>,
}

/// The release's library folder and its catalog pictures. `None` when nothing is filed yet.
async fn album_of(app: &App, release: ReleaseId) -> Result<Option<Album>, StoreError> {
    let row = app
        .read(move |conn| crate::release::store::load_release(conn, release))
        .await?;
    Ok(row.and_then(|row| {
        Some(Album {
            folder: PathBuf::from(row.album_folder()?),
            cover_url: row.catalog.cover_url.clone(),
            thumb_url: row.catalog.thumb_url.clone(),
        })
    }))
}

async fn cover_pass(
    app: &App,
    release: ReleaseId,
    folder: PathBuf,
    image: Option<Vec<u8>>,
    replace: bool,
) -> CoverOutcome {
    let _files = app.file_locks().hold(release).await;
    tokio::task::spawn_blocking(move || ensure_in_folder(&folder, image.as_deref(), replace))
        .await
        .unwrap_or_default()
}

/// Catalog cover bytes for compare-with-disk (same fetch as the automatic embed pass).
pub async fn fetch_catalog_image(
    cover_url: Option<String>,
    thumb_url: Option<String>,
) -> Option<Vec<u8>> {
    if let Some(bytes) = fetch_cover(cover_url).await {
        return Some(bytes);
    }
    fetch_cover(thumb_url).await
}

/// The bytes of the first usable image URL. A missing cover is not an error: the file simply keeps its own art.
async fn fetch_cover(url: Option<String>) -> Option<Vec<u8>> {
    let url = url?;
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(30))
        .build()
        .ok()?;
    let response = client.get(url).send().await.ok()?;
    if !response.status().is_success() {
        return None;
    }
    let typed_image = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.starts_with("image/"));
    let bytes = response.bytes().await.ok()?;
    if bytes.is_empty() || bytes.len() > MAX_COVER_BYTES {
        return None;
    }
    (typed_image || is_image_bytes(&bytes)).then(|| bytes.to_vec())
}

pub(super) fn is_image_bytes(bytes: &[u8]) -> bool {
    bytes.len() >= 4
        && ((bytes[0] == 0xFF && bytes[1] == 0xD8)
            || bytes.starts_with(b"\x89PNG")
            || bytes.starts_with(b"GIF8")
            || (bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP"))
}

/// Gives every song of `folder` a picture. `replace` puts `chosen` over what is there; without it a song that has a
/// picture keeps it, and an image already in the folder goes before `chosen`.
fn ensure_in_folder(folder: &Path, chosen: Option<&[u8]>, replace: bool) -> CoverOutcome {
    let mut outcome = CoverOutcome::default();
    let Ok(entries) = std::fs::read_dir(folder) else {
        return CoverOutcome::SKIPPED;
    };
    let mut audio = Vec::new();
    let mut images = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        // Hidden files are never the user's: macOS leaves a `._cover.jpg` beside `cover.jpg` on a share.
        if entry.file_name().to_string_lossy().starts_with('.') || !path.is_file() {
            continue;
        }
        let Some(extension) = extension(&path) else {
            continue;
        };
        if domain::search::is_audio_extension(&extension) {
            audio.push(path);
        } else if IMAGE_EXTENSIONS.contains(&extension.as_str()) {
            images.push(path);
        }
    }
    if audio.is_empty() {
        return CoverOutcome::SKIPPED;
    }
    let is_cover = |path: &Path| {
        path.file_name()
            .is_some_and(|name| name.eq_ignore_ascii_case(COVER_FILE))
    };
    let has_cover_file = images.iter().any(|path| is_cover(path));
    images.sort_by_key(|path| (!is_cover(path), path.clone()));
    let replace = replace && chosen.is_some();
    let found = images.into_iter().next().filter(|_| !replace);
    // A chosen image is written once, under a name no real image uses, and removed after the pass.
    let scratch = chosen
        .filter(|_| found.is_none())
        .and_then(|bytes| scratch_path(folder, bytes));
    let Some(image) = found.or_else(|| scratch.clone()) else {
        // The image the user chose could not be used. Another one in its place would not be what they asked for.
        return CoverOutcome {
            skipped: u32::from(chosen.is_none()),
            failed: u32::from(chosen.is_some()),
            ..CoverOutcome::default()
        };
    };

    let mut needs_beside = false;
    for path in &audio {
        let picture_container = extension(path)
            .is_some_and(|extension| PICTURE_CONTAINERS.contains(&extension.as_str()));
        if !picture_container {
            needs_beside = true;
            continue;
        }
        if has_picture(path) && !replace {
            outcome.skipped += 1;
            continue;
        }
        if embed_picture(path, &image) {
            outcome.embedded += 1;
        } else {
            // A container that promised a picture but refused one still gets the folder fallback.
            needs_beside = true;
            outcome.failed += 1;
        }
    }
    if needs_beside && (!has_cover_file || replace) && write_beside(folder, &image) {
        outcome.written += 1;
    }
    if let Some(path) = scratch {
        let _removed = std::fs::remove_file(path);
    }
    outcome
}

/// The image file a fetched cover becomes. The extension is cosmetic — ffmpeg sniffs the bytes — but keeping the
/// original `.jpg` name out of the way means a user's own cover is never overwritten.
fn scratch_path(folder: &Path, bytes: &[u8]) -> Option<PathBuf> {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let path = folder.join(format!(
        ".darksoulseek-cover-{}-{id}.jpg",
        std::process::id()
    ));
    std::fs::write(&path, bytes).ok()?;
    Some(path)
}

/// The cover already there is replaced whole or not at all.
fn write_beside(folder: &Path, image: &Path) -> bool {
    std::fs::read(image)
        .and_then(|bytes| StdLibraryFs.write_bytes(&folder.join(COVER_FILE), &bytes))
        .is_ok()
}

/// Whether the file already carries an attached picture. A null output makes the map succeed only when there is a
/// video stream to map, which avoids needing ffprobe beside ffmpeg.
fn has_picture(file: &Path) -> bool {
    use std::process::Command;
    Command::new(super::ffmpeg::binary())
        .args(["-v", "error", "-i"])
        .arg(file)
        .args(["-map", "0:v", "-c", "copy", "-f", "null", "-"])
        .output()
        .is_ok_and(|output| output.status.success())
}

/// Puts the picture in the file. The audio is copied, not re-encoded, and [`rewrite`] keeps the original unless every
/// packet of it arrived in the new file.
fn embed_picture(audio: &Path, image: &Path) -> bool {
    let embedded = super::rewrite::rewrite(audio, |work| {
        let done = work.with_file_name(format!(
            ".embed-{}",
            work.file_name().unwrap_or_default().to_string_lossy()
        ));
        let outcome = run_embed(work, image, &done).and_then(|()| std::fs::rename(&done, work));
        if outcome.is_err() {
            let _removed = std::fs::remove_file(&done);
        }
        outcome
    });
    if let Err(error) = &embedded {
        tracing::warn!(path = %audio.display(), ?error, "the cover was not embedded");
    }
    embedded.is_ok()
}

fn run_embed(audio: &Path, image: &Path, done: &Path) -> std::io::Result<()> {
    // `-xerror`: without it ffmpeg reports success after a read error and leaves a shorter song.
    let status = std::process::Command::new(super::ffmpeg::binary())
        .args(["-v", "error", "-nostdin", "-xerror", "-y", "-i"])
        .arg(audio)
        .arg("-i")
        .arg(image)
        .args(["-map", "0:a", "-map", "1:v", "-c:a", "copy"])
        .args(["-c:v", if is_jpeg(image) { "copy" } else { "mjpeg" }])
        .args(["-disposition:v", "attached_pic"])
        .args(["-metadata:s:v", "title=Album cover"])
        .args(["-metadata:s:v", "comment=Cover (front)"])
        .arg(done)
        .status()?;
    if status.success() {
        Ok(())
    } else {
        Err(std::io::Error::other("ffmpeg refused the cover"))
    }
}

fn is_jpeg(image: &Path) -> bool {
    extension(image).is_some_and(|extension| extension == "jpg" || extension == "jpeg")
}

fn extension(path: &Path) -> Option<String> {
    path.extension()
        .and_then(std::ffi::OsStr::to_str)
        .map(str::to_ascii_lowercase)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_without_audio_is_skipped() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("cover.jpg"), b"not really an image").unwrap();
        let outcome = ensure_in_folder(dir.path(), None, false);
        assert_eq!(
            outcome,
            CoverOutcome {
                skipped: 1,
                ..CoverOutcome::default()
            }
        );
    }

    #[test]
    fn a_fetched_cover_beside_aiff_is_written_and_a_second_pass_keeps_it() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("track.aiff"), b"audio").unwrap();
        let outcome = ensure_in_folder(dir.path(), Some(b"image bytes"), false);
        assert_eq!(outcome.written, 1);
        assert!(dir.path().join(COVER_FILE).exists());

        let again = ensure_in_folder(dir.path(), Some(b"other image"), false);
        assert_eq!(again.written, 0, "an existing cover is left alone");
        let leftovers = std::fs::read_dir(dir.path())
            .unwrap()
            .flatten()
            .filter(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with(".darksoulseek-cover-")
            })
            .count();
        assert_eq!(leftovers, 0, "the fetched scratch image is removed");
    }

    #[test]
    fn hidden_files_are_neither_songs_nor_covers() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("track.opus"), b"audio").unwrap();
        std::fs::write(dir.path().join("._cover.jpg"), b"finder data").unwrap();
        let outcome = ensure_in_folder(dir.path(), Some(b"discogs art"), false);
        assert_eq!(outcome.written, 1, "an opus folder gets a cover too");
        assert_eq!(
            std::fs::read(dir.path().join(COVER_FILE)).unwrap(),
            b"discogs art"
        );

        let hidden = tempfile::tempdir().unwrap();
        std::fs::write(hidden.path().join("._track.opus"), b"finder data").unwrap();
        assert_eq!(
            ensure_in_folder(hidden.path(), Some(b"discogs art"), false),
            CoverOutcome::SKIPPED
        );
    }

    #[test]
    fn the_folders_own_cover_goes_before_its_other_images() {
        let dir = tempfile::tempdir().unwrap();
        let make = |source: &str, name: &str| {
            let made = std::process::Command::new(crate::library::ffmpeg::binary())
                .args(["-v", "error", "-f", "lavfi", "-i", source, "-frames:v", "1"])
                .arg(dir.path().join(name))
                .status()
                .unwrap();
            assert!(made.success(), "{name}");
        };
        make("sine=duration=1", "track.flac");
        make("color=c=red:s=64x64", "back.jpg");
        make("color=c=blue:s=64x64", "cover.jpg");

        let outcome = ensure_in_folder(dir.path(), None, false);

        assert_eq!(outcome.embedded, 1);
        assert_eq!(
            crate::library::artwork::embedded_cover_bytes(&dir.path().join("track.flac")),
            std::fs::read(dir.path().join(COVER_FILE)).ok()
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_chosen_cover_that_cannot_be_used_is_not_swapped_for_another() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("track.aiff"), b"audio").unwrap();
        std::fs::write(dir.path().join("peer.jpg"), b"peer art").unwrap();
        let allow = |mode| {
            std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(mode)).unwrap();
        };
        allow(0o555);
        let outcome = ensure_in_folder(dir.path(), Some(b"discogs art"), true);
        allow(0o755);
        assert_eq!((outcome.written, outcome.failed), (0, 1));
        assert!(!dir.path().join(COVER_FILE).exists());
    }

    #[test]
    fn forced_discogs_beats_a_stray_download_image() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("track.aiff"), b"audio").unwrap();
        std::fs::write(dir.path().join("peer-folder.jpg"), b"wrong art").unwrap();
        let outcome = ensure_in_folder(dir.path(), Some(b"discogs art"), true);
        assert_eq!(outcome.written, 1);
        assert_eq!(
            std::fs::read(dir.path().join(COVER_FILE)).unwrap(),
            b"discogs art"
        );
    }

    #[test]
    fn a_stray_download_image_wins_on_the_default_pass() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("track.aiff"), b"audio").unwrap();
        std::fs::write(dir.path().join("peer-folder.jpg"), b"peer art").unwrap();
        let outcome = ensure_in_folder(dir.path(), Some(b"discogs art"), false);
        assert_eq!(outcome.written, 1);
        assert_eq!(
            std::fs::read(dir.path().join(COVER_FILE)).unwrap(),
            b"peer art"
        );
    }
}
