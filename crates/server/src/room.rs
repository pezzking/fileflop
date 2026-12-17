//! How much a place with a storage quota holds (a person's own files, a shared section), and how full the disk
//! is that a place is on (`GET /api/room`). A place is counted on the request's own thread only within the
//! limits of before (`SIZE_TIME`, `SIZE_ITEMS`); one that holds more (a section on NFS with millions of files)
//! is counted in a thread of its own, with no limit on how many, and its figure is then kept up by what comes in
//! and is counted again now and then. While a place isn't counted yet, nothing is refused for its quota.

use crate::model::OWN_DIR;
use crate::ops;
use fileflop_shared::api::Disk;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Counting on a request's own thread stops after this long, or after looking at this many things.
pub const SIZE_TIME: Duration = Duration::from_secs(4);
pub const SIZE_ITEMS: usize = 1_000_000;
/// A place counted in the background is counted again after this long (for what changed outside Fileflop).
const RECOUNT: Duration = Duration::from_secs(30 * 60);
/// The background count of one place gives up after this long (a folder that never ends).
const PATIENCE: Duration = Duration::from_secs(24 * 60 * 60);
/// How long the disk is asked before the answer goes without it, and how long its figure is kept.
const DISK_WAIT: Duration = Duration::from_millis(1500);
const DISK_KEPT: Duration = Duration::from_secs(30);

/// What is known of one place (by its real folder).
#[derive(Clone, Debug)]
struct Figure {
    /// What it held at the last count, with what came in and went out since; None: never counted.
    bytes: Option<u64>,
    at: Instant,
    /// Something changed that wasn't added up: counted again before it is used (in the background, for a big one).
    dirty: bool,
    /// Too big to count on a request's thread: only counted in the background.
    big: bool,
    /// A background count of it is on its way.
    counting: bool,
}

static FIGURES: Mutex<Option<HashMap<PathBuf, Figure>>> = Mutex::new(None);
/// The places waiting for the background count, and whether its thread runs.
static QUEUE: Mutex<(Vec<PathBuf>, bool)> = Mutex::new((Vec::new(), false));

fn figures<R>(f: impl FnOnce(&mut HashMap<PathBuf, Figure>) -> R) -> R {
    let mut all = FIGURES.lock().unwrap_or_else(|e| e.into_inner());
    f(all.get_or_insert_with(HashMap::new))
}

/// What a place holds, as far as it is known.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Used {
    Known(u64),
    /// Too big to count now and not counted yet: a count is on its way.
    NotYet,
}

/// Files and the trash of `base` together, counted within `time` and `items`; None when it didn't finish.
fn count(base: &Path, time: Duration, items: usize) -> Option<u64> {
    #[cfg(test)]
    if tests::held(base) {
        return None;
    }
    let start = Instant::now();
    let files = ops::folder_size(base, time, items);
    if !files.complete {
        return None;
    }
    let own = ops::folder_size(&base.join(OWN_DIR), time.saturating_sub(start.elapsed()), items.saturating_sub(files.files as usize));
    own.complete.then_some(files.bytes + own.bytes)
}

/// What `base` holds. A figure younger than `fresh` (and not dirty) is used as it is; else it is counted here
/// when that can be done within the limits, and otherwise in the background: then the last figure is used, or
/// `NotYet` when there is none.
pub fn used(base: &Path, fresh: Duration) -> Used {
    let known = figures(|all| {
        let f = all.get_mut(base)?;
        if f.big {
            if (f.dirty || f.at.elapsed() >= RECOUNT) && !f.counting {
                f.counting = true;
                queue(base);
            }
            return Some(f.bytes.map(Used::Known).unwrap_or(Used::NotYet));
        }
        (!f.dirty && f.at.elapsed() < fresh).then_some(()).and(f.bytes.map(Used::Known))
    });
    if let Some(u) = known {
        return u;
    }
    let counted = count(base, SIZE_TIME, SIZE_ITEMS);
    figures(|all| match counted {
        Some(bytes) => {
            all.insert(base.to_path_buf(), Figure { bytes: Some(bytes), at: Instant::now(), dirty: false, big: false, counting: false });
            Used::Known(bytes)
        }
        None => {
            let f = all.entry(base.to_path_buf()).or_insert(Figure { bytes: None, at: Instant::now(), dirty: true, big: true, counting: false });
            f.big = true;
            if !f.counting {
                f.counting = true;
                queue(base);
            }
            f.bytes.map(Used::Known).unwrap_or(Used::NotYet)
        }
    })
}

