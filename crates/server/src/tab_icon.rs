//! The browser-tab icon (plan 050): `/favicon.svg` and `/favicon.ico`, open to anyone (the sign-in screen has a tab
//! too), hand out the one an admin chose on Control panel > Branding or `FILEFLOP_TAB_ICON` sets
//! (`control::tab_icon`). Four are drawn here, from one plan of squares on a grid of 16 (`assets/brand/tab/`, made
//! by the ignored test `draw_the_tab_icons`); "folder" is the icon Fileflop had before (`assets/brand/favicon.*`);
//! "logo" is the stored logo picture as it is kept (a PNG Fileflop made), never anything else.

use crate::http::{respond, App};
use crate::share::header;
use std::borrow::Cow;
use tiny_http::{Request, Response};

/// The SVG and the ICO of a drawn icon, or of the earlier one.
fn built_in(choice: &str) -> (&'static [u8], &'static [u8]) {
    match choice {
        "dark" => (include_bytes!("../../../assets/brand/tab/dark.svg"), include_bytes!("../../../assets/brand/tab/dark.ico")),
        "white" => (include_bytes!("../../../assets/brand/tab/white.svg"), include_bytes!("../../../assets/brand/tab/white.ico")),
        "plain" => (include_bytes!("../../../assets/brand/tab/plain.svg"), include_bytes!("../../../assets/brand/tab/plain.ico")),
        "folder" => (include_bytes!("../../../assets/brand/favicon.svg"), include_bytes!("../../../assets/brand/favicon.ico")),
        _ => (include_bytes!("../../../assets/brand/tab/orange.svg"), include_bytes!("../../../assets/brand/tab/orange.ico")),
    }
}

/// What a tab icon address hands out now: its bytes, their type, and the mark of the choice (the ETag).
fn chosen(app: &App, svg: bool) -> (Cow<'static, [u8]>, &'static str, String) {
    let choice = crate::control::tab_icon(app);
    if choice == "logo" {
        let picture = app.settings.lock().unwrap().picture;
        // (A logo that can't be read any more: the orange tile, as when there is none.)
        if let Ok(png) = std::fs::read(crate::control::picture_path()) {
            return (Cow::Owned(png), "image/png", format!("logo-{picture}"));
        }
        return pick("orange", svg);
    }
    pick(choice, svg)
}

fn pick(choice: &str, svg: bool) -> (Cow<'static, [u8]>, &'static str, String) {
    let (s, i) = built_in(choice);
    if svg {
        (Cow::Borrowed(s), "image/svg+xml", choice.to_string())
    } else {
        (Cow::Borrowed(i), "image/x-icon", choice.to_string())
    }
}

/// `GET /favicon.svg` and `/favicon.ico`, for anyone: kept by the browser for five minutes, then asked again with
/// the mark of the choice. (The page also names the choice in the address, so a change shows at once.)
pub fn serve(req: Request, app: &App) {
    let svg = req.url().split('?').next() == Some("/favicon.svg");
    let (bytes, kind, mark) = chosen(app, svg);
    let tag = format!("\"tab-{mark}\"");
    let known = req.headers().iter().filter(|h| h.field.equiv("If-None-Match")).any(|h| h.value.as_str().split(',').any(|t| t.trim().trim_start_matches("W/") == tag));
    if known {
        return respond(req, Response::from_data(Vec::new()).with_status_code(304).with_header(header("ETag", &tag)).with_header(header("Cache-Control", "max-age=300")));
    }
    let r = Response::from_data(bytes.into_owned()).with_header(header("Content-Type", kind)).with_header(header("Cache-Control", "max-age=300")).with_header(header("ETag", &tag));
    respond(req, r);
}

#[cfg(test)]
pub(crate) mod drawing {
    //! The four drawn icons: a tile (or none) and a bold F made of three squares, on a grid of 16 so that at 16,
    //! 32 and 48 pixels every edge of the F falls on a whole pixel; only the tile's corners are soft.

    use image::codecs::ico::{IcoEncoder, IcoFrame};
    use image::{ExtendedColorType, ImageEncoder, RgbaImage};

    /// The grid the icons are planned on.
    const GRID: f32 = 16.0;

