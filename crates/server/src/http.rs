//! The web server: who is signed in, the page's files, and handing each request to the right place.

use crate::accounts::{Accounts, User};
use crate::share::{header, url_decode};
use crate::sessions::{Sessions, SESSION_SECONDS};
use crate::store;
use crate::thumbs::Helpers;
use fileflop_shared::api::CHANGE_HEADER;
use fileflop_shared::meta::ServerSettings;
use std::collections::HashMap;
use std::io::Read;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tiny_http::{Method, Request, Response, Server};

/// Requests handled at the same time.
pub(crate) const WORKERS: usize = 16;
pub(crate) const QUEUE_CAPACITY: usize = 4 * WORKERS;
/// A sign-in lasts this long without being used.
/// A sign-in at the provider has this long to come back.
const PROVIDER_SECONDS: u64 = 600;
/// A JSON request body is at most this big (uploads are not JSON and have no limit here).
pub(crate) const MOST_JSON: u64 = 8 * 1024 * 1024;
const SESSION_COOKIE: &str = "ff_session";
const PROVIDER_COOKIE: &str = "ff_signin";

pub struct Pending {
    pub started: crate::oidc::Started,
    pub expires: u64,
    /// What went wrong, shown on the sign-in screen after the browser came back.
    pub error: Option<String>,
}

/// A lock that a request which failed halfway (a panic) doesn't spoil for everyone after it: the next one takes
/// it as it was left. (`lock()` never fails; it returns a `Result` so it reads like a `Mutex`.)
#[derive(Default)]
pub struct Lock<T>(Mutex<T>);

impl<T> Lock<T> {
    pub const fn new(value: T) -> Lock<T> {
        Lock(Mutex::new(value))
    }

    #[allow(clippy::unnecessary_wraps)]
    #[allow(dead_code, clippy::unnecessary_wraps)]
    pub fn into_inner(self) -> Result<T, std::convert::Infallible> {
        Ok(self.0.into_inner().unwrap_or_else(|p| p.into_inner()))
    }

    pub fn lock(&self) -> Result<std::sync::MutexGuard<'_, T>, std::convert::Infallible> {
        Ok(self.0.lock().unwrap_or_else(|p| p.into_inner()))
    }
}

pub struct App {
    pub accounts: Lock<Accounts>,
    pub settings: Lock<ServerSettings>,
    pub sessions: Lock<Sessions>,
    pub pending: Lock<HashMap<String, Pending>>,
    pub found: Helpers,
    /// The open pages, and what they are told by themselves.
    pub hub: crate::live::Hub,
    /// The Scratchpad's pads that are open.
    pub pads: crate::pads::Pads,
    pub web_dir: PathBuf,
    pub public_url: String,
    /// The mails waiting to be sent, and the mail log.
    pub mail: crate::mail::Mailer,
    /// The index for searching inside files.
    pub search: crate::search::Search,
    /// Encrypting and decrypting what is already there (convert.rs).
    pub convert: crate::convert::Convert,
    /// The key files are encrypted with, when the server was given one (sealed.rs).
    pub keys: crate::sealed::Keys,
}

impl App {
    pub fn helpers(&self) -> Helpers {
        let s = self.settings.lock().unwrap().clone();
        self.found.allowed(|k| s.helper_allowed(k))
    }

    pub fn secure(&self) -> bool {
        self.public_url.starts_with("https://")
    }

}

fn address() -> String {
    std::env::var("FILEFLOP_ADDR").unwrap_or_else(|_| "0.0.0.0:8080".into())
}

/// The health check of the image: asks this machine's server for /healthz.
pub fn healthy() -> bool {
    use std::io::Write;
    let port = address().rsplit(':').next().and_then(|p| p.parse::<u16>().ok()).unwrap_or(8080);
    let Ok(mut s) = std::net::TcpStream::connect_timeout(&std::net::SocketAddr::from(([127, 0, 0, 1], port)), std::time::Duration::from_secs(2)) else { return false };
    let _ = s.set_read_timeout(Some(std::time::Duration::from_secs(2)));
    if s.write_all(b"GET /healthz HTTP/1.0\r\nHost: localhost\r\n\r\n").is_err() {
        return false;
    }
    let mut answer = String::new();
    let _ = s.read_to_string(&mut answer);
    answer.starts_with("HTTP/1.1 200") || answer.starts_with("HTTP/1.0 200")
}

pub fn serve() -> Result<(), String> {
    // A failure inside the server says only where it was: its message could hold what a request carried.
    std::panic::set_hook(Box::new(|info| {
        let at = info.location().map(|l| format!("{}:{}", l.file(), l.line())).unwrap_or_default();
        eprintln!("fileflop: something went wrong inside the server ({at})");
    }));
    serve_with(crate::env::Env::of_process())
}

