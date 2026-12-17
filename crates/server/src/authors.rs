//! Who made each file and folder and when, and who changed it last, as far as it went through Fileflop. Kept
//! per place beside the notes about its files, in `<base>/.fileflop/authors.json`, under the path the notes
//! use, so it follows a rename, a move and the trash (called from comments.rs, `moved` and `removed`). Only
//! the server writes it; a page can't say who did something.
//!
//! What was there before, or came another way (a network share, a mounted disk), has no maker here. A file
//! changed outside Fileflop since has no known last change: the time it was changed isn't the one noted.
//! A copy is made by whoever copied it.
//!
//! An upload of a folder makes thousands of notes in a short time, so the books are kept in memory and
//! written together, a moment after the first change and when the server stops. A crash in between loses only
//! who did the last few things.

use crate::accounts::User;
use crate::api::Place;
use crate::http::App;
use crate::model::{self, OWN_DIR};
use crate::store::within;
use fileflop_shared::api::Detail;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Once};
use std::time::{Duration, Instant};

/// The shortest time between two writes of a book; a big one, slow to write, waits twenty times as long as it takes.
const PAUSE: Duration = Duration::from_secs(2);
/// A book nobody asked for this long is let go from memory.
const IDLE: Duration = Duration::from_secs(600);
/// At most this many things of one copied or unzipped folder are noted.
const MOST_INSIDE: usize = 20_000;

/// Someone who did something: the account's id, and the moment.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Did {
    by: String,
    at: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Author {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    made: Option<Did>,
    /// The last change; `at` is the time the file itself says it was changed then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    changed: Option<Did>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Book {
    items: BTreeMap<String, Author>,
    /// The names of the people in it as they were last, for accounts that are gone.
    names: BTreeMap<String, String>,
}

struct Open {
    book: Book,
    /// The file is there and can't be read: nothing is noted and nothing written over it.
    unread: bool,
    dirty: bool,
    used: Instant,
    /// Not written again before this.
    next: Instant,
}

static BOOKS: Mutex<Option<HashMap<PathBuf, Arc<Mutex<Open>>>>> = Mutex::new(None);
static WRITER: Once = Once::new();

fn file(base: &Path) -> PathBuf {
    base.join(OWN_DIR).join("authors.json")
}

/// The book of a place, read the first time. (Read without holding the others: a share may be slow.)
fn open(base: &Path) -> Arc<Mutex<Open>> {
    let held = |make: Option<Open>| {
        let mut books = BOOKS.lock().unwrap_or_else(|e| e.into_inner());
        let books = books.get_or_insert_with(HashMap::new);
        match make {
            None => books.get(base).cloned(),
            Some(o) => Some(books.entry(base.to_path_buf()).or_insert_with(|| Arc::new(Mutex::new(o))).clone()),
        }
    };
    if let Some(b) = held(None) {
        return b;
    }
    let (book, unread) = match crate::store::own_json::<Book>(&file(base)) {
        Ok(b) => (b, false),
        Err(e) => {
            eprintln!("fileflop: {} {e}; who made and changed files there isn't known or noted until it is mended or removed", file(base).display());
            (Book::default(), true)
        }
    };
    let now = Instant::now();
    held(Some(Open { book, unread, dirty: false, used: now, next: now })).expect("just put there")
}

fn change(base: &Path, how: impl FnOnce(&mut Book) -> bool) {
    let b = open(base);
    let mut o = b.lock().unwrap_or_else(|e| e.into_inner());
    if o.unread {
        return;
    }
    if how(&mut o.book) {
        o.used = Instant::now();
        if !o.dirty {
            o.dirty = true;
            o.next = o.next.max(o.used + PAUSE);
        }
        drop(o);
        WRITER.call_once(|| {
            std::thread::spawn(|| loop {
                std::thread::sleep(Duration::from_millis(500));
                write_due(false);
            });
        });
    }
}

