//! Keys for other programs: the card in a person's Settings (their keys, a new one shown once, ending one)
//! and the control panel's page of everyone's keys. A key itself is only ever in the box right after it
//! was made, and is forgotten when the box is closed.

use crate::app::FileflopApp;
use crate::icons::Icon;
use crate::theme::{font, mono, Pal};
use crate::widgets::*;
use eframe::egui::{self, CornerRadius, Frame, Margin, RichText, Stroke, Ui};
use fileflop_shared::api::{KeyAnswer, KeyInfo, KeyOp};
use fileflop_shared::model::human_time;
use std::sync::{Arc, Mutex};

pub const PAGE: super::Page = super::Page { id: "keys", title: "Keys and the API", line: "Keys let other programs use Fileflop through its API. End one to shut its program out.", icon: Icon::Key, draw: FileflopApp::keys_page };

/// The most keys a person may have (the server says so too).
const MOST_KEYS: usize = 20;
/// The lists are asked again after this long.
const AGAIN: f64 = 30.0;

#[derive(Default)]
struct KeysView {
    /// Whose they are: the person signed in when they were asked. Another person starts afresh.
    who: String,
    keys: Vec<KeyInfo>,
    at: Option<f64>,
    error: Option<String>,
    /// "New key…" was pressed: the form is open.
    making: bool,
    name: String,
    change: bool,
    last_day: String,
    /// The key just made, shown once.
    shown: Option<String>,
    /// "How to use a key" is unfolded.
    help: bool,
    /// "End it" was pressed once for this key: asks again.
    ending: Option<String>,
}

/// What the card or the page shows, for the person signed in now: a new key shown to someone who then
/// signed out is never shown to the next person in the same browser.
fn kept(ui: &Ui, key: &str, who: &str) -> Arc<Mutex<KeysView>> {
    let view = ui.ctx().data_mut(|d| d.get_temp_mut_or_insert_with(egui::Id::unique(if key == "all" { "keys-view-all" } else { "keys-view-mine" }), || Arc::new(Mutex::new(KeysView::default()))).clone());
    {
        let mut v = view.lock().unwrap();
        if v.who != who {
            *v = KeysView { who: who.to_string(), ..KeysView::default() };
        }
    }
    view
}

/// "Made 3 days ago  ·  last used 2 hours ago  ·  works until 2027-03-31  ·  ffk_3fa9…"
fn line_of(k: &KeyInfo) -> String {
    let used = if k.last_used == 0 { "never used".to_string() } else { format!("last used {}", human_time(k.last_used)) };
    let until = if k.last_day.is_empty() { "no last day".to_string() } else { format!("last day {}", k.last_day) };
    format!("Made {}  ·  {used}  ·  {until}  ·  {}…", human_time(k.made), k.start)
}

fn kind_of(k: &KeyInfo) -> &'static str {
    if k.change {
        "look and change"
    } else {
        "look only"
    }
}

/// A key's row: its name and kind, the line under it, and "End it", which asks again.
fn key_row(ui: &mut Ui, k: &KeyInfo, owner: bool, view: &mut KeysView, pal: &Pal) -> bool {
    let mut end = false;
    ui.add_space(6.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        if owner {
            ui.label(RichText::new(&k.owner).font(font(13.5)).color(pal.subtle));
        }
        ui.label(RichText::new(&k.name).font(font(14.0)).color(pal.text));
        tag(ui, kind_of(k), pal);
    });
    small(ui, &line_of(k), pal);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        if view.ending.as_deref() == Some(k.id.as_str()) {
            if soft_button(ui, "End the key", Some(Icon::Trash), pal, true).clicked() {
                end = true;
            }
            if soft_button(ui, "Cancel", None, pal, false).clicked() {
                view.ending = None;
            }
            small(ui, "A program using it is refused from then on. This can't be undone.", pal);
        } else if soft_button(ui, "End it", None, pal, true).clicked() {
            view.ending = Some(k.id.clone());
        }
    });
    ui.add_space(4.0);
    end
}

impl FileflopApp {
    fn ask_keys(&self, view: &Arc<Mutex<KeysView>>, all: bool, now: f64) {
        view.lock().unwrap().at = Some(now);
        let v = view.clone();
        let asked_for = view.lock().unwrap().who.clone();
        self.get(if all { "/api/keys/all" } else { "/api/keys" }.into(), move |_app, r: Result<Vec<KeyInfo>, String>| {
            let mut v = v.lock().unwrap();
            if v.who != asked_for {
                // (Someone else signed in meanwhile.)
                return;
            }
            match r {
                Ok(keys) => {
                    v.keys = keys;
                    v.error = None;
                }
                Err(e) => v.error = Some(e),
            }
        });
    }

