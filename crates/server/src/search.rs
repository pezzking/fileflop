//! Searching inside files: an index of the words in people's files, updated by one writer with bounded read helpers and
//! kept under the data folder (`<data>/index`, readable by Fileflop's user only).
//!
//! What is read: plain text and code, files without a known kind that look like text, PDFs (Ghostscript),
//! Word, Excel and PowerPoint files and their OpenDocument cousins (read by Fileflop itself; the old
//! `.doc`, `.xls`, `.ppt` and `.rtf` through LibreOffice first). What is never read: hidden files and
//! folders (a name starting with a dot, Fileflop's own `.fileflop` among them, so the trash too), links,
//! FTP and network mounts, and Fileflop's own folders.
//!
//! The index answers only "which files hold these words"; it never decides who may see them. A search
//! is for one place of the asking person (`api::place`, the same check as listing), and each file found
//! is looked up again in that place (`Place::find`) and read again before it is shown, so a file that
//! moved, changed or went away is never shown from what the index remembers.
//!
//! The index follows changes: every change Fileflop makes is told to the hub (`live.rs`), which hands
//! the folders on here; folders open in a page are watched for other programs' changes; and every
//! `FULL_EVERY` all folders are looked through again (only files whose size or date changed are read).
//!
//! On disk: `files.json` (which files were read, their size and date, how it went) and `text/<n>.txt`
//! (the text read from PDFs and office files, so they needn't be read again at the next start). The
//! words themselves are kept in memory and made again from these at the start. Nothing of it is logged.

use crate::accounts::{MountKind, User};
use crate::http::{json, problem, respond, Answer, App};
use crate::model::{self, Kind, OWN_DIR};
use crate::thumbs::{self, Helpers, Ran};
use fileflop_shared::search::{InsideAnswer, InsideHit, PadAnswer, PadHit, SearchInfo};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// At most this much text of one file is read (bytes).
pub const TEXT_MOST: usize = 5_000_000;
/// PDFs and office files bigger than this aren't read.
pub const SOURCE_MOST: u64 = 200_000_000;
/// A helper program reading one file is stopped after this long.
pub const HELPER_TIME: Duration = Duration::from_secs(60);
/// The most text the whole index takes (bytes).
pub const MOST_TEXT: u64 = 500_000_000;
/// A look through all folders stops after this many files and folders.
const WALK_MOST: usize = 2_000_000;
/// All folders are looked through again this often.
const FULL_EVERY: Duration = Duration::from_secs(600);
/// Changes told within this long after the first are looked at together: an upload of a folder tells of
/// thousands of files, one by one, and each look ends by writing the index.
const GATHER: Duration = Duration::from_secs(1);
/// At most this many different words of one file are kept.
const WORDS_PER_FILE: usize = 100_000;
/// Words shorter than this aren't kept or looked for; longer ones are kept up to `WORD_MOST` letters.
const WORD_LEAST: usize = 2;
const WORD_MOST: usize = 40;
/// A search word stands for at most this many kept words that start with it.
const TERMS_PER_WORD: usize = 20_000;
/// An answer shows at most this many files, looks at no more than `CHECK_MOST` and takes no longer
/// than `ANSWER_TIME`.
const HITS_MOST: usize = 200;
const CHECK_MOST: usize = 1000;
const ANSWER_TIME: Duration = Duration::from_secs(3);
/// A shown line is cut to about this many letters.
const LINE_MOST: usize = 160;

// ───────────────────────── what is kept ─────────────────────────

/// How reading a file went.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
enum How {
    Read,
    /// Longer than `TEXT_MOST`: only the start was read.
    Cut,
    /// Not text after all (a file of no known kind that holds other things).
    NotText,
    /// The helper program or the reader failed.
    Failed,
    /// The helper program took longer than `HELPER_TIME`.
    TooLong,
    /// Bigger than `SOURCE_MOST`.
    TooBig,
    /// The index was full.
    Full,
}

impl How {
    fn searched(self) -> bool {
        matches!(self, How::Read | How::Cut)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Doc {
    /// The real path, links resolved (folders are walked without following links).
    path: PathBuf,
    size: u64,
    /// Nanoseconds since 1970.
    modified: u64,
    /// The file's device and inode, to know a moved file again without reading it (0: not known).
    #[serde(default)]
    dev: u64,
    #[serde(default)]
    ino: u64,
    how: How,
    /// The number of its text in `text/` (PDFs and office files); None: read from the file itself.
    #[serde(default)]
    stored: Option<u64>,
    /// How much text was read.
    #[serde(default)]
    bytes: u64,
}

/// `files.json`
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Table {
    next: u64,
    docs: Vec<Doc>,
    roots: BTreeMap<PathBuf, PathBuf>,
}

#[derive(Default)]
struct Index {
    /// By number; None: no longer there (its number is given out again only when the index is packed).
    docs: Vec<Option<Doc>>,
    live: usize,
    by_path: BTreeMap<PathBuf, u32>,
    /// Each word, and the numbers of the files holding it (rising).
    terms: BTreeMap<Box<str>, u32>,
    postings: Vec<Vec<u32>>,
    text_bytes: u64,
    next_stored: u64,
    /// Read from `files.json` at the start: files read before, taken over by the first look through all
    /// folders when they are still the same, without running a helper program again.
    before: BTreeMap<PathBuf, Doc>,
    /// Configured roots and their last real paths, including roots reached through a link.
    roots: BTreeMap<PathBuf, PathBuf>,
    loaded: bool,
    /// Every folder has been looked through once.
    ready: bool,
    /// The last look through all folders stopped at `WALK_MOST`.
    walk_cut: bool,
    unreadable: bool,
    changed: bool,
}

impl Index {
    fn add(&mut self, doc: Doc, words: &HashSet<Box<str>>) -> Vec<u64> {
        let mut old_text = Vec::new();
        if let Some(old) = self.by_path.get(&doc.path).copied() {
            old_text.extend(self.kill(old).and_then(|d| d.stored));
        }
        let id = self.docs.len() as u32;
        for w in words {
            let t = match self.terms.get(w) {
                Some(t) => *t,
                None => {
                    let t = self.postings.len() as u32;
                    self.postings.push(Vec::new());
                    self.terms.insert(w.clone(), t);
                    t
                }
            };
            self.postings[t as usize].push(id);
        }
        if doc.how.searched() {
            self.text_bytes += doc.bytes;
        }
        self.by_path.insert(doc.path.clone(), id);
        self.docs.push(Some(doc));
        self.live += 1;
        self.changed = true;
        old_text
    }

    fn kill(&mut self, id: u32) -> Option<Doc> {
        let doc = self.docs.get_mut(id as usize)?.take()?;
        self.live -= 1;
        if doc.how.searched() {
            self.text_bytes = self.text_bytes.saturating_sub(doc.bytes);
        }
        if self.by_path.get(&doc.path) == Some(&id) {
            self.by_path.remove(&doc.path);
        }
        self.changed = true;
        Some(doc)
    }

    fn rename(&mut self, id: u32, to: PathBuf) {
        let Some(Some(doc)) = self.docs.get_mut(id as usize) else { return };
        if self.by_path.get(&doc.path) == Some(&id) {
            self.by_path.remove(&doc.path);
        }
        doc.path = to.clone();
        self.by_path.insert(to, id);
        self.changed = true;
    }

    /// The files known below a folder (the folder itself sorts first; what is inside follows it).
    fn under(&self, dir: &Path) -> Vec<(PathBuf, u32)> {
        self.by_path.range(dir.to_path_buf()..).take_while(|(p, _)| p.starts_with(dir)).map(|(p, id)| (p.clone(), *id)).collect()
    }

    /// The files holding every one of the words (each word: any kept word starting with it).
    fn matching(&self, words: &[String]) -> Vec<u32> {
        let mut found: Option<HashSet<u32>> = None;
        for w in words {
            let mut these = HashSet::new();
            let from = std::ops::Bound::Included(w.as_str());
            for (_, t) in self.terms.range::<str, _>((from, std::ops::Bound::Unbounded)).take_while(|(k, _)| k.starts_with(w.as_str())).take(TERMS_PER_WORD) {
                these.extend(self.postings[*t as usize].iter().copied());
            }
            found = Some(match found {
                None => these,
                Some(f) => f.intersection(&these).copied().collect(),
            });
        }
        let mut v: Vec<u32> = found.unwrap_or_default().into_iter().filter(|id| self.docs.get(*id as usize).map(|d| d.is_some()).unwrap_or(false)).collect();
        v.sort_unstable();
        v
    }

    /// Gives the files new numbers without the gaps, and drops words no file holds any more.
    fn pack(&mut self) {
        let mut new_id = vec![u32::MAX; self.docs.len()];
        let mut docs = Vec::with_capacity(self.live);
        for (i, d) in std::mem::take(&mut self.docs).into_iter().enumerate() {
            if let Some(d) = d {
                new_id[i] = docs.len() as u32;
                docs.push(Some(d));
            }
        }
        let mut terms = BTreeMap::new();
        let mut postings = Vec::new();
        let old_postings = std::mem::take(&mut self.postings);
        for (word, t) in std::mem::take(&mut self.terms) {
            let p: Vec<u32> = old_postings[t as usize].iter().filter_map(|id| Some(new_id[*id as usize]).filter(|n| *n != u32::MAX)).collect();
            if !p.is_empty() {
                terms.insert(word, postings.len() as u32);
                postings.push(p);
            }
        }
        self.by_path = docs.iter().enumerate().filter_map(|(i, d)| d.as_ref().map(|d| (d.path.clone(), i as u32))).collect();
        self.docs = docs;
        self.terms = terms;
        self.postings = postings;
    }
}

// ───────────────────────── the work to do ─────────────────────────

#[derive(Default)]
pub struct Queue {
    /// Real folders where something changed: looked through again, with everything inside.
    dirs: BTreeSet<PathBuf>,
    /// Every folder.
    all: bool,
    /// Forget everything and read every file again.
    again: bool,
}

/// What the index thread is asked to do; the hub adds to it.
#[derive(Default)]
pub struct Jobs {
    queue: Mutex<Queue>,
    bell: Condvar,
}

impl Jobs {
    pub fn folders<'a>(&self, dirs: impl IntoIterator<Item = &'a PathBuf>) {
        let mut q = self.queue.lock().unwrap();
        q.dirs.extend(dirs.into_iter().cloned());
        self.bell.notify_one();
    }

    pub fn everything(&self) {
        self.queue.lock().unwrap().all = true;
        self.bell.notify_one();
    }

    fn again(&self) {
        let mut q = self.queue.lock().unwrap();
        q.again = true;
        q.all = true;
        self.bell.notify_one();
    }

    #[cfg(test)]
    fn take(&self) -> Queue {
        std::mem::take(&mut *self.queue.lock().unwrap())
    }

    /// Waits for work as `wait` does; when it is only some folders, what else is told within `gather` is added.
    fn wait_gathered(&self, most: Duration, gather: Duration) -> Queue {
        let mut q = self.wait(most);
        if !q.dirs.is_empty() && !q.all && !q.again && !gather.is_zero() {
            std::thread::sleep(gather);
            let more = std::mem::take(&mut *self.queue.lock().unwrap());
            q.dirs.extend(more.dirs);
            q.all |= more.all;
            q.again |= more.again;
        }
        q
    }

    /// An empty queue on timeout lets the index thread save without walking the disk.
    fn wait(&self, most: Duration) -> Queue {
        let start = Instant::now();
        let mut q = self.queue.lock().unwrap();
        while q.dirs.is_empty() && !q.all && !q.again {
            let left = most.saturating_sub(start.elapsed());
            if left.is_zero() {
                break;
            }
            q = self.bell.wait_timeout(q, left).unwrap().0;
        }
        std::mem::take(&mut *q)
    }
}

/// The index of the server, in `App`.
#[derive(Default)]
pub struct Search {
    index: Mutex<Index>,
    pub jobs: Arc<Jobs>,
    /// `<data>/index`; None: nothing is kept (an `App` of a test that doesn't search).
    dir: Option<PathBuf>,
    /// Fileflop's own folders, never read.
    skip: Vec<PathBuf>,
    /// The index thread is reading files now.
    busy: Mutex<bool>,
    /// Search by meaning (meaning.rs): kept beside the index, in `index/meaning`.
    pub meaning: crate::meaning::Meaning,
}

impl Search {
    /// The index kept in `data` (the data folder). Fixed when the server starts: the index thread
    /// doesn't ask `store` again.
    pub fn new(data: &Path) -> Search {
        let data = data.canonicalize().unwrap_or_else(|_| data.to_path_buf());
        let skip = ["config", "pads", "cache", "work", "log", "index", "editors"].iter().map(|n| data.join(n)).collect();
        Search { dir: Some(data.join("index")), skip, meaning: crate::meaning::Meaning::new(data.join("index").join("meaning")), ..Search::default() }
    }

