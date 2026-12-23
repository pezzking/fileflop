//! The list's columns beside the name: which are shown in a window this wide and how wide each is (the
//! person's own widths, `fileflop_shared::columns`), which a narrow window leaves out, the line between two
//! heads that is pulled, and what the cells of the columns show. "Created", "Created by" and "Changed by" come
//! with the listing or when a column is enabled later, only while one of them is shown.

use crate::app::{FileflopApp, Place};
use crate::lang::t;
use crate::model::{self, Entry, SortKey};
use crate::net;
use crate::theme::font;
use crate::widgets::elided;
use eframe::egui::{self, CornerRadius, Painter, Pos2, Rect, Sense, Stroke, Ui};
use fileflop_shared::columns::{self as cols, About};
use fileflop_shared::meta::Prefs;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// The box at the left of every row.
pub const TICK: f32 = 30.0;
/// The name keeps at least this much: columns are left out (the last first) until it has it.
const NAME_LEAST: f32 = 220.0;
/// ...and the size only when the name would get less than this.
const NAME_LAST: f32 = 160.0;
/// The line to pull is drawn this far before a column's words.
const GAP: f32 = 5.0;
/// The type is only shown in a list wider than this.
const KIND_WINDOW: f32 = 760.0;

/// What a column shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    Size,
    Kind,
    Ending,
    Rating,
    Changed,
    Created,
    MadeBy,
    ChangedBy,
    Tags,
    /// A field of one's own (its place in the list of them).
    Field(usize),
}

impl What {
    /// What a click on its head sorts by (None: it doesn't sort).
    pub fn sort(self) -> Option<SortKey> {
        match self {
            What::Size => Some(SortKey::Size),
            What::Kind => Some(SortKey::Kind),
            What::Ending => Some(SortKey::Ending),
            What::Rating => Some(SortKey::Rating),
            What::Changed => Some(SortKey::Modified),
            What::Created => Some(SortKey::Created),
            _ => None,
        }
    }
}

/// A column as shown.
#[derive(Clone, Debug, PartialEq)]
pub struct Col {
    pub id: String,
    pub label: String,
    pub what: What,
    pub w: f32,
}

/// The columns laid out in a list `width` wide.
#[derive(Debug, PartialEq)]
pub struct Laid {
    pub cols: Vec<Col>,
    /// What the name gets (the tick box not counted).
    pub name: f32,
    /// The names of the chosen columns there is no room for now.
    pub left_out: Vec<String>,
}

