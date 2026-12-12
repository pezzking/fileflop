//! The control panel's page of this Fileflop's name and looks: the name on the sign-in page and at the
//! head of the side list, a picture of its own, and the theme of people who haven't chosen one.

use crate::app::FileflopApp;
use crate::icons::Icon;
use crate::theme::display;
use crate::widgets::*;
use eframe::egui::{self, RichText, Sense, Ui};
use fileflop_shared::api::{AdminOp, MOST_PICTURE};
use fileflop_shared::meta::{valid_name, DEFAULT_NAME, MOST_NAME};
use std::sync::{Arc, Mutex};

pub const PAGE: super::Page = super::Page { id: "looks", title: "Name and looks", line: "What people see of this Fileflop, also before they sign in.", icon: Icon::Palette, draw: FileflopApp::looks_page };

/// The name as typed, for the looks it was typed from.
#[derive(Default)]
struct Typed {
    name: String,
    /// The name the server had when typing started; another one from the server starts afresh.
    from: Option<String>,
    error: Option<String>,
}

impl FileflopApp {
    fn looks_page(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let looks = self.site_looks();
        let typed = ui.ctx().data_mut(|d| d.get_temp_mut_or_insert_with(egui::Id::unique("looks-typed"), || Arc::new(Mutex::new(Typed::default()))).clone());
        let mut t = typed.lock().unwrap();
        if t.from.as_deref() != Some(looks.name.as_str()) {
            *t = Typed { name: looks.name.clone(), from: Some(looks.name.clone()), error: None };
        }
        let mut op = None;

        card(ui, &pal, |ui| {
            ui.set_min_width(ui.available_width());
            caption(ui, "Name", &pal);
            ui.add_space(4.0);
            small(ui, &format!("Shown on the sign-in page and at the top of the side list. Plain text, 1 to {MOST_NAME} characters."), &pal);
            ui.add_space(6.0);
            field(ui, "", &mut t.name, false, DEFAULT_NAME, &pal);
            if let Some(e) = &t.error {
                ui.add_space(4.0);
                note(ui, e, true, &pal);
            }
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let unchanged = t.name.trim() == looks.name;
                if ui.add_enabled_ui(!unchanged, |ui| primary_button(ui, "Save the name", None, None)).inner.clicked() {
                    match valid_name(&t.name) {
                        Ok(name) => {
                            t.error = None;
                            op = Some((AdminOp::SetLooks { name, theme: looks.theme.clone() }, "The name is saved"));
                        }
                        Err(e) => t.error = Some(e),
                    }
                }
                if looks.name != DEFAULT_NAME && soft_button(ui, "Back to Fileflop's own", None, &pal, false).clicked() {
                    op = Some((AdminOp::SetLooks { name: String::new(), theme: looks.theme.clone() }, "The name is Fileflop again"));
                }
            });
        });
        drop(t);
        ui.add_space(10.0);

        card(ui, &pal, |ui| {
            ui.set_min_width(ui.available_width());
            caption(ui, "Picture", &pal);
            ui.add_space(4.0);
            small(ui, &format!("Shown beside the name. A PNG or JPEG file of at most {} KB; Fileflop keeps it at most 256 pixels wide and high.", MOST_PICTURE / 1024), &pal);
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(egui::vec2(56.0, 56.0), Sense::hover());
                egui::Image::new(&self.logo).paint_at(ui, self.logo_in(r));
                ui.add_space(8.0);
                ui.vertical(|ui| {
                    ui.label(RichText::new(&looks.name).font(display(18.0)).color(pal.text));
                    small(ui, if looks.picture > 0 { "Its own picture" } else { "Fileflop's own picture" }, &pal);
                });
            });
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if soft_button(ui, "Choose a picture…", Some(Icon::Upload), &pal, false).clicked() {
                    self.choose_picture();
                }
                if looks.picture > 0 && soft_button(ui, "Back to Fileflop's own", None, &pal, false).clicked() {
                    op = Some((AdminOp::RemovePicture, "Fileflop's own picture is back"));
                }
            });
        });
        ui.add_space(10.0);

        card(ui, &pal, |ui| {
            ui.set_min_width(ui.available_width());
            caption(ui, "Default theme", &pal);
            ui.add_space(4.0);
            small(ui, "The colours of people who haven't chosen a theme in their Settings, and of the sign-in page. Anyone can still choose their own.", &pal);
            ui.add_space(8.0);
            let current = if looks.theme.is_empty() { "auto".to_string() } else { looks.theme.clone() };
            if let Some(pick) = crate::pages::theme_chooser(ui, &current, crate::theme::theme_name("auto"), &pal) {
                if pick != current {
                    let theme = if pick == "auto" { String::new() } else { pick };
                    let name = if looks.name == DEFAULT_NAME { String::new() } else { looks.name.clone() };
                    op = Some((AdminOp::SetLooks { name, theme }, "The theme is saved"));
                }
            }
        });
        if let Some((op, done)) = op {
            self.control_op(op, done);
        }
    }
}
