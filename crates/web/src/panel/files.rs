//! The control panel's page "Previews and editors": which helper programs make thumbnails, and which
//! editors open office files ("Edit in …", the cards of `editors.rs`). One page, as an admin asking "why no
//! preview of this, why no Edit in" doesn't know which of the two it is. What each helper is used for comes
//! from the server (`thumbs::Helpers::list`); which endings an editor opens, from the table of endings
//! (`fileflop_shared::endings`, plan 042).

use crate::lang::{t, tl};
use crate::app::FileflopApp;
use crate::icons::Icon;
use crate::theme::font;
use crate::widgets::*;
use eframe::egui::{self, RichText, Sense, Ui};

pub const PAGE: super::Page = super::Page {
    id: "files", title: tl("Previews and editors"), line: tl("Programs in the image that draw previews and edit office files."), icon: Icon::Picture, draw: FileflopApp::files_page,
    kind: super::Kind::Cards,
    words: &[
        (tl("Previews"), &["vips", "ImageMagick", "FFmpeg", "LibreOffice", "Ghostscript", "Quick Look", tl("Installed"), tl("Thumbnails"), tl("Office files")]),
        (tl("Office editors"), &[tl("Editing in the browser"), tl("Edit in"), "WordCraft", "GridCraft", "DeckCraft", "PdfCraft", tl("Check again"), tl("No editor here opens")]),
        (tl("Custom builds"), &[]),
    ],
    env: &[],
    tag: None,
    unsaved: None,
};

impl FileflopApp {
    fn files_page(&mut self, ui: &mut Ui) {
        let editors = self.state.as_ref().map(|s| s.editors.clone()).unwrap_or_default();
        let data = if self.admin.data_dir.is_empty() { "/data".to_string() } else { self.admin.data_dir.trim_end_matches('/').to_string() };
        let mut again = false;
        super::panel_cards(
            ui,
            self,
            |app, ui| app.thumbnails_card(ui),
            |app, ui| {
                app.editors_card(ui, &editors, &data, &mut again);
                ui.add_space(10.0);
                app.custom_builds_card(ui, &editors, &data);
            },
        );
        if again {
            self.check_editors_again();
        }
    }

    /// The helper programs for thumbnails, each switched on or off by an admin.
    pub fn thumbnails_card(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let admin = self.is_admin();
        let server = self.server_settings();
        let helpers = self.state.as_ref().map(|s| s.helpers.clone()).unwrap_or_default();
        card(ui, &pal, |ui| {
            ui.set_min_width(ui.available_width());
            caption(ui, t("Previews"), &pal);
            ui.add_space(4.0);
            ui.add(egui::Label::new(RichText::new(t("Fileflop draws photos and 3D models itself, and an office file that carries a small picture of itself shows that one. For the rest, and to read the words of PDFs and old office files for search, the server uses these programs when they are installed and on:")).font(font(12.5)).color(pal.subtle)).wrap());
            ui.add_space(6.0);
            let mut changed = None;
            // (The name's column narrower in a small window, so what it is for still has room.)
            let name_w = if ui.available_width() < 520.0 { 112.0 } else { 170.0 };
            // Those installed first, each with its switch; then those missing, said so in the switch's place.
            let mut list = helpers.clone();
            list.sort_by_key(|h| !h.found);
            for h in &list {
                ui.horizontal(|ui| {
                    ui.set_min_height(36.0);
                    ui.spacing_mut().item_spacing.x = 0.0;
                    let (cell, _) = ui.allocate_exact_size(egui::vec2(16.0, 20.0), Sense::hover());
                    ui.painter().circle_filled(cell.left_center() + egui::vec2(4.0, 0.0), 3.5, if h.found { pal.good } else { pal.border });
                    let (cell, _) = ui.allocate_exact_size(egui::vec2(name_w, 20.0), Sense::hover());
                    let ink = if h.found { pal.text } else { pal.subtle };
                    let g = elided(ui.painter(), &h.name, font(13.5), ink, name_w - 8.0);
                    ui.painter().galley(egui::pos2(cell.min.x, cell.center().y - g.size().y / 2.0), g, ink);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        let on = server.helper_allowed(&h.key) && h.found;
                        if !h.found {
                            status_tag(ui, t("Not installed"), false, &pal);
                        } else if admin {
                            if let Some(pick) = ui.push_id(("helper", &h.key), |ui| segmented_line(ui, &[("off", t("Off")), ("on", t("On"))], if on { "on" } else { "off" }, &pal)).inner {
                                if (pick == "on") != on {
                                    changed = Some((h.key.clone(), pick == "on"));
                                }
                            }
                        } else {
                            ui.label(RichText::new(if on { t("On") } else { t("Off") }).font(font(13.5)).color(pal.text));
                        }
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            // (Wrapped, not cut: what a helper is for is the point of the row.)
                            ui.add(egui::Label::new(RichText::new(&h.what).font(font(12.5)).color(if h.found { pal.subtle } else { pal.faint })).wrap());
                        });
                    });
                });
            }
            if !admin {
                ui.label(RichText::new(t("An admin chooses which of them are used.")).font(font(12.5)).color(pal.faint));
            }
            if let Some((key, on)) = changed {
                let mut s = server.clone();
                s.helpers.insert(key, on);
                self.save_server(s);
            }
        });
    }
}
