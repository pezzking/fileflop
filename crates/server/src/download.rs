//! Downloads from the signed-in page that are got ready first: `POST /api/download` checks the things like
//! any download and answers with a ticket; `GET /api/ticket/<ticket>` then hands out the file or a zip,
//! encrypted (AES-256) when asked. A ticket works once, for a minute, in the session that asked for it,
//! and it holds the password only in memory: no password is ever in an address, a log or an error.
//!
//! Also here: zip files sent as they are made (`send_zip`), for folder downloads too.

pub(crate) mod archive;

pub fn watch_archives() {
    let _ = std::thread::Builder::new().name("fileflop-archives".into()).spawn(|| loop {
        std::thread::sleep(Duration::from_secs(60));
        // Release unused passwords and session identifiers even when no new tickets arrive.
        TICKETS.lock().unwrap().retain(|_, t| t.made.elapsed() < TICKET_LIFE);
        archive::clean();
    });
}

use crate::accounts::User;
use crate::api::{need, place_and_path, rights, Place, NO_DOWNLOAD};
use crate::http::{self, json, problem, read_json, respond, Answer, App};
use crate::ops::{self, ZipItem};
use crate::store;
use fileflop_shared::api::{DownloadAsk, DownloadReady, ZipPassword, ZIP_PASSWORD_MAX, ZIP_PASSWORD_MIN};
use fileflop_shared::meta::EncryptDownloads;
use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use std::rc::Rc;
use std::time::{Duration, Instant};
use tiny_http::{Method, Request};

/// How long a ticket waits to be used.
const TICKET_LIFE: Duration = Duration::from_secs(60);
/// Tickets one person may have waiting at once.
const MOST_TICKETS: usize = 20;
/// A password Fileflop makes: this many characters, from letters and digits that can't be mistaken for
/// one another (no 0 O o, 1 l I).
pub const MADE_LENGTH: usize = 24;
pub const MADE_ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnpqrstuvwxyz23456789";
/// A zip is sent in pieces of about this size.
const PIECE: usize = 64 * 1024;

const NO_DEFAULT: &str = "You have no default password. Type one, or let Fileflop make one.";

struct Ticket {
    user: String,
    session: String,
    root: String,
    paths: Vec<String>,
    name: String,
    /// Some: the zip is encrypted with it.
    password: Option<String>,
    /// A zip (several things, a folder, or encrypted); else the one file as it is.
    zipped: bool,
    made: Instant,
}

static TICKETS: LazyLock<Mutex<HashMap<String, Ticket>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

/// Makes every waiting ticket older (for the checks: a minute is long to wait).
#[cfg(test)]
pub fn age_tickets(by: Duration) {
    for t in TICKETS.lock().unwrap().values_mut() {
        t.made = t.made.checked_sub(by).unwrap_or(t.made);
    }
}

/// A strong password from the system's random source; refused when that can't be read.
pub fn make_password() -> Result<String, String> {
    let mut out = String::new();
    let mut buf = [0u8; 64];
    // (Bytes past the last whole round of the alphabet are skipped, so every character is equally likely.)
    let fair = 256 - 256 % MADE_ALPHABET.len();
    while out.len() < MADE_LENGTH {
        getrandom::fill(&mut buf).map_err(|_| "The server couldn't make a password. Type one instead.".to_string())?;
        for b in buf.iter().filter(|b| usize::from(**b) < fair) {
            if out.len() < MADE_LENGTH {
                out.push(MADE_ALPHABET[usize::from(*b) % MADE_ALPHABET.len()] as char);
            }
        }
    }
    Ok(out)
}

/// A password a person typed is fit to use (the words never hold it).
pub fn check_password(p: &str) -> Result<(), String> {
    let n = p.chars().count();
    if n < ZIP_PASSWORD_MIN {
        return Err(format!("The password needs at least {ZIP_PASSWORD_MIN} characters."));
    }
    if n > ZIP_PASSWORD_MAX {
        return Err(format!("The password may have at most {ZIP_PASSWORD_MAX} characters."));
    }
    if p.chars().any(char::is_control) {
        return Err("The password can't hold line breaks or tabs.".into());
    }
    Ok(())
}

