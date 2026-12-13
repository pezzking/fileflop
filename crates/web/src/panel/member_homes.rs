//! The card "For members" on the Features page: whether people who are not admins have their own files ("My
//! files"), and whether they may add external storage of their own. Both are kept on the server with the
//! accounts (`Accounts::no_member_homes`, `members_add_storage`) and refused there while off;
//! `FILEFLOP_MY_FILES_FOR_MEMBERS` and `FILEFLOP_MEMBERS_ADD_STORAGE` can set them, and then they are locked here.

use crate::app::FileflopApp;
use crate::icons::{self, Icon};
use crate::theme::{font, Pal};
use crate::widgets::*;
use eframe::egui::{self, RichText, Ui};
use fileflop_shared::api::AdminOp;
use fileflop_shared::env::{MEMBERS_ADD_STORAGE, MY_FILES_FOR_MEMBERS};

const NAME: &str = "My files for members";
const WHAT: &str = "Each person's own space for their files. Admins always keep theirs. Switching it off deletes and moves nothing: switched on again, everything is back.";
const OFF: &str = "Off: members work only in the shared sections and external storage they were given. Their own files stay where they are, but their sharing links and the folders they shared stop working until it is on again.";

const STORAGE_NAME: &str = "Members may add external storage";
const STORAGE_WHAT: &str = "Lets members connect an FTP server, an S3 bucket or an SMB share of their own, in My settings. Admins always can.";
const STORAGE_ON: &str = "On: the server connects to any address a member types, also to computers inside your own network. Allow it only if you trust your members with that.";
const STORAGE_OFF: &str = "Off: only admins add external storage. What a member added before still works for them, so the server still connects there; they can remove it in My settings, an admin on External storage.";

impl FileflopApp {
    /// Its own card, under the switches that bind admins too: what members may have and do.
    pub fn member_homes_card(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let homes = !self.admin.no_member_homes;
        let storage = self.admin.members_add_storage;
        ui.add_space(14.0);
        card(ui, &pal, |ui| {
            ui.set_min_width(ui.available_width());
            caption(ui, "For members", &pal);
            small(ui, "What people who are not admins have and may do.", &pal);
            ui.add_space(10.0);
            if let Some(next) = self.member_switch(ui, NAME, homes, MY_FILES_FOR_MEMBERS, &pal) {
                self.control_op(AdminOp::SetMemberHomes { on: next }, if next { "Members have My files again" } else { "My files is off for members" });
            }
            small(ui, WHAT, &pal);
            if !homes {
                ui.add(egui::Label::new(RichText::new(OFF).font(font(12.5)).color(pal.danger)).wrap());
            }
            ui.add_space(10.0);
            ui.painter().hline(ui.max_rect().x_range(), ui.cursor().min.y - 5.0, egui::Stroke::new(1.0, pal.border));
            if let Some(next) = self.member_switch(ui, STORAGE_NAME, storage, MEMBERS_ADD_STORAGE, &pal) {
                self.control_op(AdminOp::SetMembersAddStorage { on: next }, if next { "Members may add external storage" } else { "Only admins add external storage now" });
            }
            small(ui, STORAGE_WHAT, &pal);
            // (Here the caution is for "on": the server then reaches where a member says.)
            if storage {
                ui.add(egui::Label::new(RichText::new(STORAGE_ON).font(font(12.5)).color(pal.danger)).wrap());
            } else {
                small(ui, STORAGE_OFF, &pal);
            }
            if self.admin.env.locked(MY_FILES_FOR_MEMBERS) || self.admin.env.locked(MEMBERS_ADD_STORAGE) {
                ui.add_space(6.0);
                env_line(ui, &pal);
            }
        });
    }

    /// One switch of the card: pressed, what it should be now. Set by the environment (`var`): how it stands,
    /// with the lock, and nothing to press.
    fn member_switch(&self, ui: &mut Ui, name: &str, on: bool, var: &str, pal: &Pal) -> Option<bool> {
        let Some(tip) = self.admin.env.lock(var) else {
            return switch_row(ui, name, on, pal);
        };
        ui.horizontal(|ui| {
            ui.add(egui::Label::new(RichText::new(name).font(font(14.5)).color(pal.text)).truncate());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let (r, _) = ui.allocate_exact_size(egui::vec2(14.0, 20.0), egui::Sense::hover());
                icons::draw(ui.painter(), egui::Rect::from_center_size(r.center(), egui::vec2(12.0, 12.0)), Icon::Lock, pal.faint);
                ui.label(RichText::new(if on { "On" } else { "Off" }).font(font(13.5)).color(pal.subtle));
            });
        })
        .response
        .on_hover_text(tip);
        None
    }
}
