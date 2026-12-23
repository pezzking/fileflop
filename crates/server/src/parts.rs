//! Files on their way out: with their length (so a browser shows how far it is), and in parts when that is
//! asked (`Range`): a download that broke off goes on where it was, a video can be skipped through. A file that
//! turns out shorter than said, or can't be read further, ends the connection: never a half file that looks whole.

use crate::share::header;
use std::io::{Read, Seek, SeekFrom};
use std::net::SocketAddr;
use std::path::Path;
use tiny_http::{Header, Method, Request, Response, StatusCode};

/// What marks this file as it is now (an `ETag`): another once it is written again.
pub fn mark(path: &Path) -> Option<String> {
    let md = std::fs::metadata(path).ok()?;
    mark_of(&md)
}

pub fn mark_of(md: &std::fs::Metadata) -> Option<String> {
    let at = md.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos();
    #[cfg(unix)]
    let file = std::os::unix::fs::MetadataExt::ino(md);
    #[cfg(not(unix))]
    let file = 0;
    Some(format!("\"{:x}-{at:x}-{file:x}\"", md.len()))
}

fn asked(req: &Request, name: &'static str) -> Option<String> {
    req.headers().iter().find(|h| h.field.equiv(name)).map(|h| h.value.as_str().trim().to_string())
}

#[derive(Debug, PartialEq)]
enum Part {
    Whole,
    /// From this byte to this one, that one too.
    Bytes(u64, u64),
    /// Nothing of the file lies there.
    Outside,
}

/// The part asked for of `len` bytes. What isn't understood, and several parts at once, gets the whole file.
fn part(range: &str, len: u64) -> Part {
    let Some((from, to)) = range.strip_prefix("bytes=").and_then(|r| r.split_once('-')) else { return Part::Whole };
    let number = |s: &str| -> Option<u64> { s.trim().chars().all(|c| c.is_ascii_digit()).then(|| s.trim().parse().ok()).flatten() };
    let (first, last) = match (from.trim().is_empty(), to.trim().is_empty()) {
        // The last so many bytes.
        (true, false) => match number(to) {
            Some(0) => return Part::Outside,
            Some(n) => (len.saturating_sub(n), u64::MAX),
            None => return Part::Whole,
        },
        (false, true) => match number(from) {
            Some(n) => (n, u64::MAX),
            None => return Part::Whole,
        },
        (false, false) => match (number(from), number(to)) {
            (Some(a), Some(b)) if a <= b => (a, b),
            _ => return Part::Whole,
        },
        (true, true) => return Part::Whole,
    };
    if first >= len {
        return Part::Outside;
    }
    Part::Bytes(first, last.min(len - 1))
}

/// How long the parts of a file belong to one download.
const ONE_DOWNLOAD: std::time::Duration = std::time::Duration::from_secs(15 * 60);

/// Whether this goes on with a file that `who` was already sent (some of) a moment ago, so that it isn't written
/// in the log, or counted, for every part again. The first request for a file never is, whatever part it asks for.
pub fn goes_on(req: &Request, who: &str, path: &Path) -> bool {
    use std::time::Instant;
    static SENT: std::sync::Mutex<Option<std::collections::HashMap<(String, std::path::PathBuf), Instant>>> = std::sync::Mutex::new(None);
    let now = Instant::now();
    let mut sent = SENT.lock().unwrap_or_else(|e| e.into_inner());
    let sent = sent.get_or_insert_with(Default::default);
    if sent.len() >= 10_000 {
        sent.retain(|_, at| now.duration_since(*at) < ONE_DOWNLOAD);
    }
    // (Still that many: forgotten, so the log rather holds too much than too little.)
    if sent.len() >= 10_000 {
        sent.clear();
    }
    let before = sent.insert((who.to_string(), path.to_path_buf()), now);
    asked(req, "Range").is_some() && before.is_some_and(|at| now.duration_since(at) < ONE_DOWNLOAD)
}

