//! Encryption for what is already there: a check of every place (how many files are readable, encrypted,
//! of an earlier key, or can't be opened), "encrypt what is here now" and "decrypt everything here" for one
//! place, and moving everything to a new key. One piece of work at a time, in a thread of its own, file by
//! file: the new file is written beside the old one and put in its place, then the old one goes. It can be
//! stopped, and asked again: what is done is skipped.

use crate::accounts::{home_on_disk, Accounts, MountKind};
use crate::http::{json, problem, respond, Answer, App};
use crate::model::{self, OWN_DIR, SAVING_PREFIX};
use crate::sealed::{self, Keys, Standing};
use crate::store;
use fileflop_shared::encryption::{EncCounts, EncJob, EncOp, EncPart, EncPlace, EncWork, EncryptionInfo, KeyState};
use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};

/// A file being made by this work has this at the start of its name (hidden like every file being saved).
fn part_prefix() -> String {
    format!("{SAVING_PREFIX}convert-")
}

/// How many names of files that can't be opened are kept per place, for the page.
const STUCK_MOST: usize = 20;

#[derive(Default)]
pub struct Convert {
    state: Mutex<State>,
    wake: Condvar,
}

#[derive(Default)]
struct State {
    order: Option<EncOp>,
    job: Option<EncJob>,
    stop: bool,
    found: HashMap<String, (EncCounts, Vec<String>)>,
    /// What a check found in each part of a place (by the part's folder).
    parts: HashMap<PathBuf, EncCounts>,
    own: Option<EncCounts>,
    said: String,
    checked: Option<u64>,
    /// The last check looked at everything and found no file of an earlier key.
    clear: bool,
}

