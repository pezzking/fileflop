//! Stopping the real server program as Docker and Kubernetes do (SIGTERM), and with Ctrl+C (SIGINT): what
//! was just typed in a pad is written first, and the program ends with 0. Started on a free port with a scratch data folder of its own.

#![cfg(unix)]

use fileflop_shared::pad::{diff, PadOpen, PadSend};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const ADMIN_PASSWORD: &str = "a long test password";

struct Server {
    child: Child,
    port: u16,
    output: PathBuf,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// (Another program may take the free port first: then on another.)
fn start(dir: &Path) -> Server {
    for _ in 0..10 {
        let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let output = dir.join(format!("output-{port}.txt"));
        let out = std::fs::File::create(&output).unwrap();
        let child = Command::new(env!("CARGO_BIN_EXE_fileflop"))
            .env("FILEFLOP_DATA", dir.join("data"))
            .env("FILEFLOP_ADDR", format!("127.0.0.1:{port}"))
            .env("FILEFLOP_PUBLIC_URL", format!("http://127.0.0.1:{port}"))
            .env("FILEFLOP_WEB", dir.join("web"))
            .env("FILEFLOP_ADMIN_PASSWORD", ADMIN_PASSWORD)
            .stdout(Stdio::from(out.try_clone().unwrap()))
            .stderr(Stdio::from(out))
            .spawn()
            .unwrap();
        let mut s = Server { child, port, output };
        let started = loop {
            std::thread::sleep(Duration::from_millis(50));
            let said = std::fs::read_to_string(&s.output).unwrap_or_default();
            if let Some(end) = s.child.try_wait().unwrap() {
                assert!(said.contains("can't listen on"), "the server ended ({end}): {said}");
                break false;
            }
            if said.contains(": listening on ") && std::net::TcpStream::connect(("127.0.0.1", port)).is_ok() {
                break true;
            }
        };
        if started {
            return s;
        }
    }
    panic!("the server didn't start");
}

impl Server {
    fn ask(&self, method: &str, path: &str, cookie: Option<&str>, body: &Value) -> (u16, String, Vec<u8>) {
        let body = if body.is_null() { String::new() } else { body.to_string() };
        let mut s = std::net::TcpStream::connect(("127.0.0.1", self.port)).unwrap();
        let mut head = format!("{method} {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\nX-Fileflop: page-one\r\nContent-Type: application/json\r\nContent-Length: {}\r\n", body.len());
        if let Some(c) = cookie {
            head.push_str(&format!("Cookie: {c}\r\n"));
        }
        head.push_str("\r\n");
        s.write_all(head.as_bytes()).unwrap();
        s.write_all(body.as_bytes()).unwrap();
        let mut buf = Vec::new();
        s.read_to_end(&mut buf).unwrap();
        let end = buf.windows(4).position(|w| w == b"\r\n\r\n").unwrap_or(buf.len());
        let head = String::from_utf8_lossy(&buf[..end]).to_string();
        let status = head.split_whitespace().nth(1).and_then(|s| s.parse().ok()).unwrap_or(0);
        (status, head, buf[(end + 4).min(buf.len())..].to_vec())
    }

    fn sign_in(&self) -> String {
        let (status, head, _) = self.ask("POST", "/api/sign-in", None, &json!({ "name": "admin", "password": ADMIN_PASSWORD }));
        assert_eq!(status, 200, "signed in");
        let line = head.lines().find(|l| l.to_ascii_lowercase().starts_with("set-cookie:") && l.contains("ff_session=")).unwrap();
        line.split_once(':').unwrap().1.trim().split(';').next().unwrap().to_string()
    }

    fn open(&self, cookie: &str, pad: &str) -> PadOpen {
        let (status, _, body) = self.ask("GET", &format!("/api/pad?pad={pad}"), Some(cookie), &Value::Null);
        assert_eq!(status, 200, "{}", String::from_utf8_lossy(&body));
        serde_json::from_slice(&body).unwrap()
    }

    /// Sends a signal ("TERM", "INT") and waits (at most `most`) for the program to end; its exit code
    /// (None: ended by the signal).
    fn signal(&mut self, signal: &str, most: Duration) -> Option<i32> {
        let pid = self.child.id().to_string();
        assert!(Command::new("kill").args([&format!("-{signal}"), &pid]).status().unwrap().success());
        let until = Instant::now() + most;
        while Instant::now() < until {
            if let Some(end) = self.child.try_wait().unwrap() {
                return end.code();
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("the server didn't stop within {most:?} of SIG{signal}");
    }
}

/// As Docker and Kubernetes stop it.
#[test]
fn a_stop_writes_what_was_just_typed_in_a_pad() {
    stops_well("TERM");
}

/// As Ctrl+C stops it.
#[test]
fn ctrl_c_writes_what_was_just_typed_in_a_pad() {
    stops_well("INT");
}

fn stops_well(signal: &str) {
    let dir = std::env::temp_dir().join(format!("fileflop-test-{}-stop-{signal}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let mut server = start(&dir);
    let cookie = server.sign_in();
    let (status, _, body) = server.ask("POST", "/api/pad/new", Some(&cookie), &json!({ "title": "List", "text": "milk\n" }));
    assert_eq!(status, 200, "{}", String::from_utf8_lossy(&body));
    let pad = serde_json::from_slice::<Value>(&body).unwrap()["id"].as_str().unwrap().to_string();
    let opened = server.open(&cookie, &pad);
    let typed = "milk\neggs\nbread, typed just before the stop\n";
    let send = PadSend { pad: pad.clone(), epoch: opened.epoch.clone(), revision: opened.revision, counter: 1, op: diff(&opened.text, typed).unwrap() };
    let (status, _, body) = server.ask("POST", "/api/pad/edit", Some(&cookie), &serde_json::to_value(&send).unwrap());
    assert_eq!(status, 200, "{}", String::from_utf8_lossy(&body));
    // At once: well before the pad would be written by itself (two seconds after typing stops).
    let code = server.signal(signal, Duration::from_secs(10));
    let said = std::fs::read_to_string(&server.output).unwrap_or_default();
    assert_eq!(code, Some(0), "it ended by itself, with 0: {said}");
    drop(server);

    let server = start(&dir);
    let cookie = server.sign_in();
    assert_eq!(server.open(&cookie, &pad).text, typed, "the text typed before the stop is there after it");
    drop(server);
    let _ = std::fs::remove_dir_all(&dir);
}
