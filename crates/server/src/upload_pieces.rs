//! Uploads in pieces that go on where they stopped (plan 051). A file bigger than `pieces::FROM` goes up in
//! pieces: `POST /api/upload/start` gives an upload id and what the server has of it (the same one again for
//! the same person, place, folder, name, size and time changed: that is the resume, also after a reload or
//! another day), `piece?id=&at=` adds bytes only at the end of what is there (else 409 with what is there),
//! `finish?id=` puts the file in place as an upload does, `drop?id=` forgets it.
//!
//! The unfinished bytes are kept in Fileflop's own folder `<data>/parts/<person>/<id>`, with a note beside it
//! (`<id>.json`: place, folder, name, size, changed, started), never in a home or a section, so they are never
//! listed, searched, shared or synced. For an encrypted place each piece is sealed independently before its offset is committed.
//! The final file is assembled as a stream. Every route checks the place, the upload right and the folder as an upload does, at the start
//! and again at the finish. An id is one person's: another's is answered as one that isn't there. What is
//! held counts against the place's quota and the disk. At most `MOST_EACH` per person; untouched for
//! `UNTOUCHED` they are removed (at the start of the server and every hour).

use crate::accounts::User;
use crate::api::{self, bad, gone, reply};
use crate::http::{self, problem, Answer, App};
use fileflop_shared::api::OpResult;
use fileflop_shared::pieces::Held;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};
use tiny_http::Request;

/// Unfinished uploads one person may have; beyond, the oldest goes.
const MOST_EACH: usize = 20;
/// An unfinished upload untouched this long is removed.
pub const UNTOUCHED: Duration = Duration::from_secs(3 * 24 * 60 * 60);
/// A piece that brought nothing for this long may be taken over by a new one for the same upload (a connection
/// that broke without the server hearing of it would otherwise hold it for good).
#[cfg(not(test))]
const STALLED: Duration = Duration::from_secs(20);
#[cfg(test)]
pub(crate) const STALLED: Duration = Duration::from_secs(2);
/// What a finish answered is said again when it is asked again this long after (its answer was lost).
const REMEMBERED: Duration = Duration::from_secs(60 * 60);
/// A file being encrypted in the parts folder that hasn't grown for this long is what a stopped server left.
const SEALING_LEFT: Duration = Duration::from_secs(10 * 60);

const TOO_MUCH: &str = "That is more than the size the upload started with.";
const STILL_COMING: &str = "The last piece of that file is still arriving. Try again in a moment.";
const STILL_FINISHING: &str = "That file is still being put in place. Try again in a moment.";
const NO_DISK: &str = "The server's disk has no room for that.";

/// The note kept beside the bytes of an unfinished upload.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Note {
    #[serde(default)]
    root: String,
    #[serde(default)]
    dir: String,
    #[serde(default)]
    name: String,
    /// The folders inside the place's folder it goes into, for a file of a folder uploaded ("Trip/Day 1").
    #[serde(default)]
    sub: String,
    #[serde(default)]
    size: u64,
    /// When the file was last changed on the person's computer (milliseconds, as the browser says).
    #[serde(default)]
    changed: u64,
    /// When it was started, in nanoseconds since 1970 (the oldest goes first beyond `MOST_EACH`).
    #[serde(default)]
    started: u128,
    /// The page wants no notes in the finish's answer (as `notes=no` of an upload).
    #[serde(default)]
    no_notes: bool,
    #[serde(default)]
    digest: String,
    #[serde(default)]
    sealed: bool,
}

/// What `start` is asked: where, what, how big.
#[derive(Clone, Debug, Default)]
pub(crate) struct Ask {
    pub root: String,
    pub dir: String,
    pub name: String,
    pub sub: String,
    pub size: u64,
    pub changed: u64,
    pub no_notes: bool,
    pub digest: String,
}

// ───────────────────────── where they are kept ─────────────────────────

/// The person's folder of unfinished uploads. (Ids of people are Fileflop's own; anything else is refused.)
fn person_dir(user: &User) -> Result<PathBuf, Answer> {
    let ok = !user.id.is_empty() && user.id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    if !ok {
        return Err(problem(500, "The server has no room to work."));
    }
    Ok(crate::store::parts_dir().join(&user.id))
}

