//! Storage quotas on the control panel: the one for everyone's own files (on the Users page) and each shared
//! section's (on its page). Each a switch and how much, saved with Save; the server counts what a place holds
//! and refuses what doesn't fit (`room.rs` of the server).

use super::draft::Draft;
use super::groups::{quota_mb, quota_typed};
use crate::app::FileflopApp;
use crate::lang::{t, tf};
use crate::theme::font;
use crate::widgets::*;
use eframe::egui::{self, RichText, Ui};
use fileflop_shared::api::AdminOp;

/// The draft of the quota for everyone's own files (the others are named by their section's id).
pub const HOMES: &str = "";

/// A quota as typed, not saved yet.
pub struct QuotaDraft {
    pub id: String,
    pub on: bool,
    pub typed: String,
    /// Typed in GB (else in MB).
    pub gb: bool,
    pub error: Option<String>,
    saved: Option<(bool, String, bool)>,
}

impl Draft for QuotaDraft {
    type Snap = (bool, String, bool);
    fn snap(&self) -> (bool, String, bool) {
        // (Switched off, what is typed doesn't count.)
        if self.on {
            (true, self.typed.trim().to_string(), self.gb)
        } else {
            (false, String::new(), true)
        }
    }
    fn put(&mut self, s: (bool, String, bool)) {
        (self.on, self.typed, self.gb) = s;
    }
    fn saved(&self) -> Option<&(bool, String, bool)> {
        self.saved.as_ref()
    }
    fn set_saved(&mut self, s: (bool, String, bool)) {
        self.saved = Some(s);
    }
}

impl QuotaDraft {
    fn snap_of(mb: u64) -> (bool, String, bool) {
        let (typed, gb) = quota_typed(mb);
        (mb > 0, typed, gb)
    }

    /// What to send, in MB (0: none). None, with the reason, when what is typed isn't a quota.
    fn to_send(&mut self) -> Option<u64> {
        if !self.on {
            return Some(0);
        }
        match quota_mb(&self.typed, self.gb) {
            Some(mb) if mb > 0 => Some(mb),
            _ => {
                self.error = Some(if self.gb { t("Enter how many GB it may hold, like 50 or 1.5.") } else { t("Enter how many MB it may hold, as a whole number.") }.into());
                None
            }
        }
    }
}

/// The quotas typed on the control panel.
#[derive(Default)]
pub struct QuotaForms {
    pub drafts: Vec<QuotaDraft>,
}

impl QuotaForms {
    /// The draft of `id`, kept up with what the server has (`mb`).
    pub fn of(&mut self, id: &str, mb: u64) -> &mut QuotaDraft {
        let i = match self.drafts.iter().position(|d| d.id == id) {
            Some(i) => i,
            None => {
                let (on, typed, gb) = QuotaDraft::snap_of(mb);
                self.drafts.push(QuotaDraft { id: id.to_string(), on, typed, gb, error: None, saved: None });
                self.drafts.len() - 1
            }
        };
        let d = &mut self.drafts[i];
        d.load(QuotaDraft::snap_of(mb));
        d
    }

    pub fn dirty(&self, ids: &[&str]) -> bool {
        self.drafts.iter().any(|d| ids.contains(&d.id.as_str()) && d.dirty())
    }

    pub fn failed(&self, ids: &[&str]) -> bool {
        self.drafts.iter().any(|d| ids.contains(&d.id.as_str()) && d.dirty() && d.error.is_some())
    }

    pub fn discard(&mut self, ids: &[&str]) {
        for d in self.drafts.iter_mut().filter(|d| ids.contains(&d.id.as_str())) {
            d.discard();
            d.error = None;
        }
    }

    /// The ids among `ids` with something typed and not saved.
    pub fn unsaved(&self, ids: &[&str]) -> Vec<String> {
        self.drafts.iter().filter(|d| ids.contains(&d.id.as_str()) && d.dirty()).map(|d| d.id.clone()).collect()
    }
}

/// How a quota of so many MB reads: "50 GB", "500 MB".
pub fn quota_words(mb: u64) -> String {
    let (n, gb) = quota_typed(mb);
    format!("{n} {}", if gb { "GB" } else { "MB" })
}

