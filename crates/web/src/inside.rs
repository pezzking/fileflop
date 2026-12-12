//! Search inside files, on the page: what the server found inside files of the place shown, asked a moment
//! after the typing stops, added to what the names and tags found, with the line found under each name.

use crate::app::{FileflopApp, Place};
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
        self.get(net::url("/api/search", &[("root", &root), ("q", &q)]), move |app, r: Result<InsideAnswer, String>| {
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
            if app.place == Place::Search {
                app.refresh_items();
            }
        });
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
        self.inside
            .hits
            .iter()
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
        let h = self.inside.hits.iter().find(|h| h.entry.path == path)?;
        Some(if h.line > 0 { format!("Line {}: {}", h.line, h.text) } else { h.text.clone() })
    }

    /// Words for the line above the results while the server is still reading files.
    pub fn inside_note(&self) -> Option<&'static str> {
        if self.place != Place::Search || !self.inside.on {
            return None;
        }
        if !self.inside.ready {
            Some("still reading files, more may be found")
        } else if self.inside.more {
            Some("more inside files: try more words")
        } else {
            None
        }
    }
}
