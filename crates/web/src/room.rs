//! The foot of the side list: how full the place shown is (a small drawn ring and one line: what its quota
//! allows, or else the disk it is on) and whether new files there are stored encrypted (a small drawn lock). Asked
//! from the server (`GET /api/room`) when the place changes and a moment after files changed, never every frame.

use crate::app::FileflopApp;
use crate::icons::{self, Icon};
use crate::lang::{t, tf};
use crate::model::human_size;
use crate::net;
use crate::theme::{font, Pal};
use crate::widgets::elided;
use eframe::egui::{self, Pos2, Rect, Sense, Shape, Stroke, Ui};
use fileflop_shared::api::Room;
use web_time::{Duration, Instant};

/// Changes heard are gathered this long before asking, and it is asked at most this often.
const GATHER: Duration = Duration::from_millis(1500);
const EVERY: Duration = Duration::from_secs(5);
/// While the place isn't counted yet, it is asked again this often.
const COUNTING: Duration = Duration::from_secs(15);
/// From this share of the quota (or of the disk) on, the ring is in the warning colour.
pub const ALMOST: f32 = 0.9;
/// How tall the foot is.
pub const HEIGHT: f32 = 40.0;

/// What the page knows about the room of the place shown.
#[derive(Default)]
pub struct RoomState {
    /// The place it is of (its id).
    of: Option<String>,
    asked: Option<Instant>,
    came: Option<Instant>,
    behind: Option<Instant>,
    pub room: Option<Room>,
}

/// What the ring and the line say.
#[derive(Debug, PartialEq)]
pub struct Said {
    /// How much of the ring is filled; None: no ring (nothing known).
    pub share: Option<f32>,
    pub line: String,
    pub tip: String,
    pub almost: bool,
}

/// The ring and the line for what the server said.
pub fn said(r: &Room) -> Option<Said> {
    // Your own files, or a shared section's (its name): two whole sentences each, so both translate.
    let mine = r.whose.is_empty();
    let whose = &r.whose;
    match (r.limit, r.used, r.disk) {
        (Some(limit), Some(used), _) => {
            let share = used as f32 / limit.max(1) as f32;
            let almost = share >= ALMOST;
            let (limit, left) = (human_size(limit), human_size(limit.saturating_sub(used)));
            let holes: &[(&str, &dyn std::fmt::Display)] = &[("whose", whose), ("limit", &limit), ("left", &left)];
            let tip = match (almost, mine) {
                (true, true) => tf("Almost full: your files may hold {limit}, and {left} is left. The trash counts too: empty it, or delete what isn't needed.", holes),
                (true, false) => tf("Almost full: {whose} may hold {limit}, and {left} is left. The trash counts too: empty it, or delete what isn't needed.", holes),
                (false, true) => tf("Your files may hold {limit}, and {left} is left. The trash counts too.", holes),
                (false, false) => tf("{whose} may hold {limit}, and {left} is left. The trash counts too.", holes),
            };
            Some(Said { share: Some(share), line: tf("{used} of {limit} used", &[("used", &human_size(used)), ("limit", &limit)]), tip, almost })
        }
        (Some(limit), None, _) => {
            let holes: &[(&str, &dyn std::fmt::Display)] = &[("whose", whose), ("limit", &human_size(limit))];
            Some(Said {
                share: Some(0.0),
                line: t("Not counted yet").into(),
                tip: if mine {
                    tf("Your files may hold {limit}. There are many files here: they are being counted, and until then nothing is refused for the quota.", holes)
                } else {
                    tf("{whose} may hold {limit}. There are many files here: they are being counted, and until then nothing is refused for the quota.", holes)
                },
                almost: false,
            })
        }
        (None, _, Some(d)) if d.total > 0 => {
            let share = 1.0 - d.free as f32 / d.total as f32;
            let almost = share >= ALMOST;
            let holes: &[(&str, &dyn std::fmt::Display)] = &[("free", &human_size(d.free)), ("total", &human_size(d.total))];
            let tip = if almost {
                tf("Almost full: the disk this place is on has {free} free of {total}.", holes)
            } else {
                tf("The disk this place is on has {free} free of {total}. There is no quota here.", holes)
            };
            Some(Said { share: Some(share), line: tf("{free} free of {total}", holes), tip, almost })
        }
        _ => None,
    }
}

/// The lock's words and what they mean (the server's note on the encrypting, as it said it, after them).
pub fn lock_words(r: &Room) -> (&'static str, String) {
    let base = if r.encrypted { t("New files here are stored encrypted on the server's disk.") } else { t("New files here are stored as they are, not encrypted.") };
    let tip = if r.encryption_note.is_empty() { base.to_string() } else { format!("{base} {}", r.encryption_note) };
    (if r.encrypted { t("Encrypted") } else { t("Not encrypted") }, tip)
}

impl FileflopApp {
    /// Files changed: the room is asked again a moment later.
    pub(crate) fn room_behind(&mut self) {
        self.room_state.behind.get_or_insert(Instant::now());
    }

