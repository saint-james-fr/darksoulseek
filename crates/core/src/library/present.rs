//! Finding the file of a track the store calls missing among the files its folder holds.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use domain::ReleaseId;

use super::report::MissingButPresent;
use super::tools::position_in_front;
use super::track_title::{file_key, file_key_of_title, names_the_same};

/// Finds the missing tracks whose files the folder holds, among the files no track is filed on.
///
/// A release with missing tracks is not evidence of anything: most are simply not downloaded. A file stands for a
/// track when its number is the track's, on the same side when both name one, **and** its name says the title: the
/// number alone made one `A1 Intro.flac` stand for A1 and B1. Each file is used once, for the title it fits best.
#[must_use]
pub fn missing_but_present(
    release: ReleaseId,
    folder: &Path,
    tracks: &[(String, String)],
    untracked: &[String],
) -> Vec<MissingButPresent> {
    let mut found: Vec<Option<&String>> = vec![None; tracks.len()];
    let mut used: HashSet<&String> = HashSet::new();
    // Exact titles first, so "Blue (Dub)" is not given away to the missing "Blue".
    for exact in [true, false] {
        for ((position, title), slot) in tracks.iter().zip(&mut found) {
            if slot.is_some() {
                continue;
            }
            let wanted = file_key_of_title(title);
            *slot = untracked.iter().find(|name| {
                let key = file_key(name);
                let titled = if exact {
                    key == wanted && !key.is_empty()
                } else {
                    names_the_same(&key, &wanted)
                };
                titled && !used.contains(name) && same_place(position, title, name)
            });
            used.extend(*slot);
        }
    }
    tracks
        .iter()
        .zip(found)
        .filter_map(|((position, title), file)| {
            let file = file?;
            Some(MissingButPresent {
                release,
                position: position.clone(),
                title: title.clone(),
                file: file.clone(),
                path: folder.join(file),
            })
        })
        .collect()
}

/// The names of `files`, as the match reads them.
pub(super) fn file_names(files: &[PathBuf]) -> Vec<String> {
    files
        .iter()
        .filter_map(|path| path.file_name())
        .map(|name| name.to_string_lossy().into_owned())
        .collect()
}

/// Whether two Discogs positions can be one place on a record: "A1" and "1" can, "A1" and "B1" or "1" and "2" cannot.
/// A side of its own ("A", "B") has no number to compare, so only the same side is.
pub(super) fn may_be_one_place(left: &str, right: &str) -> bool {
    let (left, right) = (left.trim(), right.trim());
    let (left_numbers, right_numbers) = (numbers(left), numbers(right));
    left.is_empty()
        || right.is_empty()
        || left.eq_ignore_ascii_case(right)
        || (!left_numbers.is_empty()
            && !right_numbers.is_empty()
            && agree(&left_numbers, &right_numbers))
}

/// Whether the number in front of a file name is this track's. One of them may leave out the disc or the side.
fn same_place(position: &str, title: &str, file: &str) -> bool {
    let place = numbers(position);
    let mut named = position_in_front(file);
    if place.is_empty() || named.is_empty() {
        return false;
    }
    if agree(&place, &named) {
        return true;
    }
    // "01 - 7 Ways": the last number is the start of the title.
    title.starts_with(|c: char| c.is_ascii_digit()) && {
        named.pop();
        !named.is_empty() && agree(&place, &named)
    }
}

fn agree(place: &[String], named: &[String]) -> bool {
    place
        .iter()
        .rev()
        .zip(named.iter().rev())
        .all(|(left, right)| {
            let (left_side, left_number) = split_side(left);
            let (right_side, right_number) = split_side(right);
            left_number == right_number
                && (left_side.is_empty() || right_side.is_empty() || left_side == right_side)
        })
}

/// "a1" is side "a", number "1".
fn split_side(part: &str) -> (&str, &str) {
    part.split_at(
        part.len()
            - part
                .trim_start_matches(|c: char| c.is_ascii_alphabetic())
                .len(),
    )
}

