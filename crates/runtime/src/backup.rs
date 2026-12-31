//! Backups: a folder per snapshot holding the database plus the files a restore needs with it.
//!
//! `SQLite`'s own `VACUUM INTO` reads a consistent copy while the app writes, so a timer running `backup` needs no
//! downtime. The secrets and the account ride along: a restore on a new machine that loses them is not a restore.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use dss_core::clock::{Clock as _, SystemClock};
use dss_core::store::{self, StoreError, Writer};
use thiserror::Error;

use crate::posture::Owner;
use crate::private_file;

const DB: &str = "app.db";

/// The files that belong in a backup, beside `app.db`.
const COMPANIONS: [&str; 2] = ["secrets.json", "password"];

/// What `SQLite` keeps beside a store that was not closed. They belong to the database they were written for: beside
/// another one they corrupt it, or bring back what a restore was meant to undo.
const JOURNALS: [&str; 2] = ["app.db-wal", "app.db-shm"];

#[derive(Debug, Error)]
pub enum BackupError {
    #[error("{what}: {source}")]
    Io { what: String, source: io::Error },
    #[error("{0}")]
    Store(#[from] StoreError),
    #[error("no app.db in {}", .0.display())]
    NoDatabase(PathBuf),
}

fn during(what: impl Into<String>) -> impl FnOnce(io::Error) -> BackupError {
    move |source| BackupError::Io {
        what: what.into(),
        source,
    }
}

/// Writes one snapshot under `root` and returns its folder. One that fails leaves nothing: on a full disk, a daemon
/// that keeps restarting would otherwise add a partial copy every time.
pub fn write(db: &Path, root: &Path, label: &str) -> Result<PathBuf, BackupError> {
    let folder = unique(root, label);
    fs::create_dir_all(&folder).map_err(during(format!("creating {}", folder.display())))?;
    let written = store::snapshot(db, &folder.join(DB))
        .map_err(BackupError::from)
        .and_then(|()| copy_companions(db.parent().unwrap_or_else(|| Path::new(".")), &folder));
    if let Err(error) = written {
        discard(&folder);
        return Err(error);
    }
    Ok(folder)
}

#[expect(
    clippy::disallowed_methods,
    reason = "removes only the snapshot folder this call has just made"
)]
fn discard(folder: &Path) {
    fs::remove_dir_all(folder).ok();
}

/// Copies the companions `from` holds. One it does not hold is left alone in `to`.
fn copy_companions(from: &Path, to: &Path) -> Result<(), BackupError> {
    for name in COMPANIONS {
        let bytes = match fs::read(from.join(name)) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(during(format!("reading {name}"))(error)),
        };
        private_file::write(&to.join(name), &bytes).map_err(during(format!("copying {name}")))?;
    }
    Ok(())
}

/// Opens the store and starts its writer. An older schema is backed up first, under `backups` beside the store: a
/// migration cannot be undone by going back to an older build. Returns the backup's folder when one was taken.
pub fn open_store(db: &Path) -> Result<(Writer, Option<PathBuf>), BackupError> {
    let taken = if db.is_file() {
        let found = store::schema_version(db)?;
        if found < store::LATEST_VERSION {
            let root = db.with_file_name("backups");
            Some(write(db, &root, &format!("pre-migration-v{found}"))?)
        } else {
            None
        }
    } else {
        None
    };
    let (writer, _thread) =
        Writer::spawn(store::open(db)?).map_err(during("starting the store writer"))?;
    Ok((writer, taken))
}

