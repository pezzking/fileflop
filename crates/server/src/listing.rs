//! Short-lived directory snapshots. Only names are retained. The caller resolves the
//! place and checks access on every request, including continuations.
use crate::model::{self, Entry};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc, Mutex, OnceLock, Weak,
};
use std::time::{Duration, Instant, SystemTime};

const MAX_NAMES: usize = 200_000;
const LIFETIME: Duration = Duration::from_secs(30);
const FIRST: usize = 250;
const CHUNK: usize = 1000;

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

type Rows = Vec<(Entry, u64)>;

/// Only concurrent callers share results. A later request always reads fresh metadata.
#[derive(Default)]
struct InFlight(Mutex<Weak<OnceLock<Rows>>>);

impl InFlight {
    fn acquire(&self) -> Arc<OnceLock<Rows>> {
        let mut slot = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(active) = slot.upgrade().filter(|v| v.get().is_none()) {
            crate::performance::JOINED.fetch_add(1, Ordering::Relaxed);
            active
        } else {
            let active = Arc::new(OnceLock::new());
            *slot = Arc::downgrade(&active);
            active
        }
    }

    fn read(&self, fetch: impl FnOnce() -> Rows) -> Rows {
        let flight = self.acquire();
        flight.get_or_init(fetch);
        match Arc::try_unwrap(flight) {
            Ok(done) => done.into_inner().unwrap(),
            Err(shared) => shared.get().unwrap().clone(),
        }
    }
}

// Grow the continuation size with the folder. Aim for two balanced reads,
// capped to bound the response size even for a 200,000-name snapshot.
fn page_size(remaining: usize) -> usize {
    if remaining <= 4000 { remaining } else { remaining.div_ceil(2).min(8000) }
}

struct Snapshot {
    dir: PathBuf,
    hidden: bool,
    stamp: Option<Stamp>,
    at: Instant,
    id: String,
    has_twins: bool,
    full: InFlight,
    preview: InFlight,
    tail: InFlight,
    chunks: Vec<InFlight>,
    pages: Vec<InFlight>,
    names: Vec<std::ffi::OsString>,
}

impl Snapshot {
    fn cursors(&self, index: usize) -> Option<String> {
        if index >= self.pages.len() {
            None
        } else if index % 2 == 0 && index + 1 < self.pages.len() {
            Some(format!("{}~{index},{}~{}", self.id, self.id, index + 1))
        } else {
            Some(format!("{}~{index}", self.id))
        }
    }
}

#[derive(Default)]
pub struct Cache {
    state: Mutex<(u64, VecDeque<Arc<Snapshot>>)>,
    active: AtomicUsize,
    continued: Mutex<Option<Instant>>,
    scans: Mutex<HashMap<PathBuf, Weak<Mutex<()>>>>,
}

struct Active<'a>(&'a AtomicUsize);

impl Drop for Active<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

// Choose likely visible names before reading metadata. Keep only FIRST keys even
// for very large folders. The browser handles folder grouping and custom sorts.
fn prioritize_preview(names: &mut [std::ffi::OsString], sealed: bool) {
    let mut best = std::collections::BinaryHeap::with_capacity(FIRST + 1);
    for (i, name) in names.iter().enumerate() {
        let text = name.to_string_lossy();
        let shown = text.strip_suffix(model::SEALED_ENDING)
            .filter(|plain| sealed && !plain.is_empty()).unwrap_or(&text);
        let candidate = (model::NaturalKey::new(shown), i);
        if best.len() < FIRST {
            best.push(candidate);
        } else if let Some(mut last) = best.peek_mut() {
            if candidate < *last { *last = candidate; }
        }
    }
    // Move selected entries in original index order so swaps cannot disturb
    // a later source. All cursors continue to slice a single permutation.
    let mut indices: Vec<_> = best.into_iter().map(|(_, i)| i).collect();
    indices.sort_unstable();
    for (to, from) in indices.into_iter().enumerate() {
        names.swap(to, from);
    }
}

impl Cache {
    pub fn busy(&self) -> bool {
        // Keep index helpers off the disk between the preview and its follow-ups.
        self.active.load(Ordering::Relaxed) != 0
            || self.continued.lock().unwrap_or_else(|e| e.into_inner()).is_some_and(|at| at.elapsed() < Duration::from_millis(250))
    }

