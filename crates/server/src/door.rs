//! Keeping the workers free for everyone. The health check is answered as soon as it arrives. A request whose
//! body is still on its way, and an answer that takes long to send (a file, a zip, a preview, a sharing link's
//! download), are handled on threads of their own, with a limit in all and per person or address, so slow
//! connections (a slow phone, or someone holding connections open on purpose) never hold the workers.
//!
//! tiny_http gives no access to the connection itself, so a client that sends nothing at all keeps its own
//! thread until it or the proxy in front closes the connection; it never keeps a worker.

use crate::http::{guarded, problem, App, Answer};
use crate::share::header;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::io::Read;
use std::sync::mpsc::{SyncSender, TrySendError};
use std::sync::{Arc, Condvar, LazyLock, Mutex};
use std::time::{Duration, Instant};
use tiny_http::{Request, Response};

/// A body that isn't a file being uploaded must have arrived whole within this long.
pub const BODY_TIME: Duration = Duration::from_secs(30);
/// An answer longer than this (or of a length not known) is sent on a thread of its own.
const LONG_ANSWER: usize = 64 * 1024;
/// Long answers being sent at once: in all, and to one person (or address, before signing in).
const MOST_LONG: usize = 256;
const MOST_LONG_EACH: usize = 16;
/// Requests whose body is still coming, at once: in all, and from one address.
const MOST_BODIES: usize = 256;
const MOST_BODIES_EACH: usize = 32;
/// Requests worked on at once on their own threads, once their body is in (as many as there are workers).
const MOST_WORKING: usize = 16;
/// Where the body is a file, read as it comes (as long as it keeps coming), never all kept in memory.
const STREAMED: [&str; 5] = ["/api/upload", "/api/upload/piece", "/api/remote/upload", "/api/edit/save", "/mcp/upload"];
/// Requests without a body that may take long (an upload in pieces put in place: copied to another disk, or
/// encrypted): on a thread of their own too, never holding a worker.
const LONG_WORK: [&str; 1] = ["/api/upload/finish"];

pub const TOO_MANY_DOWNLOADS: &str = "Too many downloads at once. Wait for one to finish, then try again.";
pub const TOO_MANY_REQUESTS: &str = "The server is busy right now. Try again in a moment.";
const TOO_SLOW: &str = "The request took too long to arrive.";

