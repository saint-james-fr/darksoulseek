//! Port of today's `library-path.ts`: safe segments, album folders, cleaned remote names, clash suffixes.

use std::collections::HashSet;
use std::hash::BuildHasher;
use std::path::{Path, PathBuf};

use domain::ReleaseId;

use super::identity::{file_fold_key, fold_key, path_key};

/// Volumes allow 255 bytes for a name, extension and copy number included. A character of a Japanese title is three.
const MAX_SEGMENT_BYTES: usize = 200;
const CLASH_ID_MAX_BYTES: usize = 180;

/// Makes a name safe as one folder or file name on macOS, Linux, and Windows.
pub fn safe_path_segment(name: &str) -> String {
    let mut cleaned = String::with_capacity(name.len());
    for ch in name.chars() {
        if is_unsafe_path_char(ch) {
            cleaned.push(' ');
        } else {
            cleaned.push(ch);
        }
    }
    let collapsed = collapse_whitespace(&cleaned);
    let trimmed = trim_trailing_dots_and_spaces(&collapsed);
    if trimmed.is_empty() {
        return "Unknown".into();
    }
    let short = cut(&trimmed, MAX_SEGMENT_BYTES);
    if is_reserved_on_windows(&short) {
        return format!("{short}_");
    }
    short
}

/// The first `bytes` of `text`, never half a character, and never ending where Windows would trim the name.
fn cut(text: &str, bytes: usize) -> String {
    trim_trailing_dots_and_spaces(&text[..text.floor_char_boundary(bytes)])
}

/// Names Windows gives to devices, whatever their case or extension.
fn is_reserved_on_windows(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name).trim_end();
    let upper = stem.to_ascii_uppercase();
    matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (upper.len() == 4
            && (upper.starts_with("COM") || upper.starts_with("LPT"))
            && upper.ends_with(|c: char| c.is_ascii_digit() && c != '0'))
}

const fn is_unsafe_path_char(ch: char) -> bool {
    matches!(ch, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || (ch as u32) <= 0x1F
}

fn collapse_whitespace(text: &str) -> String {
    let mut out = String::new();
    let mut space_pending = false;
    for ch in text.chars() {
        if ch.is_whitespace() {
            space_pending = true;
        } else {
            if space_pending && !out.is_empty() {
                out.push(' ');
            }
            space_pending = false;
            out.push(ch);
        }
    }
    out
}

fn trim_trailing_dots_and_spaces(text: &str) -> String {
    text.trim_end_matches([' ', '.']).to_owned()
}

/// Flat layout: `library_dir/Artist - Title`, with `[release_id]` only when another release owns the name.
pub fn pick_album_folder<S: BuildHasher>(
    library_dir: &Path,
    artist: &str,
    title: &str,
    release_id: ReleaseId,
    own_folder: Option<&Path>,
    claimed_by_others: &HashSet<PathBuf, S>,
) -> PathBuf {
    if let Some(own) = own_folder {
        return own.to_path_buf();
    }
    let base = safe_path_segment(&format!("{artist} - {title}"));
    let plain = library_dir.join(&base);
    // Two spellings that a case-insensitive or an accent-folding volume would open as one folder clash too.
    let key = fold_key(&base);
    let claimed = claimed_by_others.contains(&plain)
        || claimed_by_others.iter().any(|path| {
            file_fold_key(path) == key
                && path
                    .parent()
                    .is_some_and(|parent| path_key(parent) == path_key(library_dir))
        });
    if !claimed {
        return plain;
    }
    let suffix = release_id.0.to_string();
    let trimmed = cut(&base, CLASH_ID_MAX_BYTES);
    library_dir.join(format!("{trimmed} [{suffix}]"))
}

fn file_stem_and_extension(file_name: &str) -> (String, String) {
    match file_name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => (stem.to_owned(), format!(".{ext}")),
        _ => (file_name.to_owned(), String::new()),
    }
}

