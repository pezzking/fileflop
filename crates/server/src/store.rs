//! Where the server keeps things. Everything is under one folder, `FILEFLOP_DATA` (`/data` in the image):
//!
//!   config/accounts.json   people, shared sections, mounts, the sign-in provider (secrets: readable by Fileflop only)
//!   config/settings.json   what the admin sets for everyone
//!   config/prefs/<id>.json each person's choices
//!   config/prefs/<id>.secret.json  the default password of their encrypted downloads (readable by Fileflop only)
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

/// The room on the disk the data folder is on; None when it can't be told (or the storage doesn't say).
pub fn disk() -> Option<fileflop_shared::api::Disk> {
    disk_of(&data_dir())
}

/// The room on the disk a folder is on (a section or mount may be on another disk than the data folder).
pub fn disk_of(folder: &Path) -> Option<fileflop_shared::api::Disk> {
    #[cfg(not(unix))]
    let _ = folder;
    #[cfg(unix)]
    {
        let s = rustix::fs::statvfs(folder).ok()?;
        Some(fileflop_shared::api::Disk { free: s.f_bavail * s.f_frsize, total: s.f_blocks * s.f_frsize }).filter(|d| d.total > 0)
    }
    #[cfg(not(unix))]
    None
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

/// The bytes of uploads in pieces that aren't finished yet (upload_pieces.rs); kept over a restart.
pub fn parts_dir() -> PathBuf {
    data_dir().join("parts")
}

/// The folders under the data folder that are Fileflop's own: never a section, mount or home.
pub fn own_folders() -> Vec<PathBuf> {
    let d = data_dir();
    vec![d.join("config"), d.join("pads"), d.join("cache"), d.join("work"), d.join("log"), index_dir(), editors_dir(), parts_dir()]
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

/// The crafts' command-line programs (`<craft>-cli`), which agents work inside documents with (plan 061):
/// `FILEFLOP_CRAFTS`, set in the image to `/usr/share/fileflop/crafts`. Unset or empty: none.
pub fn crafts_dir() -> Option<PathBuf> {
    std::env::var_os("FILEFLOP_CRAFTS").filter(|v| !v.is_empty()).map(PathBuf::from)
}

/// Where the index for searching inside files is kept.
pub fn index_dir() -> PathBuf {
    data_dir().join("index")
}

// ───────────────────────── Fileflop's own small files ─────────────────────────
//
// The notes of a place, its comments, a person's collections, the settings and choices: each one JSON file,
// loaded, changed and written whole. A file that is there and can't be read (the disk, a hand edit, an
// encryption key that isn't given) is never written over: the change is refused and the log says which file.
// Kept sealed when the server has a key (sealed.rs, "what Fileflop keeps itself").

/// What a JSON file of Fileflop's own holds. No file: the empty value. An error when it is there and can't
/// be read or doesn't hold what is written there.
pub fn own_json<T: serde::de::DeserializeOwned + Default>(path: &Path) -> Result<T, String> {
    match crate::sealed::own_text_checked(path)? {
        None => Ok(T::default()),
        Some(t) => serde_json::from_str(&t).map_err(|e| format!("it doesn't hold what Fileflop writes there ({e})")),
    }
}

/// Writes a JSON file of Fileflop's own whole: beside it first, then in its place.
pub fn write_own_json<T: serde::Serialize>(path: &Path, value: &T) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let text = serde_json::to_string_pretty(value).map_err(|e| e.to_string())?;
    crate::sealed::own_write(path, text.as_bytes())
}

/// What a person is told when a file of Fileflop's own can't be read, so a change is refused.
pub fn unreadable(what: &str) -> String {
    format!("{what} can't be read now, so nothing was changed. They were left as they are; the server's log says which file it is.")
}

/// Loads a JSON file of Fileflop's own, lets `change` change it, and writes it when `change` says it changed
/// something: one change to the file at a time. Refused, without calling `change`, when the file is there
/// and can't be read. `what`: the words for what is in it ("The comments here").
pub fn change_own_json<T, R>(path: &Path, what: &str, change: impl FnOnce(&mut T) -> (bool, R)) -> Result<R, String>
where
    T: serde::de::DeserializeOwned + serde::Serialize + Default,
{
    let _one = lock_file(path);
    let mut value: T = own_json(path).map_err(|e| {
        eprintln!("fileflop: {} {e}; it is left as it is and nothing is written over it", path.display());
        unreadable(what)
    })?;
    let (changed, out) = change(&mut value);
    if changed {
        write_own_json(path, &value).map_err(|e| {
            eprintln!("fileflop: {} couldn't be written: {e}", path.display());
            format!("{what} couldn't be saved: {e}")
        })?;
    }
    Ok(out)
}

/// Is `key` the item `rel` or something inside it? ("Old" holds "Old/a.txt", not "Older".)
pub fn within(key: &str, rel: &str) -> bool {
    key == rel || (!rel.is_empty() && key.strip_prefix(rel).is_some_and(|r| r.starts_with('/')))
}

/// The files being changed now, by their real path, and the bell rung when one is free again.
static BUSY: std::sync::Mutex<Vec<PathBuf>> = std::sync::Mutex::new(Vec::new());
static FREED: std::sync::Condvar = std::sync::Condvar::new();

/// Held while one of Fileflop's own files is being changed: changes to the same file wait for each other,
/// changes to other files (another person's notes) don't. When two are needed (the notes and then the
/// comments of a place), they are always taken in the same order, so two requests never wait on each other.
pub struct FileLock(PathBuf);

impl Drop for FileLock {
    fn drop(&mut self) {
        let mut busy = BUSY.lock().unwrap_or_else(|e| e.into_inner());
        busy.retain(|p| *p != self.0);
        FREED.notify_all();
    }
}

/// Waits until nobody else changes the file at `path` (by its real path), and holds it.
pub fn lock_file(path: &Path) -> FileLock {
    let key = crate::accounts::real(path);
    let mut busy = BUSY.lock().unwrap_or_else(|e| e.into_inner());
    while busy.contains(&key) {
        busy = FREED.wait(busy).unwrap_or_else(|e| e.into_inner());
    }
    busy.push(key.clone());
    FileLock(key)
}

/// The settings couldn't be read when the server started: until it starts again, they aren't written (that
/// would put what is in memory, the defaults, over them).
/// (By the file's path: each test has a data folder of its own.)
static SETTINGS_UNREAD: std::sync::Mutex<Vec<PathBuf>> = std::sync::Mutex::new(Vec::new());

fn read<T: serde::de::DeserializeOwned + Default>(path: &Path) -> T {
    own_json(path).unwrap_or_else(|e| {
        eprintln!("fileflop: {} {e}; it is left as it is", path.display());
        T::default()
    })
}

/// Written only when what is there now can be read (or nothing is there): never over a file that can't be.
fn write<T: serde::Serialize + serde::de::DeserializeOwned + Default>(path: &Path, value: &T) -> Result<(), String> {
    let _one = lock_file(path);
    if let Err(e) = own_json::<T>(path) {
        eprintln!("fileflop: {} {e}; it is left as it is and nothing is written over it", path.display());
        return Err(format!("What is kept in {} can't be read now, so it wasn't written over. The server's log says more.", path.file_name().unwrap_or_default().to_string_lossy()));
    }
    write_own_json(path, value)
}

pub fn load_settings() -> ServerSettings {
    match own_json(&settings_path()) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("fileflop: the settings in {} {e}. The server goes on with the defaults and doesn't write over the file; mend or remove it and start the server again.", settings_path().display());
            SETTINGS_UNREAD.lock().unwrap_or_else(|e| e.into_inner()).push(settings_path());
            ServerSettings::default()
        }
    }
}

