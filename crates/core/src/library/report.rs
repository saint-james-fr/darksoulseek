//! The dry-run report: one markdown file a person reads before anything is tagged or deleted.
//!
//! It is the safety mechanism, not a formality. Duration is the only signal a copy has, and two different tracks can
//! share it, so the file lists every deletion candidate with the reason and the track it would keep. Nothing here
//! decides; it records what the pass would do so a wrong call is caught by reading rather than by losing a file.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use domain::ReleaseId;

use super::tags::TagPatch;
use super::tools::{CopyCandidate, ExtraCopyFolder};

/// One file's tag change, as the report shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TagChange {
    pub path: PathBuf,
    pub fields: Vec<FieldChange>,
}

/// One tag field of a file: what it says now (`None` when the file carries nothing) and what it should say.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldChange {
    pub field: String,
    pub current: Option<String>,
    pub proposed: String,
}

/// One release's entry.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReleaseReport {
    pub artist: String,
    pub title: String,
    pub changes: Vec<TagChange>,
    pub candidates: Vec<CopyCandidate>,
    pub extra_copies: Option<ExtraCopyFolder>,
    /// Tracks the database calls missing while their folder holds files that do not match a filed one.
    pub missing_on_disk: Vec<MissingButPresent>,
}

impl ReleaseReport {
    /// Whether there is nothing to say about this release.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.changes.is_empty()
            && self.candidates.is_empty()
            && self.extra_copies.is_none()
            && self.missing_on_disk.is_empty()
    }
}

/// Everything one dry run found. It is saved, and the saved copy says what a later pass may touch: a field may be
/// added, but never renamed or removed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RunReport {
    pub releases: Vec<ReleaseReport>,
    pub files_scanned: usize,
    pub folders_scanned: usize,
}

impl RunReport {
    /// How many files the run would retag.
    #[must_use]
    pub fn tag_changes(&self) -> usize {
        self.releases.iter().map(|r| r.changes.len()).sum()
    }

    /// How many files the run would delete.
    #[must_use]
    pub fn deletions(&self) -> usize {
        self.releases.iter().map(|r| r.candidates.len()).sum()
    }

    /// Whether the run would change anything. A report with nothing to say is not written.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.releases.is_empty()
    }

    /// The report, as markdown. Only releases with something to report appear: an entry that says "nothing to do" is
    /// noise in a file whose whole job is to be read carefully.
    #[must_use]
    pub fn to_markdown(&self) -> String {
        let mut out = String::new();
        out.push_str("# Library cleanup: dry run\n\n");
        let _ = writeln!(
            out,
            "{} releases with changes, from {} folders and {} files.\n",
            self.releases.len(),
            self.folders_scanned,
            self.files_scanned
        );
        out.push_str(
            "Nothing has been written. Read the deletions below, then run the pass with apply enabled.\n\n",
        );

        let _ = writeln!(out, "- `{}` files to retag", self.tag_changes());
        let _ = writeln!(out, "- `{}` files to delete", self.deletions());
        let missing: usize = self.releases.iter().map(|r| r.missing_on_disk.len()).sum();
        if missing > 0 {
            let _ = writeln!(
                out,
                "- `{missing}` tracks the database calls missing, whose files are on disk"
            );
        }
        out.push('\n');

        for release in &self.releases {
            let _ = writeln!(out, "## {} — {}\n", release.artist, release.title);
            if !release.changes.is_empty() {
                let _ = writeln!(out, "### Tags\n");
                out.push_str("| File | Field | Now | Proposed |\n|---|---|---|---|\n");
                for change in &release.changes {
                    let file = change
                        .path
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    for FieldChange {
                        field,
                        current,
                        proposed,
                    } in &change.fields
                    {
                        let _ = writeln!(
                            out,
                            "| {} | {field} | {} | {} |",
                            escape(&file),
                            current.as_deref().map_or_else(|| "—".to_owned(), escape),
                            escape(proposed)
                        );
                    }
                }
                out.push('\n');
            }
            if !release.candidates.is_empty() {
                let _ = writeln!(out, "### Delete\n");
                out.push_str("| File | Reason | Keeps |\n|---|---|---|\n");
                for candidate in &release.candidates {
                    let name = candidate
                        .path
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    let kept = candidate
                        .kept
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    let _ = writeln!(
                        out,
                        "| {} | {} | {} |",
                        escape(&name),
                        candidate.why.label(),
                        escape(&kept)
                    );
                }
                out.push('\n');
            }
            if let Some(extra) = &release.extra_copies {
                let _ = writeln!(
                    out,
                    "### Folder holds more than the index knows\n\n{} files on disk, {} tracked, {} untracked. \
                     The whole album may sit there twice under two naming conventions.\n",
                    extra.on_disk, extra.indexed, extra.untracked
                );
            }
            if !release.missing_on_disk.is_empty() {
                let _ = writeln!(
                    out,
                    "### Tracks the database calls missing, whose files are on disk\n"
                );
                for entry in &release.missing_on_disk {
                    let _ = writeln!(out, "- {} — `{}`", entry.title, escape(&entry.file));
                }
                out.push('\n');
            }
        }
        out
    }
}

