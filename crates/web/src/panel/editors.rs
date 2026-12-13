//! The control panel's page of editors ("Edit in …", plans 002 and 026): which are there and where they come
//! from (with Fileflop, or an admin's own build), how to use another build, and what that means.

use crate::app::FileflopApp;
use crate::icons::{self, Icon};
use crate::theme::font;
use crate::widgets::*;
use eframe::egui::{self, Align2, Rect, RichText, Sense, Ui};
use fileflop_shared::api::{EditorFrom, State};

pub const PAGE: super::Page = super::Page { id: "editors", title: "Office editors", line: "Web editors that open and save office files and PDFs.", icon: Icon::Pencil, draw: FileflopApp::editors_page };

impl FileflopApp {
    fn editors_page(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let editors = self.state.as_ref().map(|s| s.editors.clone()).unwrap_or_default();
        let data = if self.admin.data_dir.is_empty() { "/data".to_string() } else { self.admin.data_dir.trim_end_matches('/').to_string() };
        let editing = self.features().editing;
        let mut again = false;
        card(ui, &pal, |ui| {
            ui.set_min_width(ui.available_width());
            small(ui, "Supported files get \"Edit in\" in their menu. The editor opens in a new tab and saves back here.", &pal);
            if !editing {
                ui.add_space(4.0);
                ui.add(egui::Label::new(RichText::new("Editing in the browser is off, so no file shows \"Edit in\". Switch it on under Features.").font(font(12.5)).color(pal.danger)).wrap());
            }
            ui.add_space(6.0);
            for e in &editors {
                ui.add_space(4.0);
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    let (cell, _) = ui.allocate_exact_size(egui::vec2(16.0, 20.0), Sense::hover());
                    ui.painter().circle_filled(cell.left_center() + egui::vec2(4.0, 0.0), 3.5, if e.found { pal.good } else { pal.border });
                    let (cell, _) = ui.allocate_exact_size(egui::vec2(110.0, 20.0), Sense::hover());
                    ui.painter().text(cell.left_center(), Align2::LEFT_CENTER, &e.name, font(13.5), if e.found { pal.text } else { pal.subtle });
                    let endings = e.endings.iter().map(|x| format!(".{x}")).collect::<Vec<_>>().join(" ");
                    // (The endings first, so they stand under each other; where it comes from after them.)
                    let line = match e.from {
                        EditorFrom::Image => format!("{endings}  ·  built in"),
                        EditorFrom::Own => format!("{endings}  ·  your own build in {data}/editors/{}", e.folder),
                        // (A server older than plan 026 says only whether it was found.)
                        EditorFrom::Missing if e.found => format!("{endings}  ·  installed"),
                        EditorFrom::Missing => format!("{endings}  ·  not installed"),
                    };
                    // (Two points down, so its first line stands on the name's line.)
                    ui.vertical(|ui| {
                        ui.add_space(2.0);
                        ui.add(egui::Label::new(RichText::new(line).font(font(12.5)).color(if e.found { pal.subtle } else { pal.faint })).wrap());
                    });
                });
            }
            ui.add_space(10.0);
            if soft_button(ui, "Check again", None, &pal, false).on_hover_text("After putting an editor's files in place").clicked() {
                again = true;
            }
        });
        ui.add_space(10.0);
        card(ui, &pal, |ui| {
            ui.set_min_width(ui.available_width());
            caption(ui, "Custom builds", &pal);
            ui.add_space(4.0);
            // (The folders by their names, as the server looks for them: lower case.)
            let folders = editors.iter().map(|e| e.folder.as_str()).collect::<Vec<_>>();
            let folders = match folders.split_last() {
                Some((last, rest)) if !rest.is_empty() => format!("{} or {last}", rest.join(", ")),
                _ => folders.join(""),
            };
            small(ui, &format!("To use another build of an editor, unpack its web zip into its folder in {data}/editors ({folders}), so that its index.html is right there. Check again, and it is used instead of the one that comes with Fileflop."), &pal);
            ui.add_space(8.0);
            ui.horizontal_top(|ui| {
                let (cell, _) = ui.allocate_exact_size(egui::vec2(18.0, 18.0), Sense::hover());
                icons::draw(ui.painter(), Rect::from_min_size(cell.min, egui::vec2(16.0, 16.0)), Icon::Lock, pal.subtle);
                ui.add(egui::Label::new(RichText::new(format!("An editor runs on Fileflop's own address with the rights of whoever uses it, so put only builds you trust in {data}/editors: whoever can write there can act as anyone signed in.")).font(font(12.5)).color(pal.subtle)).wrap());
            });
        });
        if again {
            self.get("/api/state".into(), |app, r: Result<State, String>| {
                if let (Ok(s), Some(now)) = (r, app.state.as_mut()) {
                    now.editors = s.editors;
                }
            });
        }
    }
}
