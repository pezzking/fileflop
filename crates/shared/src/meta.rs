//! What Fileflop remembers: each person's choices, the server's settings, and the notes about files
//! (stars, tags, notes, links, the trash), kept per folder.

use crate::model::SortKey;
#[cfg(not(target_arch = "wasm32"))]
use crate::model::OWN_DIR;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
#[cfg(not(target_arch = "wasm32"))]
use std::path::{Path, PathBuf};

/// One person's choices: how things look. Kept by the server, so they follow the person to any browser.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    /// "auto", "fileflop-night", "fileflop-day", or the id of one of the fifteen themes.
    pub theme: String,
    /// The files as tiles (`view()` says which of the three ways is chosen).
    pub grid: bool,
    /// The files as columns, one per folder along the way (wins over `grid`; kept apart from it so that
    /// choices stored before there were columns still read as they were).
    pub columns: bool,
    pub sort_key: SortKey,
    pub sort_ascending: bool,
    pub show_hidden: bool,
    pub details: bool,
    /// The details panel shows only while something is selected (when `details` is on).
    pub details_auto: bool,
    /// The side list is shown (a small window has its own button for it).
    pub side: bool,
    /// The Scratchpad's list of pads is shown beside the pad.
    pub pads_list: bool,
    /// The Scratchpad is shown beside the files (at the right), `pads_split_width` wide.
    pub pads_split: bool,
    pub pads_split_width: f32,
    /// The colour a person gave a pad (by the pad's id): 1 to 6, see the page's `pad_color`.
    pub pad_colors: std::collections::BTreeMap<String, u8>,
    /// A text file that is looked at takes the whole width of the window, not a column in its middle.
    pub text_wide: bool,
    /// Its long lines: 0 as fits the kind of file (prose wraps, code doesn't), 1 always wrap, 2 never.
    pub text_wrap: u8,
    /// A pad's long lines go on over several rows; off, the text scrolls sideways.
    pub pads_wrap: bool,
    /// The size of a pad's text: 0 small, 1 normal, 2 large (`pad_text_size`).
    pub pads_size: u8,
    /// A pad's text is shown as Markdown beside it (or instead of it, in a narrow space).
    pub pads_preview: bool,
    /// How big the whole page is drawn: 1.0 is 100 %. Kept between `ZOOM_MIN` and `ZOOM_MAX`.
    pub zoom: f32,
    /// Which columns the list shows beside the name (a narrow window may still leave some out).
    pub col_size: bool,
    pub col_kind: bool,
    pub col_changed: bool,
    pub col_rating: bool,
    /// More columns, off at first (`crate::columns`): when the file was made, who made it and who changed it
    /// last (through Fileflop), its tags, the ending of its name.
    pub col_created: bool,
    pub col_made_by: bool,
    pub col_changed_by: bool,
    pub col_tags: bool,
    pub col_ending: bool,
    /// The widths the person pulled the list's columns to, by the column's id (`crate::columns`); what
    /// isn't here has its usual width.
    pub list_widths: BTreeMap<String, f32>,
    /// The width of the columns view's columns the person pulled; 0: the usual one.
    pub columns_width: f32,
    /// The width of the details pane at the right (`crate::columns::details_width`).
    pub details_width: f32,
    /// Which mails the person wants: a folder shared with them, a comment on their files, their account
    /// ending soon.
    pub mail_shared: bool,
    pub mail_comments: bool,
    pub mail_ending: bool,
    /// Fields of one's own shown as columns of the list ("set id/field id", see `fields::column_id`).
    pub col_fields: Vec<String>,
    /// When the person's downloads from the page are encrypted (AES-256 zip files).
    pub encrypt: EncryptDownloads,
    /// The person has a default password for encrypted downloads. Only the server sets this: the password
    /// itself is never sent to the page (it is set and removed with `POST /api/prefs/zip-password`).
    pub zip_password_set: bool,
    /// What is starred is listed under "Starred" in the side list.
    pub starred_open: bool,
    /// The order the person put the rows of their side list in: ids of places, collections and the fixed
    /// rows (see `crate::order`). What isn't named keeps its usual place after the rows that are.
    pub side_order: Vec<String>,
    /// The rows of the side list that are not shown (ids from `crate::start::SIDE_ROWS`). Each row follows the
    /// admin's default until the person switches that very row (`own`, group "row:<id>").
    pub side_hidden: BTreeSet<String>,
    /// Which of the settings an admin has defaults for the person chose themselves (see `start.rs`). None:
    /// kept before this was noted.
    pub own: Option<BTreeSet<String>>,
    /// The language the person chose ("nl"); empty: this Fileflop's default. One that is no longer available
    /// is kept, and the default shown instead (`words::shown`).
    pub lang: String,
}

