//! What the control panel's Encryption page is told and can ask: the key, each place with what a check
//! found there, and the work that encrypts or decrypts what is already there or moves it to a new key.

use serde::{Deserialize, Serialize};

/// How the server stands with its key.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum KeyState {
    /// No key was given: nothing is encrypted.
    #[default]
    None,
    Given,
    /// A key was given, but not the one files were encrypted with before: nothing is encrypted with it.
    Wrong,
}

/// What a check found in one place (or among Fileflop's own files).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EncCounts {
    pub readable: u64,
    pub encrypted: u64,
    /// Encrypted with an earlier key the server still has.
    pub earlier: u64,
    /// Encrypted files the server can't open (another key, damaged, or not encrypted by Fileflop at all).
    pub stuck: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EncPlace {
    pub id: String,
    pub name: String,
    /// "Own storage", "Section" or "Storage".
    pub kind: String,
    /// New files are encrypted here.
    pub encrypt: bool,
    /// Not any more, but encrypted files here are still opened.
    pub was: bool,
    /// It can't be reached now.
    pub away: bool,
    /// The storage its folder is inside (its name), for a section on a mounted folder; empty: none.
    pub inside: String,
    /// It is encrypted because the place it is inside is (that place's name); its own switch says nothing then.
    pub by: String,
    /// Why the switch can't be changed here ("Set by the environment: …"); empty: it can.
    pub locked: String,
    /// FTP, S3 or SMB storage: files are encrypted as they are stored, but nothing there can be checked,
    /// encrypted afterwards or moved to a new key from here.
    pub remote: bool,
    pub counts: Option<EncCounts>,
    /// Some of the files that can't be opened, as people see them.
    pub stuck: Vec<String>,
    /// What is in this place, one by one: each person's own files, each section kept there.
    pub parts: Vec<EncPart>,
}

/// One person's own files, or one section, inside a place.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EncPart {
    pub name: String,
    /// "My files", "Former folder" or "Section".
    pub kind: String,
    /// A person's files that are encrypted because the storage they are in is (its name), not by Users' switch.
    pub by: String,
    pub counts: Option<EncCounts>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum EncWork {
    Check,
    Encrypt,
    Decrypt,
    NewKey,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EncJob {
    pub work: EncWork,
    /// The place it is at (empty: Fileflop's own files).
    pub place: String,
    pub done: u64,
    /// How many there are to do, by the last check (0: not known).
    #[serde(default)]
    pub total: u64,
    pub failed: u64,
    pub stopping: bool,
}

/// `GET /api/encryption` (admins).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EncryptionInfo {
    pub key: KeyState,
    /// Earlier keys were given too (`FILEFLOP_ENCRYPTION_OLD_KEY_FILES`).
    pub earlier_given: bool,
    /// The key changed, and files of the key of before may still be here.
    pub earlier_needed: bool,
    /// Everything was checked since this server started, and no file of an earlier key was found.
    pub earlier_clear: bool,
    /// … and that key isn't given: those files can't be opened.
    pub earlier_missing: bool,
    pub places: Vec<EncPlace>,
    /// Fileflop's own files (accounts, settings, notes, pads, small pictures, words for searching).
    pub own: Option<EncCounts>,
    pub job: Option<EncJob>,
    /// How the last work ended.
    pub said: String,
    /// When everything was last checked (seconds since 1970).
    pub checked: Option<u64>,
}

/// `AdminOp::Encryption`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum EncOp {
    /// Looks at every file's first bytes, everywhere.
    Check,
    /// Encrypts the readable files of a place where new files are encrypted.
    Encrypt { place: String },
    /// Makes the encrypted files of a place readable again, where new files are no longer encrypted.
    Decrypt { place: String },
    /// Moves every file of an earlier key to the key of now.
    NewKey,
    /// New files in a place are encrypted from now on, or no longer (what was encrypted is still opened).
    Switch { place: String, on: bool },
    Stop,
}
