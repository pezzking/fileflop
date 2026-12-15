//! The side list's places, in the order the person put them (`Prefs::side_order`, `fileflop_shared::order`),
//! and the page of someone who has no place at all.
//!
//! Four groups can be put in order, each on its own: the places (My files, shared sections, mounts, external
//! storage), the folders shared with the person, the fixed rows (Photos … Trash), and the collections. The
//! folders under "Folders" are the shown place's own folders, as they are on disk, and stay by name.
//!
//! A row is moved by dragging it up or down in its group (a line shows where it goes; Escape lets go of it),
//! or with "Move up" and "Move down" in its menu (right click, or a long press on a touch screen, where a
//! drag scrolls the list instead). Only the order is changed here: `self.roots` stays as the server sent it,
//! so every index into it (`self.root`, `OpenRoot`, `DropAt::Root`) holds.

use crate::app::{Action, DropAt, FileflopApp, Place};
use crate::icons::Icon;
use crate::theme::font;
use crate::widgets::*;
use eframe::egui::{self, Pos2, Rect, Response, RichText, Sense, Stroke, Ui};
use fileflop_shared::api::RootKind;
use fileflop_shared::order;

/// The groups of the side list whose rows can be put in order.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Group {
    Places,
    SharedWithMe,
    Views,
    Collections,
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
        self.calm_page(ui, Icon::People, "Nothing has been shared with you yet", "Here, people work in places an administrator shares with them. Ask an administrator for one.");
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
            self.meta = Default::default();
            self.remote = None;
            self.viewer = None;
            self.place = Place::Files(self.home.clone());
        }
    }

    /// The rows of one group as the person put them: positions into `rows`.
    pub fn in_order(&self, rows: &[Row]) -> Vec<usize> {
        let ids: Vec<&str> = rows.iter().map(|r| r.id.as_str()).collect();
        order::arranged(&ids, &self.settings.side_order)
    }

    /// Draws a group's rows in the person's order, each answering clicks and drags; returns, for each row
    /// as drawn, its position in `rows` and its answer (for clicks, drops and its menu, by the caller).
    pub fn order_rows(&mut self, ui: &mut Ui, group: Group, rows: &[Row]) -> Vec<(usize, Response)> {
        let pal = self.pal;
        if ui.ctx().input(|i| i.any_touches()) {
            self.side.touched = true;
        }
        let sense = if self.side.touched || rows.len() < 2 { Sense::click() } else { Sense::click_and_drag() };
        let shown = self.in_order(rows);
        let mut out = Vec::new();
        for (at, &i) in shown.iter().enumerate() {
            let r = &rows[i];
            let mut resp = nav_row_sensed(ui, sense, r.icon, &r.label, r.note.clone(), r.active, &pal);
            if let Some(tip) = &r.tip {
                resp = resp.on_hover_text(tip);
            }
            // (Not while files are being dragged: then the row is where they go.)
            if resp.drag_started() && self.drag.is_none() {
                self.side.moving = Some((group, at));
            }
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
        let p = ui.painter();
        p.rect_stroke(rects[from].shrink(1.0), egui::CornerRadius::same(9), Stroke::new(1.0, self.pal.border), egui::StrokeKind::Inside);
        if !still {
            let y = if to == 0 { rects[0].top() - 1.0 } else if to == rects.len() { rects[to - 1].bottom() + 1.0 } else { (rects[to - 1].bottom() + rects[to].top()) / 2.0 };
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
                self.put_in_order(&ids, from, to);
            }
        }
    }

    /// Moves the row at `from` (of a group's rows as shown, `ids`) before the one at `to`, and keeps it.
    fn put_in_order(&mut self, ids: &[String], from: usize, to: usize) {
        if let Some(next) = order::moved(ids, from, to) {
            self.settings.side_order = order::with_group(&self.settings.side_order, &next);
            self.save_settings();
        }
    }

    /// The rows of a row's menu that move it: up, down, and the whole group back to its usual order.
    pub fn order_menu(&mut self, ui: &mut Ui, rows: &[Row], i: usize) {
        let pal = self.pal;
        let shown = self.in_order(rows);
        let ids: Vec<String> = shown.iter().map(|k| rows[*k].id.clone()).collect();
        let Some(at) = shown.iter().position(|k| *k == i) else { return };
        if at > 0 && menu_row(ui, Icon::Up, "Move up", &pal, false) {
            self.put_in_order(&ids, at, at - 1);
            self.side.keep_open = true;
        }
        if at + 1 < ids.len() && menu_row(ui, Icon::Down, "Move down", &pal, false) {
            self.put_in_order(&ids, at, at + 2);
            self.side.keep_open = true;
        }
        let all: Vec<String> = rows.iter().map(|r| r.id.clone()).collect();
        let usual = shown.iter().enumerate().all(|(n, k)| n == *k);
        if !usual && menu_row(ui, Icon::Restore, "Put back in the usual order", &pal, false) {
            self.settings.side_order = order::without_group(&self.settings.side_order, &all);
            self.save_settings();
            self.side.keep_open = true;
        }
    }

    /// The places of the side list: the person's own files, shared sections, mounts, external storage.
    pub fn side_places(&mut self, ui: &mut Ui, at_home: bool) {
        let roots = self.roots.clone();
        let remotes = self.remotes.clone();
        let mut rows: Vec<Row> = Vec::new();
        // What each row is: a place (its index in `self.roots`) or external storage (by its id).
        let mut what: Vec<Result<usize, String>> = Vec::new();
        for (i, root) in roots.iter().enumerate().filter(|(_, r)| r.kind != RootKind::Shared) {
            let icon = match root.kind {
                RootKind::Home => Icon::Home,
                RootKind::Section => Icon::People,
                _ => Icon::Server,
            };
            rows.push(Row { id: root.id.clone(), icon, label: root.name.clone(), note: (!root.writable).then(|| "view only".to_string()), tip: None, active: i == self.root && at_home });
            what.push(Ok(i));
        }
        for m in &remotes {
            let active = self.place == Place::Remote && self.remote.as_ref().is_some_and(|r| r.mount.id == m.id);
            rows.push(Row { id: m.id.clone(), icon: Icon::Server, label: m.name.clone(), note: Some(m.kind.tag().to_string()), tip: None, active });
            what.push(Err(m.id.clone()));
        }
        for (k, resp) in self.order_rows(ui, Group::Places, &rows) {
            match &what[k] {
                Ok(i) => {
                    let i = *i;
                    if resp.clicked() {
                        self.actions.push(Action::OpenRoot(i));
                    }
                    // Onto the place being shown: to its top. Onto another place: a copy to its top.
                    self.drop_spot(ui, resp.rect, if i == self.root { DropAt::Folder(self.home.clone()) } else { DropAt::Root(i) });
                }
                Err(id) => {
                    if resp.clicked() {
                        self.actions.push(Action::OpenRemote(id.clone()));
                    }
                }
            }
            if rows.len() > 1 {
                resp.context_menu(|ui| {
                    ui.set_width(230.0);
                    ui.spacing_mut().item_spacing.y = 1.0;
                    self.order_menu(ui, &rows, k);
                });
            }
        }
    }

    /// The folders other people shared with the person, with whose each one is.
    pub fn side_shared_with_me(&mut self, ui: &mut Ui, at_home: bool) {
        let roots = self.roots.clone();
        let mut rows: Vec<Row> = Vec::new();
        let mut index: Vec<usize> = Vec::new();
        for (i, root) in roots.iter().enumerate().filter(|(_, r)| r.kind == RootKind::Shared) {
            let tip = if root.writable { format!("{}'s folder: you can view and edit", root.owner) } else { format!("{}'s folder: you can view", root.owner) };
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
                    self.order_menu(ui, &rows, k);
                });
            }
        }
    }

    /// Photos, Recent, Starred, Shared by me and Trash (of the place being shown).
    pub fn side_views(&mut self, ui: &mut Ui) {
        let count = |n: usize| Some(n).filter(|n| *n > 0).map(|n| n.to_string());
        let all = [
            (order::PHOTOS, Icon::Picture, "Photos", Place::Photos, None),
            (order::RECENT, Icon::Clock, "Recent", Place::Recent, None),
            (order::STARRED, Icon::Star, "Starred", Place::Starred, count(self.starred_count())),
            (order::SHARED, Icon::Link, "Shared by me", Place::Shared, count(self.meta.links.len() + self.my_shares.len())),
            (order::TRASH, Icon::Trash, "Trash", Place::Trash, count(self.meta.trash.len())),
        ];
        // (In someone else's folder the trash is theirs: it isn't shown here.)
        let in_shared = self.in_shared();
        let all: Vec<_> = all.into_iter().filter(|r| !(in_shared && r.3 == Place::Trash)).collect();
        let rows: Vec<Row> = all.iter().map(|(id, icon, label, place, n)| Row { id: id.to_string(), icon: *icon, label: label.to_string(), note: n.clone(), tip: None, active: self.place == *place }).collect();
        for (k, resp) in self.order_rows(ui, Group::Views, &rows) {
            let place = all[k].3.clone();
            if place == Place::Trash {
                self.drop_spot(ui, resp.rect, DropAt::Trash);
            }
            if resp.clicked() {
                self.actions.push(Action::Go(place));
            }
            resp.context_menu(|ui| {
                ui.set_width(230.0);
                ui.spacing_mut().item_spacing.y = 1.0;
                self.order_menu(ui, &rows, k);
            });
        }
    }

    /// "Put the side list back in its usual order", for My settings: shown when something was moved.
    pub fn order_reset_line(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        if self.settings.side_order.is_empty() {
            return;
        }
        ui.add_space(8.0);
        // (A wrapped row of its own height: a layout that takes all the room left a wide gap above and below.)
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            ui.label(RichText::new("You put the side list in your own order.").font(font(13.0)).color(pal.subtle));
            if soft_button(ui, "Put back in the usual order", Some(Icon::Restore), &pal, false).clicked() {
                self.settings.side_order.clear();
                self.save_settings();
                self.toast("The side list is in its usual order");
            }
        });
    }
}
