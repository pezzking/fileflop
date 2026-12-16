//! The Scratchpad: each person's pads of plain text, typed in live from several browsers, with history.
//!
//! A pad lives in `<data>/pads/<person's id>/<pad's id>/`: `pad.json` (its title and dates), `text.txt`,
//! and `history/<when>_<lines>.txt` (earlier states). Not among the person's files: nothing else changes
//! a pad under an open editor. Ids are made here and checked on every request. Here a pad is named by its
//! owner and its id; who else may reach it (a pad shared with them) is decided before, in pad_share.rs.
//!
//! While a pad is open it is held in memory (a "session"): every edit is fitted over the edits that came
//! in since the revision it was made on (the method rustpad uses, see THIRD-PARTY.md), then told to all
//! who have it open in order. The text is written a moment after typing stops, and when the server is
//! stopped (stop.rs).

use crate::store;
use fileflop_shared::pad::{diff, sort_pads, OperationSeq, PadEdit, PadInfo, PadOpen, PadSend, PadSince, PadVersion, MOST_TEXT, MOST_TITLE};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Pads one person may have.
const MOST_PADS: usize = 200;
/// Edits kept in memory per open pad, for pages that fell behind; a page further behind starts anew.
const KEPT_EDITS: usize = 2000;
/// The text is written this long after typing stopped, and at least this often while it goes on.
const SAVE_AFTER: Duration = Duration::from_secs(2);
const SAVE_AT_LEAST: Duration = Duration::from_secs(30);
/// A version is kept this long after typing stopped, and at least this often while it goes on.
const VERSION_AFTER: Duration = Duration::from_secs(180);
const VERSION_AT_LEAST: Duration = Duration::from_secs(600);
/// A pad nobody touched for this long leaves the memory (it stays on disk).
const FORGET_AFTER: Duration = Duration::from_secs(900);
/// History: everything for a day, then one an hour for a month, then one a day; and at most this much.
const DAY: u64 = 24 * 3600;
const MONTH: u64 = 30 * DAY;
const MOST_HISTORY: u64 = 20 * 1024 * 1024;
/// A removed pad is kept this long in `removed/`.
const REMOVED_KEPT: u64 = 30 * DAY;

/// Why something about a pad wasn't done.
#[derive(Debug, PartialEq)]
pub enum No {
    /// The pad isn't there (or isn't this person's).
    Gone,
    /// The page is behind (or the server was restarted): it should ask where things stand.
    Behind,
    /// Said to the person as it is.
    Refused(String),
    /// The person may reach the pad, but not do this with it (it is shared with them).
    Forbidden(&'static str),
}

fn refused(e: impl ToString) -> No {
    No::Refused(e.to_string())
}

#[derive(Default, Serialize, Deserialize)]
struct Kept {
    title: String,
    created: u64,
    changed: u64,
    /// Kept at the top of the list (pads kept before there were pins have none).
    #[serde(default)]
    pinned: bool,
}

struct Session {
    dir: PathBuf,
    title: String,
    created: u64,
    changed: u64,
    pinned: bool,
    text: String,
    revision: usize,
    epoch: String,
    /// The latest edits; the last one made `revision`.
    edits: VecDeque<PadEdit>,
    /// The last edit taken from each page: (its count, the revision it became, when).
    seen: HashMap<String, (u64, usize, Instant)>,
    unsaved_since: Option<Instant>,
    unversioned_since: Option<Instant>,
    last_edit: Instant,
    used: Instant,
}

#[derive(Default)]
pub struct Pads {
    open: Mutex<HashMap<(String, String), Session>>,
    /// Held while a pad's files are written, so two writes never cross.
    disk: Mutex<()>,
}

fn safe(id: &str) -> bool {
    (4..=40).contains(&id.len()) && id.chars().all(|c| c.is_ascii_alphanumeric())
}

/// The folder of one person's pads.
fn person_dir(user: &str) -> Result<PathBuf, No> {
    if !safe(user) {
        return Err(No::Gone);
    }
    Ok(store::pads_dir().join(user))
}

fn pad_dir(user: &str, pad: &str) -> Result<PathBuf, No> {
    if !safe(pad) || pad == "removed" {
        return Err(No::Gone);
    }
    Ok(person_dir(user)?.join(pad))
}

fn write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    // (Pads are kept sealed when the server has a key: sealed.rs, "what Fileflop keeps itself".)
    let bytes = crate::sealed::own_bytes(path, bytes)?;
    let tmp = path.with_extension("new");
    std::fs::write(&tmp, bytes).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, path).map_err(|e| e.to_string())
}

fn write_pad(dir: &Path, kept: &Kept, text: &str) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    write(&dir.join("text.txt"), text.as_bytes())?;
    write(&dir.join("pad.json"), serde_json::to_string_pretty(kept).map_err(|e| e.to_string())?.as_bytes())
}

fn read_kept(dir: &Path) -> Option<Kept> {
    serde_json::from_str(&crate::sealed::own_text(&dir.join("pad.json"))?).ok()
}

/// A title as it is kept: one line, not too long, never empty.
fn clean_title(title: &str) -> String {
    let t: String = title.chars().filter(|c| !c.is_control()).take(MOST_TITLE).collect();
    let t = t.trim();
    if t.is_empty() {
        "Untitled pad".to_string()
    } else {
        t.to_string()
    }
}