/// Pipes would break the table, and a track title can contain one.
fn escape(text: &str) -> String {
    text.replace('|', "\\|")
}

/// Builds one file's change list from its current tags and the patch. A field the file already says correctly is not
/// a change, which is what makes a second run report nothing.
#[must_use]
pub fn tag_change(path: PathBuf, current: &TagSnapshot, patch: &TagPatch) -> Option<TagChange> {
    let mut fields = Vec::new();
    let mut consider = |name: &'static str, now: Option<&str>, want: Option<&String>| {
        let Some(want) = want else { return };
        if now == Some(want.as_str()) {
            return;
        }
        fields.push(FieldChange {
            field: name.to_owned(),
            current: now.map(str::to_owned),
            proposed: want.clone(),
        });
    };
    consider("ALBUM", current.album.as_deref(), patch.album.as_ref());
    consider("ARTIST", current.artist.as_deref(), patch.artist.as_ref());
    consider(
        "ALBUMARTIST",
        current.album_artist.as_deref(),
        patch.album_artist.as_ref(),
    );
    consider("GENRE", current.genre.as_deref(), patch.genre.as_ref());
    consider("LABEL", current.label.as_deref(), patch.label.as_ref());
    consider(
        "CATALOGNUMBER",
        current.catalog_number.as_deref(),
        patch.catalog_number.as_ref(),
    );
    // An empty style list is not a change: a release with no styles writes none, and a file without a `STYLE` field
    // already says exactly that.
    if !patch.styles.is_empty() {
        let want_styles = patch.styles.join("; ");
        consider("STYLE", current.styles.as_deref(), Some(&want_styles));
    }

    (!fields.is_empty()).then_some(TagChange { path, fields })
}

/// What a file currently says, as far as the report needs to know. Produced by the tag read path.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TagSnapshot {
    pub title: Option<String>,
    pub track: Option<String>,
    pub album: Option<String>,
    pub artist: Option<String>,
    pub album_artist: Option<String>,
    pub genre: Option<String>,
    pub label: Option<String>,
    pub catalog_number: Option<String>,
    pub styles: Option<String>,
}