/// Serves with settings from `env` (sign-in, e-mail, sections, mounts, the first admin's password) instead
/// of the process's own: the whole-server test gives a made-up one.
pub fn serve_with(env: crate::env::Env) -> Result<(), String> {
    let (_, workers) = start(&address(), false, &env)?;
    for w in workers {
        let _ = w.join();
    }
    Ok(())
}

/// Starts answering on `addr` and gives back the port and the threads that answer.
///
/// `alone`: a server for this computer only, as the picture program starts one: its own address is the
/// one people are told, and no account is made from the environment.
/// `env`: the settings given by the environment (env.rs).
pub fn start(addr: &str, alone: bool, env: &crate::env::Env) -> Result<(u16, Vec<std::thread::JoinHandle<()>>), String> {
    // Listen first: a start that fails (the port is taken) leaves no folders behind.
    let server = Arc::new(Server::http(addr).map_err(|e| format!("can't listen on {addr}: {e}"))?);
    let port = server.server_addr().to_ip().map(|a| a.port()).unwrap_or(0);
    let data = store::data_dir();
    for d in [store::config_dir(), store::homes_dir(), store::work_dir()] {
        std::fs::create_dir_all(&d).map_err(|e| format!("{} can't be made: {e}", d.display()))?;
    }
    // Scratch files of a run that ended badly.
    if let Ok(rd) = std::fs::read_dir(store::work_dir()) {
        for item in rd.flatten() {
            let _ = std::fs::remove_dir_all(item.path()).or_else(|_| std::fs::remove_file(item.path()));
        }
    }
    // A secret's file that can't be read stops the start: better than running without it.
    crate::env::files_readable(env)?;
    // The key for encrypting files, before anything of Fileflop's own is read: the accounts and the rest are
    // kept sealed with it. A key file that is named but can't be used stops the start.
    let (keys, said) = crate::sealed::Keys::from_files(env.plain(crate::sealed::KEY_FILE), env.plain(crate::sealed::OLD_KEY_FILES), &store::config_dir())?;
    for line in &said {
        eprintln!("fileflop: {line}");
    }
    crate::sealed::set_keys(keys.clone());
    fileflop_shared::meta::set_own_io(fileflop_shared::meta::OwnIo { read: crate::sealed::own_text_checked, write: |p, text| crate::sealed::own_write(p, text.as_bytes()) });
    // Uploads in pieces left unfinished for days go, now and every hour (upload_pieces.rs).
    crate::upload_pieces::watch();
    crate::download::watch_archives();
    let mut accounts = Accounts::load_checked().map_err(|e| format!("{e} Fileflop doesn't start."))?;
    if accounts.users.is_empty() && !alone {
        // The first admin can be made from the environment (the image's way of starting ready).
        // (Also from a file: FILEFLOP_ADMIN_PASSWORD_FILE.)
        match env.value("FILEFLOP_ADMIN_PASSWORD") {
            Ok(Some(pw)) => {
                let user = accounts.add_user("admin", "", Some(&pw), crate::accounts::Role::Admin, None, &store::homes_dir())?;
                let _ = std::fs::create_dir_all(&user.home);
                accounts.save()?;
                eprintln!("fileflop: made the first admin, \"admin\", with the password from FILEFLOP_ADMIN_PASSWORD");
            }
            Ok(None) => {}
            Err(e) => eprintln!("fileflop: {e}"),
        }
    }
    // Sign-in, e-mail, sections and mounts from the environment: it wins at every start.
    let applied = crate::env::apply(&mut accounts, env);
    // Storage members add: only outside this network, unless the environment allows inside too (remote.rs).
    crate::remote::MEMBERS_PRIVATE.store(crate::env::members_storage_private(env), std::sync::atomic::Ordering::Relaxed);
    // People's files in mounted sources, where the environment's mounts are now (homes.rs).
    crate::homes::settle(&mut accounts);
    for line in &applied.lines {
        eprintln!("{line}");
    }
    if applied.save {
        accounts.save()?;
    }
    accounts.page_switches();
    if crate::env::encrypt_own(&mut accounts, &env)? | accounts.remember_sealed() {
        accounts.save()?;
    }
    accounts.sync_sealed_roots();
    // With a key: what was kept readable until now is sealed at this start (sealed.rs, "what Fileflop keeps
    // itself"). The small pictures and the words for searching can be many: those in their own time.
    if crate::sealed::own_can_seal() {
        if crate::store::accounts_path().is_some_and(|p| p.is_file() && !crate::sealed::starts_sealed(&p)) {
            accounts.save()?;
        }
        let (files, _) = crate::convert::own_files(&accounts);
        let n = crate::sealed::seal_own(&files, &[store::pads_dir()]);
        if n > 0 {
            eprintln!("fileflop: Encryption: {n} of Fileflop's own files (accounts, settings, notes, pads) were readable and are encrypted now.");
        }
        let later: Vec<PathBuf> = store::cache_path().into_iter().chain([store::index_dir(), crate::converted::dir()]).collect();
        std::thread::spawn(move || {
            crate::sealed::seal_own(&[], &later);
        });
    }
    if let Err(why) = keys.for_sealing() {
        for m in accounts.mounts.iter().filter(|m| m.encrypt) {
            eprintln!("fileflop: \"{}\" is set to encrypt what is put there, and can't: nothing can be sent to it. {why}", m.name);
        }
        for s in accounts.sections.iter().filter(|s| s.encrypt) {
            eprintln!("fileflop: \"{}\" is set to encrypt what is put there, and can't: nothing can be added to it. {why}", s.name);
        }
        if accounts.encrypt_users {
            eprintln!("fileflop: Users are set to be encrypted, and files can't be: nothing can be added to people's own files. {why}");
        }
        if accounts.encrypt_own {
            eprintln!("fileflop: {} is set, and files can't be encrypted: nothing can be added to people's own files or to Fileflop's sections. {why}", crate::env::ENCRYPT_FILES);
        }
    }
    let web_dir = std::env::var_os("FILEFLOP_WEB").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("target/web"));
    let public_url = if alone {
        format!("http://127.0.0.1:{port}")
    } else {
        std::env::var("FILEFLOP_PUBLIC_URL").map(|u| u.trim_end_matches('/').to_string()).unwrap_or_else(|_| "http://localhost:8080".into())
    };
    let app = Arc::new(App {
        accounts: Lock::new(accounts),
        settings: Lock::new(store::load_settings()),
        sessions: Lock::new(Sessions::open(store::config_dir().join("sessions.json"), now())),
        pending: Lock::new(HashMap::new()),
        found: Helpers::detect(),
        hub: Default::default(),
        pads: Default::default(),
        web_dir,
        public_url,
        mail: if alone { crate::mail::Mailer::silent() } else { Default::default() },
        search: crate::search::Search::new(&data),
        convert: Default::default(),
        keys,
    });
    // (The mail log's place is fixed now, on this thread.)
    app.mail.log_path();
    if !alone {
        eprintln!("fileflop {}: listening on {addr}, data in {}, page from {}", env!("CARGO_PKG_VERSION"), data.display(), app.web_dir.display());
    }
    crate::live::watch(app.clone());
    crate::pads::watch(app.clone());
    crate::search::start(app.clone());
    crate::meaning::start(app.clone());
    crate::convert::start(app.clone());
    // What takes the room, for the Overview (usage.rs); the data folder is worked out on this thread.
    crate::usage::start(app.clone(), data.clone());
    // `FILEFLOP_LDAP_SYNC_HOURS` (sync.rs).
    if !alone {
        let hours = crate::sync::hours(env);
        crate::users::SYNC_HOURS.store(hours, std::sync::atomic::Ordering::Relaxed);
        crate::sync::schedule(app.clone(), hours);
    }
    // The web editors' big files, packed once so browsers fetch a quarter of them.
    crate::editors::pack_all();
    if !alone {
        crate::mail::watch(app.clone());
        crate::newer::watch(app.clone());
    }
    // One thread takes every request (door.rs): the health check is answered there; a request whose body is
    // in goes to the workers; one whose body is still coming gets a thread of its own.
    let (to_workers, queue) = std::sync::mpsc::sync_channel::<(Request, std::time::Instant)>(QUEUE_CAPACITY);
    let queue = Arc::new(Mutex::new(queue));
    let mut workers = Vec::new();
    for _ in 0..WORKERS {
        let (queue, app) = (queue.clone(), app.clone());
        workers.push(std::thread::spawn(move || loop {
            let next = queue.lock().unwrap_or_else(|p| p.into_inner()).recv();
            let Ok((req, queued)) = next else { return };
            use crate::performance as perf;
            use std::sync::atomic::Ordering::Relaxed;
            perf::QUEUED.fetch_sub(1, Relaxed);
            perf::WAIT.record(queued.elapsed());
            perf::ACTIVE.fetch_add(1, Relaxed);
            let _timer = perf::WORK.time();
            guarded(|| handle(req, &app));
            perf::ACTIVE.fetch_sub(1, Relaxed);
        }));
    }
    {
        let app = app.clone();
        workers.push(std::thread::spawn(move || crate::door::door(&server, &app, &to_workers)));
    }
    Ok((port, workers))
}

