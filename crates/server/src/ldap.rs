//! Sign-in through an LDAP directory: the settings, and checking a name and password there.
//!
//! The usual way, "search, then bind": Fileflop connects with TLS (`ldaps://`, or StartTLS on
//! `ldap://`), signs in as its service account, looks the person up under the base with the admin's
//! filter (the typed name escaped, RFC 4515), and needs exactly one entry. Then it signs in as that
//! entry with the typed password. That password is used for that one step and dropped: it is never
//! kept, written down or logged. Every step has a time limit.
//!
//! Errors are plain sentences made here, never the library's text, so no password or reply of the
//! directory ends up on the page or in a log.

use ldap3::{LdapConn, LdapConnSettings, LdapError, Scope, SearchEntry, SearchOptions};
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::time::Duration;

/// The time limit of connecting (with TLS) and of each step after it.
pub const TIMEOUT: Duration = Duration::from_secs(10);
/// The attribute an entry's e-mail address is read from (the same in OpenLDAP and Active Directory).
const MAIL: &str = "mail";
/// Attributes that hold the company, the first one with a value counts.
const COMPANY: [&str; 2] = ["company", "o"];
/// What the join with the provider compares when nothing else is set: the provider's claim and the
/// directory's attribute (Active Directory: `userPrincipalName`).
pub const JOIN_CLAIM: &str = "preferred_username";
pub const JOIN_ATTRIBUTE: &str = "uid";
/// A claim's value longer than this is not used for the join.
pub const MOST_JOIN_VALUE: usize = 256;

/// What an admin sets on the settings page. Kept with the accounts (that file is readable by Fileflop only).
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub enabled: bool,
    /// `ldaps://host:636`, or `ldap://host:389` with StartTLS.
    pub address: String,
    /// Use StartTLS on an `ldap://` address. Without it, `ldap://` only works to this computer (for tests).
    pub starttls: bool,
    /// The service account that looks people up. Empty: look up without signing in (anonymous).
    pub bind_dn: String,
    pub bind_password: String,
    /// Where people are looked for, e.g. `ou=people,dc=example,dc=com`.
    pub base: String,
    /// `{name}` is replaced by the typed name, escaped.
    pub filter: String,
    /// The directory's own unchanging id for a person: `entryUUID` (OpenLDAP), `objectGUID` (Active Directory).
    pub id_attribute: String,
    pub name_attribute: String,
    /// Members of these groups may sign in (their DNs, separated by `;`: a DN has commas); being in
    /// one is enough. Empty, and `users` too: everyone the filter finds.
    pub member_group: String,
    /// People who may sign in by name, in a group or not (`accounts::listed`). The same list as the
    /// provider's: both are set together (`AdminOp::SaveAccess`).
    pub users: Vec<String>,
    /// The attribute `users` is compared with (`FILEFLOP_LDAP_USERNAME_CLAIM`; only there, never written).
    /// Empty: the one the sign-in filter compares the typed name with.
    #[serde(skip)]
    pub username_attribute: String,
    /// Members of this group are admins, the others members (its DN). Empty: admins are made by hand.
    pub admin_group: String,
    #[serde(default)]
    pub maintainer_group: String,
    #[serde(skip)]
    pub auditlog_group: String,
    /// Someone of the directory whose sign-in name is already an account's joins that account.
    pub join_by_name: bool,
    /// Someone of the directory who signs in for the first time gets an account.
    pub create_accounts: bool,
    /// One account for someone who signs in both through the provider (OpenID Connect) and the directory:
    /// the provider's claim `join_claim` is looked up in the directory as `(join_attribute=value)`. Only
    /// while both ways in are switched on (`Accounts::join_on`).
    pub join_provider: bool,
    pub join_claim: String,
    pub join_attribute: String,
    /// A CA certificate (PEM) inside the data folder, for a directory whose certificate a private CA made.
    pub ca_file: String,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            enabled: false,
            address: String::new(),
            starttls: true,
            bind_dn: String::new(),
            bind_password: String::new(),
            base: String::new(),
            filter: "(uid={name})".into(),
            id_attribute: "entryUUID".into(),
            name_attribute: "cn".into(),
            member_group: String::new(),
            users: Vec::new(),
            username_attribute: String::new(),
            admin_group: String::new(),
            maintainer_group: String::new(),
            auditlog_group: String::new(),
            join_by_name: false,
            create_accounts: false,
            join_provider: false,
            join_claim: JOIN_CLAIM.into(),
            join_attribute: JOIN_ATTRIBUTE.into(),
            ca_file: String::new(),
        }
    }
}

/// Without the service password.
impl std::fmt::Debug for Settings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Settings")
            .field("enabled", &self.enabled)
            .field("address", &self.address)
            .field("starttls", &self.starttls)
            .field("bind_dn", &self.bind_dn)
            .field("bind_password", &if self.bind_password.is_empty() { "not set" } else { "set" })
            .field("base", &self.base)
            .field("filter", &self.filter)
            .finish_non_exhaustive()
    }
}

/// Someone the directory knows, after their password was checked there.
#[derive(Clone, Debug, PartialEq)]
pub struct Person {
    /// The directory's id for them (see `Settings::id_attribute`); the DN when the entry has none.
    pub id: String,
    pub dn: String,
    pub display: String,
    /// The entry's `mail`, when it has one (only ever kept with the account, never written out).
    pub email: String,
    /// The entry's `company` (Active Directory) or `o`, when it has one.
    pub company: String,
    /// In the admin group, when one is set. None: no admin group.
    pub admin: Option<bool>,
    pub maintainer: Option<bool>,
    /// The configured group whose membership the directory confirmed.
    pub auditlog_group: Option<String>,
    /// The names (`cn`) of the directory's groups the person is in, when they were asked for (some
    /// Fileflop group is filled by the directory). None: not asked; Fileflop's groups stay as they are.
    pub groups: Option<Vec<String>>,
    /// The value of the join attribute (`Settings::join_attribute`), when the join with the provider is on
    /// and the entry has one; else empty.
    pub join_value: String,
    /// The value the list of people who may sign in is compared with (`Settings::username_attribute_used`);
    /// empty when the entry has none.
    pub username: String,
}

impl Settings {
    pub fn maps_access(&self) -> bool {
        !self.admin_group.is_empty() || !self.maintainer_group.is_empty() || !self.auditlog_group.is_empty()
    }

    /// The attribute the list of people is compared with; None: the filter doesn't tell one, and none is set.
    pub fn username_attribute_used(&self) -> Option<String> {
        match self.username_attribute.trim() {
            "" => sign_in_attribute(&self.filter).ok(),
            a => Some(a.to_string()),
        }
    }

    /// Whether anyone is kept out: some groups or people are named.
    pub fn limited(&self) -> bool {
        !self.users.is_empty() || !member_groups(&self.member_group).is_empty()
    }

    /// Whether `person` may sign in: named in the list of people, or in one of the groups (`member` asks the
    /// directory about one); anyone when neither is set. The one place this is decided for the directory.
    fn lets_in(&self, person: &Person, member: impl FnMut(&str) -> Result<bool, Failure>) -> Result<bool, Failure> {
        if crate::accounts::listed(&self.users, &person.username) {
            return Ok(true);
        }
        let groups = member_groups(&self.member_group);
        if groups.is_empty() {
            return Ok(self.users.is_empty());
        }
        in_any(&groups, member)
    }
}