/// What is known of `base` without counting anything.
#[cfg(test)]
pub fn known(base: &Path) -> Option<u64> {
    figures(|all| all.get(base).and_then(|f| f.bytes))
}

/// `n` bytes came into `base`.
pub fn came_in(base: &Path, n: u64) {
    figures(|all| {
        if let Some(b) = all.get_mut(base).and_then(|f| f.bytes.as_mut()) {
            *b = b.saturating_add(n);
        }
    });
}

/// `n` bytes went out of `base`.
pub fn went_out(base: &Path, n: u64) {
    figures(|all| {
        if let Some(b) = all.get_mut(base).and_then(|f| f.bytes.as_mut()) {
            *b = b.saturating_sub(n);
        }
    });
}

/// Something changed in `base` by an amount not known: counted again before its figure is used next.
pub fn changed(base: &Path) {
    figures(|all| {
        if let Some(f) = all.get_mut(base) {
            f.dirty = true;
        }
    });
}

/// Files changed somewhere: every place small enough to count on a request is counted again before its figure
/// is used next (the big ones are kept up by what is added and taken away).
pub fn touched() {
    figures(|all| all.values_mut().filter(|f| !f.big).for_each(|f| f.dirty = true));
}

/// Puts `base` in the queue of the background count, starting its thread when none runs. The thread ends
/// when the queue is empty.
fn queue(base: &Path) {
    let mut q = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    if !q.0.iter().any(|p| p == base) {
        q.0.push(base.to_path_buf());
    }
    if q.1 {
        return;
    }
    q.1 = true;
    let started = std::thread::Builder::new().name("room-count".into()).spawn(|| loop {
        let next = {
            let mut q = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
            if q.0.is_empty() {
                q.1 = false;
                return;
            }
            q.0.remove(0)
        };
        #[cfg(test)]
        tests::wait_while_held(&next);
        let counted = count(&next, PATIENCE, usize::MAX);
        figures(|all| {
            if let Some(f) = all.get_mut(&next) {
                f.counting = false;
                f.at = Instant::now();
                if let Some(bytes) = counted {
                    f.bytes = Some(bytes);
                    f.dirty = false;
                }
            }
        });
    });
    if started.is_err() {
        q.1 = false;
    }
}

// ───────────────────────── the disk ─────────────────────────

#[derive(Clone)]
struct Asked {
    disk: Option<Disk>,
    at: Instant,
    /// The answer is still being waited for (a mount that is away may never answer).
    waiting: bool,
}

static DISKS: Mutex<Option<HashMap<PathBuf, Asked>>> = Mutex::new(None);