/// Runs one request's work. A panic in it ends only that request (a request dropped unanswered is answered
/// 500), never the thread, and the locks it held stay usable (`Lock`).
pub(crate) fn guarded(work: impl FnOnce()) {
    if std::panic::catch_unwind(std::panic::AssertUnwindSafe(work)).is_err() {
        eprintln!("fileflop: a request failed inside the server and was answered with an error");
    }
}

// ───────────────────────── small helpers ─────────────────────────

pub fn now() -> u64 {
    crate::model::now()
}

/// The value of a query parameter.
pub fn query(req: &Request, name: &str) -> Option<String> {
    let q = req.url().split_once('?')?.1;
    q.split('&').filter_map(|pair| pair.split_once('=')).find(|(k, _)| *k == name).map(|(_, v)| url_decode(&v.replace('+', " ")))
}

pub fn cookie(req: &Request, name: &str) -> Option<String> {
    req.headers().iter().filter(|h| h.field.equiv("Cookie")).flat_map(|h| h.value.as_str().split(';')).filter_map(|c| c.trim().split_once('=')).find(|(k, _)| *k == name).map(|(_, v)| v.to_string())
}

fn has_header(req: &Request, name: &'static str) -> bool {
    req.headers().iter().any(|h| h.field.equiv(name))
}

