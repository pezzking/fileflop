//! How a file opens and the small buttons of a row (plan 035): the one rule of `opening.rs` applied to a
//! thing shown (a double-click, Enter, the details' picture, a starred thing), the buttons at the end of a
//! row of the list and the columns (look, edit, download, share link, star), and the quick share: one click
//! makes a sharing link, or takes the one there is, and copies its address.

use crate::app::{Action, FileflopApp, Place};
use crate::icons::Icon;
use crate::lang::{t, tf, tn};
use crate::model::{self, Entry};
use crate::theme::Pal;
use eframe::egui::Color32;
use fileflop_shared::api::{Op, OpRequest, OpResult};
use fileflop_shared::opening::{self, Opening};
use std::path::Path;

/// A small button at the end of a row.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RowAct {
    Look,
    Edit,
    Download,
    Share,
    Star,
}

/// Each button's own colour under the pointer.
pub fn act_tint(act: RowAct, pal: &Pal) -> Color32 {
    match act {
        RowAct::Look => pal.accent,
        RowAct::Edit => pal.star,
        RowAct::Download => pal.good,
        RowAct::Share => pal.accent,
        RowAct::Star => pal.star,
    }
}

/// What the toast says when a link's address was copied: how long it still works.
pub fn copied_words(expires: Option<u64>, now: u64) -> String {
    let Some(end) = expires else { return t("Link copied. It doesn't end.").to_string() };
    let days = end.saturating_sub(now).div_ceil(86_400);
    tn(days.max(1), "Link copied. It works for 1 more day.", "Link copied. It works for {n} days.")
}

impl FileflopApp {
    /// What a double-click on this thing does (an editor counts when there is one for it).
    pub fn opening_of(&self, e: &Entry) -> Opening {
        opening::opening(&e.name, e.is_dir, self.editor_for(e).is_some())
    }

    /// "Look at it" is offered: not for what is only downloaded.
    pub fn may_look(&self, e: &Entry) -> bool {
        !e.is_dir && self.opening_of(e) != Opening::Download
    }

    /// "Open in a new tab" is offered: only for what a browser shows itself.
    pub fn may_tab(&self, e: &Entry) -> bool {
        opening::in_tab(&e.name, e.is_dir)
    }

    /// Opens a thing by the rule: a folder is gone into, a file looked at, an office file opened in its
    /// editor, a program downloaded (or a sentence says why nothing happens).
    pub fn open_entry(&mut self, e: Entry) {
        match self.opening_of(&e) {
            Opening::Folder => self.go(Place::Files(e.path)),
            Opening::Look => self.look_at(e, true),
            Opening::Edit => self.open_in_editor(&e),
            Opening::Download if self.may().download => self.actions.push(Action::SaveCopy(vec![e.path])),
            Opening::Download => self.oops(t("Fileflop can't show this kind of file, and you may not download files. Ask an admin.")),
        }
    }

    /// How many days a new link works, as the server says: None, it doesn't end.
    pub fn link_days(&self) -> Option<u64> {
        self.server_settings().new_link_days()
    }

    /// A sharing link can be made for this thing here: the place is the person's to change and not shared
    /// with them, they may make links and download, sharing is on, and it is no thing of a collection or of
    /// another place on the Starred page.
    pub fn may_quick_share(&self, e: &Entry) -> bool {
        let may = self.may();
        may.links
            && may.download
            && self.features().sharing
            && self.writable()
            && !self.in_shared()
            && !matches!(self.place, Place::Remote | Place::Trash)
            && self.collection_item(&e.path).is_none()
            && self.elsewhere(&e.path).is_none()
    }

    /// The star can be put on or taken off here: where the person may change things, or a starred thing of
    /// another place whose stars they may change.
    pub fn may_star(&self, e: &Entry) -> bool {
        if let Some(item) = self.elsewhere(&e.path) {
            return self.may_unstar(item);
        }
        self.collection_item(&e.path).is_none() && self.writable()
    }

