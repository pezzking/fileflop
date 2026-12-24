//! Who may use Fileflop and what each person sees: users, shared sections and mounts.
//! All "may this person see or change this" questions are answered here, not in the screens.
//!
//! This keeps people apart inside Fileflop. It does not lock the files themselves: someone who can
//! open the computer's folders directly can still read them.

use crate::{ftp, s3, smb};
use crate::oidc;
use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::Argon2;
use fileflop_shared::api::{Rights, SectionGroup};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// What is said for a wrong name or password, whichever way of signing in was tried.
pub const WRONG: &str = "That name or password isn't right.";
pub const SWITCHED_OFF: &str = "This account is switched off. Ask an admin.";
/// Said when an account is past its last day.
pub fn ended_text(last_day: &str) -> String {
    let shown = chrono::NaiveDate::parse_from_str(last_day, "%Y-%m-%d").map(|d| d.format("%-d %B %Y").to_string()).unwrap_or_else(|_| last_day.to_string());
    format!("This account ended on {shown}. Ask an admin to make it longer.")
}
const NO_ACCOUNT_YET: &str = "You signed in, but there is no Fileflop account for you yet. Ask an admin to add you.";
/// Said to someone the provider or the directory vouched for who isn't in a group that may sign in.
pub const NOT_IN_GROUP: &str = "Your account may not use this Fileflop. Ask an admin for access.";
/// Said to someone who asked for access ("Others may ask for access") and waits for an admin's answer.
pub const WAITING: &str = "You're on the list. An admin has to approve your account before you can come in. Try again later.";
/// The most people who wait for approval at once; past that, others are refused as before.
pub const MOST_WAITING: usize = 500;
/// The most people refused from that list who are remembered; the oldest go first.
const MOST_REFUSED: usize = 2000;

/// The most people named one by one who may sign in, and the longest name.
const MOST_LISTED: usize = 2000;
const MOST_LISTED_NAME: usize = 200;

/// People who may sign in as typed, each once (whatever the capitals), trimmed, none empty.
pub fn user_list(names: &[String]) -> Result<Vec<String>, String> {
    let mut out: Vec<String> = Vec::new();
    for n in names.iter().map(|n| n.trim()).filter(|n| !n.is_empty()) {
        if n.chars().count() > MOST_LISTED_NAME || n.chars().any(char::is_control) || n.starts_with('@') {
            return Err("A username is one line of at most 200 characters, like alice or alice@example.com.".into());
        }
        if !out.iter().any(|o| o.to_lowercase() == n.to_lowercase()) {
            out.push(n.to_string());
        }
    }
    if out.len() > MOST_LISTED {
        return Err(format!("At most {MOST_LISTED} people can be named one by one. Use a group for more."));
    }
    Ok(out)
}

/// Whether `name` (what the provider or the directory calls someone) is in the list of people who may sign
/// in, whatever the capitals. "alice@example.com" is that whole name only; "alice" is alice, or alice at any
/// domain.
pub fn listed(users: &[String], name: &str) -> bool {
    let name = name.trim().to_lowercase();
    if name.is_empty() {
        return false;
    }
    let short = name.split('@').next().unwrap_or_default();
    users.iter().map(|u| u.trim().to_lowercase()).any(|u| !u.is_empty() && (u == name || (!u.contains('@') && u == short)))
}

/// Names of groups as typed, with commas ("Staff, design"): each once, trimmed, none empty.
pub fn group_names(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for n in text.split(',').map(str::trim).filter(|n| !n.is_empty()) {
        if !out.iter().any(|o| o.to_lowercase() == n.to_lowercase()) {
            out.push(n.to_string());
        }
    }
    out
}

/// A password needs at least this many characters.
pub const MIN_PASSWORD: usize = 8;

pub use fileflop_shared::api::AccountRole as Role;

/// A way in that belongs to a user, besides a password: an account at an OpenID Connect provider (its
/// address and its own id for the person), or a person in the LDAP directory (the directory's own
/// unchanging id: `entryUUID`, `objectGUID`, or the DN when it has neither).
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(tag = "kind")]
pub enum Linked {
    Oidc {
        issuer: String,
        subject: String,
        /// The value of the join claim the provider last sent (`ldap::Settings::join_claim`), kept while the
        /// join with the directory is on, so the person's first sign-in through the directory finds this
        /// account. None: not known (files of before have none).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        join: Option<String>,
        /// The groups the provider last sent for this login, kept for access mappings and the join: someone with several
        /// logins is in the groups of all of them (`rights_of_links`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        groups: Option<Vec<String>>,
    },
    Ldap {
        id: String,
        /// The value of the join attribute, the groups, and whether the person was in the admin group, as the
        /// directory last said them at a sign-in; kept while the join is on, as above.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        join: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        groups: Option<Vec<String>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        admin: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        maintainer: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        auditlog_group: Option<String>,
    },
}

impl Linked {
    pub fn ldap(id: &str) -> Linked {
        Linked::Ldap { id: id.to_string(), join: None, groups: None, admin: None, maintainer: None, auditlog_group: None }
    }
    /// The value the join compares, as it is compared: without spaces around it, whatever the capitals.
    fn join_key(&self) -> Option<String> {
        match self {
            Linked::Oidc { join, .. } | Linked::Ldap { join, .. } => join.as_deref().and_then(join_key),
        }
    }
}

/// The way in of a person of the directory; with the join on, what it says about them is remembered with it.
fn ldap_link(person: &crate::ldap::Person, join_on: bool) -> Linked {
    Linked::Ldap {
        id: person.id.clone(),
        join: join_key(&person.join_value).filter(|_| join_on).map(|_| person.join_value.trim().to_string()),
        groups: person.groups.clone().filter(|_| join_on),
        admin: person.admin.filter(|_| join_on),
        maintainer: person.maintainer.filter(|_| join_on),
        auditlog_group: person.auditlog_group.clone(),
    }
}

fn directory_role(current: Role, admin: Option<bool>, maintainer: Option<bool>) -> Role {
    if admin.unwrap_or(current == Role::Admin) {
        Role::Admin
    } else if maintainer.unwrap_or(current == Role::Maintainer) {
        Role::Maintainer
    } else {
        Role::Member
    }
}

fn join_key(value: &str) -> Option<String> {
    Some(value.trim().to_lowercase()).filter(|v| !v.is_empty())
}

/// How a link was written before a person could have several: one object, or nothing.
#[derive(Deserialize)]
struct OneLink {
    issuer: String,
    subject: String,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum LinksOnDisk {
    Many(Vec<Linked>),
    One(Option<OneLink>),
}

/// Reads the links in today's form (a list) and in the one of before (`"linked": {...}` or null).
fn read_links<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<Linked>, D::Error> {
    Ok(match LinksOnDisk::deserialize(d)? {
        LinksOnDisk::Many(v) => v,
        LinksOnDisk::One(Some(o)) => vec![Linked::Oidc { issuer: o.issuer, subject: o.subject, join: None, groups: None }],
        LinksOnDisk::One(None) => Vec::new(),
    })
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct User {
    #[serde(default)]
    pub audit_log: bool,
    /// Made by Fileflop; folders are named after it, never after what a person typed.
    pub id: String,
    /// What the person types to sign in.
    pub name: String,
    pub display: String,
    pub role: Role,
    /// The password, scrambled (Argon2id). None: no password set.
    #[serde(default)]
    pub password: Option<String>,
    /// Ways in besides the password. (Written as `links`; files of before have one `linked`.)
    #[serde(default, alias = "linked", deserialize_with = "read_links")]
    pub links: Vec<Linked>,
    pub home: PathBuf,
    #[serde(default)]
    pub disabled: bool,
    /// What else is known about the person (none of it is needed to sign in). The e-mail address is only
    /// ever shown to admins, and never written to the server's output.
    #[serde(default)]
    pub email: String,
    #[serde(default)]
    pub company: String,
    #[serde(default)]
    pub note: String,
    /// When the account was made, in seconds since 1970; 0: not known (made before this was kept).
    #[serde(default)]
    pub made: u64,
    /// The last time the person signed in, any way in; 0: never (or before this was kept).
    #[serde(default)]
    pub last_sign_in: u64,
    /// The last day the account works, "2027-03-31", in the server's own time zone; empty: no end.
    #[serde(default)]
    pub ends_on: String,
    /// What is switched on for the person themselves; their groups may switch off more (`Accounts::rights_of`).
    #[serde(default)]
    pub rights: Rights,
    /// The last day (`ends_on`) the person was mailed about ("your account ends soon"); once per last day.
    #[serde(default)]
    pub ending_mailed: String,
    /// Where `home` was chosen (homes.rs); None: Fileflop's own storage, as when the account was made.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub home_in: Option<crate::homes::HomeIn>,
    /// What the directory filled in last (`directory_tells`): as long as a field still says that, the
    /// directory's new value replaces it; anything else was typed by an admin and stays.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub told: Option<Told>,
    /// Signed in without being named or in a group while "Others may ask for access" was on, and waits for an
    /// admin. `disabled` is set too while waiting, so a Fileflop of before (which doesn't know this) keeps
    /// them out as well; both go when they are approved or come in by a name or a group.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub waiting: bool,
    /// An admin approved them from that list: they come in though they are in no group that may sign in.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub approved: bool,
}

/// Someone an admin refused from the list of people waiting for approval: the ways in their account had, so
/// the same person doesn't land on the list again, and their names, to show.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Refused {
    pub links: Vec<Linked>,
    pub name: String,
    pub display: String,
    pub at: u64,
}

/// The details of a person as one entry of the directory gave them.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Told {
    /// The entry's id. (Someone with several entries keeps the details of the first one.)
    pub id: String,
    pub display: String,
    pub email: String,
    pub company: String,
}

/// What "Who may sign in" says about someone the provider or the directory vouched for.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Gate {
    /// Named one by one, or in a group that may sign in.
    Named,
    /// Nothing is named for this way in: everyone there may (new people ask, while the switch is on).
    Open,
    /// Neither.
    Out,
}

/// The same login: the same provider and its id for the person, or the same entry of the directory.
fn same_login(a: &Linked, b: &Linked) -> bool {
    match (a, b) {
        (Linked::Oidc { issuer: i, subject: s, .. }, Linked::Oidc { issuer: j, subject: t, .. }) => i.trim_end_matches('/') == j.trim_end_matches('/') && s == t,
        (Linked::Ldap { id: a, .. }, Linked::Ldap { id: b, .. }) => a == b,
        _ => false,
    }
}

/// Today, as the server's clock and time zone have it: the day an end date is compared with.
pub fn today() -> chrono::NaiveDate {
    chrono::Local::now().date_naive()
}

/// A last day as typed: empty (no end) or a real day written "2027-03-31".
pub fn valid_day(text: &str) -> Result<String, String> {
    let t = text.trim();
    if t.is_empty() {
        return Ok(String::new());
    }
    chrono::NaiveDate::parse_from_str(t, "%Y-%m-%d").map(|d| d.format("%Y-%m-%d").to_string()).map_err(|_| "Write the last day like 2027-03-31, or leave it empty.".to_string())
}

/// An e-mail address as typed: empty, or something@somewhere with no spaces. (It is never repeated in the answer.)
pub fn valid_email(text: &str) -> Result<String, String> {
    let t = text.trim();
    if t.is_empty() {
        return Ok(String::new());
    }
    let ok = t.chars().count() <= 254 && !t.chars().any(|c| c.is_whitespace() || c.is_control()) && matches!(t.split_once('@'), Some((a, b)) if !a.is_empty() && !b.is_empty() && !b.contains('@'));
    if ok {
        Ok(t.to_string())
    } else {
        Err("That e-mail address doesn't look right.".into())
    }
}

impl User {
    /// Control panel and administrative privileges, independent of section access.
    pub fn is_admin(&self) -> bool {
        matches!(self.role, Role::Admin | Role::Maintainer)
    }

