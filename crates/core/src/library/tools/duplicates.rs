use std::collections::BTreeMap;
use std::path::PathBuf;

use domain::search::{is_credited_variant, library_stem, normalize_for_match};
use domain::{FileId, ReleaseId};

use super::FiledTrack;
use super::names::are_two_tracks;
use crate::library::identity::path_key;
use crate::library::read_audio;

/// One filed copy inside a duplicate group (path is the identity — `FileId` may collide after a legacy import).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DuplicateCopy {
    pub file: FileId,
    pub position: String,
    pub path: PathBuf,
}

/// One duplicate group: files that are the same track, by the key the library uses to recognise one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Duplicates {
    /// The track and the files holding it; more than one means a copy is redundant.
    pub title: String,
    pub release: ReleaseId,
    pub copies: Vec<DuplicateCopy>,
    /// A credited variant is the weaker claim: two spellings of one title, paired only because their lengths agree.
    /// A plain copy is the same key twice, which the filing gate already calls one track.
    pub credited_variant: bool,
}

impl Duplicates {
    #[must_use]
    pub fn files(&self) -> Vec<FileId> {
        self.copies.iter().map(|copy| copy.file).collect()
    }
}

/// Files a release holds twice for one track, in two passes over the same folder.
///
/// One: `library_stem` is the key, so a position difference or a "(2)" copy counter does not hide a duplicate — the
/// same rule the filing gate uses. A record can also hold two tracks of one title, so the lengths have to agree too
/// (within [`SAME_FILE_SECS`]), the positions must be able to be one place on the record ("A1" and "1", never "A1" and
/// "B1"), and a number the title itself ends with ("Etude (2)") is never read as a counter.
///
/// Two: a folder can hold the same album twice under two naming conventions, one of which repeats the performing
/// artist in the file name ("1. The 24-Carat Black - Synopsis One…" beside "01. Synopsis One…"). The release artist
/// cannot strip that credit, so the two keys differ by exactly it and pass one never pairs them; today's
/// `cleanup.ts` handles that with `isCreditedVariant`, and its rule (a short credit prefix on the same tail) is
/// ported here. Names alone are too weak to act on, so a credited pair is only reported when the folder can prove
/// the two hold the same audio: both lengths readable and agreeing within [`SAME_PERFORMANCE_SECS`].
///
/// Nothing here deletes. A duplicate is a claim about which file to keep, and that call is the reader's.
#[must_use]
pub fn duplicates(tracks: &[FiledTrack]) -> Vec<Duplicates> {
    // A file of two tracks may hold the other one's song: it is no proof of a copy, and never the one to drop.
    let tracks: Vec<&FiledTrack> = tracks.iter().filter(|track| !track.shared).collect();
    let mut groups = exact_duplicates(&tracks);
    groups.extend(credited_duplicates(&tracks, &groups));
    groups
}

/// A different rip of one performance, not two recordings: several seconds apart at most, where two takes of a
/// track differ by far more.
const SAME_PERFORMANCE_SECS: f64 = 5.0;

/// Copies of one recording: the same rip in another format differs by the encoder's padding, no more.
const SAME_FILE_SECS: u32 = 2;

fn exact_duplicates(tracks: &[&FiledTrack]) -> Vec<Duplicates> {
    let mut by_key: BTreeMap<(ReleaseId, String, Option<String>), Vec<&FiledTrack>> =
        BTreeMap::new();
    for &track in tracks {
        by_key
            .entry((track.release, stem_of(track), closing_number(&track.title)))
            .or_default()
            .push(track);
    }
    by_key
        .into_iter()
        .flat_map(|((release, ..), group)| {
            // Path is identity: a legacy import can leave every row on `filed_file_id = 0`.
            let mut seen_paths = std::collections::HashSet::new();
            let distinct: Vec<&FiledTrack> = group
                .into_iter()
                .filter(|track| seen_paths.insert(path_key(&track.path)))
                .collect();
            same_length_groups(&distinct)
                .into_iter()
                .map(move |copies| Duplicates {
                    title: copies[0].title.clone(),
                    release,
                    copies: copies.into_iter().map(copy_of).collect(),
                    credited_variant: false,
                })
        })
        .collect()
}

