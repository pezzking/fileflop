//! Who else has a file open now: what this page has open is said to the server, and who else does is shown as
//! a mark in the list, a line in the details panel and a line in the text editor (crates/server/src/opens.rs).

use crate::app::{FileflopApp, Place};
use crate::icons::{self, Icon};
use crate::lang::{t, tf};
use crate::net;
use crate::theme::{font, Pal};
use eframe::egui::{self, Pos2, Rect};
use fileflop_shared::api::{OpenSaid, Opener, Openers};
use fileflop_shared::model::Entry;
use std::collections::HashMap;
use std::path::Path;

/// What is remembered about who has what open.
#[derive(Default)]
pub struct Opens {
    /// What the server was last told this page has open.
    said: OpenSaid,
    /// By place and path (a folder, or one file): what the server answered, and whether to ask again.
    known: HashMap<(String, String), Known>,
}

#[derive(Default)]
struct Known {
    who: Openers,
    old: bool,
}

/// "Alice (editing), Bob (viewing)".
pub fn words(who: &[Opener]) -> String {
    who.iter().map(|p| if p.editing { tf("{name} (editing)", &[("name", &p.name)]) } else { tf("{name} (viewing)", &[("name", &p.name)]) }).collect::<Vec<_>>().join(", ")
}

/// "Alice is editing this too": those who edit it now; None when nobody does.
pub fn editing_too(who: &[Opener]) -> Option<String> {
    let names: Vec<&str> = who.iter().filter(|p| p.editing).map(|p| p.name.as_str()).collect();
    match names.as_slice() {
        [] => None,
        [one] => Some(tf("{name} is editing this too", &[("name", one)])),
        [rest @ .., last] => Some(tf("{names} and {last} are editing this too", &[("names", &rest.join(", ")), ("last", last)])),
    }
}

impl FileflopApp {
    /// What this page has open now: the text editor's file, else the one being looked at.
    fn open_now(&self) -> OpenSaid {
        if self.user.is_none() {
            return OpenSaid::default();
        }
        if let Some(ed) = self.text_editor.as_ref().filter(|ed| ed.failed.is_none()) {
            return OpenSaid { root: ed.root.clone(), path: ed.path.clone(), editing: ed.may_save };
        }
        match &self.viewer {
            Some(v) if !v.entry.is_dir && !matches!(self.place, Place::Trash | Place::Remote) => {
                let (root, path) = self.read_at(&v.entry.path);
                OpenSaid { root, path, editing: false }
            }
            _ => OpenSaid::default(),
        }
    }

    /// Every frame: says it when what is open here changed. (Repeating it, also while the tab is in the
    /// background and draws nothing, is start.js's work.)
    pub fn say_open(&mut self) {
        let now = self.open_now();
        if now != self.opens.said {
            net::holds_open(&serde_json::to_string(&now).unwrap_or_default());
            self.opens.said = now;
        }
    }

    /// Who has what open may have changed: asked again for what is shown. What is known stays until then.
    pub fn opens_old(&mut self) {
        // (Nothing kept for folders left long ago.)
        if self.opens.known.len() > 50 {
            self.opens.known.clear();
        }
        for k in self.opens.known.values_mut() {
            k.old = true;
        }
    }

    fn openers_at(&mut self, root: String, path: String) -> &Openers {
        let key = (root, path);
        if self.opens.known.get(&key).is_none_or(|k| k.old) {
            self.opens.known.entry(key.clone()).or_default().old = false;
            let url = net::url("/api/opens", &[("root", &key.0), ("path", &key.1)]);
            let asked = key.clone();
            self.get(url, move |app, r: Result<Openers, String>| {
                // (Not answered, or no longer theirs to see: nothing is shown.)
                if let Some(k) = app.opens.known.get_mut(&asked) {
                    k.who = r.unwrap_or_default();
                }
            });
        }
        &self.opens.known.entry(key).or_default().who
    }

    /// Who else has this one file open (the details panel, the text editor).
    pub fn others_in(&mut self, root: &str, path: &str) -> Vec<Opener> {
        self.openers_at(root.to_string(), path.to_string()).values().next().cloned().unwrap_or_default()
    }

    /// "Open now" of the details panel; None when nobody else has it open.
    pub fn open_line(&mut self, e: &Entry) -> Option<(String, String)> {
        if e.is_dir || matches!(self.place, Place::Trash | Place::Remote) {
            return None;
        }
        let (root, path) = self.read_at(&e.path);
        let who = self.others_in(&root, &path);
        (!who.is_empty()).then(|| (t("Open now").into(), words(&who)))
    }

    /// Who else has this file of the folder shown open, for its mark in the list.
    pub fn others_here(&mut self, path: &Path) -> Vec<Opener> {
        if !matches!(self.place, Place::Files(_)) || self.user.is_none() {
            return Vec::new();
        }
        let (Some(dir), Some(name)) = (path.parent(), path.file_name()) else { return Vec::new() };
        let (dir, name) = (dir.to_string_lossy().to_string(), name.to_string_lossy().to_string());
        let root = self.root_id();
        self.openers_at(root, dir).get(&name).cloned().unwrap_or_default()
    }
}

/// The mark of a file someone else has open: a pencil when it is being edited, else an eye. Who: on hover.
pub fn mark(ui: &egui::Ui, p: &egui::Painter, at: Rect, who: &[Opener], path: &Path, pal: &Pal) {
    let editing = who.iter().any(|p| p.editing);
    icons::draw(p, at, if editing { Icon::Pencil } else { Icon::Eye }, if editing { pal.good } else { pal.subtle });
    ui.interact(at.expand(4.0), ui.scope_id().with(("open-mark", path)), egui::Sense::hover()).on_hover_text(tf("Open now: {who}", &[("who", &words(who))]));
}

/// The line under a file's name in the text editor while someone else edits it.
pub fn line(ui: &mut egui::Ui, text: &str, pal: &Pal) {
    let width = ui.available_width();
    let g = ui.painter().layout(tf("{who_edits}. Whoever saves last is asked which version to keep.", &[("who_edits", &text)]), font(12.5), pal.text, (width - 52.0).max(80.0));
    let (r, _) = ui.allocate_exact_size(egui::vec2(width, g.size().y + 14.0), egui::Sense::hover());
    ui.painter().rect_filled(r, 0.0, pal.accent_soft);
    icons::draw(ui.painter(), Rect::from_center_size(Pos2::new(r.min.x + 24.0, r.center().y), egui::vec2(14.0, 14.0)), Icon::Pencil, pal.good);
    ui.painter().galley(Pos2::new(r.min.x + 40.0, r.center().y - g.size().y / 2.0), g, pal.text);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_words_name_who_and_how() {
        let p = |name: &str, editing| Opener { id: name.into(), name: name.into(), editing };
        assert_eq!(words(&[p("Alice", true), p("Bob", false)]), "Alice (editing), Bob (viewing)");
        assert_eq!(editing_too(&[p("Bob", false)]), None);
        assert_eq!(editing_too(&[p("Alice", true), p("Bob", false)]).unwrap(), "Alice is editing this too");
        assert_eq!(editing_too(&[p("Alice", true), p("Bob", true), p("Sam", true)]).unwrap(), "Alice, Bob and Sam are editing this too");
    }
}
