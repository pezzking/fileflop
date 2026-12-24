//! The control panel's "Export settings": everything set there, as two files an admin downloads.
//!
//! - `fileflop-settings.env`: `FILEFLOP_…=value` lines for every setting that has a variable (env.rs reads
//!   them), to paste into a config.properties or an env file. Groups under comment lines; sections and mounts
//!   numbered. A secret that is set is only a comment naming its `_FILE` variable.
//! - `fileflop-settings.json`: all of it, readable, in a fixed order, with a `version`.
//!
//! Both are made from the export's own structs below, filled field by field: nothing is ever serialized
//! whole (the accounts, a mount's target, the settings), so a field added there later stays out until it is
//! added here. Never in either file: passwords, keys and secrets, hashes, sessions, tokens, a name and
//! password written into an address. Not included either: files, people's own choices, links, shares,
//! pads, the log, keys for programs, storage members added themselves. There is no import.

use crate::accounts::{Accounts, Mount, MountKind, Role, Section, User};
use crate::env::Env;
use crate::http::{problem, respond, App};
use crate::share::header;
use fileflop_shared::api::{MailSecurity, Rights, SectionGroup, SignInFirst};
use fileflop_shared::env::*;
use fileflop_shared::meta::ServerSettings;
use fileflop_shared::model::SortKey;
use serde::Serialize;
use std::collections::BTreeMap;
use tiny_http::{Request, Response};

pub const ENV_FILE: &str = "fileflop-settings.env";
pub const JSON_FILE: &str = "fileflop-settings.json";
/// The JSON file's own version: raised when its shape changes.
const VERSION: u32 = 1;

// ───────────────────────── what only the environment gives ─────────────────────────

/// Variables only the environment gives (there is no field for them in the control panel), in the order
/// written. The image's own (`FILEFLOP_DATA`, `_ADDR`, `_WEB`, `_EDITORS`) are left out: they belong to it.
const ONLY_ENV: &[&str] = &[
    "FILEFLOP_PUBLIC_URL",
    "FILEFLOP_LOG_DAYS",
    "FILEFLOP_TRUST_PROXY",
    "FILEFLOP_FOLDERS",
    crate::env::MEMBERS_STORAGE_PRIVATE,
    LDAP_SYNC_HOURS,
    "FILEFLOP_THEME_LIGHT",
    "FILEFLOP_THEME_DARK",
    "FILEFLOP_SIGN_IN_BACKGROUND",
    crate::sealed::KEY_FILE,
    crate::sealed::OLD_KEY_FILES,
];
const ADMIN_PASSWORD: &str = "FILEFLOP_ADMIN_PASSWORD";

/// What the environment alone says, as the export needs it. Secrets by name only.
#[derive(Default)]
pub struct Outside {
    plain: Vec<(&'static str, String)>,
    secrets: Vec<&'static str>,
}

impl Outside {
    pub fn of(env: &Env) -> Outside {
        let plain = ONLY_ENV.iter().filter_map(|n| env.plain(n).map(|v| (*n, v.to_string()))).collect();
        let secrets = [ADMIN_PASSWORD].into_iter().filter(|n| env.given(n)).collect();
        Outside { plain, secrets }
    }
    fn get(&self, name: &str) -> Option<&str> {
        self.plain.iter().find(|(n, _)| *n == name).map(|(_, v)| v.as_str())
    }
}

// ───────────────────────── the answer ─────────────────────────

/// `GET /api/export/env` and `/api/export/json`: admins only; one line in the activity log, without values.
pub fn answer(req: Request, app: &App, user: &User, route: &str) {
    if !user.is_admin() {
        return respond(req, problem(403, "You may not do that."));
    }
    let outside = Outside::of(&Env::of_process());
    // (One lock at a time.)
    let s = app.settings.lock().unwrap().clone();
    let (body, name, kind) = {
        let a = app.accounts.lock().unwrap();
        if route.ends_with("json") {
            (json_file(&a, &s, &outside), JSON_FILE, "application/json; charset=utf-8")
        } else {
            (env_file(&a, &s, &outside), ENV_FILE, "text/plain; charset=utf-8")
        }
    };
    crate::log::exported(user, name);
    let r = Response::from_data(body.into_bytes())
        .with_header(header("Content-Type", kind))
        .with_header(header("Content-Disposition", &format!("attachment; filename=\"{name}\"")))
        .with_header(header("Cache-Control", "no-store"));
    // (`respond` adds nosniff.)
    respond(req, r)
}

// ───────────────────────── small helpers ─────────────────────────

/// An address without a name and password written into it: `https://user:pass@host/x` gives
/// `https://host/x`, `user:pass@nas:/files` gives `nas:/files`. (In an address, the part before the host
/// ends at the first `/`, `?` or `#`.)
fn no_login(address: &str) -> String {
    let a = address.trim();
    let (scheme, rest) = match a.find("://") {
        Some(i) => a.split_at(i + 3),
        None => ("", a),
    };
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    match rest[..end].rfind('@') {
        Some(at) => format!("{scheme}{}", &rest[at + 1..]),
        None => a.to_string(),
    }
}

/// The days new sharing links work: the environment's, else the control panel's.
/// The browser-tab icon as it is handed out now (the environment's, else the control panel's; plan 050).
pub(crate) fn tab_icon(a: &Accounts, s: &ServerSettings) -> &'static str {
    fileflop_shared::meta::tab_icon_now(a.env.tab_icon.as_deref(), &s.tab_icon, s.picture > 0)
}

/// Addresses for files and folders (plan 052): the environment's, else the control panel's switch.
fn addresses(a: &Accounts, s: &ServerSettings) -> bool {
    a.env.addresses.unwrap_or(s.addresses)
}

fn link_days(a: &Accounts, s: &ServerSettings) -> u64 {
    a.env.link_days.unwrap_or(s.link_days).min(fileflop_shared::meta::MOST_LINK_DAYS)
}

fn flag(on: bool) -> String {
    if on { "1" } else { "0" }.to_string()
}

/// `_ENCRYPT` and `FILEFLOP_ENCRYPT_FILES`: 1, read (nothing new is encrypted, what was is opened), or not said.
fn encrypt_word(encrypt: bool, sealed: bool) -> &'static str {
    if encrypt {
        "on"
    } else if sealed {
        "read"
    } else {
        "off"
    }
}

