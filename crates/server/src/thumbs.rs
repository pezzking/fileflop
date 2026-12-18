//! Thumbnails and big previews, made on the server and kept in its cache.
//!
//! Pictures and 3D models are drawn by Fileflop itself. Videos, PDFs and office documents need a
//! helper program, the same ones the original's server uses (ffmpeg, LibreOffice, ImageMagick,
//! vips, Ghostscript); on a Mac, Quick Look stands in for any that are missing. An office file that
//! carries a small picture of itself (most OpenDocument files, Apple's Pages, Numbers and Keynote files,
//! Word and PowerPoint files saved with one) is shown by that picture when LibreOffice can't draw it.
//! Which ending takes which way: `fileflop_shared::endings` (plan 042).

use fileflop_shared::model::Kind;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

/// The longest side of a thumbnail, in pixels (sharp on a tile of 180 points on a retina screen).
pub const THUMB_EDGE: u32 = 360;
/// The longest side of a big preview.
pub const PREVIEW_EDGE: u32 = 2200;
/// A helper program that takes longer than this is stopped.
pub const HELPER_TIMEOUT: Duration = Duration::from_secs(20);

#[derive(Clone, Default)]
pub struct Helpers {
    pub vips: Option<PathBuf>,
    pub magick: Option<PathBuf>,
    pub ffmpeg: Option<PathBuf>,
    pub soffice: Option<PathBuf>,
    pub gs: Option<PathBuf>,
    pub quicklook: Option<PathBuf>,
}

fn find(names: &[&str], extra_dirs: &[&str]) -> Option<PathBuf> {
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect()).unwrap_or_default();
    for d in ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin"].iter().chain(extra_dirs) {
        dirs.push(PathBuf::from(d));
    }
    for d in dirs {
        for n in names {
            let p = d.join(n);
            if p.is_file() {
                return Some(p);
            }
            if cfg!(windows) {
                let p = d.join(format!("{n}.exe"));
                if p.is_file() {
                    return Some(p);
                }
            }
        }
    }
    None
}

impl Helpers {
    pub fn detect() -> Helpers {
        Helpers {
            vips: find(&["vipsthumbnail"], &[]),
            magick: find(&["magick"], &[]),
            ffmpeg: find(&["ffmpeg"], &[]),
            soffice: find(&["soffice"], &["/Applications/LibreOffice.app/Contents/MacOS", "/opt/libreoffice/program", "C:\\Program Files\\LibreOffice\\program"]),
            gs: find(&["gs", "gswin64c"], &[]),
            quicklook: if cfg!(target_os = "macos") { find(&["qlmanage"], &[]) } else { None },
        }
    }

    /// (key, what it's called, what it is used for, where it was found). The words say what each one does
    /// today (plan 042): `thumbs::helper_picture` and the search's readers are where it is done.
    pub fn list(&self) -> Vec<(&'static str, &'static str, &'static str, Option<&PathBuf>)> {
        let mut v = vec![
            ("vips", "vips", "Pictures of HEIC, AVIF, SVG, JPEG 2000 and EXR files", self.vips.as_ref()),
            ("magick", "ImageMagick", "Pictures of PSD and camera raw files, and others vips can't read", self.magick.as_ref()),
            ("ffmpeg", "FFmpeg", "A still of each video", self.ffmpeg.as_ref()),
            ("soffice", "LibreOffice", "Pictures of office files, all pages of Apple's, .odp slides for DeckCraft, and the words of old ones for search", self.soffice.as_ref()),
            ("gs", "Ghostscript", "Pictures of PDFs, and their words for search", self.gs.as_ref()),
        ];
        if cfg!(target_os = "macos") {
            v.push(("quicklook", "Quick Look (macOS)", "Pictures of videos, PDFs and office files when nothing else can", self.quicklook.as_ref()));
        }
        v
    }

    /// Keeps only the helpers the person allows.
    pub fn allowed(&self, allow: impl Fn(&str) -> bool) -> Helpers {
        let keep = |key: &str, p: &Option<PathBuf>| if allow(key) { p.clone() } else { None };
        Helpers {
            vips: keep("vips", &self.vips),
            magick: keep("magick", &self.magick),
            ffmpeg: keep("ffmpeg", &self.ffmpeg),
            soffice: keep("soffice", &self.soffice),
            gs: keep("gs", &self.gs),
            quicklook: keep("quicklook", &self.quicklook),
        }
    }
}

/// Runs a helper program quietly; stops it when it takes too long.
fn run(cmd: &mut Command) -> bool {
    run_within(cmd, HELPER_TIMEOUT) == Ran::Done
}

/// How a helper program ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ran {
    Done,
    Failed,
    /// It took longer than it may and was stopped.
    TooLong,
}

