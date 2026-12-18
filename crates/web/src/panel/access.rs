//! Two cards of the control panel's Sign-in page: what the sign-in screen shows first, and who may sign in
//! through the provider (OpenID Connect) and the directory (LDAP): groups, and people by name.

use super::draft::Draft;
use crate::app::FileflopApp;
use crate::icons::{self, Icon};
use crate::lang::{look, t, tf, tl};
use crate::theme::{font, Pal};
use crate::widgets::*;
use eframe::egui::{self, CornerRadius, Pos2, Rect, ScrollArea, Sense, Stroke, StrokeKind, Ui};
use fileflop_shared::api::{AccessView, AdminOp, SignInFirst};
use fileflop_shared::env::*;

pub const SCREEN_CAPTION: &str = tl("Login screen");
pub const WHO_CAPTION: &str = tl("Who may sign in");

/// Who may sign in, as typed or as saved.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct AccessSnap {
    pub users: Vec<String>,
    pub provider_groups: String,
    pub directory_groups: String,
}

impl AccessSnap {
    pub fn of(v: &AccessView) -> AccessSnap {
        AccessSnap { users: v.users.clone(), provider_groups: v.provider_groups.clone(), directory_groups: v.directory_groups.clone() }
    }
}

#[derive(Default)]
pub struct AccessForm {
    pub now: AccessSnap,
    /// A username typed and not added to the list yet (Save adds it too).
    pub add: String,
    pub saved: Option<AccessSnap>,
    pub note: Option<(String, bool)>,
}

impl Draft for AccessForm {
    type Snap = AccessSnap;
    fn snap(&self) -> AccessSnap {
        self.now.clone()
    }
    fn put(&mut self, s: AccessSnap) {
        self.now = s;
    }
    fn saved(&self) -> Option<&AccessSnap> {
        self.saved.as_ref()
    }
    fn set_saved(&mut self, s: AccessSnap) {
        self.saved = Some(s);
    }
    fn dirty(&self) -> bool {
        self.saved.as_ref().is_some_and(|s| *s != self.now) || !self.add.trim().is_empty()
    }
    fn discard(&mut self) {
        if let Some(s) = self.saved.clone() {
            self.now = s;
        }
        self.add.clear();
        self.note = None;
    }
}

impl AccessForm {
    /// The last save was refused.
    pub fn failed(&self) -> bool {
        self.dirty() && self.note.as_ref().is_some_and(|n| n.1)
    }

    /// What is typed goes on the list: one name, or several with commas, semicolons or lines between them.
    fn take_typed(&mut self) {
        for n in std::mem::take(&mut self.add).split([',', ';', '\n']).map(str::trim).filter(|n| !n.is_empty()) {
            if !self.now.users.iter().any(|u| u.to_lowercase() == n.to_lowercase()) {
                self.now.users.push(n.to_string());
            }
        }
    }
}

/// A choice for the sign-in screen: a small drawing of it, and its name under it. True when clicked.
fn screen_tile(ui: &mut Ui, width: f32, first: SignInFirst, label: &str, on: bool, pal: &Pal) -> bool {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(width, 104.0), Sense::click());
    let p = ui.painter();
    let fill = if on { pal.accent_soft } else if resp.hovered() { pal.hover } else { pal.raised };
    p.rect(rect, CornerRadius::same(10), fill, Stroke::new(1.0, if on { pal.accent } else { pal.border }), StrokeKind::Inside);
    let page = Rect::from_min_max(rect.min + egui::vec2(8.0, 8.0), Pos2::new(rect.max.x - 8.0, rect.max.y - 28.0));
    p.rect(page, CornerRadius::same(5), pal.bg, Stroke::new(1.0, pal.border), StrokeKind::Inside);
    let bar = |r: Rect, c| p.rect_filled(r, CornerRadius::same(2), c);
    let panel = |c: Pos2, w: f32, password: bool| {
        let r = Rect::from_center_size(c, egui::vec2(w, 40.0));
        p.rect(r, CornerRadius::same(4), pal.card, Stroke::new(1.0, pal.border), StrokeKind::Inside);
        let line = |y: f32, h: f32| Rect::from_min_size(Pos2::new(r.min.x + 5.0, r.min.y + y), egui::vec2(w - 10.0, h));
        if password {
            bar(line(7.0, 5.0), pal.border);
            bar(line(16.0, 5.0), pal.border);
            bar(line(27.0, 7.0), pal.accent);
        } else {
            icons::draw(p, Rect::from_center_size(Pos2::new(c.x, r.min.y + 14.0), egui::vec2(12.0, 12.0)), Icon::Key, pal.accent);
            bar(line(27.0, 7.0), pal.accent);
        }
    };
    let c = page.center();
    match first {
        SignInFirst::Both => {
            let w = ((page.width() - 18.0) / 2.0).min(36.0);
            panel(Pos2::new(c.x - w / 2.0 - 3.0, c.y), w, true);
            panel(Pos2::new(c.x + w / 2.0 + 3.0, c.y), w, false);
        }
        _ => {
            panel(c, 38.0, first == SignInFirst::Password);
            bar(Rect::from_min_size(Pos2::new(page.max.x - 19.0, page.min.y + 5.0), egui::vec2(14.0, 6.0)), pal.subtle);
        }
    }
    let g = elided(p, label, font(12.5), if on { pal.accent } else { pal.text }, width - 8.0);
    p.galley(Pos2::new(rect.center().x - g.size().x / 2.0, rect.max.y - 14.0 - g.size().y / 2.0), g, pal.text);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

