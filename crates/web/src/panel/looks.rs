//! The control panel's page of this Fileflop's name and looks: the name on the sign-in page and at the
//! head of the side list, a picture of its own, and the theme of people who haven't chosen one.

use crate::lang::{t, tf, tl};
use crate::app::FileflopApp;
use crate::icons::Icon;
use crate::theme::display;
use crate::widgets::*;
use eframe::egui::{self, RichText, Sense, Ui};
use fileflop_shared::api::{AdminOp, Looks, MOST_PICTURE};
use fileflop_shared::meta::{valid_name, DEFAULT_NAME, MOST_NAME};
use std::sync::{Arc, Mutex};

pub const PAGE: super::Page = super::Page {
    id: "looks", title: tl("Branding"), line: tl("The name, logo and default theme people see, also on the sign-in page."), icon: Icon::Palette, draw: FileflopApp::looks_page,
    kind: super::Kind::Cards,
    words: &[(tl("Name"), &[tl("Reset to default")]), (tl("Logo"), &[tl("Upload logo…")]), (tl("Default theme"), &[])],
    env: &[],
    tag: None,
    unsaved: None,
};

/// The name as typed, for the looks it was typed from.
#[derive(Default)]
struct Typed {
    name: String,
    /// The name the server had when typing started; another one from the server starts afresh.
    from: Option<String>,
    error: Option<String>,
}

type Op = Option<(AdminOp, &'static str)>;

impl FileflopApp {
    fn looks_page(&mut self, ui: &mut Ui) {
        let looks = self.site_looks();
        let typed = ui.ctx().data_mut(|d| d.get_temp_mut_or_insert_with(egui::Id::unique("looks-typed"), || Arc::new(Mutex::new(Typed::default()))).clone());
        let mut op: Op = None;
        let mut ctx = (&mut *self, &mut op);
        super::panel_cards(ui, &mut ctx, |(app, op), ui| app.name_and_logo_card(ui, &looks, &typed, op), |(app, op), ui| app.default_theme_card(ui, &looks, op));
        if let Some((op, done)) = op {
            self.control_op(op, done);
        }
    }

    /// The name, and the logo shown beside it.
    fn name_and_logo_card(&mut self, ui: &mut Ui, looks: &Looks, typed: &Arc<Mutex<Typed>>, op: &mut Op) {
        let pal = self.pal;
        let mut typed_now = typed.lock().unwrap();
        if typed_now.from.as_deref() != Some(looks.name.as_str()) {
            *typed_now = Typed { name: looks.name.clone(), from: Some(looks.name.clone()), error: None };
        }
        card(ui, &pal, |ui| {
            ui.set_min_width(ui.available_width());
            caption(ui, t("Name"), &pal);
            ui.add_space(4.0);
            small(ui, &tf("Shown on the sign-in page and at the top of the sidebar. Plain text, 1 to {most} characters.", &[("most", &MOST_NAME)]), &pal);
            ui.add_space(6.0);
            field(ui, "", &mut typed_now.name, false, DEFAULT_NAME, &pal);
            if let Some(e) = &typed_now.error {
                ui.add_space(4.0);
                note(ui, e, true, &pal);
            }
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let unchanged = typed_now.name.trim() == looks.name;
                if ui.add_enabled_ui(!unchanged, |ui| primary_button(ui, t("Save"), None, None)).inner.clicked() {
                    match valid_name(&typed_now.name) {
                        Ok(name) => {
                            typed_now.error = None;
                            *op = Some((AdminOp::SetLooks { name, theme: looks.theme.clone() }, t("Name saved")));
                        }
                        Err(e) => typed_now.error = Some(e),
                    }
                }
                if looks.name != DEFAULT_NAME && soft_button(ui, t("Reset to default"), None, &pal, false).clicked() {
                    *op = Some((AdminOp::SetLooks { name: String::new(), theme: looks.theme.clone() }, t("Name reset")));
                }
            });

            ui.add_space(14.0);
            caption(ui, t("Logo"), &pal);
            ui.add_space(4.0);
            small(ui, &tf("Shown beside the name. PNG or JPEG, at most {kb} KB; scaled to at most 256 pixels wide and high.", &[("kb", &(MOST_PICTURE / 1024))]), &pal);
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(egui::vec2(56.0, 56.0), Sense::hover());
                egui::Image::new(&self.logo).paint_at(ui, self.logo_in(r));
                ui.add_space(8.0);
                ui.vertical(|ui| {
                    ui.label(RichText::new(&looks.name).font(display(18.0)).color(pal.text));
                    small(ui, if looks.picture > 0 { t("Custom logo") } else { t("Default logo") }, &pal);
                });
            });
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if soft_button(ui, t("Upload logo…"), Some(Icon::Upload), &pal, false).clicked() {
                    self.choose_picture();
                }
                if looks.picture > 0 && soft_button(ui, t("Reset to default"), None, &pal, false).clicked() {
                    *op = Some((AdminOp::RemovePicture, t("Logo reset")));
                }
            });
        });
    }

    /// The theme of the sign-in page and of people who haven't chosen one.
    fn default_theme_card(&mut self, ui: &mut Ui, looks: &Looks, op: &mut Op) {
        let pal = self.pal;
        card(ui, &pal, |ui| {
            ui.set_min_width(ui.available_width());
            caption(ui, t("Default theme"), &pal);
            ui.add_space(4.0);
            small(ui, t("Used on the sign-in page and by people who haven't chosen a theme in My settings. Anyone can still choose their own."), &pal);
            ui.add_space(8.0);
            let current = if looks.theme.is_empty() { "auto".to_string() } else { looks.theme.clone() };
            if let Some(pick) = crate::pages::theme_chooser(ui, &current, crate::theme::theme_name("auto"), &pal) {
                if pick != current {
                    let theme = if pick == "auto" { String::new() } else { pick };
                    let name = if looks.name == DEFAULT_NAME { String::new() } else { looks.name.clone() };
                    *op = Some((AdminOp::SetLooks { name, theme }, t("Theme saved")));
                }
            }
        });
    }
}
