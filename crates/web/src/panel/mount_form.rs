//! The form of external storage: new (from "New external storage") and changed (from "Edit" on a storage's
//! page, plan 048). The same fields for both; a change keeps the kind, the id, who sees it and encryption, and
//! an empty password or secret key keeps the one kept. "Try it" connects with what is typed and lists the top
//! folder, changing nothing (`POST /api/mount-try`).

use crate::app::FileflopApp;
use crate::icons::Icon;
use crate::lang::{t, tf, tn};
use crate::theme::{font, Pal};
use crate::widgets::*;
use eframe::egui::{self, Align, Layout, RichText, Ui};
use fileflop_shared::api::{AdminOp, MountKind, MountTried, MountTry, MountView, NewMount, S3Form, SmbForm};

/// Where storage is and how it is reached, as typed in the form, and what "Try it" said.
#[derive(Clone)]
pub struct MountFields {
    pub kind: MountKind,
    pub name: String,
    pub folder: Option<String>,
    pub nfs_source: String,
    pub ftp_host: String,
    pub ftp_port: String,
    pub ftp_user: String,
    pub ftp_password: String,
    pub ftp_dir: String,
    pub s3: S3Form,
    pub smb: SmbForm,
    /// What "Try it" said last (the words, and whether it went wrong); asking now.
    pub tried: Option<(String, bool)>,
    pub trying: bool,
}

impl Default for MountFields {
    fn default() -> Self {
        MountFields {
            kind: MountKind::Ftp,
            name: String::new(),
            folder: None,
            nfs_source: String::new(),
            ftp_host: String::new(),
            ftp_port: "21".into(),
            ftp_user: String::new(),
            ftp_password: String::new(),
            ftp_dir: String::new(),
            s3: S3Form { path_style: true, ..Default::default() },
            smb: Default::default(),
            tried: None,
            trying: false,
        }
    }
}

impl MountFields {
    /// The form filled with what is kept of a mount (never a secret: the server sends none).
    fn of(n: &NewMount) -> MountFields {
        MountFields {
            kind: n.kind,
            name: n.name.clone(),
            folder: Some(n.folder.clone()).filter(|f| !f.is_empty()),
            nfs_source: n.nfs_source.clone(),
            ftp_host: n.ftp_host.clone(),
            ftp_port: n.ftp_port.clone(),
            ftp_user: n.ftp_user.clone(),
            ftp_password: String::new(),
            ftp_dir: n.ftp_dir.clone(),
            s3: S3Form { secret_key: String::new(), ..n.s3.clone() },
            smb: SmbForm { password: String::new(), ..n.smb.clone() },
            tried: None,
            trying: false,
        }
    }

    /// What is sent: the fields, and who sees it as given.
    fn to_send(&self, encrypt: bool, writable: bool, everyone: bool, for_groups: bool, groups: Vec<fileflop_shared::api::SectionGroup>) -> NewMount {
        NewMount {
            name: self.name.clone(),
            kind: self.kind,
            folder: self.folder.clone().unwrap_or_default(),
            nfs_source: self.nfs_source.clone(),
            ftp_host: self.ftp_host.clone(),
            ftp_port: self.ftp_port.clone(),
            ftp_user: self.ftp_user.clone(),
            ftp_password: self.ftp_password.clone(),
            ftp_dir: self.ftp_dir.clone(),
            // (Path style only means something for a store that isn't AWS.)
            s3: S3Form { path_style: self.s3.path_style && !self.s3.endpoint.trim().is_empty(), ..self.s3.clone() },
            smb: self.smb.clone(),
            encrypt,
            writable,
            everyone,
            for_groups,
            groups,
        }
    }

    /// The passwords and the secret key typed, forgotten.
    fn forget_secrets(&mut self) {
        self.ftp_password.clear();
        self.s3.secret_key.clear();
        self.smb.password.clear();
    }
}