/// Which columns a list `width` wide shows, and how wide: the person's choices `s`, and their fields of
/// their own (`fields`: id and name); `in_folder`: a folder is shown, not search or a collection. The name
/// takes the rest. A narrow window leaves out the fields (the
/// last first), then the newer columns, the rating and the type, while the name has less than
/// `NAME_LEAST`; then the size, while it has less than `NAME_LAST`. Changed stays.
pub fn lay_out(width: f32, s: &Prefs, fields: &[(String, String)], in_folder: bool) -> Laid {
    let w = |id: &str| cols::width_of(&s.list_widths, id);
    let mut wanted: Vec<Col> = Vec::new();
    let mut want = |on: bool, id: &str, label: &str, what: What| {
        if on {
            wanted.push(Col { id: id.to_string(), label: label.to_string(), what, w: w(id) });
        }
    };
    want(s.col_size, cols::SIZE, t("Size"), What::Size);
    want(s.col_kind, cols::KIND, t("Type"), What::Kind);
    want(s.col_ending, cols::ENDING, t("Ending"), What::Ending);
    want(s.col_rating, cols::RATING, t("Rating"), What::Rating);
    want(s.col_changed, cols::CHANGED, t("Changed"), What::Changed);
    // (Known only of the things of a folder: elsewhere these aren't shown, nor said to be left out.)
    want(s.col_created && in_folder, cols::CREATED, t("Created"), What::Created);
    want(s.col_made_by && in_folder, cols::MADE_BY, t("Created by"), What::MadeBy);
    want(s.col_changed_by && in_folder, cols::CHANGED_BY, t("Changed by"), What::ChangedBy);
    want(s.col_tags, cols::TAGS, t("Tags"), What::Tags);
    for (i, (id, name)) in fields.iter().enumerate() {
        wanted.push(Col { id: id.clone(), label: name.clone(), what: What::Field(i), w: w(id) });
    }
    let mut shown: Vec<bool> = wanted.iter().map(|c| c.what != What::Kind || width > KIND_WINDOW).collect();
    let name = |shown: &[bool]| width - TICK - wanted.iter().zip(shown).filter(|(_, on)| **on).map(|(c, _)| c.w).sum::<f32>();
    // Left out first: the fields, the last first; then these.
    let rank = |what: What| match what {
        What::Field(i) => -1000 - i as i32,
        What::Tags => 1,
        What::ChangedBy => 2,
        What::MadeBy => 3,
        What::Created => 4,
        What::Ending => 5,
        What::Rating => 6,
        What::Kind => 7,
        What::Size => 8,
        What::Changed => 9,
    };
    let mut order: Vec<usize> = (0..wanted.len()).filter(|i| !matches!(wanted[*i].what, What::Size | What::Changed)).collect();
    order.sort_by_key(|i| rank(wanted[*i].what));
    for i in order {
        if name(&shown) >= NAME_LEAST {
            break;
        }
        shown[i] = false;
    }
    if name(&shown) < NAME_LAST {
        if let Some(i) = wanted.iter().position(|c| c.what == What::Size) {
            shown[i] = false;
        }
    }
    let name = name(&shown);
    let mut cols = Vec::new();
    let mut left_out = Vec::new();
    for (c, on) in wanted.into_iter().zip(shown) {
        if on {
            cols.push(c);
        } else {
            left_out.push(c.label);
        }
    }
    Laid { cols, name, left_out }
}

/// A pull of a head's line: how wide the column becomes. It is pulled by its left edge (the name takes the
/// rest), so it grows as the pointer goes left; never past what keeps the name `NAME_LEAST`.
pub fn pulled(id: &str, start_w: f32, start_x: f32, x: f32, now_w: f32, name_now: f32) -> f32 {
    let want = start_w + (start_x - x);
    let most = now_w + (name_now - NAME_LEAST).max(0.0);
    let want = if want > now_w { want.min(most.max(now_w)) } else { want };
    cols::list_width(id, want).unwrap_or(now_w)
}

/// What the server told about the things of the folder shown, for "Created", "Created by" and "Changed by".
#[derive(Default)]
pub struct AboutState {
    /// The place (its id) and the folder it is of.
    of: Option<(String, PathBuf)>,
    by_path: HashMap<PathBuf, About>,
    /// Counts the folder's listings: when it was read again, it is asked again.
    listed: u64,
    asked: u64,
    asking: bool,
}

impl AboutState {
    /// The folder shown was read (again).
    pub fn listed(&mut self) {
        self.listed += 1;
        self.asking = false;
    }

    pub(crate) fn included(&mut self, root: String, dir: PathBuf, all: Vec<About>) {
        self.of = Some((root, dir));
        self.asking = false;
        self.asked = self.listed;
        self.by_path = all.into_iter().map(|a| (a.path.clone(), a)).collect();
    }

    /// Whether to ask now for the folder `of`: once for each of its listings, and not while one is on its way
    /// (`listing`): its arrival asks.
    fn to_ask(&mut self, of: (String, PathBuf), listing: bool) -> bool {
        if self.of.as_ref() != Some(&of) {
            self.of = Some(of);
            self.by_path.clear();
            self.asked = 0;
            self.asking = false;
        }
        if listing || self.asking || self.asked == self.listed {
            return false;
        }
        self.asking = true;
        self.asked = self.listed;
        true
    }
}

