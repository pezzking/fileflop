//! The control panel's two pages of shared sections and of external storage (mounts). A member sees the
//! external storage page in My settings: what they were given, and their own FTP, S3 or SMB connections
//! (added only while an admin allows it: `AdminView::members_add_storage`).

use super::draft::Draft;
use crate::lang::{look, t, tf, tl, tn};
use crate::app::{Dialog, FileflopApp};
use crate::icons::Icon;
use crate::theme::{font, mono, Pal};
use crate::widgets::*;
use eframe::egui::{self, Align, Layout, RichText, Sense, Ui};
use fileflop_shared::api::{AdminOp, MountKind, MountView, NewMount, S3Form, SectionGroup, SectionView};

pub const PAGE: super::Page = super::Page {
    id: "sections", title: tl("Shared sections"), line: tl("Folders in the sidebar of everyone, or of chosen groups."), icon: Icon::Folder, draw: FileflopApp::shared_sections,
    kind: super::Kind::List,
    words: &[("", &[tl("Who sees it"), tl("Where it is"), tl("Remove section"), tl("Chosen groups"), tl("Rename"), tl("Storage quota"), tl("Limit how much it may hold")]), (NEW_SECTION, &[tl("Existing server folder"), tl("Fileflop storage"), tl("Allow editing (admins always can)")])],
    env: &[("", super::finding::SECTION_ENV)],
    tag: None,
    unsaved: Some(super::Unsaved { dirty: FileflopApp::sections_dirty, failed: FileflopApp::sections_failed, save: FileflopApp::save_sections, discard: FileflopApp::discard_sections }),
};
pub const MOUNTS: super::Page = super::Page {
    id: "mounts", title: tl("External storage"), line: tl("Storage from elsewhere in the sidebar: a mounted folder, NFS, FTP, S3 or SMB."), icon: Icon::Server, draw: FileflopApp::mounts,
    kind: super::Kind::List,
    words: &[("", &[tl("Who sees it"), tl("Where it is"), tl("Disconnect"), tl("Remove storage"), tl("Members may add their own"), tl("Rename")]), (NEW_MOUNT, &[tl("Mounted folder"), tl("NFS share"), tl("FTP server"), tl("S3 bucket"), tl("SMB share"), tl("Encrypt what Fileflop puts there"), tl("Bucket"), tl("Secret key"), tl("Domain or workgroup")])],
    env: &[("", super::finding::MOUNT_ENV)],
    tag: None,
    unsaved: Some(super::Unsaved { dirty: FileflopApp::mounts_dirty, failed: FileflopApp::mounts_failed, save: FileflopApp::save_mounts, discard: FileflopApp::discard_mounts }),
};

/// What a pencil in a view's title renames.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Renamed {
    Section,
    Mount,
    Group,
}

/// The titles of the forms of a new one (also what "Find a setting" opens them by).
pub const NEW_SECTION: &str = tl("New shared section");
pub const NEW_MOUNT: &str = tl("New external storage");

/// The columns of the shared sections' table, and which go first when the room is short.
const SECTION_COLS: [TableCol; 2] = [TableCol { label: tl("Who sees it"), width: 300.0, grow: false }, TableCol { label: tl("Where"), width: 200.0, grow: true }];
const SECTION_DROP: [usize; 2] = [1, 0];
/// The same for external storage.
const MOUNT_COLS: [TableCol; 3] = [TableCol { label: tl("Kind"), width: 130.0, grow: false }, TableCol { label: tl("Who sees it"), width: 280.0, grow: false }, TableCol { label: tl("Where"), width: 200.0, grow: true }];

/// The head of a table in the language shown.
fn shown_cols<const N: usize>(cols: &[TableCol; N]) -> [TableCol; N] {
    cols.map(|c| TableCol { label: look(c.label), ..c })
}
const MOUNT_DROP: [usize; 3] = [0, 2, 1];

/// What a kind of external storage is called on these pages.
pub fn kind_name(k: MountKind) -> &'static str {
    match k {
        MountKind::Folder => t("Mounted folder"),
        MountKind::Nfs => t("NFS share"),
        MountKind::Ftp => t("FTP server"),
        MountKind::S3 => t("S3 bucket"),
        MountKind::Smb => t("SMB share"),
    }
}

/// One line under the choice of a kind: what it is, and what to know first.
fn kind_line(k: MountKind) -> &'static str {
    match k {
        MountKind::Folder => t("A folder already mounted into the container, such as a volume of the pod, under /mnt."),
        MountKind::Nfs => t("Fileflop asks the system to connect it. A container usually may not: then mount it as a volume and choose Mounted folder."),
        MountKind::Ftp => t("A server spoken to with FTP."),
        MountKind::S3 => t("AWS or any store that works like S3."),
        MountKind::Smb => t("A Windows or Samba share, spoken to with SMB 2 or 3, signed. The old SMB 1 isn't used."),
    }
}

/// How a storage stands, as a dot and a few words for the row's second line (none when there is nothing to
/// say). `away`: whether the last check reached it (None: not known).
fn mount_state(m: &MountView, away: Option<bool>, pal: &Pal) -> (egui::Color32, &'static str) {
    match (away, m.managed, m.connected) {
        (Some(true), _, _) => (pal.danger, t("can't be reached now")),
        (_, true, false) => (pal.border, t("not connected: connects when opened")),
        (_, true, true) => (pal.good, t("connected")),
        (Some(false), false, _) => (pal.good, ""),
        (None, false, _) => (pal.border, ""),
    }
}

