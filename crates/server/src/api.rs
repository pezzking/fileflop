//! What the page asks the server: `/api/...`. Every path in a request is checked here against the
//! folders the signed-in person has, after links are followed; nothing outside them is touched.

use crate::accounts::{self, Mount, MountKind as AMount, Role, Root, Section, User};
use crate::http::{self, json, problem, read_json, respond, signed_in, Answer, App};
use crate::model::{self, Entry, Kind, OWN_DIR};
use crate::share::{header, inside, send_file, url_encode};
use crate::{nfs, ops, remote, sealed, store, thumbs};
use fileflop_shared::api::*;
use fileflop_shared::pad::{PadFile, PadNew, PadPin, PadRef, PadRename, PadSend};
use fileflop_shared::meta::{Link, Meta, Prefs, ServerSettings};
use std::io::Read;
use std::path::{Path, PathBuf};
use tiny_http::{Method, Request, Response};

/// The whole of a folder is read up to this many files and folders.
const INDEX_CAP: usize = 300_000;
/// Working out a folder's size stops after this long, or after looking at this many things.
const SIZE_TIME: std::time::Duration = std::time::Duration::from_secs(4);
const SIZE_ITEMS: usize = 1_000_000;
/// A text file shows at most this much.
const TEXT_BYTES: usize = 300_000;
/// A zip file's list shows at most this many entries.
const ZIP_CAP: usize = 5000;

pub(crate) const LOOK_ONLY: &str = "You can look here, but not change anything.";
pub(crate) const NEED_CURRENT: &str = "Type your current password too. Your own password is changed in My settings.";
pub(crate) const WRONG_CURRENT: &str = "Your current password isn't right. Nothing was changed.";
pub(crate) const NO_UPLOAD: &str = "You may not upload or add new files and folders. Ask an admin.";
pub(crate) const NO_DOWNLOAD: &str = "You may not download files. You can still look at them. Ask an admin.";
const NO_LINKS: &str = "You may not make sharing links. Ask an admin.";
const NO_PAD: &str = "You may not use the Scratchpad. Ask an admin.";
pub(crate) const NO_ADD_STORAGE: &str = "Only admins add external storage here. Ask an admin to connect it for you.";
pub(crate) const NO_HOME: &str = "My files is switched off here: work in the shared places you were given. Ask an admin if you need your own files.";
const NO_PURGE: &str = "You may not empty the trash or delete things for good. Ask an admin.";
const GONE: &str = "That isn't there any more.";

pub(crate) fn bad(text: impl AsRef<str>) -> Answer {
    problem(400, text.as_ref())
}
fn refused() -> Answer {
    problem(403, "You may not do that.")
}
pub(crate) fn gone() -> Answer {
    problem(404, GONE)
}

/// What this person may do now, as the accounts have it.
pub(crate) fn rights(app: &App, user: &User) -> Rights {
    app.accounts.lock().unwrap().rights_of(&user.id)
}

/// Ok when `ok`; else 403 with the sentence.
pub(crate) fn need(ok: bool, text: &str) -> Result<(), Answer> {
    if ok {
        Ok(())
    } else {
        Err(problem(403, text))
    }
}

/// The storage quota of a place, in bytes, when it has one: a person's own files (theirs, their groups', or the
/// one for everyone's; also for a folder of them shared with someone) or a shared section. Mounts have none.
pub(crate) fn quota_of(app: &App, p: &Place) -> Option<u64> {
    let a = app.accounts.lock().unwrap();
    let mb = match p.root.kind {
        accounts::RootKind::Home | accounts::RootKind::Shared if !p.root.owner.is_empty() => a.space_of(&p.root.owner),
        accounts::RootKind::Section => a.sections.iter().find(|s| s.id == p.root.id).map(|s| s.quota_mb).unwrap_or(0),
        _ => 0,
    };
    (mb > 0).then(|| mb.saturating_mul(1_000_000))
}

/// How much room is left in a place with a quota (for a folder shared with the person: the owner's files), and
/// the quota; None: no quota, or the place is too big to count now and isn't counted yet (room.rs), so nothing
/// is refused for it. Fileflop's own folder (the trash) counts too.
pub(crate) fn room_left(app: &App, p: &Place) -> Result<Option<(u64, u64)>, Answer> {
    Ok(room_within(app, p, std::time::Duration::ZERO))
}

/// The same, with a figure younger than `fresh` used as it is.
fn room_within(app: &App, p: &Place, fresh: std::time::Duration) -> Option<(u64, u64)> {
    let limit = quota_of(app, p)?;
    match crate::room::used(&p.base, fresh) {
        crate::room::Used::Known(used) => Some((limit.saturating_sub(used), limit)),
        crate::room::Used::NotYet => None,
    }
}

/// How long what a place was counted to hold is used for the next uploads into it.
const COUNTED: std::time::Duration = std::time::Duration::from_secs(20);

/// The same for an upload, of which many come one after the other: the place is counted once in a while, not for
/// every file (counted anew when something else changed there, and before saying there is no room).
pub(crate) fn room_for_upload(app: &App, p: &Place, adding: Option<u64>) -> Result<Option<(u64, u64)>, Answer> {
    // (An upload that doesn't say how big it is may take all there is, so for that one it is counted.)
    let fresh = if adding.is_some() { COUNTED } else { std::time::Duration::ZERO };
    let room = room_within(app, p, fresh);
    if let Some((left, _)) = room {
        if adding.is_some_and(|n| n > left) {
            return Ok(room_within(app, p, std::time::Duration::ZERO));
        }
    }
    Ok(room)
}

/// The words for a place that has no room for what comes: whose files or which section, what it may hold and
/// what is left.
pub(crate) fn no_room(p: &Place, left: u64, limit: u64) -> Answer {
    let (limit, left) = (model::human_size(limit), model::human_size(left));
    let text = match p.root.kind {
        accounts::RootKind::Shared => format!("That doesn't fit. {}'s files may hold {limit}, and {left} is left.", p.root.owner_name),
        accounts::RootKind::Section => format!("That doesn't fit. \"{}\" may hold {limit}, and {left} is left.", p.root.name),
        _ => format!("That doesn't fit. Your files may hold {limit}, and {left} is left."),
    };
    problem(403, &text)
}

/// Refuses when `adding` bytes don't fit in the place.
fn fits(app: &App, p: &Place, adding: u64) -> Result<(), Answer> {
    match room_left(app, p)? {
        Some((left, limit)) if adding > left => Err(no_room(p, left, limit)),
        _ => Ok(()),
    }
}

/// Refuses when these files and folders don't fit in the place; gives what they hold when it was counted (only
/// where there is a quota), to be added to the place's figure once they are there.
fn fits_paths(app: &App, p: &Place, paths: &[PathBuf]) -> Result<Option<u64>, Answer> {
    let Some((left, limit)) = room_left(app, p)? else { return Ok(None) };
    let adding = size_of(paths)?;
    if adding > left {
        return Err(no_room(p, left, limit));
    }
    Ok(Some(adding))
}

/// What was counted to come into a place came in: added to its figure (all of it went through), or the place
/// is counted again (some of it didn't).
fn added(p: &Place, adding: Option<u64>, all: bool) {
    match adding {
        Some(n) if all => crate::room::came_in(&p.base, n),
        Some(_) => crate::room::changed(&p.base),
        None => {}
    }
}

/// How much files and folders hold together (links not followed); refused when it can't be counted.
fn size_of(paths: &[PathBuf]) -> Result<u64, Answer> {
    let mut total = 0u64;
    for path in paths {
        let md = std::fs::symlink_metadata(path).map_err(|_| gone())?;
        if md.is_dir() {
            let s = ops::folder_size(path, SIZE_TIME, SIZE_ITEMS);
            if !s.complete {
                return Err(problem(403, "That is too much to count against the storage quota. Ask an admin."));
            }
            total += s.bytes;
        } else {
            total += md.len();
        }
    }
    Ok(total)
}

/// How full a place of the person is and whether new files there are encrypted (`GET /api/room?root=`), for the
/// foot of the side list. A place too big to count now isn't waited for (room.rs), nor a disk that doesn't answer.
fn room(req: Request, app: &App, user: &User) {
    let r = place_of(&req, app, user).map(|p| room_of(app, &p));
    reply(req, r);
}

pub(crate) fn room_of(app: &App, p: &Place) -> Room {
    let limit = quota_of(app, p);
    let used = limit.and_then(|_| match crate::room::used(&p.base, COUNTED) {
        crate::room::Used::Known(n) => Some(n),
        crate::room::Used::NotYet => None,
    });
    let whose = match p.root.kind {
        accounts::RootKind::Shared if limit.is_some() => format!("{}'s files", p.root.owner_name),
        accounts::RootKind::Section => p.root.name.clone(),
        _ => String::new(),
    };
    let encrypted = model::sealing_of(&p.folder) == Some(true);
    // Which place of the Encryption page it is part of (convert.rs): its own, or Fileflop's own storage for a
    // section kept there without a switch of its own, or everyone's own files; and the folder the check names it by.
    let real = |f: &Path| f.canonicalize().unwrap_or_else(|_| f.to_path_buf());
    let in_own = [store::homes_dir(), store::sections_dir()].iter().any(|o| p.base.starts_with(real(o)));
    let (spot, folders) = match p.root.kind {
        accounts::RootKind::Section => {
            let sealed = app.accounts.lock().unwrap().sections.iter().any(|s| s.id == p.root.id && s.sealed);
            (if sealed || !in_own { format!("s:{}", p.root.id) } else { "own".to_string() }, vec![p.folder.clone()])
        }
        accounts::RootKind::Mount => (format!("m:{}", p.root.id), Vec::new()),
        _ => (crate::convert::PEOPLE.to_string(), vec![p.base.clone()].into_iter().chain(accounts::home_on_disk(&p.root.owner_home)).collect()),
    };
    let encryption_note = crate::convert::note_for(&app.convert, &spot, &folders, in_own, encrypted);
    Room { limit, used, whose, disk: crate::room::disk(&p.folder), encrypted, encryption_note }
}

pub(crate) fn reply<T: serde::Serialize>(req: Request, result: Result<T, Answer>) {
    match result {
        Ok(v) => respond(req, json(&v)),
        Err(a) => respond(req, a),
    }
}

pub(crate) fn q(req: &Request, name: &str) -> String {
    http::query(req, name).unwrap_or_default()
}

// ───────────────────────── who and where ─────────────────────────

fn me(a: &accounts::Accounts, u: &User) -> Me {
    Me { maintainer: u.role == Role::Maintainer, audit_log: a.may_read_audit_log(&u.id), id: u.id.clone(), name: u.name.clone(), display: u.display.clone(), admin: u.is_admin(), has_password: u.password.is_some(), linked: u.has_oidc(), directory: u.has_ldap() }
}

fn kind(k: accounts::RootKind) -> RootKind {
    match k {
        accounts::RootKind::Home => RootKind::Home,
        accounts::RootKind::Section => RootKind::Section,
        accounts::RootKind::Mount => RootKind::Mount,
        accounts::RootKind::Shared => RootKind::Shared,
    }
}

/// A folder of the person, ready to use: its real place, with links followed.
pub(crate) struct Place {
    pub(crate) root: Root,
    pub(crate) folder: PathBuf,
    /// Where the notes about its files and its trash are kept, with links followed: the folder itself, or
    /// for a folder shared with the person, the owner's home (`folder` lies inside it).
    pub(crate) base: PathBuf,
    /// Comments are switched on (else their counts are left out).
    pub(crate) comments: bool,
}

impl Place {
    pub(crate) fn writable(&self) -> Result<(), Answer> {
        if self.root.writable {
            Ok(())
        } else {
            Err(problem(403, LOOK_ONLY))
        }
    }

    /// Things only the owner of a folder does: the trash, sharing links, sharing it on.
    fn owners_only(&self) -> Result<(), Answer> {
        if self.root.kind == accounts::RootKind::Shared {
            Err(problem(403, crate::sharing::OWNERS_ONLY))
        } else {
            Ok(())
        }
    }

    fn shared(&self) -> bool {
        self.root.kind == accounts::RootKind::Shared
    }

    /// A thing of a collection someone shared with the person, read through it (`collections::thing_at`):
    /// the place's top is the thing, and only reading goes this way.
    pub(crate) fn lent(&self) -> bool {
        self.root.id.starts_with(fileflop_shared::collections::ROOT_MARK)
    }

    /// Where a real path is, as the notes and the trash name it: inside `base`.
    pub(crate) fn noted(&self, real: &Path) -> String {
        model::rel(&self.base, real)
    }

    /// The notes about the files, as this person sees them here (through a share: only what is inside
    /// the shared folder, named from it, and none of the owner's trash or links).
    pub(crate) fn meta(&self) -> Meta {
        let mut all = Meta::load(&self.base);
        if self.comments {
            all.comments = crate::comments::counts(&self.base);
        }
        if self.shared() {
            crate::sharing::seen_through(&all, &self.noted(&self.folder))
        } else {
            all
        }
    }

    /// An existing file or folder inside, from the path the page sent ("/" is the folder itself).
    pub(crate) fn find(&self, path: &str) -> Result<PathBuf, Answer> {
        inside(&self.folder, &model::abs(&self.folder, path)).ok_or_else(gone)
    }

    /// A new name inside an existing folder of this place.
    fn new_in(&self, dir: &str, name: &str) -> Result<PathBuf, Answer> {
        ops::valid_name(name).map_err(bad)?;
        let dir = self.find(dir)?;
        if !dir.is_dir() {
            return Err(gone());
        }
        Ok(dir.join(name.trim()))
    }

    /// What the page calls a real path: "/" and the parts below the folder.
    pub(crate) fn virt(&self, real: &Path) -> PathBuf {
        PathBuf::from(format!("/{}", model::rel(&self.folder, real)))
    }

    pub(crate) fn entry(&self, mut e: Entry) -> Entry {
        e.path = self.virt(&e.path);
        e
    }
}

pub(crate) fn place(app: &App, user: &User, id: &str) -> Result<Place, Answer> {
    let (root, managed) = {
        let a = app.accounts.lock().unwrap();
        let found = a.roots_for(user).into_iter().find(|r| r.id == id);
        // (The person's own home, while they have no own files: said plainly, not as a stranger's folder.)
        let root = found.ok_or_else(|| if id == format!("home-{}", user.id) { problem(403, NO_HOME) } else { problem(404, "That folder isn't one of yours.") })?;
        let managed = a.mounts.iter().find(|m| m.id == id && m.kind == AMount::Nfs && !m.nfs_source.is_empty()).map(|m| m.nfs_source.clone());
        (root, managed)
    };
    if root.kind == accounts::RootKind::Home {
        // (Never made under a mounted source that is away: homes.rs.)
        crate::homes::ready(&app.accounts, user).map_err(|e| problem(503, &e))?;
    }
    // A network folder that Fileflop connects itself is connected when it is first opened.
    if let Some(source) = managed {
        if !nfs::is_connected(&root.folder) {
            nfs::connect(&source, &root.folder).map_err(|e| problem(503, &format!("\"{}\" couldn't be connected. {e}", root.name)))?;
            // (Where encrypted files are known is said again, now that this folder is there.)
            app.accounts.lock().unwrap().sync_sealed_roots();
        }
    }
    // A place whose files are encrypted must be known as such before anything in it is listed or written
    // (accounts.rs leaves out a folder it couldn't reach when it last looked): said again now, and refused when
    // it still isn't, so nothing is written readable there by mistake.
    {
        let a = app.accounts.lock().unwrap();
        if a.wants_sealing(&root.folder) && root.folder.canonicalize().ok().and_then(|f| model::sealing_of(&f)).is_none() {
            a.sync_sealed_roots();
            if root.folder.canonicalize().ok().and_then(|f| model::sealing_of(&f)).is_none() {
                return Err(problem(503, &format!("\"{}\" can't be reached right now.", root.name)));
            }
        }
    }
    if root.kind == accounts::RootKind::Shared {
        // Someone else's folder: it must be really inside their home, after links are followed, and not
        // the home itself. Everything below is then checked against the shared folder alone.
        let gone = || problem(404, crate::sharing::NOT_THERE);
        let base = root.owner_home.canonicalize().map_err(|_| gone())?;
        let folder = inside(&base, &root.folder).filter(|f| *f != base && f.is_dir()).ok_or_else(gone)?;
        return Ok(Place { root, folder, base, comments: app.settings.lock().unwrap().comments });
    }
    let folder = root.folder.canonicalize().map_err(|_| problem(503, &format!("The folder of \"{}\" can't be reached right now.", root.name)))?;
    if !folder.is_dir() {
        return Err(problem(503, &format!("The folder of \"{}\" can't be reached right now.", root.name)));
    }
    Ok(Place { root, base: folder.clone(), folder, comments: app.settings.lock().unwrap().comments })
}

