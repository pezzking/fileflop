//! The page's state and what happens when the person does something. Files live on the server:
//! every change is a request, and the answer says what to show.

use crate::lang::{t, tf, tn};
use crate::model::{self, Entry, Kind, OWN_DIR};
use crate::tracked::Tracked;
use crate::net::{self, Body};
use crate::theme::{self, Pal};
use eframe::egui;
use fileflop_shared::api::*;
use fileflop_shared::columns::Page;
use fileflop_shared::meta::{EncryptDownloads, Meta, Prefs, ServerSettings};
use serde::de::DeserializeOwned;
use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use web_time::{Duration, Instant};

/// "Recent" shows this many files.
pub const RECENT_COUNT: usize = 60;
/// Search shows at most this many results.
pub const SEARCH_CAP: usize = 500;
/// How long a message stays at the bottom of the page.
pub const TOAST_SECONDS: f32 = 4.0;
/// Thumbnails asked for at the same time.
const THUMBS_AT_ONCE: usize = 4;
/// A 3D model bigger than this isn't turned around in the page.
const MODEL_MOST_BYTES: u64 = 150_000_000;

#[derive(Clone, PartialEq, Debug)]
pub enum Place {
    Files(PathBuf),
    Photos,
    Recent,
    Starred,
    Shared,
    Trash,
    Search,
    Settings,
    /// An FTP, S3 or SMB mount (what it shows is in `FileflopApp::remote`).
    Remote,
    /// The Scratchpad (what it shows is in `FileflopApp::pads`).
    Pads,
    /// The control panel, for admins (its page is in `FileflopApp::panel`).
    Panel,
    /// One of the person's collections, by its id (what it holds is in `FileflopApp::collections`).
    Collection(String),
}

pub enum Dialog {
    Welcome { samples: bool, name: String, password: String, error: Option<String> },
    RemoteNewFolder { name: String },
    RemoteRename { from: String, name: String },
    RemoteDelete { name: String, is_dir: bool },
    RemoveUser { id: String, name: String },
    /// Take a shared section (`section`) or a mount out of Fileflop; its files stay where they are.
    RemovePlace { id: String, name: String, section: bool },
    /// Deleting a group of the control panel (plan 034): what its people lose.
    RemoveGroup { id: String, name: String },
    /// Deleting a field set and its values on every file.
    RemoveFieldSet { id: String, name: String },
    /// The view defaults replace what everyone chose themselves.
    StartForEveryone,
    NewFolder { name: String },
    /// A new folder in the folder shown, with the selected files and folders moved into it.
    NewFolderWith { name: String, paths: Vec<PathBuf> },
    /// An empty text file in the folder shown ("notes.txt", "notes.md").
    NewFile { name: String },
    PadToFile { name: String },
    PadRemove { pad: String, title: String },
    Rename { path: PathBuf, name: String },
    Delete { paths: Vec<PathBuf> },
    /// The second question before deleting for good at once, without the trash.
    DeleteForGood { paths: Vec<PathBuf> },
    EmptyTrash,
    Purge { id: String, name: String },
    /// Choose a folder inside the folder being shown to move or copy things into.
    Target { paths: Vec<PathBuf>, copy: bool, target: PathBuf },
    Share { rel: String, days: Option<u64> },
    /// Share a folder of the person's own files with other people (`rel` inside them): whom, and how.
    ShareWith { rel: String, chosen: BTreeSet<String>, writable: bool },
    ZipName { paths: Vec<PathBuf>, name: String },
    /// A zip file with locked files: its password, typed here and forgotten when the dialog closes (`wrong`: the last one didn't open it).
    ZipPassword { path: PathBuf, typed: String, shown: bool, wrong: bool },
    /// Choose a folder of the server for a shared section (`section`) or a mount.
    PickFolder { section: bool, list: Option<FolderList>, error: Option<String> },
    /// Make, rename or remove a collection, or add things to one.
    Collection(crate::collections::Ask),
    /// Download encrypted (`ask`: the person's settings ask each time, as it is or encrypted).
    Encrypt { paths: Vec<PathBuf>, ask: bool, encrypt: bool, pick: PasswordPick, typed: String, shown: bool },
    /// A password Fileflop made for a download, shown this once.
    MadePassword { password: String, name: String },
    /// Share a pad with people and groups (pad_share.rs).
    PadShare(crate::pad_share::Ask),
}

/// Which password an encrypted download gets.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PasswordPick {
    Mine,
    Typed,
    Made,
}

/// What marks a group among the names chosen in the share dialog (sign-in names never hold a colon).
pub const GROUP_MARK: &str = "group:";

pub enum Action {
    Go(Place),
    Open(Entry),
    Preview(Entry),
    /// Show the file in a tab of the browser.
    OpenOutside(PathBuf),
    Star(Vec<PathBuf>),
    AskRename(PathBuf),
    AskDelete(Vec<PathBuf>),
    /// Shift+Delete, or "Delete for good…" in the delete dialog: asks once more, then deletes without the trash.
    AskDeleteForGood(Vec<PathBuf>),
    AskTarget(Vec<PathBuf>, bool),
    AskZip(Vec<PathBuf>),
    AskShare(PathBuf),
    /// Make a sharing link (or take the one there is) and copy its address, in one click.
    QuickShare(PathBuf),
    /// Share a folder of one's own files with other people.
    AskShareWith(PathBuf),
    /// End sharing a folder with someone (the share's id).
    EndShare(String),
    Unzip(PathBuf),
    /// Download to the person's computer (encrypted when the person's settings say so).
    SaveCopy(Vec<PathBuf>),
    /// Download as an encrypted zip file: asks for the password first.
    SaveEncrypted(Vec<PathBuf>),
    Duplicate(Vec<PathBuf>),
    AddFiles,
    Restore(String),
    StopLink(String),
    Back,
    Forward,
    Up,
    /// Show another of the person's folders: their own, a shared section or a mount.
    OpenRoot(usize),
    OpenRemote(String),
    /// Copy things into the top of another of the person's folders.
    SendTo(Vec<PathBuf>, usize),
    /// Add things to a collection (a dialog asks which).
    AskCollect(Vec<PathBuf>),
    /// Take things out of the collection being shown.
    TakeOut(Vec<PathBuf>),
    SignOut,
}

pub enum ViewContent {
    Loading,
    Picture(egui::TextureHandle),
    /// A text file; Markdown also read into blocks, to show it formatted.
    Text { text: String, cut: bool, md: Option<Rc<Vec<crate::markdown::Block>>> },
    Model { mesh: Arc<crate::stl::Mesh>, texture: Option<egui::TextureHandle>, yaw: f32, pitch: f32, drawn: Option<(f32, f32, usize)> },
    Zip(Vec<(String, u64, bool)>),
    /// The browser can show it in a tab of its own (videos, sound, PDFs).
    InTab(String),
    /// A video, sound file or PDF the browser plays or shows over the viewer (media.rs, plan 055).
    Media(Box<crate::media::Player>),
    Nothing(String),
}

/// A picture Markdown shows, as far as it has come.
pub enum MdPicture {
    Asked,
    Ready(egui::TextureHandle),
    No,
}

/// The path of a picture a Markdown file in `dir` names with `src`, inside the person's place: a relative
/// address only (no scheme, no `//`), without `?…` or `#…`, `%20` and the like decoded; None when it leaves
/// the top of the place. The server checks it again.
pub fn picture_path(dir: &Path, src: &str) -> Option<String> {
    let src = src.trim();
    let before_scheme = src.split(['/', '?', '#']).next().unwrap_or_default();
    if src.is_empty() || src.starts_with("//") || before_scheme.contains(':') {
        return None;
    }
    let src = src.split(['?', '#']).next().unwrap_or_default();
    let decoded = percent_decode(src)?;
    let mut parts: Vec<String> = if decoded.starts_with('/') { Vec::new() } else { dir.to_string_lossy().split('/').filter(|p| !p.is_empty()).map(str::to_string).collect() };
    for part in decoded.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            p => parts.push(p.to_string()),
        }
    }
    (!parts.is_empty()).then(|| format!("/{}", parts.join("/")))
}