fn preview(text: &str) -> String {
    let lines: Vec<&str> = text.lines().map(str::trim_end).filter(|l| !l.trim().is_empty()).take(3).collect();
    lines.join("\n").chars().take(220).collect()
}

fn info(id: &str, title: &str, changed: u64, text: &str, pinned: bool) -> PadInfo {
    PadInfo { id: id.to_string(), title: title.to_string(), changed, size: text.len() as u64, preview: preview(text), pinned, ..Default::default() }
}

// ───────────────────────── history ─────────────────────────

/// The versions kept in a pad's folder, oldest first: (when, lines, bytes, file).
fn kept_versions(dir: &Path) -> Vec<(u64, u64, u64, PathBuf)> {
    let mut v = Vec::new();
    let Ok(rd) = std::fs::read_dir(dir.join("history")) else { return v };
    for item in rd.flatten() {
        let path = item.path();
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else { continue };
        if path.extension().and_then(|e| e.to_str()) != Some("txt") {
            continue;
        }
        let Some((at, lines)) = stem.split_once('_') else { continue };
        let (Ok(at), Ok(lines)) = (at.parse::<u64>(), lines.parse::<u64>()) else { continue };
        let size = crate::sealed::own_len(&path);
        v.push((at, lines, size, path));
    }
    v.sort();
    v
}

/// Which versions go, so history doesn't grow without end. `versions`: (when, bytes), oldest first.
/// Everything of the last day stays; then the newest of each hour for a month; then the newest of each
/// day; and when all that is still more than `most` bytes, the oldest go first.
pub fn thin(versions: &[(u64, u64)], now: u64, most: u64) -> Vec<u64> {
    let mut drop = Vec::new();
    let mut keep: Vec<(u64, u64)> = Vec::new();
    for (i, (at, size)) in versions.iter().enumerate() {
        let age = now.saturating_sub(*at);
        let slot = |t: u64| if age <= DAY { None } else if age <= MONTH { Some(t / 3600) } else { Some(t / DAY + u64::MAX / 2) };
        // A later version in the same hour (or day) takes this one's place.
        let replaced = slot(*at).is_some() && versions.get(i + 1).map(|(next, _)| slot(*next) == slot(*at) && now.saturating_sub(*next) > DAY).unwrap_or(false);
        if replaced {
            drop.push(*at);
        } else {
            keep.push((*at, *size));
        }
    }
    let mut total: u64 = keep.iter().map(|(_, s)| s).sum();
    // (The newest always stays, however big.)
    for (at, size) in keep.iter().take(keep.len().saturating_sub(1)) {
        if total <= most {
            break;
        }
        drop.push(*at);
        total -= size;
    }
    drop.sort();
    drop
}

/// Keeps `text` as a version (unless the newest version is the same text), then thins the history.
fn keep_version(dir: &Path, text: &str, now: u64) -> Result<(), String> {
    let history = dir.join("history");
    let versions = kept_versions(dir);
    if let Some((_, _, size, path)) = versions.last() {
        if *size == text.len() as u64 && crate::sealed::own_text(path).map(|t| t == text).unwrap_or(false) {
            return Ok(());
        }
    }
    std::fs::create_dir_all(&history).map_err(|e| e.to_string())?;
    // (Never the same second twice: the name is what tells versions apart.)
    let at = versions.last().map(|(last, ..)| now.max(last + 1)).unwrap_or(now);
    write(&history.join(format!("{at}_{}.txt", text.lines().count())), text.as_bytes())?;
    let all = kept_versions(dir);
    let sizes: Vec<(u64, u64)> = all.iter().map(|(at, _, size, _)| (*at, *size)).collect();
    for gone in thin(&sizes, now, MOST_HISTORY) {
        if let Some((.., path)) = all.iter().find(|(at, ..)| *at == gone) {
            let _ = std::fs::remove_file(path);
        }
    }
    Ok(())
}

// ───────────────────────── the pads ─────────────────────────

impl Session {
    /// A text that is there and can't be read is never taken as empty: the pad isn't opened, so nothing
    /// typed or renamed in it writes over what it holds.
    fn load(dir: &Path) -> Result<Session, No> {
        let kept = read_kept(dir).ok_or(No::Gone)?;
        let file = dir.join("text.txt");
        let text = crate::sealed::own_text_checked(&file)
            .map_err(|e| {
                eprintln!("fileflop: {} {e}; it is left as it is and nothing is written over it", file.display());
                refused("This pad can't be read now, so it isn't opened and nothing in it was changed. The server's log says more.")
            })?
            .unwrap_or_default();
        let now = Instant::now();
        Ok(Session { dir: dir.to_path_buf(), title: kept.title, created: kept.created, changed: kept.changed, pinned: kept.pinned, text, revision: 0, epoch: crate::accounts::new_id("e"), edits: VecDeque::new(), seen: HashMap::new(), unsaved_since: None, unversioned_since: None, last_edit: now, used: now })
    }

    fn kept(&self) -> Kept {
        Kept { title: self.title.clone(), created: self.created, changed: self.changed, pinned: self.pinned }
    }

    fn opened(&self, id: &str) -> PadOpen {
        PadOpen { info: info(id, &self.title, self.changed, &self.text, self.pinned), text: self.text.clone(), revision: self.revision, epoch: self.epoch.clone() }
    }

