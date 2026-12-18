//! The control panel's activity log: who signed in and from where, what happened to files, sharing links
//! and changes to people and settings, newest first, filtered by person, kind and day. Also the short list
//! of a person's own sign-ins in Settings.

use crate::lang::{t, tf, tl};
use crate::app::FileflopApp;
use crate::icons::Icon;
use crate::net;
use crate::theme::{font, Pal};
use crate::views::menu_check;
use crate::widgets::*;
use eframe::egui::{self, Align, Layout, RichText, Ui};
use fileflop_shared::api::{log_day, LogEvent, LogGroup, LogKind, LogPage};
use std::sync::{Arc, Mutex};

pub const PAGE: super::Page = super::Page {
    id: "log", title: tl("Audit log"), line: tl("Sign-ins and changes to files, links, people and settings."), icon: Icon::Clock, draw: FileflopApp::log_page,
    kind: super::Kind::List,
    words: &[("", &[tl("Find in the log"), tl("Load older")])],
    env: &[],
    tag: None,
    unsaved: None,
};

/// The most characters searched for (the server cuts there too).
const FIND_MOST: usize = 200;
/// After this pause in typing, the words are asked for.
const FIND_PAUSE: f64 = 0.4;

/// Days offered in the filter (the log keeps 90 by default; older ones with "All dates").
const DAYS_OFFERED: u32 = 31;
/// A person's own sign-ins are asked again after this long.
const MINE_AGAIN: f64 = 60.0;

/// What the list shows and what it asked for.
#[derive(Default)]
struct LogView {
    /// The filter: an account's id, a kind (`LogGroup::key`), a day (days before today).
    who: String,
    kind: String,
    day: Option<u32>,
    /// What is typed in "Find in the log", and the words asked for (after a pause in typing, or Enter).
    typed: String,
    typed_at: f64,
    words: String,
    /// The filter of the events shown (None: nothing asked yet).
    shown: Option<(String, String, Option<u32>, String)>,
    events: Vec<LogEvent>,
    next: Option<String>,
    loading: bool,
    error: Option<String>,
    /// Counts the questions; an answer to an older one is dropped.
    asked: u64,
    people_asked: bool,
}

/// The person's own sign-ins.
#[derive(Default)]
struct Mine {
    events: Vec<LogEvent>,
    at: Option<f64>,
    error: Option<String>,
}

fn kept<T: Default + Send + 'static>(ui: &Ui, key: &str) -> Arc<Mutex<T>> {
    ui.ctx().data_mut(|d| d.get_temp_mut_or_insert_with(egui::Id::unique(key), || Arc::new(Mutex::new(T::default()))).clone())
}

fn who_of(e: &LogEvent) -> String {
    if !e.who.is_empty() {
        e.who_shown().to_string()
    } else if e.kind == LogKind::LinkUsed {
        t("Someone with the link").into()
    } else {
        t("Someone").into()
    }
}

fn is_bad(k: LogKind) -> bool {
    matches!(k, LogKind::SignInFailed | LogKind::SignInSlowed | LogKind::KeyRefused)
}

impl FileflopApp {
    /// Asks for the first page of what the filter says, or (`older`) the next page.
    fn ask_log(&self, view: &Arc<Mutex<LogView>>, older: bool) {
        let url = {
            let mut v = view.lock().unwrap();
            let filter = (v.who.clone(), v.kind.clone(), v.day, v.words.clone());
            v.asked += 1;
            v.loading = true;
            if !older {
                v.shown = Some(filter.clone());
                v.events.clear();
                v.next = None;
            }
            let mut params: Vec<(&str, String)> = vec![("who", filter.0), ("kind", filter.1), ("q", filter.3)];
            if let Some(d) = filter.2 {
                let (_, from, until) = log_day(d);
                params.push(("from", from.to_string()));
                params.push(("until", until.to_string()));
            }
            if older {
                params.push(("before", v.next.clone().unwrap_or_default()));
            }
            let params: Vec<(&str, &str)> = params.iter().filter(|(_, v)| !v.is_empty()).map(|(k, v)| (*k, v.as_str())).collect();
            net::url("/api/log", &params)
        };
        let (view, ticket) = (view.clone(), view.lock().unwrap().asked);
        self.get(url, move |_app, r: Result<LogPage, String>| {
            let mut v = view.lock().unwrap();
            if v.asked != ticket {
                return;
            }
            v.loading = false;
            match r {
                Ok(page) => {
                    v.events.extend(page.events);
                    v.next = page.next;
                    v.error = None;
                }
                Err(e) => v.error = Some(e),
            }
        });
    }