/// An id as `new_id` makes them; nothing else ever becomes part of a path.
fn valid_id(id: &str) -> bool {
    id.len() == crate::share::TOKEN_LENGTH && id.chars().all(|c| c.is_ascii_alphanumeric())
}

fn new_id() -> String {
    crate::share::new_token()
}

fn note_path(dir: &Path, id: &str) -> PathBuf {
    dir.join(format!("{id}.json"))
}

fn read_note(dir: &Path, id: &str) -> Option<Note> {
    let path = note_path(dir, id);
    path.is_file().then(|| crate::store::own_json::<Note>(&path).ok()).flatten()
}

/// The bytes there are of an upload.
fn have_of(dir: &Path, id: &str) -> Option<u64> {
    let part = dir.join(id);
    let md = part.metadata().ok()?;
    if md.is_dir() {
        return crate::store::own_json::<u64>(&part.join("offset")).ok();
    }
    md.is_file().then_some(md.len())
}

/// Every unfinished upload of a person, with its note.
fn all_of(dir: &Path) -> Vec<(String, Note)> {
    let Ok(rd) = std::fs::read_dir(dir) else { return Vec::new() };
    rd.flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            let id = name.strip_suffix(".json").filter(|id| valid_id(id))?.to_string();
            let note = read_note(dir, &id)?;
            Some((id, note))
        })
        .collect()
}

mod reservations;
use reservations::held_for;

fn remove(dir: &Path, id: &str) {
    let _ = std::fs::remove_file(dir.join(id));
    let _ = std::fs::remove_dir_all(dir.join(id));
    let _ = std::fs::remove_file(note_path(dir, id));
    let _ = std::fs::remove_file(dir.join(format!("{id}.sealing")));
    reservations::removed(dir, id);
}

// ───────────────────────── one at a time per upload ─────────────────────────

/// Who works on an upload now: the bytes of one piece at a time, or its finish.
#[derive(Default)]
struct Slot {
    /// Counts up whenever another takes over; one whose count is old writes nothing more.
    turn: u64,
    working: bool,
    /// The one working puts the file in place: it is never taken over (asked again meanwhile, it waits).
    finishing: bool,
    /// When the one working last moved on.
    moved: Option<Instant>,
}

type Slots = Mutex<HashMap<String, Arc<Mutex<Slot>>>>;
static SLOTS: std::sync::LazyLock<Slots> = std::sync::LazyLock::new(Default::default);
// Disk is the normal replay path. Only retain a bounded fallback when a receipt write fails.
// Neither path may replay folder metadata after access changes.
const MAX_FAILED_RECEIPTS: usize = 256;
static FAILED_RECEIPTS: Mutex<VecDeque<(String, Instant, OpResult)>> = Mutex::new(VecDeque::new());

fn key(user: &User, id: &str) -> String {
    format!("{}/{id}", user.id)
}

fn slot(key: &str) -> Arc<Mutex<Slot>> {
    SLOTS.lock().unwrap_or_else(|e| e.into_inner()).entry(key.to_string()).or_default().clone()
}

/// The upload is being worked on, and moved on lately.
fn busy(key: &str) -> bool {
    let s = SLOTS.lock().unwrap_or_else(|e| e.into_inner()).get(key).cloned();
    s.is_some_and(|s| {
        let s = s.lock().unwrap_or_else(|e| e.into_inner());
        s.working && (s.finishing || s.moved.is_some_and(|m| m.elapsed() < STALLED))
    })
}

/// A turn at working on the upload; given back when dropped. Refused while another works on it and moves on,
/// or puts it in place; a piece that stalled is taken over.
pub(crate) struct Turn {
    slot: Arc<Mutex<Slot>>,
    turn: u64,
}

impl Turn {
    pub(crate) fn take(key: &str, finishing: bool) -> Result<Turn, Answer> {
        let slot = slot(key);
        let turn = {
            let mut s = slot.lock().unwrap_or_else(|e| e.into_inner());
            if s.working && (s.finishing || s.moved.is_some_and(|m| m.elapsed() < STALLED)) {
                return Err(problem(503, if s.finishing { STILL_FINISHING } else { STILL_COMING }).with_header(crate::share::header("Retry-After", "5")));
            }
            s.turn += 1;
            s.working = true;
            s.finishing = finishing;
            s.moved = Some(Instant::now());
            s.turn
        };
        Ok(Turn { slot, turn })
    }

