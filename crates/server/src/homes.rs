//! Where a person's "My files" are: in Fileflop's own storage (`<data>/homes/<id>`, as always), or in a folder
//! of a mounted source (a `Mount` of a folder or a network folder: a real folder on this server; FTP, S3 and
//! SMB storage are not, and can't hold anyone's files). An admin chooses it on the person's page, or a default
//! for new accounts gives it (`Template`, also `FILEFLOP_HOME_TEMPLATE`).
//!
//! - Kept as the mounted source's id and the path inside it (`User::home_in`); `User::home`, which everything
//!   else reads, is worked out from it at the start (`settle`) and at every change here, so a mounted
//!   source of the environment whose folder moved is followed.
//! - A home in a mounted source is never made under a bare mount point: when the source is away (its folder
//!   isn't there, a network folder isn't connected), the person is told their files can't be reached, and
//!   nothing is made anywhere (`make`). Only the home's own last folder is ever made, inside a folder of the
//!   source that is there.
//! - Two people never get one folder, nor one inside the other's, nor a folder that is (or holds, or lies in)
//!   a shared section or a whole mounted source (`is_free`).
//! - Nothing is moved or removed when a home changes: the old folder keeps its files (and its sharing links,
//!   kept in its `.fileflop`), and they are back when the person is given that folder again. Folders the
//!   person shared with other people end (they would otherwise point into the new place).

use crate::accounts::{Accounts, Mount, MountKind, User};
use fileflop_shared::model::OWN_DIR;
use fileflop_shared::users::{LOGIN_MARK, NAME_MARK};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Where a person's files were put, when not simply in Fileflop's own storage by default.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HomeIn {
    /// The mounted source's id; empty: Fileflop's own storage.
    pub mount: String,
    /// Inside the mounted source: "users/alice".
    pub path: String,
    /// Chosen by an admin on the person's page; else given by the default.
    pub by_hand: bool,
}

/// Where new users' files are made: `mount` empty is Fileflop's own storage.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Template {
    pub mount: String,
    /// "users/{name}".
    pub pattern: String,
}

pub const OWN_STORAGE: &str = "Fileflop's own storage";
const NOT_A_FOLDER: &str = "FTP, S3 and SMB storage isn't a folder on this server, so it can't hold someone's files.";

/// The words a person is told when their files are in a mounted source that is away.
pub fn away_words(source: &str) -> String {
    format!("Your files aren't reachable right now. They are kept on \"{source}\", which can't be reached at the moment. Try again later, and tell an admin if it lasts.")
}

/// The part of a sign-in name before the "@" (`alice@example.com`: `alice`); a name without one, whole.
pub fn local_part(name: &str) -> &str {
    name.split('@').next().unwrap_or(name)
}

