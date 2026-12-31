//! Renames, and the lock on the album folder that every step on a file takes.

use std::time::Duration;

use super::*;

#[test]
fn a_rename_moves_the_file_tells_the_store_and_is_logged() {
    let mut shelf = Shelf::new(&[("A1", "Paper Girl")]);
    let old = shelf.filed("A1", "01 wrong.flac", 5);

    let new = shelf.rename("A1").expect("renamed");

    assert_eq!(new, shelf.album.join("Paper Girl.flac"));
    assert_eq!(shelf.names(), ["Paper Girl.flac"]);
    assert_eq!(shelf.filed_at("A1"), Some(new.clone()));
    let log = fs::read_to_string(&shelf.log).expect("the log");
    assert!(
        log.ends_with(&format!("\t{}\t{}\n", old.display(), new.display())),
        "{log}"
    );

    // Nothing moves the second time, so nothing is logged.
    assert_eq!(shelf.rename("A1").expect("nothing to do"), new);
    assert_eq!(shelf.logged(), 1);
}

#[test]
fn a_rename_cut_short_leaves_the_store_on_a_file_that_is_there() {
    let mut shelf = Shelf::new(&[("A1", "Paper Girl")]);
    shelf.filed("A1", "01 wrong.flac", 5);
    let new = shelf.album.join("Paper Girl.flac");

    // The app dies as soon as the new name is on the disk.
    shelf.world.block_on(async {
        let app = shelf.world.app();
        let links = app.filed_links().await.expect("the links");
        let on_disk = async {
            while !new.exists() {
                tokio::task::yield_now().await;
            }
        };
        tokio::select! {
            biased;
            () = on_disk => {}
            _ = app.rename_filed_track(shelf.release, at("A1"), &links, &shelf.log) => {}
        }
    });

    let filed = shelf.filed_at("A1").expect("still filed");
    assert!(filed.is_file(), "the store points at {}", filed.display());
}

#[test]
fn a_rename_the_store_refuses_puts_the_file_back() {
    let mut shelf = Shelf::new(&[("A1", "Paper Girl")]);
    let old = shelf.filed("A1", "01 wrong.flac", 5);
    let new = shelf.album.join("Paper Girl.flac");
    // The track lets go of its file once the new name is on the disk. The rename can still win that race; then again.
    for _ in 0..50 {
        let renamed = shelf.world.block_on(async {
            let app = shelf.world.app();
            let links = app.filed_links().await.expect("the links");
            let let_go = async {
                while !new.exists() {
                    tokio::task::yield_now().await;
                }
                let input = Input::ClearStaleFile { position: at("A1") };
                app.handle(shelf.release, input, Origin::User).await
            };
            let rename = app.rename_filed_track(shelf.release, at("A1"), &links, &shelf.log);
            let (cleared, renamed) = tokio::join!(biased; let_go, rename);
            cleared.expect("a filed track");
            renamed
        });
        let Err(error) = renamed else {
            fs::rename(&new, &old).expect("back");
            file_on(&mut shelf.world, shelf.release, "A1", &old);
            continue;
        };
        assert!(matches!(error, LocalFileError::Refused(_)), "{error}");
        assert_eq!(shelf.names(), ["01 wrong.flac"]);
        return;
    }
    unreachable!("the rename won every time");
}

#[test]
fn every_step_on_a_file_waits_for_its_album_folder() {
    let mut shelf = Shelf::new(&[("A1", "Paper Girl"), ("A2", "Tears"), ("B1", "Outro")]);
    shelf.filed("A1", "01 wrong.flac", 5);
    let kept = shelf.filed("A2", "Tears.flac", 5);
    let copy = shelf.on_disk("Tears.mp3", 5);
    let extra = shelf.on_disk("Extra.flac", 5);
    let outro = shelf.on_disk("B1 Outro.flac", 5);
    let candidate = CopyCandidate {
        path: copy,
        kept,
        why: CopyReason::LossyCopy,
    };
    let app = shelf.world.app();
    let (release, log) = (shelf.release, &shelf.log);

    shelf.world.block_on(async {
        let links = app.filed_links().await.expect("the links");
        waits(&shelf, async {
            app.rename_filed_track(release, at("A1"), &links, log)
                .await
                .map(drop)
        })
        .await;
        waits(&shelf, app.file_local_file(release, at("B1"), outro)).await;
        waits(&shelf, app.delete_untracked(extra, log)).await;
        waits(&shelf, async {
            app.delete_listed_copy(&candidate, log).await.map(drop)
        })
        .await;
    });
    assert_eq!(
        shelf.names(),
        ["B1 Outro.flac", "Paper Girl.flac", "Tears.flac"]
    );
}

/// `step` does nothing while somebody holds the album folder, and all of it afterwards.
async fn waits(shelf: &Shelf, step: impl Future<Output = Result<(), LocalFileError>>) {
    let before = shelf.names();
    let held = shelf
        .world
        .app()
        .file_locks()
        .hold_folder(&shelf.album)
        .await;
    let mut step = std::pin::pin!(step);
    let started = std::time::Instant::now();
    let a_while = async {
        while started.elapsed() < Duration::from_millis(400) {
            tokio::task::yield_now().await;
        }
    };
    tokio::select! {
        early = &mut step => unreachable!("it did not wait: {early:?}"),
        () = a_while => {}
    }
    assert_eq!(shelf.names(), before);
    drop(held);
    step.await.expect("done once the folder is free");
}

