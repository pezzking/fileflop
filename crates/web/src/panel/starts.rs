//! The control panel's page of how files are shown to people who haven't chosen it themselves: the details
//! panel, list or tiles, the order, the columns, hidden files, the sidebar. Each is kept as soon as it is
//! pressed. Who follows them: `fileflop_shared::start`.

use crate::lang::{t, tl};
use crate::app::{Dialog, FileflopApp};
use crate::icons::Icon;
use crate::widgets::*;
use eframe::egui::Ui;
use fileflop_shared::api::AdminOp;
use fileflop_shared::model::SortKey;
use fileflop_shared::start::Start;

pub const PAGE: super::Page = super::Page {
    id: "starts", title: tl("View defaults"), line: tl("How files are shown to people until they choose for themselves."), icon: Icon::Columns, draw: FileflopApp::starts_page,
    kind: super::Kind::Cards,
    words: &[
        (tl("Files"), &[tl("Details panel"), tl("Show files as"), tl("Sort by"), tl("Columns of the list"), tl("Hidden files"), tl("Sidebar")]),
        (tl("Side list"), &[tl("Photos"), tl("Recent"), tl("Starred"), tl("Shared by me"), tl("Trash"), tl("Shared with me"), tl("Collections"), tl("Folders"), tl("Scratchpad")]),
        (tl("Who follows these"), &[tl("Use for everyone now…")]),
    ],
    env: &[],
    tag: None,
    unsaved: None,
};

impl FileflopApp {
    fn starts_page(&mut self, ui: &mut Ui) {
        super::panel_cards(
            ui,
            self,
            |app, ui| {
                app.starts_card(ui);
                ui.add_space(10.0);
                app.side_defaults_card(ui);
            },
            |app, ui| app.starts_everyone_card(ui),
        );
    }

    fn starts_card(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let now = self.server_settings().start;
        let mut next = now.clone();
        card(ui, &pal, |ui| {
            ui.set_min_width(ui.available_width());
            caption(ui, t("Files"), &pal);
            ui.add_space(6.0);
            let head = |ui: &mut Ui, text: &str| {
                small(ui, text, &pal);
                ui.add_space(4.0);
            };
            head(ui, t("Details panel"));
            let is = if !now.details { "off" } else if now.details_auto { "auto" } else { "on" };
            if let Some(k) = segmented(ui, &[("on", t("Always shown")), ("auto", t("When something is selected")), ("off", t("Hidden"))], is, &pal) {
                (next.details, next.details_auto) = (k != "off", k != "on");
            }
            ui.add_space(12.0);
            head(ui, t("Show files as"));
            let is = if now.columns { "columns" } else if now.grid { "tiles" } else { "list" };
            if let Some(k) = segmented(ui, &[("list", t("List")), ("tiles", t("Tiles")), ("columns", t("Columns"))], is, &pal) {
                (next.grid, next.columns) = (k == "tiles", k == "columns");
            }
            ui.add_space(12.0);
            head(ui, t("Sort by"));
            let keys = [(SortKey::Name, t("Name")), (SortKey::Modified, t("Changed")), (SortKey::Size, t("Size")), (SortKey::Kind, t("Type"))];
            let is = keys.iter().find(|(k, _)| *k == now.sort_key).map(|k| k.1).unwrap_or("");
            if let Some(k) = segmented(ui, &keys.map(|(_, l)| (l, l)), is, &pal) {
                next.sort_key = keys.iter().find(|(_, l)| *l == k).map(|k| k.0).unwrap_or(now.sort_key);
            }
            ui.add_space(4.0);
            if let Some(k) = segmented(ui, &[("up", t("A to Z, small or old first")), ("down", t("Z to A, big or new first"))], if now.sort_ascending { "up" } else { "down" }, &pal) {
                next.sort_ascending = k == "up";
            }
            ui.add_space(12.0);
            head(ui, t("Columns of the list"));
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 16.0;
                ui.checkbox(&mut next.col_size, t("Size"));
                ui.checkbox(&mut next.col_kind, t("Type"));
                ui.checkbox(&mut next.col_ending, t("Ending"));
                ui.checkbox(&mut next.col_changed, t("Changed"));
                ui.checkbox(&mut next.col_rating, t("Rating"));
                ui.checkbox(&mut next.col_created, t("Created"));
                ui.checkbox(&mut next.col_made_by, t("Created by"));
                ui.checkbox(&mut next.col_changed_by, t("Changed by"));
                ui.checkbox(&mut next.col_tags, t("Tags"));
            });
            ui.add_space(8.0);
            if let Some(on) = switch_row(ui, t("Hidden files"), now.show_hidden, &pal) {
                next.show_hidden = on;
            }
            small(ui, t("Files whose names start with a dot."), &pal);
            ui.add_space(6.0);
            if let Some(on) = switch_row(ui, t("Sidebar"), now.side, &pal) {
                next.side = on;
            }
        });
        if next != now {
            self.set_start(next, false);
        }
    }

    fn starts_everyone_card(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        card(ui, &pal, |ui| {
            ui.set_min_width(ui.available_width());
            caption(ui, t("Who follows these"), &pal);
            ui.add_space(4.0);
            small(ui, t("New people, and everyone who hasn't changed that setting themselves. Someone who hides the details panel keeps it hidden, and still follows the other defaults."), &pal);
            ui.add_space(8.0);
            small(ui, t("You can also put everyone on these defaults at once, you too. They can still change them afterwards."), &pal);
            ui.add_space(8.0);
            if soft_button(ui, t("Use for everyone now…"), Some(Icon::People), &pal, false).clicked() {
                self.dialog = Some(Dialog::StartForEveryone);
            }
            ui.add_space(10.0);
            small(ui, t("The default theme is on the Branding page."), &pal);
        });
    }

    pub fn set_start(&mut self, start: Start, everyone: bool) {
        // (Shown at once; the server's answer brings the rest.)
        if let Some(s) = &mut self.state {
            s.server.start = start.clone();
        }
        self.control_op(AdminOp::SetStart { start, everyone }, if everyone { t("Everyone follows the defaults now") } else { t("Default saved") });
    }
}
