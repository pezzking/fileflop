//! The activity log: who signed in (or tried to) and from where, what was uploaded, downloaded, renamed,
//! moved or removed, sharing links made and used, and changes to people and settings. One file a day,
//! `log/<YYYY-MM-DD>.jsonl` (the day in UTC), one JSON line per event, kept `FILEFLOP_LOG_DAYS` days (90).
//!
//! What goes in is picked out by hand from each request, never the request itself: no password, no session
//! or sharing-link token, no secret of a provider, a directory, an FTP server, a bucket or a share, nothing that is in a file
//! or a pad. Writing it never makes a request fail.
//!
//! Also here: the slow-down of refused sign-ins, per address.

use crate::accounts::{Accounts, Root, RootKind, User};
use crate::http::App;
use crate::model;
use crate::store;
use fileflop_shared::api::{AdminOp, LogEvent, LogGroup, LogKind, LogPage, Op, RemoteOp};
pub use fileflop_shared::api::LogKind as Kind;
use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tiny_http::Request;

/// Days kept when `FILEFLOP_LOG_DAYS` doesn't say.
pub const DAYS_KEPT: u64 = 90;
/// Events in one page of the admin's list.
const PAGE: usize = 100;
/// A person's own sign-ins in Settings.
const MINE: usize = 10;
/// Paths written for one event; the rest are counted.
const MOST_PATHS: usize = 20;
/// A name typed at the sign-in is written at most this long.
const MOST_NAME: usize = 64;

/// One writer at a time; the day last written, to remove old days when a new one starts.
static WRITER: Mutex<Option<String>> = Mutex::new(None);
/// Whether a failed write was said already (once is enough).
static SAID: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn dir() -> PathBuf {
    store::data_dir().join("log")
}

fn days_kept() -> u64 {
    std::env::var("FILEFLOP_LOG_DAYS").ok().and_then(|d| d.trim().parse::<u64>().ok()).filter(|d| *d > 0).unwrap_or(DAYS_KEPT)
}

/// "2026-12-11": the day (UTC) of a moment.
pub fn day_of(secs: u64) -> String {
    chrono::DateTime::from_timestamp(secs as i64, 0).map(|t| t.format("%Y-%m-%d").to_string()).unwrap_or_default()
}

/// A day as the log's files are named: exactly "YYYY-MM-DD".
fn is_day(s: &str) -> bool {
    s.len() == 10 && s.bytes().enumerate().all(|(i, b)| if i == 4 || i == 7 { b == b'-' } else { b.is_ascii_digit() })
}

fn day_start(day: &str) -> Option<u64> {
    chrono::NaiveDate::parse_from_str(day, "%Y-%m-%d").ok()?.and_hms_opt(0, 0, 0).map(|t| t.and_utc().timestamp().max(0) as u64)
}

/// The days there are files for, newest first.
fn days() -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir()).map(|rd| rd.flatten().filter_map(|i| i.file_name().to_str().and_then(|n| n.strip_suffix(".jsonl")).filter(|d| is_day(d)).map(String::from)).collect()).unwrap_or_default();
    v.sort();
    v.reverse();
    v
}

/// Removes the days older than those kept. Only files named like the log's own.
pub fn prune(now: u64) {
    let oldest = day_of(now.saturating_sub((days_kept() - 1) * 86400));
    for d in days() {
        if d < oldest {
            let _ = std::fs::remove_file(dir().join(format!("{d}.jsonl")));
        }
    }
}

thread_local! {
    /// The person and the name of the key the request being answered on this thread came with.
    static KEY: std::cell::RefCell<Option<(String, String)>> = const { std::cell::RefCell::new(None) };
}

/// While it is kept, what this thread writes for `owner` says "with the key <name>".
pub struct WithKey;

impl Drop for WithKey {
    fn drop(&mut self) {
        KEY.with(|k| *k.borrow_mut() = None);
    }
}

/// Events of this request are written as done with this key (its name only), until the answer is sent.
pub fn with_key(owner: &str, name: &str) -> WithKey {
    KEY.with(|k| *k.borrow_mut() = Some((owner.to_string(), name.to_string())));
    WithKey
}

/// The request being answered on this thread came with a key (the page's own requests never do).
pub fn by_key() -> bool {
    KEY.with(|k| k.borrow().is_some())
}

/// Adds an event to the day's file. A failure is said once on the server's output, and nothing else happens.
pub fn write(e: &LogEvent) {
    let mut e = e.clone();
    if let Some((owner, name)) = KEY.with(|k| k.borrow().clone()) {
        if e.who_id == owner {
            let with = format!("with the key \"{name}\"");
            e.detail = if e.detail.is_empty() { with } else { format!("{}, {with}", e.detail) };
        }
    }
    let e = &e;
    let Ok(mut line) = serde_json::to_string(e) else { return };
    line.push('\n');
    let day = day_of(e.at);
    let mut last = WRITER.lock().unwrap_or_else(|p| p.into_inner());
    let result = (|| -> std::io::Result<()> {
        std::fs::create_dir_all(dir())?;
        if last.as_deref() != Some(day.as_str()) {
            prune(e.at);
            *last = Some(day.clone());
        }
        let mut f = std::fs::OpenOptions::new().create(true).append(true).open(dir().join(format!("{day}.jsonl")))?;
        f.write_all(line.as_bytes())
    })();
    if let Err(err) = result {
        if !SAID.swap(true, std::sync::atomic::Ordering::Relaxed) {
            eprintln!("fileflop: the activity log can't be written in {}: {err}", dir().display());
        }
    }
}

/// Writes an event made before an operation on files, now that it went through; `problems`: how many of
/// its items failed.
pub fn done_op(e: Option<LogEvent>, problems: usize) {
    done(e.map(|mut e| {
        if problems > 0 {
            let some = if problems == 1 { "1 failed".to_string() } else { format!("{problems} failed") };
            e.detail = if e.detail.is_empty() { some } else { format!("{}, {some}", e.detail) };
        }
        e
    }));
}

/// Writes an event made before a change, now that it went well.
pub fn done(e: Option<LogEvent>) {
    if let Some(e) = e {
        write(&e);
    }
}

fn by(kind: LogKind, user: &User) -> LogEvent {
    let mut e = LogEvent::new(kind);
    e.who = user.name.clone();
    e.who_id = user.id.clone();
    e
}

