//! The three-way audit: what a filed track's store row, its own tags and its file name each say.
//!
//! The repair tools needed this to tell a wrong name from a wrong title. It is the same classification the offline
//! audit used: `agree` when the store title, the `TITLE` tag and the file name all say the same thing; `name_wrong`
//! when the file name is the odd one out; `title_wrong` when the store is; `tag_wrong` when the tag is;
//! `no_title_tag` when there is no title tag to compare; `disagree` when no two agree; plus the file-level
//! `missing_file` and `unreadable`.

use std::io::ErrorKind;
use std::path::Path;

use domain::search::{library_stem, normalize_for_match};

use crate::library::report::{TagSnapshot, tag_snapshot};
use crate::library::tools::FiledTrack;

/// What the three-fold comparison concluded for one file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AuditClass {
    NameWrong,
    TitleWrong,
    TagWrong,
    NoTitleTag,
    Disagree,
    MissingFile,
    Unreadable,
}

impl AuditClass {
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::NameWrong => "name_wrong",
            Self::TitleWrong => "title_wrong",
            Self::TagWrong => "tag_wrong",
            Self::NoTitleTag => "no_title_tag",
            Self::Disagree => "disagree",
            Self::MissingFile => "missing_file",
            Self::Unreadable => "unreadable",
        }
    }
}

/// What reading a file's identity found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IdentityRead {
    Tags(Box<TagSnapshot>),
    Missing,
    Unreadable,
}

/// One file that is not `agree`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditRow {
    pub release: domain::ReleaseId,
    pub artist: String,
    pub album: String,
    pub position: String,
    pub stored: String,
    pub tag_title: Option<String>,
    pub tag_track: Option<String>,
    pub file: String,
    pub path: String,
    pub class: AuditClass,
}

/// The whole audit: how many agree, and every row that does not.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AuditReport {
    pub filed: usize,
    pub agree: usize,
    pub rows: Vec<AuditRow>,
}

impl AuditReport {
    /// How many rows fell in `class`.
    #[must_use]
    pub fn count(&self, class: AuditClass) -> usize {
        self.rows.iter().filter(|row| row.class == class).count()
    }
}

/// Audits every filed track against what reading its file found.
pub fn audit<'a>(files: impl IntoIterator<Item = (&'a FiledTrack, IdentityRead)>) -> AuditReport {
    let mut report = AuditReport::default();
    for (track, read) in files {
        report.filed += 1;
        // Whatever the file says, it is right for one of its tracks and wrong for the other.
        if track.shared && matches!(read, IdentityRead::Tags(_)) {
            continue;
        }
        match classify(track, &read) {
            Some(class) => report.rows.push(row_for(track, &read, class)),
            None => report.agree += 1,
        }
    }
    report
}

/// `None` means the store, the tag and the name agree.
fn classify(track: &FiledTrack, read: &IdentityRead) -> Option<AuditClass> {
    let tags = match read {
        IdentityRead::Missing => return Some(AuditClass::MissingFile),
        IdentityRead::Unreadable => return Some(AuditClass::Unreadable),
        IdentityRead::Tags(tags) => tags,
    };
    let stored = normalize_for_match(&track.title);
    let tag = normalize_for_match(tags.title.as_deref().unwrap_or_default());
    let stem = track
        .path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let stem = stem
        .rsplit_once('.')
        .map_or(stem.as_str(), |(stem, _)| stem);
    let raw = normalize_for_match(stem);
    let stem_key = library_stem(&track.path.to_string_lossy(), Some(&track.artist));
    let names = |value: &str| value == raw || value == stem_key;
    let tag_empty = tag.is_empty();

    if stored.is_empty() && tag_empty {
        Some(AuditClass::Disagree)
    } else if tag_empty {
        Some(if names(&stored) {
            AuditClass::NoTitleTag
        } else {
            AuditClass::Disagree
        })
    } else if stored == tag && names(&tag) {
        None
    } else if stored == tag {
        Some(AuditClass::NameWrong)
    } else if names(&tag) {
        Some(AuditClass::TitleWrong)
    } else if names(&stored) {
        Some(AuditClass::TagWrong)
    } else {
        Some(AuditClass::Disagree)
    }
}

