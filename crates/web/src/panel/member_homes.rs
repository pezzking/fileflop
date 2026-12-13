//! The switch "My files for members" on the Features page: whether people who are not admins have their own
//! files. Kept on the server with the accounts (`Accounts::no_member_homes`), refused there for every request
//! on a member's home while it is off; `FILEFLOP_MY_FILES_FOR_MEMBERS` can set it, and then it is locked here.

use crate::app::FileflopApp;
use crate::icons::{self, Icon};
use crate::theme::font;
use crate::widgets::*;
use eframe::egui::{self, RichText, Ui};
use fileflop_shared::api::AdminOp;
use fileflop_shared::env::MY_FILES_FOR_MEMBERS;

const NAME: &str = "My files for members";
const WHAT: &str = "Each person's own space for their files. Admins always keep theirs. Switching it off deletes and moves nothing: switched on again, everything is back.";
const OFF: &str = "Off: members work only in the shared sections and external storage they were given. Their own files stay where they are, but their sharing links and the folders they shared stop working until it is on again.";

impl FileflopApp {
    /// Its own card, under the switches that bind admins too.
    pub fn member_homes_card(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let on = !self.admin.no_member_homes;
        ui.add_space(14.0);
        card(ui, &pal, |ui| {
            ui.set_min_width(ui.available_width());
            match self.admin.env.lock(MY_FILES_FOR_MEMBERS) {
                Some(tip) => {
                    // Set by the environment: how it stands, with the lock, and nothing to press.
                    ui.horizontal(|ui| {
                        ui.add(egui::Label::new(RichText::new(NAME).font(font(14.5)).color(pal.text)).truncate());
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let (r, _) = ui.allocate_exact_size(egui::vec2(14.0, 20.0), egui::Sense::hover());
                            icons::draw(ui.painter(), egui::Rect::from_center_size(r.center(), egui::vec2(12.0, 12.0)), Icon::Lock, pal.faint);
                            ui.label(RichText::new(if on { "On" } else { "Off" }).font(font(13.5)).color(pal.subtle));
                        });
                    })
                    .response
                    .on_hover_text(tip);
                }
                None => {
                    if let Some(next) = switch_row(ui, NAME, on, &pal) {
                        self.control_op(AdminOp::SetMemberHomes { on: next }, if next { "Members have My files again" } else { "My files is off for members" });
                    }
                }
            }
            small(ui, WHAT, &pal);
            if !on {
                ui.add(egui::Label::new(RichText::new(OFF).font(font(12.5)).color(pal.danger)).wrap());
            }
            if self.admin.env.locked(MY_FILES_FOR_MEMBERS) {
                ui.add_space(6.0);
                env_line(ui, &pal);
            }
        });
    }
}
