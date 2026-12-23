//! News for open pages: each page holds one connection open (`GET /api/events`), and the server says on it
//! what changed, so every browser shows a change by itself. Only the names of places and folders are
//! sent, never what is in a file, and only to people who may see that place.
//!
//! The connection is an event stream (lines of text, each `data: <json>`), written by a thread of its
//! own so the threads that answer requests stay free. The browser connects again by itself.

use crate::accounts::Accounts;
use crate::http::App;
use fileflop_shared::api::News;
use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{sync_channel, Receiver, RecvTimeoutError, SyncSender, TrySendError};
use std::sync::Mutex;
use std::time::Duration;

/// Open pages one person may have, and all together. One more closes that person's oldest.
const MOST_PER_PERSON: usize = 12;
const MOST: usize = 600;
/// News waiting for one page. A page that doesn't take its news is let go; it connects again and reloads.
const WAITING: usize = 256;
/// A line is sent this often when there is no news, so a page that went away is noticed here, and a connection
/// that died on the way (a tunnel, a computer that slept) is noticed there.
const KEEP_ALIVE: Duration = Duration::from_secs(fileflop_shared::api::NEWS_EVERY);
/// Folders that are open in a page are looked at this often for changes made outside Fileflop.
const LOOK_EVERY: Duration = Duration::from_secs(4);
/// A folder with more in it than this is only watched by its own date, not by each file's.
const MOST_WATCHED_ENTRIES: usize = 5000;

struct Listener {
    /// Made by the server: which connection this is.
    number: u64,
    /// The page's own name for itself (random, made by the page): its own changes aren't sent back to it.
    page: String,
    user: String,
    session: String,
    tx: SyncSender<String>,
    /// The real folder the page is showing, and how it looked when last seen (None: not looked at yet).
    watching: Option<(PathBuf, Option<u64>)>,
}

#[derive(Default)]
pub struct Hub {
    pub listings: crate::listing::Cache,
    listeners: Mutex<Vec<Listener>>,
    next: Mutex<u64>,
    /// Folders shown by pages whose connection isn't there yet: a page asks for its folder first, and connects
    /// a moment later. (Person, page, folder; the newest last.)
    early: Mutex<Vec<(String, String, PathBuf)>>,
    /// Who has which file open (opens.rs).
    pub opens: crate::opens::Opens,
    /// The index for searching inside files hears of every changed folder too (see search.rs).
    pub search: std::sync::OnceLock<std::sync::Arc<crate::search::Jobs>>,
}

/// A page's name for itself as it may be used: letters, digits and dashes, not long.
pub fn page_name(text: &str) -> String {
    if text.len() <= 40 && text.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        text.to_string()
    } else {
        String::new()
    }
}

impl Hub {
    /// A new open page of this person. Gives its number and where its news arrives.
    pub fn open(&self, user: &str, session: &str, page: &str) -> (u64, Receiver<String>) {
        let number = {
            let mut n = self.next.lock().unwrap();
            *n += 1;
            *n
        };
        let (tx, rx) = sync_channel(WAITING);
        let mut all = self.listeners.lock().unwrap();
        // The same page connecting again takes the place of its old connection.
        let mut watching = None;
        if !page.is_empty() {
            // It goes on showing what it showed.
            watching = all.iter_mut().find(|l| l.page == page && l.user == user).and_then(|l| l.watching.take());
            all.retain(|l| !(l.page == page && l.user == user));
            let mut early = self.early.lock().unwrap();
            if let Some(i) = early.iter().position(|(u, p, _)| u == user && p == page) {
                watching = Some((early.remove(i).2, None));
            }
        }
        while all.iter().filter(|l| l.user == user).count() >= MOST_PER_PERSON || all.len() >= MOST {
            let oldest = all.iter().position(|l| l.user == user).unwrap_or(0);
            all.remove(oldest);
        }
        all.push(Listener { number, page: page.to_string(), user: user.to_string(), session: session.to_string(), tx, watching });
        (number, rx)
    }

    fn close(&self, number: u64) {
        self.listeners.lock().unwrap().retain(|l| l.number != number);
    }

