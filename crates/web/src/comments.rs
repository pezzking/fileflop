//! Comments in the details panel: the tabs "Details" and "Comments (n)", the list of one item's
//! comments with a box to write, and the small count mark beside a name in the list and on tiles.
//! The server keeps them and decides who may see and change them (`crates/server/src/comments.rs`).

use crate::app::FileflopApp;
use crate::lang::{t, tf};
use crate::net;
use crate::theme::{font, Pal};
use crate::widgets::*;
use eframe::egui::{self, Align2, CornerRadius, Margin, Pos2, Rect, RichText, ScrollArea, Sense, Stroke, Ui};
use fileflop_shared::comments::{clean_text, said_when, CommentOp, CommentRequest, CommentView};
use std::path::{Path, PathBuf};

/// Room kept under the list for the box to write in and its button; in a low window, a smaller box.
const COMPOSER_HEIGHT: f32 = 128.0;
const LOW_COMPOSER_HEIGHT: f32 = 100.0;
/// Below this much room for the whole tab, the box to write in is made smaller.
const LOW: f32 = 280.0;

#[derive(Default)]
pub struct CommentsState {
    /// The Comments tab is chosen (otherwise Details); it stays chosen from one item to the next.
    pub open: bool,
    /// Whose comments these are: the place's id and the path in it.
    item: Option<(String, PathBuf)>,
    /// None while they are on the way.
    list: Option<Result<Vec<CommentView>, String>>,
    draft: String,
    /// The comment being changed, and its words so far.
    editing: Option<(String, String)>,
    /// The comment whose "Remove" was pressed once (a second press removes it).
    removing: Option<String>,
    sending: bool,
    error: Option<String>,
}

impl FileflopApp {
    /// How many comments something of the folder being shown has, as far as the page knows.
    pub fn comment_count(&self, path: &Path) -> u32 {
        if let (Some((root, p)), Some(Ok(list))) = (&self.comments.item, &self.comments.list) {
            if *root == self.root_id() && p == path {
                return list.len() as u32;
            }
        }
        self.meta.comments.get(&self.rel(path)).copied().unwrap_or(0)
    }

    /// Makes sure the comments of `path` are the ones held, asking the server when they aren't.
    fn comments_of(&mut self, path: &Path) {
        let item = (self.root_id(), path.to_path_buf());
        if self.comments.item.as_ref() != Some(&item) {
            self.comments.item = Some(item);
            self.comments.list = None;
            self.comments.draft.clear();
            self.comments.editing = None;
            self.comments.removing = None;
            self.comments.error = None;
            self.comments_ask();
        }
    }

    fn comments_ask(&mut self) {
        let Some((root, path)) = self.comments.item.clone() else { return };
        let url = net::url("/api/comments", &[("root", &root), ("path", &path.to_string_lossy())]);
        self.get(url, move |app, r: Result<Vec<CommentView>, String>| {
            if app.comments.item.as_ref() == Some(&(root, path)) {
                app.comments.list = Some(r);
            }
        });
    }

    /// Something changed elsewhere: the comments held are read again (what is being written stays), so the
    /// count and the tab are right even while the Details tab is shown.
    pub fn comments_reload(&mut self) {
        if self.comments.item.is_some() {
            self.comments_ask();
        }
    }

    fn comments_send(&mut self, op: CommentOp) {
        let Some((root, path)) = self.comments.item.clone() else { return };
        self.comments.sending = true;
        self.comments.error = None;
        let body = CommentRequest { root: root.clone(), path: path.to_string_lossy().to_string(), op: op.clone() };
        self.post("/api/comment", &body, move |app, r: Result<Vec<CommentView>, String>| {
            app.comments.sending = false;
            // (The count of that item is right now, even when another item is chosen meanwhile.)
            if let (Ok(list), true) = (&r, root == app.root_id()) {
                let rel = app.rel(&path);
                if list.is_empty() {
                    app.meta.comments.remove(&rel);
                } else {
                    app.meta.comments.insert(rel, list.len() as u32);
                }
            }
            if app.comments.item.as_ref() != Some(&(root.clone(), path.clone())) {
                return;
            }
            match r {
                Ok(list) => {
                    app.comments.list = Some(Ok(list));
                    match op {
                        CommentOp::Add { .. } => app.comments.draft.clear(),
                        CommentOp::Change { .. } => app.comments.editing = None,
                        CommentOp::Remove { .. } => app.comments.removing = None,
                    }
                }
                Err(e) => app.comments.error = Some(e),
            }
        });
    }

