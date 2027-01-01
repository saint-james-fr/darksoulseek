//! Whether an audio file still holds all of its audio. A header says what a file should hold; only its packets say
//! what is there, so both checks read the whole file through ffmpeg.

use std::ffi::OsStr;
use std::io::{Read as _, Write as _};
use std::path::Path;
use std::process::{Command, Output, Stdio};

use lofty::config::ParseOptions;
use lofty::file::AudioFile as _;
use lofty::flac::FlacFile;

use super::ffmpeg;
use super::probe::read_audio;

/// A fingerprint of the audio packets, whatever the container and its tags say around them. Two files with one digest
/// play the same samples. `None` when ffmpeg is absent or finds no audio.
#[expect(
    clippy::disallowed_methods,
    reason = "ffmpeg is the only reader of every container the app files"
)]
pub(super) fn audio_digest(path: &Path) -> Option<String> {
    let mp3 = path
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("mp3"))
        .then(|| std::fs::read(path).ok())
        .flatten();
    // ffmpeg takes an old tag behind the last frame for audio, and a tag write may drop it.
    let music = mp3
        .as_deref()
        .and_then(|bytes| bytes.get(..mp3_end(bytes)?));
    let output = if let Some(music) = music {
        decode("pipe:0".as_ref(), music, "copy")?
    } else {
        Command::new(ffmpeg::binary())
            .args(["-v", "error", "-nostdin", "-i"])
            .arg(path)
            .args(["-map", "0:a", "-c", "copy", "-f", "md5", "-"])
            .output()
            .ok()?
    };
    let said = String::from_utf8(output.stdout).ok()?;
    let digest = said.lines().find(|line| line.starts_with("MD5="))?;
    output.status.success().then(|| digest.trim().to_owned())
}

