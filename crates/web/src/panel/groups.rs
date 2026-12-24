//! The control panel's page of groups: a list, adding one, and the form of one group (its name, who is in
//! it, whether the directory fills it, what its people may do). Also what a person may do (on their form in
//! People), who sees a shared section or a mount (on Sections), and the rights the page goes by.

use super::draft::Draft;
use crate::lang::{look, t, tf, tl, tn};
use crate::app::FileflopApp;
use crate::icons::Icon;
use crate::theme::{font, Pal};
use crate::widgets::*;
use eframe::egui::{self, RichText, Ui};
use fileflop_shared::api::{AdminOp, GroupView, Rights, SectionGroup};

pub const PAGE: super::Page = super::Page {
    id: "groups", title: tl("Groups"), line: tl("Groups of people, for giving access to shared sections and folders, and setting permissions."), icon: Icon::People, draw: FileflopApp::groups_page,
    kind: super::Kind::List,
    words: &[("", &[tl("New group"), tl("Permissions"), tl("Storage quota"), tl("Upload files, make new folders"), tl("Download files and folders"), tl("Create sharing links"), tl("Share folders with people and groups"), tl("Use the Scratchpad"), tl("Delete permanently and empty the trash"), tl("Who is in it"), tl("Synced at sign-in"), tl("Rename"), tl("Delete group"), tl("Limits")])],
    env: &[],
    tag: None,
    unsaved: Some(super::Unsaved { dirty: FileflopApp::groups_dirty, failed: FileflopApp::groups_failed, save: FileflopApp::save_groups, discard: FileflopApp::discard_groups }),
};

/// The rule, said where rights are changed.
pub const RULE: &str = tl("The strictest setting wins: a permission switched off for the person or for any of their groups is off. The smallest storage quota of the person and their groups counts; with none, the quota for everyone's files on the Users page. Admins have every permission and no quota.");

/// The Groups page's own state, and what is being typed about rights and sections elsewhere.
#[derive(Default)]
pub struct GroupsForm {
    pub new_name: String,
    pub error: Option<String>,
    /// The group whose form is open.
    pub open: Option<String>,
    /// A group just made, whose page opens once the list has it.
    pub open_named: Option<String>,
    /// The name and the people of groups as typed, kept until saved or discarded (also of groups left).
    pub drafts: Vec<GroupDraft>,
    /// Rights of people and groups as typed, kept the same way.
    pub rights: Vec<RightsDraft>,
    /// Who sees a section or a mount, as chosen on its page and not saved yet.
    pub access: Vec<AccessDraft>,
    /// A new section only for the groups chosen.
    pub new_section_groups_only: bool,
    pub new_section_groups: Vec<SectionGroup>,
    /// The groups of a new mount for chosen groups.
    pub new_mount_groups: Vec<SectionGroup>,
}

/// A group's name and its people as typed.
pub struct GroupDraft {
    pub id: String,
    pub rename: String,
    /// Who is ticked, in no order.
    pub members: Vec<String>,
    pub error: Option<String>,
    saved: Option<(String, Vec<String>)>,
}

impl GroupDraft {
    fn new(id: &str) -> GroupDraft {
        GroupDraft { id: id.to_string(), rename: String::new(), members: Vec::new(), error: None, saved: None }
    }
    fn of(g: &GroupView) -> (String, Vec<String>) {
        let mut m = g.members.clone();
        m.sort();
        (g.name.clone(), m)
    }
}

impl Draft for GroupDraft {
    type Snap = (String, Vec<String>);
    fn snap(&self) -> (String, Vec<String>) {
        let mut m = self.members.clone();
        m.sort();
        (self.rename.clone(), m)
    }
    fn put(&mut self, s: (String, Vec<String>)) {
        (self.rename, self.members) = s;
    }
    fn saved(&self) -> Option<&(String, Vec<String>)> {
        self.saved.as_ref()
    }
    fn set_saved(&mut self, s: (String, Vec<String>)) {
        self.saved = Some(s);
    }
}

/// Who sees a section or a mount, as chosen: only chosen groups (else everyone), and each group's way in.
pub struct AccessDraft {
    pub id: String,
    pub groups_only: bool,
    pub chosen: Vec<SectionGroup>,
    pub error: Option<String>,
    saved: Option<AccessSnap>,
}