    /// Whether the index leaves this path alone (Fileflop's own folders).
    #[cfg(test)]
    pub(crate) fn skips(&self, path: &Path) -> bool {
        self.skip.iter().any(|s| path.starts_with(s))
    }

    fn text_path(&self, n: u64) -> Option<PathBuf> {
        Some(self.dir.as_ref()?.join("text").join(format!("{n}.txt")))
    }

    /// Forgets everything, on disk too. (`again`: it is made again at once, and what search by meaning keeps
    /// of files that stayed the same is left there.)
    fn forget(&self, again: bool) {
        let mut ix = self.index.lock().unwrap();
        // (The numbers of kept texts go on rising: an answer being made now never reads another file's text
        // under an old number.)
        *ix = Index { loaded: true, next_stored: ix.next_stored, ..Index::default() };
        if let Some(d) = &self.dir {
            if again {
                let _ = std::fs::remove_dir_all(d.join("text"));
                let _ = std::fs::remove_file(d.join("files.json"));
            } else {
                let _ = std::fs::remove_dir_all(d);
            }
        }
    }
}

mod persistence;

/// A folder only Fileflop's user may open.
pub(crate) fn make_private_dir(d: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(d)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(d, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

/// Writes a file only Fileflop's user may read, by way of a new file put in its place.
pub(crate) fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    // (Sealed when the server has a key. The index can always be made again, so what is there is written
    // over, whatever it is: `own_bytes` is asked about a path where nothing is.)
    let bytes = &crate::sealed::own_bytes(&path.with_extension("new"), bytes).map_err(std::io::Error::other)?;
    let tmp = path.with_extension("new");
    {
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut f = options.open(&tmp)?;
        std::io::Write::write_all(&mut f, bytes)?;
    }
    std::fs::rename(&tmp, path)
}

// Wait for a quiet spell, but keep writing checkpoints during continuous uploads.
const SAVE_QUIET: Duration = Duration::from_secs(3);
const SAVE_MAX: Duration = Duration::from_secs(30);

#[derive(Default)]
struct Checkpoint {
    first: Option<Instant>,
    due: Option<Instant>,
}

impl Checkpoint {
    fn changed(&mut self, now: Instant) {
        let first = *self.first.get_or_insert(now);
        self.due = Some((now + SAVE_QUIET).min(first + SAVE_MAX));
    }
}

/// Starts the index thread, and has the hub tell it of changes.
pub fn start(app: Arc<App>) {
    let _ = app.hub.search.set(app.search.jobs.clone());
    app.search.jobs.everything();
    std::thread::spawn(move || {
        let mut full = Instant::now() + FULL_EVERY;
        let mut save = Checkpoint::default();
        loop {
            let wake = save.due.unwrap_or(full).min(full);
            let mut q = app.search.jobs.wait_gathered(wake.saturating_duration_since(Instant::now()), GATHER);
            q.all |= Instant::now() >= full;
            let all = q.all;
            if all || q.again || !q.dirs.is_empty() {
                work(&app, q);
                if all {
                    full = Instant::now() + FULL_EVERY;
                }
                if app.search.index.lock().unwrap().changed {
                    save.changed(Instant::now());
                }
            }
            if save.due.is_some_and(|due| Instant::now() >= due) {
                save = Checkpoint::default();
                if on(&app) {
                    app.search.save();
                    if app.search.index.lock().unwrap().changed {
                        save.due = Some(Instant::now() + SAVE_MAX);
                    }
                }
            }
        }
    });
}

/// Does what was asked until now, in this thread (for tests: without the index thread).
#[cfg(test)]
pub fn catch_up(app: &App) {
    let q = app.search.jobs.take();
    work(app, q);
    if on(app) {
        app.search.save();
    }
}

pub(crate) fn on(app: &App) -> bool {
    app.settings.lock().unwrap().search
}

fn work(app: &App, mut q: Queue) {
    let s = &app.search;
    if s.dir.is_none() {
        return;
    }
    if !on(app) {
        let had = { s.index.lock().unwrap().live > 0 } || s.dir.as_ref().map(|d| d.exists()).unwrap_or(false);
        if had {
            s.forget(false);
            s.meaning.changed();
        }
        return;
    }
    if q.again {
        s.forget(true);
    }
    let first = !s.index.lock().unwrap().loaded;
    s.load();
    if first || !s.index.lock().unwrap().ready {
        q.all = true;
    }
    *s.busy.lock().unwrap() = true;
    let _timer = crate::performance::SCAN.time();
    let mut failed = HashSet::new();
    let roots = roots_of(app, &s.skip, &mut failed);
    let tops: Vec<PathBuf> = if q.all { roots.clone() } else { q.dirs.iter().filter(|d| within(d, &roots)).cloned().collect() };
    let complete = sync(app, &tops, &roots, q.all, &mut failed);
    if !complete || !failed.is_empty() {
        crate::performance::INCOMPLETE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }
    if q.all && on(app) {
        let gone: Vec<u64> = {
            let mut ix = s.index.lock().unwrap();
            ix.ready = true;
            let mut gone = Vec::new();
            if complete {
                let old = ix.before.len();
                ix.before.retain(|path, doc| {
                    if unavailable(path, &failed) {
                        return true;
                    }
                    gone.extend(doc.stored);
                    false
                });
                ix.changed |= ix.before.len() != old;
            }
            gone
        };
        for n in gone {
            if let Some(p) = s.text_path(n) {
                let _ = std::fs::remove_file(p);
            }
        }
        sweep_text(s);
    }
    {
        let mut ix = s.index.lock().unwrap();
        let dead = ix.docs.len() - ix.live;
        if dead > 1000 && dead > ix.live {
            ix.pack();
        }
    }
    *s.busy.lock().unwrap() = false;
    s.meaning.files_read();
}

/// A file whose text is in the index, for search by meaning.
pub(crate) struct Known {
    pub path: PathBuf,
    pub size: u64,
    pub modified: u64,
}

/// Every file whose text is in the index, and whether all have been looked at since the start.
pub(crate) fn known(app: &App) -> (Vec<Known>, bool) {
    let ix = app.search.index.lock().unwrap();
    (ix.docs.iter().flatten().filter(|d| d.how.searched()).map(|d| Known { path: d.path.clone(), size: d.size, modified: d.modified }).collect(), ix.ready)
}

/// The text of a file of the index, when the file is still as it was read.
pub(crate) fn known_text(app: &App, path: &Path) -> Option<String> {
    let d = {
        let ix = app.search.index.lock().unwrap();
        ix.by_path.get(path).and_then(|id| ix.docs[*id as usize].clone())
    }?;
    text_now(app, &d)
}

/// The same for a person: the file is looked up again in their place, as listing does (links resolved, inside
/// it, not hidden). None: not to be shown. The second: its lines aren't those of the file (a PDF, an office file).
pub(crate) fn seen_text(app: &App, p: &crate::api::Place, path: &Path) -> Option<(String, bool)> {
    let d = {
        let ix = app.search.index.lock().unwrap();
        ix.by_path.get(path).and_then(|id| ix.docs[*id as usize].clone())
    }?;
    Some((seen_now(app, p, &d)?, d.stored.is_some()))
}

fn seen_now(app: &App, p: &crate::api::Place, d: &Doc) -> Option<String> {
    let rel = d.path.strip_prefix(&p.folder).ok()?;
    if hidden_in(rel) || rel.components().any(|c| c.as_os_str() == OWN_DIR) {
        return None;
    }
    let real = p.find(&format!("/{}", rel.to_string_lossy())).ok()?;
    if real != d.path {
        return None;
    }
    text_now(app, d)
}

fn text_now(app: &App, d: &Doc) -> Option<String> {
    let s = &app.search;
    let md = std::fs::symlink_metadata(&d.path).ok()?;
    if !md.is_file() {
        return None;
    }
    if md.len() != d.size || nanos(&md) != d.modified {
        // Changed since it was read: read again soon; not shown from what the index remembers.
        if let Some(dir) = d.path.parent() {
            s.jobs.folders([&dir.to_path_buf()]);
        }
        return None;
    }
    match d.stored {
        Some(n) => s.text_path(n).and_then(|t| kept_text(&t)),
        None => read_text(&d.path).ok().map(|t| cut_text(t).0),
    }
}

/// Removes texts in `text/` that no file of the index has.
fn sweep_text(s: &Search) {
    let Some(d) = &s.dir else { return };
    let kept: HashSet<u64> = {
        let ix = s.index.lock().unwrap();
        ix.docs.iter().flatten().chain(ix.before.values()).filter_map(|d| d.stored).collect()
    };
    let Ok(rd) = std::fs::read_dir(d.join("text")) else { return };
    for item in rd.flatten() {
        let n = item.path().file_stem().and_then(|s| s.to_str()).and_then(|s| s.parse::<u64>().ok());
        if n.map(|n| !kept.contains(&n)).unwrap_or(true) {
            let _ = std::fs::remove_file(item.path());
        }
    }
}

/// The folders whose files are read: every person's home, the shared sections, and mounts of folders of
/// this computer. Not FTP or network mounts, nor Fileflop's own folders.
fn roots_of(app: &App, skip: &[PathBuf], failed: &mut HashSet<PathBuf>) -> Vec<PathBuf> {
    let folders: Vec<(PathBuf, bool)> = {
        let a = app.accounts.lock().unwrap();
        a.users.iter().map(|u| (u.home.clone(), true))
            .chain(a.sections.iter().map(|s| (s.folder.clone(), false)))
            .chain(a.mounts.iter().filter(|m| m.kind == MountKind::Folder).map(|m| (m.folder.clone(), false))).collect()
    };
    let mut resolved = BTreeMap::new();
    let mut missing = Vec::new();
    for (folder, home) in folders {
        match folder.canonicalize() {
            Ok(path) if path.is_dir() => {
                if !skip.iter().any(|s| path.starts_with(s)) {
                    resolved.insert(folder, path);
                }
            }
            result => {
                // A home may not have been created yet. Older snapshots have no root mapping.
                let new_home = home && result.is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound);
                let fallback = folder.parent().and_then(|p| p.canonicalize().ok())
                    .zip(folder.file_name()).map(|(parent, name)| parent.join(name)).unwrap_or_else(|| folder.clone());
                missing.push((folder, fallback, new_home));
            }
        }
    }
    let mut roots: Vec<PathBuf> = resolved.values().cloned().collect();
    {
        let mut ix = app.search.index.lock().unwrap();
        for (folder, fallback, new_home) in missing {
            if let Some(real) = ix.roots.get(&folder) {
                failed.insert(real.clone());
                resolved.insert(folder, real.clone());
            } else if !new_home || ix.by_path.range(fallback.clone()..).next().is_some_and(|(p, _)| p.starts_with(&fallback))
                || ix.before.range(fallback.clone()..).next().is_some_and(|(p, _)| p.starts_with(&fallback)) {
                failed.insert(fallback);
            }
        }
        if ix.roots != resolved {
            ix.roots = resolved;
            ix.changed = true;
        }
    }
    roots.sort();
    roots.dedup();
    roots
}

/// Whether a folder lies in one of the roots, and nowhere hidden in it.
fn within(dir: &Path, roots: &[PathBuf]) -> bool {
    roots.iter().any(|r| dir.strip_prefix(r).map(|rel| !hidden_in(rel)).unwrap_or(false))
}

fn hidden_in(rel: &Path) -> bool {
    rel.components().any(|c| c.as_os_str().to_string_lossy().starts_with('.'))
}

/// How a file's text is read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reader {
    Plain,
    /// No known kind: read when it looks like text.
    Maybe,
    Pdf,
    /// Word, Excel and PowerPoint files and the OpenDocument ones: zip files of XML.
    Zipped,
    /// The old office files: LibreOffice makes them into the zipped kind first.
    Old,
}

