//! The auto scope's filter (story 7.2, the M4 deferral): the library's own filter vocabulary, saved as settings and
//! read by every pass. Stored as JSON so the fields stay typed and one row describes the whole scope.

use serde::{Deserialize, Serialize};

use crate::release::list::{AsciiUpper, Decade, Letter, ListQuery, SortKey};
use crate::settings::{Preferences, Settings};
use domain::Scope;

/// The filter the auto stages work within. Every field is what the library list already understands, so the page can
/// offer the same controls and `auto_query` can build the same query.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AutoScope {
    /// The single-value fields are what settings written before multi-select stored. They are read once and folded
    /// into `genres`/`styles`, then never written again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub genre: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style: Option<String>,
    /// Any of these genres is enough to match.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub genres: Vec<String>,
    /// Any of these styles is enough to match.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub styles: Vec<String>,
    /// The first year of a decade; `None` for any.
    pub decade: Option<u16>,
    /// Only releases whose year is unknown.
    pub unknown_decade: bool,
    /// A first letter, or `#` for anything that is not A–Z.
    pub letter: Option<char>,
    /// Words matched as prefixes against artist and title, accents ignored.
    pub text: Option<String>,
}

impl AutoScope {
    /// Fold the old single-value settings into the multi-value ones, so one scope shape reaches the query.
    #[must_use]
    fn normalized(mut self) -> Self {
        if self.genres.is_empty() {
            self.genres.extend(self.genre.take());
        }
        if self.styles.is_empty() {
            self.styles.extend(self.style.take());
        }
        self.genre = None;
        self.style = None;
        self.genres.retain(|value| !value.trim().is_empty());
        self.styles.retain(|value| !value.trim().is_empty());
        self
    }

    /// The library query this scope means, combined with the collection/wantlist widening. A scope with no fields is
    /// the whole collection, which is the default.
    #[must_use]
    pub fn query(&self, preferences: &Preferences) -> ListQuery {
        let scope = self.clone().normalized();
        ListQuery {
            scope: Some(Scope::Collection),
            include_wantlist: preferences.auto_include_wantlist,
            // Stages filter by status; scope is the library segment only.
            status: None,
            incomplete: false,
            genre: None,
            genres: scope.genres,
            style: None,
            styles: scope.styles,
            decade: if scope.unknown_decade {
                Some(Decade::Unknown)
            } else {
                scope.decade.map(Decade::Of)
            },
            letter: scope
                .letter
                .map(|letter| AsciiUpper::new(letter).map_or(Letter::Other, Letter::Alpha)),
            text: scope.text,
            sort: SortKey::Artist,
            offset: 0,
            limit: 0,
        }
    }
}

/// The saved scope, from settings. A row that cannot be read is the whole collection: a broken filter must not stop
/// automation, and the page shows what was saved.
#[must_use]
pub fn read_scope(settings: &Settings) -> AutoScope {
    settings
        .auto_scope
        .as_deref()
        .and_then(|json| serde_json::from_str(json).ok())
        .map(AutoScope::normalized)
        .unwrap_or_default()
}

/// The settings rows that save a scope. A default scope removes the row, so "no filter" is the absence of one.
#[must_use]
pub fn scope_changes(scope: &AutoScope) -> Vec<(&'static str, Option<String>)> {
    let scope = scope.clone().normalized();
    let value = if scope == AutoScope::default() {
        None
    } else {
        serde_json::to_string(&scope).ok()
    };
    vec![("preferences.auto_scope", value)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_single_value_settings_fold_into_the_multi_fields() {
        let scope = AutoScope {
            genre: Some("Electronic".to_owned()),
            style: Some("House".to_owned()),
            ..Default::default()
        }
        .normalized();

        assert_eq!(scope.genres, ["Electronic"]);
        assert_eq!(scope.styles, ["House"]);
        assert!(scope.genre.is_none());
        assert!(scope.style.is_none());
    }

    #[test]
    fn every_library_axis_reaches_the_query() {
        let scope = AutoScope {
            genres: vec!["Electronic".to_owned(), "Jazz".to_owned()],
            styles: vec!["House".to_owned()],
            decade: Some(1990),
            unknown_decade: false,
            letter: Some('b'),
            text: Some("tender".to_owned()),
            ..Default::default()
        };
        let query = scope.query(&Preferences::default());
        assert_eq!(
            query.status, None,
            "status is a stage concern, not a scope filter"
        );
        assert_eq!(query.genres, ["Electronic", "Jazz"]);
        assert_eq!(query.styles, ["House"]);
        assert_eq!(query.decade, Some(Decade::Of(1990)));
        assert_eq!(
            query.letter,
            Some(Letter::Alpha(AsciiUpper::new('B').unwrap()))
        );
        assert_eq!(query.text.as_deref(), Some("tender"));
    }

    /// Older versions could save a pipeline status here, which starved one stage or the other.
    #[test]
    fn a_status_saved_by_an_older_version_is_ignored() {
        let conn = crate::store::open_in_memory().unwrap();
        let settings = |json: &str| {
            conn.execute(
                "INSERT OR REPLACE INTO settings (key, value) VALUES ('preferences.auto_scope', ?1)",
                [json],
            )
            .unwrap();
            crate::settings::current_settings(&conn).unwrap()
        };

        let status_only = read_scope(&settings(r#"{"status":"not_hunted"}"#));
        assert_eq!(status_only, AutoScope::default());

        let with_genre = read_scope(&settings(r#"{"status":"complete","genre":"Jazz"}"#));
        assert_eq!(
            with_genre.genres,
            ["Jazz"],
            "the rest of the row still counts"
        );
        let saved = scope_changes(&with_genre).remove(0).1;
        assert_eq!(
            saved.as_deref(),
            Some(
                r#"{"genres":["Jazz"],"decade":null,"unknownDecade":false,"letter":null,"text":null}"#
            )
        );
    }
}