/// A path the page sent, as the server will use it: "/" and its parts, without "." and "..".
fn clean(path: &str) -> String {
    let parts: Vec<&str> = path.split(['/', '\\']).filter(|s| !s.is_empty() && *s != "." && *s != "..").collect();
    format!("/{}", parts.join("/"))
}

fn with_paths(mut e: LogEvent, paths: impl IntoIterator<Item = String>) -> LogEvent {
    for p in paths {
        if e.paths.len() < MOST_PATHS {
            e.paths.push(p);
        } else {
            e.more += 1;
        }
    }
    e
}

// ───────────────────────── where a request came from ─────────────────────────

/// The address a request came from: the connection's, or with `FILEFLOP_TRUST_PROXY=1` the last one
/// in `X-Forwarded-For` (what the proxy in front of Fileflop saw).
pub fn address(req: &Request) -> String {
    let peer = req.remote_addr().map(|a| a.ip().to_string()).unwrap_or_default();
    if std::env::var("FILEFLOP_TRUST_PROXY").map(|v| v.trim() == "1").unwrap_or(false) {
        let forwarded = req.headers().iter().find(|h| h.field.equiv("X-Forwarded-For")).and_then(|h| h.value.as_str().rsplit(',').next().map(|s| s.trim().to_string()));
        if let Some(ip) = forwarded.filter(|f| f.parse::<std::net::IpAddr>().is_ok()) {
            return ip;
        }
    }
    peer
}

// ───────────────────────── signing in ─────────────────────────

pub fn signed_in(user: &User, from: &str, detail: &str) {
    let mut e = by(LogKind::SignIn, user);
    e.from = from.to_string();
    e.detail = detail.to_string();
    write(&e);
}

/// Why a sign-in was refused, for the log, from what the person was told (`at`: "at the organisation", or
/// empty). Only a reason Fileflop says itself; never the person's groups.
pub fn refusal_detail(told: &str, at: &str) -> String {
    let why = match told {
        crate::accounts::NOT_IN_GROUP => "not one of the people or groups that may sign in",
        crate::accounts::WAITING => "waits for approval",
        _ => "",
    };
    match (at.is_empty(), why.is_empty()) {
        (_, true) => at.to_string(),
        (true, false) => why.to_string(),
        (false, false) => format!("{at}: {why}"),
    }
}

/// A refused sign-in. The name typed is written only when it is someone's (people sometimes type their
/// password into the name), and then as that account.
pub fn refused(accounts: &Accounts, typed: &str, from: &str, detail: &str) {
    let mut e = LogEvent::new(LogKind::SignInFailed);
    let typed = typed.trim();
    match accounts.users.iter().find(|u| u.name.eq_ignore_ascii_case(typed)) {
        Some(u) => {
            e.who = u.name.chars().take(MOST_NAME).collect();
            e.who_id = u.id.clone();
        }
        None if !typed.is_empty() => e.detail = "a name nobody has".into(),
        None => {}
    }
    if !detail.is_empty() {
        e.detail = detail.to_string();
    }
    e.from = from.to_string();
    write(&e);
}

/// One account for someone who signs in both at the organisation and through the directory: a way in was
/// joined to it (`words` says which), noted as a change of that account.
pub fn joined(user: &User, words: &str) {
    let mut e = by(LogKind::People, user);
    e.to = user.name.clone();
    e.detail = words.to_string();
    write(&e);
}

/// An admin downloaded the control panel's settings (export.rs): which file, never what is in it.
pub fn exported(user: &User, file: &str) {
    let mut e = by(LogKind::Settings, user);
    e.to = file.to_string();
    e.detail = "Exported the settings".into();
    write(&e);
}

pub fn signed_out(user: &User) {
    write(&by(LogKind::SignOut, user));
}

/// A request with a key that doesn't work: only the address, and whose key it was when it was a known key
/// that ended (never any part of the key).
pub fn key_refused(owner: Option<&User>, from: &str) {
    let mut e = LogEvent::new(LogKind::KeyRefused);
    if let Some(u) = owner {
        e.who = u.name.clone();
        e.who_id = u.id.clone();
    }
    e.from = from.to_string();
    write(&e);
}

/// A key for other programs made or ended: who did it, the key's name, and whose key it was when it was
/// someone else's (`owner`).
pub fn key_changed(who: &User, owner: Option<&str>, key_name: &str, words: &str) {
    let mut e = by(LogKind::People, who);
    e.to = match owner {
        Some(o) => format!("\"{key_name}\" ({o})"),
        None => format!("\"{key_name}\""),
    };
    e.detail = words.to_string();
    write(&e);
}

// ───────────────────────── files ─────────────────────────

/// How the log names a place: its name, and for a folder someone shared, whose it is.
pub fn shown_place(r: &Root) -> String {
    if r.kind == RootKind::Shared {
        format!("{} ({}'s)", r.name, r.owner_name)
    } else {
        r.name.clone()
    }
}

/// The name of one of the person's places.
fn place_name(app: &App, user: &User, root: &str) -> String {
    app.accounts.lock().unwrap().roots_for(user).into_iter().find(|r| r.id == root).map(|r| shown_place(&r)).unwrap_or_default()
}

/// The folder of one of the person's places.
fn place_folder(app: &App, user: &User, root: &str) -> Option<PathBuf> {
    app.accounts.lock().unwrap().roots_for(user).into_iter().find(|r| r.id == root).map(|r| r.folder)
}

/// A file event in one of the person's places.
pub fn file(user: &User, kind: LogKind, place: &str, path: &str) {
    let mut e = by(kind, user);
    e.place = place.to_string();
    e.paths.push(clean(path));
    write(&e);
}

/// A file saved from an editor ("Edit in …"): which place and path, and the editor's name; never what is in it.
pub fn saved_in_editor(user: &User, place: &str, path: &str, how: &str) {
    let mut e = by(LogKind::Upload, user);
    e.place = place.to_string();
    e.paths.push(clean(path));
    e.detail = format!("saved {how}");
    write(&e);
}

/// An agent described a file (tags, a comment, fields): `what` of these, never the words. (What people note about
/// files on the page isn't written down.)
pub fn described(user: &User, place: &str, path: &str, what: &str) {
    let mut e = by(LogKind::Described, user);
    e.place = place.to_string();
    e.paths.push(clean(path));
    e.detail = what.to_string();
    write(&e);
}