fn place_of(req: &Request, app: &App, user: &User) -> Result<Place, Answer> {
    place(app, user, &q(req, "root"))
}

/// The place and real path a request names (`root`, `path`), checked: in one of the person's places, or
/// a thing of a collection being shown (`collections::thing_at`), found and checked in its own place.
/// Only for reading.
pub(crate) fn place_and_path(app: &App, user: &User, root: &str, path: &str) -> Result<(Place, PathBuf), Answer> {
    if let Some(collection) = root.strip_prefix(fileflop_shared::collections::ROOT_MARK) {
        return crate::collections::thing_at(app, user, collection, path);
    }
    let p = place(app, user, root)?;
    let real = p.find(path)?;
    Ok((p, real))
}

pub(crate) fn item_of(req: &Request, app: &App, user: &User) -> Result<(Place, PathBuf), Answer> {
    place_and_path(app, user, &q(req, "root"), &q(req, "path"))
}

/// A scratch folder of its own under `work`, removed when dropped.
pub(crate) struct Scratch(pub(crate) PathBuf);

impl Scratch {
    pub(crate) fn new() -> Result<Scratch, Answer> {
        let dir = store::work_dir().join(accounts::new_id("w"));
        std::fs::create_dir_all(&dir).map_err(|_| problem(500, "The server has no room to work."))?;
        Ok(Scratch(dir))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Writes a request's body to a file.
fn save_body(req: &mut Request, to: &Path) -> Result<u64, Answer> {
    let mut f = std::fs::File::create(to).map_err(|_| problem(500, "The server has no room to work."))?;
    let n = std::io::copy(req.as_reader(), &mut f).map_err(|_| bad("The upload didn't arrive whole."))?;
    whole(req, n)
}

/// Writes a request's body to a file, sealed (sealed.rs).
fn save_body_sealed(req: &mut Request, to: &Path, key: &sealed::Key) -> Result<u64, Answer> {
    let room = |_| problem(500, "The server has no room to work.");
    let f = std::fs::File::create(to).map_err(room)?;
    let mut w = sealed::SealWriter::new(std::io::BufWriter::new(f), key).map_err(room)?;
    let n = std::io::copy(req.as_reader(), &mut w).map_err(|_| bad("The upload didn't arrive whole."))?;
    w.finish().map_err(room)?;
    whole(req, n)
}

/// A body cut off on its way (the upload was cancelled, the connection broke) ends early without an error:
/// it is refused when it is shorter than it said, so nothing half is kept.
fn whole(req: &Request, n: u64) -> Result<u64, Answer> {
    match req.body_length() {
        Some(said) if said as u64 != n => Err(bad("The upload didn't arrive whole.")),
        _ => Ok(n),
    }
}

// ───────────────────────── the start ─────────────────────────

fn state(app: &App, user: Option<&User>, req: &Request) -> State {
    let (first_run, provider, directory, sign_in_first, mut roots, remotes, reach, me) = {
        let a = app.accounts.lock().unwrap();
        let roots: Vec<RootInfo> = user.map(|u| a.roots_for(u).into_iter().map(|r| RootInfo { away: String::new(), id: r.id, name: r.name, kind: kind(r.kind), writable: r.writable, owner: r.owner_name }).collect()).unwrap_or_default();
        let remotes = user.map(|u| a.remote_mounts_for(u).into_iter().map(|m| RemoteInfo { id: m.id, name: m.name, writable: m.writable, kind: shared_kind(m.kind) }).collect()).unwrap_or_default();
        (a.users.is_empty(), a.provider.enabled, a.ldap.enabled, a.sign_in_first, roots, remotes, user.map(|u| crate::homes::reach(&a, u)), user.map(|u| me(&a, u)))
    };
    // Whether the person's own files can be reached, looked at without holding the accounts (homes.rs).
    if let (Some(u), Some(reach)) = (user, reach) {
        if let Some(r) = roots.iter_mut().find(|r| r.id == format!("home-{}", u.id)) {
            r.away = reach.away().unwrap_or_default();
        }
    }
    let allowed = app.helpers();
    let all = [Kind::Image, Kind::ImageExtra, Kind::Video, Kind::Pdf, Kind::Doc, Kind::Sheet, Kind::Slides, Kind::Model3d];
    State {
        version: env!("CARGO_PKG_VERSION").into(),
        newest: user.filter(|u| u.is_admin()).and_then(|_| crate::newer::newest(app)),
        first_run,
        me,
        roots,
        remotes,
        prefs: user.map(|u| store::prefs_for(&u.id, &app.settings.lock().unwrap().start)).unwrap_or_default(),
        // (Before signing in: none of the settings, but whether addresses are on (plan 052: the page keeps one
        // through a provider's sign-in only then); the name and looks are in `looks`.)
        server: if user.is_some() { crate::control::settings_shown(app) } else { ServerSettings { addresses: crate::control::addresses_on(app), ..ServerSettings::default() } },
        helpers: app.found.list().into_iter().map(|(key, name, what, found)| HelperInfo { key: key.into(), name: name.into(), what: what.into(), found: found.is_some() }).collect(),
        thumb_kinds: all.into_iter().filter(|k| thumbs::can_thumbnail(*k, &allowed)).collect(),
        provider,
        directory,
        sign_in_first,
        public_url: app.public_url.clone(),
        sign_in_error: if user.is_none() { http::provider_error(app, req) } else { None },
        rights: user.map(|u| switched(app, rights(app, u))).unwrap_or_default(),
        mail: user.map(|u| crate::mail::info(app, u)).unwrap_or_default(),
        looks: crate::control::looks(app),
        editors: if user.is_some() { crate::editors::infos(app.helpers().soffice.is_some()) } else { Vec::new() },
    }
}

/// What a person may do, less the features switched off for everyone (so the page hides them).
fn switched(app: &App, mut r: Rights) -> Rights {
    let s = app.settings.lock().unwrap();
    r.links &= s.sharing;
    r.pad &= s.pads;
    r
}

fn first_run(mut req: Request, app: &App) {
    let body: FirstRun = match read_json(&mut req) {
        Ok(b) => b,
        Err(a) => return respond(req, a),
    };
    let made = {
        let mut a = app.accounts.lock().unwrap();
        if !a.users.is_empty() {
            Err(refused())
        } else if body.password.chars().count() < accounts::MIN_PASSWORD {
            Err(bad(format!("A password needs at least {} characters.", accounts::MIN_PASSWORD)))
        } else {
            let name = if body.name.trim().is_empty() { "admin" } else { body.name.trim() };
            match a.add_user(name, "", Some(&body.password), Role::Admin, None, &store::homes_dir()) {
                Ok(u) => match a.save() {
                    Ok(()) => Ok(u),
                    Err(e) => {
                        a.users.clear();
                        Err(problem(500, &format!("The account couldn't be saved: {e}")))
                    }
                },
                Err(e) => Err(bad(e)),
            }
        }
    };
    let user = match made {
        Ok(u) => u,
        Err(a) => return respond(req, a),
    };
    let _ = crate::homes::ready(&app.accounts, &user);
    crate::log::signed_in(&user, &crate::log::address(&req), "made the first admin");
    // (Where files are encrypted and there is no key to do it with, no sample files: nothing is written
    // readable there.)
    let home = user.home.canonicalize().unwrap_or_else(|_| user.home.clone());
    if body.samples && sealed::target(&home.join("sample")).is_ok() {
        let mut meta = crate::demo::seed(&user.home);
        // Nothing is shared until the person asks for it.
        meta.links.clear();
        if let Err(e) = meta.save(&user.home) {
            eprintln!("fileflop: the notes of the sample files couldn't be written: {e}");
        }
        // They are written like any files, and sealed where files are encrypted.
        if let Err(e) = sealed::seal_tree(&home) {
            eprintln!("fileflop: the sample files couldn't be encrypted: {e}");
        }
    }
    // (The sample files, and the new home, are read for searching inside them.)
    app.search.jobs.everything();
    let cookie = http::start_session(app, &user.id);
    let s = state(app, Some(&user), &req);
    respond(req, json(&s).with_header(cookie));
}

fn sign_in(mut req: Request, app: &App) {
    let body: SignIn = match read_json(&mut req) {
        Ok(b) => b,
        Err(a) => return respond(req, a),
    };
    // Too many refused sign-ins from this address: it waits, and the password isn't even looked at.
    let from = crate::log::address(&req);
    if !crate::log::may_try(&from) {
        return respond(req, problem(429, crate::log::SLOWED));
    }
    // (The check is slow on purpose; it runs without holding the accounts.)
    let accounts = app.accounts.lock().unwrap().clone();
    // A Fileflop password first, then the LDAP directory (also when the name has a Fileflop account).
    let checked = match accounts.check_password(&body.name, &body.password) {
        Err(e) if e == accounts::WRONG && accounts.ldap.enabled => crate::ldap::sign_in_here(app, &accounts.ldap, &body.name, &body.password),
        other => other,
    };
    match checked {
        Ok(user) => {
            crate::log::signed_in(&user, &from, "");
            let cookie = http::start_session(app, &user.id);
            let s = state(app, Some(&user), &req);
            respond(req, json(&s).with_header(cookie));
        }
        Err(e) => {
            crate::log::refused(&accounts, &body.name, &from, &crate::log::refusal_detail(&e, ""));
            // (Someone who waits for approval typed the right password: no reason to slow them down.)
            if e != accounts::WAITING {
                crate::log::count_refused(&from);
            }
            respond(req, problem(401, &e))
        }
    }
}

// ───────────────────────── reading ─────────────────────────

enum Listing {
    Entries,
    About,
    Both,
    Page,
}

/// The browser normally asks for both in one pass. About alone is for columns enabled later.
fn list(req: Request, app: &App, user: &User, wanted: Listing) {
    let answer = (|| -> Result<Answer, Answer> {
        let p = place_of(&req, app, user)?;
        let dir = p.find(&q(&req, "path"))?;
        if !dir.is_dir() {
            return Err(gone());
        }
        if !matches!(wanted, Listing::About) {
            app.hub.showing(&user.id, &http::page_of(&req), &dir);
        }
        let _timer = crate::performance::LIST.time();
        let cursor = matches!(wanted, Listing::Page).then(|| q(&req, "cursor"));
        let batch = app.hub.listings.read(&dir, q(&req, "hidden") == "1", cursor.as_deref())
            .map_err(|_| refused())?;
        let mut all = batch.rows;
        // Apply the same boundary before looking up authors and before returning entries.
        if p.shared() {
            all.retain(|(e, _)| inside(&p.folder, &e.path).is_some());
        }
        let entries = |items: Vec<(model::Entry, u64)>| items.into_iter().map(|(e, _)| p.entry(e)).collect::<Vec<_>>();
        Ok(match wanted {
            Listing::Page => {
                let about = (q(&req, "about") == "1").then(|| crate::authors::about(app, &p, &all));
                json(&fileflop_shared::columns::Page { entries: entries(all), about, next: batch.next, append: batch.append })
            }
            Listing::Entries => json(&entries(all)),
            Listing::About => json(&crate::authors::about(app, &p, &all)),
            Listing::Both => {
                let about = crate::authors::about(app, &p, &all);
                json(&fileflop_shared::columns::Listing { entries: entries(all), about })
            }
        })
    })();
    respond(req, answer.unwrap_or_else(|error| error));
}

fn index(req: Request, app: &App, user: &User) {
    let r = place_of(&req, app, user).map(|p| model::walk(&p.folder, q(&req, "hidden") == "1", INDEX_CAP).into_iter().map(|e| p.entry(e)).collect::<Vec<_>>());
    reply(req, r);
}

/// How much a folder holds, worked out when the page asks (a click): links not followed, and never longer
/// than `SIZE_TIME` or `SIZE_ITEMS` things looked at; past that the answer says it isn't complete.
fn size(req: Request, app: &App, user: &User) {
    let r = (|| {
        let (_, dir) = item_of(&req, app, user)?;
        if !dir.is_dir() {
            return Err(gone());
        }
        Ok(ops::folder_size(&dir, SIZE_TIME, SIZE_ITEMS))
    })();
    reply(req, r);
}

fn meta(req: Request, app: &App, user: &User) {
    let r = place_of(&req, app, user).map(|p| p.meta());
    reply(req, r);
}

fn picture(req: Request, app: &App, user: &User, edge: u32) {
    let r = (|| {
        let (p, path) = item_of(&req, app, user)?;
        // (Through a collection shared with the person, looking at a picture is written down; a thumbnail isn't.)
        if p.lent() && edge == thumbs::PREVIEW_EDGE {
            crate::collection_share::noted(user, &p, &path, true);
        }
        let name = model::shown_name(&path);
        let k = model::kind_of(&name, path.is_dir());
        thumbs::small_picture(&path, k, edge, &app.helpers(), store::cache_path().as_deref()).map_err(|no| match no {
            // (The page asks again a little later.)
            thumbs::NoPicture::Busy => problem(503, "Pictures are being made for others right now. Try again in a moment.").with_header(header("Retry-After", "2")),
            thumbs::NoPicture::Cannot => problem(404, "No picture can be made of this."),
        })
    })();
    match r {
        Ok(made) => {
            let kind = thumbs::picture_type(&made);
            respond(req, Response::from_data(made).with_header(header("Content-Type", kind)).with_header(header("Cache-Control", "private, max-age=3600")))
        }
        Err(a) => respond(req, a),
    }
}

fn detail(req: Request, app: &App, user: &User) {
    let r = (|| {
        let (p, path) = item_of(&req, app, user)?;
        Ok(detail_of(app, &p, &path))
    })();
    reply(req, r);
}

/// What the details panel says of a file found and checked in `p` (the page's, and an agent's: mcp_more.rs).
pub(crate) fn detail_of(app: &App, p: &Place, path: &Path) -> Detail {
    let name = model::shown_name(path);
    let mut d = crate::authors::detail(app, p, path);
    // Through a collection shared with the person: nothing the file doesn't tell itself (not who made it).
    if p.lent() {
        d.made_by = None;
        d.changed_by = None;
    }
    match model::kind_of(&name, path.is_dir()) {
        Kind::Image => {
            d.size = thumbs::dimensions(path);
            d.photo = thumbs::photo_details(path);
        }
        Kind::Model3d => {
            if let Some(m) = sealed::read_any(path, 60_000_000).ok().and_then(|b| crate::stl::parse(&b).ok()) {
                d.model = Some((m.tris.len(), m.bounds()));
            }
        }
        _ => {}
    }
    d
}

#[derive(serde::Serialize)]
struct Text {
    text: String,
    cut: bool,
    /// Its start looks like something other than text (`opening::looks_binary`): the page downloads a file
    /// of no known kind instead of showing it.
    binary: bool,
}

fn text(req: Request, app: &App, user: &User) {
    let r = (|| {
        let (p, path) = item_of(&req, app, user)?;
        if p.lent() {
            crate::collection_share::noted(user, &p, &path, true);
        }
        let (f, _) = sealed::open_any(&path).map_err(unread)?;
        let mut bytes = Vec::new();
        f.take(TEXT_BYTES as u64 + 1).read_to_end(&mut bytes).map_err(|e| bad(format!("This file couldn't be read: {e}")))?;
        let cut = bytes.len() > TEXT_BYTES;
        bytes.truncate(TEXT_BYTES);
        let binary = fileflop_shared::opening::looks_binary(&bytes[..bytes.len().min(model::HEAD_BYTES)]);
        // (A file of no known kind that isn't text: only that is said, the page downloads it.)
        if binary && model::kind_of(&model::shown_name(&path), false) == Kind::Other {
            return Ok(Text { text: String::new(), cut: false, binary });
        }
        // (`tabs=1`: kept, for a table of values read in the page.)
        let text = String::from_utf8_lossy(&bytes);
        let text = if q(&req, "tabs") == "1" { text.into_owned() } else { text.replace('\t', "    ") };
        Ok(Text { text, cut, binary })
    })();
    reply(req, r);
}

/// The first lines of a text file, for its small picture in the list: plain-text kinds only, a regular file
/// only (never a pipe or a device), at most `model::HEAD_BYTES` read. No helper program is run.
fn head(req: Request, app: &App, user: &User) {
    let r = (|| {
        let (_, path) = item_of(&req, app, user)?;
        let name = model::shown_name(&path);
        if !matches!(model::kind_of(&name, path.is_dir()), Kind::Text | Kind::Code) {
            return Err(bad("Only text files have first lines to show."));
        }
        if !std::fs::metadata(&path).map(|m| m.is_file()).unwrap_or(false) {
            return Err(gone());
        }
        let (f, _) = sealed::open_any(&path).map_err(unread)?;
        let mut bytes = Vec::new();
        f.take(model::HEAD_BYTES as u64).read_to_end(&mut bytes).map_err(|e| bad(format!("This file couldn't be read: {e}")))?;
        Ok(fileflop_shared::api::Head { lines: model::head_lines(&bytes) })
    })();
    reply(req, r);
}

fn zip_list(req: Request, app: &App, user: &User) {
    let r = (|| {
        let (p, path) = item_of(&req, app, user)?;
        if p.lent() {
            crate::collection_share::noted(user, &p, &path, true);
        }
        // (Tar files and single packed files too: tarball.rs.)
        if crate::tarball::is_tar_kind(&model::shown_name(&path)) {
            return crate::tarball::list(&path, ZIP_CAP).map_err(bad);
        }
        ops::zip_list(&path, ZIP_CAP).map_err(|e| bad(format!("This zip file couldn't be read: {e}")))
    })();
    reply(req, r);
}

/// The type a browser is told for a file it shows itself (the table of endings, `shown_as`). Anything that
/// could run in the page (HTML, SVG, scripts) is sent as plain text.
fn shown_type(name: &str) -> &'static str {
    fileflop_shared::endings::of(name).shown_as.unwrap_or("text/plain; charset=utf-8")
}

/// Sends a file for the browser to show in a tab of its own. It can't run anything as Fileflop:
/// the page is sandboxed (PDFs excepted, which the browser's own viewer shows). A PDF may also be shown in
/// a frame of Fileflop's own page (the viewer, plan 055), and of no other page; everything else never.
fn send_inline(req: Request, path: &Path, name: &str) {
    let mark = crate::parts::mark(path);
    match sealed::open_any(path) {
        Ok((file, len)) => send_inline_from(req, file, len, mark, name),
        Err(e) => respond(req, unread(e)),
    }
}

/// The same from anything that can be read, `len` bytes long (a sealed file being opened).
fn send_inline_from<R: Read + std::io::Seek + Send + 'static>(req: Request, from: R, len: u64, mark: Option<String>, name: &str) {
    let kind = shown_type(name);
    let disposition = format!("inline; filename*=UTF-8''{}", url_encode(name).replace('/', "%2F"));
    let mut headers = vec![header("Content-Type", kind), header("Content-Disposition", &disposition), header("Cache-Control", "private, no-cache")];
    if kind == "application/pdf" {
        headers.push(header("X-Frame-Options", "SAMEORIGIN"));
        headers.push(header("Content-Security-Policy", "frame-ancestors 'self'"));
    } else {
        headers.push(header("Content-Security-Policy", "sandbox; default-src 'none'; img-src 'self'; media-src 'self'; style-src 'unsafe-inline'"));
    }
    crate::parts::send(req, from, len, mark, headers);
}