/// The files of one name split by length, each group in the order it came. A file whose length cannot be read is
/// alone: nothing proves it is a copy.
fn same_length_groups<'a>(tracks: &[&'a FiledTrack]) -> Vec<Vec<&'a FiledTrack>> {
    if tracks.len() < 2 {
        return Vec::new();
    }
    let mut groups: Vec<(u32, Vec<&FiledTrack>)> = Vec::new();
    for &track in tracks {
        let Some(secs) = read_audio(&track.path).and_then(|truth| truth.duration_secs) else {
            continue;
        };
        match groups.iter_mut().find(|(first, group)| {
            first.abs_diff(secs) <= SAME_FILE_SECS
                && !group.iter().any(|other| are_two_tracks(other, track))
        }) {
            Some((_, group)) => group.push(track),
            None => groups.push((secs, vec![track])),
        }
    }
    groups
        .into_iter()
        .map(|(_, group)| group)
        .filter(|group| group.len() > 1)
        .collect()
}

fn copy_of(track: &FiledTrack) -> DuplicateCopy {
    DuplicateCopy {
        file: track.file,
        position: track.position.clone(),
        path: track.path.clone(),
    }
}

/// The number a title ends with, brackets or not.
fn closing_number(title: &str) -> Option<String> {
    let title = normalize_for_match(title);
    let last = title.rsplit(' ').next()?;
    (!last.is_empty() && last.bytes().all(|b| b.is_ascii_digit())).then(|| last.to_owned())
}

/// The second pass: one file per (release, stem) that pass one left alone, paired with another by credited title.
fn credited_duplicates(tracks: &[&FiledTrack], taken: &[Duplicates]) -> Vec<Duplicates> {
    let paired: std::collections::HashSet<PathBuf> = taken
        .iter()
        .flat_map(|group| group.copies.iter().map(|copy| copy.path.clone()))
        .collect();
    let loose: Vec<(&FiledTrack, String)> = tracks
        .iter()
        .filter(|track| !paired.contains(&track.path))
        .map(|&track| (track, stem_of(track)))
        .collect();

    let mut used = std::collections::HashSet::new();
    let mut groups = Vec::new();
    for (track, key) in &loose {
        if used.contains(&track.path) {
            continue;
        }
        let Some((other, other_key)) = loose.iter().find(|(other, other_key)| {
            other.release == track.release
                && other.path != track.path
                && !used.contains(&other.path)
                && is_credited_variant(other_key, key)
                && !are_two_tracks(track, other)
                && same_performance(track, other)
        }) else {
            continue;
        };
        used.insert(track.path.clone());
        used.insert(other.path.clone());
        // The plainer name is the one to keep, so it comes first, and it names the group.
        let (kept, extra) = if key.len() <= other_key.len() {
            (*track, *other)
        } else {
            (*other, *track)
        };
        groups.push(Duplicates {
            title: kept.title.clone(),
            release: track.release,
            copies: vec![copy_of(kept), copy_of(extra)],
            credited_variant: true,
        });
    }
    groups
}

/// Both files must have a readable length and agree within [`SAME_PERFORMANCE_SECS`]; an unreadable header proves
/// nothing, so it never pairs.
fn same_performance(left: &FiledTrack, right: &FiledTrack) -> bool {
    let secs = |track: &FiledTrack| {
        read_audio(&track.path)
            .and_then(|truth| truth.duration_secs)
            .map(f64::from)
    };
    match (secs(left), secs(right)) {
        (Some(left), Some(right)) => (left - right).abs() <= SAME_PERFORMANCE_SECS,
        _ => false,
    }
}

fn stem_of(track: &FiledTrack) -> String {
    track
        .path
        .file_name()
        .map(|name| library_stem(&name.to_string_lossy(), Some(&track.artist)))
        .unwrap_or_default()
}