    /// Asks for the room of the place shown when it changed, a moment after files changed, and now and then
    /// while it is being counted.
    pub(crate) fn keep_room(&mut self, ctx: &egui::Context) {
        let of = if self.user.is_some() && self.place != crate::app::Place::Remote { self.place_root_id() } else { String::new() };
        if of.is_empty() {
            self.room_state = RoomState::default();
            return;
        }
        if self.room_state.of.as_deref() != Some(of.as_str()) {
            self.room_state = RoomState { of: Some(of.clone()), ..Default::default() };
        }
        if self.room_state.asked.is_some() {
            return;
        }
        let now = Instant::now();
        let counting = self.room_state.room.as_ref().is_some_and(|r| r.limit.is_some() && r.used.is_none());
        let due = match (self.room_state.came, self.room_state.behind) {
            (None, _) => now,
            (Some(came), Some(b)) => (b + GATHER).max(came + EVERY),
            (Some(came), None) if counting => came + COUNTING,
            (Some(_), None) => return,
        };
        if due > now {
            ctx.request_repaint_after(due - now);
            return;
        }
        let asked = now;
        self.room_state.asked = Some(asked);
        let root = of;
        self.get(net::url("/api/room", &[("root", &root)]), move |app, r: Result<Room, String>| {
            if app.room_state.asked != Some(asked) || app.room_state.of.as_deref() != Some(root.as_str()) {
                return;
            }
            app.room_state.asked = None;
            app.room_state.came = Some(Instant::now());
            if app.room_state.behind.is_some_and(|b| b < asked) {
                app.room_state.behind = None;
            }
            // (Not known, as for a place that can't be reached: the line of before.)
            app.room_state.room = r.ok().map(made_up_or);
        });
    }

    /// The foot of the side list, in `rect`: the ring and its line, and the lock under it. False: nothing is
    /// known about the room, so nothing was drawn.
    pub fn side_room(&self, ui: &mut Ui, rect: Rect) -> bool {
        let Some(r) = self.room_state.room.as_ref() else { return false };
        let pal = self.pal;
        let s = said(r);
        let x = rect.min.x + 10.0;
        let text_x = if s.as_ref().is_some_and(|s| s.share.is_some()) { x + 36.0 } else { x };
        let width = rect.max.x - text_x - 6.0;
        let top = Rect::from_min_max(Pos2::new(rect.min.x, rect.min.y), Pos2::new(rect.max.x, rect.min.y + 22.0));
        if let Some(s) = &s {
            if let Some(share) = s.share {
                ring(ui.painter(), Pos2::new(x + 14.0, rect.min.y + 20.0), 13.0, share, s.almost, &pal);
            }
            let g = elided(ui.painter(), &s.line, font(12.5), if s.almost { pal.danger } else { pal.text }, width);
            ui.painter().galley(Pos2::new(text_x, top.center().y - g.size().y / 2.0 + 2.0), g, pal.text);
            ui.interact(Rect::from_min_max(rect.min, Pos2::new(rect.max.x, rect.min.y + 22.0)), ui.scope_id().with("room-line"), Sense::hover()).on_hover_text(&s.tip);
        }
        let (word, tip) = lock_words(r);
        let low = Rect::from_min_max(Pos2::new(rect.min.x, rect.min.y + 22.0), rect.max);
        let ink = if r.encrypted { pal.subtle } else { pal.faint };
        let y = if s.is_some() { low.min.y + 9.0 } else { top.center().y };
        icons::draw(ui.painter(), Rect::from_center_size(Pos2::new(text_x + 6.0, y - 0.5), egui::vec2(14.0, 14.0)), if r.encrypted { Icon::Lock } else { Icon::Unlocked }, ink);
        let g = elided(ui.painter(), word, font(11.5), ink, width - 18.0);
        ui.painter().galley(Pos2::new(text_x + 18.0, y - g.size().y / 2.0), g, ink);
        ui.interact(if s.is_some() { low } else { top }, ui.scope_id().with("room-lock"), Sense::hover()).on_hover_text(tip);
        true
    }
}

/// A ring of `share` (0 to 1) around `center`: the track in the border colour, the used part in the accent (the
/// warning colour when `almost`), starting at the top and going round clockwise.
fn ring(p: &egui::Painter, center: Pos2, radius: f32, share: f32, almost: bool, pal: &Pal) {
    let width = 3.5;
    p.circle_stroke(center, radius, Stroke::new(width, pal.border));
    let share = share.clamp(0.0, 1.0);
    if share <= 0.0 {
        return;
    }
    // (At least a small piece, so a little used still shows.)
    let sweep = (share * std::f32::consts::TAU).max(0.12);
    let n = ((sweep / std::f32::consts::TAU) * 64.0).ceil().max(3.0) as usize;
    let start = -std::f32::consts::FRAC_PI_2;
    let pts: Vec<Pos2> = (0..=n).map(|i| start + sweep * i as f32 / n as f32).map(|a| Pos2::new(center.x + radius * a.cos(), center.y + radius * a.sin())).collect();
    p.add(Shape::line(pts, Stroke::new(width, if almost { pal.danger } else { pal.accent })));
}

