//! The files as columns: one column for each folder from the top of the place down to the folder being
//! shown, side by side, the way down marked in each; the last column is the folder being shown.
//!
//! The folder being shown stays what it is for everything else (the path at the top, New, uploads, the
//! details panel, the selection, the keys): its column draws `FileflopApp::items`. The columns before it
//! are read with the same listing request as any folder (`/api/list`, checked by the server as always)
//! and kept here, keyed by folder, for the place and the hidden-files choice they were read for. When the
//! page reads again (after a change, the server's news, coming back to the tab, "Read again"), they are
//! asked again too, and keep showing what they had until the answer is there.

use crate::app::{Action, DropAt, FileflopApp, Place};
use crate::icons::{self, Icon};
use crate::model::{Entry, SortKey};
use crate::net;
use crate::theme::{self, font, Pal};
use crate::views::paint_texture;
use crate::widgets::elided;
use eframe::egui::{self, Color32, CornerRadius, Pos2, Rect, ScrollArea, Sense, Stroke, StrokeKind, Ui};
use fileflop_shared::meta::FilesView;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use web_time::{Duration, Instant};

/// A column is this wide when the window has room for two; in a smaller one two share what there is.
pub const COLUMN_WIDTH: f32 = 240.0;
/// Columns may be this narrow to all fit without scrolling.
const COLUMN_SNUG: f32 = 200.0;
/// Narrower than this, a column takes the whole width (and the strip scrolls to reach the others).
const COLUMN_LEAST: f32 = 170.0;
const ROW: f32 = 30.0;
/// The page's margin at the right of the files (as `views.rs` sets it).
const MARGIN: f32 = 18.0;
const ROW_GAP: f32 = 2.0;
/// Room left and right of the rows inside a column.
const PAD: f32 = 6.0;
/// More folders than this are kept: then only those on the way to the shown folder stay.
const KEEP: usize = 48;
/// Clicks this soon after a click that went into a folder are a double click's second half: the
/// columns have just moved under the pointer, so it isn't taken as a click on what is there now.
const SETTLE: Duration = Duration::from_millis(450);

/// What one folder's column has.
#[derive(Default)]
struct Listing {
    /// As the server sent it (None: not here yet, or it failed).
    raw: Option<Vec<Entry>>,
    /// Why it couldn't be read, in a short sentence.
    error: Option<String>,
    asking: bool,
    /// The reading (see `ColumnsState::epoch`) this answer belongs to.
    epoch: u64,
    /// `raw` sorted and filtered as the person chose, and for which choice and marked folder.
    shown: Vec<Entry>,
    order: Option<(SortKey, bool, u8, Option<PathBuf>)>,
}

/// The listings of the folders along the way, and what the columns remember between frames.
#[derive(Default)]
pub struct ColumnsState {
    lists: HashMap<PathBuf, Listing>,
    /// The place (its id) and the hidden-files choice the listings are of.
    of: (String, bool),
    /// Counts each time the page reads again: a listing from an earlier one is asked again.
    epoch: u64,
    /// The folders drawn last, to move the strip and the columns only when the way changes.
    drawn: Vec<PathBuf>,
    /// The one thing selected in the last column when it was drawn last, to bring it into view when it changes.
    single: Option<PathBuf>,
    /// How far each column was scrolled when it was drawn last.
    offsets: HashMap<PathBuf, f32>,
    /// The folder on the way that each earlier column last brought into view.
    revealed: HashMap<PathBuf, PathBuf>,
    /// A click went into this folder at this moment (see `SETTLE`).
    went: Option<(Instant, PathBuf)>,
}

impl ColumnsState {
    /// The page reads again: every listing is old now (and is asked again when its column is drawn).
    pub fn stale(&mut self) {
        self.epoch += 1;
    }

    /// Forgets everything when the place or the hidden-files choice is another than the listings are of.
    fn fit(&mut self, root: &str, hidden: bool) {
        if self.of.0 != root || self.of.1 != hidden {
            self.lists.clear();
            self.offsets.clear();
            self.revealed.clear();
            self.of = (root.to_string(), hidden);
        }
    }