/// One folder's name made from a person's name: a plain name, never `.`/`..`, a hidden name, a way out
/// or Fileflop's own folder. Names that aren't are refused, never changed into something else.
fn safe_part(v: &str, what: &str) -> Result<(), String> {
    let bad = v.is_empty() || v.trim() != v || v.starts_with('.') || v.chars().any(|c| c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')) || v.len() > 200;
    if bad || crate::ops::valid_name(v).is_err() {
        return Err(format!("{what} can't be the name of a folder."));
    }
    Ok(())
}

/// A pattern as typed: parts separated by "/", each a plain name or holding `{name}`/`{login}`, at least one
/// of those somewhere (else everyone would get one folder). Gives it tidied.
pub fn check_pattern(pattern: &str) -> Result<String, String> {
    let p = pattern.trim().trim_matches('/');
    if !p.contains(NAME_MARK) && !p.contains(LOGIN_MARK) {
        return Err(format!("The path needs {NAME_MARK} (the sign-in name before the @) somewhere, like users/{NAME_MARK}: else everyone would get the same folder."));
    }
    if p.chars().count() > 300 {
        return Err("That path is too long.".into());
    }
    for part in p.split('/') {
        let plain = part.replace(NAME_MARK, "n").replace(LOGIN_MARK, "n");
        if part.is_empty() || safe_part(&plain, "x").is_err() || plain.contains(['{', '}']) {
            return Err(format!("\"{part}\" can't be a folder of the path. Use plain names and {NAME_MARK}, like users/{NAME_MARK}."));
        }
    }
    Ok(p.to_string())
}

/// The pattern with a person's name put in: the path inside the mounted source.
pub fn fill(pattern: &str, sign_in_name: &str) -> Result<String, String> {
    let local = local_part(sign_in_name);
    safe_part(local, &format!("\"{local}\" (from the sign-in name {sign_in_name})"))?;
    if pattern.contains(LOGIN_MARK) {
        safe_part(sign_in_name, &format!("The sign-in name {sign_in_name}"))?;
    }
    Ok(pattern.replace(NAME_MARK, local).replace(LOGIN_MARK, sign_in_name))
}

/// The path inside `base` as it is on disk: a folder of the path that isn't there, while exactly one folder
/// differing only in capitals is, is that one ("Alice" from the old file server for "alice"). Only reads.
fn as_on_disk(base: &Path, rel: &str) -> String {
    let mut at = base.to_path_buf();
    let mut out: Vec<String> = Vec::new();
    for part in rel.split('/') {
        let mut name = part.to_string();
        // The names as listed (a file system that ignores capitals would say "users" is there for "Users").
        let listed: Vec<String> = std::fs::read_dir(&at).map(|rd| rd.flatten().filter(|e| e.path().is_dir()).filter_map(|e| e.file_name().into_string().ok()).collect()).unwrap_or_default();
        if !listed.iter().any(|n| n == part) {
            let same: Vec<&String> = listed.iter().filter(|n| n.to_lowercase() == part.to_lowercase()).collect();
            if same.len() == 1 {
                name = same[0].clone();
            }
        }
        at.push(&name);
        out.push(name);
    }
    out.join("/")
}

/// Why a mounted source can't hold someone's files; None: it can.
pub fn why_not(m: &Mount) -> Option<String> {
    if m.kind.is_remote() {
        return Some(NOT_A_FOLDER.into());
    }
    None
}

/// The words when a mounted source is away.
pub fn source_away(m: &Mount) -> String {
    format!("\"{}\" can't be reached right now: its folder isn't there, or the network folder isn't connected.", m.name)
}

/// Why the folders of a mounted source can't be looked at now; None: they can. (A network folder Fileflop
/// connects itself is connected first.)
pub fn reach_of_source(m: &Mount) -> Option<String> {
    let r = Reach::Source { name: m.name.clone(), folder: m.folder.clone(), kind: m.kind, nfs_source: m.nfs_source.clone(), home: m.folder.join("-"), by_hand: false };
    if m.kind == MountKind::Nfs && !m.nfs_source.is_empty() && !crate::nfs::is_connected(&m.folder) && crate::nfs::connect(&m.nfs_source, &m.folder).is_err() {
        return Some(source_away(m));
    }
    r.away().map(|_| source_away(m))
}

/// A mounted source that may hold someone's files, by its id.
pub fn source<'a>(a: &'a Accounts, id: &str) -> Result<&'a Mount, String> {
    let m = a.mounts.iter().find(|m| m.id == id).ok_or("That mounted source is gone.")?;
    match why_not(m) {
        Some(w) => Err(w),
        None => Ok(m),
    }
}

/// "Mounted source name / users/alice", or Fileflop's own storage.
pub fn shown(a: &Accounts, h: Option<&HomeIn>) -> String {
    match h.filter(|h| !h.mount.is_empty()) {
        None => OWN_STORAGE.into(),
        Some(h) => {
            let name = a.mounts.iter().find(|m| m.id == h.mount).map(|m| m.name.clone()).unwrap_or_else(|| "a mounted source that is gone".into());
            if h.path.is_empty() {
                name
            } else {
                format!("{name} / {}", h.path)
            }
        }
    }
}

/// Where the files of `h` are on disk; None: in a mounted source that is gone (or can't hold files).
pub fn path_of(a: &Accounts, user_id: &str, h: &HomeIn) -> Option<PathBuf> {
    if h.mount.is_empty() {
        return Some(crate::store::homes_dir().join(user_id));
    }
    source(a, &h.mount).ok().map(|m| fileflop_shared::model::abs(&m.folder, &h.path))
}

/// Works out `User::home` again for everyone whose place was chosen (after the environment set the mounted
/// sources). A home in a source that is gone keeps its last path: every request to it is refused (`reach`).
pub fn settle(a: &mut Accounts) {
    let found: Vec<(usize, PathBuf)> = a.users.iter().enumerate().filter_map(|(i, u)| Some((i, path_of(a, &u.id, u.home_in.as_ref()?)?))).collect();
    for (i, p) in found {
        a.users[i].home = p;
    }
}