impl FileflopApp {
    /// Is what the server tells about a folder's things needed now?
    pub(crate) fn about_wanted(&self) -> bool {
        let s = &self.settings;
        (s.col_created || s.col_made_by || s.col_changed_by || s.sort_key == SortKey::Created) && matches!(self.place, Place::Files(_))
    }

    /// Asks for it, once for each listing of the folder shown.
    pub fn about_ask(&mut self) {
        if !self.about_wanted() {
            return;
        }
        let Place::Files(dir) = self.place.clone() else { return };
        let of = (self.root_id(), dir.clone());
        if !self.about.to_ask(of.clone(), self.listing) {
            return;
        }
        let hidden = if self.settings.show_hidden { "1" } else { "0" };
        let url = net::url("/api/list/about", &[("root", &of.0), ("path", &dir.to_string_lossy()), ("hidden", hidden)]);
        let listed = self.about.listed;
        self.get(url, move |app, r: Result<Vec<About>, String>| {
            if app.about.of.as_ref() != Some(&of) || app.about.listed != listed {
                return;
            }
            app.about.asking = false;
            // (Not said to the person: the cells stay empty, and the next reading asks again.)
            if let Ok(all) = r {
                app.about.by_path = all.into_iter().map(|a| (a.path.clone(), a)).collect();
                if app.settings.sort_key == SortKey::Created {
                    app.refresh_items();
                }
            }
        });
    }

    /// For measuring: every thing of the folder shown made and changed by someone, at some time.
    #[cfg(test)]
    pub(crate) fn measure_about(&mut self) {
        let Place::Files(dir) = self.place.clone() else { return };
        self.about.of = Some((self.root_id(), dir));
        self.about.asked = self.about.listed;
        self.about.by_path = self.items.iter().enumerate().map(|(i, e)| (e.path.clone(), About { path: e.path.clone(), created: 1_600_000_000 + i as u64, made_by: Some("Alice Example".into()), changed_by: Some("Riley".into()) })).collect();
    }

    /// What is known of a thing of the folder shown (None: not here, or not asked).
    fn about_of(&self, path: &Path) -> Option<&About> {
        match (&self.place, &self.about.of) {
            (Place::Files(dir), Some((_, of))) if dir == of => self.about.by_path.get(path),
            _ => None,
        }
    }

    /// When a thing was made, for sorting (0: not known).
    pub fn created_of(&self, e: &Entry) -> u64 {
        self.about_of(&e.path).map(|a| a.created).unwrap_or(0)
    }

    /// The text of a cell (None: drawn otherwise, the rating).
    fn cell_text(&self, e: &Entry, rel: &str, c: &Col, fields: &[(String, fileflop_shared::fields::Field)]) -> Option<String> {
        let about = || self.about_of(&e.path);
        Some(match c.what {
            What::Size => {
                if e.is_dir {
                    "—".into()
                } else {
                    model::human_size(e.size)
                }
            }
            What::Kind => e.kind.label(&e.name),
            What::Ending => {
                if e.is_dir {
                    String::new()
                } else {
                    model::ext_of(&e.name)
                }
            }
            What::Rating => return None,
            What::Changed => model::human_time(e.modified),
            What::Created => match about() {
                Some(a) if a.created > 0 => model::human_time(a.created),
                Some(_) => t("Not known").to_string(),
                None => String::new(),
            },
            What::MadeBy => about().and_then(|a| a.made_by.clone()).unwrap_or_default(),
            What::ChangedBy => about().and_then(|a| a.changed_by.clone()).unwrap_or_default(),
            What::Tags => self.meta.tags.get(rel).map(|t| t.join(", ")).unwrap_or_default(),
            What::Field(i) => fields.get(i).map(|(id, f)| self.column_value(rel, id, f)).unwrap_or_default(),
        })
    }

