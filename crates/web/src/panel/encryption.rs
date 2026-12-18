//! The control panel's page about encryption: whether the server has a key, what a check found in each
//! place (readable, encrypted, of an earlier key, can't be opened), and the work on what is already there:
//! "Encrypt what is here now", "Decrypt everything here", and moving everything to a new key.

use crate::lang::{t, tf, tl, tn, tnf};
use crate::app::FileflopApp;
use crate::icons::Icon;
use crate::theme::font;
use crate::widgets::*;
use eframe::egui::{self, Pos2, Rect, RichText, Ui};
use fileflop_shared::api::AdminOp;
use fileflop_shared::encryption::{EncCounts, EncOp, EncPlace, EncWork, EncryptionInfo, KeyState};
use fileflop_shared::env::ENCRYPT_FILES;
use std::sync::{Arc, Mutex};

pub const PAGE: super::Page = super::Page {
    id: "encryption", title: tl("Encryption"), line: tl("Keep files unreadable for anyone who gets at the storage."), icon: Icon::Lock, draw: FileflopApp::encryption_page,
    kind: super::Kind::Report,
    words: &[("", &[tl("encryption key"), tl("Check everything"), tl("Encrypt what is here now"), tl("Decrypt everything here"), tl("Move everything to the new key"), tl("Keep a copy of the key")])],
    env: &[("", &[ENCRYPT_FILES, "FILEFLOP_ENCRYPTION_KEY_FILE", "FILEFLOP_ENCRYPTION_OLD_KEY_FILES"])],
    tag: Some(FileflopApp::encryption_tag),
    unsaved: None,
};

/// Asked again after this long; more often while work is going on.
const AGAIN: f64 = 20.0;
const AGAIN_BUSY: f64 = 1.5;

#[derive(Default)]
struct EncView {
    info: Option<EncryptionInfo>,
    at: Option<f64>,
    error: Option<String>,
    /// The place whose button was pressed and waits for a yes (and whether it is to be encrypted).
    sure: Option<(String, bool)>,
    /// The place whose switch was pressed and waits for a yes (and what it is switched to).
    flip: Option<(String, bool)>,
}

fn kept(ui: &Ui) -> Arc<Mutex<EncView>> {
    ui.ctx().data_mut(|d| d.get_temp_mut_or_insert_with(egui::Id::unique("encryption-view"), || Arc::new(Mutex::new(EncView::default()))).clone())
}

/// 12345 as "12,345".
fn number(n: u64) -> String {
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

fn files(n: u64) -> String {
    if n == 1 {
        t("1 file").into()
    } else {
        tf("{n} files", &[("n", &number(n))])
    }
}

/// What a check found, in a few words; `none` is what it says when there is nothing.
fn found_with(c: &EncCounts, none: &str) -> String {
    let mut parts = Vec::new();
    if c.encrypted > 0 {
        parts.push(tf("{n} encrypted", &[("n", &number(c.encrypted))]));
    }
    if c.earlier > 0 {
        parts.push(tf("{n} encrypted with the earlier key", &[("n", &number(c.earlier))]));
    }
    if c.readable > 0 {
        parts.push(tf("{n} readable", &[("n", &number(c.readable))]));
    }
    if c.stuck > 0 {
        parts.push(tf("{n} can't be opened", &[("n", &number(c.stuck))]));
    }
    if parts.is_empty() {
        none.into()
    } else {
        format!("{}.", parts.join(" · "))
    }
}

/// What a check found, in a few words.
fn found_words(c: &EncCounts) -> String {
    found_with(c, t("No files."))
}

fn work_words(work: EncWork, place: &str) -> String {
    let own = place.is_empty();
    let name = [("place", &place as &dyn std::fmt::Display)];
    match work {
        EncWork::Check if own => t("Checking Fileflop's own files…").into(),
        EncWork::Check => tf("Checking \"{place}\"…", &name),
        EncWork::Encrypt if own => t("Encrypting Fileflop's own files…").into(),
        EncWork::Encrypt => tf("Encrypting \"{place}\"…", &name),
        EncWork::Decrypt if own => t("Decrypting Fileflop's own files…").into(),
        EncWork::Decrypt => tf("Decrypting \"{place}\"…", &name),
        EncWork::NewKey if own => t("Moving Fileflop's own files to the new key…").into(),
        EncWork::NewKey => tf("Moving \"{place}\" to the new key…", &name),
    }
}

fn state_tag(p: &EncPlace) -> &'static str {
    if p.encrypt {
        t("encrypted")
    } else if p.was {
        t("may hold encrypted files")
    } else {
        t("not encrypted")
    }
}

/// A kind of place as the server names it, in the language shown (the server's word is what is compared).
fn kind_name(kind: &str) -> &str {
    match kind {
        "Section" => t("Section"),
        "Storage" => t("Storage"),
        "Own storage" => t("Own storage"),
        "Everyone" => t("Everyone"),
        "My files" => t("My files"),
        other => other,
    }
}

