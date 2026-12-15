//! Comments on files and folders. They are kept per place beside the notes about its files, in
//! `<base>/.fileflop/comments.json`, under the path the notes use (so a shared folder's owner and the
//! people it is shared with see the same ones). They follow a rename or a move, are put aside while the
//! item is in the trash (under `parked`, a name no request can reach, so something new of the same name
//! starts without them), come back with it, and go when it is deleted for good. A copy has none.
//!
//! Who may read and write them: whoever can see the item in that place (`api::place` and `Place::find`
//! decide, as for every other request). That is the owner in a home; everyone who has a shared section or
//! mount, look-only people too (a comment doesn't change a file); in a folder shared with people, its
//! owner and the people it is shared with, these only for the folder and what is inside it. Never through
//! a sharing link (those have no sign-in and never reach `/api`). The writer may change or remove their
//! own; an admin may remove any; so may the owner of a home, on their files.

use crate::accounts::{self, RootKind, User};
use crate::api::{place, Place};
use crate::http::{self, json, problem, read_json, respond, Answer, App};
use crate::model::{self, OWN_DIR};
use fileflop_shared::comments::{clean_text, CommentOp, CommentRequest, CommentView, MOST_PER_ITEM};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tiny_http::Request;

/// One change to a place's comments at a time. Taken after the notes' lock when both are needed (a rename
/// changes the notes, then the comments), never the other way round.
static LOCK: Mutex<()> = Mutex::new(());

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Comment {
    id: String,
    /// The writer's account id.
    by: String,
    /// The writer's name as it was shown then.
    name: String,
    at: u64,
    text: String,
    #[serde(default)]
    edited: Option<u64>,
}

/// All comments of one place, by the path the notes use.
type Book = BTreeMap<String, Vec<Comment>>;

fn file(base: &Path) -> PathBuf {
    base.join(OWN_DIR).join("comments.json")
}

fn load(base: &Path) -> Book {
    crate::sealed::own_text(&file(base)).and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

/// Written whole to a file beside it first, then put in its place, so a reader never finds half of it.
fn save(base: &Path, book: &Book) -> Result<(), String> {
    let path = file(base);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let text = serde_json::to_string_pretty(book).map_err(|e| e.to_string())?;
    let text = crate::sealed::own_bytes(&path, text.as_bytes())?;
    let tmp = path.with_extension(format!("json.{}", accounts::new_id("t")));
    std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        e.to_string()
    })
}

/// Loads a place's comments, lets `change` change them, and keeps them when it says it changed something.
fn with<R>(base: &Path, change: impl FnOnce(&mut Book) -> (bool, R)) -> Result<R, String> {
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut book = load(base);
    let (changed, out) = change(&mut book);
    if changed {
        book.retain(|_, v| !v.is_empty());
        save(base, &book)?;
    }
    Ok(out)
}

/// Is `key` the item `rel` or something inside it? ("Old" holds "Old/a.txt", not "Older".)
fn within(key: &str, rel: &str) -> bool {
    key == rel || (!rel.is_empty() && key.strip_prefix(rel).is_some_and(|r| r.starts_with('/')))
}

// ───────────────────────── following the file ─────────────────────────

/// Where the comments of something in the trash wait: inside Fileflop's own folder, which no path from a
/// request reaches.
pub fn parked(trash_id: &str) -> String {
    format!("{OWN_DIR}/trash/{trash_id}")
}

/// A file or folder of the place at `base` got a new path: its comments follow, and those of what is inside.
pub fn moved(base: &Path, from: &str, to: &str) {
    if from == to || from.is_empty() {
        return;
    }
    let r = with(base, |book| {
        let keys: Vec<String> = book.keys().filter(|k| within(k, from)).cloned().collect();
        for k in &keys {
            let list = book.remove(k).unwrap_or_default();
            let new = format!("{to}{}", &k[from.len()..]);
            let there = book.entry(new).or_default();
            there.extend(list);
            there.sort_by_key(|c| c.at);
        }
        (!keys.is_empty(), ())
    });
    if let Err(e) = r {
        eprintln!("fileflop: comments couldn't follow a move: {e}");
    }
}