/// By the table of endings (`fileflop_shared::endings`), which the search notes read too.
fn reader_of(name: &str) -> Option<Reader> {
    use fileflop_shared::endings::Words;
    match fileflop_shared::endings::of(name).words {
        Words::Plain => Some(Reader::Plain),
        Words::IfText => Some(Reader::Maybe),
        Words::Pdf => Some(Reader::Pdf),
        Words::Zipped => Some(Reader::Zipped),
        Words::Old => Some(Reader::Old),
        Words::None => None,
    }
}

/// A file found when looking through folders.
struct Seen {
    path: PathBuf,
    size: u64,
    modified: u64,
    dev: u64,
    ino: u64,
    reader: Reader,
}

fn nanos(md: &std::fs::Metadata) -> u64 {
    md.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_nanos() as u64).unwrap_or(0)
}

#[cfg(unix)]
fn inode(md: &std::fs::Metadata) -> (u64, u64) {
    use std::os::unix::fs::MetadataExt;
    (md.dev(), md.ino())
}

#[cfg(not(unix))]
fn inode(_md: &std::fs::Metadata) -> (u64, u64) {
    (0, 0)
}

/// The files below `top` that may hold text: no hidden names, no links followed, only plain files.
/// False when it stopped at `most` or search was switched off.
fn walk(app: &App, top: &Path, skip: &[PathBuf], out: &mut Vec<Seen>, count: &mut usize, most: usize, failed: &mut HashSet<PathBuf>) -> bool {
    let mut stack = vec![top.to_path_buf()];
    while let Some(dir) = stack.pop() {
        if skip.iter().any(|s| dir.starts_with(s)) || ["/proc", "/sys", "/dev"].iter().any(|s| dir == Path::new(s)) {
            continue;
        }
        let Ok(rd) = std::fs::read_dir(&dir) else {
            failed.insert(dir);
            continue;
        };
        let mut rd = rd.peekable();
        while rd.peek().is_some() {
            if !on(app) {
                return false;
            }
            // Bound temporary memory even when a single directory fills the entire walk cap.
            let mut candidates = Vec::new();
            for item in rd.by_ref().take(256) {
                let Ok(item) = item else {
                    failed.insert(dir.clone());
                    continue;
                };
                *count += 1;
                if *count > most {
                    break;
                }
                let name = item.file_name();
                let name = name.to_string_lossy();
                if name.starts_with('.') || model::is_own(&name) {
                    continue;
                }
                let path = item.path();
                // Directory entries often already carry the type. Avoid a stat for directories,
                // links and files whose contents search never reads.
                match item.file_type() {
                    Ok(kind) if kind.is_dir() => {
                        stack.push(path);
                        continue;
                    }
                    Ok(kind) if !kind.is_file() => continue,
                    Err(_) => {
                        failed.insert(path);
                        continue;
                    }
                    _ => {}
                }
                if model::is_sealed_name(&path) && !crate::sealed::own_can_seal() {
                    continue;
                }
                if let Some(reader) = reader_of(&model::shown_name(&path)) {
                    candidates.push((path, reader));
                }
            }
            let parallel = candidates.len() >= 64 && !app.hub.listings.busy();
            let metadata = crate::listing::parallel(&candidates, parallel, |chunk| {
                chunk.iter().map(|(path, _)| path.symlink_metadata()).collect()
            });
            for ((path, reader), result) in candidates.into_iter().zip(metadata) {
                let Ok(md) = result else {
                    failed.insert(path);
                    continue;
                };
                if md.is_file() && md.len() > 0 {
                    let (dev, ino) = inode(&md);
                    out.push(Seen { path, size: md.len(), modified: nanos(&md), dev, ino, reader });
                }
            }
            if *count > most {
                return false;
            }
        }
    }
    true
}

fn unavailable(path: &Path, failed: &HashSet<PathBuf>) -> bool {
    !failed.is_empty() && path.ancestors().any(|p| failed.contains(p))
}

/// Looks through the folders `tops` (all of them when `all`: then files no longer in any root go), takes
/// note of what went or moved, and reads what is new or changed.
fn sync(app: &App, tops: &[PathBuf], roots: &[PathBuf], all: bool, failed: &mut HashSet<PathBuf>) -> bool {
    let s = &app.search;
    // A folder inside another one that is looked through anyway is left out.
    let mut tops: Vec<PathBuf> = tops.to_vec();
    tops.sort();
    // Paths sort by component, so descendants immediately follow the parent. Keep the
    // last retained ancestor instead of comparing every pair in a large upload.
    tops.dedup_by(|next, previous| next.starts_with(previous));
    let mut seen = Vec::new();
    let mut count = 0;
    let mut complete = true;
    {
        let _timer = crate::performance::WALK.time();
        for t in &tops {
            if !walk(app, t, &s.skip, &mut seen, &mut count, WALK_MOST, failed) {
                complete = false;
                break;
            }
        }
    }
    if !on(app) {
        return false;
    }
    let mut read: Vec<(Seen, Option<Doc>)> = Vec::new();
    let mut drop_text = Vec::new();
    {
        let mut ix = s.index.lock().unwrap();
        if all {
            ix.walk_cut = !complete;
            ix.unreadable = !failed.is_empty();
        } else if !failed.is_empty() {
            ix.unreadable = true;
        }
        let mut known: Vec<(PathBuf, u32)> = tops.iter().flat_map(|t| ix.under(t)).collect();
        if all {
            known.extend(ix.by_path.iter().filter(|(p, _)| !roots.iter().any(|r| p.starts_with(r))).map(|(p, id)| (p.clone(), *id)));
        }
        let here: HashSet<&Path> = seen.iter().map(|f| f.path.as_path()).collect();
        // Files no longer where they were: perhaps moved (the same inode, size and date somewhere else).
        let mut moved: HashMap<(u64, u64), u32> = HashMap::new();
        let mut gone = Vec::new();
        if complete {
            for (p, id) in &known {
                if !here.contains(p.as_path()) && !unavailable(p, failed) {
                    match ix.docs[*id as usize].as_ref() {
                        Some(d) if d.ino != 0 => {
                            moved.insert((d.dev, d.ino), *id);
                        }
                        _ => gone.push(*id),
                    }
                }
            }
        }
        for f in seen {
            if let Some(id) = ix.by_path.get(&f.path).copied() {
                // (One left out because the index was full is read again only when it fits now.)
                let same = ix.docs[id as usize].as_ref().map(|d| d.size == f.size && d.modified == f.modified && !(d.how == How::Full && ix.text_bytes + d.bytes <= MOST_TEXT)).unwrap_or(false);
                if !same {
                    read.push((f, None));
                }
                continue;
            }
            if f.ino != 0 {
                if let Some(id) = moved.get(&(f.dev, f.ino)).copied() {
                    if ix.docs[id as usize].as_ref().map(|d| d.size == f.size && d.modified == f.modified).unwrap_or(false) {
                        moved.remove(&(f.dev, f.ino));
                        ix.rename(id, f.path);
                        continue;
                    }
                }
            }
            let before = ix.before.remove(&f.path).filter(|d| d.size == f.size && d.modified == f.modified && d.how != How::Full);
            read.push((f, before));
        }
        for id in gone.into_iter().chain(moved.into_values()) {
            if let Some(d) = ix.kill(id) {
                drop_text.extend(d.stored);
            }
        }
    }
    for n in drop_text {
        if let Some(p) = s.text_path(n) {
            let _ = std::fs::remove_file(p);
        }
    }
    let helpers = app.helpers();
    let _timer = crate::performance::CONTENT.time();
    let mut read = read.into_iter();
    while read.len() > 0 {
        if !on(app) {
            return false;
        }
        let batch: Vec<_> = read.by_ref().take(64).collect();
        // Only small plain files are prefetched. Keep conversion, decryption, quota decisions
        // and index writes on the owner thread. Reconsider interactive demand every batch.
        let parallel = !app.hub.listings.busy() && batch.iter().filter(|(f, old)| prefetchable(f, old.as_ref())).take(8).count() == 8;
        let texts = if parallel {
            crate::listing::parallel(&batch, true, |chunk| {
                chunk.iter().map(|(f, old)| prefetch(f, old.as_ref())).collect()
            })
        } else {
            std::iter::repeat_with(|| None).take(batch.len()).collect()
        };
        for ((f, before), text) in batch.into_iter().zip(texts) {
            if !on(app) {
                return false;
            }
            if let Some((doc, text)) = take_in(s, f, before, &helpers, text) {
                insert_document(s, doc, text);
            }
        }
    }
    complete
}

