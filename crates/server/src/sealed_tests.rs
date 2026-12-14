//! Tests of encrypted folders on the disk (sealed.rs, plan 030 step 2): what is on the disk, what people
//! see, and that nothing gets in or out the wrong way when files are copied, moved, zipped or trashed.

use crate::accounts::{Accounts, Role, Section, User};
use crate::http::App;
use crate::model;
use crate::ops;
use crate::sealed::{self, Key, Keys};
use fileflop_shared::api::{Op, OpRequest, OpResult};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

type Answer = tiny_http::Response<std::io::Cursor<Vec<u8>>>;

struct World {
    d: PathBuf,
    app: App,
    alice: User,
    home: String,
    owner: u64,
}

impl Drop for World {
    fn drop(&mut self) {
        model::set_sealed_roots(self.owner, Vec::new());
        let _ = std::fs::remove_dir_all(&self.d);
    }
}

fn words(a: Answer) -> String {
    let mut out = String::new();
    let _ = a.into_reader().read_to_string(&mut out);
    out
}

/// alice, whose files are encrypted; a section "plain" that isn't; a section "was" where it was switched off
/// again (sealed files are still opened, new ones are written readable).
fn world(tag: &str, keys: Keys) -> World {
    let d = std::env::temp_dir().join(format!("fileflop-test-{}-sealed-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    let d = d.canonicalize().unwrap();
    let homes = d.join("homes");
    let mut a = Accounts::default();
    let alice = a.add_user("alice", "Alice", None, Role::Admin, None, &homes).unwrap();
    std::fs::create_dir_all(&alice.home).unwrap();
    for s in ["plain", "was"] {
        std::fs::create_dir_all(d.join(s)).unwrap();
    }
    a.sections.push(Section { id: "plain".into(), name: "Plain".into(), folder: d.join("plain"), encrypt: false, sealed: false, writable: true, everyone: true, groups: Vec::new() });
    a.sections.push(Section { id: "was".into(), name: "Was".into(), folder: d.join("was"), encrypt: false, sealed: true, writable: true, everyone: true, groups: Vec::new() });
    // (Each test is a server of its own to the naming of files: they run side by side.)
    let owner = {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        d.hash(&mut h);
        h.finish().max(2)
    };
    model::set_sealed_roots(owner, vec![(homes.clone(), true), (d.join("was"), false)]);
    sealed::set_keys_of(owner, keys);
    let app = App {
        accounts: Mutex::new(a),
        settings: Mutex::new(Default::default()),
        sessions: Mutex::new(Default::default()),
        pending: Mutex::new(Default::default()),
        found: Default::default(),
        hub: Default::default(),
        pads: Default::default(),
        web_dir: PathBuf::new(),
        public_url: "http://localhost:8080".into(),
        mail: Default::default(),
        search: Default::default(),
        keys: Default::default(),
    };
    let home = format!("home-{}", alice.id);
    World { d, app, alice, home, owner }
}

fn key() -> Keys {
    Keys::of(Key::from_bytes([7u8; 32]))
}

impl World {
    fn op(&self, root: &str, op: Op) -> Result<OpResult, String> {
        crate::api::do_op(&self.app, &self.alice, OpRequest { root: root.into(), op }, &mut Default::default()).map_err(words)
    }
    fn home(&self) -> PathBuf {
        self.alice.home.canonicalize().unwrap()
    }
    /// The real path of what the page calls `path` in a place.
    fn find(&self, root: &str, path: &str) -> Option<PathBuf> {
        crate::api::place(&self.app, &self.alice, root).ok()?.find(path).ok()
    }
}

fn is_sealed_on_disk(path: &Path) -> bool {
    std::fs::read(path).map(|b| b.starts_with(b"FFENC1\n\0")).unwrap_or(false)
}

fn content(path: &Path) -> String {
    String::from_utf8(sealed::read_any(path, 1 << 20).unwrap_or_else(|e| panic!("{}: {}", path.display(), e.sentence()))).unwrap()
}

/// Every file below `dir` whose bytes hold `words` as they are.
fn readable_with(dir: &Path, words: &str) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for item in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let p = item.path();
            if p.is_dir() {
                stack.push(p);
            } else if std::fs::read(&p).map(|b| b.windows(words.len()).any(|w| w == words.as_bytes())).unwrap_or(false) {
                out.push(p);
            }
        }
    }
    out
}

