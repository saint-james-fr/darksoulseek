//! The path logs: every library file the app moved or deleted, so another app can follow.
//!
//! Tags travel inside the file, so a player keeps resolving it. A rename or a delete breaks every reference held
//! elsewhere: Rekordbox's database, a playlist, a cue sheet. The reports are rewritten on each run, so they cannot
//! carry history. These logs only grow, one row per change, written after the change happened.

use std::io::{self, Read as _, Seek as _, SeekFrom, Write as _};
use std::path::Path;
use std::sync::{Mutex, PoisonError};

/// The file names, inside the app's data directory.
pub const RENAMES: &str = "library-renames.tsv";
pub const DELETES: &str = "library-deletes.tsv";

/// Records that the file at `from` is now at `to`. `at` is in milliseconds since the epoch.
pub(super) fn log_rename(log: &Path, at: i64, from: &Path, to: &Path) -> io::Result<()> {
    append(
        log,
        "at\tfrom\tto\n",
        &format!("{at}\t{}\t{}\n", field(from), field(to)),
    )
}

/// Records that the file at `path` is gone.
pub(super) fn log_delete(log: &Path, at: i64, path: &Path) -> io::Result<()> {
    append(log, "at\tpath\n", &format!("{at}\t{}\n", field(path)))
}

/// A tab or a newline inside a path would break the row, so both are escaped the way a shell would.
fn field(path: &Path) -> String {
    path.to_string_lossy()
        .replace('\t', "\\t")
        .replace('\n', "\\n")
}

/// Adds one row at the end. What is already in the file is never read into memory nor written again, so no failure
/// here can cost the history.
fn append(log: &Path, header: &str, row: &str) -> io::Result<()> {
    static ONE_ROW_AT_A_TIME: Mutex<()> = Mutex::new(());
    let _guard = ONE_ROW_AT_A_TIME
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    if let Some(folder) = log.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let mut file = std::fs::OpenOptions::new()
        .read(true)
        .append(true)
        .create(true)
        .open(log)?;
    let mut text = String::new();
    if file.metadata()?.len() == 0 {
        text.push_str(header);
    } else {
        // The app may have died in the middle of a row; the next one must not be glued to it.
        let mut last = [0_u8];
        file.seek(SeekFrom::End(-1))?;
        file.read_exact(&mut last)?;
        if last != *b"\n" {
            text.push('\n');
        }
    }
    text.push_str(row);
    file.write_all(text.as_bytes())
}

#[cfg(test)]
mod tests {
    #![expect(
        clippy::disallowed_methods,
        reason = "the test writes a real file, because appending to it is what is under test"
    )]

    use super::*;

    fn renamed(log: &Path, from: &str, to: &str) {
        log_rename(log, 17, Path::new(from), Path::new(to)).expect("logged");
    }

    #[test]
    fn rows_are_added_under_one_header() {
        let dir = tempfile::tempdir().expect("a temp dir");
        let log = dir.path().join("data").join(RENAMES);

        renamed(&log, "/lib/a.mp3", "/lib/A.mp3");
        renamed(&log, "/lib/odd\tname.mp3", "/lib/odd\nname.mp3");

        assert_eq!(
            std::fs::read_to_string(&log).expect("the log"),
            "at\tfrom\tto\n17\t/lib/a.mp3\t/lib/A.mp3\n17\t/lib/odd\\tname.mp3\t/lib/odd\\nname.mp3\n"
        );
    }

    #[test]
    fn history_the_app_cannot_read_is_kept() {
        let dir = tempfile::tempdir().expect("a temp dir");
        let log = dir.path().join(DELETES);
        // A name that is not UTF-8, and a row cut short when the app died.
        std::fs::write(&log, b"at\tpath\n1\t/lib/\xff.mp3\n2\t/lib/cut").expect("the old log");

        log_delete(&log, 17, Path::new("/lib/b.mp3")).expect("logged");

        assert_eq!(
            std::fs::read(&log).expect("the log"),
            b"at\tpath\n1\t/lib/\xff.mp3\n2\t/lib/cut\n17\t/lib/b.mp3\n"
        );
    }

    #[test]
    fn changes_made_at_once_are_all_logged() {
        let dir = tempfile::tempdir().expect("a temp dir");
        let log = dir.path().join(DELETES);

        std::thread::scope(|scope| {
            for thread in 0..8 {
                let log = &log;
                scope.spawn(move || {
                    for file in 0..20 {
                        let path = format!("/lib/{thread}-{file}.mp3");
                        log_delete(log, 17, Path::new(&path)).expect("logged");
                    }
                });
            }
        });

        let text = std::fs::read_to_string(&log).expect("the log");
        assert_eq!(text.lines().count(), 161, "one header and every row");
    }
}
