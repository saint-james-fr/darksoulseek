//! Changing a file already in the library: tags and covers for every container the app files, with real audio.
#![cfg(test)]
#![expect(
    clippy::disallowed_methods,
    reason = "real files and the real ffmpeg are what is under test"
)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use dss_core::library::{FileTagWriter, TagPatch, TagWriter as _, is_damaged};

/// Each container the app files, with the encoder that writes it.
const CONTAINERS: [(&str, &str); 7] = [
    ("flac", "flac"),
    ("mp3", "libmp3lame"),
    ("m4a", "aac"),
    ("wav", "pcm_s16le"),
    ("aiff", "pcm_s16be"),
    ("opus", "libopus"),
    ("ogg", "vorbis"),
];

fn song(dir: &Path, extension: &str, codec: &str) -> PathBuf {
    let path = dir.join(format!("Paper Girl.{extension}"));
    let status = Command::new("ffmpeg")
        .args(["-v", "error", "-f", "lavfi", "-i"])
        .arg("anoisesrc=duration=8:sample_rate=48000:seed=7")
        .args(["-ac", "2", "-c:a", codec, "-strict", "-2"])
        .arg(&path)
        .status()
        .expect("ffmpeg runs");
    assert!(status.success(), "generated the {extension}");
    path
}

/// The samples the file plays, as one hash.
fn samples(path: &Path) -> String {
    let output = Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(path)
        .args(["-map", "0:a", "-f", "md5", "-"])
        .output()
        .expect("ffmpeg runs");
    assert!(output.stderr.is_empty(), "{path:?} decodes cleanly");
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

fn title(path: &Path) -> String {
    let output = Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(path)
        .args(["-map_metadata", "0:s:a:0", "-map_metadata:g", "0:g"])
        .args(["-f", "ffmetadata", "-"])
        .output()
        .expect("ffmpeg runs");
    let text = String::from_utf8_lossy(&output.stdout).to_lowercase();
    text.lines()
        .find_map(|line| line.strip_prefix("title=").map(str::to_owned))
        .unwrap_or_default()
}

/// A long title, so the new tags do not fit in the old padding and the audio has to move inside the file.
fn patch() -> TagPatch {
    TagPatch {
        title: Some("Paper Girl ".repeat(900).trim().to_owned()),
        artist: Some("Broadcast".into()),
        ..TagPatch::default()
    }
}

/// The write used to happen inside the real file. A process killed meanwhile left a FLAC damaged in the middle and a
/// WAV or an M4A cut short, under the final name.
#[test]
fn tagging_never_writes_into_the_file_under_its_real_name() {
    for (extension, codec) in CONTAINERS {
        let dir = tempfile::tempdir().expect("a temp dir");
        let path = song(dir.path(), extension, codec);
        let (bytes, played) = (fs::read(&path).expect("read"), samples(&path));
        // A second name for the same bytes on disk: whatever writes into the file itself shows here.
        let witness = dir.path().join("witness");
        fs::hard_link(&path, &witness).expect("the link");

        FileTagWriter
            .apply(&path, &patch())
            .unwrap_or_else(|error| panic!("{extension}: {error}"));

        assert_eq!(
            fs::read(&witness).expect("read"),
            bytes,
            "{extension}: the original's own bytes were written"
        );
        assert_eq!(samples(&path), played, "{extension}: the audio changed");
        assert!(
            title(&path).starts_with("paper girl"),
            "{extension}: tagged"
        );
        assert_eq!(
            fs::read_dir(dir.path()).expect("the folder").count(),
            2,
            "{extension}: a scratch file was left"
        );
    }
}

#[test]
fn a_file_cut_short_or_damaged_in_the_middle_is_noticed() {
    for (extension, codec) in CONTAINERS {
        let dir = tempfile::tempdir().expect("a temp dir");
        let path = song(dir.path(), extension, codec);
        assert_eq!(is_damaged(&path), Some(false), "{extension}: whole");
        let bytes = fs::read(&path).expect("read");

        fs::write(&path, &bytes[..bytes.len() / 3]).expect("cut");
        // An Ogg page says how far it plays, so a cut one is a shorter song rather than a damaged file.
        if codec != "libopus" && extension != "ogg" {
            assert_eq!(is_damaged(&path), Some(true), "{extension}: cut short");
        }

        // Raw samples have no checksum: a WAV or AIFF overwritten in the middle still plays, as noise.
        if !matches!(extension, "wav" | "aiff") {
            let mut damaged = bytes;
            let middle = damaged.len() / 2;
            for byte in &mut damaged[middle..middle + 3000] {
                *byte = !*byte;
            }
            fs::write(&path, damaged).expect("damage");
            assert_eq!(is_damaged(&path), Some(true), "{extension}: middle");
        }
    }
    assert_eq!(is_damaged(Path::new("/nowhere/a.flac")), None);
}
