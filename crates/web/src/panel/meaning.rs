//! The control panel's card about search by meaning (on the "Search" page): the embedding server,
//! "Test", and how far it is.

use super::draft::Draft;
use crate::app::FileflopApp;
use crate::lang::{t, tf, tn, tnf};
use crate::theme::font;
use crate::widgets::*;
use eframe::egui::{self, RichText, Ui};
use fileflop_shared::api::AdminOp;
use fileflop_shared::env::*;
use fileflop_shared::model::human_size;
use fileflop_shared::search::{MeaningInfo, MeaningSettings, MeaningView};

/// What is typed on the card.
#[derive(Default)]
pub struct MeaningForm {
    settings: MeaningSettings,
    /// The key as typed; empty: keep the one there is.
    key: String,
    note: Option<(String, bool)>,
    trying: bool,
    /// "Save" was pressed for a change that makes everything anew, or removes it: it waits for a yes.
    sure: bool,
    /// Save was pressed on the save bar: the card does it, asking first where it asks.
    pub(super) press: bool,
    saved: Option<MeaningSettings>,
}

impl Draft for MeaningForm {
    type Snap = MeaningSettings;
    fn snap(&self) -> MeaningSettings {
        self.settings.clone()
    }
    fn put(&mut self, s: MeaningSettings) {
        self.settings = s;
    }
    fn saved(&self) -> Option<&MeaningSettings> {
        self.saved.as_ref()
    }
    fn set_saved(&mut self, s: MeaningSettings) {
        self.saved = Some(s);
    }
    fn secret(&self) -> &str {
        &self.key
    }
    fn clear_secret(&mut self) {
        self.key.clear();
    }
}

impl MeaningForm {
    pub fn load_view(&mut self, v: &MeaningView) {
        self.load(v.settings.clone());
    }
    /// The last save was refused.
    pub fn failed(&self) -> bool {
        self.dirty() && self.note.as_ref().is_some_and(|n| n.1)
    }
    /// Back to what is saved, the question with it.
    pub fn throw_away(&mut self) {
        self.discard();
        self.sure = false;
        self.press = false;
        self.note = None;
    }
    fn to_send(&self) -> MeaningSettings {
        MeaningSettings { key: (!self.key.trim().is_empty()).then(|| self.key.trim().to_string()), ..self.settings.clone() }
    }
}

/// "12 files and 3 pads"; None of nothing.
fn both(files: u64, pads: u64) -> Option<String> {
    let (f, p) = (tn(files, "1 file", "{n} files"), tn(pads, "1 pad", "{n} pads"));
    match (files > 0, pads > 0) {
        (true, true) => Some(tf("{files} and {pads}", &[("files", &f), ("pads", &p)])),
        (true, false) => Some(f),
        (false, true) => Some(p),
        (false, false) => None,
    }
}

/// Whether the address leaves this network's secrets in the open: plain http to anything but this computer.
fn unprotected(url: &str) -> bool {
    let Some(rest) = url.trim().strip_prefix("http://") else { return false };
    let host = rest.split(['/', ':']).next().unwrap_or("");
    !matches!(host, "localhost" | "127.0.0.1" | "")
}