/// One place with files of people: Fileflop's own storage, a section, or a folder that was mounted.
#[derive(Clone)]
struct Spot {
    id: String,
    name: String,
    kind: &'static str,
    roots: Vec<PathBuf>,
    encrypt: bool,
    sealed: bool,
    away: bool,
    /// People's own files and the sections that are inside this place: (name, kind, folder).
    parts: Vec<(String, &'static str, PathBuf)>,
    /// Why its switch can't be changed on the page (the environment sets it); empty: it can.
    locked: String,
    /// FTP, S3 or SMB storage: no folder of the disk, nothing to walk.
    remote: bool,
    /// A section on a mounted folder: that mount (id, name).
    inside: Option<(String, String)>,
    /// Encrypted because of the place around it (its name), not by its own switch.
    by: String,
}

fn real(p: &Path) -> PathBuf {
    p.canonicalize().unwrap_or_else(|_| p.to_path_buf())
}

/// The folder of `parts` that `path` is in (the deepest), if any.
fn part_of<'a>(parts: &'a [(String, &'static str, PathBuf)], path: &Path) -> Option<&'a PathBuf> {
    parts.iter().map(|(_, _, folder)| folder).filter(|f| path.starts_with(f)).max_by_key(|f| f.components().count())
}

/// The id of the place that is every person's own folder.
const USERS: &str = "users";

/// Whether this person's folder can be looked at now (one that isn't made yet, where its storage is there, can).
fn home_reached(a: &Accounts, home: &Path) -> bool {
    let gone = a.mounts.iter().any(|m| m.kind == MountKind::Nfs && !m.nfs_source.is_empty() && home.starts_with(&m.folder) && !crate::nfs::is_connected(&m.folder));
    !gone && (home.is_dir() || home.parent().is_some_and(|p| p.is_dir()))
}

/// The people's folders inside `spot` that its work goes through too: those that now stand as `seal` says.
fn homes_along(a: &Accounts, spot: &Spot, seal: bool) -> Vec<PathBuf> {
    if spot.id == USERS {
        return Vec::new();
    }
    a.homes().filter(|h| a.encrypts_home(h) == seal).filter_map(|h| home_on_disk(h)).filter(|h| spot.roots.iter().any(|r| h.starts_with(r))).collect()
}

fn spots(a: &Accounts) -> Vec<Spot> {
    let own = [store::homes_dir(), store::sections_dir()];
    let in_own = |folder: &Path| own.iter().any(|o| real(folder).starts_with(real(o)));
    let mut v = vec![Spot { id: "own".into(), name: "Fileflop's own storage".into(), kind: "Own storage", roots: own.iter().filter(|d| d.is_dir()).map(|d| real(d)).collect(), encrypt: a.encrypt_own, sealed: a.sealed_own, away: false, parts: Vec::new(), locked: if a.own_from_env { format!("Set by the environment: {}", crate::env::ENCRYPT_FILES) } else { String::new() }, remote: false, inside: None, by: String::new() }];
    let locked = |id: &str| a.env.place(id).filter(|p| p.encrypt_said).map(|p| format!("Set by the environment: {}_ENCRYPT", p.var)).unwrap_or_default();
    // (A section kept in Fileflop's own storage belongs to it, unless it has a switch of its own.)
    for s in a.sections.iter().filter(|s| s.sealed || !in_own(&s.folder)) {
        let around = a.encrypts_around(&s.folder);
        v.push(Spot { id: format!("s:{}", s.id), name: s.name.clone(), kind: "Section", roots: vec![real(&s.folder)], encrypt: s.encrypt || around.is_some(), sealed: s.sealed, away: !s.folder.is_dir(), parts: Vec::new(), locked: locked(&s.id), remote: false, inside: a.mount_around(&s.folder), by: around.filter(|_| !s.encrypt).unwrap_or_default() });
    }
    for m in a.mounts.iter().filter(|m| matches!(m.kind, MountKind::Folder | MountKind::Nfs)) {
        let away = !m.folder.is_dir() || (m.kind == MountKind::Nfs && !m.nfs_source.is_empty() && !crate::nfs::is_connected(&m.folder));
        v.push(Spot { id: format!("m:{}", m.id), name: m.name.clone(), kind: "Storage", roots: vec![real(&m.folder)], encrypt: m.encrypt, sealed: m.sealed, away, parts: Vec::new(), locked: locked(&m.id), remote: false, inside: None, by: String::new() });
    }
    // People's own folders, wherever they are: one place with one switch. (Not those of a person in another's.)
    let homes: Vec<PathBuf> = a.homes().filter_map(|h| home_on_disk(h)).collect();
    let mut roots: Vec<PathBuf> = homes.iter().filter(|h| h.is_dir() && !homes.iter().any(|o| *h != o && h.starts_with(o))).cloned().collect();
    roots.sort();
    roots.dedup();
    let with: Vec<Option<String>> = a.users.iter().map(|u| a.home_goes_with(&u.home)).collect();
    let all_go = !with.is_empty() && with.iter().all(|w| w.is_some());
    let by = if all_go && !a.encrypt_users { with.into_iter().flatten().next().unwrap_or_default() } else { String::new() };
    let away = !a.users.is_empty() && a.users.iter().all(|u| !home_reached(a, &u.home));
    v.insert(0, Spot { id: USERS.into(), name: "Users".into(), kind: "Everyone", roots, encrypt: a.encrypt_users || all_go, sealed: a.sealed_users, away, parts: Vec::new(), locked: String::new(), remote: false, inside: None, by });
    // (Storage a member added themselves is never opened with the server's key: not here.)
    for m in a.mounts.iter().filter(|m| !matches!(m.kind, MountKind::Folder | MountKind::Nfs) && m.owner.is_empty()) {
        v.push(Spot { id: format!("m:{}", m.id), name: m.name.clone(), kind: "Storage", roots: Vec::new(), encrypt: m.encrypt, sealed: m.sealed, away: false, parts: Vec::new(), locked: locked(&m.id), remote: true, inside: None, by: String::new() });
    }
    // Whose files, and which sections are inside which place (the deepest place they are in).
    let mut people: Vec<(String, &'static str, PathBuf)> = a.users.iter().filter(|u| !u.waiting).map(|u| (if u.display.is_empty() { u.name.clone() } else { u.display.clone() }, "My files", home_on_disk(&u.home).unwrap_or_else(|| u.home.clone()))).collect();
    people.sort_by_key(|x| x.0.to_lowercase());
    for folder in a.left_homes.iter().filter_map(|h| home_on_disk(h)).filter(|h| h.is_dir()) {
        if !people.iter().any(|p| p.2 == folder) {
            people.push((folder.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(), "Former folder", folder));
        }
    }
    v[0].parts = people;
    let mut inside: Vec<(String, &'static str, PathBuf)> = Vec::new();
    inside.extend(a.sections.iter().filter(|s| !s.sealed && in_own(&s.folder)).map(|s| (s.name.clone(), "Section", real(&s.folder))));
    inside.sort_by(|x, y| (x.1, x.0.to_lowercase()).cmp(&(y.1, y.0.to_lowercase())));
    for part in inside {
        let at = v.iter().enumerate().filter(|(_, s)| s.id != USERS && s.roots.iter().any(|r| part.2.starts_with(r) && part.2 != *r)).max_by_key(|(_, s)| s.roots.iter().map(|r| r.components().count()).max().unwrap_or(0)).map(|(i, _)| i);
        if let Some(i) = at {
            v[i].parts.push(part);
        }
    }
    v
}

/// Encrypted storage that isn't a folder on the disk: a check can't say what is in it.
fn unchecked(a: &Accounts) -> Vec<String> {
    spots(a).into_iter().filter(|s| s.remote && (s.encrypt || s.sealed)).map(|s| s.name).collect()
}

/// Fileflop's own files that are kept encrypted when there is a key: single files, and folders with
/// everything below them. The accounts come first.
pub fn own_files(a: &Accounts) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let mut files: Vec<PathBuf> = store::accounts_path().into_iter().collect();
    // (Everything in the configuration but the mark of the key, which says which key this is.)
    let config = store::config_dir();
    for dir in [config.clone(), config.join("prefs")] {
        let mut here: Vec<PathBuf> = std::fs::read_dir(&dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "json") && p.file_name().is_some_and(|n| n != "encryption.json")).collect();
        here.sort();
        here.retain(|p| !files.contains(p));
        files.extend(here);
    }
    let places = a.users.iter().map(|u| u.home.clone()).chain(a.sections.iter().map(|s| s.folder.clone())).chain(a.mounts.iter().filter(|m| matches!(m.kind, MountKind::Folder | MountKind::Nfs)).map(|m| m.folder.clone()));
    for place in places {
        files.extend(["meta.json", "comments.json", "collections.json", "authors.json"].map(|f| place.join(OWN_DIR).join(f)));
    }
    (files, vec![store::pads_dir()].into_iter().chain(store::cache_path()).chain([store::index_dir()]).collect())
}

fn all_own(a: &Accounts) -> Vec<PathBuf> {
    let (mut files, folders) = own_files(a);
    let mut stack = folders;
    while let Some(d) = stack.pop() {
        for item in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            match std::fs::symlink_metadata(item.path()) {
                Ok(md) if md.is_dir() => stack.push(item.path()),
                Ok(md) if md.is_file() => files.push(item.path()),
                _ => {}
            }
        }
    }
    files.retain(|f| std::fs::symlink_metadata(f).map(|m| m.is_file()).unwrap_or(false));
    files
}

// ───────────────────────── walking a place ─────────────────────────

/// Why the work on a place ends before its last file.
enum Halt {
    Stopped,
    /// The place can't be read or written: said as it is.
    Place(String),
}

/// Every file of people below `root` (the trash too; not Fileflop's own files, not links, not the folders
/// that are another place), each given to `each`. Gives how many folders couldn't be read.
fn walk(root: &Path, others: &[PathBuf], tidy: bool, each: &mut dyn FnMut(&Path, &std::fs::Metadata) -> Result<(), Halt>) -> Result<u64, Halt> {
    let first = std::fs::read_dir(root).map_err(|e| Halt::Place(format!("The folder can't be read ({e}).")))?;
    let mut unread = 0;
    let mut stack: Vec<(PathBuf, Option<std::fs::ReadDir>)> = vec![(root.to_path_buf(), Some(first))];
    while let Some((dir, rd)) = stack.pop() {
        let Some(rd) = rd.or_else(|| std::fs::read_dir(&dir).ok()) else {
            unread += 1;
            continue;
        };
        for item in rd.flatten() {
            let path = item.path();
            let name = item.file_name().to_string_lossy().to_string();
            let Ok(md) = std::fs::symlink_metadata(&path) else { continue };
            if model::is_own(&name) {
                // (Of Fileflop's own folder only the trash holds people's files.)
                if name == OWN_DIR && path.join("trash").is_dir() {
                    stack.push((path.join("trash"), None));
                } else if tidy && md.is_file() && name.starts_with(&part_prefix()) {
                    // What a run that was killed left behind.
                    let _ = std::fs::remove_file(&path);
                }
                continue;
            }
            if md.is_dir() {
                if !others.contains(&path) {
                    stack.push((path, None));
                }
            } else if md.is_file() {
                each(&path, &md)?;
            }
        }
    }
    Ok(unread)
}

fn shown_in(root: &Path, path: &Path) -> String {
    model::shown_path(path).strip_prefix(root).map(|p| p.to_string_lossy().to_string()).unwrap_or_else(|_| model::shown_name(path))
}

/// What a check of one place finds.
#[derive(Default)]
struct Found {
    counts: EncCounts,
    stuck: Vec<String>,
    /// The marks of the other keys files here are encrypted with.
    marks: HashSet<String>,
    /// Those of them this server has the key of.
    opened: HashSet<String>,
    /// The same counts for each part of the place.
    parts: HashMap<PathBuf, EncCounts>,
    unread: u64,
}

fn check_spot(spot: &Spot, others: &[PathBuf], keys: &Keys, stop: &dyn Fn() -> bool) -> Result<Found, Halt> {
    let mut f = Found::default();
    for (_, _, folder) in &spot.parts {
        f.parts.insert(folder.clone(), EncCounts::default());
    }
    // (Files come folder by folder: the part of the last file is mostly the part of the next.)
    let mut last: Option<(PathBuf, Option<PathBuf>)> = None;
    for root in &spot.roots {
        f.unread += walk(root, others, false, &mut |path, _| {
            if stop() {
                return Err(Halt::Stopped);
            }
            let dir = path.parent().unwrap_or(root);
            if last.as_ref().is_none_or(|(d, _)| d != dir) {
                last = Some((dir.to_path_buf(), part_of(&spot.parts, dir).cloned()));
            }
            let mut none = EncCounts::default();
            let part = match last.as_ref().and_then(|(_, p)| p.as_ref()) {
                Some(p) => f.parts.get_mut(p).unwrap_or(&mut none),
                None => &mut none,
            };
            if !model::is_sealed_name(path) {
                f.counts.readable += 1;
                part.readable += 1;
                return Ok(());
            }
            match sealed::standing(path, keys) {
                Standing::Now => {
                    f.counts.encrypted += 1;
                    part.encrypted += 1;
                }
                Standing::Earlier(mark) => {
                    f.counts.earlier += 1;
                    part.earlier += 1;
                    f.marks.insert(sealed::mark_text(&mark));
                    f.opened.insert(sealed::mark_text(&mark));
                }
                other => {
                    if let Standing::NoKey(mark) = other {
                        f.marks.insert(sealed::mark_text(&mark));
                    }
                    f.counts.stuck += 1;
                    part.stuck += 1;
                    if f.stuck.len() < STUCK_MOST {
                        f.stuck.push(shown_in(root, path));
                    }
                }
            }
            Ok(())
        })?;
    }
    Ok(f)
}

fn check_own(files: &[PathBuf], keys: &Keys) -> (EncCounts, HashSet<String>, HashSet<String>) {
    let (mut c, mut marks, mut opened) = (EncCounts::default(), HashSet::new(), HashSet::new());
    for f in files {
        match sealed::standing(f, keys) {
            Standing::Plain => c.readable += 1,
            Standing::Now => c.encrypted += 1,
            Standing::Earlier(mark) => {
                c.earlier += 1;
                marks.insert(sealed::mark_text(&mark));
                opened.insert(sealed::mark_text(&mark));
            }
            Standing::NoKey(mark) => {
                c.stuck += 1;
                marks.insert(sealed::mark_text(&mark));
            }
            Standing::Broken | Standing::Unreadable => c.stuck += 1,
        }
    }
    (c, marks, opened)
}

// ───────────────────────── one file ─────────────────────────

/// What became of one file.
enum Did {
    Done,
    /// Left as it is, for a reason that passes or that a person must look at (it isn't a failure of the work).
    Left,
    Failed,
}

fn unchanged(path: &Path, md: &std::fs::Metadata) -> bool {
    std::fs::symlink_metadata(path).map(|now| now.len() == md.len() && now.modified().ok() == md.modified().ok()).unwrap_or(false)
}

/// Puts the finished file `part` at `to`, never over a file that is there. False: one is there.
fn put(part: &Path, to: &Path) -> std::io::Result<bool> {
    match std::fs::hard_link(part, to) {
        Ok(()) => {
            let _ = std::fs::remove_file(part);
            Ok(true)
        }
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            let _ = std::fs::remove_file(part);
            Ok(false)
        }
        // (Storage that knows no second name for a file.)
        Err(_) if to.symlink_metadata().is_ok() => {
            let _ = std::fs::remove_file(part);
            Ok(false)
        }
        Err(_) => std::fs::rename(part, to).map(|()| true),
    }
}

/// Copies `from` into `out`, telling apart what couldn't be read (this file's trouble) from what couldn't be
/// written (the place's: full, or gone).
fn pour(from: &mut dyn Read, out: &mut dyn Write) -> Result<Result<(), ()>, String> {
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = match from.read(&mut buf) {
            Ok(0) => return Ok(Ok(())),
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return Ok(Err(())),
        };
        out.write_all(&buf[..n]).map_err(|e| e.to_string())?;
    }
}

