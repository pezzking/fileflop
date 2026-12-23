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
    a.sections.push(Section { id: "plain".into(), name: "Plain".into(), folder: d.join("plain"), encrypt: false, sealed: false, writable: true, everyone: true, groups: Vec::new(), quota_mb: 0 });
    a.sections.push(Section { id: "was".into(), name: "Was".into(), folder: d.join("was"), encrypt: false, sealed: true, writable: true, everyone: true, groups: Vec::new(), quota_mb: 0 });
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
fn listing_keeps_the_newer_of_each_pair_and_unpaired_files() {
    let w = world("listing-pairs", key());
    let home = w.home();
    for name in ["one.txt", "two.txt", "three.txt"] {
        let path = home.join(name);
        let encrypted = sealed::write(&path, b"text").unwrap();
        if name != "three.txt" {
            std::fs::write(&path, b"plain").unwrap();
            let older = if name == "one.txt" { path } else { encrypted };
            std::fs::File::open(older).unwrap().set_modified(std::time::UNIX_EPOCH).unwrap();
        }
    }
    let mut paths: Vec<_> = model::list_dir(&home, false).into_iter().map(|e| e.path).collect();
    paths.sort();
    assert_eq!(paths, [home.join("one.txt.ffenc"), home.join("three.txt.ffenc"), home.join("two.txt")]);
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

    let r = w.op(&w.home, Op::Unzip { path: "/All.zip".into(), password: None }).unwrap();
    assert_eq!(r.select, vec![PathBuf::from("/All")]);
    assert!(is_sealed_on_disk(&home.join("All/Box/one.txt.ffenc")));
    assert_eq!(content(&home.join("All/two.txt.ffenc")), "TWO TWO TWO");
    assert!(readable_with(&home, "ONE ONE").is_empty());

    // A zip file sent to someone (a download, a sharing link): readable files under their own names.
    let sent = ops::zip_stream(&[ops::ZipItem { path: home.join("Box"), within: home.clone(), hidden: true }, ops::ZipItem { path: home.join("two.txt.ffenc"), within: home.clone(), hidden: true }], Vec::new(), None).unwrap();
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
    crate::with_meta(&home, |m| m.set_rating("gone.txt", 4)).unwrap();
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
    let made = crate::thumbs::small_picture(&stored, model::Kind::Image, 16, &helpers, Some(&cache)).ok().expect("a picture");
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
    fileflop_shared::meta::set_own_io(fileflop_shared::meta::OwnIo { read: sealed::own_text_checked, write: |p, text| sealed::own_write(p, text.as_bytes()) });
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
    crate::with_meta(&alice.home, |m| m.set_rating(&format!("{MARK}.txt"), 3)).unwrap();
    let pads = crate::pads::Pads::default();
    let pad = pads.create(&alice.id, MARK, &format!("a pad about {MARK}")).unwrap_or_else(|_| panic!("pad"));
    let mut png = std::io::Cursor::new(Vec::new());
    image::RgbaImage::from_pixel(40, 20, image::Rgba([1, 2, 3, 255])).write_to(&mut png, image::ImageFormat::Png).unwrap();
    std::fs::write(alice.home.join("p.png"), png.into_inner()).unwrap();
    let cache = crate::store::cache_path().unwrap();
    std::fs::create_dir_all(&cache).unwrap();
    let first = crate::thumbs::small_picture(&alice.home.join("p.png"), model::Kind::Image, 16, &Default::default(), Some(&cache)).unwrap();
    let kept: Vec<_> = std::fs::read_dir(&cache).unwrap().flatten().map(|e| e.path()).collect();
    assert_eq!(kept.len(), 1);
    assert!(is_sealed_on_disk(&kept[0]), "the kept picture");
    assert_eq!(crate::thumbs::small_picture(&alice.home.join("p.png"), model::Kind::Image, 16, &Default::default(), Some(&cache)).unwrap(), first, "read back from the kept one");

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
    assert!(crate::with_meta(&alice.home, |m| m.set_rating("other.txt", 5)).is_err(), "refused: they can't be read");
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
    crate::with_meta(&riley, |m| m.set_rating("plain.txt", 2)).unwrap();
    assert!(std::fs::read_to_string(riley.join(".fileflop/meta.json")).unwrap().contains("plain.txt"));

    crate::store::TEST_ROOT.with(|r| *r.borrow_mut() = None);
    let _ = std::fs::remove_dir_all(&d);
}

// ───────────────────────── what is already there, and a new key (convert.rs) ─────────────────────────

