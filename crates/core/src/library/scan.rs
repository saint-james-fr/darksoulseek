//! The library scan: one pass over the filed tracks and the folders they live in.
//!
//! Every file is read once and every folder is classified once. The rows the page shows, the plan a bulk apply may run
//! and the report a person reads are all made from that one answer, so they cannot disagree. No song is changed: the
//! scan only removes the hidden scratch files a killed rewrite left beside them.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use domain::ReleaseId;

use crate::App;
use crate::settings::read_settings;
use crate::store::StoreError;

use super::audit::{AuditReport, IdentityRead, audit, read_identity};
use super::identity::behind_links;
use super::local_file::{LocalFileError, path_inside_library};
use super::present::{file_names, missing_but_present};
use super::report::{MissingButPresent, ReleaseReport, RunReport, TagChange, tag_change};
use super::rewrite::sweep;
use super::tags::patch_for_track;
use super::tools::{
    Duplicates, ExtraCopyFolder, FiledTrack, OrphanFolder, by_folder, catalog_of, duplicates,
    missing_tracks_by_release, orphan_folders, scan_folder_with,
};
use super::unlink::library_is_there;
use super::workers::each_file;

/// What one scan found.
#[derive(Debug, Default)]
pub struct LibraryScan {
    pub audit: AuditReport,
    /// Tracks the store calls missing whose files are in the release's folder.
    pub missing_on_disk: Vec<MissingButPresent>,
    /// Files no track is filed on: the release of their folder, the folder, the file.
    pub untracked: Vec<(ReleaseId, PathBuf, PathBuf)>,
    pub extra_copies: Vec<(ReleaseId, ExtraCopyFolder)>,
    pub duplicates: Vec<Duplicates>,
    /// Files that several tracks are filed on, with those tracks: the user says which one it is.
    pub shared: Vec<Vec<FiledTrack>>,
    pub orphan_folders: Vec<OrphanFolder>,
    /// What a bulk apply would do.
    pub plan: RunReport,
}

/// Which half of the pass a progress tick counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScanPhase {
    Files,
    Folders,
}

/// The wanted tracks each release misses, as `(position, title)`.
type MissingTracks = HashMap<ReleaseId, Vec<(String, String)>>;

impl App {
    /// Scans the library, or one release of it. `None` when `stopped` said so before the end: half a scan is nothing to
    /// act on.
    ///
    /// Refused while the library folder is away: every file would look missing. It is asked again at the end, because
    /// a drive can go while its files are read.
    pub async fn scan_library(
        &self,
        release: Option<ReleaseId>,
        stopped: impl Fn() -> bool + Send + Sync + 'static,
        on_progress: impl Fn(ScanPhase, u32, u32) + Send + Sync + 'static,
    ) -> Result<Option<LibraryScan>, LocalFileError> {
        let (missing, folders) = self
            .read(move |conn| {
                let folders = read_settings(conn)?.folders;
                Ok::<_, StoreError>((missing_tracks_by_release(conn)?, folders))
            })
            .await?;
        let (mut tracks, mut shared) = self.filed_and_shared().await?;
        let in_scope = move |track: &FiledTrack| release.is_none_or(|only| track.release == only);
        tracks.retain(in_scope);
        shared.retain(|of| of.iter().any(in_scope));
        let root = folders.map(|folders| folders.library);
        let now = SystemTime::UNIX_EPOCH
            + Duration::from_millis(u64::try_from(self.clock().now().0).unwrap_or_default());
        tokio::task::spawn_blocking(move || {
            let away = || {
                root.clone()
                    .filter(|root| !tracks.is_empty() && !library_is_there(root))
            };
            if let Some(root) = away() {
                return Err(LocalFileError::LibraryUnavailable(root));
            }
            // One release's tracks say nothing about the folders of the others.
            let orphans_of = root.as_deref().filter(|_| release.is_none());
            let scan = scan(&tracks, &missing, orphans_of, &stopped, &on_progress)
                .map(|found| LibraryScan { shared, ..found });
            if let Some(root) = away() {
                return Err(LocalFileError::LibraryUnavailable(root));
            }
            if let (Some(_), Some(root)) = (&scan, &root) {
                for (folder, _) in by_folder(&tracks) {
                    if path_inside_library(&folder, root) {
                        sweep(&folder, now);
                    }
                }
            }
            Ok(scan)
        })
        .await
        .map_err(|error| LocalFileError::Blocking(error.to_string()))?
    }
}

