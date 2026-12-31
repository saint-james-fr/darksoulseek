//! Pairing file names with Discogs titles by what they say, never by position.

/// Folds a name for comparison: no accents, lowercase, letters and digits only, single spaces.
///
/// The port of `normalizeForMatch` in `src/import/normalize.ts`, which the legacy app used to pair file names with
/// Discogs titles. Without it `São Paulo` never matches `Sao Paulo`, which is most of a Brazilian or French collection.
///
/// Accents are folded by table rather than by a Unicode crate: Latin-1 and Latin Extended-A cover the names in a music
/// library, and one `match` beats a new dependency for a comparison helper.
#[must_use]
pub fn fold_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut space = false;
    for ch in text.chars() {
        let folded = fold_char(ch);
        if folded.is_alphanumeric() {
            if space && !out.is_empty() {
                out.push(' ');
            }
            space = false;
            out.extend(folded.to_lowercase());
        } else {
            space = true;
        }
    }
    out
}

/// The unaccented form of one character. Anything not listed is returned unchanged.
fn fold_char(ch: char) -> char {
    // Case is folded later by `to_lowercase`, so only the lowercase letters appear here.
    match ch.to_ascii_lowercase() {
        'a' => ch,
        c => match c {
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' | 'æ' => 'a',
            'ç' | 'ć' | 'č' | 'ĉ' | 'ċ' => 'c',
            'ď' | 'đ' => 'd',
            'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' => 'e',
            'ĝ' | 'ğ' | 'ġ' | 'ģ' => 'g',
            'ĥ' | 'ħ' => 'h',
            'ì' | 'í' | 'î' | 'ï' | 'ĩ' | 'ī' | 'ĭ' | 'į' | 'ı' => 'i',
            'ĵ' => 'j',
            'ķ' => 'k',
            'ĺ' | 'ļ' | 'ľ' | 'ŀ' | 'ł' => 'l',
            'ñ' | 'ń' | 'ņ' | 'ň' | 'ŉ' => 'n',
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' | 'ŏ' | 'ő' | 'ơ' | 'œ' => 'o',
            'ŕ' | 'ŗ' | 'ř' => 'r',
            'ś' | 'ŝ' | 'ş' | 'š' | 'ș' | 'ß' => 's',
            'ţ' | 'ť' | 'ŧ' | 'ț' => 't',
            'ù' | 'ú' | 'û' | 'ü' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' | 'ư' => 'u',
            'ŵ' => 'w',
            'ý' | 'ÿ' | 'ŷ' => 'y',
            'ź' | 'ż' | 'ž' => 'z',
            other => other,
        },
    }
}

/// The key a file name is compared by: its number and extension off, then folded.
///
/// The port of `fileKeyOf` in `src/discogs/tracklist-repair.ts`. A note after the title is kept — two mixes of one
/// track differ only by it, and it is the only thing telling them apart.
#[must_use]
pub fn file_key(name: &str) -> String {
    let stem = match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() && !ext.contains(' ') => stem,
        _ => name,
    };
    // A leading position: `01`, `1.`, `1-06`, `A1`, `AA2` — an optional side letter, digits, then separators. One or
    // more of these in a row, because a name can carry both a disc and a track number.
    let mut rest = stem.trim();
    loop {
        let after_side = {
            let letters = rest.chars().take_while(char::is_ascii_alphabetic).count();
            if letters > 0
                && letters <= 2
                && rest
                    .chars()
                    .nth(letters)
                    .is_some_and(|c| c.is_ascii_digit())
            {
                &rest[letters..]
            } else {
                rest
            }
        };
        let next = after_side
            .trim_start_matches(|c: char| c.is_ascii_digit())
            .trim_start_matches([' ', '-', '.', '_', ')']);
        if next.len() == rest.len() {
            break;
        }
        rest = next;
    }
    fold_text(rest)
}

/// A Discogs title's key, folded, with a leading number taken off as a file name would have.
#[must_use]
pub fn file_key_of_title(title: &str) -> String {
    let mut rest = title.trim();
    loop {
        let next = rest
            .trim_start_matches(|c: char| c.is_ascii_digit())
            .trim_start_matches([' ', '-', '.', '_', ')']);
        if next.len() == rest.len() {
            break;
        }
        rest = next;
    }
    fold_text(rest)
}

/// How many files or titles one pressing may leave unpaired. A folder missing one track is a real case; two misses
/// is another edition, and borrowing its titles would put them on the wrong tracks. Small releases are held to none.
const ALIGN_TOLERANCE: usize = 1;