/// A server of its own in a scratch data folder: alice, whose files are encrypted, and a section "Archive"
/// in a folder outside Fileflop's own storage, not encrypted.
fn server(tag: &str) -> (PathBuf, App, User) {
    let d = std::env::temp_dir().join(format!("fileflop-test-{}-convert-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join("data")).unwrap();
    let d = d.canonicalize().unwrap();
    crate::store::TEST_ROOT.with(|r| *r.borrow_mut() = Some(d.join("data")));
    fileflop_shared::meta::set_own_io(fileflop_shared::meta::OwnIo { read: sealed::own_text_checked, write: |p, text| sealed::own_write(p, text.as_bytes()) });
    sealed::set_keys(key());
    let mut a = Accounts::default();
    let alice = a.add_user("alice", "Alice", None, Role::Admin, None, &crate::store::homes_dir()).unwrap();
    std::fs::create_dir_all(&alice.home).unwrap();
    std::fs::create_dir_all(d.join("archive/sub")).unwrap();
    a.sections.push(Section { id: "arch".into(), name: "Archive".into(), folder: d.join("archive"), encrypt: false, sealed: false, writable: true, everyone: true, groups: Vec::new(), quota_mb: 0 });
    (a.encrypt_own, a.sealed_own) = (true, true);
    a.save().unwrap();
    let app = App {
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
    };
    (d, app, alice)
}

fn end_server(d: &Path) {
    model::set_sealed_roots(sealed::owner(), Vec::new());
    crate::store::TEST_ROOT.with(|r| *r.borrow_mut() = None);
    let _ = std::fs::remove_dir_all(d);
}

fn ask(app: &App, op: fileflop_shared::encryption::EncOp) -> Result<(), u16> {
    let r = crate::convert::admin(app, &op).map_err(|a| a.status_code().0);
    crate::convert::catch_up(app);
    r
}

fn long_ago(path: &Path) -> std::time::SystemTime {
    let at = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_500_000_000);
    std::fs::File::options().write(true).open(path).unwrap().set_modified(at).unwrap();
    at
}

fn changed_at(path: &Path) -> std::time::SystemTime {
    std::fs::metadata(path).unwrap().modified().unwrap()
}

#[test]
fn a_new_key_takes_over_every_file_and_the_key_of_before_is_needed_until_then() {
    use fileflop_shared::encryption::EncOp;
    let (d, app, alice) = server("newkey");
    let home = alice.home.canonicalize().unwrap();
    std::fs::create_dir_all(home.join("deep")).unwrap();
    let big = "many words ".repeat(20_000);
    let a = sealed::write(&home.join("a.txt"), b"first").unwrap();
    let b = sealed::write(&home.join("deep/b.txt"), big.as_bytes()).unwrap();
    crate::with_meta(&home, |m| m.set_rating("a.txt", 4)).unwrap();
    let at = long_ago(&b);
    let before = std::fs::read(&b).unwrap();

    // The key changes: the new one, and the one of before as an earlier key (as a start notes it).
    let new = || Key::from_bytes([9u8; 32]);
    let sealed::Standing::NoKey(mark) = sealed::standing(&a, &Keys::of(new())) else { panic!("the new key opens nothing yet") };
    let config = crate::store::config_dir();
    std::fs::write(config.join("encryption.json"), serde_json::json!({ "key": "new", "earlier": [sealed::mark_text(&mark)] }).to_string()).unwrap();
    sealed::set_keys(Keys::changed(new(), Key::from_bytes([7u8; 32])));
    assert_eq!(content(&a), "first", "still opened with the key of before");

    // A place that can't be reached: the work is done, but nobody is told the key of before can go.
    app.accounts.lock().unwrap().sections.push(Section { id: "gone".into(), name: "Gone".into(), folder: d.join("not-there"), encrypt: true, sealed: true, writable: true, everyone: true, groups: Vec::new(), quota_mb: 0 });
    assert_eq!(ask(&app, EncOp::NewKey), Ok(()));
    let i = crate::convert::info(&app);
    assert!(i.said.starts_with("4 files moved"), "{}", i.said);
    assert!(i.earlier_needed && !i.earlier_missing && i.earlier_given && i.job.is_none());
    assert_eq!(i.places[0].counts.map(|c| (c.encrypted, c.earlier, c.stuck)), Some((2, 0, 0)));
    // Each person's own files are shown inside the place they are in.
    assert_eq!(i.places[0].parts.iter().map(|p| (p.name.as_str(), p.kind.as_str(), p.counts.map(|c| c.encrypted))).collect::<Vec<_>>(), vec![("Alice", "My files", Some(2))]);
    assert!(i.places.iter().any(|p| p.name == "Gone" && p.away && p.counts.is_none()));
    app.accounts.lock().unwrap().sections.retain(|s| s.id != "gone");
    assert_eq!(ask(&app, EncOp::Check), Ok(()));
    let i = crate::convert::info(&app);
    assert!(!i.earlier_needed, "everything was looked at and nothing needs it");
    assert_eq!(i.own.map(|c| (c.earlier, c.stuck, c.readable)), Some((0, 0, 0)));

    assert!(i.earlier_clear);
    // A file of the key of before comes back (from a backup): the next check notes that key as needed again.
    let back = home.join("back.txt.ffenc");
    std::fs::write(&back, &before).unwrap();
    assert_eq!(ask(&app, EncOp::Check), Ok(()));
    let i = crate::convert::info(&app);
    assert!(i.earlier_needed && !i.earlier_clear && !i.earlier_missing, "needed again");
    assert_eq!(i.places[0].counts.map(|c| c.earlier), Some(1));
    std::fs::remove_file(&back).unwrap();
    assert_eq!(ask(&app, EncOp::Check), Ok(()));
    assert!(crate::convert::info(&app).earlier_clear);

    // Only the first bytes were written again; the date stayed; the new key alone opens everything.
    let after = std::fs::read(&b).unwrap();
    assert_eq!(after.len(), before.len());
    assert_eq!(after[80..], before[80..]);
    assert_ne!(after[..80], before[..80]);
    assert_eq!(changed_at(&b), at);
    sealed::set_keys(Keys::of(new()));
    assert_eq!(content(&b), big);
    assert_eq!(content(&a), "first");
    assert_eq!(crate::store::Meta::load(&home).rating("a.txt"), 4);
    assert_eq!(Accounts::load_checked().unwrap().users.len(), 1);
    assert_eq!(ask(&app, EncOp::NewKey), Ok(()));
    assert!(crate::convert::info(&app).said.starts_with("0 files moved"));
    // The key of before alone opens none of it any more.
    assert!(matches!(sealed::standing(&b, &key()), sealed::Standing::NoKey(_)));
    end_server(&d);
}

#[test]
fn what_is_in_a_place_is_encrypted_and_decrypted_file_by_file() {
    use fileflop_shared::encryption::EncOp;
    let (d, app, _alice) = server("turn");
    let arch = d.join("archive");
    std::fs::write(arch.join("x.txt"), "X in the archive").unwrap();
    std::fs::write(arch.join("sub/y.txt"), "Y ".repeat(100_000)).unwrap();
    std::fs::create_dir_all(arch.join(".fileflop/trash")).unwrap();
    std::fs::write(arch.join(".fileflop/trash/t.txt"), "thrown away").unwrap();
    // A file with the ending that Fileflop didn't encrypt, a leftover of a run that was killed.
    std::fs::write(arch.join("old.ffenc"), "not ours").unwrap();
    std::fs::write(arch.join(".fileflop-saving-convert-c1"), "half").unwrap();
    let at = long_ago(&arch.join("x.txt"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(arch.join("x.txt"), std::fs::Permissions::from_mode(0o600)).unwrap();
    }
    let place = || EncOp::Encrypt { place: "s:arch".into() };

    assert_eq!(ask(&app, place()), Err(400), "not while new files aren't encrypted there");
    assert_eq!(ask(&app, EncOp::Check), Ok(()));
    let found = |app: &App| crate::convert::info(app).places.into_iter().find(|p| p.id == "s:arch").unwrap();
    assert_eq!(found(&app).counts.map(|c| (c.readable, c.encrypted, c.stuck)), Some((4, 0, 0)));
    let switch = |on: bool| {
        let mut a = app.accounts.lock().unwrap();
        let s = a.sections.iter_mut().find(|s| s.id == "arch").unwrap();
        (s.encrypt, s.sealed) = (on, true);
        a.save().unwrap();
    };
    switch(true);
    // A name that is there in both kinds is left as it is (the next save settles it).
    std::fs::write(arch.join("z.txt"), "older").unwrap();
    sealed::write(&arch.join("z.txt"), b"newer").map(|_| ()).unwrap_or(());
    std::fs::write(arch.join("z.txt"), "older").unwrap();

    // One piece of work at a time.
    assert!(crate::convert::admin(&app, &place()).is_ok());
    assert_eq!(crate::convert::admin(&app, &EncOp::Check).map_err(|a| a.status_code().0), Err(409));
    crate::convert::catch_up(&app);
    let p = found(&app);
    assert_eq!(p.counts.map(|c| (c.readable, c.encrypted, c.stuck)), Some((1, 4, 1)), "{}", crate::convert::info(&app).said);
    assert_eq!(p.stuck, vec!["old".to_string()]);
    assert!(!arch.join("x.txt").exists() && is_sealed_on_disk(&arch.join("x.txt.ffenc")) && is_sealed_on_disk(&arch.join("sub/y.txt.ffenc")) && is_sealed_on_disk(&arch.join(".fileflop/trash/t.txt.ffenc")));
    assert_eq!(content(&arch.join("x.txt.ffenc")), "X in the archive");
    assert_eq!(changed_at(&arch.join("x.txt.ffenc")), at);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(arch.join("x.txt.ffenc")).unwrap().permissions().mode() & 0o777, 0o600, "as closed to others as it was");
    }
    assert!(!arch.join(".fileflop-saving-convert-c1").exists());
    assert!(readable_with(&arch, "X in the archive").is_empty());
    assert!(crate::convert::info(&app).said.starts_with("3 files encrypted in \"Archive\"."), "{}", crate::convert::info(&app).said);

    // Back: only where new files aren't encrypted any more. The place stays one with encrypted files while
    // one is left that can't be opened.
    assert_eq!(ask(&app, EncOp::Decrypt { place: "s:arch".into() }), Err(400));
    switch(false);
    assert_eq!(ask(&app, EncOp::Decrypt { place: "s:arch".into() }), Ok(()));
    assert_eq!(std::fs::read_to_string(arch.join("x.txt")).unwrap(), "X in the archive");
    assert_eq!(changed_at(&arch.join("x.txt")), at);
    assert_eq!(std::fs::read_to_string(arch.join(".fileflop/trash/t.txt")).unwrap(), "thrown away");
    assert!(arch.join("z.txt.ffenc").exists() && arch.join("old.ffenc").exists(), "left: a readable one is there, and one can't be opened");
    assert!(app.accounts.lock().unwrap().sections[0].sealed);
    std::fs::remove_file(arch.join("old.ffenc")).unwrap();
    std::fs::remove_file(arch.join("z.txt")).unwrap();
    assert_eq!(ask(&app, EncOp::Decrypt { place: "s:arch".into() }), Ok(()));
    assert_eq!(std::fs::read_to_string(arch.join("z.txt")).unwrap(), "newer");
    assert!(!app.accounts.lock().unwrap().sections[0].sealed, "an ordinary place again");
    assert!(std::fs::read_dir(&arch).unwrap().flatten().all(|e| !e.file_name().to_string_lossy().ends_with(".ffenc")));
    end_server(&d);
}

