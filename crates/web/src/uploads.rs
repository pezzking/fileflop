//! Uploads, and the card at the bottom right that shows how far they are: per batch of files the name (or
//! "12 files"), a bar, how much of how much, the speed and the time left once they are steady, and Cancel.
//! Files go a few at a time (`AT_ONCE`), each with `net::send_with_progress` (in the browser an
//! XMLHttpRequest, which tells how much has been sent; `fetch` doesn't). The card shows only after half a
//! second, so small uploads look as before; a finished batch says so in a toast, one that failed or was
//! stopped stays on the card until it is dismissed.

use crate::app::FileflopApp;
use crate::model::human_size;
use crate::net::{self, Body};
use crate::theme::{font, Pal};
use crate::widgets::*;
use eframe::egui::{self, Align2, CornerRadius, Frame, Margin, RichText, Sense, Stroke, Ui};
use std::collections::VecDeque;
use web_time::{Duration, Instant};

/// Files of one batch on their way at the same time.
const AT_ONCE: usize = 3;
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
    queue: VecDeque<(usize, String, Body)>,
    running: Vec<(usize, net::Sending)>,
}

impl Batch {
    pub fn new(id: u64, after: After, names: Vec<String>, sizes: Vec<u64>) -> Batch {
        let n = names.len();
        Batch { id, after, names, sizes, sent: vec![0; n], states: vec![State::Waiting; n], samples: VecDeque::new(), shown_rate: None, started: Instant::now(), stopped: false, said: None, queue: VecDeque::new(), running: Vec::new() }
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

    /// Nothing is on its way or waiting any more.
    pub fn over(&self) -> bool {
        self.states.iter().all(|s| matches!(s, State::Arrived | State::Failed(_) | State::Stopped))
    }

    /// Cancel: files still on their way are stopped, and those not started aren't sent. A file sent whole
    /// already is left to finish: the server has all of it and keeps it.
    pub fn stop_sending(&mut self) {
        let (sent, sizes) = (&self.sent, &self.sizes);
        let whole = |i: usize| sizes[i] > 0 && sent[i] >= sizes[i];
        let (keep, stop): (Vec<_>, Vec<_>) = std::mem::take(&mut self.running).into_iter().partition(|(i, _)| whole(*i));
        for (_, s) in stop {
            s.stop();
        }
        self.running = keep;
        self.queue.clear();
        for i in 0..self.states.len() {
            if self.states[i] == State::Waiting || self.states[i] == State::Sending && !whole(i) {
                self.states[i] = State::Stopped;
            }
        }
        self.stopped = true;
    }

    /// Everything has been sent; the server is still putting it in place.
    pub fn finishing(&self) -> bool {
        self.total() > 0 && self.sent_total() >= self.total()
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
            (After::Tree(top), _) => format!("\"{top}\""),
            (_, 1) => format!("\"{}\"", self.names[0]),
            (_, n) => files(n),
        }
    }

    /// What a stopped batch says: what arrived and what didn't.
    pub fn stopped_text(&self) -> String {
        let not: Vec<&str> = self.states.iter().zip(&self.names).filter(|(s, _)| **s != State::Arrived).map(|(_, n)| n.as_str()).collect();
        let arrived = self.arrived();
        let missing = match not.len() {
            0 => return format!("All {} had arrived.", files(arrived)),
            1 => format!("\"{}\" didn't", not[0]),
            n => format!("\"{}\" and {} more didn't", not[0], n - 1),
        };
        if self.names.len() == 1 {
            format!("\"{}\" didn't arrive; nothing of it was kept.", not[0])
        } else {
            format!("{} of {} arrived; {missing}. Nothing of a file cut off is kept.", arrived, files(self.names.len()))
        }
    }

    /// What a batch with a failure says below the reason.
    pub fn failed_text(&self) -> String {
        let n = self.names.len();
        let failed = self.states.iter().filter(|s| matches!(s, State::Failed(_))).count();
        match (n, failed) {
            (1, _) => String::new(),
            (_, 1) => format!("{} of {} arrived.", self.arrived(), files(n)),
            (_, f) => format!("{} of {} arrived; {f} didn't.", self.arrived(), files(n)),
        }
    }
}

/// "1 file", "12 files".
pub fn files(n: usize) -> String {
    if n == 1 {
        "1 file".into()
    } else {
        format!("{n} files")
    }
}