fn kind_word(k: MountKind) -> &'static str {
    match k {
        MountKind::Folder => "folder",
        MountKind::Nfs => "nfs",
        MountKind::Ftp => "ftp",
        MountKind::S3 => "s3",
        MountKind::Smb => "smb",
    }
}

fn security_word(s: MailSecurity) -> &'static str {
    match s {
        MailSecurity::Tls => "tls",
        MailSecurity::StartTls => "starttls",
        MailSecurity::None => "none",
    }
}

fn group_name(a: &Accounts, id: &str) -> String {
    a.group(id).map(|g| g.name.clone()).unwrap_or_default()
}

/// A section kept in Fileflop's own storage under its own name (`<data>/sections/<name>`): it is given no
/// folder, and gets that one again. One renamed since keeps its old folder, so that is written.
fn in_own_storage(s: &Section) -> bool {
    let top = crate::store::sections_dir();
    let top = top.canonicalize().unwrap_or(top);
    s.folder.parent() == Some(top.as_path()) && s.folder.file_name().is_some_and(|f| f.to_str() == Some(s.name.trim()))
}

/// Mounts an admin or the environment added (a member's own storage is theirs, and left out).
fn admins_mounts(a: &Accounts) -> impl Iterator<Item = &Mount> {
    a.mounts.iter().filter(|m| m.owner.is_empty())
}

/// The number a place gets: the environment's keep theirs, the others follow after the highest.
fn numbered<'a, T>(a: &Accounts, places: impl Iterator<Item = &'a T>, id: impl Fn(&T) -> &str, prefix: &str) -> Vec<(u32, &'a T)>
where
    T: 'a,
{
    let places: Vec<&T> = places.collect();
    let of_env = |p: &T| a.env.place(id(p)).and_then(|x| x.var.strip_prefix(prefix)?.parse::<u32>().ok());
    let mut next = places.iter().filter_map(|p| of_env(p)).max().unwrap_or(0);
    let mut out: Vec<(u32, &T)> = places
        .iter()
        .map(|p| {
            (
                of_env(p).unwrap_or_else(|| {
                    next += 1;
                    next
                }),
                *p,
            )
        })
        .collect();
    out.sort_by_key(|(n, _)| *n);
    out
}

/// The default place of new users' files as `FILEFLOP_HOME_TEMPLATE` says it; None: Fileflop's own storage.
fn home_template(a: &Accounts) -> Option<String> {
    let t = &a.home_template;
    if t.mount.is_empty() {
        return None;
    }
    let name = a.mounts.iter().find(|m| m.id == t.mount).map(|m| m.name.clone()).unwrap_or_else(|| "(a mounted source that is gone)".into());
    Some(format!("{name}/{}", t.pattern))
}

/// The secrets that are set, by the variable they would have.
fn secrets(a: &Accounts, outside: &Outside) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut add = |set: bool, name: String| {
        if set {
            out.push(name);
        }
    };
    add(!a.provider.config.client_secret.is_empty(), OIDC_CLIENT_SECRET.into());
    add(!a.ldap.bind_password.is_empty(), LDAP_BIND_PASSWORD.into());
    add(!a.mail.password.is_empty(), MAIL_PASSWORD.into());
    add(!a.meaning.key.is_empty(), EMBEDDINGS_KEY.into());
    for (n, m) in numbered(a, admins_mounts(a), |m| &m.id, "FILEFLOP_MOUNT_") {
        match m.kind {
            MountKind::Ftp => add(!m.ftp.password.is_empty(), format!("FILEFLOP_MOUNT_{n}_FTP_PASSWORD")),
            MountKind::S3 => add(!m.s3.secret_key.is_empty(), format!("FILEFLOP_MOUNT_{n}_S3_SECRET_KEY")),
            MountKind::Smb => add(!m.smb.password.is_empty(), format!("FILEFLOP_MOUNT_{n}_SMB_PASSWORD")),
            _ => {}
        }
    }
    for s in &outside.secrets {
        out.push(s.to_string());
    }
    out
}

/// What has no variable: only in the JSON file.
const ONLY_IN_JSON: &[&str] = &[
    "This Fileflop's name, its picture and the default theme (Branding)",
    "The switches of Features: sharing links, the Scratchpad, comments, uploading folders, editing in the browser, looking for updates",
    "Searching inside files, on or off",
    "Which programs draw previews",
    "Fields on files",
    "View defaults",
    "Which way in the sign-in screen shows first, and the people named under \"Who may sign in\"",
    "Groups, who is in them, and their rights",
    "Users: their names, roles, rights and last days",
    "Encrypting everyone's own folders",
    "A group of a section or mount that may change files when the others may not, or the other way round",
];

// ───────────────────────── the env file ─────────────────────────

