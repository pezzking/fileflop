//! Sharing a pad with people and groups: the dialog (as for sharing a folder, with "Can read" or "Can
//! edit" for each one ticked), the words on a shared pad's card, taking a pad someone shared out of one's
//! list ("Leave"). The server decides who may reach a pad (`crates/server/src/pad_share.rs`).

use crate::app::{Dialog, FileflopApp, GROUP_MARK};
use crate::icons::{self, Icon};
use crate::lang::{t, tf, tnf};
use crate::theme::{display, font, Pal};
use crate::widgets::*;
use eframe::egui::{self, CornerRadius, Frame, Margin, Pos2, Rect, RichText, ScrollArea, Stroke, Ui};
use fileflop_shared::pad::{PadGrant, PadInfo, PadRef, PadShareSet};
use std::collections::BTreeMap;

/// The share dialog of one pad: who is ticked, and whether each may edit.
pub struct Ask {
    pub pad: String,
    pub title: String,
    /// A sign-in name, or `GROUP_MARK` and a group's id: may edit.
    pub chosen: BTreeMap<String, bool>,
}

fn key_of(g: &PadGrant) -> String {
    if g.group.is_empty() {
        g.person.clone()
    } else {
        format!("{GROUP_MARK}{}", g.group)
    }
}

/// Whom a pad is shared with, in a few words: "riley", "riley and Designers", "riley and 2 more".
pub fn names(grants: &[PadGrant]) -> String {
    match grants {
        [] => String::new(),
        [one] => one.name.clone(),
        [one, two] => tf("{one} and {two}", &[("one", &one.name), ("two", &two.name)]),
        [one, rest @ ..] => tnf(rest.len(), "{one} and 1 more", "{one} and {n} more", &[("one", &one.name)]),
    }
}

/// The words at the foot of a pad's card in the list, when it is shared.
pub fn card_note(info: &PadInfo) -> Option<String> {
    if !info.from.is_empty() {
        Some(tf("from {name}", &[("name", &info.from)]))
    } else if !info.shared_with.is_empty() {
        Some(t("Shared").to_string())
    } else {
        None
    }
}

/// Draws a shared pad's mark at the foot of its card (right of `left`, the end of the date).
pub fn draw_card_note(p: &egui::Painter, rect: Rect, left: f32, info: &PadInfo, pal: &Pal) {
    let Some(note) = card_note(info) else { return };
    let y = rect.max.y - 15.0;
    let room = (rect.max.x - 12.0 - left - 12.0 - 18.0).max(30.0);
    let g = elided(p, &note, font(11.5), pal.accent, room);
    let x = rect.max.x - 12.0 - g.size().x;
    icons::draw(p, Rect::from_center_size(Pos2::new(x - 9.0, y), egui::vec2(13.0, 13.0)), Icon::People, pal.accent);
    p.galley(Pos2::new(x, y - g.size().y / 2.0), g, pal.accent);
}

impl FileflopApp {
    /// Opens the share dialog for the open pad, with those who have it ticked.
    pub fn pad_ask_share(&mut self) {
        let Some(p) = &self.pads.open else { return };
        let info = p.info.clone();
        self.pad_ask_share_of(info);
    }

    /// The same for any pad of the list (the button on its card).
    pub fn pad_ask_share_of(&mut self, info: fileflop_shared::pad::PadInfo) {
        if !self.may().share {
            return self.oops(t("You may not share with people. Ask an admin."));
        }
        if !info.from.is_empty() {
            return self.oops(crate::lang::look(fileflop_shared::pad::OWNERS_ONLY));
        }
        if self.people.is_none() || self.share_groups.is_none() {
            self.load_people();
        }
        let chosen = info.shared_with.iter().map(|g| (key_of(g), g.writable)).collect();
        self.dialog = Some(Dialog::PadShare(Ask { pad: info.id.clone(), title: info.title.clone(), chosen }));
    }