    fn log_page(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let view = kept::<LogView>(ui, "activity-log");
        if !std::mem::replace(&mut view.lock().unwrap().people_asked, true) && self.admin.users.is_empty() {
            self.load_admin();
        }
        let wanted = {
            let v = view.lock().unwrap();
            Some((v.who.clone(), v.kind.clone(), v.day, v.words.clone()))
        };
        if view.lock().unwrap().shown != wanted {
            self.ask_log(&view, false);
        }

        // Words to find (the server searches every day kept), then the filters: person, kind, day.
        let now = ui.input(|i| i.time);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
            let mut v = view.lock().unwrap();
            let field = ui.add(egui::TextEdit::singleline(&mut v.typed).hint_text(t("Find in the log")).char_limit(FIND_MOST).desired_width(260.0_f32.min(ui.available_width())).font(font(13.5)).margin(egui::Margin::symmetric(10, 6)));
            if field.changed() {
                v.typed_at = now;
            }
            let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if v.typed.trim() != v.words && (enter || now - v.typed_at > FIND_PAUSE) {
                v.words = v.typed.trim().to_string();
            } else if v.typed.trim() != v.words {
                ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(FIND_PAUSE));
            }
            let people: Vec<(String, String)> = self.admin.users.iter().map(|u| (u.id.clone(), if u.display.trim().is_empty() { u.name.clone() } else { u.display.trim().to_string() })).collect();
            let who = people.iter().find(|(id, _)| *id == v.who).map(|(_, n)| n.clone()).unwrap_or_else(|| t("All people").into());
            let b = soft_button(ui, &who, Some(Icon::Down), &pal, false);
            egui::Popup::menu(&b).show(|ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                ui.set_max_width(230.0);
                if menu_check(ui, v.who.is_empty(), t("All people"), &pal) {
                    v.who.clear();
                }
                for (id, name) in &people {
                    if menu_check(ui, v.who == *id, name, &pal) {
                        v.who = id.clone();
                    }
                }
            });
            let kind = LogGroup::from_key(&v.kind).map(|g| g.label()).unwrap_or(t("All events"));
            let b = soft_button(ui, kind, Some(Icon::Down), &pal, false);
            egui::Popup::menu(&b).show(|ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                ui.set_max_width(230.0);
                if menu_check(ui, v.kind.is_empty(), t("All events"), &pal) {
                    v.kind.clear();
                }
                for g in LogGroup::ALL {
                    if menu_check(ui, v.kind == g.key(), g.label(), &pal) {
                        v.kind = g.key().to_string();
                    }
                }
            });
            let day = v.day.map(|d| log_day(d).0).unwrap_or_else(|| t("All dates").into());
            let b = soft_button(ui, &day, Some(Icon::Down), &pal, false);
            egui::Popup::menu(&b).show(|ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                ui.set_max_width(230.0);
                egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                    if menu_check(ui, v.day.is_none(), t("All dates"), &pal) {
                        v.day = None;
                    }
                    for d in 0..DAYS_OFFERED {
                        if menu_check(ui, v.day == Some(d), &log_day(d).0, &pal) {
                            v.day = Some(d);
                        }
                    }
                });
            });
            let filtered = !v.who.is_empty() || !v.kind.is_empty() || v.day.is_some() || !v.typed.is_empty();
            if filtered && soft_button(ui, t("Show all"), None, &pal, false).clicked() {
                (v.who, v.kind, v.day) = (String::new(), String::new(), None);
                v.typed.clear();
                v.words.clear();
            }
        });
        ui.add_space(10.0);

        let (events, more, loading, error, words) = {
            let v = view.lock().unwrap();
            (v.events.clone(), v.next.is_some(), v.loading, v.error.clone(), v.words.clone())
        };
        card(ui, &pal, |ui| {
            ui.set_min_width(ui.available_width());
            if let Some(e) = &error {
                note(ui, e, true, &pal);
            } else if events.is_empty() && loading {
                small(ui, t("Loading…"), &pal);
            } else if events.is_empty() && !words.is_empty() {
                small(ui, &tf("Nothing in the log has \"{words}\". Try fewer words, or another person, kind or date.", &[("words", &words)]), &pal);
            } else if events.is_empty() {
                small(ui, t("No matching events. Choose another person, kind or date."), &pal);
            }
            // In a wide page: one line an event, in columns, so the eye runs down "when", "who" or "what".
            let columns = ui.available_width() >= 560.0;
            if columns {
                ui.spacing_mut().item_spacing.y = 0.0;
            }
            for (i, e) in events.iter().enumerate() {
                if columns {
                    event_line(ui, e, &pal);
                } else {
                    if i > 0 {
                        menu_line(ui, &pal);
                    }
                    event_row(ui, e, &pal);
                }
            }
        });
        if more {
            ui.add_space(10.0);
            if soft_button(ui, if loading { t("Loading…") } else { t("Load older") }, None, &pal, false).clicked() && !loading {
                self.ask_log(&view, true);
            }
        }
        ui.add_space(8.0);
        small(ui, t("Kept on the server in the data folder, one file a day. Passwords, tokens and what is in files are never written there."), &pal);
    }

    /// Settings: the person's own last sign-ins, and refused ones with their name.
    pub fn my_sign_ins_card(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let mine = kept::<Mine>(ui, "my-sign-ins");
        let now = ui.input(|i| i.time);
        let due = mine.lock().unwrap().at.map(|t| now - t > MINE_AGAIN).unwrap_or(true);
        if due {
            mine.lock().unwrap().at = Some(now);
            let m = mine.clone();
            self.get("/api/log/mine".into(), move |_app, r: Result<LogPage, String>| {
                let mut m = m.lock().unwrap();
                match r {
                    Ok(p) => {
                        m.events = p.events;
                        m.error = None;
                    }
                    Err(e) => m.error = Some(e),
                }
            });
        }
        let (events, error) = {
            let m = mine.lock().unwrap();
            (m.events.clone(), m.error.clone())
        };
        card(ui, &pal, |ui| {
            ui.set_min_width(ui.available_width());
            caption(ui, crate::lang::t("Your sign-ins"), &pal);
            ui.add_space(4.0);
            if let Some(e) = &error {
                note(ui, e, true, &pal);
            } else if events.is_empty() {
                small(ui, crate::lang::t("None in the log yet."), &pal);
            } else {
                small(ui, crate::lang::t("The last times you signed in, and tries with your name that were refused. One you don't know? Change your password."), &pal);
                ui.add_space(4.0);
            }
            for e in &events {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    ui.label(RichText::new(fileflop_shared::model::human_time(e.at)).font(font(13.0)).color(pal.subtle));
                    ui.label(RichText::new(e.sentence()).font(font(13.5)).color(if is_bad(e.kind) { pal.danger } else { pal.text }));
                    if !e.from.is_empty() {
                        ui.label(RichText::new(crate::lang::tf("from {address}", &[("address", &e.from)])).font(font(13.0)).color(pal.subtle));
                    }
                });
            }
        });
    }
}