pub type Answer = Response<std::io::Cursor<Vec<u8>>>;

fn hardened<R: Read>(r: Response<R>) -> Response<R> {
    // (An answer that says itself who may frame it keeps that: only a PDF the page shows, `api::send_inline_from`.)
    let framed = r.headers().iter().any(|h| h.field.equiv("X-Frame-Options"));
    let r = r.with_header(header("X-Content-Type-Options", "nosniff")).with_header(header("Referrer-Policy", "no-referrer"));
    if framed {
        r
    } else {
        r.with_header(header("X-Frame-Options", "DENY"))
    }
}

thread_local! {
    /// Whether the browser of the request this worker is answering takes packed (gzip) answers.
    static TAKES_GZIP: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// An answer smaller than this goes as it is: packing it would win nothing.
const WORTH_PACKING: usize = 1400;

/// Whether the browser takes answers packed in this way.
fn takes(req: &Request, way: &str) -> bool {
    req.headers().iter().filter(|h| h.field.equiv("Accept-Encoding")).any(|h| takes_way(h.value.as_str(), way))
}

fn takes_way(accepts: &str, way: &str) -> bool {
    accepts.split(',').any(|a| {
        let mut parts = a.split(';').map(str::trim);
        let refused = |q: &str| q.strip_prefix("q=").and_then(|n| n.parse::<f32>().ok()) == Some(0.0);
        parts.next().is_some_and(|w| w.eq_ignore_ascii_case(way)) && !parts.any(refused)
    })
}

fn gzip(body: &[u8]) -> Option<Vec<u8>> {
    use std::io::Write;
    let mut e = flate2::write::GzEncoder::new(Vec::with_capacity(body.len() / 8), flate2::Compression::fast());
    e.write_all(body).ok()?;
    e.finish().ok()
}

/// An answer for the page, packed when that is worth it: a long list of files becomes ten times smaller.
pub fn json<T: serde::Serialize>(value: &T) -> Answer {
    let body = serde_json::to_vec(value).unwrap_or_default();
    let packed = (body.len() >= WORTH_PACKING && TAKES_GZIP.get()).then(|| gzip(&body)).flatten();
    let r = match packed {
        Some(small) => Response::from_data(small).with_header(header("Content-Encoding", "gzip")),
        None => Response::from_data(body),
    };
    r.with_header(header("Content-Type", "application/json")).with_header(header("Cache-Control", "no-store")).with_header(header("Vary", "Accept-Encoding"))
}

/// A refusal with a sentence the page shows as it is.
pub fn problem(status: u16, text: &str) -> Answer {
    Response::from_data(text.as_bytes().to_vec()).with_status_code(status).with_header(header("Content-Type", "text/plain; charset=utf-8")).with_header(header("Cache-Control", "no-store"))
}

pub fn read_json<T: serde::de::DeserializeOwned>(req: &mut Request) -> Result<T, Answer> {
    let body = crate::door::read_body(req, MOST_JSON)?;
    if body.len() as u64 > MOST_JSON {
        return Err(problem(413, "The request is too big."));
    }
    serde_json::from_slice(&body).map_err(|_| problem(400, "The request couldn't be read."))
}

fn redirect(to: &str) -> Answer {
    Response::from_data(Vec::new()).with_status_code(303).with_header(header("Location", to)).with_header(header("Cache-Control", "no-store"))
}

pub fn session_cookie(app: &App, token: &str, seconds: u64) -> tiny_http::Header {
    let secure = if app.secure() { "; Secure" } else { "" };
    header("Set-Cookie", &format!("{SESSION_COOKIE}={token}; Path=/; HttpOnly; SameSite=Strict; Max-Age={seconds}{secure}"))
}

/// Signs a person in: a new session, and the cookie that carries it. Every way in comes through here, so
/// the person's last sign-in is written here. (Called without holding the accounts.)
pub fn start_session(app: &App, user: &str) -> tiny_http::Header {
    {
        let mut a = app.accounts.lock().unwrap();
        a.signed_in_now(user);
        // (Not being able to write the time down is no reason to keep someone out.)
        let _ = a.save();
    }
    let token = format!("{}{}", crate::share::new_token(), crate::share::new_token());
    app.sessions.lock().unwrap().start(&token, user, now());
    session_cookie(app, &token, SESSION_SECONDS)
}

pub fn end_session(app: &App, req: &Request) -> tiny_http::Header {
    if let Some(token) = cookie(req, SESSION_COOKIE) {
        app.sessions.lock().unwrap().end(&token);
        app.hub.end_session(&token);
    }
    session_cookie(app, "", 0)
}

/// The session a request came with (its cookie), signed in or not.
pub fn session_of(req: &Request) -> Option<String> {
    cookie(req, SESSION_COOKIE)
}

/// Who sent this request: a signed-in person whose account still works.
pub fn signed_in(app: &App, req: &Request) -> Option<User> {
    let token = cookie(req, SESSION_COOKIE)?;
    let id = app.sessions.lock().unwrap().user_of(&token, now())?;
    // Switched off or past its last day: the session is worth nothing any more.
    app.accounts.lock().unwrap().user(&id).filter(|u| u.works()).cloned()
}

// ───────────────────────── the page ─────────────────────────

fn content_type(name: &str) -> &'static str {
    match name.rsplit('.').next().unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "js" => "text/javascript; charset=utf-8",
        "wasm" => "application/wasm",
        "css" => "text/css; charset=utf-8",
        "png" => "image/png",
        "svg" => "image/svg+xml",
        "ico" => "image/x-icon",
        _ => "application/octet-stream",
    }
}

