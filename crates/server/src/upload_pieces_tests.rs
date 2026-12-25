//! Uploads in pieces (upload_pieces.rs, plan 051): through the whole server (from
//! `the_server_lets_in_only_who_signed_in`, after the quotas), and an encrypted place with a server of its own.

use crate::tests::ask;
use fileflop_shared::api::{OpResult, Room, State, CHANGE_HEADER};
use fileflop_shared::pieces::Held;
use std::io::{Read, Write};
use std::path::Path;
use std::time::{Duration, SystemTime};

/// A piece whose connection breaks off: says `said` bytes, sends `sent` of them, and closes.
fn cut_piece(port: u16, path: &str, cookie: &str, said: usize, sent: &[u8]) -> u16 {
    let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    let head = format!("POST {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\nContent-Length: {said}\r\nCookie: {cookie}\r\n{CHANGE_HEADER}: 1\r\n\r\n");
    s.write_all(head.as_bytes()).unwrap();
    s.write_all(sent).unwrap();
    let _ = s.shutdown(std::net::Shutdown::Write);
    let mut buf = Vec::new();
    let _ = s.read_to_end(&mut buf);
    String::from_utf8_lossy(&buf).split_whitespace().nth(1).and_then(|s| s.parse().ok()).unwrap_or(0)
}