/// A place's name, in the language shown where the server made it up.
fn place_name<'a>(id: &str, name: &'a str) -> &'a str {
    if id == USERS {
        t("Users")
    } else if name == "Fileflop's own storage" {
        t("Fileflop's own storage")
    } else {
        name
    }
}

impl FileflopApp {
    /// The page's state at its title: whether the server has a key, and the right one.
    fn encryption_tag(&mut self, ui: &Ui) -> Option<(&'static str, egui::Color32)> {
        let pal = self.pal;
        let key = kept(ui).lock().unwrap().info.as_ref().map(|i| i.key)?;
        Some(match key {
            KeyState::Given => (t("Key given"), pal.good),
            KeyState::None => (t("No key"), pal.subtle),
            KeyState::Wrong => (t("Wrong key"), pal.danger),
        })
    }

    /// What the Encryption page knows, asked again when due (the start page reads it).
    pub(super) fn encryption_known(&self, ui: &Ui, ask: bool) -> super::overview::Known<EncryptionInfo> {
        let view = kept(ui);
        let now = ui.input(|i| i.time);
        if ask && view.lock().unwrap().at.map(|t| now - t > AGAIN).unwrap_or(true) {
            self.ask_encryption(&view, now);
        }
        let v = view.lock().unwrap();
        match (&v.info, &v.error) {
            (_, Some(_)) => super::overview::Known::Failed,
            (Some(i), None) => super::overview::Known::Got(i.clone()),
            (None, None) => super::overview::Known::Waiting,
        }
    }

    fn ask_encryption(&self, view: &Arc<Mutex<EncView>>, now: f64) {
        view.lock().unwrap().at = Some(now);
        let v = view.clone();
        self.get("/api/encryption".into(), move |_app, r: Result<EncryptionInfo, String>| {
            let mut v = v.lock().unwrap();
            match r {
                Ok(i) => {
                    v.info = Some(i);
                    v.error = None;
                }
                Err(e) => v.error = Some(e),
            }
        });
    }

    fn encryption_page(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let view = kept(ui);
        let now = ui.input(|i| i.time);
        let (due, busy) = {
            let v = view.lock().unwrap();
            let busy = v.info.as_ref().map(|i| i.job.is_some()).unwrap_or(false);
            (v.at.map(|t| now - t > if busy { AGAIN_BUSY } else { AGAIN }).unwrap_or(true), busy)
        };
        if due {
            self.ask_encryption(&view, now);
        }
        if busy {
            ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(AGAIN_BUSY));
        }
        let (info, error, sure, flip) = {
            let v = view.lock().unwrap();
            (v.info.clone(), v.error.clone(), v.sure.clone(), v.flip.clone())
        };
        let mut new_flip: Option<Option<(String, bool)>> = None;
        let mut ask: Option<EncOp> = None;
        let mut new_sure: Option<Option<(String, bool)>> = None;
        let Some(i) = info else {
            card(ui, &pal, |ui| {
                ui.set_min_width(ui.available_width());
                match &error {
                    Some(e) => note(ui, e, true, &pal),
                    None => small(ui, t("Asking the server…"), &pal),
                }
            });
            return;
        };
        let can = i.key == KeyState::Given;
        let idle = i.job.is_none();

        // The key.
        card(ui, &pal, |ui| {
            ui.set_min_width(ui.available_width());
            if let Some(e) = &error {
                note(ui, e, true, &pal);
            }
            let (head, bad, more) = match i.key {
                KeyState::Given => (t("This server has an encryption key."), false, t("New files are encrypted in the places where that is switched on, and so is what Fileflop keeps itself: accounts, settings, notes, comments, pads.")),
                KeyState::None => (t("This server has no encryption key. Nothing is encrypted."), false, t("To begin, give the server a key: a file holding 32 random bytes written as base64, named by FILEFLOP_ENCRYPTION_KEY_FILE, and start it again.")),
                KeyState::Wrong => (t("The key given isn't the one files were encrypted with."), true, t("Nothing is encrypted with it, and the files of before can't be opened. Give the key of before; or, when the change is meant, give the key of before as FILEFLOP_ENCRYPTION_OLD_KEY_FILES too.")),
            };
            ui.label(RichText::new(head).font(font(13.5)).color(if bad { pal.danger } else { pal.text }));
            ui.add_space(2.0);
            small(ui, more, &pal);
            if i.key == KeyState::Given {
                // (A line of its own, never folded away: losing the key loses everything.)
                ui.add_space(4.0);
                ui.add(egui::Label::new(RichText::new(t("Keep a copy of the key somewhere else. Without it none of this can be opened, and the server doesn't start.")).font(font(12.5)).color(pal.text)).wrap());
            }
            if let Some(own) = &i.own {
                ui.add_space(6.0);
                small(ui, &tf("What Fileflop keeps itself: {found}", &[("found", &found_with(own, t("no files.")))]), &pal);
            }
            // A key change.
            if i.earlier_missing {
                ui.add_space(8.0);
                note(ui, t("The key was changed, and files of the key of before may still be here. That key isn't given, so they can't be opened. Give it as FILEFLOP_ENCRYPTION_OLD_KEY_FILES and start the server again."), true, &pal);
            } else if i.earlier_needed {
                ui.add_space(8.0);
                ui.label(RichText::new(t("The key was changed. The key of before is still needed.")).font(font(13.5)).color(pal.text));
                ui.add_space(2.0);
                small(ui, t("Files encrypted with it are opened as always. Move them to the new key, and this page says when the key of before can be taken away."), &pal);
                if can && idle {
                    ui.add_space(6.0);
                    if soft_button(ui, t("Move everything to the new key"), Some(Icon::Key), &pal, false).clicked() {
                        ask = Some(EncOp::NewKey);
                    }
                }
            } else if i.earlier_given && can && i.earlier_clear {
                ui.add_space(8.0);
                note(ui, t("No file needs an earlier key any more. FILEFLOP_ENCRYPTION_OLD_KEY_FILES can be taken away."), false, &pal);
            } else if i.earlier_given && can {
                ui.add_space(8.0);
                small(ui, t("An earlier key is given too. Press \"Check everything\" to learn whether a file still needs it."), &pal);
            }
        });
        ui.add_space(10.0);

