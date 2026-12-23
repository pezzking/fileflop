//! The Users page's own requests (admins only; every change a POST with the `X-Fileflop` header, as all of
//! them; closed to keys, as every route not listed in keys.rs):
//!
//!   GET  /api/users/view            what the page shows besides the table (`UsersView`)
//!   POST /api/users/sync            "Sync users now" (sync.rs): the report
//!   POST /api/users/home            where one person's files are (`SetHome`)
//!   POST /api/users/default-home    where new users' files are made (`SetDefaultHome`)
//!   POST /api/users/apply-default   the default given to people who still have their place by default
//!   GET  /api/users/folders         the folders in a folder of a mounted source (`?mount=&path=`)
//!   POST /api/users/new-folder      a new folder there (`NewMountFolder`)
//!
//! Every change is written to the activity log, with names and places only.

use crate::accounts::{Accounts, User};
use crate::homes::{self, HomeIn};
use crate::http::{json, problem, query, read_json, respond, Answer, App};
use fileflop_shared::api::{LogEvent, LogKind};
use fileflop_shared::env::HOME_TEMPLATE;
use fileflop_shared::users::*;
use tiny_http::Request;

pub fn route(req: Request, app: &App, user: &User, route: &str, post: bool) {
    if !user.is_admin() {
        return respond(req, problem(403, "Only admins can do that."));
    }
    match (route, post) {
        ("users/view", false) => respond(req, json(&view(app))),
        ("users/sync", true) => {
            let r = crate::sync::run(app, Some(user));
            if !r.added.is_empty() {
                app.hub.keep_people(&app.accounts.lock().unwrap());
            }
            respond(req, json(&r))
        }
        ("users/home", true) => {
            let mut req = req;
            let mut s: SetHome = match read_json(&mut req) {
                Ok(b) => b,
                Err(a) => return respond(req, a),
            };
            // The folder is looked at before the accounts are held (a network folder may be slow).
            if let HomeChoice::Mount { mount, path } = &mut s.choice {
                match chosen_folder(app, mount, path) {
                    Ok(rel) => *path = rel,
                    Err(e) => return respond(req, problem(400, &e)),
                }
            }
            changed_with(req, app, user, s, set_home)
        }
        ("users/default-home", true) => {
            let mut req = req;
            let s: SetDefaultHome = match read_json(&mut req) {
                Ok(b) => b,
                Err(a) => return respond(req, a),
            };
            if let Err(e) = default_parent_there(app, &s) {
                return respond(req, problem(400, &e));
            }
            changed_with(req, app, user, s, default_home)
        }
        ("users/apply-default", true) => changed(req, app, user, apply_default),
        ("users/folders", false) => {
            let r = folders(app, &query(&req, "mount").unwrap_or_default(), &query(&req, "path").unwrap_or_default());
            respond(req, r.map(|f| json(&f)).unwrap_or_else(|e| problem(400, &e)))
        }
        ("users/new-folder", true) => {
            let mut req = req;
            let n: NewMountFolder = match read_json(&mut req) {
                Ok(n) => n,
                Err(a) => return respond(req, a),
            };
            let r = new_folder(app, &n);
            if r.is_ok() {
                let mut e = by(user);
                e.kind = LogKind::Made;
                e.place = app.accounts.lock().unwrap().mounts.iter().find(|m| m.id == n.mount).map(|m| m.name.clone()).unwrap_or_default();
                e.paths.push(format!("/{}", [n.path.trim_matches('/'), n.name.trim()].iter().filter(|p| !p.is_empty()).cloned().collect::<Vec<_>>().join("/")));
                e.detail = "a folder".into();
                crate::log::write(&e);
            }
            respond(req, r.map(|f| json(&f)).unwrap_or_else(|e| problem(400, &e)))
        }
        _ => respond(req, problem(404, "Not here.")),
    }
}

fn by(user: &User) -> LogEvent {
    let mut e = LogEvent::new(LogKind::People);
    e.who = user.name.clone();
    e.who_id = user.id.clone();
    e
}

