//! The control panel's page about files: which helper programs make thumbnails. A member sees the
//! same card in Settings, without being able to change it.

use crate::app::FileflopApp;
use crate::icons::Icon;
use crate::theme::font;
use crate::widgets::*;
use eframe::egui::{self, RichText, Sense, Ui};

pub const PAGE: super::Page = super::Page { id: "files", title: "Previews", line: "Programs the server uses for thumbnails and previews.", icon: Icon::Picture, draw: FileflopApp::files_page };

impl FileflopApp {
    fn files_page(&mut self, ui: &mut Ui) {
        self.thumbnails_card(ui);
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
            let name_w = if ui.available_width() < 520.0 { 112.0 } else { 160.0 };
            for h in &helpers {
                ui.horizontal(|ui| {
                    ui.set_min_height(28.0);
                    let mut on = server.helper_allowed(&h.key) && h.found;
                    ui.add_enabled_ui(h.found && admin, |ui| {
                        if ui.checkbox(&mut on, "").changed() {
                            changed = Some((h.key.clone(), on));
                        }
                    });
                    let (cell, _) = ui.allocate_exact_size(egui::vec2(name_w, 20.0), Sense::hover());
                    // (Cut short with an ellipsis when the column is too narrow for it.)
                    let ink = if h.found { pal.text } else { pal.faint };
                    let galley = ui.painter().layout(h.name.clone(), font(13.5), ink, f32::INFINITY);
                    if galley.size().x <= name_w - 8.0 {
                        ui.painter().galley(egui::pos2(cell.min.x, cell.center().y - galley.size().y / 2.0), galley, ink);
                    } else {
                        ui.put(cell.with_max_x(cell.max.x - 8.0), egui::Label::new(RichText::new(&h.name).font(font(13.5)).color(ink)).truncate());
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        status_tag(ui, if h.found { "Installed" } else { "Not installed" }, h.found, &pal);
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