enum Item {
    /// A variable, its value, and whether the environment sets it now.
    Var(String, String, bool),
    /// A secret that is set: its variable, what it is, whether the environment gives it.
    Secret(String, &'static str, bool),
    Note(String),
}

struct Group {
    title: String,
    items: Vec<Item>,
}

impl Group {
    fn new(title: impl Into<String>) -> Group {
        Group { title: title.into(), items: Vec::new() }
    }
    fn var(&mut self, name: impl Into<String>, value: impl Into<String>, from_env: bool) {
        self.items.push(Item::Var(name.into(), value.into(), from_env));
    }
    /// A text value, left out when empty (the default of every text field).
    fn text(&mut self, name: impl Into<String>, value: &str, from_env: bool) {
        if !value.trim().is_empty() {
            self.var(name, value.trim(), from_env);
        }
    }
    fn secret(&mut self, name: impl Into<String>, what: &'static str, set: bool, from_env: bool) {
        if set {
            self.items.push(Item::Secret(name.into(), what, from_env));
        }
    }
    fn note(&mut self, text: impl Into<String>) {
        self.items.push(Item::Note(text.into()));
    }
}

/// The lines of the file. Every line goes through here: a value or a name that would start a second line
/// never does.
#[derive(Default)]
struct Lines(String);

impl Lines {
    fn comment(&mut self, text: &str) {
        let one: String = text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
        let one = one.trim_end();
        if one.is_empty() {
            self.0.push_str("#\n");
        } else {
            self.0.push_str("# ");
            self.0.push_str(one);
            self.0.push('\n');
        }
    }
    fn blank(&mut self) {
        self.0.push('\n');
    }
    fn var(&mut self, name: &str, value: &str) {
        // (Names are made here, from the constants and numbers; never from what someone typed.)
        if name.is_empty() || !name.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_') {
            return self.comment("A setting is left out: its name can't be written.");
        }
        if value.chars().any(char::is_control) {
            return self.comment(&format!("{name} is left out: its value can't be written on one line. The JSON file has it."));
        }
        self.0.push_str(name);
        self.0.push('=');
        self.0.push_str(value);
        self.0.push('\n');
    }
    fn group(&mut self, g: &Group) {
        let named: Vec<bool> = g.items.iter().filter_map(|i| match i {
            Item::Var(_, _, e) | Item::Secret(_, _, e) => Some(*e),
            Item::Note(_) => None,
        }).collect();
        let all_env = !named.is_empty() && named.iter().all(|e| *e);
        self.blank();
        self.comment(&format!("── {}{} ──", g.title, if all_env { " (set by the environment)" } else { "" }));
        for i in &g.items {
            match i {
                Item::Var(name, value, from_env) => {
                    if *from_env && !all_env {
                        self.comment("(set by the environment)");
                    }
                    self.var(name, value);
                }
                Item::Secret(name, what, from_env) => {
                    if *from_env && !all_env {
                        self.comment("(set by the environment)");
                    }
                    self.comment(&format!("{name}_FILE=<a file holding the {what}>"));
                }
                Item::Note(text) => self.comment(text),
            }
        }
    }
}

