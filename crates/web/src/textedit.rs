//! The page's own editor for text and code files: the whole file in a text area with line numbers and
//! colours, Markdown with its formatted preview beside it (or behind a Write | Preview switch in a narrow
//! window), buttons above it for Markdown's marks (`mdtools.rs`) and the two sides scrolling together, JSON and XML checked as they are typed and tidied on request, words found with Ctrl+F (`find.rs`). Saved through the server, which
//! refuses a file that changed since it was opened; overwriting it then asks first, and so does closing with
//! changes that aren't saved.

use crate::app::FileflopApp;
use crate::find::{Find, KeyDid};
use crate::icons::Icon;
use crate::lang::{t, tf, tn};
use crate::markdown::{self, Block};
use crate::mdtools::{self, Tool};
use crate::model::{self, Entry, Kind};
use crate::net;
use crate::syntax::{self, Lang};
use crate::theme::{self, display, font, mono, Pal};
use crate::widgets::*;
use eframe::egui::{self, Align, Align2, CornerRadius, Layout, Margin, Pos2, Rect, RichText, ScrollArea, Sense, Stroke, StrokeKind, Ui};
use fileflop_shared::api::{SaveConflict, TextSave, TextSaved, TextToEdit, TEXT_EDIT_MOST};
use std::rc::Rc;

/// Below this width, Markdown shows the text or its preview, not both.
const SIDE_BY_SIDE: f32 = 900.0;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Pane {
    Write,
    Preview,
}

/// A question the editor is asking.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Ask {
    /// Closing with changes that aren't saved.
    Close,
    /// Saving over a file that changed since it was opened.
    Overwrite,
    /// Reading the file again, losing the changes.
    Reload,
}

pub struct TextEditor {
    pub entry: Entry,
    /// The place and path the server knows the file by.
    pub root: String,
    pub path: String,
    pub loading: bool,
    /// Why it couldn't be opened.
    pub failed: Option<String>,
    pub text: String,
    /// The text as it is in the file (as last opened or saved).
    pub saved: String,
    pub stamp: String,
    /// The file's lines end in CR LF: kept so when saving.
    pub crlf: bool,
    pub may_save: bool,
    pub why: String,
    pub saving: bool,
    /// Saved at least once: the preview behind it is read again when it closes.
    pub saved_once: bool,
    /// The last save was refused: what happened ("changed" or "gone", and a sentence).
    pub conflict: Option<SaveConflict>,
    pub ask: Option<Ask>,
    pub pane: Pane,
    /// What is wrong with JSON or XML, as last checked.
    pub problem: Option<String>,
    /// A short answer under the text (true: something went wrong).
    pub note: Option<(String, bool)>,
    ext: String,
    lang: Lang,
    checked: Option<u64>,
    md: Option<(u64, Rc<Vec<Block>>, Rc<Vec<usize>>)>,
    /// What is chosen in the text (its two ends, in characters), as last seen.
    chosen: (usize, usize),
    text_id: Option<egui::Id>,
    /// A Markdown button was pressed: done to the text at the next frame.
    tool: Option<Tool>,
    together: Together,
    /// The coloured text as last laid out, by the text, the width and the theme (laying out a big file at
    /// every frame would be slow).
    colours: Option<((u64, u32, [u8; 8]), std::sync::Arc<egui::Galley>)>,
    focus: bool,
    /// Finding words in the text (`find.rs`).
    find: Find,
    /// Chosen in the text again when it has the focus back (what was found, when finding ends: the text
    /// lets go of a choice while something else has the focus).
    choose: Option<(usize, usize)>,
}

/// Markdown's text and its formatted view scrolling together: how far each is scrolled, how long each is,
/// and where each block begins in the formatted view. The side that was scrolled leads the other.
#[derive(Default)]
struct Together {
    write: f32,
    write_most: f32,
    write_long: f32,
    preview: f32,
    preview_most: f32,
    preview_long: f32,
    tops: Vec<f32>,
    /// The text area is to be scrolled here at the next frame (the formatted view was scrolled).
    set_write: Option<f32>,
    /// The formatted view was scrolled and the text isn't where it belongs yet.
    follows: bool,
    /// The text jumped (to a find): the formatted view follows it for this many more frames.
    after_jump: u32,
}

/// Where `x` of one side is on the other, between the places both know (`pairs`, growing on both sides).
fn across(x: f32, pairs: &[(f32, f32)]) -> f32 {
    let mut before = (0.0, 0.0);
    for &(a, b) in pairs {
        if x <= a {
            let t = if a > before.0 { (x - before.0) / (a - before.0) } else { 0.0 };
            return before.1 + t * (b - before.1);
        }
        before = (a, b);
    }
    before.1
}

/// The places both sides know: the top, each block's beginning, the end.
fn pairs(write: &[f32], preview: &[f32], write_long: f32, preview_long: f32) -> Vec<(f32, f32)> {
    let mut out: Vec<(f32, f32)> = vec![(0.0, 0.0)];
    for (a, b) in write.iter().zip(preview) {
        let last = out[out.len() - 1];
        if *a > last.0 && *b > last.1 {
            out.push((*a, *b));
        }
    }
    let last = out[out.len() - 1];
    if write_long > last.0 && preview_long > last.1 {
        out.push((write_long, preview_long));
    }
    out
}

fn hash(text: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut h);
    h.finish()
}

impl TextEditor {
    pub fn changed(&self) -> bool {
        !self.loading && self.failed.is_none() && self.text != self.saved
    }

    fn is_markdown(&self) -> bool {
        self.lang == Lang::Markdown
    }