/// "18 MB/s".
pub fn speed(rate: f64) -> String {
    format!("{}/s", human_size(rate as u64))
}

/// "40 s left", "3 min left", "1 h 5 min left": rounded, so it doesn't jump.
pub fn time_left(secs: f64) -> String {
    let s = secs.max(0.0).round() as u64;
    if s < 10 {
        "a few seconds left".into()
    } else if s < 60 {
        format!("{} s left", s.div_ceil(5) * 5)
    } else if s < 3600 {
        format!("{} min left", s.div_ceil(60))
    } else {
        let m = s.div_ceil(60);
        format!("{} h {} min left", m / 60, m % 60)
    }
}

#[derive(Default)]
pub struct Uploads {
    pub batches: Vec<Batch>,
    next: u64,
}

impl Uploads {
    /// Something is still on its way (leaving the page asks first).
    pub fn running(&self) -> bool {
        self.batches.iter().any(|b| !b.over())
    }

    /// Stops everything at once, without a word (signing out); returns how many batches were still on
    /// their way (each one counted as busy).
    pub fn stop_all(&mut self) -> usize {
        let running = self.batches.iter().filter(|b| !b.over()).count();
        for b in &mut self.batches {
            for (_, s) in b.running.drain(..) {
                s.stop();
            }
        }
        self.batches.clear();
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

impl FileflopApp {
    /// Sends files (name, address, what), a few at a time, with the card showing how far they are.
    pub fn start_upload(&mut self, after: After, items: Vec<(String, String, Body)>) {
        if items.is_empty() {
            return;
        }
        let id = self.uploads.next;
        self.uploads.next += 1;
        let names = items.iter().map(|(n, _, _)| n.clone()).collect();
        let sizes = items.iter().map(|(_, _, b)| size_of(b)).collect();
        let mut batch = Batch::new(id, after, names, sizes);
        batch.queue = items.into_iter().enumerate().map(|(i, (_, url, body))| (i, url, body)).collect();
        self.uploads.batches.push(batch);
        self.busy += 1;
        net::leaving_asks(true);
        self.upload_more(id);
        // (The card appears after half a second, also when nothing else asks for a frame.)
        self.repaint_after(Duration::from_secs_f64(SHOW_AFTER + 0.05));
    }

    /// Starts the next files of a batch while fewer than `AT_ONCE` are on their way.
    fn upload_more(&mut self, id: u64) {
        let later = self.later();
        let Some(b) = self.uploads.find(id) else { return };
        while b.running.len() < AT_ONCE {
            let Some((i, url, body)) = b.queue.pop_front() else { break };
            b.states[i] = State::Sending;
            let (on_progress, on_done) = (later.clone(), later.clone());
            let progress = move |sent: f64| {
                on_progress(Box::new(move |app: &mut FileflopApp| app.upload_progress(id, i, sent.max(0.0) as u64)));
            };
            let done = move |answer: Result<(u16, Vec<u8>), String>| {
                on_done(Box::new(move |app: &mut FileflopApp| app.upload_done(id, i, answer)));
            };
            match net::send_with_progress(&url, body, progress, done) {
                Ok(sending) => b.running.push((i, sending)),
                Err(e) => b.states[i] = State::Failed(e),
            }
        }
        if b.over() {
            self.upload_over(id);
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
        b.running.retain(|(j, _)| *j != i);
        if b.states[i] != State::Sending {
            return;
        }
        if signed_out && self.user.is_some() {
            // (Signing out stops every upload, this one too.)
            self.signed_out();
            self.sign_in.error = Some("You were signed out. Please sign in again.".into());
            return;
        }
        match result {
            Ok(bytes) => {
                b.states[i] = State::Arrived;
                b.sent[i] = b.sizes[i];
                if b.names.len() == 1 {
                    b.said = serde_json::from_slice::<fileflop_shared::api::OpResult>(&bytes).ok().map(|r| r.text);
                }
            }
            Err(e) => b.states[i] = State::Failed(e),
        }
        let now = b.started.elapsed().as_secs_f64();
        b.note(now);
        self.upload_more(id);
    }

    /// A batch has nothing more on its way: the folder is read again; a batch that went well says so and
    /// goes, one with a failure stays on the card.
    fn upload_over(&mut self, id: u64) {
        let Some(b) = self.uploads.find(id) else { return };
        let (after, failed, n) = (b.after.clone(), b.failure().is_some(), b.names.len());
        let said = b.said.clone();
        self.busy = self.busy.saturating_sub(1);
        if !failed && !b.stopped {
            self.uploads.batches.retain(|b| b.id != id);
            let text = match &after {
                After::Tree(top) => format!("Uploaded \"{top}\" ({})", files(n)),
                _ if n == 1 => said.unwrap_or_else(|| "Uploaded 1 file".into()),
                _ => format!("Uploaded {}", files(n)),
            };
            self.toast(text);
        }
        net::leaving_asks(self.uploads.running());
        if after == After::Remote {
            self.remote_list();
        } else {
            self.reload();
        }
    }

    /// Cancel: what is on its way is stopped (the server keeps nothing of a file cut off), the rest isn't sent.
    pub fn stop_upload(&mut self, id: u64) {
        let Some(b) = self.uploads.find(id) else { return };
        if b.over() {
            return;
        }
        b.stop_sending();
        if !b.over() {
            // (Files sent whole are being put in place by the server: their answers end the batch.)
            return;
        }
        let after = b.after.clone();
        self.busy = self.busy.saturating_sub(1);
        net::leaving_asks(self.uploads.running());
        if after == After::Remote {
            self.remote_list();
        } else {
            self.reload();
        }
    }

    /// The card at the bottom right, one part per batch.
    pub fn uploads_ui(&mut self, ctx: &egui::Context) {
        let shown: Vec<u64> = self.uploads.batches.iter().filter(|b| b.over() || b.started.elapsed().as_secs_f64() >= SHOW_AFTER).map(|b| b.id).collect();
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
        ("Upload stopped".to_string(), pal.text)
    } else if let Some((name, _)) = &failure {
        let name = name.rsplit('/').next().unwrap_or(name);
        (format!("Couldn't upload \"{name}\""), pal.danger)
    } else {
        (format!("Uploading {}", b.what()), pal.text)
    };
    // The title, and the button on its right.
    let over = b.over();
    button_row(ui, |ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        if over {
            if soft_button(ui, "Dismiss", None, pal, false).clicked() {
                press = Some(Press::Dismiss);
            }
        } else if !b.finishing() && soft_button(ui, "Cancel", None, pal, false).clicked() {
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
            let mut t = failure.map(|(_, why)| why).unwrap_or_default();
            let more = b.failed_text();
            if !more.is_empty() {
                t = format!("{t} {more}");
            }
            t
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
    let left_words = if b.total() > 0 { format!("{} %  ·  {} of {}", (fraction * 100.0).floor() as u32, human_size(b.sent_total()), human_size(b.total())) } else { format!("{} of {}", b.arrived(), files(b.names.len())) };
    // Everything sent, the answer not there yet: the server is putting the file in its place.
    let right_words = if b.finishing() {
        "Finishing…".to_string()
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

/// Made-up uploads for the picture program (FILEFLOP_SHOT_UPLOAD): start, one, finishing, many, failed,
/// stopped, two (one and many at once).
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
        c.running = vec![(0, net::Sending), (1, net::Sending)];
        c.stop_sending();
        assert_eq!(c.states, [State::Sending, State::Stopped, State::Stopped]);
        assert_eq!(c.running.iter().map(|(i, _)| *i).collect::<Vec<_>>(), [0]);
        assert!(c.stopped && !c.over() && !c.finishing());
        let mut one = batch(&[5]);
        one.states = vec![State::Stopped];
        assert_eq!((one.what(), one.stopped_text()), ("\"f0.bin\"".to_string(), "\"f0.bin\" didn't arrive; nothing of it was kept.".to_string()));
        let mut empty = batch(&[0, 0]);
        empty.states[0] = State::Arrived;
        assert_eq!(empty.fraction(), 0.5, "empty files count by number");
    }

    #[test]
    fn time_left_is_rounded() {
        assert_eq!(time_left(3.0), "a few seconds left");
        assert_eq!(time_left(41.0), "45 s left");
        assert_eq!(time_left(61.0), "2 min left");
        assert_eq!(time_left(3600.0 + 5.0 * 60.0), "1 h 5 min left");
    }
}