/// Sends a file of `len` bytes, or the part asked for. `mark`: see above; without one only the whole file is
/// sent, as nothing then says that a later part is of the same file.
pub fn send<R: Read + Seek + Send + 'static>(req: Request, mut from: R, len: u64, mark: Option<String>, mut headers: Vec<Header>) {
    let mut status = 200;
    let mut sent = len;
    if let Some(mark) = &mark {
        headers.push(header("ETag", mark));
        headers.push(header("Accept-Ranges", "bytes"));
        if asked(&req, "If-None-Match").is_some_and(|m| m.split(',').any(|m| m.trim().trim_start_matches("W/") == mark)) {
            return crate::http::respond(req, Response::new(StatusCode(304), headers, std::io::empty(), Some(0), None));
        }
        let same = asked(&req, "If-Range").is_none_or(|m| m == *mark);
        let range = asked(&req, "Range").filter(|_| same && *req.method() == Method::Get);
        match range.map_or(Part::Whole, |r| part(&r, len)) {
            Part::Whole => {}
            Part::Outside => {
                let all = header("Content-Range", &format!("bytes */{len}"));
                return crate::http::respond(req, Response::new(StatusCode(416), vec![all], std::io::empty(), Some(0), None));
            }
            Part::Bytes(first, last) => {
                if from.seek(SeekFrom::Start(first)).is_err() {
                    return crate::http::respond(req, crate::http::problem(500, "This file couldn't be read."));
                }
                crate::performance::RANGES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                status = 206;
                sent = last - first + 1;
                headers.push(header("Content-Range", &format!("bytes {first}-{last}/{len}")));
            }
        }
    }
    let mut transfer = crate::performance::DOWNLOAD.start();
    transfer.complete = sent == 0 || *req.method() == Method::Head;
    let whole = Whole { transfer, from, left: sent, to: req.remote_addr().copied() };
    // (The length is always said: the library would leave it out of longer answers.)
    crate::http::respond(req, Response::new(StatusCode(status), headers, whole, Some(sent as usize), None).with_chunked_threshold(usize::MAX));
}

/// Reads exactly as much as was said. When there is less, the connection ends, and so does the download.
struct Whole<R> {
    transfer: crate::performance::Transfer,
    from: R,
    left: u64,
    to: Option<SocketAddr>,
}

impl<R: Read> Read for Whole<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let most = buf.len().min(self.left.min(usize::MAX as u64) as usize);
        if most == 0 {
            return Ok(0);
        }
        match self.from.read(&mut buf[..most]) {
            Ok(n) if n > 0 => {
                self.left -= n as u64;
                self.transfer.bytes += n as u64;
                self.transfer.complete = self.left == 0;
                Ok(n)
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => Err(e),
            _ => {
                hang_up(self.to);
                Err(std::io::Error::new(std::io::ErrorKind::ConnectionAborted, "the file ended too soon"))
            }
        }
    }
}

/// Ends the connection with this address. (The library gives no hold of it: it is looked up among the
/// program's own open files, where only this one has that other end.)
#[cfg(unix)]
fn hang_up(to: Option<SocketAddr>) {
    use std::os::fd::FromRawFd;
    let (Some(to), Ok(open)) = (to, std::fs::read_dir("/dev/fd")) else { return };
    let open: Vec<i32> = open.flatten().filter_map(|e| e.file_name().to_str()?.parse().ok()).collect();
    for fd in open {
        // SAFETY: only asked whom it is connected with, and never closed here (ManuallyDrop): a number that is
        // no connection, or is closed by now, answers with an error.
        let stream = std::mem::ManuallyDrop::new(unsafe { std::net::TcpStream::from_raw_fd(fd) });
        if stream.peer_addr().is_ok_and(|a| a == to) {
            let _ = stream.shutdown(std::net::Shutdown::Both);
        }
    }
}