/// `fileflop-settings.env`.
pub fn env_file(a: &Accounts, s: &ServerSettings, outside: &Outside) -> String {
    let env = |name: &str| a.env.set.iter().any(|x| x == name);
    let mut groups: Vec<Group> = Vec::new();

    // The server itself.
    let mut g = Group::new("This server");
    for name in ["FILEFLOP_PUBLIC_URL", "FILEFLOP_LOG_DAYS", "FILEFLOP_TRUST_PROXY", "FILEFLOP_FOLDERS"] {
        if let Some(v) = outside.get(name) {
            g.var(name, if name == "FILEFLOP_PUBLIC_URL" { no_login(v) } else { v.trim().to_string() }, true);
        }
    }
    g.secret(ADMIN_PASSWORD, "first admin's password (read only while there is no account)", outside.secrets.contains(&ADMIN_PASSWORD), true);
    if g.items.is_empty() {
        g.note("Nothing set: the usual values.");
    }
    groups.push(g);

    let mut g = Group::new("Looks");
    for name in ["FILEFLOP_THEME_LIGHT", "FILEFLOP_THEME_DARK", "FILEFLOP_SIGN_IN_BACKGROUND"] {
        if let Some(v) = outside.get(name) {
            g.var(name, v.trim(), true);
        }
    }
    g.var(fileflop_shared::env::TAB_ICON, tab_icon(a, s), env(fileflop_shared::env::TAB_ICON));
    g.note("The name, picture and default theme have no variable.");
    groups.push(g);

    // The languages of the page.
    let (languages, language) = a.languages_now();
    let mut g = Group::new("Languages");
    g.var(LANGUAGES, languages.join(","), env(LANGUAGES));
    g.var(LANGUAGE, language, env(LANGUAGE));
    groups.push(g);

    // Sign-in through an organisation.
    let o = &a.provider;
    let mut g = Group::new("Sign-in through your organisation (OpenID Connect)");
    if o.enabled || !o.config.issuer.trim().is_empty() || !o.config.client_id.trim().is_empty() {
        g.var(OIDC_ENABLED, flag(o.enabled), env(OIDC_ENABLED));
        g.text(OIDC_ISSUER, &no_login(&o.config.issuer), env(OIDC_ISSUER));
        g.text(OIDC_CLIENT_ID, &o.config.client_id, env(OIDC_CLIENT_ID));
        g.secret(OIDC_CLIENT_SECRET, "client secret", !o.config.client_secret.is_empty(), env(OIDC_CLIENT_SECRET));
        g.var(OIDC_CREATE_ACCOUNTS, flag(o.create_accounts), env(OIDC_CREATE_ACCOUNTS));
        g.text(OIDC_GROUPS, &o.groups, env(OIDC_GROUPS));
        g.var(OIDC_GROUPS_SCOPE, flag(o.groups_scope), env(OIDC_GROUPS_SCOPE));
        g.text(OIDC_CA_CERT, &o.config.ca_file, env(OIDC_CA_CERT));
    } else {
        g.note("Not set up.");
    }
    g.text(OIDC_ADMIN_GROUP, &o.admin_group, true);
    g.text(OIDC_MAINTAINER_GROUP, &o.maintainer_group, true);
    g.text(OIDC_AUDITLOG_GROUP, &o.auditlog_group, true);
    g.text(OIDC_USERNAME_CLAIM, &o.username_claim, true);
    groups.push(g);

    // Sign-in through a directory.
    let l = &a.ldap;
    let mut g = Group::new("Sign-in through a directory (LDAP)");
    if l.enabled || !l.address.trim().is_empty() {
        g.var(LDAP_ENABLED, flag(l.enabled), env(LDAP_ENABLED));
        g.text(LDAP_ADDRESS, &no_login(&l.address), env(LDAP_ADDRESS));
        g.var(LDAP_STARTTLS, flag(l.starttls), env(LDAP_STARTTLS));
        g.text(LDAP_BIND_DN, &l.bind_dn, env(LDAP_BIND_DN));
        g.secret(LDAP_BIND_PASSWORD, "service account's password", !l.bind_password.is_empty(), env(LDAP_BIND_PASSWORD));
        g.text(LDAP_BASE, &l.base, env(LDAP_BASE));
        g.text(LDAP_FILTER, &l.filter, env(LDAP_FILTER));
        g.text(LDAP_ID_ATTRIBUTE, &l.id_attribute, env(LDAP_ID_ATTRIBUTE));
        g.text(LDAP_NAME_ATTRIBUTE, &l.name_attribute, env(LDAP_NAME_ATTRIBUTE));
        g.text(LDAP_MEMBER_GROUP, &l.member_group, env(LDAP_MEMBER_GROUP));
        g.text(LDAP_ADMIN_GROUP, &l.admin_group, env(LDAP_ADMIN_GROUP));
        g.text(LDAP_MAINTAINER_GROUP, &l.maintainer_group, env(LDAP_MAINTAINER_GROUP));
        g.var(LDAP_JOIN_BY_NAME, flag(l.join_by_name), env(LDAP_JOIN_BY_NAME));
        g.var(LDAP_CREATE_ACCOUNTS, flag(l.create_accounts), env(LDAP_CREATE_ACCOUNTS));
        g.var(LDAP_JOIN_PROVIDER, flag(l.join_provider), env(LDAP_JOIN_PROVIDER));
        g.text(LDAP_JOIN_CLAIM, &l.join_claim, env(LDAP_JOIN_CLAIM));
        g.text(LDAP_JOIN_ATTRIBUTE, &l.join_attribute, env(LDAP_JOIN_ATTRIBUTE));
        g.text(LDAP_CA_CERT, &l.ca_file, env(LDAP_CA_CERT));
    } else {
        g.note("Not set up.");
    }
    g.text(LDAP_AUDITLOG_GROUP, &l.auditlog_group, true);
    g.text(LDAP_USERNAME_CLAIM, &l.username_attribute, true);
    if let Some(v) = outside.get(LDAP_SYNC_HOURS) {
        g.var(LDAP_SYNC_HOURS, v.trim(), true);
    }
    groups.push(g);

    // Who may sign in, besides the groups and people named above.
    let mut g = Group::new("Others may ask for access");
    g.var(SIGN_IN_APPROVAL, flag(a.approval), env(SIGN_IN_APPROVAL));
    groups.push(g);

    // E-mail.
    let m = &a.mail;
    let mut g = Group::new("E-mail");
    if m.enabled || !m.host.trim().is_empty() {
        g.var(MAIL_ENABLED, flag(m.enabled), env(MAIL_ENABLED));
        g.text(MAIL_HOST, &no_login(&m.host), env(MAIL_HOST));
        // (0: the usual port of the way it is sent.)
        if m.port != 0 {
            g.var(MAIL_PORT, m.port.to_string(), env(MAIL_PORT));
        }
        g.var(MAIL_SECURITY, security_word(m.security), env(MAIL_SECURITY));
        g.text(MAIL_USER, &m.user, env(MAIL_USER));
        g.secret(MAIL_PASSWORD, "mail server's password", !m.password.is_empty(), env(MAIL_PASSWORD));
        g.text(MAIL_FROM_ADDRESS, &m.from_address, env(MAIL_FROM_ADDRESS));
        g.text(MAIL_FROM_NAME, &m.from_name, env(MAIL_FROM_NAME));
        g.text(MAIL_PUBLIC_URL, &no_login(&m.public_url), env(MAIL_PUBLIC_URL));
    } else {
        g.note("Not set up.");
    }
    groups.push(g);

    // Search by meaning.
    let e = &a.meaning;
    let mut g = Group::new("Search by meaning");
    if e.enabled || !e.url.trim().is_empty() {
        g.var(EMBEDDINGS_ENABLED, flag(e.enabled), env(EMBEDDINGS_ENABLED));
        g.text(EMBEDDINGS_URL, &no_login(&e.url), env(EMBEDDINGS_URL));
        g.text(EMBEDDINGS_MODEL, &e.model, env(EMBEDDINGS_MODEL));
        g.secret(EMBEDDINGS_KEY, "embedding server's key", !e.key.is_empty(), env(EMBEDDINGS_KEY));
        g.text(EMBEDDINGS_QUERY_PREFIX, &e.query_prefix, env(EMBEDDINGS_QUERY_PREFIX));
        g.text(EMBEDDINGS_TEXT_PREFIX, &e.text_prefix, env(EMBEDDINGS_TEXT_PREFIX));
        g.var(EMBEDDINGS_ENCRYPTED, flag(e.encrypted), env(EMBEDDINGS_ENCRYPTED));
        g.text(EMBEDDINGS_CA_CERT, &e.ca_file, env(EMBEDDINGS_CA_CERT));
    } else {
        g.note("Not set up.");
    }
    groups.push(g);

    // People's own files.
    let mut g = Group::new("People's files");
    g.var(MY_FILES_FOR_MEMBERS, flag(!a.no_member_homes), env(MY_FILES_FOR_MEMBERS));
    g.var(MEMBERS_ADD_STORAGE, flag(a.members_add_storage), env(MEMBERS_ADD_STORAGE));
    if a.home_quota_mb > 0 || env(HOME_QUOTA_MB) {
        g.var(HOME_QUOTA_MB, a.home_quota_mb.to_string(), env(HOME_QUOTA_MB));
    }
    if let Some(v) = outside.get(crate::env::MEMBERS_STORAGE_PRIVATE) {
        g.var(crate::env::MEMBERS_STORAGE_PRIVATE, v.trim(), true);
    }
    match home_template(a) {
        Some(t) if a.mounts.iter().any(|m| m.id == a.home_template.mount) => g.var(HOME_TEMPLATE, t, env(HOME_TEMPLATE)),
        Some(_) => g.note("FILEFLOP_HOME_TEMPLATE is left out: the mounted source new users' files went to is gone."),
        None => g.note("New users' files are in Fileflop's own storage (no FILEFLOP_HOME_TEMPLATE)."),
    }
    groups.push(g);

    // Sharing links.
    let mut g = Group::new("Sharing links");
    g.var(LINK_DAYS, link_days(a, s).to_string(), env(LINK_DAYS));
    groups.push(g);

    // Addresses for files and folders.
    let mut g = Group::new("Addresses for files and folders");
    g.var(fileflop_shared::env::ADDRESSES, flag(addresses(a, s)), env(fileflop_shared::env::ADDRESSES));
    groups.push(g);

    // Encryption.
    let mut g = Group::new("Encryption");
    match encrypt_word(a.encrypt_own, a.sealed_own) {
        "on" => g.var(ENCRYPT_FILES, "1", a.own_from_env),
        "read" => g.var(ENCRYPT_FILES, "read", a.own_from_env),
        _ => {}
    }
    for name in [crate::sealed::KEY_FILE, crate::sealed::OLD_KEY_FILES] {
        if let Some(v) = outside.get(name) {
            g.var(name, v.trim(), true);
        }
    }
    if g.items.is_empty() {
        g.note("Nothing is encrypted in Fileflop's own storage.");
    }
    groups.push(g);

    // Shared sections.
    let mut differ = false;
    let sections = numbered(a, a.sections.iter(), |s| &s.id, "FILEFLOP_SECTION_");
    for (n, sec) in &sections {
        let p = format!("FILEFLOP_SECTION_{n}");
        let from_env = a.env.place(&sec.id).is_some();
        let mut g = Group::new(format!("Shared section {n}: {}", sec.name));
        g.var(format!("{p}_NAME"), sec.name.trim(), from_env);
        if !in_own_storage(sec) {
            g.var(format!("{p}_FOLDER"), sec.folder.display().to_string(), from_env);
        }
        place_access(&mut g, a, &p, sec.writable, sec.everyone, &sec.groups, from_env, &mut differ);
        place_encrypt(&mut g, &p, sec.encrypt, sec.sealed, from_env);
        if sec.quota_mb > 0 {
            g.var(format!("{p}_QUOTA_MB"), sec.quota_mb.to_string(), from_env);
        }
        groups.push(g);
    }
    if sections.is_empty() {
        let mut g = Group::new("Shared sections");
        g.note("None.");
        groups.push(g);
    }

    // Mounts an admin or the environment added.
    let mounts = numbered(a, admins_mounts(a), |m| &m.id, "FILEFLOP_MOUNT_");
    for (n, m) in &mounts {
        let p = format!("FILEFLOP_MOUNT_{n}");
        let from_env = a.env.place(&m.id).is_some();
        let mut g = Group::new(format!("Mount {n}: {}", m.name));
        g.var(format!("{p}_NAME"), m.name.trim(), from_env);
        g.var(format!("{p}_KIND"), kind_word(m.kind), from_env);
        match m.kind {
            MountKind::Folder => g.var(format!("{p}_FOLDER"), m.folder.display().to_string(), from_env),
            // (Not both: with a folder given, the source would not be used.)
            MountKind::Nfs if !m.nfs_source.trim().is_empty() => g.var(format!("{p}_NFS_SOURCE"), no_login(&m.nfs_source), from_env),
            MountKind::Nfs => g.var(format!("{p}_FOLDER"), m.folder.display().to_string(), from_env),
            MountKind::Ftp => {
                let f = &m.ftp;
                g.var(format!("{p}_FTP_HOST"), no_login(&f.host), from_env);
                g.var(format!("{p}_FTP_PORT"), f.port.to_string(), from_env);
                g.text(format!("{p}_FTP_USER"), &f.user, from_env);
                g.secret(format!("{p}_FTP_PASSWORD"), "FTP password", !f.password.is_empty(), from_env);
                g.text(format!("{p}_FTP_DIR"), &f.dir, from_env);
            }
            MountKind::S3 => {
                let t = &m.s3;
                g.text(format!("{p}_S3_ENDPOINT"), &no_login(&t.endpoint), from_env);
                g.text(format!("{p}_S3_REGION"), &t.region, from_env);
                g.var(format!("{p}_S3_BUCKET"), t.bucket.trim(), from_env);
                g.text(format!("{p}_S3_PREFIX"), t.prefix.trim_end_matches('/'), from_env);
                g.text(format!("{p}_S3_ACCESS_KEY"), &t.access_key, from_env);
                g.secret(format!("{p}_S3_SECRET_KEY"), "S3 secret key", !t.secret_key.is_empty(), from_env);
                g.var(format!("{p}_S3_PATH_STYLE"), flag(t.path_style), from_env);
            }
            MountKind::Smb => {
                let t = &m.smb;
                g.var(format!("{p}_SMB_SERVER"), no_login(&t.server), from_env);
                g.var(format!("{p}_SMB_PORT"), t.port.to_string(), from_env);
                g.var(format!("{p}_SMB_SHARE"), t.share.trim(), from_env);
                g.text(format!("{p}_SMB_DIR"), &t.dir, from_env);
                g.text(format!("{p}_SMB_DOMAIN"), &t.domain, from_env);
                g.text(format!("{p}_SMB_USER"), &t.user, from_env);
                g.secret(format!("{p}_SMB_PASSWORD"), "SMB password", !t.password.is_empty(), from_env);
            }
        }
        place_access(&mut g, a, &p, m.writable, m.everyone, &m.groups, from_env, &mut differ);
        place_encrypt(&mut g, &p, m.encrypt, m.sealed, from_env);
        groups.push(g);
    }
    if mounts.is_empty() {
        let mut g = Group::new("Mounts");
        g.note("None.");
        groups.push(g);
    }

    let mut out = Lines::default();
    out.comment(&format!("Fileflop {}: the settings of the control panel, as variables.", env!("CARGO_PKG_VERSION")));
    out.comment("For a config.properties or an env file. Lines starting with # are not read.");
    out.comment("Passwords and keys are left out. Each one that is set has a line naming its _FILE variable: put the secret in that file, and remove the # in front.");
    out.comment("What the environment sets now says \"(set by the environment)\" on the line above it, or in its heading.");
    for g in &groups {
        out.group(g);
    }
    out.blank();
    out.comment("── Only in fileflop-settings.json (no variable) ──");
    for what in ONLY_IN_JSON {
        if what.starts_with("A group of a section") && !differ {
            continue;
        }
        out.comment(&format!("- {what}"));
    }
    out.0
}

