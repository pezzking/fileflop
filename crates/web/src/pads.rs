//! The Scratchpad: pads of plain text that are kept by themselves and show in every open browser at
//! once, with their history. How a pad stays in step with the server is in `fileflop_shared::pad`.

use crate::app::{Dialog, FileflopApp, Place};
use crate::icons::{self, Icon};
use crate::lang::{t, tf, tn};
use crate::model;
use crate::net;
use crate::theme::{display, font, mono};
use crate::widgets::*;
use eframe::egui::{self, Align, Align2, CornerRadius, Frame, Layout, Margin, Pos2, Rect, RichText, ScrollArea, Sense, Stroke, StrokeKind, Ui};
use fileflop_shared::api::OpResult;
use fileflop_shared::pad::*;
use web_time::{Duration, Instant};

const LIST_WIDTH: f32 = 250.0;
/// From this width the Markdown preview is beside the text; below it, instead of it.
const BOTH_FROM: f32 = 620.0;
const HISTORY_WIDTH: f32 = 250.0;
/// An edit the server didn't confirm within this time is asked after.
const ASK_AFTER: Duration = Duration::from_secs(4);
/// And asked again when no answer came within this time.
const ASK_AGAIN: Duration = Duration::from_secs(10);

/// The text of an earlier version, as the server sends it.
#[derive(serde::Deserialize)]
struct Text {
    text: String,
}

#[derive(Default)]
pub struct PadsState {
    pub list: Vec<PadInfo>,
    pub loaded: bool,
    pub open: Option<OpenPad>,
    /// The pad that is being fetched.
    opening: Option<String>,
    /// In a narrow window: the list is shown instead of the pad.
    show_list: bool,
    /// The pads removed in the last month, and whether their list is shown instead of the pads.
    removed: Vec<PadInfo>,
    show_removed: bool,
    /// Words the list is filtered by, and what the server found for them (pad_find.rs).
    pub(crate) filter: String,
    pub(crate) find: crate::pad_find::PadFind,
    /// The pad is being drawn beside the files (the split view): its top line is the short one.
    split_now: bool,
    /// The pads were asked for from the split view (once).
    asked: bool,
    /// Where the person was before the Scratchpad took the whole view: the split view goes back there.
    pub(crate) from: Option<Place>,
}

/// The split view: the strip of pads at its right, and how narrow and wide the pad may be.
const STRIP_WIDTH: f32 = 44.0;
pub const SPLIT_LEAST: f32 = 430.0;
/// What the files keep beside the pad.
pub const SPLIT_LEAVES: f32 = 380.0;

/// The right-click menu of a pad: its colour. The number chosen (0: none), if one was.
fn pad_colour_menu(ui: &mut Ui, now: u8, pal: &crate::theme::Pal) -> Option<u8> {
    let mut chosen = None;
    ui.set_width(196.0);
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.add_space(8.0);
        ui.label(RichText::new(t("Colour")).font(font(12.0)).color(pal.faint));
    });
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        ui.add_space(6.0);
        for (i, (name, _)) in crate::theme::PAD_COLORS.iter().enumerate() {
            let n = i as u8 + 1;
            let (rect, resp) = ui.allocate_exact_size(egui::vec2(26.0, 26.0), Sense::click());
            let c = crate::theme::pad_color(n).unwrap_or(pal.raised);
            ui.painter().circle_filled(rect.center(), if resp.hovered() { 10.0 } else { 9.0 }, c);
            if now == n {
                ui.painter().circle_stroke(rect.center(), 12.0, Stroke::new(1.5, pal.text));
            }
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(crate::lang::look(name)).clicked() {
                chosen = Some(n);
            }
        }
    });
    ui.add_space(2.0);
    if now != 0 && menu_row(ui, Icon::Close, t("No colour"), pal, false) {
        chosen = Some(0);
    }
    if chosen.is_some() {
        ui.close();
    }
    chosen
}

/// A choice from the menu of how the text is shown.
#[derive(Clone, Copy)]
enum View {
    Wrap(bool),
    Preview(bool),
    Size(u8),
}

/// The name the server gives a pad made without one.
const NEW_TITLE: &str = "Untitled pad";

/// Looking for words in the open pad.
#[derive(Default)]
struct Find {
    open: bool,
    query: String,
    /// Where each find starts, in characters; `len` characters long.
    hits: Vec<usize>,
    len: usize,
    /// The find that is shown.
    at: usize,
    /// What `hits` was made from: the words and a mark of the text.
    made_from: (String, u64),
    focus: bool,
    /// The editor goes to the find that is shown.
    go: bool,
    /// Asked for in the top line, done where the text is: the next find (1) or the one before (-1); stop looking.
    step: i32,
    close: bool,
}

/// Where `query` is in `text`, in characters, whatever the capitals. No finds inside each other.
fn find_all(text: &str, query: &str) -> Vec<usize> {
    let low = |c: char| c.to_lowercase().next().unwrap_or(c);
    let q: Vec<char> = query.chars().map(low).collect();
    let mut hits = Vec::new();
    if q.is_empty() {
        return hits;
    }
    let t: Vec<char> = text.chars().map(low).collect();
    let mut i = 0;
    while i + q.len() <= t.len() && hits.len() < MOST_FINDS {
        if t[i] == q[0] && t[i..i + q.len()] == q[..] {
            hits.push(i);
            i += q.len();
        } else {
            i += 1;
        }
    }
    hits
}

/// More finds than this aren't counted.
const MOST_FINDS: usize = 10_000;

/// For each line of `old`: isn't it anywhere in `now`?
fn lines_not_in(old: &str, now: &str) -> Vec<bool> {
    let have: std::collections::HashSet<&str> = now.lines().collect();
    old.split_inclusive('\n').map(|l| !have.contains(l.trim_end_matches(['\n', '\r']))).collect()
}

/// The boxes of the check lines of a text ("- [ ] milk", "  * [x] eggs"): where each "[" is, in characters,
/// and whether it is ticked. Not in a fenced block of code, where Markdown doesn't see them either.
fn check_boxes(text: &str) -> Vec<(usize, bool)> {
    let mut boxes = Vec::new();
    let (mut at, mut fence): (usize, Option<&str>) = (0, None);
    for line in text.split_inclusive('\n') {
        let body = line.trim_end_matches(['\n', '\r']);
        let lead = body.len() - body.trim_start_matches([' ', '\t']).len();
        let rest = &body[lead..];
        // A fence opens with three ` or ~ (indented less than four) and closes with the same.
        let fence_mark = ["```", "~~~"].into_iter().find(|m| rest.starts_with(m) && lead < 4);
        match (fence, fence_mark) {
            (None, Some(m)) => fence = Some(m),
            (Some(open), Some(m)) if open == m && rest.trim_end().chars().all(|c| c == m.chars().next().unwrap_or('`')) => fence = None,
            (None, None) => {
                let b = rest.as_bytes();
                let boxed = b.len() >= 5 && matches!(b[0], b'-' | b'*' | b'+') && b[1] == b' ' && b[2] == b'[' && matches!(b[3], b' ' | b'x' | b'X') && b[4] == b']' && (b.len() == 5 || matches!(b[5], b' ' | b'\t'));
                if boxed {
                    boxes.push((at + body[..lead].chars().count() + 2, b[3] != b' '));
                }
            }
            _ => {}
        }
        at += line.chars().count();
    }
    boxes
}

/// `text` with the box whose "[" is at character `at` ticked, or unticked when it was: exactly the one
/// character inside it changes. None when there is no box there (the text changed meanwhile).
fn toggle_box(text: &str, at: usize) -> Option<String> {
    let mut chars = text.char_indices().skip(at);
    let (_, open) = chars.next()?;
    let (inside, mark) = chars.next()?;
    let (_, close) = chars.next()?;
    let new = match (open, mark, close) {
        ('[', ' ', ']') => 'x',
        ('[', 'x' | 'X', ']') => ' ',
        _ => return None,
    };
    let mut out = String::with_capacity(text.len());
    out.push_str(&text[..inside]);
    out.push(new);
    out.push_str(&text[inside + 1..]);
    Some(out)
}

/// How many words a text has, and how many characters (line breaks not counted).
fn counts(text: &str) -> (usize, usize) {
    (text.split_whitespace().count(), text.chars().filter(|c| !matches!(c, '\n' | '\r')).count())
}

/// "128 words · 742 characters".
fn counts_words(words: usize, chars: usize) -> String {
    tf("{words} · {characters}", &[("words", &tn(words, "1 word", "{n} words")), ("characters", &tn(chars, "1 character", "{n} characters"))])
}

/// Which pad of the list (`ids`, as shown) comes `step` places from the one open now (`now`): the first
/// when none is open, and no further than either end.
fn step_in(ids: &[String], now: Option<&str>, step: i32) -> Option<usize> {
    if ids.is_empty() {
        return None;
    }
    match now.and_then(|id| ids.iter().position(|i| i == id)) {
        Some(at) => Some((at as i64 + step as i64).clamp(0, ids.len() as i64 - 1) as usize),
        None => Some(0),
    }
}

/// The keys of the Scratchpad, as said on the page: a new pad, and the pad above or below. (Alt with a letter
/// types a character on a Mac, and Ctrl+N and Ctrl+Tab are the browser's: so Alt with Enter and the arrows.)
fn keys_said(ctx: &egui::Context) -> (&'static str, &'static str) {
    if ctx.os() == egui::os::OperatingSystem::Mac {
        ("Option+Return", t("Option+Up and Option+Down"))
    } else {
        ("Alt+Enter", t("Alt+Up and Alt+Down"))
    }
}

fn mark_of(text: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut h);
    h.finish()
}

pub struct OpenPad {
    pub client: PadClient,
    /// Whose it is and who may do what (pad_share.rs), as the list says.
    pub info: PadInfo,
    /// What the editor holds.
    editor: String,
    title: String,
    kept_title: String,
    /// When the edit that is on its way was sent.
    sent_at: Option<Instant>,
    /// "What did I miss?" is being asked.
    /// Since when the server is being asked what this page missed.
    asking: Option<Instant>,
    problem: Option<String>,
    history_open: bool,
    history: Option<Vec<PadVersion>>,
    /// An earlier version that is being looked at.
    looking: Option<(PadVersion, String)>,
    /// For each line of that version: it isn't in the pad as it is now.
    looking_marks: Vec<bool>,
    find: Find,
    /// Edits from elsewhere the cursor still has to follow.
    cursor_moves: Vec<OperationSeq>,
    /// The text takes the cursor at the next frame.
    focus: bool,
    /// The title takes the cursor at the next frame: a pad opens with the cursor in its name.
    focus_title: bool,
    /// The text read as Markdown for the preview, and the mark of the text it was read from.
    preview: Option<(u64, Vec<crate::markdown::Block>)>,
    /// The boxes of the check lines (`check_boxes`), and the mark of the text they were found in.
    boxes: Option<(u64, Vec<(usize, bool)>)>,
    /// The words and characters of the text (`counts`), and the mark of the text they were counted in.
    counted: Option<(u64, (usize, usize))>,
}