/// Only for groups, and each group with whether it may edit, in the groups' order.
pub type AccessSnap = (bool, Vec<(String, bool)>);

impl AccessDraft {
    pub fn snap_of(everyone: bool, groups: &[SectionGroup]) -> AccessSnap {
        let mut g: Vec<(String, bool)> = groups.iter().map(|g| (g.id.clone(), g.writable)).collect();
        g.sort();
        (!everyone, g)
    }
}

impl Draft for AccessDraft {
    type Snap = AccessSnap;
    fn snap(&self) -> AccessSnap {
        let mut g: Vec<(String, bool)> = self.chosen.iter().map(|g| (g.id.clone(), g.writable)).collect();
        g.sort();
        (self.groups_only, g)
    }
    fn put(&mut self, s: AccessSnap) {
        self.groups_only = s.0;
        self.chosen = s.1.into_iter().map(|(id, writable)| SectionGroup { id, writable }).collect();
    }
    fn saved(&self) -> Option<&AccessSnap> {
        self.saved.as_ref()
    }
    fn set_saved(&mut self, s: AccessSnap) {
        self.saved = Some(s);
    }
}

/// Rights of a person or a group as typed, not saved yet.
pub struct RightsDraft {
    pub id: String,
    pub rights: Rights,
    pub space: String,
    /// The quota is typed in GB (else in MB).
    pub gb: bool,
    pub error: Option<String>,
    saved: Option<(Rights, String, bool)>,
}

impl Draft for RightsDraft {
    /// The rights without the quota, and the quota as typed.
    type Snap = (Rights, String, bool);
    fn snap(&self) -> (Rights, String, bool) {
        (Rights { space_mb: 0, ..self.rights.clone() }, self.space.clone(), self.gb)
    }
    fn put(&mut self, s: (Rights, String, bool)) {
        (self.rights, self.space, self.gb) = s;
    }
    fn saved(&self) -> Option<&(Rights, String, bool)> {
        self.saved.as_ref()
    }
    fn set_saved(&mut self, s: (Rights, String, bool)) {
        self.saved = Some(s);
    }
}

/// A quota as typed, in MB: a whole number of MB, or GB with up to a few decimals ("1.5" is 1500 MB). A GB is
/// 1000 MB, as the server counts and shows sizes (1 MB = 1,000,000 bytes).
/// Empty: no limit (0). None: not a number, or less than 1 MB.
pub fn quota_mb(typed: &str, gb: bool) -> Option<u64> {
    let t = typed.trim().replace(',', ".");
    if t.is_empty() {
        return Some(0);
    }
    if !gb {
        return t.parse::<u64>().ok();
    }
    let n = t.parse::<f64>().ok()?;
    let mb = (n * 1000.0).round();
    (n.is_finite() && mb >= 1.0 && mb < 1e12).then_some(mb as u64)
}

/// A quota of so many MB as it is shown in the field: in GB when that is a round number of them.
pub fn quota_typed(mb: u64) -> (String, bool) {
    if mb == 0 {
        // (Nothing set yet: GB, the unit quotas are mostly given in.)
        (String::new(), true)
    } else if mb % 1000 == 0 {
        ((mb / 1000).to_string(), true)
    } else {
        (mb.to_string(), false)
    }
}

impl RightsDraft {
    fn snap_of(r: &Rights) -> (Rights, String, bool) {
        let (space, gb) = quota_typed(r.space_mb);
        (Rights { space_mb: 0, ..r.clone() }, space, gb)
    }
    /// What to send: the rights with the quota typed. None, with the reason, when it isn't a quota.
    fn to_send(&mut self) -> Option<Rights> {
        match quota_mb(&self.space, self.gb) {
            Some(mb) => Some(Rights { space_mb: mb, ..self.rights.clone() }),
            None => {
                self.error = Some(if self.gb { t("Enter a number of GB (like 20 or 1.5), or leave it empty.") } else { t("Enter a whole number of MB, or leave it empty.") }.into());
                None
            }
        }
    }
}