    pub fn invalidate(&self, dirs: &[PathBuf], tree: Option<&Path>) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.0 = state.0.wrapping_add(1);
        state.1.retain(|s| !dirs.contains(&s.dir) && !tree.is_some_and(|p| s.dir.starts_with(p)));
    }

    fn cached(&self, dir: &Path, hidden: bool, current: &Option<Stamp>) -> (u64, Option<Arc<Snapshot>>) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.1.retain(|s| s.at.elapsed() < LIFETIME && (s.dir != dir || &s.stamp == current));
        (state.0, state.1.iter().find(|s| s.dir == dir && s.hidden == hidden).cloned())
    }

    fn snapshot(&self, dir: &Path, hidden: bool) -> std::io::Result<Arc<Snapshot>> {
        let mut before = stamp(dir);
        let (_, hit) = self.cached(dir, hidden, &before);
        if let Some(snapshot) = hit {
            return Ok(snapshot);
        }
        // Serialize cold reads of this directory only. Never hold the cache lock over I/O.
        let gate = {
            let mut scans = self.scans.lock().unwrap_or_else(|e| e.into_inner());
            scans.retain(|_, gate| gate.strong_count() > 0);
            let gate = scans.get(dir).and_then(Weak::upgrade).unwrap_or_default();
            scans.insert(dir.to_path_buf(), Arc::downgrade(&gate));
            gate
        };
        let _guard = match gate.try_lock() {
            Ok(guard) => guard,
            Err(_) => {
                let guard = gate.lock().unwrap_or_else(|e| e.into_inner());
                before = stamp(dir);
                guard
            }
        };
        let (epoch, hit) = self.cached(dir, hidden, &before);
        if let Some(snapshot) = hit {
            return Ok(snapshot);
        }
        let _timer = crate::performance::NAMES.time();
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
        let sealed = model::sealing_of(dir).is_some();
        let has_twins = sealed
            && names.iter().any(|name| {
                name.to_str()
                    .and_then(|n| n.strip_suffix(model::SEALED_ENDING))
                    .is_some_and(|plain| names.binary_search_by(|n| n.as_os_str().cmp(std::ffi::OsStr::new(plain))).is_ok())
            });
        if !has_twins && names.len() > CHUNK && names.len() <= MAX_NAMES {
            prioritize_preview(&mut names, sealed);
        }
        let same = before.is_some() && before == stamp(dir);
        let mut s = Snapshot {
            dir: dir.into(),
            hidden,
            stamp: before,
            at: Instant::now(),
            id: String::new(),
            has_twins,
            names,
            full: Default::default(),
            preview: Default::default(),
            tail: Default::default(),
            chunks: Vec::new(),
            pages: Vec::new(),
        };
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if !same || state.0 != epoch || s.names.len() > MAX_NAMES {
            return Ok(Arc::new(s));
        }
        s.id = crate::share::new_token();
        // Keep encrypted and plain twins together for deduplication.
        if s.names.len() > CHUNK && !s.has_twins {
            let remaining = s.names.len() - FIRST;
            s.pages.resize_with(remaining.div_ceil(page_size(remaining)), InFlight::default);
            s.chunks.resize_with((s.names.len() - FIRST).div_ceil(CHUNK), InFlight::default);
        }
        let s = Arc::new(s);
        state.1.push_back(s.clone());
        while state.1.len() > 32 || state.1.iter().map(|s| s.names.len()).sum::<usize>() > MAX_NAMES {
            state.1.pop_front();
        }
        Ok(s)
    }

    pub fn read(&self, dir: &Path, hidden: bool, page: Option<&str>) -> std::io::Result<Batch> {
        self.active.fetch_add(1, Ordering::Relaxed);
        let _active = Active(&self.active);
        let s = self.snapshot(dir, hidden)?;
        let mut names = s.names.as_slice();
        let mut batch = Batch::default();
        let mut flight = &s.full;
        // An empty cursor preserves the two-response protocol for already open tabs.
        // Each chunk has its own in-flight reads. Invalid or expired cursors replace
        // the accumulated list, never splice together different directory versions.
        if !s.id.is_empty() && !s.chunks.is_empty() {
            match page {
                Some("adaptive") => {
                    batch.next = s.cursors(0);
                    names = &names[..FIRST];
                    flight = &s.preview;
                }
                Some("" | "chunks") => {
                    batch.next = Some(if page == Some("chunks") { format!("{}.0", s.id) } else { s.id.clone() });
                    names = &names[..FIRST];
                    flight = &s.preview;
                }
                Some(id) if id == s.id => {
                    batch.append = true;
                    names = &names[FIRST..];
                    flight = &s.tail;
                }
                Some(cursor) => {
                    if let Some((id, n)) = cursor.split_once('~') {
                        if let Some(index) = n.parse::<usize>().ok().filter(|&i| id == s.id && i < s.pages.len()) {
                            let size = page_size(names.len() - FIRST);
                            let start = FIRST + index * size;
                            names = &names[start..(start + size).min(names.len())];
                            batch.append = true;
                            batch.next = s.cursors(index + 1);
                            flight = &s.pages[index];
                        }
                    } else if let Some((id, n)) = cursor.split_once('.') {
                        if let Some(index) = n.parse::<usize>().ok().filter(|&i| id == s.id && i < s.chunks.len()) {
                            let start = FIRST + index * CHUNK;
                            let end = (start + CHUNK).min(names.len());
                            batch.append = true;
                            batch.next = (end < names.len()).then(|| format!("{}.{}", s.id, index + 1));
                            names = &names[start..end];
                            flight = &s.chunks[index];
                        }
                    }
                }
                None => {}
            }
        }
        batch.rows = flight.read(|| {
            let _timer = crate::performance::METADATA.time();
            let mut rows = metadata(dir, names);
            model::deduplicate_twins(dir, &mut rows, |row| &row.0);
            rows
        });
        if batch.next.is_some() {
            *self.continued.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
        }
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
                let start = Instant::now();
                let result = path.metadata();
                let elapsed = start.elapsed();
                if elapsed >= Duration::from_millis(50) {
                    crate::performance::SLOW_STAT.record(elapsed);
                }
                let md = result.ok()?;
                let created = md.created().ok().and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
                Some((Entry::from_metadata(&path, &md)?, created))
            })
            .collect::<Vec<_>>()
    };
    parallel(names, names.len() >= 128, read)
}

