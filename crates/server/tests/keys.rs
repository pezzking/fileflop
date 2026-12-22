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
        Server::start_with(dir, &[])
    }

    /// (Another program, such as a test running beside this one, may take the free port first: then on another.)
    fn start_with(dir: &Path, env: &[(&str, &str)]) -> Server {
        (0..10).find_map(|_| Server::try_start(dir, env)).expect("the server started")
    }

    /// None when its port was taken before it could listen there.
    fn try_start(dir: &Path, env: &[(&str, &str)]) -> Option<Server> {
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
            .envs(env.iter().copied())
            .stdout(Stdio::from(out.try_clone().unwrap()))
            .stderr(Stdio::from(out))
            .spawn()
            .unwrap();
        let mut s = Server { child, port, data, output };
        for _ in 0..200 {
            std::thread::sleep(std::time::Duration::from_millis(50));
            // (Its own words, not only an open port: that may be another program's.)
            let said = std::fs::read_to_string(&s.output).unwrap_or_default();
            if let Some(end) = s.child.try_wait().unwrap() {
                assert!(said.contains("can't listen on"), "the server ended ({end}): {said}");
                return None;
            }
            if said.contains(": listening on ") && std::net::TcpStream::connect(("127.0.0.1", port)).is_ok() {
                return Some(s);
            }
        }
        panic!("the server didn't start in time");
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
        s.read_to_end(&mut buf).unwrap_or_else(|e| panic!("{method} {path}: {e}, after {} bytes", buf.len()));
        let end = buf.windows(4).position(|w| w == b"\r\n\r\n").unwrap_or(buf.len());
        let head = String::from_utf8_lossy(&buf[..end]).to_string();
        let status = head.split_whitespace().nth(1).and_then(|s| s.parse().ok()).unwrap_or(0);
        let body = &buf[(end + 4).min(buf.len())..];
        // (A long answer made in memory comes in chunks.)
        let chunked = head.lines().any(|l| l.eq_ignore_ascii_case("transfer-encoding: chunked"));
        let body = if chunked { unchunked(body) } else { body.to_vec() };
        (status, head, body)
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

/// The chunks of an answer, put together.
fn unchunked(mut rest: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    while let Some(end) = rest.windows(2).position(|w| w == b"\r\n") {
        let n = usize::from_str_radix(std::str::from_utf8(&rest[..end]).unwrap().trim(), 16).unwrap();
        if n == 0 {
            break;
        }
        out.extend_from_slice(&rest[end + 2..end + 2 + n]);
        rest = &rest[end + 2 + n + 2..];
    }
    out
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

// ───────────────────────── agents: /mcp ─────────────────────────

impl Server {
    /// A question to `/mcp` with the greeting kind of protocol: the status and the answer.
    fn mcp(&self, key: &str, method: &str, params: Value) -> (u16, Value) {
        let body = json!({ "jsonrpc": "2.0", "id": 7, "method": method, "params": params }).to_string();
        let auth = format!("Bearer {key}");
        let (status, _, b) = self.ask("POST", "/mcp", &[("Authorization", &auth), ("Content-Type", "application/json"), ("MCP-Protocol-Version", "2025-11-25")], body.as_bytes());
        (status, serde_json::from_slice(&b).unwrap_or(Value::Null))
    }

    /// A tool used: the texts of the answer, or (Err) what it says is wrong.
    fn tool(&self, key: &str, name: &str, args: Value) -> Result<Vec<String>, String> {
        let (status, v) = self.mcp(key, "tools/call", json!({ "name": name, "arguments": args }));
        assert_eq!(status, 200, "{name}: {v}");
        let texts: Vec<String> = v["result"]["content"].as_array().unwrap_or_else(|| panic!("{name}: {v}")).iter().map(|c| c["text"].as_str().unwrap().to_string()).collect();
        if v["result"]["isError"] == true {
            Err(texts.concat())
        } else {
            Ok(texts)
        }
    }

    fn tool_names(&self, key: &str) -> Vec<String> {
        let (_, v) = self.mcp(key, "tools/list", json!({}));
        v["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap().to_string()).collect()
    }

    fn limited_key(&self, cookie: &str, name: &str, change: bool, limit: Value) -> (u16, Value) {
        self.as_page(cookie, "POST", "/api/keys", &json!({ "Make": { "name": name, "change": change, "last_day": "", "limit": limit } }))
    }
}

#[test]
fn an_agent_reads_and_writes_what_its_key_sees_and_nothing_else() {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("fileflop-mcp-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let s = Server::start(&dir);
    let admin = s.sign_in("admin", ADMIN_PASSWORD);
    assert_eq!(s.as_page(&admin, "POST", "/api/admin", &json!({ "AddPerson": { "name": "riley", "display": "Riley", "password": RILEY_PASSWORD, "admin": false } })).0, 200);
    let riley = s.sign_in("riley", RILEY_PASSWORD);
    let full = s.make_key(&riley, "Agent", true, "");
    let look = s.make_key(&riley, "Reader", false, "");

    // Files, through the API: /Notes/todo.md, /Notes/deep/more.md, /Private/diary.md.
    let (_, state) = s.with_key(&full, "GET", "/api/state", b"", "127.0.0.1");
    let home = home_of(&state);
    for (at, name) in [("/", "Notes"), ("/Notes", "deep"), ("/", "Private"), ("/", "Notes2")] {
        let op = json!({ "root": home, "op": { "NewFolder": { "dir": at, "name": name } } }).to_string();
        assert_eq!(s.with_key(&full, "POST", "/api/op", op.as_bytes(), "127.0.0.1").0, 200);
    }
    for (at, name, text) in [("/Notes", "todo.md", "# To do\n- paint the fence\n"), ("/Notes/deep", "more.md", "more\n"), ("/Private", "diary.md", "SECRETDIARY\n"), ("/Notes2", "todo.md", "OTHERTODO\n")] {
        assert_eq!(s.with_key(&full, "POST", &format!("/api/upload?root={home}&dir={at}&name={name}"), text.as_bytes(), "127.0.0.1").0, 200);
    }

    // ── who may ask at all ──
    let hello = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }).to_string();
    let (status, head, _) = s.ask("POST", "/mcp", &[], hello.as_bytes());
    assert_eq!(status, 401);
    assert!(head.to_ascii_lowercase().contains("www-authenticate: bearer"));
    assert_eq!(s.ask("POST", "/mcp", &[("Cookie", &riley), ("X-Fileflop", "1")], hello.as_bytes()).0, 401, "a session is no key here");
    let auth = format!("Bearer {full}");
    assert_eq!(s.ask("POST", "/mcp", &[("Authorization", &auth), ("Origin", "https://evil.example.com")], hello.as_bytes()).0, 403);
    assert_eq!(s.ask("POST", "/mcp", &[("Authorization", &auth), ("Origin", &format!("http://127.0.0.1:{}", s.port))], hello.as_bytes()).0, 200);
    assert_eq!(s.ask("GET", "/mcp", &[("Authorization", &auth)], b"").0, 405);
    assert_eq!(s.ask("DELETE", "/mcp", &[("Authorization", &auth)], b"").0, 405);

    // ── both ways of speaking ──
    let (_, v) = s.mcp(&full, "initialize", json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "t", "version": "1" } }));
    assert_eq!(v["result"]["protocolVersion"], "2025-06-18");
    assert!(v["result"]["capabilities"]["tools"].is_object());
    let about = v["result"]["instructions"].as_str().unwrap();
    assert!(about.contains("upload_file") && about.contains("download_file"), "an agent is told at once that it can add and fetch files: {about}");
    let (_, v) = s.mcp(&full, "initialize", json!({ "protocolVersion": "1999-01-01" }));
    assert_eq!(v["result"]["protocolVersion"], "2025-11-25");
    let (status, _, b) = s.ask("POST", "/mcp", &[("Authorization", &auth)], br#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#);
    assert_eq!((status, b.len()), (202, 0));
    assert_eq!(s.mcp(&full, "resources/list", json!({})).1["error"]["code"], -32601);
    assert_eq!(s.mcp(&full, "tools/call", json!({ "name": "nothing" })).1["error"]["code"], -32602);
    assert_eq!(s.ask("POST", "/mcp", &[("Authorization", &auth)], b"{").0, 400);
    let now = |method: &str, version: &str, heads: &[(&str, &str)], mut params: Value| {
        params["_meta"] = json!({ "io.modelcontextprotocol/protocolVersion": version, "io.modelcontextprotocol/clientCapabilities": {} });
        let body = json!({ "jsonrpc": "2.0", "id": "a", "method": method, "params": params }).to_string();
        let mut h = vec![("Authorization", auth.as_str())];
        h.extend_from_slice(heads);
        let (status, _, b) = s.ask("POST", "/mcp", &h, body.as_bytes());
        (status, serde_json::from_slice::<Value>(&b).unwrap())
    };
    let v28 = ("MCP-Protocol-Version", "2026-07-28");
    let (status, v) = now("server/discover", "2026-07-28", &[v28, ("Mcp-Method", "server/discover")], json!({}));
    assert_eq!((status, &v["result"]["resultType"], &v["result"]["supportedVersions"][0]), (200, &json!("complete"), &json!("2026-07-28")));
    let (status, v) = now("tools/call", "2026-07-28", &[v28, ("Mcp-Method", "tools/call"), ("Mcp-Name", "list_pads")], json!({ "name": "list_pads", "arguments": {} }));
    assert_eq!((status, &v["result"]["resultType"]), (200, &json!("complete")));
    let (status, v) = now("tools/call", "2026-07-28", &[v28, ("Mcp-Method", "tools/call"), ("Mcp-Name", "read_pad")], json!({ "name": "list_pads" }));
    assert_eq!((status, &v["error"]["code"]), (400, &json!(-32020)));
    let (status, v) = now("ping", "2030-01-01", &[("MCP-Protocol-Version", "2030-01-01")], json!({}));
    assert_eq!((status, &v["error"]["code"]), (400, &json!(-32022)));

    // ── pads ──
    let made = s.tool(&full, "create_pad", json!({ "title": "Release plan", "text": "one\ntwo" })).unwrap();
    assert!(made[0].contains("Release plan"));
    s.tool(&full, "append_to_pad", json!({ "pad": "release plan", "text": "three é" })).unwrap();
    s.tool(&full, "append_to_pad", json!({ "pad": "Release plan", "text": "four" })).unwrap();
    s.tool(&full, "edit_pad", json!({ "pad": "Release plan", "old_text": "two", "new_text": "2" })).unwrap();
    assert_eq!(s.tool(&look, "read_pad", json!({ "pad": "Release plan" })).unwrap()[1], "one\n2\nthree é\nfour");
    assert!(s.tool(&full, "edit_pad", json!({ "pad": "Release plan", "old_text": "nine", "new_text": "9" })).is_err());
    assert!(s.tool(&look, "search_pads", json!({ "query": "THREE release" })).unwrap()[0].contains("three é"));
    // (The page sees the same text.)
    let (_, pads) = s.as_page(&riley, "GET", "/api/pads", &Value::Null);
    let id = pads.as_array().unwrap().iter().find(|p| p["title"] == "Release plan").unwrap()["id"].as_str().unwrap().to_string();
    assert_eq!(s.as_page(&riley, "GET", &format!("/api/pad?pad={id}"), &Value::Null).1["text"], "one\n2\nthree é\nfour");
    assert!(s.tool(&s.make_key(&admin, "Other", true, ""), "read_pad", json!({ "pad": id })).is_err(), "another person's pad");

    // ── files ──
    let read = s.tool(&full, "read_file", json!({ "path": "/Notes/todo.md" })).unwrap();
    assert_eq!(read[1], "# To do\n- paint the fence\n");
    let stamp = serde_json::from_str::<Value>(&read[0]).unwrap()["stamp"].as_str().unwrap().to_string();
    s.tool(&full, "edit_file", json!({ "place": "My files", "path": "/Notes/todo.md", "old_text": "fence", "new_text": "door" })).unwrap();
    // (The text of before is in the trash.)
    let mut kept = Vec::new();
    every_file(&s.data, &mut kept);
    assert!(kept.iter().any(|(_, b)| b == b"# To do\n- paint the fence\n"), "a copy of before");
    let late = s.tool(&full, "write_file", json!({ "path": "/Notes/todo.md", "text": "X", "stamp": stamp })).unwrap_err();
    assert!(late.contains("was changed by someone else") && !late.contains('{'), "{late}");
    s.tool(&full, "create_file", json!({ "path": "/Notes/plan.md", "text": "made by an agent" })).unwrap();
    assert!(s.tool(&full, "create_file", json!({ "path": "/Notes/plan.md", "text": "again" })).is_err());
    assert!(s.tool(&full, "create_file", json!({ "path": "/Notes/plan.exe", "text": "x" })).is_err());
    assert_eq!(s.tool(&full, "read_file", json!({ "path": "/Notes/plan.md" })).unwrap()[1], "made by an agent");
    assert!(s.tool(&full, "find_files", json!({ "query": "PLAN" })).unwrap()[0].contains("/Notes/plan.md"));
    for out in ["/../admin", "/Notes/../../admin", "/.fileflop", "../../accounts.json"] {
        assert!(s.tool(&full, "list_folder", json!({ "path": out })).is_err(), "{out}");
    }

    // ── a read-only key ──
    let names = s.tool_names(&look);
    assert!(names.contains(&"read_pad".to_string()) && !names.iter().any(|n| n.starts_with("create") || n.starts_with("edit") || n.starts_with("write") || n.starts_with("append")), "{names:?}");
    for (tool, args) in [("create_pad", json!({ "title": "a", "text": "b" })), ("append_to_pad", json!({ "pad": "Release plan", "text": "b" })), ("create_file", json!({ "path": "/a.md", "text": "b" })), ("edit_file", json!({ "path": "/Notes/todo.md", "old_text": "door", "new_text": "b" }))] {
        assert!(s.tool(&look, tool, args).unwrap_err().contains("only read"), "{tool}");
    }

    // ── a limited key: one folder, no Scratchpad ──
    assert_eq!(s.limited_key(&riley, "None", false, json!({ "pads": false, "places": [] })).0, 400);
    assert_eq!(s.limited_key(&riley, "Gone", false, json!({ "pads": false, "places": [{ "root": home, "path": "/Nope" }] })).0, 400);
    let (_, admins) = s.as_page(&admin, "GET", "/api/state", &Value::Null);
    assert_eq!(s.limited_key(&riley, "Theirs", false, json!({ "pads": false, "places": [{ "root": home_of(&admins.to_string()), "path": "/" }] })).0, 404);
    let (status, v) = s.limited_key(&riley, "Notes only", true, json!({ "pads": false, "places": [{ "root": home, "path": "/Notes" }] }));
    assert_eq!(status, 200, "{v}");
    let notes = v["made"].as_str().unwrap().to_string();
    assert!(v["keys"].as_array().unwrap().iter().any(|k| k["limit"]["places"][0]["path"] == "/Notes" && k["limit"]["places"][0]["name"] == "My files"));
    #[cfg(unix)]
    {
        // (A link in the folder that leads out of it, still inside the home.)
        fn find(dir: &Path) -> Option<PathBuf> {
            std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).filter(|p| p.is_dir()).find_map(|p| if p.file_name()? == "Notes" { Some(p) } else { find(&p) })
        }
        let real = find(&s.data).expect("the Notes folder on the disk");
        std::os::unix::fs::symlink("../Private", real.join("way-out")).unwrap();
        std::os::unix::fs::symlink("../Private/diary.md", real.join("diary-link.md")).unwrap();
    }
    assert_eq!(s.tool(&notes, "read_file", json!({ "path": "/Notes/deep/more.md" })).unwrap()[1], "more\n");
    let listed = s.tool(&notes, "list_folder", json!({ "path": "/Notes" })).unwrap().concat();
    assert!(listed.contains("todo.md") && !listed.contains("way-out") && !listed.contains("diary"), "{listed}");
    let top = s.tool(&notes, "list_folder", json!({})).unwrap().concat();
    assert!(top.contains("/Notes") && !top.contains("Private"), "{top}");
    for path in ["/Private/diary.md", "/Notes/../Private/diary.md", "/Notes/way-out/diary.md", "/Notes/diary-link.md", "/Notes2/todo.md", "/Nope"] {
        assert_eq!(s.tool(&notes, "read_file", json!({ "path": path })).unwrap_err(), "That isn't there, or this key may not see it.", "{path}");
    }
    assert!(s.tool(&notes, "edit_file", json!({ "path": "/Private/diary.md", "old_text": "SECRETDIARY", "new_text": "x" })).is_err());
    assert!(s.tool(&notes, "write_file", json!({ "path": "/Notes2/todo.md", "text": "x", "stamp": "" })).is_err());
    assert!(s.tool(&notes, "create_file", json!({ "path": "/Private/new.md", "text": "x" })).is_err());
    assert!(s.tool(&notes, "create_file", json!({ "path": "/new.md", "text": "x" })).is_err());
    s.tool(&notes, "create_file", json!({ "path": "/Notes/deep/new.md", "text": "ok" })).unwrap();
    let found = s.tool(&notes, "find_files", json!({ "query": "md" })).unwrap().concat();
    assert!(found.contains("/Notes/todo.md") && !found.contains("diary") && !found.contains("Notes2"), "{found}");
    // What is inside files: the server reads them shortly after they are put there.
    let mut seen = String::new();
    for _ in 0..100 {
        seen = s.tool(&full, "search_files", json!({ "query": "SECRETDIARY" })).map(|t| t.concat()).unwrap_or_else(|e| e);
        if seen.contains("/Private/diary.md") || seen.contains("switched off") {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    assert!(seen.contains("/Private/diary.md"), "{seen}");
    assert!(!s.tool(&notes, "search_files", json!({ "query": "SECRETDIARY" })).unwrap().concat().contains("diary"));
    assert!(s.tool(&notes, "search_files", json!({ "query": "door" })).unwrap().concat().contains("/Notes/todo.md"));
    assert!(!s.tool_names(&notes).iter().any(|n| n.contains("pad")));
    for (tool, args) in [("list_pads", json!({})), ("read_pad", json!({ "pad": id })), ("search_pads", json!({ "query": "one" })), ("create_pad", json!({ "title": "a", "text": "b" }))] {
        assert!(s.tool(&notes, tool, args).unwrap_err().contains("may not see the Scratchpad"), "{tool}");
    }
    // And the rest of the API is closed to it, whatever the route.
    for (method, path) in [("GET", "/api/state".to_string()), ("GET", format!("/api/list?root={home}&path=/Notes")), ("GET", format!("/api/index?root={home}")), ("GET", format!("/api/file?root={home}&path=/Private/diary.md")), ("GET", "/api/pads".into()), ("GET", "/api/starred".into()), ("GET", "/api/events".into()), ("POST", "/api/op".into()), ("POST", format!("/api/upload?root={home}&dir=/Notes&name=x.txt"))] {
        let (status, text) = s.with_key(&notes, method, &path, b"{}", "127.0.0.1");
        assert!(status == 403 && text.contains("limited"), "{path}: {status} {text}");
    }

    // ── read here, write there ──
    let (status, v) = s.limited_key(&riley, "Each its own", false, json!({ "pads": true, "pads_change": false, "places": [{ "root": home, "path": "/", "change": true }, { "root": home, "path": "/Private", "change": false }, { "root": home, "path": "/Private/open", "change": true }] }));
    assert_eq!(status, 400, "a folder that isn't there: {v}");
    assert_eq!(s.as_page(&riley, "POST", "/api/op", &json!({ "root": home, "op": { "NewFolder": { "dir": "/Private", "name": "open" } } })).0, 200);
    let (status, v) = s.limited_key(&riley, "Each its own", false, json!({ "pads": true, "pads_change": false, "places": [{ "root": home, "path": "/", "change": true }, { "root": home, "path": "/Private", "change": false }, { "root": home, "path": "/Private/open", "change": true }] }));
    assert_eq!(status, 200, "{v}");
    let each = v["made"].as_str().unwrap().to_string();
    assert!(v["keys"].as_array().unwrap().iter().any(|k| k["name"] == "Each its own" && k["change"] == true && k["limit"]["pads_change"] == false && k["limit"]["places"][1]["change"] == false));
    let names = s.tool_names(&each);
    assert!(names.contains(&"write_file".to_string()) && names.contains(&"read_pad".to_string()) && !names.contains(&"edit_pad".to_string()), "{names:?}");
    assert!(s.tool(&each, "read_pad", json!({ "pad": "Release plan" })).is_ok());
    for (tool, args) in [("create_pad", json!({ "title": "a", "text": "b" })), ("append_to_pad", json!({ "pad": "Release plan", "text": "b" }))] {
        assert!(s.tool(&each, tool, args).unwrap_err().contains("only read the Scratchpad"), "{tool}");
    }
    s.tool(&each, "create_file", json!({ "path": "/each.md", "text": "ok" })).unwrap();
    s.tool(&each, "create_file", json!({ "path": "/Private/open/each.md", "text": "ok" })).unwrap();
    let read = s.tool(&each, "read_file", json!({ "path": "/Private/diary.md" })).unwrap();
    assert!(read[0].contains("\"may_write\": false"), "{read:?}");
    let stamp = serde_json::from_str::<Value>(&read[0]).unwrap()["stamp"].clone();
    let refused = [
        ("create_file", json!({ "path": "/Private/new.md", "text": "x" })),
        ("edit_file", json!({ "path": "/Private/diary.md", "old_text": "SECRETDIARY", "new_text": "x" })),
        ("write_file", json!({ "path": "/Private/diary.md", "text": "x", "stamp": stamp })),
        // (By another way to the same file: the link in the Notes folder.)
        ("edit_file", json!({ "path": "/Notes/diary-link.md", "old_text": "SECRETDIARY", "new_text": "x" })),
        ("create_file", json!({ "path": "/Notes/way-out/new.md", "text": "x" })),
    ];
    for (tool, args) in refused {
        let said = s.tool(&each, tool, args.clone()).unwrap_err();
        assert!(said.contains("only read there"), "{tool} {args}: {said}");
    }
    let places: Value = serde_json::from_str(&s.tool(&each, "list_places", json!({})).unwrap()[0]).unwrap();
    let mine = &places["places"][0];
    assert!(mine["may_write"] == true && mine.get("only").is_none() && mine["folders"][0] == json!({ "path": "/Private", "may_write": false }) && mine["folders"][1]["may_write"] == true, "{places}");
    // The folder that is only read gets another name: nothing is written around it any more, and it stays unwritten.
    let rename = |from: &str, to: &str| assert_eq!(s.as_page(&riley, "POST", "/api/op", &json!({ "root": home, "op": { "Rename": { "path": from, "name": to } } })).0, 200);
    rename("/Private", "Secret");
    for path in ["/Secret/new.md", "/other.md"] {
        assert!(s.tool(&each, "create_file", json!({ "path": path, "text": "x" })).unwrap_err().contains("renamed or removed"), "{path}");
    }
    rename("/Secret", "Private");
    s.tool(&each, "create_file", json!({ "path": "/other.md", "text": "x" })).unwrap();

    // ── only the Scratchpad ──
    let (_, v) = s.limited_key(&riley, "Pads only", false, json!({ "pads": true, "places": [] }));
    let pads_only = v["made"].as_str().unwrap().to_string();
    assert!(s.tool_names(&pads_only).iter().all(|n| n.contains("pad")));
    assert!(s.tool(&pads_only, "read_pad", json!({ "pad": "Release plan" })).is_ok());
    assert!(s.tool(&pads_only, "read_file", json!({ "place": home, "path": "/Notes/todo.md" })).is_err());
    assert!(s.tool(&pads_only, "find_files", json!({ "query": "todo" })).unwrap().concat().contains("\"found\": []"));

    // ── the folder renamed: the key sees nothing of it; ended: refused ──
    let op = json!({ "root": home, "op": { "Rename": { "path": "/Notes", "name": "Moved" } } }).to_string();
    assert_eq!(s.with_key(&full, "POST", "/api/op", op.as_bytes(), "127.0.0.1").0, 200);
    assert!(s.tool(&notes, "read_file", json!({ "path": "/Moved/todo.md" })).is_err());
    let (_, mine) = s.as_page(&riley, "GET", "/api/keys", &Value::Null);
    let key_id = mine.as_array().unwrap().iter().find(|k| k["name"] == "Notes only").unwrap()["id"].as_str().unwrap().to_string();
    assert_eq!(s.as_page(&riley, "POST", "/api/keys", &json!({ "End": { "id": key_id } })).0, 200);
    assert_eq!(s.mcp(&notes, "tools/list", json!({})).0, 401);

    // The log says which key; no key is in the data folder or the output.
    let (_, log) = s.as_page(&admin, "GET", "/api/log", &Value::Null);
    assert!(log.to_string().contains("saved by an agent") && log.to_string().contains("Notes only"));
    let (data, output) = s.stop();
    let mut files = Vec::new();
    every_file(&data, &mut files);
    files.push((output.clone(), std::fs::read(&output).unwrap()));
    for key in [&full, &look, &notes, &pads_only, &each] {
        for (p, b) in &files {
            assert!(!holds(b, key), "a key is in {}", p.display());
        }
    }
    // A Fileflop from before limits reads a limited key's hash as one no key has.
    let accounts = files.iter().find(|(p, _)| p.file_name().is_some_and(|n| n == "accounts.json")).map(|(_, b)| String::from_utf8_lossy(b).to_string()).unwrap();
    assert!(accounts.contains("\"limited:"));
    // One from before "read here, write there" would let that key write everything: it doesn't know it either.
    assert!(accounts.contains("\"limited-each:"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Search by meaning set up by the environment, with a made-up embedding server: an agent finds what its key
/// sees and nothing else, and the embedding server's key is nowhere to be read.
#[test]
fn an_agent_finds_by_meaning_only_what_its_key_sees() {
    const EMBEDDING_KEY: &str = "embedding-key-Wm41";
    let embedder = tiny_http::Server::http("127.0.0.1:0").unwrap();
    let url = format!("http://{}", embedder.server_addr());
    std::thread::spawn(move || {
        for mut req in embedder.incoming_requests() {
            let mut body = String::new();
            let _ = req.as_reader().read_to_string(&mut body);
            let v: Value = serde_json::from_str(&body).unwrap();
            let allowed = req.headers().iter().any(|h| h.value == format!("Bearer {EMBEDDING_KEY}"));
            let about = |t: &str| if ["boiler", "heating"].iter().any(|w| t.contains(w)) { json!([1.0, 0.1]) } else { json!([0.1, 1.0]) };
            let data: Vec<Value> = v["input"].as_array().unwrap().iter().enumerate().map(|(n, t)| json!({ "index": n, "embedding": about(t.as_str().unwrap()) })).collect();
            let _ = req.respond(tiny_http::Response::from_string(json!({ "data": data }).to_string()).with_status_code(if allowed { 200 } else { 401 }));
        }
    });
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("fileflop-meaning-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let s = Server::start_with(&dir, &[("FILEFLOP_EMBEDDINGS_URL", &url), ("FILEFLOP_EMBEDDINGS_MODEL", "made-up"), ("FILEFLOP_EMBEDDINGS_KEY", EMBEDDING_KEY)]);
    let admin = s.sign_in("admin", ADMIN_PASSWORD);
    let full = s.make_key(&admin, "Agent", false, "");
    let home = home_of(&s.with_key(&full, "GET", "/api/state", b"", "127.0.0.1").1);
    for name in ["Notes", "Private"] {
        assert_eq!(s.as_page(&admin, "POST", "/api/op", &json!({ "root": home, "op": { "NewFolder": { "dir": "/", "name": name } } })).0, 200);
    }
    for (at, name, text) in [("/Notes", "a.txt", "the boiler\n"), ("/Notes", "b.txt", "a cat\n"), ("/Notes", "c.txt", "a dog\n"), ("/Private", "d.txt", "SECRETDIARY boiler\n")] {
        assert_eq!(s.ask("POST", &format!("/api/upload?root={home}&dir={at}&name={name}"), &[("Cookie", &admin), ("X-Fileflop", "1")], text.as_bytes()).0, 200);
    }
    let found = |key: &str| s.tool(key, "search_files", json!({ "query": "heating" })).unwrap().concat();
    let all = (0..200).any(|_| {
        std::thread::sleep(std::time::Duration::from_millis(100));
        let f = found(&full);
        f.contains("/Notes/a.txt") && f.contains("/Private/d.txt") && f.contains("\"by\": \"meaning\"")
    });
    assert!(all, "{}", found(&full));
    assert!(!found(&full).contains("b.txt"), "what is about something else isn't");
    let (_, v) = s.limited_key(&admin, "Notes only", false, json!({ "pads": false, "places": [{ "root": home, "name": "", "path": "/Notes" }] }));
    let notes = v["made"].as_str().unwrap();
    let f = found(notes);
    assert!(f.contains("/Notes/a.txt") && !f.contains("d.txt") && !f.contains("SECRETDIARY"), "{f}");
    assert!(s.tool(notes, "search_pads", json!({ "query": "heating" })).is_err());
    // The environment's settings can't be changed on the page, and its key isn't shown or written.
    let (_, v) = s.as_page(&admin, "GET", "/api/admin", &Value::Null);
    assert!(v["meaning"]["has_key"] == true && v["meaning"]["settings"]["enabled"] == true && !v.to_string().contains(EMBEDDING_KEY));
    let mut other = v["meaning"]["settings"].clone();
    other["url"] = json!("http://192.0.2.1");
    let body = json!({ "SaveMeaning": other }).to_string();
    let (status, _, b) = s.ask("POST", "/api/admin", &[("Cookie", &admin), ("X-Fileflop", "1"), ("Content-Type", "application/json")], body.as_bytes());
    let said = String::from_utf8_lossy(&b);
    assert!(status == 400 && said.contains("FILEFLOP_EMBEDDINGS_URL"), "{status} {said}");
    let (data, output) = s.stop();
    let mut files = vec![(output.clone(), std::fs::read(&output).unwrap())];
    every_file(&data, &mut files);
    assert!(files.iter().any(|(p, _)| p.ends_with("index/meaning/list.json")));
    for (p, b) in &files {
        assert!(!holds(b, EMBEDDING_KEY), "the key is in {}", p.display());
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A restart (an update) signs nobody out; signing out, and a new password, hold across it.
#[test]
fn a_restart_signs_nobody_out() {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("fileflop-restart-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    // With an encryption key: what Fileflop keeps itself is encrypted, the sign-ins too.
    let key = dir.join("key");
    std::fs::write(&key, "MDEyMzQ1Njc4OTAxMjM0NTY3ODkwMTIzNDU2Nzg5MDE=").unwrap();
    let env = [("FILEFLOP_ENCRYPTION_KEY_FILE", key.to_str().unwrap())];
    let s = Server::start_with(&dir, &env);
    let admin = s.sign_in("admin", ADMIN_PASSWORD);
    let (status, v) = s.as_page(&admin, "POST", "/api/admin", &json!({ "AddPerson": { "name": "riley", "display": "Riley", "password": RILEY_PASSWORD, "admin": false } }));
    assert_eq!(status, 200);
    assert!(v["disk"]["total"].as_u64().unwrap() > v["disk"]["free"].as_u64().unwrap(), "an admin sees the room on the disk: {}", v["disk"]);
    let riley_id = v["users"].as_array().unwrap().iter().find(|u| u["name"] == "riley").unwrap()["id"].as_str().unwrap().to_string();
    let riley = s.sign_in("riley", RILEY_PASSWORD);
    let phone = s.sign_in("riley", RILEY_PASSWORD);
    let left = s.sign_in("riley", RILEY_PASSWORD);
    assert_eq!(s.as_page(&left, "POST", "/api/sign-out", &Value::Null).0, 200);
    let (data, _) = s.stop();

    // Neither a cookie nor who it belongs to can be read in the data folder.
    let file = std::fs::read(data.join("config/sessions.json")).unwrap();
    for c in [&admin, &riley, &phone] {
        assert!(!holds(&file, c.split_once('=').unwrap().1));
    }
    assert!(!holds(&file, &riley_id), "encrypted with the server's key");

    let s = Server::start_with(&dir, &env);
    for c in [&admin, &riley, &phone] {
        assert_eq!(s.as_page(c, "GET", "/api/admin", &Value::Null).0, 200, "still signed in");
    }
    assert_eq!(s.as_page(&left, "GET", "/api/admin", &Value::Null).0, 401, "signed out stays signed out");
    let (_, mine) = s.as_page(&riley, "GET", "/api/admin", &Value::Null);
    assert!(mine["disk"].is_null(), "not a member's business");
    // One's own password is changed only with the current one: without it, or with a wrong one, nothing changes.
    let (status, said) = s.as_page(&riley, "POST", "/api/admin", &json!({ "SetPassword": { "id": riley_id, "password": "taken over by someone" } }));
    assert_eq!(status, 403, "{said}");
    let (status, said) = s.as_page(&riley, "POST", "/api/admin", &json!({ "SetPassword": { "id": riley_id, "password": "taken over by someone", "current": "a wrong guess" } }));
    assert_eq!(status, 403, "{said}");
    assert!(!said.to_string().contains("a wrong guess"), "the password is never said back");
    assert_eq!(s.as_page(&phone, "GET", "/api/admin", &Value::Null).0, 200, "nothing changed");
    // A new password ends the person's other sign-ins, and nobody else's.
    assert_eq!(s.as_page(&riley, "POST", "/api/admin", &json!({ "SetPassword": { "id": riley_id, "password": "riley's next long password", "current": RILEY_PASSWORD } })).0, 200);
    assert_eq!(s.as_page(&phone, "GET", "/api/admin", &Value::Null).0, 401);
    s.stop();
    let s = Server::start_with(&dir, &env);
    assert_eq!(s.as_page(&phone, "GET", "/api/admin", &Value::Null).0, 401);
    assert_eq!(s.as_page(&riley, "GET", "/api/admin", &Value::Null).0, 200);
    assert_eq!(s.as_page(&admin, "GET", "/api/admin", &Value::Null).0, 200);
    s.stop();
    let _ = std::fs::remove_dir_all(&dir);
}

// ───────────────────────── agents add any file: upload_file ─────────────────────────

impl Server {
    /// The file of a ticket, sent as `PUT /mcp/upload` from `from`: the status and the answer.
    fn put(&self, ticket: &str, body: &[u8], from: &str) -> (u16, String) {
        let auth = format!("Bearer {ticket}");
        let (status, _, b) = self.ask("PUT", "/mcp/upload", &[("Authorization", &auth), ("X-Forwarded-For", from)], body);
        (status, String::from_utf8_lossy(&b).to_string())
    }

    /// The same, sent in chunks, without saying how big it is.
    fn put_chunked(&self, ticket: &str, body: &[u8], from: &str) -> u16 {
        let mut s = std::net::TcpStream::connect(("127.0.0.1", self.port)).unwrap();
        let head = format!("PUT /mcp/upload HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\nTransfer-Encoding: chunked\r\nAuthorization: Bearer {ticket}\r\nX-Forwarded-For: {from}\r\n\r\n");
        s.write_all(head.as_bytes()).unwrap();
        s.write_all(format!("{:x}\r\n", body.len()).as_bytes()).unwrap();
        s.write_all(body).unwrap();
        s.write_all(b"\r\n0\r\n\r\n").unwrap();
        let mut buf = Vec::new();
        let _ = s.read_to_end(&mut buf);
        String::from_utf8_lossy(&buf).split_whitespace().nth(1).and_then(|s| s.parse().ok()).unwrap_or(0)
    }

    /// A file's bytes, read with a key; None when it isn't there.
    fn raw(&self, key: &str, home: &str, path: &str) -> Option<Vec<u8>> {
        let (status, _, b) = self.ask("GET", &format!("/api/file?root={home}&path={path}&mode=raw"), &[("Authorization", &format!("Bearer {key}"))], b"");
        (status == 200).then_some(b)
    }

    /// `upload_file` without base64: the ticket, and the whole answer.
    fn ticket(&self, key: &str, args: Value) -> Result<(String, Value), String> {
        let said: Value = serde_json::from_str(&self.tool(key, "upload_file", args)?[0]).unwrap();
        let header = said["header"].as_str().unwrap();
        Ok((header.strip_prefix("Authorization: Bearer ").unwrap().to_string(), said))
    }
}

/// Bytes that aren't text: every value a byte can have, and more.
fn binary(n: usize) -> Vec<u8> {
    (0..n).map(|i| (i * 7 + i / 256) as u8).collect()
}

#[test]
fn an_agent_adds_any_file_by_base64_or_a_ticket_and_only_where_its_key_may_write() {
    use base64::Engine;
    let b64 = |b: &[u8]| base64::engine::general_purpose::STANDARD.encode(b);
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("fileflop-mcp-upload-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let s = Server::start(&dir);
    let admin = s.sign_in("admin", ADMIN_PASSWORD);
    let (status, v) = s.as_page(&admin, "POST", "/api/admin", &json!({ "AddPerson": { "name": "riley", "display": "Riley", "password": RILEY_PASSWORD, "admin": false } }));
    assert_eq!(status, 200);
    let riley_id = v["users"].as_array().unwrap().iter().find(|u| u["name"] == "riley").unwrap()["id"].as_str().unwrap().to_string();
    let riley = s.sign_in("riley", RILEY_PASSWORD);
    let full = s.make_key(&riley, "Uploader", true, "");
    let look = s.make_key(&riley, "Reader", false, "");
    let home = home_of(&s.with_key(&full, "GET", "/api/state", b"", "127.0.0.1").1);
    for name in ["Inbox", "Private"] {
        assert_eq!(s.as_page(&riley, "POST", "/api/op", &json!({ "root": home, "op": { "NewFolder": { "dir": "/", "name": name } } })).0, 200);
    }
    let mut tickets: Vec<String> = Vec::new();

    // ── small: in the call, as base64 ──
    let blob = binary(3000);
    assert!(String::from_utf8(blob.clone()).is_err(), "not text");
    // (Broken over lines and without its padding, as some agents send it.)
    let mut coded = b64(&blob);
    coded = coded.trim_end_matches('=').to_string();
    coded.insert(40, '\n');
    let said: Value = serde_json::from_str(&s.tool(&full, "upload_file", json!({ "path": "/Inbox/blob.bin", "base64": coded })).unwrap()[0]).unwrap();
    assert_eq!(said, json!({ "made": "/Inbox/blob.bin", "place": "My files", "size": 3000 }));
    assert_eq!(s.raw(&full, &home, "/Inbox/blob.bin").unwrap(), blob, "byte for byte");
    let refused = [
        (json!({ "path": "/Inbox/bad.bin", "base64": "not base64!" }), "isn't base64"),
        (json!({ "path": "/Inbox/big.bin", "base64": b64(&binary(5 * 1024 * 1024 + 1)) }), "without base64"),
        (json!({ "path": "/Inbox/blob.bin", "base64": b64(b"again") }), "already there"),
        (json!({ "path": "/Nope/x.bin", "base64": b64(b"x") }), "isn't there"),
        (json!({ "path": "/Inbox/blob.bin/x.bin", "base64": b64(b"x") }), "not a folder"),
        (json!({ "path": "/Inbox/sized.bin", "base64": b64(b"abc"), "size": 4 }), "holds 3"),
        (json!({ "path": "/Inbox/nothing.bin" }), "size"),
        (json!({ "path": "/Inbox/..", "base64": b64(b"x") }), "reserved"),
    ];
    for (args, words) in refused {
        let e = s.tool(&full, "upload_file", args.clone()).unwrap_err();
        assert!(e.contains(words), "{args}: {e}");
    }
    for path in ["/Inbox/bad.bin", "/Inbox/big.bin", "/Inbox/sized.bin"] {
        assert!(s.raw(&full, &home, path).is_none(), "{path}");
    }
    assert_eq!(s.raw(&full, &home, "/Inbox/blob.bin").unwrap(), blob, "a taken name is never replaced");

    // ── bigger: a ticket, and the file sent to the server ──
    let pdf = binary(2_000_000);
    let (ticket, said) = s.ticket(&full, json!({ "path": "/Inbox/report.pdf", "size": pdf.len() })).unwrap();
    tickets.push(ticket.clone());
    assert!(ticket.starts_with("ffu_") && ticket.len() == 68);
    let to = said["send_to"].as_str().unwrap();
    assert_eq!(to, format!("http://127.0.0.1:{}/mcp/upload", s.port));
    assert!(!to.contains("ffu_"), "no ticket in an address");
    assert!(said["command"].as_str().unwrap().contains(&format!("-H 'Authorization: Bearer {ticket}'")) && said["once"] == true && said["good_for_minutes"] == 10);
    assert!(s.raw(&full, &home, "/Inbox/report.pdf").is_none(), "nothing is there before it is sent");
    let (status, text) = s.put(&ticket, &pdf, "127.0.0.1");
    assert_eq!(status, 200, "{text}");
    let answer: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(answer, json!({ "made": "/Inbox/report.pdf", "place": "My files", "size": 2_000_000 }));
    assert_eq!(s.raw(&full, &home, "/Inbox/report.pdf").unwrap(), pdf, "byte for byte");
    let (status, text) = s.put(&ticket, b"other", "192.0.2.1");
    assert_eq!((status, text.as_str()), (401, "That ticket doesn't work. Ask for a new one with upload_file."), "once");
    assert_eq!(s.put(&format!("ffu_{:064}", 0), b"x", "192.0.2.2").0, 401, "a wrong ticket");
    assert_eq!(s.put(&full, b"x", "192.0.2.3").0, 401, "a key is no ticket");
    let (ticket, _) = s.ticket(&full, json!({ "path": "/Inbox/cookie.bin", "size": 1 })).unwrap();
    tickets.push(ticket.clone());
    assert_eq!(s.ask("PUT", "/mcp/upload", &[("Cookie", &riley), ("X-Fileflop", "1"), ("X-Forwarded-For", "192.0.2.4")], b"x").0, 401, "a cookie alone");
    assert_eq!(s.ask("GET", "/mcp/upload", &[("Authorization", &format!("Bearer {ticket}"))], b"").0, 405);
    assert_eq!(s.ask("PUT", "/mcp/upload", &[("Authorization", &format!("Bearer {ticket}")), ("Origin", "https://evil.example.com")], b"x").0, 403);
    assert_eq!(s.put(&ticket, b"x", "127.0.0.1").0, 200, "(neither used it up)");
    // A taken name: refused at the call; and when it was taken meanwhile, refused when sent.
    assert!(s.tool(&full, "upload_file", json!({ "path": "/Inbox/report.pdf", "size": 3 })).unwrap_err().contains("already there"));
    let (ticket, _) = s.ticket(&full, json!({ "path": "/Inbox/late.bin", "size": 3 })).unwrap();
    tickets.push(ticket.clone());
    s.tool(&full, "upload_file", json!({ "path": "/Inbox/late.bin", "base64": b64(b"one") })).unwrap();
    let (status, text) = s.put(&ticket, b"two", "127.0.0.1");
    assert!(status == 403 && text.contains("already there"), "{status} {text}");
    assert_eq!(s.raw(&full, &home, "/Inbox/late.bin").unwrap(), b"one");
    // Longer or shorter than said: refused, nothing kept, and the ticket is used up.
    for (n, body, how) in [(1, vec![1u8; 11], "length"), (2, vec![1u8; 5], "length"), (3, vec![1u8; 11], "chunked"), (4, vec![1u8; 5], "chunked")] {
        let name = format!("/Inbox/wrong-{n}.bin");
        let (ticket, _) = s.ticket(&full, json!({ "path": name, "size": 10 })).unwrap();
        tickets.push(ticket.clone());
        let status = if how == "chunked" { s.put_chunked(&ticket, &body, "127.0.0.1") } else { s.put(&ticket, &body, "127.0.0.1").0 };
        assert_eq!(status, 400, "{name} {how}");
        assert!(s.raw(&full, &home, &name).is_none(), "{name}");
        assert_eq!(s.put(&ticket, &[1u8; 10], &format!("192.0.2.{}", 10 + n)).0, 401, "{name}: used up");
    }
    // Sent in chunks with the right size: fine.
    let (ticket, _) = s.ticket(&full, json!({ "path": "/Inbox/chunks.bin", "size": 5000 })).unwrap();
    tickets.push(ticket.clone());
    assert_eq!(s.put_chunked(&ticket, &binary(5000), "127.0.0.1"), 200);
    assert_eq!(s.raw(&full, &home, "/Inbox/chunks.bin").unwrap(), binary(5000));

    // ── who may ──
    let names = s.tool_names(&look);
    assert!(!names.contains(&"upload_file".to_string()) && s.tool_names(&full).contains(&"upload_file".to_string()), "{names:?}");
    assert!(s.tool(&look, "upload_file", json!({ "path": "/Inbox/r.bin", "base64": b64(b"x") })).unwrap_err().contains("only read"));
    assert!(s.tool(&look, "upload_file", json!({ "path": "/Inbox/r.bin", "size": 1 })).unwrap_err().contains("only read"));
    let (_, v) = s.limited_key(&riley, "Inbox only", true, json!({ "pads": false, "places": [{ "root": home, "path": "/Inbox" }] }));
    let inbox = v["made"].as_str().unwrap().to_string();
    s.tool(&inbox, "upload_file", json!({ "path": "/Inbox/ok.bin", "base64": b64(b"ok") })).unwrap();
    for path in ["/Private/x.bin", "/x.bin", "/Inbox/../Private/x.bin"] {
        assert_eq!(s.tool(&inbox, "upload_file", json!({ "path": path, "size": 1 })).unwrap_err(), "That isn't there, or this key may not see it.", "{path}");
    }
    let (_, v) = s.limited_key(&riley, "Each its own", true, json!({ "pads": false, "places": [{ "root": home, "path": "/", "change": true }, { "root": home, "path": "/Private", "change": false }] }));
    let each = v["made"].as_str().unwrap().to_string();
    assert!(s.tool(&each, "upload_file", json!({ "path": "/Private/x.bin", "size": 1 })).unwrap_err().contains("only read there"));
    // A ticket for a folder that may be written, and then nothing may be written around a read-only folder
    // that was renamed: refused when it is sent.
    let (ticket, _) = s.ticket(&each, json!({ "path": "/Inbox/each.bin", "size": 1 })).unwrap();
    tickets.push(ticket.clone());
    let rename = |from: &str, to: &str| assert_eq!(s.as_page(&riley, "POST", "/api/op", &json!({ "root": home, "op": { "Rename": { "path": from, "name": to } } })).0, 200);
    rename("/Private", "Secret");
    let (status, text) = s.put(&ticket, b"x", "127.0.0.1");
    assert!(status == 403 && text.contains("renamed or removed"), "{status} {text}");
    rename("/Secret", "Private");
    assert!(s.raw(&full, &home, "/Inbox/each.bin").is_none());
    // The person's upload right switched off after the ticket was made.
    let rights = |r: Value| assert_eq!(s.as_page(&admin, "POST", "/api/admin", &json!({ "SetRights": { "id": riley_id, "group": false, "rights": r } })).0, 200);
    let (ticket, _) = s.ticket(&full, json!({ "path": "/Inbox/right.bin", "size": 1 })).unwrap();
    tickets.push(ticket.clone());
    rights(json!({ "upload": false }));
    assert!(s.tool(&full, "upload_file", json!({ "path": "/Inbox/r.bin", "size": 1 })).unwrap_err().contains("may not upload"));
    assert_eq!(s.put(&ticket, b"x", "127.0.0.1").0, 403);
    rights(json!({}));
    // The key ended: its open ticket with it.
    let ending = s.make_key(&riley, "Ending", true, "");
    let (ticket, _) = s.ticket(&ending, json!({ "path": "/Inbox/ended.bin", "size": 1 })).unwrap();
    tickets.push(ticket.clone());
    let (_, mine) = s.as_page(&riley, "GET", "/api/keys", &Value::Null);
    let id = mine.as_array().unwrap().iter().find(|k| k["name"] == "Ending").unwrap()["id"].as_str().unwrap().to_string();
    assert_eq!(s.as_page(&riley, "POST", "/api/keys", &json!({ "End": { "id": id } })).0, 200);
    assert_eq!(s.put(&ticket, b"x", "192.0.2.20").0, 401);
    assert!(s.raw(&full, &home, "/Inbox/ended.bin").is_none());

    // ── room: riley's files may hold 1 MB, and hold 2 MB already ──
    rights(json!({ "space_mb": 1 }));
    for args in [json!({ "path": "/Inbox/full.bin", "size": 10 }), json!({ "path": "/Inbox/full.bin", "base64": b64(b"x") })] {
        assert!(s.tool(&full, "upload_file", args.clone()).unwrap_err().contains("doesn't fit"), "{args}");
    }
    assert!(s.raw(&full, &home, "/Inbox/full.bin").is_none());
    rights(json!({}));

    // ── wrong tickets count toward the slow-down, as wrong keys do ──
    let slow = "192.0.2.77";
    for i in 0..5 {
        assert_eq!(s.put(&format!("ffu_{i:064}"), b"x", slow).0, 401, "wrong ticket {i}");
    }
    let (ticket, _) = s.ticket(&full, json!({ "path": "/Inbox/slow.bin", "size": 1 })).unwrap();
    tickets.push(ticket.clone());
    assert_eq!(s.put(&ticket, b"x", slow).0, 429);
    assert_eq!(s.put(&ticket, b"x", "192.0.2.78").0, 200, "not used up by being kept waiting");

    // The log has the uploads with the key's name; no ticket is anywhere.
    let (_, log) = s.as_page(&admin, "GET", "/api/log", &Value::Null);
    assert!(log.to_string().contains("report.pdf") && log.to_string().contains("with the key \\\"Uploader\\\""), "{log}");
    let (data, output) = s.stop();
    let mut files = vec![(output.clone(), std::fs::read(&output).unwrap())];
    every_file(&data, &mut files);
    for t in &tickets {
        for (p, b) in &files {
            assert!(!holds(b, &t[4..]), "a ticket is in {}", p.display());
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

// ───────────────────────── agents fetch any file: download_file ─────────────────────────

impl Server {
    /// `GET /mcp/download` with a ticket, from `from`: the status, the head and the bytes.
    fn fetch(&self, ticket: &str, from: &str) -> (u16, String, Vec<u8>) {
        self.ask("GET", "/mcp/download", &[("Authorization", &format!("Bearer {ticket}")), ("X-Forwarded-For", from)], b"")
    }

    /// `download_file` without base64: the ticket, and the whole answer.
    fn fetch_ticket(&self, key: &str, args: Value) -> Result<(String, Value), String> {
        let said: Value = serde_json::from_str(&self.tool(key, "download_file", args)?[0]).unwrap();
        let header = said["header"].as_str().unwrap();
        Ok((header.strip_prefix("Authorization: Bearer ").unwrap().to_string(), said))
    }
}

#[test]
fn an_agent_fetches_any_file_its_key_may_read_by_base64_or_a_ticket() {
    use base64::Engine;
    const NOT_SEEN: &str = "That isn't there, or this key may not see it.";
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("fileflop-mcp-download-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let s = Server::start(&dir);
    let admin = s.sign_in("admin", ADMIN_PASSWORD);
    let (status, v) = s.as_page(&admin, "POST", "/api/admin", &json!({ "AddPerson": { "name": "riley", "display": "Riley", "password": RILEY_PASSWORD, "admin": false } }));
    assert_eq!(status, 200);
    let riley_id = v["users"].as_array().unwrap().iter().find(|u| u["name"] == "riley").unwrap()["id"].as_str().unwrap().to_string();
    let riley = s.sign_in("riley", RILEY_PASSWORD);
    let full = s.make_key(&riley, "Writer", true, "");
    let look = s.make_key(&riley, "Fetcher", false, "");
    let home = home_of(&s.with_key(&full, "GET", "/api/state", b"", "127.0.0.1").1);
    let op = |op: Value| assert_eq!(s.as_page(&riley, "POST", "/api/op", &json!({ "root": home, "op": op })).0, 200);
    for name in ["Inbox", "Private"] {
        op(json!({ "NewFolder": { "dir": "/", "name": name } }));
    }
    let (small, five, six) = (binary(3000), binary(5 * 1024 * 1024), binary(6 * 1024 * 1024));
    let add = |at: &str, name: &str, bytes: &[u8]| assert_eq!(s.with_key(&full, "POST", &format!("/api/upload?root={home}&dir={at}&name={name}"), bytes, "127.0.0.1").0, 200, "{name}");
    add("/Inbox", "blob.bin", &small);
    add("/Inbox", "five.bin", &five);
    add("/Inbox", "six.bin", &six);
    add("/Inbox", "empty.bin", b"");
    add("/Inbox", "r%C3%A9sum%C3%A9.pdf", b"PDF");
    add("/Private", "diary.bin", b"DIARY");
    let mut tickets: Vec<String> = Vec::new();

    // ── small: in the answer, as base64; a key that only reads may ──
    let inline = |path: &str| s.tool(&look, "download_file", json!({ "path": path, "base64": "yes" })).map(|t| serde_json::from_str::<Value>(&t[0]).unwrap());
    let decode = |v: &Value| base64::engine::general_purpose::STANDARD.decode(v["base64"].as_str().unwrap()).unwrap();
    let mut said = inline("/Inbox/blob.bin").unwrap();
    assert_eq!(decode(&said), small, "byte for byte");
    said.as_object_mut().unwrap().remove("base64");
    assert_eq!(said, json!({ "name": "blob.bin", "place": "My files", "path": "/Inbox/blob.bin", "size": 3000 }));
    assert!(decode(&inline("/Inbox/five.bin").unwrap()) == five, "5 MB still fits");
    assert_eq!(decode(&inline("/Inbox/empty.bin").unwrap()), b"");
    assert!(inline("/Inbox/six.bin").unwrap_err().contains("without base64"));
    for ask in [json!({ "path": "/Inbox" }), json!({ "path": "/Inbox", "base64": "yes" }), json!({ "path": "/" })] {
        assert!(s.tool(&look, "download_file", ask.clone()).unwrap_err().contains("is a folder. list_folder"), "{ask}");
    }
    for path in ["/Inbox/nope.bin", "/../secret", "/Inbox/../../x"] {
        assert_eq!(inline(path).unwrap_err(), NOT_SEEN, "{path}");
        assert_eq!(s.tool(&look, "download_file", json!({ "path": path })).unwrap_err(), NOT_SEEN, "{path}");
    }

    // ── bigger: a ticket, and the file fetched from the server, whole ──
    let (ticket, said) = s.fetch_ticket(&look, json!({ "path": "/Inbox/six.bin" })).unwrap();
    tickets.push(ticket.clone());
    assert!(ticket.starts_with("ffd_") && ticket.len() == 68);
    let from = said["get_from"].as_str().unwrap();
    assert_eq!(from, format!("http://127.0.0.1:{}/mcp/download", s.port));
    assert_eq!(said["command"], format!("curl -sS -f -o <FILE> -H 'Authorization: Bearer {ticket}' '{from}'"));
    assert_eq!((&said["method"], &said["name"], &said["size"]), (&json!("GET"), &json!("six.bin"), &json!(six.len())));
    assert!(said["once"] == true && said["good_for_minutes"] == 10 && said.get("base64").is_none());
    let auth = format!("Bearer {ticket}");
    for method in ["POST", "HEAD", "PUT"] {
        assert_eq!(s.ask(method, "/mcp/download", &[("Authorization", &auth)], b"").0, 405, "{method}");
    }
    assert_eq!(s.ask("GET", "/mcp/download", &[("Authorization", &auth), ("Origin", "https://evil.example.com")], b"").0, 403);
    // (None of those used it up. A part asked for: the whole file all the same.)
    let (status, head, got) = s.ask("GET", "/mcp/download", &[("Authorization", &auth), ("Range", "bytes=0-9")], b"");
    assert_eq!(status, 200, "{head}");
    assert!(got == six, "whole, byte for byte ({} bytes)", got.len());
    let head = head.to_ascii_lowercase();
    for line in ["content-length: 6291456", "content-type: application/octet-stream", "content-disposition: attachment; filename=\"six.bin\"", "cache-control: no-store", "x-content-type-options: nosniff"] {
        assert!(head.contains(line), "{line}: {head}");
    }
    let (status, _, text) = s.fetch(&ticket, "192.0.2.1");
    assert_eq!((status, String::from_utf8_lossy(&text).as_ref()), (401, "That ticket doesn't work. Ask for a new one with download_file."), "once");
    assert_eq!(s.fetch(&format!("ffd_{:064}", 0), "192.0.2.2").0, 401, "a wrong ticket");
    assert_eq!(s.fetch(&full, "192.0.2.3").0, 401, "a key is no ticket");
    assert_eq!(s.ask("GET", "/mcp/download", &[("Cookie", &riley), ("X-Forwarded-For", "192.0.2.4")], b"").0, 401, "a cookie alone");
    let (ticket, _) = s.fetch_ticket(&look, json!({ "path": "/Inbox/résumé.pdf" })).unwrap();
    tickets.push(ticket.clone());
    let (status, head, got) = s.fetch(&ticket, "127.0.0.1");
    assert_eq!((status, got.as_slice()), (200, b"PDF".as_slice()));
    assert!(head.contains("filename*=UTF-8''r%C3%A9sum%C3%A9.pdf"), "{head}");

    // ── a ticket of one kind is never taken as the other, and is then gone ──
    let (down, _) = s.fetch_ticket(&full, json!({ "path": "/Inbox/blob.bin" })).unwrap();
    let (up, _) = s.ticket(&full, json!({ "path": "/Inbox/new.bin", "size": 1 })).unwrap();
    tickets.extend([down.clone(), up.clone()]);
    assert_eq!(s.put(&down, b"x", "192.0.2.5").0, 401);
    assert_eq!(s.fetch(&down, "192.0.2.5").0, 401, "gone");
    assert_eq!(s.fetch(&up, "192.0.2.6").0, 401);
    assert_eq!(s.put(&up, b"x", "192.0.2.6").0, 401, "gone");
    assert!(s.raw(&full, &home, "/Inbox/new.bin").is_none());

    // ── who may ──
    let (_, v) = s.mcp(&look, "tools/list", json!({}));
    let tool = v["result"]["tools"].as_array().unwrap().iter().find(|t| t["name"] == "download_file").expect("a read-only key has it").clone();
    assert!(tool["annotations"]["readOnlyHint"] == true && tool["annotations"]["destructiveHint"] == false);
    let (_, v) = s.limited_key(&riley, "Inbox only", false, json!({ "pads": false, "places": [{ "root": home, "path": "/Inbox" }] }));
    let inbox = v["made"].as_str().unwrap().to_string();
    assert!(s.tool_names(&inbox).contains(&"download_file".to_string()));
    s.tool(&inbox, "download_file", json!({ "path": "/Inbox/blob.bin", "base64": "yes" })).unwrap();
    for path in ["/Private/diary.bin", "/Inbox/../Private/diary.bin", "/Private", "/"] {
        for args in [json!({ "path": path }), json!({ "path": path, "base64": "yes" })] {
            assert_eq!(s.tool(&inbox, "download_file", args).unwrap_err(), NOT_SEEN, "{path}");
        }
    }
    let (_, v) = s.limited_key(&riley, "Pads only", false, json!({ "pads": true, "places": [] }));
    let pads = v["made"].as_str().unwrap().to_string();
    assert!(!s.tool_names(&pads).contains(&"download_file".to_string()));
    assert!(s.tool(&pads, "download_file", json!({ "path": "/Inbox/blob.bin" })).is_err());

    // ── changed after the ticket was made ──
    // The person's right to download, as on the page.
    let rights = |r: Value| assert_eq!(s.as_page(&admin, "POST", "/api/admin", &json!({ "SetRights": { "id": riley_id, "group": false, "rights": r } })).0, 200);
    let (ticket, _) = s.fetch_ticket(&look, json!({ "path": "/Inbox/blob.bin" })).unwrap();
    tickets.push(ticket.clone());
    rights(json!({ "download": false }));
    assert!(inline("/Inbox/blob.bin").unwrap_err().contains("may not download"));
    assert_eq!(s.fetch(&ticket, "127.0.0.1").0, 403);
    rights(json!({}));
    assert_eq!(s.fetch(&ticket, "192.0.2.7").0, 401, "used up by the refusal");
    // The file moved out of what the key sees, and the file removed.
    add("/Inbox", "moved.bin", b"MOVED");
    add("/Inbox", "gone.bin", b"GONE");
    let (moved, _) = s.fetch_ticket(&inbox, json!({ "path": "/Inbox/moved.bin" })).unwrap();
    let (gone, _) = s.fetch_ticket(&look, json!({ "path": "/Inbox/gone.bin" })).unwrap();
    tickets.extend([moved.clone(), gone.clone()]);
    op(json!({ "Move": { "paths": ["/Inbox/moved.bin"], "target": "/Private" } }));
    op(json!({ "Trash": { "paths": ["/Inbox/gone.bin"] } }));
    for t in [&moved, &gone] {
        let (status, _, text) = s.fetch(t, "127.0.0.1");
        assert_eq!((status, String::from_utf8_lossy(&text).as_ref()), (404, NOT_SEEN));
    }
    // The key ended: its open ticket with it.
    let ending = s.make_key(&riley, "Ending", false, "");
    let (ticket, _) = s.fetch_ticket(&ending, json!({ "path": "/Inbox/blob.bin" })).unwrap();
    tickets.push(ticket.clone());
    let (_, mine) = s.as_page(&riley, "GET", "/api/keys", &Value::Null);
    let id = mine.as_array().unwrap().iter().find(|k| k["name"] == "Ending").unwrap()["id"].as_str().unwrap().to_string();
    assert_eq!(s.as_page(&riley, "POST", "/api/keys", &json!({ "End": { "id": id } })).0, 200);
    assert_eq!(s.fetch(&ticket, "192.0.2.20").0, 401);

    // ── wrong tickets count toward the slow-down, as wrong keys do ──
    let slow = "192.0.2.77";
    for i in 0..5 {
        assert_eq!(s.fetch(&format!("ffd_{i:064}"), slow).0, 401, "wrong ticket {i}");
    }
    let (ticket, _) = s.fetch_ticket(&look, json!({ "path": "/Inbox/blob.bin" })).unwrap();
    tickets.push(ticket.clone());
    assert_eq!(s.fetch(&ticket, slow).0, 429);
    let (status, _, got) = s.fetch(&ticket, "192.0.2.78");
    assert!(status == 200 && got == small, "not used up by being kept waiting");

    // Both ways are in the log as downloads, with the key's name; no ticket is anywhere.
    let (_, log) = s.as_page(&admin, "GET", "/api/log", &Value::Null);
    let fetched = |path: &str| log["events"].as_array().unwrap().iter().any(|e| e["kind"] == "Download" && e["paths"] == json!([path]) && e["detail"] == "with the key \"Fetcher\"");
    for (path, how) in [("/Inbox/five.bin", "base64"), ("/Inbox/six.bin", "a ticket")] {
        assert!(fetched(path), "{path} by {how}: {log}");
    }
    assert!(!fetched("/Inbox/gone.bin"), "what wasn't given isn't there");
    let (data, output) = s.stop();
    let mut files = vec![(output.clone(), std::fs::read(&output).unwrap())];
    every_file(&data, &mut files);
    for t in &tickets {
        for (p, b) in &files {
            assert!(!holds(b, &t[4..]), "a ticket is in {}", p.display());
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Where files are encrypted, a file an agent adds is never on the disk readable: by base64 or with a ticket.
#[test]
fn a_file_an_agent_adds_is_encrypted_where_files_are() {
    use base64::Engine;
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("fileflop-mcp-sealed-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let key = dir.join("key");
    std::fs::write(&key, "MDEyMzQ1Njc4OTAxMjM0NTY3ODkwMTIzNDU2Nzg5MDE=").unwrap();
    let s = Server::start_with(&dir, &[("FILEFLOP_ENCRYPTION_KEY_FILE", key.to_str().unwrap()), ("FILEFLOP_ENCRYPT_FILES", "1")]);
    let admin = s.sign_in("admin", ADMIN_PASSWORD);
    let agent = s.make_key(&admin, "Agent", true, "");
    let home = home_of(&s.with_key(&agent, "GET", "/api/state", b"", "127.0.0.1").1);
    let small = b"SMALLPLAINTEXT and some more".to_vec();
    let big: Vec<u8> = b"BIGPLAINTEXT ".iter().copied().cycle().take(200_000).collect();
    s.tool(&agent, "upload_file", json!({ "path": "/small.txt", "base64": base64::engine::general_purpose::STANDARD.encode(&small) })).unwrap();
    let (ticket, _) = s.ticket(&agent, json!({ "path": "/big.bin", "size": big.len() })).unwrap();
    let (status, text) = s.put(&ticket, &big, "127.0.0.1");
    assert_eq!(status, 200, "{text}");
    assert_eq!(serde_json::from_str::<Value>(&text).unwrap()["made"], "/big.bin", "named as people see it");
    assert_eq!(s.raw(&agent, &home, "/small.txt").unwrap(), small);
    assert_eq!(s.raw(&agent, &home, "/big.bin").unwrap(), big);
    // Fetched, both ways: readable, with the name and size people see.
    let said: Value = serde_json::from_str(&s.tool(&agent, "download_file", json!({ "path": "/small.txt", "base64": "yes" })).unwrap()[0]).unwrap();
    assert_eq!((&said["name"], &said["path"], &said["size"]), (&json!("small.txt"), &json!("/small.txt"), &json!(small.len())));
    assert_eq!(base64::engine::general_purpose::STANDARD.decode(said["base64"].as_str().unwrap()).unwrap(), small);
    let (ticket, said) = s.fetch_ticket(&agent, json!({ "path": "/big.bin" })).unwrap();
    assert_eq!((&said["name"], &said["size"]), (&json!("big.bin"), &json!(big.len())));
    let (status, head, got) = s.fetch(&ticket, "127.0.0.1");
    assert_eq!(status, 200);
    assert!(got == big, "readable, byte for byte");
    let head = head.to_ascii_lowercase();
    assert!(head.contains(&format!("content-length: {}", big.len())) && head.contains("filename=\"big.bin\"") && !head.contains("ffenc"), "{head}");
    let (data, _) = s.stop();
    let mut files = Vec::new();
    every_file(&data, &mut files);
    assert!(files.iter().any(|(p, _)| p.to_string_lossy().ends_with("big.bin.ffenc")), "kept encrypted");
    for (p, b) in &files {
        assert!(!holds(b, "SMALLPLAINTEXT") && !holds(b, "BIGPLAINTEXT"), "readable in {}", p.display());
    }
    let _ = std::fs::remove_dir_all(&dir);
}

impl Server {
    /// A tool used that must go well: its (first) answer.
    fn said(&self, key: &str, name: &str, args: Value) -> Value {
        let texts = self.tool(key, name, args.clone()).unwrap_or_else(|e| panic!("{name} {args}: {e}"));
        serde_json::from_str(&texts[0]).unwrap()
    }

    fn page_op(&self, cookie: &str, home: &str, op: Value) -> Value {
        let (status, v) = self.as_page(cookie, "POST", "/api/op", &json!({ "root": home, "op": op }));
        assert_eq!(status, 200, "{v}");
        v
    }

    /// The names in a folder, as the page lists them.
    fn listed(&self, cookie: &str, home: &str, path: &str) -> Vec<String> {
        let (_, v) = self.as_page(cookie, "GET", &format!("/api/list?root={home}&path={path}"), &Value::Null);
        let mut names: Vec<String> = v.as_array().unwrap_or_else(|| panic!("{path}: {v}")).iter().map(|e| e["name"].as_str().unwrap().to_string()).collect();
        names.sort();
        names
    }
}

/// A server with the admin and riley, riley's home with these folders and files: (scratch folder, server, the
/// admin's cookie, riley's cookie, riley's home).
fn with_files(tag: &str, folders: &[(&str, &str)], files: &[(&str, &str, &str)]) -> (PathBuf, Server, String, String, String) {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("fileflop-mcp-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let s = Server::start(&dir);
    let admin = s.sign_in("admin", ADMIN_PASSWORD);
    assert_eq!(s.as_page(&admin, "POST", "/api/admin", &json!({ "AddPerson": { "name": "riley", "display": "Riley", "password": RILEY_PASSWORD, "admin": false } })).0, 200);
    let riley = s.sign_in("riley", RILEY_PASSWORD);
    let home = home_of(&s.as_page(&riley, "GET", "/api/state", &Value::Null).1.to_string());
    for (at, name) in folders {
        s.page_op(&riley, &home, json!({ "NewFolder": { "dir": at, "name": name } }));
    }
    for (at, name, text) in files {
        assert_eq!(s.ask("POST", &format!("/api/upload?root={home}&dir={at}&name={name}"), &[("Cookie", &riley), ("X-Fileflop", "1")], text.as_bytes()).0, 200);
    }
    (dir, s, admin, riley, home)
}

const NOT_SEEN: &str = "That isn't there, or this key may not see it.";

#[test]
fn an_agent_organises_files_only_where_its_key_may_write() {
    let (dir, s, admin, riley, home) = with_files(
        "organise",
        &[("/", "Work"), ("/Work", "Deep"), ("/Work", "Done"), ("/", "Read"), ("/", "Private"), ("/", "Mixed"), ("/Mixed", "Fixed"), ("/Mixed", "Free")],
        &[("/Work", "a.txt", "A"), ("/Work", "b.txt", "B"), ("/Work/Deep", "c.txt", "C"), ("/Read", "r.txt", "R"), ("/Private", "p.txt", "SECRET"), ("/Mixed/Fixed", "f.txt", "F"), ("/Mixed/Free", "g.txt", "G")],
    );
    let full = s.make_key(&riley, "Organiser", true, "");
    let look = s.make_key(&riley, "Reader", false, "");
    let organise = ["create_folder", "rename_file", "move_file", "copy_file"];

    // ── a key that may write everything ──
    assert_eq!(s.said(&full, "create_folder", json!({ "path": "/Work/New" })), json!({ "made": "/Work/New", "place": "My files" }));
    assert_eq!(s.said(&full, "rename_file", json!({ "path": "/Work/New", "name": "Newer" }))["now"], "/Work/Newer");
    s.page_op(&riley, &home, json!({ "Notes": { "meta": { "tags": { "Work/a.txt": ["mine"] } } } }));
    assert_eq!(s.said(&full, "move_file", json!({ "path": "/Work/a.txt", "to_folder": "/Work/Newer" }))["now"], "/Work/Newer/a.txt");
    assert_eq!(s.said(&full, "file_details", json!({ "path": "/Work/Newer/a.txt" }))["tags"], json!(["mine"]), "its tags go with it");
    assert_eq!(s.said(&full, "copy_file", json!({ "path": "/Work/Deep", "to_folder": "/Read" }))["made"], "/Read/Deep");
    assert_eq!(s.listed(&riley, &home, "/Work"), ["Deep", "Done", "Newer", "b.txt"]);
    assert_eq!(s.listed(&riley, &home, "/Read/Deep"), ["c.txt"]);
    // A taken name is refused: nothing replaced, and nothing numbered either.
    s.tool(&full, "create_file", json!({ "path": "/Work/Done/b.txt", "text": "DONE" })).unwrap();
    for (tool, args) in [
        ("create_folder", json!({ "path": "/Work/Done" })),
        ("rename_file", json!({ "path": "/Work/Deep", "name": "Done" })),
        ("move_file", json!({ "path": "/Work/b.txt", "to_folder": "/Work/Done" })),
        ("copy_file", json!({ "path": "/Work/b.txt", "to_folder": "/Work/Done" })),
        ("copy_file", json!({ "path": "/Work/b.txt", "to_folder": "/Work" })),
    ] {
        let e = s.tool(&full, tool, args.clone()).unwrap_err();
        assert!(e.contains("already"), "{tool} {args}: {e}");
    }
    assert_eq!(s.raw(&full, &home, "/Work/Done/b.txt").unwrap(), b"DONE");
    assert_eq!((s.listed(&riley, &home, "/Work/Done"), s.listed(&riley, &home, "/Work")), (vec!["b.txt".to_string()], ["Deep", "Done", "Newer", "b.txt"].map(String::from).to_vec()));
    for (tool, args, words) in [
        ("move_file", json!({ "path": "/Work", "to_folder": "/Work/Deep" }), "into itself"),
        ("copy_file", json!({ "path": "/Work", "to_folder": "/Work/Deep" }), "into itself"),
        ("move_file", json!({ "path": "/", "to_folder": "/Work" }), "top of a place"),
        ("rename_file", json!({ "path": "/", "name": "x" }), "top of a place"),
        ("move_file", json!({ "path": "/Work/b.txt", "to_folder": "/Work/Done/b.txt" }), "not a folder"),
        ("rename_file", json!({ "path": "/Work/b.txt", "name": "../b.txt" }), "can't contain"),
        ("create_folder", json!({ "path": "/Nope/x" }), NOT_SEEN),
        ("create_folder", json!({ "path": "/Work/.fileflop" }), "reserved"),
        ("move_file", json!({ "path": "/.fileflop", "to_folder": "/Work" }), NOT_SEEN),
        ("copy_file", json!({ "path": "/Work/b.txt", "to_folder": "/.fileflop" }), NOT_SEEN),
    ] {
        let e = s.tool(&full, tool, args.clone()).unwrap_err();
        assert!(e.contains(words), "{tool} {args}: {e}");
    }

    // ── a key that may only read ──
    let (names, all) = (s.tool_names(&look), s.tool_names(&full));
    assert!(organise.iter().all(|t| !names.contains(&t.to_string()) && all.contains(&t.to_string())), "{names:?}");
    for (tool, args) in [("create_folder", json!({ "path": "/x" })), ("rename_file", json!({ "path": "/Work", "name": "x" })), ("move_file", json!({ "path": "/Work", "to_folder": "/Read" })), ("copy_file", json!({ "path": "/Work", "to_folder": "/Read" }))] {
        assert!(s.tool(&look, tool, args).unwrap_err().contains("may only read"), "{tool}");
    }
    // No tool says it replaces or removes, and none deletes or shares.
    let (_, v) = s.mcp(&full, "tools/list", json!({}));
    let tools = v["result"]["tools"].as_array().unwrap();
    for t in tools.iter().filter(|t| organise.contains(&t["name"].as_str().unwrap())) {
        assert_eq!((&t["annotations"]["destructiveHint"], &t["annotations"]["idempotentHint"], &t["annotations"]["readOnlyHint"]), (&json!(false), &json!(false), &json!(false)), "{t}");
    }
    assert!(all.iter().all(|n| !["delete", "trash", "remove", "share", "link"].iter().any(|w| n.contains(w))), "{all:?}");

    // ── a limited key: /Work it may write, /Read it may only read, the rest it doesn't see ──
    let (_, v) = s.limited_key(&riley, "Work only", true, json!({ "pads": false, "places": [{ "root": home, "path": "/Work", "change": true }, { "root": home, "path": "/Read", "change": false }] }));
    let work = v["made"].as_str().unwrap().to_string();
    s.said(&work, "create_folder", json!({ "path": "/Work/Inner" }));
    s.said(&work, "copy_file", json!({ "path": "/Work/b.txt", "to_folder": "/Work/Inner" }));
    s.said(&work, "move_file", json!({ "path": "/Work/Inner", "to_folder": "/Work/Deep" }));
    s.said(&work, "rename_file", json!({ "path": "/Work/Deep/Inner", "name": "Inside" }));
    assert_eq!(s.listed(&riley, &home, "/Work/Deep/Inside"), ["b.txt"]);
    let only_read = "may only read there";
    for (tool, args, words) in [
        ("move_file", json!({ "path": "/Read/r.txt", "to_folder": "/Work" }), only_read),
        ("copy_file", json!({ "path": "/Read/r.txt", "to_folder": "/Work" }), only_read),
        ("move_file", json!({ "path": "/Work/b.txt", "to_folder": "/Read" }), only_read),
        ("copy_file", json!({ "path": "/Work/b.txt", "to_folder": "/Read" }), only_read),
        ("rename_file", json!({ "path": "/Read/r.txt", "name": "x.txt" }), only_read),
        ("create_folder", json!({ "path": "/Read/x" }), only_read),
        ("move_file", json!({ "path": "/Private/p.txt", "to_folder": "/Work" }), NOT_SEEN),
        ("copy_file", json!({ "path": "/Work/../Private/p.txt", "to_folder": "/Work" }), NOT_SEEN),
        ("move_file", json!({ "path": "/Work/b.txt", "to_folder": "/Private" }), NOT_SEEN),
        ("copy_file", json!({ "path": "/Work/b.txt", "to_folder": "/" }), NOT_SEEN),
        ("create_folder", json!({ "path": "/x" }), NOT_SEEN),
        // Its own folder is in one it may not write: neither renamed nor moved.
        ("rename_file", json!({ "path": "/Work", "name": "x" }), only_read),
        ("move_file", json!({ "path": "/Work", "to_folder": "/Work/Done" }), only_read),
    ] {
        let e = s.tool(&work, tool, args.clone()).unwrap_err();
        assert!(e.contains(words), "{tool} {args}: {e}");
    }
    assert_eq!((s.listed(&riley, &home, "/Read"), s.listed(&riley, &home, "/Private")), (vec!["Deep".to_string(), "r.txt".to_string()], vec!["p.txt".to_string()]));

    // A copy of a folder brings in what links in it lead to: refused when the key doesn't see that.
    #[cfg(unix)]
    {
        let on_disk = {
            let mut files = Vec::new();
            every_file(&s.data, &mut files);
            files.into_iter().find(|(p, _)| p.ends_with("Private/p.txt")).unwrap().0
        };
        let top = on_disk.parent().unwrap().parent().unwrap();
        std::os::unix::fs::symlink(&on_disk, top.join("Work/Done/sneaky.txt")).unwrap();
        assert!(s.tool(&work, "copy_file", json!({ "path": "/Work/Done", "to_folder": "/Work/Deep" })).unwrap_err().contains("holds a link"));
        assert_eq!(s.tool(&work, "copy_file", json!({ "path": "/Work/Done/sneaky.txt", "to_folder": "/Work/Deep" })).unwrap_err(), NOT_SEEN);
        assert_eq!(s.listed(&riley, &home, "/Work/Deep"), ["Inside", "c.txt"]);
        s.said(&full, "copy_file", json!({ "path": "/Work/Done", "to_folder": "/Work/Deep" }));
    }

    // A folder with a part the key may only read stays where it is; the rest of it may be moved.
    let (_, v) = s.limited_key(&riley, "Mixed", true, json!({ "pads": false, "places": [{ "root": home, "path": "/", "change": true }, { "root": home, "path": "/Mixed/Fixed", "change": false }] }));
    let mixed = v["made"].as_str().unwrap().to_string();
    for (tool, args) in [("move_file", json!({ "path": "/Mixed", "to_folder": "/Work" })), ("copy_file", json!({ "path": "/Mixed", "to_folder": "/Work" })), ("rename_file", json!({ "path": "/Mixed", "name": "x" }))] {
        assert!(s.tool(&mixed, tool, args).unwrap_err().contains("holds a part this key may only read"), "{tool}");
    }
    s.said(&mixed, "move_file", json!({ "path": "/Mixed/Free", "to_folder": "/Work" }));
    s.page_op(&riley, &home, json!({ "Rename": { "path": "/Mixed/Fixed", "name": "Hidden" } }));
    assert!(s.tool(&mixed, "move_file", json!({ "path": "/Mixed", "to_folder": "/Work" })).unwrap_err().contains("renamed or removed"));
    assert_eq!(s.listed(&riley, &home, "/Mixed"), ["Hidden"]);

    // ── to another place: a copy to its top, never a move ──
    let (status, v) = s.as_page(&admin, "POST", "/api/admin", &json!({ "AddSection": { "name": "Team", "folder": "", "writable": true } }));
    assert_eq!(status, 200, "{v}");
    let to = |folder: &str| json!({ "place": home, "path": "/Work/b.txt", "to_place": "Team", "to_folder": folder });
    assert_eq!(s.said(&full, "copy_file", to("/")), json!({ "copied": "/Work/b.txt", "made": "/b.txt", "place": "Team" }));
    assert!(s.tool(&full, "copy_file", to("/")).unwrap_err().contains("already there"));
    assert!(s.tool(&full, "move_file", to("/")).unwrap_err().contains("inside one place only"));
    s.said(&full, "create_folder", json!({ "place": "Team", "path": "/Sub" }));
    assert!(s.tool(&full, "copy_file", to("/Sub")).unwrap_err().contains("top folder only"));
    assert!(s.tool(&work, "copy_file", to("/")).unwrap_err().contains("no place \"Team\""));

    // The room a person has counts for copies, as on the page.
    let (_, v) = s.as_page(&admin, "GET", "/api/admin", &Value::Null);
    let id = v["users"].as_array().unwrap().iter().find(|u| u["name"] == "riley").unwrap()["id"].clone();
    s.page_op(&riley, &home, json!({ "NewFolder": { "dir": "/", "name": "Big" } }));
    assert_eq!(s.ask("POST", &format!("/api/upload?root={home}&dir=/Big&name=big.bin"), &[("Cookie", &riley), ("X-Fileflop", "1")], &binary(700_000)).0, 200);
    assert_eq!(s.as_page(&admin, "POST", "/api/admin", &json!({ "SetRights": { "id": id, "group": false, "rights": { "space_mb": 1 } } })).0, 200);
    assert!(s.tool(&full, "copy_file", json!({ "place": home, "path": "/Big/big.bin", "to_folder": "/" })).unwrap_err().contains("doesn't fit"));

    // The log has each, as riley's, with the key's name.
    let (_, log) = s.as_page(&admin, "GET", "/api/log?n=200", &Value::Null);
    let events = log["events"].as_array().unwrap();
    for kind in ["Made", "Rename", "Move", "Copy"] {
        assert!(events.iter().any(|e| e["kind"] == kind && e["who"] == "riley" && e["detail"].as_str().unwrap().contains("with the key \"Organiser\"")), "{kind}: {log}");
    }
    drop(s);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A small Word file with these paragraphs: a zip with its document part.
fn word_file(at: &Path, paragraphs: &[&str]) -> Vec<u8> {
    let mut z = zip::ZipWriter::new(std::fs::File::create(at).unwrap());
    z.start_file("word/document.xml", zip::write::SimpleFileOptions::default()).unwrap();
    let text: String = paragraphs.iter().map(|p| format!("<w:p><w:r><w:t>{p}</w:t></w:r></w:p>")).collect();
    z.write_all(format!("<?xml version=\"1.0\"?><w:document><w:body>{text}</w:body></w:document>").as_bytes()).unwrap();
    z.finish().unwrap();
    std::fs::read(at).unwrap()
}

#[test]
fn an_agent_describes_files_and_reads_what_is_known_of_them() {
    let (dir, s, admin, riley, home) = with_files("describe", &[("/", "Bills"), ("/", "Read"), ("/", "Private")], &[("/Bills", "a.pdf", "not really a pdf"), ("/Bills", "note.md", "# Note"), ("/Read", "r.txt", "R"), ("/Private", "p.txt", "P")]);
    let full = s.make_key(&riley, "Describer", true, "");
    let look = s.make_key(&riley, "Reader", false, "");
    let boss = s.make_key(&admin, "Boss", true, "");
    let boss_look = s.make_key(&admin, "Boss reads", false, "");
    let admin_home = home_of(&s.as_page(&admin, "GET", "/api/state", &Value::Null).1.to_string());
    let (_, v) = s.limited_key(&admin, "Boss, home only", true, json!({ "pads": false, "places": [{ "root": admin_home, "path": "/", "change": true }] }));
    let boss_limited = v["made"].as_str().unwrap().to_string();
    let (_, v) = s.limited_key(&riley, "Bills only", true, json!({ "pads": false, "places": [{ "root": home, "path": "/Bills", "change": true }, { "root": home, "path": "/Read", "change": false }] }));
    let bills = v["made"].as_str().unwrap().to_string();
    let meta = || s.as_page(&riley, "GET", &format!("/api/meta?root={home}"), &Value::Null).1;

    // ── sets of fields: only an admin's key without limits that may write ──
    let invoice = json!({ "name": "Invoice", "fields": "Number\nDue on | date\nAmount | number\nPaid | yes/no\nState | choice | Open, Done" });
    for key in [&full, &look, &bills, &boss_look, &boss_limited] {
        assert!(!s.tool_names(key).contains(&"create_field_set".to_string()));
        assert!(s.tool(key, "create_field_set", invoice.clone()).unwrap_err().starts_with("Only an admin's key can make fields"));
    }
    assert!(s.tool_names(&boss).contains(&"create_field_set".to_string()));
    let made = s.said(&boss, "create_field_set", invoice.clone());
    assert!(made["new_set"] == true && made["added"].as_array().unwrap().len() == 5, "{made}");
    let kept = || s.as_page(&admin, "GET", "/api/state", &Value::Null).1["server"]["field_sets"].clone();
    let before = kept();
    assert_eq!(before[0]["fields"][4], json!({ "id": before[0]["fields"][4]["id"], "name": "State", "kind": "Choice", "choices": ["Open", "Done"], "removed": false }));
    // Another kind for a field that is there: refused, and nothing of the call is done.
    assert!(s.tool(&boss, "create_field_set", json!({ "name": "invoice", "fields": "Extra\nAmount | text" })).unwrap_err().contains("kind can't be changed"));
    assert_eq!(kept(), before);
    let more = s.said(&boss, "create_field_set", json!({ "name": " invoice ", "fields": "amount | number\nCustomer | text" }));
    assert_eq!((&more["new_set"], &more["added"], &more["already_there"]), (&json!(false), &json!(["Customer"]), &json!(["Amount"])));
    let after = kept();
    assert_eq!((after.as_array().unwrap().len(), &after[0]["name"], after[0]["fields"].as_array().unwrap().len()), (1, &json!("Invoice"), 6));
    assert_eq!(after[0]["fields"].as_array().unwrap()[..5], before[0]["fields"].as_array().unwrap()[..], "the fields that were there are as they were");
    // A field an admin took out isn't made again beside the old one.
    let mut less = after[0].clone();
    less["fields"].as_array_mut().unwrap().retain(|f| f["name"] != "Customer");
    assert_eq!(s.as_page(&admin, "POST", "/api/admin", &json!({ "SaveFieldSet": less })).0, 200);
    assert!(s.tool(&boss, "create_field_set", json!({ "name": "Invoice", "fields": "Customer" })).unwrap_err().contains("taken out"));
    let sets = s.said(&look, "list_field_sets", json!({}));
    assert_eq!(sets["sets"][0]["fields"].as_array().unwrap().len(), 5, "{sets}");
    assert_eq!((&sets["sets"][0]["fields"][4], &sets["may_make_fields"]), (&json!({ "name": "State", "kind": "choice", "choices": ["Open", "Done"] }), &json!(false)));

    // ── filling fields ──
    let fill = |key: &str, path: &str, values: &str| s.tool(key, "set_fields", json!({ "path": path, "set": "invoice", "values": values }));
    fill(&full, "/Bills/a.pdf", "Number = 2026=014\nDue on = 2026-03-31\nstate = open").unwrap();
    fill(&bills, "/Bills/a.pdf", "Amount = 12.50\nPaid = Yes").unwrap();
    let id = |name: &str| before[0]["fields"].as_array().unwrap().iter().find(|f| f["name"] == name).unwrap()["id"].as_str().unwrap().to_string();
    let values = || meta()["fields"]["Bills/a.pdf"][before[0]["id"].as_str().unwrap()].clone();
    let all = values();
    assert_eq!((&all[id("Number")], &all[id("Due on")], &all[id("State")], &all[id("Amount")], &all[id("Paid")]), (&json!("2026=014"), &json!("2026-03-31"), &json!("Open"), &json!("12.50"), &json!("yes")));
    for (values, words) in [("Due on = 31.03.2026", "takes a date"), ("Amount = twelve", "takes a number"), ("State = Lost", "one of its list"), ("Paid = maybe", "yes or no"), ("Colour = red", "Its fields: Number"), ("Amount =", "has no value"), ("Number = 9\nAmount = x", "takes a number")] {
        let e = fill(&full, "/Bills/a.pdf", values).unwrap_err();
        assert!(e.contains(words), "{values}: {e}");
    }
    assert_eq!(values(), all, "a refused change changes nothing");
    assert!(s.tool(&full, "set_fields", json!({ "path": "/Bills/a.pdf", "set": "Invoice", "values": { "Amount": "3" } })).unwrap_err().contains("is a text"));
    assert!(s.tool(&full, "set_fields", json!({ "path": "/Bills/a.pdf", "set": "Nothing" })).unwrap_err().contains("no set of fields"));
    assert!(fill(&full, "/Bills", "Amount = 1").unwrap_err().contains("for files"));

    // ── tags: beside what the page has, many at once ──
    let mut theirs = meta();
    theirs["stars"] = json!(["Bills/a.pdf", "Private/p.txt"]);
    theirs["tags"] = json!({ "Bills/a.pdf": ["old", "keep"], "Private/p.txt": ["quiet"] });
    theirs["notes"] = json!({ "Bills/a.pdf": "ask Alice" });
    theirs["ratings"] = json!({ "Bills/a.pdf": 4 });
    s.page_op(&riley, &home, json!({ "Notes": { "meta": theirs } }));
    assert_eq!(s.said(&bills, "set_tags", json!({ "path": "/Bills/a.pdf", "add": "Paid, two  words,keep", "remove": "old, never there" }))["tags"], json!(["keep", "paid", "two words"]));
    std::thread::scope(|t| {
        for n in 0..8 {
            let (s, full) = (&s, &full);
            t.spawn(move || s.said(full, "set_tags", json!({ "path": if n % 2 == 0 { "/Bills/a.pdf" } else { "/Bills/note.md" }, "add": format!("t{n}") })));
        }
    });
    let now = meta();
    assert_eq!(now["tags"]["Bills/a.pdf"].as_array().unwrap().len(), 7, "none of the calls undid another: {now}");
    assert_eq!(now["tags"]["Bills/note.md"].as_array().unwrap().len(), 4);
    assert_eq!((&now["tags"]["Private/p.txt"], &now["stars"], &now["notes"], &now["ratings"]), (&json!(["quiet"]), &json!(["Bills/a.pdf", "Private/p.txt"]), &json!({ "Bills/a.pdf": "ask Alice" }), &json!({ "Bills/a.pdf": 4 })), "the rest stays");
    assert_eq!(values(), all);
    assert!(s.tool(&full, "set_tags", json!({ "path": "/Bills/a.pdf" })).unwrap_err().contains("which tags"));
    assert!(s.tool(&full, "set_tags", json!({ "path": "/Bills/a.pdf", "add": ["x"] })).unwrap_err().contains("is a text"));

    // ── comments, both ways ──
    let on = |path: &str| s.as_page(&riley, "GET", &format!("/api/comments?root={home}&path={path}"), &Value::Null).1;
    assert_eq!(s.as_page(&riley, "POST", "/api/comment", &json!({ "root": home, "path": "/Bills/a.pdf", "op": { "Add": { "text": "from the page" } } })).0, 200);
    assert_eq!(s.said(&bills, "add_comment", json!({ "path": "/Bills/a.pdf", "text": " from the agent " }))["count"], 2);
    assert_eq!((&on("/Bills/a.pdf")[1]["text"], &on("/Bills/a.pdf")[1]["name"]), (&json!("from the agent"), &json!("Riley")));
    let read = s.said(&look, "list_comments", json!({ "path": "/Bills/a.pdf" }));
    assert_eq!((&read["count"], &read["comments"][0]["text"], &read["comments"][0]["by"]), (&json!(2), &json!("from the page"), &json!("Riley")));
    assert_eq!(s.said(&look, "list_comments", json!({ "path": "/Bills/a.pdf", "from": 2 }))["comments"].as_array().unwrap().len(), 1);
    assert!(s.tool(&full, "add_comment", json!({ "path": "/Bills/a.pdf", "text": "  " })).unwrap_err().contains("Write something"));

    // ── details: what was set through the page and by agents; a link is said, never given ──
    let link = s.page_op(&riley, &home, json!({ "Link": { "path": "/Bills/a.pdf", "days": null } }));
    let token = link["meta"]["links"][0]["token"].as_str().unwrap().to_string();
    let texts = s.tool(&look, "file_details", json!({ "path": "/Bills/a.pdf" })).unwrap();
    assert!(!texts.concat().contains(&token), "the link itself isn't said");
    let d: Value = serde_json::from_str(&texts[0]).unwrap();
    assert_eq!((&d["path"], &d["kind"], &d["bytes"], &d["made_by"], &d["may_write"]), (&json!("/Bills/a.pdf"), &json!("PDF document"), &json!(16), &json!("Riley"), &json!(false)), "{d}");
    assert_eq!((&d["starred"], &d["rating"], &d["note"], &d["comments"], &d["sharing_link"]), (&json!(true), &json!(4), &json!("ask Alice"), &json!(2), &json!(true)));
    assert_eq!(d["fields"], json!([{ "set": "Invoice", "values": { "Number": "2026=014", "Due on": "2026-03-31", "Amount": "12.50", "Paid": "yes", "State": "Open" } }]));
    let folder = s.said(&bills, "file_details", json!({ "path": "/Bills" }));
    assert_eq!((&folder["folder"], &folder["kind"], &folder["shared_with_people"], &folder["may_write"]), (&json!(true), &json!("Folder"), &json!(false), &json!(true)));

    // ── the text of a document ──
    let letter = word_file(&dir.join("letter.docx"), &["Dear Alice,", "the narwhal &amp; the heron"]);
    let blank = word_file(&dir.join("blank.docx"), &[""]);
    for (name, bytes) in [("letter.docx", &letter), ("blank.docx", &blank), ("broken.docx", &b"no zip".to_vec()), ("blob.bin", &binary(50))] {
        assert_eq!(s.ask("POST", &format!("/api/upload?root={home}&dir=/Bills&name={name}"), &[("Cookie", &riley), ("X-Fileflop", "1")], bytes).0, 200);
    }
    let texts = s.tool(&look, "read_document_text", json!({ "path": "/Bills/letter.docx" })).unwrap();
    assert!(texts[0].contains("/Bills/letter.docx") && texts[1].starts_with("Dear Alice,\nthe narwhal & the heron\n"), "{texts:?}");
    let texts = s.tool(&look, "read_document_text", json!({ "path": "/Bills/letter.docx", "from_line": 2 })).unwrap();
    assert!(texts[1].starts_with("the narwhal"), "{texts:?}");
    for (path, words) in [("/Bills/blank.docx", "no text in that file"), ("/Bills/broken.docx", "couldn't be read"), ("/Bills/blob.bin", "another kind"), ("/Bills/note.md", "read_file"), ("/Bills", "is a folder")] {
        let e = s.tool(&look, "read_document_text", json!({ "path": path })).unwrap_err();
        assert!(e.contains(words), "{path}: {e}");
    }
    // PDFs: a text and an empty page, through Ghostscript where it is installed (it is in the image).
    let pdf = |words: &str| format!("%PDF-1.4\n1 0 obj<</Type/Catalog/Pages 2 0 R>>endobj\n2 0 obj<</Type/Pages/Kids[3 0 R]/Count 1>>endobj\n3 0 obj<</Type/Page/Parent 2 0 R/MediaBox[0 0 300 200]/Contents 4 0 R/Resources<</Font<</F1 5 0 R>>>>>>endobj\n4 0 obj<</Length 60>>stream\nBT /F1 18 Tf 20 100 Td ({words}) Tj ET\nendstream endobj\n5 0 obj<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>endobj\ntrailer<</Root 1 0 R>>\n%%EOF\n");
    for (name, words) in [("text.pdf", "The aardvark sleeps"), ("scan.pdf", "")] {
        assert_eq!(s.ask("POST", &format!("/api/upload?root={home}&dir=/Bills&name={name}"), &[("Cookie", &riley), ("X-Fileflop", "1")], pdf(words).as_bytes()).0, 200);
    }
    match s.tool(&look, "read_document_text", json!({ "path": "/Bills/text.pdf" })) {
        Ok(texts) => {
            assert!(texts[1].contains("The aardvark sleeps"), "{texts:?}");
            assert!(s.tool(&look, "read_document_text", json!({ "path": "/Bills/scan.pdf" })).unwrap_err().contains("no text in that file"));
        }
        Err(e) => {
            assert!(e.contains("isn't here"), "{e}");
            eprintln!("Ghostscript isn't here: PDFs not tried");
        }
    }
    // The same once the index has looked at them: the text it keeps, and of what it couldn't read no bytes.
    let indexed = (0..200).any(|_| {
        std::thread::sleep(std::time::Duration::from_millis(100));
        !s.said(&look, "search_files", json!({ "query": "narwhal heron" }))["found"].as_array().unwrap().is_empty()
    });
    assert!(indexed, "the index found the letter");
    let texts = s.tool(&look, "read_document_text", json!({ "path": "/Bills/letter.docx" })).unwrap();
    assert!(texts[1].starts_with("Dear Alice,\nthe narwhal & the heron\n"), "{texts:?}");
    for (path, words) in [("/Bills/broken.docx", "couldn't be read"), ("/Bills/blank.docx", "no text in that file")] {
        let e = s.tool(&look, "read_document_text", json!({ "path": path })).unwrap_err();
        assert!(e.contains(words), "{path}, indexed: {e}");
    }
    let (_, v) = s.limited_key(&riley, "Pads only", true, json!({ "pads": true, "places": [] }));
    assert!(s.tool(v["made"].as_str().unwrap(), "list_field_sets", json!({})).unwrap_err().contains("sees no files"));

    // ── what a key doesn't see isn't there; where it may only read it describes nothing ──
    let describe = |path: &str| [("set_tags", json!({ "path": path, "add": "x" })), ("add_comment", json!({ "path": path, "text": "x" })), ("set_fields", json!({ "path": path, "set": "Invoice", "values": "Number = 1" }))];
    for tool in ["file_details", "list_comments", "read_document_text"] {
        for path in ["/Private/p.txt", "/Bills/../Private/p.txt", "/Private", "/"] {
            assert_eq!(s.tool(&bills, tool, json!({ "path": path })).unwrap_err(), NOT_SEEN, "{tool} {path}");
        }
    }
    for (tool, args) in describe("/Private/p.txt") {
        assert_eq!(s.tool(&bills, tool, args).unwrap_err(), NOT_SEEN, "{tool}");
    }
    for (tool, args) in describe("/Read/r.txt") {
        assert!(s.tool(&bills, tool, args).unwrap_err().contains("may only read there"), "{tool}");
    }
    for (tool, args) in describe("/Bills/a.pdf") {
        assert!(!s.tool_names(&look).contains(&tool.to_string()));
        assert!(s.tool(&look, tool, args).unwrap_err().contains("may only read"), "{tool}");
    }
    assert!(on("/Read/r.txt").as_array().unwrap().is_empty() && meta()["tags"].get("Read/r.txt").is_none() && meta()["fields"].get("Read/r.txt").is_none());

    // ── comments switched off for everyone ──
    let features = |comments: bool| json!({ "SetFeatures": { "sharing": true, "pads": true, "comments": comments, "folder_uploads": true } });
    assert_eq!(s.as_page(&admin, "POST", "/api/admin", &features(false)).0, 200);
    for (tool, args) in [("list_comments", json!({ "path": "/Bills/a.pdf" })), ("add_comment", json!({ "path": "/Bills/a.pdf", "text": "x" }))] {
        assert_eq!(s.tool(&full, tool, args).unwrap_err(), "Comments are switched off here.", "{tool}");
    }
    assert!(s.said(&full, "file_details", json!({ "path": "/Bills/a.pdf" })).get("comments").is_none());
    assert_eq!(s.as_page(&admin, "POST", "/api/admin", &features(true)).0, 200);

    // ── the log: who, with which key, what kind of thing; never the words ──
    let (_, log) = s.as_page(&admin, "GET", "/api/log?n=200", &Value::Null);
    let events = log["events"].as_array().unwrap();
    for what in ["tags", "a comment", "fields"] {
        assert!(events.iter().any(|e| e["kind"] == "Described" && e["who"] == "riley" && e["paths"] == json!(["/Bills/a.pdf"]) && e["detail"] == format!("{what}, with the key \"Bills only\"")), "{what}: {log}");
    }
    assert!(events.iter().any(|e| e["kind"] == "Settings" && e["to"] == "Invoice" && e["detail"] == "Added a field set, with the key \"Boss\""), "{log}");
    assert!(!log.to_string().contains("from the agent") && !log.to_string().contains("two words") && !log.to_string().contains("12.50"));
    drop(s);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Where files are encrypted the tools name them as people see them, and what they make stays encrypted.
#[test]
fn an_agent_organises_encrypted_files_too() {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("fileflop-mcp-more-sealed-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let key = dir.join("key");
    std::fs::write(&key, "MDEyMzQ1Njc4OTAxMjM0NTY3ODkwMTIzNDU2Nzg5MDE=").unwrap();
    let s = Server::start_with(&dir, &[("FILEFLOP_ENCRYPTION_KEY_FILE", key.to_str().unwrap()), ("FILEFLOP_ENCRYPT_FILES", "1")]);
    let admin = s.sign_in("admin", ADMIN_PASSWORD);
    let agent = s.make_key(&admin, "Agent", true, "");
    let home = home_of(&s.with_key(&agent, "GET", "/api/state", b"", "127.0.0.1").1);
    s.said(&agent, "create_file", json!({ "path": "/plan.txt", "text": "PLAINTEXTPLAN" }));
    s.said(&agent, "create_folder", json!({ "path": "/Done" }));
    s.said(&agent, "set_tags", json!({ "path": "/plan.txt", "add": "Plan" }));
    s.said(&agent, "add_comment", json!({ "path": "/plan.txt", "text": "good" }));
    assert_eq!(s.said(&agent, "copy_file", json!({ "path": "/plan.txt", "to_folder": "/Done" }))["made"], "/Done/plan.txt");
    assert!(s.tool(&agent, "move_file", json!({ "path": "/plan.txt", "to_folder": "/Done" })).unwrap_err().contains("already there"));
    assert_eq!(s.said(&agent, "rename_file", json!({ "path": "/plan.txt", "name": "plan-2.txt" }))["now"], "/plan-2.txt");
    assert_eq!(s.said(&agent, "move_file", json!({ "path": "/plan-2.txt", "to_folder": "/Done" }))["now"], "/Done/plan-2.txt");
    let d = s.said(&agent, "file_details", json!({ "path": "/Done/plan-2.txt" }));
    assert_eq!((&d["path"], &d["bytes"], &d["tags"], &d["comments"]), (&json!("/Done/plan-2.txt"), &json!(13), &json!(["plan"]), &json!(1)), "{d}");
    let letter = word_file(&dir.join("letter.docx"), &["PLAINTEXTLETTER"]);
    std::fs::remove_file(dir.join("letter.docx")).unwrap();
    assert_eq!(s.ask("POST", &format!("/api/upload?root={home}&dir=/&name=letter.docx"), &[("Cookie", &admin), ("X-Fileflop", "1")], &letter).0, 200);
    assert!(s.tool(&agent, "read_document_text", json!({ "path": "/letter.docx" })).unwrap()[1].starts_with("PLAINTEXTLETTER"));
    let (data, _) = s.stop();
    let mut files = Vec::new();
    every_file(&data, &mut files);
    for (p, b) in &files {
        assert!(!holds(b, "PLAINTEXT"), "readable in {}", p.display());
    }
    let _ = std::fs::remove_dir_all(&dir);
}

// ───────────────────────── agents work inside documents (plan 061) ─────────────────────────

/// A crafts folder with the stand-in (`tests/crafts/stand_in.rs`) as `samplecraft-cli`. The script writes down
/// its process number and its working folder each time it is started.
fn crafts(dir: &Path) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let at = dir.join("crafts");
    std::fs::create_dir_all(&at).unwrap();
    std::fs::create_dir_all(dir.join("tmp")).unwrap();
    let script = at.join("samplecraft-cli");
    let (d, program) = (dir.display(), env!("CARGO_BIN_EXE_fileflop"));
    std::fs::write(&script, format!("#!/bin/sh\necho \"$$ $PWD\" >> '{d}/started'\nexec '{program}' --samplecraft \"$@\"\n")).unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    at
}

/// A server with the stand-in craft and its own temporary folder: (scratch folder, server, the admin's cookie,
/// riley's cookie, riley's home).
fn with_crafts(tag: &str, seconds: &str, env: &[(&str, &str)]) -> (PathBuf, Server, String, String, String) {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("fileflop-crafts-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let at = crafts(&dir);
    let tmp = dir.join("tmp");
    let mut all = vec![("FILEFLOP_CRAFTS", at.to_str().unwrap()), ("TMPDIR", tmp.to_str().unwrap()), ("FILEFLOP_TEST_CRAFT_SECONDS", seconds)];
    all.extend(env);
    let s = Server::start_with(&dir, &all);
    let admin = s.sign_in("admin", ADMIN_PASSWORD);
    assert_eq!(s.as_page(&admin, "POST", "/api/admin", &json!({ "AddPerson": { "name": "riley", "display": "Riley", "password": RILEY_PASSWORD, "admin": false } })).0, 200);
    let riley = s.sign_in("riley", RILEY_PASSWORD);
    let home = home_of(&s.as_page(&riley, "GET", "/api/state", &Value::Null).1.to_string());
    (dir, s, admin, riley, home)
}

/// The runs so far: process number and scratch folder.
fn runs(dir: &Path) -> Vec<(i32, PathBuf)> {
    let text = std::fs::read_to_string(dir.join("started")).unwrap_or_default();
    text.lines().filter_map(|l| l.split_once(' ')).map(|(p, d)| (p.parse().unwrap(), PathBuf::from(d))).collect()
}

/// No program that was started is still there, and none of the scratch folders.
fn all_gone(dir: &Path) {
    let all = runs(dir);
    assert!(!all.is_empty());
    for (pid, scratch) in all {
        let there = Command::new("kill").args(["-0", &pid.to_string()]).stderr(Stdio::null()).status().unwrap().success();
        assert!(!there, "the program {pid} is still there");
        assert!(!scratch.exists(), "{} is still there", scratch.display());
    }
    let left: Vec<_> = std::fs::read_dir(dir.join("tmp")).unwrap().flatten().map(|e| e.file_name()).filter(|n| n.to_string_lossy().starts_with("fileflop-craft")).collect();
    assert!(left.is_empty(), "{left:?}");
}

fn calls(list: &[(&str, Value)]) -> Value {
    json!(json!(list.iter().map(|(t, a)| json!({ "tool": t, "arguments": a })).collect::<Vec<_>>()).to_string())
}

impl Server {
    fn put_text(&self, cookie: &str, home: &str, dir: &str, name: &str, text: &str) {
        assert_eq!(self.ask("POST", &format!("/api/upload?root={home}&dir={dir}&name={name}"), &[("Cookie", cookie), ("X-Fileflop", "1")], text.as_bytes()).0, 200);
    }
}

const TOOLS: [&str; 3] = ["document_tools", "document_read", "document_change"];

#[test]
fn an_agent_works_inside_a_document_and_only_as_its_key_allows() {
    let (dir, s, admin, riley, home) = with_crafts("work", "20", &[]);
    s.page_op(&riley, &home, json!({ "NewFolder": { "dir": "/", "name": "Work" } }));
    s.page_op(&riley, &home, json!({ "NewFolder": { "dir": "/", "name": "Private" } }));
    s.put_text(&riley, &home, "/Work", "plan.txt", "FIRST VERSION");
    s.put_text(&riley, &home, "/Private", "secret.txt", "SECRET");
    s.put_text(&riley, &home, "/Work", "table.csv", "a,b");
    let full = s.make_key(&riley, "Robot", true, "");
    let look = s.make_key(&riley, "Reader", false, "");
    let plan = |calls: Value| json!({ "path": "/Work/plan.txt", "calls": calls });

    // Which tools a key has.
    for t in TOOLS {
        assert!(s.tool_names(&full).contains(&t.to_string()), "{t}");
        assert_eq!(s.tool_names(&look).contains(&t.to_string()), t != "document_change", "{t}");
    }

    // What can be done: only what is on the list, and of that only the arguments that are.
    let v = s.said(&full, "document_tools", json!({ "path": "/Work/plan.txt" }));
    let named: Vec<&str> = v["tools"].as_array().unwrap().iter().map(|t| t["tool"].as_str().unwrap()).collect();
    assert!(named.contains(&"read_text") && named.contains(&"add_text") && named.contains(&"run"), "{v}");
    for closed in ["open", "save", "import_file", "added_later", "list_commands"] {
        assert!(!named.contains(&closed), "{closed}");
    }
    let add = v["tools"].as_array().unwrap().iter().find(|t| t["tool"] == "add_text").unwrap();
    assert_eq!((&add["changes"], &add["about"]), (&json!(true), &json!("Adds text at the end.")));
    let args: Vec<&String> = add["arguments"]["properties"].as_object().unwrap().keys().collect();
    assert_eq!(args, ["style", "text"]);
    let commands: Vec<&str> = v["commands"].as_array().unwrap().iter().map(|t| t["command"].as_str().unwrap()).collect();
    assert_eq!(commands, ["text.upper", "text.count"]);
    // Asked of the program once; a key that only reads isn't told of what changes.
    let started = runs(&dir).len();
    let v = s.said(&look, "document_tools", json!({ "path": "/Work/plan.txt" }));
    assert_eq!(runs(&dir).len(), started);
    assert!(!v.to_string().contains("add_text") && !v.to_string().contains("text.upper") && v.to_string().contains("text.count"), "{v}");
    assert!(v["no_changes"].as_str().unwrap().contains("only read"));

    // Reading.
    for key in [&full, &look] {
        let texts = s.tool(key, "document_read", plan(calls(&[("read_text", json!({})), ("run", json!({ "command": "text.count" }))]))).unwrap();
        assert_eq!(&texts[1..], ["FIRST VERSION", "13"]);
        assert_eq!(serde_json::from_str::<Value>(&texts[0]).unwrap()["calls"][1], json!({ "call": 2, "tool": "text.count", "ok": true, "parts": 1 }));
    }
    let e = s.tool(&look, "document_change", plan(calls(&[("add_text", json!({ "text": "x" }))]))).unwrap_err();
    assert!(e.contains("only read"), "{e}");
    let e = s.tool(&full, "document_read", plan(calls(&[("add_text", json!({ "text": "x" }))]))).unwrap_err();
    assert!(e.contains("document_change"), "{e}");

    // A picture is given as one, at most three.
    let (_, v) = s.mcp(&full, "tools/call", json!({ "name": "document_read", "arguments": plan(calls(&[("picture", json!({ "count": 4 }))])) }));
    let content = v["result"]["content"].as_array().unwrap();
    assert_eq!(content.iter().filter(|c| c["type"] == "image").count(), 3, "{v}");
    assert_eq!(content[2], json!({ "type": "image", "data": "iVBORw0KGgo=", "mimeType": "image/png" }));
    assert!(content.last().unwrap()["text"].as_str().unwrap().contains("left out"));

    // What isn't allowed is refused before anything is started, whatever else is asked with it.
    let started = runs(&dir).len();
    for (call, says) in [
        (("import_file", json!({ "path": "/etc/passwd" })), "closed to agents"),
        (("open", json!({ "path": "/etc/passwd" })), "closed to agents"),
        (("added_later", json!({})), "there is no \"added_later\""),
        (("add_text", json!({ "text": "x", "path": "/etc/passwd" })), "doesn't take \"path\""),
        (("add_text", json!({ "text": "x", "style": "../../x" })), "looks like a path"),
        (("go_to", json!({ "line": "/etc/passwd" })), "looks like a path"),
        (("go_to", json!({ "line": { "at": ["file:///etc/passwd"] } })), "looks like a path"),
        (("run", json!({ "command": "file.open", "params": { "path": "/etc/passwd" } })), "isn't offered"),
    ] {
        let e = s.tool(&full, "document_change", plan(calls(&[("add_text", json!({ "text": "y" })), call.clone()]))).unwrap_err();
        assert!(e.contains(says) && e.contains("Call 2") && e.contains("Nothing was done"), "{call:?}: {e}");
    }
    assert_eq!(runs(&dir).len(), started, "nothing was started for those");
    assert_eq!(s.raw(&full, &home, "/Work/plan.txt").unwrap(), b"FIRST VERSION");

    // Changing: saved over the file, with the version of before in the trash, and the key's name in the log.
    // (Text for the document may say anything.)
    let v = s.said(&full, "document_change", plan(calls(&[("add_text", json!({ "text": ", /etc/.. and more" })), ("run", json!({ "command": "text.upper" }))])));
    assert_eq!((&v["saved"], &v["path"]), (&json!(true), &json!("/Work/plan.txt")), "{v}");
    assert_eq!(s.raw(&full, &home, "/Work/plan.txt").unwrap(), b"FIRST VERSION, /ETC/.. AND MORE");
    let mut files = Vec::new();
    every_file(&s.data, &mut files);
    assert!(files.iter().any(|(p, b)| b == b"FIRST VERSION" && p.to_string_lossy().contains("rash")), "the version of before is in the trash");
    let (_, log) = s.as_page(&admin, "GET", "/api/log", &Value::Null);
    let events = log["events"].as_array().or(log.as_array()).unwrap();
    assert!(events.iter().any(|e| e.to_string().contains("plan.txt") && e.to_string().contains("by an agent") && e.to_string().contains("Robot")), "{log}");

    // Nothing is saved when a call fails, when nothing changed, or when what was made isn't right.
    let now = || s.raw(&full, &home, "/Work/plan.txt").unwrap();
    let before = now();
    let e = s.tool(&full, "document_change", plan(calls(&[("add_text", json!({ "text": "x" })), ("fail", json!({})), ("read_text", json!({}))]))).unwrap_err();
    assert!(e.contains("Call 2 failed") && e.contains("Nothing was saved") && e.contains("That can't be done.") && e.contains("weren't made"), "{e}");
    assert_eq!(now(), before);
    let v = s.said(&full, "document_change", plan(calls(&[("read_text", json!({}))])));
    assert_eq!(v["saved"], false);
    let e = s.tool(&full, "document_change", plan(calls(&[("spoil", json!({}))]))).unwrap_err();
    assert!(e.contains("nothing was saved"), "{e}");
    assert_eq!(now(), before);

    // Someone (also the person themself) has it open in an editor: not written. Only looking at it is no hindrance.
    let open = |path: &str, editing: bool| {
        let body = json!({ "root": home, "path": path, "editing": editing }).to_string();
        assert_eq!(s.ask("POST", "/api/open", &[("Cookie", &riley), ("X-Fileflop", "page-1"), ("Content-Type", "application/json")], body.as_bytes()).0, 200);
    };
    let change = || s.tool(&full, "document_change", plan(calls(&[("add_text", json!({ "text": "!" }))])));
    open("/Work/plan.txt", true);
    assert_eq!(change().unwrap_err(), "\"plan.txt\" is open in an editor. Try again when it is closed.");
    assert!(s.tool(&full, "document_read", plan(calls(&[("read_text", json!({}))]))).is_ok());
    assert_eq!(now(), before);
    open("/Work/plan.txt", false);
    change().unwrap();
    assert_ne!(now(), before);

    // The craft has nothing of Fileflop's environment, and works in its scratch folder.
    let texts = s.tool(&look, "document_read", plan(calls(&[("report", json!({}))]))).unwrap();
    let report: Value = serde_json::from_str(&texts[1]).unwrap();
    let env: Vec<&str> = report["env"].as_array().unwrap().iter().map(|e| e.as_str().unwrap()).collect();
    assert!(!env.iter().any(|e| e.starts_with("FILEFLOP") || e.contains(ADMIN_PASSWORD)), "{env:?}");
    for (name, value) in [("HOME", "home"), ("TMPDIR", "tmp"), ("XDG_CONFIG_HOME", "home/config"), ("PATH", "/usr/bin:/bin")] {
        assert!(env.contains(&format!("{name}={value}").as_str()), "{name}: {env:?}");
    }
    assert_eq!(report["in"], "", "the scratch folder's own path isn't said: {report}");

    // A key for some folders: the rest isn't there, by any path.
    let limit = |change: Value| json!({ "pads": false, "places": [{ "root": home, "path": "/Work", "change": change }] });
    let some = s.limited_key(&riley, "Some", true, limit(json!(true))).1["made"].as_str().unwrap().to_string();
    let some_look = s.limited_key(&riley, "Some, read", true, limit(json!(false))).1["made"].as_str().unwrap().to_string();
    for path in ["/Private/secret.txt", "/Work/../Private/secret.txt", "/nothing.txt"] {
        for (tool, extra) in [("document_tools", Value::Null), ("document_read", calls(&[("read_text", json!({}))])), ("document_change", calls(&[("add_text", json!({ "text": "x" }))]))] {
            let e = s.tool(&some, tool, json!({ "path": path, "calls": extra })).unwrap_err();
            assert_eq!(e, NOT_SEEN, "{tool} {path}");
        }
    }
    assert!(s.tool(&some, "document_change", plan(calls(&[("add_text", json!({ "text": "x" }))]))).is_ok());
    assert!(s.tool(&some_look, "document_read", plan(calls(&[("read_text", json!({}))]))).is_ok());
    assert!(s.tool(&some_look, "document_change", plan(calls(&[("add_text", json!({ "text": "x" }))]))).is_err());

    // A kind no craft here opens, and a folder.
    assert!(s.tool(&full, "document_tools", json!({ "path": "/Work/table.csv" })).unwrap_err().contains("doesn't have the programs"));
    assert!(s.tool(&full, "document_tools", json!({ "path": "/Work" })).unwrap_err().contains("folder"));

    // Switched off on the Features page: neither listed nor done.
    let (_, state) = s.as_page(&admin, "GET", "/api/state", &Value::Null);
    let mut f = json!({});
    for name in ["sharing", "pads", "comments", "folder_uploads", "editing", "updates", "addresses"] {
        f[name] = state["server"][name].clone();
    }
    f["agent_documents"] = json!(false);
    assert_eq!(s.as_page(&admin, "POST", "/api/admin", &json!({ "SetFeatures": f })).0, 200);
    for t in TOOLS {
        assert!(!s.tool_names(&full).contains(&t.to_string()), "{t}");
        let e = s.tool(&full, t, plan(calls(&[("read_text", json!({}))]))).unwrap_err();
        assert!(e.contains("switched off"), "{t}: {e}");
    }
    all_gone(&dir);
    drop(s);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_craft_that_hangs_or_floods_is_stopped_and_only_two_run_at_once() {
    let (dir, s, _, riley, home) = with_crafts("limits", "5", &[]);
    s.put_text(&riley, &home, "/", "plan.txt", "TEXT");
    let key = s.make_key(&riley, "Robot", true, "");
    let ask = |tool: &str| s.tool(&key, "document_change", json!({ "path": "/plan.txt", "calls": calls(&[("add_text", json!({ "text": "x" })), (tool, json!({}))]) }));

    // Too much said: cut off, long before the time is over.
    let since = std::time::Instant::now();
    let e = ask("flood").unwrap_err();
    assert!(e.contains("longer than 16 MB") && e.contains("Nothing was saved"), "{e}");
    assert!(since.elapsed().as_secs() < 5);
    all_gone(&dir);

    // Two that hang, and a third meanwhile.
    let before = runs(&dir).len();
    std::thread::scope(|t| {
        let two: Vec<_> = (0..2).map(|_| t.spawn(|| ask("hang"))).collect();
        for _ in 0..100 {
            if runs(&dir).len() == before + 2 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert_eq!(runs(&dir).len(), before + 2);
        let e = ask("read_text").unwrap_err();
        assert!(e.contains("Try again"), "{e}");
        assert_eq!(runs(&dir).len(), before + 2, "the third wasn't started");
        for one in two {
            let e = one.join().unwrap().unwrap_err();
            assert!(e.contains("longer than 5 seconds") && e.contains("Nothing was saved"), "{e}");
        }
    });
    all_gone(&dir);
    assert_eq!(s.raw(&key, &home, "/plan.txt").unwrap(), b"TEXT");
    // And then there is room again.
    ask("read_text").unwrap();
    all_gone(&dir);
    drop(s);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Without the programs the tools aren't there.
#[test]
fn without_crafts_there_are_no_document_tools() {
    let (dir, s, _, riley, _) = with_files("no-crafts", &[], &[("/", "plan.txt", "TEXT")]);
    let key = s.make_key(&riley, "Robot", true, "");
    for t in TOOLS {
        assert!(!s.tool_names(&key).contains(&t.to_string()), "{t}");
        assert!(s.tool(&key, t, json!({ "path": "/plan.txt", "calls": "[]" })).unwrap_err().contains("doesn't have the programs"));
    }
    drop(s);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A document of an encrypted place: read and changed, and readable nowhere afterwards.
#[test]
fn an_agent_works_inside_an_encrypted_document() {
    let key_dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("fileflop-crafts-key-{}", std::process::id()));
    std::fs::create_dir_all(&key_dir).unwrap();
    let key = key_dir.join("key");
    std::fs::write(&key, "MDEyMzQ1Njc4OTAxMjM0NTY3ODkwMTIzNDU2Nzg5MDE=").unwrap();
    let (dir, s, _, riley, home) = with_crafts("sealed", "20", &[("FILEFLOP_ENCRYPTION_KEY_FILE", key.to_str().unwrap()), ("FILEFLOP_ENCRYPT_FILES", "1")]);
    s.put_text(&riley, &home, "/", "plan.txt", "PLAINTEXT one");
    let agent = s.make_key(&riley, "Robot", true, "");
    let ask = |tool: &str, list: &[(&str, Value)]| s.tool(&agent, tool, json!({ "path": "/plan.txt", "calls": calls(list) })).unwrap();
    assert_eq!(ask("document_read", &[("read_text", json!({}))])[1], "PLAINTEXT one");
    ask("document_change", &[("add_text", json!({ "text": ", PLAINTEXT two" }))]);
    assert_eq!(s.raw(&agent, &home, "/plan.txt").unwrap(), b"PLAINTEXT one, PLAINTEXT two");
    all_gone(&dir);
    s.stop();
    let mut files = Vec::new();
    every_file(&dir, &mut files);
    assert_eq!(files.iter().filter(|(p, _)| p.to_string_lossy().ends_with("plan.txt.ffenc")).count(), 2, "kept encrypted, and so is the version of before");
    for (p, b) in &files {
        assert!(!holds(b, "PLAINTEXT"), "readable in {}", p.display());
    }
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&key_dir);
}