/// What marks the page as it is now: another once its script, its WebAssembly or `start.js` is another.
/// `index.html` names them with it ("?v=…"), so a browser or a proxy that keeps them longer than it is told
/// (Cloudflare makes it hours for scripts) never brings parts of two versions together.
fn page_mark(web: &std::path::Path) -> String {
    use sha2::Digest;
    let mut all = sha2::Sha256::new();
    for name in ["index.html", "start.js", "fileflop_web.js", "fileflop_web_bg.wasm"] {
        all.update(std::fs::metadata(web.join(name)).map(|md| crate::editors::stamp_of(&md)).unwrap_or_default());
        all.update(b"/");
    }
    all.finalize().iter().take(8).map(|b| format!("{b:02x}")).collect()
}

/// The page's own files: only names made of plain characters, only from the page's folder.
fn page_file(req: Request, app: &App, name: &str) {
    let ok = !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.')) && !name.starts_with('.');
    let path = app.web_dir.join(name);
    match (ok, std::fs::File::open(&path)) {
        (true, Ok(file)) => {
            // The browser keeps the page and asks each time whether it is still the same one: then a few bytes
            // go over the line instead of all of it.
            let mark = (name == "index.html").then(|| page_mark(&app.web_dir));
            let tag = match &mark {
                Some(m) => format!("\"{m}\""),
                None => file.metadata().map(|md| format!("\"{}\"", crate::editors::stamp_of(&md))).unwrap_or_default(),
            };
            let known = req.headers().iter().filter(|h| h.field.equiv("If-None-Match")).any(|h| h.value.as_str().split(',').any(|t| t.trim().trim_start_matches("W/") == tag));
            if !tag.is_empty() && known {
                let r = Response::from_data(Vec::new()).with_status_code(304).with_header(header("ETag", &tag)).with_header(header("Cache-Control", "no-cache")).with_header(header("Vary", "Accept-Encoding"));
                return respond(req, r);
            }
            if let Some(mark) = mark {
                let Ok(html) = std::fs::read_to_string(&path) else { return respond(req, problem(404, "Not found.")) };
                let r = Response::from_data(html.replace("?v=page", &format!("?v={mark}")).into_bytes())
                    .with_header(header("Content-Type", content_type(name)))
                    .with_header(header("Cache-Control", "no-cache"))
                    .with_header(header("ETag", &tag))
                    .with_header(header("Content-Security-Policy", "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; connect-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'self'"));
                return respond(req, r);
            }
            // The packed copy made with the page (`.br` beside the file), when the browser takes it. (Never one
            // older than the file: then the page was built anew and the copy was left behind.)
            let newer = |f: &std::fs::File| f.metadata().and_then(|m| m.modified()).ok() >= file.metadata().and_then(|m| m.modified()).ok();
            let packed = takes(&req, "br").then(|| std::fs::File::open(app.web_dir.join(format!("{name}.br"))).ok()).flatten().filter(newer);
            let small = packed.is_some();
            let mut r = Response::from_file(packed.unwrap_or(file)).with_header(header("Content-Type", content_type(name))).with_header(header("Cache-Control", "no-cache")).with_header(header("Vary", "Accept-Encoding"));
            if small {
                r = r.with_header(header("Content-Encoding", "br"));
            }
            if !tag.is_empty() {
                r = r.with_header(header("ETag", &tag));
            }
            respond(req, r);
        }
        _ if name == "index.html" => {
            respond(req, problem(503, "The page isn't here: build it first (see docs/DEVELOPING.md), or set FILEFLOP_WEB."));
        }
        _ => {
            respond(req, problem(404, "Not found."));
        }
    }
}