/// Use the same process-wide budget for interactive requests and background scans.
/// Join in input order so the scan cap and index admission order stay deterministic.
pub(crate) fn parallel<T: Sync, R: Send>(names: &[T], enable: bool, read: impl Fn(&[T]) -> Vec<R> + Sync) -> Vec<R> {
    if !enable || names.len() < 4 {
        return read(names);
    }
    let read = &read;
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

#[test]
fn cached_names_do_not_hide_an_external_edit() {
    let dir = crate::tests::scratch("listing-in-place");
    let file = dir.join("note.txt");
    std::fs::write(&file, b"a").unwrap();
    let cache = Cache::default();
    let snapshot = cache.snapshot(&dir, false).unwrap();
    assert_eq!(cache.read(&dir, false, None).unwrap().rows[0].0.size, 1);
    std::fs::write(&file, b"longer").unwrap();
    assert_eq!(cache.read(&dir, false, None).unwrap().rows[0].0.size, 6);
    assert_eq!(snapshot.names.len(), 1);
}

#[test]
fn overlapping_reads_share_only_the_same_unfinished_batch() {
    let dir = crate::tests::scratch("listing-overlap");
    let cache = Cache::default();
    let snapshot = cache.snapshot(&dir, false).unwrap();
    let first = snapshot.full.acquire();
    let joined = snapshot.full.acquire();
    assert!(Arc::ptr_eq(&first, &joined));
    assert!(!Arc::ptr_eq(&first, &snapshot.preview.acquire()));
    assert!(!Arc::ptr_eq(&first, &snapshot.tail.acquire()));
    assert!(!Arc::ptr_eq(&first, &cache.snapshot(&dir, true).unwrap().full.acquire()));
    cache.invalidate(std::slice::from_ref(&*dir), None);
    assert!(!Arc::ptr_eq(&first, &cache.snapshot(&dir, false).unwrap().full.acquire()));
    first.get_or_init(Vec::new);
    assert!(joined.get().is_some());
    assert!(!Arc::ptr_eq(&first, &snapshot.full.acquire()), "completed results must not hide an in-place edit");
    assert!(cache.read(&dir.join("gone"), false, None).is_err());
    assert!(!cache.busy());
}

#[test]
fn parallel_batches_preserve_order_and_do_not_lose_remainders() {
    for size in [0, 1, 3, 4, 17, 127, 250, 1025] {
        let input: Vec<_> = (0..size).collect();
        for enabled in [false, true] {
            assert_eq!(parallel(&input, enabled, |part| part.to_vec()), input);
        }
    }
}

#[test]
fn adaptive_batches_cover_the_tail_with_bounded_round_trips() {
    for (count, requests) in [(1001, 2), (4250, 2), (4251, 3), (10_000, 3), (16_251, 4), (200_000, 26)] {
        let remaining: usize = count - FIRST;
        let size = page_size(remaining);
        assert!(size <= 8000);
        assert_eq!(1 + remaining.div_ceil(size), requests);
    }
}