/// What the join with the provider found in the directory for a claim's value.
#[derive(Clone, Debug, PartialEq)]
pub enum Found {
    /// Exactly one entry, and (with a member group set) in that group.
    One(Person),
    /// No entry has that value.
    Nobody,
    /// More than one entry has it: no join.
    Many,
    /// One entry, but not one of the people or groups that may sign in.
    NotMember,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Failure {
    /// No such person, or the wrong password: the same words as a wrong local password.
    Wrong,
    /// The directory didn't answer (switched off, the network, the time limit).
    Unreachable,
    /// The password was right, but the person isn't one of the people or groups that may sign in.
    NotMember,
    /// The settings or the directory are wrong; a plain sentence for the admin, without secrets.
    Broken(String),
}

impl Failure {
    /// What the sign-in screen says.
    pub fn text(&self) -> String {
        match self {
            Failure::Wrong => crate::accounts::WRONG.into(),
            Failure::Unreachable => "The directory can't be reached. Try again later, or sign in with a Fileflop password.".into(),
            Failure::NotMember => crate::accounts::NOT_IN_GROUP.into(),
            Failure::Broken(_) => "Signing in through the directory isn't working. Ask an admin.".into(),
        }
    }
    /// What an admin is told (the "Try it" button, the server's log).
    pub fn for_admin(&self) -> String {
        match self {
            Failure::Wrong => "Nobody with that name, or the password isn't right.".into(),
            Failure::Unreachable => "The directory can't be reached (nothing answers at that address, or not within 10 seconds).".into(),
            Failure::NotMember => "The password is right, but this person isn't one of the people or groups that may sign in.".into(),
            Failure::Broken(s) => s.clone(),
        }
    }
}

/// A value put into a search filter, escaped (RFC 4515) so nobody can change the filter by typing
/// brackets, stars or backslashes: `*` `(` `)` `\` and NUL become `\2a` `\28` `\29` `\5c` `\00`.
pub fn escape_filter(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for c in value.chars() {
        match c {
            '*' => out.push_str("\\2a"),
            '(' => out.push_str("\\28"),
            ')' => out.push_str("\\29"),
            '\\' => out.push_str("\\5c"),
            '\0' => out.push_str("\\00"),
            c => out.push(c),
        }
    }
    out
}

/// The groups that may sign in (`Settings::member_group`), each trimmed, none empty: DNs separated by `;`
/// ("cn=a,dc=example,dc=com;cn=b,…"), or plain names of groups separated by `,` or `;` ("staff, design"),
/// which are looked up in the directory (`Directory::group_dn`). A part with a `=` is a DN, commas and all.
pub fn member_groups(text: &str) -> Vec<&str> {
    text.split(';').flat_map(|part| if part.contains('=') { vec![part] } else { part.split(',').collect() }).map(str::trim).filter(|g| !g.is_empty()).collect()
}

/// Whether someone is in at least one of `groups` (`member` asks the directory about one); true when no group
/// is set. Asked in order, stopping at the first that holds them; a group the directory can't answer about
/// stops the sign-in with that answer, as with one group.
fn in_any(groups: &[&str], mut member: impl FnMut(&str) -> Result<bool, Failure>) -> Result<bool, Failure> {
    if groups.is_empty() {
        return Ok(true);
    }
    for g in groups {
        if member(g)? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// The filter that finds a person of the list: the entries `any` finds whose `attribute` is that name, or (for
/// a name without "@") that name before an "@", as `accounts::listed` compares them.
fn listed_filter(any: &str, attribute: &str, user: &str) -> String {
    let u = escape_filter(user.trim());
    if user.contains('@') {
        format!("(&{any}({attribute}={u}))")
    } else {
        format!("(&{any}(|({attribute}={u})({attribute}={u}@*)))")
    }
}

/// The admin's filter with the typed name put in, escaped.
pub fn filter_for(template: &str, name: &str) -> String {
    template.replace("{name}", &escape_filter(name))
}

/// The filter the join with the provider searches with: `(uid=alice)`, the value escaped.
pub fn join_filter(attribute: &str, value: &str) -> String {
    format!("({}={})", attribute.trim(), escape_filter(value))
}

/// An attribute's name as LDAP has them: letters, digits and dashes (`uid`, `userPrincipalName`), or an
/// OID of digits and dots. Nothing that could change a filter it is put into.
pub fn valid_attribute(a: &str) -> bool {
    let a = a.trim();
    let named = a.starts_with(|c: char| c.is_ascii_alphabetic()) && a.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    let oid = a.starts_with(|c: char| c.is_ascii_digit()) && a.chars().all(|c| c.is_ascii_digit() || c == '.');
    a.len() <= 100 && (named || oid)
}

/// The host of an `ldap://` or `ldaps://` address, and whether it is secure.
fn split_address(address: &str) -> Result<(bool, String), String> {
    let a = address.trim();
    let (tls, rest) = if let Some(r) = a.strip_prefix("ldaps://") {
        (true, r)
    } else if let Some(r) = a.strip_prefix("ldap://") {
        (false, r)
    } else {
        return Err("The address of the directory starts with ldaps:// (or ldap:// with StartTLS), like ldaps://ldap.example.com.".into());
    };
    let hostport = rest.strip_suffix('/').unwrap_or(rest);
    // "host", "host:port", "[::1]" or "[::1]:port".
    let (host, port) = match hostport.strip_prefix('[') {
        Some(h) => match h.split_once(']') {
            Some((host, after)) => (host, after.strip_prefix(':').map(Some).unwrap_or(if after.is_empty() { None } else { Some("x") })),
            None => ("", None),
        },
        None => match hostport.split_once(':') {
            Some((host, port)) => (host, Some(port)),
            None => (hostport, None),
        },
    };
    let port_ok = port.map(|p| p.parse::<u16>().map(|n| n > 0).unwrap_or(false)).unwrap_or(true);
    let host_ok = !host.is_empty() && host.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':')) && (hostport.starts_with('[') || !host.contains(':'));
    let ok = host_ok && port_ok;
    if !ok {
        return Err("The address of the directory isn't valid. It looks like ldaps://ldap.example.com or ldap://192.0.2.10:389.".into());
    }
    Ok((tls, host.to_lowercase()))
}

fn is_this_computer(host: &str) -> bool {
    matches!(host, "localhost" | "127.0.0.1" | "::1")
}

/// Whether the settings can be used; a plain sentence when not.
pub fn check(s: &Settings) -> Result<(), String> {
    let (tls, host) = split_address(&s.address)?;
    if !tls && !s.starttls && !is_this_computer(&host) {
        return Err("Without TLS, passwords would cross the network readable. Use ldaps://, or switch StartTLS on.".into());
    }
    if s.base.trim().is_empty() {
        return Err("Say where people are looked for (the base), like ou=people,dc=example,dc=com.".into());
    }
    let f = s.filter.trim();
    if !f.contains("{name}") || !f.starts_with('(') || !f.ends_with(')') {
        return Err("The filter needs {name} where the typed name goes, like (uid={name}).".into());
    }
    if ldap3::parse_filter(filter_for(f, "x")).is_err() {
        return Err("The filter can't be read. It looks like (uid={name}) or (&(objectClass=person)(uid={name})).".into());
    }
    if s.id_attribute.trim().is_empty() || s.name_attribute.trim().is_empty() {
        return Err("Name the attributes for the id and the full name (entryUUID and cn are usual).".into());
    }
    if !s.bind_dn.trim().is_empty() && s.bind_password.is_empty() {
        return Err("The service account needs its password.".into());
    }
    if !s.ca_file.trim().is_empty() {
        crate::ca::tls_config(&s.ca_file)?;
    }
    if s.join_provider {
        let claim = s.join_claim.trim();
        if claim.is_empty() || claim.chars().count() > 100 || claim.chars().any(|c| c.is_control() || c.is_whitespace()) {
            return Err("Name the claim of the organisation's sign-in to join by, like preferred_username.".into());
        }
        if !valid_attribute(&s.join_attribute) || ldap3::parse_filter(join_filter(&s.join_attribute, "x")).is_err() {
            return Err("Name the directory's attribute to join by, like uid (userPrincipalName in Active Directory).".into());
        }
    }
    Ok(())
}

/// What went wrong with the connection, in plain words (never the library's own text).
fn connect_failure(e: &LdapError) -> Failure {
    match e {
        LdapError::Io { source } => {
            if source.get_ref().map(|inner| inner.is::<rustls::Error>()).unwrap_or(false) {
                if let Some(rustls::Error::InvalidCertificate(c)) = source.get_ref().and_then(|i| i.downcast_ref::<rustls::Error>()) {
                    return Failure::Broken(crate::ca::refused("The directory's", c));
                }
                return Failure::Broken("A secure connection to the directory couldn't be made (TLS).".into());
            }
            Failure::Unreachable
        }
        LdapError::Timeout { .. } | LdapError::EndOfStream | LdapError::ResultRecv { .. } | LdapError::OpSend { .. } => Failure::Unreachable,
        LdapError::Rustls { .. } | LdapError::DNSName { .. } => Failure::Broken("A secure connection to the directory couldn't be made (TLS).".into()),
        LdapError::LdapResult { result } if result.rc == 2 || result.rc == 52 => Failure::Broken("The directory doesn't offer StartTLS here. Use ldaps://.".into()),
        LdapError::LdapResult { result } => Failure::Broken(format!("The directory refused the connection (code {}).", result.rc)),
        _ => Failure::Broken("The connection to the directory couldn't be made.".into()),
    }
}

/// A failed step after connecting: lost connection or time limit, or the directory's answer code.
fn step_failure(e: &LdapError, what: &str) -> Failure {
    match e {
        LdapError::LdapResult { result } => Failure::Broken(format!("{what} (code {}).", result.rc)),
        LdapError::FilterParsing => Failure::Broken("The filter can't be read.".into()),
        _ => Failure::Unreachable,
    }
}

struct Directory {
    conn: LdapConn,
}

impl Directory {
    fn open(s: &Settings) -> Result<Directory, Failure> {
        let (tls, host) = split_address(&s.address).map_err(Failure::Broken)?;
        if !tls && !s.starttls && !is_this_computer(&host) {
            return Err(Failure::Broken("Plain ldap:// without StartTLS is only allowed to this computer.".into()));
        }
        let mut settings = LdapConnSettings::new().set_conn_timeout(TIMEOUT).set_starttls(!tls && s.starttls);
        if let Some(config) = crate::ca::tls_config(&s.ca_file).map_err(Failure::Broken)? {
            settings = settings.set_config(config);
        } else {
            // The library's own TLS settings take the process's crypto provider: ring, as for ureq.
            let _ = crate::ca::ring_provider().install_default();
        }
        let conn = LdapConn::with_settings(settings, s.address.trim()).map_err(|e| connect_failure(&e))?;
        Ok(Directory { conn })
    }

