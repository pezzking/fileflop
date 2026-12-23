//! Process totals for administrators. No paths, users or request contents are collected.
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct Timing {
    count: AtomicU64,
    total: AtomicU64,
    longest: AtomicU64,
}

impl Timing {
    const fn new() -> Self {
        Self { count: AtomicU64::new(0), total: AtomicU64::new(0), longest: AtomicU64::new(0) }
    }

    pub fn record(&self, elapsed: Duration) {
        let us = elapsed.as_micros() as u64;
        self.count.fetch_add(1, Relaxed);
        self.total.fetch_add(us, Relaxed);
        self.longest.fetch_max(us, Relaxed);
    }

    pub fn time(&self) -> Timer<'_> {
        Timer(self, Instant::now())
    }

    fn snapshot(&self) -> serde_json::Value {
        serde_json::json!({"count": self.count.load(Relaxed), "total_us": self.total.load(Relaxed), "max_us": self.longest.load(Relaxed)})
    }
}

pub struct Timer<'a>(&'a Timing, Instant);

impl Drop for Timer<'_> {
    fn drop(&mut self) {
        self.0.record(self.1.elapsed());
    }
}

// Request-level totals. A download is counted as read when handed to HTTP,
// which cannot confirm a browser saved it to disk.
#[derive(Default)]
pub struct Transfers {
    active: AtomicU64,
    bytes: AtomicU64,
    failed: AtomicU64,
    elapsed: Timing,
}

impl Transfers {
    pub fn start(&'static self) -> Transfer {
        self.active.fetch_add(1, Relaxed);
        Transfer { totals: self, started: Instant::now(), bytes: 0, complete: false }
    }

    fn snapshot(&self) -> serde_json::Value {
        serde_json::json!({"active": self.active.load(Relaxed), "bytes": self.bytes.load(Relaxed),
            "failed": self.failed.load(Relaxed), "duration": self.elapsed.snapshot()})
    }
}

pub struct Transfer {
    totals: &'static Transfers,
    started: Instant,
    pub bytes: u64,
    pub complete: bool,
}

impl Drop for Transfer {
    fn drop(&mut self) {
        self.totals.active.fetch_sub(1, Relaxed);
        self.totals.bytes.fetch_add(self.bytes, Relaxed);
        self.totals.elapsed.record(self.started.elapsed());
        if !self.complete { self.totals.failed.fetch_add(1, Relaxed); }
    }
}

pub static UPLOAD: std::sync::LazyLock<Transfers> = std::sync::LazyLock::new(Default::default);
pub static DOWNLOAD: std::sync::LazyLock<Transfers> = std::sync::LazyLock::new(Default::default);
pub static RESUMES: AtomicU64 = AtomicU64::new(0);
pub static RANGES: AtomicU64 = AtomicU64::new(0);
pub static VERIFY_ERRORS: AtomicU64 = AtomicU64::new(0);

pub static QUEUED: AtomicU64 = AtomicU64::new(0);
pub static ACTIVE: AtomicU64 = AtomicU64::new(0);
pub static REJECTED: AtomicU64 = AtomicU64::new(0);
pub static INCOMPLETE: AtomicU64 = AtomicU64::new(0);
pub static SAVE_ERRORS: AtomicU64 = AtomicU64::new(0);
pub static WAIT: Timing = Timing::new();
pub static WORK: Timing = Timing::new();
pub static LIST: Timing = Timing::new();
pub static NAMES: Timing = Timing::new();
pub static SLOW_STAT: Timing = Timing::new();
pub static METADATA: Timing = Timing::new();
pub static JOINED: AtomicU64 = AtomicU64::new(0);
pub static WALK: Timing = Timing::new();
pub static CONTENT: Timing = Timing::new();
pub static SCAN: Timing = Timing::new();
pub static SAVE: Timing = Timing::new();

pub fn snapshot() -> serde_json::Value {
    serde_json::json!({
        "uploads": UPLOAD.snapshot(), "downloads": DOWNLOAD.snapshot(),
        "upload_resumes": RESUMES.load(Relaxed), "download_ranges": RANGES.load(Relaxed),
        "upload_verification_errors": VERIFY_ERRORS.load(Relaxed),
        "workers": crate::http::WORKERS, "queue_capacity": crate::http::QUEUE_CAPACITY,
        "queued": QUEUED.load(Relaxed), "active": ACTIVE.load(Relaxed), "rejected": REJECTED.load(Relaxed),
        "queue_wait": WAIT.snapshot(), "worker_time": WORK.snapshot(), "listing": LIST.snapshot(),
        "listing_stat_over_50ms": SLOW_STAT.snapshot(),
        "listing_names": NAMES.snapshot(), "listing_metadata": METADATA.snapshot(), "joined_listings": JOINED.load(Relaxed),
        "index_walk": WALK.snapshot(), "index_content": CONTENT.snapshot(),
        "index_scan": SCAN.snapshot(), "incomplete_scans": INCOMPLETE.load(Relaxed),
        "index_save": SAVE.snapshot(), "index_save_errors": SAVE_ERRORS.load(Relaxed)
    })
}

#[test]
fn performance_folder_pages() {
    use fileflop_shared::model::{sort, Entry, Kind, SortKey};
    use std::time::{Duration, Instant};
    for count in [10_000, 50_000, 100_000] {
        let mut entries: Vec<_> = (0..count).rev().map(|i| {
            let name = format!("Example {i}.txt");
            Entry { path: format!("/Notes/{name}").into(), name, kind: Kind::Text, is_dir: false, size: 1024, modified: 100 }
        }).collect();
        let start = Instant::now();
        sort(&mut entries, SortKey::Name, true);
        let sorted = start.elapsed();
        let start = Instant::now();
        let full = serde_json::to_vec(&entries).unwrap();
        let decoded: Vec<Entry> = serde_json::from_slice(&full).unwrap();
        let whole = start.elapsed();
        let start = Instant::now();
        let page = serde_json::to_vec(&entries[..250]).unwrap();
        let first: Vec<Entry> = serde_json::from_slice(&page).unwrap();
        let initial = start.elapsed();
        assert!(first.iter().map(|e| &e.path).eq(decoded.iter().take(250).map(|e| &e.path)));
        assert_eq!(first[249].name, "Example 249.txt");
        eprintln!("{count} entries: sort {sorted:?}, full JSON {} bytes {whole:?}, first 250 {} bytes {initial:?}", full.len(), page.len());
        assert!(page.len() * 30 < full.len());
        assert!(sorted + whole < Duration::from_secs(10));
    }
}
