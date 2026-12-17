//! How files are shown to people who haven't chosen it themselves: the admin's defaults for everyone
//! (`ServerSettings::start`), and the rule for who follows them. A person follows each default until they
//! change that very setting; what they chose is noted with their choices (`Prefs::own`).

use crate::meta::Prefs;
use crate::model::SortKey;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// The defaults an admin sets (the control panel's page "View defaults"), named as in `Prefs`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Start {
    pub details: bool,
    pub details_auto: bool,
    pub grid: bool,
    pub columns: bool,
    pub sort_key: SortKey,
    pub sort_ascending: bool,
    pub col_size: bool,
    pub col_kind: bool,
    pub col_changed: bool,
    pub col_rating: bool,
    pub col_created: bool,
    pub col_made_by: bool,
    pub col_changed_by: bool,
    pub col_tags: bool,
    pub col_ending: bool,
    pub show_hidden: bool,
    pub side: bool,
}

impl Default for Start {
    fn default() -> Self {
        Start::of(&Prefs::default())
    }
}

/// What is chosen as one: someone who changes one part of a group has chosen the group.
pub const GROUPS: [&str; 6] = ["details", "view", "sort", "columns", "hidden", "side"];

impl Start {
    pub fn of(p: &Prefs) -> Start {
        Start {
            details: p.details,
            details_auto: p.details_auto,
            grid: p.grid,
            columns: p.columns,
            sort_key: p.sort_key,
            sort_ascending: p.sort_ascending,
            col_size: p.col_size,
            col_kind: p.col_kind,
            col_changed: p.col_changed,
            col_rating: p.col_rating,
            col_created: p.col_created,
            col_made_by: p.col_made_by,
            col_changed_by: p.col_changed_by,
            col_tags: p.col_tags,
            col_ending: p.col_ending,
            show_hidden: p.show_hidden,
            side: p.side,
        }
    }

    fn put(&self, group: &str, p: &mut Prefs) {
        match group {
            "details" => (p.details, p.details_auto) = (self.details, self.details_auto),
            "view" => (p.grid, p.columns) = (self.grid, self.columns),
            "sort" => (p.sort_key, p.sort_ascending) = (self.sort_key, self.sort_ascending),
            "columns" => {
                (p.col_size, p.col_kind, p.col_changed, p.col_rating) = (self.col_size, self.col_kind, self.col_changed, self.col_rating);
                (p.col_created, p.col_made_by, p.col_changed_by, p.col_tags, p.col_ending) = (self.col_created, self.col_made_by, self.col_changed_by, self.col_tags, self.col_ending);
            }
            "hidden" => p.show_hidden = self.show_hidden,
            "side" => p.side = self.side,
            _ => {}
        }
    }

    /// The groups in which `self` and `other` differ.
    pub fn differs(&self, other: &Start) -> BTreeSet<String> {
        let mut with = Prefs::default();
        for g in GROUPS {
            self.put(g, &mut with);
        }
        GROUPS
            .into_iter()
            .filter(|g| {
                let mut p = with.clone();
                other.put(g, &mut p);
                Start::of(&p) != *self
            })
            .map(String::from)
            .collect()
    }
}

/// What a person sees: their own choices, and the admin's defaults for the rest. Choices kept before this
/// was noted (`own` None): whatever differs from Fileflop's own defaults was chosen.
pub fn with_start(mut p: Prefs, start: &Start) -> Prefs {
    let own = p.own.take().unwrap_or_else(|| Start::of(&p).differs(&Start::default()));
    for g in GROUPS.into_iter().filter(|g| !own.contains(*g)) {
        start.put(g, &mut p);
    }
    p.own = Some(own);
    p
}

/// `now`, to be kept, with what the person chose since they were handed `given`.
pub fn chosen(now: &Prefs, given: &Prefs) -> Prefs {
    let mut own = given.own.clone().unwrap_or_default();
    own.extend(Start::of(now).differs(&Start::of(given)));
    Prefs { own: Some(own), ..now.clone() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn people_follow_the_defaults_until_they_choose() {
        let always = Start { details_auto: false, show_hidden: true, ..Start::default() };
        // Nothing chosen yet.
        let p = with_start(Prefs::default(), &always);
        assert!(!p.details_auto && p.show_hidden && p.own.as_ref().unwrap().is_empty());
        // Something else is changed (the zoom): still following, also when the default changes again.
        let kept = chosen(&Prefs { zoom: 1.25, ..p.clone() }, &p);
        let later = with_start(kept, &Start { details: false, ..Start::default() });
        assert!(later.zoom == 1.25 && !later.details && !later.show_hidden);
        // Chosen otherwise: kept, whatever the admin sets; the rest still follows.
        let mine = chosen(&Prefs { details: false, ..p.clone() }, &p);
        let seen = with_start(mine.clone(), &always);
        assert!(!seen.details && seen.show_hidden);
        assert_eq!(seen.own.as_ref().unwrap().iter().collect::<Vec<_>>(), ["details"]);
        // Back to what it was: still the person's own choice from then on.
        let back = chosen(&Prefs { details: true, details_auto: false, ..seen.clone() }, &seen);
        assert!(with_start(back, &Start { details: false, ..Start::default() }).details);
    }

    #[test]
    fn the_new_columns_are_a_default_and_a_width_is_no_choice_of_one() {
        let p = with_start(Prefs::default(), &Start::default());
        // A width pulled: still following the admin's columns.
        let mut pulled = p.clone();
        pulled.list_widths.insert("size".into(), 200.0);
        pulled.details_width = 500.0;
        pulled.columns_width = 300.0;
        let kept = chosen(&pulled, &p);
        assert!(kept.own.as_ref().unwrap().is_empty(), "a width is no choice of a default");
        let seen = with_start(kept, &Start { col_tags: true, col_created: true, ..Start::default() });
        assert!(seen.col_tags && seen.col_created && seen.list_widths["size"] == 200.0);
        // A new column switched on by the person: the columns are theirs from then on.
        let mine = chosen(&Prefs { col_ending: true, ..p.clone() }, &p);
        assert_eq!(mine.own.as_ref().unwrap().iter().collect::<Vec<_>>(), ["columns"]);
        let seen = with_start(mine, &Start { col_tags: true, ..Start::default() });
        assert!(seen.col_ending && !seen.col_tags);
        // Defaults kept before there were these columns still load, with them off.
        let old: Start = serde_json::from_str(r#"{"col_rating":true}"#).unwrap();
        assert!(old.col_rating && !old.col_created && !old.col_made_by && !old.col_changed_by && !old.col_tags && !old.col_ending);
    }

    #[test]
    fn choices_of_before_are_kept() {
        let old: Prefs = serde_json::from_str(r#"{"theme":"moss","grid":true,"sort_key":"Name","sort_ascending":true,"show_hidden":false,"details":true}"#).unwrap();
        assert!(old.own.is_none());
        let p = with_start(old, &Start { grid: false, columns: true, show_hidden: true, ..Start::default() });
        assert!(p.grid && !p.columns, "tiles were chosen");
        assert!(p.show_hidden, "never touched: follows");
        assert!(serde_json::from_str::<Start>("{}").unwrap() == Start::default());
    }
}
