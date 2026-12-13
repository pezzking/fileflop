//! Keys for other programs, tried against the real server program: started on a free port with a scratch
//! data folder of its own (so its slow-down of wrong tries and its environment are its own too), driven
//! over HTTP as a script would, and its output and data folder searched for the keys afterwards.

use serde_json::{json, Value};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

const ADMIN_PASSWORD: &str = "a long test password";
const RILEY_PASSWORD: &str = "riley's long password";

struct Server {
    child: Child,
    port: u16,
    data: PathBuf,
    output: PathBuf,
}

impl Server {
    fn start(dir: &Path) -> Server {
        let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let data = dir.join("data");
        let output = dir.join(format!("output-{port}.txt"));
        let out = std::fs::File::create(&output).unwrap();
        let child = Command::new(env!("CARGO_BIN_EXE_fileflop"))
            .env("FILEFLOP_DATA", &data)
            .env("FILEFLOP_ADDR", format!("127.0.0.1:{port}"))
            .env("FILEFLOP_PUBLIC_URL", format!("http://127.0.0.1:{port}"))
            .env("FILEFLOP_WEB", dir.join("web"))
            .env("FILEFLOP_ADMIN_PASSWORD", ADMIN_PASSWORD)
            // Each refusal below comes "from" an address of its own, so they don't add up.
            .env("FILEFLOP_TRUST_PROXY", "1")
            .stdout(Stdio::from(out.try_clone().unwrap()))
            .stderr(Stdio::from(out))
            .spawn()
            .unwrap();
        let s = Server { child, port, data, output };
        let up = (0..200).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(50));
            std::net::TcpStream::connect(("127.0.0.1", port)).is_ok()
        });
        assert!(up, "the server started");
        s
    }

    fn ask(&self, method: &str, path: &str, headers: &[(&str, &str)], body: &[u8]) -> (u16, String, Vec<u8>) {
        let mut s = std::net::TcpStream::connect(("127.0.0.1", self.port)).unwrap();
        let mut head = format!("{method} {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\nContent-Length: {}\r\n", body.len());
        for (k, v) in headers {
            head.push_str(&format!("{k}: {v}\r\n"));
        }
        head.push_str("\r\n");
        s.write_all(head.as_bytes()).unwrap();
        s.write_all(body).unwrap();
        let mut buf = Vec::new();
        s.read_to_end(&mut buf).unwrap();
        let end = buf.windows(4).position(|w| w == b"\r\n\r\n").unwrap_or(buf.len());
        let head = String::from_utf8_lossy(&buf[..end]).to_string();
        let status = head.split_whitespace().nth(1).and_then(|s| s.parse().ok()).unwrap_or(0);
        (status, head, buf[(end + 4).min(buf.len())..].to_vec())
    }

    fn sign_in(&self, name: &str, password: &str) -> String {
        let body = json!({ "name": name, "password": password }).to_string();
        let (status, head, _) = self.ask("POST", "/api/sign-in", &[("X-Fileflop", "1"), ("Content-Type", "application/json")], body.as_bytes());
        assert_eq!(status, 200, "{name} signs in");
        let line = head.lines().find(|l| l.to_ascii_lowercase().starts_with("set-cookie:") && l.contains("ff_session=")).unwrap();
        line.split_once(':').unwrap().1.trim().split(';').next().unwrap().to_string()
    }

    /// A request signed in on the page.
    fn as_page(&self, cookie: &str, method: &str, path: &str, body: &Value) -> (u16, Value) {
        let text = if body.is_null() { String::new() } else { body.to_string() };
        let (status, _, b) = self.ask(method, path, &[("Cookie", cookie), ("X-Fileflop", "1"), ("Content-Type", "application/json")], text.as_bytes());
        (status, serde_json::from_slice(&b).unwrap_or(Value::Null))
    }

    /// A request with a key, from `from`.
    fn with_key(&self, key: &str, method: &str, path: &str, body: &[u8], from: &str) -> (u16, String) {
        let auth = format!("Bearer {key}");
        let (status, _, b) = self.ask(method, path, &[("Authorization", &auth), ("X-Fileflop", "1"), ("X-Forwarded-For", from)], body);
        (status, String::from_utf8_lossy(&b).to_string())
    }

    fn make_key(&self, cookie: &str, name: &str, change: bool, last_day: &str) -> String {
        let (status, v) = self.as_page(cookie, "POST", "/api/keys", &json!({ "Make": { "name": name, "change": change, "last_day": last_day } }));
        assert_eq!(status, 200, "{v}");
        v["made"].as_str().unwrap().to_string()
    }

    fn stop(mut self) -> (PathBuf, PathBuf) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        (self.data.clone(), self.output.clone())
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn home_of(state: &str) -> String {
    let v: Value = serde_json::from_str(state).unwrap();
    v["roots"].as_array().unwrap().iter().find(|r| r["kind"] == "Home").unwrap()["id"].as_str().unwrap().to_string()
}

