//! The control panel's page about searching inside files: on or off, how much the index holds, the limits
//! it met, and "Rebuild index".

use super::draft::Draft;
use crate::lang::{t, tf, tl, tn};
use crate::app::FileflopApp;
use crate::icons::Icon;
use crate::theme::font;
use crate::widgets::*;
use eframe::egui::{self, RichText, Ui};
use fileflop_shared::api::AdminOp;
use fileflop_shared::env::EMBEDDINGS;
use fileflop_shared::model::human_size;
use fileflop_shared::search::SearchInfo;
use std::sync::{Arc, Mutex};

pub const PAGE: super::Page = super::Page {
    id: "search", title: tl("Search"), line: tl("Find words inside files, and files by what they are about."), icon: Icon::Search, draw: FileflopApp::search_page,
    kind: super::Kind::Cards,
    words: &[
        ("", &[tl("Full-text search"), tl("Rebuild index")]),
        (tl("Search by meaning"), &[tl("Address of the embedding server"), tl("Model"), tl("Before a question"), tl("Before a text"), tl("CA certificate, a file in the data folder (empty: the one for sign-in, if any)"), tl("Also what is kept encrypted")]),
    ],
    env: &[(tl("Search by meaning"), EMBEDDINGS)],
    tag: None,
    unsaved: Some(super::Unsaved { dirty: |app| app.forms.meaning.dirty(), failed: |app| app.forms.meaning.failed(), save: |app| app.forms.meaning.press = true, discard: |app| app.forms.meaning.throw_away() }),
};

/// Asked again after this long; more often while the index is being built.
const AGAIN: f64 = 20.0;
const AGAIN_BUSY: f64 = 3.0;

#[derive(Default)]
struct SearchView {
    info: Option<SearchInfo>,
    at: Option<f64>,
    error: Option<String>,
}

fn kept(ui: &Ui) -> Arc<Mutex<SearchView>> {
    ui.ctx().data_mut(|d| d.get_temp_mut_or_insert_with(egui::Id::unique("search-view"), || Arc::new(Mutex::new(SearchView::default()))).clone())
}

impl FileflopApp {
    /// What the Search page knows, asked again when due (the start page reads it).
    pub(super) fn search_known(&self, ui: &Ui, ask: bool) -> super::overview::Known<SearchInfo> {
        let view = kept(ui);
        let now = ui.input(|i| i.time);
        if ask && view.lock().unwrap().at.map(|t| now - t > AGAIN).unwrap_or(true) {
            self.ask_search_info(&view, now);
        }
        let v = view.lock().unwrap();
        match (&v.info, &v.error) {
            (_, Some(_)) => super::overview::Known::Failed,
            (Some(i), None) => super::overview::Known::Got(i.clone()),
            (None, None) => super::overview::Known::Waiting,
        }
    }

    fn ask_search_info(&self, view: &Arc<Mutex<SearchView>>, now: f64) {
        view.lock().unwrap().at = Some(now);
        let v = view.clone();
        self.get("/api/search/state".into(), move |_app, r: Result<SearchInfo, String>| {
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

    /// Full-text search: on or off, how much the index holds, and "Rebuild index".
    fn full_text_card(&mut self, ui: &mut Ui, info: Option<&SearchInfo>, error: Option<&str>, switch: &mut Option<bool>, again: &mut bool) {
        let pal = self.pal;
        card(ui, &pal, |ui| {
            ui.set_min_width(ui.available_width());
            if let Some(e) = error {
                note(ui, e, true, &pal);
            }
            let Some(i) = info else {
                small(ui, t("Asking the server…"), &pal);
                return;
            };
            *switch = switch_row(ui, t("Full-text search"), i.on, &pal);
            ui.add_space(4.0);
            small(ui, t("The server reads the text of files (plain text, code, PDFs, Word, Excel and PowerPoint files) and keeps an index in its data folder, so the search box finds words inside them. Each person finds only what they may open. Hidden files and the trash are skipped."), &pal);
            if !i.on {
                off_line(ui, t("Off: only names and tags are searched. Nothing of the files' text is kept."), &pal);
                return;
            }
            ui.add_space(10.0);
            let state = if i.ready { t("Index up to date.") } else { t("Indexing files… The first time can take a while.") };
            ui.label(RichText::new(state).font(font(13.5)).color(pal.text));
            ui.add_space(2.0);
            small(ui, &tf("{files} indexed, with {text} of text (limit {limit}). The index takes {disk} on the server's disk.", &[("files", &tn(i.files, "1 file", "{n} files")), ("text", &human_size(i.text_bytes)), ("limit", &human_size(i.most_bytes)), ("disk", &human_size(i.disk_bytes))]), &pal);
            for n in &i.notes {
                ui.add_space(4.0);
                small(ui, n, &pal);
            }
            ui.add_space(10.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if soft_button(ui, t("Rebuild index"), Some(Icon::Restore), &pal, false).clicked() {
                    *again = true;
                }
                small(ui, t("Reads every file again. Results are incomplete until it is done."), &pal);
            });
        });
    }

    fn search_page(&mut self, ui: &mut Ui) {
        let view = kept(ui);
        let now = ui.input(|i| i.time);
        let (due, busy) = {
            let v = view.lock().unwrap();
            let busy = v.info.as_ref().map(|i| i.on && (!i.ready || i.meaning.waiting > 0)).unwrap_or(false);
            (v.at.map(|t| now - t > if busy { AGAIN_BUSY } else { AGAIN }).unwrap_or(true), busy)
        };
        if due {
            self.ask_search_info(&view, now);
        }
        if busy {
            ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(AGAIN_BUSY));
        }
        let v = view.lock().unwrap();
        let info = v.info.clone();
        let error = v.error.clone();
        drop(v);
        let v_info = info.clone();
        let view_again = { let view = view.clone(); move || view.lock().unwrap().at = None };
        let mut switch = None;
        let mut again = false;
        let mut ctx = (&mut *self, &mut switch, &mut again);
        super::panel_cards(
            ui,
            &mut ctx,
            |(app, switch, again), ui| app.full_text_card(ui, info.as_ref(), error.as_deref(), switch, again),
            |(app, _, _), ui| {
                if let Some(i) = &v_info {
                    app.meaning_card(ui, i.on, &i.meaning, &view_again);
                }
            },
        );
        if let Some(on) = switch {
            let v = view.clone();
            self.admin_op(AdminOp::SetSearch { on }, move |app, r| match r {
                Ok(()) => {
                    v.lock().unwrap().at = None;
                    app.toast(if on { t("Full-text search is on") } else { t("Full-text search is off") });
                }
                Err(e) => app.oops(e),
            });
        }
        if again {
            let v = view.clone();
            self.admin_op(AdminOp::RebuildSearch, move |app, r| match r {
                Ok(()) => {
                    v.lock().unwrap().at = None;
                    app.toast(t("Rebuilding the index"));
                }
                Err(e) => app.oops(e),
            });
        }
    }
}
