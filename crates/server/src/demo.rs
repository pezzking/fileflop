//! Sample files: a small home folder made from nothing, so Fileflop has something to show the
//! first time (when the person asks for it) and in a `--screenshot` picture. All of it is drawn
//! or written here; nothing is copied from anywhere.

use crate::model;
use crate::store::{Link, Meta};
use std::path::Path;

fn hash(x: i32, y: i32, seed: u32) -> f32 {
    let mut h = (x as u32).wrapping_mul(374761393) ^ (y as u32).wrapping_mul(668265263) ^ seed.wrapping_mul(2246822519);
    h = (h ^ (h >> 13)).wrapping_mul(1274126177);
    ((h ^ (h >> 16)) & 0xffff) as f32 / 65535.0
}

fn lerp(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    let t = t.clamp(0.0, 1.0);
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}

fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn paint(w: u32, h: u32, f: impl Fn(f32, f32, i32, i32) -> [f32; 3]) -> image::RgbImage {
    image::RgbImage::from_fn(w, h, |x, y| {
        let c = f(x as f32 / w as f32, y as f32 / h as f32, x as i32, y as i32);
        image::Rgb([(c[0].clamp(0.0, 1.0) * 255.0) as u8, (c[1].clamp(0.0, 1.0) * 255.0) as u8, (c[2].clamp(0.0, 1.0) * 255.0) as u8])
    })
}

/// A ridge line: several waves on top of each other.
fn ridge(u: f32, seed: f32, rough: f32) -> f32 {
    (u * 5.0 + seed).sin() * 0.5 + (u * 11.0 + seed * 2.3).sin() * 0.25 * rough + (u * 23.0 + seed * 4.1).sin() * 0.12 * rough + (u * 47.0 + seed * 7.7).sin() * 0.05 * rough
}

fn sunset(u: f32, v: f32, _x: i32, _y: i32) -> [f32; 3] {
    let mut c = lerp([0.16, 0.10, 0.36], [0.98, 0.52, 0.28], smooth(0.0, 0.62, v));
    c = lerp(c, [1.0, 0.80, 0.45], smooth(0.45, 0.66, v) * 0.7);
    let d = ((u - 0.66).powi(2) * 2.2 + (v - 0.52).powi(2)).sqrt();
    c = lerp(c, [1.0, 0.95, 0.75], (1.0 - d / 0.3).clamp(0.0, 1.0).powi(2) * 0.6);
    if d < 0.062 {
        c = [1.0, 0.96, 0.82];
    }
    for (i, (base, col)) in [(0.60, [0.42, 0.24, 0.42]), (0.68, [0.30, 0.16, 0.36]), (0.77, [0.19, 0.10, 0.27]), (0.87, [0.10, 0.06, 0.17])].iter().enumerate() {
        let line = base + ridge(u, i as f32 * 3.1 + 1.0, 1.0) * 0.05;
        if v > line {
            c = lerp(*col, [col[0] * 0.8, col[1] * 0.8, col[2] * 0.8], (v - line) * 4.0);
        }
    }
    c
}

fn sea(u: f32, v: f32, x: i32, y: i32) -> [f32; 3] {
    if v < 0.46 {
        let mut c = lerp([0.36, 0.62, 0.93], [0.86, 0.93, 0.98], smooth(0.0, 0.46, v));
        // Soft clouds.
        let cloud = ((u * 9.0).sin() * (v * 31.0 + u * 4.0).sin() + (u * 21.0 + 1.3).sin() * 0.5).max(0.0) * smooth(0.05, 0.3, v) * (1.0 - smooth(0.3, 0.46, v));
        c = lerp(c, [1.0, 1.0, 1.0], cloud * 0.5);
        c
    } else {
        let depth = (v - 0.46) / 0.54;
        let mut c = lerp([0.20, 0.62, 0.78], [0.03, 0.22, 0.44], depth.powf(0.7));
        let wave = ((v * 140.0 / (0.3 + depth) + (u * 18.0).sin() * 1.5).sin() * 0.5 + 0.5).powi(6);
        c = lerp(c, [0.85, 0.97, 1.0], wave * 0.20 * (1.0 - depth * 0.6));
        let glitter = hash(x / 3, y / 2, 5);
        if glitter > 0.985 && (u - 0.5).abs() < 0.12 + depth * 0.1 {
            c = lerp(c, [1.0, 1.0, 0.95], 0.7);
        }
        c
    }
}