/// A file or folder is gone for good: so are its comments, and those of what was inside.
pub fn removed(base: &Path, rel: &str) {
    let r = with(base, |book| {
        let before = book.len();
        book.retain(|k, _| !within(k, rel));
        (book.len() != before, ())
    });
    if let Err(e) = r {
        eprintln!("fileflop: comments of something deleted couldn't be removed: {e}");
    }
}

/// How many comments each item of the place has (for the marks in the list).
pub fn counts(base: &Path) -> BTreeMap<String, u32> {
    if !file(base).exists() {
        return BTreeMap::new();
    }
    load(base).into_iter().filter(|(k, v)| !v.is_empty() && !within(k, OWN_DIR)).map(|(k, v)| (k, v.len() as u32)).collect()
}

// ───────────────────────── reading and writing ─────────────────────────

/// The item a request names, checked like every other path: the place, the real path, and its key.
fn item(app: &App, user: &User, root: &str, path: &str) -> Result<(Place, PathBuf, String), Answer> {
    let p = place(app, user, root)?;
    let real = p.find(path)?;
    let key = model::rel(&p.base, &real);
    Ok((p, real, key))
}

fn may_remove(p: &Place, user: &User, c: &Comment) -> bool {
    c.by == user.id || user.is_admin() || (p.root.kind == RootKind::Home && p.root.owner == user.id)
}

fn view(p: &Place, user: &User, list: &[Comment]) -> Vec<CommentView> {
    list.iter().map(|c| CommentView { id: c.id.clone(), name: c.name.clone(), at: c.at, text: c.text.clone(), edited: c.edited, mine: c.by == user.id, may_remove: may_remove(p, user, c) }).collect()
}

/// The comments of one item, oldest first.
pub(crate) fn read(app: &App, user: &User, root: &str, path: &str) -> Result<Vec<CommentView>, Answer> {
    crate::control::comments_on(app)?;
    let (p, _, key) = item(app, user, root, path)?;
    let book = load(&p.base);
    Ok(view(&p, user, book.get(&key).map(Vec::as_slice).unwrap_or_default()))
}

/// Adds, changes or removes a comment; answers with the item's comments as they are now. The open pages
/// of everyone who can see the item are told (not `page`, which did it).
pub(crate) fn write(app: &App, user: &User, req: CommentRequest, page: &str) -> Result<Vec<CommentView>, Answer> {
    crate::control::comments_on(app)?;
    let (p, real, key) = item(app, user, &req.root, &req.path)?;
    let now = model::now();
    let adding = matches!(req.op, CommentOp::Add { .. });
    let done: Result<Vec<Comment>, Answer> = with(&p.base, |book| {
        let list = book.entry(key.clone()).or_default();
        let r = match req.op {
            CommentOp::Add { text } => clean_text(&text).map_err(|e| problem(400, &e)).and_then(|text| {
                if list.len() >= MOST_PER_ITEM {
                    return Err(problem(400, &format!("This already has {MOST_PER_ITEM} comments, the most it can have. Remove some first.")));
                }
                list.push(Comment { id: accounts::new_id("c"), by: user.id.clone(), name: user.shown_name().to_string(), at: now, text, edited: None });
                Ok(())
            }),
            CommentOp::Change { id, text } => match list.iter_mut().find(|c| c.id == id) {
                None => Err(problem(404, NOT_THERE)),
                Some(c) if c.by != user.id => Err(problem(403, "Only the person who wrote a comment can change it.")),
                Some(c) => clean_text(&text).map_err(|e| problem(400, &e)).map(|text| {
                    if text != c.text {
                        c.text = text;
                        c.edited = Some(now);
                    }
                }),
            },
            CommentOp::Remove { id } => match list.iter().position(|c| c.id == id) {
                None => Err(problem(404, NOT_THERE)),
                Some(i) if !may_remove(&p, user, &list[i]) => Err(problem(403, "You may remove only your own comments.")),
                Some(i) => {
                    list.remove(i);
                    Ok(())
                }
            },
        };
        let now_there = list.clone();
        (r.is_ok(), r.map(|_| now_there))
    })
    .unwrap_or_else(|e| Err(problem(500, &format!("The comment couldn't be kept here: {e}"))));
    let list = done?;
    tell(app, &real, page);
    // The owner of the home it is in hears of a new comment by someone else (in a section or a mount: nobody).
    if adding && matches!(p.root.kind, RootKind::Home | RootKind::Shared) && !p.root.owner.is_empty() && p.root.owner != user.id {
        crate::mail::commented(app, user, &p.root.owner, &key, real.is_dir());
    }
    Ok(view(&p, user, &list))
}

