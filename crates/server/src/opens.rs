//! Who has a file open now: the page and the editors say which file they hold (`POST /api/open`, again every
//! 20 seconds), and the people who may see that file see who else does (`GET /api/opens`).
//!
//! Kept in memory only. A page that closes a file says so; one that went away without a word (a closed
//! laptop, a lost connection) is forgotten after `KEEP`. It locks nothing. Sharing links and keys for other
//! programs neither count nor see any of this.

use crate::accounts::{Accounts, User};
use crate::http::{self, Answer, App};
use fileflop_shared::api::{OpenSaid, Opener, Openers};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// A page that hasn't repeated itself this long is gone. (It says it every 20 seconds, but a browser lets a
/// tab in the background speak only once a minute.)
const KEEP: Duration = Duration::from_secs(100);
/// Files one person may have open, and all together; past that the oldest is forgotten.
const MOST_PER_PERSON: usize = 60;
const MOST: usize = 5000;

struct Open {
    user: String,
    session: String,
    /// The page's own name for itself (live.rs); one page holds one file.
    page: String,
    /// The real file.
    path: PathBuf,
    editing: bool,
    said: Instant,
}

#[derive(Default)]
pub struct Opens(Mutex<Vec<Open>>);

impl Opens {
    /// What a page holds now (None: nothing). Gives the files whose openers changed by it.
    fn set(&self, user: &str, session: &str, page: &str, file: Option<(PathBuf, bool)>, now: Instant) -> Vec<PathBuf> {
        let mut all = self.0.lock().unwrap();
        let before = all.iter().position(|o| o.user == user && o.page == page).map(|i| all.remove(i));
        let mut changed = Vec::new();
        match (&before, &file) {
            (Some(b), Some((path, editing))) if b.path == *path && b.editing == *editing => {}
            _ => changed.extend(before.into_iter().map(|b| b.path).chain(file.iter().map(|(p, _)| p.clone()))),
        }
        if let Some((path, editing)) = file {
            while all.iter().filter(|o| o.user == user).count() >= MOST_PER_PERSON || all.len() >= MOST {
                let oldest = if all.len() >= MOST { Some(0) } else { all.iter().position(|o| o.user == user) };
                changed.push(all.remove(oldest.unwrap_or(0)).path);
            }
            // (The last said is at the end, so the first is the oldest.)
            all.push(Open { user: user.into(), session: session.into(), page: page.into(), path, editing, said: now });
        }
        changed
    }

    /// Forgets what `keep` says no to; gives the files that were open.
    fn retain(&self, keep: impl Fn(&Open) -> bool) -> Vec<PathBuf> {
        let mut gone = Vec::new();
        self.0.lock().unwrap().retain(|o| keep(o) || {
            gone.push(o.path.clone());
            false
        });
        gone
    }

    pub fn end_session(&self, session: &str) -> Vec<PathBuf> {
        self.retain(|o| o.session != session)
    }
    pub fn end_others(&self, user: &str, keep: Option<&str>) -> Vec<PathBuf> {
        self.retain(|o| o.user != user || Some(o.session.as_str()) == keep)
    }
    pub fn keep_people(&self, accounts: &Accounts) -> Vec<PathBuf> {
        self.retain(|o| accounts.user(&o.user).map(|u| u.works()).unwrap_or(false))
    }
    pub fn expire(&self, now: Instant) -> Vec<PathBuf> {
        self.retain(|o| now.saturating_duration_since(o.said) < KEEP)
    }

    /// The pages (person and name) that hold one of these files.
    pub fn pages_with(&self, files: &[PathBuf]) -> Vec<(String, String)> {
        self.0.lock().unwrap().iter().filter(|o| files.contains(&o.path)).map(|o| (o.user.clone(), o.page.clone())).collect()
    }

    /// Whether anyone at all has the real file `at` open in an editor that may write it.
    pub fn editing(&self, at: &Path) -> bool {
        self.0.lock().unwrap().iter().any(|o| o.editing && o.path == at)
    }