#[test]
fn a_place_that_held_encrypted_files_is_remembered_when_its_switch_goes() {
    let section = |sealed: bool| Section { id: "env1".into(), name: "Team".into(), folder: PathBuf::from("/nowhere/team"), encrypt: sealed, sealed, writable: true, everyone: true, groups: Vec::new(), quota_mb: 0 };
    // A start with the switch on: noted, to be saved.
    let mut a = Accounts::default();
    a.sections.push(section(true));
    assert!(a.remember_sealed());
    assert_eq!(a.sealed_places, vec!["env1".to_string()]);
    assert!(!a.remember_sealed(), "once");
    // The next start, the environment sets the place without the switch: its encrypted files are still opened.
    a.sections = vec![section(false)];
    assert!(!a.remember_sealed());
    assert!(a.sections[0].sealed && !a.sections[0].encrypt);
    // A place nothing is known of stays an ordinary one.
    a.sections.push(Section { id: "other".into(), ..section(false) });
    a.remember_sealed();
    assert!(!a.sections[1].sealed);
}

#[test]
fn a_place_is_switched_on_and_off_from_the_page_unless_the_environment_says() {
    use fileflop_shared::encryption::EncOp;
    let (d, app, _alice) = server("switch");
    let arch = d.join("archive");
    std::fs::write(arch.join("before.txt"), "was there before").unwrap();
    let place = |app: &App, id: &str| crate::convert::info(app).places.into_iter().find(|p| p.id == id).unwrap();
    let switch = |id: &str, on: bool| EncOp::Switch { place: id.into(), on };

    // On: the place encrypts from now on, and what was there is encrypted too.
    assert!(!place(&app, "s:arch").encrypt);
    assert_eq!(ask(&app, switch("s:arch", true)), Ok(()));
    assert!(place(&app, "s:arch").encrypt);
    assert!(is_sealed_on_disk(&arch.join("before.txt.ffenc")) && !arch.join("before.txt").exists());
    // It is written with the accounts: the next start knows it.
    let again = Accounts::load_checked().unwrap();
    assert_eq!(again.sections.iter().find(|s| s.id == "arch").map(|s| (s.encrypt, s.sealed)), Some((true, true)));

    // Off: nothing new is encrypted, and what was encrypted is readable again: an ordinary place.
    assert_eq!(ask(&app, switch("s:arch", false)), Ok(()));
    let p = place(&app, "s:arch");
    assert!(!p.encrypt && !p.was);
    assert_eq!(std::fs::read_to_string(arch.join("before.txt")).unwrap(), "was there before");
    assert!(!arch.join("before.txt.ffenc").exists());
    assert!(!app.accounts.lock().unwrap().sections[0].sealed);

    // Fileflop's own storage has the same switch, kept over a start when the environment says nothing.
    assert_eq!(ask(&app, switch("own", false)), Ok(()));
    let mut again = Accounts::load_checked().unwrap();
    assert_eq!(crate::env::encrypt_own(&mut again, &crate::env::Env::of(&[])).map(|_| (again.encrypt_own, again.sealed_own, again.own_from_env)), Ok((false, false, false)), "decrypted: ordinary again");
    assert_eq!(ask(&app, switch("own", true)), Ok(()));
    let mut again = Accounts::load_checked().unwrap();
    assert_eq!(crate::env::encrypt_own(&mut again, &crate::env::Env::of(&[])).map(|_| again.encrypt_own), Ok(true));

    // What the environment set can't be changed here, and the page is told why.
    app.accounts.lock().unwrap().own_from_env = true;
    assert_eq!(place(&app, "own").locked, "Set by the environment: FILEFLOP_ENCRYPT_FILES");
    assert_eq!(ask(&app, switch("own", false)), Err(400));
    assert!(app.accounts.lock().unwrap().encrypt_own);
    // Nor a place that isn't there, nor switching on without a key.
    assert_eq!(ask(&app, switch("s:nothing", true)), Err(400));
    sealed::set_keys(Keys::default());
    assert_eq!(ask(&app, switch("s:arch", true)), Err(400));
    sealed::set_keys(key());
    end_server(&d);
}

