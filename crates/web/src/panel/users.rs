//! The Users page beyond the table: "Sync users now" (the accounts of everyone in the directory's groups,
//! made at once), where new users' files go (Fileflop's own storage, or a folder of a mounted source by a
//! pattern), giving that to people who still have the default, and on a user's own page where their files
//! are, with a chooser of folders in the mounted sources. Asked and changed at `/api/users/…`.

use crate::app::FileflopApp;
use crate::icons::{self, Icon};
use crate::lang::{look, t, tf, tl, tn};
use crate::theme::{font, mono, Pal};
use crate::widgets::*;
use eframe::egui::{self, CornerRadius, Frame, Margin, Pos2, Rect, RichText, ScrollArea, Sense, Stroke, Ui};
use fileflop_shared::api::UserView;
use fileflop_shared::users::*;

/// What the Users page knows and has typed, besides the table.
#[derive(Default)]
pub struct UsersState {
    pub view: Option<UsersView>,
    /// The view was asked for (once per visit of the page).
    pub asked: bool,
    /// The user the view was asked for again, when it didn't know them yet (made after it was read).
    pub asked_for: String,
    pub syncing: bool,
    /// The form of the default for new users is open: the source chosen ("" own storage) and the pattern.
    pub default_form: Option<(String, String)>,
    pub default_error: Option<String>,
    /// The list of people who still have the default, open.
    pub apply_open: bool,
    pub apply_error: Option<String>,
    /// The chooser of a folder for someone's files, open.
    pub chooser: Option<Chooser>,
}

/// Choosing a folder in a mounted source for one person.
pub struct Chooser {
    pub id: String,
    /// The mounted source being looked in; empty: none chosen yet.
    pub mount: String,
    pub list: Option<MountFolders>,
    pub error: Option<String>,
    /// The name of a new folder being typed.
    pub new_name: Option<String>,
}

const OLD_FILES: &str = tl("Nothing is moved or deleted. Their files stay where they are now, and are there again if you switch back.");
const OWN_FOLDER: &str = tl("Fileflop keeps a hidden folder \".fileflop\" (notes, stars, trash) inside the chosen folder: other programs that read this share will see it. Folders they shared with other people stop being shared; their sharing links stay with the old place.");

/// The mounted sources that can't hold anyone's files, in one line: "Old server, Bucket: FTP, S3 and SMB …".
fn cannot_hold(ui: &mut Ui, v: &UsersView, pal: &Pal) {
    let names: Vec<&str> = v.mounts.iter().filter(|m| !m.why_not.is_empty()).map(|m| m.name.as_str()).collect();
    if let Some(why) = v.mounts.iter().find(|m| !m.why_not.is_empty()).map(|m| m.why_not.clone()) {
        ui.add(egui::Label::new(RichText::new(format!("{}: {why}", names.join(", "))).font(font(12.0)).color(pal.faint)).wrap());
    }
}

impl FileflopApp {
    fn users_state(&mut self) -> &mut UsersState {
        &mut self.forms.people.users
    }

    /// Asks the server what the page shows besides the table.
    pub fn load_users(&mut self) {
        self.users_state().asked = true;
        self.get("/api/users/view".into(), |app, r: Result<UsersView, String>| match r {
            Ok(v) => app.forms.people.users.view = Some(v),
            Err(e) => app.oops(e),
        });
    }

    /// A change on the page: the page's view comes back; the side list and the table look again too.
    fn users_change<B: serde::Serialize>(&mut self, url: &str, body: &B, done: impl FnOnce(&mut FileflopApp, Result<(), String>) + 'static) {
        self.busy += 1;
        self.post(url, body, move |app, r: Result<UsersView, String>| {
            app.busy = app.busy.saturating_sub(1);
            match r {
                Ok(v) => {
                    app.forms.people.users.view = Some(v);
                    app.load_admin();
                    app.load_state();
                    done(app, Ok(()))
                }
                Err(e) => done(app, Err(e)),
            }
        });
    }

