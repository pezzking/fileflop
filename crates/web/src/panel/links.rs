//! The control panel's page of every sharing link of everyone: who made it, what it shares, when, its last
//! day, how often it was used, and "Revoke". The server gives only a link's first characters, never the
//! whole of it, and a link is ended by an id.

use crate::lang::{t, tf, tl, tn};
use crate::app::FileflopApp;
use crate::icons::Icon;
use crate::theme::font;
use crate::widgets::*;
use eframe::egui::{self, RichText, Ui};
use fileflop_shared::api::{AdminOp, LinkInfo};
use fileflop_shared::env::LINK_DAYS;
use fileflop_shared::model::human_time;
use std::sync::{Arc, Mutex};

pub const PAGE: super::Page = super::Page {
    id: "links", title: tl("Sharing links"), line: tl("Public links people made. Revoke one to stop it working for whoever has it."), icon: Icon::Link, draw: FileflopApp::links_page,
    kind: super::Kind::List,
    words: &[("", &[tl("Revoke the link"), tl("Links have no passwords"), tl("Find a link, person or folder"), tl("Downloads"), tl("New links work for"), tl("Days a link works"), tl("Never end")])],
    env: &[("", &[LINK_DAYS])],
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
    /// What is typed to find a link.
    find: String,
}

fn downloads(n: u64) -> String {
    tn(n, "1 download", "{n} downloads")
}

/// The columns of the table of links, and which go first when the room is short.
fn link_cols() -> [TableCol; 6] {
    [
        TableCol { label: t("In"), width: 150.0, grow: false },
        TableCol { label: t("By"), width: 90.0, grow: false },
        TableCol { label: t("Made"), width: 90.0, grow: false },
        TableCol { label: t("Expires"), width: 110.0, grow: false },
        TableCol { label: t("Downloads"), width: 80.0, grow: false },
        TableCol { label: t("Starts"), width: 70.0, grow: false },
    ]
}
const LINK_DROP: [usize; 6] = [5, 2, 0, 4, 1, 3];