/// When a person's downloads are encrypted: delivered as a zip file whose files are AES-256 encrypted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum EncryptDownloads {
    /// Only when asked for ("Download encrypted…").
    #[default]
    Never,
    /// Every download first asks: as it is, or encrypted.
    Ask,
    /// Folders, and several things downloaded at once, always.
    Zips,
    /// Every download; a single file comes as a zip holding it.
    All,
}

/// The size of a pad's text in points, for `Prefs::pads_size`.
pub fn pad_text_size(choice: u8) -> f32 {
    match choice {
        0 => 12.0,
        2 => 15.5,
        _ => 13.5,
    }
}

/// The steps the zoom buttons go through, smallest and biggest first and last.
pub const ZOOM_STEPS: [f32; 8] = [0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0];
pub const ZOOM_MIN: f32 = 0.8;
pub const ZOOM_MAX: f32 = 2.0;

/// A zoom that can be used whatever was stored or asked for.
pub fn zoom_in_range(z: f32) -> f32 {
    if z.is_finite() {
        z.clamp(ZOOM_MIN, ZOOM_MAX)
    } else {
        1.0
    }
}

/// The next step up (`up`) or down from `z`; the same value at either end.
pub fn zoom_step(z: f32, up: bool) -> f32 {
    let z = zoom_in_range(z);
    let next = if up { ZOOM_STEPS.iter().copied().find(|s| *s > z + 0.005) } else { ZOOM_STEPS.iter().rev().copied().find(|s| *s < z - 0.005) };
    next.unwrap_or(z)
}

impl Default for Prefs {
    fn default() -> Self {
        Self { theme: "auto".into(), grid: false, columns: false, sort_key: SortKey::Name, sort_ascending: true, details_auto: true, show_hidden: false, details: true, side: true, pads_list: true, pads_split: false, pads_split_width: 480.0, pad_colors: Default::default(), text_wide: false, text_wrap: 0, pads_wrap: true, pads_size: 1, pads_preview: false, zoom: 1.0, col_size: true, col_kind: true, col_changed: true, col_rating: false, mail_shared: true, mail_comments: true, mail_ending: true, col_fields: Vec::new(), encrypt: EncryptDownloads::Never, zip_password_set: false, starred_open: true, side_order: Vec::new(), side_hidden: BTreeSet::new(), own: None, col_created: false, col_made_by: false, col_changed_by: false, col_tags: false, col_ending: false, list_widths: BTreeMap::new(), columns_width: 0.0, details_width: crate::columns::DETAILS_USUAL, lang: String::new() }
    }
}

/// The three ways of showing the files of a folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilesView {
    List,
    Tiles,
    Columns,
}

impl Prefs {
    /// How the person chose to see the files.
    pub fn view(&self) -> FilesView {
        if self.columns {
            FilesView::Columns
        } else if self.grid {
            FilesView::Tiles
        } else {
            FilesView::List
        }
    }

    /// Chooses how the files are shown (only one of the two switches is ever on).
    pub fn set_view(&mut self, view: FilesView) {
        self.grid = view == FilesView::Tiles;
        self.columns = view == FilesView::Columns;
    }
}