/// "2 of these shared sections come from the environment.", or all of them (`sections`: shared sections, else
/// connections of external storage).
fn places_from_env(from_env: usize, all: usize, sections: bool) -> String {
    match (from_env, all, sections) {
        (n, a, true) if n == a && a > 1 => t("All of these shared sections come from the environment.").to_string(),
        (n, a, false) if n == a && a > 1 => t("All of these connections come from the environment.").to_string(),
        (1, 1, true) => t("This shared section comes from the environment.").to_string(),
        (1, 1, false) => t("This connection comes from the environment.").to_string(),
        (n, _, true) => tn(n, "1 of these shared sections comes from the environment.", "{n} of these shared sections come from the environment."),
        (n, _, false) => tn(n, "1 of these connections comes from the environment.", "{n} of these connections come from the environment."),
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

/// The first letter in capitals ("everyone can view" → "Everyone can view").
fn upper_first(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().chain(c).collect(),
        None => String::new(),
    }
}

/// The banner of a section or a mount set by the environment: which variables, and where they are changed.
fn env_place_band(ui: &mut Ui, var: Option<&str>, pal: &Pal) {
    let head = match var {
        Some(v) => tf("All of these settings come from the environment ({variable}_…).", &[("variable", &v)]),
        None => t("All of these settings come from the environment.").to_string(),
    };
    env_band(ui, &head, false, pal);
}

/// A fact whose value may be long (a path): it wraps instead of being cut.
fn fact_long(ui: &mut Ui, label: &str, value: &str, pal: &Pal) {
    ui.horizontal_top(|ui| {
        ui.set_min_height(34.0);
        let w = if ui.available_width() < 420.0 { 92.0 } else { 130.0 };
        let (cell, _) = ui.allocate_exact_size(egui::vec2(w, 22.0), Sense::hover());
        ui.painter().text(egui::pos2(cell.min.x, cell.center().y), egui::Align2::LEFT_CENTER, label, font(12.5), pal.subtle);
        ui.vertical(|ui| {
            ui.add_space(4.0);
            ui.add(egui::Label::new(RichText::new(value).font(mono(12.5)).color(pal.text)).wrap());
        });
    });
}

impl FileflopApp {
    /// Esc may go back from a view: no dialog is open and "Find a setting" has nothing to empty.
    pub(super) fn esc_goes_back(&self) -> bool {
        self.dialog.is_none() && self.panel.find.is_empty()
    }

    /// The head of the view of a section, a mount or a group (`what`), with the pencil to rename it
    /// (`renamable`). True when the way back was taken.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn place_head(&mut self, ui: &mut Ui, back: &str, id: &str, name: &str, tags: &[(String, egui::Color32)], line: &str, what: Renamed, renamable: bool) -> bool {
        let pal = self.pal;
        let esc = self.esc_goes_back();
        if !self.renaming(id) {
            let mut pencil = false;
            let gone = view_head(ui, back, name, tags, line, renamable.then_some(&mut pencil), esc, &pal);
            if pencil {
                self.forms.renaming = Some((id.to_string(), name.to_string(), None, true));
            }
            return gone;
        }
        let gone = view_head(ui, back, "", &[], "", None, esc, &pal);
        ui.add_space(-8.0);
        self.rename_place(ui, id, what);
        if !line.is_empty() {
            ui.add(egui::Label::new(RichText::new(line).font(font(13.5)).color(pal.subtle)).wrap());
        }
        ui.add_space(12.0);
        gone
    }

    /// Leaves the view of a section or a mount, back to the list.
    fn leave_place(&mut self) {
        self.forms.place_open = None;
        self.forms.renaming = None;
    }

    /// The page of shared sections: folders an admin puts in everyone's (or some groups') sidebar. A section's
    /// own view, or the form of a new one, in place of the list while it is open.
    pub fn shared_sections(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        if self.forms.adding == Some("sections") {
            return self.new_section_view(ui);
        }
        if let Some(id) = self.forms.place_open.clone() {
            match self.admin.sections.iter().find(|s| s.id == id).cloned() {
                Some(s) => return self.section_view(ui, &s),
                None if self.admin.mounts.iter().any(|m| m.id == id) => {}
                None => self.leave_place(),
            }
        }
        let env = self.admin.env.clone();
        let data = self.admin.data_dir.clone();
        let sections = self.admin.sections.clone();
        let mut open = None;
        card(ui, &pal, |ui| {
            ui.set_min_width(ui.available_width());
            let n = sections.len();
            if sections.is_empty() {
                if empty_state(ui, Icon::Folder, t("No shared sections yet"), t("A shared section is a folder everyone, or chosen groups, find in their sidebar."), Some(t("New shared section")), &pal) {
                    self.forms.adding = Some("sections");
                    self.forms.place_error = None;
                }
                return;
            }
            let words = tn(n, "1 shared section", "{n} shared sections");
            if list_head(ui, &words, Some(t("New shared section")), &pal) {
                self.forms.adding = Some("sections");
                self.forms.place_error = None;
            }
            let from_env = sections.iter().filter(|s| env.is_place(&s.id)).count();
            if from_env > 0 {
                env_band(ui, &places_from_env(from_env, n, true), from_env == 1, &pal);
            }
            let cols = shown_cols(&SECTION_COLS);
            let fit = fit_table(ui.available_width(), 40.0, 36.0, 220.0, &cols, &SECTION_DROP);
            table_head(ui, &fit, t("Name"), &cols, &pal);
            ui.spacing_mut().item_spacing.y = 2.0;
            for s in &sections {
                let own = in_own_storage(&s.folder, &data);
                let who = upper_first(&crate::panel::groups::access_words(s.everyone, s.writable, &s.groups, &self.admin.groups, false));
                let mut tags = Vec::new();
                if s.encrypt {
                    tags.push((t("encrypted").to_string(), pal.subtle));
                } else if s.opens_encrypted {
                    tags.push((t("was encrypted").to_string(), pal.subtle));
                }
                if env.is_place(&s.id) {
                    tags.push((t("from environment").to_string(), pal.subtle));
                }
                let cells = [(who, pal.subtle, false), (if own { t("Fileflop storage").to_string() } else { s.folder.clone() }, pal.subtle, !own)];
                let row = RowLook { mark: RowMark::Icon(Icon::Folder), name: &s.name, off: false, tags: &tags, second: "", cells: &cells };
                if list_row(ui, &fit, &row, true, &pal).clicked() {
                    open = Some(s.id.clone());
                }
            }
        });
        if let Some(id) = open {
            self.leave_place();
            self.forms.place_open = Some(id);
        }
    }

    /// One shared section: who sees it (to change), where it is, and removing it.
    fn section_view(&mut self, ui: &mut Ui, s: &SectionView) {
        let pal = self.pal;
        let env = self.admin.env.clone();
        let from_env = env.is_place(&s.id);
        let own = in_own_storage(&s.folder, &self.admin.data_dir);
        let mut tags = vec![(if own { t("Fileflop storage") } else { t("Server folder") }.to_string(), pal.subtle)];
        if s.encrypt {
            tags.push((t("encrypted").into(), pal.subtle));
        }
        if from_env {
            tags.push((t("from environment").into(), pal.subtle));
        }
        let line = upper_first(&crate::panel::groups::access_words(s.everyone, s.writable, &s.groups, &self.admin.groups, false));
        if self.place_head(ui, t("Shared sections"), &s.id, &s.name, &tags, &line, Renamed::Section, !from_env) {
            return self.leave_place();
        }
        let mut go_encryption = false;
        super::panel_cards(
            ui,
            self,
            |app, ui| {
                card(ui, &pal, |ui| {
                    ui.set_min_width(ui.available_width());
                    caption(ui, t("Who sees it"), &pal);
                    ui.add_space(4.0);
                    if from_env {
                        env_place_band(ui, env.place_var(&s.id), &pal);
                        ui.label(RichText::new(upper_first(&crate::panel::groups::access_words(s.everyone, s.writable, &s.groups, &app.admin.groups, false))).font(font(14.0)).color(pal.text));
                        small(ui, t("Admins always see it and can edit it."), &pal);
                        return;
                    }
                    app.access_card_body(ui, &s.id, s.everyone, s.writable, &s.groups, false);
                });
            },
            |app, ui| {
                card(ui, &pal, |ui| {
                    ui.set_min_width(ui.available_width());
                    caption(ui, t("Where it is"), &pal);
                    ui.add_space(4.0);
                    if own {
                        fact_row(ui, t("Storage"), t("Fileflop's own storage"), None, &pal);
                        small(ui, t("A folder Fileflop made in its data volume."), &pal);
                    } else {
                        fact_row(ui, t("Storage"), t("A folder of the server"), None, &pal);
                        fact_long(ui, t("Folder"), &s.folder, &pal);
                    }
                    let enc = if s.encrypt { t("On") } else if s.opens_encrypted { t("Off; what was encrypted still opens") } else { t("Off") };
                    go_encryption = fact_row(ui, t("Encryption"), enc, Some(t("Encryption page")), &pal);
                });
                ui.add_space(10.0);
                let var = from_env.then(|| format!("{}_QUOTA_MB", env.place_var(&s.id).unwrap_or("FILEFLOP_SECTION_<n>")));
                let lines = [t("The most this section may hold, its trash too. Uploads, copies, unzips and saves past it are refused.")];
                app.quota_card(ui, &s.id, s.quota_mb, t("Storage quota"), t("Limit how much it may hold"), &lines, var.as_deref());
            },
        );
        if go_encryption {
            self.panel_page("encryption", None);
            return;
        }
        if view_end(ui, t("Remove section"), from_env.then_some(t("Set by the environment: remove it there.")), &pal) {
            self.dialog = Some(Dialog::RemovePlace { id: s.id.clone(), name: s.name.clone(), section: true });
        }
    }

    /// Who sees a section or a mount, to change: everyone or chosen groups, each to view or to edit; Save.
    fn access_card_body(&mut self, ui: &mut Ui, id: &str, everyone: bool, writable: bool, groups: &[SectionGroup], mount: bool) {
        let pal = self.pal;
        let all = self.admin.groups.clone();
        let d = self.forms.groups.access_of(id, everyone, groups);
        Self::access_editor(ui, &pal, &all, &mut d.groups_only, &mut d.chosen);
        if !d.groups_only {
            small(ui, if writable { t("Everyone can view and edit it.") } else { t("Everyone can view it; only admins can edit it.") }, &pal);
        }
        if let Some(e) = &d.error {
            note(ui, e, true, &pal);
        }
        ui.add_space(6.0);
        let dirty = d.dirty();
        if ui.add_enabled_ui(dirty, |ui| primary_button(ui, t("Save"), None, None)).inner.clicked() {
            self.save_access(id, mount);
        }
    }

    /// Sends who sees a section or a mount, as chosen.
    pub(super) fn save_access(&mut self, id: &str, mount: bool) {
        let Some(d) = self.forms.groups.access.iter().find(|d| d.id == id) else { return };
        let sent = d.snap();
        let (everyone, groups) = (!d.groups_only, if d.groups_only { d.chosen.clone() } else { Vec::new() });
        let key = id.to_string();
        let id = id.to_string();
        let op = if mount { AdminOp::SetMountAccess { id, everyone, groups } } else { AdminOp::SetSectionAccess { id, everyone, groups } };
        self.admin_op(op, move |app, r| {
            let Some(d) = app.forms.groups.access.iter_mut().find(|d| d.id == key) else { return };
            match r {
                Ok(()) => {
                    d.sent(sent, "");
                    d.error = None;
                    app.toast(t("Saved"));
                }
                Err(e) => d.error = Some(e),
            }
        });
    }

    /// Something chosen about who sees a section (`mount` false) or a mount isn't saved.
    fn access_dirty(&self, mount: bool) -> bool {
        let ids: Vec<&str> = if mount { self.admin.mounts.iter().map(|m| m.id.as_str()).collect() } else { self.admin.sections.iter().map(|s| s.id.as_str()).collect() };
        self.forms.groups.access.iter().any(|d| ids.contains(&d.id.as_str()) && d.dirty())
    }
    fn access_failed(&self, mount: bool) -> bool {
        let ids: Vec<&str> = if mount { self.admin.mounts.iter().map(|m| m.id.as_str()).collect() } else { self.admin.sections.iter().map(|s| s.id.as_str()).collect() };
        self.forms.groups.access.iter().any(|d| ids.contains(&d.id.as_str()) && d.dirty() && d.error.is_some())
    }
    fn access_save_all(&mut self, mount: bool) {
        let ids: Vec<String> = if mount { self.admin.mounts.iter().map(|m| m.id.clone()).collect() } else { self.admin.sections.iter().map(|s| s.id.clone()).collect() };
        let dirty: Vec<String> = self.forms.groups.access.iter().filter(|d| ids.contains(&d.id) && d.dirty()).map(|d| d.id.clone()).collect();
        for id in dirty {
            self.save_access(&id, mount);
        }
    }
    fn access_discard_all(&mut self, mount: bool) {
        let ids: Vec<String> = if mount { self.admin.mounts.iter().map(|m| m.id.clone()).collect() } else { self.admin.sections.iter().map(|s| s.id.clone()).collect() };
        for d in self.forms.groups.access.iter_mut().filter(|d| ids.contains(&d.id)) {
            d.discard();
            d.error = None;
        }
    }
    fn section_ids(&self) -> Vec<String> {
        self.admin.sections.iter().map(|s| s.id.clone()).collect()
    }
    fn sections_dirty(&self) -> bool {
        let ids = self.section_ids();
        self.access_dirty(false) || self.forms.quotas.dirty(&ids.iter().map(String::as_str).collect::<Vec<_>>())
    }
    fn sections_failed(&self) -> bool {
        let ids = self.section_ids();
        self.access_failed(false) || self.forms.quotas.failed(&ids.iter().map(String::as_str).collect::<Vec<_>>())
    }
    fn save_sections(&mut self) {
        self.access_save_all(false);
        let ids = self.section_ids();
        for id in self.forms.quotas.unsaved(&ids.iter().map(String::as_str).collect::<Vec<_>>()) {
            self.save_quota(&id);
        }
    }
    fn discard_sections(&mut self) {
        self.access_discard_all(false);
        let ids = self.section_ids();
        self.forms.quotas.discard(&ids.iter().map(String::as_str).collect::<Vec<_>>());
    }
    fn mounts_dirty(&self) -> bool {
        self.access_dirty(true)
    }
    fn mounts_failed(&self) -> bool {
        self.access_failed(true)
    }
    fn save_mounts(&mut self) {
        self.access_save_all(true)
    }
    fn discard_mounts(&mut self) {
        self.access_discard_all(true)
    }

    /// The form of a new shared section, as a view of its own.
    fn new_section_view(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let esc = self.esc_goes_back();
        if view_head(ui, t("Shared sections"), t("New shared section"), &[], t("A folder in the sidebar of everyone, or of chosen groups."), None, esc, &pal) {
            self.forms.adding = None;
            self.forms.place_error = None;
            return;
        }
        super::one_card(ui, |ui| self.add_section_card(ui));
    }

    /// The form to add a shared section, open after "New shared section".
    fn add_section_card(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        card(ui, &pal, |ui| {
            ui.set_min_width(ui.available_width());
            field(ui, t("Name"), &mut self.forms.section_name, false, t("Team"), &pal);
            sub_caption(ui, t("Where it is"), &pal);
            if let Some(pick) = segmented(ui, &[("own", t("Fileflop storage")), ("pick", t("Existing server folder"))], if self.forms.section_pick { "pick" } else { "own" }, &pal) {
                self.forms.section_pick = pick == "pick";
                self.forms.place_error = None;
            }
            if self.forms.section_pick {
                ui.horizontal_wrapped(|ui| {
                    if soft_button(ui, t("Choose folder…"), Some(Icon::Folder), &pal, false).clicked() {
                        self.open_folder_chooser(true);
                    }
                    folder_line(ui, &self.forms.section_folder, &pal);
                });
                small(ui, t("A folder the server can open, such as a volume mounted into the container."), &pal);
            } else {
                small(ui, t("Fileflop creates a folder with this name in its data volume. Nothing else to set up."), &pal);
            }
            sub_caption(ui, t("Who sees it"), &pal);
            let all = self.admin.groups.clone();
            Self::access_editor(ui, &pal, &all, &mut self.forms.groups.new_section_groups_only, &mut self.forms.groups.new_section_groups);
            if self.forms.groups.new_section_groups_only {
                small(ui, t("Set view or edit per group above."), &pal);
            } else {
                ui.checkbox(&mut self.forms.section_writable, t("Allow editing (admins always can)"));
            }
            if let Some(e) = &self.forms.place_error {
                note(ui, e, true, &pal);
            }
            ui.add_space(6.0);
            let (ok, cancel) = form_buttons(ui, t("Create shared section"), &pal);
            if cancel {
                self.forms.adding = None;
                self.forms.place_error = None;
            }
            if ok {
                let name = self.forms.section_name.trim().to_string();
                // (No folder sent: the server makes one in its own storage.)
                let folder = if self.forms.section_pick { self.forms.section_folder.clone() } else { Some(String::new()) };
                match (&folder, name.is_empty()) {
                    (_, true) => self.forms.place_error = Some(t("Enter a name.").into()),
                    (None, _) => self.forms.place_error = Some(t("Choose a folder, or use Fileflop storage.").into()),
                    (Some(f), _) => {
                        let g = &self.forms.groups;
                        let op = AdminOp::AddSection { name, folder: f.clone(), writable: self.forms.section_writable, everyone: !g.new_section_groups_only, groups: if g.new_section_groups_only { g.new_section_groups.clone() } else { Vec::new() } };
                        let added = tf("{name} added", &[("name", &self.forms.section_name.trim())]);
                        self.admin_op(op, move |app, r| match r {
                            Ok(()) => {
                                app.toast(added);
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
    /// connections of their own; they add one only while an admin allows it. One storage's own view, or the form
    /// of a new one, in place of the list while it is open.
    pub fn mounts(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let admin = self.is_admin();
        let may_add = self.may_add_storage();
        let my_name = self.user.as_ref().map(|u| u.shown_name().to_string()).unwrap_or_default();
        if !may_add && self.forms.adding == Some("mounts") {
            self.forms.adding = None;
        }
        if self.forms.adding == Some("mounts") {
            return self.new_mount_view(ui);
        }
        // (Which storage can't be reached: the Encryption page's check knows; only admins may ask it.)
        let away: Option<Vec<String>> = if admin { self.encryption_known(ui, true).got().map(|e| e.places.iter().filter(|p| p.away).map(|p| p.id.clone()).collect()) } else { None };
        let away_of = |id: &str| away.as_ref().map(|a| a.iter().any(|x| x == id));
        if let Some(id) = self.forms.place_open.clone() {
            match self.admin.mounts.iter().find(|m| m.id == id).cloned() {
                Some(m) => return self.mount_view(ui, &m, away_of(&m.id)),
                None if self.admin.sections.iter().any(|s| s.id == id) => {}
                None => self.leave_place(),
            }
        }
        let env = self.admin.env.clone();
        let mounts = self.admin.mounts.clone();
        let mut open = None;
        if admin {
            // Whether members may add their own: said here, changed on Features.
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                let on = self.admin.members_add_storage;
                let words = if on { t("Members may add their own: On. The server then connects to any address a member types.") } else { t("Members may add their own: Off.") };
                ui.label(RichText::new(words).font(font(13.0)).color(if on { pal.danger } else { pal.subtle }));
                if quiet_link(ui, t("Change it on Features"), pal.accent).clicked() {
                    open = Some(String::new());
                }
            });
            ui.add_space(10.0);
            if open.is_some() {
                self.panel_page("features", None);
                return;
            }
        }
        card(ui, &pal, |ui| {
            ui.set_min_width(ui.available_width());
            // (In the control panel the page's own heading says this; a member sees it in My settings.)
            if !admin {
                caption(ui, t("External storage"), &pal);
                if may_add {
                    small(ui, t("Connect an FTP server, an S3 bucket or an SMB share to your sidebar."), &pal);
                } else if mounts.iter().any(|m| !m.everyone && !m.for_groups && m.owner == my_name) {
                    small(ui, t("Only admins add external storage here. What you added before still works, and you can remove it."), &pal);
                } else {
                    small(ui, t("Only admins add external storage here. Ask one if you need a server connected."), &pal);
                }
                ui.add_space(4.0);
            }
            let n = mounts.len();
            if mounts.is_empty() {
                let line = if admin { t("Bring in an S3 bucket, a Windows share, an FTP server or a folder mounted into the container.") } else { t("Nothing is connected for you yet.") };
                if empty_state(ui, Icon::Server, t("No external storage yet"), line, may_add.then_some(t("New external storage")), &pal) {
                    self.forms.adding = Some("mounts");
                    self.forms.place_error = None;
                }
                return;
            }
            let words = tn(n, "1 connection", "{n} connections");
            if list_head(ui, &words, may_add.then_some(t("New external storage")), &pal) {
                self.forms.adding = Some("mounts");
                self.forms.place_error = None;
            }
            let from_env = mounts.iter().filter(|m| env.is_place(&m.id)).count();
            if admin && from_env > 0 {
                env_band(ui, &places_from_env(from_env, n, false), from_env == 1, &pal);
            }
            let cols = shown_cols(&MOUNT_COLS);
            let fit = fit_table(ui.available_width(), 40.0, 36.0, 200.0, &cols, &MOUNT_DROP);
            table_head(ui, &fit, t("Name"), &cols, &pal);
            ui.spacing_mut().item_spacing.y = 2.0;
            for m in &mounts {
                let who = self.mount_who(m, &my_name);
                let mut tags = Vec::new();
                if m.encrypt {
                    tags.push((t("encrypted").to_string(), pal.subtle));
                } else if m.opens_encrypted {
                    tags.push((t("was encrypted").to_string(), pal.subtle));
                }
                if admin && env.is_place(&m.id) {
                    tags.push((t("from environment").to_string(), pal.subtle));
                }
                let (dot, state) = mount_state(m, away_of(&m.id), &pal);
                let cells = [(kind_name(m.kind).to_string(), pal.subtle, false), (who, pal.subtle, false), (m.place.clone(), pal.subtle, true)];
                let row = RowLook { mark: RowMark::Dot(dot), name: &m.name, off: false, tags: &tags, second: state, cells: &cells };
                let r = list_row(ui, &fit, &row, true, &pal);
                if r.clicked() {
                    open = Some(m.id.clone());
                }
            }
        });
        if let Some(id) = open {
            self.leave_place();
            self.forms.place_open = Some(id);
        }
    }

    /// Who sees a mount, in a few words: for an admin who of the groups, else whose it is.
    fn mount_who(&self, m: &MountView, my_name: &str) -> String {
        let shared = m.everyone || m.for_groups;
        let mine = !shared && (m.owner.is_empty() || m.owner == my_name);
        if self.is_admin() && shared {
            return upper_first(&crate::panel::groups::access_words(m.everyone, m.writable, &m.groups, &self.admin.groups, true));
        }
        let whose = if m.everyone { t("Everyone").to_string() } else if m.for_groups { t("Your groups").to_string() } else if mine { t("Only you").to_string() } else { tf("Only {name}", &[("name", &m.owner)]) };
        if m.writable {
            whose
        } else {
            tf("{who}, view only", &[("who", &whose)])
        }
    }

    /// One external storage: who sees it, where it is and how it is connected, and removing it.
    fn mount_view(&mut self, ui: &mut Ui, m: &MountView, away: Option<bool>) {
        let pal = self.pal;
        let admin = self.is_admin();
        let env = self.admin.env.clone();
        let from_env = admin && env.is_place(&m.id);
        let my_name = self.user.as_ref().map(|u| u.shown_name().to_string()).unwrap_or_default();
        let shared = m.everyone || m.for_groups;
        let mine = !shared && (m.owner.is_empty() || m.owner == my_name);
        let mut tags = vec![(kind_name(m.kind).to_string(), pal.subtle)];
        if m.encrypt {
            tags.push((t("encrypted").into(), pal.subtle));
        }
        if from_env {
            tags.push((t("from environment").into(), pal.subtle));
        }
        let who = self.mount_who(m, &my_name);
        // (Renaming is for admins only: the server refuses it to members, also for their own.)
        if self.place_head(ui, t("External storage"), &m.id, &m.name, &tags, &who, Renamed::Mount, admin && !from_env) {
            return self.leave_place();
        }
        let (dot, state) = mount_state(m, away, &pal);
        let mut disconnect = false;
        let mut go_encryption = false;
        super::panel_cards(
            ui,
            self,
            |app, ui| {
                card(ui, &pal, |ui| {
                    ui.set_min_width(ui.available_width());
                    caption(ui, t("Who sees it"), &pal);
                    ui.add_space(4.0);
                    if from_env {
                        env_place_band(ui, env.place_var(&m.id), &pal);
                    }
                    if admin && shared && !from_env {
                        app.access_card_body(ui, &m.id, m.everyone, m.writable, &m.groups, true);
                    } else {
                        ui.label(RichText::new(&who).font(font(14.0)).color(pal.text));
                        if admin && !shared {
                            small(ui, t("Added by them for themselves. Admins see it here, not in their sidebar."), &pal);
                        }
                    }
                });
            },
            |_app, ui| {
                card(ui, &pal, |ui| {
                    ui.set_min_width(ui.available_width());
                    caption(ui, t("Where it is"), &pal);
                    ui.add_space(4.0);
                    fact_row(ui, t("Kind"), kind_name(m.kind), None, &pal);
                    fact_long(ui, t("Place"), &m.place, &pal);
                    ui.horizontal(|ui| {
                        ui.set_min_height(34.0);
                        let w = if ui.available_width() < 420.0 { 92.0 } else { 130.0 };
                        let (cell, _) = ui.allocate_exact_size(egui::vec2(w, 20.0), Sense::hover());
                        ui.painter().text(cell.left_center(), egui::Align2::LEFT_CENTER, t("Connection"), font(12.5), pal.subtle);
                        let (d, _) = ui.allocate_exact_size(egui::vec2(10.0, 20.0), Sense::hover());
                        ui.painter().circle_filled(d.center(), 3.5, dot);
                        let words = if !state.is_empty() { state } else if away == Some(false) { t("can be reached") } else { t("not known") };
                        ui.label(RichText::new(upper_first(words)).font(font(13.5)).color(if away == Some(true) { pal.danger } else { pal.text }));
                        if m.managed && m.connected && (admin || mine) {
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                disconnect = soft_button(ui, t("Disconnect"), None, &pal, false).clicked();
                            });
                        }
                    });
                    if admin {
                        let enc = if m.encrypt { t("On") } else if m.opens_encrypted { t("Off; what was encrypted still opens") } else { t("Off") };
                        go_encryption = fact_row(ui, t("Encryption"), enc, Some(t("Encryption page")), &pal);
                    }
                    if !from_env {
                        ui.add_space(4.0);
                        small(ui, t("To change where it is or its password, add it again and remove this one."), &pal);
                    }
                });
            },
        );
        if disconnect {
            let name = m.name.clone();
            self.admin_op(AdminOp::Disconnect { id: m.id.clone() }, move |app, r| match r {
                Ok(()) => app.toast(tf("\"{name}\" is disconnected", &[("name", &name)])),
                Err(e) => app.oops(e),
            });
        }
        if go_encryption {
            self.panel_page("encryption", None);
            return;
        }
        if from_env {
            view_end(ui, "", Some(t("Set by the environment: remove it there.")), &pal);
        } else if (admin || mine) && view_end(ui, t("Remove storage"), None, &pal) {
            self.dialog = Some(Dialog::RemovePlace { id: m.id.clone(), name: m.name.clone(), section: false });
        }
    }

    /// The form of new external storage, as a view of its own.
    fn new_mount_view(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let esc = self.esc_goes_back();
        let line = if self.is_admin() { t("A folder mounted into the container, an NFS share, an FTP server, an S3 bucket or an SMB share, in the sidebar.") } else { t("An FTP server, an S3 bucket or an SMB share of your own, in your sidebar.") };
        if view_head(ui, t("External storage"), t("New external storage"), &[], line, None, esc, &pal) {
            self.forms.adding = None;
            self.forms.place_error = None;
            return;
        }
        super::one_card(ui, |ui| self.add_mount_card(ui));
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
            let all = [("folder", t("Mounted folder")), ("nfs", t("NFS share")), ("ftp", t("FTP server")), ("s3", t("S3 bucket")), ("smb", t("SMB share"))];
            let kinds = if admin { &all[..] } else { &all[2..] };
            caption(ui, t("Kind"), &pal);
            ui.add_space(2.0);
            // A bar of the kinds while it fits, else one under the other.
            let bar: f32 = kinds.iter().map(|(_, l)| text_width(ui.painter(), l, font(13.5)) + 26.0).sum();
            let picked = if ui.available_width() >= bar.max(520.0) {
                segmented(ui, kinds, kind, &pal)
            } else {
                let mut p = None;
                ui.spacing_mut().item_spacing.y = 2.0;
                for (k, l) in kinds {
                    if choice_row(ui, l, *k == kind, &pal) {
                        p = Some(k.to_string());
                    }
                }
                ui.spacing_mut().item_spacing.y = 6.0;
                p
            };
            if let Some(pick) = picked {
                self.forms.mount_kind = match pick.as_str() {
                    "nfs" => MountKind::Nfs,
                    "folder" => MountKind::Folder,
                    "s3" => MountKind::S3,
                    "smb" => MountKind::Smb,
                    _ => MountKind::Ftp,
                };
                self.forms.place_error = None;
            }
            small(ui, kind_line(self.forms.mount_kind), &pal);
            ui.add_space(6.0);
            field(ui, t("Name"), &mut self.forms.mount_name, false, t("Archive"), &pal);
            match self.forms.mount_kind {
                MountKind::Folder => {
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        if soft_button(ui, t("Choose folder…"), Some(Icon::Folder), &pal, false).clicked() {
                            self.open_folder_chooser(false);
                        }
                        folder_line(ui, &self.forms.mount_folder, &pal);
                    });
                }
                MountKind::Nfs => {
                    field(ui, t("NFS export, as server:/path"), &mut self.forms.nfs_source, false, "nas.example.org:/volume1/files", &pal);
                    small(ui, t("Or choose the folder it is already mounted at:"), &pal);
                    ui.horizontal_wrapped(|ui| {
                        if soft_button(ui, t("Choose mounted folder…"), Some(Icon::Folder), &pal, false).clicked() {
                            self.open_folder_chooser(false);
                        }
                        folder_line(ui, &self.forms.mount_folder, &pal);
                    });
                }
                MountKind::Ftp => {
                    field_pair(ui, |ui| _ = field(ui, t("Server"), &mut self.forms.ftp_host, false, "files.example.org", &pal), |ui| _ = field(ui, t("Port"), &mut self.forms.ftp_port, false, "21", &pal));
                    field_pair(ui, |ui| _ = field(ui, t("Username"), &mut self.forms.ftp_user, false, t("empty: anonymous"), &pal), |ui| _ = field(ui, t("Password"), &mut self.forms.ftp_password, true, "", &pal));
                    field(ui, t("Folder on the server (optional)"), &mut self.forms.ftp_dir, false, "/office", &pal);
                    note(ui, t("FTP sends the username and password unencrypted. Use it only on a network you trust."), true, &pal);
                }
                MountKind::S3 => {
                    let f = &mut self.forms.s3;
                    field_pair(ui, |ui| _ = field(ui, t("Address of the store"), &mut f.endpoint, false, t("empty: AWS"), &pal), |ui| _ = field(ui, t("Region"), &mut f.region, false, "us-east-1", &pal));
                    field_pair(ui, |ui| _ = field(ui, t("Bucket"), &mut f.bucket, false, "team-files", &pal), |ui| _ = field(ui, t("Folder in it (optional)"), &mut f.prefix, false, "office", &pal));
                    field_pair(ui, |ui| _ = field(ui, t("Access key"), &mut f.access_key, false, "", &pal), |ui| _ = field(ui, t("Secret key"), &mut f.secret_key, true, "", &pal));
                    if !f.endpoint.trim().is_empty() {
                        ui.checkbox(&mut f.path_style, t("Bucket name in the path (most stores other than AWS)"));
                    }
                    small(ui, t("For AWS leave the address empty; for another store write it as https://s3.example.org. Renaming or moving a folder copies every file in it, which can be slow for big folders."), &pal);
                }
                MountKind::Smb => {
                    let f = &mut self.forms.smb;
                    field_pair(ui, |ui| _ = field(ui, t("Server"), &mut f.server, false, "files.example.org", &pal), |ui| _ = field(ui, t("Port"), &mut f.port, false, "445", &pal));
                    field_pair(ui, |ui| _ = field(ui, t("Share"), &mut f.share, false, "team", &pal), |ui| _ = field(ui, t("Folder in it (optional)"), &mut f.dir, false, "office", &pal));
                    field_pair(ui, |ui| _ = field(ui, t("Username"), &mut f.user, false, "alice", &pal), |ui| _ = field(ui, t("Password"), &mut f.password, true, "", &pal));
                    field(ui, t("Domain or workgroup (optional)"), &mut f.domain, false, "EXAMPLE", &pal);
                }
            }
            sub_caption(ui, t("Who sees it"), &pal);
            if admin {
                if let Some(pick) = segmented(ui, &[("everyone", t("Everyone")), ("groups", t("Chosen groups")), ("me", t("Only me"))], self.forms.mount_who, &pal) {
                    self.forms.mount_who = match pick.as_str() {
                        "groups" => "groups",
                        "me" => "me",
                        _ => "everyone",
                    };
                }
                if self.forms.mount_who == "groups" {
                    let all = self.admin.groups.clone();
                    Self::group_rows(ui, &pal, &all, &mut self.forms.groups.new_mount_groups);
                    small(ui, t("Set view or edit per group above."), &pal);
                }
            }
            if !admin || self.forms.mount_who != "groups" {
                ui.checkbox(&mut self.forms.mount_writable, t("Allow editing"));
            }
            if admin {
                ui.checkbox(&mut self.forms.mount_encrypt, t("Encrypt what Fileflop puts there"));
                if self.forms.mount_encrypt {
                    small(ui, t("Files are encrypted with this server's key before they are stored there. Other programs see unreadable files ending in .ffenc; names and folders stay readable. Files already there stay as they are. If the key is lost, so are these files."), &pal);
                }
            }
            if let Some(e) = &self.forms.place_error {
                note(ui, e, true, &pal);
            }
            ui.add_space(6.0);
            let (ok, cancel) = form_buttons(ui, t("Add external storage"), &pal);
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
                    self.forms.place_error = Some(t("Choose a folder.").into());
                } else {
                    let added = tf("{name} added", &[("name", &n.name.trim())]);
                    self.admin_op(AdminOp::AddMount(n), move |app, r| match r {
                        Ok(()) => {
                            app.toast(added);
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

    /// In place of the title of the one being renamed: the name, Save and Cancel (Enter saves, Escape leaves it).
    fn rename_place(&mut self, ui: &mut Ui, id: &str, what: Renamed) {
        if !self.renaming(id) {
            return;
        }
        let pal = self.pal;
        let (mut save, mut cancel) = (false, false);
        ui.push_id(("rename", id), |ui| {
            let Some((_, name, error, focus)) = self.forms.renaming.as_mut() else { return };
            ui.horizontal(|ui| {
                ui.scope(|ui| {
                    ui.set_max_width((ui.available_width() - 170.0).clamp(120.0, 420.0));
                    let r = ui.add(egui::TextEdit::singleline(name).hint_text(t("Name")).desired_width(f32::INFINITY).font(font(17.0)).margin(egui::Margin::symmetric(10, 7)));
                    if std::mem::take(focus) {
                        r.request_focus();
                    }
                    save = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    cancel = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Escape));
                });
                save |= soft_button(ui, t("Save"), None, &pal, false).clicked();
                cancel |= soft_button(ui, t("Cancel"), None, &pal, false).clicked();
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
            let op = match what {
                Renamed::Group => AdminOp::RenameGroup { id: id.to_string(), name },
                _ => AdminOp::RenamePlace { id: id.to_string(), section: what == Renamed::Section, name },
            };
            self.admin_op(op, |app, r| match r {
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
        let key = id.to_string();
        self.admin_op(AdminOp::RemovePlace { id: id.to_string(), section }, move |app, r| match r {
            Ok(()) => {
                if app.forms.place_open.as_deref() == Some(key.as_str()) {
                    app.leave_place();
                }
            }
            Err(e) => app.oops(e),
        });
    }
}
