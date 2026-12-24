//! The control panel's Users page: a table of who has an account (with a quick search and sorting),
//! the form of one person (their details, last day, password, role, ways in, where their files are), and
//! adding a person. Syncing with the directory and the places of files: users.rs.

use super::draft::Draft;
use crate::lang::{t, tf, tl, tn};
use crate::app::{Dialog, FileflopApp};
use crate::icons::Icon;
use crate::theme::{font, Pal};
use crate::widgets::*;
use eframe::egui::{self, Align2, CornerRadius, Margin, Pos2, Rect, RichText, Sense, Stroke, Ui};
use fileflop_shared::api::{AccountRole, AdminOp, UserView};
use fileflop_shared::env::{HOME_QUOTA_MB, HOME_TEMPLATE, LDAP_SYNC_HOURS};
use std::cmp::Ordering;

fn role_of(u: &UserView) -> AccountRole {
    AccountRole::from_flags(u.admin, u.maintainer)
}

fn role_name(u: &UserView) -> &'static str {
    match role_of(u) {
        AccountRole::Member => t("Member"),
        AccountRole::Maintainer => t("Maintainer"),
        AccountRole::Admin => t("Admin"),
    }
}

fn choose_role(ui: &mut Ui, role: &mut AccountRole, allow_admin: bool) {
    ui.horizontal_wrapped(|ui| {
        ui.label(t("Role"));
        ui.radio_value(role, AccountRole::Member, t("Member"));
        ui.radio_value(role, AccountRole::Maintainer, t("Maintainer"));
        if allow_admin {
            ui.radio_value(role, AccountRole::Admin, t("Admin"));
        }
    });
}

pub const PAGE: super::Page = super::Page {
    id: "people", title: tl("Users"), line: tl("Accounts that can sign in, their role, where their files are, and when they expire."), icon: Icon::Person, draw: FileflopApp::people_page,
    kind: super::Kind::List,
    words: &[
        ("", &[tl("Find a user"), tl("New user"), tl("Username"), tl("Full name"), tl("Maintainer"), tl("E-mail"), tl("Company"), tl("Account expires"), tl("Note"), tl("Set password"), tl("Role"), tl("Disable"), tl("Linked sign-in"), tl("Delete account"), tl("Waiting for approval"), tl("Approve"), tl("Refuse"), tl("Choose a folder…"), tl("Back to the default")]),
        (tl("Where new users' files go"), &[tl("Fileflop's own storage"), tl("Folder for each user, inside it")]),
        (tl("Storage quota for everyone's files"), &[tl("Limit how much each user's files may hold")]),
        (tl("Accounts from the directory"), &[tl("Sync users now")]),
    ],
    env: &[("Where new users' files go", &[HOME_TEMPLATE]), ("Storage quota for everyone's files", &[HOME_QUOTA_MB]), ("Accounts from the directory", &[LDAP_SYNC_HOURS])],
    tag: None,
    unsaved: Some(super::Unsaved { dirty: FileflopApp::people_dirty, failed: FileflopApp::people_failed, save: FileflopApp::save_people, discard: FileflopApp::discard_people }),
};

/// A column of the table.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum Column {
    #[default]
    Name,
    Email,
    Company,
    Role,
    Made,
    LastSignIn,
    EndsOn,
}

impl Column {
    fn label(self) -> &'static str {
        match self {
            Column::Name => t("Name"),
            Column::Email => t("E-mail"),
            Column::Company => t("Company"),
            Column::Role => t("Role"),
            Column::Made => t("Added"),
            Column::LastSignIn => t("Last sign-in"),
            Column::EndsOn => t("Expires"),
        }
    }
    /// Its width; the name takes what is left.
    fn width(self) -> f32 {
        match self {
            Column::Name => 0.0,
            Column::Email => 160.0,
            Column::Company => 104.0,
            Column::Role => 98.0,
            Column::Made => 92.0,
            Column::LastSignIn => 124.0,
            Column::EndsOn => 92.0,
        }
    }
}

/// The columns besides the name, in the order shown.
const COLUMNS: [Column; 6] = [Column::Email, Column::Company, Column::Role, Column::Made, Column::LastSignIn, Column::EndsOn];
/// Which go first when the window is too narrow for all of them (the role and the e-mail move under the name;
/// everything is in the person's form).
const LEAVE_FIRST: [Column; 6] = [Column::Role, Column::Company, Column::Made, Column::Email, Column::EndsOn, Column::LastSignIn];
const NAME_AT_LEAST: f32 = 180.0;
const ROW: f32 = 46.0;

/// The Users page's own state: the quick search, the order, and the person whose form is open.
#[derive(Default)]
pub struct PeopleForm {
    pub search: String,
    pub sort: Column,
    /// Biggest or latest first.
    pub down: bool,
    pub open: Option<PersonForm>,
    /// A person just added, whose page opens once the list has them.
    pub open_named: Option<String>,
    /// Forms of people left with something typed and not saved: found again when they are opened.
    pub kept: Vec<PersonForm>,
    /// Syncing with the directory, where people's files are (users.rs).
    pub users: super::users::UsersState,
    /// The person waiting for approval whose Refuse was pressed once (it asks first).
    pub refusing: Option<String>,
}

/// One person's details as typed in their form, not saved yet.
#[derive(Clone, Default)]
pub struct PersonForm {
    pub id: String,
    pub display: String,
    pub email: String,
    pub company: String,
    pub note: String,
    pub ends_on: String,
    pub error: Option<String>,
    saved: Option<[String; 5]>,
}

