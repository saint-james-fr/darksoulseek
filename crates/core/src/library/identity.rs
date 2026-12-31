//! Whether two paths name one file.
//!
//! A string compare is not enough to decide about a deletion. macOS lists an accented name of a network share
//! decomposed ("e" plus an accent) while the store may hold the composed letter, a case-insensitive volume opens
//! `INTRO.flac` as `Intro.flac`, and a symlinked folder gives one file two paths. Every scan, delete, adoption and
//! reference check asks this module instead.

use std::path::{Component, Path, PathBuf};

use unicode_normalization::UnicodeNormalization as _;

/// A path spelled one way: every component composed (NFC). Equal keys are one file on every volume the app knows.
#[must_use]
pub fn path_key(path: &Path) -> String {
    path.to_string_lossy().nfc().collect()
}

/// A name with its case and its accents' encoding folded: two names that *could* be one file on some volume. Broad
/// on purpose. It decides that a name is taken, and narrows a search before [`same_file`] asks the disk.
#[must_use]
pub fn fold_key(name: &str) -> String {
    name.nfd()
        .collect::<String>()
        .to_uppercase()
        .nfc()
        .collect()
}

/// [`fold_key`] of a path's last component.
#[must_use]
pub fn file_fold_key(path: &Path) -> String {
    path.file_name()
        .map(|name| fold_key(&name.to_string_lossy()))
        .unwrap_or_default()
}

/// Whether both paths open the same file. Spellings that differ only by case count only when the volume says so.
#[must_use]
pub fn same_file(left: &Path, right: &Path) -> bool {
    if path_key(left) == path_key(right) {
        return true;
    }
    if let (Ok(left), Ok(right)) = (left.canonicalize(), right.canonicalize())
        && path_key(&left) == path_key(&right)
    {
        return true;
    }
    same_inode(left, right)
}

#[cfg(unix)]
fn same_inode(left: &Path, right: &Path) -> bool {
    use std::os::unix::fs::MetadataExt as _;
    let id = |path: &Path| {
        std::fs::metadata(path)
            .ok()
            .map(|meta| (meta.dev(), meta.ino()))
    };
    matches!((id(left), id(right)), (Some(left), Some(right)) if left == right && left.1 != 0)
}

#[cfg(not(unix))]
fn same_inode(_left: &Path, _right: &Path) -> bool {
    false
}

/// Whether any of `paths` is the file `wanted` names. The disk is asked about names that could be equal, and about
/// links, which open a file of any name.
///
/// ponytail: one look at the disk per path to know the links, a second or more for a large library on a network share.
/// Give [`holds_knowing`] the links, as a rename does, if a delete there feels slow.
#[must_use]
pub fn holds<'a>(paths: impl IntoIterator<Item = &'a Path>, wanted: &Path) -> bool {
    holds_knowing(paths, wanted, Path::is_symlink)
}

/// [`holds`] for a caller who already knows which of `paths` are links.
pub(super) fn holds_knowing<'a>(
    paths: impl IntoIterator<Item = &'a Path>,
    wanted: &Path,
    is_link: impl Fn(&Path) -> bool,
) -> bool {
    let key = file_fold_key(wanted);
    // `wanted` can be the link: then the file has the name of what it opens.
    let opened = wanted
        .is_symlink()
        .then(|| wanted.canonicalize().ok())
        .flatten()
        .map(|path| file_fold_key(&path));
    paths.into_iter().any(|path| {
        let name = file_fold_key(path);
        (name == key || opened.as_ref() == Some(&name) || is_link(path)) && same_file(path, wanted)
    })
}

/// What the links among `paths` open: the same songs under their own names.
#[must_use]
pub fn behind_links<'a>(paths: impl IntoIterator<Item = &'a Path>) -> Vec<PathBuf> {
    paths
        .into_iter()
        .filter(|path| path.is_symlink())
        .filter_map(|path| path.canonicalize().ok())
        .collect()
}

/// `path` relative to `root`, whichever way the accents of either are encoded. `None` when it is not under `root`,
/// or when the rest climbs back out with `..`.
#[must_use]
pub fn strip_root(path: &Path, root: &Path) -> Option<PathBuf> {
    let mut rest = path.components();
    for wanted in root.components() {
        let found = rest.next()?;
        if path_key(found.as_ref()) != path_key(wanted.as_ref()) {
            return None;
        }
    }
    let rest = rest.as_path();
    (!rest.components().any(|part| part == Component::ParentDir)).then(|| rest.to_path_buf())
}

#[cfg(test)]
mod tests {
    #![expect(
        clippy::disallowed_methods,
        reason = "the test writes real files, because identity is asked of the disk"
    )]

    use super::*;

    const COMPOSED: &str = "/m/Beyonc\u{e9}/D\u{e9}j\u{e0} Vu.flac";
    const DECOMPOSED: &str = "/m/Beyonce\u{301}/De\u{301}ja\u{300} Vu.flac";

    #[test]
    fn an_accent_encoded_two_ways_is_one_file() {
        assert!(same_file(Path::new(COMPOSED), Path::new(DECOMPOSED)));
        assert!(holds([Path::new(COMPOSED)], Path::new(DECOMPOSED)));
        assert_eq!(
            strip_root(Path::new(DECOMPOSED), Path::new("/m/Beyonc\u{e9}"))
                .map(|rest| path_key(&rest)),
            Some("D\u{e9}j\u{e0} Vu.flac".to_owned())
        );
    }

    #[test]
    fn case_counts_only_where_the_volume_says_so() {
        let dir = tempfile::tempdir().expect("a temp dir");
        let lower = dir.path().join("intro.flac");
        let upper = dir.path().join("INTRO.flac");
        std::fs::write(&lower, b"one").expect("the file");
        let insensitive = upper.exists();

        assert_eq!(same_file(&lower, &upper), insensitive);
        assert!(
            !same_file(Path::new("/nowhere/a.flac"), Path::new("/nowhere/A.flac")),
            "nothing on disk proves these are one file"
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_symlinked_folder_leads_to_the_same_file() {
        let dir = tempfile::tempdir().expect("a temp dir");
        let album = dir.path().join("Album");
        std::fs::create_dir(&album).expect("the album");
        std::fs::write(album.join("One.flac"), b"one").expect("the file");
        std::fs::write(album.join("Two.flac"), b"two").expect("the file");
        std::os::unix::fs::symlink(&album, dir.path().join("Link")).expect("the link");

        let linked = dir.path().join("Link/One.flac");
        assert!(holds([album.join("One.flac").as_path()], &linked));
        assert!(!same_file(&album.join("Two.flac"), &linked));
    }

    #[test]
    fn a_path_that_climbs_out_is_not_under_the_root() {
        let root = Path::new("/m/library");
        assert_eq!(strip_root(Path::new("/m/library/../x.flac"), root), None);
        assert_eq!(strip_root(Path::new("/m/library2/x.flac"), root), None);
        assert_eq!(
            strip_root(Path::new("/m/library/A/x.flac"), root),
            Some(PathBuf::from("A/x.flac"))
        );
    }
}
