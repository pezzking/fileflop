//! The control panel's page about signing in: through an organisation (OpenID Connect) and through
//! a directory (LDAP), with the directory's "Test sign-in".

use super::draft::Draft;
use crate::lang::{t, tl};
use crate::app::FileflopApp;
use crate::icons::Icon;
use crate::theme::mono;
use crate::widgets::*;
use eframe::egui::{RichText, Ui};
use fileflop_shared::api::{AdminOp, DirectorySettings, DirectoryTry, DirectoryView, ProviderView};
use fileflop_shared::env::*;

pub const PAGE: super::Page = super::Page {
    id: "sign-in", title: tl("Sign-in"), line: tl("Besides Fileflop's own passwords: an identity provider (OpenID Connect) or a directory (LDAP)."), icon: Icon::Exit, draw: FileflopApp::sign_in_page,
    kind: super::Kind::Cards,
    words: &[
        (super::access::SCREEN_CAPTION, &[tl("SSO first"), tl("Password first")]),
        (super::access::WHO_CAPTION, &[tl("OIDC groups"), tl("LDAP groups"), tl("People"), tl("Usernames"), tl("Others may ask for access")]),
        (OIDC_CAPTION, &["OpenID Connect", tl("OIDC sign-in"), tl("Issuer URL"), tl("Client ID"), tl("Client secret"), tl("Redirect URI"), tl("Create an account on first sign-in"), tl("\"groups\" scope"), tl("CA certificate")]),
        (LDAP_CAPTION, &[tl("LDAP sign-in"), "Active Directory", tl("Server URL"), "StartTLS", tl("Bind DN"), tl("Bind password"), tl("User base DN"), tl("User filter"), tl("Unique ID attribute"), tl("Display name attribute"), tl("Admin group"), tl("Maintainer group (DN)"), tl("CA certificate"), tl("Server"), tl("Finding people"), tl("Existing accounts"), tl("Match existing accounts by username"), tl("Link the accounts of one person"), tl("OIDC claim"), tl("Matching LDAP attribute"), tl("Test sign-in")]),
    ],
    env: &[(super::access::WHO_CAPTION, SIGN_IN_GROUPS), (super::access::WHO_CAPTION, &[SIGN_IN_APPROVAL]), (OIDC_CAPTION, OIDC), (OIDC_CAPTION, &["FILEFLOP_PUBLIC_URL"]), (LDAP_CAPTION, LDAP)],
    tag: Some(FileflopApp::sign_in_tag),
    unsaved: Some(super::Unsaved { dirty: |app| app.forms.access.dirty() || app.forms.provider.dirty() || app.forms.directory.dirty(), failed: |app| app.forms.access.failed() || app.forms.provider.failed() || app.forms.directory.failed(), save: FileflopApp::save_sign_in, discard: |app| {
        app.forms.access.discard();
        app.forms.provider.discard();
        app.forms.provider.note = None;
        app.forms.directory.discard();
        app.forms.directory.note = None;
    } }),
};

/// From this much room on, the page has two columns (less than other pages: its cards are narrow enough).
const SIGN_IN_TWO: f32 = 900.0;

/// The captions of the two cards ("Find a setting" shows the fields of the one that holds what was found).
pub const OIDC_CAPTION: &str = "OpenID Connect (OIDC)";
pub const LDAP_CAPTION: &str = "LDAP / Active Directory";

/// What is typed into the OpenID Connect card.
#[derive(Default)]
pub struct ProviderForm {
    pub now: ProviderSnap,
    /// The client secret as typed; empty: keep the one there is.
    pub secret: String,
    pub saved: Option<ProviderSnap>,
    pub note: Option<(String, bool)>,
}

/// The OpenID Connect settings, as typed or as saved (the secret apart).
#[derive(Clone, PartialEq, Debug)]
pub struct ProviderSnap {
    pub enabled: bool,
    pub issuer: String,
    pub client_id: String,
    pub create: bool,
    pub groups_scope: bool,
    pub ca_file: String,
}

impl Default for ProviderSnap {
    fn default() -> Self {
        ProviderSnap { enabled: false, issuer: String::new(), client_id: String::new(), create: false, groups_scope: true, ca_file: String::new() }
    }
}

impl ProviderSnap {
    pub fn of(v: &ProviderView) -> ProviderSnap {
        ProviderSnap { enabled: v.enabled, issuer: v.issuer.clone(), client_id: v.client_id.clone(), create: v.create_accounts, groups_scope: v.groups_scope, ca_file: v.ca_file.clone() }
    }
}

