//! The Starred page across places: what is starred in the place shown comes from its notes and its index,
//! as before; what is starred in the person's other places comes from `GET /api/starred` (the server finds
//! each one again there, `crates/server/src/starred.rs`). A row of another place is named in the list by a
//! path under `ELSEWHERE`, which no place has (`.fileflop` is never listed or found), so it never stands for
//! a file of the place shown; it is read through its own place and path (`read_at`). Its star is taken off
//! there (`Op::Unstar`); changing it otherwise is done in its folder.

use crate::app::{Action, FileflopApp, Place};
use crate::icons::Icon;
use crate::lang::{look, t, tf, tl};
use crate::model::{self, Entry};
use crate::theme::font;
use crate::widgets::*;
use eframe::egui::{self, CornerRadius, RichText, ScrollArea, Ui};
use fileflop_shared::api::{Op, OpRequest, OpResult, Starred, StarredItem};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Where the rows of other places are, in the list of the Starred page.
pub const ELSEWHERE: &str = "/.fileflop/elsewhere";

/// Said when a change is asked of a row of another place.
pub const OPEN_FIRST: &str = tl("This is in another place. Open its folder first: right-click it and choose \"Go to its folder\".");
/// Said when one download would take things of several places.
pub const ONE_PLACE: &str = tl("These are in different places: download the things of one place at a time.");

/// Starred things listed in the side list; the rest is on the page.
const SIDE_MOST: usize = 12;

#[derive(Default)]
pub struct StarredState {
    /// The server's last answer.
    got: Option<Starred>,
    /// How many times it was asked: only the answer to the last asking is taken.
    asked: u64,
    /// Every starred thing by its row path (see `ELSEWHERE`).
    rows: HashMap<PathBuf, StarredItem>,
}

fn row_path(i: &StarredItem) -> PathBuf {
    PathBuf::from(format!("{ELSEWHERE}/{}{}", i.root, i.path))
}

/// A hidden name on the way ("/.config/x"): left out unless hidden files are shown, as the index does.
fn hidden(path: &str) -> bool {
    path.split('/').any(|p| p.starts_with('.'))
}

impl FileflopApp {
    /// A row of the Starred page that is in another place than the one shown.
    pub fn elsewhere(&self, path: &Path) -> Option<&StarredItem> {
        if self.place != Place::Starred || !path.starts_with(ELSEWHERE) {
            return None;
        }
        let here = self.place_root_id();
        self.starred.rows.get(path).filter(|i| i.root != here)
    }

    /// Where a row is really read from: its own place and path for a row of another place, else the place
    /// shown (or the collection shown) and the row's path.
    pub fn read_at(&self, path: &Path) -> (String, String) {
        match self.elsewhere(path) {
            Some(i) => (i.root.clone(), i.path.clone()),
            None => (self.root_id(), path.to_string_lossy().to_string()),
        }
    }

    /// The real place and path of a row shown here from somewhere else (a thing of a collection, a star of
    /// another place).
    pub fn real_place_of(&self, path: &Path) -> Option<(String, String)> {
        if let Some(i) = self.collection_item(path) {
            return Some((i.root.clone(), i.path.clone()));
        }
        self.elsewhere(path).map(|i| (i.root.clone(), i.path.clone()))
    }

    /// The one place these rows are in, and their paths there (for one download). None: several places.
    pub fn one_place_of(&self, paths: &[PathBuf]) -> Option<(String, Vec<String>)> {
        let mut root = None;
        let mut out = Vec::new();
        for p in paths {
            let (r, at) = self.read_at(p);
            if root.get_or_insert_with(|| r.clone()) != &r {
                return None;
            }
            out.push(at);
        }
        Some((root.unwrap_or_else(|| self.root_id()), out))
    }

