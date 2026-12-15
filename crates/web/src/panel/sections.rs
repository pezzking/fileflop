//! The control panel's two pages of shared sections and of external storage (mounts). A member sees the
//! external storage page in My settings: what they were given, and their own FTP, S3 or SMB connections
//! (added only while an admin allows it: `AdminView::members_add_storage`).

use crate::app::{Dialog, FileflopApp};
use crate::icons::{self, Icon};
use crate::theme::{font, Pal};
use crate::widgets::*;
use eframe::egui::{self, Align, Layout, Rect, RichText, Sense, Ui};
use fileflop_shared::api::{AdminOp, MountKind, NewMount, S3Form};

pub const PAGE: super::Page = super::Page {
    id: "sections", title: "Shared sections", line: "Folders in the sidebar of everyone, or of chosen groups.", icon: Icon::Folder, draw: FileflopApp::shared_sections,
    kind: super::Kind::List,
    words: &[("", &["New shared section", "Access…", "Existing server folder", "Allow editing", "Chosen groups"])],
    env: &[("", super::finding::SECTION_ENV)],
    tag: None,
    unsaved: None,
};
pub const MOUNTS: super::Page = super::Page {
    id: "mounts", title: "External storage", line: "Storage from elsewhere in the sidebar: a mounted folder, NFS, FTP, S3 or SMB.", icon: Icon::Server, draw: FileflopApp::mounts,
    kind: super::Kind::List,
    words: &[("", &["New external storage", "Mounted folder", "NFS share", "FTP server", "S3 bucket", "SMB share", "Disconnect", "Encrypt what Fileflop puts there"])],
    env: &[("", super::finding::MOUNT_ENV)],
    tag: None,
    unsaved: None,
};

/// What a row of a section or a mount shows: its name, tags, and which buttons it has.
struct Row<'a> {
    name: &'a str,
    tags: Vec<&'a str>,
    /// Set by the environment: the variable's name, shown on hover of "from environment" instead of buttons.
    env: Option<&'a str>,
    access: bool,
    /// The pencil: another name.
    rename: bool,
    /// The bin, with this on hover.
    remove: Option<&'a str>,
    disconnect: bool,
    /// Who sees it, and where it is: one muted line under the name.
    below: String,
}

/// What was pressed on a row.
#[derive(Default)]
struct Pressed {
    access: bool,
    rename: bool,
    remove: bool,
    disconnect: bool,
}

/// One row: the folder sign, the name and its tags, the buttons at the right; the muted line under it.
fn place_row(ui: &mut Ui, pal: &Pal, row: &Row) -> Pressed {
    let mut out = Pressed::default();
    ui.horizontal(|ui| {
        ui.set_min_height(32.0);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            match row.env {
                Some(tip) => env_tag(ui, tip, pal),
                None => {
                    if let Some(tip) = row.remove {
                        out.remove = icon_button(ui, Icon::Trash, tip, pal, false, true).clicked();
                    }
                    if row.rename {
                        out.rename = icon_button(ui, Icon::Pencil, "Rename", pal, false, true).clicked();
                    }
                    if row.access {
                        out.access = soft_button(ui, "Access…", None, pal, false).clicked();
                    }
                    if row.disconnect {
                        out.disconnect = soft_button(ui, "Disconnect", None, pal, false).clicked();
                    }
                }
            }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let (r, _) = ui.allocate_exact_size(egui::vec2(24.0, 30.0), Sense::hover());
                icons::draw(ui.painter(), Rect::from_center_size(r.center(), egui::vec2(17.0, 17.0)), Icon::Folder, pal.accent);
                let tags: f32 = row.tags.iter().map(|t| text_width(ui.painter(), t, font(11.5)) + 22.0).sum();
                let room = (ui.available_width() - tags).max(40.0);
                ui.scope(|ui| {
                    ui.set_max_width(room);
                    ui.add(egui::Label::new(RichText::new(row.name).font(font(14.0)).color(pal.text)).truncate());
                });
                for t in &row.tags {
                    tag(ui, t, pal);
                }
            });
        });
    });
    if !row.below.is_empty() {
        ui.add_space(-6.0);
        ui.horizontal(|ui| {
            ui.add_space(30.0);
            ui.add(egui::Label::new(RichText::new(&row.below).font(font(12.5)).color(pal.subtle)).truncate());
        });
    }
    out
}