    /// Does `f` while this is still the turn (nobody took over); false: it isn't any more.
    fn while_mine(&self, f: impl FnOnce()) -> bool {
        let mut s = self.slot.lock().unwrap_or_else(|e| e.into_inner());
        if s.turn != self.turn {
            return false;
        }
        f();
        s.moved = Some(Instant::now());
        true
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        let mut s = self.slot.lock().unwrap_or_else(|e| e.into_inner());
        if s.turn == self.turn {
            s.working = false;
            s.finishing = false;
        }
    }
}

/// Whoever works on the upload stops writing (it was dropped).
fn stop_working(key: &str) {
    if let Some(s) = SLOTS.lock().unwrap_or_else(|e| e.into_inner()).remove(key) {
        s.lock().unwrap_or_else(|e| e.into_inner()).turn += 1;
    }
}

// ───────────────────────── room ─────────────────────────

/// Refuses when `adding` more bytes (with what the person holds in other unfinished uploads into the same place)
/// don't fit in the place's quota, or on the disk of the parts folder.
fn room_for(app: &App, p: &api::Place, others: u64, total: u64, adding: u64) -> Result<(), Answer> {
    if let Some((left, limit)) = api::room_for_upload(app, p, Some(total.saturating_add(others)))? {
        if total.saturating_add(others) > left {
            return Err(api::no_room(p, left.saturating_sub(others), limit));
        }
    }
    if crate::store::disk_of(&crate::store::parts_dir()).is_some_and(|d| adding > d.free) {
        return Err(problem(507, NO_DISK));
    }
    Ok(())
}

// ───────────────────────── the four routes ─────────────────────────

fn held_answer(status: u16, held: &Held) -> Answer {
    http::json(held).with_status_code(status)
}

fn q(req: &Request, name: &str) -> String {
    http::query(req, name).unwrap_or_default()
}

fn number(req: &Request, name: &str) -> Result<u64, Answer> {
    q(req, name).trim().parse().map_err(|_| bad(format!("The request didn't say its {name}.")))
}

pub fn start(req: Request, app: &App, user: &User) {
    let r = (|| {
        let ask = Ask { digest: q(&req, "sha256"), root: q(&req, "root"), dir: q(&req, "dir"), name: q(&req, "name"), sub: q(&req, "sub"), size: number(&req, "size")?, changed: q(&req, "changed").parse().unwrap_or(0), no_notes: q(&req, "notes") == "no" };
        if !q(&req, "into").is_empty() {
            return Err(bad("Pasted files go up in one piece."));
        }
        begin(app, user, ask)
    })();
    reply(req, r);
}

