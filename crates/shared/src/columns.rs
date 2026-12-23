//! The list's columns beyond name, size, type, rating and changed, and the widths people pull: of the
//! list's columns (`Prefs::list_widths`), of the columns view (`Prefs::columns_width`) and of the details
//! pane (`Prefs::details_width`). The rules are here so the server tidies what it keeps the same way the
//! page draws it. What the server tells about the files of one folder for the columns "Created", "Created by"
//! and "Changed by" is `About` (`GET /api/list/about`).

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// A column of the list is never narrower or wider than this.
pub const LIST_LEAST: f32 = 60.0;
pub const LIST_MOST: f32 = 420.0;
/// The rating's five circles need this much.
pub const RATING_LEAST: f32 = 72.0;
/// The columns view's columns (as many as a window holds; the small-window rule still wins).
pub const COLUMNS_LEAST: f32 = 160.0;
pub const COLUMNS_MOST: f32 = 520.0;
/// The details pane at the right.
pub const DETAILS_USUAL: f32 = 300.0;
pub const DETAILS_LEAST: f32 = 280.0;
pub const DETAILS_MOST: f32 = 640.0;
/// At most this many widths are kept, and a column's id is at most this long.
pub const MOST_KEPT: usize = 64;
const LONGEST_ID: usize = 120;

/// The ids of the list's columns (fields of one's own have "set id/field id", which holds a `/`).
pub const SIZE: &str = "size";
pub const KIND: &str = "kind";
pub const ENDING: &str = "ending";
pub const RATING: &str = "rating";
pub const CHANGED: &str = "changed";
pub const CREATED: &str = "created";
pub const MADE_BY: &str = "made_by";
pub const CHANGED_BY: &str = "changed_by";
pub const TAGS: &str = "tags";

/// How wide a column is when the person hasn't pulled it.
pub fn usual(id: &str) -> f32 {
    match id {
        SIZE => 92.0,
        KIND | CHANGED | CREATED | TAGS => 150.0,
        ENDING => 80.0,
        RATING => 100.0,
        MADE_BY | CHANGED_BY => 130.0,
        _ => 120.0,
    }
}

/// The least a column may be.
pub fn least(id: &str) -> f32 {
    if id == RATING {
        RATING_LEAST
    } else {
        LIST_LEAST
    }
}

/// A width as stored, made one that can be used: None when it is no number at all.
pub fn list_width(id: &str, w: f32) -> Option<f32> {
    w.is_finite().then(|| w.clamp(least(id), LIST_MOST))
}

/// A column's width: the person's own, or the usual one.
pub fn width_of(widths: &BTreeMap<String, f32>, id: &str) -> f32 {
    widths.get(id).and_then(|w| list_width(id, *w)).unwrap_or_else(|| usual(id))
}

/// The widths as kept: numbers only, clamped, at most `MOST_KEPT`, ids not too long.
pub fn cleaned(widths: &BTreeMap<String, f32>) -> BTreeMap<String, f32> {
    widths.iter().filter(|(id, _)| !id.is_empty() && id.len() <= LONGEST_ID).filter_map(|(id, w)| list_width(id, *w).map(|w| (id.clone(), w))).take(MOST_KEPT).collect()
}

/// The columns view's width as kept: 0 is the usual one.
pub fn columns_width(w: f32) -> f32 {
    if w.is_finite() && w > 0.0 {
        w.clamp(COLUMNS_LEAST, COLUMNS_MOST)
    } else {
        0.0
    }
}

/// The details pane's width as kept.
pub fn details_width(w: f32) -> f32 {
    if w.is_finite() {
        w.clamp(DETAILS_LEAST, DETAILS_MOST)
    } else {
        DETAILS_USUAL
    }
}

/// The details pane's width in a window: the person's, no more than leaves the files `leaves`
/// of `room`, and never less than its least.
pub fn details_in(w: f32, room: f32, leaves: f32) -> f32 {
    details_width(w).min(room - leaves).max(DETAILS_LEAST)
}

/// What the server tells about one thing of a folder for the list's columns.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct About {
    /// As the listing names it.
    pub path: PathBuf,
    /// When it was made (seconds since 1970): noted when it was made through Fileflop, else the file system's
    /// own time; 0: not known.
    #[serde(default)]
    pub created: u64,
    /// Who made it and who changed it last, through Fileflop (`authors.rs`); None: not known.
    #[serde(default)]
    pub made_by: Option<String>,
    #[serde(default)]
    pub changed_by: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn widths_are_clamped_and_tidied() {
        assert_eq!(list_width(SIZE, 10.0), Some(LIST_LEAST));
        assert_eq!(list_width(SIZE, 9000.0), Some(LIST_MOST));
        assert_eq!(list_width(RATING, 60.0), Some(RATING_LEAST), "room for the five circles");
        assert_eq!(list_width(SIZE, f32::NAN), None);
        let mut kept = BTreeMap::new();
        kept.insert(SIZE.to_string(), 5.0);
        kept.insert(TAGS.to_string(), f32::INFINITY);
        kept.insert("x".repeat(500), 100.0);
        kept.insert(String::new(), 100.0);
        kept.insert("set/field".to_string(), 200.0);
        let c = cleaned(&kept);
        assert_eq!(c.len(), 2);
        assert_eq!(c[SIZE], LIST_LEAST);
        assert_eq!(c["set/field"], 200.0);
        let many: BTreeMap<String, f32> = (0..500).map(|i| (format!("c{i}"), 100.0)).collect();
        assert_eq!(cleaned(&many).len(), MOST_KEPT);
        assert_eq!(width_of(&BTreeMap::new(), CHANGED), 150.0, "not pulled: the usual width");
        assert_eq!(width_of(&kept, SIZE), LIST_LEAST);
    }

    #[test]
    fn the_details_pane_keeps_the_files_their_room() {
        assert_eq!(details_width(100.0), DETAILS_LEAST);
        assert_eq!(details_width(5000.0), DETAILS_MOST);
        assert_eq!(details_width(f32::NAN), DETAILS_USUAL);
        assert_eq!(details_in(600.0, 1400.0, 440.0), 600.0);
        assert_eq!(details_in(600.0, 900.0, 440.0), 460.0, "the files keep their least room");
        assert_eq!(details_in(600.0, 600.0, 440.0), DETAILS_LEAST, "never less than its least");
        assert_eq!(columns_width(0.0), 0.0);
        assert_eq!(columns_width(-3.0), 0.0);
        assert_eq!(columns_width(50.0), COLUMNS_LEAST);
        assert_eq!(columns_width(9000.0), COLUMNS_MOST);
    }
}

/// One directory snapshot for the browser when author or creation columns are needed.
#[derive(Serialize, Deserialize)]
pub struct Listing {
    pub entries: Vec<crate::model::Entry>,
    pub about: Vec<About>,
}

#[derive(Default, Serialize, Deserialize)]
pub struct Page {
    pub entries: Vec<crate::model::Entry>,
    pub about: Option<Vec<About>>,
    pub next: Option<String>,
    pub append: bool,
}