/// What an operation on files will be noted as, made before it runs (a link's path is found by its token
/// here, and never the token written). None: not noted (stars, tags and notes).
pub fn of_op(app: &App, user: &User, root: &str, op: &Op) -> Option<LogEvent> {
    let mut e = by(LogKind::Made, user);
    e.place = place_name(app, user, root);
    let all = |paths: &[PathBuf]| paths.iter().map(|p| clean(&p.to_string_lossy())).collect::<Vec<_>>();
    let meta = || place_folder(app, user, root).map(|f| store::Meta::load(&f)).unwrap_or_default();
    let e = match op {
        Op::Trash { paths } => with_paths(LogEvent { kind: LogKind::Trash, ..e }, all(paths)),
        Op::Rename { path, name } => with_paths(LogEvent { kind: LogKind::Rename, to: name.trim().to_string(), ..e }, [clean(&path.to_string_lossy())]),
        Op::Move { paths, target } => with_paths(LogEvent { kind: LogKind::Move, to: clean(&target.to_string_lossy()), ..e }, all(paths)),
        Op::Copy { paths, target } => with_paths(LogEvent { kind: LogKind::Copy, to: clean(&target.to_string_lossy()), ..e }, all(paths)),
        Op::Duplicate { paths } => with_paths(LogEvent { kind: LogKind::Copy, detail: "beside itself".into(), ..e }, all(paths)),
        Op::SendTo { paths, to } => {
            let other = place_name(app, user, to);
            with_paths(LogEvent { kind: LogKind::Copy, to: other, ..e }, all(paths))
        }
        Op::Zip { paths, name } => with_paths(LogEvent { detail: "a zip file".into(), to: name.trim().to_string(), ..e }, all(paths)),
        Op::Unzip { path, .. } => with_paths(LogEvent { detail: "unzipped".into(), ..e }, [clean(&path.to_string_lossy())]),
        Op::NewFolder { dir, name } => with_paths(LogEvent { detail: "a folder".into(), ..e }, [clean(&format!("{}/{}", dir.to_string_lossy(), name.trim()))]),
        Op::NewNote { dir, name } => with_paths(LogEvent { detail: "a text file".into(), ..e }, [clean(&format!("{}/{}", dir.to_string_lossy(), name.trim()))]),
        Op::Restore { id } => {
            let from = meta().trash.into_iter().find(|t| t.id == *id).map(|t| clean(&t.from)).unwrap_or_default();
            with_paths(LogEvent { kind: LogKind::Restore, ..e }, [from])
        }
        Op::Purge { id } => {
            let from = meta().trash.into_iter().find(|t| t.id == *id).map(|t| clean(&t.from)).unwrap_or_default();
            with_paths(LogEvent { kind: LogKind::Purge, ..e }, [from])
        }
        Op::Delete { paths } => with_paths(LogEvent { kind: LogKind::Purge, detail: "at once, without the trash".into(), ..e }, all(paths)),
        Op::EmptyTrash => {
            let m = meta();
            with_paths(LogEvent { kind: LogKind::Purge, detail: "emptied the trash".into(), ..e }, m.trash.into_iter().map(|t| clean(&t.from)))
        }
        Op::Link { path, days } => {
            let detail = days.map(|d| if d == 1 { "for 1 day".to_string() } else { format!("for {d} days") }).unwrap_or_default();
            with_paths(LogEvent { kind: LogKind::LinkMade, detail, ..e }, [clean(path)])
        }
        Op::StopLink { token } => {
            let path = meta().links.into_iter().find(|l| l.token == *token).map(|l| clean(&l.path)).unwrap_or_default();
            with_paths(LogEvent { kind: LogKind::LinkEnded, ..e }, [path])
        }
        // (Notes about files, fields of one's own among them, are not written down.)
        Op::Notes { .. } | Op::Unstar { .. } | Op::Fields { .. } => return None,
    };
    Some(e)
}

/// What a change on an FTP server, S3 bucket or SMB share will be noted as (`place`: the mount's name).
pub fn of_remote(user: &User, place: &str, op: &RemoteOp) -> Option<LogEvent> {
    let mut e = by(LogKind::Made, user);
    e.place = place.to_string();
    let e = match op {
        RemoteOp::NewFolder { path } => with_paths(LogEvent { detail: "a folder".into(), ..e }, [clean(path)]),
        RemoteOp::Rename { from, to } => with_paths(LogEvent { kind: LogKind::Rename, to: clean(to), ..e }, [clean(from)]),
        RemoteOp::Remove { path, .. } => with_paths(LogEvent { kind: LogKind::Purge, ..e }, [clean(path)]),
        RemoteOp::ToHome { path } => with_paths(LogEvent { kind: LogKind::Copy, to: "My files".into(), ..e }, [clean(path)]),
    };
    Some(e)
}

/// A file downloaded through a sharing link: whose place it is in, the path, the address.
pub fn link_used(app: &App, folder: &Path, path: &str, from: &str) {
    let mut e = LogEvent::new(LogKind::LinkUsed);
    {
        let a = app.accounts.lock().unwrap();
        let folder = folder.canonicalize().unwrap_or_else(|_| folder.to_path_buf());
        let same = |f: &Path| f.canonicalize().map(|f| f == folder).unwrap_or(false);
        if let Some(u) = a.users.iter().find(|u| same(&u.home)) {
            e.place = format!("{}'s files", u.name);
        } else if let Some(s) = a.sections.iter().find(|s| same(&s.folder)) {
            e.place = s.name.clone();
        } else if let Some(m) = a.mounts.iter().find(|m| same(&m.folder)) {
            e.place = m.name.clone();
        }
    }
    e.paths.push(clean(path));
    e.from = from.to_string();
    write(&e);
}

/// A folder shared with a person (`ended`: sharing it ended), as an admin change is noted: who did it,
/// whose files ("My files", or "alice's files"), the folder inside them, and the other person's sign-in
/// name. `detail`: how, or why it ended.
pub fn shared(who: &User, place: &str, path: &str, to: &str, ended: bool, detail: &str) {
    let mut e = by(if ended { LogKind::ShareEnded } else { LogKind::Shared }, who);
    e.place = place.to_string();
    e.paths.push(clean(path));
    e.to = to.to_string();
    e.detail = detail.to_string();
    write(&e);
}