fn file(req: Request, app: &App, user: &User) {
    let found = (|| {
        let (p, path) = item_of(&req, app, user)?;
        // Looking (a tab of its own, or a 3D model drawn in the page) stays; saving a file or a zip needs the right.
        let looking = matches!(q(&req, "mode").as_str(), "inline" | "raw") && !path.is_dir();
        if !looking {
            need(rights(app, user).download, NO_DOWNLOAD)?;
        }
        let name = if path == p.folder { p.root.name.clone() } else { model::shown_name(&path) };
        // (A folder goes as a zip, always whole.)
        if p.lent() {
            // (Through a collection shared with the person: looking is written down too, once per file.)
            if path.is_dir() || !crate::parts::goes_on(&req, &user.id, &path) {
                crate::collection_share::noted(user, &p, &path, looking);
            }
        } else if q(&req, "mode") != "raw" && (path.is_dir() || !crate::parts::goes_on(&req, &user.id, &path)) {
            crate::log::file(user, crate::log::Kind::Download, &crate::log::shown_place(&p.root), &p.virt(&path).to_string_lossy());
        }
        Ok((path, name, p.folder.clone(), !p.lent()))
    })();
    let (path, name, within, hidden) = match found {
        Ok(x) => x,
        Err(a) => return respond(req, a),
    };
    if path.is_dir() {
        // A folder is handed out as a zip file, sent while it is made.
        let Some(req) = crate::download::archive::resume(req, app, user) else { return };
        let root = q(&req, "root");
        let paths = vec![q(&req, "path")];
        return crate::download::archive::send(req, user, root, paths, format!("{name}.zip"), vec![ops::ZipItem { path, within, hidden }], None);
    }
    match q(&req, "mode").as_str() {
        "inline" => send_inline(req, &path, &name),
        "raw" => match sealed::open_any(&path) {
            Ok((f, len)) => { let mark = f.mark(); crate::parts::send(req, f, len, mark, vec![header("Content-Type", "application/octet-stream"), header("Cache-Control", "private, no-cache")]) },
            Err(e) => respond(req, unread(e)),
        },
        // (Why an encrypted file can't be opened is said in words, not as a page that says it isn't there.)
        _ => match sealed::open_any(&path) {
            Ok((f, len)) => { let mark = f.mark(); crate::share::send_from(req, f, len, mark, &name) },
            Err(e) => respond(req, unread(e)),
        },
    }
}

/// `GET /api/as-pdf?root=&path=`: all the pages of a file the table shows as a PDF (an Apple Pages, Numbers
/// or Keynote file), made by LibreOffice and kept (converted.rs). Checked as looking at a file in a tab of its
/// own is (`file`, `mode=inline`): no download right needed. `&ask=1`: only where it is, as
/// `{"state":"ready"|"making"|"failed","why":…}`, for the page to offer it once it is there. Without it the
/// PDF, or 503 while it is being made (ask again), or 422 with a plain sentence.
fn as_pdf(req: Request, app: &App, user: &User) {
    use crate::converted::{State, Why};
    let r = (|| {
        let (p, path) = item_of(&req, app, user)?;
        let name = model::shown_name(&path);
        if path.is_dir() || !fileflop_shared::endings::of(&name).as_pdf {
            return Err(bad("Only Pages, Numbers and Keynote files are shown as a PDF."));
        }
        // (Asking where it is holds no worker: the page asks again in a second.)
        let asking = q(&req, "ask") == "1";
        let wait = if asking { std::time::Duration::ZERO } else { crate::converted::ASK_WAIT };
        let state = crate::converted::ask(&path, crate::converted::To::Pdf, app.helpers().soffice.as_deref(), wait);
        // (Written down as `/api/file` writes down looking at a file.)
        if !asking && matches!(state, State::Ready(_)) && !crate::parts::goes_on(&req, &user.id, &path) {
            if p.lent() {
                crate::collection_share::noted(user, &p, &path, true);
            } else {
                crate::log::file(user, crate::log::Kind::Download, &crate::log::shown_place(&p.root), &p.virt(&path).to_string_lossy());
            }
        }
        Ok((state, name, asking))
    })();
    let (state, name, asking) = match r {
        Ok(x) => x,
        Err(a) => return respond(req, a),
    };
    #[derive(serde::Serialize)]
    struct Said {
        state: &'static str,
        why: Option<Why>,
    }
    if asking {
        let said = match state {
            State::Ready(_) => Said { state: "ready", why: None },
            State::Making => Said { state: "making", why: None },
            State::Failed(why) => Said { state: "failed", why: Some(why) },
        };
        return respond(req, json(&said).with_header(header("Cache-Control", "no-store")));
    }
    match state {
        State::Ready(kept) => match sealed::own_open(&kept) {
            Ok((f, len)) => {
                let shown = format!("{}.pdf", name.rsplit_once('.').map(|(stem, _)| stem).unwrap_or(&name));
                let disposition = format!("inline; filename*=UTF-8''{}", url_encode(&shown).replace('/', "%2F"));
                let headers = vec![header("Content-Type", "application/pdf"), header("Content-Disposition", &disposition), header("X-Content-Type-Options", "nosniff"), header("Cache-Control", "private, no-cache"),
                    // (The page itself may show it in its viewer, as it shows a PDF of the person's; nothing else may frame it.)
                    header("X-Frame-Options", "SAMEORIGIN"), header("Content-Security-Policy", "frame-ancestors 'self'")];
                crate::parts::send(req, f, len, None, headers)
            }
            Err(_) => respond(req, problem(422, "The PDF made of this file can't be read. Download the original instead.")),
        },
        State::Making => respond(req, problem(503, "The PDF is being made. Try again in a moment.").with_header(header("Retry-After", "2"))),
        State::Failed(why) => respond(req, problem(422, crate::converted::why_text(why))),
    }
}

// ───────────────────────── changing ─────────────────────────

fn count_words(n: usize) -> String {
    if n == 1 {
        "1 item".into()
    } else {
        format!("{n} items")
    }
}

fn file_name(p: &Path) -> String {
    // (The name people know: a sealed file's without its ending.)
    model::shown_name(p)
}

/// Why a file couldn't be read, as an answer.
pub(crate) fn unread(e: sealed::NotOpened) -> Answer {
    match e {
        sealed::NotOpened::Unreadable | sealed::NotOpened::Plain => gone(),
        e => problem(409, e.sentence()),
    }
}

fn op(mut req: Request, app: &App, user: &User) {
    let body: OpRequest = match read_json(&mut req) {
        Ok(b) => b,
        Err(a) => return respond(req, a),
    };
    let page = http::page_of(&req);
    let r = run_op(app, user, body, &page);
    reply(req, r);
}

/// An operation done, told to the other open pages and written in the log (the page's, and an agent's: mcp.rs).
pub(crate) fn run_op(app: &App, user: &User, body: OpRequest, page: &str) -> Result<OpResult, Answer> {
    let (root, touched) = (body.root.clone(), touched(&body.op));
    let noted = crate::log::of_op(app, user, &root, &body.op);
    let mut follow = crate::sharing::Follow::default();
    let r = do_op(app, user, body, &mut follow);
    // (What the places hold is counted again before it is used next, as far as that is cheap: room.rs.)
    crate::room::touched();
    if r.is_ok() {
        tell(app, user, &root, &touched, page);
        crate::log::done_op(noted, r.as_ref().map(|o| o.problems.len()).unwrap_or(0));
    }
    // Shares of folders that were renamed, moved or put in the trash follow them (or end), and whoever
    // they touch looks again at their places. (Also after a failure: some items may have gone through.)
    crate::sharing::follow(app, user, follow);
    r
}

/// Where an operation changes something: folders of the place it is done in (as the page names them),
/// or everywhere in it, and for "send to" the other place too.
struct Touched {
    dirs: Vec<PathBuf>,
    everywhere: bool,
    other_root: Option<String>,
}

fn touched(op: &Op) -> Touched {
    let parents = |paths: &[PathBuf]| -> Vec<PathBuf> { paths.iter().filter_map(|p| p.parent().map(|d| d.to_path_buf())).collect() };
    let some = |dirs: Vec<PathBuf>| Touched { dirs, everywhere: false, other_root: None };
    match op {
        Op::Rename { path, .. } | Op::Unzip { path, .. } => some(parents(std::slice::from_ref(path))),
        Op::Move { paths, target } => {
            let mut dirs = parents(paths);
            dirs.push(target.clone());
            some(dirs)
        }
        Op::Copy { target, .. } => some(vec![target.clone()]),
        Op::Zip { paths, .. } | Op::Duplicate { paths } => some(parents(paths)),
        Op::NewFolder { dir, .. } | Op::NewNote { dir, .. } => some(vec![dir.clone()]),
        Op::SendTo { to, .. } => Touched { dirs: Vec::new(), everywhere: false, other_root: Some(to.clone()) },
        // The trash, stars, tags, notes and links show in many places of the page.
        Op::Trash { .. } | Op::Delete { .. } | Op::Restore { .. } | Op::Purge { .. } | Op::EmptyTrash | Op::Link { .. } | Op::StopLink { .. } | Op::Notes { .. } | Op::Unstar { .. } | Op::Fields { .. } => Touched { dirs: Vec::new(), everywhere: true, other_root: None },
    }
}

/// Tells the other open pages that may see it what an operation changed.
fn tell(app: &App, user: &User, root: &str, t: &Touched, from: &str) {
    if let Some(other) = &t.other_root {
        if let Ok(p) = place(app, user, other) {
            let a = app.accounts.lock().unwrap();
            app.hub.changed(&a, &[p.folder.clone()], None, from);
        }
        return;
    }
    let Ok(p) = place(app, user, root) else { return };
    let folders: Vec<PathBuf> = t.dirs.iter().filter_map(|d| p.find(&d.to_string_lossy()).ok()).collect();
    let a = app.accounts.lock().unwrap();
    if t.everywhere {
        app.hub.changed(&a, &[], Some(&p.folder), from);
    } else if !folders.is_empty() {
        app.hub.changed(&a, &folders, None, from);
    }
}