#[test]
fn a_new_file_is_sealed_on_the_disk_and_shown_under_its_name() {
    let w = world("new", key());
    let home = w.home();
    w.op(&w.home, Op::NewNote { dir: "/".into(), name: "note".into() }).unwrap();
    assert!(is_sealed_on_disk(&home.join("note.txt.ffenc")), "{:?}", std::fs::read_dir(&home).unwrap().flatten().map(|e| e.file_name()).collect::<Vec<_>>());
    assert!(!home.join("note.txt").exists());

    let stored = sealed::write(&home.join("report.txt"), b"QUARTERLY NUMBERS").unwrap();
    assert_eq!(stored, home.join("report.txt.ffenc"));
    assert!(readable_with(&w.d, "QUARTERLY").is_empty());

    // What people see: the name without the ending, the size of the content.
    let list = model::list_dir(&home, false);
    let e = list.iter().find(|e| e.name == "report.txt").expect("listed under its name");
    assert_eq!((e.size, e.kind), (17, model::Kind::Text));
    assert!(list.iter().all(|e| !e.name.ends_with(".ffenc")));
    // Asked for by that name, found as the file with the ending; its key for notes and stars has no ending.
    let real = w.find(&w.home, "/report.txt").unwrap();
    assert_eq!(real, stored);
    assert_eq!(model::rel(&home, &real), "report.txt");
    assert_eq!(content(&real), "QUARTERLY NUMBERS");
    // The same name can't be taken again, of either kind.
    assert_eq!(ops::free_path(&home, "report.txt"), home.join("report (2).txt"));
    assert!(w.op(&w.home, Op::NewNote { dir: "/".into(), name: "report.txt".into() }).unwrap_err().contains("already exists"));
}

#[test]
fn a_renamed_sealed_file_stays_sealed_and_no_name_may_end_in_the_ending() {
    let w = world("rename", key());
    let home = w.home();
    sealed::write(&home.join("a.txt"), b"ALPHA").unwrap();
    let r = w.op(&w.home, Op::Rename { path: "/a.txt".into(), name: "b.txt".into() }).unwrap();
    assert_eq!(r.select, vec![PathBuf::from("/b.txt")]);
    assert!(is_sealed_on_disk(&home.join("b.txt.ffenc")) && !home.join("b.txt").exists() && !home.join("a.txt.ffenc").exists());
    assert_eq!(content(&home.join("b.txt.ffenc")), "ALPHA");

    for refused in [
        w.op(&w.home, Op::Rename { path: "/b.txt".into(), name: "c.ffenc".into() }),
        w.op(&w.home, Op::NewFolder { dir: "/".into(), name: "d.ffenc".into() }),
        w.op(&w.home, Op::NewNote { dir: "/".into(), name: "e.ffenc".into() }),
        w.op("was", Op::NewNote { dir: "/".into(), name: "f.ffenc".into() }),
    ] {
        assert!(refused.unwrap_err().contains(".ffenc"));
    }
    // Where nothing is encrypted the ending is a name like any other, and such a file is never opened.
    w.op("plain", Op::NewNote { dir: "/".into(), name: "g.ffenc".into() }).unwrap();
    assert!(model::list_dir(&w.d.join("plain"), false).iter().any(|e| e.name == "g.ffenc"));
}

