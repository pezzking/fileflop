//! Signing in, and looking into an FTP, S3 or SMB mount. (The admins' screens are in `panel/`.)

use crate::app::{Dialog, FileflopApp};
use crate::icons::{self, Icon};
use crate::lang::{t, tf, tn};
use crate::model;
use fileflop_shared::api::{MountKind, SignInFirst};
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
        let (provider, directory, first) = self.state.as_ref().map(|s| (s.provider, s.directory, s.sign_in_first)).unwrap_or_default();
        // One way in, with a small button in the corner of the window for the other; None: the two as tiles, or
        // the password alone when there is no provider.
        let only_provider = match first {
            _ if !provider => None,
            SignInFirst::Both => None,
            SignInFirst::Provider => Some(!self.sign_in.other),
            SignInFirst::Password => Some(self.sign_in.other),
        };
        if let Some(shown) = only_provider {
            self.other_way_in(ui, area, shown);
        }
        self.lang_corner(ui, area);
        let provider = provider && only_provider.is_none();
        // Two tiles side by side when there are two ways in and the window has room; else one under the other.
        let beside = provider && area.width() >= 760.0;
        let width = if beside { 720.0 } else { 380.0_f32.min(area.width() - 24.0) };
        let tall = if provider && !beside { 620.0 } else if only_provider == Some(true) { 300.0 } else { 460.0 };
        // (Clear of the button in the corner.)
        // (Clear of the buttons in the corners: the other way in, the language.)
        let corners = only_provider.is_some() || self.languages().0.len() > 1;
        let top = (area.center().y - tall / 2.0 - 20.0).max(area.min.y + if corners { 64.0 } else { 20.0 });
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_size(Pos2::new(area.center().x - width / 2.0, top), egui::vec2(width, area.height()))));
        let ui = &mut child;
        Frame::new().fill(pal.card).stroke(Stroke::new(1.0, pal.border)).corner_radius(CornerRadius::same(18)).inner_margin(Margin::same(26)).show(ui, |ui| {
            let inner = width - 52.0;
            ui.set_width(inner);
            ui.spacing_mut().item_spacing.y = 6.0;
            ui.vertical_centered(|ui| {
                let (r, _) = ui.allocate_exact_size(egui::vec2(64.0, 64.0), Sense::hover());
                egui::Image::new(&self.logo).paint_at(ui, self.logo_in(r));
                ui.add_space(6.0);
                ui.label(RichText::new(tf("Sign in to {name}", &[("name", &self.site_looks().name)])).font(display(20.0)).color(pal.text));
            });
            ui.add_space(12.0);
            if self.state.is_none() {
                ui.vertical_centered(|ui| {
                    match &self.load_error {
                        Some(e) => note(ui, e, true, &pal),
                        None => {
                            ui.spinner();
                        }
                    };
                });
                return;
            }
            if only_provider == Some(true) {
                self.sign_in_at_the_provider_alone(ui, inner);
                return;
            }
            if !provider {
                self.sign_in_with_a_password(ui, directory, inner);
                return;
            }
            let tile = |ui: &mut Ui, w: f32, least: f32, add: &mut dyn FnMut(&mut Ui, f32)| -> f32 {
                Frame::new()
                    .fill(pal.raised)
                    .stroke(Stroke::new(1.0, pal.border))
                    .corner_radius(CornerRadius::same(14))
                    .inner_margin(Margin::same(18))
                    .show(ui, |ui| {
                        ui.vertical(|ui| {
                            ui.set_width(w - 36.0);
                            ui.set_min_height(least);
                            ui.spacing_mut().item_spacing.y = 6.0;
                            add(ui, w - 36.0);
                        });
                    })
                    .response
                    .rect
                    .height()
            };
            if beside {
                // The second tile is as tall as the first was a moment ago, so the two stand level.
                let id = egui::Id::unique("signin-tile-height");
                let level = ui.memory(|m| m.data.get_temp::<f32>(id)).unwrap_or(0.0);
                let w = (inner - 16.0) / 2.0;
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 16.0;
                    let h = tile(ui, w, 0.0, &mut |ui, w| self.sign_in_with_a_password(ui, directory, w));
                    tile(ui, w, (level - 36.0).max(0.0), &mut |ui, w| self.sign_in_at_the_provider(ui, w, (level - 36.0).max(0.0)));
                    if (h - level).abs() > 0.5 {
                        ui.memory_mut(|m| m.data.insert_temp(id, h));
                        ui.ctx().request_repaint();
                    }
                });
            } else {
                tile(ui, inner, 0.0, &mut |ui, w| self.sign_in_with_a_password(ui, directory, w));
                ui.add_space(8.0);
                tile(ui, inner, 0.0, &mut |ui, w| self.sign_in_at_the_provider(ui, w, 0.0));
            }
        });
    }

    /// The small button at the top right of the window that shows the other way in (`provider`: the provider is shown).
    fn other_way_in(&mut self, ui: &mut Ui, area: Rect, provider: bool) {
        let pal = self.pal;
        let (label, icon) = if provider { (t("Sign in with a password"), Icon::Lock) } else { (t("Sign in with SSO"), Icon::Key) };
        let w = text_width(ui.painter(), label, font(13.0)) + 42.0;
        let r = Rect::from_min_size(Pos2::new(area.max.x - 16.0 - w, area.min.y + 16.0), egui::vec2(w, 32.0));
        let resp = ui.interact(r, egui::Id::unique("signin-other"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        ui.painter().rect(r, CornerRadius::same(9), if resp.hovered() { pal.hover } else { pal.card }, Stroke::new(1.0, if resp.hovered() { pal.accent } else { pal.border }), StrokeKind::Inside);
        icons::draw(ui.painter(), Rect::from_center_size(Pos2::new(r.min.x + 19.0, r.center().y), egui::vec2(14.0, 14.0)), icon, pal.subtle);
        ui.painter().text(Pos2::new(r.min.x + 32.0, r.center().y), Align2::LEFT_CENTER, label, font(13.0), pal.text);
        if resp.clicked() && !self.sign_in.waiting {
            self.sign_in.other = !self.sign_in.other;
            self.sign_in.error = None;
            // (The name takes the cursor when its field comes.)
            ui.memory_mut(|m| m.data.remove::<bool>(egui::Id::unique("signin-shown")));
        }
    }

    /// The provider as the one way in shown: one line, what went wrong there, and the button.
    fn sign_in_at_the_provider_alone(&mut self, ui: &mut Ui, width: f32) {
        let pal = self.pal;
        ui.vertical_centered(|ui| {
            ui.add(egui::Label::new(RichText::new(t("You sign in at your organisation and come back here.")).font(font(13.0)).color(pal.subtle)).wrap());
            if let Some(e) = &self.sign_in.error {
                ui.add_space(4.0);
                note(ui, e, true, &pal);
            }
        });
        ui.add_space(12.0);
        if self.sign_in.waiting {
            ui.vertical_centered(|ui| ui.spinner());
        } else if primary_button(ui, t("Sign in with SSO"), Some(Icon::Key), Some(width)).clicked() {
            self.provider_sign_in();
        }
    }

    /// The heading of one way in: what it is, then one line about it.
    fn way_in_heading(ui: &mut Ui, icon: Icon, title: &str, about: &str, pal: &theme::Pal) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let (r, _) = ui.allocate_exact_size(egui::vec2(18.0, 22.0), Sense::hover());
            icons::draw(ui.painter(), Rect::from_center_size(r.center(), egui::vec2(18.0, 18.0)), icon, pal.accent);
            ui.label(RichText::new(title).font(display(15.5)).color(pal.text));
        });
        ui.add(egui::Label::new(RichText::new(about).font(font(12.5)).color(pal.subtle)).wrap());
        ui.add_space(6.0);
    }

    /// Name and password: a Fileflop password, and the directory's when that way in is on.
    fn sign_in_with_a_password(&mut self, ui: &mut Ui, directory: bool, width: f32) {
        let pal = self.pal;
        if directory {
            Self::way_in_heading(ui, Icon::People, t("Sign in with LDAP/AD"), t("Your directory name and password. A Fileflop name and password work here too."), &pal);
        } else {
            Self::way_in_heading(ui, Icon::Lock, t("Sign in with a password"), t("Your Fileflop name and password."), &pal);
        }
        let first = ui.memory(|m| m.data.get_temp::<bool>(egui::Id::unique("signin-shown")).is_none());
        let r = field(ui, t("Name"), &mut self.sign_in.name, false, "", &pal);
        if first {
            ui.memory_mut(|m| m.data.insert_temp(egui::Id::unique("signin-shown"), true));
            r.request_focus();
        }
        ui.add_space(2.0);
        let p = field(ui, t("Password"), &mut self.sign_in.password, true, "", &pal);
        let go = (r.lost_focus() || p.lost_focus()) && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if let Some(e) = &self.sign_in.error {
            ui.add_space(2.0);
            note(ui, e, true, &pal);
        }
        ui.add_space(8.0);
        if self.sign_in.waiting {
            ui.vertical_centered(|ui| ui.spinner());
        } else if primary_button(ui, t("Sign in"), None, Some(width)).clicked() || go {
            self.try_sign_in();
        }
    }

    /// The organisation's own sign-in (OpenID Connect): one button, at the foot of its tile.
    fn sign_in_at_the_provider(&mut self, ui: &mut Ui, width: f32, least: f32) {
        let pal = self.pal;
        let from = ui.cursor().min.y;
        Self::way_in_heading(ui, Icon::Key, t("Single sign-on (SSO)"), t("Sign in with your organisation. You go to its sign-in page and come back here signed in."), &pal);
        let used = ui.cursor().min.y - from;
        ui.add_space((least - used - 38.0).max(4.0));
        let (r, resp) = ui.allocate_exact_size(egui::vec2(width, 38.0), Sense::click());
        ui.painter().rect(r, CornerRadius::same(10), if resp.hovered() { pal.hover } else { pal.card }, Stroke::new(1.0, if resp.hovered() { pal.accent } else { pal.border }), StrokeKind::Inside);
        let label = t("SSO login");
        let tw = text_width(ui.painter(), label, font(14.5));
        let start = r.center().x - (tw + 24.0) / 2.0;
        icons::draw(ui.painter(), Rect::from_center_size(Pos2::new(start + 8.0, r.center().y), egui::vec2(16.0, 16.0)), Icon::Open, pal.text);
        ui.painter().text(Pos2::new(start + 24.0, r.center().y), Align2::LEFT_CENTER, label, font(14.5), pal.text);
        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() && !self.sign_in.waiting {
            self.provider_sign_in();
        }
    }


    // ───────────────────────── looking into an FTP, S3 or SMB mount ─────────────────────────

    pub fn remote_page(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let Some(r) = &self.remote else { return };
        let (entries, loading, error, selected, writable, at_top) = (r.entries.clone(), r.loading, r.error.clone(), r.selected.clone(), r.mount.writable, r.path.is_empty());
        let chosen = selected.as_ref().and_then(|n| entries.iter().find(|e| &e.name == n)).cloned();
        // (What it is called: an FTP server, a bucket, a share; each sentence is written for each.)
        let kind = r.mount.kind;

        ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), 40.0), Layout::left_to_right(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            match &chosen {
                None => {
                    ui.add_space(4.0);
                    let line = if loading {
                        pick(kind, t("Asking the bucket…"), t("Asking the share…"), t("Asking the server…")).to_string()
                    } else if error.is_some() {
                        String::new()
                    } else {
                        let folders = entries.iter().filter(|e| e.is_dir).count();
                        let holes: [(&str, &dyn std::fmt::Display); 2] = [("folders", &tn(folders, "1 folder", "{n} folders")), ("files", &tn(entries.len() - folders, "1 file", "{n} files"))];
                        let line = pick(kind, tf("{folders}, {files} in the bucket", &holes), tf("{folders}, {files} in the share", &holes), tf("{folders}, {files} on the server", &holes));
                        if self.busy > 0 { format!("{line}  ·  {}", t("Working…")) } else { line }
                    };
                    ui.label(RichText::new(line).font(font(13.0)).color(pal.subtle));
                }
                Some(e) => {
                    if icon_button(ui, Icon::Close, t("Clear the selection"), &pal, false, true).clicked() {
                        if let Some(r) = &mut self.remote {
                            r.selected = None;
                        }
                    }
                    ui.label(RichText::new(&e.name).font(font(13.5)).color(pal.text));
                    ui.add_space(10.0);
                    if !e.is_dir {
                        if icon_button(ui, Icon::Eye, t("Open in a new tab"), &pal, false, true).clicked() {
                            self.remote_look(&e.name);
                        }
                        if icon_button(ui, Icon::Download, t("Download"), &pal, false, true).clicked() {
                            self.remote_fetch(&e.name, false);
                        }
                        // (Not for someone without My files: there is nowhere to copy it to.)
                        let home = self.roots.iter().any(|r| r.kind == fileflop_shared::api::RootKind::Home);
                        if home && icon_button(ui, Icon::Home, t("Copy to My files (to work on it there)"), &pal, false, true).clicked() {
                            self.remote_fetch(&e.name, true);
                        }
                    }
                    if writable {
                        if icon_button(ui, Icon::Pencil, t("Rename…"), &pal, false, true).clicked() {
                            self.dialog = Some(Dialog::RemoteRename { from: e.name.clone(), name: e.name.clone() });
                        }
                        if icon_button(ui, Icon::Trash, pick(kind, t("Remove from the bucket…"), t("Remove from the share…"), t("Remove from the server…")), &pal, false, true).clicked() {
                            self.dialog = Some(Dialog::RemoteDelete { name: e.name.clone(), is_dir: e.is_dir });
                        }
                    }
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                if soft_button(ui, t("Ask again"), Some(Icon::Restore), &pal, false).clicked() {
                    self.remote_list();
                }
                if writable && soft_button(ui, t("New folder"), Some(Icon::FolderPlus), &pal, false).clicked() {
                    self.dialog = Some(Dialog::RemoteNewFolder { name: t("New folder").into() });
                }
                if !at_top && soft_button(ui, t("Up"), Some(Icon::Up), &pal, false).clicked() {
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
                ui.label(RichText::new(pick(kind, t("The bucket couldn't be asked"), t("The share couldn't be asked"), t("The server couldn't be asked"))).font(font(17.0)).color(pal.text));
                ui.add(egui::Label::new(RichText::new(e).font(font(13.5)).color(pal.subtle)).wrap());
            });
            return;
        }
        if entries.is_empty() && !loading {
            ui.add_space(40.0);
            ui.vertical_centered(|ui| {
                ui.label(RichText::new(pick(kind, t("This folder in the bucket is empty"), t("This folder in the share is empty"), t("This folder on the server is empty"))).font(font(16.0)).color(pal.text));
                if writable {
                    ui.label(RichText::new(t("Drop files onto the page to send them there.")).font(font(13.0)).color(pal.subtle));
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

/// One of three whole sentences, by what a mount is: a bucket (S3), a share (SMB), or a server (FTP and the
/// rest). Each language says "the bucket" its own way, so the sentence is written three times, not glued.
pub fn pick<T>(kind: MountKind, bucket: T, share: T, server: T) -> T {
    match kind {
        MountKind::S3 => bucket,
        MountKind::Smb => share,
        _ => server,
    }
}