#[allow(clippy::too_many_arguments)]
fn place_access(g: &mut Group, a: &Accounts, p: &str, writable: bool, everyone: bool, groups: &[SectionGroup], from_env: bool, differ: &mut bool) {
    g.var(format!("{p}_WRITABLE"), flag(writable), from_env);
    g.var(format!("{p}_EVERYONE"), flag(everyone), from_env);
    let names: Vec<String> = groups.iter().map(|x| group_name(a, &x.id)).filter(|n| !n.is_empty()).collect();
    if !names.is_empty() {
        g.var(format!("{p}_GROUPS"), names.join(","), from_env);
    }
    if groups.iter().any(|x| x.writable != writable) {
        *differ = true;
        g.note("Some of its groups may change files and others not: a variable can't say that (its _WRITABLE is for all of them). The JSON file has it.");
    }
}

fn place_encrypt(g: &mut Group, p: &str, encrypt: bool, sealed: bool, from_env: bool) {
    match encrypt_word(encrypt, sealed) {
        "on" => g.var(format!("{p}_ENCRYPT"), "1", from_env),
        "read" => g.var(format!("{p}_ENCRYPT"), "read", from_env),
        _ => {}
    }
}

// ───────────────────────── the JSON file ─────────────────────────

#[derive(Serialize)]
pub struct Export {
    version: u32,
    fileflop: String,
    about: &'static str,
    server: ServerOut,
    languages: LanguagesOut,
    features: FeaturesOut,
    previews: BTreeMap<String, bool>,
    view_defaults: ViewOut,
    sign_in: SignInOut,
    mail: MailOut,
    search: SearchOut,
    fields_on_files: Vec<FieldSetOut>,
    people_files: PeopleFilesOut,
    encryption: EncryptionOut,
    sections: Vec<SectionOut>,
    mounts: Vec<MountOut>,
    groups: Vec<GroupOut>,
    users: Vec<UserOut>,
    /// The variables the environment sets now.
    from_the_environment: Vec<String>,
    /// Secrets that are set, by their variable's name: never their values.
    secrets_not_included: Vec<String>,
}