const NOT_THERE: &str = "That comment isn't there any more.";

/// The open pages of everyone who can see the item hear that something changed where it is (its folder,
/// and the item itself when it is a folder). Only folders are named, never a comment or a file.
fn tell(app: &App, real: &Path, page: &str) {
    let mut dirs: Vec<PathBuf> = real.parent().map(|d| vec![d.to_path_buf()]).unwrap_or_default();
    if real.is_dir() {
        dirs.push(real.to_path_buf());
    }
    let a = app.accounts.lock().unwrap();
    app.hub.changed(&a, &dirs, None, page);
}

/// `GET /api/comments?root=&path=`
pub fn list(req: Request, app: &App, user: &User) {
    let q = |n: &str| http::query(&req, n).unwrap_or_default();
    let r = read(app, user, &q("root"), &q("path"));
    match r {
        Ok(v) => respond(req, json(&v)),
        Err(a) => respond(req, a),
    }
}

/// `POST /api/comment`
pub fn change(mut req: Request, app: &App, user: &User) {
    let body: CommentRequest = match read_json(&mut req) {
        Ok(b) => b,
        Err(a) => return respond(req, a),
    };
    let r = write(app, user, body, &http::page_of(&req));
    match r {
        Ok(v) => respond(req, json(&v)),
        Err(a) => respond(req, a),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::{Accounts, Role, Section};
    use fileflop_shared::api::{News, Op, OpRequest};
    use fileflop_shared::comments::MOST_CHARS;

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

    fn status(a: Answer) -> u16 {
        a.status_code().0
    }

    fn add(app: &App, u: &User, root: &str, path: &str, text: &str) -> Result<Vec<CommentView>, u16> {
        write(app, u, CommentRequest { root: root.into(), path: path.into(), op: CommentOp::Add { text: text.into() } }, "").map_err(status)
    }

    fn op(app: &App, u: &User, root: &str, path: &str, op: CommentOp) -> Result<Vec<CommentView>, u16> {
        write(app, u, CommentRequest { root: root.into(), path: path.into(), op }, "").map_err(status)
    }

    fn rd(app: &App, u: &User, root: &str, path: &str) -> Result<Vec<CommentView>, u16> {
        read(app, u, root, path).map_err(status)
    }

    fn texts(v: &[CommentView]) -> Vec<&str> {
        v.iter().map(|c| c.text.as_str()).collect()
    }

    fn file_op(app: &App, u: &User, root: &str, o: Op) {
        let r = crate::api::do_op(app, u, OpRequest { root: root.into(), op: o }, &mut Default::default());
        assert!(r.as_ref().map(|r| r.problems.is_empty()).unwrap_or(false), "{:?}", r.map(|r| r.problems).map_err(status));
    }

    fn news(rx: &std::sync::mpsc::Receiver<String>) -> Vec<News> {
        rx.try_iter().map(|t| serde_json::from_str(&t).unwrap()).collect()
    }

    #[test]
    fn comments_reach_only_who_may_see_the_item_and_follow_it() {
        let d = std::env::temp_dir().join(format!("fileflop-test-{}-comments", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let _keep = Scratch(d.clone());
        let homes = d.join("homes");
        let mut a = Accounts::default();
        let alice = a.add_user("alice", "Alice", None, Role::Admin, None, &homes).unwrap();
        let riley = a.add_user("riley", "Riley", None, Role::Member, None, &homes).unwrap();
        let jo = a.add_user("jo", "", None, Role::Member, None, &homes).unwrap();
        let sam = a.add_user("sam", "", None, Role::Member, None, &homes).unwrap();
        for f in ["Projects/Inside", "Private", "Old"] {
            std::fs::create_dir_all(alice.home.join(f)).unwrap();
        }
        for (f, text) in [("Projects/plan.txt", "PLAN"), ("Projects/Inside/deep.txt", "DEEP"), ("Private/secret.txt", "SECRET"), ("Old/a.txt", "A")] {
            std::fs::write(alice.home.join(f), text).unwrap();
        }
        #[cfg(unix)]
        std::os::unix::fs::symlink(alice.home.join("Private/secret.txt"), alice.home.join("Projects/sneaky.txt")).unwrap();
        std::fs::create_dir_all(d.join("team")).unwrap();
        std::fs::write(d.join("team/notes.txt"), "NOTES").unwrap();
        a.sections.push(Section { id: "s1".into(), name: "Team".into(), folder: d.join("team"), encrypt: false, sealed: false, writable: false, everyone: true, groups: Vec::new() });
        let share = a.give(&alice.id, "Projects", &riley.id, false).unwrap().id;
        let app = app_with(a);
        let (home, riley_home) = (format!("home-{}", alice.id), format!("home-{}", riley.id));

        // A home: only its owner.
        assert_eq!(texts(&add(&app, &alice, &home, "/Private/secret.txt", "  only for me \n").unwrap()), ["only for me"]);
        for who in [&riley, &jo] {
            assert_eq!(rd(&app, who, &home, "/Private/secret.txt").unwrap_err(), 404);
            assert_eq!(add(&app, who, &home, "/Private/secret.txt", "hello").unwrap_err(), 404);
        }
        assert_eq!(rd(&app, &riley, &riley_home, "/").unwrap(), Vec::new(), "the top of a home has none yet");
        assert_eq!(add(&app, &riley, &riley_home, "/../..", "my own top").map(|v| v.len()), Ok(1), "\"..\" stays at the top");
        assert!(riley.home.join(".fileflop/comments.json").exists() && !homes.join(".fileflop").exists());

        // A look-only section: everyone who has it reads and writes comments (they don't change a file).
        assert_eq!(add(&app, &riley, "s1", "/notes.txt", "from riley").map(|v| v.len()), Ok(1));
        let seen = add(&app, &jo, "s1", "/notes.txt", "from jo").unwrap();
        assert_eq!(texts(&seen), ["from riley", "from jo"], "oldest first");
        assert!((!seen[0].mine && !seen[0].may_remove) && (seen[1].mine && seen[1].may_remove));
        assert_eq!(seen[0].name, "Riley");
        let rileys = seen[0].id.clone();
        assert!(rd(&app, &alice, "s1", "/notes.txt").unwrap().iter().all(|c| c.may_remove && !c.mine), "an admin may remove any");
        assert_eq!(op(&app, &jo, "s1", "/notes.txt", CommentOp::Change { id: rileys.clone(), text: "changed".into() }).unwrap_err(), 403);
        assert_eq!(op(&app, &alice, "s1", "/notes.txt", CommentOp::Change { id: rileys.clone(), text: "changed".into() }).unwrap_err(), 403, "not even an admin changes someone's words");
        assert_eq!(op(&app, &jo, "s1", "/notes.txt", CommentOp::Remove { id: rileys.clone() }).unwrap_err(), 403);
        assert_eq!(op(&app, &jo, "s1", "/notes.txt", CommentOp::Remove { id: "c-nothing".into() }).unwrap_err(), 404);
        let changed = op(&app, &riley, "s1", "/notes.txt", CommentOp::Change { id: rileys.clone(), text: " better words ".into() }).unwrap();
        assert!(changed[0].text == "better words" && changed[0].edited.is_some());
        let same = op(&app, &riley, "s1", "/notes.txt", CommentOp::Change { id: rileys.clone(), text: "better words".into() }).unwrap();
        assert_eq!(same[0].edited, changed[0].edited);
        assert_eq!(op(&app, &riley, "s1", "/notes.txt", CommentOp::Change { id: rileys.clone(), text: "   ".into() }).unwrap_err(), 400);
        // An id from another item isn't found here.
        assert_eq!(op(&app, &riley, "s1", "/", CommentOp::Remove { id: rileys.clone() }).unwrap_err(), 404);
        assert_eq!(texts(&op(&app, &alice, "s1", "/notes.txt", CommentOp::Remove { id: rileys.clone() }).unwrap()), ["from jo"]);
        assert_eq!(rd(&app, &sam, "s1", "/missing.txt").unwrap_err(), 404);
        assert_eq!(rd(&app, &sam, &home, "/").unwrap_err(), 404, "nobody else's home");

        // Limits.
        assert_eq!(add(&app, &jo, "s1", "/notes.txt", "").unwrap_err(), 400);
        assert_eq!(add(&app, &jo, "s1", "/notes.txt", &"x".repeat(MOST_CHARS + 1)).unwrap_err(), 400);
        assert_eq!(add(&app, &jo, "s1", "/notes.txt", &"x".repeat(MOST_CHARS)).map(|v| v.len()), Ok(2));
        for i in 2..MOST_PER_ITEM {
            add(&app, &jo, "s1", "/", &format!("n{i}")).unwrap();
        }
        assert_eq!(rd(&app, &jo, "s1", "/").unwrap().len(), MOST_PER_ITEM - 2);
        add(&app, &jo, "s1", "/", "one").unwrap();
        add(&app, &jo, "s1", "/", "two").unwrap();
        assert_eq!(add(&app, &jo, "s1", "/", "one too many").unwrap_err(), 400);
        assert_eq!(rd(&app, &jo, "s1", "/").unwrap().len(), MOST_PER_ITEM);

        // A shared folder: its owner and the person it is shared with; nobody else, and nothing outside it.
        let riley_said = add(&app, &riley, &share, "/plan.txt", "seen it").unwrap();
        assert_eq!(texts(&add(&app, &alice, &home, "/Projects/plan.txt", "thanks").unwrap()), ["seen it", "thanks"], "the owner sees the same ones");
        assert!(rd(&app, &alice, &home, "/Projects/plan.txt").unwrap()[0].may_remove, "the owner of a home may remove any on their files");
        let seen = rd(&app, &riley, &share, "/plan.txt").unwrap();
        assert!(seen[0].may_remove && !seen[1].may_remove);
        assert_eq!(rd(&app, &jo, &share, "/plan.txt").unwrap_err(), 404);
        assert_eq!(add(&app, &jo, &share, "/plan.txt", "me too").unwrap_err(), 404);
        add(&app, &riley, &share, "/", "about the whole folder").unwrap();
        let far = alice.home.join("Private/secret.txt").to_string_lossy().to_string();
        for bad in ["/../Private/secret.txt", "../Private/secret.txt", "/..", "/../..", "/sneaky.txt", "/.fileflop/comments.json", "/../.fileflop/comments.json", far.as_str()] {
            let r = rd(&app, &riley, &share, bad);
            assert!(r.as_ref().map(|v| v.iter().all(|c| c.text != "only for me")).unwrap_or(true), "{bad}");
            let _ = add(&app, &riley, &share, bad, "crafted");
        }
        let alices = rd(&app, &alice, &home, "/Private/secret.txt").unwrap();
        assert_eq!(texts(&alices), ["only for me"], "nothing reached outside the shared folder");
        assert_eq!(op(&app, &riley, &share, "/plan.txt", CommentOp::Remove { id: alices[0].id.clone() }).unwrap_err(), 404, "an id outside isn't found");
        assert!(!alice.home.join("Private/.fileflop").exists() && !alice.home.join("Projects/.fileflop").exists());

        // Counts: with the notes; through the share, only what is inside it.
        let mine = crate::api::place(&app, &alice, &home).ok().unwrap().meta().comments;
        assert_eq!((mine.get("Private/secret.txt"), mine.get("Projects/plan.txt"), mine.get("Projects")), (Some(&1), Some(&2), Some(&3)), "(\"/..\" and \"/../..\" were the shared folder itself)");
        let theirs = crate::api::place(&app, &riley, &share).ok().unwrap().meta().comments;
        assert_eq!(theirs.into_iter().collect::<Vec<_>>(), [("plan.txt".to_string(), 2)], "{mine:?}");
        assert!(!std::fs::read_to_string(alice.home.join(".fileflop/meta.json")).unwrap_or_default().contains("comments"), "counts aren't kept with the notes");

        // The file is renamed, its folder renamed, moved: the comments follow. A copy has none.
        add(&app, &alice, &home, "/Old/a.txt", "on a").unwrap();
        file_op(&app, &alice, &home, Op::Rename { path: "/Old/a.txt".into(), name: "b.txt".into() });
        assert_eq!(texts(&rd(&app, &alice, &home, "/Old/b.txt").unwrap()), ["on a"]);
        add(&app, &alice, &home, "/Old", "on the folder").unwrap();
        std::fs::create_dir_all(alice.home.join("Older")).unwrap();
        add(&app, &alice, &home, "/Older", "stays").unwrap();
        file_op(&app, &alice, &home, Op::Rename { path: "/Old".into(), name: "New".into() });
        assert_eq!(texts(&rd(&app, &alice, &home, "/New/b.txt").unwrap()), ["on a"]);
        assert_eq!(texts(&rd(&app, &alice, &home, "/New").unwrap()), ["on the folder"]);
        assert_eq!(texts(&rd(&app, &alice, &home, "/Older").unwrap()), ["stays"], "a name that only starts the same stays");
        file_op(&app, &alice, &home, Op::Move { paths: vec!["/New/b.txt".into()], target: "/Older".into() });
        assert_eq!(texts(&rd(&app, &alice, &home, "/Older/b.txt").unwrap()), ["on a"]);
        file_op(&app, &alice, &home, Op::Copy { paths: vec!["/Older/b.txt".into()], target: "/New".into() });
        assert!(rd(&app, &alice, &home, "/New/b.txt").unwrap().is_empty(), "a copy starts without comments");
        // Riley renames a folder inside the share (now that riley may change): they follow too.
        app.accounts.lock().unwrap().give(&alice.id, "Projects", &riley.id, true).unwrap();
        add(&app, &riley, &share, "/Inside/deep.txt", "deep").unwrap();
        file_op(&app, &riley, &share, Op::Rename { path: "/Inside".into(), name: "Inner".into() });
        assert_eq!(texts(&rd(&app, &alice, &home, "/Projects/Inner/deep.txt").unwrap()), ["deep"]);

        // The trash: they wait while it is there, come back with it (under a free name too), and go when it
        // is deleted for good.
        file_op(&app, &alice, &home, Op::Trash { paths: vec!["/Older/b.txt".into()] });
        assert_eq!(rd(&app, &alice, &home, "/Older/b.txt").unwrap_err(), 404);
        let trashed = |app: &App| crate::api::place(app, &alice, &home).ok().unwrap().meta().trash.last().unwrap().id.clone();
        file_op(&app, &alice, &home, Op::Restore { id: trashed(&app) });
        assert_eq!(texts(&rd(&app, &alice, &home, "/Older/b.txt").unwrap()), ["on a"]);
        file_op(&app, &alice, &home, Op::Trash { paths: vec!["/Older/b.txt".into()] });
        std::fs::write(alice.home.join("Older/b.txt"), "NEW").unwrap();
        file_op(&app, &alice, &home, Op::Restore { id: trashed(&app) });
        assert_eq!(texts(&rd(&app, &alice, &home, "/Older/b (2).txt").unwrap()), ["on a"], "back under a free name, its comments with it");
        // Something new of the same name, while the old one is in the trash, starts without its comments and
        // keeps its own when the old one is deleted for good.
        file_op(&app, &alice, &home, Op::Trash { paths: vec!["/Older/b (2).txt".into()] });
        assert!(counts(&alice.home).keys().all(|k| !k.contains("b (2)") && !k.starts_with(OWN_DIR)), "put aside, and not counted");
        std::fs::write(alice.home.join("Older/b (2).txt"), "NEWER").unwrap();
        assert!(rd(&app, &alice, &home, "/Older/b (2).txt").unwrap().is_empty());
        add(&app, &alice, &home, "/Older/b (2).txt", "on the new one").unwrap();
        file_op(&app, &alice, &home, Op::Purge { id: trashed(&app) });
        assert_eq!(texts(&rd(&app, &alice, &home, "/Older/b (2).txt").unwrap()), ["on the new one"]);
        assert!(!std::fs::read_to_string(file(&alice.home)).unwrap().contains("on a"), "the old ones are gone for good");
        file_op(&app, &alice, &home, Op::Trash { paths: vec!["/Older".into()] });
        file_op(&app, &alice, &home, Op::Purge { id: trashed(&app) });
        std::fs::create_dir_all(alice.home.join("Older")).unwrap();
        assert!(rd(&app, &alice, &home, "/Older").unwrap().is_empty(), "deleted for good: gone");
        let left = counts(&alice.home);
        assert!(left.keys().all(|k| !k.starts_with("Older")), "{left:?}");
        assert_eq!(left.get("New"), Some(&1));

        // Open pages: everyone who can see the item hears that its folder changed; nobody else, and not the
        // page that did it.
        let (_, riley_page) = app.hub.open(&riley.id, "s-r", "riley-page");
        let (_, jo_page) = app.hub.open(&jo.id, "s-j", "jo-page");
        let (_, alice_page) = app.hub.open(&alice.id, "s-a", "alice-page");
        write(&app, &alice, CommentRequest { root: home.clone(), path: "/Projects/plan.txt".into(), op: CommentOp::Add { text: "news".into() } }, "alice-page").map_err(status).unwrap();
        assert_eq!(news(&riley_page), [News::Changed { root: share.clone(), dirs: vec!["/".into()], all: false }]);
        assert!(news(&jo_page).is_empty() && news(&alice_page).is_empty());
        add(&app, &alice, &home, "/Private/secret.txt", "quiet").unwrap();
        assert!(news(&riley_page).is_empty(), "nothing outside the share");
        assert_eq!(news(&alice_page).len(), 1, "the owner's other pages hear it");
        op(&app, &riley, &share, "/plan.txt", CommentOp::Remove { id: riley_said[0].id.clone() }).unwrap();
        assert_eq!(news(&alice_page), [News::Changed { root: home.clone(), dirs: vec!["/Projects".into()], all: false }]);
        add(&app, &jo, "s1", "/notes.txt", "to all").unwrap();
        assert!(news(&riley_page).iter().any(|n| matches!(n, News::Changed { root, .. } if root == "s1")));
        assert!(news(&alice_page).iter().any(|n| matches!(n, News::Changed { root, .. } if root == "s1")));

        // The share ends: nothing more for riley.
        let id = share.clone();
        app.accounts.lock().unwrap().end_share(&alice.id, &id).unwrap();
        assert_eq!(rd(&app, &riley, &share, "/plan.txt").unwrap_err(), 404);
        assert_eq!(add(&app, &riley, &share, "/plan.txt", "still?").unwrap_err(), 404);
    }

    #[test]
    fn a_folder_that_cant_be_written_says_so() {
        let d = std::env::temp_dir().join(format!("fileflop-test-{}-comments-ro", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let _keep = Scratch(d.clone());
        std::fs::create_dir_all(d.join(OWN_DIR)).unwrap();
        // Where the file would go is taken by a folder: the comment can't be kept.
        std::fs::create_dir_all(file(&d)).unwrap();
        let r = with(&d, |book| {
            book.insert("a".into(), Vec::new());
            book.get_mut("a").unwrap().push(Comment { id: "c1".into(), by: "u".into(), name: "alice".into(), at: 1, text: "x".into(), edited: None });
            (true, ())
        });
        assert!(r.is_err());
        assert!(std::fs::read_dir(d.join(OWN_DIR)).unwrap().count() == 1, "no half-written file is left");
    }
}