    /// A folder's listing that came by other ways (the folder being shown was read).
    fn heard(&mut self, root: &str, hidden: bool, dir: &Path, entries: &[Entry]) {
        self.fit(root, hidden);
        let epoch = self.epoch;
        let l = self.lists.entry(dir.to_path_buf()).or_default();
        if !l.asking {
            *l = Listing { raw: Some(entries.to_vec()), epoch, ..Listing::default() };
        }
    }

    /// Is this folder's listing missing or old, and not being asked for?
    fn wants(&self, dir: &Path) -> bool {
        match self.lists.get(dir) {
            None => true,
            Some(l) => !l.asking && l.epoch < self.epoch,
        }
    }

    /// Keeps the listings few: past `KEEP`, only those on the way to the shown folder.
    fn prune(&mut self, way: &[PathBuf]) {
        if self.lists.len() > KEEP {
            self.lists.retain(|d, _| way.contains(d));
            self.offsets.retain(|d, _| way.contains(d));
            self.revealed.retain(|d, _| way.contains(d));
        }
    }
}

/// The folders from the top of the place (`home`) down to `dir`, both included.
pub fn way_down(home: &Path, dir: &Path) -> Vec<PathBuf> {
    if !dir.starts_with(home) {
        return vec![home.to_path_buf()];
    }
    let mut way = vec![dir.to_path_buf()];
    let mut p = dir.to_path_buf();
    while p != home && p.pop() && p.starts_with(home) {
        way.push(p.clone());
    }
    way.reverse();
    way
}

/// How wide each of `n` columns is in a strip `room` wide: the usual width when they fit; a little
/// narrower (down to `COLUMN_SNUG`) when that makes them all fit; else as usual, and the strip scrolls.
/// When even two don't fit, two share the room, and in a very small one a column takes it all.
pub fn column_width(room: f32, n: usize) -> f32 {
    let n = n.max(1) as f32;
    if room >= 2.0 * COLUMN_WIDTH {
        if n * COLUMN_WIDTH > room && room / n >= COLUMN_SNUG {
            (room / n).floor()
        } else {
            COLUMN_WIDTH
        }
    } else if room >= 2.0 * COLUMN_LEAST {
        (room / 2.0).floor()
    } else {
        room.max(120.0)
    }
}

/// The same, with the width the person pulled the columns to (`pulled`; 0: the usual): theirs while two
/// fit at it, else the small-window rule wins (two share the room, or one takes it).
pub fn column_width_pulled(room: f32, n: usize, pulled: f32) -> f32 {
    let pulled = fileflop_shared::columns::columns_width(pulled);
    if pulled <= 0.0 {
        column_width(room, n)
    } else if room >= 2.0 * pulled {
        pulled
    } else if room >= 2.0 * COLUMN_LEAST {
        (room / 2.0).floor().min(pulled)
    } else {
        room.max(120.0)
    }
}

/// How far a column `height` tall, scrolled `offset`, must be scrolled so that row `index` is seen
/// whole (None: it already is).
pub fn reveal(index: usize, offset: f32, height: f32) -> Option<f32> {
    let top = index as f32 * (ROW + ROW_GAP);
    if top < offset {
        Some((top - ROW_GAP).max(0.0))
    } else if top + ROW > offset + height {
        Some(top + ROW - height + ROW_GAP)
    } else {
        None
    }
}

/// What a column has to show.
enum Rows {
    Some(usize),
    Waiting,
    Failed(String),
}

/// A small action button at the end of a row in the last column.
#[derive(Clone, Copy)]
enum RowAct {
    Look,
    Edit,
    Download,
}

impl FileflopApp {
    /// The files are shown as columns: chosen so, and in a folder (elsewhere the list stands in).
    pub fn columns_shown(&self) -> bool {
        self.settings.view() == FilesView::Columns && matches!(self.place, Place::Files(_))
    }

    /// The folder being shown was read: its column can be shown again at once when it is one of the
    /// earlier ones later (going into a folder inside it).
    pub fn columns_heard(&mut self, dir: &Path, entries: &[Entry]) {
        if self.settings.view() == FilesView::Columns {
            let (root, hidden) = (self.root_id(), self.settings.show_hidden);
            self.columns.heard(&root, hidden, dir, entries);
        }
    }