fn percent_decode(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let hex = s.get(i + 1..i + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

pub struct Viewer {
    /// Checked against the path on every step, as the list can change while looking.
    position: Option<usize>,
    pub entry: Entry,
    pub content: ViewContent,
    pub zoom: f32,
    pub pan: egui::Vec2,
    /// Finding words in a text file (`find.rs`).
    pub find: crate::find::Find,
    /// A table, a tree or a mail shown instead of the text (`shaped.rs`).
    pub shaped: crate::shaped::Slot,
}

/// What is being dragged inside the page.
pub struct Drag {
    pub paths: Vec<PathBuf>,
    /// What the badge beside the pointer says: a name, or "3 items".
    pub label: String,
    pub is_dir: bool,
}

/// Where something can be dropped.
#[derive(Clone, PartialEq)]
pub enum DropAt {
    /// A folder of the place being shown.
    Folder(PathBuf),
    /// Another of the person's places (its top).
    Root(usize),
    Trash,
    /// One of the person's collections (by its id): what is dropped is added to it.
    Collection(String),
}

/// A move that can be taken back for a few seconds: where each thing is now, and the folder it came from.
pub struct Undo {
    pub text: String,
    pub back: Vec<(PathBuf, PathBuf)>,
    pub root: String,
    pub at: Instant,
}

pub struct Toast {
    pub text: String,
    pub bad: bool,
    pub at: Instant,
}

/// What the details panel shows about the one selected thing.
pub struct Detail {
    pub path: PathBuf,
    /// When the file was last changed, as the list had it: another time asks again.
    pub modified: u64,
    /// When and by whom it was made, and who changed it last; None while the server is asked.
    pub who: Option<(Option<u64>, Option<String>, Option<String>)>,
    pub size: Option<(u32, u32)>,
    pub photo: Vec<(String, String)>,
    pub model: Option<(usize, [f32; 3])>,
}

/// A folder's size being worked out on the server, or worked out.
pub struct SizeAsk {
    pub generation: u64,
    pub path: PathBuf,
    /// None while the server works it out.
    pub answer: Option<Result<FolderSize, String>>,
}

/// The sign-in form.
#[derive(Default)]
pub struct SignIn {
    pub name: String,
    pub password: String,
    pub error: Option<String>,
    pub waiting: bool,
    /// The way in behind the small button in the corner is shown instead of the first one.
    pub other: bool,
}

/// An FTP, S3 or SMB mount being looked at.
pub struct Remote {
    pub mount: RemoteInfo,
    /// Where we are inside the mount ("" is the top, parts joined by '/').
    pub path: String,
    pub entries: Vec<RemoteEntry>,
    pub loading: bool,
    pub error: Option<String>,
    pub selected: Option<String>,
}

/// What is typed into the forms of Settings and the control panel.
pub struct Forms {
    /// Settings of a member: 0 general, 1 their mounts.
    pub tab: usize,
    pub user_name: String,
    pub user_display: String,
    pub user_password: String,
    pub user_role: fileflop_shared::api::AccountRole,
    pub user_error: Option<String>,
    /// The user whose password is being set again, and the new one.
    pub reset: Option<(String, String)>,
    pub my_password: String,
    /// The password there is now, to change it.
    pub my_current: String,
    pub my_note: Option<(String, bool)>,
    /// A new default password for encrypted downloads being typed (shown as typed or as dots), and
    /// whether the field is open (it is closed while one is set, until "Change").
    pub zip_password: String,
    pub zip_password_shown: bool,
    pub zip_password_open: bool,
    pub zip_note: Option<(String, bool)>,
    /// What is typed into the OpenID Connect card.
    pub provider: crate::panel::ProviderForm,
    /// Who may sign in through the provider and the directory.
    pub access: crate::panel::AccessForm,
    pub section_name: String,
    pub section_folder: Option<String>,
    /// The new shared section gets a folder of the server chosen for it (else one in Fileflop's storage).
    pub section_pick: bool,
    pub section_writable: bool,
    /// The form of new external storage: where it is and how it is reached.
    pub new_mount: crate::panel::MountFields,
    /// External storage being changed (its own form; the new one's stays as typed).
    pub mount_edit: Option<crate::panel::MountEdit>,
    pub mount_writable: bool,
    /// Admins, for FTP, S3 and SMB: encrypt what Fileflop puts there.
    pub mount_encrypt: bool,
    /// Who sees a new mount (admins choose): "everyone", "groups" (`groups.new_mount_groups`) or "me".
    pub mount_who: &'static str,
    pub place_error: Option<String>,
    /// A shared section or a mount being renamed: its id, the name typed, what the server said, and whether
    /// the field still has to take the cursor.
    pub renaming: Option<(String, String, Option<String>, bool)>,
    /// The page whose form to add something is open ("people", "groups", "sections", "mounts").
    pub adding: Option<&'static str>,
    /// The shared section or the mount whose own view is open (its id).
    pub place_open: Option<String>,
    pub directory: crate::panel::DirectoryForm,
    pub people: crate::panel::PeopleForm,
    pub groups: crate::panel::GroupsForm,
    /// Storage quotas typed (panel/quota.rs).
    pub quotas: crate::panel::QuotaForms,
    pub mail: crate::panel::MailForm,
    pub meaning: crate::panel::MeaningForm,
    pub field_sets: crate::panel::FieldSetsForm,
}

impl Default for Forms {
    fn default() -> Forms {
        Forms {
            tab: 0,
            user_name: String::new(),
            user_display: String::new(),
            user_password: String::new(),
            user_role: Default::default(),
            user_error: None,
            reset: None,
            my_password: String::new(),
            my_current: String::new(),
            my_note: None,
            zip_password: String::new(),
            zip_password_shown: false,
            zip_password_open: false,
            zip_note: None,
            provider: Default::default(),
            access: Default::default(),
            section_name: String::new(),
            section_folder: None,
            section_pick: false,
            section_writable: true,
            new_mount: Default::default(),
            mount_edit: None,
            mount_writable: true,
            mount_encrypt: false,
            mount_who: "everyone",
            place_error: None,
            renaming: None,
            adding: None,
            place_open: None,
            directory: Default::default(),
            people: Default::default(),
            groups: Default::default(),
            quotas: Default::default(),
            mail: Default::default(),
            meaning: Default::default(),
            field_sets: Default::default(),
        }
    }
}

/// Something to do with the page once an answer has come.
type Job = Box<dyn FnOnce(&mut FileflopApp)>;

// ───────────────────────── thumbnails ─────────────────────────

enum Slot {
    /// Wished for by a row drawn in that frame (`Thumbs::frame`).
    Wanted(u64),
    Asked,
    Ready(egui::TextureHandle),
    Failed,
}

/// Which file a picture or first lines are of: path, size, time.
type Key = (PathBuf, u64, u64);

/// A picture that came back: which round asked, for which file, and its pixels.
type Arrived = (u64, Key, Option<crate::pixels::Pixels>);

/// The first lines of a text file, as they came back (none when the server had none).
type HeadArrived = (u64, Key, Option<Vec<String>>);

/// Where the first lines of a text file are: wished for (in that frame), asked, here (empty: nothing to show).
enum HeadSlot {
    Wanted(u64),
    Asked,
    Ready(Rc<Vec<String>>),
}

/// Thumbnails, asked of the server a few at a time and kept as long as the folder is shown. Text files
/// get their first lines instead, which the page draws itself. Only what rows drawn in the last frame wish for
/// is asked, the newest wishes first: a wish whose row was scrolled away, or whose folder was left, is
/// forgotten before it is asked. At most `THUMBS_AT_ONCE` are on their way, which leaves the browser
/// connections for the folder's list and the rest.
pub struct Thumbs {
    slots: HashMap<Key, Slot>,
    queue: Vec<Key>,
    asked: usize,
    arrived: Rc<RefCell<Vec<Arrived>>>,
    heads: HashMap<Key, HeadSlot>,
    head_queue: Vec<Key>,
    heads_arrived: Rc<RefCell<Vec<HeadArrived>>>,
    pub kinds: Vec<Kind>,
    root: String,
    generation: u64,
    /// Counts the frames, so a wish knows when its row was last drawn.
    frame: u64,
    /// Rows of the Starred page from another place: their own place and path (`starred.rs`).
    pub elsewhere: HashMap<PathBuf, (String, String)>,
}

impl Thumbs {
    #[cfg(not(target_arch = "wasm32"))]
    fn settled(&self) -> bool {
        self.asked == 0
            && self.arrived.borrow().is_empty()
            && self.heads_arrived.borrow().is_empty()
            && !self.slots.values().any(|s| matches!(s, Slot::Wanted(_) | Slot::Asked))
            && !self.heads.values().any(|s| matches!(s, HeadSlot::Wanted(_) | HeadSlot::Asked))
    }

    fn new() -> Thumbs {
        Thumbs {
            slots: HashMap::new(),
            queue: Vec::new(),
            asked: 0,
            arrived: Rc::new(RefCell::new(Vec::new())),
            heads: HashMap::new(),
            head_queue: Vec::new(),
            heads_arrived: Rc::new(RefCell::new(Vec::new())),
            kinds: Vec::new(),
            root: String::new(),
            generation: 0,
            frame: 0,
            elsewhere: HashMap::new(),
        }
    }

    /// Forgets everything: another place is shown. (What is on its way still counts until it comes, so no more
    /// than `THUMBS_AT_ONCE` are ever on their way.)
    fn clear(&mut self, root: &str) {
        self.slots.clear();
        self.queue.clear();
        self.heads.clear();
        self.head_queue.clear();
        self.root = root.to_string();
        self.generation += 1;
    }

    /// Another folder is shown: what was wished for and not asked yet is forgotten.
    fn forget_wishes(&mut self) {
        self.slots.retain(|_, s| !matches!(s, Slot::Wanted(_)));
        self.heads.retain(|_, s| !matches!(s, HeadSlot::Wanted(_)));
        self.queue.clear();
        self.head_queue.clear();
    }

    pub fn get(&mut self, e: &Entry) -> Option<egui::TextureHandle> {
        if e.is_dir || !self.kinds.contains(&e.kind) {
            return None;
        }
        let key = (e.path.clone(), e.modified, e.size);
        match self.slots.get_mut(&key) {
            Some(Slot::Ready(t)) => Some(t.clone()),
            Some(Slot::Wanted(seen)) => {
                *seen = self.frame;
                None
            }
            Some(_) => None,
            None => {
                self.slots.insert(key.clone(), Slot::Wanted(self.frame));
                self.queue.push(key);
                None
            }
        }
    }

    /// The first lines of a text file (asked for when first wanted: only rows on screen ask).
    pub fn head(&mut self, e: &Entry) -> Option<Rc<Vec<String>>> {
        if e.is_dir || !matches!(e.kind, Kind::Text | Kind::Code) {
            return None;
        }
        let key = (e.path.clone(), e.modified, e.size);
        match self.heads.get_mut(&key) {
            Some(HeadSlot::Ready(lines)) if !lines.is_empty() => Some(lines.clone()),
            Some(HeadSlot::Wanted(seen)) => {
                *seen = self.frame;
                None
            }
            Some(_) => None,
            None => {
                self.heads.insert(key.clone(), HeadSlot::Wanted(self.frame));
                self.head_queue.push(key);
                None
            }
        }
    }

    /// Was a wish made in the last frame drawn (or the one before)?
    fn fresh(&self, seen: u64) -> bool {
        seen + 1 >= self.frame
    }

    fn poll(&mut self, ctx: &egui::Context) {
        // Wishes of rows no longer drawn are forgotten; drawn again, they wish again.
        let frame = self.frame;
        let fresh = |seen: u64| seen + 1 >= frame;
        self.slots.retain(|_, s| !matches!(s, Slot::Wanted(seen) if !fresh(*seen)));
        self.heads.retain(|_, s| !matches!(s, HeadSlot::Wanted(seen) if !fresh(*seen)));
        let (slots, heads) = (&self.slots, &self.heads);
        self.queue.retain(|k| matches!(slots.get(k), Some(Slot::Wanted(_))));
        self.head_queue.retain(|k| matches!(heads.get(k), Some(HeadSlot::Wanted(_))));

        let came: Vec<_> = self.heads_arrived.borrow_mut().drain(..).collect();
        for (generation, key, lines) in came {
            self.asked = self.asked.saturating_sub(1);
            if generation == self.generation && self.heads.contains_key(&key) {
                self.heads.insert(key, HeadSlot::Ready(Rc::new(lines.unwrap_or_default())));
            }
        }
        while self.asked < THUMBS_AT_ONCE {
            let Some(key) = self.head_queue.pop() else { break };
            if !matches!(self.heads.get(&key), Some(HeadSlot::Wanted(seen)) if self.fresh(*seen)) {
                continue;
            }
            self.heads.insert(key.clone(), HeadSlot::Asked);
            self.asked += 1;
            let (root, path) = self.elsewhere.get(&key.0).cloned().unwrap_or_else(|| (self.root.clone(), key.0.to_string_lossy().to_string()));
            let url = net::url("/api/head", &[("root", &root), ("path", &path)]);
            let (arrived, ctx, generation) = (self.heads_arrived.clone(), ctx.clone(), self.generation);
            net::spawn(async move {
                let lines = match net::fetch("GET", &url, Body::Empty).await {
                    Ok((200, b)) => serde_json::from_slice::<Head>(&b).ok().map(|h| h.lines),
                    _ => None,
                };
                arrived.borrow_mut().push((generation, key, lines));
                ctx.request_repaint();
            });
        }
        let came: Vec<_> = self.arrived.borrow_mut().drain(..).collect();
        for (generation, key, pixels) in came {
            // (One of an earlier round still came over a connection: it counts, but isn't kept.)
            self.asked = self.asked.saturating_sub(1);
            if generation != self.generation || !self.slots.contains_key(&key) {
                continue;
            }
            let slot = match pixels {
                Some(p) => Slot::Ready(p.texture(ctx, format!("thumb:{}", key.0.display()))),
                None => Slot::Failed,
            };
            self.slots.insert(key, slot);
        }
        // The newest wishes first: they are what is on screen now.
        while self.asked < THUMBS_AT_ONCE {
            let Some(key) = self.queue.pop() else { break };
            if !matches!(self.slots.get(&key), Some(Slot::Wanted(seen)) if self.fresh(*seen)) {
                continue;
            }
            self.slots.insert(key.clone(), Slot::Asked);
            self.asked += 1;
            let (root, path) = self.elsewhere.get(&key.0).cloned().unwrap_or_else(|| (self.root.clone(), key.0.to_string_lossy().to_string()));
            let url = net::url("/api/thumb", &[("root", &root), ("path", &path)]);
            let (arrived, ctx, generation) = (self.arrived.clone(), ctx.clone(), self.generation);
            net::spawn(async move {
                // (Read into pixels on the way, by the browser where it can: the frame only makes the texture.)
                let pixels = crate::pixels::fetch(&url).await.ok().flatten();
                arrived.borrow_mut().push((generation, key, pixels));
                ctx.request_repaint();
            });
        }
        self.frame += 1;
    }
}

// ───────────────────────── the page ─────────────────────────

#[derive(Default)]
struct FolderPages {
    rows: Page,
    shown: usize,
}

impl FolderPages {
    fn add(&mut self, mut page: Page) -> Option<String> {
        let next = page.next.take();
        if page.append {
            self.rows.entries.extend(page.entries);
            if let (Some(a), Some(b)) = (&mut self.rows.about, page.about) {
                a.extend(b);
            }
        } else {
            // A stale cursor returns a complete replacement.
            self.rows = page;
        }
        next
    }
}

// Keep at most one out-of-order response. Consume the first as soon as it
// arrives and ignore the sibling after a replacement or a failed request.
#[derive(Default)]
struct PagePair {
    pages: FolderPages,
    waiting: Option<Result<Page, String>>,
    first_done: bool,
    finished: bool,
}

#[derive(Debug, PartialEq)]
enum PageStep {
    Wait,
    Preview,
    Next(String),
    Complete,
}

impl PagePair {
    fn arrive(&mut self, second: bool, paired: bool, result: Result<Page, String>) -> Result<PageStep, String> {
        if self.finished {
            return Ok(PageStep::Wait);
        }
        if second && !self.first_done {
            self.waiting = Some(result);
            return Ok(PageStep::Wait);
        }
        // A terminal response or error retires both callbacks. If the second
        // reply came early, merge it now without sorting an intermediate list.
        self.finished = true;
        let Some(mut next) = self.pages.add(result?) else { return Ok(PageStep::Complete) };
        if paired && !second {
            self.first_done = true;
            let Some(reply) = self.waiting.take() else {
                self.finished = false;
                return Ok(PageStep::Preview);
            };
            let Some(after) = self.pages.add(reply?) else { return Ok(PageStep::Complete) };
            next = after;
        }
        Ok(PageStep::Next(next))
    }
}

/// The index of the whole place: what it is of (the place's id, hidden files shown), when it was asked for (while it
/// is on its way), when it came, and since when it may be behind.
#[derive(Default)]
struct IndexState {
    of: Option<(String, bool)>,
    asked: Option<Instant>,
    came: Option<Instant>,
    behind: Option<Instant>,
}

/// When something changed, the index is asked for again this much later (gathering a burst of changes), and at
/// most this often, unless a page built from it is shown; and at least this often while it is needed.
const INDEX_GATHER: Duration = Duration::from_secs(5);
const INDEX_EVERY: Duration = Duration::from_secs(30);
const INDEX_AT_MOST_OLD: Duration = Duration::from_secs(300);

/// One row of the folder tree at the side.
pub struct TreeRow {
    pub path: PathBuf,
    pub name: String,
    pub depth: usize,
    pub has_children: bool,
}

/// What the list and the selection give, worked out once per change of either (`FileflopApp::selected`).
#[derive(Default)]
struct Picked {
    /// The versions of the list and the selection this was worked out from.
    at: Option<(u64, u64)>,
    paths: Rc<Vec<PathBuf>>,
    size: u64,
    /// Where the one selected thing is in the list, when exactly one is.
    single: Option<usize>,
}

pub struct FileflopApp {
    pub(crate) ctx: egui::Context,
    inbox: Rc<RefCell<Vec<Job>>>,
    /// Bumps when another folder is shown, so late answers about the old one are dropped.
    pub(crate) generation: u64,
    pub settings: Prefs,
    /// The same as the server last handed them: what differs since is the person's own choice (`start::chosen`).
    pub(crate) given: Prefs,
    pub pal: Pal,
    system_dark: bool,
    /// The zoom Fileflop last asked the drawing library for.
    zoom_asked: f32,
    /// The Scratchpad: the person's pads and the one that is open.
    pub pads: crate::pads::PadsState,
    pub panel: crate::panel::PanelState,
    /// Whether the browser was told that Ctrl+F is the page's own.
    own_find: bool,
    /// Who else has files open now (opens.rs).
    pub opens: crate::opens::Opens,
    pub drag: Option<Drag>,
    /// The side list's order: a row being moved, and how (places.rs).
    pub side: crate::places::Side,
    /// What the pointer (with the things dragged, or with files from the computer) is over in this frame.
    pub drop_at: Option<DropAt>,
    /// Every place something could be dropped in this frame, for files that arrive from the computer.
    pub drop_spots: Vec<(egui::Rect, DropAt)>,
    /// Since when the pointer has been over the same folder (a folder held over opens after a moment).
    held_over: Option<(DropAt, Instant)>,
    pub undo: Option<Undo>,
    /// What the server said by itself since the last frame.
    signals: Rc<RefCell<Vec<net::Signal>>>,
    /// The connection for the server's news: asked for, and open right now.
    listening: bool,
    news_open: bool,
    news_lost: bool,
    /// When the server was last asked whether the person is still signed in, because the news was away.
    state_asked: Option<Instant>,
    /// When to quietly ask again for what is shown, because the server said it changed.
    refresh_at: Option<Instant>,
    /// While the news can't be had, the page looks again by itself now and then.
    looked_at: Instant,
    pub state: Option<State>,
    pub load_error: Option<String>,
    pub user: Option<Me>,
    /// Always "/": paths on the page are inside the folder being shown.
    pub home: PathBuf,
    /// A place and folder a link from a mail asked for, opened once the person is in.
    pub wanted: Option<(String, String)>,
    pub meta: Tracked<Meta>,
    pub place: Place,
    back: Vec<Place>,
    forward: Vec<Place>,
    pub items: Tracked<Vec<Entry>>,
    /// The folder `items` came from, and whether it is being asked for now.
    items_dir: Option<PathBuf>,
    pub listing: bool,
    /// The folder's lists asked for so far, and the newest one taken: an older answer that comes after a newer
    /// one is dropped (a list asked while files were arriving, answered after the one asked at the end).
    lists_asked: u64,
    list_taken: u64,
    pub selection: Tracked<BTreeSet<PathBuf>>,
    picked: RefCell<Picked>,
    file_totals: RefCell<Option<(u64, usize, u64)>>,
    anchor: Option<PathBuf>,
    pub index: Tracked<Vec<Entry>>,
    pub index_ready: bool,
    index_state: IndexState,
    /// How full the place shown is (room.rs).
    pub(crate) room_state: crate::room::RoomState,
    pub tree_open: Tracked<BTreeSet<PathBuf>>,
    tree_cache: Tracked<HashMap<PathBuf, Vec<(PathBuf, String)>>>,
    /// The rows of the tree as last worked out, and from what (`tree_rows`).
    #[allow(clippy::type_complexity)]
    tree_rows: RefCell<(Option<(u64, u64, PathBuf, usize)>, Rc<Vec<TreeRow>>)>,
    /// The side list's numbers, and the version of the index they are of (`index_numbers`).
    index_numbers: RefCell<(Option<u64>, (usize, u64, u64))>,
    /// The trash's order and the links' files, and the versions they are of.
    trash_order: RefCell<(Option<u64>, Rc<Vec<usize>>)>,
    #[allow(clippy::type_complexity)]
    target_folders: RefCell<(Option<(u64, PathBuf, bool, Vec<PathBuf>)>, Rc<Vec<PathBuf>>)>,
    #[allow(clippy::type_complexity)]
    link_entries: RefCell<(Option<(u64, u64, u64, PathBuf)>, Rc<Vec<(fileflop_shared::meta::Link, Option<Entry>)>>)>,
    pub thumbs: Thumbs,
    pub logo: egui::TextureHandle,
    /// Which of this Fileflop's pictures `logo` shows (`Looks::picture`; 0: Fileflop's own).
    pub logo_for: u64,
    /// The theme whose tile `logo` shows while it is Fileflop's own.
    pub logo_theme: String,
    pub search: String,
    pub focus_search: bool,
    /// What the server found inside files for the search (`inside.rs`).
    pub inside: crate::inside::Inside,
    /// Only things rated at least this are listed (0: everything).
    pub min_rating: u8,
    /// A folder's size, asked for with a click: which folder, and the answer once it is here.
    pub folder_size: Option<SizeAsk>,
    /// In a narrow window the side list and the details panel are hidden until asked for.
    pub side_open: bool,
    pub details_open: bool,
    pub narrow: bool,
    pub tiny: bool,
    pub viewer: Option<Viewer>,
    /// The PDF of all the pages of the file looked at, when the table shows it so (`as_pdf.rs`).
    pub as_pdf: crate::as_pdf::AsPdf,
    /// The page's own editor for a text or code file (`textedit.rs`), over everything else while open.
    pub text_editor: Option<crate::textedit::TextEditor>,
    /// Two text files being compared (the whole window).
    pub compare: Option<crate::compare::Compare>,
    /// Markdown is shown as its text, not formatted (the "Formatted | Text" switch; for this visit only).
    pub md_as_text: bool,
    /// Pictures that Markdown shows, by place and path.
    pub md_pictures: HashMap<(String, String), MdPicture>,
    /// The element laid over the viewer for a video, sound or PDF (media.rs).
    pub media: crate::media::Overlay,
    pub dialog: Option<Dialog>,
    pub dialog_shown: bool,
    pub toasts: Vec<Toast>,
    pub actions: Vec<Action>,
    pub busy: usize,
    /// Uploads on their way, and the card that shows them (uploads.rs).
    pub uploads: crate::uploads::Uploads,
    pub detail: Option<Detail>,
    pub tag_input: String,
    pub scroll_top: bool,
    /// How far down what the page shows reaches (`page_reaches`).
    pub page_low: Option<f32>,
    pub roots: Vec<RootInfo>,
    pub root: usize,
    pub remotes: Vec<RemoteInfo>,
    pub sign_in: SignIn,
    pub remote: Option<Remote>,
    pub forms: Forms,
    /// People, sections and mounts, as the Settings pages show them.
    pub admin: AdminView,
    /// The other people, for choosing whom to share with (None: not asked yet, or on the way).
    pub people: Option<Vec<Person>>,
    /// The groups, for choosing whom to share with (None: not asked yet).
    pub share_groups: Option<Vec<GroupName>>,
    /// The folders the person shares with others.
    pub my_shares: Vec<ShareView>,
    was_focused: bool,
    /// The Comments tab of the details panel.
    pub comments: crate::comments::CommentsState,
    /// The person's collections, and the one being shown.
    pub collections: crate::collections::CollectionsState,
    /// What is starred in all the person's places (`starred.rs`).
    pub starred: crate::starred::StarredState,
    /// Fields of one's own being typed in the details panel.
    pub own_fields: crate::fields::FieldsState,
    /// The listings of the folders along the way, for the files shown as columns (`columns.rs`).
    pub columns: crate::columns::ColumnsState,
    /// What the server told about the things of the folder shown, for some of the list's columns.
    pub about: crate::listcols::AboutState,
    /// The page's address in the browser (address.rs).
    pub address: crate::address::AddressState,
}

impl FileflopApp {
    pub fn new(ctx: &egui::Context) -> Self {
        let dark = ctx.input(|i| i.raw.system_theme.map(|t| t == egui::Theme::Dark)).unwrap_or(true);
        let logo_theme = crate::brand::theme_of("auto", dark).to_string();
        let logo = crate::brand::texture(ctx, &logo_theme);
        let mut app = Self {
            ctx: ctx.clone(),
            inbox: Rc::new(RefCell::new(Vec::new())),
            generation: 0,
            settings: Prefs::default(),
            given: Prefs::default(),
            pal: Pal::dark(),
            system_dark: dark,
            zoom_asked: 1.0,
            pads: Default::default(),
            panel: Default::default(),
            drag: None,
            side: Default::default(),
            drop_at: None,
            drop_spots: Vec::new(),
            held_over: None,
            undo: None,
            own_find: false,
            opens: Default::default(),
            signals: Rc::new(RefCell::new(Vec::new())),
            listening: false,
            news_open: false,
            news_lost: false,
            state_asked: None,
            refresh_at: None,
            looked_at: Instant::now(),
            state: None,
            load_error: None,
            user: None,
            home: PathBuf::from("/"),
            meta: Tracked::default(),
            place: Place::Files(PathBuf::from("/")),
            back: Vec::new(),
            forward: Vec::new(),
            items: Tracked::default(),
            items_dir: None,
            listing: false,
            lists_asked: 0,
            list_taken: 0,
            selection: Tracked::default(),
            picked: Default::default(),
            file_totals: Default::default(),
            anchor: None,
            index: Tracked::default(),
            index_ready: false,
            index_state: IndexState::default(),
            room_state: Default::default(),
            tree_open: Tracked::default(),
            tree_cache: Tracked::default(),
            tree_rows: Default::default(),
            index_numbers: Default::default(),
            trash_order: Default::default(),
            target_folders: Default::default(),
            link_entries: Default::default(),
            thumbs: Thumbs::new(),
            logo,
            logo_for: 0,
            logo_theme,
            search: String::new(),
            focus_search: false,
            inside: Default::default(),
            min_rating: 0,
            folder_size: None,
            side_open: false,
            details_open: false,
            narrow: false,
            tiny: false,
            viewer: None,
            as_pdf: None,
            text_editor: None,
            compare: None,
            md_as_text: false,
            md_pictures: HashMap::new(),
            media: Default::default(),
            dialog: None,
            dialog_shown: false,
            toasts: Vec::new(),
            actions: Vec::new(),
            busy: 0,
            uploads: Default::default(),
            detail: None,
            tag_input: String::new(),
            scroll_top: false,
            page_low: None,
            roots: Vec::new(),
            root: 0,
            remotes: Vec::new(),
            sign_in: SignIn::default(),
            remote: None,
            forms: Forms::default(),
            admin: AdminView::default(),
            people: None,
            share_groups: None,
            my_shares: Vec::new(),
            was_focused: true,
            comments: Default::default(),
            wanted: fileflop_shared::api::open_link(&crate::net::fragment()),
            collections: Default::default(),
            starred: Default::default(),
            own_fields: Default::default(),
            columns: Default::default(),
            about: Default::default(),
            address: Default::default(),
        };
        theme::install_fonts(ctx);
        crate::lang::install();
        app.apply_theme(ctx);
        app.load_state();
        app.hear_folder_drops();
        app.hear_pastes();
        app
    }

    // ───────────────────────── asking the server ─────────────────────────

    /// Hands work from a callback to the next frame, and asks for that frame.
    pub(crate) fn later(&self) -> impl Fn(Job) + Clone + 'static {
        let (inbox, ctx) = (self.inbox.clone(), self.ctx.clone());
        move |job: Job| {
            inbox.borrow_mut().push(job);
            ctx.request_repaint();
        }
    }

    pub(crate) fn repaint_after(&self, wait: Duration) {
        self.ctx.request_repaint_after(wait);
    }

    pub(crate) fn send_raw(&self, method: &'static str, url: String, body: Body, done: impl FnOnce(&mut FileflopApp, Result<Vec<u8>, String>) + 'static) {
        let (inbox, ctx) = (self.inbox.clone(), self.ctx.clone());
        net::spawn(async move {
            let answer = net::fetch(method, &url, body).await;
            let (signed_out, result) = answer_of(answer);
            inbox.borrow_mut().push(Box::new(move |app: &mut FileflopApp| {
                if signed_out && app.user.is_some() {
                    app.signed_out();
                    app.sign_in.error = Some(t("You were signed out. Please sign in again.").into());
                    return;
                }
                done(app, result)
            }));
            ctx.request_repaint();
        });
    }

    /// Asks for a picture the server draws (a preview), read into pixels on the way (`pixels.rs`); None when the
    /// server has none or it can't be read.
    fn get_picture(&self, url: String, done: impl FnOnce(&mut FileflopApp, Option<crate::pixels::Pixels>) + 'static) {
        let (inbox, ctx) = (self.inbox.clone(), self.ctx.clone());
        net::spawn(async move {
            let (signed_out, pixels) = match crate::pixels::fetch(&url).await {
                Ok(p) => (false, p),
                Err((0, _)) => (false, None),
                Err((status, bytes)) => (answer_of(Ok((status, bytes))).0, None),
            };
            inbox.borrow_mut().push(Box::new(move |app: &mut FileflopApp| {
                if signed_out && app.user.is_some() {
                    app.signed_out();
                    app.sign_in.error = Some(t("You were signed out. Please sign in again.").into());
                    return;
                }
                done(app, pixels)
            }));
            ctx.request_repaint();
        });
    }

    fn send<T: DeserializeOwned + 'static>(&self, method: &'static str, url: String, body: Body, done: impl FnOnce(&mut FileflopApp, Result<T, String>) + 'static) {
        self.send_raw(method, url, body, move |app, r| {
            let r = r.and_then(|bytes| serde_json::from_slice::<T>(&bytes).map_err(|_| t("The server's answer couldn't be read.").to_string()));
            done(app, r)
        });
    }

    pub fn get<T: DeserializeOwned + 'static>(&self, url: String, done: impl FnOnce(&mut FileflopApp, Result<T, String>) + 'static) {
        self.send("GET", url, Body::Empty, done);
    }

    pub fn post<B: serde::Serialize, T: DeserializeOwned + 'static>(&self, url: &str, body: &B, done: impl FnOnce(&mut FileflopApp, Result<T, String>) + 'static) {
        let text = serde_json::to_string(body).unwrap_or_default();
        self.send("POST", url.to_string(), Body::Json(text), done);
    }

    /// The id of the folder being shown. While a collection is shown, its things are read through it (see
    /// `fileflop_shared::collections::ROOT_MARK`).
    pub fn root_id(&self) -> String {
        match &self.place {
            Place::Collection(key) => format!("{}{}", fileflop_shared::collections::ROOT_MARK, fileflop_shared::collections::split_key(key).0),
            _ => self.place_root_id(),
        }
    }

    /// The id of the person's place the side list has chosen (also while a collection is shown).
    pub fn place_root_id(&self) -> String {
        self.roots.get(self.root).map(|r| r.id.clone()).unwrap_or_default()
    }

    /// The address of a file of the folder being shown.
    pub fn file_url(&self, path: &Path, mode: &str) -> String {
        let (root, path) = self.read_at(path);
        net::url("/api/file", &[("root", &root), ("path", &path), ("mode", mode)])
    }

    // ───────────────────────── signing in ─────────────────────────

    pub fn load_state(&mut self) {
        self.get("/api/state".into(), |app, r: Result<State, String>| match r {
            Ok(s) => app.apply_state(s),
            Err(e) => app.load_error = Some(e),
        });
    }

    /// Everything the server says at the start or after signing in.
    fn apply_state(&mut self, s: State) {
        self.load_error = None;
        self.sign_in.waiting = false;
        if let Some(e) = &s.sign_in_error {
            self.sign_in.error = Some(e.clone());
        }
        self.thumbs.kinds = s.thumb_kinds.clone();
        let entering = self.user.is_none() && s.me.is_some();
        self.user = s.me.clone();
        self.roots = s.roots.clone();
        self.remotes = s.remotes.clone();
        if s.me.is_some() {
            self.settings = s.prefs.clone();
            self.given = s.prefs.clone();
            let ctx = self.ctx.clone();
            self.apply_theme(&ctx);
            self.listen();
        }
        if s.first_run && s.me.is_none() {
            if !matches!(self.dialog, Some(Dialog::Welcome { .. })) {
                self.dialog = Some(Dialog::Welcome { samples: true, name: String::new(), password: String::new(), error: None });
            }
        } else if matches!(self.dialog, Some(Dialog::Welcome { .. })) {
            self.dialog = None;
        }
        // The Scratchpad switched off while it is open: back to the files.
        if !s.rights.pad && self.place == Place::Pads {
            self.go(Place::Files(self.home.clone()));
        }
        self.state = Some(s);
        self.follow_looks();
        // The editors are fetched ahead, so the first file opened in one doesn't wait for its download.
        if self.user.is_some() && self.features().editing {
            let folders: Vec<String> = self.state.iter().flat_map(|s| &s.editors).filter(|e| e.found).map(|e| e.folder.clone()).collect();
            net::fetch_editors(&folders);
        }
        if entering {
            self.sign_in = SignIn::default();
            self.show_start();
            self.load_shares();
            if let Some((root, path)) = self.wanted.take() {
                // (A collection shared with the person, from a mail.)
                if let Some(id) = root.strip_prefix(fileflop_shared::collections::ROOT_MARK) {
                    self.collections_load();
                    self.go(Place::Collection(id.to_string()));
                } else if let Some(i) = self.roots.iter().position(|r| r.id == root) {
                    self.show_root(i);
                    if !path.is_empty() {
                        self.go(Place::Files(self.home.join(path)));
                    }
                }
            }
            self.address_entered();
        }
    }

    pub fn first_user(&mut self, name: &str, password: &str, samples: bool) -> Result<(), String> {
        if password.chars().count() < 8 {
            return Err(t("A password needs at least 8 characters.").into());
        }
        let body = FirstRun { name: name.trim().to_string(), password: password.to_string(), samples };
        self.busy += 1;
        self.post("/api/first", &body, |app, r: Result<State, String>| {
            app.busy = app.busy.saturating_sub(1);
            match r {
                Ok(s) => {
                    app.dialog = None;
                    app.apply_state(s);
                }
                Err(e) => {
                    if let Some(Dialog::Welcome { error, .. }) = &mut app.dialog {
                        *error = Some(e);
                    }
                }
            }
        });
        Ok(())
    }

    pub fn try_sign_in(&mut self) {
        let body = fileflop_shared::api::SignIn { name: self.sign_in.name.clone(), password: std::mem::take(&mut self.sign_in.password) };
        self.sign_in.waiting = true;
        self.sign_in.error = None;
        self.post("/api/sign-in", &body, |app, r: Result<State, String>| {
            app.sign_in.waiting = false;
            match r {
                Ok(s) => app.apply_state(s),
                Err(e) => app.sign_in.error = Some(e),
            }
        });
    }

    /// Sends the browser to the organisation's sign-in; it comes back to Fileflop by itself.
    pub fn provider_sign_in(&mut self) {
        self.sign_in.waiting = true;
        self.address_keep_for_sign_in();
        net::go_to("/oidc/start");
    }

    pub fn sign_out(&mut self) {
        self.post("/api/sign-out", &(), |app, _: Result<bool, String>| {
            app.signed_out();
            app.address_forget();
            app.load_state();
        });
    }

    // ───────────────────────── the server's news ─────────────────────────

    /// Opens the connection on which the server says what changed elsewhere (another browser, another
    /// person in a shared section, another program), so this page shows it by itself.
    fn listen(&mut self) {
        if self.listening {
            return;
        }
        self.listening = true;
        let (signals, ctx) = (self.signals.clone(), self.ctx.clone());
        net::listen(move |s| {
            signals.borrow_mut().push(s);
            ctx.request_repaint();
        });
    }

    fn take_news(&mut self, ctx: &egui::Context) {
        let signals: Vec<net::Signal> = self.signals.borrow_mut().drain(..).collect();
        for s in signals {
            match s {
                net::Signal::Open => {
                    // Whatever happened while the connection was away is fetched once.
                    if self.news_lost {
                        self.refresh_at = Some(Instant::now());
                    }
                    self.news_open = true;
                    self.news_lost = false;
                    self.opens_old();
                    // An open pad asks what it missed while the news was away, and the list is read again.
                    self.pad_ask();
                    if self.pads.loaded {
                        self.pads_load();
                    }
                }
                net::Signal::Lost => {
                    let was_open = std::mem::replace(&mut self.news_open, false);
                    self.news_lost = true;
                    if was_open || self.state_asked.is_none_or(|t| t.elapsed() > Duration::from_secs(30)) {
                        self.state_asked = Some(Instant::now());
                        // Signed out elsewhere, or switched off? The state says; else the browser reconnects.
                        self.get("/api/state".into(), |app, r: Result<State, String>| {
                            if let Ok(s) = r {
                                if s.me.is_none() && app.user.is_some() {
                                    app.signed_out();
                                    app.apply_state(s);
                                }
                            }
                        });
                    }
                }
                net::Signal::News(text) => match serde_json::from_str::<News>(&text) {
                    Ok(News::Changed { root, .. }) => {
                        // (A collection shown holds things of any place: it looks again at any change.)
                        if root.is_empty() || root == self.place_root_id() || self.shown_collection().is_some() {
                            // A moment's wait gathers a burst of changes into one look.
                            self.refresh_at.get_or_insert(Instant::now() + Duration::from_millis(300));
                        }
                    }
                    Ok(News::Places) => {
                        self.refresh_roots();
                        // (External storage shown may have been changed: listed again, where it is now.)
                        if self.place == Place::Remote {
                            self.remote_list();
                        }
                        // (A collection may have been shared with the person, or stopped being.)
                        self.collections_load();
                        if let Place::Collection(key) = self.place.clone() {
                            self.collection_load(&key);
                        }
                        // (A group or a right that changed may take a shared pad away, or bring one.)
                        if self.place == Place::Pads {
                            self.pads_load();
                        }
                    }
                    Ok(News::Pad(edit)) => self.pad_news(edit),
                    Ok(News::Pads) => self.pads_load(),
                    Ok(News::Opens) => self.opens_old(),
                    Ok(News::Closed) => {
                        // Signed out or switched off: the state says so. Otherwise connect again and look.
                        net::stop_listening();
                        self.listening = false;
                        self.news_open = false;
                        self.get("/api/state".into(), |app, r: Result<State, String>| match r {
                            Ok(s) if s.me.is_none() => {
                                if app.user.is_some() {
                                    app.signed_out();
                                    app.apply_state(s);
                                }
                            }
                            _ => {
                                app.listen();
                                app.refresh_at = Some(Instant::now());
                            }
                        });
                    }
                    // (`Here`: only a sign of life, net.rs.)
                    Ok(News::Here) | Err(_) => {}
                },
            }
        }
        if self.user.is_none() {
            self.refresh_at = None;
            return;
        }
        // Without the news (a proxy that cuts it, a server that is away) the page looks every half minute.
        if self.listening && !self.news_open && self.looked_at.elapsed() > Duration::from_secs(30) && ctx.input(|i| i.focused) {
            self.refresh_at.get_or_insert(Instant::now());
        }
        if let Some(at) = self.refresh_at {
            let now = Instant::now();
            if at > now {
                ctx.request_repaint_after(at - now);
            } else if self.busy == 0 {
                self.refresh_at = None;
                self.looked_at = now;
                if self.place == Place::Remote {
                    // (FTP servers, buckets and shares are only asked when the person does something there.)
                } else {
                    self.reload_quietly();
                }
            } else {
                ctx.request_repaint_after(Duration::from_millis(200));
            }
        }
        if self.listening && !self.news_open {
            ctx.request_repaint_after(Duration::from_secs(31));
        }
    }

    /// Is the connection that brings the server's news there?
    pub fn news_open(&self) -> bool {
        self.news_open
    }

    /// Forgets everything about the person who was signed in.
    pub(crate) fn signed_out(&mut self) {
        let uploading = self.uploads.stop_all();
        self.busy = self.busy.saturating_sub(uploading);
        self.pads = Default::default();
        self.starred_forget();
        net::stop_listening();
        self.listening = false;
        self.news_open = false;
        self.refresh_at = None;
        self.generation += 1;
        self.user = None;
        self.viewer = None;
        self.text_editor = None;
        self.md_pictures.clear();
        self.dialog = None;
        self.remote = None;
        self.roots.clear();
        self.remotes.clear();
        self.items.clear();
        self.items_dir = None;
        self.index.clear();
        self.index_ready = false;
        self.index_state = IndexState::default();
        self.tree_cache.clear();
        self.selection.clear();
        *self.meta = Meta::default();
        self.place = Place::Files(self.home.clone());
        self.back.clear();
        self.forward.clear();
        self.sign_in = SignIn::default();
        // (What was typed in the control panel, secrets with it, goes with the session.)
        self.forms = Forms::default();
        self.panel.start = Default::default();
        self.admin = AdminView::default();
        self.people = None;
        self.my_shares.clear();
        self.thumbs.clear("");
        self.comments = Default::default();
        self.collections = Default::default();
    }

    // ───────────────────────── looks ─────────────────────────

    pub fn apply_theme(&mut self, ctx: &egui::Context) {
        let shown = self.theme_shown();
        self.pal = Pal::named(&shown, self.system_dark);
        theme::apply(ctx, &self.pal);
        // Fileflop's own logo comes in the colours of the theme.
        let tile = crate::brand::theme_of(&shown, self.system_dark);
        if self.logo_for == 0 && self.logo_theme != tile {
            self.logo_theme = tile.to_string();
            self.logo = crate::brand::texture(ctx, tile);
        }
        self.apply_zoom(ctx);
    }

    /// Draws the whole page at the person's zoom.
    pub fn apply_zoom(&mut self, ctx: &egui::Context) {
        self.settings.zoom = fileflop_shared::meta::zoom_in_range(self.settings.zoom);
        self.zoom_asked = self.settings.zoom;
        ctx.set_zoom_factor(self.settings.zoom);
    }

    /// Sets the zoom, shows it and keeps it.
    pub fn set_zoom(&mut self, ctx: &egui::Context, zoom: f32) {
        self.settings.zoom = zoom;
        self.apply_zoom(ctx);
        self.save_settings();
    }

    /// A zoom that didn't come from Fileflop's own buttons (the keys Ctrl or Cmd with +, - and 0, where
    /// the page gets them) is taken over and kept like one that did.
    fn follow_key_zoom(&mut self, ctx: &egui::Context) {
        let now = ctx.zoom_factor();
        if (now - self.zoom_asked).abs() > 0.001 {
            self.set_zoom(ctx, now);
        }
    }

    /// Keeps the person's choices on the server, so they follow them to any browser.
    pub fn save_settings(&self) {
        if self.user.is_some() {
            self.post("/api/prefs", &fileflop_shared::start::chosen(&self.settings, &self.given), |app, r: Result<Prefs, String>| {
                if let Err(e) = r {
                    app.oops(tf("Your choices couldn't be kept: {error}", &[("error", &e)]));
                }
            });
        }
    }

    pub fn server_settings(&self) -> ServerSettings {
        self.state.as_ref().map(|s| s.server.clone()).unwrap_or_default()
    }

    pub fn save_server(&mut self, s: ServerSettings) {
        if let Some(st) = &mut self.state {
            st.server = s.clone();
        }
        self.admin_op(AdminOp::SaveServer(s), |app, r| match r {
            Ok(()) => app.load_state(),
            Err(e) => app.oops(e),
        });
    }

    // ───────────────────────── the control panel's own (plan 022) ─────────────────────────

    /// Whole features as an admin switched them (everything on before the server has said).
    pub fn features(&self) -> Features {
        Features::of(&self.server_settings())
    }

    /// This Fileflop's name, picture and default theme.
    pub fn site_looks(&self) -> Looks {
        self.state.as_ref().map(|s| s.looks.clone()).unwrap_or_default()
    }

    /// The theme drawn: the person's, or for "auto" this Fileflop's default when an admin chose one.
    pub fn theme_shown(&self) -> String {
        let looks = self.site_looks();
        if self.settings.theme == "auto" {
            if !looks.theme.is_empty() {
                return looks.theme;
            }
            // Like the system, with this Fileflop's own themes for light and dark when it has them.
            let own = if self.system_dark { looks.auto_dark } else { looks.auto_light };
            if !own.is_empty() {
                return own;
            }
        }
        self.settings.theme.clone()
    }

    /// After the server said where things stand: the picture and the theme follow the looks.
    pub fn follow_looks(&mut self) {
        let ctx = self.ctx.clone();
        self.apply_theme(&ctx);
        let looks = self.site_looks();
        if self.state.is_some() {
            net::tab_icon(&looks.tab_icon_mark(), looks.tab_icon == "logo");
        }
        let want = looks.picture;
        if want == self.logo_for {
            return;
        }
        self.logo_for = want;
        if want == 0 {
            self.logo_theme = crate::brand::theme_of(&self.theme_shown(), self.system_dark).to_string();
            self.logo = crate::brand::texture(&ctx, &self.logo_theme);
            return;
        }
        let url = net::url(PICTURE_ROUTE, &[("v", &want.to_string())]);
        self.send_raw("GET", url, Body::Empty, move |app, r| {
            // (A newer picture may have been asked for meanwhile; and a picture that can't be read leaves the logo.)
            let Ok(bytes) = r else { return };
            if app.logo_for != want {
                return;
            }
            if let Ok(img) = image::load_from_memory_with_format(&bytes, image::ImageFormat::Png) {
                let img = img.to_rgba8();
                let size = [img.width() as usize, img.height() as usize];
                app.logo = app.ctx.load_texture("logo", egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw()), egui::TextureOptions::LINEAR);
            }
        });
    }

    /// Where the logo goes inside the square `r`: all of it, its sides kept as they are (a picture of its own
    /// needn't be square).
    pub fn logo_in(&self, r: egui::Rect) -> egui::Rect {
        let [w, h] = self.logo.size();
        let k = r.width().min(r.height()) / (w.max(h).max(1) as f32);
        egui::Rect::from_center_size(r.center(), egui::vec2(w as f32 * k, h as f32 * k))
    }

    /// An admin change of the control panel's own; then the page asks where things stand.
    pub fn control_op(&mut self, op: AdminOp, done_text: &'static str) {
        self.admin_op(op, move |app, r| match r {
            Ok(()) => {
                app.load_state();
                if !done_text.is_empty() {
                    app.toast(done_text);
                }
            }
            Err(e) => app.oops(e),
        });
    }

    /// "Choose a picture…": a file from the computer, sent as it is (the server checks it).
    #[cfg(target_arch = "wasm32")]
    pub fn choose_picture(&mut self) {
        let (inbox, ctx) = (self.inbox.clone(), self.ctx.clone());
        net::pick_files(move |files| {
            let Some(file) = files.into_iter().next() else { return };
            net::spawn(async move {
                let read = net::read_file(&file).await;
                inbox.borrow_mut().push(Box::new(move |app: &mut FileflopApp| match read {
                    Ok(bytes) if bytes.len() > MOST_PICTURE => app.oops(tf("That picture is too big: it may have at most {n} KB.", &[("n", &(MOST_PICTURE / 1024))])),
                    Ok(bytes) => app.control_op(AdminOp::SetPicture { bytes }, t("The picture is in")),
                    Err(e) => app.oops(e),
                }));
                ctx.request_repaint();
            });
        });
    }

    /// (The picture program has no files to choose.)
    #[cfg(not(target_arch = "wasm32"))]
    pub fn choose_picture(&mut self) {}

    /// "Upload a folder…": a folder from the computer, with what is inside it, into the folder shown.
    #[cfg(target_arch = "wasm32")]
    pub fn choose_folder_upload(&mut self) {
        let (inbox, ctx) = (self.inbox.clone(), self.ctx.clone());
        net::pick_folder(move |files| {
            inbox.borrow_mut().push(Box::new(move |app: &mut FileflopApp| app.upload_folder(files)));
            ctx.request_repaint();
        });
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn choose_folder_upload(&mut self) {}

    /// A folder dropped onto the page from the computer is uploaded with what is inside it, as "Upload a
    /// folder…" does, into the folder shown, while it is still being read (uploads.rs, `folder_drop_came`).
    #[cfg(target_arch = "wasm32")]
    fn hear_folder_drops(&self) {
        let (inbox, ctx) = (self.inbox.clone(), self.ctx.clone());
        net::on_folder_drop(move |drop, top, files, unread, last| {
            inbox.borrow_mut().push(Box::new(move |app: &mut FileflopApp| app.folder_drop_came(drop, top, files, unread, last)));
            ctx.request_repaint();
        });
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn hear_folder_drops(&self) {}

    // ───────────────────────── people and their folders ─────────────────────────

    /// May the signed-in person change things in the folder being shown?
    pub fn writable(&self) -> bool {
        self.roots.get(self.root).map(|r| r.writable).unwrap_or(false)
    }

    pub fn check_writable(&self) -> Result<(), String> {
        if self.writable() {
            Ok(())
        } else {
            Err(t("You can look here, but not change anything.").into())
        }
    }

    /// The name of the folder being shown: "My files", a shared section, a mount.
    pub fn root_name(&self) -> String {
        // (The server names a person's own place "My files", in English: shown in the page's language.)
        self.roots.get(self.root).map(|r| if r.kind == fileflop_shared::api::RootKind::Home && r.name == "My files" { crate::lang::t("My files").to_string() } else { r.name.clone() }).unwrap_or_else(|| crate::lang::t("My files").into())
    }

    pub fn may_open_panel_page(&self, page: &str) -> bool {
        self.user.as_ref().is_some_and(|u| if page == "log" { u.audit_log } else { u.admin })
    }

    pub fn is_admin(&self) -> bool {
        self.user.as_ref().map(|u| u.is_admin()).unwrap_or(false)
    }

    /// What kind of place is being shown.
    pub fn root_kind(&self) -> Option<RootKind> {
        self.roots.get(self.root).map(|r| r.kind)
    }

    /// Is the place being shown someone else's folder, shared with this person?
    pub fn in_shared(&self) -> bool {
        self.root_kind() == Some(RootKind::Shared)
    }

    /// Whose folder is shown, when someone shared it with this person.
    pub fn shared_by(&self) -> Option<String> {
        self.roots.get(self.root).filter(|r| r.kind == RootKind::Shared).map(|r| r.owner.clone())
    }

    /// Asks again which folders the person has, after people, sections or mounts changed.
    pub fn refresh_roots(&mut self) {
        // (What the person shares may have changed too: a folder renamed, moved or put in the trash.)
        self.load_shares();
        self.get("/api/state".into(), |app, r: Result<State, String>| {
            let Ok(s) = r else { return };
            let shown = app.roots.get(app.root).map(|r| r.id.clone());
            app.roots = s.roots.clone();
            app.remotes = s.remotes.clone();
            app.user = s.me.clone();
            app.thumbs.kinds = s.thumb_kinds.clone();
            app.state = Some(s);
            app.follow_looks();
            match shown.and_then(|id| app.roots.iter().position(|r| r.id == id)) {
                Some(i) => app.root = i,
                // (Gone, or there is none: the first place there is, or the page for no places.)
                None if app.place != Place::Remote => app.show_start(),
                None => app.root = usize::MAX,
            }
            if let Some(r) = &app.remote {
                if !app.remotes.iter().any(|m| m.id == r.mount.id) {
                    app.remote = None;
                    app.show_start();
                }
            }
        });
    }

    /// Shows one of the person's folders (their own, a shared section, a mount).
    pub fn show_root(&mut self, index: usize) {
        let Some(root) = self.roots.get(index).cloned() else { return };
        let same = index == self.root;
        self.root = index;
        self.viewer = None;
        self.remote = None;
        if same {
            self.go(Place::Files(self.home.clone()));
            return;
        }
        self.generation += 1;
        self.thumbs.clear(&root.id);
        *self.meta = Meta::default();
        self.back.clear();
        self.forward.clear();
        self.tree_open.clear();
        self.selection.clear();
        self.search.clear();
        self.items.clear();
        self.items_dir = None;
        self.place = Place::Files(self.home.clone());
        self.reload();
    }

    pub fn admin_op(&mut self, op: AdminOp, done: impl FnOnce(&mut FileflopApp, Result<(), String>) + 'static) {
        self.busy += 1;
        self.post("/api/admin", &op, move |app, r: Result<AdminView, String>| {
            app.busy = app.busy.saturating_sub(1);
            match r {
                Ok(v) => {
                    app.take_admin(v);
                    app.refresh_roots();
                    done(app, Ok(()))
                }
                Err(e) => done(app, Err(e)),
            }
        });
    }

    pub fn load_admin(&mut self) {
        self.get("/api/admin".into(), |app, r: Result<AdminView, String>| {
            if let Ok(v) = r {
                app.take_admin(v);
            }
        });
    }

    /// What the server says of its settings. The forms take it as what is saved; what is typed in them and not
    /// saved yet stays (`panel::draft`).
    pub fn take_admin(&mut self, v: AdminView) {
        use crate::panel::Draft;
        self.forms.provider.load(crate::panel::ProviderSnap::of(&v.provider));
        self.forms.access.load(crate::panel::AccessSnap::of(&v.access));
        self.forms.directory.load_view(&v.directory);
        self.forms.mail.load_view(&v.mail);
        self.forms.meaning.load_view(&v.meaning);
        self.admin = v;
    }

    /// Lists a folder of the server in the folder chooser.
    pub fn pick_folder_at(&mut self, path: String) {
        self.get(net::url("/api/folders", &[("path", &path)]), |app, r: Result<FolderList, String>| {
            if let Some(Dialog::PickFolder { list, error, .. }) = &mut app.dialog {
                match r {
                    Ok(l) => {
                        *list = Some(l);
                        *error = None;
                    }
                    Err(e) => *error = Some(e),
                }
            }
        });
    }

    // ───────────────────────── FTP, S3 and SMB mounts ─────────────────────────

    pub(crate) fn open_remote(&mut self, id: &str) {
        let Some(mount) = self.remotes.iter().find(|m| m.id == id).cloned() else { return };
        self.viewer = None;
        self.remote = Some(Remote { mount, path: String::new(), entries: Vec::new(), loading: false, error: None, selected: None });
        self.selection.clear();
        if self.place != Place::Remote {
            self.go(Place::Remote);
        }
        self.remote_list();
    }

    /// Asks the server what is in the folder being shown.
    pub fn remote_list(&mut self) {
        let Some(r) = &mut self.remote else { return };
        r.error = None;
        r.selected = None;
        r.loading = true;
        let (mount, path) = (r.mount.id.clone(), r.path.clone());
        let url = net::url("/api/remote/list", &[("mount", &mount), ("path", &path)]);
        self.get(url, move |app, res: Result<Vec<RemoteEntry>, String>| {
            if let Some(r) = app.remote.as_mut().filter(|r| r.mount.id == mount && r.path == path) {
                r.loading = false;
                match res {
                    Ok(entries) => r.entries = entries,
                    Err(e) => r.error = Some(e),
                }
            }
        });
    }

    pub fn remote_go(&mut self, path: String) {
        if let Some(r) = &mut self.remote {
            r.path = path;
            r.entries.clear();
        }
        self.remote_list();
    }

    pub fn remote_join(&self, name: &str) -> String {
        match &self.remote {
            Some(r) if !r.path.is_empty() => format!("{}/{name}", r.path),
            _ => name.to_string(),
        }
    }

    fn remote_op(&mut self, op: RemoteOp, relist: bool) {
        let Some(r) = &self.remote else { return };
        self.busy += 1;
        let body = RemoteRequest { mount: r.mount.id.clone(), op };
        self.post("/api/remote/op", &body, move |app, res: Result<OpResult, String>| {
            app.busy = app.busy.saturating_sub(1);
            match res {
                Ok(done) => {
                    app.toast(done.text);
                    if relist {
                        app.remote_list();
                    }
                }
                Err(e) => app.oops(e),
            }
        });
    }

    fn remote_writable(&mut self) -> bool {
        let ok = self.remote.as_ref().map(|r| r.mount.writable).unwrap_or(false);
        if !ok {
            self.oops(t("You can look here, but not change anything."));
        }
        ok
    }

    fn remote_url(&self, name: &str, mode: &str) -> Option<String> {
        let r = self.remote.as_ref()?;
        Some(net::url("/api/remote/file", &[("mount", &r.mount.id), ("path", &self.remote_join(name)), ("mode", mode)]))
    }

    /// Downloads a file of the server to the person's computer, or copies it into "My files".
    pub fn remote_fetch(&mut self, name: &str, to_home: bool) {
        if to_home {
            let path = self.remote_join(name);
            self.remote_op(RemoteOp::ToHome { path }, false);
        } else if let Some(u) = self.remote_url(name, "download") {
            net::download(&u);
        }
    }

    /// Shows a file of the server in a tab of the browser.
    pub fn remote_look(&mut self, name: &str) {
        if let Some(u) = self.remote_url(name, "inline") {
            net::open_tab(&u);
        }
    }

    pub fn remote_new_folder(&mut self, name: &str) -> Result<(), String> {
        valid_name(name)?;
        if self.remote_writable() {
            let path = self.remote_join(name.trim());
            self.remote_op(RemoteOp::NewFolder { path }, true);
        }
        Ok(())
    }

    pub fn remote_rename(&mut self, from: &str, name: &str) -> Result<(), String> {
        valid_name(name)?;
        if self.remote_writable() {
            let (a, b) = (self.remote_join(from), self.remote_join(name.trim()));
            self.remote_op(RemoteOp::Rename { from: a, to: b }, true);
        }
        Ok(())
    }

    pub fn remote_delete(&mut self, name: &str, is_dir: bool) {
        if self.remote_writable() {
            let path = self.remote_join(name);
            self.remote_op(RemoteOp::Remove { path, is_dir }, true);
        }
    }

    // ───────────────────────── messages ─────────────────────────

    pub fn toast(&mut self, text: impl Into<String>) {
        let text = text.into();
        if !text.is_empty() {
            self.toasts.push(Toast { text, bad: false, at: Instant::now() });
        }
    }

    pub fn oops(&mut self, text: impl Into<String>) {
        self.toasts.push(Toast { text: text.into(), bad: true, at: Instant::now() });
    }

    pub fn rel(&self, path: &Path) -> String {
        model::rel(&self.home, path)
    }

    pub fn starred(&self, path: &Path) -> bool {
        self.meta.stars.contains(&self.rel(path)) || self.elsewhere(path).is_some()
    }

    /// The folder new things go into: the one being shown, or the top.
    pub fn current_dir(&self) -> PathBuf {
        match &self.place {
            Place::Files(d) => d.clone(),
            _ => self.home.clone(),
        }
    }

    /// Something of the folder being shown, from what the page knows.
    pub fn known(&self, path: &Path) -> Option<&Entry> {
        self.items.iter().find(|e| e.path == path).or_else(|| self.index.iter().find(|e| e.path == path))
    }

    // ───────────────────────── reading the folder ─────────────────────────

    /// Asks again for everything after something changed.
    pub fn reload(&mut self) {
        self.detail = None;
        self.folder_size = None;
        self.reload_quietly();
    }

    /// The same, for a change that happened elsewhere: what the person has selected, typed or opened
    /// stays as it is.
    pub fn reload_quietly(&mut self) {
        self.index_behind();
        self.ask_again(true);
    }

    /// Files of an upload are arriving: only the folder shown is read again (and the index, for the folder tree,
    /// when it is due). What the person has selected stays.
    pub(crate) fn upload_look(&mut self) {
        self.index_behind();
        if let Place::Files(d) = self.place.clone() {
            self.columns.stale();
            self.list_folder(d);
        }
    }

    /// Asks again for the folder shown (or works out again what the place shows) and what goes with it: the
    /// collections, the stars of every place, the comments and, with `meta`, the notes of the place. Not the
    /// index of the whole place: that is asked for when something on screen needs it (`keep_index`).
    fn ask_again(&mut self, meta: bool) {
        if self.user.is_none() || self.roots.is_empty() {
            return;
        }
        self.columns.stale();
        if let Place::Files(d) = self.place.clone() {
            self.list_folder(d);
        } else {
            self.refresh_items();
        }
        self.collections_load();
        if let Place::Collection(id) = self.place.clone() {
            self.collection_load(&id);
        }
        self.starred_load();
        self.comments_reload();
        if meta {
            self.meta_again();
        }
    }

    /// Asks again for the notes of the place (stars, tags, ratings, links, the trash).
    fn meta_again(&mut self) {
        let generation = self.generation;
        self.get(net::url("/api/meta", &[("root", &self.place_root_id())]), move |app, r: Result<Meta, String>| {
            if app.generation == generation {
                if let Ok(m) = r {
                    *app.meta = m;
                    app.notes_changed();
                }
            }
        });
    }

    /// The notes changed: what is shown by them is worked out again.
    pub(crate) fn notes_changed(&mut self) {
        if self.place == Place::Starred || self.place == Place::Search || self.settings.sort_key == model::SortKey::Rating {
            self.refresh_items();
        } else if self.min_rating > 0 {
            // (A folder's list was cut down by the ratings it had: read again.)
            if matches!(self.place, Place::Files(_)) {
                self.items_dir = None;
            }
            self.refresh_items();
        }
    }

    // ───────────────────────── the index of the whole place ─────────────────────────

    /// The index is needed by what is on screen: Photos, Recent, Search, Starred and the sharing links (their
    /// pages are built from it), the side list (the folder tree and the numbers at its foot) and "Move to…".
    fn index_wanted(&self) -> bool {
        if self.user.is_none() || self.no_places() || self.place == Place::Remote {
            return false;
        }
        // A recursive scan for the sidebar must not compete with the folder being opened.
        if self.listing && matches!(self.place, Place::Files(_)) && !matches!(self.dialog, Some(Dialog::Target { .. })) {
            return false;
        }
        let side = self.viewer.is_none() && self.text_editor.is_none() && self.compare.is_none() && self.place != Place::Panel && if self.tiny { self.side_open } else { self.settings.side };
        self.index_page() || side || matches!(self.dialog, Some(Dialog::Target { .. }))
    }

    /// A page built from the index: while it is shown, a change elsewhere asks for the index again at once.
    fn index_page(&self) -> bool {
        matches!(self.place, Place::Photos | Place::Recent | Place::Search | Place::Starred | Place::Shared)
    }

    /// Something may have changed that the index doesn't know yet.
    pub(crate) fn index_behind(&mut self) {
        self.index_state.behind.get_or_insert(Instant::now());
        self.room_behind();
    }

    /// The person asked to read everything again: the index too, as soon as something needs it.
    pub(crate) fn index_again_now(&mut self) {
        self.index_state.came = None;
    }

    /// Asks for the index of the place when something on screen needs it and it isn't there, or is behind:
    /// at once on a page built from it (a moment later, gathering a burst of changes), otherwise a few seconds after
    /// the change and at most every `INDEX_EVERY`. Every `INDEX_AT_MOST_OLD` it is asked again anyway while it
    /// is needed and the tab is in front, for changes nothing told the page about (made outside Fileflop in
    /// folders nobody had open).
    fn keep_index(&mut self, ctx: &egui::Context) {
        if self.user.is_none() || self.roots.is_empty() {
            return;
        }
        let of = (self.place_root_id(), self.settings.show_hidden);
        if self.index_state.of.as_ref() != Some(&of) {
            // Another place, or hidden files shown or not: what was there is of something else.
            if self.index_state.of.is_some() {
                self.index.clear();
                self.index_ready = false;
            }
            self.index_state = IndexState { of: Some(of), ..Default::default() };
        }
        if self.index_state.asked.is_some() || !self.index_wanted() {
            return;
        }
        let now = Instant::now();
        let due = match self.index_state.came {
            None => now,
            Some(came) => {
                let again = if ctx.input(|i| i.focused) { Some(came + INDEX_AT_MOST_OLD) } else { None };
                // (While files are arriving, a page built from the index waits as the others do.)
                let at_once = self.index_page() && self.uploads.sending() == 0;
                let behind = self.index_state.behind.map(|b| if at_once { b + Duration::from_millis(300) } else { (b + INDEX_GATHER).max(came + INDEX_EVERY) });
                match (behind, again) {
                    (Some(a), Some(b)) => a.min(b),
                    (Some(a), None) | (None, Some(a)) => a,
                    (None, None) => return,
                }
            }
        };
        if due > now {
            ctx.request_repaint_after(due - now);
        } else if self.busy > self.uploads.sending() {
            // (Something is being done: it says when it is finished. An upload that goes on for minutes doesn't
            // keep the folder tree from showing the folders it makes.)
            ctx.request_repaint_after(Duration::from_millis(200));
        } else {
            self.ask_index();
        }
    }

    fn ask_index(&mut self) {
        let Some((root, hidden)) = self.index_state.of.clone() else { return };
        let asked = Instant::now();
        self.index_state.asked = Some(asked);
        let url = net::url("/api/index", &[("root", &root), ("hidden", if hidden { "1" } else { "0" })]);
        self.get(url, move |app, r: Result<Vec<Entry>, String>| {
            // (Late, for a place or a way of showing that isn't the one now: dropped.)
            if app.index_state.asked != Some(asked) || app.index_state.of != Some((root, hidden)) {
                return;
            }
            app.index_state.asked = None;
            match r {
                Ok(index) => {
                    app.index_state.came = Some(Instant::now());
                    // (A change heard while it was on its way may not be in it.)
                    if app.index_state.behind.is_some_and(|b| b < asked) {
                        app.index_state.behind = None;
                    }
                    app.take_index(index);
                }
                Err(e) => {
                    app.index_state.came = Some(Instant::now());
                    app.oops(e);
                }
            }
        });
    }

    /// The index of the place arrived.
    fn take_index(&mut self, index: Vec<Entry>) {
        *self.index = index;
        self.index_ready = true;
        // (What was found inside files is asked again too: something may have moved or gone.)
        self.inside_again();
        self.build_tree();
        if !matches!(self.place, Place::Files(_)) {
            // (What is selected and still there stays selected.)
            self.refresh_items();
        }
    }

    /// Asks for what's in one folder.
    fn list_folder(&mut self, dir: PathBuf) {
        if self.items_dir.as_ref() != Some(&dir) {
            self.items_dir = None;
            self.items.clear();
        }
        self.listing = true;
        self.lists_asked += 1;
        let (generation, asked) = (self.generation, self.lists_asked);
        let hidden = if self.settings.show_hidden { "1" } else { "0" };
        let with_about = self.about_wanted();
        let about = if with_about { "1" } else { "0" };
        let url = net::url("/api/list/page", &[("root", &self.root_id()), ("path", &dir.to_string_lossy()), ("hidden", hidden), ("about", about), ("me", &net::page_name())]);
        self.list_page(generation, asked, dir, url, "adaptive".into(), FolderPages::default());
    }

    fn list_page(&self, generation: u64, asked: u64, dir: PathBuf, url: String, cursor: String, pages: FolderPages) {
        let pair = Rc::new(RefCell::new(PagePair { pages, ..Default::default() }));
        let (first, second) = cursor.split_once(',').map_or((cursor.as_str(), None), |(a, b)| (a, Some(b)));
        let paired = second.is_some();
        for (index, token) in std::iter::once(first).chain(second).enumerate() {
            let (pair, dir, url) = (pair.clone(), dir.clone(), url.clone());
            self.get(format!("{url}&cursor={token}"), move |app, result| {
                if generation != app.generation || asked != app.lists_asked || app.place != Place::Files(dir.clone()) {
                    return;
                }
                let mut pair = pair.borrow_mut();
                let step = pair.arrive(index == 1, paired, result);
                let pages = &mut pair.pages;
                match step {
                    Ok(PageStep::Wait) => return,
                    Ok(PageStep::Complete) => {
                        let rows = std::mem::take(&mut pages.rows);
                        return app.receive_list(generation, asked, dir, Ok(rows.entries), rows.about);
                    }
                    Err(e) => {
                        if pages.shown > 0 { app.items.clear(); }
                        return app.receive_list(generation, asked, dir, Err(e), None);
                    }
                    _ => {}
                }
                // Only a complete listing may prune selections or populate the tree.
                let rows = &pages.rows;
                if rows.entries.len() >= 2 * pages.shown && app.preview_list(&dir, rows, pages.shown > 0) {
                    pages.shown = rows.entries.len();
                }
                if let Ok(PageStep::Next(next)) = step {
                    app.list_page(generation, asked, dir, url, next, std::mem::take(pages));
                }
            });
        }
    }

    fn preview_list(&mut self, dir: &Path, first: &Page, growing: bool) -> bool {
        if !growing && !self.items.is_empty() {
            return false;
        }
        if let Some(about) = &first.about {
            self.about.included(self.root_id(), dir.to_path_buf(), about.clone());
        }
        let mut items = first.entries.clone();
        self.sort_items(&mut items);
        self.keep_rated(&mut items);
        *self.items = items;
        true
    }

    #[cfg(test)]
    pub(crate) fn list_came(&mut self, generation: u64, asked: u64, dir: PathBuf, r: Result<Vec<Entry>, String>) {
        self.receive_list(generation, asked, dir, r, None);
    }

    fn receive_list(&mut self, generation: u64, asked: u64, dir: PathBuf, r: Result<Vec<Entry>, String>, about: Option<Vec<fileflop_shared::columns::About>>) {
        if self.generation != generation || self.place != Place::Files(dir.clone()) || asked < self.list_taken {
            return;
        }
        self.list_taken = asked;
        if asked == self.lists_asked {
            self.listing = false;
        }
        match r {
            Ok(items) => {
                self.take_list(dir.clone(), items, about);
                self.address_listed(&dir);
            }
            Err(e) => {
                let e = self.address_list_failed(&dir, e);
                self.oops(e);
                if dir != self.home {
                    self.place = Place::Files(self.home.clone());
                    self.list_folder(self.home.clone());
                }
            }
        }
    }

    /// What is in the folder shown arrived.
    fn take_list(&mut self, dir: PathBuf, mut items: Vec<Entry>, about: Option<Vec<fileflop_shared::columns::About>>) {
        self.about.listed();
        if let Some(all) = about {
            self.about.included(self.root_id(), dir.clone(), all);
        }
        self.sort_items(&mut items);
        self.columns_heard(&dir, &items);
        let mut folders: Vec<(PathBuf, String)> = items.iter().filter(|e| e.is_dir).map(|e| (e.path.clone(), e.name.clone())).collect();
        folders.sort_by_cached_key(|f| model::NaturalKey::new(&f.1));
        self.tree_cache.insert(dir.clone(), folders);
        // (The tree at the side keeps every folder; the rating filter is for the list only.)
        self.keep_rated(&mut items);
        *self.items = items;
        self.items_dir = Some(dir);
        let present: BTreeSet<&PathBuf> = self.items.iter().map(|e| &e.path).collect();
        self.selection.retain(|p| present.contains(p));
    }

    #[cfg(test)]
    pub(crate) fn measure_take_index(&mut self, index: Vec<Entry>) {
        self.take_index(index);
    }

    #[cfg(test)]
    pub(crate) fn measure_take_list(&mut self, dir: PathBuf, items: Vec<Entry>) {
        self.place = Place::Files(dir.clone());
        self.take_list(dir, items, None);
    }

    #[cfg(test)]
    pub(crate) fn measure_select_all(&mut self) {
        *self.selection = self.items.iter().map(|e| e.path.clone()).collect();
    }

    #[cfg(test)]
    pub(crate) fn measure_select_none(&mut self) {
        self.selection.clear();
    }

    #[cfg(test)]
    pub(crate) fn measure_news(&mut self, text: &str) {
        self.signals.borrow_mut().push(net::Signal::News(text.to_string()));
    }

    /// Nothing is waiting to be asked again.
    #[cfg(test)]
    pub(crate) fn measure_quiet(&self) -> bool {
        self.refresh_at.is_none()
    }

    #[cfg(test)]
    pub(crate) fn measure_act(&mut self, action: Action) {
        self.actions.push(action);
        self.apply_actions();
    }

    /// The tree at the side, from everything the index found.
    fn build_tree(&mut self) {
        let mut tree: HashMap<PathBuf, Vec<(PathBuf, String)>> = HashMap::new();
        for e in self.index.iter().filter(|e| e.is_dir) {
            if let Some(parent) = e.path.parent() {
                tree.entry(parent.to_path_buf()).or_default().push((e.path.clone(), e.name.clone()));
            }
        }
        for v in tree.values_mut() {
            v.sort_by_cached_key(|f| model::NaturalKey::new(&f.1));
        }
        *self.tree_cache = tree;
    }

    /// Works out what the current place shows.
    pub fn refresh_items(&mut self) {
        let mut items: Vec<Entry> = match &self.place {
            Place::Files(dir) => {
                if self.items_dir.as_ref() != Some(dir) {
                    let d = dir.clone();
                    return self.list_folder(d);
                }
                std::mem::take(&mut self.items)
            }
            Place::Photos => self.index.iter().filter(|e| e.kind.is_picture()).cloned().collect(),
            Place::Recent => self.index.iter().filter(|e| !e.is_dir).cloned().collect(),
            Place::Starred => self.starred_entries(),
            Place::Search => {
                // "rating:4" asks for that rating or more; the other words are looked for in names and tags.
                // (A field of one's own: "number:2026-014".)
                let (by_field, typed) = fileflop_shared::fields::field_words(&self.search, self.field_sets());
                let (words, least) = fileflop_shared::meta::search_words(&typed);
                if words.is_empty() && self.search.trim().is_empty() {
                    Vec::new()
                } else {
                    let mut found: Vec<Entry> = self
                        .index
                        .iter()
                        .filter(|e| {
                            let name = e.name.to_lowercase();
                            let tags = self.meta.tags.get(&model::rel(&self.home, &e.path)).map(|t| t.join(" ").to_lowercase()).unwrap_or_default();
                            (least == 0 || self.meta.rating(&model::rel(&self.home, &e.path)) >= least) && words.iter().all(|w| name.contains(w) || tags.contains(w)) && self.answers_fields(&model::rel(&self.home, &e.path), &by_field)
                        })
                        .take(SEARCH_CAP)
                        .cloned()
                        .collect();
                    // And what the server found inside files.
                    let have: BTreeSet<PathBuf> = found.iter().map(|e| e.path.clone()).collect();
                    let room = SEARCH_CAP.saturating_sub(found.len());
                    found.extend(self.inside_entries(&have, least).into_iter().take(room));
                    found
                }
            }
            Place::Collection(id) => self.collection_entries(id),
            Place::Shared | Place::Trash | Place::Settings | Place::Pads | Place::Remote | Place::Panel => Vec::new(),
        };
        if !matches!(self.place, Place::Files(_) | Place::Collection(_)) {
            self.keep_rated(&mut items);
        }
        // What is shown now isn't a folder's list: coming back to that folder reads it again.
        if !matches!(self.place, Place::Files(_)) {
            self.items_dir = None;
        }
        match self.place {
            Place::Photos => items.sort_by_key(|e| std::cmp::Reverse(e.modified)),
            Place::Recent => {
                items.sort_by_key(|e| std::cmp::Reverse(e.modified));
                items.truncate(RECENT_COUNT);
            }
            _ => self.sort_items(&mut items),
        }
        // What was found by meaning comes last, the closest first, whatever the column sorted by.
        if self.place == Place::Search {
            let (by_field, typed) = fileflop_shared::fields::field_words(&self.search, self.field_sets());
            if by_field.is_empty() {
                let have: BTreeSet<PathBuf> = items.iter().map(|e| e.path.clone()).collect();
                items.extend(self.near_entries(&have, fileflop_shared::meta::search_words(&typed).1));
            }
        }
        *self.items = items;
        let present: BTreeSet<&PathBuf> = self.items.iter().map(|e| &e.path).collect();
        self.selection.retain(|p| present.contains(p));
        self.detail = None;
    }

    /// Sorts by the chosen column; by rating, with the notes about files.
    pub(crate) fn sort_items(&self, items: &mut [Entry]) {
        model::sort_with(items, self.settings.sort_key, self.settings.sort_ascending, |e| self.rating_of(&e.path), |e| self.created_of(e));
    }

    /// Leaves out what is rated less than the rating filter asks for.
    fn keep_rated(&self, items: &mut Vec<Entry>) {
        if self.min_rating > 0 {
            items.retain(|e| self.rating_of(&e.path) >= self.min_rating);
        }
    }

    /// Sets the rating filter and lists again.
    pub fn set_min_rating(&mut self, n: u8) {
        self.min_rating = n;
        // (A folder's list was already cut down: read it again.)
        self.items_dir = None;
        self.refresh_items();
    }

    /// Gives something a rating (0 takes it away) and keeps it.
    pub fn rate(&mut self, path: &Path, n: u8) {
        let rel = self.rel(path);
        self.meta.set_rating(&rel, n);
        self.save_meta();
    }

    /// Asks the server how much a folder holds.
    pub fn ask_size(&mut self, path: PathBuf) {
        let generation = self.generation;
        self.folder_size = Some(SizeAsk { generation, path: path.clone(), answer: None });
        let (root, at) = self.read_at(&path);
        let url = net::url("/api/size", &[("root", &root), ("path", &at)]);
        self.get(url, move |app, r: Result<FolderSize, String>| {
            if let Some(ask) = app.folder_size.as_mut().filter(|a| a.generation == generation && a.path == path) {
                ask.answer = Some(r);
            }
        });
    }

    /// The size of this folder, when it was asked for (and it is still the folder it was asked for).
    pub fn size_of(&self, path: &Path) -> Option<&SizeAsk> {
        self.folder_size.as_ref().filter(|a| a.generation == self.generation && a.path == path)
    }

    /// The rows of the tree at the side, below `dir` (whose own folders are at `depth`): its folders, and inside
    /// each open one its folders, and so on; and how many folders `dir` has. Worked out again only when the
    /// folders known or the ones open changed.
    pub fn tree_rows(&self, dir: &Path, depth: usize) -> (Rc<Vec<TreeRow>>, usize) {
        let at = (self.tree_cache.version(), self.tree_open.version(), dir.to_path_buf(), depth);
        let mut kept = self.tree_rows.borrow_mut();
        if kept.0.as_ref() != Some(&at) {
            let mut rows = Vec::new();
            self.tree_rows_into(&mut rows, dir, depth);
            *kept = (Some(at), Rc::new(rows));
        }
        (kept.1.clone(), self.tree_cache.get(dir).map(|v| v.len()).unwrap_or(0))
    }

    fn tree_rows_into(&self, rows: &mut Vec<TreeRow>, dir: &Path, depth: usize) {
        // (As deep as 14 folders below the top: deeper ones aren't shown.)
        if depth > 14 {
            return;
        }
        for (path, name) in self.tree_cache.get(dir).map(|v| v.as_slice()).unwrap_or_default() {
            let has_children = self.tree_cache.get(path).is_some_and(|v| !v.is_empty());
            rows.push(TreeRow { path: path.clone(), name: name.clone(), depth, has_children });
            if has_children && self.tree_open.contains(path) {
                self.tree_rows_into(rows, path, depth + 1);
            }
        }
    }

    /// The things in the trash, newest first (as places in `meta.trash`); worked out again only when the notes
    /// changed.
    pub fn trash_newest_first(&self) -> Rc<Vec<usize>> {
        let mut kept = self.trash_order.borrow_mut();
        if kept.0 != Some(self.meta.version()) {
            let mut order: Vec<usize> = (0..self.meta.trash.len()).collect();
            order.sort_by_key(|&k| std::cmp::Reverse(self.meta.trash[k].deleted));
            *kept = (Some(self.meta.version()), Rc::new(order));
        }
        kept.1.clone()
    }

    /// Every sharing link with what it leads to, when the page knows it (`known`); worked out again only when the
    /// notes, the list or the index changed.
    pub fn link_entries(&self) -> Rc<Vec<(fileflop_shared::meta::Link, Option<Entry>)>> {
        let at = (self.meta.version(), self.items.version(), self.index.version(), self.home.clone());
        let mut kept = self.link_entries.borrow_mut();
        if kept.0.as_ref() != Some(&at) {
            let by_path: HashMap<&Path, &Entry> = self.index.iter().chain(self.items.iter()).map(|e| (e.path.as_path(), e)).collect();
            let links = self.meta.links.iter().map(|l| (l.clone(), by_path.get(model::abs(&self.home, &l.path).as_path()).map(|e| (*e).clone()))).collect();
            *kept = (Some(at), Rc::new(links));
        }
        kept.1.clone()
    }

    /// The folders "Copy to…" and "Move to…" offer: the top, then every folder of the index by name (for a move,
    /// none inside what is moved). Worked out again only when the index, the place or what is moved changed.
    pub fn target_folders(&self, paths: &[PathBuf], copy: bool) -> Rc<Vec<PathBuf>> {
        let mut kept = self.target_folders.borrow_mut();
        let at = (self.index.version(), self.home.clone(), copy, paths.to_vec());
        if kept.0.as_ref() != Some(&at) {
            let mut folders: Vec<PathBuf> = self.index.iter().filter(|e| e.is_dir).map(|e| e.path.clone()).collect();
            // Something can't be moved into itself.
            if !copy {
                folders.retain(|f| !paths.iter().any(|p| f.starts_with(p)));
            }
            folders.sort_by_cached_key(|f| model::NaturalKey::new(&model::rel(&self.home, f)));
            folders.insert(0, self.home.clone());
            *kept = (Some(at), Rc::new(folders));
        }
        kept.1.clone()
    }

    /// How many files the index found, what they hold together, and how much of that is pictures; worked out
    /// again only when the index changed.
    pub fn index_numbers(&self) -> (usize, u64, u64) {
        let mut kept = self.index_numbers.borrow_mut();
        if kept.0 != Some(self.index.version()) {
            let files = self.index.iter().filter(|e| !e.is_dir).count();
            let bytes = self.index.iter().map(|e| e.size).sum();
            let pictures = self.index.iter().filter(|e| e.kind.is_picture()).map(|e| e.size).sum();
            *kept = (Some(self.index.version()), (files, bytes, pictures));
        }
        kept.1
    }

    // ───────────────────────── going places ─────────────────────────

    pub fn go(&mut self, place: Place) {
        if place == self.place {
            return;
        }
        if place != Place::Search {
            self.search.clear();
        }
        if place == Place::Pads && !matches!(self.place, Place::Pads | Place::Settings | Place::Search | Place::Panel) {
            self.pads.from = Some(self.place.clone());
        }
        if place == Place::Panel && !matches!(self.place, Place::Settings | Place::Search) {
            self.panel.from = Some(self.place.clone());
        }
        let old = std::mem::replace(&mut self.place, place);
        if old != Place::Search {
            self.back.push(old);
        }
        self.forward.clear();
        self.arrived();
    }

    fn arrived(&mut self) {
        // A page built from the index asks for it again when it is a while old.
        if self.index_page() && self.index_state.came.is_some_and(|c| c.elapsed() > INDEX_EVERY) {
            self.index_behind();
        }
        self.folder_size = None;
        self.selection.clear();
        self.anchor = None;
        self.scroll_top = true;
        if let Place::Files(d) = &self.place {
            // The tree opens along the way to this folder.
            let mut p = d.clone();
            while p.pop() && p.starts_with(&self.home) {
                self.tree_open.insert(p.clone());
            }
        }
        if matches!(self.place, Place::Settings | Place::Panel) {
            self.load_admin();
        }
        // Thumbnails are asked of the place shown: a collection's things through the collection.
        let root = self.root_id();
        if self.thumbs.root != root {
            self.thumbs.clear(&root);
        } else {
            self.thumbs.forget_wishes();
        }
        if let Place::Collection(id) = self.place.clone() {
            self.collection_load(&id);
        }
        if self.place == Place::Starred {
            self.starred_load();
        }
        if self.place == Place::Pads {
            return self.pads_arrived();
        }
        self.refresh_items();
    }

    /// A place that is gone (a removed collection, with its folders) leaves the way back and forward.
    pub fn forget_place(&mut self, place: &Place) {
        let gone = |p: &Place| p == place || matches!((p, place), (Place::Collection(k), Place::Collection(id)) if fileflop_shared::collections::split_key(k).0 == id);
        self.back.retain(|p| !gone(p));
        self.forward.retain(|p| !gone(p));
    }

    pub fn can_back(&self) -> bool {
        !self.back.is_empty()
    }

    pub fn can_forward(&self) -> bool {
        !self.forward.is_empty()
    }

    pub fn parent_place(&self) -> Option<Place> {
        match &self.place {
            Place::Files(d) if *d != self.home => d.parent().filter(|p| p.starts_with(&self.home)).map(|p| Place::Files(p.to_path_buf())),
            // (A folder of a collection: the one above it, up to the collection.)
            Place::Collection(k) => k.rfind('/').map(|i| Place::Collection(k[..i].to_string())),
            _ => None,
        }
    }

    // ───────────────────────── selecting ─────────────────────────

    pub fn click(&mut self, path: &Path, modifiers: egui::Modifiers) {
        if modifiers.shift {
            if let Some(a) = self.anchor.clone() {
                let ia = self.items.iter().position(|e| e.path == a);
                let ib = self.items.iter().position(|e| e.path == path);
                if let (Some(ia), Some(ib)) = (ia, ib) {
                    if !modifiers.command {
                        self.selection.clear();
                    }
                    for e in &self.items[ia.min(ib)..=ia.max(ib)] {
                        self.selection.insert(e.path.clone());
                    }
                    self.detail = None;
                    return;
                }
            }
        }
        if modifiers.command {
            if !self.selection.remove(path) {
                self.selection.insert(path.to_path_buf());
            }
        } else {
            self.selection.clear();
            self.selection.insert(path.to_path_buf());
        }
        self.anchor = Some(path.to_path_buf());
        self.detail = None;
    }

    /// A tick box: this one into or out of the selection; the others stay as they are.
    pub fn toggle(&mut self, path: &Path) {
        if !self.selection.remove(path) {
            self.selection.insert(path.to_path_buf());
        }
        self.anchor = Some(path.to_path_buf());
        self.detail = None;
    }

    /// The heading's tick box: everything shown, or (when all of it already is) nothing.
    pub fn toggle_all(&mut self) {
        if !self.items.is_empty() && self.items.iter().all(|e| self.selection.contains(&e.path)) {
            self.selection.clear();
        } else {
            *self.selection = self.items.iter().map(|e| e.path.clone()).collect();
        }
        self.detail = None;
    }

    /// A right-click on something outside the selection selects just that.
    pub fn context_select(&mut self, path: &Path) {
        if !self.selection.contains(path) {
            self.selection.clear();
            self.selection.insert(path.to_path_buf());
            self.anchor = Some(path.to_path_buf());
            self.detail = None;
        }
    }

    /// What is selected, in the list's order. Worked out again only when the list or the selection changed:
    /// it is asked for several times in every frame.
    pub fn selected(&self) -> Rc<Vec<PathBuf>> {
        self.picked().paths.clone()
    }

    /// How much the selected things hold together (a folder counts as nothing).
    pub fn selected_size(&self) -> u64 {
        self.picked().size
    }

    /// How many folders the list shows.
    pub fn folder_count(&self) -> usize {
        self.items.len() - self.file_totals().0
    }

    /// Visible files and their total size depend on the list alone, even when selection changes.
    pub(crate) fn file_totals(&self) -> (usize, u64) {
        let version = self.items.version();
        let mut cached = self.file_totals.borrow_mut();
        if let Some((at, count, size)) = *cached {
            if at == version {
                return (count, size);
            }
        }
        let (count, size) = self.items.iter().filter(|e| !e.is_dir)
            .fold((0, 0u64), |(n, bytes), e| (n + 1, bytes.saturating_add(e.size)));
        *cached = Some((version, count, size));
        (count, size)
    }

    fn picked(&self) -> std::cell::Ref<'_, Picked> {
        let at = (self.items.version(), self.selection.version());
        if self.picked.borrow().at != Some(at) {
            let mut p = Picked { at: Some(at), ..Default::default() };
            if !self.selection.is_empty() {
                let mut paths = Vec::with_capacity(self.selection.len());
                for (i, e) in self.items.iter().enumerate() {
                    if self.selection.contains(&e.path) {
                        paths.push(e.path.clone());
                        p.size += e.size;
                        p.single = Some(i);
                    }
                }
                if paths.len() != 1 || self.selection.len() != 1 {
                    p.single = None;
                }
                p.paths = Rc::new(paths);
            }
            *self.picked.borrow_mut() = p;
        }
        self.picked.borrow()
    }

    pub fn single(&self) -> Option<&Entry> {
        self.picked().single.and_then(|i| self.items.get(i))
    }

    /// "Created", "Created by", "Changed" and "Changed by" of the details panel. A folder has no "Changed by".
    pub fn who_and_when(&mut self, e: &Entry) -> Vec<(String, String)> {
        let who = self.detail_for(e).who.clone();
        let asked = who.is_none();
        let (made, made_by, changed_by) = who.unwrap_or_default();
        let or = |v: Option<String>| v.unwrap_or_else(|| if asked { "…" } else { t("Not known") }.into());
        let mut v = vec![(t("Created").into(), or(made.map(model::full_time))), (t("Created by").into(), or(made_by)), (t("Changed").into(), model::full_time(e.modified))];
        if !e.is_dir {
            v.push((t("Changed by").into(), or(changed_by)));
        }
        v
    }

    /// What the details panel needs to know about the one selected thing.
    pub fn detail_for(&mut self, e: &Entry) -> &Detail {
        if self.detail.as_ref().map(|d| d.path != e.path || d.modified != e.modified).unwrap_or(true) {
            let d = Detail { path: e.path.clone(), modified: e.modified, who: None, size: None, photo: Vec::new(), model: None };
            let (path, modified) = (e.path.clone(), e.modified);
            let (root, at) = self.read_at(&path);
            let url = net::url("/api/detail", &[("root", &root), ("path", &at)]);
            self.get(url, move |app, r: Result<fileflop_shared::api::Detail, String>| {
                if let Some(d) = app.detail.as_mut().filter(|d| d.path == path && d.modified == modified) {
                    // (Not answered: nothing is known, rather than waiting on.)
                    let got = r.unwrap_or_default();
                    d.size = got.size;
                    d.photo = got.photo;
                    d.model = got.model;
                    d.who = Some((got.made, got.made_by, got.changed_by));
                }
            });
            self.detail = Some(d);
        }
        self.detail.as_ref().unwrap()
    }

    // ───────────────────────── sharing links ─────────────────────────

    pub fn link_address(&self, token: &str) -> String {
        let base = self.state.as_ref().map(|s| s.public_url.clone()).unwrap_or_default();
        format!("{base}/s/{token}")
    }

    pub fn make_link(&mut self, rel: &str, days: Option<u64>) {
        self.op(Op::Link { path: rel.to_string(), days }, |_, _| {});
    }

    // ───────────────────────── sharing with people ─────────────────────────

    /// Asks which folders the person shares with others.
    pub fn load_shares(&mut self) {
        if self.user.is_none() {
            return;
        }
        self.get("/api/shares".into(), |app, r: Result<Vec<ShareView>, String>| {
            if let Ok(v) = r {
                app.my_shares = v;
            }
        });
    }

    /// Asks who else there is, for the dialog that shares a folder.
    pub fn load_people(&mut self) {
        self.get("/api/people".into(), |app, r: Result<Vec<Person>, String>| match r {
            Ok(v) => app.people = Some(v),
            Err(e) => {
                app.people = Some(Vec::new());
                app.oops(e);
            }
        });
        self.get("/api/groups".into(), |app, r: Result<Vec<GroupName>, String>| {
            app.share_groups = Some(r.unwrap_or_default());
            // A share dialog opened before the groups were here: the groups that have the folder are ticked now.
            let rel = match &app.dialog {
                Some(Dialog::ShareWith { rel, .. }) => rel.clone(),
                _ => return,
            };
            let keys: Vec<String> = app.shares_of(&rel).iter().filter(|s| !s.group.is_empty()).map(|s| app.share_key(s)).collect();
            if let Some(Dialog::ShareWith { chosen, .. }) = &mut app.dialog {
                chosen.retain(|c| c != GROUP_MARK);
                chosen.extend(keys);
            }
        });
    }

    /// The people a folder of the person's own files is shared with now.
    pub fn shares_of(&self, rel: &str) -> Vec<&ShareView> {
        let path = format!("/{rel}");
        self.my_shares.iter().filter(|s| s.path == path).collect()
    }

    fn share_op(&mut self, op: ShareOp, said: String) {
        self.busy += 1;
        self.post("/api/share", &op, move |app, r: Result<Vec<ShareView>, String>| {
            app.busy = app.busy.saturating_sub(1);
            match r {
                Ok(v) => {
                    app.my_shares = v;
                    app.toast(said);
                }
                Err(e) => app.oops(e),
            }
        });
    }

    /// Shares a folder of the person's own files (`rel` inside them) with the people named, and the groups
    /// (chosen as `GROUP_MARK` and their id).
    pub fn share_with(&mut self, rel: &str, chosen: Vec<String>, writable: bool) -> Result<(), String> {
        if chosen.is_empty() {
            return Err(t("Choose someone to share it with.").into());
        }
        let (groups, names): (Vec<String>, Vec<String>) = chosen.into_iter().partition(|c| c.starts_with(GROUP_MARK));
        let groups: Vec<String> = groups.into_iter().map(|g| g[GROUP_MARK.len()..].to_string()).collect();
        let said = match (names.len(), groups.len()) {
            (n, 0) => tn(n, "Shared with 1 person", "Shared with {n} people"),
            (0, g) => tn(g, "Shared with 1 group", "Shared with {n} groups"),
            (1, 1) => t("Shared with 1 person and 1 group").to_string(),
            (1, g) => tf("Shared with 1 person and {g} groups", &[("g", &g)]),
            (n, 1) => tf("Shared with {n} people and 1 group", &[("n", &n)]),
            (n, g) => tf("Shared with {n} people and {g} groups", &[("n", &n), ("g", &g)]),
        };
        self.share_op(ShareOp::Give { path: format!("/{rel}"), to: names, writable, groups }, said);
        Ok(())
    }

    /// The key a share's receiver has in the share dialog: a sign-in name, or `GROUP_MARK` and a group's id.
    pub fn share_key(&self, s: &ShareView) -> String {
        if s.group.is_empty() {
            return s.to.name.clone();
        }
        let id = self.share_groups.as_ref().and_then(|l| l.iter().find(|g| g.name == s.group)).map(|g| g.id.clone()).unwrap_or_default();
        format!("{GROUP_MARK}{id}")
    }

    // ───────────────────────── doing things ─────────────────────────

    /// Asks the server to do something in the folder being shown; then shows what changed.
    ///
    /// Afterwards only what the change can have changed is asked again. Stars, tags, ratings, fields and links
    /// are notes: the answer brings the notes, and the files are as they were. Anything else changes files:
    /// the folder is read again (the notes came with the answer), and the index of the whole place is behind.
    /// What goes to the trash leaves the list at once; when the server refuses, it is read again.
    pub fn op(&mut self, op: Op, then: impl FnOnce(&mut FileflopApp, &OpResult) + 'static) {
        self.busy += 1;
        let generation = self.generation;
        let unzipping = if let Op::Unzip { path, .. } = &op { Some(path.clone()) } else { None };
        let notes = matches!(op, Op::Notes { .. } | Op::Unstar { .. } | Op::Fields { .. } | Op::Link { .. } | Op::StopLink { .. } | Op::Purge { .. } | Op::EmptyTrash);
        if let (Op::Trash { paths } | Op::Delete { paths }, Place::Files(_)) = (&op, &self.place) {
            let going: HashSet<&PathBuf> = paths.iter().collect();
            self.items.retain(|e| !going.contains(&e.path));
        }
        let body = OpRequest { root: self.root_id(), op };
        self.post("/api/op", &body, move |app, r: Result<OpResult, String>| {
            app.busy = app.busy.saturating_sub(1);
            if app.generation != generation {
                return;
            }
            match r {
                Ok(done) => {
                    *app.meta = done.meta.clone();
                    app.toast(done.text.clone());
                    for p in &done.problems {
                        app.oops(p.clone());
                    }
                    let select = done.select.clone();
                    then(app, &done);
                    if notes {
                        app.notes_changed();
                    } else {
                        app.detail = None;
                        app.folder_size = None;
                        app.index_behind();
                        app.ask_again(false);
                    }
                    if !select.is_empty() {
                        // (When the list is read again, it isn't here yet: the selection waits for it.)
                        *app.selection = select.into_iter().collect();
                    }
                }
                Err(e) if unzipping.is_some() && (e == fileflop_shared::api::ZIP_NEEDS_PASSWORD || e == fileflop_shared::api::ZIP_WRONG_PASSWORD) => {
                    // (The zip file is locked: ask for its password, or again for another.)
                    let wrong = e == fileflop_shared::api::ZIP_WRONG_PASSWORD;
                    app.dialog = unzipping.map(|path| Dialog::ZipPassword { path, typed: String::new(), shown: false, wrong });
                }
                Err(e) => {
                    app.oops(e);
                    if notes {
                        // What was shown at once (a star, a rating) is put back as the server has it.
                        app.meta_again();
                    } else {
                        app.reload();
                    }
                }
            }
        });
    }

    pub fn save_meta(&mut self) {
        if let Err(e) = self.check_writable() {
            // Stars, tags and notes live inside the folder itself: no changing them where the person may only look.
            self.oops(e);
            self.meta_again();
            return;
        }
        let meta = self.meta.clone();
        // (The count beside Starred, and the Starred page, are of all places: asked again.)
        self.op(Op::Notes { meta }, |app, _| app.starred_load());
    }

    /// Sends files from the person's computer into the folder being shown (or to the FTP server, bucket or share).
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))] // files are only picked in the browser
    pub fn upload(&mut self, files: Vec<(String, Body)>) {
        self.upload_into(files, None);
    }

    /// The same, into one folder of the place being shown (files dropped onto a folder).
    pub fn upload_into(&mut self, files: Vec<(String, Body)>, folder: Option<PathBuf>) {
        if files.is_empty() {
            return;
        }
        if !self.may().upload {
            return self.oops(t("You may not upload. Ask an admin."));
        }
        let url_of: Box<dyn Fn(&str) -> String> = if self.place == Place::Remote {
            if !self.remote_writable() {
                return;
            }
            let Some(r) = &self.remote else { return };
            let (mount, path) = (r.mount.id.clone(), r.path.clone());
            Box::new(move |name| net::url("/api/remote/upload", &[("mount", &mount), ("path", &path), ("name", name)]))
        } else {
            if let Err(e) = self.check_writable() {
                self.oops(e);
                return;
            }
            if !matches!(self.place, Place::Files(_)) && folder.is_none() {
                self.go(Place::Files(self.home.clone()));
            }
            let (root, dir) = (self.root_id(), folder.unwrap_or_else(|| self.current_dir()).to_string_lossy().to_string());
            // (The page reads nothing but the words from the answer: the server leaves the notes out.)
            Box::new(move |name| net::url("/api/upload", &[("root", &root), ("dir", &dir), ("name", name), ("notes", "no")]))
        };
        let after = if self.place == Place::Remote { crate::uploads::After::Remote } else { crate::uploads::After::Folder };
        let items = files.into_iter().map(|(name, body)| (name.clone(), url_of(&name), body)).collect();
        self.start_upload(after, items);
    }

    pub fn apply_actions(&mut self) {
        for a in std::mem::take(&mut self.actions) {
            self.apply(a);
        }
    }

    fn apply(&mut self, action: Action) {
        let changes = matches!(
            action,
            Action::AskRename(_) | Action::AskDelete(_) | Action::AskDeleteForGood(_) | Action::AskTarget(..) | Action::AskZip(_) | Action::Unzip(_) | Action::Duplicate(_) | Action::Restore(_) | Action::Star(_) | Action::AskShare(_) | Action::QuickShare(_) | Action::StopLink(_)
        ) || (matches!(action, Action::AddFiles) && self.place != Place::Remote);
        if changes && !self.writable() {
            self.oops(t("You can look here, but not change anything."));
            return;
        }
        if matches!(action, Action::AskShare(_) | Action::QuickShare(_) | Action::StopLink(_) | Action::Restore(_) | Action::AskShareWith(_)) && self.in_shared() {
            self.oops(t("Only the person who shared this folder can do that."));
            return;
        }
        if let (Action::AskDeleteForGood(_), Some(owner)) = (&action, self.shared_by()) {
            self.oops(tf("Only {owner} can delete things here for good. Move them to the trash instead.", &[("owner", &owner)]));
            return;
        }
        // What is switched off for the person (the server refuses it too).
        let may = self.may();
        let off = match &action {
            Action::AddFiles if !may.upload => Some(t("You may not upload. Ask an admin.")),
            Action::AskDeleteForGood(_) if !may.empty_trash => Some(t("You may not delete things for good. Ask an admin.")),
            Action::SaveCopy(_) | Action::SaveEncrypted(_) if !may.download => Some(t("You may not download files. Ask an admin.")),
            Action::AskShare(_) | Action::QuickShare(_) if !may.links || !may.download => Some(t("You may not make sharing links. Ask an admin.")),
            Action::QuickShare(_) if !self.features().sharing => Some(t("Sharing links are switched off here.")),
            Action::AskShareWith(_) if !may.share => Some(t("You may not share folders with people. Ask an admin.")),
            Action::Go(Place::Pads) if !may.pad => Some(t("You may not use the Scratchpad. Ask an admin.")),
            _ => None,
        };
        if let Some(text) = off {
            self.oops(text);
            return;
        }
        if self.collection_action(&action) || self.starred_action(&action) {
            return;
        }
        match action {
            Action::OpenRoot(i) => self.show_root(i),
            Action::OpenRemote(id) => self.open_remote(&id),
            Action::SendTo(paths, index) => {
                let Some(root) = self.roots.get(index).cloned().filter(|r| r.writable) else {
                    self.oops(t("You can't put things there."));
                    return;
                };
                self.op(Op::SendTo { paths, to: root.id }, |_, _| {});
            }
            Action::SignOut => self.sign_out(),
            Action::AskCollect(paths) => self.ask_collect(&paths),
            Action::TakeOut(_) => {}
            Action::Go(place) => {
                self.viewer = None;
                self.go(place);
            }
            Action::Back => {
                if let Some(p) = self.back.pop() {
                    let old = std::mem::replace(&mut self.place, p);
                    self.forward.push(old);
                    self.search.clear();
                    self.arrived();
                }
            }
            Action::Forward => {
                if let Some(p) = self.forward.pop() {
                    let old = std::mem::replace(&mut self.place, p);
                    self.back.push(old);
                    self.arrived();
                }
            }
            Action::Up => {
                if let Some(p) = self.parent_place() {
                    self.go(p);
                }
            }
            Action::Open(e) => self.open_entry(e),
            Action::Preview(e) => {
                // (As the eye on a row does: a file an editor opens is looked at there.)
                if !e.is_dir && !self.look_in_editor(&e) {
                    self.open_viewer(e);
                }
            }
            Action::OpenOutside(p) => net::open_tab(&self.file_url(&p, "inline")),
            Action::Star(paths) => {
                let rels: Vec<String> = paths.iter().map(|p| self.rel(p)).collect();
                let all = rels.iter().all(|r| self.meta.stars.contains(r));
                for r in rels {
                    if all {
                        self.meta.stars.remove(&r);
                    } else {
                        self.meta.stars.insert(r);
                    }
                }
                self.save_meta();
                if self.place == Place::Starred {
                    self.refresh_items();
                }
            }
            Action::AskRename(p) => {
                let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                self.dialog = Some(Dialog::Rename { path: p, name });
            }
            Action::AskDelete(paths) => {
                if !paths.is_empty() {
                    self.dialog = Some(Dialog::Delete { paths });
                }
            }
            Action::AskDeleteForGood(paths) => {
                if !paths.is_empty() {
                    self.dialog = Some(Dialog::DeleteForGood { paths });
                }
            }
            Action::AskTarget(paths, copy) => {
                if !paths.is_empty() {
                    self.dialog = Some(Dialog::Target { paths, copy, target: self.home.clone() });
                }
            }
            Action::AskZip(paths) => {
                if let Some(first) = paths.first() {
                    let name = if paths.len() == 1 { first.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| t("Archive").into()) } else { t("Archive").into() };
                    self.dialog = Some(Dialog::ZipName { paths, name });
                }
            }
            Action::AskShare(p) => {
                self.dialog = Some(Dialog::Share { rel: self.rel(&p), days: self.link_days() });
            }
            Action::QuickShare(p) => self.quick_share(&p),
            Action::AskShareWith(p) => {
                if self.root_kind() != Some(RootKind::Home) {
                    self.oops(t("Only folders of your own files can be shared with people."));
                    return;
                }
                if self.people.is_none() || self.share_groups.is_none() {
                    self.load_people();
                }
                // Those who have it already are ticked: sharing again changes only look or change.
                let rel = self.rel(&p);
                let have: Vec<&ShareView> = self.shares_of(&rel);
                let writable = have.first().map(|s| s.writable).unwrap_or(false);
                let chosen = have.iter().map(|s| self.share_key(s)).collect();
                self.dialog = Some(Dialog::ShareWith { rel, chosen, writable });
            }
            Action::EndShare(id) => self.share_op(ShareOp::End { id }, t("Sharing ended").into()),
            Action::Unzip(path) => self.op(Op::Unzip { path, password: None }, |_, _| {}),
            Action::SaveCopy(paths) => match self.settings.encrypt {
                EncryptDownloads::Never => self.plain_download(&paths),
                EncryptDownloads::Ask => self.dialog = Some(self.encrypt_dialog(paths, true)),
                // (The server decides from the same settings whether this one is encrypted.)
                EncryptDownloads::Zips | EncryptDownloads::All => {
                    let password = if self.settings.zip_password_set { ZipPassword::Mine } else { ZipPassword::Generate };
                    self.ticket_download(paths, None, password);
                }
            },
            Action::SaveEncrypted(paths) => self.dialog = Some(self.encrypt_dialog(paths, false)),
            Action::Duplicate(paths) => self.op(Op::Duplicate { paths }, |_, _| {}),
            #[cfg(target_arch = "wasm32")]
            Action::AddFiles => {
                let (inbox, ctx) = (self.inbox.clone(), self.ctx.clone());
                net::pick_files(move |files| {
                    let files: Vec<(String, Body)> = files.into_iter().map(|f| (f.name(), Body::File(f))).collect();
                    inbox.borrow_mut().push(Box::new(move |app: &mut FileflopApp| app.upload(files)));
                    ctx.request_repaint();
                });
            }
            // (Choosing files is the browser's part; the picture program has none to choose.)
            #[cfg(not(target_arch = "wasm32"))]
            Action::AddFiles => {}
            Action::Restore(id) => self.op(Op::Restore { id }, |_, _| {}),
            Action::StopLink(token) => self.op(Op::StopLink { token }, |_, _| {}),
        }
    }

    /// Each thing downloaded on its own, as it is (a folder as a zip file).
    pub fn plain_download(&self, paths: &[PathBuf]) {
        for p in paths {
            net::download(&self.file_url(p, "download"));
        }
    }

    /// The dialog of an encrypted download, with the person's default password chosen when they have one.
    pub fn encrypt_dialog(&self, paths: Vec<PathBuf>, ask: bool) -> Dialog {
        let pick = if self.settings.zip_password_set { PasswordPick::Mine } else { PasswordPick::Made };
        Dialog::Encrypt { paths, ask, encrypt: !ask, pick, typed: String::new(), shown: false }
    }

    /// Gets a download ready on the server (which checks it, and keeps any password), then lets the browser
    /// fetch it by its ticket. A password the server made is shown once. `encrypt` None: as the person's
    /// settings say.
    pub fn ticket_download(&mut self, paths: Vec<PathBuf>, encrypt: Option<bool>, password: ZipPassword) {
        let Some((root, paths)) = self.one_place_of(&paths) else {
            return self.oops(crate::lang::look(crate::starred::ONE_PLACE));
        };
        let ask = DownloadAsk { root, paths, encrypt, password };
        self.post("/api/download", &ask, |app, r: Result<DownloadReady, String>| match r {
            Ok(ready) => {
                net::download(&format!("/api/ticket/{}", net::encode(&ready.ticket)));
                match ready.password {
                    Some(password) => app.dialog = Some(Dialog::MadePassword { password, name: ready.name }),
                    None if ready.encrypted => app.toast(tf("\"{name}\" comes encrypted", &[("name", &ready.name)])),
                    None => {}
                }
            }
            Err(e) => app.oops(e),
        });
    }

    pub fn do_delete(&mut self, paths: Vec<PathBuf>) {
        if let Err(e) = self.check_writable() {
            self.oops(e);
            return;
        }
        self.viewer = None;
        self.op(Op::Trash { paths }, |_, _| {});
    }

    /// Deletes for good at once, without the trash (after the second question).
    pub fn do_delete_for_good(&mut self, paths: Vec<PathBuf>) {
        if let Err(e) = self.check_writable() {
            self.oops(e);
            return;
        }
        self.viewer = None;
        self.op(Op::Delete { paths }, |_, _| {});
    }

    /// May "Delete for good" be offered here? (Not in someone else's folder, nor without the right.)
    pub fn may_delete_for_good(&self) -> bool {
        self.may().empty_trash && self.shared_by().is_none()
    }

    pub fn do_rename(&mut self, path: &Path, name: &str) -> Result<(), String> {
        self.check_writable()?;
        valid_name(name)?;
        self.op(Op::Rename { path: path.to_path_buf(), name: name.trim().to_string() }, |_, _| {});
        Ok(())
    }

    pub fn do_target(&mut self, paths: Vec<PathBuf>, copy: bool, target: PathBuf) {
        if paths.iter().any(|p| self.elsewhere(p).is_some()) {
            return self.oops(crate::lang::look(crate::starred::OPEN_FIRST));
        }
        if let Err(e) = self.check_writable() {
            self.oops(e);
            return;
        }
        if copy {
            return self.op(Op::Copy { paths, target }, |_, _| {});
        }
        // A move can be taken back for a few seconds, when every thing was moved.
        let from: Vec<PathBuf> = paths.iter().map(|p| p.parent().map(|d| d.to_path_buf()).unwrap_or_else(|| PathBuf::from("/"))).collect();
        let root = self.root_id();
        self.op(Op::Move { paths, target }, move |app, done| {
            if !done.select.is_empty() && done.select.len() == from.len() && done.problems.is_empty() {
                // (The line with the Undo button says it; the plain message isn't shown twice.)
                app.toasts.retain(|t| t.text != done.text);
                app.undo = Some(Undo { text: done.text.clone(), back: done.select.iter().cloned().zip(from).collect(), root, at: Instant::now() });
            }
        });
    }

    /// Puts back what the last move moved.
    pub fn undo_move(&mut self) {
        let Some(u) = self.undo.take() else { return };
        if u.root != self.root_id() {
            return;
        }
        let mut by_folder: Vec<(PathBuf, Vec<PathBuf>)> = Vec::new();
        for (now, from) in u.back {
            match by_folder.iter_mut().find(|(f, _)| *f == from) {
                Some((_, v)) => v.push(now),
                None => by_folder.push((from, vec![now])),
            }
        }
        for (target, paths) in by_folder {
            self.op(Op::Move { paths, target }, |_, _| {});
        }
    }

    // ───────────────────────── dragging ─────────────────────────

    /// Starts dragging `path`: the whole selection when it is part of it, else it alone.
    pub fn start_drag(&mut self, e: &Entry) {
        if self.dialog.is_some() || matches!(self.place, Place::Shared | Place::Trash | Place::Settings | Place::Pads | Place::Remote | Place::Panel) {
            return;
        }
        if !self.selection.contains(&e.path) {
            self.selection.clear();
            self.selection.insert(e.path.clone());
            self.anchor = Some(e.path.clone());
        }
        let paths = self.selected();
        let paths = if paths.is_empty() { vec![e.path.clone()] } else { paths.to_vec() };
        let label = if paths.len() == 1 { e.name.clone() } else { count_words(paths.len()) };
        self.drag = Some(Drag { paths, label, is_dir: e.is_dir });
    }

    /// May what is being dragged (or files from the computer, when nothing is) be dropped there?
    pub fn may_drop(&self, at: &DropAt) -> bool {
        if let DropAt::Collection(id) = at {
            return self.may_drop_into(id);
        }
        // Things of a collection only go into another collection (their own places are elsewhere).
        if self.shown_collection().is_some() {
            return false;
        }
        match (&self.drag, at) {
            (None, DropAt::Folder(_)) => self.writable(),
            (None, _) => false,
            // Not into itself or a folder inside it, and not where it already is.
            (Some(d), DropAt::Folder(t)) => self.writable() && !d.paths.iter().any(|p| t.starts_with(p)) && !d.paths.iter().all(|p| p.parent() == Some(t.as_path())),
            (Some(_), DropAt::Root(i)) => *i != self.root && self.roots.get(*i).map(|r| r.writable).unwrap_or(false),
            (Some(_), DropAt::Trash) => self.writable(),
            (_, DropAt::Collection(_)) => false,
        }
    }

    /// Where the pointer is while something is dragged: the page's own things, or files from the computer.
    pub fn drag_pos(&self, ctx: &egui::Context) -> Option<egui::Pos2> {
        if self.drag.is_some() {
            return ctx.pointer_latest_pos();
        }
        if ctx.input(|i| i.raw.hovered_files.is_empty() && i.raw.dropped_files.is_empty()) {
            return None;
        }
        let zoom = ctx.zoom_factor().max(0.1);
        net::file_drag_at().map(|(x, y)| egui::pos2(x / zoom, y / zoom))
    }

    /// Says that `rect` is a place to drop things; lights it up when the pointer is over it with something.
    pub fn drop_spot(&mut self, ui: &egui::Ui, rect: egui::Rect, at: DropAt) {
        let seen = rect.intersect(ui.clip_rect());
        if !seen.is_positive() {
            return;
        }
        self.drop_spots.push((seen, at.clone()));
        let Some(pos) = self.drag_pos(ui.ctx()) else { return };
        if !seen.contains(pos) {
            return;
        }
        if self.may_drop(&at) {
            ui.painter().rect_stroke(rect.shrink(1.0), egui::CornerRadius::same(10), egui::Stroke::new(2.0, self.pal.accent), egui::StrokeKind::Inside);
            self.drop_at = Some(at);
        }
    }

    /// At the end of a frame: the badge beside the pointer, opening a folder that is held over, and the drop.
    pub fn drag_frame(&mut self, ctx: &egui::Context) {
        let Some(drag) = &self.drag else {
            self.held_over = None;
            return;
        };
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.drag = None;
            self.drop_at = None;
            return;
        }
        let copy = ctx.input(|i| i.modifiers.alt);
        if ctx.input(|i| i.pointer.any_released() || !i.pointer.any_down()) {
            let paths = drag.paths.clone();
            // Where it was let go, from every place drawn in this frame (whatever was drawn before the
            // drag began counts too).
            let at = ctx.input(|i| i.pointer.interact_pos().or(i.pointer.latest_pos()));
            let target = at.and_then(|pos| self.drop_spots.iter().rev().find(|(rect, spot)| rect.contains(pos) && self.may_drop(spot)).map(|(_, spot)| spot.clone()));
            self.drop_at = None;
            self.drag = None;
            self.held_over = None;
            match target {
                Some(DropAt::Folder(target)) => self.do_target(paths, copy, target),
                Some(DropAt::Root(i)) => self.actions.push(Action::SendTo(paths, i)),
                Some(DropAt::Trash) => self.actions.push(Action::AskDelete(paths)),
                Some(DropAt::Collection(id)) => self.drop_into_collection(id, &paths),
                None => {}
            }
            return;
        }
        // A folder held over for a moment opens, so the drop can go deeper.
        match (&self.drop_at, &self.held_over) {
            (Some(at), Some((held, since))) if at == held => {
                if let DropAt::Folder(p) = at {
                    // (In columns, a folder on the way to the one shown is already open beside it.)
                    let on_way = self.columns_shown() && self.current_dir().starts_with(p);
                    if since.elapsed() > Duration::from_millis(1100) && self.place != Place::Files(p.clone()) && !on_way {
                        let p = p.clone();
                        self.held_over = None;
                        self.go(Place::Files(p));
                    }
                }
            }
            (Some(at), _) => self.held_over = Some((at.clone(), Instant::now())),
            (None, _) => self.held_over = None,
        }
        let Some(drag) = &self.drag else { return };
        let pal = self.pal;
        let word = match &self.drop_at {
            Some(DropAt::Folder(_)) if copy => t("Copy here"),
            Some(DropAt::Folder(_)) => t("Move here"),
            Some(DropAt::Root(_)) => t("Copy here"),
            Some(DropAt::Trash) => t("To the trash"),
            Some(DropAt::Collection(_)) => t("Add to the collection"),
            None => "",
        };
        ctx.set_cursor_icon(if self.drop_at.is_some() { egui::CursorIcon::Grabbing } else { egui::CursorIcon::NoDrop });
        if let Some(pos) = ctx.pointer_latest_pos() {
            let p = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("drag-badge")));
            let text = if word.is_empty() { drag.label.clone() } else { format!("{}  ·  {word}", drag.label) };
            let g = crate::widgets::elided(&p, &text, theme::font(13.0), pal.text, 280.0);
            let rect = egui::Rect::from_min_size(pos + egui::vec2(14.0, 16.0), egui::vec2(g.size().x + 44.0, 32.0));
            p.rect(rect, egui::CornerRadius::same(9), pal.raised, egui::Stroke::new(1.0, if self.drop_at.is_some() { pal.accent } else { pal.border }), egui::StrokeKind::Inside);
            crate::icons::draw(&p, egui::Rect::from_min_size(rect.min + egui::vec2(10.0, 8.0), egui::vec2(16.0, 16.0)), if drag.is_dir { crate::icons::Icon::Folder } else { crate::icons::Icon::File }, pal.accent);
            p.galley(egui::pos2(rect.min.x + 34.0, rect.center().y - g.size().y / 2.0), g, pal.text);
        }
        ctx.request_repaint();
    }

    pub fn do_zip(&mut self, paths: Vec<PathBuf>, name: &str) -> Result<(), String> {
        self.check_writable()?;
        valid_name(name)?;
        self.op(Op::Zip { paths, name: name.trim().to_string() }, |_, _| {});
        Ok(())
    }

    /// Unzips a zip file whose files are locked, with the password typed for it (sent once, kept nowhere).
    pub fn unzip_with_password(&mut self, path: PathBuf, password: String) {
        self.op(Op::Unzip { path, password: Some(fileflop_shared::api::Secret(password)) }, |_, _| {});
    }

    pub fn do_new_folder(&mut self, name: &str) -> Result<(), String> {
        self.check_writable()?;
        valid_name(name)?;
        // A new folder goes into the folder of the place chosen; from a collection, its top.
        if self.shown_collection().is_some() {
            self.go(Place::Files(self.home.clone()));
        }
        if self.items.iter().any(|e| e.name == name.trim()) {
            return Err(tf("\"{name}\" already exists here.", &[("name", &name.trim())]));
        }
        self.op(Op::NewFolder { dir: self.current_dir(), name: name.trim().to_string() }, |_, _| {});
        Ok(())
    }

    /// A new folder beside the chosen files and folders, and these moved into it.
    pub fn do_new_folder_with(&mut self, name: &str, paths: &[PathBuf]) -> Result<(), String> {
        valid_name(name)?;
        self.check_writable()?;
        let name = name.trim().to_string();
        if self.items.iter().any(|e| e.name == name) {
            return Err(tf("\"{name}\" already exists here.", &[("name", &name)]));
        }
        let dir = self.current_dir();
        let (target, paths) = (dir.join(&name), paths.to_vec());
        self.op(Op::NewFolder { dir, name }, move |app, _| {
            app.selection.clear();
            app.op(Op::Move { paths, target }, |_, _| {});
        });
        Ok(())
    }

    /// An empty text file in the folder shown. Without an ending it is a ".txt".
    pub fn do_new_file(&mut self, name: &str) -> Result<(), String> {
        valid_name(name)?;
        self.check_writable()?;
        if self.shown_collection().is_some() {
            self.go(Place::Files(self.home.clone()));
        }
        let name = name.trim();
        let name = if std::path::Path::new(name).extension().is_some() { name.to_string() } else { format!("{name}.txt") };
        if self.items.iter().any(|e| e.name == name) {
            return Err(tf("\"{name}\" already exists here.", &[("name", &name)]));
        }
        self.op(Op::NewNote { dir: self.current_dir(), name }, |_, _| {});
        Ok(())
    }

    pub fn empty_trash(&mut self) {
        if let Err(e) = self.check_writable() {
            self.oops(e);
            return;
        }
        self.op(Op::EmptyTrash, |_, _| {});
    }

    pub fn purge(&mut self, id: &str) {
        self.op(Op::Purge { id: id.to_string() }, |_, _| {});
    }

    // ───────────────────────── looking at a file ─────────────────────────

    pub fn open_viewer(&mut self, e: Entry) {
        self.look_at(e, false);
    }

    /// Looks at a file. A name of no known kind is read as text; when it isn't text, the viewer says so, or
    /// (`download_binary`: a double-click) it is downloaded at once instead.
    pub fn look_at(&mut self, e: Entry, download_binary: bool) {
        // (All the pages, as a PDF, asked for beside the picture of the first.)
        if self.shows_as_pdf(&e) {
            self.ask_as_pdf(&e);
        }
        let path = e.path.clone();
        let (root, p) = self.read_at(&path);
        let shown = move |app: &mut FileflopApp, content: ViewContent| {
            if let Some(v) = app.viewer.as_mut().filter(|v| v.entry.path == path) {
                v.content = content;
            }
        };
        let content = match e.kind {
            Kind::Text | Kind::Code | Kind::Other => {
                let name = e.name.clone();
                let unknown = e.kind == Kind::Other;
                #[derive(serde::Deserialize)]
                struct Text {
                    text: String,
                    cut: bool,
                    #[serde(default)]
                    binary: bool,
                }
                let at = e.path.clone();
                self.get(net::url("/api/text", &[("root", &root), ("path", &p)]), move |app, r: Result<Text, String>| {
                    let c = match r {
                        Ok(t) if unknown && t.binary => {
                            if download_binary && app.may().download && app.viewer.as_ref().is_some_and(|v| v.entry.path == at) {
                                app.viewer = None;
                                app.actions.push(Action::SaveCopy(vec![at]));
                                app.toast(crate::lang::t("Fileflop can't show this file, so it is downloaded."));
                                return;
                            }
                            ViewContent::Nothing(crate::lang::t("Fileflop can't show this file: it isn't text.").into())
                        }
                        Ok(t) => {
                            let md = matches!(model::ext_of(&name).as_str(), "md" | "markdown").then(|| Rc::new(crate::markdown::parse(&t.text)));
                            ViewContent::Text { text: t.text, cut: t.cut, md }
                        }
                        Err(e) => ViewContent::Nothing(e),
                    };
                    shown(app, c)
                });
                ViewContent::Loading
            }
            Kind::Archive if fileflop_shared::archive::listed(&e.name) => {
                self.get(net::url("/api/zip", &[("root", &root), ("path", &p)]), move |app, r: Result<ZipList, String>| {
                    let c = match r {
                        Ok(list) => ViewContent::Zip(list),
                        Err(e) => ViewContent::Nothing(e),
                    };
                    shown(app, c)
                });
                ViewContent::Loading
            }
            Kind::Model3d if e.size <= MODEL_MOST_BYTES => {
                self.send_raw("GET", self.file_url(&e.path, "raw"), Body::Empty, move |app, r| {
                    let c = match r.and_then(|b| crate::stl::parse(&b)) {
                        Ok(m) => ViewContent::Model { mesh: Arc::new(m), texture: None, yaw: 0.0, pitch: 0.0, drawn: None },
                        Err(e) => ViewContent::Nothing(e),
                    };
                    shown(app, c)
                });
                ViewContent::Loading
            }
            // Played or shown by the browser inside the viewer (media.rs), where that works.
            Kind::Video | Kind::Audio | Kind::Pdf if crate::media::shown_here(&e) => self.media_content(&e),
            kind if self.thumbs.kinds.contains(&kind) => {
                let ctx = self.ctx.clone();
                self.get_picture(net::url("/api/preview", &[("root", &root), ("path", &p)]), move |app, pixels| {
                    let c = match pixels {
                        Some(p) => ViewContent::Picture(p.texture(&ctx, "preview")),
                        None => ViewContent::Nothing(t("This file couldn't be shown.").into()),
                    };
                    shown(app, c)
                });
                ViewContent::Loading
            }
            // (Only the kinds a browser plays or shows itself, by the table of endings: not a .mkv or a .wma.)
            Kind::Video | Kind::Audio | Kind::Pdf if fileflop_shared::endings::of(&e.name).shown_as.is_some() => ViewContent::InTab(t("Your browser shows this in a tab of its own.").into()),
            Kind::Video | Kind::Audio => ViewContent::Nothing(t("Browsers can't play this kind of file. Download it to play it.").into()),
            Kind::Program => ViewContent::Nothing(t("A program or installer: download it to use it.").into()),
            _ => ViewContent::Nothing(t("Fileflop can't show this kind of file itself.").into()),
        };
        self.viewer = Some(Viewer { position: None, entry: e, content, zoom: 1.0, pan: egui::Vec2::ZERO, find: Default::default(), shaped: Default::default() });
    }

    /// A picture a Markdown file in `dir` shows, by the address written in it: only one beside it in the
    /// person's place (a relative address), drawn by the server like any preview; one from the web is not
    /// fetched (its words are shown as a link instead).
    pub fn md_picture(&mut self, dir: &Path, src: &str) -> crate::markdown::Pic {
        use crate::markdown::Pic;
        let Some(path) = picture_path(dir, src) else { return Pic::No };
        let name = path.rsplit('/').next().unwrap_or_default().to_string();
        if !self.thumbs.kinds.contains(&model::kind_of(&name, false)) || self.shown_collection().is_some() || dir.starts_with(crate::starred::ELSEWHERE) {
            return Pic::No;
        }
        let key = (self.root_id(), path.clone());
        match self.md_pictures.get(&key) {
            Some(MdPicture::Ready(t)) => return Pic::Ready(t.clone()),
            Some(MdPicture::Asked) => return Pic::Waiting,
            Some(MdPicture::No) => return Pic::No,
            None => {}
        }
        self.md_pictures.insert(key.clone(), MdPicture::Asked);
        let ctx = self.ctx.clone();
        self.get_picture(net::url("/api/preview", &[("root", &key.0), ("path", &path)]), move |app, pixels| {
            let got = match pixels {
                Some(p) => MdPicture::Ready(p.texture(&ctx, format!("md:{}", key.1))),
                None => MdPicture::No,
            };
            app.md_pictures.insert(key, got);
        });
        Pic::Waiting
    }

    /// Steps to the next or previous file of the list while looking at one.
    pub fn viewer_step(&mut self, by: i32) {
        let Some(v) = &self.viewer else { return };
        let current = |e: &Entry| !e.is_dir && e.path == v.entry.path;
        let position = v.position.filter(|&i| self.items.get(i).is_some_and(current));
        let Some(i) = position.or_else(|| self.items.iter().position(current)) else { return };
        let file = |&j: &usize| !self.items[j].is_dir;
        let next = match by.cmp(&0) {
            std::cmp::Ordering::Less => (0..i).rev().filter(file).nth(by.unsigned_abs() as usize - 1),
            std::cmp::Ordering::Greater => (i + 1..self.items.len()).filter(file).nth(by as usize - 1),
            std::cmp::Ordering::Equal => Some(i),
        };
        let Some(j) = next else { return };
        let e = self.items[j].clone();
        self.selection.clear();
        self.selection.insert(e.path.clone());
        self.open_viewer(e);
        if let Some(v) = &mut self.viewer {
            v.position = Some(j);
        }
    }

    /// Nothing is on its way from the server any more: what is drawn now is what stays.
    /// (The picture program waits for this.)
    #[cfg(not(target_arch = "wasm32"))]
    pub fn settled(&self) -> bool {
        let looking = self.viewer.as_ref().map(|v| matches!(v.content, ViewContent::Loading) || v.shaped.waiting()).unwrap_or(false)
            || self.text_editor.as_ref().map(|t| t.loading || t.saving).unwrap_or(false)
            || self.md_pictures.values().any(|p| matches!(p, MdPicture::Asked));
        (self.state.is_some() || self.load_error.is_some())
            && self.busy == 0
            && net::waiting() == 0
            && self.inbox.borrow().is_empty()
            && self.thumbs.settled()
            && (self.user.is_none() || self.index_state.asked.is_none() && (self.index_ready || !self.index_wanted()))
            && !looking
            && !self.inside_waiting()
    }

    // ───────────────────────── every frame ─────────────────────────

    fn poll(&mut self, ctx: &egui::Context) {
        let jobs: Vec<Job> = self.inbox.borrow_mut().drain(..).collect();
        for job in jobs {
            job(self);
        }
        self.thumbs.poll(ctx);
        self.take_news(ctx);
        self.toasts.retain(|t| t.at.elapsed().as_secs_f32() < TOAST_SECONDS);
        if !self.toasts.is_empty() || self.busy > 0 {
            ctx.request_repaint_after(Duration::from_millis(200));
        }
    }

    /// (Dropping files is the browser's part.)
    #[cfg(not(target_arch = "wasm32"))]
    fn dropped(&mut self, _ctx: &egui::Context) {}

    /// Files dropped onto the page go into the folder being shown.
    #[cfg(target_arch = "wasm32")]
    fn dropped(&mut self, ctx: &egui::Context) {
        let files: Vec<(String, Body)> = ctx.input(|i| {
            i.raw.dropped_files.iter().filter_map(|f| Some((f.path().file_name()?.to_string_lossy().to_string(), Body::File(f.web_file()?.clone())))).collect()
        });
        // On the Scratchpad: into the open pad (kept in "My files"), never into the folder shown before.
        if self.place == Place::Pads {
            if !files.is_empty() && self.dialog.is_none() && self.user.is_some() {
                self.pad_put_files(files);
            }
            return;
        }
        if !files.is_empty() && self.dialog.is_none() && self.user.is_some() {
            // Dropped onto a folder: into that folder. Anywhere else: into the folder being shown.
            let onto = self.drag_pos(ctx).and_then(|pos| {
                self.drop_spots.iter().rev().find_map(|(rect, at)| match at {
                    DropAt::Folder(p) if rect.contains(pos) && self.place != Place::Remote && self.shown_collection().is_none() => Some(p.clone()),
                    _ => None,
                })
            });
            self.upload_into(files, onto);
        }
    }

    fn keys(&mut self, ctx: &egui::Context) {
        use egui::Key;
        if self.dialog.is_some() || self.user.is_none() {
            return;
        }
        // The text editor has keys of its own, and nothing behind it moves while it is open.
        if self.compare.is_some() {
            return self.compare_keys(ctx);
        }
        if self.text_editor.is_some() {
            self.text_editor_keys(ctx);
            return;
        }
        let typing = ctx.text_edit_focused();
        let (cmd, shift) = ctx.input(|i| (i.modifiers.command, i.modifiers.shift));
        let pressed = |k: Key| ctx.input(|i| i.key_pressed(k));
        // A text file looked at: Ctrl+F finds in it, and Esc ends that first.
        if self.viewer_find_keys(ctx) {
            return;
        }
        if cmd && pressed(Key::F) {
            self.viewer = None;
            self.focus_search = true;
            return;
        }
        if self.viewer.is_some() {
            // (Space plays and pauses a video or sound file, and closes anything else.)
            if pressed(Key::Space) && !typing && crate::media::plays(self.viewer.as_ref()) {
                crate::media::toggle();
            } else if pressed(Key::Escape) || (pressed(Key::Space) && !typing) {
                self.viewer = None;
            } else if pressed(Key::ArrowRight) && !typing {
                self.viewer_step(1);
            } else if pressed(Key::ArrowLeft) && !typing {
                self.viewer_step(-1);
            }
            return;
        }
        if typing {
            return;
        }
        let browsing = !matches!(self.place, Place::Shared | Place::Trash | Place::Settings | Place::Pads | Place::Remote | Place::Panel);
        if pressed(Key::Escape) {
            self.selection.clear();
        }
        if cmd && pressed(Key::ArrowUp) || pressed(Key::Backspace) && !cmd {
            self.actions.push(Action::Up);
        }
        if cmd && pressed(Key::OpenBracket) {
            self.actions.push(Action::Back);
        }
        if cmd && pressed(Key::CloseBracket) {
            self.actions.push(Action::Forward);
        }
        if !browsing {
            return;
        }
        if cmd && pressed(Key::A) {
            *self.selection = self.items.iter().map(|e| e.path.clone()).collect();
            self.detail = None;
        }
        if cmd && shift && pressed(Key::N) && self.may().upload {
            self.dialog = Some(Dialog::NewFolder { name: t("New folder").into() });
        }
        let selected = self.selected();
        // Delete asks to move to the trash; Shift+Delete asks to delete for good at once.
        if shift && pressed(Key::Delete) && !selected.is_empty() {
            self.actions.push(Action::AskDeleteForGood(selected.to_vec()));
        } else if (pressed(Key::Delete) || cmd && pressed(Key::Backspace)) && !selected.is_empty() {
            self.actions.push(Action::AskDelete(selected.to_vec()));
        }
        if let Some(e) = self.single().cloned() {
            if pressed(Key::Enter) {
                self.actions.push(Action::Open(e.clone()));
            }
            if pressed(Key::Space) {
                self.actions.push(Action::Preview(e.clone()));
            }
            if pressed(Key::F2) {
                self.actions.push(Action::AskRename(e.path.clone()));
            }
        }
        // In columns, Left and Right go out of and into folders (`columns.rs`).
        if self.columns_shown() && self.columns_keys(ctx) {
            return;
        }
        // Arrow keys walk through the list.
        let step = if pressed(Key::ArrowRight) || pressed(Key::ArrowDown) {
            1
        } else if pressed(Key::ArrowLeft) || pressed(Key::ArrowUp) && !cmd {
            -1
        } else {
            0
        };
        if step != 0 && !self.items.is_empty() {
            let at = self.anchor.as_ref().and_then(|a| self.items.iter().position(|e| &e.path == a));
            let next = match at {
                Some(i) => (i as i32 + step).clamp(0, self.items.len() as i32 - 1) as usize,
                None => 0,
            };
            let p = self.items[next].path.clone();
            self.selection.clear();
            self.selection.insert(p.clone());
            self.anchor = Some(p);
            self.detail = None;
        }
    }
}

