//! Collections: a person's own named sets of files and folders from anywhere they can see. The files stay
//! where they are. The messages between page and server and the limits; the server keeps them
//! (`crates/server/src/collections.rs`).

use crate::model::Entry;
use serde::{Deserialize, Serialize};

/// One person has at most this many collections.
pub const MOST_COLLECTIONS: usize = 200;
/// One collection holds at most this many things.
pub const MOST_THINGS: usize = 5000;
/// A collection's name has at most this many characters.
pub const MOST_NAME_CHARS: usize = 80;
/// One collection is shared with at most this many people and groups.
pub const MOST_GRANTS: usize = 100;
/// What a person is told when they try to change something through a collection shared with them (the
/// server's answer, in English; the page shows it with `look`).
pub const LOOK_ONLY: &str = crate::words::tl("This collection is shared with you to look at only. Nothing in it can be changed here.");

/// While a collection is shown, the page names its things to the server as the place `ROOT_MARK` and the
/// collection's id, and the path `/` and the thing's id (and, inside a folder of it, the path below that
/// folder: `/<thing>/Photos/a.jpg`). Only reading goes this way (thumbnails, looking, downloading, details);
/// the server finds the thing in its own place and checks it there. A collection someone shared with the
/// person is named the same way: the server finds the thing as its owner sees it.
pub const ROOT_MARK: &str = "collection:";

/// A file or folder, as the page names it: the place (`root`) and the path inside it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Thing {
    pub root: String,
    pub path: String,
}

/// Someone a collection is shared with: a person (by sign-in name) or a group (by id); `name` as shown.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CollectionGrant {
    pub person: String,
    pub group: String,
    pub name: String,
}

/// One collection in the side list.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CollectionView {
    pub id: String,
    pub name: String,
    /// How many things it holds, as kept (something gone elsewhere is only left out when it is opened).
    pub count: usize,
    /// When the list was asked about one thing (`root` and `path`): it is in this collection.
    #[serde(default)]
    pub has: bool,
    /// Someone else's collection shared with this person: its owner's name as shown. Empty: the person's own.
    #[serde(default)]
    pub from: String,
    /// The person's own collection: whom it is shared with (groups first, then people).
    #[serde(default)]
    pub shared_with: Vec<CollectionGrant>,
}

impl CollectionView {
    /// Someone else's, shared with this person to look at.
    pub fn lent(&self) -> bool {
        !self.from.is_empty()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum CollectionOp {
    /// A new collection, with these things in it (none is fine).
    Make { name: String, things: Vec<Thing> },
    Rename { id: String, name: String },
    /// The collection goes; the files stay where they are.
    Remove { id: String },
    Add { id: String, things: Vec<Thing> },
    /// Takes things out by their ids in the collection (`CollectionItem::thing`).
    TakeOut { id: String, things: Vec<String> },
    /// Whom the owner's collection is shared with, to look at: those named have it, everyone else who had
    /// it loses it. Only `person` or `group` of each is read.
    Share { id: String, grants: Vec<CollectionGrant> },
    /// Takes a collection someone shared out of this person's list (the owner keeps it).
    Leave { id: String },
}

/// The answer to a `CollectionOp`: what to say, the collection it was about, and the person's collections now.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CollectionDone {
    pub text: String,
    pub id: String,
    pub list: Vec<CollectionView>,
}

/// One thing of an open collection.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CollectionItem {
    /// Its id in the collection (empty for what is inside a folder of it).
    pub thing: String,
    /// Where it really is: its place and its path there (as the page names them). Empty in a collection
    /// shared with the person: where the owner keeps it isn't told.
    pub root: String,
    pub path: String,
    /// Where it is, in words: "My files / Photos" (empty in a collection shared with the person).
    pub place: String,
    /// As a list shows it; its path is "/" and the thing's id (see `ROOT_MARK`).
    pub entry: Entry,
}

/// `GET /api/collection?id=&path=`: an open collection, only with what is there and may be seen now; with
/// `path` (`/<thing>/...`), what is in that folder of it.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CollectionShown {
    pub id: String,
    pub name: String,
    pub items: Vec<CollectionItem>,
    /// Someone else's collection shared with this person: its owner's name as shown.
    #[serde(default)]
    pub from: String,
    /// The folder of the collection shown (`/<thing>/...`); empty: the collection's own list.
    #[serde(default)]
    pub inside: String,
    /// The names of the folders on the way to `inside`, the thing's own first.
    #[serde(default)]
    pub trail: Vec<String>,
}

/// The name as it is kept: without spaces at the ends, and not empty or too long.
pub fn clean_name(name: &str) -> Result<String, String> {
    let n = name.trim();
    if n.is_empty() {
        return Err(crate::words::t("Give the collection a name.").into());
    }
    if n.chars().count() > MOST_NAME_CHARS {
        return Err(crate::words::tf("A collection's name can have at most {n} characters.", &[("n", &MOST_NAME_CHARS)]));
    }
    if n.chars().any(char::is_control) {
        return Err(crate::words::t("A collection's name can't hold line breaks or tabs.").into());
    }
    Ok(n.to_string())
}

/// Splits what the page shows of a collection (`Place::Collection` on the page) into the collection's id and
/// the folder of it inside (`/<thing>/...`, or empty).
pub fn split_key(key: &str) -> (&str, &str) {
    match key.find('/') {
        Some(i) => (&key[..i], &key[i..]),
        None => (key, ""),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys() {
        assert_eq!(split_key("k1"), ("k1", ""));
        assert_eq!(split_key("k1/t2/Photos"), ("k1", "/t2/Photos"));
    }

    #[test]
    fn views_kept_before_still_load() {
        let v: CollectionView = serde_json::from_str(r#"{"id":"k1","name":"Trip","count":2}"#).unwrap();
        assert!(!v.lent() && v.shared_with.is_empty());
        let s: CollectionShown = serde_json::from_str(r#"{"id":"k1","name":"Trip","items":[]}"#).unwrap();
        assert!(s.from.is_empty() && s.inside.is_empty() && s.trail.is_empty());
    }

    #[test]
    fn names() {
        assert_eq!(clean_name("  Trip  ").unwrap(), "Trip");
        assert!(clean_name("   ").is_err());
        assert!(clean_name("a\nb").is_err());
        assert!(clean_name(&"é".repeat(MOST_NAME_CHARS)).is_ok(), "characters, not bytes");
        assert!(clean_name(&"x".repeat(MOST_NAME_CHARS + 1)).is_err());
    }
}