// ───────────────────────── people and settings ─────────────────────────

/// What a change in the control panel will be noted as, made before it runs (so a removed person's name
/// is still known). Only names and fixed words: none of the passwords and secrets these carry.
pub fn of_admin(app: &App, user: &User, op: &AdminOp) -> Option<LogEvent> {
    let a = app.accounts.lock().unwrap();
    // The control panel's own changes (plan 022): written in control.rs.
    if let Some(e) = crate::control::noted(&a, user, op) {
        return Some(e);
    }
    let name = |id: &str| a.user(id).map(|u| u.name.clone()).unwrap_or_default();
    let group = |id: &str| a.group(id).map(|g| g.name.clone()).unwrap_or_default();
    let place = |id: &str| a.sections.iter().find(|s| s.id == id).map(|s| s.name.clone()).or_else(|| a.mounts.iter().find(|m| m.id == id).map(|m| m.name.clone())).unwrap_or_default();
    let (kind, to, detail) = match op {
        AdminOp::AddPerson { name, admin, maintainer, .. } => (LogKind::People, name.trim().to_string(), format!("Added a person ({})", if *maintainer { "maintainer" } else if *admin { "admin" } else { "member" })),
        AdminOp::SetPassword { id, .. } => (LogKind::People, name(id), if *id == user.id { "Changed their own password".into() } else { "Set a new password".into() }),
        AdminOp::SetRole { id, admin, maintainer } => (LogKind::People, name(id), if *maintainer { "Made maintainer".into() } else if *admin { "Made admin".into() } else { "Made member".into() }),
        AdminOp::SetDisabled { id, disabled } => (LogKind::People, name(id), if *disabled { "Disabled the account".into() } else { "Enabled the account".into() }),
        AdminOp::Approve { id } => (LogKind::People, name(id), "Approved the account".into()),
        AdminOp::Refuse { id } => (LogKind::People, name(id), "Refused the account".into()),
        AdminOp::LetAskAgain => (LogKind::Settings, String::new(), "Let refused people ask for access again".into()),
        // The details themselves (an e-mail address among them) stay out; only whether a last day is set.
        AdminOp::SetDetails { id, ends_on, .. } => (LogKind::People, name(id), if ends_on.trim().is_empty() { "Edited details (no expiry)".into() } else { format!("Edited details (expires {})", ends_on.trim()) }),
        AdminOp::RemoveUser { id } => (LogKind::People, name(id), "Deleted a person".into()),
        AdminOp::LinkDirectory { id, .. } => (LogKind::People, name(id), "Linked to LDAP".into()),
        AdminOp::Unlink { id, directory } => (LogKind::People, name(id), if *directory { "Unlinked from LDAP".into() } else { "Unlinked from OIDC".into() }),
        AdminOp::AddSection { name, .. } => (LogKind::Settings, name.trim().to_string(), "Added a shared section".into()),
        AdminOp::AddMount(n) => (LogKind::Settings, n.name.trim().to_string(), "Added external storage".into()),
        // (The name only: never an address's login or a secret.)
        AdminOp::EditMount { mount, .. } => (LogKind::Settings, mount.name.trim().to_string(), "Changed external storage".into()),
        AdminOp::RemovePlace { id, section } => (LogKind::Settings, place(id), if *section { "Removed a shared section".into() } else { "Removed external storage".into() }),
        AdminOp::RenamePlace { name, section, .. } => (LogKind::Settings, name.trim().to_string(), if *section { "Renamed a shared section".into() } else { "Renamed external storage".into() }),
        AdminOp::Disconnect { id } => (LogKind::Settings, place(id), "Disconnected an NFS share".into()),
        AdminOp::SaveProvider { enabled, .. } => (LogKind::Settings, String::new(), format!("Saved OIDC settings ({})", if *enabled { "on" } else { "off" })),
        // (How many, never who: the list is on the Sign-in page.)
        AdminOp::SaveAccess { users, .. } => (LogKind::Settings, String::new(), format!("Saved who may sign in ({} named one by one)", users.len())),
        AdminOp::SetSignInFirst(_) => (LogKind::Settings, String::new(), "Changed what the sign-in screen shows first".into()),
        AdminOp::SaveDirectory(s) => (LogKind::Settings, String::new(), format!("Saved LDAP settings ({})", if s.enabled { "on" } else { "off" })),
        AdminOp::SaveServer(s) => (LogKind::Settings, String::new(), format!("Saved sharing and preview settings (sharing {})", if s.sharing { "on" } else { "off" })),
        AdminOp::AddGroup { name } => (LogKind::People, name.trim().to_string(), "Added a group".into()),
        AdminOp::RenameGroup { id, name } => (LogKind::People, group(id), format!("Renamed a group to \"{}\"", name.trim())),
        AdminOp::RemoveGroup { id } => (LogKind::People, group(id), "Removed a group".into()),
        AdminOp::SetMembers { id, members } => (LogKind::People, group(id), format!("Changed group members ({})", if members.len() == 1 { "1 person".to_string() } else { format!("{} people", members.len()) })),
        AdminOp::SetGroupDirectory { id, directory } => (LogKind::People, group(id), if *directory { "Group set to sync at sign-in".into() } else { "Group set to manual".into() }),
        AdminOp::SetAuditLog { id, group: is_group, allow } => (LogKind::People, if *is_group { group(id) } else { name(id) }, if *allow { "Granted audit log access".into() } else { "Revoked audit log access".into() }),
        AdminOp::SetRights { id, group: true, .. } => (LogKind::People, group(id), "Changed a group's permissions".into()),
        AdminOp::SetRights { id, .. } => (LogKind::People, name(id), "Changed a person's permissions".into()),
        AdminOp::SaveMail(s) => (LogKind::Settings, String::new(), format!("Saved the mail settings ({})", if s.enabled { "on" } else { "off" })),
        AdminOp::SaveFieldSet(set) => (LogKind::Settings, set.name.trim().to_string(), if set.id.is_empty() { "Added a field set".into() } else { "Changed a field set".into() }),
        AdminOp::RemoveFieldSet { id } => (LogKind::Settings, app.settings.lock().unwrap().field_sets.iter().find(|s| s.id == *id).map(|s| s.name.clone()).unwrap_or_default(), "Deleted a field set".into()),
        AdminOp::SetSectionAccess { id, everyone, .. } => (LogKind::Settings, place(id), if *everyone { "A shared section is for everyone".into() } else { "A shared section is for chosen groups".into() }),
        AdminOp::SetMountAccess { id, everyone, .. } => (LogKind::Settings, place(id), if *everyone { "External storage is for everyone".into() } else { "External storage is for chosen groups".into() }),
        AdminOp::SetFeatures(_) | AdminOp::SetStart { .. } | AdminOp::SetLooks { .. } | AdminOp::SetPicture { .. } | AdminOp::RemovePicture | AdminOp::EndLink { .. } | AdminOp::SetLinkDays { .. } | AdminOp::SetTabIcon { .. } => return None,
        AdminOp::SaveMeaning(s) => (LogKind::Settings, String::new(), format!("Saved the settings of search by meaning ({}{})", if s.enabled { "on" } else { "off" }, if s.enabled && s.encrypted { ", also what is encrypted" } else { "" })),
        AdminOp::SetSearch { on } => (LogKind::Settings, String::new(), if *on { "Switched full-text search on".into() } else { "Switched full-text search off".into() }),
        AdminOp::RebuildSearch => (LogKind::Settings, String::new(), "Rebuilt the search index".into()),
        AdminOp::Encryption(op) => {
            use fileflop_shared::encryption::EncOp;
            let (at, said) = match op {
                EncOp::Check | EncOp::Stop => return None,
                EncOp::Encrypt { place } => (crate::convert::name_of(&a, place), "Began encrypting the files that were there"),
                EncOp::Decrypt { place } => (crate::convert::name_of(&a, place), "Began decrypting every file there"),
                EncOp::NewKey => (String::new(), "Began moving files to the new encryption key"),
                EncOp::Switch { place, on: true } => (crate::convert::name_of(&a, place), "New files are encrypted there from now on"),
                EncOp::Switch { place, on: false } => (crate::convert::name_of(&a, place), "New files are no longer encrypted there"),
            };
            (LogKind::Settings, at, said.into())
        }
        AdminOp::SetMemberHomes { on } => (LogKind::Settings, String::new(), if *on { "Switched My files on for members".into() } else { "Switched My files off for members".into() }),
        AdminOp::SetMembersAddStorage { on } => (LogKind::Settings, String::new(), if *on { "Members may add external storage".into() } else { "Only admins add external storage".into() }),
        AdminOp::SetHomeQuota { mb: 0 } => (LogKind::Settings, String::new(), "Took away the storage quota of everyone's own files".into()),
        AdminOp::SetHomeQuota { mb } => (LogKind::Settings, String::new(), format!("Set the storage quota of everyone's own files to {}", crate::model::human_size(mb.saturating_mul(1_000_000)))),
        AdminOp::SetSectionQuota { id, mb: 0 } => (LogKind::Settings, place(id), "Took away a shared section's storage quota".into()),
        AdminOp::SetSectionQuota { id, mb } => (LogKind::Settings, place(id), format!("Set a shared section's storage quota to {}", crate::model::human_size(mb.saturating_mul(1_000_000)))),
        AdminOp::SetLanguages { languages, default } => {
            let codes: Vec<&str> = languages.iter().map(|l| l.trim()).filter(|l| fileflop_shared::words::is_known(l)).collect();
            let default = if fileflop_shared::words::is_known(default.trim()) { default.trim() } else { "?" };
            (LogKind::Settings, String::new(), format!("Set the languages to {} and the default to {default}", codes.join(", ")))
        }
    };
    let mut e = by(kind, user);
    e.to = to;
    e.detail = detail;
    Some(e)
}