pub(crate) fn do_op(app: &App, user: &User, body: OpRequest, follow: &mut crate::sharing::Follow) -> Result<OpResult, Answer> {
    let p = place(app, user, &body.root)?;
    let may = rights(app, user);
    follow.owner = p.root.owner.clone();
    let mut problems = Vec::new();
    let mut select = Vec::new();
    let find_all = |paths: &[PathBuf]| -> Result<Vec<PathBuf>, Answer> {
        paths.iter().map(|v| p.find(&v.to_string_lossy())).filter(|r| !matches!(r, Ok(x) if *x == p.folder)).collect()
    };
    let text = match body.op {
        Op::Trash { paths } => {
            p.writable()?;
            let paths = find_all(&paths)?;
            // (In a folder shared with this person, it goes to the owner's trash.)
            let n = ops::trash_all(&p.base, &paths, |path, r| match r {
                Ok(()) => follow.removed.push(p.noted(path)),
                Err(e) => problems.push(e),
            })
            .map_err(|e| problem(500, &format!("Nothing was moved to the trash. {e}")))?;
            if n > 0 {
                format!("Moved {} to the trash", count_words(n))
            } else {
                String::new()
            }
        }
        Op::Rename { path, name } => {
            p.writable()?;
            let path = p.find(&path.to_string_lossy())?;
            if path == p.folder {
                return Err(refused());
            }
            // (Its stars, tags and links follow it: asked first whether they can.)
            crate::notes_readable(&p.base).map_err(|e| problem(500, &e))?;
            let new = ops::rename(&path, &name).map_err(bad)?;
            let (from, to) = (p.noted(&path), p.noted(&new));
            if let Err(e) = crate::with_meta(&p.base, |meta| meta.moved(&from, &to)) {
                problems.push(format!("It was renamed, but its stars, tags and links didn't follow. {e}"));
            }
            crate::comments::moved(&p.base, &from, &to);
            crate::collections::moved(&p.base, &from, &to);
            follow.moved.push((from, to));
            select.push(p.virt(&new));
            "Renamed".into()
        }
        Op::Move { paths, target } => {
            p.writable()?;
            let paths = find_all(&paths)?;
            let target = p.find(&target.to_string_lossy())?;
            if !target.is_dir() {
                return Err(gone());
            }
            // (Their stars, tags and links follow them: asked first whether they can. A move may copy, which
            // takes long: the notes aren't held meanwhile, only to note it afterwards.)
            crate::notes_readable(&p.base).map_err(|e| problem(500, &e))?;
            let mut moved = Vec::new();
            for path in &paths {
                match ops::move_into(path, &target) {
                    Ok(new) => {
                        let (from, to) = (p.noted(path), p.noted(&new));
                        if from != to {
                            moved.push((from, to));
                        }
                        // Where each thing is now, in the order asked for (the page can take the move back).
                        select.push(p.virt(&new));
                    }
                    Err(e) => problems.push(e),
                }
            }
            if !moved.is_empty() {
                if let Err(e) = crate::with_meta(&p.base, |meta| moved.iter().for_each(|(from, to)| meta.moved(from, to))) {
                    problems.push(format!("It was moved, but its stars, tags and links didn't follow. {e}"));
                }
            }
            for (from, to) in &moved {
                crate::comments::moved(&p.base, from, to);
                crate::collections::moved(&p.base, from, to);
            }
            let n = moved.len();
            follow.moved.extend(moved);
            if n > 0 {
                format!("Moved {} to \"{}\"", count_words(n), if target == p.folder { p.root.name.clone() } else { file_name(&target) })
            } else {
                String::new()
            }
        }
        Op::Copy { paths, target } => {
            p.writable()?;
            need(may.upload, NO_UPLOAD)?;
            let paths = find_all(&paths)?;
            let target = p.find(&target.to_string_lossy())?;
            if !target.is_dir() {
                return Err(gone());
            }
            let adding = fits_paths(app, &p, &paths)?;
            let mut n = 0;
            for path in &paths {
                match ops::copy_into(path, &target, &p.folder) {
                    Ok(new) => {
                        crate::authors::made(&p.base, user, &new);
                        n += 1;
                    }
                    Err(e) => problems.push(e),
                }
            }
            added(&p, adding, problems.is_empty());
            format!("Copied {} to \"{}\"", count_words(n), if target == p.folder { p.root.name.clone() } else { file_name(&target) })
        }
        Op::Duplicate { paths } => {
            p.writable()?;
            need(may.upload, NO_UPLOAD)?;
            let paths = find_all(&paths)?;
            let adding = fits_paths(app, &p, &paths)?;
            for path in &paths {
                match path.parent().map(|dir| ops::copy_into(path, dir, &p.folder)) {
                    Some(Ok(new)) => {
                        crate::authors::made(&p.base, user, &new);
                        select.push(p.virt(&new));
                    }
                    Some(Err(e)) => problems.push(e),
                    None => {}
                }
            }
            added(&p, adding, problems.is_empty());
            format!("Made a copy of {}", count_words(select.len()))
        }
        Op::Zip { paths, name } => {
            p.writable()?;
            need(may.upload, NO_UPLOAD)?;
            ops::valid_name(&name).map_err(bad)?;
            let paths = find_all(&paths)?;
            // (A zip file is at most about as big as what goes in it.)
            fits_paths(app, &p, &paths)?;
            let dir = paths.first().and_then(|x| x.parent()).ok_or_else(|| bad("Nothing to zip."))?.to_path_buf();
            let name = if name.to_lowercase().ends_with(".zip") { name.trim().to_string() } else { format!("{}.zip", name.trim()) };
            let dest = ops::claim_target(&dir, &name).map_err(bad)?;
            ops::zip_paths(&paths, &dest, &p.folder).map_err(|e| problem(500, &e))?;
            crate::room::came_in(&p.base, std::fs::metadata(&dest).map(|m| m.len()).unwrap_or(0));
            crate::authors::made(&p.base, user, &dest);
            select.push(p.virt(&dest));
            format!("Made \"{}\"", file_name(&dest))
        }
        Op::Unzip { path, password } => {
            p.writable()?;
            need(may.upload, NO_UPLOAD)?;
            let path = p.find(&path.to_string_lossy())?;
            let room = room_left(app, &p)?;
            // (The password is used here and nowhere else: not in the log, not in an answer.)
            let password = password.map(|s| s.0).filter(|s| !s.is_empty());
            // (A tar file, or a single packed file, unpacks with the same limits: tarball.rs.)
            let unpacked = if crate::tarball::is_tar_kind(&model::shown_name(&path)) {
                crate::tarball::unpack(&path, room.map(|(left, _)| left))
            } else {
                ops::unzip_protected(&path, room.map(|(left, _)| left), password.as_deref())
            };
            let dir = unpacked.map_err(|e| match room {
                Some((left, limit)) if e == ops::TOO_BIG => no_room(&p, left, limit),
                _ if e == ops::NEEDS_PASSWORD || e == ops::WRONG_PASSWORD => problem(422, &e),
                _ => bad(e),
            })?;
            crate::room::changed(&p.base);
            crate::authors::made(&p.base, user, &dir);
            select.push(p.virt(&dir));
            if crate::tarball::is_tar_kind(&model::shown_name(&path)) {
                format!("Unpacked into \"{}\"", file_name(&dir))
            } else {
                format!("Unzipped into \"{}\"", file_name(&dir))
            }
        }
        Op::NewFolder { dir, name } => {
            p.writable()?;
            need(may.upload, NO_UPLOAD)?;
            let path = p.new_in(&dir.to_string_lossy(), &name)?;
            ops::allowed_at(&path).map_err(bad)?;
            if ops::taken(&path) {
                return Err(bad(format!("\"{}\" already exists here.", name.trim())));
            }
            std::fs::create_dir(&path).map_err(|e| problem(500, &e.to_string()))?;
            crate::authors::made(&p.base, user, &path);
            select.push(p.virt(&path));
            String::new()
        }
        Op::NewNote { dir, name } => {
            p.writable()?;
            need(may.upload, NO_UPLOAD)?;
            let name = if Path::new(name.trim()).extension().is_some() { name.trim().to_string() } else { format!("{}.txt", name.trim()) };
            let path = p.new_in(&dir.to_string_lossy(), &name)?;
            if ops::taken(&path) {
                return Err(bad(format!("\"{name}\" already exists here.")));
            }
            let path = sealed::write(&path, b"").map_err(bad)?;
            crate::authors::made(&p.base, user, &path);
            select.push(p.virt(&path));
            String::new()
        }
        Op::Restore { id } => {
            p.writable()?;
            p.owners_only()?;
            let back = ops::restore_noted(&p.base, &id).map_err(bad)?;
            select.push(p.virt(&back));
            format!("Put back \"{}\"", file_name(&back))
        }
        Op::Purge { id } => {
            p.writable()?;
            p.owners_only()?;
            need(may.empty_trash, NO_PURGE)?;
            crate::room::changed(&p.base);
            ops::purge_all(&p.base, Some(&[id]), &mut problems).map_err(|e| problem(500, &e))?;
            if !problems.is_empty() {
                return Err(bad(problems.join(" ")));
            }
            "Deleted for good".into()
        }
        Op::EmptyTrash => {
            p.writable()?;
            p.owners_only()?;
            need(may.empty_trash, NO_PURGE)?;
            crate::room::changed(&p.base);
            ops::purge_all(&p.base, None, &mut problems).map_err(|e| problem(500, &e))?;
            "The trash is empty".into()
        }
        Op::Delete { paths } => {
            // Deleting for good at once asks for what emptying the trash asks for. In a folder someone
            // shared, only its owner may: the others' deletes wait in the owner's trash.
            p.writable()?;
            if p.shared() {
                return Err(problem(403, &format!("Only {} can delete things here for good. Move them to the trash instead: {} can empty it.", p.root.owner_name, p.root.owner_name)));
            }
            need(may.empty_trash, NO_PURGE)?;
            let paths = find_all(&paths)?;
            crate::notes_readable(&p.base).map_err(|e| problem(500, &e))?;
            // (Deleting can take long: the notes aren't held meanwhile, only to note it afterwards.)
            crate::room::changed(&p.base);
            let mut gone = Vec::new();
            for path in &paths {
                let rel = p.noted(path);
                match ops::delete(path) {
                    Ok(()) => gone.push(rel),
                    Err(e) => problems.push(e),
                }
            }
            if !gone.is_empty() {
                if let Err(e) = crate::with_meta(&p.base, |meta| gone.iter().for_each(|rel| meta.removed(rel))) {
                    problems.push(format!("What was noted about it (stars, tags, links) couldn't be taken away. {e}"));
                }
            }
            for rel in &gone {
                crate::comments::removed(&p.base, rel);
                crate::collections::removed(&p.base, rel);
            }
            let n = gone.len();
            follow.removed.extend(gone);
            if n > 0 {
                format!("Deleted {} for good", count_words(n))
            } else {
                String::new()
            }
        }
        Op::SendTo { paths, to } => {
            // Copying out of a look-only folder is fine; the folder it goes to must take it.
            let paths = find_all(&paths)?;
            let other = place(app, user, &to)?;
            other.writable()?;
            need(may.upload, NO_UPLOAD)?;
            let adding = fits_paths(app, &other, &paths)?;
            let mut n = 0;
            for path in &paths {
                match ops::copy_into(path, &other.folder, &p.folder) {
                    Ok(new) => {
                        crate::authors::made(&other.base, user, &new);
                        n += 1;
                    }
                    Err(e) => problems.push(e),
                }
            }
            added(&other, adding, problems.is_empty());
            format!("Copied {} to \"{}\"", count_words(n), other.root.name)
        }
        Op::Link { path, days } => {
            p.writable()?;
            p.owners_only()?;
            // (A link hands the file out, so it needs downloading too.)
            need(may.links, NO_LINKS)?;
            need(may.download, NO_DOWNLOAD)?;
            crate::control::links_on(app)?;
            let real = p.find(&path)?;
            if real == p.folder {
                return Err(bad("Share a file or a folder inside it."));
            }
            let rel = model::rel(&p.folder, &real);
            let now = model::now();
            let expires = days.map(|d| now + d.min(3650) * 86400);
            crate::with_meta(&p.folder, |meta| {
                if let Some(l) = meta.links.iter_mut().find(|l| l.path == rel) {
                    l.expires = expires;
                } else {
                    meta.links.push(Link { token: crate::share::new_token(), path: rel.clone(), created: now, expires, downloads: 0, by: user.id.clone() });
                }
            })
            .map_err(|e| problem(500, &e))?;
            "The link is ready".into()
        }
        Op::StopLink { token } => {
            p.writable()?;
            p.owners_only()?;
            crate::with_meta(&p.folder, |meta| meta.links.retain(|l| l.token != token)).map_err(|e| problem(500, &e))?;
            "The link no longer works".into()
        }
        Op::Notes { meta: theirs } => {
            p.writable()?;
            let prefix = p.noted(&p.folder);
            let shared = p.shared();
            crate::with_meta(&p.base, |meta| {
                if shared {
                    // Only what is inside the shared folder is changed; the rest of the owner's notes stay.
                    crate::sharing::notes_through(meta, &prefix, theirs);
                } else {
                    meta.stars = theirs.stars;
                    meta.tags = theirs.tags;
                    meta.notes = theirs.notes;
                    meta.ratings = theirs.ratings.into_iter().filter(|(_, n)| (1..=fileflop_shared::meta::MAX_RATING).contains(n)).collect();
                }
            })
            .map_err(|e| problem(500, &e))?;
            String::new()
        }
        Op::Unstar { paths } => {
            // (Only the stars of what is found here go; the rest of the notes stay as they are.)
            p.writable()?;
            let keys: Vec<String> = find_all(&paths)?.iter().map(|real| p.noted(real)).collect();
            crate::with_meta(&p.base, |meta| {
                for k in &keys {
                    meta.stars.remove(k);
                }
            })
            .map_err(|e| problem(500, &e))?;
            String::new()
        }
        Op::Fields { path, set, values, remove } => {
            p.writable()?;
            let real = p.find(&path.to_string_lossy())?;
            if real == p.folder {
                return Err(refused());
            }
            crate::fields::give(app, &p.base, &p.noted(&real), real.is_dir(), &set, values, remove)?
        }
    };
    Ok(OpResult { text, problems, select, meta: p.meta() })
}

/// Where an upload goes, checked as for every upload: the place (one the person may change), the upload right,
/// the folder `dir` in it (links followed, never outside), and the name. Used by `upload`, and by uploads in
/// pieces at their start and again at their finish (upload_pieces.rs).
pub(crate) fn upload_target(app: &App, user: &User, root: &str, dir: &str, name: &str) -> Result<(Place, PathBuf), Answer> {
    let p = place(app, user, root)?;
    p.writable()?;
    need(rights(app, user).upload, NO_UPLOAD)?;
    let top = p.find(dir)?;
    ops::valid_name(name).map_err(bad)?;
    if !top.is_dir() {
        return Err(gone());
    }
    Ok((p, top))
}

/// After an uploaded file was put in place as `made` in `dir` (and a new folder made in `made_in`): who made
/// it, the news to open pages, the log, and the answer. Used by `upload` and by uploads in pieces.
pub(crate) fn uploaded(app: &App, user: &User, page: &str, p: &Place, dir: &Path, made: &Path, made_in: Option<PathBuf>, notes: bool) -> OpResult {
    crate::authors::made(&p.base, user, made);
    // What changed: the folder the file went into, and the one a new folder was made in. (Only those: the
    // index of what is inside files looks through what it is told, and a folder of thousands of files
    // comes one file at a time.)
    let changed: Vec<PathBuf> = std::iter::once(dir.to_path_buf()).chain(made_in).collect();
    app.hub.changed(&app.accounts.lock().unwrap(), &changed, None, page);
    crate::log::file(user, crate::log::Kind::Upload, &crate::log::shown_place(&p.root), &p.virt(made).to_string_lossy());
    // (The page reads no notes from the answer and says so: they are read from the disk only for those who do.)
    let meta = if notes { p.meta() } else { Meta::default() };
    OpResult { text: format!("Added \"{}\"", file_name(made)), problems: Vec::new(), select: vec![p.virt(made)], meta }
}

fn upload(mut req: Request, app: &App, user: &User) {
    let r = (|| {
        let name = q(&req, "name");
        let (p, top) = upload_target(app, user, &q(&req, "root"), &q(&req, "dir"), &name)?;
        // A file of an uploaded folder: the folders it is in ("Trip/Day 1"), made one by one (switch: control.rs).
        // A picture pasted or a file dropped into a pad: into the folder "Scratchpad" of the person's own
        // files, made when it isn't there (not an uploaded folder, so not behind that switch).
        let sub = if q(&req, "into") == "scratchpad" {
            if p.root.kind != accounts::RootKind::Home || p.root.owner != user.id || !q(&req, "sub").is_empty() {
                return Err(bad("Pasted files go into your own files."));
            }
            fileflop_shared::pad::PAD_FOLDER.to_string()
        } else {
            q(&req, "sub")
        };
        let (dir, made_in) = folders_in(&p, user, &top, &sub)?;
        let said = req.body_length().map(|n| n as u64);
        let (made, _) = put_upload(app, &p, &dir, &name, req.as_reader(), said)?;
        Ok(uploaded(app, user, &http::page_of(&req), &p, &dir, &made, made_in, q(&req, "notes") != "no"))
    })();
    reply(req, r);
}