pub fn save_settings(s: &ServerSettings) -> Result<(), String> {
    if SETTINGS_UNREAD.lock().unwrap_or_else(|e| e.into_inner()).contains(&settings_path()) {
        return Err("The server's settings file couldn't be read when it started, so it isn't written over. The server's log says which file it is; start the server again once it is mended or removed.".into());
    }
    write(&settings_path(), s)
}

fn prefs_path(user: &str) -> PathBuf {
    // Ids are made by Fileflop: letters and digits only (see accounts::new_id).
    let safe: String = user.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    config_dir().join("prefs").join(format!("{safe}.json"))
}

/// A person's choices, with whether they have a default password for encrypted downloads (never the
/// password itself).
pub fn load_prefs(user: &str) -> Prefs {
    let mut p: Prefs = read(&prefs_path(user));
    p.zip_password_set = zip_password(user).is_some();
    p
}

/// The same as the person sees them: the admin's defaults where they haven't chosen themselves.
pub fn prefs_for(user: &str, start: &fileflop_shared::start::Start) -> Prefs {
    fileflop_shared::start::with_start(load_prefs(user), start)
}

/// Everyone of `users` follows the admin's defaults again. Gives how many choices couldn't be changed.
pub fn forget_own(users: &[String]) -> usize {
    let one = |u: &String| if prefs_path(u).exists() { save_prefs(u, &Prefs { own: Some(Default::default()), ..load_prefs(u) }) } else { Ok(()) };
    users.iter().filter(|u| one(u).is_err()).count()
}

/// Keeps a person's choices as the page sent them; the default password is not among them and stays.
pub fn save_prefs(user: &str, p: &Prefs) -> Result<(), String> {
    write(&prefs_path(user), &Prefs { zip_password_set: false, ..p.clone() })
}

/// Where a person's default password for encrypted downloads is kept: a file of its own, beside their
/// choices but never sent with them.
fn secret_path(user: &str) -> PathBuf {
    let safe: String = user.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    config_dir().join("prefs").join(format!("{safe}.secret.json"))
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct Secret {
    zip_password: String,
}

/// The person's default password for encrypted downloads, when they set one.
pub fn zip_password(user: &str) -> Option<String> {
    let s: Secret = read(&secret_path(user));
    Some(s.zip_password).filter(|p| !p.is_empty())
}

/// Sets (or with None removes) the person's default password. The file is readable by Fileflop only.
pub fn set_zip_password(user: &str, password: Option<&str>) -> Result<(), String> {
    let path = secret_path(user);
    let Some(password) = password else {
        return match std::fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err("The password couldn't be removed.".into()),
            _ => Ok(()),
        };
    };
    // (Errors say nothing of what was being written.)
    let failed = |_| "The password couldn't be kept.".to_string();
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(failed)?;
    }
    let text = serde_json::to_string(&Secret { zip_password: password.to_string() }).map_err(|_| "The password couldn't be kept.".to_string())?;
    let text = crate::sealed::own_bytes(&path, text.as_bytes()).map_err(|_| "The password couldn't be kept.".to_string())?;
    let tmp = path.with_extension("json.new");
    {
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut f = options.open(&tmp).map_err(failed)?;
        std::io::Write::write_all(&mut f, &text).map_err(failed)?;
    }
    std::fs::rename(&tmp, &path).map_err(failed)
}
