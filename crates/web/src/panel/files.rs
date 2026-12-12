//! The control panel's page about files: which helper programs make thumbnails. A member sees the
//! same card in Settings, without being able to change it.

use crate::app::FileflopApp;
use crate::icons::Icon;
use crate::theme::font;
use crate::widgets::*;
use eframe::egui::{self, Align2, RichText, Sense, Ui};

pub const PAGE: super::Page = super::Page { id: "files", title: "Thumbnails", line: "How Fileflop draws thumbnails and previews.", icon: Icon::Picture, draw: FileflopApp::files_page };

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
            caption(ui, "Thumbnails", &pal);
            ui.add_space(4.0);
            ui.label(RichText::new("Pictures and 3D models are drawn by Fileflop itself. For videos, PDFs and office documents the server asks these programs, when it has them:").font(font(12.5)).color(pal.subtle));
            ui.add_space(6.0);
            let mut changed = None;
            for h in &helpers {
                ui.horizontal(|ui| {
                    let mut on = server.helper_allowed(&h.key) && h.found;
                    ui.add_enabled_ui(h.found && admin, |ui| {
                        if ui.checkbox(&mut on, "").changed() {
                            changed = Some((h.key.clone(), on));
                        }
                    });
                    let (cell, _) = ui.allocate_exact_size(egui::vec2(160.0, 20.0), Sense::hover());
                    ui.painter().text(cell.left_center(), Align2::LEFT_CENTER, &h.name, font(13.5), if h.found { pal.text } else { pal.faint });
                    if h.found {
                        ui.label(RichText::new(&h.what).font(font(12.5)).color(pal.subtle));
                    } else {
                        ui.label(RichText::new(format!("Not on the server  ·  {}", h.what.to_lowercase())).font(font(12.5)).color(pal.faint));
                    }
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
