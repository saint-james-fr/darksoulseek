//! Pairing file names with Discogs titles.
//!
//! The pairing is the legacy strategy from `src/discogs/tracklist-repair.ts`: compare file NAMES, never positions, and
//! borrow titles from another pressing of the same master when an edition has only numbers.
#![cfg(test)]

/// Folding is what lets a file name be compared with a Discogs title: without it `São Paulo` never matches
/// `Sao Paulo`, which is most of a Brazilian or French collection.
#[test]
fn folding_ignores_accents_case_and_punctuation() {
    use dss_core::library::track_title::fold_text;
    assert_eq!(fold_text("São Paulo"), "sao paulo");
    assert_eq!(fold_text("SAO PAULO"), "sao paulo");
    assert_eq!(fold_text("Corazón"), "corazon");
    assert_eq!(
        fold_text("Jean-Michel  Jean-Louis"),
        "jean michel jean louis"
    );
    assert_eq!(fold_text("Bémbé Ségué"), "bembe segue");
    assert_eq!(fold_text("  "), "");
}

/// The key a file name is compared by: its position and extension removed, the rest folded.
#[test]
fn a_file_name_key_drops_the_position_and_the_extension() {
    use dss_core::library::track_title::file_key;
    assert_eq!(file_key("02 - Body and Soul.flac"), "body and soul");
    assert_eq!(file_key("1-06 Easing.flac"), "easing");
    assert_eq!(file_key("A1 - Soul Village.flac"), "soul village");
    assert_eq!(file_key("05 São Paulo.flac"), "sao paulo");
}

/// The note after a title tells two mixes apart, so the key keeps it. Dropping it would pair a mix with its edit.
#[test]
fn a_mix_note_stays_in_the_key() {
    use dss_core::library::track_title::file_key;
    assert_ne!(
        file_key("07 - Empty Faces (single version).flac"),
        file_key("06 - Empty Faces.flac")
    );
    assert!(file_key("07 - Empty Faces (single version).flac").contains("single version"));
}

/// The pairing this library needs: a file name that repeats the artist, or drops a mix note, still names its title.
#[test]
fn a_release_is_paired_with_its_files_by_name() {
    use dss_core::library::track_title::{align_titles, file_key, file_key_of_title};
    let names = [
        "CD01 01. Landslide - Hear My People.flac",
        "CD01 07. Les Gammas - Fez.flac",
        "02 - Body and Soul.flac",
    ];
    let files: Vec<String> = names.iter().map(|name| file_key(name)).collect();
    let titles: Vec<String> = ["Hear My People", "Fez", "Body and Soul (Original Mix)"]
        .iter()
        .map(|title| file_key_of_title(title))
        .collect();

    assert_eq!(
        align_titles(&titles, &files),
        Some(vec![Some(0), Some(1), Some(2)]),
        "the artist prefix and the mix note do not hide the title"
    );
}

/// A record is filed in playing order while Discogs lists the sides one after another.
#[test]
fn the_pairing_is_tried_in_both_directions() {
    use dss_core::library::track_title::{align_titles_either_way, file_key, file_key_of_title};
    let files: Vec<String> = ["03 - Three.flac", "02 - Two.flac", "01 - One.flac"]
        .iter()
        .map(|name| file_key(name))
        .collect();
    let titles: Vec<String> = ["One", "Two", "Three"]
        .iter()
        .map(|title| file_key_of_title(title))
        .collect();

    assert_eq!(
        align_titles_either_way(&titles, &files),
        Some(vec![Some(2), Some(1), Some(0)])
    );
}

/// Another edition with the same number of tracks names none of these files, so nothing is borrowed from it.
#[test]
fn another_edition_with_other_titles_is_refused() {
    use dss_core::library::track_title::{align_titles_either_way, file_key, file_key_of_title};
    let files: Vec<String> = ["01 - One.flac", "02 - Two.flac", "03 - Three.flac"]
        .iter()
        .map(|name| file_key(name))
        .collect();
    let titles: Vec<String> = ["Alpha", "Beta", "Gamma"]
        .iter()
        .map(|title| file_key_of_title(title))
        .collect();

    assert_eq!(align_titles_either_way(&titles, &files), None);
}

/// A folder missing one track is still recognisable: its three named files pair, the fourth stays alone.
#[test]
fn one_unpaired_file_is_tolerated_and_two_are_not() {
    use dss_core::library::track_title::{align_titles, file_key, file_key_of_title};
    let files: Vec<String> = [
        "01 - One.flac",
        "02 - Two.flac",
        "03 - Three.flac",
        "04 - Bonus.flac",
    ]
    .iter()
    .map(|name| file_key(name))
    .collect();
    let titles: Vec<String> = ["One", "Two", "Three"]
        .iter()
        .map(|title| file_key_of_title(title))
        .collect();

    assert_eq!(
        align_titles(&titles, &files),
        Some(vec![Some(0), Some(1), Some(2), None])
    );

    let smaller: Vec<String> = ["One", "Two"]
        .iter()
        .map(|title| file_key_of_title(title))
        .collect();
    assert_eq!(
        align_titles(&smaller, &files),
        None,
        "two unknown files is another edition"
    );
}

/// A title that is a whole word only at the end of a name matches; one that merely shares letters does not.
#[test]
fn a_short_title_matches_a_word_not_a_substring() {
    use dss_core::library::track_title::{align_titles, file_key, file_key_of_title};
    let files: Vec<String> = ["01 - Stone.flac"]
        .iter()
        .map(|name| file_key(name))
        .collect();
    let one: Vec<String> = ["One"]
        .iter()
        .map(|title| file_key_of_title(title))
        .collect();
    assert_eq!(align_titles(&one, &files), None);

    let fez: Vec<String> = ["Fez"]
        .iter()
        .map(|title| file_key_of_title(title))
        .collect();
    let fez_file: Vec<String> = ["07 - Les Gammas - Fez.flac"]
        .iter()
        .map(|name| file_key(name))
        .collect();
    assert_eq!(align_titles(&fez, &fez_file), Some(vec![Some(0)]));
}

/// A release with only some tracks filed has no sequence to align, but each file it holds can still be named.
#[test]
fn a_partial_folder_is_paired_one_file_at_a_time() {
    use dss_core::library::track_title::{file_key, file_key_of_title, match_titles_by_name};
    let files: Vec<String> = ["01 Climax V 1.1.flac"]
        .iter()
        .map(|name| file_key(name))
        .collect();
    let titles: Vec<String> = ["Climax V 1.1", "Radio"]
        .iter()
        .map(|title| file_key_of_title(title))
        .collect();

    assert_eq!(
        match_titles_by_name(&titles, &files),
        vec![Some(0)],
        "the one file that is there is named by the one title that fits"
    );
}

/// Two files both fitting one title is ambiguous: neither is changed.
#[test]
fn two_files_for_one_title_are_left_alone() {
    use dss_core::library::track_title::{file_key, file_key_of_title, match_titles_by_name};
    let files: Vec<String> = [
        "01 - Complete Worries.flac",
        "02 - Someone - Complete Worries.flac",
    ]
    .iter()
    .map(|name| file_key(name))
    .collect();
    let titles: Vec<String> = ["Complete Worries"]
        .iter()
        .map(|title| file_key_of_title(title))
        .collect();

    assert_eq!(match_titles_by_name(&titles, &files), vec![None, None]);
}