/// Makes the other kind of `path` beside it: sealed from readable (`seal`), or readable from sealed. The
/// file keeps its date. Nothing is done when the other kind is there already, or when the file changed
/// while it was read (a person saved it: it is found again at the next run).
fn turn(path: &Path, md: &std::fs::Metadata, seal: bool, keys: &Keys) -> Result<Did, Halt> {
    let Some(dir) = path.parent() else { return Ok(Did::Failed) };
    let name = path.file_name().unwrap_or_default().to_string_lossy().to_string();
    let to = if seal { dir.join(format!("{name}{}", sealed::ENDING)) } else { model::shown_path(path) };
    if to == path || to.symlink_metadata().is_ok() {
        return Ok(Did::Left);
    }
    let part = dir.join(format!("{}{}", part_prefix(), crate::accounts::new_id("c")));
    let full = |e: String| Halt::Place(format!("Nothing more can be written there ({e})."));
    let gone = |part: &Path| {
        let _ = std::fs::remove_file(part);
    };
    let file = if seal {
        let Ok(key) = keys.for_sealing() else { return Err(Halt::Place("This server has no key to encrypt with.".into())) };
        let Ok(mut from) = std::fs::File::open(path) else { return Ok(Did::Failed) };
        let out = std::fs::File::create(&part).map_err(|e| full(e.to_string()))?;
        let mut w = sealed::SealWriter::new(std::io::BufWriter::new(out), key).map_err(|e| full(e.to_string()))?;
        match pour(&mut from, &mut w) {
            Ok(Ok(())) => {}
            Ok(Err(())) => {
                gone(&part);
                return Ok(Did::Failed);
            }
            Err(e) => {
                gone(&part);
                return Err(full(e));
            }
        }
        w.finish().and_then(|b| b.into_inner().map_err(|e| e.into_error()))
    } else {
        let mut from = match sealed::open_path(path, keys) {
            Ok((r, _)) => r,
            Err(_) => return Ok(Did::Failed),
        };
        let mut out = std::fs::File::create(&part).map_err(|e| full(e.to_string()))?;
        match pour(&mut from, &mut out) {
            Ok(Ok(())) => {}
            Ok(Err(())) => {
                gone(&part);
                return Ok(Did::Failed);
            }
            Err(e) => {
                gone(&part);
                return Err(full(e));
            }
        }
        Ok(out)
    };
    let done = file.and_then(|f| {
        // (The file stays as closed or open to others as it was.)
        let _ = f.set_permissions(md.permissions());
        if let Ok(at) = md.modified() {
            let _ = f.set_modified(at);
        }
        f.sync_all()
    });
    if let Err(e) = done {
        gone(&part);
        return Err(full(e.to_string()));
    }
    if !unchanged(path, md) {
        gone(&part);
        return Ok(Did::Left);
    }
    match put(&part, &to) {
        Ok(true) => {}
        Ok(false) => return Ok(Did::Left),
        Err(e) => {
            gone(&part);
            return Err(full(e.to_string()));
        }
    }
    crate::thumbs::forget(path, store::cache_path().as_deref());
    if std::fs::remove_file(path).is_err() {
        // Both kinds are there now; the newer one is the file (they are as old: the sealed one).
        return Ok(Did::Failed);
    }
    Ok(Did::Done)
}

