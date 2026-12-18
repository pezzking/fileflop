//! The side list's places, in the order the person put them (`Prefs::side_order`, `fileflop_shared::order`),
//! and the page of someone who has no place at all.
//!
//! The places (My files, shared sections, mounts, external storage) and the fixed rows (Photos … Trash) are one
//! list to put in order. So are, each on its own, the folders shared with the person, the collections, and the parts
//! under the list by their headings (Shared with me, Collections, Folders). The folders under "Folders" are the shown
//! place's own folders, as they are on disk, and stay by name. Under "Starred" is what is starred, folded or not.
//!
//! A row is moved by dragging it up or down in its group (a line shows where it goes; Escape lets go of it),
//! or with "Move up" and "Move down" in its menu (right click, or a long press on a touch screen, where a
//! drag scrolls the list instead). Only the order is changed here: `self.roots` stays as the server sent it,
//! so every index into it (`self.root`, `OpenRoot`, `DropAt::Root`) holds.

use crate::app::{Action, DropAt, FileflopApp, Place};
use crate::icons::Icon;
use crate::lang::{t, tf};
use crate::theme::font;
use crate::widgets::*;
use eframe::egui::{self, Pos2, Rect, Response, RichText, Sense, Stroke, Ui};
use fileflop_shared::api::RootKind;
use fileflop_shared::order;

/// The groups of the side list whose rows can be put in order.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Group {
    /// The places and the fixed rows.
    Main,
    SharedWithMe,
    Collections,
    /// The parts under the list, by their headings.
    Parts,
}

/// What the side list keeps between frames.
#[derive(Default)]
pub struct Side {
    /// A row being dragged to another place in its group: the group, and where the row is now.
    moving: Option<(Group, usize)>,
    /// The page was touched: rows don't take drags then (a drag scrolls the list), their menu moves them.
    touched: bool,
    /// A row was just moved from its menu: in a small window the side list stays open for the next step.
    pub keep_open: bool,
}

/// One row of a group: what it is and does.
#[derive(Clone)]
pub struct Row {
    pub id: String,
    pub icon: Icon,
    pub label: String,
    pub note: Option<String>,
    pub tip: Option<String>,
    pub active: bool,
}

impl FileflopApp {
    /// The person has no place at all to work in (no own files, no section, no mount, nothing shared).
    pub fn no_places(&self) -> bool {
        self.roots.is_empty()
    }

    /// The files would be shown now, but there is no place to show them from.
    pub fn nothing_to_browse(&self) -> bool {
        self.no_places() && matches!(self.place, Place::Files(_) | Place::Photos | Place::Recent | Place::Starred | Place::Search | Place::Collection(_))
    }

    /// The person's own files are kept on storage that can't be reached now (their place in the side list
    /// is shown): what to tell them. None: they can be reached, or something else is shown.
    pub fn home_away(&self) -> Option<String> {
        if !matches!(self.place, Place::Files(_)) || self.collections.shown.is_some() {
            return None;
        }
        self.roots.get(self.root).map(|r| r.away.clone()).filter(|a| !a.is_empty())
    }

    /// The page of someone whose own files can't be reached now: calm, and what to do.
    pub fn home_away_page(&mut self, ui: &mut Ui) {
        let words = self.home_away().unwrap_or_default();
        // "Your files aren't reachable right now. <why and what to do>"
        let (head, rest) = words.split_once(". ").map(|(h, r)| (h.to_string(), r.to_string())).unwrap_or((words.clone(), String::new()));
        self.calm_page(ui, Icon::Folder, &head, &rest);
    }

    /// The page of someone who has no place: calm, and what to do.
    pub fn no_places_page(&mut self, ui: &mut Ui) {
        self.calm_page(ui, Icon::People, t("Nothing has been shared with you yet"), t("Here, people work in places an administrator shares with them. Ask an administrator for one."));
    }