impl PersonForm {
    pub(super) fn of(u: &UserView) -> PersonForm {
        let mut f = PersonForm { id: u.id.clone(), ..Default::default() };
        f.load(PersonForm::snap_of(u));
        f
    }
    fn snap_of(u: &UserView) -> [String; 5] {
        [u.display.clone(), u.email.clone(), u.company.clone(), u.note.clone(), u.ends_on.clone()]
    }
}

impl Draft for PersonForm {
    /// Name, address, company, note, last day.
    type Snap = [String; 5];
    fn snap(&self) -> [String; 5] {
        [self.display.clone(), self.email.clone(), self.company.clone(), self.note.clone(), self.ends_on.clone()]
    }
    fn put(&mut self, s: [String; 5]) {
        [self.display, self.email, self.company, self.note, self.ends_on] = s;
    }
    fn saved(&self) -> Option<&[String; 5]> {
        self.saved.as_ref()
    }
    fn set_saved(&mut self, s: [String; 5]) {
        self.saved = Some(s);
    }
}

impl PeopleForm {
    /// Opens a person's form: the one kept with what was typed for them, else a new one.
    pub fn open_form(&mut self, u: &UserView) {
        self.leave();
        let f = match self.kept.iter().position(|f| f.id == u.id) {
            Some(i) => self.kept.remove(i),
            None => PersonForm::of(u),
        };
        self.open = Some(f);
    }

    /// Closes the form shown, keeping it when something typed isn't saved.
    pub fn leave(&mut self) {
        if let Some(f) = self.open.take().filter(|f| f.dirty()) {
            self.kept.push(f);
        }
    }
}

/// "3 Mar 2026"; 0: `none`.
fn day_of(secs: u64, none: &str) -> String {
    fileflop_shared::model::day_of(secs).unwrap_or_else(|| none.into())
}

fn last_day(ends_on: &str) -> String {
    fileflop_shared::model::day_text(ends_on)
}

fn last_sign_in(secs: u64) -> String {
    if secs == 0 {
        t("never").into()
    } else {
        fileflop_shared::model::human_time(secs)
    }
}

fn how_they_sign_in(u: &UserView) -> &'static str {
    match (u.has_password, u.linked, u.directory) {
        (_, true, true) => t("OIDC and LDAP"),
        (_, true, false) => t("signs in through OIDC"),
        (_, false, true) => t("signs in through LDAP"),
        (true, false, false) => t("signs in with a password"),
        (false, false, false) => t("no password yet"),
    }
}

/// The same for the "Sign-in" row of the account card (begins with a capital).
fn how_they_sign_in_row(u: &UserView) -> &'static str {
    match (u.has_password, u.linked, u.directory) {
        (_, true, true) => t("OIDC and LDAP"),
        (_, true, false) => t("Through OIDC"),
        (_, false, true) => t("Through LDAP"),
        (true, false, false) => t("With a password"),
        (false, false, false) => t("No password yet"),
    }
}

/// Empty texts go last whichever way the column is sorted.
fn by_text(a: &str, b: &str, down: bool) -> Ordering {
    match (a.is_empty(), b.is_empty()) {
        (true, false) => Ordering::Greater,
        (false, true) => Ordering::Less,
        _ => {
            let o = a.to_lowercase().cmp(&b.to_lowercase());
            if down {
                o.reverse()
            } else {
                o
            }
        }
    }
}

/// The people who wait for approval, those who asked first at the top.
pub(super) fn waiting(users: &[UserView]) -> Vec<UserView> {
    let mut list: Vec<UserView> = users.iter().filter(|u| u.waiting).cloned().collect();
    list.sort_by_key(|u| u.made);
    list
}

/// The table's people: everyone but those waiting for approval (they have a card of their own above it).
fn sorted(users: &[UserView], search: &str, sort: Column, down: bool) -> Vec<UserView> {
    let q = search.trim().to_lowercase();
    let mut list: Vec<UserView> = users.iter().filter(|u| !u.waiting).filter(|u| q.is_empty() || [&u.name, &u.display, &u.email, &u.company, &u.note].iter().any(|t| t.to_lowercase().contains(&q))).cloned().collect();
    let flip = |o: Ordering| if down { o.reverse() } else { o };
    list.sort_by(|a, b| {
        let o = match sort {
            Column::Name => flip(a.shown_name().to_lowercase().cmp(&b.shown_name().to_lowercase())),
            Column::Email => by_text(&a.email, &b.email, down),
            Column::Company => by_text(&a.company, &b.company, down),
            Column::Role => flip(role_of(b).cmp(&role_of(a))),
            Column::Made => flip(a.made.cmp(&b.made)),
            Column::LastSignIn => flip(a.last_sign_in.cmp(&b.last_sign_in)),
            Column::EndsOn => by_text(&a.ends_on, &b.ends_on, down),
        };
        o.then_with(|| a.shown_name().to_lowercase().cmp(&b.shown_name().to_lowercase()))
    });
    list
}

/// The round first letter in front of a name.
fn initial(ui: &Ui, center: Pos2, radius: f32, u: &UserView, pal: &Pal) {
    ui.painter().circle_filled(center, radius, pal.accent_soft);
    let letter = u.shown_name().chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default();
    ui.painter().text(center, Align2::CENTER_CENTER, letter, font(radius), pal.accent);
}