    /// Signs in as `dn`. The answer code says whether the password was right (49: it wasn't).
    fn bind(&mut self, dn: &str, password: &str) -> Result<u32, Failure> {
        let r = self.conn.with_timeout(TIMEOUT).simple_bind(dn, password).map_err(|e| step_failure(&e, "Signing in at the directory failed"))?;
        Ok(r.rc)
    }

    fn service_bind(&mut self, s: &Settings) -> Result<(), Failure> {
        if s.bind_dn.trim().is_empty() {
            return Ok(());
        }
        match self.bind(s.bind_dn.trim(), &s.bind_password)? {
            0 => Ok(()),
            49 => Err(Failure::Broken("The directory refused the service account's name or password.".into())),
            rc => Err(Failure::Broken(format!("The directory refused the service account (code {rc})."))),
        }
    }

    /// The one entry the filter finds for `name`.
    fn find(&mut self, s: &Settings, name: &str) -> Result<Person, Failure> {
        match self.search_one(s, &filter_for(s.filter.trim(), name))? {
            Found::One(p) => Ok(p),
            Found::Many => Err(Failure::Broken("More than one entry of the directory matches that name. Make the filter stricter.".into())),
            Found::Nobody | Found::NotMember => Err(Failure::Wrong),
        }
    }

    /// The entry `filter` finds under the base: one, nobody, or more than one.
    fn search_one(&mut self, s: &Settings, filter: &str) -> Result<Found, Failure> {
        let mut attrs = vec![s.id_attribute.trim(), s.name_attribute.trim(), MAIL, COMPANY[0], COMPANY[1]];
        if s.join_provider && !s.join_attribute.trim().is_empty() {
            attrs.push(s.join_attribute.trim());
        }
        let username_attribute = if s.users.is_empty() { None } else { s.username_attribute_used() };
        if let Some(a) = &username_attribute {
            attrs.push(a);
        }
        let r = self
            .conn
            .with_search_options(SearchOptions::new().sizelimit(2).timelimit(TIMEOUT.as_secs() as i32))
            .with_timeout(TIMEOUT)
            .search(s.base.trim(), Scope::Subtree, filter, attrs)
            .map_err(|e| step_failure(&e, "Looking the person up failed"))?;
        let (entries, result) = (r.0, r.1);
        match result.rc {
            0 => {}
            4 => return Ok(Found::Many),
            32 => return Err(Failure::Broken("The base isn't in the directory.".into())),
            rc => return Err(Failure::Broken(format!("Looking the person up failed (code {rc})."))),
        }
        if entries.len() > 1 {
            return Ok(Found::Many);
        }
        let Some(raw) = entries.into_iter().next() else { return Ok(Found::Nobody) };
        let entry = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| SearchEntry::construct(raw))).map_err(|_| Failure::Broken("The directory's answer can't be read.".into()))?;
        if entry.dn.trim().is_empty() {
            return Ok(Found::Nobody);
        }
        let first = |attr: &str| -> Option<String> {
            let key = entry.attrs.keys().find(|k| k.eq_ignore_ascii_case(attr));
            if let Some(v) = key.and_then(|k| entry.attrs[k].first()).filter(|v| !v.trim().is_empty()) {
                return Some(v.clone());
            }
            let key = entry.bin_attrs.keys().find(|k| k.eq_ignore_ascii_case(attr));
            key.and_then(|k| entry.bin_attrs[k].first()).filter(|v| !v.is_empty()).map(|v| v.iter().map(|b| format!("{b:02x}")).collect())
        };
        let id = first(s.id_attribute.trim()).map(|v| format!("{}:{v}", s.id_attribute.trim().to_lowercase())).unwrap_or_else(|| format!("dn:{}", entry.dn.to_lowercase()));
        let display = first(s.name_attribute.trim()).unwrap_or_default();
        // (Text only: a binary value is never an address.)
        let email = entry.attrs.iter().find(|(k, _)| k.eq_ignore_ascii_case(MAIL)).and_then(|(_, v)| v.first()).map(|v| v.trim().to_string()).unwrap_or_default();
        // (Text only, as a claim's value is.)
        let text = |a: &str| entry.attrs.iter().find(|(k, _)| k.eq_ignore_ascii_case(a)).and_then(|(_, v)| v.first()).map(|v| v.trim().to_string()).unwrap_or_default();
        let join_value = if s.join_provider { text(s.join_attribute.trim()) } else { String::new() };
        let company = COMPANY.iter().map(|a| text(a)).find(|v| !v.is_empty()).unwrap_or_default();
        let username = username_attribute.as_deref().map(text).unwrap_or_default();
        Ok(Found::One(Person { id, dn: entry.dn.clone(), display, email, company, admin: None, maintainer: None, auditlog_group: None, groups: None, join_value, username }))
    }

    /// Whether the entry `dn` (signing in as `name`) is a member of the group `group`. An empty `name`:
    /// by the DN only.
    /// The DN of a group given as a DN (as it is) or by its plain name: the one group under the directory's
    /// top whose `cn` (or, in Active Directory, `sAMAccountName`) is that name. None or several: said so.
    fn group_dn(&mut self, s: &Settings, group: &str) -> Result<String, Failure> {
        let group = group.trim();
        if group.contains('=') {
            return Ok(group.to_string());
        }
        let n = escape_filter(group);
        let filter = format!("(&(|(objectClass=group)(objectClass=groupOfNames)(objectClass=groupOfUniqueNames)(objectClass=posixGroup))(|(cn={n})(sAMAccountName={n})))");
        let r = self
            .conn
            .with_search_options(SearchOptions::new().sizelimit(2).timelimit(TIMEOUT.as_secs() as i32))
            .with_timeout(TIMEOUT)
            .search(&top_of(s.base.trim()), Scope::Subtree, &filter, vec!["1.1"])
            .map_err(|e| step_failure(&e, "Looking for the group failed"))?;
        // (4: more than the two asked for; the answers that came still tell there are several.)
        if !matches!(r.1.rc, 0 | 4) {
            return Err(Failure::Broken(format!("Looking for the group {group} failed (code {}).", r.1.rc)));
        }
        let mut dns = Vec::new();
        for raw in r.0 {
            let Ok(entry) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| SearchEntry::construct(raw))) else { continue };
            if !entry.dn.trim().is_empty() {
                dns.push(entry.dn);
            }
        }
        match dns.len() {
            0 => Err(Failure::Broken(format!("The group {group} isn't in the directory."))),
            1 => Ok(dns.remove(0)),
            _ => Err(Failure::Broken(format!("More than one group in the directory is called {group}. Give its full name (DN) instead."))),
        }
    }

    fn in_group(&mut self, group: &str, dn: &str, name: &str) -> Result<bool, Failure> {
        let (dn, name) = (escape_filter(dn), escape_filter(name));
        let filter = if name.is_empty() { format!("(|(member={dn})(uniqueMember={dn}))") } else { format!("(|(member={dn})(uniqueMember={dn})(memberUid={name}))") };
        let r = self
            .conn
            .with_timeout(TIMEOUT)
            .search(group.trim(), Scope::Base, &filter, vec!["1.1"])
            .map_err(|e| step_failure(&e, "Looking at the group failed"))?;
        match r.1.rc {
            0 => Ok(!r.0.is_empty()),
            32 => Err(Failure::Broken(format!("The group {} isn't in the directory.", group.trim()))),
            rc => Err(Failure::Broken(format!("Looking at the group failed (code {rc})."))),
        }
    }

    /// The names of the groups the entry `dn` (signing in as `name`) is a member of: groups found under
    /// the directory's top (the `dc=` part of the base) that name it as `member`, `uniqueMember` or `memberUid`.
    fn group_names(&mut self, s: &Settings, dn: &str, name: &str) -> Result<Vec<String>, Failure> {
        let (dn, name) = (escape_filter(dn), escape_filter(name));
        let filter = format!("(|(member={dn})(uniqueMember={dn})(memberUid={name}))");
        let r = self
            .conn
            .with_search_options(SearchOptions::new().sizelimit(1000).timelimit(TIMEOUT.as_secs() as i32))
            .with_timeout(TIMEOUT)
            .search(&top_of(s.base.trim()), Scope::Subtree, &filter, vec!["cn"])
            .map_err(|e| step_failure(&e, "Looking for the person's groups failed"))?;
        match r.1.rc {
            // (4: more than the size limit; the ones that came are used.)
            0 | 4 => {}
            rc => return Err(Failure::Broken(format!("Looking for the person's groups failed (code {rc})."))),
        }
        let mut names = Vec::new();
        for raw in r.0 {
            let Ok(entry) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| SearchEntry::construct(raw))) else { continue };
            let cn = entry.attrs.iter().find(|(k, _)| k.eq_ignore_ascii_case("cn")).map(|(_, v)| v.clone()).unwrap_or_default();
            names.extend(cn.into_iter().map(|c| c.trim().to_string()).filter(|c| !c.is_empty()));
        }
        Ok(names)
    }

    fn groups(&mut self, s: &Settings, person: &mut Person, name: &str) -> Result<bool, Failure> {
        let dn = person.dn.clone();
        let member = s.lets_in(person, |g| {
            let g = self.group_dn(s, g)?;
            self.in_group(&g, &dn, name)
        })?;
        if !s.admin_group.trim().is_empty() {
            let admins = self.group_dn(s, &s.admin_group)?;
            person.admin = Some(self.in_group(&admins, &person.dn, name)?);
        }
        if !s.maintainer_group.trim().is_empty() {
            let group = self.group_dn(s, &s.maintainer_group)?;
            person.maintainer = Some(self.in_group(&group, &person.dn, name)?);
        }
        if !s.auditlog_group.is_empty() {
            let group = self.group_dn(s, &s.auditlog_group)?;
            if self.in_group(&group, &person.dn, name)? {
                person.auditlog_group = Some(s.auditlog_group.clone());
            }
        }
        Ok(member)
    }

    fn close(mut self) {
        let _ = self.conn.with_timeout(TIMEOUT).unbind();
    }
}