    /// Asks the server for one earlier folder's listing.
    fn column_ask(&mut self, dir: PathBuf) {
        let (root, hidden, epoch) = (self.root_id(), self.settings.show_hidden, self.columns.epoch);
        self.columns.lists.entry(dir.clone()).or_default().asking = true;
        // (Without the page's name: the folder the server watches for this page stays the one shown.)
        let url = net::url("/api/list", &[("root", &root), ("path", &dir.to_string_lossy()), ("hidden", if hidden { "1" } else { "0" })]);
        self.get(url, move |app, r: Result<Vec<Entry>, String>| {
            if app.columns.of != (root, hidden) {
                return;
            }
            let Some(l) = app.columns.lists.get_mut(&dir) else { return };
            l.asking = false;
            l.epoch = epoch;
            l.order = None;
            match r {
                Ok(v) => {
                    l.raw = Some(v);
                    l.error = None;
                }
                Err(e) => {
                    l.raw = None;
                    l.error = Some(short_error(&e));
                }
            }
        });
    }

    /// An earlier folder's column: sorted and filtered as the person chose (the folder on the way down
    /// stays, whatever its rating).
    fn column_rows(&mut self, dir: &Path, next: Option<&Path>) -> Rows {
        let Some(mut l) = self.columns.lists.remove(dir) else { return Rows::Waiting };
        let rows = match (&l.raw, &l.error) {
            (Some(raw), _) => {
                let order = (self.settings.sort_key, self.settings.sort_ascending, self.min_rating, next.map(Path::to_path_buf));
                if l.order.as_ref() != Some(&order) {
                    let mut shown = raw.clone();
                    self.sort_items(&mut shown);
                    if self.min_rating > 0 {
                        shown.retain(|e| Some(e.path.as_path()) == next || self.meta.rating(&self.rel(&e.path)) >= self.min_rating);
                    }
                    l.shown = shown;
                    l.order = Some(order);
                }
                Rows::Some(l.shown.len())
            }
            (None, Some(e)) => Rows::Failed(e.clone()),
            (None, None) => Rows::Waiting,
        };
        self.columns.lists.insert(dir.to_path_buf(), l);
        rows
    }

    /// The `i`th thing of a column (the last column is the folder being shown).
    fn column_entry(&self, dir: &Path, last: bool, i: usize) -> Option<Entry> {
        if last {
            self.items.get(i).cloned()
        } else {
            self.columns.lists.get(dir).and_then(|l| l.shown.get(i)).cloned()
        }
    }