/// "2 of these shared sections come from the environment.", or all of them.
fn places_from_env(from_env: usize, all: usize, one: &str, many: &str) -> String {
    match (from_env, all) {
        (n, a) if n == a && a > 1 => format!("All of these {many} come from the environment."),
        (1, 1) => format!("This {one} comes from the environment."),
        (1, _) => format!("1 of these {many} comes from the environment."),
        (n, _) => format!("{n} of these {many} come from the environment."),
    }
}

/// A folder in Fileflop's own storage (`<data>/sections/…`), not one chosen on the server. (A leading
/// "/private" is left out on both sides: macOS shows the same temporary folder both ways.)
fn in_own_storage(folder: &str, data: &str) -> bool {
    if data.is_empty() || folder.is_empty() {
        return false;
    }
    let plain = |s: &str| s.strip_prefix("/private").unwrap_or(s).trim_end_matches('/').to_string();
    plain(folder).starts_with(&format!("{}/sections/", plain(data)))
}

/// "who · path", or only who when there is no path to show.
fn below(who: &str, path: &str) -> String {
    if path.is_empty() {
        who.to_string()
    } else {
        format!("{who}  ·  {path}")
    }
}

impl FileflopApp {
    /// The page of shared sections: folders an admin puts in everyone's (or some groups') sidebar.
    pub fn shared_sections(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let admin = self.is_admin();
        let adding = admin && self.forms.adding == Some("sections");
        if adding {
            super::one_card(ui, |ui| self.add_section_card(ui));
            ui.add_space(10.0);
        }
        card(ui, &pal, |ui| {
            ui.set_min_width(ui.available_width());
            let n = self.admin.sections.len();
            let words = if n == 1 { "1 shared section".to_string() } else { format!("{n} shared sections") };
            if list_head(ui, &words, (admin && !adding).then_some("New shared section"), &pal) {
                self.forms.adding = Some("sections");
                self.forms.place_error = None;
            }
            let env = self.admin.env.clone();
            let from_env = self.admin.sections.iter().filter(|s| env.is_place(&s.id)).count();
            if admin && from_env > 0 {
                env_band(ui, &places_from_env(from_env, n, "shared section", "shared sections"), from_env == 1, &pal);
            }
            ui.add_space(4.0);
            if self.admin.sections.is_empty() {
                empty_state(ui, Icon::Folder, "No shared sections yet", "A shared section is a folder in everyone's sidebar, or only in that of chosen groups.", None, &pal);
            }
            let data = self.admin.data_dir.clone();
            for s in self.admin.sections.clone() {
                let own = in_own_storage(&s.folder, &data);
                let who = if admin { crate::panel::groups::access_words(s.everyone, s.writable, &s.groups, &self.admin.groups, false) } else if s.writable { "you can edit".to_string() } else { "you can view".to_string() };
                let row = Row {
                    name: &s.name,
                    tags: {
                        let mut tags = vec![if own { "Fileflop storage" } else { "Server folder" }];
                        if s.encrypt {
                            tags.push("encrypted");
                        } else if s.opens_encrypted {
                            tags.push("was encrypted");
                        }
                        tags
                    },
                    env: (admin && env.is_place(&s.id)).then_some("Set by the environment: FILEFLOP_SECTION_…"),
                    access: admin && !self.access_open(&s.id),
                    rename: admin && !self.renaming(&s.id),
                    remove: admin.then_some("Remove (files are kept)"),
                    disconnect: false,
                    below: below(&who, if own { "" } else { &s.folder }),
                };
                let pressed = place_row(ui, &pal, &row);
                if pressed.access {
                    self.open_access(&s.id, s.everyone, &s.groups);
                }
                if pressed.rename {
                    self.forms.renaming = Some((s.id.clone(), s.name.clone(), None, true));
                }
                self.rename_place(ui, &s.id, true);
                if pressed.remove {
                    self.dialog = Some(Dialog::RemovePlace { id: s.id.clone(), name: s.name.clone(), section: true });
                }
                if admin {
                    self.section_access(ui, &s.id, false);
                }
                ui.add_space(6.0);
            }
        });
    }