/// Where groups are looked for: the `dc=` part at the end of the base ("ou=people,dc=example,dc=com" gives
/// "dc=example,dc=com"), or the whole base when it has none.
fn top_of(base: &str) -> String {
    let parts: Vec<&str> = base.split(',').map(str::trim).collect();
    match parts.iter().position(|p| p.to_lowercase().starts_with("dc=")) {
        Some(i) if parts[i..].iter().all(|p| p.to_lowercase().starts_with("dc=")) => parts[i..].join(","),
        _ => base.to_string(),
    }
}

/// Checks a name and password at the directory. The password is only used for the one bind.
pub fn sign_in(s: &Settings, name: &str, password: &str) -> Result<Person, Failure> {
    sign_in_with(s, name, password, false)
}

/// The same, and with `want_groups` the names of the person's groups too (after the password was right).
pub fn sign_in_with(s: &Settings, name: &str, password: &str, want_groups: bool) -> Result<Person, Failure> {
    match check_password(s, name, password, want_groups)? {
        (person, true) => Ok(person),
        (_, false) => Err(Failure::NotMember),
    }
}

/// Checks a name and password at the directory, and says whether the person is one of the people or groups
/// that may sign in (`Settings::lets_in`): the sign-in screen asks this, so someone who isn't may still come
/// in with an account an admin approved, or ask for access (`Accounts::user_for_ldap_asking`).
pub fn check_password(s: &Settings, name: &str, password: &str, want_groups: bool) -> Result<(Person, bool), Failure> {
    let name = name.trim();
    // Many directories take a bind with an empty password as "anonymous", which would let anyone in.
    if password.is_empty() || name.is_empty() {
        return Err(Failure::Wrong);
    }
    let mut d = Directory::open(s)?;
    let result = (|| {
        d.service_bind(s)?;
        let mut person = d.find(s, name)?;
        // The groups are read as the service account, but only count once the password was right.
        let member = d.groups(s, &mut person, name)?;
        let names = if want_groups { Some(d.group_names(s, &person.dn, name)?) } else { None };
        match d.bind(&person.dn, password)? {
            0 => {}
            49 => return Err(Failure::Wrong),
            rc => return Err(Failure::Broken(format!("The directory refused the sign-in (code {rc})."))),
        }
        person.groups = names;
        Ok((person, member))
    })();
    d.close();
    result
}

/// Finds a person of the directory by name, without their password (to link an account by hand, and for
/// "Test sign-in"), and whether they may sign in.
pub fn look_up(s: &Settings, name: &str) -> Result<(Person, bool), Failure> {
    let name = name.trim();
    if name.is_empty() {
        return Err(Failure::Wrong);
    }
    let mut d = Directory::open(s)?;
    let result = (|| {
        d.service_bind(s)?;
        let mut person = d.find(s, name)?;
        let member = d.groups(s, &mut person, name)?;
        Ok((person, member))
    })();
    d.close();
    result
}

/// The join with the provider: the one entry whose join attribute holds `value` (a claim of the provider),
/// found as the service account, and whether it is in the group that may sign in. No password is checked:
/// the provider vouched for the person.
pub fn find_for_join(s: &Settings, value: &str) -> Result<Found, Failure> {
    let value = value.trim();
    if value.is_empty() {
        return Ok(Found::Nobody);
    }
    let mut d = Directory::open(s)?;
    let result = (|| {
        d.service_bind(s)?;
        let found = d.search_one(s, &join_filter(&s.join_attribute, value))?;
        let Found::One(mut person) = found else { return Ok(found) };
        // memberUid holds the sign-in name: the value only stands for it when the attribute is uid.
        let name = if s.join_attribute.trim().eq_ignore_ascii_case("uid") { value } else { "" };
        let member = d.groups(s, &mut person, name)?;
        if !member {
            return Ok(Found::NotMember);
        }
        Ok(Found::One(person))
    })();
    d.close();
    result
}

/// The directory's entry of someone the provider vouched for, for their name, e-mail and company: the one whose
/// username is the provider's (the two the list of people is compared with), else the one with their e-mail
/// address. None when there is none, or several. It gives no way in and no rights (`Accounts::take_details`).
pub fn find_details(s: &Settings, identity: &crate::oidc::Identity) -> Result<Option<Person>, Failure> {
    let username = s.username_attribute_used().filter(|a| valid_attribute(a)).zip(identity.username.clone());
    let email = Some(MAIL.to_string()).zip(Some(identity.email.trim().to_string()).filter(|e| !e.is_empty() && !identity.email_unchecked));
    let mut d = Directory::open(s)?;
    let result = (|| {
        d.service_bind(s)?;
        for (attribute, value) in [username, email].into_iter().flatten() {
            if let Found::One(p) = d.search_one(s, &join_filter(&attribute, &value))? {
                return Ok(Some(p));
            }
        }
        Ok(None)
    })();
    d.close();
    result
}