/// What the admin sets for everyone.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct ServerSettings {
    /// Off: links are kept but nobody can use them.
    pub sharing: bool,
    /// Helper programs that may draw thumbnails (by name: "ffmpeg", "soffice", ...); missing = allowed.
    pub helpers: BTreeMap<String, bool>,
    /// Whole features, for everyone, admins too. Off: what exists is kept, but can't be reached.
    /// The Scratchpad.
    pub pads: bool,
    /// Comments on files and folders.
    pub comments: bool,
    /// Uploading a folder with what is inside it (files alone can still be uploaded).
    pub folder_uploads: bool,
    /// Opening files in a web editor, "Edit in …" (plans 002 and 026).
    pub editing: bool,
    /// Asking the registry the image comes from, once a day, whether there is a newer version.
    pub updates: bool,
    /// This Fileflop's name, on the sign-in page and at the head of the side list; empty: "Fileflop".
    pub name: String,
    /// The theme of people who haven't chosen one (their choice is "auto"); empty: like the system.
    pub theme: String,
    /// When its own picture was put in (seconds since 1970); 0: none, Fileflop's own logo is shown.
    pub picture: u64,
    /// Sets of fields of one's own for files, defined by admins (see `fields.rs`).
    pub field_sets: Vec<crate::fields::FieldSet>,
    /// Searching inside files (an index of their text, kept in the data folder).
    pub search: bool,
    /// How files are shown to people who haven't chosen it themselves.
    pub start: crate::start::Start,
    /// How many days a new sharing link works (the Share dialog starts with it, the quick share uses it);
    /// 0: new links don't end. At most `MOST_LINK_DAYS`. Links made before keep their own last day.
    #[serde(default = "default_link_days")]
    pub link_days: u64,
    /// The browser-tab icon (plan 050): one of `TAB_ICONS`; empty: the first, the orange tile.
    pub tab_icon: String,
    /// Every folder, file and screen has an address after `#` in the browser (plan 052); on when not kept.
    #[serde(default = "on")]
    pub addresses: bool,
    /// Agents read and change office files and PDFs from inside, with the crafts' own programs (plan 061); on
    /// when not kept.
    #[serde(default = "on")]
    pub agent_documents: bool,
}

fn on() -> bool {
    true
}

/// The browser-tab icons an admin can choose, by the word kept and set in `FILEFLOP_TAB_ICON`: a white F on an
/// orange tile (the default), an orange F on a dark tile, on a white tile, alone, the earlier icon, and the
/// uploaded logo (only while there is one).
pub const TAB_ICONS: [&str; 6] = ["orange", "dark", "white", "plain", "folder", "logo"];

/// The tab icon handed out now: the environment's choice when it sets one, else the control panel's (see below).
pub fn tab_icon_now(from_env: Option<&str>, chosen: &str, has_logo: bool) -> &'static str {
    tab_icon_shown(from_env.unwrap_or(chosen), has_logo)
}

/// The tab icon handed out for a choice as kept: anything not known, and the logo while there is none, is the
/// orange tile.
pub fn tab_icon_shown(chosen: &str, has_logo: bool) -> &'static str {
    match TAB_ICONS.iter().find(|i| **i == chosen.trim()) {
        Some(&"logo") if !has_logo => TAB_ICONS[0],
        Some(i) => i,
        None => TAB_ICONS[0],
    }
}

/// The days a new sharing link works, unless an admin chose otherwise.
pub const DEFAULT_LINK_DAYS: u64 = 30;
/// The most days a sharing link can be made to work (about ten years).
pub const MOST_LINK_DAYS: u64 = 3650;

fn default_link_days() -> u64 {
    DEFAULT_LINK_DAYS
}

impl Default for ServerSettings {
    fn default() -> Self {
        Self { sharing: true, helpers: BTreeMap::new(), pads: true, comments: true, folder_uploads: true, editing: true, updates: true, name: String::new(), theme: String::new(), picture: 0, field_sets: Vec::new(), search: true, start: Default::default(), link_days: DEFAULT_LINK_DAYS, tab_icon: String::new(), addresses: true, agent_documents: true }
    }
}

impl ServerSettings {
    pub fn helper_allowed(&self, name: &str) -> bool {
        self.helpers.get(name).copied().unwrap_or(true)
    }

    /// How long a new link works: None, it doesn't end.
    pub fn new_link_days(&self) -> Option<u64> {
        (self.link_days > 0).then_some(self.link_days.min(MOST_LINK_DAYS))
    }