impl FileflopApp {
    /// `full_text`: full-text search is on. `again`: asks the server how far it is at the next frame.
    pub(super) fn meaning_card(&mut self, ui: &mut Ui, full_text: bool, info: &MeaningInfo, again: &(impl Fn() + Clone + 'static)) {
        let pal = self.pal;
        let env = self.admin.env.clone();
        let old = self.admin.meaning.clone();
        let mut save = false;
        let mut test = false;
        card(ui, &pal, |ui| {
            ui.set_min_width(ui.available_width());
            let f = &mut self.forms.meaning;
            let state = if !full_text {
                (t("Needs full-text search"), pal.danger)
            } else if info.on && !info.trouble.is_empty() {
                (t("Failing"), pal.danger)
            } else if !info.trouble.is_empty() {
                (t("Failing"), pal.danger)
            } else if info.on {
                (t("On"), pal.good)
            } else {
                (t("Off"), pal.subtle)
            };
            caption_tag(ui, t("Search by meaning"), Some(state), &pal);
            ui.add_space(4.0);
            env_banner(ui, &env, EMBEDDINGS, &pal);
            small(ui, t("Finds files and pads about the same thing, also when they use other words or another language. It needs an embedding server: your own (Text Embeddings Inference, Ollama, vLLM) or a service that works like OpenAI's."), &pal);
            if !full_text {
                ui.add_space(4.0);
                note(ui, t("It needs full-text search, which is off."), true, &pal);
                return;
            }
            ui.add_space(6.0);
            env_check(ui, &env, EMBEDDINGS_ENABLED, &mut f.settings.enabled, t("Search by meaning"), &pal);
            if !info.on && !info.trouble.is_empty() {
                ui.add_space(2.0);
                note(ui, &tf("{trouble} Search by meaning stays off until that is fixed.", &[("trouble", &info.trouble)]), true, &pal);
            }
            if info.on {
                ui.add_space(2.0);
                let have = both(info.files, info.pads).unwrap_or_else(|| t("Nothing yet").into());
                let state = if info.waiting > 0 { tf("{have} done, {n} to go.", &[("have", &have), ("n", &info.waiting)]) } else { tf("Up to date: {have}.", &[("have", &have)]) };
                ui.label(RichText::new(state).font(font(13.5)).color(pal.text));
                if !info.trouble.is_empty() {
                    note(ui, &tf("{trouble} Fileflop tries again by itself.", &[("trouble", &info.trouble)]), true, &pal);
                }
                if let Some(left) = both(info.left_files, info.left_pads) {
                    small(ui, &tnf(info.left_files + info.left_pads, "Left out because it is kept encrypted: {left}.", "Left out because they are kept encrypted: {left}.", &[("left", &left)]), &pal);
                }
                for n in &info.notes {
                    small(ui, n, &pal);
                }
                small(ui, &tf("What is kept for it takes {size}.", &[("size", &human_size(info.bytes))]), &pal);
            }
            ui.add_space(8.0);
            // (One under the other in a small window: an address is long.)
            let wide = ui.available_width() >= 520.0;
            let key_hint = if old.has_key { t("Saved. Type to replace it.") } else { t("Only if the server asks for one") };
            let MeaningForm { settings: s, key, .. } = f;
            env_field(ui, &env, EMBEDDINGS_URL, t("Address of the embedding server"), &mut s.url, false, "http://embeddings:8080/v1", &pal);
            if unprotected(&s.url) {
                small(ui, t("This address has no TLS (http), so text goes over the network readable. Fine inside your own cluster, not over the internet."), &pal);
            }
            ui.add_space(4.0);
            let pair = |ui: &mut Ui, a: (&str, &str, &mut String, bool, &str), b: (&str, &str, &mut String, bool, &str)| {
                if wide {
                    ui.columns(2, |cols| {
                        env_field(&mut cols[0], &env, a.0, a.1, a.2, a.3, a.4, &pal);
                        env_field(&mut cols[1], &env, b.0, b.1, b.2, b.3, b.4, &pal);
                    });
                } else {
                    env_field(ui, &env, a.0, a.1, a.2, a.3, a.4, &pal);
                    env_field(ui, &env, b.0, b.1, b.2, b.3, b.4, &pal);
                }
            };
            pair(ui, (EMBEDDINGS_MODEL, t("Model"), &mut s.model, false, "intfloat/multilingual-e5-base"), (EMBEDDINGS_KEY, t("Key"), key, true, key_hint));
            pair(ui, (EMBEDDINGS_QUERY_PREFIX, t("Before a question"), &mut s.query_prefix, false, "query:"), (EMBEDDINGS_TEXT_PREFIX, t("Before a text"), &mut s.text_prefix, false, "passage:"));
            small(ui, t("Some models want words in front, as their page says: E5 models \"query:\" and \"passage:\". Empty for the others."), &pal);
            ui.add_space(4.0);
            env_field(ui, &env, EMBEDDINGS_CA_CERT, t("CA certificate, a file in the data folder (empty: the one for sign-in, if any)"), &mut s.ca_file, false, "embeddings-ca.pem", &pal);
            if !info.trust.is_empty() {
                small(ui, &info.trust, &pal);
            }
            ui.add_space(6.0);
            env_check(ui, &env, EMBEDDINGS_ENCRYPTED, &mut s.encrypted, t("Also what is kept encrypted"), &pal);
            small(ui, t("Encrypted places, and pads when this server has an encryption key. Their text then goes to the embedding server readable."), &pal);
            ui.add_space(6.0);
            small(ui, t("The text of files and pads, and what people search for, is sent to that server. Fileflop keeps only numbers made from it."), &pal);
            if let Some((text, bad)) = &f.note {
                ui.add_space(4.0);
                note(ui, text, *bad, &pal);
            }
            let anew = old.settings.enabled && f.settings.enabled && (f.settings.model.trim() != old.settings.model || f.settings.text_prefix.trim() != old.settings.text_prefix);
            let off = old.settings.enabled && !f.settings.enabled;
            let ask = info.files + info.pads > 0 && (anew || off);
            if f.sure && ask {
                ui.add_space(4.0);
                let words = if off { t("Switched off, what was made for search by meaning is removed. Switched on again later, all text is sent again.") } else { t("With another model or other words before a text, everything is made anew: all text is sent again. Until then fewer files are found by meaning.") };
                ui.add(egui::Label::new(RichText::new(words).font(font(12.5)).color(pal.text)).wrap());
            }
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if f.sure && ask {
                    save = primary_button(ui, if off { t("Switch off") } else { t("Make anew") }, None, None).clicked();
                    if soft_button(ui, t("Cancel"), None, &pal, false).clicked() {
                        f.throw_away();
                    }
                    return;
                }
                let pressed = std::mem::take(&mut f.press);
                if !env.all(EMBEDDINGS) && (ui.add_enabled_ui(f.dirty(), |ui| primary_button(ui, t("Save"), None, None)).inner.clicked() || pressed) {
                    f.note = None;
                    f.sure = ask;
                    save = !ask;
                }
                if f.trying {
                    ui.spinner();
                } else if soft_button(ui, t("Test"), None, &pal, false).on_hover_text(t("Asks the embedding server with what is typed here, saved or not")).clicked() {
                    test = true;
                }
            });
        });
        if save {
            let again = again.clone();
            self.forms.meaning.sure = false;
            let s = self.forms.meaning.to_send();
            let sent = self.forms.meaning.snap();
            let key_sent = self.forms.meaning.key.clone();
            self.admin_op(AdminOp::SaveMeaning(s), move |app, r| {
                again();
                let f = &mut app.forms.meaning;
                f.note = Some(match r {
                    Ok(()) => {
                        f.sent(sent, &key_sent);
                        (t("Saved").into(), false)
                    }
                    Err(e) => (e, true),
                });
            });
        }
        if test {
            self.forms.meaning.trying = true;
            self.forms.meaning.note = None;
            let s = self.forms.meaning.to_send();
            self.post("/api/meaning-try", &s, |app, r: Result<String, String>| {
                let f = &mut app.forms.meaning;
                f.trying = false;
                f.note = Some(match r {
                    Ok(said) => (said, false),
                    Err(e) => (e, true),
                });
            });
        }
    }
}