thread_local! {
    /// The body of the request this thread works on, read already (`read_body`).
    static BODY: RefCell<Option<Vec<u8>>> = const { RefCell::new(None) };
    /// This thread works on one request alone: a long answer is sent from here.
    static OWN_THREAD: Cell<bool> = const { Cell::new(false) };
    /// Who the request this thread works on is from, once known: their long answers are counted together.
    static WHO: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// A count of things going on at once, in all and per key.
struct Gate {
    most: usize,
    each: usize,
    in_use: Mutex<(usize, HashMap<String, usize>)>,
}

/// One place in a `Gate`, given back when dropped.
pub struct Pass {
    gate: &'static Gate,
    key: String,
}

impl Gate {
    fn new(most: usize, each: usize) -> Gate {
        Gate { most, each, in_use: Mutex::new((0, HashMap::new())) }
    }

    fn enter(&'static self, key: &str) -> Option<Pass> {
        let mut g = self.in_use.lock().unwrap_or_else(|p| p.into_inner());
        let mine = g.1.get(key).copied().unwrap_or(0);
        if g.0 >= self.most || mine >= self.each {
            return None;
        }
        g.0 += 1;
        g.1.insert(key.to_string(), mine + 1);
        Some(Pass { gate: self, key: key.to_string() })
    }
}

impl Drop for Pass {
    fn drop(&mut self) {
        let mut g = self.gate.in_use.lock().unwrap_or_else(|p| p.into_inner());
        g.0 = g.0.saturating_sub(1);
        if let Some(n) = g.1.get_mut(&self.key) {
            *n -= 1;
            if *n == 0 {
                g.1.remove(&self.key);
            }
        }
    }
}

static LONG: LazyLock<Gate> = LazyLock::new(|| Gate::new(MOST_LONG, MOST_LONG_EACH));
static BODIES: LazyLock<Gate> = LazyLock::new(|| Gate::new(MOST_BODIES, MOST_BODIES_EACH));
static WORKING: Mutex<usize> = Mutex::new(0);
static FREE: Condvar = Condvar::new();

/// A place among the requests worked on at once on their own threads.
struct Working;

impl Working {
    fn take() -> Working {
        let mut n = WORKING.lock().unwrap_or_else(|p| p.into_inner());
        while *n >= MOST_WORKING {
            n = FREE.wait(n).unwrap_or_else(|p| p.into_inner());
        }
        *n += 1;
        Working
    }
}

impl Drop for Working {
    fn drop(&mut self) {
        *WORKING.lock().unwrap_or_else(|p| p.into_inner()) -= 1;
        FREE.notify_one();
    }
}

/// Whether all of a request's body is in memory already: none at all, or a small one tiny_http read with the
/// head. Any other body is still coming through the connection, and dropping the request waits for the rest.
pub fn body_in_memory(req: &Request) -> bool {
    let has = |name: &'static str| req.headers().iter().any(|h| h.field.equiv(name));
    let upgrade = req.headers().iter().any(|h| h.field.equiv("Connection") && h.value.as_str().to_ascii_lowercase().contains("upgrade"));
    if upgrade || has("Transfer-Encoding") {
        return false;
    }
    match req.body_length() {
        None | Some(0) => true,
        Some(n) => n <= 1024 && !has("Expect"),
    }
}

/// The one thread that takes every request: the health check is answered here, a request whose body is all in
/// goes to the workers, any other gets a thread of its own.
pub fn door(server: &tiny_http::Server, app: &Arc<App>, workers: &SyncSender<(Request, Instant)>) {
    while let Ok(req) = server.recv() {
        let in_memory = body_in_memory(&req);
        let path = req.url().split('?').next().unwrap_or("");
        if path == "/healthz" && in_memory {
            let _ = req.respond(problem(200, "ok"));
        } else if in_memory && !LONG_WORK.contains(&path) {
            use crate::performance as perf;
            use std::sync::atomic::Ordering::Relaxed;
            // Count before publishing: a worker may take the request immediately.
            perf::QUEUED.fetch_add(1, Relaxed);
            if let Err(error) = workers.try_send((req, Instant::now())) {
                perf::QUEUED.fetch_sub(1, Relaxed);
                match error {
                    TrySendError::Full((req, _)) => {
                        perf::REJECTED.fetch_add(1, Relaxed);
                        let _ = req.respond(problem(503, TOO_MANY_REQUESTS).with_header(header("Retry-After", "5")));
                    }
                    TrySendError::Disconnected(_) => return,
                }
            }
        } else {
            let from = crate::log::address(&req);
            let pass = BODIES.enter(&from);
            let app = app.clone();
            // (A thread that can't be started drops the request: it is answered with an error.)
            let _ = std::thread::Builder::new().name("fileflop-body".into()).spawn(move || {
                OWN_THREAD.set(true);
                guarded(|| match pass {
                    Some(_pass) => with_body(req, &app),
                    None => crate::http::respond(req, problem(503, TOO_MANY_REQUESTS).with_header(header("Retry-After", "5"))),
                });
            });
        }
    }
}

/// A request whose body is still coming, on its own thread: a file being uploaded is read as it comes; any
/// other body is read whole first, within `BODY_TIME`, and then the request waits for its turn to be worked on.
fn with_body(mut req: Request, app: &Arc<App>) {
    let path = req.url().split('?').next().unwrap_or("").to_string();
    if path == "/healthz" {
        return crate::http::respond(req, problem(200, "ok"));
    }
    if STREAMED.contains(&path.as_str()) || LONG_WORK.contains(&path.as_str()) {
        return crate::http::handle(req, app);
    }
    match read_within(&mut req, crate::http::MOST_JSON + 1, BODY_TIME) {
        Err(a) => crate::http::respond(req, a),
        Ok(body) => {
            BODY.set(Some(body));
            let _turn = Working::take();
            crate::http::handle(req, app);
            BODY.set(None);
        }
    }
}

/// Reads at most `most` bytes of the body, refused when it takes longer than `limit` in all.
fn read_within(req: &mut Request, most: u64, limit: Duration) -> Result<Vec<u8>, Answer> {
    let until = Instant::now() + limit;
    let mut body = Vec::new();
    let mut buf = vec![0u8; 64 * 1024];
    let r = req.as_reader();
    while (body.len() as u64) < most {
        let want = buf.len().min((most - body.len() as u64) as usize);
        match r.read(&mut buf[..want]) {
            Ok(0) => break,
            Ok(n) => body.extend_from_slice(&buf[..n]),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return Err(problem(400, "The request couldn't be read.")),
        }
        if Instant::now() > until {
            return Err(problem(408, TOO_SLOW));
        }
    }
    Ok(body)
}

/// The body of a request, at most `most` bytes (one more says it is too big): the one read already on this
/// thread, or read now.
pub fn read_body(req: &mut Request, most: u64) -> Result<Vec<u8>, Answer> {
    if let Some(mut body) = BODY.take() {
        body.truncate(most as usize + 1);
        return Ok(body);
    }
    let mut body = Vec::new();
    req.as_reader().take(most + 1).read_to_end(&mut body).map_err(|_| problem(400, "The request couldn't be read."))?;
    Ok(body)
}

/// Long answers from now on are counted as this person's, until the returned value is dropped.
pub fn serving(user: &str) -> Serving {
    WHO.set(Some(user.to_string()));
    Serving
}

pub struct Serving;

impl Drop for Serving {
    fn drop(&mut self) {
        WHO.set(None);
    }
}

/// Sends an answer as it is. A long one (a file, a zip, a picture) is sent on a thread of its own, so a slow
/// connection doesn't hold a worker; when the person (or address) has too many on their way already, or the
/// server has, the answer is that they should try again in a moment.
pub fn send<R: Read + Send + 'static>(req: Request, r: Response<R>) {
    if r.data_length().is_some_and(|n| n <= LONG_ANSWER) || OWN_THREAD.get() {
        let _ = req.respond(r);
        return;
    }
    long(req, move |req| {
        let _ = req.respond(r);
    });
}