impl FileflopApp {
    fn people_page(&mut self, ui: &mut Ui) {
        // The form of one person, in place of the table, while it is open and they are still there.
        if let Some(id) = self.forms.people.open.as_ref().map(|f| f.id.clone()) {
            match self.admin.users.iter().find(|u| u.id == id).cloned() {
                Some(u) => {
                    if let Some(f) = self.forms.people.open.as_mut() {
                        f.load(PersonForm::snap_of(&u));
                    }
                    return self.person_page(ui, &u);
                }
                None if !self.admin.users.is_empty() => self.forms.people.open = None,
                None => {}
            }
        }
        let pal = self.pal;
        if self.forms.adding == Some("people") {
            return self.new_person_view(ui);
        }
        if let Some(name) = self.forms.people.open_named.take() {
            match self.admin.users.iter().find(|u| u.name == name).cloned() {
                Some(u) => {
                    self.forms.people.open_form(&u);
                    return self.person_page(ui, &u);
                }
                None => self.forms.people.open_named = Some(name),
            }
        }
        self.waiting_card(ui);
        card(ui, &pal, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.set_min_height(36.0);
                let count = self.admin.users.iter().filter(|u| !u.waiting).count();
                let words = tn(count, "1 user", "{n} users");
                let button = text_width(ui.painter(), t("New user"), font(14.5)) + 62.0;
                let words_w = text_width(ui.painter(), &words, font(12.5)) + 12.0;
                ui.add(egui::TextEdit::singleline(&mut self.forms.people.search).hint_text(t("Find a user")).desired_width((ui.available_width() - words_w - button - 8.0).clamp(110.0, 320.0)).font(font(13.5)).margin(Margin::symmetric(10, 6)));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if primary_button(ui, t("New user"), Some(Icon::Plus), None).clicked() {
                        self.forms.adding = Some("people");
                        self.forms.user_error = None;
                    }
                    ui.label(RichText::new(words).font(font(12.5)).color(pal.subtle));
                });
            });
            ui.add_space(8.0);
            self.people_table(ui);
        });
        // Under the table: where new users' files go, and the accounts from the directory.
        self.users_cards(ui);
    }

    fn people_table(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let me = self.user.as_ref().map(|u| u.id.clone()).unwrap_or_default();
        // (Room at the right end for the arrow that says a row opens.)
        let width = ui.available_width() - 28.0;
        // The columns that fit, the name taking the rest.
        let mut shown: Vec<Column> = COLUMNS.to_vec();
        for c in LEAVE_FIRST {
            if width - shown.iter().map(|c| c.width()).sum::<f32>() >= NAME_AT_LEAST {
                break;
            }
            shown.retain(|s| *s != c);
        }
        let w_name = width - shown.iter().map(|c| c.width()).sum::<f32>();
        let email_in_name = !shown.contains(&Column::Email);
        let role_in_name = !shown.contains(&Column::Role);

        // The column names; a click sorts, a second click turns the order round.
        let (head, _) = ui.allocate_exact_size(egui::vec2(width, 28.0), Sense::hover());
        let mut x = head.min.x;
        for c in std::iter::once(Column::Name).chain(shown.iter().copied()) {
            let w = if c == Column::Name { w_name } else { c.width() };
            let r = Rect::from_min_size(Pos2::new(x, head.min.y), egui::vec2(w, head.height()));
            let resp = ui.interact(r, ui.scope_id().with(("people-col", c.label())), Sense::click());
            let on = self.forms.people.sort == c;
            let ink = if on { pal.accent } else if resp.hovered() { pal.text } else { pal.faint };
            let tx = if c == Column::Name { r.min.x + 10.0 } else { r.min.x };
            let tw = text_width(ui.painter(), c.label(), font(12.0));
            ui.painter().text(Pos2::new(tx, r.center().y), Align2::LEFT_CENTER, c.label(), font(12.0), ink);
            if on {
                let a = Rect::from_min_size(Pos2::new(tx + tw + 5.0, r.center().y - 5.0), egui::vec2(10.0, 10.0));
                let (top, bottom) = (a.min.y + 1.0, a.max.y - 1.0);
                let (tip, base) = if self.forms.people.down { (bottom, top) } else { (top, bottom) };
                ui.painter().add(egui::Shape::line(vec![Pos2::new(a.min.x, base), Pos2::new(a.center().x, tip), Pos2::new(a.max.x, base)], Stroke::new(1.5, ink)));
            }
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                if on {
                    self.forms.people.down = !self.forms.people.down;
                } else {
                    self.forms.people.sort = c;
                    // Dates: the latest first.
                    self.forms.people.down = matches!(c, Column::Made | Column::LastSignIn);
                }
            }
            x += w;
        }
        ui.painter().hline(head.x_range(), head.max.y, Stroke::new(1.0, pal.border));
        ui.add_space(2.0);

        let list = sorted(&self.admin.users, &self.forms.people.search, self.forms.people.sort, self.forms.people.down);
        if list.is_empty() {
            ui.add_space(6.0);
            small(ui, if self.admin.users.iter().all(|u| u.waiting) { t("No users yet.") } else { t("Nobody matches that.") }, &pal);
            return;
        }
        ui.spacing_mut().item_spacing.y = 2.0;
        for u in list {
            let (rect, resp) = ui.allocate_exact_size(egui::vec2(width + 28.0, ROW), Sense::click());
            if !ui.is_rect_visible(rect) {
                continue;
            }
            let p = ui.painter().clone();
            if resp.hovered() {
                p.rect_filled(rect, CornerRadius::same(9), pal.hover);
            }
            row_chevron(&p, rect, &pal);
            let off = u.disabled || u.ended;
            initial(ui, Pos2::new(rect.min.x + 24.0, rect.center().y), 13.0, &u, &pal);
            let name_x = rect.min.x + 46.0;
            let name_w = w_name - 56.0;
            let shown_name = if u.id == me { tf("{name} (you)", &[("name", &u.shown_name())]) } else { u.shown_name().to_string() };
            let g = elided(&p, &shown_name, font(14.0), if off { pal.faint } else { pal.text }, name_w);
            p.galley(Pos2::new(name_x, rect.min.y + 6.0), g, pal.text);
            let mut second = vec![u.name.clone()];
            if u.disabled {
                second.push(t("disabled").to_string());
            } else if u.ended {
                second.push(t("expired").to_string());
            }
            if role_in_name {
                second.push(role_name(&u).to_string());
            }
            if email_in_name && !u.email.is_empty() {
                second.push(u.email.clone());
            }
            let g = elided(&p, &second.join(" · "), font(11.5), pal.faint, name_w);
            p.galley(Pos2::new(name_x, rect.min.y + 25.0), g, pal.faint);
            let mut x = rect.min.x + w_name;
            for c in &shown {
                let (text, ink) = match c {
                    Column::Email => (u.email.clone(), pal.subtle),
                    Column::Company => (u.company.clone(), pal.subtle),
                    Column::Role => (role_name(&u).to_string(), pal.subtle),
                    Column::Made => (day_of(u.made, t("not known")), pal.subtle),
                    Column::LastSignIn => (last_sign_in(u.last_sign_in), pal.subtle),
                    Column::EndsOn => (if u.ends_on.is_empty() { "—".into() } else { last_day(&u.ends_on) }, if u.ended { pal.danger } else { pal.subtle }),
                    Column::Name => (String::new(), pal.subtle),
                };
                let g = elided(&p, &text, font(13.0), ink, c.width() - 10.0);
                p.galley(Pos2::new(x, rect.center().y - g.size().y / 2.0), g, ink);
                x += c.width();
            }
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                self.forms.people.open_form(&u);
                self.forms.reset = None;
                self.forms.directory.ways = None;
            }
        }
    }

    /// People who signed in through OIDC or LDAP without being named or in a group, while others may ask for
    /// access: one row each, with Approve and Refuse (which asks first). Only while someone waits.
    fn waiting_card(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let list = waiting(&self.admin.users);
        if list.is_empty() {
            return;
        }
        let mut ops: Vec<AdminOp> = Vec::new();
        card(ui, &pal, |ui| {
            ui.set_min_width(ui.available_width());
            caption(ui, &tf("Waiting for approval ({n})", &[("n", &list.len())]), &pal);
            ui.add_space(2.0);
            small(ui, t("They signed in through OIDC or LDAP but aren't named or in a group. Approved, they can sign in from now on."), &pal);
            ui.add_space(6.0);
            ui.spacing_mut().item_spacing.y = 2.0;
            for u in &list {
                let width = ui.available_width();
                let approve_w = text_width(ui.painter(), t("Approve"), font(14.0)) + 34.0;
                let refuse_w = text_width(ui.painter(), t("Refuse"), font(14.0)) + 34.0;
                let buttons = approve_w + refuse_w + 8.0;
                // (In a small window the buttons go under the name, so the name keeps its room.)
                let stacked = width - buttons < 240.0;
                let text_w = if stacked { width } else { width - buttons - 8.0 };
                let (mut approve, mut refuse) = (false, false);
                ui.horizontal(|ui| {
                    let (rect, _) = ui.allocate_exact_size(egui::vec2(text_w, ROW), Sense::hover());
                    let p = ui.painter().clone();
                    initial(ui, Pos2::new(rect.min.x + 24.0, rect.center().y), 13.0, u, &pal);
                    let name_x = rect.min.x + 46.0;
                    let name_w = rect.max.x - name_x - 4.0;
                    let g = elided(&p, u.shown_name(), font(14.0), pal.text, name_w);
                    p.galley(Pos2::new(name_x, rect.min.y + 6.0), g, pal.text);
                    let way = match (u.linked, u.directory) {
                        (true, true) => t("OIDC and LDAP"),
                        (true, false) => "OIDC",
                        (false, true) => "LDAP",
                        (false, false) => "",
                    };
                    let asked = tf("asked {when}", &[("when", &day_of(u.made, t("not known")))]);
                    // (A sign-in name that is the address already says it once.)
                    let email = if u.email.eq_ignore_ascii_case(&u.name) { "" } else { u.email.as_str() };
                    let second: Vec<&str> = [u.name.as_str(), email, way, asked.as_str()].into_iter().filter(|s| !s.is_empty()).collect();
                    let g = elided(&p, &second.join(" · "), font(11.5), pal.faint, name_w);
                    p.galley(Pos2::new(name_x, rect.min.y + 25.0), g, pal.faint);
                    if !stacked {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            refuse = soft_button(ui, t("Refuse"), None, &pal, true).clicked();
                            approve = soft_button(ui, t("Approve"), Some(Icon::Check), &pal, false).clicked();
                        });
                    }
                });
                if stacked {
                    ui.horizontal(|ui| {
                        ui.add_space(46.0);
                        ui.spacing_mut().item_spacing.x = 8.0;
                        approve = soft_button(ui, t("Approve"), Some(Icon::Check), &pal, false).clicked();
                        refuse = soft_button(ui, t("Refuse"), None, &pal, true).clicked();
                    });
                    ui.add_space(6.0);
                }
                if approve {
                    ops.push(AdminOp::Approve { id: u.id.clone() });
                }
                if refuse {
                    self.forms.people.refusing = Some(u.id.clone());
                }
                if self.forms.people.refusing.as_deref() == Some(u.id.as_str()) {
                    match revoke_step(ui, t("Refuse"), &tf("Refuse {name}? They can't ask again until you let them.", &[("name", &u.name)]), &pal) {
                        Some(true) => {
                            ops.push(AdminOp::Refuse { id: u.id.clone() });
                            self.forms.people.refusing = None;
                        }
                        Some(false) => self.forms.people.refusing = None,
                        None => {}
                    }
                }
            }
        });
        ui.add_space(10.0);
        for op in ops {
            let approved = matches!(op, AdminOp::Approve { .. });
            self.admin_op(op, move |app, r| match r {
                Ok(()) => app.toast(if approved { t("Approved: they can sign in now") } else { t("Refused") }),
                Err(e) => app.oops(e),
            });
        }
    }

    /// The form of a new user, as a view of its own; once added, their page opens.
    fn new_person_view(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let esc = self.esc_goes_back();
        if view_head(ui, t("Users"), t("New user"), &[], t("An account that signs in with a password. People of OIDC or LDAP get theirs at their first sign-in."), None, esc, &pal) {
            self.forms.adding = None;
            self.forms.user_error = None;
            return;
        }
        super::one_card(ui, |ui| self.add_person_card(ui));
    }

    fn add_person_card(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        card(ui, &pal, |ui| {
            ui.set_min_width(ui.available_width());
            let f = &mut self.forms;
            field_pair(ui, |ui| _ = field(ui, t("Username"), &mut f.user_name, false, "riley", &pal), |ui| _ = field(ui, t("Full name (optional)"), &mut f.user_display, false, "Riley Reader", &pal));
            field(ui, t("Password"), &mut self.forms.user_password, true, t("At least 8 characters"), &pal);
            ui.add_space(2.0);
            choose_role(ui, &mut self.forms.user_role, true);
            if let Some(e) = &self.forms.user_error {
                note(ui, e, true, &pal);
            }
            ui.add_space(6.0);
            let (ok, cancel) = form_buttons(ui, t("Add user"), &pal);
            if cancel {
                self.forms.adding = None;
                self.forms.user_error = None;
            }
            if ok {
                let f = &self.forms;
                let op = AdminOp::AddPerson { name: f.user_name.clone(), display: f.user_display.clone(), password: f.user_password.clone(), admin: f.user_role == AccountRole::Admin, maintainer: f.user_role == AccountRole::Maintainer };
                let who = if f.user_display.trim().is_empty() { f.user_name.trim().to_string() } else { f.user_display.trim().to_string() };
                let name = f.user_name.trim().to_string();
                self.admin_op(op, move |app, r| match r {
                    Ok(()) => {
                        // (The next thing is nearly always their details or groups: their page opens.)
                        app.forms.people.open_named = Some(name);
                        app.forms.user_name.clear();
                        app.forms.user_display.clear();
                        app.forms.user_password.clear();
                        app.forms.user_role = AccountRole::Member;
                        app.forms.user_error = None;
                        app.forms.adding = None;
                        app.toast(tf("{name} added", &[("name", &who)]));
                    }
                    Err(e) => app.forms.user_error = Some(e),
                });
            }
        });
    }

    /// One person: what is known about them, their details to change, and what they may do.
    fn person_page(&mut self, ui: &mut Ui, u: &UserView) {
        let pal = self.pal;
        let me = self.user.as_ref().map(|m| m.id.clone()).unwrap_or_default();
        let mut ops: Vec<AdminOp> = Vec::new();
        let mut tags = vec![(role_name(u).to_string(), pal.subtle)];
        if u.id == me {
            tags.push((t("you").into(), pal.subtle));
        }
        if u.disabled {
            tags.push((t("disabled").into(), pal.subtle));
        }
        if u.ended {
            tags.push((t("expired").into(), pal.danger));
        }
        let line = tf("Username {name} · {how} · added {added} · last sign-in {last}", &[("name", &u.name), ("how", &how_they_sign_in(u)), ("added", &day_of(u.made, t("not known"))), ("last", &last_sign_in(u.last_sign_in))]);
        let esc = self.esc_goes_back();
        if view_head(ui, t("Users"), u.shown_name(), &tags, &line, None, esc, &pal) {
            self.forms.people.leave();
            self.forms.people.users.chooser = None;
            return;
        }
        if u.ended {
            note(ui, &tf("Expired on {date}: they can't sign in. Choose a later date, or Never, to let them in again.", &[("date", &last_day(&u.ends_on))]), true, &pal);
            ui.add_space(10.0);
        }
        // Details and where their files are; beside them the account and what they may do.
        super::panel_cards(
            ui,
            self,
            |app, ui| {
                app.person_details_card(ui);
                // (users.rs)
                app.person_home_card(ui, u);
            },
            |app, ui| {
                app.person_account_card(ui, u, &me, &mut ops);
                ui.add_space(10.0);
                app.person_rights(ui, &u.id, u.admin, &u.rights);
                if !u.admin || u.maintainer {
                    app.audit_grant(ui, &u.id, false, u.audit_log);
                }
            },
        );

        // (Last, alone at the right under a line, so it isn't pressed in passing; what it means is asked.)
        if u.id != me && view_end(ui, t("Delete account"), None, &pal) {
            self.dialog = Some(Dialog::RemoveUser { id: u.id.clone(), name: u.shown_name().to_string() });
        }

        for op in ops {
            self.admin_op(op, |app, r| {
                if let Err(e) = r {
                    app.oops(e);
                }
            });
        }
    }

    /// A person's details to change: name, address, company, last day, a note.
    fn person_details_card(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        card(ui, &pal, |ui| {
            ui.set_min_width(ui.available_width());
            caption(ui, t("Details"), &pal);
            ui.add_space(4.0);
            let Some(f) = self.forms.people.open.as_mut() else { return };
            let two = ui.available_width() >= 460.0;
            let pair = |ui: &mut Ui, a: &mut dyn FnMut(&mut Ui), b: &mut dyn FnMut(&mut Ui)| {
                if two {
                    ui.columns(2, |cols| {
                        a(&mut cols[0]);
                        b(&mut cols[1]);
                    });
                } else {
                    a(ui);
                    b(ui);
                }
            };
            {
                let (display, email) = (&mut f.display, &mut f.email);
                pair(ui, &mut |ui| _ = field(ui, t("Full name"), display, false, "", &pal), &mut |ui| _ = field(ui, t("E-mail"), email, false, "", &pal));
            }
            {
                let (company, ends_on) = (&mut f.company, &mut f.ends_on);
                pair(ui, &mut |ui| _ = field(ui, t("Company"), company, false, "", &pal), &mut |ui| _ = date_field(ui, t("Account expires"), ends_on, t("Never"), &pal));
            }
            ui.label(RichText::new(t("Note")).font(font(12.5)).color(pal.subtle));
            ui.add(egui::TextEdit::multiline(&mut f.note).desired_rows(3).desired_width(f32::INFINITY).font(font(14.0)).margin(Margin::symmetric(10, 7)));
            small(ui, t("After this date they can't sign in, and pages they have open stop working. Only admins see the e-mail address."), &pal);
            if let Some(e) = &f.error {
                note(ui, e, true, &pal);
            }
            ui.add_space(6.0);
            if ui.add_enabled_ui(f.dirty(), |ui| primary_button(ui, t("Save"), None, None)).inner.clicked() {
                let id = f.id.clone();
                self.save_details(&id);
            }
        });
    }

    /// Sends the details typed for a person (the form shown, or one kept).
    fn save_details(&mut self, id: &str) {
        let p = &self.forms.people;
        let Some(f) = p.open.iter().chain(p.kept.iter()).find(|f| f.id == id) else { return };
        let sent = f.snap();
        let op = AdminOp::SetDetails { id: f.id.clone(), display: f.display.clone(), email: f.email.clone(), company: f.company.clone(), note: f.note.clone(), ends_on: f.ends_on.clone() };
        let key = id.to_string();
        self.admin_op(op, move |app, r| {
            let p = &mut app.forms.people;
            let f = p.open.iter_mut().chain(p.kept.iter_mut()).find(|f| f.id == key);
            match (r, f) {
                (Ok(()), Some(f)) => {
                    f.error = None;
                    f.sent(sent, "");
                    app.forms.people.kept.retain(|f| f.dirty());
                    app.toast(t("Saved"));
                }
                (Ok(()), None) => app.toast(t("Saved")),
                (Err(e), Some(f)) => f.error = Some(e),
                (Err(e), None) => app.oops(e),
            }
        });
    }

    /// Something typed for a person isn't saved: details or rights.
    fn people_dirty(&self) -> bool {
        let p = &self.forms.people;
        let users: Vec<&str> = self.admin.users.iter().map(|u| u.id.as_str()).collect();
        p.open.iter().chain(p.kept.iter()).any(|f| f.dirty() && users.contains(&f.id.as_str())) || self.forms.groups.rights.iter().any(|d| users.contains(&d.id.as_str()) && d.dirty()) || self.forms.quotas.dirty(&[super::quota::HOMES])
    }

    fn people_failed(&self) -> bool {
        let p = &self.forms.people;
        let users: Vec<&str> = self.admin.users.iter().map(|u| u.id.as_str()).collect();
        p.open.iter().chain(p.kept.iter()).any(|f| f.dirty() && f.error.is_some() && users.contains(&f.id.as_str())) || self.forms.groups.rights.iter().any(|d| users.contains(&d.id.as_str()) && d.dirty() && d.error.is_some()) || self.forms.quotas.failed(&[super::quota::HOMES])
    }

    /// Saves what is typed for people: the details, then the rights, of each one changed.
    fn save_people(&mut self) {
        let p = &self.forms.people;
        let ids: Vec<String> = p.open.iter().chain(p.kept.iter()).filter(|f| f.dirty()).map(|f| f.id.clone()).collect();
        for id in ids {
            self.save_details(&id);
        }
        for u in self.admin.users.clone() {
            if self.forms.groups.rights_dirty(&u.id) {
                self.save_rights(&u.id, false);
            }
        }
        if self.forms.quotas.dirty(&[super::quota::HOMES]) {
            self.save_quota(super::quota::HOMES);
        }
    }

    fn discard_people(&mut self) {
        let p = &mut self.forms.people;
        for f in p.open.iter_mut() {
            f.discard();
            f.error = None;
        }
        p.kept.clear();
        let users: Vec<String> = self.admin.users.iter().map(|u| u.id.clone()).collect();
        for d in self.forms.groups.rights.iter_mut().filter(|d| users.contains(&d.id)) {
            d.discard();
            d.error = None;
        }
        self.forms.quotas.discard(&[super::quota::HOMES]);
    }

    /// A person's account: a password, the role, disabled or not, their linked sign-in, and deleting it.
    fn person_account_card(&mut self, ui: &mut Ui, u: &UserView, me: &str, ops: &mut Vec<AdminOp>) {
        let pal = self.pal;
        card(ui, &pal, |ui| {
            ui.set_min_width(ui.available_width());
            caption(ui, t("Account"), &pal);
            ui.add_space(4.0);
            // One fact a row, with what changes it at the right; each acts at once.
            let mut role = role_of(u);
            choose_role(ui, &mut role, u.id != me || !u.maintainer);
            if role != role_of(u) {
                ops.push(AdminOp::SetRole { id: u.id.clone(), admin: role == AccountRole::Admin, maintainer: role == AccountRole::Maintainer });
            }
            // (Someone who signs in through the organisation or the directory needs no Fileflop password;
            // one who has one already can still be given another.)
            let how = how_they_sign_in_row(u);
            if fact_row(ui, t("Sign-in"), how, (u.has_password || !u.linked).then_some(t("Set password")), &pal) {
                self.forms.reset = Some((u.id.clone(), String::new()));
            }
            if self.admin.directory.settings.enabled || u.directory || u.linked {
                let linked = match (u.linked, u.directory) {
                    (true, true) => t("OIDC and LDAP"),
                    (true, false) => "OIDC",
                    (false, true) => "LDAP",
                    (false, false) => t("Not linked"),
                };
                if fact_row(ui, t("Linked sign-in"), linked, Some(t("Link…")), &pal) {
                    let open = self.forms.directory.ways.as_ref().map(|(id, _)| *id == u.id).unwrap_or(false);
                    self.forms.directory.ways = if open { None } else { Some((u.id.clone(), String::new())) };
                }
            }
            let access = if u.disabled { t("Disabled") } else if u.ended { t("Expired") } else if u.approved { t("Approved by an admin") } else { t("Can sign in") };
            if fact_row(ui, t("Access"), access, (u.id != me).then_some(if u.disabled { t("Enable") } else { t("Disable") }), &pal) {
                ops.push(AdminOp::SetDisabled { id: u.id.clone(), disabled: !u.disabled });
            }
            if self.forms.reset.as_ref().map(|(id, _)| *id == u.id).unwrap_or(false) {
                let mut done = false;
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    if let Some((_, pw)) = &mut self.forms.reset {
                        ui.add(egui::TextEdit::singleline(pw).password(true).hint_text(t("New password")).desired_width(220.0).font(font(13.5)).margin(Margin::symmetric(10, 6)));
                    }
                    if soft_button(ui, t("Save"), None, &pal, false).clicked() {
                        let pw = self.forms.reset.as_ref().map(|(_, p)| p.clone()).unwrap_or_default();
                        ops.push(AdminOp::SetPassword { id: u.id.clone(), password: pw, current: String::new() });
                        done = true;
                    }
                    if soft_button(ui, t("Cancel"), None, &pal, false).clicked() {
                        done = true;
                    }
                });
                if done {
                    self.forms.reset = None;
                }
            }
            if self.forms.directory.ways.as_ref().map(|(id, _)| *id == u.id).unwrap_or(false) {
                ui.add_space(6.0);
                self.ways_row(ui, u, ops);
            }
        });
    }

    /// Link the person to someone of the directory, or take a way in away.
    fn ways_row(&mut self, ui: &mut Ui, u: &UserView, ops: &mut Vec<AdminOp>) {
        let pal = self.pal;
        let enabled = self.admin.directory.settings.enabled;
        ui.horizontal_wrapped(|ui| {
            if u.directory {
                small(ui, t("Signs in through LDAP."), &pal);
                if soft_button(ui, t("Unlink LDAP"), None, &pal, false).clicked() {
                    ops.push(AdminOp::Unlink { id: u.id.clone(), directory: true });
                }
            } else if enabled {
                if let Some((_, name)) = &mut self.forms.directory.ways {
                    ui.add(egui::TextEdit::singleline(name).hint_text(t("LDAP username")).desired_width(220.0).font(font(13.5)).margin(Margin::symmetric(10, 6)));
                }
                if soft_button(ui, t("Link"), None, &pal, false).clicked() {
                    let name = self.forms.directory.ways.as_ref().map(|(_, n)| n.clone()).unwrap_or_default();
                    ops.push(AdminOp::LinkDirectory { id: u.id.clone(), name });
                }
            }
            if u.linked && soft_button(ui, t("Unlink OIDC"), None, &pal, false).clicked() {
                ops.push(AdminOp::Unlink { id: u.id.clone(), directory: false });
            }
        });
        if !u.has_password && (u.directory as u8 + u.linked as u8) == 1 {
            // (Red: it locks someone out.)
            note(ui, t("Without a password, unlinking leaves this person no way in."), true, &pal);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn person(name: &str, email: &str, made: u64, admin: bool) -> UserView {
        UserView { audit_log: false, maintainer: false, id: name.into(), name: name.into(), display: String::new(), admin, has_password: true, linked: false, disabled: false, home: String::new(), directory: false, email: email.into(), company: String::new(), note: String::new(), made, last_sign_in: 0, ends_on: String::new(), ended: false, rights: Default::default(), waiting: false, approved: false }
    }

    #[test]
    fn the_table_finds_and_sorts() {
        let all = [person("casey", "", 30, false), person("alice", "alice@example.com", 10, true), person("riley", "riley@example.org", 20, false)];
        let names = |l: Vec<UserView>| l.into_iter().map(|u| u.name).collect::<Vec<_>>();
        assert_eq!(names(sorted(&all, "", Column::Name, false)), ["alice", "casey", "riley"]);
        assert_eq!(names(sorted(&all, "", Column::Name, true)), ["riley", "casey", "alice"]);
        assert_eq!(names(sorted(&all, "", Column::Made, true)), ["casey", "riley", "alice"]);
        assert_eq!(names(sorted(&all, "", Column::Role, false)), ["alice", "casey", "riley"]);
        // Without an address: last, either way round.
        assert_eq!(names(sorted(&all, "", Column::Email, false)), ["alice", "riley", "casey"]);
        assert_eq!(names(sorted(&all, "", Column::Email, true)), ["riley", "alice", "casey"]);
        assert_eq!(names(sorted(&all, "EXAMPLE.ORG", Column::Name, false)), ["riley"]);
        assert!(sorted(&all, "nobody", Column::Name, false).is_empty());
        // Someone waiting for approval is on a card of their own, not in the table.
        let mut all = all.to_vec();
        all.push(UserView { waiting: true, made: 5, ..person("drew", "", 40, false) });
        all.push(UserView { waiting: true, ..person("blake", "", 3, false) });
        assert_eq!(names(sorted(&all, "", Column::Name, false)), ["alice", "casey", "riley"]);
        assert_eq!(names(waiting(&all)), ["blake", "drew"], "who asked first, first");
    }

    /// The texts a frame drew.
    fn drawn(mut out: egui::FullOutput) -> Vec<String> {
        out.textures_delta.clear();
        fn walk(shape: &egui::Shape, into: &mut Vec<String>) {
            match shape {
                egui::Shape::Text(t) => into.push(t.galley.text().to_string()),
                egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, into)),
                _ => {}
            }
        }
        let mut texts = Vec::new();
        out.shapes.iter().for_each(|c| walk(&c.shape, &mut texts));
        texts
    }

    #[test]
    fn audit_readers_get_only_the_log_and_maintainers_need_a_grant() {
        let mut app = FileflopApp::new(&egui::Context::default());
        let mut me = fileflop_shared::api::Me { maintainer: false, audit_log: true, id: "reader".into(), name: "reader".into(), display: String::new(), admin: false, has_password: true, linked: false, directory: false };
        app.user = Some(me.clone());
        for page in crate::panel::pages() {
            assert_eq!(app.may_open_panel_page(page.id), page.id == "log");
        }
        me.admin = true;
        me.maintainer = true;
        me.audit_log = false;
        app.user = Some(me);
        assert!(app.may_open_panel_page("people"));
        assert!(!app.may_open_panel_page("log"));
    }

    #[test]
    fn people_waiting_for_approval_have_a_card_and_a_count_in_the_menu() {
        use fileflop_shared::api::Me;
        let ctx = egui::Context::default();
        let mut app = FileflopApp::new(&ctx);
        app.user = Some(Me { maintainer: false, audit_log: false, id: "sam".into(), name: "sam".into(), display: String::new(), admin: true, has_password: true, linked: false, directory: false });
        app.admin.users = vec![
            person("sam", "", 1, true),
            person("alice", "alice@example.com", 2, false),
            UserView { waiting: true, directory: true, display: "Blake Rivers".into(), ..person("blake", "blake@example.com", 3, false) },
            UserView { waiting: true, linked: true, display: "Quinn Example".into(), ..person("quinn", "", 4, false) },
        ];
        app.place = crate::app::Place::Panel;
        app.panel.page = "people";
        let raw = || egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1280.0, 800.0))), ..Default::default() };
        let mut texts = Vec::new();
        for _ in 0..3 {
            texts = drawn(ctx.run_ui(raw(), |ui| app.frame(ui)));
        }
        let has = |w: &str| texts.iter().any(|t| t == w);
        assert!(has("WAITING FOR APPROVAL (2)") || has("Waiting for approval (2)"), "{texts:?}");
        assert!(has("Blake Rivers") && has("Quinn Example"));
        assert_eq!(texts.iter().filter(|t| *t == "Approve").count(), 2);
        assert!(has("2 users"), "those waiting aren't counted as users: {texts:?}");
        assert!(has("2"), "the menu's Users row counts them");
        // Nobody waiting: no card.
        app.admin.users.retain(|u| !u.waiting);
        for _ in 0..2 {
            texts = drawn(ctx.run_ui(raw(), |ui| app.frame(ui)));
        }
        assert!(!texts.iter().any(|t| t.to_lowercase().starts_with("waiting for approval")) && !texts.iter().any(|t| t == "Approve"));
    }
}