fn allowed_gap(len: usize) -> usize {
    if len >= 4 { ALIGN_TOLERANCE } else { 0 }
}

/// Whether a folded file name and a folded Discogs title name the same track.
///
/// Equal, or one carries the other as a whole word at its start or its end. These files repeat the artist
/// (`CD01 01. Landslide - Hear My People`) or the album, so the title is the tail of the name; sometimes the file
/// drops a mix note, so the name is the head of the title. A short title is safe here — `fez` only matches a name
/// that ends with the word, not every name containing the letters.
pub(super) fn names_the_same(file: &str, title: &str) -> bool {
    if file.is_empty() || title.is_empty() {
        return false;
    }
    file == title || ends_with_phrase(file, title) || starts_with_phrase(title, file)
}

fn ends_with_phrase(long: &str, short: &str) -> bool {
    long.len() > short.len()
        && long.ends_with(short)
        && long[..long.len() - short.len()].ends_with(' ')
}

fn starts_with_phrase(long: &str, short: &str) -> bool {
    long.len() > short.len() && long.starts_with(short) && long[short.len()..].starts_with(' ')
}

/// Pairs each file, in its filed order, with the Discogs title that names it. `None` when this tracklist does not
/// describe this folder.
///
/// The legacy compared the whole tracklist to the whole folder as one exact sequence. This library's file names
/// carry more than the title, so a key may carry another as a whole phrase, and a longest common subsequence keeps
/// the filed order. One file and one title may go unpaired (see [`ALIGN_TOLERANCE`]); every other pair is exact
/// evidence and the rest stay `None`, so a title is never invented for a track nothing named.
#[must_use]
pub fn align_titles(titles: &[String], files: &[String]) -> Option<Vec<Option<usize>>> {
    let (n, m) = (files.len(), titles.len());
    if n == 0 || m == 0 {
        return None;
    }
    let mut dp = vec![vec![0usize; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            dp[i][j] = if names_the_same(&files[i], &titles[j]) {
                dp[i + 1][j + 1] + 1
            } else {
                dp[i + 1][j].max(dp[i][j + 1])
            };
        }
    }
    let matched = dp[0][0];
    if matched < n - allowed_gap(n) || matched < m - allowed_gap(m) {
        return None;
    }
    let mut aligned = vec![None; n];
    let (mut i, mut j) = (0, 0);
    while i < n && j < m {
        if names_the_same(&files[i], &titles[j]) && dp[i][j] == dp[i + 1][j + 1] + 1 {
            aligned[i] = Some(j);
            i += 1;
            j += 1;
        } else if dp[i + 1][j] >= dp[i][j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    Some(aligned)
}

/// [`align_titles`] in the Discogs order and in its reverse, because a record is filed in playing order while
/// Discogs lists the sides one after another. The reverse is mapped back, so indices always point into `titles`.
#[must_use]
pub fn align_titles_either_way(titles: &[String], files: &[String]) -> Option<Vec<Option<usize>>> {
    if let Some(aligned) = align_titles(titles, files) {
        return Some(aligned);
    }
    let reversed: Vec<String> = titles.iter().rev().cloned().collect();
    align_titles(&reversed, files).map(|aligned| {
        aligned
            .into_iter()
            .map(|index| index.map(|index| titles.len() - 1 - index))
            .collect()
    })
}

/// Pairs files with the titles that name them, one at a time, when the whole folder cannot be aligned.
///
/// A pairing is kept only when it is unique on both sides: one title names this file and no other file, and no
/// other title names it. A release with only some tracks filed has no sequence to align, but each file it does hold
/// can still be named by exactly one title — and when two files both fit one title (a bonus copy, a reprise) it is
/// refused rather than guessed.
#[must_use]
pub fn match_titles_by_name(titles: &[String], files: &[String]) -> Vec<Option<usize>> {
    let candidates: Vec<Vec<usize>> = files
        .iter()
        .map(|file| {
            titles
                .iter()
                .enumerate()
                .filter(|(_, title)| names_the_same(file, title))
                .map(|(index, _)| index)
                .collect()
        })
        .collect();
    (0..files.len())
        .map(|index| match candidates[index].as_slice() {
            [only] => {
                let claimed_elsewhere = candidates
                    .iter()
                    .enumerate()
                    .any(|(other, list)| other != index && list.contains(only));
                (!claimed_elsewhere).then_some(*only)
            }
            _ => None,
        })
        .collect()
}