/// Starts an upload in pieces, or finds the one of before: its id and what the server has.
pub(crate) fn begin(app: &App, user: &User, ask: Ask) -> Result<Held, Answer> {
    // A file of a folder uploaded: behind the switch for folders (control.rs).
    crate::control::gate(app, "upload", &ask.sub)?;
    let (p, top) = api::upload_target(app, user, &ask.root, &ask.dir, &ask.name)?;
    // (The folders inside are made at the finish; their names are checked now.)
    for part in ask.sub.split('/').filter(|s| !s.trim().is_empty()) {
        crate::ops::valid_name(part).map_err(bad)?;
        crate::ops::allowed_at(&top.join(part.trim())).map_err(bad)?;
    }
    let mut shown = top.clone();
    for part in ask.sub.split('/').filter(|s| !s.trim().is_empty()) {
        shown.push(part.trim());
    }
    // Asked before anything arrives: a name that can't be there, or an encrypted place without a key.
    let like = crate::sealed::target(&shown.join(ask.name.trim())).map_err(bad)?;
    let sealed = crate::model::is_sealed_name(&like);
    if !ask.digest.is_empty() && (ask.digest.len() != 64 || !ask.digest.bytes().all(|c| c.is_ascii_hexdigit())) {
        return Err(bad("Invalid SHA-256 digest."));
    }
    let dir = person_dir(user)?;
    let all = reservations::starting(&dir);
    let same = all.iter().find(|(_, n)| n.root == ask.root && n.dir == ask.dir && n.name == ask.name && n.sub == ask.sub && n.size == ask.size && n.changed == ask.changed && n.digest == ask.digest && n.sealed == sealed);
    if let Some((id, _)) = same {
        if let Some(have) = have_of(&dir, id) {
            room_for(app, &p, held_for(&dir, &ask.root, id), ask.size, ask.size.saturating_sub(have))?;
            if have > 0 { crate::performance::RESUMES.fetch_add(1, std::sync::atomic::Ordering::Relaxed); }
            return Ok(Held { id: id.clone(), have });
        }
    }
    room_for(app, &p, held_for(&dir, &ask.root, ""), ask.size, ask.size)?;
    // At most so many at once: the oldest goes.
    let mut all = all;
    all.sort_by_key(|(_, n)| n.started);
    while all.len() >= MOST_EACH {
        let (id, _) = all.remove(0);
        stop_working(&key(user, &id));
        remove(&dir, &id);
    }
    let room = |e: std::io::Error| problem(500, &format!("The server has no room to work: {e}"));
    std::fs::create_dir_all(&dir).map_err(room)?;
    let id = new_id();
    if !valid_id(&id) { return Err(problem(500, "Could not allocate an upload ID.")); }
    if sealed {
        std::fs::create_dir(dir.join(&id)).map_err(room)?;
    } else {
        std::fs::File::create_new(dir.join(&id)).map_err(room)?;
    }
    let note = Note { sealed, digest: ask.digest, root: ask.root, dir: ask.dir, name: ask.name, sub: ask.sub, size: ask.size, changed: ask.changed, started: SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0), no_notes: ask.no_notes };
    if let Err(e) = crate::store::write_own_json(&note_path(&dir, &id), &note) {
        remove(&dir, &id);
        return Err(problem(500, &format!("The server has no room to work: {e}")));
    }
    Ok(Held { id, have: 0 })
}

pub fn piece(mut req: Request, app: &App, user: &User) {
    let r = (|| {
        let (id, at) = (q(&req, "id"), number(&req, "at")?);
        let said = req.body_length().map(|n| n as u64);
        let mut transfer = crate::performance::UPLOAD.start();
        let held = add(app, user, &id, at, said, req.as_reader())?;
        transfer.bytes = held.have.saturating_sub(at);
        transfer.complete = true;
        Ok(held)
    })();
    match r {
        Ok(held) => crate::http::respond(req, http::json(&held)),
        Err(a) => crate::http::respond(req, a),
    }
}

