//! The control panel's page of groups: a list, adding one, and the form of one group (its name, who is in
//! it, whether the directory fills it, what its people may do). Also what a person may do (on their form in
//! People), who sees a shared section or a mount (on Sections), and the rights the page goes by.

use crate::app::FileflopApp;
use crate::icons::{self, Icon};
use crate::theme::{font, Pal};
use crate::widgets::*;
use eframe::egui::{self, Rect, RichText, Sense, Ui};
use fileflop_shared::api::{AdminOp, GroupView, Rights, SectionGroup};

pub const PAGE: super::Page = super::Page { id: "groups", title: "Groups", line: "People put together, to give them shared sections and folders, and to say what they may do.", icon: Icon::People, draw: FileflopApp::groups_page };

/// The rule, said where rights are changed.
pub const RULE: &str = "A right is off when it is switched off for the person or for any group they are in. The smallest space limit counts. Admins always have every right.";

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
    pub error: Option<String>,
}

impl RightsDraft {
    fn of(id: &str, r: &Rights) -> RightsDraft {
        RightsDraft { id: id.to_string(), rights: r.clone(), space: if r.space_mb == 0 { String::new() } else { r.space_mb.to_string() }, error: None }
    }
}

/// What a right is called on the page.
const RIGHTS: [(&str, &str); 6] = [
    ("upload", "Upload files, make new folders, save pads as files"),
    ("download", "Download files and folders (looking at them stays)"),
    ("links", "Make sharing links (needs downloading too)"),
    ("share", "Share folders with people and groups"),
    ("pad", "Use the Scratchpad"),
    ("empty_trash", "Empty the trash and delete things for good"),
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
        off.push(format!("at most {} MB", r.space_mb));
    }
    off.join(", ")
}

