//! Settings from the environment (plan 025): sign-in through an organisation (OpenID Connect) and a
//! directory (LDAP), e-mail, search by meaning, shared sections and mounts, given as `FILEFLOP_<PART>_<FIELD>` variables
//! (names in `fileflop_shared::env`), for Docker Compose and Kubernetes.
//!
//! - The environment wins at every start. What it sets is locked: the page shows it as "set by the
//!   environment", and the server refuses a change to it (`guard`, `not_a_place_of_it`).
//! - Each value passes the same checks as in the control panel. A wrong one is said in the server's output
//!   by the variable's name, never its value, and that part stays as it was.
//! - Nothing from the environment is written to the data folder: `for_disk` gives the accounts file its own
//!   values back, and leaves out the sections and mounts made from the environment (they are made again at
//!   every start, with ids made from their names). Only their ids and names are kept, to tell at the next
//!   start which of them are gone. The groups that may sign in (`SIGN_IN_GROUPS`) are written: when their
//!   variable goes, they stay, and the page can change them. Else taking the line out would let everyone in.
//! - Secrets also come from files (`<name>_FILE`), and stay in memory: never written, logged or shown.

use crate::accounts::{Accounts, Mount, MountKind, Provider, Section};
use fileflop_shared::api::SectionGroup;
use fileflop_shared::env::*;
use fileflop_shared::meta::{MOST_LINK_DAYS, TAB_ICONS};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// A value that wasn't text (the reader says so by the variable's name).
const NOT_TEXT: &str = "\u{0}not text";

/// The `FILEFLOP_` variables a server starts with. Tests and the picture program make their own.
#[derive(Clone, Default)]
pub struct Env(BTreeMap<String, String>);

impl Env {
    pub fn of_process() -> Env {
        let mut m = BTreeMap::new();
        // (`vars_os`: `vars` would stop the program at a name or value that isn't text.)
        for (k, v) in std::env::vars_os() {
            let Some(k) = k.to_str() else { continue };
            if k.starts_with("FILEFLOP_") {
                m.insert(k.to_string(), v.into_string().unwrap_or_else(|_| NOT_TEXT.to_string()));
            }
        }
        Env(m)
    }

    #[cfg(any(test, feature = "picture"))]
    pub fn of(pairs: &[(&str, &str)]) -> Env {
        Env(pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect())
    }

    /// A variable as it is given, for the few read outside this file (the encryption key's files).
    pub fn plain(&self, name: &str) -> Option<&str> {
        self.0.get(name).map(String::as_str).filter(|v| !v.is_empty() && *v != NOT_TEXT)
    }

    /// Whether `name` (or its file) is given at all. An empty variable counts as not given.
    pub(crate) fn given(&self, name: &str) -> bool {
        self.0.get(name).is_some_and(|v| !v.is_empty()) || (is_secret(name) && self.0.get(&format!("{name}_FILE")).is_some_and(|v| !v.is_empty()))
    }

    /// The value of `name`: from the variable, or for a secret from the file `<name>_FILE` names (without
    /// the line end at its end). The error is a line for the output, naming the variable, never the value.
    pub fn value(&self, name: &str) -> Result<Option<String>, String> {
        let plain = self.0.get(name).filter(|v| !v.is_empty());
        let file_name = format!("{name}_FILE");
        let file = if is_secret(name) { self.0.get(&file_name).filter(|v| !v.is_empty()) } else { None };
        match (plain, file) {
            (Some(_), Some(_)) => Err(format!("{name} and {file_name} are both set. Keep one of them.")),
            (Some(v), None) if v == NOT_TEXT => Err(format!("{name} isn't text.")),
            (Some(v), None) => Ok(Some(v.clone())),
            (None, Some(path)) if path == NOT_TEXT => Err(format!("{file_name} isn't text.")),
            (None, Some(path)) => {
                let text = std::fs::read_to_string(path.trim()).map_err(|_| format!("{file_name}: that file can't be read."))?;
                let text = text.trim_end_matches(['\n', '\r']);
                if text.is_empty() {
                    return Err(format!("{file_name}: that file is empty."));
                }
                Ok(Some(text.to_string()))
            }
            (None, None) => Ok(None),
        }
    }
}

/// Every secret's file (`<name>_FILE`) can be read and holds something; else the start stops with a
/// sentence naming the variable (never what is in the file).
pub fn files_readable(env: &Env) -> Result<(), String> {
    for (name, path) in &env.0 {
        let Some(secret) = name.strip_suffix("_FILE") else { continue };
        if !is_secret(secret) || path.is_empty() {
            continue;
        }
        if path == NOT_TEXT {
            return Err(format!("{name} isn't text. Fileflop doesn't start."));
        }
        match std::fs::read_to_string(path.trim()) {
            Err(_) => return Err(format!("{name} names a file that isn't there or can't be read. Fileflop doesn't start without it.")),
            Ok(t) if t.trim_end_matches(['\n', '\r']).is_empty() => return Err(format!("{name} names an empty file. Fileflop doesn't start without the secret in it.")),
            Ok(_) => {}
        }
    }
    Ok(())
}

/// The parts of the accounts the environment sets field by field.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Parts {
    pub provider: Provider,
    pub ldap: crate::ldap::Settings,
    pub mail: crate::mail::Settings,
    pub meaning: crate::meaning::Settings,
}

impl Parts {
    pub fn of(a: &Accounts) -> Parts {
        Parts { provider: a.provider.clone(), ldap: a.ldap.clone(), mail: a.mail.clone(), meaning: a.meaning.clone() }
    }
    fn put(self, a: &mut Accounts) {
        a.provider = self.provider;
        a.ldap = self.ldap;
        a.mail = self.mail;
        a.meaning = self.meaning;
    }
}

/// A shared section or mount made from the environment, as the accounts file remembers it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Before {
    pub id: String,
    pub name: String,
    pub section: bool,
}

/// One made from the environment now: its id, its variables (`FILEFLOP_SECTION_2`), and its name.
#[derive(Clone)]
pub struct Place {
    pub id: String,
    pub var: String,
    pub name: String,
    pub section: bool,
    /// Its `_ENCRYPT` is set: then the control panel's Encryption page can't change it.
    pub encrypt_said: bool,
}

/// What the environment set at this start, kept with the accounts in memory (never written as it is).
#[derive(Clone, Default)]
pub struct State {
    /// The variables in use for sign-in and e-mail.
    pub set: Vec<String>,
    /// Fields kept as they are because the secret beside them comes from the environment.
    pub held: Vec<String>,
    /// Passwords of the file not used, because the environment names another server: written back as
    /// they were, unless a new one was typed.
    dropped: Vec<String>,
    /// Sign-in and e-mail as the accounts file has them: what is written back.
    file: Parts,
    /// Whether members have no own files, as the accounts file has it (written back while the environment
    /// sets it).
    file_no_member_homes: bool,
    /// The default place of new users' files as the accounts file has it (written back while the
    /// environment sets it: `FILEFLOP_HOME_TEMPLATE`).
    file_home_template: crate::homes::Template,
    /// Whether members may add external storage, as the accounts file has it (the same).
    file_members_add_storage: bool,
    /// The quota of everyone's own files, as the accounts file has it (the same: `FILEFLOP_HOME_QUOTA_MB`).
    file_home_quota_mb: u64,
    /// How many days new sharing links work (`FILEFLOP_LINK_DAYS`): it stands over the control panel's, which
    /// is kept in the server's settings as it was.
    pub link_days: Option<u64>,
    /// The browser-tab icon (`FILEFLOP_TAB_ICON`, one of `meta::TAB_ICONS`): it stands over the control panel's,
    /// which is kept in the server's settings as it was.
    pub tab_icon: Option<String>,
    /// Addresses for files and folders (`FILEFLOP_ADDRESSES`): it stands over the control panel's switch, which is
    /// kept in the server's settings as it was.
    pub addresses: Option<bool>,
    /// The languages and the default one as the accounts file has them (the same).
    file_languages: Vec<String>,
    file_language: String,
    pub places: Vec<Place>,
    /// Sections and mounts made in the control panel that have the name of one of the environment's:
    /// set aside while it is there, written back as they were (with where they were in the list).
    covered_sections: Vec<(usize, Section)>,
    covered_mounts: Vec<(usize, Mount)>,
}

/// Names only: never a value.
impl std::fmt::Debug for State {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("State").field("set", &self.set).field("held", &self.held).field("places", &self.places.iter().map(|p| &p.var).collect::<Vec<_>>()).finish_non_exhaustive()
    }
}

impl State {
    pub fn place(&self, id: &str) -> Option<&Place> {
        self.places.iter().find(|p| p.id == id)
    }
    fn locked(&self, name: &str) -> bool {
        self.set.iter().any(|s| s == name) || self.held.iter().any(|s| s == name)
    }
    /// What an admin's page is told.
    pub fn view(&self) -> EnvView {
        EnvView { set: self.set.clone(), held: self.held.clone(), places: self.places.iter().map(|p| p.id.clone()).collect(), place_vars: self.places.iter().map(|p| (p.id.clone(), p.var.clone())).collect() }
    }
}

// ───────────────────────── one field at a time ─────────────────────────

/// `1`: FTP servers, S3 buckets and SMB shares that members add may be inside this network too (remote.rs).
pub const MEMBERS_STORAGE_PRIVATE: &str = "FILEFLOP_MEMBERS_STORAGE_PRIVATE";

/// Whether `FILEFLOP_MEMBERS_STORAGE_PRIVATE` allows it; a value that isn't 1 or 0 is said and counts as 0.
pub fn members_storage_private(env: &Env) -> bool {
    match env.value(MEMBERS_STORAGE_PRIVATE).and_then(|v| v.map(|v| flag(&v).map_err(|e| format!("{MEMBERS_STORAGE_PRIVATE} {e}"))).transpose()) {
        Ok(v) => v.unwrap_or(false),
        Err(e) => {
            eprintln!("fileflop: {e}");
            false
        }
    }
}

/// A storage quota in MB, as a variable gives it: a whole number, 0 for none.
fn quota_of(v: &str) -> Result<u64, String> {
    match v.trim().parse::<u64>() {
        Ok(mb) if mb <= fileflop_shared::api::MOST_QUOTA_MB => Ok(mb),
        _ => Err("is a whole number of MB (1 MB = 1,000,000 bytes), like 50000 for 50 GB; 0 for no quota.".into()),
    }
}

fn flag(v: &str) -> Result<bool, String> {
    match v.trim().to_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => Ok(true),
        "0" | "false" | "no" | "off" => Ok(false),
        _ => Err("is 1 or 0 (true or false).".into()),
    }
}

/// Sets one field from its variable's value. The error says what is wrong without the value.
fn set_field(p: &mut Parts, name: &str, v: &str) -> Result<(), String> {
    let t = v.trim().to_string();
    let (o, l, m, e) = (&mut p.provider, &mut p.ldap, &mut p.mail, &mut p.meaning);
    match name {
        OIDC_ENABLED => o.enabled = flag(v)?,
        OIDC_ISSUER => o.config.issuer = t,
        OIDC_CLIENT_ID => o.config.client_id = t,
        OIDC_CLIENT_SECRET => o.config.client_secret = v.to_string(),
        OIDC_CREATE_ACCOUNTS => o.create_accounts = flag(v)?,
        OIDC_GROUPS => o.groups = crate::accounts::group_names(&t).join(", "),
        OIDC_GROUPS_SCOPE => o.groups_scope = flag(v)?,
        OIDC_CA_CERT => o.config.ca_file = t,
        LDAP_ENABLED => l.enabled = flag(v)?,
        LDAP_ADDRESS => l.address = t,
        LDAP_STARTTLS => l.starttls = flag(v)?,
        LDAP_BIND_DN => l.bind_dn = t,
        LDAP_BIND_PASSWORD => l.bind_password = v.to_string(),
        LDAP_BASE => l.base = t,
        LDAP_FILTER => l.filter = t,
        LDAP_ID_ATTRIBUTE => l.id_attribute = t,
        LDAP_NAME_ATTRIBUTE => l.name_attribute = t,
        LDAP_MEMBER_GROUP => l.member_group = t,
        LDAP_ADMIN_GROUP => l.admin_group = t,
        LDAP_MAINTAINER_GROUP => l.maintainer_group = t,
        LDAP_JOIN_BY_NAME => l.join_by_name = flag(v)?,
        LDAP_CREATE_ACCOUNTS => l.create_accounts = flag(v)?,
        LDAP_JOIN_PROVIDER => l.join_provider = flag(v)?,
        LDAP_JOIN_CLAIM => l.join_claim = t,
        LDAP_JOIN_ATTRIBUTE => l.join_attribute = t,
        LDAP_CA_CERT => l.ca_file = t,
        MAIL_ENABLED => m.enabled = flag(v)?,
        MAIL_HOST => m.host = t.to_lowercase(),
        MAIL_PORT => m.port = t.parse().map_err(|_| "is a port number, like 465 or 587.".to_string())?,
        MAIL_SECURITY => {
            m.security = match t.to_lowercase().as_str() {
                "tls" => fileflop_shared::api::MailSecurity::Tls,
                "starttls" => fileflop_shared::api::MailSecurity::StartTls,
                "none" => fileflop_shared::api::MailSecurity::None,
                _ => return Err("is tls, starttls or none.".into()),
            }
        }
        MAIL_USER => m.user = t,
        MAIL_PASSWORD => m.password = v.to_string(),
        MAIL_FROM_ADDRESS => m.from_address = t,
        MAIL_FROM_NAME => m.from_name = crate::mail::clean_line(&t, 80),
        MAIL_PUBLIC_URL => m.public_url = t.trim_end_matches('/').to_string(),
        EMBEDDINGS_ENABLED => e.enabled = flag(v)?,
        EMBEDDINGS_URL => e.url = t,
        EMBEDDINGS_MODEL => e.model = t,
        EMBEDDINGS_KEY => e.key = v.trim().to_string(),
        EMBEDDINGS_QUERY_PREFIX => e.query_prefix = t,
        EMBEDDINGS_TEXT_PREFIX => e.text_prefix = t,
        EMBEDDINGS_ENCRYPTED => e.encrypted = flag(v)?,
        EMBEDDINGS_CA_CERT => e.ca_file = t,
        _ => return Err("isn't a setting Fileflop knows.".into()),
    }
    Ok(())
}

