//! The control panel's page about signing in: through an organisation (OpenID Connect) and through
//! a directory (LDAP), with the directory's "Test sign-in".

use crate::app::FileflopApp;
use crate::icons::Icon;
use crate::theme::mono;
use crate::widgets::*;
use eframe::egui::{RichText, Ui};
use fileflop_shared::api::{AdminOp, DirectorySettings, DirectoryTry, DirectoryView};
use fileflop_shared::env::*;

pub const PAGE: super::Page = super::Page {
    id: "sign-in", title: "Sign-in", line: "Sign-in through OpenID Connect (OIDC) or LDAP, besides Fileflop passwords.", icon: Icon::Exit, draw: FileflopApp::sign_in_page,
    kind: super::Kind::Cards,
    words: &[
        (OIDC_CAPTION, &["OpenID Connect", "OIDC sign-in", "Issuer URL", "Client ID", "Client secret", "Redirect URI", "Create an account on first sign-in", "Allowed groups", "\"groups\" scope"]),
        (LDAP_CAPTION, &["LDAP sign-in", "Active Directory", "Server URL", "StartTLS", "Bind DN", "Bind password", "User base DN", "User filter", "Unique ID attribute", "Display name attribute", "Admin group", "CA certificate", "Match existing accounts by username", "Link OIDC and LDAP accounts", "OIDC claim", "Matching LDAP attribute", "Test sign-in"]),
    ],
    env: &[(OIDC_CAPTION, OIDC), (OIDC_CAPTION, &["FILEFLOP_PUBLIC_URL"]), (LDAP_CAPTION, LDAP)],
    tag: None,
};

/// The captions of the two cards ("Find a setting" opens the tab of the one that holds what was found).
pub const OIDC_CAPTION: &str = "OpenID Connect (OIDC)";
pub const LDAP_CAPTION: &str = "LDAP / Active Directory";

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
    /// The LDAP form is shown (else the OpenID Connect one).
    pub ldap_tab: bool,
    /// The test of a sign-in is open under the LDAP form.
    pub test_open: bool,
}

impl DirectoryForm {
    pub fn load(&mut self, v: &DirectoryView) {
        self.settings = v.settings.clone();
    }
    fn to_send(&self) -> DirectorySettings {
        let mut s = self.settings.clone();
        s.bind_password = if self.password.is_empty() { None } else { Some(self.password.clone()) };
        s
    }
}

/// The state of a way in as saved, for its card's head.
fn on_tag(on: bool, pal: &crate::theme::Pal) -> (&'static str, eframe::egui::Color32) {
    if on {
        ("On", pal.good)
    } else {
        ("Off", pal.subtle)
    }
}

