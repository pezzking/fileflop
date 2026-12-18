//! The editors' cards of "Previews and editors" ("Edit in …", plans 002 and 026): which are there and where
//! they come from (with Fileflop, or an admin's own build), how to use another build, and what that means.

use crate::app::FileflopApp;
use crate::lang::{t, tf};
use crate::icons::{self, Icon};
use crate::theme::font;
use crate::widgets::*;
use eframe::egui::{self, Align2, Rect, RichText, Sense, Ui};
use fileflop_shared::api::{EditorFrom, EditorInfo, State};

impl FileflopApp {
    /// Asks the server again which editors are there (after putting a build in place).
    pub(super) fn check_editors_again(&mut self) {
        self.get("/api/state".into(), |app, r: Result<State, String>| {
            if let (Ok(s), Some(now)) = (r, app.state.as_mut()) {
                now.editors = s.editors;
            }
        });
    }

    /// The switch, and each editor: whether it is there, and where it comes from.
    pub(super) fn editors_card(&mut self, ui: &mut Ui, editors: &[EditorInfo], data: &str, again: &mut bool) {
        let pal = self.pal;
        card(ui, &pal, |ui| {
            ui.set_min_width(ui.available_width());
            caption(ui, t("Office editors"), &pal);
            ui.add_space(4.0);
            self.feature_switch(ui, super::features::EDITING, false);
            ui.add_space(4.0);
            small(ui, t("Supported files get \"Edit in\" in their menu. The editor opens in a new tab and saves back here."), &pal);
            ui.add_space(6.0);
            for e in editors {
                ui.horizontal(|ui| {
                    ui.set_min_height(28.0);
                    ui.spacing_mut().item_spacing.x = 0.0;
                    let (cell, _) = ui.allocate_exact_size(egui::vec2(16.0, 20.0), Sense::hover());
                    ui.painter().circle_filled(cell.left_center() + egui::vec2(4.0, 0.0), 3.5, if e.found { pal.good } else { pal.border });
                    let (cell, _) = ui.allocate_exact_size(egui::vec2(104.0, 20.0), Sense::hover());
                    ui.painter().text(cell.left_center(), Align2::LEFT_CENTER, &e.name, font(13.5), if e.found { pal.text } else { pal.subtle });
                    let endings = e.endings.iter().map(|x| format!(".{x}")).collect::<Vec<_>>().join(" ");
                    // Where it comes from, in a column of its own at the right; an own build says where on hover.
                    let (words, good) = match e.from {
                        EditorFrom::Image => (t("Built in"), true),
                        EditorFrom::Own => (t("Custom build"), true),
                        // (A server older than plan 026 says only whether it was found.)
                        EditorFrom::Missing if e.found => (t("Installed"), true),
                        EditorFrom::Missing => (t("Not installed"), false),
                    };
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let shown = status_tag(ui, words, good, &pal);
                        if e.from == EditorFrom::Own {
                            shown.on_hover_text(format!("{data}/editors/{}", e.folder));
                        }
                        ui.add_space(8.0);
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            ui.add(egui::Label::new(RichText::new(endings).font(font(12.5)).color(if e.found { pal.subtle } else { pal.faint })).truncate());
                        });
                    });
                });
            }
            // What the other office files do, by the table of endings and whether LibreOffice can be used (plan
            // 054), so the list above isn't read as more than it is.
            self.office_ways_lines(ui, editors);
            ui.add_space(10.0);
            if soft_button(ui, t("Check again"), None, &pal, false).on_hover_text(t("After putting an editor's files in place")).clicked() {
                *again = true;
            }
        });
    }

    /// Which office files an editor opens as a copy, which are shown in full as a PDF, and which only show a
    /// picture: each line only when it names something.
    fn office_ways_lines(&self, ui: &mut Ui, editors: &[EditorInfo]) {
        use fileflop_shared::endings::{self, Handed};
        let pal = self.pal;
        let libreoffice = self.libreoffice_on();
        let ways = endings::office_ways(libreoffice);
        // Files an editor opens under another kind's name, by editor and kind: "DeckCraft opens .odp and .pptm
        // files as a copy".
        let mut copies: Vec<(&str, &str, Vec<&str>)> = Vec::new();
        for ext in &ways.editor {
            let x = endings::of_ext(ext);
            let (Some(folder), Handed::Named(to) | Handed::Made(to)) = (x.editor, x.handed) else { continue };
            if !editors.iter().any(|e| e.folder == folder && e.found) {
                continue;
            }
            match copies.iter_mut().find(|c| c.0 == folder && c.1 == to) {
                Some(c) => c.2.push(ext),
                None => copies.push((folder, to, vec![ext])),
            }
        }
        for (folder, to, kinds) in copies {
            let name = editors.iter().find(|e| e.folder == folder).map(|e| e.name.as_str()).unwrap_or(folder);
            ui.add_space(6.0);
            small(ui, &tf("{editor} opens {kinds} files as a copy: saving writes a .{to} beside the original, which stays as it is.", &[("editor", &name), ("kinds", &endings::listed(&kinds)), ("to", &to)]), &pal);
        }
        if !ways.as_pdf.is_empty() {
            ui.add_space(6.0);
            small(ui, &tf("{kinds} files are shown in full, as a PDF that LibreOffice makes of them.", &[("kinds", &endings::listed(&ways.as_pdf))]), &pal);
        }
        if !ways.picture.is_empty() {
            ui.add_space(6.0);
            small(ui, &tf("{kinds} files only show a picture of their first page when one can be made, and can be downloaded.", &[("kinds", &endings::listed(&ways.picture))]), &pal);
            if !libreoffice {
                small(ui, t("With LibreOffice installed and on, more of them open in full."), &pal);
            }
        }
    }

    /// How to use another build of an editor, and what that means.
    pub(super) fn custom_builds_card(&mut self, ui: &mut Ui, editors: &[EditorInfo], data: &str) {
        let pal = self.pal;
        card(ui, &pal, |ui| {
            ui.set_min_width(ui.available_width());
            caption(ui, t("Custom builds"), &pal);
            ui.add_space(4.0);
            // (The folders by their names, as the server looks for them: lower case.)
            let folders = editors.iter().map(|e| e.folder.as_str()).collect::<Vec<_>>();
            let folders = match folders.split_last() {
                Some((last, rest)) if !rest.is_empty() => tf("{others} or {last}", &[("others", &rest.join(", ")), ("last", last)]),
                _ => folders.join(""),
            };
            small(ui, &tf("To use another build of an editor, unpack its web zip into its folder in {data}/editors ({folders}), so that its index.html is right there. Check again, and it is used instead of the one that comes with Fileflop.", &[("data", &data), ("folders", &folders)]), &pal);
            ui.add_space(8.0);
            ui.horizontal_top(|ui| {
                let (cell, _) = ui.allocate_exact_size(egui::vec2(18.0, 18.0), Sense::hover());
                icons::draw(ui.painter(), Rect::from_min_size(cell.min, egui::vec2(16.0, 16.0)), Icon::Lock, pal.subtle);
                ui.add(egui::Label::new(RichText::new(tf("An editor runs on Fileflop's own address with the rights of whoever uses it, so put only builds you trust in {data}/editors: whoever can write there can act as anyone signed in.", &[("data", &data)])).font(font(12.5)).color(pal.subtle)).wrap());
            });
        });
    }
}
