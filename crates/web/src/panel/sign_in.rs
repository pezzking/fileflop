//! The control panel's page about signing in: through an organisation (OpenID Connect) and through
//! a directory (LDAP), with the directory's "Try it".

use crate::app::FileflopApp;
use crate::icons::Icon;
use crate::theme::mono;
use crate::widgets::*;
use eframe::egui::{RichText, Ui};
use fileflop_shared::api::{AdminOp, DirectorySettings, DirectoryTry, DirectoryView};
use fileflop_shared::env::*;

pub const PAGE: super::Page = super::Page { id: "sign-in", title: "Sign-in", line: "Other ways in besides a Fileflop password.", icon: Icon::Lock, draw: FileflopApp::sign_in_page };

/// What is typed into the LDAP card and the people's "Ways in" rows.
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

impl FileflopApp {
    fn sign_in_page(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let env = self.admin.env.clone();
        card(ui, &pal, |ui| {
            ui.set_min_width(ui.available_width());
            caption(ui, "Sign in through your organisation", &pal);
            small(ui, "People sign in at your organisation's sign-in service (OpenID Connect), and come back to Fileflop.", &pal);
            if env.any(OIDC) {
                env_line(ui, "Settings", &pal);
            }
            ui.add_space(4.0);
            env_check(ui, &env, OIDC_ENABLED, &mut self.forms.provider_enabled, "Offer this on the sign-in screen", &pal);
            ui.add_space(2.0);
            env_field(ui, &env, OIDC_ISSUER, "Address of the sign-in service (issuer)", &mut self.forms.provider_issuer, false, "https://login.example.org/realms/office", &pal);
            let has_secret = self.admin.provider.has_secret;
            ui.columns(2, |cols| {
                env_field(&mut cols[0], &env, OIDC_CLIENT_ID, "Client ID", &mut self.forms.provider_client_id, false, "fileflop", &pal);
                env_field(&mut cols[1], &env, OIDC_CLIENT_SECRET, "Client secret (if the service gave one)", &mut self.forms.provider_secret, true, if has_secret { "Kept; type to replace it" } else { "" }, &pal);
            });
            let back = self.admin.provider.redirect.clone();
            small(ui, "Register exactly this return address at the sign-in service:", &pal);
            ui.horizontal(|ui| {
                ui.label(RichText::new(&back).font(mono(12.5)).color(pal.text));
                if icon_button(ui, Icon::Copy, "Copy the address", &pal, false, true).clicked() {
                    ui.ctx().copy_text(back.clone());
                    self.toast("Copied");
                }
            });
            small(ui, "It is made from FILEFLOP_PUBLIC_URL, the address people use to reach Fileflop.", &pal);
            ui.add_space(2.0);
            env_check(ui, &env, OIDC_CREATE_ACCOUNTS, &mut self.forms.provider_create, "Someone who signs in there for the first time gets an account (a member)", &pal);
            small(ui, "That is how people from your organisation are added: Fileflop only learns who they are when they sign in there. Without this, nobody new gets in that way.", &pal);
            ui.add_space(2.0);
            env_field(ui, &env, OIDC_GROUPS, "Only these groups may sign in (names with commas; empty: everyone)", &mut self.forms.provider_groups, false, "staff, design", &pal);
            small(ui, "Someone whose groups at the service hold none of these names is refused there, also when they already have an account. Signing in with a Fileflop password (accounts made by an admin, and the first admin) isn't affected.", &pal);
            env_check(ui, &env, OIDC_GROUPS_SCOPE, &mut self.forms.provider_groups_scope, "Ask the service for people's groups (the scope \"groups\")", &pal);
            small(ui, "Asked only when groups are wanted: names above, or a group filled at sign-in. Switch it off if the service refuses the scope.", &pal);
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
                        app.forms.provider_note = Some(("Saved.".into(), false));
                    }
                    Err(e) => app.forms.provider_note = Some((e, true)),
                });
            }
        });

        ui.add_space(10.0);
        self.directory_card(ui);
    }

    /// The LDAP card: where the directory is, how people are looked up there, and a "Try it" button.
    fn directory_card(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let env = self.admin.env.clone();
        card(ui, &pal, |ui| {
            ui.set_min_width(ui.available_width());
            caption(ui, "Sign in through a directory (LDAP)", &pal);
            small(ui, "People type their directory name and password on Fileflop's own sign-in screen. A Fileflop password is tried first, so an admin with one can always get in.", &pal);
            if env.any(LDAP) {
                env_line(ui, "Settings", &pal);
            }
            ui.add_space(4.0);
            let f = &mut self.forms.directory;
            env_check(ui, &env, LDAP_ENABLED, &mut f.settings.enabled, "Check names and passwords at the directory", &pal);
            ui.add_space(2.0);
            env_field(ui, &env, LDAP_ADDRESS, "Address of the directory", &mut f.settings.address, false, "ldaps://ldap.example.com", &pal);
            env_check(ui, &env, LDAP_STARTTLS, &mut f.settings.starttls, "StartTLS on an ldap:// address (plain ldap:// only works to this computer)", &pal);
            let has_password = self.admin.directory.has_password;
            ui.columns(2, |cols| {
                env_field(&mut cols[0], &env, LDAP_BIND_DN, "Service account (empty: look up without one)", &mut f.settings.bind_dn, false, "cn=fileflop,ou=services,dc=example,dc=com", &pal);
                env_field(&mut cols[1], &env, LDAP_BIND_PASSWORD, "Its password", &mut f.password, true, if has_password { "Kept; type to replace it" } else { "" }, &pal);
            });
            ui.columns(2, |cols| {
                env_field(&mut cols[0], &env, LDAP_BASE, "Where people are (base)", &mut f.settings.base, false, "ou=people,dc=example,dc=com", &pal);
                env_field(&mut cols[1], &env, LDAP_FILTER, "Filter ({name} is the typed name)", &mut f.settings.filter, false, "(uid={name})", &pal);
            });
            small(ui, "Active Directory: the filter (sAMAccountName={name}) and the id objectGUID.", &pal);
            ui.columns(2, |cols| {
                env_field(&mut cols[0], &env, LDAP_ID_ATTRIBUTE, "Attribute: unchanging id", &mut f.settings.id_attribute, false, "entryUUID", &pal);
                env_field(&mut cols[1], &env, LDAP_NAME_ATTRIBUTE, "Attribute: full name", &mut f.settings.name_attribute, false, "cn", &pal);
            });
            ui.columns(2, |cols| {
                env_field(&mut cols[0], &env, LDAP_MEMBER_GROUP, "Groups that may sign in (with ;)", &mut f.settings.member_group, false, "cn=fileflop,ou=groups,dc=example,dc=com", &pal);
                env_field(&mut cols[1], &env, LDAP_ADMIN_GROUP, "Group of admins", &mut f.settings.admin_group, false, "cn=admins,ou=groups,dc=example,dc=com", &pal);
            });
            small(ui, "Both can stay empty: then everyone the filter finds may sign in, and admins are made by hand. Being in one of the groups that may sign in is enough. Signing in with a Fileflop password isn't affected.", &pal);
            env_field(ui, &env, LDAP_CA_CERT, "CA certificate, a file in the data folder (empty: the usual ones)", &mut f.settings.ca_file, false, "ldap-ca.pem", &pal);
            ui.add_space(2.0);
            env_check(ui, &env, LDAP_CREATE_ACCOUNTS, &mut f.settings.create_accounts, "Someone of the directory who signs in for the first time gets an account", &pal);
            env_check(ui, &env, LDAP_JOIN_BY_NAME, &mut f.settings.join_by_name, "Join accounts with the same name", &pal);
            small(ui, "Without this, someone called \"alice\" in the directory gets an account of their own (\"alice2\") when Fileflop already has an \"alice\". With it, they get into that account: only switch it on when the names mean the same people. Accounts can also be linked by hand, under \"Ways in\" on the People page.", &pal);
            ui.add_space(2.0);
            env_check(ui, &env, LDAP_JOIN_PROVIDER, &mut f.settings.join_provider, "One account for the directory and your organisation's sign-in", &pal);
            ui.columns(2, |cols| {
                env_field(&mut cols[0], &env, LDAP_JOIN_CLAIM, "Claim of your organisation's sign-in", &mut f.settings.join_claim, false, "preferred_username", &pal);
                env_field(&mut cols[1], &env, LDAP_JOIN_ATTRIBUTE, "Attribute in the directory with the same value", &mut f.settings.join_attribute, false, "uid", &pal);
            });
            small(ui, "People who sign in both ways share the account of the directory entry whose attribute holds their claim; only switch it on when your organisation signs people in from this same directory, or someone could get into another person's account. Accounts with a Fileflop password are never joined. Active Directory: userPrincipalName.", &pal);
            if let Some((text, bad)) = &f.note {
                note(ui, text, *bad, &pal);
            }
            if !env.all(LDAP) && {
                ui.add_space(6.0);
                true
            } && primary_button(ui, "Save", None, None).clicked() {
                let op = AdminOp::SaveDirectory(f.to_send());
                self.admin_op(op, |app, r| match r {
                    Ok(()) => {
                        app.forms.directory.password.clear();
                        app.forms.directory.note = Some(("Saved.".into(), false));
                    }
                    Err(e) => app.forms.directory.note = Some((e, true)),
                });
            }
            ui.add_space(8.0);
            caption(ui, "Try it", &pal);
            small(ui, "With the settings above, saved or not. Without a password, the person is only looked up. Nobody is signed in and no account is made.", &pal);
            let f = &mut self.forms.directory;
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
            } else if soft_button(ui, "Try it", None, &pal, false).clicked() {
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