#[test]
fn files_are_sealed_and_opened_on_their_way_between_places() {
    let w = world("between", key());
    let (home, plain) = (w.home(), w.d.join("plain"));
    std::fs::create_dir_all(home.join("Trip/Day 1")).unwrap();
    sealed::write(&home.join("Trip/plan.txt"), b"THE PLAN").unwrap();
    sealed::write(&home.join("Trip/Day 1/list.txt"), b"THE LIST").unwrap();
    sealed::write(&home.join("solo.txt"), b"SOLO").unwrap();

    // Out of the encrypted place (on the same disk: a plain rename would leave sealed files there).
    let moved = ops::move_into(&home.join("solo.txt.ffenc"), &plain).unwrap();
    assert_eq!(moved, plain.join("solo.txt"));
    assert_eq!(std::fs::read(&moved).unwrap(), b"SOLO");
    assert!(!home.join("solo.txt.ffenc").exists());
    let moved = ops::move_into(&home.join("Trip"), &plain).unwrap();
    assert_eq!(std::fs::read(moved.join("plan.txt")).unwrap(), b"THE PLAN");
    assert_eq!(std::fs::read(moved.join("Day 1/list.txt")).unwrap(), b"THE LIST");
    assert!(!home.join("Trip").exists());

    // And back in: sealed, nothing readable left.
    let back = ops::move_into(&plain.join("Trip"), &home).unwrap();
    assert!(is_sealed_on_disk(&back.join("plan.txt.ffenc")) && is_sealed_on_disk(&back.join("Day 1/list.txt.ffenc")));
    assert_eq!(content(&back.join("Day 1/list.txt.ffenc")), "THE LIST");
    assert!(!plain.join("Trip").exists());
    assert!(readable_with(&home, "THE ").is_empty());

    // Copies: the same.
    let copy = ops::copy_into(&plain.join("solo.txt"), &home, &plain).unwrap();
    assert_eq!(copy, home.join("solo.txt.ffenc"));
    assert_eq!(content(&copy), "SOLO");
    let copy = ops::copy_into(&back, &plain, &home).unwrap();
    assert_eq!(std::fs::read(copy.join("plan.txt")).unwrap(), b"THE PLAN");
    // Inside the encrypted place a file is moved and copied as it is.
    let twin = ops::copy_into(&home.join("solo.txt.ffenc"), &home.join("Trip"), &home).unwrap();
    assert_eq!(twin, home.join("Trip/solo.txt.ffenc"));
    assert_eq!(content(&twin), "SOLO");
    // Where encryption was switched off again: a sealed file comes in as it is and is opened there; a
    // readable one stays readable.
    let was = ops::copy_into(&home.join("solo.txt.ffenc"), &w.d.join("was"), &home).unwrap();
    assert_eq!(was, w.d.join("was/solo.txt.ffenc"));
    assert_eq!(content(&w.find("was", "/solo.txt").unwrap()), "SOLO");
    assert_eq!(sealed::write(&w.d.join("was/new.txt"), b"NEW").unwrap(), w.d.join("was/new.txt"));
    assert_eq!(std::fs::read(w.d.join("was/new.txt")).unwrap(), b"NEW");
}

#[test]
fn a_sealed_file_from_elsewhere_is_never_brought_in_to_be_opened() {
    let w = world("stolen", key());
    let (home, plain) = (w.home(), w.d.join("plain"));
    // Someone's sealed file, taken from the disk and put where nothing is encrypted (anyone may do that).
    sealed::write(&home.join("secret.txt"), b"THE SECRET").unwrap();
    std::fs::copy(home.join("secret.txt.ffenc"), plain.join("taken.txt.ffenc")).unwrap();
    std::fs::create_dir_all(plain.join("box")).unwrap();
    std::fs::copy(home.join("secret.txt.ffenc"), plain.join("box/inner.txt.ffenc")).unwrap();
    // There it is a file like any other: shown with its whole name, given as it is.
    assert!(model::list_dir(&plain, false).iter().any(|e| e.name == "taken.txt.ffenc"));
    assert!(std::fs::read(w.find("plain", "/taken.txt.ffenc").unwrap()).unwrap().starts_with(b"FFENC1"));

    for into in [home.clone(), w.d.join("was")] {
        for from in ["taken.txt.ffenc", "box"] {
            assert!(ops::copy_into(&plain.join(from), &into, &plain).unwrap_err().contains(".ffenc"), "copy {from}");
            assert!(ops::move_into(&plain.join(from), &into).unwrap_err().contains(".ffenc"), "move {from}");
        }
        let left: Vec<_> = model::list_dir(&into, false).into_iter().map(|e| e.name).filter(|n| n != "secret.txt").collect();
        assert!(left.is_empty(), "nothing came in: {left:?}");
    }
    assert!(plain.join("taken.txt.ffenc").exists() && plain.join("box/inner.txt.ffenc").exists());

    // In a zip file: unpacked in the encrypted place it is refused, and nothing of it stays.
    {
        let mut zw = zip::ZipWriter::new(std::fs::File::create(plain.join("pack.zip")).unwrap());
        zw.start_file("ok.txt", zip::write::SimpleFileOptions::default()).unwrap();
        std::io::Write::write_all(&mut zw, b"FINE").unwrap();
        zw.start_file("in/taken.txt.ffenc", zip::write::SimpleFileOptions::default()).unwrap();
        std::io::Write::write_all(&mut zw, &std::fs::read(home.join("secret.txt.ffenc")).unwrap()).unwrap();
        zw.finish().unwrap();
    }
    let zip = ops::copy_into(&plain.join("pack.zip"), &home, &plain).unwrap();
    assert!(ops::unzip(&zip).unwrap_err().contains(".ffenc"));
    assert!(!home.join("pack").exists());
}

