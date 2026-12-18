//! All the pages of an Apple file as a PDF (plan 054, `GET /api/as-pdf`), and an `.odp` made into a `.pptx`
//! for DeckCraft (`GET /api/edit/made`), tried against the real server program with a stand-in for
//! LibreOffice: a script named `soffice` first on its PATH that writes "MADE:" and the file where it is
//! told to. (No real LibreOffice is needed, or used when there is one.) Who may ask is checked as for
//! `/api/file`.

use serde_json::{json, Value};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

const ADMIN_PASSWORD: &str = "a long test password";
const RILEY_PASSWORD: &str = "riley's long password";

struct Server {
    child: Child,
    port: u16,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Server {
    fn start(dir: &Path, path: &str) -> Server {
        for _ in 0..10 {
            let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
            let output = dir.join(format!("output-{port}.txt"));
            let out = std::fs::File::create(&output).unwrap();
            let child = Command::new(env!("CARGO_BIN_EXE_fileflop"))
                .env("FILEFLOP_DATA", dir.join("data"))
                .env("FILEFLOP_ADDR", format!("127.0.0.1:{port}"))
                .env("FILEFLOP_PUBLIC_URL", format!("http://127.0.0.1:{port}"))
                .env("FILEFLOP_WEB", dir.join("web"))
                .env("FILEFLOP_EDITORS", dir.join("image-editors"))
                .env("FILEFLOP_ADMIN_PASSWORD", ADMIN_PASSWORD)
                .env("FILEFLOP_TRUST_PROXY", "1")
                .env("PATH", path)
                .stdout(Stdio::from(out.try_clone().unwrap()))
                .stderr(Stdio::from(out))
                .spawn()
                .unwrap();
            let mut s = Server { child, port };
            for _ in 0..200 {
                std::thread::sleep(std::time::Duration::from_millis(50));
                let said = std::fs::read_to_string(&output).unwrap_or_default();
                if s.child.try_wait().unwrap().is_some() {
                    assert!(said.contains("can't listen on"), "the server ended: {said}");
                    break;
                }
                if said.contains(": listening on ") && std::net::TcpStream::connect(("127.0.0.1", port)).is_ok() {
                    return s;
                }
            }
            let _ = s.child.kill();
        }
        panic!("the server didn't start");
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
        let mut body = buf[(end + 4).min(buf.len())..].to_vec();
        if head.to_ascii_lowercase().contains("transfer-encoding: chunked") {
            body = unchunk(&body);
        }
        (status, head, body)
    }

    fn sign_in(&self, name: &str, password: &str) -> String {
        let body = json!({ "name": name, "password": password }).to_string();
        let (status, head, _) = self.ask("POST", "/api/sign-in", &[("X-Fileflop", "1"), ("Content-Type", "application/json")], body.as_bytes());
        assert_eq!(status, 200, "{name} signs in");
        let line = head.lines().find(|l| l.to_ascii_lowercase().starts_with("set-cookie:") && l.contains("ff_session=")).unwrap();
        line.split_once(':').unwrap().1.trim().split(';').next().unwrap().to_string()
    }

    fn page(&self, cookie: &str, method: &str, path: &str, body: &[u8]) -> (u16, String, Vec<u8>) {
        self.ask(method, path, &[("Cookie", cookie), ("X-Fileflop", "1"), ("Content-Type", "application/json")], body)
    }

    fn state(&self, cookie: &str) -> Value {
        serde_json::from_slice(&self.page(cookie, "GET", "/api/state", b"").2).unwrap()
    }

    /// Asks where the PDF is until it is made or can't be (`/api/as-pdf?…&ask=1`).
    fn until_made(&self, headers: &[(&str, &str)], route: &str) -> Value {
        for _ in 0..100 {
            let (status, _, body) = self.ask("GET", &format!("{route}&ask=1"), headers, b"");
            assert_eq!(status, 200, "{}", String::from_utf8_lossy(&body));
            let v: Value = serde_json::from_slice(&body).unwrap();
            if v["state"] != "making" {
                return v;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        panic!("never made");
    }
}

fn unchunk(mut raw: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    loop {
        let Some(at) = raw.windows(2).position(|w| w == b"\r\n") else { return out };
        let n = usize::from_str_radix(String::from_utf8_lossy(&raw[..at]).trim(), 16).unwrap_or(0);
        if n == 0 {
            return out;
        }
        out.extend_from_slice(&raw[at + 2..at + 2 + n]);
        raw = &raw[at + 2 + n + 2..];
    }
}

/// The stand-in for LibreOffice: it writes "MADE:" and the file as "<name>.<to>" into the folder after
/// `--outdir`, and notes how it was asked.
fn stand_in(bin: &Path, asked: &Path) {
    std::fs::create_dir_all(bin).unwrap();
    let script = bin.join("soffice");
    let body = format!(
        "#!/bin/sh\necho \"$@\" >> \"{}\"\nto=\"\"; out=\"\"; last=\"\"\nwhile [ $# -gt 0 ]; do\n  case \"$1\" in\n    --convert-to) to=\"$2\"; shift ;;\n    --outdir) out=\"$2\"; shift ;;\n    *) last=\"$1\" ;;\n  esac\n  shift\ndone\nname=$(basename \"$last\")\nprintf 'MADE:' > \"$out/${{name%.*}}.$to\"\ncat \"$last\" >> \"$out/${{name%.*}}.$to\"\n",
        asked.display()
    );
    std::fs::write(&script, body).unwrap();
    #[cfg(unix)]
    std::fs::set_permissions(&script, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
}

fn root_named(state: &Value, pick: impl Fn(&Value) -> bool) -> String {
    state["roots"].as_array().unwrap().iter().find(|r| pick(r)).expect("the place")["id"].as_str().unwrap().to_string()
}

#[cfg(unix)]
#[test]
fn all_pages_as_a_pdf_only_for_who_may_look() {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("fileflop-as-pdf-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let asked = dir.join("asked.txt");
    stand_in(&dir.join("bin"), &asked);
    // A DeckCraft for the image (only its index.html: enough to be "there").
    std::fs::create_dir_all(dir.join("image-editors/deckcraft")).unwrap();
    std::fs::write(dir.join("image-editors/deckcraft/index.html"), b"DECK").unwrap();
    let s = Server::start(&dir, &format!("{}:/bin:/usr/bin", dir.join("bin").display()));

    let admin = s.sign_in("admin", ADMIN_PASSWORD);
    let add = json!({ "AddPerson": { "name": "riley", "display": "Riley", "password": RILEY_PASSWORD, "admin": false } }).to_string();
    assert_eq!(s.page(&admin, "POST", "/api/admin", add.as_bytes()).0, 200);
    let riley = s.sign_in("riley", RILEY_PASSWORD);
    let home = root_named(&s.state(&riley), |r| r["kind"] == "Home");
    let admin_home = root_named(&s.state(&admin), |r| r["kind"] == "Home");
    // A section only admins see.
    let section = json!({ "AddSection": { "name": "Board", "folder": "", "writable": true, "everyone": false } }).to_string();
    assert_eq!(s.page(&admin, "POST", "/api/admin", section.as_bytes()).0, 200);
    let board = root_named(&s.state(&admin), |r| r["name"] == "Board");
    let up = |cookie: &str, root: &str, name: &str, body: &[u8]| {
        let (status, _, b) = s.page(cookie, "POST", &format!("/api/upload?root={root}&dir=/&name={name}"), body);
        assert_eq!(status, 200, "{name}: {}", String::from_utf8_lossy(&b));
    };
    up(&riley, &home, "Talk.key", b"KEYNOTE");
    up(&riley, &home, "Talk.pptx", b"PK-PPTX");
    up(&riley, &home, "Old%20talk.odp", b"ODP");
    up(&admin, &admin_home, "Budget.numbers", b"ADMINS-NUMBERS");
    up(&admin, &board, "Minutes.pages", b"BOARD-PAGES");
    let hr = [("Cookie", riley.as_str())];

    // Riley's own Keynote file: made, then sent as a PDF that can't be taken for anything else.
    let route = format!("/api/as-pdf?root={home}&path=/Talk.key");
    assert_eq!(s.until_made(&hr, &route)["state"], "ready");
    let (status, head, body) = s.ask("GET", &route, &hr, b"");
    assert_eq!((status, body.as_slice()), (200, b"MADE:KEYNOTE".as_slice()), "{head}");
    let lower = head.to_ascii_lowercase();
    assert!(lower.contains("content-type: application/pdf") && lower.contains("x-content-type-options: nosniff") && lower.contains("talk.pdf"), "{head}");
    // (Only the page itself may show it in a frame.)
    assert!(lower.contains("x-frame-options: sameorigin") && lower.contains("frame-ancestors 'self'") && !lower.contains("x-frame-options: deny"), "{head}");
    let line = std::fs::read_to_string(&asked).unwrap();
    assert!(line.contains("--headless --norestore --convert-to pdf --outdir") && line.contains("-env:UserInstallation=file://"), "{line}");
    // Kept in Fileflop's own cache, never beside the file.
    let made: Vec<_> = std::fs::read_dir(dir.join("data/cache/made")).unwrap().flatten().collect();
    assert_eq!(made.len(), 1);
    let homes = dir.join("data/homes");
    let mut beside = Vec::new();
    for h in std::fs::read_dir(&homes).unwrap().flatten() {
        beside.extend(std::fs::read_dir(h.path()).unwrap().flatten().map(|e| e.file_name().to_string_lossy().to_string()).filter(|n| n.ends_with(".pdf")));
    }
    assert!(beside.is_empty(), "{beside:?}");

    // Only the kinds the table shows as a PDF.
    assert_eq!(s.ask("GET", &format!("/api/as-pdf?root={home}&path=/Talk.pptx"), &hr, b"").0, 400);
    // Another person's file, a place riley may not see, a path out of the place: refused as /api/file refuses
    // them, and nothing is made of them.
    for (root, path) in [(admin_home.as_str(), "/Budget.numbers"), (board.as_str(), "/Minutes.pages"), (home.as_str(), "/../../outside.key")] {
        let file = s.ask("GET", &format!("/api/file?root={root}&path={path}&mode=inline"), &hr, b"");
        let pdf = s.ask("GET", &format!("/api/as-pdf?root={root}&path={path}"), &hr, b"");
        let asking = s.ask("GET", &format!("/api/as-pdf?root={root}&path={path}&ask=1"), &hr, b"");
        assert!(file.0 >= 400 && file.0 < 500, "{root} {path}: {}", file.0);
        assert_eq!((pdf.0, asking.0), (file.0, file.0), "{root} {path}");
        assert!(!String::from_utf8_lossy(&pdf.2).contains("NUMBERS") && !String::from_utf8_lossy(&pdf.2).contains("BOARD"));
    }
    assert_eq!(std::fs::read_to_string(&asked).unwrap().lines().count(), 1, "nothing else was handed to LibreOffice");
    // The admin may: their own file and the section.
    let ha = [("Cookie", admin.as_str())];
    assert_eq!(s.until_made(&ha, &format!("/api/as-pdf?root={board}&path=/Minutes.pages"))["state"], "ready");
    // Not signed in: nothing.
    assert_eq!(s.ask("GET", &route, &[], b"").0, 401);

    // A key reaches it as it reaches /api/file.
    let (status, _, b) = s.page(&riley, "POST", "/api/keys", json!({ "Make": { "name": "frame", "change": false, "last_day": "" } }).to_string().as_bytes());
    assert_eq!(status, 200);
    let key: Value = serde_json::from_slice(&b).unwrap();
    let bearer = format!("Bearer {}", key["made"].as_str().unwrap());
    let hk = [("Authorization", bearer.as_str()), ("X-Forwarded-For", "192.0.2.7")];
    assert_eq!(s.ask("GET", &format!("/api/file?root={home}&path=/Talk.key&mode=inline"), &hk, b"").0, 200);
    assert_eq!(s.ask("GET", &route, &hk, b"").2, b"MADE:KEYNOTE");
    assert_eq!(s.ask("GET", &format!("/api/as-pdf?root={admin_home}&path=/Budget.numbers"), &hk, b"").0, s.ask("GET", &format!("/api/file?root={admin_home}&path=/Budget.numbers&mode=inline"), &hk, b"").0);

    // The .odp for DeckCraft: handed as a .pptx made by LibreOffice, behind the editing switch, not for keys.
    let (status, _, b) = s.ask("GET", &format!("/api/edit?root={home}&path=/Old%20talk.odp"), &hr, b"");
    assert_eq!(status, 200, "{}", String::from_utf8_lossy(&b));
    let info: Value = serde_json::from_slice(&b).unwrap();
    assert_eq!((info["editor"].as_str(), info["handed"].as_str(), info["made"].as_bool()), (Some("deckcraft"), Some("Old talk.pptx"), Some(true)));
    let made_route = format!("/api/edit/made?root={home}&path=/Old%20talk.odp");
    let mut got = (0, Vec::new());
    for _ in 0..100 {
        let (status, _, body) = s.ask("GET", &made_route, &hr, b"");
        got = (status, body);
        if status != 503 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    assert_eq!((got.0, got.1.as_slice()), (200, b"MADE:ODP".as_slice()));
    assert!(std::fs::read_to_string(&asked).unwrap().contains("--convert-to pptx"));
    assert_eq!(s.ask("GET", &format!("/api/edit/made?root={home}&path=/Talk.key"), &hr, b"").0, 400, "only what is made for its editor");
    assert_eq!(s.ask("GET", &format!("/api/edit/made?root={admin_home}&path=/Budget.numbers"), &hr, b"").0, s.ask("GET", &format!("/api/file?root={admin_home}&path=/Budget.numbers&mode=raw"), &hr, b"").0);
    assert_eq!(s.ask("GET", &made_route, &hk, b"").0, 403, "not for keys");
    let pptm_info: Value = {
        up(&riley, &home, "Macro%20talk.pptm", b"PK-PPTM");
        serde_json::from_slice(&s.ask("GET", &format!("/api/edit?root={home}&path=/Macro%20talk.pptm"), &hr, b"").2).unwrap()
    };
    assert_eq!((pptm_info["handed"].as_str(), pptm_info["made"].as_bool()), (Some("Macro talk.pptx"), Some(false)));
    assert!(pptm_info["note"].as_str().unwrap().contains("Macros"));

    // LibreOffice switched off by the admin: not made, and said so; DeckCraft no longer takes .odp.
    let mut server = s.state(&admin)["server"].clone();
    server["helpers"]["soffice"] = json!(false);
    assert_eq!(s.page(&admin, "POST", "/api/admin", json!({ "SaveServer": server }).to_string().as_bytes()).0, 200);
    up(&riley, &home, "Fresh.key", b"FRESH");
    let fresh = format!("/api/as-pdf?root={home}&path=/Fresh.key");
    assert_eq!(s.until_made(&hr, &fresh), json!({ "state": "failed", "why": "none" }));
    let (status, _, body) = s.ask("GET", &fresh, &hr, b"");
    assert!(status == 422 && String::from_utf8_lossy(&body).contains("LibreOffice"), "{status}");
    // (What was made before is still shown: it is the same file.)
    assert_eq!(s.ask("GET", &route, &hr, b"").0, 200);
    assert_eq!(s.ask("GET", &format!("/api/edit?root={home}&path=/Old%20talk.odp"), &hr, b"").0, 404);
    // In the trash, what was made of it goes (it is kept by the file's path, which the trash changes).
    // (Minutes.pages's PDF and the .odp's .pptx stay.)
    let pdfs = || std::fs::read_dir(dir.join("data/cache/made")).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().ends_with(".pdf")).count();
    let before = pdfs();
    let trash = json!({ "root": home, "op": { "Trash": { "paths": ["/Talk.key"] } } }).to_string();
    assert_eq!(s.page(&riley, "POST", "/api/op", trash.as_bytes()).0, 200);
    assert_eq!((before, pdfs()), (2, 1));
    let deck = s.state(&riley)["editors"].as_array().unwrap().iter().find(|e| e["folder"] == "deckcraft").unwrap().clone();
    assert!(!deck["endings"].as_array().unwrap().contains(&json!("odp")) && deck["endings"].as_array().unwrap().contains(&json!("pptm")));
    drop(s);
    let _ = std::fs::remove_dir_all(&dir);
}
