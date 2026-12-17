//! Tests of deleting for good at once, without the trash (`Op::Delete`): who may, where, and what goes
//! with the files (notes, comments, collections, links, pictures). Through the whole server (the header,
//! the log): `tests.rs`.

use crate::accounts::{Accounts, Role, Section, User};
use crate::http::App;
use fileflop_shared::api::{Op, OpRequest};
use fileflop_shared::collections::{CollectionOp, Thing};
use fileflop_shared::comments::{CommentOp, CommentRequest};
use std::path::PathBuf;
use tiny_http::Response;

type Answer = Response<std::io::Cursor<Vec<u8>>>;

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

/// The words of a refusal.
fn words(a: Answer) -> String {
    let mut out = String::new();
    let _ = std::io::Read::read_to_string(&mut a.into_reader(), &mut out);
    out
}

fn delete(app: &App, u: &User, root: &str, paths: &[&str]) -> Result<fileflop_shared::api::OpResult, Answer> {
    crate::api::do_op(app, u, OpRequest { root: root.into(), op: Op::Delete { paths: paths.iter().map(PathBuf::from).collect() } }, &mut Default::default())
}

struct World {
    _keep: Scratch,
    d: PathBuf,
    app: App,
    alice: User,
    riley: User,
    home: String,
    share: String,
}