    /// The name shown.
    pub fn shown_name(&self) -> &str {
        if self.name.trim().is_empty() {
            DEFAULT_NAME
        } else {
            self.name.trim()
        }
    }
}

/// The name of a Fileflop that hasn't been given one.
pub const DEFAULT_NAME: &str = "Fileflop";
/// The longest name a Fileflop may be given, in characters.
pub const MOST_NAME: usize = 40;

/// The themes a person or an admin can choose ("auto" aside): Fileflop's own two, then the fifteen.
/// (The page has their colours; the server only checks a theme is one of these.)
pub const THEME_IDS: [&str; 17] = [
    "fileflop-night", "fileflop-day", "light", "harbour", "porcelain", "stone", "moss", "ink", "sand", "dune", "sage", "dark", "graphite", "indigo", "evergreen", "abyss", "ember",
];

/// A name for this Fileflop as given: trimmed, 1 to `MOST_NAME` characters, no control characters.
/// It is only ever shown as text.
pub fn valid_name(name: &str) -> Result<String, String> {
    let n = name.trim();
    if n.is_empty() {
        return Err(crate::words::t("Give it a name, or choose \"Back to Fileflop's own\".").into());
    }
    if n.chars().count() > MOST_NAME {
        return Err(crate::words::tf("A name has at most {n} characters.", &[("n", &MOST_NAME)]));
    }
    if n.chars().any(|c| c.is_control()) {
        return Err(crate::words::t("A name is one line of plain text.").into());
    }
    Ok(n.to_string())
}

/// A sharing link: whoever has the address can download the file (or the folder's files).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Link {
    pub token: String,
    /// Path inside the home folder.
    pub path: String,
    pub created: u64,
    /// Seconds since 1970; none = never.
    pub expires: Option<u64>,
    #[serde(default)]
    pub downloads: u64,
    /// The id of the person who made it; empty for links made before this was kept.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub by: String,
}