fn aurora(u: f32, v: f32, x: i32, y: i32) -> [f32; 3] {
    let mut c = lerp([0.01, 0.02, 0.08], [0.04, 0.09, 0.19], v);
    if hash(x, y, 11) > 0.9972 {
        let s = 0.5 + hash(x, y, 12) * 0.5;
        c = [s, s, s];
    }
    for (k, (col, off)) in [([0.15, 0.95, 0.55], 0.0f32), ([0.35, 0.55, 1.0], 1.7), ([0.75, 0.3, 0.95], 3.1)].iter().enumerate() {
        let center = 0.34 + k as f32 * 0.07 + (u * 4.2 + off).sin() * 0.09 + (u * 9.5 + off * 2.0).sin() * 0.03;
        let band = (1.0 - ((v - center) / 0.2).abs()).clamp(0.0, 1.0);
        let rays = 0.55 + 0.45 * (u * 85.0 + (v * 6.0).sin() * 2.0 + off).sin();
        let fall = if v > center { 1.0 - smooth(center, center + 0.2, v) } else { 1.0 };
        c = lerp(c, *col, band * band * rays * fall * 0.62);
    }
    let line = 0.85 + ridge(u, 4.0, 1.4) * 0.035;
    if v > line {
        c = [0.01, 0.015, 0.035];
    }
    c
}

fn dunes(u: f32, v: f32, x: i32, y: i32) -> [f32; 3] {
    let mut c = lerp([0.52, 0.76, 0.95], [0.97, 0.90, 0.78], smooth(0.0, 0.5, v));
    for (i, (base, light, dark)) in [(0.46, [0.95, 0.74, 0.50], [0.80, 0.54, 0.34]), (0.60, [0.93, 0.66, 0.40], [0.72, 0.44, 0.26]), (0.76, [0.88, 0.57, 0.31], [0.60, 0.34, 0.19])].iter().enumerate() {
        let line = base + ridge(u, i as f32 * 2.2 + 0.4, 0.35) * 0.07;
        if v > line {
            let slope = (ridge(u + 0.01, i as f32 * 2.2 + 0.4, 0.35) - ridge(u, i as f32 * 2.2 + 0.4, 0.35)) * 60.0;
            c = lerp(*light, *dark, smooth(-0.5, 0.5, slope) * 0.8 + (v - line) * 1.2);
            c = lerp(c, [c[0] * 0.94, c[1] * 0.94, c[2] * 0.94], hash(x, y, 3) * 0.5);
        }
    }
    c
}

fn city(u: f32, v: f32, x: i32, y: i32) -> [f32; 3] {
    let mut c = lerp([0.05, 0.05, 0.16], [0.42, 0.20, 0.42], smooth(0.1, 0.8, v));
    c = lerp(c, [0.98, 0.55, 0.40], smooth(0.62, 0.9, v) * 0.55);
    for layer in 0..3 {
        let cols = 12 + layer * 7;
        let col = (u * cols as f32) as i32;
        let height = 0.22 + hash(col, layer, 21) * (0.42 - layer as f32 * 0.09);
        let top = 1.0 - height - layer as f32 * 0.0 + layer as f32 * 0.12;
        let in_col = (u * cols as f32).fract();
        if v > top && in_col > 0.06 && in_col < 0.94 {
            let shade = 0.10 - layer as f32 * 0.03;
            c = [shade * 0.6, shade * 0.7, shade * 1.3 + 0.02];
            let (wx, wy) = ((in_col * 5.0) as i32, ((v - top) * 60.0) as i32);
            let lit = hash(col * 31 + wx, wy + layer * 97, 23) > 0.62;
            let gap = (in_col * 5.0).fract() > 0.25 && ((v - top) * 60.0).fract() > 0.35;
            if lit && gap {
                c = lerp([1.0, 0.86, 0.50], [0.55, 0.85, 1.0], hash(col, wy, 29));
            }
            let _ = (x, y);
        }
    }
    c
}

