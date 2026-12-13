//! Collections on the page: the block in the side list, an open collection (its things from anywhere, each
//! with where it is), the dialog that adds to one, and the collections of one thing in the details panel.
//! The server keeps them and finds every thing again in its own place (`crates/server/src/collections.rs`).

use crate::app::{Action, Dialog, DropAt, FileflopApp, Place};
use crate::icons::Icon;
use crate::model::Entry;
use crate::net;
use crate::places::{Group, Row};
use crate::theme::{display, font};
use crate::widgets::*;
use eframe::egui::{self, CornerRadius, Frame, Margin, RichText, ScrollArea, Stroke, Ui};
use fileflop_shared::collections::*;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

#[derive(Default)]
pub struct CollectionsState {
    /// The person's collections, for the side list.
    pub list: Vec<CollectionView>,
    /// The collection being shown, as the server last answered.
    pub shown: Option<CollectionShown>,
    /// Which collections hold the thing in the details panel: the thing, and their names (None: on the way).
    of: Option<(Thing, Option<Vec<String>>)>,
}

/// The collection dialogs.
pub enum Ask {
    /// A new, empty collection.
    New { name: String, error: Option<String> },
    /// Things to add: tick collections, or name a new one.
    Add { things: Vec<Thing>, chosen: BTreeSet<String>, name: String, error: Option<String> },
    Rename { id: String, name: String, error: Option<String> },
    Remove { id: String, name: String },
}

impl FileflopApp {
    /// The collection being shown.
    pub fn shown_collection(&self) -> Option<&str> {
        match &self.place {
            Place::Collection(id) => Some(id.as_str()),
            _ => None,
        }
    }

    /// The name of the collection being shown, as far as the page knows.
    pub fn collection_name(&self) -> String {
        let id = self.shown_collection().unwrap_or_default();
        self.collections.list.iter().find(|c| c.id == id).map(|c| c.name.clone()).or_else(|| self.collections.shown.as_ref().filter(|s| s.id == id).map(|s| s.name.clone())).unwrap_or_else(|| "Collection".into())
    }

    /// A thing of the collection being shown, by its path in the list.
    pub fn collection_item(&self, path: &Path) -> Option<&CollectionItem> {
        let id = self.shown_collection()?;
        self.collections.shown.as_ref().filter(|s| s.id == id)?.items.iter().find(|i| i.entry.path == path)
    }

    /// What the list shows for the collection being shown (from the last answer).
    pub fn collection_entries(&self, id: &str) -> Vec<Entry> {
        self.collections.shown.as_ref().filter(|s| s.id == id).map(|s| s.items.iter().map(|i| i.entry.clone()).collect()).unwrap_or_default()
    }

    /// Things of the list as the server names them: in a collection, where each one really is.
    pub fn things_of(&self, paths: &[PathBuf]) -> Vec<Thing> {
        if self.shown_collection().is_some() {
            return paths.iter().filter_map(|p| self.collection_item(p)).map(|i| Thing { root: i.root.clone(), path: i.path.clone() }).collect();
        }
        // (On the Starred page, a row of another place is named by its own place.)
        let root = self.place_root_id();
        paths.iter().map(|p| self.elsewhere(p).map(|i| Thing { root: i.root.clone(), path: i.path.clone() }).unwrap_or_else(|| Thing { root: root.clone(), path: p.to_string_lossy().to_string() })).collect()
    }

    /// Asks for the person's collections (for the side list).
    pub fn collections_load(&mut self) {
        self.get("/api/collections".into(), |app, r: Result<Vec<CollectionView>, String>| {
            if let Ok(list) = r {
                app.collections.list = list;
            }
        });
    }

    /// Asks for what the collection being shown holds now.
    pub fn collection_load(&mut self, id: &str) {
        let id = id.to_string();
        self.get(net::url("/api/collection", &[("id", &id)]), move |app, r: Result<CollectionShown, String>| {
            if app.shown_collection() != Some(id.as_str()) {
                return;
            }
            match r {
                Ok(s) => {
                    // Something gone was taken out on the way: the count in the side list follows.
                    if let Some(c) = app.collections.list.iter_mut().find(|c| c.id == s.id) {
                        c.count = s.items.len();
                    }
                    app.collections.shown = Some(s);
                    let keep = app.selection.clone();
                    app.refresh_items();
                    app.selection = keep.into_iter().filter(|p| app.items.iter().any(|e| &e.path == p)).collect();
                }
                Err(e) => {
                    app.oops(e);
                    app.collections_load();
                    app.go(Place::Files(app.home.clone()));
                }
            }
        });
    }

