//! Playable copies (plan 055): a video or sound file the browser can't play is made into an MP4 by ffmpeg
//! (H.264 and AAC, at most 720 lines high; sound alone as AAC), kept in the server's own cache
//! (`<data>/cache/playable`) and played from there. One is made at a time, of a file no bigger than
//! `SOURCE_MOST`, within `TIME_MOST`; the cache keeps at most `KEEP_MOST` bytes, the oldest copies going first.
//!
//! Every request names the original by its place and path and is checked like any other (`place_and_path`):
//! the copy's name is made from the original's real path, time and size, so only someone who may see the
//! original reaches it, and a changed original gets a new one. The original is never changed, and nothing is
//! written among the person's files. An encrypted original is not made playable (ffmpeg can't read it); a copy
//! is kept encrypted when the server has a key (`sealed::own_keep_file`). ffmpeg is started with its own
//! arguments (no shell), reads only that one file, and is stopped after `TIME_MOST`.

use crate::accounts::User;
use crate::api::{self, reply};
use crate::http::{problem, respond, Answer, App};
use crate::share::header;
use fileflop_shared::model::{self, Kind};
use fileflop_shared::playable::{Making, Playable, SOURCE_MOST};
use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tiny_http::Request;

/// Making one copy takes at most this long; then ffmpeg is stopped.
pub const TIME_MOST: Duration = Duration::from_secs(60 * 60);
/// The cache of playable copies keeps at most this many bytes.
const KEEP_MOST: u64 = 20 * 1024 * 1024 * 1024;

/// What ffmpeg may read: the one file it is given (no web address, no other file a playlist names), and only
/// as one of the containers of videos and sound. Anything else is refused, whatever its name.
const MEDIA_INPUT: [&str; 4] = [
    "-protocol_whitelist",
    "file",
    "-format_whitelist",
    "mov,mp4,m4a,3gp,3g2,mj2,matroska,webm,avi,asf,flv,mpeg,mpegvideo,mpegts,m4v,mp3,wav,flac,ogg,aac,aiff,w64",
];

/// The copy of a video: H.264 at most 720 lines high (an even number), the first sound track as AAC in stereo,
/// no subtitles, data or notes; ready to play before it has all come.
const VIDEO_OUT: [&str; 22] = [
    "-map", "0:v:0", "-map", "0:a:0?", "-sn", "-dn", "-map_metadata", "-1", "-c:v", "libx264", "-preset", "veryfast", "-crf", "23", "-pix_fmt", "yuv420p", "-vf",
    "scale=-2:'min(720,trunc(ih/2)*2)'", "-c:a", "aac", "-ac", "2",
];
/// The copy of a sound file: its first sound track as AAC.
const SOUND_OUT: [&str; 12] = ["-map", "0:a:0", "-vn", "-sn", "-dn", "-map_metadata", "-1", "-c:a", "aac", "-b:a", "192k", "-ac"];

fn folder() -> Option<PathBuf> {
    crate::store::cache_path()?.parent().map(|c| c.join("playable"))
}

/// Where the copy of the file at `path` (its real place) is kept: a name made from that place, its time and
/// size, and its kind. Err: why no copy of it is made.
fn copy_of(path: &Path) -> Result<(Kind, PathBuf), String> {
    use sha2::Digest;
    let md = std::fs::metadata(path).map_err(|_| "This file isn't there any more.".to_string())?;
    let kind = model::kind_of(&model::shown_name(path), md.is_dir());
    if !matches!(kind, Kind::Video | Kind::Audio) {
        return Err("Only videos and sound files are made playable.".into());
    }
    if model::is_sealed_name(path) {
        return Err("This file is encrypted: no playable copy is made of it.".into());
    }
    if !md.is_file() {
        return Err("This file isn't there any more.".into());
    }
    if md.len() > SOURCE_MOST {
        return Err("This file is too big to be made playable here.".into());
    }
    let at = md.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_nanos()).unwrap_or(0);
    let name = sha2::Sha256::digest(format!("v1|{}|{at}|{}|{kind:?}", path.display(), md.len()).as_bytes());
    let name: String = name.iter().take(16).map(|b| format!("{b:02x}")).collect();
    let dir = folder().ok_or_else(|| "The server has no room to keep a copy.".to_string())?;
    Ok((kind, dir.join(format!("{name}.mp4"))))
}