fn logo(req: Request) {
    // (Outside the page nobody's theme is known: Fileflop Night's tile. The tab's icon is chosen: tab_icon.rs.)
    let bytes: &[u8] = include_bytes!("../../../assets/brand/fileflop-night/app-icon-192.png");
    respond(req, Response::from_data(bytes).with_header(header("Content-Type", "image/png")).with_header(header("Cache-Control", "max-age=86400")));
}

// ───────────────────────── signing in at the provider ─────────────────────────

fn redirect_address(app: &App) -> String {
    format!("{}/oidc/callback", app.public_url)
}

fn provider_start(req: Request, app: &App) {
    let config = {
        let a = app.accounts.lock().unwrap();
        a.provider.enabled.then(|| (a.provider.config.clone(), a.groups_scope()))
    };
    // Switched off: nothing is started, and nothing kept.
    let Some((c, groups)) = config else {
        return respond(req, redirect("/"));
    };
    let key = crate::share::new_token();
    let t = now();
    let secure = if app.secure() { "; Secure" } else { "" };
    // (SameSite=Lax: the provider sends the browser back here from its own site.)
    let cookie = header("Set-Cookie", &format!("{PROVIDER_COOKIE}={key}; Path=/; HttpOnly; SameSite=Lax; Max-Age={PROVIDER_SECONDS}{secure}"));
    let started = crate::oidc::start(&c, &redirect_address(app), groups);
    let p = match started {
        Ok(s) => Pending { started: s, expires: t + PROVIDER_SECONDS, error: None },
        Err(e) => Pending { started: crate::oidc::Started::default(), expires: t + PROVIDER_SECONDS, error: Some(e) },
    };
    let to = if p.error.is_none() { p.started.address.clone() } else { "/".to_string() };
    if !remember(&mut app.pending.lock().unwrap(), &key, p, t) {
        return respond(req, problem(503, TOO_MANY_WAITING));
    }
    respond(req, redirect(&to).with_header(cookie));
}

/// Sign-ins at the provider waiting for the browser to come back, at most.
const MOST_PENDING: usize = 10_000;
const TOO_MANY_WAITING: &str = "Too many sign-ins are waiting right now. Please try again in a minute.";

/// Keeps a sign-in that waits for the browser to come back, under a key Fileflop made (`share::new_token`),
/// unless too many wait already. Those whose time is up go first.
fn remember(pending: &mut HashMap<String, Pending>, key: &str, p: Pending, now: u64) -> bool {
    pending.retain(|_, p| p.expires > now);
    let made_here = key.len() == crate::share::TOKEN_LENGTH && key.chars().all(|c| c.is_ascii_alphanumeric());
    if !made_here || pending.len() >= MOST_PENDING {
        return false;
    }
    pending.insert(key.to_string(), p);
    true
}

fn provider_back(req: Request, app: &Arc<App>) {
    let key = cookie(&req, PROVIDER_COOKIE).unwrap_or_default();
    let from = crate::log::address(&req);
    let query = req.url().split_once('?').map(|(_, q)| q.to_string()).unwrap_or_default();
    let started = app.pending.lock().unwrap().remove(&key).filter(|p| p.expires > now() && !p.started.state.is_empty());
    let (on, config, join_claim, username_claim) = {
        let a = app.accounts.lock().unwrap();
        (a.provider.enabled, a.provider.config.clone(), a.join_claim(), a.provider.username_claim_used().to_string())
    };
    // Switched off: nobody signs in this way, and nothing is kept.
    if !on {
        return respond(req, redirect("/"));
    }
    let result = match started {
        None => Err("The sign-in took too long or was started elsewhere. Please try again.".to_string()),
        Some(p) => crate::oidc::finish(&config, &redirect_address(app), &query, &p.started, &join_claim, &username_claim).and_then(|identity| {
            let user = crate::ldap::provider_sign_in(&app.accounts, &identity, &crate::ldap::find_for_join, &store::homes_dir())?;
            // The directory knows more about people than the provider. Someone without a full name yet waits for it;
            // else it is asked beside the sign-in, which then never waits for a directory that is away.
            if crate::accounts::no_real_name(&user) {
                crate::ldap::refresh_details(&app.accounts, &identity, &crate::ldap::find_details);
            } else {
                let app = app.clone();
                std::thread::spawn(move || crate::ldap::refresh_details(&app.accounts, &identity, &crate::ldap::find_details));
            }
            Ok(user)
        }),
    };
    match result {
        Ok(user) => {
            crate::log::signed_in(&user, &from, "at the organisation");
            let c = start_session(app, &user.id);
            respond(req, redirect("/").with_header(c));
        }
        Err(e) => {
            crate::log::refused(&Accounts::default(), "", &from, &crate::log::refusal_detail(&e, "at the organisation"));
            // (Kept for the sign-in screen only under a key of this server's, and only while there is room.)
            remember(&mut app.pending.lock().unwrap(), &key, Pending { started: crate::oidc::Started::default(), expires: now() + PROVIDER_SECONDS, error: Some(e) }, now());
            respond(req, redirect("/"));
        }
    }
}