/// Who sees a section (`mount` false) or a mount for everyone or groups, in a few words.
pub fn access_words(everyone: bool, writable: bool, groups: &[SectionGroup], all: &[GroupView], mount: bool) -> String {
    if everyone {
        return (match (writable, mount) {
            (true, _) => "everyone may change",
            (false, false) => "members look only",
            (false, true) => "everyone looks only",
        })
        .into();
    }
    if groups.is_empty() {
        return "only admins".into();
    }
    let names: Vec<String> = groups.iter().filter_map(|sg| all.iter().find(|g| g.id == sg.id).map(|g| format!("{} ({})", g.name, if sg.writable { "change" } else { "look" }))).collect();
    format!("for {}", names.join(", "))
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
        card(ui, &pal, |ui| {
            ui.set_min_width(ui.available_width());
            caption(ui, "Groups", &pal);
            if self.admin.groups.is_empty() {
                small(ui, "There are none yet. A group gets shared sections and folders together, and can have rights switched off for all its people.", &pal);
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
                let w = rect.width() - 50.0;
                let gal = elided(&p, &g.name, font(14.0), pal.text, w);
                p.galley(egui::pos2(rect.min.x + 40.0, rect.min.y + 6.0), gal, pal.text);
                let n = g.members.len();
                let mut second = if n == 1 { "1 person".to_string() } else { format!("{n} people") };
                if g.directory {
                    second.push_str(" · filled at sign-in");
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
        ui.add_space(10.0);
        card(ui, &pal, |ui| {
            ui.set_min_width(ui.available_width());
            caption(ui, "Add a group", &pal);
            ui.add_space(4.0);
            field(ui, "", &mut self.forms.groups.new_name, false, "Its name, for example Designers", &pal);
            small(ui, "To have the directory or the sign-in provider fill it, give it the same name as the group there.", &pal);
            if let Some(e) = &self.forms.groups.error {
                note(ui, e, true, &pal);
            }
            ui.add_space(6.0);
            if primary_button(ui, "Add group", Some(Icon::Plus), None).clicked() {
                let name = self.forms.groups.new_name.clone();
                self.admin_op(AdminOp::AddGroup { name }, |app, r| match r {
                    Ok(()) => {
                        app.forms.groups.new_name.clear();
                        app.forms.groups.error = None;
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
        card(ui, &pal, |ui| {
            ui.set_min_width(ui.available_width());
            ui.add(egui::Label::new(RichText::new(&g.name).font(font(17.0)).color(pal.text)).truncate());
            ui.add_space(4.0);
            field(ui, "Name", &mut self.forms.groups.rename, false, "", &pal);
            if let Some(e) = &self.forms.groups.error {
                note(ui, e, true, &pal);
            }
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                if soft_button(ui, "Rename", None, &pal, false).clicked() {
                    let name = self.forms.groups.rename.clone();
                    self.admin_op(AdminOp::RenameGroup { id: g.id.clone(), name }, |app, r| match r {
                        Ok(()) => {
                            app.forms.groups.error = None;
                            app.toast("Renamed");
                        }
                        Err(e) => app.forms.groups.error = Some(e),
                    });
                }
                if !self.forms.groups.removing {
                    if soft_button(ui, "Remove", Some(Icon::Trash), &pal, true).clicked() {
                        self.forms.groups.removing = true;
                    }
                } else {
                    if soft_button(ui, "Remove the group", Some(Icon::Trash), &pal, true).clicked() {
                        ops.push(AdminOp::RemoveGroup { id: g.id.clone() });
                        self.forms.groups.open = None;
                    }
                    if soft_button(ui, "Cancel", None, &pal, false).clicked() {
                        self.forms.groups.removing = false;
                    }
                }
            });
            if self.forms.groups.removing {
                small(ui, "Its people lose the shared sections and folders given to the group. A shared section only for groups stays closed to the others. Nobody's files are deleted.", &pal);
            }
        });
        ui.add_space(10.0);

        card(ui, &pal, |ui| {
            ui.set_min_width(ui.available_width());
            caption(ui, "Who is in it", &pal);
            ui.add_space(4.0);
            let mut directory = g.directory;
            if ui.checkbox(&mut directory, "Filled at every sign-in by the directory or the sign-in provider").changed() {
                ops.push(AdminOp::SetGroupDirectory { id: g.id.clone(), directory });
            }
            small(ui, if g.directory { "Someone who signs in there and is in a group of the same name joins it; someone who isn't leaves it. Ticks made here last until their next sign-in." } else { "Only the people ticked here are in it." }, &pal);
            ui.add_space(4.0);
            let mut people = self.admin.users.clone();
            people.sort_by_key(|u| u.shown_name().to_lowercase());
            ui.spacing_mut().item_spacing.y = 1.0;
            for u in &people {
                let on = self.forms.groups.members.contains(&u.id);
                let right = if u.admin { "admin".to_string() } else if !u.shown_name().eq_ignore_ascii_case(&u.name) { u.name.clone() } else { String::new() };
                if tick_row(ui, u.shown_name(), &right, on, &pal) {
                    if on {
                        self.forms.groups.members.retain(|m| *m != u.id);
                    } else {
                        self.forms.groups.members.push(u.id.clone());
                    }
                }
            }
            ui.add_space(6.0);
            let changed = {
                let mut a = self.forms.groups.members.clone();
                let mut b = g.members.clone();
                a.sort();
                b.sort();
                a != b
            };
            if changed && primary_button(ui, "Save who is in it", None, None).clicked() {
                ops.push(AdminOp::SetMembers { id: g.id.clone(), members: self.forms.groups.members.clone() });
            }
        });
        ui.add_space(10.0);
        self.rights_card(ui, &g.id, true, &g.rights, "What its people may do", "");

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
                ui.label(RichText::new("Space for their own files").font(font(13.0)).color(pal.text));
                ui.add(egui::TextEdit::singleline(&mut d.space).hint_text("no limit").desired_width(90.0).font(font(13.5)).margin(egui::Margin::symmetric(8, 5)));
                ui.label(RichText::new("MB").font(font(13.0)).color(pal.subtle));
            });
            small(ui, "Empty: no limit. Uploads, copies and unzips past it are refused. The trash counts too.", &pal);
            if let Some(e) = &d.error {
                note(ui, e, true, &pal);
            }
            ui.add_space(6.0);
            if primary_button(ui, "Save", None, None).clicked() {
                let space = d.space.trim();
                match if space.is_empty() { Ok(0) } else { space.parse::<u64>() } {
                    Ok(mb) => {
                        let mut r = d.rights.clone();
                        r.space_mb = mb;
                        save = Some(r);
                    }
                    Err(_) => d.error = Some("Write the space as a whole number of MB, or leave it empty.".into()),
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
            small(ui, "There are no groups yet: make them on the Groups page. Until then only admins see it.", pal);
            return;
        }
        let mut list = groups.to_vec();
        list.sort_by_key(|g| g.name.to_lowercase());
        for g in list {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let now = chosen.iter().find(|c| c.id == g.id).map(|c| if c.writable { "change" } else { "look" }).unwrap_or("none");
                if let Some(pick) = segmented(ui, &[("none", "No"), ("look", "Look"), ("change", "Change")], now, pal) {
                    chosen.retain(|c| c.id != g.id);
                    if pick != "none" {
                        chosen.push(SectionGroup { id: g.id.clone(), writable: pick == "change" });
                    }
                }
                ui.add(egui::Label::new(RichText::new(&g.name).font(font(13.5)).color(pal.text)).truncate());
            });
        }
        small(ui, "Only people in the groups chosen see it; admins always do.", pal);
    }

    /// The line under a section (or, `mount`, a mount for everyone or groups) on the Sections page: who sees
    /// it, and changing that.
    pub fn section_access(&mut self, ui: &mut Ui, id: &str, everyone: bool, writable: bool, groups: &[SectionGroup], mount: bool) {
        let pal = self.pal;
        let editing = self.forms.groups.section.as_ref().map(|(s, _, _)| s == id).unwrap_or(false);
        // (One set by the environment is changed there.)
        let from_env = self.admin.env.is_place(id);
        if !editing || from_env {
            ui.horizontal_wrapped(|ui| {
                ui.add_space(30.0);
                ui.label(RichText::new(access_words(everyone, writable, groups, &self.admin.groups, mount)).font(font(12.5)).color(pal.subtle));
                if !from_env && soft_button(ui, "Who sees it…", None, &pal, false).clicked() {
                    self.forms.groups.section = Some((id.to_string(), !everyone, groups.to_vec()));
                }
            });
            return;
        }
        let all = self.admin.groups.clone();
        let mut save = None;
        let mut cancel = false;
        ui.indent(("access", id), |ui| {
            if let Some((_, groups_only, chosen)) = self.forms.groups.section.as_mut() {
                Self::access_editor(ui, &pal, &all, groups_only, chosen);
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
                caption(ui, "What they may do", &pal);
                small(ui, "An admin may do everything: rights and space limits don't apply to admins.", &pal);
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
        self.rights_card(ui, id, false, current, "What they may do", &more);
    }
}