pub(crate) fn pieces_hold(port: u16, root: &Path, home: &str, session: &str, member: &str) {
    let admin = [("Cookie", session), (CHANGE_HEADER, "admin-page")];
    let riley = [("Cookie", member), (CHANGE_HEADER, "riley-page")];
    let text = |b: &[u8]| String::from_utf8_lossy(b).to_string();
    let parts = root.join("data/parts");
    let start = |who: &[(&str, &str)], place: &str, rest: &str| {
        let (status, _, b) = ask(port, "POST", &format!("/api/upload/start?root={place}&dir=/&{rest}"), who, b"");
        (status, serde_json::from_slice::<Held>(&b).unwrap_or_default(), text(&b))
    };
    let piece = |who: &[(&str, &str)], id: &str, at: u64, bytes: &[u8]| {
        let (status, _, b) = ask(port, "POST", &format!("/api/upload/piece?id={id}&at={at}"), who, bytes);
        (status, serde_json::from_slice::<Held>(&b).map(|h| h.have).unwrap_or(u64::MAX), text(&b))
    };
    let finish = |who: &[(&str, &str)], id: &str| {
        let (status, _, b) = ask(port, "POST", &format!("/api/upload/finish?id={id}"), who, b"");
        (status, text(&b))
    };
    let drop_it = |who: &[(&str, &str)], id: &str| ask(port, "POST", &format!("/api/upload/drop?id={id}"), who, b"").0;
    let admin_home = {
        let state: State = serde_json::from_slice(&ask(port, "GET", "/api/state", &[("Cookie", session)], b"").2).unwrap();
        state.roots.iter().find(|r| r.id == home).map(|r| r.id.clone()).unwrap()
    };
    let real_home = {
        let (_, _, b) = ask(port, "GET", &format!("/api/list?root={home}&path=/"), &[("Cookie", session)], b"");
        assert!(!b.is_empty());
        let a: crate::accounts::Accounts = crate::accounts::Accounts::load_checked().unwrap();
        let id = home.trim_start_matches("home-");
        a.users.iter().find(|u| u.id == id).unwrap().home.canonicalize().unwrap()
    };
    // (Pieces bigger than what a request carries with its head, as real ones are.)
    let bytes: Vec<u8> = (0..40_000u32).map(|i| (i * 7 % 251) as u8).collect();

    // ── A file in pieces arrives byte for byte; a piece at the wrong offset is told where the server is ──
    let (status, h, b) = start(&admin, &admin_home, "name=Pieces.bin&size=40000&changed=1700000000000&notes=no");
    assert!(status == 200 && h.have == 0 && h.id.len() == crate::share::TOKEN_LENGTH, "{status} {b}");
    let id = h.id.clone();
    assert!(parts.join(home.trim_start_matches("home-")).join(&id).is_file(), "kept in the parts folder");
    assert_eq!(piece(&admin, &id, 0, &bytes[..15_000]).0, 200);
    let (status, have, b) = piece(&admin, &id, 0, &bytes[..15_000]);
    assert_eq!((status, have), (409, 15_000), "the same piece again: told what is there ({b})");
    let (status, have, _) = piece(&admin, &id, 20_000, &bytes[20_000..]);
    assert_eq!((status, have), (409, 15_000), "a piece further on");
    assert_eq!(piece(&admin, &id, 15_000, &bytes[15_000..35_000]).1, 35_000);
    let (status, b) = finish(&admin, &id);
    assert_eq!(status, 409, "not all there: refused ({b})");
    assert_eq!(serde_json::from_slice::<Held>(b.as_bytes()).unwrap().have, 35_000);
    let (status, _, b) = piece(&admin, &id, 35_000, &[&bytes[35_000..], b"more"].concat());
    assert!(status == 400 && b.contains("more than the size"), "never past the size promised: {status} {b}");
    assert_eq!(piece(&admin, &id, 35_000, &bytes[35_000..]).1, 40_000);
    let (status, b) = finish(&admin, &id);
    assert_eq!(status, 200, "{b}");
    let r: OpResult = serde_json::from_slice(b.as_bytes()).unwrap();
    assert_eq!((r.text.as_str(), r.select.clone()), ("Added \"Pieces.bin\"", vec![std::path::PathBuf::from("/Pieces.bin")]));
    assert_eq!(std::fs::read(real_home.join("Pieces.bin")).unwrap(), bytes, "byte for byte");
    assert!(!parts.join(home.trim_start_matches("home-")).join(&id).exists(), "nothing left in the parts folder");
    // Its answer was lost and it is asked again: the same answer, the file once.
    assert_eq!(finish(&admin, &id), (200, b.clone()));
    assert!(!real_home.join("Pieces (2).bin").exists());

    // ── The same name again: kept both, as an upload does ──
    let (_, h, _) = start(&admin, &admin_home, "name=Pieces.bin&size=3&changed=1");
    assert_eq!(piece(&admin, &h.id, 0, b"abc").1, 3);
    let (status, b) = finish(&admin, &h.id);
    assert!(status == 200 && b.contains("Pieces (2).bin"), "{b}");
    assert_eq!(std::fs::read(real_home.join("Pieces (2).bin")).unwrap(), b"abc");

    // ── A piece cut off: what arrived is kept, and starting again goes on from there ──
    let ask_again = "name=Cut.bin&size=40000&changed=1700000000123";
    let (_, h, _) = start(&admin, &admin_home, ask_again);
    let status = cut_piece(port, &format!("/api/upload/piece?id={}&at=0", h.id), session, 20_000, &bytes[..8_000]);
    assert!(status == 400 || status == 0, "{status}");
    let (status, again, _) = start(&admin, &admin_home, ask_again);
    assert_eq!((status, again.id.as_str(), again.have), (200, h.id.as_str(), 8_000), "the same upload, with what arrived");
    let (_, other, _) = start(&admin, &admin_home, "name=Cut.bin&size=40000&changed=1700000000999");
    assert_ne!(other.id, h.id, "another time changed: another upload");
    assert_eq!(drop_it(&admin, &other.id), 200);
    assert_eq!(piece(&admin, &h.id, 8_000, &bytes[8_000..]).1, 40_000);
    assert_eq!(finish(&admin, &h.id).0, 200);
    assert_eq!(std::fs::read(real_home.join("Cut.bin")).unwrap(), bytes);

    // ── A piece whose connection went silent is taken over after a while; what it sends later isn't kept ──
    let (_, h, _) = start(&admin, &admin_home, "name=Silent.bin&size=40000&changed=5");
    let mut silent = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    let head = format!("POST /api/upload/piece?id={}&at=0 HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\nContent-Length: 40000\r\nCookie: {session}\r\n{CHANGE_HEADER}: 1\r\n\r\n", h.id);
    silent.write_all(head.as_bytes()).unwrap();
    silent.write_all(&bytes[..10_000]).unwrap();
    silent.flush().unwrap();
    std::thread::sleep(Duration::from_millis(300));
    let (status, _, b) = piece(&admin, &h.id, 10_000, &bytes[10_000..]);
    assert_eq!(status, 503, "not while the other piece still moves: {b}");
    std::thread::sleep(crate::upload_pieces::STALLED + Duration::from_millis(300));
    let (_, again, _) = start(&admin, &admin_home, "name=Silent.bin&size=40000&changed=5");
    assert_eq!(again.have, 10_000);
    assert_eq!(piece(&admin, &h.id, 10_000, &bytes[10_000..]).1, 40_000, "taken over");
    let _ = silent.write_all(&[b'X'; 30_000]);
    let _ = silent.shutdown(std::net::Shutdown::Write);
    let _ = silent.read_to_end(&mut Vec::new());
    assert_eq!(finish(&admin, &h.id).0, 200);
    assert_eq!(std::fs::read(real_home.join("Silent.bin")).unwrap(), bytes, "nothing of the silent one after it was taken over");

    // ── Only the person's own; only signed in, with the header ──
    let (_, h, _) = start(&admin, &admin_home, "name=Mine.bin&size=4&changed=1");
    assert_eq!(piece(&riley, &h.id, 0, b"evil").0, 404, "another person's id isn't there");
    assert_eq!(finish(&riley, &h.id).0, 404);
    assert_eq!(drop_it(&riley, &h.id), 404);
    assert_eq!(piece(&riley, "../../config/accounts", 0, b"x").0, 404);
    assert_eq!(ask(port, "POST", &format!("/api/upload/piece?id={}&at=0", h.id), &[("Cookie", session)], b"evil").0, 403, "without the header");
    assert_eq!(ask(port, "POST", &format!("/api/upload/piece?id={}&at=0", h.id), &[(CHANGE_HEADER, "1")], b"evil").0, 401, "not signed in");
    assert_eq!(start(&riley, &admin_home, "name=x.bin&size=4&changed=1").0, 404, "not riley's place");
    assert_eq!(start(&admin, &admin_home, "name=..&size=4").0, 400);
    assert_eq!(start(&admin, &admin_home, "name=a%2Fb&size=4").0, 400);
    // Never outside the place, links followed: at the start, and again at the finish.
    let outside = root.join("outside-pieces");
    std::fs::create_dir_all(&outside).unwrap();
    std::os::unix::fs::symlink(&outside, real_home.join("Away")).unwrap();
    assert_eq!(start(&admin, &admin_home, "name=x.bin&size=4&changed=1").0, 200);
    assert_eq!(ask(port, "POST", &format!("/api/upload/start?root={admin_home}&dir=%2FAway&name=x.bin&size=4"), &admin, b"").0, 404, "a link out of the place");
    std::fs::create_dir_all(real_home.join("Later")).unwrap();
    let (status, later, _) = {
        let (status, _, b) = ask(port, "POST", &format!("/api/upload/start?root={admin_home}&dir=%2FLater&name=x.bin&size=4"), &admin, b"");
        (status, serde_json::from_slice::<Held>(&b).unwrap_or_default(), ())
    };
    assert_eq!(status, 200);
    piece(&admin, &later.id, 0, b"evil");
    std::fs::remove_dir(real_home.join("Later")).unwrap();
    std::os::unix::fs::symlink(&outside, real_home.join("Later")).unwrap();
    assert_eq!(finish(&admin, &later.id).0, 404, "the folder became a link out of the place meanwhile");
    assert!(std::fs::read_dir(&outside).unwrap().next().is_none(), "nothing written outside");
    assert_eq!(drop_it(&admin, &later.id), 200);
    let _ = std::fs::remove_file(real_home.join("Later"));
    let _ = std::fs::remove_file(real_home.join("Away"));
    assert_eq!(start(&admin, &admin_home, "name=x.bin&size=4&sub=..").0, 400);
    assert_eq!(start(&admin, &admin_home, "name=x.bin").0, 400, "a size is promised");
    assert_eq!(start(&admin, &admin_home, "name=x.bin&size=4&into=scratchpad").0, 400, "pasted files go in one request");
    // Cancel: the bytes go, the id with them.
    assert_eq!(piece(&admin, &h.id, 0, b"mi").1, 2);
    assert_eq!(drop_it(&admin, &h.id), 200);
    assert!(!parts.join(home.trim_start_matches("home-")).join(&h.id).exists());
    assert_eq!(piece(&admin, &h.id, 2, b"ne").0, 404);
    assert!(!real_home.join("Mine.bin").exists());

    // ── A file of a folder uploaded: its folders are made at the finish ──
    let (_, h, _) = start(&admin, &admin_home, "name=Deep.bin&size=2&sub=Trip%2FDay%201");
    assert!(!real_home.join("Trip").exists(), "nothing made before the file is whole");
    piece(&admin, &h.id, 0, b"ok");
    assert_eq!(finish(&admin, &h.id).0, 200);
    assert_eq!(std::fs::read(real_home.join("Trip/Day 1/Deep.bin")).unwrap(), b"ok");

    // ── Quota: the whole size at the start; what is held in pieces counts, also at every piece ──
    let riley_home = {
        let state: State = serde_json::from_slice(&ask(port, "GET", "/api/state", &[("Cookie", member)], b"").2).unwrap();
        state.roots.iter().find(|r| r.kind == fileflop_shared::api::RootKind::Home).unwrap().id.clone()
    };
    let room = || serde_json::from_slice::<Room>(&ask(port, "GET", &format!("/api/room?root={riley_home}"), &[("Cookie", member)], b"").2).unwrap();
    let admin_json = [("Cookie", session), (CHANGE_HEADER, "admin-page"), ("Content-Type", "application/json")];
    let used = room().used.unwrap_or(0);
    let mb = used / 1_000_000 + 3;
    assert_eq!(ask(port, "POST", "/api/admin", &admin_json, format!(r#"{{"SetHomeQuota":{{"mb":{mb}}}}}"#).as_bytes()).0, 200);
    let left = mb * 1_000_000 - room().used.unwrap();
    let (status, _, b) = start(&riley, &riley_home, &format!("name=Huge.bin&size={}", left + 1));
    assert!(status == 403 && b.contains("doesn't fit"), "the whole size at the start: {status} {b}");
    let (status, a, _) = start(&riley, &riley_home, "name=A.bin&size=1500000");
    assert_eq!(status, 200);
    assert_eq!(piece(&riley, &a.id, 0, &vec![b'a'; 1_000_000]).1, 1_000_000);
    let (status, _, b) = start(&riley, &riley_home, &format!("name=B.bin&size={}", left - 1_000_000 + 1));
    assert!(status == 403 && b.contains("doesn't fit"), "what is held in pieces counts: {status} {b}");
    let (status, _, b) = ask(port, "POST", &format!("/api/upload?root={riley_home}&dir=/&name=Filler.bin"), &riley, &vec![b'f'; (left - 1_400_000) as usize]);
    assert_eq!(status, 200, "{}", text(&b));
    let (status, have, b) = piece(&riley, &a.id, 1_000_000, &vec![b'a'; 500_000]);
    assert!(status == 403 && b.contains("doesn't fit"), "mid-way: {status} {b}");
    let riley_parts = parts.join(riley_home.trim_start_matches("home-"));
    assert_eq!(std::fs::metadata(riley_parts.join(&a.id)).unwrap().len(), 1_000_000, "nothing of the refused piece ({have})");
    assert_eq!(start(&riley, &riley_home, "name=A.bin&size=1500000").0, 403, "nor does it fit when asked again");
    assert_eq!(drop_it(&riley, &a.id), 200);
    let _ = ask(port, "POST", "/api/op", &[("Cookie", member), (CHANGE_HEADER, "riley-page"), ("Content-Type", "application/json")], format!(r#"{{"root":"{riley_home}","op":{{"Delete":{{"paths":["/Filler.bin"]}}}}}}"#).as_bytes());
    assert_eq!(ask(port, "POST", "/api/admin", &admin_json, br#"{"SetHomeQuota":{"mb":0}}"#).0, 200);

    // ── At most 20 unfinished each: the oldest goes ──
    let ids: Vec<String> = (0..21).map(|i| start(&riley, &riley_home, &format!("name=n{i}.bin&size=9&changed={i}")).1.id).collect();
    assert!(!riley_parts.join(&ids[0]).exists() && riley_parts.join(&ids[1]).exists() && riley_parts.join(&ids[20]).exists());
    for id in &ids[1..] {
        assert_eq!(drop_it(&riley, id), 200);
    }

    // ── Untouched for three days: removed (at the start of the server and every hour) ──
    let (_, old, _) = start(&riley, &riley_home, "name=Old.bin&size=9");
    let (_, fresh, _) = start(&riley, &riley_home, "name=Fresh.bin&size=9");
    let long_ago = SystemTime::now() - crate::upload_pieces::UNTOUCHED - Duration::from_secs(60);
    for f in [riley_parts.join(&old.id), riley_parts.join(format!("{}.json", old.id))] {
        std::fs::File::options().write(true).open(&f).unwrap().set_modified(long_ago).unwrap();
    }
    std::fs::write(riley_parts.join("stray.tmp"), b"left by a stop").unwrap();
    std::fs::File::options().write(true).open(riley_parts.join("stray.tmp")).unwrap().set_modified(long_ago).unwrap();
    assert!(crate::upload_pieces::clean(SystemTime::now()) >= 2);
    assert!(!riley_parts.join(&old.id).exists() && !riley_parts.join(format!("{}.json", old.id)).exists() && !riley_parts.join("stray.tmp").exists());
    assert!(riley_parts.join(&fresh.id).exists(), "a fresh one stays");
    assert_eq!(drop_it(&riley, &fresh.id), 200);

    // ── Files up to 32 MB still go in one request; nothing of the parts folder is ever a place ──
    let (status, _, _) = ask(port, "POST", &format!("/api/upload?root={admin_home}&dir=/&name=Whole.bin"), &admin, b"whole");
    assert_eq!(status, 200);
    assert!(crate::store::own_folders().contains(&crate::store::parts_dir()));
}

// ───────────────────────── an encrypted place ─────────────────────────

#[test]
fn an_upload_in_pieces_into_an_encrypted_place_is_encrypted_when_whole_and_nothing_readable_is_left() {
    use crate::accounts::{Accounts, Role};
    use crate::sealed::{self, Key, Keys};
    use crate::upload_pieces::{add, begin, cancel, end, Ask};
    let d = std::env::temp_dir().join(format!("fileflop-test-{}-pieces-sealed", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join("data")).unwrap();
    let d = d.canonicalize().unwrap();
    crate::store::TEST_ROOT.with(|r| *r.borrow_mut() = Some(d.join("data")));
    fileflop_shared::meta::set_own_io(fileflop_shared::meta::OwnIo { read: sealed::own_text_checked, write: |p, text| sealed::own_write(p, text.as_bytes()) });
    sealed::set_keys(Keys::of(Key::from_bytes([9u8; 32])));
    let mut a = Accounts::default();
    let alice = a.add_user("alice", "Alice", None, Role::Admin, None, &crate::store::homes_dir()).unwrap();
    std::fs::create_dir_all(&alice.home).unwrap();
    (a.encrypt_own, a.sealed_own) = (true, true);
    a.save().unwrap();
    a.sync_sealed_roots();
    let app = crate::http::App {
        accounts: crate::http::Lock::new(a),
        settings: crate::http::Lock::new(Default::default()),
        sessions: crate::http::Lock::new(Default::default()),
        pending: crate::http::Lock::new(Default::default()),
        found: Default::default(),
        hub: Default::default(),
        pads: Default::default(),
        web_dir: std::path::PathBuf::new(),
        public_url: "http://localhost:8080".into(),
        mail: Default::default(),
        search: Default::default(),
        convert: Default::default(),
        keys: Default::default(),
    };
    let home = alice.home.canonicalize().unwrap();
    let root = format!("home-{}", alice.id);
    let marker = b"READABLE-WORDS-OF-THE-FILM ";
    let film: Vec<u8> = marker.iter().copied().cycle().take(3_000_000).collect();
    let ask = |name: &str| Ask { root: root.clone(), dir: "/".into(), name: name.into(), size: film.len() as u64, changed: 7, ..Default::default() };
    // Switching off folder uploads also stops pieces of an upload already in progress.
    let folder = Ask { sub: "Trip".into(), ..ask("Stop.mov") };
    let stopped = begin(&app, &alice, folder).unwrap_or_else(|_| panic!("started"));
    app.settings.lock().unwrap().folder_uploads = false;
    let denied = add(&app, &alice, &stopped.id, 0, Some(1), &mut &film[..1]);
    assert_eq!(denied.err().map(|a| a.status_code().0), Some(403));
    app.settings.lock().unwrap().folder_uploads = true;
    cancel(&alice, &stopped.id).unwrap_or_else(|_| panic!("cancel"));

    let held = begin(&app, &alice, ask("Film.mov")).unwrap_or_else(|_| panic!("started"));
    let mut at = 0u64;
    for chunk in film.chunks(1_000_000) {
        at = add(&app, &alice, &held.id, at, Some(chunk.len() as u64), &mut &chunk[..]).unwrap_or_else(|_| panic!("a piece")).have;
    }
    assert_eq!(at, film.len() as u64);
    let parts = crate::store::parts_dir().join(&alice.id);
    let staged = parts.join(&held.id);
    for offset in ["0", "1000000", "2000000"] {
        let bytes = std::fs::read(staged.join(offset)).unwrap();
        assert!(bytes.starts_with(b"FFENC1"));
        assert!(!bytes.windows(marker.len()).any(|w| w == marker));
    }
    assert_eq!(begin(&app, &alice, ask("Film.mov")).unwrap_or_else(|_| panic!("resume")).have, at);
    let done = end(&app, &alice, &held.id, "page").unwrap_or_else(|a| panic!("finished: {}", a.status_code().0));
    assert_eq!(done.text, "Added \"Film.mov\"");
    let made = home.join("Film.mov.ffenc");
    assert!(std::fs::read(&made).unwrap().starts_with(b"FFENC1\n\0"), "encrypted on the disk");
    assert_eq!(sealed::read_any(&made, 1 << 30).unwrap_or_default(), film, "and opened whole");
    assert!(!home.join("Film.mov").exists());
    let readable = |dir: &Path| {
        let mut found = Vec::new();
        let mut stack = vec![dir.to_path_buf()];
        while let Some(d) = stack.pop() {
            for item in std::fs::read_dir(&d).into_iter().flatten().flatten() {
                let p = item.path();
                if p.is_dir() {
                    stack.push(p);
                } else if std::fs::read(&p).is_ok_and(|b| b.windows(marker.len()).any(|w| w == marker)) {
                    found.push(p);
                }
            }
        }
        found
    };
    assert_eq!(readable(&d), Vec::<std::path::PathBuf>::new(), "no readable copy anywhere");
    assert_eq!(std::fs::read_dir(&parts).map(|r| r.count()).unwrap_or(0), 0, "nothing left in the parts folder");

    // A finish asked again while one is putting the file in place waits, also past the time a piece is
    // taken over; then it gets the same answer, and the file is there once.
    let held = begin(&app, &alice, ask("Twice.mov")).unwrap_or_else(|_| panic!("started"));
    add(&app, &alice, &held.id, 0, None, &mut &film[..]).unwrap_or_else(|_| panic!("a piece"));
    {
        let busy = crate::upload_pieces::Turn::take(&format!("{}/{}", alice.id, held.id), true).unwrap_or_else(|_| panic!("a turn"));
        std::thread::sleep(crate::upload_pieces::STALLED + Duration::from_millis(200));
        assert_eq!(end(&app, &alice, &held.id, "page").map(|_| ()).map_err(|a| a.status_code().0), Err(503));
        drop(busy);
    }
    let mut meta = fileflop_shared::meta::Meta::default();
    meta.notes.insert("Film.mov".into(), "Private note".into());
    meta.save(&home).unwrap();
    let first = end(&app, &alice, &held.id, "page").unwrap_or_else(|_| panic!("finished"));
    let again = end(&app, &alice, &held.id, "page").unwrap_or_else(|_| panic!("asked again"));
    assert!(!first.meta.notes.is_empty());
    assert!(again.meta.notes.is_empty(), "retries must not replay old folder metadata");
    assert_eq!((first.text.as_str(), again.text.as_str()), ("Added \"Twice.mov\"", "Added \"Twice.mov\""));
    assert!(home.join("Twice.mov.ffenc").is_file() && !home.join("Twice (2).mov.ffenc").exists());

    // A receipt write failure still permits a retry without retaining folder metadata.
    let held = begin(&app, &alice, Ask { size: 1, ..ask("Fallback.mov") }).unwrap_or_else(|_| panic!("started"));
    add(&app, &alice, &held.id, 0, Some(1), &mut &film[..1]).unwrap_or_else(|_| panic!("a piece"));
    let receipts = crate::store::parts_dir().join(".completed");
    let backup = receipts.with_extension("bak");
    std::fs::rename(&receipts, &backup).unwrap();
    std::fs::write(&receipts, b"blocked").unwrap();
    let first = end(&app, &alice, &held.id, "").unwrap_or_else(|_| panic!("finish"));
    let again = end(&app, &alice, &held.id, "").unwrap_or_else(|_| panic!("retry"));
    assert_eq!(first.select, again.select);
    assert!(again.meta.notes.is_empty());
    std::fs::remove_file(&receipts).unwrap();
    std::fs::rename(backup, receipts).unwrap();

    // A temporary assembly failure keeps sealed pieces available for retry.
    let held = begin(&app, &alice, ask("Broken.mov")).unwrap_or_else(|_| panic!("started"));
    add(&app, &alice, &held.id, 0, None, &mut &film[..]).unwrap_or_else(|_| panic!("a piece"));
    std::fs::create_dir_all(parts.join(format!("{}.sealing", held.id))).unwrap();
    assert!(end(&app, &alice, &held.id, "page").is_err());
    assert!(parts.join(&held.id).is_dir());
    let _ = std::fs::remove_dir_all(parts.join(format!("{}.sealing", held.id)));
    assert!(end(&app, &alice, &held.id, "").is_ok());
    assert_eq!(readable(&d), Vec::<std::path::PathBuf>::new());

    // Identical metadata cannot join two different files. Reject wrong bytes before publication.
    use sha2::{Digest, Sha256};
    let mut good = ask("Check.mov");
    good.digest = format!("{:x}", Sha256::digest(&film));
    let mut other = good.clone();
    other.digest = "0".repeat(64);
    let held = begin(&app, &alice, good).unwrap_or_else(|_| panic!("good"));
    let bad = begin(&app, &alice, other).unwrap_or_else(|_| panic!("other"));
    assert_ne!(bad.id, held.id);
    for id in [&bad.id, &held.id] {
        add(&app, &alice, id, 0, None, &mut &film[..]).unwrap_or_else(|_| panic!("piece"));
    }
    assert_eq!(end(&app, &alice, &bad.id, "").err().unwrap().status_code().0, 422);
    assert!(!home.join("Check.mov.ffenc").exists());
    assert!(end(&app, &alice, &held.id, "").is_ok());

    // Cancelled: nothing readable left either.
    let held = begin(&app, &alice, ask("Gone.mov")).unwrap_or_else(|_| panic!("started"));
    add(&app, &alice, &held.id, 0, Some(1000), &mut &film[..1000]).unwrap_or_else(|_| panic!("a piece"));
    assert!(cancel(&alice, &held.id).is_ok());
    assert_eq!(readable(&d), Vec::<std::path::PathBuf>::new());

    crate::model::set_sealed_roots(sealed::owner(), Vec::new());
    crate::store::TEST_ROOT.with(|r| *r.borrow_mut() = None);
    let _ = std::fs::remove_dir_all(&d);
}