/// Runs a helper program quietly (its own arguments, no shell); stops it after `limit`.
pub(crate) fn run_within(cmd: &mut Command, limit: Duration) -> Ran {
    let Ok(mut child) = cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn() else { return Ran::Failed };
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return if status.success() { Ran::Done } else { Ran::Failed },
            Ok(None) if start.elapsed() > limit => {
                let _ = child.kill();
                let _ = child.wait();
                return Ran::TooLong;
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(30)),
            Err(_) => return Ran::Failed,
        }
    }
}

pub(crate) fn scratch_dir() -> PathBuf {
    let mut b = [0u8; 6];
    let _ = getrandom::fill(&mut b);
    let name: String = b.iter().map(|x| format!("{x:02x}")).collect();
    let d = std::env::temp_dir().join(format!("fileflop-work-{name}"));
    let _ = std::fs::create_dir_all(&d);
    d
}

fn first_png(dir: &Path) -> Option<image::DynamicImage> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).filter(|p| p.extension().map(|e| e == "png" || e == "jpg").unwrap_or(false)).collect();
    found.sort();
    image::open(found.first()?).ok()
}

/// What ffmpeg may do with a video: read the file itself and nothing else (no web address, no other file a
/// playlist names), and only as one of the containers of the videos Fileflop shows. A file that holds a
/// playlist or anything else is refused, whatever its name.
const VIDEO_INPUT: [&str; 4] = ["-protocol_whitelist", "file", "-format_whitelist", "mov,mp4,m4a,3gp,3g2,mj2,matroska,webm,avi,asf,flv,mpeg,mpegvideo,mpegts,m4v"];

/// What ImageMagick is told to read: the first page or frame of the file, in the format its ending names
/// ("psd:/…/x.psd[0]"), so it never goes by what the file holds instead (a file named .psd that holds drawing
/// commands is read as a PSD, and fails). An ending that names no single format (.raw) is left to ImageMagick.
fn magick_input(path: &Path) -> std::ffi::OsString {
    let ending = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let format = match ending.as_str() {
        "heic" | "heif" | "avif" | "svg" | "psd" | "cr2" | "nef" | "arw" | "dng" | "jp2" | "exr" | "pdf" => Some(ending.as_str()),
        _ => None,
    };
    let mut input = std::ffi::OsString::new();
    if let Some(f) = format {
        input.push(format!("{f}:"));
    }
    input.push(path.as_os_str());
    input.push("[0]");
    input
}