/// The things a download names, each checked like any download: in the person's places, with links
/// followed, and only with the right to download.
fn found(app: &App, user: &User, root: &str, paths: &[String]) -> Result<Vec<(Rc<Place>, PathBuf)>, Answer> {
    need(rights(app, user).download, NO_DOWNLOAD)?;
    if paths.is_empty() {
        return Err(problem(400, "Nothing to download."));
    }
    if paths.len() > 10_000 {
        return Err(problem(400, "That is too many things at once."));
    }
    // A collection can span places. Resolve those entries individually, including share checks.
    if root.starts_with(fileflop_shared::collections::ROOT_MARK) {
        return paths.iter().map(|path| {
            let (place, real) = place_and_path(app, user, root, path)?;
            Ok((Rc::new(place), real))
        }).collect();
    }
    // Resolve the root once per request, then check every path against it. Redemption and
    // archive resume call this again so they still see permission changes.
    let place = Rc::new(crate::api::place(app, user, root)?);
    paths.iter().map(|path| Ok((Rc::clone(&place), place.find(path)?))).collect()
}

/// A thing's name as the person sees it: a place's own folder by the place's name.
fn shown_name(p: &Place, path: &Path) -> String {
    if path == p.folder {
        p.root.name.clone()
    } else {
        Some(crate::model::shown_name(path)).filter(|n| !n.is_empty()).unwrap_or_else(|| p.root.name.clone())
    }
}

/// `POST /api/download`.
pub fn prepare(mut req: Request, app: &App, user: &User) {
    let Some(session) = http::session_of(&req) else {
        return respond(req, problem(401, "Please sign in again."));
    };
    let r = (|| {
        let ask: DownloadAsk = read_json(&mut req)?;
        let things = found(app, user, &ask.root, &ask.paths)?;
        let several = things.len() > 1 || things.iter().any(|(_, p)| p.is_dir());
        let encrypt = ask.encrypt.unwrap_or_else(|| match store::load_prefs(&user.id).encrypt {
            EncryptDownloads::All => true,
            EncryptDownloads::Zips => several,
            EncryptDownloads::Never | EncryptDownloads::Ask => false,
        });
        let (password, made) = if !encrypt {
            (None, None)
        } else {
            match ask.password {
                ZipPassword::Mine => (Some(store::zip_password(&user.id).ok_or_else(|| problem(400, NO_DEFAULT))?), None),
                ZipPassword::Typed(p) => {
                    check_password(&p).map_err(|e| problem(400, &e))?;
                    (Some(p), None)
                }
                ZipPassword::Generate => {
                    let p = make_password().map_err(|e| problem(500, &e))?;
                    (Some(p.clone()), Some(p))
                }
            }
        };
        let zipped = encrypt || several;
        let (p, first) = &things[0];
        let name = if !zipped {
            shown_name(p, first)
        } else if things.len() == 1 {
            format!("{}.zip", shown_name(p, first))
        } else {
            // Several things: named after the folder they are in.
            let parent = first.parent().filter(|d| d.starts_with(&p.folder)).unwrap_or(&p.folder);
            format!("{}.zip", shown_name(p, parent))
        };
        let id = format!("{}{}", crate::share::new_token(), crate::share::new_token());
        if id.len() < 2 * crate::share::TOKEN_LENGTH {
            return Err(problem(500, "The server couldn't get the download ready. Try again."));
        }
        let mut tickets = TICKETS.lock().unwrap();
        tickets.retain(|_, t| t.made.elapsed() < TICKET_LIFE);
        if tickets.values().filter(|t| t.user == user.id).count() >= MOST_TICKETS {
            return Err(problem(429, "Too many downloads are waiting to start. Wait a minute and try again."));
        }
        tickets.insert(id.clone(), Ticket { user: user.id.clone(), session: session.clone(), root: ask.root, paths: ask.paths, name: name.clone(), password, zipped, made: Instant::now() });
        Ok(DownloadReady { ticket: id, name, encrypted: encrypt, password: made })
    })();
    match r {
        Ok(ready) => respond(req, json(&ready)),
        Err(a) => respond(req, a),
    }
}

