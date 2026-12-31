//! What a file name says about a title: whether a stored title is really a file name, and whether a proposed one is
//! backed by the name of its file.

use dss_core::library::track_title::{file_key, file_key_of_title, match_titles_by_name};

/// Whether a Discogs title is supported by a file's name: the file's key names the title, one carrying the other as
/// a whole phrase. The check a model's answer has to pass before anything is written — a proposal may only say what
/// the name already says, and a matching duration is the only other evidence.
pub(super) fn title_names_file(title: &str, file_name: &str) -> bool {
    match_titles_by_name(&[file_key_of_title(title)], &[file_key(file_name)]) == [Some(0)]
}

/// A track title is really a filename, left in the database by an import that took the name for the song.
///
/// Measured on this library: 2,294 of 19,508 titles are in this state, across 437 releases. This is **not** the
/// authority on whether a title is right — only Discogs is. It exists to decide which releases are worth a request.
///
/// The shapes are narrow on purpose, because a legitimate title can contain a hyphen ("Stay - Go", "Part 1 - Part 2")
/// and calling one a filename would send it to Discogs for no reason:
///
/// - a disc or track marker before the title: `CD01 01. Landslide - Hear My People`
/// - the release artist repeated, then a separator: `Nubian Mindz - Urban Beats (Original)`
/// - the release title repeated: `IG Culture - Likwid Biskit Presents Anthology- then & now - 03 …`
/// - a track number embedded mid-title: `black - 01 make it hard`
/// - the same number twice: `… - 03 03 Complete Worries`
pub(super) fn title_looks_like_a_filename(
    title: &str,
    release_artist: &str,
    release_title: &str,
) -> bool {
    let title = title.trim();
    if title.is_empty() {
        return false;
    }
    // A container extension is never part of a song title.
    let lower = title.to_ascii_lowercase();
    if [".mp3", ".flac", ".wav", ".aif", ".aiff", ".m4a", ".ogg"]
        .iter()
        .any(|ext| lower.ends_with(ext))
    {
        return true;
    }
    // `CD01 01. …` — a media marker, then a track number.
    if starts_with_medium_and_number(title) {
        return true;
    }
    let artist = release_artist.trim();
    if !artist.is_empty()
        && let Some(rest) = title.strip_prefix(artist)
        && (rest.starts_with(" - ") || rest.starts_with(" -") && rest.len() > 2)
    {
        return true;
    }
    let release = release_title.trim();
    if release.len() >= 8
        && let Some(pos) = title.find(release)
        && pos > 0
        && title.len() > pos + release.len() + 3
    {
        return true;
    }
    // A number that looks like a track position, surrounded by separators: `black - 01 make it hard`.
    if has_position_in_the_middle(title) {
        return true;
    }
    // The same position twice, which is what a name built from a numbered folder and a numbered file produces.
    if has_a_repeated_position(title) {
        return true;
    }
    false
}

/// `CD01 01. …`, `CD2 03 …`, `Disc 1 - 05 …`
fn starts_with_medium_and_number(title: &str) -> bool {
    let lower = title.to_ascii_lowercase();
    let after_medium = if let Some(rest) = lower.strip_prefix("cd") {
        rest
    } else if let Some(rest) = lower.strip_prefix("disc") {
        rest
    } else {
        return false;
    };
    let digits =
        after_medium.trim_start_matches(|c: char| c.is_ascii_digit() || c == ' ' || c == '_');
    !digits.is_empty()
        && digits.len() < after_medium.len()
        && digits.starts_with(|c: char| c.is_ascii_digit())
}

/// A two-digit position between separators, with words after it.
fn has_position_in_the_middle(title: &str) -> bool {
    let bytes: Vec<char> = title.chars().collect();
    let mut index = 0;
    while index + 1 < bytes.len() {
        if bytes[index].is_ascii_digit() && bytes[index + 1].is_ascii_digit() {
            let before_ok = index == 0 || matches!(bytes[index - 1], ' ' | '-' | '_' | '.');
            let after = bytes.get(index + 2).copied().unwrap_or(' ');
            let after_ok = matches!(after, ' ' | '-' | '_' | '.');
            let has_words_after = bytes[index + 2..]
                .iter()
                .filter(|c| c.is_alphabetic())
                .count()
                >= 3;
            if before_ok && after_ok && has_words_after && index > 0 {
                return true;
            }
            index += 2;
        } else {
            index += 1;
        }
    }
    false
}

/// `… - 03 03 Complete Worries`: the same number, twice, in a row.
fn has_a_repeated_position(title: &str) -> bool {
    let fields: Vec<&str> = title
        .split(|c: char| !c.is_alphanumeric())
        .filter(|f| !f.is_empty())
        .collect();
    fields.windows(2).any(|pair| {
        pair[0].len() <= 3 && pair[0] == pair[1] && pair[0].chars().all(|c| c.is_ascii_digit())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The titles the import wrote from file names. Every one of these is a real row on this library.
    #[test]
    fn a_title_that_is_really_a_filename_is_recognised() {
        let cases = [
            ("black - 01 make it hard", "2000 Black", "Make It Hard"),
            (
                "CD01 01. Landslide - Hear My People",
                "Various",
                "Out Patients 2",
            ),
            (
                "Nubian Mindz - Urban Beats (Original)",
                "Nubian Mindz",
                "Urban Beats",
            ),
            (
                "IG Culture - Likwid Biskit Presents Anthology- then & now - 03 03 Complete Worries",
                "Likwid Biskit",
                "Complete Worries / Senõr Yesterday (Sick To My Stomach)",
            ),
            ("Seiji - Silver Blossom", "Seiji", "Into The Now"),
        ];
        for (title, artist, album) in cases {
            assert!(
                title_looks_like_a_filename(title, artist, album),
                "{title:?} should be recognised as a filename"
            );
        }
    }

    /// Titles that legitimately contain a hyphen or a number. Overwriting one of these would be worse than leaving a bad
    /// title in place, so the rule has to leave them alone.
    #[test]
    fn a_real_title_is_not_mistaken_for_a_filename() {
        let cases = [
            ("Make It Hard", "2000 Black", "Make It Hard"),
            ("Stay - Go", "Someone", "Album"),
            ("Part 1 - Part 2", "Someone", "Album"),
            ("Urban Beats (Original)", "Nubian Mindz", "Urban Beats"),
            ("Give Some More", "Solution", "Fully Interlocking"),
            ("1999", "Someone", "Album"),
            ("Song For My Lady", "McCoy Tyner", "Song For My Lady"),
            ("Do What Makes You Feel Good", "Someone", "Album"),
        ];
        for (title, artist, album) in cases {
            assert!(
                !title_looks_like_a_filename(title, artist, album),
                "{title:?} is a real title and must be left alone"
            );
        }
    }

    #[test]
    fn a_proposed_title_is_backed_by_the_name_of_its_file() {
        assert!(title_names_file("Fez", "07 - Les Gammas - Fez.flac"));
        assert!(!title_names_file("One", "01 - Stone.flac"));
    }
}
