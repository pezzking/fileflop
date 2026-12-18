//! Which rows the side list shows: the card "Side list" of the control panel's "View defaults" (what everyone
//! follows) and of My settings (what this person chose). A hidden row is only hidden: its page works, and My
//! settings lists it with a way to open it. The rule for who follows what: `fileflop_shared::start`.

use crate::app::{Action, FileflopApp, Place};
use crate::icons::Icon;
use crate::lang::t;
use crate::widgets::*;
use eframe::egui::Ui;
use fileflop_shared::order;
use fileflop_shared::start::{self, Start};
use std::collections::BTreeSet;

/// One switch per row; the answer is the row's id and whether it is to be shown. (Each name is one whole literal.)
fn switches(ui: &mut Ui, hidden: &BTreeSet<String>, app: &FileflopApp) -> Option<(String, bool)> {
    let pal = app.pal;
    let mut out = None;
    let rows: [(&str, Option<bool>); 9] = [
        (order::PHOTOS, switch_row(ui, t("Photos"), !hidden.contains(order::PHOTOS), &pal)),
        (order::RECENT, switch_row(ui, t("Recent"), !hidden.contains(order::RECENT), &pal)),
        (order::STARRED, switch_row(ui, t("Starred"), !hidden.contains(order::STARRED), &pal)),
        (order::SHARED, switch_row(ui, t("Shared by me"), !hidden.contains(order::SHARED), &pal)),
        (order::TRASH, switch_row(ui, t("Trash"), !hidden.contains(order::TRASH), &pal)),
        (order::PART_SHARED, switch_row(ui, t("Shared with me"), !hidden.contains(order::PART_SHARED), &pal)),
        (order::PART_COLLECTIONS, switch_row(ui, t("Collections"), !hidden.contains(order::PART_COLLECTIONS), &pal)),
        (order::PART_FOLDERS, switch_row(ui, t("Folders"), !hidden.contains(order::PART_FOLDERS), &pal)),
        (start::PADS, if app.side_row_possible(start::PADS) { switch_row(ui, t("Scratchpad"), !hidden.contains(start::PADS), &pal) } else { None }),
    ];
    for (id, pick) in rows {
        if let Some(on) = pick {
            out = Some((id.to_string(), on));
        }
    }
    out
}

impl FileflopApp {
    /// The control panel: the rows everyone starts with.
    pub fn side_defaults_card(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let now = self.server_settings().start;
        let mut next = now.clone();
        card(ui, &pal, |ui| {
            ui.set_min_width(ui.available_width());
            caption(ui, t("Side list"), &pal);
            ui.add_space(4.0);
            small(ui, t("The rows under the places. People can switch each one for themselves."), &pal);
            ui.add_space(6.0);
            // (A switch is drawn for every row, so a row the server has switched off is drawn too: it stays away from the list.)
            if let Some((id, shown)) = switches(ui, &now.side_hidden, self) {
                if shown {
                    next.side_hidden.remove(&id);
                } else {
                    next.side_hidden.insert(id);
                }
            }
        });
        if next != now {
            self.set_start(next, false);
        }
    }

    /// My settings: the rows this person wants, and the way to open each hidden one.
    pub fn side_list_card(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let defaults = self.server_settings().start;
        let mine = self.settings.side_hidden.clone();
        let own_rows = self.settings.own.as_ref().is_some_and(|o| o.iter().any(|g| start::is_row_group(g)));
        card(ui, &pal, |ui| {
            ui.set_min_width(ui.available_width());
            caption(ui, t("Side list"), &pal);
            ui.add_space(4.0);
            small(ui, t("Choose which rows the side list shows. A row you hide still works: open it from here."), &pal);
            ui.add_space(6.0);
            if let Some((id, shown)) = switches(ui, &mine, self) {
                self.side_row_set(&id, shown);
            }
            // Hidden, with a way to open them.
            let hidden: Vec<(&str, Place)> = [
                (order::PHOTOS, Place::Photos),
                (order::RECENT, Place::Recent),
                (order::STARRED, Place::Starred),
                (order::SHARED, Place::Shared),
                (order::TRASH, Place::Trash),
                (start::PADS, Place::Pads),
            ]
            .into_iter()
            .filter(|(id, _)| mine.contains(*id) && self.side_row_possible(id))
            .collect();
            if !hidden.is_empty() {
                ui.add_space(8.0);
                small(ui, t("Hidden now. Open one:"), &pal);
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    for (id, place) in hidden {
                        let (label, icon) = match id {
                            order::PHOTOS => (t("Photos"), Icon::Picture),
                            order::RECENT => (t("Recent"), Icon::Clock),
                            order::STARRED => (t("Starred"), Icon::Star),
                            order::SHARED => (t("Shared by me"), Icon::Link),
                            order::TRASH => (t("Trash"), Icon::Trash),
                            _ => (t("Scratchpad"), Icon::Pencil),
                        };
                        if soft_button(ui, label, Some(icon), &pal, false).clicked() {
                            self.actions.push(Action::Go(place));
                        }
                    }
                });
            }
            ui.add_space(8.0);
            if !own_rows && mine == defaults.side_hidden {
                small(ui, t("You follow what your admin chose."), &pal);
            } else {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    small(ui, t("These are your own choices."), &pal);
                    if soft_button(ui, t("Back to the defaults"), Some(Icon::Restore), &pal, false).clicked() {
                        self.side_rows_to_defaults(&defaults);
                    }
                });
            }
        });
    }

    /// The person follows the admin for every row again.
    fn side_rows_to_defaults(&mut self, defaults: &Start) {
        for p in [&mut self.settings, &mut self.given] {
            p.side_hidden = defaults.side_hidden.clone();
            if let Some(own) = &mut p.own {
                own.retain(|g| !start::is_row_group(g));
            }
        }
        self.save_settings();
        self.toast(t("The side list follows the defaults"));
    }
}