    /// A page with one picture in a circle, a heading and a few words under it.
    fn calm_page(&mut self, ui: &mut Ui, icon: Icon, head: &str, line: &str) {
        let pal = self.pal;
        self.page_reaches(0.0);
        let rect = ui.available_rect_before_wrap();
        let c = Pos2::new(rect.center().x, rect.min.y + (rect.height() * 0.34).max(110.0));
        let p = ui.painter();
        p.circle_filled(c, 46.0, pal.card);
        p.circle_stroke(c, 46.0, Stroke::new(1.0, pal.border));
        crate::icons::draw(p, Rect::from_center_size(c, egui::vec2(40.0, 40.0)), icon, pal.accent);
        let width = (rect.width() - 32.0).clamp(120.0, 420.0);
        let words = Rect::from_center_size(Pos2::new(c.x, c.y + 60.0 + 60.0), egui::vec2(width, 120.0));
        ui.scope_builder(egui::UiBuilder::new().max_rect(words).layout(egui::Layout::top_down(egui::Align::Center)), |ui| {
            ui.add(egui::Label::new(RichText::new(head).font(font(17.0)).color(pal.text)).wrap().halign(egui::Align::Center));
            ui.add_space(6.0);
            ui.add(egui::Label::new(RichText::new(line).font(font(13.5)).color(pal.subtle)).wrap().halign(egui::Align::Center));
        });
    }

    /// Where the page starts, and goes when the place shown is gone: the first folder place in the side list
    /// as the person ordered it (external storage is passed over: it is asked over the network); else a
    /// folder shared with them; else the first external storage; else nothing (the page for no places).
    pub fn show_start(&mut self) {
        self.root = usize::MAX;
        let ids: Vec<String> = self.roots.iter().filter(|r| r.kind != RootKind::Shared).map(|r| r.id.clone()).chain(self.remotes.iter().map(|m| m.id.clone())).collect();
        let refs: Vec<&str> = ids.iter().map(String::as_str).collect();
        let first = order::arranged(&refs, &self.settings.side_order).into_iter().find_map(|i| self.roots.iter().position(|r| r.id == ids[i]));
        if let Some(i) = first.or(if self.roots.is_empty() { None } else { Some(0) }) {
            self.show_root(i);
        } else if let Some(m) = self.remotes.first() {
            self.actions.push(Action::OpenRemote(m.id.clone()));
        } else {
            // Nothing at all: whatever was shown before goes.
            self.items.clear();
            self.index.clear();
            self.index_ready = true;
            self.selection.clear();
            *self.meta = Default::default();
            self.remote = None;
            self.viewer = None;
            self.place = Place::Files(self.home.clone());
        }
    }

    /// The rows of one group as the person put them: positions into `rows`.
    fn in_order(&self, group: Group, rows: &[Row]) -> Vec<usize> {
        let ids: Vec<&str> = rows.iter().map(|r| r.id.as_str()).collect();
        if group == Group::Main {
            let places = ids.iter().take_while(|id| !id.starts_with("view:")).count();
            return order::arranged_together(&ids, places, &self.settings.side_order);
        }
        order::arranged(&ids, &self.settings.side_order)
    }

    /// Draws a group's rows in the person's order, each answering clicks and drags; returns, for each row
    /// as drawn, its position in `rows` and its answer (for clicks, drops and its menu, by the caller).
    pub fn order_rows(&mut self, ui: &mut Ui, group: Group, rows: &[Row]) -> Vec<(usize, Response)> {
        self.order_rows_with(ui, group, rows, |_, _, _, _| {})
    }

    /// Whether rows answer drags: not under a finger, and not when there is nothing to change places with.
    fn order_sense(&mut self, ui: &Ui, rows: usize) -> Sense {
        if ui.ctx().input(|i| i.any_touches()) {
            self.side.touched = true;
        }
        if self.side.touched || rows < 2 {
            Sense::click()
        } else {
            Sense::click_and_drag()
        }
    }