/// A picture of a file made by a helper program, or nothing when no helper can.
fn helper_picture(path: &Path, kind: Kind, edge: u32, h: &Helpers) -> Option<image::DynamicImage> {
    let dir = scratch_dir();
    let out = dir.join("out.png");
    let size = edge.to_string();
    let mut result = None;
    let done = |r: &Option<image::DynamicImage>| r.is_some();

    match kind {
        Kind::Video => {
            if let Some(ffmpeg) = &h.ffmpeg {
                // A frame one second in; a very short film gives its first frame.
                for at in ["1", "0"] {
                    let scale = format!("scale={edge}:{edge}:force_original_aspect_ratio=decrease");
                    if run(Command::new(ffmpeg).args(["-y", "-loglevel", "error"]).args(VIDEO_INPUT).args(["-ss", at, "-i"]).arg(path).args(["-frames:v", "1", "-vf", &scale]).arg(&out)) {
                        result = image::open(&out).ok();
                    }
                    if done(&result) {
                        break;
                    }
                }
            }
        }
        Kind::Pdf => {
            if let Some(gs) = &h.gs {
                let res = if edge > 800 { "150" } else { "42" };
                let target = format!("-sOutputFile={}", out.display());
                if run(Command::new(gs).args(["-q", "-dSAFER", "-dNOPAUSE", "-dBATCH", "-sDEVICE=png16m", "-dFirstPage=1", "-dLastPage=1", "-dTextAlphaBits=4", "-dGraphicsAlphaBits=4"]).arg(format!("-r{res}")).arg(target).arg(path)) {
                    result = image::open(&out).ok();
                }
            }
            // (ImageMagick reads a PDF only through Ghostscript: not tried when Ghostscript isn't allowed.)
            if !done(&result) && h.gs.is_some() {
                if let Some(magick) = &h.magick {
                    if run(Command::new(magick).arg(magick_input(path)).args(["-background", "white", "-flatten", "-thumbnail", &format!("{size}x{size}")]).arg(&out)) {
                        result = image::open(&out).ok();
                    }
                }
            }
        }
        Kind::Doc | Kind::Sheet | Kind::Slides => {
            // An Apple file's own picture is the first page as its program drew it: taken first. Other office
            // files carry only a small one, if any: LibreOffice draws them better, when it is there.
            let apple = fileflop_shared::endings::of(&path.to_string_lossy()).picture == fileflop_shared::endings::Picture::Apple;
            if apple {
                result = carried_picture(path);
            }
            if !done(&result) {
                if let Some(soffice) = &h.soffice {
                    // LibreOffice draws the first page as a picture.
                    if run(Command::new(soffice).args(["--headless", "--norestore", "--convert-to", "png", "--outdir"]).arg(&dir).arg(path)) {
                        result = first_png(&dir);
                    }
                }
            }
            if !done(&result) && !apple {
                result = carried_picture(path);
            }
        }
        Kind::ImageExtra => {
            if let Some(vips) = &h.vips {
                if run(Command::new(vips).arg(path).args(["-s", &size, "-o"]).arg(&out)) {
                    result = image::open(&out).ok();
                }
            }
            if !done(&result) {
                if let Some(magick) = &h.magick {
                    if run(Command::new(magick).arg(magick_input(path)).args(["-auto-orient", "-thumbnail", &format!("{size}x{size}")]).arg(&out)) {
                        result = image::open(&out).ok();
                    }
                }
            }
        }
        _ => {}
    }
    if !done(&result) {
        if let Some(ql) = &h.quicklook {
            if run(Command::new(ql).args(["-t", "-s", &size, "-o"]).arg(&dir).arg(path)) {
                result = first_png(&dir);
            }
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    result
}

/// The most of a picture an office file carries that is read.
const CARRIED_MOST: u64 = 16 * 1024 * 1024;

/// Where office files keep a picture of themselves, the biggest first: Apple's (today's, then older),
/// OpenDocument's, and Word's or PowerPoint's when saved with one.
const CARRIED: [&str; 6] = ["preview.jpg", "QuickLook/Thumbnail.jpg", "Thumbnails/thumbnail.png", "docProps/thumbnail.jpeg", "docProps/thumbnail.jpg", "docProps/thumbnail.png"];

/// The picture an office file (a zip file) carries of itself, when it does. Read by Fileflop, no helper
/// program; only a JPEG or PNG of a reasonable size.
fn carried_picture(path: &Path) -> Option<image::DynamicImage> {
    use std::io::Read;
    let f = std::fs::File::open(path).ok()?;
    let mut zip = zip::ZipArchive::new(std::io::BufReader::new(f)).ok()?;
    for name in CARRIED {
        let Ok(part) = zip.by_name(name) else { continue };
        if part.size() > CARRIED_MOST {
            continue;
        }
        let mut bytes = Vec::new();
        // (What a part says of its size is not believed: at most so much is unpacked.)
        if part.take(CARRIED_MOST + 1).read_to_end(&mut bytes).is_err() || bytes.len() as u64 > CARRIED_MOST {
            continue;
        }
        let Ok(mut r) = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format() else { continue };
        if !matches!(r.format(), Some(image::ImageFormat::Jpeg | image::ImageFormat::Png)) {
            continue;
        }
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(10_000);
        limits.max_image_height = Some(10_000);
        limits.max_alloc = Some(256 * 1024 * 1024);
        r.limits(limits);
        if let Ok(img) = r.decode() {
            return Some(img);
        }
    }
    None
}

/// How a photo must be turned to stand upright (the camera's note in the file), 1..=8.
fn orientation(path: &Path) -> u32 {
    let Ok((file, _)) = crate::sealed::open_any(path) else { return 1 };
    let mut reader = std::io::BufReader::new(file);
    exif::Reader::new()
        .read_from_container(&mut reader)
        .ok()
        .and_then(|e| e.get_field(exif::Tag::Orientation, exif::In::PRIMARY).and_then(|f| f.value.get_uint(0)))
        .unwrap_or(1)
}

fn upright(img: image::DynamicImage, orientation: u32) -> image::DynamicImage {
    match orientation {
        2 => img.fliph(),
        3 => img.rotate180(),
        4 => img.flipv(),
        5 => img.rotate90().fliph(),
        6 => img.rotate90(),
        7 => img.rotate270().fliph(),
        8 => img.rotate270(),
        _ => img,
    }
}

/// A picture file ready to be read, whether it is sealed or not: its kind from the name people see, or from
/// how it starts.
fn reader(path: &Path) -> Option<image::ImageReader<std::io::BufReader<crate::sealed::AnyFile>>> {
    let (file, _) = crate::sealed::open_any(path).ok()?;
    let mut r = image::ImageReader::new(std::io::BufReader::new(file));
    if let Ok(format) = image::ImageFormat::from_path(fileflop_shared::model::shown_name(path)) {
        r.set_format(format);
    }
    r.with_guessed_format().ok()
}

/// How many pixels wide and high a picture is.
pub fn dimensions(path: &Path) -> Option<(u32, u32)> {
    reader(path)?.into_dimensions().ok()
}

/// The most of a 3D model that is read to draw it.
const MODEL_MOST: u64 = 300 * 1024 * 1024;

/// The picture of a file, at most `edge` pixels on its longest side.
pub fn picture(path: &Path, kind: Kind, edge: u32, helpers: &Helpers) -> Option<image::RgbaImage> {
    let img = match kind {
        Kind::Image => {
            let img = reader(path)?.decode().ok()?;
            upright(img, orientation(path))
        }
        Kind::Model3d => {
            let mesh = fileflop_shared::stl::parse(&crate::sealed::read_any(path, MODEL_MOST).ok()?).ok()?;
            let n = edge.min(900) as usize;
            let px = fileflop_shared::stl::render(&mesh, n, 0.0, 0.0);
            image::DynamicImage::ImageRgba8(image::RgbaImage::from_raw(n as u32, n as u32, px)?)
        }
        _ => {
            // (A helper program can't read a sealed file: it gets a readable copy that goes when it is done.)
            let copy = crate::sealed::plain_copy(path).ok()?;
            helper_picture(&copy.path, kind, edge, helpers)?
        }
    };
    let img = if img.width() > edge || img.height() > edge {
        if edge <= THUMB_EDGE {
            img.thumbnail(edge, edge)
        } else {
            img.resize(edge, edge, image::imageops::FilterType::Triangle)
        }
    } else {
        img
    };
    Some(img.to_rgba8())
}

/// Which kinds can have a thumbnail at all.
pub fn can_thumbnail(kind: Kind, h: &Helpers) -> bool {
    match kind {
        Kind::Image | Kind::Model3d => true,
        Kind::Video => h.ffmpeg.is_some() || h.quicklook.is_some(),
        // (ImageMagick reads PDFs only through Ghostscript.)
        Kind::Pdf => h.gs.is_some() || h.quicklook.is_some(),
        // (Without LibreOffice, an office file that carries a picture of itself still has one.)
        Kind::Doc | Kind::Sheet | Kind::Slides => true,
        Kind::ImageExtra => h.vips.is_some() || h.magick.is_some() || h.quicklook.is_some(),
        _ => false,
    }
}

/// At most this many pictures are made at once (helpers like LibreOffice are heavy).
const AT_ONCE: usize = 3;

/// The turns to make pictures: how many are taken, and the signal when one is given back.
struct Turns {
    running: Mutex<usize>,
    free: Condvar,
}

static TURNS: Turns = Turns { running: Mutex::new(0), free: Condvar::new() };

/// A turn to make a picture; it ends when the returned value is dropped.
struct Turn(&'static Turns);

/// How long a request waits for a turn before it is told to ask again later (it never holds a worker long).
const TURN_WAIT: Duration = Duration::from_secs(2);

impl Turn {
    fn within(turns: &'static Turns, wait: Duration) -> Option<Turn> {
        let until = Instant::now() + wait;
        let mut n = turns.running.lock().unwrap_or_else(|p| p.into_inner());
        while *n >= AT_ONCE {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return None;
            }
            n = turns.free.wait_timeout(n, left).unwrap_or_else(|p| p.into_inner()).0;
        }
        *n += 1;
        Some(Turn(turns))
    }
}

/// Why there is no picture.
#[derive(Debug, PartialEq)]
pub enum NoPicture {
    /// None can be made of this file (or the last try failed, a short while ago).
    Cannot,
    /// The helpers are busy with other pictures: ask again in a moment.
    Busy,
}

/// A picture that couldn't be made is not tried again for this long (the file unchanged).
const FAILED_FOR: Duration = Duration::from_secs(600);
/// Failed pictures remembered at most.
const FAILED_MOST: usize = 10_000;
static FAILED: Mutex<Option<std::collections::HashMap<PathBuf, Instant>>> = Mutex::new(None);

fn failed_lately(key: &Path) -> bool {
    let mut f = FAILED.lock().unwrap_or_else(|p| p.into_inner());
    f.get_or_insert_with(Default::default).get(key).is_some_and(|at| at.elapsed() < FAILED_FOR)
}

fn remember_failed(key: PathBuf) {
    let mut f = FAILED.lock().unwrap_or_else(|p| p.into_inner());
    let m = f.get_or_insert_with(Default::default);
    if m.len() >= FAILED_MOST {
        m.retain(|_, at| at.elapsed() < FAILED_FOR);
        if m.len() >= FAILED_MOST {
            m.clear();
        }
    }
    m.insert(key, Instant::now());
}

impl Drop for Turn {
    fn drop(&mut self) {
        *self.0.running.lock().unwrap_or_else(|p| p.into_inner()) -= 1;
        self.0.free.notify_one();
    }
}

fn fnv(text: &str) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in text.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

/// A picture of a file (PNG or JPEG: see `packed`), at most `edge` pixels on its longest side. Kept in `cache` (when given),
/// under a name made from the file's place, time and size, so a changed file gets a new picture.
/// None can be made: the helpers were busy for a moment (`NoPicture::Busy`), or it can't be (and that is
/// remembered a while, so a file that fails isn't tried again and again).
pub fn small_picture(path: &Path, kind: Kind, edge: u32, helpers: &Helpers, cache: Option<&Path>) -> Result<Vec<u8>, NoPicture> {
    small_picture_with(&TURNS, path, kind, edge, helpers, cache)
}

fn small_picture_with(turns: &'static Turns, path: &Path, kind: Kind, edge: u32, helpers: &Helpers, cache: Option<&Path>) -> Result<Vec<u8>, NoPicture> {
    let md = std::fs::metadata(path).map_err(|_| NoPicture::Cannot)?;
    // (The kept pictures are sealed when the server has a key: sealed.rs, "what Fileflop keeps itself".)
    // No picture of a sealed file is kept by a server that can't seal it.
    let cached = cache.filter(|_| !fileflop_shared::model::is_sealed_name(path) || crate::sealed::own_can_seal()).map(|d| cache_file(d, path, &md, edge));
    if let Some(bytes) = cached.as_ref().and_then(|p| crate::sealed::own_read(p).ok()) {
        return Ok(bytes);
    }
    let tried = cache_file(Path::new(""), path, &md, edge);
    if failed_lately(&tried) {
        return Err(NoPicture::Cannot);
    }
    let img = {
        let _turn = Turn::within(turns, TURN_WAIT).ok_or(NoPicture::Busy)?;
        match picture(path, kind, edge, helpers) {
            Some(img) => img,
            None => {
                remember_failed(tried);
                return Err(NoPicture::Cannot);
            }
        }
    };
    let bytes = packed(img, kind, &fileflop_shared::model::ext_of(&fileflop_shared::model::shown_name(path))).ok_or(NoPicture::Cannot)?;
    if let Some(p) = &cached {
        if let Some(dir) = p.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        // (Written over whatever is there: a picture can always be made again.)
        if let Ok(kept) = crate::sealed::own_bytes(&p.with_extension("none"), &bytes) {
            let _ = std::fs::write(p, kept);
        }
    }
    Ok(bytes)
}

/// How good a JPEG is made: no difference to be seen at these sizes.
const JPEG_QUALITY: u8 = 85;

/// A picture as it goes over the line: a JPEG for photos and videos, ten to thirty times smaller than a PNG.
/// Anything see-through stays a PNG; so does what is smaller that way, as screens, drawings and pages are.
fn packed(img: image::RgbaImage, kind: Kind, ext: &str) -> Option<Vec<u8>> {
    let see_through = img.pixels().any(|p| p.0[3] != 255);
    if see_through {
        let mut out = std::io::Cursor::new(Vec::new());
        return img.write_to(&mut out, image::ImageFormat::Png).ok().map(|()| out.into_inner());
    }
    let img = image::DynamicImage::ImageRgba8(img).into_rgb8();
    let mut jpeg = Vec::new();
    let made = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, JPEG_QUALITY).encode_image(&img).is_ok();
    let photo = kind == Kind::Video || matches!(ext, "jpg" | "jpeg" | "heic" | "heif" | "raw" | "cr2" | "nef" | "arw" | "dng");
    if made && photo {
        return Some(jpeg);
    }
    let mut out = std::io::Cursor::new(Vec::new());
    match img.write_to(&mut out, image::ImageFormat::Png).ok().map(|()| out.into_inner()) {
        Some(p) if !made || p.len() <= jpeg.len() => Some(p),
        _ => made.then_some(jpeg),
    }
}

/// What kind of picture `packed` made, for the browser.
pub fn picture_type(bytes: &[u8]) -> &'static str {
    if bytes.starts_with(&[0xff, 0xd8]) {
        "image/jpeg"
    } else {
        "image/png"
    }
}