    /// How many pages are listening (for tests).
    #[cfg(test)]
    pub fn count(&self) -> usize {
        self.listeners.lock().unwrap().len()
    }

    /// Signing out ends that browser's connections at once.
    pub fn end_session(&self, session: &str) {
        self.listeners.lock().unwrap().retain(|l| l.session != session);
        self.opened(&self.opens.end_session(session), "");
    }

    /// A new password ends a person's other sign-ins, and what they hear.
    pub fn end_others(&self, user: &str, keep: Option<&str>) {
        self.listeners.lock().unwrap().retain(|l| l.user != user || Some(l.session.as_str()) == keep);
        self.opened(&self.opens.end_others(user, keep), "");
    }

    /// People who were removed or switched off stop hearing anything at once.
    pub fn keep_people(&self, accounts: &Accounts) {
        self.listeners.lock().unwrap().retain(|l| accounts.user(&l.user).map(|u| u.works()).unwrap_or(false));
        self.opened(&self.opens.keep_people(accounts), "");
    }

    /// Sends to the pages `to` picks; a page that can't take it is let go.
    fn send(&self, mut to: impl FnMut(&Listener) -> Option<News>) {
        let mut all = self.listeners.lock().unwrap();
        all.retain(|l| match to(l) {
            None => true,
            Some(news) => match l.tx.try_send(serde_json::to_string(&news).unwrap_or_default()) {
                Ok(()) => true,
                Err(TrySendError::Full(_)) | Err(TrySendError::Disconnected(_)) => false,
            },
        });
    }

    /// Something changed in these real folders (all inside one place). Every open page whose person may
    /// see a place that holds them is told, in that person's own names for it; not the page that did it.
    pub fn changed(&self, accounts: &Accounts, folders: &[PathBuf], everything_in: Option<&Path>, from: &str) {
        self.listings.invalidate(folders, everything_in);
        if let Some(jobs) = self.search.get() {
            match everything_in {
                Some(top) => jobs.folders([&top.to_path_buf()]),
                None => jobs.folders(folders),
            }
        }
        let mut places: HashMap<String, Vec<(String, PathBuf)>> = HashMap::new();
        {
            let all = self.listeners.lock().unwrap();
            for l in all.iter() {
                if !places.contains_key(&l.user) {
                    let roots = accounts.user(&l.user).filter(|u| u.works()).map(|u| accounts.roots_for(u)).unwrap_or_default();
                    places.insert(l.user.clone(), roots.into_iter().filter_map(|r| Some((r.id, r.folder.canonicalize().ok()?))).collect());
                }
            }
        }
        self.send(|l| {
            if !from.is_empty() && l.page == from {
                return None;
            }
            let roots = places.get(&l.user)?;
            if let Some(top) = everything_in {
                let (id, _) = roots.iter().find(|(_, f)| f == top || top.starts_with(f) || f.starts_with(top))?;
                return Some(News::Changed { root: id.clone(), dirs: Vec::new(), all: true });
            }
            // The place that holds the folders most closely.
            let (id, base) = roots.iter().filter(|(_, f)| folders.iter().any(|d| d.starts_with(f))).max_by_key(|(_, f)| f.components().count())?;
            let dirs = folders.iter().filter_map(|d| d.strip_prefix(base).ok()).map(|rel| format!("/{}", rel.to_string_lossy())).collect();
            Some(News::Changed { root: id.clone(), dirs, all: false })
        });
        // What Fileflop changed itself isn't reported a second time by the watching below.
        let mut all = self.listeners.lock().unwrap();
        for l in all.iter_mut() {
            if let Some((dir, seen)) = &mut l.watching {
                if everything_in.map(|top| dir.starts_with(top)).unwrap_or(false) || folders.iter().any(|f| f == dir) {
                    *seen = None;
                }
            }
        }
    }

    /// The places people have changed (a section or mount added or removed, a person changed).
    pub fn places_changed(&self, from: &str) {
        self.listings.invalidate(&[], Some(Path::new("")));
        self.send(|l| if !from.is_empty() && l.page == from { None } else { Some(News::Places) });
    }