const PREFETCH_MAX: u64 = 64 * 1024;

fn prefetchable(f: &Seen, old: Option<&Doc>) -> bool {
    f.size <= PREFETCH_MAX && f.reader == Reader::Plain && !model::is_sealed_name(&f.path)
        && old.is_none_or(|d| d.how.searched() && d.stored.is_none())
}

fn prefetch(f: &Seen, old: Option<&Doc>) -> Option<Vec<u8>> {
    if !prefetchable(f, old) {
        return None;
    }
    // A file can grow since the walk. Limit each read independently and fall back to
    // the regular reader if its size changed. No partial result is admitted.
    let mut bytes = Vec::with_capacity(f.size as usize + 1);
    open_text(&f.path).ok()?.take(f.size + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 == f.size).then_some(bytes)
}

fn insert_document(s: &Search, mut doc: Doc, text: Option<String>) {
    let mut words = HashSet::new();
    if let Some(t) = &text {
        words_of(t, |w| {
            if words.len() < WORDS_PER_FILE {
                words.insert(w.into());
            }
        });
    }
    let mut ix = s.index.lock().unwrap();
    if doc.how.searched() && ix.text_bytes + doc.bytes > MOST_TEXT {
        doc.how = How::Full;
        words.clear();
        if let Some(n) = doc.stored.take() {
            if let Some(p) = s.text_path(n) {
                let _ = std::fs::remove_file(p);
            }
        }
    }
    let old = ix.add(doc, &words);
    drop(ix);
    for n in old {
        if let Some(p) = s.text_path(n) {
            let _ = std::fs::remove_file(p);
        }
    }
}

/// Reads a file's text (or takes what was read before the server started): the note to keep, and the
/// text. None: nothing to keep (its helper program isn't there; it may be later).
fn take_in(s: &Search, f: Seen, before: Option<Doc>, helpers: &Helpers, prefetched: Option<Vec<u8>>) -> Option<(Doc, Option<String>)> {
    if let Some(b) = before {
        match (b.how.searched(), b.stored) {
            (true, Some(n)) => {
                if let Some(text) = s.text_path(n).and_then(|p| kept_text(&p)) {
                    return Some((b, Some(text)));
                }
            }
            // (Found not to be text when its ending had no reader of its own: read again now it has one, as
            // .potx, .dotx, .xlsb and .fodt got with the table of endings.)
            (false, _) if !(b.how == How::NotText && f.reader != Reader::Maybe) => return Some((b, None)),
            _ => {}
        }
    }
    let mut doc = Doc { path: f.path.clone(), size: f.size, modified: f.modified, dev: f.dev, ino: f.ino, how: How::Read, stored: None, bytes: 0 };
    let result = match prefetched {
        Some(bytes) => Ok(Some(String::from_utf8_lossy(&bytes).into_owned())),
        None => read_words(&f.path, f.reader, f.size, helpers),
    };
    let text = match result {
        Ok(None) => return None,
        Ok(Some(t)) => t,
        Err(how) => {
            doc.how = how;
            return Some((doc, None));
        }
    };
    let (text, cut) = cut_text(text);
    doc.how = if cut { How::Cut } else { How::Read };
    doc.bytes = text.len() as u64;
    if matches!(f.reader, Reader::Pdf | Reader::Zipped | Reader::Old) {
        let n = {
            let mut ix = s.index.lock().unwrap();
            ix.next_stored += 1;
            ix.next_stored
        };
        if let (Some(d), Some(p)) = (&s.dir, s.text_path(n)) {
            if make_private_dir(d).and_then(|_| make_private_dir(&d.join("text"))).and_then(|_| write_private(&p, text.as_bytes())).is_ok() {
                doc.stored = Some(n);
            }
        }
    }
    Some((doc, Some(text)))
}

/// The text of a file, read the way its kind is. Ok(None): the helper program for it isn't there.
fn read_words(path: &Path, reader: Reader, size: u64, helpers: &Helpers) -> Result<Option<String>, How> {
    match reader {
        Reader::Plain => read_text(path).map(Some).map_err(|_| How::Failed),
        Reader::Maybe => {
            // Sniff and read on the same handle. In particular, do not open twice on NFS.
            let mut file = open_text(path).map_err(|_| How::Failed)?;
            let mut bytes = Vec::new();
            file.by_ref().take(4096).read_to_end(&mut bytes).map_err(|_| How::Failed)?;
            if !looks_like_text(&bytes) {
                return Err(How::NotText);
            }
            finish_text(file, bytes).map(Some).map_err(|_| How::Failed)
        }
        Reader::Pdf | Reader::Zipped | Reader::Old if size > SOURCE_MOST => Err(How::TooBig),
        Reader::Pdf => pdf_text(path, helpers),
        Reader::Zipped => zipped_text(path).map(Some).ok_or(How::Failed),
        Reader::Old => old_office_text(path, helpers),
    }
}

/// How long an agent's request waits for another one's document before it is told to ask again.
const DOCUMENT_WAIT: Duration = Duration::from_secs(2);

/// The text of a PDF or office file, for an agent (mcp_more.rs), and whether only its start: from the index when
/// it is there, else read now in the same way (and not kept). The file was found and checked in `p`. One at a
/// time: the helper programs take a lot, and each request keeps a worker.
pub(crate) fn document_text(app: &App, p: &crate::api::Place, real: &Path) -> Result<(String, bool), String> {
    let Some(reader @ (Reader::Pdf | Reader::Zipped | Reader::Old)) = reader_of(&model::shown_name(real)) else {
        return Err("Text is read here from PDF, Word, Excel, PowerPoint and OpenDocument files. This is another kind.".into());
    };
    let md = std::fs::metadata(real).ok().filter(|m| m.is_file()).ok_or("That isn't there any more.")?;
    // (Only a text the index keeps: of a document it couldn't read it would give the file's own bytes.)
    if let Some((text, true)) = seen_text(app, p, real) {
        // (`cut_text` stops at most a letter before `TEXT_MOST`.)
        let cut = text.len() + 4 > TEXT_MOST;
        return Ok((text, cut));
    }
    static ONE: Mutex<()> = Mutex::new(());
    let until = Instant::now() + DOCUMENT_WAIT;
    let _one = loop {
        match ONE.try_lock() {
            Ok(g) => break g,
            Err(std::sync::TryLockError::Poisoned(g)) => break g.into_inner(),
            Err(_) if Instant::now() > until => return Err("Another document is being read right now. Try again in a moment.".into()),
            Err(_) => std::thread::sleep(Duration::from_millis(50)),
        }
    };
    match read_words(real, reader, md.len(), &app.helpers()) {
        Ok(Some(text)) => Ok(cut_text(text)),
        Ok(None) => Err("The program that reads this kind of file isn't here, or an admin switched it off.".into()),
        Err(How::TooBig) => Err(format!("That file is too big to read its text here: at most {}.", model::human_size(SOURCE_MOST))),
        Err(How::TooLong) => Err("Reading that file took too long, so it was stopped.".into()),
        Err(_) => Err("The text of that file couldn't be read. It may be damaged, or locked with a password.".into()),
    }
}

/// At most `TEXT_MOST` bytes of it, cut where a letter ends.
fn cut_text(mut text: String) -> (String, bool) {
    if text.len() <= TEXT_MOST {
        return (text, false);
    }
    let mut end = TEXT_MOST;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text.truncate(end);
    (text, true)
}

/// Search reads a bounded stream and doesn't need a second stat to find its length.
fn open_text(path: &Path) -> std::io::Result<crate::sealed::AnyFile> {
    if model::is_sealed_name(path) {
        return crate::sealed::open_any(path).map(|(f, _)| f).map_err(|e| std::io::Error::other(e.sentence()));
    }
    let mut options = std::fs::File::options();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    options.open(path).map(crate::sealed::AnyFile::Plain)
}

fn read_text(path: &Path) -> std::io::Result<String> {
    finish_text(open_text(path)?, Vec::new())
}