    /// Takes an edit made on `revision`: fits it over what came since, applies it, and gives it back as
    /// everyone is told it.
    fn take(&mut self, pad: &str, page: &str, counter: u64, revision: usize, op: OperationSeq) -> Result<PadEdit, No> {
        if revision > self.revision {
            return Err(No::Behind);
        }
        let missed = self.revision - revision;
        if missed > self.edits.len() {
            return Err(No::Behind);
        }
        let mut op = op;
        for e in self.edits.iter().skip(self.edits.len() - missed) {
            op = op.transform(&e.op).map_err(|_| refused("That edit doesn't fit the pad."))?.0;
        }
        let text = op.apply(&self.text).map_err(|_| refused("That edit doesn't fit the pad."))?;
        if text.len() > MOST_TEXT {
            return Err(refused(format!("A pad holds at most {} KB of text.", MOST_TEXT / 1024)));
        }
        self.text = text;
        self.revision += 1;
        let edit = PadEdit { pad: pad.to_string(), epoch: self.epoch.clone(), revision: self.revision, page: page.to_string(), counter, op };
        self.edits.push_back(edit.clone());
        while self.edits.len() > KEPT_EDITS {
            self.edits.pop_front();
        }
        let now = Instant::now();
        self.changed = crate::model::now();
        self.last_edit = now;
        self.unsaved_since.get_or_insert(now);
        self.unversioned_since.get_or_insert(now);
        Ok(edit)
    }
}

impl Pads {
    /// Does something with a pad that is held in memory, reading it from disk first when it isn't.
    fn with<R>(&self, user: &str, pad: &str, f: impl FnOnce(&mut Session) -> R) -> Result<R, No> {
        let dir = pad_dir(user, pad)?;
        let key = (user.to_string(), pad.to_string());
        let mut open = self.open.lock().unwrap();
        if !open.contains_key(&key) {
            drop(open);
            // (Read without holding the others up; when two read at once, the first in stays.)
            let loaded = {
                let _disk = self.disk.lock().unwrap();
                Session::load(&dir)?
            };
            open = self.open.lock().unwrap();
            open.entry(key.clone()).or_insert(loaded);
        }
        let s = open.get_mut(&key).ok_or(No::Gone)?;
        s.used = Instant::now();
        Ok(f(s))
    }

    /// The person's pads: the pinned ones first, then the one changed last first.
    pub fn list(&self, user: &str) -> Vec<PadInfo> {
        let Ok(dir) = person_dir(user) else { return Vec::new() };
        let mut pads = Vec::new();
        let Ok(rd) = std::fs::read_dir(&dir) else { return pads };
        for item in rd.flatten() {
            let id = item.file_name().to_string_lossy().to_string();
            if !safe(&id) || id == "removed" {
                continue;
            }
            if let Some(p) = self.info_of(user, &id) {
                pads.push(p);
            }
        }
        sort_pads(&mut pads);
        pads
    }

    /// Whether `user` has a pad with this id (in their list, not removed).
    pub fn exists(&self, user: &str, pad: &str) -> bool {
        pad_dir(user, pad).map(|d| d.join("pad.json").is_file()).unwrap_or(false)
    }

    /// One pad as it shows in the list. What is in memory is newer than what is on disk.
    pub fn info_of(&self, user: &str, pad: &str) -> Option<PadInfo> {
        let dir = pad_dir(user, pad).ok()?;
        if let Some(p) = self.open.lock().unwrap().get(&(user.to_string(), pad.to_string())).map(|s| info(pad, &s.title, s.changed, &s.text, s.pinned)) {
            return Some(p);
        }
        let kept = read_kept(&dir)?;
        let size = crate::sealed::own_len(&dir.join("text.txt"));
        let start = read_start(&dir.join("text.txt"));
        Some(PadInfo { id: pad.to_string(), title: kept.title, changed: kept.changed, size, preview: preview(&start), pinned: kept.pinned, ..Default::default() })
    }

    pub fn create(&self, user: &str, title: &str, text: &str) -> Result<PadInfo, No> {
        if text.len() > MOST_TEXT {
            return Err(refused(format!("A pad holds at most {} KB of text.", MOST_TEXT / 1024)));
        }
        if self.list(user).len() >= MOST_PADS {
            return Err(refused(format!("You have {MOST_PADS} pads, the most there can be. Remove one first.")));
        }
        let id = crate::accounts::new_id("");
        let dir = pad_dir(user, &id)?;
        let now = crate::model::now();
        let kept = Kept { title: clean_title(title), created: now, changed: now, pinned: false };
        let _disk = self.disk.lock().unwrap();
        write_pad(&dir, &kept, text).map_err(|e| refused(format!("The pad couldn't be kept: {e}")))?;
        Ok(info(&id, &kept.title, now, text, false))
    }

    pub fn open(&self, user: &str, pad: &str) -> Result<PadOpen, No> {
        self.with(user, pad, |s| s.opened(pad))
    }