/// Adds the bytes of a piece at `at`, which must be where what is there ends. What arrives of a piece that
/// breaks off is kept: the page asks `start` what is there and goes on from it.
pub(crate) fn add(app: &App, user: &User, id: &str, at: u64, said: Option<u64>, body: &mut dyn Read) -> Result<Held, Answer> {
    let dir = person_dir(user)?;
    if !valid_id(id) {
        return Err(gone());
    }
    let note = read_note(&dir, id).ok_or_else(gone)?;
    crate::control::gate(app, "upload", &note.sub)?;
    let turn = Turn::take(&key(user, id), false)?;
    let have = have_of(&dir, id).ok_or_else(gone)?;
    if at != have {
        return Err(held_answer(409, &Held { id: id.into(), have }));
    }
    let left = note.size.saturating_sub(have);
    if said.is_some_and(|n| n > left) {
        return Err(bad(TOO_MUCH));
    }
    // Still the person's place, and still allowed (an admin may have taken the right away meanwhile).
    let (p, top) = api::upload_target(app, user, &note.root, &note.dir, &note.name)?;
    let like = crate::sealed::target(&top.join(note.name.trim())).map_err(bad)?;
    if crate::model::is_sealed_name(&like) != note.sealed {
        return Err(problem(422, "Encryption settings changed. Restart the upload."));
    }
    let coming = said.unwrap_or(left);
    let total = have.saturating_add(coming);
    let _piece = reservations::reserve(&dir, &note.root, id, total, &turn, |others| room_for(app, &p, others, total, coming))?;
    let room = |e: std::io::Error| problem(500, &format!("The server has no room to work: {e}"));
    if note.sealed {
        let folder = dir.join(id);
        let tmp = folder.join(format!("pending-{}", turn.turn));
        let result = (|| {
            let mut out = crate::sealed::create(&tmp, &like).map_err(|e| problem(500, &e))?;
            let mut take = body.take(coming.saturating_add(1));
            let mut buffer = vec![0; 256 * 1024];
            let mut got = 0;
            loop {
                let n = take.read(&mut buffer).map_err(|_| bad("The piece was interrupted."))?;
                if n == 0 { break; }
                got += n as u64;
                if got > coming { return Err(bad(TOO_MUCH)); }
                if !turn.while_mine(|| {}) { return Err(gone()); }
                out.write_all(&buffer[..n]).map_err(room)?;
            }
            if said.is_some_and(|s| s != got) { return Err(bad("The piece was interrupted.")); }
            out.finish_kept().map_err(room)?;
            let mut committed = Ok(());
            if !turn.while_mine(|| {
                committed = std::fs::rename(&tmp, folder.join(at.to_string())).map_err(room)
                    .and_then(|_| crate::store::write_own_json(&folder.join("offset"), &(at + got)).map_err(|e| problem(500, &e)));
            }) { return Err(gone()); }
            committed?;
            Ok(Held { id: id.into(), have: at + got })
        })();
        let _ = std::fs::remove_file(tmp);
        return result;
    }
    let mut f = std::fs::OpenOptions::new().append(true).open(dir.join(id)).map_err(|_| gone())?;
    let mut buf = vec![0u8; 256 * 1024];
    let mut got = 0u64;
    let mut broke = false;
    loop {
        let n = match body.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => {
                broke = true;
                break;
            }
        };
        if got + n as u64 > coming {
            // (Never past the size promised: what fits is kept, the rest refused.)
            let fits = (coming - got) as usize;
            let mut failed = None;
            if !turn.while_mine(|| failed = f.write_all(&buf[..fits]).err()) {
                return Err(gone());
            }
            if let Some(e) = failed {
                return Err(room(e));
            }
            return Err(bad(TOO_MUCH));
        }
        let mut failed = None;
        // (Another took the upload over meanwhile, or it was dropped: nothing more is written.)
        if !turn.while_mine(|| failed = f.write_all(&buf[..n]).err()) {
            return Err(gone());
        }
        if let Some(e) = failed {
            return Err(room(e));
        }
        got += n as u64;
    }
    let have = have_of(&dir, id).ok_or_else(gone)?;
    if broke || said.is_some_and(|n| n != got) {
        return Err(bad("The piece didn't arrive whole. What arrived of it is kept."));
    }
    Ok(Held { id: id.into(), have })
}

pub fn finish(req: Request, app: &App, user: &User) {
    let page = http::page_of(&req);
    let r = end(app, user, &q(&req, "id"), &page);
    reply(req, r);
}