fn tiles(u: f32, v: f32, _x: i32, _y: i32) -> [f32; 3] {
    let n = 6.0;
    let (cx, cy) = ((u * n).floor(), (v * n).floor());
    let (fx, fy) = ((u * n).fract() - 0.5, (v * n).fract() - 0.5);
    let pick = hash(cx as i32, cy as i32, 41);
    let palette = [[0.43, 0.25, 0.98], [0.20, 0.46, 1.0], [0.10, 0.84, 0.80], [1.0, 0.76, 0.28], [1.0, 0.42, 0.50], [0.95, 0.96, 0.99]];
    let bg = palette[(pick * 5.99) as usize];
    let fg = palette[((hash(cx as i32, cy as i32, 43) * 5.99) as usize + 1) % 6];
    let shape = (hash(cx as i32, cy as i32, 47) * 3.99) as i32;
    let inside = match shape {
        0 => fx * fx + fy * fy < 0.16,
        1 => fx + fy < 0.0,
        2 => (fx - 0.5).powi(2) + (fy - 0.5).powi(2) < 0.64,
        _ => fx.abs() < 0.22 || fy.abs() < 0.22,
    };
    if inside {
        fg
    } else {
        bg
    }
}

fn save_jpeg(img: &image::RgbImage, path: &Path) {
    if let Ok(mut f) = std::fs::File::create(path) {
        let _ = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut f, 86).encode_image(img);
    }
}

type Tri = [[f32; 3]; 3];

fn quad(out: &mut Vec<Tri>, a: [f32; 3], b: [f32; 3], c: [f32; 3], d: [f32; 3]) {
    out.push([a, b, c]);
    out.push([a, c, d]);
}

/// A shape turned on a lathe: `profile` gives (radius, height) from bottom to top.
fn lathe(profile: &[(f32, f32)], steps: usize) -> Vec<Tri> {
    let mut out = Vec::new();
    let at = |r: f32, z: f32, i: usize| {
        let a = i as f32 / steps as f32 * std::f32::consts::TAU;
        [r * a.cos(), r * a.sin(), z]
    };
    for w in profile.windows(2) {
        for i in 0..steps {
            quad(&mut out, at(w[0].0, w[0].1, i), at(w[0].0, w[0].1, i + 1), at(w[1].0, w[1].1, i + 1), at(w[1].0, w[1].1, i));
        }
    }
    out
}

fn vase() -> Vec<Tri> {
    let mut profile = vec![(0.0, 0.0)];
    for i in 0..=40 {
        let t = i as f32 / 40.0;
        let r = 16.0 + 11.0 * (t * 3.6 - 0.4).sin() - 7.0 * t * t + 4.0 * smooth(0.85, 1.0, t);
        profile.push((r.max(6.0), t * 70.0));
    }
    // The inside wall, so it's hollow.
    for i in (8..=40).rev() {
        let t = i as f32 / 40.0;
        let r = 16.0 + 11.0 * (t * 3.6 - 0.4).sin() - 7.0 * t * t + 4.0 * smooth(0.85, 1.0, t);
        profile.push(((r - 2.4).max(4.0), t * 70.0));
    }
    profile.push((0.0, 14.0));
    lathe(&profile, 72)
}

fn gear() -> Vec<Tri> {
    let teeth = 14;
    let steps = teeth * 8;
    let (thick, hole) = (9.0f32, 7.0f32);
    let outer = |i: usize| {
        let phase = (i % 8) as f32;
        let r = if (2.0..6.0).contains(&phase) { 34.0 } else { 27.0 };
        let a = i as f32 / steps as f32 * std::f32::consts::TAU;
        (r * a.cos(), r * a.sin())
    };
    let inner = |i: usize| {
        let a = i as f32 / steps as f32 * std::f32::consts::TAU;
        (hole * a.cos(), hole * a.sin())
    };
    let mut out = Vec::new();
    for i in 0..steps {
        let (o0, o1, i0, i1) = (outer(i), outer(i + 1), inner(i), inner(i + 1));
        // Top and bottom faces.
        quad(&mut out, [i0.0, i0.1, thick], [o0.0, o0.1, thick], [o1.0, o1.1, thick], [i1.0, i1.1, thick]);
        quad(&mut out, [i0.0, i0.1, 0.0], [i1.0, i1.1, 0.0], [o1.0, o1.1, 0.0], [o0.0, o0.1, 0.0]);
        // The rim and the hole.
        quad(&mut out, [o0.0, o0.1, 0.0], [o1.0, o1.1, 0.0], [o1.0, o1.1, thick], [o0.0, o0.1, thick]);
        quad(&mut out, [i0.0, i0.1, 0.0], [i0.0, i0.1, thick], [i1.0, i1.1, thick], [i1.0, i1.1, 0.0]);
    }
    out
}