/// External storage being changed: its id, its own form, and what of it stays.
#[derive(Clone)]
pub struct MountEdit {
    pub id: String,
    pub fields: MountFields,
    /// Someone's own storage (only they see it).
    pub own: bool,
    /// Whether what's in it may be changed is said in this form: storage for everyone, or someone's own (for
    /// groups, each group says, on its page).
    pub says_writable: bool,
    pub writable: bool,
    pub encrypt: bool,
    pub has_secret: bool,
    pub error: Option<String>,
}

impl MountEdit {
    /// The form of a storage, filled with what is kept; None when this person may not change it.
    pub fn of(m: &MountView) -> Option<MountEdit> {
        let f = m.form.as_ref()?;
        Some(MountEdit { id: m.id.clone(), fields: MountFields::of(f), own: !m.everyone && !m.for_groups, says_writable: !m.for_groups, writable: f.writable, encrypt: f.encrypt, has_secret: m.has_secret, error: None })
    }
}

/// The kinds, as the form names them.
fn kind_label(k: MountKind) -> &'static str {
    match k {
        MountKind::Folder => t("Mounted folder"),
        MountKind::Nfs => t("NFS share"),
        MountKind::Ftp => t("FTP server"),
        MountKind::S3 => t("S3 bucket"),
        MountKind::Smb => t("SMB share"),
    }
}

