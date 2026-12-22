//! The control panel's page of whole features: sharing links, the Scratchpad, comments, uploading folders,
//! editing in the browser, looking for a newer version, addresses for files and folders, agents working inside
//! documents, each switched on or off for everyone, admins too. The server refuses what is off; the page then hides it.

use crate::lang::{look, t, tl};
use crate::app::FileflopApp;
use crate::icons::Icon;
use crate::widgets::*;
use eframe::egui::{self, Ui};
use fileflop_shared::api::{AdminOp, Features};
use fileflop_shared::env::{ADDRESSES, MEMBERS_ADD_STORAGE, MY_FILES_FOR_MEMBERS};

pub const PAGE: super::Page = super::Page {
    id: "features", title: tl("Features"), line: tl("Switch whole features on or off. Off means off for everyone, admins too; nothing made with it is deleted."), icon: Icon::Gear, draw: FileflopApp::features_page,
    kind: super::Kind::Cards,
    words: &[
        (tl("For everyone"), &[tl("Sharing links"), tl("Scratchpad"), tl("Comments"), tl("Folder upload"), tl("Editing in the browser"), tl("Update check"), tl("Addresses for files and folders"), tl("Agents work inside documents")]),
        (tl("For members"), &[tl("My files for members"), tl("Members may add external storage")]),
    ],
    env: &[(tl("For everyone"), &[ADDRESSES]), (tl("For members"), &[MY_FILES_FOR_MEMBERS, MEMBERS_ADD_STORAGE])],
    tag: None,
    unsaved: None,
};

/// Each switch: its name, what it is, and what happens while it is off.
const SWITCHES: [(&str, &str, &str); 8] = [
    (tl("Sharing links"), tl("Links anyone can use to download a file or folder, without signing in."), tl("Off: no new links are made, and the links there are stop working. None is deleted: they work again when it is on.")),
    (tl("Scratchpad"), tl("Notes people keep and edit in Fileflop, with their history."), tl("Off: nobody can open or make pads. The pads are kept.")),
    (tl("Comments"), tl("What people write about files and folders."), tl("Off: comments are neither shown nor written. They are kept.")),
    (tl("Folder upload"), tl("Choosing a whole folder on the computer and uploading it with what is inside."), tl("Off: files can still be uploaded, one or many at a time.")),
    (tl("Editing in the browser"), tl("\"Edit in …\" for office files and PDFs, in the editors that come with Fileflop."), tl("Off: files can't be opened in an editor here. Downloading them still works.")),
    (tl("Update check"), tl("Once a day Fileflop asks ghcr.io for the newest version. Nothing about this Fileflop is sent."), tl("Off: nothing is asked, and the newest version is not known.")),
    (tl("Addresses for files and folders"), tl("Each folder, file and screen has its own address in the browser: back and forward work, and an address can be sent to someone who may see it."), tl("Off: the address stays the same everywhere, and addresses opened lead to the start.")),
    (tl("Agents work inside documents"), tl("Agents read and change Word, Excel, PowerPoint and PDF files from inside, as the person whose key they have. The version of before goes to the trash."), tl("Off: agents only get the text of these files, and can still download and add whole ones.")),
];

/// The switches' names, in the order of the page (for the start page).
pub const SWITCH_NAMES: [&str; 8] = [SWITCHES[0].0, SWITCHES[1].0, SWITCHES[2].0, SWITCHES[3].0, SWITCHES[4].0, SWITCHES[5].0, SWITCHES[6].0, SWITCHES[7].0];

/// What is said after a switch: which feature, and how it stands now.
const SAID: [(&str, &str); 8] = [
    (tl("Sharing links are on"), tl("Sharing links are off")),
    (tl("The Scratchpad is on"), tl("The Scratchpad is off")),
    (tl("Comments are on"), tl("Comments are off")),
    (tl("Folder upload is on"), tl("Folder upload is off")),
    (tl("Editing in the browser is on"), tl("Editing in the browser is off")),
    (tl("Update check is on"), tl("Update check is off")),
    (tl("Addresses for files and folders are on"), tl("Addresses for files and folders are off")),
    (tl("Agents work inside documents: on"), tl("Agents work inside documents: off")),
];

fn get(f: &Features, i: usize) -> bool {
    [f.sharing, f.pads, f.comments, f.folder_uploads, f.editing, f.updates, f.addresses, f.agent_documents][i]
}

fn set(f: &mut Features, i: usize, on: bool) {
    *[&mut f.sharing, &mut f.pads, &mut f.comments, &mut f.folder_uploads, &mut f.editing, &mut f.updates, &mut f.addresses, &mut f.agent_documents][i] = on;
}

/// The switches also drawn on a page of their own (the same switch, the same state): sharing links and
/// editing in the browser.
pub const SHARING: usize = 0;
pub const EDITING: usize = 4;
/// The switch the environment can set (`FILEFLOP_ADDRESSES`): shown locked then.
const ADDRESSES_SWITCH: usize = 6;

impl FileflopApp {
    fn features_page(&mut self, ui: &mut Ui) {
        super::panel_cards(ui, self, |app, ui| app.features_card(ui), |app, ui| app.member_homes_card(ui));
    }

    /// The switches that bind admins too.
    fn features_card(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        card(ui, &pal, |ui| {
            ui.set_min_width(ui.available_width());
            caption(ui, t("For everyone"), &pal);
            ui.add_space(4.0);
            small(ui, t("While off, Fileflop refuses it and hides its buttons."), &pal);
            for (n, i) in (0..SWITCHES.len()).enumerate() {
                ui.add_space(10.0);
                if n > 0 {
                    ui.painter().hline(ui.max_rect().x_range(), ui.cursor().min.y - 5.0, egui::Stroke::new(1.0, pal.border));
                }
                self.feature_switch(ui, i, true);
            }
        });
    }

    /// One feature's switch: its name and On / Off, what it is (`with_what`), and, while it is off, what
    /// that means.
    pub fn feature_switch(&mut self, ui: &mut Ui, i: usize, with_what: bool) {
        let pal = self.pal;
        let now = self.features();
        let on = get(&now, i);
        let (name, what, off) = SWITCHES[i];
        let lock = if i == ADDRESSES_SWITCH { self.admin.env.lock(ADDRESSES) } else { None };
        if let Some(tip) = lock {
            locked_switch_row(ui, look(name), on, set_var(&self.admin.env, ADDRESSES), &tip, &pal);
        } else if let Some(next_on) = switch_row(ui, look(name), on, &pal) {
            let mut next = now.clone();
            set(&mut next, i, next_on);
            self.control_op(AdminOp::SetFeatures(next), look(if next_on { SAID[i].0 } else { SAID[i].1 }));
        }
        if with_what {
            small(ui, look(what), &pal);
        }
        if !on {
            // (Off is an ordinary choice: quiet, not red.)
            off_line(ui, look(off), &pal);
        }
    }
}