fn finish_text(file: impl Read, mut bytes: Vec<u8>) -> std::io::Result<String> {
    // One byte beyond the limit lets cut_text report truncation.
    file.take((TEXT_MOST + 1 - bytes.len()) as u64).read_to_end(&mut bytes)?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// The words kept of a file (one of Fileflop's own files: sealed when the server has a key).
fn kept_text(path: &Path) -> Option<String> {
    crate::sealed::own_text(path)
}

/// The sample may end in the middle of a UTF-8 character.
fn looks_like_text(bytes: &[u8]) -> bool {
    !bytes.contains(&0) && std::str::from_utf8(bytes).err().is_none_or(|e| e.error_len().is_none())
}

/// The text of a PDF, by Ghostscript. Ok(None): Ghostscript isn't there or isn't allowed.
fn pdf_text(path: &Path, h: &Helpers) -> Result<Option<String>, How> {
    let Some(gs) = &h.gs else { return Ok(None) };
    // (A helper program can't read a sealed file: it gets a readable copy that goes when it is done.)
    let copy = crate::sealed::plain_copy(path).map_err(|_| How::Failed)?;
    let path = copy.path.as_path();
    let dir = thumbs::scratch_dir();
    let out = dir.join("out.txt");
    let ran = thumbs::run_within(std::process::Command::new(gs).args(["-q", "-dSAFER", "-dNOPAUSE", "-dBATCH", "-sDEVICE=txtwrite"]).arg(format!("-sOutputFile={}", out.display())).arg(path), HELPER_TIME);
    let text = read_text(&out);
    let _ = std::fs::remove_dir_all(&dir);
    match ran {
        Ran::Done => text.map(Some).map_err(|_| How::Failed),
        Ran::TooLong => Err(How::TooLong),
        Ran::Failed => Err(How::Failed),
    }
}

/// The text of an old office file: LibreOffice makes it into the zipped kind, which is then read.
/// Ok(None): LibreOffice isn't there or isn't allowed.
fn old_office_text(path: &Path, h: &Helpers) -> Result<Option<String>, How> {
    let Some(soffice) = &h.soffice else { return Ok(None) };
    let copy = crate::sealed::plain_copy(path).map_err(|_| How::Failed)?;
    let path = copy.path.as_path();
    let to = match model::kind_of(&path.to_string_lossy(), false) {
        Kind::Sheet => "xlsx",
        Kind::Slides => "pptx",
        _ => "docx",
    };
    let dir = thumbs::scratch_dir();
    // A profile of its own, so it never waits for a LibreOffice drawing a thumbnail at the same time.
    let profile = format!("-env:UserInstallation=file://{}", dir.join("profile").display());
    let ran = thumbs::run_within(std::process::Command::new(soffice).arg(profile).args(["--headless", "--norestore", "--convert-to", to, "--outdir"]).arg(&dir).arg(path), HELPER_TIME);
    let made = std::fs::read_dir(&dir).ok().and_then(|rd| rd.flatten().map(|e| e.path()).find(|p| p.extension().map(|e| e == to).unwrap_or(false)));
    let text = made.and_then(|p| zipped_text(&p));
    let _ = std::fs::remove_dir_all(&dir);
    match ran {
        Ran::Done => text.map(Some).ok_or(How::Failed),
        Ran::TooLong => Err(How::TooLong),
        Ran::Failed => Err(How::Failed),
    }
}

/// The text of a Word, Excel or PowerPoint file, or an OpenDocument one: the words in its XML parts.
fn zipped_text(path: &Path) -> Option<String> {
    let (f, _) = crate::sealed::open_any(path).ok()?;
    let mut zip = zip::ZipArchive::new(f).ok()?;
    let mut names: Vec<String> = zip.file_names().filter_map(|n| n.ok().map(|n| n.to_string())).collect();
    let number = |n: &str| n.chars().filter(|c| c.is_ascii_digit()).collect::<String>().parse::<u64>().unwrap_or(0);
    names.retain(|n| {
        n == "word/document.xml"
            || (n.starts_with("word/header") || n.starts_with("word/footer") || n == "word/footnotes.xml") && n.ends_with(".xml")
            || n == "xl/sharedStrings.xml"
            || (n.starts_with("ppt/slides/slide") || n.starts_with("ppt/notesSlides/notesSlide")) && n.ends_with(".xml")
            || n == "content.xml"
    });
    // Slides in their order (slide2 before slide10).
    names.sort_by(|a, b| (a.starts_with("ppt/notesSlides"), number(a), a.as_str()).cmp(&(b.starts_with("ppt/notesSlides"), number(b), b.as_str())));
    if names.is_empty() {
        return None;
    }
    // (A file made to hold a great many parts, each unpacking to a lot, is read only so far: its parts in
    // all at most 16 times the text that is kept.)
    let mut read = 0u64;
    let mut out = String::new();
    for n in names {
        if read > 16 * TEXT_MOST as u64 {
            break;
        }
        let Ok(part) = zip.by_name(&n) else { continue };
        let mut xml = Vec::new();
        // (A part that unpacks to more than this is cut: a zip file can be made to unpack to a lot.)
        if part.take(4 * TEXT_MOST as u64).read_to_end(&mut xml).is_err() {
            continue;
        }
        read += xml.len() as u64;
        xml_words(&String::from_utf8_lossy(&xml), &mut out);
        out.push('\n');
        if out.len() > TEXT_MOST {
            break;
        }
    }
    Some(out)
}

/// The text between the tags of XML, a line for each paragraph, row or shared string.
fn xml_words(xml: &str, out: &mut String) {
    let mut rest = xml;
    while let Some(lt) = rest.find('<') {
        unescape(&rest[..lt], out);
        let Some(gt) = rest[lt..].find('>') else { return };
        let tag = &rest[lt + 1..lt + gt];
        let name = tag.trim_start_matches('/').split(|c: char| c.is_whitespace() || c == '/').next().unwrap_or("");
        let local = name.rsplit(':').next().unwrap_or(name);
        if tag.starts_with('/') && matches!(local, "p" | "h" | "si" | "tr" | "row" | "table-row") || matches!(local, "br" | "cr") && !tag.starts_with('/') {
            out.push('\n');
        } else if matches!(local, "tab" | "s" | "tc" | "table-cell") && !tag.starts_with('/') {
            out.push(' ');
        }
        rest = &rest[lt + gt + 1..];
    }
    unescape(rest, out);
}

fn unescape(text: &str, out: &mut String) {
    let mut rest = text;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after = &rest[amp + 1..];
        let Some(semi) = after.find(';').filter(|s| *s <= 10) else {
            out.push('&');
            rest = after;
            continue;
        };
        let name = &after[..semi];
        let c = match name {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ if name.starts_with("#x") => u32::from_str_radix(&name[2..], 16).ok().and_then(char::from_u32),
            _ if name.starts_with('#') => name[1..].parse().ok().and_then(char::from_u32),
            _ => None,
        };
        match c {
            Some(c) => out.push(c),
            None => {
                out.push('&');
                out.push_str(name);
                out.push(';');
            }
        }
        rest = &after[semi + 1..];
    }
    out.push_str(rest);
}

/// The words of a text, in small letters: letters and digits, at least `WORD_LEAST` long, cut at
/// `WORD_MOST`.
fn words_of(text: &str, mut f: impl FnMut(&str)) {
    let mut w = String::new();
    let mut n = 0;
    let mut flush = |w: &mut String, n: &mut usize| {
        if *n >= WORD_LEAST {
            f(w);
        }
        w.clear();
        *n = 0;
    };
    for c in text.chars() {
        if c.is_alphanumeric() {
            if n < WORD_MOST {
                w.extend(c.to_lowercase());
                n += 1;
            }
        } else if n > 0 {
            flush(&mut w, &mut n);
        }
    }
    flush(&mut w, &mut n);
}

/// What a search looks for: the words of the search box (not "rating:4"), as the index keeps words.
fn wanted(q: &str) -> Vec<String> {
    let (words, _) = fileflop_shared::meta::search_words(q);
    let mut out: Vec<String> = Vec::new();
    for w in &words {
        words_of(w, |t| {
            if !out.iter().any(|o| o == t) {
                out.push(t.to_string());
            }
        });
    }
    out
}

fn small_letters(text: &str) -> String {
    text.chars().flat_map(char::to_lowercase).collect()
}

/// The line that holds most of the words (the first of those), cut around the first word in it. None:
/// the text doesn't hold every word (the file changed since it was read).
fn line_of(text: &str, words: &[String]) -> Option<(u32, String)> {
    let mut found = vec![false; words.len()];
    let mut best: Option<(usize, u32, &str)> = None;
    for (i, line) in text.lines().enumerate() {
        let low = small_letters(line);
        let mut score = 0;
        for (k, w) in words.iter().enumerate() {
            if low.contains(w.as_str()) {
                found[k] = true;
                score += 1;
            }
        }
        if score > best.map(|b| b.0).unwrap_or(0) {
            best = Some((score, i as u32 + 1, line));
        }
        if score == words.len() {
            break;
        }
    }
    if !found.iter().all(|f| *f) {
        return None;
    }
    let (_, number, line) = best?;
    Some((number, shown_line(line, words)))
}

/// A line as shown: tabs as spaces, nothing that isn't printed, at most `LINE_MOST` letters around the
/// first word.
pub(crate) fn shown_line(line: &str, words: &[String]) -> String {
    let chars: Vec<char> = line.chars().map(|c| if c == '\t' { ' ' } else { c }).filter(|c| !c.is_control()).collect();
    let low: Vec<char> = chars.iter().map(|c| c.to_lowercase().next().unwrap_or(*c)).collect();
    let low_text: String = low.iter().collect();
    let at = words.iter().filter_map(|w| low_text.find(w.as_str()).map(|b| low_text[..b].chars().count())).min().unwrap_or(0);
    let start = if chars.len() <= LINE_MOST { 0 } else { at.saturating_sub(LINE_MOST / 3).min(chars.len() - LINE_MOST) };
    let end = (start + LINE_MOST).min(chars.len());
    let mut out: String = chars[start..end].iter().collect::<String>();
    out = out.trim().to_string();
    if start > 0 {
        out = format!("…{}", out.trim_start());
    }
    if end < chars.len() {
        out.push('…');
    }
    out
}

// ───────────────────────── answering ─────────────────────────

/// Files of one place of this person holding the words: only what they may see now, each looked up
/// again in that place and read again.
pub(crate) fn inside(app: &App, user: &User, root: &str, q: &str) -> Result<InsideAnswer, Answer> {
    inside_only(app, user, root, q, None)
}

/// The same, only of what is in these folders (or is one of these files), named by their real paths.
pub(crate) fn inside_only(app: &App, user: &User, root: &str, q: &str, only: Option<&[PathBuf]>) -> Result<InsideAnswer, Answer> {
    if !on(app) {
        return Ok(InsideAnswer::default());
    }
    let p = crate::api::place(app, user, root)?;
    let words = wanted(q);
    let s = &app.search;
    let (found, ready) = {
        let ix = s.index.lock().unwrap();
        let found: Vec<Doc> = if words.is_empty() { Vec::new() } else { ix.matching(&words).into_iter().filter_map(|id| ix.docs[id as usize].as_ref()).filter(|d| d.how.searched() && d.path.starts_with(&p.folder) && only.is_none_or(|o| o.iter().any(|b| d.path.starts_with(b)))).cloned().collect() };
        (found, ix.ready)
    };
    let mut answer = InsideAnswer { on: true, ready, hits: Vec::new(), more: false, meaning: crate::meaning::on(app), away: false };
    let mut found = found;
    found.sort_by(|a, b| a.path.cmp(&b.path));
    let start = Instant::now();
    for (looked, d) in found.iter().enumerate() {
        if answer.hits.len() >= HITS_MOST || looked >= CHECK_MOST || start.elapsed() > ANSWER_TIME {
            answer.more = true;
            break;
        }
        let Some(text) = seen_now(app, &p, d) else { continue };
        let Some((line, shown)) = line_of(&text, &words) else { continue };
        let Some(entry) = model::Entry::from_path(&d.path) else { continue };
        let line = if d.stored.is_some() { 0 } else { line };
        answer.hits.push(InsideHit { entry: p.entry(entry), line, text: shown, by_meaning: false });
    }
    Ok(answer)
}