impl GroupsForm {
    /// The rights typed for a person or a group, made from what the server has when there are none yet.
    pub fn rights_of(&mut self, id: &str, current: &Rights) -> &mut RightsDraft {
        let i = match self.rights.iter().position(|d| d.id == id) {
            Some(i) => i,
            None => {
                let (rights, space, gb) = RightsDraft::snap_of(current);
                self.rights.push(RightsDraft { id: id.to_string(), rights, space, gb, error: None, saved: None });
                self.rights.len() - 1
            }
        };
        let d = &mut self.rights[i];
        d.load(RightsDraft::snap_of(current));
        d
    }

    /// The name and people typed for a group.
    pub fn draft_of(&mut self, g: &GroupView) -> &mut GroupDraft {
        let i = match self.drafts.iter().position(|d| d.id == g.id) {
            Some(i) => i,
            None => {
                self.drafts.push(GroupDraft::new(&g.id));
                self.drafts.len() - 1
            }
        };
        let d = &mut self.drafts[i];
        d.load(GroupDraft::of(g));
        d
    }

    /// Who sees a section or a mount as chosen, made from what the server has when nothing is chosen yet.
    pub fn access_of(&mut self, id: &str, everyone: bool, groups: &[SectionGroup]) -> &mut AccessDraft {
        let i = match self.access.iter().position(|d| d.id == id) {
            Some(i) => i,
            None => {
                self.access.push(AccessDraft { id: id.to_string(), groups_only: false, chosen: Vec::new(), error: None, saved: None });
                self.access.len() - 1
            }
        };
        let d = &mut self.access[i];
        d.load(AccessDraft::snap_of(everyone, groups));
        d
    }

    /// Rights of this one are typed and not saved.
    pub fn rights_dirty(&self, id: &str) -> bool {
        self.rights.iter().any(|d| d.id == id && d.dirty())
    }
}

/// The columns of the table of groups, and which go first when the room is short.
const GROUP_COLS: [TableCol; 3] = [TableCol { label: tl("People"), width: 100.0, grow: false }, TableCol { label: tl("Who is in it"), width: 150.0, grow: false }, TableCol { label: tl("Limits"), width: 200.0, grow: true }];
const GROUP_DROP: [usize; 3] = [1, 2, 0];

fn upper(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

/// What a right is called on the page.
const RIGHTS: [(&str, &str); 6] = [
    ("upload", tl("Upload files, make new folders, save pads as files")),
    ("download", tl("Download files and folders (viewing them still works)")),
    ("links", tl("Create sharing links (needs Download)")),
    ("share", tl("Share folders with people and groups")),
    ("pad", tl("Use the Scratchpad")),
    ("empty_trash", tl("Delete permanently and empty the trash")),
];

fn right_mut<'a>(r: &'a mut Rights, key: &str) -> &'a mut bool {
    match key {
        "upload" => &mut r.upload,
        "download" => &mut r.download,
        "links" => &mut r.links,
        "share" => &mut r.share,
        "pad" => &mut r.pad,
        _ => &mut r.empty_trash,
    }
}

/// The rights switched off, in a few words: "no upload, no Scratchpad, 500 MB".
pub fn rights_words(r: &Rights) -> String {
    let mut off = Vec::new();
    for (on, word) in [(r.upload, t("no upload")), (r.download, t("no download")), (r.links, t("no links")), (r.share, t("no sharing")), (r.pad, t("no Scratchpad")), (r.empty_trash, t("no emptying the trash"))] {
        if !on {
            off.push(word.to_string());
        }
    }
    if r.space_mb > 0 {
        let (n, gb) = quota_typed(r.space_mb);
        off.push(tf("at most {size}", &[("size", &format!("{n} {}", if gb { "GB" } else { "MB" }))]));
    }
    off.join(", ")
}

/// Who sees a section (`mount` false) or a mount for everyone or groups, in a few words.
pub fn access_words(everyone: bool, writable: bool, groups: &[SectionGroup], all: &[GroupView], mount: bool) -> String {
    if everyone {
        return (match (writable, mount) {
            (true, _) => t("everyone can edit"),
            (false, _) => t("everyone can view"),
        })
        .into();
    }
    if groups.is_empty() {
        return t("admins only").into();
    }
    let names: Vec<String> = groups.iter().filter_map(|sg| all.iter().find(|g| g.id == sg.id).map(|g| if sg.writable { tf("{group} can edit", &[("group", &g.name)]) } else { tf("{group} can view", &[("group", &g.name)]) })).collect();
    names.join(", ")
}