#[derive(Default)]
struct Jobs {
    /// The copy being made now, and how far it is.
    now: Option<(PathBuf, Option<f32>)>,
    /// Copies whose making failed, and why (until it is asked again).
    failed: HashMap<PathBuf, String>,
}

static JOBS: Mutex<Option<Jobs>> = Mutex::new(None);

fn jobs<T>(f: impl FnOnce(&mut Jobs) -> T) -> T {
    let mut j = JOBS.lock().unwrap_or_else(|e| e.into_inner());
    f(j.get_or_insert_with(Jobs::default))
}

/// How the copy of the file at `path` stands, for this server's helpers.
fn standing(app: &App, path: &Path) -> Playable {
    let (_, copy) = match copy_of(path) {
        Ok(c) => c,
        Err(said) => return Playable { can: false, said, ..Default::default() },
    };
    if copy.is_file() {
        return Playable { can: true, state: Making::Ready, ..Default::default() };
    }
    let (now, failed) = jobs(|j| (j.now.clone(), j.failed.get(&copy).cloned()));
    let can = app.helpers().ffmpeg.is_some();
    let said = if can { String::new() } else { "This server has no FFmpeg to make a playable copy with.".into() };
    match (now, failed) {
        (Some((c, done)), _) if c == copy => Playable { can, state: Making::Making, done, said },
        (_, Some(why)) => Playable { can, state: Making::Failed, done: None, said: why },
        _ => Playable { can, state: Making::Not, done: None, said },
    }
}

/// GET `/api/playable?root&path`: how the copy stands.
pub fn state_route(req: Request, app: &App, user: &User) {
    let r = api::place_and_path(app, user, &q(&req, "root"), &q(&req, "path")).map(|(_, path)| standing(app, &path));
    reply(req, r);
}

/// POST `/api/playable?root&path`: makes the copy (in the background); answers how it stands.
pub fn start_route(req: Request, app: &App, user: &User) {
    let r = (|| {
        let (_, path) = api::place_and_path(app, user, &q(&req, "root"), &q(&req, "path"))?;
        start(app, &path)
    })();
    reply(req, r);
}

fn start(app: &App, path: &Path) -> Result<Playable, Answer> {
    let (kind, copy) = copy_of(path).map_err(|why| problem(409, &why))?;
    if copy.is_file() {
        return Ok(standing(app, path));
    }
    let ffmpeg = app.helpers().ffmpeg.ok_or_else(|| problem(409, "This server has no FFmpeg to make a playable copy with."))?;
    let taken = jobs(|j| match &j.now {
        Some((c, _)) => Some(*c == copy),
        None => {
            j.now = Some((copy.clone(), None));
            j.failed.remove(&copy);
            None
        }
    });
    match taken {
        Some(true) => return Ok(standing(app, path)),
        Some(false) => return Err(problem(503, "Another playable copy is being made. Try again when it is done.").with_header(header("Retry-After", "30"))),
        None => {}
    }
    let (from, to) = (path.to_path_buf(), copy.clone());
    std::thread::spawn(move || {
        let made = make(&ffmpeg, &from, kind, &to, TIME_MOST);
        jobs(|j| {
            j.now = None;
            if let Err(why) = made {
                j.failed.insert(to.clone(), why);
            }
        });
        if let Some(dir) = to.parent() {
            prune(dir, KEEP_MOST);
        }
    });
    Ok(standing(app, path))
}