#[test]
fn a_place_of_the_environment_is_switched_on_the_page_unless_the_environment_says_and_what_is_inside_goes_with_it() {
    use crate::env::{apply, Env};
    use fileflop_shared::encryption::EncOp;
    let (d, app, _alice) = server("around");
    let share = d.join("share");
    std::fs::create_dir_all(share.join("team")).unwrap();
    let folder = share.to_string_lossy().to_string();
    let mount = |extra: &[(&'static str, &'static str)]| {
        let mut v = vec![("FILEFLOP_MOUNT_1_NAME", "Share"), ("FILEFLOP_MOUNT_1_KIND", "folder"), ("FILEFLOP_MOUNT_1_FOLDER", folder.as_str())];
        v.extend_from_slice(extra);
        Env::of(&v)
    };
    let id = {
        let mut a = app.accounts.lock().unwrap();
        apply(&mut a, &mount(&[]));
        a.sections.push(Section { id: "team".into(), name: "Team".into(), folder: share.join("team"), encrypt: false, sealed: false, writable: true, everyone: true, groups: Vec::new(), quota_mb: 0 });
        a.mounts.iter().find(|m| m.name == "Share").expect("the mount is made").id.clone()
    };
    let place = |app: &App, id: &str| crate::convert::info(app).places.into_iter().find(|p| p.id == id).unwrap();
    let mid = format!("m:{id}");
    // The environment made it but says nothing of encryption: the page has the switch.
    assert_eq!(place(&app, &mid).locked, "");
    let team = place(&app, "s:team");
    assert_eq!((team.inside.as_str(), team.by.as_str(), team.encrypt), ("Share", "", false));
    std::fs::write(share.join("top.txt"), "at the top").unwrap();
    std::fs::write(share.join("team/old.txt"), "the team's old file").unwrap();
    assert_eq!(ask(&app, EncOp::Switch { place: mid.clone(), on: true }), Ok(()));
    assert!(place(&app, &mid).encrypt);
    // What was there is encrypted, in the section inside it too.
    assert!(is_sealed_on_disk(&share.join("top.txt.ffenc")) && is_sealed_on_disk(&share.join("team/old.txt.ffenc")));
    // What is inside it is encrypted with it, and has no switch of its own meanwhile.
    let team = place(&app, "s:team");
    assert_eq!((team.by.as_str(), team.encrypt), ("Share", true));
    assert_eq!(ask(&app, EncOp::Switch { place: "s:team".into(), on: false }), Err(400));
    std::fs::write(share.join("team/plan.txt"), "the team's plan").unwrap();
    assert_eq!(ask(&app, EncOp::Encrypt { place: "s:team".into() }), Ok(()));
    assert!(is_sealed_on_disk(&share.join("team/plan.txt.ffenc")));
    // The next start: the environment makes the mount anew, the page's switch comes back.
    let mut again = Accounts::load_checked().unwrap();
    apply(&mut again, &mount(&[]));
    assert!(!again.mounts.iter().find(|m| m.id == id).unwrap().encrypt);
    again.page_switches();
    assert_eq!(again.mounts.iter().find(|m| m.id == id).map(|m| (m.encrypt, m.sealed)), Some((true, true)));
    // The environment says it itself: that wins, and the page can't change it.
    let mut said = Accounts::load_checked().unwrap();
    apply(&mut said, &mount(&[("FILEFLOP_MOUNT_1_ENCRYPT", "0")]));
    said.page_switches();
    assert!(!said.mounts.iter().find(|m| m.id == id).unwrap().encrypt);
    *app.accounts.lock().unwrap() = said;
    assert_eq!(place(&app, &mid).locked, "Set by the environment: FILEFLOP_MOUNT_1_ENCRYPT");
    assert_eq!(ask(&app, EncOp::Switch { place: mid.clone(), on: true }), Err(400));
    // Switched off on the page: forgotten for the next start.
    let mut a = Accounts::load_checked().unwrap();
    apply(&mut a, &mount(&[]));
    a.page_switches();
    *app.accounts.lock().unwrap() = a;
    assert_eq!(ask(&app, EncOp::Switch { place: mid.clone(), on: false }), Ok(()));
    assert!(app.accounts.lock().unwrap().encrypt_places.is_empty());
    // And everything in it is readable again, the section's files too.
    assert_eq!(std::fs::read_to_string(share.join("top.txt")).unwrap(), "at the top");
    assert_eq!(std::fs::read_to_string(share.join("team/old.txt")).unwrap(), "the team's old file");
    assert_eq!(std::fs::read_to_string(share.join("team/plan.txt")).unwrap(), "the team's plan");
    assert!(!share.join("top.txt.ffenc").exists() && !share.join("team/old.txt.ffenc").exists());
    end_server(&d);
}