impl FileflopApp {
    /// What the signed-in person may do, as the server said (it checks again at every request).
    pub fn may(&self) -> Rights {
        self.state.as_ref().map(|s| s.rights.clone()).unwrap_or_default()
    }

    fn groups_page(&mut self, ui: &mut Ui) {
        if self.forms.adding == Some("groups") {
            return self.new_group_view(ui);
        }
        if let Some(name) = self.forms.groups.open_named.clone() {
            if let Some(g) = self.admin.groups.iter().find(|g| g.name == name) {
                self.forms.groups.open = Some(g.id.clone());
                self.forms.groups.open_named = None;
            }
        }
        if let Some(id) = self.forms.groups.open.clone() {
            match self.admin.groups.iter().find(|g| g.id == id).cloned() {
                Some(g) => return self.group_page(ui, &g),
                None => self.forms.groups.open = None,
            }
        }
        let pal = self.pal;
        let mut open = None;
        card(ui, &pal, |ui| {
            ui.set_min_width(ui.available_width());
            let n = self.admin.groups.len();
            if n == 0 {
                if empty_state(ui, PAGE.icon, t("No groups yet"), t("Give a group shared sections and storage, or switch permissions off for all its people."), Some(t("New group")), &pal) {
                    self.forms.adding = Some("groups");
                    self.forms.groups.error = None;
                }
                return;
            }
            if list_head(ui, &tn(n, "1 group", "{n} groups"), Some(t("New group")), &pal) {
                self.forms.adding = Some("groups");
                self.forms.groups.error = None;
            }
            let mut groups = self.admin.groups.clone();
            groups.sort_by_key(|g| g.name.to_lowercase());
            let cols = GROUP_COLS.map(|c| TableCol { label: look(c.label), ..c });
            let fit = fit_table(ui.available_width(), 40.0, 36.0, 200.0, &cols, &GROUP_DROP);
            table_head(ui, &fit, t("Name"), &cols, &pal);
            ui.spacing_mut().item_spacing.y = 2.0;
            for g in groups {
                let n = g.members.len();
                let off = rights_words(&g.rights);
                let cells = [
                    (tn(n, "1 person", "{n} people"), pal.subtle, false),
                    ((if g.directory { t("Synced at sign-in") } else { t("Chosen here") }).to_string(), pal.subtle, false),
                    (if off.is_empty() { "—".to_string() } else { upper(&off) }, pal.subtle, false),
                ];
                // (Dropped, a cell says its own words: "chosen here" and no "—".)
                let cells: Vec<(String, egui::Color32, bool)> = cells.into_iter().enumerate().map(|(i, c)| if fit.cols[i].is_none() && (c.0 == "—" || i == 1) { (if i == 1 && g.directory { t("synced at sign-in").into() } else { String::new() }, c.1, c.2) } else { c }).collect();
                let row = RowLook { mark: RowMark::Icon(Icon::People), name: &g.name, off: false, tags: &[], second: "", cells: &cells };
                if list_row(ui, &fit, &row, true, &pal).clicked() {
                    open = Some(g.id.clone());
                }
            }
        });
        if let Some(id) = open {
            self.forms.groups.open = Some(id);
            self.forms.groups.error = None;
            self.forms.renaming = None;
        }
    }

    /// The form of a new group, as a view of its own; once made, the group's page opens.
    fn new_group_view(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let esc = self.esc_goes_back();
        if view_head(ui, t("Groups"), t("New group"), &[], t("People together, to give them sections and storage, or to limit what they may do."), None, esc, &pal) {
            self.forms.adding = None;
            self.forms.groups.error = None;
            return;
        }
        super::one_card(ui, |ui| self.add_group_card(ui));
    }