/// The fields of the form: the kind (fixed when `kept` is Some: a change; with whether a secret is kept), the
/// name, and where it is. True when "Choose folder…" was pressed.
fn draw_fields(ui: &mut Ui, f: &mut MountFields, admin: bool, kept: Option<bool>, pal: &Pal) -> bool {
    let mut choose = false;
    caption(ui, t("Kind"), pal);
    ui.add_space(2.0);
    if kept.is_some() {
        ui.label(RichText::new(kind_label(f.kind)).font(font(14.0)).color(pal.text));
        small(ui, t("The kind can't be changed: add new storage of the other kind, then remove this one."), pal);
    } else {
        // (Folders of the server are for admins to give out; a member may add storage of their own when allowed.)
        if !admin && !f.kind.is_remote() {
            f.kind = MountKind::Ftp;
        }
        let kind = match f.kind {
            MountKind::Folder => "folder",
            MountKind::Nfs => "nfs",
            MountKind::Ftp => "ftp",
            MountKind::S3 => "s3",
            MountKind::Smb => "smb",
        };
        let all = [("folder", t("Mounted folder")), ("nfs", t("NFS share")), ("ftp", t("FTP server")), ("s3", t("S3 bucket")), ("smb", t("SMB share"))];
        let kinds = if admin { &all[..] } else { &all[2..] };
        // A bar of the kinds while it fits, else one under the other.
        let bar: f32 = kinds.iter().map(|(_, l)| text_width(ui.painter(), l, font(13.5)) + 26.0).sum();
        let picked = if ui.available_width() >= bar.max(520.0) {
            segmented(ui, kinds, kind, pal)
        } else {
            let mut p = None;
            ui.spacing_mut().item_spacing.y = 2.0;
            for (k, l) in kinds {
                if choice_row(ui, l, *k == kind, pal) {
                    p = Some(k.to_string());
                }
            }
            ui.spacing_mut().item_spacing.y = 6.0;
            p
        };
        if let Some(pick) = picked {
            f.kind = match pick.as_str() {
                "nfs" => MountKind::Nfs,
                "folder" => MountKind::Folder,
                "s3" => MountKind::S3,
                "smb" => MountKind::Smb,
                _ => MountKind::Ftp,
            };
            f.tried = None;
        }
        small(ui, super::sections::kind_line(f.kind), pal);
    }
    let secret_hint = if kept == Some(true) { t("Saved. Type to replace it.") } else { "" };
    ui.add_space(6.0);
    field(ui, t("Name"), &mut f.name, false, t("Archive"), pal);
    match f.kind {
        MountKind::Folder => {
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                choose = soft_button(ui, t("Choose folder…"), Some(Icon::Folder), pal, false).clicked();
                folder_line(ui, &f.folder, pal);
            });
        }
        MountKind::Nfs => {
            field(ui, t("NFS export, as server:/path"), &mut f.nfs_source, false, "nas.example.org:/volume1/files", pal);
            small(ui, t("Or choose the folder it is already mounted at:"), pal);
            ui.horizontal_wrapped(|ui| {
                choose = soft_button(ui, t("Choose mounted folder…"), Some(Icon::Folder), pal, false).clicked();
                folder_line(ui, &f.folder, pal);
            });
        }
        MountKind::Ftp => {
            field_pair(ui, |ui| _ = field(ui, t("Server"), &mut f.ftp_host, false, "files.example.org", pal), |ui| _ = field(ui, t("Port"), &mut f.ftp_port, false, "21", pal));
            pair_fitting(ui, secret_hint, |ui| _ = field(ui, t("Username"), &mut f.ftp_user, false, t("empty: anonymous"), pal), |ui| _ = field(ui, t("Password"), &mut f.ftp_password, true, secret_hint, pal));
            field(ui, t("Folder on the server (optional)"), &mut f.ftp_dir, false, "/office", pal);
            note(ui, t("FTP sends the username and password unencrypted. Use it only on a network you trust."), true, pal);
        }
        MountKind::S3 => {
            let s = &mut f.s3;
            field_pair(ui, |ui| _ = field(ui, t("Address of the store"), &mut s.endpoint, false, t("empty: AWS"), pal), |ui| _ = field(ui, t("Region"), &mut s.region, false, "us-east-1", pal));
            field_pair(ui, |ui| _ = field(ui, t("Bucket"), &mut s.bucket, false, "team-files", pal), |ui| _ = field(ui, t("Folder in it (optional)"), &mut s.prefix, false, "office", pal));
            pair_fitting(ui, secret_hint, |ui| _ = field(ui, t("Access key"), &mut s.access_key, false, "", pal), |ui| _ = field(ui, t("Secret key"), &mut s.secret_key, true, secret_hint, pal));
            if !s.endpoint.trim().is_empty() {
                ui.checkbox(&mut s.path_style, t("Bucket name in the path (most stores other than AWS)"));
            }
            small(ui, t("For AWS leave the address empty; for another store write it as https://s3.example.org. Renaming or moving a folder copies every file in it, which can be slow for big folders."), pal);
        }
        MountKind::Smb => {
            let s = &mut f.smb;
            field_pair(ui, |ui| _ = field(ui, t("Server"), &mut s.server, false, "files.example.org", pal), |ui| _ = field(ui, t("Port"), &mut s.port, false, "445", pal));
            field_pair(ui, |ui| _ = field(ui, t("Share name"), &mut s.share, false, "team", pal), |ui| _ = field(ui, t("Folder in it (optional)"), &mut s.dir, false, "office", pal));
            pair_fitting(ui, secret_hint, |ui| _ = field(ui, t("Username"), &mut s.user, false, "alice", pal), |ui| _ = field(ui, t("Password"), &mut s.password, true, secret_hint, pal));
            field(ui, t("Domain or workgroup (optional)"), &mut s.domain, false, "EXAMPLE", pal);
        }
    }
    choose
}

/// Two fields side by side while the right one's hint fits in its half, else one under the other.
fn pair_fitting(ui: &mut Ui, hint: &str, left: impl FnOnce(&mut Ui), right: impl FnOnce(&mut Ui)) {
    let need = text_width(ui.painter(), hint, font(14.0)) + 28.0;
    if (ui.available_width() - 12.0) / 2.0 < need {
        left(ui);
        right(ui);
    } else {
        field_pair(ui, left, right);
    }
}

