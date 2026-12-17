//! The control panel's page of the languages (plan 043): which ones people can choose, and the default one, for
//! people who haven't chosen and for the sign-in page. Kept with the accounts on the server
//! (`AdminOp::SetLanguages`); `FILEFLOP_LANGUAGES` and `FILEFLOP_LANGUAGE` set them, and then they are locked here.

use crate::app::FileflopApp;
use crate::icons::Icon;
use crate::lang::{look, t, tl, LANGS};
use crate::widgets::*;
use eframe::egui::{self, Ui};
use fileflop_shared::api::AdminOp;
use fileflop_shared::env::{LANGUAGE, LANGUAGES};

const CHOOSE: &str = tl("Languages people can choose");
const DEFAULT: &str = tl("Default language");

pub const PAGE: super::Page = super::Page {
    id: "languages",
    title: tl("Languages"),
    line: tl("The languages of Fileflop's pages, and the one people start with."),
    icon: Icon::Globe,
    draw: FileflopApp::languages_page,
    kind: super::Kind::Cards,
    words: &[(CHOOSE, &["English", "Nederlands", "Deutsch", "Français", "Español"]), (DEFAULT, &[])],
    env: &[(CHOOSE, &[LANGUAGES]), (DEFAULT, &[LANGUAGE])],
    tag: None,
    unsaved: None,
};

type Op = Option<AdminOp>;

impl FileflopApp {
    fn languages_page(&mut self, ui: &mut Ui) {
        let (available, default) = self.languages();
        let mut op: Op = None;
        let mut ctx = (&mut *self, &mut op);
        super::panel_cards(ui, &mut ctx, |(app, op), ui| app.languages_card(ui, &available, &default, op), |(app, op), ui| app.default_language_card(ui, &available, &default, op));
        if let Some(op) = op {
            self.control_op(op, t("Languages saved"));
        }
    }

    /// A switch for each language.
    fn languages_card(&mut self, ui: &mut Ui, available: &[String], default: &str, op: &mut Op) {
        let pal = self.pal;
        let env = self.admin.env.clone();
        card(ui, &pal, |ui| {
            ui.set_min_width(ui.available_width());
            caption(ui, look(CHOOSE), &pal);
            ui.add_space(4.0);
            env_banner(ui, &env, &[LANGUAGES], &pal);
            small(ui, t("People choose their own in My settings or in the menu under their name. A language switched off is no longer offered: whoever chose it sees the default."), &pal);
            ui.add_space(10.0);
            for (code, name) in LANGS {
                let on = available.iter().any(|a| a == code);
                if let Some(tip) = env.lock(LANGUAGES) {
                    locked_switch_row(ui, name, on, set_var(&env, LANGUAGES), &tip, &pal);
                } else if code == default {
                    // (The default is always there: another default first.)
                    ui.add_enabled_ui(false, |ui| switch_row(ui, name, true, &pal)).response.on_disabled_hover_text(t("The default language can't be switched off. Choose another default first."));
                } else if let Some(next) = ui.push_id(code, |ui| switch_row(ui, name, on, &pal)).inner {
                    let list: Vec<String> = LANGS.iter().map(|(c, _)| c.to_string()).filter(|c| if c == code { next } else { available.contains(c) }).collect();
                    *op = Some(AdminOp::SetLanguages { languages: list, default: default.to_string() });
                }
            }
        });
    }

    /// The default: one of those people can choose.
    fn default_language_card(&mut self, ui: &mut Ui, available: &[String], default: &str, op: &mut Op) {
        let pal = self.pal;
        let env = self.admin.env.clone();
        card(ui, &pal, |ui| {
            ui.set_min_width(ui.available_width());
            caption(ui, look(DEFAULT), &pal);
            ui.add_space(4.0);
            env_banner(ui, &env, &[LANGUAGE], &pal);
            small(ui, t("For people who haven't chosen a language, and for the sign-in page. Anyone can still choose their own."), &pal);
            ui.add_space(8.0);
            match env.lock(LANGUAGE) {
                Some(tip) => {
                    locked_field(ui, "", fileflop_shared::words::own_name(default), false, set_var(&env, LANGUAGE), &tip, &pal);
                }
                None => {
                    for (code, name) in LANGS.iter().filter(|(c, _)| available.iter().any(|a| a == c)) {
                        if choice_row(ui, name, *code == default, &pal) && *code != default {
                            *op = Some(AdminOp::SetLanguages { languages: available.to_vec(), default: code.to_string() });
                        }
                    }
                }
            }
            ui.add_space(12.0);
            ui.painter().hline(ui.max_rect().x_range(), ui.cursor().min.y - 5.0, egui::Stroke::new(1.0, pal.border));
            small(ui, t("Still in English: what the server says (its messages and errors), e-mails, the page a sharing link opens, and the editors."), &pal);
        });
    }
}