    /// The two tabs at the top of the details panel. True when Comments is chosen.
    pub fn details_tabs(&mut self, ui: &mut Ui, path: &Path) -> bool {
        let pal = self.pal;
        // Comments switched off here (plan 022): no tabs, only the details.
        if !self.features().comments {
            self.comments.open = false;
            return false;
        }
        let n = self.comment_count(path);
        let label = if n == 0 { t("Comments").to_string() } else { tf("Comments ({n})", &[("n", &n)]) };
        let current = if self.comments.open { "comments" } else { "details" };
        if let Some(k) = segmented(ui, &[("details", t("Details")), ("comments", &label)], current, &pal) {
            self.comments.open = k == "comments";
        }
        ui.add_space(10.0);
        if self.comments.open {
            self.comments_of(path);
        }
        self.comments.open
    }

    /// The Comments tab: the comments, oldest first, and a box to write at the bottom.
    pub fn comments_panel(&mut self, ui: &mut Ui, path: &Path) {
        let pal = self.pal;
        self.comments_of(path);
        let w = ui.available_width();
        // Which thing they are about: its name, or the place's at its top.
        let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| self.root_name());
        ui.add(egui::Label::new(RichText::new(name).font(font(15.0)).color(pal.text)).truncate());
        ui.add_space(8.0);
        let room = ui.available_height();
        let low = room < LOW;
        let composer = if low { LOW_COMPOSER_HEIGHT } else { COMPOSER_HEIGHT } + if self.writable() || low { 0.0 } else { 36.0 } + if self.comments.error.is_some() { 20.0 } else { 0.0 };
        let list_height = (room - composer).max(40.0);
        let mut todo: Option<CommentOp> = None;
        ScrollArea::vertical().id_salt("comments").max_height(list_height).auto_shrink([false, false]).stick_to_bottom(true).show(ui, |ui| {
            ui.set_width(w);
            match &self.comments.list {
                None => small(ui, t("Looking for comments…"), &pal),
                Some(Err(e)) => note(ui, &tf("The comments couldn't be read. {error}", &[("error", &e)]), true, &pal),
                Some(Ok(list)) if list.is_empty() => {
                    ui.add_space(4.0);
                    ui.add(egui::Label::new(RichText::new(t("No comments yet.")).font(font(13.5)).color(pal.text)).wrap());
                    ui.add(egui::Label::new(RichText::new(t("Write the first one below. Everyone who can see this here can read it.")).font(font(12.5)).color(pal.subtle)).wrap());
                }
                Some(Ok(list)) => {
                    let now = crate::model::now();
                    for c in list.clone() {
                        if let Some(op) = self.one_comment(ui, &c, now, &pal) {
                            todo = Some(op);
                        }
                        ui.add_space(10.0);
                    }
                }
            }
        });
        if let Some(op) = todo {
            self.comments_send(op);
        }
        ui.add_space(6.0);
        if let Some(e) = &self.comments.error {
            note(ui, e, true, &pal);
        }
        // (In a low window this goes into the box's hint.)
        let look_only = !self.writable();
        if look_only && !low {
            small(ui, t("You can't change files here, but you may comment."), &pal);
        }
        // The box to write in; Ctrl+Enter (Cmd+Enter on a Mac) sends, as the button does.
        let id = ui.make_persistent_id("comment draft");
        let send_key = ui.memory(|m| m.has_focus(id)) && ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Enter));
        ui.add(
            egui::TextEdit::multiline(&mut self.comments.draft)
                .id(id)
                .hint_text(RichText::new(if look_only && low { t("Write a comment (files here are look-only)…") } else { t("Write a comment…") }).color(pal.faint))
                .desired_width(w)
                .desired_rows(if low { 2 } else { 3 })
                .font(font(13.0))
                .margin(Margin::symmetric(8, 6)),
        );
        ui.add_space(6.0);
        let mut send = send_key;
        ui.horizontal(|ui| {
            let hint = if ui.ctx().os() == egui::os::OperatingSystem::Mac { t("Cmd+Enter sends") } else { t("Ctrl+Enter sends") };
            ui.label(RichText::new(hint).font(font(11.5)).color(pal.faint));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let ready = !self.comments.sending && !self.comments.draft.trim().is_empty();
                if ui.add_enabled_ui(ready, |ui| primary_button(ui, if self.comments.sending { t("Sending…") } else { t("Send") }, None, None)).inner.clicked() {
                    send = true;
                }
            });
        });
        if send && !self.comments.sending {
            match clean_text(&self.comments.draft) {
                Ok(text) => self.comments_send(CommentOp::Add { text }),
                Err(e) => self.comments.error = Some(e),
            }
        }
    }

    /// One comment: who, when, the words; for the writer "Change", and "Remove" for whoever may.
    fn one_comment(&mut self, ui: &mut Ui, c: &CommentView, now: u64, pal: &Pal) -> Option<CommentOp> {
        let mut op = None;
        let when = match c.edited {
            Some(_) => tf("{when} · changed", &[("when", &said_when(c.at, now))]),
            None => said_when(c.at, now),
        };
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            ui.label(RichText::new(&c.name).font(font(13.0)).color(pal.text).strong());
            ui.label(RichText::new(when).font(font(11.5)).color(pal.faint)).on_hover_text(crate::model::full_time(c.at));
        });
        let editing = self.comments.editing.as_ref().filter(|(id, _)| *id == c.id).map(|(_, t)| t.clone());
        match editing {
            Some(mut text) => {
                ui.add(egui::TextEdit::multiline(&mut text).desired_width(ui.available_width()).desired_rows(2).font(font(13.0)).margin(Margin::symmetric(8, 6)));
                if let Some((_, t)) = &mut self.comments.editing {
                    *t = text.clone();
                }
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 12.0;
                    if link(ui, t("Save"), pal.accent) {
                        op = Some(CommentOp::Change { id: c.id.clone(), text });
                    }
                    if link(ui, t("Cancel"), pal.subtle) {
                        self.comments.editing = None;
                    }
                });
            }
            None => {
                ui.add(egui::Label::new(RichText::new(&c.text).font(font(13.0)).color(pal.text)).wrap().selectable(true));
                if c.mine || c.may_remove {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 12.0;
                        if self.comments.removing.as_deref() == Some(c.id.as_str()) {
                            ui.label(RichText::new(t("Remove it?")).font(font(12.0)).color(pal.subtle));
                            if link(ui, t("Yes, remove"), pal.danger) {
                                op = Some(CommentOp::Remove { id: c.id.clone() });
                            }
                            if link(ui, t("No"), pal.subtle) {
                                self.comments.removing = None;
                            }
                        } else {
                            if c.mine && link(ui, t("Change"), pal.accent) {
                                self.comments.editing = Some((c.id.clone(), c.text.clone()));
                                self.comments.removing = None;
                            }
                            if c.may_remove && link(ui, t("Remove"), pal.subtle) {
                                self.comments.removing = Some(c.id.clone());
                            }
                        }
                    });
                }
            }
        }
        op
    }
}