/// Where the picture of a file is kept: a name made from its place, time and size.
pub(crate) fn cache_file(cache: &Path, path: &Path, md: &std::fs::Metadata, edge: u32) -> std::path::PathBuf {
    let modified = md.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0);
    cache.join(format!("{:016x}.png", fnv(&format!("v4|{}|{}|{}|{edge}", path.display(), modified, md.len()))))
}

/// The pictures kept of a file, or of the files in a folder (links not followed, at most `FORGET_MOST`
/// looked at), go away: called just before they are deleted for good. So does what LibreOffice made of them
/// (`converted.rs`).
pub fn forget(path: &Path, cache: Option<&Path>) {
    const FORGET_MOST: usize = 100_000;
    let cache = cache.filter(|c| c.is_dir());
    let made = crate::converted::dir().is_dir();
    if cache.is_none() && !made {
        return;
    }
    let mut todo = vec![path.to_path_buf()];
    let mut seen = 0;
    while let Some(p) = todo.pop() {
        seen += 1;
        if seen > FORGET_MOST {
            return;
        }
        let Ok(md) = std::fs::symlink_metadata(&p) else { continue };
        if md.is_dir() {
            if let Ok(rd) = std::fs::read_dir(&p) {
                todo.extend(rd.flatten().map(|e| e.path()));
            }
        } else if md.is_file() {
            for edge in [THUMB_EDGE, PREVIEW_EDGE].into_iter().filter(|_| cache.is_some()) {
                let _ = std::fs::remove_file(cache_file(cache.unwrap_or(Path::new("")), &p, &md, edge));
            }
            if made {
                crate::converted::forget(&p, &md);
            }
        }
    }
}