    /// The files as columns, filling what is left of the page.
    pub fn columns_view(&mut self, ui: &mut Ui) {
        let Place::Files(here) = self.place.clone() else { return };
        let (root, hidden) = (self.root_id(), self.settings.show_hidden);
        self.columns.fit(&root, hidden);
        let way = way_down(&self.home, &here);
        for d in &way[..way.len() - 1] {
            if self.columns.wants(d) {
                self.column_ask(d.clone());
            }
        }
        self.columns.prune(&way);
        let moved = self.columns.drawn != way;
        self.scroll_top = false;

        let pal = self.pal;
        // What is seen of the page, less its margin: in a small window the buttons above the files can be
        // wider than the window, and the page's room grows with them.
        let mut area = ui.available_rect_before_wrap();
        area.max.x = area.max.x.min(ui.clip_rect().max.x - MARGIN);
        let width = column_width_pulled(area.width(), way.len(), self.settings.columns_width);
        let strip_w = width * way.len() as f32;
        // The line above the columns, as the list has under its heading.
        ui.painter().hline(area.x_range(), area.min.y, Stroke::new(1.0, pal.border));
        let mut sa = ScrollArea::horizontal().id_salt("columns").auto_shrink([false, false]);
        if moved {
            // The newest column comes into view (only when the way changes: the earlier ones stay reachable).
            sa = sa.horizontal_scroll_offset((strip_w - area.width()).max(0.0));
        }
        ui.scope_builder(egui::UiBuilder::new().max_rect(area), |ui| sa.show(ui, |ui| {
            let height = ui.available_height();
            let (strip, _) = ui.allocate_exact_size(egui::vec2(strip_w, height), Sense::hover());
            for (i, dir) in way.iter().enumerate() {
                let rect = Rect::from_min_size(Pos2::new(strip.min.x + i as f32 * width, strip.min.y), egui::vec2(width, height));
                if !ui.is_rect_visible(rect) {
                    continue;
                }
                let next = way.get(i + 1).map(PathBuf::as_path);
                ui.scope_builder(egui::UiBuilder::new().max_rect(rect).id_salt(("column", dir)), |ui| self.column(ui, rect, dir, next));
                // The line between two columns.
                ui.painter().vline(rect.max.x - 0.5, rect.y_range(), Stroke::new(1.0, pal.border));
            }
            // The lines at their right, to pull: all columns share the width. (After all the columns, so a
            // pull wins over the rows beside the line.)
            for i in 0..way.len() {
                let right = strip.min.x + (i + 1) as f32 * width;
                let edge = Rect::from_min_max(Pos2::new(right - 4.0, strip.min.y), Pos2::new(right + 4.0, strip.max.y));
                if !ui.is_rect_visible(edge) {
                    continue;
                }
                let pull = self.pull_edge(ui, edge, &format!("columns {i}"), false, "Pull to make the columns wider or narrower. Double-click: as they were.");
                if let Some(x) = pull.at {
                    self.settings.columns_width = fileflop_shared::columns::columns_width(((x - strip.min.x) / (i + 1) as f32).max(1.0));
                }
                if pull.reset {
                    self.settings.columns_width = 0.0;
                    self.save_settings();
                }
            }
        }));
        self.columns.drawn = way;
    }

    /// One column: the folder `dir`, with `next` (the folder on the way down) marked; the last column
    /// when there is none.
    fn column(&mut self, ui: &mut Ui, rect: Rect, dir: &Path, next: Option<&Path>) {
        let pal = self.pal;
        let last = next.is_none();
        // A column's empty space takes a drop into its folder (framed after the rows, when none of them took it).
        self.quiet_drop_spot(ui, rect, DropAt::Folder(dir.to_path_buf()));
        let rows = if last {
            if self.listing && self.items.is_empty() {
                Rows::Waiting
            } else {
                Rows::Some(self.items.len())
            }
        } else {
            // An earlier column: a click on its empty space shows that folder.
            let bg = ui.interact(rect, ui.scope_id().with("background"), Sense::click());
            if bg.clicked() && !self.settling(dir) {
                self.go(Place::Files(dir.to_path_buf()));
            }
            self.column_rows(dir, next)
        };
        self.column_inside(ui, rect, dir, next, rows);
        if self.drag_pos(ui.ctx()).is_some_and(|p| rect.contains(p)) && self.drop_at.as_ref() == Some(&DropAt::Folder(dir.to_path_buf())) {
            ui.painter().rect_stroke(rect.shrink(2.0), CornerRadius::same(10), Stroke::new(2.0, pal.accent), StrokeKind::Inside);
        }
    }

    /// Like `drop_spot`, without its frame.
    fn quiet_drop_spot(&mut self, ui: &Ui, rect: Rect, at: DropAt) {
        let seen = rect.intersect(ui.clip_rect());
        if !seen.is_positive() {
            return;
        }
        self.drop_spots.push((seen, at.clone()));
        if self.drag_pos(ui.ctx()).is_some_and(|p| seen.contains(p)) && self.may_drop(&at) {
            self.drop_at = Some(at);
        }
    }

