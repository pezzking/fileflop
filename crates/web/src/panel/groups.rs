//! The control panel's page of groups: a list, adding one, and the form of one group (its name, who is in
//! it, whether the directory fills it, what its people may do). Also what a person may do (on their form in
//! People), who sees a shared section or a mount (on Sections), and the rights the page goes by.

use crate::app::FileflopApp;
use crate::icons::{self, Icon};
use crate::theme::{font, Pal};
use crate::widgets::*;
use eframe::egui::{self, Rect, RichText, Sense, Ui};
use fileflop_shared::api::{AdminOp, GroupView, Rights, SectionGroup};

pub const PAGE: super::Page = super::Page {
    id: "groups", title: "Groups", line: "Groups of people, for giving access to shared sections and folders, and setting permissions.", icon: Icon::People, draw: FileflopApp::groups_page,
    kind: super::Kind::List,
    words: &[("", &["New group", "Permissions", "Storage quota", "Upload files, make new folders", "Download files and folders", "Create sharing links", "Share folders with people and groups", "Use the Scratchpad", "Delete permanently and empty the trash", "Who is in it", "Synced at sign-in", "Rename", "Delete group"])],
    env: &[],
    tag: None,
};

/// The rule, said where rights are changed.
pub const RULE: &str = "The strictest setting wins: a permission switched off for the person or for any of their groups is off. The smallest storage quota counts. Admins have every permission.";

/// The Groups page's own state, and what is being typed about rights and sections elsewhere.
#[derive(Default)]
pub struct GroupsForm {
    pub new_name: String,
    pub error: Option<String>,
    /// The group whose form is open.
    pub open: Option<String>,
    pub rename: String,
    /// Who is ticked in the open group, not saved yet.
    pub members: Vec<String>,
    /// "Remove" was pressed once: asks again.
    pub removing: bool,
    pub rights: Option<RightsDraft>,
    /// The section or mount whose "who sees it" is being changed: only for groups, and the groups.
    pub section: Option<(String, bool, Vec<SectionGroup>)>,
    /// A new section only for the groups chosen.
    pub new_section_groups_only: bool,
    pub new_section_groups: Vec<SectionGroup>,
    /// The groups of a new mount for chosen groups.
    pub new_mount_groups: Vec<SectionGroup>,
}

/// Rights of a person or a group as typed, not saved yet.
pub struct RightsDraft {
    pub id: String,
    pub rights: Rights,
    pub space: String,
    /// The quota is typed in GB (else in MB).
    pub gb: bool,
    pub error: Option<String>,
}

/// A quota as typed, in MB: a whole number of MB, or GB with up to a few decimals ("1.5" is 1536 MB).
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
    let mb = (n * 1024.0).round();
    (n.is_finite() && mb >= 1.0 && mb < 1e12).then_some(mb as u64)
}

/// A quota of so many MB as it is shown in the field: in GB when that is a round number of them.
pub fn quota_typed(mb: u64) -> (String, bool) {
    if mb == 0 {
        // (Nothing set yet: GB, the unit quotas are mostly given in.)
        (String::new(), true)
    } else if mb % 1024 == 0 {
        ((mb / 1024).to_string(), true)
    } else {
        (mb.to_string(), false)
    }
}

impl RightsDraft {
    fn of(id: &str, r: &Rights) -> RightsDraft {
        let (space, gb) = quota_typed(r.space_mb);
        RightsDraft { id: id.to_string(), rights: r.clone(), space, gb, error: None }
    }
}

/// What a right is called on the page.
const RIGHTS: [(&str, &str); 6] = [
    ("upload", "Upload files, make new folders, save pads as files"),
    ("download", "Download files and folders (viewing them still works)"),
    ("links", "Create sharing links (needs Download)"),
    ("share", "Share folders with people and groups"),
    ("pad", "Use the Scratchpad"),
    ("empty_trash", "Delete permanently and empty the trash"),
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
    for (on, word) in [(r.upload, "no upload"), (r.download, "no download"), (r.links, "no links"), (r.share, "no sharing"), (r.pad, "no Scratchpad"), (r.empty_trash, "no emptying the trash")] {
        if !on {
            off.push(word.to_string());
        }
    }
    if r.space_mb > 0 {
        let (n, gb) = quota_typed(r.space_mb);
        off.push(format!("at most {n} {}", if gb { "GB" } else { "MB" }));
    }
    off.join(", ")
}