/// Puts what `body` holds into `dir` of the place as a new file named `name` (the next free name when it is
/// taken meanwhile): where it is, and how many bytes came. `said`: how big the sender said it is; a body of
/// another size is refused, so nothing half is kept. Used by `upload` and by agents (mcp.rs).
pub(crate) fn put_upload(app: &App, p: &Place, dir: &Path, name: &str, body: &mut dyn Read, said: Option<u64>) -> Result<(PathBuf, u64), Answer> {
    // Where files are encrypted, the upload is sealed as it arrives: it is never on the disk readable. (Asked
    // before anything is read: a name that can't be here, or no key to seal with.)
    let like = sealed::target(&dir.join(name.trim())).map_err(bad)?;
    let scratch = Scratch::new()?;
    let tmp = scratch.0.join("upload");
    let room = |e: String| problem(500, &format!("The server has no room to work: {e}"));
    let mut transfer = crate::performance::UPLOAD.start();
    let mut w = sealed::create(&tmp, &like).map_err(room)?;
    let left = room_for_upload(app, p, said)?;
    if let Some((left, limit)) = left {
        // Said before reading when the sender says how big it is; and never read past what fits.
        if said.is_some_and(|n| n > left) {
            return Err(no_room(p, left, limit));
        }
    }
    let most = left.map(|(l, _)| l).unwrap_or(u64::MAX);
    let n = std::io::copy(&mut body.take(most.saturating_add(1)), &mut w).map_err(|_| bad("The upload didn't arrive whole."))?;
    w.finish().map_err(|e| room(e.to_string()))?;
    if let Some((left, limit)) = left.filter(|(l, _)| n > *l) {
        return Err(no_room(p, left, limit));
    }
    // A body cut off on its way (the upload was cancelled, the connection broke) ends early without an error.
    if said.is_some_and(|s| s != n) {
        return Err(bad("The upload didn't arrive whole."));
    }
    crate::room::came_in(&p.base, n);
    let made = ops::place_written(&tmp, dir, name.trim()).map_err(|e| problem(500, &e))?;
    transfer.bytes = n;
    transfer.complete = true;
    Ok((made, n))
}

/// The folder `sub` ("Trip/Day 1") inside `top`, made where it isn't there yet: each name checked, each
/// step checked to be inside the place after links are followed. Empty `sub`: `top` itself. With it, the
/// folder the first new one was made in, when one was made.
pub(crate) fn folders_in(p: &Place, user: &User, top: &Path, sub: &str) -> Result<(PathBuf, Option<PathBuf>), Answer> {
    // (Every name first: a refused one further on leaves no folders behind.)
    for part in sub.split('/').filter(|s| !s.trim().is_empty()) {
        ops::valid_name(part).map_err(bad)?;
        ops::allowed_at(&top.join(part.trim())).map_err(bad)?;
    }
    let mut dir = top.to_path_buf();
    let mut made_in = None;
    for part in sub.split('/').filter(|s| !s.trim().is_empty()) {
        let next = dir.join(part.trim());
        if !next.exists() {
            // (The files of one folder arrive side by side: another of them may have made it just now.)
            match std::fs::create_dir(&next) {
                Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => return Err(problem(500, &format!("The folder \"{}\" couldn't be made: {e}", part.trim()))),
                Ok(()) => {
                    crate::authors::made(&p.base, user, &next);
                    made_in.get_or_insert_with(|| dir.clone());
                }
                _ => {}
            }
        }
        dir = inside(&p.folder, &next).filter(|d| d.is_dir()).ok_or_else(|| bad(format!("\"{}\" is a file here, not a folder.", part.trim())))?;
    }
    Ok((dir, made_in))
}

fn prefs(mut req: Request, app: &App, user: &User) {
    let start = app.settings.lock().unwrap().start.clone();
    let r = read_json::<Prefs>(&mut req).and_then(|mut p| {
        p.side_order = fileflop_shared::order::cleaned(&p.side_order);
        p.list_widths = fileflop_shared::columns::cleaned(&p.list_widths);
        p.columns_width = fileflop_shared::columns::columns_width(p.columns_width);
        p.details_width = fileflop_shared::columns::details_width(p.details_width);
        if !p.lang.is_empty() && !fileflop_shared::words::is_known(&p.lang) {
            return Err(bad("That isn't a language Fileflop has."));
        }
        // (A page of before doesn't say what the person chose: what differs from what they were handed.)
        if p.own.is_none() {
            p = fileflop_shared::start::chosen(&p, &store::prefs_for(&user.id, &start));
        }
        store::save_prefs(&user.id, &p).map_err(|e| problem(500, &e)).map(|_| store::prefs_for(&user.id, &start))
    });
    reply(req, r);
}

/// Sets or removes the person's default password for encrypted downloads. The answer says only whether
/// one is set; no answer, log line or error holds the password.
fn zip_password(mut req: Request, app: &App, user: &User) {
    let r = read_json::<ZipPasswordSet>(&mut req).and_then(|s| {
        if let Some(p) = &s.password {
            crate::download::check_password(p).map_err(bad)?;
        }
        store::set_zip_password(&user.id, s.password.as_deref()).map_err(|e| problem(500, &e))?;
        Ok(store::prefs_for(&user.id, &app.settings.lock().unwrap().start))
    });
    reply(req, r);
}

// ───────────────────────── the Scratchpad ─────────────────────────

pub(crate) fn pad_no(e: crate::pads::No) -> Answer {
    match e {
        crate::pads::No::Gone => problem(404, fileflop_shared::pad::GONE),
        // (409: the page asks where the pad stands and goes on from there.)
        crate::pads::No::Behind => problem(409, fileflop_shared::pad::BEHIND),
        crate::pads::No::Refused(text) => bad(text),
        crate::pads::No::Forbidden(text) => problem(403, text),
    }
}

use pad_no as no;

/// Every request about one pad starts here: whose it is and what this person may do with it
/// (pad_share.rs). A pad that isn't theirs nor shared with them is answered as one that isn't there.
pub(crate) fn pad_access(app: &App, user: &User, pad: &str) -> Result<crate::pad_share::Access, Answer> {
    crate::pad_share::access(app, user, pad).map_err(no)
}

/// An edit typed in a page. Everyone who may have the pad open hears it, this page too: that is its "taken".
fn pad_edit(mut req: Request, app: &App, user: &User) {
    let page = http::page_of(&req);
    let r = read_json::<PadSend>(&mut req).and_then(|send| {
        if page.is_empty() {
            return Err(bad("The page didn't say which one it is."));
        }
        let access = pad_access(app, user, &send.pad)?;
        access.may_type().map_err(no)?;
        app.pads.edit(&access.owner, &user.id, &page, &send, |e| crate::pad_share::tell_edit(app, &access.audience, &user.id, e)).map_err(no)
    });
    reply(req, r);
}

/// A change to the list of pads (a new one, one brought back): the person's other pages are told to
/// read the list again.
fn pad_change<T: serde::de::DeserializeOwned, R: serde::Serialize>(mut req: Request, app: &App, user: &User, f: impl FnOnce(T) -> Result<R, crate::pads::No>) {
    let page = http::page_of(&req);
    let r = read_json::<T>(&mut req).and_then(|body| f(body).map_err(no));
    if r.is_ok() {
        app.hub.tell_person(&user.id, &page, &News::Pads);
    }
    reply(req, r);
}

/// A change only the owner of a pad makes (a new title, removing it, an old version back): everyone who
/// may have it open is told to read their list again.
fn pad_owners<T: serde::de::DeserializeOwned, R: serde::Serialize>(mut req: Request, app: &App, user: &User, pad: impl FnOnce(&T) -> String, f: impl FnOnce(T, &crate::pad_share::Access) -> Result<R, crate::pads::No>) {
    let page = http::page_of(&req);
    let r = read_json::<T>(&mut req).and_then(|body| {
        let access = pad_access(app, user, &pad(&body))?;
        access.owners_only().map_err(no)?;
        let done = f(body, &access).map_err(no)?;
        crate::pad_share::tell(app, &access.audience, user, &page, &News::Pads);
        Ok(done)
    });
    reply(req, r);
}

/// The person's list of pads: their own and those shared with them.
fn pads_list(req: Request, app: &App, user: &User) {
    reply(req, Ok(crate::pad_share::list(app, user)))
}

/// A pad opened: its text and where it stands, as this person sees it.
fn pad_open(req: Request, app: &App, user: &User) {
    let r = pad_access(app, user, &q(&req, "pad")).and_then(|access| {
        let mut open = app.pads.open(&access.owner, &q(&req, "pad")).map_err(no)?;
        open.info = crate::pad_share::seen_as(app, user, &access, open.info);
        Ok(open)
    });
    reply(req, r)
}

/// Sets whom a pad is shared with (its owner only).
fn pad_share_set(mut req: Request, app: &App, user: &User) {
    let page = http::page_of(&req);
    let r = read_json::<fileflop_shared::pad::PadShareSet>(&mut req).and_then(|s| crate::pad_share::set(app, user, &page, &s.pad, &s.grants));
    reply(req, r);
}

/// Takes a pad someone shared out of this person's list.
fn pad_leave(mut req: Request, app: &App, user: &User) {
    let page = http::page_of(&req);
    let r = read_json::<PadRef>(&mut req).and_then(|r| crate::pad_share::leave(app, user, &page, &r.pad).map_err(no));
    reply(req, r);
}

/// A copy of a pad's text as a file in a folder the person may change. A name that is taken isn't
/// overwritten: the copy gets a free one.
fn pad_to_file(mut req: Request, app: &App, user: &User) {
    let page = http::page_of(&req);
    let r = read_json::<PadFile>(&mut req).and_then(|f| {
        let p = place(app, user, &f.root)?;
        p.writable()?;
        need(rights(app, user).upload, NO_UPLOAD)?;
        let wanted = p.new_in(&f.path, &f.name)?;
        let access = pad_access(app, user, &f.pad)?;
        let (_, text) = app.pads.text(&access.owner, &f.pad).map_err(no)?;
        fits(app, &p, text.len() as u64)?;
        let dir = wanted.parent().ok_or_else(gone)?.to_path_buf();
        let name = wanted.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let made = sealed::write(&ops::free_path(&dir, &name), text.as_bytes()).map_err(|e| problem(500, &format!("The file couldn't be written: {e}")))?;
        crate::room::came_in(&p.base, text.len() as u64);
        crate::authors::made(&p.base, user, &made);
        app.hub.changed(&app.accounts.lock().unwrap(), &[dir], None, &page);
        Ok(OpResult { text: format!("Saved a copy as \"{}\"", file_name(&made)), problems: Vec::new(), select: vec![p.virt(&made)], meta: p.meta() })
    });
    reply(req, r);
}

/// A new pad with a copy of a text file's text. The file isn't changed.
fn pad_from_file(mut req: Request, app: &App, user: &User) {
    let page = http::page_of(&req);
    let r = read_json::<PadFile>(&mut req).and_then(|f| {
        let p = place(app, user, &f.root)?;
        let path = p.find(&f.path)?;
        let size = sealed::open_any(&path).map_err(unread)?.1;
        if !path.is_file() || size > fileflop_shared::pad::MOST_TEXT as u64 {
            return Err(bad(format!("Only text files of at most {} KB can become a pad.", fileflop_shared::pad::MOST_TEXT / 1024)));
        }
        let bytes = sealed::read_any(&path, fileflop_shared::pad::MOST_TEXT as u64).map_err(unread)?;
        let text = String::from_utf8(bytes).map_err(|_| bad("That file isn't plain text."))?;
        let shown = file_name(&path);
        let title = Path::new(&shown).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        app.pads.create(&user.id, &title, &text.replace("\r\n", "\n")).map_err(no)
    });
    if r.is_ok() {
        app.hub.tell_person(&user.id, &page, &News::Pads);
    }
    reply(req, r);
}

// ───────────────────────── FTP, S3 and SMB mounts (remote.rs) ─────────────────────────

fn remote_mount(req: &Request, app: &App, user: &User) -> Result<Mount, Answer> {
    let id = q(req, "mount");
    app.accounts.lock().unwrap().remote_mounts_for(user).into_iter().find(|m| m.id == id).ok_or_else(|| problem(404, "That server isn't one of yours."))
}

/// What a remote mount is called in a sentence.
fn there(m: &Mount) -> &'static str {
    match m.kind {
        AMount::S3 => "the bucket",
        AMount::Smb => "the share",
        _ => "the server",
    }
}

fn join(path: &str, name: &str) -> String {
    if path.trim_matches('/').is_empty() {
        name.to_string()
    } else {
        format!("{}/{name}", path.trim_end_matches('/'))
    }
}

fn remote_list(req: Request, app: &App, user: &User) {
    let r = remote_mount(&req, app, user).and_then(|m| {
        let mut list: Vec<RemoteEntry> = remote::list(&m, &q(&req, "path")).map_err(|e| problem(502, &e))?.into_iter().map(|e| RemoteEntry { name: e.name, is_dir: e.is_dir, size: e.size, modified: e.modified }).collect();
        list.sort_by_cached_key(|e| (!e.is_dir, model::NaturalKey::new(&e.name)));
        Ok(list)
    });
    reply(req, r);
}

fn remote_file(req: Request, app: &App, user: &User) {
    let got = (|| {
        let m = remote_mount(&req, app, user)?;
        if q(&req, "mode") != "inline" {
            need(rights(app, user).download, NO_DOWNLOAD)?;
        }
        let path = q(&req, "path");
        let name = remote::clean_name(&path).ok_or_else(|| bad("That name can't be used."))?;
        let scratch = Scratch::new()?;
        let to = scratch.0.join(&name);
        let is_sealed = remote::download(&m, &path, &to).map_err(|e| problem(502, &e))?;
        // A sealed file is opened while it is sent: its readable content is never written down here.
        let opened = if is_sealed && sealed::starts_sealed(&to) { Some(sealed::open_path(&to, &app.keys).map_err(|e| problem(409, e.sentence()))?) } else { None };
        crate::log::file(user, crate::log::Kind::Download, &m.name, &path);
        Ok((scratch, to, name, opened))
    })();
    let inline = q(&req, "mode") == "inline";
    match got {
        Ok((_scratch, _, name, Some((reader, len)))) if inline => send_inline_from(req, reader, len, None, &name),
        Ok((_scratch, _, name, Some((reader, len)))) => crate::share::send_from(req, reader, len, None, &name),
        Ok((_scratch, to, name, None)) if inline => send_inline(req, &to, &name),
        Ok((_scratch, to, name, None)) => send_file(req, &to, &name),
        Err(a) => respond(req, a),
    }
}

fn remote_op(mut req: Request, app: &App, user: &User) {
    let body: RemoteRequest = match read_json(&mut req) {
        Ok(b) => b,
        Err(a) => return respond(req, a),
    };
    let r = (|| {
        let m = app.accounts.lock().unwrap().remote_mounts_for(user).into_iter().find(|m| m.id == body.mount).ok_or_else(|| problem(404, "That server isn't one of yours."))?;
        let change = |m: &Mount| if m.writable { Ok(()) } else { Err(problem(403, LOOK_ONLY)) };
        let noted = crate::log::of_remote(user, &m.name, &body.op);
        let text = match body.op {
            RemoteOp::NewFolder { path } => {
                change(&m)?;
                need(rights(app, user).upload, NO_UPLOAD)?;
                remote::make_dir(&m, &path).map_err(|e| problem(502, &e))?;
                "Made the folder".to_string()
            }
            RemoteOp::Rename { from, to } => {
                change(&m)?;
                if m.sealed && sealed::shown_name(to.trim_end_matches('/')).is_some() {
                    return Err(bad(sealed::OWN_ENDING));
                }
                remote::rename(&m, &from, &to).map_err(|e| problem(502, &e))?;
                "Renamed".to_string()
            }
            RemoteOp::Remove { path, is_dir } => {
                change(&m)?;
                remote::remove(&m, &path, is_dir).map_err(|e| problem(502, &e))?;
                format!("Removed \"{}\" from {}", remote::clean_name(&path).unwrap_or_default(), there(&m))
            }
            RemoteOp::ToHome { path } => {
                need(rights(app, user).upload, NO_UPLOAD)?;
                let name = remote::clean_name(&path).ok_or_else(|| bad("That name can't be used."))?;
                let home = place(app, user, &format!("home-{}", user.id))?;
                // Fetched aside first, so it is only kept when it fits.
                let scratch = Scratch::new()?;
                let tmp = scratch.0.join(&name);
                let is_sealed = remote::download(&m, &path, &tmp).map_err(|e| problem(502, &e))?;
                // Read as its content (a sealed file is opened as it is read) and written the way My files are
                // kept: sealed again where those are encrypted, so a sealed file is never readable on the way.
                let room = |e: String| problem(500, &format!("The server has no room to work: {e}"));
                let top = home.find("/")?;
                let like = sealed::target(&top.join(&name)).map_err(bad)?;
                let (mut from, len): (Box<dyn Read>, u64) = if is_sealed && sealed::starts_sealed(&tmp) {
                    let (r, len) = sealed::open_path(&tmp, &app.keys).map_err(|e| problem(409, e.sentence()))?;
                    (Box::new(r), len)
                } else {
                    let f = std::fs::File::open(&tmp).map_err(|e| room(e.to_string()))?;
                    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
                    (Box::new(f), len)
                };
                fits(app, &home, len)?;
                let written = scratch.0.join("to-home");
                let mut w = sealed::create(&written, &like).map_err(room)?;
                std::io::copy(&mut from, &mut w).map_err(|e| problem(409, &e.to_string()))?;
                w.finish().map_err(|e| room(e.to_string()))?;
                let to = ops::place_written(&written, &top, &name).map_err(|e| problem(500, &e))?;
                crate::room::came_in(&home.base, len);
                crate::authors::made(&home.base, user, &to);
                format!("Saved \"{}\" to My files", file_name(&to))
            }
        };
        crate::log::done(noted);
        Ok(OpResult { text, problems: Vec::new(), select: Vec::new(), meta: Meta::default() })
    })();
    reply(req, r);
}