/// `GET /api/search?root=&q=`
pub fn answer(req: tiny_http::Request, app: &App, user: &User) {
    let root = crate::http::query(&req, "root").unwrap_or_default();
    let q = crate::http::query(&req, "q").unwrap_or_default();
    let by_meaning = crate::http::query(&req, "meaning").is_some_and(|v| v == "1");
    match if by_meaning { crate::meaning::files(app, user, &root, &q, None) } else { inside(app, user, &root, &q) } {
        Ok(a) => respond(req, json(&a)),
        Err(a) => respond(req, a),
    }
}

/// `GET /api/search/pads?q=`: the person's pads with the words in their title or text; with `&meaning=1` those
/// about the same.
pub fn pads_answer(req: tiny_http::Request, app: &App, user: &User) {
    if let Err(a) = crate::control::gate(app, "pads", "") {
        return respond(req, a);
    }
    if !crate::api::rights(app, user).pad {
        return respond(req, problem(403, "You may not do that."));
    }
    let q = crate::http::query(&req, "q").unwrap_or_default();
    let a = if crate::http::query(&req, "meaning").is_some_and(|v| v == "1") { crate::meaning::pads(app, user, &q) } else { pads_with(app, user, &q) };
    respond(req, json(&a))
}

/// Pads are found whether searching inside files is on or not: there is no index of them.
fn pads_with(app: &App, user: &User, q: &str) -> PadAnswer {
    let mut a = PadAnswer { meaning: crate::meaning::on(app), ..Default::default() };
    let words: Vec<String> = q.split_whitespace().map(small_letters).collect();
    if words.is_empty() {
        return a;
    }
    for pad in crate::pad_share::list(app, user) {
        let Ok(access) = crate::pad_share::access(app, user, &pad.id) else { continue };
        let Ok((title, text)) = app.pads.text(&access.owner, &pad.id) else { continue };
        let all = small_letters(&format!("{title}\n{text}"));
        if !words.iter().all(|w| all.contains(w.as_str())) {
            continue;
        }
        // (The line with most of the words; none when they are all in the title.)
        let best = text.lines().enumerate().map(|(n, l)| (words.iter().filter(|w| small_letters(l).contains(w.as_str())).count(), n, l)).filter(|b| b.0 > 0).max_by_key(|b| (b.0, std::cmp::Reverse(b.1)));
        let (line, text) = best.map(|(_, n, l)| (n as u32 + 1, shown_line(l, &words))).unwrap_or_default();
        a.hits.push(PadHit { id: pad.id, line, text, by_meaning: false });
    }
    a
}

/// `GET /api/search/state` (admins only): what the control panel's page shows.
pub fn state(req: tiny_http::Request, app: &App, user: &User) {
    if !user.is_admin() {
        return respond(req, problem(403, "You may not do that."));
    }
    respond(req, json(&info(app)));
}

fn count(n: u64, one: &str, many: &str) -> String {
    if n == 1 {
        format!("1 {one}")
    } else {
        format!("{n} {many}")
    }
}

pub(crate) fn info(app: &App) -> SearchInfo {
    let s = &app.search;
    let mut i = SearchInfo { on: on(app), most_bytes: MOST_TEXT, ..SearchInfo::default() };
    let mut by_how: HashMap<How, u64> = HashMap::new();
    {
        let ix = s.index.lock().unwrap();
        i.ready = ix.ready && !*s.busy.lock().unwrap();
        i.text_bytes = ix.text_bytes;
        for d in ix.docs.iter().flatten() {
            *by_how.entry(d.how).or_default() += 1;
        }
        i.files = by_how.get(&How::Read).copied().unwrap_or(0) + by_how.get(&How::Cut).copied().unwrap_or(0);
        if ix.unreadable {
            i.notes.push("Some folders or files could not be checked. The next full scan will try again.".into());
        }
        if ix.walk_cut {
            i.notes.push(format!("There are more than {WALK_MOST} files and folders: only the first ones are searched inside."));
        }
    }
    let n = |h: How| by_how.get(&h).copied().unwrap_or(0);
    if n(How::Cut) > 0 {
        i.notes.push(format!("{} longer than 5 MB of text: only the first 5 MB of each is searched.", count(n(How::Cut), "file is", "files are")));
    }
    if n(How::TooBig) > 0 {
        i.notes.push(format!("{} bigger than 200 MB: not searched inside.", count(n(How::TooBig), "PDF or office file is", "PDF or office files are")));
    }
    if n(How::TooLong) > 0 {
        i.notes.push(format!("{} longer than a minute to read: left out.", count(n(How::TooLong), "file took", "files took")));
    }
    if n(How::Failed) > 0 {
        i.notes.push(format!("{} be read (damaged, locked with a password, or not what its name says): left out.", count(n(How::Failed), "file couldn't", "files couldn't")));
    }
    if n(How::Full) > 0 {
        i.notes.push(format!("The index is full: it holds the most text it may (500 MB). {} left out.", count(n(How::Full), "file is", "files are")));
    }
    let h = app.helpers();
    if h.gs.is_none() {
        i.notes.push("Ghostscript isn't installed or isn't allowed (Previews and editors page): PDFs aren't searched inside.".into());
    }
    if h.soffice.is_none() {
        let old = fileflop_shared::endings::listed(&fileflop_shared::endings::read_by_libreoffice());
        i.notes.push(format!("LibreOffice isn't installed or isn't allowed (Previews and editors page): {old} files aren't searched inside. Newer office files (.docx, .xlsx, .pptx, OpenDocument) are."));
    }
    i.meaning = s.meaning.info(app);
    if let Some(d) = &s.dir {
        i.disk_bytes = crate::ops::folder_size(d, Duration::from_secs(2), 1_000_000).bytes;
    }
    i
}