/// How much room the disk of `folder` has. Asked in a thread of its own and waited for at most `DISK_WAIT`, kept
/// for `DISK_KEPT`; a disk that hasn't answered an earlier ask isn't asked again meanwhile. None: not known.
pub fn disk(folder: &Path) -> Option<Disk> {
    {
        let mut all = DISKS.lock().unwrap_or_else(|e| e.into_inner());
        let all = all.get_or_insert_with(HashMap::new);
        match all.get(folder) {
            Some(a) if a.waiting || a.at.elapsed() < DISK_KEPT => return a.disk,
            _ => {}
        }
        let before = all.get(folder).and_then(|a| a.disk);
        all.insert(folder.to_path_buf(), Asked { disk: before, at: Instant::now(), waiting: true });
    }
    let (tx, rx) = std::sync::mpsc::channel();
    let at = folder.to_path_buf();
    let started = std::thread::Builder::new().name("room-disk".into()).spawn(move || {
        #[cfg(test)]
        tests::disk_wait(&at);
        let d = crate::store::disk_of(&at);
        let mut all = DISKS.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(a) = all.get_or_insert_with(HashMap::new).get_mut(&at) {
            *a = Asked { disk: d, at: Instant::now(), waiting: false };
        }
        let _ = tx.send(d);
    });
    if started.is_err() {
        let mut all = DISKS.lock().unwrap_or_else(|e| e.into_inner());
        all.get_or_insert_with(HashMap::new).remove(folder);
        return None;
    }
    match rx.recv_timeout(DISK_WAIT) {
        Ok(d) => d,
        Err(_) => DISKS.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|all| all.get(folder)).and_then(|a| a.disk),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Places a test holds back: too big to count on a request, and their background count waits.
    static HELD: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
    /// Folders whose disk never answers in time (a mount that is away).
    static AWAY: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

    pub fn hold(base: &Path) {
        HELD.lock().unwrap().push(base.to_path_buf());
    }
    /// As if `base` had never been counted.
    pub fn forget(base: &Path) {
        figures(|all| all.remove(base));
    }
    pub fn release(base: &Path) {
        HELD.lock().unwrap().retain(|p| p != base);
    }
    pub(super) fn held(base: &Path) -> bool {
        HELD.lock().unwrap().iter().any(|p| p == base)
    }
    pub(super) fn wait_while_held(base: &Path) {
        while held(base) {
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    pub fn disk_away(folder: &Path) {
        AWAY.lock().unwrap().push(folder.to_path_buf());
    }
    pub(super) fn disk_wait(folder: &Path) {
        if AWAY.lock().unwrap().iter().any(|p| p == folder) {
            std::thread::sleep(Duration::from_secs(20));
        }
    }

    fn wait_counted(base: &Path) -> Option<u64> {
        for _ in 0..200 {
            if figures(|all| all.get(base).is_some_and(|f| !f.counting)) {
                return known(base);
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        None
    }

    #[test]
    fn a_small_place_is_counted_at_once_and_a_big_one_in_the_background() {
        let d = crate::tests::scratch("room-count");
        std::fs::write(d.join("a.bin"), vec![0u8; 1000]).unwrap();
        std::fs::create_dir_all(d.join(OWN_DIR).join("trash/x")).unwrap();
        std::fs::write(d.join(OWN_DIR).join("trash/x/b.bin"), vec![0u8; 500]).unwrap();
        // The trash counts too.
        assert_eq!(used(&d, Duration::ZERO), Used::Known(1500));
        // Added up, and used while fresh; counted again when something changed.
        came_in(&d, 10);
        assert_eq!(used(&d, Duration::from_secs(60)), Used::Known(1510));
        changed(&d);
        assert_eq!(used(&d, Duration::from_secs(60)), Used::Known(1500));

        // Too big for a request: not known yet, and counted in the background, with no limit.
        let big = crate::tests::scratch("room-big");
        std::fs::write(big.join("c.bin"), vec![0u8; 700]).unwrap();
        hold(&big);
        assert_eq!(used(&big, Duration::ZERO), Used::NotYet);
        assert_eq!(used(&big, Duration::ZERO), Used::NotYet);
        release(&big);
        assert_eq!(wait_counted(&big), Some(700));
        // From then on its figure is used, kept up by what comes in and goes out, never counted on a request.
        hold(&big);
        assert_eq!(used(&big, Duration::ZERO), Used::Known(700));
        came_in(&big, 300);
        went_out(&big, 100);
        assert_eq!(used(&big, Duration::ZERO), Used::Known(900));
        // Changed by an amount not known: the figure stays in use while it is counted again.
        changed(&big);
        assert_eq!(used(&big, Duration::ZERO), Used::Known(900));
        release(&big);
        assert_eq!(wait_counted(&big), Some(700));
    }

    #[test]
    fn a_disk_that_doesnt_answer_holds_nobody() {
        let d = crate::tests::scratch("room-disk");
        assert!(disk(&d).is_some_and(|k| k.total > 0));
        let away = crate::tests::scratch("room-away");
        disk_away(&away);
        let t = Instant::now();
        assert_eq!(disk(&away), None);
        assert!(t.elapsed() < Duration::from_secs(3));
        // Asked again while the first ask hangs: at once, without another thread.
        let t = Instant::now();
        assert_eq!(disk(&away), None);
        assert!(t.elapsed() < Duration::from_millis(200));
    }
}