/// Brings the details of someone who signed in through the provider up to date from the directory, whenever
/// it is set up. The directory is asked without holding the accounts. Never fails: a directory that can't
/// answer is said on the server's output, and the details stay as they were.
pub fn refresh_details(accounts: &crate::http::Lock<crate::accounts::Accounts>, identity: &crate::oidc::Identity, look: &dyn Fn(&Settings, &crate::oidc::Identity) -> Result<Option<Person>, Failure>) {
    let s = accounts.lock().unwrap().ldap.clone();
    if !s.enabled {
        return;
    }
    match look(&s, identity) {
        Ok(Some(p)) => {
            let mut a = accounts.lock().unwrap();
            if a.take_details(identity, &p) {
                if let Err(e) = a.save() {
                    eprintln!("fileflop: a person's details from the directory couldn't be saved: {e}");
                }
            }
        }
        Ok(None) => {}
        Err(f) => eprintln!("fileflop: a person's details couldn't be read from the directory: {}", f.for_admin()),
    }
}

/// How the directory is asked for the join (`find_for_join`; tests give a made-up directory).
pub type JoinLookup<'a> = &'a dyn Fn(&Settings, &str) -> Result<Found, Failure>;

/// For a sign-in through the provider: the directory's entry to join, when the join is on, the directory
/// finds exactly one entry (in the member group, when one is set).
/// The accounts are only held to look, and let go before the directory is asked. Never fails: when the
/// directory can't be reached or is set up wrong, one line goes to the server's output (never the value
/// or a secret). Linked accounts with directory mappings require a verified match.
pub fn entry_for_provider(accounts: &crate::http::Lock<crate::accounts::Accounts>, identity: &crate::oidc::Identity, look: JoinLookup) -> Option<Person> {
    let (s, value) = accounts.lock().unwrap().join_lookup_for(identity)?;
    match look(&s, &value) {
        Ok(Found::One(p)) => Some(p),
        Ok(Found::Nobody) | Ok(Found::NotMember) => None,
        Ok(Found::Many) => {
            eprintln!("fileflop: joining a sign-in through the organisation with the directory: more than one entry of the directory has that value, so none was linked now. Each is linked when the person signs in with its name and password.");
            None
        }
        Err(f) => {
            eprintln!("fileflop: joining a sign-in through the organisation with the directory: {}", f.for_admin());
            None
        }
    }
}

/// A sign-in through the provider, once it vouched for `identity`: the directory is asked (through `look`)
/// for an entry to join without holding the accounts, then the account is found, joined or made, saved,
/// and a join is noted in the activity log.
pub fn provider_sign_in(accounts: &crate::http::Lock<crate::accounts::Accounts>, identity: &crate::oidc::Identity, look: JoinLookup, homes: &Path) -> Result<crate::accounts::User, String> {
    let entry = entry_for_provider(accounts, identity, look);
    let mut a = accounts.lock().unwrap();
    crate::env::first_admin_made(&a)?;
    let (user, joined) = match a.user_for_identity_joined(identity, entry.as_ref(), homes) {
        Ok(found) => found,
        // (They asked for access: their waiting account is kept. No folder is made for it yet.)
        Err(e) if e == crate::accounts::WAITING => {
            a.save()?;
            return Err(e);
        }
        Err(e) => return Err(e),
    };
    a.save()?;
    let _ = crate::homes::reach(&a, &user).make();
    match a.merged_note.take() {
        Some(note) => crate::log::joined(&user, &note),
        None if joined => crate::log::joined(&user, "Joined to the directory's account"),
        None => {}
    }
    Ok(user)
}

// ───────────────────────── everyone of the groups ("Sync users now") ─────────────────────────

/// At most this many entries are looked at in one sync: a directory with more needs a stricter filter or groups.
pub const MOST_PEOPLE: usize = 20_000;
/// Entries asked for per page of a long answer (paged results, RFC 2696).
const PAGE: i32 = 500;

/// The people sign-in would let in, as the sync found them: each with the name they sign in with.
#[derive(Debug, Default)]
pub struct Everyone {
    pub people: Vec<(String, Person)>,
    /// Entries of the groups (or found by the filter) that sign-in would not let in: not found by the
    /// sign-in filter under the base, a group inside a group, or not in a group that may sign in.
    pub skipped: usize,
}

/// The attribute the sign-in filter compares the typed name with: `uid` in `(uid={name})`. Only one place
/// for the name, written `(attribute={name})`: else nobody can tell which value a person signs in with.
pub fn sign_in_attribute(filter: &str) -> Result<String, Failure> {
    let f = filter.trim();
    let wrong = || Failure::Broken("To sync, the sign-in filter must compare the name with one attribute, like (uid={name}) or (&(objectClass=person)(userPrincipalName={name})).".into());
    if f.matches("{name}").count() != 1 {
        return Err(wrong());
    }
    let at = f.find("={name})").ok_or_else(wrong)?;
    let open = f[..at].rfind('(').ok_or_else(wrong)?;
    let attribute = &f[open + 1..at];
    if !valid_attribute(attribute) {
        return Err(wrong());
    }
    Ok(attribute.to_string())
}

impl Directory {
    /// The first text value of `attribute` of every entry `filter` finds (`scope` at `base`), page by page.
    fn values(&mut self, base: &str, scope: Scope, filter: &str, attribute: &str, what: &str) -> Result<Vec<String>, Failure> {
        use ldap3::adapters::{Adapter, EntriesOnly, PagedResults};
        let adapters: Vec<Box<dyn Adapter<_, _>>> = vec![Box::new(EntriesOnly::new()), Box::new(PagedResults::new(PAGE))];
        let mut stream = self.conn.with_timeout(TIMEOUT).streaming_search_with(adapters, base, scope, filter, vec![attribute]).map_err(|e| step_failure(&e, what))?;
        let mut out = Vec::new();
        loop {
            match stream.next() {
                Ok(Some(raw)) => {
                    let Ok(entry) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| SearchEntry::construct(raw))) else { continue };
                    if let Some(v) = entry.attrs.iter().find(|(k, _)| k.eq_ignore_ascii_case(attribute)).and_then(|(_, v)| v.first()) {
                        out.push(v.trim().to_string());
                    }
                    if out.len() > MOST_PEOPLE {
                        let _ = stream.result();
                        return Err(Failure::Broken(format!("The directory has more than {MOST_PEOPLE} people for this sync. Narrow the filter, or let only groups sign in.")));
                    }
                }
                Ok(None) => break,
                Err(e) => return Err(step_failure(&e, what)),
            }
        }
        let r = stream.result();
        match r.rc {
            0 => Ok(out),
            // A search for one entry by its DN that finds nothing.
            32 if scope == Scope::Base => Ok(Vec::new()),
            32 => Err(Failure::Broken("The base isn't in the directory.".into())),
            4 => Err(Failure::Broken(format!("The directory stopped after {} entries (its size limit), so not everyone could be read. Raise the service account's size limit, or use groups.", out.len()))),
            3 => Err(Failure::Broken("The directory took too long to list everyone (its time limit). Nothing was changed.".into())),
            rc => Err(Failure::Broken(format!("{what} (code {rc})."))),
        }
    }

    /// The members of a group as its entry names them: DNs (`member`, `uniqueMember`) and names (`memberUid`).
    /// A big Active Directory group gives `member` in ranges ("member;range=0-1499"): every range is read.
    fn members_of(&mut self, group: &str) -> Result<(Vec<String>, Vec<String>), Failure> {
        let (mut dns, mut uids) = (Vec::new(), Vec::new());
        let mut asked: Vec<String> = vec!["member".into(), "uniqueMember".into(), "memberUid".into()];
        for _ in 0..1000 {
            let r = self
                .conn
                .with_timeout(TIMEOUT)
                .search(group.trim(), Scope::Base, "(objectClass=*)", asked.clone())
                .map_err(|e| step_failure(&e, "Reading the group failed"))?;
            match r.1.rc {
                0 => {}
                32 => return Err(Failure::Broken(format!("The group {} isn't in the directory.", group.trim()))),
                rc => return Err(Failure::Broken(format!("Reading the group {} failed (code {rc}).", group.trim()))),
            }
            let Some(raw) = r.0.into_iter().next() else { return Err(Failure::Broken(format!("The group {} isn't in the directory.", group.trim()))) };
            let entry = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| SearchEntry::construct(raw))).map_err(|_| Failure::Broken("The directory's answer can't be read.".into()))?;
            let mut next: Option<String> = None;
            for (k, v) in &entry.attrs {
                let lower = k.to_lowercase();
                if lower == "memberuid" {
                    uids.extend(v.iter().map(|x| x.trim().to_string()));
                } else if lower == "member" || lower == "uniquemember" {
                    dns.extend(v.iter().map(|x| x.trim().to_string()));
                } else if let Some(range) = lower.strip_prefix("member;range=") {
                    dns.extend(v.iter().map(|x| x.trim().to_string()));
                    // "0-1499": more from 1500; "1500-*": the last.
                    if let Some((_, end)) = range.split_once('-') {
                        if let Ok(end) = end.parse::<u64>() {
                            next = Some(format!("member;range={}-*", end + 1));
                        }
                    }
                }
            }
            match next {
                Some(n) => asked = vec![n],
                None => return Ok((dns, uids)),
            }
        }
        Err(Failure::Broken(format!("The group {} has too many members to read.", group.trim())))
    }
}

