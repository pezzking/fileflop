//! Where the server keeps things. Everything is under one folder, `FILEFLOP_DATA` (`/data` in the image):
//!
//!   config/accounts.json   people, shared sections, mounts, the sign-in provider (secrets: readable by Fileflop only)
//!   config/settings.json   what the admin sets for everyone
//!   config/prefs/<id>.json each person's choices
//!   homes/<id>/            each person's own files
//!   pads/<id>/             each person's Scratchpad pads, with their history
//!   cache/thumbnails/      pictures made of files
//!   work/                  scratch space (uploads on their way in, zips on their way out)
//!   log/<day>.jsonl        the activity log, one file a day (see log.rs)
//!   index/                 the text of files, for searching inside them (see search.rs; Fileflop's user only)
//!   editors/<name>/        an admin's own build of a web editor, used instead of the image's (see editors.rs)
//!
//! `config`, `pads`, `cache`, `work`, `log`, `index` and `editors` are never shown as files and can't become a
//! shared section or mount.

pub use fileflop_shared::meta::{Link, Meta, Prefs, ServerSettings, TrashItem};
use std::path::{Path, PathBuf};

#[cfg(test)]
thread_local! {
    /// A test keeps everything Fileflop would write inside its own scratch folder.
    pub static TEST_ROOT: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}

/// A data folder chosen by the program itself instead of `FILEFLOP_DATA` (the picture program's scratch folder).
static OWN_DATA: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

/// From now on everything is kept in `folder`, whatever `FILEFLOP_DATA` says. Can be said once.
#[cfg_attr(not(feature = "picture"), allow(dead_code))]
pub fn keep_everything_in(folder: PathBuf) {
    let _ = OWN_DATA.set(folder);
}

/// The folder everything lives in.
pub fn data_dir() -> PathBuf {
    #[cfg(test)]
    if let Some(root) = TEST_ROOT.with(|r| r.borrow().clone()) {
        return root.join("data");
    }
    if let Some(own) = OWN_DATA.get() {
        return own.clone();
    }
    std::env::var_os("FILEFLOP_DATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("data"))
}

pub fn config_dir() -> PathBuf {
    data_dir().join("config")
}

pub fn accounts_path() -> Option<PathBuf> {
    Some(config_dir().join("accounts.json"))
}

pub fn settings_path() -> PathBuf {
    config_dir().join("settings.json")
}

/// Where the homes of people are made.
pub fn homes_dir() -> PathBuf {
    data_dir().join("homes")
}

/// Where shared sections without a folder of their own choosing are kept: each in a folder with its name.
pub fn sections_dir() -> PathBuf {
    data_dir().join("sections")
}

/// Where the pads of the Scratchpad are kept, per person.
pub fn pads_dir() -> PathBuf {
    data_dir().join("pads")
}

pub fn cache_path() -> Option<PathBuf> {
    Some(data_dir().join("cache").join("thumbnails"))
}

/// Scratch space; emptied at every start.
pub fn work_dir() -> PathBuf {
    data_dir().join("work")
}

/// The folders under the data folder that are Fileflop's own: never a section, mount or home.
pub fn own_folders() -> Vec<PathBuf> {
    let d = data_dir();
    vec![d.join("config"), d.join("pads"), d.join("cache"), d.join("work"), d.join("log"), index_dir(), editors_dir()]
}

/// Where the web editors are: each one's files in a folder of its own (plan 002). Whoever can write here
/// owns every session, so nothing of Fileflop ever writes here.
pub fn editors_dir() -> PathBuf {
    data_dir().join("editors")
}

#[cfg(test)]
thread_local! {
    /// A test's own stand-in for the image's editors folder (with TEST_ROOT set, FILEFLOP_EDITORS isn't read).
    pub static TEST_IMAGE_EDITORS: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}

/// The editors that come with the image (plan 026), read-only: `FILEFLOP_EDITORS`, set in the image to
/// `/usr/share/fileflop/editors`. Unset or empty: none. `editors_dir()` is looked at first.
pub fn image_editors_dir() -> Option<PathBuf> {
    #[cfg(test)]
    if TEST_ROOT.with(|r| r.borrow().is_some()) {
        return TEST_IMAGE_EDITORS.with(|r| r.borrow().clone());
    }
    std::env::var_os("FILEFLOP_EDITORS").filter(|v| !v.is_empty()).map(PathBuf::from)
}

/// Where the index for searching inside files is kept.
pub fn index_dir() -> PathBuf {
    data_dir().join("index")
}

fn read<T: serde::de::DeserializeOwned + Default>(path: &Path) -> T {
    std::fs::read_to_string(path).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

fn write<T: serde::Serialize>(path: &Path, value: &T) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let text = serde_json::to_string_pretty(value).map_err(|e| e.to_string())?;
    let tmp = path.with_extension("json.new");
    std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, path).map_err(|e| e.to_string())
}

pub fn load_settings() -> ServerSettings {
    read(&settings_path())
}

pub fn save_settings(s: &ServerSettings) -> Result<(), String> {
    write(&settings_path(), s)
}

fn prefs_path(user: &str) -> PathBuf {
    // Ids are made by Fileflop: letters and digits only (see accounts::new_id).
    let safe: String = user.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    config_dir().join("prefs").join(format!("{safe}.json"))
}

pub fn load_prefs(user: &str) -> Prefs {
    read(&prefs_path(user))
}

pub fn save_prefs(user: &str, p: &Prefs) -> Result<(), String> {
    write(&prefs_path(user), p)
}