    /// Something for every open page of one person (their pads), the page that caused it too unless
    /// `from` names it.
    pub fn tell_person(&self, user: &str, from: &str, news: &News) {
        self.send(|l| (l.user == user && (from.is_empty() || l.page != from)).then(|| news.clone()));
    }

    /// Someone opened or closed these real files: the pages that show their folder, and those that have one
    /// of them open, are told to ask again (what they may see is checked then).
    pub fn opened(&self, files: &[PathBuf], from: &str) {
        if files.is_empty() {
            return;
        }
        let holding = self.opens.pages_with(files);
        self.send(|l| {
            let shows = l.watching.as_ref().is_some_and(|(dir, _)| files.iter().any(|f| f.parent() == Some(dir)));
            let holds = holding.iter().any(|(user, page)| *user == l.user && *page == l.page);
            ((shows || holds) && (from.is_empty() || l.page != from)).then_some(News::Opens)
        });
    }

    /// Pages that went away without a word no longer have anything open.
    pub fn forget_silent(&self, now: std::time::Instant) {
        self.opened(&self.opens.expire(now), "");
    }

    /// The page says which real folder it is showing now (the server has checked that it may).
    pub fn showing(&self, user: &str, page: &str, folder: &Path) {
        if page.is_empty() {
            return;
        }
        let mut all = self.listeners.lock().unwrap();
        if !all.iter().any(|l| l.page == page && l.user == user) {
            let mut early = self.early.lock().unwrap();
            early.retain(|(u, p, _)| !(u == user && p == page));
            if early.len() >= MOST {
                early.remove(0);
            }
            early.push((user.to_string(), page.to_string(), folder.to_path_buf()));
        }
        for l in all.iter_mut().filter(|l| l.page == page && l.user == user) {
            if l.watching.as_ref().map(|(f, _)| f.as_path()) != Some(folder) {
                l.watching = Some((folder.to_path_buf(), None));
            }
        }
    }

    /// Looks once at every folder that is open in some page; tells the pages whose folder looks different
    /// from last time (something was put there, renamed or removed by another program).
    pub fn look(&self) {
        let watched: Vec<PathBuf> = {
            let all = self.listeners.lock().unwrap();
            let mut v: Vec<PathBuf> = all.iter().filter_map(|l| l.watching.as_ref().map(|(f, _)| f.clone())).collect();
            v.sort();
            v.dedup();
            v
        };
        if watched.is_empty() {
            return;
        }
        let now: HashMap<PathBuf, u64> = watched.into_iter().map(|f| (f.clone(), looks_like(&f))).collect();
        let mut all = self.listeners.lock().unwrap();
        all.retain_mut(|l| {
            let Some((folder, seen)) = &mut l.watching else { return true };
            let Some(sign) = now.get(folder) else { return true };
            let before = seen.replace(*sign);
            match before {
                Some(b) if b != *sign => {
                    self.listings.invalidate(std::slice::from_ref(folder), None);
                    if let Some(jobs) = self.search.get() {
                        jobs.folders([&*folder]);
                    }
                    let news = News::Changed { root: String::new(), dirs: Vec::new(), all: false };
                    !matches!(l.tx.try_send(serde_json::to_string(&news).unwrap_or_default()), Err(TrySendError::Full(_)) | Err(TrySendError::Disconnected(_)))
                }
                _ => true,
            }
        });
    }
}

/// A number that changes when something in the folder is added, removed, renamed, or changes size or date.
fn looks_like(folder: &Path) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    let date = |m: &std::fs::Metadata| m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_nanos()).unwrap_or(0);
    match std::fs::metadata(folder) {
        Ok(m) => date(&m).hash(&mut h),
        Err(_) => return 0,
    }
    let Ok(rd) = std::fs::read_dir(folder) else { return h.finish() };
    // Check the limit before issuing thousands of metadata requests on a network mount.
    let items: Vec<_> = rd.flatten().take(MOST_WATCHED_ENTRIES + 1).collect();
    if items.len() > MOST_WATCHED_ENTRIES {
        return h.finish();
    }
    let mut entries = Vec::with_capacity(items.len());
    for item in items {
        let (size, changed) = item.metadata().map(|m| (m.len(), date(&m))).unwrap_or((0, 0));
        entries.push((item.file_name(), size, changed));
    }
    entries.sort();
    entries.hash(&mut h);
    h.finish()
}

