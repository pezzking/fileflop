//! Checks of the parts that touch the person's files: names, trash, zip, 3D models, sharing links.

use crate::model::{self, SortKey};
use crate::store::{Link, Meta};
use fileflop_shared::api::CHANGE_HEADER;
use crate::{ops, share, stl};
use std::io::{Read, Write};
use std::path::PathBuf;

/// A folder for one check, removed again when the check ends.
pub(crate) struct Scratch(PathBuf);

impl std::ops::Deref for Scratch {
    type Target = PathBuf;
    fn deref(&self) -> &PathBuf {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub(crate) fn scratch(name: &str) -> Scratch {
    let d = std::env::temp_dir().join(format!("fileflop-test-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    Scratch(d)
}

#[test]
fn free_names_count_up() {
    let d = scratch("names");
    std::fs::write(d.join("Report.pdf"), "a").unwrap();
    assert_eq!(ops::free_path(&d, "Report.pdf"), d.join("Report (2).pdf"));
    std::fs::write(d.join("Report (2).pdf"), "a").unwrap();
    assert_eq!(ops::free_path(&d, "Report.pdf"), d.join("Report (3).pdf"));
    assert_eq!(ops::free_path(&d, "Other.txt"), d.join("Other.txt"));
    assert!(ops::valid_name("a/b").is_err());
    assert!(ops::valid_name("  ").is_err());
    assert!(ops::valid_name(".fileflop").is_err());
    assert!(ops::valid_name("Holiday 2026").is_ok());
}

#[test]
fn natural_order_and_folders_first() {
    let d = scratch("sort");
    for n in ["File 10.txt", "file 2.txt", "File 1.txt"] {
        std::fs::write(d.join(n), "x").unwrap();
    }
    std::fs::create_dir(d.join("zzz")).unwrap();
    std::fs::create_dir(d.join(".fileflop")).unwrap();
    std::fs::write(d.join(".hidden"), "x").unwrap();
    let mut items = model::list_dir(&d, false);
    model::sort(&mut items, SortKey::Name, true);
    let names: Vec<&str> = items.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, ["zzz", "File 1.txt", "file 2.txt", "File 10.txt"]);
    assert_eq!(model::list_dir(&d, true).len(), 5, "hidden files show when asked, Fileflop's own folder never");
    assert_eq!(model::human_size(999), "999 bytes");
    assert_eq!(model::human_size(1500), "1.5 KB");
    assert_eq!(model::human_size(80_000_000), "80.0 MB");
}

#[test]
fn sorting_by_rating_keeps_folders_first() {
    let e = |name: &str, is_dir: bool| model::Entry { path: PathBuf::from(format!("/{name}")), name: name.into(), is_dir, size: 0, modified: 0, kind: model::kind_of(name, is_dir) };
    let rating = |e: &model::Entry| match e.name.as_str() { "b.txt" => 5, "c.txt" => 2, "Z" => 3, _ => 0 };
    let mut items = vec![e("a.txt", false), e("b.txt", false), e("c.txt", false), e("Y", true), e("Z", true)];
    model::sort_rated(&mut items, SortKey::Rating, false, rating);
    let names: Vec<&str> = items.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, ["Z", "Y", "b.txt", "c.txt", "a.txt"]);
    model::sort_rated(&mut items, SortKey::Rating, true, rating);
    let names: Vec<&str> = items.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, ["Y", "Z", "a.txt", "c.txt", "b.txt"]);
}

#[test]
fn moving_keeps_both_and_never_goes_into_itself() {
    let home = scratch("move");
    std::fs::create_dir_all(home.join("A/inner")).unwrap();
    std::fs::create_dir_all(home.join("B")).unwrap();
    std::fs::write(home.join("note.txt"), "one").unwrap();
    std::fs::write(home.join("B/note.txt"), "two").unwrap();
    // A folder can't be dropped into itself or into a folder inside it.
    assert!(ops::move_into(&home.join("A"), &home.join("A")).is_err());
    assert!(ops::move_into(&home.join("A"), &home.join("A/inner")).is_err());
    assert!(home.join("A/inner").is_dir());
    // Dropped where it already is: nothing happens.
    assert_eq!(ops::move_into(&home.join("note.txt"), &home).unwrap(), home.join("note.txt"));
    // A name that is taken: both are kept, nothing is overwritten.
    let moved = ops::move_into(&home.join("note.txt"), &home.join("B")).unwrap();
    assert_eq!(moved, home.join("B/note (2).txt"));
    assert_eq!(std::fs::read_to_string(home.join("B/note.txt")).unwrap(), "two");
    assert_eq!(std::fs::read_to_string(&moved).unwrap(), "one");
    // A folder into a folder, with what is in it.
    let moved = ops::move_into(&home.join("A"), &home.join("B")).unwrap();
    assert!(moved.join("inner").is_dir() && !home.join("A").exists());
}

#[test]
fn trash_and_put_back() {
    let home = scratch("trash");
    std::fs::create_dir_all(home.join("Docs")).unwrap();
    let file = home.join("Docs").join("note.txt");
    std::fs::write(&file, "hello").unwrap();
    let mut meta = Meta::default();
    meta.stars.insert("Docs/note.txt".into());
    meta.set_rating("Docs/note.txt", 3);
    meta.links.push(Link { token: "t".into(), path: "Docs/note.txt".into(), created: 0, expires: None, downloads: 0, by: String::new() });

    ops::trash(&home, &mut meta, &file).unwrap();
    assert!(!file.exists());
    assert_eq!(meta.trash.len(), 1);
    assert!(meta.links.is_empty(), "a link to a trashed file stops");
    assert!(meta.stars.contains("Docs/note.txt"), "the star waits for it to come back");
    assert_eq!(meta.rating("Docs/note.txt"), 3, "and the rating");

    // Its old place is taken meanwhile: it comes back under a free name, and the star follows.
    std::fs::write(&file, "newer").unwrap();
    let id = meta.trash[0].id.clone();
    let back = ops::restore(&home, &mut meta, &id).unwrap();
    assert_eq!(back, home.join("Docs").join("note (2).txt"));
    assert_eq!(std::fs::read_to_string(&back).unwrap(), "hello");
    assert!(meta.trash.is_empty());
    assert!(meta.stars.contains("Docs/note (2).txt"));
    assert_eq!(meta.rating("Docs/note (2).txt"), 3);

    ops::trash(&home, &mut meta, &back).unwrap();
    let id = meta.trash[0].id.clone();
    ops::purge(&home, &mut meta, &id).unwrap();
    assert!(meta.trash.is_empty() && !meta.stars.contains("Docs/note (2).txt"));
    assert!(meta.ratings.is_empty(), "deleted for good: the rating goes too");
}

#[test]
fn notes_follow_a_renamed_folder() {
    let mut meta = Meta::default();
    meta.stars.insert("Old/a.txt".into());
    meta.stars.insert("Older/a.txt".into());
    meta.tags.insert("Old".into(), vec!["x".into()]);
    meta.set_rating("Old/a.txt", 5);
    meta.set_rating("Old", 2);
    meta.moved("Old", "New");
    assert!(meta.stars.contains("New/a.txt") && meta.stars.contains("Older/a.txt"));
    assert!(meta.tags.contains_key("New"));
    assert_eq!((meta.rating("New/a.txt"), meta.rating("New"), meta.rating("Old/a.txt")), (5, 2, 0));
}

#[test]
fn a_folder_size_counts_only_what_is_inside_and_stops_in_time() {
    use std::time::Duration;
    let d = scratch("size");
    let home = d.join("home");
    std::fs::create_dir_all(home.join("A/deep")).unwrap();
    std::fs::create_dir_all(home.join(model::OWN_DIR).join("trash")).unwrap();
    std::fs::write(home.join("A/one.txt"), b"12345").unwrap();
    std::fs::write(home.join("A/deep/two.txt"), b"1234567890").unwrap();
    std::fs::write(home.join("A/.hidden"), b"123").unwrap();
    std::fs::write(home.join(model::OWN_DIR).join("trash/old.bin"), vec![0u8; 1000]).unwrap();
    // Outside the home: a big folder and a file, reached by links from inside.
    std::fs::create_dir_all(d.join("outside")).unwrap();
    std::fs::write(d.join("outside/big.bin"), vec![0u8; 50_000]).unwrap();
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(d.join("outside"), home.join("A/to-outside")).unwrap();
        std::os::unix::fs::symlink(d.join("outside/big.bin"), home.join("A/big-link.bin")).unwrap();
        // A link back to its own folder (a loop), and one to a file inside: counted once, as the file.
        std::os::unix::fs::symlink(home.join("A"), home.join("A/deep/loop")).unwrap();
        std::os::unix::fs::symlink(home.join("A/one.txt"), home.join("A/one-again.txt")).unwrap();
        std::fs::hard_link(home.join("A/deep/two.txt"), home.join("A/two-hard.txt")).unwrap();
    }
    let s = ops::folder_size(&home.join("A"), Duration::from_secs(5), 1000);
    assert!(s.complete);
    assert_eq!((s.files, s.bytes), (3, 18), "one, two and the hidden file; nothing through links, the hard link once");
    // The home itself: Fileflop's own folder (the trash) is left out.
    let s = ops::folder_size(&home, Duration::from_secs(5), 1000);
    assert_eq!((s.files, s.bytes, s.complete), (3, 18, true));
    // The limits: a count, and a time.
    let s = ops::folder_size(&home.join("A"), Duration::from_secs(5), 2);
    assert!(!s.complete && s.files <= 2);
    let s = ops::folder_size(&home.join("A"), Duration::ZERO, 1000);
    assert!(!s.complete && s.files == 0);
}

#[test]
fn copy_move_rename() {
    let home = scratch("copy");
    std::fs::create_dir_all(home.join("A/inner")).unwrap();
    std::fs::write(home.join("A/inner/x.txt"), "x").unwrap();
    std::fs::create_dir_all(home.join("B")).unwrap();
    let copy = ops::copy_into(&home.join("A"), &home.join("B"), &home).unwrap();
    assert!(copy.join("inner/x.txt").is_file());
    assert!(ops::copy_into(&home.join("A"), &home.join("A/inner"), &home).is_err(), "a folder can't go into itself");
    assert!(ops::move_into(&home.join("A"), &home.join("A/inner")).is_err());
    let moved = ops::move_into(&home.join("A/inner/x.txt"), &home.join("B")).unwrap();
    assert!(moved.is_file() && !home.join("A/inner/x.txt").exists());
    std::fs::write(home.join("B/y.txt"), "y").unwrap();
    assert!(ops::rename(&moved, "y.txt").is_err(), "a taken name is refused");
    assert_eq!(ops::rename(&moved, "z.txt").unwrap(), home.join("B/z.txt"));
    assert_eq!(ops::tree_size(&home.join("B")), 3);
}

#[test]
fn zip_there_and_back() {
    let home = scratch("zip");
    std::fs::create_dir_all(home.join("Site/css")).unwrap();
    std::fs::write(home.join("Site/index.html"), "<h1>hi</h1>").unwrap();
    std::fs::write(home.join("Site/css/style.css"), "body{}").unwrap();
    let zip = home.join("Site.zip");
    ops::zip_paths(&[home.join("Site")], &zip, &home).unwrap();
    let list = ops::zip_list(&zip, 100).unwrap();
    assert!(list.iter().any(|(n, s, d)| n == "Site/index.html" && *s == 11 && !*d));
    let out = ops::unzip(&zip).unwrap();
    assert_eq!(out, home.join("Site (2)"), "unzips next to the zip under a free name");
    assert_eq!(std::fs::read_to_string(out.join("Site/css/style.css")).unwrap(), "body{}");
}

#[test]
fn unzip_never_writes_outside() {
    let home = scratch("slip");
    let inner = home.join("inner");
    std::fs::create_dir_all(&inner).unwrap();
    let zip = inner.join("bad.zip");
    let mut zw = zip::ZipWriter::new(std::fs::File::create(&zip).unwrap());
    let opts = zip::write::SimpleFileOptions::default();
    zw.start_file("../../escaped.txt", opts).unwrap();
    zw.write_all(b"no").unwrap();
    zw.start_file("fine.txt", opts).unwrap();
    zw.write_all(b"yes").unwrap();
    zw.finish().unwrap();
    let out = ops::unzip(&zip).unwrap();
    assert!(out.join("fine.txt").is_file());
    assert!(!home.join("escaped.txt").exists() && !home.parent().unwrap().join("escaped.txt").exists());
}

#[test]
fn a_zip_unpacks_only_so_much_and_never_fileflops_own_names() {
    let home = scratch("bomb");
    let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    // 70 MB of zeros, packed small: far more than 200 times the zip's size.
    let bomb = home.join("bomb.zip");
    let mut zw = zip::ZipWriter::new(std::fs::File::create(&bomb).unwrap());
    zw.start_file("zeros.bin", opts).unwrap();
    let mb = vec![0u8; 1 << 20];
    for _ in 0..70 {
        zw.write_all(&mb).unwrap();
    }
    zw.finish().unwrap();
    assert_eq!(ops::unzip(&bomb).unwrap_err(), ops::UNPACKS_TOO_MUCH);
    assert!(!home.join("bomb").exists(), "what was half unpacked is gone");
    // A space limit counts what comes out, not what the zip says.
    assert_eq!(ops::unzip_within(&bomb, Some(1000)).unwrap_err(), ops::TOO_BIG);
    // Too many things in it: refused before anything is written.
    let many = home.join("many.zip");
    let mut zw = zip::ZipWriter::new(std::fs::File::create(&many).unwrap());
    for i in 0..=ops::MOST_ENTRIES {
        zw.add_directory(format!("d{i}/"), opts).unwrap();
    }
    zw.finish().unwrap();
    assert_eq!(ops::unzip(&many).unwrap_err(), ops::TOO_MANY_ENTRIES);
    assert!(!home.join("many").exists());
    // Fileflop's own folder and files are left out: they could carry its notes and links.
    let own = home.join("own.zip");
    let mut zw = zip::ZipWriter::new(std::fs::File::create(&own).unwrap());
    for name in ["x/.fileflop/meta.json", ".fileflop/meta.json", &format!("x/{}abc", model::SAVING_PREFIX), "x/fine.txt"] {
        zw.start_file(name, opts).unwrap();
        zw.write_all(b"{}").unwrap();
    }
    zw.finish().unwrap();
    let out = ops::unzip(&own).unwrap();
    assert!(out.join("x/fine.txt").is_file());
    assert!(!out.join("x/.fileflop").exists() && !out.join(".fileflop").exists());
    assert_eq!(std::fs::read_dir(out.join("x")).unwrap().count(), 1, "only fine.txt");
}

#[test]
fn models_read_and_draw() {
    let tri = [[[0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [0.0, 10.0, 5.0]], [[0.0, 0.0, 0.0], [0.0, 10.0, 5.0], [0.0, 0.0, 8.0]]];
    let binary = stl::write_binary(&tri, "test");
    assert_eq!(binary.len(), 84 + 2 * 50);
    let mesh = stl::parse(&binary).unwrap();
    assert_eq!(mesh.tris.len(), 2);
    assert_eq!(mesh.bounds(), [10.0, 10.0, 8.0]);
    let text = "solid t\nfacet normal 0 0 1\nouter loop\nvertex 0 0 0\nvertex 1 0 0\nvertex 0 1 0\nendloop\nendfacet\nendsolid t\n";
    assert_eq!(stl::parse(text.as_bytes()).unwrap().tris.len(), 1);
    assert!(stl::parse(b"hello").is_err());
    let px = stl::render(&mesh, 64, 0.0, 0.0);
    assert_eq!(px.len(), 64 * 64 * 4);
    let covered = px.chunks(4).filter(|p| p[3] > 0).count();
    assert!(covered > 100, "the model is visible ({covered} pixels)");
    assert_eq!(px[3], 0, "the corner stays see-through");
}

#[test]
fn tokens_are_long_and_different() {
    let (a, b) = (share::new_token(), share::new_token());
    assert_eq!(a.len(), share::TOKEN_LENGTH);
    assert!(a.chars().all(|c| c.is_ascii_alphanumeric()));
    assert_ne!(a, b);
}

#[test]
fn sample_folder_is_complete() {
    let home = scratch("sample");
    let meta = crate::demo::seed(&home);
    for f in ["Photos/Sunset ridge.jpg", "Documents/Invoice 0042.pdf", "3D models/Vase.stl", "Projects/Website backup.zip", "Welcome to Fileflop.md"] {
        assert!(home.join(f).is_file(), "{f}");
    }
    assert!(stl::load(&home.join("3D models/Gear.stl")).unwrap().tris.len() > 100);
    assert!(image::image_dimensions(home.join("Photos/Sunset ridge.jpg")).unwrap() == (1500, 1000));
    assert_eq!(meta.trash.len(), 1);
    assert!(std::fs::read(home.join("Documents/Invoice 0042.pdf")).unwrap().starts_with(b"%PDF"));
}

/// A box with its sides along the axes, from `lo` to `hi`, faces pointing outwards.
fn box_tris(lo: [f32; 3], hi: [f32; 3]) -> Vec<[[f32; 3]; 3]> {
    let p = |x: usize, y: usize, z: usize| [if x == 0 { lo[0] } else { hi[0] }, if y == 0 { lo[1] } else { hi[1] }, if z == 0 { lo[2] } else { hi[2] }];
    let quads = [
        [p(0, 0, 0), p(0, 1, 0), p(1, 1, 0), p(1, 0, 0)], // bottom
        [p(0, 0, 1), p(1, 0, 1), p(1, 1, 1), p(0, 1, 1)], // top
        [p(0, 0, 0), p(1, 0, 0), p(1, 0, 1), p(0, 0, 1)], // front
        [p(0, 1, 0), p(0, 1, 1), p(1, 1, 1), p(1, 1, 0)], // back
        [p(0, 0, 0), p(0, 0, 1), p(0, 1, 1), p(0, 1, 0)], // left
        [p(1, 0, 0), p(1, 1, 0), p(1, 1, 1), p(1, 0, 1)], // right
    ];
    quads.iter().flat_map(|q| [[q[0], q[1], q[2]], [q[0], q[2], q[3]]]).collect()
}

/// The numbers below were worked out by hand from `stl-thumb` 0.4.0's camera and light: the drawing
/// has to land where that program's camera puts it.
#[test]
fn models_are_drawn_like_the_original() {
    // Shading. A face looking straight at the camera, 5 away: n = (0,0,1).
    // light = (-1.1, 0.4, 1.0) / 1.5395 → diffuse 0.6496; halfway direction z = 0.9082 → shine 0.9082^16 = 0.2142.
    // colour = ambient (0, 0, 0.4) + 0.6496 × (0, 0.5, 1) + 0.2142 × (1, 1, 1), cut off at 1.
    let c = stl::shade([0.0, 0.0, 1.0], [0.0, 0.0, -5.0]);
    for (got, want) in c.iter().zip([0.2142, 0.5390, 1.0]) {
        assert!((got - want).abs() < 0.003, "colour {c:?}");
    }
    // A face turned away from the light shows the ambient colour only.
    assert_eq!(stl::shade([1.1, -0.4, -1.0], [0.0, 0.0, -5.0]), [0.0, 0.0, 0.4]);

    // Fitting: the longest side becomes 2, the middle of the box goes to the middle.
    let tall = stl::Mesh::new(box_tris([9.0, 19.0, 0.0], [11.0, 21.0, 20.0]), Vec::new());
    let (scale, center) = tall.fit();
    assert!((scale - 0.1).abs() < 1e-6);
    assert_eq!(center, [10.0, 20.0, 10.0]);

    // The camera. After fitting, this box is 0.2 × 0.2 × 2, standing upright.
    // Its top middle (0,0,1) is seen at height 0.9129, 4.4907 away: 3.7321 × 0.9129 / 4.4907 = 0.759 of the
    // half picture above the middle. Its bottom middle (0,0,-1): 3.7321 × -0.9129 / 5.3072 = -0.642.
    // In a 200 pixel picture: top near row 24, bottom near row 164 (the box's thickness adds about 5 rows).
    let px = stl::render(&tall, 200, 0.0, 0.0);
    let seen = |x: usize, y: usize| px[(y * 200 + x) * 4 + 3] > 0;
    assert!(!seen(100, 14), "nothing above the box");
    assert!(seen(100, 30), "the top of the box");
    assert!(seen(100, 100), "the middle of the box is the middle of the picture");
    assert!(seen(100, 160), "the bottom of the box");
    assert!(!seen(100, 176), "nothing below the box");
    assert!(!seen(60, 100) && !seen(140, 100), "the box is thin");
    // The top of the picture is nearer to the camera, so the box looks wider there than at the bottom.
    let width_at = |y: usize| (0..200).filter(|x| seen(*x, y)).count();
    assert!(width_at(40) > width_at(150), "perspective: {} against {}", width_at(40), width_at(150));
    // Its sides are blue, never brighter in red than in blue (ambient 0,0,0.4 and diffuse 0,0.5,1).
    let mid = &px[(100 * 200 + 100) * 4..][..4];
    assert!(mid[2] >= 102 && mid[2] > mid[0] && mid[2] >= mid[1], "colour {mid:?}");
}

// ───────────────────────── people, places, editors ─────────────────────────

#[test]
fn passwords_are_kept_as_hashes() {
    use crate::accounts::{hash_password, password_matches, MIN_PASSWORD};
    assert_eq!(MIN_PASSWORD, 8);
    assert!(hash_password("seven77").is_err());
    let hash = hash_password("correct horse").unwrap();
    assert!(hash.starts_with("$argon2id$"));
    assert!(!hash.contains("correct horse"));
    assert!(password_matches(&hash, "correct horse"));
    assert!(!password_matches(&hash, "correct horsf"));
    assert!(!password_matches("not a hash", "anything"));
    assert_ne!(hash, hash_password("correct horse").unwrap(), "the same password is stored differently each time");
}

#[test]
fn a_sharing_link_works_only_while_its_maker_may_hand_it_out() {
    use crate::accounts::{Accounts, Role, Section};
    use fileflop_shared::api::SectionGroup;
    use crate::control::link_works;
    let d = scratch("link-maker");
    let mut a = Accounts::default();
    a.add_user("boss", "", Some("a long password"), Role::Admin, None, &d.join("homes")).unwrap();
    let alice = a.add_user("alice", "", Some("a long password"), Role::Member, None, &d.join("homes")).unwrap();
    let g = a.add_group("Design").unwrap();
    a.groups.iter_mut().find(|x| x.id == g.id).unwrap().members.push(alice.id.clone());
    std::fs::create_dir_all(d.join("design")).unwrap();
    a.sections.push(Section { id: "s1".into(), name: "Design".into(), folder: d.join("design"), encrypt: false, sealed: false, writable: true, everyone: false, groups: vec![SectionGroup { id: g.id.clone(), writable: true }], quota_mb: 0 });
    let link = |by: &str| Link { token: token('a'), path: "x.txt".into(), created: 0, expires: None, downloads: 0, by: by.into() };
    let (home, section) = (alice.home.clone(), d.join("design"));
    assert!(link_works(&a, &home, &link(&alice.id)) && link_works(&a, &home, &link("")), "in her home, also a link of before");
    assert!(link_works(&a, &section, &link(&alice.id)));
    // Switched off: none of hers works; switched on again: they do.
    a.set_disabled(&alice.id, true).unwrap();
    assert!(!link_works(&a, &home, &link(&alice.id)) && !link_works(&a, &home, &link("")) && !link_works(&a, &section, &link(&alice.id)));
    a.set_disabled(&alice.id, false).unwrap();
    assert!(link_works(&a, &home, &link(&alice.id)));
    // Without the right to make links (or to download).
    a.users.iter_mut().find(|u| u.id == alice.id).unwrap().rights.links = false;
    assert!(!link_works(&a, &home, &link(&alice.id)) && !link_works(&a, &section, &link(&alice.id)));
    a.users.iter_mut().find(|u| u.id == alice.id).unwrap().rights.links = true;
    // Out of the section's group: her links there stop, those in her home don't.
    a.groups.iter_mut().find(|x| x.id == g.id).unwrap().members.clear();
    assert!(!link_works(&a, &section, &link(&alice.id)));
    assert!(link_works(&a, &home, &link(&alice.id)));
    // Someone who is gone, and a folder that is no place of links.
    assert!(!link_works(&a, &home, &link("nobody")));
    assert!(!link_works(&a, &d.join("elsewhere"), &link(&alice.id)));
}

#[test]
#[cfg(unix)]
fn an_unknown_link_token_reads_no_notes_that_did_not_change() {
    use std::os::unix::fs::PermissionsExt;
    let d = scratch("token-hint");
    let place = d.join("place");
    let meta = Meta { links: vec![Link { token: token('k'), path: "x.txt".into(), created: 0, expires: None, downloads: 0, by: String::new() }], ..Default::default() };
    meta.save(&place).unwrap();
    let file = place.join(model::OWN_DIR).join("meta.json");
    assert!(share::may_hold(&place, &token('k')));
    // The notes can't be read now, but they didn't change: nothing is read, what was seen is used.
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o000)).unwrap();
    assert!(!share::may_hold(&place, &token('z')));
    assert!(share::may_hold(&place, &token('k')), "not read again");
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
    // Changed notes are read again.
    let meta = Meta { links: vec![Link { token: token('z'), path: "x.txt".into(), created: 0, expires: None, downloads: 0, by: String::new() }], ..Default::default() };
    meta.save(&place).unwrap();
    assert!(share::may_hold(&place, &token('z')) && !share::may_hold(&place, &token('k')));
}

#[test]
fn storage_a_member_added_connects_only_outside_this_network() {
    use crate::accounts::{Accounts, Mount, MountKind, Role};
    use crate::remote::{is_outside, INSIDE_ONLY};
    for inside in ["127.0.0.1", "10.1.2.3", "172.16.0.1", "192.168.1.1", "169.254.169.254", "100.64.0.1", "0.0.0.0", "255.255.255.255", "::1", "::", "fd00::1", "fe80::1", "::ffff:127.0.0.1", "::ffff:169.254.169.254", "64:ff9b::a9fe:a9fe"] {
        assert!(!is_outside(inside.parse().unwrap()), "{inside}");
    }
    for outside in ["11.22.33.44", "2003:db9::1", "::ffff:11.22.33.44"] {
        assert!(is_outside(outside.parse().unwrap()), "{outside}");
    }
    // A server on this machine: storage a member added never connects to it, by address or by name.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let knocked = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    {
        let knocked = knocked.clone();
        std::thread::spawn(move || {
            for c in listener.incoming() {
                knocked.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                drop(c);
            }
        });
    }
    for host in ["127.0.0.1", "localhost"] {
        let ftp = crate::ftp::Target { host: host.into(), port, outside_only: true, ..Default::default() };
        assert_eq!(crate::ftp::list(&ftp, ""), Err(INSIDE_ONLY.to_string()), "{host}");
        let smb = crate::smb::Target { server: host.into(), port, share: "files".into(), user: "u".into(), password: "p".into(), outside_only: true, ..Default::default() };
        assert_eq!(crate::smb::list(&smb, "").unwrap_err(), INSIDE_ONLY, "{host}");
        let s3 = crate::s3::Target { endpoint: format!("http://{host}:{port}"), bucket: "files".into(), access_key: "AKIAEXAMPLE".into(), secret_key: "made-up".into(), path_style: true, outside_only: true, ..Default::default() };
        assert!(crate::s3::list(&s3, "").is_err(), "{host}");
    }
    std::thread::sleep(std::time::Duration::from_millis(200));
    assert_eq!(knocked.load(std::sync::atomic::Ordering::SeqCst), 0, "nothing reached the server");
    // The same S3 address for an admin's storage is connected to.
    let s3 = crate::s3::Target { endpoint: format!("http://127.0.0.1:{port}"), bucket: "files".into(), access_key: "AKIAEXAMPLE".into(), secret_key: "made-up".into(), path_style: true, ..Default::default() };
    let _ = crate::s3::list(&s3, "");
    std::thread::sleep(std::time::Duration::from_millis(200));
    assert!(knocked.load(std::sync::atomic::Ordering::SeqCst) > 0);

    // Which mounts are a member's: by the owner's role now.
    let d = scratch("outside-only");
    let mut a = Accounts::default();
    let boss = a.add_user("boss", "", Some("a long password"), Role::Admin, None, &d.join("homes")).unwrap();
    let riley = a.add_user("riley", "", Some("a long password"), Role::Member, None, &d.join("homes")).unwrap();
    let mount = |id: &str, owner: &str, everyone: bool| Mount { id: id.into(), name: id.into(), kind: MountKind::S3, folder: PathBuf::new(), nfs_source: String::new(), ftp: Default::default(), s3: Default::default(), smb: Default::default(), encrypt: false, sealed: false, writable: true, everyone, owner: owner.into(), groups: Vec::new() };
    a.mounts.push(mount("mine", &riley.id, false));
    a.mounts.push(mount("boss's", &boss.id, false));
    a.mounts.push(mount("everyone's", "", true));
    let flags = |a: &Accounts, u: &crate::accounts::User| a.remote_mounts_for(u).into_iter().map(|m| (m.id, m.s3.outside_only && m.ftp.outside_only && m.smb.outside_only)).collect::<Vec<_>>();
    assert_eq!(flags(&a, &riley), [("mine".to_string(), true), ("everyone's".to_string(), false)]);
    assert_eq!(flags(&a, &boss), [("boss's".to_string(), false), ("everyone's".to_string(), false)]);
    a.set_role(&riley.id, Role::Admin).unwrap();
    let riley = a.user(&riley.id).unwrap().clone();
    assert_eq!(flags(&a, &riley)[0], ("mine".to_string(), false), "an admin's now");
}

#[test]
fn every_sign_in_checks_exactly_one_password() {
    use crate::accounts::{Accounts, Role, CHECKED};
    let d = scratch("same-work");
    let mut a = Accounts::default();
    a.add_user("alice", "", Some("a long password"), Role::Admin, None, &d.join("homes")).unwrap();
    // Someone who signs in only through the directory or the organisation: no Fileflop password.
    a.add_user("dana", "", None, Role::Member, None, &d.join("homes")).unwrap();
    for (name, password) in [("alice", "a long password"), ("alice", "a wrong guess"), ("dana", "a wrong guess"), ("nobody", "a wrong guess")] {
        CHECKED.set(0);
        let _ = a.check_password(name, password);
        assert_eq!(CHECKED.get(), 1, "{name} {password}");
    }
}

#[test]
fn people_see_only_their_own_folders() {
    use crate::accounts::{Accounts, Mount, MountKind, Role, RootKind, Section};
    let d = scratch("people");
    let homes = d.join("homes");
    let mut a = Accounts::default();
    assert!(a.add_user("x", "", None, Role::Member, None, &homes).is_err(), "a name needs two characters");
    assert!(a.add_user("has space", "", None, Role::Member, None, &homes).is_err());
    let sam = a.add_user(" Sam ", "Sam Sample", None, Role::Member, Some(d.join("sam")), &homes).unwrap();
    assert_eq!(sam.name, "sam");
    assert!(sam.is_admin(), "the first person is always an admin");
    assert!(a.add_user("SAM", "", None, Role::Member, None, &homes).is_err(), "names are taken once, whatever the case");
    let riley = a.add_user("riley", "", Some("long enough"), Role::Member, None, &homes).unwrap();
    assert!(!riley.is_admin());
    assert!(riley.home.starts_with(&homes) && riley.home != sam.home);
    for f in [&sam.home, &riley.home, &d.join("team"), &d.join("archive"), &d.join("private-mount"), &d.join("elsewhere")] {
        std::fs::create_dir_all(f).unwrap();
    }
    std::fs::write(sam.home.join("mine.txt"), "x").unwrap();
    std::fs::write(d.join("elsewhere/secret.txt"), "x").unwrap();

    // Sign-in: the same answer for a wrong name and a wrong password; no password means no way in.
    assert!(a.check_password("riley", "long enough").is_ok());
    assert!(a.check_password("RILEY ", "long enough").is_ok());
    assert_eq!(a.check_password("riley", "wrong").unwrap_err(), a.check_password("nobody", "wrong").unwrap_err());
    assert!(a.check_password("sam", "").is_err());

    a.sections.push(Section { id: "s1".into(), name: "Team".into(), folder: d.join("team"), encrypt: false, sealed: false, writable: false, everyone: true, groups: Vec::new(), quota_mb: 0 });
    a.mounts.push(Mount { id: "m1".into(), name: "Archive".into(), kind: MountKind::Folder, folder: d.join("archive"), nfs_source: String::new(), ftp: Default::default(), s3: Default::default(), smb: Default::default(), encrypt: false, sealed: false, writable: false, everyone: true, owner: sam.id.clone(), groups: Vec::new() });
    a.mounts.push(Mount { id: "m2".into(), name: "Sam only".into(), kind: MountKind::Folder, folder: d.join("private-mount"), nfs_source: String::new(), ftp: Default::default(), s3: Default::default(), smb: Default::default(), encrypt: false, sealed: false, writable: true, everyone: false, owner: sam.id.clone(), groups: Vec::new() });
    a.mounts.push(Mount { id: "m3".into(), name: "Server".into(), kind: MountKind::Ftp, folder: PathBuf::new(), nfs_source: String::new(), ftp: Default::default(), s3: Default::default(), smb: Default::default(), encrypt: false, sealed: false, writable: true, everyone: true, owner: sam.id.clone(), groups: Vec::new() });

    let sams: Vec<String> = a.roots_for(&sam).iter().map(|r| r.name.clone()).collect();
    assert_eq!(sams, ["My files", "Team", "Archive", "Sam only"]);
    let rileys = a.roots_for(&riley);
    assert_eq!(rileys.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(), ["My files", "Team", "Archive"]);
    assert_eq!(rileys[0].kind, RootKind::Home);
    assert!(rileys[0].writable);
    assert!(!rileys[1].writable, "a member only looks in a look-only section");
    assert!(a.roots_for(&sam)[1].writable, "an admin may always change a section");
    assert!(!rileys[2].writable && !a.roots_for(&sam)[2].writable, "a look-only mount is look-only for everyone");
    assert_eq!(a.remote_mounts_for(&riley).len(), 1);

    // New sections and mounts can't be laid over someone's own files, or repeat another.
    assert!(a.folder_is_free(&sam.home).is_err());
    assert!(a.folder_is_free(&sam.home.join("sub")).is_err());
    assert!(a.folder_is_free(&d).is_err(), "a folder around someone's files is refused too");
    assert!(a.folder_is_free(&d.join("team")).is_err());
    assert!(a.folder_is_free(&d.join("elsewhere")).is_ok());

    // There is always an admin left.
    assert!(a.set_role(&sam.id, Role::Member).is_err());
    assert!(a.set_disabled(&sam.id, true).is_err());
    assert!(a.remove_user(&sam.id).is_err());
    a.set_role(&riley.id, Role::Admin).unwrap();
    a.set_role(&sam.id, Role::Member).unwrap();
    a.set_disabled(&sam.id, true).unwrap();
    assert!(a.set_disabled(&riley.id, true).is_err());
    a.remove_user(&sam.id).unwrap();
    assert!(a.mounts.iter().all(|m| m.id != "m2"), "a removed person's own mounts go with them");
    assert!(a.mounts.iter().any(|m| m.id == "m1"));
    assert!(sam.home.join("mine.txt").is_file(), "removing a person never deletes files");
    a.set_disabled(&riley.id, false).unwrap();
}

#[test]
fn provider_sign_in_finds_people_by_provider_and_id() {
    use crate::accounts::{Accounts, Role};
    use crate::oidc::Identity;
    let d = scratch("provider");
    let mut a = Accounts::default();
    a.add_user("sam", "", Some("long enough"), Role::Admin, None, &d).unwrap();
    let who = Identity { issuer: "https://login.example.org/".into(), subject: "abc-123".into(), name: "Riley Reader".into(), email: "riley@example.org".into(), email_unchecked: false, groups: None, username: None, join_value: None };
    assert!(a.user_for_identity(&who, &d).is_err(), "no account is made unless the admin allowed it");
    assert_eq!(a.users.len(), 1);
    a.provider.create_accounts = true;
    let riley = a.user_for_identity(&who, &d).unwrap();
    assert_eq!(riley.name, "rileyreader");
    assert!(!riley.is_admin() && riley.password.is_none());
    // The same person again (address typed without the slash), under a new name and e-mail: the same account.
    let again = Identity { issuer: "https://login.example.org".into(), subject: "abc-123".into(), name: "R. Reader".into(), email: "other@example.org".into(), email_unchecked: false, groups: None, username: None, join_value: None };
    assert_eq!(a.user_for_identity(&again, &d).unwrap().id, riley.id);
    // The same id at another provider, or the same e-mail with another id, is somebody else.
    let other = Identity { issuer: "https://elsewhere.example.org".into(), ..who.clone() };
    assert_ne!(a.user_for_identity(&other, &d).unwrap().id, riley.id);
    let sam_mail = Identity { subject: "zzz".into(), name: "sam".into(), ..who.clone() };
    let third = a.user_for_identity(&sam_mail, &d).unwrap();
    assert_eq!(third.name, "sam2", "a provider can't take over an account by using its name");
    assert!(a.check_password(&riley.name, "").is_err(), "an account without a password has no password sign-in");
    // A person added by hand always gets a password, so there is never an account without a way in.
    assert!(a.add_person("casey", "", "", Role::Member, &d).is_err());
    assert!(a.add_person("casey", "", "short", Role::Member, &d).is_err());
    assert!(a.users.iter().all(|u| u.name != "casey"));
    let casey = a.add_person("casey", "", "long enough", Role::Member, &d).unwrap();
    assert!(a.users.iter().all(|u| u.password.is_some() || !u.links.is_empty()), "everyone can sign in somehow");
    assert!(a.check_password("casey", "long enough").is_ok() && casey.links.is_empty());
    a.set_disabled(&riley.id, true).unwrap();
    assert!(a.user_for_identity(&who, &d).is_err());
}

#[test]
fn accounts_survive_a_restart() {
    use crate::accounts::{Accounts, Role, Section};
    use crate::store::{accounts_path, TEST_ROOT};
    let root = scratch("accounts-file");
    TEST_ROOT.with(|r| *r.borrow_mut() = Some(root.to_path_buf()));
    assert!(Accounts::load().users.is_empty());
    let mut a = Accounts::default();
    a.add_user("sam", "Sam", Some("a long password"), Role::Admin, None, &root.join("homes")).unwrap();
    a.sections.push(Section { id: "s1".into(), name: "Team".into(), folder: root.join("team"), encrypt: false, sealed: false, writable: true, everyone: true, groups: Vec::new(), quota_mb: 0 });
    a.provider.config.client_secret = "provider-secret".into();
    a.save().unwrap();
    let text = std::fs::read_to_string(accounts_path().unwrap()).unwrap();
    assert!(!text.contains("a long password"), "no password is written down as it is");
    let back = Accounts::load();
    assert_eq!(back.users.len(), 1);
    assert_eq!(back.sections[0].name, "Team");
    assert!(back.check_password("sam", "a long password").is_ok());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(accounts_path().unwrap()).unwrap().permissions().mode() & 0o777, 0o600);
    }
}

/// An accounts file as Fileflop wrote it before a person could have several ways in: one optional
/// `linked` object. It must keep loading, or nobody can sign in (and an empty list would offer to make
/// a new first admin).
#[test]
fn accounts_files_of_before_still_load() {
    use crate::accounts::Accounts;
    use crate::oidc::Identity;
    let d = scratch("old-accounts");
    let hash = crate::accounts::hash_password("a long password").unwrap();
    let text = format!(
        r#"{{
  "users": [
    {{ "id": "u1", "name": "sam", "display": "Sam", "role": "Admin", "password": "{hash}", "linked": null, "home": "/tmp/h/u1", "disabled": false }},
    {{ "id": "u2", "name": "riley", "display": "Riley", "role": "Member", "password": null,
       "linked": {{ "issuer": "https://login.example.org", "subject": "abc-123" }}, "home": "/tmp/h/u2", "disabled": false }},
    {{ "id": "u3", "name": "casey", "display": "", "role": "Member", "password": "{hash}", "home": "/tmp/h/u3" }}
  ],
  "sections": [],
  "mounts": [ {{ "id": "m1", "name": "Casey's FTP", "kind": "Ftp", "ftp": {{ "host": "192.0.2.7", "port": 21, "user": "casey", "password": "made-up", "dir": "" }}, "writable": true, "everyone": false, "owner": "u3" }} ],
  "provider": {{ "enabled": true, "config": {{ "issuer": "https://login.example.org", "client_id": "fileflop", "client_secret": "" }}, "create_accounts": false }}
}}"#
    );
    let mut a: Accounts = serde_json::from_str(&text).expect("an accounts file of before loads");
    assert_eq!(a.users.len(), 3);
    // Written before members could be kept from adding external storage: now they can't, but what a member
    // added then is still theirs (`members_add_storage_is_a_switch` removes one).
    assert!(!a.members_add_storage && !a.no_member_homes);
    let casey = a.user("u3").unwrap().clone();
    assert_eq!(a.remote_mounts_for(&casey).iter().map(|m| m.name.as_str()).collect::<Vec<_>>(), ["Casey's FTP"]);
    assert!(a.remote_mounts_for(a.user("u2").unwrap()).is_empty());
    assert!(a.check_password("sam", "a long password").is_ok());
    assert!(a.check_password("casey", "a long password").is_ok());
    let who = Identity { issuer: "https://login.example.org/".into(), subject: "abc-123".into(), name: "Someone Else".into(), email: String::new(), email_unchecked: false, groups: None, username: None, join_value: None };
    assert_eq!(a.user_for_identity(&who, &d).unwrap().id, "u2", "the person linked before is still found");
    assert_eq!(a.users.len(), 3, "and no second account is made");
    // Written again and read back, it stays the same.
    let again: Accounts = serde_json::from_str(&serde_json::to_string(&a).unwrap()).unwrap();
    assert_eq!(again.users.len(), 3);
    let mut again = again;
    assert_eq!(again.user_for_identity(&who, &d).unwrap().id, "u2");
    assert!(again.check_password("sam", "a long password").is_ok());
}

/// Accounts written before there were groups and rights: they load, every right is on, sections stay for
/// everyone, and shares to a person keep working.
#[test]
fn accounts_from_before_groups_still_load() {
    use crate::accounts::{Accounts, Receiver};
    use fileflop_shared::api::Rights;
    let hash = crate::accounts::hash_password("a long password").unwrap();
    let text = format!(
        r#"{{ "users": [
    {{ "id": "u1", "name": "sam", "display": "Sam", "role": "Admin", "password": "{hash}", "links": [], "home": "/tmp/h/u1", "disabled": false }},
    {{ "id": "u2", "name": "riley", "display": "", "role": "Member", "password": "{hash}", "links": [], "home": "/tmp/h/u2", "ends_on": "" }}
  ],
  "sections": [ {{ "id": "s1", "name": "Team", "folder": "/tmp/team", "writable": false }} ],
  "mounts": [ {{ "id": "m1", "name": "Disk", "kind": "Folder", "folder": "/tmp/disk", "writable": true, "everyone": true }} ],
  "shares": [ {{ "id": "p1", "owner": "u1", "path": "Projects", "to": {{ "kind": "Person", "id": "u2" }}, "writable": true, "made": 5 }} ]
}}"#
    );
    let a: Accounts = serde_json::from_str(&text).expect("an accounts file from before groups loads");
    assert_eq!(a.users.len(), 2);
    assert!(a.groups.is_empty());
    assert!(a.users.iter().all(|u| u.rights == Rights::default()), "every right on");
    assert_eq!(a.rights_of("u2"), Rights::default());
    assert!(a.sections[0].everyone && a.sections[0].groups.is_empty());
    let riley = a.user("u2").unwrap().clone();
    let roots = a.roots_for(&riley);
    assert!(roots.iter().any(|r| r.id == "s1" && !r.writable), "the section is still for everyone, look only");
    assert!(roots.iter().any(|r| r.id == "p1" && r.writable), "the share still reaches riley");
    assert_eq!(a.shares[0].to, Receiver::Person { id: "u2".into() });
    let back: Accounts = serde_json::from_str(&serde_json::to_string(&a).unwrap()).unwrap();
    assert!(back.check_password("riley", "a long password").is_ok() && back.sections[0].everyone);
}

/// Groups: sections and shares for groups, rights put together, filled by the directory, removed safely.
#[test]
fn maintainers_manage_accounts_but_need_section_grants() {
    use crate::accounts::{Accounts, Role, Section};
    use fileflop_shared::api::SectionGroup;
    let d = scratch("maintainer");
    let mut a = Accounts::default();
    let admin = a.add_user("sam", "", None, Role::Admin, None, &d).unwrap();
    let m = a.add_user("casey", "", None, Role::Maintainer, None, &d).unwrap();
    assert!(m.is_admin() && !m.is_full_admin());
    assert!(a.change_role(&m, &m.id, Role::Admin).is_err());
    assert!(a.change_role(&admin, &admin.id, Role::Maintainer).is_err());
    assert!(a.set_disabled(&admin.id, true).is_err());
    let g = a.add_group("Design").unwrap();
    a.sections.push(Section { id: "s1".into(), name: "Design".into(), folder: d.join("design"), encrypt: false, sealed: false, writable: true, everyone: false, groups: vec![SectionGroup { id: g.id.clone(), writable: false }], quota_mb: 0 });
    let grant = |a: &Accounts| a.roots_for(&m).into_iter().find(|r| r.id == "s1").map(|r| r.writable);
    assert_eq!(grant(&a), None);
    assert_eq!(a.section_for(&a.sections[0], &admin), Some(true));
    a.set_members(&g.id, std::slice::from_ref(&m.id)).unwrap();
    assert_eq!(grant(&a), Some(false));
    a.sections[0].groups[0].writable = true;
    assert_eq!(grant(&a), Some(true));
    a.set_members(&g.id, &[]).unwrap();
    assert_eq!(grant(&a), None);
    a.sections[0].everyone = true;
    a.sections[0].writable = false;
    assert_eq!(grant(&a), Some(false));
    let other = a.add_user("riley", "", None, Role::Member, None, &d).unwrap();
    a.change_role(&m, &other.id, Role::Admin).unwrap();
    assert!(a.user(&other.id).unwrap().is_full_admin());
}

#[test]
fn groups_give_sections_shares_and_rights() {
    use crate::accounts::{Accounts, Role, RootKind, Section};
    use fileflop_shared::api::{Rights, SectionGroup};
    let d = scratch("groups");
    let mut a = Accounts::default();
    let sam = a.add_user("sam", "", Some("a long password"), Role::Admin, None, &d).unwrap();
    let riley = a.add_user("riley", "", Some("a long password"), Role::Member, None, &d).unwrap();
    let casey = a.add_user("casey", "", Some("a long password"), Role::Member, None, &d).unwrap();
    let g = a.add_group("Designers").unwrap();
    assert!(a.add_group(" designers ").is_err(), "names are unique, whatever the capitals");
    assert!(a.add_group("").is_err());
    let other = a.add_group("Staff").unwrap();
    assert!(a.rename_group(&other.id, "DESIGNERS").is_err());
    a.rename_group(&other.id, "Everyone here").unwrap();
    assert!(a.set_members(&g.id, &["nobody".into()]).is_err());
    a.set_members(&g.id, &[riley.id.clone(), riley.id.clone()]).unwrap();
    assert_eq!(a.group(&g.id).unwrap().members, [riley.id.clone()]);

    // A section only for the group: riley looks, casey doesn't see it, the admin changes.
    a.sections.push(Section { id: "s1".into(), name: "Design".into(), folder: d.join("design"), encrypt: false, sealed: false, writable: true, everyone: false, groups: vec![SectionGroup { id: g.id.clone(), writable: false }], quota_mb: 0 });
    let has = |a: &Accounts, u: &crate::accounts::User| a.roots_for(u).into_iter().find(|r| r.id == "s1").map(|r| r.writable);
    assert_eq!(has(&a, &riley), Some(false));
    assert_eq!(has(&a, &casey), None);
    assert_eq!(has(&a, &sam), Some(true));
    // In a second group that may change: riley changes.
    a.set_members(&other.id, &[riley.id.clone(), casey.id.clone()]).unwrap();
    a.sections[0].groups.push(SectionGroup { id: other.id.clone(), writable: true });
    assert_eq!(has(&a, &riley), Some(true));
    assert_eq!(has(&a, &casey), Some(true));

    // A folder shared with a group and with riley directly: listed once, to change when either allows it.
    a.give_group(&sam.id, "Projects", &g.id, false).unwrap();
    let shared = |a: &Accounts, u: &crate::accounts::User| a.roots_for(u).into_iter().filter(|r| r.kind == RootKind::Shared).collect::<Vec<_>>();
    assert_eq!(shared(&a, &riley).len(), 1);
    assert!(!shared(&a, &riley)[0].writable);
    assert!(shared(&a, &casey).is_empty());
    a.give(&sam.id, "Projects", &riley.id, true).unwrap();
    let both = shared(&a, &riley);
    assert_eq!(both.len(), 1, "listed once");
    assert!(both[0].writable, "the most generous wins");
    // Removing a member doesn't end the group's shares.
    a.remove_user(&casey.id).unwrap();
    assert!(a.shares.iter().any(|s| s.given_to_group(&g.id)));
    assert!(!a.group(&other.id).unwrap().members.contains(&casey.id), "a removed person leaves their groups");

    // Rights: off for the person or any of their groups; the smallest space limit; admins have all.
    assert_eq!(a.rights_of(&riley.id), Rights::default());
    a.groups.iter_mut().find(|x| x.id == g.id).unwrap().rights = Rights { download: false, space_mb: 50, ..Rights::default() };
    a.groups.iter_mut().find(|x| x.id == other.id).unwrap().rights = Rights { space_mb: 20, ..Rights::default() };
    a.users.iter_mut().find(|u| u.id == riley.id).unwrap().rights = Rights { upload: false, ..Rights::default() };
    let r = a.rights_of(&riley.id);
    assert!(!r.download && !r.upload && r.links && r.share && r.pad && r.empty_trash);
    assert_eq!(r.space_mb, 20);
    a.set_members(&other.id, &[sam.id.clone()]).unwrap();
    a.users.iter_mut().find(|u| u.id == sam.id).unwrap().rights = Rights { upload: false, download: false, links: false, share: false, pad: false, empty_trash: false, space_mb: 1 };
    assert_eq!(a.rights_of(&sam.id), Rights::default(), "admins always have every right");
    assert_eq!(a.rights_of(&riley.id).space_mb, 50);
    assert!(!a.rights_of("gone").upload, "nobody: nothing");

    // Filled by the directory: only groups marked so, by name, both ways.
    a.groups.iter_mut().find(|x| x.id == other.id).unwrap().directory = true;
    assert!(a.fill_groups(&riley.id, &["everyone HERE".into(), "Designers".into()]));
    assert!(a.in_group(&other.id, &riley.id));
    assert!(a.in_group(&g.id, &riley.id), "a group made by hand is left alone");
    assert!(a.fill_groups(&riley.id, &[]));
    assert!(!a.in_group(&other.id, &riley.id) && a.in_group(&g.id, &riley.id));
    assert!(!a.fill_groups(&riley.id, &[]), "nothing more to change");

    // Removing a group: its shares end, and a section only for groups never becomes one for everyone.
    a.remove_group(&g.id).unwrap();
    a.remove_group(&other.id).unwrap();
    assert!(a.shares.iter().all(|s| !s.given_to_group(&g.id)));
    assert!(!a.sections[0].everyone && a.sections[0].groups.is_empty());
    assert_eq!(has(&a, &riley), None, "only admins see it now");
    assert_eq!(has(&a, &sam), Some(true));
    assert_eq!(shared(&a, &riley).len(), 1, "the share to riley stays");
}

/// Mounts for groups follow the rules of sections for groups, for folders and FTP alike; mounts for
/// everyone and someone's own mounts stay as they were, and files of before keep their meaning.
#[test]
fn mounts_for_groups_follow_the_rules_of_sections() {
    use crate::accounts::{Accounts, Mount, MountKind, Role};
    use fileflop_shared::api::SectionGroup;
    let d = scratch("mount-groups");
    let mut a = Accounts::default();
    let sam = a.add_user("sam", "", Some("a long password"), Role::Admin, None, &d).unwrap();
    let alex = a.add_user("alex", "", Some("a long password"), Role::Admin, None, &d).unwrap();
    let riley = a.add_user("riley", "", Some("a long password"), Role::Member, None, &d).unwrap();
    let casey = a.add_user("casey", "", Some("a long password"), Role::Member, None, &d).unwrap();
    let look = a.add_group("Lookers").unwrap();
    let change = a.add_group("Changers").unwrap();
    a.set_members(&look.id, &[riley.id.clone(), casey.id.clone()]).unwrap();
    let mount = |id: &str, kind: MountKind, everyone: bool, owner: &str, writable: bool, groups: Vec<SectionGroup>| Mount { id: id.into(), name: id.into(), kind, folder: d.join(id), nfs_source: String::new(), ftp: Default::default(), s3: Default::default(), smb: Default::default(), encrypt: false, sealed: false, writable, everyone, owner: owner.into(), groups };
    let g = |id: &str, writable: bool| SectionGroup { id: id.into(), writable };
    a.mounts.push(mount("folder", MountKind::Folder, false, "", false, vec![g(&look.id, false), g(&change.id, true)]));
    a.mounts.push(mount("ftp", MountKind::Ftp, false, "", false, vec![g(&change.id, true)]));
    a.mounts.push(mount("all", MountKind::Folder, true, &sam.id, false, Vec::new()));
    a.mounts.push(mount("sams", MountKind::Ftp, false, &sam.id, true, Vec::new()));
    let root = |a: &Accounts, u: &crate::accounts::User, id: &str| a.roots_for(u).into_iter().find(|r| r.id == id).map(|r| r.writable);
    let ftp = |a: &Accounts, u: &crate::accounts::User, id: &str| a.remote_mounts_for(u).into_iter().find(|m| m.id == id).map(|m| m.writable);
    assert_eq!(root(&a, &riley, "folder"), Some(false), "a member of a group that looks");
    assert_eq!(ftp(&a, &riley, "ftp"), None);
    assert_eq!((root(&a, &sam, "folder"), ftp(&a, &sam, "ftp")), (Some(true), Some(true)), "admins always, and may change");
    assert_eq!(ftp(&a, &alex, "ftp"), Some(true), "any admin, not only who added it");
    // In a group that may change too: changing wins.
    a.set_members(&change.id, &[riley.id.clone()]).unwrap();
    assert_eq!((root(&a, &riley, "folder"), ftp(&a, &riley, "ftp")), (Some(true), Some(true)));
    assert_eq!((root(&a, &casey, "folder"), ftp(&a, &casey, "ftp")), (Some(false), None));
    // As they were: for everyone, as the mount says (admins too); someone's own, only theirs.
    assert_eq!((root(&a, &casey, "all"), root(&a, &sam, "all")), (Some(false), Some(false)));
    assert_eq!((ftp(&a, &sam, "sams"), ftp(&a, &alex, "sams"), ftp(&a, &riley, "sams")), (Some(true), None, None));
    // Removing the admin who added mounts keeps those for groups; removing a group leaves them to the
    // other groups, and never for everyone.
    a.remove_user(&alex.id).unwrap();
    assert_eq!(a.mounts.len(), 4);
    a.remove_group(&change.id).unwrap();
    assert_eq!((root(&a, &riley, "folder"), ftp(&a, &riley, "ftp"), ftp(&a, &sam, "ftp")), (Some(false), None, Some(true)));
    a.remove_group(&look.id).unwrap();
    assert_eq!((root(&a, &riley, "folder"), root(&a, &sam, "folder")), (None, Some(true)), "only admins now");
    assert!(a.mounts.iter().all(|m| m.groups.is_empty()) && !a.mounts[0].everyone);
    // A file of before, without groups: a mount for everyone and someone's own stay so.
    let text = format!(
        r#"{{ "users": [ {{ "id": "u1", "name": "sam", "display": "", "role": "Admin", "password": null, "links": [], "home": "/tmp/h/u1" }},
                       {{ "id": "u2", "name": "riley", "display": "", "role": "Member", "password": null, "links": [], "home": "/tmp/h/u2" }} ],
  "mounts": [ {{ "id": "m1", "name": "Disk", "kind": "Folder", "folder": "/tmp/disk", "writable": true, "everyone": true, "owner": "u1" }},
              {{ "id": "m2", "name": "Mine", "kind": "Ftp", "writable": true, "everyone": false, "owner": "u1" }} ] }}"#
    );
    let old: Accounts = serde_json::from_str(&text).unwrap();
    let (u1, u2) = (old.user("u1").unwrap().clone(), old.user("u2").unwrap().clone());
    assert_eq!((root(&old, &u2, "m1"), ftp(&old, &u1, "m2"), ftp(&old, &u2, "m2")), (Some(true), Some(true), None));
    assert!(old.mounts.iter().all(|m| m.groups.is_empty() && !m.for_groups()));
}

/// Accounts written before full names, e-mail, company, note and the dates were kept: they load, nothing
/// is made up for them, and they keep working.
#[test]
fn accounts_without_the_details_still_load() {
    use crate::accounts::Accounts;
    let hash = crate::accounts::hash_password("a long password").unwrap();
    let text = format!(
        r#"{{ "users": [
    {{ "id": "u1", "name": "sam", "display": "Sam", "role": "Admin", "password": "{hash}", "links": [], "home": "/tmp/h/u1", "disabled": false }},
    {{ "id": "u2", "name": "riley", "display": "", "role": "Member", "password": "{hash}", "links": [{{ "kind": "Ldap", "id": "entryuuid:1" }}], "home": "/tmp/h/u2" }}
  ] }}"#
    );
    let a: Accounts = serde_json::from_str(&text).expect("an accounts file without the details loads");
    assert_eq!(a.users.len(), 2);
    for u in &a.users {
        assert!(u.email.is_empty() && u.company.is_empty() && u.note.is_empty() && u.ends_on.is_empty());
        assert_eq!((u.made, u.last_sign_in), (0, 0), "not known, rather than made up");
        assert!(u.works());
    }
    assert!(a.check_password("riley", "a long password").is_ok());
    let written = serde_json::to_string(&a).unwrap();
    let back: Accounts = serde_json::from_str(&written).unwrap();
    assert!(back.check_password("sam", "a long password").is_ok());
}

#[test]
fn an_account_ends_after_its_last_day() {
    use crate::accounts::{today, Accounts, Details, Role};
    use crate::ldap::Person;
    use crate::oidc::Identity;
    let d = scratch("ends-on");
    let day = |s: &str| chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap();
    let mut a = Accounts::default();
    let sam = a.add_user("sam", "Sam", Some("long enough"), Role::Admin, None, &d).unwrap();
    assert!(sam.made > 0, "a new account knows when it was made");
    let riley = a.add_person("riley", "Riley", "long enough", Role::Member, &d).unwrap();
    let details = |ends_on: &str| Details { display: "Riley Reader".into(), email: "riley@example.com".into(), company: "Example Ltd".into(), note: "Starts in March".into(), ends_on: ends_on.into() };

    // The last day itself still works; the day after doesn't.
    a.set_details(&riley.id, details("2027-03-31")).unwrap();
    let r = a.user(&riley.id).unwrap().clone();
    assert_eq!((r.display.as_str(), r.email.as_str(), r.company.as_str(), r.note.as_str()), ("Riley Reader", "riley@example.com", "Example Ltd", "Starts in March"));
    assert!(!r.ended_by(day("2027-03-31")));
    assert!(r.ended_by(day("2027-04-01")));

    // Typed wrong: refused, and nothing changes.
    assert!(a.set_details(&riley.id, details("31.03.2027")).is_err());
    assert!(a.set_details(&riley.id, details("2027-02-30")).is_err());
    assert!(a.set_details(&riley.id, Details { email: "not an address".into(), ..details("") }).is_err());
    assert_eq!(a.user(&riley.id).unwrap().ends_on, "2027-03-31");

    // A day already gone: no sign-in by any way in, said plainly.
    let yesterday = (today() - chrono::Days::new(1)).format("%Y-%m-%d").to_string();
    a.set_details(&riley.id, details(&yesterday)).unwrap();
    let r = a.user(&riley.id).unwrap().clone();
    assert!(r.ended() && !r.works());
    let said = a.check_password("riley", "long enough").unwrap_err();
    assert!(said.starts_with("This account ended on ") && said.contains("Ask an admin"), "{said}");
    assert_eq!(a.check_password("riley", "wrong password").unwrap_err(), crate::accounts::WRONG, "a wrong password still learns nothing");
    let who = Identity { issuer: "https://login.example.org".into(), subject: "abc".into(), name: "Riley".into(), email: String::new(), email_unchecked: false, groups: None, username: None, join_value: None };
    a.users.iter_mut().find(|u| u.id == riley.id).unwrap().links.push(crate::accounts::Linked::Oidc { issuer: who.issuer.clone(), subject: who.subject.clone(), join: None, groups: None });
    assert!(a.user_for_identity(&who, &d).unwrap_err().starts_with("This account ended"));
    let person = Person { id: "entryuuid:1".into(), dn: "uid=riley,dc=example,dc=com".into(), display: "Riley".into(), email: String::new(), company: String::new(), admin: None, maintainer: None, auditlog_group: None, groups: None, username: String::new(), join_value: String::new() };
    a.users.iter_mut().find(|u| u.id == riley.id).unwrap().links.push(crate::accounts::Linked::ldap(&person.id));
    assert!(a.user_for_ldap("riley", &person, &d).unwrap_err().starts_with("This account ended"));
    // Given more time, they are back.
    a.set_details(&riley.id, details("")).unwrap();
    assert!(a.check_password("riley", "long enough").is_ok());

    // The last admin can't be given a day already gone (a later one is fine); with a second admin, they can.
    assert!(a.set_details(&sam.id, Details { ends_on: yesterday.clone(), ..Default::default() }).is_err());
    assert!(a.user(&sam.id).unwrap().works());
    a.set_details(&sam.id, Details { display: "Sam".into(), ends_on: "2999-01-01".into(), ..Default::default() }).unwrap();
    a.set_role(&riley.id, Role::Admin).unwrap();
    a.set_details(&sam.id, Details { ends_on: yesterday.clone(), ..Default::default() }).unwrap();
    // And an admin past their day doesn't count as the one left.
    assert!(a.set_role(&riley.id, Role::Member).is_err());
    assert!(a.set_disabled(&riley.id, true).is_err());
}

#[test]
fn providers_fill_in_name_and_address_but_never_overwrite() {
    use crate::accounts::{Accounts, Details, Role};
    use crate::ldap::Person;
    use crate::oidc::Identity;
    let d = scratch("fill-in");
    let mut a = Accounts::default();
    a.add_user("sam", "", Some("long enough"), Role::Admin, None, &d).unwrap();
    a.provider.create_accounts = true;
    let who = Identity { issuer: "https://login.example.org".into(), subject: "abc".into(), name: "Riley Reader".into(), email: "riley@example.com".into(), email_unchecked: false, groups: None, username: None, join_value: None };
    let riley = a.user_for_identity(&who, &d).unwrap();
    assert_eq!((riley.display.as_str(), riley.email.as_str()), ("Riley Reader", "riley@example.com"));
    // What an admin typed stays.
    a.set_details(&riley.id, Details { display: "R. Reader".into(), email: "reader@example.com".into(), ..Default::default() }).unwrap();
    let again = a.user_for_identity(&who, &d).unwrap();
    assert_eq!((again.display.as_str(), again.email.as_str()), ("R. Reader", "reader@example.com"));
    // Empty again: filled in. A "name" that is only the address isn't taken as a full name.
    a.set_details(&riley.id, Details::default()).unwrap();
    let only_mail = Identity { name: "riley@example.com".into(), ..who.clone() };
    let again = a.user_for_identity(&only_mail, &d).unwrap();
    assert_eq!((again.display.as_str(), again.email.as_str()), ("", "riley@example.com"));
    // The directory too.
    a.ldap.create_accounts = true;
    let casey = Person { id: "entryuuid:9".into(), dn: "uid=casey,dc=example,dc=com".into(), display: "Casey Example".into(), email: "casey@example.com".into(), company: String::new(), admin: None, maintainer: None, auditlog_group: None, groups: None, username: String::new(), join_value: String::new() };
    let c = a.user_for_ldap("casey", &casey, &d).unwrap();
    assert_eq!((c.display.as_str(), c.email.as_str()), ("Casey Example", "casey@example.com"));
    a.set_details(&c.id, Details::default()).unwrap();
    let c = a.user_for_ldap("casey", &casey, &d).unwrap();
    assert_eq!((c.display.as_str(), c.email.as_str()), ("Casey Example", "casey@example.com"));
}

#[test]
fn directory_people_find_their_account() {
    use crate::accounts::{Accounts, Linked, Role};
    use crate::ldap::Person;
    use crate::oidc::Identity;
    let d = scratch("ldap-accounts");
    let mut a = Accounts::default();
    let sam = a.add_user("sam", "", Some("long enough"), Role::Admin, None, &d).unwrap();
    let alice_local = a.add_user("alice", "", Some("long enough"), Role::Member, None, &d).unwrap();
    let alice = Person { id: "entryuuid:1111".into(), dn: "uid=alice,ou=people,dc=example,dc=com".into(), display: "Alice Example".into(), email: String::new(), company: String::new(), admin: None, maintainer: None, auditlog_group: None, groups: None, username: String::new(), join_value: String::new() };

    // Nobody new gets in unless the admin allowed it.
    assert!(a.user_for_ldap("alice", &alice, &d).is_err());
    assert_eq!(a.users.len(), 2);

    // Allowed, but not joining by name: a new account, with a free name; the local "alice" stays apart.
    a.ldap.create_accounts = true;
    let dir_alice = a.user_for_ldap("Alice", &alice, &d).unwrap();
    assert_eq!(dir_alice.name, "alice2", "a directory person can't take over an account by its name");
    assert_ne!(dir_alice.id, alice_local.id);
    assert!(dir_alice.password.is_none() && dir_alice.has_ldap() && !dir_alice.is_admin());
    assert_eq!(a.user_for_ldap("alice", &alice, &d).unwrap().id, dir_alice.id, "found again by the link");
    assert!(a.user(&alice_local.id).unwrap().links.is_empty());

    // Joining by name, when switched on: only an account without a directory link yet, and without a Fileflop
    // password of its own.
    let mut b = Accounts::default();
    let sam_admin = b.add_user("sam", "", Some("long enough"), Role::Admin, None, &d).unwrap();
    let bob_local = b.add_user("bob", "", None, Role::Member, None, &d).unwrap();
    let bob = Person { id: "entryuuid:2222".into(), dn: "uid=bob,ou=people,dc=example,dc=com".into(), display: "Bob".into(), email: String::new(), company: String::new(), admin: None, maintainer: None, auditlog_group: None, groups: None, username: String::new(), join_value: String::new() };
    b.ldap.join_by_name = true;
    let joined = b.user_for_ldap("bob", &bob, &d).unwrap();
    assert_eq!(joined.id, bob_local.id);
    // An account with a password, an admin's here, is never joined by its name: no way in, and no second
    // account of that name.
    let sam_entry = Person { id: "entryuuid:5555".into(), dn: "uid=sam,ou=people,dc=example,dc=com".into(), display: "Sam".into(), email: String::new(), company: String::new(), admin: Some(false), maintainer: None, auditlog_group: None, groups: None, username: String::new(), join_value: String::new() };
    assert!(b.user_for_ldap("sam", &sam_entry, &d).is_err());
    b.ldap.create_accounts = true;
    let other = b.user_for_ldap("sam", &sam_entry, &d).unwrap();
    assert_ne!(other.id, sam_admin.id);
    assert_ne!(other.name, "sam", "a free name of its own");
    assert!(!other.is_admin() && b.user(&sam_admin.id).unwrap().links.is_empty() && b.user(&sam_admin.id).unwrap().is_admin());
    assert_eq!(b.users.iter().filter(|u| u.name == "sam").count(), 1);
    b.ldap.create_accounts = false;
    let other_bob = Person { id: "entryuuid:3333".into(), ..bob.clone() };
    assert!(b.user_for_ldap("bob", &other_bob, &d).is_err(), "a second directory person doesn't join the same account");

    // The same person through OpenID Connect and LDAP: two accounts when not linked, one when linked.
    let who = Identity { issuer: "https://login.example.org".into(), subject: "abc".into(), name: "Carol".into(), email: String::new(), email_unchecked: false, groups: None, username: None, join_value: None };
    let carol = Person { id: "entryuuid:4444".into(), dn: "uid=carol,ou=people,dc=example,dc=com".into(), display: "Carol".into(), email: String::new(), company: String::new(), admin: None, maintainer: None, auditlog_group: None, groups: None, username: String::new(), join_value: String::new() };
    a.provider.create_accounts = true;
    let by_oidc = a.user_for_identity(&who, &d).unwrap();
    let by_ldap = a.user_for_ldap("carol", &carol, &d).unwrap();
    assert_ne!(by_oidc.id, by_ldap.id, "not linked: two accounts");
    a.remove_user(&by_ldap.id).unwrap();
    a.link_ldap(&by_oidc.id, &carol).unwrap();
    assert_eq!(a.user_for_ldap("carol", &carol, &d).unwrap().id, by_oidc.id, "linked: one account");
    assert_eq!(a.user_for_identity(&who, &d).unwrap().id, by_oidc.id);
    assert!(a.link_ldap(&sam.id, &carol).is_err(), "one directory person, one account");
    // Saved and read back, both links are there.
    let back: Accounts = serde_json::from_str(&serde_json::to_string(&a).unwrap()).unwrap();
    let u = back.user(&by_oidc.id).unwrap();
    assert!(u.has_oidc() && u.has_ldap());
    assert!(u.links.contains(&Linked::ldap("entryuuid:4444")));
    // Unlinking takes one way in away and leaves the other.
    a.unlink(&by_oidc.id, true).unwrap();
    assert!(a.user(&by_oidc.id).unwrap().has_oidc() && !a.user(&by_oidc.id).unwrap().has_ldap());

    // A switched-off account can't sign in by any way.
    a.set_disabled(&dir_alice.id, true).unwrap();
    assert!(a.user_for_ldap("alice", &alice, &d).is_err());
    a.set_disabled(&by_oidc.id, true).unwrap();
    assert!(a.user_for_identity(&who, &d).is_err());
    a.set_disabled(&alice_local.id, true).unwrap();
    assert!(a.check_password("alice", "long enough").is_err());

    // With an admin group, the role follows it; the last admin is never made a member.
    let dave = Person { id: "entryuuid:5555".into(), dn: "uid=dave,ou=people,dc=example,dc=com".into(), display: "Dave".into(), email: String::new(), company: String::new(), admin: Some(true), maintainer: None, auditlog_group: None, groups: None, username: String::new(), join_value: String::new() };
    let dave_user = a.user_for_ldap("dave", &dave, &d).unwrap();
    assert!(dave_user.is_admin());
    let both = Person { maintainer: Some(true), ..dave.clone() };
    assert_eq!(a.user_for_ldap("dave", &both, &d).unwrap().role, Role::Admin);
    let ops = Person { admin: Some(false), ..both };
    assert_eq!(a.user_for_ldap("dave", &ops, &d).unwrap().role, Role::Maintainer);
    let dave_out = Person { admin: Some(false), maintainer: Some(false), ..dave.clone() };
    assert!(!a.user_for_ldap("dave", &dave_out, &d).unwrap().is_admin());
    a.set_role(&sam.id, Role::Member).unwrap_err();
    let mut c = Accounts::default();
    c.ldap.create_accounts = true;
    let only = c.user_for_ldap("dave", &dave, &d).unwrap();
    assert!(only.is_admin());
    assert!(c.user_for_ldap("dave", &dave_out, &d).unwrap().is_admin(), "the only admin stays one");
}

// ───────── one account for sign-in at the organisation and through the directory (plan 027) ─────────

mod join {
    use super::scratch;
    use crate::accounts::{Accounts, Linked, Role, User};
    use crate::ldap::{Failure, Found, JoinLookup, Person};
    use crate::oidc::Identity;
    use std::cell::RefCell;
    use std::path::Path;

    const ISSUER: &str = "https://login.example.org";

    /// Accounts with an admin who has a password, the provider and the directory on, and the join on.
    fn joining() -> Accounts {
        let mut a = Accounts::default();
        a.add_user("sam", "", Some("long enough"), Role::Admin, None, Path::new("/nowhere")).unwrap();
        a.provider.enabled = true;
        a.provider.config.issuer = ISSUER.into();
        a.provider.config.client_id = "fileflop".into();
        a.ldap.enabled = true;
        a.ldap.join_provider = true;
        a
    }

    fn who(subject: &str, join: Option<&str>) -> Identity {
        Identity { issuer: ISSUER.into(), subject: subject.into(), name: "Alice Example".into(), email: "alice@example.com".into(), email_unchecked: false, groups: None, username: None, join_value: join.map(str::to_string) }
    }

    fn entry(id: &str, join: &str) -> Person {
        Person { id: id.into(), dn: "uid=alice,ou=people,dc=example,dc=com".into(), display: "Alice Example".into(), email: String::new(), company: String::new(), admin: None, maintainer: None, auditlog_group: None, groups: None, username: String::new(), join_value: join.into() }
    }

    /// A sign-in through the provider as the server makes it: the directory is asked (through `look`)
    /// without holding the accounts, then the account is found, joined or made.
    fn provider_sign_in(m: &crate::http::Lock<Accounts>, who: &Identity, look: JoinLookup, homes: &Path) -> Result<(User, bool), String> {
        let entry = crate::ldap::entry_for_provider(m, who, look);
        m.lock().unwrap().user_for_identity_joined(who, entry.as_ref(), homes)
    }

    fn links(u: &User) -> (usize, usize) {
        (u.links.iter().filter(|l| matches!(l, Linked::Oidc { .. })).count(), u.links.iter().filter(|l| matches!(l, Linked::Ldap { .. })).count())
    }

    fn in_groups(subject: &str, groups: Option<&[&str]>) -> Identity {
        Identity { groups: groups.map(|g| g.iter().map(|s| s.to_string()).collect()), ..who(subject, None) }
    }

    #[test]
    fn oidc_access_follows_current_claim_and_keeps_manual_audit_grants() {
        use fileflop_shared::env::*;
        let d = scratch("oidc-access");
        let mut a = joining();
        a.ldap.join_provider = false;
        a.provider.create_accounts = true;
        crate::env::apply(&mut a, &crate::env::Env::of(&[
            (OIDC_ADMIN_GROUP, "admins"), (OIDC_MAINTAINER_GROUP, "ops"),
            (OIDC_AUDITLOG_GROUP, "readers"), (LDAP_AUDITLOG_GROUP, "cn=readers"),
        ]));
        assert!(a.groups_scope());
        assert_eq!(a.ldap.auditlog_group, "cn=readers");
        let u = a.user_for_identity(&in_groups("one", Some(&["admins", "ops"])), &d).unwrap();
        assert!(u.is_full_admin() && a.may_read_audit_log(&u.id));
        let u = a.user_for_identity(&in_groups("one", Some(&["ops"])), &d).unwrap();
        assert_eq!(u.role, Role::Maintainer);
        assert!(!a.may_read_audit_log(&u.id));
        let u = a.user_for_identity(&in_groups("one", Some(&["readers"])), &d).unwrap();
        assert_eq!(u.role, Role::Member);
        assert!(a.may_read_audit_log(&u.id) && !u.audit_log);
        a.user_for_identity(&in_groups("one", None), &d).unwrap();
        assert!(!a.may_read_audit_log(&u.id));
        a.users.iter_mut().find(|x| x.id == u.id).unwrap().audit_log = true;
        a.user_for_identity(&in_groups("one", Some(&[])), &d).unwrap();
        assert!(a.may_read_audit_log(&u.id));
    }

    #[test]
    fn linked_oidc_refreshes_directory_grants_and_requires_a_verified_entry() {
        let d = scratch("joined-access");
        let mut a = joining();
        a.ldap.create_accounts = true;
        a.ldap.admin_group = "admins".into();
        a.ldap.auditlog_group = "readers".into();
        a.provider.maintainer_group = "ops".into();
        let mut p = entry("guid:1", "alice");
        p.admin = Some(true);
        p.auditlog_group = Some("readers".into());
        let id = a.user_for_ldap_joined("alice", &p, &d).unwrap().0.id;
        let login = Identity { groups: Some(vec!["ops".into()]), ..who("one", Some("alice")) };
        let u = a.user_for_identity_joined(&login, Some(&p), &d).unwrap().0;
        assert!(u.is_full_admin() && u.id == id);
        assert!(a.join_lookup_for(&login).is_some());
        assert!(a.user_for_identity_joined(&login, None, &d).is_err());
        p.admin = Some(false);
        let u = a.user_for_identity_joined(&login, Some(&p), &d).unwrap().0;
        assert_eq!(u.role, Role::Maintainer);
        assert!(a.may_read_audit_log(&id));
        p.auditlog_group = None;
        let u = a.user_for_ldap_joined("alice", &p, &d).unwrap().0;
        assert_eq!(u.role, Role::Maintainer);
        assert!(!a.may_read_audit_log(&id));
        let u = a.user_for_identity_joined(&who("one", Some("alice")), Some(&p), &d).unwrap().0;
        assert_eq!(u.role, Role::Member);
    }

    #[test]
    fn only_certain_groups_may_sign_in_at_the_provider() {
        use crate::accounts::NOT_IN_GROUP;
        let d = scratch("provider-groups");
        let mut a = joining();
        a.ldap.join_provider = false;
        a.provider.create_accounts = true;
        // Empty: everyone the provider vouches for, with or without the claim.
        assert!(a.user_for_identity(&in_groups("s0", None), &d).is_ok());
        a.provider.groups = "Staff, Design".into();
        let people = a.users.len();
        for (case, groups) in [("no claim", None), ("no group", Some(&[][..])), ("other groups", Some(&["Sales", "staff-old"][..]))] {
            assert_eq!(a.user_for_identity(&in_groups("s1", groups), &d).unwrap_err(), NOT_IN_GROUP, "{case}");
        }
        assert_eq!(a.users.len(), people, "no account is made for someone refused");
        // One of them, whatever the capitals and spaces around it.
        let riley = a.user_for_identity(&in_groups("s1", Some(&["Sales", "  STAFF "])), &d).unwrap();
        assert_eq!(a.users.len(), people + 1);
        // Refused later, with the account there: at every sign-in.
        a.provider.groups = "design".into();
        assert_eq!(a.user_for_identity(&in_groups("s1", Some(&["staff"])), &d).unwrap_err(), NOT_IN_GROUP);
        assert_eq!(a.user_for_identity(&in_groups("s1", Some(&["Design"])), &d).unwrap().id, riley.id);
        // Signing in with a Fileflop password isn't affected (the first admin's, or one a person set), but a
        // password doesn't open the provider's way in.
        a.set_password(&riley.id, "a long password").unwrap();
        assert!(a.check_password(&riley.name, "a long password").is_ok());
        assert_eq!(a.user_for_identity(&in_groups("s1", None), &d).unwrap_err(), NOT_IN_GROUP);
        // The groups claim still fills the groups filled at sign-in.
        let g = a.add_group("Design").unwrap();
        a.groups.iter_mut().find(|x| x.id == g.id).unwrap().directory = true;
        a.user_for_identity(&in_groups("s1", Some(&["design"])), &d).unwrap();
        assert!(a.in_group(&g.id, &riley.id));
    }

    #[test]
    fn people_named_one_by_one_may_sign_in_at_the_provider() {
        use crate::accounts::NOT_IN_GROUP;
        let d = scratch("provider-people");
        let mut a = joining();
        a.ldap.join_provider = false;
        a.provider.create_accounts = true;
        let named = |subject: &str, username: Option<&str>, groups: Option<&[&str]>| Identity { username: username.map(str::to_string), ..in_groups(subject, groups) };
        // Only people named, no groups: them, and nobody else.
        a.provider.users = vec!["Alice".into(), "bob@example.com".into()];
        assert!(a.user_for_identity(&named("s1", Some("alice@example.com"), None), &d).is_ok(), "a short name is that name at any domain");
        assert!(a.user_for_identity(&named("s2", Some("BOB@example.com"), None), &d).is_ok());
        let people = a.users.len();
        for (case, who) in [("another domain", Some("bob@example.org")), ("a whole name listed, a short one given", Some("bob")), ("someone else", Some("casey")), ("no claim", None), ("a longer name", Some("alice2"))] {
            assert_eq!(a.user_for_identity(&named("s3", who, Some(&["staff"])), &d).unwrap_err(), NOT_IN_GROUP, "{case}");
        }
        assert_eq!(a.users.len(), people, "no account is made for someone refused");
        // Groups too: either is enough.
        a.provider.groups = "staff".into();
        assert!(a.user_for_identity(&named("s3", Some("casey"), Some(&["staff"])), &d).is_ok());
        assert!(a.user_for_identity(&named("s1", Some("alice"), None), &d).is_ok());
        assert_eq!(a.user_for_identity(&named("s4", Some("drew"), Some(&["sales"])), &d).unwrap_err(), NOT_IN_GROUP);
        // Taken off the list: refused at the next sign-in, with the account there.
        a.provider.users.clear();
        assert_eq!(a.user_for_identity(&named("s1", Some("alice"), None), &d).unwrap_err(), NOT_IN_GROUP);
    }

    #[test]
    fn the_list_of_people_is_tidied_and_checked() {
        use crate::accounts::{listed, user_list};
        let v = |n: &[&str]| n.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(user_list(&v(&[" alice ", "", "ALICE", "bob@example.com"])).unwrap(), v(&["alice", "bob@example.com"]));
        for bad in ["a\nb", "@example.com", &"x".repeat(201)] {
            assert!(user_list(&v(&[bad])).is_err(), "{bad:?}");
        }
        assert!(!listed(&v(&["alice"]), "") && !listed(&v(&["alice"]), "@example.com") && !listed(&[], "alice"));
        assert!(!listed(&v(&[" "]), "@example.com"), "an empty entry is nobody");
    }

    #[test]
    fn the_scope_groups_is_asked_only_when_groups_are_wanted() {
        let mut a = joining();
        assert!(a.provider.groups_scope, "on unless switched off");
        assert!(!a.groups_scope(), "nothing wants groups");
        a.add_group("Made by hand").unwrap();
        assert!(!a.groups_scope());
        a.provider.groups = " , ".into();
        assert!(!a.groups_scope(), "only commas: no group");
        a.provider.groups = "staff".into();
        assert!(a.groups_scope());
        a.provider.groups_scope = false;
        assert!(!a.groups_scope(), "never when switched off");
        a.provider.groups_scope = true;
        a.provider.groups.clear();
        a.groups[0].directory = true;
        assert!(a.groups_scope(), "a group filled at sign-in wants them too");
        // Files of before: the switch is on.
        let old: Accounts = serde_json::from_str(r#"{"provider":{"enabled":true,"config":{"issuer":"https://login.example.org","client_id":"fileflop","client_secret":""},"create_accounts":false}}"#).unwrap();
        assert!(old.provider.groups_scope && old.provider.groups.is_empty());
    }

    #[test]
    fn the_joined_path_refuses_who_isnt_in_a_group_too() {
        let d = scratch("join-groups");
        crate::store::TEST_ROOT.with(|r| *r.borrow_mut() = Some(d.to_path_buf()));
        let homes = crate::store::homes_dir();
        let mut a = joining();
        a.ldap.create_accounts = true;
        a.provider.create_accounts = true;
        a.provider.groups = "staff".into();
        let alice = entry("entryuuid:1", "alice");
        let (dir, _) = a.user_for_ldap_joined("alice", &alice, &d).unwrap();
        let m = crate::http::Lock::new(a);
        let asked = RefCell::new(0);
        let look = |_: &crate::ldap::Settings, _: &str| {
            *asked.borrow_mut() += 1;
            Ok(Found::One(alice.clone()))
        };
        let outside = Identity { groups: Some(vec!["sales".into()]), ..who("sub-1", Some("alice")) };
        let e = crate::ldap::provider_sign_in(&m, &outside, &look, &homes).unwrap_err();
        assert_eq!(e, crate::accounts::NOT_IN_GROUP);
        assert_eq!(*asked.borrow(), 0, "the directory isn't even asked");
        {
            let a = m.lock().unwrap();
            assert_eq!(a.users.len(), 2, "no account made");
            assert_eq!(links(a.user(&dir.id).unwrap()), (0, 1), "and no join");
        }
        let inside = Identity { groups: Some(vec!["Staff".into()]), ..outside };
        let u = crate::ldap::provider_sign_in(&m, &inside, &look, &homes).unwrap();
        assert_eq!(u.id, dir.id, "in the group: joined as before");
        // The log notes the reason, never the groups.
        crate::log::refused(&Accounts::default(), "", "192.0.2.7", &crate::log::refusal_detail(&e, "at the organisation"));
        let events = crate::log::read(&crate::log::Filter::default(), None, 100).events;
        let e = events.iter().find(|e| e.from == "192.0.2.7").expect("noted");
        assert_eq!(e.detail, "at the organisation: not one of the people or groups that may sign in");
        assert_eq!(crate::log::refusal_detail(crate::accounts::NOT_IN_GROUP, ""), "not one of the people or groups that may sign in");
        assert_eq!(crate::log::refusal_detail(crate::accounts::WRONG, ""), "");
        assert_eq!(crate::log::refusal_detail("anything else", "at the organisation"), "at the organisation");
        assert!(!format!("{events:?}").contains("sales"));
        crate::store::TEST_ROOT.with(|r| *r.borrow_mut() = None);
    }

    // ── "Others may ask for access" (plan 058) ──

    /// Accounts as `joining` with the provider limited to the group "staff", accounts made at the first
    /// sign-in, the switch on, and the files in `d`.
    fn asking(d: &Path) -> (crate::http::Lock<Accounts>, std::path::PathBuf) {
        crate::store::TEST_ROOT.with(|r| *r.borrow_mut() = Some(d.to_path_buf()));
        let mut a = joining();
        a.ldap.join_provider = false;
        a.provider.create_accounts = true;
        a.ldap.create_accounts = true;
        a.provider.groups = "staff".into();
        a.ldap.member_group = "cn=staff,ou=groups,dc=example,dc=com".into();
        a.approval = true;
        (crate::http::Lock::new(a), crate::store::homes_dir())
    }

    fn nobody(_: &crate::ldap::Settings, _: &str) -> Result<Found, Failure> {
        Ok(Found::Nobody)
    }

    fn waiting(m: &crate::http::Lock<Accounts>) -> Vec<User> {
        m.lock().unwrap().users.iter().filter(|u| u.waiting).cloned().collect()
    }

    #[test]
    fn someone_outside_the_groups_waits_for_approval_at_the_provider() {
        use crate::accounts::{NOT_IN_GROUP, WAITING};
        let d = scratch("ask-provider");
        let (m, homes) = asking(&d);
        let outside = in_groups("s1", Some(&["sales"]));
        assert_eq!(crate::ldap::provider_sign_in(&m, &outside, &nobody, &homes).unwrap_err(), WAITING);
        // Kept (saved), a member with what the provider said, switched off for older Fileflops, no folder yet.
        let saved = Accounts::load();
        let w = saved.users.iter().find(|u| u.waiting).expect("a waiting account is saved").clone();
        assert!(w.disabled && !w.is_admin() && w.has_oidc() && !w.approved);
        assert_eq!((w.display.as_str(), w.email.as_str()), ("Alice Example", "alice@example.com"));
        assert!(!w.home.exists(), "no folder before approval");
        assert_eq!(w.may_come_in().unwrap_err(), WAITING);
        // Again: the same words, nothing new.
        assert_eq!(crate::ldap::provider_sign_in(&m, &outside, &nobody, &homes).unwrap_err(), WAITING);
        assert_eq!(Accounts::load().users.len(), 2, "sam and the one waiting");
        // A group member and someone named come straight in, the switch on.
        assert!(!crate::ldap::provider_sign_in(&m, &in_groups("s2", Some(&["Staff"])), &nobody, &homes).unwrap().waiting);
        m.lock().unwrap().provider.users = vec!["drew".into()];
        let drew = Identity { username: Some("drew".into()), ..in_groups("s3", None) };
        assert!(crate::ldap::provider_sign_in(&m, &drew, &nobody, &homes).is_ok());
        assert_eq!(waiting(&m).len(), 1);
        // Nowhere usable or offered while waiting.
        {
            let mut a = m.lock().unwrap();
            let sam = a.users.iter().find(|u| u.name == "sam").unwrap().id.clone();
            assert!(!a.user(&w.id).unwrap().works());
            assert!(a.clone().give(&sam, "Projects", &w.id, false).is_err(), "nobody shares with them");
            let g = a.add_group("Team").unwrap();
            assert!(a.set_members(&g.id, std::slice::from_ref(&w.id)).is_err(), "nor puts them in a group");
            assert!(a.set_disabled(&w.id, false).is_err(), "switching them on isn't approving them");
        }
        // Approved: in at the next sign-in, the folder made, and still in a group of none.
        let u = m.lock().unwrap().approve(&w.id).unwrap();
        assert!(u.approved && !u.waiting && !u.disabled);
        let back = crate::ldap::provider_sign_in(&m, &outside, &nobody, &homes).unwrap();
        assert_eq!(back.id, w.id);
        assert!(back.home.is_dir(), "the folder is there now");
        assert!(crate::ldap::provider_sign_in(&m, &in_groups("s1", None), &nobody, &homes).is_ok(), "no groups at all: still in");
        // An account of before that isn't approved stays out, as it was.
        m.lock().unwrap().provider.users.clear();
        assert_eq!(crate::ldap::provider_sign_in(&m, &drew, &nobody, &homes).unwrap_err(), NOT_IN_GROUP);
        assert!(m.lock().unwrap().approve(&w.id).is_err(), "only someone waiting is approved");
        crate::store::TEST_ROOT.with(|r| *r.borrow_mut() = None);
    }

    #[test]
    fn someone_refused_doesnt_ask_again_until_let() {
        use crate::accounts::{NOT_IN_GROUP, WAITING};
        let d = scratch("ask-refused");
        let (m, homes) = asking(&d);
        let outside = in_groups("s1", Some(&["sales"]));
        assert_eq!(crate::ldap::provider_sign_in(&m, &outside, &nobody, &homes).unwrap_err(), WAITING);
        let w = waiting(&m).remove(0);
        let gone = m.lock().unwrap().refuse(&w.id).unwrap();
        assert_eq!(gone.id, w.id);
        assert!(m.lock().unwrap().user(&w.id).is_none(), "the account is gone");
        let people = m.lock().unwrap().users.len();
        assert_eq!(crate::ldap::provider_sign_in(&m, &outside, &nobody, &homes).unwrap_err(), NOT_IN_GROUP);
        assert_eq!(m.lock().unwrap().users.len(), people, "nothing made");
        // (The provider's address with or without its last slash is the same provider.)
        let slash = Identity { issuer: format!("{}/", outside.issuer), ..outside.clone() };
        assert_eq!(crate::ldap::provider_sign_in(&m, &slash, &nobody, &homes).unwrap_err(), NOT_IN_GROUP);
        assert_eq!(m.lock().unwrap().refused.len(), 1);
        m.lock().unwrap().let_ask_again();
        assert_eq!(crate::ldap::provider_sign_in(&m, &outside, &nobody, &homes).unwrap_err(), WAITING, "on the list again");
        // Refused, then put in a group: in, and off the refused list.
        let w = waiting(&m).remove(0);
        m.lock().unwrap().refuse(&w.id).unwrap();
        let inside = in_groups("s1", Some(&["staff"]));
        assert!(!crate::ldap::provider_sign_in(&m, &inside, &nobody, &homes).unwrap().waiting);
        assert!(m.lock().unwrap().refused.is_empty());
        crate::store::TEST_ROOT.with(|r| *r.borrow_mut() = None);
    }

    #[test]
    fn someone_waiting_who_joins_a_group_comes_in() {
        let d = scratch("ask-joins");
        let (m, homes) = asking(&d);
        let outside = in_groups("s1", Some(&["sales"]));
        crate::ldap::provider_sign_in(&m, &outside, &nobody, &homes).unwrap_err();
        let w = waiting(&m).remove(0);
        let u = crate::ldap::provider_sign_in(&m, &in_groups("s1", Some(&["sales", "staff"])), &nobody, &homes).unwrap();
        assert_eq!(u.id, w.id);
        assert!(!u.waiting && !u.disabled && !u.approved);
        assert!(Accounts::load().user(&w.id).is_some_and(|u| !u.waiting), "saved");
        crate::store::TEST_ROOT.with(|r| *r.borrow_mut() = None);
    }

    #[test]
    fn with_nothing_named_every_new_person_waits() {
        use crate::accounts::WAITING;
        let d = scratch("ask-open");
        let (m, homes) = asking(&d);
        m.lock().unwrap().provider.groups.clear();
        m.lock().unwrap().approval = false;
        let before = crate::ldap::provider_sign_in(&m, &in_groups("s1", None), &nobody, &homes).unwrap();
        m.lock().unwrap().approval = true;
        assert_eq!(crate::ldap::provider_sign_in(&m, &in_groups("s1", None), &nobody, &homes).unwrap().id, before.id, "an account of before comes in");
        assert_eq!(crate::ldap::provider_sign_in(&m, &in_groups("s2", Some(&["staff"])), &nobody, &homes).unwrap_err(), WAITING, "someone new asks");
        assert_eq!(crate::ldap::provider_sign_in(&m, &in_groups("s2", Some(&["staff"])), &nobody, &homes).unwrap_err(), WAITING, "and isn't let in by asking twice");
        // The switch off: those waiting stay on the list, nobody new is added.
        m.lock().unwrap().approval = false;
        assert_eq!(crate::ldap::provider_sign_in(&m, &in_groups("s2", None), &nobody, &homes).unwrap_err(), WAITING);
        let people = m.lock().unwrap().users.len();
        assert!(crate::ldap::provider_sign_in(&m, &in_groups("s3", None), &nobody, &homes).unwrap().works(), "as before the switch");
        assert_eq!(m.lock().unwrap().users.len(), people + 1);
        assert_eq!(waiting(&m).len(), 1);
        // Also when the provider makes no accounts by itself: someone new asks all the same.
        let mut a = m.lock().unwrap();
        a.approval = true;
        a.provider.create_accounts = false;
        assert_eq!(a.user_for_identity(&in_groups("s4", None), &homes).unwrap_err(), WAITING);
        drop(a);
        crate::store::TEST_ROOT.with(|r| *r.borrow_mut() = None);
    }

    #[test]
    fn someone_of_the_directory_outside_the_groups_waits_too() {
        use crate::accounts::{NOT_IN_GROUP, WAITING};
        let d = scratch("ask-directory");
        let (m, homes) = asking(&d);
        let alice = Person { email: "alice@example.com".into(), admin: Some(true), maintainer: None, auditlog_group: None, groups: Some(vec!["sales".into()]), ..entry("entryuuid:1", "alice") };
        let g = m.lock().unwrap().add_group("sales").unwrap();
        m.lock().unwrap().groups.iter_mut().find(|x| x.id == g.id).unwrap().directory = true;
        let ask = |member: bool| crate::ldap::directory_sign_in_as(&m, "alice", &alice, member, &homes);
        assert_eq!(ask(false).unwrap_err(), WAITING);
        assert_eq!(ask(false).unwrap_err(), WAITING);
        let w = Accounts::load().users.into_iter().find(|u| u.waiting).expect("saved");
        assert!(w.has_ldap() && !w.is_admin() && w.disabled && !w.home.exists(), "a member, in no group, no folder");
        assert_eq!((w.name.as_str(), w.display.as_str(), w.email.as_str()), ("alice", "Alice Example", "alice@example.com"));
        assert!(!m.lock().unwrap().in_group(&g.id, &w.id));
        assert_eq!(m.lock().unwrap().users.len(), 2);
        // Approved: in, in no group that may sign in, and the directory's details and groups follow.
        m.lock().unwrap().approve(&w.id).unwrap();
        let u = ask(false).unwrap();
        assert!(u.id == w.id && u.is_admin() && u.home.is_dir());
        assert!(m.lock().unwrap().in_group(&g.id, &w.id));
        // Someone else: refused, then let ask again; in the group, straight in.
        let bob = Person { id: "entryuuid:2".into(), ..entry("", "bob") };
        let bob_in = |member: bool| crate::ldap::directory_sign_in_as(&m, "bob", &bob, member, &homes);
        assert_eq!(bob_in(false).unwrap_err(), WAITING);
        let b = waiting(&m).remove(0);
        m.lock().unwrap().refuse(&b.id).unwrap();
        assert_eq!(bob_in(false).unwrap_err(), NOT_IN_GROUP);
        assert_eq!(m.lock().unwrap().users.len(), 2, "nothing made");
        m.lock().unwrap().let_ask_again();
        assert_eq!(bob_in(false).unwrap_err(), WAITING);
        let b = waiting(&m).remove(0);
        assert_eq!(bob_in(true).unwrap().id, b.id, "in a group now: in, the same account");
        assert!(waiting(&m).is_empty());
        // The switch off, nobody waiting: refused as before.
        m.lock().unwrap().approval = false;
        let casey = Person { id: "entryuuid:3".into(), ..entry("", "casey") };
        assert_eq!(crate::ldap::directory_sign_in_as(&m, "casey", &casey, false, &homes).unwrap_err(), NOT_IN_GROUP);
        crate::store::TEST_ROOT.with(|r| *r.borrow_mut() = None);
    }

    #[test]
    fn someone_the_join_knows_gets_no_second_account_at_the_provider() {
        use crate::accounts::{NOT_IN_GROUP, WAITING};
        let d = scratch("ask-joined");
        let (m, homes) = asking(&d);
        m.lock().unwrap().ldap.join_provider = true;
        let outside = |subject: &str, join: &str| Identity { groups: Some(vec!["sales".into()]), ..who(subject, Some(join)) };
        // Alice asked through the directory; at the provider she is the same person, still waiting.
        let alice = entry("entryuuid:1", "alice@example.com");
        assert_eq!(crate::ldap::directory_sign_in_as(&m, "alice", &alice, false, &homes).unwrap_err(), WAITING);
        assert_eq!(crate::ldap::provider_sign_in(&m, &outside("s1", "Alice@Example.com"), &nobody, &homes).unwrap_err(), WAITING);
        assert_eq!(m.lock().unwrap().users.len(), 2, "one account for her");
        // Approved: she comes in through the provider too, into that account.
        let w = waiting(&m).remove(0);
        m.lock().unwrap().approve(&w.id).unwrap();
        let u = crate::ldap::provider_sign_in(&m, &outside("s1", "alice@example.com"), &nobody, &homes).unwrap();
        assert!(u.id == w.id && u.has_oidc() && u.has_ldap());
        assert_eq!(m.lock().unwrap().users.len(), 2);
        // Bob is in the directory's group but not in the provider's: refused there as before, nothing made.
        let bob = Person { dn: "uid=bob,ou=people,dc=example,dc=com".into(), display: "Bob Example".into(), ..entry("entryuuid:2", "bob@example.com") };
        crate::ldap::directory_sign_in_as(&m, "bob", &bob, true, &homes).unwrap();
        assert_eq!(crate::ldap::provider_sign_in(&m, &outside("s2", "bob@example.com"), &nobody, &homes).unwrap_err(), NOT_IN_GROUP);
        assert_eq!(m.lock().unwrap().users.len(), 3);
        assert!(waiting(&m).is_empty());
        crate::store::TEST_ROOT.with(|r| *r.borrow_mut() = None);
    }

    #[test]
    fn with_nothing_named_in_the_directory_every_new_person_waits() {
        use crate::accounts::WAITING;
        let d = scratch("ask-directory-open");
        let (m, homes) = asking(&d);
        m.lock().unwrap().ldap.member_group.clear();
        let alice = entry("entryuuid:1", "alice");
        for _ in 0..2 {
            assert_eq!(crate::ldap::directory_sign_in_as(&m, "alice", &alice, true, &homes).unwrap_err(), WAITING);
        }
        assert_eq!(waiting(&m).len(), 1, "one account, still waiting");
        crate::store::TEST_ROOT.with(|r| *r.borrow_mut() = None);
    }

    #[test]
    fn a_waiting_account_isnt_taken_over_by_its_name() {
        // Someone asks through the provider under the name "bob"; then bob of the directory, in its group, signs
        // in while accounts are matched by name. The one asking still waits; bob gets an account of his own.
        use crate::accounts::WAITING;
        let d = scratch("ask-by-name");
        let (m, homes) = asking(&d);
        {
            let mut a = m.lock().unwrap();
            a.provider.groups.clear();
            a.ldap.join_by_name = true;
        }
        let asker = Identity { name: "bob".into(), ..in_groups("s1", None) };
        assert_eq!(crate::ldap::provider_sign_in(&m, &asker, &nobody, &homes).unwrap_err(), WAITING);
        let w = waiting(&m).remove(0);
        assert_eq!(w.name, "bob");
        let bob = Person { id: "entryuuid:2".into(), ..entry("", "bob") };
        let u = crate::ldap::directory_sign_in_as(&m, "bob", &bob, true, &homes).unwrap();
        assert_ne!(u.id, w.id);
        assert!(m.lock().unwrap().user(&w.id).is_some_and(|x| x.waiting && !x.has_ldap()));
        assert_eq!(crate::ldap::provider_sign_in(&m, &asker, &nobody, &homes).unwrap_err(), WAITING);
        crate::store::TEST_ROOT.with(|r| *r.borrow_mut() = None);
    }

    #[test]
    fn at_most_so_many_wait_at_once() {
        use crate::accounts::{MOST_WAITING, NOT_IN_GROUP, WAITING};
        let d = scratch("ask-many");
        let (m, homes) = asking(&d);
        let mut a = m.lock().unwrap();
        for i in 0..MOST_WAITING {
            assert_eq!(a.user_for_identity(&in_groups(&format!("s{i}"), None), &homes).unwrap_err(), WAITING);
        }
        assert_eq!(a.waiting_count(), MOST_WAITING);
        assert_eq!(a.user_for_identity(&in_groups("one more", None), &homes).unwrap_err(), NOT_IN_GROUP);
        assert_eq!(a.waiting_count(), MOST_WAITING);
        drop(a);
        crate::store::TEST_ROOT.with(|r| *r.borrow_mut() = None);
    }

    #[test]
    fn a_waiting_account_is_kept_out_by_a_fileflop_of_before_too() {
        // (A Fileflop that doesn't know `waiting` reads the account as switched off.)
        #[derive(serde::Deserialize)]
        struct Before {
            disabled: bool,
        }
        let d = scratch("ask-before");
        let (m, homes) = asking(&d);
        crate::ldap::provider_sign_in(&m, &in_groups("s1", None), &nobody, &homes).unwrap_err();
        let text = serde_json::to_value(&m.lock().unwrap().users).unwrap();
        let read: Vec<Before> = serde_json::from_value(text).unwrap();
        assert_eq!(read.iter().filter(|u| u.disabled).count(), 1);
        // And the log says why, never more.
        assert_eq!(crate::log::refusal_detail(crate::accounts::WAITING, "at the organisation"), "at the organisation: waits for approval");
        crate::store::TEST_ROOT.with(|r| *r.borrow_mut() = None);
    }

    #[test]
    fn directory_first_then_provider_ends_in_one_account() {
        let d = scratch("join-dir-first");
        let mut a = joining();
        a.ldap.create_accounts = true;
        let alice = entry("entryuuid:1", "alice");
        let (dir, joined) = a.user_for_ldap_joined("alice", &alice, &d).unwrap();
        assert!(!joined && dir.password.is_none());
        let m = crate::http::Lock::new(a);
        let asked = RefCell::new(Vec::<String>::new());
        let look = |s: &crate::ldap::Settings, v: &str| {
            asked.borrow_mut().push(crate::ldap::join_filter(&s.join_attribute, v));
            Ok(Found::One(alice.clone()))
        };
        let (u, joined) = provider_sign_in(&m, &who("sub-1", Some("alice")), &look, &d).unwrap();
        assert!(joined, "a join was made");
        assert_eq!(u.id, dir.id, "into the directory's account");
        assert_eq!(links(&u), (1, 1));
        assert_eq!(*asked.borrow(), vec!["(uid=alice)".to_string()], "the directory was asked for the claim's value");
        // Next time the provider account is found by its link: the directory isn't asked again.
        let (again, joined) = provider_sign_in(&m, &who("sub-1", Some("alice")), &look, &d).unwrap();
        assert!(!joined && again.id == dir.id && asked.borrow().len() == 1);
        let a = m.lock().unwrap();
        assert_eq!(a.users.len(), 2, "sam and alice: one account for alice");
    }

    #[test]
    fn provider_first_then_directory_ends_in_one_account() {
        let d = scratch("join-provider-first");
        let mut a = joining();
        a.provider.create_accounts = true;
        let m = crate::http::Lock::new(a);
        // The directory is away at the provider sign-in: no join, the sign-in goes on, the value is remembered.
        let away = |_: &crate::ldap::Settings, _: &str| Err(Failure::Unreachable);
        let (u, joined) = provider_sign_in(&m, &who("sub-1", Some("Alice")), &away, &d).unwrap();
        assert!(!joined && links(&u) == (1, 0));
        assert!(u.links.contains(&Linked::Oidc { issuer: ISSUER.into(), subject: "sub-1".into(), join: Some("Alice".into()), groups: None }));
        // The first sign-in through the directory: the same value, other capitals.
        let mut a = m.into_inner().unwrap();
        let (dir, joined) = a.user_for_ldap_joined("alice", &entry("entryuuid:1", "alice"), &d).unwrap();
        assert!(joined && dir.id == u.id, "joined into the provider's account");
        assert_eq!(links(&dir), (1, 1));
        assert_eq!(a.users.len(), 2);
        // Both ways in find it from now on.
        assert_eq!(a.user_for_ldap("alice", &entry("entryuuid:1", "alice"), &d).unwrap().id, u.id);
        assert_eq!(a.user_for_identity(&who("sub-1", Some("alice")), &d).unwrap().id, u.id);

        // With the directory there, the first sign-in through the provider makes one account with both links.
        let mut b = joining();
        b.provider.create_accounts = true;
        let m = crate::http::Lock::new(b);
        let bob = Person { id: "entryuuid:2".into(), dn: "uid=bob,ou=people,dc=example,dc=com".into(), ..entry("", "bob") };
        let found = |_: &crate::ldap::Settings, _: &str| Ok(Found::One(bob.clone()));
        let (u, joined) = provider_sign_in(&m, &Identity { name: "Bob".into(), ..who("sub-2", Some("bob")) }, &found, &d).unwrap();
        assert!(joined && links(&u) == (1, 1) && u.role == Role::Member && u.name == "bob");
        let mut b = m.into_inner().unwrap();
        assert_eq!(b.user_for_ldap("bob", &bob, &d).unwrap().id, u.id, "the directory finds it by its link");
        assert_eq!(b.users.len(), 2);
    }

    #[test]
    fn no_join_into_an_account_that_must_not_be_joined() {
        let d = scratch("join-refused");
        let alice = entry("entryuuid:1", "alice");
        let found = |_: &crate::ldap::Settings, _: &str| Ok(Found::One(alice.clone()));
        // The directory's account has a Fileflop password, or is switched off or ended.
        for case in ["password", "switched off", "ended"] {
            let mut a = joining();
            a.ldap.create_accounts = true;
            let (dir, _) = a.user_for_ldap_joined("alice", &alice, &d).unwrap();
            match case {
                "password" => a.set_password(&dir.id, "a long password").unwrap(),
                "switched off" => a.set_disabled(&dir.id, true).unwrap(),
                _ => a.users.iter_mut().find(|u| u.id == dir.id).unwrap().ends_on = "2000-01-01".into(),
            }
            let m = crate::http::Lock::new(a);
            let r = provider_sign_in(&m, &who("sub-1", Some("alice")), &found, &d);
            assert!(r.is_err(), "{case}: no join, and the provider may not make accounts");
            {
                let a = m.lock().unwrap();
                assert_eq!(links(a.user(&dir.id).unwrap()).0, 0, "{case}");
            }
            // Should the provider make accounts: someone switched off or ended stays out this way too, and
            // gets no fresh account; the others get an account of their own.
            m.lock().unwrap().provider.create_accounts = true;
            let people = m.lock().unwrap().users.len();
            let r = provider_sign_in(&m, &who("sub-1", Some("alice")), &found, &d);
            let a = m.lock().unwrap();
            if case == "switched off" || case == "ended" {
                assert!(r.is_err() && a.users.len() == people, "{case}: refused, and nobody new");
                assert_eq!(links(a.user(&dir.id).unwrap()).0, 0, "{case}");
            } else {
                let (u, joined) = r.unwrap();
                assert!(!joined && u.id != dir.id, "{case}: an account of its own");
            }
        }
        // The other way: a provider account with a password, switched off or ended isn't joined.
        for case in ["password", "switched off", "ended"] {
            let mut a = joining();
            a.provider.create_accounts = true;
            let (u, _) = a.user_for_identity_joined(&who("sub-1", Some("alice")), None, &d).unwrap();
            match case {
                "password" => a.set_password(&u.id, "a long password").unwrap(),
                "switched off" => a.set_disabled(&u.id, true).unwrap(),
                _ => a.users.iter_mut().find(|x| x.id == u.id).unwrap().ends_on = "2000-01-01".into(),
            }
            assert!(a.user_for_ldap_joined("alice", &alice, &d).is_err(), "{case}: no join, and the directory may not make accounts");
            a.ldap.create_accounts = true;
            let people = a.users.len();
            let r = a.user_for_ldap_joined("alice", &alice, &d);
            if case == "switched off" || case == "ended" {
                // Switched off or ended is for the person, whichever way they come: no fresh account.
                assert!(r.is_err() && a.users.len() == people, "{case}: refused, and nobody new");
                assert_eq!(links(a.user(&u.id).unwrap()).1, 0, "{case}");
            } else {
                let (other, joined) = r.unwrap();
                assert!(!joined && other.id != u.id, "{case}: an account of its own");
            }
        }
    }

    /// Someone with several logins at the provider and several entries in the directory, all with the same value
    /// (an e-mail address, say): one account, with the rights of all of them.
    #[test]
    fn all_logins_with_the_same_value_are_one_account() {
        let d = scratch("join-many");
        let mail = "alice@example.com";
        let many = |_: &crate::ldap::Settings, _: &str| Ok(Found::Many);
        let login = |subject: &str, name: &str, groups: &[&str]| Identity { name: name.into(), join_value: Some(mail.into()), ..in_groups(subject, Some(groups)) };
        let mut a = joining();
        a.provider.create_accounts = true;
        a.ldap.create_accounts = true;
        for g in ["Dev", "Prod", "Ops"] {
            let id = a.add_group(g).unwrap().id;
            a.groups.iter_mut().find(|x| x.id == id).unwrap().directory = true;
        }
        let m = crate::http::Lock::new(a);
        let (dev, joined) = provider_sign_in(&m, &login("sub-dev", "user-dev", &["dev"]), &many, &d).unwrap();
        assert!(!joined);
        let (prod, joined) = provider_sign_in(&m, &login("sub-prod", "user-prod", &["prod"]), &many, &d).unwrap();
        assert!(joined && prod.id == dev.id && links(&prod) == (2, 0), "the second login at the provider");
        let mut a = m.into_inner().unwrap();
        let dir = |id: &str, admin: bool| Person { admin: Some(admin), maintainer: None, auditlog_group: None, groups: Some(vec!["ops".into()]), ..entry(id, "ALICE@example.com") };
        let (u, joined) = a.user_for_ldap_joined("user-prod", &dir("guid:prod", true), &d).unwrap();
        assert!(joined && u.id == dev.id && links(&u) == (2, 1) && u.is_admin());
        let (u, joined) = a.user_for_ldap_joined("user-dev", &dir("guid:dev", false), &d).unwrap();
        assert!(joined && u.id == dev.id && links(&u) == (2, 2));
        assert!(u.is_admin(), "admin as long as one of the logins is");
        assert_eq!(a.users.len(), 2, "sam and alice");
        let groups = |a: &Accounts| a.groups.iter().filter(|g| g.members.contains(&dev.id)).map(|g| g.name.clone()).collect::<Vec<_>>();
        assert_eq!(groups(&a), ["Dev", "Prod", "Ops"], "in the groups of all the logins");
        // What one login loses is gone at its next sign-in; what the others give stays.
        a.user_for_identity_joined(&login("sub-prod", "user-prod", &[]), None, &d).unwrap();
        assert_eq!(groups(&a), ["Dev", "Ops"]);
        assert!(!a.user_for_ldap_joined("user-prod", &dir("guid:prod", false), &d).unwrap().0.is_admin());
        // Saved and read again, nothing is forgotten; someone else's value is another account.
        let mut a: Accounts = serde_json::from_str(&serde_json::to_string(&a).unwrap()).unwrap();
        assert_eq!(a.user_for_identity_joined(&login("sub-dev", "user-dev", &["dev"]), None, &d).unwrap().0.id, dev.id);
        let bob = Identity { join_value: Some("bob@example.com".into()), ..who("sub-bob", None) };
        assert_ne!(a.user_for_identity_joined(&bob, None, &d).unwrap().0.id, dev.id);
        // Switched off: a login that is new here doesn't get around it.
        a.set_disabled(&dev.id, true).unwrap();
        let people = a.users.len();
        assert!(a.user_for_identity_joined(&login("sub-new", "user-test", &[]), None, &d).is_err() && a.users.len() == people);
        // Nor does it when that account has a Fileflop password.
        a.set_password(&dev.id, "a long password").unwrap();
        assert!(a.user_for_identity_joined(&login("sub-new", "user-test", &[]), None, &d).is_err() && a.users.len() == people);
        // Working again, and with a password: never opened by the value alone.
        a.set_disabled(&dev.id, false).unwrap();
        assert_ne!(a.user_for_identity_joined(&login("sub-new", "user-test", &[]), None, &d).unwrap().0.id, dev.id);
    }

    /// Three accounts one person already had become one, the oldest, once each login was used again.
    #[test]
    fn accounts_made_before_the_join_become_one() {
        let d = scratch("join-three");
        let mut a = joining();
        a.ldap.join_provider = false;
        a.provider.create_accounts = true;
        let mut ids = Vec::new();
        for (n, subject) in ["sub-1", "sub-2", "sub-3"].into_iter().enumerate() {
            let (u, _) = a.user_for_identity_joined(&who(subject, Some("alice")), None, &d).unwrap();
            a.users.iter_mut().find(|x| x.id == u.id).unwrap().made = 100 + n as u64;
            std::fs::create_dir_all(&u.home).unwrap();
            std::fs::write(u.home.join(format!("{subject}.txt")), subject).unwrap();
            ids.push((u.id, u.name));
        }
        assert_eq!(a.users.len(), 4);
        a.ldap.join_provider = true;
        // (The newest first: the oldest account is kept all the same.)
        for subject in ["sub-3", "sub-2", "sub-1"] {
            a.user_for_identity_joined(&who(subject, Some("alice")), None, &d).unwrap();
        }
        assert_eq!(a.users.len(), 2);
        let u = a.user(&ids[0].0).expect("the oldest is kept").clone();
        assert_eq!(links(&u), (3, 0));
        let mut texts: Vec<String> = walk(&u.home);
        texts.sort();
        assert_eq!(texts, ["sub-1", "sub-2", "sub-3"], "nobody's files are lost");
        for subject in ["sub-1", "sub-2", "sub-3"] {
            let (again, joined) = a.user_for_identity_joined(&who(subject, Some("alice")), None, &d).unwrap();
            assert!(again.id == u.id && !joined);
        }
    }

    /// What every file under `dir` holds.
    fn walk(dir: &Path) -> Vec<String> {
        std::fs::read_dir(dir).unwrap().flatten().flat_map(|e| if e.path().is_dir() { walk(&e.path()) } else { vec![std::fs::read_to_string(e.path()).unwrap()] }).collect()
    }

    /// "Test sign-in" works on a copy of the accounts: it must not move the files of two accounts together.
    #[test]
    fn trying_a_sign_in_moves_no_files() {
        let d = scratch("join-try");
        let mut a = joining();
        a.ldap.join_provider = false;
        a.provider.create_accounts = true;
        a.ldap.create_accounts = true;
        let alice = entry("entryuuid:1", "alice");
        let (p, _) = a.user_for_identity_joined(&who("sub-1", Some("alice")), None, &d).unwrap();
        let (l, _) = a.user_for_ldap_joined("alice", &alice, &d).unwrap();
        for u in [&p, &l] {
            std::fs::create_dir_all(&u.home).unwrap();
            std::fs::write(u.home.join("note.txt"), "here").unwrap();
        }
        a.ldap.join_provider = true;
        a.users.iter_mut().find(|u| u.id == p.id).unwrap().made = 100;
        a.user_for_identity_joined(&who("sub-1", Some("alice")), None, &d).unwrap();
        let mut copy = a.clone();
        copy.trying = true;
        copy.user_for_ldap_joined("alice", &alice, &d).unwrap();
        assert_eq!(copy.users.len(), 2);
        assert!(p.home.join("note.txt").exists() && l.home.join("note.txt").exists());
        a.user_for_ldap_joined("alice", &alice, &d).unwrap();
        assert!(p.home.join("note.txt").exists() && !l.home.join("note.txt").exists(), "the real one does");
    }

    /// The directory's name, e-mail and company go before the provider's and follow the directory; what an
    /// admin typed stays. It needs no join.
    #[test]
    fn the_directory_knows_more_about_people() {
        let d = scratch("join-details");
        crate::store::TEST_ROOT.with(|r| *r.borrow_mut() = Some(d.to_path_buf()));
        let mut a = joining();
        a.ldap.join_provider = false;
        a.provider.create_accounts = true;
        let who = Identity { name: "Alice (provider)".into(), email: String::new(), ..who("sub-1", None) };
        let id = a.user_for_identity_joined(&who, None, &d).unwrap().0.id;
        let m = crate::http::Lock::new(a);
        let person = |id: &str, display: &str, company: &str| Person { display: display.into(), email: "alice@example.com".into(), company: company.into(), admin: Some(true), ..entry(id, "") };
        let tell = |p: Person| crate::ldap::refresh_details(&m, &who, &move |_, _| Ok(Some(p.clone())));
        let shown = || m.lock().unwrap().user(&id).map(|u| (u.display.clone(), u.email.clone(), u.company.clone())).unwrap();
        let is = |a: &str, b: &str, c: &str| (a.to_string(), b.to_string(), c.to_string());
        tell(person("guid:1", "Alice Example", "Example Ltd"));
        assert_eq!(shown(), is("Alice Example", "alice@example.com", "Example Ltd"));
        {
            let a = m.lock().unwrap();
            let u = a.user(&id).unwrap();
            assert!(!u.is_admin() && links(u) == (1, 0), "details only: no rights and no way in");
        }
        tell(person("guid:1", "Alice Married", "Example Group"));
        assert_eq!(shown(), is("Alice Married", "alice@example.com", "Example Group"), "it follows the directory");
        assert_eq!(Accounts::load().user(&id).unwrap().display, "Alice Married", "and is saved");
        tell(person("guid:2", "Alice (prod)", "Other"));
        assert_eq!(shown(), is("Alice Married", "alice@example.com", "Example Group"), "another entry of hers changes nothing");
        m.lock().unwrap().users.iter_mut().find(|u| u.id == id).unwrap().display = "Alice E.".into();
        tell(person("guid:1", "Alice Again", "Example Group"));
        assert_eq!(shown().0, "Alice E.", "what an admin typed stays");
        // A directory that is away, switched off or doesn't know her changes nothing.
        crate::ldap::refresh_details(&m, &who, &|_, _| Err(Failure::Unreachable));
        crate::ldap::refresh_details(&m, &who, &|_, _| Ok(None));
        m.lock().unwrap().ldap.enabled = false;
        crate::ldap::refresh_details(&m, &who, &|_, _| panic!("not asked"));
        assert_eq!(shown().0, "Alice E.");
        crate::store::TEST_ROOT.with(|r| *r.borrow_mut() = None);
    }

    /// Two accounts of one person, made before the join was on (or while the claim was wrong), become one
    /// at the next sign-in, whichever way it is: nobody links them by hand.
    #[test]
    fn two_accounts_of_one_person_become_one_by_themselves() {
        let alice = entry("entryuuid:1", "alice");
        let found = |_: &crate::ldap::Settings, _: &str| Ok(Found::One(alice.clone()));
        for way in ["provider", "directory"] {
            let d = scratch(&format!("join-merge-{way}"));
            // Before: the join is off, so each way in made its own account.
            let mut a = joining();
            a.ldap.join_provider = false;
            a.provider.create_accounts = true;
            a.ldap.create_accounts = true;
            let (p, _) = a.user_for_identity_joined(&who("sub-1", Some("alice")), None, &d).unwrap();
            let (l, _) = a.user_for_ldap_joined("alice", &alice, &d).unwrap();
            assert!(p.id != l.id && a.users.len() == 3);
            // The older one (the provider's) will be kept; the newer one is an admin, in a group, with a file.
            a.users.iter_mut().find(|u| u.id == p.id).unwrap().made = 100;
            a.users.iter_mut().find(|u| u.id == l.id).unwrap().made = 200;
            a.set_role(&l.id, Role::Admin).unwrap();
            let g = a.add_group("Staff").unwrap().id;
            a.set_members(&g, &[l.id.clone()]).unwrap();
            std::fs::create_dir_all(&l.home).unwrap();
            std::fs::write(l.home.join("note.txt"), "kept").unwrap();
            a.ldap.join_provider = true;
            let m = crate::http::Lock::new(a);
            let (u, joined) = if way == "provider" {
                provider_sign_in(&m, &who("sub-1", Some("alice")), &found, &d).unwrap()
            } else {
                // (The provider's account remembers the claim from a sign-in there while the join is on.)
                let nobody = |_: &crate::ldap::Settings, _: &str| Ok(Found::Nobody);
                provider_sign_in(&m, &who("sub-1", Some("alice")), &nobody, &d).unwrap();
                m.lock().unwrap().user_for_ldap_joined("alice", &alice, &d).unwrap()
            };
            let mut a = m.into_inner().unwrap();
            assert!(joined && u.id == p.id && links(&u) == (1, 1), "{way}: one account, the older, with both ways in");
            assert!(a.users.len() == 2 && a.user(&l.id).is_none(), "{way}: the second account is gone");
            assert_eq!(a.user(&p.id).unwrap().role, Role::Admin, "{way}: admin when either was");
            assert!(a.groups.iter().any(|x| x.id == g && x.members == [p.id.clone()]), "{way}: its groups come along");
            assert_eq!(std::fs::read_to_string(p.home.join(format!("From {}", l.name)).join("note.txt")).unwrap(), "kept", "{way}: its files come along");
            assert!(a.merged_note.take().unwrap().contains("made one"), "{way}");
            // From then on both ways in find the one account, and nothing more is joined.
            let (again, joined) = a.user_for_ldap_joined("alice", &alice, &d).unwrap();
            assert!(!joined && again.id == p.id && a.users.len() == 2, "{way}");
        }
        // Someone with one account through the provider: the directory's entry is joined to it at their next
        // sign-in there, so the directory's way in finds it too.
        let d = scratch("join-merge-late");
        let mut a = joining();
        a.ldap.join_provider = false;
        a.provider.create_accounts = true;
        let (p, _) = a.user_for_identity_joined(&who("sub-1", Some("alice")), None, &d).unwrap();
        a.ldap.join_provider = true;
        let m = crate::http::Lock::new(a);
        let (u, joined) = provider_sign_in(&m, &who("sub-1", Some("alice")), &found, &d).unwrap();
        assert!(joined && u.id == p.id && links(&u) == (1, 1));
        // An account with a Fileflop password is never made one with another.
        let d = scratch("join-merge-password");
        let mut a = joining();
        a.ldap.join_provider = false;
        a.provider.create_accounts = true;
        a.ldap.create_accounts = true;
        let (p, _) = a.user_for_identity_joined(&who("sub-1", Some("alice")), None, &d).unwrap();
        let (l, _) = a.user_for_ldap_joined("alice", &alice, &d).unwrap();
        a.set_password(&l.id, "a long password").unwrap();
        a.ldap.join_provider = true;
        let m = crate::http::Lock::new(a);
        let (u, joined) = provider_sign_in(&m, &who("sub-1", Some("alice")), &found, &d).unwrap();
        assert!(!joined && u.id == p.id && m.lock().unwrap().users.len() == 3);
    }

    /// A provider that knows no full name hands over an address; the directory's full name is used then, at
    /// the first sign-in and for accounts that still carry the address.
    #[test]
    fn the_full_name_comes_from_the_directory_when_the_provider_has_none() {
        let d = scratch("join-names");
        let mut alice = entry("entryuuid:1", "alice@example.com");
        alice.display = "Alice Example".into();
        let found = |_: &crate::ldap::Settings, _: &str| Ok(Found::One(alice.clone()));
        let upn = Identity { name: "alice@example.com".into(), email: String::new(), ..who("sub-1", Some("alice@example.com")) };
        // A first sign-in through the provider: the account has the directory's name at once.
        let mut a = joining();
        a.provider.create_accounts = true;
        let m = crate::http::Lock::new(a);
        let (u, _) = provider_sign_in(&m, &upn, &found, &d).unwrap();
        assert_eq!((u.display.as_str(), links(&u)), ("Alice Example", (1, 1)));
        // Without the directory the address is no full name: the account has none, not the address.
        let mut a = joining();
        a.ldap.join_provider = false;
        a.provider.create_accounts = true;
        let (u, _) = a.user_for_identity_joined(&upn, None, &d).unwrap();
        assert_eq!(u.display, "");
        // An account that carries the address as its name gets the directory's, through either way in; a name
        // an admin typed stays.
        for way in ["provider", "directory"] {
            let mut a = joining();
            a.provider.create_accounts = true;
            let m = crate::http::Lock::new(a);
            let (u, _) = provider_sign_in(&m, &upn, &found, &d).unwrap();
            m.lock().unwrap().users.iter_mut().find(|x| x.id == u.id).unwrap().display = "alice@example.com".into();
            let sign_in = |m: &crate::http::Lock<Accounts>| if way == "provider" { provider_sign_in(m, &upn, &found, &d).unwrap().0 } else { m.lock().unwrap().user_for_ldap_joined("alice", &alice, &d).unwrap().0 };
            assert_eq!(sign_in(&m).display, "Alice Example", "{way}");
            m.lock().unwrap().users.iter_mut().find(|x| x.id == u.id).unwrap().display = "Alice E.".into();
            assert_eq!(sign_in(&m).display, "Alice E.", "{way}: what an admin typed stays");
        }
    }

    #[test]
    fn no_join_when_the_directory_cant_say_who_it_is() {
        let d = scratch("join-unsure");
        let alice = entry("entryuuid:1", "alice");
        let start = || {
            let mut a = joining();
            a.ldap.create_accounts = true;
            a.provider.create_accounts = true;
            // (An account of before the join was on: it remembers no value.)
            a.ldap.join_provider = false;
            let (dir, _) = a.user_for_ldap_joined("alice", &alice, &d).unwrap();
            a.ldap.join_provider = true;
            (crate::http::Lock::new(a), dir)
        };
        let answers: [(&str, &dyn Fn(&crate::ldap::Settings, &str) -> Result<Found, Failure>); 5] = [
            ("two entries", &|_, _| Ok(Found::Many)),
            ("nobody", &|_, _| Ok(Found::Nobody)),
            ("not in the member group", &|_, _| Ok(Found::NotMember)),
            ("unreachable", &|_, _| Err(Failure::Unreachable)),
            ("set up wrong", &|_, _| Err(Failure::Broken("The base isn't in the directory.".into()))),
        ];
        for (case, look) in answers {
            let (m, dir) = start();
            let (u, joined) = provider_sign_in(&m, &who("sub-1", Some("alice")), look, &d).unwrap();
            assert!(!joined && u.id != dir.id && links(&u) == (1, 0), "{case}: the sign-in goes on as before, without a join");
        }
        // The claim is missing, or the join is off (or one of the ways in is): the directory isn't asked.
        let asked = RefCell::new(0);
        let look = |_: &crate::ldap::Settings, _: &str| {
            *asked.borrow_mut() += 1;
            Ok(Found::One(alice.clone()))
        };
        for case in ["claim missing", "join off", "provider off", "directory off"] {
            let (m, dir) = start();
            {
                let mut a = m.lock().unwrap();
                match case {
                    "join off" => a.ldap.join_provider = false,
                    "provider off" => a.provider.enabled = false,
                    "directory off" => a.ldap.enabled = false,
                    _ => {}
                }
            }
            let claim = if case == "claim missing" { None } else { Some("alice") };
            let (u, joined) = provider_sign_in(&m, &who("sub-1", claim), &look, &d).unwrap();
            assert!(!joined && u.id != dir.id, "{case}");
            // (Off, nothing is remembered either.)
            if case != "claim missing" {
                assert!(u.links.iter().all(|l| !matches!(l, Linked::Oidc { join: Some(_), .. })), "{case}");
            }
        }
        assert_eq!(*asked.borrow(), 0);
        // Join off: the directory's sign-in doesn't join a provider account that remembers the value.
        let mut a = joining();
        a.provider.create_accounts = true;
        a.ldap.create_accounts = true;
        let (u, _) = a.user_for_identity_joined(&who("sub-1", Some("alice")), None, &d).unwrap();
        a.ldap.join_provider = false;
        let (dir, joined) = a.user_for_ldap_joined("alice", &alice, &d).unwrap();
        assert!(!joined && dir.id != u.id);
    }

    #[test]
    fn the_servers_sign_ins_join_save_and_note_it_once() {
        let d = scratch("join-server");
        crate::store::TEST_ROOT.with(|r| *r.borrow_mut() = Some(d.to_path_buf()));
        let homes = crate::store::homes_dir();
        let mut a = joining();
        a.ldap.create_accounts = true;
        a.provider.create_accounts = true;
        let m = crate::http::Lock::new(a);
        let notes = |words: &str| crate::log::read(&crate::log::Filter::default(), None, 100).events.iter().filter(|e| e.detail == words).count();
        // Directory first, then the provider.
        let alice = entry("entryuuid:1", "alice");
        let dir = crate::ldap::directory_sign_in(&m, "alice", &alice, &homes).unwrap();
        let found = |_: &crate::ldap::Settings, _: &str| Ok(Found::One(alice.clone()));
        let u = crate::ldap::provider_sign_in(&m, &who("sub-1", Some("alice")), &found, &homes).unwrap();
        assert_eq!(u.id, dir.id);
        crate::ldap::provider_sign_in(&m, &who("sub-1", Some("alice")), &found, &homes).unwrap();
        assert_eq!(notes("Joined to the directory's account"), 1, "one line for the join, none for the next sign-in");
        let saved = Accounts::load();
        assert_eq!(links(saved.user(&dir.id).expect("saved")), (1, 1));
        assert!(homes.join(&dir.id).is_dir());
        // The provider first (the directory away then), then the directory.
        let away = |_: &crate::ldap::Settings, _: &str| Err(Failure::Unreachable);
        let bob = crate::ldap::provider_sign_in(&m, &Identity { name: "Bob".into(), ..who("sub-2", Some("bob")) }, &away, &homes).unwrap();
        assert_eq!(notes("Joined to the organisation's account"), 0);
        let bob_entry = Person { id: "entryuuid:2".into(), ..entry("", "Bob") };
        let again = crate::ldap::directory_sign_in(&m, "bob", &bob_entry, &homes).unwrap();
        assert_eq!(again.id, bob.id);
        crate::ldap::directory_sign_in(&m, "bob", &bob_entry, &homes).unwrap();
        assert_eq!(notes("Joined to the organisation's account"), 1);
        assert_eq!(Accounts::load().users.len(), 3, "sam, alice, bob");
        // Signing in plainly notes no join.
        let carol = crate::ldap::provider_sign_in(&m, &Identity { name: "Carol".into(), ..who("sub-3", Some("carol")) }, &|_, _| Ok(Found::Nobody), &homes).unwrap();
        assert!(links(&carol) == (1, 0) && notes("Joined to the directory's account") == 1);
        crate::store::TEST_ROOT.with(|r| *r.borrow_mut() = None);
    }

    #[test]
    fn the_remembered_value_is_refreshed_and_old_files_load() {
        let d = scratch("join-old-file");
        // An accounts file of before: a provider link without the value, directory settings without the join.
        let old = r#"{"users":[{"id":"u1","name":"alice","display":"","role":"Member","links":[{"kind":"Oidc","issuer":"https://login.example.org","subject":"sub-1"}],"home":"/nowhere/u1"}],
                     "provider":{"enabled":true,"config":{"issuer":"https://login.example.org","client_id":"fileflop"}},
                     "ldap":{"enabled":true,"address":"ldaps://ldap.example.com","base":"dc=example,dc=com","join_by_name":false}}"#;
        let mut a: Accounts = serde_json::from_str(old).expect("an old file loads");
        assert!(!a.ldap.join_provider && a.ldap.join_claim == "preferred_username" && a.ldap.join_attribute == "uid", "off by default");
        assert_eq!(a.users[0].links, vec![Linked::Oidc { issuer: ISSUER.into(), subject: "sub-1".into(), join: None, groups: None }]);
        assert!(!serde_json::to_string(&a).unwrap().contains("\"join\""), "no value: nothing written");
        // Join off: not remembered. On: remembered at the next sign-in, and changed when the provider changes it.
        a.user_for_identity_joined(&who("sub-1", Some("alice")), None, &d).unwrap();
        assert!(matches!(&a.users[0].links[0], Linked::Oidc { join: None, .. }));
        a.ldap.join_provider = true;
        a.user_for_identity_joined(&who("sub-1", Some("alice")), None, &d).unwrap();
        assert!(matches!(&a.users[0].links[0], Linked::Oidc { join: Some(j), .. } if j == "alice"));
        a.user_for_identity_joined(&who("sub-1", Some("alice.example")), None, &d).unwrap();
        assert!(matches!(&a.users[0].links[0], Linked::Oidc { join: Some(j), .. } if j == "alice.example"));
        let back: Accounts = serde_json::from_str(&serde_json::to_string(&a).unwrap()).unwrap();
        assert_eq!(back.users[0].links, a.users[0].links, "kept in the file");
        // The provider stops sending it: forgotten, so no stale value joins anyone.
        a.user_for_identity_joined(&who("sub-1", None), None, &d).unwrap();
        assert!(matches!(&a.users[0].links[0], Linked::Oidc { join: None, .. }));
        // A value remembered for another provider than the one set now doesn't count.
        a.user_for_identity_joined(&who("sub-1", Some("alice")), None, &d).unwrap();
        a.provider.config.issuer = "https://elsewhere.example.org".into();
        a.ldap.create_accounts = true;
        let (dir, joined) = a.user_for_ldap_joined("alice", &entry("entryuuid:1", "alice"), &d).unwrap();
        assert!(!joined && dir.id != "u1");
    }
}

#[test]
fn network_folder_names_are_checked() {
    use crate::nfs::{is_connected, valid_source};
    assert!(valid_source("nas.local:/volume1/files").is_ok());
    assert!(valid_source("10.0.0.5:/export").is_ok());
    for bad in ["", "nas.local", "nas.local:relative", ":/files", "-o evil:/files", "nas local:/files", "nas.local:/a b\nc"] {
        assert!(valid_source(bad).is_err(), "{bad:?} must be refused");
    }
    let d = scratch("nfs");
    std::fs::create_dir_all(d.join("plain")).unwrap();
    assert!(!is_connected(&d.join("plain")), "an ordinary folder is not a connected network folder");
    assert!(!is_connected(&d.join("missing")));
}

/// One request to a local test server: its status, its head and its body.
pub(crate) fn ask(port: u16, method: &str, path: &str, headers: &[(&str, &str)], body: &[u8]) -> (u16, String, Vec<u8>) {
    let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    let mut head = format!("{method} {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\nContent-Length: {}\r\n", body.len());
    for (k, v) in headers {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    head.push_str("\r\n");
    s.write_all(head.as_bytes()).unwrap();
    s.write_all(body).unwrap();
    let mut buf = Vec::new();
    s.read_to_end(&mut buf).unwrap();
    let head_end = buf.windows(4).position(|w| w == b"\r\n\r\n").unwrap_or(buf.len());
    let head = String::from_utf8_lossy(&buf[..head_end]).to_string();
    let status = head.split_whitespace().nth(1).and_then(|s| s.parse().ok()).unwrap_or(0);
    let body = buf[(head_end + 4).min(buf.len())..].to_vec();
    if head.to_ascii_lowercase().contains("transfer-encoding: chunked") {
        // An answer sent in pieces: put together; one that doesn't end as it should counts as broken (599).
        return match unchunk(&body) {
            Some(whole) => (status, head, whole),
            None => (599, head, body),
        };
    }
    (status, head, body)
}

/// The body of an answer sent in pieces ("chunked"), when it is whole: every piece readable, and the
/// last, empty one there.
pub(crate) fn unchunk(mut raw: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    loop {
        let line_end = raw.windows(2).position(|w| w == b"\r\n")?;
        let size = usize::from_str_radix(std::str::from_utf8(&raw[..line_end]).ok()?.trim(), 16).ok()?;
        raw = &raw[line_end + 2..];
        if size == 0 {
            return Some(out);
        }
        if raw.len() < size + 2 || &raw[size..size + 2] != b"\r\n" {
            return None;
        }
        out.extend_from_slice(&raw[..size]);
        raw = &raw[size + 2..];
    }
}

fn get(port: u16, path: &str) -> (u16, Vec<u8>) {
    let (status, _, body) = ask(port, "GET", path, &[], b"");
    (status, body)
}

/// A server answering only `/s/...` for these folders, on a free port.
fn share_server(places: Vec<PathBuf>, sharing: bool) -> u16 {
    let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
    let port = server.server_addr().to_ip().unwrap().port();
    std::thread::spawn(move || {
        for req in server.incoming_requests() {
            share::handle(req, &places, sharing, |_, _| true);
        }
    });
    port
}

fn token(c: char) -> String {
    std::iter::repeat_n(c, share::TOKEN_LENGTH).collect()
}

#[test]
fn sharing_links_serve_only_what_is_shared() {
    let home = scratch("share");
    std::fs::create_dir_all(home.join("Album/sub")).unwrap();
    std::fs::write(home.join("photo.jpg"), b"PHOTO").unwrap();
    std::fs::write(home.join("private.txt"), b"SECRET").unwrap();
    std::fs::write(home.join("Album/a b.txt"), b"ALBUM").unwrap();
    std::fs::write(home.join("Album/sub/deep.txt"), b"DEEP").unwrap();
    let now = model::now();
    let (file_t, folder_t, old_t, own_t) = (token('f'), token('d'), token('o'), token('w'));
    let meta = Meta { links: vec![
        Link { token: file_t.clone(), path: "photo.jpg".into(), created: now, expires: None, downloads: 0, by: String::new() },
        Link { token: folder_t.clone(), path: "Album".into(), created: now, expires: None, downloads: 0, by: String::new() },
        Link { token: old_t.clone(), path: "photo.jpg".into(), created: 0, expires: Some(now - 10), downloads: 0, by: String::new() },
        Link { token: own_t.clone(), path: model::OWN_DIR.into(), created: now, expires: None, downloads: 0, by: String::new() },
    ], ..Meta::default() };
    meta.save(&home).unwrap();
    let p = share_server(vec![home.to_path_buf()], true);

    let (status, body) = get(p, &format!("/s/{file_t}"));
    assert_eq!(status, 200);
    assert!(String::from_utf8_lossy(&body).contains("photo.jpg"));
    assert_eq!(get(p, &format!("/s/{file_t}/download")), (200, b"PHOTO".to_vec()));
    assert_eq!(Meta::load(&home).links[0].downloads, 1, "downloads are counted");

    let (status, body) = get(p, &format!("/s/{folder_t}"));
    assert_eq!(status, 200);
    let page = String::from_utf8_lossy(&body).to_string();
    assert!(page.contains("a%20b.txt") && page.contains("sub/deep.txt"));
    assert_eq!(get(p, &format!("/s/{folder_t}/f/a%20b.txt")), (200, b"ALBUM".to_vec()));
    assert_eq!(get(p, &format!("/s/{folder_t}/f/sub/deep.txt")), (200, b"DEEP".to_vec()));

    // What isn't shared can't be reached.
    for bad in ["/f/../private.txt", "/f/%2e%2e/private.txt", "/f/..%2Fprivate.txt"] {
        assert_eq!(get(p, &format!("/s/{folder_t}{bad}")).0, 404, "{bad}");
    }
    assert_eq!(get(p, &format!("/s/{}", token('x'))).0, 404);
    assert_eq!(get(p, "/s/short").0, 404);
    assert_eq!(get(p, "/s/").0, 404);
    assert_eq!(get(p, "/private.txt").0, 404);
    assert_eq!(get(p, &format!("/s/{old_t}")).0, 410, "an ended link says so");
    assert_eq!(get(p, &format!("/s/{old_t}/download")).0, 410);
    assert_eq!(get(p, &format!("/s/{own_t}")).0, 404, "Fileflop's own folder is never served");
    assert_eq!(ask(p, "POST", &format!("/s/{file_t}/download"), &[], b"").0, 405);

    // A link inside the shared folder that points outside it is refused.
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(home.join("private.txt"), home.join("Album/sneaky.txt")).unwrap();
        assert_eq!(get(p, &format!("/s/{folder_t}/f/sneaky.txt")).0, 404);
    }

    // With sharing switched off, no link works, and none is lost.
    let off = share_server(vec![home.to_path_buf()], false);
    assert_eq!(get(off, &format!("/s/{file_t}/download")).0, 503);
    assert_eq!(Meta::load(&home).links.len(), 4);
}

#[test]
fn links_from_a_second_folder_stay_inside_it() {
    let d = scratch("share-two");
    let (home, team) = (d.join("home"), d.join("team"));
    std::fs::create_dir_all(&home).unwrap();
    std::fs::create_dir_all(team.join("Docs")).unwrap();
    std::fs::write(home.join("private.txt"), b"SECRET").unwrap();
    std::fs::write(team.join("Docs/plan.txt"), b"PLAN").unwrap();
    std::fs::write(team.join("other.txt"), b"OTHER").unwrap();
    let t = token('t');
    let meta = Meta { links: vec![Link { token: t.clone(), path: "Docs".into(), created: model::now(), expires: None, downloads: 0, by: String::new() }], ..Meta::default() };
    meta.save(&team).unwrap();
    let p = share_server(vec![home.clone(), team.clone()], true);
    assert_eq!(get(p, &format!("/s/{t}/f/plan.txt")), (200, b"PLAN".to_vec()));
    assert_eq!(Meta::load(&team).links[0].downloads, 1);
    assert_eq!(get(p, &format!("/s/{t}/f/../other.txt")).0, 404);
    assert_eq!(get(p, &format!("/s/{t}/f/..%2F..%2Fhome%2Fprivate.txt")).0, 404);
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(home.join("private.txt"), team.join("Docs/sneaky.txt")).unwrap();
        assert_eq!(get(p, &format!("/s/{t}/f/sneaky.txt")).0, 404, "a link can't reach into another folder");
    }
}

#[test]
fn server_settings_and_choices_survive_a_restart() {
    use crate::store::{load_prefs, load_settings, save_prefs, save_settings, settings_path, Prefs, ServerSettings, TEST_ROOT};
    let root = scratch("settings");
    TEST_ROOT.with(|r| *r.borrow_mut() = Some(root.to_path_buf()));
    assert!(load_settings().sharing, "sharing is on until an admin switches it off");
    let mut s = ServerSettings { sharing: false, ..ServerSettings::default() };
    s.helpers.insert("ffmpeg".into(), false);
    save_settings(&s).unwrap();
    let back = load_settings();
    assert!(!back.sharing && !back.helper_allowed("ffmpeg") && back.helper_allowed("vips"));
    std::fs::write(settings_path(), "{ this is not a settings file").unwrap();
    assert!(load_settings().sharing, "a broken file is no crash: the usual values");

    let mut p = Prefs::default();
    p.theme = "light".into();
    p.grid = !p.grid;
    save_prefs("u1", &p).unwrap();
    assert_eq!(load_prefs("u1").theme, "light");
    assert_eq!(load_prefs("u1").grid, p.grid);
    assert_eq!(load_prefs("u2").theme, Prefs::default().theme, "each person has their own");
}

/// The whole server, as the image runs it: sign-in, the change header, and folders kept apart.
#[test]
fn the_server_lets_in_only_who_signed_in() {
    let root = scratch("server");
    let port = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };
    // (This is the one test that sets these, and the server's threads have no TEST_ROOT.)
    std::env::set_var("FILEFLOP_DATA", root.join("data"));
    std::env::set_var("FILEFLOP_ADDR", format!("127.0.0.1:{port}"));
    std::env::set_var("FILEFLOP_WEB", root.join("web"));
    std::env::set_var("FILEFLOP_EDITORS", root.join("image-editors"));
    std::fs::create_dir_all(root.join("data/homes")).unwrap();
    std::fs::write(root.join("data/outside.txt"), b"OUTSIDE").unwrap();
    // Settings from a made-up environment, never the process's (plan 025): mail settings with a password
    // from a file, switched off so nothing is sent.
    std::fs::write(root.join("mail-secret"), format!("{ENV_MAIL_SECRET}\n")).unwrap();
    let secret_file = root.join("mail-secret").to_string_lossy().to_string();
    let env = crate::env::Env::of(&[("FILEFLOP_ADMIN_PASSWORD", "a long test password"), ("FILEFLOP_MAIL_ENABLED", "0"), ("FILEFLOP_MAIL_HOST", "mail.example.com"), ("FILEFLOP_MAIL_USER", "fileflop"), ("FILEFLOP_MAIL_PASSWORD_FILE", &secret_file)]);
    std::thread::spawn(move || crate::http::serve_with(env));
    let up = (0..100).any(|_| {
        std::thread::sleep(std::time::Duration::from_millis(50));
        std::net::TcpStream::connect(("127.0.0.1", port)).is_ok()
    });
    assert!(up, "the server started");
    assert_eq!(get(port, "/healthz").0, 200);

    // The page: whole for a browser that takes nothing packed, the packed copy for one that does, and nothing
    // but "still the same" for one that has it. A copy older than the page is never sent.
    let web = root.join("web");
    std::fs::create_dir_all(&web).unwrap();
    std::fs::write(web.join("app.js"), b"the whole page").unwrap();
    std::fs::write(web.join("app.js.br"), b"packed").unwrap();
    let (status, head, body) = ask(port, "GET", "/app.js", &[], b"");
    assert_eq!((status, body.as_slice()), (200, b"the whole page".as_slice()));
    let tag = head.lines().find_map(|l| l.strip_prefix("ETag: ")).expect("a tag").trim().to_string();
    let (_, head, body) = ask(port, "GET", "/app.js", &[("Accept-Encoding", "gzip, br")], b"");
    assert_eq!(body, b"packed");
    assert!(head.contains("Content-Encoding: br") && head.contains(&tag));
    assert_eq!(ask(port, "GET", "/app.js", &[("Accept-Encoding", "br;q=0")], b"").2, b"the whole page");
    let (status, _, body) = ask(port, "GET", "/app.js", &[("If-None-Match", &tag)], b"");
    assert_eq!((status, body.len()), (304, 0));
    std::thread::sleep(std::time::Duration::from_millis(20));
    std::fs::write(web.join("app.js"), b"a newer page").unwrap();
    assert_eq!(ask(port, "GET", "/app.js", &[("Accept-Encoding", "br"), ("If-None-Match", &tag)], b"").2, b"a newer page");

    // The page names its script and WebAssembly with a mark of this version: another once either is another,
    // and then the page a browser kept isn't "still the same" either.
    std::fs::write(web.join("index.html"), b"<script src=\"/start.js?v=page\"></script>").unwrap();
    std::fs::write(web.join("fileflop_web.js"), b"one").unwrap();
    let front = |known: &str| {
        let (status, head, body) = ask(port, "GET", "/", &[("If-None-Match", known)], b"");
        (status, head.lines().find_map(|l| l.strip_prefix("ETag: ")).expect("a tag").trim().to_string(), String::from_utf8(body).unwrap(), head)
    };
    let (status, tag, first, head) = front("");
    assert!(status == 200 && first.contains("/start.js?v=") && !first.contains("?v=page") && head.contains("Content-Security-Policy: default-src 'self'"), "{first}");
    assert_eq!(front(&tag).0, 304);
    std::fs::write(web.join("fileflop_web.js"), b"another").unwrap();
    let (status, _, second, _) = front(&tag);
    assert!(status == 200 && second != first);
    assert_eq!(ask(port, "GET", "/app.js?v=abc", &[], b"").2, b"a newer page", "the mark is no part of the name");

    // Nothing without signing in.
    assert_eq!(get(port, "/api/list?root=x&path=/").0, 401);
    assert_eq!(get(port, "/api/performance").0, 401);
    assert_eq!(get(port, "/api/comments?root=x&path=/").0, 401);
    let json = [("Content-Type", "application/json")];
    let good = br#"{"name":"admin","password":"a long test password"}"#;
    // A change without the header is refused, even signing in.
    assert_eq!(ask(port, "POST", "/api/sign-in", &json, good).0, 403);
    assert_eq!(ask(port, "POST", "/api/comment", &json, br#"{"root":"x","path":"/","op":{"Add":{"text":"hi"}}}"#).0, 403);
    let with = [("Content-Type", "application/json"), (CHANGE_HEADER, "1")];
    assert_eq!(ask(port, "POST", "/api/sign-in", &with, br#"{"name":"admin","password":"wrong password"}"#).0, 401);
    let (status, head, _) = ask(port, "POST", "/api/sign-in", &with, good);
    assert_eq!(status, 200);
    let line = head.lines().find(|l| l.to_ascii_lowercase().starts_with("set-cookie:") && l.contains("ff_session=")).expect("a session cookie");
    assert!(line.contains("HttpOnly") && line.contains("SameSite=Strict"));
    assert!(!head.contains("a long test password"));
    let session = line.split_once(':').unwrap().1.trim().split(';').next().unwrap().to_string();
    let me = [("Cookie", session.as_str())];

    let (status, _, body) = ask(port, "GET", "/api/state", &me, b"");
    assert_eq!(status, 200);
    let text = String::from_utf8_lossy(&body).to_string();
    let at = text.find("\"home-").expect("a home folder") + 1;
    let home_id = &text[at..at + text[at..].find('"').unwrap()];
    // A long answer is packed for a browser that takes that, and says the same.
    let (_, head, packed) = ask(port, "GET", "/api/state", &[("Cookie", session.as_str()), ("Accept-Encoding", "gzip, br")], b"");
    assert!(head.contains("Content-Encoding: gzip") && packed.len() < body.len());
    let mut plain = String::new();
    std::io::Read::read_to_string(&mut flate2::read::GzDecoder::new(packed.as_slice()), &mut plain).unwrap();
    assert!(plain.contains(home_id));

    // Inside the home: fine. Outside it, however asked: not found.
    let me_change = [("Cookie", session.as_str()), (CHANGE_HEADER, "1")];
    assert_eq!(ask(port, "GET", &format!("/api/list?root={home_id}&path=/"), &me, b"").0, 200);
    // The list's columns "Created", "Created by", "Changed by": one answer for a whole big folder, quick, with
    // a thing for each one listed and nothing hidden.
    {
        let homes: Vec<PathBuf> = std::fs::read_dir(root.join("data/homes")).unwrap().flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
        assert_eq!(homes.len(), 1, "{homes:?}");
        let big = homes[0].join("Big");
        std::fs::create_dir_all(&big).unwrap();
        for i in 0..10_000 {
            std::fs::write(big.join(format!("file {i}.txt")), b"x").unwrap();
        }
        std::fs::write(big.join(".hidden"), b"x").unwrap();
        let t = std::time::Instant::now();
        let (status, _, body) = ask(port, "GET", &format!("/api/list/about?root={home_id}&path=/Big"), &me, b"");
        let took = t.elapsed();
        assert_eq!(status, 200);
        let about: Vec<fileflop_shared::columns::About> = serde_json::from_slice(&body).unwrap();
        assert_eq!(about.len(), 10_000);
        let (status, _, body) = ask(port, "GET", &format!("/api/list/with-about?root={home_id}&path=/Big"), &me, b"");
        assert_eq!(status, 200);
        let combined: fileflop_shared::columns::Listing = serde_json::from_slice(&body).unwrap();
        assert_eq!(combined.entries.len(), 10_000);
        assert_eq!(combined.about.len(), combined.entries.len());
        assert!(combined.entries.iter().zip(&combined.about).all(|(e, a)| e.path == a.path && e.name != ".hidden"));
        let (status, _, body) = ask(port, "GET", "/api/performance", &me, b"");
        assert_eq!(status, 200);
        let stats: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert!(stats["listing"]["count"].as_u64().unwrap() >= 3);
        assert_eq!(stats["queue_capacity"], crate::http::QUEUE_CAPACITY);
        assert!(!String::from_utf8_lossy(&body).contains(home_id));
        assert!(about.iter().all(|a| a.path.starts_with("/Big") && a.made_by.is_none() && a.changed_by.is_none()), "put there outside Fileflop: nobody is named");
        // (The file system of the computer running the tests may not say when files were made: not checked.)
        assert!(took < std::time::Duration::from_secs(5), "{took:?}");
        eprintln!("list/about of 10,000 files: {took:?}");
        let hidden: Vec<fileflop_shared::columns::About> = serde_json::from_slice(&ask(port, "GET", &format!("/api/list/about?root={home_id}&path=/Big&hidden=1"), &me, b"").2).unwrap();
        assert_eq!(hidden.len(), 10_001);
        let page = |cursor: &str| {
            let url = format!("/api/list/page?root={home_id}&path=/Big&about=1&cursor={cursor}");
            let (status, _, body) = ask(port, "GET", &url, &me, b"");
            assert_eq!(status, 200);
            serde_json::from_slice::<fileflop_shared::columns::Page>(&body).unwrap()
        };
        let first = page("");
        assert_eq!(first.entries.len(), 250);
        let cursor = first.next.unwrap();
        let rest = page(&cursor);
        assert!(rest.append && rest.next.is_none());
        assert!(first.entries.iter().chain(&rest.entries).map(|e| &e.path).eq(combined.entries.iter().map(|e| &e.path)));
        assert!(first.about.unwrap().into_iter().chain(rest.about.unwrap()).eq(combined.about.iter().cloned()));
        let mut chunks = page("chunks");
        assert_eq!(chunks.entries.len(), 250);
        let token = chunks.next.clone().unwrap();
        let mut sizes = Vec::new();
        while let Some(next) = chunks.next.take() {
            let part = page(&next);
            assert!(part.append && part.next.as_ref() != Some(&next));
            sizes.push(part.entries.len());
            assert!(sizes.len() <= 10);
            chunks.entries.extend(part.entries);
            chunks.about.as_mut().unwrap().extend(part.about.unwrap());
            chunks.next = part.next;
        }
        assert_eq!(sizes, [1000, 1000, 1000, 1000, 1000, 1000, 1000, 1000, 1000, 750]);
        assert!(chunks.entries.iter().map(|e| &e.path).eq(combined.entries.iter().map(|e| &e.path)));
        assert_eq!(chunks.about.unwrap(), combined.about);
        let invalid = page(&format!("{token}99999999999999999999999"));
        assert!(!invalid.append && invalid.next.is_none() && invalid.entries.len() == 10_000);
        let preview = page("adaptive");
        let mut visible = preview.entries.clone();
        fileflop_shared::model::sort(&mut visible, fileflop_shared::model::SortKey::Name, true);
        assert!(visible.iter().enumerate().all(|(i, e)| e.name == format!("file {i}.txt")));
        let (left, right) = preview.next.as_deref().unwrap().split_once(',').unwrap();
        let second = page(right);
        let first = page(left);
        assert!(first.append && second.append && second.next.is_none());
        assert_eq!(first.next.as_deref(), Some(right));
        assert_eq!((preview.entries.len(), first.entries.len(), second.entries.len()), (250, 4875, 4875));
        assert!(preview.entries.iter().chain(&first.entries).chain(&second.entries).map(|e| &e.path).eq(combined.entries.iter().map(|e| &e.path)));
        assert!(preview.about.unwrap().into_iter().chain(first.about.unwrap()).chain(second.about.unwrap()).eq(combined.about));
        // A new name invalidates the cursor. Return a replacement, never a mismatched tail.
        std::fs::write(big.join("added.txt"), b"new").unwrap();
        let replacement = page(right);
        assert!(!replacement.append && replacement.next.is_none());
        assert_eq!(replacement.entries.len(), 10_001);
        std::fs::write(big.join("added.txt"), b"edited").unwrap();
        assert_eq!(page("").entries.iter().find(|e| e.name == "added.txt").unwrap().size, 6);
        std::fs::remove_dir_all(&big).unwrap();
    }
    for bad in ["/../../outside.txt", "..%2F..%2Foutside.txt", "/.fileflop/meta.json"] {
        let (status, _, body) = ask(port, "GET", &format!("/api/file?root={home_id}&path={bad}&mode=raw"), &me, b"");
        assert_ne!(status, 200, "{bad}");
        assert!(!String::from_utf8_lossy(&body).contains("OUTSIDE"));
    }
    // Going up from the top stays at the top: the home itself, as a zip.
    let (_, _, body) = ask(port, "GET", &format!("/api/file?root={home_id}&path=/../..&mode=download"), &me, b"");
    assert!(!String::from_utf8_lossy(&body).contains("outside.txt"));
    assert_eq!(ask(port, "GET", "/api/list?root=someone-else&path=/", &me, b"").0, 404);
    // The news: nothing without signing in; with it, a change by another page arrives at once, and the
    // connection ends when the person signs out.
    assert_eq!(get(port, "/api/events").0, 401);
    let mut news = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    news.set_read_timeout(Some(std::time::Duration::from_secs(5))).unwrap();
    news.write_all(format!("GET /api/events?me=page-a HTTP/1.1\r\nHost: localhost\r\nCookie: {session}\r\n\r\n").as_bytes()).unwrap();
    let mut heard = String::new();
    let hear_until = |stream: &mut std::net::TcpStream, heard: &mut String, what: &str| {
        let mut buf = [0u8; 2048];
        while !heard.contains(what) {
            match stream.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => heard.push_str(&String::from_utf8_lossy(&buf[..n])),
            }
        }
        heard.contains(what)
    };
    assert!(hear_until(&mut news, &mut heard, "retry:"), "the stream starts: {heard}");
    assert!(heard.contains("text/event-stream") && heard.contains("X-Frame-Options"));
    let other_page = [("Cookie", session.as_str()), (CHANGE_HEADER, "page-b"), ("Content-Type", "application/json")];
    let new_folder = format!(r#"{{"root":"{home_id}","op":{{"NewFolder":{{"dir":"/","name":"Plans"}}}}}}"#);
    assert_eq!(ask(port, "POST", "/api/op", &other_page, new_folder.as_bytes()).0, 200);
    assert!(hear_until(&mut news, &mut heard, "\"Changed\""), "the other page's change is told: {heard}");
    assert!(heard.contains(home_id) && heard.contains(r#""dirs":["/"]"#));
    assert!(!heard.contains("Plans"), "only the folder is named, not what is in it");
    // The Scratchpad: a pad is made, typed in, and the edit is heard on the news by its own page too.
    let (status, _, body) = ask(port, "POST", "/api/pad/new", &other_page, br#"{"title":"Notes","text":"abc"}"#);
    assert_eq!(status, 200);
    let body = String::from_utf8_lossy(&body).to_string();
    let pad = body.split("\"id\":\"").nth(1).unwrap().split('"').next().unwrap().to_string();
    let (_, _, body) = ask(port, "GET", &format!("/api/pad?pad={pad}"), &me, b"");
    let body = String::from_utf8_lossy(&body).to_string();
    assert!(body.contains("\"text\":\"abc\""));
    let epoch = body.split("\"epoch\":\"").nth(1).unwrap().split('"').next().unwrap().to_string();
    let edit = format!(r#"{{"pad":"{pad}","epoch":"{epoch}","revision":0,"counter":1,"op":[3,"d"]}}"#);
    assert_eq!(ask(port, "POST", "/api/pad/edit", &me, edit.as_bytes()).0, 403, "an edit is a change: the header is needed");
    assert_eq!(ask(port, "POST", "/api/pad/edit", &other_page, edit.as_bytes()).0, 200);
    assert_eq!(ask(port, "POST", "/api/pad/edit", &other_page, edit.as_bytes()).0, 200, "sent twice, taken once");
    let (_, _, body) = ask(port, "GET", &format!("/api/pad?pad={pad}"), &me, b"");
    assert!(String::from_utf8_lossy(&body).contains("\"text\":\"abcd\""));
    let behind = format!(r#"{{"pad":"{pad}","epoch":"{epoch}","revision":7,"counter":2,"op":[4,"e"]}}"#);
    assert_eq!(ask(port, "POST", "/api/pad/edit", &other_page, behind.as_bytes()).0, 409);
    assert_eq!(ask(port, "GET", "/api/pad?pad=..", &me, b"").0, 404);
    assert_eq!(ask(port, "GET", &format!("/api/pad?pad={pad}"), &[], b"").0, 401);
    // A copy of the pad as a file in the home folder; a name that is taken gets a free one.
    for name in ["Notes.md", "Notes (2).md"] {
        let to = format!(r#"{{"pad":"{pad}","root":"{home_id}","path":"/","name":"Notes.md"}}"#);
        let (status, _, body) = ask(port, "POST", "/api/pad/to-file", &other_page, to.as_bytes());
        assert_eq!(status, 200);
        assert!(String::from_utf8_lossy(&body).contains(name), "{name}");
    }
    let outside = format!(r#"{{"pad":"{pad}","root":"{home_id}","path":"/../..","name":"x.md"}}"#);
    // (".." in a path is dropped: the copy lands in the home folder, never above it.)
    ask(port, "POST", "/api/pad/to-file", &other_page, outside.as_bytes());
    assert!(!root.join("data/x.md").exists() && !root.join("data/homes/x.md").exists());
    let from = format!(r#"{{"root":"{home_id}","path":"/Notes.md"}}"#);
    let (status, _, body) = ask(port, "POST", "/api/pad/from-file", &other_page, from.as_bytes());
    assert_eq!(status, 200);
    assert!(String::from_utf8_lossy(&body).contains("\"preview\":\"abcd\""));
    let from = format!(r#"{{"root":"{home_id}","path":"/../outside.txt"}}"#);
    assert_ne!(ask(port, "POST", "/api/pad/from-file", &other_page, from.as_bytes()).0, 200, "nothing outside becomes a pad");
    assert!(hear_until(&mut news, &mut heard, r#""op":[3,"d"]"#), "the edit is on the news: {heard}");
    assert!(heard.contains(r#"{"Pad":{"#) && heard.contains("\"Pads\""));

    // A move answers with where each thing is now, so the page can take it back.
    assert_eq!(ask(port, "POST", "/api/op", &other_page, format!(r#"{{"root":"{home_id}","op":{{"NewFolder":{{"dir":"/","name":"Inbox"}}}}}}"#).as_bytes()).0, 200);
    let (status, _, body) = ask(port, "POST", "/api/op", &other_page, format!(r#"{{"root":"{home_id}","op":{{"Move":{{"paths":["/Plans"],"target":"/Inbox"}}}}}}"#).as_bytes());
    assert_eq!(status, 200);
    assert!(String::from_utf8_lossy(&body).contains(r#""select":["/Inbox/Plans"]"#));

    // A member gets nothing of the control panel: the admin view without people, sign-in settings or the
    // server's folders, and every admin change refused.
    let admin_json = [("Cookie", session.as_str()), (CHANGE_HEADER, "1"), ("Content-Type", "application/json")];
    let riley = br#"{"AddPerson":{"name":"riley","display":"Riley","password":"a long member password","admin":false}}"#;
    assert_eq!(ask(port, "POST", "/api/admin", &admin_json, riley).0, 200);
    let (status, head, _) = ask(port, "POST", "/api/sign-in", &with, br#"{"name":"riley","password":"a long member password"}"#);
    assert_eq!(status, 200);
    let line = head.lines().find(|l| l.to_ascii_lowercase().starts_with("set-cookie:") && l.contains("ff_session=")).expect("riley's cookie");
    let member = line.split_once(':').unwrap().1.trim().split(';').next().unwrap().to_string();
    let (status, _, body) = ask(port, "GET", "/api/admin", &[("Cookie", member.as_str())], b"");
    assert_eq!(status, 200, "a member asks this for their own mounts");
    let seen: fileflop_shared::api::AdminView = serde_json::from_slice(&body).unwrap();
    assert!(seen.users.is_empty() && seen.provider.issuer.is_empty() && seen.provider.redirect.is_empty() && seen.data_dir.is_empty());
    assert!(!seen.directory.settings.enabled && seen.directory.settings.address.is_empty());
    let text = String::from_utf8_lossy(&body);
    assert!(!text.contains("riley") && !text.contains("admin\""), "no names of people: {text}");
    let (status, _, body) = ask(port, "GET", "/api/admin", &me, b"");
    assert_eq!(status, 200);
    assert!(String::from_utf8_lossy(&body).contains("\"riley\""), "the admin sees the people");
    let member_json = [("Cookie", member.as_str()), (CHANGE_HEADER, "1"), ("Content-Type", "application/json")];
    for op in [
        r#"{"AddPerson":{"name":"sam","display":"","password":"another long password","admin":true}}"#,
        r#"{"SetRole":{"id":"x","admin":true}}"#,
        r#"{"SetDisabled":{"id":"x","disabled":true}}"#,
        r#"{"Approve":{"id":"x"}}"#,
        r#"{"Refuse":{"id":"x"}}"#,
        r#""LetAskAgain""#,
        r#"{"SaveAccess":{"users":[],"provider_groups":"","directory_groups":"","approval":true}}"#,
        r#"{"RemoveUser":{"id":"x"}}"#,
        r#"{"AddSection":{"name":"Team","folder":"/","writable":true}}"#,
        r#"{"SaveProvider":{"enabled":true,"issuer":"https://login.example.org","client_id":"fileflop","client_secret":null,"create_accounts":true}}"#,
        r#"{"SaveServer":{"sharing":false,"helpers":{}}}"#,
        r#"{"LinkDirectory":{"id":"x","name":"alice"}}"#,
        r#"{"Unlink":{"id":"x","directory":true}}"#,
        r#"{"RemovePlace":{"id":"x","section":true}}"#,
        r#"{"RenamePlace":{"id":"x","section":true,"name":"Mine now"}}"#,
    ] {
        assert_eq!(ask(port, "POST", "/api/admin", &member_json, op.as_bytes()).0, 403, "{op}");
    }
    // An admin approves or refuses only someone who waits for approval.
    for op in [format!(r#"{{"Approve":{{"id":"{home_id}"}}}}"#), r#"{"Refuse":{"id":"nobody"}}"#.to_string()] {
        let (status, _, body) = ask(port, "POST", "/api/admin", &admin_json, op.as_bytes());
        assert!(status == 400 && String::from_utf8_lossy(&body).contains("isn't waiting"), "{op}: {status}");
    }
    // A member never mounts a folder of the server or a network folder (nor, unless an admin allows it, their
    // own FTP, S3 or SMB: `members_add_storage_is_a_switch`).
    for kind in [fileflop_shared::api::MountKind::Folder, fileflop_shared::api::MountKind::Nfs] {
        let n = fileflop_shared::api::NewMount { name: "Root".into(), kind, folder: "/".into(), nfs_source: String::new(), ftp_host: String::new(), ftp_port: String::new(), ftp_user: String::new(), ftp_password: String::new(), ftp_dir: String::new(), s3: Default::default(), smb: Default::default(), encrypt: false, writable: true, everyone: true, for_groups: false, groups: Vec::new() };
        let op = serde_json::to_string(&fileflop_shared::api::AdminOp::AddMount(n)).unwrap();
        assert_eq!(ask(port, "POST", "/api/admin", &member_json, op.as_bytes()).0, 403, "{op}");
    }
    let directory = serde_json::to_string(&fileflop_shared::api::AdminOp::SaveDirectory(Default::default())).unwrap();
    assert_eq!(ask(port, "POST", "/api/admin", &member_json, directory.as_bytes()).0, 403);
    let try_it = serde_json::to_string(&fileflop_shared::api::DirectoryTry { settings: Default::default(), name: "alice".into(), password: String::new() }).unwrap();
    assert_eq!(ask(port, "POST", "/api/ldap-try", &member_json, try_it.as_bytes()).0, 403);
    assert_eq!(ask(port, "GET", "/api/folders?path=/", &[("Cookie", member.as_str())], b"").0, 403);
    assert_eq!(ask(port, "POST", "/api/admin", &[("Cookie", member.as_str()), ("Content-Type", "application/json")], riley).0, 403, "and without the header");

    the_log_holds_what_happened_and_no_secret(port, &root, home_id, &session, &member);
    crate::export::tests::export_holds(port, &root, &session, &member, ENV_MAIL_SECRET);

    audit_grants(port, &session, &member);
    member_homes_can_be_switched_off(port, &root, &session, &member);

    members_add_storage_is_a_switch(port, &session, &member);

    external_storage_is_changed_in_place(port, &root, &session, &member);

    homes_in_mounted_sources(port, &root, &session, &member);

    // The order of a person's side list: kept with their choices, tidied, and given back.
    {
        let riley = [("Cookie", member.as_str()), (CHANGE_HEADER, "riley-page"), ("Content-Type", "application/json")];
        let state = || serde_json::from_slice::<fileflop_shared::api::State>(&ask(port, "GET", "/api/state", &[("Cookie", member.as_str())], b"").2).unwrap();
        let mut prefs = state().prefs;
        assert!(prefs.side_order.is_empty(), "no order of one's own at first");
        prefs.side_order = ["view:trash", "s-gone", "view:photos", "view:trash", &"x".repeat(500)].map(String::from).to_vec();
        assert_eq!(ask(port, "POST", "/api/prefs", &riley, serde_json::to_string(&prefs).unwrap().as_bytes()).0, 200);
        assert_eq!(state().prefs.side_order, ["s-gone", "view:photos", "view:trash"], "no id twice, none too long");
        // Widths pulled: kept, clamped, no more than so many.
        let mut prefs = state().prefs;
        prefs.list_widths = (0..200).map(|i| (format!("c{i:03}"), i as f32 * 5.0)).collect();
        prefs.list_widths.insert("size".into(), f32::MAX);
        prefs.details_width = 9000.0;
        prefs.columns_width = 1.0;
        assert_eq!(ask(port, "POST", "/api/prefs", &riley, serde_json::to_string(&prefs).unwrap().as_bytes()).0, 200);
        let kept = state().prefs;
        assert_eq!(kept.list_widths.len(), fileflop_shared::columns::MOST_KEPT);
        assert!(kept.list_widths.values().all(|w| (fileflop_shared::columns::LIST_LEAST..=fileflop_shared::columns::LIST_MOST).contains(w)));
        assert_eq!(kept.list_widths["c000"], fileflop_shared::columns::LIST_LEAST);
        assert_eq!((kept.details_width, kept.columns_width), (fileflop_shared::columns::DETAILS_MOST, fileflop_shared::columns::COLUMNS_LEAST));
        let old = br#"{"theme":"auto","grid":false}"#;
        assert_eq!(ask(port, "POST", "/api/prefs", &riley, old).0, 200, "choices stored before there was an order still load");
        assert!(state().prefs.side_order.is_empty());
    }

    settings_from_the_environment_hold(port, &root, &session);

    // A rating: kept from the page's notes, told to the other open pages, and a folder's size worked out on
    // request; another person's folder is refused.
    // (Only a change of notes, the trash or links is told as "everywhere" here: none came before.)
    let changed_before = heard.matches(r#""all":true"#).count();
    let notes = format!(r#"{{"root":"{home_id}","op":{{"Notes":{{"meta":{{"ratings":{{"Inbox":4,"Inbox/Plans":9}}}}}}}}}}"#);
    assert_eq!(ask(port, "POST", "/api/op", &other_page, notes.as_bytes()).0, 200);
    let (_, _, body) = ask(port, "GET", &format!("/api/meta?root={home_id}"), &me, b"");
    let kept: Meta = serde_json::from_slice(&body).unwrap();
    assert_eq!(kept.rating("Inbox"), 4);
    assert_eq!(kept.rating("Inbox/Plans"), 0, "only one to five is kept");
    let mut told = false;
    while !told {
        let mut buf = [0u8; 2048];
        match news.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => heard.push_str(&String::from_utf8_lossy(&buf[..n])),
        }
        told = heard.matches(r#""all":true"#).count() > changed_before;
    }
    assert!(told, "the rating is on the news: {heard}");
    let (status, _, body) = ask(port, "GET", &format!("/api/size?root={home_id}&path=/"), &me, b"");
    assert_eq!(status, 200);
    let size: fileflop_shared::api::FolderSize = serde_json::from_slice(&body).unwrap();
    assert!(size.complete && size.files >= 2, "{size:?}");
    assert_eq!(ask(port, "GET", &format!("/api/size?root={home_id}&path=/"), &[("Cookie", member.as_str())], b"").0, 404, "not riley's folder");
    assert_eq!(get(port, &format!("/api/size?root={home_id}&path=/")).0, 401);
    first_lines_stay_inside_and_short(port, &root, home_id, &session, &member);
    downloads_stream_and_encrypt(port, &root, home_id, &session, &member);

    sharing_with_people_reaches_only_the_folder(port, &root, home_id, &session, &member);

    searching_inside_files(port, &root, home_id, &session, &member);

    crate::editors::tests::editing_holds(port, &root, home_id, &session, &member);

    crate::editors::tests::text_editing_holds(port, &root, home_id, &session, &member);

    groups_and_rights_hold(port, &root, home_id, &session, &member);

    crate::room_tests::quotas_hold(port, &root, home_id, &session, &member);

    crate::usage::tests::usage_holds(port, &session, &member);
    crate::upload_pieces_tests::pieces_hold(port, &root, home_id, &session, &member);
    crate::playable::tests::media_answers_hold(port, &root, home_id, &session, &member);
    crate::mail_file::tests::mail_files_hold(port, home_id, &session, &member);
    crate::tarball::tests::tars_hold(port, home_id, &session);

    crate::control::tests::the_control_panel_holds(port, home_id, &session, &member);

    crate::tab_icon::tests::the_tab_icon_holds(port, &session, &member);

    own_fields_hold(port, home_id, &session, &member);

    crate::pad_share::tests::pads_are_shared_only_with_whom_they_are_given(port, &root, &session);
    crate::pad_share::tests::pasted_files_go_into_the_scratchpad_folder(port, &root, &session, home_id);
    crate::collection_share::tests::collections_are_shared_only_with_whom_they_are_given(port, &root, &session);

    // A member reads nobody's details, their own neither, and can't change them.
    let riley_id = {
        let all: fileflop_shared::api::AdminView = serde_json::from_slice(&ask(port, "GET", "/api/admin", &me, b"").2).unwrap();
        let r = all.users.iter().find(|u| u.name == "riley").unwrap().clone();
        assert!(r.made > 0 && r.last_sign_in > 0, "made and last signed in are kept");
        assert!(all.users.iter().find(|u| u.name == "admin").unwrap().last_sign_in > 0, "the admin's sign-in too");
        r.id
    };
    let details = format!(r#"{{"SetDetails":{{"id":"{riley_id}","display":"Riley Reader","email":"riley@example.com","company":"Example Ltd","note":"","ends_on":""}}}}"#);
    assert_eq!(ask(port, "POST", "/api/admin", &member_json, details.as_bytes()).0, 403, "a member changes no details");
    assert_eq!(ask(port, "POST", "/api/admin", &admin_json, details.as_bytes()).0, 200);
    let (_, _, body) = ask(port, "GET", "/api/admin", &me, b"");
    assert!(String::from_utf8_lossy(&body).contains("riley@example.com"), "the admin sees the address");
    for (path, who) in [("/api/admin", &member), ("/api/state", &member)] {
        let (_, _, body) = ask(port, "GET", path, &[("Cookie", who.as_str())], b"");
        let text = String::from_utf8_lossy(&body);
        assert!(!text.contains("@example.com") && !text.contains("Example Ltd"), "{path}: {text}");
    }
    // A last day already gone: riley's open session stops working at once, and signing in says why.
    let gone = format!(r#"{{"SetDetails":{{"id":"{riley_id}","display":"Riley Reader","email":"riley@example.com","company":"","note":"","ends_on":"2000-01-01"}}}}"#);
    assert_eq!(ask(port, "POST", "/api/admin", &admin_json, gone.as_bytes()).0, 200);
    assert_eq!(ask(port, "GET", "/api/admin", &[("Cookie", member.as_str())], b"").0, 401);
    let (status, _, body) = ask(port, "POST", "/api/sign-in", &with, br#"{"name":"riley","password":"a long member password"}"#);
    assert_eq!(status, 401);
    assert!(String::from_utf8_lossy(&body).contains("This account ended on 1 January 2000"));
    // The only admin can't be ended, nor end themselves.
    let (admin_id, _) = {
        let all: fileflop_shared::api::AdminView = serde_json::from_slice(&ask(port, "GET", "/api/admin", &me, b"").2).unwrap();
        let u = all.users.iter().find(|u| u.name == "admin").unwrap().clone();
        (u.id, u.ends_on)
    };
    let end_me = format!(r#"{{"SetDetails":{{"id":"{admin_id}","display":"","email":"","company":"","note":"","ends_on":"2000-01-01"}}}}"#);
    assert_eq!(ask(port, "POST", "/api/admin", &admin_json, end_me.as_bytes()).0, 400);
    assert_eq!(ask(port, "GET", "/api/admin", &me, b"").0, 200, "still in");

    slow_clients_hold_no_worker(port, home_id, &session);

    // Signing in through an organisation is off here: starting or coming back keeps nothing for anyone.
    let (status, head, _) = ask(port, "GET", "/oidc/start", &[], b"");
    assert_eq!(status, 303);
    assert!(!head.to_ascii_lowercase().contains("set-cookie"), "{head}");
    let waiting = format!("ff_signin={}", crate::share::new_token());
    let (status, head, _) = ask(port, "GET", "/oidc/callback?code=x&state=y", &[("Cookie", waiting.as_str())], b"");
    assert_eq!(status, 303);
    assert!(!head.to_ascii_lowercase().contains("set-cookie"), "{head}");
    let state: fileflop_shared::api::State = serde_json::from_slice(&ask(port, "GET", "/api/state", &[("Cookie", waiting.as_str())], b"").2).unwrap();
    assert_eq!(state.sign_in_error, None, "nothing was kept under that key");

    // Signed out, the cookie is worth nothing.
    assert_eq!(ask(port, "POST", "/api/sign-out", &me_change, b"").0, 200);
    assert!(hear_until(&mut news, &mut heard, "Closed"), "the news ends with the sign-in: {heard}");
    assert_eq!(ask(port, "GET", &format!("/api/list?root={home_id}&path=/"), &me, b"").0, 401);
}

/// The status of a request sent as it is, when an answer comes within a few seconds.
fn answered_soon(port: u16, request: &str) -> Option<u16> {
    let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).ok()?;
    s.set_read_timeout(Some(std::time::Duration::from_secs(5))).ok()?;
    s.write_all(request.as_bytes()).ok()?;
    let mut buf = [0u8; 64];
    let n = s.read(&mut buf).ok()?;
    String::from_utf8_lossy(&buf[..n]).split_whitespace().nth(1)?.parse().ok()
}

/// More slow clients than the server has workers, of every kind: downloads read slowly, request bodies that
/// come slowly or never (signed in or not, with or without the change header, in pieces), and a health check
/// with a body that never comes. The health check, a folder's list and signing in are still answered at once.
fn slow_clients_hold_no_worker(port: u16, home_id: &str, session: &str) {
    use std::net::TcpStream;
    let change = [("Cookie", session), (CHANGE_HEADER, "1")];
    // Big enough that its download can't wait in the connection's buffers.
    let big = vec![b'x'; 48 * 1024 * 1024];
    assert_eq!(ask(port, "POST", &format!("/api/upload?root={home_id}&dir=/&name=big.bin"), &change, &big).0, 200);
    let open = |text: String| {
        let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
        s.write_all(text.as_bytes()).unwrap();
        s
    };
    let mut slow = Vec::new();
    for _ in 0..20 {
        // A download nobody reads.
        slow.push(open(format!("GET /api/file?root={home_id}&path=/big.bin&mode=download HTTP/1.1\r\nHost: localhost\r\nCookie: {session}\r\n\r\n")));
        // A sign-in whose body stops coming.
        slow.push(open(format!("POST /api/sign-in HTTP/1.1\r\nHost: localhost\r\n{CHANGE_HEADER}: 1\r\nContent-Length: 100000\r\n\r\n{{\"name\":")));
        // A change without the header, refused, whose body never comes.
        slow.push(open("POST /api/op HTTP/1.1\r\nHost: localhost\r\nContent-Length: 100000\r\n\r\n".to_string()));
        // A health check with a body that never comes.
        slow.push(open("GET /healthz HTTP/1.1\r\nHost: localhost\r\nContent-Length: 5000\r\n\r\n".to_string()));
        // A body in pieces that never ends.
        slow.push(open(format!("POST /api/sign-in HTTP/1.1\r\nHost: localhost\r\n{CHANGE_HEADER}: 1\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhello\r\n")));
    }
    std::thread::sleep(std::time::Duration::from_millis(500));
    for _ in 0..3 {
        assert_eq!(answered_soon(port, "GET /healthz HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n"), Some(200), "the health check");
        assert_eq!(answered_soon(port, &format!("GET /api/list?root={home_id}&path=/ HTTP/1.1\r\nHost: localhost\r\nCookie: {session}\r\nConnection: close\r\n\r\n")), Some(200), "a folder's list");
        let good = r#"{"name":"admin","password":"a long test password"}"#;
        let sign_in = format!("POST /api/sign-in HTTP/1.1\r\nHost: localhost\r\n{CHANGE_HEADER}: 1\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{good}", good.len());
        assert_eq!(answered_soon(port, &sign_in), Some(200), "signing in");
    }
    drop(slow);
    let gone = ask(port, "POST", "/api/op", &[("Cookie", session), (CHANGE_HEADER, "1"), ("Content-Type", "application/json")], format!(r#"{{"root":"{home_id}","op":{{"Delete":{{"paths":["/big.bin"]}}}}}}"#).as_bytes());
    assert_eq!(gone.0, 200);
}

const ENV_MAIL_SECRET: &str = "env-mail-secret-Kx72";

/// "My files" switched off for members (`the_server_lets_in_only_who_signed_in`): every request on the
/// member's home is refused (with a key too), their sharing link and the folder they shared stop working, a
/// shared section still works, the admin keeps their own files, nothing on disk is touched, and switching it
/// back brings everything back (the thing of the home in a collection too).
fn member_homes_can_be_switched_off(port: u16, root: &std::path::Path, session: &str, member: &str) {
    use fileflop_shared::api::{AdminView, KeyAnswer, RootKind, ShareView, State};
    use fileflop_shared::collections::{CollectionDone, CollectionShown};
    let admin = [("Cookie", session), (CHANGE_HEADER, "admin-page"), ("Content-Type", "application/json")];
    let riley = [("Cookie", member), (CHANGE_HEADER, "riley-page"), ("Content-Type", "application/json")];
    let get_as = |cookie: &str, path: &str| ask(port, "GET", path, &[("Cookie", cookie)], b"");
    let state_of = |cookie: &str| serde_json::from_slice::<State>(&get_as(cookie, "/api/state").2).unwrap();
    let switch = |on: bool| ask(port, "POST", "/api/admin", &admin, format!(r#"{{"SetMemberHomes":{{"on":{on}}}}}"#).as_bytes()).0;

    // Riley's own files, a section for everyone, a link, a folder shared with the admin, a key, a collection.
    let home = state_of(member).roots.into_iter().find(|r| r.kind == RootKind::Home).expect("riley has My files").id;
    let disk = root.join("data/homes").join(home.trim_start_matches("home-"));
    std::fs::create_dir_all(disk.join("Aside/Inner")).unwrap();
    std::fs::write(disk.join("Aside/mine.txt"), b"RILEYS-OWN").unwrap();
    let team = root.join("handbook");
    std::fs::create_dir_all(&team).unwrap();
    std::fs::write(team.join("rules.txt"), b"RULES").unwrap();
    let add = format!(r#"{{"AddSection":{{"name":"Handbook","folder":"{}","writable":true}}}}"#, team.display());
    assert_eq!(ask(port, "POST", "/api/admin", &admin, add.as_bytes()).0, 200);
    let section = state_of(member).roots.into_iter().find(|r| r.name == "Handbook").expect("riley sees the section").id;
    // Another name: the same section (its id, folder and files), under the new name; no empty or taken name.
    let rename = |name: &str| ask(port, "POST", "/api/admin", &admin, format!(r#"{{"RenamePlace":{{"id":"{section}","section":true,"name":"{name}"}}}}"#).as_bytes()).0;
    assert_eq!(rename("  Rules of the house "), 200);
    assert_eq!(state_of(member).roots.into_iter().find(|r| r.id == section).expect("still there").name, "Rules of the house");
    assert_eq!(get_as(member, &format!("/api/file?root={section}&path=/rules.txt&mode=raw")).0, 200);
    assert_eq!(rename("  "), 400);
    let other = r#"{"AddSection":{"name":"Other","folder":"","writable":true}}"#;
    assert_eq!(ask(port, "POST", "/api/admin", &admin, other.as_bytes()).0, 200);
    assert_eq!(rename("other"), 400);
    assert_eq!(rename("Handbook"), 200);
    let op_as = |place: &str, op: &str| ask(port, "POST", "/api/op", &riley, format!(r#"{{"root":"{place}","op":{op}}}"#).as_bytes()).0;
    assert_eq!(op_as(&home, r#"{"Link":{"path":"/Aside/mine.txt","days":null}}"#), 200);
    let meta: Meta = serde_json::from_slice(&get_as(member, &format!("/api/meta?root={home}")).2).unwrap();
    let token = meta.links.iter().find(|l| l.path == "Aside/mine.txt").expect("the link").token.clone();
    assert_eq!(get(port, &format!("/s/{token}/download")), (200, b"RILEYS-OWN".to_vec()));
    let (status, _, body) = ask(port, "POST", "/api/share", &riley, br#"{"Give":{"path":"/Aside","to":["admin"],"writable":false}}"#);
    assert_eq!(status, 200);
    let share = serde_json::from_slice::<Vec<ShareView>>(&body).unwrap()[0].id.clone();
    let admin_sees_it = || state_of(session).roots.iter().any(|r| r.kind == RootKind::Shared && r.id == share);
    assert!(admin_sees_it());
    let (status, _, body) = ask(port, "POST", "/api/keys", &riley, br#"{"Make":{"name":"script","change":true,"last_day":""}}"#);
    assert_eq!(status, 200);
    let made: KeyAnswer = serde_json::from_slice(&body).unwrap();
    let bearer = format!("Bearer {}", made.made.unwrap());
    let key_id = made.keys.iter().find(|k| k.name == "script").unwrap().id.clone();
    let by_key = |path: &str| ask(port, "GET", path, &[("Authorization", bearer.as_str())], b"").0;
    assert_eq!(by_key(&format!("/api/list?root={home}&path=/")), 200);
    let make = format!(r#"{{"Make":{{"name":"Trip","things":[{{"root":"{home}","path":"/Aside/mine.txt"}},{{"root":"{section}","path":"/rules.txt"}}]}}}}"#);
    let (status, _, body) = ask(port, "POST", "/api/collection", &riley, make.as_bytes());
    assert_eq!(status, 200, "{}", String::from_utf8_lossy(&body));
    let collection = serde_json::from_slice::<CollectionDone>(&body).unwrap().id;
    let shown = || serde_json::from_slice::<CollectionShown>(&get_as(member, &format!("/api/collection?id={collection}")).2).unwrap().items.len();
    assert_eq!(shown(), 2);

    // Only an admin switches it.
    assert_eq!(ask(port, "POST", "/api/admin", &riley, br#"{"SetMemberHomes":{"on":false}}"#).0, 403);
    assert_eq!(switch(false), 200);
    let view: AdminView = serde_json::from_slice(&get_as(session, "/api/admin").2).unwrap();
    assert!(view.no_member_homes);
    let seen: AdminView = serde_json::from_slice(&get_as(member, "/api/admin").2).unwrap();
    assert!(!seen.no_member_homes, "a member isn't told the setting");

    // Riley: no My files among the places; the section is still there and works.
    let roots = state_of(member).roots;
    assert!(roots.iter().all(|r| r.kind != RootKind::Home && r.id != home), "{roots:?}");
    assert!(roots.iter().any(|r| r.id == section));
    assert_eq!(get_as(member, &format!("/api/file?root={section}&path=/rules.txt&mode=raw")).2, b"RULES");
    assert_eq!(op_as(&section, r#"{"NewFolder":{"dir":"/","name":"Riley was here"}}"#), 200);
    assert_eq!(by_key(&format!("/api/list?root={section}&path=/")), 200);
    // Every way into the home is refused, with a plain sentence and nothing of what is in it.
    let refused = |what: &str, status: u16, body: &[u8]| {
        assert!(status == 403 || status == 404, "{what}: {status}");
        let text = String::from_utf8_lossy(body);
        assert!(!text.contains("RILEYS-OWN") && !text.contains("mine.txt") && !text.contains("Inner"), "{what}: {text}");
    };
    assert_eq!(get_as(member, "/api/performance").0, 403);
    for path in ["/", "/Aside", "/Aside/mine.txt"] {
        for what in ["list", "list/about", "list/with-about", "index", "meta", "size", "thumb", "preview", "detail", "text", "head", "text/open", "zip", "comments", "edit", "edit/made", "as-pdf"] {
            let (status, _, body) = get_as(member, &format!("/api/{what}?root={home}&path={path}"));
            refused(&format!("{what} {path}"), status, &body);
        }
        for mode in ["raw", "download", "inline"] {
            let (status, _, body) = get_as(member, &format!("/api/file?root={home}&path={path}&mode={mode}"));
            refused(&format!("file {path} {mode}"), status, &body);
        }
    }
    let (status, _, body) = get_as(member, &format!("/api/list?root={home}&path=/"));
    assert_eq!(status, 403);
    assert!(String::from_utf8_lossy(&body).contains("My files is switched off here"));
    let (status, _, body) = get_as(member, &format!("/api/search?root={home}&q=riley"));
    refused("search", status, &body);
    for (route, body) in [
        ("/api/op", format!(r#"{{"root":"{home}","op":{{"NewFolder":{{"dir":"/","name":"New"}}}}}}"#)),
        ("/api/op", format!(r#"{{"root":"{home}","op":{{"Trash":{{"paths":["/Aside/mine.txt"]}}}}}}"#)),
        ("/api/op", format!(r#"{{"root":"{home}","op":{{"Link":{{"path":"/Aside","days":null}}}}}}"#)),
        ("/api/op", format!(r#"{{"root":"{section}","op":{{"SendTo":{{"paths":["/rules.txt"],"to":"{home}"}}}}}}"#)),
        ("/api/upload?root=HOME&dir=/&name=new.txt", "NEW".to_string()),
        ("/api/download", format!(r#"{{"root":"{home}","paths":["/Aside"],"encrypt":false,"password":"Generate"}}"#)),
        ("/api/comment", format!(r#"{{"root":"{home}","path":"/Aside/mine.txt","op":{{"Add":{{"text":"hi"}}}}}}"#)),
        ("/api/share", r#"{"Give":{"path":"/Aside/Inner","to":["admin"],"writable":false}}"#.to_string()),
        ("/api/collection", format!(r#"{{"Make":{{"name":"Two","things":[{{"root":"{home}","path":"/Aside"}}]}}}}"#)),
        ("/api/pad/from-file", format!(r#"{{"root":"{home}","path":"/Aside/mine.txt"}}"#)),
        ("/api/text/save", format!(r#"{{"root":"{home}","path":"/Aside/mine.txt","text":"X","stamp":"","overwrite":true}}"#)),
        ("/api/pad/to-file", format!(r#"{{"pad":"none","root":"{home}","path":"/","name":"x.md"}}"#)),
        ("/api/edit/save?root=HOME&dir=/Aside&name=copy.docx&how=keep&stamp=&editor=samplecraft", "DOC".to_string()),
    ] {
        let route = route.replace("HOME", &home);
        let (status, _, answer) = ask(port, "POST", &route, &riley, body.as_bytes());
        refused(&route, status, &answer);
    }
    assert_eq!(by_key(&format!("/api/list?root={home}&path=/")), 403, "a key neither");
    assert_eq!(by_key(&format!("/api/file?root={home}&path=/Aside/mine.txt&mode=raw")), 403);
    // Nothing of the home is listed as shared by riley, given to the admin, or reachable by the link.
    assert_eq!(get_as(member, "/api/shares").2, b"[]");
    assert!(!admin_sees_it(), "a folder shared from the home is put aside");
    assert_eq!(get_as(session, &format!("/api/list?root={share}&path=/")).0, 404);
    assert_eq!(get(port, &format!("/s/{token}/download")).0, 404);
    assert!(String::from_utf8_lossy(&get_as(session, "/api/links/all").2).contains("riley"), "the admin still sees the link");
    // The collection shows what is reachable, and keeps the thing of the home.
    assert_eq!(shown(), 1);
    // The admin keeps their own files.
    assert!(state_of(session).roots.iter().any(|r| r.kind == RootKind::Home));
    // Nothing on disk was touched.
    assert_eq!(std::fs::read(disk.join("Aside/mine.txt")).unwrap(), b"RILEYS-OWN");
    assert!(!disk.join("New").exists() && !disk.join("new.txt").exists() && !disk.join("rules.txt").exists());

    // Switched on again: everything is back as it was.
    assert_eq!(switch(true), 200);
    assert!(state_of(member).roots.iter().any(|r| r.id == home));
    assert_eq!(get_as(member, &format!("/api/file?root={home}&path=/Aside/mine.txt&mode=raw")).2, b"RILEYS-OWN");
    assert_eq!(by_key(&format!("/api/list?root={home}&path=/")), 200);
    assert_eq!(get(port, &format!("/s/{token}/download")), (200, b"RILEYS-OWN".to_vec()));
    assert!(admin_sees_it());
    assert_eq!(serde_json::from_slice::<Vec<ShareView>>(&get_as(member, "/api/shares").2).unwrap().len(), 1);
    assert_eq!(shown(), 2, "the thing of the home is in the collection again");

    // Tidied up for the tests after this one.
    assert_eq!(op_as(&home, &format!(r#"{{"StopLink":{{"token":"{token}"}}}}"#)), 200);
    assert_eq!(ask(port, "POST", "/api/share", &riley, format!(r#"{{"End":{{"id":"{share}"}}}}"#).as_bytes()).0, 200);
    assert_eq!(ask(port, "POST", "/api/keys", &riley, format!(r#"{{"End":{{"id":"{key_id}"}}}}"#).as_bytes()).0, 200);
    assert_eq!(ask(port, "POST", "/api/collection", &riley, format!(r#"{{"Remove":{{"id":"{collection}"}}}}"#).as_bytes()).0, 200);
    assert_eq!(ask(port, "POST", "/api/admin", &admin, format!(r#"{{"RemovePlace":{{"id":"{section}","section":true}}}}"#).as_bytes()).0, 200);
    std::fs::remove_dir_all(disk.join("Aside")).unwrap();
}

/// A person's files in a folder of a mounted source (`the_server_lets_in_only_who_signed_in`, the Users page):
/// only admins choose it; the files are then served from there, the old ones stay where they were and are back
/// when switched back; every folder that isn't fit is refused with a plain sentence; the default for new users
/// and "apply to the users who still have the default"; a source that is away gets nothing written under it.
fn homes_in_mounted_sources(port: u16, root: &std::path::Path, session: &str, member: &str) {
    use fileflop_shared::api::{AdminView, State};
    use fileflop_shared::users::{MountFolders, UsersView};
    let admin = [("Cookie", session), (CHANGE_HEADER, "admin-page"), ("Content-Type", "application/json")];
    let riley = [("Cookie", member), (CHANGE_HEADER, "riley-page"), ("Content-Type", "application/json")];
    let get_as = |cookie: &str, path: &str| ask(port, "GET", path, &[("Cookie", cookie)], b"");
    let text = |b: &[u8]| String::from_utf8_lossy(b).to_string();
    let post = |who: &[(&str, &str)], path: &str, body: String| {
        let (status, _, b) = ask(port, "POST", path, who, body.as_bytes());
        (status, String::from_utf8_lossy(&b).to_string())
    };
    let users = || serde_json::from_slice::<UsersView>(&get_as(session, "/api/users/view").2).unwrap();
    let state_of = |cookie: &str| serde_json::from_slice::<State>(&get_as(cookie, "/api/state").2).unwrap();
    let admin_view = || serde_json::from_slice::<AdminView>(&get_as(session, "/api/admin").2).unwrap();
    let riley_id = admin_view().users.into_iter().find(|u| u.name == "riley").unwrap().id;
    let home = format!("home-{riley_id}");
    let set_home = |choice: &str| post(&admin, "/api/users/home", format!(r#"{{"id":"{riley_id}","choice":{choice}}}"#));

    // Only admins, and only with the header.
    assert_eq!(get_as(member, "/api/users/view").0, 403);
    assert_eq!(post(&riley, "/api/users/sync", String::new()).0, 403);
    assert_eq!(post(&riley, "/api/users/home", format!(r#"{{"id":"{riley_id}","choice":"Own"}}"#)).0, 403);
    assert_eq!(ask(port, "POST", "/api/users/home", &[("Cookie", session), ("Content-Type", "application/json")], br#"{"id":"x","choice":"Own"}"#).0, 403);
    // Without a directory, the sync says what is needed.
    let v = users();
    assert!(v.sync_off.contains("LDAP"), "{}", v.sync_off);
    assert!(post(&admin, "/api/users/sync", String::new()).1.contains("LDAP"));

    // riley has a file in Fileflop's own storage.
    assert_eq!(ask(port, "POST", &format!("/api/upload?root={home}&dir=/&name=before.txt"), &riley, b"BEFORE").0, 200);
    let own = root.join("data/homes").join(&riley_id);
    assert!(own.join("before.txt").exists());

    // The old file server's volume, mounted.
    let nas = root.join("nas");
    std::fs::create_dir_all(nas.join("users/riley/Projects")).unwrap();
    std::fs::write(nas.join("users/riley/Projects/plan.txt"), "PLAN FROM THE OLD SERVER").unwrap();
    std::fs::create_dir_all(nas.join("team")).unwrap();
    std::os::unix::fs::symlink(root.join("data"), nas.join("users/sneaky")).unwrap();
    let add = format!(r#"{{"AddMount":{{"name":"NAS","kind":"Folder","folder":"{}","nfs_source":"","ftp_host":"","ftp_port":"","ftp_user":"","ftp_password":"","ftp_dir":"","writable":true,"everyone":false}}}}"#, nas.display());
    assert_eq!(post(&admin, "/api/admin", add).0, 200);
    let mid = admin_view().mounts.into_iter().find(|m| m.name == "NAS").unwrap().id;
    assert!(users().mounts.iter().any(|m| m.id == mid && m.why_not.is_empty()));

    // The chooser: folders only, nothing hidden, nothing outside (the link leads out, so it isn't listed).
    let (status, _, body) = get_as(session, &format!("/api/users/folders?mount={mid}&path=users"));
    assert_eq!(status, 200, "{}", text(&body));
    let f: MountFolders = serde_json::from_slice(&body).unwrap();
    assert_eq!(f.folders, ["riley"]);
    assert!(f.writable && f.path == "users");
    // (Going up from the top stays at the top.)
    let up: MountFolders = serde_json::from_slice(&get_as(session, &format!("/api/users/folders?mount={mid}&path=../..")).2).unwrap();
    assert!(up.path.is_empty() && up.folders == ["team", "users"], "{up:?}");
    assert_ne!(get_as(session, &format!("/api/users/folders?mount={mid}&path=users/sneaky")).0, 200);
    assert_eq!(get_as(member, &format!("/api/users/folders?mount={mid}&path=")).0, 403);
    let (status, made) = post(&admin, "/api/users/new-folder", format!(r#"{{"mount":"{mid}","path":"users","name":"casey"}}"#));
    assert_eq!(status, 200, "{made}");
    assert!(nas.join("users/casey").is_dir());
    for bad in ["..", ".hidden", "a/b", ""] {
        assert_eq!(post(&admin, "/api/users/new-folder", format!(r#"{{"mount":"{mid}","path":"users","name":"{bad}"}}"#)).0, 400, "{bad}");
    }

    // Folders that can't be someone's files, each refused in a sentence.
    for (path, says) in [("", "whole mounted source"), ("../data", "isn't there"), ("users/sneaky", "isn't there"), ("users/nothing", "isn't there")] {
        let (status, body) = set_home(&format!(r#"{{"Mount":{{"mount":"{mid}","path":"{path}"}}}}"#));
        assert_eq!(status, 400, "{path}");
        assert!(body.contains(says), "{path}: {body}");
    }
    std::fs::create_dir_all(nas.join("locked")).unwrap();
    std::fs::set_permissions(nas.join("locked"), std::os::unix::fs::PermissionsExt::from_mode(0o555)).unwrap();
    let (status, body) = set_home(&format!(r#"{{"Mount":{{"mount":"{mid}","path":"locked"}}}}"#));
    assert!(status == 400 && body.contains("10001"), "{body}");
    std::fs::set_permissions(nas.join("locked"), std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();

    // riley's files on the volume: served from there; the old file stays where it was.
    let (status, body) = set_home(&format!(r#"{{"Mount":{{"mount":"{mid}","path":"users/riley"}}}}"#));
    assert_eq!(status, 200, "{body}");
    let v = users();
    let h = v.homes.iter().find(|h| h.id == riley_id).unwrap();
    assert!(h.by_hand && h.place == "NAS / users/riley" && h.away.is_empty(), "{h:?}");
    assert_eq!(get_as(member, &format!("/api/file?root={home}&path=/Projects/plan.txt&mode=raw")).2, b"PLAN FROM THE OLD SERVER");
    assert!(!text(&get_as(member, &format!("/api/list?root={home}&path=/")).2).contains("before.txt"));
    assert_eq!(ask(port, "POST", &format!("/api/upload?root={home}&dir=/&name=new.txt"), &riley, b"NEW").0, 200);
    assert_eq!(std::fs::read(nas.join("users/riley/new.txt")).unwrap(), b"NEW");
    assert!(own.join("before.txt").exists() && !own.join("new.txt").exists(), "nothing moved");
    // Trashed there: into the trash inside that folder.
    assert_eq!(post(&riley, "/api/op", format!(r#"{{"root":"{home}","op":{{"Trash":{{"paths":["/new.txt"]}}}}}}"#)).0, 200);
    assert!(!nas.join("users/riley/new.txt").exists() && nas.join("users/riley/.fileflop").is_dir());

    // Nobody else gets that folder, nor one inside it, nor one around a shared section.
    let admin_id = admin_view().users.into_iter().find(|u| u.name == "admin").unwrap().id;
    let set_for = |id: &str, path: &str| post(&admin, "/api/users/home", format!(r#"{{"id":"{id}","choice":{{"Mount":{{"mount":"{mid}","path":"{path}"}}}}}}"#));
    std::fs::create_dir_all(nas.join("users/riley/Projects/Inner")).unwrap();
    for (path, says) in [("users/riley", "already holds"), ("users/riley/Projects/Inner", "inside")] {
        let (status, body) = set_for(&admin_id, path);
        assert!(status == 400 && body.contains(says), "{path}: {body}");
    }
    let section = format!(r#"{{"AddSection":{{"name":"Team","folder":"{}","writable":true}}}}"#, nas.join("team").display());
    let (status, body) = post(&admin, "/api/admin", section);
    if status == 200 {
        let (status, body) = set_for(&admin_id, "team");
        assert!(status == 400 && body.contains("shared section"), "{body}");
    } else {
        assert!(body.contains("NAS") || body.contains("mount"), "a section in a mounted source is refused itself: {body}");
    }

    // The default for new users: checked, and then used for a new person; a choice by hand wins.
    for (pattern, says) in [("users", "{name}"), ("../{name}", "can't be a folder"), ("homes/{name}", "no folder homes")] {
        let (status, body) = post(&admin, "/api/users/default-home", format!(r#"{{"mount":"{mid}","pattern":"{pattern}"}}"#));
        assert!(status == 400 && body.contains(says), "{pattern}: {body}");
    }
    let (status, body) = post(&admin, "/api/users/default-home", format!(r#"{{"mount":"{mid}","pattern":"users/{{name}}"}}"#));
    assert_eq!(status, 200, "{body}");
    let v = users();
    assert_eq!(v.default_home.pattern, "users/{name}");
    assert!(v.default_home.example.contains("NAS / users/"), "{}", v.default_home.example);
    let jo = br#"{"AddPerson":{"name":"jo@example.com","display":"Jo","password":"a long member password","admin":false}}"#;
    assert_eq!(ask(port, "POST", "/api/admin", &admin, jo).0, 200);
    let jo_id = admin_view().users.into_iter().find(|u| u.name == "jo@example.com").unwrap().id;
    let v = users();
    let h = v.homes.iter().find(|h| h.id == jo_id).unwrap();
    assert!(!h.by_hand && h.place == "NAS / users/jo", "{h:?}");
    assert!(nas.join("users/jo").is_dir(), "made when the account was");
    // People made before still have theirs: listed to be given the default, the admin's choice for riley stays.
    assert!(v.to_apply.iter().any(|r| r.id == admin_id) && !v.to_apply.iter().any(|r| r.id == riley_id || r.id == jo_id), "{:?}", v.to_apply);
    // A collision is listed with why, never given.
    let (status, _) = post(&admin, "/api/users/apply-default", format!(r#"{{"ids":["{riley_id}"]}}"#));
    assert_eq!(status, 200);
    assert!(users().homes.iter().find(|h| h.id == riley_id).unwrap().by_hand, "by hand wins");
    let (status, body) = post(&admin, "/api/users/apply-default", format!(r#"{{"ids":["{admin_id}"]}}"#));
    assert_eq!(status, 200, "{body}");
    let admin_place = users().homes.into_iter().find(|h| h.id == admin_id).unwrap();
    assert!(admin_place.place.starts_with("NAS / users/") && !admin_place.by_hand, "{admin_place:?}");
    // Back to Fileflop's own storage for the admin (by hand), so the rest of the checks find their files.
    assert_eq!(post(&admin, "/api/users/home", format!(r#"{{"id":"{admin_id}","choice":"Own"}}"#)).0, 200);

    // The volume goes away: riley is told, and nothing is written in its place.
    std::fs::rename(&nas, root.join("nas-aside")).unwrap();
    std::fs::create_dir_all(&nas).unwrap();
    let away = state_of(member).roots.into_iter().find(|r| r.id == home).unwrap().away;
    assert!(away.contains("aren't reachable"), "{away}");
    let (status, _, body) = get_as(member, &format!("/api/list?root={home}&path=/"));
    assert!(status == 503 && text(&body).contains("aren't reachable"), "{status}");
    assert_ne!(ask(port, "POST", &format!("/api/upload?root={home}&dir=/&name=lost.txt"), &riley, b"LOST").0, 200);
    assert_ne!(post(&riley, "/api/collection", r#"{"Make":{"name":"Trip","things":[]}}"#.into()).0, 200);
    assert_eq!(std::fs::read_dir(&nas).unwrap().count(), 0, "nothing under the bare mount point");
    std::fs::remove_dir(&nas).unwrap();
    std::fs::rename(root.join("nas-aside"), &nas).unwrap();
    assert_eq!(get_as(member, &format!("/api/list?root={home}&path=/")).0, 200);

    // Back to Fileflop's own storage: the old file is there again; the volume's files stay on the volume.
    assert_eq!(set_home(r#""Own""#).0, 200);
    assert_eq!(get_as(member, &format!("/api/file?root={home}&path=/before.txt&mode=raw")).2, b"BEFORE");
    assert!(nas.join("users/riley/Projects/plan.txt").exists());
    // And to the default again: riley gets their folder on the volume back.
    assert_eq!(set_home(r#""Default""#).0, 200);
    assert_eq!(get_as(member, &format!("/api/file?root={home}&path=/Projects/plan.txt&mode=raw")).2, b"PLAN FROM THE OLD SERVER");
    // Left as it was found: riley in Fileflop's own storage, no default.
    assert_eq!(set_home(r#""Own""#).0, 200);
    assert_eq!(post(&admin, "/api/users/default-home", r#"{"mount":"","pattern":""}"#.into()).0, 200);
    let log = text(&get_as(session, "/api/log?group=Admin").2);
    assert!(log.contains("NAS / users/riley"), "written to the activity log");
}

/// Whether members may add external storage (`the_server_lets_in_only_who_signed_in`): off at first, so a
/// member's FTP server, bucket or share is refused with a plain sentence and an admin's is not; switched on,
/// the member adds one; switched off again, what they added still lists and works for them, they may remove
/// it, but they can't add another. Only an admin switches it. Left off.
fn members_add_storage_is_a_switch(port: u16, session: &str, member: &str) {
    use fileflop_shared::api::{AdminView, State};
    let admin = [("Cookie", session), (CHANGE_HEADER, "admin-page"), ("Content-Type", "application/json")];
    let riley = [("Cookie", member), (CHANGE_HEADER, "riley-page"), ("Content-Type", "application/json")];
    let get_as = |cookie: &str, path: &str| ask(port, "GET", path, &[("Cookie", cookie)], b"");
    let view_of = |cookie: &str| serde_json::from_slice::<AdminView>(&get_as(cookie, "/api/admin").2).unwrap();
    let remotes_of = |cookie: &str| serde_json::from_slice::<State>(&get_as(cookie, "/api/state").2).unwrap().remotes.into_iter().map(|r| (r.name, r.id)).collect::<Vec<_>>();
    let text = |b: &[u8]| String::from_utf8_lossy(b).to_string();
    let switch = |who: &[(&str, &str)], on: bool| ask(port, "POST", "/api/admin", who, format!(r#"{{"SetMembersAddStorage":{{"on":{on}}}}}"#).as_bytes()).0;
    // (Nothing answers at 127.0.0.1:1, so asking it fails at once.)
    let ftp = |name: &str| format!(r#"{{"AddMount":{{"name":"{name}","kind":"Ftp","folder":"","nfs_source":"","ftp_host":"127.0.0.1","ftp_port":"1","ftp_user":"","ftp_password":"","ftp_dir":"","writable":true,"everyone":false}}}}"#);
    let s3 = r#"{"AddMount":{"name":"Bucket","kind":"S3","folder":"","nfs_source":"","ftp_host":"","ftp_port":"","ftp_user":"","ftp_password":"","ftp_dir":"","s3":{"endpoint":"https://s3.example.com","bucket":"files","access_key":"AKIAEXAMPLE","secret_key":"made-up","path_style":true},"writable":true,"everyone":false}}"#;
    let smb = r#"{"AddMount":{"name":"Share","kind":"Smb","folder":"","nfs_source":"","ftp_host":"","ftp_port":"","ftp_user":"","ftp_password":"","ftp_dir":"","smb":{"server":"192.0.2.9","port":"","share":"team","user":"riley","password":"made-up"},"writable":true,"everyone":false}}"#;
    let remove = |who: &[(&str, &str)], id: &str| ask(port, "POST", "/api/admin", who, format!(r#"{{"RemovePlace":{{"id":"{id}","section":false}}}}"#).as_bytes()).0;
    let before = remotes_of(member);

    // Off at first: everyone is told so, a member's add of any kind is refused and nothing is kept.
    assert!(!view_of(session).members_add_storage && !view_of(member).members_add_storage);
    for op in [ftp("Riley's FTP").as_str(), s3, smb] {
        let (status, _, body) = ask(port, "POST", "/api/admin", &riley, op.as_bytes());
        assert_eq!(status, 403, "{op}");
        assert!(text(&body).contains("Only admins add external storage here"), "{}", text(&body));
    }
    assert_eq!(remotes_of(member), before);
    // An admin always may.
    let (status, _, body) = ask(port, "POST", "/api/admin", &admin, ftp("Admin's FTP").as_bytes());
    assert_eq!(status, 200, "{}", text(&body));
    let theirs = view_of(session).mounts.into_iter().find(|m| m.name == "Admin's FTP").unwrap().id;
    assert_eq!(remove(&admin, &theirs), 200);
    // Only an admin switches it.
    assert_eq!(switch(&riley, true), 403);
    assert!(!view_of(session).members_add_storage);
    // Encrypting what is put there: this server has no key, so an admin's storage with it is refused with the
    // reason and nothing is kept (never storage that looks encrypted and isn't).
    let encrypted = ftp("Encrypted FTP").replace(r#""writable":true"#, r#""encrypt":true,"writable":true"#);
    let (status, _, body) = ask(port, "POST", "/api/admin", &admin, encrypted.as_bytes());
    assert_eq!(status, 400, "{}", text(&body));
    assert!(text(&body).contains("FILEFLOP_ENCRYPTION_KEY_FILE"), "{}", text(&body));
    assert!(view_of(session).mounts.iter().all(|m| m.name != "Encrypted FTP" && !m.encrypt && !m.opens_encrypted));

    // On: riley adds an FTP server of their own, and the page is told.
    assert_eq!(switch(&admin, true), 200);
    assert!(view_of(member).members_add_storage);
    let (status, _, body) = ask(port, "POST", "/api/admin", &riley, ftp("Riley's FTP").as_bytes());
    assert_eq!(status, 200, "{}", text(&body));
    let (status, _, body) = ask(port, "POST", "/api/admin", &riley, ftp("Riley's second FTP").as_bytes());
    assert_eq!(status, 200, "{}", text(&body));
    let id_of = |name: &str| remotes_of(member).into_iter().find(|(n, _)| n == name).map(|(_, id)| id);
    let (first, second) = (id_of("Riley's FTP").unwrap(), id_of("Riley's second FTP").unwrap());
    {
        // A server that is there: still never reached through what a member added.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let there = ftp("Riley's near FTP").replace(r#""ftp_port":"1""#, &format!(r#""ftp_port":"{}""#, listener.local_addr().unwrap().port()));
        assert_eq!(ask(port, "POST", "/api/admin", &riley, there.as_bytes()).0, 200);
        let near = id_of("Riley's near FTP").unwrap();
        assert_eq!(get_as(member, &format!("/api/remote/list?mount={near}&path=/")).0, 502);
        assert!(listener.accept().is_err(), "nothing knocked");
        assert_eq!(remove(&riley, &near), 200);
    }

    // Off again: what riley added stays theirs, listed and asked as before, and removable; nothing new.
    assert_eq!(switch(&admin, false), 200);
    assert!(!view_of(member).members_add_storage);
    assert!(id_of("Riley's FTP").is_some() && id_of("Riley's second FTP").is_some());
    assert!(view_of(member).mounts.iter().any(|m| m.id == first), "listed on their External storage page");
    // Asked, but never connected to: 127.0.0.1 is inside this network, and riley isn't an admin.
    let (status, _, body) = get_as(member, &format!("/api/remote/list?mount={first}&path=/"));
    assert_eq!(status, 502);
    assert!(text(&body).contains(crate::remote::INSIDE_ONLY), "{}", text(&body));
    let (status, _, body) = ask(port, "POST", "/api/admin", &riley, ftp("Riley's third FTP").as_bytes());
    assert!(status == 403 && text(&body).contains("Only admins add external storage here"), "{status} {}", text(&body));
    assert_eq!(remove(&riley, &first), 200, "riley removes their own");
    assert!(id_of("Riley's FTP").is_none());
    assert_eq!(remove(&admin, &second), 200, "an admin removes anyone's");
    assert_eq!(remotes_of(member), before);
}

/// External storage changed with its form (plan 048), against the tests' own FTP stand-in: the id, who sees it
/// and the kept password stay; an empty password field keeps it, a typed one replaces it; the kind and the
/// encryption aren't changed here; "Try it" lists the top folder, changes nothing and never says a secret.
/// A member changes only their own, and it still connects only outside this network; never an admin's, and
/// never with an admin's kept password.
fn external_storage_is_changed_in_place(port: u16, root: &std::path::Path, session: &str, member: &str) {
    use crate::ftp::tests::StandIn;
    use fileflop_shared::api::{AdminOp, AdminView, MountKind, MountTried, MountTry, NewMount, State};
    let admin = [("Cookie", session), (CHANGE_HEADER, "admin-page"), ("Content-Type", "application/json")];
    let riley = [("Cookie", member), (CHANGE_HEADER, "riley-page"), ("Content-Type", "application/json")];
    let get_as = |cookie: &str, path: &str| ask(port, "GET", path, &[("Cookie", cookie)], b"");
    let text = |b: &[u8]| String::from_utf8_lossy(b).to_string();
    let view_of = |cookie: &str| serde_json::from_slice::<AdminView>(&get_as(cookie, "/api/admin").2).unwrap();
    let op = |who: &[(&str, &str)], op: &AdminOp| {
        let (status, _, body) = ask(port, "POST", "/api/admin", who, serde_json::to_string(op).unwrap().as_bytes());
        (status, text(&body))
    };
    let try_it = |who: &[(&str, &str)], id: &str, mount: &NewMount| {
        let (status, _, body) = ask(port, "POST", "/api/mount-try", who, serde_json::to_string(&MountTry { id: id.into(), mount: mount.clone() }).unwrap().as_bytes());
        (status, text(&body))
    };
    let tried = |answer: &(u16, String)| serde_json::from_str::<MountTried>(&answer.1).unwrap_or_else(|_| panic!("{answer:?}"));
    let ftp = StandIn::start();
    std::fs::write(ftp.dir().join("a.txt"), b"A").unwrap();
    std::fs::create_dir(ftp.dir().join("b")).unwrap();
    let typed = NewMount {
        name: "Old server".into(),
        kind: MountKind::Ftp,
        folder: String::new(),
        nfs_source: String::new(),
        ftp_host: "127.0.0.1".into(),
        ftp_port: ftp.port().to_string(),
        ftp_user: StandIn::USER.into(),
        ftp_password: StandIn::PASSWORD.into(),
        ftp_dir: String::new(),
        s3: Default::default(),
        smb: Default::default(),
        encrypt: false,
        writable: true,
        everyone: true,
        for_groups: false,
        groups: Vec::new(),
    };
    let (status, said) = op(&admin, &AdminOp::AddMount(typed.clone()));
    assert_eq!(status, 200, "{said}");
    // Given to a group, to see that who sees it stays.
    assert_eq!(op(&admin, &AdminOp::AddGroup { name: "Storage testers".into() }).0, 200);
    let gid = view_of(session).groups.into_iter().find(|g| g.name == "Storage testers").unwrap().id;
    let id = view_of(session).mounts.into_iter().find(|m| m.name == "Old server").unwrap().id;
    let groups = vec![fileflop_shared::api::SectionGroup { id: gid.clone(), writable: true }];
    assert_eq!(op(&admin, &AdminOp::SetMountAccess { id: id.clone(), everyone: false, groups: groups.clone() }).0, 200);
    let listed = |cookie: &str| get_as(cookie, &format!("/api/remote/list?mount={id}&path=/"));

    // The admin's page gets what is kept to fill the form with, never the password; a member gets no form.
    let (_, _, body) = get_as(session, "/api/admin");
    assert!(!text(&body).contains(StandIn::PASSWORD));
    let m = view_of(session).mounts.into_iter().find(|m| m.id == id).unwrap();
    let form = m.form.clone().expect("the admin may change it");
    assert!(m.has_secret && form.ftp_password.is_empty() && form.ftp_host == "127.0.0.1" && form.ftp_user == StandIn::USER);
    assert!(view_of(member).mounts.iter().all(|m| m.form.is_none()), "riley may change none of what riley sees");

    // Changed with the password field empty: the same id and groups, the new name, and the kept password
    // still signs in (the listing works).
    let changed = NewMount { name: "Old server (moved)".into(), ftp_dir: "/".into(), ..form.clone() };
    let (status, said) = op(&admin, &AdminOp::EditMount { id: id.clone(), mount: changed.clone() });
    assert_eq!(status, 200, "{said}");
    let m = view_of(session).mounts.into_iter().find(|m| m.id == id).expect("the same id");
    assert_eq!((m.name.as_str(), m.for_groups, m.everyone, m.groups.clone()), ("Old server (moved)", true, false, groups.clone()));
    let (status, _, body) = listed(session);
    assert_eq!(status, 200, "{}", text(&body));
    assert!(text(&body).contains("a.txt"));
    // The log says it, with the name only.
    let (_, _, body) = get_as(session, "/api/log");
    assert!(text(&body).contains("Changed external storage") && text(&body).contains("Old server (moved)") && !text(&body).contains(StandIn::PASSWORD));

    // "Try it": with the kept password, then with a wrong one typed; nothing is written there, nothing is
    // kept, and no answer holds a password.
    // (The storage as the page has it; the rest of the view holds things that change by themselves, as the disk's room.)
    let mounts_now = || serde_json::to_string(&view_of(session).mounts).unwrap();
    let before = mounts_now();
    let answer = try_it(&admin, &id, &changed);
    assert_eq!(tried(&answer), MountTried { works: true, things: 2, problem: String::new() });
    let wrong = NewMount { ftp_password: "a-wrong-typed-one".into(), ..changed.clone() };
    let answer = try_it(&admin, &id, &wrong);
    let t = tried(&answer);
    assert!(!t.works && !t.problem.is_empty() && !answer.1.contains("a-wrong-typed-one") && !answer.1.contains(StandIn::PASSWORD), "{answer:?}");
    let new = try_it(&admin, "", &typed);
    assert!(tried(&new).works && tried(&new).things == 2 && !new.1.contains(StandIn::PASSWORD));
    assert_eq!(mounts_now(), before, "nothing changed");
    let writes = ["STOR", "DELE", "MKD", "RMD", "RNFR", "RNTO", "APPE"];
    assert!(ftp.commands().iter().all(|c| !writes.contains(&c.as_str())), "{:?}", ftp.commands());
    assert!(ftp.dir().join("a.txt").is_file() && ftp.dir().join("b").is_dir());

    // A typed password replaces the kept one (and then the listing fails); typed right, it works again.
    assert_eq!(op(&admin, &AdminOp::EditMount { id: id.clone(), mount: wrong.clone() }).0, 200);
    assert_eq!(listed(session).0, 502);
    assert_eq!(op(&admin, &AdminOp::EditMount { id: id.clone(), mount: NewMount { ftp_password: StandIn::PASSWORD.into(), ..changed.clone() } }).0, 200);
    assert_eq!(listed(session).0, 200);

    // Not the kind, not the encryption.
    let (status, said) = op(&admin, &AdminOp::EditMount { id: id.clone(), mount: NewMount { kind: MountKind::Smb, ..changed.clone() } });
    assert!(status == 400 && said.contains("The kind can't be changed"), "{status} {said}");
    let (status, said) = op(&admin, &AdminOp::EditMount { id: id.clone(), mount: NewMount { encrypt: true, ..changed.clone() } });
    assert!(status == 400 && said.contains("Encryption isn't switched here"), "{status} {said}");
    // The same checks as adding, with the same sentences.
    let (status, said) = op(&admin, &AdminOp::EditMount { id: id.clone(), mount: NewMount { ftp_host: "ftp://files.example.com".into(), ..changed.clone() } });
    assert!(status == 400 && said.contains("without ftp:// in front"), "{status} {said}");
    assert_eq!(view_of(session).mounts.into_iter().find(|m| m.id == id).unwrap().name, "Old server (moved)", "a refused change changes nothing");

    // Riley: not the admin's, and never its kept password sent to an address riley chooses.
    let seen = ftp.commands().len();
    assert_eq!(op(&riley, &AdminOp::EditMount { id: id.clone(), mount: changed.clone() }).0, 403);
    assert_eq!(op(&admin, &AdminOp::SetMembersAddStorage { on: true }).0, 200);
    assert_eq!(op(&riley, &AdminOp::EditMount { id: id.clone(), mount: changed.clone() }).0, 403);
    assert_eq!(try_it(&riley, &id, &changed).0, 403);
    assert_eq!(ftp.commands().len(), seen, "nothing reached the stand-in");
    // Riley's own: changed by riley, and still only outside this network (127.0.0.1 is inside).
    let own = NewMount { name: "Riley's FTP".into(), ftp_port: "1".into(), ftp_password: "riley-made-up".into(), everyone: false, ..typed.clone() };
    assert_eq!(op(&riley, &AdminOp::AddMount(own.clone())).0, 200);
    let rid = view_of(member).mounts.into_iter().find(|m| m.name == "Riley's FTP").unwrap().id;
    let mine = view_of(member).mounts.into_iter().find(|m| m.id == rid).unwrap();
    assert!(mine.form.is_some() && mine.has_secret, "riley may change their own");
    let moved = NewMount { name: "Riley's FTP, moved".into(), ftp_port: ftp.port().to_string(), ftp_password: String::new(), writable: false, ..own.clone() };
    let (status, said) = op(&riley, &AdminOp::EditMount { id: rid.clone(), mount: moved.clone() });
    assert_eq!(status, 200, "{said}");
    let mine = view_of(member).mounts.into_iter().find(|m| m.id == rid).unwrap();
    assert!(mine.name == "Riley's FTP, moved" && !mine.writable && !mine.everyone && mine.owner.is_empty() == false);
    let answer = try_it(&riley, &rid, &moved);
    assert_eq!(tried(&answer).problem, crate::remote::INSIDE_ONLY, "{answer:?}");
    assert!(!answer.1.contains("riley-made-up"));
    assert_eq!(try_it(&riley, "", &NewMount { everyone: false, ..typed.clone() }).0, 200);
    assert_eq!(get_as(member, &format!("/api/remote/list?mount={rid}&path=/")).0, 502);
    assert_eq!(ftp.commands().len(), seen, "riley's storage never reached the stand-in");
    // Riley may not try a folder of the server; the admin may not change riley's own (riley's login).
    assert_eq!(try_it(&riley, "", &NewMount { kind: MountKind::Folder, folder: "/tmp".into(), ..typed.clone() }).0, 403);
    assert!(view_of(session).mounts.into_iter().find(|m| m.id == rid).unwrap().form.is_none());
    assert_eq!(op(&admin, &AdminOp::EditMount { id: rid.clone(), mount: moved.clone() }).0, 403);
    // Members may no longer add storage: no more changes, no more trying.
    assert_eq!(op(&admin, &AdminOp::SetMembersAddStorage { on: false }).0, 200);
    assert_eq!(op(&riley, &AdminOp::EditMount { id: rid.clone(), mount: moved.clone() }).0, 403);
    assert_eq!(try_it(&riley, "", &typed).0, 403);
    assert!(view_of(member).mounts.into_iter().find(|m| m.id == rid).unwrap().form.is_none());

    // A folder of the server: renamed in the same folder (it doesn't clash with itself), its editing switched
    // off (storage for everyone says so in its form), and not moved onto a folder another storage has.
    let (plans, other_folder) = (root.join("edit-plans"), root.join("edit-other"));
    for f in [&plans, &other_folder] {
        std::fs::create_dir_all(f).unwrap();
    }
    std::fs::write(plans.join("plan.txt"), b"PLAN").unwrap();
    let folder = |name: &str, f: &std::path::Path| NewMount { name: name.into(), kind: MountKind::Folder, folder: f.display().to_string(), ftp_host: String::new(), ftp_port: String::new(), ftp_user: String::new(), ftp_password: String::new(), ..typed.clone() };
    assert_eq!(op(&admin, &AdminOp::AddMount(folder("Plans", &plans))).0, 200);
    assert_eq!(op(&admin, &AdminOp::AddMount(folder("Other", &other_folder))).0, 200);
    let pid = view_of(session).mounts.into_iter().find(|m| m.name == "Plans").unwrap().id;
    let oid = view_of(session).mounts.into_iter().find(|m| m.name == "Other").unwrap().id;
    let renamed = NewMount { writable: false, ..folder("Plans of 2026", &plans) };
    let (status, said) = op(&admin, &AdminOp::EditMount { id: pid.clone(), mount: renamed.clone() });
    assert_eq!(status, 200, "{said}");
    let m = view_of(session).mounts.into_iter().find(|m| m.id == pid).unwrap();
    assert!(m.name == "Plans of 2026" && !m.writable && m.everyone);
    assert_eq!(tried(&try_it(&admin, &pid, &renamed)), MountTried { works: true, things: 1, problem: String::new() });
    let (status, said) = op(&admin, &AdminOp::EditMount { id: pid.clone(), mount: folder("Plans of 2026", &other_folder) });
    assert!(status == 400 && said.contains("already shared or mounted"), "{status} {said}");
    // Without the header of the page, "Try it" is refused like every change.
    let bare = [("Cookie", session), ("Content-Type", "application/json")];
    assert_ne!(try_it(&bare, &pid, &renamed).0, 200);

    for gone in [&id, &rid, &pid, &oid] {
        assert_eq!(op(&admin, &AdminOp::RemovePlace { id: gone.clone(), section: false }).0, 200);
    }
    assert_eq!(op(&admin, &AdminOp::RemoveGroup { id: gid }).0, 200);
    assert!(serde_json::from_slice::<State>(&get_as(member, "/api/state").2).unwrap().remotes.iter().all(|r| r.id != rid && r.id != id));
}

/// Mail settings from the environment (`the_server_lets_in_only_who_signed_in`): the admin's page is told
/// which are set and never the password; a change to them is refused with the variable's name, a change to
/// another field still made; the password is in no file of the data folder.
fn settings_from_the_environment_hold(port: u16, root: &std::path::Path, session: &str) {
    let admin = [("Cookie", session), (CHANGE_HEADER, "1"), ("Content-Type", "application/json")];
    let (status, _, body) = ask(port, "GET", "/api/admin", &[("Cookie", session)], b"");
    assert_eq!(status, 200);
    let text = String::from_utf8_lossy(&body).to_string();
    assert!(!text.contains(ENV_MAIL_SECRET));
    let view: fileflop_shared::api::AdminView = serde_json::from_slice(&body).unwrap();
    assert!(view.mail.has_password && view.mail.settings.host == "mail.example.com" && !view.mail.settings.enabled);
    assert!(view.env.locked("FILEFLOP_MAIL_HOST") && view.env.locked("FILEFLOP_MAIL_PORT") && !view.env.locked("FILEFLOP_MAIL_FROM_NAME"), "{:?}", view.env);
    let mut s = view.mail.settings.clone();
    s.host = "other.example.com".into();
    let (status, _, body) = ask(port, "POST", "/api/admin", &admin, serde_json::to_string(&fileflop_shared::api::AdminOp::SaveMail(s)).unwrap().as_bytes());
    assert_eq!(status, 400);
    assert!(String::from_utf8_lossy(&body).contains("set by the environment (FILEFLOP_MAIL_HOST)"));
    let typed = fileflop_shared::api::MailSettings { password: Some("typed-password-123".into()), ..view.mail.settings.clone() };
    assert_eq!(ask(port, "POST", "/api/admin", &admin, serde_json::to_string(&fileflop_shared::api::AdminOp::SaveMail(typed)).unwrap().as_bytes()).0, 400);
    let named = fileflop_shared::api::MailSettings { from_name: "Team files".into(), ..view.mail.settings.clone() };
    let (status, _, body) = ask(port, "POST", "/api/admin", &admin, serde_json::to_string(&fileflop_shared::api::AdminOp::SaveMail(named)).unwrap().as_bytes());
    assert_eq!(status, 200, "{}", String::from_utf8_lossy(&body));
    let after: fileflop_shared::api::AdminView = serde_json::from_slice(&body).unwrap();
    assert!(after.mail.settings.from_name == "Team files" && after.mail.has_password && after.mail.settings.host == "mail.example.com");
    // In no file Fileflop wrote: not the accounts, not the log.
    fn walk(dir: &std::path::Path, found: &mut Vec<std::path::PathBuf>) {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            if e.path().is_dir() {
                walk(&e.path(), found);
            } else if std::fs::read(e.path()).map(|b| String::from_utf8_lossy(&b).contains(ENV_MAIL_SECRET)).unwrap_or(false) {
                found.push(e.path());
            }
        }
    }
    let mut found = Vec::new();
    walk(&root.join("data"), &mut found);
    assert!(found.is_empty(), "the password is written in {found:?}");
    let accounts = std::fs::read_to_string(root.join("data/config/accounts.json")).unwrap();
    assert!(accounts.contains("Team files") && !accounts.contains("mail.example.com"), "the panel's change is kept, the environment's isn't written");
}

/// The activity log of the whole server (from `the_server_lets_in_only_who_signed_in`, which has signed in
/// as the admin with a good and a wrong password and added riley): an upload, a download, a rename, a
/// sharing link made and used, a removal and an admin change are written; the passwords, the session tokens
/// and the link's token are not, nor what is in the file. A member can't read it; anyone their own sign-ins.
fn the_log_holds_what_happened_and_no_secret(port: u16, root: &std::path::Path, home: &str, session: &str, member: &str) {
    let admin = [("Cookie", session), (CHANGE_HEADER, "1"), ("Content-Type", "application/json")];
    let op = |op: &str| ask(port, "POST", "/api/op", &admin, format!(r#"{{"root":"{home}","op":{op}}}"#).as_bytes()).0;
    let content = b"WHAT-IS-IN-THE-REPORT";
    assert_eq!(ask(port, "POST", &format!("/api/upload?root={home}&dir=/&name=report.txt"), &admin, content).0, 200);
    assert_eq!(ask(port, "GET", &format!("/api/file?root={home}&path=/report.txt"), &[("Cookie", session)], b"").2, content);
    assert_eq!(op(r#"{"Rename":{"path":"/report.txt","name":"summary.txt"}}"#), 200);
    assert_eq!(op(r#"{"Link":{"path":"/summary.txt","days":null}}"#), 200);
    let (_, _, body) = ask(port, "GET", &format!("/api/meta?root={home}"), &[("Cookie", session)], b"");
    let link = serde_json::from_slice::<Meta>(&body).unwrap().links.into_iter().find(|l| l.path == "summary.txt").expect("the link").token;
    assert_eq!(get(port, &format!("/s/{link}/download")), (200, content.to_vec()));
    assert_eq!(op(&format!(r#"{{"StopLink":{{"token":"{link}"}}}}"#)), 200);
    assert_eq!(op(r#"{"Trash":{"paths":["/summary.txt"]}}"#), 200);
    // Deleting for good at once: a change like any other, so refused without the header; written down.
    assert_eq!(ask(port, "POST", &format!("/api/upload?root={home}&dir=/&name=gone.txt"), &admin, b"GONE").0, 200);
    let delete = format!(r#"{{"root":"{home}","op":{{"Delete":{{"paths":["/gone.txt"]}}}}}}"#);
    assert_eq!(ask(port, "POST", "/api/op", &[("Cookie", session), ("Content-Type", "application/json")], delete.as_bytes()).0, 403, "a change needs the header");
    assert_eq!(ask(port, "GET", &format!("/api/file?root={home}&path=/gone.txt"), &[("Cookie", session)], b"").0, 200, "still there");
    assert_eq!(ask(port, "POST", "/api/op", &admin, delete.as_bytes()).0, 200);
    assert_eq!(ask(port, "GET", &format!("/api/file?root={home}&path=/gone.txt"), &[("Cookie", session)], b"").0, 404, "gone");
    // An upload cut off on its way (cancelled in the page) keeps nothing, not even what had arrived.
    let mut cut = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    cut.set_read_timeout(Some(std::time::Duration::from_secs(10))).unwrap();
    cut.write_all(format!("POST /api/upload?root={home}&dir=/&name=cut.bin HTTP/1.1\r\nHost: localhost\r\nCookie: {session}\r\n{CHANGE_HEADER}: 1\r\nContent-Length: 100000\r\n\r\n").as_bytes()).unwrap();
    cut.write_all(&[7u8; 30000]).unwrap();
    cut.shutdown(std::net::Shutdown::Write).unwrap();
    let mut answer = String::new();
    let _ = cut.read_to_string(&mut answer);
    assert!(answer.starts_with("HTTP/1.1 400"), "{answer}");
    assert_eq!(ask(port, "GET", &format!("/api/file?root={home}&path=/cut.bin"), &[("Cookie", session)], b"").0, 404, "nothing half is kept");
    let jo = br#"{"AddPerson":{"name":"jo","display":"Jo","password":"a third long password","admin":false}}"#;
    assert_eq!(ask(port, "POST", "/api/admin", &admin, jo).0, 200);
    let (status, _, _) = ask(port, "POST", "/api/sign-in", &[("Content-Type", "application/json"), (CHANGE_HEADER, "1")], br#"{"name":"a long test password","password":"x"}"#);
    assert_eq!(status, 401, "a password typed as the name");

    // On disk: every event, and none of the secrets.
    let mut text = String::new();
    for f in std::fs::read_dir(root.join("data/log")).unwrap().flatten() {
        text.push_str(&std::fs::read_to_string(f.path()).unwrap());
    }
    for kind in ["SignIn", "SignInFailed", "Upload", "Download", "Rename", "LinkMade", "LinkUsed", "LinkEnded", "Trash", "People", "Made"] {
        assert!(text.contains(&format!(r#""kind":"{kind}""#)), "{kind} is in the log: {text}");
    }
    assert!(text.contains(r#""to":"summary.txt""#) && text.contains(r#""paths":["/report.txt"]"#) && text.contains(r#""to":"jo""#));
    assert!(text.lines().any(|l| l.contains(r#""kind":"Purge""#) && l.contains("without the trash") && l.contains("/gone.txt")), "deleting for good at once is written down as such");
    assert!(text.contains(r#""from":"127.0.0.1""#), "where a sign-in came from");
    for secret in ["a long test password", "wrong password", "a long member password", "a third long password", session.trim_start_matches("ff_session="), member.trim_start_matches("ff_session="), &link, "WHAT-IS-IN-THE-REPORT"] {
        assert!(!secret.is_empty() && !text.contains(secret), "{secret:?} is not in the log");
    }

    // Reading it: the admin, paged; a member is refused; each person their own sign-ins.
    let (status, _, body) = ask(port, "GET", "/api/log?kind=links", &[("Cookie", session)], b"");
    assert_eq!(status, 200);
    let page: fileflop_shared::api::LogPage = serde_json::from_slice(&body).unwrap();
    // (The use is written after the file was sent, so it may come just after the link was ended.)
    let kinds: Vec<_> = page.events.iter().map(|e| e.kind).collect();
    assert_eq!(kinds.len(), 3);
    assert_eq!(kinds[2], fileflop_shared::api::LogKind::LinkMade, "newest first");
    assert!(kinds.contains(&fileflop_shared::api::LogKind::LinkUsed) && kinds.contains(&fileflop_shared::api::LogKind::LinkEnded));
    assert_eq!(ask(port, "GET", "/api/log", &[("Cookie", member)], b"").0, 403, "a member can't read the log");
    // Finding words in it: admins only; the words are text, so "&kind=…" inside them is no filter.
    let found = |q: &str| -> fileflop_shared::api::LogPage { serde_json::from_slice(&ask(port, "GET", &format!("/api/log?q={q}"), &[("Cookie", session)], b"").2).unwrap() };
    assert!(found("report.txt").events.iter().any(|e| e.paths.iter().any(|p| p.contains("report.txt"))));
    assert!(found("report.txt").events.iter().all(|e| format!("{} {}", e.sentence(), e.object()).to_lowercase().contains("report.txt")));
    assert!(found("nothing%20like%20this%20happened").events.is_empty());
    assert!(found("links%26kind%3Dlinks").events.is_empty(), "the words are searched, not read as a filter");
    assert_eq!(ask(port, "GET", "/api/log?q=report", &[("Cookie", member)], b"").0, 403, "a member can't search it");
    assert_eq!(ask(port, "GET", "/api/log?q=report", &[], b"").0, 401);
    let mut after = String::new();
    for f in std::fs::read_dir(root.join("data/log")).unwrap().flatten() {
        after.push_str(&std::fs::read_to_string(f.path()).unwrap());
    }
    assert!(!after.contains("nothing like this happened") && !after.contains("links&kind"), "a search writes nothing to the log");
    assert_eq!(ask(port, "GET", "/api/log", &[], b"").0, 401);
    let (status, _, body) = ask(port, "GET", "/api/log/mine", &[("Cookie", session)], b"");
    assert_eq!(status, 200);
    let mine: fileflop_shared::api::LogPage = serde_json::from_slice(&body).unwrap();
    assert!(mine.events.iter().any(|e| e.kind == fileflop_shared::api::LogKind::SignIn) && mine.events.iter().any(|e| e.kind == fileflop_shared::api::LogKind::SignInFailed));
    assert!(mine.events.iter().all(|e| e.who == "admin"), "only their own");
    let (_, _, body) = ask(port, "GET", "/api/log/mine", &[("Cookie", member)], b"");
    let theirs: fileflop_shared::api::LogPage = serde_json::from_slice(&body).unwrap();
    assert!(!theirs.events.is_empty() && theirs.events.iter().all(|e| e.who == "riley"));
}

/// Exercise role changes and revocation without signing the member out.
fn audit_grants(port: u16, session: &str, member: &str) {
    use fileflop_shared::api::{AdminOp, AdminView, State};
    let post = |cookie: &str, op: AdminOp| ask(port, "POST", "/api/admin", &[("Cookie", cookie), (CHANGE_HEADER, "1"), ("Content-Type", "application/json")], &serde_json::to_vec(&op).unwrap()).0;
    let view = |cookie: &str| serde_json::from_slice::<AdminView>(&ask(port, "GET", "/api/admin", &[("Cookie", cookie)], b"").2).unwrap();
    let state = || serde_json::from_slice::<State>(&ask(port, "GET", "/api/state", &[("Cookie", member)], b"").2).unwrap();
    let log = || ask(port, "GET", "/api/log", &[("Cookie", member)], b"").0;
    let id = view(session).users.into_iter().find(|u| u.name == "riley").unwrap().id;
    let direct = |allow| AdminOp::SetAuditLog { id: id.clone(), group: false, allow };
    assert_eq!(log(), 403);
    assert_eq!(post(member, direct(true)), 403);
    assert_eq!(post(session, direct(true)), 200);
    assert_eq!(log(), 200);
    assert!(state().me.unwrap().audit_log && view(member).users.is_empty());
    assert_eq!(post(session, direct(false)), 200);
    assert_eq!(log(), 403);

    let role = |admin, maintainer| AdminOp::SetRole { id: id.clone(), admin, maintainer };
    assert_eq!(post(session, role(false, true)), 200);
    assert!(state().me.unwrap().maintainer && !view(member).users.is_empty());
    assert_ne!(post(member, role(true, false)), 200);
    assert_eq!(post(member, direct(true)), 403);
    assert_eq!(log(), 403);
    assert_eq!(post(member, AdminOp::AddGroup { name: "Auditors".into() }), 200);
    let g = view(session).groups.into_iter().find(|g| g.name == "Auditors").unwrap().id;
    let members = |members| AdminOp::SetMembers { id: g.clone(), members };
    let grant = |allow| AdminOp::SetAuditLog { id: g.clone(), group: true, allow };
    assert_eq!(post(member, grant(true)), 403);
    assert_eq!(post(session, grant(true)), 200);
    assert_eq!(post(member, members(vec![id.clone()])), 403);
    assert_eq!(post(member, AdminOp::SetGroupDirectory { id: g.clone(), directory: true }), 403);
    assert_eq!(post(member, AdminOp::RenameGroup { id: g.clone(), name: "Staff".into() }), 403);
    assert_eq!(post(member, AdminOp::RemoveGroup { id: g.clone() }), 403);
    assert_eq!(log(), 403);
    assert_eq!(post(session, members(vec![id.clone()])), 200);
    assert_eq!(log(), 200);
    assert_eq!(post(session, members(vec![])), 200);
    assert_eq!(log(), 403);
    assert_eq!(post(session, AdminOp::RemoveGroup { id: g }), 200);
    assert_eq!(post(session, role(false, false)), 200);
    assert!(view(member).users.is_empty());
}

/// Downloads (from `the_server_lets_in_only_who_signed_in`): a folder is streamed as a zip; encrypted
/// downloads go through a ticket that works once, for a minute, in its own session, with the right to
/// download; the person's settings decide when it is encrypted; the default password is never in an
/// answer or the log.
fn downloads_stream_and_encrypt(port: u16, root: &std::path::Path, home: &str, session: &str, member: &str) {
    use fileflop_shared::api::{DownloadReady, State};
    use fileflop_shared::meta::{EncryptDownloads, Prefs};
    const DEFAULT: &str = "my-default-zip-pass 42";
    let text = |b: &[u8]| String::from_utf8_lossy(b).to_string();
    let admin = [("Cookie", session), (CHANGE_HEADER, "1"), ("Content-Type", "application/json")];
    let me = [("Cookie", session)];
    let riley = [("Cookie", member), (CHANGE_HEADER, "1"), ("Content-Type", "application/json")];
    let answers: std::cell::RefCell<Vec<Vec<u8>>> = Default::default();
    let said = |a: (u16, String, Vec<u8>)| {
        answers.borrow_mut().push(a.1.as_bytes().to_vec());
        answers.borrow_mut().push(a.2.clone());
        a
    };
    let state: State = serde_json::from_slice(&ask(port, "GET", "/api/state", &me, b"").2).unwrap();
    let my_id = state.me.unwrap().id;
    let disk = root.join("data/homes").join(&my_id);
    std::fs::create_dir_all(disk.join("Enc/Sub/Deeper")).unwrap();
    std::fs::write(disk.join("Enc/one.txt"), b"ONE").unwrap();
    std::fs::write(disk.join("Enc/Sub/two.txt"), b"TWO, a bit longer than twenty bytes").unwrap();
    std::fs::write(disk.join("Enc/Sub/Deeper/three.bin"), vec![3u8; 200_000]).unwrap();
    std::fs::write(disk.join("single.txt"), b"SINGLE FILE").unwrap();

    // A folder, plain, streamed: sent in pieces, whole, with the right files.
    let (status, head, body) = said(ask(port, "GET", &format!("/api/file?root={home}&path=/Enc&mode=download"), &me, b""));
    assert_eq!(status, 200, "{head}");
    assert!(head.to_ascii_lowercase().contains("transfer-encoding: chunked") && head.contains("Enc.zip") && head.contains("X-Frame-Options"));
    let names: Vec<String> = zip_contents(&body).into_iter().map(|(n, _)| n).collect();
    assert_eq!(names, ["Enc/", "Enc/Sub/", "Enc/Sub/Deeper/", "Enc/Sub/Deeper/three.bin", "Enc/Sub/two.txt", "Enc/one.txt"]);

    // The browser opts into a bounded ZIP snapshot. A second request reads the
    // same bytes, even though building the archive again could change them.
    let resume = format!("/api/file?root={home}&path=/Enc&mode=download&resume=1");
    let (status, head, zip) = ask(port, "GET", &resume, &me, b"");
    assert_eq!(status, 200);
    assert!(head.contains("Accept-Ranges: bytes") && head.contains("Content-Length:"), "{head}");
    assert_eq!(zip_contents(&zip).len(), 6);
    let (status, _, tail) = ask(port, "GET", &resume, &[("Cookie", session), ("Range", "bytes=17-")], b"");
    assert_eq!(status, 206);
    assert_eq!(tail, &zip[17..]);

    // The default password: checked, kept in a file of its own that only Fileflop reads, never sent back.
    let set = |pw: Option<&str>| ask(port, "POST", "/api/prefs/zip-password", &admin, serde_json::to_string(&fileflop_shared::api::ZipPasswordSet { password: pw.map(String::from) }).unwrap().as_bytes());
    let (status, _, body) = said(set(Some("short")));
    assert_eq!(status, 400);
    assert!(!text(&body).contains("short"));
    let (status, _, body) = said(set(Some(DEFAULT)));
    assert_eq!(status, 200, "{}", text(&body));
    assert!(serde_json::from_slice::<Prefs>(&body).unwrap().zip_password_set);
    let secret = root.join("data/config/prefs").join(format!("{my_id}.secret.json"));
    assert!(std::fs::read_to_string(&secret).unwrap().contains(DEFAULT));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&secret).unwrap().permissions().mode() & 0o777, 0o600);
    }
    let (_, _, body) = said(ask(port, "GET", "/api/state", &me, b""));
    let s: State = serde_json::from_slice(&body).unwrap();
    assert!(s.prefs.zip_password_set);
    // Saving the other choices (the page sends them whole) keeps it.
    let (status, _, _) = said(ask(port, "POST", "/api/prefs", &admin, serde_json::to_string(&Prefs { zip_password_set: false, ..s.prefs.clone() }).unwrap().as_bytes()));
    assert_eq!(status, 200);
    assert!(!std::fs::read_to_string(root.join("data/config/prefs").join(format!("{my_id}.json"))).unwrap().contains(DEFAULT));

    let ready = |h: &[(&str, &str)], body: String| -> (u16, Option<DownloadReady>, Vec<u8>) {
        let (status, _, b) = ask(port, "POST", "/api/download", h, body.as_bytes());
        (status, serde_json::from_slice(&b).ok(), b)
    };
    let asking = |paths: &[&str], encrypt: Option<bool>, password: &str| {
        format!(r#"{{"root":"{home}","paths":{},"encrypt":{},"password":{password}}}"#, serde_json::to_string(paths).unwrap(), serde_json::to_string(&encrypt).unwrap())
    };
    let opens_with = |body: &[u8], pw: &str| -> Vec<(String, Vec<u8>)> {
        let mut za = zip::ZipArchive::new(std::io::Cursor::new(body.to_vec())).unwrap();
        let mut out = Vec::new();
        for i in 0..za.len() {
            if za.by_index_raw(i).unwrap().is_dir() {
                continue;
            }
            assert!(za.by_index(i).is_err(), "nothing opens without the password");
            assert!(za.by_index_decrypt(i, b"not the password").is_err());
            let mut f = za.by_index_decrypt(i, pw.as_bytes()).unwrap();
            let mut bytes = Vec::new();
            f.read_to_end(&mut bytes).unwrap();
            out.push((f.name().unwrap().to_string(), bytes));
        }
        out
    };
    let fetch = |cookie: &str, t: &str| ask(port, "GET", &format!("/api/ticket/{t}"), &[("Cookie", cookie)], b"");

    // Encrypted with the default password: the answer holds only the ticket, never a password.
    let (status, r, body) = ready(&admin, asking(&["/Enc"], Some(true), r#""Mine""#));
    answers.borrow_mut().push(body);
    assert_eq!(status, 200);
    let r = r.unwrap();
    assert!(r.encrypted && r.password.is_none() && r.name == "Enc.zip");
    let (status, head, body) = said(fetch(session, &r.ticket));
    assert_eq!(status, 200, "{head}");
    let files = opens_with(&body, DEFAULT);
    assert_eq!(files.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(), ["Enc/Sub/Deeper/three.bin", "Enc/Sub/two.txt", "Enc/one.txt"]);
    assert_eq!(files[2].1, b"ONE");
    assert_eq!(said(fetch(session, &r.ticket)).0, 404, "a ticket works once");

    let (_, prepared, _) = ready(&admin, asking(&["/Enc"], Some(true), r#""Mine""#));
    let resume = format!("/api/ticket/{}?resume=2", prepared.unwrap().ticket);
    let (status, _, archive) = ask(port, "GET", &resume, &me, b"");
    assert_eq!(status, 200);
    assert_eq!(opens_with(&archive, DEFAULT).len(), 3);
    assert_eq!(ask(port, "GET", &resume, &me, b"").0, 404);
    assert_eq!(ask(port, "GET", &resume, &[("Cookie", member), ("Range", "bytes=3-")], b"").0, 410);
    let (status, _, tail) = ask(port, "GET", &resume, &[("Cookie", session), ("Range", "bytes=3-")], b"");
    assert_eq!(status, 206);
    assert_eq!(tail, &archive[3..]);

    // A typed one; and several things in one zip.
    let (_, r, _) = ready(&admin, asking(&["/Enc/one.txt", "/single.txt"], Some(true), r#"{"Typed":"typed for this one"}"#));
    let body = said(fetch(session, &r.unwrap().ticket)).2;
    assert_eq!(opens_with(&body, "typed for this one").len(), 2);
    assert_eq!(ready(&admin, asking(&["/Enc"], Some(true), r#"{"Typed":"short"}"#)).0, 400);

    // One the server makes: said once, long, from the unambiguous letters.
    let (_, r, body) = ready(&admin, asking(&["/single.txt"], Some(true), r#""Generate""#));
    answers.borrow_mut().push(body);
    let r = r.unwrap();
    let made = r.password.clone().unwrap();
    assert!(made.len() >= 20 && made.bytes().all(|b| crate::download::MADE_ALPHABET.contains(&b)), "{made}");
    assert_eq!(r.name, "single.txt.zip");
    let body = said(fetch(session, &r.ticket)).2;
    assert_eq!(opens_with(&body, &made), [("single.txt".to_string(), b"SINGLE FILE".to_vec())]);

    // Another person's session, no session, too late: not there.
    let (_, r, _) = ready(&admin, asking(&["/Enc"], Some(true), r#""Mine""#));
    let t = r.unwrap().ticket;
    assert_eq!(said(fetch(member, &t)).0, 404, "riley can't use the admin's ticket");
    assert_eq!(said(fetch(session, &t)).0, 404, "and it is gone once tried");
    assert_eq!(get(port, &format!("/api/ticket/{t}")).0, 401);
    // The same person signed in a second time is another session: not there either.
    let (_, head, _) = ask(port, "POST", "/api/sign-in", &[("Content-Type", "application/json"), (CHANGE_HEADER, "1")], br#"{"name":"admin","password":"a long test password"}"#);
    let line = head.lines().find(|l| l.to_ascii_lowercase().starts_with("set-cookie:") && l.contains("ff_session=")).unwrap();
    let second = line.split_once(':').unwrap().1.trim().split(';').next().unwrap().to_string();
    let (_, r, _) = ready(&admin, asking(&["/Enc"], Some(true), r#""Mine""#));
    assert_eq!(said(fetch(&second, &r.unwrap().ticket)).0, 404, "a ticket is for the session that asked");
    let (_, r, _) = ready(&admin, asking(&["/Enc"], Some(true), r#""Mine""#));
    crate::download::age_tickets(std::time::Duration::from_secs(61));
    assert_eq!(said(fetch(session, &r.unwrap().ticket)).0, 404, "a ticket ends after a minute");
    // Nothing outside, and nothing of another person's.
    assert_eq!(ready(&admin, asking(&["/../../outside.txt"], Some(true), r#""Mine""#)).0, 404);
    assert_eq!(ready(&riley, asking(&["/Enc"], Some(true), r#"{"Typed":"riley's password"}"#)).0, 404, "not riley's folder");
    assert_eq!(ask(port, "POST", "/api/download", &[("Cookie", session), ("Content-Type", "application/json")], asking(&["/Enc"], Some(true), r#""Mine""#).as_bytes()).0, 403, "a change without the header");

    // Without the right to download: no ticket, and one made before stops working.
    let all: fileflop_shared::api::AdminView = serde_json::from_slice(&ask(port, "GET", "/api/admin", &me, b"").2).unwrap();
    let riley_id = all.users.iter().find(|u| u.name == "riley").unwrap().id.clone();
    let riley_home = format!("home-{riley_id}");
    std::fs::write(root.join("data/homes").join(&riley_id).join("riley.txt"), b"RILEY").unwrap();
    let riley_asks = format!(r#"{{"root":"{riley_home}","paths":["/riley.txt"],"encrypt":true,"password":"Generate"}}"#);
    let (status, r, _) = ready(&riley, riley_asks.clone());
    assert_eq!(status, 200);
    let rights = |r: &str| ask(port, "POST", "/api/admin", &admin, format!(r#"{{"SetRights":{{"id":"{riley_id}","group":false,"rights":{r}}}}}"#).as_bytes()).0;
    assert_eq!(rights(r#"{"download":false}"#), 200);
    assert_eq!(fetch(member, &r.unwrap().ticket).0, 403);
    assert_eq!(ready(&riley, riley_asks.clone()).0, 403);
    assert_eq!(rights("{}"), 200);
    assert_eq!(ready(&riley, riley_asks).0, 200);

    // The person's settings decide when nothing is said.
    let mode = |m: EncryptDownloads| {
        let p = Prefs { encrypt: m, ..serde_json::from_slice::<State>(&ask(port, "GET", "/api/state", &me, b"").2).unwrap().prefs };
        assert_eq!(ask(port, "POST", "/api/prefs", &admin, serde_json::to_string(&p).unwrap().as_bytes()).0, 200);
    };
    let as_set = |path: &str| ready(&admin, asking(&[path], None, r#""Mine""#)).1.unwrap();
    mode(EncryptDownloads::All);
    let r = as_set("/single.txt");
    assert!(r.encrypted && r.name == "single.txt.zip", "every download, a single file too");
    assert_eq!(opens_with(&said(fetch(session, &r.ticket)).2, DEFAULT), [("single.txt".to_string(), b"SINGLE FILE".to_vec())]);
    mode(EncryptDownloads::Zips);
    let r = as_set("/single.txt");
    assert!(!r.encrypted && r.name == "single.txt");
    assert_eq!(said(fetch(session, &r.ticket)).2, b"SINGLE FILE", "a single file as it is");
    assert!(as_set("/Enc").encrypted, "a folder is encrypted");
    // "Ask me every time" is the page's own: it asks, then says which. Asked nothing, nothing is encrypted.
    for m in [EncryptDownloads::Ask, EncryptDownloads::Never] {
        mode(m);
        let r = as_set("/Enc");
        assert!(!r.encrypted && r.name == "Enc.zip");
        assert_eq!(zip_contents(&said(fetch(session, &r.ticket)).2).len(), 6);
    }

    // A file that can't be read part way: the download fails, rather than end as a short zip.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let locked = disk.join("Enc/Sub/Deeper/three.bin");
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
        if std::fs::File::open(&locked).is_err() {
            let (status, _, _) = ask(port, "GET", &format!("/api/file?root={home}&path=/Enc&mode=download"), &me, b"");
            assert_eq!(status, 599, "the answer is broken off");
        }
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o644)).unwrap();
    }

    // Removed: gone from the disk, and "my default" is refused.
    let (status, _, body) = said(set(None));
    assert_eq!(status, 200);
    assert!(!serde_json::from_slice::<Prefs>(&body).unwrap().zip_password_set && !secret.exists());
    assert_eq!(ready(&admin, asking(&["/Enc"], Some(true), r#""Mine""#)).0, 400);

    // The default password was in no answer, and is in no line of the log.
    for a in answers.borrow().iter() {
        assert!(!a.windows(DEFAULT.len()).any(|w| w == DEFAULT.as_bytes()), "an answer holds the password");
    }
    for f in std::fs::read_dir(root.join("data/log")).unwrap().flatten() {
        assert!(!std::fs::read_to_string(f.path()).unwrap_or_default().contains(DEFAULT), "{:?}", f.path());
    }
    let log = std::fs::read_dir(root.join("data/log")).unwrap().flatten().map(|f| std::fs::read_to_string(f.path()).unwrap_or_default()).collect::<String>();
    assert!(log.contains("Enc/Sub") || log.contains("/Enc"), "the downloads are in the log");
}

/// The first lines of a text file (`/api/head`, for its small picture): bounded for a big file, only for
/// text, refused for another person's folder, a path going up, or a link pointing outside.
fn first_lines_stay_inside_and_short(port: u16, root: &std::path::Path, home: &str, session: &str, member: &str) {
    let admin = [("Cookie", session), (CHANGE_HEADER, "1"), ("Content-Type", "application/json")];
    let me = [("Cookie", session)];
    let big: String = (0..20_000).map(|i| format!("line {i} {}\n", "y".repeat(200))).collect();
    assert!(big.len() > 1_000_000);
    assert_eq!(ask(port, "POST", &format!("/api/upload?root={home}&dir=/&name=big.log"), &admin, big.as_bytes()).0, 200);
    let (status, _, body) = ask(port, "GET", &format!("/api/head?root={home}&path=/big.log"), &me, b"");
    assert_eq!(status, 200);
    let head: fileflop_shared::api::Head = serde_json::from_slice(&body).unwrap();
    assert_eq!(head.lines.len(), model::HEAD_LINES);
    assert!(head.lines[0].starts_with("line 0 yyy") && head.lines.iter().all(|l| l.chars().count() <= model::HEAD_LINE_CHARS));
    assert!(body.len() < 8 * 1024, "a small answer for a big file: {} bytes", body.len());
    assert_eq!(ask(port, "GET", &format!("/api/head?root={home}&path=/big.log"), &[("Cookie", member)], b"").0, 404, "not riley's folder");
    assert_eq!(get(port, &format!("/api/head?root={home}&path=/big.log")).0, 401);
    assert_ne!(ask(port, "GET", &format!("/api/head?root={home}&path=/../../outside.txt"), &me, b"").0, 200, "nothing above the home");
    assert_eq!(ask(port, "POST", &format!("/api/upload?root={home}&dir=/&name=photo.jpg"), &admin, b"not text").0, 200);
    assert_eq!(ask(port, "GET", &format!("/api/head?root={home}&path=/photo.jpg"), &me, b"").0, 400, "only text kinds");
    #[cfg(unix)]
    {
        let home_dir = std::fs::read_dir(root.join("data/homes")).unwrap().flatten().map(|e| e.path()).find(|d| d.join("big.log").exists()).expect("the admin's home");
        std::os::unix::fs::symlink(root.join("data/outside.txt"), home_dir.join("sneaky.txt")).unwrap();
        let (status, _, body) = ask(port, "GET", &format!("/api/head?root={home}&path=/sneaky.txt"), &me, b"");
        assert_eq!(status, 404, "a link pointing outside is not followed");
        assert!(!String::from_utf8_lossy(&body).contains("OUTSIDE"));
        std::fs::remove_file(home_dir.join("sneaky.txt")).unwrap();
    }
}

#[test]
fn folders_shared_with_people_follow_them_and_end() {
    use crate::accounts::{Accounts, Receiver, Role, RootKind};
    let d = scratch("people-shares");
    let homes = d.join("homes");
    let mut a = Accounts::default();
    let alice = a.add_user("alice", "Alice", None, Role::Admin, None, &homes).unwrap();
    let riley = a.add_user("riley", "", None, Role::Member, None, &homes).unwrap();
    let jo = a.add_user("jo", "", None, Role::Member, None, &homes).unwrap();
    std::fs::create_dir_all(alice.home.join("Projects/2027")).unwrap();

    // Only a folder inside the giver's files, only to someone else who may use Fileflop.
    for bad in ["", "/", "../x", "a/../b", "a//b", ".fileflop", "Projects/.fileflop"] {
        assert!(a.give(&alice.id, bad, &riley.id, false).is_err(), "{bad:?}");
    }
    assert!(a.give(&alice.id, "Projects", &alice.id, false).is_err(), "not to oneself");
    assert!(a.give(&alice.id, "Projects", "nobody", false).is_err());
    let s = a.give(&alice.id, "Projects", &riley.id, false).unwrap();
    assert!(s.id.starts_with('p') && s.to == Receiver::Person { id: riley.id.clone() });
    let theirs: Vec<_> = a.roots_for(&riley).into_iter().filter(|r| r.kind == RootKind::Shared).collect();
    assert_eq!(theirs.len(), 1);
    assert_eq!((theirs[0].name.as_str(), theirs[0].owner_name.as_str(), theirs[0].writable), ("Projects", "Alice", false));
    assert_eq!(theirs[0].folder, alice.home.join("Projects"));
    assert!(a.roots_for(&jo).iter().all(|r| r.kind != RootKind::Shared), "nobody else gets it");
    assert!(a.roots_for(&alice).iter().all(|r| r.kind != RootKind::Shared), "the owner has it in their own files");
    // Giving it again changes only look or change.
    assert_eq!(a.give(&alice.id, "Projects", &riley.id, true).unwrap().id, s.id);
    assert_eq!(a.shares.len(), 1);
    assert!(a.roots_for(&riley).iter().any(|r| r.kind == RootKind::Shared && r.writable));

    // It follows its folder, and a folder inside it shared with someone else follows too.
    a.give(&alice.id, "Projects/2027", &jo.id, false).unwrap();
    a.give(&alice.id, "Projects 2", &jo.id, false).unwrap();
    assert_eq!(a.shares_moved(&alice.id, "Projects", "Old/Work").len(), 2);
    let paths: Vec<&str> = a.shares.iter().map(|s| s.path.as_str()).collect();
    assert_eq!(paths, ["Old/Work", "Old/Work/2027", "Projects 2"], "a name that only starts the same stays");
    assert!(a.shares_moved(&riley.id, "Old", "New").is_empty(), "only the owner's folders");

    // A switched-off owner's shares sleep; a removed one's end; and so for the receiver.
    a.set_disabled(&alice.id, true).unwrap_err();
    a.set_role(&riley.id, Role::Admin).unwrap();
    a.set_disabled(&alice.id, true).unwrap();
    assert!(a.roots_for(&jo).iter().all(|r| r.kind != RootKind::Shared));
    a.set_disabled(&alice.id, false).unwrap();
    assert_eq!(a.roots_for(&jo).iter().filter(|r| r.kind == RootKind::Shared).count(), 2);
    a.set_disabled(&jo.id, true).unwrap();
    assert!(a.roots_for(&jo).iter().all(|r| r.kind != RootKind::Shared), "a switched-off receiver gets nothing");
    a.set_disabled(&jo.id, false).unwrap();

    // Into the trash: shares of it and inside it end.
    let ended = a.shares_removed(&alice.id, "Old/Work/2027");
    assert_eq!(ended.len(), 1);
    assert_eq!(a.shares.len(), 2);
    assert!(a.end_share(&riley.id, &s.id).is_none(), "only the owner ends it");
    assert!(a.end_share(&alice.id, &s.id).is_some());
    a.give(&alice.id, "Old/Work", &riley.id, false).unwrap();
    a.remove_user(&riley.id).unwrap();
    assert!(a.shares.iter().all(|s| !s.given_to(&riley.id)));
    a.give(&jo.id, "Mine", &alice.id, false).unwrap();
    a.set_role(&alice.id, Role::Admin).unwrap();
    a.remove_user(&jo.id).unwrap();
    assert!(a.shares.iter().all(|s| s.owner != jo.id && !s.given_to(&jo.id)), "{:?}", a.shares);

    // Kept and read back; files written before there were shares still load.
    a.give(&alice.id, "Projects 2", &a.users.iter().find(|u| u.name != "alice").map(|u| u.id.clone()).unwrap_or_default(), true).ok();
    let text = serde_json::to_string(&a).unwrap();
    let back: Accounts = serde_json::from_str(&text).unwrap();
    assert_eq!(back.shares.len(), a.shares.len());
    let old: Accounts = serde_json::from_str(r#"{"users":[],"sections":[],"mounts":[]}"#).unwrap();
    assert!(old.shares.is_empty());
}

#[test]
fn notes_through_a_share_stay_inside_it() {
    use crate::sharing::{notes_through, seen_through};
    let mut owner = Meta::default();
    owner.stars.extend(["Team/a.txt".to_string(), "Team".to_string(), "Teamwork/b.txt".to_string(), "Private/c.txt".to_string()]);
    owner.notes.insert("Team/a.txt".into(), "about a".into());
    owner.ratings.insert("Private/c.txt".into(), 5);
    owner.links.push(Link { token: "t".repeat(share::TOKEN_LENGTH), path: "Team/a.txt".into(), created: 0, expires: None, downloads: 0, by: String::new() });
    owner.trash.push(crate::store::TrashItem { id: "x".into(), name: "old.txt".into(), from: "Private/old.txt".into(), deleted: 0, is_dir: false, size: 1 });
    let seen = seen_through(&owner, "Team");
    assert_eq!(seen.stars.iter().collect::<Vec<_>>(), ["a.txt"]);
    assert_eq!(seen.notes.get("a.txt").map(String::as_str), Some("about a"));
    assert!(seen.ratings.is_empty() && seen.links.is_empty() && seen.trash.is_empty(), "nothing of the owner's beyond the folder");
    assert!(seen_through(&owner, "").stars.is_empty(), "no share of the whole home");

    let mut theirs = Meta::default();
    theirs.stars.extend(["b.txt", "../Private/c.txt", "/etc/passwd", "a/../../x", ".fileflop/meta.json", "", "sub//d"].map(String::from));
    theirs.ratings.insert("b.txt".into(), 9);
    theirs.ratings.insert("a.txt".into(), 3);
    notes_through(&mut owner, "Team", theirs);
    let stars: Vec<&str> = owner.stars.iter().map(String::as_str).collect();
    assert_eq!(stars, ["Private/c.txt", "Team", "Team/b.txt", "Teamwork/b.txt"]);
    assert!(owner.notes.is_empty(), "their notes take the place of those inside the folder");
    assert_eq!((owner.rating("Team/a.txt"), owner.rating("Team/b.txt"), owner.rating("Private/c.txt")), (3, 0, 5));
    assert_eq!(owner.links.len(), 1);
    assert_eq!(owner.trash.len(), 1);
}

#[test]
fn copies_and_zips_never_follow_a_link_out() {
    let d = scratch("links-out");
    let (place, outside) = (d.join("place"), d.join("outside"));
    std::fs::create_dir_all(place.join("Folder/sub")).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(place.join("Folder/mine.txt"), b"MINE").unwrap();
    std::fs::write(place.join("other.txt"), b"OTHER").unwrap();
    std::fs::write(outside.join("secret.txt"), b"SECRET").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        symlink(outside.join("secret.txt"), place.join("Folder/out.txt")).unwrap();
        symlink(&outside, place.join("Folder/out-folder")).unwrap();
        symlink(place.join("other.txt"), place.join("Folder/in.txt")).unwrap();
        symlink(&place, place.join("Folder/sub/round")).unwrap();
        symlink(d.join("nowhere.txt"), place.join("Folder/dangling.txt")).unwrap();
    }
    let place = place.canonicalize().unwrap();
    std::fs::create_dir_all(d.join("to")).unwrap();
    let copy = ops::copy_into(&place.join("Folder"), &d.join("to"), &place).unwrap();
    assert_eq!(std::fs::read(copy.join("mine.txt")).unwrap(), b"MINE");
    #[cfg(unix)]
    {
        assert!(!copy.join("out.txt").exists() && !copy.join("out-folder").exists(), "what lies outside isn't copied");
        assert_eq!(std::fs::read(copy.join("in.txt")).unwrap(), b"OTHER", "a link to a file inside is copied as that file");
        assert!(!copy.join("sub/round").exists());
    }
    let zip = d.join("f.zip");
    ops::zip_paths(&[place.join("Folder")], &zip, &place).unwrap();
    let names: Vec<String> = ops::zip_list(&zip, 100).unwrap().into_iter().map(|(n, _, _)| n).collect();
    assert!(names.contains(&"Folder/mine.txt".to_string()));
    #[cfg(unix)]
    {
        assert!(names.contains(&"Folder/in.txt".to_string()));
        assert!(names.iter().all(|n| !n.contains("out") && !n.contains("round") && !n.contains("dangling")), "{names:?}");
        // A link that leads nowhere is a taken name: nothing is ever written through it.
        assert!(ops::taken(&place.join("Folder/dangling.txt")));
        assert_eq!(ops::free_path(&place.join("Folder"), "dangling.txt"), place.join("Folder/dangling (2).txt"));
    }
}

/// Reads a zip file sent by the server: each entry's name and what is in it.
fn zip_contents(body: &[u8]) -> Vec<(String, Vec<u8>)> {
    let mut za = zip::ZipArchive::new(std::io::Cursor::new(body.to_vec())).unwrap();
    (0..za.len())
        .map(|i| {
            let mut f = za.by_index(i).unwrap();
            let mut bytes = Vec::new();
            f.read_to_end(&mut bytes).unwrap();
            (f.name().unwrap().to_string(), bytes)
        })
        .collect()
}

/// Sharing a folder with people, through the whole server (from `the_server_lets_in_only_who_signed_in`:
/// the admin, riley and jo exist, riley isn't ended yet, and no refused sign-in is added here). A receiver
/// reads only inside the folder, however asked; look-only refuses every change; with change, removed things
/// go to the owner's trash; a third person gets nothing; renames are followed; ending, switching off or
/// removing the owner, and the folder going to the trash take it away at once, also from open pages.
fn sharing_with_people_reaches_only_the_folder(port: u16, root: &std::path::Path, home: &str, session: &str, member: &str) {
    use fileflop_shared::api::{Person, RootKind, ShareView, State};
    let admin = [("Cookie", session), (CHANGE_HEADER, "admin-page"), ("Content-Type", "application/json")];
    let riley = [("Cookie", member), (CHANGE_HEADER, "riley-page"), ("Content-Type", "application/json")];
    let get_as = |cookie: &str, path: &str| ask(port, "GET", path, &[("Cookie", cookie)], b"");
    let op_as = |h: &[(&str, &str)], place: &str, op: &str| ask(port, "POST", "/api/op", h, format!(r#"{{"root":"{place}","op":{op}}}"#).as_bytes()).0;
    let share_as = |h: &[(&str, &str)], body: &str| ask(port, "POST", "/api/share", h, body.as_bytes());
    let state_of = |cookie: &str| serde_json::from_slice::<State>(&get_as(cookie, "/api/state").2).unwrap();
    let shared_root = |cookie: &str| state_of(cookie).roots.into_iter().find(|r| r.kind == RootKind::Shared);
    let secret = b"SECRET-OF-THE-ADMIN";
    let no_secret = |what: &str, status: u16, body: &[u8]| {
        let has = |b: &[u8]| b.windows(secret.len()).any(|w| w == secret) || b.windows(7).any(|w| w == b"OUTSIDE");
        if status == 200 && body.starts_with(b"PK") {
            for (name, bytes) in zip_contents(body) {
                assert!(!has(&bytes) && !name.contains("secret") && !name.contains("far.txt") && !name.contains("sneaky"), "{what}: {name} is in the zip");
            }
        } else {
            assert!(!has(body), "{what}: {status}");
        }
    };

    let me = state_of(session).me.unwrap();
    let disk = root.join("data/homes").join(&me.id);
    std::fs::create_dir_all(disk.join("Team/Inside")).unwrap();
    std::fs::write(disk.join("Team/plan.txt"), b"PLAN").unwrap();
    std::fs::write(disk.join("Team/Inside/deep.txt"), b"DEEP").unwrap();
    std::fs::create_dir_all(disk.join("Private")).unwrap();
    std::fs::write(disk.join("Private/secret.txt"), secret).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        symlink(disk.join("Private/secret.txt"), disk.join("Team/sneaky.txt")).unwrap();
        symlink(disk.join("Private"), disk.join("Team/sneaky-folder")).unwrap();
        symlink(root.join("data/outside.txt"), disk.join("Team/Inside/far.txt")).unwrap();
    }

    // Whom one can share with: the others' names, nothing more.
    let (status, _, body) = get_as(member, "/api/people");
    assert_eq!(status, 200);
    let people: Vec<Person> = serde_json::from_slice(&body).unwrap();
    let names: Vec<&str> = people.iter().map(|p| p.name.as_str()).collect();
    assert!(names.contains(&"admin") && names.contains(&"jo") && !names.contains(&"riley"), "{names:?}");
    assert!(!String::from_utf8_lossy(&body).contains("\"id\""));
    assert_eq!(get(port, "/api/people").0, 401);

    // Only a folder inside one's own files can be shared, and only with someone else.
    for bad in [
        r#"{"Give":{"path":"/","to":["riley"],"writable":false}}"#,
        r#"{"Give":{"path":"/../..","to":["riley"],"writable":false}}"#,
        r#"{"Give":{"path":"/Team/plan.txt","to":["riley"],"writable":false}}"#,
        r#"{"Give":{"path":"/Nothing here","to":["riley"],"writable":false}}"#,
        r#"{"Give":{"path":"/.fileflop","to":["riley"],"writable":false}}"#,
        r#"{"Give":{"path":"/Team/sneaky-folder","to":["riley"],"writable":false}}"#,
        r#"{"Give":{"path":"/Team","to":["admin"],"writable":false}}"#,
        r#"{"Give":{"path":"/Team","to":["nobody"],"writable":false}}"#,
        r#"{"Give":{"path":"/Team","to":[],"writable":false}}"#,
    ] {
        assert_ne!(share_as(&admin, bad).0, 200, "{bad}");
    }
    let give = r#"{"Give":{"path":"/Team","to":["riley"],"writable":false}}"#;
    assert_eq!(ask(port, "POST", "/api/share", &[("Cookie", session), ("Content-Type", "application/json")], give.as_bytes()).0, 403, "a change needs the header");
    let (status, _, body) = share_as(&admin, give);
    assert_eq!(status, 200);
    let given: Vec<ShareView> = serde_json::from_slice(&body).unwrap();
    assert_eq!(given.len(), 1);
    assert!(given[0].path == "/Team" && given[0].to.name == "riley" && !given[0].writable && given[0].there);
    let id = given[0].id.clone();

    // Riley has it, look-only, with whose it is; jo gets nothing.
    let r = shared_root(member).expect("riley has the shared folder");
    assert!(r.id == id && r.name == "Team" && r.owner == "admin" && !r.writable, "{r:?}");
    let sid = r.id.clone();
    let (status, head, _) = ask(port, "POST", "/api/sign-in", &[("Content-Type", "application/json"), (CHANGE_HEADER, "1")], br#"{"name":"jo","password":"a third long password"}"#);
    assert_eq!(status, 200);
    let line = head.lines().find(|l| l.to_ascii_lowercase().starts_with("set-cookie:") && l.contains("ff_session=")).unwrap();
    let jo_session = line.split_once(':').unwrap().1.trim().split(';').next().unwrap().to_string();
    let jo = [("Cookie", jo_session.as_str()), (CHANGE_HEADER, "jo-page"), ("Content-Type", "application/json")];
    assert!(shared_root(&jo_session).is_none());
    assert_eq!(get_as(&jo_session, &format!("/api/list?root={sid}&path=/")).0, 404, "a third person gets nothing");
    assert_eq!(get_as(&jo_session, &format!("/api/file?root={sid}&path=/plan.txt&mode=raw")).0, 404);

    // Riley reads inside.
    let (status, _, body) = get_as(member, &format!("/api/list?root={sid}&path=/"));
    assert_eq!(status, 200);
    let list = String::from_utf8_lossy(&body).to_string();
    assert!(list.contains("plan.txt") && list.contains("Inside") && !list.contains("Private"), "{list}");
    assert!(!list.contains("sneaky"), "a link leading out isn't even listed: {list}");
    assert_eq!(get_as(member, &format!("/api/file?root={sid}&path=/plan.txt&mode=raw")).2, b"PLAN");
    assert_eq!(get_as(member, &format!("/api/file?root={sid}&path=/Inside/deep.txt&mode=raw")).2, b"DEEP");
    // Nothing above it, beside it or behind a link, however asked.
    let far = disk.join("Private/secret.txt").to_string_lossy().to_string();
    for bad in ["/../Private/secret.txt", "..%2FPrivate%2Fsecret.txt", "%2E%2E/Private/secret.txt", "/../../outside.txt", "/..", "/../..", "/sneaky.txt", "/sneaky-folder/secret.txt", "/Inside/far.txt", "/.fileflop/meta.json", "/../.fileflop/meta.json", far.as_str()] {
        for mode in ["raw", "download", "inline"] {
            let (status, _, body) = get_as(member, &format!("/api/file?root={sid}&path={bad}&mode={mode}"));
            no_secret(&format!("file {bad} {mode}"), status, &body);
        }
        for what in ["list", "list/about", "text", "thumb", "preview", "detail", "zip", "size"] {
            let (status, _, body) = get_as(member, &format!("/api/{what}?root={sid}&path={bad}"));
            no_secret(&format!("{what} {bad}"), status, &body);
            assert!(!String::from_utf8_lossy(&body).contains("secret.txt"), "{what} {bad}");
        }
    }
    assert_eq!(get_as(member, &format!("/api/text?root={sid}&path=/sneaky.txt")).0, 404);
    assert_eq!(get_as(member, &format!("/api/list?root={sid}&path=/sneaky-folder")).0, 404);
    let (_, _, body) = get_as(member, &format!("/api/index?root={sid}"));
    assert!(!String::from_utf8_lossy(&body).contains("secret.txt") && !String::from_utf8_lossy(&body).contains("Private"));
    let from = format!(r#"{{"root":"{sid}","path":"/sneaky.txt"}}"#);
    let (status, _, body) = ask(port, "POST", "/api/pad/from-file", &riley, from.as_bytes());
    assert_ne!(status, 200);
    no_secret("pad from a link", status, &body);
    // The owner's notes: only what is inside, and none of the owner's trash or links.
    let (_, _, body) = get_as(member, &format!("/api/meta?root={sid}"));
    let seen: Meta = serde_json::from_slice(&body).unwrap();
    assert!(seen.trash.is_empty() && seen.links.is_empty() && seen.ratings.is_empty(), "{seen:?}");
    // Sent to riley's own files: the link to outside stays behind.
    let riley_home = state_of(member).roots.into_iter().find(|r| r.kind == RootKind::Home).unwrap().id;
    assert_eq!(op_as(&riley, &sid, &format!(r#"{{"SendTo":{{"paths":["/Inside"],"to":"{riley_home}"}}}}"#)), 200);
    let riley_disk = root.join("data/homes").join(riley_home.trim_start_matches("home-"));
    assert_eq!(std::fs::read(riley_disk.join("Inside/deep.txt")).unwrap(), b"DEEP");
    assert!(!riley_disk.join("Inside/far.txt").exists(), "what a link points to outside isn't copied");

    // Look-only: every change is refused, and nothing changes.
    assert_eq!(ask(port, "POST", &format!("/api/upload?root={riley_home}&dir=/&name=mine.txt"), &riley, b"MINE").0, 200);
    for op in [
        r#"{"Trash":{"paths":["/plan.txt"]}}"#.to_string(),
        r#"{"Rename":{"path":"/plan.txt","name":"x.txt"}}"#.into(),
        r#"{"Move":{"paths":["/plan.txt"],"target":"/Inside"}}"#.into(),
        r#"{"Copy":{"paths":["/plan.txt"],"target":"/Inside"}}"#.into(),
        r#"{"Duplicate":{"paths":["/plan.txt"]}}"#.into(),
        r#"{"Zip":{"paths":["/plan.txt"],"name":"z"}}"#.into(),
        r#"{"Unzip":{"path":"/plan.txt"}}"#.into(),
        r#"{"NewFolder":{"dir":"/","name":"New"}}"#.into(),
        r#"{"NewNote":{"dir":"/","name":"note"}}"#.into(),
        r#"{"Restore":{"id":"x"}}"#.into(),
        r#"{"Purge":{"id":"x"}}"#.into(),
        r#""EmptyTrash""#.into(),
        r#"{"Link":{"path":"/plan.txt","days":null}}"#.into(),
        r#"{"StopLink":{"token":"x"}}"#.into(),
        r#"{"Notes":{"meta":{"stars":["plan.txt"]}}}"#.into(),
    ] {
        assert_eq!(op_as(&riley, &sid, &op), 403, "{op}");
    }
    assert_eq!(ask(port, "POST", &format!("/api/upload?root={sid}&dir=/&name=up.txt"), &riley, b"UP").0, 403);
    let to_file = format!(r#"{{"pad":"x","root":"{sid}","path":"/","name":"pad.txt"}}"#);
    assert_eq!(ask(port, "POST", "/api/pad/to-file", &riley, to_file.as_bytes()).0, 403);
    assert_eq!(op_as(&riley, &riley_home, &format!(r#"{{"SendTo":{{"paths":["/mine.txt"],"to":"{sid}"}}}}"#)), 403);
    let mut there: Vec<String> = std::fs::read_dir(disk.join("Team")).unwrap().flatten().map(|i| i.file_name().to_string_lossy().to_string()).collect();
    there.sort();
    assert_eq!(there, ["Inside", "plan.txt", "sneaky-folder", "sneaky.txt"]);
    assert!(!disk.join("Team/Inside/plan.txt").exists() && !disk.join("Team/up.txt").exists() && !disk.join("Team/mine.txt").exists());
    // Riley can't share it on (only riley's own files are looked in), nor end it.
    assert_ne!(share_as(&riley, r#"{"Give":{"path":"/Team","to":["jo"],"writable":false}}"#).0, 200);
    assert_eq!(share_as(&riley, &format!(r#"{{"End":{{"id":"{id}"}}}}"#)).0, 404);
    assert!(shared_root(&jo_session).is_none());

    // With change: riley changes things in it, and what riley removes goes to the admin's trash.
    let (status, _, body) = share_as(&admin, r#"{"Give":{"path":"/Team","to":["riley"],"writable":true}}"#);
    assert_eq!(status, 200);
    assert_eq!(serde_json::from_slice::<Vec<ShareView>>(&body).unwrap().len(), 1, "the same share, now to change");
    assert!(shared_root(member).unwrap().writable);
    assert_eq!(op_as(&riley, &sid, r#"{"NewFolder":{"dir":"/","name":"From riley"}}"#), 200);
    assert!(disk.join("Team/From riley").is_dir());
    assert_eq!(ask(port, "POST", &format!("/api/upload?root={sid}&dir=/Inside&name=up.txt"), &riley, b"UP").0, 200);
    assert_eq!(op_as(&riley, &sid, r#"{"Rename":{"path":"/Inside/up.txt","name":"renamed.txt"}}"#), 200);
    assert_eq!(std::fs::read(disk.join("Team/Inside/renamed.txt")).unwrap(), b"UP");
    assert_eq!(op_as(&riley, &sid, r#"{"Move":{"paths":["/From riley"],"target":"/.."}}"#), 200);
    assert!(disk.join("Team/From riley").is_dir() && !disk.join("From riley").exists(), "\"..\" stays at the top of the folder");
    assert_eq!(op_as(&riley, &sid, r#"{"Notes":{"meta":{"stars":["plan.txt","../Private/secret.txt"],"notes":{"plan.txt":"riley was here"}}}}"#), 200);
    let (_, _, body) = get_as(session, &format!("/api/meta?root={home}"));
    let owners: Meta = serde_json::from_slice(&body).unwrap();
    assert!(owners.stars.contains("Team/plan.txt") && owners.notes.get("Team/plan.txt").map(|n| n == "riley was here").unwrap_or(false));
    assert!(owners.stars.iter().all(|s| !s.contains("Private")), "{:?}", owners.stars);
    assert_eq!(owners.rating("Inbox"), 4, "the owner's other notes stay");
    assert_eq!(op_as(&riley, &sid, r#"{"Trash":{"paths":["/plan.txt"]}}"#), 200);
    assert!(!disk.join("Team/plan.txt").exists());
    let (_, _, body) = get_as(session, &format!("/api/meta?root={home}"));
    let owners: Meta = serde_json::from_slice(&body).unwrap();
    let item = owners.trash.iter().find(|t| t.from == "Team/plan.txt").expect("in the admin's trash").clone();
    let (_, _, body) = get_as(member, &format!("/api/meta?root={sid}"));
    assert!(serde_json::from_slice::<Meta>(&body).unwrap().trash.is_empty(), "riley doesn't see the admin's trash");
    for op in [format!(r#"{{"Restore":{{"id":"{}"}}}}"#, item.id), format!(r#"{{"Purge":{{"id":"{}"}}}}"#, item.id), r#""EmptyTrash""#.into(), r#"{"Link":{"path":"/Inside","days":null}}"#.into(), r#"{"StopLink":{"token":"x"}}"#.into()] {
        assert_eq!(op_as(&riley, &sid, &op), 403, "only the owner: {op}");
    }
    assert_eq!(op_as(&admin, home, &format!(r#"{{"Restore":{{"id":"{}"}}}}"#, item.id)), 200);
    assert_eq!(std::fs::read(disk.join("Team/plan.txt")).unwrap(), b"PLAN");

    // Open pages hear of it: riley's page when the admin changes something in the folder.
    let mut news = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    news.set_read_timeout(Some(std::time::Duration::from_secs(5))).unwrap();
    news.write_all(format!("GET /api/events?me=riley-news HTTP/1.1\r\nHost: localhost\r\nCookie: {member}\r\n\r\n").as_bytes()).unwrap();
    let mut heard = String::new();
    fn hear_on(news: &mut std::net::TcpStream, heard: &mut String, what: &str, times: usize) -> bool {
        let mut buf = [0u8; 4096];
        while heard.matches(what).count() < times {
            match news.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => heard.push_str(&String::from_utf8_lossy(&buf[..n])),
            }
        }
        heard.matches(what).count() >= times
    }
    macro_rules! hear {
        ($what:expr, $times:expr) => {
            hear_on(&mut news, &mut heard, $what, $times)
        };
    }
    assert!(hear!("retry:", 1));
    assert_eq!(op_as(&admin, home, r#"{"NewFolder":{"dir":"/Team","name":"From admin"}}"#), 200);
    assert!(hear!(&format!(r#""root":"{sid}""#), 1), "riley's page is told");

    // The admin renames it: riley keeps it, under its new name, and the page is told.
    assert_eq!(op_as(&admin, home, r#"{"Rename":{"path":"/Team","name":"Team 2027"}}"#), 200);
    assert!(hear!("\"Places\"", 1));
    let r = shared_root(member).unwrap();
    assert_eq!((r.id.as_str(), r.name.as_str()), (sid.as_str(), "Team 2027"));
    assert!(String::from_utf8_lossy(&get_as(member, &format!("/api/list?root={sid}&path=/")).2).contains("From admin"));
    // A folder inside it shared with jo follows a rename riley makes, and ends when riley trashes it.
    assert_eq!(share_as(&admin, r#"{"Give":{"path":"/Team 2027/Inside","to":["jo"],"writable":false}}"#).0, 200);
    let jos = shared_root(&jo_session).expect("jo has the inner folder").id;
    assert_eq!(op_as(&riley, &sid, r#"{"Rename":{"path":"/Inside","name":"Inner"}}"#), 200);
    assert_eq!(get_as(&jo_session, &format!("/api/file?root={jos}&path=/deep.txt&mode=raw")).2, b"DEEP");
    let mine: Vec<ShareView> = serde_json::from_slice(&get_as(session, "/api/shares").2).unwrap();
    let mut paths: Vec<&str> = mine.iter().map(|s| s.path.as_str()).collect();
    paths.sort();
    assert_eq!(paths, ["/Team 2027", "/Team 2027/Inner"]);
    assert_eq!(get_as(member, "/api/shares").2, b"[]", "riley shares nothing");
    assert_eq!(op_as(&riley, &sid, r#"{"Trash":{"paths":["/Inner"]}}"#), 200);
    assert!(shared_root(&jo_session).is_none(), "in the trash, its share ends");
    assert_eq!(get_as(&jo_session, &format!("/api/list?root={jos}&path=/")).0, 404);
    assert_eq!(op_as(&jo, &jos, r#"{"NewFolder":{"dir":"/","name":"x"}}"#), 404);

    // Ended: refused at once, and the open page is told.
    let places = heard.matches("\"Places\"").count();
    assert_eq!(share_as(&admin, &format!(r#"{{"End":{{"id":"{id}"}}}}"#)).0, 200);
    assert_eq!(get_as(member, &format!("/api/list?root={sid}&path=/")).0, 404);
    assert_eq!(get_as(member, &format!("/api/file?root={sid}&path=/plan.txt&mode=raw")).0, 404);
    assert!(shared_root(member).is_none());
    assert!(hear!("\"Places\"", places + 1), "riley's page is told: {heard}");
    assert_eq!(share_as(&admin, &format!(r#"{{"End":{{"id":"{id}"}}}}"#)).0, 404);

    // The owner switched off: it sleeps; removed: it is gone.
    assert_eq!(op_as(&jo, &format!("home-{}", state_of(&jo_session).me.unwrap().id), r#"{"NewFolder":{"dir":"/","name":"Jo's"}}"#), 200);
    assert_eq!(share_as(&jo, r#"{"Give":{"path":"/Jo's","to":["riley"],"writable":true}}"#).0, 200);
    let from_jo = shared_root(member).expect("riley has jo's folder");
    assert_eq!(from_jo.owner, "Jo");
    let jo_id = state_of(&jo_session).me.unwrap().id;
    let admin_op = |body: String| ask(port, "POST", "/api/admin", &admin, body.as_bytes()).0;
    assert_eq!(admin_op(format!(r#"{{"SetDisabled":{{"id":"{jo_id}","disabled":true}}}}"#)), 200);
    assert_eq!(get_as(member, &format!("/api/list?root={}&path=/", from_jo.id)).0, 404);
    assert!(shared_root(member).is_none());
    assert!(hear!("\"Places\"", places + 2));
    assert_eq!(admin_op(format!(r#"{{"SetDisabled":{{"id":"{jo_id}","disabled":false}}}}"#)), 200);
    assert_eq!(get_as(member, &format!("/api/list?root={}&path=/", from_jo.id)).0, 200, "switched on again, it is back");
    assert_eq!(admin_op(format!(r#"{{"RemoveUser":{{"id":"{jo_id}"}}}}"#)), 200);
    assert_eq!(get_as(member, &format!("/api/list?root={}&path=/", from_jo.id)).0, 404);
    let kept = std::fs::read_to_string(root.join("data/config/accounts.json")).unwrap();
    assert!(!kept.contains(&from_jo.id), "a removed person's shares are gone");

    // The owner puts the folder in the trash: the share ends.
    assert_eq!(share_as(&admin, r#"{"Give":{"path":"/Team 2027","to":["riley"],"writable":false}}"#).0, 200);
    let again = shared_root(member).unwrap().id;
    assert_eq!(op_as(&admin, home, r#"{"Trash":{"paths":["/Team 2027"]}}"#), 200);
    assert!(shared_root(member).is_none());
    assert_eq!(get_as(member, &format!("/api/list?root={again}&path=/")).0, 404);
    assert_eq!(get_as(session, "/api/shares").2, b"[]");

    // The log has who shared what with whom, and when it ended: names only.
    let mut text = String::new();
    for f in std::fs::read_dir(root.join("data/log")).unwrap().flatten() {
        text.push_str(&std::fs::read_to_string(f.path()).unwrap());
    }
    assert!(text.contains(r#""kind":"Shared""#) && text.contains(r#""kind":"ShareEnded""#) && text.contains(r#""to":"riley""#));
    assert!(text.contains("the folder went to the trash"));
}

/// Groups and rights through the whole server (from `the_server_lets_in_only_who_signed_in`): a section only
/// for a group is refused to everyone else, a folder shared with a group reaches its members, each right
/// switched off is refused with a sentence (and works when on), and the space limit refuses what doesn't fit.
fn groups_and_rights_hold(port: u16, root: &std::path::Path, home: &str, session: &str, member: &str) {
    use fileflop_shared::api::{AdminView, GroupName, MountKind, RootKind, ShareView, State};
    let admin = [("Cookie", session), (CHANGE_HEADER, "admin-page"), ("Content-Type", "application/json")];
    let riley = [("Cookie", member), (CHANGE_HEADER, "riley-page"), ("Content-Type", "application/json")];
    let get_as = |cookie: &str, path: &str| ask(port, "GET", path, &[("Cookie", cookie)], b"");
    let admin_op = |body: &str| ask(port, "POST", "/api/admin", &admin, body.as_bytes());
    let view = || serde_json::from_slice::<AdminView>(&get_as(session, "/api/admin").2).unwrap();
    let state_of = |cookie: &str| serde_json::from_slice::<State>(&get_as(cookie, "/api/state").2).unwrap();
    let text = |b: &[u8]| String::from_utf8_lossy(b).to_string();
    let op_as = |h: &[(&str, &str)], place: &str, op: &str| ask(port, "POST", "/api/op", h, format!(r#"{{"root":"{place}","op":{op}}}"#).as_bytes());

    // A second member, casey, outside every group.
    assert_eq!(admin_op(r#"{"AddPerson":{"name":"casey","display":"","password":"a fourth long password","admin":false}}"#).0, 200);
    let (status, head, _) = ask(port, "POST", "/api/sign-in", &[("Content-Type", "application/json"), (CHANGE_HEADER, "1")], br#"{"name":"casey","password":"a fourth long password"}"#);
    assert_eq!(status, 200);
    let line = head.lines().find(|l| l.to_ascii_lowercase().starts_with("set-cookie:") && l.contains("ff_session=")).unwrap();
    let casey_session = line.split_once(':').unwrap().1.trim().split(';').next().unwrap().to_string();
    let casey = [("Cookie", casey_session.as_str()), (CHANGE_HEADER, "casey-page"), ("Content-Type", "application/json")];
    let v = view();
    let riley_id = v.users.iter().find(|u| u.name == "riley").unwrap().id.clone();
    let casey_id = v.users.iter().find(|u| u.name == "casey").unwrap().id.clone();
    let admin_id = state_of(session).me.unwrap().id;

    // Every new admin change is the admins' only.
    for op in [
        r#"{"AddGroup":{"name":"Mine"}}"#.to_string(),
        r#"{"RenameGroup":{"id":"x","name":"Mine"}}"#.into(),
        r#"{"RemoveGroup":{"id":"x"}}"#.into(),
        format!(r#"{{"SetMembers":{{"id":"x","members":["{riley_id}"]}}}}"#),
        r#"{"SetGroupDirectory":{"id":"x","directory":true}}"#.into(),
        format!(r#"{{"SetRights":{{"id":"{riley_id}","group":false,"rights":{{"space_mb":0}}}}}}"#),
        r#"{"SetSectionAccess":{"id":"x","everyone":true,"groups":[]}}"#.into(),
        r#"{"SetMountAccess":{"id":"x","everyone":true,"groups":[]}}"#.into(),
    ] {
        assert_eq!(ask(port, "POST", "/api/admin", &riley, op.as_bytes()).0, 403, "{op}");
    }

    // A group, and a section only for it.
    assert_eq!(admin_op(r#"{"AddGroup":{"name":"Designers"}}"#).0, 200);
    assert_eq!(admin_op(r#"{"AddGroup":{"name":"designers"}}"#).0, 400, "names are unique");
    let gid = view().groups.iter().find(|g| g.name == "Designers").unwrap().id.clone();
    assert_eq!(admin_op(&format!(r#"{{"SetMembers":{{"id":"{gid}","members":["{riley_id}"]}}}}"#)).0, 200);
    let folder = root.join("design-section");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("brief.txt"), b"BRIEF").unwrap();
    let add = format!(r#"{{"AddSection":{{"name":"Design","folder":"{}","writable":true,"everyone":false,"groups":[{{"id":"{gid}","writable":false}}]}}}}"#, folder.display());
    assert_eq!(admin_op(&add).0, 200);
    let sid = view().sections.iter().find(|s| s.name == "Design").unwrap().id.clone();
    let sees = |cookie: &str| state_of(cookie).roots.into_iter().find(|r| r.id == sid).map(|r| r.writable);
    assert_eq!(sees(member), Some(false), "riley, in the group, looks");
    assert_eq!(sees(&casey_session), None, "casey doesn't see it");
    assert_eq!(sees(session), Some(true), "the admin sees and changes it");
    assert_eq!(get_as(member, &format!("/api/file?root={sid}&path=/brief.txt&mode=raw")).2, b"BRIEF");
    for what in ["list", "text", "size", "meta"] {
        let (status, _, body) = get_as(&casey_session, &format!("/api/{what}?root={sid}&path=/"));
        assert_eq!(status, 404, "{what}");
        assert!(!text(&body).contains("brief"));
    }
    assert_eq!(get_as(&casey_session, &format!("/api/file?root={sid}&path=/brief.txt&mode=raw")).0, 404);
    assert_eq!(ask(port, "POST", &format!("/api/upload?root={sid}&dir=/&name=x.txt"), &casey, b"X").0, 404);
    assert_eq!(ask(port, "POST", &format!("/api/upload?root={sid}&dir=/&name=x.txt"), &riley, b"X").0, 403, "look only");
    let (_, _, body) = get_as(&casey_session, "/api/admin");
    assert!(!text(&body).contains("Design") && !text(&body).contains(&sid), "casey's admin view doesn't name it: {}", text(&body));
    let (_, _, body) = get_as(member, "/api/admin");
    assert!(text(&body).contains("Design") && !text(&body).contains(&gid), "riley's names it, but not its groups");

    // A mount for the group, as the section: riley looks, the admin changes, and casey gets exactly what a
    // place that doesn't exist gets, whatever is asked.
    let mounted = root.join("drawings-mount");
    std::fs::create_dir_all(&mounted).unwrap();
    std::fs::write(mounted.join("plan.txt"), b"PLAN drawings").unwrap();
    let add = format!(r#"{{"AddMount":{{"name":"Drawings","kind":"Folder","folder":"{}","nfs_source":"","ftp_host":"","ftp_port":"","ftp_user":"","ftp_password":"","ftp_dir":"","writable":false,"everyone":false,"for_groups":true,"groups":[{{"id":"{gid}","writable":false}}]}}}}"#, mounted.display());
    assert_eq!(admin_op(&add).0, 200);
    let m = view().mounts.into_iter().find(|m| m.name == "Drawings").unwrap();
    assert!(m.for_groups && !m.everyone && m.owner.is_empty() && m.groups.len() == 1, "{m:?}");
    let mid = m.id;
    let sees_mount = |cookie: &str| state_of(cookie).roots.into_iter().find(|r| r.id == mid).map(|r| r.writable);
    assert_eq!(sees_mount(member), Some(false), "riley, in the group, looks");
    assert_eq!(sees_mount(&casey_session), None, "casey doesn't see it");
    assert_eq!(sees_mount(session), Some(true), "the admin sees and changes it");
    assert_eq!(get_as(member, &format!("/api/file?root={mid}&path=/plan.txt&mode=raw")).2, b"PLAN drawings");
    for what in ["list?path=/", "text?path=/plan.txt", "size?path=/", "meta?path=/", "file?path=/plan.txt&mode=raw", "file?path=/plan.txt&mode=download", "thumb?path=/plan.txt", "preview?path=/plan.txt", "detail?path=/plan.txt", "head?path=/plan.txt", "search?q=drawings", "comments?path=/plan.txt", "edit?path=/plan.txt"] {
        let (route, rest) = what.split_once('?').unwrap();
        let (status, _, body) = get_as(&casey_session, &format!("/api/{route}?root={mid}&{rest}"));
        let (none_status, _, none_body) = get_as(&casey_session, &format!("/api/{route}?root=mnothing&{rest}"));
        assert_eq!((status, text(&body)), (none_status, text(&none_body)), "{what}: the same as for a place that isn't there");
        assert!(status >= 400 && !text(&body).contains("PLAN"), "{what}: {status}");
    }
    let refusal = |root: &str, h: &[(&str, &str)]| {
        let up = ask(port, "POST", &format!("/api/upload?root={root}&dir=/&name=x.txt"), h, b"X");
        let op = op_as(h, root, r#"{"NewFolder":{"dir":"/","name":"New"}}"#);
        let trash = op_as(h, root, r#"{"Trash":{"paths":["/plan.txt"]}}"#);
        [(up.0, text(&up.2)), (op.0, text(&op.2)), (trash.0, text(&trash.2))]
    };
    assert_eq!(refusal(&mid, &casey), refusal("mnothing", &casey), "changing: the same as for a place that isn't there");
    assert!(refusal(&mid, &riley).iter().all(|(s, _)| *s == 403), "riley only looks");
    assert!(mounted.join("plan.txt").is_file() && !mounted.join("x.txt").exists());
    assert_eq!(ask(port, "POST", &format!("/api/upload?root={mid}&dir=/&name=admin.txt"), &admin, b"A").0, 200, "the admin changes it");
    let (_, _, body) = get_as(&casey_session, "/api/admin");
    assert!(!text(&body).contains("Drawings") && !text(&body).contains(&mid), "casey's admin view doesn't name it");
    let (_, _, body) = get_as(member, "/api/admin");
    assert!(text(&body).contains("Drawings") && !text(&body).contains(&gid), "riley's names it, but not its groups");
    // Only an admin says who sees a mount; the group may change it now.
    let access = format!(r#"{{"SetMountAccess":{{"id":"{mid}","everyone":false,"groups":[{{"id":"{gid}","writable":true}}]}}}}"#);
    assert_eq!(ask(port, "POST", "/api/admin", &riley, access.as_bytes()).0, 403);
    assert_eq!(admin_op(&access).0, 200);
    assert_eq!(sees_mount(member), Some(true));
    assert_eq!(ask(port, "POST", &format!("/api/upload?root={mid}&dir=/&name=riley.txt"), &riley, b"R").0, 200);
    assert_eq!(sees_mount(&casey_session), None);
    // An FTP server for the group, the same (nothing answers at its address).
    let add = format!(r#"{{"AddMount":{{"name":"Plotter","kind":"Ftp","folder":"","nfs_source":"","ftp_host":"127.0.0.1","ftp_port":"1","ftp_user":"","ftp_password":"","ftp_dir":"","writable":true,"everyone":false,"for_groups":true,"groups":[{{"id":"{gid}","writable":false}}]}}}}"#);
    assert_eq!(admin_op(&add).0, 200);
    let fid = view().mounts.into_iter().find(|m| m.name == "Plotter").unwrap().id;
    let ftp_of = |cookie: &str| state_of(cookie).remotes.into_iter().find(|f| f.id == fid).map(|f| f.writable);
    assert_eq!((ftp_of(member), ftp_of(&casey_session), ftp_of(session)), (Some(false), None, Some(true)));
    let (status, _, body) = get_as(&casey_session, &format!("/api/remote/list?mount={fid}&path=/"));
    assert_eq!((status, text(&body)), { let n = get_as(&casey_session, "/api/remote/list?mount=mnothing&path=/"); (n.0, text(&n.2)) });
    assert_eq!(status, 404);
    assert_eq!(get_as(&casey_session, &format!("/api/remote/file?mount={fid}&path=/a.txt")).0, 404);
    assert_eq!(ask(port, "POST", &format!("/api/remote/upload?mount={fid}&path=/&name=x.txt"), &casey, b"X").0, 404);
    assert_eq!(ask(port, "POST", "/api/remote/op", &casey, format!(r#"{{"mount":"{fid}","op":{{"NewFolder":{{"path":"/New"}}}}}}"#).as_bytes()).0, 404);
    assert_eq!(ask(port, "POST", &format!("/api/remote/upload?mount={fid}&path=/&name=x.txt"), &riley, b"X").0, 403, "riley only looks");
    assert_eq!(ask(port, "POST", "/api/remote/op", &riley, format!(r#"{{"mount":"{fid}","op":{{"NewFolder":{{"path":"/New"}}}}}}"#).as_bytes()).0, 403);
    assert_eq!(get_as(member, &format!("/api/remote/list?mount={fid}&path=/")).0, 502, "riley may ask; nothing answers there");
    // An S3 bucket and an SMB share of riley's own, as an FTP server: only riley sees them, and no secret comes back.
    assert_eq!(admin_op(r#"{"SetMembersAddStorage":{"on":true}}"#).0, 200, "members may add their own");
    let secret = "made-up-secret-3141";
    let bucket = format!(r#"{{"AddMount":{{"name":"Riley's bucket","kind":"S3","folder":"","nfs_source":"","ftp_host":"","ftp_port":"","ftp_user":"","ftp_password":"","ftp_dir":"","s3":{{"endpoint":"http://127.0.0.1:1","bucket":"files","access_key":"AKIAEXAMPLE","secret_key":"{secret}","path_style":true}},"writable":true,"everyone":true}}}}"#);
    assert_eq!(ask(port, "POST", "/api/admin", &riley, bucket.as_bytes()).0, 200);
    let share = format!(r#"{{"AddMount":{{"name":"Riley's share","kind":"Smb","folder":"","nfs_source":"","ftp_host":"","ftp_port":"","ftp_user":"","ftp_password":"","ftp_dir":"","smb":{{"server":"127.0.0.1","port":"1","share":"team","user":"riley","password":"{secret}"}},"writable":true,"everyone":true}}}}"#);
    assert_eq!(ask(port, "POST", "/api/admin", &riley, share.as_bytes()).0, 200);
    // Switched off again: the bucket and the share riley added stay theirs (and are asked as before, below).
    assert_eq!(admin_op(r#"{"SetMembersAddStorage":{"on":false}}"#).0, 200);
    let remotes = state_of(member).remotes;
    let kinds: Vec<(String, MountKind)> = remotes.iter().filter(|r| r.name.starts_with("Riley's")).map(|r| (r.name.clone(), r.kind)).collect();
    assert_eq!(kinds, vec![("Riley's bucket".to_string(), MountKind::S3), ("Riley's share".to_string(), MountKind::Smb)]);
    assert!(state_of(&casey_session).remotes.iter().all(|r| !r.name.starts_with("Riley's")), "a member's own, never everyone's");
    for cookie in [member, session] {
        let (_, _, body) = get_as(cookie, "/api/admin");
        assert!(text(&body).contains("s3://files/") && text(&body).contains("smb://127.0.0.1:1/team") && !text(&body).contains(secret));
    }
    for r in remotes.iter().filter(|r| r.name.starts_with("Riley's")) {
        let (status, _, body) = get_as(member, &format!("/api/remote/list?mount={}&path=/", r.id));
        assert_eq!(status, 502, "nothing answers there");
        assert!(!text(&body).contains(secret) && !text(&body).contains("127.0.0.1"), "{}", text(&body));
    }
    let folder = r#"{"AddMount":{"name":"Riley's folder","kind":"Folder","folder":"/tmp","nfs_source":"","ftp_host":"","ftp_port":"","ftp_user":"","ftp_password":"","ftp_dir":"","writable":true,"everyone":false}}"#;
    assert_eq!(ask(port, "POST", "/api/admin", &riley, folder.as_bytes()).0, 403, "a folder of the server stays the admins' to give");

    // A folder shared with the group: riley has it, casey doesn't; given to riley too, it is listed once.
    let me = state_of(session).me.unwrap();
    let disk = root.join("data/homes").join(&me.id);
    std::fs::create_dir_all(disk.join("For designers")).unwrap();
    std::fs::write(disk.join("For designers/logo.txt"), b"LOGO").unwrap();
    let (status, _, body) = get_as(member, "/api/groups");
    assert_eq!(status, 200);
    let groups: Vec<GroupName> = serde_json::from_slice(&body).unwrap();
    assert_eq!(groups, [GroupName { id: gid.clone(), name: "Designers".into() }]);
    assert!(!text(&body).contains(&riley_id), "names only, no members");
    let give = format!(r#"{{"Give":{{"path":"/For designers","to":[],"groups":["{gid}"],"writable":false}}}}"#);
    let (status, _, body) = ask(port, "POST", "/api/share", &admin, give.as_bytes());
    assert_eq!(status, 200, "{}", text(&body));
    let given: Vec<ShareView> = serde_json::from_slice(&body).unwrap();
    assert!(given.iter().any(|s| s.group == "Designers" && s.path == "/For designers" && s.to.name.is_empty()));
    assert_ne!(ask(port, "POST", "/api/share", &admin, br#"{"Give":{"path":"/For designers","to":[],"groups":["gnothing"],"writable":false}}"#).0, 200);
    let shared = |cookie: &str| state_of(cookie).roots.into_iter().filter(|r| r.kind == RootKind::Shared && r.name == "For designers").collect::<Vec<_>>();
    let got = shared(member);
    assert_eq!(got.len(), 1);
    assert!(!got[0].writable);
    assert_eq!(get_as(member, &format!("/api/file?root={}&path=/logo.txt&mode=raw", got[0].id)).2, b"LOGO");
    assert!(shared(&casey_session).is_empty());
    assert_eq!(get_as(&casey_session, &format!("/api/list?root={}&path=/", got[0].id)).0, 404);
    assert_eq!(ask(port, "POST", "/api/share", &admin, br#"{"Give":{"path":"/For designers","to":["riley"],"writable":true}}"#).0, 200);
    let got = shared(member);
    assert_eq!(got.len(), 1, "listed once");
    assert!(got[0].writable, "the most generous wins");

    // Rights. Riley's own: no upload; the group's: no download, links, Scratchpad, trash, sharing.
    let set = |id: &str, group: bool, rights: &str| admin_op(&format!(r#"{{"SetRights":{{"id":"{id}","group":{group},"rights":{rights}}}}}"#)).0;
    assert_eq!(set(&riley_id, false, r#"{"upload":false}"#), 200);
    assert_eq!(set(&gid, true, r#"{"download":false,"links":false,"pad":false,"empty_trash":false,"share":false}"#), 200);
    let r = state_of(member).rights;
    assert!(!r.upload && !r.download && !r.links && !r.pad && !r.empty_trash && !r.share, "{r:?}");
    assert_eq!(state_of(&casey_session).rights, fileflop_shared::api::Rights::default());
    let riley_home = format!("home-{riley_id}");
    let casey_home = format!("home-{casey_id}");
    let refused = |what: &str, (status, _, body): (u16, String, Vec<u8>), words: &str| {
        assert_eq!(status, 403, "{what}: {}", text(&body));
        assert!(text(&body).contains(words), "{what}: {}", text(&body));
    };
    let works = |what: &str, (status, _, body): (u16, String, Vec<u8>)| assert_eq!(status, 200, "{what}: {}", text(&body));
    refused("upload", ask(port, "POST", &format!("/api/upload?root={riley_home}&dir=/&name=up.txt"), &riley, b"UP"), "may not upload");
    refused("a picture put into a pad", ask(port, "POST", &format!("/api/upload?root={riley_home}&dir=/&into=scratchpad&name=up.png"), &riley, b"UP"), "may not upload");
    works("upload", ask(port, "POST", &format!("/api/upload?root={casey_home}&dir=/&name=up.txt"), &casey, b"UP"));
    refused("new folder", op_as(&riley, &riley_home, r#"{"NewFolder":{"dir":"/","name":"New"}}"#), "may not upload");
    works("new folder", op_as(&casey, &casey_home, r#"{"NewFolder":{"dir":"/","name":"New"}}"#));
    refused("new note", op_as(&riley, &riley_home, r#"{"NewNote":{"dir":"/","name":"n"}}"#), "may not upload");
    // Nor anything else that adds files: copies, zips, unzipping, sending to another place.
    for (what, op) in [
        ("copy", r#"{"Copy":{"paths":["/mine.txt"],"target":"/Inside"}}"#),
        ("duplicate", r#"{"Duplicate":{"paths":["/mine.txt"]}}"#),
        ("zip", r#"{"Zip":{"paths":["/mine.txt"],"name":"z"}}"#),
        ("unzip", r#"{"Unzip":{"path":"/mine.txt"}}"#),
    ] {
        refused(what, op_as(&riley, &riley_home, op), "may not upload");
    }
    refused("send to", op_as(&riley, &riley_home, &format!(r#"{{"SendTo":{{"paths":["/mine.txt"],"to":"{riley_home}"}}}}"#)), "may not upload");
    assert_eq!(std::fs::read_dir(root.join("data/homes").join(&riley_id)).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with("mine")).count(), 1, "nothing was added");
    // Riley still has what came before; download refused, looking stays.
    assert!(std::fs::metadata(root.join("data/homes").join(&riley_id).join("mine.txt")).is_ok());
    refused("download", ask(port, "GET", &format!("/api/file?root={riley_home}&path=/mine.txt&mode=download"), &[("Cookie", member)], b""), "may not download");
    refused("download a folder", ask(port, "GET", &format!("/api/file?root={riley_home}&path=/Inside&mode=inline"), &[("Cookie", member)], b""), "may not download");
    refused("download the home", ask(port, "GET", &format!("/api/file?root={riley_home}&path=/"), &[("Cookie", member)], b""), "may not download");
    assert_eq!(get_as(member, &format!("/api/file?root={riley_home}&path=/mine.txt&mode=inline")).2, b"MINE", "looking stays");
    assert_eq!(get_as(member, &format!("/api/text?root={riley_home}&path=/mine.txt")).0, 200);
    assert_eq!(get_as(&casey_session, &format!("/api/file?root={casey_home}&path=/up.txt&mode=download")).2, b"UP");
    assert_eq!(get_as(&casey_session, &format!("/api/file?root={casey_home}&path=/New")).0, 200, "a folder as a zip");
    refused("link", op_as(&riley, &riley_home, r#"{"Link":{"path":"mine.txt","days":null}}"#), "may not");
    works("link", op_as(&casey, &casey_home, r#"{"Link":{"path":"up.txt","days":null}}"#));
    refused("pads", ask(port, "GET", "/api/pads", &[("Cookie", member)], b""), "Scratchpad");
    refused("new pad", ask(port, "POST", "/api/pad/new", &riley, br#"{"title":"x","text":"y"}"#), "Scratchpad");
    works("pads", ask(port, "GET", "/api/pads", &[("Cookie", casey_session.as_str())], b""));
    works("new pad", ask(port, "POST", "/api/pad/new", &casey, br#"{"title":"x","text":"y"}"#));
    works("trash", op_as(&riley, &riley_home, r#"{"Trash":{"paths":["/mine.txt"]}}"#));
    refused("empty the trash", op_as(&riley, &riley_home, r#""EmptyTrash""#), "empty the trash");
    let riley_meta: Meta = serde_json::from_slice(&get_as(member, &format!("/api/meta?root={riley_home}")).2).unwrap();
    refused("delete for good", op_as(&riley, &riley_home, &format!(r#"{{"Purge":{{"id":"{}"}}}}"#, riley_meta.trash[0].id)), "for good");
    works("empty the trash", op_as(&casey, &casey_home, r#""EmptyTrash""#));
    works("restore", op_as(&riley, &riley_home, &format!(r#"{{"Restore":{{"id":"{}"}}}}"#, riley_meta.trash[0].id)));
    std::fs::create_dir_all(root.join("data/homes").join(&riley_id).join("Mine")).unwrap();
    refused("share", ask(port, "POST", "/api/share", &riley, br#"{"Give":{"path":"/Mine","to":["casey"],"writable":false}}"#), "may not share");
    works("share", ask(port, "POST", "/api/share", &casey, br#"{"Give":{"path":"/New","to":["riley"],"writable":false}}"#));
    // Admins always have every right, even switched off for them.
    assert_eq!(set(&admin_id, false, r#"{"upload":false,"download":false,"pad":false,"space_mb":1}"#), 200);
    assert!(state_of(session).rights.upload);
    works("an admin uploads", ask(port, "POST", &format!("/api/upload?root={home}&dir=/&name=admin.bin"), &admin, &vec![b'a'; 1_500_000]));
    works("an admin's pads", ask(port, "GET", "/api/pads", &[("Cookie", session)], b""));

    // The space limit: casey may keep 1 MB.
    assert_eq!(set(&casey_id, false, r#"{"space_mb":1}"#), 200);
    let (status, _, body) = ask(port, "POST", &format!("/api/upload?root={casey_home}&dir=/&name=big.bin"), &casey, &vec![b'b'; 1_200_000]);
    assert_eq!(status, 403);
    assert!(text(&body).contains("That doesn't fit. Your files may hold 1.0 MB, and") && text(&body).contains("is left"), "{}", text(&body));
    assert!(!root.join("data/homes").join(&casey_id).join("big.bin").exists());
    works("what fits", ask(port, "POST", &format!("/api/upload?root={casey_home}&dir=/&name=small.bin"), &casey, &vec![b's'; 600_000]));
    refused("a copy past the limit", op_as(&casey, &casey_home, r#"{"Duplicate":{"paths":["/small.bin"]}}"#), "doesn't fit");
    refused("a second one", ask(port, "POST", &format!("/api/upload?root={casey_home}&dir=/&name=more.bin"), &casey, &vec![b'm'; 600_000]), "doesn't fit");
    // What riley adds to a folder casey shared counts against casey's files.
    assert_eq!(set(&riley_id, false, "{}"), 200);
    let into = state_of(member).roots.into_iter().find(|r| r.kind == RootKind::Shared && r.name == "New").unwrap().id;
    assert_eq!(ask(port, "POST", "/api/share", &casey, br#"{"Give":{"path":"/New","to":["riley"],"writable":true}}"#).0, 200);
    refused("into a share", ask(port, "POST", &format!("/api/upload?root={into}&dir=/&name=r.bin"), &riley, &vec![b'r'; 600_000]), "doesn't fit");
    assert_eq!(set(&casey_id, false, "{}"), 200);
    works("without a limit", ask(port, "POST", &format!("/api/upload?root={casey_home}&dir=/&name=more.bin"), &casey, &vec![b'm'; 600_000]));

    // Removing the group: its share ends, and the section stays closed to members.
    assert_eq!(admin_op(&format!(r#"{{"RemoveGroup":{{"id":"{gid}"}}}}"#)).0, 200);
    assert_eq!(sees(member), None);
    assert_eq!(sees(&casey_session), None);
    assert_eq!(get_as(member, &format!("/api/list?root={sid}&path=/")).0, 404);
    assert_eq!((sees_mount(member), sees_mount(session)), (None, Some(true)), "a mount for groups stays closed to members too");
    assert_eq!(ftp_of(member), None);
    let kept = std::fs::read_to_string(root.join("data/config/accounts.json")).unwrap();
    assert!(!kept.contains(&gid), "nothing names the group any more");
    assert_eq!(shared(member).len(), 1, "riley's own share stays");
    assert!(state_of(member).rights.download, "and the group's rights are gone with it");
    // For everyone again: everyone sees it.
    assert_eq!(admin_op(&format!(r#"{{"SetSectionAccess":{{"id":"{sid}","everyone":true,"groups":[]}}}}"#)).0, 200);
    assert_eq!(sees(&casey_session), Some(true));
    assert_eq!(set(&admin_id, false, "{}"), 200);
}

/// Fields of one's own over the whole server (from `the_server_lets_in_only_who_signed_in`): only an admin
/// defines a set, and only with the header; members get the sets with their state, nobody else; a value is
/// checked; another person's file is refused.
fn own_fields_hold(port: u16, home: &str, session: &str, member: &str) {
    use fileflop_shared::api::State;
    let admin = [("Cookie", session), (CHANGE_HEADER, "admin-page"), ("Content-Type", "application/json")];
    let riley = [("Cookie", member), (CHANGE_HEADER, "riley-page"), ("Content-Type", "application/json")];
    let set = r#"{"SaveFieldSet":{"id":"","name":"Invoice","endings":["pdf"],"fields":[{"id":"","name":"Number","kind":"Text"},{"id":"","name":"Amount","kind":"Number"}]}}"#;
    assert_eq!(ask(port, "POST", "/api/admin", &riley, set.as_bytes()).0, 403, "a member defines no set");
    assert_eq!(ask(port, "POST", "/api/admin", &[("Cookie", session), ("Content-Type", "application/json")], set.as_bytes()).0, 403, "nor anyone without the header");
    assert_eq!(ask(port, "POST", "/api/admin", &admin, set.as_bytes()).0, 200);
    let state_of = |cookie: &str| serde_json::from_slice::<State>(&ask(port, "GET", "/api/state", &[("Cookie", cookie)], b"").2).unwrap();
    let sets = state_of(member).server.field_sets;
    assert_eq!(sets.len(), 1, "members get the sets");
    assert!(state_of("").server.field_sets.is_empty(), "nobody else");
    let s = &sets[0];
    let (number, amount) = (&s.fields[0].id, &s.fields[1].id);
    assert_eq!(ask(port, "POST", "/api/admin", &riley, format!(r#"{{"RemoveFieldSet":{{"id":"{}"}}}}"#, s.id).as_bytes()).0, 403);
    let op = |h: &[(&str, &str)], field: &str, value: &str| {
        let body = format!(r#"{{"root":"{home}","op":{{"Fields":{{"path":"/Bill.pdf","set":"{}","values":{{"{field}":"{value}"}}}}}}}}"#, s.id);
        ask(port, "POST", "/api/op", h, body.as_bytes()).0
    };
    assert_eq!(ask(port, "POST", "/api/op", &admin, format!(r#"{{"root":"{home}","op":{{"NewNote":{{"dir":"/","name":"Bill.pdf"}}}}}}"#).as_bytes()).0, 200);
    assert_eq!(op(&admin, number, "2026-014"), 200);
    assert_eq!(op(&admin, amount, "a lot"), 400, "a number is a number");
    assert_eq!(op(&riley, number, "1"), 404, "not riley's file");
    let (_, _, body) = ask(port, "GET", &format!("/api/meta?root={home}"), &[("Cookie", session)], b"");
    let meta: Meta = serde_json::from_slice(&body).unwrap();
    assert_eq!(meta.fields["Bill.pdf"][&s.id][number], "2026-014");
    // Saving sharing and thumbnails keeps the sets; removing the set takes its values off the file.
    assert_eq!(ask(port, "POST", "/api/admin", &admin, br#"{"SaveServer":{"sharing":true,"helpers":{},"field_sets":[]}}"#).0, 200);
    assert_eq!(state_of(session).server.field_sets.len(), 1, "the sets stay");
    assert_eq!(ask(port, "POST", "/api/admin", &admin, format!(r#"{{"RemoveFieldSet":{{"id":"{}"}}}}"#, s.id).as_bytes()).0, 200);
    assert!(state_of(session).server.field_sets.is_empty());
    let (_, _, body) = ask(port, "GET", &format!("/api/meta?root={home}"), &[("Cookie", session)], b"");
    let meta: Meta = serde_json::from_slice(&body).unwrap();
    assert!(meta.fields.is_empty(), "{:?}", meta.fields);
}

/// Searching inside files through the whole server (from `the_server_lets_in_only_who_signed_in`): the index
/// thread hears of an upload and a rename by itself; another person, and a key, find nothing in the admin's
/// home; only an admin switches it off or has it built again, and off means nothing found and nothing kept.
fn searching_inside_files(port: u16, root: &std::path::Path, home: &str, session: &str, member: &str) {
    use fileflop_shared::search::{InsideAnswer, SearchInfo};
    let admin = [("Cookie", session), (CHANGE_HEADER, "admin-page"), ("Content-Type", "application/json")];
    let riley = [("Cookie", member), (CHANGE_HEADER, "riley-page"), ("Content-Type", "application/json")];
    let search = |headers: &[(&str, &str)], place: &str, q: &str| {
        let (status, _, body) = ask(port, "GET", &format!("/api/search?root={place}&q={q}"), headers, b"");
        (status, serde_json::from_slice::<InsideAnswer>(&body).unwrap_or_default())
    };
    // Asks until the index has caught up (it works in a thread of its own).
    let found = |headers: &[(&str, &str)], place: &str, q: &str, want: &str| {
        (0..200).any(|_| {
            let (_, a) = search(headers, place, q);
            if a.hits.iter().any(|h| h.entry.path.to_string_lossy() == want) {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
            false
        })
    };
    let (status, _, _) = ask(port, "POST", &format!("/api/upload?root={home}&dir=/&name=moon.txt"), &[("Cookie", session), (CHANGE_HEADER, "admin-page")], b"first line\nthe heliotrope moon\n");
    assert_eq!(status, 200);
    assert!(found(&[("Cookie", session)], home, "heliotrope", "/moon.txt"), "an upload is found inside");
    let (_, a) = search(&[("Cookie", session)], home, "HELIO");
    assert!(a.on && a.hits.len() == 1 && a.hits[0].line == 2 && a.hits[0].text == "the heliotrope moon", "{a:?}");
    // Another person: not their place; nothing in their own.
    assert_eq!(search(&[("Cookie", member)], home, "heliotrope").0, 404);
    let riley_home = serde_json::from_slice::<fileflop_shared::api::State>(&ask(port, "GET", "/api/state", &[("Cookie", member)], b"").2).unwrap().roots.into_iter().find(|r| r.id.starts_with("home-")).unwrap().id;
    let (status, a) = search(&[("Cookie", member)], &riley_home, "heliotrope");
    assert!(status == 200 && a.hits.is_empty());
    // A key of riley's: the same.
    let (status, _, body) = ask(port, "POST", "/api/keys", &riley, br#"{"Make":{"name":"script","change":false,"last_day":""}}"#);
    assert_eq!(status, 200);
    let key = serde_json::from_slice::<fileflop_shared::api::KeyAnswer>(&body).unwrap().made.unwrap();
    let bearer = format!("Bearer {key}");
    assert_eq!(search(&[("Authorization", bearer.as_str())], home, "heliotrope").0, 404);
    assert_eq!(search(&[("Authorization", bearer.as_str())], &riley_home, "heliotrope").0, 200);
    assert_ne!(ask(port, "GET", "/api/search/state", &[("Authorization", bearer.as_str())], b"").0, 200, "a key never sees the control panel's page");
    // A rename is followed.
    let rename = format!(r#"{{"root":"{home}","op":{{"Rename":{{"path":"/moon.txt","name":"sun.txt"}}}}}}"#);
    assert_eq!(ask(port, "POST", "/api/op", &admin, rename.as_bytes()).0, 200);
    assert!(found(&[("Cookie", session)], home, "heliotrope", "/sun.txt"), "found under its new name");
    // The control panel's page and its changes: admins only.
    assert_eq!(ask(port, "GET", "/api/search/state", &[("Cookie", member)], b"").0, 403);
    assert_eq!(ask(port, "GET", "/api/encryption", &[("Cookie", member)], b"").0, 403);
    for op in [r#"{"SetSearch":{"on":false}}"#, r#""RebuildSearch""#, r#"{"Encryption":"Check"}"#, r#"{"Encryption":{"Decrypt":{"place":"own"}}}"#] {
        assert_eq!(ask(port, "POST", "/api/admin", &riley, op.as_bytes()).0, 403, "{op}");
    }
    let (status, _, body) = ask(port, "GET", "/api/search/state", &[("Cookie", session)], b"");
    assert_eq!(status, 200);
    let info: SearchInfo = serde_json::from_slice(&body).unwrap();
    assert!(info.on && info.files >= 1 && info.disk_bytes > 0, "{info:?}");
    assert!(!String::from_utf8_lossy(&body).contains("heliotrope"), "no text of files on the page");
    assert_eq!(ask(port, "POST", "/api/admin", &admin, br#""RebuildSearch""#).0, 200);
    assert!(found(&[("Cookie", session)], home, "heliotrope", "/sun.txt"), "built again");
    // Off: nothing found, the index removed; and on again.
    assert_eq!(ask(port, "POST", "/api/admin", &admin, br#"{"SetSearch":{"on":false}}"#).0, 200);
    let (status, a) = search(&[("Cookie", session)], home, "heliotrope");
    assert!(status == 200 && !a.on && a.hits.is_empty());
    let index = root.join("data/index");
    assert!((0..200).any(|_| {
        std::thread::sleep(std::time::Duration::from_millis(50));
        !index.exists()
    }), "switched off, the index is removed");
    assert_eq!(ask(port, "POST", "/api/admin", &admin, br#"{"SetSearch":{"on":true}}"#).0, 200);
    assert!(found(&[("Cookie", session)], home, "heliotrope", "/sun.txt"), "on again");
    let log = String::from_utf8_lossy(&ask(port, "GET", "/api/log", &[("Cookie", session)], b"").2).to_string();
    assert!(log.contains("Switched full-text search off") && !log.contains("heliotrope"), "{log}");
}

/// A zip written as it goes (no going back in what was written): folders with subfolders, the same
/// rules as a zip file made in a folder, and with a password every file is AES-256 encrypted: it opens
/// with the password and not without.
#[test]
fn a_streamed_zip_holds_the_right_files_and_a_password_locks_them() {
    let d = scratch("stream-zip");
    let place = d.join("place");
    std::fs::create_dir_all(place.join("Photos/2026/June")).unwrap();
    std::fs::create_dir_all(place.join("Photos/.fileflop")).unwrap();
    std::fs::write(place.join("Photos/.fileflop/meta.json"), b"{}").unwrap();
    std::fs::write(place.join("Photos/a.txt"), b"A").unwrap();
    std::fs::write(place.join("Photos/2026/b.txt"), b"a longer text, more than twenty bytes long").unwrap();
    std::fs::write(place.join("Photos/2026/June/c.bin"), vec![7u8; 300_000]).unwrap();
    std::fs::write(place.join("a.txt"), b"TOP").unwrap();
    std::fs::create_dir_all(d.join("other")).unwrap();
    std::fs::write(d.join("other/a.txt"), b"OTHER").unwrap();
    std::fs::write(d.join("outside.txt"), b"OUTSIDE").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(d.join("outside.txt"), place.join("Photos/out.txt")).unwrap();
    let place = place.canonicalize().unwrap();
    let items = [
        ops::ZipItem { path: place.join("Photos"), within: place.clone(), hidden: true },
        ops::ZipItem { path: place.join("a.txt"), within: place.clone(), hidden: true },
        ops::ZipItem { path: d.join("other/a.txt"), within: d.join("other"), hidden: true },
    ];
    // (A Vec can't go back; the writer only ever adds to it.)
    let plain = ops::zip_stream(&items, Vec::new(), None).unwrap();
    let got = zip_contents(&plain);
    let names: Vec<&str> = got.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, ["Photos/", "Photos/2026/", "Photos/2026/June/", "Photos/2026/June/c.bin", "Photos/2026/b.txt", "Photos/a.txt", "a.txt", "a (2).txt"]);
    assert_eq!(got[3].1, vec![7u8; 300_000]);
    assert_eq!(got[6].1, b"TOP");
    assert_eq!(got[7].1, b"OTHER");

    let locked = ops::zip_stream(&items, Vec::new(), Some("correct horse battery")).unwrap();
    std::fs::write(d.join("locked.zip"), &locked).unwrap();
    assert!(!locked.windows(7).any(|w| w == b"OUTSIDE"));
    assert!(!locked.windows(42).any(|w| w == b"a longer text, more than twenty bytes long"), "the files are not in it as they are");
    let mut za = zip::ZipArchive::new(std::io::Cursor::new(locked.clone())).unwrap();
    for i in 0..za.len() {
        let is_dir = za.by_index_raw(i).unwrap().is_dir();
        if is_dir {
            continue;
        }
        assert!(za.by_index(i).is_err(), "no file opens without the password");
        assert!(za.by_index_decrypt(i, b"wrong password").is_err(), "nor with a wrong one");
        let mut f = za.by_index_decrypt(i, b"correct horse battery").unwrap();
        let mut bytes = Vec::new();
        f.read_to_end(&mut bytes).unwrap();
        let name = f.name().unwrap().to_string();
        let want = got.iter().find(|(n, _)| *n == name).unwrap();
        assert_eq!(bytes, want.1, "{name}");
    }
}