/// A change: read, made with the accounts held (it gives the log's words), saved; the page's view back.
fn changed<T: serde::de::DeserializeOwned>(mut req: Request, app: &App, user: &User, f: fn(&mut Accounts, &User, T) -> Result<Vec<(String, String)>, String>) {
    let body: T = match read_json(&mut req) {
        Ok(b) => b,
        Err(a) => return respond(req, a),
    };
    changed_with(req, app, user, body, f)
}

fn changed_with<T>(req: Request, app: &App, user: &User, body: T, f: fn(&mut Accounts, &User, T) -> Result<Vec<(String, String)>, String>) {
    let r: Result<Vec<(String, String)>, Answer> = (|| {
        let mut a = app.accounts.lock().unwrap();
        let mut before = a.clone();
        let notes = match f(&mut a, user, body) {
            Ok(n) => n,
            // (Nothing of a change that failed half-way stays.)
            Err(e) => {
                std::mem::swap(&mut *a, &mut before);
                return Err(problem(400, &e));
            }
        };
        if let Err(e) = a.save() {
            std::mem::swap(&mut *a, &mut before);
            return Err(problem(500, &format!("The accounts couldn't be saved: {e}")));
        }
        Ok(notes)
    })();
    match r {
        Ok(notes) => {
            for (to, words) in notes {
                let mut e = by(user);
                e.to = to;
                e.detail = words;
                crate::log::write(&e);
            }
            // Places may have moved: pages look again, and the index reads them again.
            app.hub.keep_people(&app.accounts.lock().unwrap());
            app.hub.places_changed("");
            app.search.jobs.everything();
            respond(req, json(&view(app)))
        }
        Err(a) => respond(req, a),
    }
}

fn set_home(a: &mut Accounts, _: &User, s: SetHome) -> Result<Vec<(String, String)>, String> {
    let u = a.user(&s.id).cloned().ok_or("That user is gone.")?;
    let to = match s.choice {
        HomeChoice::Default => match homes::by_default(a, &u) {
            Ok(Some((h, _))) => Some(h),
            Ok(None) => None,
            Err(e) => return Err(format!("The default place can't be used for {}: {e}", u.name)),
        },
        HomeChoice::Own => Some(HomeIn { mount: String::new(), path: String::new(), by_hand: true }),
        // (The folder was looked at already: `chosen_folder`.)
        HomeChoice::Mount { mount, path } => {
            let m = homes::source(a, &mount)?.clone();
            let h = HomeIn { mount: m.id.clone(), path, by_hand: true };
            let real = homes::path_of(a, &u.id, &h).ok_or("That mounted source is gone.")?;
            homes::is_free(a, &u.id, &real)?;
            Some(h)
        }
    };
    let words = homes::set(a, &u.id, to)?;
    Ok(vec![(u.name, words)])
}

/// A folder chosen in a mounted source for someone's files, looked at without holding the accounts: there,
/// inside the source (links followed), not its top, and Fileflop may write in it. Gives the path inside it.
fn chosen_folder(app: &App, mount: &str, path: &str) -> Result<String, String> {
    let m = homes::source(&app.accounts.lock().unwrap(), mount)?.clone();
    if let Some(w) = homes::reach_of_source(&m) {
        return Err(w);
    }
    let top = m.folder.canonicalize().map_err(|_| homes::source_away(&m))?;
    let real = crate::share::inside(&top, &fileflop_shared::model::abs(&top, path)).filter(|r| r.is_dir()).ok_or("That folder isn't there any more.")?;
    let rel = fileflop_shared::model::rel(&top, &real);
    if rel.is_empty() {
        return Err(format!("That is the whole mounted source \"{}\". Choose or make a folder inside it.", m.name));
    }
    if rel.split('/').any(|p| p == fileflop_shared::model::OWN_DIR) {
        return Err("That folder is Fileflop's own.".into());
    }
    if !homes::writable(&real) {
        return Err("Fileflop can't write in that folder (it runs as user 10001 in its image). Give that user the right to write there, or choose another folder.".into());
    }
    Ok(rel)
}