fn remote_upload(mut req: Request, app: &App, user: &User) {
    let r = (|| {
        let m = remote_mount(&req, app, user)?;
        if !m.writable {
            return Err(problem(403, LOOK_ONLY));
        }
        need(rights(app, user).upload, NO_UPLOAD)?;
        let name = remote::clean_name(&q(&req, "name")).ok_or_else(|| bad("That name can't be used."))?;
        if m.sealed && sealed::shown_name(&name).is_some() {
            return Err(bad(sealed::OWN_ENDING));
        }
        // Where encrypting is on, nothing is sent without the key: never readable by mistake.
        let key = if m.encrypt { Some(app.keys.for_sealing().map_err(|e| problem(409, e))?) } else { None };
        let scratch = Scratch::new()?;
        let tmp = scratch.0.join(&name);
        match key {
            // Sealed while it arrives: the readable content is never written down here.
            Some(key) => save_body_sealed(&mut req, &tmp, key)?,
            None => save_body(&mut req, &tmp)?,
        };
        remote::upload(&m, &tmp, &join(&q(&req, "path"), &name)).map_err(|e| problem(502, &e))?;
        crate::log::file(user, crate::log::Kind::Upload, &m.name, &join(&q(&req, "path"), &name));
        Ok(OpResult { text: format!("Sent \"{name}\" to {}", there(&m)), problems: Vec::new(), select: Vec::new(), meta: Meta::default() })
    })();
    reply(req, r);
}

// ───────────────────────── people and places ─────────────────────────

pub(crate) fn shared_kind(kind: AMount) -> MountKind {
    match kind {
        AMount::Folder => MountKind::Folder,
        AMount::Nfs => MountKind::Nfs,
        AMount::Ftp => MountKind::Ftp,
        AMount::S3 => MountKind::S3,
        AMount::Smb => MountKind::Smb,
    }
}

fn mount_view(m: &Mount, owner: String) -> MountView {
    let managed = m.kind == AMount::Nfs && !m.nfs_source.is_empty();
    MountView {
        id: m.id.clone(),
        name: m.name.clone(),
        kind: shared_kind(m.kind),
        place: match m.kind {
            AMount::Nfs if managed => m.nfs_source.clone(),
            _ => remote::place(m),
        },
        writable: m.writable,
        everyone: m.everyone,
        owner,
        for_groups: m.for_groups(),
        groups: m.groups.clone(),
        managed,
        connected: managed && nfs::is_connected(&m.folder),
        encrypt: m.encrypt,
        opens_encrypted: m.sealed && !m.encrypt,
        form: None,
        has_secret: false,
    }
}

pub(crate) fn admin_view(app: &App, user: &User) -> AdminView {
    let a = app.accounts.lock().unwrap();
    let admin = user.is_admin();
    let owner_name = |id: &str| a.user(id).map(|u| u.shown_name().to_string()).unwrap_or_default();
    AdminView {
        users: if admin {
            a.users
                .iter()
                .map(|u| UserView {
                    id: u.id.clone(),
                    name: u.name.clone(),
                    display: u.display.clone(),
                    admin: u.is_admin(),
                    audit_log: u.audit_log,
                    maintainer: u.role == Role::Maintainer,
                    has_password: u.password.is_some(),
                    linked: u.has_oidc(),
                    disabled: u.disabled,
                    home: u.home.display().to_string(),
                    directory: u.has_ldap(),
                    email: u.email.clone(),
                    company: u.company.clone(),
                    note: u.note.clone(),
                    made: u.made,
                    last_sign_in: u.last_sign_in,
                    ends_on: u.ends_on.clone(),
                    ended: u.ended(),
                    rights: u.rights.clone(),
                    waiting: u.waiting,
                    approved: u.approved,
                })
                .collect()
        } else {
            Vec::new()
        },
        // A member gets only the sections they see, and not who else sees them.
        sections: a
            .sections
            .iter()
            .filter_map(|s| {
                // Maintainers manage every section. File access is checked separately in roots_for.
                Some(if admin {
                    // (Its own switch, or the one of Fileflop's storage it is kept in.)
                    let sealing = s.folder.canonicalize().ok().and_then(|f| model::sealing_of(&f));
                    SectionView { id: s.id.clone(), name: s.name.clone(), folder: s.folder.display().to_string(), writable: s.writable, everyone: s.everyone, groups: s.groups.clone(), encrypt: sealing == Some(true), opens_encrypted: sealing == Some(false), quota_mb: s.quota_mb }
                } else {
                    let writable = a.section_for(s, user)?;
                    SectionView { id: s.id.clone(), name: s.name.clone(), folder: String::new(), writable, everyone: true, groups: Vec::new(), encrypt: false, opens_encrypted: false, quota_mb: 0 }
                })
            })
            .collect(),
        // A member gets only the mounts they see, as they may use them, and not which groups see them.
        mounts: a
            .mounts
            .iter()
            .filter_map(|m| {
                let owner = if m.everyone || m.owner.is_empty() { String::new() } else { owner_name(&m.owner) };
                // What is kept, to change it: only to someone who may (never a secret).
                let form = crate::mount_edit::may_edit(&a, m, user).is_ok().then(|| crate::mount_edit::form_of(m));
                let has_secret = form.is_some() && crate::mount_edit::has_secret(m);
                if admin {
                    return Some(MountView { form, has_secret, ..mount_view(m, owner) });
                }
                let writable = a.mount_for(m, user)?;
                let mut v = mount_view(m, owner);
                v.writable = writable;
                v.groups = Vec::new();
                (v.form, v.has_secret) = (form, has_secret);
                Some(v)
            })
            .collect(),
        provider: if admin {
            ProviderView {
                enabled: a.provider.enabled,
                issuer: a.provider.config.issuer.clone(),
                client_id: a.provider.config.client_id.clone(),
                has_secret: !a.provider.config.client_secret.is_empty(),
                create_accounts: a.provider.create_accounts,
                redirect: format!("{}/oidc/callback", app.public_url),
                groups_scope: a.provider.groups_scope,
                ca_file: a.provider.config.ca_file.clone(),
            }
        } else {
            ProviderView::default()
        },
        disk: if admin { store::disk() } else { None },
        data_dir: if admin { store::data_dir().display().to_string() } else { String::new() },
        directory: if admin { crate::ldap::view(&a.ldap) } else { Default::default() },
        access: if admin {
            AccessView {
                first: a.sign_in_first,
                users: a.provider.users.clone(),
                provider_groups: a.provider.groups.clone(),
                directory_groups: a.ldap.member_group.clone(),
                provider_claim: a.provider.username_claim_used().to_string(),
                directory_attribute: a.ldap.username_attribute_used().unwrap_or_default(),
                approval: a.approval,
                refused: a.refused.iter().rev().map(|r| fileflop_shared::api::RefusedView { name: r.name.clone(), display: r.display.clone(), at: r.at }).collect(),
            }
        } else {
            AccessView::default()
        },
        groups: if admin { a.groups.iter().map(|g| GroupView { audit_log: g.audit_log, id: g.id.clone(), name: g.name.clone(), members: g.members.clone(), directory: g.directory, rights: g.rights.clone() }).collect() } else { Vec::new() },
        mail: if admin { crate::mail::view(&a.mail, &app.public_url) } else { Default::default() },
        meaning: if admin { crate::meaning::view(&a.meaning) } else { Default::default() },
        env: if admin { a.env.view() } else { Default::default() },
        no_member_homes: admin && a.no_member_homes,
        members_add_storage: a.members_add_storage,
        home_quota_mb: if admin { a.home_quota_mb } else { 0 },
    }
}

/// A folder of this server that may become a shared section or a mount: it exists, and it is
/// none of Fileflop's own folders, nobody's home, and not shared or mounted already.
pub(crate) fn free_folder(a: &accounts::Accounts, folder: &str) -> Result<PathBuf, String> {
    free_folder_for(a, folder, "")
}

/// The same for the mount `mount` the environment makes again at a start: homes put in it may be inside.
pub(crate) fn free_folder_for(a: &accounts::Accounts, folder: &str, mount: &str) -> Result<PathBuf, String> {
    let f = Path::new(folder.trim());
    if !f.is_absolute() {
        return Err("Choose a folder on the server.".into());
    }
    let f = f.canonicalize().map_err(|_| "That folder isn't there.".to_string())?;
    if !f.is_dir() {
        return Err("That isn't a folder.".into());
    }
    if f.components().any(|c| c.as_os_str() == OWN_DIR) {
        return Err("That folder is Fileflop's own.".into());
    }
    for own in store::own_folders().into_iter().chain([store::homes_dir()]) {
        let own = own.canonicalize().unwrap_or(own);
        if f.starts_with(&own) || own.starts_with(&f) {
            return Err("That folder holds Fileflop's own files (or lies inside them).".into());
        }
    }
    a.folder_is_free_for(&f, mount)?;
    Ok(f)
}

/// The folder of a shared section that was given none: `<data>/sections/<its name>`, made when it isn't
/// there, taken up again when it is (a section taken away keeps its files). Not one another section,
/// mount or home has.
pub(crate) fn folder_of_its_own(a: &accounts::Accounts, name: &str) -> Result<PathBuf, String> {
    let name = name.trim();
    ops::valid_name(name)?;
    let f = store::sections_dir().join(name);
    std::fs::create_dir_all(&f).map_err(|e| format!("The folder for it couldn't be made in Fileflop's storage: {e}"))?;
    let f = f.canonicalize().map_err(|_| "The folder for it couldn't be made in Fileflop's storage.".to_string())?;
    // (A name is one step, never a way out of the folder of sections.)
    let top = store::sections_dir().canonicalize().map_err(|_| "The folder for it couldn't be made in Fileflop's storage.".to_string())?;
    if f.parent() != Some(top.as_path()) || !f.is_dir() {
        return Err("That name can't be a folder in Fileflop's storage. Choose a folder for it.".into());
    }
    a.folder_is_free(&f)?;
    Ok(f)
}

/// The groups a section is given to: groups there are, each once.
fn section_groups(a: &accounts::Accounts, groups: Vec<SectionGroup>) -> Result<Vec<SectionGroup>, Answer> {
    let mut kept: Vec<SectionGroup> = Vec::new();
    for g in groups {
        if a.group(&g.id).is_none() {
            return Err(bad("A group you chose is gone."));
        }
        if !kept.iter().any(|k| k.id == g.id) {
            kept.push(g);
        }
    }
    Ok(kept)
}

fn admin_get(req: Request, app: &App, user: &User) {
    let v = admin_view(app, user);
    respond(req, json(&v));
}