impl Link {
    pub fn expired(&self, now: u64) -> bool {
        self.expires.map(|t| now >= t).unwrap_or(false)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TrashItem {
    pub id: String,
    pub name: String,
    /// Where it was, inside the home folder.
    pub from: String,
    pub deleted: u64,
    pub is_dir: bool,
    pub size: u64,
}

/// The highest rating.
pub const MAX_RATING: u8 = 5;

/// A search word asking for a rating: "rating:4" means four or more. None when it is another word
/// (or a number that isn't a rating).
pub fn rating_word(word: &str) -> Option<u8> {
    let n = word.trim().to_lowercase().strip_prefix("rating:")?.parse::<u8>().ok()?;
    (n <= MAX_RATING).then_some(n)
}

/// What is typed in the search box: the words to find in names and tags, and the least rating asked for
/// with "rating:N" (0: any).
pub fn search_words(text: &str) -> (Vec<String>, u8) {
    let mut least = 0;
    let mut words = Vec::new();
    for w in text.to_lowercase().split_whitespace() {
        match rating_word(w) {
            Some(n) => least = least.max(n),
            None => words.push(w.to_string()),
        }
    }
    (words, least)
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Meta {
    pub stars: BTreeSet<String>,
    pub tags: BTreeMap<String, Vec<String>>,
    pub notes: BTreeMap<String, String>,
    /// One to five; nothing kept for "no rating".
    pub ratings: BTreeMap<String, u8>,
    pub links: Vec<Link>,
    pub trash: Vec<TrashItem>,
    /// How many comments each file or folder has, filled in by the server when it answers (comments are
    /// kept in a file of their own); none of it is kept here.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub comments: BTreeMap<String, u32>,
    /// Values of fields of one's own (see `fields.rs`). Only changed by the server, field by field
    /// (`Op::Fields`); never taken from the page's `Op::Notes`.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub fields: BTreeMap<String, crate::fields::FileFields>,
}

#[cfg(not(target_arch = "wasm32"))]
impl Meta {
    fn path(home: &Path) -> PathBuf {
        home.join(OWN_DIR).join("meta.json")
    }

    /// The notes, or none when they can't be read (for showing them; never to change and save them).
    pub fn load(home: &Path) -> Meta {
        Self::load_checked(home).unwrap_or_default()
    }

    /// The notes. No file: none yet. A file that is there and can't be read, or doesn't hold notes, is an
    /// error: it must not be written over (what is in it would be lost).
    pub fn load_checked(home: &Path) -> Result<Meta, String> {
        let path = Self::path(home);
        let text = match OWN_IO.get() {
            Some(io) => (io.read)(&path)?,
            None => match std::fs::read_to_string(&path) {
                Ok(t) => Some(t),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
                Err(e) => return Err(e.to_string()),
            },
        };
        match text {
            None => Ok(Meta::default()),
            Some(t) => serde_json::from_str(&t).map_err(|e| format!("it doesn't hold what Fileflop writes there ({e})")),
        }
    }

    /// Where the notes of `home` are kept.
    pub fn file_of(home: &Path) -> PathBuf {
        Self::path(home)
    }

    /// Written whole beside the old file first, then put in its place: a full disk or a crash never
    /// leaves half of it.
    pub fn save(&self, home: &Path) -> Result<(), String> {
        let path = Self::path(home);
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        let text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        match OWN_IO.get() {
            Some(io) => (io.write)(&path, &text),
            None => write_beside(&path, text.as_bytes(), false),
        }
    }
}

/// Writes `bytes` to a new file beside `path`, makes sure it is on the disk, then renames it over `path`.
/// Nothing is left behind when it fails. `private`: only this computer's user may read the new file.
#[cfg(not(target_arch = "wasm32"))]
pub fn write_beside(path: &Path, bytes: &[u8], private: bool) -> Result<(), String> {
    use std::io::Write;
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".{}-{}.new", std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed)));
    let tmp = path.with_file_name(name);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    if private {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    #[cfg(not(unix))]
    let _ = private;
    let done = options.open(&tmp).and_then(|mut f| {
        f.write_all(bytes)?;
        f.sync_all()
    });
    let done = done.and_then(|()| std::fs::rename(&tmp, path));
    if let Err(e) = done {
        let _ = std::fs::remove_file(&tmp);
        return Err(e.to_string());
    }
    Ok(())
}

/// How the notes are read from and written to the disk, when the program has its own way (the server keeps
/// them encrypted when it has a key). `read`: Ok(None) when there is no file, an error when there is one
/// that can't be read; `write`: whether it was kept, and why not.
#[cfg(not(target_arch = "wasm32"))]
pub struct OwnIo {
    pub read: fn(&Path) -> Result<Option<String>, String>,
    pub write: fn(&Path, &str) -> Result<(), String>,
}

#[cfg(not(target_arch = "wasm32"))]
static OWN_IO: std::sync::OnceLock<OwnIo> = std::sync::OnceLock::new();

/// Said once, at the start.
#[cfg(not(target_arch = "wasm32"))]
pub fn set_own_io(io: OwnIo) {
    let _ = OWN_IO.set(io);
}

impl Meta {
    /// A file or folder got a new place: its star, tags, note and links follow (and those of what's inside).
    pub fn moved(&mut self, from: &str, to: &str) {
        let swap = |key: &str| -> Option<String> {
            if key == from {
                Some(to.to_string())
            } else {
                key.strip_prefix(from).filter(|rest| rest.starts_with('/')).map(|rest| format!("{to}{rest}"))
            }
        };
        self.stars = self.stars.iter().map(|k| swap(k).unwrap_or_else(|| k.clone())).collect();
        self.tags = std::mem::take(&mut self.tags).into_iter().map(|(k, v)| (swap(&k).unwrap_or(k), v)).collect();
        self.notes = std::mem::take(&mut self.notes).into_iter().map(|(k, v)| (swap(&k).unwrap_or(k), v)).collect();
        self.ratings = std::mem::take(&mut self.ratings).into_iter().map(|(k, v)| (swap(&k).unwrap_or(k), v)).collect();
        self.fields = std::mem::take(&mut self.fields).into_iter().map(|(k, v)| (swap(&k).unwrap_or(k), v)).collect();
        for l in &mut self.links {
            if let Some(n) = swap(&l.path) {
                l.path = n;
            }
        }
    }