        // The work going on, or how the last one ended.
        if let Some(job) = &i.job {
            card(ui, &pal, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.set_min_height(32.0);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if job.stopping {
                            small(ui, t("Stopping…"), &pal);
                        } else if soft_button(ui, t("Stop"), None, &pal, false).clicked() {
                            ask = Some(EncOp::Stop);
                        }
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            ui.add(egui::Label::new(RichText::new(work_words(job.work, &job.place)).font(font(13.5)).color(pal.text)).truncate());
                        });
                    });
                });
                if job.work != EncWork::Check {
                    let failed = number(job.failed);
                    let words = match (job.total > 0, job.failed > 0) {
                        (true, false) => tf("{done} of {total} done. It can be stopped and asked again: what is done stays done.", &[("done", &number(job.done.min(job.total))), ("total", &files(job.total))]),
                        (true, true) => tf("{done} of {total} done, {failed} couldn't be. It can be stopped and asked again: what is done stays done.", &[("done", &number(job.done.min(job.total))), ("total", &files(job.total)), ("failed", &failed)]),
                        (false, false) => tf("{done} done. It can be stopped and asked again: what is done stays done.", &[("done", &files(job.done))]),
                        (false, true) => tf("{done} done, {failed} couldn't be. It can be stopped and asked again: what is done stays done.", &[("done", &files(job.done)), ("failed", &failed)]),
                    };
                    small(ui, &words, &pal);
                }
            });
            ui.add_space(10.0);
        }

        // The places, as a table: each place's row with its switch, what a check found, and under it what is
        // inside (each person's files, the sections kept there), which follow its switch.
        card(ui, &pal, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.set_min_height(36.0);
                let words = match (i.checked.is_some(), i.places.len()) {
                    (false, _) => t("Not checked since the server started").to_string(),
                    (true, n) => tn(n, "1 place", "{n} places"),
                };
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if idle && soft_button(ui, t("Check everything"), Some(Icon::Restore), &pal, false).clicked() {
                        ask = Some(EncOp::Check);
                    }
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.add(egui::Label::new(RichText::new(words).font(font(12.5)).color(pal.subtle)).truncate());
                    });
                });
            });
            if idle && !i.said.is_empty() {
                small(ui, &i.said, &pal);
                ui.add_space(4.0);
            }
            // A section on a mounted folder comes right under that storage, set in a little.
            let mut order: Vec<(&EncPlace, bool)> = Vec::new();
            for p in i.places.iter().filter(|p| p.inside.is_empty()) {
                order.push((p, false));
                order.extend(i.places.iter().filter(|c| !c.inside.is_empty() && c.inside == p.name).map(|c| (c, true)));
            }
            order.extend(i.places.iter().filter(|c| !c.inside.is_empty() && !i.places.iter().any(|p| p.inside.is_empty() && p.name == c.inside)).map(|c| (c, false)));
            // (Every name whole: the columns give way first.)
            let widest = order
                .iter()
                .map(|(p, _)| {
                    let set_in = if !p.inside.is_empty() { INDENT } else { 0.0 };
                    let own = text_width(ui.painter(), &p.name, font(14.0)) + 8.0 + set_in;
                    let parts = p.parts.iter().map(|q| text_width(ui.painter(), &q.name, font(14.0)) + 8.0 + set_in + INDENT).fold(0.0, f32::max);
                    own.max(parts)
                })
                .fold(0.0, f32::max);
            let lay = lay_out(ui.available_width(), widest.clamp(160.0, 360.0));
            let cols: Vec<TableCol> = lay.cols().iter().map(|c| TableCol { label: crate::lang::look(c.label), width: c.width, grow: c.grow }).collect();
            table_head(ui, &lay.fit, t("Place"), &cols, &pal);
            ui.spacing_mut().item_spacing.y = 2.0;
            let ctx = PlaceCtx { pal, can, idle, flip: flip.clone(), sure: sure.clone(), places: &i.places };
            let mut pressed = Pressed::default();
            // Where the dot of the last place not set in is, for a section under it that follows its switch.
            let mut above: Option<Pos2> = None;
            for (p, under) in order {
                let set_in = if p.inside.is_empty() { 0.0 } else { INDENT };
                let dot = set_in_by(ui, set_in, |ui| place_rows(ui, p, &lay.set_in(set_in), under, &ctx, &mut pressed));
                if p.inside.is_empty() {
                    above = Some(dot);
                } else if let (Some(top), true, true) = (above, under, !p.by.is_empty()) {
                    follows_line(ui, top, dot, &pal);
                }
            }
            if pressed.flip.is_some() {
                new_flip = pressed.flip;
            }
            if pressed.sure.is_some() {
                new_sure = pressed.sure;
            }
            if pressed.ask.is_some() {
                ask = pressed.ask;
            }
            ui.add_space(8.0);
            small(ui, if can { t("On: all files there are encrypted, the ones there now and every new one. Off: they are made readable again.") } else { t("Places can be switched on once this server has a key.") }, &pal);
        });

        if let Some(s) = new_sure {
            view.lock().unwrap().sure = s;
        }
        if let Some(f) = new_flip {
            view.lock().unwrap().flip = f;
        }
        if let Some(op) = ask {
            let v = view.clone();
            self.admin_op(AdminOp::Encryption(op), move |app, r| {
                v.lock().unwrap().at = None;
                if let Err(e) = r {
                    app.oops(e);
                }
            });
        }
    }
}