/// Peers leave site tags and copy markers in names; strip them on the way into the library.
pub fn clean_file_name(file_name: &str) -> String {
    if file_name.starts_with('.') {
        return file_name.to_owned();
    }
    let (stem, extension) = file_stem_and_extension(file_name);
    let mut cleaned = stem;
    cleaned = strip_site_tags(&cleaned);
    cleaned = strip_copy_suffix(&cleaned);
    cleaned = cleaned.replace('_', " ");
    cleaned = collapse_whitespace(&cleaned);
    cleaned = cleaned
        .trim_start_matches([' ', '_'])
        .trim_end_matches([' ', '_'])
        .to_owned();
    if cleaned.is_empty() {
        file_name.to_owned()
    } else {
        format!("{cleaned}{extension}")
    }
}

fn strip_site_tags(text: &str) -> String {
    let mut result = text.to_owned();
    loop {
        let lower = result.to_ascii_lowercase();
        let Some(idx) = lower.find("www.") else {
            break;
        };
        let mut start = idx;
        while start > 0 && matches!(result.as_bytes()[start - 1], b' ' | b'.' | b'_' | b'-') {
            start -= 1;
        }
        let mut end = idx + 4;
        let bytes = result.as_bytes();
        while end < bytes.len() && bytes[end] != b' ' && bytes[end] != b'\\' && bytes[end] != b'/' {
            end += 1;
        }
        result.replace_range(start..end, "");
    }
    result
}

fn strip_copy_suffix(text: &str) -> String {
    let trimmed = text.trim_end();
    if let Some(open) = trimmed.rfind(" (") {
        let suffix = &trimmed[open + 2..];
        if suffix.ends_with(')')
            && suffix[..suffix.len() - 1]
                .chars()
                .all(|ch| ch.is_ascii_digit())
        {
            return trimmed[..open].to_owned();
        }
    }
    trimmed.to_owned()
}

/// P10: `Title.ext` from the Discogs track title, extension from the remote file.
pub fn library_track_file_name(track_title: &str, remote_path: &str) -> String {
    let base = remote_path
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or(remote_path);
    let extension = Path::new(base)
        .extension()
        .and_then(|ext| ext.to_str())
        .filter(|ext| !ext.is_empty())
        .map(|ext| format!(".{ext}"))
        .unwrap_or_default();
    format!("{}{extension}", safe_path_segment(track_title))
}

/// Adds ` (2)`, ` (3)`, … before the extension when `exists` says the name is taken.
pub fn unique_file_name(folder: &Path, file_name: &str, exists: impl Fn(&Path) -> bool) -> PathBuf {
    let (stem, extension) = file_stem_and_extension(file_name);
    let mut candidate = folder.join(file_name);
    let mut counter = 2_u32;
    while exists(&candidate) {
        candidate = folder.join(format!("{stem} ({counter}){extension}"));
        counter += 1;
    }
    candidate
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safe_segment_matches_legacy_cases() {
        assert_eq!(
            safe_path_segment("AC/DC: Back in Black?"),
            "AC DC Back in Black"
        );
        assert_eq!(safe_path_segment("  Title.  "), "Title");
        assert_eq!(safe_path_segment("..."), "Unknown");
    }

    #[test]
    fn a_long_title_fits_a_volume_in_any_script() {
        for title in [
            "a".repeat(400),
            "\u{6771}".repeat(400),
            "\u{1f3b5}".repeat(400),
        ] {
            let name = library_track_file_name(&title, "x.flac");
            assert!(name.len() <= 205, "{} bytes", name.len());
            assert!(name.len() > 190, "it is cut no shorter than needed");
        }
        // The cut never leaves a name Windows would trim into another one.
        let dotted = format!("{}. more", "a".repeat(199));
        assert_eq!(safe_path_segment(&dotted), "a".repeat(199));
    }

    #[test]
    fn a_device_name_is_never_a_file_name() {
        for title in ["CON", "nul", "Aux", "com1", "LPT9", "Con.fusion"] {
            assert_eq!(safe_path_segment(title), format!("{title}_"));
        }
        for title in ["Conga", "COM10", "COM0", "Null", "Lpt"] {
            assert_eq!(safe_path_segment(title), title);
        }
    }
}