// ───────────────────────── the work ─────────────────────────

impl Convert {
    fn stopping(&self) -> bool {
        self.state.lock().unwrap().stop
    }

    fn at(&self, work: EncWork, place: &str) {
        let mut s = self.state.lock().unwrap();
        let (done, failed) = s.job.as_ref().map(|j| (j.done, j.failed)).unwrap_or_default();
        let total = s.job.as_ref().map(|j| j.total).unwrap_or(0);
        s.job = Some(EncJob { work, place: place.to_string(), done, total, failed, stopping: s.stop });
    }

    fn count(&self, did: &Did) {
        if let Some(j) = self.state.lock().unwrap().job.as_mut() {
            match did {
                Did::Done => j.done += 1,
                Did::Failed => j.failed += 1,
                Did::Left => {}
            }
        }
    }

    fn numbers(&self) -> (u64, u64) {
        self.state.lock().unwrap().job.as_ref().map(|j| (j.done, j.failed)).unwrap_or_default()
    }
}

/// "1 file", "12,345 files".
fn files(n: u64) -> String {
    if n == 1 {
        return "1 file".into();
    }
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    format!("{out} files")
}

/// Looks at everything. When all of it could be looked at, the earlier keys no file needs any more are no
/// longer noted as needed. Gives what to say.
fn check_all(app: &App, c: &Convert) -> Result<String, Halt> {
    let (spots, own, unchecked) = {
        let a = app.accounts.lock().unwrap();
        (spots(&a), all_own(&a), unchecked(&a))
    };
    let keys = sealed::server_keys();
    let roots: Vec<PathBuf> = spots.iter().flat_map(|s| s.roots.clone()).collect();
    let (mut marks, mut whole) = (HashSet::new(), unchecked.is_empty());
    let mut opened: HashSet<String> = HashSet::new();
    // What couldn't be looked at, for the sentence at the end.
    let mut not: Vec<String> = unchecked.iter().map(|n| format!("\"{n}\"")).collect();
    let mut found = HashMap::new();
    let mut parts: HashMap<PathBuf, EncCounts> = HashMap::new();
    for spot in &spots {
        if spot.remote {
            continue;
        }
        if spot.away {
            whole = false;
            not.push(format!("\"{}\" (not reachable)", spot.name));
            continue;
        }
        c.at(EncWork::Check, &spot.name);
        let others: Vec<PathBuf> = roots.iter().filter(|r| !spot.roots.contains(r)).cloned().collect();
        match check_spot(spot, &others, &keys, &|| c.stopping()) {
            Ok(f) => {
                if f.unread > 0 {
                    whole = false;
                    not.push(format!("some folders of \"{}\"", spot.name));
                }
                marks.extend(f.marks);
                opened.extend(f.opened);
                parts.extend(f.parts);
                found.insert(spot.id.clone(), (f.counts, f.stuck));
            }
            Err(Halt::Stopped) => return Err(Halt::Stopped),
            Err(Halt::Place(_)) => {
                whole = false;
                not.push(format!("\"{}\" (not readable)", spot.name));
            }
        }
    }
    c.at(EncWork::Check, "");
    let (own_counts, own_marks, own_opened) = check_own(&own, &keys);
    marks.extend(own_marks);
    opened.extend(own_opened);
    // The earlier keys still needed: those noted before, unless everything was looked at and no file of them
    // was found; and every earlier key a file was found of now (files can come back, from a backup).
    let config = store::config_dir();
    let noted = sealed::earlier_noted(&config);
    let mut still: Vec<String> = noted.iter().filter(|m| !whole || marks.contains(*m)).cloned().collect();
    let mut new: Vec<String> = opened.iter().filter(|m| !still.contains(m)).cloned().collect();
    new.sort();
    still.extend(new);
    if still != noted {
        sealed::note_earlier(&config, &still);
    }
    let mut s = c.state.lock().unwrap();
    s.clear = whole && still.is_empty();
    s.found = found;
    s.parts = parts;
    s.own = Some(own_counts);
    s.checked = Some(crate::http::now());
    Ok(if whole { "Everything was checked.".into() } else { format!("Checked, except {}.", not.join(", ")) })
}

