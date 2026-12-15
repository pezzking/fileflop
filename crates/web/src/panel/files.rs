//! The control panel's page about files: which helper programs make thumbnails. A member sees the
//! same card in Settings, without being able to change it.

use crate::app::FileflopApp;
use crate::icons::Icon;
use crate::theme::font;
use crate::widgets::*;
use eframe::egui::{self, RichText, Sense, Ui};

pub const PAGE: super::Page = super::Page {
    id: "files", title: "Previews", line: "Programs the server uses for thumbnails and previews.", icon: Icon::Picture, draw: FileflopApp::files_page,
    kind: super::Kind::Cards,
    words: &[("", &["vips", "ImageMagick", "FFmpeg", "LibreOffice", "Ghostscript", "Quick Look", "Installed"])],
    env: &[],
    tag: None,
    unsaved: None,
};

impl FileflopApp {
    fn files_page(&mut self, ui: &mut Ui) {
        super::one_card(ui, |ui| self.thumbnails_card(ui));
    }

    /// The helper programs for thumbnails, each switched on or off by an admin.
    pub fn thumbnails_card(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let admin = self.is_admin();
        let server = self.server_settings();
        let helpers = self.state.as_ref().map(|s| s.helpers.clone()).unwrap_or_default();
        card(ui, &pal, |ui| {
            ui.set_min_width(ui.available_width());
            ui.label(RichText::new("Fileflop draws pictures and 3D models itself. For videos, PDFs and office documents the server uses these programs, when installed:").font(font(12.5)).color(pal.subtle));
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
                            status_tag(ui, "Not installed", false, &pal);
                        } else if admin {
                            if let Some(pick) = ui.push_id(("helper", &h.key), |ui| segmented_line(ui, &[("off", "Off"), ("on", "On")], if on { "on" } else { "off" }, &pal)).inner {
                                if (pick == "on") != on {
                                    changed = Some((h.key.clone(), pick == "on"));
                                }
                            }
                        } else {
                            ui.label(RichText::new(if on { "On" } else { "Off" }).font(font(13.5)).color(pal.text));
                        }
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            ui.add(egui::Label::new(RichText::new(&h.what).font(font(12.5)).color(if h.found { pal.subtle } else { pal.faint })).truncate());
                        });
                    });
                });
            }
            if !admin {
                ui.label(RichText::new("An admin chooses which of them are used.").font(font(12.5)).color(pal.faint));
            }
            if let Some((key, on)) = changed {
                let mut s = server.clone();
                s.helpers.insert(key, on);
                self.save_server(s);
            }
        });
    }
}