#[test]
fn without_a_key_nothing_is_written_readable_into_an_encrypted_place() {
    let w = world("nokey", Keys::none());
    let (home, plain) = (w.home(), w.d.join("plain"));
    std::fs::write(plain.join("in.txt"), "COMING IN").unwrap();
    std::fs::create_dir_all(plain.join("dir")).unwrap();
    std::fs::write(plain.join("dir/in.txt"), "COMING IN").unwrap();
    let why = "FILEFLOP_ENCRYPTION_KEY_FILE";
    assert!(sealed::write(&home.join("a.txt"), b"COMING IN").unwrap_err().contains(why));
    assert!(w.op(&w.home, Op::NewNote { dir: "/".into(), name: "n".into() }).unwrap_err().contains(why));
    assert!(ops::copy_into(&plain.join("in.txt"), &home, &plain).unwrap_err().contains(why));
    assert!(ops::move_into(&plain.join("in.txt"), &home).unwrap_err().contains(why));
    assert!(ops::move_into(&plain.join("dir"), &home).unwrap_err().contains(why));
    assert!(sealed::target(&home.join("upload.bin")).unwrap_err().contains(why));
    assert!(readable_with(&home, "COMING IN").is_empty());
    assert!(model::list_dir(&home, false).is_empty(), "{:?}", model::list_dir(&home, false));
    // What couldn't be moved is still where it was.
    assert!(plain.join("in.txt").exists() && plain.join("dir/in.txt").exists());
}

#[test]
fn zip_files_hold_readable_files_and_are_sealed_themselves() {
    let w = world("zip", key());
    let home = w.home();
    std::fs::create_dir_all(home.join("Box")).unwrap();
    sealed::write(&home.join("Box/one.txt"), b"ONE ONE ONE").unwrap();
    sealed::write(&home.join("two.txt"), b"TWO TWO TWO").unwrap();

    let r = w.op(&w.home, Op::Zip { paths: vec!["/Box".into(), "/two.txt".into()], name: "All".into() }).unwrap();
    assert_eq!(r.select, vec![PathBuf::from("/All.zip")]);
    let zip = home.join("All.zip.ffenc");
    assert!(is_sealed_on_disk(&zip));
    let mut names: Vec<String> = ops::zip_list(&zip, 100).unwrap().into_iter().map(|(n, _, _)| n).collect();
    names.sort();
    assert_eq!(names, ["Box/", "Box/one.txt", "two.txt"]);

    let r = w.op(&w.home, Op::Unzip { path: "/All.zip".into() }).unwrap();
    assert_eq!(r.select, vec![PathBuf::from("/All")]);
    assert!(is_sealed_on_disk(&home.join("All/Box/one.txt.ffenc")));
    assert_eq!(content(&home.join("All/two.txt.ffenc")), "TWO TWO TWO");
    assert!(readable_with(&home, "ONE ONE").is_empty());

    // A zip file sent to someone (a download, a sharing link): readable files under their own names.
    let sent = ops::zip_stream(&[ops::ZipItem { path: home.join("Box"), within: home.clone() }, ops::ZipItem { path: home.join("two.txt.ffenc"), within: home.clone() }], Vec::new(), None).unwrap();
    let mut za = zip::ZipArchive::new(std::io::Cursor::new(sent)).unwrap();
    let mut text = String::new();
    za.by_name("Box/one.txt").unwrap().read_to_string(&mut text).unwrap();
    assert_eq!(text, "ONE ONE ONE");
    assert!(za.by_name("two.txt").is_ok());
}