/// Who sees a section (`mount` false) or a mount for everyone or groups, in a few words.
pub fn access_words(everyone: bool, writable: bool, groups: &[SectionGroup], all: &[GroupView], mount: bool) -> String {
    if everyone {
        return (match (writable, mount) {
            (true, _) => "everyone can edit",
            (false, _) => "everyone can view",
        })
        .into();
    }
    if groups.is_empty() {
        return "admins only".into();
    }
    let names: Vec<String> = groups.iter().filter_map(|sg| all.iter().find(|g| g.id == sg.id).map(|g| format!("{} can {}", g.name, if sg.writable { "edit" } else { "view" }))).collect();
    names.join(", ")
}

impl FileflopApp {
    /// What the signed-in person may do, as the server said (it checks again at every request).
    pub fn may(&self) -> Rights {
        self.state.as_ref().map(|s| s.rights.clone()).unwrap_or_default()
    }

    fn groups_page(&mut self, ui: &mut Ui) {
        if let Some(id) = self.forms.groups.open.clone() {
            match self.admin.groups.iter().find(|g| g.id == id).cloned() {
                Some(g) => return self.group_page(ui, &g),
                None => self.forms.groups.open = None,
            }
        }
        let pal = self.pal;
        let adding = self.forms.adding == Some("groups");
        if adding {
            super::one_card(ui, |ui| self.add_group_card(ui));
            ui.add_space(10.0);
        }
        card(ui, &pal, |ui| {
            ui.set_min_width(ui.available_width());
            let n = self.admin.groups.len();
            if list_head(ui, &if n == 1 { "1 group".to_string() } else { format!("{n} groups") }, (!adding).then_some("New group"), &pal) {
                self.forms.adding = Some("groups");
                self.forms.groups.error = None;
            }
            ui.add_space(4.0);
            if self.admin.groups.is_empty() {
                small(ui, "No groups yet. Give a group shared sections and folders, or switch permissions off for all its people.", &pal);
            }
            let mut groups = self.admin.groups.clone();
            groups.sort_by_key(|g| g.name.to_lowercase());
            ui.spacing_mut().item_spacing.y = 2.0;
            for g in groups {
                let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 46.0), Sense::click());
                if !ui.is_rect_visible(rect) {
                    continue;
                }
                let p = ui.painter().clone();
                if resp.hovered() {
                    p.rect_filled(rect, egui::CornerRadius::same(9), pal.hover);
                }
                icons::draw(&p, Rect::from_center_size(egui::pos2(rect.min.x + 20.0, rect.center().y), egui::vec2(18.0, 18.0)), Icon::People, pal.accent);
                row_chevron(&p, rect, &pal);
                let w = rect.width() - 76.0;
                let gal = elided(&p, &g.name, font(14.0), pal.text, w);
                p.galley(egui::pos2(rect.min.x + 40.0, rect.min.y + 6.0), gal, pal.text);
                let n = g.members.len();
                let mut second = if n == 1 { "1 person".to_string() } else { format!("{n} people") };
                if g.directory {
                    second.push_str(" · synced at sign-in");
                }
                let off = rights_words(&g.rights);
                if !off.is_empty() {
                    second = format!("{second} · {off}");
                }
                let gal = elided(&p, &second, font(11.5), pal.faint, w);
                p.galley(egui::pos2(rect.min.x + 40.0, rect.min.y + 25.0), gal, pal.faint);
                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    self.forms.groups.open = Some(g.id.clone());
                    self.forms.groups.rename = g.name.clone();
                    self.forms.groups.members = g.members.clone();
                    self.forms.groups.removing = false;
                    self.forms.groups.rights = Some(RightsDraft::of(&g.id, &g.rights));
                    self.forms.groups.error = None;
                }
            }
        });
    }

    /// The form to add a group, open after "New group".
    fn add_group_card(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        card(ui, &pal, |ui| {
            ui.set_min_width(ui.available_width());
            caption(ui, "New group", &pal);
            ui.add_space(4.0);
            field(ui, "Name", &mut self.forms.groups.new_name, false, "Designers", &pal);
            small(ui, "To sync it from LDAP or OIDC, give it the same name as the group there.", &pal);
            if let Some(e) = &self.forms.groups.error {
                note(ui, e, true, &pal);
            }
            ui.add_space(6.0);
            let (ok, cancel) = form_buttons(ui, "Create group", &pal);
            if cancel {
                self.forms.adding = None;
                self.forms.groups.error = None;
            }
            if ok {
                let name = self.forms.groups.new_name.clone();
                self.admin_op(AdminOp::AddGroup { name }, |app, r| match r {
                    Ok(()) => {
                        app.forms.groups.new_name.clear();
                        app.forms.groups.error = None;
                        app.forms.adding = None;
                    }
                    Err(e) => app.forms.groups.error = Some(e),
                });
            }
        });
    }

    fn group_page(&mut self, ui: &mut Ui, g: &GroupView) {
        let pal = self.pal;
        let mut ops: Vec<AdminOp> = Vec::new();
        if soft_button(ui, "All groups", Some(Icon::Left), &pal, false).clicked() {
            self.forms.groups.open = None;
            return;
        }
        ui.add_space(10.0);
        // Its name and who is in it; beside them what its people may do.
        super::panel_cards(
            ui,
            self,
            |app, ui| {
                card(ui, &pal, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.add(egui::Label::new(RichText::new(&g.name).font(font(17.0)).color(pal.text)).truncate());
                    ui.add_space(4.0);
                    field(ui, "Name", &mut app.forms.groups.rename, false, "", &pal);
                    if let Some(e) = &app.forms.groups.error {
                        note(ui, e, true, &pal);
                    }
                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                        if soft_button(ui, "Rename", None, &pal, false).clicked() {
                            let name = app.forms.groups.rename.clone();
                            app.admin_op(AdminOp::RenameGroup { id: g.id.clone(), name }, |app, r| match r {
                                Ok(()) => {
                                    app.forms.groups.error = None;
                                    app.toast("Renamed");
                                }
                                Err(e) => app.forms.groups.error = Some(e),
                            });
                        }
                        if !app.forms.groups.removing {
                            if soft_button(ui, "Remove", Some(Icon::Trash), &pal, true).clicked() {
                                app.forms.groups.removing = true;
                            }
                        } else {
                            if soft_button(ui, "Delete group", Some(Icon::Trash), &pal, true).clicked() {
                                ops.push(AdminOp::RemoveGroup { id: g.id.clone() });
                                app.forms.groups.open = None;
                            }
                            if soft_button(ui, "Cancel", None, &pal, false).clicked() {
                                app.forms.groups.removing = false;
                            }
                        }
                    });
                    if app.forms.groups.removing {
                        small(ui, "Its people lose the shared sections and folders given to the group; a shared section only for groups stays closed to everyone else. No files are deleted.", &pal);
                    }
                });
                ui.add_space(10.0);

                card(ui, &pal, |ui| {
                    ui.set_min_width(ui.available_width());
                    caption(ui, "People in this group", &pal);
                    ui.add_space(4.0);
                    // Who is in it: a switch of two (it saves at once), not a box of a form.
                    ui.horizontal(|ui| {
                        ui.set_min_height(32.0);
                        ui.label(RichText::new("Who is in it").font(font(14.5)).color(pal.text));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let now = if g.directory { "synced" } else { "chosen" };
                            if let Some(pick) = segmented_line(ui, &[("chosen", "Chosen here"), ("synced", "Synced at sign-in")], now, &pal) {
                                if pick != now {
                                    ops.push(AdminOp::SetGroupDirectory { id: g.id.clone(), directory: pick == "synced" });
                                }
                            }
                        });
                    });
                    small(ui, if g.directory { "Membership follows the group of the same name there. Changes made here last until the person's next sign-in." } else { "Only the people ticked here are in it." }, &pal);
                    ui.add_space(4.0);
                    let mut people = app.admin.users.clone();
                    people.sort_by_key(|u| u.shown_name().to_lowercase());
                    ui.spacing_mut().item_spacing.y = 1.0;
                    for u in &people {
                        let on = app.forms.groups.members.contains(&u.id);
                        let right = if u.admin { "admin".to_string() } else if !u.shown_name().eq_ignore_ascii_case(&u.name) { u.name.clone() } else { String::new() };
                        if tick_row(ui, u.shown_name(), &right, on, &pal) {
                            if on {
                                app.forms.groups.members.retain(|m| *m != u.id);
                            } else {
                                app.forms.groups.members.push(u.id.clone());
                            }
                        }
                    }
                    ui.add_space(6.0);
                    let changed = {
                        let mut a = app.forms.groups.members.clone();
                        let mut b = g.members.clone();
                        a.sort();
                        b.sort();
                        a != b
                    };
                    if changed && primary_button(ui, "Save people", None, None).clicked() {
                        ops.push(AdminOp::SetMembers { id: g.id.clone(), members: app.forms.groups.members.clone() });
                    }
                });
            },
            |app, ui| app.rights_card(ui, &g.id, true, &g.rights, "Permissions", ""),
        );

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
        if self.forms.groups.rights.as_ref().map(|d| d.id != id).unwrap_or(true) {
            self.forms.groups.rights = Some(RightsDraft::of(id, current));
        }
        let mut save = None;
        card(ui, &pal, |ui| {
            ui.set_min_width(ui.available_width());
            caption(ui, heading, &pal);
            small(ui, RULE, &pal);
            if !more.is_empty() {
                small(ui, more, &pal);
            }
            ui.add_space(4.0);
            let Some(d) = self.forms.groups.rights.as_mut() else { return };
            for (key, label) in RIGHTS {
                ui.checkbox(right_mut(&mut d.rights, key), label);
            }
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new("Storage quota").font(font(13.0)).color(pal.text));
                ui.add(egui::TextEdit::singleline(&mut d.space).hint_text("no limit").desired_width(90.0).font(font(13.5)).margin(egui::Margin::symmetric(8, 5)));
                // (The number stays as typed when the unit changes: "500" MB becomes "500" GB only by choosing so.)
                if let Some(unit) = segmented_line(ui, &[("mb", "MB"), ("gb", "GB")], if d.gb { "gb" } else { "mb" }, &pal) {
                    d.gb = unit == "gb";
                }
            });
            small(ui, "Empty means no limit. Uploads, copies and unzips past it are refused. The trash counts too.", &pal);
            if let Some(e) = &d.error {
                note(ui, e, true, &pal);
            }
            ui.add_space(6.0);
            if primary_button(ui, "Save", None, None).clicked() {
                match quota_mb(&d.space, d.gb).ok_or(()) {
                    Ok(mb) => {
                        let mut r = d.rights.clone();
                        r.space_mb = mb;
                        save = Some(r);
                    }
                    Err(_) => d.error = Some(if d.gb { "Enter a number of GB (like 20 or 1.5), or leave it empty." } else { "Enter a whole number of MB, or leave it empty." }.into()),
                }
            }
        });
        if let Some(rights) = save {
            self.admin_op(AdminOp::SetRights { id: id.to_string(), group, rights }, |app, r| match r {
                Ok(()) => {
                    if let Some(d) = app.forms.groups.rights.as_mut() {
                        d.error = None;
                    }
                    app.toast("Saved");
                }
                Err(e) => match app.forms.groups.rights.as_mut() {
                    Some(d) => d.error = Some(e),
                    None => app.oops(e),
                },
            });
        }
    }

    /// Who sees a section or a mount: everyone, or groups each to look or to change.
    pub fn access_editor(ui: &mut Ui, pal: &Pal, groups: &[GroupView], groups_only: &mut bool, chosen: &mut Vec<SectionGroup>) {
        if let Some(pick) = segmented(ui, &[("everyone", "Everyone"), ("groups", "Chosen groups")], if *groups_only { "groups" } else { "everyone" }, pal) {
            *groups_only = pick == "groups";
        }
        if *groups_only {
            Self::group_rows(ui, pal, groups, chosen);
        }
    }

    /// The groups to choose, each "No", "Look" or "Change" (a section's or a mount's).
    pub fn group_rows(ui: &mut Ui, pal: &Pal, groups: &[GroupView], chosen: &mut Vec<SectionGroup>) {
        if groups.is_empty() {
            small(ui, "No groups yet: create them under Groups. Until then only admins see it.", pal);
            return;
        }
        let mut list = groups.to_vec();
        list.sort_by_key(|g| g.name.to_lowercase());
        for g in list {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let now = chosen.iter().find(|c| c.id == g.id).map(|c| if c.writable { "change" } else { "look" }).unwrap_or("none");
                if let Some(pick) = segmented(ui, &[("none", "No access"), ("look", "Can view"), ("change", "Can edit")], now, pal) {
                    chosen.retain(|c| c.id != g.id);
                    if pick != "none" {
                        chosen.push(SectionGroup { id: g.id.clone(), writable: pick == "change" });
                    }
                }
                ui.add(egui::Label::new(RichText::new(&g.name).font(font(13.5)).color(pal.text)).truncate());
            });
        }
        small(ui, "Only these groups see it. Admins always do.", pal);
    }

    /// Whether the access of a section or a mount (`id`) is being changed.
    pub fn access_open(&self, id: &str) -> bool {
        self.forms.groups.section.as_ref().map(|(s, _, _)| s == id).unwrap_or(false)
    }

    /// Opens the change of who sees a section or a mount ("Access…" on its row).
    pub fn open_access(&mut self, id: &str, everyone: bool, groups: &[SectionGroup]) {
        self.forms.groups.section = Some((id.to_string(), !everyone, groups.to_vec()));
    }

    /// Under a section's row (or, `mount`, a mount's), while its access is being changed: everyone or
    /// groups, with Save and Cancel. Nothing otherwise, and nothing for one set by the environment.
    pub fn section_access(&mut self, ui: &mut Ui, id: &str, mount: bool) {
        let pal = self.pal;
        if !self.access_open(id) || self.admin.env.is_place(id) {
            return;
        }
        let all = self.admin.groups.clone();
        let mut save = None;
        let mut cancel = false;
        ui.indent(("access", id), |ui| {
            ui.add_space(4.0);
            if let Some((_, groups_only, chosen)) = self.forms.groups.section.as_mut() {
                Self::access_editor(ui, &pal, &all, groups_only, chosen);
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    if soft_button(ui, "Save", None, &pal, false).clicked() {
                        save = Some((!*groups_only, chosen.clone()));
                    }
                    if soft_button(ui, "Cancel", None, &pal, false).clicked() {
                        cancel = true;
                    }
                });
            }
        });
        if cancel {
            self.forms.groups.section = None;
        }
        if let Some((everyone, groups)) = save {
            let id = id.to_string();
            let op = if mount { AdminOp::SetMountAccess { id, everyone, groups } } else { AdminOp::SetSectionAccess { id, everyone, groups } };
            self.admin_op(op, |app, r| match r {
                Ok(()) => app.forms.groups.section = None,
                Err(e) => app.oops(e),
            });
        }
    }

    /// The rights card on a person's form, with the groups they are in.
    pub fn person_rights(&mut self, ui: &mut Ui, id: &str, admin: bool, current: &Rights) {
        if admin {
            let pal = self.pal;
            card(ui, &pal, |ui| {
                ui.set_min_width(ui.available_width());
                caption(ui, "Permissions", &pal);
                small(ui, "Admins have every permission; storage quotas don't apply to them.", &pal);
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
        let more = if groups.is_empty() { "In no group.".to_string() } else { format!("In: {}.", groups.join("; ")) };
        self.rights_card(ui, id, false, current, "Permissions", &more);
    }
}

#[cfg(test)]
mod quota_tests {
    use super::{quota_mb, quota_typed};

    #[test]
    fn a_quota_is_typed_in_mb_or_gb_and_kept_in_mb() {
        assert_eq!(quota_mb("", true), Some(0));
        assert_eq!(quota_mb(" 500 ", false), Some(500));
        assert_eq!(quota_mb("20", true), Some(20480));
        assert_eq!(quota_mb("1.5", true), Some(1536));
        assert_eq!(quota_mb("1,5", true), Some(1536));
        for no in ["1.5", "-3", "lots"] {
            assert_eq!(quota_mb(no, false), None, "{no}");
        }
        for no in ["-1", "0", "0.0001", "lots", "inf"] {
            assert_eq!(quota_mb(no, true), None, "{no}");
        }
        assert_eq!(quota_typed(0), (String::new(), true));
        assert_eq!(quota_typed(500), ("500".into(), false));
        assert_eq!(quota_typed(20480), ("20".into(), true));
        assert_eq!(quota_typed(1536), ("1536".into(), false));
    }
}
