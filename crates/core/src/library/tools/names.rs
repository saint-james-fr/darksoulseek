use std::path::Path;

use super::FiledTrack;
use crate::library::clean_file_name;
use crate::library::present::may_be_one_place;
use crate::library::target::tagged_position;

/// Words that say which version a file is, or what kind of track, but not which song. Two different songs of one EP
/// both end in "(Original Mix)", so sharing only these proves nothing.
const NOT_A_TITLE: &[&str] = &[
    "a",
    "an",
    "and",
    "the",
    "of",
    "in",
    "original",
    "mix",
    "mixes",
    "remix",
    "remixed",
    "rmx",
    "radio",
    "edit",
    "edited",
    "version",
    "extended",
    "club",
    "dub",
    "instrumental",
    "vocal",
    "acapella",
    "acappella",
    "live",
    "demo",
    "remaster",
    "remastered",
    "mono",
    "stereo",
    "album",
    "single",
    "bonus",
    "track",
    "part",
    "pt",
    "intro",
    "outro",
    "interlude",
    "skit",
    "untitled",
];

/// Whether two file names name the same track, ignoring the container's decorations.
///
/// This is the gate that stops a duration coincidence from deleting audio: two different songs on an album routinely
/// run the same length, and on this library 21 of 124 duration-only pairs were different tracks. The comparison drops
/// the extension, the track number, a peer's site tag and a copy marker, then the whole titles must agree. One name
/// may carry a performer credit in front that the other leaves out ("06 - george & glen miller - easing" beside
/// "1-06 Easing"): then a dash separates it, and what follows must be the whole other title, with at least one word
/// that belongs to a song rather than to a version.
#[must_use]
pub fn same_track_name(left: &Path, right: &Path) -> bool {
    let (left, right) = (Name::of(left), Name::of(right));
    let (left_words, right_words) = (words(&left.title), words(&right.title));
    if left_words.is_empty() || right_words.is_empty() || left.numbered_apart(&right) {
        return false;
    }
    left_words == right_words
        || left.ends_with_title(&right_words)
        || right.ends_with_title(&left_words)
}

/// Whether two filed tracks of one release are two places on the record. A record can hold two songs of one title
/// ("Untitled" on A1 and B1), so a title that stands in two places never proves a copy, whichever of them is asked.
pub(super) fn are_two_tracks(left: &FiledTrack, right: &FiledTrack) -> bool {
    !may_be_one_place(&left.position, &right.position)
        || title_stands_twice(left)
        || title_stands_twice(right)
}

fn title_stands_twice(track: &FiledTrack) -> bool {
    let places: Vec<&String> = track
        .same_title_at
        .iter()
        .chain([&track.position])
        .collect();
    places
        .iter()
        .any(|one| places.iter().any(|other| !may_be_one_place(one, other)))
}

/// Whether a file nobody is filed on says it is another track of the release than `kept`, or could be. The number in
/// front of its name says so, or the one in its tags.
pub(super) fn is_another_track(file: &Path, kept: &FiledTrack) -> bool {
    let in_front = Name::of(file).position.join("-");
    let position = if in_front.is_empty() {
        let tagged = tagged_position(file).unwrap_or_default();
        tagged
            .split('/')
            .next()
            .unwrap_or_default()
            .trim()
            .to_owned()
    } else {
        in_front
    };
    if title_stands_twice(kept) {
        // It must name this place, and this place alone.
        let others: Vec<&String> = kept
            .same_title_at
            .iter()
            .filter(|other| !may_be_one_place(other, &kept.position))
            .collect();
        return position.is_empty()
            || others.is_empty()
            || !may_be_one_place(&position, &kept.position)
            || others
                .iter()
                .any(|other| may_be_one_place(&position, other));
    }
    // A digital file counts "5" what the vinyl calls "B1", so only two numbers of one kind can disagree.
    let vinyl = |position: &str| position.starts_with(|c: char| c.is_ascii_alphabetic());
    vinyl(&position) == vinyl(&kept.position) && !may_be_one_place(&position, &kept.position)
}

