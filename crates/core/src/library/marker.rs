//! The hidden file that says "the library is here", so a library the user emptied is not taken for a drive that is away.

use std::path::{Path, PathBuf};

use tracing::warn;

use super::fs::LibraryFs;

/// Hidden, so emptying the folder by hand usually leaves it. A drive that goes takes it along.
pub const LIBRARY_MARKER: &str = ".darksoulseek-library";

const TEXT: &str = "darksoulseek files albums in this folder. Keep this file: without it, an emptied library looks like \
                    an unplugged drive, and nothing is filed.\n";

pub(crate) fn marker_path(root: &Path) -> PathBuf {
    root.join(LIBRARY_MARKER)
}

/// Marks `root` as the library. Only for a caller that knows the library is there: a marker in the folder of an
/// unplugged drive would let songs be filed under the mount. A folder that refuses it only keeps the older, stricter check.
pub(crate) fn mark_library(library: &dyn LibraryFs, root: &Path) {
    let marker = marker_path(root);
    if !library.exists(&marker)
        && let Err(error) = library.write_bytes(&marker, TEXT.as_bytes())
    {
        warn!(%error, path = %marker.display(), "could not mark the library folder");
    }
}
