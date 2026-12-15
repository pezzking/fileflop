//! The control panel's page about encryption: whether the server has a key, what a check found in each
//! place (readable, encrypted, of an earlier key, can't be opened), and the work on what is already there:
//! "Encrypt what is here now", "Decrypt everything here", and moving everything to a new key.

use crate::app::FileflopApp;
use crate::icons::Icon;
use crate::theme::font;
use crate::widgets::*;
use eframe::egui::{self, RichText, Ui};
use fileflop_shared::api::AdminOp;
use fileflop_shared::encryption::{EncCounts, EncOp, EncPlace, EncWork, EncryptionInfo, KeyState};
use fileflop_shared::env::ENCRYPT_FILES;
use std::sync::{Arc, Mutex};

pub const PAGE: super::Page = super::Page {
    id: "encryption", title: "Encryption", line: "Keep files unreadable for anyone who gets at the storage.", icon: Icon::Lock, draw: FileflopApp::encryption_page,
    kind: super::Kind::Report,
    words: &[("", &["encryption key", "Check everything", "Encrypt what is here now", "Decrypt everything here", "Move everything to the new key", "Keep a copy of the key"])],
    env: &[("", &[ENCRYPT_FILES, "FILEFLOP_ENCRYPTION_KEY_FILE", "FILEFLOP_ENCRYPTION_OLD_KEY_FILES"])],
    tag: Some(FileflopApp::encryption_tag),
    unsaved: None,
};

/// Asked again after this long; more often while work is going on.
const AGAIN: f64 = 20.0;
const AGAIN_BUSY: f64 = 1.5;

#[derive(Default)]
struct EncView {
    info: Option<EncryptionInfo>,
    at: Option<f64>,
    error: Option<String>,
    /// The place whose button was pressed and waits for a yes (and whether it is to be encrypted).
    sure: Option<(String, bool)>,
    /// The place whose switch was pressed and waits for a yes (and what it is switched to).
    flip: Option<(String, bool)>,
}

fn kept(ui: &Ui) -> Arc<Mutex<EncView>> {
    ui.ctx().data_mut(|d| d.get_temp_mut_or_insert_with(egui::Id::unique("encryption-view"), || Arc::new(Mutex::new(EncView::default()))).clone())
}

/// 12345 as "12,345".
fn number(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn files(n: u64) -> String {
    if n == 1 {
        "1 file".into()
    } else {
        format!("{} files", number(n))
    }
}

/// What a check found, in a few words.
fn found_words(c: &EncCounts) -> String {
    let mut parts = Vec::new();
    for (n, what) in [(c.encrypted, "encrypted"), (c.earlier, "encrypted with the earlier key"), (c.readable, "readable"), (c.stuck, "can't be opened")] {
        if n > 0 {
            parts.push(format!("{} {what}", number(n)));
        }
    }
    if parts.is_empty() {
        "No files.".into()
    } else {
        format!("{}.", parts.join(" · "))
    }
}

fn work_words(work: EncWork, place: &str) -> String {
    let at = if place.is_empty() { "Fileflop's own files".to_string() } else { format!("\"{place}\"") };
    match work {
        EncWork::Check => format!("Checking {at}…"),
        EncWork::Encrypt => format!("Encrypting {at}…"),
        EncWork::Decrypt => format!("Decrypting {at}…"),
        EncWork::NewKey => format!("Moving {at} to the new key…"),
    }
}

fn state_tag(p: &EncPlace) -> &'static str {
    if p.encrypt {
        "encrypted"
    } else if p.was {
        "was encrypted"
    } else {
        "not encrypted"
    }
}

impl FileflopApp {
    /// The page's state at its title: whether the server has a key, and the right one.
    fn encryption_tag(&mut self, ui: &Ui) -> Option<(&'static str, egui::Color32)> {
        let pal = self.pal;
        let key = kept(ui).lock().unwrap().info.as_ref().map(|i| i.key)?;
        Some(match key {
            KeyState::Given => ("Key given", pal.good),
            KeyState::None => ("No key", pal.subtle),
            KeyState::Wrong => ("Wrong key", pal.danger),
        })
    }

