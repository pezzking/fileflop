//! Tests of Fileflop's own small files (the notes of a place, comments, collections, settings, pads): one
//! that is there and can't be read is never written over, and a save that fails says so and leaves nothing
//! half done. And of the lock on the notes: one person's slow change holds up nobody else.

use crate::accounts::{Accounts, Role, User};
use crate::http::App;
use fileflop_shared::api::{Op, OpRequest, OpResult};
use fileflop_shared::collections::CollectionOp;
use fileflop_shared::comments::{CommentOp, CommentRequest};
use std::path::{Path, PathBuf};
use tiny_http::Response;

type Answer = Response<std::io::Cursor<Vec<u8>>>;

struct Scratch(PathBuf);
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub(crate) fn app_with(a: Accounts) -> App {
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

/// The words of a refusal.
fn words(a: Answer) -> String {
    let mut out = String::new();
    let _ = std::io::Read::read_to_string(&mut a.into_reader(), &mut out);
    out
}

struct World {
    _keep: Scratch,
    root: PathBuf,
    app: App,
    alice: User,
    riley: User,
}

impl World {
    fn op(&self, u: &User, op: Op) -> Result<OpResult, String> {
        crate::api::do_op(&self.app, u, OpRequest { root: format!("home-{}", u.id), op }, &mut Default::default()).map_err(words)
    }
}

/// alice and riley, each with a few files.
fn world(tag: &str) -> World {
    let d = std::env::temp_dir().join(format!("fileflop-test-{}-notes-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    let keep = Scratch(d.clone());
    crate::store::TEST_ROOT.with(|r| *r.borrow_mut() = Some(d.clone()));
    let homes = d.join("homes");
    let mut a = Accounts::default();
    let alice = a.add_user("alice", "Alice", None, Role::Admin, None, &homes).unwrap();
    let riley = a.add_user("riley", "Riley", None, Role::Member, None, &homes).unwrap();
    for u in [&alice, &riley] {
        std::fs::create_dir_all(u.home.join("Folder")).unwrap();
        for (f, text) in [("a.txt", "A"), ("b.txt", "B"), ("Folder/c.txt", "C")] {
            std::fs::write(u.home.join(f), text).unwrap();
        }
    }
    World { _keep: keep, root: d, app: app_with(a), alice, riley }
}

fn notes_file(home: &Path) -> PathBuf {
    home.join(crate::model::OWN_DIR).join("meta.json")
}

/// Every change that goes through the notes is refused while they can't be read: the files stay where they
/// are, and the notes file stays as it is.
#[test]
fn notes_that_cant_be_read_are_never_written_over() {
    let w = world("unreadable");
    let (alice, home) = (&w.alice, &w.alice.home);
    let file = notes_file(home);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    let broken = "{\"stars\": [\"a.txt\"], \"links\": [ half written";
    std::fs::write(&file, broken).unwrap();

    let refused = |op: Op| {
        let e = w.op(alice, op).map(|r| r.text).unwrap_err();
        assert!(e.contains("can't be read now, so nothing was changed"), "{e}");
    };
    refused(Op::Trash { paths: vec!["/a.txt".into()] });
    refused(Op::Rename { path: "/b.txt".into(), name: "renamed.txt".into() });
    refused(Op::Delete { paths: vec!["/Folder".into()] });
    refused(Op::Unstar { paths: vec!["/a.txt".into()] });
    refused(Op::Notes { meta: Default::default() });
    refused(Op::Link { path: "/a.txt".into(), days: None });
    assert!(home.join("a.txt").exists() && home.join("b.txt").exists() && home.join("Folder/c.txt").exists());
    assert!(!home.join("renamed.txt").exists());
    assert_eq!(std::fs::read_to_string(&file).unwrap(), broken, "the notes are as they were");

    // The same when the notes can't be read at all (here: a folder where the file should be).
    std::fs::remove_file(&file).unwrap();
    std::fs::create_dir(&file).unwrap();
    refused(Op::Trash { paths: vec!["/a.txt".into()] });
    assert!(home.join("a.txt").exists());
    assert!(file.is_dir());

    // Another person's notes are not touched by it.
    let done = w.op(&w.riley, Op::Trash { paths: vec!["/a.txt".into()] }).unwrap();
    assert_eq!(done.text, "Moved 1 item to the trash");
}

/// No notes file yet is the same as no notes: everything works, and the file is made.
#[test]
fn a_missing_notes_file_is_an_empty_one() {
    let w = world("missing");
    assert!(!notes_file(&w.alice.home).exists());
    let done = w.op(&w.alice, Op::Trash { paths: vec!["/a.txt".into()] }).unwrap();
    assert_eq!(done.text, "Moved 1 item to the trash");
    assert_eq!(crate::store::Meta::load_checked(&w.alice.home).unwrap().trash.len(), 1);
}

/// Can files be made in a folder that was made read-only? (Then the one running the tests can write
/// anywhere, root for one, and a failed save can't be shown this way.)
fn writes_anyway(dir: &Path) -> bool {
    let probe = dir.join("probe");
    let made = std::fs::write(&probe, "x").is_ok();
    let _ = std::fs::remove_file(&probe);
    made
}

#[cfg(unix)]
fn read_only(dir: &Path, on: bool) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(if on { 0o555 } else { 0o755 })).unwrap();
}

/// When the notes can't be saved (a full disk, say), nothing is said to be in the trash that isn't listed
/// there: the files go back where they were, and the person is told.
#[cfg(unix)]
#[test]
fn a_failed_save_moves_nothing_to_the_trash() {
    let w = world("save-fails");
    let (alice, home) = (&w.alice, &w.alice.home);
    // Notes that can be read, and a trash folder that can take files; only the notes can't be written.
    w.op(alice, Op::Trash { paths: vec!["/b.txt".into()] }).unwrap();
    let own = home.join(crate::model::OWN_DIR);
    let before = std::fs::read_to_string(notes_file(home)).unwrap();
    read_only(&own, true);
    if writes_anyway(&own) {
        read_only(&own, false);
        eprintln!("skipped: files can be written in a read-only folder here");
        return;
    }
    let r = w.op(alice, Op::Trash { paths: vec!["/a.txt".into(), "/Folder".into()] });
    let link = w.op(alice, Op::Link { path: "/a.txt".into(), days: None });
    read_only(&own, false);
    let e = r.map(|r| r.text).unwrap_err();
    assert!(!e.contains("Moved"), "{e}");
    assert!(e.contains("Nothing was moved to the trash") && e.contains("couldn't be saved"), "{e}");
    assert_eq!(std::fs::read_to_string(home.join("a.txt")).unwrap(), "A", "back where it was");
    assert_eq!(std::fs::read_to_string(home.join("Folder/c.txt")).unwrap(), "C");
    assert_eq!(std::fs::read_dir(own.join("trash")).unwrap().count(), 1, "only what was there before");
    assert_eq!(std::fs::read_to_string(notes_file(home)).unwrap(), before);
    assert!(link.is_err(), "a link that couldn't be noted isn't said to be ready");
    // Nothing half written was left beside the notes.
    let left: Vec<String> = std::fs::read_dir(&own).unwrap().flatten().map(|e| e.file_name().to_string_lossy().to_string()).filter(|n| n.contains(".new")).collect();
    assert!(left.is_empty(), "{left:?}");
}

/// Comments and collections that can't be read are not written over either.
#[test]
fn comments_and_collections_that_cant_be_read_are_never_written_over() {
    let w = world("comments");
    let (app, alice, home) = (&w.app, &w.alice, &w.alice.home);
    let own = home.join(crate::model::OWN_DIR);
    std::fs::create_dir_all(&own).unwrap();
    let broken = "{\"a.txt\": [ {\"id\": \"c1\", ";
    std::fs::write(own.join("comments.json"), broken).unwrap();
    std::fs::write(own.join("collections.json"), broken).unwrap();

    let e = crate::comments::write(app, alice, CommentRequest { root: format!("home-{}", alice.id), path: "/a.txt".into(), op: CommentOp::Add { text: "hello".into() } }, "").map(|_| ()).map_err(words).unwrap_err();
    assert!(e.contains("comments here can't be read now"), "{e}");
    let e = crate::collections::change(app, alice, CollectionOp::Make { name: "Trip".into(), things: Vec::new() }).map(|_| ()).map_err(words).unwrap_err();
    assert!(e.contains("collections can't be read now"), "{e}");
    // A rename doesn't make them follow (and doesn't write over them).
    w.op(alice, Op::Rename { path: "/a.txt".into(), name: "z.txt".into() }).unwrap();
    assert_eq!(std::fs::read_to_string(own.join("comments.json")).unwrap(), broken);
    assert_eq!(std::fs::read_to_string(own.join("collections.json")).unwrap(), broken);
}

/// Settings that can't be read when the server starts are not written over by the defaults.
#[test]
fn settings_that_cant_be_read_are_never_written_over() {
    let w = world("settings");
    let path = crate::store::settings_path();
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let broken = "{\"sharing\": fals";
    std::fs::write(&path, broken).unwrap();
    let s = crate::store::load_settings();
    assert!(crate::store::save_settings(&s).is_err());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), broken);
    drop(w);
}