    fn end_key(&self, view: &Arc<Mutex<KeysView>>, id: String, all: bool, now: f64) {
        let v = view.clone();
        let asked_for = view.lock().unwrap().who.clone();
        self.post("/api/keys", &KeyOp::End { id }, move |app, r: Result<KeyAnswer, String>| {
            let ended = {
                let mut v = v.lock().unwrap();
                if v.who != asked_for {
                    // (Someone else signed in meanwhile.)
                    return;
                }
                v.ending = None;
                match r {
                    Ok(a) => {
                        if !all {
                            v.keys = a.keys;
                            // The key still in its "shown once" box was the one ended: the box goes too.
                            if v.shown.as_ref().is_some_and(|s| !v.keys.iter().any(|k| s.starts_with(&k.start))) {
                                v.shown = None;
                            }
                        }
                        v.error = None;
                        true
                    }
                    Err(e) => {
                        v.error = Some(e);
                        false
                    }
                }
            };
            if ended {
                app.toast("The key is ended");
            }
            if all {
                app.ask_keys(&v, true, now);
            }
        });
    }

    /// The card in Settings: the person's keys, "New key…", and a new key shown once.
    pub fn my_keys_card(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let me = self.user.as_ref().map(|u| u.id.clone()).unwrap_or_default();
        let view = kept(ui, "mine", &me);
        let now = ui.input(|i| i.time);
        let due = view.lock().unwrap().at.map(|t| now - t > AGAIN).unwrap_or(true);
        if due {
            #[cfg(not(target_arch = "wasm32"))]
            sample_shown(&view);
            self.ask_keys(&view, false, now);
        }
        let mut v = view.lock().unwrap();
        let mut ops: Vec<KeyOp> = Vec::new();
        // This Fileflop's own address, as the person's browser knows it.
        let base = self.state.as_ref().map(|s| s.public_url.trim_end_matches('/').to_string()).filter(|u| !u.is_empty()).unwrap_or_else(|| "https://files.example.com".into());
        card(ui, &pal, |ui| {
            ui.set_min_width(ui.available_width());
            caption(ui, "Keys for other programs", &pal);
            ui.add_space(4.0);
            small(ui, "A key lets a script or another program use your files as you, without your password. It can't change your password, make keys or open the control panel.", &pal);
            ui.add_space(6.0);

            if let Some(key) = v.shown.clone() {
                Frame::new().fill(pal.raised).stroke(Stroke::new(1.0, pal.accent)).corner_radius(CornerRadius::same(10)).inner_margin(Margin::same(12)).show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.label(RichText::new("Your new key").font(font(13.5)).color(pal.text));
                    ui.add_space(4.0);
                    ui.add(egui::Label::new(RichText::new(&key).font(mono(13.0)).color(pal.accent)).wrap());
                    ui.add_space(6.0);
                    small(ui, "Copy it now: it won't be shown again. Keep it as you would a password.", &pal);
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        if primary_button(ui, "Copy", Some(Icon::Copy), None).clicked() {
                            ui.ctx().copy_text(key.clone());
                            self.toast("Key copied");
                        }
                        if soft_button(ui, "Done", None, &pal, false).clicked() {
                            v.shown = None;
                        }
                    });
                });
                ui.add_space(8.0);
            }

            if let Some(e) = &v.error {
                note(ui, e, true, &pal);
            }
            if v.keys.is_empty() {
                small(ui, "You have no keys.", &pal);
            }
            let keys = v.keys.clone();
            for k in &keys {
                if key_row(ui, k, false, &mut v, &pal) {
                    ops.push(KeyOp::End { id: k.id.clone() });
                }
            }
            ui.add_space(6.0);

            if v.making {
                field(ui, "Name", &mut v.name, false, "Backup script", &pal);
                ui.add_space(6.0);
                ui.label(RichText::new("What it may do").font(font(12.5)).color(pal.subtle));
                let current = if v.change { "change" } else { "look" };
                if let Some(pick) = segmented(ui, &[("look", "Look only"), ("change", "Look and change")], current, &pal) {
                    v.change = pick == "change";
                }
                ui.add_space(6.0);
                field(ui, "Last day", &mut v.last_day, false, "2027-03-31, or empty for no end", &pal);
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    if primary_button(ui, "Make the key", Some(Icon::Lock), None).clicked() {
                        ops.push(KeyOp::Make { name: v.name.clone(), change: v.change, last_day: v.last_day.clone() });
                    }
                    if soft_button(ui, "Cancel", None, &pal, false).clicked() {
                        v.making = false;
                    }
                });
            } else if v.keys.len() < MOST_KEYS {
                if soft_button(ui, "New key…", Some(Icon::Plus), &pal, false).clicked() {
                    v.making = true;
                    v.name.clear();
                    v.last_day.clear();
                    v.change = false;
                    v.shown = None;
                }
            } else {
                small(ui, "You have 20 keys, the most there may be. End one to make another.", &pal);
            }

            // How a program uses a key: the address, the header, and one request to start from.
            ui.add_space(10.0);
            if soft_button(ui, if v.help { "Hide how to use a key" } else { "How to use a key" }, if v.help { None } else { Some(Icon::Down) }, &pal, false).clicked() {
                v.help = !v.help;
            }
            if v.help {
                ui.add_space(8.0);
                small(ui, "A program sends the key in one header with every request. This lists your places:", &pal);
                ui.add_space(4.0);
                code_lines(ui, &[format!("curl -H \"Authorization: Bearer ffk_…\" {base}/api/state")], &pal);
                ui.add_space(8.0);
                small(ui, "What is in a folder, and a file itself (the place is an id from the answer above):", &pal);
                ui.add_space(4.0);
                code_lines(ui, &[format!("{base}/api/list?root=<place>&path=/"), format!("{base}/api/file?root=<place>&path=/notes.txt&mode=download")], &pal);
                ui.add_space(8.0);
                small(ui, "A change is a POST that also carries the header X-Fileflop: 1, and needs a key that may change things. This uploads a file:", &pal);
                ui.add_space(4.0);
                code_lines(ui, &[format!("curl -X POST -H \"Authorization: Bearer ffk_…\" -H \"X-Fileflop: 1\" --data-binary @notes.txt \"{base}/api/upload?root=<place>&dir=/&name=notes.txt\"")], &pal);
                ui.add_space(8.0);
                small(ui, "Every request is described in docs/API.md, which comes with Fileflop.", &pal);
            }
        });
        drop(v);
        for op in ops {
            match op {
                KeyOp::End { id } => self.end_key(&view, id, false, now),
                make => {
                    let v = view.clone();
                    let asked_for = view.lock().unwrap().who.clone();
                    self.post("/api/keys", &make, move |_app, r: Result<KeyAnswer, String>| {
                        let mut v = v.lock().unwrap();
                        if v.who != asked_for {
                            // (Someone else signed in meanwhile.)
                            return;
                        }
                        match r {
                            Ok(a) => {
                                v.keys = a.keys;
                                v.shown = a.made;
                                v.making = false;
                                v.error = None;
                            }
                            Err(e) => v.error = Some(e),
                        }
                    });
                }
            }
        }
    }

    /// The control panel's page: everyone's keys (never the keys themselves), each with "End it".
    fn keys_page(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let me = self.user.as_ref().map(|u| u.id.clone()).unwrap_or_default();
        let view = kept(ui, "all", &me);
        let now = ui.input(|i| i.time);
        let due = view.lock().unwrap().at.map(|t| now - t > AGAIN).unwrap_or(true);
        if due {
            self.ask_keys(&view, true, now);
        }
        let mut v = view.lock().unwrap();
        let mut end = None;
        card(ui, &pal, |ui| {
            ui.set_min_width(ui.available_width());
            caption(ui, "Everyone's keys", &pal);
            ui.add_space(4.0);
            small(ui, "Each person makes their own keys in My settings; a key can do what its person may, and no more. When a person is switched off, their keys stop working too. \"How to use a key\" in Settings shows this Fileflop's address for programs (its API) with examples.", &pal);
            ui.add_space(4.0);
            if let Some(e) = &v.error {
                note(ui, e, true, &pal);
            }
            if v.keys.is_empty() {
                small(ui, "Nobody has made a key.", &pal);
            }
            let keys = v.keys.clone();
            for (i, k) in keys.iter().enumerate() {
                if i > 0 {
                    ui.painter().hline(ui.max_rect().x_range(), ui.cursor().min.y, Stroke::new(1.0, pal.border));
                }
                if key_row(ui, k, true, &mut v, &pal) {
                    end = Some(k.id.clone());
                }
            }
        });
        drop(v);
        if let Some(id) = end {
            self.end_key(&view, id, true, now);
        }
    }
}

/// For pictures (FILEFLOP_SHOT_KEYS=shown): the box of a new key, with a made-up key that works nowhere.
#[cfg(not(target_arch = "wasm32"))]
fn sample_shown(view: &Arc<Mutex<KeysView>>) {
    let mut v = view.lock().unwrap();
    if v.at.is_none() && std::env::var("FILEFLOP_SHOT_KEYS").as_deref() == Ok("shown") {
        v.shown = Some(format!("ffk_{}", "0123456789abcdef".repeat(4)));
    }
}

/// Lines for a terminal: one face for all characters, wrapped where they don't fit, and selectable to copy.
fn code_lines(ui: &mut Ui, lines: &[String], pal: &Pal) {
    Frame::new().fill(pal.raised).stroke(Stroke::new(1.0, pal.border)).corner_radius(CornerRadius::same(8)).inner_margin(Margin::symmetric(10, 8)).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 4.0;
        for line in lines {
            ui.add(egui::Label::new(RichText::new(line).font(mono(12.0)).color(pal.text)).wrap().selectable(true));
        }
    });
}