    /// A file or folder is gone: forget what was noted about it (links too: they'd lead nowhere).
    pub fn removed(&mut self, rel: &str) {
        let hit = |key: &str| key == rel || key.strip_prefix(rel).map(|r| r.starts_with('/')).unwrap_or(false);
        self.stars.retain(|k| !hit(k));
        self.tags.retain(|k, _| !hit(k));
        self.notes.retain(|k, _| !hit(k));
        self.ratings.retain(|k, _| !hit(k));
        self.fields.retain(|k, _| !hit(k));
        self.links.retain(|l| !hit(&l.path));
    }

    /// 0 when it has none.
    pub fn rating(&self, rel: &str) -> u8 {
        self.ratings.get(rel).copied().unwrap_or(0)
    }

    /// 0 takes the rating away; more than five counts as five.
    pub fn set_rating(&mut self, rel: &str, n: u8) {
        if n == 0 {
            self.ratings.remove(rel);
        } else {
            self.ratings.insert(rel.to_string(), n.min(MAX_RATING));
        }
    }

    pub fn link_for(&self, rel: &str) -> Option<&Link> {
        self.links.iter().find(|l| l.path == rel)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_kept_before_the_switches_load_with_everything_on() {
        let old = r#"{"sharing":false,"helpers":{"ffmpeg":false}}"#;
        let s: ServerSettings = serde_json::from_str(old).unwrap();
        assert!(!s.sharing && !s.helper_allowed("ffmpeg"));
        assert!(s.pads && s.comments && s.folder_uploads && s.editing && s.updates, "a switch that wasn't kept is on");
        assert_eq!((s.shown_name(), s.theme.as_str(), s.picture), (DEFAULT_NAME, "", 0));
    }

    #[test]
    fn settings_kept_before_the_addresses_switch_still_load_with_it_on() {
        let old = r#"{"sharing":true,"helpers":{},"pads":false,"comments":true,"folder_uploads":true,"editing":true,"updates":true,"name":"Team","theme":"","picture":0,"field_sets":[],"search":true,"link_days":30,"tab_icon":"white"}"#;
        let s: ServerSettings = serde_json::from_str(old).unwrap();
        assert!(s.addresses && !s.pads && s.tab_icon == "white");
        assert!(ServerSettings::default().addresses);
        let off: ServerSettings = serde_json::from_str(&serde_json::to_string(&ServerSettings { addresses: false, ..Default::default() }).unwrap()).unwrap();
        assert!(!off.addresses, "off is kept");
        // (And the one of plan 061, later still.)
        assert!(s.agent_documents && off.agent_documents);
        let off: ServerSettings = serde_json::from_str(&serde_json::to_string(&ServerSettings { agent_documents: false, ..Default::default() }).unwrap()).unwrap();
        assert!(!off.agent_documents && off.addresses);
    }

    #[test]
    fn settings_kept_before_the_link_days_still_load_with_thirty() {
        let old = r#"{"sharing":true,"helpers":{},"pads":true,"comments":true,"folder_uploads":true,"editing":true,"updates":true,"name":"Team","theme":"","picture":0,"field_sets":[],"search":true}"#;
        let s: ServerSettings = serde_json::from_str(old).unwrap();
        assert_eq!((s.link_days, s.new_link_days(), s.shown_name()), (30, Some(30), "Team"));
        let never = ServerSettings { link_days: 0, ..ServerSettings::default() };
        assert_eq!(never.new_link_days(), None);
        let far = ServerSettings { link_days: 99_999, ..ServerSettings::default() };
        assert_eq!(far.new_link_days(), Some(MOST_LINK_DAYS));
    }

    #[test]
    fn names_of_a_fileflop() {
        assert_eq!(valid_name("  Team files "), Ok("Team files".to_string()));
        assert!(valid_name("   ").is_err());
        assert!(valid_name(&"x".repeat(MOST_NAME + 1)).is_err());
        assert!(valid_name(&"é".repeat(MOST_NAME)).is_ok(), "characters are counted, not bytes");
        assert!(valid_name("two\nlines").is_err());
        assert_eq!(valid_name("<b>Files</b>"), Ok("<b>Files</b>".to_string()), "kept as it is: it is only shown as text");
    }

    #[test]
    fn links_kept_before_their_maker_was_kept_still_load() {
        let old = r#"{"token":"AbCdEfGhIjKlMnOpQrStUv","path":"a.txt","created":5,"expires":null,"downloads":3}"#;
        let l: Link = serde_json::from_str(old).unwrap();
        assert_eq!((l.by.as_str(), l.downloads), ("", 3));
    }

    #[test]
    fn choices_kept_before_there_was_a_zoom_still_load() {
        let old = r#"{"theme":"stone","grid":false,"sort_key":"Name","sort_ascending":true,"show_hidden":false,"details":true}"#;
        let p: Prefs = serde_json::from_str(old).unwrap();
        assert_eq!(p.theme, "stone");
        assert_eq!(p.zoom, 1.0);
    }

    #[test]
    fn choices_kept_before_there_were_columns_still_load() {
        let old = r#"{"theme":"moss","grid":false,"sort_key":"Size","sort_ascending":false,"show_hidden":true,"details":false,"zoom":1.25}"#;
        let p: Prefs = serde_json::from_str(old).unwrap();
        assert_eq!((p.theme.as_str(), p.grid, p.zoom), ("moss", false, 1.25));
        assert!(p.col_size && p.col_kind && p.col_changed && !p.col_rating, "the columns of before; rating off");
        let back: Prefs = serde_json::from_str(&serde_json::to_string(&Prefs { col_kind: false, col_rating: true, ..p }).unwrap()).unwrap();
        assert!(!back.col_kind && back.col_rating);
    }

    #[test]
    fn choices_kept_before_a_pad_could_be_unwrapped_still_load() {
        let p: Prefs = serde_json::from_str(r#"{"theme":"moss","pads_list":false}"#).unwrap();
        assert!(p.pads_wrap && !p.pads_list && !p.pads_preview, "long lines wrap, as they did; no preview");
        assert_eq!(pad_text_size(p.pads_size), 13.5);
        assert!(pad_text_size(0) < pad_text_size(1) && pad_text_size(1) < pad_text_size(2));
        assert_eq!(pad_text_size(9), 13.5, "a size that isn't one of the three is the normal one");
    }

    #[test]
    fn choices_kept_before_there_was_a_column_view_still_load() {
        let list: Prefs = serde_json::from_str(r#"{"theme":"moss","grid":false}"#).unwrap();
        let tiles: Prefs = serde_json::from_str(r#"{"theme":"moss","grid":true}"#).unwrap();
        assert_eq!((list.view(), tiles.view()), (FilesView::List, FilesView::Tiles));
        let both: Prefs = serde_json::from_str(r#"{"grid":true,"columns":true}"#).unwrap();
        assert_eq!(both.view(), FilesView::Columns, "columns win");
        for v in [FilesView::Columns, FilesView::Tiles, FilesView::List] {
            let mut p = Prefs::default();
            p.set_view(v);
            let back: Prefs = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
            assert_eq!(back.view(), v);
        }
        // Back from columns to tiles and to the list: the other switch goes off.
        let mut p = Prefs::default();
        p.set_view(FilesView::Columns);
        assert!(p.columns && !p.grid);
        p.set_view(FilesView::Tiles);
        assert!(p.grid && !p.columns);
    }

    #[test]
    fn choices_kept_before_widths_could_be_pulled_still_load() {
        let p: Prefs = serde_json::from_str(r#"{"theme":"moss","col_rating":true,"col_fields":["a/b"]}"#).unwrap();
        assert!(p.col_rating && !p.col_created && !p.col_made_by && !p.col_changed_by && !p.col_tags && !p.col_ending, "the new columns are off");
        assert!(p.list_widths.is_empty() && p.columns_width == 0.0 && p.details_width == crate::columns::DETAILS_USUAL);
        let mut q = p.clone();
        q.list_widths.insert("size".into(), 200.0);
        q.col_tags = true;
        q.details_width = 500.0;
        let back: Prefs = serde_json::from_str(&serde_json::to_string(&q).unwrap()).unwrap();
        assert!(back.col_tags && back.list_widths["size"] == 200.0 && back.details_width == 500.0);
    }

    #[test]
    fn notes_kept_before_there_were_ratings_still_load() {
        let old = r#"{"stars":["a.txt"],"tags":{"a.txt":["x"]},"notes":{"a.txt":"hi"},"links":[],"trash":[]}"#;
        let m: Meta = serde_json::from_str(old).unwrap();
        assert!(m.stars.contains("a.txt") && m.tags.contains_key("a.txt") && m.notes.contains_key("a.txt"));
        assert!(m.ratings.is_empty());
        assert_eq!(m.rating("a.txt"), 0);
    }

    #[test]
    fn notes_and_settings_kept_before_there_were_fields_still_load() {
        let old = r#"{"stars":[],"tags":{},"notes":{},"ratings":{"a.pdf":3},"links":[],"trash":[]}"#;
        let m: Meta = serde_json::from_str(old).unwrap();
        assert!(m.fields.is_empty() && m.rating("a.pdf") == 3);
        let s: ServerSettings = serde_json::from_str(r#"{"sharing":false,"helpers":{}}"#).unwrap();
        assert!(!s.sharing && s.field_sets.is_empty());
        let p: Prefs = serde_json::from_str(r#"{"theme":"moss","col_rating":true}"#).unwrap();
        assert!(p.col_rating && p.col_fields.is_empty());
    }

    #[test]
    fn field_values_follow_and_end() {
        let mut m = Meta::default();
        m.fields.entry("Old/a.pdf".into()).or_default().entry("s1".into()).or_default().insert("f1".into(), "7".into());
        m.moved("Old", "New");
        assert_eq!(m.fields["New/a.pdf"]["s1"]["f1"], "7");
        assert!(!m.fields.contains_key("Old/a.pdf"));
        m.removed("New");
        assert!(m.fields.is_empty());
    }

    #[test]
    fn ratings_follow_and_end() {
        let mut m = Meta::default();
        m.set_rating("Old/a.txt", 4);
        m.set_rating("Old", 2);
        m.set_rating("Older/b.txt", 9);
        assert_eq!(m.rating("Older/b.txt"), MAX_RATING);
        m.moved("Old", "New");
        assert_eq!((m.rating("New/a.txt"), m.rating("New"), m.rating("Old/a.txt")), (4, 2, 0));
        assert_eq!(m.rating("Older/b.txt"), 5, "a name that only starts the same stays");
        m.set_rating("New", 0);
        assert!(!m.ratings.contains_key("New"));
        m.removed("New");
        assert_eq!(m.rating("New/a.txt"), 0);
        assert_eq!(m.rating("Older/b.txt"), 5);
    }

    #[test]
    fn rating_words() {
        assert_eq!(rating_word("rating:4"), Some(4));
        assert_eq!(rating_word("Rating:0"), Some(0));
        assert_eq!(rating_word("rating:9"), None);
        assert_eq!(rating_word("rating:x"), None);
        assert_eq!(rating_word("ratings"), None);
    }

    #[test]
    fn search_takes_the_rating_out_of_the_words() {
        assert_eq!(search_words("Beach rating:4"), (vec!["beach".to_string()], 4));
        assert_eq!(search_words("rating:3 rating:5"), (Vec::<String>::new(), 5));
        assert_eq!(search_words("rating:7 sea"), (vec!["rating:7".to_string(), "sea".to_string()], 0));
    }

    #[test]
    fn zoom_stays_between_its_ends() {
        assert_eq!(zoom_in_range(0.1), ZOOM_MIN);
        assert_eq!(zoom_in_range(9.0), ZOOM_MAX);
        assert_eq!(zoom_in_range(f32::NAN), 1.0);
        assert_eq!(zoom_in_range(1.25), 1.25);
        assert_eq!(zoom_step(1.0, true), 1.1);
        assert_eq!(zoom_step(1.0, false), 0.9);
        assert_eq!(zoom_step(1.05, true), 1.1);
        assert_eq!(zoom_step(ZOOM_MAX, true), ZOOM_MAX);
        assert_eq!(zoom_step(ZOOM_MIN, false), ZOOM_MIN);
    }
}
