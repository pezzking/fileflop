//! Uploads, and the card at the bottom right that shows how far they are: per batch of files the name (or
//! "12 files"), a bar, how much of how much, the speed and the time left once they are steady, and Cancel.
//! Files go a few at a time (`AT_ONCE`, more when they are small), each with `net::send_with_progress` (in the
//! browser an XMLHttpRequest, which tells how much has been sent; `fetch` doesn't). What sends them (`Line`)
//! lives beside the page's frames, so a file that arrives starts the next at once, also in a tab in the
//! background. The card shows only after half a second, so small uploads look as before (a folder dropped
//! shows at once: it is read while the first files go); a finished batch says so in a toast, one that failed
//! or was stopped stays on the card until it is dismissed. While files arrive, the folder shown is read again
//! every few seconds, and once when a batch is over.

use crate::app::{FileflopApp, Place};
use crate::lang::{t, tf};
use crate::model::human_size;
use crate::net::{self, Body};
use crate::theme::{font, Pal};
use crate::widgets::*;
use eframe::egui::{self, Align2, CornerRadius, Frame, Margin, RichText, Sense, Stroke, Ui};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::{Rc, Weak};
use web_time::{Duration, Instant};

/// Files of one batch on their way at the same time,
const AT_ONCE: usize = 3;
/// and when none of them is bigger than `SMALL`. (A browser talks to one server over six connections at most:
/// one brings the news, one is kept for the folder's list and its pictures.)
const AT_ONCE_SMALL: usize = 4;
const SMALL: u64 = 1_000_000;
/// While files arrive, the folder shown is read again at most this often (seconds).
const LOOK_EVERY: f64 = 3.0;
/// The card shows only for an upload that takes longer than this.
const SHOW_AFTER: f64 = 0.5;
/// Speed is the average over this many seconds...
const WINDOW: f64 = 5.0;
/// ...and is shown only once the upload has run this long,
const STEADY_AFTER: f64 = 3.0;
/// and changes on the card at most this often.
const SHOWN_EVERY: f64 = 1.0;

/// What becomes of the page when a batch is over.
#[derive(Clone, Debug, PartialEq)]
pub enum After {
    /// Files into the folder shown: it is read again.
    Folder,
    /// A folder from the computer ("Trip"), with what was inside it.
    Tree(String),
    /// Files onto the FTP server: its list is read again.
    Remote,
}

#[derive(Clone, Debug, PartialEq)]
pub enum State {
    Waiting,
    Sending,
    Arrived,
    Failed(String),
    /// Stopped by Cancel before it arrived.
    Stopped,
}

/// One batch of files, and how far it is. Times are seconds since it started, so the arithmetic can be
/// tried without a clock.
pub struct Batch {
    pub id: u64,
    pub after: After,
    pub names: Vec<String>,
    pub sizes: Vec<u64>,
    pub sent: Vec<u64>,
    pub states: Vec<State>,
    /// (seconds, bytes sent in all) of the last few seconds.
    samples: VecDeque<(f64, u64)>,
    /// The speed on the card, and when it was put there.
    shown_rate: Option<(f64, f64)>,
    pub started: Instant,
    /// Stopped by Cancel.
    pub stopped: bool,
    /// What the server said of the one file of a batch of one ("Added \"x\"").
    pub said: Option<String>,
    /// A folder dropped is still being read: more files come.
    pub reading: bool,
    /// The batch was over and the page went on (`upload_over` once only).
    ended: bool,
    line: Rc<RefCell<Line>>,
}

/// What sends the files of one batch. It lives outside the page's frames, shared with the answers' callbacks:
/// an answer starts the next file at once, without waiting for a frame (the page draws nothing in a tab in the
/// background). The page hears of each start and answer through its inbox, as of every other answer.
#[derive(Default)]
struct Line {
    /// Not started yet: (index in the batch, address, what, size).
    queue: VecDeque<(usize, String, Body, u64)>,
    /// Started, with what stops them; let go once the page has taken their answer.
    running: Vec<(usize, net::Sending)>,
    /// Started and not answered yet, and how many of those are bigger than `SMALL`.
    on_way: usize,
    big_on_way: usize,
    /// (Starting the next files right now: an answer that comes meanwhile leaves it to that.)
    pumping: bool,
    stopped: bool,
}

impl Line {
    /// May a file of this size start now?
    fn room_for(&self, size: u64) -> bool {
        let most = if size <= SMALL && self.big_on_way == 0 { AT_ONCE_SMALL } else { AT_ONCE };
        self.on_way < most
    }
}

type Later = Rc<dyn Fn(Box<dyn FnOnce(&mut FileflopApp)>)>;

/// Starts the next files of a batch while there is room. Called when files are added and, beside the frames,
/// when an answer comes.
fn pump(line: &Rc<RefCell<Line>>, id: u64, later: &Later) {
    if std::mem::replace(&mut line.borrow_mut().pumping, true) {
        return;
    }
    loop {
        let next = {
            let mut l = line.borrow_mut();
            let fits = !l.stopped && l.queue.front().is_some_and(|f| l.room_for(f.3));
            let next = if fits { l.queue.pop_front() } else { None };
            if let Some((_, _, _, size)) = &next {
                l.on_way += 1;
                l.big_on_way += usize::from(*size > SMALL);
            }
            next
        };
        let Some((i, url, body, size)) = next else { break };
        let big = usize::from(size > SMALL);
        later(Box::new(move |app: &mut FileflopApp| app.upload_started(id, i)));
        let on_progress = later.clone();
        let progress = move |sent: f64| {
            on_progress(Box::new(move |app: &mut FileflopApp| app.upload_progress(id, i, sent.max(0.0) as u64)));
        };
        let (weak, on_done): (Weak<RefCell<Line>>, Later) = (Rc::downgrade(line), later.clone());
        let done = move |answer: Result<(u16, Vec<u8>), String>| {
            on_done(Box::new(move |app: &mut FileflopApp| app.upload_done(id, i, answer)));
            if let Some(line) = weak.upgrade() {
                {
                    let mut l = line.borrow_mut();
                    l.on_way = l.on_way.saturating_sub(1);
                    l.big_on_way = l.big_on_way.saturating_sub(big);
                }
                pump(&line, id, &on_done);
            }
        };
        match net::send_with_progress(&url, body, progress, done) {
            Ok(sending) => line.borrow_mut().running.push((i, sending)),
            Err(e) => {
                {
                    let mut l = line.borrow_mut();
                    l.on_way = l.on_way.saturating_sub(1);
                    l.big_on_way = l.big_on_way.saturating_sub(big);
                }
                later(Box::new(move |app: &mut FileflopApp| app.upload_done(id, i, Err(e))));
            }
        }
    }
    line.borrow_mut().pumping = false;
}