    /// The form to add a group.
    fn add_group_card(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        card(ui, &pal, |ui| {
            ui.set_min_width(ui.available_width());
            field(ui, t("Name"), &mut self.forms.groups.new_name, false, t("Designers"), &pal);
            small(ui, t("To sync it from LDAP or OIDC, give it the same name as the group there."), &pal);
            if let Some(e) = &self.forms.groups.error {
                note(ui, e, true, &pal);
            }
            ui.add_space(6.0);
            let (ok, cancel) = form_buttons(ui, t("Create group"), &pal);
            if cancel {
                self.forms.adding = None;
                self.forms.groups.error = None;
            }
            if ok {
                let name = self.forms.groups.new_name.trim().to_string();
                self.admin_op(AdminOp::AddGroup { name: name.clone() }, move |app, r| match r {
                    Ok(()) => {
                        app.forms.groups.new_name.clear();
                        app.forms.groups.error = None;
                        app.forms.adding = None;
                        // (The next thing is nearly always its people: its page opens.)
                        if let Some(g) = app.admin.groups.iter().find(|g| g.name == name) {
                            app.forms.groups.open = Some(g.id.clone());
                        } else {
                            app.forms.groups.open_named = Some(name);
                        }
                    }
                    Err(e) => app.forms.groups.error = Some(e),
                });
            }
        });
    }