/// Photo details read from the file: camera, lens settings, when it was taken.
pub fn photo_details(path: &Path) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let Ok((file, _)) = crate::sealed::open_any(path) else { return out };
    let mut reader = std::io::BufReader::new(file);
    let Ok(data) = exif::Reader::new().read_from_container(&mut reader) else { return out };
    let mut add = |label: &str, tag: exif::Tag| {
        if let Some(f) = data.get_field(tag, exif::In::PRIMARY) {
            let v = f.display_value().with_unit(&data).to_string();
            let v = v.trim_matches('"').trim().to_string();
            if !v.is_empty() {
                out.push((label.to_string(), v));
            }
        }
    };
    add("Taken", exif::Tag::DateTimeOriginal);
    add("Camera", exif::Tag::Model);
    add("Lens", exif::Tag::LensModel);
    add("Exposure", exif::Tag::ExposureTime);
    add("Aperture", exif::Tag::FNumber);
    add("ISO", exif::Tag::PhotographicSensitivity);
    add("Focal length", exif::Tag::FocalLength);
    out
}

#[cfg(test)]
mod helper_tests {
    use super::*;

    /// A zip file with the parts given, like an office file.
    fn office_file(path: &Path, parts: &[(&str, &[u8])]) {
        use std::io::Write;
        let mut zw = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
        for (name, bytes) in parts {
            zw.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
            zw.write_all(bytes).unwrap();
        }
        zw.finish().unwrap();
    }