impl ProviderForm {
    /// The last save was refused.
    pub fn failed(&self) -> bool {
        self.dirty() && self.note.as_ref().is_some_and(|n| n.1)
    }
}

impl Draft for ProviderForm {
    type Snap = ProviderSnap;
    fn snap(&self) -> ProviderSnap {
        self.now.clone()
    }
    fn put(&mut self, s: ProviderSnap) {
        self.now = s;
    }
    fn saved(&self) -> Option<&ProviderSnap> {
        self.saved.as_ref()
    }
    fn set_saved(&mut self, s: ProviderSnap) {
        self.saved = Some(s);
    }
    fn secret(&self) -> &str {
        &self.secret
    }
    fn clear_secret(&mut self) {
        self.secret.clear();
    }
}

/// What is typed into the LDAP card and the people's "Linked sign-in" rows.
#[derive(Default)]
pub struct DirectoryForm {
    pub settings: DirectorySettings,
    /// The service account's password as typed; empty: keep the one there is.
    pub password: String,
    pub note: Option<(String, bool)>,
    pub try_name: String,
    pub try_password: String,
    pub try_note: Option<(String, bool)>,
    pub trying: bool,
    /// The person whose ways in are open, and the name in the directory typed for them.
    pub ways: Option<(String, String)>,
    /// The fields of a way in that is off are shown all the same: [OpenID Connect, LDAP] (a setting found there).
    pub fields_shown: [bool; 2],
    /// The test of a sign-in is open under the LDAP form.
    pub test_open: bool,
    pub saved: Option<DirectorySettings>,
}

impl Draft for DirectoryForm {
    type Snap = DirectorySettings;
    fn snap(&self) -> DirectorySettings {
        self.settings.clone()
    }
    fn put(&mut self, s: DirectorySettings) {
        self.settings = s;
    }
    fn saved(&self) -> Option<&DirectorySettings> {
        self.saved.as_ref()
    }
    fn set_saved(&mut self, s: DirectorySettings) {
        self.saved = Some(s);
    }
    fn secret(&self) -> &str {
        &self.password
    }
    fn clear_secret(&mut self) {
        self.password.clear();
    }
}

impl DirectoryForm {
    pub fn load_view(&mut self, v: &DirectoryView) {
        self.load(v.settings.clone());
    }
    /// The last save was refused.
    pub fn failed(&self) -> bool {
        self.dirty() && self.note.as_ref().is_some_and(|n| n.1)
    }
    fn to_send(&self) -> DirectorySettings {
        let mut s = self.settings.clone();
        s.bind_password = if self.password.is_empty() { None } else { Some(self.password.clone()) };
        s
    }
}

/// The variables of a way in that its own card shows: the groups that may sign in have a card of their own.
fn without_groups(names: &'static [&'static str]) -> Vec<&'static str> {
    names.iter().copied().filter(|n| !SIGN_IN_GROUPS.contains(n)).collect()
}

/// The state of a way in as saved, for its card's head.
fn on_tag(on: bool, pal: &crate::theme::Pal) -> (&'static str, eframe::egui::Color32) {
    if on {
        (t("On"), pal.good)
    } else {
        (t("Off"), pal.subtle)
    }
}

impl FileflopApp {
    /// The ways in that are switched on, as saved: "Password only", "Password and OIDC", …
    fn sign_in_tag(&mut self, _ui: &Ui) -> Option<(&'static str, egui::Color32)> {
        let oidc = self.admin.provider.enabled;
        let ldap = self.admin.directory.settings.enabled;
        Some((
            match (oidc, ldap) {
                (false, false) => t("Password only"),
                (true, false) => t("Password and OIDC"),
                (false, true) => t("Password and LDAP"),
                (true, true) => t("Password, OIDC and LDAP"),
            },
            self.pal.subtle,
        ))
    }

    fn sign_in_page(&mut self, ui: &mut Ui) {
        // With room, the ways in at the left and what the sign-in screen shows and who may use it at the right;
        // else one column, the screen and who may sign in first.
        if ui.available_width() >= SIGN_IN_TWO {
            two_columns(
                ui,
                self,
                |app, ui| {
                    app.provider_card(ui);
                    ui.add_space(10.0);
                    app.directory_card(ui);
                },
                |app, ui| {
                    app.login_screen_card(ui);
                    ui.add_space(10.0);
                    app.who_may_sign_in_card(ui);
                },
            );
        } else {
            super::one_card(ui, |ui| {
                self.login_screen_card(ui);
                ui.add_space(10.0);
                self.who_may_sign_in_card(ui);
                ui.add_space(10.0);
                self.provider_card(ui);
                ui.add_space(10.0);
                self.directory_card(ui);
            });
        }
    }