fn admin_post(mut req: Request, app: &App, user: &User) {
    let body: AdminOp = match read_json(&mut req) {
        Ok(b) => b,
        Err(a) => return respond(req, a),
    };
    let admin = user.is_admin();
    let only_admin = || if admin { Ok(()) } else { Err(refused()) };
    let noted = crate::log::of_admin(app, user, &body);
    let rebuild = matches!(body, AdminOp::RebuildSearch);
    let search_change = rebuild || matches!(body, AdminOp::SetSearch { .. });
    let new_password = if let AdminOp::SetPassword { id, .. } = &body { Some(id.clone()) } else { None };
    let from = crate::log::address(&req);
    let r: Result<(), Answer> = (|| {
        if let Some(r) = crate::control::admin_op(app, user, &body) {
            return r;
        }
        match body {
            AdminOp::SaveServer(s) => {
                only_admin()?;
                // Only sharing and thumbnails: the rest is changed by its own change (a page sends all it had).
                let mut now = app.settings.lock().unwrap();
                let next = ServerSettings { sharing: s.sharing, helpers: s.helpers, ..now.clone() };
                store::save_settings(&next).map_err(|e| problem(500, &e))?;
                *now = next;
                return Ok(());
            }
            AdminOp::LinkDirectory { id, name } => {
                only_admin()?;
                // The directory is asked without holding the accounts.
                let s = app.accounts.lock().unwrap().ldap.clone();
                if !s.enabled {
                    return Err(bad("Sign-in through the directory is switched off."));
                }
                let (person, _) = crate::ldap::look_up(&s, &name).map_err(|f| bad(if f == crate::ldap::Failure::Wrong { "Nobody with that name is in the directory.".into() } else { f.for_admin() }))?;
                let mut a = app.accounts.lock().unwrap();
                a.link_ldap(&id, &person).map_err(bad)?;
                return a.save().map_err(|e| problem(500, &format!("The accounts couldn't be saved: {e}")));
            }
            // Fields of one's own (fields.rs).
            AdminOp::SaveFieldSet(set) => return crate::fields::save_set(app, user, set),
            AdminOp::RemoveFieldSet { id } => {
                let folders = crate::fields::remove_set(app, user, &id, &app.accounts.lock().unwrap())?;
                crate::fields::forget(&folders, &id);
                return Ok(());
            }
            AdminOp::SetSearch { .. } | AdminOp::RebuildSearch => {
                only_admin()?;
                return crate::search::admin(app, &body);
            }
            AdminOp::Encryption(op) => {
                only_admin()?;
                return crate::convert::admin(app, &op);
            }
            AdminOp::Disconnect { id } => {
                let folder = {
                    let a = app.accounts.lock().unwrap();
                    let m = a.mounts.iter().find(|m| m.id == id).ok_or_else(gone)?;
                    if !admin && m.owner != user.id {
                        return Err(refused());
                    }
                    m.folder.clone()
                };
                return nfs::disconnect(&folder).map_err(|e| problem(502, &e));
            }
            _ => {}
        }
        let mut a = app.accounts.lock().unwrap();
        // Renaming a synced group changes its membership source too.
        if let AdminOp::SetMembers { id, .. } | AdminOp::SetGroupDirectory { id, .. } | AdminOp::RenameGroup { id, .. } | AdminOp::RemoveGroup { id } = &body {
            if a.group(id).is_some_and(|g| g.audit_log) && !a.user(&user.id).is_some_and(User::is_full_admin) {
                return Err(refused());
            }
        }
        match body {
            AdminOp::AddPerson { name, display, password, admin: make_admin, maintainer } => {
                only_admin()?;
                let u = a.add_person(&name, &display, &password, Role::from_flags(make_admin, maintainer), &store::homes_dir()).map_err(bad)?;
                // (Under a mounted source only when it is there: homes.rs.)
                let _ = crate::homes::reach(&a, &u).make();
            }
            AdminOp::SetPassword { id, password, current } => {
                if id != user.id {
                    only_admin()?;
                }
                // One's own password is changed only with the one there is now: a borrowed or stolen session
                // can't take the account over. (Slowed down per address like signing in.)
                if id == user.id && a.user(&id).is_some_and(|u| u.password.is_some()) {
                    if !crate::log::may_try(&from) {
                        return Err(problem(429, crate::log::SLOWED));
                    }
                    if current.is_empty() {
                        return Err(problem(403, NEED_CURRENT));
                    }
                    let hash = a.user(&id).and_then(|u| u.password.clone()).unwrap_or_default();
                    if !accounts::password_matches(&hash, &current) {
                        crate::log::count_refused(&from);
                        return Err(problem(403, WRONG_CURRENT));
                    }
                }
                // A member who signs in through the directory or the organisation doesn't give themselves a
                // second way in that would outlive their account there; an admin can.
                if !admin && user.password.is_none() && (user.has_ldap() || user.has_oidc()) {
                    return Err(bad("You sign in through your organisation, so there is no Fileflop password to set. Ask an admin if you need one."));
                }
                a.set_password(&id, &password).map_err(bad)?;
            }
            AdminOp::SetRole { id, admin: make_admin, maintainer } => {
                only_admin()?;
                a.change_role(user, &id, Role::from_flags(make_admin, maintainer)).map_err(bad)?;
            }
            AdminOp::SetDisabled { id, disabled } => {
                only_admin()?;
                if id == user.id {
                    return Err(bad("You can't switch yourself off."));
                }
                a.set_disabled(&id, disabled).map_err(bad)?;
            }
            AdminOp::Approve { id } => {
                only_admin()?;
                let u = a.approve(&id).map_err(bad)?;
                // Their folder now, not before (under a mounted source only when it is there: homes.rs).
                let _ = crate::homes::reach(&a, &u).make();
            }
            AdminOp::Refuse { id } => {
                only_admin()?;
                a.refuse(&id).map_err(bad)?;
                let _ = store::set_zip_password(&id, None);
            }
            AdminOp::LetAskAgain => {
                only_admin()?;
                a.let_ask_again();
            }
            AdminOp::SetDetails { id, display, email, company, note, ends_on } => {
                only_admin()?;
                let ends_on = accounts::valid_day(&ends_on).map_err(bad)?;
                if id == user.id && !ends_on.is_empty() && ends_on < accounts::today().format("%Y-%m-%d").to_string() {
                    return Err(bad("You can't end your own account."));
                }
                a.set_details(&id, accounts::Details { display, email, company, note, ends_on }).map_err(bad)?;
            }
            AdminOp::RemoveUser { id } => {
                only_admin()?;
                if id == user.id {
                    return Err(bad("You can't remove yourself."));
                }
                a.remove_user(&id).map_err(bad)?;
                // Their default password for encrypted downloads goes with them.
                let _ = store::set_zip_password(&id, None);
            }
            AdminOp::AddSection { name, folder, writable, everyone, groups } => {
                only_admin()?;
                let name = name.trim().to_string();
                if name.is_empty() {
                    return Err(bad("Give the section a name."));
                }
                crate::env::name_free(&a, &name).map_err(bad)?;
                if a.sections.iter().any(|s| s.name.to_lowercase() == name.to_lowercase()) {
                    return Err(bad("A shared section with that name is there already."));
                }
                let groups = section_groups(&a, groups)?;
                // No folder given: one of its own, in Fileflop's storage.
                let folder = if folder.trim().is_empty() { folder_of_its_own(&a, &name) } else { free_folder(&a, &folder) }.map_err(bad)?;
                a.sections.push(Section { id: accounts::new_id("s"), name, folder, encrypt: false, sealed: false, writable, everyone, groups, quota_mb: 0 });
            }
            AdminOp::AddMount(n) => {
                // A member's own FTP, S3 or SMB makes the server connect where they say: only when an admin allows it.
                if !admin && !a.members_add_storage {
                    return Err(problem(403, NO_ADD_STORAGE));
                }
                let name = n.name.trim().to_string();
                if name.is_empty() {
                    return Err(bad("Give the mount a name."));
                }
                let id = accounts::new_id("m");
                // An admin's mount for everyone or for chosen groups is of no one person; else it is the adder's own.
                let for_groups = admin && !n.everyone && n.for_groups;
                let groups = if for_groups { section_groups(&a, n.groups.clone())? } else { Vec::new() };
                let owner = if for_groups { String::new() } else { user.id.clone() };
                let mut m = Mount { id: id.clone(), name, kind: AMount::Folder, folder: PathBuf::new(), nfs_source: String::new(), ftp: Default::default(), s3: Default::default(), smb: Default::default(), encrypt: false, sealed: false, writable: n.writable, everyone: admin && n.everyone, owner, groups };
                if n.encrypt {
                    // Only an admin decides what the server's key opens, and only with a key to encrypt with.
                    only_admin()?;
                    app.keys.for_sealing().map_err(bad)?;
                    (m.encrypt, m.sealed) = (true, true);
                }
                // (Where it is and how it is reached: checked as a change is, mount_edit.rs.)
                crate::mount_edit::connection(&a, &mut m, &n, admin)?;
                a.mounts.push(m);
            }
            AdminOp::EditMount { id, mount } => crate::mount_edit::edit(&mut a, user, &id, mount)?,
            AdminOp::RemovePlace { id, section } => {
                if section {
                    only_admin()?;
                    crate::env::not_a_place_of_it(&a, &id).map_err(bad)?;
                    a.sections.retain(|s| s.id != id);
                } else {
                    let m = a.mounts.iter().find(|m| m.id == id).cloned().ok_or_else(gone)?;
                    if !admin && m.owner != user.id {
                        return Err(refused());
                    }
                    crate::env::not_a_place_of_it(&a, &id).map_err(bad)?;
                    if m.kind == AMount::Nfs && !m.nfs_source.is_empty() {
                        let _ = nfs::disconnect(&m.folder);
                    }
                    a.mounts.retain(|x| x.id != id);
                }
            }
            AdminOp::RenamePlace { id, section, name } => {
                let name = name.trim().to_string();
                if name.is_empty() || name.chars().count() > 80 || name.chars().any(char::is_control) {
                    return Err(bad("Give it a name of 1 to 80 characters."));
                }
                crate::env::not_a_place_of_it(&a, &id).map_err(bad)?;
                if section {
                    only_admin()?;
                    crate::env::name_free(&a, &name).map_err(bad)?;
                    if a.sections.iter().any(|s| s.id != id && s.name.to_lowercase() == name.to_lowercase()) {
                        return Err(bad("A shared section with that name is there already."));
                    }
                    a.sections.iter_mut().find(|s| s.id == id).ok_or_else(gone)?.name = name;
                } else {
                    let m = a.mounts.iter_mut().find(|m| m.id == id).ok_or_else(gone)?;
                    if !admin && m.owner != user.id {
                        return Err(refused());
                    }
                    m.name = name;
                }
            }
            AdminOp::SaveProvider { enabled, issuer, client_id, client_secret, create_accounts, groups_scope, ca_file } => {
                only_admin()?;
                // (What the environment sets is refused here, and kept: env.rs.)
                let typed = client_secret.as_deref().is_some_and(|s| !s.is_empty());
                let mut next = crate::env::Parts::of(&a);
                let p = &mut next.provider;
                (p.enabled, p.config.issuer, p.config.client_id, p.create_accounts) = (enabled, issuer.trim().to_string(), client_id.trim().to_string(), create_accounts);
                p.groups_scope = groups_scope;
                p.config.ca_file = ca_file.trim().to_string();
                if let Some(s) = client_secret {
                    p.config.client_secret = s;
                }
                crate::env::guard(&a, fileflop_shared::env::OIDC, &mut next, typed).map_err(bad)?;
                if next.provider.enabled {
                    crate::env::check_oidc(&a, &next.provider).map_err(bad)?;
                }
                a.provider = next.provider;
            }
            AdminOp::SaveDirectory(n) => {
                only_admin()?;
                let typed = n.bind_password.as_deref().is_some_and(|s| !s.is_empty());
                let mut next = crate::env::Parts::of(&a);
                next.ldap = crate::ldap::merged(&a.ldap, n);
                crate::env::guard(&a, fileflop_shared::env::LDAP, &mut next, typed).map_err(bad)?;
                if next.ldap.enabled {
                    crate::env::check_ldap(&a, &next.ldap).map_err(bad)?;
                }
                a.ldap = next.ldap;
            }
            AdminOp::SaveAccess { users, provider_groups, directory_groups, approval } => {
                only_admin()?;
                let approval = approval.unwrap_or(a.approval);
                if approval != a.approval {
                    crate::env::not_set_by_it(&a, fileflop_shared::env::SIGN_IN_APPROVAL).map_err(bad)?;
                }
                let users = accounts::user_list(&users).map_err(bad)?;
                let mut next = crate::env::Parts::of(&a);
                next.provider.groups = accounts::group_names(&provider_groups).join(", ");
                next.ldap.member_group = directory_groups.trim().to_string();
                crate::env::guard(&a, fileflop_shared::env::SIGN_IN_GROUPS, &mut next, false).map_err(bad)?;
                (next.provider.users, next.ldap.users) = (users.clone(), users);
                (a.provider, a.ldap) = (next.provider, next.ldap);
                a.approval = approval;
            }
            AdminOp::SetSignInFirst(first) => {
                only_admin()?;
                a.sign_in_first = first;
            }
            AdminOp::SaveMail(n) => {
                only_admin()?;
                let typed = n.password.as_deref().is_some_and(|s| !s.is_empty());
                let mut next = crate::env::Parts::of(&a);
                next.mail = crate::mail::merged(&a.mail, n);
                crate::env::guard(&a, fileflop_shared::env::MAIL, &mut next, typed).map_err(bad)?;
                if next.mail.enabled {
                    crate::mail::check(&next.mail).map_err(bad)?;
                }
                a.mail = next.mail;
            }
            AdminOp::SaveMeaning(n) => {
                only_admin()?;
                let typed = n.key.as_deref().is_some_and(|s| !s.is_empty());
                let mut next = crate::env::Parts::of(&a);
                next.meaning = crate::meaning::merged(&a.meaning, n);
                crate::env::guard(&a, fileflop_shared::env::EMBEDDINGS, &mut next, typed).map_err(bad)?;
                if next.meaning.enabled {
                    crate::meaning::check(&next.meaning).map_err(bad)?;
                }
                a.meaning = next.meaning;
                app.search.meaning.changed();
            }
            AdminOp::Unlink { id, directory } => {
                only_admin()?;
                a.unlink(&id, directory).map_err(bad)?;
            }
            AdminOp::AddGroup { name } => {
                only_admin()?;
                a.add_group(&name).map_err(bad)?;
            }
            AdminOp::RenameGroup { id, name } => {
                only_admin()?;
                a.rename_group(&id, &name).map_err(bad)?;
            }
            AdminOp::RemoveGroup { id } => {
                only_admin()?;
                a.remove_group(&id).map_err(bad)?;
            }
            AdminOp::SetMembers { id, members } => {
                only_admin()?;
                a.set_members(&id, &members).map_err(bad)?;
            }
            AdminOp::SetGroupDirectory { id, directory } => {
                only_admin()?;
                a.groups.iter_mut().find(|g| g.id == id).ok_or_else(gone)?.directory = directory;
            }
            AdminOp::SetAuditLog { id, group, allow } => {
                if !a.user(&user.id).is_some_and(User::is_full_admin) {
                    return Err(refused());
                }
                if group {
                    a.groups.iter_mut().find(|g| g.id == id).ok_or_else(gone)?.audit_log = allow;
                } else {
                    a.users.iter_mut().find(|u| u.id == id).ok_or_else(gone)?.audit_log = allow;
                }
            }
            AdminOp::SetRights { id, group, rights } => {
                only_admin()?;
                if rights.space_mb > MOST_QUOTA_MB {
                    return Err(bad("That space limit is too big."));
                }
                if group {
                    a.groups.iter_mut().find(|g| g.id == id).ok_or_else(gone)?.rights = rights;
                } else {
                    a.users.iter_mut().find(|u| u.id == id).ok_or_else(gone)?.rights = rights;
                }
            }
            AdminOp::SetSectionAccess { id, everyone, groups } => {
                only_admin()?;
                crate::env::not_a_place_of_it(&a, &id).map_err(bad)?;
                let groups = section_groups(&a, groups)?;
                let s = a.sections.iter_mut().find(|s| s.id == id).ok_or_else(gone)?;
                s.everyone = everyone;
                s.groups = groups;
            }
            AdminOp::SetMountAccess { id, everyone, groups } => {
                only_admin()?;
                crate::env::not_a_place_of_it(&a, &id).map_err(bad)?;
                let groups = section_groups(&a, groups)?;
                let m = a.mounts.iter_mut().find(|m| m.id == id).ok_or_else(gone)?;
                // Someone's own mount (with their own FTP login, say) stays theirs.
                if !m.everyone && !m.owner.is_empty() {
                    return Err(bad("That mount is someone's own: only they see it."));
                }
                m.everyone = everyone;
                m.owner.clear();
                m.groups = groups;
            }
            AdminOp::SetMemberHomes { on } => {
                only_admin()?;
                crate::env::not_set_by_it(&a, fileflop_shared::env::MY_FILES_FOR_MEMBERS).map_err(bad)?;
                a.no_member_homes = !on;
            }
            AdminOp::SetMembersAddStorage { on } => {
                only_admin()?;
                crate::env::not_set_by_it(&a, fileflop_shared::env::MEMBERS_ADD_STORAGE).map_err(bad)?;
                a.members_add_storage = on;
            }
            AdminOp::SetHomeQuota { mb } => {
                only_admin()?;
                crate::env::not_set_by_it(&a, fileflop_shared::env::HOME_QUOTA_MB).map_err(bad)?;
                if mb > MOST_QUOTA_MB {
                    return Err(bad("That quota is too big."));
                }
                a.home_quota_mb = mb;
            }
            AdminOp::SetSectionQuota { id, mb } => {
                only_admin()?;
                crate::env::not_a_place_of_it(&a, &id).map_err(bad)?;
                if mb > MOST_QUOTA_MB {
                    return Err(bad("That quota is too big."));
                }
                a.sections.iter_mut().find(|s| s.id == id).ok_or_else(gone)?.quota_mb = mb;
            }
            AdminOp::SetLanguages { languages, default } => {
                only_admin()?;
                let (languages, default) = fileflop_shared::words::checked(&languages, &default).map_err(bad)?;
                let (now, now_default) = a.languages_now();
                if languages != now {
                    crate::env::not_set_by_it(&a, fileflop_shared::env::LANGUAGES).map_err(bad)?;
                }
                if default != now_default {
                    crate::env::not_set_by_it(&a, fileflop_shared::env::LANGUAGE).map_err(bad)?;
                }
                a.languages = languages;
                a.language = default;
            }
            AdminOp::SaveServer(_) | AdminOp::Disconnect { .. } | AdminOp::LinkDirectory { .. } => {}
            AdminOp::SetFeatures(_) | AdminOp::SetStart { .. } | AdminOp::SetLooks { .. } | AdminOp::SetPicture { .. } | AdminOp::RemovePicture | AdminOp::EndLink { .. } | AdminOp::SetLinkDays { .. } | AdminOp::SetTabIcon { .. } => {}
            AdminOp::SaveFieldSet(_) | AdminOp::RemoveFieldSet { .. } => {}
            AdminOp::SetSearch { .. } | AdminOp::RebuildSearch | AdminOp::Encryption(_) => {}
        }
        a.save().map_err(|e| problem(500, &format!("The accounts couldn't be saved: {e}")))
    })();
    match r {
        Ok(()) => {
            crate::log::done(noted);
            // A new password signs that person out everywhere but in the browser it was set in.
            if let Some(id) = new_password {
                let here = http::session_of(&req);
                app.sessions.lock().unwrap().end_others(&id, here.as_deref());
                app.hub.end_others(&id, here.as_deref());
            }
            // People who were removed or switched off hear nothing more; everyone else looks again at
            // which places they have.
            app.hub.keep_people(&app.accounts.lock().unwrap());
            // Rebuilding changes no settings and must not invalidate open folder snapshots.
            if !rebuild {
                app.hub.places_changed(&http::page_of(&req));
            }
            // Search operations already scheduled their own scan in search::admin.
            if !search_change {
                app.search.jobs.everything();
            }
            admin_get(req, app, user)
        }
        Err(a) => respond(req, a),
    }
}

