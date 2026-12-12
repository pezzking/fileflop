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

/// While a collection is shown, the page names its things to the server as the place `ROOT_MARK` and the
/// collection's id, and the path `/` and the thing's id. Only reading goes this way (thumbnails, looking,
/// downloading, details); the server finds the thing in its own place and checks it there.
pub const ROOT_MARK: &str = "collection:";

/// A file or folder, as the page names it: the place (`root`) and the path inside it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Thing {
    pub root: String,
    pub path: String,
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
    /// Its id in the collection.
    pub thing: String,
    /// Where it really is: its place and its path there (as the page names them).
    pub root: String,
    pub path: String,
    /// Where it is, in words: "My files / Photos".
    pub place: String,
    /// As a list shows it; its path is "/" and the thing's id (see `ROOT_MARK`).
    pub entry: Entry,
}

/// `GET /api/collection?id=`: an open collection, only with what is there and may be seen now.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CollectionShown {
    pub id: String,
    pub name: String,
    pub items: Vec<CollectionItem>,
}

/// The name as it is kept: without spaces at the ends, and not empty or too long.
pub fn clean_name(name: &str) -> Result<String, String> {
    let n = name.trim();
    if n.is_empty() {
        return Err("Give the collection a name.".into());
    }
    if n.chars().count() > MOST_NAME_CHARS {
        return Err(format!("A collection's name can have at most {MOST_NAME_CHARS} characters."));
    }
    if n.chars().any(char::is_control) {
        return Err("A collection's name can't hold line breaks or tabs.".into());
    }
    Ok(n.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert_eq!(clean_name("  Trip  ").unwrap(), "Trip");
        assert!(clean_name("   ").is_err());
        assert!(clean_name("a\nb").is_err());
        assert!(clean_name(&"é".repeat(MOST_NAME_CHARS)).is_ok(), "characters, not bytes");
        assert!(clean_name(&"x".repeat(MOST_NAME_CHARS + 1)).is_err());
    }
}