/// Makes the copy of `from` at `to` with ffmpeg; Err: why not, in words for people.
fn make(ffmpeg: &Path, from: &Path, kind: Kind, to: &Path, limit: Duration) -> Result<(), String> {
    const FAILED: &str = "FFmpeg couldn't make a playable copy of this file.";
    let dir = to.parent().ok_or(FAILED)?;
    std::fs::create_dir_all(dir).map_err(|_| "The server has no room to keep a copy.".to_string())?;
    // (One copy is made at a time: anything half made that is still here was left by a stop.)
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten().filter(|e| e.file_name().to_string_lossy().contains(".part")) {
            let _ = std::fs::remove_file(e.path());
        }
    }
    let part = to.with_extension("part.mp4");
    let mut cmd = Command::new(ffmpeg);
    cmd.args(["-nostdin", "-y", "-hide_banner", "-loglevel", "info"]).args(MEDIA_INPUT).arg("-i").arg(from);
    if kind == Kind::Video {
        cmd.args(VIDEO_OUT);
    } else {
        cmd.args(SOUND_OUT).arg("2");
    }
    cmd.args(["-movflags", "+faststart", "-f", "mp4", "-progress", "pipe:1", "-nostats"]).arg(&part);
    let Ok(mut child) = cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn() else { return Err(FAILED.into()) };
    // How long it is (ffmpeg says it first, on its error output), and how far it has come (its progress lines).
    let length = Arc::new(Mutex::new(None::<f64>));
    if let Some(err) = child.stderr.take() {
        let length = length.clone();
        std::thread::spawn(move || {
            for line in BufReader::new(err).lines().map_while(Result::ok) {
                if let Some(s) = duration_said(&line) {
                    let mut l = length.lock().unwrap_or_else(|e| e.into_inner());
                    l.get_or_insert(s);
                }
            }
        });
    }
    if let Some(out) = child.stdout.take() {
        let (length, to) = (length.clone(), to.to_path_buf());
        std::thread::spawn(move || {
            for line in BufReader::new(out).lines().map_while(Result::ok) {
                let at = line.strip_prefix("out_time_us=").or_else(|| line.strip_prefix("out_time_ms=")).and_then(|n| n.trim().parse::<f64>().ok());
                let whole = *length.lock().unwrap_or_else(|e| e.into_inner());
                if let (Some(at), Some(whole)) = (at, whole.filter(|w| *w > 0.0)) {
                    let done = (at / 1e6 / whole).clamp(0.0, 1.0) as f32;
                    jobs(|j| {
                        if let Some((c, d)) = &mut j.now {
                            if *c == to {
                                *d = Some(done);
                            }
                        }
                    });
                }
            }
        });
    }
    let start = Instant::now();
    let ended = loop {
        match child.try_wait() {
            Ok(Some(status)) => break if status.success() { Ok(()) } else { Err(FAILED.to_string()) },
            Ok(None) if start.elapsed() > limit => {
                let _ = child.kill();
                let _ = child.wait();
                break Err("Making the copy took too long, so it was stopped.".to_string());
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(200)),
            Err(_) => break Err(FAILED.to_string()),
        }
    };
    let kept = ended.and_then(|()| crate::sealed::own_keep_file(&part, to).map_err(|_| "The server has no room to keep a copy.".to_string()));
    if kept.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    kept
}

/// The length of the input in seconds, from ffmpeg's line "  Duration: 00:01:02.50, start: …".
fn duration_said(line: &str) -> Option<f64> {
    let rest = line.trim_start().strip_prefix("Duration: ")?;
    let time = rest.split(',').next()?.trim();
    let mut parts = time.split(':');
    let (h, m, s) = (parts.next()?.parse::<f64>().ok()?, parts.next()?.parse::<f64>().ok()?, parts.next()?.parse::<f64>().ok()?);
    Some(h * 3600.0 + m * 60.0 + s)
}

/// Keeps the copies in `dir` at most `most` bytes together: the oldest go first (never the newest one).
fn prune(dir: &Path, most: u64) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut kept: Vec<(std::time::SystemTime, u64, PathBuf)> = rd
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "mp4") && !e.file_name().to_string_lossy().contains(".part"))
        .filter_map(|e| {
            let md = e.metadata().ok()?;
            Some((md.modified().ok()?, md.len(), e.path()))
        })
        .collect();
    kept.sort();
    let mut total: u64 = kept.iter().map(|k| k.1).sum();
    for (_, len, path) in kept.iter().take(kept.len().saturating_sub(1)) {
        if total <= most {
            break;
        }
        if std::fs::remove_file(path).is_ok() {
            total -= len;
        }
    }
}