    /// The cells of one row, from `x` on.
    pub fn list_cells(&self, p: &Painter, mut x: f32, y: f32, e: &Entry, rel: &str, laid: &Laid, fields: &[(String, fileflop_shared::fields::Field)]) {
        let pal = &self.pal;
        for c in &laid.cols {
            match self.cell_text(e, rel, c, fields) {
                Some(text) if !text.is_empty() => {
                    let unknown = c.what == What::Created && self.about_of(&e.path).is_some_and(|a| a.created == 0);
                    let ink = if unknown { pal.faint } else { pal.subtle };
                    let g = elided(p, &text, font(13.0), ink, c.w - 10.0);
                    p.galley(Pos2::new(x, y - g.size().y / 2.0), g, ink);
                }
                Some(_) => {}
                None => {
                    // Five small circles, filled up to the rating (only shown; it is set in the details).
                    let n = self.rating_of(&e.path);
                    for k in 1..=5u8 {
                        let c = Pos2::new(x + 5.0 + (k - 1) as f32 * 13.0, y);
                        if k <= n {
                            p.circle_filled(c, 4.5, pal.star);
                        } else {
                            p.circle_stroke(c, 4.0, Stroke::new(1.0, pal.faint.gamma_multiply(0.7)));
                        }
                    }
                }
            }
            x += c.w;
        }
    }

    /// The lines between the heads, to pull: each one is the left edge of the column at its right. A
    /// double click puts that column back to its usual width. Saved when a pull ends, never while it goes on.
    pub fn list_head_pulls(&mut self, ui: &mut Ui, head: Rect, laid: &Laid) {
        let pal = self.pal;
        let over_head = ui.rect_contains_pointer(head);
        let mut x = head.min.x + TICK + laid.name;
        let mut save = false;
        for c in &laid.cols {
            // (In the gap before the column's words: the cells of the one before stop 10 short of it.)
            let at = x - GAP;
            let line = Rect::from_min_max(Pos2::new(at - 4.0, head.min.y), Pos2::new(at + 4.0, head.max.y));
            let id = egui::Id::unique(("list: pull", &c.id));
            let resp = ui.interact(line, id, Sense::click_and_drag()).on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
            if resp.drag_started() {
                // (From where it was pressed: the drag starts only a few points further.)
                if let Some(p) = ui.input(|i| i.pointer.press_origin()).or(resp.interact_pointer_pos()) {
                    ui.ctx().data_mut(|d| d.insert_temp(id, (c.w, p.x)));
                }
            }
            if resp.dragged() {
                if let (Some(p), Some((start_w, start_x))) = (resp.interact_pointer_pos(), ui.ctx().data(|d| d.get_temp::<(f32, f32)>(id))) {
                    let w = pulled(&c.id, start_w, start_x, p.x, c.w, laid.name);
                    self.settings.list_widths.insert(c.id.clone(), w);
                }
            }
            if resp.drag_stopped() {
                save = true;
            }
            if resp.double_clicked() {
                self.settings.list_widths.remove(&c.id);
                save = true;
            }
            let lit = resp.hovered() || resp.dragged();
            if lit {
                ui.painter().rect_filled(Rect::from_center_size(Pos2::new(at, head.center().y), egui::vec2(2.0, head.height() - 6.0)), CornerRadius::same(1), pal.accent);
            } else if over_head {
                ui.painter().vline(at - 0.5, (head.center().y - 7.0)..=(head.center().y + 7.0), Stroke::new(1.0, pal.border));
            }
            if lit && !resp.dragged() {
                resp.on_hover_text(t("Pull to make it wider or narrower. Double-click: as it was."));
            }
            x += c.w;
        }
        if save {
            self.save_settings();
        }
    }
}

/// What a pulled edge says this frame.
pub struct Pull {
    /// Where the pointer is while it is pulled.
    pub at: Option<f32>,
    /// A double click: back to the usual width (the caller saves).
    pub reset: bool,
}

