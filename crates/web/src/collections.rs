//! Collections on the page: the block in the side list, an open collection (its things from anywhere, each
//! with where it is), the dialog that adds to one, the collections of one thing in the details panel, and
//! sharing a collection with people and groups to look at (the dialog; someone else's collection, marked
//! with whose it is, its folders walked into, and "Remove from my list"). The server keeps them and finds
//! every thing again in its own place (`crates/server/src/collections.rs`, `collection_share.rs`).

use crate::app::{Action, Dialog, DropAt, FileflopApp, Place, GROUP_MARK};
use crate::icons::Icon;
use crate::lang::{t, tf, tnf};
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
    /// Whom one of the person's own collections is shared with: sign-in names, or `GROUP_MARK` and a group's id.
    Share { id: String, name: String, chosen: BTreeSet<String> },
}

/// Whom a collection is shared with, in a few words: "riley", "riley and Designers", "riley and 2 more".
pub fn names(grants: &[CollectionGrant]) -> String {
    match grants {
        [] => String::new(),
        [one] => one.name.clone(),
        [one, two] => tf("{one} and {two}", &[("one", &one.name), ("two", &two.name)]),
        [one, rest @ ..] => tf("{one} and {n} more", &[("one", &one.name), ("n", &rest.len())]),
    }
}

fn key_of(g: &CollectionGrant) -> String {
    if g.group.is_empty() {
        g.person.clone()
    } else {
        format!("{GROUP_MARK}{}", g.group)
    }
}

impl FileflopApp {
    /// The collection being shown (its id; in one of its folders too).
    pub fn shown_collection(&self) -> Option<&str> {
        self.shown_key().map(|k| split_key(k).0)
    }

    /// What of a collection is shown: its id, and the folder of it inside when one is open (`split_key`).
    fn shown_key(&self) -> Option<&str> {
        match &self.place {
            Place::Collection(key) => Some(key.as_str()),
            _ => None,
        }
    }

    /// The collection shown is someone else's, shared with this person to look at.
    pub fn lent_shown(&self) -> bool {
        let Some(id) = self.shown_collection() else { return false };
        self.collections.list.iter().find(|c| c.id == id).map(|c| c.lent()).unwrap_or(false) || self.collections.shown.as_ref().is_some_and(|s| s.id == id && !s.from.is_empty())
    }

    /// The last answer about what is shown, when it is about that.
    fn shown_now(&self) -> Option<&CollectionShown> {
        let key = self.shown_key()?;
        self.collections.shown.as_ref().filter(|s| format!("{}{}", s.id, s.inside) == key)
    }

    /// The folders of the collection on the way to the one shown: (name, what to show for it).
    pub fn collection_trail(&self) -> Vec<(String, String)> {
        let Some(s) = self.shown_now() else { return Vec::new() };
        let steps: Vec<&str> = s.inside.split('/').filter(|p| !p.is_empty()).collect();
        s.trail.iter().enumerate().take(steps.len()).map(|(i, name)| (name.clone(), format!("{}/{}", s.id, steps[..=i].join("/")))).collect()
    }

    /// The line under the collection's name: what it is, and with whom it is shared or from whom.
    pub fn collection_line(&self) -> String {
        let id = self.shown_collection().unwrap_or_default();
        match self.collections.list.iter().find(|c| c.id == id) {
            Some(c) if c.lent() => tf("Shared by {name} to look at", &[("name", &c.from)]),
            Some(c) if !c.shared_with.is_empty() => tf("A collection, shared with {names}", &[("names", &names(&c.shared_with))]),
            _ => t("A collection: its files stay where they are").into(),
        }
    }

    /// What an empty collection says (or an empty folder of one).
    pub fn collection_empty(&self) -> (&'static str, &'static str) {
        if self.shown_key().is_some_and(|k| !split_key(k).1.is_empty()) {
            (t("This folder is empty"), "")
        } else if self.lent_shown() {
            (t("Nothing in this collection yet"), t("What is put in it shows up here."))
        } else {
            (t("Nothing in this collection yet"), t("Drag things onto it in the sidebar, or right-click them."))
        }
    }