/// Copies one field, by its variable, from `from` to `to`.
fn copy_field(to: &mut Parts, from: &Parts, name: &str) {
    let (o, l, m, e) = (&mut to.provider, &mut to.ldap, &mut to.mail, &mut to.meaning);
    let (fo, fl, fm, fe) = (&from.provider, &from.ldap, &from.mail, &from.meaning);
    match name {
        OIDC_ENABLED => o.enabled = fo.enabled,
        OIDC_ISSUER => o.config.issuer = fo.config.issuer.clone(),
        OIDC_CLIENT_ID => o.config.client_id = fo.config.client_id.clone(),
        OIDC_CLIENT_SECRET => o.config.client_secret = fo.config.client_secret.clone(),
        OIDC_CREATE_ACCOUNTS => o.create_accounts = fo.create_accounts,
        OIDC_GROUPS => o.groups = fo.groups.clone(),
        OIDC_GROUPS_SCOPE => o.groups_scope = fo.groups_scope,
        OIDC_CA_CERT => o.config.ca_file = fo.config.ca_file.clone(),
        LDAP_ENABLED => l.enabled = fl.enabled,
        LDAP_ADDRESS => l.address = fl.address.clone(),
        LDAP_STARTTLS => l.starttls = fl.starttls,
        LDAP_BIND_DN => l.bind_dn = fl.bind_dn.clone(),
        LDAP_BIND_PASSWORD => l.bind_password = fl.bind_password.clone(),
        LDAP_BASE => l.base = fl.base.clone(),
        LDAP_FILTER => l.filter = fl.filter.clone(),
        LDAP_ID_ATTRIBUTE => l.id_attribute = fl.id_attribute.clone(),
        LDAP_NAME_ATTRIBUTE => l.name_attribute = fl.name_attribute.clone(),
        LDAP_MEMBER_GROUP => l.member_group = fl.member_group.clone(),
        LDAP_ADMIN_GROUP => l.admin_group = fl.admin_group.clone(),
        LDAP_MAINTAINER_GROUP => l.maintainer_group = fl.maintainer_group.clone(),
        LDAP_JOIN_BY_NAME => l.join_by_name = fl.join_by_name,
        LDAP_CREATE_ACCOUNTS => l.create_accounts = fl.create_accounts,
        LDAP_JOIN_PROVIDER => l.join_provider = fl.join_provider,
        LDAP_JOIN_CLAIM => l.join_claim = fl.join_claim.clone(),
        LDAP_JOIN_ATTRIBUTE => l.join_attribute = fl.join_attribute.clone(),
        LDAP_CA_CERT => l.ca_file = fl.ca_file.clone(),
        MAIL_ENABLED => m.enabled = fm.enabled,
        MAIL_HOST => m.host = fm.host.clone(),
        MAIL_PORT => m.port = fm.port,
        MAIL_SECURITY => m.security = fm.security,
        MAIL_USER => m.user = fm.user.clone(),
        MAIL_PASSWORD => m.password = fm.password.clone(),
        MAIL_FROM_ADDRESS => m.from_address = fm.from_address.clone(),
        MAIL_FROM_NAME => m.from_name = fm.from_name.clone(),
        MAIL_PUBLIC_URL => m.public_url = fm.public_url.clone(),
        EMBEDDINGS_ENABLED => e.enabled = fe.enabled,
        EMBEDDINGS_URL => e.url = fe.url.clone(),
        EMBEDDINGS_MODEL => e.model = fe.model.clone(),
        EMBEDDINGS_KEY => e.key = fe.key.clone(),
        EMBEDDINGS_QUERY_PREFIX => e.query_prefix = fe.query_prefix.clone(),
        EMBEDDINGS_TEXT_PREFIX => e.text_prefix = fe.text_prefix.clone(),
        EMBEDDINGS_ENCRYPTED => e.encrypted = fe.encrypted,
        EMBEDDINGS_CA_CERT => e.ca_file = fe.ca_file.clone(),
        _ => {}
    }
}

/// The fields a secret is only sent with: while the secret comes from the environment, they stay as they
/// are, so it never goes to another server than the one it was given for.
fn beside(secret: &str) -> &'static [&'static str] {
    match secret {
        OIDC_CLIENT_SECRET => &[OIDC_ISSUER, OIDC_CLIENT_ID],
        LDAP_BIND_PASSWORD => &[LDAP_ADDRESS, LDAP_BIND_DN],
        MAIL_PASSWORD => &[MAIL_HOST, MAIL_PORT, MAIL_USER],
        EMBEDDINGS_KEY => &[EMBEDDINGS_URL],
        _ => &[],
    }
}

// ───────────────────────── the checks of the control panel ─────────────────────────

/// Someone can always get in when the sign-in service or the directory is away: an admin with a password.
/// (With no accounts yet, the first one is made with a password, and is an admin.)
fn an_admin_can_get_in(a: &Accounts) -> bool {
    a.users.is_empty() || a.users.iter().any(|u| u.password.is_some() && u.is_full_admin() && u.works())
}

/// Nobody comes in through a provider or a directory before the first admin is made on Fileflop's own page,
/// with a password (sign-in can be switched on by the environment before anyone has an account; the first
/// account would be an admin without one).
pub fn first_admin_made(a: &Accounts) -> Result<(), String> {
    if a.users.is_empty() {
        Err("Fileflop has no admin yet. The first one is made on Fileflop's own page, with a password.".into())
    } else {
        Ok(())
    }
}

/// Sign-in through an organisation, switched on: can it be used?
pub fn check_oidc(a: &Accounts, p: &Provider) -> Result<(), String> {
    if p.config.client_id.trim().is_empty() {
        return Err("The client ID is missing.".into());
    }
    if !an_admin_can_get_in(a) {
        return Err("Give an admin a password first, so someone can always get in when the sign-in service is away.".into());
    }
    crate::oidc::check_issuer(&p.config.issuer)?;
    crate::ca::tls_config(&p.config.ca_file).map(|_| ())
}

/// Sign-in through a directory, switched on: can it be used?
pub fn check_ldap(a: &Accounts, s: &crate::ldap::Settings) -> Result<(), String> {
    if !an_admin_can_get_in(a) {
        return Err("Give an admin a password first, so someone can always get in when the directory is away.".into());
    }
    crate::ldap::check(s)
}

// ───────────────────────── reading it at the start ─────────────────────────

/// What the start does with the environment: the lines for the server's output, and whether the accounts
/// file should be written (the list of places made from the environment changed).
pub struct Applied {
    pub lines: Vec<String>,
    pub save: bool,
}

/// Takes the settings the environment gives into the accounts, as they were just read from their file.
pub fn apply(a: &mut Accounts, env: &Env) -> Applied {
    let mut out: Vec<String> = Vec::new();
    let mut state = State { file: Parts::of(a), ..Default::default() };
    for name in env.0.keys() {
        if !known(name) {
            out.push(format!("{name} isn't a setting Fileflop knows; it is left out."));
        }
    }
    let mut parts = Parts::of(a);
    let mut used: Vec<&str> = Vec::new();
    let parts_list: [(&[&str], &str, &str); 4] = [(OIDC, OIDC_ENABLED, "Sign-in through your organisation"), (LDAP, LDAP_ENABLED, "Sign-in through a directory"), (MAIL, MAIL_ENABLED, "E-mail"), (EMBEDDINGS, EMBEDDINGS_ENABLED, "Search by meaning")];
    for (names, enabled, what) in parts_list {
        if part(a, env, &mut parts, &mut state, &mut out, names, enabled, what) {
            used.push(what);
        }
    }
    parts.put(a);
    // These mappings alone must not enable a sign-in method or be saved as manual grants.
    for (name, field) in [
        (OIDC_ADMIN_GROUP, &mut a.provider.admin_group),
        (OIDC_MAINTAINER_GROUP, &mut a.provider.maintainer_group),
        (OIDC_AUDITLOG_GROUP, &mut a.provider.auditlog_group),
        (LDAP_AUDITLOG_GROUP, &mut a.ldap.auditlog_group),
    ] {
        match env.value(name) {
            Ok(value) => *field = value.unwrap_or_default().trim().to_string(),
            Err(e) => out.push(e),
        }
    }
    // What the list of people who may sign in is compared with. Not part of `OIDC` and `LDAP`: one of these
    // alone switches nothing on.
    for (name, what) in [(OIDC_USERNAME_CLAIM, "claim"), (LDAP_USERNAME_CLAIM, "attribute")] {
        let checked = env.value(name).and_then(|v| match v.map(|v| v.trim().to_string()).filter(|v| !v.is_empty()) {
            Some(v) if name == OIDC_USERNAME_CLAIM && (v.chars().count() > 100 || v.chars().any(|c| c.is_control() || c.is_whitespace())) => Err(format!("{name} is the name of one claim, like preferred_username.")),
            Some(v) if name == LDAP_USERNAME_CLAIM && !crate::ldap::valid_attribute(&v) => Err(format!("{name} is the name of one attribute, like uid or userPrincipalName.")),
            v => Ok(v),
        });
        match checked {
            Ok(Some(v)) if name == OIDC_USERNAME_CLAIM => a.provider.username_claim = v,
            Ok(Some(v)) => a.ldap.username_attribute = v,
            Ok(None) => {}
            Err(e) => out.push(format!("{e} The usual {what} is used.")),
        }
    }
    let groups_differ = state.set.iter().any(|s| s == OIDC_GROUPS) && state.file.provider.groups != a.provider.groups || state.set.iter().any(|s| s == LDAP_MEMBER_GROUP) && state.file.ldap.member_group != a.ldap.member_group;
    for s in state.set.clone() {
        for b in beside(&s) {
            if !state.set.iter().any(|x| x == b) && !state.held.iter().any(|x| x == b) {
                state.held.push(b.to_string());
            }
        }
    }
    // Whether members have their own files: one switch.
    match env.value(MY_FILES_FOR_MEMBERS).and_then(|v| v.map(|v| flag(&v).map_err(|e| format!("{MY_FILES_FOR_MEMBERS} {e}"))).transpose()) {
        Ok(Some(on)) => {
            state.file_no_member_homes = a.no_member_homes;
            a.no_member_homes = !on;
            state.set.push(MY_FILES_FOR_MEMBERS.to_string());
            used.push(if on { "My files for members" } else { "no My files for members" });
        }
        Ok(None) => {}
        Err(e) => {
            out.push(e);
            out.push("Whether members have My files stays as it was.".into());
        }
    }
    // Whether members may add external storage of their own: one switch.
    match env.value(MEMBERS_ADD_STORAGE).and_then(|v| v.map(|v| flag(&v).map_err(|e| format!("{MEMBERS_ADD_STORAGE} {e}"))).transpose()) {
        Ok(Some(on)) => {
            state.file_members_add_storage = a.members_add_storage;
            a.members_add_storage = on;
            state.set.push(MEMBERS_ADD_STORAGE.to_string());
            used.push(if on { "members add external storage" } else { "only admins add external storage" });
        }
        Ok(None) => {}
        Err(e) => {
            out.push(e);
            out.push("Whether members may add external storage stays as it was.".into());
        }
    }
    // "Others may ask for access": one switch. Unlike the switches above it is written to the accounts file
    // (`for_disk` leaves it), as the groups are: taking the line out leaves the door as it was.
    match env.value(SIGN_IN_APPROVAL).and_then(|v| v.map(|v| flag(&v).map_err(|e| format!("{SIGN_IN_APPROVAL} {e}"))).transpose()) {
        Ok(Some(on)) => {
            a.approval = on;
            state.set.push(SIGN_IN_APPROVAL.to_string());
            used.push(if on { "others may ask for access" } else { "nobody new asks for access" });
        }
        Ok(None) => {}
        Err(e) => {
            out.push(e);
            out.push("Whether others may ask for access stays as it was.".into());
        }
    }
    // The quota of everyone's own files: a number of MB, 0 for none.
    match env.value(HOME_QUOTA_MB).and_then(|v| v.map(|v| quota_of(&v).map_err(|e| format!("{HOME_QUOTA_MB} {e}"))).transpose()) {
        Ok(Some(mb)) => {
            state.file_home_quota_mb = a.home_quota_mb;
            a.home_quota_mb = mb;
            state.set.push(HOME_QUOTA_MB.to_string());
            used.push(if mb > 0 { "a quota for everyone's own files" } else { "no quota for everyone's own files" });
        }
        Ok(None) => {}
        Err(e) => {
            out.push(e);
            out.push("The quota of everyone's own files stays as it was.".into());
        }
    }
    // How long new sharing links work: a number of days.
    match env.value(LINK_DAYS).map(|v| v.map(|v| link_days_of(&v))) {
        Ok(Some(Ok(days))) => {
            state.link_days = Some(days);
            state.set.push(LINK_DAYS.to_string());
            used.push("the days new links work");
        }
        Ok(Some(Err(()))) => out.push(format!("{LINK_DAYS} is a number of days from 0 (links don't end) to {MOST_LINK_DAYS}; the control panel's is used.")),
        Ok(None) => {}
        Err(e) => out.push(e),
    }
    // The browser-tab icon: one word.
    match env.value(TAB_ICON) {
        Ok(Some(v)) => match TAB_ICONS.iter().find(|i| v.trim().eq_ignore_ascii_case(i)) {
            Some(i) => {
                state.tab_icon = Some(i.to_string());
                state.set.push(TAB_ICON.to_string());
                used.push("the tab icon");
            }
            None => out.push(format!("{TAB_ICON} is one of {}; the control panel's is used.", TAB_ICONS.join(", "))),
        },
        Ok(None) => {}
        Err(e) => out.push(e),
    }
    // Addresses for files and folders: on or off.
    match env.value(ADDRESSES).and_then(|v| v.map(|v| flag(&v).map_err(|e| format!("{ADDRESSES} {e} The control panel's is used."))).transpose()) {
        Ok(Some(on)) => {
            state.addresses = Some(on);
            state.set.push(ADDRESSES.to_string());
            used.push("addresses for files and folders");
        }
        Ok(None) => {}
        Err(e) => out.push(e),
    }
    languages(a, env, &mut state, &mut out, &mut used);
    let tried_sections = sections(a, env, &mut state, &mut out);
    let tried_mounts = mounts(a, env, &mut state, &mut out);
    // Where new users' files are made: after the mounts, whose names it gives.
    match env.value(HOME_TEMPLATE).map(|v| v.map(|v| crate::homes::from_env_value(a, &v))) {
        Ok(Some(Ok(t))) => {
            state.file_home_template = std::mem::replace(&mut a.home_template, t);
            state.set.push(HOME_TEMPLATE.to_string());
            used.push("the place of new users' files");
        }
        Ok(Some(Err(e))) => out.push(format!("{HOME_TEMPLATE} {e} New users' files stay where they were made before.")),
        Ok(None) => {}
        Err(e) => out.push(e),
    }
    let (s, m) = (state.places.iter().filter(|p| p.section).count(), state.places.iter().filter(|p| !p.section).count());
    if s > 0 {
        used.push(if s == 1 { "1 shared section" } else { "shared sections" });
    }
    if m > 0 {
        used.push(if m == 1 { "1 mount" } else { "mounts" });
    }
    // Places the environment made before and doesn't any more: gone from Fileflop, their files untouched.
    for b in &a.env_places {
        // (Nor one that is back under its id: a section of the control panel it had set aside.)
        let back = a.sections.iter().any(|x| x.id == b.id) || a.mounts.iter().any(|x| x.id == b.id);
        if back || state.place(&b.id).is_some() || (b.section && tried_sections.contains(&b.name.to_lowercase())) || (!b.section && tried_mounts.contains(&b.name.to_lowercase())) {
            continue;
        }
        let what = if b.section { "shared section" } else { "mount" };
        out.push(format!("The {what} \"{}\" was set by the environment and no longer is: it is no longer in Fileflop. Its folder and files are untouched.", b.name));
    }
    if !used.is_empty() {
        out.push(format!("From the environment: {}.", used.join(", ")));
    }
    let now: Vec<Before> = state.places.iter().map(|p| Before { id: p.id.clone(), name: p.name.clone(), section: p.section }).collect();
    // (The groups are kept in the file: see the top.)
    let save = now != a.env_places || groups_differ;
    a.env = state;
    Applied { lines: out.into_iter().map(|l| format!("fileflop: {l}")).collect(), save }
}