    /// Finding opens from the cursor, in the text (not the preview).
    fn open_find(&mut self) {
        self.find.open_at(self.chosen.0.min(self.chosen.1));
        self.focus = false;
        self.pane = Pane::Write;
    }

    /// Finding ends (it is closed already when `find.open` is false): the text has the focus back, with what
    /// was found chosen, so typing replaces it.
    /// (When the person chose elsewhere in the text meanwhile, that stays.)
    fn close_find(&mut self) {
        self.find.close();
        self.choose = self.find.current().filter(|m| *m == self.chosen);
        self.focus = true;
    }

    /// The text as the file has it (line ends as they were).
    fn to_save(&self) -> String {
        if self.crlf {
            self.text.replace('\n', "\r\n")
        } else {
            self.text.clone()
        }
    }

    fn check(&mut self) {
        let h = hash(&self.text);
        if self.checked != Some(h) {
            self.checked = Some(h);
            self.problem = syntax::problem(&self.ext, &self.text);
        }
    }

    /// The Markdown as blocks, and the line each begins on.
    fn blocks(&mut self) -> (Rc<Vec<Block>>, Rc<Vec<usize>>) {
        let h = hash(&self.text);
        match &self.md {
            Some((k, b, l)) if *k == h => (b.clone(), l.clone()),
            _ => {
                let (b, l) = markdown::parse_lines(&self.text);
                let (b, l) = (Rc::new(b), Rc::new(l));
                self.md = Some((h, b.clone(), l.clone()));
                (b, l)
            }
        }
    }
}

impl FileflopApp {
    /// The page's own editor may open this file here: a text or code file no "Edit in …" editor claims, in a
    /// place the person can edit and add files to (never inside a collection, the trash or an FTP, S3 or SMB mount).
    pub fn may_edit_text(&self, e: &Entry) -> bool {
        !e.is_dir
            && matches!(e.kind, Kind::Text | Kind::Code)
            && self.editor_for(e).is_none()
            && self.shown_collection().is_none()
            && self.elsewhere(&e.path).is_none()
            && !matches!(self.place, crate::app::Place::Trash | crate::app::Place::Remote | crate::app::Place::Shared)
            && self.writable()
            && self.may().upload
    }

    pub fn open_text_editor(&mut self, e: &Entry) {
        if e.size > TEXT_EDIT_MOST {
            self.oops(tf("\"{name}\" is too big to edit here: at most {size}. You can still look at it and download it.", &[("name", &e.name), ("size", &model::human_size(TEXT_EDIT_MOST))]));
            return;
        }
        let ext = model::ext_of(&e.name);
        let lang = Lang::of(&ext);
        let root = self.root_id();
        let path = e.path.to_string_lossy().to_string();
        self.text_editor = Some(TextEditor {
            entry: e.clone(),
            root: root.clone(),
            path: path.clone(),
            loading: true,
            failed: None,
            text: String::new(),
            saved: String::new(),
            stamp: String::new(),
            crlf: false,
            may_save: false,
            why: String::new(),
            saving: false,
            saved_once: false,
            conflict: None,
            ask: None,
            pane: Pane::Write,
            problem: None,
            note: None,
            ext,
            lang,
            checked: None,
            md: None,
            chosen: (0, 0),
            text_id: None,
            tool: None,
            together: Together::default(),
            colours: None,
            focus: true,
            find: Find::default(),
            choose: None,
        });
        self.text_load();
    }

    /// Reads the file (again) from the server.
    fn text_load(&mut self) {
        let Some(ed) = self.text_editor.as_mut() else { return };
        ed.loading = true;
        let (root, path) = (ed.root.clone(), ed.path.clone());
        self.get(net::url("/api/text/open", &[("root", &root), ("path", &path)]), move |app, r: Result<TextToEdit, String>| {
            let Some(ed) = app.text_editor.as_mut().filter(|ed| ed.path == path && ed.root == root) else { return };
            ed.loading = false;
            match r {
                Ok(t) => {
                    ed.crlf = t.text.contains("\r\n");
                    let text = if ed.crlf { t.text.replace("\r\n", "\n") } else { t.text };
                    ed.text = text.clone();
                    ed.saved = text;
                    ed.stamp = t.stamp;
                    ed.may_save = t.may_save;
                    ed.why = t.why;
                    ed.conflict = None;
                    ed.failed = None;
                    ed.checked = None;
                }
                Err(e) => ed.failed = Some(e),
            }
        });
    }

    fn text_save(&mut self, overwrite: bool) {
        let Some(ed) = self.text_editor.as_mut() else { return };
        if ed.saving || !ed.may_save || ed.loading || ed.failed.is_some() {
            return;
        }
        ed.saving = true;
        ed.note = None;
        let sent = ed.text.clone();
        let body = TextSave { root: ed.root.clone(), path: ed.path.clone(), text: ed.to_save(), stamp: ed.stamp.clone(), overwrite };
        let path = ed.path.clone();
        self.post("/api/text/save", &body, move |app, r: Result<TextSaved, String>| {
            let Some(ed) = app.text_editor.as_mut().filter(|ed| ed.path == path) else { return };
            ed.saving = false;
            match r {
                Ok(s) => {
                    ed.stamp = s.stamp;
                    ed.saved = sent;
                    ed.saved_once = true;
                    ed.conflict = None;
                    ed.note = Some((s.text, false));
                    // (Closing was waiting for this save.)
                    let close = ed.ask == Some(Ask::Close) && !ed.changed();
                    if close {
                        ed.ask = None;
                        app.text_editor_closed();
                    }
                    // The list shows the file's new size and time (this page isn't told its own changes).
                    app.reload();
                }
                Err(e) => match serde_json::from_str::<SaveConflict>(&e) {
                    Ok(c) => {
                        ed.conflict = Some(c);
                        if ed.ask == Some(Ask::Close) {
                            ed.ask = None;
                        }
                    }
                    Err(_) => ed.note = Some((e, true)),
                },
            }
        });
    }