/// Puts a snapshot back in place of the store in `data_dir`, and returns the folder that now holds what it replaced.
///
/// `_owner` proves no app is running on the folder. The snapshot is copied and checked before anything moves, and the
/// old database leaves together with its journals. A restore that was interrupted can simply be run again.
#[expect(
    clippy::disallowed_methods,
    reason = "a restore swaps the store's own files, with no app running on them"
)]
pub fn restore(_owner: &Owner, data_dir: &Path, snapshot: &Path) -> Result<PathBuf, BackupError> {
    let source = snapshot.join(DB);
    if !source.is_file() {
        return Err(BackupError::NoDatabase(snapshot.to_owned()));
    }
    let staged = data_dir.join("app.db.restore");
    remove(&staged)?;
    // Not a file copy: this also reads a folder whose database still has its own journal beside it.
    store::snapshot(&source, &staged)?;
    store::verify(&staged)?;
    fs::File::open(&staged)
        .and_then(|file| file.sync_all())
        .map_err(during("flushing the restored database"))?;

    let replaced = unique(&data_dir.join("backups"), "replaced");
    fs::create_dir_all(&replaced).map_err(during(format!("creating {}", replaced.display())))?;
    copy_companions(data_dir, &replaced)?;
    let db = data_dir.join(DB);
    if db.is_file() {
        // A second name rather than a move: the store never disappears, so an app started after a crash here cannot
        // begin an empty one. A file system without hard links gets a copy.
        let kept = replaced.join(DB);
        fs::hard_link(&db, &kept)
            .or_else(|_| fs::copy(&db, &kept).map(drop))
            .map_err(during("keeping the replaced database"))?;
    }
    for name in JOURNALS {
        match fs::rename(data_dir.join(name), replaced.join(name)) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(during(format!("moving {name} away"))(error)),
        }
    }
    fs::rename(&staged, &db).map_err(during("putting the restored database in place"))?;
    copy_companions(snapshot, data_dir)?;
    Ok(replaced)
}

#[expect(
    clippy::disallowed_methods,
    reason = "clears what an interrupted restore left"
)]
fn remove(path: &Path) -> Result<(), BackupError> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => {
            Err(during(format!("removing {}", path.display()))(error))
        }
        Ok(()) | Err(_) => Ok(()),
    }
}

/// `<root>/<label>-<seconds>`, with a counter when two snapshots land in the same second.
fn unique(root: &Path, label: &str) -> PathBuf {
    let seconds = SystemClock.now().0 / 1_000;
    let mut folder = root.join(format!("{label}-{seconds}"));
    let mut counter = 2;
    while folder.exists() {
        folder = root.join(format!("{label}-{seconds}-{counter}"));
        counter += 1;
    }
    folder
}

#[cfg(test)]
#[expect(
    clippy::disallowed_methods,
    reason = "the tests write and copy the files a running or killed daemon would have left"
)]
mod tests {
    use super::*;
    use crate::posture::{Posture, claim};
    use dss_core::store::{LATEST_VERSION, open, open_read_only, schema_version};

    fn store(dir: &Path) -> PathBuf {
        let path = dir.join(DB);
        open(&path)
            .unwrap()
            .execute_batch("CREATE TABLE scratch (x INTEGER); INSERT INTO scratch VALUES (7);")
            .unwrap();
        fs::write(dir.join("secrets.json"), "{}").unwrap();
        fs::write(dir.join("password"), "the owner").unwrap();
        path
    }

    fn rows(db: &Path) -> i64 {
        open_read_only(db)
            .unwrap()
            .query_row("SELECT count(*) FROM scratch", [], |row| row.get(0))
            .unwrap()
    }

