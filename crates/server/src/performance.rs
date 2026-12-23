//! Process totals for administrators. No paths, users or request contents are collected.
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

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

pub static QUEUED: AtomicU64 = AtomicU64::new(0);
pub static ACTIVE: AtomicU64 = AtomicU64::new(0);
pub static REJECTED: AtomicU64 = AtomicU64::new(0);
pub static INCOMPLETE: AtomicU64 = AtomicU64::new(0);
pub static SAVE_ERRORS: AtomicU64 = AtomicU64::new(0);
pub static WAIT: Timing = Timing::new();
pub static WORK: Timing = Timing::new();
pub static LIST: Timing = Timing::new();
pub static SCAN: Timing = Timing::new();
pub static SAVE: Timing = Timing::new();

pub fn snapshot() -> serde_json::Value {
    serde_json::json!({
        "workers": crate::http::WORKERS, "queue_capacity": crate::http::QUEUE_CAPACITY,
        "queued": QUEUED.load(Relaxed), "active": ACTIVE.load(Relaxed), "rejected": REJECTED.load(Relaxed),
        "queue_wait": WAIT.snapshot(), "worker_time": WORK.snapshot(), "listing": LIST.snapshot(),
        "index_scan": SCAN.snapshot(), "incomplete_scans": INCOMPLETE.load(Relaxed),
        "index_save": SAVE.snapshot(), "index_save_errors": SAVE_ERRORS.load(Relaxed)
    })
}