/// A one-page PDF with a few lines of text.
fn pdf(lines: &[&str]) -> Vec<u8> {
    let mut content = String::from("BT /F1 22 Tf 64 760 Td 28 TL\n");
    for (i, l) in lines.iter().enumerate() {
        let safe = l.replace('\\', "\\\\").replace('(', "\\(").replace(')', "\\)");
        if i == 1 {
            content.push_str("/F1 12 Tf 18 TL\n");
        }
        content.push_str(&format!("({safe}) Tj T*\n"));
    }
    content.push_str("ET\n");
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>".to_string(),
        format!("<< /Length {} >>\nstream\n{content}endstream", content.len()),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
    ];
    let mut out = String::from("%PDF-1.4\n");
    let mut offsets = Vec::new();
    for (i, o) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.push_str(&format!("{} 0 obj\n{o}\nendobj\n", i + 1));
    }
    let xref = out.len();
    out.push_str(&format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1));
    for o in offsets {
        out.push_str(&format!("{o:010} 00000 n \n"));
    }
    out.push_str(&format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objects.len() + 1));
    out.into_bytes()
}

fn write(path: &Path, text: &str) {
    let _ = std::fs::write(path, text);
}

fn set_age(path: &Path, days: f32) {
    if let Ok(f) = std::fs::File::options().write(true).open(path) {
        let _ = f.set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs_f32(days * 86400.0));
    }
}