    /// The OpenID Connect card. While it is off in what is typed, and nothing of it comes from the
    /// environment, only its box: ticking it shows the fields.
    fn provider_card(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let env = self.admin.env.clone();
        card(ui, &pal, |ui| {
            ui.set_min_width(ui.available_width());
            caption_tag(ui, OIDC_CAPTION, Some(on_tag(self.admin.provider.enabled, &pal)), &pal);
            ui.add_space(4.0);
            env_banner(ui, &env, &without_groups(OIDC), &pal);
            small(ui, t("People sign in at your identity provider and come back to Fileflop."), &pal);
            ui.add_space(4.0);
            env_check(ui, &env, OIDC_ENABLED, &mut self.forms.provider.now.enabled, t("Enable OIDC sign-in"), &pal);
            let f = &self.forms.provider;
            let shown = f.now.enabled || env.any(OIDC) || !f.secret.is_empty() || f.note.as_ref().is_some_and(|n| n.1) || f.dirty() || self.forms.directory.fields_shown[0];
            if shown {
                ui.add_space(4.0);
                // (First what the provider asks for first.)
                let back = self.admin.provider.redirect.clone();
                small(ui, t("Redirect URI (register exactly this at your provider):"), &pal);
                ui.horizontal(|ui| {
                    ui.add(egui::Label::new(RichText::new(&back).font(mono(12.5)).color(pal.text)).selectable(true));
                    if icon_button(ui, Icon::Copy, t("Copy"), &pal, false, true).clicked() {
                        ui.ctx().copy_text(back.clone());
                        self.toast(t("Copied"));
                    }
                });
                small(ui, t("Made from FILEFLOP_PUBLIC_URL, the address people use to reach Fileflop."), &pal);
                ui.add_space(4.0);
                env_field(ui, &env, OIDC_ISSUER, t("Issuer URL"), &mut self.forms.provider.now.issuer, false, "https://login.example.org/realms/office", &pal);
                let has_secret = self.admin.provider.has_secret;
                field_pair(
                    ui,
                    |ui| env_field(ui, &env, OIDC_CLIENT_ID, t("Client ID"), &mut self.forms.provider.now.client_id, false, "fileflop", &pal),
                    |ui| env_field(ui, &env, OIDC_CLIENT_SECRET, t("Client secret (optional)"), &mut self.forms.provider.secret, true, if has_secret { t("Saved. Type to replace it.") } else { "" }, &pal),
                );
                env_field(ui, &env, OIDC_CA_CERT, t("CA certificate, a file in the data folder (empty: public CAs)"), &mut self.forms.provider.now.ca_file, false, "oidc-ca.pem", &pal);
                ui.add_space(2.0);
                env_check(ui, &env, OIDC_CREATE_ACCOUNTS, &mut self.forms.provider.now.create, t("Create an account on first sign-in (as a member)"), &pal);
                small(ui, t("Off: only people who already have an account can sign in this way."), &pal);
                ui.add_space(2.0);
                env_check(ui, &env, OIDC_GROUPS_SCOPE, &mut self.forms.provider.now.groups_scope, t("Request the \"groups\" scope"), &pal);
                small(ui, t("Asked only when groups are needed: groups that may sign in, or a group synced at sign-in. Switch it off if your provider refuses the scope."), &pal);
            }
            if let Some((text, bad)) = &self.forms.provider.note {
                note(ui, text, *bad, &pal);
            }
            if !env.all(&without_groups(OIDC)) {
                ui.add_space(6.0);
                // (Nothing changed: Save is there, and says so by being greyed.)
                if ui.add_enabled_ui(self.forms.provider.dirty(), |ui| primary_button(ui, t("Save"), None, None)).inner.clicked() {
                    self.save_provider();
                }
            }
        });
    }

    /// Saves what is typed on the page: who may sign in, the OpenID Connect card and the LDAP card, each if changed.
    fn save_sign_in(&mut self) {
        if self.forms.access.dirty() {
            self.save_who_may_sign_in();
        }
        if self.forms.provider.dirty() {
            self.save_provider();
        }
        if self.forms.directory.dirty() {
            self.save_directory();
        }
    }