impl Batch {
    pub fn new(id: u64, after: After, names: Vec<String>, sizes: Vec<u64>) -> Batch {
        let n = names.len();
        Batch { id, after, names, sizes, sent: vec![0; n], states: vec![State::Waiting; n], samples: VecDeque::new(), shown_rate: None, started: Instant::now(), stopped: false, said: None, reading: false, ended: false, line: Rc::default() }
    }

    pub fn total(&self) -> u64 {
        self.sizes.iter().sum()
    }

    pub fn sent_total(&self) -> u64 {
        self.sent.iter().zip(&self.sizes).map(|(s, n)| (*s).min(*n)).sum()
    }

    pub fn arrived(&self) -> usize {
        self.states.iter().filter(|s| **s == State::Arrived).count()
    }

    /// Nothing is on its way or waiting any more, and no more files come.
    pub fn over(&self) -> bool {
        !self.reading && self.states.iter().all(|s| matches!(s, State::Arrived | State::Failed(_) | State::Stopped))
    }

    /// Cancel: files still on their way are stopped, and those not started aren't sent. A file sent whole
    /// already is left to finish: the server has all of it and keeps it.
    pub fn stop_sending(&mut self) {
        let (sent, sizes) = (&self.sent, &self.sizes);
        let whole = |i: usize| sizes[i] > 0 && sent[i] >= sizes[i];
        {
            let mut line = self.line.borrow_mut();
            line.stopped = true;
            line.queue.clear();
            let (keep, stop): (Vec<_>, Vec<_>) = std::mem::take(&mut line.running).into_iter().partition(|(i, _)| whole(*i));
            for (_, s) in stop {
                s.stop();
            }
            line.running = keep;
        }
        // (A folder still being read: what is found after isn't sent.)
        self.reading = false;
        for i in 0..self.states.len() {
            if self.states[i] == State::Waiting || self.states[i] == State::Sending && !whole(i) {
                self.states[i] = State::Stopped;
            }
        }
        self.stopped = true;
    }

    /// Everything has been sent; the server is still putting it in place.
    pub fn finishing(&self) -> bool {
        !self.reading && self.total() > 0 && self.sent_total() >= self.total()
    }

    /// The first file that failed, with why.
    pub fn failure(&self) -> Option<(&str, &str)> {
        self.states.iter().zip(&self.names).find_map(|(s, n)| if let State::Failed(why) = s { Some((n.as_str(), why.as_str())) } else { None })
    }

    /// The share sent, 0 to 1 (by count of files when they are all empty).
    pub fn fraction(&self) -> f32 {
        let total = self.total();
        if total == 0 {
            return self.arrived() as f32 / self.names.len().max(1) as f32;
        }
        (self.sent_total() as f64 / total as f64).clamp(0.0, 1.0) as f32
    }

    /// The file being sent now (the first of those on their way), for a batch of several.
    pub fn current(&self) -> Option<&str> {
        self.states.iter().position(|s| *s == State::Sending).map(|i| self.names[i].as_str())
    }

    /// Notes how much has gone at `now`.
    pub fn note(&mut self, now: f64) {
        let sent = self.sent_total();
        self.samples.push_back((now, sent));
        while self.samples.len() > 2 && self.samples.get(1).map(|(t, _)| now - t >= WINDOW).unwrap_or(false) {
            self.samples.pop_front();
        }
    }

    /// Bytes a second, averaged over the last few seconds; None while it isn't steady yet.
    pub fn rate(&mut self, now: f64) -> Option<f64> {
        if now < STEADY_AFTER {
            return None;
        }
        let (t0, s0) = *self.samples.front()?;
        let (t1, s1) = *self.samples.back()?;
        if t1 - t0 < WINDOW * 0.4 {
            return self.shown_rate.map(|(_, r)| r);
        }
        if s1 <= s0 {
            // (Nothing has moved for a while: no speed rather than an old one.)
            self.shown_rate = None;
            return None;
        }
        let fresh = (s1 - s0) as f64 / (t1 - t0);
        match self.shown_rate {
            Some((at, r)) if now - at < SHOWN_EVERY => Some(r),
            _ => {
                self.shown_rate = Some((now, fresh));
                Some(fresh)
            }
        }
    }

    /// Seconds left at that speed.
    pub fn left(&mut self, now: f64) -> Option<f64> {
        let rate = self.rate(now)?;
        (rate > 0.0).then(|| self.total().saturating_sub(self.sent_total()) as f64 / rate)
    }

    /// "12 files", or the one file's name.
    pub fn what(&self) -> String {
        match (&self.after, self.names.len()) {
            (After::Tree(top), _) => tf("\"{name}\"", &[("name", top)]),
            (_, 1) => tf("\"{name}\"", &[("name", &self.names[0])]),
            (_, n) => files(n),
        }
    }

    /// What a stopped batch says: what arrived and what didn't.
    pub fn stopped_text(&self) -> String {
        let not: Vec<&str> = self.states.iter().zip(&self.names).filter(|(s, _)| **s != State::Arrived).map(|(_, n)| n.as_str()).collect();
        let arrived = self.arrived();
        let all = files(self.names.len());
        match not.len() {
            0 if arrived == 1 => t("The file had arrived.").into(),
            0 => tf("All {n} files had arrived.", &[("n", &count(arrived))]),
            _ if self.names.len() == 1 => tf("\"{name}\" didn't arrive; nothing of it was kept.", &[("name", &not[0])]),
            1 => tf("{arrived} of {files} arrived; \"{name}\" didn't. Nothing of a file cut off is kept.", &[("arrived", &arrived), ("files", &all), ("name", &not[0])]),
            n => tf("{arrived} of {files} arrived; \"{name}\" and {more} more didn't. Nothing of a file cut off is kept.", &[("arrived", &arrived), ("files", &all), ("name", &not[0]), ("more", &(n - 1))]),
        }
    }