    /// The share dialog; false when it closes.
    pub fn pad_share_dialog(&mut self, ui: &mut Ui, ask: &mut Ask) -> bool {
        let pal = self.pal;
        ui.label(RichText::new(t("Share this pad")).font(display(18.0)).color(pal.text));
        ui.add_space(2.0);
        let body = |ui: &mut Ui, text: &str| {
            ui.add(egui::Label::new(RichText::new(text).font(font(13.5)).color(pal.subtle)).wrap());
        };
        body(ui, &tf("The people and groups you tick find \"{title}\" in their Scratchpad, from you. Everyone who has it open sees the others type. Only you rename it, remove it or see its history.", &[("title", &ask.title)]));
        ui.add_space(4.0);
        match (self.people.clone(), self.share_groups.clone()) {
            (None, _) | (_, None) => {
                ui.spinner();
            }
            (Some(people), Some(groups)) if people.is_empty() && groups.is_empty() => {
                body(ui, t("There is nobody else here yet. An admin can add people in the control panel."));
            }
            (Some(people), Some(groups)) => {
                // Groups first, then people: (key, shown, grey words).
                let mut rows: Vec<(String, String, String)> = groups.iter().map(|g| (format!("{GROUP_MARK}{}", g.id), g.name.clone(), t("group").to_string())).collect();
                rows.extend(people.iter().map(|p| {
                    let shown = p.shown_name().to_string();
                    let extra = if !shown.eq_ignore_ascii_case(&p.name) { p.name.clone() } else { String::new() };
                    (p.name.clone(), shown, extra)
                }));
                Frame::new().fill(pal.card).stroke(Stroke::new(1.0, pal.border)).corner_radius(CornerRadius::same(10)).inner_margin(Margin::same(6)).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ScrollArea::vertical().max_height(240.0).auto_shrink([false, true]).show(ui, |ui| {
                        for (key, shown, extra) in &rows {
                            let on = ask.chosen.get(key).copied();
                            ui.push_id(key, |ui| ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 4.0;
                                // (Room at the right for how, once ticked.)
                                let width = (ui.available_width() - if on.is_some() { 170.0 } else { 0.0 }).max(80.0);
                                let clicked = ui.allocate_ui(egui::vec2(width, 32.0), |ui| tick_row(ui, shown, extra, on.is_some(), &pal)).inner;
                                if let Some(writable) = on {
                                    if let Some(pick) = segmented_line(ui, &[("read", t("Can read")), ("edit", t("Can edit"))], if writable { "edit" } else { "read" }, &pal) {
                                        ask.chosen.insert(key.clone(), pick == "edit");
                                    }
                                }
                                if clicked {
                                    if on.is_some() {
                                        ask.chosen.remove(key);
                                    } else {
                                        // (Newly ticked: to read; "Can edit" is one click away.)
                                        ask.chosen.insert(key.clone(), false);
                                    }
                                }
                            }));
                        }
                    });
                });
            }
        }
        ui.add_space(4.0);
        ui.label(RichText::new(t("Can read: they see the text, nothing more. Can edit: they type in it too. Untick someone to stop sharing it with them.")).font(font(12.5)).color(pal.subtle));
        let mut out = (false, false);
        ui.add_space(12.0);
        button_row(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            out.0 = primary_button(ui, t("Save"), None, None).clicked();
            out.1 = soft_button(ui, t("Cancel"), None, &pal, false).clicked();
        });
        if out.0 {
            let grants: Vec<PadGrant> = ask
                .chosen
                .iter()
                .map(|(key, writable)| match key.strip_prefix(GROUP_MARK) {
                    Some(group) => PadGrant { group: group.to_string(), writable: *writable, ..Default::default() },
                    None => PadGrant { person: key.clone(), writable: *writable, ..Default::default() },
                })
                .collect();
            self.pad_share_send(&ask.pad, grants);
            return false;
        }
        !out.1
    }

    fn pad_share_send(&mut self, pad: &str, grants: Vec<PadGrant>) {
        let n = grants.len();
        self.post("/api/pad/share", &PadShareSet { pad: pad.to_string(), grants }, move |app, r: Result<PadInfo, String>| match r {
            Ok(info) => {
                if let Some(card) = app.pads.list.iter_mut().find(|c| c.id == info.id) {
                    card.shared_with = info.shared_with.clone();
                }
                if let Some(p) = app.pads.open.as_mut().filter(|p| p.info.id == info.id) {
                    p.info.shared_with = info.shared_with.clone();
                }
                app.toast(match n {
                    0 => t("The pad isn't shared any more").to_string(),
                    _ => tf("Shared with {names}", &[("names", &names(&info.shared_with))]),
                });
            }
            Err(e) => app.oops(e),
        });
    }

    /// Takes a pad someone shared out of this person's list.
    pub fn pad_leave(&mut self, pad: &str, title: &str) {
        let (id, title) = (pad.to_string(), title.to_string());
        self.post("/api/pad/leave", &PadRef { pad: id.clone(), version: String::new() }, move |app, r: Result<(), String>| {
            match r {
                Ok(()) => {
                    if app.pads.open.as_ref().map(|p| p.info.id == id).unwrap_or(false) {
                        app.pads.open = None;
                    }
                    app.pads.list.retain(|p| p.id != id);
                    app.toast(tf("\"{title}\" left your list. Its owner keeps it.", &[("title", &title)]));
                }
                Err(e) => app.oops(e),
            }
            app.pads_load();
        });
    }

    /// A shared pad that went away while it was open (its owner removed it or stopped sharing it, or this
    /// person lost the group or the Scratchpad): it closes, and says why.
    pub fn pad_lost(&mut self, info: &PadInfo) {
        self.pads.open = None;
        if info.from.is_empty() {
            self.oops(t("This pad was removed."));
        } else {
            self.oops(tf("\"{title}\" isn't shared with you any more. Nothing more can be typed in it.", &[("title", &info.title)]));
        }
    }
}