/// Whether `folder` may be the files of `user`: nobody else's files (nor inside or around them), no shared
/// section (nor inside or around one), no whole mounted source nor one inside it, nothing of Fileflop's own.
pub fn is_free(a: &Accounts, user: &str, folder: &Path) -> Result<(), String> {
    let f = crate::accounts::real(folder);
    if f.components().any(|c| c.as_os_str() == OWN_DIR) {
        return Err("That folder is Fileflop's own.".into());
    }
    for own in crate::store::own_folders() {
        let own = crate::accounts::real(&own);
        if f.starts_with(&own) || own.starts_with(&f) {
            return Err("That folder holds Fileflop's own files (or lies inside them).".into());
        }
    }
    let homes = crate::accounts::real(&crate::store::homes_dir());
    if f.starts_with(&homes) && f != homes.join(user) || (f != homes.join(user) && homes.starts_with(&f)) {
        return Err("That folder is in Fileflop's own storage of people's files.".into());
    }
    for u in a.users.iter().filter(|u| u.id != user) {
        let h = crate::accounts::real(&u.home);
        if f == h {
            return Err(format!("That folder already holds {}'s files. Two people never share one.", u.shown_name()));
        }
        if f.starts_with(&h) {
            return Err(format!("That folder lies inside {}'s files.", u.shown_name()));
        }
        if h.starts_with(&f) {
            return Err(format!("{}'s files are inside that folder.", u.shown_name()));
        }
    }
    for s in &a.sections {
        let sf = crate::accounts::real(&s.folder);
        if f.starts_with(&sf) || sf.starts_with(&f) {
            return Err(format!("That folder is the shared section \"{}\", or lies inside it or around it.", s.name));
        }
    }
    for m in a.mounts.iter().filter(|m| !m.kind.is_remote()) {
        let mf = crate::accounts::real(&m.folder);
        if mf == f {
            return Err(format!("That is the whole mounted source \"{}\". Choose or make a folder inside it.", m.name));
        }
        if mf.starts_with(&f) {
            return Err(format!("The mounted source \"{}\" is inside that folder.", m.name));
        }
    }
    Ok(())
}

/// Where the default would put this person's files now: None for Fileflop's own storage; an error (in
/// words) when it can't be used for them. Only reads the disk.
pub fn by_default(a: &Accounts, user: &User) -> Result<Option<(HomeIn, PathBuf)>, String> {
    let t = &a.home_template;
    if t.mount.is_empty() {
        return Ok(None);
    }
    let m = source(a, &t.mount).map_err(|e| format!("The default place can't be used: {e}"))?;
    let rel = fill(&t.pattern, &user.name)?;
    let rel = as_on_disk(&m.folder, &rel);
    let path = fileflop_shared::model::abs(&m.folder, &rel);
    is_free(a, &user.id, &path)?;
    Ok(Some((HomeIn { mount: m.id.clone(), path: rel, by_hand: false }, path)))
}

/// A new account's place by the default, when there is one; the default can't be used for them: they keep
/// Fileflop's own storage, and the words say why (for the log and the sync's report).
pub fn place_new(a: &mut Accounts, id: &str) -> Option<String> {
    let i = a.users.iter().position(|u| u.id == id)?;
    match by_default(a, &a.users[i]) {
        Ok(None) => None,
        Ok(Some((h, path))) => {
            a.users[i].home_in = Some(h);
            a.users[i].home = path;
            None
        }
        Err(e) => {
            let u = &a.users[i];
            let words = format!("{}: the default place for files wasn't used: {e} Their files are in Fileflop's own storage until an admin sets a place on their page.", u.name);
            eprintln!("fileflop: {words}");
            Some(words)
        }
    }
}

/// What is needed to reach (and make) a person's files without holding the accounts.
#[derive(Clone, Debug)]
pub enum Reach {
    /// Fileflop's own storage (or a folder of before): made when it isn't there, as always.
    Own(PathBuf),
    /// A folder of a mounted source.
    /// `by_hand`: chosen on the person's page, so the folder was there; gone since, it is not made again.
    Source { name: String, folder: PathBuf, kind: MountKind, nfs_source: String, home: PathBuf, by_hand: bool },
    /// The mounted source is gone, or can't hold files: its name, or the words.
    Gone(String),
}

pub fn reach(a: &Accounts, user: &User) -> Reach {
    let u = a.user(&user.id).unwrap_or(user);
    let Some(h) = u.home_in.as_ref().filter(|h| !h.mount.is_empty()) else { return Reach::Own(u.home.clone()) };
    match source(a, &h.mount) {
        Ok(m) => Reach::Source { name: m.name.clone(), folder: m.folder.clone(), kind: m.kind, nfs_source: m.nfs_source.clone(), home: u.home.clone(), by_hand: h.by_hand },
        Err(_) => Reach::Gone("Your files aren't reachable right now: the storage they are kept on was taken away. Tell an admin.".into()),
    }
}