    fn group_page(&mut self, ui: &mut Ui, g: &GroupView) {
        let pal = self.pal;
        let mut ops: Vec<AdminOp> = Vec::new();
        let protected = g.audit_log && self.user.as_ref().is_some_and(|u| u.maintainer);
        let n = g.members.len();
        let mut line = vec![tn(n, "1 person", "{n} people"), (if g.directory { t("synced at sign-in") } else { t("chosen here") }).to_string()];
        let off = rights_words(&g.rights);
        if !off.is_empty() {
            line.push(off);
        }
        if self.place_head(ui, t("Groups"), &g.id, &g.name, &[], &line.join(" · "), super::sections::Renamed::Group, !protected) {
            self.forms.groups.open = None;
            self.forms.renaming = None;
            return;
        }
        // Who is in it; beside it what its people may do.
        super::panel_cards(
            ui,
            self,
            |app, ui| {
                card(ui, &pal, |ui| {
                    ui.set_min_width(ui.available_width());
                    if protected {
                        small(ui, t("Only admins can change audit group membership."), &pal);
                        ui.disable();
                    }
                    caption(ui, t("People in this group"), &pal);
                    ui.add_space(4.0);
                    // Who is in it: a switch of two (it saves at once), not a box of a form.
                    ui.horizontal(|ui| {
                        ui.set_min_height(32.0);
                        ui.label(RichText::new(t("Who is in it")).font(font(14.5)).color(pal.text));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let now = if g.directory { "synced" } else { "chosen" };
                            if let Some(pick) = segmented_line(ui, &[("chosen", t("Chosen here")), ("synced", t("Synced at sign-in"))], now, &pal) {
                                if pick != now {
                                    ops.push(AdminOp::SetGroupDirectory { id: g.id.clone(), directory: pick == "synced" });
                                }
                            }
                        });
                    });
                    small(ui, if g.directory { t("Membership follows the group of the same name there. Changes made here last until the person's next sign-in.") } else { t("Only the people ticked here are in it.") }, &pal);
                    ui.add_space(4.0);
                    // (Someone waiting for approval is offered nowhere until approved.)
                    let members = app.forms.groups.draft_of(g).members.clone();
                    let mut people: Vec<_> = app.admin.users.iter().filter(|u| !u.waiting || members.contains(&u.id)).cloned().collect();
                    people.sort_by_key(|u| u.shown_name().to_lowercase());
                    ui.spacing_mut().item_spacing.y = 1.0;
                    let d = app.forms.groups.draft_of(g);
                    for u in &people {
                        let on = d.members.contains(&u.id);
                        let right = if u.maintainer { t("Maintainer").to_string() } else if u.admin { t("admin").to_string() } else if !u.shown_name().eq_ignore_ascii_case(&u.name) { u.name.clone() } else { String::new() };
                        if tick_row(ui, u.shown_name(), &right, on, &pal) {
                            if on {
                                d.members.retain(|m| *m != u.id);
                            } else {
                                d.members.push(u.id.clone());
                            }
                        }
                    }
                    if let Some(e) = &d.error {
                        note(ui, e, true, &pal);
                    }
                    ui.add_space(6.0);
                    ui.spacing_mut().item_spacing.y = 6.0;
                    let changed = d.snap().1 != GroupDraft::of(g).1;
                    if ui.add_enabled_ui(changed, |ui| primary_button(ui, t("Save"), None, None)).inner.clicked() {
                        app.save_members(&g.id);
                    }
                });
            },
            |app, ui| {
                app.rights_card(ui, &g.id, true, &g.rights, t("Permissions"), "");
                app.audit_grant(ui, &g.id, true, g.audit_log);
            },
        );
        // (Last, alone at the right under a line, so it isn't pressed in passing; what it means is asked.)
        if !protected && view_end(ui, t("Delete group"), None, &pal) {
            self.dialog = Some(crate::app::Dialog::RemoveGroup { id: g.id.clone(), name: g.name.clone() });
        }

        for op in ops {
            self.admin_op(op, |app, r| {
                if let Err(e) = r {
                    app.oops(e);
                }
            });
        }
    }

    /// The rights of a person (`group` false) or a group, to switch on and off. `more`: a line about where
    /// else rights come from.
    pub fn rights_card(&mut self, ui: &mut Ui, id: &str, group: bool, current: &Rights, heading: &str, more: &str) {
        let pal = self.pal;
        self.forms.groups.rights_of(id, current);
        let mut save = false;
        card(ui, &pal, |ui| {
            ui.set_min_width(ui.available_width());
            caption(ui, heading, &pal);
            small(ui, look(RULE), &pal);
            if !more.is_empty() {
                small(ui, more, &pal);
            }
            ui.add_space(4.0);
            let d = self.forms.groups.rights_of(id, current);
            for (key, label) in RIGHTS {
                ui.checkbox(right_mut(&mut d.rights, key), look(label));
            }
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new(t("Storage quota")).font(font(13.0)).color(pal.text));
                ui.add(egui::TextEdit::singleline(&mut d.space).hint_text(t("no limit")).desired_width(90.0).font(font(13.5)).margin(egui::Margin::symmetric(8, 5)));
                // (The number stays as typed when the unit changes: "500" MB becomes "500" GB only by choosing so.)
                if let Some(unit) = segmented_line(ui, &[("mb", "MB"), ("gb", "GB")], if d.gb { "gb" } else { "mb" }, &pal) {
                    d.gb = unit == "gb";
                }
            });
            small(ui, t("Empty means no limit. Uploads, copies and unzips past it are refused. The trash counts too."), &pal);
            if let Some(e) = &d.error {
                note(ui, e, true, &pal);
            }
            ui.add_space(6.0);
            if ui.add_enabled_ui(d.dirty(), |ui| primary_button(ui, t("Save"), None, None)).inner.clicked() {
                save = true;
            }
        });
        if save {
            self.save_rights(id, group);
        }
    }

    /// Sends the rights typed for a person or a group.
    pub fn save_rights(&mut self, id: &str, group: bool) {
        let Some(d) = self.forms.groups.rights.iter_mut().find(|d| d.id == id) else { return };
        let Some(rights) = d.to_send() else { return };
        let sent = d.snap();
        let id = id.to_string();
        let key = id.clone();
        self.admin_op(AdminOp::SetRights { id, group, rights }, move |app, r| {
            let d = app.forms.groups.rights.iter_mut().find(|d| d.id == key);
            match (r, d) {
                (Ok(()), Some(d)) => {
                    d.sent(sent, "");
                    d.error = None;
                    app.toast(t("Saved"));
                }
                (Ok(()), None) => app.toast(t("Saved")),
                (Err(e), Some(d)) => d.error = Some(e),
                (Err(e), None) => app.oops(e),
            }
        });
    }

    /// Deletes a group (asked first in `Dialog::RemoveGroup`); its page closes once it is gone.
    pub fn remove_group(&mut self, id: String) {
        let key = id.clone();
        self.admin_op(AdminOp::RemoveGroup { id }, move |app, r| match r {
            Ok(()) => {
                if app.forms.groups.open.as_deref() == Some(key.as_str()) {
                    app.forms.groups.open = None;
                }
                app.forms.groups.drafts.retain(|d| d.id != key);
            }
            Err(e) => app.oops(e),
        });
    }

    fn save_members(&mut self, id: &str) {
        let Some(d) = self.forms.groups.drafts.iter().find(|d| d.id == id) else { return };
        let members = d.members.clone();
        let key = id.to_string();
        self.admin_op(AdminOp::SetMembers { id: id.to_string(), members: members.clone() }, move |app, r| {
            let Some(d) = app.forms.groups.drafts.iter_mut().find(|d| d.id == key) else { return };
            match r {
                Ok(()) => {
                    d.error = None;
                    if let Some((n, _)) = d.saved.clone() {
                        let mut m = members;
                        m.sort();
                        d.set_saved((n, m));
                    }
                }
                Err(e) => d.error = Some(e),
            }
        });
    }

    /// Something typed for a group isn't saved: its name, its people, its rights.
    fn groups_dirty(&self) -> bool {
        let ids: Vec<&str> = self.admin.groups.iter().map(|g| g.id.as_str()).collect();
        self.forms.groups.drafts.iter().any(|d| ids.contains(&d.id.as_str()) && d.dirty()) || self.forms.groups.rights.iter().any(|d| ids.contains(&d.id.as_str()) && d.dirty())
    }

    fn groups_failed(&self) -> bool {
        let ids: Vec<&str> = self.admin.groups.iter().map(|g| g.id.as_str()).collect();
        self.forms.groups.drafts.iter().any(|d| ids.contains(&d.id.as_str()) && d.dirty() && d.error.is_some()) || self.forms.groups.rights.iter().any(|d| ids.contains(&d.id.as_str()) && d.dirty() && d.error.is_some())
    }

    /// Saves every group typed for: the name, the people, the rights, each if changed.
    fn save_groups(&mut self) {
        for g in self.admin.groups.clone() {
            let Some(d) = self.forms.groups.drafts.iter().find(|d| d.id == g.id) else { continue };
            let (_, members) = d.snap();
            let (_, was_members) = GroupDraft::of(&g);
            if members != was_members {
                self.save_members(&g.id);
            }
        }
        for g in self.admin.groups.clone() {
            if self.forms.groups.rights_dirty(&g.id) {
                self.save_rights(&g.id, true);
            }
        }
    }

    fn discard_groups(&mut self) {
        let ids: Vec<String> = self.admin.groups.iter().map(|g| g.id.clone()).collect();
        for d in self.forms.groups.drafts.iter_mut().filter(|d| ids.contains(&d.id)) {
            d.discard();
            d.error = None;
        }
        for d in self.forms.groups.rights.iter_mut().filter(|d| ids.contains(&d.id)) {
            d.discard();
            d.error = None;
        }
    }

    /// Who sees a section or a mount: everyone, or groups each to look or to change.
    pub fn access_editor(ui: &mut Ui, pal: &Pal, groups: &[GroupView], groups_only: &mut bool, chosen: &mut Vec<SectionGroup>) {
        if let Some(pick) = segmented(ui, &[("everyone", t("Everyone")), ("groups", t("Chosen groups"))], if *groups_only { "groups" } else { "everyone" }, pal) {
            *groups_only = pick == "groups";
        }
        if *groups_only {
            Self::group_rows(ui, pal, groups, chosen);
        }
    }

    /// The groups to choose, each "No", "Look" or "Change" (a section's or a mount's).
    pub fn group_rows(ui: &mut Ui, pal: &Pal, groups: &[GroupView], chosen: &mut Vec<SectionGroup>) {
        if groups.is_empty() {
            small(ui, t("No groups yet: create them under Groups. Until then only admins see it."), pal);
            return;
        }
        let mut list = groups.to_vec();
        list.sort_by_key(|g| g.name.to_lowercase());
        for g in list {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let now = chosen.iter().find(|c| c.id == g.id).map(|c| if c.writable { "change" } else { "look" }).unwrap_or("none");
                if let Some(pick) = segmented(ui, &[("none", t("No access")), ("look", t("Can view")), ("change", t("Can edit"))], now, pal) {
                    chosen.retain(|c| c.id != g.id);
                    if pick != "none" {
                        chosen.push(SectionGroup { id: g.id.clone(), writable: pick == "change" });
                    }
                }
                ui.add(egui::Label::new(RichText::new(&g.name).font(font(13.5)).color(pal.text)).truncate());
            });
        }
        small(ui, t("Only these groups see it. Admins always do."), pal);
    }

    pub fn audit_grant(&mut self, ui: &mut Ui, id: &str, group: bool, mut allow: bool) {
        if !self.user.as_ref().is_some_and(|u| u.admin && !u.maintainer) {
            return;
        }
        let pal = self.pal;
        ui.add_space(10.0);
        card(ui, &pal, |ui| {
            ui.set_min_width(ui.available_width());
            caption(ui, t("Audit log"), &pal);
            if ui.checkbox(&mut allow, t("Allow viewing the audit log")).changed() {
                self.admin_op(AdminOp::SetAuditLog { id: id.into(), group, allow }, |app, result| match result {
                    Ok(()) => app.toast(t("Saved")),
                    Err(e) => app.oops(e),
                });
            }
        });
    }

    /// The rights card on a person's form, with the groups they are in.
    pub fn person_rights(&mut self, ui: &mut Ui, id: &str, admin: bool, current: &Rights) {
        if admin {
            let pal = self.pal;
            card(ui, &pal, |ui| {
                ui.set_min_width(ui.available_width());
                caption(ui, t("Permissions"), &pal);
                if self.admin.users.iter().any(|u| u.id == id && u.maintainer) {
                    small(ui, t("Maintainers manage Fileflop and use shared sections as members. Admin takes priority."), &pal);
                } else {
                    small(ui, t("Admins have every permission; storage quotas don't apply to them."), &pal);
                }
            });
            return;
        }
        let groups: Vec<String> = self
            .admin
            .groups
            .iter()
            .filter(|g| g.members.iter().any(|m| m == id))
            .map(|g| {
                let off = rights_words(&g.rights);
                if off.is_empty() {
                    g.name.clone()
                } else {
                    format!("{} ({off})", g.name)
                }
            })
            .collect();
        let more = if groups.is_empty() { t("In no group.").to_string() } else { tf("In: {groups}.", &[("groups", &groups.join("; "))]) };
        self.rights_card(ui, id, false, current, t("Permissions"), &more);
    }
}