/// Checks one place again, after work in it. Gives what was found.
fn check_one(c: &Convert, spot: &Spot, others: &[PathBuf]) -> Option<EncCounts> {
    let f = check_spot(spot, others, &sealed::server_keys(), &|| false).ok()?;
    let whole = f.unread == 0;
    let counts = f.counts;
    let mut s = c.state.lock().unwrap();
    s.parts.extend(f.parts);
    s.found.insert(spot.id.clone(), (f.counts, f.stuck));
    drop(s);
    whole.then_some(counts)
}

/// Checks the people's folders again after work in the storage they are in; when nothing encrypted is left there
/// and nothing encrypts them any more, they are ordinary folders again.
fn check_users(app: &App, c: &Convert) {
    let all = spots(&app.accounts.lock().unwrap());
    let Some(users) = all.iter().find(|s| s.id == USERS) else { return };
    let others: Vec<PathBuf> = all.iter().filter(|s| s.id != USERS).flat_map(|s| s.roots.clone()).collect();
    let none_left = check_one(c, users, &others).is_some_and(|l| l.encrypted + l.earlier + l.stuck == 0);
    let mut a = app.accounts.lock().unwrap();
    if none_left && a.sealed_users && !a.homes().any(|h| a.encrypts_home(h) || !home_reached(&a, h)) {
        a.sealed_users = false;
        a.left_homes.clear();
        let _ = a.save();
    }
}