    fn png(w: u32, h: u32) -> Vec<u8> {
        let mut out = std::io::Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(w, h, image::Rgba([200, 40, 40, 255])).write_to(&mut out, image::ImageFormat::Png).unwrap();
        out.into_inner()
    }

    fn jpeg(w: u32, h: u32) -> Vec<u8> {
        let mut out = std::io::Cursor::new(Vec::new());
        image::RgbImage::from_pixel(w, h, image::Rgb([20, 90, 200])).write_to(&mut out, image::ImageFormat::Jpeg).unwrap();
        out.into_inner()
    }

    #[test]
    fn thumbnails_follow_the_table_of_endings() {
        use fileflop_shared::endings::{Picture, ENDINGS};
        let p = || Some(PathBuf::from("/usr/bin/helper"));
        let all = Helpers { vips: p(), magick: p(), ffmpeg: p(), soffice: p(), gs: p(), quicklook: None };
        let none = Helpers::default();
        for x in ENDINGS {
            // With every helper: a picture exactly for the endings the table gives one.
            assert_eq!(can_thumbnail(x.kind, &all), x.picture != Picture::None, ".{}", x.ext);
            // With one helper: the one the table names for it (none for Fileflop's own and carried pictures).
            let needs: &[&str] = match x.picture {
                Picture::Own | Picture::Office | Picture::Apple | Picture::None => &[],
                Picture::Rare => &["vips", "magick"],
                Picture::Video => &["ffmpeg"],
                Picture::Pdf => &["gs"],
            };
            if x.picture != Picture::None {
                assert_eq!(can_thumbnail(x.kind, &none), needs.is_empty(), ".{}", x.ext);
            }
            for key in ["vips", "magick", "ffmpeg", "soffice", "gs"] {
                let one = all.allowed(|k| k == key);
                if !needs.is_empty() {
                    assert_eq!(can_thumbnail(x.kind, &one), needs.contains(&key), ".{} with only {key}", x.ext);
                }
            }
        }
    }