/// `FILEFLOP_LINK_DAYS`: 0 to `MOST_LINK_DAYS`.
fn link_days_of(v: &str) -> Result<u64, ()> {
    v.trim().parse::<u64>().ok().filter(|d| *d <= MOST_LINK_DAYS).ok_or(())
}

/// The languages people can choose (`FILEFLOP_LANGUAGES`, codes with commas between) and the default one
/// (`FILEFLOP_LANGUAGE`). A wrong value is said by its name and leaves that setting as it was.
fn languages(a: &mut Accounts, env: &Env, state: &mut State, out: &mut Vec<String>, used: &mut Vec<&str>) {
    use fileflop_shared::words::{is_known, settle};
    let codes = |v: &str| v.split([',', ' ', ';']).map(|c| c.trim().to_lowercase()).filter(|c| !c.is_empty()).collect::<Vec<_>>();
    match env.value(LANGUAGES) {
        Ok(Some(v)) => {
            let list = codes(&v);
            match list.iter().find(|c| !is_known(c)) {
                _ if list.is_empty() => out.push(format!("{LANGUAGES} names no language: give codes like en,nl,de. The languages stay as they were.")),
                Some(odd) => out.push(format!("{LANGUAGES} names \"{odd}\", which isn't a language Fileflop has (en, nl, de, fr, es). The languages stay as they were.")),
                None => {
                    state.file_languages = std::mem::replace(&mut a.languages, settle(&list, "").0);
                    state.set.push(LANGUAGES.to_string());
                    used.push("the languages");
                }
            }
        }
        Ok(None) => {}
        Err(e) => out.push(e),
    }
    match env.value(LANGUAGE) {
        Ok(Some(v)) => {
            let code = v.trim().to_lowercase();
            if is_known(&code) {
                state.file_language = std::mem::replace(&mut a.language, code);
                state.set.push(LANGUAGE.to_string());
                used.push("the default language");
            } else {
                out.push(format!("{LANGUAGE} is \"{}\", which isn't a language Fileflop has (en, nl, de, fr, es). The default language stays as it was.", v.trim()));
            }
        }
        Ok(None) => {}
        Err(e) => out.push(e),
    }
    let (list, default) = settle(&a.languages, &a.language);
    if state.set.iter().any(|s| s == LANGUAGE) && default != a.language {
        out.push(format!("{LANGUAGE} is {}, which isn't one of the languages people can choose ({}): {default} is the default.", a.language, list.join(", ")));
    }
}

/// Is this a variable Fileflop reads? Only the parts read here are looked at: the others are read elsewhere.
fn known(name: &str) -> bool {
    let plain = name.strip_suffix("_FILE").filter(|n| is_secret(n)).unwrap_or(name);
    // (Not part of the sign-in settings: read by sync.rs, and on their own in `apply`.)
    if [LDAP_SYNC_HOURS, OIDC_USERNAME_CLAIM, LDAP_USERNAME_CLAIM, OIDC_ADMIN_GROUP, OIDC_MAINTAINER_GROUP, OIDC_AUDITLOG_GROUP, LDAP_AUDITLOG_GROUP].contains(&plain) {
        return true;
    }
    if ["FILEFLOP_OIDC_", "FILEFLOP_LDAP_", "FILEFLOP_MAIL_", "FILEFLOP_EMBEDDINGS_"].iter().any(|p| plain.starts_with(p)) {
        return OIDC.contains(&plain) || LDAP.contains(&plain) || MAIL.contains(&plain) || EMBEDDINGS.contains(&plain);
    }
    for (prefix, fields) in [("FILEFLOP_SECTION_", SECTION_FIELDS), ("FILEFLOP_MOUNT_", MOUNT_FIELDS)] {
        if let Some(rest) = plain.strip_prefix(prefix) {
            return match rest.split_once('_') {
                Some((n, field)) => n.parse::<u32>().is_ok() && !n.starts_with('+') && fields.contains(&field),
                None => false,
            };
        }
    }
    true
}

/// One part (sign-in through an organisation, a directory, or e-mail): all its variables are used, or none.
/// Giving any of them switches the part on, unless its `…_ENABLED` says 0. True when it was used.
#[allow(clippy::too_many_arguments)]
fn part(a: &Accounts, env: &Env, parts: &mut Parts, state: &mut State, out: &mut Vec<String>, names: &[&str], enabled: &str, what: &str) -> bool {
    let mut next = parts.clone();
    let mut set: Vec<String> = Vec::new();
    let mut wrong: Vec<String> = Vec::new();
    for name in names {
        match env.value(name) {
            Ok(Some(v)) => match set_field(&mut next, name, &v) {
                Ok(()) => set.push(name.to_string()),
                Err(e) => wrong.push(format!("{name} {e}")),
            },
            Ok(None) => {}
            Err(e) => wrong.push(e),
        }
    }
    if set.is_empty() && wrong.is_empty() {
        return false;
    }
    if !env.given(enabled) {
        let _ = set_field(&mut next, enabled, "1");
        set.push(enabled.to_string());
    }
    // A password kept in the file goes only to the server it was given for: when the environment names
    // another one (and not the password), it isn't used.
    for secret in names.iter().filter(|n| is_secret(n) && !set.iter().any(|s| s == *n)) {
        let moved = beside(secret).iter().any(|b| {
            let mut probe = next.clone();
            copy_field(&mut probe, &state.file, b);
            set.iter().any(|s| s == b) && serde_json::to_value(&probe).ok() != serde_json::to_value(&next).ok()
        });
        if moved {
            let _ = set_field(&mut next, secret, "");
            state.dropped.push(secret.to_string());
        }
    }
    let checked = if !wrong.is_empty() {
        Err(wrong)
    } else {
        let on = match enabled {
            OIDC_ENABLED => next.provider.enabled.then(|| check_oidc(a, &next.provider)),
            LDAP_ENABLED => next.ldap.enabled.then(|| check_ldap(a, &next.ldap)),
            EMBEDDINGS_ENABLED => next.meaning.enabled.then(|| crate::meaning::check(&next.meaning)),
            _ => next.mail.enabled.then(|| crate::mail::check(&next.mail)),
        };
        match on {
            Some(Err(e)) => Err(vec![format!("{}: {e}", set.iter().filter(|s| s.as_str() != enabled).cloned().collect::<Vec<_>>().join(", "))]),
            _ => Ok(()),
        }
    };
    match checked {
        Err(lines) => {
            out.extend(lines);
            out.push(format!("{what} from the environment isn't used: it stays as it was."));
            false
        }
        Ok(()) => {
            *parts = next;
            state.set.extend(set);
            true
        }
    }
}

/// The numbers of the sections or mounts given (`FILEFLOP_SECTION_<n>_…`), in order.
fn numbers(env: &Env, prefix: &str) -> Vec<u32> {
    let mut v: Vec<u32> = env.0.keys().filter_map(|k| k.strip_prefix(prefix)?.split_once('_')?.0.parse().ok()).collect();
    v.dedup();
    v.sort_unstable();
    v.dedup();
    v
}

/// An id made from the name, the same at every start (rights, collections and links refer to it).
pub fn id_from_name(kind: &str, name: &str) -> String {
    use sha2::{Digest, Sha256};
    let h = Sha256::digest(format!("fileflop {kind} {}", name.trim().to_lowercase()).as_bytes());
    format!("{kind}{}", h.iter().take(8).map(|b| format!("{b:02x}")).collect::<String>())
}

/// The shared sections of the environment. Returns the names (in small letters) of those it tried to
/// make, made or not.
fn sections(a: &mut Accounts, env: &Env, state: &mut State, out: &mut Vec<String>) -> Vec<String> {
    let mut tried = Vec::new();
    for n in numbers(env, "FILEFLOP_SECTION_") {
        let p = format!("FILEFLOP_SECTION_{n}");
        let mut wrong: Vec<String> = Vec::new();
        let mut get = |field: &str| -> Option<String> {
            match env.value(&format!("{p}_{field}")) {
                Ok(v) => v.map(|v| v.trim().to_string()),
                Err(e) => {
                    wrong.push(e);
                    None
                }
            }
        };
        let (name, folder, writable, everyone, groups, encrypting, quota) = (get("NAME"), get("FOLDER"), get("WRITABLE"), get("EVERYONE"), get("GROUPS"), get("ENCRYPT"), get("QUOTA_MB"));
        let quota_mb = quota.map(|q| quota_of(&q).unwrap_or_else(|e| {
            wrong.push(format!("{p}_QUOTA_MB {e}"));
            0
        })).unwrap_or(0);
        let mut flag_of = |field: &str, v: Option<String>| v.and_then(|v| flag(&v).map_err(|e| wrong.push(format!("{p}_{field} {e}"))).ok());
        let (writable, everyone) = (flag_of("WRITABLE", writable).unwrap_or(false), flag_of("EVERYONE", everyone));
        let Some(name) = name else {
            wrong.push(format!("{p}_NAME is missing: every section needs a name."));
            report(out, &wrong, &p, "shared section");
            continue;
        };
        tried.push(name.to_lowercase());
        let derived = id_from_name("s", &name);
        if state.places.iter().any(|x| x.section && x.name.to_lowercase() == name.to_lowercase()) {
            wrong.push(format!("{p}_NAME: another section of the environment has the same name."));
        }
        // Groups by their names: they must be in Fileflop already (made on the Groups page).
        let mut chosen: Vec<SectionGroup> = Vec::new();
        for g in groups.iter().flat_map(|g| g.split(',')).map(str::trim).filter(|g| !g.is_empty()) {
            match a.groups.iter().find(|x| x.name.to_lowercase() == g.to_lowercase()) {
                Some(x) if !chosen.iter().any(|c| c.id == x.id) => chosen.push(SectionGroup { id: x.id.clone(), writable }),
                Some(_) => {}
                None => {
                    wrong.push(format!("{p}_GROUPS names a group Fileflop doesn't have. Make it on the Groups page of the control panel, then start Fileflop again."));
                    break;
                }
            }
        }
        let (encrypt, sealed) = encrypt_of(encrypting.as_deref(), &p, &mut wrong);
        if !wrong.is_empty() {
            report(out, &wrong, &p, "shared section");
            continue;
        }
        // A section of the control panel with the same name is set aside while this one is there.
        let at = a.sections.iter().position(|s| s.name.to_lowercase() == name.to_lowercase() && state.place(&s.id).is_none());
        let covered = at.map(|i| (i, a.sections.remove(i)));
        // No folder given: one of its own, in Fileflop's storage.
        let its_folder = match folder.as_deref().map(str::trim).filter(|f| !f.is_empty()) {
            Some(f) => crate::api::free_folder(a, f),
            None => crate::api::folder_of_its_own(a, &name),
        };
        match its_folder {
            Err(e) => {
                if let Some((i, s)) = covered {
                    a.sections.insert(i, s);
                }
                report(out, &[format!("{p}_FOLDER: {e}")], &p, "shared section");
            }
            Ok(folder) => {
                let id = covered.as_ref().map(|(_, s)| s.id.clone()).unwrap_or(derived);
                let section = Section { id: id.clone(), name: name.clone(), folder, encrypt, sealed, writable, everyone: everyone.unwrap_or(chosen.is_empty()), groups: chosen, quota_mb };
                match covered {
                    Some((i, old)) => {
                        out.push(format!("{p}_NAME: the section of that name made in the control panel is set aside while this one is set (it comes back when the variable goes; its folder is untouched)."));
                        a.sections.insert(i, section);
                        state.covered_sections.push((i, old));
                    }
                    None => a.sections.push(section),
                }
                state.places.push(Place { id, var: p.clone(), name, section: true, encrypt_said: encrypting.is_some() });
            }
        }
    }
    tried
}