    /// What a column holds: its rows, or that it is empty, coming, or couldn't be read.
    fn column_inside(&mut self, ui: &mut Ui, rect: Rect, dir: &Path, next: Option<&Path>, rows: Rows) {
        let pal = self.pal;
        let last = next.is_none();
        let inner = rect.shrink2(egui::vec2(PAD, 0.0));
        let n = match rows {
            Rows::Some(0) => {
                ui.painter().text(Pos2::new(rect.center().x, rect.min.y + 28.0), egui::Align2::CENTER_CENTER, "Nothing here", font(13.0), pal.faint);
                return;
            }
            Rows::Some(n) => n,
            Rows::Waiting => {
                ui.put(Rect::from_center_size(Pos2::new(rect.center().x, rect.min.y + 28.0), egui::vec2(20.0, 20.0)), egui::Spinner::new().size(16.0).color(pal.accent));
                return;
            }
            Rows::Failed(e) => {
                let r = Rect::from_min_max(Pos2::new(inner.min.x + 6.0, rect.min.y + 14.0), Pos2::new(inner.max.x - 6.0, rect.max.y));
                ui.scope_builder(egui::UiBuilder::new().max_rect(r), |ui| {
                    ui.add(egui::Label::new(egui::RichText::new(e).font(font(12.5)).color(pal.danger)).wrap());
                });
                return;
            }
        };

        // Where the column scrolls to: the marked folder, or (in the last column) the one thing selected,
        // brought into view when it changes.
        let offset = self.columns.offsets.get(dir).copied().unwrap_or(0.0);
        let view_h = rect.height() - 8.0;
        let mut to = None;
        if last {
            let single = self.single().map(|e| e.path.clone());
            if single != self.columns.single {
                if let Some(i) = single.as_ref().and_then(|p| self.items.iter().position(|e| &e.path == p)) {
                    to = reveal(i, offset, view_h);
                }
                self.columns.single = single;
            }
        } else if self.columns.revealed.get(dir).map(PathBuf::as_path) != next {
            // (Once for each folder on the way, also when the listing comes later than the way changed.)
            if let Some(i) = next.and_then(|p| self.columns.lists.get(dir).and_then(|l| l.shown.iter().position(|e| e.path == p))) {
                to = reveal(i, offset, view_h);
                self.columns.revealed.insert(dir.to_path_buf(), next.map(Path::to_path_buf).unwrap_or_default());
            }
        }
        let mut sa = ScrollArea::vertical().id_salt(("rows", dir)).auto_shrink([false, false]);
        if let Some(y) = to {
            sa = sa.vertical_scroll_offset(y);
        }
        let out = ui.scope_builder(egui::UiBuilder::new().max_rect(inner.with_min_y(rect.min.y + 4.0)), |ui| {
            ui.spacing_mut().item_spacing.y = ROW_GAP;
            sa.show_rows(ui, ROW, n, |ui, range| {
                for i in range {
                    if let Some(e) = self.column_entry(dir, last, i) {
                        self.column_row(ui, &e, dir, next);
                    }
                }
            })
        });
        self.page_scrolls(&out.inner);
        self.columns.offsets.insert(dir.to_path_buf(), out.inner.state.clamped_offset().y);
    }

