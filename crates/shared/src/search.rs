//! Searching inside files: what the page asks (`GET /api/search?root=&q=`) and gets back, and what the
//! control panel's "Searching" page shows (`GET /api/search/state`, admins only).

use crate::model::Entry;
use serde::{Deserialize, Serialize};

/// A file of the place asked about with the words in it, and the line they were found on.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct InsideHit {
    /// As a listing names it: the path inside the place.
    pub entry: Entry,
    /// The number of the line in a text file (1 is the first); 0 for a PDF or an office file, whose lines
    /// are only those of the text read from it.
    pub line: u32,
    /// The line, or the part of a long line around the first word found.
    pub text: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct InsideAnswer {
    /// Searching inside files is switched on.
    pub on: bool,
    /// The index has read every file once since the server started; before that some may be missing.
    pub ready: bool,
    pub hits: Vec<InsideHit>,
    /// There were more than were looked at: other words find fewer.
    pub more: bool,
}

/// The control panel's page.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SearchInfo {
    pub on: bool,
    /// Every file has been read once since the server started (or since it was switched on).
    pub ready: bool,
    /// Files whose text is in the index.
    pub files: u64,
    /// How much text they hold together.
    pub text_bytes: u64,
    /// What the index keeps on the server's disk.
    pub disk_bytes: u64,
    /// The most text the index takes.
    pub most_bytes: u64,
    /// Plain sentences: limits that were met, helper programs that are missing.
    pub notes: Vec<String>,
}