/// The mounts of the environment: of no one person; for everyone, or (with `_GROUPS`) only for those groups
/// as a shared section of the environment is. Returns the names (in small letters) of those it tried to make.
fn mounts(a: &mut Accounts, env: &Env, state: &mut State, out: &mut Vec<String>) -> Vec<String> {
    let mut tried = Vec::new();
    for n in numbers(env, "FILEFLOP_MOUNT_") {
        let p = format!("FILEFLOP_MOUNT_{n}");
        let mut wrong: Vec<String> = Vec::new();
        let mut get = |field: &str| -> Option<String> {
            match env.value(&format!("{p}_{field}")) {
                Ok(v) => v.map(|v| if field == "FTP_PASSWORD" || field == "SMB_PASSWORD" { v } else { v.trim().to_string() }),
                Err(e) => {
                    wrong.push(e);
                    None
                }
            }
        };
        let fields: BTreeMap<&str, String> = MOUNT_FIELDS.iter().filter_map(|f| get(f).map(|v| (*f, v))).collect();
        let field = |f: &str| fields.get(f).cloned().unwrap_or_default();
        let Some(name) = fields.get("NAME").cloned() else {
            wrong.push(format!("{p}_NAME is missing: every mount needs a name."));
            report(out, &wrong, &p, "mount");
            continue;
        };
        tried.push(name.to_lowercase());
        let writable = match fields.get("WRITABLE") {
            Some(v) => flag(v).map_err(|e| wrong.push(format!("{p}_WRITABLE {e}"))).unwrap_or(false),
            None => false,
        };
        let everyone = fields.get("EVERYONE").and_then(|v| flag(v).map_err(|e| wrong.push(format!("{p}_EVERYONE {e}"))).ok());
        // Groups by their names: they must be in Fileflop already (made on the Groups page).
        let mut chosen: Vec<SectionGroup> = Vec::new();
        for g in fields.get("GROUPS").iter().flat_map(|g| g.split(',')).map(str::trim).filter(|g| !g.is_empty()) {
            match a.groups.iter().find(|x| x.name.to_lowercase() == g.to_lowercase()) {
                Some(x) if !chosen.iter().any(|c| c.id == x.id) => chosen.push(SectionGroup { id: x.id.clone(), writable }),
                Some(_) => {}
                None => {
                    wrong.push(format!("{p}_GROUPS names a group Fileflop doesn't have. Make it on the Groups page of the control panel, then start Fileflop again."));
                    break;
                }
            }
        }
        let kind = match field("KIND").to_lowercase().as_str() {
            "" | "folder" => MountKind::Folder,
            "nfs" => MountKind::Nfs,
            "ftp" => MountKind::Ftp,
            "s3" => MountKind::S3,
            "smb" => MountKind::Smb,
            _ => {
                wrong.push(format!("{p}_KIND is folder, nfs, ftp, s3 or smb."));
                MountKind::Folder
            }
        };
        if state.places.iter().any(|x| !x.section && x.name.to_lowercase() == name.to_lowercase()) {
            wrong.push(format!("{p}_NAME: another mount of the environment has the same name."));
        }
        let (encrypt, sealed) = encrypt_of(fields.get("ENCRYPT").map(String::as_str), &p, &mut wrong);
        if !wrong.is_empty() {
            report(out, &wrong, &p, "mount");
            continue;
        }
        // (A mount of the control panel for everyone or for groups; never someone's own.)
        let at = a.mounts.iter().position(|m| (m.everyone || m.owner.is_empty()) && m.name.to_lowercase() == name.to_lowercase() && state.place(&m.id).is_none());
        let covered = at.map(|i| (i, a.mounts.remove(i)));
        let id = covered.as_ref().map(|(_, m)| m.id.clone()).unwrap_or_else(|| id_from_name("m", &name));
        // Without `_GROUPS`: for everyone, as before.
        let everyone = everyone.unwrap_or(chosen.is_empty());
        let mut m = Mount { id: id.clone(), name: name.clone(), kind, folder: Default::default(), nfs_source: String::new(), ftp: Default::default(), s3: Default::default(), smb: Default::default(), encrypt, sealed, writable, everyone, owner: String::new(), groups: chosen };
        // The same checks as for a mount added in the control panel.
        let made: Result<(), String> = match kind {
            MountKind::Folder if field("FOLDER").is_empty() => Err(format!("{p}_FOLDER is missing: a mount of a folder needs it.")),
            MountKind::Folder => crate::api::free_folder_for(a, &field("FOLDER"), &id).map(|f| m.folder = f).map_err(|e| format!("{p}_FOLDER: {e}")),
            MountKind::Nfs if !field("FOLDER").is_empty() => crate::api::free_folder_for(a, &field("FOLDER"), &id).map(|f| m.folder = f).map_err(|e| format!("{p}_FOLDER: {e}")),
            MountKind::Nfs => crate::nfs::valid_source(&field("NFS_SOURCE")).map(|()| {
                m.nfs_source = field("NFS_SOURCE");
                m.folder = crate::store::data_dir().join("mounts").join(&id);
            }).map_err(|e| format!("{p}_NFS_SOURCE: {e}")),
            MountKind::Ftp => crate::ftp::check_host(&field("FTP_HOST")).map_err(|e| format!("{p}_FTP_HOST: {e}")).and_then(|()| {
                let port = crate::ftp::port_of(&field("FTP_PORT")).map_err(|e| format!("{p}_FTP_PORT: {e}"))?;
                m.ftp = crate::ftp::Target { host: field("FTP_HOST"), port, user: field("FTP_USER"), password: field("FTP_PASSWORD"), dir: field("FTP_DIR"), outside_only: false };
                Ok(())
            }),
            MountKind::S3 => {
                // Path style unless told otherwise, for any store but AWS itself.
                let path_style = match fields.get("S3_PATH_STYLE") {
                    Some(v) => flag(v).map_err(|e| format!("{p}_S3_PATH_STYLE {e}")),
                    None => Ok(!field("S3_ENDPOINT").is_empty()),
                };
                path_style.and_then(|path_style| {
                    let form = fileflop_shared::api::S3Form {
                        endpoint: field("S3_ENDPOINT"),
                        region: field("S3_REGION"),
                        bucket: field("S3_BUCKET"),
                        prefix: field("S3_PREFIX"),
                        access_key: field("S3_ACCESS_KEY"),
                        secret_key: field("S3_SECRET_KEY"),
                        path_style,
                    };
                    crate::s3::Target::from_form(&form).map(|t| m.s3 = t).map_err(|e| format!("{p}_S3_…: {e}"))
                })
            }
            MountKind::Smb => {
                let form = fileflop_shared::api::SmbForm {
                    server: field("SMB_SERVER"),
                    port: field("SMB_PORT"),
                    share: field("SMB_SHARE"),
                    dir: field("SMB_DIR"),
                    domain: field("SMB_DOMAIN"),
                    user: field("SMB_USER"),
                    password: field("SMB_PASSWORD"),
                };
                crate::smb::Target::from_form(&form).map(|t| m.smb = t).map_err(|e| format!("{p}_SMB_…: {e}"))
            }
        };
        match made {
            Err(e) => {
                if let Some((i, old)) = covered {
                    a.mounts.insert(i, old);
                }
                report(out, &[e], &p, "mount");
            }
            Ok(()) => {
                match covered {
                    Some((i, old)) => {
                        out.push(format!("{p}_NAME: the mount of that name made in the control panel is set aside while this one is set (it comes back when the variable goes)."));
                        a.mounts.insert(i, m);
                        state.covered_mounts.push((i, old));
                    }
                    None => a.mounts.push(m),
                }
                state.places.push(Place { id, var: p, name, section: false, encrypt_said: fields.contains_key("ENCRYPT") });
            }
        }
    }
    tried
}

fn report(out: &mut Vec<String>, wrong: &[String], p: &str, what: &str) {
    out.extend(wrong.iter().cloned());
    out.push(format!("{p}_…: this {what} isn't made."));
}

// ───────────────────────── writing, and changes from the page ─────────────────────────

/// The accounts as they are written to their file: sign-in and e-mail with the file's own values where the
/// environment sets them (so no secret of it is written), without the sections and mounts it made, with
/// those it set aside back where they were.
/// `_ENCRYPT` of a section or a mount: encrypting what is put there (sealed.rs). "read": nothing new is
/// encrypted, what was is still opened. Gives (encrypt, open).
fn encrypt_of(value: Option<&str>, p: &str, wrong: &mut Vec<String>) -> (bool, bool) {
    match value.map(|v| v.trim().to_lowercase()) {
        None => (false, false),
        Some(v) if v == "read" => (false, true),
        Some(v) => match flag(&v) {
            Ok(on) => (on, on),
            Err(_) => {
                wrong.push(format!("{p}_ENCRYPT is 1, 0 or read (read: nothing new is encrypted, what was encrypted is still opened)."));
                (false, false)
            }
        },
    }
}

/// `FILEFLOP_ENCRYPT_FILES`: the same for Fileflop's own storage (people's own files and the sections it
/// keeps itself). Once it was on, encrypted files there stay opened also when the variable is taken away
/// (kept in the accounts), so they never turn up as unreadable files. True: that has to be saved.
pub use fileflop_shared::env::ENCRYPT_FILES;

pub fn encrypt_own(a: &mut Accounts, env: &Env) -> Result<bool, String> {
    let mut wrong = Vec::new();
    let (encrypt, open) = encrypt_of(env.plain(ENCRYPT_FILES), "FILEFLOP", &mut wrong);
    if !wrong.is_empty() {
        return Err(format!("{ENCRYPT_FILES} is 1, 0 or read (read: nothing new is encrypted, what was encrypted is still opened). Fileflop doesn't start."));
    }
    // Not said by the environment: as the control panel's Encryption page left it.
    if env.plain(ENCRYPT_FILES).is_none() {
        // (What the environment said at a start before isn't the page's word.)
        if a.own_from_env {
            a.encrypt_own = false;
        }
        a.own_from_env = false;
        let save = a.encrypt_own && !a.sealed_own;
        a.sealed_own |= a.encrypt_own;
        return Ok(save);
    }
    let save = open && !a.sealed_own;
    a.own_from_env = true;
    a.encrypt_own = encrypt;
    a.sealed_own |= open;
    Ok(save)
}

pub fn for_disk(a: &Accounts) -> Accounts {
    let mut d = a.clone();
    // (What the environment says about encrypting new files is its to say at every start.)
    if a.own_from_env {
        d.encrypt_own = false;
    }
    let s = &a.env;
    let mut parts = Parts::of(a);
    // (The groups that may sign in stay as the environment gave them: see the top.)
    for name in s.set.iter().filter(|n| !SIGN_IN_GROUPS.contains(&n.as_str())) {
        copy_field(&mut parts, &s.file, name);
    }
    for name in &s.dropped {
        let mut probe = parts.clone();
        let _ = set_field(&mut probe, name, "");
        if serde_json::to_value(&probe).ok() == serde_json::to_value(&parts).ok() {
            copy_field(&mut parts, &s.file, name);
        }
    }
    parts.put(&mut d);
    if s.locked(MY_FILES_FOR_MEMBERS) {
        d.no_member_homes = s.file_no_member_homes;
    }
    if s.locked(HOME_TEMPLATE) {
        d.home_template = s.file_home_template.clone();
    }
    if s.locked(MEMBERS_ADD_STORAGE) {
        d.members_add_storage = s.file_members_add_storage;
    }
    if s.locked(HOME_QUOTA_MB) {
        d.home_quota_mb = s.file_home_quota_mb;
    }
    if s.locked(LANGUAGES) {
        d.languages = s.file_languages.clone();
    }
    if s.locked(LANGUAGE) {
        d.language = s.file_language.clone();
    }
    d.sections.retain(|x| s.place(&x.id).is_none());
    d.mounts.retain(|x| s.place(&x.id).is_none());
    for (i, x) in &s.covered_sections {
        d.sections.insert((*i).min(d.sections.len()), x.clone());
    }
    for (i, x) in &s.covered_mounts {
        d.mounts.insert((*i).min(d.mounts.len()), x.clone());
    }
    d.env_places = s.places.iter().map(|p| Before { id: p.id.clone(), name: p.name.clone(), section: p.section }).collect();
    d.env = State::default();
    d
}

/// A change of sign-in or e-mail from the control panel (`next`: the settings as they would be), refused
/// when it changes something the environment sets, or a field kept because of a secret it sets.
/// `secret_typed`: a new secret was typed. What the environment sets is then put into `next` again.
pub fn guard(a: &Accounts, names: &[&str], next: &mut Parts, secret_typed: bool) -> Result<(), String> {
    let s = &a.env;
    let now = Parts::of(a);
    let json = |p: &Parts| serde_json::to_value(p).unwrap_or_default();
    for name in names.iter().filter(|n| s.locked(n)) {
        let changed = if is_secret(name) {
            secret_typed
        } else {
            let mut probe = next.clone();
            copy_field(&mut probe, &now, name);
            json(&probe) != json(next)
        };
        if changed {
            return Err(if s.set.iter().any(|x| x == name) {
                format!("That is set by the environment ({name}), so it can't be changed here.")
            } else {
                format!("That stays as it is while the password beside it comes from the environment ({name} is kept).")
            });
        }
    }
    for name in names.iter().filter(|n| s.locked(n)) {
        copy_field(next, &now, name);
    }
    Ok(())
}

/// A single switch the environment sets can't be changed in the control panel.
pub fn not_set_by_it(a: &Accounts, name: &str) -> Result<(), String> {
    if a.env.locked(name) {
        Err(format!("That is set by the environment ({name}), so it can't be changed here."))
    } else {
        Ok(())
    }
}

/// A shared section or mount made from the environment can't be changed or removed in the control panel.
pub fn not_a_place_of_it(a: &Accounts, id: &str) -> Result<(), String> {
    match a.env.place(id) {
        Some(p) => Err(format!("That one is set by the environment ({}_…), so it can't be changed here.", p.var)),
        None => Ok(()),
    }
}