/// The columns of the table of places: the switch in a column of its own; or, when that doesn't fit, at the
/// row's end (`SWITCH_TAIL` wide), with the kind and what a check found as columns when there is room.
const WIDE_COLS: [TableCol; 3] = [
    TableCol { label: tl("Kind"), width: 110.0, grow: false },
    TableCol { label: tl("Encryption"), width: 150.0, grow: false },
    TableCol { label: tl("What a check found"), width: 200.0, grow: true },
];
const WIDE_DROP: [usize; 3] = [0, 1, 2];
const NARROW_COLS: [TableCol; 2] = [TableCol { label: tl("Kind"), width: 110.0, grow: false }, TableCol { label: tl("What a check found"), width: 200.0, grow: true }];
const NARROW_DROP: [usize; 2] = [0, 1];
const SWITCH_TAIL: f32 = 108.0;
/// How far what is inside a place is set in.
const INDENT: f32 = 18.0;
/// A long list of what is inside a place starts folded.
const OPEN_UP_TO: usize = 5;

/// How the table of places is laid out at one width.
struct Lay {
    /// The switch has a column (else it is at the row's end).
    wide: bool,
    fit: TableFit,
}

impl Lay {
    fn cols(&self) -> &'static [TableCol] {
        if self.wide {
            &WIDE_COLS
        } else {
            &NARROW_COLS
        }
    }
    /// The column of what a check found.
    fn found(&self) -> usize {
        if self.wide {
            2
        } else {
            1
        }
    }
    /// The same columns for rows set in by `by` (their row starts that much further right).
    fn set_in(&self, by: f32) -> Lay {
        let mut fit = self.fit.clone();
        fit.name = (fit.name - by).max(0.0);
        for c in fit.cols.iter_mut().flatten() {
            c.0 -= by;
        }
        Lay { wide: self.wide, fit }
    }
    /// Where a row's switch goes.
    fn switch_rect(&self, row: Rect) -> Rect {
        match (self.wide, self.fit.cols[1]) {
            (true, Some((x, w))) => Rect::from_min_max(Pos2::new(row.min.x + x, row.min.y), Pos2::new(row.min.x + x + w, row.max.y)),
            _ => Rect::from_min_max(Pos2::new(row.max.x - self.fit.tail, row.min.y), Pos2::new(row.max.x - 4.0, row.max.y)),
        }
    }
    /// The fit a row is drawn with: with the switch in its column, the row's second line stops before it.
    fn row_fit(&self, row_width: f32) -> TableFit {
        let mut fit = self.fit.clone();
        if let (true, Some((x, _))) = (self.wide, self.fit.cols[1]) {
            fit.tail = (row_width - x + 4.0).max(fit.tail);
        }
        fit
    }
}

fn lay_out(width: f32, name_min: f32) -> Lay {
    let fit = fit_table(width, 40.0, 8.0, name_min, &WIDE_COLS, &WIDE_DROP);
    if fit.cols[1].is_some() {
        return Lay { wide: true, fit };
    }
    Lay { wide: false, fit: fit_table(width, 40.0, SWITCH_TAIL, name_min, &NARROW_COLS, &NARROW_DROP) }
}