    #[test]
    fn an_office_file_without_libreoffice_shows_the_picture_it_carries() {
        let dir = std::env::temp_dir().join(format!("fileflop-carried-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let none = Helpers::default();
        // OpenDocument, Word and Apple's kinds, each where it keeps its picture.
        office_file(&dir.join("minutes.odt"), &[("mimetype", b"application/vnd.oasis.opendocument.text"), ("Thumbnails/thumbnail.png", &png(181, 256))]);
        office_file(&dir.join("letter.docx"), &[("word/document.xml", b"<w:document/>"), ("docProps/thumbnail.jpeg", &jpeg(150, 200))]);
        office_file(&dir.join("budget.numbers"), &[("Index/Document.iwa", b"\0"), ("preview-micro.jpg", &jpeg(10, 10)), ("preview.jpg", &jpeg(800, 600))]);
        office_file(&dir.join("old talk.key"), &[("QuickLook/Thumbnail.jpg", &jpeg(320, 240))]);
        for (name, kind, size) in [("minutes.odt", Kind::Doc, (181, 256)), ("letter.docx", Kind::Doc, (150, 200)), ("budget.numbers", Kind::Sheet, (360, 270)), ("old talk.key", Kind::Slides, (320, 240))] {
            assert!(can_thumbnail(kind, &none), "{name}");
            let img = picture(&dir.join(name), kind, THUMB_EDGE, &none).unwrap_or_else(|| panic!("{name} has a picture"));
            assert_eq!(img.dimensions(), size, "{name}");
        }
        // Nothing carried, a part that isn't a picture, a file that isn't a zip: no picture, no failure.
        office_file(&dir.join("plain.docx"), &[("word/document.xml", b"<w:document/>")]);
        office_file(&dir.join("odd.pptx"), &[("docProps/thumbnail.jpeg", b"<svg onload=alert(1)>")]);
        std::fs::write(dir.join("old.doc"), b"\xd0\xcf\x11\xe0 not really").unwrap();
        for (name, kind) in [("plain.docx", Kind::Doc), ("odd.pptx", Kind::Slides), ("old.doc", Kind::Doc)] {
            assert!(picture(&dir.join(name), kind, THUMB_EDGE, &none).is_none(), "{name}");
        }
        // A PDF needs Ghostscript (ImageMagick reads PDFs only through it).
        assert!(!can_thumbnail(Kind::Pdf, &Helpers { magick: Some(PathBuf::from("/usr/bin/magick")), ..Helpers::default() }));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A short film in each kind Fileflop shows, made with ffmpeg (when this computer has it).
    #[test]
    fn videos_of_every_kind_get_a_picture_and_nothing_else_is_read() {
        let Some(ffmpeg) = Helpers::detect().ffmpeg else { return };
        let h = Helpers { ffmpeg: Some(ffmpeg.clone()), ..Default::default() };
        let dir = scratch_dir();
        let make = |name: &str, extra: &[&str]| {
            let out = dir.join(name);
            let ok = Command::new(&ffmpeg).args(["-y", "-loglevel", "error", "-f", "lavfi", "-i", "testsrc=size=64x48:rate=5", "-t", "2"]).args(extra).arg(&out).stdout(Stdio::null()).stderr(Stdio::null()).status().map(|s| s.success()).unwrap_or(false);
            ok.then_some(out)
        };
        let yuv = ["-pix_fmt", "yuv420p"];
        for (name, extra) in [
            ("a.mp4", &yuv[..]),
            ("a.mov", &yuv[..]),
            ("a.mkv", &yuv[..]),
            ("a.avi", &[][..]),
            ("a.webm", &["-c:v", "libvpx"][..]),
            ("a.m4v", &yuv[..]),
            ("a.wmv", &[][..]),
            ("a.flv", &[][..]),
            ("a.mpg", &["-c:v", "mpeg1video", "-r", "25"][..]),
            ("a.mpeg", &["-c:v", "mpeg2video", "-r", "25"][..]),
            ("a.3gp", &["-c:v", "mpeg4"][..]),
        ] {
            let Some(film) = make(name, extra) else {
                eprintln!("(this ffmpeg can't make {name}: not tried)");
                continue;
            };
            assert!(helper_picture(&film, Kind::Video, 64, &h).is_some(), "{name}");
        }
        // A picture of another kind under a video's name: ffmpeg would read it, and may not.
        let gif = make("not-a-film.gif", &[]).expect("a gif");
        let named = dir.join("not-a-film.mp4");
        std::fs::rename(&gif, &named).unwrap();
        assert!(helper_picture(&named, Kind::Video, 64, &h).is_none(), "only the containers of videos");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_picture_waits_only_a_moment_for_its_turn_and_a_failed_one_is_not_made_again_soon() {
        let dir = scratch_dir();
        // All turns taken: the request is told to come back, and that is not remembered as a failure.
        static MINE: Turns = Turns { running: Mutex::new(0), free: Condvar::new() };
        let busy: Vec<Turn> = (0..AT_ONCE).map(|_| Turn::within(&MINE, Duration::ZERO).unwrap()).collect();
        let photo = dir.join("photo.png");
        image::RgbaImage::new(8, 8).save(&photo).unwrap();
        let started = Instant::now();
        assert_eq!(small_picture_with(&MINE, &photo, Kind::Image, 8, &Helpers::default(), None), Err(NoPicture::Busy));
        assert!(started.elapsed() < TURN_WAIT + Duration::from_secs(1));
        drop(busy);
        assert!(small_picture_with(&MINE, &photo, Kind::Image, 8, &Helpers::default(), None).is_ok(), "made once there is a turn");
        // A broken picture fails once, and is then not tried again for a while.
        // A photo goes as a JPEG, a see-through picture and a plain one as PNG.
        let noisy = image::RgbImage::from_fn(300, 200, |x, y| image::Rgb([(x * 7 + y * 13) as u8, (x * y) as u8, (x + y * 5) as u8]));
        noisy.save(dir.join("noisy.jpg")).unwrap();
        image::RgbaImage::from_pixel(300, 200, image::Rgba([9, 9, 9, 90])).save(dir.join("clear.png")).unwrap();
        image::RgbImage::from_pixel(300, 200, image::Rgb([9, 9, 9])).save(dir.join("plain.png")).unwrap();
        for (name, kind) in [("noisy.jpg", "image/jpeg"), ("clear.png", "image/png"), ("plain.png", "image/png")] {
            let made = small_picture(&dir.join(name), Kind::Image, 100, &Helpers::default(), None).unwrap();
            assert_eq!(picture_type(&made), kind, "{name}");
            assert_eq!(image::load_from_memory(&made).unwrap().width(), 100, "{name}");
        }
        let broken = dir.join("broken.png");
        std::fs::write(&broken, b"not a picture").unwrap();
        assert_eq!(small_picture(&broken, Kind::Image, 8, &Helpers::default(), None), Err(NoPicture::Cannot));
        let md = std::fs::metadata(&broken).unwrap();
        assert!(failed_lately(&cache_file(Path::new(""), &broken, &md, 8)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn imagemagick_is_told_the_format_by_the_ending() {
        let at = |p: &str| magick_input(Path::new(p)).to_string_lossy().to_string();
        assert_eq!(at("/data/homes/u1/look.psd"), "psd:/data/homes/u1/look.psd[0]");
        assert_eq!(at("/data/homes/u1/Look.SVG"), "svg:/data/homes/u1/Look.SVG[0]");
        assert_eq!(at("/data/x/scan.pdf"), "pdf:/data/x/scan.pdf[0]");
        assert_eq!(at("/data/x/photo.heic"), "heic:/data/x/photo.heic[0]");
        // (".raw" names no one format in ImageMagick: its RAW is something else.)
        assert_eq!(at("/data/x/shot.raw"), "/data/x/shot.raw[0]");
    }

    #[test]
    fn the_imagemagick_policy_refuses_what_reads_other_files_or_the_network() {
        let policy = include_str!("../../../docker/imagemagick-policy.xml");
        let refused = |domain: &str| -> Vec<String> {
            let line = policy.lines().find(|l| l.contains(&format!(r#"domain="{domain}" rights="none""#))).unwrap_or_default();
            line.split("pattern=\"{").nth(1).and_then(|p| p.split("}\"").next()).unwrap_or_default().split(',').map(|c| c.trim().to_uppercase()).collect()
        };
        let coders = refused("coder");
        for c in ["MVG", "MSVG", "TEXT", "LABEL", "CAPTION", "MSL", "EPHEMERAL", "SHOW", "WIN", "PLT", "URL", "HTTP", "HTTPS", "FTP"] {
            assert!(coders.iter().any(|x| x == c), "{c}");
        }
        for kept in ["SVG", "PSD", "HEIC", "HEIF", "AVIF", "PDF", "DNG", "CR2", "NEF", "ARW", "JP2", "EXR", "PNG"] {
            assert!(!coders.iter().any(|x| x == kept), "{kept} keeps working");
        }
        for d in ["HTTP", "HTTPS", "FTP"] {
            assert!(refused("delegate").iter().any(|x| x == d), "{d}");
        }
        assert!(policy.contains(r#"domain="path" rights="none" pattern="@*""#));
    }
}