    /// The cards under the table: where new users' files go, and the sync with the directory. That one only
    /// while LDAP is on (as saved): without it there is nothing to do there, and the Sign-in page says how.
    pub fn users_cards(&mut self, ui: &mut Ui) {
        if !self.forms.people.users.asked {
            self.load_users();
        }
        let Some(v) = self.forms.people.users.view.clone() else { return };
        ui.add_space(10.0);
        if self.admin.directory.settings.enabled {
            super::panel_cards(
                ui,
                self,
                |app, ui| {
                    app.default_home_card(ui, &v);
                    ui.add_space(10.0);
                    app.home_quota_card(ui);
                },
                |app, ui| app.sync_card(ui, &v),
            );
        } else {
            super::panel_cards(ui, self, |app, ui| app.default_home_card(ui, &v), |app, ui| app.home_quota_card(ui));
        }
    }

    /// The storage quota of everyone's own files, for people without one of their own or of a group.
    fn home_quota_card(&mut self, ui: &mut Ui) {
        let locked = set_var(&self.admin.env, fileflop_shared::env::HOME_QUOTA_MB);
        let lines = [t("For users with no quota of their own or of a group (those come first). Admins have none."), t("Uploads, copies, unzips and saves past it are refused. The trash counts too.")];
        self.quota_card(ui, super::quota::HOMES, self.admin.home_quota_mb, t("Storage quota for everyone's files"), t("Limit how much each user's files may hold"), &lines, locked);
    }

    fn sync_card(&mut self, ui: &mut Ui, v: &UsersView) {
        let pal = self.pal;
        card(ui, &pal, |ui| {
            ui.set_min_width(ui.available_width());
            caption(ui, t("Accounts from the directory"), &pal);
            ui.add_space(4.0);
            if !v.sync_off.is_empty() {
                small(ui, &v.sync_off, &pal);
                return;
            }
            small(ui, t("Makes the account of everyone the directory's groups let in, as their first sign-in would, so you can prepare their folders and groups. Nobody is removed or switched off."), &pal);
            if v.sync_hours > 0 {
                small(ui, &tn(v.sync_hours, "Also done by itself every hour (FILEFLOP_LDAP_SYNC_HOURS).", "Also done by itself every {n} hours (FILEFLOP_LDAP_SYNC_HOURS)."), &pal);
            }
            if !v.sync_warning.is_empty() {
                note(ui, &v.sync_warning, true, &pal);
            }
            ui.add_space(8.0);
            let running = self.forms.people.users.syncing || v.syncing;
            ui.horizontal(|ui| {
                if running {
                    ui.spinner();
                    ui.label(RichText::new(t("Asking the directory…")).font(font(13.5)).color(pal.subtle));
                } else if primary_button(ui, t("Sync users now"), None, None).clicked() {
                    self.forms.people.users.syncing = true;
                    self.post("/api/users/sync", &(), |app, r: Result<SyncReport, String>| {
                        app.forms.people.users.syncing = false;
                        match r {
                            Ok(_) => {
                                app.load_users();
                                app.load_admin();
                            }
                            Err(e) => app.oops(e),
                        }
                    });
                }
            });
            if let Some(r) = &v.last_sync {
                ui.add_space(8.0);
                self.sync_report(ui, r, &pal);
            }
        });
    }