    /// Closing: asks first when there are changes that aren't saved.
    pub fn close_text_editor(&mut self) {
        let Some(ed) = self.text_editor.as_mut() else { return };
        if ed.changed() {
            ed.ask = Some(Ask::Close);
        } else {
            self.text_editor_closed();
        }
    }

    /// The editor is gone; the preview behind it shows the file as it is now.
    fn text_editor_closed(&mut self) {
        let Some(ed) = self.text_editor.take() else { return };
        if ed.saved_once {
            if let Some(v) = self.viewer.as_ref().filter(|v| v.entry.path == ed.entry.path) {
                let mut e = v.entry.clone();
                e.size = ed.to_save().len() as u64;
                self.open_viewer(e);
            }
        }
    }

    /// Keys while the editor is open: Esc closes (or answers no to a question), Ctrl/Cmd+S saves.
    pub fn text_editor_keys(&mut self, ctx: &egui::Context) {
        let Some(ed) = self.text_editor.as_mut() else { return };
        // (Esc closes an open menu first, such as the table's: that one takes the key itself.)
        let menu = egui::Popup::is_any_open(ctx);
        // Finding words takes its keys first: Ctrl+F opens it, Esc ends it before it closes the editor.
        if !menu && ed.ask.is_none() && !ed.loading && ed.failed.is_none() {
            match ed.find.keys(ctx, "edit") {
                KeyDid::Nothing => {}
                KeyDid::Opened => {
                    ed.open_find();
                    return;
                }
                KeyDid::Closed => {
                    ed.close_find();
                    return;
                }
                KeyDid::Stepped => return,
            }
        }
        let (esc, save) = ctx.input_mut(|i| (!menu && i.consume_key(egui::Modifiers::NONE, egui::Key::Escape), i.consume_key(egui::Modifiers::COMMAND, egui::Key::S)));
        if ed.is_markdown() && ed.may_save && ed.ask.is_none() && !ed.loading {
            let (bold, italic) = ctx.input_mut(|i| (i.consume_key(egui::Modifiers::COMMAND, egui::Key::B), i.consume_key(egui::Modifiers::COMMAND, egui::Key::I)));
            if bold {
                ed.tool = Some(Tool::Bold);
            } else if italic {
                ed.tool = Some(Tool::Italic);
            }
        }
        if esc {
            if ed.ask.is_some() {
                ed.ask = None;
            } else {
                self.close_text_editor();
            }
        } else if save && ed.ask.is_none() && ed.changed() {
            self.text_save(false);
        }
    }

    pub fn text_editor_ui(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let others = match self.text_editor.as_ref().map(|ed| (ed.root.clone(), ed.path.clone())) {
            Some((root, path)) => crate::opens::editing_too(&self.others_in(&root, &path)),
            None => None,
        };
        let Some(mut ed) = self.text_editor.take() else { return };
        let width = ui.available_width();
        let wide = width >= SIDE_BY_SIDE;
        let (mut close, mut save, mut format, mut reload) = (false, false, false, false);
        let mut copied = false;
        let changed = ed.changed();

        // ── the bar at the top ──
        ui.allocate_ui_with_layout(egui::vec2(width, 56.0), Layout::left_to_right(Align::Center), |ui| {
            ui.add_space(12.0);
            ui.spacing_mut().item_spacing.x = 6.0;
            if icon_button(ui, Icon::Left, t("Close (Esc)"), &pal, false, true).clicked() {
                close = true;
            }
            let (icon, _) = ui.allocate_exact_size(egui::vec2(26.0, 30.0), Sense::hover());
            theme::file_art(ui.painter(), icon, ed.entry.kind, "", &pal);
            ui.add_space(2.0);
            // Room for what is on the right: Save, finding, and Format for JSON and XML. In a narrow window the
            // others make room while words are being found; in a very narrow one finding is a button until asked for.
            let (tiny, narrow) = (width < 480.0, width < 700.0);
            let find_tight = width < 950.0;
            let squeezed = (narrow && ed.find.open) || (tiny && ed.find.wanted(ui.ctx(), "edit"));
            // (The Save button is 76 wide, and wider where the word needs it.)
            let save_wide = (text_width(ui.painter(), t("Save"), font(14.5)) + 32.0).max(76.0);
            let save_extra = save_wide - 76.0;
            let find_room = if tiny && !squeezed { 44.0 } else { ed.find.inline_width(find_tight) };
            let buttons = if squeezed {
                (if tiny { 20.0 } else { 104.0 + save_extra }) + find_room
            } else {
                104.0 + save_extra + find_room + if narrow { 0.0 } else { 44.0 } + if syntax::format(&ed.ext, "").is_some() { 96.0 } else { 0.0 } + 110.0
            };
            let room = (ui.available_width() - buttons).max(if squeezed { 36.0 } else { 60.0 });
            let g = elided(ui.painter(), &ed.entry.name, font(16.0), pal.text, room);
            let (r, _) = ui.allocate_exact_size(egui::vec2(g.size().x, 30.0), Sense::hover());
            ui.painter().galley(Pos2::new(r.min.x, r.center().y - g.size().y / 2.0), g, pal.text);
            let state = if ed.saving {
                t("Saving…")
            } else if changed {
                t("Not saved")
            } else if !ed.may_save && !ed.loading && ed.failed.is_none() {
                t("Can view")
            } else {
                ""
            };
            if !state.is_empty() && !squeezed {
                ui.label(RichText::new(state).font(font(12.5)).color(if changed { pal.star } else { pal.subtle }));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(14.0);
                ui.spacing_mut().item_spacing.x = 8.0;
                if ed.may_save && !(squeezed && tiny) {
                    let on = changed && !ed.saving;
                    let r = ui.add_enabled_ui(on, |ui| primary_button(ui, t("Save"), None, Some(save_wide))).inner;
                    if r.on_hover_text(if on { t("Save (Ctrl+S)") } else { t("Nothing to save") }).clicked() && on {
                        save = true;
                    }
                }
                if !squeezed && syntax::format(&ed.ext, "").is_some() && !ed.loading && ed.failed.is_none() && soft_button(ui, t("Format"), None, &pal, false).on_hover_text(t("Lay it out again, two spaces a level")).clicked() {
                    format = true;
                }
                if !narrow && !ed.loading && ed.failed.is_none() && icon_button(ui, Icon::Copy, t("Copy the text"), &pal, false, true).clicked() {
                    ui.ctx().copy_text(ed.text.clone());
                    copied = true;
                }
                // Finding words: a small field here, always there.
                if !ed.loading && ed.failed.is_none() {
                    if tiny && !squeezed {
                        if icon_button(ui, Icon::Search, t("Find in the text (Ctrl+F)"), &pal, false, true).clicked() {
                            ed.open_find();
                        }
                    } else {
                        ed.find.inline(ui, "edit", t("Find in the text"), &pal, find_tight);
                    }
                    // (What is found is in the text, not in the preview a narrow window may be showing.)
                    if ed.find.open {
                        ed.pane = Pane::Write;
                    }
                }
            });
        });
        ui.painter().hline(ui.max_rect().x_range(), ui.cursor().min.y, Stroke::new(1.0, pal.border));