/// A new section's name, not taken by one of the environment's.
pub fn name_free(a: &Accounts, name: &str) -> Result<(), String> {
    let taken = a.sections.iter().any(|s| a.env.place(&s.id).is_some() && s.name.to_lowercase() == name.trim().to_lowercase());
    if taken {
        Err("A section of that name is set by the environment. Choose another name.".into())
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::Role;
    use crate::store;
    use crate::tests::scratch;

    const SECRET: &str = "env-secret-Zq81";

    /// A scratch data folder for the thread, with an admin who has a password.
    fn start(name: &str) -> (crate::tests::Scratch, Accounts) {
        let d = scratch(name);
        store::TEST_ROOT.with(|r| *r.borrow_mut() = Some(d.to_path_buf()));
        std::fs::create_dir_all(store::homes_dir()).unwrap();
        let mut a = Accounts::default();
        a.add_user("alice", "", Some("a long password"), Role::Admin, None, &store::homes_dir()).unwrap();
        (d, a)
    }

    fn joined(r: &Applied) -> String {
        r.lines.join("\n")
    }

    #[test]
    fn each_part_is_read_from_a_made_up_environment() {
        let (d, mut a) = start("env-parts");
        let secret_file = d.join("mail-secret");
        std::fs::write(&secret_file, format!("{SECRET}\n")).unwrap();
        let env = Env::of(&[
            (OIDC_ISSUER, "https://login.example.com/realms/office"),
            (OIDC_CLIENT_ID, "fileflop"),
            (OIDC_CLIENT_SECRET, SECRET),
            (LDAP_ADDRESS, "ldaps://ldap.example.com"),
            (LDAP_BASE, "ou=people,dc=example,dc=com"),
            (LDAP_JOIN_BY_NAME, "yes"),
            (MAIL_HOST, "Mail.Example.com"),
            (MAIL_PORT, "587"),
            (MAIL_SECURITY, "starttls"),
            (MAIL_USER, "fileflop"),
            ("FILEFLOP_MAIL_PASSWORD_FILE", secret_file.to_str().unwrap()),
            (MAIL_FROM_ADDRESS, "fileflop@example.com"),
        ]);
        let r = apply(&mut a, &env);
        assert!(a.provider.enabled && a.provider.config.client_id == "fileflop" && a.provider.config.client_secret == SECRET, "{}", joined(&r));
        assert!(a.ldap.enabled && a.ldap.join_by_name && a.ldap.base == "ou=people,dc=example,dc=com");
        assert!(a.mail.enabled && a.mail.host == "mail.example.com" && a.mail.port == 587 && a.mail.password == SECRET, "the file's line end is dropped");
        assert_eq!(a.mail.security, fileflop_shared::api::MailSecurity::StartTls);
        assert!(joined(&r).contains("From the environment: Sign-in through your organisation, Sign-in through a directory, E-mail."));
        let v = a.env.view();
        assert!(v.set.contains(&OIDC_ENABLED.to_string()) && v.set.contains(&MAIL_PASSWORD.to_string()), "switched on by being given");
        assert!(v.lock(LDAP_FILTER).is_none(), "what isn't given stays changeable");
        assert!(v.held.is_empty(), "every field beside a secret is set here");
        assert!(!joined(&r).contains(SECRET));
        // Written down: none of it, and the file's own values stay.
        a.save().unwrap();
        let text = std::fs::read_to_string(store::accounts_path().unwrap()).unwrap();
        assert!(!text.contains(SECRET) && !text.contains("login.example.com") && !text.contains("mail.example.com"), "{text}");
        let back = Accounts::load();
        assert!(!back.provider.enabled && !back.mail.enabled);
        assert!(!format!("{:?}", a.env).contains(SECRET));
        store::TEST_ROOT.with(|r| *r.borrow_mut() = None);
    }

    #[test]
    fn link_days_are_a_locked_number_of_days() {
        let (_d, mut a) = start("env-link-days");
        let r = apply(&mut a, &Env::of(&[(LINK_DAYS, " 14 ")]));
        assert_eq!(a.env.link_days, Some(14), "{}", joined(&r));
        assert!(a.env.view().locked(LINK_DAYS) && joined(&r).contains("the days new links work"));
        assert!(not_set_by_it(&a, LINK_DAYS).unwrap_err().contains(LINK_DAYS));
        let r = apply(&mut a, &Env::of(&[(LINK_DAYS, "0")]));
        assert_eq!(a.env.link_days, Some(0), "0: new links don't end; {}", joined(&r));
        for wrong in ["3651", "-1", "a week", "7.5"] {
            let r = apply(&mut a, &Env::of(&[(LINK_DAYS, wrong)]));
            assert_eq!(a.env.link_days, None, "{wrong}");
            assert!(joined(&r).contains("FILEFLOP_LINK_DAYS is a number of days") && !a.env.view().locked(LINK_DAYS), "{wrong}: {}", joined(&r));
        }
        let r = apply(&mut a, &Env::of(&[]));
        assert!(a.env.link_days.is_none() && !joined(&r).contains("LINK_DAYS"));
        store::TEST_ROOT.with(|r| *r.borrow_mut() = None);
    }

    #[test]
    fn addresses_are_a_locked_switch() {
        let (_d, mut a) = start("env-addresses");
        let r = apply(&mut a, &Env::of(&[(ADDRESSES, "0")]));
        assert_eq!(a.env.addresses, Some(false), "{}", joined(&r));
        assert!(a.env.view().locked(ADDRESSES) && joined(&r).contains("addresses for files and folders"));
        assert!(not_set_by_it(&a, ADDRESSES).unwrap_err().contains(ADDRESSES));
        let r = apply(&mut a, &Env::of(&[(ADDRESSES, "maybe")]));
        assert_eq!(a.env.addresses, None);
        assert!(joined(&r).contains("FILEFLOP_ADDRESSES is 1 or 0") && !a.env.view().locked(ADDRESSES), "{}", joined(&r));
        let r = apply(&mut a, &Env::of(&[]));
        assert!(a.env.addresses.is_none() && !joined(&r).contains("ADDRESSES"));
    }

    #[test]
    fn the_tab_icon_is_a_locked_word() {
        let mut a = Accounts::default();
        let r = apply(&mut a, &Env::of(&[(TAB_ICON, " Plain ")]));
        assert_eq!(a.env.tab_icon.as_deref(), Some("plain"), "{}", joined(&r));
        assert!(a.env.view().locked(TAB_ICON) && joined(&r).contains("the tab icon"));
        assert!(not_set_by_it(&a, TAB_ICON).unwrap_err().contains(TAB_ICON));
        // It stands over the control panel's choice, which is kept as it was.
        let chosen = fileflop_shared::meta::ServerSettings { tab_icon: "white".into(), ..Default::default() };
        assert_eq!(crate::export::tab_icon(&a, &chosen), "plain");
        for wrong in ["pink", "orange tile", "logo.png"] {
            let r = apply(&mut a, &Env::of(&[(TAB_ICON, wrong)]));
            assert_eq!(a.env.tab_icon, None, "{wrong}");
            assert!(joined(&r).contains("FILEFLOP_TAB_ICON is one of orange, dark, white, plain, folder, logo") && !a.env.view().locked(TAB_ICON), "{wrong}: {}", joined(&r));
        }
        let r = apply(&mut a, &Env::of(&[]));
        assert!(a.env.tab_icon.is_none() && !joined(&r).contains("TAB_ICON"));
        assert_eq!(crate::export::tab_icon(&a, &chosen), "white", "without it, the control panel's");
        // The environment's "logo" while there is none: the orange tile.
        apply(&mut a, &Env::of(&[(TAB_ICON, "logo")]));
        assert_eq!(crate::export::tab_icon(&a, &chosen), "orange");
        // What is handed out: the environment's word, the logo only while there is one.
        assert_eq!(fileflop_shared::meta::tab_icon_shown("logo", true), "logo");
        assert_eq!(fileflop_shared::meta::tab_icon_shown("logo", false), "orange");
        assert_eq!(fileflop_shared::meta::tab_icon_shown("", false), "orange");
    }

    #[test]
    fn my_files_for_members_is_one_locked_switch() {
        let (_d, mut a) = start("env-my-files");
        let riley = a.add_user("riley", "", Some("a long password"), Role::Member, None, &store::homes_dir()).unwrap();
        let alice = a.users[0].clone();
        assert!(a.roots_for(&riley).iter().any(|r| r.kind == crate::accounts::RootKind::Home), "on unless switched off");
        let r = apply(&mut a, &Env::of(&[(MY_FILES_FOR_MEMBERS, "0")]));
        assert!(a.no_member_homes && joined(&r).contains("no My files for members"), "{}", joined(&r));
        assert!(a.env.view().locked(MY_FILES_FOR_MEMBERS));
        assert!(a.roots_for(&riley).iter().all(|r| r.kind != crate::accounts::RootKind::Home));
        assert!(a.roots_for(&alice).iter().any(|r| r.kind == crate::accounts::RootKind::Home), "an admin keeps theirs");
        assert!(a.home_put_aside(&riley, &format!("home-{}", riley.id)) && !a.home_put_aside(&alice, &format!("home-{}", alice.id)));
        assert!(not_set_by_it(&a, MY_FILES_FOR_MEMBERS).unwrap_err().contains(MY_FILES_FOR_MEMBERS));
        // Written down: the file's own value (on).
        a.save().unwrap();
        assert!(!Accounts::load().no_member_homes);
        // A wrong value: said by its name, and the switch stays as it was.
        let mut b = Accounts::load();
        let r = apply(&mut b, &Env::of(&[(MY_FILES_FOR_MEMBERS, "maybe")]));
        assert!(!b.no_member_homes && joined(&r).contains("FILEFLOP_MY_FILES_FOR_MEMBERS is 1 or 0") && !b.env.view().locked(MY_FILES_FOR_MEMBERS), "{}", joined(&r));
        assert!(not_set_by_it(&b, MY_FILES_FOR_MEMBERS).is_ok());
        store::TEST_ROOT.with(|r| *r.borrow_mut() = None);
    }

    #[test]
    fn the_default_place_of_new_users_files_comes_from_the_environment() {
        let (d, mut a) = start("env-home-template");
        std::fs::create_dir_all(d.join("nas/users")).unwrap();
        std::fs::write(d.join("nas/readme.txt"), "the old file server").unwrap();
        let nas = d.join("nas").to_string_lossy().to_string();
        let env = Env::of(&[("FILEFLOP_MOUNT_1_NAME", "Home folders"), ("FILEFLOP_MOUNT_1_FOLDER", &nas), (HOME_TEMPLATE, "home FOLDERS/users/{name}")]);
        let r = apply(&mut a, &env);
        assert!(joined(&r).contains("the place of new users' files"), "{}", joined(&r));
        assert_eq!(a.home_template.pattern, "users/{name}", "the mounted source's name whatever its capitals");
        assert!(a.env.view().locked(HOME_TEMPLATE));
        assert!(not_set_by_it(&a, HOME_TEMPLATE).unwrap_err().contains(HOME_TEMPLATE));
        // A new account gets its files there; the first admin had theirs already.
        let riley = a.add_user("riley@example.com", "", Some("a long password"), Role::Member, None, &store::homes_dir()).unwrap();
        let on_nas = d.join("nas/users").canonicalize().unwrap().join("riley");
        assert_eq!(riley.home, on_nas);
        assert!(a.users[0].home_in.is_none());
        // Written down: the file's own value (Fileflop's own storage); the person's place stays.
        a.save().unwrap();
        let mut b = Accounts::load();
        assert!(b.home_template.mount.is_empty());
        // At the next start the mounted source, holding riley's files, is made again all the same.
        let r = apply(&mut b, &env);
        crate::homes::settle(&mut b);
        assert!(!joined(&r).contains("FOLDER"), "{}", joined(&r));
        assert_eq!(b.user(&riley.id).unwrap().home, on_nas);
        // Wrong values: said by name, and nothing is locked.
        for (value, says) in [("Nowhere/users/{name}", "names no mounted source"), ("Home folders/users", "{name}"), ("Home folders/../{name}", "can't be a folder")] {
            let mut c = Accounts::load();
            let r = apply(&mut c, &Env::of(&[("FILEFLOP_MOUNT_1_NAME", "Home folders"), ("FILEFLOP_MOUNT_1_FOLDER", &nas), (HOME_TEMPLATE, value)]));
            assert!(joined(&r).contains(HOME_TEMPLATE) && joined(&r).contains(says) && !c.env.view().locked(HOME_TEMPLATE), "{value}: {}", joined(&r));
        }
        store::TEST_ROOT.with(|r| *r.borrow_mut() = None);
    }

    #[test]
    fn members_storage_inside_the_network_only_when_the_environment_says_so() {
        assert!(!members_storage_private(&Env::of(&[])));
        assert!(members_storage_private(&Env::of(&[(MEMBERS_STORAGE_PRIVATE, "1")])));
        assert!(!members_storage_private(&Env::of(&[(MEMBERS_STORAGE_PRIVATE, "0")])));
        assert!(!members_storage_private(&Env::of(&[(MEMBERS_STORAGE_PRIVATE, "maybe")])), "not understood: not allowed");
    }

    #[test]
    fn asking_for_access_is_locked_and_stays_when_the_line_goes() {
        let (_d, mut a) = start("env-approval");
        assert!(!a.approval, "off unless switched on");
        let r = apply(&mut a, &Env::of(&[(SIGN_IN_APPROVAL, "true")]));
        assert!(a.approval && joined(&r).contains("others may ask for access"), "{}", joined(&r));
        assert!(a.env.view().locked(SIGN_IN_APPROVAL));
        assert!(not_set_by_it(&a, SIGN_IN_APPROVAL).unwrap_err().contains(SIGN_IN_APPROVAL));
        // Written down as the environment said it: the line taken out, it stays on and can be changed.
        a.save().unwrap();
        let mut b = Accounts::load();
        assert!(b.approval);
        apply(&mut b, &Env::of(&[]));
        assert!(b.approval && not_set_by_it(&b, SIGN_IN_APPROVAL).is_ok());
        let mut c = Accounts::load();
        let r = apply(&mut c, &Env::of(&[(SIGN_IN_APPROVAL, "maybe")]));
        assert!(c.approval && joined(&r).contains("FILEFLOP_SIGN_IN_APPROVAL is 1 or 0") && !c.env.view().locked(SIGN_IN_APPROVAL), "{}", joined(&r));
        store::TEST_ROOT.with(|r| *r.borrow_mut() = None);
    }

    #[test]
    fn members_add_storage_is_one_locked_switch() {
        let (_d, mut a) = start("env-add-storage");
        assert!(!a.members_add_storage, "off unless switched on");
        let r = apply(&mut a, &Env::of(&[(MEMBERS_ADD_STORAGE, "1")]));
        assert!(a.members_add_storage && joined(&r).contains("members add external storage"), "{}", joined(&r));
        assert!(a.env.view().locked(MEMBERS_ADD_STORAGE) && !a.env.view().locked(MY_FILES_FOR_MEMBERS));
        assert!(not_set_by_it(&a, MEMBERS_ADD_STORAGE).unwrap_err().contains(MEMBERS_ADD_STORAGE));
        // Written down: the file's own value (off).
        a.save().unwrap();
        assert!(!Accounts::load().members_add_storage);
        // Switched on in the file, the environment can still say no.
        let mut b = Accounts::load();
        b.members_add_storage = true;
        b.save().unwrap();
        let mut b = Accounts::load();
        let r = apply(&mut b, &Env::of(&[(MEMBERS_ADD_STORAGE, "0")]));
        assert!(!b.members_add_storage && joined(&r).contains("only admins add external storage"), "{}", joined(&r));
        b.save().unwrap();
        assert!(Accounts::load().members_add_storage, "the file keeps its own");
        // A wrong value: said by its name, and the switch stays as it was.
        let mut c = Accounts::load();
        let r = apply(&mut c, &Env::of(&[(MEMBERS_ADD_STORAGE, "maybe")]));
        assert!(c.members_add_storage && joined(&r).contains("FILEFLOP_MEMBERS_ADD_STORAGE is 1 or 0") && !c.env.view().locked(MEMBERS_ADD_STORAGE), "{}", joined(&r));
        assert!(not_set_by_it(&c, MEMBERS_ADD_STORAGE).is_ok());
        store::TEST_ROOT.with(|r| *r.borrow_mut() = None);
    }

    #[test]
    fn accounts_kept_before_there_were_languages_still_load() {
        let old = r#"{"users":[{"id":"u1","name":"alice","display":"","role":"Member","password":null,"home":"/data/homes/u1"}],"sections":[],"mounts":[]}"#;
        let a: Accounts = serde_json::from_str(old).unwrap();
        assert_eq!(a.users.len(), 1);
        let (available, default) = a.languages_now();
        assert_eq!(available, ["en", "nl", "de", "fr", "es"]);
        assert_eq!(default, "en");
    }

    #[test]
    fn the_languages_are_locked_while_the_environment_sets_them_and_the_file_keeps_its_own() {
        let (_d, mut a) = start("env-languages");
        let all: Vec<String> = fileflop_shared::words::LANGS.iter().map(|(c, _)| c.to_string()).collect();
        assert_eq!(a.languages_now(), (all.clone(), "en".to_string()), "accounts of before: all five, English");
        // Set in the file by the control panel.
        a.languages = vec!["en".into(), "fr".into()];
        a.language = "fr".into();
        a.save().unwrap();
        let mut a = Accounts::load();
        let r = apply(&mut a, &Env::of(&[(LANGUAGES, "NL, de ,en"), (LANGUAGE, "nl")]));
        assert!(joined(&r).contains("the languages") && joined(&r).contains("the default language"), "{}", joined(&r));
        assert_eq!(a.languages_now(), (vec!["en".to_string(), "nl".to_string(), "de".to_string()], "nl".to_string()));
        assert!(a.env.view().locked(LANGUAGES) && a.env.view().locked(LANGUAGE));
        assert!(not_set_by_it(&a, LANGUAGE).unwrap_err().contains(LANGUAGE));
        // Written down: the file's own.
        a.save().unwrap();
        let b = Accounts::load();
        assert_eq!((b.languages.clone(), b.language.clone()), (vec!["en".to_string(), "fr".to_string()], "fr".to_string()));
        // A default that isn't among the languages: said, and the first that is used.
        let mut c = Accounts::load();
        let r = apply(&mut c, &Env::of(&[(LANGUAGES, "de,es"), (LANGUAGE, "nl")]));
        assert!(joined(&r).contains("FILEFLOP_LANGUAGE is nl, which isn't one of"), "{}", joined(&r));
        assert_eq!(c.languages_now(), (vec!["de".to_string(), "es".to_string()], "de".to_string()));
        // A wrong value: said by its name, and that setting stays as the file has it.
        let mut d = Accounts::load();
        let r = apply(&mut d, &Env::of(&[(LANGUAGES, "en,klingon"), (LANGUAGE, "xx")]));
        assert!(joined(&r).contains("FILEFLOP_LANGUAGES names \"klingon\"") && joined(&r).contains("FILEFLOP_LANGUAGE is \"xx\""), "{}", joined(&r));
        assert_eq!(d.languages_now(), (vec!["en".to_string(), "fr".to_string()], "fr".to_string()));
        assert!(!d.env.view().locked(LANGUAGES) && !d.env.view().locked(LANGUAGE));
        store::TEST_ROOT.with(|r| *r.borrow_mut() = None);
    }

    #[test]
    fn a_wrong_value_leaves_its_part_as_it_was_and_names_the_variable() {
        let (_d, mut a) = start("env-wrong");
        a.mail.from_name = "Team files".into();
        let env = Env::of(&[(MAIL_HOST, "mail.example.com"), (MAIL_PORT, "lots"), (MAIL_FROM_ADDRESS, "fileflop@example.com"), (LDAP_ADDRESS, "ldap://ldap.example.com"), (LDAP_STARTTLS, "0"), (LDAP_BASE, "dc=example"), (LDAP_BIND_PASSWORD, SECRET), (OIDC_CLIENT_ID, "fileflop"), ("FILEFLOP_OIDC_CLIENT_SECRET_FILE", "/nowhere/at/all"), ("FILEFLOP_MAIL_HOSTNAME", "x")]);
        let r = apply(&mut a, &env);
        let text = joined(&r);
        assert!(text.contains("FILEFLOP_MAIL_PORT is a port number") && text.contains("E-mail from the environment isn't used"), "{text}");
        assert!(!a.mail.enabled && a.mail.host.is_empty() && a.mail.from_name == "Team files", "mail as it was");
        // The panel's check (no TLS only to this computer), said with the variables, not the values.
        assert!(text.contains("Without TLS") && text.contains("FILEFLOP_LDAP_ADDRESS") && !a.ldap.enabled, "{text}");
        assert!(text.contains("FILEFLOP_OIDC_CLIENT_SECRET_FILE: that file can't be read.") && !a.provider.enabled);
        assert!(text.contains("FILEFLOP_MAIL_HOSTNAME isn't a setting Fileflop knows"));
        for value in [SECRET, "lots", "ldap.example.com", "/nowhere/at/all"] {
            assert!(!text.contains(value), "{value} isn't said");
        }
        assert!(a.env.set.is_empty() && !text.contains("From the environment"));
        // Both a secret and its file: neither is used.
        let r = apply(&mut a, &Env::of(&[(MAIL_PASSWORD, SECRET), ("FILEFLOP_MAIL_PASSWORD_FILE", "/x")]));
        assert!(joined(&r).contains("FILEFLOP_MAIL_PASSWORD and FILEFLOP_MAIL_PASSWORD_FILE are both set"));
        store::TEST_ROOT.with(|r| *r.borrow_mut() = None);
    }

    #[test]
    fn the_join_with_the_provider_is_read_locked_and_checked() {
        let (_d, mut a) = start("env-join");
        let dir = [(LDAP_ADDRESS, "ldaps://ldap.example.com"), (LDAP_BASE, "ou=people,dc=example,dc=com")];
        let mut env: Vec<(&str, &str)> = dir.to_vec();
        env.extend([(LDAP_JOIN_PROVIDER, "on"), (LDAP_JOIN_CLAIM, "upn"), (LDAP_JOIN_ATTRIBUTE, "userPrincipalName")]);
        let r = apply(&mut a, &Env::of(&env));
        assert!(a.ldap.enabled && a.ldap.join_provider && a.ldap.join_claim == "upn" && a.ldap.join_attribute == "userPrincipalName", "{}", joined(&r));
        let v = a.env.view();
        assert!(v.locked(LDAP_JOIN_PROVIDER) && v.locked(LDAP_JOIN_CLAIM) && v.locked(LDAP_JOIN_ATTRIBUTE));
        // Locked: the page can't change them, and the file keeps its own.
        let mut next = Parts::of(&a);
        next.ldap.join_provider = false;
        assert!(guard(&a, LDAP, &mut next, false).unwrap_err().contains("FILEFLOP_LDAP_JOIN_PROVIDER"));
        let mut next = Parts::of(&a);
        next.ldap.join_attribute = "uid".into();
        assert!(guard(&a, LDAP, &mut next, false).unwrap_err().contains("FILEFLOP_LDAP_JOIN_ATTRIBUTE"));
        a.save().unwrap();
        let back = Accounts::load();
        assert!(!back.ldap.join_provider && back.ldap.join_attribute == "uid", "not written to the file");
        // Only the flag: the usual claim and attribute.
        let (_d2, mut b) = start("env-join-plain");
        let mut env: Vec<(&str, &str)> = dir.to_vec();
        env.push((LDAP_JOIN_PROVIDER, "1"));
        apply(&mut b, &Env::of(&env));
        assert!(b.ldap.join_provider && b.ldap.join_claim == "preferred_username" && b.ldap.join_attribute == "uid");
        // A wrong value is named by its variable, never said, and the directory's part stays as it was.
        for (name, value, words) in [(LDAP_JOIN_PROVIDER, "sometimes", "FILEFLOP_LDAP_JOIN_PROVIDER is 1 or 0"), (LDAP_JOIN_ATTRIBUTE, "uid)(cn=zzq", "FILEFLOP_LDAP_JOIN_ATTRIBUTE"), (LDAP_JOIN_CLAIM, "preferred zzq", "FILEFLOP_LDAP_JOIN_CLAIM")] {
            let (_d3, mut c) = start("env-join-wrong");
            let mut env: Vec<(&str, &str)> = dir.to_vec();
            env.extend([(LDAP_JOIN_PROVIDER, "1"), (name, value)]);
            let r = apply(&mut c, &Env::of(&env));
            let text = joined(&r);
            assert!(text.contains(words) && text.contains("Sign-in through a directory from the environment isn't used"), "{text}");
            assert!(!text.contains("zzq") && !text.contains("sometimes"), "{text}");
            assert!(!c.ldap.enabled && !c.ldap.join_provider);
        }
        store::TEST_ROOT.with(|r| *r.borrow_mut() = None);
    }

    #[test]
    fn a_secret_file_that_cant_be_read_stops_the_start() {
        let d = scratch("env-files");
        let good = d.join("good");
        std::fs::write(&good, format!("{SECRET}\r\n")).unwrap();
        std::fs::write(d.join("empty"), "\n").unwrap();
        let good = good.to_string_lossy().to_string();
        assert!(files_readable(&Env::of(&[("FILEFLOP_LDAP_BIND_PASSWORD_FILE", &good), ("FILEFLOP_LDAP_BASE", "/not/a/file")])).is_ok());
        assert_eq!(Env::of(&[("FILEFLOP_ADMIN_PASSWORD_FILE", &good)]).value("FILEFLOP_ADMIN_PASSWORD").unwrap().as_deref(), Some(SECRET), "the line end is dropped");
        let missing = files_readable(&Env::of(&[("FILEFLOP_MOUNT_2_FTP_PASSWORD_FILE", "/nowhere/secret")])).unwrap_err();
        assert!(missing.contains("FILEFLOP_MOUNT_2_FTP_PASSWORD_FILE") && missing.contains("doesn't start") && !missing.contains("/nowhere"), "{missing}");
        let empty = d.join("empty").to_string_lossy().to_string();
        assert!(files_readable(&Env::of(&[("FILEFLOP_MAIL_PASSWORD_FILE", &empty)])).unwrap_err().contains("empty file"));
    }

    #[test]
    fn a_change_to_what_the_environment_sets_is_refused_and_others_allowed() {
        let (_d, mut a) = start("env-guard");
        apply(&mut a, &Env::of(&[(MAIL_HOST, "mail.example.com"), (MAIL_USER, "fileflop"), (MAIL_PASSWORD, SECRET), (MAIL_FROM_ADDRESS, "fileflop@example.com")]));
        assert_eq!(a.env.held, vec![MAIL_PORT.to_string()], "the port stays while the password comes from the environment");
        let change = |a: &Accounts, f: &dyn Fn(&mut Parts), typed: bool| {
            let mut next = Parts::of(a);
            f(&mut next);
            guard(a, MAIL, &mut next, typed).map(|()| next)
        };
        let e = change(&a, &|p| p.mail.host = "other.example.com".into(), false).unwrap_err();
        assert!(e.contains("FILEFLOP_MAIL_HOST") && e.contains("set by the environment"), "{e}");
        assert!(change(&a, &|p| p.mail.port = 2525, false).unwrap_err().contains("password beside it"));
        assert!(change(&a, &|_| {}, true).unwrap_err().contains("FILEFLOP_MAIL_PASSWORD"), "a typed password");
        let next = change(&a, &|p| p.mail.from_name = "Team files".into(), false).expect("not set by the environment");
        assert_eq!((next.mail.from_name.as_str(), next.mail.password.as_str()), ("Team files", SECRET));
        // Nothing set: everything can change.
        let mut b = Accounts::default();
        let mut next = Parts::of(&b);
        next.mail.host = "x.example.com".into();
        assert!(guard(&b, MAIL, &mut next, true).is_ok());
        b.mail = next.mail;
        assert_eq!(b.mail.host, "x.example.com");
        store::TEST_ROOT.with(|r| *r.borrow_mut() = None);
    }

    #[test]
    fn a_section_without_a_folder_gets_one_in_the_storage_and_keeps_it() {
        let (_d, mut a) = start("env-own-folder");
        let env = Env::of(&[("FILEFLOP_SECTION_1_NAME", "Team"), ("FILEFLOP_SECTION_1_WRITABLE", "1")]);
        apply(&mut a, &env);
        let its = store::sections_dir().join("Team").canonicalize().unwrap();
        assert_eq!(a.sections.iter().find(|s| s.name == "Team").map(|s| s.folder.clone()), Some(its.clone()));
        std::fs::write(its.join("kept.txt"), "x").unwrap();
        // From the control panel the same, by the name; a name that is a way out of the storage is refused.
        let made = crate::api::folder_of_its_own(&a, "Handbook").unwrap();
        assert_eq!(made, store::sections_dir().join("Handbook").canonicalize().unwrap());
        assert!(crate::api::folder_of_its_own(&a, "..").is_err() && crate::api::folder_of_its_own(&a, "a/b").is_err());
        // The folder of a section there is isn't given to a second one.
        assert!(crate::api::folder_of_its_own(&a, "Team").is_err());
        // Started again: the same folder, with what was in it.
        let mut again = Accounts::default();
        apply(&mut again, &env);
        assert_eq!(again.sections.iter().find(|s| s.name == "Team").map(|s| s.folder.clone()), Some(its.clone()));
        assert!(its.join("kept.txt").exists());
        store::TEST_ROOT.with(|r| *r.borrow_mut() = None);
    }

    #[test]
    fn sections_and_mounts_keep_their_ids_and_stay_out_of_the_file() {
        let (d, mut a) = start("env-places");
        for f in ["handbook", "archive", "panel"] {
            std::fs::create_dir_all(d.join(f)).unwrap();
        }
        a.add_group("Design").unwrap();
        let folder = |f: &str| d.join(f).to_string_lossy().to_string();
        let (handbook, archive) = (folder("handbook"), folder("archive"));
        let env = Env::of(&[
            ("FILEFLOP_SECTION_1_NAME", "Handbook"),
            ("FILEFLOP_SECTION_1_FOLDER", &handbook),
            ("FILEFLOP_SECTION_1_GROUPS", "design"),
            ("FILEFLOP_SECTION_1_WRITABLE", "1"),
            ("FILEFLOP_MOUNT_3_NAME", "Archive"),
            ("FILEFLOP_MOUNT_3_FOLDER", &archive),
            ("FILEFLOP_MOUNT_4_NAME", "Old server"),
            ("FILEFLOP_MOUNT_4_KIND", "ftp"),
            ("FILEFLOP_MOUNT_4_FTP_HOST", "files.example.com"),
            ("FILEFLOP_MOUNT_4_FTP_PASSWORD", SECRET),
        ]);
        a.sections.push(Section { id: "s1".into(), name: "Panel".into(), folder: d.join("panel"), encrypt: false, sealed: false, writable: false, everyone: true, groups: Vec::new(), quota_mb: 0 });
        let r = apply(&mut a, &env);
        assert!(r.save, "a new list of places is written");
        let s = a.sections.iter().find(|s| s.name == "Handbook").expect("made");
        assert!(!s.everyone && s.groups.len() == 1 && s.groups[0].writable, "for its group only: {s:?}");
        let ids: Vec<String> = a.env.places.iter().map(|p| p.id.clone()).collect();
        assert_eq!(ids, vec![id_from_name("s", "handbook"), id_from_name("m", "Archive"), id_from_name("m", "old server")]);
        assert!(a.mounts.iter().all(|m| m.everyone && m.owner.is_empty()));
        assert!(joined(&r).contains("1 shared section, mounts"));
        assert!(not_a_place_of_it(&a, &ids[0]).unwrap_err().contains("FILEFLOP_SECTION_1_"));
        assert!(not_a_place_of_it(&a, "s1").is_ok());
        assert!(name_free(&a, " handbook ").is_err() && name_free(&a, "Other").is_ok());
        a.save().unwrap();
        let text = std::fs::read_to_string(store::accounts_path().unwrap()).unwrap();
        assert!(!text.contains(SECRET), "no FTP password");
        let back = Accounts::load();
        assert_eq!(back.sections.len(), 1, "only the panel's section is written");
        assert_eq!(back.env_places.len(), 3, "the ids and names of the environment's are remembered");
        // A second start: the same ids, and nothing new to write.
        let mut again = Accounts::load();
        let r = apply(&mut again, &env);
        assert!(!r.save);
        assert_eq!(again.env.places.iter().map(|p| p.id.clone()).collect::<Vec<_>>(), ids);
        // A third, with one mount gone: said, and its folder untouched.
        let fewer = Env::of(&[("FILEFLOP_SECTION_1_NAME", "Handbook"), ("FILEFLOP_SECTION_1_FOLDER", &handbook), ("FILEFLOP_SECTION_1_GROUPS", "Design"), ("FILEFLOP_MOUNT_4_NAME", "Old server"), ("FILEFLOP_MOUNT_4_KIND", "ftp"), ("FILEFLOP_MOUNT_4_FTP_HOST", "files.example.com")]);
        let mut third = Accounts::load();
        let r = apply(&mut third, &fewer);
        assert!(r.save && joined(&r).contains("The mount \"Archive\" was set by the environment and no longer is"), "{}", joined(&r));
        assert!(d.join("archive").is_dir() && third.mounts.iter().all(|m| m.name != "Archive"));
        store::TEST_ROOT.with(|r| *r.borrow_mut() = None);
    }

    #[test]
    fn s3_buckets_and_smb_shares_come_from_the_environment() {
        let (d, mut a) = start("env-s3-smb");
        let key_file = d.join("s3-secret");
        std::fs::write(&key_file, format!("{SECRET}\n")).unwrap();
        let env = Env::of(&[
            ("FILEFLOP_MOUNT_1_NAME", "Bucket"),
            ("FILEFLOP_MOUNT_1_KIND", "S3"),
            ("FILEFLOP_MOUNT_1_S3_ENDPOINT", "https://s3.example.com/"),
            ("FILEFLOP_MOUNT_1_S3_BUCKET", "team-files"),
            ("FILEFLOP_MOUNT_1_S3_PREFIX", "office"),
            ("FILEFLOP_MOUNT_1_S3_ACCESS_KEY", "AKIAEXAMPLE"),
            ("FILEFLOP_MOUNT_1_S3_SECRET_KEY_FILE", key_file.to_str().unwrap()),
            ("FILEFLOP_MOUNT_1_WRITABLE", "1"),
            ("FILEFLOP_MOUNT_2_NAME", "Windows share"),
            ("FILEFLOP_MOUNT_2_KIND", "smb"),
            ("FILEFLOP_MOUNT_2_SMB_SERVER", "files.example.com"),
            ("FILEFLOP_MOUNT_2_SMB_SHARE", "team"),
            ("FILEFLOP_MOUNT_2_SMB_DOMAIN", "EXAMPLE"),
            ("FILEFLOP_MOUNT_2_SMB_USER", "alice"),
            ("FILEFLOP_MOUNT_2_SMB_PASSWORD", SECRET),
            ("FILEFLOP_MOUNT_3_NAME", "AWS"),
            ("FILEFLOP_MOUNT_3_KIND", "s3"),
            ("FILEFLOP_MOUNT_3_S3_BUCKET", "made-up"),
            ("FILEFLOP_MOUNT_3_S3_ACCESS_KEY", "AKIAEXAMPLE"),
            ("FILEFLOP_MOUNT_3_S3_SECRET_KEY", SECRET),
            ("FILEFLOP_MOUNT_4_NAME", "No bucket"),
            ("FILEFLOP_MOUNT_4_KIND", "s3"),
            ("FILEFLOP_MOUNT_4_S3_SECRET_KEY", SECRET),
        ]);
        let r = apply(&mut a, &env);
        let m = |name: &str| a.mounts.iter().find(|m| m.name == name).cloned();
        let bucket = m("Bucket").expect("made");
        assert_eq!(bucket.kind, MountKind::S3);
        assert!(bucket.writable && bucket.s3.secret_key == SECRET && bucket.s3.prefix == "office/" && bucket.s3.endpoint == "https://s3.example.com", "{:?}", bucket.s3);
        assert!(bucket.s3.path_style, "on by default for a store that isn't AWS");
        assert!(!m("AWS").unwrap().s3.path_style, "off for AWS");
        let share = m("Windows share").expect("made");
        assert!(share.kind == MountKind::Smb && share.smb.password == SECRET && share.smb.domain == "EXAMPLE" && share.smb.port == crate::smb::DEFAULT_PORT);
        assert!(!bucket.encrypt && !bucket.sealed && !share.sealed, "nothing is encrypted unless it is said");
        // `_ENCRYPT`: 1 encrypts and opens, read only opens, anything else (and a folder) makes no mount.
        let with = |value: &str, kind: &str| {
            let a = &mut Accounts::default();
            let folder = d.join("enc").to_string_lossy().to_string();
            let r = apply(a, &Env::of(&[("FILEFLOP_MOUNT_1_NAME", "Enc"), ("FILEFLOP_MOUNT_1_KIND", kind), ("FILEFLOP_MOUNT_1_FOLDER", &folder), ("FILEFLOP_MOUNT_1_FTP_HOST", "files.example.com"), ("FILEFLOP_MOUNT_1_ENCRYPT", value), ("FILEFLOP_SECTION_1_NAME", "EncSection"), ("FILEFLOP_SECTION_1_ENCRYPT", value)]));
            // (A section takes the same word.)
            assert_eq!(a.sections.iter().find(|s| s.name == "EncSection").map(|s| (s.encrypt, s.sealed)), a.mounts.iter().find(|m| m.name == "Enc").map(|m| (m.encrypt, m.sealed)), "{value} {kind}");
            (a.mounts.iter().find(|m| m.name == "Enc").map(|m| (m.encrypt, m.sealed)), joined(&r))
        };
        assert_eq!(with("1", "ftp").0, Some((true, true)));
        assert_eq!(with("read", "ftp").0, Some((false, true)));
        assert_eq!(with("0", "ftp").0, Some((false, false)));
        let (made, said) = with("maybe", "ftp");
        assert!(made.is_none() && said.contains("FILEFLOP_MOUNT_1_ENCRYPT is 1, 0 or read"), "{said}");
        std::fs::create_dir_all(d.join("enc")).unwrap();
        assert_eq!(with("1", "folder").0, Some((true, true)), "a folder of the server too");
        // Fileflop's own storage: one word for all of it. Once on, what was encrypted stays opened.
        let own = |a: &mut Accounts, value: &[(&str, &str)]| encrypt_own(a, &Env::of(value)).map(|save| (a.encrypt_own, a.sealed_own, save));
        let a2 = &mut Accounts::default();
        assert_eq!(own(a2, &[]), Ok((false, false, false)));
        assert_eq!(own(a2, &[("FILEFLOP_ENCRYPT_FILES", "1")]), Ok((true, true, true)));
        assert!(!for_disk(a2).encrypt_own && for_disk(a2).sealed_own);
        assert_eq!(own(a2, &[]), Ok((false, true, false)), "taken away: nothing new is encrypted, the rest is still opened");
        assert_eq!(own(&mut Accounts::default(), &[("FILEFLOP_ENCRYPT_FILES", "read")]), Ok((false, true, true)));
        assert!(own(a2, &[("FILEFLOP_ENCRYPT_FILES", "yes please")]).unwrap_err().contains("is 1, 0 or read"));
        assert!(m("No bucket").is_none() && joined(&r).contains("FILEFLOP_MOUNT_4_"), "{}", joined(&r));
        assert!(!joined(&r).contains(SECRET));
        // Seen like FTP servers: never one of a person's folders.
        let alice = a.users[0].clone();
        assert!(a.roots_for(&alice).iter().all(|r| r.id != bucket.id && r.id != share.id));
        assert_eq!(a.remote_mounts_for(&alice).len(), 3);
        a.save().unwrap();
        let text = std::fs::read_to_string(store::accounts_path().unwrap()).unwrap();
        assert!(!text.contains(SECRET), "no key or password of the environment is written");
        store::TEST_ROOT.with(|r| *r.borrow_mut() = None);
    }

    #[test]
    fn mounts_for_groups_come_from_the_environment() {
        let (d, mut a) = start("env-mount-groups");
        for f in ["drawings", "archive", "other"] {
            std::fs::create_dir_all(d.join(f)).unwrap();
        }
        let design = a.add_group("Design").unwrap();
        let staff = a.add_group("Staff").unwrap();
        let folder = |f: &str| d.join(f).to_string_lossy().to_string();
        let (drawings, archive, other) = (folder("drawings"), folder("archive"), folder("other"));
        let env = Env::of(&[
            ("FILEFLOP_MOUNT_1_NAME", "Drawings"),
            ("FILEFLOP_MOUNT_1_FOLDER", &drawings),
            ("FILEFLOP_MOUNT_1_GROUPS", " design, STAFF ,"),
            ("FILEFLOP_MOUNT_1_WRITABLE", "1"),
            ("FILEFLOP_MOUNT_2_NAME", "Archive"),
            ("FILEFLOP_MOUNT_2_FOLDER", &archive),
            ("FILEFLOP_MOUNT_3_NAME", "Plotter"),
            ("FILEFLOP_MOUNT_3_KIND", "ftp"),
            ("FILEFLOP_MOUNT_3_FTP_HOST", "files.example.com"),
            ("FILEFLOP_MOUNT_3_GROUPS", "Design"),
            ("FILEFLOP_MOUNT_4_NAME", "Elsewhere"),
            ("FILEFLOP_MOUNT_4_FOLDER", &other),
            ("FILEFLOP_MOUNT_4_GROUPS", "Design, Nobody-zq"),
            ("FILEFLOP_MOUNT_5_NAME", "Both"),
            ("FILEFLOP_MOUNT_5_KIND", "ftp"),
            ("FILEFLOP_MOUNT_5_FTP_HOST", "files.example.com"),
            ("FILEFLOP_MOUNT_5_GROUPS", "Staff"),
            ("FILEFLOP_MOUNT_5_EVERYONE", "1"),
        ]);
        let r = apply(&mut a, &env);
        let text = joined(&r);
        let m = |name: &str| a.mounts.iter().find(|m| m.name == name).cloned();
        let drawings = m("Drawings").expect("made");
        assert!(!drawings.everyone && drawings.owner.is_empty() && drawings.for_groups(), "{drawings:?}");
        assert_eq!(drawings.groups.iter().map(|g| (g.id.clone(), g.writable)).collect::<Vec<_>>(), vec![(design.id.clone(), true), (staff.id.clone(), true)], "both groups, to change");
        let plotter = m("Plotter").unwrap();
        assert!(plotter.for_groups() && plotter.groups.len() == 1 && !plotter.groups[0].writable, "look only without _WRITABLE");
        assert!(m("Archive").unwrap().everyone, "without _GROUPS: for everyone, as before");
        assert!(m("Both").unwrap().everyone, "_EVERYONE=1 wins");
        // A group Fileflop doesn't have: said, by the variable, and that mount left out.
        assert!(m("Elsewhere").is_none());
        assert!(text.contains("FILEFLOP_MOUNT_4_GROUPS names a group Fileflop doesn't have") && text.contains("FILEFLOP_MOUNT_4_…: this mount isn't made."), "{text}");
        assert!(!text.contains("zq"), "the value isn't said");
        // Locked on the page.
        assert!(not_a_place_of_it(&a, &drawings.id).unwrap_err().contains("FILEFLOP_MOUNT_1_"));
        // Who sees them: a member of Design looks at the FTP mount and changes the folder; someone else
        // sees neither, an admin both.
        let homes = store::homes_dir();
        let riley = a.add_user("riley", "", Some("a long password"), Role::Member, None, &homes).unwrap();
        let casey = a.add_user("casey", "", Some("a long password"), Role::Member, None, &homes).unwrap();
        a.set_members(&design.id, &[riley.id.clone()]).unwrap();
        let admin = a.users[0].clone();
        let sees = |a: &Accounts, u: &crate::accounts::User| (a.roots_for(u).iter().find(|r| r.id == drawings.id).map(|r| r.writable), a.remote_mounts_for(u).iter().find(|f| f.id == plotter.id).map(|f| f.writable));
        assert_eq!(sees(&a, &riley), (Some(true), Some(false)));
        assert_eq!(sees(&a, &casey), (None, None));
        assert_eq!(sees(&a, &admin), (Some(true), Some(true)));
        // Not written to the file; made again the same at the next start.
        a.save().unwrap();
        assert!(Accounts::load().mounts.is_empty(), "only their ids and names are remembered");
        let mut again = Accounts::load();
        apply(&mut again, &env);
        assert_eq!(again.mounts.iter().find(|m| m.name == "Drawings").map(|m| m.groups.len()), Some(2));
        store::TEST_ROOT.with(|r| *r.borrow_mut() = None);
    }

    #[test]
    fn groups_stay_when_their_variable_goes_and_the_page_can_change_them() {
        let (_d, mut a) = start("env-groups-handed-over");
        let plain = [(OIDC_ISSUER, "https://login.example.com"), (OIDC_CLIENT_ID, "fileflop"), (LDAP_ADDRESS, "ldaps://ldap.example.com"), (LDAP_BASE, "dc=example,dc=com")];
        let mut with = plain.to_vec();
        with.extend([(OIDC_GROUPS, "staff"), (LDAP_MEMBER_GROUP, "staff,design")]);
        let r = apply(&mut a, &Env::of(&with));
        assert!(r.save, "written at that very start: the next one may come without the variables");
        a.save().unwrap();
        let mut b = Accounts::load();
        apply(&mut b, &Env::of(&plain));
        assert!(b.provider.enabled && b.provider.limited() && b.ldap.enabled && b.ldap.limited(), "never open to everyone by taking a line out");
        assert_eq!((b.provider.groups.as_str(), b.ldap.member_group.as_str()), ("staff", "staff,design"));
        let mut next = Parts::of(&b);
        next.provider.groups = "other".into();
        next.ldap.member_group = "other".into();
        assert!(guard(&b, SIGN_IN_GROUPS, &mut next, false).is_ok());
        // Still set and the same: nothing to write.
        a = Accounts::load();
        assert!(!apply(&mut a, &Env::of(&with)).save);
        store::TEST_ROOT.with(|r| *r.borrow_mut() = None);
    }

    #[test]
    fn the_username_claims_switch_nothing_on_and_are_checked() {
        let (_d, mut a) = start("env-username-claims");
        let r = apply(&mut a, &Env::of(&[(OIDC_USERNAME_CLAIM, "name"), (LDAP_USERNAME_CLAIM, "userPrincipalName")]));
        assert!(!a.provider.enabled && !a.ldap.enabled && !r.save, "{}", joined(&r));
        assert!(r.lines.is_empty(), "{}", joined(&r));
        assert_eq!((a.provider.username_claim_used(), a.ldap.username_attribute_used().as_deref()), ("name", Some("userPrincipalName")));
        a.save().unwrap();
        assert_eq!(Accounts::load().provider.username_claim_used(), "preferred_username", "never written");
        let (_d2, mut b) = start("env-username-claims-wrong");
        let r = apply(&mut b, &Env::of(&[(OIDC_USERNAME_CLAIM, "two zq"), (LDAP_USERNAME_CLAIM, "uid)(zq=*")]));
        assert!(joined(&r).contains(OIDC_USERNAME_CLAIM) && joined(&r).contains(LDAP_USERNAME_CLAIM) && !joined(&r).contains("zq"));
        assert_eq!((b.provider.username_claim_used(), b.ldap.username_attribute_used().as_deref()), ("preferred_username", Some("uid")));
        store::TEST_ROOT.with(|r| *r.borrow_mut() = None);
    }

    #[test]
    fn the_providers_groups_come_from_the_environment() {
        let (_d, mut a) = start("env-oidc-groups");
        let env = Env::of(&[(OIDC_ISSUER, "https://login.example.com"), (OIDC_CLIENT_ID, "fileflop"), (OIDC_GROUPS, " staff ,Design,, STAFF"), (OIDC_GROUPS_SCOPE, "0")]);
        let r = apply(&mut a, &env);
        assert!(a.provider.enabled && a.provider.groups == "staff, Design" && !a.provider.groups_scope, "{}", joined(&r));
        let v = a.env.view();
        assert!(v.locked(OIDC_GROUPS) && v.locked(OIDC_GROUPS_SCOPE));
        let mut next = Parts::of(&a);
        next.provider.groups = "other".into();
        assert!(guard(&a, OIDC, &mut next, false).unwrap_err().contains("FILEFLOP_OIDC_GROUPS"));
        let mut next = Parts::of(&a);
        next.provider.groups_scope = true;
        assert!(guard(&a, OIDC, &mut next, false).unwrap_err().contains("FILEFLOP_OIDC_GROUPS_SCOPE"));
        a.save().unwrap();
        let back = Accounts::load();
        assert!(back.provider.groups_scope, "the file keeps its own");
        assert_eq!(back.provider.groups, "staff, Design", "the groups stay when the variable goes");
        // Not given: the scope stays on, and nobody is held to groups.
        let (_d2, mut b) = start("env-oidc-plain");
        apply(&mut b, &Env::of(&[(OIDC_ISSUER, "https://login.example.com"), (OIDC_CLIENT_ID, "fileflop")]));
        assert!(b.provider.groups_scope && b.provider.groups.is_empty());
        // A wrong switch is named, never said.
        let (_d3, mut c) = start("env-oidc-wrong");
        let r = apply(&mut c, &Env::of(&[(OIDC_ISSUER, "https://login.example.com"), (OIDC_CLIENT_ID, "fileflop"), (OIDC_GROUPS_SCOPE, "maybe-zq")]));
        assert!(joined(&r).contains("FILEFLOP_OIDC_GROUPS_SCOPE is 1 or 0") && !joined(&r).contains("zq") && !c.provider.enabled);
        store::TEST_ROOT.with(|r| *r.borrow_mut() = None);
    }

    #[test]
    fn a_ca_certificate_that_cant_be_used_keeps_the_providers_sign_in_off() {
        let (_d, mut a) = start("env-oidc-ca");
        let r = apply(&mut a, &Env::of(&[(OIDC_ISSUER, "https://login.example.com"), (OIDC_CLIENT_ID, "fileflop"), (OIDC_CA_CERT, "no-such-ca.pem")]));
        assert!(!a.provider.enabled && joined(&r).contains("The CA certificate file isn't there."), "{}", joined(&r));
        // Only the CA: that alone doesn't switch the sign-in on.
        let (_d, mut b) = start("env-oidc-ca-alone");
        apply(&mut b, &Env::of(&[(OIDC_CA_CERT, "no-such-ca.pem")]));
        assert!(!b.provider.enabled);
    }

    #[test]
    fn the_embedding_servers_ca_certificate_is_read_and_one_that_cant_be_used_keeps_it_off() {
        let (_d, mut a) = start("env-embeddings-ca");
        let base = [(EMBEDDINGS_ENABLED, "1"), (EMBEDDINGS_URL, "https://api.example.com/v1"), (EMBEDDINGS_MODEL, "m")];
        let mut with = base.to_vec();
        with.push((EMBEDDINGS_CA_CERT, "no-such-ca.pem"));
        let r = apply(&mut a, &Env::of(&with));
        assert!(!a.meaning.enabled && joined(&r).contains("The CA certificate file isn't there."), "{}", joined(&r));
        // A CA file that is there: on.
        let (d, mut b) = start("env-embeddings-ca-ok");
        let _ = d;
        std::fs::create_dir_all(store::data_dir()).unwrap();
        std::fs::write(store::data_dir().join("e-ca.pem"), crate::ca::tests::made_up("localhost").0).unwrap();
        let mut with = base.to_vec();
        with.push((EMBEDDINGS_CA_CERT, "e-ca.pem"));
        apply(&mut b, &Env::of(&with));
        assert!(b.meaning.enabled && b.meaning.ca_file == "e-ca.pem");
        store::TEST_ROOT.with(|r| *r.borrow_mut() = None);
    }

    #[test]
    fn a_section_of_the_panel_with_the_same_name_is_set_aside_and_comes_back() {
        let (d, mut a) = start("env-clash");
        for f in ["team-old", "team-new", "taken"] {
            std::fs::create_dir_all(d.join(f)).unwrap();
        }
        a.sections.push(Section { id: "s1".into(), name: "Team".into(), folder: d.join("team-old"), encrypt: false, sealed: false, writable: false, everyone: true, groups: Vec::new(), quota_mb: 0 });
        a.sections.push(Section { id: "s2".into(), name: "Taken".into(), folder: d.join("taken"), encrypt: false, sealed: false, writable: false, everyone: true, groups: Vec::new(), quota_mb: 0 });
        a.save().unwrap();
        let team_new = d.join("team-new").to_string_lossy().to_string();
        let taken = d.join("taken").to_string_lossy().to_string();
        let env = Env::of(&[("FILEFLOP_SECTION_1_NAME", "team"), ("FILEFLOP_SECTION_1_FOLDER", &team_new), ("FILEFLOP_SECTION_2_NAME", "Elsewhere"), ("FILEFLOP_SECTION_2_FOLDER", &taken), ("FILEFLOP_SECTION_3_FOLDER", &team_new)]);
        let mut now = Accounts::load();
        let r = apply(&mut now, &env);
        let text = joined(&r);
        assert!(text.contains("FILEFLOP_SECTION_1_NAME: the section of that name made in the control panel is set aside"), "{text}");
        assert!(text.contains("FILEFLOP_SECTION_2_FOLDER: That folder is already shared or mounted.") && text.contains("FILEFLOP_SECTION_2_…: this shared section isn't made."));
        assert!(text.contains("FILEFLOP_SECTION_3_NAME is missing"));
        let team = now.sections.iter().find(|s| s.name == "team").unwrap();
        assert_eq!(team.id, "s1", "it takes the id of the one it sets aside, so what refers to it still does");
        assert!(team.folder.ends_with("team-new") && now.sections.len() == 2);
        now.save().unwrap();
        let back = Accounts::load();
        assert_eq!(back.sections.iter().map(|s| (s.id.as_str(), s.name.as_str())).collect::<Vec<_>>(), vec![("s1", "Team"), ("s2", "Taken")], "the panel's own, as it was");
        let mut later = Accounts::load();
        let r = apply(&mut later, &Env::default());
        assert!(later.sections[0].folder.ends_with("team-old"), "back when the variable goes");
        assert!(!joined(&r).contains("no longer"), "not said to be gone: {}", joined(&r));
        store::TEST_ROOT.with(|r| *r.borrow_mut() = None);
    }

    #[test]
    fn a_kept_password_isnt_sent_to_another_server_the_environment_names() {
        let (_d, mut a) = start("env-moved");
        a.mail = crate::mail::Settings { host: "mail.example.com".into(), user: "fileflop".into(), password: SECRET.into(), from_address: "fileflop@example.com".into(), ..Default::default() };
        let mut same = a.clone();
        apply(&mut same, &Env::of(&[(MAIL_HOST, "mail.example.com")]));
        assert_eq!(same.mail.password, SECRET, "the same server: kept");
        let r = apply(&mut a, &Env::of(&[(MAIL_HOST, "other.example.com")]));
        assert!(!a.mail.enabled && a.mail.password == SECRET, "not used, so as it was: {}", joined(&r));
        assert!(joined(&r).contains("needs its password"));
        let mut anon = a.clone();
        anon.mail.user.clear();
        apply(&mut anon, &Env::of(&[(MAIL_HOST, "other.example.com")]));
        assert!(anon.mail.enabled && anon.mail.password.is_empty(), "another server: without the kept password");
        anon.save().unwrap();
        assert!(std::fs::read_to_string(store::accounts_path().unwrap()).unwrap().contains(SECRET), "the file keeps its own");
        store::TEST_ROOT.with(|r| *r.borrow_mut() = None);
    }

    #[test]
    fn nobody_gets_in_through_a_provider_before_the_first_admin_is_made() {
        let d = scratch("env-nobody");
        let mut a = Accounts::default();
        a.provider.create_accounts = true;
        let who = crate::oidc::Identity { issuer: "https://login.example.com".into(), subject: "abc".into(), name: "riley".into(), email: String::new(), email_unchecked: false, groups: None, username: None, join_value: None };
        assert!(first_admin_made(&a).unwrap_err().contains("no admin yet"));
        a.add_user("alice", "", Some("a long password"), Role::Admin, None, &d.join("homes")).unwrap();
        assert!(first_admin_made(&a).is_ok());
        assert!(a.user_for_identity(&who, &d.join("homes")).is_ok_and(|u| !u.is_admin()), "then a member");
    }

    #[test]
    fn oidc_needs_an_admin_with_a_password_unless_there_is_nobody_yet() {
        let d = scratch("env-first");
        store::TEST_ROOT.with(|r| *r.borrow_mut() = Some(d.to_path_buf()));
        let env = Env::of(&[(OIDC_ISSUER, "https://login.example.com"), (OIDC_CLIENT_ID, "fileflop")]);
        let mut nobody = Accounts::default();
        apply(&mut nobody, &env);
        assert!(nobody.provider.enabled, "the first account is made with a password");
        let mut a = Accounts::default();
        a.add_user("alice", "", None, Role::Admin, None, &d.join("homes")).unwrap();
        let r = apply(&mut a, &env);
        assert!(!a.provider.enabled && joined(&r).contains("Give an admin a password first"));
        let mut off = Accounts::default();
        off.add_user("alice", "", None, Role::Admin, None, &d.join("homes")).unwrap();
        apply(&mut off, &Env::of(&[(OIDC_ENABLED, "0"), (OIDC_CLIENT_ID, "fileflop")]));
        assert!(!off.provider.enabled && off.env.set.contains(&OIDC_ENABLED.to_string()), "switched off and locked so");
        store::TEST_ROOT.with(|r| *r.borrow_mut() = None);
    }
}