fn turn_spot(app: &App, c: &Convert, place: &str, seal: bool) -> Result<String, Halt> {
    let (all, spot, homes) = {
        let a = app.accounts.lock().unwrap();
        let all = spots(&a);
        let Some(spot) = all.iter().find(|s| s.id == place).cloned() else { return Err(Halt::Place("That place isn't there any more.".into())) };
        let homes = homes_along(&a, &spot, seal);
        (all, spot, homes)
    };
    if spot.away || spot.remote {
        return Err(Halt::Place(format!("\"{}\" can't be reached now.", spot.name)));
    }
    // The sections and the people's folders inside a storage go along with it, unless their own switch says otherwise.
    let along = |s: &Spot| s.inside.as_ref().is_some_and(|(id, _)| format!("m:{id}") == spot.id) && s.encrypt == seal;
    let others: Vec<PathBuf> = all.iter().filter(|s| s.id != spot.id && !along(s)).flat_map(|s| s.roots.clone()).filter(|r| !homes.contains(r)).collect();
    let with: Vec<String> = all.iter().filter(|s| along(s)).filter_map(|s| s.id.strip_prefix("s:").map(str::to_string)).collect();
    let keys = sealed::server_keys();
    c.at(if seal { EncWork::Encrypt } else { EncWork::Decrypt }, &spot.name);
    let mut ended = Ok(());
    for root in &spot.roots {
        let r = walk(root, &others, true, &mut |path, md| {
            if c.stopping() {
                return Err(Halt::Stopped);
            }
            // (The folder decides, file by file: a place in this one can have its own switch.)
            let mine = match (model::is_sealed_name(path), model::sealing_of(path)) {
                (false, Some(true)) => seal,
                (true, Some(false)) => !seal,
                _ => false,
            };
            if mine {
                c.count(&turn(path, md, seal, &keys)?);
            }
            Ok(())
        });
        if let Err(e) = r {
            ended = Err(e);
            break;
        }
    }
    let (done, failed) = c.numbers();
    let left = check_one(c, &spot, &others);
    // Nothing encrypted is left where nothing is encrypted any more: the place is an ordinary one again.
    if !seal && ended.is_ok() && left.is_some_and(|l| l.encrypted + l.earlier + l.stuck == 0) {
        let mut a = app.accounts.lock().unwrap();
        // (People's folders that can't be reached now may still hold some.)
        let every_home = a.homes().all(|h| home_reached(&a, h));
        let cleared = match spot.id.split_once(':') {
            None if spot.id == USERS => !a.encrypt_users && every_home && std::mem::take(&mut a.sealed_users),
            None if !a.encrypt_own => std::mem::take(&mut a.sealed_own),
            Some(("s", id)) => a.sections.iter_mut().find(|s| s.id == id && !s.encrypt).map(|s| std::mem::take(&mut s.sealed)).unwrap_or(false),
            Some(("m", id)) => a.mounts.iter_mut().find(|m| m.id == id && !m.encrypt).map(|m| std::mem::take(&mut m.sealed)).unwrap_or(false),
            _ => false,
        };
        if cleared {
            if spot.id == USERS {
                a.left_homes.clear();
            }
            let id = spot.id.split_once(':').map(|(_, id)| id.to_string()).unwrap_or_default();
            // (And the sections inside that were decrypted with it.)
            for s in a.sections.iter_mut().filter(|s| with.contains(&s.id) && !s.encrypt) {
                s.sealed = false;
            }
            a.sealed_places.retain(|p| *p != id && !with.contains(p));
            let _ = a.save();
        }
    }
    // What was counted along with this place is counted for itself again.
    if !homes.is_empty() {
        check_users(app, c);
        let apart: Vec<PathBuf> = all.iter().filter(|s| s.id != spot.id).flat_map(|s| s.roots.clone()).collect();
        check_one(c, &spot, &apart);
    }
    app.search.jobs.everything();
    let what = if seal { "encrypted" } else { "decrypted" };
    let mut said = format!("{} {what} in \"{}\".", files(done), spot.name);
    if failed > 0 {
        said.push_str(&format!(" {} couldn't be and {} as {} were.", files(failed), if failed == 1 { "is" } else { "are" }, if failed == 1 { "it" } else { "they" }));
    }
    match ended {
        Ok(()) => Ok(said),
        Err(Halt::Stopped) => Ok(format!("Stopped. {said} The rest is as it was.")),
        Err(Halt::Place(e)) => Err(Halt::Place(format!("{said} Then it stopped: {e}"))),
    }
}

/// Moves everything to the key of now: Fileflop's own files first (the accounts before the rest), then the
/// files of every place that can be reached.
fn new_key(app: &App, c: &Convert) -> Result<String, Halt> {
    let (spots, own) = {
        let a = app.accounts.lock().unwrap();
        (spots(&a), all_own(&a))
    };
    let keys = sealed::server_keys();
    c.at(EncWork::NewKey, "");
    let one = |path: &Path| -> Result<(), Halt> {
        if c.stopping() {
            return Err(Halt::Stopped);
        }
        match sealed::rewrap(path, &keys) {
            Ok(true) => c.count(&Did::Done),
            Ok(false) => {}
            Err(_) => c.count(&Did::Failed),
        }
        Ok(())
    };
    let mut ended = own.iter().try_for_each(|f| one(f));
    // (A place that isn't marked itself but is inside one that is, is gone through with that one.)
    let roots: Vec<PathBuf> = spots.iter().filter(|s| s.sealed).flat_map(|s| s.roots.clone()).collect();
    for spot in spots.iter().filter(|s| !s.away && !s.remote && s.sealed) {
        if ended.is_err() {
            break;
        }
        c.at(EncWork::NewKey, &spot.name);
        let others: Vec<PathBuf> = roots.iter().filter(|r| !spot.roots.contains(r)).cloned().collect();
        for root in &spot.roots {
            // (A place that can't be read is found by the check that follows.)
            match walk(root, &others, false, &mut |path, _| if model::is_sealed_name(path) { one(path) } else { Ok(()) }) {
                Err(Halt::Stopped) => ended = Err(Halt::Stopped),
                _ => {}
            }
        }
    }
    let (done, failed) = c.numbers();
    let mut said = format!("{} moved to the new key.", files(done));
    if failed > 0 {
        said.push_str(&format!(" {} couldn't be.", files(failed)));
    }
    if matches!(ended, Err(Halt::Stopped)) {
        return Ok(format!("Stopped. {said}"));
    }
    check_all(app, c)?;
    Ok(said)
}

fn run(app: &App, c: &Convert, op: EncOp) {
    let r = match &op {
        EncOp::Check => check_all(app, c),
        EncOp::Encrypt { place } => turn_spot(app, c, place, true),
        EncOp::Decrypt { place } => turn_spot(app, c, place, false),
        EncOp::NewKey => new_key(app, c),
        EncOp::Stop | EncOp::Switch { .. } => Ok(String::new()),
    };
    let mut s = c.state.lock().unwrap();
    s.said = match r {
        Ok(said) => said,
        Err(Halt::Stopped) => "Stopped.".into(),
        Err(Halt::Place(e)) => e,
    };
    s.job = None;
    s.stop = false;
}

/// Starts the thread that does the work.
pub fn start(app: Arc<App>) {
    std::thread::spawn(move || loop {
        let op = {
            let c = &app.convert;
            let mut s = c.state.lock().unwrap();
            loop {
                if let Some(op) = s.order.take() {
                    break op;
                }
                s = c.wake.wait(s).unwrap();
            }
        };
        run(&app, &app.convert, op);
    });
}