/// The folder that holds the users' folders should be there (only each user's own last folder is made).
fn default_parent_there(app: &App, s: &SetDefaultHome) -> Result<(), String> {
    if s.mount.trim().is_empty() {
        return Ok(());
    }
    let m = homes::source(&app.accounts.lock().unwrap(), s.mount.trim())?.clone();
    let pattern = homes::check_pattern(&s.pattern)?;
    if let Some(w) = homes::reach_of_source(&m) {
        return Err(format!("{w} The default can be set once it is back."));
    }
    let parent = pattern.rsplit_once('/').map(|(p, _)| p).unwrap_or("");
    if !parent.contains('{') && !fileflop_shared::model::abs(&m.folder, parent).is_dir() {
        return Err(format!("\"{}\" has no folder {parent}. Make it first (with the folder chooser of a user's page), then set the default.", m.name));
    }
    Ok(())
}

fn default_home(a: &mut Accounts, _: &User, s: SetDefaultHome) -> Result<Vec<(String, String)>, String> {
    crate::env::not_set_by_it(a, HOME_TEMPLATE)?;
    let t = homes::template_of(a, &s.mount, &s.pattern)?;
    let words = if t.mount.is_empty() { format!("New users' files will be in {}", homes::OWN_STORAGE) } else { format!("New users' files will be in {} / {}", homes::source(a, &t.mount)?.name, t.pattern) };
    a.home_template = t;
    Ok(vec![(String::new(), words)])
}

fn apply_default(a: &mut Accounts, _: &User, s: ApplyDefault) -> Result<Vec<(String, String)>, String> {
    let mut notes = Vec::new();
    let mut refused = Vec::new();
    for id in s.ids {
        let Some(u) = a.user(&id).cloned() else { continue };
        if u.home_in.as_ref().is_some_and(|h| h.by_hand) {
            continue;
        }
        match homes::by_default(a, &u) {
            Ok(to) => {
                let to = to.map(|(h, _)| h);
                if to.as_ref().map(|h| (&h.mount, &h.path)) == u.home_in.as_ref().map(|h| (&h.mount, &h.path)) {
                    continue;
                }
                notes.push((u.name.clone(), homes::set(a, &u.id, to)?));
            }
            Err(e) => refused.push(format!("{} ({e})", u.name)),
        }
    }
    if notes.is_empty() && !refused.is_empty() {
        return Err(format!("Nobody was changed: {}", refused.join("; ")));
    }
    Ok(notes)
}

/// The folders in a folder of a mounted source, checked as everywhere: links resolved, nothing outside it,
/// nothing of Fileflop's own. Whether Fileflop may write there is tried.
fn folders(app: &App, mount: &str, path: &str) -> Result<MountFolders, String> {
    let m = homes::source(&app.accounts.lock().unwrap(), mount)?.clone();
    if let Some(w) = homes::reach_of_source(&m) {
        return Err(w);
    }
    let top = m.folder.canonicalize().map_err(|_| homes::source_away(&m))?;
    let real = crate::share::inside(&top, &fileflop_shared::model::abs(&top, path)).filter(|r| r.is_dir()).ok_or("That folder isn't there any more.")?;
    let mut folders: Vec<String> = std::fs::read_dir(&real)
        .map_err(|_| "That folder can't be read.".to_string())?
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| !n.starts_with('.'))
        .filter(|n| crate::share::inside(&top, &real.join(n)).is_some_and(|p| p.is_dir()))
        .collect();
    folders.sort_by_cached_key(|name| fileflop_shared::model::NaturalKey::new(name));
    Ok(MountFolders { mount: m.id.clone(), mount_name: m.name.clone(), path: fileflop_shared::model::rel(&top, &real), folders, writable: homes::writable(&real) })
}

fn new_folder(app: &App, n: &NewMountFolder) -> Result<MountFolders, String> {
    let name = n.name.trim();
    crate::ops::valid_name(name)?;
    if name.starts_with('.') {
        return Err("A name starting with a dot would be hidden.".into());
    }
    let m = homes::source(&app.accounts.lock().unwrap(), &n.mount)?.clone();
    if let Some(w) = homes::reach_of_source(&m) {
        return Err(w);
    }
    let top = m.folder.canonicalize().map_err(|_| homes::source_away(&m))?;
    let dir = crate::share::inside(&top, &fileflop_shared::model::abs(&top, &n.path)).filter(|r| r.is_dir()).ok_or("That folder isn't there any more.")?;
    match std::fs::create_dir(dir.join(name)) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => return Err(format!("There is already something called \"{name}\" here.")),
        Err(_) => return Err("Fileflop can't make a folder here (it runs as user 10001 in its image): give it the right to write here.".into()),
    }
    folders(app, &n.mount, &fileflop_shared::model::rel(&top, &dir.join(name)))
}