/// The buttons under the form: the main one, Cancel, and "Try it" at the right; then what trying said.
/// (main, cancel, try)
fn form_foot(ui: &mut Ui, ok: &str, icon: Option<Icon>, f: &MountFields, pal: &Pal) -> (bool, bool, bool) {
    let mut out = (enter_submits(ui), false, false);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        out.0 |= primary_button(ui, ok, icon, None).clicked();
        out.1 = soft_button(ui, t("Cancel"), None, pal, false).clicked();
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if f.trying {
                ui.spinner();
            } else {
                out.2 = soft_button(ui, t("Try it"), None, pal, false).clicked();
            }
        });
    });
    if let Some((words, bad)) = &f.tried {
        ui.add_space(4.0);
        note(ui, words, *bad, pal);
    }
    out
}

/// What "Try it" found, in words.
fn tried_words(r: Result<MountTried, String>) -> (String, bool) {
    match r {
        Ok(found) if found.works && found.things == 0 => (t("Works: the top folder is empty.").to_string(), false),
        Ok(found) if found.works => (tn(found.things as usize, "Works: 1 thing in the top folder.", "Works: {n} things in the top folder."), false),
        Ok(found) => (found.problem, true),
        Err(e) => (e, true),
    }
}

impl FileflopApp {
    /// Sends "Try it" for the new form (`id` empty) or for the storage being changed.
    fn try_mount(&mut self, id: String, mount: NewMount) {
        let editing = !id.is_empty();
        let body = MountTry { id: id.clone(), mount };
        self.post("/api/mount-try", &body, move |app, r: Result<MountTried, String>| {
            let f = if editing { app.forms.mount_edit.as_mut().filter(|e| e.id == id).map(|e| &mut e.fields) } else { Some(&mut app.forms.new_mount) };
            if let Some(f) = f {
                f.trying = false;
                f.tried = Some(tried_words(r));
            }
        });
    }