/// The folders of the server, for choosing one to share or mount (admins only).
fn folders(req: Request, user: &User) {
    if !user.is_admin() {
        return respond(req, refused());
    }
    let r = folders_under(&folders_top(), &q(&req, "path"));
    reply(req, r);
}

/// Where the folder chooser starts and stays: the folder volumes are given to the container at, `/mnt`
/// unless `FILEFLOP_FOLDERS` names another. The rest of the server's disk is nobody's to browse.
fn folders_top() -> PathBuf {
    let set = std::env::var("FILEFLOP_FOLDERS").ok().map(|v| v.trim().to_string()).filter(|v| Path::new(v).is_absolute());
    PathBuf::from(set.unwrap_or_else(|| "/mnt".into()))
}

/// The folders in `asked`, which is `top` or something under it (anything else: `top`). At the top there
/// is no way further up. A top that isn't there is an empty list, not a fault.
fn folders_under(top: &Path, asked: &str) -> Result<FolderList, Answer> {
    let Ok(top) = top.canonicalize() else {
        return Ok(FolderList { path: top.display().to_string(), parent: None, folders: Vec::new() });
    };
    let path = Some(asked.trim()).filter(|a| !a.is_empty()).and_then(|a| Path::new(a).canonicalize().ok()).filter(|p| p.starts_with(&top)).unwrap_or_else(|| top.clone());
    let rd = std::fs::read_dir(&path).map_err(|_| problem(403, "That folder can't be opened."))?;
    let mut names: Vec<String> = rd.flatten().filter(|i| i.path().is_dir()).map(|i| i.file_name().to_string_lossy().to_string()).filter(|n| n != OWN_DIR).collect();
    names.sort_by_cached_key(|name| model::NaturalKey::new(name));
    let parent = if path == top { None } else { path.parent().map(|p| p.display().to_string()) };
    Ok(FolderList { path: path.display().to_string(), parent, folders: names })
}

/// The "Try it" button of the LDAP settings (admins only): a sentence about what would happen.
fn ldap_try(mut req: Request, app: &App, user: &User) {
    if !user.is_admin() {
        return respond(req, refused());
    }
    let r = read_json::<DirectoryTry>(&mut req).map(|t| crate::ldap::try_it(app, t));
    reply(req, r);
}

/// "Try it" of the form of external storage (admins, and members while they may add storage): mount_edit.rs.
fn mount_try(mut req: Request, app: &App, user: &User) {
    let r = read_json::<fileflop_shared::api::MountTry>(&mut req).and_then(|t| crate::mount_edit::try_it(app, user, t));
    reply(req, r);
}

/// "Send a test mail" (admins only): the settings as typed, to the admin's own address; a sentence.
fn mail_try(mut req: Request, app: &App, user: &User) {
    if !user.is_admin() {
        return respond(req, refused());
    }
    let r = read_json::<fileflop_shared::api::MailSettings>(&mut req).map(|s| crate::mail::try_it(app, user, s));
    reply(req, r);
}

/// "Test" of search by meaning (admins only): the settings as typed; a sentence.
fn meaning_try(mut req: Request, app: &App, user: &User) {
    if !user.is_admin() {
        return respond(req, refused());
    }
    let r = read_json::<fileflop_shared::search::MeaningSettings>(&mut req).and_then(|s| crate::meaning::try_it(app, s).map_err(bad));
    reply(req, r);
}

// ───────────────────────── the way in ─────────────────────────

/// `by_key`: the person of a key for other programs the request came with (http.rs let it through, to
/// a route keys may reach); then the session cookie is not looked at.
pub fn handle(req: Request, app: &App, method: &Method, route: &str, by_key: Option<User>) {
    let post = *method == Method::Post;
    let who = |req: &Request| if by_key.is_some() { by_key.clone() } else { signed_in(app, req) };
    match (route, post) {
        ("state", false) => {
            let user = who(&req);
            let s = state(app, user.as_ref(), &req);
            return respond(req, json(&s));
        }
        ("first", true) => return first_run(req, app),
        // This Fileflop's picture: for anyone, also before signing in (its name and theme are in the state).
        ("looks/picture", false) => return crate::control::picture(req, app),
        ("sign-in", true) => return sign_in(req, app),
        ("sign-out", true) => {
            if let Some(u) = signed_in(app, &req) {
                crate::log::signed_out(&u);
            }
            let c = http::end_session(app, &req);
            return respond(req, json(&true).with_header(c));
        }
        _ => {}
    }
    let Some(user) = who(&req) else {
        return respond(req, problem(401, "Please sign in again."));
    };
    // (Long answers are counted per person: door.rs.)
    let _serving = crate::door::serving(&user.id);
    // Features switched off for everyone (control.rs).
    if let Err(a) = crate::control::gate(app, route, &q(&req, "sub")) {
        return respond(req, a);
    }
    // The Scratchpad, all of it, only with its right.
    if route.starts_with("pad") && !rights(app, &user).pad {
        return respond(req, problem(403, NO_PAD));
    }
    match (route, post) {
        ("list", false) => list(req, app, &user, Listing::Entries),
        ("list/page", false) => list(req, app, &user, Listing::Page),
        ("list/with-about", false) => list(req, app, &user, Listing::Both),
        ("index", false) => index(req, app, &user),
        ("meta", false) => meta(req, app, &user),
        ("size", false) => size(req, app, &user),
        ("room", false) => room(req, app, &user),
        ("thumb", false) => picture(req, app, &user, thumbs::THUMB_EDGE),
        ("preview", false) => picture(req, app, &user, thumbs::PREVIEW_EDGE),
        ("detail", false) => detail(req, app, &user),
        ("list/about", false) => list(req, app, &user, Listing::About),
        ("text", false) => text(req, app, &user),
        ("head", false) => head(req, app, &user),
        // The page's own editor for text and code files (editors.rs).
        // Who has which file open (opens.rs).
        ("open", true) => {
            let (page, session, mut req) = (http::page_of(&req), http::session_of(&req).unwrap_or_default(), req);
            let r = read_json(&mut req).and_then(|s| crate::opens::said(app, &user, &session, &page, s));
            reply(req, r)
        }
        ("opens", false) => {
            let r = crate::opens::seen(app, &user, &q(&req, "root"), &q(&req, "path"));
            reply(req, r)
        }
        ("text/open", false) => crate::editors::open_text(req, app, &user),
        ("text/save", true) => crate::editors::save_text(req, app, &user),
        ("zip", false) => zip_list(req, app, &user),
        // A mail file looked at, and its attachments (mail_file.rs, plan 056).
        ("mail-file", false) => crate::mail_file::show(req, app, &user),
        ("mail-file/part", false) => crate::mail_file::part(req, app, &user),
        ("mail-file/save", true) => crate::mail_file::save(req, app, &user),
        ("file", false) => file(req, app, &user),
        // All the pages of an Apple file, as a PDF LibreOffice makes (converted.rs, plan 054).
        ("as-pdf", false) => as_pdf(req, app, &user),
        // A copy of a video or sound file the browser can't play (playable.rs, plan 055).
        ("playable", false) => crate::playable::state_route(req, app, &user),
        ("playable", true) => crate::playable::start_route(req, app, &user),
        ("playable/file", false) => crate::playable::file_route(req, app, &user),
        ("op", true) => op(req, app, &user),
        ("upload", true) => upload(req, app, &user),
        // Big files in pieces that go on where they stopped (upload_pieces.rs).
        ("upload/start", true) => crate::upload_pieces::start(req, app, &user),
        ("upload/piece", true) => crate::upload_pieces::piece(req, app, &user),
        ("upload/finish", true) => crate::upload_pieces::finish(req, app, &user),
        ("upload/drop", true) => crate::upload_pieces::drop_it(req, app, &user),
        ("prefs", true) => prefs(req, app, &user),
        ("prefs/zip-password", true) => zip_password(req, app, &user),
        ("download", true) => crate::download::prepare(req, app, &user),
        (r, false) if r.starts_with("ticket/") => {
            let id = r.trim_start_matches("ticket/").to_string();
            crate::download::redeem(req, app, &user, &id)
        }
        ("remote/list", false) => remote_list(req, app, &user),
        ("remote/file", false) => remote_file(req, app, &user),
        ("remote/op", true) => remote_op(req, app, &user),
        ("remote/upload", true) => remote_upload(req, app, &user),
        ("admin", false) => admin_get(req, app, &user),
        ("admin", true) => admin_post(req, app, &user),
        // What takes the room, counted in the background (usage.rs).
        ("admin/usage", false) => crate::usage::route(req, &user, false),
        ("admin/usage/count", true) => crate::usage::route(req, &user, true),
        ("folders", false) => folders(req, &user),
        // The Users page: syncing with the directory, where people's files are (users.rs).
        (r, post) if r.starts_with("users/") => crate::users::route(req, app, &user, r, post),
        ("pads", false) => pads_list(req, app, &user),
        ("pads/removed", false) => reply(req, Ok(app.pads.removed(&user.id))),
        ("pad", false) => pad_open(req, app, &user),
        ("pad/since", false) => {
            let revision = q(&req, "revision").parse().unwrap_or(usize::MAX);
            let r = pad_access(app, &user, &q(&req, "pad")).and_then(|a| app.pads.since(&a.owner, &q(&req, "pad"), &q(&req, "epoch"), revision).map_err(no));
            reply(req, r)
        }
        // The history is the owner's only: it may hold what was there before the pad was shared.
        ("pad/versions", false) => {
            let r = pad_access(app, &user, &q(&req, "pad")).and_then(|a| {
                a.owners_only().map_err(no)?;
                app.pads.versions(&a.owner, &q(&req, "pad")).map_err(no)
            });
            reply(req, r)
        }
        ("pad/version", false) => {
            let r = pad_access(app, &user, &q(&req, "pad")).and_then(|a| {
                a.owners_only().map_err(no)?;
                app.pads.version_text(&a.owner, &q(&req, "pad"), &q(&req, "version")).map(|text| Text { text, cut: false, binary: false }).map_err(no)
            });
            reply(req, r)
        }
        ("pad/edit", true) => pad_edit(req, app, &user),
        ("pad/new", true) => pad_change(req, app, &user, |r: PadNew| app.pads.create(&user.id, &r.title, &r.text)),
        ("pad/rename", true) => pad_owners(req, app, &user, |r: &PadRename| r.pad.clone(), |r, a| app.pads.rename(&a.owner, &r.pad, &r.title)),
        ("pad/pin", true) => pad_owners(req, app, &user, |r: &PadPin| r.pad.clone(), |r, a| app.pads.pin(&a.owner, &r.pad, r.pinned)),
        ("pad/remove", true) => pad_owners(req, app, &user, |r: &PadRef| r.pad.clone(), |r, a| {
            let title = app.pads.info_of(&a.owner, &r.pad).map(|i| i.title).unwrap_or_default();
            app.pads.remove(&a.owner, &r.pad)?;
            crate::pad_share::removed(app, &user, &r.pad, &title, &a.audience);
            Ok(())
        }),
        ("pad/bring-back", true) => pad_change(req, app, &user, |r: PadRef| app.pads.bring_back(&user.id, &r.pad)),
        ("pad/restore", true) => pad_owners(req, app, &user, |r: &PadRef| r.pad.clone(), |r, a| app.pads.restore(&a.owner, &r.pad, &r.version, |e| crate::pad_share::tell_edit(app, &a.audience, &user.id, e))),
        ("pad/share", true) => pad_share_set(req, app, &user),
        ("pad/leave", true) => pad_leave(req, app, &user),
        ("pad/to-file", true) => pad_to_file(req, app, &user),
        ("pad/from-file", true) => pad_from_file(req, app, &user),
        ("ldap-try", true) => ldap_try(req, app, &user),
        ("mount-try", true) => mount_try(req, app, &user),
        ("mail-try", true) => mail_try(req, app, &user),
        ("meaning-try", true) => meaning_try(req, app, &user),
        ("mail-log", false) if user.is_admin() => reply(req, Ok(crate::mail::log_for_admin(app))),
        ("mail-log", false) => respond(req, refused()),
        ("performance", false) if user.is_admin() => respond(req, json(&crate::performance::snapshot())),
        ("performance", false) => respond(req, refused()),
        ("log", false) => {
            let page = {
                let a = app.accounts.lock().unwrap();
                if !a.may_read_audit_log(&user.id) {
                    return respond(req, refused());
                }
                crate::log::for_admin(&req, &a)
            };
            reply(req, Ok(page))
        }
        ("export/env" | "export/json", false) => crate::export::answer(req, app, &user, route),
        ("log/mine", false) => {
            let page = {
                let a = app.accounts.lock().unwrap();
                crate::log::mine(&user, &a)
            };
            reply(req, Ok(page))
        }
        ("people", false) => reply(req, Ok(crate::sharing::people(app, &user))),
        ("shares", false) => reply(req, Ok(crate::sharing::mine(app, &user))),
        ("share", true) => crate::sharing::change(req, app, &user),
        ("comments", false) => crate::comments::list(req, app, &user),
        ("comment", true) => crate::comments::change(req, app, &user),
        ("collections", false) => crate::collections::list(req, app, &user),
        ("collection", false) => crate::collections::show(req, app, &user),
        ("collection", true) => crate::collections::post(req, app, &user),
        ("groups", false) => reply(req, Ok(crate::sharing::groups(app))),
        ("keys", false) => crate::keys::mine(req, app, &user),
        ("keys/all", false) => crate::keys::all(req, app, &user),
        ("keys", true) => crate::keys::change(req, app, &user),
        ("links/all", false) => crate::control::links_for_admin(req, app, &user),
        ("search", false) => crate::search::answer(req, app, &user),
        ("search/pads", false) => crate::search::pads_answer(req, app, &user),
        ("search/state", false) => crate::search::state(req, app, &user),
        ("encryption", false) => crate::convert::state(req, app, &user),
        // "Edit in …" (editors.rs).
        ("edit", false) => crate::editors::info(req, app, &user),
        ("edit/save", true) => crate::editors::save(req, app, &user),
        ("edit/made", false) => crate::editors::made(req, app, &user),
        _ => respond(req, problem(404, "Not here.")),
    }
}

#[cfg(test)]
mod chooser_tests {
    use super::folders_under;

    #[test]
    fn the_folder_chooser_stays_under_its_top() {
        let d = crate::tests::scratch("chooser");
        std::fs::create_dir_all(d.join("mnt/team/2026")).unwrap();
        std::fs::create_dir_all(d.join("elsewhere")).unwrap();
        let top = d.join("mnt").canonicalize().unwrap();
        // Nothing asked, something outside, and a way out with "..": all the top, with no way up.
        for asked in [String::new(), d.join("elsewhere").display().to_string(), format!("{}/team/../..", top.display()), "/".to_string()] {
            let l = folders_under(&top, &asked).ok().unwrap();
            assert_eq!((l.path.as_str(), l.parent.is_none(), l.folders.clone()), (top.to_str().unwrap(), true, vec!["team".to_string()]), "{asked}");
        }
        // Under it: listed, and the way up is there.
        let l = folders_under(&top, &top.join("team").display().to_string()).ok().unwrap();
        assert_eq!((l.folders, l.parent), (vec!["2026".to_string()], Some(top.display().to_string())));
        // A top that isn't there: an empty list.
        let none = folders_under(&d.join("not-there"), "").ok().unwrap();
        assert!(none.folders.is_empty() && none.parent.is_none());
    }
}