#[cfg(test)]
mod access_tests {
    use super::*;

    #[test]
    fn who_sees_a_place_is_kept_as_chosen_until_saved() {
        let mut f = GroupsForm::default();
        let staff = SectionGroup { id: "g2".into(), writable: false };
        let design = SectionGroup { id: "g1".into(), writable: true };
        let d = f.access_of("s1", false, &[staff.clone(), design.clone()]);
        assert!(d.groups_only && !d.dirty());
        // The order the groups come in says nothing.
        let d = f.access_of("s1", false, &[design.clone(), staff.clone()]);
        assert!(!d.dirty());
        d.chosen.retain(|g| g.id != "g2");
        assert!(d.dirty());
        // Asked again (another page opened and left): the choice stays.
        let d = f.access_of("s1", false, &[staff.clone(), design.clone()]);
        assert_eq!(d.chosen.len(), 1);
        assert!(d.dirty());
        d.discard();
        assert_eq!(d.chosen.len(), 2);
        // To everyone: no groups are sent, and that is a change.
        d.groups_only = false;
        assert!(d.dirty());
        assert!(f.rights_dirty("s1") == false, "rights are apart");
    }
}

#[cfg(test)]
mod quota_tests {
    use super::{quota_mb, quota_typed};

    #[test]
    fn a_quota_is_typed_in_mb_or_gb_and_kept_in_mb() {
        assert_eq!(quota_mb("", true), Some(0));
        assert_eq!(quota_mb(" 500 ", false), Some(500));
        assert_eq!(quota_mb("20", true), Some(20000));
        assert_eq!(quota_mb("1.5", true), Some(1500));
        assert_eq!(quota_mb("1,5", true), Some(1500));
        for no in ["1.5", "-3", "lots"] {
            assert_eq!(quota_mb(no, false), None, "{no}");
        }
        for no in ["-1", "0", "0.0001", "lots", "inf"] {
            assert_eq!(quota_mb(no, true), None, "{no}");
        }
        assert_eq!(quota_typed(0), (String::new(), true));
        assert_eq!(quota_typed(500), ("500".into(), false));
        assert_eq!(quota_typed(20000), ("20".into(), true));
        assert_eq!(quota_typed(1536), ("1536".into(), false));
        // (One kept before a GB was 1000 MB here shows as the MB it is.)
        assert_eq!(quota_typed(20480), ("20480".into(), false));
    }
}