/// Does what was asked, in this thread (for tests: without the thread).
#[cfg(test)]
pub fn catch_up(app: &App) {
    let op = app.convert.state.lock().unwrap().order.take();
    if let Some(op) = op {
        run(app, &app.convert, op);
    }
}

// ───────────────────────── asked by the page ─────────────────────────

pub fn info(app: &App) -> EncryptionInfo {
    let a = app.accounts.lock().unwrap();
    let keys = sealed::server_keys();
    let noted = sealed::earlier_noted(&store::config_dir());
    let s = app.convert.state.lock().unwrap();
    EncryptionInfo {
        key: match keys.state() {
            (false, _) => KeyState::None,
            (true, true) => KeyState::Wrong,
            (true, false) => KeyState::Given,
        },
        earlier_given: keys.has_earlier(),
        earlier_needed: !noted.is_empty(),
        earlier_clear: s.clear && noted.is_empty(),
        earlier_missing: noted.iter().any(|m| !keys.has_mark(m)),
        places: spots(&a)
            .into_iter()
            .map(|p| {
                let (counts, stuck) = s.found.get(&p.id).cloned().map(|(c, n)| (Some(c), n)).unwrap_or_default();
                let checked = counts.is_some() && !p.away;
                let parts = p.parts.iter().map(|(name, kind, folder)| EncPart { name: name.clone(), kind: (*kind).into(), by: if p.id == USERS && !a.encrypt_users { a.home_goes_with(folder).unwrap_or_default() } else { String::new() }, counts: s.parts.get(folder).copied().filter(|_| checked) }).collect();
                EncPlace { id: p.id, name: p.name, kind: p.kind.into(), encrypt: p.encrypt, was: p.sealed && !p.encrypt, away: p.away, locked: p.locked, remote: p.remote, inside: p.inside.map(|(_, name)| name).unwrap_or_default(), by: p.by, counts: counts.filter(|_| !p.away && !p.remote), stuck, parts }
            })
            .collect(),
        own: s.own,
        job: s.job.clone().map(|mut j| {
            j.stopping = s.stop;
            j
        }),
        said: s.said.clone(),
        checked: s.checked,
    }
}

/// The name of a place of this page, for the log.
pub fn name_of(a: &Accounts, id: &str) -> String {
    spots(a).into_iter().find(|s| s.id == id).map(|s| s.name).unwrap_or_default()
}

pub fn state(req: tiny_http::Request, app: &App, user: &crate::accounts::User) {
    if !user.is_admin() {
        return respond(req, problem(403, "You may not do that."));
    }
    respond(req, json(&info(app)));
}

/// The control panel's asks. Work is only begun when none is going on.
pub(crate) fn admin(app: &App, op: &EncOp) -> Result<(), Answer> {
    let c = &app.convert;
    let no = |text: &str| problem(400, text);
    if *op == EncOp::Stop {
        let mut s = c.state.lock().unwrap();
        s.stop = s.job.is_some() || s.order.is_some();
        return Ok(());
    }
    let place = |id: &str| spots(&app.accounts.lock().unwrap()).into_iter().find(|s| s.id == id).ok_or_else(|| no("That place isn't there any more."));
    if let EncOp::Switch { place: id, on } = op {
        let p = place(id)?;
        if !p.locked.is_empty() {
            return Err(no(&format!("{}. It can't be changed here.", p.locked)));
        }
        if !p.by.is_empty() {
            return Err(no(&format!("It is inside \"{}\", which is encrypted. Switch it there.", p.by)));
        }
        if *on && !sealed::own_can_seal() {
            return Err(no("This server has no key to encrypt with."));
        }
        if c.state.lock().unwrap().job.is_some() {
            return Err(problem(409, "Work on encryption is going on. Wait for it, or stop it."));
        }
        let mut a = app.accounts.lock().unwrap();
        // (Once on, the place is known to hold encrypted files, also when it is switched off again.)
        let done = match id.split_once(':') {
            None if id == USERS => {
                a.encrypt_users = *on;
                a.sealed_users |= *on;
                true
            }
            None => {
                a.encrypt_own = *on;
                a.sealed_own |= *on;
                true
            }
            Some(("s", sid)) => a.sections.iter_mut().find(|s| s.id == sid).map(|s| (s.encrypt, s.sealed) = (*on, s.sealed || *on)).is_some(),
            Some((_, mid)) => a.mounts.iter_mut().find(|m| m.id == mid).map(|m| (m.encrypt, m.sealed) = (*on, m.sealed || *on)).is_some(),
        };
        if !done {
            return Err(no("That place isn't there any more."));
        }
        // A place the environment makes anew at every start: the switch is kept apart.
        if let Some((_, pid)) = id.split_once(':') {
            a.encrypt_places.retain(|x| x != pid);
            if *on && a.env.place(pid).is_some() {
                a.encrypt_places.push(pid.to_string());
            }
        }
        a.remember_sealed();
        a.save().map_err(|e| problem(500, &format!("The accounts couldn't be saved: {e}")))?;
        drop(a);
        // On: what is there now is encrypted too. Off: it is made readable again. (Not where the files can't
        // be gone through from here.)
        // (Nor where the place around it still encrypts it.)
        if p.remote || p.away || (!*on && place(id)?.encrypt) {
            return Ok(());
        }
        return admin(app, &if *on { EncOp::Encrypt { place: id.clone() } } else { EncOp::Decrypt { place: id.clone() } });
    }
    match op {
        EncOp::Encrypt { place: id } => {
            let p = place(id)?;
            if !p.encrypt {
                return Err(no("New files aren't encrypted in this place. Switch that on first."));
            }
            if !sealed::own_can_seal() {
                return Err(no("This server has no key to encrypt with."));
            }
            if p.away {
                return Err(no("This place can't be reached now."));
            }
        }
        EncOp::Decrypt { place: id } => {
            let p = place(id)?;
            if p.encrypt {
                return Err(no("New files are encrypted in this place. Switch that off first."));
            }
            if p.away {
                return Err(no("This place can't be reached now."));
            }
        }
        EncOp::NewKey if !sealed::own_can_seal() => return Err(no("This server has no key to encrypt with.")),
        _ => {}
    }
    let with_homes = match op {
        EncOp::Encrypt { place: id } | EncOp::Decrypt { place: id } => {
            let p = place(id)?;
            !homes_along(&app.accounts.lock().unwrap(), &p, matches!(op, EncOp::Encrypt { .. })).is_empty()
        }
        _ => false,
    };
    let mut s = c.state.lock().unwrap();
    if s.job.is_some() || s.order.is_some() {
        return Err(problem(409, "Other work on encryption is going on. Wait for it, or stop it."));
    }
    let work = match op {
        EncOp::Encrypt { .. } => EncWork::Encrypt,
        EncOp::Decrypt { .. } => EncWork::Decrypt,
        EncOp::NewKey => EncWork::NewKey,
        _ => EncWork::Check,
    };
    // (With people's folders gone through as well, how many files there are in all isn't worked out.)
    let of = |id: &str| s.found.get(id).map(|(c, _)| c).filter(|_| !with_homes);
    let total = match op {
        EncOp::Encrypt { place } => of(place).map(|c| c.readable),
        EncOp::Decrypt { place } => of(place).map(|c| c.encrypted + c.earlier),
        _ => None,
    };
    s.job = Some(EncJob { work, place: String::new(), done: 0, total: total.unwrap_or(0), failed: 0, stopping: false });
    s.stop = false;
    s.said.clear();
    s.order = Some(op.clone());
    c.wake.notify_all();
    Ok(())
}