impl OpenPad {
    fn new(open: &PadOpen) -> OpenPad {
        OpenPad {
            client: PadClient::new(open, &net::page_name()),
            info: open.info.clone(),
            editor: open.text.clone(),
            title: open.info.title.clone(),
            kept_title: open.info.title.clone(),
            sent_at: None,
            asking: None,
            problem: None,
            history_open: false,
            history: None,
            looking: None,
            looking_marks: Vec::new(),
            find: Find::default(),
            cursor_moves: Vec::new(),
            focus: false,
            focus_title: true,
            preview: None,
            boxes: None,
            counted: None,
        }
    }

    fn id(&self) -> &str {
        &self.client.pad
    }

    /// An earlier version is shown instead of the text.
    pub fn looking_back(&self) -> bool {
        self.looking.is_some()
    }

    /// An edit the server took.
    fn took(&mut self, edit: &PadEdit) -> Took {
        let took = self.client.server(edit);
        match &took {
            Took::Theirs(op) => {
                self.editor = self.client.text.clone();
                self.cursor_moves.push(op.clone());
            }
            Took::Mine => {
                self.sent_at = None;
                self.problem = None;
            }
            Took::Old | Took::Gap => {}
        }
        took
    }
}

impl FileflopApp {
    fn pad_is(&self, id: &str) -> bool {
        self.pads.open.as_ref().map(|p| p.id() == id).unwrap_or(false)
    }

    /// Arriving at the Scratchpad: the list, and the pad used last.
    pub fn pads_arrived(&mut self) {
        self.pads_load();
    }

    pub fn pads_load(&mut self) {
        self.get("/api/pads/removed".into(), |app, r: Result<Vec<PadInfo>, String>| {
            if let Ok(list) = r {
                app.pads.show_removed &= !list.is_empty();
                app.pads.removed = list;
            }
        });
        self.get("/api/pads".into(), |app, r: Result<Vec<PadInfo>, String>| match r {
            Ok(list) => {
                app.pads.list = list;
                app.pads.loaded = true;
                // A pad that was removed elsewhere closes here.
                if let Some(id) = app.pads.open.as_ref().map(|p| p.id().to_string()) {
                    match app.pads.list.iter().find(|p| p.id == id) {
                        None => {
                            let info = app.pads.open.as_ref().map(|p| p.info.clone()).unwrap_or_default();
                            app.pad_lost(&info);
                        }
                        Some(info) => {
                            let title = info.title.clone();
                            let listed = info.clone();
                            if let Some(p) = &mut app.pads.open {
                                p.info = listed;
                                if p.title == p.kept_title {
                                    p.title = title.clone();
                                }
                                p.kept_title = title;
                            }
                        }
                    }
                }
                if app.pads.open.is_none() && app.pads.opening.is_none() && app.place == Place::Pads {
                    if let Some(first) = app.pads.list.first().map(|p| p.id.clone()) {
                        app.pad_open(&first);
                    }
                }
            }
            Err(e) => app.oops(e),
        });
    }

    pub fn pad_open(&mut self, id: &str) {
        if self.pad_is(id) {
            self.pads.show_list = false;
            return;
        }
        self.pads.opening = Some(id.to_string());
        let wanted = id.to_string();
        self.get(net::url("/api/pad", &[("pad", id)]), move |app, r: Result<PadOpen, String>| {
            if app.pads.opening.as_deref() != Some(wanted.as_str()) {
                return;
            }
            app.pads.opening = None;
            match r {
                Ok(open) => {
                    app.pads.open = Some(OpenPad::new(&open));
                    app.pads.show_list = false;
                }
                Err(e) => {
                    app.oops(e);
                    app.pads_load();
                }
            }
        });
    }

    /// Opens the pad `step` places below the open one in the list as it is shown (above, when negative).
    fn pad_step(&mut self, step: i32) {
        let shown: Vec<String> = self.pads_shown().into_iter().map(|p| p.id).collect();
        // (While one is still being fetched, from that one: several presses go on as far.)
        let now = self.pads.opening.clone().or_else(|| self.pads.open.as_ref().map(|p| p.id().to_string()));
        if let Some(at) = step_in(&shown, now.as_deref(), step) {
            let id = shown[at].clone();
            self.pad_open(&id);
        }
    }

    /// Makes a pad and opens it in the Scratchpad.
    pub fn pad_new(&mut self, title: &str, text: &str) {
        if !self.may().pad {
            return self.oops(t("You may not use the Scratchpad. Ask an admin."));
        }
        self.post("/api/pad/new", &PadNew { title: title.to_string(), text: text.to_string() }, |app, r: Result<PadInfo, String>| match r {
            Ok(info) => {
                app.go(Place::Pads);
                app.pad_open(&info.id);
                app.pads_load();
            }
            Err(e) => app.oops(e),
        });
    }

    /// A new pad with a copy of a text file's text.
    pub fn pad_from_file(&mut self, path: &std::path::Path) {
        if !self.may().pad {
            return self.oops(t("You may not use the Scratchpad. Ask an admin."));
        }
        let body = PadFile { pad: String::new(), root: self.root_id(), path: path.to_string_lossy().to_string(), name: String::new() };
        self.post("/api/pad/from-file", &body, |app, r: Result<PadInfo, String>| match r {
            Ok(info) => {
                app.go(Place::Pads);
                app.pad_open(&info.id);
                app.pads_load();
            }
            Err(e) => app.oops(e),
        });
    }

    /// A copy of the open pad as a file in the folder that was shown last.
    pub fn do_pad_to_file(&mut self, name: &str) -> Result<(), String> {
        crate::app::valid_name(name)?;
        let Some(pad) = self.pads.open.as_ref().map(|p| p.id().to_string()) else { return Ok(()) };
        let body = PadFile { pad, root: self.root_id(), path: self.rel_dir(), name: name.trim().to_string() };
        self.post("/api/pad/to-file", &body, |app, r: Result<OpResult, String>| match r {
            Ok(done) => {
                app.toast(done.text);
                // The folder's list has a new file in it.
                app.reload();
            }
            Err(e) => app.oops(e),
        });
        Ok(())
    }

    /// The folder files are being looked at in, as the server knows it ("/", "/Projects").
    fn rel_dir(&self) -> String {
        self.current_dir().to_string_lossy().to_string()
    }

    pub fn pad_remove(&mut self, id: &str) {
        let id = id.to_string();
        self.post("/api/pad/remove", &PadRef { pad: id.clone(), version: String::new() }, move |app, r: Result<(), String>| {
            match r {
                Ok(()) => {
                    if app.pad_is(&id) {
                        app.pads.open = None;
                    }
                    app.toast(t("Removed the pad. It stays under \"Removed pads\" for 30 days."));
                }
                Err(e) => app.oops(e),
            }
            app.pads_load();
        });
    }

    /// Puts a removed pad back in the list and opens it.
    fn pad_bring_back(&mut self, name: &str) {
        self.post("/api/pad/bring-back", &PadRef { pad: name.to_string(), version: String::new() }, |app, r: Result<PadInfo, String>| {
            match r {
                Ok(info) => {
                    app.pads.show_removed = false;
                    app.pads.show_list = false;
                    app.pad_open(&info.id);
                    app.toast(tf("\"{title}\" is back, with its history.", &[("title", &info.title)]));
                }
                Err(e) => app.oops(e),
            }
            app.pads_load();
        });
    }

    /// Pins a pad to the top of the list, or takes the pin away. The list shows it at once.
    fn pad_pin(&mut self, id: &str, pinned: bool) {
        if let Some(p) = self.pads.list.iter_mut().find(|p| p.id == id) {
            p.pinned = pinned;
        }
        sort_pads(&mut self.pads.list);
        self.post("/api/pad/pin", &PadPin { pad: id.to_string(), pinned }, |app, r: Result<PadInfo, String>| {
            if let Err(e) = r {
                app.oops(e);
            }
            app.pads_load();
        });
    }

    fn pad_rename(&mut self) {
        let Some(p) = &mut self.pads.open else { return };
        if p.title.trim() == p.kept_title || p.title.trim().is_empty() {
            p.title = p.kept_title.clone();
            return;
        }
        let body = PadRename { pad: p.id().to_string(), title: p.title.clone() };
        self.post("/api/pad/rename", &body, |app, r: Result<PadInfo, String>| match r {
            Ok(info) => {
                if let Some(p) = app.pads.open.as_mut().filter(|p| p.id() == info.id) {
                    p.title = info.title.clone();
                    p.kept_title = info.title.clone();
                }
                app.pads_load();
            }
            Err(e) => app.oops(e),
        });
    }

    // ───────────────────────── staying in step ─────────────────────────

    /// News of an edit, from the connection the server keeps open.
    pub fn pad_news(&mut self, edit: PadEdit) {
        let Some(p) = self.pads.open.as_mut().filter(|p| p.id() == edit.pad) else { return };
        if p.took(&edit) == Took::Gap {
            self.pad_ask();
        }
    }

    /// Asks the server what this page missed (the news was away, or an edit wasn't confirmed).
    pub fn pad_ask(&mut self) {
        let Some(p) = self.pads.open.as_mut() else { return };
        // (An answer that stays away, on a connection that died, doesn't keep it from asking again.)
        if p.asking.is_some_and(|t| t.elapsed() < ASK_AGAIN) {
            return;
        }
        p.asking = Some(Instant::now());
        let (id, epoch, revision) = (p.id().to_string(), p.client.epoch.clone(), p.client.revision.to_string());
        let wanted = id.clone();
        self.get(net::url("/api/pad/since", &[("pad", &id), ("epoch", &epoch), ("revision", &revision)]), move |app, r: Result<PadSince, String>| {
            let Some(p) = app.pads.open.as_mut().filter(|p| p.id() == wanted) else { return };
            p.asking = None;
            match r {
                Ok(PadSince::Edits(edits)) => {
                    for e in &edits {
                        p.took(e);
                    }
                }
                Ok(PadSince::Anew(open)) => {
                    // After a restart of the server what wasn't confirmed is typed again on top; a page
                    // that only fell far behind takes what the server has.
                    let restarted = open.epoch != p.client.epoch;
                    p.client.anew(&open, restarted);
                    p.editor = p.client.text.clone();
                    p.sent_at = None;
                }
                Err(e) if e == GONE => {
                    let info = p.info.clone();
                    app.pad_lost(&info);
                    app.pads_load();
                    return;
                }
                Err(e) => {
                    p.problem = Some(e);
                    return;
                }
            }
            // An edit the server never got goes again (it takes the same edit only once).
            if let Some(send) = p.client.again() {
                app.pad_send(send);
            }
        });
    }