/// What went wrong at the provider for this browser, once.
pub fn provider_error(app: &App, req: &Request) -> Option<String> {
    let key = cookie(req, PROVIDER_COOKIE)?;
    let mut pending = app.pending.lock().unwrap();
    let error = pending.get(&key)?.error.clone()?;
    pending.remove(&key);
    Some(error)
}

// ───────────────────────── every request ─────────────────────────

/// The page that sent a change, by the name it gave itself, so its own change isn't told back to it.
pub fn page_of(req: &Request) -> String {
    let named = req.headers().iter().find(|h| h.field.equiv(CHANGE_HEADER)).map(|h| h.value.as_str().to_string());
    crate::live::page_name(&named.or_else(|| query(req, "me")).unwrap_or_default())
}

pub(crate) fn handle(req: Request, app: &Arc<App>) {
    TAKES_GZIP.set(takes(&req, "gzip"));
    let path = req.url().split('?').next().unwrap_or("").to_string();
    let method = req.method().clone();
    if path == "/healthz" {
        let _ = req.respond(problem(200, "ok"));
        return;
    }
    if path.starts_with("/s/") {
        let places: Vec<PathBuf> = crate::control::link_places_in_use(&app.accounts.lock().unwrap());
        let sharing = app.settings.lock().unwrap().sharing;
        let from = crate::log::address(&req);
        let works = |folder: &std::path::Path, link: &crate::store::Link| crate::control::link_works(&app.accounts.lock().unwrap(), folder, link);
        if let Some((folder, file)) = crate::share::handle(req, &places, sharing, works) {
            crate::log::link_used(app, &folder, &file, &from);
        }
        return;
    }
    // Agents, through the Model Context Protocol: with a key only, never a session cookie (mcp.rs).
    if path == "/mcp" {
        return crate::mcp::handle(req, app);
    }
    // A file an agent adds, sent with a one-time ticket from its tool `upload_file` (mcp.rs).
    if path == "/mcp/upload" {
        return crate::mcp::upload(req, app);
    }
    // A file an agent fetches, with a one-time ticket from its tool `download_file` (mcp.rs).
    if path == "/mcp/download" {
        return crate::mcp::download(req, app);
    }
    if path.starts_with("/api/") {
        // A change must carry the header that a page of another site can't add.
        if method != Method::Get && method != Method::Head && !has_header(&req, CHANGE_HEADER) {
            respond(req, problem(403, "Refused."));
            return;
        }
        let route = path.trim_start_matches("/api/").to_string();
        // A key for other programs (`Authorization: Bearer`): it alone says who this is — a session cookie
        // sent with it is not looked at — and it reaches only what keys may (keys.rs). Every /api request
        // passes here, so this is the one place keys are let in.
        let key = match crate::keys::check(app, &req) {
            Ok(k) => k,
            Err(a) => return respond(req, a),
        };
        if let Some((_, k)) = &key {
            if let Err(a) = crate::keys::may_reach(&route, &method, k) {
                return respond(req, a);
            }
        }
        let _noted = key.as_ref().map(|(u, k)| crate::log::with_key(&u.id, &k.name));
        if route == "events" && method == Method::Get {
            // The news for this open page: the connection stays open, on a thread of its own.
            if let Some((user, k)) = key {
                let page = page_of(&req);
                return crate::live::stream(req, app.clone(), user.id, crate::keys::stream_of(&k.id), page);
            }
            return match (signed_in(app, &req), cookie(&req, SESSION_COOKIE)) {
                (Some(user), Some(session)) => {
                    let page = page_of(&req);
                    crate::live::stream(req, app.clone(), user.id, session, page)
                }
                _ => respond(req, problem(401, "Please sign in again.")),
            };
        }
        if route == "starred" && method == Method::Get {
            // The stars of all the person's places: each place read on a thread of its own (starred.rs).
            return match key.map(|(u, _)| u).or_else(|| signed_in(app, &req)) {
                Some(user) => crate::starred::answer(req, app, &user),
                None => respond(req, problem(401, "Please sign in again.")),
            };
        }
        crate::api::handle(req, app, &method, &route, key.map(|(u, _)| u));
        return;
    }
    if method != Method::Get && method != Method::Head {
        respond(req, problem(405, "Not here."));
        return;
    }
    match path.as_str() {
        "/" | "/index.html" => page_file(req, app, "index.html"),
        "/logo.png" => logo(req),
        "/favicon.ico" | "/favicon.svg" => crate::tab_icon::serve(req, app),
        "/oidc/start" => provider_start(req, app),
        "/oidc/callback" => provider_back(req, app),
        // "Edit in …": the framing page and the editors' own files (editors.rs).
        "/edit" | "/edit/edit.js" | "/edit/edit.css" | "/edit/theme.css" => crate::editors::page(req, app, &path),
        p if p.starts_with("/editors/") => crate::editors::serve(req, app),
        p => page_file(req, app, p.trim_start_matches('/')),
    }
}