fn write_due(all: bool) {
    let books: Vec<(PathBuf, Arc<Mutex<Open>>)> = BOOKS.lock().unwrap_or_else(|e| e.into_inner()).iter().flatten().map(|(p, b)| (p.clone(), b.clone())).collect();
    for (base, b) in books {
        let now = Instant::now();
        let copy = {
            let mut o = b.lock().unwrap_or_else(|e| e.into_inner());
            if !o.dirty || (!all && o.next > now) {
                continue;
            }
            o.dirty = false;
            o.book.clone()
        };
        // (The place is gone, with the person it was of: nothing is made anew for it.)
        if !base.is_dir() {
            continue;
        }
        // (Written without holding the book: uploads go on meanwhile.)
        let r = crate::store::write_own_json(&file(&base), &copy);
        let mut o = b.lock().unwrap_or_else(|e| e.into_inner());
        o.next = Instant::now() + PAUSE.max(now.elapsed() * 20);
        if let Err(e) = r {
            eprintln!("fileflop: {} couldn't be written: {e}; tried again in a minute", file(&base).display());
            o.dirty = true;
            o.next = Instant::now() + Duration::from_secs(60);
        }
    }
    // (Let go only while nobody else holds it: a change under way would be lost.)
    if let Some(books) = BOOKS.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        books.retain(|_, b| Arc::strong_count(b) > 1 || b.lock().map(|o| o.dirty || o.used.elapsed() < IDLE).unwrap_or(false));
    }
}

/// Everything not yet written is written now (the server stops).
pub fn write_all() {
    write_due(true);
}

fn changed_at(path: &Path) -> u64 {
    std::fs::metadata(path).ok().map(|m| seconds(m.modified())).unwrap_or(0)
}

fn seconds(t: std::io::Result<std::time::SystemTime>) -> u64 {
    t.ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0)
}

/// `user` made what is at `path` (uploaded, copied, unzipped, saved anew): a folder with all that is in it.
pub fn made(base: &Path, user: &User, path: &Path) {
    let mut all = Vec::new();
    let mut todo = vec![path.to_path_buf()];
    while let Some(p) = todo.pop().filter(|_| all.len() < MOST_INSIDE) {
        let Ok(md) = std::fs::symlink_metadata(&p) else { continue };
        if md.is_dir() {
            todo.extend(std::fs::read_dir(&p).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.file_name().is_none_or(|n| n != OWN_DIR)));
        }
        all.push((model::rel(base, &p), (!md.is_dir()).then(|| seconds(md.modified()))));
    }
    let at = model::now();
    change(base, |book| {
        book.names.insert(user.id.clone(), user.shown_name().to_string());
        for (rel, changed) in all.drain(..).filter(|(r, _)| !r.is_empty()) {
            let by = || user.id.clone();
            book.items.insert(rel, Author { made: Some(Did { by: by(), at }), changed: changed.map(|at| Did { by: by(), at }) });
        }
        true
    });
}

/// `user` changed the file at `path`.
pub fn changed(base: &Path, user: &User, path: &Path) {
    let (rel, at) = (model::rel(base, path), changed_at(path));
    change(base, |book| {
        book.names.insert(user.id.clone(), user.shown_name().to_string());
        book.items.entry(rel).or_default().changed = Some(Did { by: user.id.clone(), at });
        true
    });
}

/// Something got another path (also into and out of the trash): what is known of it follows.
pub fn moved(base: &Path, from: &str, to: &str) {
    change(base, |book| {
        let keys: Vec<String> = book.items.keys().filter(|k| within(k, from)).cloned().collect();
        // (What was noted under the new name was about something that isn't there any more.)
        book.items.retain(|k, _| !within(k, to) || within(k, from));
        for k in &keys {
            if let Some(a) = book.items.remove(k) {
                book.items.insert(format!("{to}{}", &k[from.len()..]), a);
            }
        }
        !keys.is_empty()
    });
}

/// Something is gone for good.
pub fn removed(base: &Path, rel: &str) {
    change(base, |book| {
        let before = book.items.len();
        book.items.retain(|k, _| !within(k, rel));
        book.items.len() != before
    });
}