    pub fn is_full_admin(&self) -> bool {
        self.role == Role::Admin
    }
    pub fn shown_name(&self) -> &str {
        if self.display.trim().is_empty() {
            &self.name
        } else {
            &self.display
        }
    }
    /// Signs in through an OpenID Connect provider.
    pub fn has_oidc(&self) -> bool {
        self.links.iter().any(|l| matches!(l, Linked::Oidc { .. }))
    }
    /// Signs in through the LDAP directory.
    pub fn has_ldap(&self) -> bool {
        self.links.iter().any(|l| matches!(l, Linked::Ldap { .. }))
    }
    /// Past its last day on `today`.
    pub fn ended_by(&self, today: chrono::NaiveDate) -> bool {
        chrono::NaiveDate::parse_from_str(&self.ends_on, "%Y-%m-%d").map(|last| today > last).unwrap_or(false)
    }
    pub fn ended(&self) -> bool {
        self.ended_by(today())
    }
    /// May use Fileflop now: not waiting for approval, not switched off and not past its last day.
    pub fn works(&self) -> bool {
        !self.waiting && !self.disabled && !self.ended()
    }
    /// Why this person can't come in now, said to them; Ok when they may.
    pub fn may_come_in(&self) -> Result<(), String> {
        if self.waiting {
            Err(WAITING.into())
        } else if self.disabled {
            Err(SWITCHED_OFF.into())
        } else if self.ended() {
            Err(ended_text(&self.ends_on))
        } else {
            Ok(())
        }
    }
}

/// What an admin may change about a person besides the role, the password and the ways in.
#[derive(Clone, Default)]
pub struct Details {
    pub display: String,
    pub email: String,
    pub company: String,
    pub note: String,
    pub ends_on: String,
}

/// A full name that says nothing more than the sign-in name: empty, the sign-in name itself, or an address
/// (a provider that knows no full name hands over "alice@example.com").
pub fn no_real_name(u: &User) -> bool {
    let d = u.display.trim();
    d.is_empty() || d.eq_ignore_ascii_case(u.name.trim()) || (d.contains('@') && !d.contains(char::is_whitespace))
}

/// What a provider or the directory says about a person fills in what is still empty (a full name that is
/// only the sign-in name or an address counts as empty); never what an admin typed.
fn fill_in(u: &mut User, full: &str, email: &str) {
    if no_real_name(u) && !full.trim().is_empty() {
        u.display = full.trim().to_string();
    }
    if u.email.is_empty() && !email.is_empty() {
        u.email = email.to_string();
    }
}

/// The details the directory has of a person go before what the provider said (`provider`: the full name it
/// gave), and follow the directory when they change there. Never over what an admin typed. True when something
/// changed.
fn directory_tells(u: &mut User, person: &crate::ldap::Person, provider: &str) -> bool {
    let before = (u.display.clone(), u.email.clone(), u.company.clone(), u.told.clone());
    let email = valid_email(&person.email).unwrap_or_default();
    let company: String = person.company.trim().chars().take(100).collect();
    // (Another entry of the same person: only what is still empty, or the details would change with every login.)
    if u.told.as_ref().is_some_and(|t| t.id != person.id) {
        fill_in(u, &person.display, &email);
        if u.company.is_empty() {
            u.company = company;
        }
    } else {
        let old = u.told.clone().unwrap_or_default();
        let mut now = Told { id: person.id.clone(), ..Told::default() };
        let full = person.display.trim();
        if !full.is_empty() && (no_real_name(u) || u.display == old.display || u.display.trim() == provider.trim() || u.display == full) {
            u.display = full.to_string();
            now.display = full.to_string();
        }
        if !email.is_empty() && (u.email.is_empty() || u.email == old.email || u.email == email) {
            u.email = email.clone();
            now.email = email;
        }
        if !company.is_empty() && (u.company.is_empty() || u.company == old.company || u.company == company) {
            u.company = company.clone();
            now.company = company;
        }
        u.told = Some(now);
    }
    before != (u.display.clone(), u.email.clone(), u.company.clone(), u.told.clone())
}

fn yes() -> bool {
    true
}

/// A folder of the server shown to everyone, or only to chosen groups.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Section {
    pub id: String,
    pub name: String,
    pub folder: PathBuf,
    /// New files here are encrypted (sealed.rs), and with `sealed`: encrypted files here are opened and shown
    /// under their names. As for a mount: `sealed` stays when `encrypt` goes.
    #[serde(default)]
    pub encrypt: bool,
    #[serde(default)]
    pub sealed: bool,
    /// For everyone: may members change what's in it? (Admins always may.)
    pub writable: bool,
    /// False: only members of `groups` see it (none left: only admins). Files of before: everyone.
    #[serde(default = "yes")]
    pub everyone: bool,
    #[serde(default)]
    pub groups: Vec<SectionGroup>,
    /// The most it may hold, in MB (1 MB = 1,000,000 bytes), its trash too; 0: no quota (room.rs counts it).
    #[serde(default)]
    pub quota_mb: u64,
}

/// People put together by an admin, to give them sections and shares, and to switch rights off.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Group {
    #[serde(default)]
    pub audit_log: bool,
    /// Made by Fileflop ("g" and letters and digits).
    pub id: String,
    /// Unique, whatever the capitals (the directory and the provider name groups by it).
    pub name: String,
    /// Ids of people.
    #[serde(default)]
    pub members: Vec<String>,
    /// Who is in it is set at every sign-in by the directory or the sign-in provider, by the group's name.
    #[serde(default)]
    pub directory: bool,
    #[serde(default)]
    pub rights: Rights,
}

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub enum MountKind {
    /// A folder on this computer — also a volume of a Kubernetes pod, which is a folder inside it.
    Folder,
    /// A network folder (NFS), connected by the system or by Fileflop into `folder`.
    Nfs,
    /// The rest are spoken to by the server itself over the network (`remote.rs`), never folders here.
    Ftp,
    S3,
    Smb,
}

impl MountKind {
    /// FTP, S3 or SMB: looked into through `/api/remote/…` (`remote_mounts_for`), never one of a person's roots,
    /// and its `folder` means nothing.
    pub fn is_remote(self) -> bool {
        matches!(self, MountKind::Ftp | MountKind::S3 | MountKind::Smb)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Mount {
    pub id: String,
    pub name: String,
    pub kind: MountKind,
    /// Folder: the folder. Nfs: where the network folder is connected.
    #[serde(default)]
    pub folder: PathBuf,
    /// Nfs: "server:/exported/folder" when Fileflop connects it itself; empty when the system already did.
    #[serde(default)]
    pub nfs_source: String,
    #[serde(default)]
    pub ftp: ftp::Target,
    #[serde(default)]
    pub s3: s3::Target,
    #[serde(default)]
    pub smb: smb::Target,
    /// What Fileflop puts here is encrypted first (sealed.rs). Only an admin or the environment says so,
    /// and only for FTP, S3 and SMB storage for now.
    #[serde(default)]
    pub encrypt: bool,
    /// Encrypted files here are opened. It stays when `encrypt` goes, so what was encrypted is still read.
    /// Never set for storage a member added: else anyone could have Fileflop open a stolen encrypted file.
    #[serde(default)]
    pub sealed: bool,
    /// For everyone: may they change what's in it (admins too)? For its owner: may they?
    pub writable: bool,
    /// Seen by everyone; else only by `owner`; else (no owner: added by an admin, or by the environment)
    /// only by members of `groups`, as a section is (none left: only admins).
    pub everyone: bool,
    #[serde(default)]
    pub owner: String,
    #[serde(default)]
    pub groups: Vec<SectionGroup>,
}

impl Mount {
    /// Given to chosen groups (not to everyone, and of no one person).
    pub fn for_groups(&self) -> bool {
        !self.everyone && self.owner.is_empty()
    }
}

/// Who a folder is given to: one person, or everyone in a group (as the group is at each request).
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(tag = "kind")]
pub enum Receiver {
    Person { id: String },
    Group { id: String },
}

/// A folder of someone's home given to another person of this Fileflop, to look at or to change.
/// The folder is found again at every request from `path`, which follows it when it is renamed or moved.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Share {
    /// Made by Fileflop ("p" and letters and digits); it is also the place's id on the page.
    pub id: String,
    /// The user whose home holds the folder.
    pub owner: String,
    /// The folder, inside the owner's home ("Projects/2027"); never empty.
    pub path: String,
    pub to: Receiver,
    pub writable: bool,
    #[serde(default)]
    pub made: u64,
}

impl Share {
    /// Given to this one person by name (not through a group: see `Accounts::reaches`).
    pub fn given_to(&self, user: &str) -> bool {
        matches!(&self.to, Receiver::Person { id } if id == user)
    }
    pub fn given_to_group(&self, group: &str) -> bool {
        matches!(&self.to, Receiver::Group { id } if id == group)
    }
}

/// A pad of someone's Scratchpad given to another person or a group, to read or to type in (pad_share.rs).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PadShare {
    /// The user whose pad it is.
    pub owner: String,
    /// The pad's id among the owner's pads.
    pub pad: String,
    pub to: Receiver,
    pub writable: bool,
    #[serde(default)]
    pub made: u64,
    /// Given to a group: the people in it who took it out of their own list ("Leave").
    #[serde(default)]
    pub left: Vec<String>,
}

/// A collection given to another person or a group, to look at only (collection_share.rs). Who it reaches,
/// and what of it they may see, is worked out at every request.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CollectionShare {
    /// The user whose collection it is.
    pub owner: String,
    /// The collection's id among the owner's collections.
    pub collection: String,
    pub to: Receiver,
    #[serde(default)]
    pub made: u64,
    /// Given to a group: the people in it who took it out of their own list.
    #[serde(default)]
    pub left: Vec<String>,
}