    /// Asks what is starred in all the person's places (for the page, and the count beside Starred).
    pub fn starred_load(&mut self) {
        if self.user.is_none() {
            return;
        }
        self.starred.asked += 1;
        let asked = self.starred.asked;
        self.get("/api/starred".into(), move |app, r: Result<Starred, String>| {
            let Ok(s) = r else { return };
            if app.starred.asked == asked && app.user.is_some() {
                app.starred_heard(s);
            }
        });
    }

    /// Forgets what was starred (signed out); an answer still on its way is not taken.
    pub fn starred_forget(&mut self) {
        self.starred.got = None;
        self.starred.rows.clear();
        self.starred.asked += 1;
        self.thumbs.elsewhere.clear();
    }

    /// The rating of a row (one of another place: as its place said).
    pub fn rating_of(&self, path: &Path) -> u8 {
        match self.elsewhere(path) {
            Some(i) => i.rating,
            None => self.meta.rating(&self.rel(path)),
        }
    }

    fn starred_heard(&mut self, s: Starred) {
        self.starred.rows = s.items.iter().map(|i| (row_path(i), i.clone())).collect();
        self.thumbs.elsewhere = self.starred.rows.iter().map(|(p, i)| (p.clone(), (i.root.clone(), i.path.clone()))).collect();
        self.starred.got = Some(s);
        if self.place == Place::Starred {
            // (What is selected and still there stays selected.)
            self.refresh_items();
        }
    }

    /// What the Starred page lists: the stars of the place shown (from its notes, so a star just put on or
    /// taken off shows at once), and those of the other places as the server last said.
    pub fn starred_entries(&self) -> Vec<Entry> {
        let mut items: Vec<Entry> = self.index.iter().filter(|e| self.meta.stars.contains(&model::rel(&self.home, &e.path))).cloned().collect();
        let here = self.place_root_id();
        if let Some(s) = &self.starred.got {
            for i in s.items.iter().filter(|i| i.root != here && (self.settings.show_hidden || !hidden(&i.path))) {
                let mut e = i.entry.clone();
                e.path = row_path(i);
                items.push(e);
            }
        }
        items
    }

    /// Where a row is, in words: "My files / Projects" (a row of another place: as the server said).
    pub fn where_words(&self, path: &Path) -> String {
        if let Some(i) = self.elsewhere(path) {
            return i.place.clone();
        }
        let r = path.parent().map(|d| model::rel(&self.home, d)).unwrap_or_default();
        if r.is_empty() {
            self.root_name()
        } else {
            format!("{} / {}", self.root_name(), r.replace('/', " / "))
        }
    }

    /// Are things of other places shown on the Starred page (so each row says where it is)?
    pub fn starred_from_elsewhere(&self) -> bool {
        let here = self.place_root_id();
        self.starred.got.as_ref().is_some_and(|s| s.items.iter().any(|i| i.root != here))
    }

    /// The count beside Starred in the side list: everything starred in every place.
    pub fn starred_count(&self) -> usize {
        match &self.starred.got {
            Some(s) => s.items.len(),
            None => self.meta.stars.len(),
        }
    }