fn scan(
    tracks: &[FiledTrack],
    missing: &MissingTracks,
    orphans_of: Option<&Path>,
    stopped: &(dyn Fn() -> bool + Sync),
    on_progress: &(dyn Fn(ScanPhase, u32, u32) + Sync),
) -> Option<LibraryScan> {
    let reads = each_file(
        tracks,
        stopped,
        &|done, total| on_progress(ScanPhase::Files, done, total),
        |track| {
            let read = read_identity(&track.path);
            let change = retag_change(track, &read);
            (read, change)
        },
    );
    if stopped() {
        return None;
    }
    let mut changes: HashMap<&Path, TagChange> = HashMap::new();
    let audit = audit(tracks.iter().zip(reads).map(|(track, read)| {
        let (read, change) = read.unwrap_or((IdentityRead::Unreadable, None));
        changes.extend(change.map(|change| (track.path.as_path(), change)));
        (track, read)
    }));

    let behind_links = behind_links(tracks.iter().map(|track| track.path.as_path()));
    let folders = by_folder(tracks);
    let total = u32::try_from(folders.len()).unwrap_or(u32::MAX);
    let mut found = LibraryScan {
        audit,
        plan: RunReport {
            files_scanned: tracks.len(),
            folders_scanned: folders.len(),
            ..RunReport::default()
        },
        ..LibraryScan::default()
    };
    for (index, (folder, known)) in folders.into_iter().enumerate() {
        if stopped() {
            return None;
        }
        on_progress(
            ScanPhase::Folders,
            u32::try_from(index).unwrap_or(u32::MAX),
            total,
        );
        // A folder is one release's by construction.
        let Some(first) = known.first() else {
            continue;
        };
        let release = first.release;
        let scan = scan_folder_with(&folder, &known, &behind_links);
        // Only the tracks the folder really holds a file for: a missing track without one is just not downloaded.
        let present = missing.get(&release).map_or_else(Vec::new, |missing| {
            missing_but_present(release, &folder, missing, &file_names(&scan.untracked))
        });
        let entry = ReleaseReport {
            artist: first.artist.clone(),
            title: first.album.clone(),
            changes: known
                .iter()
                .filter_map(|track| changes.remove(track.path.as_path()))
                .collect(),
            candidates: scan.candidates,
            extra_copies: scan.extra_copies.clone(),
            missing_on_disk: present.clone(),
        };
        if !entry.is_empty() {
            found.plan.releases.push(entry);
        }
        let claimed: HashSet<PathBuf> = present.iter().map(|entry| entry.path.clone()).collect();
        found.missing_on_disk.extend(present);
        found.untracked.extend(
            scan.untracked
                .into_iter()
                .filter(|path| !claimed.contains(path))
                .map(|path| (release, folder.clone(), path)),
        );
        found
            .extra_copies
            .extend(scan.extra_copies.map(|extra| (release, extra)));
    }
    found
        .plan
        .releases
        .sort_by_key(|entry| (entry.artist.to_lowercase(), entry.title.to_lowercase()));

    found.duplicates = duplicates(tracks);
    if let Some(library) = orphans_of {
        found.orphan_folders = orphan_folders(library, tracks, stopped);
    }
    (!stopped()).then_some(found)
}

/// What a retag would change in the file. Nothing when it cannot be read: a file that is gone has no tags to fix.
///
/// Nothing either when this app wrote its tags and the file was not touched since. Some formats cannot hold every field,
/// and comparing them would offer the same change after every pass.
fn retag_change(track: &FiledTrack, read: &IdentityRead) -> Option<TagChange> {
    let IdentityRead::Tags(current) = read else {
        return None;
    };
    if track.shared || track.already_tagged() {
        return None;
    }
    let patch = patch_for_track(
        &track.artist,
        &track.album,
        &catalog_of(track),
        &track.position,
        &track.title,
    );
    tag_change(track.path.clone(), current, &patch)
}