    /// What the Encryption page knows, asked again when due (the start page reads it).
    pub(super) fn encryption_known(&self, ui: &Ui, ask: bool) -> super::overview::Known<EncryptionInfo> {
        let view = kept(ui);
        let now = ui.input(|i| i.time);
        if ask && view.lock().unwrap().at.map(|t| now - t > AGAIN).unwrap_or(true) {
            self.ask_encryption(&view, now);
        }
        let v = view.lock().unwrap();
        match (&v.info, &v.error) {
            (_, Some(_)) => super::overview::Known::Failed,
            (Some(i), None) => super::overview::Known::Got(i.clone()),
            (None, None) => super::overview::Known::Waiting,
        }
    }

    fn ask_encryption(&self, view: &Arc<Mutex<EncView>>, now: f64) {
        view.lock().unwrap().at = Some(now);
        let v = view.clone();
        self.get("/api/encryption".into(), move |_app, r: Result<EncryptionInfo, String>| {
            let mut v = v.lock().unwrap();
            match r {
                Ok(i) => {
                    v.info = Some(i);
                    v.error = None;
                }
                Err(e) => v.error = Some(e),
            }
        });
    }

    fn encryption_page(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let view = kept(ui);
        let now = ui.input(|i| i.time);
        let (due, busy) = {
            let v = view.lock().unwrap();
            let busy = v.info.as_ref().map(|i| i.job.is_some()).unwrap_or(false);
            (v.at.map(|t| now - t > if busy { AGAIN_BUSY } else { AGAIN }).unwrap_or(true), busy)
        };
        if due {
            self.ask_encryption(&view, now);
        }
        if busy {
            ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(AGAIN_BUSY));
        }
        let (info, error, sure, flip) = {
            let v = view.lock().unwrap();
            (v.info.clone(), v.error.clone(), v.sure.clone(), v.flip.clone())
        };
        let mut new_flip: Option<Option<(String, bool)>> = None;
        let mut ask: Option<EncOp> = None;
        let mut new_sure: Option<Option<(String, bool)>> = None;
        let Some(i) = info else {
            card(ui, &pal, |ui| {
                ui.set_min_width(ui.available_width());
                match &error {
                    Some(e) => note(ui, e, true, &pal),
                    None => small(ui, "Asking the server…", &pal),
                }
            });
            return;
        };
        let can = i.key == KeyState::Given;
        let idle = i.job.is_none();

        // The key.
        card(ui, &pal, |ui| {
            ui.set_min_width(ui.available_width());
            if let Some(e) = &error {
                note(ui, e, true, &pal);
            }
            let (head, bad, more) = match i.key {
                KeyState::Given => ("This server has an encryption key.", false, "New files are encrypted in the places where that is switched on, and so is what Fileflop keeps itself: accounts, settings, notes, comments, pads."),
                KeyState::None => ("This server has no encryption key.", false, "Nothing is encrypted. To begin, give the server a key: a file holding 32 random bytes written as base64, named by FILEFLOP_ENCRYPTION_KEY_FILE, and start it again."),
                KeyState::Wrong => ("The key given isn't the one files were encrypted with.", true, "Nothing is encrypted with it, and the files of before can't be opened. Give the key of before; or, when the change is meant, give the key of before as FILEFLOP_ENCRYPTION_OLD_KEY_FILES too."),
            };
            ui.label(RichText::new(head).font(font(13.5)).color(if bad { pal.danger } else { pal.text }));
            ui.add_space(2.0);
            small(ui, more, &pal);
            if i.key == KeyState::Given {
                // (A line of its own, never folded away: losing the key loses everything.)
                ui.add_space(4.0);
                ui.add(egui::Label::new(RichText::new("Keep a copy of the key somewhere else. Without it none of this can be opened, and the server doesn't start.").font(font(12.5)).color(pal.text)).wrap());
            }
            if let Some(own) = &i.own {
                ui.add_space(6.0);
                small(ui, &format!("What Fileflop keeps itself: {}", found_words(own).to_lowercase()), &pal);
            }
            // A key change.
            if i.earlier_missing {
                ui.add_space(8.0);
                note(ui, "The key was changed, and files of the key of before may still be here. That key isn't given, so they can't be opened. Give it as FILEFLOP_ENCRYPTION_OLD_KEY_FILES and start the server again.", true, &pal);
            } else if i.earlier_needed {
                ui.add_space(8.0);
                ui.label(RichText::new("The key was changed. The key of before is still needed.").font(font(13.5)).color(pal.text));
                ui.add_space(2.0);
                small(ui, "Files encrypted with it are opened as always. Move them to the new key, and this page says when the key of before can be taken away.", &pal);
                if can && idle {
                    ui.add_space(6.0);
                    if soft_button(ui, "Move everything to the new key", Some(Icon::Key), &pal, false).clicked() {
                        ask = Some(EncOp::NewKey);
                    }
                }
            } else if i.earlier_given && can && i.earlier_clear {
                ui.add_space(8.0);
                note(ui, "No file needs an earlier key any more. FILEFLOP_ENCRYPTION_OLD_KEY_FILES can be taken away.", false, &pal);
            } else if i.earlier_given && can {
                ui.add_space(8.0);
                small(ui, "An earlier key is given too. Press \"Check everything\" to learn whether a file still needs it.", &pal);
            }
        });
        ui.add_space(10.0);