/// Names can't be empty, hold a slash or be "." / ".." (the server checks again).
pub fn valid_name(name: &str) -> Result<(), String> {
    let n = name.trim();
    if n.is_empty() {
        return Err(t("Give it a name first.").into());
    }
    if n.contains('/') || n.contains('\\') || n.contains(':') {
        return Err(t("A name can't contain / \\ or :").into());
    }
    if n == "." || n == ".." || n == OWN_DIR {
        return Err(t("That name is reserved.").into());
    }
    Ok(())
}

/// What an answer of the server comes to: whether it says the person is signed out (401), and its body, or
/// the words of the error (the server's own when they are short and plain).
pub(crate) fn answer_of(answer: Result<(u16, Vec<u8>), String>) -> (bool, Result<Vec<u8>, String>) {
    match answer {
        Ok((status, bytes)) if (200..300).contains(&status) => (false, Ok(bytes)),
        Ok((status, bytes)) => {
            let text = String::from_utf8_lossy(&bytes).trim().to_string();
            let text = if text.is_empty() || text.len() > 400 || text.starts_with('<') { tf("The server answered with an error ({status}).", &[("status", &status)]) } else { text };
            (status == 401, Err(text))
        }
        Err(e) => (false, Err(e)),
    }
}

pub fn count_words(n: usize) -> String {
    tn(n, "1 item", "{n} items")
}