        if let Some(text) = &others {
            crate::opens::line(ui, text, &pal);
        }

        // ── Write | Preview, for Markdown in a narrow window ──
        if ed.is_markdown() && !wide && !ed.loading && ed.failed.is_none() {
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.add_space(18.0);
                let current = if ed.pane == Pane::Write { "write" } else { "preview" };
                if let Some(p) = segmented(ui, &[("write", t("Write")), ("preview", t("Preview"))], current, &pal) {
                    ed.pane = if p == "write" { Pane::Write } else { Pane::Preview };
                    ed.focus = ed.pane == Pane::Write;
                }
            });
        }

        // ── Markdown's buttons, above the text ──
        if ed.is_markdown() && ed.may_save && !ed.loading && ed.failed.is_none() && (wide || ed.pane == Pane::Write) {
            egui::Frame::new().inner_margin(Margin { left: 18, right: 18, top: 8, bottom: 0 }).show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    if let Some(tool) = md_tools(ui, &pal) {
                        ed.tool = Some(tool);
                    }
                });
            });
            ui.add_space(-4.0);
        }
        if let Some(tool) = ed.tool.take() {
            let (text, chosen) = mdtools::apply(&ed.text, ed.chosen, tool);
            ed.text = text;
            ed.chosen = chosen;
            ed.note = None;
            if let Some(id) = ed.text_id {
                use egui::text::{CCursor, CCursorRange};
                let mut state = egui::text_edit::TextEditState::load(ui.ctx(), id).unwrap_or_default();
                // (The cursor stands at the second end: the first is where choosing began.)
                state.cursor.set_char_range(Some(CCursorRange { primary: CCursor::new(chosen.1), secondary: CCursor::new(chosen.0), h_pos: None }));
                state.store(ui.ctx(), id);
            }
            ed.focus = true;
        }

        // ── the text ──
        let mut area = ui.available_rect_before_wrap().shrink2(egui::vec2(18.0, 12.0));
        if ed.loading {
            ui.put(Rect::from_center_size(area.center(), egui::vec2(30.0, 30.0)), egui::Spinner::new().size(26.0).color(pal.accent));
        } else if let Some(why) = ed.failed.clone() {
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_center_size(area.center(), egui::vec2(area.width().min(460.0), 160.0))));
            child.vertical_centered(|ui| {
                ui.label(RichText::new(t("This file can't be edited here")).font(display(17.0)).color(pal.text));
                ui.add_space(6.0);
                ui.add(egui::Label::new(RichText::new(why).font(font(13.5)).color(pal.subtle)).wrap());
                ui.add_space(14.0);
                if soft_button(ui, t("Close"), None, &pal, false).clicked() {
                    close = true;
                }
            });
        } else {
            ed.check();
            // Lines under the text: what is wrong, a refused save, a short answer.
            let under = if ed.conflict.is_some() {
                52.0
            } else if ed.problem.is_some() || ed.note.is_some() || !ed.may_save {
                30.0
            } else {
                0.0
            };
            area.max.y -= under;
            let both = ed.is_markdown() && wide;
            let (write_rect, preview_rect) = if both {
                let half = (area.width() - 14.0) / 2.0;
                (Some(Rect::from_min_size(area.min, egui::vec2(half, area.height()))), Some(Rect::from_min_max(Pos2::new(area.min.x + half + 14.0, area.min.y), area.max)))
            } else if ed.is_markdown() && ed.pane == Pane::Preview {
                (None, Some(area))
            } else {
                (Some(area), None)
            };
            let (blocks, lines) = if ed.is_markdown() { ed.blocks() } else { Default::default() };
            // Scrolling together: the text leads when it was scrolled (or grew under the cursor) since the
            // last frame; the formatted view leads while the mouse is over it.
            let (was, led) = (ed.together.write, ed.together.set_write.is_some());
            let mut begins = Vec::new();
            if let Some(r) = write_rect {
                begins = self.text_area(ui, &mut ed, r, if both { &lines } else { &[] });
            }
            if let Some(r) = preview_rect {
                ui.painter().rect(r, CornerRadius::same(12), pal.card, Stroke::new(1.0, pal.border), StrokeKind::Inside);
                let dir = ed.entry.path.parent().map(|p| p.to_path_buf()).unwrap_or_default();
                let mut child = ui.new_child(egui::UiBuilder::new().max_rect(r.shrink2(egui::vec2(4.0, 6.0))));
                let mut scroll = ScrollArea::vertical().id_salt("md-preview").auto_shrink([false, false]);
                let tog = &ed.together;
                // (Only the side under the mouse leads: else each would answer the other's answer.)
                let over = ui.rect_contains_pointer(r);
                let leads = both && !led && !over && ((tog.write - was).abs() > 0.5 || tog.after_jump > 0);
                if leads {
                    let to = if tog.write >= tog.write_most - 1.0 { tog.preview_most } else { across(tog.write, &pairs(&begins, &tog.tops, tog.write_long, tog.preview_long)) };
                    scroll = scroll.vertical_scroll_offset(to.clamp(0.0, tog.preview_most));
                }
                let mut tops = Vec::new();
                let shown = scroll.show(&mut child, |ui| {
                    egui::Frame::new().inner_margin(Margin::symmetric(20, 14)).show(ui, |ui| {
                        ui.set_max_width(ui.available_width().min(760.0));
                        if blocks.is_empty() {
                            ui.label(RichText::new(t("Nothing to show yet.")).font(font(13.5)).color(pal.faint));
                        }
                        let mut pictures = |src: &str| self.md_picture(&dir, src);
                        markdown::show_marked(ui, &blocks, &mut markdown::Look { pal, pictures: &mut pictures, ticked: None }, &mut tops);
                    });
                });
                let tog = &mut ed.together;
                if tog.after_jump > 0 {
                    tog.after_jump -= 1;
                    ui.ctx().request_repaint();
                }
                let top = shown.inner_rect.min.y - shown.state.clamped_offset().y;
                tog.tops = tops.iter().map(|y| y - top).collect();
                tog.preview_long = shown.content_size.y;
                tog.preview_most = (shown.content_size.y - shown.inner_rect.height()).max(0.0);
                let now = shown.state.clamped_offset().y;
                // The formatted view was scrolled: the text follows at the next frame.
                // (It follows until it is there: the text is put in place a frame later than it was asked.)
                if both && over {
                    if (now - tog.preview).abs() > 0.5 {
                        tog.follows = true;
                    }
                    if tog.follows {
                        let back: Vec<(f32, f32)> = pairs(&begins, &tog.tops, tog.write_long, tog.preview_long).into_iter().map(|(a, b)| (b, a)).collect();
                        let to = if now >= tog.preview_most - 1.0 { tog.write_most } else { across(now, &back) }.clamp(0.0, tog.write_most);
                        if (to - tog.write).abs() > 0.5 {
                            tog.set_write = Some(to);
                            ui.ctx().request_repaint();
                        } else {
                            tog.follows = false;
                        }
                    }
                } else {
                    tog.follows = false;
                }
                tog.preview = now;
            }
            // ── under the text ──
            let line = Rect::from_min_max(Pos2::new(area.min.x, area.max.y + 6.0), Pos2::new(area.max.x, area.max.y + under));
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(line).layout(Layout::left_to_right(Align::Center)));
            if let Some(SaveConflict { conflict: kind, text: c }) = ed.conflict.clone() {
                // (A file that is gone can't be overwritten or read again: the text stays here to copy.)
                let gone = kind == "gone";
                let c = if gone { tf("{reason} Your text is still here to copy.", &[("reason", &c)]) } else { c };
                egui::Frame::new().fill(pal.raised).stroke(Stroke::new(1.0, pal.danger)).corner_radius(CornerRadius::same(10)).inner_margin(Margin::symmetric(12, 4)).show(&mut child, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(c).font(font(13.0)).color(pal.text));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if gone {
                                return;
                            }
                            if soft_button(ui, t("Overwrite"), None, &pal, true).on_hover_text(t("Save your text over it; what is there now goes to the trash")).clicked() {
                                ed.ask = Some(Ask::Overwrite);
                            }
                            if soft_button(ui, t("Reload"), None, &pal, false).on_hover_text(t("Open the file as it is now")).clicked() {
                                reload = true;
                            }
                        });
                    });
                });
            } else if let Some(p) = &ed.problem {
                note(&mut child, p, true, &pal);
            } else if let Some((n, bad)) = &ed.note {
                note(&mut child, n, *bad, &pal);
            } else if !ed.may_save {
                small(&mut child, &tf("Can view only: {reason}", &[("reason", &ed.why)]), &pal);
            }
        }

        // ── doing what was asked ──
        if copied {
            ed.note = Some((t("Copied the text.").into(), false));
        }
        if format {
            if let Some(r) = syntax::format(&ed.ext, &ed.text) {
                match r {
                    Ok(done) if done == ed.text => ed.note = Some((t("It is laid out already.").into(), false)),
                    Ok(done) => {
                        ed.text = done;
                        ed.note = Some((t("Laid out again. Save to keep it.").into(), false));
                    }
                    Err(e) => ed.note = Some((e, true)),
                }
            }
        }
        if reload && ed.changed() {
            ed.ask = Some(Ask::Reload);
            reload = false;
        }
        let ask = ed.ask;
        let name = ed.entry.name.clone();
        self.text_editor = Some(ed);
        if close {
            self.close_text_editor();
        }
        if save {
            self.text_save(false);
        }
        if reload {
            self.text_load();
        }
        if let Some(a) = ask {
            self.text_editor_question(ui.ctx(), a, &name);
        }
    }

    /// The text area: line numbers, colours, wrapped to the width there is. Says how far down the text each
    /// of the lines in `marks` begins (the lines Markdown's blocks begin on).
    fn text_area(&mut self, ui: &mut Ui, ed: &mut TextEditor, r: Rect, marks: &[usize]) -> Vec<f32> {
        let pal = self.pal;
        ui.painter().rect(r, CornerRadius::same(12), pal.card, Stroke::new(1.0, pal.border), StrokeKind::Inside);
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(r.shrink2(egui::vec2(4.0, 6.0))));
        let lang = ed.lang;
        let lines = ed.text.matches('\n').count() + 1;
        let digits = lines.to_string().len().max(2) as f32;
        let gutter = 14.0 + digits * 8.2;
        let interactive = ed.may_save;
        let mut scroll = ScrollArea::vertical().id_salt("text-edit").auto_shrink([false, false]);
        if let Some(to) = ed.together.set_write.take() {
            scroll = scroll.vertical_scroll_offset(to);
        }
        let mut begins: Vec<f32> = Vec::with_capacity(marks.len());
        let shown = scroll.show(&mut child, |ui| {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.add_space(gutter + 8.0);
                let TextEditor { text, colours, path, .. } = &mut *ed;
                let (ink, accent) = (pal.text.to_array(), pal.accent.to_array());
                let theme_key = [ink[0], ink[1], ink[2], ink[3], accent[0], accent[1], accent[2], accent[3]];
                let mut layouter = |ui: &Ui, buf: &dyn egui::TextBuffer, wrap: f32| {
                    let key = (hash(buf.as_str()), wrap.to_bits(), theme_key);
                    match colours {
                        Some((k, g)) if *k == key => g.clone(),
                        _ => {
                            let g = syntax::galley(ui, lang, buf.as_str(), mono(13.5), &pal, wrap);
                            *colours = Some((key, g.clone()));
                            g
                        }
                    }
                };
                let height = (r.height() - 20.0).max(60.0);
                // (What was found is marked here, behind the text, once the text is laid out.)
                let behind = ui.painter().add(egui::Shape::Noop);
                // (Its own id: the find bar above it doesn't change it, so its cursor stays.)
                let out = egui::TextEdit::multiline(text)
                    .id(egui::Id::unique(("text-editor-text", path.as_str())))
                    .code_editor()
                    .frame(egui::Frame::NONE)
                    .margin(Margin::symmetric(4, 10))
                    .desired_width(f32::INFINITY)
                    .min_size(egui::vec2(0.0, height))
                    .interactive(interactive)
                    .layouter(&mut layouter)
                    .show(ui);
                if ed.focus && interactive {
                    out.response.request_focus();
                    ed.focus = false;
                    if let Some((a, b)) = ed.choose.take() {
                        use egui::text::{CCursor, CCursorRange};
                        let mut state = egui::text_edit::TextEditState::load(ui.ctx(), out.response.id).unwrap_or_default();
                        state.cursor.set_char_range(Some(CCursorRange { primary: CCursor::new(b), secondary: CCursor::new(a), h_pos: None }));
                        state.store(ui.ctx(), out.response.id);
                        ed.chosen = (a, b);
                    }
                }
                if out.response.changed() {
                    ed.note = None;
                }
                ed.text_id = Some(out.response.id);
                if let Some(c) = out.cursor_range {
                    ed.chosen = (c.secondary.index.0, c.primary.index.0);
                }
                if ed.find.open {
                    // Typed in the text: the finds follow, and looking goes on from the cursor.
                    if out.response.changed() {
                        ed.find.from = ed.chosen.0.min(ed.chosen.1);
                    }
                    ed.find.refresh(&ed.text, hash(&ed.text));
                    ui.painter().set(behind, ed.find.marks(&out.galley, out.galley_pos, ui.clip_rect(), &pal));
                    // The find shown is chosen in the text (typing replaces it) and scrolled to.
                    if ed.find.go {
                        ed.find.go = false;
                        if let Some((a, b)) = ed.find.current() {
                            use egui::text::{CCursor, CCursorRange};
                            let mut state = egui::text_edit::TextEditState::load(ui.ctx(), out.response.id).unwrap_or_default();
                            state.cursor.set_char_range(Some(CCursorRange { primary: CCursor::new(b), secondary: CCursor::new(a), h_pos: None }));
                            state.store(ui.ctx(), out.response.id);
                            ed.chosen = (a, b);
                        }
                        if let Some(p) = ed.find.place(&out.galley, out.galley_pos) {
                            ui.scroll_to_rect(p.expand2(egui::vec2(40.0, 0.0)), Some(Align::Center));
                            // (The formatted view beside it follows for a moment, till its far blocks are measured.)
                            ed.together.after_jump = 30;
                        }
                    }
                }
                // Where the lines asked about begin (the first row of each).
                if !marks.is_empty() {
                    let (mut next, mut line, mut starts) = (0, 0, true);
                    for row in &out.galley.rows {
                        if starts {
                            while next < marks.len() && marks[next] <= line {
                                begins.push(out.galley_pos.y + row.pos.y);
                                next += 1;
                            }
                            if next >= marks.len() {
                                break;
                            }
                        }
                        starts = row.ends_with_newline;
                        if starts {
                            line += 1;
                        }
                    }
                    let last = begins.last().copied().unwrap_or(out.galley_pos.y);
                    begins.resize(marks.len(), last);
                }
                // Line numbers: on the first row of each line, the rows on screen only.
                let clip = ui.clip_rect();
                let x = out.galley_pos.x - 12.0;
                let mut line = 1;
                let mut starts = true;
                for row in &out.galley.rows {
                    let y = out.galley_pos.y + row.pos.y;
                    if starts && y + row.size.y >= clip.min.y && y <= clip.max.y {
                        ui.painter().text(Pos2::new(x, y + row.size.y / 2.0), Align2::RIGHT_CENTER, line.to_string(), mono(12.0), pal.faint);
                    }
                    if row.ends_with_newline {
                        line += 1;
                        starts = true;
                    } else {
                        starts = false;
                    }
                    if y > clip.max.y {
                        break;
                    }
                }
            });
        });
        let top = shown.inner_rect.min.y - shown.state.clamped_offset().y;
        for y in begins.iter_mut() {
            *y -= top;
        }
        let t = &mut ed.together;
        t.write = shown.state.clamped_offset().y;
        t.write_long = shown.content_size.y;
        t.write_most = (shown.content_size.y - shown.inner_rect.height()).max(0.0);
        begins
    }

    /// The editor's questions: close without saving, overwrite a changed file, reload and lose changes.
    fn text_editor_question(&mut self, ctx: &egui::Context, ask: Ask, name: &str) {
        let pal = self.pal;
        let frame = egui::Frame::new().fill(pal.raised).stroke(Stroke::new(1.0, pal.border)).corner_radius(CornerRadius::same(16)).inner_margin(Margin::same(22));
        let (title, body) = match ask {
            Ask::Close => (t("Close without saving?").to_string(), tf("Your changes to \"{name}\" aren't saved yet.", &[("name", &name)])),
            Ask::Overwrite => (tf("Overwrite \"{name}\"?", &[("name", &name)]), t("Someone changed it since you opened it. Your text takes its place; what is there now goes to the trash.").to_string()),
            Ask::Reload => (tf("Reload \"{name}\"?", &[("name", &name)]), t("The file is opened again as it is now. Your changes that aren't saved are lost.").to_string()),
        };
        let mut answer: Option<&str> = None;
        let modal = egui::Modal::new(egui::Id::unique("text-editor-question")).frame(frame).backdrop_color(egui::Color32::from_black_alpha(if pal.dark { 150 } else { 90 })).show(ctx, |ui| {
            ui.set_width((ctx.content_rect().width() - 84.0).clamp(240.0, 400.0));
            ui.spacing_mut().item_spacing.y = 6.0;
            ui.label(RichText::new(title).font(display(18.0)).color(pal.text));
            ui.add(egui::Label::new(RichText::new(body).font(font(13.5)).color(pal.subtle)).wrap());
            ui.add_space(12.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                match ask {
                    Ask::Close => {
                        let may_save = self.text_editor.as_ref().map(|e| e.may_save).unwrap_or(false);
                        if may_save && primary_button(ui, t("Save"), None, None).clicked() {
                            answer = Some("save");
                        }
                        if soft_button(ui, t("Close without saving"), None, &pal, true).clicked() {
                            answer = Some("drop");
                        }
                    }
                    Ask::Overwrite => {
                        if soft_button(ui, t("Overwrite"), None, &pal, true).clicked() {
                            answer = Some("overwrite");
                        }
                    }
                    Ask::Reload => {
                        if soft_button(ui, t("Reload"), None, &pal, true).clicked() {
                            answer = Some("reload");
                        }
                    }
                }
                if soft_button(ui, t("Cancel"), None, &pal, false).clicked() {
                    answer = Some("cancel");
                }
            });
        });
        if modal.should_close() && answer.is_none() {
            answer = Some("cancel");
        }
        let Some(a) = answer else { return };
        if let Some(ed) = self.text_editor.as_mut() {
            // (Saving before closing keeps the question until the save is done.)
            if a != "save" {
                ed.ask = None;
            }
        }
        match a {
            "save" => self.text_save(false),
            "drop" => self.text_editor_closed(),
            "overwrite" => self.text_save(true),
            "reload" => self.text_load(),
            _ => {}
        }
    }
}