/// One sentence for the foot of the side list about encryption in a person's place (`GET /api/room`): work on it
/// going on now, or, where new files are encrypted, files of before that the last check found readable there.
/// Empty: nothing more to say. `spot`: the place of the Encryption page it belongs to ("s:<id>", "m:<id>", "own",
/// or people's own files); `folders`: the place's folder as the check names a part of a place (a person's own
/// files, a section kept in Fileflop's own storage); `in_own`: it is in Fileflop's own storage. Never walks anything.
pub fn note_for(c: &Convert, spot: &str, folders: &[PathBuf], in_own: bool, encrypted: bool) -> String {
    let s = c.state.lock().unwrap();
    if let Some(j) = &s.job {
        if j.place == spot || (spot == USERS && in_own && j.place == "own") {
            let of = if j.total > 0 { format!(" ({} of {} done)", j.done, j.total) } else { String::new() };
            match j.work {
                EncWork::Encrypt => return format!("The files that were here before are being encrypted now{of}."),
                EncWork::Decrypt => return format!("The files here are being decrypted now{of}."),
                EncWork::NewKey => return format!("The files here are being moved to a new key now{of}."),
                EncWork::Check => {}
            }
        }
    }
    if !encrypted {
        return String::new();
    }
    // (A part of a place by its own count; a place of its own by the place's.)
    let part = folders.iter().find_map(|f| s.parts.get(f));
    let readable = part.or_else(|| if spot == USERS || spot == "own" { None } else { s.found.get(spot).map(|f| &f.0) }).map(|c| c.readable).unwrap_or(0);
    match readable {
        0 => String::new(),
        1 => "New files are encrypted, but 1 file that was here before isn't yet.".into(),
        n => format!("New files are encrypted, but {n} files that were here before aren't yet."),
    }
}

/// The id of people's own files on the Encryption page.
pub const PEOPLE: &str = USERS;

#[cfg(test)]
mod note_tests {
    use super::*;

    #[test]
    fn the_side_list_is_told_what_is_true_about_encryption_there() {
        let c = Convert::default();
        let team = PathBuf::from("/srv/team");
        assert_eq!(note_for(&c, "s:team", &[team.clone()], false, true), "");
        // Work going on there, whatever the switch says now.
        c.state.lock().unwrap().job = Some(EncJob { work: EncWork::Encrypt, place: "s:team".into(), done: 120, total: 800, failed: 0, stopping: false });
        assert_eq!(note_for(&c, "s:team", &[], false, true), "The files that were here before are being encrypted now (120 of 800 done).");
        assert_eq!(note_for(&c, "s:other", &[], false, true), "", "not elsewhere");
        // People's own files in Fileflop's own storage: work on the whole of it is work on them.
        c.state.lock().unwrap().job = Some(EncJob { work: EncWork::Decrypt, place: "own".into(), done: 0, total: 0, failed: 0, stopping: false });
        assert_eq!(note_for(&c, USERS, &[], true, false), "The files here are being decrypted now.");
        assert_eq!(note_for(&c, USERS, &[], false, false), "", "not when they are kept elsewhere");
        c.state.lock().unwrap().job = None;
        // What the last check found readable: by the place, or by the part of one.
        c.state.lock().unwrap().found.insert("s:team".into(), (EncCounts { readable: 3, ..Default::default() }, Vec::new()));
        assert_eq!(note_for(&c, "s:team", &[team.clone()], false, true), "New files are encrypted, but 3 files that were here before aren't yet.");
        assert_eq!(note_for(&c, "s:team", &[team], false, false), "", "said only where new files are encrypted");
        let home = PathBuf::from("/data/homes/u1");
        c.state.lock().unwrap().parts.insert(home.clone(), EncCounts { readable: 1, ..Default::default() });
        assert_eq!(note_for(&c, USERS, &[PathBuf::from("/elsewhere"), home], true, true), "New files are encrypted, but 1 file that was here before isn't yet.");
    }
}