impl Reach {
    /// Why the files can't be reached now (only looks, connects nothing); None: they can, as far as can be told.
    pub fn away(&self) -> Option<String> {
        match self {
            Reach::Own(_) => None,
            Reach::Gone(words) => Some(words.clone()),
            Reach::Source { name, folder, kind, .. } => {
                // (An empty mounted source is taken as one whose volume isn't there: the folder it is
                // mounted at, on the server's own disk.)
                let there = folder.canonicalize().map(|f| f.is_dir()).unwrap_or(false) && std::fs::read_dir(folder).map(|mut d| d.next().is_some()).unwrap_or(false);
                // A network folder is only there when something is connected at it: else its folder is an
                // empty folder of this server's own disk.
                if !there || (*kind == MountKind::Nfs && !crate::nfs::is_connected(folder)) {
                    Some(away_words(name))
                } else {
                    None
                }
            }
        }
    }

    /// Makes sure the files' folder is there: Fileflop's own storage as always; in a mounted source only the
    /// home's own folder, inside a folder of the source that is there, and only while the source is there.
    /// Gives the folder; the words for the person when it can't be reached.
    pub fn make(&self) -> Result<PathBuf, String> {
        match self {
            Reach::Own(home) => {
                let _ = std::fs::create_dir_all(home);
                Ok(home.clone())
            }
            Reach::Gone(words) => Err(words.clone()),
            Reach::Source { name, folder, kind, nfs_source, home, by_hand } => {
                // A network folder Fileflop connects itself is connected when it is first needed.
                if *kind == MountKind::Nfs && !nfs_source.is_empty() && !crate::nfs::is_connected(folder) && crate::nfs::connect(nfs_source, folder).is_err() {
                    return Err(away_words(name));
                }
                if let Some(w) = self.away() {
                    return Err(w);
                }
                let top = folder.canonicalize().map_err(|_| away_words(name))?;
                let within = |p: &Path| p.starts_with(&top) && p != top && !p.strip_prefix(&top).map(|r| r.components().any(|c| c.as_os_str() == OWN_DIR)).unwrap_or(true);
                if let Ok(h) = home.canonicalize() {
                    return if within(&h) && h.is_dir() { Ok(h) } else { Err(away_words(name)) };
                }
                if *by_hand {
                    return Err(format!("Your files aren't reachable right now: their folder on \"{name}\" isn't there any more. Tell an admin."));
                }
                let parent = home.parent().and_then(|p| p.canonicalize().ok()).filter(|p| p.starts_with(&top) && p.is_dir());
                let Some(parent) = parent else {
                    return Err(format!("Your files aren't reachable right now: their folder on \"{name}\" isn't there, nor the folder above it. Tell an admin."));
                };
                let made = parent.join(home.file_name().unwrap_or_default());
                std::fs::create_dir(&made).map_err(|_| format!("Your files aren't reachable right now: their folder on \"{name}\" couldn't be made. Tell an admin."))?;
                made.canonicalize().ok().filter(|h| within(h)).ok_or_else(|| away_words(name))
            }
        }
    }
}

/// Makes sure a person's files are there (after the accounts are let go of); the words when not.
pub fn ready(accounts: &crate::http::Lock<Accounts>, user: &User) -> Result<PathBuf, String> {
    let r = reach(&accounts.lock().unwrap(), user);
    r.make()
}

/// Fileflop may write in `dir`: a file is made there and removed again.
pub fn writable(dir: &Path) -> bool {
    let probe = dir.join(format!(".fileflop-probe-{}", crate::accounts::new_id("")));
    let made = std::fs::OpenOptions::new().write(true).create_new(true).open(&probe).is_ok();
    if made {
        let _ = std::fs::remove_file(&probe);
    }
    made
}

/// Gives a person their files in `to` (None: Fileflop's own storage), checked; folders they shared with
/// others end. Nothing on disk is moved. Gives the words for the log.
pub fn set(a: &mut Accounts, id: &str, to: Option<HomeIn>) -> Result<String, String> {
    let i = a.users.iter().position(|u| u.id == id).ok_or("That user is gone.")?;
    let path = match &to {
        None => crate::store::homes_dir().join(id),
        Some(h) => path_of(a, id, h).ok_or("That mounted source is gone.")?,
    };
    if to.as_ref().is_some_and(|h| !h.mount.is_empty()) {
        is_free(a, id, &path)?;
    }
    let before = shown(a, a.users[i].home_in.as_ref());
    let moved = crate::accounts::real(&a.users[i].home) != crate::accounts::real(&path);
    if moved {
        a.leaves_home(id);
    }
    a.users[i].home = path;
    a.users[i].home_in = to;
    let after = shown(a, a.users[i].home_in.as_ref());
    let mut words = format!("Their files are now in {after} (they were in {before}; nothing was moved)");
    if moved {
        let ended = a.shares_removed(id, "");
        if !ended.is_empty() {
            words.push_str(&format!("; {} folder(s) they shared with others stopped being shared", ended.len()));
        }
    }
    Ok(words)
}