    /// What a batch with a failure says below the reason.
    pub fn failed_text(&self) -> String {
        let n = self.names.len();
        let failed = self.states.iter().filter(|s| matches!(s, State::Failed(_))).count();
        match (n, failed) {
            (1, _) => String::new(),
            (_, 1) => tf("{arrived} of {files} arrived.", &[("arrived", &self.arrived()), ("files", &files(n))]),
            (_, f) => tf("{arrived} of {files} arrived; {failed} didn't.", &[("arrived", &self.arrived()), ("files", &files(n)), ("failed", &f)]),
        }
    }
}

/// "1 file", "12 files", "3,000 files".
pub fn files(n: usize) -> String {
    if n == 1 {
        t("1 file").into()
    } else {
        tf("{n} files", &[("n", &count(n))])
    }
}

/// 12345 as "12,345".
fn count(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// What the card says while a folder dropped is still being read.
pub fn reading_text(found: usize) -> String {
    match found {
        0 => t("Reading the folder…").into(),
        1 => t("Reading the folder… 1 file found").into(),
        n => tf("Reading the folder… {n} files found", &[("n", &count(n))]),
    }
}

/// Is the folder shown to be read again while files arrive? When some arrived since it was last read, that
/// was at least `LOOK_EVERY` ago (or never), and the last reading has been answered.
pub fn look_due(since_last: Option<f64>, arrived_since: bool, listing: bool) -> bool {
    arrived_since && !listing && since_last.is_none_or(|s| s >= LOOK_EVERY)
}

/// "18 MB/s".
pub fn speed(rate: f64) -> String {
    format!("{}/s", human_size(rate as u64))
}

/// "40 s left", "3 min left", "1 h 5 min left": rounded, so it doesn't jump.
pub fn time_left(secs: f64) -> String {
    let s = secs.max(0.0).round() as u64;
    if s < 10 {
        t("a few seconds left").into()
    } else if s < 60 {
        tf("{n} s left", &[("n", &(s.div_ceil(5) * 5))])
    } else if s < 3600 {
        tf("{n} min left", &[("n", &s.div_ceil(60))])
    } else {
        let m = s.div_ceil(60);
        tf("{h} h {m} min left", &[("h", &(m / 60)), ("m", &(m % 60))])
    }
}

/// A folder dropped onto the page, as start.js hands it over in parts: the batch it goes into (None: refused),
/// and where.
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
struct Dropped {
    drop: u64,
    batch: Option<u64>,
    root: String,
    dir: String,
}

#[derive(Default)]
pub struct Uploads {
    pub batches: Vec<Batch>,
    next: u64,
    drops: Vec<Dropped>,
    /// Files arrived into folders (not onto an FTP server or a bucket) since the page started, and how many of
    /// them there were when the folder shown was last read again for them, and when.
    arrived: usize,
    looked_at: usize,
    looked: Option<Instant>,
}

impl Uploads {
    /// Something is still on its way (leaving the page asks first).
    pub fn running(&self) -> bool {
        self.batches.iter().any(|b| !b.over())
    }

    /// How many batches are still on their way (each counts once in the page's `busy`).
    pub fn sending(&self) -> usize {
        self.batches.iter().filter(|b| !b.over()).count()
    }

    /// Stops everything at once, without a word (signing out); returns how many batches were still on
    /// their way (each one counted as busy).
    pub fn stop_all(&mut self) -> usize {
        let running = self.batches.iter().filter(|b| !b.over()).count();
        for b in &mut self.batches {
            let mut line = b.line.borrow_mut();
            line.stopped = true;
            line.queue.clear();
            for (_, s) in line.running.drain(..) {
                s.stop();
            }
        }
        self.batches.clear();
        self.drops.clear();
        net::leaving_asks(false);
        running
    }

    fn find(&mut self, id: u64) -> Option<&mut Batch> {
        self.batches.iter_mut().find(|b| b.id == id)
    }
}

/// The size of what is sent.
fn size_of(body: &Body) -> u64 {
    match body {
        Body::Empty => 0,
        Body::Json(t) => t.len() as u64,
        #[cfg(target_arch = "wasm32")]
        Body::File(f) => f.size().max(0.0) as u64,
    }
}

/// The uploads of a folder's files ("Trip/Day 1/a.jpg") into `dir` of the place `root`: the folders inside
/// are made by the server (`sub`).
fn folder_items(root: &str, dir: &str, files: Vec<(String, Body)>) -> Vec<(String, String, Body)> {
    files
        .into_iter()
        .map(|(path, body)| {
            let (sub, name) = match path.rsplit_once('/') {
                Some((sub, name)) => (sub.to_string(), name.to_string()),
                None => (String::new(), path.clone()),
            };
            (path, net::url("/api/upload", &[("root", root), ("dir", dir), ("name", &name), ("sub", &sub), ("notes", "no")]), body)
        })
        .collect()
}

impl FileflopApp {
    /// Sends files (name, address, what), a few at a time, with the card showing how far they are.
    pub fn start_upload(&mut self, after: After, items: Vec<(String, String, Body)>) {
        if items.is_empty() {
            return;
        }
        let id = self.begin_upload(after, false);
        self.add_to_upload(id, items);
    }

    /// A new batch, empty; `reading`: its files come later, as a folder dropped is read.
    fn begin_upload(&mut self, after: After, reading: bool) -> u64 {
        let id = self.uploads.next;
        self.uploads.next += 1;
        let mut batch = Batch::new(id, after, Vec::new(), Vec::new());
        batch.reading = reading;
        self.uploads.batches.push(batch);
        self.busy += 1;
        net::leaving_asks(true);
        // (The card appears after half a second, also when nothing else asks for a frame.)
        self.repaint_after(Duration::from_secs_f64(SHOW_AFTER + 0.05));
        id
    }

    /// More files for a batch; they start as soon as there is room.
    fn add_to_upload(&mut self, id: u64, items: Vec<(String, String, Body)>) {
        let later: Later = {
            let l = self.later();
            Rc::new(move |job| l(job))
        };
        let Some(b) = self.uploads.find(id) else { return };
        if b.stopped || b.ended {
            return;
        }
        {
            let mut line = b.line.borrow_mut();
            for (name, url, body) in items {
                let size = size_of(&body);
                line.queue.push_back((b.names.len(), url, body, size));
                b.names.push(name);
                b.sizes.push(size);
                b.sent.push(0);
                b.states.push(State::Waiting);
            }
        }
        let line = b.line.clone();
        pump(&line, id, &later);
    }

    fn upload_started(&mut self, id: u64, i: usize) {
        let Some(b) = self.uploads.find(id) else { return };
        if b.states[i] == State::Waiting {
            b.states[i] = State::Sending;
        }
    }

    fn upload_progress(&mut self, id: u64, i: usize, sent: u64) {
        let Some(b) = self.uploads.find(id) else { return };
        if b.states[i] == State::Sending {
            b.sent[i] = sent;
            let now = b.started.elapsed().as_secs_f64();
            b.note(now);
        }
    }

    fn upload_done(&mut self, id: u64, i: usize, answer: Result<(u16, Vec<u8>), String>) {
        let (signed_out, result) = crate::app::answer_of(answer);
        let Some(b) = self.uploads.find(id) else { return };
        b.line.borrow_mut().running.retain(|(j, _)| *j != i);
        // (A file stopped by Cancel whose answer was already on its way: what the server said counts.)
        if !matches!(b.states[i], State::Sending | State::Stopped) {
            return;
        }
        if signed_out && self.user.is_some() {
            // (Signing out stops every upload, this one too.)
            self.signed_out();
            self.sign_in.error = Some(t("You were signed out. Please sign in again.").into());
            return;
        }
        match result {
            Ok(bytes) => {
                b.states[i] = State::Arrived;
                b.sent[i] = b.sizes[i];
                if b.names.len() == 1 {
                    b.said = serde_json::from_slice::<fileflop_shared::api::OpResult>(&bytes).ok().map(|r| r.text);
                }
                if b.after != After::Remote {
                    self.uploads.arrived += 1;
                }
            }
            Err(e) if b.states[i] == State::Sending => b.states[i] = State::Failed(e),
            Err(_) => {}
        }
        let Some(b) = self.uploads.find(id) else { return };
        let now = b.started.elapsed().as_secs_f64();
        b.note(now);
        self.check_over(id);
    }

    /// When a batch has nothing more on its way or to come, the page goes on (once).
    fn check_over(&mut self, id: u64) {
        if self.uploads.find(id).is_some_and(|b| b.over() && !b.ended) {
            self.upload_over(id);
        }
    }

    /// A batch has nothing more on its way: the folder is read again (also when it was stopped or part
    /// failed); a batch that went well says so and goes, one with a failure stays on the card.
    fn upload_over(&mut self, id: u64) {
        let Some(b) = self.uploads.find(id) else { return };
        b.ended = true;
        let (after, failed, n, stopped) = (b.after.clone(), b.failure().is_some(), b.names.len(), b.stopped);
        let said = b.said.clone();
        self.busy = self.busy.saturating_sub(1);
        if n == 0 {
            // (A folder dropped that held nothing.)
            self.uploads.batches.retain(|b| b.id != id);
            if !stopped {
                self.toast(t("That folder is empty: nothing to upload"));
            }
        } else if !failed && !stopped {
            self.uploads.batches.retain(|b| b.id != id);
            let text = match &after {
                After::Tree(top) => tf("Uploaded \"{name}\" ({files})", &[("name", top), ("files", &files(n))]),
                _ if n == 1 => said.unwrap_or_else(|| t("Uploaded 1 file").into()),
                _ => tf("Uploaded {files}", &[("files", &files(n))]),
            };
            self.toast(text);
        }
        net::leaving_asks(self.uploads.running());
        match after {
            After::Remote => self.remote_list(),
            _ if n == 0 => {}
            After::Tree(_) => {
                // (The folder tree shows the new folders now, not at the index's next turn.)
                self.index_again_now();
                self.reload();
            }
            After::Folder => self.reload(),
        }
        self.uploads.looked_at = self.uploads.arrived;
        self.uploads.looked = Some(Instant::now());
    }

    /// Cancel: what is on its way is stopped (the server keeps nothing of a file cut off), the rest isn't sent.
    /// (Files sent whole are being put in place by the server: their answers end the batch.)
    pub fn stop_upload(&mut self, id: u64) {
        let Some(b) = self.uploads.find(id) else { return };
        if b.over() {
            return;
        }
        b.stop_sending();
        self.check_over(id);
    }

    /// While files arrive into the folders of a place, the folder shown is read again every few seconds.
    fn upload_looks(&mut self) {
        let into_folders = self.uploads.batches.iter().any(|b| !b.over() && b.after != After::Remote);
        let since = self.uploads.looked.map(|t| t.elapsed().as_secs_f64());
        if into_folders && look_due(since, self.uploads.arrived > self.uploads.looked_at, self.listing) {
            self.uploads.looked_at = self.uploads.arrived;
            self.uploads.looked = Some(Instant::now());
            self.upload_look();
        }
    }

    /// "Upload a folder…": the files of a folder chosen on the computer ("Trip/Day 1/a.jpg") into the folder
    /// shown; the server makes the folders.
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    pub fn upload_folder(&mut self, files: Vec<(String, Body)>) {
        if files.is_empty() {
            return;
        }
        let (root, dir) = match self.folder_target() {
            Ok(t) => t,
            Err(e) => return self.oops(e),
        };
        let top = files.first().and_then(|(p, _)| p.split('/').next()).unwrap_or_default().to_string();
        let items = folder_items(&root, &dir, files);
        self.start_upload(After::Tree(top), items);
    }

    /// Where a folder from the computer goes: the place and the folder shown (the person's own files when
    /// something else is shown), or why it can't.
    fn folder_target(&mut self) -> Result<(String, String), String> {
        if !self.may().upload {
            return Err(t("You may not upload. Ask an admin.").into());
        }
        if !self.features().folder_uploads {
            return Err(t("Uploading folders is switched off here.").into());
        }
        self.check_writable()?;
        if !matches!(self.place, Place::Files(_)) {
            self.go(Place::Files(self.home.clone()));
        }
        Ok((self.root_id(), self.current_dir().to_string_lossy().to_string()))
    }

    /// A part of a folder dropped onto the page (start.js reads it and hands it over as it goes: first with
    /// nothing, last with how many things couldn't be read). The batch starts with the first part, so the card
    /// says at once what happens, and files go while the rest is still being read.
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    pub fn folder_drop_came(&mut self, drop: u64, top: String, files: Vec<(String, Body)>, unread: usize, last: bool) {
        let known = self.uploads.drops.iter().position(|d| d.drop == drop);
        let k = match known {
            Some(k) => k,
            None => {
                let batch = if self.user.is_none() || self.dialog.is_some() {
                    None
                } else if self.place == Place::Pads {
                    self.oops(t("A folder can't be put into a pad. Drop files."));
                    None
                } else {
                    match self.folder_target() {
                        Ok((root, dir)) => Some((self.begin_upload(After::Tree(top), true), root, dir)),
                        Err(e) => {
                            self.oops(e);
                            None
                        }
                    }
                };
                let (batch, root, dir) = match batch {
                    Some((id, root, dir)) => (Some(id), root, dir),
                    None => (None, String::new(), String::new()),
                };
                self.uploads.drops.push(Dropped { drop, batch, root, dir });
                self.uploads.drops.len() - 1
            }
        };
        let d = &self.uploads.drops[k];
        let Some(id) = d.batch else {
            if last {
                self.uploads.drops.remove(k);
            }
            return;
        };
        let items = folder_items(&d.root, &d.dir, files);
        if !items.is_empty() {
            self.add_to_upload(id, items);
        }
        if last {
            self.uploads.drops.remove(k);
            if unread > 0 && self.uploads.find(id).is_some_and(|b| !b.stopped) {
                self.oops(t("Part of what was dropped couldn't be read by the browser. The rest is uploaded."));
            }
            if let Some(b) = self.uploads.find(id) {
                b.reading = false;
            }
            self.check_over(id);
        }
    }

    /// The card at the bottom right, one part per batch.
    pub fn uploads_ui(&mut self, ctx: &egui::Context) {
        self.upload_looks();
        let shown: Vec<u64> = self.uploads.batches.iter().filter(|b| b.over() || b.reading || b.started.elapsed().as_secs_f64() >= SHOW_AFTER).map(|b| b.id).collect();
        if shown.is_empty() {
            return;
        }
        if self.uploads.running() {
            // (The speed and the time left move on also between two pieces of news.)
            ctx.request_repaint_after(Duration::from_millis(500));
        }
        let pal = self.pal;
        let width = 340.0f32.min(ctx.content_rect().width() - 32.0).max(200.0);
        let mut stop = None;
        let mut dismiss = None;
        egui::Area::new(egui::Id::unique("uploads")).anchor(Align2::RIGHT_BOTTOM, egui::vec2(-16.0, -16.0)).order(egui::Order::Foreground).show(ctx, |ui| {
            Frame::new().fill(pal.raised).stroke(Stroke::new(1.0, pal.border)).corner_radius(CornerRadius::same(14)).inner_margin(Margin::same(14)).show(ui, |ui| {
                ui.set_width(width - 28.0);
                ui.spacing_mut().item_spacing.y = 4.0;
                for (k, id) in shown.iter().enumerate() {
                    let Some(b) = self.uploads.find(*id) else { continue };
                    if k > 0 {
                        ui.add_space(6.0);
                        let y = ui.cursor().top();
                        ui.painter().hline(ui.max_rect().x_range(), y, Stroke::new(1.0, pal.border));
                        ui.add_space(8.0);
                    }
                    match batch_ui(ui, b, &pal) {
                        Some(Press::Stop) => stop = Some(*id),
                        Some(Press::Dismiss) => dismiss = Some(*id),
                        None => {}
                    }
                }
            });
        });
        if let Some(id) = stop {
            self.stop_upload(id);
        }
        if let Some(id) = dismiss {
            self.uploads.batches.retain(|b| b.id != id);
        }
    }
}

enum Press {
    Stop,
    Dismiss,
}

/// One batch on the card.
fn batch_ui(ui: &mut Ui, b: &mut Batch, pal: &Pal) -> Option<Press> {
    let mut press = None;
    let now = b.started.elapsed().as_secs_f64();
    let failure = b.failure().map(|(n, w)| (n.to_string(), w.to_string()));
    let (title, ink) = if b.stopped {
        (t("Upload stopped").to_string(), pal.text)
    } else if let Some((name, _)) = &failure {
        let name = name.rsplit('/').next().unwrap_or(name);
        (tf("Couldn't upload \"{name}\"", &[("name", &name)]), pal.danger)
    } else {
        (tf("Uploading {what}", &[("what", &b.what())]), pal.text)
    };
    // The title, and the button on its right.
    let over = b.over();
    button_row(ui, |ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        if over {
            if soft_button(ui, t("Dismiss"), None, pal, false).clicked() {
                press = Some(Press::Dismiss);
            }
        } else if !b.finishing() && soft_button(ui, t("Cancel"), None, pal, false).clicked() {
            press = Some(Press::Stop);
        }
        let room = ui.available_width();
        let g = elided(ui.painter(), &title, font(14.0), ink, room);
        let (r, _) = ui.allocate_exact_size(egui::vec2(room, 36.0), Sense::hover());
        ui.painter().galley(egui::pos2(r.min.x, r.center().y - g.size().y / 2.0), g, ink);
    });
    if over {
        let words = if b.stopped {
            b.stopped_text()
        } else {
            let mut out = failure.map(|(_, why)| why).unwrap_or_default();
            let more = b.failed_text();
            if !more.is_empty() {
                out = format!("{out} {more}");
            }
            out
        };
        ui.add(egui::Label::new(RichText::new(words).font(font(12.5)).color(pal.subtle)).wrap());
        return press;
    }
    // (Noted at every frame too, so the speed falls when nothing moves.)
    b.note(now);
    // A batch of several: the file on its way now.
    if b.names.len() > 1 {
        if let Some(name) = b.current() {
            let g = elided(ui.painter(), name, font(12.5), pal.faint, ui.available_width());
            let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), g.size().y), Sense::hover());
            ui.painter().galley(r.min, g, pal.faint);
        }
    }
    ui.add_space(2.0);
    let fraction = b.fraction();
    let (bar, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 6.0), Sense::hover());
    ui.painter().rect_filled(bar, CornerRadius::same(3), pal.hover);
    if fraction > 0.0 {
        let mut done = bar;
        done.max.x = bar.min.x + (bar.width() * fraction).max(6.0);
        ui.painter().rect_filled(done, CornerRadius::same(3), pal.accent);
    }
    ui.add_space(2.0);
    let left_words = if b.reading {
        reading_text(b.names.len())
    } else if b.total() > 0 { format!("{} %  ·  {}", (fraction * 100.0).floor() as u32, tf("{sent} of {total}", &[("sent", &human_size(b.sent_total())), ("total", &human_size(b.total()))])) } else { tf("{arrived} of {files}", &[("arrived", &b.arrived()), ("files", &files(b.names.len()))]) };
    // Everything sent, the answer not there yet: the server is putting the file in its place.
    let right_words = if b.finishing() {
        t("Finishing…").to_string()
    } else {
        match (b.rate(now), b.left(now)) {
            (Some(r), Some(l)) => format!("{}  ·  {}", speed(r), time_left(l)),
            _ => String::new(),
        }
    };
    let (line, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 18.0), Sense::hover());
    let right = ui.painter().text(line.right_center(), Align2::RIGHT_CENTER, right_words, font(12.5), pal.subtle);
    let g = elided(ui.painter(), &left_words, font(12.5), pal.subtle, line.width() - right.width() - 8.0);
    ui.painter().galley(egui::pos2(line.min.x, line.center().y - g.size().y / 2.0), g, pal.subtle);
    press
}