    /// Who besides `me` has the real file `at` open, or (a folder) each file right in it, by the file's name.
    /// A person is there once, as editing when any of their pages edits.
    fn others(&self, accounts: &Accounts, me: &str, at: &Path, folder: bool) -> Openers {
        let mut out = Openers::new();
        for o in self.0.lock().unwrap().iter().filter(|o| o.user != me && if folder { o.path.parent() == Some(at) } else { o.path == at }) {
            let Some(u) = accounts.user(&o.user).filter(|u| u.works()) else { continue };
            let list = out.entry(crate::model::shown_name(&o.path)).or_default();
            match list.iter_mut().find(|p| p.id == o.user) {
                Some(p) => p.editing |= o.editing,
                None => list.push(Opener { id: o.user.clone(), name: u.shown_name().to_string(), editing: o.editing }),
            }
        }
        for list in out.values_mut() {
            // Those who edit first, then by name.
            list.sort_by(|a, b| b.editing.cmp(&a.editing).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
        }
        out
    }
}

/// `POST /api/open`: which file this page holds now (no path: none). Answers who else has it open.
pub fn said(app: &App, user: &User, session: &str, page: &str, s: OpenSaid) -> Result<Openers, Answer> {
    if page.is_empty() {
        return Err(http::problem(400, "Which page is that?"));
    }
    // (Through a collection someone shared: nobody is told, and nobody else's name is said; see `seen`.)
    let found = if s.path.is_empty() { Ok(None) } else { crate::api::place_and_path(app, user, &s.root, &s.path).map(|(p, real)| (!p.lent()).then_some((p.root.writable, real))) };
    // (Gone, or no longer theirs to see: then this page holds nothing.)
    let file = found.as_ref().ok().and_then(|f| f.clone()).filter(|(_, real)| real.is_file()).map(|(writable, real)| (real, s.editing && writable));
    let changed = app.hub.opens.set(&user.id, session, page, file.clone(), Instant::now());
    app.hub.opened(&changed, page);
    found?;
    let accounts = app.accounts.lock().unwrap();
    Ok(file.map(|(real, _)| app.hub.opens.others(&accounts, &user.id, &real, false)).unwrap_or_default())
}

/// `GET /api/opens?root=&path=`: who else has this file open, or the files right in this folder.
pub fn seen(app: &App, user: &User, root: &str, path: &str) -> Result<Openers, Answer> {
    let (p, real) = crate::api::place_and_path(app, user, root, path)?;
    // Through a collection someone shared with the person: who else has it open is more than the file tells.
    if p.lent() {
        return Ok(Default::default());
    }
    let accounts = app.accounts.lock().unwrap();
    Ok(app.hub.opens.others(&accounts, &user.id, &real, real.is_dir()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::{Role, Section};

    #[test]
    fn who_has_it_open_is_seen_only_by_who_may_see_the_file() {
        let d = std::env::temp_dir().join(format!("fileflop-test-{}-opens", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let homes = d.join("homes");
        let mut a = Accounts::default();
        let alice = a.add_user("alice", "Alice", None, Role::Admin, None, &homes).unwrap();
        let riley = a.add_user("riley", "Riley", None, Role::Member, None, &homes).unwrap();
        let sam = a.add_user("sam", "", None, Role::Member, None, &homes).unwrap();
        std::fs::create_dir_all(alice.home.join("Projects")).unwrap();
        std::fs::create_dir_all(d.join("team")).unwrap();
        std::fs::write(alice.home.join("Projects/plan.txt"), "x").unwrap();
        std::fs::write(alice.home.join("own.txt"), "x").unwrap();
        std::fs::write(d.join("team/all.txt"), "x").unwrap();
        a.sections.push(Section { id: "s1".into(), name: "Team".into(), folder: d.join("team"), encrypt: false, sealed: false, writable: false, everyone: true, groups: Vec::new(), quota_mb: 0 });
        a.give(&alice.id, "Projects", &riley.id, true).unwrap();
        let home = format!("home-{}", alice.id);
        let share = a.roots_for(&riley).into_iter().find(|r| r.kind == crate::accounts::RootKind::Shared).unwrap().id;
        let app = crate::comments::tests::app_with(a);
        let says = |u: &User, page: &str, root: &str, path: &str, editing: bool| said(&app, u, &format!("session-{page}"), page, OpenSaid { root: root.into(), path: path.into(), editing }).map_err(|a| a.status_code().0);
        let sees = |u: &User, root: &str, path: &str| seen(&app, u, root, path).map_err(|a| a.status_code().0);
        let names = |o: Openers, file: &str| o.get(file).map(|l| l.iter().map(|p| (p.name.clone(), p.editing)).collect::<Vec<_>>()).unwrap_or_default();

        // Riley's page shows the shared folder, Sam's shows the section.
        let (_, riley_hears) = app.hub.open(&riley.id, "session-r", "r");
        let (_, sam_hears) = app.hub.open(&sam.id, "session-s", "s");
        app.hub.showing(&riley.id, "r", &alice.home.join("Projects").canonicalize().unwrap());
        app.hub.showing(&sam.id, "s", &d.join("team").canonicalize().unwrap());

        // Alice edits a shared file: Riley is told and sees it under her own name for it; Sam does neither.
        assert!(says(&alice, "a", &home, "/Projects/plan.txt", true).unwrap().is_empty(), "nobody else yet");
        assert_eq!(riley_hears.try_iter().count(), 1);
        assert_eq!(sam_hears.try_iter().count(), 0);
        assert_eq!(names(sees(&riley, &share, "/").unwrap(), "plan.txt"), [("Alice".to_string(), true)]);
        assert_eq!(names(sees(&riley, &share, "/plan.txt").unwrap(), "plan.txt"), [("Alice".to_string(), true)]);
        assert_eq!(sees(&sam, &share, "/").unwrap_err(), 404);
        assert_eq!(sees(&sam, &home, "/Projects/plan.txt").unwrap_err(), 404);
        assert_eq!(says(&sam, "s", &share, "/plan.txt", false).unwrap_err(), 404);
        assert!(sees(&alice, &home, "/Projects").unwrap().is_empty(), "one's own pages aren't others");
        // Said again: no news.
        says(&alice, "a", &home, "/Projects/plan.txt", true).unwrap();
        assert_eq!(riley_hears.try_iter().count(), 0);

        // Riley opens it too, and hears at once who is in it; looking in one tab and editing in another is editing.
        assert_eq!(names(says(&riley, "r", &share, "/plan.txt", false).unwrap(), "plan.txt"), [("Alice".to_string(), true)]);
        assert_eq!(names(sees(&alice, &home, "/Projects").unwrap(), "plan.txt"), [("Riley".to_string(), false)]);
        says(&riley, "r2", &share, "/plan.txt", true).unwrap();
        assert_eq!(names(sees(&alice, &home, "/Projects").unwrap(), "plan.txt"), [("Riley".to_string(), true)]);

        // Something that isn't shared stays unknown: no news, no name.
        riley_hears.try_iter().count();
        says(&alice, "a2", &home, "/own.txt", true).unwrap();
        assert_eq!(riley_hears.try_iter().count(), 0);
        assert!(sees(&riley, &share, "/").unwrap().get("own.txt").is_none());

        // Where one may only look, nobody is "editing".
        says(&riley, "r3", "s1", "/all.txt", true).unwrap();
        assert_eq!(sam_hears.try_iter().count(), 1);
        assert_eq!(names(sees(&sam, "s1", "/").unwrap(), "all.txt"), [("Riley".to_string(), false)]);

        // Closed, signed out, or not heard of for a while: gone, and the others are told.
        says(&alice, "a", "", "", false).unwrap();
        assert!(sees(&riley, &share, "/").unwrap().is_empty());
        app.hub.end_session("session-r2");
        assert_eq!(names(sees(&alice, &home, "/Projects").unwrap(), "plan.txt"), [("Riley".to_string(), false)]);
        sam_hears.try_iter().count();
        app.hub.forget_silent(Instant::now() + KEEP);
        assert!(sees(&alice, &home, "/Projects").unwrap().is_empty() && sees(&sam, "s1", "/").unwrap().is_empty());
        assert_eq!(sam_hears.try_iter().count(), 1);

        // The share ends: what Riley still holds is dropped the next time their page says it.
        says(&riley, "r", &share, "/plan.txt", true).unwrap();
        app.accounts.lock().unwrap().end_share(&alice.id, &share).unwrap();
        assert_eq!(says(&riley, "r", &share, "/plan.txt", true).unwrap_err(), 404);
        assert!(sees(&alice, &home, "/Projects").unwrap().is_empty());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn one_person_cant_fill_it() {
        let o = Opens::default();
        for i in 0..200 {
            o.set("u1", "s", &format!("p{i}"), Some((PathBuf::from(format!("/f{i}")), false)), Instant::now());
        }
        assert_eq!(o.0.lock().unwrap().len(), MOST_PER_PERSON);
    }
}