    /// The same, with something drawn around a row: `around` is called before each row (with None) and after it
    /// (with its answer), and is given the row's position in `rows`.
    fn order_rows_with(&mut self, ui: &mut Ui, group: Group, rows: &[Row], mut around: impl FnMut(&mut Self, &mut Ui, usize, Option<&Response>)) -> Vec<(usize, Response)> {
        let pal = self.pal;
        let sense = self.order_sense(ui, rows.len());
        let shown = self.in_order(group, rows);
        let mut out = Vec::new();
        for (at, &i) in shown.iter().enumerate() {
            let r = &rows[i];
            around(self, ui, i, None);
            let mut resp = nav_row_sensed(ui, sense, r.icon, &r.label, r.note.clone(), r.active, &pal);
            if let Some(tip) = &r.tip {
                resp = resp.on_hover_text(tip);
            }
            // (Not while files are being dragged: then the row is where they go.)
            if resp.drag_started() && self.drag.is_none() {
                self.side.moving = Some((group, at));
            }
            around(self, ui, i, Some(&resp));
            out.push((i, resp));
        }
        self.order_drag(ui, group, rows, &shown, &out);
        out
    }

    /// While a row of this group is dragged: the line where it would go, and the move when let go.
    fn order_drag(&mut self, ui: &mut Ui, group: Group, rows: &[Row], shown: &[usize], drawn: &[(usize, Response)]) {
        let Some((g, from)) = self.side.moving else { return };
        if g != group || from >= drawn.len() {
            return;
        }
        let ctx = ui.ctx().clone();
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.side.moving = None;
            return;
        }
        let rects: Vec<Rect> = drawn.iter().map(|(_, r)| r.rect).collect();
        let pos = ctx.input(|i| i.pointer.interact_pos().or(i.pointer.latest_pos()));
        let to = pos.map(|p| rects.iter().filter(|r| r.center().y < p.y).count()).unwrap_or(from);
        let still = to == from || to == from + 1;
        let end = ui.cursor().top();
        let p = ui.painter();
        p.rect_stroke(rects[from].shrink(1.0), egui::CornerRadius::same(9), Stroke::new(1.0, self.pal.border), egui::StrokeKind::Inside);
        if !still {
            // (Close above the row it goes before: there may be more between two rows, such as what is starred.)
            let y = (rects.get(to).map(|r| r.top()).unwrap_or(end) - 1.0).max(ui.clip_rect().top() + 5.0);
            let x = rects[0].x_range();
            p.line_segment([Pos2::new(x.min + 12.0, y), Pos2::new(x.max - 6.0, y)], Stroke::new(2.0, self.pal.accent));
            p.circle_stroke(Pos2::new(x.min + 8.0, y), 3.5, Stroke::new(2.0, self.pal.accent));
        }
        ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
        let let_go = drawn[from].1.drag_stopped() || ctx.input(|i| !i.pointer.any_down());
        if let_go {
            self.side.moving = None;
            if !still {
                let ids: Vec<String> = shown.iter().map(|i| rows[*i].id.clone()).collect();
                self.put_in_order(group, &ids, from, to);
            }
        }
    }

    /// Moves the row at `from` (of a group's rows as shown, `ids`) before the one at `to`, and keeps it.
    fn put_in_order(&mut self, group: Group, ids: &[String], from: usize, to: usize) {
        if let Some(mut next) = order::moved(ids, from, to) {
            // (Rows that are hidden keep their places among the others.)
            let prefix = match group {
                Group::Main => "view:",
                Group::Parts => "part:",
                _ => "\0",
            };
            let hidden: Vec<String> = self.settings.side_hidden.iter().filter(|id| id.starts_with(prefix)).cloned().collect();
            next = order::keeping_hidden(&self.settings.side_order, &next, &hidden);
            if group == Group::Main {
                next.push(order::ONE_LIST.into());
            }
            self.settings.side_order = order::with_group(&self.settings.side_order, &next);
            self.save_settings();
        }
    }

    /// "Hide from the side list", in the menu of a row that can be hidden. The page of the row still works; My settings
    /// lists what is hidden.
    pub fn hide_menu_row(&mut self, ui: &mut Ui, id: &str) {
        let pal = self.pal;
        if menu_row(ui, Icon::Eye, t("Hide from the side list"), &pal, false) {
            self.side_row_set(id, false);
            self.side.keep_open = true;
        }
    }

    /// Shows or hides one row of the side list, for this person: from now on they have chosen that row.
    pub fn side_row_set(&mut self, id: &str, shown: bool) {
        if shown {
            self.settings.side_hidden.remove(id);
        } else {
            self.settings.side_hidden.insert(id.to_string());
        }
        self.save_settings();
    }

    /// Whether a row of the side list is available at all: a feature the server has switched off keeps its row away.
    pub fn side_row_possible(&self, id: &str) -> bool {
        match id {
            fileflop_shared::start::PADS => self.may().pad,
            _ => true,
        }
    }

    /// The rows of a row's menu that move it: up, down, and the whole group back to its usual order.
    pub fn order_menu(&mut self, ui: &mut Ui, group: Group, rows: &[Row], i: usize) {
        let pal = self.pal;
        let shown = self.in_order(group, rows);
        let ids: Vec<String> = shown.iter().map(|k| rows[*k].id.clone()).collect();
        let Some(at) = shown.iter().position(|k| *k == i) else { return };
        if at > 0 && menu_row(ui, Icon::Up, t("Move up"), &pal, false) {
            self.put_in_order(group, &ids, at, at - 1);
            self.side.keep_open = true;
        }
        if at + 1 < ids.len() && menu_row(ui, Icon::Down, t("Move down"), &pal, false) {
            self.put_in_order(group, &ids, at, at + 2);
            self.side.keep_open = true;
        }
        let mut all: Vec<String> = rows.iter().map(|r| r.id.clone()).collect();
        // (Hidden rows too: they are put back with the rest.)
        for (id, _) in fileflop_shared::start::SIDE_ROWS {
            if !all.iter().any(|a| a == id) {
                all.push(id.to_string());
            }
        }
        if group == Group::Main {
            all.push(order::ONE_LIST.into());
        }
        let usual = shown.iter().enumerate().all(|(n, k)| n == *k);
        if !usual && menu_row(ui, Icon::Restore, t("Put back in the usual order"), &pal, false) {
            self.settings.side_order = order::without_group(&self.settings.side_order, &all);
            self.save_settings();
            self.side.keep_open = true;
        }
    }

    /// The list of the side: the person's own files, shared sections, mounts, external storage, then Photos, Recent,
    /// Starred, Shared by me and Trash (of the place being shown), in the person's order.
    pub fn side_main(&mut self, ui: &mut Ui, at_home: bool) {
        /// What a row opens.
        #[derive(Clone)]
        enum What {
            /// A place, by its index in `self.roots`.
            Root(usize),
            Remote(String),
            View(Place),
        }
        let mut rows: Vec<Row> = Vec::new();
        let mut what: Vec<What> = Vec::new();
        for (i, root) in self.roots.iter().enumerate().filter(|(_, r)| r.kind != RootKind::Shared) {
            let icon = match root.kind {
                RootKind::Home => Icon::Home,
                RootKind::Section => Icon::People,
                _ => Icon::Server,
            };
            // (The server names a person's own place in English.)
            let label = if root.kind == RootKind::Home && root.name == "My files" { t("My files").to_string() } else { root.name.clone() };
            rows.push(Row { id: root.id.clone(), icon, label, note: (!root.writable).then(|| t("view only").to_string()), tip: None, active: i == self.root && at_home });
            what.push(What::Root(i));
        }
        for m in &self.remotes {
            let active = self.place == Place::Remote && self.remote.as_ref().is_some_and(|r| r.mount.id == m.id);
            rows.push(Row { id: m.id.clone(), icon: Icon::Server, label: m.name.clone(), note: Some(m.kind.tag().to_string()), tip: None, active });
            what.push(What::Remote(m.id.clone()));
        }
        let places = rows.len();
        // (Without any place the fixed rows have nothing to show.)
        if !self.no_places() {
            let count = |n: usize| Some(n).filter(|n| *n > 0).map(|n| n.to_string());
            let views = [
                (order::PHOTOS, Icon::Picture, t("Photos"), Place::Photos, None),
                (order::RECENT, Icon::Clock, t("Recent"), Place::Recent, None),
                (order::STARRED, Icon::Star, t("Starred"), Place::Starred, count(self.starred_count())),
                (order::SHARED, Icon::Link, t("Shared by me"), Place::Shared, count(self.meta.links.len() + self.my_shares.len())),
                (order::TRASH, Icon::Trash, t("Trash"), Place::Trash, count(self.meta.trash.len())),
            ];
            // (In someone else's folder the trash is theirs: it isn't shown here.)
            let in_shared = self.in_shared();
            let hidden = &self.settings.side_hidden;
            for (id, icon, label, place, note) in views.into_iter().filter(|v| !(in_shared && v.3 == Place::Trash) && !hidden.contains(v.0)) {
                rows.push(Row { id: id.to_string(), icon, label: label.to_string(), note, tip: None, active: self.place == place });
                what.push(What::View(place));
            }
        }
        // A line between the places and the fixed rows, as long as they aren't mixed.
        let shown = self.in_order(Group::Main, &rows);
        let line = (places > 1 && shown.iter().take(places).all(|i| *i < places)).then(|| shown.get(places).copied()).flatten();
        let pal = self.pal;
        let drawn = self.order_rows_with(ui, Group::Main, &rows, |app, ui, k, resp| match resp {
            None if line == Some(k) => {
                ui.add_space(5.0);
                let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 1.0), Sense::hover());
                ui.painter().rect_filled(r.shrink2(egui::vec2(8.0, 0.0)), 0.0, pal.border);
                ui.add_space(5.0);
            }
            Some(resp) if rows[k].id == order::STARRED => app.side_starred(ui, resp.rect),
            _ => {}
        });
        for (k, resp) in drawn {
            match &what[k] {
                What::Root(i) => {
                    let i = *i;
                    if resp.clicked() {
                        self.actions.push(Action::OpenRoot(i));
                    }
                    // Onto the place being shown: to its top. Onto another place: a copy to its top.
                    self.drop_spot(ui, resp.rect, if i == self.root { DropAt::Folder(self.home.clone()) } else { DropAt::Root(i) });
                }
                What::Remote(id) => {
                    if resp.clicked() {
                        self.actions.push(Action::OpenRemote(id.clone()));
                    }
                }
                What::View(place) => {
                    if *place == Place::Trash {
                        self.drop_spot(ui, resp.rect, DropAt::Trash);
                    }
                    if resp.clicked() {
                        self.actions.push(Action::Go(place.clone()));
                    }
                }
            }
            // (The fixed rows can be hidden, a place can't.)
            let hideable = matches!(what[k], What::View(_));
            if rows.len() > 1 || hideable {
                resp.context_menu(|ui| {
                    ui.set_width(230.0);
                    ui.spacing_mut().item_spacing.y = 1.0;
                    if rows.len() > 1 {
                        self.order_menu(ui, Group::Main, &rows, k);
                    }
                    if hideable {
                        self.hide_menu_row(ui, &rows[k].id);
                    }
                });
            }
        }
    }

    /// The parts under the list, each with its heading, in the person's order: a heading is dragged, or moved from
    /// its menu, as a row is.
    pub fn side_parts(&mut self, ui: &mut Ui, at_home: bool) {
        let row = |id: &str, label: String| Row { id: id.into(), icon: Icon::Folder, label, note: None, tip: None, active: false };
        let mut rows: Vec<Row> = Vec::new();
        let hidden = self.settings.side_hidden.clone();
        if self.roots.iter().any(|r| r.kind == RootKind::Shared) && !hidden.contains(order::PART_SHARED) {
            rows.push(row(order::PART_SHARED, t("Shared with me").into()));
        }
        // Without any place, the rest (of the place shown) has nothing to show.
        if !self.no_places() {
            if !hidden.contains(order::PART_COLLECTIONS) {
                rows.push(row(order::PART_COLLECTIONS, t("Collections").into()));
            }
            if !hidden.contains(order::PART_FOLDERS) {
                let name = self.roots.get(self.root).map(|r| if r.kind == RootKind::Home && r.name == "My files" { t("My files").to_string() } else { r.name.clone() }).unwrap_or_default();
                rows.push(row(order::PART_FOLDERS, if self.roots.len() > 1 { tf("Folders in {place}", &[("place", &name)]) } else { t("Folders").into() }));
            }
        }
        let pal = self.pal;
        let sense = self.order_sense(ui, rows.len());
        let shown = self.in_order(Group::Parts, &rows);
        let mut drawn = Vec::new();
        for (at, &k) in shown.iter().enumerate() {
            ui.add_space(12.0);
            let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 22.0), Sense::hover());
            ui.scope_builder(egui::UiBuilder::new().max_rect(rect.with_min_x(rect.min.x + 10.0)).layout(egui::Layout::left_to_right(egui::Align::Center)), |ui| list_caption(ui, &rows[k].label, &pal));
            let mut resp = ui.interact(rect, ui.scope_id().with(("side-part", &rows[k].id)), sense);
            if sense.senses_drag() {
                resp = resp.on_hover_cursor(egui::CursorIcon::Grab).on_hover_text(t("Drag to move it"));
            }
            if resp.drag_started() && self.drag.is_none() {
                self.side.moving = Some((Group::Parts, at));
            }
            resp.context_menu(|ui| {
                ui.set_width(230.0);
                ui.spacing_mut().item_spacing.y = 1.0;
                if rows.len() > 1 {
                    self.order_menu(ui, Group::Parts, &rows, k);
                }
                self.hide_menu_row(ui, &rows[k].id);
            });
            drawn.push((k, resp));
            ui.add_space(2.0);
            match rows[k].id.as_str() {
                order::PART_SHARED => self.side_shared_with_me(ui, at_home),
                order::PART_COLLECTIONS => self.collections_side(ui),
                _ => self.side_folders(ui),
            }
        }
        self.order_drag(ui, Group::Parts, &rows, &shown, &drawn);
    }

    /// The folders other people shared with the person, with whose each one is.
    pub fn side_shared_with_me(&mut self, ui: &mut Ui, at_home: bool) {
        let roots = self.roots.clone();
        let mut rows: Vec<Row> = Vec::new();
        let mut index: Vec<usize> = Vec::new();
        for (i, root) in roots.iter().enumerate().filter(|(_, r)| r.kind == RootKind::Shared) {
            let tip = if root.writable { tf("{name}'s folder: you can view and edit", &[("name", &root.owner)]) } else { tf("{name}'s folder: you can view", &[("name", &root.owner)]) };
            rows.push(Row { id: root.id.clone(), icon: Icon::Folder, label: root.name.clone(), note: Some(root.owner.clone()), tip: Some(tip), active: i == self.root && at_home });
            index.push(i);
        }
        for (k, resp) in self.order_rows(ui, Group::SharedWithMe, &rows) {
            let i = index[k];
            if resp.clicked() {
                self.actions.push(Action::OpenRoot(i));
            }
            self.drop_spot(ui, resp.rect, if i == self.root { DropAt::Folder(self.home.clone()) } else { DropAt::Root(i) });
            if rows.len() > 1 {
                resp.context_menu(|ui| {
                    ui.set_width(230.0);
                    ui.spacing_mut().item_spacing.y = 1.0;
                    self.order_menu(ui, Group::SharedWithMe, &rows, k);
                });
            }
        }
    }

    /// "Put the side list back in its usual order", for My settings: shown when something was moved.
    pub fn order_reset_line(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        ui.add_space(8.0);
        if self.settings.side_order.is_empty() {
            small(ui, t("Put the side list in your own order: drag a row, or right-click it (on a touch screen: press and hold)."), &pal);
            return;
        }
        // (A wrapped row of its own height: a layout that takes all the room left a wide gap above and below.)
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            ui.label(RichText::new(t("You put the side list in your own order.")).font(font(13.0)).color(pal.subtle));
            if soft_button(ui, t("Put back in the usual order"), Some(Icon::Restore), &pal, false).clicked() {
                self.settings.side_order.clear();
                self.save_settings();
                self.toast(t("The side list is in its usual order"));
            }
        });
    }
}