/// Everyone sign-in would let in now, asked as the service account: with groups or people named that may sign
/// in, those groups' members and those people; with neither, everyone the sign-in filter finds under the base. Each one is then looked up and
/// checked exactly as a sign-in does (`Directory::find`, `Directory::groups`), so the sync and sign-in
/// never disagree (groups inside groups count as they do there: not at all). `want_groups`: also the names
/// of each person's groups, as a sign-in reads them when a Fileflop group is filled by the directory.
pub fn everyone(s: &Settings, want_groups: bool) -> Result<Everyone, Failure> {
    let attribute = sign_in_attribute(&s.filter)?;
    let mut d = Directory::open(s)?;
    let result = (|| {
        d.service_bind(s)?;
        let any = s.filter.trim().replace("{name}", "*");
        let groups = member_groups(&s.member_group);
        let mut names: Vec<String> = Vec::new();
        let mut skipped = 0;
        if !s.limited() {
            names = d.values(s.base.trim(), Scope::Subtree, &any, &attribute, "Listing the people of the directory failed")?;
        } else {
            for g in &groups {
                let g = d.group_dn(s, g)?;
                let (dns, uids) = d.members_of(&g)?;
                names.extend(uids);
                for dn in dns {
                    // The entry itself, if the sign-in filter takes it at all (a group inside the group doesn't).
                    match d.values(&dn, Scope::Base, &any, &attribute, "Reading a member of a group failed")?.into_iter().next() {
                        Some(n) => names.push(n),
                        None => skipped += 1,
                    }
                    if names.len() > MOST_PEOPLE {
                        return Err(Failure::Broken(format!("The groups have more than {MOST_PEOPLE} people for this sync.")));
                    }
                }
            }
            // The people named one by one. (Whoever is found is checked again below, as at a sign-in.)
            if let Some(by) = s.username_attribute_used() {
                for u in &s.users {
                    let found = d.values(s.base.trim(), Scope::Subtree, &listed_filter(&any, &by, u), &attribute, "Looking up a person who may sign in failed")?;
                    if found.is_empty() {
                        skipped += 1;
                    }
                    names.extend(found);
                }
            }
        }
        let mut seen: Vec<String> = Vec::new();
        let mut people = Vec::new();
        for name in names {
            let n = name.trim().to_string();
            if n.is_empty() || seen.contains(&n.to_lowercase()) {
                continue;
            }
            seen.push(n.to_lowercase());
            // As `Directory::find` at sign-in: not found under the base by the filter, or found twice, and
            // sign-in wouldn't let them in either.
            let mut person = match d.search_one(s, &filter_for(s.filter.trim(), &n))? {
                Found::One(p) => p,
                Found::Nobody | Found::Many | Found::NotMember => {
                    skipped += 1;
                    continue;
                }
            };
            if !d.groups(s, &mut person, &n)? {
                skipped += 1;
                continue;
            }
            if want_groups {
                person.groups = Some(d.group_names(s, &person.dn, &n)?);
            }
            people.push((n, person));
        }
        Ok(Everyone { people, skipped })
    })();
    d.close();
    result
}

// ───────────────────────── the server's side ─────────────────────────

use fileflop_shared::api::{DirectorySettings, DirectoryView};

/// The settings for the page: never the service password, only whether there is one.
pub fn view(s: &Settings) -> DirectoryView {
    DirectoryView {
        settings: DirectorySettings {
            enabled: s.enabled,
            address: s.address.clone(),
            starttls: s.starttls,
            bind_dn: s.bind_dn.clone(),
            bind_password: None,
            base: s.base.clone(),
            filter: s.filter.clone(),
            id_attribute: s.id_attribute.clone(),
            name_attribute: s.name_attribute.clone(),
            admin_group: s.admin_group.clone(),
            maintainer_group: s.maintainer_group.clone(),
            join_by_name: s.join_by_name,
            create_accounts: s.create_accounts,
            join_provider: s.join_provider,
            join_claim: s.join_claim.clone(),
            join_attribute: s.join_attribute.clone(),
            ca_file: s.ca_file.clone(),
        },
        has_password: !s.bind_password.is_empty(),
    }
}

/// The settings from the page over the ones there are. An empty service password keeps the old one,
/// but only for the same service account at the same address: the kept password is never sent to
/// another server than the one it was typed for.
pub fn merged(old: &Settings, n: DirectorySettings) -> Settings {
    let bind_dn = n.bind_dn.trim().to_string();
    let bind_password = match n.bind_password {
        Some(p) if !p.is_empty() => p,
        _ if bind_dn == old.bind_dn && n.address.trim() == old.address => old.bind_password.clone(),
        _ => String::new(),
    };
    let or = |v: String, default: &str| if v.trim().is_empty() { default.to_string() } else { v.trim().to_string() };
    Settings {
        enabled: n.enabled,
        address: n.address.trim().to_string(),
        starttls: n.starttls,
        bind_dn,
        bind_password,
        base: n.base.trim().to_string(),
        filter: or(n.filter, "(uid={name})"),
        id_attribute: or(n.id_attribute, "entryUUID"),
        name_attribute: or(n.name_attribute, "cn"),
        // (Who may sign in has a card and a change of its own: `AdminOp::SaveAccess`.)
        member_group: old.member_group.clone(),
        users: old.users.clone(),
        username_attribute: old.username_attribute.clone(),
        admin_group: n.admin_group.trim().to_string(),
        maintainer_group: n.maintainer_group.trim().to_string(),
        auditlog_group: old.auditlog_group.clone(),
        join_by_name: n.join_by_name,
        create_accounts: n.create_accounts,
        join_provider: n.join_provider,
        join_claim: or(n.join_claim, JOIN_CLAIM),
        join_attribute: or(n.join_attribute, JOIN_ATTRIBUTE),
        ca_file: n.ca_file.trim().to_string(),
    }
}

/// Signs in through the directory for the sign-in screen (after the local password didn't fit):
/// checks the password there without holding the accounts, then finds or makes the account.
pub fn sign_in_here(app: &crate::http::App, s: &Settings, name: &str, password: &str) -> Result<crate::accounts::User, String> {
    // (Pictures of people waiting for approval: made-up people outside the groups, without asking a directory.
    // Debug builds only, in the picture's own private server: picture.rs, FILEFLOP_SHOT_WAITING.)
    #[cfg(debug_assertions)]
    if let Some(person) = shot_person(name) {
        return directory_sign_in_as(&app.accounts, name, &person, false, &crate::store::homes_dir());
    }
    let want_groups = app.accounts.lock().unwrap().groups.iter().any(|g| g.directory);
    let (person, member) = check_password(s, name, password, want_groups).map_err(|f| {
        if matches!(f, Failure::Broken(_) | Failure::Unreachable) {
            eprintln!("fileflop: sign-in through the directory: {}", f.for_admin());
        }
        f.text()
    })?;
    directory_sign_in_as(&app.accounts, name, &person, member, &crate::store::homes_dir())
}

/// Made-up people of a directory, for pictures (FILEFLOP_SHOT_WAITING), only in the picture's private server.
#[cfg(debug_assertions)]
fn shot_person(name: &str) -> Option<Person> {
    if !crate::picture::PRIVATE.load(std::sync::atomic::Ordering::Relaxed) || std::env::var("FILEFLOP_SHOT_WAITING").is_err() {
        return None;
    }
    let display = match name {
        "blake@example.com" => "Blake Rivers",
        "quinn@example.org" => "Quinn Example",
        "drew@example.net" => "Drew Lane",
        _ => return None,
    };
    let id = name.replace('@', "-at-");
    Some(Person { id: id.clone(), dn: format!("uid={id},ou=people,dc=example,dc=com"), display: display.into(), email: name.into(), company: String::new(), admin: None, maintainer: None, auditlog_group: None, groups: None, join_value: String::new(), username: String::new() })
}