/// `GET /api/ticket/<ticket>`: the download, once. A ticket that is unknown, used, too old or of another
/// session is "not there".
pub fn redeem(req: Request, app: &App, user: &User, id: &str) {
    let Some(req) = archive::resume(req, app, user) else { return };
    let ticket = TICKETS.lock().unwrap().remove(id);
    let session = http::session_of(&req);
    let Some(t) = ticket.filter(|t| t.made.elapsed() < TICKET_LIFE && t.user == user.id && Some(&t.session) == session.as_ref()) else {
        return respond(req, problem(404, "That download has ended. Start it again."));
    };
    // Checked again: the rights or the things may have changed meanwhile.
    let things = match found(app, user, &t.root, &t.paths) {
        Ok(x) => x,
        Err(a) => return respond(req, a),
    };
    for (p, path) in &things {
        if p.lent() {
            crate::collection_share::noted(user, p, path, false);
        } else {
            crate::log::file(user, crate::log::Kind::Download, &crate::log::shown_place(&p.root), &p.virt(path).to_string_lossy());
        }
    }
    if !t.zipped {
        return crate::share::send_file(req, &things[0].1, &t.name);
    }
    let items: Vec<ZipItem> = things.into_iter().map(|(p, path)| ZipItem { hidden: !p.lent(), path, within: p.folder.clone() }).collect();
    archive::send(req, user, t.root, t.paths, t.name, items, t.password);
}

/// Hands out a zip of `items` while it is made: it starts at once, and nothing is kept on disk. Should
/// something go wrong part way, the answer is cut off in a way the browser sees as a failed download, not
/// as a whole (but short) zip file.
pub fn send_zip(req: Request, name: &str, items: &[ZipItem], password: Option<&str>) {
    // (On a thread of its own: door.rs.)
    let (name, items, password) = (name.to_string(), items.to_vec(), password.map(str::to_string));
    crate::door::long(req, move |req| zip_now(req, &name, &items, password.as_deref()));
}

fn zip_now(req: Request, name: &str, items: &[ZipItem], password: Option<&str>) {
    // (HTTP/1.0 knows no pieces: there the end of the connection is the end of the file.)
    let pieces = *req.http_version() > (1, 0);
    let head_only = *req.method() == Method::Head;
    let mut out = req.into_writer();
    let head = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/zip\r\nContent-Disposition: {}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\nX-Frame-Options: DENY\r\n{}Connection: close\r\n\r\n",
        crate::share::attachment(name),
        if pieces { "Transfer-Encoding: chunked\r\n" } else { "" }
    );
    if out.write_all(head.as_bytes()).and_then(|_| out.flush()).is_err() || head_only {
        return;
    }
    let mut body = Pieces { transfer: crate::performance::DOWNLOAD.start(), out, buf: Vec::with_capacity(PIECE), framed: pieces };
    match ops::zip_stream(items, &mut body, password) {
        Ok(_) => body.end(),
        Err(e) => {
            eprintln!("fileflop: a zip download stopped part way: {e}");
            body.fail();
        }
    }
}

/// What a zip is written into: the answer, in pieces ("chunked").
struct Pieces {
    transfer: crate::performance::Transfer,
    out: Box<dyn Write + Send>,
    buf: Vec<u8>,
    framed: bool,
}