/// The id of the place that is every person's own folder (convert.rs).
const USERS: &str = "users";

/// What a place's switch is for, in a few words: "My files" of all people for Users; for another place the
/// sections that go with it. None when there is nothing to say.
fn covers_words(users: bool, n: usize) -> Option<String> {
    match (users, n) {
        (_, 0) => None,
        (true, 1) => Some(t("\"My files\" of 1 person").into()),
        (true, n) => Some(tf("\"My files\" of all {n} people", &[("n", &number(n as u64))])),
        (false, 1) => Some(t("With 1 section in it").into()),
        (false, n) => Some(tf("With {n} sections in it", &[("n", &number(n as u64))])),
    }
}

/// "A", "A and B", "A, B and C".
fn listed(names: &[&str]) -> String {
    match names {
        [] => String::new(),
        [one] => one.to_string(),
        [first @ .., last] => tf("{first} and {last}", &[("first", &first.join(", ")), ("last", last)]),
    }
}

/// Words for a cell when they fit its column, or (the column didn't fit) the row's second line after `before`
/// (what that line holds already); else none there, and they go under the row, wrapped (never cut). `width`:
/// the row's. `red` words never go to the faint second line.
fn cell_or_under(ui: &Ui, lay: &Lay, width: f32, words: String, before: &[&str], red: bool) -> (String, Option<String>) {
    if words.is_empty() {
        return (words, None);
    }
    let fits = match lay.fit.cols.get(lay.found()).copied().flatten() {
        Some((_, w)) => text_width(ui.painter(), &words, font(13.0)) <= w,
        None if red => false,
        None => {
            let line: Vec<&str> = before.iter().copied().filter(|s| !s.is_empty()).chain([words.as_str()]).collect();
            let fit = lay.row_fit(width);
            text_width(ui.painter(), &line.join(" · "), font(11.5)) <= width - fit.tail - fit.lead - 8.0
        }
    };
    if fits {
        (words, None)
    } else {
        (String::new(), Some(words))
    }
}

/// Draws `add` set in by `by` (all of it, rows and lines alike).
fn set_in_by<R>(ui: &mut Ui, by: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    if by <= 0.0 {
        return add(ui);
    }
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.add_space(by);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            add(ui)
        })
        .inner
    })
    .inner
}

/// A thin line from the dot of the row above down to a row that follows its switch.
fn follows_line(ui: &Ui, from: Pos2, to: Pos2, pal: &crate::theme::Pal) {
    let p = ui.painter();
    let ink = egui::Stroke::new(1.0, pal.border);
    p.line_segment([Pos2::new(from.x, from.y + 7.0), Pos2::new(from.x, to.y)], ink);
    p.line_segment([Pos2::new(from.x, to.y), Pos2::new(to.x - 7.0, to.y)], ink);
}

/// What the page needs to know to draw a place.
struct PlaceCtx<'a> {
    pal: crate::theme::Pal,
    /// The server has the right key.
    can: bool,
    /// No work is going on.
    idle: bool,
    flip: Option<(String, bool)>,
    sure: Option<(String, bool)>,
    places: &'a [EncPlace],
}

/// What was pressed among the places.
#[derive(Default)]
struct Pressed {
    flip: Option<Option<(String, bool)>>,
    sure: Option<Option<(String, bool)>>,
    ask: Option<EncOp>,
}