impl FileflopApp {
    /// A card with a storage quota: its switch and how much, and Save. `id`: `HOMES` or a section's id; `mb`:
    /// what the server has; `lines`: what it is about; `locked`: set by the environment (its variable), then
    /// only shown.
    pub fn quota_card(&mut self, ui: &mut Ui, id: &str, mb: u64, heading: &str, switch: &str, lines: &[&str], locked: Option<&str>) {
        let pal = self.pal;
        let mut save = false;
        card(ui, &pal, |ui| {
            ui.set_min_width(ui.available_width());
            caption(ui, heading, &pal);
            ui.add_space(2.0);
            for l in lines {
                small(ui, l, &pal);
            }
            ui.add_space(6.0);
            if let Some(var) = locked {
                env_band(ui, t("This setting comes from the environment."), true, &pal);
                let now = if mb == 0 { t("No quota").to_string() } else { tf("At most {size}", &[("size", &quota_words(mb))]) };
                ui.horizontal(|ui| {
                    ui.label(RichText::new(now).font(font(14.0)).color(pal.text));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| env_tag(ui, &tf("Set by the environment: {variable}", &[("variable", &var)]), &pal));
                });
                return;
            }
            let d = self.forms.quotas.of(id, mb);
            if ui.checkbox(&mut d.on, switch).changed() {
                d.error = None;
            }
            if d.on {
                ui.add_space(2.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(t("At most")).font(font(13.0)).color(pal.text));
                    ui.add(egui::TextEdit::singleline(&mut d.typed).hint_text("50").desired_width(90.0).font(font(13.5)).margin(egui::Margin::symmetric(8, 5)));
                    // (The number stays as typed when the unit changes.)
                    if let Some(unit) = segmented_line(ui, &[("mb", "MB"), ("gb", "GB")], if d.gb { "gb" } else { "mb" }, &pal) {
                        d.gb = unit == "gb";
                    }
                });
            }
            if let Some(e) = &d.error {
                note(ui, e, true, &pal);
            }
            ui.add_space(6.0);
            if ui.add_enabled_ui(d.dirty(), |ui| primary_button(ui, t("Save"), None, None)).inner.clicked() {
                save = true;
            }
        });
        if save {
            self.save_quota(id);
        }
    }

    /// Sends the quota typed for `id`.
    pub fn save_quota(&mut self, id: &str) {
        let Some(d) = self.forms.quotas.drafts.iter_mut().find(|d| d.id == id) else { return };
        let Some(mb) = d.to_send() else { return };
        let sent = d.snap();
        let op = if id == HOMES { AdminOp::SetHomeQuota { mb } } else { AdminOp::SetSectionQuota { id: id.to_string(), mb } };
        let key = id.to_string();
        self.admin_op(op, move |app, r| {
            let d = app.forms.quotas.drafts.iter_mut().find(|d| d.id == key);
            match (r, d) {
                (Ok(()), Some(d)) => {
                    d.sent(sent, "");
                    d.error = None;
                    app.toast(t("Saved"));
                }
                (Ok(()), None) => app.toast(t("Saved")),
                (Err(e), Some(d)) => d.error = Some(e),
                (Err(e), None) => app.oops(e),
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_quota_is_switched_and_typed() {
        let mut f = QuotaForms::default();
        // None yet: off, typed in GB.
        let d = f.of("s1", 0);
        assert_eq!((d.on, d.typed.as_str(), d.gb, d.dirty()), (false, "", true, false));
        d.on = true;
        assert!(d.dirty());
        assert_eq!(d.to_send(), None);
        assert!(d.error.is_some());
        d.typed = "50".into();
        assert_eq!(d.to_send(), Some(50_000));
        // Off again sends none, whatever is typed.
        d.on = false;
        assert_eq!(d.to_send(), Some(0));
        assert!(!d.dirty());
        // One the server has: shown in GB when round.
        let d = f.of("s2", 2000);
        assert_eq!((d.on, d.typed.as_str(), d.gb), (true, "2", true));
        assert_eq!(quota_words(500), "500 MB");
        assert!(!f.dirty(&["s1", "s2"]));
    }
}
