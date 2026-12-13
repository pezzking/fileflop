//! Signing in, and looking into an FTP mount. (The admins' screens are in `panel/`.)

use crate::app::{Dialog, FileflopApp};
use crate::icons::{self, Icon};
use crate::model;
use crate::theme::display;
use crate::theme::{self, font};
use crate::views::ROW_HEIGHT;
use crate::widgets::*;
use eframe::egui::{self, Align, Align2, CornerRadius, Frame, Layout, Margin, Pos2, Rect, RichText, ScrollArea, Sense, Stroke, StrokeKind, Ui};

impl FileflopApp {
    // ───────────────────────── signing in ─────────────────────────

    pub fn sign_in_screen(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let area = ui.max_rect();
        let width = 380.0;
        let card_rect = Rect::from_center_size(area.center() - egui::vec2(0.0, 20.0), egui::vec2(width, 10.0));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_size(Pos2::new(card_rect.min.x, (area.center().y - 230.0).max(area.min.y + 20.0)), egui::vec2(width, area.height()))));
        let ui = &mut child;
        Frame::new().fill(pal.card).stroke(Stroke::new(1.0, pal.border)).corner_radius(CornerRadius::same(18)).inner_margin(Margin::same(26)).show(ui, |ui| {
            ui.set_width(width - 52.0);
            ui.spacing_mut().item_spacing.y = 6.0;
            ui.vertical_centered(|ui| {
                let (r, _) = ui.allocate_exact_size(egui::vec2(64.0, 64.0), Sense::hover());
                egui::Image::new(&self.logo).paint_at(ui, self.logo_in(r));
                ui.add_space(6.0);
                ui.label(RichText::new(format!("Sign in to {}", self.site_looks().name)).font(display(20.0)).color(pal.text));
            });
            ui.add_space(10.0);
            let Some(state) = &self.state else {
                ui.vertical_centered(|ui| {
                    match &self.load_error {
                        Some(e) => note(ui, e, true, &pal),
                        None => {
                            ui.spinner();
                        }
                    };
                });
                return;
            };
            let provider = state.provider;
            if state.directory {
                // The same two fields take a directory name: said before anyone types.
                ui.vertical_centered(|ui| ui.label(RichText::new("Your organisation's name and password work here too.").font(font(12.5)).color(pal.subtle)));
                ui.add_space(4.0);
            }
            let first = ui.memory(|m| m.data.get_temp::<bool>(egui::Id::unique("signin-shown")).is_none());
            let r = field(ui, "Name", &mut self.sign_in.name, false, "", &pal);
            if first {
                ui.memory_mut(|m| m.data.insert_temp(egui::Id::unique("signin-shown"), true));
                r.request_focus();
            }
            ui.add_space(2.0);
            let p = field(ui, "Password", &mut self.sign_in.password, true, "", &pal);
            let go = (r.lost_focus() || p.lost_focus()) && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if let Some(e) = &self.sign_in.error {
                ui.add_space(2.0);
                note(ui, e, true, &pal);
            }
            ui.add_space(8.0);
            if self.sign_in.waiting {
                ui.vertical_centered(|ui| ui.spinner());
            } else if primary_button(ui, "Sign in", None, Some(ui.available_width())).clicked() || go {
                self.try_sign_in();
            }
            if provider {
                ui.add_space(6.0);
                let w = ui.available_width();
                let (r, resp) = ui.allocate_exact_size(egui::vec2(w, 36.0), Sense::click());
                ui.painter().rect(r, CornerRadius::same(10), if resp.hovered() { pal.hover } else { pal.raised }, Stroke::new(1.0, pal.border), StrokeKind::Inside);
                ui.painter().text(r.center(), Align2::CENTER_CENTER, "Sign in with your organisation", font(14.0), pal.text);
                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() && !self.sign_in.waiting {
                    self.provider_sign_in();
                }
            }
        });
    }


    // ───────────────────────── looking into an FTP mount ─────────────────────────

    pub fn remote_page(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let Some(r) = &self.remote else { return };
        let (entries, loading, error, selected, writable, at_top) = (r.entries.clone(), r.loading, r.error.clone(), r.selected.clone(), r.mount.writable, r.path.is_empty());
        let chosen = selected.as_ref().and_then(|n| entries.iter().find(|e| &e.name == n)).cloned();

        ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), 40.0), Layout::left_to_right(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            match &chosen {
                None => {
                    ui.add_space(4.0);
                    let line = if loading {
                        "Asking the server…".to_string()
                    } else {
                        let folders = entries.iter().filter(|e| e.is_dir).count();
                        format!("{} folders, {} files on the server{}", folders, entries.len() - folders, if self.busy > 0 { "  ·  Working…" } else { "" })
                    };
                    ui.label(RichText::new(line).font(font(13.0)).color(pal.subtle));
                }
                Some(e) => {
                    if icon_button(ui, Icon::Close, "Clear the selection", &pal, false, true).clicked() {
                        if let Some(r) = &mut self.remote {
                            r.selected = None;
                        }
                    }
                    ui.label(RichText::new(&e.name).font(font(13.5)).color(pal.text));
                    ui.add_space(10.0);
                    if !e.is_dir {
                        if icon_button(ui, Icon::Eye, "Open in a new tab", &pal, false, true).clicked() {
                            self.remote_look(&e.name);
                        }
                        if icon_button(ui, Icon::Download, "Download", &pal, false, true).clicked() {
                            self.remote_fetch(&e.name, false);
                        }
                        if icon_button(ui, Icon::Home, "Copy to My files (to work on it there)", &pal, false, true).clicked() {
                            self.remote_fetch(&e.name, true);
                        }
                    }
                    if writable {
                        if icon_button(ui, Icon::Pencil, "Rename…", &pal, false, true).clicked() {
                            self.dialog = Some(Dialog::RemoteRename { from: e.name.clone(), name: e.name.clone() });
                        }
                        if icon_button(ui, Icon::Trash, "Remove from the server…", &pal, false, true).clicked() {
                            self.dialog = Some(Dialog::RemoteDelete { name: e.name.clone(), is_dir: e.is_dir });
                        }
                    }
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                if soft_button(ui, "Ask again", Some(Icon::Restore), &pal, false).clicked() {
                    self.remote_list();
                }
                if writable && soft_button(ui, "New folder", Some(Icon::FolderPlus), &pal, false).clicked() {
                    self.dialog = Some(Dialog::RemoteNewFolder { name: "New folder".into() });
                }
                if !at_top && soft_button(ui, "Up", Some(Icon::Up), &pal, false).clicked() {
                    let path = self.remote.as_ref().map(|r| r.path.clone()).unwrap_or_default();
                    let up = path.rsplit_once('/').map(|(a, _)| a.to_string()).unwrap_or_default();
                    self.remote_go(up);
                }
            });
        });

        if let Some(e) = &error {
            ui.add_space(40.0);
            ui.vertical_centered(|ui| {
                let (r, _) = ui.allocate_exact_size(egui::vec2(60.0, 60.0), Sense::hover());
                icons::draw(ui.painter(), r.shrink(8.0), Icon::Server, pal.faint);
                ui.label(RichText::new("The server couldn't be asked").font(font(17.0)).color(pal.text));
                ui.add(egui::Label::new(RichText::new(e).font(font(13.5)).color(pal.subtle)).wrap());
            });
            return;
        }
        if entries.is_empty() && !loading {
            ui.add_space(40.0);
            ui.vertical_centered(|ui| {
                ui.label(RichText::new("This folder on the server is empty").font(font(16.0)).color(pal.text));
                if writable {
                    ui.label(RichText::new("Drop files onto the page to send them there.").font(font(13.0)).color(pal.subtle));
                }
            });
            return;
        }
        let mut enter: Option<String> = None;
        let mut look: Option<String> = None;
        ui.spacing_mut().item_spacing.y = 0.0;
        ScrollArea::vertical().id_salt("remote").auto_shrink([false, false]).show_rows(ui, ROW_HEIGHT, entries.len(), |ui, range| {
            for i in range {
                let e = &entries[i];
                let (row, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), ROW_HEIGHT), Sense::click());
                let on = selected.as_deref() == Some(e.name.as_str());
                if on || resp.hovered() {
                    ui.painter().rect_filled(row.shrink2(egui::vec2(0.0, 1.0)), CornerRadius::same(9), if on { pal.accent_soft } else { pal.hover });
                }
                let kind = if e.is_dir { model::Kind::Folder } else { model::kind_of(&e.name, false) };
                icons::draw(ui.painter(), Rect::from_min_size(Pos2::new(row.min.x + 12.0, row.center().y - 9.0), egui::vec2(18.0, 18.0)), if e.is_dir { Icon::Folder } else { Icon::File }, theme::kind_color(kind));
                let g = elided(ui.painter(), &e.name, font(14.0), pal.text, row.width() - 330.0);
                ui.painter().galley(Pos2::new(row.min.x + 42.0, row.center().y - g.size().y / 2.0), g, pal.text);
                if !e.is_dir {
                    ui.painter().text(Pos2::new(row.max.x - 190.0, row.center().y), Align2::RIGHT_CENTER, model::human_size(e.size), font(12.5), pal.subtle);
                }
                if let Some(t) = e.modified {
                    ui.painter().text(Pos2::new(row.max.x - 12.0, row.center().y), Align2::RIGHT_CENTER, model::human_time(t), font(12.5), pal.subtle);
                }
                if resp.double_clicked() {
                    if e.is_dir {
                        enter = Some(e.name.clone());
                    } else {
                        look = Some(e.name.clone());
                    }
                } else if resp.clicked() {
                    if let Some(r) = &mut self.remote {
                        r.selected = Some(e.name.clone());
                    }
                }
            }
        });
        if let Some(name) = enter {
            let path = self.remote_join(&name);
            self.remote_go(path);
        }
        if let Some(name) = look {
            self.remote_look(&name);
        }
    }
}