#[cfg(not(unix))]
fn hang_up(_: Option<SocketAddr>) {}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Cursor, Write};

    #[test]
    fn the_part_asked_for() {
        for (range, wanted) in [
            ("bytes=0-", Part::Bytes(0, 99)),
            ("bytes=10-19", Part::Bytes(10, 19)),
            ("bytes=90-500", Part::Bytes(90, 99)),
            ("bytes=-5", Part::Bytes(95, 99)),
            ("bytes=-500", Part::Bytes(0, 99)),
            ("bytes=100-", Part::Outside),
            ("bytes=-0", Part::Outside),
            ("bytes=20-10", Part::Whole),
            ("bytes=0-1,5-6", Part::Whole),
            ("bytes=+1-5", Part::Whole),
            ("bytes=-", Part::Whole),
            ("lines=1-2", Part::Whole),
            ("bytes=99999999999999999999999-", Part::Whole),
        ] {
            assert_eq!(part(range, 100), wanted, "{range}");
        }
        assert_eq!(part("bytes=0-", 0), Part::Outside);
    }

    /// What a server sending `content`, said to be `len` long, answers to a request with these headers.
    fn answer(content: Vec<u8>, len: u64, headers: &str) -> (String, Vec<u8>) {
        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let mut to = std::net::TcpStream::connect(server.server_addr().to_ip().unwrap()).unwrap();
        // (The connection stays open, as a browser's does: only a hang-up or the length ends the answer.)
        write!(to, "GET / HTTP/1.1\r\nHost: x\r\n{headers}\r\n").unwrap();
        to.set_read_timeout(Some(std::time::Duration::from_millis(1500))).unwrap();
        let req = server.recv().unwrap();
        send(req, Cursor::new(content), len, Some("\"m1\"".into()), Vec::new());
        let mut all = Vec::new();
        let mut buf = [0u8; 65536];
        loop {
            let head = all.windows(4).position(|w| w == b"\r\n\r\n");
            if let Some(h) = head {
                let words = String::from_utf8_lossy(&all[..h]).to_string();
                let said: usize = words.lines().find_map(|l| l.strip_prefix("Content-Length: ")).map_or(0, |n| n.parse().unwrap());
                if all.len() - h - 4 >= said {
                    return (words, all[h + 4..].to_vec());
                }
            }
            match to.read(&mut buf) {
                Ok(0) => return ("ended".into(), all),
                Ok(n) => all.extend_from_slice(&buf[..n]),
                Err(e) => return (format!("nothing more: {e}"), all),
            }
        }
    }

    #[test]
    fn whole_in_parts_and_unchanged() {
        let content: Vec<u8> = (0..200_000u32).map(|i| (i % 251) as u8).collect();
        let len = content.len() as u64;
        let (words, body) = answer(content.clone(), len, "");
        assert!(words.starts_with("HTTP/1.1 200") && words.contains("Content-Length: 200000") && words.contains("Accept-Ranges: bytes"), "{words}");
        assert_eq!(body, content);
        let (words, body) = answer(content.clone(), len, "Range: bytes=150000-\r\nIf-Range: \"m1\"\r\n");
        assert!(words.starts_with("HTTP/1.1 206") && words.contains("Content-Range: bytes 150000-199999/200000"), "{words}");
        assert_eq!(body, content[150_000..]);
        // The file was written again since: the whole of it, not a part that doesn't fit the rest.
        let (words, body) = answer(content.clone(), len, "Range: bytes=150000-\r\nIf-Range: \"m0\"\r\n");
        assert!(words.starts_with("HTTP/1.1 200"), "{words}");
        assert_eq!(body.len(), content.len());
        assert!(answer(content.clone(), len, "Range: bytes=200000-\r\n").0.starts_with("HTTP/1.1 416"));
        let (words, body) = answer(content, len, "If-None-Match: \"m1\"\r\n");
        assert!(words.starts_with("HTTP/1.1 304") && body.is_empty(), "{words}");
    }

    #[test]
    fn a_file_shorter_than_said_ends_the_connection() {
        assert_eq!(answer(vec![7; 100_000], 200_000, "").0, "ended");
    }
}
