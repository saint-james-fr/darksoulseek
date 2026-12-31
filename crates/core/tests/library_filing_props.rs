//! P9: one on-disk file per track, no matter how many filing attempts; and a file is filed only once it is whole.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;

use domain::search::library_stem;
use domain::{Catalog, Position, ReleaseBuilder, ReleaseId, TransferId, TransferState};
use dss_core::library::{LibraryError, LibraryFs, NoopTagWriter, file_into_library_for_transfer};
use dss_core::settings::Folders;
use dss_testkit::FakeLibraryFs;
use proptest::prelude::*;

fn folders() -> Folders {
    Folders {
        downloads: PathBuf::from("/music/downloads"),
        incomplete: PathBuf::from("/music/incomplete"),
        library: PathBuf::from("/music/library"),
        shared: None,
    }
}

fn equivalent_remote() -> impl Strategy<Value = String> {
    prop_oneof![
        Just("1-01 - Free Will.flac".into()),
        Just("01 - Free Will.flac".into()),
        Just("Music\\Gil\\01 Free Will.flac".into()),
    ]
}

#[derive(Debug, Clone, Copy)]
enum Existing {
    Absent,
    Empty,
    Whole,
}

fn existing_library() -> impl Strategy<Value = Existing> {
    prop_oneof![
        Just(Existing::Absent),
        Just(Existing::Empty),
        Just(Existing::Whole)
    ]
}

/// The size the peer announced and the number of bytes that have actually landed, covering absent (0), short,
/// exact and oversized copies.
fn landed_sizes() -> impl Strategy<Value = (usize, usize)> {
    (1_usize..=4096).prop_flat_map(|announced| {
        (
            Just(announced),
            prop_oneof![
                0_usize..announced,
                Just(announced),
                announced + 1..=announced + 1024,
            ],
        )
    })
}

proptest! {
    #[test]
    fn refiling_same_track_leaves_one_library_file(
        remote_a in equivalent_remote(),
        remote_b in equivalent_remote(),
    ) {
        let release = ReleaseBuilder::new(ReleaseId(1))
            .catalog(Catalog {
                artist: "Gil Scott-Heron".into(),
                title: "Free Will".into(),
                ..Catalog::default()
            })
            .tracks(&["1"])
            .track_title("1", "Free Will")
            .build()
            .unwrap();
        let library = Arc::new(FakeLibraryFs::new());
        let tagger = NoopTagWriter;
        let position = Position("1".into());
        let artist = Some("Gil Scott-Heron");

        // The fake download is in the downloads folder for each request; filing consumes it.
        let landed = |remote: &str| {
            let name = remote.rsplit(['\\', '/']).next().unwrap_or("track.flac");
            library
                .write_bytes(&folders().downloads.join(name), b"audio")
                .expect("the download landed");
        };

        landed(&remote_a);
        file_into_library_for_transfer(
            library.as_ref(),
            &tagger,
            &folders(),
            &release,
            ReleaseId(1),
            &TransferId("1:1".into()),
            &position,
            &remote_a,
            false,
            &HashSet::new(),
        )
        .unwrap();
        landed(&remote_b);
        file_into_library_for_transfer(
            library.as_ref(),
            &tagger,
            &folders(),
            &release,
            ReleaseId(1),
            &TransferId("1:2".into()),
            &position,
            &remote_b,
            false,
            &HashSet::new(),
        )
        .unwrap();

        let album = PathBuf::from("/music/library/Gil Scott-Heron - Free Will");
        let paths = library.paths_under(album.as_path());
        prop_assert_eq!(paths.len(), 1, "P9 expects one file per track");

        let file_name = paths[0].file_name().unwrap().to_string_lossy();
        let stem = library_stem(&file_name, artist);
        prop_assert_eq!(stem, "free will");
    }

    /// Filing accepts a file only when it is whole: a zero or short download never becomes a library file, and an
    /// empty file already in the album never hides the whole download. The empty one stays: it can be a copy that is
    /// about to start.
    #[test]
    fn a_file_is_filed_only_when_it_is_whole(
        existing in existing_library(),
        (announced, landed) in landed_sizes(),
    ) {
        let mut release = ReleaseBuilder::new(ReleaseId(1))
            .catalog(Catalog {
                artist: "Gil Scott-Heron".into(),
                title: "Free Will".into(),
                ..Catalog::default()
            })
            .tracks(&["1"])
            .track_title("1", "Free Will")
            .source("peer", &["1"])
            .transfer("1:1", "1", "peer", TransferState::Completed)
            .build()
            .unwrap();
        let remote = release.sources[0].files[0].path.clone();
        release.transfers[0].remote_path.clone_from(&remote);
        release.sources[0].files[0].size = announced as u64;

        let library = Arc::new(FakeLibraryFs::new());
        let album = folders().library.join("Gil Scott-Heron - Free Will");
        let target = album.join("Free Will.flac");
        match existing {
            Existing::Absent => {}
            Existing::Empty => library.write_bytes(&target, b"").unwrap(),
            Existing::Whole => library.write_bytes(&target, b"already filed audio").unwrap(),
        }
        let staged = folders().downloads.join("rebuild-1--1/01 Free Will.flac");
        library.write_bytes(&staged, &vec![0; landed]).unwrap();

        let outcome = file_into_library_for_transfer(
            library.as_ref(),
            &NoopTagWriter,
            &folders(),
            &release,
            ReleaseId(1),
            &TransferId("1:1".into()),
            &Position("1".into()),
            &remote,
            false,
            &HashSet::new(),
        );
        let files = library.paths_under(album.as_path());

        match outcome {
            Ok(filed) => {
                let songs: Vec<_> = files
                    .iter()
                    .filter(|path| library.file_len(path) > Some(0))
                    .collect();
                prop_assert_eq!(songs, [&filed], "one library file per track");
                prop_assert_eq!(filed == target, !matches!(existing, Existing::Empty));
                let len = library.file_len(&filed).unwrap_or_default();
                prop_assert!(len > 0, "a filed track is never empty");
                if !matches!(existing, Existing::Whole) {
                    prop_assert!(
                        landed >= announced,
                        "only a whole file is filed: announced {announced}, landed {landed}"
                    );
                    prop_assert_eq!(len, landed as u64, "the whole downloaded file is filed");
                }
            }
            Err(LibraryError::DownloadMissing) => {
                prop_assert!(landed == 0 || landed < announced);
                prop_assert!(!matches!(existing, Existing::Whole));
                let expected: Vec<PathBuf> = if matches!(existing, Existing::Empty) {
                    vec![target.clone()]
                } else {
                    Vec::new()
                };
                prop_assert_eq!(&files, &expected, "no partial file reaches the library");
                prop_assert!(
                    library.file_len(&target).is_none_or(|len| len == 0),
                    "an empty file stays empty until a whole download replaces it"
                );
            }
            Err(error) => prop_assert!(false, "unexpected filing error: {error:?}"),
        }
    }
}