/// Puts the whole file in place, as an upload is: the same checks again (the place, the right, the folder after
/// links, the name), a free name when the name is taken, encrypted where the place is, the quota, the news, the
/// log and the authors.
pub(crate) fn end(app: &App, user: &User, id: &str, page: &str) -> Result<OpResult, Answer> {
    let dir = person_dir(user)?;
    if !valid_id(id) {
        return Err(gone());
    }
    let k = key(user, id);
    // Asked again after its answer was lost: the same answer, never the file twice.
    {
        let mut failed = FAILED_RECEIPTS.lock().unwrap_or_else(|e| e.into_inner());
        while failed.front().is_some_and(|(_, at, _)| at.elapsed() >= REMEMBERED) {
            failed.pop_front();
        }
        if let Some((_, _, r)) = failed.iter().find(|(key, _, _)| key == &k) {
            return Ok(r.clone());
        }
    }
    let receipt = crate::store::parts_dir().join(".completed").join(format!("{}-{id}", user.id));
    if receipt.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|age| age < REMEMBERED) {
        if let Some(result) = crate::store::own_json::<Option<OpResult>>(&receipt).map_err(|e| problem(500, &e))? {
            return Ok(result);
        }
    }
    let note = read_note(&dir, id).ok_or_else(gone)?;
    let turn = Turn::take(&k, true)?;
    let have = have_of(&dir, id).ok_or_else(gone)?;
    if have != note.size {
        // (The page goes on sending from there.)
        return Err(held_answer(409, &Held { id: id.into(), have }));
    }
    crate::control::gate(app, "upload", &note.sub)?;
    let (p, top) = api::upload_target(app, user, &note.root, &note.dir, &note.name)?;
    let others = held_for(&dir, &note.root, id);
    if let Some((left, limit)) = api::room_for_upload(app, &p, Some(note.size.saturating_add(others)))? {
        if note.size.saturating_add(others) > left {
            return Err(api::no_room(&p, left.saturating_sub(others), limit));
        }
    }
    let (into, made_in) = api::folders_in(&p, user, &top, &note.sub)?;
    let name = note.name.trim();
    let like = crate::sealed::target(&into.join(name)).map_err(bad)?;
    let part = dir.join(id);
    if note.sealed != crate::model::is_sealed_name(&like) {
        return Err(problem(422, "Encryption settings changed. Restart the upload."));
    }
    let sealing = dir.join(format!("{id}.sealing"));
    if note.sealed || !note.digest.is_empty() {
        if let Err(e) = verify(&part, &sealing, &like, &turn, &note) {
            if e.status_code().0 == 422 {
                crate::performance::VERIFY_ERRORS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                remove(&dir, id);
            } else {
                // A full disk or temporary key failure must not discard committed pieces.
                let _ = std::fs::remove_file(&sealing);
            }
            return Err(e);
        }
    }
    let source = if note.sealed { &sealing } else { &part };
    let made = crate::ops::place_written(source, &into, name).map_err(|e| problem(500, &e))?;
    crate::room::came_in(&p.base, note.size);
    let result = api::uploaded(app, user, page, &p, &into, &made, made_in, !note.no_notes);
    // Keep a small restart-safe acknowledgement, without a copy of the folder's metadata.
    let ack = OpResult { text: result.text.clone(), problems: Vec::new(), select: result.select.clone(), meta: Default::default() };
    if crate::store::write_own_json(&receipt, &ack).is_err() {
        eprintln!("fileflop: could not persist an upload receipt");
        let mut failed = FAILED_RECEIPTS.lock().unwrap_or_else(|e| e.into_inner());
        if failed.len() >= MAX_FAILED_RECEIPTS {
            failed.pop_front();
        }
        failed.push_back((k.clone(), Instant::now(), ack));
    }
    remove(&dir, id);
    drop(turn);
    SLOTS.lock().unwrap_or_else(|e| e.into_inner()).remove(&k);
    Ok(result)
}

/// Check the plaintext digest as we assemble sealed pieces, or read the plain upload once.
fn verify(part: &Path, sealing: &Path, like: &Path, turn: &Turn, note: &Note) -> Result<(), Answer> {
    use sha2::{Digest, Sha256};
    let mut hash = Sha256::new();
    let mut out = if note.sealed {
        if crate::store::disk_of(part).is_some_and(|d| note.size > d.free) { return Err(problem(507, NO_DISK)); }
        Some(crate::sealed::create(sealing, like).map_err(|e| problem(500, &e))?)
    } else { None };
    let mut buf = vec![0; 256 * 1024];
    let mut at = 0;
    let damaged = || problem(422, "Upload verification failed. Choose the file again.");
    while at < note.size {
        let mut reader: Box<dyn Read> = if note.sealed {
            let (f, len) = crate::sealed::own_open(&part.join(at.to_string())).map_err(|e| match e {
                crate::sealed::NotOpened::Broken | crate::sealed::NotOpened::Plain => damaged(),
                _ => problem(500, "Could not read the encrypted upload. Try again later."),
            })?;
            if !matches!(f, crate::sealed::AnyFile::Sealed(_)) || len == 0 { return Err(damaged()); }
            Box::new(f)
        } else {
            Box::new(std::fs::File::open(part).map_err(|_| gone())?)
        };
        let before = at;
        loop {
            let n = reader.read(&mut buf).map_err(|e| match e.kind() {
                std::io::ErrorKind::InvalidData => damaged(),
                _ => problem(500, "Could not read the upload. Try again later."),
            })?;
            if n == 0 { break; }
            if !turn.while_mine(|| {}) { return Err(gone()); }
            at += n as u64;
            if at > note.size { return Err(damaged()); }
            if !note.digest.is_empty() { hash.update(&buf[..n]); }
            if let Some(w) = &mut out { w.write_all(&buf[..n]).map_err(|e| problem(500, &e.to_string()))?; }
        }
        if at == before || !note.sealed && at != note.size { return Err(damaged()); }
    }
    if !note.digest.is_empty() && !note.digest.eq_ignore_ascii_case(&format!("{:x}", hash.finalize())) {
        return Err(damaged());
    }
    if let Some(w) = out { w.finish_kept().map_err(|e| problem(500, &e.to_string()))?; }
    Ok(())
}