// ───────────────────────── reading ─────────────────────────

/// What the admin's list shows.
#[derive(Default)]
pub struct Filter {
    /// An account's id.
    pub who: String,
    pub group: Option<LogGroup>,
    /// Seconds: from (inclusive) and until (exclusive); 0 = no end.
    pub from: u64,
    pub until: u64,
    /// Words to find, lowercase; each must be in the event (its sentence, what it was done to, the person
    /// or the address). Plain text, never a pattern.
    pub words: Vec<String>,
    /// The accounts there are now, to show people by their full names: (id, sign-in name, full name).
    pub people: Vec<(String, String, String)>,
}

/// The longest search kept, in characters; the rest is cut off.
pub const FIND_MOST: usize = 200;

/// What the admin typed to find, as words to look for: lowercase, at most `FIND_MOST` characters.
pub fn find_words(typed: &str) -> Vec<String> {
    let cut: String = typed.chars().take(FIND_MOST).collect();
    cut.to_lowercase().split_whitespace().map(str::to_string).collect()
}

impl Filter {
    /// The accounts of these, for reading (worked out when the log is read; the log files keep what they have).
    pub fn knowing(mut self, a: &Accounts) -> Filter {
        self.people = a.users.iter().map(|u| (u.id.clone(), u.name.clone(), u.display.trim().to_string())).collect();
        self
    }

    /// Fills in the full names of the person and of the one it was done to, from the accounts there are now.
    fn name(&self, e: &mut LogEvent) {
        let full = |p: &(String, String, String)| (!p.2.is_empty() && p.2 != p.1).then(|| p.2.clone());
        if !e.who_id.is_empty() {
            if let Some(p) = self.people.iter().find(|p| p.0 == e.who_id) {
                e.who_name = full(p).unwrap_or_default();
            }
        }
        // (`to` names an account in a change of a person, and where something was shared; a group's change
        // names a group.)
        let about_an_account = match e.kind {
            LogKind::People => !e.detail.to_lowercase().contains("group"),
            LogKind::Shared | LogKind::ShareEnded => true,
            _ => false,
        };
        if about_an_account && !e.to.is_empty() {
            if let Some(p) = self.people.iter().find(|p| p.1.eq_ignore_ascii_case(&e.to)) {
                e.to_name = full(p).unwrap_or_default();
            }
        }
    }

    fn takes(&self, e: &LogEvent) -> bool {
        (self.who.is_empty() || e.who_id == self.who) && self.group.map(|g| e.kind.group() == g).unwrap_or(true) && e.at >= self.from && (self.until == 0 || e.at < self.until) && self.has_words(e)
    }