    fn pad_send(&mut self, send: PadSend) {
        if let Some(p) = &mut self.pads.open {
            p.sent_at = Some(Instant::now());
        }
        let wanted = send.pad.clone();
        self.post("/api/pad/edit", &send, move |app, r: Result<usize, String>| {
            let news_open = app.news_open();
            let Some(p) = app.pads.open.as_mut().filter(|p| p.id() == wanted) else { return };
            match r {
                // (That it was taken is heard on the news; without the news it is asked for.)
                Ok(_) if !news_open => app.pad_ask(),
                Ok(_) => {}
                Err(e) if e == BEHIND => app.pad_ask(),
                Err(e) if e == GONE => {
                    let info = p.info.clone();
                    app.pad_lost(&info);
                    app.pads_load();
                }
                // Made read only meanwhile: what was typed last isn't kept; the pad opens again as it is.
                Err(e) if e == READ_ONLY => {
                    app.pads.open = None;
                    app.oops(t("You can only read this pad now. What you typed last wasn't kept."));
                    app.pad_open(&wanted);
                    app.pads_load();
                }
                Err(e) => p.problem = Some(e),
            }
        });
    }

    /// Every frame: sends what was typed, and asks after an edit that stays unconfirmed.
    pub fn pad_pump(&mut self, ctx: &egui::Context) {
        let Some(p) = self.pads.open.as_mut() else { return };
        if self.user.is_none() {
            self.pads = PadsState::default();
            return;
        }
        if let Some(send) = p.client.to_send() {
            self.pad_send(send);
            return;
        }
        if !p.client.in_step() {
            ctx.request_repaint_after(Duration::from_millis(500));
            if p.sent_at.map(|t| t.elapsed() > ASK_AFTER).unwrap_or(false) {
                p.sent_at = Some(Instant::now());
                self.pad_ask();
            }
        }
    }

    /// Puts a line into the open pad at the cursor (on a line of its own), as if typed there: the place of
    /// a file put into the pad (pad_paste.rs). False when that pad isn't open now or can't take it.
    pub fn pad_insert_line(&mut self, pad: &str, line: &str) -> bool {
        let ctx = self.ctx.clone();
        let Some(p) = self.pads.open.as_mut().filter(|p| p.id() == pad && !p.info.read_only && p.looking.is_none()) else { return false };
        let id = egui::Id::unique(("pad-editor", pad));
        let state = egui::TextEdit::load_state(&ctx, id);
        let chars: Vec<char> = p.editor.chars().collect();
        let at = state.as_ref().and_then(|s| s.cursor.char_range()).map(|r| r.primary.index.0.max(r.secondary.index.0)).unwrap_or(chars.len()).min(chars.len());
        let before = if at > 0 && chars[at - 1] != '\n' { "\n" } else { "" };
        let after = if chars.get(at) == Some(&'\n') { "" } else { "\n" };
        let byte = p.editor.char_indices().nth(at).map(|(b, _)| b).unwrap_or(p.editor.len());
        let mut text = p.editor.clone();
        text.insert_str(byte, &format!("{before}{line}{after}"));
        if text.len() > MOST_TEXT {
            return false;
        }
        p.editor = text;
        p.client.typed(&p.editor);
        // The cursor goes to the end of the line put in.
        let end = egui::text::CCursor::new(at + before.len() + line.chars().count());
        let mut state = state.unwrap_or_default();
        state.cursor.set_char_range(Some(egui::text::CCursorRange::one(end)));
        egui::TextEdit::store_state(&ctx, id, state);
        p.focus = true;
        true
    }

    // ───────────────────────── history ─────────────────────────

    fn pad_history(&mut self) {
        let Some(p) = &self.pads.open else { return };
        let id = p.id().to_string();
        self.get(net::url("/api/pad/versions", &[("pad", &id)]), move |app, r: Result<Vec<PadVersion>, String>| {
            let Some(p) = app.pads.open.as_mut().filter(|p| p.id() == id) else { return };
            match r {
                Ok(v) => p.history = Some(v),
                Err(e) => app.oops(e),
            }
        });
    }

    fn pad_look(&mut self, version: PadVersion) {
        let Some(p) = &self.pads.open else { return };
        let id = p.id().to_string();
        self.get(net::url("/api/pad/version", &[("pad", &id), ("version", &version.id)]), move |app, r: Result<Text, String>| {
            let Some(p) = app.pads.open.as_mut().filter(|p| p.id() == id) else { return };
            match r {
                Ok(t) => {
                    p.looking_marks = lines_not_in(&t.text, &p.editor);
                    p.looking = Some((version, t.text));
                }
                Err(e) => app.oops(e),
            }
        });
    }

    fn pad_restore(&mut self, version: &str) {
        let Some(p) = &self.pads.open else { return };
        let id = p.id().to_string();
        self.post("/api/pad/restore", &PadRef { pad: id.clone(), version: version.to_string() }, move |app, r: Result<(), String>| match r {
            Ok(()) => {
                if let Some(p) = app.pads.open.as_mut().filter(|p| p.id() == id) {
                    p.looking = None;
                }
                app.toast(t("Brought that version back. What was there is kept in the history."));
                app.pad_ask();
                app.pad_history();
            }
            Err(e) => app.oops(e),
        });
    }

    // ───────────────────────── the screen ─────────────────────────