/// GET `/api/playable/file?root&path`: the copy, in parts when asked (seeking).
pub fn file_route(req: Request, app: &App, user: &User) {
    let found = (|| {
        let (p, path) = api::place_and_path(app, user, &q(&req, "root"), &q(&req, "path"))?;
        let (kind, copy) = copy_of(&path).map_err(|why| problem(409, &why))?;
        if !copy.is_file() {
            return Err(problem(404, "There is no playable copy of this file yet."));
        }
        // (Written down as looking at the original is: once, not for every part.)
        if !crate::parts::goes_on(&req, &user.id, &copy) {
            if p.lent() {
                crate::collection_share::noted(user, &p, &path, true);
            } else {
                crate::log::file(user, crate::log::Kind::Download, &crate::log::shown_place(&p.root), &p.virt(&path).to_string_lossy());
            }
        }
        let (f, len) = crate::sealed::own_open(&copy).map_err(|_| problem(404, "There is no playable copy of this file yet."))?;
        Ok((kind, copy, f, len))
    })();
    match found {
        Ok((kind, copy, f, len)) => {
            let headers = vec![
                header("Content-Type", if kind == Kind::Video { "video/mp4" } else { "audio/mp4" }),
                header("Cache-Control", "private, no-cache"),
                header("Content-Security-Policy", "sandbox; default-src 'none'"),
            ];
            crate::parts::send(req, f, len, crate::parts::mark(&copy), headers)
        }
        Err(a) => respond(req, a),
    }
}