#[derive(Serialize)]
struct ServerOut {
    name: String,
    default_theme: String,
    own_picture: bool,
    /// The browser-tab icon handed out (orange, dark, white, plain, folder, logo).
    tab_icon: String,
    public_url: String,
}

#[derive(Serialize)]
struct LanguagesOut {
    /// The languages people can choose, by code.
    available: Vec<String>,
    /// The one of people who haven't chosen, and of the sign-in screen.
    default: String,
}

#[derive(Serialize)]
struct FeaturesOut {
    sharing_links: bool,
    /// How many days a new sharing link works; 0: new links don't end.
    new_links_work_days: u64,
    scratchpad: bool,
    comments: bool,
    folder_uploads: bool,
    editing_in_the_browser: bool,
    look_for_updates: bool,
    addresses_for_files_and_folders: bool,
    agents_work_inside_documents: bool,
}

#[derive(Serialize)]
struct ViewOut {
    details_panel: &'static str,
    show_files_as: &'static str,
    sort_by: &'static str,
    sort_ascending: bool,
    column_size: bool,
    column_type: bool,
    column_changed: bool,
    column_rating: bool,
    column_created: bool,
    column_made_by: bool,
    column_changed_by: bool,
    column_tags: bool,
    column_ending: bool,
    hidden_files: bool,
    sidebar: bool,
    /// The rows of the side list that start hidden (by their names on the page).
    side_list_hidden: Vec<&'static str>,
}

#[derive(Serialize)]
struct SignInOut {
    shown_first: &'static str,
    who_may_sign_in: Vec<String>,
    /// Someone who isn't named or in a group waits for an admin's approval at their first sign-in.
    others_may_ask_for_access: bool,
    organisation: OidcOut,
    directory: LdapOut,
}

#[derive(Serialize)]
struct OidcOut {
    enabled: bool,
    issuer: String,
    client_id: String,
    create_accounts: bool,
    groups: String,
    groups_scope: bool,
    ca_cert: String,
    admin_group: String,
    maintainer_group: String,
    auditlog_group: String,
    username_claim: String,
}

#[derive(Serialize)]
struct LdapOut {
    enabled: bool,
    address: String,
    starttls: bool,
    bind_dn: String,
    base: String,
    filter: String,
    id_attribute: String,
    name_attribute: String,
    member_group: String,
    admin_group: String,
    maintainer_group: String,
    join_by_name: bool,
    create_accounts: bool,
    join_provider: bool,
    join_claim: String,
    join_attribute: String,
    ca_cert: String,
    auditlog_group: String,
    username_attribute: String,
    sync_hours: String,
}

#[derive(Serialize)]
struct MailOut {
    enabled: bool,
    host: String,
    port: u16,
    security: &'static str,
    user: String,
    from_address: String,
    from_name: String,
    public_url: String,
}

#[derive(Serialize)]
struct SearchOut {
    inside_files: bool,
    by_meaning: MeaningOut,
}

#[derive(Serialize)]
struct MeaningOut {
    enabled: bool,
    url: String,
    model: String,
    query_prefix: String,
    text_prefix: String,
    encrypted: bool,
    ca_cert: String,
}

#[derive(Serialize)]
struct FieldSetOut {
    name: String,
    endings: Vec<String>,
    fields: Vec<FieldOut>,
}

#[derive(Serialize)]
struct FieldOut {
    name: String,
    kind: &'static str,
    choices: Vec<String>,
    taken_out: bool,
}

#[derive(Serialize)]
struct PeopleFilesOut {
    my_files_for_members: bool,
    members_add_storage: bool,
    new_users_files_in: String,
    /// The storage quota of everyone's own files who has none of their own or of a group, in MB; 0: none.
    quota_mb: u64,
}

#[derive(Serialize)]
struct EncryptionOut {
    own_storage: &'static str,
    everyones_own_folders: &'static str,
}

#[derive(Serialize)]
struct PlaceGroupOut {
    name: String,
    may_change: bool,
}

#[derive(Serialize)]
struct SectionOut {
    name: String,
    /// Empty: in Fileflop's own storage.
    folder: String,
    writable: bool,
    everyone: bool,
    groups: Vec<PlaceGroupOut>,
    encrypt: &'static str,
    /// In MB; 0: none.
    quota_mb: u64,
    set_by_the_environment: bool,
}

#[derive(Serialize)]
struct MountOut {
    name: String,
    kind: &'static str,
    #[serde(skip_serializing_if = "String::is_empty")]
    folder: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    nfs_source: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    ftp: Option<FtpOut>,
    #[serde(skip_serializing_if = "Option::is_none")]
    s3: Option<S3Out>,
    #[serde(skip_serializing_if = "Option::is_none")]
    smb: Option<SmbOut>,
    writable: bool,
    everyone: bool,
    groups: Vec<PlaceGroupOut>,
    encrypt: &'static str,
    set_by_the_environment: bool,
}

#[derive(Serialize)]
struct FtpOut {
    host: String,
    port: u16,
    user: String,
    dir: String,
}