pub fn drop_it(req: Request, _app: &App, user: &User) {
    let r = cancel(user, &q(&req, "id"));
    reply(req, r);
}

/// Cancel: the bytes and the note go; whoever writes to it stops.
pub(crate) fn cancel(user: &User, id: &str) -> Result<bool, Answer> {
    let dir = person_dir(user)?;
    if !valid_id(id) || read_note(&dir, id).is_none() && have_of(&dir, id).is_none() {
        return Err(gone());
    }
    stop_working(&key(user, id));
    remove(&dir, id);
    Ok(true)
}

// ───────────────────────── cleaning up ─────────────────────────

/// Removes unfinished uploads untouched since `UNTOUCHED` before `now` (bytes or note), bytes without a note
/// and a note without bytes, and what an encryption that a stopped server left behind. Not one being worked on.
pub fn clean(now: SystemTime) -> usize {
    let mut gone = 0;
    // A caller can hold the slot just before marking it working. Keep it until the last
    // borrower leaves so a second writer cannot acquire an independent slot.
    SLOTS.lock().unwrap_or_else(|e| e.into_inner()).retain(|_, s| Arc::strong_count(s) > 1);
    let Ok(people) = std::fs::read_dir(crate::store::parts_dir()) else { return 0 };
    // (How long ago it was changed; a file that isn't there has no age.)
    let age = |p: &Path| std::fs::metadata(p).and_then(|m| m.modified()).ok().map(|t| now.duration_since(t).unwrap_or_default());
    for person in people.flatten() {
        let dir = person.path();
        if person.file_name() == ".completed" {
            for item in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
                if age(&item.path()).is_some_and(|a| a >= REMEMBERED) { let _ = std::fs::remove_file(item.path()); }
            }
            continue;
        }
        if !dir.is_dir() {
            continue;
        }
        let who = person.file_name().to_string_lossy().to_string();
        let mut ids = HashSet::new();
        for item in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let name = item.file_name().to_string_lossy().to_string();
            let id = name.strip_suffix(".json").or_else(|| name.strip_suffix(".sealing")).unwrap_or(&name).to_string();
            ids.insert(id);
        }
        for id in ids {
            if busy(&format!("{who}/{id}")) {
                continue;
            }
            let (bytes, note, sealing) = (dir.join(&id), note_path(&dir, &id), dir.join(format!("{id}.sealing")));
            if age(&sealing).is_some_and(|a| a >= SEALING_LEFT) {
                let _ = std::fs::remove_file(&sealing);
                gone += 1;
            }
            // (Something of before half made, or not Fileflop's: only once it is a while old, as a note is
            // written beside first and then put in place.)
            let whole = valid_id(&id) && (bytes.is_file() || bytes.is_dir()) && note.is_file();
            let untouched = [age(&bytes), age(&note)].into_iter().flatten().min().unwrap_or_default();
            if whole && untouched >= UNTOUCHED || !whole && (bytes.exists() || note.exists()) && untouched >= SEALING_LEFT {
                let _ = std::fs::remove_file(&bytes);
                if valid_id(&id) { let _ = std::fs::remove_dir_all(&bytes); }
                let _ = std::fs::remove_file(&note);
                reservations::removed(&dir, &id);
                gone += 1;
            }
        }
        // (An empty folder of a person goes too.)
        let _ = std::fs::remove_dir(&dir);
    }
    reservations::expire();
    gone
}

/// Cleans up now and then every hour, on a thread of its own.
pub fn watch() {
    clean(SystemTime::now());
    let _ = std::thread::Builder::new().name("fileflop-parts".into()).spawn(|| loop {
        std::thread::sleep(Duration::from_secs(60 * 60));
        clean(SystemTime::now());
    });
}