/// The default for new users, as typed: Fileflop's own storage (`mount` empty), or a mounted source that may
/// hold files and a pattern with `{name}`.
pub fn template_of(a: &Accounts, mount: &str, pattern: &str) -> Result<Template, String> {
    if mount.trim().is_empty() {
        return Ok(Template::default());
    }
    let m = source(a, mount.trim())?;
    Ok(Template { mount: m.id.clone(), pattern: check_pattern(pattern)? })
}

/// `FILEFLOP_HOME_TEMPLATE`: "<mounted source's name>/<pattern>", the name matched whatever the capitals
/// (the longest name that fits, as a name may hold "/"). Read after the environment's mounted sources.
pub fn from_env_value(a: &Accounts, value: &str) -> Result<Template, String> {
    let v = value.trim().trim_start_matches('/');
    let lower = v.to_lowercase();
    let mut best: Option<&Mount> = None;
    for m in &a.mounts {
        let n = m.name.to_lowercase();
        if lower.starts_with(&format!("{n}/")) && best.map(|b| b.name.len() < m.name.len()).unwrap_or(true) {
            best = Some(m);
        }
    }
    let m = best.ok_or("names no mounted source of Fileflop at its start (it is \"<mounted source's name>/users/{name}\").")?;
    template_of(a, &m.id, &v[m.name.len() + 1..])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_become_folders_only_when_safe() {
        assert_eq!(local_part("alice@example.com"), "alice");
        assert_eq!(local_part("riley"), "riley");
        assert_eq!(fill("users/{name}", "alice@example.com").unwrap(), "users/alice");
        assert_eq!(fill("users/{login}", "alice@example.com").unwrap(), "users/alice@example.com");
        assert_eq!(fill("{name}/files", "riley").unwrap(), "riley/files");
        for bad in ["..", ".alice@example.com", ".fileflop", "@example.com", "a:b"] {
            assert!(fill("users/{name}", bad).is_err(), "{bad}");
        }
        assert!(fill("users/{login}", "a/b").is_err());
        assert_eq!(check_pattern(" /users/{name}/ ").unwrap(), "users/{name}");
        for bad in ["users", "", "../{name}", "users/../{name}", ".hidden/{name}", "users//{name}", "users/{nam}", "users/{name}}", ".fileflop/{name}"] {
            assert!(check_pattern(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn only_folders_on_this_server_can_hold_someones_files() {
        for (kind, can) in [(MountKind::Folder, true), (MountKind::Nfs, true), (MountKind::Ftp, false), (MountKind::S3, false), (MountKind::Smb, false)] {
            let m = Mount { id: "m".into(), name: "M".into(), kind, folder: PathBuf::new(), nfs_source: String::new(), ftp: Default::default(), s3: Default::default(), smb: Default::default(), encrypt: false, sealed: false, writable: true, everyone: false, owner: String::new(), groups: Vec::new() };
            assert_eq!(why_not(&m).is_none(), can, "{kind:?}");
        }
    }

    #[test]
    fn a_folder_differing_only_in_capitals_is_taken_as_it_is() {
        let d = crate::tests::scratch("homes-case");
        std::fs::create_dir_all(d.join("Users/Alice")).unwrap();
        std::fs::create_dir_all(d.join("Users/riley")).unwrap();
        std::fs::create_dir_all(d.join("Users/RILEY")).unwrap();
        assert_eq!(as_on_disk(&d, "users/alice"), "Users/Alice");
        assert_eq!(as_on_disk(&d, "users/riley"), "Users/riley", "the exact one when it is there");
        assert_eq!(as_on_disk(&d, "users/casey"), "Users/casey", "a new one as it is written");
        std::fs::create_dir_all(d.join("Users/CASEY")).unwrap();
        std::fs::create_dir_all(d.join("Users/Casey")).unwrap();
        // (Only where the file system tells capitals apart, as Linux does; a Mac's doesn't.)
        if !d.join("users").exists() {
            assert_eq!(as_on_disk(&d, "users/casey"), "Users/casey", "two that differ in capitals: none is taken");
        }
    }
}
