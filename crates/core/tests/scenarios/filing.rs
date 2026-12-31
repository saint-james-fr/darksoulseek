//! M3 story 6.4: `Artist - Album/` naming and clash suffix (`filing_names_and_clashes`).

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;

use domain::{Catalog, FileId, Input, Position, ReleaseBuilder, ReleaseId, TransferId};
use dss_core::jobs::Origin;
use dss_core::library::{
    LibraryFs, NoopTagWriter, file_into_library_for_transfer, pick_album_folder, unique_file_name,
};
use dss_core::settings::Folders;
use dss_testkit::{FakeLibraryFs, FakePeer, World, release_tracks};

#[test]
fn filing_names_and_clashes() {
    let library = PathBuf::from("/music/library");
    let first = pick_album_folder(
        &library,
        "Broadcast",
        "Tender Buttons",
        ReleaseId(1),
        None,
        &HashSet::new(),
    );
    assert_eq!(first, library.join("Broadcast - Tender Buttons"));

    let mut claimed = HashSet::new();
    claimed.insert(first.clone());
    let second = pick_album_folder(
        &library,
        "Broadcast",
        "Tender Buttons",
        ReleaseId(2),
        None,
        &claimed,
    );
    assert_eq!(second, library.join("Broadcast - Tender Buttons [2]"));

    let taken = first.join("01 Track.flac");
    let clash = unique_file_name(&first, "01 Track.flac", |path| path == taken.as_path());
    assert_eq!(clash, first.join("01 Track (2).flac"));
}

/// Two pressings of one album share a folder. Until the store knows the first one's file, nothing says that the name on
/// the disk is taken.
#[test]
fn two_releases_of_one_name_filed_beside_each_other_get_a_file_each() {
    let mut w = World::new();
    w.slskd().add_peer(FakePeer::new("peer").sharing_album(
        "Broadcast - Tender Buttons",
        &["Paper Girl"],
        "flac",
    ));
    let pressings = [1001, 1002].map(|number| {
        w.sync(&release_tracks(
            number,
            "Broadcast - Tender Buttons",
            &[("1", "Paper Girl")],
        ))
    });
    for release in pressings {
        w.user().hunt(release).unwrap();
        w.run_until_idle();
    }
    for release in pressings {
        w.user().download_best(release).unwrap();
    }
    w.run_at_most(2);
    while w.poll_transfers() > 0 {}

    w.run_two_at_once();

    let [one, two] = pressings.map(|release| {
        w.view(release).tracks[0]
            .outcome
            .is_filed()
            .then(|| w.view(release).tracks[0].outcome.clone())
            .expect("filed")
    });
    assert_ne!(one, two);
    assert_eq!(w.library_files().len(), 2, "{:?}", w.library_files());
}

/// `FileTrack` + `FakeLibraryFs`: flat `Artist - Album/Title.ext` on disk.
#[test]
fn filing_names_and_clashes_on_disk() {
    let library = Arc::new(FakeLibraryFs::new());
    let tagger = NoopTagWriter;
    let folders = Folders {
        downloads: PathBuf::from("/music/downloads"),
        incomplete: PathBuf::from("/music/incomplete"),
        library: PathBuf::from("/music/library"),
        shared: None,
    };
    let release = ReleaseBuilder::new(ReleaseId(1))
        .catalog(Catalog {
            artist: "Broadcast".into(),
            title: "Tender Buttons".into(),
            ..Catalog::default()
        })
        .tracks(&["1", "2"])
        .track_title("1", "Paper Girl")
        .track_title("2", "Microscopic")
        .build()
        .unwrap();

    library
        .write_bytes(&folders.downloads.join("01 Paper Girl.flac"), b"audio")
        .expect("the first download landed");
    library
        .write_bytes(&folders.downloads.join("02 Microscopic.flac"), b"audio")
        .expect("the second download landed");

    let first = file_into_library_for_transfer(
        library.as_ref(),
        &tagger,
        &folders,
        &release,
        ReleaseId(1),
        &TransferId("1:1".into()),
        &Position("1".into()),
        "01 Paper Girl.flac",
        false,
        &HashSet::new(),
    )
    .unwrap();
    assert_eq!(
        first,
        PathBuf::from("/music/library/Broadcast - Tender Buttons/Paper Girl.flac")
    );

    let second = file_into_library_for_transfer(
        library.as_ref(),
        &tagger,
        &folders,
        &release,
        ReleaseId(1),
        &TransferId("1:2".into()),
        &Position("2".into()),
        "02 Microscopic.flac",
        false,
        &HashSet::new(),
    )
    .unwrap();
    assert_eq!(
        second,
        PathBuf::from("/music/library/Broadcast - Tender Buttons/Microscopic.flac")
    );

    assert_eq!(library.paths_under(first.parent().unwrap()).len(), 2);
}

/// Titles that differ by a number used to be filed onto one file: the second download never arrived in the library and
/// the release still said Complete.
#[test]
fn every_part_of_a_piece_is_filed() {
    let titles = ["Free Jazz (Part 1)", "Free Jazz (Part 2)", "Lonely Woman"];
    let mut world = World::new();
    world
        .slskd()
        .add_peer(FakePeer::new("flac-full").sharing_album(
            "Music\\Ornette Coleman\\Free Jazz",
            &titles,
            "flac",
        ));
    let release = world.sync(&release_tracks(
        1001,
        "Ornette Coleman - Free Jazz",
        &[("A1", titles[0]), ("B1", titles[1]), ("B2", titles[2])],
    ));
    world.user().hunt(release).unwrap();
    world.run_until_idle();
    world.user().download_best(release).unwrap();
    world.run_until_idle();

    let mut names: Vec<String> = world
        .library_files()
        .iter()
        .filter_map(|path| Some(path.file_name()?.to_string_lossy().into_owned()))
        .collect();
    names.sort();
    assert_eq!(names, titles.map(|title| format!("{title}.flac")));
}

/// A second release may adopt a file inside the first one's folder. The first one must then file its own track
/// beside it, not on it.
#[test]
fn a_download_never_shares_a_file_another_release_is_filed_on() {
    let mut world = World::new();
    world
        .slskd()
        .add_peer(FakePeer::new("flac-full").sharing_album(
            "Music\\Broadcast\\Tender Buttons",
            &["Paper Girl"],
            "flac",
        ));
    let owner = world.sync(&release_tracks(
        1001,
        "Broadcast - Tender Buttons",
        &[("A1", "Paper Girl")],
    ));
    let other = world.sync(&release_tracks(
        1002,
        "Various - Hits",
        &[("1", "Paper Girl")],
    ));
    let album = world.library_root().join("Broadcast - Tender Buttons");
    let taken = album.join("Paper Girl.flac");
    // The folder is there, so the file that cannot be found is not taken for an unplugged drive.
    std::fs::create_dir_all(&album).unwrap();
    world
        .handle(
            other,
            Input::LocalFileFiled {
                position: Position("1".into()),
                file: FileId(77),
                album_folder: world
                    .library_root()
                    .join("Hits")
                    .to_string_lossy()
                    .into_owned(),
                path: taken.to_string_lossy().into_owned(),
            },
            Origin::User,
        )
        .unwrap();

    world.user().hunt(owner).unwrap();
    world.run_until_idle();
    world.user().download_best(owner).unwrap();
    world.run_until_idle();

    assert_eq!(world.library_files(), [album.join("Paper Girl (2).flac")]);
}
