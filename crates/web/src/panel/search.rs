//! The control panel's page about searching inside files: on or off, how much the index holds, the limits
//! it met, and "Build it again".

use crate::app::FileflopApp;
use crate::icons::Icon;
use crate::theme::font;
use crate::widgets::*;
use eframe::egui::{self, RichText, Ui};
use fileflop_shared::api::AdminOp;
use fileflop_shared::model::human_size;
use fileflop_shared::search::SearchInfo;
use std::sync::{Arc, Mutex};

pub const PAGE: super::Page = super::Page { id: "search", title: "Searching", line: "Finding words inside files, not only in their names.", icon: Icon::Search, draw: FileflopApp::search_page };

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

fn count(n: u64, one: &str, many: &str) -> String {
    if n == 1 {
        format!("1 {one}")
    } else {
        format!("{n} {many}")
    }
}

impl FileflopApp {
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

    fn search_page(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let view = kept(ui);
        let now = ui.input(|i| i.time);
        let (due, busy) = {
            let v = view.lock().unwrap();
            let busy = v.info.as_ref().map(|i| i.on && !i.ready).unwrap_or(false);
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
        let mut switch = None;
        let mut again = false;
        card(ui, &pal, |ui| {
            ui.set_min_width(ui.available_width());
            caption(ui, "Searching inside files", &pal);
            ui.add_space(4.0);
            small(ui, "The server reads the text of files (plain text, code, PDFs, Word, Excel and PowerPoint files) and keeps it in an index in its data folder, so the search box finds words inside them. Each person finds only what they may see. Hidden files and the trash are never read.", &pal);
            ui.add_space(6.0);
            if let Some(e) = &error {
                note(ui, e, true, &pal);
            }
            let Some(i) = info else {
                small(ui, "Asking the server…", &pal);
                return;
            };
            let current = if i.on { "on" } else { "off" };
            if let Some(pick) = segmented(ui, &[("on", "On"), ("off", "Off")], current, &pal) {
                if pick != current {
                    switch = Some(pick == "on");
                }
            }
            ui.add_space(8.0);
            if !i.on {
                small(ui, "Off: only names and tags are searched. Nothing of the files' text is kept.", &pal);
                return;
            }
            let state = if i.ready { "Up to date." } else { "Reading files… This can take a while the first time." };
            ui.label(RichText::new(state).font(font(13.5)).color(pal.text));
            ui.add_space(2.0);
            small(ui, &format!("{} searched inside, with {} of text (it takes at most {}). The index takes {} on the server's disk.", count(i.files, "file", "files"), human_size(i.text_bytes), human_size(i.most_bytes), human_size(i.disk_bytes)), &pal);
            for n in &i.notes {
                ui.add_space(4.0);
                small(ui, n, &pal);
            }
            ui.add_space(10.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if soft_button(ui, "Build it again", Some(Icon::Restore), &pal, false).clicked() {
                    again = true;
                }
                small(ui, "Reads every file again. Searching finds less until it is done.", &pal);
            });
        });
        if let Some(on) = switch {
            let v = view.clone();
            self.admin_op(AdminOp::SetSearch { on }, move |app, r| match r {
                Ok(()) => {
                    v.lock().unwrap().at = None;
                    app.toast(if on { "Searching inside files is on" } else { "Searching inside files is off" });
                }
                Err(e) => app.oops(e),
            });
        }
        if again {
            let v = view.clone();
            self.admin_op(AdminOp::RebuildSearch, move |app, r| match r {
                Ok(()) => {
                    v.lock().unwrap().at = None;
                    app.toast("The index is being built again");
                }
                Err(e) => app.oops(e),
            });
        }
    }
}