/// Every file under `dir`, with what it holds (read as bytes).
fn every_file(dir: &Path, out: &mut Vec<(PathBuf, Vec<u8>)>) {
    for item in std::fs::read_dir(dir).unwrap().flatten() {
        let p = item.path();
        if p.is_dir() {
            every_file(&p, out);
        } else if let Ok(b) = std::fs::read(&p) {
            out.push((p, b));
        }
    }
}

fn holds(hay: &[u8], needle: &str) -> bool {
    hay.windows(needle.len()).any(|w| w == needle.as_bytes())
}

#[test]
fn keys_let_a_program_in_as_its_person_and_no_further() {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("fileflop-keys-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let s = Server::start(&dir);
    let local = "127.0.0.1";

    // The admin adds riley; both make keys on the page.
    let admin = s.sign_in("admin", ADMIN_PASSWORD);
    let (status, _) = s.as_page(&admin, "POST", "/api/admin", &json!({ "AddPerson": { "name": "riley", "display": "Riley", "password": RILEY_PASSWORD, "admin": false } }));
    assert_eq!(status, 200);
    let admin_key = s.make_key(&admin, "Admin's script", true, "");
    let riley = s.sign_in("riley", RILEY_PASSWORD);
    let change = s.make_key(&riley, "Backup", true, "");
    let look = s.make_key(&riley, "Photo frame", false, "");
    let spare = s.make_key(&riley, "Spare", true, "2099-12-31");
    let ended = s.make_key(&riley, "To be ended", true, "");
    let (_, mine) = s.as_page(&riley, "GET", "/api/keys", &Value::Null);
    assert_eq!(mine.as_array().unwrap().len(), 4);
    assert!(!mine.to_string().contains(&change[8..]), "the list never holds a key");

    // A key is its person: their places, and nobody else's.
    let (status, state) = s.with_key(&change, "GET", "/api/state", b"", local);
    assert_eq!(status, 200);
    assert!(state.contains("\"riley\""));
    let home = home_of(&state);
    // When a key was last used is written down, at most once a minute.
    let used = |name: &str| -> u64 {
        let (_, v) = s.as_page(&riley, "GET", "/api/keys", &Value::Null);
        v.as_array().unwrap().iter().find(|k| k["name"] == name).unwrap()["last_used"].as_u64().unwrap()
    };
    let first = used("Backup");
    assert!(first > 0, "the key just used");
    assert_eq!(used("Spare"), 0, "a key never used");
    assert_eq!(s.with_key(&change, "GET", "/api/state", b"", local).0, 200);
    assert_eq!(used("Backup"), first, "not written again within the minute");
    let (_, admin_state) = s.with_key(&admin_key, "GET", "/api/state", b"", local);
    let admin_home = home_of(&admin_state);
    assert_ne!(home, admin_home);
    assert_eq!(s.with_key(&change, "GET", &format!("/api/list?root={home}&path=/"), b"", local).0, 200);
    assert_eq!(s.with_key(&change, "GET", &format!("/api/list?root={admin_home}&path=/"), b"", local).0, 404, "another person's home");
    // No cookie is set for a key.
    let (_, head, _) = s.ask("GET", "/api/state", &[("Authorization", &format!("Bearer {change}"))], b"");
    assert!(!head.to_ascii_lowercase().contains("set-cookie"));

    // Upload, download, a folder, the trash.
    let (status, text) = s.with_key(&change, "POST", &format!("/api/upload?root={home}&dir=/&name=report.txt"), b"FROM A SCRIPT", local);
    assert_eq!(status, 200, "{text}");
    let (status, text) = s.with_key(&change, "GET", &format!("/api/file?root={home}&path=/report.txt&mode=raw"), b"", local);
    assert_eq!((status, text.as_str()), (200, "FROM A SCRIPT"));
    let folder = json!({ "root": home, "op": { "NewFolder": { "dir": "/", "name": "Reports" } } }).to_string();
    assert_eq!(s.with_key(&change, "POST", "/api/op", folder.as_bytes(), local).0, 200);
    let trash = json!({ "root": home, "op": { "Trash": { "paths": ["/Reports"] } } }).to_string();
    assert_eq!(s.with_key(&change, "POST", "/api/op", trash.as_bytes(), local).0, 200);

    // A change without the change header is refused, key or not.
    let (status, _, _) = s.ask("POST", "/api/op", &[("Authorization", &format!("Bearer {change}"))], folder.as_bytes());
    assert_eq!(status, 403);

    // A look-only key looks, and is refused every change.
    assert_eq!(s.with_key(&look, "GET", &format!("/api/list?root={home}&path=/"), b"", local).0, 200);
    assert_eq!(s.with_key(&look, "GET", &format!("/api/file?root={home}&path=/report.txt&mode=raw"), b"", local).0, 200);
    let comment = json!({ "root": home, "path": "/report.txt", "op": { "Add": { "text": "hi" } } }).to_string();
    let share = json!({ "Give": { "path": "/Documents", "to": ["admin"], "writable": false, "groups": [] } }).to_string();
    let posts: Vec<(&str, Vec<u8>)> = vec![
        (format!("/api/upload?root={home}&dir=/&name=other.txt").leak(), b"NO".to_vec()),
        ("/api/op", folder.clone().into_bytes()),
        ("/api/op", trash.clone().into_bytes()),
        ("/api/comment", comment.clone().into_bytes()),
        ("/api/share", share.clone().into_bytes()),
        ("/api/pad/new", br#"{"title":"x","text":"y"}"#.to_vec()),
        ("/api/remote/op", b"{}".to_vec()),
        ("/api/sign-out", Vec::new()),
        ("/api/keys", br#"{"Make":{"name":"more","change":true,"last_day":""}}"#.to_vec()),
    ];
    for (path, body) in &posts {
        let (status, text) = s.with_key(&look, "POST", path, body, local);
        assert_eq!(status, 403, "look-only POST {path}: {text}");
    }
    for m in ["PUT", "DELETE", "PATCH"] {
        assert_eq!(s.with_key(&look, m, &format!("/api/list?root={home}&path=/"), b"", local).0, 403, "{m}");
        assert_eq!(s.with_key(&change, m, &format!("/api/list?root={home}&path=/"), b"", local).0, 403, "{m}");
    }
    assert_eq!(s.with_key(&change, "GET", &format!("/api/file?root={home}&path=/other.txt&mode=raw"), b"", local).0, 404, "nothing was uploaded");
    // The same changes with the change key go through (comments and the share).
    assert_eq!(s.with_key(&change, "POST", "/api/comment", comment.as_bytes(), local).0, 200);

    // What no key may do, whatever its kind and whoever's it is.
    let admin_id = {
        let (_, v) = s.as_page(&admin, "GET", "/api/admin", &Value::Null);
        v["users"].as_array().unwrap().iter().find(|u| u["name"] == "admin").unwrap()["id"].as_str().unwrap().to_string()
    };
    let riley_id = {
        let (_, v) = s.as_page(&admin, "GET", "/api/admin", &Value::Null);
        v["users"].as_array().unwrap().iter().find(|u| u["name"] == "riley").unwrap()["id"].as_str().unwrap().to_string()
    };
    let closed: Vec<(&str, &str, String)> = vec![
        ("GET", "/api/keys", String::new()),
        ("GET", "/api/keys/all", String::new()),
        ("POST", "/api/keys", r#"{"Make":{"name":"more","change":true,"last_day":""}}"#.into()),
        ("POST", "/api/keys", r#"{"End":{"id":"k0"}}"#.into()),
        ("GET", "/api/admin", String::new()),
        ("POST", "/api/admin", json!({ "SetPassword": { "id": admin_id, "password": "taken over by a key" } }).to_string()),
        ("POST", "/api/admin", json!({ "SetPassword": { "id": riley_id, "password": "taken over by a key" } }).to_string()),
        ("POST", "/api/admin", json!({ "AddPerson": { "name": "intruder", "display": "", "password": "a long password", "admin": true } }).to_string()),
        ("POST", "/api/sign-in", json!({ "name": "admin", "password": ADMIN_PASSWORD }).to_string()),
        ("POST", "/api/sign-out", String::new()),
        ("POST", "/api/first", json!({ "name": "x", "password": "a long password", "samples": false }).to_string()),
        ("GET", "/api/log", String::new()),
        ("GET", "/api/log/mine", String::new()),
        ("POST", "/api/prefs", "{}".into()),
        ("GET", "/api/folders?path=/", String::new()),
        ("POST", "/api/ldap-try", "{}".into()),
    ];
    for key in [&change, &admin_key] {
        for (m, path, body) in &closed {
            let (status, text) = s.with_key(key, m, path, body.as_bytes(), local);
            assert_eq!(status, 403, "{m} {path}: {text}");
            assert!(text.contains("A key can't do that"), "{m} {path}: {text}");
        }
    }
    // Nothing changed: both passwords still work, nobody was added, and riley still has four keys.
    s.sign_in("admin", ADMIN_PASSWORD);
    s.sign_in("riley", RILEY_PASSWORD);
    let (_, v) = s.as_page(&admin, "GET", "/api/admin", &Value::Null);
    assert!(!v.to_string().contains("intruder"));
    let (_, mine) = s.as_page(&riley, "GET", "/api/keys", &Value::Null);
    assert_eq!(mine.as_array().unwrap().len(), 4);
    // The news is fine for a key.
    let (_, head, _) = {
        let mut st = std::net::TcpStream::connect(("127.0.0.1", s.port)).unwrap();
        st.set_read_timeout(Some(std::time::Duration::from_secs(3))).unwrap();
        st.write_all(format!("GET /api/events HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {change}\r\n\r\n").as_bytes()).unwrap();
        let mut buf = [0u8; 1024];
        let n = st.read(&mut buf).unwrap_or(0);
        (0, String::from_utf8_lossy(&buf[..n]).to_string(), ())
    };
    assert!(head.starts_with("HTTP/1.1 200") && head.contains("text/event-stream"), "{head}");

    // A key and a session cookie together: the key decides, the cookie isn't looked at.
    let both = |key: &str| s.ask("GET", "/api/state", &[("Authorization", &format!("Bearer {key}")), ("Cookie", &admin), ("X-Forwarded-For", "192.0.2.10")], b"");
    let (status, _, body) = both(&change);
    assert_eq!(status, 200);
    assert_eq!(home_of(&String::from_utf8_lossy(&body)), home, "riley's, not the admin's");
    assert_eq!(both("ffk_not-a-real-key").0, 401, "a wrong key isn't saved by a good cookie");

    // Ended by its person: refused.
    let (_, v) = s.as_page(&riley, "GET", "/api/keys", &Value::Null);
    let ended_id = v.as_array().unwrap().iter().find(|k| k["name"] == "To be ended").unwrap()["id"].as_str().unwrap().to_string();
    assert_eq!(s.as_page(&riley, "POST", "/api/keys", &json!({ "End": { "id": ended_id } })).0, 200);
    let (status, text) = s.with_key(&ended, "GET", "/api/state", b"", "192.0.2.11");
    assert_eq!(status, 401);
    assert!(!text.contains("ffk_"));
    // Someone else may not end riley's key; an admin may (seen on the admin's list, never the key).
    let (_, all) = s.as_page(&admin, "GET", "/api/keys/all", &Value::Null);
    assert_eq!(all.as_array().unwrap().len(), 4);
    assert!(!all.to_string().contains(&change[8..]) && !all.to_string().contains("hash"));
    let (_, v) = s.as_page(&riley, "GET", "/api/keys", &Value::Null);
    let spare_id = v.as_array().unwrap().iter().find(|k| k["name"] == "Spare").unwrap()["id"].as_str().unwrap().to_string();
    let admin_key_id = all.as_array().unwrap().iter().find(|k| k["owner"] == "admin").unwrap()["id"].as_str().unwrap().to_string();
    assert_eq!(s.as_page(&riley, "POST", "/api/keys", &json!({ "End": { "id": admin_key_id } })).0, 404);

    // A switched-off person's keys are refused, and work again when switched on.
    assert_eq!(s.as_page(&admin, "POST", "/api/admin", &json!({ "SetDisabled": { "id": riley_id, "disabled": true } })).0, 200);
    assert_eq!(s.with_key(&change, "GET", "/api/state", b"", "192.0.2.12").0, 401);
    assert_eq!(s.as_page(&admin, "POST", "/api/admin", &json!({ "SetDisabled": { "id": riley_id, "disabled": false } })).0, 200);
    assert_eq!(s.with_key(&change, "GET", "/api/state", b"", "192.0.2.12").0, 200);

    // Wrong keys count toward the slow-down, as wrong passwords do: the fifth closes the door for a
    // minute, also for a good key and a password from there; another address goes on.
    let slow = "192.0.2.77";
    for i in 0..5 {
        assert_eq!(s.with_key(&format!("ffk_{i:064}"), "GET", "/api/state", b"", slow).0, 401, "wrong key {i}");
    }
    assert_eq!(s.with_key(&change, "GET", "/api/state", b"", slow).0, 429);
    let body = json!({ "name": "riley", "password": RILEY_PASSWORD }).to_string();
    let (status, _, _) = s.ask("POST", "/api/sign-in", &[("X-Fileflop", "1"), ("X-Forwarded-For", slow)], body.as_bytes());
    assert_eq!(status, 429);
    assert_eq!(s.with_key(&change, "GET", "/api/state", b"", "192.0.2.78").0, 200);
    // Not a Bearer header at all (a proxy's own sign-in): no key, the cookie decides as before.
    let (status, _, _) = s.ask("GET", "/api/state", &[("Authorization", "Basic YWxpY2U6c2VjcmV0"), ("Cookie", &riley)], b"");
    assert_eq!(status, 200);

    // The admin ends riley's spare key from the control panel.
    assert_eq!(s.as_page(&admin, "POST", "/api/keys", &json!({ "End": { "id": spare_id } })).0, 200);
    assert_eq!(s.with_key(&spare, "GET", "/api/state", b"", "192.0.2.13").0, 401);

    // Past its last day: written into the accounts while the server is away, then started again.
    let (data, output) = s.stop();
    let path = data.join("config/accounts.json");
    let mut accounts: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    for k in accounts["keys"].as_array_mut().unwrap() {
        if k["name"] == "Photo frame" {
            k["last_day"] = json!("2020-01-01");
        }
    }
    std::fs::write(&path, serde_json::to_string_pretty(&accounts).unwrap()).unwrap();
    let s = Server::start(&dir);
    assert_eq!(s.with_key(&look, "GET", "/api/state", b"", "192.0.2.14").0, 401, "past its last day");
    assert_eq!(s.with_key(&change, "GET", "/api/state", b"", local).0, 200, "keys are kept over a restart");
    let (data, output2) = s.stop();

    // No key is anywhere: not in the data folder (accounts, log, anything), not in the server's output.
    let mut files = Vec::new();
    every_file(&data, &mut files);
    for (name, b) in [(output.clone(), std::fs::read(&output).unwrap()), (output2.clone(), std::fs::read(&output2).unwrap())] {
        files.push((name, b));
    }
    for key in [&admin_key, &change, &look, &spare, &ended] {
        for (p, b) in &files {
            assert!(!holds(b, &key[8..]), "a key is in {}", p.display());
        }
    }
    // The log has the refusals with their addresses, the keys made and ended by name, and what was done
    // with a key.
    let log: String = files.iter().filter(|(p, _)| p.extension().map(|e| e == "jsonl").unwrap_or(false)).map(|(_, b)| String::from_utf8_lossy(b).to_string()).collect();
    assert!(log.contains("\"KeyRefused\"") && log.contains("192.0.2.11") && log.contains("192.0.2.77"));
    assert!(log.contains("Made a key for other programs (read only)") && log.contains("\\\"Photo frame\\\""));
    assert!(log.contains("Revoked a key for other programs") && log.contains("Revoked riley's key for other programs"));
    assert!(log.contains("with the key \\\"Backup\\\""), "an upload with a key says so");
    let _ = std::fs::remove_dir_all(&dir);
}