/// What a button above the Markdown text shows.
enum Mark {
    Words(&'static str),
    Code(&'static str),
    Italic,
    Struck,
    /// Two angles: code inside a line.
    Angles,
    Icon(Icon),
    Quote,
    Rule,
}

fn tool_button(ui: &mut Ui, mark: Mark, tip: &str, pal: &Pal) -> egui::Response {
    let wide = matches!(&mark, Mark::Words(w) | Mark::Code(w) if w.len() > 1);
    let (r, resp) = ui.allocate_exact_size(egui::vec2(if wide { 36.0 } else { 30.0 }, 30.0), Sense::click());
    let hot = resp.hovered();
    if hot {
        ui.painter().rect_filled(r, CornerRadius::same(8), pal.raised);
    }
    let ink = if hot { pal.text } else { pal.subtle };
    let p = ui.painter();
    let c = r.center();
    match mark {
        Mark::Words(w) => {
            p.text(c, Align2::CENTER_CENTER, w, display(13.5), ink);
        }
        Mark::Code(w) => {
            p.text(c, Align2::CENTER_CENTER, w, mono(12.5), ink);
        }
        Mark::Italic => {
            let mut job = egui::text::LayoutJob::default();
            job.append("I", 0.0, egui::TextFormat { font_id: display(14.0), color: ink, italics: true, ..Default::default() });
            let g = p.layout_job(job);
            p.galley(c - g.size() / 2.0, g, ink);
        }
        Mark::Struck => {
            p.text(c, Align2::CENTER_CENTER, "S", display(13.5), ink);
            p.hline(c.x - 7.0..=c.x + 7.0, c.y + 0.5, Stroke::new(1.3, ink));
        }
        Mark::Angles => {
            let s = Stroke::new(1.5, ink);
            p.line(vec![Pos2::new(c.x - 3.0, c.y - 4.5), Pos2::new(c.x - 7.5, c.y), Pos2::new(c.x - 3.0, c.y + 4.5)], s);
            p.line(vec![Pos2::new(c.x + 3.0, c.y - 4.5), Pos2::new(c.x + 7.5, c.y), Pos2::new(c.x + 3.0, c.y + 4.5)], s);
        }
        Mark::Icon(i) => crate::icons::draw(p, Rect::from_center_size(c, egui::vec2(17.0, 17.0)), i, ink),
        Mark::Quote => {
            p.vline(c.x - 7.0, c.y - 6.0..=c.y + 6.0, Stroke::new(2.2, ink));
            for (y, w) in [(-4.0, 10.0), (0.0, 7.0), (4.0, 10.0)] {
                p.hline(c.x - 3.0..=c.x - 3.0 + w, c.y + y, Stroke::new(1.4, ink));
            }
        }
        Mark::Rule => {
            p.hline(c.x - 8.0..=c.x + 8.0, c.y, Stroke::new(1.6, ink));
        }
    }
    resp.on_hover_text(tip)
}

/// The buttons above the Markdown text. Says which was pressed.
fn md_tools(ui: &mut Ui, pal: &Pal) -> Option<Tool> {
    ui.spacing_mut().item_spacing = egui::vec2(2.0, 2.0);
    let mut picked = None;
    let gap = |ui: &mut Ui| {
        let (r, _) = ui.allocate_exact_size(egui::vec2(11.0, 30.0), Sense::hover());
        ui.painter().vline(r.center().x, r.min.y + 7.0..=r.max.y - 7.0, Stroke::new(1.0, pal.border));
    };
    let mut button = |ui: &mut Ui, mark: Mark, tip: &str, tool: Tool| {
        if tool_button(ui, mark, tip, pal).clicked() {
            picked = Some(tool);
        }
    };
    button(ui, Mark::Words("B"), t("Bold (Ctrl+B)"), Tool::Bold);
    button(ui, Mark::Italic, t("Italic (Ctrl+I)"), Tool::Italic);
    button(ui, Mark::Struck, t("Struck through"), Tool::Strike);
    button(ui, Mark::Angles, t("Code, inside a line"), Tool::Code);
    gap(ui);
    button(ui, Mark::Words("H1"), t("Heading"), Tool::Heading(1));
    button(ui, Mark::Words("H2"), t("Smaller heading"), Tool::Heading(2));
    button(ui, Mark::Words("H3"), t("Smallest heading"), Tool::Heading(3));
    gap(ui);
    button(ui, Mark::Icon(Icon::List), t("List"), Tool::Bullets);
    button(ui, Mark::Words("1."), t("Numbered list"), Tool::Numbers);
    button(ui, Mark::Icon(Icon::Check), t("List of things to do"), Tool::Tasks);
    button(ui, Mark::Quote, t("Quote"), Tool::Quote);
    gap(ui);
    button(ui, Mark::Icon(Icon::Link), t("Link"), Tool::Link);
    button(ui, Mark::Code("{ }"), t("Block of code"), Tool::CodeBlock);
    button(ui, Mark::Rule, t("Line across"), Tool::Rule);
    // A table: its size is picked from a grid.
    let table = tool_button(ui, Mark::Icon(Icon::Grid), t("Table"), pal);
    egui::Popup::menu(&table).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        const COLS: usize = 8;
        const ROWS: usize = 6;
        const CELL: f32 = 22.0;
        ui.spacing_mut().item_spacing = egui::vec2(0.0, 6.0);
        ui.label(RichText::new(t("New table")).font(font(12.5)).color(pal.subtle));
        let (r, resp) = ui.allocate_exact_size(egui::vec2(COLS as f32 * CELL, ROWS as f32 * CELL), Sense::click());
        let over = resp.hover_pos().map(|p| ((((p.x - r.min.x) / CELL) as usize).min(COLS - 1) + 1, (((p.y - r.min.y) / CELL) as usize).min(ROWS - 1) + 1));
        for row in 0..ROWS {
            for col in 0..COLS {
                let cell = Rect::from_min_size(Pos2::new(r.min.x + col as f32 * CELL, r.min.y + row as f32 * CELL), egui::vec2(CELL, CELL)).shrink(2.0);
                let on = over.is_some_and(|(c, r)| col < c && row < r);
                ui.painter().rect(cell, CornerRadius::same(4), if on { pal.accent.gamma_multiply(0.35) } else { pal.raised }, Stroke::new(1.0, if on { pal.accent } else { pal.border }), StrokeKind::Inside);
            }
        }
        let words = match over {
            Some((c, r)) => tf("{columns} wide, {rows} under the headings", &[("columns", &tn(c, "1 column", "{n} columns")), ("rows", &tn(r, "1 row", "{n} rows"))]),
            None => t("Point at how big it should be.").to_string(),
        };
        ui.label(RichText::new(words).font(font(12.5)).color(pal.text));
        if resp.clicked() {
            if let Some((c, r)) = over {
                picked = Some(Tool::Table(r, c));
            }
            ui.close();
        }
    });
    picked
}