/// " (alice)": the sign-in name beside a full name; nothing when there is no full name.
fn login_of(e: &LogEvent) -> String {
    if e.who_name.is_empty() {
        String::new()
    } else {
        format!(" ({})", e.who)
    }
}

/// One event on one line of columns: when, who, what (and to what, fainter), and where from at the right.
/// What doesn't fit is cut, and shown whole when the pointer rests on the line.
fn event_line(ui: &mut Ui, e: &LogEvent, pal: &Pal) {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 30.0), egui::Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }
    let p = ui.painter();
    if resp.hovered() {
        p.rect_filled(rect.expand2(egui::vec2(6.0, 0.0)), egui::CornerRadius::same(6), pal.hover);
    } else {
        p.hline(rect.x_range(), rect.bottom(), egui::Stroke::new(1.0, pal.border.gamma_multiply(0.5)));
    }
    let y = rect.center().y;
    let at = |x: f32, g: std::sync::Arc<egui::Galley>, ink| p.galley(egui::Pos2::new(x, y - g.size().y / 2.0), g, ink);
    let time = fileflop_shared::model::human_time(e.at);
    at(rect.min.x, elided(p, &time, font(12.5), pal.subtle, 112.0), pal.subtle);
    let who = who_of(e);
    at(rect.min.x + 122.0, elided(p, &who, font(13.0), pal.text, 112.0), pal.text);
    let from = if e.from.is_empty() { String::new() } else { tf("from {address}", &[("address", &e.from)]) };
    let from_width = if from.is_empty() { 0.0 } else { text_width(p, &from, font(12.5)) + 14.0 };
    if !from.is_empty() {
        p.text(egui::Pos2::new(rect.max.x, y), egui::Align2::RIGHT_CENTER, &from, font(12.5), pal.faint);
    }
    let left = rect.min.x + 244.0;
    let room = (rect.max.x - from_width - left).max(40.0);
    let ink = if is_bad(e.kind) { pal.danger } else { pal.text };
    let what = elided(p, &e.sentence(), font(13.0), ink, room);
    let used = what.size().x;
    at(left, what, ink);
    let object = e.object();
    if !object.is_empty() && room - used > 60.0 {
        at(left + used + 10.0, elided(p, &object, font(12.5), pal.subtle, room - used - 10.0), pal.subtle);
    }
    let mut whole = format!("{time}  ·  {who}{}  ·  {}", login_of(e), e.sentence());
    for more in [object, from] {
        if !more.is_empty() {
            whole.push_str("\n");
            whole.push_str(&more);
        }
    }
    resp.on_hover_text(whole);
}

