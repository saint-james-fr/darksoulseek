//! Which file on the shelf a filing may use: one track must not grow duplicate copies on retry, and must never be given
//! another track's file.

use std::collections::HashSet;
use std::hash::BuildHasher;
use std::path::{Path, PathBuf};

use domain::search::{library_stem, normalize_for_match};
use domain::{Release, Track, TrackOutcome};
use lofty::file::TaggedFileExt as _;
use lofty::prelude::ItemKey;

use super::fs::LibraryFs;
use super::identity::{fold_key, holds, same_file};
use super::intact::is_damaged;
use super::path::{safe_path_segment, unique_file_name};
use super::probe::read_audio;

/// How far two readable lengths may sit apart and still be one recording. Wrongly telling two files apart costs a
/// second copy; wrongly calling them one costs the download.
const SAME_RECORDING_SECS: u32 = 2;

/// The album folder as one filing sees it.
pub(super) struct Shelf<'a> {
    pub library: &'a dyn LibraryFs,
    pub album: &'a Path,
    pub release: &'a Release,
    pub track: &'a Track,
    /// Files other tracks are filed on, in this release and in every other one.
    occupied: Vec<&'a Path>,
    names: Vec<String>,
}

impl<'a> Shelf<'a> {
    pub(super) fn new<S: BuildHasher>(
        library: &'a dyn LibraryFs,
        album: &'a Path,
        release: &'a Release,
        track: &'a Track,
        claimed_by_others: &'a HashSet<PathBuf, S>,
    ) -> Self {
        let siblings = release
            .tracks
            .iter()
            .filter(|other| other.position != track.position)
            .filter_map(filed_path);
        Self {
            library,
            album,
            release,
            track,
            occupied: claimed_by_others
                .iter()
                .map(PathBuf::as_path)
                .chain(siblings)
                .collect(),
            names: library.file_names_in(album).unwrap_or_default(),
        }
    }

    /// The file this track already has in the album, in one of `extensions`. `download` is the file that just arrived,
    /// when there is one: then the two must be the same recording, because one of them goes away.
    pub(super) fn own_file(
        &self,
        extensions: &[String],
        download: Option<&Path>,
    ) -> Option<PathBuf> {
        let mut names: Vec<&String> = self.names.iter().collect();
        // The plain title before "Title (2)", whatever order the volume lists them in.
        names.sort_by_key(|name| (name.chars().count(), name.as_str()));
        names
            .into_iter()
            .filter(|name| !name.starts_with('.'))
            .filter(|name| extensions.contains(&extension_of(name)))
            .filter(|name| self.names_track(name, self.track))
            .map(|name| self.album.join(name))
            .find(|path| self.is_own(path, download))
    }

    fn names_track(&self, file_name: &str, track: &Track) -> bool {
        names_title(file_name, &track.title, &self.release.catalog.artist)
    }

    fn is_own(&self, path: &Path, download: Option<&Path>) -> bool {
        // An empty file is the trace of a filing that went wrong, never a filed track.
        if self.library.file_len(path).is_none_or(|len| len == 0)
            || holds(self.occupied.iter().copied(), path)
        {
            return false;
        }
        let filed_here = filed_path(self.track).is_some_and(|filed| same_file(filed, path));
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let could_be_another =
            self.release.tracks.iter().any(|other| {
                other.position != self.track.position && self.names_track(&name, other)
            });
        // Two tracks that this name fits: only the position this app wrote into the file tells whose it is.
        if could_be_another
            && !filed_here
            && tagged_position(path).as_deref() != Some(self.track.position.0.as_str())
        {
            return false;
        }
        let secs = |path: &Path| read_audio(path).and_then(|truth| truth.duration_secs);
        let same_recording = match (secs(path), download.and_then(secs)) {
            (Some(ours), Some(theirs)) => ours.abs_diff(theirs) <= SAME_RECORDING_SECS,
            // The download reads and this file does not: keep the one that reads.
            (None, Some(_)) => false,
            (_, None) => true,
        };
        same_recording
            && !super::filing::contradicts_itself(path, self.track.duration)
            && is_damaged(path) != Some(true)
    }

    /// Where a new file called `file_name` goes: a name nobody has, on any volume the library may live on. An empty
    /// leftover does not hold its name.
    pub(super) fn free_path(&self, file_name: &str) -> PathBuf {
        let key = |path: &Path| fold_key(&path.to_string_lossy());
        let taken: HashSet<String> = self
            .names
            .iter()
            .map(|name| self.album.join(name))
            .filter(|path| self.library.file_len(path).is_some_and(|len| len > 0))
            .map(|path| key(&path))
            .chain(self.occupied.iter().map(|path| key(path)))
            .collect();
        unique_file_name(self.album, file_name, |path| {
            taken.contains(&key(path)) || self.library.file_len(path).is_some_and(|len| len > 0)
        })
    }
}

fn filed_path(track: &Track) -> Option<&Path> {
    match &track.outcome {
        TrackOutcome::Filed { path, .. } => Some(Path::new(path)),
        TrackOutcome::Missing => None,
    }
}

/// Whether a file name is this title, give or take a position in front, one copy counter behind and the artist. Only
/// the file's side is stripped: a number in the title is part of the title.
fn names_title(file_name: &str, title: &str, artist: &str) -> bool {
    let shelved = safe_path_segment(title);
    let title = normalize_for_match(&shelved);
    let stem = file_name
        .rsplit_once('.')
        .map_or(file_name, |(stem, _)| stem);
    if title.is_empty() {
        // A title of signs only ("!!!") folds to nothing, like every other one: only the same signs are its name.
        return fold_key(stem) == fold_key(&shelved);
    }
    normalize_for_match(stem) == title || library_stem(file_name, Some(artist)) == title
}

pub(super) fn extension_of(name: &str) -> String {
    Path::new(name)
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
}

fn tagged_position(path: &Path) -> Option<String> {
    let tagged = lofty::read_from_path(path).ok()?;
    tagged
        .primary_tag()?
        .get_string(ItemKey::TrackNumber)
        .map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_position_a_copy_counter_and_the_artist_are_not_the_title() {
        for name in [
            "Free Will.flac",
            "01 Free Will.flac",
            "01 - Free Will.flac",
            "A1 Free Will (2).flac",
            "Gil Scott-Heron - Free Will.flac",
            "free will.FLAC",
        ] {
            assert!(names_title(name, "Free Will", "Gil Scott-Heron"), "{name}");
        }
        for name in [
            "Free Will (Alt Take 1).flac",
            "Free Will 2.flac",
            "Free.flac",
        ] {
            assert!(!names_title(name, "Free Will", "Gil Scott-Heron"), "{name}");
        }
    }

    #[test]
    fn a_title_keeps_its_own_numbers() {
        assert!(names_title("Etude 1.flac", "Etude 1", ""));
        assert!(!names_title("Etude 2.flac", "Etude 1", ""));
        assert!(names_title("7 Ways.flac", "7 Ways", ""));
        assert!(names_title(
            "13 - Free Will (Alt Take 1) (2).flac",
            "Free Will (Alt Take 1)",
            ""
        ));
        assert!(names_title("AC DC.flac", "AC/DC", ""));
        assert!(names_title("\u{6771}\u{4eac}.flac", "\u{6771}\u{4eac}", ""));
        assert!(!names_title(
            "\u{6771}\u{4eac}.flac",
            "\u{5927}\u{962a}",
            ""
        ));
        assert!(names_title("!!!.flac", "!!!", ""));
        assert!(!names_title("+++.flac", "!!!", ""));
    }
}
