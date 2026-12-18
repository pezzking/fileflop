//! "Edit in …" (plan 002): which editor opens a file, and opening it in a tab of its own (the server's framing
//! page, `/edit`). Only editors whose files are on the server are offered; the server checks everything again.

use crate::app::FileflopApp;
use crate::icons::Icon;
use crate::lang::{t, tf};
use crate::model::{self, Entry};
use crate::net;
use crate::widgets::*;
use eframe::egui::Ui;
use fileflop_shared::api::EditorInfo;

impl FileflopApp {
    /// The editor a file opens in: one that is set up, for the file's ending; none while editing is off.
    pub fn editor_for(&self, e: &Entry) -> Option<EditorInfo> {
        if e.is_dir || !self.features().editing {
            return None;
        }
        let ext = model::ext_of(&e.name);
        self.state.as_ref()?.editors.iter().find(|x| x.found && x.endings.iter().any(|n| *n == ext)).cloned()
    }

    /// Opens the file in its editor, in a new tab: named by its own place and path (a thing of a collection
    /// too), never by the collection.
    pub fn open_in_editor(&self, e: &Entry) {
        if let Some(editor) = self.editor_for(e) {
            net::editor_opened(&editor.folder);
        }
        let (root, path) = self.real_place_of(&e.path).unwrap_or_else(|| (self.place_root_id(), e.path.to_string_lossy().to_string()));
        net::open_tab(&net::url("/edit", &[("root", &root), ("path", &path)]));
    }

    /// The eye on a Word, Excel, PowerPoint or PDF file: its editor, opened to look at (nothing is saved
    /// until the person chooses "Edit" there). False when no editor takes the file: the built-in viewer then.
    pub fn look_in_editor(&self, e: &Entry) -> bool {
        // (Tables of plain text are quicker to look at as they are: the table of endings says which.)
        if fileflop_shared::endings::of(&e.name).as_text {
            return false;
        }
        let Some(editor) = self.editor_for(e) else { return false };
        net::editor_opened(&editor.folder);
        let (root, path) = self.real_place_of(&e.path).unwrap_or_else(|| (self.place_root_id(), e.path.to_string_lossy().to_string()));
        net::open_tab(&net::url("/edit", &[("root", &root), ("path", &path), ("view", "1")]));
        true
    }

    /// "Edit in …" in a file's menu, for a file an editor opens.
    pub fn edit_menu_row(&mut self, ui: &mut Ui, e: &Entry) {
        let pal = self.pal;
        if let Some(editor) = self.editor_for(e) {
            if menu_row(ui, Icon::Pencil, &tf("Edit in {editor}", &[("editor", &editor.name)]), &pal, false) {
                self.open_in_editor(e);
            }
        } else if self.may_edit_text(e) && menu_row(ui, Icon::Pencil, t("Edit"), &pal, false) {
            self.open_text_editor(e);
        }
    }

    /// The details panel's "Edit in …" button, for a file an editor opens.
    pub fn edit_button(&mut self, ui: &mut Ui, e: &Entry) {
        let pal = self.pal;
        if let Some(editor) = self.editor_for(e) {
            ui.add_space(6.0);
            let tip = if self.writable() || self.real_place_of(&e.path).is_some() { t("Opens in a new tab; saving goes back here.") } else { t("Opens in a new tab. You can look here, but saving keeps a copy in your own files.") };
            if soft_button(ui, &tf("Edit in {editor}", &[("editor", &editor.name)]), Some(Icon::Pencil), &pal, false).on_hover_text(tip).clicked() {
                self.open_in_editor(e);
            }
        } else if self.may_edit_text(e) {
            ui.add_space(6.0);
            if soft_button(ui, t("Edit"), Some(Icon::Pencil), &pal, false).on_hover_text(t("Edit the text here; saving goes back to the file.")).clicked() {
                self.open_text_editor(e);
            }
        }
    }
}