    fn collection_op(&mut self, op: CollectionOp, open_made: bool) {
        self.busy += 1;
        self.post("/api/collection", &op, move |app, r: Result<CollectionDone, String>| {
            app.busy = app.busy.saturating_sub(1);
            match r {
                Ok(done) => {
                    app.collections.list = done.list;
                    app.collections.of = None;
                    app.toast(done.text);
                    // (Several may be sent at once, from one dialog: the list is read again after each.)
                    app.collections_load();
                    match app.shown_collection().map(str::to_string) {
                        Some(id) if !app.collections.list.iter().any(|c| c.id == id) => app.go(Place::Files(app.home.clone())),
                        Some(id) => app.collection_load(&id),
                        None if open_made => app.go(Place::Collection(done.id.clone())),
                        None => {}
                    }
                    // A removed collection isn't on the way back or forward any more.
                    if !app.collections.list.iter().any(|c| c.id == done.id) {
                        app.forget_place(&Place::Collection(done.id));
                    }
                }
                Err(e) => app.oops(e),
            }
        });
    }

    /// Opens the folder a thing of a collection is in (or the folder itself), in its own place.
    pub fn go_where(&mut self, root: &str, path: &str) {
        let Some(i) = self.roots.iter().position(|r| r.id == root) else {
            return self.oops("That place isn't one of yours any more.");
        };
        self.show_root(i);
        let dir = PathBuf::from(path);
        if dir != self.home {
            self.go(Place::Files(dir));
        }
    }

    /// What the page does with an action on things of the collection being shown; false: not about one.
    pub fn collection_action(&mut self, action: &Action) -> bool {
        let Some(id) = self.shown_collection().map(str::to_string) else { return false };
        match action {
            Action::Open(e) if e.is_dir => {
                if let Some(i) = self.collection_item(&e.path).cloned() {
                    self.go_where(&i.root, &i.path);
                }
                true
            }
            Action::TakeOut(paths) => {
                let things: Vec<String> = paths.iter().filter_map(|p| self.collection_item(p)).map(|i| i.thing.clone()).collect();
                if !things.is_empty() {
                    self.collection_op(CollectionOp::TakeOut { id, things }, false);
                }
                true
            }
            // Changing files is done where they are (the server would refuse it here anyway).
            Action::AskRename(_) | Action::AskDelete(_) | Action::AskDeleteForGood(_) | Action::AskTarget(..) | Action::AskZip(_) | Action::Unzip(_) | Action::Duplicate(_) | Action::Star(_) | Action::AskShare(_) | Action::AskShareWith(_) | Action::SendTo(..) => {
                self.oops("Open its folder to change it: right-click it and choose \"Go to its folder\".");
                true
            }
            _ => false,
        }
    }

    /// Opens the dialog that adds things to a collection.
    pub fn ask_collect(&mut self, paths: &[PathBuf]) {
        let things = self.things_of(paths);
        if things.is_empty() {
            return;
        }
        self.dialog = Some(Dialog::Collection(Ask::Add { things, chosen: BTreeSet::new(), name: String::new(), error: None }));
    }

    /// Things dropped onto a collection in the side list.
    pub fn drop_into_collection(&mut self, id: String, paths: &[PathBuf]) {
        let things = self.things_of(paths);
        if !things.is_empty() {
            self.collection_op(CollectionOp::Add { id, things }, false);
        }
    }

    /// May what is dragged be dropped onto this collection? (Only things of the page, not files from the
    /// computer; not onto the collection they come from.)
    pub fn may_drop_into(&self, id: &str) -> bool {
        self.drag.is_some() && self.shown_collection() != Some(id) && !matches!(self.place, Place::Trash | Place::Shared)
    }