/// A link's value in column `i`: alone under its head (`in_table`), or with words that say what it is (in
/// the second line, when its column didn't fit).
fn cell_of(l: &LinkInfo, i: usize, in_table: bool) -> String {
    let ends = match l.ends {
        _ if l.ended => t("expired").to_string(),
        Some(at) => human_time(at),
        None => t("never").to_string(),
    };
    match (i, in_table) {
        (0, true) => l.place.clone(),
        (0, false) => tf("in {place}", &[("place", &l.place)]),
        (1, _) if l.by.is_empty() => if in_table { t("not known").into() } else { t("by: not known").into() },
        (1, true) => l.by.clone(),
        (1, false) => tf("by {name}", &[("name", &l.by)]),
        (2, true) => human_time(l.made),
        (2, false) => tf("made {when}", &[("when", &human_time(l.made))]),
        (3, true) => ends,
        (3, false) if l.ended => ends,
        (3, false) if l.ends.is_none() => t("never expires").into(),
        (3, false) => tf("expires {when}", &[("when", &ends)]),
        (4, true) => l.downloads.to_string(),
        (4, false) => downloads(l.downloads),
        _ => format!("{}…", l.start),
    }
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

    /// "New links work for": the days a new link starts with, for everyone (the Share dialog and the quick
    /// share). Set by the environment: shown locked.
    fn link_days_choice(&mut self, ui: &mut Ui, pal: &crate::theme::Pal) {
        let days = self.server_settings().link_days;
        if let Some(tip) = self.admin.env.lock(LINK_DAYS) {
            let shown = match days {
                0 => t("Never end").to_string(),
                n => tn(n, "1 day", "{n} days"),
            };
            locked_field(ui, t("New links work for"), &shown, false, set_var(&self.admin.env, LINK_DAYS), &tip, pal);
        } else {
            ui.label(RichText::new(t("New links work for")).font(font(12.5)).color(pal.subtle));
            ui.add_space(2.0);
            let own = (![1, 7, 30, 90, 365, 0].contains(&days)).then(|| (days.to_string(), tn(days, "1 day", "{n} days")));
            let mut choices: Vec<(&str, &str)> = vec![("1", t("1 day")), ("7", t("7 days")), ("30", t("30 days")), ("90", t("90 days")), ("365", t("1 year"))];
            if let Some((key, label)) = &own {
                choices.push((key.as_str(), label.as_str()));
            }
            choices.push(("0", t("Never end")));
            if let Some(pick) = segmented(ui, &choices, &days.to_string(), pal) {
                let n: u64 = pick.parse().unwrap_or(30);
                if let Some(st) = &mut self.state {
                    st.server.link_days = n;
                }
                self.admin_op(AdminOp::SetLinkDays { days: n }, move |app, r| {
                    match r {
                        Ok(()) if n == 0 => app.toast(t("New links don't end.")),
                        Ok(()) => app.toast(tn(n, "New links work for 1 day.", "New links work for {n} days.")),
                        Err(e) => app.oops(e),
                    }
                    app.load_state();
                });
            }
        }
        small(ui, t("Days a link works when it is made, also in the Share dialog. Links made before keep their own last day."), pal);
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
            ui.add_space(10.0);
            self.link_days_choice(ui, &pal);
            ui.add_space(4.0);
            small(ui, t("Links have no passwords. Only the first characters of each link are shown."), &pal);
            if let Some(e) = &v.error {
                note(ui, e, true, &pal);
            }
        });
        ui.add_space(10.0);
        card(ui, &pal, |ui| {
            ui.set_min_width(ui.available_width());
            if v.links.is_empty() && v.error.is_none() {
                if v.at.is_some() {
                    empty_state(ui, PAGE.icon, t("No sharing links yet"), t("People make them from a file's or folder's menu, with Share."), None, &pal);
                } else {
                    small(ui, t("Asking the server…"), &pal);
                }
                return;
            }
            ui.horizontal(|ui| {
                ui.set_min_height(36.0);
                let n = v.links.len();
                let words = tn(n, "1 link", "{n} links");
                let room = ui.available_width() - text_width(ui.painter(), &words, font(12.5)) - 20.0;
                find_field(ui, &mut v.find, t("Find a link, person or folder"), room);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(RichText::new(words).font(font(12.5)).color(pal.subtle));
                });
            });
            ui.add_space(4.0);
            let q = v.find.trim().to_lowercase();
            let links: Vec<LinkInfo> = v.links.iter().filter(|l| q.is_empty() || [&l.path, &l.place, &l.by].iter().any(|t| t.to_lowercase().contains(&q))).cloned().collect();
            if links.is_empty() {
                small(ui, t("No link matches that."), &pal);
                return;
            }
            let cols = link_cols();
            let fit = fit_table(ui.available_width(), 40.0, 100.0, 200.0, &cols, &LINK_DROP);
            table_head(ui, &fit, t("What"), &cols, &pal);
            ui.spacing_mut().item_spacing.y = 2.0;
            for l in &links {
                let cells: Vec<(String, egui::Color32, bool)> = (0..cols.len()).map(|i| (cell_of(l, i, fit.cols[i].is_some()), if i == 3 && l.ended { pal.danger } else { pal.subtle }, false)).collect();
                let row = RowLook { mark: RowMark::Icon(Icon::Link), name: &l.path, off: l.ended, tags: &[], second: "", cells: &cells };
                let r = list_row(ui, &fit, &row, false, &pal);
                let asking = v.ending.as_deref() == Some(l.id.as_str());
                if !asking && row_action(ui, r.rect, &fit, t("Revoke"), &pal) {
                    v.ending = Some(l.id.clone());
                }
                if asking {
                    match revoke_step(ui, t("Revoke the link"), t("It stops working at once. This can't be undone."), &pal) {
                        Some(true) => end = Some(l.id.clone()),
                        Some(false) => v.ending = None,
                        None => {}
                    }
                }
            }
        });
        v.ending = v.ending.take().filter(|_| end.is_none());
        drop(v);
        if let Some(id) = end {
            let view = view.clone();
            self.admin_op(AdminOp::EndLink { id }, move |app, r| {
                match r {
                    Ok(()) => app.toast(t("Link revoked")),
                    Err(e) => view.lock().unwrap().error = Some(e),
                }
                // (Also the person's own list of links, should it be theirs.)
                app.reload();
                app.ask_links(&view, now);
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link(ends: Option<u64>, ended: bool, by: &str) -> LinkInfo {
        LinkInfo { id: "x".into(), start: "Ab3x".into(), by: by.into(), place: "alice's files".into(), path: "/plan.txt".into(), made: 0, ends, ended, downloads: 1 }
    }

    #[test]
    fn a_cell_says_what_it_is_only_when_it_moved_under_the_name() {
        let l = link(None, false, "alice");
        assert_eq!(cell_of(&l, 0, true), "alice's files");
        assert_eq!(cell_of(&l, 0, false), "in alice's files");
        assert_eq!(cell_of(&l, 1, false), "by alice");
        assert_eq!(cell_of(&l, 3, true), "never");
        assert_eq!(cell_of(&l, 3, false), "never expires");
        assert_eq!(cell_of(&l, 4, false), "1 download");
        assert_eq!(cell_of(&l, 5, true), "Ab3x…");
        assert_eq!(cell_of(&link(Some(5), true, ""), 3, false), "expired");
        assert_eq!(cell_of(&link(None, false, ""), 1, false), "by: not known");
    }
}