#[derive(Serialize)]
struct S3Out {
    endpoint: String,
    region: String,
    bucket: String,
    prefix: String,
    access_key: String,
    path_style: bool,
}

#[derive(Serialize)]
struct SmbOut {
    server: String,
    port: u16,
    share: String,
    dir: String,
    domain: String,
    user: String,
}

#[derive(Serialize)]
struct GroupOut {
    name: String,
    /// Who is in it is set at every sign-in, by the directory or the provider.
    members_from_sign_in: bool,
    /// Their sign-in names.
    members: Vec<String>,
    audit_log: bool,
    rights: RightsOut,
}

#[derive(Serialize)]
struct RightsOut {
    upload: bool,
    download: bool,
    sharing_links: bool,
    share_with_people: bool,
    scratchpad: bool,
    empty_trash: bool,
    /// MB (1,000,000 bytes); 0: no limit.
    space_mb: u64,
}

#[derive(Serialize)]
struct UserOut {
    name: String,
    display_name: String,
    role: &'static str,
    enabled: bool,
    /// Asked for access and waits for an admin (then `enabled` is false too).
    waiting_for_approval: bool,
    /// An admin approved them from that list: they come in though in no group that may sign in.
    approved: bool,
    /// The last day the account works; empty: no end.
    last_day: String,
    ways_in: Vec<&'static str>,
    /// Chosen on the person's page; empty: where the default put them.
    files_in: String,
    audit_log: bool,
    rights: RightsOut,
}

fn rights_out(r: &Rights) -> RightsOut {
    RightsOut { upload: r.upload, download: r.download, sharing_links: r.links, share_with_people: r.share, scratchpad: r.pad, empty_trash: r.empty_trash, space_mb: r.space_mb }
}

fn place_groups(a: &Accounts, groups: &[SectionGroup]) -> Vec<PlaceGroupOut> {
    groups.iter().map(|g| PlaceGroupOut { name: group_name(a, &g.id), may_change: g.writable }).collect()
}