/// The numbers of a Discogs position, each with the side in front of it: "A1" is `["a1"]`, "1-06" is `["1", "6"]`,
/// "CD2-3" is `["2", "3"]`. A side of its own ("A", "B") has none.
fn numbers(position: &str) -> Vec<String> {
    let lower = position.to_ascii_lowercase();
    let mut out = Vec::new();
    let mut rest = lower.as_str();
    while let Some(at) = rest.find(|c: char| c.is_ascii_digit()) {
        let letters = &rest[..at];
        let digits = &rest[at..];
        let end = digits
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(digits.len());
        let side = match letters.as_bytes() {
            [side] if side.is_ascii_alphabetic() => letters,
            _ => "",
        };
        out.push(format!("{side}{}", digits[..end].trim_start_matches('0')));
        rest = &digits[end..];
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The positions found, each with its file.
    fn found(tracks: &[(&str, &str)], files: &[&str]) -> Vec<(String, String)> {
        let tracks: Vec<_> = tracks
            .iter()
            .map(|(position, title)| ((*position).to_owned(), (*title).to_owned()))
            .collect();
        let files: Vec<_> = files.iter().map(|file| (*file).to_owned()).collect();
        missing_but_present(ReleaseId(1), Path::new("/lib/A"), &tracks, &files)
            .into_iter()
            .map(|entry| (entry.position, entry.file))
            .collect()
    }

    fn pairs(expected: &[(&str, &str)]) -> Vec<(String, String)> {
        expected
            .iter()
            .map(|(position, file)| ((*position).to_owned(), (*file).to_owned()))
            .collect()
    }

    #[test]
    fn one_file_never_stands_for_two_tracks() {
        assert_eq!(
            found(&[("A1", "Intro"), ("B1", "Outro")], &["A1 Intro.flac"]),
            pairs(&[("A1", "A1 Intro.flac")])
        );
        // One title on both sides: the side decides, and without it only the first can be told.
        let twice = [("A1", "Blue"), ("B1", "Blue")];
        assert_eq!(
            found(&twice, &["B1 Blue.flac", "A1 Blue.flac"]),
            pairs(&[("A1", "A1 Blue.flac"), ("B1", "B1 Blue.flac")])
        );
        assert_eq!(found(&twice, &["01 Blue.flac"]).len(), 1);
    }

    #[test]
    fn the_name_must_say_the_title() {
        assert_eq!(found(&[("A1", "Intro")], &["A1 Outro.flac"]), pairs(&[]));
        assert_eq!(found(&[("1", "Intro")], &["01.flac"]), pairs(&[]));
        assert_eq!(
            found(
                &[("2", "Blue"), ("3", "Paper Girl")],
                &["02 - Broadcast - Blue.flac", "03_paper_girl.mp3"]
            ),
            pairs(&[
                ("2", "02 - Broadcast - Blue.flac"),
                ("3", "03_paper_girl.mp3")
            ])
        );
        // The better title wins the file, whatever the order of the tracklist.
        assert_eq!(
            found(
                &[("1", "Blue (Dub)"), ("A1", "Blue")],
                &["01 Blue.flac", "01 Blue (Dub).flac"]
            ),
            pairs(&[("1", "01 Blue (Dub).flac"), ("A1", "01 Blue.flac")])
        );
    }

    #[test]
    fn two_sides_or_two_numbers_are_two_places() {
        for (left, right) in [
            ("A1", "1"),
            ("a1", "A1"),
            ("1-06", "6"),
            ("A", "a"),
            ("", "A1"),
        ] {
            assert!(may_be_one_place(left, right), "{left} / {right}");
        }
        for (left, right) in [
            ("A1", "B1"),
            ("1", "2"),
            ("1-06", "2-06"),
            ("A", "B"),
            ("A", "1"),
        ] {
            assert!(!may_be_one_place(left, right), "{left} / {right}");
        }
    }

    #[test]
    fn a_disc_number_is_compared_when_both_have_one() {
        let second = [("2-01", "Blue")];
        assert_eq!(found(&second, &["1-01 Blue.flac"]), pairs(&[]));
        assert_eq!(
            found(&second, &["2-01 Blue.flac"]),
            pairs(&[("2-01", "2-01 Blue.flac")])
        );
        assert_eq!(
            found(&second, &["01 Blue.flac"]),
            pairs(&[("2-01", "01 Blue.flac")])
        );
        assert_eq!(
            found(&[("CD2-3", "Blue")], &["2-03 Blue.flac"]),
            pairs(&[("CD2-3", "2-03 Blue.flac")])
        );
        assert_eq!(
            found(&[("1", "7 Ways")], &["01 - 7 Ways.flac"]),
            pairs(&[("1", "01 - 7 Ways.flac")])
        );
    }
}