        // The work going on, or how the last one ended.
        if let Some(job) = &i.job {
            card(ui, &pal, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.set_min_height(32.0);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if job.stopping {
                            small(ui, "Stopping…", &pal);
                        } else if soft_button(ui, "Stop", None, &pal, false).clicked() {
                            ask = Some(EncOp::Stop);
                        }
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            ui.add(egui::Label::new(RichText::new(work_words(job.work, &job.place)).font(font(13.5)).color(pal.text)).truncate());
                        });
                    });
                });
                if job.work != EncWork::Check {
                    let mut words = if job.total > 0 { format!("{} of {} done", number(job.done.min(job.total)), files(job.total)) } else { format!("{} done", files(job.done)) };
                    if job.failed > 0 {
                        words.push_str(&format!(", {} couldn't be", number(job.failed)));
                    }
                    small(ui, &format!("{words}. It can be stopped and asked again: what is done stays done."), &pal);
                }
            });
            ui.add_space(10.0);
        }

        // The places.
        card(ui, &pal, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.set_min_height(36.0);
                let words = match (i.checked.is_some(), i.places.len()) {
                    (false, _) => "Not checked since the server started".to_string(),
                    (true, 1) => "1 place".to_string(),
                    (true, n) => format!("{n} places"),
                };
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if idle && soft_button(ui, "Check everything", Some(Icon::Restore), &pal, false).clicked() {
                        ask = Some(EncOp::Check);
                    }
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.add(egui::Label::new(RichText::new(words).font(font(12.5)).color(pal.subtle)).truncate());
                    });
                });
            });
            if idle && !i.said.is_empty() {
                small(ui, &i.said, &pal);
                ui.add_space(4.0);
            }
            // A section on a mounted folder comes right under that storage, set in a little.
            let mut order: Vec<&EncPlace> = Vec::new();
            for p in i.places.iter().filter(|p| p.inside.is_empty()) {
                order.push(p);
                order.extend(i.places.iter().filter(|c| !c.inside.is_empty() && c.inside == p.name));
            }
            order.extend(i.places.iter().filter(|c| !c.inside.is_empty() && !i.places.iter().any(|p| p.inside.is_empty() && p.name == c.inside)));
            for p in order {
                let mut draw = |ui: &mut Ui| {
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.set_min_height(32.0);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            // The switch: new files here are encrypted, or not. The environment's word can't be changed here.
                            if p.locked.is_empty() && p.by.is_empty() && (can || p.encrypt) {
                                if let Some(pick) = ui.push_id(("switch", &p.id), |ui| segmented_line(ui, &[("off", "Off"), ("on", "On")], if p.encrypt { "on" } else { "off" }, &pal)).inner {
                                    if (pick == "on") != p.encrypt && idle {
                                        new_flip = Some(Some((p.id.clone(), pick == "on")));
                                    }
                                }
                            }
                            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                let tags = [p.kind.as_str(), state_tag(p)];
                                let room: f32 = tags.iter().map(|t| text_width(ui.painter(), t, font(11.5)) + 22.0).sum::<f32>() + if p.away { 90.0 } else { 0.0 };
                                ui.scope(|ui| {
                                    ui.set_max_width((ui.available_width() - room).max(60.0));
                                    ui.add(egui::Label::new(RichText::new(&p.name).font(font(14.0)).color(pal.text)).truncate());
                                });
                                tag(ui, &p.kind, &pal);
                                if p.encrypt {
                                    tag_ink(ui, state_tag(p), pal.good, &pal);
                                } else {
                                    tag(ui, state_tag(p), &pal);
                                }
                                if p.away {
                                    tag_ink(ui, "not reachable", pal.danger, &pal);
                                }
                            });
                        });
                    });
                    let c = p.counts.unwrap_or_default();
                    match (&p.counts, p.away) {
                        _ if p.remote && (p.encrypt || p.was) => small(ui, "FTP, S3 or SMB storage: files are encrypted as they are stored there. What is there can't be checked, encrypted afterwards or moved to a new key from here; after a key change, keep the key of before for it.", &pal),
                        _ if p.remote => small(ui, "FTP, S3 or SMB storage. Switched on, files are encrypted as they are stored there; what is there already stays as it is.", &pal),
                        (_, true) => small(ui, "It can't be reached now, so nothing is known about its files.", &pal),
                        (None, _) => small(ui, "Not checked yet.", &pal),
                        (Some(c), _) => small(ui, &found_words(c), &pal),
                    }
                    if !p.locked.is_empty() {
                        small(ui, &format!("{}. It can't be changed here.", p.locked), &pal);
                    }
                    if !p.by.is_empty() {
                        small(ui, &format!("Encrypted because it is inside \"{}\", which is switched on.", p.by), &pal);
                    } else if !p.inside.is_empty() {
                        small(ui, &format!("A folder inside \"{}\", with a switch of its own.", p.inside), &pal);
                    }
                    // The switch was pressed: what that does, and a yes.
                    if let Some((_, on)) = flip.as_ref().filter(|(id, _)| *id == p.id && idle) {
                        let on = *on;
                        let words = match (on, p.remote) {
                            (true, false) => format!("New files in \"{}\" will be encrypted, and so will the files that are there now, one by one where they are. Other programs that read this folder won't be able to read them any more. People can go on working meanwhile.", p.name),
                            (false, false) => format!("New files in \"{}\" will be stored readable, and the encrypted files there are made readable again, one by one where they are. Anyone who can get at this storage can then read them.", p.name),
                            (true, true) => format!("New files in \"{}\" will be encrypted. What is there already stays as it is: FTP, S3 and SMB storage can't be gone through from here.", p.name),
                            (false, true) => format!("New files in \"{}\" will be stored readable. The encrypted files there stay encrypted, and are still opened: FTP, S3 and SMB storage can't be gone through from here.", p.name),
                        };
                        ui.add(egui::Label::new(RichText::new(words).font(font(12.5)).color(pal.text)).wrap());
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            if primary_button(ui, if on { "Switch on" } else { "Switch off" }, Some(Icon::Lock), None).clicked() {
                                ask = Some(EncOp::Switch { place: p.id.clone(), on });
                                new_flip = Some(None);
                            }
                            if soft_button(ui, "Cancel", None, &pal, false).clicked() {
                                new_flip = Some(None);
                            }
                        });
                        ui.add_space(4.0);
                    }
                    // Whose files these are, one by one.
                    for part in &p.parts {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            ui.add_space(14.0);
                            let words = match &part.counts {
                                Some(c) => found_words(c),
                                None => String::new(),
                            };
                            let room = text_width(ui.painter(), &words, font(12.5)) + text_width(ui.painter(), &part.kind, font(11.5)) + 44.0;
                            ui.scope(|ui| {
                                ui.set_max_width((ui.available_width() - room).max(80.0));
                                ui.add(egui::Label::new(RichText::new(&part.name).font(font(13.0)).color(pal.text)).truncate());
                            });
                            tag(ui, &part.kind, &pal);
                            ui.add(egui::Label::new(RichText::new(words).font(font(12.5)).color(pal.subtle)).truncate());
                        });
                    }
                    if !p.stuck.is_empty() {
                        let more = if c.stuck as usize > p.stuck.len() { format!(" and {} more", number(c.stuck - p.stuck.len() as u64)) } else { String::new() };
                        ui.add(egui::Label::new(RichText::new(format!("Can't be opened (encrypted with a key this server doesn't have, damaged, or not encrypted by Fileflop): {}{more}.", p.stuck.join(", "))).font(font(12.5)).color(pal.danger)).wrap());
                    }
                    // What can be done here.
                    if p.was && c.encrypted + c.earlier > 0 {
                        small(ui, "Switched off: new files are stored readable. The encrypted ones are still opened as always.", &pal);
                    }
                    let to_seal = p.encrypt && c.readable > 0 && can;
                    let to_open = !p.encrypt && p.was && c.encrypted + c.earlier > 0;
                    if p.away || !idle || !(to_seal || to_open) {
                        return;
                    }
                    let asked = sure.as_ref().is_some_and(|(id, _)| *id == p.id);
                    ui.add_space(4.0);
                    if !asked {
                        let label = if to_seal { "Encrypt what is here now" } else { "Decrypt everything here" };
                        if soft_button(ui, label, Some(Icon::Lock), &pal, false).clicked() {
                            new_sure = Some(Some((p.id.clone(), to_seal)));
                        }
                        return;
                    }
                    let seal = sure.as_ref().is_some_and(|(_, seal)| *seal) && to_seal;
                    let words = if seal {
                        format!("The {} in \"{}\" will be encrypted where they are, one by one. Other programs that read this folder won't be able to read them any more. People can go on working meanwhile.", if c.readable == 1 { "readable file".to_string() } else { format!("{} readable files", number(c.readable)) }, p.name)
                    } else {
                        format!("The {} in \"{}\" will be made readable again where they are. Anyone who can get at this storage can then read them.", if c.encrypted + c.earlier == 1 { "encrypted file".to_string() } else { format!("{} encrypted files", number(c.encrypted + c.earlier)) }, p.name)
                    };
                    ui.add(egui::Label::new(RichText::new(words).font(font(12.5)).color(pal.text)).wrap());
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        if primary_button(ui, if seal { "Encrypt them" } else { "Decrypt them" }, Some(Icon::Lock), None).clicked() {
                            ask = Some(if seal { EncOp::Encrypt { place: p.id.clone() } } else { EncOp::Decrypt { place: p.id.clone() } });
                            new_sure = Some(None);
                        }
                        if soft_button(ui, "Cancel", None, &pal, false).clicked() {
                            new_sure = Some(None);
                        }
                    });
                };
                if p.inside.is_empty() {
                    draw(ui);
                } else {
                    ui.horizontal(|ui| {
                        ui.add_space(16.0);
                        ui.vertical(|ui| draw(ui));
                    });
                }
            }
            ui.add_space(8.0);
            small(ui, if can { "On: the files in that place are encrypted, the ones there now and every new one. Off: they are made readable again." } else { "Places can be switched on once this server has a key." }, &pal);
        });

        if let Some(s) = new_sure {
            view.lock().unwrap().sure = s;
        }
        if let Some(f) = new_flip {
            view.lock().unwrap().flip = f;
        }
        if let Some(op) = ask {
            let v = view.clone();
            self.admin_op(AdminOp::Encryption(op), move |app, r| {
                v.lock().unwrap().at = None;
                if let Err(e) = r {
                    app.oops(e);
                }
            });
        }
    }
}