impl FileflopApp {
    /// An edge to pull (the details pane's, the columns view's): a grip that lights under the pointer, as the
    /// Scratchpad's edge has (`pad_edge`). The person's choices are saved when the pull ends.
    pub fn pull_edge(&mut self, ui: &Ui, edge: Rect, id: &str, grip: bool, tip: &str) -> Pull {
        let pal = self.pal;
        let resp = ui.interact(edge, egui::Id::unique(("pull edge", id)), Sense::click_and_drag()).on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
        let lit = resp.hovered() || resp.dragged();
        if grip || lit {
            let g = Rect::from_center_size(edge.center(), egui::vec2(if grip { 4.0 } else { 2.0 }, if !grip { edge.height() } else if lit { 64.0 } else { 36.0 }));
            ui.painter().rect_filled(g, CornerRadius::same(2), if lit { pal.accent } else { pal.border });
        }
        let reset = resp.double_clicked();
        // (A double click is saved by the caller, once it has put the width back.)
        if resp.drag_stopped() {
            self.save_settings();
        }
        let at = resp.interact_pointer_pos().filter(|_| resp.dragged()).map(|p| p.x);
        if !resp.dragged() {
            resp.on_hover_text(tip);
        }
        Pull { at, reset }
    }
}

/// The name of a column's head, cut short to its width.
pub fn head_label(p: &Painter, x: f32, y: f32, label: &str, w: f32, ink: egui::Color32) -> f32 {
    let g = elided(p, label, font(12.0), ink, (w - 22.0).max(20.0));
    let tw = g.size().x;
    p.galley(Pos2::new(x, y - g.size().y / 2.0), g, ink);
    tw
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(l: &Laid) -> Vec<&str> {
        l.cols.iter().map(|c| c.label.as_str()).collect()
    }

    #[test]
    fn nothing_pulled_is_as_before() {
        let p = Prefs::default();
        // A wide list: size, type, changed at their old widths; the name takes the rest.
        let l = lay_out(1200.0, &p, &[], true);
        assert_eq!(names(&l), ["Size", "Type", "Changed"]);
        assert_eq!(l.cols.iter().map(|c| c.w).collect::<Vec<_>>(), [92.0, 150.0, 150.0]);
        assert_eq!(l.name, 1200.0 - 30.0 - 92.0 - 150.0 - 150.0);
        // Not wider than 760: no type, and it is said.
        let l = lay_out(700.0, &p, &[], true);
        assert_eq!(names(&l), ["Size", "Changed"]);
        assert_eq!(l.left_out, ["Type"]);
        // Rating: left out when the name would get less than 220.
        let r = Prefs { col_rating: true, ..Prefs::default() };
        assert_eq!(names(&lay_out(800.0, &r, &[], true)), ["Size", "Type", "Rating", "Changed"]);
        assert_eq!(names(&lay_out(700.0, &r, &[], true)), ["Size", "Rating", "Changed"]);
        assert_eq!(lay_out(500.0, &r, &[], true).left_out, ["Type", "Rating"]);
        // The size, only when the name would get less than 160.
        assert_eq!(names(&lay_out(440.0, &p, &[], true)), ["Size", "Changed"]);
        assert_eq!(names(&lay_out(430.0, &p, &[], true)), ["Changed"]);
        // Fields go first, the last first.
        let f = vec![("a/1".to_string(), "Number".to_string()), ("a/2".to_string(), "Client".to_string())];
        let l = lay_out(960.0, &r, &f, true);
        assert_eq!(names(&l), ["Size", "Type", "Rating", "Changed", "Number"]);
        assert_eq!(l.left_out, ["Client"]);
    }

    #[test]
    fn pulled_widths_are_kept_and_the_narrow_rules_still_hold() {
        let mut p = Prefs { col_created: true, col_made_by: true, col_changed_by: true, col_tags: true, col_ending: true, ..Prefs::default() };
        p.list_widths.insert("size".into(), 300.0);
        p.list_widths.insert("changed".into(), 9000.0);
        p.list_widths.insert("tags".into(), f32::NAN);
        let l = lay_out(3000.0, &p, &[], true);
        assert_eq!(names(&l), ["Size", "Type", "Ending", "Changed", "Created", "Created by", "Changed by", "Tags"]);
        let w: HashMap<&str, f32> = l.cols.iter().map(|c| (c.id.as_str(), c.w)).collect();
        assert_eq!((w["size"], w["changed"], w["tags"]), (300.0, cols::LIST_MOST, 150.0), "clamped; no number: the usual");
        // A small window: the newer ones go first, the last first, and it is said.
        let l = lay_out(640.0, &p, &[], true);
        assert_eq!(names(&l), ["Changed"]);
        assert!(l.name >= NAME_LAST || l.cols.len() == 1);
        assert_eq!(l.left_out, ["Size", "Type", "Ending", "Created", "Created by", "Changed by", "Tags"]);
        let l = lay_out(1100.0, &p, &[], true);
        assert_eq!(names(&l), ["Size", "Changed"]);
        assert_eq!(l.name, 1100.0 - 30.0 - 300.0 - 420.0);
    }

    #[test]
    fn outside_a_folder_what_only_a_folder_tells_is_left_out_quietly() {
        let p = Prefs { col_created: true, col_made_by: true, col_changed_by: true, col_tags: true, ..Prefs::default() };
        let l = lay_out(3000.0, &p, &[], false);
        assert_eq!(names(&l), ["Size", "Type", "Changed", "Tags"]);
        assert!(l.left_out.is_empty());
    }

    #[test]
    fn a_folder_is_asked_about_once_for_each_listing() {
        let mut a = AboutState::default();
        let home = ("home".to_string(), PathBuf::from("/"));
        let docs = ("home".to_string(), PathBuf::from("/Docs"));
        // The first folder: its listing is on its way, then here.
        assert!(!a.to_ask(home.clone(), true));
        a.listed();
        assert!(a.to_ask(home.clone(), false));
        assert!(!a.to_ask(home.clone(), false), "asking already");
        a.asking = false;
        assert!(!a.to_ask(home.clone(), false), "asked for this listing");
        // Another folder: nothing while its listing is on its way; when it is here, one ask.
        assert!(!a.to_ask(docs.clone(), true));
        assert!(!a.to_ask(docs.clone(), true));
        a.listed();
        assert!(a.to_ask(docs.clone(), false));
        a.asking = false;
        assert!(!a.to_ask(docs.clone(), false));
        // Read again: asked again. Columns switched on later (nothing asked yet for this folder): asked.
        a.listed();
        assert!(a.to_ask(docs.clone(), false));
        a.asking = false;
        assert!(a.to_ask(home.clone(), false), "back in the first folder with its listing kept: asked, once");
        a.listed();
        a.included(home.0.clone(), home.1.clone(), Vec::new());
        assert!(!a.to_ask(home, false), "the listing already included the columns");
    }

    #[test]
    fn a_pull_follows_the_pointer_and_keeps_the_name_its_room() {
        // Pulled 40 to the left: 40 wider.
        assert_eq!(pulled("size", 92.0, 500.0, 460.0, 92.0, 600.0), 132.0);
        // Pulled to the right: narrower, down to the least.
        assert_eq!(pulled("size", 92.0, 500.0, 520.0, 92.0, 600.0), 72.0);
        assert_eq!(pulled("size", 92.0, 500.0, 900.0, 92.0, 600.0), cols::LIST_LEAST);
        assert_eq!(pulled("rating", 100.0, 500.0, 900.0, 100.0, 600.0), cols::RATING_LEAST);
        // Never so wide that the name gets less than its least.
        assert_eq!(pulled("size", 92.0, 500.0, 0.0, 92.0, 250.0), 122.0);
        // ...nor past the most.
        assert_eq!(pulled("size", 92.0, 2000.0, 0.0, 92.0, 5000.0), cols::LIST_MOST);
    }
}