    /// What is starred, under "Starred" in the side list (its row is at `row`): a small arrow there folds it. A folder
    /// opens; a file is looked at on the Starred page.
    pub fn side_starred(&mut self, ui: &mut Ui, row: egui::Rect) {
        let pal = self.pal;
        let show_hidden = self.settings.show_hidden;
        let items: Vec<StarredItem> = self.starred.got.iter().flat_map(|s| &s.items).filter(|i| show_hidden || !hidden(&i.path)).cloned().collect();
        if items.is_empty() {
            return;
        }
        let open = self.settings.starred_open;
        // (Right after the word, which starts 38 from the row's edge.)
        let x = row.min.x + 38.0 + text_width(ui.painter(), crate::lang::t("Starred"), font(14.0)) + 4.0;
        let spot = egui::Rect::from_min_size(egui::pos2(x, row.min.y), egui::vec2(34.0, row.height()));
        let fold = ui.interact(spot, ui.scope_id().with("starred-fold"), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(if open { crate::lang::t("Hide what is starred here") } else { crate::lang::t("Show what is starred here") });
        let mark = egui::Rect::from_center_size(egui::pos2(x + 12.0, row.center().y), egui::vec2(12.0, 12.0));
        crate::icons::draw(ui.painter(), mark, if open { Icon::Down } else { Icon::Right }, if fold.hovered() { pal.text } else { pal.faint });
        if fold.clicked() {
            self.settings.starred_open = !open;
            // (In a tiny window the list stays open: folding isn't choosing.)
            self.side.keep_open = true;
            self.save_settings();
        }
        if !open {
            return;
        }
        for i in items.iter().take(SIDE_MOST) {
            let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 28.0), egui::Sense::click());
            let p = ui.painter();
            let here = i.entry.is_dir && i.root == self.place_root_id() && matches!(&self.place, Place::Files(d) if d == Path::new(&i.path));
            if here || resp.hovered() {
                p.rect_filled(rect, CornerRadius::same(8), if here { pal.accent_soft } else { pal.hover });
            }
            let picture = egui::Rect::from_min_size(egui::pos2(rect.min.x + 38.0, rect.center().y - 7.5), egui::vec2(15.0, 15.0));
            crate::icons::draw(p, picture, if i.entry.is_dir { Icon::Folder } else { Icon::File }, if here { pal.accent } else { crate::theme::kind_color(i.entry.kind) });
            let g = elided(p, &i.entry.name, font(13.0), pal.text, rect.width() - 38.0 - 22.0 - 8.0);
            p.galley(egui::pos2(rect.min.x + 60.0, rect.center().y - g.size().y / 2.0), g, pal.text);
            // (The whole name, which may be cut here, and where it is.)
            let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(format!("{}\n{}", i.entry.name, i.place));
            if resp.clicked() {
                self.open_starred(i);
            }
            resp.context_menu(|ui| {
                ui.set_width(200.0);
                if menu_row(ui, Icon::Folder, t("Go to its folder"), &pal, false) {
                    self.go_where(&i.root, &parent_of(&i.path));
                }
            });
        }
        if items.len() > SIDE_MOST {
            let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 28.0), egui::Sense::click());
            if resp.hovered() {
                ui.painter().rect_filled(rect, CornerRadius::same(8), pal.hover);
            }
            ui.painter().text(egui::pos2(rect.min.x + 60.0, rect.center().y), egui::Align2::LEFT_CENTER, tf("All {n} starred…", &[("n", &items.len())]), font(13.0), pal.subtle);
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                self.actions.push(Action::Go(Place::Starred));
            }
        }
        ui.add_space(4.0);
    }

    /// Opens a starred thing from the side list: a folder where it is, a file on the Starred page (which shows files of
    /// every place).
    fn open_starred(&mut self, i: &StarredItem) {
        if i.entry.is_dir {
            return self.go_where(&i.root, &i.path);
        }
        self.go(Place::Starred);
        let path = if i.root == self.place_root_id() { PathBuf::from(&i.path) } else { row_path(i) };
        let e = Entry { path: path.clone(), ..i.entry.clone() };
        *self.selection = std::iter::once(path).collect();
        self.actions.push(Action::Open(e));
    }

    /// "Stars in Team can't be read right now", when some place didn't answer.
    pub fn starred_note(&self) -> Option<String> {
        let away = &self.starred.got.as_ref()?.away;
        match away.as_slice() {
            [] => None,
            [one] => Some(tf("Stars in \"{place}\" can't be read right now", &[("place", one)])),
            [rest @ .., last] => {
                let places = rest.iter().map(|n| format!("\"{n}\"")).collect::<Vec<_>>().join(", ");
                Some(tf("Stars in {places} and \"{last}\" can't be read right now", &[("places", &places), ("last", last)]))
            }
        }
    }

    /// May the star of this row of another place be taken off? (Only where the person may change things.)
    pub(crate) fn may_unstar(&self, i: &StarredItem) -> bool {
        self.roots.iter().any(|r| r.id == i.root && r.writable)
    }

    /// Takes the stars off rows of other places, each in its own place; the notes of the place shown are
    /// changed only when it is one of them.
    fn unstar_elsewhere(&mut self, items: Vec<StarredItem>) {
        let mut by_place: Vec<(String, Vec<PathBuf>)> = Vec::new();
        for i in &items {
            if !self.may_unstar(i) {
                let name = i.place.split(" / ").next().unwrap_or_default().to_string();
                self.oops(tf("You can look in \"{name}\", but not change its stars.", &[("name", &name)]));
                continue;
            }
            match by_place.iter_mut().find(|(r, _)| *r == i.root) {
                Some((_, v)) => v.push(PathBuf::from(&i.path)),
                None => by_place.push((i.root.clone(), vec![PathBuf::from(&i.path)])),
            }
        }
        for (root, paths) in by_place {
            // Gone from the page at once; the server's answer says the rest.
            if let Some(s) = self.starred.got.as_mut() {
                s.items.retain(|i| !(i.root == root && paths.iter().any(|p| Path::new(&i.path) == p)));
            }
            self.busy += 1;
            let body = OpRequest { root: root.clone(), op: Op::Unstar { paths } };
            self.post("/api/op", &body, move |app, r: Result<OpResult, String>| {
                app.busy = app.busy.saturating_sub(1);
                match r {
                    Ok(done) if root == app.place_root_id() => *app.meta = done.meta,
                    Ok(_) => {}
                    Err(e) => app.oops(e),
                }
                app.starred_load();
            });
        }
        self.refresh_items();
    }

    /// What the page does with an action on rows of other places on the Starred page; false: not about one.
    pub fn starred_action(&mut self, action: &Action) -> bool {
        if self.place != Place::Starred {
            return false;
        }
        let far = |app: &Self, paths: &[PathBuf]| paths.iter().any(|p| app.elsewhere(p).is_some());
        match action {
            Action::Open(e) if e.is_dir => match self.elsewhere(&e.path).cloned() {
                Some(i) => {
                    self.go_where(&i.root, &i.path);
                    true
                }
                None => false,
            },
            Action::Star(paths) if far(self, paths) => {
                let (there, here): (Vec<PathBuf>, Vec<PathBuf>) = paths.iter().cloned().partition(|p| self.elsewhere(p).is_some());
                let items: Vec<StarredItem> = there.iter().filter_map(|p| self.elsewhere(p).cloned()).collect();
                self.unstar_elsewhere(items);
                if !here.is_empty() {
                    self.actions.push(Action::Star(here));
                }
                true
            }
            Action::AskRename(p) | Action::AskShare(p) | Action::QuickShare(p) | Action::AskShareWith(p) | Action::Unzip(p) if self.elsewhere(p).is_some() => {
                self.oops(look(OPEN_FIRST));
                true
            }
            Action::AskDelete(paths) | Action::AskDeleteForGood(paths) | Action::AskTarget(paths, _) | Action::AskZip(paths) | Action::Duplicate(paths) | Action::SendTo(paths, _) if far(self, paths) => {
                self.oops(look(OPEN_FIRST));
                true
            }
            _ => false,
        }
    }

    // ───────────────────────── drawing ─────────────────────────

    /// The right-click menu of a row of another place: looked at here, its star taken off here, changed
    /// where it is.
    pub fn starred_menu(&mut self, ui: &mut Ui, e: &Entry, item: &StarredItem, paths: Vec<PathBuf>) {
        let pal = self.pal;
        if paths.len() == 1 {
            if e.is_dir {
                if menu_row(ui, Icon::Folder, t("Open"), &pal, false) {
                    self.actions.push(Action::Open(e.clone()));
                }
            } else {
                if self.may_look(e) && menu_row(ui, Icon::Eye, t("Look at it"), &pal, false) {
                    self.actions.push(Action::Preview(e.clone()));
                }
                if self.may_tab(e) && menu_row(ui, Icon::Open, t("Open in a new tab"), &pal, false) {
                    self.actions.push(Action::OpenOutside(e.path.clone()));
                }
                self.edit_menu_row(ui, e);
            }
            if menu_row(ui, Icon::Folder, t("Go to its folder"), &pal, false) {
                self.go_where(&item.root, &parent_of(&item.path));
            }
            menu_line(ui, &pal);
        }
        if self.may_unstar(item) {
            if menu_row(ui, Icon::StarFull, t("Remove the star"), &pal, false) {
                self.actions.push(Action::Star(paths.clone()));
            }
        } else {
            menu_row_off(ui, Icon::StarFull, t("Remove the star"), t("You can look in this place, but not change its stars."), &pal);
        }
        if menu_row(ui, Icon::Stack, t("Add to collection…"), &pal, false) {
            self.actions.push(Action::AskCollect(paths.clone()));
        }
        if self.may().download && menu_row(ui, Icon::Download, t("Download"), &pal, false) {
            self.actions.push(Action::SaveCopy(paths.clone()));
        }
        if self.may().download && menu_row(ui, Icon::Lock, t("Download encrypted…"), &pal, false) {
            self.actions.push(Action::SaveEncrypted(paths.clone()));
        }
        menu_line(ui, &pal);
        // The name as text, for a message or a search elsewhere (several: one on each line).
        if menu_row(ui, Icon::Copy, if paths.len() == 1 { t("Copy the name") } else { t("Copy the names") }, &pal, false) {
            let names: Vec<String> = paths.iter().filter_map(|p| p.file_name()).map(|n| n.to_string_lossy().to_string()).collect();
            self.toast(if names.len() == 1 { tf("Copied: {name}", &[("name", &names[0])]) } else { tf("Copied {n} names", &[("n", &names.len())]) });
            ui.ctx().copy_text(names.join("\n"));
        }

        let tip = t("It is in another place: open its folder first (\"Go to its folder\").");
        menu_row_off(ui, Icon::Pencil, t("Rename…"), tip, &pal);
        menu_row_off(ui, Icon::Link, t("Sharing link…"), tip, &pal);
        menu_row_off(ui, Icon::Trash, t("Move to the trash"), tip, &pal);
    }

    /// The details panel for a row of another place: what it is and where. Its tags, notes and comments are
    /// those of its own place: they are seen and changed there.
    pub fn starred_details(&mut self, ui: &mut Ui, e: &Entry, item: &StarredItem) {
        let pal = self.pal;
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
                        crate::theme::file_art(ui.painter(), art, e.kind, &model::ext_of(&e.name), &pal);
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
                if soft_button(ui, t("Go to its folder"), Some(Icon::Folder), &pal, false).clicked() {
                    self.go_where(&item.root, &parent_of(&item.path));
                }
                if self.may_tab(e) && icon_button(ui, Icon::Open, t("Open in a new tab"), &pal, false, true).clicked() {
                    self.actions.push(Action::OpenOutside(e.path.clone()));
                }
                if icon_button(ui, Icon::StarFull, t("Remove the star"), &pal, true, self.may_unstar(item)).clicked() {
                    self.actions.push(Action::Star(vec![e.path.clone()]));
                }
            });
            ui.add_space(10.0);
            if e.is_dir {
                self.size_line(ui, &e.path, 80.0);
            }
            let mut facts: Vec<(String, String)> = Vec::new();
            if !e.is_dir {
                facts.push((t("Size").into(), model::human_size(e.size)));
            }
            facts.extend(self.who_and_when(e));
            facts.extend(self.open_line(e));
            facts.push((t("Where").into(), item.place.clone()));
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
            ui.add(egui::Label::new(RichText::new(t("Tags, notes and comments are kept where it is: open its folder to see them.")).font(font(12.0)).color(pal.subtle)).wrap());
        });
    }
}

/// The folder a path is in ("/" at the top).
fn parent_of(path: &str) -> String {
    Path::new(path).parent().map(|p| p.to_string_lossy().to_string()).unwrap_or_else(|| "/".into())
}