/// A pad whose text can't be read isn't opened as an empty one (which a rename or the next typed letter
/// would write over it).
#[test]
fn a_pad_that_cant_be_read_isnt_opened_as_empty() {
    let w = world("pad");
    let made = crate::pads::Pads::default().create(&w.alice.id, "List", "milk\neggs\n").unwrap();
    let dir = crate::store::pads_dir().join(&w.alice.id).join(&made.id);
    let text = dir.join("text.txt");
    std::fs::remove_file(&text).unwrap();
    std::fs::create_dir(&text).unwrap();
    let pads = crate::pads::Pads::default();
    assert!(matches!(pads.open(&w.alice.id, &made.id), Err(crate::pads::No::Refused(_))));
    assert!(pads.rename(&w.alice.id, &made.id, "Other").is_err());
    assert!(text.is_dir(), "left as it was");
    drop(w);
}

/// While one person empties a big trash (the removal is held here, as a slow disk would), the others'
/// changes go on: each place's notes have a lock of their own, and nothing is removed while one is held.
#[test]
fn emptying_a_big_trash_holds_up_nobody_else() {
    let w = world("lock");
    let home = w.alice.home.clone();
    w.op(&w.alice, Op::Trash { paths: vec!["/Folder".into()] }).unwrap();
    let id = crate::store::Meta::load(&home).trash[0].id.clone();
    let own = home.join(crate::model::OWN_DIR);
    let places = [own.join("trash").join(&id), own.join("trash-going").join(&id)];
    std::fs::write(places[0].join(crate::ops::HOLD), "").unwrap();
    let release = || {
        for p in &places {
            let _ = std::fs::remove_file(p.join(crate::ops::HOLD));
        }
    };
    let (emptied, other) = std::thread::scope(|sc| {
        let emptying = sc.spawn(|| {
            crate::store::TEST_ROOT.with(|r| *r.borrow_mut() = Some(w.root.clone()));
            w.op(&w.alice, Op::EmptyTrash)
        });
        let start = std::time::Instant::now();
        while !places.iter().any(|p| p.join(crate::ops::WAITING).exists()) {
            if start.elapsed() > std::time::Duration::from_secs(20) {
                release();
                panic!("emptying the trash never reached the removal");
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        // riley stars a file meanwhile.
        let (tell, heard) = std::sync::mpsc::channel();
        let w = &w;
        sc.spawn(move || {
            crate::store::TEST_ROOT.with(|r| *r.borrow_mut() = Some(w.root.clone()));
            let mut meta = crate::store::Meta::default();
            meta.stars.insert("b.txt".into());
            let _ = tell.send(w.op(&w.riley, Op::Notes { meta }));
        });
        let other = heard.recv_timeout(std::time::Duration::from_secs(5));
        release();
        (emptying.join().unwrap(), other)
    });
    assert!(matches!(other, Ok(Ok(_))), "riley's change went on while alice's trash was being emptied: {other:?}");
    assert!(crate::store::Meta::load(&w.riley.home).stars.contains("b.txt"));
    assert_eq!(emptied.unwrap().text, "The trash is empty");
    assert!(crate::store::Meta::load(&home).trash.is_empty());
    assert!(places.iter().all(|p| !p.exists()), "removed for good");
}

/// Emptying the trash that was stopped half way (the server was stopped): the next time, what is still
/// listed is back in the trash and can be put back, and what isn't listed any more is removed.
#[test]
fn a_purge_stopped_half_way_is_undone_or_finished_later() {
    let w = world("half-way");
    let (alice, home) = (&w.alice, &w.alice.home);
    w.op(alice, Op::Trash { paths: vec!["/a.txt".into(), "/b.txt".into()] }).unwrap();
    let trash = crate::store::Meta::load(home).trash;
    let (a, b) = (trash.iter().find(|t| t.name == "a.txt").unwrap().id.clone(), trash.iter().find(|t| t.name == "b.txt").unwrap().id.clone());
    let own = home.join(crate::model::OWN_DIR);
    // Stopped before the notes were saved: set aside, still listed.
    std::fs::create_dir_all(own.join("trash-going")).unwrap();
    std::fs::rename(own.join("trash").join(&a), own.join("trash-going").join(&a)).unwrap();
    // Stopped after: set aside, no longer listed.
    std::fs::create_dir_all(own.join("trash-going/0123abcd")).unwrap();
    std::fs::write(own.join("trash-going/0123abcd/old.txt"), "OLD").unwrap();

    w.op(alice, Op::Purge { id: b }).unwrap();
    assert!(!own.join("trash-going/0123abcd").exists(), "removed");
    assert!(own.join("trash").join(&a).join("a.txt").exists(), "back in the trash");
    let back = w.op(alice, Op::Restore { id: a.clone() }).unwrap();
    assert_eq!(back.text, "Put back \"a.txt\"");
    assert_eq!(std::fs::read_to_string(home.join("a.txt")).unwrap(), "A");

    // Putting back finds what was set aside too.
    w.op(alice, Op::Trash { paths: vec!["/a.txt".into()] }).unwrap();
    let a = crate::store::Meta::load(home).trash[0].id.clone();
    std::fs::rename(own.join("trash").join(&a), own.join("trash-going").join(&a)).unwrap();
    w.op(alice, Op::Restore { id: a }).unwrap();
    assert_eq!(std::fs::read_to_string(home.join("a.txt")).unwrap(), "A");
}
