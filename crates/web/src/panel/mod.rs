//! The control panel: the admins' own area, with its list of pages at the left and "Back to your files"
//! at the top. Each page is one file here; a new page is that file, its `mod` line and one line in `GROUPS`.

// Plan 030: the key, what a check finds, and the work on what is already there.
mod access;
mod encryption;
mod field_sets;
mod files;
mod groups;
mod quota;
mod keys;
mod log;
mod mail;
mod meaning;
mod mount_form;
mod people;
// The Users page beyond its table: syncing with the directory, where people's files are.
mod users;
mod search;
mod sections;
mod sign_in;
mod starts;
// "Export settings": the settings as files.
mod export;
// Plan 022: switches, name and looks, every sharing link.
mod features;
mod links;
mod looks;
// Plan 043: the languages.
mod languages;
mod member_homes;
// Plan 002: "Edit in …".
mod editors;
// "Find a setting".
mod finding;
// Plan 034: nothing typed is lost; the start page.
mod draft;
mod overview;

pub use draft::Draft;
pub use access::{AccessForm, AccessSnap};
pub use sign_in::{DirectoryForm, ProviderForm, ProviderSnap};
pub use people::PeopleForm;
pub use groups::GroupsForm;
pub use quota::QuotaForms;
pub use mail::MailForm;
pub use meaning::MeaningForm;
pub use mount_form::{MountEdit, MountFields};
pub use field_sets::FieldSetsForm;

use crate::app::{FileflopApp, Place};
use crate::icons::Icon;
use crate::lang::{look, t, tl};
use crate::theme::{display, font};
use crate::views::SIDE_WIDTH;
use crate::widgets::*;
use eframe::egui::{self, Color32, Frame, Margin, RichText, ScrollArea, Ui};

/// A list or a table fills the room up to this; wider, the eye loses a row between its name and its end.
pub const LIST_MAX: f32 = 1280.0;
/// A card of settings, or a form, is at most this wide.
pub const CARD_MAX: f32 = 720.0;
/// From this much room on, a page of cards is in two columns (each card then holds two fields side by side).
pub const PANEL_TWO: f32 = 1100.0;
/// Two columns of cards together are at most this wide (as My settings).
pub const PANEL_WIDE: f32 = 1500.0;

/// What a page (or the view of it shown) is made of, which sets how wide it gets.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// A list or a table: up to `LIST_MAX`.
    List,
    /// Cards of settings: two columns from `PANEL_TWO` on, up to `PANEL_WIDE`.
    Cards,
    /// One form: one card, up to `CARD_MAX`.
    Form,
    /// A report of how things stand, with what can be done about it: up to `LIST_MAX`.
    Report,
}

impl Kind {
    fn most(self) -> f32 {
        match self {
            Kind::List | Kind::Report => LIST_MAX,
            Kind::Cards => PANEL_WIDE,
            Kind::Form => CARD_MAX,
        }
    }
}

/// A tag at the right of a page's title: its one state, seen first (words and their colour).
pub type HeadTag = fn(&mut FileflopApp, &Ui) -> Option<(&'static str, Color32)>;

/// One page of the control panel.
pub struct Page {
    /// Its name in pictures (`FILEFLOP_SHOT_PLACE=panel:<id>`); never shown.
    pub id: &'static str,
    pub title: &'static str,
    /// One line under the title: what the page is for.
    pub line: &'static str,
    pub icon: Icon,
    pub draw: fn(&mut FileflopApp, &mut Ui),
    pub kind: Kind,
    /// Labels on the page, under the caption of the card that holds them ("" for none), for "Find a setting".
    pub words: &'static [(&'static str, &'static [&'static str])],
    /// The environment's variables the page can show, the same way.
    pub env: &'static [(&'static str, &'static [&'static str])],
    pub tag: Option<HeadTag>,
    /// A page with forms that save: what is typed there and not saved yet, for the save bar.
    pub unsaved: Option<Unsaved>,
}