/// What the Users page shows besides the table.
pub fn view(app: &App) -> UsersView {
    // (A copy: the folders are looked at without holding the accounts.)
    let a = app.accounts.lock().unwrap().clone();
    let t = &a.home_template;
    let default_home = DefaultHome {
        mount: t.mount.clone(),
        mount_name: a.mounts.iter().find(|m| m.id == t.mount).map(|m| m.name.clone()).unwrap_or_default(),
        pattern: t.pattern.clone(),
        locked: a.env.view().lock(HOME_TEMPLATE).unwrap_or_default(),
        example: example(&a),
    };
    let mut homes_v = Vec::new();
    let mut to_apply = Vec::new();
    // (Someone waiting for approval has no folder yet.)
    for u in a.users.iter().filter(|u| !u.waiting) {
        let h = u.home_in.clone().unwrap_or_default();
        let by_hand = h.by_hand;
        let now = homes::shown(&a, u.home_in.as_ref());
        let default_now = if by_hand {
            String::new()
        } else {
            match homes::by_default(&a, u) {
                Ok(d) => {
                    let d = d.map(|(h, _)| h);
                    let same = d.as_ref().map(|h| (&h.mount, &h.path)) == u.home_in.as_ref().filter(|h| !h.mount.is_empty()).map(|h| (&h.mount, &h.path));
                    if same {
                        String::new()
                    } else {
                        let to = homes::shown(&a, d.as_ref());
                        to_apply.push(ApplyRow { id: u.id.clone(), name: u.name.clone(), from: now.clone(), to: to.clone(), problem: String::new() });
                        to
                    }
                }
                Err(e) => {
                    if !t.mount.is_empty() {
                        to_apply.push(ApplyRow { id: u.id.clone(), name: u.name.clone(), from: now.clone(), to: String::new(), problem: e });
                    }
                    String::new()
                }
            }
        };
        homes_v.push(UserHome { id: u.id.clone(), place: now, mount: h.mount, path: h.path, by_hand, default_now, away: homes::reach(&a, u).away().unwrap_or_default() });
    }
    UsersView {
        sync_off: crate::sync::off(&a).unwrap_or_default(),
        syncing: a.syncing,
        last_sync: a.last_sync.clone(),
        sync_hours: SYNC_HOURS.load(std::sync::atomic::Ordering::Relaxed),
        sync_warning: crate::sync::warning(&a),
        default_home,
        mounts: a.mounts.iter().filter(|m| m.everyone || m.owner.is_empty() || a.user(&m.owner).is_some_and(|o| o.is_admin())).map(|m| HomeMount { id: m.id.clone(), name: m.name.clone(), why_not: homes::why_not(m).unwrap_or_default(), members_see: m.everyone || !m.groups.is_empty() }).collect(),
        homes: homes_v,
        to_apply,
    }
}

/// `FILEFLOP_LDAP_SYNC_HOURS` as the server started with it (for the page).
pub static SYNC_HOURS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// What the default gives for one real person here (the first who isn't the first admin), in words.
fn example(a: &Accounts) -> String {
    let t = &a.home_template;
    if t.mount.is_empty() {
        return String::new();
    }
    let Some(u) = a.users.iter().find(|u| u.name.contains('@')).or_else(|| a.users.last()) else { return String::new() };
    let name = a.mounts.iter().find(|m| m.id == t.mount).map(|m| m.name.as_str()).unwrap_or("?");
    match homes::fill(&t.pattern, &u.name) {
        Ok(rel) => format!("For {} that is {name} / {rel}", u.name),
        Err(e) => format!("For {}: {e}", u.name),
    }
}