/// A sign-in through the directory, once it checked the password of `person` (typed as `name`): the account
/// is found, joined or made, saved, and a join is noted in the activity log.
#[cfg(test)]
pub fn directory_sign_in(accounts: &crate::http::Lock<crate::accounts::Accounts>, name: &str, person: &Person, homes: &Path) -> Result<crate::accounts::User, String> {
    directory_sign_in_as(accounts, name, person, true, homes)
}

/// The same; `member`: the person is one of the people or groups that may sign in.
pub fn directory_sign_in_as(accounts: &crate::http::Lock<crate::accounts::Accounts>, name: &str, person: &Person, member: bool, homes: &Path) -> Result<crate::accounts::User, String> {
    let mut a = accounts.lock().unwrap();
    if !a.ldap.enabled {
        return Err(crate::accounts::WRONG.into());
    }
    crate::env::first_admin_made(&a)?;
    let (user, joined) = match a.user_for_ldap_asking(name, person, member, homes) {
        Ok(found) => found,
        // (They asked for access: their waiting account is kept. No folder is made for it yet.)
        Err(e) if e == crate::accounts::WAITING => {
            a.save()?;
            return Err(e);
        }
        Err(e) => return Err(e),
    };
    a.save()?;
    let _ = crate::homes::reach(&a, &user).make();
    match a.merged_note.take() {
        Some(note) => crate::log::joined(&user, &note),
        None if joined => crate::log::joined(&user, "Joined to the organisation's account"),
        None => {}
    }
    Ok(user)
}

