//! Optional, short-lived ZIP snapshots. Each has an independent memory-only
//! key. Ordinary downloads and clients without resume support still stream.
use super::*;
use crate::{api::Scratch, sealed};
use std::io::{self, BufReader, BufWriter};
use std::sync::Arc;

const LIFE: Duration = Duration::from_secs(15 * 60);
const CAP: u64 = 2 * 1024 * 1024 * 1024;
const SLOTS: usize = 4;
type Id = (String, String); // Session and exact download URL.
static CACHE: LazyLock<Mutex<HashMap<Id, Arc<Archive>>>> = LazyLock::new(Default::default);
static BUILDING: Mutex<usize> = Mutex::new(0);

struct Archive {
    folder: Scratch,
    keys: sealed::Keys,
    name: String,
    mark: String,
    user: String,
    root: String,
    paths: Vec<String>,
    made: Instant,
}

pub(super) fn clean() {
    CACHE.lock().unwrap().retain(|_, a| a.made.elapsed() < LIFE);
}

struct Slot;
impl Drop for Slot {
    fn drop(&mut self) {
        *BUILDING.lock().unwrap() -= 1;
    }
}

fn reserve() -> Option<Slot> {
    clean();
    let mut building = BUILDING.lock().unwrap();
    let mut cache = CACHE.lock().unwrap();
    if *building >= SLOTS { return None; }
    if cache.len() + *building >= SLOTS {
        let oldest = cache.iter().min_by_key(|(_, a)| a.made).map(|(k, _)| k.clone())?;
        cache.remove(&oldest);
    }
    *building += 1;
    Some(Slot)
}

struct Limited<W> {
    out: W,
    left: u64,
    started: Instant,
}

impl<W: Write> Write for Limited<W> {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        if b.len() as u64 > self.left || self.started.elapsed() > Duration::from_secs(20) {
            return Err(io::Error::other("Stream this archive directly."));
        }
        let n = self.out.write(b)?;
        self.left -= n as u64;
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> { self.out.flush() }
}

fn prepare(items: &[ZipItem], password: Option<&str>) -> Option<(Scratch, sealed::Keys)> {
    let folder = Scratch::new().ok()?;
    // Leave room for concurrent builders and for the server's own writes.
    let budget = (store::disk_of(&folder.0)?.free.saturating_sub(512 << 20) / SLOTS as u64).min(CAP);
    if budget < 1 << 20 { return None; }
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).ok()?;
    let key = sealed::Key::from_bytes(bytes);
    let file = std::fs::File::create_new(folder.0.join("archive")).ok()?;
    let out = sealed::SealWriter::new(BufWriter::new(file), &key).ok()?;
    let limited = Limited { out, left: budget, started: Instant::now() };
    ops::zip_stream(items, limited, password).ok()?.out.finish().ok()?;
    Some((folder, sealed::Keys::of(key)))
}

impl Archive {
    fn send(&self, req: Request) {
        let reader = std::fs::File::open(self.folder.0.join("archive")).ok()
            .and_then(|f| sealed::OpenReader::open(BufReader::new(f), &self.keys).ok());
        let Some(reader) = reader else {
            return respond(req, problem(410, "Start the download again."));
        };
        let headers = vec![
            crate::share::header("Content-Type", "application/zip"),
            crate::share::header("Content-Disposition", &crate::share::attachment(&self.name)),
            crate::share::header("Cache-Control", "private, no-store"),
            crate::share::header("X-Content-Type-Options", "nosniff"),
        ];
        let len = reader.len();
        crate::parts::send(req, reader, len, Some(self.mark.clone()), headers);
    }
}

// Only range requests may reuse a snapshot. Recheck access even though the
// original download ticket is already consumed.
pub(crate) fn resume(req: Request, app: &App, user: &User) -> Option<Request> {
    if !req.headers().iter().any(|h| h.field.equiv("Range")) || http::query(&req, "resume").is_none() {
        return Some(req);
    }
    let Some(session) = http::session_of(&req) else { return Some(req) };
    let archive = CACHE.lock().unwrap().get(&(session, req.url().into())).cloned();
    let Some(archive) = archive else {
        if req.headers().iter().any(|h| h.field.equiv("Range") && h.value.as_str().starts_with("bytes=0-"))
            && !req.headers().iter().any(|h| h.field.equiv("If-Range")) {
            return Some(req);
        }
        respond(req, problem(410, "Start the download again."));
        return None;
    };
    if archive.user != user.id || archive.made.elapsed() >= LIFE {
        respond(req, problem(410, "Start the download again."));
    } else if let Err(a) = found(app, user, &archive.root, &archive.paths) {
        respond(req, a);
    } else {
        archive.send(req);
    }
    None
}

pub(crate) fn send(req: Request, user: &User, root: String, paths: Vec<String>, name: String, items: Vec<ZipItem>, password: Option<String>) {
    let Some(session) = http::session_of(&req).filter(|_| http::query(&req, "resume").is_some()) else {
        return send_zip(req, &name, &items, password.as_deref());
    };
    let user = user.id.clone();
    crate::door::long(req, move |req| {
        let Some(slot) = reserve() else { return zip_now(req, &name, &items, password.as_deref()) };
        let Some((folder, keys)) = prepare(&items, password.as_deref()) else {
            drop(slot);
            return zip_now(req, &name, &items, password.as_deref());
        };
        let mark = format!("\"{}\"", crate::share::new_token());
        let archive = Arc::new(Archive { folder, keys, name, mark, user, root, paths, made: Instant::now() });
        CACHE.lock().unwrap().insert((session, req.url().into()), archive.clone());
        drop(slot);
        archive.send(req);
    });
}