/// What the save bar of a page asks it.
#[derive(Clone, Copy)]
pub struct Unsaved {
    /// Something typed on the page isn't saved.
    pub dirty: fn(&FileflopApp) -> bool,
    /// The last save of it was refused (the reason is under the card).
    pub failed: fn(&FileflopApp) -> bool,
    /// Sends every changed form of the page.
    pub save: fn(&mut FileflopApp),
    /// Back to what is saved.
    pub discard: fn(&mut FileflopApp),
}

/// The pages, in groups under their headings, in the order of the list.
pub const GROUPS: &[(&str, &[Page])] = &[
    (tl("People"), &[people::PAGE, groups::PAGE, sign_in::PAGE, keys::PAGE]),
    (tl("Files"), &[sections::PAGE, sections::MOUNTS, links::PAGE, encryption::PAGE]),
    (tl("Features"), &[features::PAGE, search::PAGE, field_sets::PAGE, files::PAGE]),
    (tl("This server"), &[looks::PAGE, languages::PAGE, starts::PAGE, mail::PAGE, log::PAGE, export::PAGE]),
];

/// Every page, in the order of the list.
pub fn pages() -> impl Iterator<Item = &'static Page> {
    GROUPS.iter().flat_map(|(_, p)| p.iter())
}

/// Where the control panel is.
pub struct PanelState {
    /// The page shown (a `Page::id`).
    pub page: &'static str,
    /// In a small window: the list is shown instead of the page.
    pub show_list: bool,
    /// Where "Back to your files" goes.
    pub from: Option<Place>,
    /// What is typed in "Find a setting".
    pub find: String,
    /// The page found that Enter opens (its place among those found).
    pub lit: usize,
    /// The start page's own state.
    pub start: overview::StartState,
}

impl Default for PanelState {
    fn default() -> Self {
        // (The panel opens at its start page.)
        Self { page: overview::PAGE.id, show_list: true, from: None, find: String::new(), lit: 0, start: Default::default() }
    }
}

fn page_of(id: &str) -> &'static Page {
    if id == overview::PAGE.id {
        return &overview::PAGE;
    }
    // (Office editors were a page of their own; they are on "Previews and editors" now.)
    if id == "editors" {
        return &files::PAGE;
    }
    pages().find(|p| p.id == id).unwrap_or(&overview::PAGE)
}

/// The cards of a page of cards: in two columns with room for them, else one under the other, each at most
/// `CARD_MAX` wide. Which card goes where is fixed by the page, so none jumps sides when another grows.
pub fn panel_cards<T: ?Sized>(ui: &mut Ui, ctx: &mut T, left: impl FnOnce(&mut T, &mut Ui), right: impl FnOnce(&mut T, &mut Ui)) {
    if ui.available_width() >= PANEL_TWO {
        two_columns(ui, ctx, left, right);
    } else {
        ui.scope(|ui| {
            ui.set_max_width(ui.available_width().min(CARD_MAX));
            left(ctx, ui);
            ui.add_space(10.0);
            right(ctx, ui);
        });
    }
}

/// One card alone, or a form, at most `CARD_MAX` wide.
pub fn one_card<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.scope(|ui| {
        ui.set_max_width(ui.available_width().min(CARD_MAX));
        add(ui)
    })
    .inner
}