    /// One row: a small picture, the name, and for a folder a small arrow at the end.
    fn column_row(&mut self, ui: &mut Ui, e: &Entry, dir: &Path, next: Option<&Path>) {
        let pal = self.pal;
        let last = next.is_none();
        let w = ui.available_width();
        let (rect, _) = ui.allocate_exact_size(egui::vec2(w, ROW), Sense::hover());
        // (An id of its own, as a row of the list has: the menu stays when the details open.)
        let resp = ui.interact(rect, ui.scope_id().with(("item", &e.path)), Sense::click_and_drag());
        // Look, edit, download at the end of a file's row in the last column, under the pointer or when it
        // is the one selected (as in the list), when the column is wide enough to keep room for the name.
        // (A folder keeps its arrow: a click opens it, and the rest is in its menu.)
        let mut acts: Vec<(Icon, String, RowAct)> = Vec::new();
        let only = self.selection.len() == 1 && self.selection.contains(&e.path);
        if last && !e.is_dir && w >= COLUMN_WIDTH - 2.0 * PAD - 1.0 && (ui.rect_contains_pointer(rect) || only) && self.drag.is_none() {
            acts.push((Icon::Eye, "Look at it".to_string(), RowAct::Look));
            if let Some(editor) = self.editor_for(e) {
                acts.push((Icon::Pencil, format!("Edit in {}", editor.name), RowAct::Edit));
            } else if self.may_edit_text(e) {
                acts.push((Icon::Pencil, "Edit".to_string(), RowAct::Edit));
            }
            if self.may().download {
                acts.push((Icon::Download, "Download".to_string(), RowAct::Download));
            }
        }
        const ACT: f32 = 26.0;
        let act_resps: Vec<egui::Response> = acts
            .iter()
            .enumerate()
            .map(|(k, _)| {
                let x = rect.max.x - 4.0 - (acts.len() - k) as f32 * ACT;
                let r = Rect::from_min_size(Pos2::new(x, rect.center().y - ACT / 2.0), egui::vec2(ACT, ACT));
                ui.interact(r, ui.scope_id().with(("act", k, &e.path)), Sense::click())
            })
            .collect();

        if ui.is_rect_visible(rect) {
            let p = ui.painter().clone();
            let selected = last && self.selection.contains(&e.path);
            let on_way = next == Some(e.path.as_path());
            let over = resp.hovered() || act_resps.iter().any(|r| r.hovered());
            if selected {
                p.rect(rect, CornerRadius::same(7), pal.accent_soft, Stroke::new(1.0, pal.accent.gamma_multiply(0.6)), StrokeKind::Inside);
            } else if on_way {
                // The folder this column leads to: marked, but quieter than what is selected.
                p.rect_filled(rect, CornerRadius::same(7), way_fill(&pal));
            } else if over {
                p.rect_filled(rect, CornerRadius::same(7), pal.hover);
            }
            let icon = Rect::from_min_size(Pos2::new(rect.min.x + 7.0, rect.center().y - 9.0), egui::vec2(18.0, 18.0));
            match self.thumbs.get(e) {
                Some(tex) => paint_texture(ui, &tex, icon, true, 3),
                None if e.is_dir => theme::folder_art(&p, icon, &pal),
                None => theme::file_art(&p, icon, e.kind, "", &pal),
            }
            let name_x = icon.max.x + 9.0;
            let end = if !act_resps.is_empty() {
                rect.max.x - 8.0 - act_resps.len() as f32 * ACT
            } else if e.is_dir {
                rect.max.x - 24.0
            } else {
                rect.max.x - 8.0
            };
            let others = if e.is_dir { Vec::new() } else { self.others_here(&e.path) };
            let end = if others.is_empty() { end } else { end - 20.0 };
            let name = elided(&p, &e.name, font(13.5), pal.text, end - name_x);
            let name_right = name_x + name.size().x;
            p.galley(Pos2::new(name_x, rect.center().y - name.size().y / 2.0), name, pal.text);
            if !others.is_empty() {
                crate::opens::mark(ui, &p, Rect::from_center_size(Pos2::new(name_right + 13.0, rect.center().y), egui::vec2(13.0, 13.0)), &others, &e.path, &pal);
            }
            if e.is_dir && act_resps.is_empty() {
                let chev = if selected { pal.accent } else if on_way { pal.text } else { pal.faint };
                icons::draw(&p, Rect::from_center_size(Pos2::new(rect.max.x - 13.0, rect.center().y), egui::vec2(12.0, 12.0)), Icon::Right, chev);
            }
            for (r, (icon, _, act)) in act_resps.iter().zip(&acts) {
                let tint = match act {
                    RowAct::Look => pal.accent,
                    RowAct::Edit => pal.star,
                    RowAct::Download => pal.good,
                };
                let ink = if r.hovered() {
                    p.rect_filled(r.rect.shrink(1.0), CornerRadius::same(7), tint.gamma_multiply(if pal.dark { 0.22 } else { 0.16 }));
                    tint
                } else {
                    pal.subtle
                };
                icons::draw(&p, Rect::from_center_size(r.rect.center(), egui::vec2(16.0, 16.0)), *icon, ink);
            }
        }

        // What a click does. In an earlier column the folder on the way can't be dragged and has no menu
        // (moving, renaming or deleting it would take away the folder being shown); the others are dragged
        // on their own, without changing what is selected in the last column.
        let on_way = next == Some(e.path.as_path());
        if resp.drag_started_by(egui::PointerButton::Primary) {
            if last {
                self.start_drag(e);
            } else if !on_way && self.dialog.is_none() {
                self.drag = Some(crate::app::Drag { paths: vec![e.path.clone()], label: e.name.clone(), is_dir: e.is_dir });
            }
        }
        if e.is_dir {
            self.drop_spot(ui, rect, DropAt::Folder(e.path.clone()));
        }
        let settling = self.settling(&e.path);
        if resp.double_clicked() && !e.is_dir && !settling {
            self.actions.push(Action::Open(e.clone()));
        } else if resp.clicked() && !settling {
            let m = ui.input(|i| i.modifiers);
            if last && (m.command || m.shift) {
                // Ctrl/Cmd and Shift choose several, folders too, without going into them.
                self.click(&e.path, m);
            } else if e.is_dir {
                self.go(Place::Files(e.path.clone()));
                self.columns.went = Some((Instant::now(), e.path.clone()));
            } else if last {
                self.click(&e.path, m);
            } else {
                // A file of an earlier column: its folder is shown, with the file selected.
                self.go(Place::Files(dir.to_path_buf()));
                self.click(&e.path, egui::Modifiers::NONE);
                self.columns.went = Some((Instant::now(), e.path.clone()));
            }
        }
        if last && resp.secondary_clicked() {
            self.context_select(&e.path);
        }
        if !on_way {
            resp.context_menu(|ui| self.item_menu(ui, e));
        }
        for (r, (_, tip, act)) in act_resps.into_iter().zip(acts) {
            if r.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tip).clicked() {
                match act {
                    RowAct::Look => {
                        if !self.look_in_editor(e) {
                            self.actions.push(Action::Open(e.clone()));
                        }
                    }
                    RowAct::Edit if self.editor_for(e).is_some() => self.open_in_editor(e),
                    RowAct::Edit => self.open_text_editor(e),
                    RowAct::Download => self.actions.push(Action::SaveCopy(vec![e.path.clone()])),
                }
            }
        }
    }

    /// Is a click on `path` now the second half of a double click whose first went somewhere else?
    fn settling(&self, path: &Path) -> bool {
        self.columns.went.as_ref().is_some_and(|(at, went)| at.elapsed() < SETTLE && went != path)
    }

    /// The arrows to the side, in columns: Right goes into the selected folder, Left back to the folder
    /// this one is in (with this one selected). True when one of them was pressed.
    pub fn columns_keys(&mut self, ctx: &egui::Context) -> bool {
        let (left, right) = ctx.input(|i| (i.key_pressed(egui::Key::ArrowLeft), i.key_pressed(egui::Key::ArrowRight)));
        if !left && !right {
            return false;
        }
        if right {
            if let Some(e) = self.single().filter(|e| e.is_dir).cloned() {
                self.go(Place::Files(e.path));
            }
        } else if let (Place::Files(here), Some(up)) = (self.place.clone(), self.parent_place()) {
            self.go(up);
            self.click(&here, egui::Modifiers::NONE);
        }
        true
    }
}