#[test]
fn users_have_one_switch_wherever_their_folders_are() {
    use fileflop_shared::encryption::EncOp;
    let (d, app, _alice) = server("users");
    let share = d.join("share");
    std::fs::create_dir_all(share.join("bob")).unwrap();
    let alice_home = {
        let mut a = app.accounts.lock().unwrap();
        (a.encrypt_own, a.sealed_own) = (false, false);
        a.mounts.push(serde_json::from_value(serde_json::json!({ "id": "share", "name": "Share", "folder": share, "kind": "Folder", "writable": true, "everyone": true })).unwrap());
        a.add_user("bob", "Bob", None, Role::Member, Some(share.join("bob")), &crate::store::homes_dir()).unwrap();
        a.save().unwrap();
        a.users[0].home.clone()
    };
    let place = |id: &str| crate::convert::info(&app).places.into_iter().find(|p| p.id == id).unwrap();
    let switch = |id: &str, on: bool| EncOp::Switch { place: id.into(), on };
    let bob = share.join("bob");
    std::fs::write(alice_home.join("a.txt"), "alice's").unwrap();
    std::fs::write(bob.join("b.txt"), "bob's").unwrap();
    std::fs::write(share.join("loose.txt"), "nobody's").unwrap();

    // It is there on its own, first, with everyone in it, and off.
    let first = crate::convert::info(&app).places.remove(0);
    assert_eq!((first.id.as_str(), first.name.as_str(), first.encrypt, first.was, first.by.as_str()), ("users", "Users", false, false, ""));
    assert_eq!(first.parts.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["Alice", "Bob"]);

    // On: everyone's files, in both storages, and nothing else.
    assert_eq!(ask(&app, switch("users", true)), Ok(()));
    assert!(is_sealed_on_disk(&alice_home.join("a.txt.ffenc")) && is_sealed_on_disk(&bob.join("b.txt.ffenc")));
    assert_eq!(std::fs::read_to_string(share.join("loose.txt")).unwrap(), "nobody's");
    assert_eq!((model::sealing_of(&bob.join("new.txt")), model::sealing_of(&share.join("new.txt"))), (Some(true), None));
    assert!(place("users").encrypt && !place("m:share").encrypt);
    let again = Accounts::load_checked().unwrap();
    assert!(again.encrypt_users && again.sealed_users);
    assert_eq!(ask(&app, EncOp::Check), Ok(()));
    assert_eq!((place("users").counts.unwrap().encrypted, place("m:share").counts.unwrap().readable), (2, 1));

    // The storage on and off again around them: their own switch holds.
    assert_eq!(ask(&app, switch("m:share", true)), Ok(()));
    assert!(is_sealed_on_disk(&share.join("loose.txt.ffenc")));
    app.accounts.lock().unwrap().encrypt_users = false;
    let users = place("users");
    assert_eq!((users.encrypt, users.by.as_str()), (false, ""));
    assert_eq!(users.parts.iter().map(|p| p.by.as_str()).collect::<Vec<_>>(), ["", "Share"], "who is encrypted with the storage is told");
    app.accounts.lock().unwrap().encrypt_users = true;
    assert_eq!(ask(&app, switch("m:share", false)), Ok(()));
    assert!(share.join("loose.txt").is_file() && is_sealed_on_disk(&bob.join("b.txt.ffenc")));

    // Bob is removed, his files stay: they are still known, and made readable with everyone's.
    let bob_id = app.accounts.lock().unwrap().users[1].id.clone();
    {
        let mut a = app.accounts.lock().unwrap();
        a.remove_user(&bob_id).unwrap();
        a.save().unwrap();
    }
    assert_eq!(model::shown_name(&bob.join("b.txt.ffenc")), "b.txt");
    assert_eq!(ask(&app, switch("users", false)), Ok(()));
    assert_eq!(std::fs::read_to_string(alice_home.join("a.txt")).unwrap(), "alice's");
    assert_eq!(std::fs::read_to_string(bob.join("b.txt")).unwrap(), "bob's");
    let a = app.accounts.lock().unwrap();
    assert!(!a.encrypt_users && !a.sealed_users && a.left_homes.is_empty());
    drop(a);
    end_server(&d);
}

