//! Short-lived directory snapshots. Only names are retained. The caller resolves the
//! place and checks access on every request, including continuations.
use crate::model::{self, Entry};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc, Mutex,
};
use std::time::{Duration, Instant, SystemTime};

const MAX_NAMES: usize = 200_000;
const LIFETIME: Duration = Duration::from_secs(30);
const FIRST: usize = 250;

#[derive(PartialEq)]
struct Stamp {
    modified: SystemTime,
    #[cfg(unix)]
    identity: (u64, u64, i64, i64),
}

fn stamp(dir: &Path) -> Option<Stamp> {
    #[cfg(unix)]
    use std::os::unix::fs::MetadataExt;
    let m = dir.metadata().ok()?;
    Some(Stamp {
        modified: m.modified().ok()?,
        #[cfg(unix)]
        identity: (m.dev(), m.ino(), m.ctime(), m.ctime_nsec()),
    })
}

struct Snapshot {
    dir: PathBuf,
    hidden: bool,
    stamp: Option<Stamp>,
    at: Instant,
    id: String,
    has_twins: bool,
    names: Vec<std::ffi::OsString>,
}

#[derive(Default)]
pub struct Cache {
    state: Mutex<(u64, VecDeque<Arc<Snapshot>>)>,
}

impl Cache {
    pub fn invalidate(&self, dirs: &[PathBuf], tree: Option<&Path>) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.0 = state.0.wrapping_add(1);
        state.1.retain(|s| !dirs.contains(&s.dir) && !tree.is_some_and(|p| s.dir.starts_with(p)));
    }

    fn snapshot(&self, dir: &Path, hidden: bool) -> std::io::Result<Arc<Snapshot>> {
        let before = stamp(dir);
        let epoch = {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            state.1.retain(|s| s.at.elapsed() < LIFETIME && (s.dir != dir || s.stamp == before));
            if let Some(s) = state.1.iter().find(|s| s.dir == dir && s.hidden == hidden) {
                return Ok(s.clone());
            }
            state.0
        };
        let mut names = Vec::new();
        for item in dir.read_dir()? {
            let name = item?.file_name();
            let text = name.to_string_lossy();
            if !model::is_own(&text) && (hidden || !text.starts_with('.')) {
                names.push(name);
            }
        }
        // A stable order also keeps the first visible batch predictable across refreshes.
        names.sort_unstable();
        let has_twins = model::sealing_of(dir).is_some()
            && names.iter().any(|name| {
                name.to_str()
                    .and_then(|n| n.strip_suffix(model::SEALED_ENDING))
                    .is_some_and(|plain| names.binary_search_by(|n| n.as_os_str().cmp(std::ffi::OsStr::new(plain))).is_ok())
            });
        let same = before.is_some() && before == stamp(dir);
        let mut s = Snapshot { dir: dir.into(), hidden, stamp: before, at: Instant::now(), id: String::new(), has_twins, names };
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if !same || state.0 != epoch || s.names.len() > MAX_NAMES {
            return Ok(Arc::new(s));
        }
        if let Some(existing) = state.1.iter().find(|old| old.dir == dir && old.hidden == hidden && old.stamp == s.stamp) {
            return Ok(existing.clone());
        }
        s.id = crate::share::new_token();
        let s = Arc::new(s);
        state.1.push_back(s.clone());
        while state.1.len() > 32 || state.1.iter().map(|s| s.names.len()).sum::<usize>() > MAX_NAMES {
            state.1.pop_front();
        }
        Ok(s)
    }

    pub fn read(&self, dir: &Path, hidden: bool, page: Option<&str>) -> std::io::Result<Batch> {
        let s = self.snapshot(dir, hidden)?;
        let mut names = s.names.as_slice();
        let mut batch = Batch::default();
        // Keep twins together. A stale continuation returns a complete replacement.
        if !s.id.is_empty() && names.len() > 1000 && !s.has_twins {
            match page {
                Some("") => {
                    batch.next = Some(s.id.clone());
                    names = &names[..FIRST];
                }
                Some(id) if id == s.id => {
                    batch.append = true;
                    names = &names[FIRST..];
                }
                _ => {}
            }
        }
        batch.rows = metadata(dir, names);
        model::deduplicate_twins(dir, &mut batch.rows, |row| &row.0);
        Ok(batch)
    }
}

#[derive(Default)]
pub struct Batch {
    pub rows: Vec<(Entry, u64)>,
    pub next: Option<String>,
    pub append: bool,
}

// At most three helpers per request and twelve across the server. Busy callers
// still make progress on their existing HTTP worker without waiting for permits.
static HELPERS: AtomicUsize = AtomicUsize::new(0);
struct Permit;
impl Drop for Permit {
    fn drop(&mut self) {
        HELPERS.fetch_sub(1, Ordering::Relaxed);
    }
}

fn metadata(dir: &Path, names: &[std::ffi::OsString]) -> Vec<(Entry, u64)> {
    let read = |slice: &[std::ffi::OsString]| {
        slice
            .iter()
            .filter_map(|name| {
                let path = dir.join(name);
                let md = path.metadata().ok()?;
                let created = md.created().ok().and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
                Some((Entry::from_metadata(&path, &md)?, created))
            })
            .collect::<Vec<_>>()
    };
    if names.len() < 128 {
        return read(names);
    }
    std::thread::scope(|scope| {
        let mut jobs = Vec::new();
        let mut rest = names;
        let size = names.len().div_ceil(4);
        while rest.len() > size {
            if HELPERS.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| (n < 12).then_some(n + 1)).is_err() {
                break;
            }
            let permit = Permit;
            let (chunk, tail) = rest.split_at(size);
            let Ok(job) = std::thread::Builder::new().spawn_scoped(scope, move || {
                let _permit = permit;
                read(chunk)
            }) else {
                break;
            };
            jobs.push(job);
            rest = tail;
        }
        let last = read(rest);
        let mut rows = Vec::with_capacity(names.len());
        for job in jobs {
            rows.extend(job.join().unwrap());
        }
        rows.extend(last);
        rows
    })
}

#[test]
fn snapshots_respect_visibility_and_change_notifications() {
    let dir = crate::tests::scratch("listing-snapshots");
    std::fs::write(dir.join(".notes"), "a").unwrap();
    std::fs::write(dir.join(model::OWN_DIR), "private").unwrap();
    let cache = Cache::default();
    let visible = cache.snapshot(&dir, false).unwrap();
    let hidden = cache.snapshot(&dir, true).unwrap();
    assert!(visible.names.is_empty());
    assert_eq!(hidden.names.len(), 1);
    assert!(Arc::ptr_eq(&visible, &cache.snapshot(&dir, false).unwrap()));
    cache.invalidate(std::slice::from_ref(&*dir), None);
    assert!(!Arc::ptr_eq(&visible, &cache.snapshot(&dir, false).unwrap()));
    assert!(!Arc::ptr_eq(&hidden, &cache.snapshot(&dir, true).unwrap()));
    let current = cache.snapshot(&dir, false).unwrap();
    cache.invalidate(&[], dir.parent());
    assert!(!Arc::ptr_eq(&current, &cache.snapshot(&dir, false).unwrap()));
}