/// The control panel's changes: on or off, and reading everything again.
pub(crate) fn admin(app: &App, op: &fileflop_shared::api::AdminOp) -> Result<(), Answer> {
    use fileflop_shared::api::AdminOp;
    match op {
        AdminOp::SetSearch { on } => {
            let mut s = app.settings.lock().unwrap().clone();
            s.search = *on;
            crate::store::save_settings(&s).map_err(|e| problem(500, &e))?;
            *app.settings.lock().unwrap() = s;
            // (Woken, the index thread builds the index, or removes it.)
            app.search.jobs.everything();
            Ok(())
        }
        AdminOp::RebuildSearch => {
            if !on(app) {
                return Err(problem(400, "Searching inside files is switched off. Switch it on first."));
            }
            app.search.jobs.again();
            Ok(())
        }
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::{Accounts, Role, Section};
    use fileflop_shared::api::{AdminOp, Op, OpRequest};

    #[test]
    fn each_ending_is_read_the_way_the_table_of_endings_says() {
        for (name, reader) in [
            ("notes.txt", Some(Reader::Plain)),
            ("main.rs", Some(Reader::Plain)),
            ("prices.csv", Some(Reader::Plain)),
            ("Makefile", Some(Reader::Maybe)),
            ("data.unheard", Some(Reader::Maybe)),
            ("book.pdf", Some(Reader::Pdf)),
            ("letter.docx", Some(Reader::Zipped)),
            ("macros.docm", Some(Reader::Zipped)),
            ("deck.potx", Some(Reader::Zipped)),
            ("talk.odp", Some(Reader::Zipped)),
            ("old.doc", Some(Reader::Old)),
            ("old.pps", Some(Reader::Old)),
            ("binary.xlsb", Some(Reader::Old)),
            ("letter.rtf", Some(Reader::Old)),
            ("budget.numbers", None),
            ("photo.jpg", None),
            ("film.mp4", None),
            ("pack.zip", None),
        ] {
            assert_eq!(reader_of(name), reader, "{name}");
        }
    }

    struct Scratch(PathBuf);
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn app_with(a: Accounts, data: &Path) -> App {
        App {
            accounts: crate::http::Lock::new(a),
            settings: crate::http::Lock::new(Default::default()),
            sessions: crate::http::Lock::new(Default::default()),
            pending: crate::http::Lock::new(Default::default()),
            found: Default::default(),
            hub: Default::default(),
            pads: Default::default(),
            web_dir: PathBuf::new(),
            public_url: "http://localhost:8080".into(),
            mail: Default::default(),
            search: Search::new(data),
            convert: Default::default(),
            keys: Default::default(),
        }
    }

    struct World {
        _keep: Scratch,
        d: PathBuf,
        app: App,
        alice: User,
        riley: User,
        casey: User,
    }

    #[test]
    fn failed_index_save_is_retried_without_another_change() {
        let w = world("save-retry");
        let s = &w.app.search;
        let dir = s.dir.as_ref().unwrap();
        make_private_dir(dir).unwrap();
        let file = dir.join("files.json");
        std::fs::remove_file(&file).unwrap();
        std::fs::create_dir(&file).unwrap();
        s.index.lock().unwrap().changed = true;
        s.save();
        assert!(s.index.lock().unwrap().changed);
        std::fs::remove_dir(&file).unwrap();
        s.save();
        assert!(file.is_file());
        assert!(!s.index.lock().unwrap().changed);
    }

    fn world(tag: &str) -> World {
        let d = std::env::temp_dir().join(format!("fileflop-test-{}-search-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let keep = Scratch(d.clone());
        let homes = d.join("data/homes");
        let mut a = Accounts::default();
        let alice = a.add_user("alice", "Alice", None, Role::Admin, None, &homes).unwrap();
        let riley = a.add_user("riley", "Riley", None, Role::Member, None, &homes).unwrap();
        let casey = a.add_user("casey", "Casey", None, Role::Member, None, &homes).unwrap();
        for f in ["Projects/Inside", "Private", ".hidden"] {
            std::fs::create_dir_all(alice.home.join(f)).unwrap();
        }
        std::fs::create_dir_all(alice.home.join(OWN_DIR)).unwrap();
        for (f, text) in [
            ("Projects/plan.md", "# Plan\n\nThe walrus meets the carpenter on Tuesday.\n"),
            ("Projects/Inside/deep.rs", "fn main() {\n    let pelican = 3;\n}\n"),
            ("Private/secret.txt", "line one\nthe zeppelin password is here\n"),
            (".hidden/stash.txt", "zeppelin in a hidden folder\n"),
            (".fileflop/meta.json", "{\"zeppelin\": 1}"),
        ] {
            std::fs::write(alice.home.join(f), text).unwrap();
        }
        std::fs::create_dir_all(riley.home.join("Mine")).unwrap();
        std::fs::write(riley.home.join("Mine/r.txt"), "riley writes about a zeppelin\n").unwrap();
        // A section only for the designers, riley among them; casey isn't.
        let g = a.add_group("Designers").unwrap();
        a.set_members(&g.id, std::slice::from_ref(&riley.id)).unwrap();
        std::fs::create_dir_all(d.join("design")).unwrap();
        std::fs::write(d.join("design/brief.txt"), "brief about the albatross\n").unwrap();
        a.sections.push(Section { id: "s1".into(), name: "Design".into(), folder: d.join("design"), encrypt: false, sealed: false, writable: true, everyone: false, groups: vec![fileflop_shared::api::SectionGroup { id: g.id.clone(), writable: false }], quota_mb: 0 });
        std::fs::create_dir_all(d.join("data")).unwrap();
        let app = app_with(a, &d.join("data"));
        let _ = app.hub.search.set(app.search.jobs.clone());
        app.search.jobs.everything();
        catch_up(&app);
        World { _keep: keep, d, app, alice, riley, casey }
    }

    fn home(u: &User) -> String {
        format!("home-{}", u.id)
    }

    /// (path, line, text) of each file found.
    fn hits(app: &App, u: &User, root: &str, q: &str) -> Vec<(String, u32, String)> {
        inside(app, u, root, q).map_err(|a| a.status_code().0).unwrap().hits.into_iter().map(|h| (h.entry.path.to_string_lossy().to_string(), h.line, h.text)).collect()
    }

    fn paths(app: &App, u: &User, root: &str, q: &str) -> Vec<String> {
        hits(app, u, root, q).into_iter().map(|h| h.0).collect()
    }

    fn status(app: &App, u: &User, root: &str, q: &str) -> u16 {
        inside(app, u, root, q).map(|_| 200).unwrap_or_else(|a| a.status_code().0)
    }

    fn file_op(app: &App, u: &User, root: &str, o: Op) {
        let r = crate::api::do_op(app, u, OpRequest { root: root.into(), op: o }, &mut Default::default());
        assert!(r.as_ref().map(|r| r.problems.is_empty()).unwrap_or(false));
    }

    #[test]
    fn finds_a_word_with_its_line() {
        let w = world("finds");
        let (app, alice) = (&w.app, &w.alice);
        assert_eq!(hits(app, alice, &home(alice), "walrus"), [("/Projects/plan.md".to_string(), 3, "The walrus meets the carpenter on Tuesday.".to_string())]);
        // Capitals don't matter; a word may be the start of one; all words must be in the file.
        assert_eq!(paths(app, alice, &home(alice), "WALR tuesday"), ["/Projects/plan.md"]);
        assert_eq!(hits(app, alice, &home(alice), "pelican")[0].1, 2);
        assert!(paths(app, alice, &home(alice), "walrus pelican").is_empty());
        assert!(paths(app, alice, &home(alice), "x").is_empty(), "one letter finds nothing inside");
        // Hidden things never: a hidden folder, Fileflop's own folder.
        assert_eq!(paths(app, alice, &home(alice), "zeppelin"), ["/Private/secret.txt"]);
        // A long line is cut around the word.
        let long = format!("{}needle{}", "a ".repeat(300), " b".repeat(300));
        std::fs::write(alice.home.join("long.txt"), long).unwrap();
        app.search.jobs.folders([&alice.home.canonicalize().unwrap()]);
        catch_up(app);
        let h = hits(app, alice, &home(alice), "needle");
        assert!(h[0].2.contains("needle") && h[0].2.starts_with('…') && h[0].2.ends_with('…') && h[0].2.chars().count() <= LINE_MOST + 2, "{:?}", h[0].2);
    }

    /// A folder uploaded comes one file at a time: the index is told only of the folder each file went into
    /// (and of the one a new folder was made in), and what it is told within a moment is looked at together.
    #[test]
    fn a_folder_uploaded_is_told_by_its_folders_and_gathered() {
        let w = world("gather");
        let (app, alice) = (&w.app, &w.alice);
        let Ok(p) = crate::api::place(app, alice, &home(alice)) else { panic!("alice's home") };
        let top = p.folder.clone();
        let made = |sub: &str| crate::api::folders_in(&p, alice, &top, sub).unwrap_or_else(|a| panic!("{sub}: {}", a.status_code().0));
        let (dir, made_in) = made("Trip/Day 1");
        assert_eq!((dir.clone(), made_in), (top.join("Trip/Day 1"), Some(top.clone())));
        assert_eq!(made("Trip/Day 1").1, None, "nothing made");
        assert_eq!(made("Trip/Day 2").1, Some(top.join("Trip")));
        // Told one after the other: looked at together.
        let _ = app.search.jobs.take();
        app.search.jobs.folders([&dir]);
        let (jobs, later) = (app.search.jobs.clone(), top.join("Trip/Day 2"));
        let teller = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            jobs.folders([&later]);
        });
        let q = app.search.jobs.wait_gathered(Duration::from_secs(10), Duration::from_millis(600));
        teller.join().unwrap();
        assert!(!q.all && !q.again);
        assert_eq!(q.dirs.into_iter().collect::<Vec<_>>(), [top.join("Trip/Day 1"), top.join("Trip/Day 2")]);
    }

    #[test]
    fn finds_only_where_the_person_may_look() {
        let w = world("rights");
        let (app, alice, riley, casey) = (&w.app, &w.alice, &w.riley, &w.casey);
        // Another person's home: refused as a place, and not found from one's own.
        assert_eq!(status(app, riley, &home(alice), "walrus"), 404);
        assert!(paths(app, riley, &home(riley), "walrus").is_empty());
        assert_eq!(paths(app, riley, &home(riley), "zeppelin"), ["/Mine/r.txt"]);
        // A section only for a group: riley (in it) finds, casey (not in it) gets nothing.
        assert_eq!(paths(app, riley, "s1", "albatross"), ["/brief.txt"]);
        assert_eq!(status(app, casey, "s1", "albatross"), 404);
        // A folder shared with riley: found there, named from it; not what is beside it; ends with the share.
        let share = app.accounts.lock().unwrap().give(&alice.id, "Projects", &riley.id, false).unwrap().id;
        assert_eq!(paths(app, riley, &share, "walrus"), ["/plan.md"]);
        assert!(paths(app, riley, &share, "zeppelin").is_empty(), "Private isn't shared");
        app.accounts.lock().unwrap().end_share(&alice.id, &share).unwrap();
        assert_eq!(status(app, riley, &share, "walrus"), 404);
        // Removed from the group: the section is gone for riley.
        let g = app.accounts.lock().unwrap().groups[0].id.clone();
        app.accounts.lock().unwrap().set_members(&g, &[]).unwrap();
        assert_eq!(status(app, riley, "s1", "albatross"), 404);
    }

    #[test]
    fn follows_renames_removals_and_the_trash() {
        let w = world("follow");
        let (app, alice) = (&w.app, &w.alice);
        let h = home(alice);
        let tell = |dirs: &[&str]| {
            let real: Vec<PathBuf> = dirs.iter().map(|d| alice.home.join(d).canonicalize().unwrap()).collect();
            app.hub.changed(&app.accounts.lock().unwrap(), &real, None, "");
            catch_up(app);
        };
        // A rename of the folder: found under the new name (without reading it again).
        file_op(app, alice, &h, Op::Rename { path: "/Projects".into(), name: "Plans".into() });
        tell(&[""]);
        assert_eq!(paths(app, alice, &h, "walrus"), ["/Plans/plan.md"]);
        // Moved: found where it is now.
        file_op(app, alice, &h, Op::Move { paths: vec!["/Plans/plan.md".into()], target: "/Private".into() });
        tell(&["Plans", "Private"]);
        assert_eq!(paths(app, alice, &h, "walrus"), ["/Private/plan.md"]);
        // Changed: the new words are found, the old ones not, even before the index hears of it.
        std::fs::write(alice.home.join("Private/plan.md"), "Now about an octopus.\n").unwrap();
        assert!(paths(app, alice, &h, "walrus").is_empty(), "a changed file isn't shown from what the index remembers");
        tell(&["Private"]);
        assert_eq!(paths(app, alice, &h, "octopus"), ["/Private/plan.md"]);
        // Into the trash: not found (the trash is Fileflop's own folder).
        file_op(app, alice, &h, Op::Trash { paths: vec!["/Private/plan.md".into()] });
        app.hub.changed(&app.accounts.lock().unwrap(), &[], Some(&alice.home.canonicalize().unwrap()), "");
        catch_up(app);
        assert!(paths(app, alice, &h, "octopus").is_empty());
        // Removed by another program: not found, even before the index hears of it.
        std::fs::remove_file(alice.home.join("Private/secret.txt")).unwrap();
        assert!(paths(app, alice, &h, "zeppelin").is_empty());
        tell(&["Private"]);
        assert!(app.search.index.lock().unwrap().by_path.keys().all(|p| !p.ends_with("secret.txt")), "and forgotten");
    }

    #[test]
    fn switched_off_finds_and_keeps_nothing() {
        let w = world("off");
        let (app, alice) = (&w.app, &w.alice);
        let index = w.d.join("data/index");
        assert!(index.join("files.json").is_file());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&index).unwrap().permissions().mode() & 0o777, 0o700);
            assert_eq!(std::fs::metadata(index.join("files.json")).unwrap().permissions().mode() & 0o777, 0o600);
        }
        crate::store::TEST_ROOT.with(|r| *r.borrow_mut() = Some(w.d.clone()));
        assert!(admin(app, &AdminOp::SetSearch { on: false }).is_ok());
        catch_up(app);
        let a = inside(app, alice, &home(alice), "walrus").ok().unwrap();
        assert!(!a.on && a.hits.is_empty());
        assert!(!index.exists(), "the index is removed");
        assert_eq!(admin(app, &AdminOp::RebuildSearch).map_err(|a| a.status_code().0), Err(400));
        std::fs::write(alice.home.join("new.txt"), "a quokka").unwrap();
        app.search.jobs.everything();
        catch_up(app);
        assert!(!index.exists() && app.search.index.lock().unwrap().live == 0, "nothing is read while off");
        // On again: built again.
        assert!(admin(app, &AdminOp::SetSearch { on: true }).is_ok());
        catch_up(app);
        assert_eq!(paths(app, alice, &home(alice), "quokka"), ["/new.txt"]);
        assert!(crate::store::load_settings().search);
        crate::store::TEST_ROOT.with(|r| *r.borrow_mut() = None);
    }

    #[test]
    fn checkpoints_wait_for_quiet_but_do_not_starve() {
        let now = Instant::now();
        let mut save = Checkpoint::default();
        save.changed(now);
        assert_eq!(save.due, Some(now + SAVE_QUIET));
        save.changed(now + Duration::from_secs(1));
        assert_eq!(save.due, Some(now + Duration::from_secs(1) + SAVE_QUIET));
        save.changed(now + SAVE_MAX - Duration::from_secs(1));
        assert_eq!(save.due, Some(now + SAVE_MAX));
        let q = Jobs::default().wait_gathered(Duration::ZERO, GATHER);
        assert!(q.dirs.is_empty() && !q.all && !q.again);
    }

    #[test]
    fn missing_root_survives_a_scan_and_restart_while_other_deletions_are_seen() {
        let w = world("offline");
        let app = &w.app;
        let home_path = w.alice.home.canonicalize().unwrap();
        let file = home_path.join("Projects/plan.md");
        let offline = w.d.join("offline");
        std::fs::rename(&home_path, &offline).unwrap();
        let removed = w.riley.home.join("Mine/r.txt").canonicalize().unwrap();
        std::fs::remove_file(&removed).unwrap();
        app.search.jobs.everything();
        catch_up(app);
        {
            let ix = app.search.index.lock().unwrap();
            assert!(ix.unreadable && ix.by_path.contains_key(&file));
            assert!(!ix.by_path.contains_key(&removed));
        }
        let accounts = std::mem::take(&mut *app.accounts.lock().unwrap());
        let restarted = app_with(accounts, &w.d.join("data"));
        restarted.search.jobs.everything();
        catch_up(&restarted);
        assert!(restarted.search.index.lock().unwrap().before.contains_key(&file));
        std::fs::rename(offline, &home_path).unwrap();
        restarted.search.jobs.everything();
        catch_up(&restarted);
        assert_eq!(paths(&restarted, &w.alice, &home(&w.alice), "walrus"), ["/Projects/plan.md"]);
        let ix = restarted.search.index.lock().unwrap();
        assert!(!ix.before.contains_key(&file));
        assert!(!ix.unreadable);
    }

    #[test]
    #[ignore = "local timing exercise with 10,000 scratch files"]
    fn measure_large_search_scan() {
        let w = world("measure-large-scan");
        let dir = w.alice.home.join("Batch");
        std::fs::create_dir(&dir).unwrap();
        for i in 0..10_000 {
            std::fs::write(dir.join(format!("Document {i}.txt")), format!("document number {i}")).unwrap();
        }
        let real = dir.canonicalize().unwrap();
        for pass in ["initial", "unchanged"] {
            let start = Instant::now();
            let mut failed = HashSet::new();
            assert!(sync(&w.app, std::slice::from_ref(&real), &[], false, &mut failed));
            assert!(failed.is_empty());
            eprintln!("{pass} scan of 10,000 files: {:?}", start.elapsed());
            assert_eq!(w.app.search.index.lock().unwrap().under(&real).len(), 10_000);
        }
    }

    #[test]
    fn batched_scans_keep_limits_visibility_and_incremental_updates() {
        let w = world("batched-scan");
        let app = &w.app;
        let dir = w.alice.home.join("Batch");
        std::fs::create_dir(&dir).unwrap();
        for i in 0..513 {
            std::fs::write(dir.join(format!("{i}.txt")), format!("quartznumber{i}")).unwrap();
        }
        std::fs::write(dir.join(".skip.txt"), "hiddenmarker").unwrap();
        std::fs::write(dir.join("skip.jpg"), "picturemarker").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(w.riley.home.join("Mine/r.txt"), dir.join("link.txt")).unwrap();
        let mut seen = Vec::new();
        let mut failed = HashSet::new();
        assert!(!walk(app, &dir, &[], &mut seen, &mut 0, 100, &mut failed));
        assert!(seen.len() <= 100 && failed.is_empty());
        seen.clear();
        assert!(walk(app, &dir, &[], &mut seen, &mut 0, WALK_MOST, &mut failed));
        assert_eq!(seen.len(), 513);
        assert!(seen.iter().all(|f| prefetchable(f, None)));
        let real = dir.canonicalize().unwrap();
        let refresh = || {
            app.search.jobs.folders([&real]);
            catch_up(app);
        };
        refresh();
        let find = |word| paths(app, &w.alice, &home(&w.alice), word);
        assert_eq!(find("quartznumber512"), ["/Batch/512.txt"]);
        assert!(find("hiddenmarker").is_empty() && find("picturemarker").is_empty());
        std::fs::write(dir.join("512.txt"), "freshmarker").unwrap();
        std::fs::remove_file(dir.join("509.txt")).unwrap();
        refresh();
        assert_eq!(find("freshmarker"), ["/Batch/512.txt"]);
        assert!(find("quartznumber512").is_empty() && find("quartznumber509").is_empty());
    }

    #[test]
    fn bounded_reads_handle_growth_and_split_utf8_samples() {
        let w = world("bounded-read");
        let path = w.alice.home.join("sample");
        let f = Seen { path: path.clone(), size: 3, modified: 0, dev: 0, ino: 0, reader: Reader::Plain };
        std::fs::write(&path, "abc").unwrap();
        assert_eq!(prefetch(&f, None).unwrap(), b"abc");
        let text = format!("{}é more", "x".repeat(4095));
        std::fs::write(&path, &text).unwrap();
        assert!(prefetch(&f, None).is_none());
        let read = || read_words(&path, Reader::Maybe, 0, &w.app.helpers());
        assert_eq!(read().unwrap(), Some(text));
        std::fs::write(&path, b"not\0text").unwrap();
        assert_eq!(read(), Err(How::NotText));
        assert!(!prefetchable(&Seen { size: PREFETCH_MAX + 1, ..f }, None));
    }

    #[test]
    fn failed_subfolder_scan_does_not_forget_its_files() {
        let w = world("partial");
        let app = &w.app;
        let projects = w.alice.home.join("Projects").canonicalize().unwrap();
        std::fs::rename(&projects, w.d.join("away")).unwrap();
        app.search.jobs.folders([&projects]);
        catch_up(app);
        let file = projects.join("plan.md");
        assert!(app.search.index.lock().unwrap().by_path.contains_key(&file));
        app.search.jobs.everything();
        catch_up(app);
        assert!(!app.search.index.lock().unwrap().by_path.contains_key(&file));
    }

    #[test]
    fn kept_between_starts_and_built_again() {
        let w = world("restart");
        let alice = w.alice.clone();
        // A second server on the same data: what was read before is taken over.
        let a2 = std::mem::take(&mut *w.app.accounts.lock().unwrap());
        let app2 = app_with(a2, &w.d.join("data"));
        app2.search.jobs.everything();
        catch_up(&app2);
        assert_eq!(paths(&app2, &alice, &home(&alice), "walrus"), ["/Projects/plan.md"]);
        app2.search.jobs.again();
        catch_up(&app2);
        assert_eq!(paths(&app2, &alice, &home(&alice), "walrus"), ["/Projects/plan.md"]);
    }

    #[test]
    fn office_files_and_text_without_a_kind() {
        let w = world("office");
        let (app, alice) = (&w.app, &w.alice);
        // A tiny Word file: a zip with its document part.
        let f = std::fs::File::create(alice.home.join("letter.docx")).unwrap();
        let mut z = zip::ZipWriter::new(f);
        z.start_file("word/document.xml", zip::write::SimpleFileOptions::default()).unwrap();
        std::io::Write::write_all(&mut z, br#"<?xml version="1.0"?><w:document><w:body><w:p><w:r><w:t>Dear Riley,</w:t></w:r></w:p><w:p><w:r><w:t>the narwhal &amp; the </w:t></w:r><w:r><w:t>heron</w:t></w:r></w:p></w:body></w:document>"#).unwrap();
        z.finish().unwrap();
        std::fs::write(alice.home.join("README"), "a file without a kind, about a capybara\n").unwrap();
        std::fs::write(alice.home.join("blob"), b"capybara\0\x01\x02").unwrap();
        app.search.jobs.everything();
        catch_up(app);
        assert_eq!(hits(app, alice, &home(alice), "narwhal heron"), [("/letter.docx".to_string(), 0, "the narwhal & the heron".to_string())]);
        assert_eq!(paths(app, alice, &home(alice), "capybara"), ["/README"]);
        let ix = app.search.index.lock().unwrap();
        let stored = ix.docs.iter().flatten().find(|d| d.path.ends_with("letter.docx")).unwrap().stored;
        assert!(stored.is_some(), "the text of an office file is kept");
    }

    /// Only where Ghostscript is installed (it is in the image); elsewhere this test checks nothing.
    #[test]
    fn pdfs_through_ghostscript_when_it_is_there() {
        let found = Helpers::detect();
        if found.gs.is_none() {
            eprintln!("Ghostscript isn't here: PDFs not tried");
            return;
        }
        let mut w = world("pdf");
        w.app.found = found;
        let pdf = "%PDF-1.4\n1 0 obj<</Type/Catalog/Pages 2 0 R>>endobj\n2 0 obj<</Type/Pages/Kids[3 0 R]/Count 1>>endobj\n3 0 obj<</Type/Page/Parent 2 0 R/MediaBox[0 0 300 200]/Contents 4 0 R/Resources<</Font<</F1 5 0 R>>>>>>endobj\n4 0 obj<</Length 60>>stream\nBT /F1 18 Tf 20 100 Td (The aardvark sleeps) Tj ET\nendstream endobj\n5 0 obj<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>endobj\ntrailer<</Root 1 0 R>>\n%%EOF\n";
        std::fs::write(w.alice.home.join("Projects/note.pdf"), pdf).unwrap();
        w.app.search.jobs.everything();
        catch_up(&w.app);
        assert_eq!(hits(&w.app, &w.alice, &home(&w.alice), "aardvark"), [("/Projects/note.pdf".to_string(), 0, "The aardvark sleeps".to_string())]);
    }

    #[test]
    fn words_and_lines() {
        let mut v = Vec::new();
        words_of("Größe: 12 x_y a ÉCOLE", |w| v.push(w.to_string()));
        assert_eq!(v, ["größe", "12", "école"]);
        assert_eq!(wanted("rating:4 Plan-B"), ["plan"]);
        let mut out = String::new();
        xml_words("<a:p><a:t>one &lt;two&gt;</a:t></a:p><a:p><a:t>&#x41;&#66;</a:t></a:p>", &mut out);
        assert_eq!(out, "one <two>\nAB\n");
        assert_eq!(line_of("first\nsecond walrus\nwalrus carpenter\n", &["walrus".into(), "carp".into()]), Some((3, "walrus carpenter".into())));
        assert_eq!(line_of("walrus\n", &["walrus".into(), "carp".into()]), None);
    }

    #[test]
    fn settings_of_before_still_load() {
        let old: crate::store::ServerSettings = serde_json::from_str(r#"{"sharing":false,"helpers":{"gs":false}}"#).unwrap();
        assert!(old.search && !old.sharing && !old.helper_allowed("gs"));
        let op: AdminOp = serde_json::from_str(r#"{"SaveServer":{"sharing":true,"helpers":{}}}"#).unwrap();
        assert!(matches!(op, AdminOp::SaveServer(s) if s.search));
    }
}
