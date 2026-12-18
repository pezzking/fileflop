//! Search inside files, on the page: what the server found inside files of the place shown, asked a moment
//! after the typing stops, added to what the names and tags found, with the line found under each name.

use crate::app::{FileflopApp, Place};
use crate::lang::t;
use crate::net;
use fileflop_shared::model::Entry;
use fileflop_shared::search::{InsideAnswer, InsideHit};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// The server is asked once the search box has stayed the same this long (seconds).
const QUIET: f64 = 0.35;

#[derive(Default)]
pub struct Inside {
    /// What the box held (with the place) when it last changed, and when.
    typed: String,
    typed_at: f64,
    /// What was asked last; what the hits are for.
    asked: String,
    shown: String,
    pub hits: Vec<InsideHit>,
    pub on: bool,
    pub ready: bool,
    pub more: bool,
    /// Found by what they are about (search by meaning), the closest first; asked after the words.
    near: Vec<InsideHit>,
    near_waiting: bool,
    near_away: bool,
}

impl FileflopApp {
    fn inside_key(&self) -> String {
        format!("{}\n{}", self.place_root_id(), self.search.trim())
    }

    /// Asks the server a moment after the typing stops (each frame while searching).
    pub fn inside_tick(&mut self, ctx: &eframe::egui::Context) {
        if self.place != Place::Search || self.search.trim().is_empty() {
            // (Searching again later asks again.)
            self.inside.asked.clear();
            return;
        }
        let now = ctx.input(|i| i.time);
        let key = self.inside_key();
        if key != self.inside.typed {
            self.inside.typed = key;
            self.inside.typed_at = now;
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(QUIET));
            return;
        }
        if key == self.inside.asked {
            return;
        }
        if now - self.inside.typed_at < QUIET {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(QUIET));
            return;
        }
        self.inside.asked = key.clone();
        let (root, q) = (self.place_root_id(), self.search.trim().to_string());
        let url = net::url("/api/search", &[("root", &root), ("q", &q)]);
        self.get(url, move |app, r: Result<InsideAnswer, String>| {
            // (An answer for words no longer in the box is dropped.)
            if app.inside_key() != key {
                return;
            }
            let a = r.unwrap_or_default();
            app.inside.shown = key;
            app.inside.hits = a.hits;
            app.inside.on = a.on;
            app.inside.ready = a.ready;
            app.inside.more = a.more;
            (app.inside.near, app.inside.near_waiting, app.inside.near_away) = (Vec::new(), a.meaning, false);
            if a.meaning {
                app.ask_by_meaning(root, q);
            }
            if app.place == Place::Search {
                app.refresh_items();
            }
        });
    }

    /// The words' results are there already; these come below them when the embedding server has answered.
    fn ask_by_meaning(&mut self, root: String, q: String) {
        let key = self.inside.shown.clone();
        self.get(net::url("/api/search", &[("root", &root), ("q", &q), ("meaning", "1")]), move |app, r: Result<InsideAnswer, String>| {
            if app.inside.shown != key {
                return;
            }
            let a = r.unwrap_or_default();
            (app.inside.near, app.inside.near_waiting, app.inside.near_away) = (a.hits, false, a.away);
            if app.place == Place::Search {
                app.refresh_items();
            }
        });
    }

    /// Files about the same thing that the words didn't find, the closest first.
    pub fn near_entries(&self, have: &BTreeSet<PathBuf>, least: u8) -> Vec<Entry> {
        if self.inside.shown != self.inside_key() {
            return Vec::new();
        }
        self.rated_entries(&self.inside.near, have, least)
    }

    /// The files of the place were read again: so is what was found inside them (the hits so far stay
    /// until the answer is here).
    pub fn inside_again(&mut self) {
        self.inside.asked.clear();
    }

    /// A search whose words haven't been asked about yet (for pictures: they wait for it).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn inside_waiting(&self) -> bool {
        self.place == Place::Search && !self.search.trim().is_empty() && self.inside.asked != self.inside_key()
    }

    /// Files found inside that the names didn't find already (rated at least `least`).
    pub fn inside_entries(&self, have: &BTreeSet<PathBuf>, least: u8) -> Vec<Entry> {
        if self.inside.shown != self.inside_key() {
            return Vec::new();
        }
        self.rated_entries(&self.inside.hits, have, least)
    }

    fn rated_entries(&self, hits: &[InsideHit], have: &BTreeSet<PathBuf>, least: u8) -> Vec<Entry> {
        hits.iter()
            .filter(|h| !have.contains(&h.entry.path))
            .filter(|h| least == 0 || self.meta.rating(&fileflop_shared::model::rel(&self.home, &h.entry.path)) >= least)
            .map(|h| h.entry.clone())
            .collect()
    }

    /// The line found inside a file, as shown under its name ("Line 12: …"); None when nothing was found
    /// inside it (or this isn't a search).
    pub fn found_line(&self, path: &Path) -> Option<String> {
        if self.place != Place::Search || self.inside.shown != self.inside_key() {
            return None;
        }
        if let Some(h) = self.inside.hits.iter().find(|h| h.entry.path == path) {
            return Some(if h.line > 0 { crate::lang::tf("Line {line}: {text}", &[("line", &h.line), ("text", &h.text)]) } else { h.text.clone() });
        }
        // (Not for one the name found too: that one is among the others.)
        let words = fileflop_shared::meta::search_words(&self.search).0;
        let h = self.inside.near.iter().find(|h| h.entry.path == path)?;
        let name = h.entry.name.to_lowercase();
        (!words.iter().all(|w| name.contains(w.as_str()))).then(|| crate::lang::tf("By meaning · {text}", &[("text", &h.text)]))
    }

    /// Words for the line above the results while the server is still reading files.
    pub fn inside_note(&self) -> Option<&'static str> {
        if self.place != Place::Search || !self.inside.on {
            return None;
        }
        if !self.inside.ready {
            Some(t("still reading files, more may be found"))
        } else if self.inside.more {
            Some(t("more inside files: try more words"))
        } else if self.inside.near_waiting {
            Some(t("looking by meaning…"))
        } else if self.inside.near_away {
            Some(t("search by meaning doesn't answer now"))
        } else {
            None
        }
    }
}