/// Sends an answer with the usual protective headers.
/// A long answer is sent on a thread of its own (door.rs).
pub fn respond<R: Read + Send + 'static>(req: Request, r: Response<R>) {
    said_no(&req, r.status_code().0);
    crate::door::send(req, hardened(r));
}

/// A request that failed or was refused is said on the server's output: what was asked (never the part after
/// "?", and a sharing link's token left out) and the answer's number. Not said: "not signed in" and "not
/// there", which every visitor and every stale page cause.
fn said_no(req: &Request, status: u16) {
    if status < 400 || status == 401 || status == 404 {
        return;
    }
    eprintln!("fileflop: {} {} answered {status}", req.method(), path_for_the_log(req.url()));
}

/// The address of a request as the output may show it: without what follows "?", and for a sharing link
/// without its token.
fn path_for_the_log(url: &str) -> String {
    let path = url.split(['?', '#']).next().unwrap_or_default();
    let mut parts: Vec<&str> = path.split('/').collect();
    if parts.len() > 3 && parts[1] == "api" && parts[2] == "ticket" {
        // (A download's ticket: of no use to anyone else, and not for the output either.)
        parts.truncate(3);
        parts.push("…");
    }
    if parts.len() > 2 && parts[1] == "s" {
        // (A sharing link: its token, and the names after it, are nobody else's business.)
        parts.truncate(2);
        parts.push("…");
    }
    let shown: String = parts.join("/").chars().filter(|c| !c.is_control()).take(120).collect();
    shown
}

#[cfg(test)]
mod said_tests {
    use super::path_for_the_log;

    #[test]
    fn waiting_sign_ins_are_few_and_only_under_keys_made_here() {
        let waiting = |expires: u64| super::Pending { started: Default::default(), expires, error: None };
        let mut pending = std::collections::HashMap::new();
        assert!(!super::remember(&mut pending, "chosen-by-someone", waiting(100), 0));
        assert!(!super::remember(&mut pending, "", waiting(100), 0));
        for _ in 0..super::MOST_PENDING {
            assert!(super::remember(&mut pending, &crate::share::new_token(), waiting(100), 0));
        }
        assert!(!super::remember(&mut pending, &crate::share::new_token(), waiting(100), 0), "full");
        assert_eq!(pending.len(), super::MOST_PENDING);
        // Once their time is up, there is room again.
        assert!(super::remember(&mut pending, &crate::share::new_token(), waiting(200), 100));
        assert_eq!(pending.len(), 1);
    }

    #[test]
    fn a_panic_in_a_request_ends_neither_the_thread_nor_a_lock() {
        let lock = std::sync::Arc::new(super::Lock::new(1));
        let held = lock.clone();
        super::guarded(move || {
            let mut n = held.lock().unwrap();
            *n = 2;
            panic!("a request went wrong");
        });
        // Still here, and the lock that was held while it failed still works.
        assert_eq!(*lock.lock().unwrap(), 2);
        *lock.lock().unwrap() = 3;
        assert_eq!(*lock.lock().unwrap(), 3);
    }

    #[test]
    fn the_output_never_shows_a_token_or_what_follows_the_question_mark() {
        assert_eq!(path_for_the_log("/api/upload?root=home&name=secret.txt"), "/api/upload");
        assert_eq!(path_for_the_log("/s/Zm9vYmFy/f/report.pdf"), "/s/…");
        assert_eq!(path_for_the_log("/oidc/callback?code=abc&state=def"), "/oidc/callback");
        assert_eq!(path_for_the_log("/api/op"), "/api/op");
        assert_eq!(path_for_the_log("/api/ticket/AbCdEf123"), "/api/ticket/…");
    }
}