/// The line under a shared pad's title: who shared it and how, or whom it is shared with. True when the
/// owner clicked it (to change the sharing).
pub fn shared_line(ui: &mut Ui, info: &PadInfo, pal: &Pal) -> bool {
    let (text, tip) = if !info.from.is_empty() {
        let by = [("name", &info.from as &dyn std::fmt::Display)];
        let text = if info.read_only { tf("Shared by {name} · you can only read it", &by) } else { tf("Shared by {name} · you can edit it", &by) };
        let tip = if info.read_only {
            tf("You can only read it. Only {name} renames it, removes it or sees its history.", &by)
        } else {
            tf("You can type in it; everyone who has it open sees it at once. Only {name} renames it, removes it or sees its history.", &by)
        };
        (text, tip)
    } else if !info.shared_with.is_empty() {
        let all: Vec<String> = info
            .shared_with
            .iter()
            .map(|g| {
                let how = match (g.group.is_empty(), g.writable) {
                    (true, true) => t("can edit"),
                    (true, false) => t("can read"),
                    (false, true) => t("group, can edit"),
                    (false, false) => t("group, can read"),
                };
                tf("{name} ({how})", &[("name", &g.name), ("how", &how)])
            })
            .collect();
        (tf("Shared with {names}", &[("names", &names(&info.shared_with))]), tf("Shared with {names}. Click to change.", &[("names", &all.join(", "))]))
    } else {
        return false;
    };
    let owner = info.from.is_empty();
    ui.add_space(2.0);
    let g = elided(ui.painter(), &text, font(12.5), pal.accent, (ui.available_width() - 20.0).max(40.0));
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(g.size().x + 20.0, 18.0), if owner { egui::Sense::click() } else { egui::Sense::hover() });
    icons::draw(ui.painter(), Rect::from_center_size(Pos2::new(rect.min.x + 7.0, rect.center().y), egui::vec2(13.0, 13.0)), Icon::People, pal.accent);
    ui.painter().galley(Pos2::new(rect.min.x + 20.0, rect.center().y - g.size().y / 2.0), g.clone(), pal.accent);
    if owner && resp.hovered() {
        let y = rect.center().y + g.size().y / 2.0;
        ui.painter().hline(rect.min.x + 20.0..=rect.max.x, y, Stroke::new(1.0, pal.accent));
    }
    let resp = resp.on_hover_text(tip);
    owner && resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}