#[test]
fn a_rename_that_was_cut_short_is_finished_by_the_next_one() {
    let mut shelf = Shelf::new(&[("A1", "Paper Girl")]);
    let old = shelf.filed("A1", "01 wrong.flac", 5);
    let new = shelf.album.join("Paper Girl.flac");
    fs::hard_link(&old, &new).expect("both names, as a killed rename leaves them");

    assert_eq!(shelf.rename("A1").expect("renamed"), new);
    assert_eq!(shelf.names(), ["Paper Girl.flac"]);
}

#[test]
fn a_rename_never_takes_a_name_that_is_in_use() {
    let mut shelf = Shelf::new(&[("A1", "Paper Girl"), ("B1", "Paper Girl")]);
    let first = shelf.filed("A1", "Paper Girl.flac", 5);
    shelf.filed("B1", "02 wrong.flac", 5);
    assert_eq!(
        shelf.rename("B1").expect("renamed"),
        shelf.album.join("Paper Girl (2).flac")
    );

    // The other track's file is away for a moment: its name is still not free.
    fs::rename(&first, shelf.log.with_file_name("away.flac")).expect("away");
    let kept = shelf.rename("B1").expect("nothing to do");
    assert_eq!(kept, shelf.album.join("Paper Girl (2).flac"));
}

#[cfg(unix)]
#[test]
fn a_rename_onto_a_link_to_the_song_keeps_the_song() {
    let mut shelf = Shelf::new(&[("A1", "Paper Girl")]);
    let real = shelf.filed("A1", "01 wrong.flac", 5);
    std::os::unix::fs::symlink(&real, shelf.album.join("Paper Girl.flac")).expect("the link");

    let new = shelf.rename("A1").expect("renamed");

    assert_eq!(new, shelf.album.join("Paper Girl (2).flac"));
    assert!(new.is_file() && !new.is_symlink());
    assert_eq!(shelf.filed_at("A1"), Some(new.clone()));
    assert_eq!(shelf.rename("A1").expect("nothing to do"), new);
}

#[cfg(unix)]
#[test]
fn renaming_a_filed_link_never_replaces_the_song_behind_it() {
    let mut shelf = Shelf::new(&[("A1", "Paper Girl")]);
    let real = shelf.on_disk("Paper Girl.flac", 5);
    let link = shelf.album.join("01 wrong.flac");
    std::os::unix::fs::symlink(&real, &link).expect("the link");
    file_on(&mut shelf.world, shelf.release, "A1", &link);

    let new = shelf.rename("A1").expect("renamed");

    assert!(real.is_file() && !real.is_symlink(), "the song itself");
    assert!(new.is_symlink() && new.is_file());
    assert_eq!(shelf.rename("A1").expect("nothing to do"), new);
}

/// macOS drops such a character when it looks a name up on an HFS+ volume. Everywhere else these are two names.
#[test]
fn a_rename_the_volume_does_not_see_keeps_the_song() {
    let mut shelf = Shelf::new(&[("A1", "Paper Girl")]);
    shelf.filed("A1", "Paper\u{200e} Girl.flac", 5);

    shelf.rename("A1").expect("renamed");

    assert!(shelf.filed_at("A1").expect("filed").is_file());
    assert_eq!(shelf.names().len(), 1);
}

#[test]
fn a_rename_that_only_changes_case_or_encoding_adds_no_number() {
    let mut shelf = Shelf::new(&[("A1", "Intro Blue"), ("A2", "D\u{e9}j\u{e0} Vu")]);
    shelf.filed("A1", "intro blue.flac", 5);
    let decomposed = shelf.filed("A2", "De\u{301}ja\u{300} Vu.flac", 5);

    shelf.rename("A1").expect("renamed");
    assert!(shelf.names().contains(&"Intro Blue.flac".to_owned()));
    assert_eq!(shelf.names().len(), 2);

    assert_eq!(shelf.rename("A2").expect("nothing to do"), decomposed);
}

#[test]
fn a_rename_is_refused_when_there_is_nothing_safe_to_move() {
    let mut shelf = Shelf::new(&[("A1", "Paper Girl"), ("A2", "Microscopic")]);
    assert!(matches!(
        shelf.rename("A2"),
        Err(LocalFileError::NotFiled(_))
    ));

    let path = shelf.filed("A1", "01 wrong.flac", 5);
    shelf.filed_by_another_release(&path);
    assert!(matches!(
        shelf.rename("A1"),
        Err(LocalFileError::Referenced)
    ));
    fs::remove_file(&path).expect("gone");
    assert!(matches!(shelf.rename("A1"), Err(LocalFileError::NoFile(_))));
    assert_eq!(shelf.logged(), 0);
}
