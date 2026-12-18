//! The control panel's page "Export settings": everything set in the control panel, as two files to download
//! (the server makes them: `crates/server/src/export.rs`). The variables, to move the settings into the
//! server's configuration; and all of it, readable. Nothing is read back: there is no import.

use crate::lang::{t, tl};
use crate::app::FileflopApp;
use crate::icons::Icon;
use crate::net::{self, Body};
use crate::widgets::*;
use eframe::egui::Ui;

pub const PAGE: super::Page = super::Page {
    id: "export", title: tl("Export settings"), line: tl("Everything set in the control panel, as files to download."), icon: Icon::Download, draw: FileflopApp::export_page,
    kind: super::Kind::Cards,
    words: &[
        (tl("Variables for the configuration"), &["fileflop-settings.env", "config.properties", tl("Copy"), tl("Download")]),
        (tl("All settings, readable"), &["fileflop-settings.json", tl("Download")]),
    ],
    env: &[],
    tag: None,
    unsaved: None,
};

const ENV_ADDRESS: &str = "/api/export/env";
const JSON_ADDRESS: &str = "/api/export/json";

impl FileflopApp {
    fn export_page(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        super::panel_cards(ui, self, |app, ui| app.export_env_card(ui), |app, ui| app.export_json_card(ui));
        ui.add_space(14.0);
        super::one_card(ui, |ui| {
            small(ui, t("Left out of both: passwords and keys, files, people's own choices, sharing links, shares, pads, the audit log, API keys, and external storage members added themselves."), &pal);
            ui.add_space(6.0);
            small(ui, t("Nothing is read back from these files here. Each download is noted in the audit log."), &pal);
        });
    }

    fn export_env_card(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        card(ui, &pal, |ui| {
            ui.set_min_width(ui.available_width());
            caption(ui, t("Variables for the configuration"), &pal);
            ui.add_space(4.0);
            small(ui, t("fileflop-settings.env: every setting that has a variable, as FILEFLOP_… lines for a config.properties or env file. A password or key that is set is only a line naming its _FILE variable."), &pal);
            ui.add_space(10.0);
            ui.horizontal_wrapped(|ui| {
                if primary_button(ui, t("Download"), Some(Icon::Download), None).clicked() {
                    net::download(ENV_ADDRESS);
                }
                if soft_button(ui, t("Copy"), Some(Icon::Copy), &pal, false).clicked() {
                    self.send_raw("GET", ENV_ADDRESS.into(), Body::Empty, |app, r| match r {
                        Ok(bytes) => {
                            app.ctx.copy_text(String::from_utf8_lossy(&bytes).into_owned());
                            app.toast(t("Copied. Paste it into your config.properties or env file."));
                        }
                        Err(e) => app.oops(e),
                    });
                }
            });
        });
    }

    fn export_json_card(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        card(ui, &pal, |ui| {
            ui.set_min_width(ui.available_width());
            caption(ui, t("All settings, readable"), &pal);
            ui.add_space(4.0);
            small(ui, t("fileflop-settings.json: everything set here, also what has no variable: features, fields, view defaults, groups, every account's sign-in name, full name, role and rights, and the people named under Who may sign in."), &pal);
            ui.add_space(10.0);
            if primary_button(ui, t("Download"), Some(Icon::Download), None).clicked() {
                net::download(JSON_ADDRESS);
            }
        });
    }
}
