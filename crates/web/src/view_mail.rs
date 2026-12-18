//! A mail file (`.eml`) looked at (plan 056): its head, its attachments with "Save here" and "Download", and its
//! text, which can be selected and copied. The server read it (`mail_file.rs`): the text is plain text, an HTML
//! mail's with its tags taken out; nothing in a mail is ever drawn as HTML or fetched.

use crate::app::FileflopApp;
use crate::icons::{self, Icon};
use crate::lang::{t, tn};
use crate::model::{self, Entry};
use crate::net;
use crate::theme::{display, font};
use crate::widgets::{elided, icon_button, soft_button, text_width};
use eframe::egui::{self, CornerRadius, Frame, Margin, Pos2, Rect, ScrollArea, Sense, Stroke, StrokeKind, Ui};
use fileflop_shared::api::OpResult;
use fileflop_shared::mailfile::{MailAttachmentSave, MailShown};

impl FileflopApp {
    /// Draws a mail in `area`.
    pub fn mail_show(&mut self, ui: &mut Ui, area: Rect, m: &MailShown, e: &Entry) {
        let pal = self.pal;
        let width = area.width().min(940.0);
        let sheet = Rect::from_center_size(area.center(), egui::vec2(width, area.height()));
        ui.painter().rect(sheet, CornerRadius::same(14), pal.card, Stroke::new(1.0, pal.border), StrokeKind::Inside);
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(sheet.shrink2(egui::vec2(6.0, 8.0))));
        let may_save = self.may().upload && self.shown_collection().is_none() && self.check_writable().is_ok();
        let may_download = self.may().download;
        let (mut save, mut download) = (None, None);
        ScrollArea::vertical().id_salt("mail").auto_shrink([false, false]).show(&mut child, |ui| {
            let side = if width < 600.0 { 16 } else { 28 };
            Frame::new().inner_margin(Margin::symmetric(side, 18)).show(ui, |ui| {
                let inner = ui.available_width();
                let subject = if m.subject.trim().is_empty() { t("(no subject)").to_string() } else { m.subject.clone() };
                ui.add(egui::Label::new(egui::RichText::new(subject).font(display(19.0)).color(pal.text)).wrap());
                ui.add_space(10.0);
                // The head: a word and its value, the words in one column.
                let rows = [(t("From"), &m.from), (t("To"), &m.to), (t("Cc"), &m.cc), (t("Date"), &m.date)];
                let label_w = rows.iter().map(|(w, _)| text_width(ui.painter(), w, font(12.5))).fold(0.0, f32::max) + 14.0;
                for (word, value) in rows {
                    if value.trim().is_empty() {
                        continue;
                    }
                    ui.horizontal_top(|ui| {
                        let (r, _) = ui.allocate_exact_size(egui::vec2(label_w, 20.0), Sense::hover());
                        ui.painter().text(Pos2::new(r.min.x, r.center().y), egui::Align2::LEFT_CENTER, word, font(12.5), pal.subtle);
                        ui.add(egui::Label::new(egui::RichText::new(value.as_str()).font(font(13.5)).color(pal.text)).wrap().selectable(true));
                    });
                }
                // The attachments.
                if !m.attachments.is_empty() {
                    ui.add_space(12.0);
                    ui.label(egui::RichText::new(tn(m.attachments.len(), "1 attachment", "{n} attachments")).font(font(12.5)).color(pal.subtle));
                    ui.add_space(4.0);
                    for a in &m.attachments {
                        let (row, _) = ui.allocate_exact_size(egui::vec2(inner, 38.0), Sense::hover());
                        ui.painter().rect(row, CornerRadius::same(9), pal.raised, Stroke::new(1.0, pal.border), StrokeKind::Inside);
                        icons::draw(ui.painter(), Rect::from_min_size(Pos2::new(row.min.x + 10.0, row.center().y - 8.0), egui::vec2(16.0, 16.0)), Icon::File, pal.subtle);
                        // Buttons at the right: Save here, Download.
                        let mut x = row.max.x - 6.0;
                        let mut buttons = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_max(Pos2::new(row.min.x, row.min.y + 3.0), Pos2::new(x, row.max.y - 3.0))).layout(egui::Layout::right_to_left(egui::Align::Center)));
                        if may_download && icon_button(&mut buttons, Icon::Download, t("Download"), &pal, false, true).clicked() {
                            download = Some(a.index);
                        }
                        if may_save {
                            let r = if inner < 460.0 { icon_button(&mut buttons, Icon::Folder, t("Save in this folder"), &pal, false, true) } else { soft_button(&mut buttons, t("Save here"), Some(Icon::Folder), &pal, false).on_hover_text(t("Save in this folder")) };
                            if r.clicked() {
                                save = Some(a.index);
                            }
                        }
                        x = buttons.min_rect().min.x - 10.0;
                        let size = model::human_size(a.size);
                        let size_w = text_width(ui.painter(), &size, font(12.0));
                        let name_room = (x - (row.min.x + 34.0) - size_w - 12.0).max(40.0);
                        let g = elided(ui.painter(), &a.name, font(13.5), pal.text, name_room);
                        let gw = g.size().x;
                        ui.painter().galley(Pos2::new(row.min.x + 34.0, row.center().y - g.size().y / 2.0), g, pal.text);
                        ui.painter().text(Pos2::new(row.min.x + 34.0 + gw + 10.0, row.center().y), egui::Align2::LEFT_CENTER, size, font(12.0), pal.subtle);
                        ui.add_space(6.0);
                    }
                }
                ui.add_space(12.0);
                ui.painter().hline(ui.max_rect().x_range(), ui.cursor().min.y, Stroke::new(1.0, pal.border));
                ui.add_space(14.0);
                if m.from_html {
                    ui.label(egui::RichText::new(t("This mail is HTML. It is shown as text: nothing in it is loaded.")).font(font(12.5)).color(pal.faint));
                    ui.add_space(8.0);
                }
                if m.body.trim().is_empty() {
                    ui.label(egui::RichText::new(t("This mail has no text.")).color(pal.faint));
                } else {
                    // (Selectable, as the text of a file looked at is.)
                    let mut shown: &str = m.body.as_str();
                    ui.add(egui::TextEdit::multiline(&mut shown).frame(Frame::NONE).margin(Margin::ZERO).desired_width(inner).desired_rows(1).font(font(14.5)).text_color(pal.text));
                }
                if m.cut {
                    ui.add_space(10.0);
                    ui.label(egui::RichText::new(t("… this is only the beginning of a long mail.")).font(font(12.5)).color(pal.faint));
                }
            });
        });
        let (root, p) = self.read_at(&e.path);
        if let Some(index) = download {
            net::download(&net::url("/api/mail-file/part", &[("root", &root), ("path", &p), ("index", &index.to_string())]));
        }
        if let Some(index) = save {
            let ask = MailAttachmentSave { root, path: p.into(), index };
            self.post("/api/mail-file/save", &ask, |app, r: Result<OpResult, String>| match r {
                Ok(done) => {
                    app.toast(done.text);
                    app.refresh_items();
                }
                Err(e) => app.oops(e),
            });
        }
    }
}