    /// The big button at the top of the side list.
    pub fn pads_button(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let active = self.place == Place::Pads;
        let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 44.0), Sense::click());
        let fill = if active { pal.accent_soft } else if resp.hovered() { pal.hover } else { pal.raised };
        ui.painter().rect(rect, CornerRadius::same(10), fill, Stroke::new(1.0, if active { pal.accent } else { pal.border }), StrokeKind::Inside);
        icons::draw(ui.painter(), Rect::from_min_size(Pos2::new(rect.min.x + 13.0, rect.center().y - 10.0), egui::vec2(20.0, 20.0)), Icon::Pencil, pal.accent);
        ui.painter().text(Pos2::new(rect.min.x + 44.0, rect.center().y), Align2::LEFT_CENTER, crate::lang::t("Scratchpad"), display(15.5), pal.text);
        let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(crate::lang::t("Pads of plain text, kept by themselves, live in all your browsers"));
        resp.context_menu(|ui| {
            ui.set_width(230.0);
            self.hide_menu_row(ui, fileflop_shared::start::PADS);
        });
        if resp.clicked() {
            self.actions.push(crate::app::Action::Go(Place::Pads));
        }
    }

    pub fn pads_page(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        // The keys, taken before any field sees them: a new pad, and the pad above or below in the list.
        if self.dialog.is_none() && self.may().pad {
            let (new, step) = ui.input_mut(|i| {
                // (With Shift held too, the keys are left to the text.)
                if i.modifiers.shift {
                    return (false, 0);
                }
                let new = i.consume_key(egui::Modifiers::ALT, egui::Key::Enter);
                let step = if i.consume_key(egui::Modifiers::ALT, egui::Key::ArrowDown) {
                    1
                } else if i.consume_key(egui::Modifiers::ALT, egui::Key::ArrowUp) {
                    -1
                } else {
                    0
                };
                (new, step)
            });
            if new {
                self.pad_new("", "");
            }
            if step != 0 {
                self.pad_step(step);
            }
        }
        let new_tip = tf("New pad ({keys})", &[("keys", &keys_said(ui.ctx()).0)]);
        if self.pads.loaded && self.pads.list.is_empty() && self.pads.removed.is_empty() && self.pads.open.is_none() {
            ui.vertical_centered(|ui| {
                ui.add_space((ui.available_height() * 0.28).max(20.0));
                let (r, _) = ui.allocate_exact_size(egui::vec2(44.0, 44.0), Sense::hover());
                icons::draw(ui.painter(), r, Icon::Pencil, pal.accent);
                ui.add_space(8.0);
                ui.label(RichText::new(t("No pads yet")).font(display(20.0)).color(pal.text));
                ui.label(RichText::new(t("A pad is a page of plain text. What you type is kept by itself,\nshows at once in every browser you have open, and keeps its history.")).font(font(13.5)).color(pal.subtle));
                ui.add_space(12.0);
                if primary_button(ui, t("New pad"), Some(Icon::Plus), None).on_hover_text(&new_tip).clicked() {
                    self.pad_new("", "");
                }
            });
            return;
        }
        let narrow = self.narrow;
        let list_only = narrow && (self.pads.show_list || self.pads.open.is_none());
        let full = ui.available_rect_before_wrap();
        // The list of pads is at the right, so the text starts where the eye already is (beside the side
        // list), and it folds away to leave the whole width to the pad. With no pad open it is always there.
        let wanted = self.settings.pads_list || self.pads.open.is_none() && self.pads.opening.is_none();
        let list_width = if list_only { full.width() } else if narrow || !wanted { 0.0 } else { LIST_WIDTH };
        if list_width > 0.0 {
            let rect = Rect::from_min_max(Pos2::new(full.max.x - list_width, full.min.y), full.max);
            ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| self.pads_list(ui));
        }
        // The pad's left edge can be pulled to the right: the files come back beside it (the split view).
        if !narrow && self.dialog.is_none() {
            let edge = Rect::from_min_max(Pos2::new(full.min.x - 14.0, full.min.y), Pos2::new(full.min.x - 1.0, full.max.y - 14.0));
            if let Some(x) = self.pad_edge(ui, edge, t("Pull to the right: your files beside the pad")) {
                if x > full.min.x + 60.0 {
                    self.settings.pads_split_width = full.max.x + 18.0 - x;
                    self.pad_to_split();
                }
            }
        }
        if !list_only {
            let right = full.max.x - if list_width > 0.0 { list_width + 14.0 } else { 0.0 };
            let rect = Rect::from_min_max(full.min, Pos2::new(right, full.max.y - 14.0));
            ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
                Frame::new().fill(pal.card).stroke(Stroke::new(1.0, pal.border)).corner_radius(CornerRadius::same(14)).inner_margin(Margin::same(14)).show(ui, |ui| {
                    ui.set_min_size(ui.available_size());
                    self.pad_view(ui);
                });
            });
        }
        ui.allocate_rect(full, Sense::hover());
    }

    /// The edge between the files and the pad, to pull: a grip that shows under the pointer. Where the
    /// pointer is while it is pulled.
    fn pad_edge(&mut self, ui: &mut Ui, edge: Rect, tip: &str) -> Option<f32> {
        let pal = self.pal;
        let resp = ui.interact(edge, egui::Id::unique("pad-edge"), Sense::drag()).on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
        let lit = resp.hovered() || resp.dragged();
        let grip = Rect::from_center_size(edge.center(), egui::vec2(4.0, if lit { 64.0 } else { 36.0 }));
        ui.painter().rect_filled(grip, CornerRadius::same(2), if lit { pal.accent } else { pal.border });
        if resp.drag_stopped() {
            self.save_settings();
        }
        let at = resp.interact_pointer_pos().filter(|_| resp.dragged()).map(|p| p.x);
        resp.on_hover_text(tip);
        at
    }

    /// The Scratchpad beside the files, from now on.
    fn pad_to_split(&mut self) {
        self.settings.pads_split = true;
        self.save_settings();
        let to = self.pads.from.take().unwrap_or_else(|| Place::Files(self.home.clone()));
        self.actions.push(crate::app::Action::Go(to));
    }

    /// The split view is shown now: asked for, room for it, and a place that has files beside it.
    pub fn pad_split_wanted(&self) -> bool {
        self.settings.pads_split && !self.narrow && self.may().pad && !matches!(self.place, Place::Pads | Place::Settings | Place::Panel)
    }

    /// The Scratchpad beside the files: the open pad, and at its right a strip with one mark for every pad.
    pub fn pads_split(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        if !self.pads.loaded && !std::mem::replace(&mut self.pads.asked, true) {
            self.pads_load();
        }
        if self.pads.loaded && self.pads.open.is_none() && self.pads.opening.is_none() {
            if let Some(first) = self.pads.list.first().map(|p| p.id.clone()) {
                self.pad_open(&first);
            }
        }
        let full = ui.available_rect_before_wrap();
        // The edge to pull: wider or narrower.
        let edge = Rect::from_min_max(Pos2::new(full.min.x - 13.0, full.min.y), Pos2::new(full.min.x - 1.0, full.max.y));
        if let Some(x) = self.pad_edge(ui, edge, t("Pull: more room for the pad, or for your files")) {
            self.settings.pads_split_width = full.max.x + 18.0 - x + 7.0;
        }
        let strip = Rect::from_min_max(Pos2::new(full.max.x - STRIP_WIDTH, full.min.y), full.max);
        ui.scope_builder(egui::UiBuilder::new().max_rect(strip), |ui| self.pads_strip(ui));
        let rect = Rect::from_min_max(full.min, Pos2::new(strip.min.x - 8.0, full.max.y));
        self.pads.split_now = true;
        ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
            Frame::new().fill(pal.card).stroke(Stroke::new(1.0, pal.border)).corner_radius(CornerRadius::same(14)).inner_margin(Margin::same(14)).show(ui, |ui| {
                ui.set_min_size(ui.available_size());
                self.pad_view(ui);
            });
        });
        self.pads.split_now = false;
        ui.allocate_rect(full, Sense::hover());
    }

    /// Every pad as one small mark in its colour, with the first letter of its title.
    fn pads_strip(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let open = self.pads.open.as_ref().map(|p| p.id().to_string());
        let (mut chosen, mut new) = (None, false);
        let mut colour = None;
        ui.vertical_centered(|ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            ui.add_space(4.0);
            new = icon_button(ui, Icon::Plus, &tf("New pad ({keys})", &[("keys", &keys_said(ui.ctx()).0)]), &pal, false, true).clicked();
            ScrollArea::vertical().id_salt("pads-strip").auto_shrink([false, false]).scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden).show(ui, |ui| {
                ui.vertical_centered(|ui| {
                    ui.spacing_mut().item_spacing.y = 6.0;
                    for pad in &self.pads.list {
                        let active = open.as_deref() == Some(pad.id.as_str());
                        let (rect, resp) = ui.allocate_exact_size(egui::vec2(34.0, 34.0), Sense::click());
                        let own = self.settings.pad_colors.get(&pad.id).and_then(|n| crate::theme::pad_color(*n));
                        let fill = own.unwrap_or(if resp.hovered() { pal.hover } else { pal.raised });
                        let p = ui.painter();
                        p.rect(rect.shrink(2.0), CornerRadius::same(9), fill, Stroke::new(1.0, if own.is_some() { fill } else { pal.border }), StrokeKind::Inside);
                        if active {
                            p.rect_stroke(rect, CornerRadius::same(11), Stroke::new(2.0, pal.accent), StrokeKind::Inside);
                        }
                        let letter = pad.title.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().to_string()).unwrap_or_else(|| "·".into());
                        // (On a colour: white or dark, whichever reads.)
                        let ink = match own {
                            Some(c) if (c.r() as u32 * 30 + c.g() as u32 * 59 + c.b() as u32 * 11) / 100 > 165 => egui::Color32::from_rgb(30, 30, 34),
                            Some(_) => egui::Color32::WHITE,
                            None => pal.text,
                        };
                        p.text(rect.center(), Align2::CENTER_CENTER, letter, font(13.5), ink);
                        if pad.pinned {
                            p.circle_filled(rect.right_top() + egui::vec2(-4.0, 4.0), 3.0, pal.accent);
                        }
                        resp.context_menu(|ui| {
                            if let Some(n) = pad_colour_menu(ui, self.settings.pad_colors.get(&pad.id).copied().unwrap_or(0), &pal) {
                                colour = Some((pad.id.clone(), n));
                            }
                        });
                        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(&pad.title).clicked() {
                            chosen = Some(pad.id.clone());
                        }
                    }
                });
            });
        });
        if new {
            self.pad_new("", "");
        }
        if let Some((id, n)) = colour {
            self.pad_colour(&id, n);
        }
        if let Some(id) = chosen {
            self.pad_open(&id);
        }
    }

    /// Gives a pad a colour (0: none). It is the person's own choice, also for a pad someone shared.
    fn pad_colour(&mut self, id: &str, n: u8) {
        if n == 0 {
            self.settings.pad_colors.remove(id);
        } else {
            self.settings.pad_colors.insert(id.to_string(), n);
        }
        // (Colours of pads that are gone don't pile up.)
        if self.pads.loaded {
            let (list, removed) = (&self.pads.list, &self.pads.removed);
            self.settings.pad_colors.retain(|k, _| list.iter().chain(removed.iter()).any(|p| &p.id == k));
        }
        self.save_settings();
    }

    /// The pads removed in the last month, each with "Bring back".
    fn pads_removed(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        if soft_button(ui, t("Back to the pads"), Some(Icon::Left), &pal, false).clicked() {
            self.pads.show_removed = false;
        }
        ui.add_space(10.0);
        caption(ui, t("Removed pads"), &pal);
        ui.add_space(4.0);
        ui.label(RichText::new(t("A removed pad stays here for 30 days, with its history. Then it is gone for good.")).font(font(12.0)).color(pal.faint));
        ui.add_space(8.0);
        let mut back = None;
        ScrollArea::vertical().id_salt("pads-removed").auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            for pad in &self.pads.removed {
                Frame::new().fill(pal.card).stroke(Stroke::new(1.0, pal.border)).corner_radius(CornerRadius::same(11)).inner_margin(Margin::symmetric(12, 9)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.spacing_mut().item_spacing.y = 3.0;
                    let width = ui.available_width();
                    for (text, f, ink) in [(pad.title.as_str(), font(14.5), pal.text), (pad.preview.lines().next().unwrap_or(""), font(12.5), pal.subtle)] {
                        let g = elided(ui.painter(), text, f, ink, width);
                        let (rect, _) = ui.allocate_exact_size(egui::vec2(width, g.size().y), Sense::hover());
                        ui.painter().galley(rect.min, g, ink);
                    }
                    ui.label(RichText::new(tf("Removed {when} · {size}", &[("when", &model::human_time(pad.changed).to_lowercase()), ("size", &model::human_size(pad.size))])).font(font(11.5)).color(pal.faint));
                    ui.add_space(3.0);
                    if soft_button(ui, t("Bring back"), Some(Icon::Restore), &pal, false).clicked() {
                        back = Some(pad.id.clone());
                    }
                });
            }
        });
        if let Some(name) = back {
            self.pad_bring_back(&name);
        }
    }

    fn pads_list(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let narrow = self.narrow;
        if self.pads.show_removed {
            return self.pads_removed(ui);
        }
        // A quiet head: the page's one loud button is "New" in the side list.
        let mut new = false;
        // (On the line of the pad's title.)
        ui.add_space(9.0);
        ui.horizontal(|ui| {
            ui.add_space(2.0);
            let (new_key, step_keys) = keys_said(ui.ctx());
            ui.label(RichText::new(t("Pads")).font(display(15.0)).color(pal.text)).on_hover_text(tf("{keys} open the pad above or below.", &[("keys", &step_keys)]));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                new = icon_button(ui, Icon::Plus, &tf("New pad ({keys})", &[("keys", &new_key)]), &pal, false, true).clicked();
            });
        });
        if new {
            self.pad_new("", "");
        }
        ui.add_space(4.0);
        // A field to find a pad (none with a single pad).
        if self.pads.list.len() > 1 {
            ui.add_space(2.0);
            ui.add(egui::TextEdit::singleline(&mut self.pads.filter).font(font(13.5)).desired_width(f32::INFINITY).margin(Margin::symmetric(8, 5)).hint_text(t("Find in all pads")));
            ui.add_space(8.0);
        } else if self.pads.loaded {
            self.pads.filter.clear();
        }
        self.pad_find_tick(ui.ctx());
        let open = self.pads.open.as_ref().map(|p| p.id().to_string());
        // The open pad's card shows what is in the editor now, not what the list said when it was read.
        if let Some(p) = &self.pads.open {
            if let Some(card) = self.pads.list.iter_mut().find(|c| c.id == p.id()) {
                if card.size != p.editor.len() as u64 {
                    card.size = p.editor.len() as u64;
                    card.preview = p.editor.lines().find(|l| !l.trim().is_empty()).unwrap_or("").chars().take(200).collect();
                    card.changed = model::now();
                }
            }
        }
        let mut chosen = None;
        let mut pin = None;
        let mut colour = None;
        let (mut share, mut remove) = (None, None);
        let may_share = self.may().share;
        let pads = self.pads_shown();
        // Room below the pads for the way to the removed ones.
        let foot = if self.pads.removed.is_empty() { 0.0 } else { 56.0 };
        ScrollArea::vertical().id_salt("pads").auto_shrink([false, false]).max_height((ui.available_height() - foot).max(60.0)).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            for pad in &pads {
                let active = open.as_deref() == Some(pad.id.as_str());
                let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 78.0), Sense::click());
                if !ui.is_rect_visible(rect) {
                    continue;
                }
                // The pin at the top right: shown on a pinned pad, and on the others while the pointer is over them.
                let pin_rect = Rect::from_min_size(Pos2::new(rect.max.x - 32.0, rect.min.y + 5.0), egui::vec2(26.0, 26.0));
                // (Only one's own pad: someone else's, shared, keeps the place its owner gave it.)
                let own = pad.from.is_empty();
                let pin_resp = ui.interact(pin_rect, egui::Id::unique(("pad-pin", &pad.id)), if own { Sense::click() } else { Sense::hover() });
                // Beside it, on one's own pad: remove it, and share it (for who may share).
                let small = |n: f32| Rect::from_min_size(Pos2::new(pin_rect.min.x - n * 28.0, pin_rect.min.y), pin_rect.size());
                let side = |ui: &mut Ui, rect: Rect, what: &str, on: bool| ui.interact(rect, egui::Id::unique((what, &pad.id)), if on { Sense::click() } else { Sense::hover() });
                let bin_resp = side(ui, small(1.0), "pad-bin", own);
                let share_resp = side(ui, small(2.0), "pad-share", own && may_share);
                let over = resp.hovered() || pin_resp.hovered() || bin_resp.hovered() || share_resp.hovered();
                let p = ui.painter();
                let fill = if active { pal.accent_soft } else if over { pal.hover } else { pal.card };
                p.rect(rect, CornerRadius::same(11), fill, Stroke::new(1.0, if active { pal.accent } else { pal.border }), StrokeKind::Inside);
                // (A narrow window may have no pointer to hover with: the pin is always there.)
                let tools = own && (over || narrow);
                if tools {
                    for (r, icon, on) in [(&bin_resp, Icon::Trash, true), (&share_resp, Icon::People, may_share)] {
                        if !on {
                            continue;
                        }
                        if r.hovered() {
                            p.rect_filled(r.rect, CornerRadius::same(7), if active { pal.card } else { pal.raised });
                        }
                        let ink = if !r.hovered() { pal.faint } else if icon == Icon::Trash { pal.danger } else { pal.text };
                        icons::draw(p, r.rect.shrink(5.0), icon, ink);
                    }
                }
                if own && (pad.pinned || over || narrow) {
                    if pin_resp.hovered() {
                        p.rect_filled(pin_rect, CornerRadius::same(7), if active { pal.card } else { pal.raised });
                    }
                    let ink = if pad.pinned { pal.accent } else if pin_resp.hovered() { pal.text } else { pal.faint };
                    icons::draw(p, pin_rect.shrink(5.0), Icon::Pin, ink);
                }
                if own && pin_resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(if pad.pinned { t("Unpin: back among the others") } else { t("Pin to the top of the list") }).clicked() {
                    pin = Some((pad.id.clone(), !pad.pinned));
                }
                if own && bin_resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(t("Remove this pad…")).clicked() {
                    remove = Some((pad.id.clone(), pad.title.clone()));
                }
                if own && may_share && share_resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(t("Share with people…")).clicked() {
                    share = Some(pad.clone());
                }
                // Its colour, as a bar along the left edge.
                if let Some(c) = self.settings.pad_colors.get(&pad.id).and_then(|n| crate::theme::pad_color(*n)) {
                    p.rect_filled(Rect::from_min_max(Pos2::new(rect.min.x + 3.0, rect.min.y + 10.0), Pos2::new(rect.min.x + 7.0, rect.max.y - 10.0)), CornerRadius::same(2), c);
                }
                resp.context_menu(|ui| {
                    if let Some(n) = pad_colour_menu(ui, self.settings.pad_colors.get(&pad.id).copied().unwrap_or(0), &pal) {
                        colour = Some((pad.id.clone(), n));
                    }
                });
                let width = rect.width() - 24.0;
                // (The title gives way to the buttons while they show.)
                let beside = if tools { 24.0 + if may_share { 56.0 } else { 28.0 } } else { 24.0 };
                let g = elided(p, &pad.title, font(14.5), pal.text, width - beside);
                p.galley(rect.min + egui::vec2(12.0, 9.0), g, pal.text);
                let y = rect.min.y + 31.0;
                if let Some(line) = self.pad_found_line(pad).or_else(|| pad.preview.lines().next().map(String::from)) {
                    let g = elided(p, &line, font(12.5), pal.subtle, width);
                    p.galley(Pos2::new(rect.min.x + 12.0, y), g, pal.subtle);
                }
                let when = format!("{} · {}", model::human_time(pad.changed), model::human_size(pad.size));
                let when = p.text(Pos2::new(rect.min.x + 12.0, rect.max.y - 15.0), Align2::LEFT_CENTER, when, font(11.5), pal.faint);
                crate::pad_share::draw_card_note(p, rect, when.max.x, pad, &pal);
                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    chosen = Some(pad.id.clone());
                }
            }
            if let Some(words) = self.pad_find_note(pads.is_empty()) {
                ui.add_space(6.0);
                ui.add(egui::Label::new(RichText::new(words).font(font(13.0)).color(pal.subtle)).wrap());
            }
        });
        if let Some((id, on)) = pin {
            self.pad_pin(&id, on);
        }
        if let Some((id, n)) = colour {
            self.pad_colour(&id, n);
        }
        if let Some((pad, title)) = remove {
            self.dialog = Some(Dialog::PadRemove { pad, title });
        }
        if let Some(info) = share {
            self.pad_ask_share_of(info);
        }
        if foot > 0.0 {
            ui.add_space(6.0);
            let n = self.pads.removed.len();
            if soft_button(ui, &tf("Removed pads ({n})", &[("n", &n)]), Some(Icon::Trash), &pal, false).on_hover_text(t("Pads you removed in the last 30 days. They can be brought back.")).clicked() {
                self.pads.show_removed = true;
            }
        }
        if let Some(id) = chosen {
            self.pad_open(&id);
        }
    }

    fn pad_view(&mut self, ui: &mut Ui) {
        let may_upload = self.may().upload;
        let may_share = self.may().share;
        let pal = self.pal;
        // (Beside the files there is as little room as in a narrow window: the short top line.)
        let split = self.pads.split_now;
        let narrow = self.narrow || split;
        let can_split = !self.narrow && !split;
        let (mut to_split, mut to_full, mut hide) = (false, false, false);
        let may_download = self.may().download;
        let mut download = false;
        let list_shown = self.settings.pads_list;
        // How the text is shown: wrapped or not, and how big (the menu in the top line).
        let wrap = self.settings.pads_wrap;
        let size_choice = self.settings.pads_size;
        let size = fileflop_shared::meta::pad_text_size(size_choice);
        let preview = self.settings.pads_preview;
        let mut view: Option<View> = None;
        let (mut fold, mut new) = (false, false);
        let Some(pad) = self.pads.open.as_mut() else {
            ui.centered_and_justified(|ui| {
                ui.label(RichText::new(if self.pads.opening.is_some() || !self.pads.loaded { t("Opening…") } else { t("Choose a pad from the list, or make a new one.") }).font(font(14.0)).color(pal.subtle));
            });
            return;
        };
        let (mut rename, mut history, mut to_file, mut remove, mut back) = (false, false, false, false, false);
        // A pad someone shared: only its owner renames, removes, shares it or sees its history (pad_share.rs).
        let info = pad.info.clone();
        let (owner, read_only) = (info.from.is_empty(), info.read_only);
        let (mut share, mut quit) = (false, false);
        let mut copied = false;
        if !owner {
            pad.focus_title = false;
        }
        // Ctrl+F (Cmd+F on a Mac) puts the cursor in the find field of the top line; Esc ends the looking.
        // (Beside the files the keys are the files'.)
        if !split && ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::F)) {
            pad.find.focus = true;
        }
        // Beside the files the room is small: what is done with the pad has a line of its own above the title.
        if split {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                ui.label(RichText::new(t("Scratchpad")).font(font(12.5)).color(pal.faint));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    hide = icon_button(ui, Icon::Close, t("Close the Scratchpad here (the button in the side list opens it)"), &pal, false, true).clicked();
                    to_full = icon_button(ui, Icon::Open, t("The whole view for the Scratchpad"), &pal, false, true).clicked();
                    ui.add_space(6.0);
                    if owner {
                        remove = icon_button(ui, Icon::Trash, t("Remove this pad"), &pal, false, true).clicked();
                        share = may_share && icon_button(ui, Icon::People, t("Share with people…"), &pal, !info.shared_with.is_empty(), true).clicked();
                    } else {
                        quit = icon_button(ui, Icon::Exit, t("Leave: take it out of your list"), &pal, false, true).clicked();
                    }
                    to_file = may_upload && icon_button(ui, Icon::Move, t("Save a copy in your files…"), &pal, false, true).clicked();
                    download = may_download && icon_button(ui, Icon::Download, t("Download this pad as a file"), &pal, false, true).clicked();
                    if owner {
                        history = icon_button(ui, Icon::Clock, if pad.history_open { t("Hide the history") } else { t("Show the history") }, &pal, pad.history_open, true).clicked();
                    }
                });
            });
        }
        // The top line: the title, looking for words, what can be done with the pad, and a save that failed.
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            if narrow && !split && icon_button(ui, Icon::Left, t("All pads"), &pal, false, true).clicked() {
                back = true;
            }
            let buttons = if split {
                // (The eye and the copy; the rest is in the line above.)
                2.0 * 36.0 + 48.0
            } else {
                (if can_split { 40.0 } else { 0.0 }) + (if owner && may_share { 5.0 } else if owner { 4.0 } else { 3.0 } + if may_download { 1.0 } else { 0.0 }) * 36.0 + 8.0 + if narrow { 40.0 } else if list_shown { 46.0 + 96.0 } else { 86.0 + 96.0 }
            };
            // Only said when it goes wrong: a pad keeps itself, and "Saving…" at every letter only flickered.
            let state = pad.problem.as_ref().map(|e| tf("Not saved: {reason}", &[("reason", e)]));
            let state_width = if state.is_none() { 0.0 } else if narrow { 60.0 } else { 220.0 };
            // Looking for words: a small field in this line, with the count and the arrows once something is typed.
            let finding = !pad.find.query.is_empty();
            // (It gives way to the title where the line is short.)
            let find_field = if narrow { 96.0 } else { (ui.available_width() - buttons - state_width - 22.0 - 200.0).clamp(140.0, 230.0) };
            let find_width = find_field + 22.0 + if !finding { 0.0 } else if narrow { 76.0 } else { 176.0 };
            let title_width = (ui.available_width() - buttons - state_width - find_width).max(80.0);
            let fixed_title = pad.title.clone();
            let mut fixed_title = fixed_title.as_str();
            let title_text: &mut dyn egui::TextBuffer = if owner { &mut pad.title } else { &mut fixed_title };
            let r = ui.add(egui::TextEdit::singleline(title_text).font(display(18.0)).frame(Frame::NONE).desired_width(title_width).char_limit(MOST_TITLE).hint_text(t("Title")));
            if std::mem::take(&mut pad.focus_title) {
                r.request_focus();
                // A name nobody chose yet is selected, so typing takes its place.
                if pad.title == NEW_TITLE {
                    let mut state = egui::TextEdit::load_state(ui.ctx(), r.id).unwrap_or_default();
                    let at = |i: usize| egui::text::CCursor::new(i);
                    state.cursor.set_char_range(Some(egui::text::CCursorRange::two(at(0), at(pad.title.chars().count()))));
                    egui::TextEdit::store_state(ui.ctx(), r.id, state);
                }
            }
            rename = r.lost_focus();
            // Enter in the title goes on to the text.
            if rename && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                pad.focus = true;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                if can_split {
                    to_split = icon_button(ui, Icon::Columns, t("Beside your files: the pad stays while you browse"), &pal, false, true).clicked();
                    ui.add_space(2.0);
                }
                if !narrow {
                    // The list of pads folds away; while it is away, a new pad is made from here.
                    fold = icon_button(ui, Icon::List, if list_shown { t("Hide the list of pads") } else { t("Show the list of pads") }, &pal, list_shown, true).clicked();
                    if !list_shown {
                        new = icon_button(ui, Icon::Plus, &tf("New pad ({keys})", &[("keys", &keys_said(ui.ctx()).0)]), &pal, false, true).clicked();
                    }
                    ui.add_space(6.0);
                }
                // The whole text to the clipboard: the one thing a pad is most used for, so it has its word on it.
                let copy_now = if narrow {
                    icon_button(ui, Icon::Copy, t("Copy the text"), &pal, false, true)
                } else {
                    soft_button(ui, t("Copy"), Some(Icon::Copy), &pal, false).on_hover_text("Copy the whole text of this pad")
                };
                if copy_now.clicked() {
                    ui.ctx().copy_text(pad.editor.clone());
                    copied = true;
                }
                if !split {
                    if owner {
                        remove = icon_button(ui, Icon::Trash, t("Remove this pad"), &pal, false, true).clicked();
                        share = may_share && icon_button(ui, Icon::People, t("Share with people…"), &pal, !info.shared_with.is_empty(), true).clicked();
                    } else {
                        quit = icon_button(ui, Icon::Exit, t("Leave: take it out of your list"), &pal, false, true).clicked();
                    }
                    to_file = may_upload && icon_button(ui, Icon::Move, t("Save a copy in your files…"), &pal, false, true).clicked();
                    download = may_download && icon_button(ui, Icon::Download, t("Download this pad as a file"), &pal, false, true).clicked();
                    if owner {
                        history = icon_button(ui, Icon::Clock, if pad.history_open { t("Hide the history") } else { t("Show the history") }, &pal, pad.history_open, true).clicked();
                    }
                }
                // How the text is shown, in one small menu.
                // (Lit while the preview shows, which in a narrow space is in place of the text.)
                let b = icon_button(ui, Icon::Eye, t("How the text is shown"), &pal, preview, true);
                egui::Popup::menu(&b).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
                    ui.set_width(220.0);
                    ui.spacing_mut().item_spacing.y = 1.0;
                    if crate::views::menu_toggle(ui, wrap, t("Wrap long lines"), &pal) {
                        view = Some(View::Wrap(!wrap));
                    }
                    if crate::views::menu_toggle(ui, preview, t("Preview as Markdown"), &pal) {
                        view = Some(View::Preview(!preview));
                    }
                    menu_line(ui, &pal);
                    ui.add_space(2.0);
                    ui.horizontal(|ui| {
                        ui.add_space(8.0);
                        ui.label(RichText::new(t("Text size")).font(font(12.0)).color(pal.faint));
                    });
                    ui.add_space(2.0);
                    for (n, label) in [(0u8, t("Small")), (1, t("Normal")), (2, t("Large"))] {
                        if menu_choice(ui, size_choice == n, label, &pal) {
                            view = Some(View::Size(n));
                        }
                    }
                });
                ui.add_space(6.0);
                // (From the right: the field, which stays where it is; then the arrows and the count beside it.)
                let find = &mut pad.find;
                let can = pad.looking.is_none();
                let find_id = egui::Id::unique("pad-find");
                let r = ui.add_enabled(can, egui::TextEdit::singleline(&mut find.query).id(find_id).font(font(13.5)).desired_width(find_field).margin(egui::Margin::symmetric(10, 7)).hint_text(t("Find in this pad")));
                let r = r.on_hover_text(t("Find in this pad (Ctrl+F). Enter: the next one. Esc: stop looking."));
                if std::mem::take(&mut find.focus) && can {
                    r.request_focus();
                    // The words from last time are selected, so typing takes their place.
                    let mut state = egui::TextEdit::load_state(ui.ctx(), find_id).unwrap_or_default();
                    let at = |i: usize| egui::text::CCursor::new(i);
                    state.cursor.set_char_range(Some(egui::text::CCursorRange::two(at(0), at(find.query.chars().count()))));
                    egui::TextEdit::store_state(ui.ctx(), find_id, state);
                }
                if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    find.step = if ui.input(|i| i.modifiers.shift) { -1 } else { 1 };
                    r.request_focus();
                }
                if r.changed() {
                    find.at = 0;
                    find.go = true;
                }
                if finding && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    find.close = true;
                }
                if finding {
                    let some = !find.hits.is_empty();
                    if icon_button(ui, Icon::Down, t("The next one (Enter)"), &pal, false, some).clicked() {
                        find.step = 1;
                    }
                    if icon_button(ui, Icon::Up, t("The one before (Shift+Enter)"), &pal, false, some).clicked() {
                        find.step = -1;
                    }
                    if !narrow {
                        let count = if find.hits.is_empty() {
                            t("Not in this pad").to_string()
                        } else if find.hits.len() >= MOST_FINDS {
                            tf("{n} of {most} or more", &[("n", &(find.at + 1)), ("most", &MOST_FINDS)])
                        } else {
                            tf("{n} of {all}", &[("n", &(find.at + 1)), ("all", &find.hits.len())])
                        };
                        ui.label(RichText::new(count).font(font(12.5)).color(pal.subtle));
                        ui.add_space(2.0);
                    }
                }
                find.open = !find.query.is_empty();
                ui.add_space(4.0);
                if let Some(state) = &state {
                    let g = elided(ui.painter(), state, font(12.5), pal.danger, ui.available_width().max(20.0));
                    let (rect, resp) = ui.allocate_exact_size(g.size(), Sense::hover());
                    ui.painter().galley(rect.min, g, pal.danger);
                    resp.on_hover_text(t("Fileflop keeps trying. What you typed stays on this page meanwhile."));
                }
            });
        });
        // A shared pad: from whom, or with whom (the owner's opens the share dialog).
        if crate::pad_share::shared_line(ui, &info, &pal) && may_share {
            share = true;
        }
        ui.add_space(6.0);
        let (line, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 1.0), Sense::hover());
        ui.painter().rect_filled(line, 0.0, pal.border);
        ui.add_space(8.0);

        let mut look = None;
        let (mut bring_back, mut copy, mut leave) = (false, false, false);
        let body = ui.available_rect_before_wrap();
        let history_width = if !pad.history_open { 0.0 } else if narrow { body.width() } else { HISTORY_WIDTH };
        let text_rect = Rect::from_min_max(body.min, Pos2::new(body.max.x - if history_width > 0.0 { history_width + 12.0 } else { 0.0 }, body.max.y));
        // A quiet line under the text with its count of words (always there, so nothing moves when it changes).
        let foot = (pad.looking.is_none() && text_rect.width() > 60.0).then(|| Rect::from_min_max(Pos2::new(text_rect.min.x, text_rect.max.y - 16.0), text_rect.max));
        let text_rect = if foot.is_some() { Rect::from_min_max(text_rect.min, Pos2::new(text_rect.max.x, text_rect.max.y - 22.0)) } else { text_rect };
        // What is selected in the text: its words and characters.
        let mut selected: Option<(usize, usize)> = None;
        // The Markdown preview: on the right half, or in place of the text when there is no room for both.
        let preview_on = preview && pad.looking.is_none() && text_rect.width() > 60.0;
        let both = preview_on && text_rect.width() >= BOTH_FROM;
        let (edit_rect, preview_rect) = if both {
            let middle = text_rect.center().x;
            (Rect::from_min_max(text_rect.min, Pos2::new(middle - 12.0, text_rect.max.y)), Some(Rect::from_min_max(Pos2::new(middle + 12.0, text_rect.min.y), text_rect.max)))
        } else if preview_on {
            (Rect::NOTHING, Some(text_rect))
        } else {
            (text_rect, None)
        };
        // A box of a check line that was clicked (in the text or in the preview): where its "[" is, in characters.
        let mut tick: Option<usize> = None;
        if let Some(rect) = preview_rect {
            let mark = mark_of(&pad.editor);
            if pad.preview.as_ref().map(|(m, _)| *m) != Some(mark) {
                pad.preview = Some((mark, crate::markdown::parse(&pad.editor)));
            }
            let blocks = pad.preview.as_ref().map(|(_, b)| b.as_slice()).unwrap_or_default();
            let mut ticked = None;
            ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
                ScrollArea::vertical().id_salt("pad-preview").auto_shrink([false, false]).show(ui, |ui| {
                    if blocks.is_empty() {
                        ui.label(RichText::new(t("Nothing to show yet: the pad is empty.")).font(font(13.5)).color(pal.faint));
                    }
                    crate::markdown::show(ui, blocks, &mut crate::markdown::Look { pal, pictures: &mut |_: &str| crate::markdown::Pic::No, ticked: Some(&mut ticked) });
                });
            });
            // (The preview says where in bytes; the text is counted in characters.)
            if let Some(byte) = ticked.filter(|b| pad.editor.is_char_boundary(*b)) {
                tick = Some(pad.editor[..byte].chars().count());
            }
            if both {
                ui.painter().vline(text_rect.center().x, text_rect.y_range(), Stroke::new(1.0, pal.border));
            }
        }
        if edit_rect.width() > 60.0 {
            ui.scope_builder(egui::UiBuilder::new().max_rect(edit_rect), |ui| {
                if let Some((version, text)) = &pad.looking {
                    // An earlier version: look only.
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        let marked = pad.looking_marks.iter().filter(|m| **m).count();
                        let differs = match marked {
                            0 => t("Every line of it is in the pad now.").to_string(),
                            1 => t("The marked line isn't in the pad now.").to_string(),
                            n => tf("The {n} marked lines aren't in the pad now.", &[("n", &n)]),
                        };
                        ui.label(RichText::new(tf("As it was {when}. Look only. {differs}", &[("when", &model::full_time(version.at)), ("differs", &differs)])).font(font(13.0)).color(pal.subtle));
                        bring_back = soft_button(ui, t("Bring this back"), Some(Icon::Restore), &pal, false).clicked();
                        copy = soft_button(ui, t("Copy to a new pad"), Some(Icon::Copy), &pal, false).clicked();
                        leave = soft_button(ui, t("Back to the pad"), None, &pal, false).clicked();
                    });
                    ui.add_space(6.0);
                    ScrollArea::vertical().id_salt("pad-version").auto_shrink([false, false]).show(ui, |ui| {
                        let mut job = egui::text::LayoutJob::default();
                        job.wrap.max_width = ui.available_width();
                        for (i, line) in text.split_inclusive('\n').enumerate() {
                            let background = if pad.looking_marks.get(i) == Some(&true) { pal.accent_soft } else { egui::Color32::TRANSPARENT };
                            job.append(line, 0.0, egui::TextFormat { font_id: mono(13.5), color: pal.text, background, ..Default::default() });
                        }
                        // (Look only: the words can be selected and copied.)
                        ui.add(egui::Label::new(job).selectable(true));
                    });
                    return;
                }
                let id = egui::Id::unique(("pad-editor", pad.client.pad.as_str()));
                if pad.find.open {
                    let find = &mut pad.find;
                    let (step, close) = (std::mem::take(&mut find.step), std::mem::take(&mut find.close));
                    // The finds are made anew when the words or the text changed.
                    let made_from = (find.query.clone(), mark_of(&pad.editor));
                    if find.made_from != made_from {
                        find.hits = find_all(&pad.editor, &find.query);
                        find.len = find.query.chars().count();
                        find.at = find.at.min(find.hits.len().saturating_sub(1));
                        find.made_from = made_from;
                    }
                    if step != 0 && !find.hits.is_empty() {
                        let n = find.hits.len() as i32;
                        find.at = ((find.at as i32 + step).rem_euclid(n)) as usize;
                        find.go = true;
                    }
                    if close {
                        find.open = false;
                        find.query.clear();
                        pad.focus = true;
                        // The cursor stays at what was found.
                        if let (Some(start), Some(mut state)) = (find.hits.get(find.at), egui::TextEdit::load_state(ui.ctx(), id)) {
                            let at = |i: usize| egui::text::CCursor::new(i);
                            state.cursor.set_char_range(Some(egui::text::CCursorRange::two(at(*start), at(*start + find.len))));
                            egui::TextEdit::store_state(ui.ctx(), id, state);
                        }
                    }
                }
                // The cursor follows what was typed elsewhere.
                if !pad.cursor_moves.is_empty() {
                    if let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), id) {
                        if let Some(mut range) = state.cursor.char_range() {
                            for op in &pad.cursor_moves {
                                range.primary.index = egui::text::CharIndex(moved(op, range.primary.index.0));
                                range.secondary.index = egui::text::CharIndex(moved(op, range.secondary.index.0));
                            }
                            state.cursor.set_char_range(Some(range));
                            egui::TextEdit::store_state(ui.ctx(), id, state);
                        }
                    }
                    pad.cursor_moves.clear();
                }
                // Room on the left for the line numbers: as wide as the highest one.
                let lines = pad.editor.bytes().filter(|b| *b == b'\n').count() + 1;
                let digits = lines.to_string().len().max(2) as f32;
                let number_font = mono((size - 1.5).max(11.0));
                let gutter = digits * number_font.size * 0.62 + 16.0;
                let scroll = if wrap { ScrollArea::vertical() } else { ScrollArea::both() };
                let text_left = ui.max_rect().min.x;
                scroll.id_salt("pad-text").auto_shrink([false, false]).show(ui, |ui| {
                    let rows = ((ui.available_height() / (size * 1.34)) as usize).max(6);
                    // (The numbers stay at the left edge of the pad when the text scrolls sideways.)
                    let left = text_left;
                    // (Shared to read only: the text can be selected and copied, not changed.)
                    let fixed = read_only.then(|| std::mem::take(&mut pad.editor));
                    let mut fixed_text = fixed.as_deref().unwrap_or("");
                    let text: &mut dyn egui::TextBuffer = if fixed.is_some() { &mut fixed_text } else { &mut pad.editor };
                    let out = ui
                        .horizontal_top(|ui| {
                            ui.add_space(gutter);
                            let mut layouter = |ui: &Ui, buf: &dyn egui::TextBuffer, width: f32| {
                                let mut job = egui::text::LayoutJob::simple(buf.as_str().to_string(), mono(size), pal.text, if wrap { width } else { f32::INFINITY });
                                job.keep_trailing_whitespace = true;
                                ui.fonts_mut(|f| f.layout_job(job))
                            };
                            egui::TextEdit::multiline(text)
                                .id(id)
                                .font(mono(size))
                                .frame(Frame::NONE)
                                .desired_width(f32::INFINITY)
                                .desired_rows(rows)
                                .lock_focus(true)
                                .layouter(&mut layouter)
                                .hint_text(t("Type here. It is kept by itself."))
                                .show(ui)
                        })
                        .inner;
                    if let Some(t) = fixed {
                        pad.editor = t;
                    }
                    let r = &out.response;
                    // (A cursor range is only given while the text has the cursor.)
                    if let Some(range) = out.cursor_range.filter(|c| !c.is_empty()) {
                        let span = range.as_sorted_char_range();
                        let part: String = pad.editor.chars().skip(span.start.0).take(span.end.0 - span.start.0).collect();
                        selected = Some(counts(&part));
                    }
                    if pad.focus {
                        pad.focus = false;
                        r.request_focus();
                    }
                    if r.changed() && !read_only {
                        if pad.editor.len() > MOST_TEXT {
                            // More than a pad holds: what was typed last isn't taken.
                            pad.editor = pad.client.text.clone();
                            pad.problem = Some(tf("a pad holds at most {kb} KB", &[("kb", &(MOST_TEXT / 1024))]));
                        } else {
                            pad.client.typed(&pad.editor);
                        }
                    }
                    // Beside the rows that can be seen: the number of each line (a line that goes on over
                    // several rows has it on its first), and a mark on what was found.
                    let find = &mut pad.find;
                    let finds = find.open && !find.hits.is_empty();
                    let clip = ui.clip_rect();
                    let p = ui.painter();
                    if !wrap {
                        // What scrolled sideways under the numbers is covered.
                        p.rect_filled(Rect::from_min_max(Pos2::new(left, clip.top()), Pos2::new(left + gutter - 3.0, clip.bottom())), 0.0, pal.card);
                    }
                    let (mut line, mut starts, mut chars) = (1usize, true, 0usize);
                    for row in &out.galley.rows {
                        let top = out.galley_pos.y + row.pos.y;
                        let height = row.row.size.y;
                        if top > clip.bottom() {
                            break;
                        }
                        let n = row.row.glyphs.len();
                        if top + height >= clip.top() {
                            if starts {
                                p.text(Pos2::new(left + gutter - 12.0, top + height / 2.0), Align2::RIGHT_CENTER, line.to_string(), number_font.clone(), pal.faint);
                            }
                            if finds {
                                let from = find.hits.partition_point(|h| h + find.len <= chars);
                                for (i, start) in find.hits.iter().enumerate().skip(from).take_while(|(_, h)| **h < chars + n.max(1)) {
                                    let a = start.saturating_sub(chars);
                                    let b = (start + find.len).min(chars + n) - chars;
                                    let x = |c: usize| out.galley_pos.x + row.pos.x + row.row.x_offset(egui::text::CharIndex(c));
                                    let rect = Rect::from_min_max(Pos2::new(x(a), top), Pos2::new(x(b).max(x(a) + 2.0), top + height));
                                    let ink = if i == find.at { pal.accent.gamma_multiply(0.55) } else { pal.accent.gamma_multiply(0.22) };
                                    p.rect_filled(rect.expand2(egui::vec2(1.0, 0.0)), CornerRadius::same(3), ink);
                                }
                            }
                        }
                        chars += n + row.ends_with_newline as usize;
                        if row.ends_with_newline {
                            line += 1;
                        }
                        starts = row.ends_with_newline;
                    }
                    // The box of each check line, over its "[ ]" or "[x]": a click ticks or unticks it.
                    let mark = mark_of(&pad.editor);
                    if pad.boxes.as_ref().map(|(m, _)| *m) != Some(mark) {
                        pad.boxes = Some((mark, check_boxes(&pad.editor)));
                    }
                    let laid_out = out.galley.text().len() == pad.editor.len();
                    for (at, done) in pad.boxes.as_ref().map(|(_, b)| b.as_slice()).unwrap_or_default().iter().copied().filter(|_| laid_out) {
                        let a = out.galley.pos_from_cursor(egui::text::CCursor::new(at));
                        let b = out.galley.pos_from_cursor(egui::text::CCursor::new(at + 3));
                        if (a.min.y - b.min.y).abs() > 1.0 {
                            continue;
                        }
                        let rect = Rect::from_min_max(a.min, Pos2::new(b.min.x, a.max.y)).translate(out.galley_pos.to_vec2());
                        if rect.bottom() < clip.top() || rect.top() > clip.bottom() || rect.left() < left + gutter - 2.0 {
                            continue;
                        }
                        let hit = ui.interact(rect, egui::Id::unique(("pad-box", pad.client.pad.as_str(), at)), Sense::click());
                        let p = ui.painter();
                        p.rect_filled(rect.expand2(egui::vec2(1.0, 0.0)), 0.0, pal.card);
                        let side = (size + 0.5).min(rect.height() - 2.0);
                        crate::markdown::check_box(p, Rect::from_center_size(rect.center(), egui::vec2(side, side)), done, hit.hovered(), &pal);
                        if hit.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(if done { t("Untick") } else { t("Tick") }).clicked() {
                            tick = Some(at);
                        }
                    }
                    // Going to the find that is shown.
                    if find.go {
                        find.go = false;
                        if let Some(start) = find.hits.get(find.at) {
                            let at = out.galley.pos_from_cursor(egui::text::CCursor::new(*start)).translate(out.galley_pos.to_vec2());
                            ui.scroll_to_rect(at.expand2(egui::vec2(0.0, 60.0)), None);
                        }
                    }
                });
            });
        }
        // A box ticked or unticked: an edit like typing, so it reaches the server, the history and other browsers.
        if let Some(new) = tick.filter(|_| !read_only).and_then(|at| toggle_box(&pad.editor, at)) {
            pad.editor = new;
            pad.client.typed(&pad.editor);
        }
        if let Some(foot) = foot {
            let mark = mark_of(&pad.editor);
            if pad.counted.map(|(m, _)| m) != Some(mark) {
                pad.counted = Some((mark, counts(&pad.editor)));
            }
            let words = match (selected, pad.counted) {
                (Some((w, c)), _) => tf("Selected: {counts}", &[("counts", &counts_words(w, c))]),
                // (An empty pad says nothing.)
                (None, Some((_, (_, 0)))) => String::new(),
                (None, Some((_, (w, c)))) => counts_words(w, c),
                (None, None) => String::new(),
            };
            let g = elided(ui.painter(), &words, font(11.5), pal.faint, foot.width());
            ui.painter().galley(Pos2::new(foot.max.x - g.size().x, foot.center().y - g.size().y / 2.0), g, pal.faint);
        }
        if history_width > 0.0 {
            let rect = Rect::from_min_max(Pos2::new(body.max.x - history_width, body.min.y), body.max);
            ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
                caption(ui, t("History"), &pal);
                ui.add_space(4.0);
                ui.label(RichText::new(t("A version is kept a few minutes after you stop typing. All of the last day stay, then one an hour for a month, then one a day.")).font(font(12.0)).color(pal.faint));
                ui.add_space(8.0);
                match &pad.history {
                    None => {
                        ui.label(RichText::new(t("Reading…")).font(font(13.0)).color(pal.subtle));
                    }
                    Some(v) if v.is_empty() => {
                        ui.label(RichText::new(t("No versions yet. The first is kept a few minutes after you stop typing.")).font(font(13.0)).color(pal.subtle));
                    }
                    Some(versions) => {
                        let shown = pad.looking.as_ref().map(|(v, _)| v.id.clone());
                        ScrollArea::vertical().id_salt("pad-history").auto_shrink([false, false]).show(ui, |ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            for v in versions {
                                let active = shown.as_deref() == Some(v.id.as_str());
                                let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 44.0), Sense::click());
                                let p = ui.painter();
                                if active {
                                    p.rect_filled(rect, CornerRadius::same(9), pal.accent_soft);
                                } else if resp.hovered() {
                                    p.rect_filled(rect, CornerRadius::same(9), pal.hover);
                                }
                                p.text(rect.min + egui::vec2(10.0, 14.0), Align2::LEFT_CENTER, model::full_time(v.at), font(13.5), pal.text);
                                let lines = tn(v.lines, "1 line", "{n} lines");
                                p.text(rect.min + egui::vec2(10.0, 31.0), Align2::LEFT_CENTER, format!("{lines} · {}", model::human_size(v.size)), font(11.5), pal.faint);
                                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                    look = Some(v.clone());
                                }
                            }
                        });
                    }
                }
            });
        }
        ui.allocate_rect(body, Sense::hover());

        // What was asked for above, now that the pad is no longer borrowed.
        let (id, title, looking) = (pad.id().to_string(), pad.kept_title.clone(), pad.looking.clone());
        if history {
            pad.history_open = !pad.history_open;
            if !pad.history_open {
                pad.looking = None;
            }
        }
        if leave {
            pad.looking = None;
            pad.focus = true;
        }
        let opened = history && pad.history_open;
        if back {
            self.pads.show_list = true;
        }
        // Straight to the computer: the text as it is on the page now, never by way of "My files".
        if download {
            if let Some(pad) = &self.pads.open {
                let name: String = pad.title.trim().chars().map(|c| if c.is_control() || "/\\:*?\"<>|".contains(c) { '-' } else { c }).collect();
                let name = if name.is_empty() { "pad".to_string() } else { name };
                let name = if std::path::Path::new(&name).extension().is_some_and(|e| e == "md" || e == "txt") { name } else { format!("{name}.md") };
                crate::net::download_text(&name, &pad.editor);
                self.toast(tf("Downloading \"{name}\"", &[("name", &name)]));
            }
        }
        if to_split {
            self.pad_to_split();
        }
        if hide || to_full {
            self.settings.pads_split = false;
            self.save_settings();
        }
        if to_full {
            self.actions.push(crate::app::Action::Go(Place::Pads));
        }
        if fold {
            self.settings.pads_list = !list_shown;
            self.save_settings();
        }
        match view {
            Some(View::Wrap(on)) => self.settings.pads_wrap = on,
            Some(View::Size(n)) => self.settings.pads_size = n,
            Some(View::Preview(on)) => self.settings.pads_preview = on,
            None => {}
        }
        if view.is_some() {
            self.save_settings();
        }
        if new {
            self.pad_new("", "");
        }
        if rename {
            self.pad_rename();
        }
        if opened {
            self.pad_history();
        }
        if let Some(v) = look {
            self.pad_look(v);
        }
        if let Some((version, text)) = looking {
            if bring_back {
                self.pad_restore(&version.id);
            }
            if copy {
                self.pad_new(&tf("{title} (copy)", &[("title", &title)]), &text);
            }
        }
        if to_file {
            let name: String = title.chars().map(|c| if matches!(c, '/' | '\\' | ':') { '-' } else { c }).collect();
            self.dialog = Some(Dialog::PadToFile { name: format!("{name}.md") });
        }
        if share {
            self.pad_ask_share();
        }
        if copied {
            self.toast(t("Copied the pad's text."));
        }
        if quit {
            self.pad_leave(&id, &title);
        }
        if remove {
            self.dialog = Some(Dialog::PadRemove { pad: id, title });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_are_counted_in_characters_whatever_the_capitals() {
        assert_eq!(find_all("één Eén ÉÉN twee", "één"), vec![0, 8]);
        assert_eq!(find_all("aaaa", "aa"), vec![0, 2]);
        assert_eq!(find_all("café\nCAFÉ au lait", "fé"), vec![2, 7]);
        assert!(find_all("abc", "").is_empty() && find_all("abc", "abcd").is_empty() && find_all("", "a").is_empty());
    }

    #[test]
    fn check_lines_have_boxes() {
        let text = "- [ ] milk\n- [x] eggs\n  * [X] nested é\n+ [ ]\n-[ ] no space\n- [ ]no space after\n- [y] not a box\ntext - [ ] not at the start\n\t- [ ] tab\n";
        let boxes = check_boxes(text);
        let chars: Vec<char> = text.chars().collect();
        let at: Vec<String> = boxes.iter().map(|(a, _)| chars[*a..*a + 3].iter().collect()).collect();
        assert_eq!(at, ["[ ]", "[x]", "[X]", "[ ]", "[ ]"]);
        assert_eq!(boxes.iter().map(|b| b.1).collect::<Vec<_>>(), [false, true, true, false, false]);
        // Counted in characters: what comes after "é" is where it is.
        let text = "é - x\n- [ ] après\n- [ ] b";
        assert_eq!(check_boxes(text), vec![(8, false), (20, false)]);
        // Not inside a fenced block of code; after it again. A fence of the other kind doesn't close it.
        let text = "```\n- [ ] code\n~~~\n- [ ] still code\n```\n- [x] after\r\n~~~md\n- [ ] x\n~~~\n";
        assert_eq!(check_boxes(text).len(), 1);
        assert_eq!(check_boxes(""), vec![]);
    }

    #[test]
    fn a_box_toggles_exactly_its_one_character() {
        let text = "- [ ] milk\n- [x] eggs é\n- [X] tea";
        assert_eq!(toggle_box(text, 2).unwrap(), "- [x] milk\n- [x] eggs é\n- [X] tea");
        assert_eq!(toggle_box(text, 13).unwrap(), "- [ ] milk\n- [ ] eggs é\n- [X] tea");
        assert_eq!(toggle_box(text, 26).unwrap(), "- [ ] milk\n- [x] eggs é\n- [ ] tea");
        // Twice is as before.
        assert_eq!(toggle_box(&toggle_box(text, 2).unwrap(), 2).unwrap(), text);
        // Not a box there (the text moved on meanwhile), or past the end: nothing changes.
        for at in [0, 1, 3, 9, 25, 27, 100] {
            assert_eq!(toggle_box(text, at), None, "{at}");
        }
        // Each box found can be toggled, and only that one changes.
        for (at, done) in check_boxes(text) {
            let new = toggle_box(text, at).unwrap();
            assert_eq!(new.chars().count(), text.chars().count());
            let changed: Vec<usize> = text.chars().zip(new.chars()).enumerate().filter(|(_, (a, b))| a != b).map(|(i, _)| i).collect();
            assert_eq!(changed, vec![at + 1]);
            assert_eq!(check_boxes(&new).iter().find(|b| b.0 == at).map(|b| b.1), Some(!done));
        }
    }

    #[test]
    fn words_and_characters_are_counted() {
        assert_eq!(counts(""), (0, 0));
        assert_eq!(counts("one"), (1, 3));
        assert_eq!(counts("  two  words\n"), (2, 12), "spaces count as characters, the line break doesn't");
        assert_eq!(counts("é ü\r\n- [ ] milk\tand  eggs"), (8, 23));
        assert_eq!(counts_words(1, 1), "1 word · 1 character");
        assert_eq!(counts_words(128, 742), "128 words · 742 characters");
        assert_eq!(counts_words(0, 0), "0 words · 0 characters");
    }

    #[test]
    fn the_next_pad_is_the_one_below_and_stops_at_the_ends() {
        let ids: Vec<String> = ["a", "b", "c"].iter().map(|s| s.to_string()).collect();
        assert_eq!(step_in(&ids, Some("a"), 1), Some(1));
        assert_eq!(step_in(&ids, Some("b"), -1), Some(0));
        assert_eq!(step_in(&ids, Some("c"), 1), Some(2), "the last stays the last");
        assert_eq!(step_in(&ids, Some("a"), -1), Some(0), "the first stays the first");
        assert_eq!(step_in(&ids, None, 1), Some(0), "none open: the first");
        assert_eq!(step_in(&ids, Some("gone"), -1), Some(0), "the open one isn't shown (filtered out): the first");
        assert_eq!(step_in(&[], Some("a"), 1), None);
    }

    #[test]
    fn lines_that_left_the_pad_are_marked() {
        assert_eq!(lines_not_in("milk\neggs\nbread", "eggs\nbread\ntea\n"), vec![true, false, false]);
        assert_eq!(lines_not_in("a\r\nb\n", "a\nb"), vec![false, false]);
        assert!(lines_not_in("", "x").is_empty());
    }
}
