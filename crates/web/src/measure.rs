//! Measuring the page natively (not part of the page): how long a frame of the list takes with many files,
//! and which requests opening a folder, starring a file and coming back to the tab send. Both are ignored
//! tests, run by hand in release mode (the page's own optimisation):
//!
//! ```sh
//! cargo test --release --offline -p fileflop-web --features picture -- --ignored --nocapture measure_frames
//! FILEFLOP_MEASURE_SERVER=http://127.0.0.1:<port> FILEFLOP_MEASURE_PASSWORD=<admin's> \
//!   cargo test --release --offline -p fileflop-web --features picture -- --ignored --nocapture measure_requests
//! ```
//!
//! The second asks a running Fileflop on this computer (scratch data only), signed in as `admin`, whose
//! files hold `/Big` (many files) and some more folders.

use crate::app::{Action, FileflopApp, Place};
use crate::net;
use fileflop_shared::api::{Me, RootInfo, RootKind};
use fileflop_shared::model::{self, Entry};
use std::path::PathBuf;
use std::time::{Duration, Instant};

const SIZE: egui::Vec2 = egui::vec2(1728.0, 963.0);

fn raw(focused: bool) -> egui::RawInput {
    egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, SIZE)), focused, ..Default::default() }
}

/// One frame, drawn and made into triangles as the page does; how many shapes it drew.
fn step(ctx: &egui::Context, app: &mut FileflopApp, focused: bool) -> usize {
    let out = ctx.run_ui(raw(focused), |ui| app.frame(ui));
    let shapes = out.shapes.len();
    let _ = ctx.tessellate(out.shapes, out.pixels_per_point);
    shapes
}

/// `files` files in `/Big` and `folders` folders (20 at the top, the rest inside them, each with one file).
fn made_up(files: usize, folders: usize) -> (Vec<Entry>, Vec<Entry>) {
    let file = |path: String, i: usize| {
        let name = path.rsplit('/').next().unwrap_or_default().to_string();
        Entry { kind: model::kind_of(&name, false), path: PathBuf::from(path), name, is_dir: false, size: 1000 + i as u64 * 37, modified: 1_700_000_000 + i as u64 }
    };
    let dir = |path: String| {
        let name = path.rsplit('/').next().unwrap_or_default().to_string();
        Entry { kind: model::kind_of(&name, true), path: PathBuf::from(path), name, is_dir: true, size: 0, modified: 1_700_000_000 }
    };
    let ends = ["txt", "jpg", "pdf", "md", "png", "rs", "docx", "mp4"];
    let names = |i: usize| match i % 5 {
        0 => format!("Report {i} final"),
        1 => format!("photo_2024-03-{i}"),
        2 => format!("IMG_{i:05}"),
        3 => format!("Notes - week {i}"),
        _ => format!("draft v{i} (copy)"),
    };
    // (Made in a muddled order, as a folder's list comes.)
    let big: Vec<Entry> = (0..files).map(|i| (i * 7919) % files).map(|i| file(format!("/Big/{}.{}", names(i), ends[i % ends.len()]), i)).collect();
    let mut index = vec![dir("/Big".into())];
    index.extend(big.iter().cloned());
    let top = 20.min(folders);
    for t in 0..top {
        index.push(dir(format!("/Tree/Part {t}")));
    }
    for i in 0..folders.saturating_sub(top) {
        let path = format!("/Tree/Part {}/Folder {i}", i % top.max(1));
        index.push(file(format!("{path}/note.txt"), i));
        index.push(dir(path));
    }
    index.push(dir("/Tree".into()));
    (big, index)
}

fn signed_in(ctx: &egui::Context) -> FileflopApp {
    let mut app = FileflopApp::new(ctx);
    app.user = Some(Me { maintainer: false, audit_log: false, id: "u1".into(), name: "admin".into(), display: "Admin".into(), admin: false, has_password: true, linked: false, directory: false });
    app.roots = vec![RootInfo { id: "home".into(), name: "My files".into(), kind: RootKind::Home, writable: true, owner: String::new(), away: String::new() }];
    app
}

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(|a, b| a.total_cmp(b));
    v[v.len() / 2]
}

/// Milliseconds a frame takes (the median of 40, after 10 to warm up).
fn frame_ms(ctx: &egui::Context, app: &mut FileflopApp) -> f64 {
    let mut shapes = 0;
    for _ in 0..10 {
        shapes = step(ctx, app, true);
    }
    assert!(shapes > 100, "the list is drawn ({shapes} shapes)");
    median(
        (0..40)
            .map(|_| {
                let t = Instant::now();
                let _ = step(ctx, app, true);
                t.elapsed().as_secs_f64() * 1000.0
            })
            .collect(),
    )
}

