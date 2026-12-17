//! The Starred page across places (`GET /api/starred`): what is starred in every place the person sees now
//! (`roots_for`): their own files, shared sections, mounts and folders shared with them. Stars are kept per
//! place (`Meta::stars`), so each place's notes are read and each star is found again there as the person,
//! as every path of a request is (`Place::find`: links resolved, never outside, never `.fileflop`). A star
//! whose file is gone, or that leads anywhere else, is left out without a word.
//!
//! Nothing is walked: only each place's notes are read and its starred paths looked at. A place that can't
//! be reached (a mounted source that is away, a network folder that isn't connected) is never connected or
//! made for this; it is named in `away`. Each place is read on a thread of its own, and one that takes
//! longer than `LIMIT` is named in `away` too and left behind (a network folder that hangs); while a read
//! of it older than `LIMIT` still hangs, it isn't asked again. Nothing on disk is looked at while the
//! accounts are held.

use crate::accounts::{Root, RootKind, User};
use crate::api::{place, Place};
use crate::http::{json, respond, App};
use crate::model::{self, Entry};
use fileflop_shared::api::{Starred, StarredItem};
use std::collections::HashMap;
use std::path::Path;
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};
use tiny_http::Request;

/// How long the answer waits for all places together.
const LIMIT: Duration = Duration::from_secs(4);

/// The reads under way (person and place), with when each began: one older than the limit hangs.
static READING: Mutex<Option<HashMap<(String, String), Instant>>> = Mutex::new(None);

fn reading<R>(f: impl FnOnce(&mut HashMap<(String, String), Instant>) -> R) -> R {
    f(READING.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new))
}

/// Takes a read off `READING` when it ends, also when it panics; only its own mark (a later read of the
/// same place may have put its own).
struct Reading((String, String), Instant);

impl Drop for Reading {
    fn drop(&mut self) {
        reading(|r| {
            if r.get(&self.0) == Some(&self.1) {
                r.remove(&self.0);
            }
        });
    }
}

/// What reading one place gave.
pub(crate) enum Read {
    Items(Vec<StarredItem>),
    /// Can't be reached right now: named on the page.
    Away,
    /// Not this person's (any more): left out without a word.
    None,
}

/// Where a thing is, in words: the place's name and the folders on the way ("Team / Builds").
fn where_words(name: &str, p: &Place, real: &Path) -> String {
    let folder = real.parent().map(|d| model::rel(&p.folder, d)).unwrap_or_default();
    if folder.is_empty() {
        name.to_string()
    } else {
        format!("{name} / {}", folder.replace('/', " / "))
    }
}

/// Is the place away now, as far as can be told by looking only (nothing is connected or made)? What is
/// needed is copied from the accounts first, and looked at after they are let go of.
fn away_now(app: &App, user: &User, root: &Root) -> bool {
    match root.kind {
        RootKind::Home => {
            let reach = crate::homes::reach(&app.accounts.lock().unwrap(), user);
            reach.away().is_some()
        }
        RootKind::Mount => {
            let nfs = app.accounts.lock().unwrap().mounts.iter().find(|m| m.id == root.id && m.kind == crate::accounts::MountKind::Nfs).map(|m| m.folder.clone());
            nfs.is_some_and(|folder| !crate::nfs::is_connected(&folder))
        }
        _ => false,
    }
}

/// The starred things of one place, as this person sees it.
pub(crate) fn of_place(app: &App, user: &User, root: &Root) -> Read {
    if away_now(app, user, root) {
        return Read::Away;
    }
    let p = match place(app, user, &root.id) {
        Ok(p) => p,
        Err(a) if matches!(a.status_code().0, 403 | 404) => return Read::None,
        Err(_) => return Read::Away,
    };
    let name = crate::log::shown_place(&p.root);
    let mut items = Vec::new();
    // (Through a share: only the owner's stars inside the shared folder, named from it.)
    let meta = p.meta();
    for key in &meta.stars {
        if key.is_empty() {
            continue;
        }
        let Ok(real) = p.find(key) else { continue };
        // A key that doesn't come back as itself ("..", a link that leads elsewhere, the place's top) is left out.
        if real == p.folder || model::rel(&p.folder, &real) != *key {
            continue;
        }
        let Some(mut entry) = Entry::from_path(&real) else { continue };
        entry.path = p.virt(&real);
        let path = entry.path.to_string_lossy().to_string();
        items.push(StarredItem { root: p.root.id.clone(), path, place: where_words(&name, &p, &real), rating: meta.rating(key), entry });
    }
    Read::Items(items)
}