#[test]
fn a_storage_that_is_switched_on_takes_the_users_in_it_along() {
    use fileflop_shared::encryption::EncOp;
    let (d, app, _alice) = server("users-along");
    let share = d.join("share");
    std::fs::create_dir_all(share.join("bob")).unwrap();
    {
        let mut a = app.accounts.lock().unwrap();
        (a.encrypt_own, a.sealed_own) = (false, false);
        a.mounts.push(serde_json::from_value(serde_json::json!({ "id": "share", "name": "Share", "folder": share, "kind": "Folder", "writable": true, "everyone": true })).unwrap());
        a.users[0].home = share.join("bob");
        a.save().unwrap();
    }
    let place = |id: &str| crate::convert::info(&app).places.into_iter().find(|p| p.id == id).unwrap();
    let switch = |id: &str, on: bool| EncOp::Switch { place: id.into(), on };
    let file = share.join("bob/b.txt");
    let sealed = share.join("bob/b.txt.ffenc");
    std::fs::write(&file, "bob's").unwrap();
    assert_eq!(ask(&app, switch("m:share", true)), Ok(()));
    assert!(is_sealed_on_disk(&sealed) && !file.exists());
    assert_eq!((place("users").by.as_str(), place("users").encrypt), ("Share", true));
    assert_eq!(place("users").counts.unwrap().encrypted, 1);
    assert_eq!(place("m:share").counts.unwrap().encrypted, 0, "counted once, with the users");
    assert_eq!(ask(&app, switch("users", false)), Err(400), "it goes with the storage");
    assert_eq!(ask(&app, switch("m:share", false)), Ok(()));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "bob's");
    assert!(!place("users").encrypt && !place("users").was && !place("m:share").was);

    // Users on first, then the storage, then Users off: nothing becomes readable while the storage is on.
    assert_eq!(ask(&app, switch("users", true)), Ok(()));
    assert_eq!(ask(&app, switch("m:share", true)), Ok(()));
    assert_eq!(ask(&app, switch("users", false)), Ok(()));
    assert!(is_sealed_on_disk(&sealed));
    // The storage off then: everything is readable, and nothing is marked any more.
    assert_eq!(ask(&app, switch("m:share", false)), Ok(()));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "bob's");
    assert!(!app.accounts.lock().unwrap().sealed_users);
    end_server(&d);
}