/// Does `work` (a long answer, all checks done) on a thread of its own, counted against the person (or address)
/// and the server; when there are too many already, the answer is to try again in a moment.
pub fn long(req: Request, work: impl FnOnce(Request) + Send + 'static) {
    if OWN_THREAD.get() {
        return work(req);
    }
    let who = WHO.with_borrow(|w| w.clone()).unwrap_or_else(|| crate::log::address(&req));
    match LONG.enter(&who) {
        Some(pass) => {
            // (A thread that can't be started drops the request: it is answered with an error.)
            let _ = std::thread::Builder::new().name("fileflop-answer".into()).spawn(move || {
                OWN_THREAD.set(true);
                let _pass = pass;
                guarded(|| work(req));
            });
        }
        None => {
            let _ = req.respond(problem(503, TOO_MANY_DOWNLOADS).with_header(header("Retry-After", "5")));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_queue_refuses_work_but_keeps_answering_health_checks() {
        let server = Arc::new(tiny_http::Server::http("127.0.0.1:0").unwrap());
        let port = server.server_addr().to_ip().unwrap().port();
        let (tx, rx) = std::sync::mpsc::sync_channel(0);
        let serving = server.clone();
        let worker = std::thread::spawn(move || {
            let app = Arc::new(crate::notes_tests::app_with(Default::default()));
            door(&serving, &app, &tx);
        });
        let (status, headers, _) = crate::tests::ask(port, "GET", "/api/state", &[], b"");
        assert_eq!(status, 503);
        assert!(headers.to_ascii_lowercase().contains("retry-after: 5"));
        assert_eq!(crate::tests::ask(port, "GET", "/healthz", &[], b"").0, 200);
        drop(rx);
        server.unblock();
        worker.join().unwrap();
    }

    #[test]
    fn long_answers_are_counted_in_all_and_per_person() {
        static G: LazyLock<Gate> = LazyLock::new(|| Gate::new(3, 2));
        let a1 = G.enter("alice").unwrap();
        let _a2 = G.enter("alice").unwrap();
        assert!(G.enter("alice").is_none(), "two each");
        let _b = G.enter("bob").unwrap();
        assert!(G.enter("carol").is_none(), "three in all");
        drop(a1);
        assert!(G.enter("alice").is_some(), "given back");
    }
}
