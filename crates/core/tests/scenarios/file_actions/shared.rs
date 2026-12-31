//! Two tracks on one file, which a version before 2.6 could store.

use dss_core::library::audit::AuditClass;

use super::*;

/// One file with `positions` filed on it.
fn filed_on_one(shelf: &mut Shelf, positions: &[&str], name: &str) -> PathBuf {
    let path = shelf.on_disk(name, 5);
    for position in positions {
        file_on(&mut shelf.world, shelf.release, position, &path);
    }
    path
}

#[test]
fn a_shared_file_goes_with_its_last_track_only() {
    let mut shelf = Shelf::new(&[("A1", "Intro"), ("B1", "Intro"), ("C1", "Intro")]);
    let path = filed_on_one(&mut shelf, &["A1", "B1", "C1"], "Intro.flac");
    let (world, app, log) = (&shelf.world, shelf.world.app(), &shelf.log);

    let deleted = world.block_on(app.delete_filed_track(shelf.release, at("A1"), log));
    assert!(!deleted.expect("the filing goes"), "but not the file");
    world
        .block_on(app.remove_track(shelf.release, at("B1"), log))
        .expect("the row goes");
    assert!(path.exists());
    assert_eq!(shelf.filed_at("A1"), None);
    assert_eq!(shelf.filed_at("C1"), Some(path.clone()));
    assert_eq!(shelf.logged(), 0, "other apps still find the file");

    let deleted = world.block_on(app.delete_filed_track(shelf.release, at("C1"), log));
    assert!(deleted.expect("the last one"));
    assert!(!path.exists());
    assert_eq!(shelf.logged(), 1);
}

#[test]
fn deleting_the_files_of_a_release_keeps_the_one_another_release_uses() {
    let mut shelf = Shelf::new(&[("A1", "Intro"), ("A2", "Outro")]);
    let shared = shelf.filed("A1", "Intro.flac", 5);
    let own = shelf.filed("A2", "Outro.flac", 5);
    shelf.filed_by_another_release(&shared);

    let deleted = shelf.world.block_on(
        shelf
            .world
            .app()
            .delete_release_files(shelf.release, &shelf.log),
    );

    assert_eq!(deleted.expect("both filings go"), 1);
    assert!(shared.exists() && !own.exists());
    assert_eq!((shelf.filed_at("A1"), shelf.filed_at("A2")), (None, None));
}

#[test]
fn a_shared_file_is_neither_renamed_nor_tagged_until_one_track_has_it() {
    let mut shelf = Shelf::new(&[("A1", "Intro"), ("B1", "Outro")]);
    let path = filed_on_one(&mut shelf, &["A1", "B1"], "whose.flac");
    let before = fs::read(&path).expect("read");
    let tag = |shelf: &Shelf, position| {
        shelf.world.block_on(
            shelf
                .world
                .app()
                .write_track_tags(shelf.release, at(position)),
        )
    };

    for position in ["A1", "B1"] {
        assert!(matches!(
            shelf.rename(position),
            Err(LocalFileError::Referenced)
        ));
        assert!(matches!(
            tag(&shelf, position),
            Err(LocalFileError::Referenced)
        ));
    }
    assert_eq!(fs::read(&path).expect("read"), before);

    // The user says that it is B1.
    shelf
        .world
        .block_on(shelf.world.app().clear_stale_filed(shelf.release, at("A1")))
        .expect("the file stays with the other track");
    assert_eq!(shelf.filed_at("A1"), None);
    tag(&shelf, "B1").expect("one track, one title");
    shelf.rename("B1").expect("and one name");
    assert_eq!(shelf.filed_at("B1"), Some(shelf.album.join("Outro.flac")));
    let again = shelf
        .world
        .block_on(shelf.world.app().clear_stale_filed(shelf.release, at("B1")));
    assert!(matches!(again, Err(LocalFileError::NotAllowed(_))));
}

#[test]
fn a_scan_names_the_tracks_of_a_shared_file_and_plans_nothing_for_it() {
    let mut shelf = Shelf::new(&[("A1", "Paper Girl"), ("1", "Paper Girl"), ("B1", "Tears")]);
    let path = filed_on_one(&mut shelf, &["A1", "B1"], "Paper Girl.flac");
    shelf.filed_by_another_release(&path);
    // Each looks like a copy of A1, whose file may well be the song of B1.
    let lossy = shelf.on_disk("A1 Paper Girl.mp3", 5);
    assert_eq!(shelf.scan().plan.deletions(), 0);
    let refused = shelf.delete_listed(&lossy, &path);
    assert!(matches!(refused, Err(LocalFileError::NotAllowed(_))));
    fs::remove_file(&lossy).expect("the test is done with it");
    let copy = shelf.filed("1", "01 Paper Girl.flac", 5);

    let found = shelf.scan();

    let shared: Vec<Vec<_>> = found
        .shared
        .iter()
        .map(|tracks| {
            tracks
                .iter()
                .map(|track| (track.release.0, track.position.as_str()))
                .collect()
        })
        .collect();
    assert_eq!(
        shared,
        [[(1, "A1"), (1, "B1"), (2, "9")]],
        "each track is named, whatever its release"
    );
    assert_eq!(found.duplicates, []);
    assert_eq!(found.plan.deletions(), 0);
    assert!(found.audit.rows.iter().all(|row| row.position == "1"));
    let planned = found.plan.releases.iter().flat_map(|one| &one.changes);
    assert_eq!(
        planned.map(|change| &change.path).collect::<Vec<_>>(),
        [&copy]
    );

    for (keeper, gone) in [(&path, &copy), (&copy, &path)] {
        let refused = shelf.drop_copy(keeper, gone);
        assert!(matches!(refused, Err(LocalFileError::Referenced)));
        assert!(gone.exists());
    }
}

#[test]
fn a_file_that_is_gone_is_missing_not_shared() {
    let mut shelf = Shelf::new(&[("A1", "Intro"), ("B1", "Outro"), ("C1", "Coda")]);
    let path = filed_on_one(&mut shelf, &["A1", "B1"], "Intro.flac");
    shelf.filed("C1", "Coda.flac", 5);
    fs::remove_file(&path).expect("gone");

    let found = shelf.scan();

    assert_eq!(found.shared, Vec::<Vec<_>>::new());
    assert_eq!(found.audit.count(AuditClass::MissingFile), 2);
}