/// Whether the file is damaged: ffmpeg stops or complains while it decodes the audio, or decodes clearly less of it
/// than the header announces, or something else than the encoder of a FLAC signed. `None` when that cannot be told, because ffmpeg is absent or there is no such file.
///
/// A PCM file overwritten in the middle passes: raw samples carry no checksum. Its missing tail does not. An MP3 with
/// something behind its last frame passes too: players skip it, and many shared files carry an old tag or rubbish there.
#[must_use]
pub fn is_damaged(path: &Path) -> Option<bool> {
    let len = std::fs::metadata(path)
        .ok()
        .filter(std::fs::Metadata::is_file)?
        .len();
    if declared_len(path).is_some_and(|declared| declared > len) {
        return Some(true);
    }
    let complains =
        |output: &Output| !output.status.success() || !output.stderr.trim_ascii().is_empty();
    let signed = flac_signature(path);
    let samples = signed.as_ref().map_or("pcm_s16le", |(codec, _)| codec);
    let mut output = decode(path.as_os_str(), &[], samples)?;
    if complains(&output)
        && let Ok(bytes) = std::fs::read(path)
        && let Some(end) = mp3_end(&bytes)
    {
        output = decode("pipe:0".as_ref(), &bytes[..end], samples)?;
    }
    if complains(&output) {
        return Some(true);
    }
    let said = String::from_utf8_lossy(&output.stdout);
    let played = said.lines().find_map(|line| line.strip_prefix("MD5="));
    if let (Some((_, signature)), Some(played)) = (&signed, played)
        && signature != played.trim()
    {
        return Some(true);
    }
    let decoded = said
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

/// What a FLAC says its samples hash to, and the raw format that hash is made of. ffmpeg 6 decodes a damaged
/// frame to noise without a word, so there this is the only mark of it. `None` when the encoder left it empty, or for
/// a bit depth that ffmpeg does not give back as it was.
fn flac_signature(path: &Path) -> Option<(&'static str, String)> {
    let mut file = std::fs::File::open(path).ok()?;
    let options = ParseOptions::new().read_tags(false).read_cover_art(false);
    let flac = FlacFile::read_from(&mut file, options).ok()?;
    let codec = match flac.properties().bit_depth() {
        16 => "pcm_s16le",
        24 => "pcm_s24le",
        32 => "pcm_s32le",
        _ => return None,
    };
    let signature = flac.properties().signature();
    (signature != 0).then(|| (codec, format!("{signature:032x}")))
}

/// Decodes `input` to the hash of its samples, and tells ffmpeg to stop at the first fault. `bytes` are what `pipe:0`
/// reads.
#[expect(
    clippy::disallowed_methods,
    reason = "ffmpeg is the only decoder of every container the app files"
)]
fn decode(input: &OsStr, bytes: &[u8], samples: &str) -> Option<Output> {
    let mut child = Command::new(ffmpeg::binary())
        .args(["-v", "error", "-nostats", "-xerror"])
        .args(["-err_detect", "crccheck", "-progress", "pipe:1", "-i"])
        .arg(input)
        .args(["-map", "0:a", "-c:a", samples, "-f", "md5", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .ok()?;
    let mut stdin = child.stdin.take()?;
    std::thread::scope(|scope| {
        // It stops reading when it stops decoding, and says so itself.
        scope.spawn(move || drop(stdin.write_all(bytes)));
        child.wait_with_output().ok()
    })
}

/// Where the last frame of an MP3 ends, when something that is no audio follows it. `None` when nothing does, when
/// there is more audio behind (a hole in the middle), or when this is no MP3.
fn mp3_end(bytes: &[u8]) -> Option<usize> {
    let chained = |at: usize| {
        let next = at + mp3_frame_len(bytes.get(at..)?)?;
        mp3_frame_len(bytes.get(next..)?).map(|_| next)
    };
    // Past the tag in front, so that its pictures are not taken for frames.
    let tag = match bytes {
        [b'I', b'D', b'3', _, _, _, a, b, c, d, ..] => {
            10 + [a, b, c, d]
                .into_iter()
                .fold(0, |size, part| (size << 7) | usize::from(part & 0x7F))
        }
        _ => 0,
    };
    let mut at = (tag..bytes.len()).find(|at| chained(*at).is_some())?;
    while let Some(len) = bytes.get(at..).and_then(mp3_frame_len) {
        at += len;
    }
    let more_audio = (at..bytes.len()).any(|at| chained(at).is_some());
    (at < bytes.len() && !more_audio).then_some(at)
}

/// The length of the MPEG layer III frame `bytes` start with.
fn mp3_frame_len(bytes: &[u8]) -> Option<usize> {
    const FULL: [usize; 14] = [
        32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320,
    ];
    const HALF: [usize; 14] = [8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160];
    let [0xFF, second, third, _, ..] = *bytes else {
        return None;
    };
    // Sync, then layer III.
    if second & 0b1110_0110 != 0b1110_0010 {
        return None;
    }
    let (kbps, rate_shift, samples_per_bit) = match (second >> 3) & 0b11 {
        0b11 => (FULL, 0, 144),
        0b10 => (HALF, 1, 72),
        0b00 => (HALF, 2, 72),
        _ => return None,
    };
    let kbps = kbps.get(usize::from(third >> 4).checked_sub(1)?)?;
    let rate = [44_100, 48_000, 32_000].get(usize::from((third >> 2) & 0b11))? >> rate_shift;
    Some(samples_per_bit * kbps * 1000 / rate + usize::from((third >> 1) & 1))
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

#[cfg(test)]
mod tests {
    #![expect(
        clippy::disallowed_methods,
        reason = "the test writes real files, because reading what is in them is what is under test"
    )]

    use std::fs;

    use super::*;

    fn mp3(dir: &Path, extra: &[&str]) -> Vec<u8> {
        let path = dir.join("made.mp3");
        let made = Command::new("ffmpeg")
            .args([
                "-v",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                "anoisesrc=duration=20",
            ])
            .args(["-c:a", "libmp3lame"])
            .args(extra)
            .arg(&path)
            .status()
            .expect("ffmpeg runs");
        assert!(made.success());
        fs::read(&path).expect("the song")
    }

    fn damaged(dir: &Path, bytes: &[u8]) -> bool {
        let path = dir.join("song.mp3");
        fs::write(&path, bytes).expect("the song");
        is_damaged(&path).expect("ffmpeg says")
    }

    #[test]
    fn an_mp3_digest_ignores_an_old_tag_behind_the_music_but_not_a_lost_frame() {
        let dir = tempfile::tempdir().unwrap();
        let whole = mp3(dir.path(), &[]);
        let path = dir.path().join("song.mp3");
        let digest = |bytes: &[u8]| {
            fs::write(&path, bytes).unwrap();
            audio_digest(&path).unwrap()
        };
        let tagged = [&whole[..], b"LYRICSBEGININD0000200000021LYRICS200"].concat();
        let cut = &tagged[..whole.len() - 500];

        assert_eq!(digest(&whole), digest(&tagged));
        assert_ne!(digest(&whole), digest(cut));
        assert_ne!(digest(&whole), digest(&[cut, b"LYRICS200"].concat()));
    }

    #[test]
    fn what_follows_the_last_frame_of_an_mp3_is_not_damage() {
        let dir = tempfile::tempdir().expect("a temp dir");
        let rubbish = [&[0; 700][..], b"rubbish rubbish rubbish"].concat();
        let old_tag = [&b"TAG"[..], &[b' '; 125]].concat();
        let ape = [
            &b"APETAGEX\xd0\x07\0\0\x20\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0"[..],
            &[0; 40],
        ]
        .concat();
        for extra in [&[][..], &["-write_xing", "0"], &["-ar", "22050"]] {
            let song = mp3(dir.path(), extra);
            assert!(!damaged(dir.path(), &song), "{extra:?}");
            for tail in [&rubbish, &old_tag, &ape, &b"\0".to_vec()] {
                let long = [&song[..], tail].concat();
                assert!(
                    !damaged(dir.path(), &long),
                    "{extra:?}, {} bytes",
                    tail.len()
                );
            }
        }
    }

    /// Newer versions of ffmpeg notice a damaged frame by themselves, so this damages the signature instead.
    #[test]
    fn a_flac_that_does_not_play_what_its_encoder_signed_is_damaged() {
        const SIGNATURE: std::ops::Range<usize> = 26..42;
        let dir = tempfile::tempdir().expect("a temp dir");
        for depth in [&["-sample_fmt", "s16"][..], &["-sample_fmt", "s32"]] {
            let path = dir.path().join("song.flac");
            let made = Command::new("ffmpeg")
                .args(["-v", "error", "-y", "-f", "lavfi"])
                .args(["-i", "anoisesrc=duration=2", "-ac", "2"])
                .args(depth)
                .arg(&path)
                .status()
                .expect("ffmpeg runs");
            assert!(made.success());
            assert!(flac_signature(&path).is_some(), "{depth:?}: signed");
            assert_eq!(is_damaged(&path), Some(false), "{depth:?}: whole");

            let mut bytes = fs::read(&path).expect("the song");
            bytes[SIGNATURE.start] ^= 1;
            fs::write(&path, &bytes).expect("the song");
            assert_eq!(is_damaged(&path), Some(true), "{depth:?}: other samples");

            bytes[SIGNATURE].fill(0);
            fs::write(&path, &bytes).expect("the song");
            assert_eq!(is_damaged(&path), Some(false), "{depth:?}: never signed");
        }
    }

    #[test]
    fn an_mp3_that_stops_early_or_has_a_hole_is_damaged() {
        let dir = tempfile::tempdir().expect("a temp dir");
        let song = mp3(dir.path(), &[]);
        let half = song.len() / 2;

        assert!(damaged(dir.path(), &song[..half]), "half of it");
        let and_rubbish = [&song[..half], &b"rubbish"[..]].concat();
        assert!(damaged(dir.path(), &and_rubbish), "half of it, and rubbish");
        let zeros = [&song[..half], &vec![0; half][..]].concat();
        assert!(
            damaged(dir.path(), &zeros),
            "half of it, the rest never written"
        );
        let mut hole = song;
        hole[half..half + 4000].fill(0);
        assert!(damaged(dir.path(), &hole), "a hole in the middle");
    }
}