    /// The names of the collections that hold this thing (None while the server is asked).
    fn collections_holding(&mut self, thing: Thing) -> Option<Vec<String>> {
        if self.collections.of.as_ref().map(|(t, _)| *t != thing).unwrap_or(true) {
            self.collections.of = Some((thing.clone(), None));
            let url = net::url("/api/collections", &[("root", &thing.root), ("path", &thing.path)]);
            self.get(url, move |app, r: Result<Vec<CollectionView>, String>| {
                if let Some((t, names)) = &mut app.collections.of {
                    if *t == thing {
                        *names = Some(r.map(|l| l.into_iter().filter(|c| c.has).map(|c| c.name).collect()).unwrap_or_default());
                    }
                }
            });
        }
        self.collections.of.as_ref().and_then(|(_, n)| n.clone())
    }

    // ───────────────────────── drawing ─────────────────────────

    /// The block in the side list: each collection with its count (things can be dropped on it), and a row
    /// to make a new one.
    pub fn collections_side(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        ui.add_space(14.0);
        ui.horizontal(|ui| {
            ui.add_space(10.0);
            caption(ui, "Collections", &pal);
        });
        ui.add_space(2.0);
        // (In the order the person put them: places.rs.)
        let list = self.collections.list.clone();
        let rows: Vec<Row> = list.iter().map(|c| Row { id: c.id.clone(), icon: Icon::Stack, label: c.name.clone(), note: Some(c.count.to_string()), tip: None, active: self.shown_collection() == Some(c.id.as_str()) }).collect();
        for (k, row) in self.order_rows(ui, Group::Collections, &rows) {
            let c = &list[k];
            if row.clicked() {
                self.actions.push(Action::Go(Place::Collection(c.id.clone())));
            }
            self.drop_spot(ui, row.rect, DropAt::Collection(c.id.clone()));
            row.context_menu(|ui| {
                ui.set_width(230.0);
                ui.spacing_mut().item_spacing.y = 1.0;
                if menu_row(ui, Icon::Pencil, "Rename…", &pal, false) {
                    self.dialog = Some(Dialog::Collection(Ask::Rename { id: c.id.clone(), name: c.name.clone(), error: None }));
                }
                if menu_row(ui, Icon::Trash, "Remove…", &pal, true) {
                    self.dialog = Some(Dialog::Collection(Ask::Remove { id: c.id.clone(), name: c.name.clone() }));
                }
                if rows.len() > 1 {
                    menu_line(ui, &pal);
                    self.order_menu(ui, &rows, k);
                }
            });
        }
        if nav_row(ui, Icon::Plus, "New collection…", None, false, &pal).clicked() {
            self.dialog = Some(Dialog::Collection(Ask::New { name: String::new(), error: None }));
        }
    }

    /// The rows of the menu of the collection being shown (on the last part of the path).
    pub fn collection_menu(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let Some(id) = self.shown_collection().map(str::to_string) else { return };
        let name = self.collection_name();
        if menu_row(ui, Icon::Pencil, "Rename this collection…", &pal, false) {
            self.dialog = Some(Dialog::Collection(Ask::Rename { id: id.clone(), name: name.clone(), error: None }));
        }
        if menu_row(ui, Icon::Trash, "Remove this collection…", &pal, true) {
            self.dialog = Some(Dialog::Collection(Ask::Remove { id, name }));
        }
        menu_line(ui, &pal);
    }

    /// "Collections" in the details panel: which hold this thing, and a button to add it to one.
    pub fn collections_detail(&mut self, ui: &mut Ui, e: &Entry) {
        let pal = self.pal;
        let Some(thing) = self.things_of(std::slice::from_ref(&e.path)).pop() else { return };
        caption(ui, "Collections", &pal);
        ui.add_space(2.0);
        let words = match self.collections_holding(thing) {
            None => "…".to_string(),
            Some(names) if names.is_empty() => "In none yet".to_string(),
            Some(names) => names.join(", "),
        };
        ui.add(egui::Label::new(RichText::new(words).font(font(12.5)).color(pal.text)).wrap());
        ui.add_space(4.0);
        if soft_button(ui, "Add to collection…", Some(Icon::Stack), &pal, false).clicked() {
            self.actions.push(Action::AskCollect(vec![e.path.clone()]));
        }
    }