/// A place's row and everything under it: what it covers (folded when long), its lines, its question and its
/// work. `under`: it is right under the storage it is inside. Gives where its dot is.
fn place_rows(ui: &mut Ui, p: &EncPlace, lay: &Lay, under: bool, x: &PlaceCtx, out: &mut Pressed) -> Pos2 {
    let pal = x.pal;
    let c = p.counts.unwrap_or_default();
    // The switch, or why there is none.
    let switch = p.locked.is_empty() && p.by.is_empty() && (x.can || p.encrypt);
    let switch_words = if switch {
        String::new()
    } else if !p.by.is_empty() {
        if under { t("As above").to_string() } else { tf("As \"{name}\"", &[("name", &p.by)]) }
    } else if !p.locked.is_empty() {
        (if p.encrypt { t("On, locked") } else { t("Off, locked") }).to_string()
    } else {
        t("Off").to_string()
    };
    // What a check found, in a few words.
    let found = match (&p.counts, p.away) {
        _ if p.remote => t("Can't be checked here.").to_string(),
        (_, true) => t("Not known: can't be reached.").to_string(),
        (None, _) => t("Not checked yet.").to_string(),
        (Some(c), _) => found_words(c),
    };
    let found_ink = if c.stuck > 0 { pal.danger } else { pal.subtle };
    let second = if lay.wide { String::new() } else { switch_words.clone() };
    let kind_under = if lay.fit.cols[0].is_none() { kind_name(&p.kind) } else { "" };
    let (found_cell, found_under) = cell_or_under(ui, lay, ui.available_width(), found, &[&second, kind_under], c.stuck > 0);
    let mut tags: Vec<(String, egui::Color32)> = Vec::new();
    if p.away {
        tags.push((t("not reachable").into(), pal.danger));
    }
    if p.encrypt {
        tags.push((state_tag(p).into(), pal.good));
    } else if p.was {
        tags.push((state_tag(p).into(), pal.subtle));
    }
    let cells: Vec<(String, egui::Color32, bool)> = if lay.wide {
        vec![(kind_name(&p.kind).to_string(), pal.subtle, false), (switch_words.clone(), pal.subtle, false), (found_cell, found_ink, false)]
    } else {
        vec![(kind_name(&p.kind).to_string(), pal.subtle, false), (found_cell, found_ink, false)]
    };
    let mark = RowMark::Dot(if p.away || c.stuck > 0 { pal.danger } else if p.encrypt { pal.good } else { pal.faint });
    let row = RowLook { mark, name: place_name(&p.id, &p.name), off: false, tags: &tags, second: &second, cells: &cells };
    let r = list_row(ui, &lay.row_fit(ui.available_width()), &row, false, &pal);
    let dot = Pos2::new(r.rect.min.x + 20.0, r.rect.center().y);
    // The switch: new files here are encrypted, or not. The environment's word can't be changed here.
    if switch {
        let at = lay.switch_rect(r.rect);
        let layout = if lay.wide { egui::Layout::left_to_right(egui::Align::Center) } else { egui::Layout::right_to_left(egui::Align::Center) };
        let pick = ui.scope_builder(egui::UiBuilder::new().max_rect(at).layout(layout), |ui| ui.push_id(("switch", &p.id), |ui| segmented_line(ui, &[("off", t("Off")), ("on", t("On"))], if p.encrypt { "on" } else { "off" }, &pal)).inner).inner;
        if let Some(pick) = pick {
            if (pick == "on") != p.encrypt && x.idle {
                out.flip = Some(Some((p.id.clone(), pick == "on")));
            }
        }
    }
    // (The red tag went to the faint second line for want of room: said in red under the row.)
    if p.away && tags_that_fit(lay.fit.name - 8.0, text_width(ui.painter(), &p.name, font(14.0)), &[text_width(ui.painter(), t("not reachable"), font(11.5)) + 16.0]) == 0 {
        set_in_by(ui, lay.fit.lead, |ui| note(ui, t("Not reachable."), true, &pal));
    }
    // What a check found, when it has no room in the row.
    if let Some(w) = &found_under {
        set_in_by(ui, lay.fit.lead, |ui| {
            ui.add(egui::Label::new(RichText::new(w).font(font(12.5)).color(if c.stuck > 0 { pal.danger } else { pal.subtle })).wrap());
            ui.add_space(4.0);
        });
    }
    // The switch was pressed: what that does, and a yes.
    if let Some((_, on)) = x.flip.as_ref().filter(|(id, _)| *id == p.id && x.idle) {
        let on = *on;
        let words = match (on, p.remote) {
            (true, _) if p.id == USERS => t("The files of all users will be encrypted: the ones there now, one by one where they are, and every new one. Users notice nothing and can go on working. Other programs that read these folders won't be able to read the files any more.").to_string(),
            (false, _) if p.id == USERS => t("The files of all users will be made readable again, one by one where they are, and new ones are stored readable. Anyone who can get at the storage can then read them.").to_string(),
            (true, false) if p.kind == "Storage" => tf("Everything in \"{name}\" will be encrypted, the files of users and the sections kept in it too: the files there now, one by one where they are, and every new one. Other programs that read this folder won't be able to read them any more. People can go on working meanwhile.", &[("name", &p.name)]),
            (true, false) => tf("New files in \"{name}\" will be encrypted, and so will the files that are there now, one by one where they are. Other programs that read this folder won't be able to read them any more. People can go on working meanwhile.", &[("name", &p.name)]),
            (false, false) => tf("New files in \"{name}\" will be stored readable, and the encrypted files there are made readable again, one by one where they are. Anyone who can get at this storage can then read them.", &[("name", &p.name)]),
            (true, true) => tf("New files in \"{name}\" will be encrypted. What is there already stays as it is: FTP, S3 and SMB storage can't be gone through from here.", &[("name", &p.name)]),
            (false, true) => tf("New files in \"{name}\" will be stored readable. The encrypted files there stay encrypted, and are still opened: FTP, S3 and SMB storage can't be gone through from here.", &[("name", &p.name)]),
        };
        set_in_by(ui, lay.fit.lead, |ui| {
            ui.add_space(2.0);
            ui.add(egui::Label::new(RichText::new(words).font(font(12.5)).color(pal.text)).wrap());
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if primary_button(ui, if on { t("Switch on") } else { t("Switch off") }, Some(Icon::Lock), None).clicked() {
                    out.ask = Some(EncOp::Switch { place: p.id.clone(), on });
                    out.flip = Some(None);
                }
                if soft_button(ui, t("Cancel"), None, &pal, false).clicked() {
                    out.flip = Some(None);
                }
            });
            ui.add_space(6.0);
        });
    }
    // What its switch covers: everyone's folders, or each section kept there and the sections inside it that
    // follow it. A long list of them is folded.
    let users = p.id == USERS;
    let following = x.places.iter().filter(|o| !o.inside.is_empty() && o.inside == p.name && !o.by.is_empty()).count();
    let within = if users { p.parts.iter().filter(|q| q.kind == "My files").count() } else { p.parts.len() + following };
    if let Some(words) = covers_words(users, within) {
        let open = if p.parts.is_empty() {
            set_in_by(ui, lay.fit.lead, |ui| small(ui, &words, &pal));
            false
        } else {
            set_in_by(ui, lay.fit.lead, |ui| fold_line(ui, &format!("encryption-parts-{}", p.id), &words, p.parts.len() <= OPEN_UP_TO, &pal))
        };
        if open {
            let inner = lay.set_in(INDENT);
            for part in &p.parts {
                let stuck = part.counts.map(|c| c.stuck > 0).unwrap_or(false);
                let kind_under = if inner.fit.cols[0].is_none() { kind_name(&part.kind) } else { "" };
                let (found_cell, found_under) = cell_or_under(ui, &inner, ui.available_width() - INDENT, part.counts.as_ref().map(found_words).unwrap_or_default(), &[kind_under], stuck);
                let ink = if stuck { pal.danger } else { pal.subtle };
                let cells: Vec<(String, egui::Color32, bool)> = if inner.wide {
                    vec![(kind_name(&part.kind).to_string(), pal.subtle, false), (if part.by.is_empty() || !p.by.is_empty() { t("As above").into() } else { tf("As \"{name}\"", &[("name", &part.by)]) }, pal.faint, false), (found_cell, ink, false)]
                } else {
                    vec![(kind_name(&part.kind).to_string(), pal.subtle, false), (found_cell, ink, false)]
                };
                let look = RowLook { mark: RowMark::Dot(if stuck { pal.danger } else { pal.faint }), name: place_name("", &part.name), off: false, tags: &[], second: "", cells: &cells };
                let to = set_in_by(ui, INDENT, |ui| {
                    let r = list_row(ui, &inner.row_fit(ui.available_width()), &look, false, &pal);
                    if let Some(w) = &found_under {
                        set_in_by(ui, inner.fit.lead, |ui| ui.add(egui::Label::new(RichText::new(w).font(font(12.5)).color(if stuck { pal.danger } else { pal.subtle })).wrap()));
                    }
                    Pos2::new(r.rect.min.x + 20.0, r.rect.center().y)
                });
                follows_line(ui, dot, to, &pal);
            }
            ui.add_space(4.0);
        }
    }
    set_in_by(ui, lay.fit.lead, |ui| {
        if p.remote && (p.encrypt || p.was) {
            small(ui, t("FTP, S3 or SMB storage: files are encrypted as they are stored there. What is there can't be checked, encrypted afterwards or moved to a new key from here; after a key change, keep the key of before for it."), &pal);
        } else if p.remote {
            small(ui, t("FTP, S3 or SMB storage. Switched on, files are encrypted as they are stored there; what is there already stays as it is."), &pal);
        } else if p.away {
            small(ui, t("It can't be reached now, so nothing is known about its files."), &pal);
        }
        if !p.locked.is_empty() {
            small(ui, &tf("{reason}. It can't be changed here.", &[("reason", &p.locked)]), &pal);
        }
        if !p.by.is_empty() {
            small(ui, &tf("Encrypted because it is inside \"{name}\", which is switched on.", &[("name", &p.by)]), &pal);
        }
        // (Off, and yet some people's files are encrypted: with the storage they are in.)
        if users && p.by.is_empty() {
            let mut with: Vec<&str> = p.parts.iter().map(|q| q.by.as_str()).filter(|b| !b.is_empty()).collect();
            let n = with.len();
            with.sort();
            with.dedup();
            if n > 0 {
                let quoted: Vec<String> = with.iter().map(|w| format!("\"{w}\"")).collect();
                let quoted: Vec<&str> = quoted.iter().map(String::as_str).collect();
                small(ui, &tnf(n, "1 of them is encrypted already, with {storage}, where their files are.", "{n} of them are encrypted already, with {storage}, where their files are.", &[("storage", &listed(&quoted))]), &pal);
            }
        }
        // (Said once, at the storage: what in it isn't its switch's to say.)
        let apart: Vec<&str> = x.places.iter().filter(|o| !o.inside.is_empty() && o.inside == p.name && o.by.is_empty()).map(|o| o.name.as_str()).collect();
        if p.kind == "Own storage" && !p.encrypt {
            small(ui, t("Sections without a folder of their own. Users have their own switch."), &pal);
        }
        if !users && !p.encrypt && p.kind == "Storage" && !p.remote {
            small(ui, &tf("The rest of this storage. {names} have their own switch.", &[("names", &listed(&[&[t("Users")], apart.as_slice()].concat()))]), &pal);
        }
        if !p.stuck.is_empty() {
            let files = p.stuck.join(", ");
            let words = if c.stuck as usize > p.stuck.len() {
                tf("Can't be opened (encrypted with a key this server doesn't have, damaged, or not encrypted by Fileflop): {files} and {more} more.", &[("files", &files), ("more", &number(c.stuck - p.stuck.len() as u64))])
            } else {
                tf("Can't be opened (encrypted with a key this server doesn't have, damaged, or not encrypted by Fileflop): {files}.", &[("files", &files)])
            };
            ui.add(egui::Label::new(RichText::new(words).font(font(12.5)).color(pal.danger)).wrap());
        }
        // What can be done here.
        if p.was && c.encrypted + c.earlier > 0 {
            small(ui, t("Switched off: new files are stored readable. The encrypted ones are still opened as always."), &pal);
        }
        let to_seal = p.encrypt && c.readable > 0 && x.can;
        let to_open = !p.encrypt && p.was && c.encrypted + c.earlier > 0;
        if p.away || !x.idle || !(to_seal || to_open) {
            return;
        }
        let asked = x.sure.as_ref().is_some_and(|(id, _)| *id == p.id);
        ui.add_space(4.0);
        if !asked {
            let label = if to_seal { t("Encrypt what is here now") } else { t("Decrypt everything here") };
            if soft_button(ui, label, Some(Icon::Lock), &pal, false).clicked() {
                out.sure = Some(Some((p.id.clone(), to_seal)));
            }
            ui.add_space(4.0);
            return;
        }
        let seal = x.sure.as_ref().is_some_and(|(_, seal)| *seal) && to_seal;
        let words = if seal {
            if c.readable == 1 {
                tf("The readable file in \"{name}\" will be encrypted where it is. Other programs that read this folder won't be able to read it any more. People can go on working meanwhile.", &[("name", &p.name)])
            } else {
                tf("The {count} readable files in \"{name}\" will be encrypted where they are, one by one. Other programs that read this folder won't be able to read them any more. People can go on working meanwhile.", &[("count", &number(c.readable)), ("name", &p.name)])
            }
        } else {
            if c.encrypted + c.earlier == 1 {
                tf("The encrypted file in \"{name}\" will be made readable again where it is. Anyone who can get at this storage can then read it.", &[("name", &p.name)])
            } else {
                tf("The {count} encrypted files in \"{name}\" will be made readable again where they are. Anyone who can get at this storage can then read them.", &[("count", &number(c.encrypted + c.earlier)), ("name", &p.name)])
            }
        };
        ui.add(egui::Label::new(RichText::new(words).font(font(12.5)).color(pal.text)).wrap());
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            if primary_button(ui, if seal { t("Encrypt them") } else { t("Decrypt them") }, Some(Icon::Lock), None).clicked() {
                out.ask = Some(if seal { EncOp::Encrypt { place: p.id.clone() } } else { EncOp::Decrypt { place: p.id.clone() } });
                out.sure = Some(None);
            }
            if soft_button(ui, t("Cancel"), None, &pal, false).clicked() {
                out.sure = Some(None);
            }
        });
        ui.add_space(4.0);
    });
    dot
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_says_whose_files_its_switch_covers() {
        assert_eq!(covers_words(true, 0), None);
        assert_eq!(covers_words(true, 1).as_deref(), Some("\"My files\" of 1 person"));
        assert_eq!(covers_words(true, 1200).as_deref(), Some("\"My files\" of all 1,200 people"));
        assert_eq!(covers_words(false, 1).as_deref(), Some("With 1 section in it"));
        assert_eq!(covers_words(false, 2).as_deref(), Some("With 2 sections in it"));
        assert_eq!(listed(&["A", "B", "C"]), "A, B and C");
    }

    #[test]
    fn the_switch_keeps_a_column_when_wide_and_goes_to_the_row_end_when_narrow() {
        let wide = lay_out(1500.0, 200.0);
        assert!(wide.wide);
        assert!(wide.fit.cols.iter().all(|c| c.is_some()));
        let phone = lay_out(350.0, 200.0);
        assert!(!phone.wide);
        assert_eq!(phone.fit.tail, SWITCH_TAIL);
        // The name keeps its room at a phone's width: the columns go under it.
        assert!(phone.fit.name >= 200.0);
        // Set-in rows keep the same columns where they are.
        let inner = wide.set_in(INDENT);
        for (a, b) in wide.fit.cols.iter().zip(&inner.fit.cols) {
            assert_eq!(a.unwrap().0, b.unwrap().0 + INDENT);
        }
    }
}