    /// Takes an edit from a page of the person `by` in the pad of `user` (its owner; the same person
    /// unless it is shared). `tell` is called with the edit as everyone hears it, before any later edit
    /// can be taken, so the news stays in order. The same edit sent twice is taken once.
    pub fn edit(&self, user: &str, by: &str, page: &str, send: &PadSend, tell: impl FnOnce(&PadEdit)) -> Result<usize, No> {
        if send.op.base_len() > MOST_TEXT || send.op.target_len() > MOST_TEXT {
            return Err(refused(format!("A pad holds at most {} KB of text.", MOST_TEXT / 1024)));
        }
        self.with(user, &send.pad, |s| {
            if send.epoch != s.epoch {
                return Err(No::Behind);
            }
            // (A page's name is its person's: someone else naming the same one is another page.)
            let page_key = format!("{by}/{page}");
            // A resend (its answer was lost) has the same counter and was made before the revision it gave;
            // the same counter on a later revision is a new edit, from a page that opened the pad again.
            if let Some((counter, revision, _)) = s.seen.get(&page_key) {
                if *counter == send.counter && send.revision < *revision {
                    return Ok(*revision);
                }
            }
            let edit = s.take(&send.pad, page, send.counter, send.revision, send.op.clone())?;
            if s.seen.len() > 64 {
                s.seen.retain(|_, (_, _, at)| at.elapsed() < Duration::from_secs(3600));
            }
            s.seen.insert(page_key, (send.counter, edit.revision, Instant::now()));
            tell(&edit);
            Ok(edit.revision)
        })?
    }

    /// What a page at `revision` missed; everything anew when that is too long ago or from before a restart.
    pub fn since(&self, user: &str, pad: &str, epoch: &str, revision: usize) -> Result<PadSince, No> {
        self.with(user, pad, |s| {
            let missed = s.revision.saturating_sub(revision);
            if epoch != s.epoch || revision > s.revision || missed > s.edits.len() {
                PadSince::Anew(s.opened(pad))
            } else {
                PadSince::Edits(s.edits.iter().skip(s.edits.len() - missed).cloned().collect())
            }
        })
    }

    pub fn rename(&self, user: &str, pad: &str, title: &str) -> Result<PadInfo, No> {
        let (dir, kept, text, i) = self.with(user, pad, |s| {
            s.title = clean_title(title);
            (s.dir.clone(), s.kept(), s.text.clone(), info(pad, &s.title, s.changed, &s.text, s.pinned))
        })?;
        let _disk = self.disk.lock().unwrap();
        write_pad(&dir, &kept, &text).map_err(|e| refused(format!("The title couldn't be kept: {e}")))?;
        Ok(i)
    }

    /// Pins a pad to the top of the list, or takes the pin away. (Not a change of the pad: its time stays.)
    pub fn pin(&self, user: &str, pad: &str, pinned: bool) -> Result<PadInfo, No> {
        let (dir, kept, text, i) = self.with(user, pad, |s| {
            s.pinned = pinned;
            (s.dir.clone(), s.kept(), s.text.clone(), info(pad, &s.title, s.changed, &s.text, s.pinned))
        })?;
        let _disk = self.disk.lock().unwrap();
        write_pad(&dir, &kept, &text).map_err(|e| refused(format!("The pin couldn't be kept: {e}")))?;
        Ok(i)
    }

    /// Takes a pad away: it leaves the list, and stays in `removed/` for a month.
    pub fn remove(&self, user: &str, pad: &str) -> Result<(), No> {
        let dir = pad_dir(user, pad)?;
        let last = self.open.lock().unwrap().remove(&(user.to_string(), pad.to_string()));
        let _disk = self.disk.lock().unwrap();
        if let Some(s) = last {
            // What was typed last goes along.
            let _ = write_pad(&dir, &s.kept(), &s.text);
        }
        if !dir.join("pad.json").is_file() {
            return Err(No::Gone);
        }
        let removed = person_dir(user)?.join("removed");
        std::fs::create_dir_all(&removed).map_err(refused)?;
        std::fs::rename(&dir, removed.join(format!("{}-{pad}", crate::model::now()))).map_err(|e| refused(format!("The pad couldn't be removed: {e}")))
    }

    /// The pads taken away in the last month, the one removed last first. `id` is the name it is kept
    /// under ("<when>-<pad id>"), `changed` when it was removed.
    pub fn removed(&self, user: &str) -> Vec<PadInfo> {
        let Ok(dir) = person_dir(user) else { return Vec::new() };
        let mut pads = Vec::new();
        let Ok(rd) = std::fs::read_dir(dir.join("removed")) else { return pads };
        for item in rd.flatten() {
            let name = item.file_name().to_string_lossy().to_string();
            let Some((when, _)) = removed_name(&name) else { continue };
            let Some(kept) = read_kept(&item.path()) else { continue };
            let size = crate::sealed::own_len(&item.path().join("text.txt"));
            let start = read_start(&item.path().join("text.txt"));
            pads.push(PadInfo { id: name, title: kept.title, changed: when, size, preview: preview(&start), pinned: kept.pinned, ..Default::default() });
        }
        pads.sort_by(|a, b| b.changed.cmp(&a.changed).then(a.id.cmp(&b.id)));
        pads
    }