    /// The details panel for a thing of the collection being shown: what it is and where. Stars, tags, notes
    /// and comments are those of its own place: they are seen and changed there.
    pub fn collection_details(&mut self, ui: &mut Ui, e: &Entry) {
        let pal = self.pal;
        let Some(item) = self.collection_item(&e.path).cloned() else { return };
        ScrollArea::vertical().id_salt("details").auto_shrink([false, false]).show(ui, |ui| {
            let w = ui.available_width();
            let (well, resp) = ui.allocate_exact_size(egui::vec2(w, 176.0), egui::Sense::click());
            let fill = if pal.dark { egui::Color32::from_rgb(17, 19, 26) } else { egui::Color32::from_rgb(241, 243, 249) };
            ui.painter().rect_filled(well, CornerRadius::same(10), fill);
            match self.thumbs.get(e) {
                Some(tex) => crate::views::paint_texture(ui, &tex, well.shrink(6.0), false, 6),
                None => {
                    let art = egui::Rect::from_center_size(well.center(), egui::vec2(92.0, 92.0));
                    if e.is_dir {
                        crate::theme::folder_art(ui.painter(), art, &pal);
                    } else {
                        crate::theme::file_art(ui.painter(), art, e.kind, &crate::model::ext_of(&e.name), &pal);
                    }
                }
            }
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                self.actions.push(Action::Open(e.clone()));
            }
            ui.add_space(8.0);
            ui.add(egui::Label::new(RichText::new(&e.name).font(font(16.0)).color(pal.text)).wrap());
            ui.label(RichText::new(e.kind.label(&e.name)).font(font(12.5)).color(pal.subtle));
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let parent = Path::new(&item.path).parent().map(|p| p.to_string_lossy().to_string()).unwrap_or_else(|| "/".into());
                if soft_button(ui, "Go to its folder", Some(Icon::Folder), &pal, false).clicked() {
                    self.go_where(&item.root, &parent);
                }
                if !e.is_dir && icon_button(ui, Icon::Open, "Open in a new tab", &pal, false, true).clicked() {
                    self.actions.push(Action::OpenOutside(e.path.clone()));
                }
            });
            ui.add_space(10.0);
            if e.is_dir {
                self.size_line(ui, &e.path, 80.0);
            }
            let mut facts: Vec<(&str, String)> = Vec::new();
            if !e.is_dir {
                facts.push(("Size", crate::model::human_size(e.size)));
            }
            facts.push(("Changed", crate::model::full_time(e.modified)));
            facts.push(("Where", item.place.clone()));
            for (label, value) in facts {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    let (cell, _) = ui.allocate_exact_size(egui::vec2(80.0, 18.0), egui::Sense::hover());
                    ui.painter().text(cell.left_center(), egui::Align2::LEFT_CENTER, label, font(12.5), pal.faint);
                    ui.add(egui::Label::new(RichText::new(value).font(font(12.5)).color(pal.text)).wrap());
                });
            }
            ui.add_space(12.0);
            self.collections_detail(ui, e);
            ui.add_space(8.0);
            if soft_button(ui, "Take out of this collection", Some(Icon::Minus), &pal, false).clicked() {
                self.actions.push(Action::TakeOut(vec![e.path.clone()]));
            }
            ui.add_space(6.0);
            ui.add(egui::Label::new(RichText::new("Stars, tags, notes and comments are kept where it is: open its folder to see them.").font(font(12.0)).color(pal.subtle)).wrap());
        });
    }

    /// One of the collection dialogs; returns whether it stays open.
    pub fn collection_dialog(&mut self, ui: &mut Ui, ask: &mut Ask, fresh: bool, enter: bool) -> bool {
        let pal = self.pal;
        let title = |ui: &mut Ui, text: &str| {
            ui.label(RichText::new(text).font(display(18.0)).color(pal.text));
            ui.add_space(2.0);
        };
        let body = |ui: &mut Ui, text: &str| {
            ui.add(egui::Label::new(RichText::new(text).font(font(13.5)).color(pal.subtle)).wrap());
        };
        let name_box = |ui: &mut Ui, name: &mut String, hint: &str, focus: bool| {
            let r = ui.add(egui::TextEdit::singleline(name).hint_text(RichText::new(hint).color(pal.faint)).desired_width(f32::INFINITY).font(font(14.5)).margin(Margin::symmetric(10, 8)).char_limit(MOST_NAME_CHARS));
            if fresh && focus {
                r.request_focus();
            }
        };
        let buttons = |ui: &mut Ui, main: &str, danger: bool| -> (bool, bool) {
            let mut out = (false, false);
            ui.add_space(12.0);
            button_row(ui, |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                out.0 = if danger { soft_button(ui, main, None, &pal, true).clicked() } else { primary_button(ui, main, None, None).clicked() };
                out.1 = soft_button(ui, "Cancel", None, &pal, false).clicked();
            });
            out
        };
        let show_error = |ui: &mut Ui, error: &Option<String>| {
            if let Some(e) = error {
                ui.label(RichText::new(e).font(font(12.5)).color(pal.danger));
            }
        };
        match ask {
            Ask::New { name, error } => {
                title(ui, "New collection");
                body(ui, "A collection gathers files and folders from anywhere you can see. They stay where they are.");
                name_box(ui, name, "Name", true);
                show_error(ui, error);
                let (ok, cancel) = buttons(ui, "Make", false);
                if ok || enter {
                    match clean_name(name) {
                        Ok(n) => {
                            self.collection_op(CollectionOp::Make { name: n, things: Vec::new() }, true);
                            return false;
                        }
                        Err(e) => *error = Some(e),
                    }
                }
                !cancel
            }
            Ask::Rename { id, name, error } => {
                title(ui, "Rename the collection");
                name_box(ui, name, "Name", true);
                show_error(ui, error);
                let (ok, cancel) = buttons(ui, "Rename", false);
                if ok || enter {
                    match clean_name(name) {
                        Ok(n) => {
                            self.collection_op(CollectionOp::Rename { id: id.clone(), name: n }, false);
                            return false;
                        }
                        Err(e) => *error = Some(e),
                    }
                }
                !cancel
            }
            Ask::Remove { id, name } => {
                title(ui, "Remove this collection?");
                body(ui, &format!("\"{name}\" leaves your sidebar. The files in it stay where they are."));
                let (ok, cancel) = buttons(ui, "Remove", true);
                if ok {
                    self.collection_op(CollectionOp::Remove { id: id.clone() }, false);
                    return false;
                }
                !cancel
            }
            Ask::Add { things, chosen, name, error } => {
                title(ui, "Add to collection");
                let what = crate::app::count_words(things.len());
                let list = self.collections.list.clone();
                if list.is_empty() {
                    body(ui, &format!("{what}. You have no collections yet: name one, and they go in it. The files stay where they are."));
                } else {
                    body(ui, &format!("{what}. Tick the collections to put {} in, or name a new one. The files stay where they are.", if things.len() == 1 { "it" } else { "them" }));
                    ui.add_space(4.0);
                    Frame::new().fill(pal.card).stroke(Stroke::new(1.0, pal.border)).corner_radius(CornerRadius::same(10)).inner_margin(Margin::same(6)).show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 1.0;
                        ScrollArea::vertical().max_height(220.0).auto_shrink([false, true]).show_rows(ui, 30.0, list.len(), |ui, range| {
                            for c in &list[range] {
                                let on = chosen.contains(&c.id);
                                if tick_row(ui, &c.name, &c.count.to_string(), on, &pal) && !chosen.remove(&c.id) {
                                    chosen.insert(c.id.clone());
                                }
                            }
                        });
                    });
                }
                ui.add_space(4.0);
                ui.label(RichText::new(if list.is_empty() { "Name" } else { "Or a new collection" }).font(font(12.5)).color(pal.faint));
                name_box(ui, name, "Name of a new collection", list.is_empty());
                show_error(ui, error);
                let (ok, cancel) = buttons(ui, "Add", false);
                if ok || enter {
                    let new = (!name.trim().is_empty()).then(|| clean_name(name));
                    match new {
                        Some(Err(e)) => *error = Some(e),
                        None if chosen.is_empty() => *error = Some("Tick a collection, or name a new one.".into()),
                        new => {
                            for id in chosen.iter() {
                                self.collection_op(CollectionOp::Add { id: id.clone(), things: things.clone() }, false);
                            }
                            if let Some(Ok(n)) = new {
                                self.collection_op(CollectionOp::Make { name: n, things: things.clone() }, false);
                            }
                            return false;
                        }
                    }
                }
                !cancel
            }
        }
    }
}