impl Pieces {
    fn send(&mut self) -> std::io::Result<()> {
        if self.buf.is_empty() {
            return Ok(());
        }
        if self.framed {
            write!(self.out, "{:x}\r\n", self.buf.len())?;
            self.out.write_all(&self.buf)?;
            self.out.write_all(b"\r\n")?;
        } else {
            self.out.write_all(&self.buf)?;
        }
        self.transfer.bytes += self.buf.len() as u64;
        self.buf.clear();
        self.out.flush()
    }

    /// The whole zip went out: the last piece, and the mark of the end.
    fn end(mut self) {
        self.transfer.complete = self.send().is_ok()
            && (!self.framed || self.out.write_all(b"0\r\n\r\n").and_then(|_| self.out.flush()).is_ok());
    }

    /// It didn't: instead of the mark of the end, a piece that can't be read, so the browser drops the
    /// download (and the connection) rather than keep a zip that ends too soon.
    fn fail(mut self) {
        self.buf.clear();
        // (Without pieces nothing can be said: the connection simply ends.)
        if self.framed {
            let _ = self.out.write_all(b"stop\r\n").and_then(|_| self.out.flush());
        }
    }
}

impl Write for Pieces {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        self.buf.extend_from_slice(data);
        if self.buf.len() >= PIECE {
            self.send()?;
        }
        Ok(data.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_made_password_is_long_and_has_no_look_alikes() {
        let mut seen = std::collections::HashSet::new();
        for _ in 0..200 {
            let p = make_password().unwrap();
            assert_eq!(p.len(), MADE_LENGTH);
            assert!(p.len() >= 20);
            assert!(p.bytes().all(|b| MADE_ALPHABET.contains(&b)), "{p}");
            assert!(!p.chars().any(|c| "0Oo1lI".contains(c)), "{p}");
            assert!(seen.insert(p), "never the same twice");
        }
        assert!(check_password(&make_password().unwrap()).is_ok());
    }

    #[test]
    fn a_typed_password_is_checked_without_repeating_it() {
        for bad in ["", "short", "seven77", "line\nbreak here", &"x".repeat(ZIP_PASSWORD_MAX + 1)] {
            let e = check_password(bad).unwrap_err();
            assert!(bad.is_empty() || !e.contains(bad), "{e}");
        }
        assert!(check_password("eight888").is_ok());
        assert!(check_password("a long pass phrase with spaces").is_ok());
    }

    #[test]
    fn a_failed_zip_ends_with_a_piece_that_cannot_be_read() {
        let out: std::sync::Arc<Mutex<Vec<u8>>> = Default::default();
        struct Into(std::sync::Arc<Mutex<Vec<u8>>>);
        impl Write for Into {
            fn write(&mut self, d: &[u8]) -> std::io::Result<usize> {
                self.0.lock().unwrap().extend_from_slice(d);
                Ok(d.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let mut p = Pieces { transfer: crate::performance::DOWNLOAD.start(), out: Box::new(Into(out.clone())), buf: Vec::new(), framed: true };
        p.write_all(b"hello").unwrap();
        p.send().unwrap();
        p.write_all(b"more").unwrap();
        p.fail();
        assert_eq!(&*out.lock().unwrap(), b"5\r\nhello\r\nstop\r\n");
        let mut p = Pieces { transfer: crate::performance::DOWNLOAD.start(), out: Box::new(Into(out.clone())), buf: Vec::new(), framed: true };
        out.lock().unwrap().clear();
        p.write_all(b"abc").unwrap();
        p.end();
        assert_eq!(&*out.lock().unwrap(), b"3\r\nabc\r\n0\r\n\r\n");
        // Without pieces (HTTP/1.0) a failure adds nothing: the connection just ends.
        out.lock().unwrap().clear();
        let mut p = Pieces { transfer: crate::performance::DOWNLOAD.start(), out: Box::new(Into(out.clone())), buf: Vec::new(), framed: false };
        p.write_all(b"abc").unwrap();
        p.send().unwrap();
        p.fail();
        assert_eq!(&*out.lock().unwrap(), b"abc");
    }
}