/// What the details panel says about who and when.
pub(crate) fn detail(app: &App, p: &Place, path: &Path) -> Detail {
    let b = open(&p.base);
    let (author, names) = {
        let mut o = b.lock().unwrap_or_else(|e| e.into_inner());
        o.used = Instant::now();
        let a = o.book.items.get(&p.noted(path)).cloned().unwrap_or_default();
        let names: Vec<(String, String)> = [&a.made, &a.changed].into_iter().flatten().filter_map(|d| o.book.names.get(&d.by).map(|n| (d.by.clone(), n.clone()))).collect();
        (a, names)
    };
    // The person's name as it is now; of someone who is gone, as it was.
    let name = |d: &Did| {
        let now = app.accounts.lock().unwrap().user(&d.by).map(|u| u.shown_name().to_string());
        now.or_else(|| names.iter().find(|(id, _)| *id == d.by).map(|(_, n)| n.clone()))
    };
    let md = std::fs::metadata(path).ok();
    let time = md.as_ref().map(|m| seconds(m.modified())).unwrap_or(0);
    let is_dir = md.as_ref().is_some_and(|m| m.is_dir());
    Detail {
        made: made_at(&author, md.as_ref(), time),
        made_by: author.made.as_ref().and_then(name),
        changed_by: last_change(&author, is_dir, time).and_then(name),
        ..Detail::default()
    }
}

/// When it was made: as noted when it was made here; else the disk's own time, only when it is clearly older
/// than the last change (`time`). (A file put in place anew, by a copy or a save, has the time of that: no
/// better than "Changed".)
fn made_at(a: &Author, md: Option<&std::fs::Metadata>, time: u64) -> Option<u64> {
    a.made.as_ref().map(|d| d.at).or_else(|| md.map(|m| seconds(m.created())).filter(|b| *b > 0 && *b + 2 < time))
}

/// The last change noted, when it is still the file's last one (the file says it was changed at `time`):
/// a folder has none of its own.
fn last_change(a: &Author, is_dir: bool, time: u64) -> Option<&Did> {
    a.changed.as_ref().filter(|d| !is_dir && d.at == time)
}