    fn save_provider(&mut self) {
        let f = &self.forms.provider;
        let sent = f.now.clone();
        let secret_sent = f.secret.clone();
        let secret = (!secret_sent.is_empty()).then(|| secret_sent.clone());
        let op = AdminOp::SaveProvider { enabled: sent.enabled, issuer: sent.issuer.clone(), client_id: sent.client_id.clone(), client_secret: secret, create_accounts: sent.create, groups_scope: sent.groups_scope, ca_file: sent.ca_file.clone() };
        self.admin_op(op, move |app, r| match r {
            Ok(()) => {
                app.forms.provider.sent(sent, &secret_sent);
                app.forms.provider.note = Some((t("Saved").into(), false));
            }
            Err(e) => app.forms.provider.note = Some((e, true)),
        });
    }

    fn save_directory(&mut self) {
        let f = &self.forms.directory;
        let sent = f.settings.clone();
        let secret_sent = f.password.clone();
        self.admin_op(AdminOp::SaveDirectory(f.to_send()), move |app, r| match r {
            Ok(()) => {
                app.forms.directory.sent(sent, &secret_sent);
                app.forms.directory.note = Some((t("Saved").into(), false));
            }
            Err(e) => app.forms.directory.note = Some((e, true)),
        });
    }

    /// The LDAP card: where the directory is, how people are looked up there, and a "Test sign-in" button.
    fn directory_card(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let env = self.admin.env.clone();
        card(ui, &pal, |ui| {
            ui.set_min_width(ui.available_width());
            caption_tag(ui, LDAP_CAPTION, Some(on_tag(self.admin.directory.settings.enabled, &pal)), &pal);
            ui.add_space(4.0);
            env_banner(ui, &env, &without_groups(LDAP), &pal);
            small(ui, t("People type their LDAP username and password on Fileflop's sign-in screen. A Fileflop password is tried first, so an admin with one can always get in."), &pal);
            ui.add_space(4.0);
            let f = &mut self.forms.directory;
            env_check(ui, &env, LDAP_ENABLED, &mut f.settings.enabled, t("Enable LDAP sign-in"), &pal);
            // (While off in what is typed, and nothing of it from the environment: only the box.)
            let shown = f.settings.enabled || env.any(LDAP) || !f.password.is_empty() || f.note.as_ref().is_some_and(|n| n.1) || f.dirty() || f.test_open || f.fields_shown[1];
            if shown {
                let has_password = self.admin.directory.has_password;
                sub_caption(ui, t("Server"), &pal);
                env_field(ui, &env, LDAP_ADDRESS, t("Server URL"), &mut f.settings.address, false, "ldaps://ldap.example.com", &pal);
                env_check(ui, &env, LDAP_STARTTLS, &mut f.settings.starttls, t("Use StartTLS for ldap:// URLs (plain ldap:// only works to this computer)"), &pal);
                field_pair(
                    ui,
                    |ui| env_field(ui, &env, LDAP_BIND_DN, t("Bind DN"), &mut f.settings.bind_dn, false, t("empty: anonymous"), &pal),
                    |ui| env_field(ui, &env, LDAP_BIND_PASSWORD, t("Bind password"), &mut f.password, true, if has_password { t("Saved. Type to replace it.") } else { "" }, &pal),
                );
                env_field(ui, &env, LDAP_CA_CERT, t("CA certificate, a file in the data folder (empty: system CAs)"), &mut f.settings.ca_file, false, "ldap-ca.pem", &pal);
                sub_caption(ui, t("Finding people"), &pal);
                // (One under the other: a DN is long, and so is the filter's label.)
                env_field(ui, &env, LDAP_BASE, t("User base DN"), &mut f.settings.base, false, "ou=people,dc=example,dc=com", &pal);
                env_field(ui, &env, LDAP_FILTER, t("User filter ({name} is the typed username)"), &mut f.settings.filter, false, "(uid={name})", &pal);
                small(ui, t("Active Directory: the filter (sAMAccountName={name}) and the id objectGUID."), &pal);
                field_pair(
                    ui,
                    |ui| env_field(ui, &env, LDAP_ID_ATTRIBUTE, t("Unique ID attribute"), &mut f.settings.id_attribute, false, "entryUUID", &pal),
                    |ui| env_field(ui, &env, LDAP_NAME_ATTRIBUTE, t("Display name attribute"), &mut f.settings.name_attribute, false, "cn", &pal),
                );
                sub_caption(ui, t("Accounts"), &pal);
                env_field(ui, &env, LDAP_ADMIN_GROUP, t("Admin group (DN)"), &mut f.settings.admin_group, false, "cn=admins,ou=groups,dc=example,dc=com", &pal);
                env_field(ui, &env, LDAP_MAINTAINER_GROUP, t("Maintainer group (DN)"), &mut f.settings.maintainer_group, false, "cn=maintainers,ou=groups,dc=example,dc=com", &pal);
                small(ui, t("Maintainers manage Fileflop and use shared sections as members. Admin takes priority."), &pal);
                ui.add_space(2.0);
                env_check(ui, &env, LDAP_CREATE_ACCOUNTS, &mut f.settings.create_accounts, t("Create an account on first sign-in (as a member)"), &pal);
                sub_caption(ui, t("Existing accounts"), &pal);
                env_check(ui, &env, LDAP_JOIN_BY_NAME, &mut f.settings.join_by_name, t("Match existing accounts by username"), &pal);
                small(ui, t("Without this, \"alice\" of the directory gets her own account (\"alice2\") when Fileflop already has an \"alice\". Only switch it on when the names mean the same people."), &pal);
                ui.add_space(2.0);
                env_check(ui, &env, LDAP_JOIN_PROVIDER, &mut f.settings.join_provider, t("Link the accounts of one person"), &pal);
                // (The risk of it, always seen and in red: the rest of what it does is under the fields.)
                note(ui, t("Only switch it on when the claim and the attribute name one person, and people can't change them themselves. Otherwise someone could get into another person's account."), true, &pal);
                // (The claim and attribute only while linking is on, or set.)
                if f.settings.join_provider || env.any(&[LDAP_JOIN_CLAIM, LDAP_JOIN_ATTRIBUTE]) {
                    field_pair(
                        ui,
                        |ui| env_field(ui, &env, LDAP_JOIN_CLAIM, t("OIDC claim"), &mut f.settings.join_claim, false, "preferred_username", &pal),
                        |ui| env_field(ui, &env, LDAP_JOIN_ATTRIBUTE, t("Matching LDAP attribute"), &mut f.settings.join_attribute, false, "uid", &pal),
                    );
                }
                more_about(ui, "ldap-existing", &pal, |ui| {
                    small(ui, t("Matching by username: with it, someone of the directory gets into the Fileflop account of the same name, unless that account has a Fileflop password of its own. Accounts can also be linked by hand, under \"Linked sign-in\" on the Users page."), &pal);
                    small(ui, t("Linking: every OIDC and LDAP login with the same value (the claim, the attribute) opens one account, with the groups and admin rights of all of them. For people with several logins, use what those share: the claim email and the attribute mail. Accounts with a Fileflop password are never linked."), &pal);
                });
            }
            if let Some((text, bad)) = &f.note {
                note(ui, text, *bad, &pal);
            }
            ui.add_space(6.0);
            // Save, and beside it the test, which opens under them.
            let mut save = false;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if !env.all(&without_groups(LDAP)) && ui.add_enabled_ui(f.dirty(), |ui| primary_button(ui, t("Save"), None, None)).inner.clicked() {
                    save = true;
                }
                if soft_button(ui, if f.test_open { t("Close the test") } else { t("Test sign-in") }, None, &pal, false).clicked() {
                    f.test_open = !f.test_open;
                }
            });
            if save {
                self.save_directory();
            }
            let f = &mut self.forms.directory;
            if !f.test_open {
                return;
            }
            ui.add_space(12.0);
            caption(ui, t("Test sign-in"), &pal);
            small(ui, t("With the settings of this card, saved or not, and who may sign in as saved. Without a password, the person is only looked up. Nobody is signed in and no account is made."), &pal);
            field_pair(ui, |ui| { field(ui, t("Name"), &mut f.try_name, false, "alice", &pal); }, |ui| { field(ui, t("Password (optional)"), &mut f.try_password, true, "", &pal); });
            if let Some((text, bad)) = &f.try_note {
                note(ui, text, *bad, &pal);
            }
            ui.add_space(4.0);
            if f.trying {
                ui.spinner();
            } else if soft_button(ui, t("Test"), None, &pal, false).clicked() {
                let body = DirectoryTry { settings: f.to_send(), name: f.try_name.clone(), password: std::mem::take(&mut f.try_password) };
                f.trying = true;
                f.try_note = None;
                self.post("/api/ldap-try", &body, |app, r: Result<String, String>| {
                    let f = &mut app.forms.directory;
                    f.trying = false;
                    f.try_note = Some(match r {
                        Ok(text) => {
                            let good = text.contains("Would sign in as");
                            (text, !good)
                        }
                        Err(e) => (e, true),
                    });
                });
            }
        });
    }
}