impl eframe::App for FileflopApp {
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        // "Auto" follows the system's light or dark.
        if let Some(t) = raw.system_theme {
            let dark = t == egui::Theme::Dark;
            if dark != self.system_dark {
                self.system_dark = dark;
                if self.settings.theme == "auto" {
                    self.apply_theme(ctx);
                }
            }
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.frame(ui);
    }
}

impl FileflopApp {
    /// One frame: what arrived, the keys, and the drawing.
    pub(crate) fn frame(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        self.poll(&ctx);
        self.follow_key_zoom(&ctx);
        // Back from another tab or program: show what changed meanwhile.
        let focused = ctx.input(|i| i.focused);
        if focused && !self.was_focused && self.user.is_some() && self.busy == 0 && self.dialog.is_none() {
            if self.place == Place::Remote {
                self.remote_list();
            } else {
                // (The index of the whole place only when it is a while old: what changed in the folders shown
                // was told by the server's news, and is read again here.)
                if self.index_state.came.is_some_and(|c| c.elapsed() > INDEX_EVERY) {
                    self.index_behind();
                }
                self.detail = None;
                self.folder_size = None;
                self.ask_again(true);
            }
        }
        self.was_focused = focused;
        self.dropped(&ctx);
        self.keys(&ctx);
        self.apply_actions();
        self.pad_pump(&ctx);
        // (A pad, the text editor and a text file looked at have a find of their own.)
        let text_shown = self.text_editor.is_some() || self.viewer.as_ref().is_some_and(|v| matches!(v.content, ViewContent::Text { .. }));
        let own_find = (self.place == Place::Pads && self.pads.open.is_some() || text_shown) && self.dialog.is_none();
        self.say_open();
        if own_find != self.own_find {
            self.own_find = own_find;
            net::own_find(own_find);
        }
        self.pad_paste_switch();
        self.follow_lang(&ctx);
        self.drop_at = None;
        self.drop_spots.clear();
        self.draw(ui);
        self.drag_frame(&ctx);
        self.apply_actions();
        self.media_frame(&ctx);
        self.keep_index(&ctx);
        self.keep_room(&ctx);
        self.address_frame();
    }
}