fn q(req: &Request, name: &str) -> String {
    crate::http::query(req, name).unwrap_or_default()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::tests::{ask, scratch};
    use fileflop_shared::api::CHANGE_HEADER;

    #[test]
    fn ffmpeg_says_how_long() {
        assert_eq!(duration_said("  Duration: 00:01:02.50, start: 0.000000, bitrate: 1 kb/s"), Some(62.5));
        assert_eq!(duration_said("  Duration: 01:00:00.00, start: 0"), Some(3600.0));
        assert_eq!(duration_said("  Duration: N/A, bitrate: N/A"), None);
        assert_eq!(duration_said("Stream #0:0: Video: h264"), None);
    }

    #[test]
    fn the_oldest_copies_go_first() {
        let d = scratch("playable-prune");
        for (i, name) in ["a.mp4", "b.mp4", "c.mp4"].iter().enumerate() {
            std::fs::write(d.join(name), vec![0u8; 100]).unwrap();
            let at = std::time::SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000 + i as u64);
            std::fs::File::options().write(true).open(d.join(name)).unwrap().set_modified(at).unwrap();
        }
        std::fs::write(d.join("other.txt"), vec![0u8; 1000]).unwrap();
        prune(&d, 250);
        assert!(!d.join("a.mp4").exists() && d.join("b.mp4").exists() && d.join("c.mp4").exists(), "200 bytes kept");
        prune(&d, 0);
        assert!(d.join("c.mp4").exists(), "never the newest");
        assert!(d.join("other.txt").exists(), "only copies");
    }

    #[test]
    fn only_videos_and_sound_and_never_an_encrypted_one() {
        let d = scratch("playable-kinds");
        for name in ["clip.avi", "song.flac", "notes.txt", "clip.avi.ffenc"] {
            std::fs::write(d.join(name), b"x").unwrap();
        }
        assert!(copy_of(&d.join("notes.txt")).unwrap_err().contains("Only videos"));
        assert!(copy_of(&d.join("missing.avi")).is_err());
        // (Outside an encrypted place a name ending in .ffenc is no video; inside one, `is_sealed_name` refuses it.)
        assert!(copy_of(&d.join("clip.avi.ffenc")).is_err());
        assert!(copy_of(&d).is_err(), "a folder");
        // Another time or size: another copy.
        let (kind, first) = copy_of(&d.join("clip.avi")).unwrap();
        assert_eq!(kind, Kind::Video);
        assert_eq!(copy_of(&d.join("song.flac")).unwrap().0, Kind::Audio);
        std::fs::write(d.join("clip.avi"), b"xy").unwrap();
        assert_ne!(copy_of(&d.join("clip.avi")).unwrap().1, first);
    }

    /// On a server with a key: an encrypted original is refused, and a copy is kept encrypted and read back
    /// whole and from any place (seeking).
    #[test]
    fn copies_are_kept_encrypted_and_encrypted_files_are_refused() {
        use crate::sealed::{self, Key, Keys};
        use std::io::{Read, Seek, SeekFrom};
        let d = scratch("playable-sealed");
        let d = d.canonicalize().unwrap();
        crate::store::TEST_ROOT.with(|r| *r.borrow_mut() = Some(d.clone()));
        let owner = sealed::owner();
        sealed::set_keys(Keys::of(Key::from_bytes([9u8; 32])));
        std::fs::create_dir_all(d.join("enc")).unwrap();
        model::set_sealed_roots(owner, vec![(d.join("enc"), true)]);
        std::fs::write(d.join("enc/clip.avi.ffenc"), b"sealed or not, refused by its name").unwrap();
        assert!(copy_of(&d.join("enc/clip.avi.ffenc")).unwrap_err().contains("encrypted"));

        let content: Vec<u8> = (0..300_000u32).map(|i| (i % 253) as u8).collect();
        let (from, to) = (d.join("made.part.mp4"), d.join("kept.mp4"));
        std::fs::write(&from, &content).unwrap();
        sealed::own_keep_file(&from, &to).unwrap();
        assert!(!from.exists() && sealed::starts_sealed(&to), "kept encrypted, nothing readable left");
        assert!(!std::fs::read(&to).unwrap().windows(64).any(|w| w == &content[1000..1064]));
        let (mut f, len) = sealed::own_open(&to).unwrap();
        assert_eq!(len, content.len() as u64);
        let mut all = Vec::new();
        f.read_to_end(&mut all).unwrap();
        assert_eq!(all, content);
        f.seek(SeekFrom::Start(200_001)).unwrap();
        let mut part = [0u8; 10];
        f.read_exact(&mut part).unwrap();
        assert_eq!(part, content[200_001..200_011]);
        // Without a key it is only moved.
        sealed::set_keys(Keys::none());
        std::fs::write(&from, b"plain").unwrap();
        sealed::own_keep_file(&from, &d.join("plain.mp4")).unwrap();
        assert_eq!(std::fs::read(d.join("plain.mp4")).unwrap(), b"plain");
        model::set_sealed_roots(owner, Vec::new());
        crate::store::TEST_ROOT.with(|r| *r.borrow_mut() = None);
    }

    /// Through the whole server (from `the_server_lets_in_only_who_signed_in`): the headers of what the viewer
    /// shows, and playable copies: who may ask, what is refused, and (when this computer has ffmpeg) one made.
    pub(crate) fn media_answers_hold(port: u16, root: &Path, home: &str, session: &str, member: &str) {
        let admin = [("Cookie", session), (CHANGE_HEADER, "admin-page")];
        let riley = [("Cookie", member), (CHANGE_HEADER, "riley-page")];
        let real_home = {
            let a = crate::accounts::Accounts::load_checked().unwrap();
            let id = home.trim_start_matches("home-");
            a.users.iter().find(|u| u.id == id).unwrap().home.canonicalize().unwrap()
        };
        let dir = real_home.join("Media055");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("doc.pdf"), b"%PDF-1.4\n%%EOF\n").unwrap();
        std::fs::write(dir.join("page.html"), b"<script>alert(1)</script>").unwrap();
        std::fs::write(dir.join("drawing.svg"), b"<svg xmlns='http://www.w3.org/2000/svg'/>").unwrap();
        std::fs::write(dir.join("clip.mp4"), b"not really a film").unwrap();
        std::fs::write(dir.join("notes.txt"), b"words").unwrap();
        let inline = |name: &str| ask(port, "GET", &format!("/api/file?root={home}&path=/Media055/{name}&mode=inline"), &admin, b"");
        let frame_lines = |head: &str| head.lines().filter(|l| l.to_ascii_lowercase().starts_with("x-frame-options:")).map(|l| l.to_string()).collect::<Vec<_>>();

        // ── A PDF may be framed by Fileflop's own page, and by no other; nothing else may be framed ──
        let (status, head, _) = inline("doc.pdf");
        assert_eq!(status, 200, "{head}");
        assert_eq!(frame_lines(&head), ["X-Frame-Options: SAMEORIGIN"], "one line, the same site only: {head}");
        assert!(head.contains("Content-Security-Policy: frame-ancestors 'self'") && head.contains("Content-Type: application/pdf") && head.contains("nosniff"), "{head}");
        assert!(!head.contains("sandbox"), "the browser's own PDF viewer works only unsandboxed: {head}");
        for name in ["page.html", "drawing.svg", "clip.mp4", "notes.txt"] {
            let (status, head, _) = inline(name);
            assert_eq!(status, 200, "{name}: {head}");
            assert_eq!(frame_lines(&head), ["X-Frame-Options: DENY"], "{name}: {head}");
            assert!(head.contains("sandbox") && !head.contains("frame-ancestors"), "{name}: {head}");
        }
        for name in ["page.html", "drawing.svg"] {
            assert!(inline(name).1.contains("Content-Type: text/plain"), "{name} is never shown as a page");
        }
        // Downloads and the page itself stay unframed.
        let (_, head, _) = ask(port, "GET", &format!("/api/file?root={home}&path=/Media055/doc.pdf&mode=download"), &admin, b"");
        assert_eq!(frame_lines(&head), ["X-Frame-Options: DENY"], "{head}");

        // ── Playable copies: only for who may see the file, only of videos and sound ──
        let state = |who: &[(&str, &str)], name: &str| {
            let (status, _, b) = ask(port, "GET", &format!("/api/playable?root={home}&path=/Media055/{name}"), who, b"");
            (status, serde_json::from_slice::<Playable>(&b).unwrap_or_default())
        };
        let start = |who: &[(&str, &str)], name: &str| {
            let (status, _, b) = ask(port, "POST", &format!("/api/playable?root={home}&path=/Media055/{name}"), who, b"");
            (status, String::from_utf8_lossy(&b).to_string())
        };
        assert_eq!(state(&riley, "clip.mp4").0, 404, "not riley's file");
        assert_eq!(start(&riley, "clip.mp4").0, 404);
        assert_eq!(ask(port, "GET", &format!("/api/playable/file?root={home}&path=/Media055/clip.mp4"), &riley, b"").0, 404);
        assert_eq!(ask(port, "GET", &format!("/api/playable?root={home}&path=/Media055/clip.mp4"), &[], b"").0, 401);
        assert_eq!(ask(port, "POST", &format!("/api/playable?root={home}&path=/Media055/clip.mp4"), &[("Cookie", session)], b"").0, 403, "a change carries the header");
        // (A path that would leave the place stays inside it: nothing of the data folder is reached.)
        let (status, outside) = state(&admin, "../../../outside.txt");
        assert!(status / 100 == 4 || !outside.can && outside.said.contains("isn't there"), "never outside: {status} {outside:?}");
        let (status, s) = state(&admin, "notes.txt");
        assert!(status == 200 && !s.can && s.said.contains("Only videos"), "{s:?}");
        let (status, b) = start(&admin, "notes.txt");
        assert!(status == 409 && b.contains("Only videos"), "{status} {b}");
        assert_eq!(ask(port, "GET", &format!("/api/playable/file?root={home}&path=/Media055/clip.mp4"), &admin, b"").0, 404, "none made yet");
        let cache = root.join("data/cache/playable");

        // A file that isn't a film: ffmpeg fails, and that is said; nothing is left behind.
        let has_ffmpeg = crate::thumbs::Helpers::detect().ffmpeg.is_some();
        let (_, s) = state(&admin, "clip.mp4");
        assert_eq!(s.can, has_ffmpeg, "{s:?}");
        let wait = |name: &str| {
            for _ in 0..600 {
                let (_, s) = state(&admin, name);
                if s.state != Making::Making {
                    return s;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            panic!("still making a copy of {name}");
        };
        if !has_ffmpeg {
            let (status, b) = start(&admin, "clip.mp4");
            assert!(status == 409 && b.contains("no FFmpeg"), "{status} {b}");
            eprintln!("(this computer has no ffmpeg: making a playable copy not tried)");
            return;
        }
        assert_eq!(start(&admin, "clip.mp4").0, 200);
        let s = wait("clip.mp4");
        assert!(s.state == Making::Failed && s.said.contains("couldn't"), "{s:?}");
        assert!(std::fs::read_dir(&cache).map(|rd| rd.count()).unwrap_or(0) == 0, "nothing half made is kept");

        // A real (short) film in a kind browsers don't play: made, played in parts, the original unchanged.
        let ffmpeg = crate::thumbs::Helpers::detect().ffmpeg.unwrap();
        let film = dir.join("film.avi");
        let made = Command::new(&ffmpeg).args(["-y", "-loglevel", "error", "-f", "lavfi", "-i", "testsrc=size=320x241:rate=10", "-f", "lavfi", "-i", "sine=frequency=440", "-t", "2", "-c:v", "mpeg4", "-c:a", "mp2"]).arg(&film).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success());
        if !made {
            eprintln!("(this ffmpeg can't make an AVI: making a playable copy not tried)");
            return;
        }
        let original = std::fs::read(&film).unwrap();
        let (status, b) = start(&admin, "film.avi");
        assert_eq!(status, 200, "{b}");
        let s = wait("film.avi");
        if s.state == Making::Failed {
            // (An ffmpeg without H.264, as some are built: said, and nothing more to try here.)
            eprintln!("(this ffmpeg couldn't make the copy: {})", s.said);
            return;
        }
        assert_eq!(s.state, Making::Ready, "{s:?}");
        assert_eq!(std::fs::read(&film).unwrap(), original, "the original is never changed");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 6, "nothing written among the person's files");
        let (status, head, body) = ask(port, "GET", &format!("/api/playable/file?root={home}&path=/Media055/film.avi"), &admin, b"");
        assert!(status == 200 && head.contains("Content-Type: video/mp4") && head.contains("Accept-Ranges: bytes") && head.contains("X-Frame-Options: DENY"), "{head}");
        assert_eq!(&body[4..8], b"ftyp", "an MP4");
        let (status, head, part) = ask(port, "GET", &format!("/api/playable/file?root={home}&path=/Media055/film.avi"), &[("Cookie", session), ("Range", "bytes=10-19")], b"");
        assert!(status == 206 && head.contains(&format!("Content-Range: bytes 10-19/{}", body.len())), "{head}");
        assert_eq!(part, body[10..20]);
        assert_eq!(ask(port, "GET", &format!("/api/playable/file?root={home}&path=/Media055/film.avi"), &riley, b"").0, 404, "not for riley");
        // Sound browsers don't play: an AAC copy.
        let sound = dir.join("tune.wma");
        let made = Command::new(&ffmpeg).args(["-y", "-loglevel", "error", "-f", "lavfi", "-i", "sine=frequency=440", "-t", "1", "-c:a", "wmav2", "-f", "asf"]).arg(&sound).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success());
        if made {
            assert_eq!(start(&admin, "tune.wma").0, 200);
            let s = wait("tune.wma");
            assert_eq!(s.state, Making::Ready, "{s:?}");
            let (status, head, body) = ask(port, "GET", &format!("/api/playable/file?root={home}&path=/Media055/tune.wma"), &admin, b"");
            assert!(status == 200 && head.contains("Content-Type: audio/mp4") && &body[4..8] == b"ftyp", "{head}");
        } else {
            eprintln!("(this ffmpeg can't make a WMA: a sound copy not tried)");
        }
        // The original changed: the copy is another one, not made yet.
        std::thread::sleep(Duration::from_millis(20));
        std::fs::write(&film, [original.as_slice(), b"more"].concat()).unwrap();
        assert_eq!(state(&admin, "film.avi").1.state, Making::Not);
        assert_eq!(ask(port, "GET", &format!("/api/playable/file?root={home}&path=/Media055/film.avi"), &admin, b"").0, 404);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