    /// Puts a removed pad back in the list, with its text and history. Under its own id, or a new one
    /// when that is taken.
    pub fn bring_back(&self, user: &str, name: &str) -> Result<PadInfo, No> {
        let (_, id) = removed_name(name).ok_or(No::Gone)?;
        let from = person_dir(user)?.join("removed").join(name);
        if self.list(user).len() >= MOST_PADS {
            return Err(refused(format!("You have {MOST_PADS} pads, the most there can be. Remove one first.")));
        }
        let _disk = self.disk.lock().unwrap();
        let kept = read_kept(&from).ok_or(No::Gone)?;
        let mut id = id.to_string();
        if pad_dir(user, &id)?.exists() {
            id = crate::accounts::new_id("");
        }
        let to = pad_dir(user, &id)?;
        std::fs::rename(&from, &to).map_err(|e| refused(format!("The pad couldn't be brought back: {e}")))?;
        let text = read_start(&to.join("text.txt"));
        let size = crate::sealed::own_len(&to.join("text.txt"));
        Ok(PadInfo { id, title: kept.title, changed: kept.changed, size, preview: preview(&text), pinned: kept.pinned, ..Default::default() })
    }

    /// The text as it is now.
    pub fn text(&self, user: &str, pad: &str) -> Result<(String, String), No> {
        self.with(user, pad, |s| (s.title.clone(), s.text.clone()))
    }

    /// The kept versions, newest first.
    pub fn versions(&self, user: &str, pad: &str) -> Result<Vec<PadVersion>, No> {
        let dir = pad_dir(user, pad)?;
        if !dir.join("pad.json").is_file() {
            return Err(No::Gone);
        }
        Ok(kept_versions(&dir).into_iter().rev().map(|(at, lines, size, _)| PadVersion { id: format!("{at}_{lines}"), at, size, lines }).collect())
    }

    pub fn version_text(&self, user: &str, pad: &str, version: &str) -> Result<String, No> {
        let dir = pad_dir(user, pad)?;
        if version.is_empty() || version.len() > 40 || !version.chars().all(|c| c.is_ascii_digit() || c == '_') {
            return Err(No::Gone);
        }
        crate::sealed::own_text(&dir.join("history").join(format!("{version}.txt"))).ok_or(No::Gone)
    }

    /// Makes an earlier version the pad's text again. What the pad held is kept as a version first, so
    /// nothing is lost by going back; the change reaches open pages as an edit like any other.
    pub fn restore(&self, user: &str, pad: &str, version: &str, tell: impl FnOnce(&PadEdit)) -> Result<(), No> {
        let old = self.version_text(user, pad, version)?;
        let (dir, now_text) = self.with(user, pad, |s| (s.dir.clone(), s.text.clone()))?;
        {
            let _disk = self.disk.lock().unwrap();
            keep_version(&dir, &now_text, crate::model::now()).map_err(refused)?;
        }
        self.with(user, pad, |s| {
            let Some(op) = diff(&s.text, &old) else { return Ok(()) };
            let edit = s.take(pad, "", 0, s.revision, op)?;
            tell(&edit);
            Ok(())
        })?
    }

    /// Now and then: writes what was typed, keeps versions, and forgets pads nobody has open.
    pub fn tick(&self) {
        let now = Instant::now();
        let mut to_save: Vec<((String, String), PathBuf, Kept, String, bool)> = Vec::new();
        {
            let mut open = self.open.lock().unwrap();
            for (key, s) in open.iter_mut() {
                let quiet = now.duration_since(s.last_edit);
                let save = s.unsaved_since.map(|t| quiet >= SAVE_AFTER || now.duration_since(t) >= SAVE_AT_LEAST).unwrap_or(false);
                let version = s.unversioned_since.map(|t| quiet >= VERSION_AFTER || now.duration_since(t) >= VERSION_AT_LEAST).unwrap_or(false);
                if save || version {
                    s.unsaved_since = None;
                    if version {
                        s.unversioned_since = None;
                    }
                    to_save.push((key.clone(), s.dir.clone(), s.kept(), s.text.clone(), version));
                }
            }
            // (Only what is written and has its version leaves the memory: not what is being written now, which
            // may fail and be tried again.)
            open.retain(|k, s| s.unsaved_since.is_some() || s.unversioned_since.is_some() || now.duration_since(s.used) < FORGET_AFTER || to_save.iter().any(|(key, ..)| key == k));
        }
        if to_save.is_empty() {
            return;
        }
        let mut failed = Vec::new();
        let disk = self.disk.lock().unwrap();
        for (key, dir, kept, text, version) in to_save {
            // (A pad that was removed meanwhile has no folder any more: nothing is written.)
            if !dir.join("pad.json").is_file() {
                continue;
            }
            if let Err(e) = write_pad(&dir, &kept, &text) {
                eprintln!("fileflop: a pad couldn't be written, it is tried again: {e}");
                failed.push(key);
            }
            if version {
                if let Err(e) = keep_version(&dir, &text, crate::model::now()) {
                    eprintln!("fileflop: a pad's version couldn't be kept: {e}");
                }
            }
        }
        drop(disk);
        // (What couldn't be written is tried again at the next tick, and stays in memory until then.)
        if !failed.is_empty() {
            let mut open = self.open.lock().unwrap();
            for key in failed {
                if let Some(s) = open.get_mut(&key) {
                    s.unsaved_since.get_or_insert(now);
                }
            }
        }
    }

    /// Writes everything that is held in memory and not written yet, with a version of each.
    #[cfg(test)]
    pub fn write_all(&self) {
        self.write_all_then(|_, _| {});
    }