    pub struct Design {
        pub name: &'static str,
        /// The tile's colour at its top and at its foot (the same: one colour); None: no tile.
        tile: Option<([u8; 3], [u8; 3])>,
        /// A line just inside the tile's edge, so a white tile shows on a white tab.
        ring: Option<[u8; 3]>,
        letter: [u8; 3],
        /// The F's squares: left, top, right, bottom.
        squares: [(f32, f32, f32, f32); 3],
    }

    /// The tile's corner radius, on the grid.
    const RADIUS: f32 = 3.5;
    /// The F on a tile: the stem 3 wide, the top bar 3 high, the middle bar 3 high, 2 apart; a little right of
    /// the middle and a little low, where an F looks centred.
    const ON_TILE: [(f32, f32, f32, f32); 3] = [(5.0, 3.0, 8.0, 14.0), (5.0, 3.0, 12.0, 6.0), (5.0, 8.0, 11.0, 11.0)];

    pub const DESIGNS: [Design; 4] = [
        Design { name: "orange", tile: Some(([0xFF, 0x96, 0x08], [0xEB, 0x62, 0x00])), ring: None, letter: [0xFF, 0xFF, 0xFF], squares: ON_TILE },
        Design { name: "dark", tile: Some(([0x24, 0x25, 0x35], [0x15, 0x16, 0x22])), ring: None, letter: [0xFF, 0x96, 0x08], squares: ON_TILE },
        Design { name: "white", tile: Some(([0xFF, 0xFF, 0xFF], [0xF4, 0xF5, 0xF8])), ring: Some([0xC9, 0xCC, 0xD6]), letter: [0xF2, 0x78, 0x00], squares: ON_TILE },
        // Without a tile the F fills the square: stem 4 wide, bars 4 high.
        Design { name: "plain", tile: None, ring: None, letter: [0xF5, 0x82, 0x00], squares: [(3.0, 1.0, 7.0, 15.0), (3.0, 1.0, 14.0, 5.0), (3.0, 8.0, 12.0, 12.0)] },
    ];

    fn hex(c: [u8; 3]) -> String {
        format!("#{:02X}{:02X}{:02X}", c[0], c[1], c[2])
    }

    fn num(v: f32) -> String {
        format!("{v}")
    }