/// The "Try it" button: the settings as typed, a name and a password. Makes no account and no session.
pub fn try_it(app: &crate::http::App, t: fileflop_shared::api::DirectoryTry) -> String {
    let old = app.accounts.lock().unwrap().ldap.clone();
    let s = merged(&old, t.settings);
    if let Err(e) = check(&s) {
        return e;
    }
    let person = if t.password.is_empty() { look_up(&s, &t.name).and_then(|(p, may)| if may { Ok(p) } else { Err(Failure::NotMember) }) } else { sign_in(&s, &t.name, &t.password) };
    match person {
        Err(Failure::Wrong) if t.password.is_empty() => "Nobody with that name was found.".into(),
        Err(Failure::NotMember) if t.password.is_empty() => "Found (the password wasn't tried), but this person isn't one of the people or groups that may sign in.".into(),
        Err(f) => f.for_admin(),
        Ok(p) => {
            // What would happen, on a copy of the accounts.
            let mut a = app.accounts.lock().unwrap().clone();
            a.ldap = s;
            a.trying = true;
            let scratch = std::env::temp_dir().join("fileflop-ldap-try-unused");
            let how = if t.password.is_empty() { "Found (the password wasn't tried)" } else { "The password is right" };
            let shown = if p.display.is_empty() { p.dn.clone() } else { format!("{} ({})", p.display, p.dn) };
            match a.user_for_ldap(&t.name, &p, &scratch) {
                Ok(u) => {
                    let new = app.accounts.lock().unwrap().user(&u.id).is_none();
                    let role = if u.role == crate::accounts::Role::Maintainer { "a maintainer" } else if u.is_admin() { "an admin" } else { "a member" };
                    format!("{how}: {shown}. Would sign in as \"{}\", {role}{}.", u.name, if new { ", in a new account" } else { "" })
                }
                Err(e) => format!("{how}: {shown}. But: {e}"),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_names_cant_change_the_filter() {
        assert_eq!(escape_filter("alice"), "alice");
        assert_eq!(top_of("ou=people,dc=example,dc=com"), "dc=example,dc=com");
        assert_eq!(top_of("dc=example, dc=com"), "dc=example,dc=com");
        assert_eq!(top_of("o=example"), "o=example");
        assert_eq!(top_of("cn=x,dc=example,ou=odd"), "cn=x,dc=example,ou=odd");
        assert_eq!(escape_filter("*"), "\\2a");
        assert_eq!(escape_filter("a)(uid=*"), "a\\29\\28uid=\\2a");
        assert_eq!(escape_filter("back\\slash"), "back\\5cslash");
        assert_eq!(escape_filter("nul\0"), "nul\\00");
        assert_eq!(escape_filter("Zoë"), "Zoë");
        assert_eq!(filter_for("(uid={name})", "*)(|(uid=*"), "(uid=\\2a\\29\\28|\\28uid=\\2a)");
        // What comes out is still one filter, with the name as one plain value.
        let f = filter_for("(&(objectClass=person)(uid={name}))", "x)(objectClass=*");
        assert!(ldap3::parse_filter(&f).is_ok());
        assert!(!f.contains("(objectClass=*"));
    }

    #[test]
    fn the_join_claims_value_cant_change_the_filter() {
        assert_eq!(join_filter("uid", "alice"), "(uid=alice)");
        assert_eq!(join_filter(" userPrincipalName ", "alice@example.com"), "(userPrincipalName=alice@example.com)");
        let f = join_filter("uid", "*)(|(uid=*");
        assert_eq!(f, "(uid=\\2a\\29\\28|\\28uid=\\2a)");
        assert!(ldap3::parse_filter(&f).is_ok(), "still one filter, the value one plain value");
        assert_eq!(join_filter("uid", "a\\b\0"), "(uid=a\\5cb\\00)");
        // Nothing is asked for without a value.
        let s = Settings { enabled: true, address: "ldaps://192.0.2.1".into(), base: "dc=example,dc=com".into(), join_provider: true, ..Settings::default() };
        let t = std::time::Instant::now();
        assert_eq!(find_for_join(&s, "  "), Ok(Found::Nobody));
        assert!(t.elapsed() < Duration::from_secs(1));
    }

    #[test]
    fn the_join_settings_are_checked_and_have_defaults() {
        let base = Settings { address: "ldaps://ldap.example.com".into(), base: "dc=example,dc=com".into(), ..Settings::default() };
        assert!(!base.join_provider && base.join_claim == "preferred_username" && base.join_attribute == "uid", "off by default");
        let with = |claim: &str, attribute: &str| check(&Settings { join_provider: true, join_claim: claim.into(), join_attribute: attribute.into(), ..base.clone() });
        assert!(with("preferred_username", "uid").is_ok());
        assert!(with("upn", "userPrincipalName").is_ok());
        assert!(with("email", "1.2.840.113556.1.4.656").is_ok(), "an OID");
        for bad in ["", "uid)(cn=*", "uid=x", "u id", "-uid", "uid*", "1.2.x"] {
            assert!(with("preferred_username", bad).unwrap_err().contains("attribute to join by"), "{bad:?}");
        }
        for bad in ["", "  ", "preferred username", "a\nb"] {
            assert!(with(bad, "uid").unwrap_err().contains("claim"), "{bad:?}");
        }
        assert!(check(&Settings { join_provider: false, join_attribute: "uid)(x".into(), ..base.clone() }.clone()).is_ok(), "only checked when it is on");
        // From the page: empty means the usual ones; the page gets them back as set.
        let page = DirectorySettings { join_provider: true, join_claim: " ".into(), join_attribute: String::new(), ..view(&base).settings };
        let m = merged(&base, page);
        assert!(m.join_provider && m.join_claim == JOIN_CLAIM && m.join_attribute == JOIN_ATTRIBUTE);
        let v = view(&Settings { join_provider: true, join_claim: "upn".into(), join_attribute: "userPrincipalName".into(), ..base.clone() }).settings;
        assert!(v.join_provider && v.join_claim == "upn" && v.join_attribute == "userPrincipalName");
        // A page of before sends none of the three: it still reads, with the join off.
        let old = r#"{"enabled":true,"address":"ldaps://ldap.example.com","starttls":true,"bind_dn":"","bind_password":null,"base":"dc=example,dc=com","filter":"(uid={name})","id_attribute":"entryUUID","name_attribute":"cn","member_group":"","admin_group":"","join_by_name":false,"create_accounts":false,"ca_file":""}"#;
        let n: DirectorySettings = serde_json::from_str(old).unwrap();
        assert!(!merged(&base, n).join_provider);
    }

    #[test]
    fn people_named_or_in_a_group_may_sign_in() {
        let who = |username: &str| Person { id: "1".into(), dn: "uid=x,dc=example,dc=com".into(), display: String::new(), email: String::new(), company: String::new(), admin: None, maintainer: None, auditlog_group: None, groups: None, username: username.into(), join_value: String::new() };
        let in_staff = |g: &str| Ok(g == "staff");
        let nobody = |_: &str| Ok(false);
        let mut s = Settings::default();
        assert_eq!(s.lets_in(&who("casey"), nobody), Ok(true), "nothing named: everyone the filter finds");
        assert!(!s.limited());
        s.users = vec!["alice".into()];
        assert!(s.limited());
        assert_eq!(s.lets_in(&who("Alice@example.com"), nobody), Ok(true));
        assert_eq!(s.lets_in(&who("casey"), nobody), Ok(false), "people named and no groups: only them");
        assert_eq!(s.lets_in(&who(""), nobody), Ok(false), "an entry without the attribute is nobody on the list");
        s.member_group = "staff".into();
        assert_eq!(s.lets_in(&who("casey"), in_staff), Ok(true));
        assert_eq!(s.lets_in(&who("casey"), nobody), Ok(false));
        // Someone named doesn't need the groups to be readable.
        assert_eq!(s.lets_in(&who("alice"), |_| Err(Failure::Unreachable)), Ok(true));
        // What the list is compared with: the filter's attribute, unless another is set.
        assert_eq!(s.username_attribute_used().as_deref(), Some("uid"));
        s.username_attribute = "userPrincipalName".into();
        assert_eq!(s.username_attribute_used().as_deref(), Some("userPrincipalName"));
        // Saving the directory's own settings keeps who may sign in.
        let kept = merged(&s, view(&s).settings);
        assert!(kept.users == s.users && kept.member_group == s.member_group && kept.username_attribute == s.username_attribute);
        // The sync's search, escaped.
        let any = "(uid=*)";
        assert_eq!(listed_filter(any, "uid", "al*ice"), "(&(uid=*)(|(uid=al\\2aice)(uid=al\\2aice@*)))");
        assert_eq!(listed_filter(any, "uid", "a@example.com"), "(&(uid=*)(uid=a@example.com))");
        assert!(ldap3::parse_filter(listed_filter(any, "uid", "a)(b")).is_ok());
    }

    #[test]
    fn several_groups_may_sign_in_and_one_is_enough() {
        assert!(member_groups("").is_empty() && member_groups(" ; ;").is_empty());
        let one = "cn=fileflop,ou=groups,dc=example,dc=com";
        assert_eq!(member_groups(one), vec![one], "one group, commas and all, as before");
        // Plain names of groups, with commas or semicolons; a DN beside them keeps its commas.
        assert_eq!(member_groups("staff, design"), vec!["staff", "design"]);
        assert_eq!(member_groups("staff; cn=b,dc=example,dc=com ;design,ops"), vec!["staff", "cn=b,dc=example,dc=com", "design", "ops"]);
        assert_eq!(member_groups(" cn=a,dc=example,dc=com ;cn=b,dc=example,dc=com; "), vec!["cn=a,dc=example,dc=com", "cn=b,dc=example,dc=com"]);
        // A made-up directory: the person is only in b.
        let mut asked: Vec<String> = Vec::new();
        let dir = |g: &str, asked: &mut Vec<String>| {
            asked.push(g.to_string());
            match g {
                "cn=gone,dc=example,dc=com" => Err(Failure::Broken("The group cn=gone,dc=example,dc=com isn't in the directory.".into())),
                g => Ok(g == "cn=b,dc=example,dc=com"),
            }
        };
        assert_eq!(in_any(&[], |g| dir(g, &mut asked)), Ok(true), "no group: everyone");
        assert!(asked.is_empty(), "and nothing is asked");
        assert_eq!(in_any(&member_groups("cn=a,dc=example,dc=com;cn=b,dc=example,dc=com;cn=c,dc=example,dc=com"), |g| dir(g, &mut asked)), Ok(true));
        assert_eq!(asked.len(), 2, "stops at the first group that holds them");
        assert_eq!(in_any(&member_groups("cn=a,dc=example,dc=com"), |g| dir(g, &mut asked)), Ok(false));
        assert_eq!(in_any(&member_groups("cn=a,dc=example,dc=com;cn=c,dc=example,dc=com"), |g| dir(g, &mut asked)), Ok(false), "in none");
        assert!(matches!(in_any(&member_groups("cn=a,dc=example,dc=com;cn=gone,dc=example,dc=com"), |g| dir(g, &mut asked)), Err(Failure::Broken(_))), "a group the directory doesn't have stops it, as with one");
        assert_eq!(Failure::NotMember.text(), crate::accounts::NOT_IN_GROUP);
    }

    #[test]
    fn an_empty_password_is_refused_before_anything() {
        // The address leads nowhere: if a connection were tried, the answer would be another one.
        let s = Settings { enabled: true, address: "ldaps://192.0.2.1".into(), base: "dc=example,dc=com".into(), ..Settings::default() };
        let t = std::time::Instant::now();
        assert_eq!(sign_in(&s, "alice", ""), Err(Failure::Wrong));
        assert_eq!(sign_in(&s, "  ", "a password"), Err(Failure::Wrong));
        assert!(t.elapsed() < Duration::from_secs(1));
    }

    #[test]
    fn only_secure_addresses() {
        let ok = |a: &str, starttls: bool| check(&Settings { address: a.into(), starttls, base: "dc=example,dc=com".into(), ..Settings::default() });
        assert!(ok("ldaps://ldap.example.com", false).is_ok());
        assert!(ok("ldaps://ldap.example.com:636/", false).is_ok());
        assert!(ok("ldap://ldap.example.com", true).is_ok());
        assert!(ok("ldap://ldap.example.com", false).is_err(), "plain LDAP over the network is refused");
        assert!(ok("ldap://192.0.2.10:389", false).is_err());
        assert!(ok("ldap://127.0.0.1:3389", false).is_ok(), "plain LDAP only to this computer");
        assert!(ok("ldap://localhost", false).is_ok());
        assert!(ok("ldapi:///var/run/slapd", false).is_err());
        assert!(ok("https://ldap.example.com", false).is_err());
        assert!(ok("ldaps://", false).is_err());
        assert!(ok("ldaps://ldap.example.com/dc=x?uid", false).is_err());
        let bad_filter = Settings { address: "ldaps://ldap.example.com".into(), base: "dc=example,dc=com".into(), filter: "(uid=alice)".into(), ..Settings::default() };
        assert!(check(&bad_filter).is_err(), "a filter without {{name}} is refused");
    }

    #[test]
    fn the_kept_service_password_only_goes_where_it_was_typed_for() {
        let old = Settings { address: "ldaps://ldap.example.com".into(), bind_dn: "cn=svc,dc=example,dc=com".into(), bind_password: "kept-pw".into(), ..Settings::default() };
        let page = view(&old).settings;
        assert_eq!(page.bind_password, None, "the page never gets it");
        assert_eq!(merged(&old, page.clone()).bind_password, "kept-pw");
        assert_eq!(merged(&old, DirectorySettings { address: "ldaps://192.0.2.9".into(), ..page.clone() }).bind_password, "");
        assert_eq!(merged(&old, DirectorySettings { bind_dn: "cn=other,dc=example,dc=com".into(), ..page.clone() }).bind_password, "");
        assert_eq!(merged(&old, DirectorySettings { bind_password: Some("new-pw".into()), ..page }).bind_password, "new-pw");
    }

    #[test]
    fn no_secret_in_any_text() {
        let s = Settings { bind_password: "service-secret-123".into(), ..Settings::default() };
        assert!(!format!("{s:?}").contains("service-secret-123"));
        let fails = [Failure::Wrong, Failure::Unreachable, Failure::NotMember, Failure::Broken("x".into())];
        for f in &fails {
            assert!(!f.text().contains("secret") && !f.for_admin().contains("service-secret-123"));
        }
        // Wrong name and wrong password read the same as a wrong local password.
        assert_eq!(Failure::Wrong.text(), crate::accounts::WRONG);
    }
}