/// Everything starred in the person's places, one place after the other (no time limit: for tests).
#[cfg(test)]
pub(crate) fn gather(app: &App, user: &User) -> Starred {
    let roots = app.accounts.lock().unwrap().roots_for(user);
    let mut out = Starred::default();
    for r in &roots {
        match of_place(app, user, r) {
            Read::Items(v) => out.items.extend(v),
            Read::Away => out.away.push(crate::log::shown_place(r)),
            Read::None => {}
        }
    }
    out
}

/// The same, each place on a thread of its own, within `limit`.
pub(crate) fn gather_within(app: &Arc<App>, user: &User, limit: Duration) -> Starred {
    let roots = app.accounts.lock().unwrap().roots_for(user);
    let (tx, rx) = mpsc::channel();
    let mut out = Starred::default();
    for (i, r) in roots.iter().enumerate() {
        let key = (user.id.clone(), r.id.clone());
        let now = Instant::now();
        // (A read of this place that began longer ago than the limit and hasn't ended hangs: the place is
        // away, and no other thread is left behind on it. One that began lately is simply read again.)
        let hangs = reading(|m| match m.get(&key) {
            Some(began) if now.duration_since(*began) > limit => true,
            _ => {
                m.insert(key.clone(), now);
                false
            }
        });
        if hangs {
            continue;
        }
        let mark = Reading(key, now);
        let (app, user, root, tx) = (app.clone(), user.clone(), r.clone(), tx.clone());
        // (When the thread can't be started, the mark goes with the closure, which is dropped.)
        let _ = std::thread::Builder::new().name("fileflop-starred".into()).spawn(move || {
            let read = of_place(&app, &user, &root);
            drop(mark);
            let _ = tx.send((i, read));
        });
    }
    drop(tx);
    let end = Instant::now() + limit;
    let mut got: Vec<Option<Read>> = roots.iter().map(|_| None).collect();
    while let Some(left) = end.checked_duration_since(Instant::now()) {
        match rx.recv_timeout(left) {
            Ok((i, read)) => got[i] = Some(read),
            Err(_) => break,
        }
    }
    // In the order of the places; one still being read (or still hanging from before) is away.
    for (r, read) in roots.iter().zip(got) {
        match read {
            Some(Read::Items(v)) => out.items.extend(v),
            Some(Read::None) => {}
            Some(Read::Away) | None => out.away.push(crate::log::shown_place(r)),
        }
    }
    out
}