struct Name {
    /// The numbers in front: `["1", "6"]` for "1-06", `["6"]` for "06", `["a1"]` for "A1".
    position: Vec<String>,
    title: String,
    /// "01-artist-title" spells its spaces with underscores, so its single dashes separate.
    dashes_separate: bool,
}

impl Name {
    fn of(path: &Path) -> Self {
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let cleaned = clean_file_name(&name);
        let stem = cleaned
            .rsplit_once('.')
            .map_or(cleaned.as_str(), |(stem, _)| stem);
        let (position, title) = split_position(stem);
        Self {
            position,
            title: title.to_owned(),
            dashes_separate: name.contains('_') && !name.contains(' '),
        }
    }

    /// Both carry a number of the same kind and they differ: two tracks of one title.
    fn numbered_apart(&self, other: &Self) -> bool {
        let vinyl = |position: &str| position.starts_with(|c: char| c.is_ascii_alphabetic());
        // Only one of them may say its disc.
        self.position
            .iter()
            .rev()
            .zip(other.position.iter().rev())
            .any(|(left, right)| vinyl(left) == vinyl(right) && left != right)
    }

    /// Whether the name is a credit, a dash, then exactly `title`.
    fn ends_with_title(&self, title: &[String]) -> bool {
        let letters: usize = title
            .iter()
            .filter(|word| !NOT_A_TITLE.contains(&word.as_str()))
            .map(|word| word.chars().count())
            .sum();
        letters >= 4
            && self.title.char_indices().any(|(at, dash)| {
                let after = &self.title[at + dash.len_utf8()..];
                let before = &self.title[..at];
                matches!(dash, '-' | '\u{2013}' | '\u{2014}')
                    && (self.dashes_separate
                        || (before.ends_with(' ') && after.starts_with(' '))
                        || before.ends_with(dash))
                    && words(after) == title
            })
    }
}

/// Positions come in several shapes (`01`, `1-06`, `1 01 -`, `A1`), so numbers and separators come off repeatedly:
/// `1-06 Easing` and `06 Easing` are one track.
fn split_position(name: &str) -> (Vec<String>, &str) {
    const SEPARATORS: [char; 6] = [' ', '-', '.', '_', ')', '\u{2013}'];
    let mut position = Vec::new();
    let mut title = name;
    loop {
        let side = title.starts_with(|c: char| c.is_ascii_alphabetic());
        let digits = &title[usize::from(side)..];
        let rest = digits.trim_start_matches(|c: char| c.is_ascii_digit());
        let count = digits.len() - rest.len();
        // A side letter needs its number and a separator ("A1 Title"), and stands only at the start.
        if count == 0
            || (side && (!position.is_empty() || count > 2 || !rest.starts_with(SEPARATORS)))
        {
            break;
        }
        let number = digits[..count].trim_start_matches('0');
        position.push(if side {
            format!("{}{number}", title[..1].to_ascii_lowercase())
        } else {
            number.to_owned()
        });
        title = rest.trim_start_matches(SEPARATORS);
    }
    (position, title)
}

/// The numbers in front of a file name: `["1", "6"]` for "1-06 Easing.flac", `["a1"]` for "A1 Easing.flac".
pub(in crate::library) fn position_in_front(file: &str) -> Vec<String> {
    Name::of(Path::new(file)).position
}

fn words(title: &str) -> Vec<String> {
    title
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(domain::search::fold)
        // A peer appends a download hash to its names (`...-hold that groove-5586de32`); it is not a word of the
        // title, and it sits last, which is exactly where the trailing compare looks.
        .filter(|word| !is_hash_token(word))
        .collect()
}

/// A long run of letters and digits with no meaning as a title word: a download id, not a name.
fn is_hash_token(word: &str) -> bool {
    word.len() >= 8
        && word.chars().any(|c| c.is_ascii_digit())
        && word.chars().any(|c| c.is_ascii_alphabetic())
}
