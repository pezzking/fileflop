//! The control panel's two pages of shared sections and of mounts. A member sees the mounts page in
//! Settings, for FTP mounts of their own.

use crate::app::{Dialog, FileflopApp};
use crate::icons::{self, Icon};
use crate::theme::{font, mono};
use crate::widgets::*;
use eframe::egui::{self, Align, Layout, Rect, RichText, Sense, Ui};
use fileflop_shared::api::{AdminOp, MountKind, NewMount};

pub const PAGE: super::Page = super::Page { id: "sections", title: "Shared sections", line: "Folders everyone, or the groups you choose, see in the side list.", icon: Icon::Folder, draw: FileflopApp::shared_sections };
pub const MOUNTS: super::Page = super::Page { id: "mounts", title: "Mounts", line: "Files brought in from elsewhere: another folder of the server, a network folder, an FTP server.", icon: Icon::Server, draw: FileflopApp::mounts };

impl FileflopApp {
    /// The page of shared sections: folders an admin puts in everyone's (or some groups') side list.
    pub fn shared_sections(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let admin = self.is_admin();

        card(ui, &pal, |ui| {
            ui.set_min_width(ui.available_width());
            let env = self.admin.env.clone();
            if admin && self.admin.sections.iter().any(|s| env.is_place(&s.id)) {
                env_line(ui, "Shared sections", &pal);
            }
            ui.add_space(4.0);
            if self.admin.sections.is_empty() {
                small(ui, "There are none yet.", &pal);
            }
            for s in self.admin.sections.clone() {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let (r, _) = ui.allocate_exact_size(egui::vec2(24.0, 30.0), Sense::hover());
                    icons::draw(ui.painter(), Rect::from_center_size(r.center(), egui::vec2(17.0, 17.0)), Icon::People, pal.accent);
                    ui.label(RichText::new(&s.name).font(font(14.0)).color(pal.text));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if admin && env.is_place(&s.id) {
                            lock_mark(ui, "Set by the environment: FILEFLOP_SECTION_…", &pal);
                        } else if admin && icon_button(ui, Icon::Trash, "Stop sharing this folder (its files stay)", &pal, false, true).clicked() {
                            self.dialog = Some(Dialog::RemovePlace { id: s.id.clone(), name: s.name.clone(), section: true });
                        }
                    });
                });
                if !s.folder.is_empty() {
                    ui.horizontal(|ui| {
                        ui.add_space(30.0);
                        ui.add(egui::Label::new(RichText::new(&s.folder).font(mono(11.0)).color(pal.faint)).truncate());
                    });
                }
                if admin {
                    self.section_access(ui, &s.id, s.everyone, s.writable, &s.groups, false);
                } else {
                    ui.horizontal(|ui| {
                        ui.add_space(30.0);
                        tag(ui, if s.writable { "you may change" } else { "you look only" }, &pal);
                    });
                }
                ui.add_space(4.0);
            }
            if admin {
                ui.add_space(6.0);
                ui.label(RichText::new("Add a shared section").font(font(13.5)).color(pal.text));
                field(ui, "", &mut self.forms.section_name, false, "Its name, for example Team", &pal);
                ui.label(RichText::new("Where its files are kept").font(font(12.5)).color(pal.subtle));
                if let Some(pick) = segmented(ui, &[("own", "In Fileflop's storage"), ("pick", "In a folder you choose")], if self.forms.section_pick { "pick" } else { "own" }, &pal) {
                    self.forms.section_pick = pick == "pick";
                    self.forms.place_error = None;
                }
                if self.forms.section_pick {
                    ui.horizontal(|ui| {
                        if soft_button(ui, "Choose its folder…", Some(Icon::Folder), &pal, false).clicked() {
                            self.open_folder_chooser(true);
                        }
                        folder_line(ui, &self.forms.section_folder, &pal);
                    });
                    small(ui, "A folder of the server, for example another volume given to the container.", &pal);
                } else {
                    small(ui, "Fileflop makes a folder with this name in its own storage (the data volume). Nothing else to set up.", &pal);
                }
                ui.label(RichText::new("Who sees it").font(font(12.5)).color(pal.subtle));
                let all = self.admin.groups.clone();
                Self::access_editor(ui, &pal, &all, &mut self.forms.groups.new_section_groups_only, &mut self.forms.groups.new_section_groups);
                if !self.forms.groups.new_section_groups_only {
                    ui.checkbox(&mut self.forms.section_writable, "Members may change what's in it (admins always may)");
                }
                if let Some(e) = &self.forms.place_error {
                    note(ui, e, true, &pal);
                }
                ui.add_space(4.0);
                if soft_button(ui, "Add shared section", Some(Icon::Plus), &pal, false).clicked() {
                    let name = self.forms.section_name.trim().to_string();
                    // (No folder sent: the server makes one in its own storage.)
                    let folder = if self.forms.section_pick { self.forms.section_folder.clone() } else { Some(String::new()) };
                    match (&folder, name.is_empty()) {
                        (_, true) => self.forms.place_error = Some("Give the shared section a name.".into()),
                        (None, _) => self.forms.place_error = Some("Choose the shared section's folder, or keep it in Fileflop's storage.".into()),
                        (Some(f), _) => {
                            let g = &self.forms.groups;
                            let op = AdminOp::AddSection { name, folder: f.clone(), writable: self.forms.section_writable, everyone: !g.new_section_groups_only, groups: if g.new_section_groups_only { g.new_section_groups.clone() } else { Vec::new() } };
                            self.admin_op(op, |app, r| match r {
                                Ok(()) => {
                                    app.forms.section_name.clear();
                                    app.forms.section_folder = None;
                                    app.forms.section_pick = false;
                                    app.forms.place_error = None;
                                    app.forms.groups.new_section_groups_only = false;
                                    app.forms.groups.new_section_groups.clear();
                                }
                                Err(e) => app.forms.place_error = Some(e),
                            });
                        }
                    }
                }
            }
        });
    }

    /// The page of mounts: files brought in from elsewhere. A member sees it in their settings, for FTP
    /// mounts of their own.
    pub fn mounts(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let admin = self.is_admin();
        let me = self.user.as_ref().map(|u| u.id.clone()).unwrap_or_default();
        let my_name = self.user.as_ref().map(|u| u.shown_name().to_string()).unwrap_or_default();

        card(ui, &pal, |ui| {
            ui.set_min_width(ui.available_width());
            // (In the control panel the page's own heading says this; a member sees it in their settings.)
            if !admin {
                caption(ui, "Mounts", &pal);
                small(ui, "A mount brings the files of an FTP server into your side list.", &pal);
            }
            let env = self.admin.env.clone();
            if admin && self.admin.mounts.iter().any(|m| env.is_place(&m.id)) {
                env_line(ui, "Mounts", &pal);
            }
            ui.add_space(4.0);
            let mounts = self.admin.mounts.clone();
            if mounts.is_empty() {
                small(ui, "There are none yet.", &pal);
            }
            for m in mounts {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let (r, _) = ui.allocate_exact_size(egui::vec2(24.0, 30.0), Sense::hover());
                    icons::draw(ui.painter(), Rect::from_center_size(r.center(), egui::vec2(17.0, 17.0)), Icon::Server, pal.accent);
                    ui.label(RichText::new(&m.name).font(font(14.0)).color(pal.text));
                    tag(ui, match m.kind {
                        MountKind::Folder => "folder",
                        MountKind::Nfs => "network folder",
                        MountKind::Ftp => "FTP",
                    }, &pal);
                    // (An admin sees who has a mount for everyone or groups on the line below.)
                    let shared = m.everyone || m.for_groups;
                    if !(admin && shared) {
                        if !m.writable {
                            tag(ui, "look only", &pal);
                        }
                        let whose = if m.everyone { "everyone".to_string() } else if m.for_groups { "your groups".to_string() } else if m.owner.is_empty() || m.owner == my_name { "only you".to_string() } else { format!("only {}", m.owner) };
                        tag(ui, &whose, &pal);
                    }
                    if m.managed {
                        tag(ui, if m.connected { "connected" } else { "not connected" }, &pal);
                    }
                    let mine = !m.everyone && !m.for_groups && (m.owner.is_empty() || m.owner == my_name);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        if admin && env.is_place(&m.id) {
                            lock_mark(ui, "Set by the environment: FILEFLOP_MOUNT_…", &pal);
                        } else if (admin || mine) && icon_button(ui, Icon::Trash, "Take this mount away (its files stay where they are)", &pal, false, true).clicked() {
                            self.dialog = Some(Dialog::RemovePlace { id: m.id.clone(), name: m.name.clone(), section: false });
                        }
                        if m.managed && m.connected && (admin || mine) && soft_button(ui, "Disconnect", None, &pal, false).clicked() {
                            let name = m.name.clone();
                            self.admin_op(AdminOp::Disconnect { id: m.id.clone() }, move |app, r| match r {
                                Ok(()) => app.toast(format!("\"{name}\" is disconnected")),
                                Err(e) => app.oops(e),
                            });
                        }
                    });
                });
                ui.horizontal(|ui| {
                    ui.add_space(30.0);
                    ui.add(egui::Label::new(RichText::new(&m.place).font(mono(11.0)).color(pal.faint)).truncate());
                });
                if admin && (m.everyone || m.for_groups) {
                    self.section_access(ui, &m.id, m.everyone, m.writable, &m.groups, true);
                }
                ui.add_space(4.0);
            }
            let _ = &me;

            ui.add_space(6.0);
            ui.label(RichText::new("Add a mount").font(font(13.5)).color(pal.text));
            if !admin {
                self.forms.mount_kind = MountKind::Ftp;
            } else {
                let kind = match self.forms.mount_kind {
                    MountKind::Folder => "folder",
                    MountKind::Nfs => "nfs",
                    MountKind::Ftp => "ftp",
                };
                if let Some(pick) = segmented(ui, &[("folder", "Folder of the server"), ("nfs", "Network folder (NFS)"), ("ftp", "FTP server")], kind, &pal) {
                    self.forms.mount_kind = match pick.as_str() {
                        "nfs" => MountKind::Nfs,
                        "folder" => MountKind::Folder,
                        _ => MountKind::Ftp,
                    };
                    self.forms.place_error = None;
                }
            }
            ui.add_space(4.0);
            field(ui, "", &mut self.forms.mount_name, false, "Its name, for example Archive", &pal);
            match self.forms.mount_kind {
                MountKind::Folder => {
                    ui.horizontal(|ui| {
                        if soft_button(ui, "Choose the folder…", Some(Icon::Folder), &pal, false).clicked() {
                            self.open_folder_chooser(false);
                        }
                        folder_line(ui, &self.forms.mount_folder, &pal);
                    });
                    small(ui, "Any folder the server can open, for example a volume given to the container.", &pal);
                }
                MountKind::Nfs => {
                    field(ui, "The network folder, as server:/folder", &mut self.forms.nfs_source, false, "nas.example.org:/volume1/files", &pal);
                    small(ui, "Fileflop asks the system to connect it when it is opened. In a container that is usually not allowed: then connect it as a volume of the container and choose that folder here instead:", &pal);
                    ui.horizontal(|ui| {
                        if soft_button(ui, "Already connected at…", Some(Icon::Folder), &pal, false).clicked() {
                            self.open_folder_chooser(false);
                        }
                        folder_line(ui, &self.forms.mount_folder, &pal);
                    });
                }
                MountKind::Ftp => {
                    ui.columns(2, |cols| {
                        field(&mut cols[0], "Server", &mut self.forms.ftp_host, false, "files.example.org", &pal);
                        field(&mut cols[1], "Port", &mut self.forms.ftp_port, false, "21", &pal);
                    });
                    ui.columns(2, |cols| {
                        field(&mut cols[0], "Name on the server (empty: anonymous)", &mut self.forms.ftp_user, false, "", &pal);
                        field(&mut cols[1], "Password", &mut self.forms.ftp_password, true, "", &pal);
                    });
                    field(ui, "Start in this folder on the server (optional)", &mut self.forms.ftp_dir, false, "/office", &pal);
                    small(ui, "Plain FTP sends the name and password unprotected. Use it only on a network you trust.", &pal);
                }
            }
            if admin {
                ui.label(RichText::new("Who sees it").font(font(12.5)).color(pal.subtle));
                if let Some(pick) = segmented(ui, &[("everyone", "Everyone"), ("groups", "Chosen groups"), ("me", "Only you")], self.forms.mount_who, &pal) {
                    self.forms.mount_who = match pick.as_str() {
                        "groups" => "groups",
                        "me" => "me",
                        _ => "everyone",
                    };
                }
                if self.forms.mount_who == "groups" {
                    let all = self.admin.groups.clone();
                    Self::group_rows(ui, &pal, &all, &mut self.forms.groups.new_mount_groups);
                }
            }
            if !admin || self.forms.mount_who != "groups" {
                ui.checkbox(&mut self.forms.mount_writable, "People may change what's in it");
            }
            if let Some(e) = &self.forms.place_error {
                note(ui, e, true, &pal);
            }
            ui.add_space(4.0);
            if soft_button(ui, "Add mount", Some(Icon::Plus), &pal, false).clicked() {
                let f = &self.forms;
                let n = NewMount {
                    name: f.mount_name.clone(),
                    kind: f.mount_kind,
                    folder: f.mount_folder.clone().unwrap_or_default(),
                    nfs_source: f.nfs_source.clone(),
                    ftp_host: f.ftp_host.clone(),
                    ftp_port: f.ftp_port.clone(),
                    ftp_user: f.ftp_user.clone(),
                    ftp_password: f.ftp_password.clone(),
                    ftp_dir: f.ftp_dir.clone(),
                    // (For groups, each group says; the mount itself stays look only, should it be for everyone later.)
                    writable: f.mount_writable && !(admin && f.mount_who == "groups"),
                    everyone: admin && f.mount_who == "everyone",
                    for_groups: admin && f.mount_who == "groups",
                    groups: if admin && f.mount_who == "groups" { f.groups.new_mount_groups.clone() } else { Vec::new() },
                };
                if n.kind == MountKind::Folder && n.folder.is_empty() {
                    self.forms.place_error = Some("Choose the folder.".into());
                } else {
                    self.admin_op(AdminOp::AddMount(n), |app, r| match r {
                        Ok(()) => {
                            let f = &mut app.forms;
                            f.mount_name.clear();
                            f.mount_folder = None;
                            f.nfs_source.clear();
                            f.ftp_host.clear();
                            f.ftp_user.clear();
                            f.ftp_password.clear();
                            f.ftp_dir.clear();
                            f.place_error = None;
                            f.mount_who = "everyone";
                            f.groups.new_mount_groups.clear();
                        }
                        Err(e) => app.forms.place_error = Some(e),
                    });
                }
            }
        });
    }

    fn open_folder_chooser(&mut self, section: bool) {
        // (Empty: the server starts at the folder volumes are given at, and stays under it.)
        let start = String::new();
        self.dialog = Some(Dialog::PickFolder { section, list: None, error: None });
        self.pick_folder_at(start);
    }

    /// Takes a shared section or a mount out of Fileflop. Files are never deleted by this.
    pub fn remove_place(&mut self, id: &str, section: bool) {
        self.admin_op(AdminOp::RemovePlace { id: id.to_string(), section }, |app, r| {
            if let Err(e) = r {
                app.oops(e);
            }
        });
    }
}