/// Is `key` the folder `rel` or something inside it?
fn at_or_under(key: &str, rel: &str) -> bool {
    key == rel || key.strip_prefix(rel).map(|r| r.starts_with('/')).unwrap_or(false)
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Provider {
    pub enabled: bool,
    pub config: oidc::Config,
    /// Someone who signs in at the provider for the first time gets an account (a member).
    pub create_accounts: bool,
    /// Only someone whose `groups` claim holds one of these names (with commas; whatever the capitals) may
    /// sign in there. Empty, and `users` too: everyone the provider vouches for.
    pub groups: String,
    /// People who may sign in by name, in a group or not (`listed`). The same list as the directory's.
    pub users: Vec<String>,
    /// The claim `users` is compared with (`FILEFLOP_OIDC_USERNAME_CLAIM`; only there, never written). Empty:
    /// `oidc::USERNAME_CLAIM`.
    #[serde(skip)]
    pub username_claim: String,
    #[serde(skip)]
    pub admin_group: String,
    #[serde(skip)]
    pub maintainer_group: String,
    #[serde(skip)]
    pub auditlog_group: String,
    /// The provider is asked for the scope `groups` too when groups are wanted (`Accounts::groups_scope`).
    pub groups_scope: bool,
}

impl Default for Provider {
    fn default() -> Provider {
        Provider { enabled: false, config: oidc::Config::default(), create_accounts: false, groups: String::new(), users: Vec::new(), username_claim: String::new(), admin_group: String::new(), maintainer_group: String::new(), auditlog_group: String::new(), groups_scope: true }
    }
}

impl Provider {
    fn maps_access(&self) -> bool {
        !self.admin_group.is_empty() || !self.maintainer_group.is_empty() || !self.auditlog_group.is_empty()
    }

    /// Restrict OIDC grants to claims from this issuer. LDAP group names never match here.
    fn in_claim(&self, user: &User, name: &str) -> bool {
        !name.is_empty() && user.links.iter().any(|link| matches!(link,
            Linked::Oidc { issuer, groups: Some(groups), .. }
            if issuer.trim_end_matches('/') == self.config.issuer.trim_end_matches('/')
                && groups.iter().any(|g| g.trim().eq_ignore_ascii_case(name))))
    }

    /// The claim the list of people is compared with.
    pub fn username_claim_used(&self) -> &str {
        match self.username_claim.trim() {
            "" => oidc::USERNAME_CLAIM,
            c => c,
        }
    }

    /// Whether anyone is kept out: some groups or people are named.
    pub fn limited(&self) -> bool {
        !self.users.is_empty() || !group_names(&self.groups).is_empty()
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Accounts {
    pub users: Vec<User>,
    pub sections: Vec<Section>,
    pub mounts: Vec<Mount>,
    pub provider: Provider,
    /// Sign-in through an LDAP directory (its service password is kept here, like the provider's secret).
    pub ldap: crate::ldap::Settings,
    /// Which way in the sign-in screen shows first, when there are two.
    pub sign_in_first: fileflop_shared::api::SignInFirst,
    /// "Others may ask for access": someone of the provider or the directory who isn't named or in a group
    /// (or anyone new, when nothing is limited) gets a waiting account at their first sign-in, for an admin
    /// to approve or refuse. Off: as before. (`FILEFLOP_SIGN_IN_APPROVAL` is written here too: env.rs.)
    pub approval: bool,
    /// People refused from that list (`Refused`).
    pub refused: Vec<Refused>,
    /// Folders people gave to other people.
    pub shares: Vec<Share>,
    /// Pads people shared with other people and groups.
    pub pad_shares: Vec<PadShare>,
    /// Collections people shared with other people and groups.
    pub collection_shares: Vec<CollectionShare>,
    pub groups: Vec<Group>,
    /// Keys for other programs (only their hashes; see keys.rs).
    pub keys: Vec<crate::keys::Key>,
    /// The mail server (its password is kept here, like the directory's).
    pub mail: crate::mail::Settings,
    /// The embedding server of search by meaning (its key is kept here, like the mail server's password).
    pub meaning: crate::meaning::Settings,
    /// The shared sections and mounts the environment made at the last start: ids and names only (env.rs).
    pub env_places: Vec<crate::env::Before>,
    /// People who are not admins have no "My files": their home is no place of theirs (`roots_for`), and
    /// what lives in it (sharing links, folders they shared) stops working. Nothing in it is touched;
    /// switched back, everything is there again. False (the default): everyone has their own files.
    pub no_member_homes: bool,
    /// The storage quota, in MB, of the own files of everyone who has no quota of their own or of a group
    /// (admins have none); 0 (the default): none.
    #[serde(default)]
    pub home_quota_mb: u64,
    /// Where new users' files are made (homes.rs); the default: Fileflop's own storage.
    pub home_template: crate::homes::Template,
    /// The last "Sync users now" since the start, and whether one runs now (sync.rs).
    #[serde(skip)]
    pub last_sync: Option<fileflop_shared::users::SyncReport>,
    #[serde(skip)]
    pub syncing: bool,
    /// A copy to see what a sign-in would do ("Test sign-in"): no file is moved or removed.
    #[serde(skip)]
    pub trying: bool,
    /// People who are not admins may add external storage of their own (an FTP server, an S3 bucket, an SMB
    /// share), so the server connects where they say. False (the default, and for accounts files of before):
    /// only admins add any; what a member added earlier still works for them, and they may remove it.
    pub members_add_storage: bool,
    /// The languages people can choose (codes; empty, as in accounts files of before: all of them) and the
    /// default one (empty: English). As used: `languages_now` (plan 043).
    pub languages: Vec<String>,
    pub language: String,
    /// Fileflop's own storage (people's files under `homes`, sections without a folder of their own): new
    /// files are encrypted, and with `sealed_own`: encrypted files there are opened. As for a mount.
    pub encrypt_own: bool,
    pub sealed_own: bool,
    /// Every person's own folder, wherever it is kept: one switch for all of them, as for a mount. When the
    /// place around a person's folder encrypts, that folder does too, whatever this says.
    pub encrypt_users: bool,
    pub sealed_users: bool,
    /// Folders people had (they were removed, or have another one now) while `sealed_users` held: encrypted files
    /// may be there, so they go on being opened, encrypted and decrypted with everyone's.
    pub left_homes: Vec<PathBuf>,
    /// Sections and mounts made by the environment (by id) whose encryption was switched on on the control
    /// panel's Encryption page, the environment not saying it: they are made anew at every start, so it is kept here.
    #[serde(default)]
    pub encrypt_places: Vec<String>,
    /// `encrypt_own` is what the environment says at this start (then the page can't change it, and it
    /// isn't written).
    #[serde(skip)]
    pub own_from_env: bool,
    /// The sections and mounts (by id) known to hold encrypted files. A place the environment sets isn't
    /// written here as a place, so this is what remembers it when its `_ENCRYPT` goes: its encrypted files
    /// are still opened and shown under their names, until "Decrypt everything here" finds none left.
    pub sealed_places: Vec<String>,
    /// What the environment sets at this start; never written as it is (`env::for_disk`).
    #[serde(skip)]
    pub env: crate::env::State,
    /// What the last sign-in made one of two accounts, in words for the activity log; taken by who logs it.
    #[serde(skip)]
    pub merged_note: Option<String>,
}

/// A person's folder as the disk knows it, links followed; one that isn't made yet by the folder it will be in.
/// None: that can't be reached either.
pub fn home_on_disk(home: &Path) -> Option<PathBuf> {
    home.canonicalize().ok().or_else(|| Some(home.parent()?.canonicalize().ok()?.join(home.file_name()?)))
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum RootKind {
    Home,
    Section,
    Mount,
    /// A folder of someone else's home, given to this person.
    Shared,
}

/// A folder a person works in: their own, a shared section, a mounted folder, or one given to them.
#[derive(Clone, Debug, PartialEq)]
pub struct Root {
    pub id: String,
    pub name: String,
    pub kind: RootKind,
    pub folder: PathBuf,
    pub writable: bool,
    /// Home and Shared: the user whose home it is in (where its notes and trash are kept). Empty otherwise.
    pub owner: String,
    /// Shared: the owner's name as shown, and the owner's home.
    pub owner_name: String,
    pub owner_home: PathBuf,
}

impl Root {
    fn plain(id: String, name: String, kind: RootKind, folder: PathBuf, writable: bool) -> Root {
        Root { id, name, kind, folder, writable, owner: String::new(), owner_name: String::new(), owner_home: PathBuf::new() }
    }
}

/// A short id nobody can guess or mistake for a path: letters and digits only.
pub fn new_id(prefix: &str) -> String {
    let mut bytes = [0u8; 8];
    let _ = getrandom::fill(&mut bytes);
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    format!("{prefix}{hex}")
}

pub fn hash_password(password: &str) -> Result<String, String> {
    if password.chars().count() < MIN_PASSWORD {
        return Err(format!("A password needs at least {MIN_PASSWORD} characters."));
    }
    let mut salt = [0u8; 16];
    getrandom::fill(&mut salt).map_err(|_| "This computer couldn't make a random number.".to_string())?;
    let salt = SaltString::encode_b64(&salt).map_err(|_| "The password couldn't be stored.".to_string())?;
    Argon2::default().hash_password(password.as_bytes(), &salt).map(|h| h.to_string()).map_err(|_| "The password couldn't be stored.".to_string())
}

#[cfg(test)]
thread_local! {
    /// How many passwords were checked on this thread (the tests count the work per sign-in).
    pub static CHECKED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// A made-up hash with the same work as a real one: checked instead, so every sign-in costs the same.
const DUMMY_HASH: &str = "$argon2id$v=19$m=19456,t=2,p=1$c29tZXNhbHRzb21lc2FsdA$Zm9vYmFyZm9vYmFyZm9vYmFyZm9vYmFyZm9vYmFyZm8";

pub fn password_matches(hash: &str, password: &str) -> bool {
    #[cfg(test)]
    CHECKED.set(CHECKED.get() + 1);
    match PasswordHash::new(hash) {
        Ok(parsed) => Argon2::default().verify_password(password.as_bytes(), &parsed).is_ok(),
        Err(_) => false,
    }
}

/// A sign-in name: 2 to 40 letters, digits, dots, dashes, underscores or @.
pub fn valid_user_name(name: &str) -> Result<String, String> {
    let n = name.trim().to_lowercase();
    let ok = (2..=40).contains(&n.chars().count()) && n.chars().all(|c| c.is_alphanumeric() || matches!(c, '.' | '-' | '_' | '@'));
    if ok {
        Ok(n)
    } else {
        Err("A name to sign in with needs 2 to 40 letters or digits (dots, dashes and @ are fine, spaces are not).".into())
    }
}

/// Where a path really is, with links followed. For something that doesn't exist yet, the nearest
/// folder above it that does exist decides.
pub(crate) fn real(path: &Path) -> PathBuf {
    if let Ok(p) = path.canonicalize() {
        return p;
    }
    match (path.parent(), path.file_name()) {
        (Some(parent), Some(name)) if !parent.as_os_str().is_empty() => real(parent).join(name),
        _ => path.to_path_buf(),
    }
}

fn same_place(a: &Path, b: &Path) -> bool {
    real(a) == real(b)
}

impl Accounts {
    /// The languages people can choose and the default one, as used (`words::settle`).
    pub fn languages_now(&self) -> (Vec<String>, String) {
        fileflop_shared::words::settle(&self.languages, &self.language)
    }

    #[cfg(test)]
    pub fn load() -> Accounts {
        Self::load_checked().unwrap_or_default()
    }

    /// The same, saying so when the accounts are there and can't be read: they are kept encrypted when the
    /// server has a key (sealed.rs), and a server that started as if nobody had an account yet would let the
    /// first visitor make the first admin.
    pub fn load_checked() -> Result<Accounts, String> {
        let Some(path) = crate::store::accounts_path() else { return Ok(Accounts::default()) };
        if std::fs::symlink_metadata(&path).is_err() {
            return Ok(Accounts::default());
        }
        let text = crate::sealed::own_read(&path).map_err(|e| match e {
            crate::sealed::NotOpened::Unreadable => format!("{} can't be read.", path.display()),
            e => format!("The accounts ({}) are encrypted and can't be opened: {} Give the key they were encrypted with ({}).", path.display(), e.sentence(), crate::sealed::KEY_FILE),
        })?;
        serde_json::from_slice(&text).map_err(|e| format!("{} isn't what Fileflop wrote there: {e}", path.display()))
    }

    /// The file holds scrambled passwords and the FTP and provider secrets: only this computer's user may read it.
    /// What the environment sets is not written (`env::for_disk`).
    pub fn save(&self) -> Result<(), String> {
        let path = crate::store::accounts_path().ok_or("There is no place to keep the accounts on this computer.")?;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        let text = serde_json::to_string_pretty(&crate::env::for_disk(self)).map_err(|e| e.to_string())?;
        let text = crate::sealed::own_bytes(&path, text.as_bytes())?;
        let tmp = path.with_extension("json.new");
        {
            let mut options = std::fs::OpenOptions::new();
            options.write(true).create(true).truncate(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600);
            }
            let mut f = options.open(&tmp).map_err(|e| e.to_string())?;
            std::io::Write::write_all(&mut f, &text).map_err(|e| e.to_string())?;
        }
        std::fs::rename(&tmp, &path).map_err(|e| e.to_string())?;
        self.sync_sealed_roots();
        Ok(())
    }

    /// Tells the naming of files (`model::set_sealed_roots`) in which folders encrypted files are known:
    /// Fileflop's own storage, sections, and mounted folders, each when its switch is or was on. Said again at
    /// every save, at the start, and when a network folder is connected. A folder that can't be reached now
    /// is left out until then.
    pub fn sync_sealed_roots(&self) {
        let mut roots = Vec::new();
        if self.sealed_own {
            for dir in [crate::store::homes_dir(), crate::store::sections_dir()] {
                let _ = std::fs::create_dir_all(&dir);
                roots.extend(dir.canonicalize().ok().map(|d| (d, self.encrypt_own)));
            }
        }
        // (A section inside a mounted folder that encrypts is encrypted with it, whatever its own switch says.)
        for s in self.sections.iter().filter(|s| s.sealed) {
            roots.extend(s.folder.canonicalize().ok().map(|d| (d, s.encrypt || self.encrypts_around(&s.folder).is_some())));
        }
        for m in self.mounts.iter().filter(|m| m.sealed && matches!(m.kind, MountKind::Folder | MountKind::Nfs)) {
            roots.extend(m.folder.canonicalize().ok().map(|d| (d, m.encrypt)));
        }
        // (Last: where a person's folder is a place's own folder too, what is worked out for the person holds.)
        if self.sealed_users {
            roots.extend(self.homes().filter_map(|h| home_on_disk(h).map(|d| (d, self.encrypts_home(h)))));
        }
        // (One running server, or one test with its own data folder, replaces only what it said itself.)
        crate::model::set_sealed_roots(crate::sealed::owner(), roots);
    }

    /// A mounted folder (or Fileflop's own storage) that encrypts and holds `folder` inside it: its name.
    pub fn encrypts_around(&self, folder: &Path) -> Option<String> {
        let real = folder.canonicalize().unwrap_or_else(|_| folder.to_path_buf());
        let inside = |base: &Path| base.canonicalize().is_ok_and(|b| real != b && real.starts_with(&b));
        if let Some(m) = self.mounts.iter().find(|m| m.encrypt && matches!(m.kind, MountKind::Folder | MountKind::Nfs) && inside(&m.folder)) {
            return Some(m.name.clone());
        }
        (self.encrypt_own && (inside(&crate::store::homes_dir()) || inside(&crate::store::sections_dir()))).then(|| "Fileflop's own storage".to_string())
    }

    /// The place whose switch encrypts this person's folder along with it (its name): the storage or the
    /// section it is in, or that it is.
    pub fn home_goes_with(&self, home: &Path) -> Option<String> {
        let real = home_on_disk(home).unwrap_or_else(|| home.to_path_buf());
        let held = |base: &Path| base.canonicalize().is_ok_and(|b| real.starts_with(b));
        self.encrypts_around(home)
            .or_else(|| self.mounts.iter().find(|m| m.encrypt && matches!(m.kind, MountKind::Folder | MountKind::Nfs) && held(&m.folder)).map(|m| m.name.clone()))
            .or_else(|| self.sections.iter().find(|s| s.encrypt && held(&s.folder)).map(|s| s.name.clone()))
            .or_else(|| (self.encrypt_own && held(&crate::store::homes_dir())).then(|| "Fileflop's own storage".to_string()))
    }

    /// Every person's own folder, and those left behind that may hold encrypted files.
    pub fn homes(&self) -> impl Iterator<Item = &PathBuf> {
        self.users.iter().map(|u| &u.home).chain(&self.left_homes)
    }

    /// Said before a person is removed or gets another folder: the one of now may hold encrypted files.
    pub fn leaves_home(&mut self, id: &str) {
        let home = self.users.iter().find(|u| u.id == id).map(|u| u.home.clone());
        if let Some(h) = home.filter(|h| self.sealed_users && !self.left_homes.contains(h)) {
            self.left_homes.push(h);
        }
    }

    /// New files in this person's folder are encrypted.
    pub fn encrypts_home(&self, home: &Path) -> bool {
        self.encrypt_users || self.home_goes_with(home).is_some()
    }

    /// The mounted folder that holds `folder` inside it, whatever its switch: its id and name.
    pub fn mount_around(&self, folder: &Path) -> Option<(String, String)> {
        let real = folder.canonicalize().unwrap_or_else(|_| folder.to_path_buf());
        self.mounts.iter().filter(|m| matches!(m.kind, MountKind::Folder | MountKind::Nfs)).find(|m| m.folder.canonicalize().is_ok_and(|b| real != b && real.starts_with(&b))).map(|m| (m.id.clone(), m.name.clone()))
    }

    /// The places of the environment that were switched on on the Encryption page encrypt again (at a start,
    /// after the environment made them anew). What the environment says itself wins.
    pub fn page_switches(&mut self) {
        let on: Vec<String> = self.encrypt_places.iter().filter(|id| self.env.place(id).is_some_and(|p| !p.encrypt_said)).cloned().collect();
        for (id, encrypt, sealed) in self.sections.iter_mut().map(|s| (&s.id, &mut s.encrypt, &mut s.sealed)).chain(self.mounts.iter_mut().map(|m| (&m.id, &mut m.encrypt, &mut m.sealed))) {
            if on.contains(id) {
                (*encrypt, *sealed) = (true, true);
            }
        }
    }

    /// Keeps `sealed_places` and the places' own marks the same (see there). True: something to save.
    pub fn remember_sealed(&mut self) -> bool {
        let mut known = std::mem::take(&mut self.sealed_places);
        let mut changed = false;
        let ids = self.sections.iter_mut().map(|s| (&s.id, &mut s.sealed)).chain(self.mounts.iter_mut().map(|m| (&m.id, &mut m.sealed)));
        for (id, sealed) in ids {
            match (*sealed, known.contains(id)) {
                (true, false) => {
                    known.push(id.clone());
                    changed = true;
                }
                (false, true) => *sealed = true,
                _ => {}
            }
        }
        self.sealed_places = known;
        changed
    }

    /// Is `folder` (of a place) in one of the folders where encrypted files are known, by what is set here?
    pub fn wants_sealing(&self, folder: &Path) -> bool {
        let real = folder.canonicalize().unwrap_or_else(|_| folder.to_path_buf());
        let under = |base: &Path| folder.starts_with(base) || base.canonicalize().is_ok_and(|b| real.starts_with(b));
        (self.sealed_own && (under(&crate::store::homes_dir()) || under(&crate::store::sections_dir())))
            || (self.sealed_users && self.homes().any(|h| under(h)))
            || self.sections.iter().any(|s| s.sealed && under(&s.folder))
            || self.mounts.iter().any(|m| m.sealed && matches!(m.kind, MountKind::Folder | MountKind::Nfs) && under(&m.folder))
    }

    pub fn user(&self, id: &str) -> Option<&User> {
        self.users.iter().find(|u| u.id == id)
    }

    /// Adds a user. The first one is always an admin. `home` None: a folder of its own under `homes`.
    pub fn add_user(&mut self, name: &str, display: &str, password: Option<&str>, role: Role, home: Option<PathBuf>, homes: &Path) -> Result<User, String> {
        let name = valid_user_name(name)?;
        if self.users.iter().any(|u| u.name == name) {
            return Err(format!("There is already someone called \"{name}\"."));
        }
        let password = match password {
            Some(p) if !p.is_empty() => Some(hash_password(p)?),
            _ => None,
        };
        let id = new_id("u");
        let home_given = home.is_some();
        let user = User {
            audit_log: false,
            home: home.unwrap_or_else(|| homes.join(&id)),
            id,
            name,
            display: display.trim().to_string(),
            role: if self.users.is_empty() { Role::Admin } else { role },
            password,
            links: Vec::new(),
            disabled: false,
            email: String::new(),
            company: String::new(),
            note: String::new(),
            made: fileflop_shared::model::now(),
            last_sign_in: 0,
            ends_on: String::new(),
            rights: Rights::default(),
            ending_mailed: String::new(),
            home_in: None,
            told: None,
            waiting: false,
            approved: false,
        };
        self.users.push(user.clone());
        // A new account (not the first admin, not a home given here): where the default for new users says.
        if home_given || self.users.len() == 1 || self.home_template.mount.is_empty() {
            return Ok(user);
        }
        crate::homes::place_new(self, &user.id);
        Ok(self.user(&user.id).cloned().unwrap_or(user))
    }

    /// A person an admin adds by hand. They always get a password: someone who signs in through the
    /// organisation gets their account at their first sign-in there (see `user_for_identity`), because
    /// only then is their id at the provider known.
    pub fn add_person(&mut self, name: &str, display: &str, password: &str, role: Role, homes: &Path) -> Result<User, String> {
        if password.is_empty() {
            return Err("Give this person a password. (People who sign in through your organisation get their account by themselves, the first time they sign in.)".into());
        }
        self.add_user(name, display, Some(password), role, None, homes)
    }

    pub fn set_password(&mut self, id: &str, password: &str) -> Result<(), String> {
        let hash = hash_password(password)?;
        let u = self.users.iter_mut().find(|u| u.id == id).ok_or("That user is gone.")?;
        u.password = Some(hash);
        Ok(())
    }

    /// The user for a name and password. The same answer for a wrong name and a wrong password.
    pub fn check_password(&self, name: &str, password: &str) -> Result<User, String> {
        let wrong = WRONG.to_string();
        let name = name.trim().to_lowercase();
        // Exactly one password check whatever the name, so names can't be told apart by timing: an unknown name,
        // or one without a Fileflop password (only through the directory or the sign-in provider), is checked
        // against a made-up hash.
        let Some(u) = self.users.iter().find(|u| u.name == name) else {
            let _ = password_matches(DUMMY_HASH, password);
            return Err(wrong);
        };
        let right = match &u.password {
            Some(hash) => password_matches(hash, password),
            None => {
                let _ = password_matches(DUMMY_HASH, password);
                false
            }
        };
        if right {
            u.may_come_in().map(|()| u.clone())
        } else {
            Err(wrong)
        }
    }

    /// The user for someone the sign-in provider vouches for: found by provider address and the provider's
    /// own id for the person (never by e-mail, which can change hands). A new person gets an account when allowed.
    /// (The server signs in with `user_for_identity_joined`.)
    #[cfg(test)]
    pub fn user_for_identity(&mut self, identity: &oidc::Identity, homes: &Path) -> Result<User, String> {
        self.user_for_identity_joined(identity, None, homes).map(|(u, _)| u)
    }

    /// Whether the provider is asked for the scope `groups`: not switched off, and groups are wanted (only
    /// certain groups may sign in, or a group of Fileflop is filled at sign-in).
    pub fn groups_scope(&self) -> bool {
        self.provider.groups_scope && (self.provider.maps_access() || !group_names(&self.provider.groups).is_empty() || self.groups.iter().any(|g| g.directory))
    }

    /// Whether this person may sign in through the provider: they are named in the list of people, or their
    /// `groups` claim holds one of the groups (trimmed, whatever the capitals), or neither is set. It gates this way in only:
    /// signing in with a Fileflop password (`check_password`) never asks it.
    fn provider_lets_in(&self, identity: &oidc::Identity) -> Result<(), String> {
        if !self.provider.limited() || listed(&self.provider.users, identity.username.as_deref().unwrap_or_default()) {
            return Ok(());
        }
        let wanted: Vec<String> = group_names(&self.provider.groups).iter().map(|n| n.to_lowercase()).collect();
        let theirs = identity.groups.as_deref().unwrap_or_default();
        if theirs.iter().any(|g| wanted.contains(&g.trim().to_lowercase())) {
            return Ok(());
        }
        Err(NOT_IN_GROUP.into())
    }

    /// The join of the provider with the directory is on: switched on, and both ways in are.
    pub fn join_on(&self) -> bool {
        self.ldap.join_provider && self.ldap.enabled && self.provider.enabled
    }

    /// The claim the provider's ID token is read for, while the join is on; else empty.
    pub fn join_claim(&self) -> String {
        if self.join_on() {
            self.ldap.join_claim.trim().to_string()
        } else {
            String::new()
        }
    }

    /// Whether a sign-in through the provider should ask the directory for an entry to join: the join is on,
    /// the provider sent the claim, and the link needs creating or refreshing. The directory's settings
    /// and the claim's value, to ask it with (without holding the accounts).
    pub fn join_lookup_for(&self, identity: &oidc::Identity) -> Option<(crate::ldap::Settings, String)> {
        // Refresh directory permissions even when an existing link already has a display name.
        let whole = self.user_of_identity(identity).is_some_and(|i| self.users[i].password.is_some() || (self.users[i].has_ldap() && !self.ldap.maps_access() && !no_real_name(&self.users[i])));
        let approved = self.ldap.maps_access() && self.user_of_identity(identity).is_some_and(|i| self.users[i].approved && self.users[i].has_ldap());
        if !self.join_on() || whole || (!approved && self.provider_lets_in(identity).is_err()) {
            return None;
        }
        let value = identity.join_value.as_deref().map(str::trim).filter(|v| !v.is_empty())?;
        Some((self.ldap.clone(), value.to_string()))
    }

    /// The account that has this provider account, if one does.
    fn user_of_identity(&self, identity: &oidc::Identity) -> Option<usize> {
        let issuer = identity.issuer.trim_end_matches('/');
        self.users.iter().position(|u| u.links.iter().any(|l| matches!(l, Linked::Oidc { issuer: i, subject, .. } if i.trim_end_matches('/') == issuer && *subject == identity.subject)))
    }

    /// An account someone may be joined into: it works and has no Fileflop password.
    fn may_join(u: &User) -> bool {
        u.works() && u.password.is_none()
    }

    /// The same as `user_for_identity`, with `entry`: the one entry the directory found for the person's join
    /// claim (`ldap::entry_for_provider`), when the join is on. Someone with an account already, through that entry
    /// or through any other login that remembers the same join value, gets this login added to it; else a new
    /// account (when the provider may make them). True when a join was made.
    /// Someone not in a group that may sign in there (`Provider::groups`) is refused before anything is
    /// found, joined or made.
    pub fn user_for_identity_joined(&mut self, identity: &oidc::Identity, entry: Option<&crate::ldap::Person>, homes: &Path) -> Result<(User, bool), String> {
        let gate = if !self.provider.limited() {
            Gate::Open
        } else if self.provider_lets_in(identity).is_ok() {
            Gate::Named
        } else {
            Gate::Out
        };
        let issuer = identity.issuer.trim_end_matches('/');
        // A full name only when the provider gave one (its name falls back to the e-mail, then the id).
        let full = identity.name.trim();
        let same = |other: &str| full.eq_ignore_ascii_case(other.trim());
        let only_an_address = full.contains('@') && !full.contains(char::is_whitespace);
        let full = if same(&identity.email) || same(&identity.subject) || identity.join_value.as_deref().is_some_and(same) || only_an_address { "" } else { full };
        // The directory's full name for the person, when it was asked: it comes before the provider's.
        let known = entry.filter(|_| self.join_on()).map(|p| p.display.trim().to_string()).filter(|d| !d.is_empty());
        let full = known.as_deref().unwrap_or(full);
        let email = valid_email(&identity.email).unwrap_or_default();
        let join_on = self.join_on();
        // (Refreshed at every sign-in while the join is on; gone when the provider stopped sending it.)
        let join = identity.join_value.as_deref().map(str::trim).filter(|v| !v.is_empty()).map(str::to_string);
        let link = Linked::Oidc { issuer: issuer.to_string(), subject: identity.subject.clone(), join: join.clone().filter(|_| join_on), groups: identity.groups.clone().filter(|_| join_on || self.provider.maps_access()) };
        let is_them = |l: &Linked| matches!(l, Linked::Oidc { issuer: i, subject, .. } if i.trim_end_matches('/') == issuer && *subject == identity.subject);
        let value = join.unwrap_or_default();
        let entry = entry.filter(|_| join_on);
        // The account that holds the directory's entry of this login, if one does.
        let holder = |a: &Accounts| entry.and_then(|p| a.users.iter().position(|u| u.links.iter().any(|l| matches!(l, Linked::Ldap { id, .. } if *id == p.id))));
        let own = self.user_of_identity(identity);
        // Never reuse a linked account's old directory privileges after a failed or ambiguous lookup.
        if join_on && self.ldap.maps_access() {
            for i in own.into_iter().chain(self.joined_by(&value)) {
                let u = &self.users[i];
                if Self::may_join(u) && u.has_ldap() && !entry.is_some_and(|p| u.links.iter().any(|l| matches!(l, Linked::Ldap { id, .. } if *id == p.id))) {
                    return Err("Could not verify the linked directory account.".into());
                }
            }
        }
        match gate {
            // Named or in a group now: whatever of theirs waited for approval comes in.
            Gate::Named => {
                let theirs: Vec<usize> = own.into_iter().chain(holder(self)).chain(self.joined_by(&value)).collect();
                self.welcome(&theirs, &link);
            }
            Gate::Open => {}
            // Neither: only an account an admin approved; else they wait, ask, or are refused as before.
            Gate::Out => match own {
                Some(i) if self.users[i].waiting => return Err(WAITING.into()),
                Some(i) if self.users[i].approved => {}
                Some(_) => return Err(NOT_IN_GROUP.into()),
                // New at the provider, but the join says whose it is: no second account is made for them. Someone
                // who waits (they asked through the directory) still waits; someone an admin approved comes in
                // and is joined below; anyone else is outside the provider's groups, as before.
                None => match holder(self).into_iter().chain(self.joined_by(&value)).next() {
                    Some(h) if self.users[h].waiting => return Err(WAITING.into()),
                    Some(h) if self.users[h].approved => {}
                    Some(_) => return Err(NOT_IN_GROUP.into()),
                    None if self.approval => return Err(self.knock(&identity.name, full, &email, link, homes)),
                    None => return Err(NOT_IN_GROUP.into()),
                },
            },
        }
        let mut joined = false;
        let mut found = own;
        if found.is_none() {
            // A login that is new here: the account of the same person, by the directory's entry or by the value
            // another login of theirs remembers.
            found = match holder(self) {
                Some(h) if Self::may_join(&self.users[h]) => Some(h),
                // Held by an account that is switched off or ended: that person stays out, whichever way they
                // come (a fresh account here would be a way around the switch).
                Some(h) if !self.users[h].works() => {
                    self.users[h].may_come_in()?;
                    return Err(NO_ACCOUNT_YET.into());
                }
                _ => self.joinable(&value)?,
            };
            joined = found.is_some();
            if found.is_none() {
                // (Nothing limited, and the switch on: every new person asks.)
                if self.approval && gate == Gate::Open {
                    return Err(self.knock(&identity.name, full, &email, link, homes));
                }
                if !self.provider.create_accounts {
                    return Err(NO_ACCOUNT_YET.into());
                }
                let name = self.free_name(&identity.name);
                let user = self.add_linked(&name, full, Role::Member, link.clone(), homes)?;
                self.fill_in_new(&user.id, &email);
                found = self.users.iter().position(|u| u.id == user.id);
            } else if let Some(i) = found {
                self.users[i].links.push(link.clone());
            }
        }
        let mut i = found.ok_or("That user is gone.")?;
        self.users[i].may_come_in()?;
        // (Refreshed at every sign-in; gone when the provider stopped sending the value or the join is off. Groups
        // it didn't send this time stay only when no OIDC access mappings depend on them.)
        for l in self.users[i].links.iter_mut().filter(|l| is_them(l)) {
            let before = if let Linked::Oidc { groups, .. } = l { groups.take() } else { None };
            *l = link.clone();
            if let Linked::Oidc { groups, .. } = l {
                *groups = groups.take().or(before.filter(|_| join_on && !self.provider.maps_access()));
            }
        }
        // The directory's entry is joined to their account, and other accounts of the same person (made before
        // the join was on) become one with it.
        if let Some(p) = entry.filter(|_| Self::may_join(&self.users[i])) {
            match holder(self) {
                Some(h) if h != i && Self::may_join(&self.users[h]) => {
                    i = self.made_one(i, h)?;
                    joined = true;
                }
                Some(_) => {}
                None => {
                    self.users[i].links.push(Linked::ldap(&p.id));
                    joined = true;
                }
            }
        }
        let (i, more) = self.made_one_by_value(i, &value);
        joined |= more;
        fill_in(&mut self.users[i], full, &email);
        if let Some(p) = entry {
            directory_tells(&mut self.users[i], p, &identity.name);
        }
        let mut ldap_roles = (None, None);
        if let Some(p) = entry.filter(|_| self.ldap.maps_access()) {
            for l in &mut self.users[i].links {
                if let Linked::Ldap { id, admin, maintainer, auditlog_group, .. } = l {
                    if *id == p.id {
                        *admin = p.admin;
                        *maintainer = p.maintainer;
                        *auditlog_group = p.auditlog_group.clone();
                        ldap_roles = (p.admin, p.maintainer);
                    }
                }
            }
        }
        let groups = if join_on {
            let (groups, admin, maintainer) = self.rights_of_links(i);
            ldap_roles = (ldap_roles.0.and(admin), ldap_roles.1.and(maintainer));
            groups
        } else {
            identity.groups.clone()
        };
        self.apply_roles(i, ldap_roles, true);
        let u = self.users[i].clone();
        if let Some(names) = identity.groups.as_ref().and(groups.as_ref()) {
            self.fill_groups(&u.id, names);
        }
        Ok((u, joined))
    }

    /// The details the directory has of the person this provider login belongs to (`ldap::details_for_provider`):
    /// name, e-mail and company only, no way in and no rights. True when something changed.
    pub fn take_details(&mut self, identity: &oidc::Identity, person: &crate::ldap::Person) -> bool {
        match self.user_of_identity(identity) {
            Some(i) => directory_tells(&mut self.users[i], person, &identity.name),
            None => false,
        }
    }

    /// The e-mail address a provider or the directory handed over, kept with a new account.
    fn fill_in_new(&mut self, id: &str, email: &str) -> Option<User> {
        let u = self.users.iter_mut().find(|u| u.id == id)?;
        u.email = email.to_string();
        Some(u.clone())
    }

    /// Someone who isn't let in asks for access (the switch "Others may ask for access" is on): a waiting
    /// account, a member, with the details the provider or the directory gave and the way in, but no rights
    /// to anything and no folder yet (`add_user` only chooses where it will be). Gives what they are told:
    /// `WAITING`, or `NOT_IN_GROUP` when an admin refused them before or too many wait already.
    fn knock(&mut self, wish: &str, full: &str, email: &str, link: Linked, homes: &Path) -> String {
        if self.refused.iter().any(|r| r.links.iter().any(|l| same_login(l, &link))) || self.waiting_count() >= MOST_WAITING {
            return NOT_IN_GROUP.into();
        }
        let name = self.free_name(wish);
        match self.add_linked(&name, full, Role::Member, link, homes) {
            Ok(user) => {
                if let Some(u) = self.users.iter_mut().find(|u| u.id == user.id) {
                    u.email = email.to_string();
                    u.waiting = true;
                    u.disabled = true;
                }
                WAITING.into()
            }
            Err(e) => e,
        }
    }

    /// The same for someone of the directory: its full name, e-mail and company; never admin and in no group
    /// while waiting (those follow the directory at the first sign-in after approval).
    fn knock_ldap(&mut self, typed: &str, person: &crate::ldap::Person, homes: &Path) -> String {
        let email = valid_email(&person.email).unwrap_or_default();
        let said = self.knock(typed, &person.display, &email, ldap_link(person, self.join_on()), homes);
        if said == WAITING {
            if let Some(u) = self.users.iter_mut().find(|u| u.waiting && u.links.iter().any(|l| matches!(l, Linked::Ldap { id, .. } if *id == person.id))) {
                directory_tells(u, person, "");
            }
        }
        said
    }

    /// Someone is named or in a group now: their accounts (`theirs`) that waited for approval come in, and
    /// they are taken off the list of people refused.
    fn welcome(&mut self, theirs: &[usize], link: &Linked) {
        for &i in theirs {
            if self.users[i].waiting {
                self.users[i].waiting = false;
                self.users[i].disabled = false;
            }
        }
        self.refused.retain(|r| !r.links.iter().any(|l| same_login(l, link)));
    }

    /// The people waiting for approval now.
    pub fn waiting_count(&self) -> usize {
        self.users.iter().filter(|u| u.waiting).count()
    }

    /// An admin approves someone waiting: they come in from now on, in a group or not.
    pub fn approve(&mut self, id: &str) -> Result<User, String> {
        let u = self.users.iter_mut().find(|u| u.id == id && u.waiting).ok_or("That person isn't waiting for approval any more.")?;
        u.waiting = false;
        u.disabled = false;
        u.approved = true;
        Ok(u.clone())
    }

    /// An admin refuses someone waiting: the account goes, and their ways in are remembered so they don't
    /// land on the list again (until `let_ask_again`, or they are named or put in a group).
    pub fn refuse(&mut self, id: &str) -> Result<User, String> {
        let u = self.users.iter().find(|u| u.id == id && u.waiting).cloned().ok_or("That person isn't waiting for approval any more.")?;
        self.remove_user(id)?;
        self.refused.push(Refused { links: u.links.clone(), name: u.name.clone(), display: u.display.clone(), at: fileflop_shared::model::now() });
        if self.refused.len() > MOST_REFUSED {
            let over = self.refused.len() - MOST_REFUSED;
            self.refused.drain(..over);
        }
        Ok(u)
    }

    /// Everyone refused from the list may ask again.
    pub fn let_ask_again(&mut self) {
        self.refused.clear();
    }

    /// A sign-in name nobody has, made from `wish`: "alice", or "alice2" when that is taken.
    fn free_name(&self, wish: &str) -> String {
        let base: String = wish.to_lowercase().chars().filter(|c| c.is_alphanumeric() || matches!(c, '.' | '-' | '_' | '@')).take(36).collect();
        let base = if base.chars().count() < 2 { "user".to_string() } else { base };
        let mut name = base.clone();
        let mut n = 2;
        while self.users.iter().any(|u| u.name == name) {
            name = format!("{base}{n}");
            n += 1;
        }
        name
    }

    /// A new account without a password, that signs in by `link`.
    fn add_linked(&mut self, name: &str, display: &str, role: Role, link: Linked, homes: &Path) -> Result<User, String> {
        let mut user = self.add_user(name, display, None, role, None, homes)?;
        if let Some(u) = self.users.iter_mut().find(|u| u.id == user.id) {
            u.links.push(link.clone());
        }
        user.links.push(link);
        Ok(user)
    }

    /// The user for someone the LDAP directory knows (their password was checked there): found by the
    /// directory's id for the person; else, only when the admin switched it on, by the same sign-in name;
    /// else a new account when allowed, with a free name ("alice2" when "alice" is taken).
    /// With an admin group set, the person's role follows it (but the last admin is never made a member).
    pub fn user_for_ldap(&mut self, typed: &str, person: &crate::ldap::Person, homes: &Path) -> Result<User, String> {
        self.user_for_ldap_joined(typed, person, homes).map(|(u, _)| u)
    }

    /// The accounts of the person the join value `value` stands for, the oldest first: one of their ways in (the
    /// provider set now, or the directory) remembers the same value, whatever the capitals.
    fn joined_by(&self, value: &str) -> Vec<usize> {
        let Some(key) = join_key(value).filter(|_| self.join_on()) else { return Vec::new() };
        let issuer = self.provider.config.issuer.trim().trim_end_matches('/');
        let counts = |l: &Linked| match l {
            Linked::Oidc { issuer: i, .. } => i.trim_end_matches('/') == issuer,
            Linked::Ldap { .. } => true,
        };
        let mut them: Vec<usize> = (0..self.users.len()).filter(|i| self.users[*i].links.iter().any(|l| counts(l) && l.join_key().as_ref() == Some(&key))).collect();
        them.sort_by_key(|i| self.users[*i].made);
        them
    }

    /// The account a login that is new here belongs to, by its join value: the oldest one of that person that
    /// may be joined. An error when their account is switched off or ended (a fresh account would be a way
    /// around that); None when they have none, or only one with a Fileflop password.
    fn joinable(&self, value: &str) -> Result<Option<usize>, String> {
        let them = self.joined_by(value);
        if let Some(i) = them.iter().find(|i| Self::may_join(&self.users[**i])) {
            return Ok(Some(*i));
        }
        match them.iter().find(|i| !self.users[**i].works()) {
            Some(i) => {
                self.users[*i].may_come_in()?;
                Err(NO_ACCOUNT_YET.into())
            }
            None => Ok(None),
        }
    }

    /// The other accounts of the same person (by the join value) become one with account `i`; gives where the
    /// one account is now, and whether any was. One that can't be (its files can't be moved) stays as it is:
    /// the sign-in goes on, and it is tried again at the next.
    fn made_one_by_value(&mut self, i: usize, value: &str) -> (usize, bool) {
        let (mut i, mut any) = (i, false);
        while Self::may_join(&self.users[i]) {
            let Some(other) = self.joined_by(value).into_iter().find(|o| *o != i && Self::may_join(&self.users[*o])) else { break };
            match self.made_one(i, other) {
                Ok(kept) => (i, any) = (kept, true),
                Err(e) => {
                    eprintln!("fileflop: two accounts of one person couldn't be made one: {e}");
                    break;
                }
            }
        }
        (i, any)
    }

    /// What all the logins of account `i` say together, while the join is on: the groups of each, and admin
    /// when one of them is in the admin group (each as it was at that login's last sign-in).
    fn rights_of_links(&self, i: usize) -> (Option<Vec<String>>, Option<bool>, Option<bool>) {
        let mut maintainer = None;
        let (mut groups, mut admin): (Option<Vec<String>>, Option<bool>) = (None, None);
        for l in &self.users[i].links {
            let (Linked::Oidc { groups: g, .. } | Linked::Ldap { groups: g, .. }) = l;
            if let Some(g) = g {
                groups.get_or_insert_default().extend(g.iter().cloned());
            }
            if let Linked::Ldap { admin: Some(a), .. } = l {
                admin = Some(admin.unwrap_or(false) || *a);
            }
            if let Linked::Ldap { maintainer: Some(m), .. } = l {
                maintainer = Some(maintainer.unwrap_or(false) || *m);
            }
        }
        (groups, admin, maintainer)
    }

    /// Two accounts of one person, `a` and `b`, become one: the one made first is kept (with both ways in, the
    /// groups and personal mounts of both, and admin when either was), the other is removed. The other's
    /// files go into a folder "From <its name>" in the kept home. Sharing with others and API keys of the
    /// removed account end with it, as when a person is removed. Gives where the kept account is now.
    fn made_one(&mut self, a: usize, b: usize) -> Result<usize, String> {
        let first = |u: &User| if u.made == 0 { u64::MIN } else { u.made };
        let (keep, gone) = if first(&self.users[b]) < first(&self.users[a]) { (b, a) } else { (a, b) };
        let (kept, other) = (self.users[keep].clone(), self.users[gone].clone());
        // The files first: when they can't be moved, nothing is changed.
        let mut moved = String::new();
        let has_files = !self.trying && std::fs::read_dir(&other.home).map(|mut d| d.next().is_some()).unwrap_or(false);
        // Files in a mounted source (homes.rs) stay where they are: they may be another disk, read by other software too.
        let elsewhere = [&kept, &other].iter().any(|u| u.home_in.as_ref().is_some_and(|h| !h.mount.is_empty()));
        if has_files && elsewhere {
            moved = format!("; its files stay in {}", crate::homes::shown(self, other.home_in.as_ref()));
        } else if has_files {
            std::fs::create_dir_all(&kept.home).map_err(|e| format!("The home folder can't be made: {e}"))?;
            let mut name = format!("From {}", other.name);
            let mut n = 2;
            while kept.home.join(&name).exists() {
                name = format!("From {} {n}", other.name);
                n += 1;
            }
            std::fs::rename(&other.home, kept.home.join(&name)).map_err(|e| format!("The files of the second account can't be moved: {e}"))?;
            moved = format!("; its files are in the folder \"{name}\"");
        } else if !elsewhere && !self.trying {
            let _ = std::fs::remove_dir(&other.home);
        }
        self.users[keep].links.extend(other.links.iter().cloned());
        if no_real_name(&self.users[keep]) && !no_real_name(&other) {
            self.users[keep].display = other.display.clone();
        }
        self.users[keep].audit_log |= other.audit_log;
        if other.role == Role::Admin || self.users[keep].role == Role::Member {
            self.users[keep].role = other.role;
        }
        for g in &mut self.groups {
            if g.members.iter().any(|m| *m == other.id) && !g.members.iter().any(|m| *m == kept.id) {
                g.members.push(kept.id.clone());
            }
            g.members.retain(|m| *m != other.id);
        }
        for m in &mut self.mounts {
            if !m.everyone && m.owner == other.id {
                m.owner = kept.id.clone();
            }
        }
        self.shares.retain(|s| s.owner != other.id && !s.given_to(&other.id));
        self.pad_shares.retain(|s| s.owner != other.id && !matches!(&s.to, Receiver::Person { id } if *id == other.id));
        self.collection_shares.retain(|s| s.owner != other.id && !matches!(&s.to, Receiver::Person { id } if *id == other.id));
        for s in &mut self.collection_shares {
            s.left.retain(|l| *l != other.id);
        }
        self.keys.retain(|k| k.owner != other.id);
        self.leaves_home(&other.id);
        self.users.retain(|u| u.id != other.id);
        let note = format!("The account \"{}\" was the same person and was made one with this one{moved}", other.name);
        self.merged_note = Some(self.merged_note.take().map(|n| format!("{n}. {note}")).unwrap_or(note));
        self.users.iter().position(|u| u.id == kept.id).ok_or_else(|| "That user is gone.".to_string())
    }

    /// Joining by the same sign-in name, when the admin switched it on: an account without a directory link yet
    /// and without a Fileflop password (one with a password of its own, an admin's above all, is never handed
    /// to a directory entry by its name; it can be linked by hand).
    fn join_by_name(&mut self, typed: &str, person: &crate::ldap::Person) -> Result<Option<usize>, String> {
        if !self.ldap.join_by_name {
            return Ok(None);
        }
        // (Never one waiting for approval: its name may have been chosen by whoever asked.)
        let i = self.users.iter().position(|u| u.name == typed && !u.has_ldap() && u.password.is_none() && !u.waiting);
        if let Some(i) = i {
            self.users[i].may_come_in()?;
            self.users[i].links.push(Linked::ldap(&person.id));
        }
        Ok(i)
    }

    /// The same as `user_for_ldap`; true when the person was joined into an account of the provider
    /// (`joinable_by_provider`, tried before joining by name).
    pub fn user_for_ldap_joined(&mut self, typed: &str, person: &crate::ldap::Person, homes: &Path) -> Result<(User, bool), String> {
        self.user_for_ldap_asking(typed, person, true, homes)
    }

    /// The same, for someone whose password the directory found right; `member`: whether they are one of the
    /// people or groups that may sign in (`ldap::check_password`). Someone who isn't comes in only with an
    /// account an admin approved, or asks for access while the switch is on (`knock`).
    pub fn user_for_ldap_asking(&mut self, typed: &str, person: &crate::ldap::Person, member: bool, homes: &Path) -> Result<(User, bool), String> {
        let typed = typed.trim().to_lowercase();
        let is_them = |l: &Linked| matches!(l, Linked::Ldap { id, .. } if *id == person.id);
        let gate = if !self.ldap.limited() {
            Gate::Open
        } else if member {
            Gate::Named
        } else {
            Gate::Out
        };
        let own = self.users.iter().position(|u| u.links.iter().any(is_them));
        match gate {
            Gate::Named => {
                // (Not an account of the same sign-in name: someone else may have chosen that name at the provider.)
                let theirs: Vec<usize> = own.into_iter().chain(self.joined_by(&person.join_value)).collect();
                self.welcome(&theirs, &Linked::ldap(&person.id));
            }
            Gate::Open => {}
            Gate::Out => match own {
                Some(i) if self.users[i].waiting => return Err(WAITING.into()),
                Some(i) if self.users[i].approved => {}
                Some(_) => return Err(NOT_IN_GROUP.into()),
                None if self.approval => return Err(self.knock_ldap(&typed, person, homes)),
                None => return Err(NOT_IN_GROUP.into()),
            },
        }
        let mut joined = false;
        let found = match own {
            Some(i) => Some(i),
            None => match self.joinable(&person.join_value)? {
                Some(i) => {
                    self.users[i].links.push(Linked::ldap(&person.id));
                    joined = true;
                    Some(i)
                }
                None => self.join_by_name(&typed, person)?,
            },
        };
        if let Some(i) = found {
            self.users[i].may_come_in()?;
            let on = self.join_on();
            for l in self.users[i].links.iter_mut().filter(|l| is_them(l)) {
                *l = ldap_link(person, on);
            }
            // (Other accounts they have, made before the join was on, become one with it.)
            let (i, more) = self.made_one_by_value(i, &person.join_value);
            joined |= more;
            directory_tells(&mut self.users[i], person, "");
            let (groups, admin, maintainer) = if on { self.rights_of_links(i) } else { (person.groups.clone(), person.admin, person.maintainer) };
            self.apply_roles(i, (person.admin.and(admin), person.maintainer.and(maintainer)), on && self.users[i].has_oidc());
            let u = self.users[i].clone();
            if let Some(names) = person.groups.as_ref().and(groups.as_ref()) {
                self.fill_groups(&u.id, names);
            }
            return Ok((u, joined));
        }
        if self.approval && gate == Gate::Open {
            return Err(self.knock_ldap(&typed, person, homes));
        }
        if !self.ldap.create_accounts {
            return Err(NO_ACCOUNT_YET.into());
        }
        Ok((self.new_ldap_account(&typed, person, homes)?, false))
    }

    /// The account someone of the directory gets at their first sign-in (and from "Sync users now"): a free
    /// name made from the typed one, the directory's full name, e-mail, admin when in the admin group, its
    /// groups, and the directory's way in (by its id, which a later sign-in, or the join with the provider, finds).
    pub fn new_ldap_account(&mut self, typed: &str, person: &crate::ldap::Person, homes: &Path) -> Result<User, String> {
        let email = valid_email(&person.email).unwrap_or_default();
        let name = self.free_name(&typed.trim().to_lowercase());
        let role = directory_role(Role::Member, person.admin, person.maintainer);
        let user = self.add_linked(&name, &person.display, role, ldap_link(person, self.join_on()), homes)?;
        if let Some(names) = &person.groups {
            self.fill_groups(&user.id, names);
        }
        self.fill_in_new(&user.id, &email);
        if let Some(u) = self.users.iter_mut().find(|u| u.id == user.id) {
            directory_tells(u, person, "");
        }
        Ok(self.user(&user.id).cloned().unwrap_or(user))
    }

    /// The account this person of the directory would sign in to now, without changing anything: the one
    /// with their directory way in, or one a sign-in would join them into (the provider's, or by name).
    pub fn ldap_account_of(&self, typed: &str, person: &crate::ldap::Person) -> Option<usize> {
        let typed = typed.trim().to_lowercase();
        self.users
            .iter()
            .position(|u| u.links.iter().any(|l| matches!(l, Linked::Ldap { id, .. } if *id == person.id)))
            .or_else(|| self.joined_by(&person.join_value).first().copied())
            .or_else(|| if self.ldap.join_by_name { self.users.iter().position(|u| u.name == typed && !u.has_ldap() && !u.waiting) } else { None })
    }

    /// Links an account to a person of the directory by hand (an admin found them there).
    pub fn link_ldap(&mut self, user_id: &str, person: &crate::ldap::Person) -> Result<(), String> {
        if let Some(other) = self.users.iter().find(|u| u.id != user_id && u.links.iter().any(|l| matches!(l, Linked::Ldap { id, .. } if *id == person.id))) {
            return Err(format!("That person of the directory already signs in as \"{}\". Unlink them there first.", other.name));
        }
        let u = self.users.iter_mut().find(|u| u.id == user_id).ok_or("That user is gone.")?;
        u.links.retain(|l| !matches!(l, Linked::Ldap { .. }));
        u.links.push(Linked::ldap(&person.id));
        Ok(())
    }

    /// Takes away a way in: the directory (`ldap`) or the OpenID Connect provider.
    pub fn unlink(&mut self, user_id: &str, ldap: bool) -> Result<(), String> {
        let u = self.users.iter_mut().find(|u| u.id == user_id).ok_or("That user is gone.")?;
        u.links.retain(|l| matches!(l, Linked::Ldap { .. }) != ldap);
        Ok(())
    }

    /// Each configured mapping controls its own role. Either provider may grant it.
    fn apply_roles(&mut self, i: usize, ldap: (Option<bool>, Option<bool>), oidc: bool) {
        let u = &self.users[i];
        let mapped = |directory: Option<bool>, group: &str| {
            if oidc && !group.is_empty() {
                Some(directory == Some(true) || self.provider.in_claim(u, group))
            } else {
                directory
            }
        };
        let role = directory_role(u.role, mapped(ldap.0, &self.provider.admin_group), mapped(ldap.1, &self.provider.maintainer_group));
        if !u.is_full_admin() || self.keeps_an_admin(&u.id).is_ok() {
            self.users[i].role = role;
        }
    }

    /// Removing or switching off or demoting must leave at least one working admin.
    fn keeps_an_admin(&self, without: &str) -> Result<(), String> {
        if self.users.iter().any(|u| u.id != without && u.is_full_admin() && u.works()) {
            Ok(())
        } else {
            Err("There must always be one admin left.".into())
        }
    }

    pub fn remove_user(&mut self, id: &str) -> Result<(), String> {
        self.keeps_an_admin(id)?;
        self.leaves_home(id);
        self.users.retain(|u| u.id != id);
        self.mounts.retain(|m| m.everyone || m.owner != id);
        // What they gave and what they were given ends with them.
        self.shares.retain(|s| s.owner != id && !s.given_to(id));
        self.pad_shares.retain(|s| s.owner != id && !matches!(&s.to, Receiver::Person { id: to } if to == id));
        self.collection_shares.retain(|s| s.owner != id && !matches!(&s.to, Receiver::Person { id: to } if to == id));
        for s in &mut self.collection_shares {
            s.left.retain(|l| l != id);
        }
        for g in &mut self.groups {
            g.members.retain(|m| m != id);
        }
        self.keys.retain(|k| k.owner != id);
        Ok(())
    }

    pub fn change_role(&mut self, actor: &User, id: &str, role: Role) -> Result<(), String> {
        if actor.id == id && role == Role::Admin && !self.user(id).is_some_and(User::is_full_admin) {
            return Err("You can't make yourself an admin.".into());
        }
        self.set_role(id, role)
    }

    pub fn set_role(&mut self, id: &str, role: Role) -> Result<(), String> {
        if role != Role::Admin {
            self.keeps_an_admin(id)?;
        }
        if let Some(u) = self.users.iter_mut().find(|u| u.id == id) {
            u.role = role;
        }
        Ok(())
    }

    pub fn set_disabled(&mut self, id: &str, disabled: bool) -> Result<(), String> {
        if self.user(id).is_some_and(|u| u.waiting) {
            return Err("This person waits for approval. Approve or refuse them first.".into());
        }
        if disabled {
            self.keeps_an_admin(id)?;
        }
        if let Some(u) = self.users.iter_mut().find(|u| u.id == id) {
            u.disabled = disabled;
        }
        Ok(())
    }

    /// The details of a person an admin changes in the person's form. A last day already gone must leave
    /// a working admin, as switching off does.
    pub fn set_details(&mut self, id: &str, d: Details) -> Result<(), String> {
        let ends_on = valid_day(&d.ends_on)?;
        let email = valid_email(&d.email)?;
        let short = |t: &str, most: usize, what: &str| -> Result<String, String> {
            let t = t.trim();
            if t.chars().count() > most {
                Err(format!("{what} can be at most {most} characters long."))
            } else {
                Ok(t.to_string())
            }
        };
        let display = short(&d.display, 100, "A full name")?;
        let company = short(&d.company, 100, "A company")?;
        let note = short(&d.note, 2000, "A note")?;
        let mut changed = self.users.iter().find(|u| u.id == id).ok_or("That user is gone.")?.clone();
        changed.ends_on = ends_on.clone();
        if changed.ended() {
            self.keeps_an_admin(id)?;
        }
        let u = self.users.iter_mut().find(|u| u.id == id).ok_or("That user is gone.")?;
        u.display = display;
        u.email = email;
        u.company = company;
        u.note = note;
        u.ends_on = ends_on;
        Ok(())
    }

    /// The person just came in, by any way in.
    pub fn signed_in_now(&mut self, id: &str) {
        if let Some(u) = self.users.iter_mut().find(|u| u.id == id) {
            u.last_sign_in = fileflop_shared::model::now();
        }
    }

    /// The folders this person works in, in the order the side list shows them: their own first,
    /// then the shared sections, then the folder mounts they may see. (FTP, S3 and SMB mounts: `remote_mounts_for`.)
    /// Without their own files (`has_home`), the home is left out: no request reaches it.
    pub fn roots_for(&self, user: &User) -> Vec<Root> {
        let mut roots = Vec::new();
        if self.has_home(user) {
            let mut home = Root::plain(format!("home-{}", user.id), "My files".into(), RootKind::Home, user.home.clone(), true);
            home.owner = user.id.clone();
            home.owner_home = user.home.clone();
            roots.push(home);
        }
        for s in &self.sections {
            if let Some(writable) = self.section_for(s, user) {
                roots.push(Root::plain(s.id.clone(), s.name.clone(), RootKind::Section, s.folder.clone(), writable));
            }
        }
        for m in self.mounts.iter().filter(|m| !m.kind.is_remote()) {
            if let Some(writable) = self.mount_for(m, user) {
                roots.push(Root::plain(m.id.clone(), m.name.clone(), RootKind::Mount, m.folder.clone(), writable));
            }
        }
        roots.extend(self.shared_with(user));
        roots
    }

    /// Whether this person has their own files ("My files") now: admins always; others unless an admin
    /// switched that off for everyone who is not an admin (as the accounts have them now).
    pub fn has_home(&self, user: &User) -> bool {
        !self.no_member_homes || self.user(&user.id).unwrap_or(user).is_admin()
    }

    /// Whether the place `root` of this person is only away while own files are switched off: their own
    /// home, or a share (reaching them) from someone who has no own files now. What is kept of it (in a
    /// collection, say) is then kept, not tidied away.
    pub fn home_put_aside(&self, user: &User, root: &str) -> bool {
        if root == format!("home-{}", user.id) {
            return !self.has_home(user);
        }
        self.shares.iter().any(|s| s.id == root && self.reaches(s, &user.id) && self.user(&s.owner).is_some_and(|o| !self.has_home(o)))
    }

    /// Whether this person sees a section, and if so whether they may change it: admins always (and may);
    /// for everyone, as the section says; else only members of its groups, changing when one of their
    /// groups may.
    pub fn section_for(&self, s: &Section, user: &User) -> Option<bool> {
        if user.is_full_admin() {
            return Some(true);
        }
        if s.everyone {
            return Some(s.writable);
        }
        let mine: Vec<bool> = s.groups.iter().filter(|sg| self.in_group(&sg.id, &user.id)).map(|sg| sg.writable).collect();
        if mine.is_empty() {
            None
        } else {
            Some(mine.contains(&true))
        }
    }

    /// Whether this person sees a mount, and if so whether they may change it. For everyone, and of one
    /// person (only they see it): as the mount says, for admins too. For groups, as a section for groups
    /// is: admins always (and may change); else only members of its groups, changing when one of their
    /// groups may. Every way to a mount (folder, network folder, FTP) asks this.
    pub fn mount_for(&self, m: &Mount, user: &User) -> Option<bool> {
        if m.everyone {
            return Some(m.writable);
        }
        if !m.owner.is_empty() {
            return (m.owner == user.id).then_some(m.writable);
        }
        if user.is_admin() {
            return Some(true);
        }
        let mine: Vec<bool> = m.groups.iter().filter(|g| self.in_group(&g.id, &user.id)).map(|g| g.writable).collect();
        if mine.is_empty() {
            None
        } else {
            Some(mine.contains(&true))
        }
    }

    pub fn group(&self, id: &str) -> Option<&Group> {
        self.groups.iter().find(|g| g.id == id)
    }

    /// The audit log is an independent grant, never implied by panel access.
    pub fn may_read_audit_log(&self, id: &str) -> bool {
        self.user(id).is_some_and(|u| {
            u.is_full_admin() || u.audit_log
                || self.provider.in_claim(u, &self.provider.auditlog_group)
                || u.links.iter().any(|l| matches!(l, Linked::Ldap { auditlog_group: Some(g), .. } if !g.is_empty() && *g == self.ldap.auditlog_group))
                || self.groups.iter().any(|g| g.audit_log && g.members.iter().any(|m| m == id))
        })
    }

    pub fn in_group(&self, group: &str, user: &str) -> bool {
        self.group(group).map(|g| g.members.iter().any(|m| m == user)).unwrap_or(false)
    }

    /// Whether a share reaches this person: given to them, or to a group they are in now.
    pub fn reaches(&self, s: &Share, user: &str) -> bool {
        match &s.to {
            Receiver::Person { id } => id == user,
            Receiver::Group { id } => self.in_group(id, user),
        }
    }

    /// The people a share reaches now (for telling them their places changed).
    pub fn receivers(&self, s: &Share) -> Vec<String> {
        match &s.to {
            Receiver::Person { id } => vec![id.clone()],
            Receiver::Group { id } => self.group(id).map(|g| g.members.clone()).unwrap_or_default(),
        }
    }

    /// Who a share was given to, in words: a sign-in name, or the group's name.
    pub fn receiver_name(&self, s: &Share) -> String {
        match &s.to {
            Receiver::Person { id } => self.user(id).map(|u| u.name.clone()).unwrap_or_default(),
            Receiver::Group { id } => self.group(id).map(|g| format!("the group \"{}\"", g.name)).unwrap_or_default(),
        }
    }

    /// What this person may do now. Admins: everything, no space limit. Others: a right is off when it is
    /// switched off for them or for any group they are in; the smallest space limit set counts.
    pub fn rights_of(&self, user: &str) -> Rights {
        let Some(u) = self.user(user) else { return Rights { upload: false, download: false, links: false, share: false, pad: false, empty_trash: false, space_mb: 0 } };
        if u.is_admin() {
            return Rights::default();
        }
        self.groups.iter().filter(|g| g.members.iter().any(|m| m == user)).fold(u.rights.clone(), |r, g| r.and(&g.rights))
    }

    /// The most this person's own files may hold, in MB; 0: no quota. Their own or their groups' (the smallest),
    /// else the quota for everyone's own files. Admins: none.
    pub fn space_of(&self, user: &str) -> u64 {
        if self.user(user).is_none_or(|u| u.is_admin()) {
            return 0;
        }
        match self.rights_of(user).space_mb {
            0 => self.home_quota_mb,
            mb => mb,
        }
    }

    /// A group name as typed: 1 to 60 characters, not taken by another group (whatever the capitals).
    fn group_name(&self, name: &str, not: &str) -> Result<String, String> {
        let n = name.trim();
        if n.is_empty() || n.chars().count() > 60 || n.chars().any(|c| c.is_control()) {
            return Err("A group's name needs 1 to 60 characters.".into());
        }
        if self.groups.iter().any(|g| g.id != not && g.name.to_lowercase() == n.to_lowercase()) {
            return Err(format!("There is already a group called \"{n}\"."));
        }
        Ok(n.to_string())
    }

    pub fn add_group(&mut self, name: &str) -> Result<Group, String> {
        let name = self.group_name(name, "")?;
        let g = Group { audit_log: false, id: new_id("g"), name, members: Vec::new(), directory: false, rights: Rights::default() };
        self.groups.push(g.clone());
        Ok(g)
    }

    pub fn rename_group(&mut self, id: &str, name: &str) -> Result<(), String> {
        let name = self.group_name(name, id)?;
        let g = self.groups.iter_mut().find(|g| g.id == id).ok_or("That group is gone.")?;
        g.name = name;
        Ok(())
    }

    /// Removes a group, and with it what it was given: its place in sections and mounts (one only for
    /// groups stays only for the groups left, never for everyone) and the shares given to it. Returns the people
    /// who were in it.
    pub fn remove_group(&mut self, id: &str) -> Result<Vec<String>, String> {
        let i = self.groups.iter().position(|g| g.id == id).ok_or("That group is gone.")?;
        let g = self.groups.remove(i);
        for s in &mut self.sections {
            s.groups.retain(|sg| sg.id != id);
        }
        for m in &mut self.mounts {
            m.groups.retain(|mg| mg.id != id);
        }
        self.shares.retain(|s| !s.given_to_group(id));
        self.pad_shares.retain(|s| !matches!(&s.to, Receiver::Group { id: g } if g == id));
        self.collection_shares.retain(|s| !matches!(&s.to, Receiver::Group { id: g } if g == id));
        Ok(g.members)
    }

    /// Who is in a group: only people there are, each once.
    pub fn set_members(&mut self, id: &str, members: &[String]) -> Result<(), String> {
        let mut kept: Vec<String> = Vec::new();
        for m in members {
            match self.user(m) {
                None => return Err("Someone you chose is gone.".into()),
                // (Not offered: they are in no group until an admin approves them.)
                Some(u) if u.waiting && !self.groups.iter().any(|g| g.id == id && g.members.contains(m)) => return Err("Someone you chose waits for approval. Approve them on the Users page first.".into()),
                Some(_) => {}
            }
            if !kept.contains(m) {
                kept.push(m.clone());
            }
        }
        let g = self.groups.iter_mut().find(|g| g.id == id).ok_or("That group is gone.")?;
        g.members = kept;
        Ok(())
    }

    /// The groups the directory or the provider says a person is in, by name: they join the groups filled
    /// that way whose name is among `names` (whatever the capitals), and leave the others filled that way.
    /// Groups made by hand are left alone. Returns whether anything changed.
    pub fn fill_groups(&mut self, user: &str, names: &[String]) -> bool {
        let names: Vec<String> = names.iter().map(|n| n.trim().to_lowercase()).collect();
        let mut changed = false;
        for g in self.groups.iter_mut().filter(|g| g.directory) {
            let should = names.contains(&g.name.to_lowercase());
            let is = g.members.iter().any(|m| m == user);
            if should && !is {
                g.members.push(user.to_string());
                changed = true;
            } else if !should && is {
                g.members.retain(|m| m != user);
                changed = true;
            }
        }
        changed
    }

    /// The folders other people gave this person (or a group they are in), while both of them may use
    /// Fileflop. A folder given both ways is listed once, to change when either way allows it. The folder is
    /// where the share's path is now; `api::place` checks that it is really inside the owner's home.
    fn shared_with(&self, user: &User) -> Vec<Root> {
        // (As the accounts have them now, not as the caller last saw them.)
        if !self.user(&user.id).map(|u| u.works()).unwrap_or(false) {
            return Vec::new();
        }
        let mut out: Vec<Root> = Vec::new();
        let mut seen: Vec<(String, String)> = Vec::new();
        for s in self.shares.iter().filter(|s| self.reaches(s, &user.id) && s.owner != user.id && !s.path.is_empty()) {
            // (A folder of someone who has no own files now is not given while that lasts.)
            let Some(owner) = self.user(&s.owner).filter(|o| o.works() && self.has_home(o)) else { continue };
            let key = (s.owner.clone(), s.path.clone());
            if let Some(i) = seen.iter().position(|k| *k == key) {
                if s.writable && !out[i].writable {
                    out[i].writable = true;
                    out[i].id = s.id.clone();
                }
                continue;
            }
            seen.push(key);
            let name = s.path.rsplit('/').next().unwrap_or(&s.path).to_string();
            out.push(Root {
                id: s.id.clone(),
                name,
                kind: RootKind::Shared,
                folder: crate::model::abs(&owner.home, &s.path),
                writable: s.writable,
                owner: owner.id.clone(),
                owner_name: owner.shown_name().to_string(),
                owner_home: owner.home.clone(),
            });
        }
        out
    }

    /// Gives `path` (inside the owner's home) to someone; giving it again to the same person only changes
    /// look or change. Returns the share.
    pub fn give(&mut self, owner: &str, path: &str, to: &str, writable: bool) -> Result<Share, String> {
        if path.is_empty() || path.split('/').any(|p| p.is_empty() || p == "." || p == ".." || p == crate::model::OWN_DIR) {
            return Err("Share a folder inside your files.".into());
        }
        if owner == to {
            return Err("That is you.".into());
        }
        if !self.user(to).map(|u| u.works()).unwrap_or(false) {
            return Err("That person can't use Fileflop now.".into());
        }
        if let Some(s) = self.shares.iter_mut().find(|s| s.owner == owner && s.path == path && s.given_to(to)) {
            s.writable = writable;
            return Ok(s.clone());
        }
        let s = Share { id: new_id("p"), owner: owner.to_string(), path: path.to_string(), to: Receiver::Person { id: to.to_string() }, writable, made: fileflop_shared::model::now() };
        self.shares.push(s.clone());
        Ok(s)
    }

    /// Gives `path` (inside the owner's home) to everyone in a group; giving it again to the same group
    /// only changes look or change.
    pub fn give_group(&mut self, owner: &str, path: &str, group: &str, writable: bool) -> Result<Share, String> {
        if path.is_empty() || path.split('/').any(|p| p.is_empty() || p == "." || p == ".." || p == crate::model::OWN_DIR) {
            return Err("Share a folder inside your files.".into());
        }
        if self.group(group).is_none() {
            return Err("That group is gone.".into());
        }
        if let Some(s) = self.shares.iter_mut().find(|s| s.owner == owner && s.path == path && s.given_to_group(group)) {
            s.writable = writable;
            return Ok(s.clone());
        }
        let s = Share { id: new_id("p"), owner: owner.to_string(), path: path.to_string(), to: Receiver::Group { id: group.to_string() }, writable, made: fileflop_shared::model::now() };
        self.shares.push(s.clone());
        Ok(s)
    }

    /// Ends a share the owner gave; the share as it was.
    pub fn end_share(&mut self, owner: &str, id: &str) -> Option<Share> {
        let i = self.shares.iter().position(|s| s.id == id && s.owner == owner)?;
        Some(self.shares.remove(i))
    }

    /// A folder of the owner's home got a new place (`from` and `to` inside the home): shares of it, and of
    /// folders inside it, follow. Returns the shares that changed.
    pub fn shares_moved(&mut self, owner: &str, from: &str, to: &str) -> Vec<Share> {
        let mut changed = Vec::new();
        if from.is_empty() || from == to {
            return changed;
        }
        for s in self.shares.iter_mut().filter(|s| s.owner == owner && at_or_under(&s.path, from)) {
            s.path = format!("{to}{}", &s.path[from.len()..]);
            changed.push(s.clone());
        }
        changed
    }

    /// A folder of the owner's home went to the trash or is gone: shares of it, and of folders inside it,
    /// end. (They don't come back with it: the owner shares it again.) Returns the ended shares.
    pub fn shares_removed(&mut self, owner: &str, rel: &str) -> Vec<Share> {
        let (gone, kept): (Vec<Share>, Vec<Share>) = std::mem::take(&mut self.shares).into_iter().partition(|s| s.owner == owner && (rel.is_empty() || at_or_under(&s.path, rel)));
        self.shares = kept;
        gone
    }

    /// The FTP, S3 and SMB mounts this person sees, each with `writable` as it is for them (`mount_for`).
    pub fn remote_mounts_for(&self, user: &User) -> Vec<Mount> {
        self.mounts
            .iter()
            .filter(|m| m.kind.is_remote())
            .filter_map(|m| {
                let writable = self.mount_for(m, user)?;
                let mut m = Mount { writable, ..m.clone() };
                // Storage a member added connects only outside this network (remote.rs); an admin's, or the
                // environment's, anywhere. (By the owner's role now: made an admin, it is an admin's.)
                let outside_only = !m.owner.is_empty() && !self.user(&m.owner).is_some_and(|u| u.is_admin());
                (m.ftp.outside_only, m.s3.outside_only, m.smb.outside_only) = (outside_only, outside_only, outside_only);
                Some(m)
            })
            .collect()
    }

    /// A new section or mount may not be someone's home, or sit inside or around one, or repeat another.
    pub fn folder_is_free(&self, folder: &Path) -> Result<(), String> {
        self.folder_is_free_for(folder, "")
    }

    /// The same for the mount `mount` (made again at a start by the environment): the homes that were put in
    /// that very mount (homes.rs) may be inside it.
    pub fn folder_is_free_for(&self, folder: &Path, mount: &str) -> Result<(), String> {
        let f = real(folder);
        let placed_in_it = |u: &User| !mount.is_empty() && u.home_in.as_ref().is_some_and(|h| h.mount == mount);
        for u in self.users.iter().filter(|u| !placed_in_it(u)) {
            let h = real(&u.home);
            if f.starts_with(&h) || h.starts_with(&f) {
                return Err(format!("That folder holds {}'s own files (or lies inside them).", u.shown_name()));
            }
        }
        if self.sections.iter().any(|s| same_place(&s.folder, folder)) || self.mounts.iter().any(|m| !m.kind.is_remote() && same_place(&m.folder, folder)) {
            return Err("That folder is already shared or mounted.".into());
        }
        Ok(())
    }
}