/// The export as one value (also what the JSON file is).
pub fn export(a: &Accounts, s: &ServerSettings, outside: &Outside) -> Export {
    let st = &s.start;
    let o = &a.provider;
    let l = &a.ldap;
    let m = &a.mail;
    let e = &a.meaning;
    let mut from_env: Vec<String> = a.env.set.clone();
    from_env.extend(a.env.places.iter().map(|p| format!("{}_…", p.var)));
    from_env.extend(outside.plain.iter().map(|(n, _)| n.to_string()));
    from_env.extend(outside.secrets.iter().map(|n| n.to_string()));
    if a.own_from_env {
        from_env.push(ENCRYPT_FILES.into());
    }
    Export {
        version: VERSION,
        fileflop: env!("CARGO_PKG_VERSION").into(),
        about: "The settings of a Fileflop's control panel. Passwords and keys are not included, nor files, people's own choices, links, shares, pads or the log.",
        server: ServerOut { name: s.name.clone(), default_theme: s.theme.clone(), own_picture: s.picture != 0, tab_icon: tab_icon(a, s).to_string(), public_url: outside.get("FILEFLOP_PUBLIC_URL").map(no_login).unwrap_or_default() },
        languages: {
            let (available, default) = a.languages_now();
            LanguagesOut { available, default }
        },
        features: FeaturesOut { sharing_links: s.sharing, new_links_work_days: link_days(a, s), scratchpad: s.pads, comments: s.comments, folder_uploads: s.folder_uploads, editing_in_the_browser: s.editing, look_for_updates: s.updates, addresses_for_files_and_folders: addresses(a, s), agents_work_inside_documents: s.agent_documents },
        previews: s.helpers.iter().map(|(k, v)| (k.clone(), *v)).collect(),
        view_defaults: ViewOut {
            details_panel: if !st.details { "hidden" } else if st.details_auto { "when something is selected" } else { "always" },
            show_files_as: if st.columns { "columns" } else if st.grid { "tiles" } else { "list" },
            sort_by: match st.sort_key {
                SortKey::Name => "name",
                SortKey::Size => "size",
                SortKey::Kind => "type",
                SortKey::Modified => "changed",
                SortKey::Rating => "rating",
                SortKey::Created => "created",
                SortKey::Ending => "ending",
            },
            sort_ascending: st.sort_ascending,
            column_size: st.col_size,
            column_type: st.col_kind,
            column_changed: st.col_changed,
            column_rating: st.col_rating,
            column_created: st.col_created,
            column_made_by: st.col_made_by,
            column_changed_by: st.col_changed_by,
            column_tags: st.col_tags,
            column_ending: st.col_ending,
            hidden_files: st.show_hidden,
            sidebar: st.side,
            side_list_hidden: fileflop_shared::start::SIDE_ROWS.iter().filter(|(id, _)| st.side_hidden.contains(*id)).map(|(_, name)| *name).collect(),
        },
        sign_in: SignInOut {
            shown_first: match a.sign_in_first {
                SignInFirst::Both => "both",
                SignInFirst::Provider => "organisation",
                SignInFirst::Password => "password",
            },
            who_may_sign_in: o.users.clone(),
            others_may_ask_for_access: a.approval,
            organisation: OidcOut {
                enabled: o.enabled,
                issuer: no_login(&o.config.issuer),
                client_id: o.config.client_id.clone(),
                create_accounts: o.create_accounts,
                groups: o.groups.clone(),
                groups_scope: o.groups_scope,
                ca_cert: o.config.ca_file.clone(),
                admin_group: o.admin_group.clone(),
                maintainer_group: o.maintainer_group.clone(),
                auditlog_group: o.auditlog_group.clone(),
                username_claim: o.username_claim.clone(),
            },
            directory: LdapOut {
                enabled: l.enabled,
                address: no_login(&l.address),
                starttls: l.starttls,
                bind_dn: l.bind_dn.clone(),
                base: l.base.clone(),
                filter: l.filter.clone(),
                id_attribute: l.id_attribute.clone(),
                name_attribute: l.name_attribute.clone(),
                member_group: l.member_group.clone(),
                admin_group: l.admin_group.clone(),
                maintainer_group: l.maintainer_group.clone(),
                join_by_name: l.join_by_name,
                create_accounts: l.create_accounts,
                join_provider: l.join_provider,
                join_claim: l.join_claim.clone(),
                join_attribute: l.join_attribute.clone(),
                ca_cert: l.ca_file.clone(),
                auditlog_group: l.auditlog_group.clone(),
                username_attribute: l.username_attribute.clone(),
                sync_hours: outside.get(LDAP_SYNC_HOURS).unwrap_or_default().trim().to_string(),
            },
        },
        mail: MailOut { enabled: m.enabled, host: no_login(&m.host), port: m.port, security: security_word(m.security), user: m.user.clone(), from_address: m.from_address.clone(), from_name: m.from_name.clone(), public_url: no_login(&m.public_url) },
        search: SearchOut {
            inside_files: s.search,
            by_meaning: MeaningOut { enabled: e.enabled, url: no_login(&e.url), model: e.model.clone(), query_prefix: e.query_prefix.clone(), text_prefix: e.text_prefix.clone(), encrypted: e.encrypted, ca_cert: e.ca_file.clone() },
        },
        fields_on_files: s
            .field_sets
            .iter()
            .map(|f| FieldSetOut {
                name: f.name.clone(),
                endings: f.endings.clone(),
                fields: f
                    .fields
                    .iter()
                    .map(|x| FieldOut {
                        name: x.name.clone(),
                        kind: match x.kind {
                            fileflop_shared::fields::FieldKind::Text => "text",
                            fileflop_shared::fields::FieldKind::Number => "number",
                            fileflop_shared::fields::FieldKind::Date => "date",
                            fileflop_shared::fields::FieldKind::YesNo => "yes or no",
                            fileflop_shared::fields::FieldKind::Choice => "one of a list",
                        },
                        choices: x.choices.clone(),
                        taken_out: x.removed,
                    })
                    .collect(),
            })
            .collect(),
        people_files: PeopleFilesOut { my_files_for_members: !a.no_member_homes, members_add_storage: a.members_add_storage, new_users_files_in: home_template(a).unwrap_or_else(|| crate::homes::OWN_STORAGE.into()), quota_mb: a.home_quota_mb },
        encryption: EncryptionOut { own_storage: encrypt_word(a.encrypt_own, a.sealed_own), everyones_own_folders: encrypt_word(a.encrypt_users, a.sealed_users) },
        sections: a
            .sections
            .iter()
            .map(|x| SectionOut {
                name: x.name.clone(),
                folder: if in_own_storage(x) { String::new() } else { x.folder.display().to_string() },
                writable: x.writable,
                everyone: x.everyone,
                groups: place_groups(a, &x.groups),
                encrypt: encrypt_word(x.encrypt, x.sealed),
                quota_mb: x.quota_mb,
                set_by_the_environment: a.env.place(&x.id).is_some(),
            })
            .collect(),
        mounts: admins_mounts(a)
            .map(|x| MountOut {
                name: x.name.clone(),
                kind: kind_word(x.kind),
                folder: match x.kind {
                    MountKind::Folder => x.folder.display().to_string(),
                    MountKind::Nfs if x.nfs_source.trim().is_empty() => x.folder.display().to_string(),
                    _ => String::new(),
                },
                nfs_source: if x.kind == MountKind::Nfs { no_login(&x.nfs_source) } else { String::new() },
                ftp: (x.kind == MountKind::Ftp).then(|| FtpOut { host: no_login(&x.ftp.host), port: x.ftp.port, user: x.ftp.user.clone(), dir: x.ftp.dir.clone() }),
                s3: (x.kind == MountKind::S3).then(|| S3Out { endpoint: no_login(&x.s3.endpoint), region: x.s3.region.clone(), bucket: x.s3.bucket.clone(), prefix: x.s3.prefix.clone(), access_key: x.s3.access_key.clone(), path_style: x.s3.path_style }),
                smb: (x.kind == MountKind::Smb).then(|| SmbOut { server: no_login(&x.smb.server), port: x.smb.port, share: x.smb.share.clone(), dir: x.smb.dir.clone(), domain: x.smb.domain.clone(), user: x.smb.user.clone() }),
                writable: x.writable,
                everyone: x.everyone,
                groups: place_groups(a, &x.groups),
                encrypt: encrypt_word(x.encrypt, x.sealed),
                set_by_the_environment: a.env.place(&x.id).is_some(),
            })
            .collect(),
        groups: a
            .groups
            .iter()
            .map(|g| GroupOut {
                name: g.name.clone(),
                members_from_sign_in: g.directory,
                members: g.members.iter().filter_map(|id| a.user(id).map(|u| u.name.clone())).collect(),
                audit_log: g.audit_log,
                rights: rights_out(&g.rights),
            })
            .collect(),
        users: a
            .users
            .iter()
            .map(|u| {
                let mut ways = Vec::new();
                if u.password.is_some() {
                    ways.push("password");
                }
                if u.has_oidc() {
                    ways.push("organisation");
                }
                if u.has_ldap() {
                    ways.push("directory");
                }
                let files_in = match &u.home_in {
                    Some(h) if h.by_hand && h.mount.is_empty() => crate::homes::OWN_STORAGE.to_string(),
                    Some(h) if h.by_hand => format!("{}/{}", a.mounts.iter().find(|m| m.id == h.mount).map(|m| m.name.as_str()).unwrap_or("(a mounted source that is gone)"), h.path),
                    _ => String::new(),
                };
                UserOut {
                    name: u.name.clone(),
                    display_name: u.display.clone(),
                    role: match u.role { Role::Admin => "admin", Role::Maintainer => "maintainer", Role::Member => "member" },
                    enabled: !u.disabled,
                    waiting_for_approval: u.waiting,
                    approved: u.approved,
                    last_day: u.ends_on.clone(),
                    ways_in: ways,
                    files_in,
                    audit_log: u.audit_log,
                    rights: rights_out(&u.rights),
                }
            })
            .collect(),
        from_the_environment: from_env,
        secrets_not_included: secrets(a, outside),
    }
}

/// `fileflop-settings.json`.
pub fn json_file(a: &Accounts, s: &ServerSettings, outside: &Outside) -> String {
    let mut text = serde_json::to_string_pretty(&export(a, s, outside)).unwrap_or_default();
    text.push('\n');
    text
}

#[cfg(test)]
#[path = "export_tests.rs"]
pub(crate) mod tests;