    /// Writes everything that is held in memory and not written yet, with a version of each, then calls
    /// `then` (how many were written, how many couldn't be) while still holding the pads: no edit is taken
    /// after what was written (the server stops in `then`, see stop.rs).
    pub fn write_all_then(&self, then: impl FnOnce(usize, usize)) {
        let mut open = self.open.lock().unwrap_or_else(|e| e.into_inner());
        let _disk = self.disk.lock().unwrap_or_else(|e| e.into_inner());
        let (mut written, mut failed) = (0, 0);
        for s in open.values_mut().filter(|s| s.unsaved_since.is_some() || s.unversioned_since.is_some()) {
            // (A pad that was removed meanwhile has no folder any more: nothing is written.)
            if !s.dir.join("pad.json").is_file() {
                continue;
            }
            match write_pad(&s.dir, &s.kept(), &s.text) {
                Ok(()) => {
                    s.unsaved_since = None;
                    written += 1;
                }
                Err(e) => {
                    eprintln!("fileflop: the pad in {} couldn't be written: {e}", s.dir.display());
                    failed += 1;
                    continue;
                }
            }
            match keep_version(&s.dir, &s.text, crate::model::now()) {
                Ok(()) => s.unversioned_since = None,
                Err(e) => eprintln!("fileflop: a version of the pad in {} couldn't be kept: {e}", s.dir.display()),
            }
        }
        then(written, failed);
    }
}

fn read_start(path: &Path) -> String {
    use std::io::Read;
    let mut bytes = Vec::new();
    if let Ok((f, _)) = crate::sealed::own_open(path) {
        let _ = f.take(1200).read_to_end(&mut bytes);
    }
    String::from_utf8_lossy(&bytes).to_string()
}

/// The parts of the name a removed pad is kept under: when it was removed, and its id. Anything else
/// (a name that would lead elsewhere) is no removed pad.
fn removed_name(name: &str) -> Option<(u64, &str)> {
    let (when, id) = name.split_once('-')?;
    if when.is_empty() || when.len() > 12 || !when.chars().all(|c| c.is_ascii_digit()) || !safe(id) || id == "removed" {
        return None;
    }
    Some((when.parse().ok()?, id))
}

/// Removed pads that were kept long enough go for good.
fn forget_removed() {
    let now = crate::model::now();
    let Ok(people) = std::fs::read_dir(store::pads_dir()) else { return };
    for person in people.flatten() {
        let Ok(rd) = std::fs::read_dir(person.path().join("removed")) else { continue };
        for item in rd.flatten() {
            let name = item.file_name().to_string_lossy().to_string();
            let when = name.split_once('-').and_then(|(t, _)| t.parse::<u64>().ok());
            if when.map(|t| now.saturating_sub(t) > REMOVED_KEPT).unwrap_or(false) {
                let _ = std::fs::remove_dir_all(item.path());
            }
        }
    }
}

