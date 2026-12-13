//! The page's own editor for text and code files: the whole file in a text area with line numbers and
//! colours, Markdown with its formatted preview beside it (or behind a Write | Preview switch in a narrow
//! window), JSON and XML checked as they are typed and tidied on request. Saved through the server, which
//! refuses a file that changed since it was opened; overwriting it then asks first, and so does closing with
//! changes that aren't saved.

use crate::app::FileflopApp;
use crate::icons::Icon;
use crate::markdown::{self, Block};
use crate::model::{self, Entry, Kind};
use crate::net;
use crate::syntax::{self, Lang};
use crate::theme::{self, display, font, mono};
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
    md: Option<(u64, Rc<Vec<Block>>)>,
    /// The coloured text as last laid out, by the text, the width and the theme (laying out a big file at
    /// every frame would be slow).
    colours: Option<((u64, u32, [u8; 8]), std::sync::Arc<egui::Galley>)>,
    focus: bool,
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

    fn blocks(&mut self) -> Rc<Vec<Block>> {
        let h = hash(&self.text);
        match &self.md {
            Some((k, b)) if *k == h => b.clone(),
            _ => {
                let b = Rc::new(markdown::parse(&self.text));
                self.md = Some((h, b.clone()));
                b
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
            && !matches!(self.place, crate::app::Place::Trash | crate::app::Place::Remote | crate::app::Place::Shared)
            && self.writable()
            && self.may().upload
    }

    pub fn open_text_editor(&mut self, e: &Entry) {
        if e.size > TEXT_EDIT_MOST {
            self.oops(format!("\"{}\" is too big to edit here: at most {}. You can still look at it and download it.", e.name, model::human_size(TEXT_EDIT_MOST)));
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
            colours: None,
            focus: true,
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
        let (esc, save) = ctx.input_mut(|i| (i.consume_key(egui::Modifiers::NONE, egui::Key::Escape), i.consume_key(egui::Modifiers::COMMAND, egui::Key::S)));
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
        let Some(mut ed) = self.text_editor.take() else { return };
        let width = ui.available_width();
        let wide = width >= SIDE_BY_SIDE;
        let (mut close, mut save, mut format, mut reload) = (false, false, false, false);
        let changed = ed.changed();

        // ── the bar at the top ──
        ui.allocate_ui_with_layout(egui::vec2(width, 56.0), Layout::left_to_right(Align::Center), |ui| {
            ui.add_space(12.0);
            ui.spacing_mut().item_spacing.x = 6.0;
            if icon_button(ui, Icon::Left, "Close (Esc)", &pal, false, true).clicked() {
                close = true;
            }
            let (icon, _) = ui.allocate_exact_size(egui::vec2(26.0, 30.0), Sense::hover());
            theme::file_art(ui.painter(), icon, ed.entry.kind, "", &pal);
            ui.add_space(2.0);
            // Room for the buttons on the right: Save, and Format for JSON and XML.
            let buttons = 90.0 + if syntax::format(&ed.ext, "").is_some() { 96.0 } else { 0.0 };
            let room = (ui.available_width() - buttons - 110.0).max(60.0);
            let g = elided(ui.painter(), &ed.entry.name, font(16.0), pal.text, room);
            let (r, _) = ui.allocate_exact_size(egui::vec2(g.size().x, 30.0), Sense::hover());
            ui.painter().galley(Pos2::new(r.min.x, r.center().y - g.size().y / 2.0), g, pal.text);
            let state = if ed.saving {
                "Saving…"
            } else if changed {
                "Not saved"
            } else if !ed.may_save && !ed.loading && ed.failed.is_none() {
                "Can view"
            } else {
                ""
            };
            if !state.is_empty() {
                ui.label(RichText::new(state).font(font(12.5)).color(if changed { pal.star } else { pal.subtle }));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(14.0);
                ui.spacing_mut().item_spacing.x = 8.0;
                if ed.may_save {
                    let on = changed && !ed.saving;
                    let r = ui.add_enabled_ui(on, |ui| primary_button(ui, "Save", None, Some(76.0))).inner;
                    if r.on_hover_text(if on { "Save (Ctrl+S)" } else { "Nothing to save" }).clicked() && on {
                        save = true;
                    }
                }
                if syntax::format(&ed.ext, "").is_some() && !ed.loading && ed.failed.is_none() && soft_button(ui, "Format", None, &pal, false).on_hover_text("Lay it out again, two spaces a level").clicked() {
                    format = true;
                }
            });
        });
        ui.painter().hline(ui.max_rect().x_range(), ui.cursor().min.y, Stroke::new(1.0, pal.border));

        // ── Write | Preview, for Markdown in a narrow window ──
        if ed.is_markdown() && !wide && !ed.loading && ed.failed.is_none() {
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.add_space(18.0);
                let current = if ed.pane == Pane::Write { "write" } else { "preview" };
                if let Some(p) = segmented(ui, &[("write", "Write"), ("preview", "Preview")], current, &pal) {
                    ed.pane = if p == "write" { Pane::Write } else { Pane::Preview };
                    ed.focus = ed.pane == Pane::Write;
                }
            });
        }

        // ── the text ──
        let mut area = ui.available_rect_before_wrap().shrink2(egui::vec2(18.0, 12.0));
        if ed.loading {
            ui.put(Rect::from_center_size(area.center(), egui::vec2(30.0, 30.0)), egui::Spinner::new().size(26.0).color(pal.accent));
        } else if let Some(why) = ed.failed.clone() {
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_center_size(area.center(), egui::vec2(area.width().min(460.0), 160.0))));
            child.vertical_centered(|ui| {
                ui.label(RichText::new("This file can't be edited here").font(display(17.0)).color(pal.text));
                ui.add_space(6.0);
                ui.add(egui::Label::new(RichText::new(why).font(font(13.5)).color(pal.subtle)).wrap());
                ui.add_space(14.0);
                if soft_button(ui, "Close", None, &pal, false).clicked() {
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
            if let Some(r) = write_rect {
                self.text_area(ui, &mut ed, r);
            }
            if let Some(r) = preview_rect {
                ui.painter().rect(r, CornerRadius::same(12), pal.card, Stroke::new(1.0, pal.border), StrokeKind::Inside);
                let blocks = ed.blocks();
                let dir = ed.entry.path.parent().map(|p| p.to_path_buf()).unwrap_or_default();
                let mut child = ui.new_child(egui::UiBuilder::new().max_rect(r.shrink2(egui::vec2(4.0, 6.0))));
                ScrollArea::vertical().id_salt("md-preview").auto_shrink([false, false]).show(&mut child, |ui| {
                    egui::Frame::new().inner_margin(Margin::symmetric(20, 14)).show(ui, |ui| {
                        ui.set_max_width(ui.available_width().min(760.0));
                        if blocks.is_empty() {
                            ui.label(RichText::new("Nothing to show yet.").font(font(13.5)).color(pal.faint));
                        }
                        let mut pictures = |src: &str| self.md_picture(&dir, src);
                        markdown::show(ui, &blocks, &mut markdown::Look { pal, pictures: &mut pictures });
                    });
                });
            }
            // ── under the text ──
            let line = Rect::from_min_max(Pos2::new(area.min.x, area.max.y + 6.0), Pos2::new(area.max.x, area.max.y + under));
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(line).layout(Layout::left_to_right(Align::Center)));
            if let Some(SaveConflict { conflict: kind, text: c }) = ed.conflict.clone() {
                // (A file that is gone can't be overwritten or read again: the text stays here to copy.)
                let gone = kind == "gone";
                let c = if gone { format!("{c} Your text is still here to copy.") } else { c };
                egui::Frame::new().fill(pal.raised).stroke(Stroke::new(1.0, pal.danger)).corner_radius(CornerRadius::same(10)).inner_margin(Margin::symmetric(12, 4)).show(&mut child, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(c).font(font(13.0)).color(pal.text));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if gone {
                                return;
                            }
                            if soft_button(ui, "Overwrite", None, &pal, true).on_hover_text("Save your text over it; what is there now goes to the trash").clicked() {
                                ed.ask = Some(Ask::Overwrite);
                            }
                            if soft_button(ui, "Reload", None, &pal, false).on_hover_text("Open the file as it is now").clicked() {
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
                small(&mut child, &format!("Can view only: {}", ed.why), &pal);
            }
        }

        // ── doing what was asked ──
        if format {
            if let Some(r) = syntax::format(&ed.ext, &ed.text) {
                match r {
                    Ok(t) if t == ed.text => ed.note = Some(("It is laid out already.".into(), false)),
                    Ok(t) => {
                        ed.text = t;
                        ed.note = Some(("Laid out again. Save to keep it.".into(), false));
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

    /// The text area: line numbers, colours, wrapped to the width there is.
    fn text_area(&mut self, ui: &mut Ui, ed: &mut TextEditor, r: Rect) {
        let pal = self.pal;
        ui.painter().rect(r, CornerRadius::same(12), pal.card, Stroke::new(1.0, pal.border), StrokeKind::Inside);
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(r.shrink2(egui::vec2(4.0, 6.0))));
        let lang = ed.lang;
        let lines = ed.text.matches('\n').count() + 1;
        let digits = lines.to_string().len().max(2) as f32;
        let gutter = 14.0 + digits * 8.2;
        let interactive = ed.may_save;
        ScrollArea::vertical().id_salt("text-edit").auto_shrink([false, false]).show(&mut child, |ui| {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.add_space(gutter + 8.0);
                let TextEditor { text, colours, .. } = &mut *ed;
                let (t, a) = (pal.text.to_array(), pal.accent.to_array());
                let theme_key = [t[0], t[1], t[2], t[3], a[0], a[1], a[2], a[3]];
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
                let out = egui::TextEdit::multiline(text)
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
                }
                if out.response.changed() {
                    ed.note = None;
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
    }

    /// The editor's questions: close without saving, overwrite a changed file, reload and lose changes.
    fn text_editor_question(&mut self, ctx: &egui::Context, ask: Ask, name: &str) {
        let pal = self.pal;
        let frame = egui::Frame::new().fill(pal.raised).stroke(Stroke::new(1.0, pal.border)).corner_radius(CornerRadius::same(16)).inner_margin(Margin::same(22));
        let (title, body) = match ask {
            Ask::Close => ("Close without saving?".to_string(), format!("Your changes to \"{name}\" aren't saved yet.")),
            Ask::Overwrite => (format!("Overwrite \"{name}\"?"), "Someone changed it since you opened it. Your text takes its place; what is there now goes to the trash.".to_string()),
            Ask::Reload => (format!("Reload \"{name}\"?"), "The file is opened again as it is now. Your changes that aren't saved are lost.".to_string()),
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
                        if may_save && primary_button(ui, "Save", None, None).clicked() {
                            answer = Some("save");
                        }
                        if soft_button(ui, "Close without saving", None, &pal, true).clicked() {
                            answer = Some("drop");
                        }
                    }
                    Ask::Overwrite => {
                        if soft_button(ui, "Overwrite", None, &pal, true).clicked() {
                            answer = Some("overwrite");
                        }
                    }
                    Ask::Reload => {
                        if soft_button(ui, "Reload", None, &pal, true).clicked() {
                            answer = Some("reload");
                        }
                    }
                }
                if soft_button(ui, "Cancel", None, &pal, false).clicked() {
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