#[cfg(test)]
mod tests {
    #![expect(
        clippy::disallowed_methods,
        reason = "the test writes real files, because reading them once is what is under test"
    )]

    use std::fs;
    use std::sync::Mutex;

    use domain::FileId;

    use super::*;
    use crate::library::{FileTagWriter, TagWriter as _};

    const PEER_FLAC: &[u8] = include_bytes!("../../tests/fixtures/tags/peer.flac");

    struct Library(tempfile::TempDir);

    impl Library {
        fn new() -> Self {
            Self(tempfile::tempdir().expect("a temp dir"))
        }

        fn file(&self, name: &str) -> PathBuf {
            let path = self.0.path().join(name);
            fs::create_dir_all(path.parent().expect("a folder")).expect("the folder");
            fs::write(&path, PEER_FLAC).expect("the file");
            path
        }

        fn track(&self, name: &str, title: &str) -> FiledTrack {
            FiledTrack {
                release: ReleaseId(7),
                file: FileId(1),
                path: self.file(name),
                artist: "Broadcast".into(),
                album: "Tender Buttons".into(),
                title: title.into(),
                position: "A1".into(),
                same_title_at: Vec::new(),
                shared: false,
                year: None,
                genres: vec!["Electronic".into()],
                styles: Vec::new(),
                label: None,
                catalog_number: None,
                tagged_size: None,
                tagged_at: None,
            }
        }

        fn scan(&self, tracks: &[FiledTrack], missing: &[(&str, &str)]) -> LibraryScan {
            let missing = missing
                .iter()
                .map(|(position, title)| ((*position).to_owned(), (*title).to_owned()))
                .collect();
            scan(
                tracks,
                &HashMap::from([(ReleaseId(7), missing)]),
                Some(self.0.path()),
                &|| false,
                &|_, _, _| {},
            )
            .expect("nobody stopped it")
        }
    }

    #[test]
    fn a_stop_ends_the_scan_in_either_half() {
        let library = Library::new();
        let tracks = [
            library.track("One/Paper Girl.flac", "Paper Girl"),
            library.track("Two/Tears.flac", "Tears"),
        ];
        for half in [ScanPhase::Files, ScanPhase::Folders] {
            let ticks = Mutex::new(Vec::new());
            let found = scan(
                &tracks,
                &HashMap::new(),
                None,
                &|| ticks.lock().expect("ticks").contains(&half),
                &|phase, _, _| ticks.lock().expect("ticks").push(phase),
            );
            assert!(found.is_none(), "stopped in {half:?}");
            let ticks = ticks.into_inner().expect("ticks");
            let folders = ticks.iter().filter(|phase| **phase == ScanPhase::Folders);
            assert_eq!(folders.count(), usize::from(half == ScanPhase::Folders));
        }
    }

    #[test]
    fn a_missing_track_whose_file_is_there_is_told_once() {
        let library = Library::new();
        let tracks = [library.track("Album/One.flac", "One")];
        let two = library.file("Album/02 Two.flac");
        let other = library.file("Album/Other.flac");

        // Only track 2 has a file; track 3 is simply not downloaded.
        let found = library.scan(&tracks, &[("A2", "Two"), ("A3", "Three")]);

        assert_eq!(found.missing_on_disk.len(), 1);
        assert_eq!(found.missing_on_disk[0].path, two);
        assert_eq!(found.plan.releases.len(), 1);
        assert_eq!(
            found.plan.releases[0].missing_on_disk,
            found.missing_on_disk
        );
        let untracked: Vec<_> = found.untracked.into_iter().map(|(.., path)| path).collect();
        assert_eq!(untracked, [other], "a file is in one list only");
    }

    #[test]
    fn a_folder_that_holds_an_album_twice_is_in_the_report_too() {
        let library = Library::new();
        let track = library.track("Album/One.flac", "One");
        FileTagWriter
            .apply(&track.path, &patch(&track))
            .expect("tagged");
        for number in 1..=3 {
            library.file(&format!("Album/Copy {number}.flac"));
        }

        let found = library.scan(&[track], &[]);

        assert_eq!(found.extra_copies.len(), 1);
        assert_eq!(found.plan.releases.len(), 1);
        assert_eq!(
            found.plan.releases[0].extra_copies.as_ref(),
            Some(&found.extra_copies[0].1)
        );
    }

    #[test]
    fn a_release_with_nothing_to_change_is_left_out_of_the_plan() {
        let library = Library::new();
        let track = library.track("Album/One.flac", "One");
        assert_eq!(
            library
                .scan(std::slice::from_ref(&track), &[])
                .plan
                .tag_changes(),
            1,
            "a file this app never tagged is compared"
        );
        FileTagWriter
            .apply(&track.path, &patch(&track))
            .expect("tagged");

        let plan = library.scan(&[track], &[]).plan;

        assert!(plan.releases.is_empty(), "{:?}", plan.releases);
        assert_eq!(plan.folders_scanned, 1, "but it was scanned");
    }

    #[test]
    fn a_file_this_app_tagged_is_left_out_until_something_changes_it() {
        let library = Library::new();
        let mut track = library.track("Album/One.flac", "One");
        let size = i64::try_from(PEER_FLAC.len()).expect("small");
        let planned = |track: &FiledTrack| {
            library
                .scan(std::slice::from_ref(track), &[])
                .plan
                .tag_changes()
        };

        track.tagged_size = Some(size);
        track.tagged_at = Some(i64::MAX);
        assert_eq!(planned(&track), 0, "unchanged since the write");

        track.tagged_size = Some(size - 1);
        assert_eq!(planned(&track), 1, "another size");

        // An editor that reuses the padding keeps the size.
        track.tagged_size = Some(size);
        track.tagged_at = Some(1);
        assert_eq!(planned(&track), 1, "a later change");
    }

    fn patch(track: &FiledTrack) -> crate::library::TagPatch {
        patch_for_track(
            &track.artist,
            &track.album,
            &catalog_of(track),
            &track.position,
            &track.title,
        )
    }
}
