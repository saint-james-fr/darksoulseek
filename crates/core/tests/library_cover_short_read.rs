//! ffmpeg can stop at a read error, write a shorter song and still exit 0. Alone in its file: the stand-in ffmpeg is
//! set once for the whole process.
#![cfg(test)]
#![cfg(unix)]
#![expect(
    clippy::disallowed_methods,
    reason = "real files and a stand-in ffmpeg are what is under test"
)]

use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;
use std::process::Command;

use domain::{FileId, Input, Position};
use dss_core::jobs::Origin;
use dss_core::library::{cover, set_bundled_ffmpeg};
use dss_testkit::{World, release_tracks};

fn song(path: &Path, secs: u32) {
    let status = Command::new("ffmpeg")
        .args(["-v", "error", "-f", "lavfi", "-i"])
        .arg(format!("sine=frequency=440:duration={secs}"))
        .arg(path)
        .status()
        .expect("ffmpeg runs");
    assert!(status.success());
}

#[test]
fn a_cover_never_replaces_a_song_with_the_part_ffmpeg_managed_to_read() {
    let mut world = World::new();
    let release = world.sync(&release_tracks(
        2001,
        "Broadcast - Tender Buttons",
        &[("A1", "Paper Girl")],
    ));
    let album = world.library_root().join("Broadcast - Tender Buttons");
    fs::create_dir_all(&album).expect("the album");
    let path = album.join("Paper Girl.flac");
    song(&path, 12);
    fs::write(album.join("folder.jpg"), [0xFF, 0xD8, 0xFF, 0xE0, 0, 0]).expect("an image");
    world
        .handle(
            release,
            Input::LocalFileFiled {
                position: Position("A1".into()),
                file: FileId(1),
                album_folder: album.to_string_lossy().into_owned(),
                path: path.to_string_lossy().into_owned(),
            },
            Origin::User,
        )
        .expect("filed");

    let tools = tempfile::tempdir().expect("a temp dir");
    let short = tools.path().join("short.flac");
    song(&short, 4);
    // Reads (output `-`) go to the real ffmpeg; the picture check says there is none; a write gets the short song.
    let script = tools.path().join("ffmpeg");
    fs::write(
        &script,
        format!(
            "#!/bin/sh\ncase \"$*\" in *0:v*null*) exit 1;; *md5*) exec ffmpeg \"$@\";; esac\n\
             for last; do :; done\ncp '{}' \"$last\"\nexit 0\n",
            short.display()
        ),
    )
    .expect("the script");
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).expect("executable");
    set_bundled_ffmpeg(script);

    let before = fs::read(&path).expect("read");
    let outcome = world
        .block_on(cover::ensure_for_release(world.app(), release))
        .expect("the pass");

    assert_eq!(outcome.embedded, 0);
    assert_eq!(outcome.failed, 1);
    assert_eq!(fs::read(&path).expect("read"), before, "the song is whole");
}