#[test]
fn the_trash_keeps_a_sealed_file_sealed_and_gives_it_back() {
    let w = world("trash", key());
    let home = w.home();
    sealed::write(&home.join("gone.txt"), b"GOING GOING").unwrap();
    crate::with_meta(&home, |m| m.set_rating("gone.txt", 4));
    w.op(&w.home, Op::Trash { paths: vec!["/gone.txt".into()] }).unwrap();
    assert!(w.find(&w.home, "/gone.txt").is_none());
    let meta = crate::store::Meta::load(&home);
    let item = meta.trash[0].clone();
    assert_eq!((item.name.as_str(), item.from.as_str()), ("gone.txt", "gone.txt"));
    assert!(is_sealed_on_disk(&ops::trash_path(&home, &item)));
    assert!(readable_with(&home, "GOING").is_empty());

    let r = w.op(&w.home, Op::Restore { id: item.id }).unwrap();
    assert_eq!(r.select, vec![PathBuf::from("/gone.txt")]);
    assert_eq!(content(&home.join("gone.txt.ffenc")), "GOING GOING");
    assert_eq!(crate::store::Meta::load(&home).rating("gone.txt"), 4);
}

#[test]
fn of_a_name_that_is_there_twice_the_newer_one_is_the_file() {
    let w = world("pair", key());
    let home = w.home();
    // (Another program, or a stop between writing one kind and removing the other.)
    sealed::write(&home.join("p.txt"), b"SEALED ONE").unwrap();
    std::fs::write(home.join("p.txt"), "READABLE ONE").unwrap();
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(600);
    std::fs::File::options().write(true).open(home.join("p.txt.ffenc")).unwrap().set_modified(old).unwrap();
    let list = model::list_dir(&home, false);
    assert_eq!(list.iter().filter(|e| e.name == "p.txt").count(), 1, "{list:?}");
    assert_eq!(content(&w.find(&w.home, "/p.txt").unwrap()), "READABLE ONE");
    // Written again through Fileflop, it is there once.
    let stored = sealed::write(&home.join("p.txt"), b"WRITTEN AGAIN").unwrap();
    assert!(is_sealed_on_disk(&stored) && !home.join("p.txt").exists());
    assert_eq!(content(&w.find(&w.home, "/p.txt").unwrap()), "WRITTEN AGAIN");
}

#[test]
fn an_upload_written_in_scratch_space_is_put_in_place_sealed() {
    let w = world("upload", key());
    let home = w.home();
    let like = sealed::target(&home.join("photo.bin")).unwrap();
    let tmp = w.d.join("scratch-upload");
    let mut f = sealed::create(&tmp, &like).unwrap();
    std::io::Write::write_all(&mut f, &vec![b'U'; 200_000]).unwrap();
    f.finish().unwrap();
    assert!(is_sealed_on_disk(&tmp), "sealed as it arrives, before it is in place");
    let made = ops::place_written(&tmp, &home, "photo.bin").unwrap();
    assert_eq!(made, home.join("photo.bin.ffenc"));
    assert_eq!(model::Entry::from_path(&made).unwrap().size, 200_000);
    // A second one of the same name gets a free name.
    let mut f = sealed::create(&tmp, &like).unwrap();
    std::io::Write::write_all(&mut f, b"again").unwrap();
    f.finish().unwrap();
    assert_eq!(ops::place_written(&tmp, &home, "photo.bin").unwrap(), home.join("photo (2).bin.ffenc"));
}