/// A small word that does something when clicked.
fn link(ui: &mut Ui, text: &str, color: egui::Color32) -> bool {
    let r = ui.add(egui::Label::new(RichText::new(text).font(font(12.0)).color(color)).sense(Sense::click()));
    let hovered = r.hovered();
    let r = r.on_hover_cursor(egui::CursorIcon::PointingHand);
    if hovered {
        ui.painter().hline(r.rect.x_range(), r.rect.max.y, Stroke::new(1.0, color));
    }
    r.clicked()
}

/// The width of the count mark for `n` comments.
pub fn mark_width(p: &egui::Painter, n: u32) -> f32 {
    text_width(p, &n.to_string(), font(10.5)) + 22.0
}

/// A small speech bubble with the number of comments, its left side at `x`, its middle at `y`.
/// `on_picture`: drawn over a picture (a dark backing, light ink) rather than on the row.
pub fn count_mark(p: &egui::Painter, x: f32, y: f32, n: u32, pal: &Pal, on_picture: bool) -> f32 {
    let w = mark_width(p, n);
    let rect = Rect::from_min_size(Pos2::new(x, y - 9.0), egui::vec2(w, 18.0));
    let (fill, ink) = if on_picture { (egui::Color32::from_black_alpha(150), egui::Color32::WHITE) } else { (pal.accent_soft, pal.accent) };
    p.rect_filled(rect, CornerRadius::same(9), fill);
    // The bubble: a rounded box with a little tail at its lower left.
    let b = Rect::from_min_size(Pos2::new(rect.min.x + 6.0, y - 4.5), egui::vec2(9.0, 7.0));
    p.rect_stroke(b, CornerRadius::same(2), Stroke::new(1.2, ink), egui::StrokeKind::Middle);
    p.add(egui::Shape::line(vec![Pos2::new(b.min.x + 2.0, b.max.y), Pos2::new(b.min.x + 1.5, b.max.y + 2.5), Pos2::new(b.min.x + 4.5, b.max.y)], Stroke::new(1.2, ink)));
    p.text(Pos2::new(b.max.x + 3.5, y), Align2::LEFT_CENTER, n.to_string(), font(10.5), ink);
    w
}