/// Reads the fields the scan compares, from the file itself. A file without a tag has every field empty.
///
/// Styles are joined the way the patch joins them (`"; "`), so a file carrying three `STYLE` values and a patch with
/// the same three compare equal and a second run reports no change. `None` when the file cannot be read, which the
/// caller treats as "cannot say", never as "empty".
#[must_use]
pub fn tag_snapshot(path: &Path) -> Option<TagSnapshot> {
    use lofty::file::TaggedFileExt as _;
    use lofty::prelude::{Accessor, ItemKey};
    use lofty::probe::Probe;

    let tagged = Probe::open(path)
        .ok()?
        .options(
            // Cover art is the expensive part: a FLAC's picture block can be megabytes, and seeking past it on a
            // network share is what made this read take seconds per file. The scan compares text fields.
            lofty::config::ParseOptions::new().read_cover_art(false),
        )
        .read()
        .ok()?;
    let Some(tag) = tagged.primary_tag().or_else(|| tagged.first_tag()) else {
        return Some(TagSnapshot::default());
    };
    let styles = {
        let values: Vec<&str> = tag.get_strings(ItemKey::ContentGroup).collect();
        (!values.is_empty()).then(|| values.join("; "))
    };
    Some(TagSnapshot {
        title: tag.title().map(|v| v.to_string()),
        track: tag.get_string(ItemKey::TrackNumber).map(str::to_owned),
        album: tag.album().map(|v| v.to_string()),
        artist: tag.artist().map(|v| v.to_string()),
        album_artist: tag.get_string(ItemKey::AlbumArtist).map(str::to_owned),
        genre: tag.genre().map(|v| v.to_string()),
        label: tag
            .get_string(ItemKey::Label)
            // In ID3v2 both keys map to the same frame (`TPUB`), but reading it back through `Label` returns nothing,
            // so an MP3's label looked absent and the pass rewrote every MP3 on every run.
            .or_else(|| tag.get_string(ItemKey::Publisher))
            .map(str::to_owned),
        catalog_number: tag.get_string(ItemKey::CatalogNumber).map(str::to_owned),
        styles,
    })
}