#[test]
fn unzip_asks_for_a_password_over_the_whole_route_and_the_log_never_holds_it() {
    use std::io::Write;
    let w = world("zip-password", key());
    let home = w.home();
    let pw = "made-up-pass-77";
    let mut zw = zip::ZipWriter::new(std::fs::File::create(home.join("Locked.zip")).unwrap());
    zw.start_file("note.txt", zip::write::SimpleFileOptions::default().with_aes_encryption(zip::AesMode::Aes256, pw)).unwrap();
    zw.write_all(b"LOCKED WORDS").unwrap();
    zw.finish().unwrap();
    // (A home that seals its files holds the zip as it is here: the sealing is of what a person puts in.)
    let ask = |password: Option<&str>| w.op(&w.home, Op::Unzip { path: "/Locked.zip".into(), password: password.map(|p| fileflop_shared::api::Secret(p.into())) });
    assert_eq!(ask(None).unwrap_err(), fileflop_shared::api::ZIP_NEEDS_PASSWORD);
    assert_eq!(ask(Some("not it")).unwrap_err(), fileflop_shared::api::ZIP_WRONG_PASSWORD);
    assert!(!home.join("Locked").exists(), "nothing left behind");
    let r = ask(Some(pw)).unwrap();
    assert_eq!(r.select, vec![PathBuf::from("/Locked")]);
    assert_eq!(content(&home.join("Locked/note.txt.ffenc")), "LOCKED WORDS");
    // What the log would hold of this operation has no password.
    let op = Op::Unzip { path: "/Locked.zip".into(), password: Some(fileflop_shared::api::Secret(pw.into())) };
    let noted = crate::log::of_op(&w.app, &w.alice, &w.home, &op).expect("an unzip is noted");
    assert!(!serde_json::to_string(&noted).unwrap().contains(pw));
    assert!(!format!("{noted:?}{op:?}").contains(pw));
}