    /// The form to add a shared section, open after "New shared section".
    fn add_section_card(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        card(ui, &pal, |ui| {
            ui.set_min_width(ui.available_width());
            caption(ui, "New shared section", &pal);
            ui.add_space(4.0);
            field(ui, "Name", &mut self.forms.section_name, false, "Team", &pal);
            ui.add_space(4.0);
            ui.label(RichText::new("Storage").font(font(12.5)).color(pal.subtle));
            if let Some(pick) = segmented(ui, &[("own", "Fileflop storage"), ("pick", "Existing server folder")], if self.forms.section_pick { "pick" } else { "own" }, &pal) {
                self.forms.section_pick = pick == "pick";
                self.forms.place_error = None;
            }
            if self.forms.section_pick {
                ui.horizontal_wrapped(|ui| {
                    if soft_button(ui, "Choose folder…", Some(Icon::Folder), &pal, false).clicked() {
                        self.open_folder_chooser(true);
                    }
                    folder_line(ui, &self.forms.section_folder, &pal);
                });
                small(ui, "A folder the server can open, such as a volume mounted into the container.", &pal);
            } else {
                small(ui, "Fileflop creates a folder with this name in its data volume. Nothing else to set up.", &pal);
            }
            ui.add_space(4.0);
            ui.label(RichText::new("Access").font(font(12.5)).color(pal.subtle));
            let all = self.admin.groups.clone();
            Self::access_editor(ui, &pal, &all, &mut self.forms.groups.new_section_groups_only, &mut self.forms.groups.new_section_groups);
            if self.forms.groups.new_section_groups_only {
                small(ui, "Set view or edit per group above.", &pal);
            } else {
                ui.checkbox(&mut self.forms.section_writable, "Allow editing (admins always can)");
            }
            if let Some(e) = &self.forms.place_error {
                note(ui, e, true, &pal);
            }
            ui.add_space(6.0);
            let (ok, cancel) = form_buttons(ui, "Create shared section", &pal);
            if cancel {
                self.forms.adding = None;
                self.forms.place_error = None;
            }
            if ok {
                let name = self.forms.section_name.trim().to_string();
                // (No folder sent: the server makes one in its own storage.)
                let folder = if self.forms.section_pick { self.forms.section_folder.clone() } else { Some(String::new()) };
                match (&folder, name.is_empty()) {
                    (_, true) => self.forms.place_error = Some("Enter a name.".into()),
                    (None, _) => self.forms.place_error = Some("Choose a folder, or use Fileflop storage.".into()),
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
                                app.forms.adding = None;
                            }
                            Err(e) => app.forms.place_error = Some(e),
                        });
                    }
                }
            }
        });
    }

    /// The page of external storage: files brought in from elsewhere. A member sees it in My settings, for
    /// connections of their own; they add one only while an admin allows it.
    pub fn mounts(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let admin = self.is_admin();
        let may_add = self.may_add_storage();
        let my_name = self.user.as_ref().map(|u| u.shown_name().to_string()).unwrap_or_default();
        if !may_add && self.forms.adding == Some("mounts") {
            self.forms.adding = None;
        }
        let adding = self.forms.adding == Some("mounts");
        if adding {
            super::one_card(ui, |ui| self.add_mount_card(ui));
            ui.add_space(10.0);
        }
        card(ui, &pal, |ui| {
            ui.set_min_width(ui.available_width());
            // (In the control panel the page's own heading says this; a member sees it in My settings.)
            let mounts = self.admin.mounts.clone();
            if !admin {
                caption(ui, "External storage", &pal);
                if may_add {
                    small(ui, "Connect an FTP server, an S3 bucket or an SMB share to your sidebar.", &pal);
                } else if mounts.iter().any(|m| !m.everyone && !m.for_groups && m.owner == my_name) {
                    small(ui, "Only admins add external storage here. What you added before still works, and you can remove it.", &pal);
                } else {
                    small(ui, "Only admins add external storage here. Ask one if you need a server connected.", &pal);
                }
            }
            let n = mounts.len();
            let words = if n == 1 { "1 connection".to_string() } else { format!("{n} connections") };
            if list_head(ui, &words, (!adding && may_add).then_some("New external storage"), &pal) {
                self.forms.adding = Some("mounts");
                self.forms.place_error = None;
            }
            let env = self.admin.env.clone();
            let from_env = mounts.iter().filter(|m| env.is_place(&m.id)).count();
            if admin && from_env > 0 {
                env_band(ui, &places_from_env(from_env, n, "connection", "connections"), from_env == 1, &pal);
            }
            ui.add_space(4.0);
            if mounts.is_empty() {
                empty_state(ui, Icon::Server, "No external storage yet", "Connect a folder of the server, an NFS share, an FTP server, an S3 bucket or an SMB share.", None, &pal);
            }
            for m in mounts {
                let shared = m.everyone || m.for_groups;
                let mine = !shared && (m.owner.is_empty() || m.owner == my_name);
                // (An admin sees who has a mount for everyone or groups; otherwise whose it is.)
                let who = if admin && shared {
                    crate::panel::groups::access_words(m.everyone, m.writable, &m.groups, &self.admin.groups, true)
                } else {
                    let whose = if m.everyone { "everyone".to_string() } else if m.for_groups { "your groups".to_string() } else if mine { "only you".to_string() } else { format!("only {}", m.owner) };
                    if m.writable {
                        whose
                    } else {
                        format!("{whose}, view only")
                    }
                };
                let mut tags = vec![m.kind.tag()];
                if m.managed {
                    tags.push(if m.connected { "connected" } else { "not connected" });
                }
                if m.encrypt {
                    tags.push("encrypted");
                } else if m.opens_encrypted {
                    tags.push("was encrypted");
                }
                let row = Row {
                    name: &m.name,
                    tags,
                    env: (admin && env.is_place(&m.id)).then_some("Set by the environment: FILEFLOP_MOUNT_…"),
                    access: admin && shared && !self.access_open(&m.id),
                    rename: (admin || mine) && !self.renaming(&m.id),
                    remove: (admin || mine).then_some("Remove (files are kept)"),
                    disconnect: m.managed && m.connected && (admin || mine),
                    below: below(&who, &m.place),
                };
                let pressed = place_row(ui, &pal, &row);
                if pressed.access {
                    self.open_access(&m.id, m.everyone, &m.groups);
                }
                if pressed.rename {
                    self.forms.renaming = Some((m.id.clone(), m.name.clone(), None, true));
                }
                self.rename_place(ui, &m.id, false);
                if pressed.remove {
                    self.dialog = Some(Dialog::RemovePlace { id: m.id.clone(), name: m.name.clone(), section: false });
                }
                if pressed.disconnect {
                    let name = m.name.clone();
                    self.admin_op(AdminOp::Disconnect { id: m.id.clone() }, move |app, r| match r {
                        Ok(()) => app.toast(format!("\"{name}\" is disconnected")),
                        Err(e) => app.oops(e),
                    });
                }
                if admin && shared {
                    self.section_access(ui, &m.id, true);
                }
                ui.add_space(6.0);
            }
        });
    }

    /// Whether this person may add external storage: admins always; members while an admin allows it.
    pub fn may_add_storage(&self) -> bool {
        self.is_admin() || self.admin.members_add_storage
    }

    /// The form to add external storage, open after "New external storage".
    fn add_mount_card(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let admin = self.is_admin();
        card(ui, &pal, |ui| {
            ui.set_min_width(ui.available_width());
            caption(ui, "New external storage", &pal);
            ui.add_space(4.0);
            // (Folders of the server are for admins to give out; a member may add storage of their own when allowed.)
            if !admin && !self.forms.mount_kind.is_remote() {
                self.forms.mount_kind = MountKind::Ftp;
            }
            let kind = match self.forms.mount_kind {
                MountKind::Folder => "folder",
                MountKind::Nfs => "nfs",
                MountKind::Ftp => "ftp",
                MountKind::S3 => "s3",
                MountKind::Smb => "smb",
            };
            let all = [("folder", "Mounted folder"), ("nfs", "NFS share"), ("ftp", "FTP server"), ("s3", "S3 bucket"), ("smb", "SMB share")];
            let kinds = if admin { &all[..] } else { &all[2..] };
            if let Some(pick) = segmented(ui, kinds, kind, &pal) {
                self.forms.mount_kind = match pick.as_str() {
                    "nfs" => MountKind::Nfs,
                    "folder" => MountKind::Folder,
                    "s3" => MountKind::S3,
                    "smb" => MountKind::Smb,
                    _ => MountKind::Ftp,
                };
                self.forms.place_error = None;
            }
            ui.add_space(4.0);
            field(ui, "Name", &mut self.forms.mount_name, false, "Archive", &pal);
            match self.forms.mount_kind {
                MountKind::Folder => {
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        if soft_button(ui, "Choose folder…", Some(Icon::Folder), &pal, false).clicked() {
                            self.open_folder_chooser(false);
                        }
                        folder_line(ui, &self.forms.mount_folder, &pal);
                    });
                    small(ui, "A volume already mounted into the container (an NFS or other volume of the pod), under /mnt.", &pal);
                }
                MountKind::Nfs => {
                    field(ui, "NFS export, as server:/path", &mut self.forms.nfs_source, false, "nas.example.org:/volume1/files", &pal);
                    small(ui, "Fileflop asks the system to connect it when it is opened. A container usually may not: then mount it as a volume of the container and choose that folder here instead:", &pal);
                    ui.horizontal_wrapped(|ui| {
                        if soft_button(ui, "Choose mounted folder…", Some(Icon::Folder), &pal, false).clicked() {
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
                        field(&mut cols[0], "Username", &mut self.forms.ftp_user, false, "empty: anonymous", &pal);
                        field(&mut cols[1], "Password", &mut self.forms.ftp_password, true, "", &pal);
                    });
                    field(ui, "Folder on the server (optional)", &mut self.forms.ftp_dir, false, "/office", &pal);
                    note(ui, "FTP sends the username and password unencrypted. Use it only on a network you trust.", true, &pal);
                }
                MountKind::S3 => {
                    let f = &mut self.forms.s3;
                    ui.columns(2, |cols| {
                        field(&mut cols[0], "Address of the store", &mut f.endpoint, false, "empty: AWS", &pal);
                        field(&mut cols[1], "Region", &mut f.region, false, "us-east-1", &pal);
                    });
                    ui.columns(2, |cols| {
                        field(&mut cols[0], "Bucket", &mut f.bucket, false, "team-files", &pal);
                        field(&mut cols[1], "Folder in it (optional)", &mut f.prefix, false, "office", &pal);
                    });
                    ui.columns(2, |cols| {
                        field(&mut cols[0], "Access key", &mut f.access_key, false, "", &pal);
                        field(&mut cols[1], "Secret key", &mut f.secret_key, true, "", &pal);
                    });
                    if !f.endpoint.trim().is_empty() {
                        ui.checkbox(&mut f.path_style, "Bucket name in the path (most stores other than AWS)");
                    }
                    small(ui, "For AWS leave the address empty; for another S3 store write it as https://s3.example.org. Renaming or moving a folder copies every file in it, which can be slow for big folders.", &pal);
                }
                MountKind::Smb => {
                    let f = &mut self.forms.smb;
                    ui.columns(2, |cols| {
                        field(&mut cols[0], "Server", &mut f.server, false, "files.example.org", &pal);
                        field(&mut cols[1], "Port", &mut f.port, false, "445", &pal);
                    });
                    ui.columns(2, |cols| {
                        field(&mut cols[0], "Share", &mut f.share, false, "team", &pal);
                        field(&mut cols[1], "Folder in it (optional)", &mut f.dir, false, "office", &pal);
                    });
                    ui.columns(2, |cols| {
                        field(&mut cols[0], "Username", &mut f.user, false, "alice", &pal);
                        field(&mut cols[1], "Password", &mut f.password, true, "", &pal);
                    });
                    field(ui, "Domain or workgroup (optional)", &mut f.domain, false, "EXAMPLE", &pal);
                    small(ui, "A Windows or Samba share, spoken to with SMB 2 or 3, signed. The old SMB 1 isn't used.", &pal);
                }
            }
            if admin {
                ui.add_space(4.0);
                ui.label(RichText::new("Access").font(font(12.5)).color(pal.subtle));
                if let Some(pick) = segmented(ui, &[("everyone", "Everyone"), ("groups", "Chosen groups"), ("me", "Only me")], self.forms.mount_who, &pal) {
                    self.forms.mount_who = match pick.as_str() {
                        "groups" => "groups",
                        "me" => "me",
                        _ => "everyone",
                    };
                }
                if self.forms.mount_who == "groups" {
                    let all = self.admin.groups.clone();
                    Self::group_rows(ui, &pal, &all, &mut self.forms.groups.new_mount_groups);
                    small(ui, "Set view or edit per group above.", &pal);
                }
            }
            if !admin || self.forms.mount_who != "groups" {
                ui.checkbox(&mut self.forms.mount_writable, "Allow editing");
            }
            if admin {
                ui.checkbox(&mut self.forms.mount_encrypt, "Encrypt what Fileflop puts there");
                if self.forms.mount_encrypt {
                    small(ui, "Files are encrypted with this server's key before they are stored there. Other programs see unreadable files ending in .ffenc; names and folders stay readable. Files already there stay as they are. If the key is lost, so are these files.", &pal);
                }
            }
            if let Some(e) = &self.forms.place_error {
                note(ui, e, true, &pal);
            }
            ui.add_space(6.0);
            let (ok, cancel) = form_buttons(ui, "Add external storage", &pal);
            if cancel {
                self.forms.adding = None;
                self.forms.place_error = None;
            }
            if ok {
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
                    // (Path style only means something for a store that isn't AWS.)
                    s3: S3Form { path_style: f.s3.path_style && !f.s3.endpoint.trim().is_empty(), ..f.s3.clone() },
                    smb: f.smb.clone(),
                    encrypt: admin && f.mount_encrypt,
                    // (For groups, each group says; the mount itself stays view only, should it be for everyone later.)
                    writable: f.mount_writable && !(admin && f.mount_who == "groups"),
                    everyone: admin && f.mount_who == "everyone",
                    for_groups: admin && f.mount_who == "groups",
                    groups: if admin && f.mount_who == "groups" { f.groups.new_mount_groups.clone() } else { Vec::new() },
                };
                if n.kind == MountKind::Folder && n.folder.is_empty() {
                    self.forms.place_error = Some("Choose a folder.".into());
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
                            f.s3 = S3Form { path_style: true, ..Default::default() };
                            f.smb = Default::default();
                            f.place_error = None;
                            f.mount_who = "everyone";
                            f.mount_encrypt = false;
                            f.groups.new_mount_groups.clear();
                            f.adding = None;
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

    /// This shared section or mount is being renamed.
    fn renaming(&self, id: &str) -> bool {
        self.forms.renaming.as_ref().is_some_and(|r| r.0 == id)
    }

    /// Under the row being renamed: the name, Save and Cancel (Enter saves, Escape leaves it).
    fn rename_place(&mut self, ui: &mut Ui, id: &str, section: bool) {
        if !self.renaming(id) {
            return;
        }
        let pal = self.pal;
        let (mut save, mut cancel) = (false, false);
        ui.indent(("rename", id), |ui| {
            ui.add_space(4.0);
            let Some((_, name, error, focus)) = self.forms.renaming.as_mut() else { return };
            ui.horizontal(|ui| {
                ui.scope(|ui| {
                    ui.set_max_width((ui.available_width() - 170.0).clamp(120.0, 360.0));
                    let r = field(ui, "", name, false, "Name", &pal);
                    if std::mem::take(focus) {
                        r.request_focus();
                    }
                    save = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    cancel = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Escape));
                });
                save |= soft_button(ui, "Save", None, &pal, false).clicked();
                cancel |= soft_button(ui, "Cancel", None, &pal, false).clicked();
            });
            if let Some(e) = error {
                ui.label(RichText::new(e.as_str()).font(font(12.5)).color(pal.danger));
            }
            ui.add_space(2.0);
        });
        if cancel {
            self.forms.renaming = None;
        } else if save {
            let name = self.forms.renaming.as_ref().map(|r| r.1.clone()).unwrap_or_default();
            self.admin_op(AdminOp::RenamePlace { id: id.to_string(), section, name }, |app, r| match r {
                Ok(()) => app.forms.renaming = None,
                Err(e) => {
                    if let Some(f) = app.forms.renaming.as_mut() {
                        f.2 = Some(e);
                    }
                }
            });
        }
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