/// For the picture program: made-up figures instead of the server's (`FILEFLOP_SHOT_ROOM`).
#[cfg(not(target_arch = "wasm32"))]
fn made_up_or(r: Room) -> Room {
    let Ok(how) = std::env::var("FILEFLOP_SHOT_ROOM") else { return r };
    let parts: Vec<&str> = how.split(',').collect();
    let mut out = r;
    let gb = 1_000_000_000u64;
    match parts.first().copied().unwrap_or_default() {
        "10" => (out.limit, out.used) = (Some(50 * gb), Some(5 * gb + 200_000_000)),
        "95" => (out.limit, out.used) = (Some(50 * gb), Some(47 * gb + 600_000_000)),
        "counting" => (out.limit, out.used) = (Some(50 * gb), None),
        "disk" => (out.limit, out.used, out.disk) = (None, None, Some(fileflop_shared::api::Disk { free: 420 * gb, total: 2000 * gb })),
        "disk-full" => (out.limit, out.used, out.disk) = (None, None, Some(fileflop_shared::api::Disk { free: 60 * gb, total: 2000 * gb })),
        _ => {}
    }
    if parts.contains(&"sealed") {
        out.encrypted = true;
    }
    if parts.contains(&"open") {
        out.encrypted = false;
    }
    if parts.contains(&"converting") {
        out.encrypted = true;
        out.encryption_note = "The files that were here before are being encrypted now (120 of 800 done).".into();
    }
    out
}

#[cfg(target_arch = "wasm32")]
fn made_up_or(r: Room) -> Room {
    r
}

#[cfg(test)]
mod tests {
    use super::*;
    use fileflop_shared::api::Disk;

    /// A browser has no `std::time::Instant` (the page stops at the first use): the page's files take theirs from
    /// `web_time`. The tools that never run in a browser are left out.
    #[test]
    fn the_page_never_asks_the_systems_own_clock() {
        fn files(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
            for e in std::fs::read_dir(dir).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    files(&p, out);
                } else if p.extension().is_some_and(|x| x == "rs") {
                    out.push(p);
                }
            }
        }
        let mut all = Vec::new();
        files(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut all);
        assert!(all.len() > 40);
        let wrong = ["std::time::Instant", "std::time::{Duration, Instant", "std::time::{Instant", "std::time::SystemTime", "SystemTime::now"];
        for p in all {
            let name = p.file_name().unwrap().to_string_lossy().to_string();
            if ["picture.rs", "measure.rs", "net.rs"].contains(&name.as_str()) {
                continue;
            }
            let text = std::fs::read_to_string(&p).unwrap();
            for (n, line) in text.lines().enumerate() {
                // (This test's own list.)
                if line.contains("let wrong = [") || line.trim_start().starts_with("//") {
                    continue;
                }
                assert!(!wrong.iter().any(|w| line.contains(w)), "{}:{}: the system's clock; use web_time", p.display(), n + 1);
            }
        }
    }

    #[test]
    fn the_line_says_the_quota_or_else_the_disk() {
        let gb = 1_000_000_000u64;
        let quota = Room { limit: Some(50 * gb), used: Some(12_400_000_000), ..Default::default() };
        let s = said(&quota).unwrap();
        assert_eq!((s.line.as_str(), s.almost), ("12.4 GB of 50.0 GB used", false));
        assert!(s.tip.starts_with("Your files may hold 50.0 GB, and 37.6 GB is left."), "{}", s.tip);
        // From 90 % on: the warning colour, and said in words.
        let full = Room { limit: Some(50 * gb), used: Some(46 * gb), whose: "Team".into(), ..Default::default() };
        let s = said(&full).unwrap();
        assert!(s.almost && s.tip.starts_with("Almost full: Team may hold"), "{}", s.tip);
        // Not counted yet.
        let s = said(&Room { limit: Some(gb), ..Default::default() }).unwrap();
        assert_eq!(s.line, "Not counted yet");
        // No quota: the disk.
        let disk = Room { disk: Some(Disk { free: 420 * gb, total: 2000 * gb }), ..Default::default() };
        let s = said(&disk).unwrap();
        assert_eq!((s.line.as_str(), s.almost), ("420 GB free of 2.0 TB", false));
        // Nothing known: no ring, no line.
        assert_eq!(said(&Room::default()), None);
        // The lock.
        assert_eq!(lock_words(&Room { encrypted: true, ..Default::default() }).0, "Encrypted");
        let (w, tip) = lock_words(&Room { encryption_note: "Something more.".into(), ..Default::default() });
        assert_eq!((w, tip.as_str()), ("Not encrypted", "New files here are stored as they are, not encrypted. Something more."));
    }
}
