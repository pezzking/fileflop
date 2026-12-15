//! The control panel: the admins' own area, with its list of pages at the left and "Back to your files"
//! at the top. Each page is one file here; a new page is that file, its `mod` line and one line in `PAGES`.

// Plan 030: the key, what a check finds, and the work on what is already there.
mod encryption;
mod field_sets;
mod files;
mod groups;
mod keys;
mod log;
mod mail;
mod meaning;
mod people;
// The Users page beyond its table: syncing with the directory, where people's files are.
mod users;
mod search;
mod sections;
mod sign_in;
// Plan 022: switches, name and looks, every sharing link.
mod features;
mod links;
mod looks;
mod member_homes;
// Plan 002: "Edit in …".
mod editors;

pub use sign_in::DirectoryForm;
pub use people::PeopleForm;
pub use groups::GroupsForm;
pub use mail::MailForm;
pub use meaning::MeaningForm;
pub use field_sets::FieldSetsForm;

use crate::app::{FileflopApp, Place};
use crate::icons::Icon;
use crate::theme::{display, font};
use crate::views::SIDE_WIDTH;
use crate::widgets::*;
use eframe::egui::{self, Frame, Margin, RichText, ScrollArea, Ui};

/// One page of the control panel.
pub struct Page {
    /// Its name in pictures (`FILEFLOP_SHOT_PLACE=panel:<id>`); never shown.
    pub id: &'static str,
    pub title: &'static str,
    /// One line under the title: what the page is for.
    pub line: &'static str,
    pub icon: Icon,
    pub draw: fn(&mut FileflopApp, &mut Ui),
}

/// The pages, in the order of the list.
pub const PAGES: &[Page] = &[
    // Who gets in.
    people::PAGE,
    groups::PAGE,
    sign_in::PAGE,
    keys::PAGE,
    // What they find there.
    sections::PAGE,
    sections::MOUNTS,
    links::PAGE,
    field_sets::PAGE,
    search::PAGE,
    files::PAGE,
    encryption::PAGE,
    editors::PAGE,
    // This Fileflop itself.
    looks::PAGE,
    features::PAGE,
    mail::PAGE,
    log::PAGE,
];

/// The list's headings: each stands above the page named, and holds until the next one.
const HEADS: &[(&str, &str)] = &[(people::PAGE.id, "Access"), (sections::PAGE.id, "Files"), (looks::PAGE.id, "System")];

/// Where the control panel is.
pub struct PanelState {
    /// The page shown (a `Page::id`).
    pub page: &'static str,
    /// In a small window: the list is shown instead of the page.
    pub show_list: bool,
    /// Where "Back to your files" goes.
    pub from: Option<Place>,
}

impl Default for PanelState {
    fn default() -> Self {
        Self { page: PAGES[0].id, show_list: true, from: None }
    }
}

fn page_of(id: &str) -> &'static Page {
    PAGES.iter().find(|p| p.id == id).unwrap_or(&PAGES[0])
}

impl FileflopApp {
    /// Opens the control panel (admins only) at this page, or at its list. For pictures.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn open_panel(&mut self, page: Option<&str>) {
        if !self.is_admin() {
            return;
        }
        match page.and_then(|id| PAGES.iter().find(|p| p.id == id)) {
            Some(p) => {
                self.panel.page = p.id;
                self.panel.show_list = false;
            }
            None => self.panel.show_list = true,
        }
        self.go(Place::Panel);
    }

    fn panel_page(&mut self, id: &'static str) {
        self.panel.page = id;
        // (The Users page asks again for what it shows besides the table.)
        self.forms.people.users.asked = false;
        self.panel.show_list = false;
        self.load_admin();
    }

    fn back_to_files(&mut self) {
        let to = self.panel.from.take().unwrap_or_else(|| Place::Files(self.home.clone()));
        self.go(to);
    }

    /// The whole window while the control panel is open.
    pub fn panel_ui(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        if !self.is_admin() {
            // Someone who is no longer an admin: back to the files.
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
                .show(ui, |ui| self.panel_list(ui));
        }
        egui::CentralPanel::default().frame(Frame::new().fill(pal.bg).inner_margin(Margin { left: 18, right: 18, top: 12, bottom: 0 })).show(ui, |ui| {
            if small_window && self.panel.show_list {
                ui.set_max_width(ui.available_width().min(480.0));
                // (More pages than a small window is high: the list scrolls.)
                ScrollArea::vertical().id_salt("panel-list-small").auto_shrink([false, false]).show(ui, |ui| self.panel_list(ui));
                return;
            }
            let page = page_of(self.panel.page);
            if small_window {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    if icon_button(ui, Icon::Left, "All pages of the control panel", &pal, false, true).clicked() {
                        self.panel.show_list = true;
                    }
                    ui.label(RichText::new("Control panel").font(font(13.5)).color(pal.subtle));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if soft_button(ui, "Back to your files", None, &pal, false).clicked() {
                            self.back_to_files();
                        }
                    });
                });
                ui.add_space(4.0);
            }
            ScrollArea::vertical().id_salt(("panel", page.id)).auto_shrink([false, false]).show(ui, |ui| {
                ui.set_max_width(ui.available_width().min(760.0));
                ui.add_space(2.0);
                ui.label(RichText::new(page.title).font(display(22.0)).color(pal.text));
                ui.label(RichText::new(page.line).font(font(13.5)).color(pal.subtle));
                ui.add_space(12.0);
                (page.draw)(self, ui);
                ui.add_space(18.0);
            });
        });
    }

    /// "Back to your files", then the pages.
    fn panel_list(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        ui.spacing_mut().item_spacing.y = 2.0;
        // As in the files' own side list: the logo and this Fileflop's name; under it, where one is.
        let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 42.0), egui::Sense::hover());
        egui::Image::new(&self.logo).paint_at(ui, self.logo_in(egui::Rect::from_min_size(egui::Pos2::new(rect.min.x + 4.0, rect.center().y - 17.0), egui::vec2(34.0, 34.0))));
        let name = elided(ui.painter(), &self.site_looks().name, display(20.0), pal.text, rect.width() - 52.0);
        ui.painter().galley(egui::Pos2::new(rect.min.x + 48.0, rect.center().y - name.size().y / 2.0), name, pal.text);
        ui.add_space(10.0);
        let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 34.0), egui::Sense::hover());
        ui.painter().rect(r, egui::CornerRadius::same(10), pal.raised, egui::Stroke::new(1.0, pal.border), egui::StrokeKind::Inside);
        crate::icons::draw(ui.painter(), egui::Rect::from_min_size(egui::Pos2::new(r.min.x + 12.0, r.center().y - 8.0), egui::vec2(16.0, 16.0)), Icon::Gear, pal.accent);
        ui.painter().text(egui::Pos2::new(r.min.x + 38.0, r.center().y), egui::Align2::LEFT_CENTER, "Control panel", font(13.5), pal.text);
        ui.add_space(8.0);
        if nav_row(ui, Icon::Left, "Back to your files", None, false, &pal).clicked() {
            self.back_to_files();
        }
        let list_only = self.tiny && self.panel.show_list;
        for page in PAGES {
            if let Some((_, head)) = HEADS.iter().find(|(id, _)| *id == page.id) {
                ui.add_space(14.0);
                ui.horizontal(|ui| {
                    ui.add_space(10.0);
                    caption(ui, head, &pal);
                });
                ui.add_space(4.0);
            }
            let active = !list_only && self.panel.page == page.id;
            if nav_row(ui, page.icon, page.title, None, active, &pal).clicked() {
                self.panel_page(page.id);
            }
        }
    }
}