    fn has_words(&self, e: &LogEvent) -> bool {
        if self.words.is_empty() {
            return true;
        }
        // (Its sentence and what it was done to; the details and the "to" as they are too, whatever the kind.)
        // (The sign-in name and the full name both find it.)
        let text = format!("{}\n{}\n{}\n{}\n{}\n{}\n{}\n{}", e.who, e.who_name, e.sentence(), e.object(), e.detail, e.to, e.to_name, e.from).to_lowercase();
        self.words.iter().all(|w| text.contains(w.as_str()))
    }

    /// Whether a day (UTC) can hold anything asked for.
    fn may_hold(&self, day: &str) -> bool {
        let Some(start) = day_start(day) else { return false };
        start + 86400 > self.from && (self.until == 0 || start < self.until)
    }
}

/// "<day>:<line>": the place in the log to go on from, older than it.
fn cursor(before: &str) -> Option<(String, usize)> {
    let (day, line) = before.split_once(':')?;
    if !is_day(day) {
        return None;
    }
    Some((day.to_string(), line.parse().ok()?))
}

/// Up to `n` events that `f` takes, newest first, older than `before`.
pub fn read(f: &Filter, before: Option<&str>, n: usize) -> LogPage {
    let before = before.and_then(cursor);
    let mut page = LogPage::default();
    for day in days() {
        if let Some((bday, _)) = &before {
            if day > *bday {
                continue;
            }
        }
        if !f.may_hold(&day) {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(dir().join(format!("{day}.jsonl"))) else { continue };
        let lines: Vec<&str> = text.lines().collect();
        let end = match &before {
            Some((bday, line)) if *bday == day => (*line).min(lines.len()),
            _ => lines.len(),
        };
        for i in (0..end).rev() {
            // (A line that can't be read, from a broken write or a newer Fileflop, is passed over.)
            let Ok(mut e) = serde_json::from_str::<LogEvent>(lines[i]) else { continue };
            f.name(&mut e);
            if !f.takes(&e) {
                continue;
            }
            if page.events.len() == n {
                page.next = Some(format!("{day}:{}", i + 1));
                return page;
            }
            page.events.push(e);
        }
    }
    page
}

/// `GET /api/log` (admins): `who` (an id), `kind` (a group), `from` and `until` (seconds), `q` (words to
/// find), `before` (from `next`).
pub fn for_admin(req: &Request, accounts: &Accounts) -> LogPage {
    let q = |name: &str| crate::http::query(req, name).unwrap_or_default();
    let f = Filter { who: q("who"), group: LogGroup::from_key(&q("kind")), from: q("from").parse().unwrap_or(0), until: q("until").parse().unwrap_or(0), words: find_words(&q("q")), people: Vec::new() }.knowing(accounts);
    let before = q("before");
    read(&f, (!before.is_empty()).then_some(before.as_str()), PAGE)
}

/// `GET /api/log/mine`: the person's own last sign-ins, and the refused ones with their name.
pub fn mine(user: &User, accounts: &Accounts) -> LogPage {
    let mut page = read(&Filter { who: user.id.clone(), group: Some(LogGroup::SignIns), ..Default::default() }.knowing(accounts), None, MINE * 2);
    page.events.retain(|e| matches!(e.kind, LogKind::SignIn | LogKind::SignInFailed | LogKind::KeyRefused));
    page.events.truncate(MINE);
    page.next = None;
    page
}

// ───────────────────────── too many refused sign-ins ─────────────────────────

/// Refused sign-ins in this many seconds...
const WINDOW: u64 = 60;
/// ...this many of them...
const MOST_FAILS: usize = 5;
/// ...and the address waits this long.
const WAIT: u64 = 60;
pub const SLOWED: &str = "Too many wrong passwords from here. Please wait a minute, then try again.";

/// Refused sign-ins per address, in memory.
#[derive(Default)]
pub struct Doorman {
    seen: HashMap<String, (Vec<u64>, u64)>,
}

impl Doorman {
    /// Whether the address must wait now.
    pub fn waits(&self, from: &str, now: u64) -> bool {
        self.seen.get(from).map(|(_, until)| *until > now).unwrap_or(false)
    }

    /// A refused sign-in. True when the address has to wait from now on.
    pub fn refused(&mut self, from: &str, now: u64) -> bool {
        self.seen.retain(|_, (fails, until)| *until > now || fails.iter().any(|t| t + WINDOW > now));
        let (fails, until) = self.seen.entry(from.to_string()).or_default();
        fails.retain(|t| t + WINDOW > now);
        fails.push(now);
        if fails.len() >= MOST_FAILS && *until <= now {
            *until = now + WAIT;
            fails.clear();
            return true;
        }
        false
    }
}

static DOORMAN: Mutex<Option<Doorman>> = Mutex::new(None);

/// Whether a sign-in from this address may be tried now.
pub fn may_try(from: &str) -> bool {
    !DOORMAN.lock().unwrap_or_else(|p| p.into_inner()).get_or_insert_with(Doorman::default).waits(from, model::now())
}

/// Notes a refused sign-in against the address; when it has to wait from now on, that goes in the log once.
pub fn count_refused(from: &str) {
    let starts = DOORMAN.lock().unwrap_or_else(|p| p.into_inner()).get_or_insert_with(Doorman::default).refused(from, model::now());
    if starts {
        let mut e = LogEvent::new(LogKind::SignInSlowed);
        e.from = from.to_string();
        write(&e);
    }
}

// ───────────────────────── sample events, for pictures ─────────────────────────

/// Made-up events over the last days, so a picture of the log page shows something.
#[cfg_attr(any(test, not(feature = "picture")), allow(dead_code))]
pub fn samples() {
    let now = model::now();
    let ev = |ago: u64, who: &str, kind: LogKind, place: &str, paths: &[&str], to: &str, detail: &str, from: &str| LogEvent {
        at: now.saturating_sub(ago),
        who: who.into(),
        who_id: String::new(),
        kind,
        place: place.into(),
        paths: paths.iter().map(|p| p.to_string()).collect(),
        more: 0,
        to: to.into(),
        detail: detail.into(),
        from: from.into(),
        who_name: String::new(),
        to_name: String::new(),
    };
    let h = 3600;
    let mut all = vec![
        ev(26 * 24 * h, "alice", LogKind::SignIn, "", &[], "", "", "192.0.2.14"),
        ev(9 * 24 * h, "sam", LogKind::People, "", &[], "alice", "Added a person (member)", ""),
        ev(3 * 24 * h, "riley", LogKind::SignIn, "", &[], "", "", "192.0.2.40"),
        ev(3 * 24 * h - 300, "riley", LogKind::Upload, "Team", &["/Plans/Budget 2027.ods"], "", "", ""),
        ev(2 * 24 * h, "", LogKind::SignInFailed, "", &[], "", "a name nobody has", "198.51.100.7"),
        ev(2 * 24 * h - 20, "", LogKind::SignInSlowed, "", &[], "", "", "198.51.100.7"),
        ev(26 * h, "alice", LogKind::LinkMade, "My files", &["/Photos/Harbour.jpg"], "", "for 7 days", ""),
        ev(25 * h, "", LogKind::LinkUsed, "alice's files", &["/Photos/Harbour.jpg"], "", "", "203.0.113.25"),
        ev(5 * h, "sam", LogKind::Settings, "", &[], "Team", "Added a shared section", ""),
        ev(4 * h, "alice", LogKind::SignInFailed, "", &[], "", "", "192.0.2.14"),
        ev(4 * h - 30, "alice", LogKind::SignIn, "", &[], "", "", "192.0.2.14"),
        ev(3 * h, "alice", LogKind::Rename, "My files", &["/Notes/todo.txt"], "shopping.txt", "", ""),
        ev(2 * h, "alice", LogKind::Move, "My files", &["/Trip.pdf", "/Map.png"], "/Travel", "", ""),
        ev(h, "riley", LogKind::Download, "Team", &["/Plans/Budget 2027.ods"], "", "", ""),
        ev(40 * 60, "alice", LogKind::Trash, "My files", &["/Old drafts"], "", "", ""),
        ev(10 * 60, "sam", LogKind::People, "", &[], "riley", "Made admin", ""),
    ];
    // Enough of one day for "Older".
    for i in 0..110u64 {
        all.push(ev(6 * 24 * h + i * 60, "riley", LogKind::Download, "Team", &["/Reports/week.pdf"], "", "", ""));
    }
    all.sort_by_key(|e| e.at);
    // (As reading the log would add them, for people who have full names.)
    let full = |n: &str| match n {
        "alice" => "Alice Example",
        "riley" => "Riley Example",
        _ => "",
    };
    for e in &mut all {
        e.who_name = full(&e.who).into();
        if e.kind == LogKind::People {
            e.to_name = full(&e.to).into();
        }
        write(e);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_door_closes_after_five_wrong_tries_in_a_minute_and_opens_again() {
        let mut d = Doorman::default();
        let t = 1_000_000;
        for i in 0..4 {
            assert!(!d.refused("192.0.2.1", t + i), "try {i}");
            assert!(!d.waits("192.0.2.1", t + i));
        }
        assert!(d.refused("192.0.2.1", t + 4), "the fifth closes it");
        assert!(d.waits("192.0.2.1", t + 5));
        assert!(!d.waits("192.0.2.2", t + 5), "another address goes on");
        assert!(d.waits("192.0.2.1", t + 4 + WAIT - 1));
        assert!(!d.waits("192.0.2.1", t + 4 + WAIT), "after a minute it may try again");
        // Slow tries never close it.
        let mut d = Doorman::default();
        for i in 0..20 {
            assert!(!d.refused("192.0.2.3", t + i * 20));
        }
        assert!(d.seen.len() == 1);
        d.refused("192.0.2.4", t + 10_000);
        assert_eq!(d.seen.len(), 1, "old addresses are forgotten");
    }

    #[test]
    fn the_log_is_written_by_day_read_newest_first_and_old_days_go() {
        let root = std::env::temp_dir().join(format!("fileflop-test-log-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        store::TEST_ROOT.with(|r| *r.borrow_mut() = Some(root.clone()));
        let now = model::now();
        std::fs::create_dir_all(dir()).unwrap();
        std::fs::write(dir().join(format!("{}.jsonl", day_of(now - 200 * 86400))), "{}\n").unwrap();
        std::fs::write(dir().join("notes.txt"), "not the log's").unwrap();
        let ev = |ago: u64, who: &str, kind: LogKind| {
            let mut e = LogEvent::new(kind);
            e.at = now - ago;
            e.who = who.into();
            e.who_id = format!("u{who}");
            write(&e);
        };
        ev(2 * 86400, "alice", LogKind::SignIn);
        for i in 0..5 {
            ev(100 - i, "riley", LogKind::Upload);
        }
        ev(10, "alice", LogKind::Download);
        assert!(!dir().join(format!("{}.jsonl", day_of(now - 200 * 86400))).exists(), "a day past 90 is removed");
        assert!(dir().join("notes.txt").exists(), "nothing else is");

        let all = read(&Filter::default(), None, 100);
        assert_eq!(all.events.len(), 7);
        assert!(all.events.windows(2).all(|w| w[0].at >= w[1].at), "newest first");
        assert!(all.next.is_none());
        // Pages of three, then on from where the last stopped.
        let mut seen = Vec::new();
        let mut before: Option<String> = None;
        loop {
            let p = read(&Filter::default(), before.as_deref(), 3);
            seen.extend(p.events);
            match p.next {
                Some(n) => before = Some(n),
                None => break,
            }
        }
        assert_eq!(seen, all.events);
        let f = Filter { who: "uriley".into(), ..Default::default() };
        assert_eq!(read(&f, None, 100).events.len(), 5);
        let f = Filter { group: Some(LogGroup::SignIns), ..Default::default() };
        assert_eq!(read(&f, None, 100).events.len(), 1);

        // Finding words: in the person, the sentence, what it was done to, the address; every word must be
        // there; plain text, never a pattern; with the other filters and paged like the rest.
        let mut e = LogEvent::new(LogKind::Trash);
        e.at = now - 5;
        e.who = "jordan".into();
        e.who_id = "ujordan".into();
        e.place = "My files".into();
        e.paths = vec!["/Budget 2027.ods".into()];
        e.from = "192.0.2.14".into();
        write(&e);
        let find = |typed: &str, f: Filter| read(&Filter { words: find_words(typed), ..f }, None, 100).events;
        assert_eq!(find("budget 2027", Filter::default()).len(), 1, "words found, any case");
        assert_eq!(find("BUDGET jordan", Filter::default()).len(), 1, "in different parts");
        assert_eq!(find("192.0.2.14", Filter::default()).len(), 1, "the address");
        assert_eq!(find("budget riley", Filter::default()).len(), 0, "every word must be there");
        assert!(find("budget.*", Filter::default()).is_empty() && find("b?dget", Filter::default()).is_empty(), "not a pattern");
        assert_eq!(find("riley", Filter::default()).len(), 5);
        assert_eq!(find("riley", Filter { who: "ualice".into(), ..Default::default() }).len(), 0, "with the person filter");
        assert_eq!(find("budget", Filter { group: Some(LogGroup::SignIns), ..Default::default() }).len(), 0, "with the kind filter");
        assert_eq!(find("budget", Filter { from: now - 1, ..Default::default() }).len(), 0, "with the dates");
        assert_eq!(find("", Filter::default()).len(), 8, "nothing typed: everything");
        let mut seen = Vec::new();
        let mut before: Option<String> = None;
        loop {
            let p = read(&Filter { words: find_words("riley"), ..Default::default() }, before.as_deref(), 2);
            seen.extend(p.events);
            match p.next {
                Some(n) => before = Some(n),
                None => break,
            }
        }
        assert_eq!(seen.len(), 5, "paged through");
        assert!(seen.iter().all(|e| e.who == "riley"));
        // A long search is cut, by characters (not bytes, so letters of any script are safe).
        let long = "ä".repeat(FIND_MOST * 3);
        assert_eq!(find_words(&long)[0].chars().count(), FIND_MOST);
        assert!(find(&long, Filter::default()).is_empty());
        let f = Filter { from: now - 3 * 86400, until: now - 86400, ..Default::default() };
        assert_eq!(read(&f, None, 100).events.len(), 1, "one day");
        assert!(read(&Filter::default(), Some("../../x:1"), 100).events.len() == 8, "a cursor that isn't one is no cursor");
        store::TEST_ROOT.with(|r| *r.borrow_mut() = None);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn people_are_shown_by_their_full_names_when_the_log_is_read_and_found_by_either_name() {
        let root = std::env::temp_dir().join(format!("fileflop-test-log-names-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        store::TEST_ROOT.with(|r| *r.borrow_mut() = Some(root.clone()));
        std::fs::create_dir_all(store::homes_dir()).unwrap();
        let mut a = Accounts::default();
        let alice = a.add_user("alice@example.com", "Alice Example", None, crate::accounts::Role::Admin, None, &store::homes_dir()).unwrap();
        let riley = a.add_user("riley", "", None, crate::accounts::Role::Member, None, &store::homes_dir()).unwrap();
        let sam = a.add_user("sam@example.com", "Samuel Quill", None, crate::accounts::Role::Member, None, &store::homes_dir()).unwrap();
        let ev = |who: &User, kind: LogKind, to: &str, detail: &str| {
            let mut e = by(kind, who);
            e.to = to.into();
            e.detail = detail.into();
            e.paths = vec!["/plan.txt".into()];
            write(&e);
        };
        ev(&alice, LogKind::Upload, "", "");
        ev(&riley, LogKind::Upload, "", "");
        ev(&alice, LogKind::People, "sam@example.com", "Made admin");
        ev(&alice, LogKind::Shared, "sam@example.com", "can view");
        ev(&alice, LogKind::Settings, "sam@example.com", "A setting");
        // A group named like a person's sign-in name isn't that person.
        ev(&alice, LogKind::People, "sam@example.com", "Removed a group");
        // The file holds what was written then: no full names.
        let on_disk: String = days().iter().map(|d| std::fs::read_to_string(dir().join(format!("{d}.jsonl"))).unwrap()).collect();
        assert!(!on_disk.contains("Alice Example") && !on_disk.contains("who_name") && on_disk.contains("alice@example.com"), "{on_disk}");
        let read_all = |f: Filter| read(&f.knowing(&a), None, 100).events;
        let all = read_all(Filter::default());
        let upload = |who: &str| all.iter().find(|e| e.kind == LogKind::Upload && e.who == who).unwrap();
        assert_eq!((upload("alice@example.com").who_shown(), upload("alice@example.com").who_name.as_str()), ("Alice Example", "Alice Example"));
        assert_eq!(upload("riley").who_shown(), "riley", "no full name: the sign-in name");
        let made = all.iter().find(|e| e.detail == "Made admin").unwrap();
        assert_eq!((made.to.as_str(), made.to_name.as_str()), ("sam@example.com", "Samuel Quill"));
        assert_eq!(made.sentence(), "Made admin: Samuel Quill");
        assert!(all.iter().find(|e| e.kind == LogKind::Shared).unwrap().object().ends_with("with Samuel Quill"));
        assert!(all.iter().find(|e| e.detail == "A setting").unwrap().to_name.is_empty());
        assert!(all.iter().find(|e| e.detail == "Removed a group").unwrap().to_name.is_empty());
        // Found by either name, also together, and by the one it was done to.
        let found = |typed: &str| read_all(Filter { words: find_words(typed), ..Default::default() }).len();
        assert_eq!(found("alice@example.com"), 5);
        assert_eq!(found("Alice Example"), 5);
        assert_eq!(found("alice@example.com plan"), 5);
        assert_eq!(found("sam@example.com"), 4, "the sign-in name of the one it was done to");
        assert_eq!(found("quill"), 2, "and the full name of the one it was done to");
        // Without the accounts (or one that is gone) the log shows what it holds.
        let gone = read(&Filter::default(), None, 100).events;
        assert!(gone.iter().all(|e| e.who_name.is_empty() && e.to_name.is_empty()));
        // The person's own sign-ins.
        ev(&alice, LogKind::SignIn, "", "");
        assert!(mine(&alice, &a).events.iter().all(|e| e.who_shown() == "Alice Example"));
        let _ = sam;
        store::TEST_ROOT.with(|r| *r.borrow_mut() = None);
        let _ = std::fs::remove_dir_all(&root);
    }
}