    /// The form to add external storage, open after "New external storage".
    pub(super) fn add_mount_card(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let admin = self.is_admin();
        card(ui, &pal, |ui| {
            ui.set_min_width(ui.available_width());
            if draw_fields(ui, &mut self.forms.new_mount, admin, None, &pal) {
                self.open_mount_folder_chooser();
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
            let (ok, cancel, try_it) = form_foot(ui, t("Add external storage"), Some(Icon::Plus), &self.forms.new_mount, &pal);
            if cancel {
                self.forms.adding = None;
                self.forms.place_error = None;
                self.forms.new_mount.forget_secrets();
                self.forms.new_mount.tried = None;
            }
            let fo = &self.forms;
            let who = fo.mount_who;
            let n = fo.new_mount.to_send(
                admin && fo.mount_encrypt,
                // (For groups, each group says; the mount itself stays view only, should it be for everyone later.)
                fo.mount_writable && !(admin && who == "groups"),
                admin && who == "everyone",
                admin && who == "groups",
                if admin && who == "groups" { fo.groups.new_mount_groups.clone() } else { Vec::new() },
            );
            if try_it {
                self.forms.new_mount.trying = true;
                self.forms.new_mount.tried = None;
                self.try_mount(String::new(), n);
            } else if ok {
                if n.kind == MountKind::Folder && n.folder.is_empty() {
                    self.forms.place_error = Some(t("Choose a folder.").into());
                } else {
                    let added = tf("{name} added", &[("name", &n.name.trim())]);
                    self.admin_op(AdminOp::AddMount(n), move |app, r| match r {
                        Ok(()) => {
                            app.toast(added);
                            let f = &mut app.forms;
                            f.new_mount = Default::default();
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

    /// Opens the form to change this storage, filled with what is kept.
    pub(super) fn start_mount_edit(&mut self, m: &MountView) {
        self.forms.mount_edit = MountEdit::of(m);
    }

    /// The form of a storage being changed, as a view of its own in place of its page.
    pub(super) fn edit_mount_view(&mut self, ui: &mut Ui, m: &MountView) {
        let pal = self.pal;
        let esc = self.esc_goes_back();
        let back = m.name.clone();
        // (Someone's own storage: whether it may be changed is in the form; shared storage's access is on its page.)
        let own = self.forms.mount_edit.as_ref().is_some_and(|e| e.own);
        let line = if own { t("Where it is and how Fileflop signs in there.") } else { t("Where it is and how Fileflop signs in there. Who sees it is set on its page.") };
        if view_head(ui, &back, t("Edit external storage"), &[], line, None, esc, &pal) {
            self.stop_mount_edit();
            return;
        }
        let admin = self.is_admin();
        let mut choose = false;
        let mut done = (false, false, false);
        super::one_card(ui, |ui| {
            card(ui, &pal, |ui| {
                ui.set_min_width(ui.available_width());
                let Some(e) = self.forms.mount_edit.as_mut() else { return };
                choose = draw_fields(ui, &mut e.fields, admin, Some(e.has_secret), &pal);
                if e.says_writable {
                    sub_caption(ui, t("Who sees it"), &pal);
                    ui.checkbox(&mut e.writable, t("Allow editing"));
                }
                if admin && e.fields.kind.is_remote() {
                    let mut on = e.encrypt;
                    ui.add_enabled(false, egui::Checkbox::new(&mut on, t("Encrypt what Fileflop puts there")));
                    small(ui, t("Not changed here: files already there are stored one way. The Encryption page switches it."), &pal);
                }
                if let Some(err) = &e.error {
                    note(ui, err, true, &pal);
                }
                ui.add_space(6.0);
                done = form_foot(ui, t("Save changes"), None, &e.fields, &pal);
            });
        });
        if choose {
            self.open_mount_folder_chooser();
        }
        let (ok, cancel, try_it) = done;
        if cancel {
            self.stop_mount_edit();
            return;
        }
        let Some(e) = self.forms.mount_edit.as_mut() else { return };
        let n = e.fields.to_send(e.encrypt, e.writable, m.everyone, m.for_groups, m.groups.clone());
        let id = e.id.clone();
        if try_it {
            e.fields.trying = true;
            e.fields.tried = None;
            self.try_mount(id, n);
        } else if ok {
            if n.kind == MountKind::Folder && n.folder.is_empty() {
                e.error = Some(t("Choose a folder.").into());
                return;
            }
            let saved = tf("{name} saved", &[("name", &n.name.trim())]);
            self.admin_op(AdminOp::EditMount { id: id.clone(), mount: n }, move |app, r| match r {
                Ok(()) => {
                    app.toast(saved);
                    app.stop_mount_edit();
                }
                Err(err) => {
                    if let Some(e) = app.forms.mount_edit.as_mut().filter(|e| e.id == id) {
                        e.error = Some(err);
                    }
                }
            });
        }
    }

    /// Leaves the form of a storage being changed; what was typed is forgotten.
    pub(super) fn stop_mount_edit(&mut self) {
        self.forms.mount_edit = None;
    }

    fn open_mount_folder_chooser(&mut self) {
        // (Empty: the server starts at the folder volumes are given at, and stays under it.)
        self.dialog = Some(crate::app::Dialog::PickFolder { section: false, list: None, error: None });
        self.pick_folder_at(String::new());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_kept_form_is_filled_without_secrets_and_sent_back_as_it_was() {
        let kept = NewMount {
            name: "Old server".into(),
            kind: MountKind::Smb,
            folder: String::new(),
            nfs_source: String::new(),
            ftp_host: String::new(),
            ftp_port: String::new(),
            ftp_user: String::new(),
            ftp_password: String::new(),
            ftp_dir: String::new(),
            s3: Default::default(),
            smb: SmbForm { server: "192.0.2.20".into(), share: "team".into(), user: "alice".into(), ..Default::default() },
            encrypt: true,
            writable: true,
            everyone: true,
            for_groups: false,
            groups: Vec::new(),
        };
        let f = MountFields::of(&kept);
        assert!(f.folder.is_none() && f.smb.password.is_empty());
        let back = f.to_send(true, true, true, false, Vec::new());
        assert_eq!(back.smb, kept.smb);
        assert_eq!((back.kind, back.encrypt, back.name.as_str()), (MountKind::Smb, true, "Old server"));
    }
}