#[test]
#[ignore]
fn measure_frames() {
    for (files, folders) in [(10_000, 1_000), (20_000, 1_000)] {
        let ctx = egui::Context::default();
        let mut app = signed_in(&ctx);
        let (big, index) = made_up(files, folders);
        let t = Instant::now();
        app.measure_take_index(index.clone());
        let index_ms = t.elapsed().as_secs_f64() * 1000.0;
        let t = Instant::now();
        app.measure_take_list(PathBuf::from("/Big"), big.clone());
        let list_ms = t.elapsed().as_secs_f64() * 1000.0;
        app.settings.side = true;
        let plain = frame_ms(&ctx, &mut app);
        app.measure_select_all();
        let t = Instant::now();
        let _ = step(&ctx, &mut app, true);
        let first_all = t.elapsed().as_secs_f64() * 1000.0;
        let all = frame_ms(&ctx, &mut app);
        app.measure_select_none();
        // Every folder of the tree open.
        *app.tree_open = index.iter().filter(|e| e.is_dir).map(|e| e.path.clone()).collect();
        let open = frame_ms(&ctx, &mut app);
        app.settings.side = false;
        let no_side = frame_ms(&ctx, &mut app);
        let shapes = step(&ctx, &mut app, true);
        assert!(app.items.len() == files && shapes > 100);
        // Every column on, with something in each (who made and changed it, when, tags), sorted by when made.
        let s = &mut app.settings;
        (s.col_rating, s.col_created, s.col_made_by, s.col_changed_by, s.col_tags, s.col_ending) = (true, true, true, true, true, true);
        for (i, e) in big.iter().enumerate().filter(|(i, _)| i % 3 == 0) {
            app.meta.tags.insert(e.path.to_string_lossy().trim_start_matches('/').to_string(), vec![format!("tag {}", i % 7), "made-up".into()]);
        }
        app.measure_about();
        let every_column = frame_ms(&ctx, &mut app);
        app.settings.sort_key = model::SortKey::Created;
        let t = Instant::now();
        app.refresh_items();
        let sort_created = t.elapsed().as_secs_f64() * 1000.0;
        println!(
            "{files} files, {} in the index: index arrives {index_ms:.1} ms, list arrives {list_ms:.1} ms; a frame: {plain:.2} ms, all selected {all:.2} ms (the first frame after {first_all:.2} ms), tree all open {open:.2} ms, without the side list {no_side:.2} ms, with every column {every_column:.2} ms (sorted by when made in {sort_created:.1} ms)",
            index.len()
        );
    }
}

/// Frames until nothing is on its way (at most 30 s), then what was asked meanwhile.
fn until_settled(ctx: &egui::Context, app: &mut FileflopApp) -> (Vec<(String, usize)>, Duration) {
    let t = Instant::now();
    let mut frames = 0;
    while t.elapsed() < Duration::from_secs(30) {
        net::run_waiting();
        let _ = step(ctx, app, true);
        frames += 1;
        if frames > 3 && app.settled() && app.measure_quiet() && net::waiting() == 0 {
            break;
        }
    }
    (net::asked(), t.elapsed())
}

fn report(what: &str, asked: &[(String, usize)], took: Duration) {
    let bytes: usize = asked.iter().map(|a| a.1).sum();
    println!("{what}: {} requests, {bytes} bytes, {:.0} ms", asked.len(), took.as_secs_f64() * 1000.0);
    for (url, n) in asked {
        println!("    {n:>9}  {}", url.split('?').next().unwrap_or(url));
    }
}

#[test]
#[ignore]
fn measure_requests() {
    let (Ok(server), Ok(password)) = (std::env::var("FILEFLOP_MEASURE_SERVER"), std::env::var("FILEFLOP_MEASURE_PASSWORD")) else {
        panic!("FILEFLOP_MEASURE_SERVER and FILEFLOP_MEASURE_PASSWORD are needed");
    };
    net::connect(&server).unwrap();
    let body = serde_json::json!({ "name": "admin", "password": password }).to_string();
    let (status, _) = net::fetch_now("POST", "/api/sign-in", net::Body::Json(body)).unwrap();
    assert_eq!(status, 200, "sign-in");
    let ctx = egui::Context::default();
    let mut app = FileflopApp::new(&ctx);
    app.settings.side = true;
    net::asked();
    let (asked, took) = until_settled(&ctx, &mut app);
    report("Start, signed in", &asked, took);

    app.go(Place::Files(PathBuf::from("/Big")));
    let (asked, took) = until_settled(&ctx, &mut app);
    report("Opening /Big", &asked, took);
    assert!(!app.items.is_empty(), "/Big has files");

    let one = app.items.iter().find(|e| !e.is_dir).map(|e| e.path.clone()).unwrap();
    app.measure_act(Action::Star(vec![one.clone()]));
    let (asked, took) = until_settled(&ctx, &mut app);
    report("Starring a file", &asked, took);
    assert!(app.starred(&one));
    app.measure_act(Action::Star(vec![one]));
    until_settled(&ctx, &mut app);

    let _ = step(&ctx, &mut app, false);
    let _ = step(&ctx, &mut app, false);
    net::asked();
    let (asked, took) = until_settled(&ctx, &mut app);
    report("Coming back to the tab", &asked, took);

    // Another program changed something in the folder shown: the server says so.
    app.measure_news(&serde_json::to_string(&fileflop_shared::api::News::Changed { root: String::new(), dirs: vec!["/Big".into()], all: false }).unwrap());
    let (asked, took) = until_settled(&ctx, &mut app);
    report("A change told by the server", &asked, took);

    let last = app.items.iter().rev().find(|e| !e.is_dir).map(|e| e.path.clone()).unwrap();
    app.op(fileflop_shared::api::Op::Trash { paths: vec![last] }, |_, _| {});
    let (asked, took) = until_settled(&ctx, &mut app);
    report("Moving a file to the trash", &asked, took);

    // What is asked a while later, while the side list is shown: the index, once, for what changed.
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(40) {
        net::run_waiting();
        let _ = step(&ctx, &mut app, true);
        std::thread::sleep(Duration::from_millis(50));
    }
    report("The next 40 seconds", &net::asked(), t.elapsed());

    app.go(Place::Photos);
    let (asked, took) = until_settled(&ctx, &mut app);
    report("Opening Photos", &asked, took);
}