/// The foot of the side list (`GET /api/room`, plan 038): whether new files in the place shown are encrypted, by
/// what the server goes by when it writes there, and what the last check found readable there: for a person's own
/// files, a section of its own, and a section kept in Fileflop's own storage (a part of it on the Encryption page).
#[test]
fn the_room_says_whether_new_files_are_encrypted_and_what_is_left_from_before() {
    use fileflop_shared::encryption::EncOp;
    let (d, app, alice) = server("room");
    let team = crate::store::sections_dir().join("Team");
    std::fs::create_dir_all(&team).unwrap();
    {
        let mut a = app.accounts.lock().unwrap();
        a.sections.push(Section { id: "team".into(), name: "Team".into(), folder: team.clone(), encrypt: false, sealed: false, writable: true, everyone: true, groups: Vec::new(), quota_mb: 0 });
        a.save().unwrap();
        a.sync_sealed_roots();
    }
    let room = |id: &str| crate::api::room_of(&app, &crate::api::place(&app, &alice, id).unwrap_or_else(|_| panic!("{id}")));
    let home = format!("home-{}", alice.id);
    // Fileflop's own storage encrypts: alice's files and the section kept in it; the archive doesn't.
    assert!(room(&home).encrypted);
    assert!(room("team").encrypted);
    let arch = room("arch");
    assert!(!arch.encrypted && arch.encryption_note.is_empty());
    // A file put there behind Fileflop's back stays readable: after a check, the side list says so.
    std::fs::write(team.join("before.txt"), "put there by hand").unwrap();
    assert_eq!(ask(&app, EncOp::Check), Ok(()));
    assert_eq!(room("team").encryption_note, "New files are encrypted, but 1 file that was here before isn't yet.");
    assert_eq!(room(&home).encryption_note, "", "nothing readable in alice's files");
    // The archive switched on: encrypted from now on; what is there is encrypted with it, so nothing is left.
    std::fs::write(d.join("archive/old.txt"), "from before").unwrap();
    assert_eq!(ask(&app, EncOp::Switch { place: "s:arch".into(), on: true }), Ok(()));
    let arch = room("arch");
    assert!(arch.encrypted && arch.encryption_note.is_empty(), "{arch:?}");
    end_server(&d);
}