/// Starts the thread that writes pads a moment after they were typed in.
/// (And the one that writes them when the server is stopped, see stop.rs.)
pub fn watch(app: std::sync::Arc<crate::http::App>) {
    crate::stop::watch(app.clone());
    std::thread::spawn(move || {
        let mut ticks = 0u64;
        loop {
            if ticks % 3600 == 0 {
                forget_removed();
            }
            ticks += 1;
            std::thread::sleep(Duration::from_secs(1));
            app.pads.tick();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use fileflop_shared::pad::PadClient;

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("fileflop-test-{}-pads-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        store::TEST_ROOT.with(|r| *r.borrow_mut() = Some(d.clone()));
        d
    }

    #[test]
    fn a_page_that_opens_a_pad_again_is_heard() {
        let root = scratch("again");
        let pads = Pads::default();
        let made = pads.create("alice01", "List", "milk\n").unwrap();
        let mut page = PadClient::new(&pads.open("alice01", &made.id).unwrap(), "one");
        page.typed("milk\neggs\n");
        let first = page.to_send().unwrap();
        assert_eq!(pads.edit("alice01", "alice01", "one", &first, |_| {}).unwrap(), 1);
        // Sent again (its answer was lost): taken once.
        assert_eq!(pads.edit("alice01", "alice01", "one", &first, |_| {}).unwrap(), 1);
        // The same page opens the pad again: its counting starts anew, and its first edit is still taken.
        let mut again = PadClient::new(&pads.open("alice01", &made.id).unwrap(), "one");
        again.typed("milk\neggs\nbread\n");
        let next = again.to_send().unwrap();
        assert_eq!(next.counter, first.counter);
        assert_eq!(pads.edit("alice01", "alice01", "one", &next, |_| {}).unwrap(), 2);
        assert_eq!(pads.text("alice01", &made.id).unwrap().1, "milk\neggs\nbread\n");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn two_pages_type_in_one_pad() {
        let root = scratch("type");
        let pads = Pads::default();
        let made = pads.create("alice01", "  Shopping\nlist ", "milk\n").unwrap();
        assert_eq!(made.title, "Shoppinglist");
        let open = pads.open("alice01", &made.id).unwrap();
        let (mut one, mut two) = (PadClient::new(&open, "one"), PadClient::new(&open, "two"));
        let told = std::cell::RefCell::new(Vec::new());
        let tell = |e: &PadEdit| told.borrow_mut().push(e.clone());

        // Both type on the same revision; the server fits the second over the first.
        one.typed("milk\neggs\n");
        two.typed("oat milk\n");
        let first = one.to_send().unwrap();
        assert_eq!(pads.edit("alice01", "alice01", "one", &first, tell).unwrap(), 1);
        assert_eq!(pads.edit("alice01", "alice01", "two", &two.to_send().unwrap(), tell).unwrap(), 2);
        // The same edit sent again (its answer was lost) is taken once.
        assert_eq!(pads.edit("alice01", "alice01", "one", &first, tell).unwrap(), 1);
        assert_eq!(told.borrow().len(), 2);
        for e in told.borrow().iter() {
            one.server(e);
            two.server(e);
        }
        assert_eq!(one.text, "oat milk\neggs\n");
        assert_eq!(two.text, one.text);
        assert_eq!(pads.text("alice01", &made.id).unwrap().1, one.text);

        // A page that fell behind gets what it missed; one from before a restart gets everything anew.
        assert!(matches!(pads.since("alice01", &made.id, &open.epoch, 1).unwrap(), PadSince::Edits(e) if e.len() == 1 && e[0].revision == 2));
        assert!(matches!(pads.since("alice01", &made.id, "another", 1).unwrap(), PadSince::Anew(o) if o.revision == 2));

        // Edits that can't be: from the future, on a wrong length, over the limit, from before a restart.
        let mut bad = first.clone();
        bad.counter = 9;
        bad.revision = 99;
        assert_eq!(pads.edit("alice01", "alice01", "one", &bad, tell), Err(No::Behind));
        bad.revision = 2;
        assert!(matches!(pads.edit("alice01", "alice01", "one", &bad, tell), Err(No::Refused(_))), "made for a text of another length");
        let mut big = OperationSeq::default();
        big.retain(one.text.chars().count() as u64);
        big.insert(&"x".repeat(MOST_TEXT));
        let too_big = PadSend { pad: made.id.clone(), epoch: open.epoch.clone(), revision: 2, counter: 10, op: big };
        assert!(matches!(pads.edit("alice01", "alice01", "one", &too_big, tell), Err(No::Refused(_))));
        bad.epoch = "old".into();
        assert_eq!(pads.edit("alice01", "alice01", "one", &bad, tell), Err(No::Behind));
        assert_eq!(told.borrow().len(), 2, "nothing of that was told to anyone");

        // Written to disk; read again by a server that starts later.
        pads.write_all();
        let later = Pads::default();
        assert_eq!(later.open("alice01", &made.id).unwrap().text, "oat milk\neggs\n");
        assert_eq!(later.list("alice01")[0].preview, "oat milk\neggs");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_pad_is_only_its_owners() {
        let root = scratch("owner");
        let pads = Pads::default();
        let made = pads.create("alice01", "Mine", "secret").unwrap();
        assert_eq!(pads.open("riley01", &made.id), Err(No::Gone));
        assert_eq!(pads.text("riley01", &made.id), Err(No::Gone));
        assert_eq!(pads.versions("riley01", &made.id), Err(No::Gone));
        assert_eq!(pads.remove("riley01", &made.id), Err(No::Gone));
        assert!(pads.list("riley01").is_empty());
        // Names that would lead elsewhere are never looked for.
        for id in ["..", "../alice01", "removed", "", "a/b", "alice01/../x"] {
            assert_eq!(pads.open("alice01", id), Err(No::Gone), "{id}");
            assert_eq!(pads.open(id, &made.id), Err(No::Gone), "{id}");
        }
        assert_eq!(pads.version_text("alice01", &made.id, "../text"), Err(No::Gone));
        // Removing takes it from the list and keeps it aside.
        pads.remove("alice01", &made.id).unwrap();
        assert!(pads.list("alice01").is_empty());
        assert_eq!(pads.open("alice01", &made.id), Err(No::Gone));
        let aside: Vec<_> = std::fs::read_dir(root.join("data/pads/alice01/removed")).unwrap().flatten().collect();
        assert_eq!(aside.len(), 1);
        assert_eq!(std::fs::read_to_string(aside[0].path().join("text.txt")).unwrap(), "secret");
        // It is in the list of removed pads, of its owner only, and comes back with its text.
        let gone = pads.removed("alice01");
        assert_eq!((gone.len(), gone[0].title.as_str(), gone[0].preview.as_str()), (1, "Mine", "secret"));
        assert!(pads.removed("riley01").is_empty());
        assert_eq!(pads.bring_back("riley01", &gone[0].id), Err(No::Gone));
        for name in ["..", "../removed", "1-..", "x-abcd", "12", "1-a/b", &format!("../{}", gone[0].id), &format!("{}/..", gone[0].id)] {
            assert_eq!(pads.bring_back("alice01", name), Err(No::Gone), "{name}");
        }
        let back = pads.bring_back("alice01", &gone[0].id).unwrap();
        assert_eq!(back.id, made.id);
        assert_eq!(pads.open("alice01", &made.id).unwrap().text, "secret");
        assert!(pads.removed("alice01").is_empty());
        assert_eq!(pads.bring_back("alice01", &gone[0].id), Err(No::Gone));
        // When its id was taken meanwhile, it comes back under a new one.
        pads.remove("alice01", &made.id).unwrap();
        let gone = pads.removed("alice01");
        std::fs::create_dir_all(root.join("data/pads/alice01").join(&made.id)).unwrap();
        let back = pads.bring_back("alice01", &gone[0].id).unwrap();
        assert_ne!(back.id, made.id);
        assert_eq!(pads.open("alice01", &back.id).unwrap().text, "secret");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_pin_is_kept_with_the_pad() {
        let root = scratch("pin");
        let pads = Pads::default();
        let old = pads.create("alice01", "Old", "a").unwrap();
        // (A second later, so "New" is the one changed last.)
        let dir = root.join("data/pads/alice01");
        let kept = |id: &str| std::fs::read_to_string(dir.join(id).join("pad.json")).unwrap();
        std::fs::write(dir.join(&old.id).join("pad.json"), kept(&old.id).replace(&format!("\"changed\": {}", old.changed), "\"changed\": 1")).unwrap();
        let new = pads.create("alice01", "New", "b").unwrap();
        let order = |pads: &Pads| pads.list("alice01").iter().map(|p| (p.title.clone(), p.pinned)).collect::<Vec<_>>();
        assert_eq!(order(&pads), [("New".to_string(), false), ("Old".to_string(), false)]);
        let pinned = pads.pin("alice01", &old.id, true).unwrap();
        assert!(pinned.pinned);
        assert_eq!(pinned.changed, 1, "pinning isn't a change of the pad");
        assert_eq!(order(&pads), [("Old".to_string(), true), ("New".to_string(), false)]);
        // Kept on disk: a server that starts later has it too, also after the text was written again.
        pads.write_all();
        let later = Pads::default();
        assert_eq!(order(&later), [("Old".to_string(), true), ("New".to_string(), false)]);
        assert!(later.open("alice01", &old.id).unwrap().info.pinned);
        // Only the owner's, only a pad that is there.
        assert_eq!(pads.pin("riley01", &old.id, false), Err(No::Gone));
        assert_eq!(pads.pin("alice01", "../alice01", true), Err(No::Gone));
        pads.pin("alice01", &old.id, false).unwrap();
        assert_eq!(order(&Pads::default())[0], ("New".to_string(), false));
        // A pad kept before there were pins still reads.
        std::fs::write(dir.join(&new.id).join("pad.json"), r#"{"title":"Before pins","created":1,"changed":2}"#).unwrap();
        assert!(Pads::default().list("alice01").iter().any(|p| p.title == "Before pins" && !p.pinned));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn versions_are_kept_and_brought_back() {
        let root = scratch("versions");
        let pads = Pads::default();
        let made = pads.create("alice01", "Notes", "one\n").unwrap();
        let open = pads.open("alice01", &made.id).unwrap();
        let mut page = PadClient::new(&open, "one");
        pads.write_all();
        assert!(pads.versions("alice01", &made.id).unwrap().is_empty(), "nothing typed, nothing kept");
        page.typed("one\ntwo\n");
        pads.edit("alice01", "alice01", "one", &page.to_send().unwrap(), |e| assert_eq!(page.clone().server(e), fileflop_shared::pad::Took::Mine)).unwrap();
        pads.write_all();
        let versions = pads.versions("alice01", &made.id).unwrap();
        assert_eq!((versions.len(), versions[0].lines), (1, 2));
        // The same text isn't kept twice.
        let dir = root.join("data/pads/alice01").join(&made.id);
        keep_version(&dir, "one\ntwo\n", crate::model::now() + 5).unwrap();
        assert_eq!(pads.versions("alice01", &made.id).unwrap().len(), 1);
        keep_version(&dir, "older text\n", crate::model::now() + 6).unwrap();
        let versions = pads.versions("alice01", &made.id).unwrap();
        assert_eq!(pads.version_text("alice01", &made.id, &versions[0].id).unwrap(), "older text\n");
        // Bringing one back: an edit like any other, and what was there is kept first.
        let mut heard = None;
        pads.restore("alice01", &made.id, &versions[0].id, |e| heard = Some(e.clone())).unwrap();
        assert_eq!(pads.text("alice01", &made.id).unwrap().1, "older text\n");
        assert_eq!(heard.unwrap().revision, 2);
        let texts: Vec<String> = pads.versions("alice01", &made.id).unwrap().iter().map(|v| pads.version_text("alice01", &made.id, &v.id).unwrap()).collect();
        assert!(texts.contains(&"one\ntwo\n".to_string()));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn history_is_thinned() {
        let now = 100 * DAY;
        let hour = 3600;
        // Three in the last day: all stay.
        assert!(thin(&[(now - 3 * hour, 10), (now - 2 * hour, 10), (now - 60, 10)], now, 1000).is_empty());
        // Three within one hour, a week ago: the newest of the hour stays.
        let base = (now - 7 * DAY) / hour * hour;
        assert_eq!(thin(&[(base + 10, 10), (base + 20, 10), (base + 30, 10), (now - 60, 10)], now, 1000), vec![base + 10, base + 20]);
        // Two hours of one day, two months ago: the newest of the day stays.
        let base = (now - 60 * DAY) / DAY * DAY;
        assert_eq!(thin(&[(base + hour, 10), (base + 5 * hour, 10), (now - 60, 10)], now, 1000), vec![base + hour]);
        // Too much altogether: the oldest go, the newest never.
        assert_eq!(thin(&[(now - 300, 600), (now - 200, 600), (now - 100, 600)], now, 1000), vec![now - 300, now - 200]);
        assert!(thin(&[(now - 100, 5000)], now, 1000).is_empty());
    }
}