impl FileflopApp {
    /// What people see first when both a provider and a name with a password can be used.
    pub(super) fn login_screen_card(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let now = self.admin.access.first;
        let mut pick = None;
        card(ui, &pal, |ui| {
            ui.set_min_width(ui.available_width());
            caption(ui, look(SCREEN_CAPTION), &pal);
            ui.add_space(4.0);
            small(ui, t("What people see when they come to sign in."), &pal);
            ui.add_space(6.0);
            let w = (ui.available_width() - 16.0) / 3.0;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                for (first, label) in [(SignInFirst::Both, t("Both")), (SignInFirst::Provider, t("SSO first")), (SignInFirst::Password, t("Password first"))] {
                    if screen_tile(ui, w, first, label, now == first, &pal) && now != first {
                        pick = Some(first);
                    }
                }
            });
            ui.add_space(6.0);
            small(
                ui,
                match now {
                    SignInFirst::Both => t("SSO and the name and password are side by side."),
                    SignInFirst::Provider => t("SSO is in the middle. A small button in the top right corner opens the name and password, for LDAP and Fileflop passwords."),
                    SignInFirst::Password => t("The name and password are in the middle, for LDAP and Fileflop passwords. A small button in the top right corner goes to SSO."),
                },
                &pal,
            );
            if !self.admin.provider.enabled {
                small(ui, t("OIDC is off now, so only the name and password are shown."), &pal);
            } else if now != SignInFirst::Both {
                small(ui, t("Both keep working; this only changes the screen."), &pal);
            }
        });
        if let Some(first) = pick {
            self.admin_op(AdminOp::SetSignInFirst(first), |app, r| match r {
                Ok(()) => app.toast(t("Login screen saved")),
                Err(e) => app.toast(&e),
            });
        }
    }

    /// Groups and people who may sign in through the provider and the directory.
    pub(super) fn who_may_sign_in_card(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let env = self.admin.env.clone();
        let (oidc, ldap) = (self.admin.provider.enabled, self.admin.directory.settings.enabled);
        let view = self.admin.access.clone();
        let mut save = false;
        card(ui, &pal, |ui| {
            ui.set_min_width(ui.available_width());
            caption(ui, look(WHO_CAPTION), &pal);
            ui.add_space(4.0);
            let given: Vec<&str> = SIGN_IN_GROUPS.iter().copied().filter(|n| env.locked(n)).collect();
            if !given.is_empty() {
                env_banner(ui, &env, SIGN_IN_GROUPS, &pal);
                let words = match given.as_slice() {
                    [one] => tf("To manage the groups here, take {name} out of the configuration and restart Fileflop. The groups stay as they are now.", &[("name", one)]),
                    [first, second, ..] => tf("To manage the groups here, take {first} and {second} out of the configuration and restart Fileflop. The groups stay as they are now.", &[("first", first), ("second", second)]),
                    [] => String::new(),
                };
                small(ui, &words, &pal);
                ui.add_space(4.0);
            }
            let f = &mut self.forms.access;
            small(ui, t("Through SSO (OIDC) and LDAP: members of these groups, and the people named below. Fileflop passwords aren't affected."), &pal);
            // (What is open to everyone now, as saved.)
            let saved = f.saved.clone().unwrap_or_default();
            let open: Vec<&str> = [(oidc, &saved.provider_groups, "OIDC"), (ldap, &saved.directory_groups, "LDAP")].into_iter().filter(|(on, groups, _)| *on && groups.trim().is_empty() && saved.users.is_empty()).map(|x| x.2).collect();
            if !open.is_empty() {
                ui.add_space(2.0);
                let words = match open.as_slice() {
                    [one] => tf("No group or person is named for {name}, so everyone there may sign in.", &[("name", one)]),
                    _ => t("No group or person is named for OIDC and LDAP, so everyone there may sign in.").to_string(),
                };
                note(ui, &words, true, &pal);
            }
            ui.add_space(4.0);
            // (The groups of a way in that is off, only when there are some; with both off, both.)
            let shown = |on: bool, groups: &str| on || !groups.trim().is_empty() || (!oidc && !ldap);
            let (provider, directory) = (shown(oidc, &f.now.provider_groups) || env.locked(OIDC_GROUPS), shown(ldap, &f.now.directory_groups) || env.locked(LDAP_MEMBER_GROUP));
            let AccessSnap { provider_groups, directory_groups, .. } = &mut f.now;
            let mut left = |ui: &mut Ui| env_field(ui, &env, OIDC_GROUPS, t("OIDC groups"), provider_groups, false, "staff, design", &pal);
            let mut right = |ui: &mut Ui| env_field(ui, &env, LDAP_MEMBER_GROUP, t("LDAP groups"), directory_groups, false, t("staff, design or cn=…;cn=…"), &pal);
            match (provider, directory) {
                (true, true) => field_pair(ui, left, right),
                (true, false) => left(ui),
                _ => right(ui),
            }
            ui.add_space(4.0);
            ui.label(egui::RichText::new(t("People")).font(font(12.5)).color(pal.subtle));
            let mut gone = None;
            if !f.now.users.is_empty() {
                ScrollArea::vertical().id_salt("people who may sign in").max_height(210.0).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    for (i, u) in f.now.users.iter().enumerate() {
                        let (row, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 30.0), Sense::hover());
                        ui.painter().rect_filled(row, CornerRadius::same(7), if resp.contains_pointer() { pal.hover } else { pal.raised });
                        let g = elided(ui.painter(), u, font(13.5), pal.text, row.width() - 50.0);
                        ui.painter().galley(Pos2::new(row.min.x + 10.0, row.center().y - g.size().y / 2.0), g, pal.text);
                        let x = Rect::from_center_size(Pos2::new(row.max.x - 17.0, row.center().y), egui::vec2(26.0, 26.0));
                        let cross = ui.interact(x, ui.scope_id().with(("take off", u)), Sense::click());
                        icons::draw(ui.painter(), x.shrink(8.0), Icon::Close, if cross.hovered() { pal.danger } else { pal.subtle });
                        if cross.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(t("Take off the list")).clicked() {
                            gone = Some(i);
                        }
                    }
                });
                ui.add_space(2.0);
            }
            if let Some(i) = gone {
                f.now.users.remove(i);
            }
            let row = egui::vec2(ui.available_width(), 34.0);
            ui.allocate_ui_with_layout(row, egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let pressed = ui.add_enabled_ui(!f.add.trim().is_empty(), |ui| soft_button(ui, t("Add"), Some(Icon::Plus), &pal, false)).inner.clicked();
                let typed = field(ui, "", &mut f.add, false, t("alice or alice@example.com"), &pal);
                let entered = typed.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if pressed || entered {
                    f.take_typed();
                    // (Ready for the next one.)
                    typed.request_focus();
                }
            });
            let with = match (oidc || !ldap, ldap || !oidc) {
                (true, true) => tf("Usernames are compared with the OIDC claim \"{claim}\" and the LDAP attribute \"{attribute}\".", &[("claim", &view.provider_claim), ("attribute", &view.directory_attribute)]),
                (true, false) => tf("Usernames are compared with the OIDC claim \"{claim}\".", &[("claim", &view.provider_claim)]),
                _ => tf("Usernames are compared with the LDAP attribute \"{attribute}\".", &[("attribute", &view.directory_attribute)]),
            };
            small(ui, &with, &pal);
            more_about(ui, "who-may-sign-in", &pal, |ui| {
                small(ui, t("\"alice\" is alice at any domain; \"alice@example.com\" is only that one. Capitals don't matter. Someone named here needs no group."), &pal);
                small(ui, &tf("Another claim or attribute is set in the server's configuration: {oidc} and {ldap}.", &[("oidc", &OIDC_USERNAME_CLAIM), ("ldap", &LDAP_USERNAME_CLAIM)]), &pal);
                small(ui, t("It is checked at every sign-in. Someone you take off who is signed in now stays so until they sign out; to stop them at once, switch their account off on the Users page."), &pal);
            });
            if let Some((text, bad)) = &f.note {
                note(ui, text, *bad, &pal);
            }
            ui.add_space(6.0);
            save = ui.add_enabled_ui(f.dirty(), |ui| primary_button(ui, t("Save"), None, None)).inner.clicked();
        });
        if save {
            self.save_who_may_sign_in();
        }
    }

    pub(super) fn save_who_may_sign_in(&mut self) {
        let f = &mut self.forms.access;
        f.take_typed();
        let sent = f.now.clone();
        let op = AdminOp::SaveAccess { users: sent.users.clone(), provider_groups: sent.provider_groups.clone(), directory_groups: sent.directory_groups.clone() };
        self.admin_op(op, move |app, r| match r {
            Ok(()) => {
                // (The groups as the server wrote them: each once, the spaces gone.)
                let server = AccessSnap::of(&app.admin.access);
                let f = &mut app.forms.access;
                if f.now == sent {
                    f.now = server.clone();
                }
                f.set_saved(server);
                f.note = Some((t("Saved").into(), false));
            }
            Err(e) => app.forms.access.note = Some((e, true)),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_typed_name_is_not_lost() {
        let mut f = AccessForm::default();
        f.load(AccessSnap { users: vec!["alice".into()], ..Default::default() });
        assert!(!f.dirty());
        f.add = "Alice, bob@example.com ;casey".into();
        assert!(f.dirty(), "typed and not added yet: something to save");
        f.take_typed();
        assert_eq!(f.now.users, ["alice", "bob@example.com", "casey"], "each once, whatever the capitals");
        f.add = "drew".into();
        f.discard();
        assert!(!f.dirty() && f.now.users == ["alice"]);
    }
}