fn row_for(track: &FiledTrack, read: &IdentityRead, class: AuditClass) -> AuditRow {
    let (tag_title, tag_track) = match read {
        IdentityRead::Tags(tags) => (tags.title.clone(), tags.track.clone()),
        IdentityRead::Missing | IdentityRead::Unreadable => (None, None),
    };
    AuditRow {
        release: track.release,
        artist: track.artist.clone(),
        album: track.album.clone(),
        position: track.position.clone(),
        stored: track.title.clone(),
        tag_title,
        tag_track,
        file: track
            .path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default(),
        path: track.path.to_string_lossy().into_owned(),
        class,
    }
}

/// Reads a real file's tags. A share that fails to answer is not the same as a file that is gone.
#[must_use]
pub fn read_identity(path: &Path) -> IdentityRead {
    match std::fs::metadata(path) {
        Ok(meta) if meta.is_dir() => return IdentityRead::Missing,
        Err(error) if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
            return IdentityRead::Missing;
        }
        Ok(_) | Err(_) => {}
    }
    tag_snapshot(path).map_or(IdentityRead::Unreadable, |tags| {
        IdentityRead::Tags(Box::new(tags))
    })
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use domain::{FileId, ReleaseId};

    use super::*;

    fn track(path: &str, title: &str) -> FiledTrack {
        FiledTrack {
            release: ReleaseId(1),
            file: FileId(1),
            path: PathBuf::from(path),
            artist: "Artist".into(),
            album: "Album".into(),
            title: title.into(),
            position: "A1".into(),
            same_title_at: Vec::new(),
            shared: false,
            year: None,
            genres: Vec::new(),
            styles: Vec::new(),
            label: None,
            catalog_number: None,
            tagged_size: None,
            tagged_at: None,
        }
    }

    fn tags(title: &str, track: &str) -> IdentityRead {
        IdentityRead::Tags(Box::new(TagSnapshot {
            title: Some(title.into()),
            track: Some(track.into()),
            ..TagSnapshot::default()
        }))
    }

    #[test]
    fn a_missing_file_is_reported_not_guessed() {
        let report = audit([(
            &track("/lib/Album/Gone.flac", "Paper Girl"),
            IdentityRead::Missing,
        )]);
        assert_eq!(report.rows[0].class, AuditClass::MissingFile);
    }

    #[test]
    fn an_unreadable_file_is_reported_not_guessed() {
        let report = audit([(
            &track("/lib/Album/Broken.flac", "Paper Girl"),
            IdentityRead::Unreadable,
        )]);
        assert_eq!(report.rows[0].class, AuditClass::Unreadable);
    }

    #[test]
    fn a_name_that_is_not_the_title_is_name_wrong() {
        let report = audit([(
            &track("/lib/Album/Old Name.flac", "Paper Girl"),
            tags("Paper Girl", "A1"),
        )]);
        assert_eq!(report.rows[0].class, AuditClass::NameWrong);
    }

    #[test]
    fn a_store_title_that_the_tag_contradicts_is_title_wrong() {
        let report = audit([(
            &track("/lib/Album/Paper Girl.flac", "Wrong Title"),
            tags("Paper Girl", "A1"),
        )]);
        assert_eq!(report.rows[0].class, AuditClass::TitleWrong);
    }

    #[test]
    fn a_tag_that_the_store_and_name_contradict_is_tag_wrong() {
        let report = audit([(
            &track("/lib/Album/Paper Girl.flac", "Paper Girl"),
            tags("Another Title", "A1"),
        )]);
        assert_eq!(report.rows[0].class, AuditClass::TagWrong);
    }

    #[test]
    fn a_file_whose_tag_is_missing_is_its_own_class() {
        let report = audit([(
            &track("/lib/Album/Paper Girl.flac", "Paper Girl"),
            IdentityRead::Tags(Box::default()),
        )]);
        assert_eq!(report.rows[0].class, AuditClass::NoTitleTag);
    }

    #[test]
    fn nothing_agreeing_is_disagree() {
        let report = audit([(
            &track("/lib/Album/Old Name.flac", "Paper Girl"),
            tags("Another Title", "A1"),
        )]);
        assert_eq!(report.rows[0].class, AuditClass::Disagree);
    }
}
