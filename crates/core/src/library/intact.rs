//! Whether an audio file still holds all of its audio. A header says what a file should hold; only its packets say
//! what is there, so both checks read the whole file through ffmpeg.

use std::io::Read as _;
use std::path::Path;
use std::process::Command;

use super::ffmpeg;
use super::probe::read_audio;

/// A fingerprint of the audio packets, whatever the container and its tags say around them. Two files with one digest
/// play the same samples. `None` when ffmpeg is absent or finds no audio.
#[expect(
    clippy::disallowed_methods,
    reason = "ffmpeg is the only reader of every container the app files"
)]
pub(super) fn audio_digest(path: &Path) -> Option<String> {
    let output = Command::new(ffmpeg::binary())
        .args(["-v", "error", "-nostdin", "-i"])
        .arg(path)
        .args(["-map", "0:a", "-c", "copy", "-f", "md5", "-"])
        .output()
        .ok()?;
    let digest = String::from_utf8(output.stdout).ok()?;
    let digest = digest.trim();
    (output.status.success() && digest.starts_with("MD5=")).then(|| digest.to_owned())
}

/// Whether the file is damaged: ffmpeg stops or complains while it decodes the audio, or decodes clearly less of it
/// than the header announces. `None` when that cannot be told, because ffmpeg is absent or there is no such file.
///
/// A PCM file overwritten in the middle passes: raw samples carry no checksum. Its missing tail does not.
#[expect(
    clippy::disallowed_methods,
    reason = "ffmpeg is the only decoder of every container the app files"
)]
#[must_use]
pub fn is_damaged(path: &Path) -> Option<bool> {
    let len = std::fs::metadata(path)
        .ok()
        .filter(std::fs::Metadata::is_file)?
        .len();
    if declared_len(path).is_some_and(|declared| declared > len) {
        return Some(true);
    }
    let output = Command::new(ffmpeg::binary())
        .args(["-v", "error", "-nostdin", "-nostats", "-xerror"])
        .args(["-err_detect", "crccheck", "-progress", "pipe:1", "-i"])
        .arg(path)
        .args(["-map", "0:a", "-f", "null", "-"])
        .output()
        .ok()?;
    if !output.status.success() || !output.stderr.trim_ascii().is_empty() {
        return Some(true);
    }
    let progress = String::from_utf8_lossy(&output.stdout);
    let decoded = progress
        .lines()
        .rev()
        .find_map(|line| line.strip_prefix("out_time_us="))
        .and_then(|micros| micros.trim().parse::<u64>().ok())
        .map(|micros| micros / 1_000_000);
    let announced = read_audio(path)
        .and_then(|truth| truth.duration_secs)
        .map(u64::from);
    Some(match (decoded, announced) {
        // Two seconds and one part in twenty: a header estimated from the bitrate is allowed to be a little off.
        (Some(decoded), Some(announced)) => {
            decoded + 2 < announced && decoded * 20 < announced * 19
        }
        _ => false,
    })
}

/// The length a WAV or AIFF file says it has. Its samples carry no other mark that some are missing.
fn declared_len(path: &Path) -> Option<u64> {
    let mut start = [0_u8; 8];
    std::fs::File::open(path)
        .ok()?
        .read_exact(&mut start)
        .ok()?;
    let [a, b, c, d, size @ ..] = start;
    let size = match &[a, b, c, d] {
        b"RIFF" => u32::from_le_bytes(size),
        b"FORM" => u32::from_be_bytes(size),
        _ => return None,
    };
    // All ones: a stream whose length was never filled in. The count leaves out these eight bytes, and writers
    // disagree by one about the last padding byte.
    (size != u32::MAX).then(|| u64::from(size) + 7)
}