/// One event in two lines (a narrow page): who and what happened, with the time at the right; below, what it happened to
/// and where from.
fn event_row(ui: &mut Ui, e: &LogEvent, pal: &Pal) {
    ui.spacing_mut().item_spacing.y = 2.0;
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let time = fileflop_shared::model::human_time(e.at);
        let room = ui.available_width() - text_width(ui.painter(), &time, font(12.5)) - 12.0;
        ui.allocate_ui_with_layout(egui::vec2(room.max(60.0), 20.0), Layout::left_to_right(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let who = who_of(e);
            ui.add(egui::Label::new(RichText::new(&who).font(font(13.5)).strong().color(pal.text)).truncate());
            if !e.who_name.is_empty() {
                ui.add(egui::Label::new(RichText::new(&e.who).font(font(12.0)).color(pal.subtle)).truncate());
            }
            ui.add(egui::Label::new(RichText::new(e.sentence()).font(font(13.5)).color(if is_bad(e.kind) { pal.danger } else { pal.text })).truncate());
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(RichText::new(time).font(font(12.5)).color(pal.subtle));
        });
    });
    let mut below = e.object();
    if !e.from.is_empty() {
        let from = tf("from {address}", &[("address", &e.from)]);
        below = if below.is_empty() { from } else { format!("{below}  ·  {from}") };
    }
    if !below.is_empty() {
        ui.add(egui::Label::new(RichText::new(below).font(font(12.5)).color(pal.subtle)).wrap());
    }
    ui.add_space(4.0);
}