impl FileflopApp {
    /// Opens the control panel (admins only) at this page, or at its list. For pictures.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn open_panel(&mut self, page: Option<&str>) {
        if !self.is_admin() {
            return;
        }
        let page = page.map(|id| if id == "editors" { files::PAGE.id } else { id });
        match page.and_then(|id| pages().chain(std::iter::once(&overview::PAGE)).find(|p| p.id == id)) {
            Some(p) => {
                self.panel.page = p.id;
                self.panel.show_list = false;
            }
            None => self.panel.show_list = true,
        }
        // (For pictures of "Find a setting": what is typed in it.)
        if let Ok(words) = std::env::var("FILEFLOP_SHOT_FIND_SETTING") {
            self.panel.find = words;
        }
        self.go(Place::Panel);
    }

    /// A page chosen in the menu shows its start: one person, one group, one section or a "New …" form that was
    /// open closes (what was typed for a person is kept and found again when they are opened). A form that
    /// would lose its typing (storage being changed, a set of fields) closes only when its own page is chosen
    /// again.
    pub(crate) fn panel_to_start(&mut self, id: &'static str) {
        let again = self.panel.page == id;
        self.forms.people.leave();
        self.forms.people.open_named = None;
        self.forms.groups.open = None;
        self.forms.groups.open_named = None;
        self.forms.place_open = None;
        self.forms.adding = None;
        self.forms.renaming = None;
        self.forms.reset = None;
        if again {
            self.forms.mount_edit = None;
            self.forms.field_sets.open = None;
        }
    }

    /// Opens a page; `caption`: the card brought into view there (a setting found).
    pub(crate) fn panel_page(&mut self, id: &'static str, caption: Option<&'static str>) {
        self.panel.page = id;
        // (The card is found by the words it is drawn with: those of the language shown.)
        seek_caption(caption.filter(|c| !c.is_empty()).map(look));
        // (A setting of a "New …" form found: the form opens.)
        match (id, caption) {
            ("sections", Some(sections::NEW_SECTION)) => self.forms.adding = Some("sections"),
            ("mounts", Some(sections::NEW_MOUNT)) => self.forms.adding = Some("mounts"),
            _ => {}
        }
        if self.forms.adding.is_some_and(|a| a != id) {
            self.forms.adding = None;
        }
        // (On Sign-in, a way in that is off shows its fields only when asked: a setting found in it is.)
        if id == sign_in::PAGE.id {
            if let Some(c) = caption.filter(|c| !c.is_empty()) {
                self.forms.directory.fields_shown[(c == sign_in::LDAP_CAPTION) as usize] = true;
            }
        }
        // (The Users page asks again for what it shows besides the table.)
        self.forms.people.users.asked = false;
        self.panel.show_list = false;
        self.load_admin();
    }

    fn back_to_files(&mut self) {
        seek_caption(None);
        let to = self.panel.from.take().unwrap_or_else(|| Place::Files(self.home.clone()));
        self.go(to);
    }

    /// How wide the page shown gets: by its kind, or by the view open on it (one user, one group, a form).
    fn kind_now(&self, page: &Page) -> Kind {
        match page.id {
            "people" | "groups" | "sections" | "mounts" if self.forms.adding == Some(page.id) => Kind::Form,
            "people" if self.forms.people.open.is_some() => Kind::Cards,
            "groups" if self.forms.groups.open.is_some() => Kind::Cards,
            "fields" if self.forms.field_sets.open.is_some() => Kind::Form,
            "sections" | "mounts" if self.view_open(page) => Kind::Cards,
            _ => page.kind,
        }
    }

    /// A view of one thing (or a "New …" form) is open on the page: it has a head of its own.
    fn view_open(&self, page: &Page) -> bool {
        let open = self.forms.place_open.as_deref().unwrap_or("");
        match page.id {
            "sections" => self.forms.adding == Some("sections") || self.admin.sections.iter().any(|s| s.id == open),
            "mounts" => self.forms.adding == Some("mounts") || self.admin.mounts.iter().any(|m| m.id == open),
            "groups" => self.forms.adding == Some("groups") || self.forms.groups.open.as_ref().is_some_and(|id| self.admin.groups.iter().any(|g| &g.id == id)),
            "fields" => self.forms.field_sets.open.is_some(),
            "people" => self.forms.adding == Some("people") || self.forms.people.open.as_ref().is_some_and(|f| self.admin.users.iter().any(|u| u.id == f.id)),
            _ => false,
        }
    }

    /// The whole window while the control panel is open.
    pub fn panel_ui(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        if !self.may_open_panel_page(self.panel.page) && self.is_admin() {
            self.panel.page = overview::PAGE.id;
        }
        if !self.may_open_panel_page(self.panel.page) {
            self.panel.from = None;
            self.back_to_files();
            return;
        }
        let small_window = self.tiny;
        if !small_window {
            egui::Panel::left("panel-list")
                .exact_size(SIDE_WIDTH)
                .resizable(false)
                .frame(Frame::new().fill(pal.side).inner_margin(Margin::symmetric(12, 12)))
                // (Pages found by "Find a setting" take a line more each: the list scrolls in a low window.)
                .show(ui, |ui| ScrollArea::vertical().id_salt("panel-list").auto_shrink([false, false]).show(ui, |ui| self.panel_list(ui)));
        }
        // Something typed on the page shown isn't saved: the bar at its foot, outside what scrolls, so it is
        // always seen. Ctrl+S (Cmd+S) saves while it is there.
        let shown = page_of(self.panel.page);
        if let Some(u) = shown.unsaved.filter(|u| (u.dirty)(self) && !(small_window && self.panel.show_list)) {
            let failed = (u.failed)(self);
            let mut pressed = ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::S)).then_some(true);
            egui::Panel::bottom("save-bar")
                .resizable(false)
                .show_separator_line(false)
                .frame(Frame::new().fill(pal.card).inner_margin(Margin::symmetric(18, 10)))
                .show(ui, |ui| {
                    let top = ui.max_rect().top() - 10.0;
                    ui.painter().hline(ui.max_rect().x_range().expand(18.0), top, egui::Stroke::new(1.0, pal.border));
                    if let Some(p) = save_bar(ui, failed, &pal) {
                        pressed = Some(p);
                    }
                });
            match pressed {
                Some(true) => (u.save)(self),
                Some(false) => (u.discard)(self),
                None => {}
            }
        }
        egui::CentralPanel::default().frame(Frame::new().fill(pal.bg).inner_margin(Margin { left: 18, right: 18, top: 12, bottom: 0 })).show(ui, |ui| {
            if small_window && self.panel.show_list && self.is_admin() {
                ui.set_max_width(ui.available_width().min(480.0));
                // (More pages than a small window is high: the list scrolls.)
                // (The rows stop short of the scroll bar, so it never lies over the field or a row's end.)
                ScrollArea::vertical().id_salt("panel-list-small").auto_shrink([false, false]).show(ui, |ui| {
                    ui.set_max_width(ui.available_width() - 12.0);
                    self.panel_list(ui)
                });
                return;
            }
            let page = page_of(self.panel.page);
            if small_window {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    if self.is_admin() && icon_button(ui, Icon::Left, t("All pages of the control panel"), &pal, false, true).clicked() {
                        self.panel.show_list = true;
                    }
                    ui.label(RichText::new(t("Control panel")).font(font(13.5)).color(pal.subtle));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if soft_button(ui, t("Back to your files"), None, &pal, false).clicked() {
                            self.back_to_files();
                        }
                    });
                });
                ui.add_space(4.0);
            }
            let most = self.kind_now(page).most();
            ScrollArea::vertical().id_salt(("panel", page.id)).auto_shrink([false, false]).show(ui, |ui| {
                ui.set_max_width(ui.available_width().min(most));
                ui.add_space(2.0);
                if self.view_open(page) {
                    (page.draw)(self, ui);
                    ui.add_space(18.0);
                    return;
                }
                let tag = page.tag.and_then(|said| said(self, ui));
                ui.horizontal(|ui| {
                    ui.label(RichText::new(look(page.title)).font(display(22.0)).color(pal.text));
                    if let Some((words, ink)) = tag {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            tag_ink(ui, words, ink, &pal);
                        });
                    }
                });
                if !page.line.is_empty() {
                    ui.label(RichText::new(look(page.line)).font(font(13.5)).color(pal.subtle));
                    ui.add_space(12.0);
                }
                (page.draw)(self, ui);
                ui.add_space(18.0);
            });
        });
    }

    /// "Back to your files", "Find a setting", then the pages (those found, while something is typed).
    fn panel_list(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        ui.spacing_mut().item_spacing.y = 2.0;
        // As in the files' own side list: the logo and this Fileflop's name; under it, where one is.
        let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 42.0), egui::Sense::hover());
        egui::Image::new(&self.logo).paint_at(ui, self.logo_in(egui::Rect::from_min_size(egui::Pos2::new(rect.min.x + 4.0, rect.center().y - 17.0), egui::vec2(34.0, 34.0))));
        let name = elided(ui.painter(), &self.site_looks().name, display(20.0), pal.text, rect.width() - 52.0);
        ui.painter().galley(egui::Pos2::new(rect.min.x + 48.0, rect.center().y - name.size().y / 2.0), name, pal.text);
        ui.add_space(10.0);
        if nav_row(ui, Icon::Left, t("Back to your files"), None, false, &pal).clicked() {
            self.back_to_files();
        }
        ui.add_space(8.0);
        if !self.is_admin() {
            return;
        }
        let open = self.find_setting(ui);
        ui.add_space(8.0);
        if let Some((id, caption)) = open {
            self.panel_to_start(id);
            self.panel_page(id, caption);
        }
    }

    /// The field "Find a setting" and the pages found under it. A page chosen: its id, and the caption of the
    /// card that holds what was found.
    fn find_setting(&mut self, ui: &mut Ui) -> Option<(&'static str, Option<&'static str>)> {
        let pal = self.pal;
        let before = self.panel.find.clone();
        let edit = egui::TextEdit::singleline(&mut self.panel.find).hint_text(t("Find a setting")).desired_width(f32::INFINITY).font(font(13.5)).margin(Margin { left: 30, right: 30, top: 8, bottom: 8 });
        let field = ui.add(edit);
        crate::icons::draw(ui.painter(), egui::Rect::from_min_size(egui::Pos2::new(field.rect.min.x + 10.0, field.rect.center().y - 7.0), egui::vec2(14.0, 14.0)), Icon::Search, pal.faint);
        let typed = !self.panel.find.trim().is_empty();
        if !self.panel.find.is_empty() {
            let x = egui::Rect::from_center_size(egui::Pos2::new(field.rect.max.x - 16.0, field.rect.center().y), egui::vec2(28.0, 28.0));
            if ui.put(x, |ui: &mut Ui| icon_button_sized(ui, Icon::Close, t("Empty the field"), &pal, false, true, 28.0)).clicked() {
                self.panel.find.clear();
            }
        }
        if self.panel.find != before {
            self.panel.lit = 0;
        }
        let hits = finding::find(pages().filter(|p| self.may_open_panel_page(p.id)), &self.panel.find);
        // Keys: "/" goes to the field, the arrows through what was found, Enter opens it, Esc empties the field.
        let focused = field.has_focus();
        let mut enter = false;
        if focused {
            ui.input_mut(|i| {
                if i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown) {
                    self.panel.lit = (self.panel.lit + 1).min(hits.len().saturating_sub(1));
                }
                if i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp) {
                    self.panel.lit = self.panel.lit.saturating_sub(1);
                }
            });
        }
        if field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            enter = typed;
            // (Nothing to open: the next word is typed right away.)
            if typed && hits.is_empty() {
                field.request_focus();
            }
        }
        // (Also after a page was opened with Enter, when no field has the keys.)
        let free = !self.panel.find.is_empty() && self.dialog.is_none() && !ui.ctx().text_edit_focused();
        if (focused || field.lost_focus() || free) && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.panel.find.clear();
            field.surrender_focus();
        }
        if !ui.ctx().text_edit_focused() && self.dialog.is_none() && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Slash)) {
            field.request_focus();
        }
        ui.add_space(8.0);

        let mut open = None;
        let list_only = self.tiny && self.panel.show_list;
        // The start page first, named as the area; at its end how many things need the admin.
        if !typed {
            let count = self.start_count(ui);
            let active = !list_only && self.panel.page == overview::PAGE.id;
            let row = nav_row(ui, Icon::Sliders, look(overview::PAGE.title), None, active, &pal);
            if let Some((n, bad)) = count {
                ui.painter().text(egui::Pos2::new(row.rect.max.x - 12.0, row.rect.center().y), egui::Align2::RIGHT_CENTER, n.to_string(), font(12.5), if bad { pal.danger } else { pal.subtle });
            }
            if row.clicked() {
                open = Some((overview::PAGE.id, None));
            }
        }
        if typed && hits.is_empty() {
            egui::Frame::NONE.inner_margin(egui::Margin::symmetric(10, 0)).show(ui, |ui| {
                ui.add(egui::Label::new(RichText::new(t("Nothing found. Try another word, like mail or key.")).font(font(13.5)).color(pal.subtle)).wrap());
            });
        }
        let mut n = 0;
        for (head, group) in GROUPS {
            let found: Vec<&finding::Hit> = hits.iter().filter(|h| group.iter().any(|p| p.id == h.page.id)).collect();
            if found.is_empty() {
                continue;
            }
            // (A little less above a heading than before: the 16 pages fit the owner's window with the field.)
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.add_space(10.0);
                list_caption(ui, look(head), &pal);
            });
            ui.add_space(4.0);
            for hit in found {
                let page = hit.page;
                let active = !list_only && self.panel.page == page.id;
                let lit = typed && n == self.panel.lit;
                // Users: how many wait for approval, when anyone does.
                let count = (page.id == people::PAGE.id).then(|| self.admin.users.iter().filter(|u| u.waiting).count()).filter(|n| *n > 0).map(|n| n.to_string());
                let count_w = count.as_ref().map(|c| text_width(ui.painter(), c, font(11.5)) + 8.0).unwrap_or(0.0);
                let row = nav_row_lit(ui, egui::Sense::click(), page.icon, look(page.title), count, active, lit, &pal);
                // A page with something typed and not saved: a dot at its end (before its number), so the work is found again.
                if page.unsaved.is_some_and(|u| (u.dirty)(self)) {
                    ui.painter().circle_filled(egui::Pos2::new(row.rect.max.x - 15.0 - count_w, row.rect.center().y), 3.0, pal.accent);
                }
                if row.clicked() || (enter && lit) {
                    open = Some((page.id, Some(hit.caption)));
                }
                if let Some(w) = &hit.word {
                    // Which label holds what was typed, then its card: a cut takes the card's end, never the word.
                    let (w, caption) = (look(w), look(hit.caption));
                    let words = if caption.is_empty() || caption == w { w.to_string() } else { format!("{w} · {caption}") };
                    // (The line under a found page opens it too: it is what the person was looking for.)
                    let under = ui
                        .horizontal(|ui| {
                            ui.add_space(38.0);
                            let g = elided(ui.painter(), &words, font(11.5), pal.faint, ui.available_width() - 8.0);
                            let (r, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), g.size().y), egui::Sense::click());
                            ui.painter().galley(r.min, g, if resp.hovered() { pal.subtle } else { pal.faint });
                            resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
                        })
                        .inner;
                    if under {
                        open = Some((page.id, Some(hit.caption)));
                    }
                    ui.add_space(2.0);
                }
                n += 1;
            }
        }
        if open.is_some() && typed {
            // (Found and opened: the field stays as typed, so the next one is a key press away.)
            self.panel.lit = self.panel.lit.min(n.saturating_sub(1));
        }
        open
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_chosen_in_the_menu_shows_its_start() {
        let mut app = crate::app::FileflopApp::new(&egui::Context::default());
        // One person open with something typed, one group open, a "New …" form open.
        app.panel.page = "people";
        let mut person = people::PersonForm::default();
        person.id = "u2".into();
        draft::Draft::set_saved(&mut person, Default::default());
        person.note = "typed".into();
        app.forms.people.open = Some(person);
        app.forms.groups.open = Some("g1".into());
        app.forms.adding = Some("people");
        app.forms.place_open = Some("s1".into());
        app.panel_to_start("people");
        app.panel_page("people", None);
        assert!(app.forms.people.open.is_none() && app.forms.groups.open.is_none() && app.forms.adding.is_none() && app.forms.place_open.is_none());
        // (What was typed for the person isn't lost: it is found again when they are opened.)
        assert!(app.forms.people.kept.iter().any(|f| f.id == "u2" && f.note == "typed"));
        // The same when another page is chosen and then this one again.
        app.forms.groups.open = Some("g1".into());
        app.panel_to_start("features");
        app.panel_page("features", None);
        assert!(app.forms.groups.open.is_none());
    }

    #[test]
    fn no_icon_is_used_twice() {
        // (The "Overview" at the top of the list has the sliders.)
        let mut seen = vec![Icon::Sliders];
        for p in pages() {
            assert!(!seen.contains(&p.icon), "{} has an icon used before", p.title);
            seen.push(p.icon);
        }
    }

    #[test]
    fn page_ids_stay_as_pictures_know_them() {
        let ids: Vec<&str> = pages().map(|p| p.id).collect();
        for id in ["people", "groups", "sign-in", "keys", "sections", "mounts", "links", "encryption", "features", "search", "fields", "files", "looks", "languages", "starts", "mail", "log", "export"] {
            assert!(ids.contains(&id), "{id}");
        }
        assert_eq!(ids.len(), 18);
        assert_eq!(page_of("editors").id, "files", "the old page's name opens the merged one");
        assert_eq!(PanelState::default().page, "start");
        assert_eq!(page_of("start").title, "Overview");
    }

    /// A label of a "New …" form is found under the form's title, which opens the form (`panel_page`).
    #[test]
    fn a_setting_of_a_new_form_names_the_form() {
        let hits = finding::find(pages(), "S3 bucket");
        let h = hits.iter().find(|h| h.page.id == "mounts").expect("found on External storage");
        assert_eq!(h.caption, sections::NEW_MOUNT);
        let hits = finding::find(pages(), "Existing server folder");
        assert_eq!(hits[0].page.id, "sections");
        assert_eq!(hits[0].caption, sections::NEW_SECTION);
    }

    /// The words "Find a setting" finds are labels really drawn on their page: written in its code.
    #[test]
    fn the_words_are_on_their_pages() {
        let code = |id: &str| -> Vec<&'static str> {
            match id {
                "people" => vec![include_str!("people.rs"), include_str!("users.rs"), include_str!("groups.rs")],
                "groups" => vec![include_str!("groups.rs")],
                "sign-in" => vec![include_str!("sign_in.rs"), include_str!("access.rs")],
                "keys" => vec![include_str!("keys.rs")],
                "sections" | "mounts" => vec![include_str!("sections.rs"), include_str!("groups.rs")],
                "links" => vec![include_str!("links.rs"), include_str!("features.rs")],
                "encryption" => vec![include_str!("encryption.rs")],
                "features" => vec![include_str!("features.rs"), include_str!("member_homes.rs")],
                "search" => vec![include_str!("search.rs"), include_str!("meaning.rs")],
                "fields" => vec![include_str!("field_sets.rs")],
                // (The names of the programs and the editors come from the server.)
                "files" => vec![include_str!("files.rs"), include_str!("editors.rs"), include_str!("features.rs"), include_str!("../../../server/src/thumbs.rs"), include_str!("../../../server/src/editor_names.rs")],
                "looks" => vec![include_str!("looks.rs")],
                "languages" => vec![include_str!("languages.rs")],
                "starts" => vec![include_str!("starts.rs")],
                "mail" => vec![include_str!("mail.rs")],
                "log" => vec![include_str!("log.rs")],
                "export" => vec![include_str!("export.rs")],
                _ => vec![],
            }
        };
        for p in pages() {
            // (Only what is in quotes, not the comments.)
            let src: String = code(p.id).iter().flat_map(|c| c.lines()).filter(|l| !l.trim_start().starts_with("//")).collect::<Vec<_>>().join("\n");
            assert!(!src.is_empty(), "{}", p.id);
            assert!(!p.words.is_empty(), "{} has no words", p.id);
            for (cap, words) in p.words {
                if !cap.is_empty() {
                    assert!(src.contains(&format!("\"{cap}\"")), "{}: caption {cap:?} isn't on the page", p.id);
                }
                for w in *words {
                    let quoted = w.replace('"', "\\\"");
                    assert!(src.contains(&quoted), "{}: {w:?} isn't on the page", p.id);
                }
            }
            for (cap, _) in p.env {
                assert!(cap.is_empty() || src.contains(&format!("\"{cap}\"")), "{}: caption {cap:?} isn't on the page", p.id);
            }
        }
    }
}