/// Fills `home` with the sample files and returns the notes that go with them.
pub fn seed(home: &Path) -> Meta {
    let d = |name: &str| {
        let p = home.join(name);
        let _ = std::fs::create_dir_all(&p);
        p
    };
    let photos = d("Photos");
    let docs = d("Documents");
    let models = d("3D models");
    let site = d("Projects/Website");
    let tool = d("Projects/Sorting tool");
    d("Music");

    let size = (1500, 1000);
    save_jpeg(&paint(size.0, size.1, sunset), &photos.join("Sunset ridge.jpg"));
    save_jpeg(&paint(size.0, size.1, sea), &photos.join("Sea morning.jpg"));
    save_jpeg(&paint(size.0, size.1, aurora), &photos.join("Northern lights.jpg"));
    save_jpeg(&paint(size.0, size.1, dunes), &photos.join("Dunes.jpg"));
    save_jpeg(&paint(1000, 1400, city), &photos.join("City at dusk.jpg"));
    let _ = paint(1000, 1000, tiles).save(photos.join("Tiles pattern.png"));
    save_jpeg(&paint(1500, 1000, |u, v, x, y| sunset(1.0 - u, v, x, y).map(|c| c * 0.9 + 0.05)), &home.join("Cover picture.jpg"));

    write(
        &home.join("Welcome to Fileflop.md"),
        "# Welcome to Fileflop\n\nThis is your home folder. Everything you put here stays on your computer.\n\n## Things to try\n\n- Drop files onto the window to add them.\n- Double-click a picture, a text or a 3D model to look at it.\n- Press the star to keep something close at hand.\n- Make a sharing link and send it to someone on your network.\n- Deleted something by accident? It waits in the trash.\n\nThese sample files are yours to keep or to throw away.\n",
    );
    write(&docs.join("Meeting notes.md"), "# Monday meeting\n\n- New shelves arrive on Thursday\n- Ask Sam about the spring catalogue\n- Photos for the website: pick five\n\n## Next time\n\nBring the budget sheet.\n");
    write(
        &docs.join("Budget 2026.csv"),
        "Month,Income,Rent,Food,Travel,Saved\nJanuary,3200,1100,420,90,610\nFebruary,3200,1100,395,140,585\nMarch,3350,1100,450,60,720\nApril,3350,1100,410,210,640\nMay,3350,1100,430,75,790\nJune,3500,1150,445,320,560\n",
    );
    write(&docs.join("Packing list.txt"), "Passport\nTickets\nCharger\nRain jacket\nBook\nSunglasses\nCamera + spare battery\n");
    let _ = std::fs::write(docs.join("Invoice 0042.pdf"), pdf(&["Invoice 0042", "Sample Studio - 12 Example Street", "", "Website photos (5)            250.00", "Retouching                     80.00", "", "Total                         330.00", "", "Thank you!"]));
    write(
        &site.join("index.html"),
        "<!doctype html>\n<html lang=\"en\">\n  <head>\n    <meta charset=\"utf-8\">\n    <title>My little shop</title>\n    <link rel=\"stylesheet\" href=\"style.css\">\n  </head>\n  <body>\n    <h1>My little shop</h1>\n    <p>Open on weekdays from nine to five.</p>\n  </body>\n</html>\n",
    );
    write(&site.join("style.css"), "body {\n  font-family: system-ui, sans-serif;\n  margin: 4rem auto;\n  max-width: 40rem;\n  color: #1b1f2a;\n}\n\nh1 {\n  color: #4f46e5;\n}\n");
    write(
        &tool.join("main.rs"),
        "use std::fs;\n\n/// Sorts the files of a folder into folders by their kind.\nfn main() {\n    let dir = std::env::args().nth(1).unwrap_or_else(|| \".\".into());\n    for entry in fs::read_dir(&dir).expect(\"a folder\").flatten() {\n        let name = entry.file_name().to_string_lossy().to_string();\n        println!(\"{name}\");\n    }\n}\n",
    );
    write(&tool.join("README.md"), "# Sorting tool\n\nA tiny program that tidies a folder.\n");
    let _ = std::fs::write(models.join("Vase.stl"), crate::stl::write_binary(&vase(), "Fileflop sample: vase"));
    let _ = std::fs::write(models.join("Gear.stl"), crate::stl::write_binary(&gear(), "Fileflop sample: gear"));
    let _ = crate::ops::zip_paths(std::slice::from_ref(&site), &home.join("Projects").join("Website backup.zip"), home);

    for (path, days) in [
        (photos.join("Sunset ridge.jpg"), 2.2),
        (photos.join("Sea morning.jpg"), 9.0),
        (photos.join("Northern lights.jpg"), 31.0),
        (photos.join("Dunes.jpg"), 64.0),
        (photos.join("City at dusk.jpg"), 0.3),
        (photos.join("Tiles pattern.png"), 5.5),
        (docs.join("Meeting notes.md"), 1.1),
        (docs.join("Budget 2026.csv"), 12.0),
        (docs.join("Packing list.txt"), 40.0),
        (docs.join("Invoice 0042.pdf"), 3.4),
        (models.join("Vase.stl"), 7.0),
        (models.join("Gear.stl"), 15.0),
        (home.join("Cover picture.jpg"), 0.1),
        (home.join("Projects").join("Website backup.zip"), 20.0),
    ] {
        set_age(&path, days);
    }

    let mut meta = Meta::default();
    for s in ["Photos/Sunset ridge.jpg", "Documents/Budget 2026.csv", "3D models/Vase.stl", "Welcome to Fileflop.md"] {
        meta.stars.insert(s.to_string());
    }
    meta.tags.insert("Photos/Sunset ridge.jpg".into(), vec!["holiday".into(), "favourite".into()]);
    meta.tags.insert("Documents/Budget 2026.csv".into(), vec!["money".into()]);
    meta.tags.insert("Cover picture.jpg".into(), vec!["website".into()]);
    meta.notes.insert("Documents/Invoice 0042.pdf".into(), "Paid on the 3rd.".into());
    for (path, n) in [("Cover picture.jpg", 4), ("Photos", 5), ("Projects", 3), ("Documents/Budget 2026.csv", 2)] {
        meta.set_rating(path, n);
    }
    meta.links.push(Link { token: crate::share::new_token(), path: "Photos/Sea morning.jpg".into(), created: model::now() - 86400, expires: Some(model::now() + 6 * 86400), downloads: 3, by: String::new() });
    meta.links.push(Link { token: crate::share::new_token(), path: "Projects/Website".into(), created: model::now() - 3 * 86400, expires: None, downloads: 11, by: String::new() });
    // Something in the trash, to show it can come back.
    let old = docs.join("Old draft.txt");
    write(&old, "A first try that wasn't needed after all.\n");
    let _ = crate::ops::trash(home, &mut meta, &old);
    crate::collections::seed(
        home,
        &[
            ("Website", &["Cover picture.jpg", "Photos/City at dusk.jpg", "Photos/Sunset ridge.jpg", "Projects/Website", "Documents/Invoice 0042.pdf"]),
            ("Summer trip", &["Photos/Sea morning.jpg", "Photos/Dunes.jpg", "Photos/Northern lights.jpg", "Documents/Packing list.txt"]),
        ],
    );
    if let Err(e) = meta.save(home) {
        eprintln!("fileflop: the notes of the sample files couldn't be written: {e}");
    }
    meta
}