    /// What the last sync did, and the accounts whose person left the groups, each to be opened.
    fn sync_report(&mut self, ui: &mut Ui, r: &SyncReport, pal: &Pal) {
        let at = fileflop_shared::model::human_time(r.at);
        let last = if r.by.is_empty() { tf("Last sync: {time}, by itself", &[("time", &at)]) } else { tf("Last sync: {time}, by {name}", &[("time", &at), ("name", &r.by)]) };
        ui.label(RichText::new(last).font(font(12.0)).color(pal.faint));
        note(ui, &r.words(), !r.error.is_empty(), pal);
        if r.skipped > 0 {
            small(ui, &tn(r.skipped, "1 entry of the groups can't sign in (not found by the sign-in filter, or a group inside a group), so got no account.", "{n} entries of the groups can't sign in (not found by the sign-in filter, or a group inside a group), so got no account."), pal);
        }
        for n in &r.home_notes {
            small(ui, n, pal);
        }
        if r.gone.is_empty() {
            return;
        }
        ui.add_space(6.0);
        small(ui, t("Their accounts still work while they have a password or the directory lets them in. To stop one, open it and choose Disable or Delete account."), pal);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
            for g in &r.gone {
                if soft_button(ui, &g.shown, Some(Icon::Person), pal, false).clicked() {
                    self.open_person(&g.id);
                }
            }
        });
    }

    /// Opens one person's page.
    pub fn open_person(&mut self, id: &str) {
        if let Some(u) = self.admin.users.iter().find(|u| u.id == id).cloned() {
            self.forms.people.open_form(&u);
            self.forms.reset = None;
            self.forms.directory.ways = None;
            self.forms.people.users.chooser = None;
        }
    }

    fn default_home_card(&mut self, ui: &mut Ui, v: &UsersView) {
        let pal = self.pal;
        let d = &v.default_home;
        card(ui, &pal, |ui| {
            ui.set_min_width(ui.available_width());
            caption(ui, t("Where new users' files go"), &pal);
            ui.add_space(4.0);
            let now = if d.mount.is_empty() { t("Fileflop's own storage").to_string() } else { format!("{} / {}", d.mount_name, d.pattern) };
            let editing = self.forms.people.users.default_form.is_some();
            ui.horizontal(|ui| {
                ui.add(egui::Label::new(RichText::new(&now).font(font(14.5)).color(pal.text)).truncate());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if !d.locked.is_empty() {
                        env_tag(ui, &d.locked, &pal);
                    } else if !editing && soft_button(ui, t("Change"), None, &pal, false).clicked() {
                        self.forms.people.users.default_form = Some((d.mount.clone(), if d.pattern.is_empty() { "users/{name}".into() } else { d.pattern.clone() }));
                        self.forms.people.users.default_error = None;
                    }
                });
            });
            if !d.example.is_empty() {
                small(ui, &format!("{}.", d.example), &pal);
            }
            small(ui, t("For accounts made from now on: by a sync, a first sign-in or New user. A place set on a user's own page always wins."), &pal);
            if let Some(m) = v.mounts.iter().find(|m| m.id == d.mount && m.members_see) {
                note(ui, &tf("Members see the whole of \"{name}\", so everyone's folders in it. On External storage, give it to admins only.", &[("name", &m.name)]), true, &pal);
            }
            if editing {
                ui.add_space(8.0);
                self.default_form(ui, v);
            }
            if !v.to_apply.is_empty() && !editing {
                ui.add_space(10.0);
                ui.painter().hline(ui.max_rect().x_range(), ui.cursor().min.y - 5.0, Stroke::new(1.0, pal.border));
                self.apply_list(ui, v);
            }
        });
    }

    fn default_form(&mut self, ui: &mut Ui, v: &UsersView) {
        let pal = self.pal;
        let Some((mount, pattern)) = self.forms.people.users.default_form.as_mut() else { return };
        if choice_row(ui, t("Fileflop's own storage"), mount.is_empty(), &pal) {
            mount.clear();
        }
        for m in v.mounts.iter().filter(|m| m.why_not.is_empty()) {
            if choice_row(ui, &m.name, *mount == m.id, &pal) {
                *mount = m.id.clone();
            }
        }
        cannot_hold(ui, v, &pal);
        if v.mounts.iter().all(|m| !m.why_not.is_empty()) {
            small(ui, t("To keep people's files on other storage, first add it on External storage as a folder of the server or a network folder."), &pal);
        }
        let mut example = String::new();
        if !mount.is_empty() {
            ui.add_space(4.0);
            field(ui, t("Folder for each user, inside it"), pattern, false, "users/{name}", &pal);
            small(ui, t("{name} is the sign-in name before the @ (alice@example.com gives alice); {login} is all of it. The folder above it must be there; each user's own folder is made with their account, or taken when it is there already (whatever its capitals)."), &pal);
            // What it gives for a real person here.
            if let Some(u) = self.admin.users.iter().find(|u| u.name.contains('@')).or_else(|| self.admin.users.last()) {
                let local = u.name.split('@').next().unwrap_or(&u.name);
                let name = v.mounts.iter().find(|m| m.id == *mount).map(|m| m.name.as_str()).unwrap_or("");
                example = tf("For {user} that is {source} / {folder}", &[("user", &u.name), ("source", &name), ("folder", &pattern.trim().trim_matches('/').replace(NAME_MARK, local).replace(LOGIN_MARK, &u.name))]);
            }
        }
        if !example.is_empty() {
            ui.add(egui::Label::new(RichText::new(example).font(mono(12.0)).color(pal.text)).selectable(true));
        }
        if let Some(e) = &self.forms.people.users.default_error {
            note(ui, e, true, &pal);
        }
        ui.add_space(6.0);
        let (ok, cancel) = ui
            .horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                (primary_button(ui, t("Save"), None, None).clicked(), soft_button(ui, t("Cancel"), None, &pal, false).clicked())
            })
            .inner;
        if cancel {
            self.forms.people.users.default_form = None;
        }
        if ok {
            let (mount, pattern) = self.forms.people.users.default_form.clone().unwrap_or_default();
            self.users_change("/api/users/default-home", &SetDefaultHome { mount, pattern }, |app, r| match r {
                Ok(()) => {
                    app.forms.people.users.default_form = None;
                    app.toast(t("Saved"));
                }
                Err(e) => app.forms.people.users.default_error = Some(e),
            });
        }
    }

    /// The people who still have their files where they were made, and the default given to them.
    fn apply_list(&mut self, ui: &mut Ui, v: &UsersView) {
        let pal = self.pal;
        let n = v.to_apply.len();
        let open = self.forms.people.users.apply_open;
        ui.horizontal(|ui| {
            ui.add(egui::Label::new(RichText::new(tn(n, "1 user still has their files elsewhere", "{n} users still have their files elsewhere")).font(font(13.5)).color(pal.text)).truncate());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if soft_button(ui, if open { t("Hide") } else { t("Show them") }, None, &pal, false).clicked() {
                    self.forms.people.users.apply_open = !open;
                }
            });
        });
        small(ui, t("They were made before this default. It isn't given to them by itself, as their files would not come along."), &pal);
        if !open {
            return;
        }
        ui.add_space(4.0);
        for r in &v.to_apply {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                ui.label(RichText::new(&r.name).font(font(13.5)).color(pal.text));
                if r.problem.is_empty() {
                    ui.label(RichText::new(format!("{}  →  {}", r.from, r.to)).font(font(12.5)).color(pal.subtle));
                } else {
                    ui.label(RichText::new(tf("stays: {why}", &[("why", &r.problem)])).font(font(12.5)).color(pal.danger));
                }
            });
        }
        let ids: Vec<String> = v.to_apply.iter().filter(|r| r.problem.is_empty()).map(|r| r.id.clone()).collect();
        ui.add_space(4.0);
        small(ui, look(OLD_FILES), &pal);
        if let Some(e) = &self.forms.people.users.apply_error {
            note(ui, e, true, &pal);
        }
        if !ids.is_empty() && primary_button(ui, &tn(ids.len(), "Give 1 user the default", "Give {n} users the default"), None, None).clicked() {
            let count = ids.len();
            self.users_change("/api/users/apply-default", &ApplyDefault { ids }, move |app, r| match r {
                Ok(()) => {
                    app.forms.people.users.apply_open = false;
                    app.forms.people.users.apply_error = None;
                    app.toast(tn(count, "1 user has the default now", "{n} users have the default now"));
                }
                Err(e) => app.forms.people.users.apply_error = Some(e),
            });
        }
    }

    // ───────────────────────── one user's files ─────────────────────────

    /// On a user's page: where their files are, and changing it.
    pub fn person_home_card(&mut self, ui: &mut Ui, u: &UserView) {
        if !self.forms.people.users.asked {
            self.load_users();
        }
        let pal = self.pal;
        let Some(v) = self.forms.people.users.view.clone() else { return };
        let Some(h) = v.homes.iter().find(|h| h.id == u.id).cloned() else {
            // (Someone made after the view was read, by New user or a first sign-in: read it again, once.)
            if self.forms.people.users.asked_for != u.id {
                self.forms.people.users.asked_for = u.id.clone();
                self.load_users();
            }
            return;
        };
        ui.add_space(10.0);
        card(ui, &pal, |ui| {
            ui.set_min_width(ui.available_width());
            caption(ui, t("Their files"), &pal);
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                ui.label(RichText::new(&h.place).font(font(14.5)).color(pal.text));
                tag(ui, if h.by_hand { t("Set by hand") } else { t("Default") }, &pal);
            });
            if !h.away.is_empty() {
                note(ui, t("They can't be reached now: the storage isn't there. Nothing is made anywhere else meanwhile."), true, &pal);
            }
            if !u.admin && self.admin.no_member_homes {
                small(ui, t("My files is off for members (Features), so this place is only used once it is on again."), &pal);
            }
            if !h.default_now.is_empty() {
                small(ui, &tf("The default for new users would put them in {place}.", &[("place", &h.default_now)]), &pal);
            }
            let open = self.forms.people.users.chooser.as_ref().is_some_and(|c| c.id == u.id);
            if !open {
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                    if soft_button(ui, t("Choose a folder…"), Some(Icon::Folder), &pal, false).clicked() {
                        let first = v.mounts.iter().filter(|m| m.why_not.is_empty()).map(|m| m.id.clone()).collect::<Vec<_>>();
                        let mount = if h.mount.is_empty() { if first.len() == 1 { first[0].clone() } else { String::new() } } else { h.mount.clone() };
                        let path = if h.mount == mount { h.path.rsplit_once('/').map(|(p, _)| p.to_string()).unwrap_or_default() } else { String::new() };
                        self.forms.people.users.chooser = Some(Chooser { id: u.id.clone(), mount: mount.clone(), list: None, error: None, new_name: None });
                        if !mount.is_empty() {
                            self.chooser_at(&mount, &path);
                        }
                    }
                    if h.by_hand && soft_button(ui, t("Back to the default"), None, &pal, false).clicked() {
                        self.set_home(&u.id, HomeChoice::Default, t("Back to the default"));
                    }
                    if !h.mount.is_empty() && !(h.by_hand && v.default_home.mount.is_empty()) && soft_button(ui, t("Fileflop's own storage"), None, &pal, false).clicked() {
                        self.set_home(&u.id, HomeChoice::Own, t("Their files are in Fileflop's own storage"));
                    }
                });
            } else {
                ui.add_space(8.0);
                self.chooser_ui(ui, &v, &h);
            }
        });
    }

    fn set_home(&mut self, id: &str, choice: HomeChoice, done: &'static str) {
        self.users_change("/api/users/home", &SetHome { id: id.to_string(), choice }, move |app, r| match r {
            Ok(()) => {
                app.forms.people.users.chooser = None;
                app.toast(done);
            }
            Err(e) => match app.forms.people.users.chooser.as_mut() {
                Some(c) => c.error = Some(e),
                None => app.oops(e),
            },
        });
    }

    /// Lists a folder of a mounted source in the chooser.
    fn chooser_at(&mut self, mount: &str, path: &str) {
        let url = crate::net::url("/api/users/folders", &[("mount", mount), ("path", path)]);
        self.get(url, |app, r: Result<MountFolders, String>| {
            if let Some(c) = app.forms.people.users.chooser.as_mut() {
                match r {
                    Ok(l) => {
                        c.list = Some(l);
                        c.error = None;
                    }
                    Err(e) => {
                        c.list = None;
                        c.error = Some(e);
                    }
                }
            }
        });
    }

    fn chooser_ui(&mut self, ui: &mut Ui, v: &UsersView, h: &UserHome) {
        let pal = self.pal;
        let Some(c) = self.forms.people.users.chooser.as_ref() else { return };
        let (id, mount) = (c.id.clone(), c.mount.clone());
        let mut go: Option<(String, String)> = None;
        // Which mounted source.
        let usable: Vec<&HomeMount> = v.mounts.iter().filter(|m| m.why_not.is_empty()).collect();
        if usable.is_empty() {
            small(ui, t("There is no mounted source that can hold someone's files. Add one on External storage: a folder of the server or a network folder. FTP, S3 and SMB storage can't: they aren't folders on this server."), &pal);
        } else if usable.len() > 1 || mount.is_empty() {
            ui.label(RichText::new(t("Mounted source")).font(font(12.5)).color(pal.subtle));
            for m in &usable {
                if choice_row(ui, &m.name, mount == m.id, &pal) && mount != m.id {
                    go = Some((m.id.clone(), String::new()));
                }
            }
        }
        cannot_hold(ui, v, &pal);
        let list = self.forms.people.users.chooser.as_ref().and_then(|c| c.list.clone());
        if let Some(l) = &list {
            ui.add_space(4.0);
            Frame::new().fill(pal.raised).stroke(Stroke::new(1.0, pal.border)).corner_radius(CornerRadius::same(10)).inner_margin(Margin::symmetric(12, 8)).show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                let shown = if l.path.is_empty() { l.mount_name.clone() } else { format!("{} / {}", l.mount_name, l.path) };
                ui.add(egui::Label::new(RichText::new(shown).font(mono(12.5)).color(pal.text)).wrap().selectable(true));
            });
            Frame::new().fill(pal.card).stroke(Stroke::new(1.0, pal.border)).corner_radius(CornerRadius::same(10)).inner_margin(Margin::same(6)).show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 1.0;
                let mut rows: Vec<(String, String, Icon)> = Vec::new();
                if !l.path.is_empty() {
                    rows.push((l.path.rsplit_once('/').map(|(p, _)| p.to_string()).unwrap_or_default(), t("Up one folder").into(), Icon::Up));
                }
                for f in &l.folders {
                    rows.push((if l.path.is_empty() { f.clone() } else { format!("{}/{f}", l.path) }, f.clone(), Icon::Folder));
                }
                if rows.is_empty() {
                    ui.label(RichText::new(t("No folders here.")).font(font(13.0)).color(pal.subtle));
                }
                let mut draw = |ui: &mut Ui, i: usize| {
                    let (to, label, icon) = &rows[i];
                    let (row, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 30.0), Sense::click());
                    if resp.hovered() {
                        ui.painter().rect_filled(row, CornerRadius::same(7), pal.hover);
                    }
                    icons::draw(ui.painter(), Rect::from_min_size(Pos2::new(row.min.x + 8.0, row.center().y - 8.0), egui::vec2(16.0, 16.0)), *icon, if *icon == Icon::Folder { pal.accent } else { pal.subtle });
                    let g = elided(ui.painter(), label, font(13.5), pal.text, row.width() - 40.0);
                    ui.painter().galley(Pos2::new(row.min.x + 32.0, row.center().y - g.size().y / 2.0), g, pal.text);
                    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        go = Some((l.mount.clone(), to.clone()));
                    }
                };
                // (A long list scrolls; a short one is drawn as it is.)
                if rows.len() > 8 {
                    ScrollArea::vertical().id_salt("home-folders").max_height(240.0).auto_shrink([false, true]).show_rows(ui, 30.0, rows.len(), |ui, range| range.for_each(|i| draw(ui, i)));
                } else {
                    (0..rows.len()).for_each(|i| draw(ui, i));
                }
            });
            if !l.writable {
                note(ui, t("Fileflop can't write here (it runs as user 10001 in its image). Give that user the right to write, or choose another folder."), true, &pal);
            }
            // A new folder here.
            ui.add_space(4.0);
            let mut make: Option<String> = None;
            let mut stop_new = false;
            if let Some(c) = self.forms.people.users.chooser.as_mut() {
                match &mut c.new_name {
                    Some(name) => {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            let r = ui.add(egui::TextEdit::singleline(name).hint_text(t("Name of the new folder")).desired_width((ui.available_width() - 150.0).max(120.0)).font(font(13.5)).margin(Margin::symmetric(10, 6)));
                            let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                            if soft_button(ui, t("Make"), None, &pal, false).clicked() || enter {
                                make = Some(name.clone());
                            }
                            if soft_button(ui, t("Cancel"), None, &pal, false).clicked() {
                                stop_new = true;
                            }
                        });
                    }
                    None => {
                        if l.writable && soft_button(ui, t("New folder"), Some(Icon::FolderPlus), &pal, false).clicked() {
                            c.new_name = Some(String::new());
                        }
                    }
                }
                if stop_new {
                    c.new_name = None;
                }
            }
            if let Some(name) = make {
                let body = NewMountFolder { mount: l.mount.clone(), path: l.path.clone(), name };
                self.post("/api/users/new-folder", &body, |app, r: Result<MountFolders, String>| {
                    if let Some(c) = app.forms.people.users.chooser.as_mut() {
                        match r {
                            Ok(l) => {
                                c.list = Some(l);
                                c.error = None;
                                c.new_name = None;
                            }
                            Err(e) => c.error = Some(e),
                        }
                    }
                });
            }
        } else if !mount.is_empty() && self.forms.people.users.chooser.as_ref().is_some_and(|c| c.error.is_none()) {
            ui.spinner();
        }
        if let Some(e) = self.forms.people.users.chooser.as_ref().and_then(|c| c.error.clone()) {
            note(ui, &e, true, &pal);
        }
        ui.add_space(6.0);
        small(ui, &tf("{old} Now: {place}.", &[("old", &look(OLD_FILES)), ("place", &h.place)]), &pal);
        small(ui, look(OWN_FOLDER), &pal);
        ui.add_space(6.0);
        let here = list.as_ref().filter(|l| !l.path.is_empty() && l.writable).map(|l| (l.mount.clone(), l.path.clone()));
        let (ok, cancel) = ui
            .horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let ok = ui.add_enabled_ui(here.is_some(), |ui| primary_button(ui, t("Use this folder"), None, None)).inner.clicked();
                (ok, soft_button(ui, t("Cancel"), None, &pal, false).clicked())
            })
            .inner;
        if list.as_ref().is_some_and(|l| l.path.is_empty()) {
            small(ui, t("Open the folder that should hold their files: not the whole mounted source."), &pal);
        }
        if cancel {
            self.forms.people.users.chooser = None;
            return;
        }
        if let (true, Some((mount, path))) = (ok, here) {
            self.set_home(&id, HomeChoice::Mount { mount, path }, t("Their files are in the chosen folder now"));
            return;
        }
        if let Some((mount, path)) = go {
            if let Some(c) = self.forms.people.users.chooser.as_mut() {
                c.mount = mount.clone();
                c.new_name = None;
            }
            self.chooser_at(&mount, &path);
        }
    }
}
