//! The control panel's page of every sharing link of everyone: who made it, what it shares, when, its last
//! day, how often it was used, and "Revoke". The server gives only a link's first characters, never the
//! whole of it, and a link is ended by an id.

use crate::app::FileflopApp;
use crate::icons::Icon;
use crate::theme::font;
use crate::widgets::*;
use eframe::egui::{self, RichText, Stroke, Ui};
use fileflop_shared::api::{AdminOp, LinkInfo};
use fileflop_shared::model::human_time;
use std::sync::{Arc, Mutex};

pub const PAGE: super::Page = super::Page {
    id: "links", title: "Sharing links", line: "Public links people made. Revoke one to stop it working for whoever has it.", icon: Icon::Link, draw: FileflopApp::links_page,
    kind: super::Kind::List,
    words: &[("", &["Revoke the link", "Links have no passwords"])],
    env: &[],
    tag: None,
    unsaved: None,
};

/// The list is asked again after this long while the page is shown.
const AGAIN: f64 = 30.0;

#[derive(Default)]
struct LinksView {
    /// The admin it was asked for; another one starts afresh.
    who: String,
    links: Vec<LinkInfo>,
    at: Option<f64>,
    error: Option<String>,
    /// "Revoke" was pressed once for this link: asks again.
    ending: Option<String>,
    /// The server answered once.
    seen: bool,
}

fn downloads(n: u64) -> String {
    if n == 1 {
        "1 download".into()
    } else {
        format!("{n} downloads")
    }
}

/// "In alice's files  ·  by alice  ·  made 3 Dec  ·  expires 19 Dec  ·  2 downloads  ·  Ab3x…"
fn line_of(l: &LinkInfo) -> String {
    let by = if l.by.is_empty() { "by: not known".to_string() } else { format!("by {}", l.by) };
    let ends = match l.ends {
        _ if l.ended => "expired".to_string(),
        Some(t) => format!("expires {}", human_time(t)),
        None => "never expires".to_string(),
    };
    format!("In {}  ·  {by}  ·  made {}  ·  {ends}  ·  {}  ·  {}…", l.place, human_time(l.made), downloads(l.downloads), l.start)
}

impl FileflopApp {
    /// The list of links, made afresh for another admin, and asked again when due.
    fn links_view(&self, ui: &Ui, ask: bool) -> Arc<Mutex<LinksView>> {
        let me = self.user.as_ref().map(|u| u.id.clone()).unwrap_or_default();
        let view = ui.ctx().data_mut(|d| d.get_temp_mut_or_insert_with(egui::Id::unique("links-all"), || Arc::new(Mutex::new(LinksView::default()))).clone());
        if view.lock().unwrap().who != me {
            *view.lock().unwrap() = LinksView { who: me, ..LinksView::default() };
        }
        let now = ui.input(|i| i.time);
        if ask && view.lock().unwrap().at.map(|t| now - t > AGAIN).unwrap_or(true) {
            self.ask_links(&view, now);
        }
        view
    }

    /// What the Sharing links page knows (the start page reads it).
    pub(super) fn links_known(&self, ui: &Ui, ask: bool) -> super::overview::Known<Vec<LinkInfo>> {
        let view = self.links_view(ui, ask);
        let v = view.lock().unwrap();
        match (&v.error, v.seen) {
            (Some(_), _) => super::overview::Known::Failed,
            (None, true) => super::overview::Known::Got(v.links.clone()),
            (None, false) => super::overview::Known::Waiting,
        }
    }

    fn ask_links(&self, view: &Arc<Mutex<LinksView>>, now: f64) {
        view.lock().unwrap().at = Some(now);
        let (v, asked_for) = (view.clone(), view.lock().unwrap().who.clone());
        self.get("/api/links/all".into(), move |_app, r: Result<Vec<LinkInfo>, String>| {
            let mut v = v.lock().unwrap();
            if v.who != asked_for {
                return;
            }
            match r {
                Ok(l) => {
                    v.links = l;
                    v.seen = true;
                    v.error = None;
                }
                Err(e) => v.error = Some(e),
            }
        });
    }

    fn links_page(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let view = self.links_view(ui, true);
        let now = ui.input(|i| i.time);
        let mut v = view.lock().unwrap();
        let mut end = None;
        card(ui, &pal, |ui| {
            ui.set_min_width(ui.available_width());
            self.feature_switch(ui, super::features::SHARING, false);
            ui.add_space(4.0);
            small(ui, "Anyone with a link can download what it shares, without signing in. Links have no passwords. Only the first characters of each link are shown.", &pal);
            ui.add_space(4.0);
            if let Some(e) = &v.error {
                note(ui, e, true, &pal);
            }
            if v.links.is_empty() && v.error.is_none() {
                if v.at.is_some() {
                    empty_state(ui, PAGE.icon, "No sharing links yet", "People make them from a file's or folder's menu, while sharing links are on.", None, &pal);
                } else {
                    small(ui, "Asking the server…", &pal);
                }
            }
            let links = v.links.clone();
            for (i, l) in links.iter().enumerate() {
                if i > 0 {
                    ui.painter().hline(ui.max_rect().x_range(), ui.cursor().min.y, Stroke::new(1.0, pal.border));
                }
                ui.add_space(6.0);
                ui.add(egui::Label::new(RichText::new(&l.path).font(font(14.0)).color(if l.ended { pal.subtle } else { pal.text })).wrap());
                small(ui, &line_of(l), &pal);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if v.ending.as_deref() == Some(l.id.as_str()) {
                        if soft_button(ui, "Revoke the link", Some(Icon::Trash), &pal, true).clicked() {
                            end = Some(l.id.clone());
                        }
                        if soft_button(ui, "Cancel", None, &pal, false).clicked() {
                            v.ending = None;
                        }
                        small(ui, "It stops working at once. This can't be undone.", &pal);
                    } else if soft_button(ui, "Revoke", None, &pal, true).clicked() {
                        v.ending = Some(l.id.clone());
                    }
                });
                ui.add_space(4.0);
            }
        });
        v.ending = v.ending.take().filter(|_| end.is_none());
        drop(v);
        if let Some(id) = end {
            let view = view.clone();
            self.admin_op(AdminOp::EndLink { id }, move |app, r| {
                match r {
                    Ok(()) => app.toast("Link revoked"),
                    Err(e) => view.lock().unwrap().error = Some(e),
                }
                // (Also the person's own list of links, should it be theirs.)
                app.reload();
                app.ask_links(&view, now);
            });
        }
    }
}