#[test]
fn a_sealed_picture_is_drawn_and_no_picture_of_it_is_kept() {
    let w = world("picture", key());
    let home = w.home();
    let mut png = std::io::Cursor::new(Vec::new());
    image::RgbaImage::from_pixel(40, 20, image::Rgba([200, 30, 30, 255])).write_to(&mut png, image::ImageFormat::Png).unwrap();
    let stored = sealed::write(&home.join("red.png"), &png.into_inner()).unwrap();
    assert_eq!(crate::thumbs::dimensions(&stored), Some((40, 20)));
    let cache = w.d.join("cache");
    let helpers = crate::thumbs::Helpers::default();
    let made = crate::thumbs::png(&stored, model::Kind::Image, 16, &helpers, Some(&cache)).expect("a picture");
    assert_eq!(image::load_from_memory(&made).unwrap().width(), 16);
    // (This server opens the file, but has no key of its own to seal what it keeps: no picture is kept.)
    assert!(std::fs::read_dir(&cache).map(|d| d.count()).unwrap_or(0) == 0, "kept readable");
}

#[test]
fn files_that_were_there_are_sealed_in_place_the_trash_too() {
    let w = world("tree", key());
    let home = w.home();
    std::fs::create_dir_all(home.join("Docs")).unwrap();
    std::fs::write(home.join("Docs/old.txt"), "FROM BEFORE").unwrap();
    std::fs::write(home.join("top.txt"), "FROM BEFORE").unwrap();
    sealed::write(&home.join("new.txt"), b"ALREADY").unwrap();
    w.op(&w.home, Op::Trash { paths: vec!["/top.txt".into()] }).unwrap();
    assert_eq!(readable_with(&home, "FROM BEFORE").len(), 2);
    assert_eq!(sealed::seal_tree(&home).unwrap(), 2);
    assert!(readable_with(&home, "FROM BEFORE").is_empty());
    assert_eq!(content(&w.find(&w.home, "/Docs/old.txt").unwrap()), "FROM BEFORE");
    // What Fileflop keeps about the files is still read (it is not sealed by this).
    let id = crate::store::Meta::load(&home).trash[0].id.clone();
    w.op(&w.home, Op::Restore { id }).unwrap();
    assert_eq!(content(&home.join("top.txt.ffenc")), "FROM BEFORE");
    // Where nothing is encrypted, nothing is touched.
    std::fs::write(w.d.join("plain/stay.txt"), "STAYS").unwrap();
    assert_eq!(sealed::seal_tree(&w.d.join("plain")).unwrap(), 0);
}

