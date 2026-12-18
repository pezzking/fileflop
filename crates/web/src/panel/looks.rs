//! The control panel's page of this Fileflop's name and looks: the name on the sign-in page and at the
//! head of the side list, a picture of its own, the theme of people who haven't chosen one, and the icon of the
//! browser's tab (plan 050).

use crate::lang::{t, tf, tl};
use crate::app::FileflopApp;
use crate::icons::Icon;
use crate::theme::{display, font};
use crate::widgets::*;
use eframe::egui::{self, RichText, Sense, Ui};
use eframe::egui::{Color32, CornerRadius, Stroke, StrokeKind};
use fileflop_shared::api::{AdminOp, Looks, MOST_PICTURE};
use fileflop_shared::env::TAB_ICON;
use fileflop_shared::meta::{valid_name, DEFAULT_NAME, MOST_NAME, TAB_ICONS};
use std::sync::{Arc, Mutex};

pub const PAGE: super::Page = super::Page {
    id: "looks", title: tl("Branding"), line: tl("The name, logo and default theme people see, also on the sign-in page."), icon: Icon::Palette, draw: FileflopApp::looks_page,
    kind: super::Kind::Cards,
    words: &[(tl("Name"), &[tl("Reset to default")]), (tl("Logo"), &[tl("Upload logo…")]), (tl("Default theme"), &[]), (tl("Tab icon"), &[tl("Favicon")])],
    env: &[(tl("Tab icon"), &[TAB_ICON])],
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
        super::panel_cards(
            ui,
            &mut ctx,
            |(app, op), ui| {
                app.name_and_logo_card(ui, &looks, &typed, op);
                ui.add_space(10.0);
                app.tab_icon_card(ui, &looks, op);
            },
            |(app, op), ui| app.default_theme_card(ui, &looks, op),
        );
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

    /// The icon of the browser's tab: each choice on a light and on a dark tab, the one handed out now ringed;
    /// a click saves. Set by the environment: the choice shown locked.
    fn tab_icon_card(&mut self, ui: &mut Ui, looks: &Looks, op: &mut Op) {
        let pal = self.pal;
        let lock = self.admin.env.lock(TAB_ICON);
        card(ui, &pal, |ui| {
            ui.set_min_width(ui.available_width());
            caption(ui, t("Tab icon"), &pal);
            ui.add_space(4.0);
            small(ui, t("Shown in the browser's tab and bookmarks, also on the sign-in page."), &pal);
            ui.add_space(8.0);
            let now = if looks.tab_icon.is_empty() { TAB_ICONS[0] } else { looks.tab_icon.as_str() };
            if let Some(tip) = &lock {
                locked_field(ui, "", tab_icon_name(now), false, set_var(&self.admin.env, TAB_ICON), tip, &pal);
                ui.add_space(8.0);
            }
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
                for &choice in TAB_ICONS.iter().filter(|c| **c != "logo" || looks.picture > 0) {
                    if self.tab_icon_choice(ui, choice, choice == now, lock.is_none()) && choice != now {
                        *op = Some((AdminOp::SetTabIcon { icon: choice.to_string() }, t("Tab icon saved")));
                    }
                }
            });
        });
    }

    /// One choice: its icon at 32 points on a light tab and on a dark one, its name under them. True when clicked.
    fn tab_icon_choice(&self, ui: &mut Ui, choice: &str, on: bool, may: bool) -> bool {
        let pal = self.pal;
        let (rect, resp) = ui.allocate_exact_size(egui::vec2(104.0, 82.0), if may { Sense::click() } else { Sense::hover() });
        let fill = if on { pal.accent_soft } else if may && resp.hovered() { pal.hover } else { pal.raised };
        ui.painter().rect(rect, CornerRadius::same(10), fill, Stroke::new(if on { 1.5 } else { 1.0 }, if on { pal.accent } else { pal.border }), StrokeKind::Inside);
        // Two tabs side by side, as a browser draws them in a light and a dark window (not the theme's colours:
        // they stand for the browser's).
        let tabs = egui::Rect::from_min_size(rect.min + egui::vec2(8.0, 8.0), egui::vec2(rect.width() - 16.0, 44.0));
        let half = (tabs.width() - 4.0) / 2.0;
        for (i, back) in [Color32::from_rgb(0xEE, 0xF0, 0xF3), Color32::from_rgb(0x2E, 0x30, 0x36)].into_iter().enumerate() {
            let tab = egui::Rect::from_min_size(tabs.min + egui::vec2(i as f32 * (half + 4.0), 0.0), egui::vec2(half, tabs.height()));
            ui.painter().rect_filled(tab, CornerRadius { nw: 7, ne: 7, sw: 0, se: 0 }, back);
            let icon = egui::Rect::from_center_size(tab.center(), egui::vec2(32.0, 32.0));
            if choice == "logo" {
                egui::Image::new(&self.logo).paint_at(ui, self.logo_in(icon));
            } else {
                let tex = tab_texture(ui.ctx(), choice);
                egui::Image::new(&tex).paint_at(ui, icon);
            }
        }
        let name = egui::pos2(rect.center().x, tabs.max.y + 14.0);
        let g = elided(ui.painter(), tab_icon_name(choice), font(12.5), pal.text, rect.width() - 12.0);
        ui.painter().galley(name - egui::vec2(g.size().x / 2.0, g.size().y / 2.0), g, pal.text);
        let resp = if may { resp.on_hover_cursor(egui::CursorIcon::PointingHand) } else { resp };
        resp.clicked()
    }
}

/// A tab icon's name on screen.
fn tab_icon_name(choice: &str) -> &'static str {
    match choice {
        "dark" => t("Dark"),
        "white" => t("White"),
        "plain" => t("No tile"),
        "folder" => t("Classic"),
        "logo" => t("Logo"),
        _ => t("Orange"),
    }
}

/// The picture of a built-in tab icon (64 pixels, drawn at 32 points), made once.
fn tab_texture(ctx: &egui::Context, choice: &str) -> egui::TextureHandle {
    let id = egui::Id::unique(("tab-icon", choice.to_string()));
    if let Some(t) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(id)) {
        return t;
    }
    let bytes: &[u8] = match choice {
        "dark" => include_bytes!("../../../../assets/brand/tab/dark-64.png"),
        "white" => include_bytes!("../../../../assets/brand/tab/white-64.png"),
        "plain" => include_bytes!("../../../../assets/brand/tab/plain-64.png"),
        "folder" => include_bytes!("../../../../assets/brand/tab/folder-64.png"),
        _ => include_bytes!("../../../../assets/brand/tab/orange-64.png"),
    };
    let image = match image::load_from_memory_with_format(bytes, image::ImageFormat::Png) {
        Ok(img) => {
            let img = img.to_rgba8();
            egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw())
        }
        Err(_) => egui::ColorImage::new([1, 1], vec![Color32::TRANSPARENT]),
    };
    let tex = ctx.load_texture(format!("tab-icon-{choice}"), image, egui::TextureOptions::LINEAR);
    ctx.data_mut(|d| d.insert_temp(id, tex.clone()));
    tex
}
