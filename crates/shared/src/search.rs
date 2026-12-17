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
    /// Found by what it is about, not by the words (`line` and `text`: where the closest piece starts).
    #[serde(default)]
    pub by_meaning: bool,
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
    /// Search by meaning is on: the page asks once more, with `&meaning=1`, for what is found that way.
    pub meaning: bool,
    /// (Asked with `&meaning=1`.) The embedding server didn't answer, so nothing was found that way.
    pub away: bool,
}

/// A pad with the words in it, or about the same (`GET /api/search/pads?q=`, and with `&meaning=1`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PadHit {
    pub id: String,
    /// The line found, and its number (1 is the first; 0: the title).
    pub line: u32,
    pub text: String,
    #[serde(default)]
    pub by_meaning: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PadAnswer {
    pub hits: Vec<PadHit>,
    /// As in `InsideAnswer`.
    pub meaning: bool,
    pub away: bool,
}

/// The settings of search by meaning as an admin sets them. (`key` None: keep the one there is.)
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MeaningSettings {
    pub enabled: bool,
    /// The embedding server, like http://embeddings:8080/v1.
    pub url: String,
    pub model: String,
    pub key: Option<String>,
    /// What the model wants before a question and before a text ("query:", "passage:"); empty: nothing.
    pub query_prefix: String,
    pub text_prefix: String,
    /// What is kept encrypted is sent too: files of encrypted places and, with a server key, pads.
    pub encrypted: bool,
    /// A private CA's certificate (PEM, a file in the data folder), trusted besides the public CAs; empty: the
    /// ones set for sign-in, if any.
    pub ca_file: String,
}

/// The same as the page gets them: the key only as "set" or "not set".
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct MeaningView {
    pub settings: MeaningSettings,
    pub has_key: bool,
}

/// How far search by meaning is.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MeaningInfo {
    pub on: bool,
    pub files: u64,
    pub pads: u64,
    /// Files and pads still to be sent.
    pub waiting: u64,
    /// Left out because they are kept encrypted.
    pub left_files: u64,
    pub left_pads: u64,
    pub bytes: u64,
    /// Why nothing is sent now, as a sentence; empty: nothing is wrong.
    pub trouble: String,
    pub notes: Vec<String>,
    /// Which CAs the embedding server's certificate is checked against now, as a sentence.
    pub trust: String,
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
    pub meaning: MeaningInfo,
}