    /// The name of the collection being shown, as far as the page knows.
    pub fn collection_name(&self) -> String {
        let id = self.shown_collection().unwrap_or_default();
        self.collections.list.iter().find(|c| c.id == id).map(|c| c.name.clone()).or_else(|| self.collections.shown.as_ref().filter(|s| s.id == id).map(|s| s.name.clone())).unwrap_or_else(|| t("Collection").into())
    }

    /// A thing of the collection being shown, by its path in the list.
    pub fn collection_item(&self, path: &Path) -> Option<&CollectionItem> {
        self.shown_now()?.items.iter().find(|i| i.entry.path == path)
    }

    /// What the list shows for the collection being shown (from the last answer).
    pub fn collection_entries(&self, key: &str) -> Vec<Entry> {
        self.collections.shown.as_ref().filter(|s| format!("{}{}", s.id, s.inside) == key).map(|s| s.items.iter().map(|i| i.entry.clone()).collect()).unwrap_or_default()
    }

    /// Things of the list as the server names them: in a collection, where each one really is (none in a
    /// collection someone shared: where they are isn't told).
    pub fn things_of(&self, paths: &[PathBuf]) -> Vec<Thing> {
        if self.shown_collection().is_some() {
            return paths.iter().filter_map(|p| self.collection_item(p)).filter(|i| !i.root.is_empty()).map(|i| Thing { root: i.root.clone(), path: i.path.clone() }).collect();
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

    /// Asks for what the collection being shown holds now (`key`: its id, and the folder of it shown).
    pub fn collection_load(&mut self, key: &str) {
        let key = key.to_string();
        let (id, inside) = split_key(&key);
        self.get(net::url("/api/collection", &[("id", id), ("path", inside)]), move |app, r: Result<CollectionShown, String>| {
            if app.shown_key() != Some(key.as_str()) {
                return;
            }
            match r {
                Ok(s) => {
                    // Something gone was taken out on the way: the count in the side list follows.
                    if let Some(c) = app.collections.list.iter_mut().find(|c| c.id == s.id && s.inside.is_empty() && !c.lent()) {
                        c.count = s.items.len();
                    }
                    app.collections.shown = Some(s);
                    // (What is selected and still there stays selected.)
                    app.refresh_items();
                }
                Err(e) => {
                    let e = app.address_place_failed(e);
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
                    match app.shown_key().map(str::to_string) {
                        Some(key) if !app.collections.list.iter().any(|c| c.id == split_key(&key).0) => app.go(Place::Files(app.home.clone())),
                        Some(key) => app.collection_load(&key),
                        None if open_made => app.go(Place::Collection(done.id.clone())),
                        None => {}
                    }
                    // A removed collection (or one left) isn't on the way back or forward any more.
                    if !app.collections.list.iter().any(|c| c.id == done.id) {
                        app.forget_collection(&done.id);
                    }
                }
                Err(e) => app.oops(e),
            }
        });
    }

    /// Opens the folder a thing of a collection is in (or the folder itself), in its own place.
    pub fn go_where(&mut self, root: &str, path: &str) {
        let Some(i) = self.roots.iter().position(|r| r.id == root) else {
            return self.oops(t("That place isn't one of yours any more."));
        };
        self.show_root(i);
        let dir = PathBuf::from(path);
        if dir != self.home {
            self.go(Place::Files(dir));
        }
    }

    /// A collection that is gone leaves the way back and forward, its folders too.
    fn forget_collection(&mut self, id: &str) {
        self.forget_place(&Place::Collection(id.to_string()));
    }

    /// Takes a collection someone shared out of this person's list.
    pub fn collection_leave(&mut self, id: &str) {
        self.collection_op(CollectionOp::Leave { id: id.to_string() }, false);
    }

    /// What the page does with an action on things of the collection being shown; false: not about one.
    pub fn collection_action(&mut self, action: &Action) -> bool {
        let Some(id) = self.shown_collection().map(str::to_string) else { return false };
        if self.lent_shown() {
            return match action {
                // Its folders are walked into here: where they are kept isn't told.
                Action::Open(e) if e.is_dir => {
                    self.go(Place::Collection(format!("{id}{}", e.path.to_string_lossy())));
                    true
                }
                Action::TakeOut(_) | Action::AskCollect(_) | Action::AskRename(_) | Action::AskDelete(_) | Action::AskDeleteForGood(_) | Action::AskTarget(..) | Action::AskZip(_) | Action::Unzip(_) | Action::Duplicate(_) | Action::Star(_) | Action::AskShare(_) | Action::AskShareWith(_) | Action::SendTo(..) => {
                    self.oops(crate::lang::look(LOOK_ONLY));
                    true
                }
                _ => false,
            };
        }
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
            Action::AskRename(_) | Action::AskDelete(_) | Action::AskDeleteForGood(_) | Action::AskTarget(..) | Action::AskZip(_) | Action::Unzip(_) | Action::Duplicate(_) | Action::Star(_) | Action::AskShare(_) | Action::QuickShare(_) | Action::AskShareWith(_) | Action::SendTo(..) => {
                self.oops(t("Open its folder to change it: right-click it and choose \"Go to its folder\"."));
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
    /// computer; not onto the collection they come from; neither from nor onto one someone shared.)
    pub fn may_drop_into(&self, id: &str) -> bool {
        let lent = self.collections.list.iter().any(|c| c.id == id && c.lent());
        self.drag.is_some() && self.shown_collection() != Some(id) && !matches!(self.place, Place::Trash | Place::Shared) && !lent && !self.lent_shown()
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
    /// to make a new one. A collection someone shared is marked with whose it is.
    pub fn collections_side(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        // (In the order the person put them: places.rs.)
        let list = self.collections.list.clone();
        let rows: Vec<Row> = list
            .iter()
            .map(|c| {
                let (icon, note, tip) = if c.lent() {
                    (Icon::People, Some(c.from.clone()), Some(tf("Shared by {name} to look at", &[("name", &c.from)])))
                } else if !c.shared_with.is_empty() {
                    (Icon::Stack, Some(c.count.to_string()), Some(tf("Shared with {names}", &[("names", &names(&c.shared_with))])))
                } else {
                    (Icon::Stack, Some(c.count.to_string()), None)
                };
                Row { id: c.id.clone(), icon, label: c.name.clone(), note, tip, active: self.shown_collection() == Some(c.id.as_str()) }
            })
            .collect();
        for (k, row) in self.order_rows(ui, Group::Collections, &rows) {
            let c = &list[k];
            if row.clicked() {
                self.actions.push(Action::Go(Place::Collection(c.id.clone())));
            }
            self.drop_spot(ui, row.rect, DropAt::Collection(c.id.clone()));
            row.context_menu(|ui| {
                ui.set_width(230.0);
                ui.spacing_mut().item_spacing.y = 1.0;
                if c.lent() {
                    if menu_row(ui, Icon::Minus, t("Remove from my list"), &pal, false) {
                        self.collection_leave(&c.id);
                    }
                } else {
                    if menu_row(ui, Icon::Pencil, t("Rename…"), &pal, false) {
                        self.dialog = Some(Dialog::Collection(Ask::Rename { id: c.id.clone(), name: c.name.clone(), error: None }));
                    }
                    if self.may().share && menu_row(ui, Icon::People, t("Share with people…"), &pal, false) {
                        self.ask_share_collection(c);
                    }
                    if menu_row(ui, Icon::Trash, t("Remove…"), &pal, true) {
                        self.dialog = Some(Dialog::Collection(Ask::Remove { id: c.id.clone(), name: c.name.clone() }));
                    }
                }
                if rows.len() > 1 {
                    menu_line(ui, &pal);
                    self.order_menu(ui, Group::Collections, &rows, k);
                }
            });
        }
        if nav_row(ui, Icon::Plus, t("New collection…"), None, false, &pal).clicked() {
            self.dialog = Some(Dialog::Collection(Ask::New { name: String::new(), error: None }));
        }
    }

    /// Opens the dialog that shares one of the person's own collections, with those who have it ticked.
    fn ask_share_collection(&mut self, c: &CollectionView) {
        if self.people.is_none() || self.share_groups.is_none() {
            self.load_people();
        }
        self.dialog = Some(self.collection_share_dialog(c));
    }

    /// The share dialog of one of the person's own collections, with those who have it ticked.
    pub fn collection_share_dialog(&self, c: &CollectionView) -> Dialog {
        let chosen = c.shared_with.iter().map(key_of).collect();
        Dialog::Collection(Ask::Share { id: c.id.clone(), name: c.name.clone(), chosen })
    }

    /// The rows of the menu of the collection being shown (on the last part of the path).
    pub fn collection_menu(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let Some(id) = self.shown_collection().map(str::to_string) else { return };
        let name = self.collection_name();
        if self.lent_shown() {
            if menu_row(ui, Icon::Minus, t("Remove from my list"), &pal, false) {
                self.collection_leave(&id);
            }
            menu_line(ui, &pal);
            return;
        }
        if menu_row(ui, Icon::Pencil, t("Rename this collection…"), &pal, false) {
            self.dialog = Some(Dialog::Collection(Ask::Rename { id: id.clone(), name: name.clone(), error: None }));
        }
        if self.may().share {
            if let Some(c) = self.collections.list.iter().find(|c| c.id == id).cloned() {
                if menu_row(ui, Icon::People, t("Share with people…"), &pal, false) {
                    self.ask_share_collection(&c);
                }
            }
        }
        if menu_row(ui, Icon::Trash, t("Remove this collection…"), &pal, true) {
            self.dialog = Some(Dialog::Collection(Ask::Remove { id, name }));
        }
        menu_line(ui, &pal);
    }

    /// The menu of a thing of a collection someone shared: looking, opening its folder, downloading.
    pub fn lent_item_menu(&mut self, ui: &mut Ui, e: &Entry, paths: Vec<PathBuf>) {
        let pal = self.pal;
        if paths.len() == 1 {
            if e.is_dir {
                if menu_row(ui, Icon::Folder, t("Open"), &pal, false) {
                    self.actions.push(Action::Open(e.clone()));
                }
            } else {
                if menu_row(ui, Icon::Eye, t("Look at it"), &pal, false) {
                    self.actions.push(Action::Preview(e.clone()));
                }
                if menu_row(ui, Icon::Open, t("Open in a new tab"), &pal, false) {
                    self.actions.push(Action::OpenOutside(e.path.clone()));
                }
            }
        }
        if self.may().download {
            if paths.len() == 1 {
                menu_line(ui, &pal);
            }
            if menu_row(ui, Icon::Download, t("Download"), &pal, false) {
                self.actions.push(Action::SaveCopy(paths.clone()));
            }
            if menu_row(ui, Icon::Lock, t("Download encrypted…"), &pal, false) {
                self.actions.push(Action::SaveEncrypted(paths));
            }
        }
    }

    /// "Collections" in the details panel: which hold this thing, and a button to add it to one.
    pub fn collections_detail(&mut self, ui: &mut Ui, e: &Entry) {
        let pal = self.pal;
        let Some(thing) = self.things_of(std::slice::from_ref(&e.path)).pop() else { return };
        caption(ui, t("Collections"), &pal);
        ui.add_space(2.0);
        let words = match self.collections_holding(thing) {
            None => "…".to_string(),
            Some(names) if names.is_empty() => t("In none yet").to_string(),
            Some(names) => names.join(", "),
        };
        ui.add(egui::Label::new(RichText::new(words).font(font(12.5)).color(pal.text)).wrap());
        ui.add_space(4.0);
        if soft_button(ui, t("Add to collection…"), Some(Icon::Stack), &pal, false).clicked() {
            self.actions.push(Action::AskCollect(vec![e.path.clone()]));
        }
    }

    /// The details panel for a thing of the collection being shown: what it is and where. Stars, tags, notes
    /// and comments are those of its own place: they are seen and changed there.
    pub fn collection_details(&mut self, ui: &mut Ui, e: &Entry) {
        let pal = self.pal;
        let Some(item) = self.collection_item(&e.path).cloned() else { return };
        let lent = self.lent_shown();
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
                if !lent && soft_button(ui, t("Go to its folder"), Some(Icon::Folder), &pal, false).clicked() {
                    self.go_where(&item.root, &parent);
                }
                if lent && e.is_dir && soft_button(ui, t("Open"), Some(Icon::Folder), &pal, false).clicked() {
                    self.actions.push(Action::Open(e.clone()));
                }
                if self.may_tab(e) && icon_button(ui, Icon::Open, t("Open in a new tab"), &pal, false, true).clicked() {
                    self.actions.push(Action::OpenOutside(e.path.clone()));
                }
            });
            ui.add_space(10.0);
            if e.is_dir {
                self.size_line(ui, &e.path, 80.0);
            }
            let mut facts: Vec<(String, String)> = Vec::new();
            if !e.is_dir {
                facts.push((t("Size").into(), crate::model::human_size(e.size)));
            }
            // (In a collection someone shared: when, not who; the server doesn't say who.)
            facts.extend(self.who_and_when(e).into_iter().filter(|(label, _)| !lent || ![t("Created by"), t("Changed by"), "Created by", "Changed by"].contains(&label.as_str())));
            if !lent {
                facts.extend(self.open_line(e));
                facts.push((t("Where").into(), item.place.clone()));
            }
            for (label, value) in facts {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    let (cell, _) = ui.allocate_exact_size(egui::vec2(80.0, 18.0), egui::Sense::hover());
                    ui.painter().text(cell.left_center(), egui::Align2::LEFT_CENTER, label, font(12.5), pal.faint);
                    ui.add(egui::Label::new(RichText::new(value).font(font(12.5)).color(pal.text)).wrap());
                });
            }
            ui.add_space(12.0);
            if lent {
                let from = self.collections.shown.as_ref().map(|s| s.from.clone()).unwrap_or_default();
                ui.add(egui::Label::new(RichText::new(tf("Shared by {name} to look at. Nothing here can be changed.", &[("name", &from)])).font(font(12.0)).color(pal.subtle)).wrap());
                return;
            }
            self.collections_detail(ui, e);
            ui.add_space(8.0);
            if item.thing.is_empty() {
                return;
            }
            if soft_button(ui, t("Take out of this collection"), Some(Icon::Minus), &pal, false).clicked() {
                self.actions.push(Action::TakeOut(vec![e.path.clone()]));
            }
            ui.add_space(6.0);
            ui.add(egui::Label::new(RichText::new(t("Stars, tags, notes and comments are kept where it is: open its folder to see them.")).font(font(12.0)).color(pal.subtle)).wrap());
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
                out.1 = soft_button(ui, t("Cancel"), None, &pal, false).clicked();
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
                title(ui, t("New collection"));
                body(ui, t("A collection gathers files and folders from anywhere you can see. They stay where they are."));
                name_box(ui, name, t("Name"), true);
                show_error(ui, error);
                let (ok, cancel) = buttons(ui, t("Make"), false);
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
                title(ui, t("Rename the collection"));
                name_box(ui, name, t("Name"), true);
                show_error(ui, error);
                let (ok, cancel) = buttons(ui, t("Rename"), false);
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
                title(ui, t("Remove this collection?"));
                let shared = self.collections.list.iter().any(|c| c.id == *id && !c.shared_with.is_empty());
                if shared {
                    body(ui, &tf("\"{name}\" leaves your sidebar, and the sidebars of those you shared it with. The files in it stay where they are.", &[("name", &name)]));
                } else {
                    body(ui, &tf("\"{name}\" leaves your sidebar. The files in it stay where they are.", &[("name", &name)]));
                }
                let (ok, cancel) = buttons(ui, t("Remove"), true);
                if ok {
                    self.collection_op(CollectionOp::Remove { id: id.clone() }, false);
                    return false;
                }
                !cancel
            }
            Ask::Share { id, name, chosen } => {
                title(ui, t("Share this collection"));
                body(ui, &tf("Those you tick find \"{name}\" in their sidebar. They can look at it and download it, but change nothing. What you take out, or can no longer see, is gone for them too.", &[("name", &name)]));
                ui.add_space(4.0);
                match (self.people.clone(), self.share_groups.clone()) {
                    (None, _) | (_, None) => {
                        ui.spinner();
                    }
                    (Some(people), Some(groups)) if people.is_empty() && groups.is_empty() => {
                        body(ui, t("There is nobody else here yet. An admin can add people in the control panel."));
                    }
                    (Some(people), Some(groups)) => {
                        // Groups first, then people: (key, shown, grey words).
                        let mut rows: Vec<(String, String, String)> = groups.iter().map(|g| (format!("{GROUP_MARK}{}", g.id), g.name.clone(), t("group").to_string())).collect();
                        rows.extend(people.iter().map(|p| {
                            let shown = p.shown_name().to_string();
                            let extra = if !shown.eq_ignore_ascii_case(&p.name) { p.name.clone() } else { String::new() };
                            (p.name.clone(), shown, extra)
                        }));
                        Frame::new().fill(pal.card).stroke(Stroke::new(1.0, pal.border)).corner_radius(CornerRadius::same(10)).inner_margin(Margin::same(6)).show(ui, |ui| {
                            ui.spacing_mut().item_spacing.y = 1.0;
                            ScrollArea::vertical().max_height(240.0).auto_shrink([false, true]).show_rows(ui, 30.0, rows.len(), |ui, range| {
                                for (key, shown, extra) in &rows[range] {
                                    let on = chosen.contains(key);
                                    if tick_row(ui, shown, extra, on, &pal) && !chosen.remove(key) {
                                        chosen.insert(key.clone());
                                    }
                                }
                            });
                        });
                    }
                }
                ui.add_space(4.0);
                ui.label(RichText::new(t("Untick someone to stop sharing it with them.")).font(font(12.5)).color(pal.subtle));
                let (ok, cancel) = buttons(ui, t("Save"), false);
                if ok {
                    let grants = chosen
                        .iter()
                        .map(|key| match key.strip_prefix(GROUP_MARK) {
                            Some(group) => CollectionGrant { group: group.to_string(), ..Default::default() },
                            None => CollectionGrant { person: key.clone(), ..Default::default() },
                        })
                        .collect();
                    self.collection_op(CollectionOp::Share { id: id.clone(), grants }, false);
                    return false;
                }
                !cancel
            }
            Ask::Add { things, chosen, name, error } => {
                title(ui, t("Add to collection"));
                let what = crate::app::count_words(things.len());
                // (Only the person's own: one someone shared can't be changed.)
                let list: Vec<CollectionView> = self.collections.list.iter().filter(|c| !c.lent()).cloned().collect();
                if list.is_empty() {
                    body(ui, &tf("{what}. You have no collections yet: name one, and they go in it. The files stay where they are.", &[("what", &what)]));
                } else {
                    body(ui, &tnf(things.len(), "{what}. Tick the collections to put it in, or name a new one. The files stay where they are.", "{what}. Tick the collections to put them in, or name a new one. The files stay where they are.", &[("what", &what)]));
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
                ui.label(RichText::new(if list.is_empty() { t("Name") } else { t("Or a new collection") }).font(font(12.5)).color(pal.faint));
                name_box(ui, name, t("Name of a new collection"), list.is_empty());
                show_error(ui, error);
                let (ok, cancel) = buttons(ui, t("Add"), false);
                if ok || enter {
                    let new = (!name.trim().is_empty()).then(|| clean_name(name));
                    match new {
                        Some(Err(e)) => *error = Some(e),
                        None if chosen.is_empty() => *error = Some(t("Tick a collection, or name a new one.").into()),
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
