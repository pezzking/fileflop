//! Finding a pad from the field above the list of pads: titles and first lines at once, as it is typed; a
//! moment after the typing stops the server is asked for words anywhere in the pads, and, where search by
//! meaning is on, for pads about the same thing.

use crate::app::FileflopApp;
use crate::lang::{t, tf};
use crate::net;
use fileflop_shared::pad::{pad_matches, PadInfo};
use fileflop_shared::search::{PadAnswer, PadHit};

/// The server is asked once the field has stayed the same this long (seconds).
const QUIET: f64 = 0.35;

#[derive(Default)]
pub struct PadFind {
    typed: String,
    typed_at: f64,
    asked: String,
    /// What the hits are for.
    shown: String,
    hits: Vec<PadHit>,
    near: Vec<PadHit>,
    waiting: bool,
    away: bool,
}

impl FileflopApp {
    /// Asks the server a moment after the typing stops (each frame while the list is shown).
    pub(crate) fn pad_find_tick(&mut self, ctx: &eframe::egui::Context) {
        let q = self.pads.filter.trim().to_string();
        let now = ctx.input(|i| i.time);
        let f = &mut self.pads.find;
        if q.is_empty() {
            *f = PadFind::default();
            return;
        }
        if q != f.typed {
            (f.typed, f.typed_at) = (q, now);
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(QUIET));
            return;
        }
        if q == f.asked {
            return;
        }
        if now - f.typed_at < QUIET {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(QUIET));
            return;
        }
        f.asked = q.clone();
        f.waiting = true;
        self.get(net::url("/api/search/pads", &[("q", &q)]), move |app, r: Result<PadAnswer, String>| {
            let f = &mut app.pads.find;
            // (An answer for words no longer in the field is dropped.)
            if f.asked != q {
                return;
            }
            let a = r.unwrap_or_default();
            (f.shown, f.hits, f.near, f.away, f.waiting) = (q.clone(), a.hits, Vec::new(), false, a.meaning);
            if a.meaning {
                app.get(net::url("/api/search/pads", &[("q", &q), ("meaning", "1")]), move |app, r: Result<PadAnswer, String>| {
                    let f = &mut app.pads.find;
                    if f.asked == q {
                        let a = r.unwrap_or_default();
                        (f.near, f.away, f.waiting) = (a.hits, a.away, false);
                    }
                });
            }
        });
    }

    /// The pads as the list shows them: all, or those found: by their words in the order of the list, then by
    /// meaning, the closest first.
    pub(crate) fn pads_shown(&self) -> Vec<PadInfo> {
        let q = self.pads.filter.trim();
        let f = &self.pads.find;
        let answered = !q.is_empty() && f.shown == q;
        let mut out: Vec<PadInfo> = self.pads.list.iter().filter(|p| pad_matches(p, q) || (answered && f.hits.iter().any(|h| h.id == p.id))).cloned().collect();
        if answered {
            for h in &f.near {
                if let Some(p) = self.pads.list.iter().find(|p| p.id == h.id && !out.iter().any(|o| o.id == p.id)) {
                    out.push(p.clone());
                }
            }
        }
        out
    }

    /// The line of a pad that was found, for its card; None: its first line is shown as always.
    pub(crate) fn pad_found_line(&self, pad: &PadInfo) -> Option<String> {
        let q = self.pads.filter.trim();
        let f = &self.pads.find;
        if q.is_empty() || f.shown != q {
            return None;
        }
        if let Some(h) = f.hits.iter().find(|h| h.id == pad.id) {
            return (!h.text.is_empty()).then(|| h.text.clone());
        }
        if pad_matches(pad, q) {
            return None;
        }
        let h = f.near.iter().find(|h| h.id == pad.id)?;
        Some(if h.text.is_empty() { t("By meaning").into() } else { tf("By meaning · {text}", &[("text", &h.text)]) })
    }

    /// Words under the pads found.
    pub(crate) fn pad_find_note(&self, none: bool) -> Option<&'static str> {
        let f = &self.pads.find;
        if self.pads.filter.trim().is_empty() {
            None
        } else if f.waiting || f.asked != self.pads.filter.trim() {
            none.then_some(t("Looking…"))
        } else if f.away {
            Some(t("Search by meaning doesn't answer now. Only words were looked for."))
        } else {
            none.then_some(t("No pad found."))
        }
    }
}