    impl Design {
        /// The icon as SVG: the tile, its line, and the F as one path (so no seam shows where squares meet).
        pub fn svg(&self) -> String {
            let mut s = String::from(r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 16 16">"#);
            if let Some((top, foot)) = self.tile {
                if top == foot {
                    s += &format!(r#"<rect width="16" height="16" rx="{}" fill="{}"/>"#, num(RADIUS), hex(top));
                } else {
                    s += &format!(r#"<defs><linearGradient id="t" x2="0" y2="1"><stop stop-color="{}"/><stop offset="1" stop-color="{}"/></linearGradient></defs>"#, hex(top), hex(foot));
                    s += &format!(r#"<rect width="16" height="16" rx="{}" fill="url(#t)"/>"#, num(RADIUS));
                }
            }
            if let Some(ring) = self.ring {
                s += &format!(r#"<rect x=".5" y=".5" width="15" height="15" rx="{}" fill="none" stroke="{}"/>"#, num(RADIUS - 0.5), hex(ring));
            }
            let d: Vec<String> = self.squares.iter().map(|(l, t, r, b)| format!("M{} {}H{}V{}H{}Z", num(*l), num(*t), num(*r), num(*b), num(*l))).collect();
            s += &format!(r#"<path fill="{}" d="{}"/>"#, hex(self.letter), d.join(""));
            s += "</svg>\n";
            s
        }

        /// The colour at a point of the grid, None where it is see-through.
        fn at(&self, x: f32, y: f32) -> Option<[f32; 3]> {
            let f = |c: [u8; 3]| c.map(|v| v as f32);
            if self.squares.iter().any(|(l, t, r, b)| x >= *l && x < *r && y >= *t && y < *b) {
                return Some(f(self.letter));
            }
            let (top, foot) = self.tile?;
            if !inside(x, y, 0.0, RADIUS) {
                return None;
            }
            if let Some(ring) = self.ring {
                if !inside(x, y, 1.0, RADIUS - 1.0) {
                    return Some(f(ring));
                }
            }
            let k = y / GRID;
            Some([0, 1, 2].map(|i| top[i] as f32 + (foot[i] as f32 - top[i] as f32) * k))
        }

        /// The icon at `size` pixels: each pixel the average of 16 by 16 points in it.
        pub fn pixels(&self, size: u32) -> RgbaImage {
            const N: u32 = 16;
            let step = GRID / size as f32;
            RgbaImage::from_fn(size, size, |px, py| {
                let (mut sum, mut cover) = ([0.0f32; 3], 0.0f32);
                for sy in 0..N {
                    for sx in 0..N {
                        let x = (px as f32 + (sx as f32 + 0.5) / N as f32) * step;
                        let y = (py as f32 + (sy as f32 + 0.5) / N as f32) * step;
                        if let Some(c) = self.at(x, y) {
                            cover += 1.0;
                            (0..3).for_each(|i| sum[i] += c[i]);
                        }
                    }
                }
                if cover == 0.0 {
                    return image::Rgba([0, 0, 0, 0]);
                }
                let c = sum.map(|v| (v / cover).round() as u8);
                image::Rgba([c[0], c[1], c[2], (cover / (N * N) as f32 * 255.0).round() as u8])
            })
        }

        /// The ICO: 16, 32 and 48 pixels, each a PNG.
        pub fn ico(&self) -> Vec<u8> {
            let frames: Vec<IcoFrame> = [16, 32, 48].iter().map(|s| IcoFrame::as_png(self.pixels(*s).as_raw(), *s, *s, ExtendedColorType::Rgba8).unwrap()).collect();
            let mut out = Vec::new();
            IcoEncoder::new(&mut out).encode_images(&frames).unwrap();
            out
        }
    }

    /// Whether a point is inside the tile (0 to 16, rounded by `r`) made smaller by `inset` on every side.
    fn inside(x: f32, y: f32, inset: f32, r: f32) -> bool {
        let (lo, hi) = (inset + r, GRID - inset - r);
        let (dx, dy) = (x - x.clamp(lo, hi), y - y.clamp(lo, hi));
        x >= inset && x <= GRID - inset && y >= inset && y <= GRID - inset && dx * dx + dy * dy <= r * r
    }

    pub fn png(img: &RgbaImage) -> Vec<u8> {
        let mut out = Vec::new();
        image::codecs::png::PngEncoder::new(&mut out).write_image(img.as_raw(), img.width(), img.height(), ExtendedColorType::Rgba8).unwrap();
        out
    }

    /// The picture the control panel shows of each choice (64 pixels, drawn at 32 points): the drawn ones, and
    /// the earlier icon from its largest size in its ICO.
    pub fn panel_pngs() -> Vec<(String, Vec<u8>)> {
        let mut out: Vec<(String, Vec<u8>)> = DESIGNS.iter().map(|d| (format!("{}-64.png", d.name), png(&d.pixels(64)))).collect();
        let folder = image::load_from_memory_with_format(include_bytes!("../../../assets/brand/favicon.ico"), image::ImageFormat::Ico).unwrap();
        // (A filter of plain arithmetic, so the picture is the same on every computer.)
        let folder = folder.resize_exact(64, 64, image::imageops::FilterType::Triangle).to_rgba8();
        out.push(("folder-64.png".into(), png(&folder)));
        out
    }

    /// Every file of `assets/brand/tab/` as it is drawn now.
    pub fn all_files() -> Vec<(String, Vec<u8>)> {
        let mut out = Vec::new();
        for d in &DESIGNS {
            out.push((format!("{}.svg", d.name), d.svg().into_bytes()));
            out.push((format!("{}.ico", d.name), d.ico()));
        }
        out.extend(panel_pngs());
        out
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::drawing::*;
    use crate::tests::ask;
    use fileflop_shared::api::{AdminOp, CHANGE_HEADER};
    use std::path::PathBuf;

    /// From the whole-server test, signed in as the admin (`session`) and as riley, a member (`member`): the tab
    /// icon is handed out to anyone at both addresses, as chosen, and only an admin chooses.
    pub(crate) fn the_tab_icon_holds(port: u16, session: &str, member: &str) {
        let admin = [("Cookie", session), (CHANGE_HEADER, "admin-page"), ("Content-Type", "application/json")];
        let riley = [("Cookie", member), (CHANGE_HEADER, "riley-page"), ("Content-Type", "application/json")];
        let choose = |icon: &str, who: &[(&str, &str)]| ask(port, "POST", "/api/admin", who, serde_json::to_string(&AdminOp::SetTabIcon { icon: icon.into() }).unwrap().as_bytes()).0;
        let header = |head: &str, name: &str| head.lines().find_map(|l| l.split_once(':').filter(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.trim().to_string())).unwrap_or_default();
        let looks = || serde_json::from_slice::<fileflop_shared::api::State>(&ask(port, "GET", "/api/state", &[], b"").2).unwrap().looks;
        let file = |name: &str| std::fs::read(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/brand").join(name)).unwrap();
        // Both addresses, without signing in (and with a mark of the choice in the address, which changes nothing).
        let served = |choice: &str, svg: (&str, Vec<u8>), ico: (&str, Vec<u8>)| {
            for (path, (kind, bytes)) in [("/favicon.svg", svg), ("/favicon.ico?v=x", ico)] {
                let (status, head, body) = ask(port, "GET", path, &[], b"");
                assert_eq!((status, header(&head, "Content-Type").as_str()), (200, kind), "{choice} at {path}");
                assert!(body == bytes, "{choice} at {path}: another picture");
                assert_eq!(header(&head, "Cache-Control"), "max-age=300");
                let tag = header(&head, "ETag");
                assert!(tag.contains(choice), "{choice}: {tag}");
                let (status, _, body) = ask(port, "GET", path, &[("If-None-Match", &tag)], b"");
                assert_eq!((status, body.len()), (304, 0), "{choice} at {path}: still the same");
            }
            assert_eq!(looks().tab_icon, choice);
        };
        let built_in = |choice: &str| {
            let (svg, ico) = if choice == "folder" { ("favicon.svg".to_string(), "favicon.ico".to_string()) } else { (format!("tab/{choice}.svg"), format!("tab/{choice}.ico")) };
            served(choice, ("image/svg+xml", file(&svg)), ("image/x-icon", file(&ico)));
        };

        // The orange tile until an admin chooses.
        built_in("orange");
        // Only an admin chooses, only one of the icons, and the logo only while there is one.
        assert_eq!(choose("dark", &riley), 403);
        assert_eq!(choose("pink", &admin), 400);
        assert_eq!(choose("logo", &admin), 400, "no logo yet");
        assert_eq!(looks().tab_icon, "orange");
        for choice in ["dark", "white", "plain", "folder", "orange"] {
            assert_eq!(choose(choice, &admin), 200, "{choice}");
            built_in(choice);
        }
        // The editors' framing page names the choice too.
        assert_eq!(choose("white", &admin), 200);
        let (_, _, edit) = ask(port, "GET", "/edit", &[("Cookie", session)], b"");
        let edit = String::from_utf8_lossy(&edit).to_string();
        assert!(edit.contains(r#"href="/favicon.svg?v=white" type="image/svg+xml""#) && edit.contains(r#"href="/favicon.ico?v=white""#), "{edit}");

        // The logo: the stored picture as it is kept, a PNG at both addresses.
        let mut png = Vec::new();
        image::RgbaImage::from_pixel(20, 20, image::Rgba([10, 120, 200, 255])).write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
        assert_eq!(ask(port, "POST", "/api/admin", &admin, serde_json::to_string(&AdminOp::SetPicture { bytes: png }).unwrap().as_bytes()).0, 200);
        assert_eq!(looks().tab_icon, "white", "a logo alone changes nothing");
        assert_eq!(choose("logo", &admin), 200);
        let kept = ask(port, "GET", fileflop_shared::api::PICTURE_ROUTE, &[], b"").2;
        assert!(kept.starts_with(b"\x89PNG"));
        let picture = looks().picture;
        served("logo", ("image/png", kept.clone()), ("image/png", kept));
        assert_eq!(looks().tab_icon_mark(), format!("logo-{picture}"));
        let (_, _, edit) = ask(port, "GET", "/edit", &[("Cookie", session)], b"");
        assert!(String::from_utf8_lossy(&edit).contains(&format!(r#"href="/favicon.svg?v=logo-{picture}" type="image/png""#)));
        // The logo removed: the orange tile again.
        assert_eq!(ask(port, "POST", "/api/admin", &admin, br#""RemovePicture""#).0, 200);
        built_in("orange");
        assert_eq!(choose("orange", &admin), 200);
    }

    fn tab_dir() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/brand/tab")
    }

    /// Draws `assets/brand/tab/` anew after the plan above changed (`cargo test --offline -p fileflop-server
    /// draw_the_tab_icons -- --ignored`). With `FILEFLOP_TAB_PREVIEW=<folder>` also each icon at 16 and 32
    /// pixels made eight times bigger, pixel by pixel, on a light and a dark tab, to look at.
    #[test]
    #[ignore]
    fn draw_the_tab_icons() {
        for (name, bytes) in all_files() {
            std::fs::write(tab_dir().join(name), bytes).unwrap();
        }
        if let Ok(dir) = std::env::var("FILEFLOP_TAB_PREVIEW") {
            for d in &DESIGNS {
                for size in [16u32, 32] {
                    let icon = d.pixels(size);
                    let scale = 8 * 16 / size;
                    let w = size * scale + 64;
                    let mut sheet = image::RgbaImage::new(w * 2, w);
                    for (i, back) in [[0xF2u8, 0xF2, 0xF2], [0x2B, 0x2B, 0x30]].iter().enumerate() {
                        let x0 = i as u32 * w;
                        for y in 0..w {
                            for x in 0..w {
                                let mut c = *back;
                                if (32..32 + size * scale).contains(&x) && (32..32 + size * scale).contains(&y) {
                                    let p = icon.get_pixel((x - 32) / scale, (y - 32) / scale).0;
                                    let a = p[3] as f32 / 255.0;
                                    c = [0, 1, 2].map(|k| (p[k] as f32 * a + back[k] as f32 * (1.0 - a)).round() as u8);
                                }
                                sheet.put_pixel(x0 + x, y, image::Rgba([c[0], c[1], c[2], 255]));
                            }
                        }
                    }
                    sheet.save(PathBuf::from(&dir).join(format!("{}-{size}-x{scale}.png", d.name))).unwrap();
                }
            }
        }
    }

    /// The files kept in the repository are exactly what the plan draws (else: run `draw_the_tab_icons`).
    #[test]
    fn the_kept_tab_icons_are_the_drawn_ones() {
        for (name, bytes) in all_files() {
            let kept = std::fs::read(tab_dir().join(&name)).unwrap_or_default();
            assert!(kept == bytes, "assets/brand/tab/{name} isn't what is drawn now: run the ignored test draw_the_tab_icons");
        }
    }

    /// Each ICO holds 16, 32 and 48 pixels; at 16 the F's edges are whole pixels: its stem is fully drawn and
    /// the tile shows between its bars.
    #[test]
    fn each_icon_reads_at_sixteen_pixels() {
        for d in &DESIGNS {
            let ico = image::load_from_memory_with_format(&d.ico(), image::ImageFormat::Ico).unwrap();
            assert_eq!((ico.width(), ico.height()), (48, 48), "{}: the largest is 48", d.name);
            let small = d.pixels(16);
            let letter = small.get_pixel(if d.name == "plain" { 4 } else { 6 }, 9).0;
            let gap = small.get_pixel(9, if d.name == "plain" { 6 } else { 7 }).0;
            assert_eq!(letter[3], 255, "{}: the stem is solid", d.name);
            assert_ne!(letter, gap, "{}: the bars are apart", d.name);
            assert!(d.svg().starts_with("<svg") && d.svg().contains("<path"), "{}", d.name);
        }
        // Without a tile the corners are see-through; with one they are the tile's, softened.
        assert_eq!(DESIGNS[3].pixels(16).get_pixel(15, 15).0[3], 0);
        assert_eq!(DESIGNS[0].pixels(16).get_pixel(8, 15).0[3], 255);
    }
}
