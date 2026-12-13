//! The control panel's page of whole features: sharing links, the Scratchpad, comments, uploading folders,
//! editing in the browser, looking for a newer version, each switched on or off for everyone, admins too. The server refuses what is off; the page then hides it.

use crate::app::FileflopApp;
use crate::icons::Icon;
use crate::theme::font;
use crate::widgets::*;
use eframe::egui::{self, Align, Layout, RichText, Ui};
use fileflop_shared::api::{AdminOp, Features};

pub const PAGE: super::Page = super::Page { id: "features", title: "Features", line: "Switch whole features on or off, for everyone here.", icon: Icon::Gear, draw: FileflopApp::features_page };

/// Each switch: its name, what it is, and what happens while it is off.
const SWITCHES: [(&str, &str, &str); 6] = [
    ("Sharing links", "Links anyone can use to download a file or folder, without signing in.", "Off: no new links are made, and the links there are stop working. None is deleted: they work again when it is on."),
    ("Scratchpad", "Notes people keep and edit in Fileflop, with their history.", "Off: nobody can open or make pads. The pads are kept."),
    ("Comments", "What people write about files and folders.", "Off: comments are neither shown nor written. They are kept."),
    ("Uploading folders", "Choosing a whole folder on the computer and uploading it with what is inside.", "Off: files can still be uploaded, one or many at a time."),
    ("Editing in the browser", "\"Edit in …\" for office files and PDFs, in the editors that come with Fileflop.", "Off: files can't be opened in an editor here. Downloading them still works."),
    ("Looking for a newer version", "Once a day Fileflop asks the registry its image comes from (ghcr.io) which versions there are. Nothing about this Fileflop is sent. Admins see the answer in My settings.", "Off: nothing is asked, and the newest version is not known."),
];

/// What is said after a switch: which feature, and how it stands now.
const SAID: [(&str, &str); 6] = [
    ("Sharing links are on", "Sharing links are off"),
    ("The Scratchpad is on", "The Scratchpad is off"),
    ("Comments are on", "Comments are off"),
    ("Uploading folders is on", "Uploading folders is off"),
    ("Editing in the browser is on", "Editing in the browser is off"),
    ("Looking for a newer version is on", "Looking for a newer version is off"),
];

fn get(f: &Features, i: usize) -> bool {
    [f.sharing, f.pads, f.comments, f.folder_uploads, f.editing, f.updates][i]
}

fn set(f: &mut Features, i: usize, on: bool) {
    *[&mut f.sharing, &mut f.pads, &mut f.comments, &mut f.folder_uploads, &mut f.editing, &mut f.updates][i] = on;
}

impl FileflopApp {
    fn features_page(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let now = self.features();
        let mut changed = None;
        card(ui, &pal, |ui| {
            ui.set_min_width(ui.available_width());
            caption(ui, "Features", &pal);
            ui.add_space(4.0);
            small(ui, "A feature that is off is off for everyone, admins too: Fileflop refuses it and hides its buttons. What people made with it is kept.", &pal);
            for (i, (name, what, off)) in SWITCHES.iter().enumerate() {
                let on = get(&now, i);
                ui.add_space(8.0);
                if i > 0 {
                    ui.painter().hline(ui.max_rect().x_range(), ui.cursor().min.y - 4.0, egui::Stroke::new(1.0, pal.border));
                }
                ui.horizontal(|ui| {
                    ui.label(RichText::new(*name).font(font(14.5)).color(pal.text));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if let Some(pick) = segmented(ui, &[("off", "Off"), ("on", "On")], if on { "on" } else { "off" }, &pal) {
                            changed = Some((i, pick == "on"));
                        }
                    });
                });
                small(ui, what, &pal);
                ui.label(RichText::new(*off).font(font(12.5)).color(if on { pal.faint } else { pal.danger }));
            }
        });
        if let Some((i, on)) = changed {
            let mut next = now.clone();
            set(&mut next, i, on);
            if next != now {
                self.control_op(AdminOp::SetFeatures(next), if on { SAID[i].0 } else { SAID[i].1 });
            }
        }
    }
}