/// A track the database calls missing, with the file in its folder that looks like it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MissingButPresent {
    pub release: ReleaseId,
    pub position: String,
    pub title: String,
    /// The file whose name starts with the track's position (`01`, `A1`).
    pub file: String,
    /// The full path, which is what the "file it" action needs.
    pub path: PathBuf,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::tools::{CopyReason, ExtraCopyFolder};

    fn patch() -> TagPatch {
        TagPatch {
            album: Some("Fully Interlocking".into()),
            artist: Some("Solution".into()),
            album_artist: Some("Solution".into()),
            genre: Some("Fusion".into()),
            styles: vec!["Fusion".into(), "Jazz-Funk".into()],
            label: Some("The Rocket Record Company".into()),
            catalog_number: Some("5C 062-99 506".into()),
            ..TagPatch::default()
        }
    }

    #[test]
    fn a_field_the_file_already_says_is_not_a_change() {
        let current = TagSnapshot {
            album: Some("Fully Interlocking".into()),
            artist: Some("Solution".into()),
            album_artist: Some("Solution".into()),
            genre: Some("Fusion".into()),
            label: Some("The Rocket Record Company".into()),
            catalog_number: Some("5C 062-99 506".into()),
            styles: Some("Fusion; Jazz-Funk".into()),
            ..TagSnapshot::default()
        };

        assert_eq!(
            tag_change(PathBuf::from("a.flac"), &current, &patch()),
            None
        );
    }

    #[test]
    fn a_wrong_album_shows_what_it_says_now_and_what_it_should() {
        let current = TagSnapshot {
            album: Some("Fully Interlocking (expanded & re-mastered)".into()),
            ..TagSnapshot::default()
        };

        let change = tag_change(PathBuf::from("a.aif"), &current, &patch()).expect("a change");

        let album = change
            .fields
            .iter()
            .find(|change| change.field == "ALBUM")
            .expect("album is listed");
        assert_eq!(
            album.current.as_deref(),
            Some("Fully Interlocking (expanded & re-mastered)")
        );
        assert_eq!(album.proposed, "Fully Interlocking");
    }

    #[test]
    fn a_missing_value_reads_as_a_dash_not_as_empty() {
        let change = tag_change(PathBuf::from("a.flac"), &TagSnapshot::default(), &patch())
            .expect("a change");
        let md = RunReport {
            releases: vec![ReleaseReport {
                artist: "Solution".into(),
                title: "Fully Interlocking".into(),
                changes: vec![change],
                ..ReleaseReport::default()
            }],
            ..RunReport::default()
        }
        .to_markdown();

        assert!(md.contains("| ALBUM | — | Fully Interlocking |"), "{md}");
    }

    #[test]
    fn a_report_lists_every_deletion_with_its_reason_and_what_it_keeps() {
        let report = RunReport {
            releases: vec![ReleaseReport {
                artist: "Solution".into(),
                title: "Fully Interlocking".into(),
                candidates: vec![CopyCandidate {
                    path: PathBuf::from("/lib/01 Give Some More.mp3"),
                    kept: PathBuf::from("/lib/01 - Give Some More.flac"),
                    why: CopyReason::LossyCopy,
                }],
                ..ReleaseReport::default()
            }],
            files_scanned: 19,
            folders_scanned: 1,
        };

        let md = report.to_markdown();

        assert!(md.contains("01 Give Some More.mp3"), "{md}");
        assert!(md.contains("lossy copy of a lossless track"), "{md}");
        assert!(md.contains("01 - Give Some More.flac"), "{md}");
        assert!(md.contains("`1` files to delete"), "{md}");
    }

    #[test]
    fn a_pipe_in_a_table_cell_does_not_break_the_table() {
        let report = RunReport {
            releases: vec![ReleaseReport {
                artist: "A | B".into(),
                title: "T".into(),
                changes: vec![TagChange {
                    path: PathBuf::from("/lib/A | B.flac"),
                    fields: vec![FieldChange {
                        field: "ALBUM".into(),
                        current: Some("Old | Name".into()),
                        proposed: "New".into(),
                    }],
                }],
                ..ReleaseReport::default()
            }],
            ..RunReport::default()
        };

        let md = report.to_markdown();

        assert!(
            md.contains("## A | B — T"),
            "the heading keeps the raw name"
        );
        assert!(md.contains("A \\| B.flac"), "a table cell escapes it: {md}");
        assert!(md.contains("Old \\| Name"), "and so does a value: {md}");
    }

    #[test]
    fn prose_outside_a_table_is_not_escaped() {
        let report = RunReport {
            releases: vec![ReleaseReport {
                artist: "George Duke".into(),
                title: "A Brazilian Love Affair".into(),
                missing_on_disk: vec![MissingButPresent {
                    release: ReleaseId(1),
                    position: "1".into(),
                    title: "One | Two".into(),
                    file: "01 One.flac".into(),
                    path: PathBuf::from("/lib/gd/01 One.flac"),
                }],
                ..ReleaseReport::default()
            }],
            ..RunReport::default()
        };

        let md = report.to_markdown();

        assert!(md.contains("One | Two"), "prose reads naturally: {md}");
    }

    #[test]
    fn the_untracked_folder_and_the_missing_tracks_are_both_named() {
        let report = RunReport {
            releases: vec![ReleaseReport {
                artist: "George Duke".into(),
                title: "A Brazilian Love Affair".into(),
                extra_copies: Some(ExtraCopyFolder {
                    folder: PathBuf::from("/lib/gd"),
                    indexed: 1,
                    on_disk: 23,
                    untracked: 22,
                    untracked_paths: Vec::new(),
                }),
                missing_on_disk: vec![MissingButPresent {
                    release: ReleaseId(1),
                    position: "2".into(),
                    title: "Summer Breezin'".into(),
                    file: "02 Summer Breezin'.flac".into(),
                    path: PathBuf::from("/lib/gd/02 Summer Breezin'.flac"),
                }],
                ..ReleaseReport::default()
            }],
            ..RunReport::default()
        };

        let md = report.to_markdown();

        assert!(
            md.contains("23 files on disk, 1 tracked, 22 untracked"),
            "{md}"
        );
        assert!(md.contains("Summer Breezin'"), "{md}");
    }
}