/// What the list's columns "Created", "Created by" and "Changed by" show for the things of one folder, as
/// listed (`entries`, real paths): the book is read once and the accounts are asked once, whatever the
/// number of things. Who made and changed it follows the rules of the details panel (`detail`); when it was
/// made is the time noted when it was made here, else the file system's own whenever it gives one (the details
/// panel is stricter: it leaves that out when it isn't clearly older than the last change).
pub(crate) fn about(app: &App, p: &Place, entries: &[model::Entry]) -> Vec<fileflop_shared::columns::About> {
    let b = open(&p.base);
    let (authors, mut names): (Vec<Author>, HashMap<String, Option<String>>) = {
        let mut o = b.lock().unwrap_or_else(|e| e.into_inner());
        o.used = Instant::now();
        let authors: Vec<Author> = entries.iter().map(|e| o.book.items.get(&p.noted(&e.path)).cloned().unwrap_or_default()).collect();
        let names = authors.iter().flat_map(|a| [&a.made, &a.changed]).flatten().map(|d| (d.by.clone(), o.book.names.get(&d.by).cloned())).collect();
        (authors, names)
    };
    // The names as they are now; of someone who is gone, as they were.
    {
        let accounts = app.accounts.lock().unwrap();
        for (id, was) in names.iter_mut() {
            if let Some(u) = accounts.user(id) {
                *was = Some(u.shown_name().to_string());
            }
        }
    }
    let name = |d: &Did| names.get(&d.by).cloned().flatten();
    entries
        .iter()
        .zip(authors)
        .map(|(e, a)| fileflop_shared::columns::About {
            path: p.entry(model::Entry { path: e.path.clone(), ..e.clone() }).path,
            created: a.made.as_ref().map(|d| d.at).or_else(|| std::fs::metadata(&e.path).ok().map(|m| seconds(m.created())).filter(|b| *b > 0)).unwrap_or(0),
            made_by: a.made.as_ref().and_then(name),
            changed_by: last_change(&a, e.is_dir, e.modified).and_then(name),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::{Accounts, Role};
    use crate::tests::scratch;

    fn known(base: &Path, rel: &str) -> (Option<String>, Option<String>) {
        let b = open(base);
        let o = b.lock().unwrap();
        let a = o.book.items.get(rel).cloned().unwrap_or_default();
        (a.made.map(|d| d.by), a.changed.map(|d| d.by))
    }

    #[test]
    fn who_made_it_follows_the_file() {
        let homes = scratch("authors");
        let mut a = Accounts::default();
        let sam = a.add_user("sam", "Sam", Some("a long password"), Role::Admin, None, &homes).unwrap();
        let alice = a.add_user("alice", "Alice", Some("a long password"), Role::Member, None, &homes).unwrap();
        let (s, al) = (Some(sam.id.clone()), Some(alice.id.clone()));
        let base = homes.join("place");
        std::fs::create_dir_all(base.join("Trip/Day 1")).unwrap();
        std::fs::write(base.join("Trip/Day 1/a.txt"), "a").unwrap();
        std::fs::write(base.join("old.txt"), "there before").unwrap();
        made(&base, &sam, &base.join("Trip"));
        assert_eq!(known(&base, "Trip/Day 1/a.txt"), (s.clone(), s.clone()));
        assert_eq!(known(&base, "Trip/Day 1"), (s.clone(), None), "a folder has no last change of its own");
        changed(&base, &alice, &base.join("Trip/Day 1/a.txt"));
        changed(&base, &alice, &base.join("old.txt"));
        assert_eq!(known(&base, "Trip/Day 1/a.txt"), (s.clone(), al.clone()));
        assert_eq!(known(&base, "old.txt"), (None, al.clone()), "nobody is named for what was there before");
        // Renamed, then in the trash, something new under its name, and gone for good.
        crate::comments::moved(&base, "Trip", "Holiday");
        assert_eq!(known(&base, "Trip/Day 1/a.txt"), (None, None));
        assert_eq!(known(&base, "Holiday/Day 1/a.txt"), (s.clone(), al.clone()));
        let parked = crate::comments::parked("x1");
        crate::comments::moved(&base, "Holiday", &parked);
        assert_eq!(known(&base, "Holiday"), (None, None));
        crate::comments::moved(&base, &parked, "Holiday");
        assert_eq!(known(&base, "Holiday/Day 1/a.txt"), (s.clone(), al.clone()));
        crate::comments::removed(&base, "Holiday");
        assert_eq!(known(&base, "Holiday/Day 1/a.txt"), (None, None));
        // Written, and read again by a server that starts anew.
        write_all();
        BOOKS.lock().unwrap().as_mut().unwrap().remove(&base);
        assert_eq!(known(&base, "old.txt"), (None, al));
        // A book that can't be read is never written over.
        std::fs::write(file(&base), "not json").unwrap();
        BOOKS.lock().unwrap().as_mut().unwrap().remove(&base);
        changed(&base, &sam, &base.join("old.txt"));
        write_all();
        assert_eq!(std::fs::read_to_string(file(&base)).unwrap(), "not json");
    }

    #[test]
    fn a_big_upload_stays_quick() {
        let homes = scratch("authors-many");
        let mut a = Accounts::default();
        let sam = a.add_user("sam", "Sam", Some("a long password"), Role::Admin, None, &homes).unwrap();
        let base = homes.join("place");
        std::fs::create_dir_all(&base).unwrap();
        let one = base.join("one.txt");
        std::fs::write(&one, "1").unwrap();
        change(&base, |b| {
            b.items.extend((0..50_000).map(|n| (format!("Folder {}/file {n}.txt", n % 100), Author { made: Some(Did { by: "u".into(), at: 1 }), changed: None })));
            true
        });
        let t = Instant::now();
        for _ in 0..3000 {
            made(&base, &sam, &one);
        }
        assert!(t.elapsed() < Duration::from_secs(5), "{:?}", t.elapsed());
    }
}