/// `GET /api/starred`
pub fn answer(req: Request, app: &Arc<App>, user: &User) {
    let s = gather_within(app, user, LIMIT);
    respond(req, json(&s));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::{Accounts, Role, Section};
    use fileflop_shared::api::{Op, OpRequest};
    use std::path::PathBuf;

    struct Scratch(PathBuf);
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn app_with(a: Accounts) -> App {
        App {
            accounts: crate::http::Lock::new(a),
            settings: crate::http::Lock::new(Default::default()),
            sessions: crate::http::Lock::new(Default::default()),
            pending: crate::http::Lock::new(Default::default()),
            found: Default::default(),
            hub: Default::default(),
            pads: Default::default(),
            web_dir: PathBuf::new(),
            public_url: "http://localhost:8080".into(),
            mail: Default::default(),
            search: Default::default(),
            convert: Default::default(),
            keys: Default::default(),
        }
    }

    fn star(base: &Path, keys: &[&str]) {
        crate::with_meta(base, |m| {
            for k in keys {
                m.stars.insert(k.to_string());
            }
        })
        .unwrap();
    }

    /// What is starred for this person: (place id, path, where in words).
    fn seen(app: &App, u: &User) -> Vec<(String, String, String)> {
        let mut v: Vec<_> = gather(app, u).items.into_iter().map(|i| (i.root, i.path, i.place)).collect();
        v.sort();
        v
    }

    struct World {
        _keep: Scratch,
        d: PathBuf,
        app: App,
        alice: User,
        riley: User,
        home: String,
        riley_home: String,
        share: String,
    }

    fn world(tag: &str) -> World {
        let d = std::env::temp_dir().join(format!("fileflop-test-{}-starred-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let keep = Scratch(d.clone());
        let homes = d.join("homes");
        let mut a = Accounts::default();
        let alice = a.add_user("alice", "Alice", None, Role::Admin, None, &homes).unwrap();
        let riley = a.add_user("riley", "Riley", None, Role::Member, None, &homes).unwrap();
        for f in ["Projects/Inside", "Private"] {
            std::fs::create_dir_all(alice.home.join(f)).unwrap();
        }
        for (f, text) in [("Projects/plan.txt", "PLAN"), ("Private/secret.txt", "SECRET")] {
            std::fs::write(alice.home.join(f), text).unwrap();
        }
        std::fs::create_dir_all(riley.home.join("Mine")).unwrap();
        std::fs::write(riley.home.join("Mine/r.txt"), "R").unwrap();
        for f in ["team/Builds", "board"] {
            std::fs::create_dir_all(d.join(f)).unwrap();
        }
        std::fs::write(d.join("team/Builds/app-1.0.zip"), "ZIP").unwrap();
        std::fs::write(d.join("board/minutes.txt"), "MINUTES").unwrap();
        // "Team" for everyone; "Board" only for admins (no groups).
        a.sections.push(Section { id: "s1".into(), name: "Team".into(), folder: d.join("team"), encrypt: false, sealed: false, writable: true, everyone: true, groups: Vec::new(), quota_mb: 0 });
        a.sections.push(Section { id: "s2".into(), name: "Board".into(), folder: d.join("board"), encrypt: false, sealed: false, writable: true, everyone: false, groups: Vec::new(), quota_mb: 0 });
        let share = a.give(&alice.id, "Projects", &riley.id, true).unwrap().id;
        let (home, riley_home) = (format!("home-{}", alice.id), format!("home-{}", riley.id));
        World { _keep: keep, d, app: app_with(a), alice, riley, home, riley_home, share }
    }

    fn sorted(mut v: Vec<(String, String, String)>) -> Vec<(String, String, String)> {
        v.sort();
        v
    }

    fn t(root: &str, path: &str, place: &str) -> (String, String, String) {
        (root.to_string(), path.to_string(), place.to_string())
    }

    #[test]
    fn stars_of_every_place_the_person_sees() {
        let w = world("every");
        let (app, alice, riley) = (&w.app, &w.alice, &w.riley);
        star(&alice.home, &["Projects/Inside", "Private/secret.txt"]);
        star(&w.d.join("team"), &["Builds", "Builds/app-1.0.zip"]);
        star(&w.d.join("board"), &["minutes.txt"]);
        star(&riley.home, &["Mine/r.txt"]);
        // Alice (an admin): her home, both sections. Each with its place in words.
        assert_eq!(
            seen(app, alice),
            [
                t(&w.home, "/Private/secret.txt", "My files / Private"),
                t(&w.home, "/Projects/Inside", "My files / Projects"),
                t("s1", "/Builds", "Team"),
                t("s1", "/Builds/app-1.0.zip", "Team / Builds"),
                t("s2", "/minutes.txt", "Board"),
            ]
        );
        let i = gather(app, alice).items.into_iter().find(|i| i.path == "/Builds/app-1.0.zip").unwrap();
        assert!(i.entry.name == "app-1.0.zip" && i.entry.size == 3 && !i.entry.is_dir && i.entry.path == PathBuf::from("/Builds/app-1.0.zip"));
        // Riley (a member): their own home, Team (not Board), and through the share only what is inside it,
        // named from it. Nothing else of alice's home.
        assert_eq!(seen(app, riley), sorted(vec![t(&w.riley_home, "/Mine/r.txt", "My files / Mine"), t("s1", "/Builds", "Team"), t("s1", "/Builds/app-1.0.zip", "Team / Builds"), t(&w.share, "/Inside", "Projects (Alice's)")]));
        assert!(gather(app, riley).away.is_empty());
    }

    #[test]
    fn what_is_gone_or_not_seen_any_more_is_left_out() {
        let w = world("gone");
        let (app, alice, riley) = (&w.app, &w.alice, &w.riley);
        star(&alice.home, &["Projects/plan.txt"]);
        star(&w.d.join("team"), &["Builds/app-1.0.zip", "Builds/old.zip"]);
        // A star whose file is gone (another program removed it, or it never was): left out.
        assert_eq!(seen(app, riley), sorted(vec![t("s1", "/Builds/app-1.0.zip", "Team / Builds"), t(&w.share, "/plan.txt", "Projects (Alice's)")]));
        std::fs::remove_file(w.d.join("team/Builds/app-1.0.zip")).unwrap();
        // The share ends; Team is given to a group riley isn't in.
        {
            let mut a = app.accounts.lock().unwrap();
            a.end_share(&alice.id, &w.share).unwrap();
            a.sections[0].everyone = false;
        }
        let s = gather(app, riley);
        assert!(s.items.is_empty() && s.away.is_empty(), "nothing, and no word of it: {:?}", s.items.iter().map(|i| &i.path).collect::<Vec<_>>());
        // (The stars stay with their places, for those who still see them.)
        assert_eq!(seen(app, alice), [t(&w.home, "/Projects/plan.txt", "My files / Projects")]);
    }

    #[test]
    fn made_up_stars_lead_nowhere() {
        let w = world("crafted");
        let (app, alice, riley) = (&w.app, &w.alice, &w.riley);
        // Someone who may write in Team puts stars there by hand (`Op::Notes` keeps what it is sent).
        let far = alice.home.join("Private/secret.txt").to_string_lossy().to_string();
        let team = w.d.join("team");
        std::os::unix::fs::symlink(alice.home.join("Private"), team.join("way-out")).unwrap();
        std::fs::create_dir_all(team.join(".fileflop")).unwrap();
        std::fs::write(team.join(".fileflop/x.txt"), "X").unwrap();
        star(&team, &["../homes", "../homes/alice/Private/secret.txt", &far, "/Builds", "", ".", "Builds/../Builds", ".fileflop/x.txt", ".fileflop", "way-out", "way-out/secret.txt", "Builds/"]);
        assert!(seen(app, riley).is_empty(), "{:?}", seen(app, riley));
        // Riley's own home, by hand too: nothing of alice's.
        star(&riley.home, &["../alice/Private/secret.txt", "Mine/../../alice/Private", "Mine/r.txt"]);
        assert_eq!(seen(app, riley), [t(&w.riley_home, "/Mine/r.txt", "My files / Mine")]);
    }

    #[test]
    fn a_place_that_is_away_is_named_and_the_rest_comes() {
        let w = world("away");
        let (app, alice) = (&w.app, &w.alice);
        star(&alice.home, &["Projects/plan.txt"]);
        star(&w.d.join("team"), &["Builds"]);
        // Board's folder isn't there right now (a disk that is away).
        std::fs::rename(w.d.join("board"), w.d.join("board-away")).unwrap();
        let s = gather(app, alice);
        assert_eq!(s.away, ["Board"]);
        assert_eq!(s.items.len(), 2);
        // The same with a time limit, each place on a thread.
        let arc = Arc::new(app_with(app.accounts.lock().unwrap().clone()));
        let s = gather_within(&arc, alice, Duration::from_secs(10));
        assert_eq!((s.away, s.items.len()), (vec!["Board".to_string()], 2));
    }

    #[test]
    fn two_answers_at_once_both_have_everything_and_a_hanging_read_is_away() {
        let w = world("together");
        let alice = w.alice.clone();
        star(&alice.home, &["Projects/plan.txt"]);
        star(&w.d.join("team"), &["Builds"]);
        let arc = Arc::new(app_with(w.app.accounts.lock().unwrap().clone()));
        // (Two tabs asking at the same moment.)
        let asks: Vec<_> = (0..4)
            .map(|_| {
                let (arc, alice) = (arc.clone(), alice.clone());
                std::thread::spawn(move || gather_within(&arc, &alice, Duration::from_secs(10)))
            })
            .collect();
        for a in asks {
            let s = a.join().unwrap();
            assert_eq!((s.items.len(), s.away.len()), (2, 0), "{:?}", s.away);
        }
        assert!(reading(|m| !m.keys().any(|(u, _)| *u == alice.id)), "every read is taken off when it ends");
        // A read of Team that began long ago and never ended: Team is away, and nobody else waits on it.
        let key = (alice.id.clone(), "s1".to_string());
        let long_ago = Instant::now() - Duration::from_secs(60);
        reading(|m| m.insert(key.clone(), long_ago));
        let s = gather_within(&arc, &alice, Duration::from_secs(5));
        assert_eq!((s.items.len(), s.away), (1, vec!["Team".to_string()]));
        assert_eq!(reading(|m| m.get(&key).copied()), Some(long_ago), "still the hanging one's");
        reading(|m| m.remove(&key));
        assert_eq!(gather_within(&arc, &alice, Duration::from_secs(10)).items.len(), 2);
    }

    #[test]
    fn taking_a_star_off_elsewhere_keeps_the_other_notes() {
        let w = world("unstar");
        let (app, alice, riley) = (&w.app, &w.alice, &w.riley);
        let team = w.d.join("team");
        crate::with_meta(&team, |m| {
            m.stars.insert("Builds".into());
            m.stars.insert("Builds/app-1.0.zip".into());
            m.tags.insert("Builds/app-1.0.zip".into(), vec!["release".into()]);
            m.notes.insert("Builds".into(), "kept".into());
        })
        .unwrap();
        let op = |u: &User, root: &str, paths: &[&str]| crate::api::do_op(app, u, OpRequest { root: root.into(), op: Op::Unstar { paths: paths.iter().map(PathBuf::from).collect() } }, &mut Default::default()).map(|_| ()).map_err(|a| a.status_code().0);
        op(riley, "s1", &["/Builds/app-1.0.zip"]).unwrap();
        let m = crate::store::Meta::load(&team);
        assert_eq!(m.stars.iter().collect::<Vec<_>>(), ["Builds"]);
        assert_eq!((m.tags.len(), m.notes.len()), (1, 1), "tags and notes stay");
        // Through a share: the owner's key. Not in someone else's place, not outside, not the top.
        star(&alice.home, &["Projects/plan.txt", "Private/secret.txt"]);
        op(riley, &w.share, &["/plan.txt"]).unwrap();
        assert_eq!(crate::store::Meta::load(&alice.home).stars.iter().collect::<Vec<_>>(), ["Private/secret.txt"]);
        assert_eq!(op(riley, &w.home, &["/Private/secret.txt"]).unwrap_err(), 404);
        assert_eq!(op(riley, "s2", &["/minutes.txt"]).unwrap_err(), 404);
        assert!(op(riley, &w.share, &["/../Private/secret.txt"]).is_err());
        assert_eq!(crate::store::Meta::load(&alice.home).stars.len(), 1);
        // A place the person may only look at: refused.
        app.accounts.lock().unwrap().sections[0].writable = false;
        assert_eq!(op(riley, "s1", &["/Builds"]).unwrap_err(), 403);
    }
}