#[cfg(test)]
mod tests {
    use super::{picture_path, FileflopApp};
    use crate::model::{kind_of, Entry};
    use std::path::{Path, PathBuf};

    fn entry(path: &str, is_dir: bool, size: u64) -> Entry {
        let name = path.rsplit('/').next().unwrap_or_default().to_string();
        Entry { path: PathBuf::from(path), kind: kind_of(&name, is_dir), name, is_dir, size, modified: 0 }
    }

    #[test]
    fn parallel_pages_wait_for_the_first_and_stop_after_replacement() {
        use super::{Page, PagePair, PageStep};
        let page = |name, next: Option<&str>| Ok(Page {
            entries: vec![entry(name, false, 1)], append: true, next: next.map(String::from), ..Default::default()
        });
        for reverse in [false, true] {
            let mut pair = PagePair::default();
            let first = page("/a", Some("b"));
            let second = page("/b", Some("c,d"));
            if reverse {
                assert_eq!(pair.arrive(true, true, second), Ok(PageStep::Wait));
                assert_eq!(pair.arrive(false, true, first), Ok(PageStep::Next("c,d".into())));
            } else {
                assert_eq!(pair.arrive(false, true, first), Ok(PageStep::Preview));
                assert_eq!(pair.arrive(true, true, second), Ok(PageStep::Next("c,d".into())));
            }
            assert_eq!(pair.pages.rows.entries.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), ["a", "b"]);
        }
        let mut pair = PagePair::default();
        assert_eq!(pair.arrive(false, true, Ok(Page::default())), Ok(PageStep::Complete));
        assert_eq!(pair.arrive(true, true, Err("late".into())), Ok(PageStep::Wait));
        let mut pair = PagePair::default();
        assert_eq!(pair.arrive(true, true, Err("failed".into())), Ok(PageStep::Wait));
        assert_eq!(pair.arrive(false, true, page("/a", Some("b"))), Err("failed".into()));
    }

    #[test]
    fn folder_pages_grow_until_a_stale_cursor_replaces_them() {
        use fileflop_shared::columns::{About, Page};
        let page = |path: &str, append, next: Option<&str>| Page {
            entries: vec![entry(path, false, 1)],
            about: Some(vec![About { path: path.into(), ..Default::default() }]),
            append,
            next: next.map(String::from),
        };
        let mut pages = super::FolderPages::default();
        assert_eq!(pages.add(page("/one", false, Some("a"))).as_deref(), Some("a"));
        assert_eq!(pages.add(page("/two", true, Some("b"))).as_deref(), Some("b"));
        assert_eq!(pages.rows.entries.len(), 2);
        assert_eq!(pages.rows.about.as_ref().unwrap()[1].path, PathBuf::from("/two"));
        assert!(pages.add(page("/new", false, None)).is_none());
        assert_eq!(pages.rows.entries.len(), 1);
        assert_eq!(pages.rows.entries[0].name, "new");
        assert_eq!(pages.rows.about.unwrap().len(), 1);
    }

    #[test]
    fn a_preview_preserves_selection_and_does_not_replace_a_full_list() {
        let mut app = FileflopApp::new(&egui::Context::default());
        let dir = PathBuf::from("/");
        app.place = super::Place::Files(dir.clone());
        app.selection.insert("/later.txt".into());
        let first = fileflop_shared::columns::Page {
            entries: vec![entry("/first.txt", false, 1)],
            about: Some(vec![fileflop_shared::columns::About { path: "/first.txt".into(), created: 100, ..Default::default() }]),
            next: Some("example".into()),
            append: false,
        };
        assert!(app.preview_list(&dir, &first, false));
        assert_eq!(app.created_of(&app.items[0]), 100);
        assert!(app.selection.contains(&PathBuf::from("/later.txt")));
        assert!(!app.tree_cache.contains_key(&dir));
        app.take_list(dir.clone(), vec![entry("/later.txt", false, 2)], None);
        assert!(!app.preview_list(&dir, &first, false));
        assert_eq!(app.items[0].name, "later.txt");
    }

    /// While files of an upload arrive the folder is read again now and then; a reading asked earlier whose
    /// answer comes after the one asked at the end (a big folder, a slow line) doesn't put the older list back.
    #[test]
    fn an_older_list_that_comes_late_is_dropped() {
        use super::Place;
        use fileflop_shared::api::{Me, RootInfo, RootKind};
        let ctx = egui::Context::default();
        let mut app = FileflopApp::new(&ctx);
        app.user = Some(Me { maintainer: false, audit_log: false, id: "u1".into(), name: "alice".into(), display: "Alice".into(), admin: false, has_password: true, linked: false, directory: false });
        app.roots = vec![RootInfo { id: "home".into(), name: "My files".into(), kind: RootKind::Home, writable: true, owner: String::new(), away: String::new() }];
        let dir = PathBuf::from("/");
        app.place = Place::Files(dir.clone());
        app.upload_look();
        app.upload_look();
        assert_eq!(app.lists_asked, 2);
        let (old, new) = (vec![entry("/a.txt", false, 1)], vec![entry("/a.txt", false, 1), entry("/Trip", true, 0)]);
        let generation = app.generation;
        let about = |created| vec![fileflop_shared::columns::About {
            path: "/a.txt".into(), created, made_by: None, changed_by: None,
        }];
        app.receive_list(generation, 2, dir.clone(), Ok(new.clone()), Some(about(200)));
        assert!(!app.listing);
        app.receive_list(generation, 1, dir.clone(), Ok(old), Some(about(100)));
        assert_eq!(app.created_of(&new[0]), 200);
        assert_eq!(app.items.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), ["Trip", "a.txt"]);
        assert_eq!(app.tree_cache.get(&dir).map(|f| f.len()), Some(1), "the new folder is in the tree");
        // In order, each is taken.
        app.upload_look();
        app.list_came(generation, 3, dir.clone(), Ok(vec![entry("/b.txt", false, 1)]));
        assert_eq!(app.items.len(), 1);
    }

    #[test]
    fn small_pictures_are_asked_a_few_at_a_time_and_only_while_their_rows_are_drawn() {
        use super::{Slot, Thumbs, THUMBS_AT_ONCE};
        let ctx = egui::Context::default();
        let mut t = Thumbs::new();
        t.kinds = vec![crate::model::Kind::Image];
        let rows: Vec<Entry> = (0..10).map(|i| entry(&format!("/p{i}.jpg"), false, 1)).collect();
        // A frame draws all ten rows; the next asks for the last ones drawn first, a few at a time.
        rows.iter().for_each(|e| assert!(t.get(e).is_none()));
        t.poll(&ctx);
        assert_eq!(t.asked, THUMBS_AT_ONCE);
        let asked = |t: &Thumbs| t.slots.iter().filter(|(_, s)| matches!(s, Slot::Asked)).map(|(k, _)| k.0.clone()).collect::<std::collections::BTreeSet<_>>();
        assert_eq!(asked(&t), (6..10).map(|i| PathBuf::from(format!("/p{i}.jpg"))).collect());
        // Scrolled: only the first two rows are drawn now. The others' wishes are forgotten after a frame.
        rows[..2].iter().for_each(|e| assert!(t.get(e).is_none()));
        t.poll(&ctx);
        rows[..2].iter().for_each(|e| assert!(t.get(e).is_none()));
        t.poll(&ctx);
        assert_eq!(t.slots.len(), 6, "four on their way, two still wished for");
        assert_eq!(t.queue.len(), 2);
        // Another folder: what is wished for goes; what is on its way still counts.
        t.forget_wishes();
        assert!(t.queue.is_empty() && t.slots.len() == 4 && t.asked == THUMBS_AT_ONCE);
        t.clear("elsewhere");
        assert_eq!(t.asked, THUMBS_AT_ONCE, "their connections are still taken");
    }

    #[test]
    fn the_index_is_wanted_only_while_something_shown_needs_it() {
        use fileflop_shared::api::{Me, RootInfo, RootKind};
        let mut app = FileflopApp::new(&egui::Context::default());
        assert!(!app.index_wanted(), "nobody is signed in");
        app.user = Some(Me { maintainer: false, audit_log: false, id: "u1".into(), name: "alice".into(), display: String::new(), admin: false, has_password: true, linked: false, directory: false });
        app.roots = vec![RootInfo { id: "home".into(), name: "My files".into(), kind: RootKind::Home, writable: true, owner: String::new(), away: String::new() }];
        app.place = super::Place::Files(PathBuf::from("/Notes"));
        app.settings.side = false;
        assert!(!app.index_wanted(), "a folder without the side list");
        app.settings.side = true;
        assert!(app.index_wanted(), "the side list's tree and numbers");
        app.listing = true;
        assert!(!app.index_wanted(), "the open folder gets both batches before the sidebar scans");
        app.place = super::Place::Search;
        assert!(app.index_wanted(), "navigation to search takes priority");
        app.listing = false;
        app.settings.side = false;
        for place in [super::Place::Photos, super::Place::Recent, super::Place::Search, super::Place::Starred, super::Place::Shared] {
            app.place = place;
            assert!(app.index_wanted() && app.index_page());
        }
        app.place = super::Place::Pads;
        assert!(!app.index_wanted());
        app.place = super::Place::Remote;
        app.settings.side = true;
        assert!(!app.index_wanted(), "external storage has no index");
    }

    #[test]
    fn what_is_worked_out_once_is_worked_out_again_after_a_change() {
        let mut app = FileflopApp::new(&egui::Context::default());
        *app.items = vec![entry("/a.txt", false, 1), entry("/b", true, 0), entry("/c.jpg", false, 4)];
        assert!(app.selected().is_empty() && app.folder_count() == 1);
        assert_eq!(app.file_totals(), (2, 5));
        app.selection.insert(PathBuf::from("/c.jpg"));
        app.selection.insert(PathBuf::from("/a.txt"));
        // In the list's order, with their size; asking again gives the same, without working it out again.
        assert_eq!(*app.selected(), vec![PathBuf::from("/a.txt"), PathBuf::from("/c.jpg")]);
        assert!(std::rc::Rc::ptr_eq(&app.selected(), &app.selected()));
        assert_eq!(app.selected_size(), 5);
        assert!(app.single().is_none());
        // The list changes: what is gone from it is no longer selected.
        app.items.retain(|e| e.name != "a.txt");
        assert_eq!(app.file_totals(), (1, 4));
        assert_eq!(*app.selected(), vec![PathBuf::from("/c.jpg")]);
        assert_eq!(app.single().map(|e| e.name.as_str()), None, "two are still in the selection");
        app.selection.remove(Path::new("/a.txt"));
        assert_eq!(app.single().map(|e| e.name.as_str()), Some("c.jpg"));
        app.selection.clear();
        assert!(app.selected().is_empty() && app.selected_size() == 0);

        // The side list's numbers follow the index.
        *app.index = vec![entry("/a.txt", false, 1), entry("/c.jpg", false, 4)];
        assert_eq!(app.index_numbers(), (2, 5, 4));
        app.index.push(entry("/d.png", false, 10));
        assert_eq!(app.index_numbers(), (3, 15, 14));

        // The tree's rows follow what is open and the folders known.
        app.tree_cache.insert(PathBuf::from("/"), vec![(PathBuf::from("/b"), "b".into())]);
        app.tree_cache.insert(PathBuf::from("/b"), vec![(PathBuf::from("/b/in"), "in".into())]);
        let names = |app: &FileflopApp| app.tree_rows(Path::new("/"), 0).0.iter().map(|r| (r.name.clone(), r.depth, r.has_children)).collect::<Vec<_>>();
        assert_eq!(names(&app), vec![("b".to_string(), 0, true)]);
        app.tree_open.insert(PathBuf::from("/b"));
        assert_eq!(names(&app), vec![("b".to_string(), 0, true), ("in".to_string(), 1, false)]);
        app.tree_cache.insert(PathBuf::from("/b"), Vec::new());
        assert_eq!(names(&app), vec![("b".to_string(), 0, false)]);

        // The trash, newest first, follows the notes.
        let gone = |id: &str, deleted: u64| fileflop_shared::meta::TrashItem { id: id.into(), name: id.into(), from: id.into(), deleted, is_dir: false, size: 1 };
        app.meta.trash = vec![gone("old", 1), gone("new", 9)];
        assert_eq!(*app.trash_newest_first(), vec![1, 0]);
        app.meta.trash.push(gone("newest", 20));
        assert_eq!(*app.trash_newest_first(), vec![2, 1, 0]);

        // The folders offered to move to follow the index, what is moved and the place.
        app.home = PathBuf::from("/");
        *app.index = vec![entry("/b", true, 0), entry("/a", true, 0), entry("/a/in", true, 0), entry("/x.txt", false, 1)];
        let p = |v: &[&str]| v.iter().map(PathBuf::from).collect::<Vec<_>>();
        assert_eq!(*app.target_folders(&p(&["/a"]), false), p(&["/", "/b"]));
        assert_eq!(*app.target_folders(&p(&["/a"]), true), p(&["/", "/a", "/a/in", "/b"]));
        assert_eq!(*app.target_folders(&p(&["/b"]), false), p(&["/", "/a", "/a/in"]));
        app.index.push(entry("/c", true, 0));
        assert_eq!(*app.target_folders(&p(&["/b"]), false), p(&["/", "/a", "/a/in", "/c"]));
        app.home = PathBuf::from("/c");
        assert_eq!(app.target_folders(&p(&["/b"]), false)[0], PathBuf::from("/c"));

        // The links find their files in the list or the index, and follow both and the notes.
        app.home = PathBuf::from("/");
        let link = |token: &str, path: &str| fileflop_shared::meta::Link { token: token.into(), path: path.into(), created: 0, expires: None, downloads: 0, by: String::new() };
        app.meta.links = vec![link("t1", "x.txt"), link("t2", "new.txt")];
        let found = |app: &FileflopApp| app.link_entries().iter().map(|(l, e)| (l.token.clone(), e.as_ref().map(|e| e.size))).collect::<Vec<_>>();
        assert_eq!(found(&app), vec![("t1".into(), Some(1)), ("t2".into(), None)]);
        app.items.push(entry("/new.txt", false, 7));
        assert_eq!(found(&app), vec![("t1".into(), Some(1)), ("t2".into(), Some(7))]);
        app.meta.links.remove(0);
        assert_eq!(found(&app), vec![("t2".into(), Some(7))]);
    }

    #[test]
    fn viewer_skips_folders_and_recovers_after_reordering() {
        let mut app = FileflopApp::new(&egui::Context::default());
        *app.items = vec![entry("/a.jpg", false, 1), entry("/b", true, 0), entry("/c.jpg", false, 4)];
        app.open_viewer(app.items[0].clone());
        app.viewer_step(1);
        assert_eq!(app.viewer.as_ref().unwrap().entry.name, "c.jpg");
        app.viewer_step(1);
        assert_eq!(app.viewer.as_ref().unwrap().entry.name, "c.jpg");
        app.items.reverse();
        app.viewer_step(1);
        assert_eq!(app.viewer.as_ref().unwrap().entry.name, "a.jpg");
        app.viewer_step(-1);
        assert_eq!(app.viewer.as_ref().unwrap().entry.name, "c.jpg");
    }

    #[test]
    fn markdown_pictures_are_only_ones_inside_the_place() {
        let dir = Path::new("/Notes/2026");
        assert_eq!(picture_path(dir, "cat.png").as_deref(), Some("/Notes/2026/cat.png"));
        assert_eq!(picture_path(dir, "./pics/My%20cat.png?v=2#top").as_deref(), Some("/Notes/2026/pics/My cat.png"));
        assert_eq!(picture_path(dir, "../../Photos/Dunes.jpg").as_deref(), Some("/Photos/Dunes.jpg"));
        assert_eq!(picture_path(dir, "/Photos/Dunes.jpg").as_deref(), Some("/Photos/Dunes.jpg"));
        for refused in ["../../../outside.png", "https://example.com/a.png", "//example.com/a.png", "data:image/png;base64,xx", "javascript:x", "", "../../..", "bad%zz.png"] {
            assert_eq!(picture_path(dir, refused), None, "{refused}");
        }
    }
}
