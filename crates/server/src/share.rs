//! Sharing links: `/s/<token>` hands out the file or folder a person shared, to whoever has the link,
//! without signing in. Nothing outside the folder the link was made in is ever served.

use crate::model;
use crate::store::Meta;
use std::path::{Path, PathBuf};
use tiny_http::{Header, Method, Request, Response};

/// Letters and digits in a link's secret part.
pub const TOKEN_LENGTH: usize = 22;
/// A shared folder lists at most this many files.
const LIST_CAP: usize = 2000;

pub fn new_token() -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
    let mut out = String::new();
    let mut buf = [0u8; 64];
    while out.len() < TOKEN_LENGTH {
        if getrandom::fill(&mut buf).is_err() {
            break;
        }
        // (Bytes of 248 and up are skipped, so every character is equally likely.)
        for b in buf.iter().filter(|b| **b < 248) {
            if out.len() < TOKEN_LENGTH {
                out.push(ALPHABET[(*b as usize) % ALPHABET.len()] as char);
            }
        }
    }
    out
}

pub fn esc(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

pub fn url_encode(text: &str) -> String {
    let mut out = String::new();
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~' | b'/') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

pub fn url_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = |b: u8| (b as char).to_digit(16);
            if let (Some(hi), Some(lo)) = (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                out.push((hi * 16 + lo) as u8);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

pub fn header(name: &str, value: &str) -> Header {
    Header::from_bytes(name.as_bytes(), value.as_bytes()).unwrap_or_else(|_| Header::from_bytes(&b"X-Fileflop"[..], &b"1"[..]).unwrap())
}

fn page(title: &str, body: &str) -> String {
    format!(
        r#"<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<meta name="robots" content="noindex"><title>{title} · Fileflop</title><style>
body{{margin:0;font:16px/1.5 system-ui,-apple-system,"Segoe UI",Roboto,sans-serif;background:#0f1117;color:#e8eaf0;display:flex;min-height:100vh;align-items:center;justify-content:center}}
.card{{background:#171a23;border:1px solid #272b38;border-radius:18px;padding:32px;width:min(560px,calc(100vw - 48px));box-shadow:0 20px 60px rgba(0,0,0,.4)}}
.brand{{display:flex;align-items:center;gap:10px;font-weight:700;letter-spacing:.2px;margin-bottom:22px;color:#aab2c8}}
.brand img{{width:28px;height:28px}}
h1{{font-size:22px;margin:0 0 4px;word-break:break-word}} p{{color:#8b93a7;margin:0 0 22px}}
a.btn{{display:inline-block;background:linear-gradient(120deg,#6e40fa,#3375ff 55%,#1ad6cc);color:#fff;text-decoration:none;font-weight:600;padding:12px 22px;border-radius:12px}}
ul{{list-style:none;padding:0;margin:0 0 22px;max-height:50vh;overflow:auto;border:1px solid #272b38;border-radius:12px}}
li{{display:flex;justify-content:space-between;gap:16px;padding:10px 14px;border-bottom:1px solid #20242f}} li:last-child{{border:0}}
li a{{color:#9db4ff;text-decoration:none;word-break:break-word}} li span{{color:#6b7385;white-space:nowrap}}
</style></head><body><div class="card"><div class="brand"><img src="/logo.png" alt="">Fileflop</div>{body}</div></body></html>"#
    )
}

fn respond_page(req: Request, status: u16, title: &str, body: &str) {
    let _ = req.respond(Response::from_string(page(title, body)).with_status_code(status).with_header(header("Content-Type", "text/html; charset=utf-8")).with_header(header("Cache-Control", "no-store")));
}

fn not_found(req: Request) {
    respond_page(req, 404, "Not found", "<h1>Nothing here</h1><p>This link doesn't exist, or sharing was stopped.</p>");
}

/// What the notes of a folder were when its links were last looked at: how its file stood, and the tokens.
type Seen = (Option<(std::time::SystemTime, u64, u64)>, std::collections::HashSet<String>);
static SEEN: std::sync::Mutex<Option<std::collections::HashMap<PathBuf, Seen>>> = std::sync::Mutex::new(None);

/// How a folder's notes file stands now (time, size, which file): a new one is written whole and put in
/// place, so any change gives another answer.
fn stamp(folder: &Path) -> Option<(std::time::SystemTime, u64, u64)> {
    let md = std::fs::metadata(folder.join(model::OWN_DIR).join("meta.json")).ok()?;
    #[cfg(unix)]
    let ino = std::os::unix::fs::MetadataExt::ino(&md);
    #[cfg(not(unix))]
    let ino = 0;
    Some((md.modified().ok()?, md.len(), ino))
}

/// Whether a folder may hold a link with this token. Its notes are read (and opened, when encrypted) only
/// when they changed since they were last read, so an unknown token costs a look at each notes file, not
/// reading them all.
pub(crate) fn may_hold(folder: &Path, token: &str) -> bool {
    let now = stamp(folder);
    let mut seen = SEEN.lock().unwrap_or_else(|p| p.into_inner());
    let seen = seen.get_or_insert_with(Default::default);
    if let Some((at, tokens)) = seen.get(folder) {
        if now.is_some() && *at == now {
            return tokens.contains(token);
        }
    }
    let tokens: std::collections::HashSet<String> = Meta::load(folder).links.into_iter().map(|l| l.token).collect();
    let holds = tokens.contains(token);
    seen.insert(folder.to_path_buf(), (now, tokens));
    holds
}

/// A path really inside `root` (links pointing elsewhere are refused), never Fileflop's own folder, nor a
/// file on its way in.
pub fn inside(root: &Path, path: &Path) -> Option<PathBuf> {
    let root = root.canonicalize().ok()?;
    // A sealed file is asked for by its name without the ending (sealed.rs): where sealed files are known, the
    // file of that name is the one with the ending when that is what is there, or the newer of the two.
    let real = match path.canonicalize() {
        Ok(real) => match model::sealed_twin(&real).filter(|t| !model::is_sealed_name(&real) && model::is_sealed_name(t) && t.symlink_metadata().is_ok()) {
            Some(_) => model::newer_of_twins(&real)?.canonicalize().ok()?,
            None => real,
        },
        Err(_) => {
            let mut name = path.file_name()?.to_os_string();
            name.push(model::SEALED_ENDING);
            path.with_file_name(name).canonicalize().ok().filter(|r| model::is_sealed_name(r))?
        }
    };
    if !real.starts_with(&root) {
        return None;
    }
    if real.strip_prefix(&root).ok()?.components().any(|c| model::is_own(&c.as_os_str().to_string_lossy())) {
        return None;
    }
    Some(real)
}

/// The `Content-Disposition` that saves an answer under `name`.
pub fn attachment(name: &str) -> String {
    let safe: String = name.chars().map(|c| if c.is_ascii() && c != '"' && c != '\\' && !c.is_control() { c } else { '_' }).collect();
    format!("attachment; filename=\"{safe}\"; filename*=UTF-8''{}", url_encode(name).replace('/', "%2F"))
}

pub fn send_file(req: Request, path: &Path, name: &str) {
    // (A sealed file is sent as its content.)
    let mark = crate::parts::mark(path);
    match crate::sealed::open_any(path) {
        Ok((file, len)) => send_from(req, file, len, mark, name),
        Err(_) => not_found(req),
    }
}

/// Sends `len` bytes of an open file, to be saved under `name` (a sealed file being opened). `mark`: parts.rs.
pub fn send_from<R: std::io::Read + std::io::Seek + Send + 'static>(req: Request, from: R, len: u64, mark: Option<String>, name: &str) {
    let headers = vec![header("Content-Type", "application/octet-stream"), header("Content-Disposition", &attachment(name)), header("X-Content-Type-Options", "nosniff"), header("Cache-Control", "private, no-cache")];
    crate::parts::send(req, from, len, mark, headers);
}

/// Answers `/s/...`. `places`: every folder a link can be made in (homes, sections, mounts).
/// Gives back the folder and the path (inside it) of a file it sent, for the activity log.
/// `works`: whether a link found in a folder may be used now (its maker still may hand it out: control.rs).
pub fn handle(req: Request, places: &[PathBuf], sharing: bool, works: impl Fn(&Path, &crate::store::Link) -> bool) -> Option<(PathBuf, String)> {
    if *req.method() != Method::Get && *req.method() != Method::Head {
        let _ = req.respond(Response::from_string("Only downloads here.").with_status_code(405));
        return None;
    }
    let url = req.url().split('?').next().unwrap_or("").to_string();
    if !sharing {
        respond_page(req, 503, "Sharing is off", "<h1>Sharing is switched off</h1><p>The links are kept, but nobody can use them right now.</p>");
        return None;
    }
    let mut parts = url.trim_start_matches('/').splitn(3, '/');
    if parts.next() != Some("s") {
        not_found(req);
        return None;
    }
    let token = parts.next().unwrap_or("").to_string();
    let rest = parts.next().unwrap_or("").to_string();

    let found = if token.len() == TOKEN_LENGTH && token.chars().all(|c| c.is_ascii_alphanumeric()) {
        places.iter().filter(|home| may_hold(home, &token)).find_map(|home| Meta::load(home).links.into_iter().find(|l| l.token == token).map(|l| (home.clone(), l)))
    } else {
        None
    };
    // (A link whose maker may no longer hand it out doesn't work, as long as that lasts.)
    let Some((home, link)) = found.filter(|(home, link)| works(home, link)) else {
        not_found(req);
        return None;
    };
    if link.expired(model::now()) {
        respond_page(req, 410, "Link ended", "<h1>This link has ended</h1><p>Ask the person who sent it for a new one.</p>");
        return None;
    }
    let Some(target) = inside(&home, &model::abs(&home, &link.path)) else {
        not_found(req);
        return None;
    };
    let name = Some(model::shown_name(&target)).filter(|n| !n.is_empty()).unwrap_or_else(|| "file".into());
    let count = |_: ()| {
        let _ = crate::with_meta(&home, |meta| {
            if let Some(l) = meta.links.iter_mut().find(|l| l.token == token) {
                l.downloads += 1;
            }
        });
    };

    if target.is_file() {
        if rest == "download" {
            let again = crate::parts::goes_on(&req, &format!("{token} {}", crate::log::address(&req)), &target);
            if !again {
                count(());
            }
            send_file(req, &target, &name);
            return (!again).then(|| (home.clone(), model::rel(&home.canonicalize().unwrap_or_else(|_| home.clone()), &target)));
        }
        if !rest.is_empty() {
            not_found(req);
            return None;
        }
        let size = model::Entry::from_path(&target).map(|e| e.size).unwrap_or(0);
        let body = format!("<h1>{}</h1><p>{}</p><a class=\"btn\" href=\"/s/{}/download\">Download</a>", esc(&name), model::human_size(size), esc(&token));
        respond_page(req, 200, &esc(&name), &body);
        return None;
    }

    // A shared folder: its files, each with its own download.
    if let Some(inner) = rest.strip_prefix("f/") {
        let wanted = model::abs(&target, &url_decode(inner));
        return match inside(&target, &wanted) {
            Some(p) if p.is_file() => {
                let again = crate::parts::goes_on(&req, &format!("{token} {}", crate::log::address(&req)), &p);
                if !again {
                    count(());
                }
                let n = model::shown_name(&p);
                send_file(req, &p, &n);
                (!again).then(|| (home.clone(), model::rel(&home.canonicalize().unwrap_or_else(|_| home.clone()), &p)))
            }
            _ => {
                not_found(req);
                None
            }
        };
    }
    if !rest.is_empty() {
        not_found(req);
        return None;
    }
    let mut files: Vec<_> = model::walk(&target, false, LIST_CAP).into_iter().filter(|e| !e.is_dir).collect();
    files.sort_by(|a, b| model::natural_cmp(&model::rel(&target, &a.path), &model::rel(&target, &b.path)));
    let mut list = String::new();
    for f in &files {
        let rel = model::rel(&target, &f.path);
        list.push_str(&format!("<li><a href=\"/s/{}/f/{}\">{}</a><span>{}</span></li>", esc(&token), url_encode(&rel), esc(&rel), model::human_size(f.size)));
    }
    let body = if files.is_empty() {
        format!("<h1>{}</h1><p>This folder is empty.</p>", esc(&name))
    } else {
        format!("<h1>{}</h1><p>{} files</p><ul>{list}</ul>", esc(&name), files.len())
    };
    respond_page(req, 200, &esc(&name), &body);
    None
}