impl FileflopApp {
    fn sign_in_page(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        // (One way in at a time, in one card, until both are shown side by side.)
        ui.set_max_width(ui.available_width().min(super::CARD_MAX));
        let env = self.admin.env.clone();
        // One way in at a time, each saying whether it is on.
        let on_off = |on: bool| if on { "on" } else { "off" };
        let oidc = format!("OpenID Connect · {}", on_off(self.forms.provider_enabled));
        let ldap = format!("LDAP · {}", on_off(self.forms.directory.settings.enabled));
        let tab = if self.forms.directory.ldap_tab { "ldap" } else { "oidc" };
        if let Some(pick) = segmented(ui, &[("oidc", oidc.as_str()), ("ldap", ldap.as_str())], tab, &pal) {
            self.forms.directory.ldap_tab = pick == "ldap";
        }
        ui.add_space(10.0);
        if self.forms.directory.ldap_tab {
            return self.directory_card(ui);
        }
        card(ui, &pal, |ui| {
            ui.set_min_width(ui.available_width());
            caption_tag(ui, OIDC_CAPTION, Some(on_tag(self.admin.provider.enabled, &pal)), &pal);
            ui.add_space(4.0);
            env_banner(ui, &env, OIDC, &pal);
            small(ui, "People sign in at your identity provider and come back to Fileflop.", &pal);
            ui.add_space(4.0);
            env_check(ui, &env, OIDC_ENABLED, &mut self.forms.provider_enabled, "Enable OIDC sign-in", &pal);
            ui.add_space(2.0);
            env_field(ui, &env, OIDC_ISSUER, "Issuer URL", &mut self.forms.provider_issuer, false, "https://login.example.org/realms/office", &pal);
            let has_secret = self.admin.provider.has_secret;
            ui.columns(2, |cols| {
                env_field(&mut cols[0], &env, OIDC_CLIENT_ID, "Client ID", &mut self.forms.provider_client_id, false, "fileflop", &pal);
                env_field(&mut cols[1], &env, OIDC_CLIENT_SECRET, "Client secret (optional)", &mut self.forms.provider_secret, true, if has_secret { "Saved. Type to replace it." } else { "" }, &pal);
            });
            let back = self.admin.provider.redirect.clone();
            small(ui, "Redirect URI (register exactly this at your provider):", &pal);
            ui.horizontal(|ui| {
                ui.label(RichText::new(&back).font(mono(12.5)).color(pal.text));
                if icon_button(ui, Icon::Copy, "Copy", &pal, false, true).clicked() {
                    ui.ctx().copy_text(back.clone());
                    self.toast("Copied");
                }
            });
            small(ui, "Made from FILEFLOP_PUBLIC_URL, the address people use to reach Fileflop.", &pal);
            ui.add_space(2.0);
            env_check(ui, &env, OIDC_CREATE_ACCOUNTS, &mut self.forms.provider_create, "Create an account on first sign-in (as a member)", &pal);
            small(ui, "Off: only people who already have an account can sign in this way.", &pal);
            ui.add_space(2.0);
            env_field(ui, &env, OIDC_GROUPS, "Allowed groups (comma-separated; empty: everyone)", &mut self.forms.provider_groups, false, "staff, design", &pal);
            small(ui, "Applies to existing accounts too. Signing in with a Fileflop password isn't affected.", &pal);
            env_check(ui, &env, OIDC_GROUPS_SCOPE, &mut self.forms.provider_groups_scope, "Request the \"groups\" scope", &pal);
            small(ui, "Asked only when groups are needed: allowed groups above, or a group synced at sign-in. Switch it off if your provider refuses the scope.", &pal);
            if let Some((text, bad)) = &self.forms.provider_note {
                note(ui, text, *bad, &pal);
            }
            if !env.all(OIDC) && {
                ui.add_space(6.0);
                true
            } && primary_button(ui, "Save", None, None).clicked() {
                let f = &self.forms;
                let secret = if f.provider_secret.is_empty() { None } else { Some(f.provider_secret.clone()) };
                let op = AdminOp::SaveProvider { enabled: f.provider_enabled, issuer: f.provider_issuer.clone(), client_id: f.provider_client_id.clone(), client_secret: secret, create_accounts: f.provider_create, groups: f.provider_groups.clone(), groups_scope: f.provider_groups_scope };
                self.admin_op(op, |app, r| match r {
                    Ok(()) => {
                        app.forms.provider_secret.clear();
                        app.forms.provider_note = Some(("Saved".into(), false));
                    }
                    Err(e) => app.forms.provider_note = Some((e, true)),
                });
            }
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
            env_banner(ui, &env, LDAP, &pal);
            small(ui, "People type their LDAP username and password on Fileflop's sign-in screen. A Fileflop password is tried first, so an admin with one can always get in.", &pal);
            ui.add_space(4.0);
            let f = &mut self.forms.directory;
            env_check(ui, &env, LDAP_ENABLED, &mut f.settings.enabled, "Enable LDAP sign-in", &pal);
            ui.add_space(2.0);
            env_field(ui, &env, LDAP_ADDRESS, "Server URL", &mut f.settings.address, false, "ldaps://ldap.example.com", &pal);
            env_check(ui, &env, LDAP_STARTTLS, &mut f.settings.starttls, "Use StartTLS for ldap:// URLs (plain ldap:// only works to this computer)", &pal);
            let has_password = self.admin.directory.has_password;
            ui.columns(2, |cols| {
                env_field(&mut cols[0], &env, LDAP_BIND_DN, "Bind DN (empty: anonymous bind)", &mut f.settings.bind_dn, false, "cn=fileflop,ou=services,dc=example,dc=com", &pal);
                env_field(&mut cols[1], &env, LDAP_BIND_PASSWORD, "Bind password", &mut f.password, true, if has_password { "Saved. Type to replace it." } else { "" }, &pal);
            });
            ui.columns(2, |cols| {
                env_field(&mut cols[0], &env, LDAP_BASE, "User base DN", &mut f.settings.base, false, "ou=people,dc=example,dc=com", &pal);
                env_field(&mut cols[1], &env, LDAP_FILTER, "User filter ({name} is the typed username)", &mut f.settings.filter, false, "(uid={name})", &pal);
            });
            small(ui, "Active Directory: the filter (sAMAccountName={name}) and the id objectGUID.", &pal);
            ui.columns(2, |cols| {
                env_field(&mut cols[0], &env, LDAP_ID_ATTRIBUTE, "Unique ID attribute", &mut f.settings.id_attribute, false, "entryUUID", &pal);
                env_field(&mut cols[1], &env, LDAP_NAME_ATTRIBUTE, "Display name attribute", &mut f.settings.name_attribute, false, "cn", &pal);
            });
            ui.columns(2, |cols| {
                env_field(&mut cols[0], &env, LDAP_MEMBER_GROUP, "Allowed groups (names with commas, or DNs with ;)", &mut f.settings.member_group, false, "cn=fileflop,ou=groups,dc=example,dc=com", &pal);
                env_field(&mut cols[1], &env, LDAP_ADMIN_GROUP, "Admin group (DN)", &mut f.settings.admin_group, false, "cn=admins,ou=groups,dc=example,dc=com", &pal);
            });
            small(ui, "Both can stay empty: then everyone the filter finds may sign in, and admins are made by hand. Being in one of the groups that may sign in is enough. Signing in with a Fileflop password isn't affected.", &pal);
            env_field(ui, &env, LDAP_CA_CERT, "CA certificate, a file in the data folder (empty: system CAs)", &mut f.settings.ca_file, false, "ldap-ca.pem", &pal);
            ui.add_space(2.0);
            env_check(ui, &env, LDAP_CREATE_ACCOUNTS, &mut f.settings.create_accounts, "Create an account on first sign-in (as a member)", &pal);
            env_check(ui, &env, LDAP_JOIN_BY_NAME, &mut f.settings.join_by_name, "Match existing accounts by username", &pal);
            small(ui, "Without this, someone called \"alice\" in the directory gets an account of their own (\"alice2\") when Fileflop already has an \"alice\". With it, they get into that account: only switch it on when the names mean the same people. Accounts can also be linked by hand, under \"Linked sign-in\" on the Users page.", &pal);
            ui.add_space(2.0);
            env_check(ui, &env, LDAP_JOIN_PROVIDER, &mut f.settings.join_provider, "Link OIDC and LDAP accounts", &pal);
            // (The risk of it, always seen and in red: the rest of what it does is under the fields.)
            note(ui, "Only switch it on when your OIDC provider signs people in from this same directory, or someone could get into another person's account.", true, &pal);
            ui.columns(2, |cols| {
                env_field(&mut cols[0], &env, LDAP_JOIN_CLAIM, "OIDC claim", &mut f.settings.join_claim, false, "preferred_username", &pal);
                env_field(&mut cols[1], &env, LDAP_JOIN_ATTRIBUTE, "Matching LDAP attribute", &mut f.settings.join_attribute, false, "uid", &pal);
            });
            small(ui, "People who sign in both ways share the account of the directory entry whose attribute holds their claim. Accounts with a Fileflop password are never joined. Active Directory: userPrincipalName.", &pal);
            if let Some((text, bad)) = &f.note {
                note(ui, text, *bad, &pal);
            }
            ui.add_space(6.0);
            // Save, and beside it the test, which opens under them.
            let mut save = false;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if !env.all(LDAP) && primary_button(ui, "Save", None, None).clicked() {
                    save = true;
                }
                if soft_button(ui, if f.test_open { "Close the test" } else { "Test sign-in" }, None, &pal, false).clicked() {
                    f.test_open = !f.test_open;
                }
            });
            if save {
                let op = AdminOp::SaveDirectory(f.to_send());
                self.admin_op(op, |app, r| match r {
                    Ok(()) => {
                        app.forms.directory.password.clear();
                        app.forms.directory.note = Some(("Saved".into(), false));
                    }
                    Err(e) => app.forms.directory.note = Some((e, true)),
                });
            }
            let f = &mut self.forms.directory;
            if !f.test_open {
                return;
            }
            ui.add_space(12.0);
            caption(ui, "Test sign-in", &pal);
            small(ui, "With the settings above, saved or not. Without a password, the person is only looked up. Nobody is signed in and no account is made.", &pal);
            ui.columns(2, |cols| {
                field(&mut cols[0], "Name", &mut f.try_name, false, "alice", &pal);
                field(&mut cols[1], "Password (optional)", &mut f.try_password, true, "", &pal);
            });
            if let Some((text, bad)) = &f.try_note {
                note(ui, text, *bad, &pal);
            }
            ui.add_space(4.0);
            if f.trying {
                ui.spinner();
            } else if soft_button(ui, "Test", None, &pal, false).clicked() {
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