/// What Fileflop keeps itself (step 3): with a key nothing of it is readable in the data folder, and without
/// the key it is neither read as empty and written over, nor taken for a server nobody has an account on.
#[test]
fn what_fileflop_keeps_itself_is_sealed_and_never_written_over_unopened() {
    let d = std::env::temp_dir().join(format!("fileflop-test-{}-sealed-own", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    let d = d.canonicalize().unwrap();
    crate::store::TEST_ROOT.with(|r| *r.borrow_mut() = Some(d.clone()));
    fileflop_shared::meta::set_own_io(fileflop_shared::meta::OwnIo { read: |p| sealed::own_text(p), write: |p, text| sealed::own_write(p, text.as_bytes()).is_ok() });
    sealed::set_keys(key());
    const MARK: &str = "MARMALADE-ZEPPELIN";

    // Accounts (a mount's password among them), a person's choices and download password.
    let mut a = Accounts::default();
    let alice = a.add_user("alice", MARK, None, Role::Admin, None, &crate::store::homes_dir()).unwrap();
    std::fs::create_dir_all(&alice.home).unwrap();
    a.save().unwrap();
    crate::store::set_zip_password(&alice.id, Some(MARK)).unwrap();
    crate::store::save_prefs(&alice.id, &Default::default()).unwrap();
    // Notes about files, a pad with a version, a kept small picture.
    crate::with_meta(&alice.home, |m| m.set_rating(&format!("{MARK}.txt"), 3));
    let pads = crate::pads::Pads::default();
    let pad = pads.create(&alice.id, MARK, &format!("a pad about {MARK}")).unwrap_or_else(|_| panic!("pad"));
    let mut png = std::io::Cursor::new(Vec::new());
    image::RgbaImage::from_pixel(40, 20, image::Rgba([1, 2, 3, 255])).write_to(&mut png, image::ImageFormat::Png).unwrap();
    std::fs::write(alice.home.join("p.png"), png.into_inner()).unwrap();
    let cache = crate::store::cache_path().unwrap();
    std::fs::create_dir_all(&cache).unwrap();
    let first = crate::thumbs::png(&alice.home.join("p.png"), model::Kind::Image, 16, &Default::default(), Some(&cache)).unwrap();
    let kept: Vec<_> = std::fs::read_dir(&cache).unwrap().flatten().map(|e| e.path()).collect();
    assert_eq!(kept.len(), 1);
    assert!(is_sealed_on_disk(&kept[0]), "the kept picture");
    assert_eq!(crate::thumbs::png(&alice.home.join("p.png"), model::Kind::Image, 16, &Default::default(), Some(&cache)).unwrap(), first, "read back from the kept one");

    assert!(readable_with(&d, MARK).is_empty(), "{:?}", readable_with(&d, MARK));
    // All of it is read back.
    assert_eq!(Accounts::load_checked().unwrap().users[0].display, MARK);
    assert_eq!(crate::store::zip_password(&alice.id).as_deref(), Some(MARK));
    assert_eq!(crate::store::Meta::load(&alice.home).rating(&format!("{MARK}.txt")), 3);
    assert_eq!(crate::pads::Pads::default().info_of(&alice.id, &pad.id).map(|p| p.title), Some(MARK.to_string()));

    // The server started without its key: the accounts are said to be unreadable (not "nobody yet"), the
    // notes look empty, and saving them doesn't write over what is there.
    sealed::set_keys(Keys::none());
    assert!(Accounts::load_checked().unwrap_err().contains("FILEFLOP_ENCRYPTION_KEY_FILE"));
    assert_eq!(crate::store::Meta::load(&alice.home).rating(&format!("{MARK}.txt")), 0);
    crate::with_meta(&alice.home, |m| m.set_rating("other.txt", 5));
    assert!(Accounts::default().save().is_err());
    sealed::set_keys(key());
    assert_eq!(crate::store::Meta::load(&alice.home).rating(&format!("{MARK}.txt")), 3, "still there with the key back");
    assert_eq!(Accounts::load_checked().unwrap().users.len(), 1);

    // Without the key nothing goes to the trash either: where it went couldn't be noted.
    sealed::set_keys(Keys::none());
    std::fs::write(alice.home.join("t.txt"), "T").unwrap();
    let mut blank = crate::store::Meta::default();
    assert!(ops::trash(&alice.home, &mut blank, &alice.home.join("t.txt")).unwrap_err().contains("can't be opened"));
    assert!(alice.home.join("t.txt").exists());

    // A server that gets a key later seals what it kept readable until then, at that start.
    let riley_home = alice.home.with_file_name("late-home");
    std::fs::create_dir_all(riley_home.join(".fileflop")).unwrap();
    std::fs::write(riley_home.join(".fileflop/meta.json"), format!("{{\"ratings\":{{\"{MARK}\":1}}}}")).unwrap();
    let late_pad = crate::store::pads_dir().join("late");
    std::fs::create_dir_all(&late_pad).unwrap();
    std::fs::write(late_pad.join("text.txt"), MARK).unwrap();
    assert_eq!(sealed::seal_own(&[riley_home.join(".fileflop/meta.json")], &[crate::store::pads_dir()]), 0, "not without a key");
    sealed::set_keys(key());
    assert_eq!(sealed::seal_own(&[riley_home.join(".fileflop/meta.json"), riley_home.join("not-there.json")], &[crate::store::pads_dir()]), 2);
    assert!(readable_with(&d, MARK).is_empty(), "{:?}", readable_with(&d, MARK));
    assert_eq!(sealed::own_text(&late_pad.join("text.txt")).as_deref(), Some(MARK));
    assert_eq!(sealed::seal_own(&[], &[crate::store::pads_dir()]), 0, "once");

    // No key at all, from the start: everything is kept readable, as before.
    sealed::set_keys(Keys::none());
    let riley = alice.home.with_file_name("riley-home");
    std::fs::create_dir_all(&riley).unwrap();
    crate::with_meta(&riley, |m| m.set_rating("plain.txt", 2));
    assert!(std::fs::read_to_string(riley.join(".fileflop/meta.json")).unwrap().contains("plain.txt"));

    crate::store::TEST_ROOT.with(|r| *r.borrow_mut() = None);
    let _ = std::fs::remove_dir_all(&d);
}