    /// The small buttons of a row, in their order: look (open, for a folder), edit, download, share link, star.
    pub fn row_acts(&self, e: &Entry) -> Vec<(Icon, String, RowAct)> {
        let mut acts: Vec<(Icon, String, RowAct)> = Vec::new();
        if e.is_dir {
            acts.push((Icon::Eye, t("Open").to_string(), RowAct::Look));
        } else if self.may_look(e) {
            acts.push((Icon::Eye, t("Look at it").to_string(), RowAct::Look));
        }
        if let Some(editor) = self.editor_for(e) {
            acts.push((Icon::Pencil, tf("Edit in {editor}", &[("editor", &editor.name)]), RowAct::Edit));
        } else if self.may_edit_text(e) {
            acts.push((Icon::Pencil, t("Edit").to_string(), RowAct::Edit));
        }
        if self.may().download {
            acts.push((Icon::Download, t("Download").to_string(), RowAct::Download));
        }
        if self.may_quick_share(e) {
            let tip = if self.meta.link_for(&self.rel(&e.path)).is_some_and(|l| !l.expired(model::now())) { t("Copy its sharing link") } else { t("Make a sharing link and copy it") };
            acts.push((Icon::Link, tip.to_string(), RowAct::Share));
        }
        if self.may_star(e) {
            let starred = self.starred(&e.path);
            acts.push((if starred { Icon::StarFull } else { Icon::Star }, if starred { t("Remove the star") } else { t("Star") }.to_string(), RowAct::Star));
        }
        acts
    }

    /// A row's button was clicked.
    pub fn row_act(&mut self, e: &Entry, act: RowAct) {
        match act {
            RowAct::Look if e.is_dir => self.actions.push(Action::Open(e.clone())),
            RowAct::Look => {
                if !self.look_in_editor(e) {
                    self.actions.push(Action::Preview(e.clone()));
                }
            }
            RowAct::Edit if self.editor_for(e).is_some() => self.open_in_editor(e),
            RowAct::Edit => self.open_text_editor(e),
            RowAct::Download => self.actions.push(Action::SaveCopy(vec![e.path.clone()])),
            RowAct::Share => self.actions.push(Action::QuickShare(e.path.clone())),
            RowAct::Star => self.actions.push(Action::Star(vec![e.path.clone()])),
        }
    }

    /// One click: the link that works already, or a new one for the server's number of days; its address
    /// copied, and how long it works said. (A link that ended works again, with the same address.)
    pub fn quick_share(&mut self, path: &Path) {
        let rel = self.rel(path);
        let now = model::now();
        if let Some(link) = self.meta.link_for(&rel).filter(|l| !l.expired(now)).cloned() {
            self.ctx.copy_text(self.link_address(&link.token));
            self.toast(copied_words(link.expires, now));
            return;
        }
        // (The clipboard is promised now, during the click, and filled when the server answered.)
        let promised = crate::net::copy_soon();
        self.busy += 1;
        let generation = self.generation;
        let body = OpRequest { root: self.root_id(), op: Op::Link { path: rel.clone(), days: self.link_days() } };
        self.post("/api/op", &body, move |app, r: Result<OpResult, String>| {
            app.busy = app.busy.saturating_sub(1);
            if app.generation != generation {
                crate::net::copy_now(None);
                return;
            }
            match r {
                Ok(done) => {
                    *app.meta = done.meta.clone();
                    app.notes_changed();
                    match app.meta.link_for(&rel).cloned() {
                        Some(link) => {
                            let address = app.link_address(&link.token);
                            if promised {
                                crate::net::copy_now(Some(&address));
                            } else {
                                app.ctx.copy_text(address);
                            }
                            app.toast(copied_words(link.expires, model::now()));
                        }
                        None => {
                            crate::net::copy_now(None);
                            app.oops(t("The link couldn't be made. Try again."));
                        }
                    }
                }
                Err(e) => {
                    crate::net::copy_now(None);
                    app.oops(e);
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_toast_says_how_long_the_link_works() {
        let now = 1_000_000;
        assert_eq!(copied_words(None, now), "Link copied. It doesn't end.");
        assert_eq!(copied_words(Some(now + 30 * 86_400), now), "Link copied. It works for 30 days.");
        assert_eq!(copied_words(Some(now + 29 * 86_400 + 5), now), "Link copied. It works for 30 days.", "a day begun counts");
        assert_eq!(copied_words(Some(now + 600), now), "Link copied. It works for 1 more day.");
    }
}