/// alice (an admin) with some files, riley (a member) to whom alice gave "Projects" to change, a shared
/// section "s1" members may change and "s2" they may only look at, and a file outside every place.
fn world(tag: &str) -> World {
    let d = std::env::temp_dir().join(format!("fileflop-test-{}-forgood-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    let keep = Scratch(d.clone());
    let homes = d.join("homes");
    let mut a = Accounts::default();
    let alice = a.add_user("alice", "Alice", None, Role::Admin, None, &homes).unwrap();
    let riley = a.add_user("riley", "Riley", None, Role::Member, None, &homes).unwrap();
    for f in ["Projects/Inside", "Private", "Old/Deeper"] {
        std::fs::create_dir_all(alice.home.join(f)).unwrap();
    }
    for (f, text) in [("Projects/plan.txt", "PLAN"), ("Projects/Inside/deep.txt", "DEEP"), ("Private/secret.txt", "SECRET"), ("Old/a.txt", "A"), ("Old/Deeper/b.txt", "B"), ("keep.txt", "KEEP")] {
        std::fs::write(alice.home.join(f), text).unwrap();
    }
    std::fs::write(d.join("outside.txt"), "OUTSIDE").unwrap();
    for s in ["team", "view"] {
        std::fs::create_dir_all(d.join(s)).unwrap();
        std::fs::write(d.join(s).join("notes.txt"), "NOTES").unwrap();
    }
    a.sections.push(Section { id: "s1".into(), name: "Team".into(), folder: d.join("team"), encrypt: false, sealed: false, writable: true, everyone: true, groups: Vec::new(), quota_mb: 0 });
    a.sections.push(Section { id: "s2".into(), name: "View".into(), folder: d.join("view"), encrypt: false, sealed: false, writable: false, everyone: true, groups: Vec::new(), quota_mb: 0 });
    let share = a.give(&alice.id, "Projects", &riley.id, true).unwrap().id;
    let home = format!("home-{}", alice.id);
    World { _keep: keep, d, app: app_with(a), alice, riley, home, share }
}

#[test]
fn deleting_for_good_removes_the_files_and_what_was_noted_about_them() {
    let w = world("side");
    let (app, alice) = (&w.app, &w.alice);
    // Notes of every kind, a sharing link, comments, a collection: on the folder and on a file inside it.
    crate::with_meta(&alice.home, |m| {
        m.stars.insert("Old".into());
        m.stars.insert("Old/a.txt".into());
        m.stars.insert("keep.txt".into());
        m.tags.insert("Old/Deeper/b.txt".into(), vec!["red".into()]);
        m.notes.insert("Old/a.txt".into(), "a note".into());
        m.set_rating("Old", 4);
        m.links.push(fileflop_shared::meta::Link { token: "t1".into(), path: "Old/a.txt".into(), created: 0, expires: None, downloads: 0, by: String::new() });
    })
    .unwrap();
    for path in ["/Old", "/Old/a.txt", "/keep.txt"] {
        crate::comments::write(app, alice, CommentRequest { root: w.home.clone(), path: path.into(), op: CommentOp::Add { text: "a comment".into() } }, "").map_err(status).unwrap();
    }
    let things = ["/Old/a.txt", "/Old/Deeper", "/keep.txt"].iter().map(|p| Thing { root: w.home.clone(), path: p.to_string() }).collect();
    crate::collections::change(app, alice, CollectionOp::Make { name: "Trip".into(), things }).map_err(status).unwrap();

    let done = delete(app, alice, &w.home, &["/Old"]).map_err(status).unwrap();
    assert_eq!(done.text, "Deleted 1 item for good");
    assert!(done.problems.is_empty());
    assert!(!alice.home.join("Old").exists(), "gone from the disk");
    let meta = crate::store::Meta::load(&alice.home);
    assert!(meta.trash.is_empty(), "not in the trash");
    assert_eq!(meta.stars.iter().collect::<Vec<_>>(), ["keep.txt"], "the other notes stay");
    assert!(meta.tags.is_empty() && meta.notes.is_empty() && meta.rating("Old") == 0 && meta.links.is_empty());
    let comments = crate::comments::counts(&alice.home);
    assert_eq!(comments.keys().collect::<Vec<_>>(), ["keep.txt"], "{comments:?}");
    let book = std::fs::read_to_string(alice.home.join(".fileflop/collections.json")).unwrap();
    assert!(book.contains("keep.txt") && !book.contains("Old"), "{book}");

    // Several at once; what isn't there is refused before anything is deleted.
    assert_eq!(delete(app, alice, &w.home, &["/keep.txt", "/not here.txt"]).map_err(status).unwrap_err(), 404);
    assert!(alice.home.join("keep.txt").exists());
    let done = delete(app, alice, &w.home, &["/keep.txt", "/Private/secret.txt"]).map_err(status).unwrap();
    assert_eq!(done.text, "Deleted 2 items for good");
    assert!(!alice.home.join("keep.txt").exists() && !alice.home.join("Private/secret.txt").exists() && alice.home.join("Private").is_dir());
}

#[test]
fn deleting_for_good_stays_inside_the_place() {
    let w = world("inside");
    let (app, alice) = (&w.app, &w.alice);
    // The place itself, "..", Fileflop's own folder: never.
    std::fs::create_dir_all(alice.home.join(".fileflop")).unwrap();
    std::fs::write(alice.home.join(".fileflop/meta.json"), "{}").unwrap();
    for bad in ["/../..", "/..", "/.fileflop", "/.fileflop/meta.json", "/Projects/../../riley"] {
        let r = delete(app, alice, &w.home, &[bad]);
        assert!(r.as_ref().map(|d| d.text.is_empty()).unwrap_or(true), "{bad}: {:?}", r.map(|d| d.text).map_err(status));
    }
    assert!(alice.home.join(".fileflop/meta.json").exists() && alice.home.is_dir());
    assert!(alice.home.join("Projects/plan.txt").exists());
    // A place that isn't the person's: refused.
    assert_eq!(delete(app, &w.riley, &w.home, &["/keep.txt"]).map_err(status).unwrap_err(), 404);
    assert!(alice.home.join("keep.txt").exists());
    // Things are deleted where they are, not through a collection.
    let c = crate::collections::change(app, alice, CollectionOp::Make { name: "Trip".into(), things: vec![Thing { root: w.home.clone(), path: "/keep.txt".into() }] }).map_err(status).unwrap();
    let mark = format!("{}{}", fileflop_shared::collections::ROOT_MARK, c.id);
    assert_eq!(delete(app, alice, &mark, &["/keep.txt"]).map_err(status).unwrap_err(), 404);
    assert!(alice.home.join("keep.txt").exists());

    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        // A link that leads outside the place: refused, and what it leads to stays.
        symlink(w.d.join("outside.txt"), alice.home.join("out.txt")).unwrap();
        assert_eq!(delete(app, alice, &w.home, &["/out.txt"]).map_err(status).unwrap_err(), 404);
        assert_eq!(std::fs::read(w.d.join("outside.txt")).unwrap(), b"OUTSIDE");
        // A folder holding links to outside (a file and a folder): the links go, never what they lead to.
        std::fs::create_dir_all(alice.home.join("Box")).unwrap();
        symlink(w.d.join("outside.txt"), alice.home.join("Box/far.txt")).unwrap();
        symlink(w.d.join("team"), alice.home.join("Box/far-folder")).unwrap();
        delete(app, alice, &w.home, &["/Box"]).map_err(status).unwrap();
        assert!(!alice.home.join("Box").exists());
        assert_eq!(std::fs::read(w.d.join("outside.txt")).unwrap(), b"OUTSIDE");
        assert!(w.d.join("team/notes.txt").exists());
        // A link named itself that leads inside the place: as with the trash, what it leads to is what is
        // deleted (the person may delete that anyway).
        symlink(alice.home.join("Private/secret.txt"), alice.home.join("Projects/to-secret.txt")).unwrap();
        delete(app, alice, &w.home, &["/Projects/to-secret.txt"]).map_err(status).unwrap();
        assert!(!alice.home.join("Private/secret.txt").exists());
    }
}

#[test]
fn only_who_may_empty_the_trash_deletes_for_good_and_never_in_someone_elses_folder() {
    let w = world("who");
    let (app, alice, riley) = (&w.app, &w.alice, &w.riley);
    // In a folder alice shared with riley to change: riley may move things to alice's trash, never delete
    // them for good.
    let refused = delete(app, riley, &w.share, &["/plan.txt"]).unwrap_err();
    assert_eq!(refused.status_code().0, 403);
    assert!(words(refused).contains("Only Alice can delete things here for good"));
    assert!(alice.home.join("Projects/plan.txt").exists());
    crate::api::do_op(app, riley, OpRequest { root: w.share.clone(), op: Op::Trash { paths: vec!["/plan.txt".into()] } }, &mut Default::default()).map_err(status).unwrap();
    assert_eq!(crate::store::Meta::load(&alice.home).trash.len(), 1, "in alice's trash");

    // A section riley may only look at: refused; one riley may change: allowed, its notes cleaned too.
    let refused = delete(app, riley, "s2", &["/notes.txt"]).unwrap_err();
    assert_eq!(refused.status_code().0, 403);
    assert_eq!(words(refused), crate::api::LOOK_ONLY);
    assert!(w.d.join("view/notes.txt").exists());
    crate::with_meta(&w.d.join("team"), |m| {
        m.stars.insert("notes.txt".into());
    })
    .unwrap();
    delete(app, riley, "s1", &["/notes.txt"]).map_err(status).unwrap();
    assert!(!w.d.join("team/notes.txt").exists());
    assert!(crate::store::Meta::load(&w.d.join("team")).stars.is_empty());

    // Without the right to empty the trash: refused everywhere, in their own home too.
    std::fs::create_dir_all(&riley.home).unwrap();
    std::fs::write(riley.home.join("mine.txt"), "MINE").unwrap();
    std::fs::write(w.d.join("team/more.txt"), "MORE").unwrap();
    app.accounts.lock().unwrap().users.iter_mut().find(|u| u.id == riley.id).unwrap().rights.empty_trash = false;
    let riley_home = format!("home-{}", riley.id);
    for (root, path) in [(riley_home.as_str(), "/mine.txt"), ("s1", "/more.txt")] {
        let refused = delete(app, riley, root, &[path]).unwrap_err();
        assert_eq!(refused.status_code().0, 403);
        assert!(words(refused).contains("delete things for good"));
    }
    assert!(riley.home.join("mine.txt").exists() && w.d.join("team/more.txt").exists());
}

#[test]
fn the_pictures_kept_of_a_file_go_with_it() {
    let w = world("pictures");
    let cache = w.d.join("cache");
    std::fs::create_dir_all(&cache).unwrap();
    let home = &w.alice.home;
    let kept = |p: &std::path::Path, edge: u32| -> PathBuf {
        let f = crate::thumbs::cache_file(&cache, p, &std::fs::metadata(p).unwrap(), edge);
        std::fs::write(&f, b"PNG").unwrap();
        f
    };
    let a = kept(&home.join("Old/a.txt"), crate::thumbs::THUMB_EDGE);
    let b = kept(&home.join("Old/Deeper/b.txt"), crate::thumbs::PREVIEW_EDGE);
    let other = kept(&home.join("keep.txt"), crate::thumbs::THUMB_EDGE);
    #[cfg(unix)]
    std::os::unix::fs::symlink(w.d.join("outside.txt"), home.join("Old/far.txt")).unwrap();
    let outside = kept(&w.d.join("outside.txt"), crate::thumbs::THUMB_EDGE);
    crate::thumbs::forget(&home.join("Old"), Some(&cache));
    assert!(!a.exists() && !b.exists(), "the pictures of the folder's files go");
    assert!(other.exists() && outside.exists(), "others stay, and what a link leads to");
}