/// Made-up uploads for the picture program (FILEFLOP_SHOT_UPLOAD): start, one, finishing, many, reading,
/// failed, stopped, two (one and many at once).
#[cfg(not(target_arch = "wasm32"))]
pub fn made_up(uploads: &mut Uploads, kind: &str) {
    const MB: u64 = 1_000_000;
    let ago = |secs: u64| Instant::now().checked_sub(Duration::from_secs(secs)).unwrap_or_else(Instant::now);
    let one = |id: u64, sent: u64| {
        let mut b = Batch::new(id, After::Folder, vec!["Holiday film.mov".into()], vec![3400 * MB]);
        b.states[0] = State::Sending;
        b.sent[0] = sent;
        b.started = ago(30);
        b.samples = [(25.0, sent - 240 * MB), (30.0, sent)].into();
        b
    };
    let many = |id: u64| {
        let names: Vec<String> = ["Harbour at dusk.jpg", "Market.jpg", "Old town.mov", "Ferry.jpg", "Lighthouse.jpg", "Dinner.jpg", "Beach.mov", "Cliffs.jpg", "Night sky.jpg", "Train.jpg", "Map.pdf", "Tickets.pdf"].iter().map(|n| format!("Trip/Day 2/{n}")).collect();
        let sizes = vec![42 * MB, 38 * MB, 310 * MB, 40 * MB, 36 * MB, 33 * MB, 280 * MB, 41 * MB, 39 * MB, 35 * MB, 2 * MB, MB];
        let mut b = Batch::new(id, After::Tree("Trip".into()), names, sizes);
        for i in 0..2 {
            b.states[i] = State::Arrived;
            b.sent[i] = b.sizes[i];
        }
        b.states[2] = State::Sending;
        b.sent[2] = 120 * MB;
        b.states[3] = State::Sending;
        b.sent[3] = 12 * MB;
        b.started = ago(20);
        let s = b.sent_total();
        b.samples = [(15.0, s - 60 * MB), (20.0, s)].into();
        b
    };
    let end = |mut b: Batch, failed: bool| {
        for (i, st) in b.states.iter_mut().enumerate() {
            *st = match (i, failed) {
                (0..=4, _) => State::Arrived,
                (5, true) => State::Failed("That doesn't fit. Your files may hold 5.0 GB, and 31.0 MB is left.".into()),
                (_, true) => State::Arrived,
                _ => State::Stopped,
            };
        }
        b.stopped = !failed;
        b
    };
    match kind {
        "start" => {
            let mut b = one(0, 240 * MB);
            b.sent[0] = 6 * MB;
            b.samples.clear();
            b.started = Instant::now().checked_sub(Duration::from_millis(900)).unwrap_or_else(Instant::now);
            uploads.batches.push(b);
        }
        "one" => uploads.batches.push(one(0, 1450 * MB)),
        "finishing" => uploads.batches.push(one(0, 3400 * MB)),
        "many" => uploads.batches.push(many(0)),
        "reading" => {
            // A folder dropped, still being read: 1,240 small files found, the first ones on their way.
            let names: Vec<String> = (0..1240).map(|i| format!("Trip/Day {}/IMG_{:04}.jpg", 1 + i / 400, 1000 + i)).collect();
            let mut b = Batch::new(0, After::Tree("Trip".into()), names, vec![180_000; 1240]);
            b.reading = true;
            for i in 0..37 {
                b.states[i] = State::Arrived;
                b.sent[i] = b.sizes[i];
            }
            for i in 37..41 {
                b.states[i] = State::Sending;
            }
            b.started = ago(2);
            uploads.batches.push(b);
        }
        "failed" => uploads.batches.push(end(many(0), true)),
        "stopped" => uploads.batches.push(end(many(0), false)),
        "two" => {
            uploads.batches.push(one(0, 1450 * MB));
            uploads.batches.push(many(1));
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn batch(sizes: &[u64]) -> Batch {
        Batch::new(0, After::Folder, sizes.iter().enumerate().map(|(i, _)| format!("f{i}.bin")).collect(), sizes.to_vec())
    }

    #[test]
    fn speed_and_time_left_wait_until_steady_and_dont_jump() {
        let mut b = batch(&[100_000_000]);
        b.states[0] = State::Sending;
        // 10 MB a second, noted ten times a second.
        let at = |b: &mut Batch, t: f64| {
            b.sent[0] = (t * 10_000_000.0) as u64;
            b.note(t);
        };
        for k in 0..25 {
            at(&mut b, k as f64 / 10.0);
        }
        assert_eq!(b.rate(2.4), None, "nothing before the upload has run a while");
        for k in 25..40 {
            at(&mut b, k as f64 / 10.0);
        }
        let r = b.rate(3.9).expect("steady after a few seconds");
        assert!((r - 10_000_000.0).abs() < 100_000.0, "{r}");
        assert_eq!(speed(r), "10.0 MB/s");
        // A burst right after doesn't change what is shown within the second.
        b.sent[0] = 90_000_000;
        b.note(4.0);
        assert_eq!(b.rate(4.0), Some(r));
        let left = b.left(4.0).unwrap();
        assert!((left - 1.0).abs() < 0.1, "{left}");
        // Only samples of the last few seconds count; when nothing moves for that long, no speed is shown.
        for k in 41..=100 {
            b.note(k as f64 / 10.0);
        }
        assert!(b.samples.front().unwrap().0 >= 10.0 - WINDOW - 0.11, "{:?}", b.samples.front());
        assert_eq!(b.rate(10.0), None);
    }

    #[test]
    fn what_a_batch_says() {
        let mut b = batch(&[10, 20, 30, 40]);
        assert_eq!((b.total(), b.fraction(), b.what()), (100, 0.0, "4 files".to_string()));
        b.states = vec![State::Arrived, State::Sending, State::Sending, State::Waiting];
        b.sent = vec![10, 10, 50, 0];
        assert_eq!(b.sent_total(), 50, "never more than a file's size");
        assert_eq!(b.current(), Some("f1.bin"));
        assert!(!b.over());
        b.states = vec![State::Arrived, State::Stopped, State::Stopped, State::Stopped];
        assert!(b.over());
        assert_eq!(b.stopped_text(), "1 of 4 files arrived; \"f1.bin\" and 2 more didn't. Nothing of a file cut off is kept.");
        b.states = vec![State::Arrived, State::Failed("No room.".into()), State::Arrived, State::Arrived];
        assert_eq!(b.failure(), Some(("f1.bin", "No room.")));
        assert_eq!(b.failed_text(), "3 of 4 files arrived.");
        // Cancel while one file is sent whole (the server is putting it in place): that one finishes.
        let mut c = batch(&[10, 20, 30]);
        c.states = vec![State::Sending, State::Sending, State::Waiting];
        c.sent = vec![10, 5, 0];
        c.line.borrow_mut().running = vec![(0, net::Sending), (1, net::Sending)];
        c.stop_sending();
        assert_eq!(c.states, [State::Sending, State::Stopped, State::Stopped]);
        assert_eq!(c.line.borrow().running.iter().map(|(i, _)| *i).collect::<Vec<_>>(), [0]);
        assert!(c.line.borrow().stopped);
        assert!(c.stopped && !c.over() && !c.finishing());
        let mut one = batch(&[5]);
        one.states = vec![State::Stopped];
        assert_eq!((one.what(), one.stopped_text()), ("\"f0.bin\"".to_string(), "\"f0.bin\" didn't arrive; nothing of it was kept.".to_string()));
        let mut empty = batch(&[0, 0]);
        empty.states[0] = State::Arrived;
        assert_eq!(empty.fraction(), 0.5, "empty files count by number");
    }

    #[test]
    fn what_the_card_says_while_a_folder_is_read() {
        assert_eq!(reading_text(0), "Reading the folder…");
        assert_eq!(reading_text(1), "Reading the folder… 1 file found");
        assert_eq!(reading_text(1240), "Reading the folder… 1,240 files found");
        assert_eq!((files(1), files(999), files(3000), files(1_234_567)), ("1 file".to_string(), "999 files".to_string(), "3,000 files".to_string(), "1,234,567 files".to_string()));
        // Read, everything found so far sent and answered: still not over, nor finishing, while more may come.
        let mut b = batch(&[10]);
        b.reading = true;
        b.states[0] = State::Arrived;
        b.sent[0] = 10;
        assert!(!b.over() && !b.finishing());
        b.reading = false;
        assert!(b.over());
        // Cancel while it is read: no more is read into it, and it can end.
        let mut c = batch(&[10]);
        c.reading = true;
        c.stop_sending();
        assert!(!c.reading && c.over() && c.line.borrow().stopped);
    }

    #[test]
    fn the_folder_is_read_again_every_few_seconds_while_files_arrive() {
        assert!(look_due(None, true, false), "at the first file that arrived");
        assert!(!look_due(None, false, false), "not before one arrived");
        assert!(!look_due(Some(1.0), true, false), "not more often than every few seconds");
        assert!(look_due(Some(LOOK_EVERY), true, false));
        assert!(!look_due(Some(60.0), true, true), "not while the last reading isn't answered");
    }

    #[test]
    fn small_files_go_more_at_a_time() {
        let mut l = Line { on_way: AT_ONCE, ..Default::default() };
        assert!(l.room_for(1000), "a small one while small ones are on their way");
        assert!(!l.room_for(SMALL + 1), "a big one waits");
        l.big_on_way = 1;
        assert!(!l.room_for(1000), "with a big one on its way, as many as for big ones");
        l.on_way = AT_ONCE_SMALL;
        l.big_on_way = 0;
        assert!(!l.room_for(1));
    }

    fn signed_in() -> FileflopApp {
        use fileflop_shared::api::{Me, RootInfo, RootKind};
        let ctx = egui::Context::default();
        let mut app = FileflopApp::new(&ctx);
        app.user = Some(Me { id: "u1".into(), name: "alice".into(), display: "Alice".into(), admin: false, has_password: true, linked: false, directory: false });
        app.roots = vec![RootInfo { id: "home".into(), name: "My files".into(), kind: RootKind::Home, writable: true, owner: String::new(), away: String::new() }];
        app.place = Place::Files(app.home.clone());
        app
    }

    fn file(text: &str) -> Body {
        Body::Json(text.into())
    }

    fn arrived(app: &mut FileflopApp, id: u64, i: usize) {
        app.upload_started(id, i);
        let said = serde_json::to_vec(&fileflop_shared::api::OpResult { text: "Added".into(), problems: Vec::new(), select: Vec::new(), meta: Default::default() }).unwrap();
        app.upload_done(id, i, Ok((200, said)));
    }

    fn toasts(app: &FileflopApp) -> Vec<String> {
        app.toasts.iter().map(|t| t.text.clone()).collect()
    }

    #[test]
    fn a_folder_dropped_shows_at_once_goes_while_it_is_read_and_is_read_again_at_the_end() {
        let mut app = signed_in();
        // At once, before anything is found: the card shows what happens.
        app.folder_drop_came(1, "Trip".into(), Vec::new(), 0, false);
        assert_eq!(app.uploads.batches.len(), 1);
        let id = app.uploads.batches[0].id;
        assert!(app.uploads.batches[0].reading && app.busy == 1);
        assert_eq!(app.uploads.batches[0].what(), "\"Trip\"");
        // The first part: sent at once, while the rest is read.
        app.folder_drop_came(1, "Trip".into(), vec![("Trip/a.txt".into(), file("A")), ("Trip/Day 1/b.txt".into(), file("B"))], 0, false);
        assert_eq!(app.uploads.batches[0].names, ["Trip/a.txt", "Trip/Day 1/b.txt"]);
        app.listing = false;
        arrived(&mut app, id, 0);
        app.upload_looks();
        assert!(app.listing, "the folder shown is read again when the first file arrived");
        app.listing = false;
        arrived(&mut app, id, 1);
        app.upload_looks();
        assert!(!app.listing, "and not again within a few seconds");
        assert!(!app.uploads.batches[0].over(), "more may come");
        // The last part, with nothing in it: the batch is over and the folder shown is read again.
        app.folder_drop_came(1, "Trip".into(), Vec::new(), 0, true);
        assert!(app.listing, "read again at the end");
        assert_eq!(app.busy, 0);
        assert!(app.uploads.batches.is_empty());
        assert_eq!(toasts(&app), ["Uploaded \"Trip\" (2 files)"]);
        assert!(app.uploads.drops.is_empty(), "the drop is let go");
    }

    #[test]
    fn a_folder_dropped_that_is_empty_or_refused_leaves_nothing_behind() {
        let mut app = signed_in();
        app.folder_drop_came(2, "Empty".into(), Vec::new(), 0, false);
        app.folder_drop_came(2, "Empty".into(), Vec::new(), 0, true);
        assert!(app.uploads.batches.is_empty() && app.busy == 0);
        assert_eq!(toasts(&app), ["That folder is empty: nothing to upload"]);
        // Into a pad: refused at the first part, and what comes after is let go.
        app.place = Place::Pads;
        app.folder_drop_came(3, "Trip".into(), Vec::new(), 0, false);
        app.folder_drop_came(3, "Trip".into(), vec![("Trip/a.txt".into(), file("A"))], 0, false);
        app.folder_drop_came(3, "Trip".into(), Vec::new(), 0, true);
        assert!(app.uploads.batches.is_empty() && app.busy == 0 && app.uploads.drops.is_empty());
        // Signed out: nothing.
        app.place = Place::Files(app.home.clone());
        app.user = None;
        app.folder_drop_came(4, "Trip".into(), vec![("Trip/a.txt".into(), file("A"))], 0, true);
        assert!(app.uploads.batches.is_empty() && app.busy == 0);
    }

    #[test]
    fn a_batch_stopped_or_failed_is_read_again_once() {
        let mut app = signed_in();
        app.start_upload(After::Folder, (0..3).map(|i| (format!("f{i}.txt"), format!("/api/upload?name=f{i}.txt"), file("12345"))).collect());
        let id = app.uploads.batches[0].id;
        // (No server here: every file was sent and failed at once. Their answers wait in the inbox; these
        // tests give the answers themselves instead.)
        app.uploads.batches[0].states = vec![State::Sending, State::Sending, State::Waiting];
        app.uploads.batches[0].sent = vec![5, 2, 0];
        app.stop_upload(id);
        assert_eq!(app.uploads.batches[0].states, [State::Sending, State::Stopped, State::Stopped]);
        assert_eq!(app.busy, 1, "the file sent whole is still being put in place");
        app.listing = false;
        arrived(&mut app, id, 0);
        assert!(app.listing && app.busy == 0, "read again when the last answer came");
        // An answer that was on its way when Cancel was pressed: the file did arrive. The batch isn't over twice.
        app.listing = false;
        arrived(&mut app, id, 1);
        assert_eq!(app.uploads.batches[0].states, [State::Arrived, State::Arrived, State::Stopped]);
        assert!(!app.listing && app.busy == 0);
        // A batch with a failure: read again, and it stays on the card.
        app.start_upload(After::Folder, vec![("g.txt".into(), "/api/upload?name=g.txt".into(), file("1"))]);
        let id = app.uploads.batches[1].id;
        app.uploads.batches[1].states = vec![State::Sending];
        app.listing = false;
        app.upload_done(id, 0, Ok((403, b"That doesn't fit.".to_vec())));
        assert!(app.listing && app.busy == 0);
        assert!(app.uploads.batches[1].failure().is_some());
    }

    #[test]
    fn time_left_is_rounded() {
        assert_eq!(time_left(3.0), "a few seconds left");
        assert_eq!(time_left(41.0), "45 s left");
        assert_eq!(time_left(61.0), "2 min left");
        assert_eq!(time_left(3600.0 + 5.0 * 60.0), "1 h 5 min left");
    }
}