/// Starts the thread that looks at the open folders now and then.
pub fn watch(app: std::sync::Arc<App>) {
    std::thread::spawn(move || loop {
        std::thread::sleep(LOOK_EVERY);
        app.hub.look();
        app.hub.forget_silent(std::time::Instant::now());
    });
}

/// Answers `GET /api/events`: takes the connection over and keeps writing news to it until the page goes
/// away, the person signs out, or the server lets the page go.
pub fn stream(req: tiny_http::Request, app: std::sync::Arc<App>, user: String, session: String, page: String) {
    let (number, rx) = app.hub.open(&user, &session, &page);
    std::thread::spawn(move || {
        let mut out = req.into_writer();
        let head = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-store\r\nX-Accel-Buffering: no\r\nX-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\nX-Frame-Options: DENY\r\nConnection: close\r\n\r\nretry: 3000\n\n";
        let mut ok = out.write_all(head.as_bytes()).and_then(|_| out.flush()).is_ok();
        while ok {
            let text = match rx.recv_timeout(KEEP_ALIVE) {
                Ok(news) => format!("data: {news}\n\n"),
                Err(RecvTimeoutError::Timeout) => format!("data: {}\n\n", serde_json::to_string(&News::Here).unwrap_or_default()),
                Err(RecvTimeoutError::Disconnected) => {
                    // Said in so many words, because the connection itself may stay open a while longer.
                    let bye = format!("data: {}\n\n", serde_json::to_string(&News::Closed).unwrap_or_default());
                    let _ = out.write_all(bye.as_bytes()).and_then(|_| out.flush());
                    break;
                }
            };
            ok = out.write_all(text.as_bytes()).and_then(|_| out.flush()).is_ok();
        }
        app.hub.close(number);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::{Role, Section};

    fn news(rx: &Receiver<String>) -> Vec<News> {
        rx.try_iter().map(|t| serde_json::from_str(&t).unwrap()).collect()
    }

    #[test]
    fn news_reaches_only_those_who_may_see_the_place() {
        let d = std::env::temp_dir().join(format!("fileflop-test-{}-live", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let homes = d.join("homes");
        let mut a = Accounts::default();
        let alice = a.add_user("alice", "", None, Role::Admin, None, &homes).unwrap();
        let riley = a.add_user("riley", "", None, Role::Member, None, &homes).unwrap();
        for f in [alice.home.join("Projects"), riley.home.clone(), d.join("team")] {
            std::fs::create_dir_all(f).unwrap();
        }
        a.sections.push(Section { id: "s1".into(), name: "Team".into(), folder: d.join("team"), encrypt: false, sealed: false, writable: true, everyone: true, groups: Vec::new(), quota_mb: 0 });
        let real = |p: &Path| p.canonicalize().unwrap();

        let hub = Hub::default();
        let (_, alice_a) = hub.open(&alice.id, "session-1", "page-a");
        let (_, alice_b) = hub.open(&alice.id, "session-2", "page-b");
        let (_, riley_c) = hub.open(&riley.id, "session-3", "page-c");

        // Alice's page A changes a folder of her home: her other page hears it, in her own names. Riley doesn't.
        hub.changed(&a, &[real(&alice.home.join("Projects"))], None, "page-a");
        assert!(news(&alice_a).is_empty(), "the page that did it isn't told");
        assert_eq!(news(&alice_b), vec![News::Changed { root: format!("home-{}", alice.id), dirs: vec!["/Projects".into()], all: false }]);
        assert!(news(&riley_c).is_empty(), "nobody else learns of a home folder");

        // A change in the shared section reaches everyone who has it.
        hub.changed(&a, &[real(&d.join("team"))], None, "page-c");
        assert_eq!(news(&alice_a), vec![News::Changed { root: "s1".into(), dirs: vec!["/".into()], all: false }]);
        assert_eq!(news(&alice_b).len(), 1);
        assert!(news(&riley_c).is_empty());

        // "Everywhere in the place" (the trash, stars): the same rule.
        hub.changed(&a, &[], Some(&real(&riley.home)), "");
        assert!(news(&alice_a).is_empty() && news(&alice_b).is_empty());
        assert_eq!(news(&riley_c), vec![News::Changed { root: format!("home-{}", riley.id), dirs: Vec::new(), all: true }]);

        // A section that was taken away is no longer heard of.
        a.sections.clear();
        hub.changed(&a, &[real(&d.join("team"))], None, "");
        assert!(news(&alice_a).is_empty() && news(&riley_c).is_empty());

        // Places changed: everyone but the page that did it.
        hub.places_changed("page-a");
        assert!(news(&alice_a).is_empty());
        assert_eq!(news(&riley_c), vec![News::Places]);

        // Signing out ends that browser's connection; switching a person off ends all of theirs.
        hub.end_session("session-2");
        news(&alice_b);
        assert!(matches!(alice_b.try_recv(), Err(std::sync::mpsc::TryRecvError::Disconnected)));
        a.set_disabled(&riley.id, true).unwrap();
        hub.keep_people(&a);
        assert_eq!(hub.count(), 1);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn pages_are_counted_and_slow_ones_let_go() {
        let hub = Hub::default();
        let mut kept = Vec::new();
        for i in 0..MOST_PER_PERSON + 3 {
            kept.push(hub.open("u1", "s", &format!("page-{i}")));
        }
        assert_eq!(hub.count(), MOST_PER_PERSON, "one more closes the oldest");
        // The same page connecting again takes the place of its old connection.
        let again = hub.open("u1", "s", &format!("page-{}", MOST_PER_PERSON + 2));
        assert_eq!(hub.count(), MOST_PER_PERSON);
        // A page that doesn't take its news is let go when its line is full.
        for _ in 0..WAITING + 1 {
            hub.places_changed("");
        }
        assert_eq!(hub.count(), 0);
        drop((kept, again));
        assert_eq!(page_name("p1f-9a"), "p1f-9a");
        assert_eq!(page_name("no spaces/or slashes"), "");
        assert_eq!(page_name(&"x".repeat(41)), "");
    }

    #[test]
    fn a_folder_changed_from_outside_is_noticed() {
        let d = std::env::temp_dir().join(format!("fileflop-test-{}-look", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let hub = Hub::default();
        let (_, rx) = hub.open("u1", "s", "page-a");
        hub.showing("u1", "page-a", &d);
        hub.look();
        assert!(news(&rx).is_empty(), "the first look is only remembered");
        hub.look();
        assert!(news(&rx).is_empty(), "nothing changed");
        std::fs::write(d.join("new.txt"), "x").unwrap();
        hub.look();
        assert_eq!(news(&rx), vec![News::Changed { root: String::new(), dirs: Vec::new(), all: false }]);
        // What Fileflop changed itself, and told the pages about, isn't reported a second time.
        std::fs::write(d.join("more.txt"), "x").unwrap();
        hub.changed(&Accounts::default(), &[d.clone()], None, "");
        hub.look();
        assert!(news(&rx).is_empty());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_page_that_asks_for_its_folder_before_it_connects_is_heard_and_stays_so() {
        let d = std::env::temp_dir().join(format!("fileflop-test-{}-live-early", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let file = d.join("a.txt");
        let hub = Hub::default();
        hub.showing("u1", "page-a", &d);
        let (_, first) = hub.open("u1", "s", "page-a");
        let (_, other) = hub.open("u2", "s2", "page-a");
        hub.opened(std::slice::from_ref(&file), "");
        assert_eq!((news(&first), news(&other).len()), (vec![News::Opens], 0));
        // Connecting again (a lost line) keeps it.
        let (_, again) = hub.open("u1", "s", "page-a");
        hub.opened(&[file], "");
        assert_eq!(news(&again), vec![News::Opens]);
        let _ = std::fs::remove_dir_all(&d);
    }
}