    /// A data folder as a killed daemon leaves it: `writes` more rows, all of them still in the journal.
    fn killed(from: &Path, writes: u32) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let conn = open(&from.join(DB)).unwrap();
        for _ in 0..writes {
            conn.execute("INSERT INTO scratch VALUES (8)", []).unwrap();
        }
        for name in [DB, "app.db-wal", "app.db-shm", "secrets.json", "password"] {
            fs::copy(from.join(name), dir.path().join(name)).unwrap();
        }
        dir
    }

    #[test]
    fn a_backup_holds_the_database_the_secrets_and_the_account() {
        let dir = tempfile::tempdir().unwrap();
        let db = store(dir.path());

        let folder = write(&db, &dir.path().join("backups"), "backup").unwrap();

        assert_eq!(schema_version(&folder.join(DB)).unwrap(), LATEST_VERSION);
        assert!(folder.join("secrets.json").is_file());
        assert_eq!(fs::read(folder.join("password")).unwrap(), b"the owner");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = fs::metadata(folder.join("password")).unwrap().permissions();
            assert_eq!(mode.mode() & 0o777, 0o600);
        }
    }

    #[test]
    fn a_backup_that_fails_leaves_nothing_behind() {
        let dir = tempfile::tempdir().unwrap();
        let db = store(dir.path());
        // The secrets cannot be read, after the database was already copied.
        fs::remove_file(dir.path().join("secrets.json")).unwrap();
        fs::create_dir(dir.path().join("secrets.json")).unwrap();
        let root = dir.path().join("backups");

        assert!(write(&db, &root, "backup").is_err());

        assert_eq!(fs::read_dir(&root).unwrap().count(), 0);
    }

    #[test]
    fn two_backups_in_one_second_do_not_collide() {
        let dir = tempfile::tempdir().unwrap();
        let db = store(dir.path());
        let root = dir.path().join("backups");
        let first = write(&db, &root, "backup").unwrap();
        let second = write(&db, &root, "backup").unwrap();
        assert_ne!(first, second);
    }

    #[tokio::test]
    async fn an_up_to_date_store_is_opened_without_a_backup() {
        let dir = tempfile::tempdir().unwrap();
        let db = store(dir.path());
        assert!(open_store(&db).unwrap().1.is_none());
    }

    /// The copy is taken before the migration, not after: it still holds the old schema.
    #[tokio::test]
    async fn an_older_store_is_backed_up_before_it_is_migrated() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join(DB);
        // A new file is the oldest store there is.
        drop(fs::File::create(&db).unwrap());

        let (_writer, taken) = open_store(&db).unwrap();

        let folder = taken.expect("an older store is backed up");
        assert_eq!(schema_version(&folder.join(DB)).unwrap(), 0);
        assert_eq!(schema_version(&db).unwrap(), LATEST_VERSION);
    }

    #[test]
    fn a_restore_ignores_the_journal_a_killed_daemon_left() {
        let live = tempfile::tempdir().unwrap();
        let db = store(live.path());
        let snapshot = write(&db, &live.path().join("backups"), "backup").unwrap();
        let dir = killed(live.path(), 500);
        assert_eq!(rows(&dir.path().join(DB)), 501, "the writes are there");
        fs::write(dir.path().join("password"), "someone later").unwrap();
        let owner = claim(dir.path(), Posture::Daemon).unwrap();

        let replaced = restore(&owner, dir.path(), &snapshot).unwrap();

        let restored = dir.path().join(DB);
        assert!(JOURNALS.iter().all(|name| !dir.path().join(name).exists()));
        assert_eq!(rows(&restored), 1);
        drop(open(&restored).expect("the app opens it"));
        store::verify(&restored).unwrap();
        assert_eq!(fs::read(dir.path().join("password")).unwrap(), b"the owner");
        assert_eq!(rows(&replaced.join(DB)), 501, "nothing is thrown away");
        assert_eq!(
            fs::read(replaced.join("password")).unwrap(),
            b"someone later"
        );
    }

    /// Going back to the build before an upgrade: that build needs its own schema, so the restore must not migrate.
    #[test]
    fn a_restore_keeps_the_older_schema_of_the_snapshot() {
        let live = tempfile::tempdir().unwrap();
        let db = store(live.path());
        let snapshot = write(&db, &live.path().join("backups"), "backup").unwrap();
        open(&snapshot.join(DB))
            .unwrap()
            .pragma_update(None, "user_version", LATEST_VERSION - 1)
            .unwrap();
        let dir = killed(live.path(), 40);
        let owner = claim(dir.path(), Posture::Daemon).unwrap();

        restore(&owner, dir.path(), &snapshot).unwrap();

        let restored = dir.path().join(DB);
        assert_eq!(schema_version(&restored).unwrap(), LATEST_VERSION - 1);
        assert_eq!(rows(&restored), 1);
    }

    #[test]
    fn a_restore_on_a_new_machine_brings_everything() {
        let live = tempfile::tempdir().unwrap();
        let db = store(live.path());
        let snapshot = write(&db, &live.path().join("backups"), "backup").unwrap();
        let dir = tempfile::tempdir().unwrap();
        let owner = claim(dir.path(), Posture::Daemon).unwrap();

        restore(&owner, dir.path(), &snapshot).unwrap();

        assert_eq!(rows(&dir.path().join(DB)), 1);
        assert_eq!(fs::read(dir.path().join("password")).unwrap(), b"the owner");
        assert!(dir.path().join("secrets.json").is_file());
    }

    #[test]
    fn a_damaged_snapshot_changes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let db = store(dir.path());
        let snapshot = dir.path().join("damaged");
        fs::create_dir(&snapshot).unwrap();
        fs::write(snapshot.join(DB), "not a database").unwrap();
        let owner = claim(dir.path(), Posture::Daemon).unwrap();

        assert!(restore(&owner, dir.path(), &snapshot).is_err());
        assert!(restore(&owner, dir.path(), &dir.path().join("nowhere")).is_err());

        assert_eq!(rows(&db), 1);
    }
}