/// The fill of the folder a column leads to: a quiet grey of the theme's own, apart from the pointer's
/// and the selection's colours.
fn way_fill(pal: &Pal) -> Color32 {
    theme::mix(pal.hover, pal.text, if pal.dark { 0.07 } else { 0.06 })
}

/// An error from the server, short enough for a column.
fn short_error(e: &str) -> String {
    let first = e.lines().next().unwrap_or("").trim();
    if first.is_empty() {
        "This folder couldn't be read.".into()
    } else if first.chars().count() > 160 {
        format!("{}…", first.chars().take(160).collect::<String>())
    } else {
        first.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(path: &str, is_dir: bool) -> Entry {
        let name = Path::new(path).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        Entry { kind: crate::model::kind_of(&name, is_dir), name, is_dir, size: 0, modified: 0, path: PathBuf::from(path) }
    }

    #[test]
    fn the_way_down_runs_from_the_top_to_the_folder() {
        let top = Path::new("/");
        let way: Vec<String> = way_down(top, Path::new("/Projects/Website")).iter().map(|p| p.to_string_lossy().to_string()).collect();
        assert_eq!(way, ["/", "/Projects", "/Projects/Website"]);
        assert_eq!(way_down(top, top), vec![PathBuf::from("/")]);
        // A folder that isn't inside the top (never asked for) gives just the top.
        assert_eq!(way_down(Path::new("/Projects"), Path::new("/Photos")), vec![PathBuf::from("/Projects")]);
    }

    #[test]
    fn listings_are_asked_again_after_the_page_reads_again() {
        let mut s = ColumnsState::default();
        let dir = Path::new("/Projects");
        assert!(s.wants(dir), "never read");
        s.heard("home", false, dir, &[entry("/Projects/Website", true)]);
        assert!(!s.wants(dir), "just read");
        s.stale();
        assert!(s.wants(dir), "old after reading again");
        // While asked, it isn't asked twice; the old listing stays meanwhile.
        s.lists.get_mut(dir).unwrap().asking = true;
        assert!(!s.wants(dir));
        assert!(s.lists[dir].raw.is_some());
    }

    #[test]
    fn listings_of_another_place_or_with_hidden_files_are_forgotten() {
        let mut s = ColumnsState::default();
        s.heard("home", false, Path::new("/"), &[entry("/a.txt", false)]);
        s.fit("home", false);
        assert_eq!(s.lists.len(), 1);
        s.fit("home", true);
        assert!(s.lists.is_empty(), "hidden files shown now");
        s.heard("home", true, Path::new("/"), &[]);
        s.fit("section-1", true);
        assert!(s.lists.is_empty(), "another place");
    }

    #[test]
    fn many_listings_keep_only_the_way_down() {
        let mut s = ColumnsState::default();
        for i in 0..=KEEP {
            s.heard("home", false, &PathBuf::from(format!("/f{i}")), &[]);
        }
        let way = vec![PathBuf::from("/"), PathBuf::from("/f3")];
        s.prune(&way);
        assert_eq!(s.lists.len(), 1);
        assert!(s.lists.contains_key(Path::new("/f3")));
    }

    #[test]
    fn columns_share_a_small_window() {
        assert_eq!(column_width(1000.0, 3), COLUMN_WIDTH);
        // A little short of room: a little narrower, so all three fit.
        assert_eq!(column_width(708.0, 3), 236.0);
        // Far too many: the usual width, and the strip scrolls.
        assert_eq!(column_width(708.0, 6), COLUMN_WIDTH);
        // About 420 points wide, less the page's margins: two columns side by side.
        assert_eq!(column_width(384.0, 3), 192.0);
        assert_eq!(column_width(300.0, 3), 300.0);
        // Pulled: the person's width while two fit at it, else the small-window rule.
        assert_eq!(column_width_pulled(1000.0, 3, 0.0), COLUMN_WIDTH, "not pulled: as before");
        assert_eq!(column_width_pulled(1000.0, 3, 380.0), 380.0);
        assert_eq!(column_width_pulled(1000.0, 8, 180.0), 180.0, "no squeezing to fit: the strip scrolls");
        assert_eq!(column_width_pulled(700.0, 3, 380.0), 350.0, "two share the room");
        assert_eq!(column_width_pulled(300.0, 3, 380.0), 300.0, "one takes it all");
        assert_eq!(column_width_pulled(2000.0, 3, 9000.0), fileflop_shared::columns::COLUMNS_MOST, "clamped");
        assert_eq!(column_width_pulled(2000.0, 3, 10.0), fileflop_shared::columns::COLUMNS_LEAST);
    }

    #[test]
    fn errors_are_short_enough_for_a_column() {
        assert_eq!(short_error("That isn't there any more."), "That isn't there any more.");
        assert_eq!(short_error("  \n"), "This folder couldn't be read.");
        assert_eq!(short_error("First line.\nSecond line."), "First line.");
        let long = short_error(&"word ".repeat(100));
        assert!(long.ends_with('…') && long.chars().count() == 161);
    }

    #[test]
    fn a_row_out_of_sight_is_scrolled_to() {
        let pitch = ROW + ROW_GAP;
        assert_eq!(reveal(2, 0.0, 300.0), None);
        let below = reveal(20, 0.0, 300.0).unwrap();
        assert!(below + 300.0 >= 20.0 * pitch + ROW && below <= 20.0 * pitch);
        assert_eq!(reveal(1, 200.0, 300.0), Some(pitch - ROW_GAP));
    }
}
