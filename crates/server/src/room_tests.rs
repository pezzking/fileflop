//! Storage quotas through the whole server (from `the_server_lets_in_only_who_signed_in`, after the rights): the
//! quota for everyone's own files and its rule, a shared section's quota at every way in, a place too big to count
//! that lets uploads through until it is counted, and `/api/room`, also for a disk that doesn't answer.

use crate::tests::ask;
use fileflop_shared::api::{AdminView, Room, State, TextSave, CHANGE_HEADER};
use std::path::Path;
use std::time::{Duration, Instant};

pub(crate) fn quotas_hold(port: u16, root: &Path, home: &str, session: &str, member: &str) {
    let admin = [("Cookie", session), (CHANGE_HEADER, "admin-page"), ("Content-Type", "application/json")];
    let riley = [("Cookie", member), (CHANGE_HEADER, "riley-page"), ("Content-Type", "application/json")];
    let text = |b: &[u8]| String::from_utf8_lossy(b).to_string();
    let admin_op = |body: &str| {
        let (status, _, b) = ask(port, "POST", "/api/admin", &admin, body.as_bytes());
        (status, text(&b))
    };
    let view = || serde_json::from_slice::<AdminView>(&ask(port, "GET", "/api/admin", &[("Cookie", session)], b"").2).unwrap();
    let state = serde_json::from_slice::<State>(&ask(port, "GET", "/api/state", &[("Cookie", member)], b"").2).unwrap();
    let riley_home = state.roots.iter().find(|r| r.kind == fileflop_shared::api::RootKind::Home).unwrap().id.clone();
    let riley_id = riley_home.trim_start_matches("home-").to_string();
    let room = |cookie: &str, place: &str| {
        let (status, _, b) = ask(port, "GET", &format!("/api/room?root={place}"), &[("Cookie", cookie)], b"");
        assert_eq!(status, 200, "{}", text(&b));
        serde_json::from_slice::<Room>(&b).unwrap()
    };
    let upload = |who: &[(&str, &str)], place: &str, name: &str, n: usize| {
        let (status, _, b) = ask(port, "POST", &format!("/api/upload?root={place}&dir=/&name={name}"), who, &vec![b'q'; n]);
        (status, text(&b))
    };
    let op = |who: &[(&str, &str)], place: &str, op: &str| {
        let (status, _, b) = ask(port, "POST", "/api/op", who, format!(r#"{{"root":"{place}","op":{op}}}"#).as_bytes());
        (status, text(&b))
    };
    let refused = |what: &str, (status, body): (u16, String), words: &str| assert!(status == 403 && body.contains(words), "{what}: {status} {body}");
    let works = |what: &str, (status, body): (u16, String)| assert_eq!(status, 200, "{what}: {body}");

    // Only admins set them, and never past the most there is.
    for op in [r#"{"SetHomeQuota":{"mb":5}}"#, r#"{"SetSectionQuota":{"id":"x","mb":5}}"#] {
        assert_eq!(ask(port, "POST", "/api/admin", &riley, op.as_bytes()).0, 403, "{op}");
    }
    assert_eq!(admin_op(r#"{"SetHomeQuota":{"mb":1000000001}}"#).0, 400);

    // ── The quota for everyone's own files ──
    // Riley has no quota of their own or of a group: the one for everyone counts.
    assert_eq!(room(member, &riley_home).limit, None, "none yet");
    works("set", admin_op(r#"{"SetHomeQuota":{"mb":1}}"#));
    assert_eq!(view().home_quota_mb, 1);
    let r = room(member, &riley_home);
    assert!(r.limit == Some(1_000_000) && r.used.is_some() && r.whose.is_empty(), "{r:?}");
    refused("over everyone's quota", upload(&riley, &riley_home, "big.bin", 1_200_000), "That doesn't fit. Your files may hold 1.0 MB");
    // A quota of their own comes first, even a bigger one.
    let set = |id: &str, rights: &str| admin_op(&format!(r#"{{"SetRights":{{"id":"{id}","group":false,"rights":{rights}}}}}"#)).0;
    assert_eq!(set(&riley_id, r#"{"space_mb":3}"#), 200);
    works("their own quota counts", upload(&riley, &riley_home, "big.bin", 1_200_000));
    assert_eq!(room(member, &riley_home).limit, Some(3_000_000));
    assert_eq!(set(&riley_id, "{}"), 200);
    // Admins have none.
    assert_eq!(room(session, home).limit, None);
    works("an admin", upload(&admin, home, "admin-big.bin", 1_500_000));
    // A pasted picture goes into the person's own files: the quota holds there too.
    let (status, _, b) = ask(port, "POST", &format!("/api/upload?root={riley_home}&dir=/&name=pasted.png&into=scratchpad"), &riley, &vec![b'p'; 600_000]);
    assert!(status == 403 && text(&b).contains("doesn't fit"), "a pasted picture: {status} {}", text(&b));
    works("off again", admin_op(r#"{"SetHomeQuota":{"mb":0}}"#));
    assert_eq!(room(member, &riley_home).limit, None);
    let _ = op(&riley, &riley_home, r#"{"Delete":{"paths":["/big.bin"]}}"#);

    // ── A shared section's quota ──
    let folder = root.join("quota-section");
    std::fs::create_dir_all(&folder).unwrap();
    let real = folder.canonicalize().unwrap();
    // (Its disk never answers: /api/room goes on without it.)
    crate::room::tests::disk_away(&real);
    works("add", admin_op(&format!(r#"{{"AddSection":{{"name":"Quota","folder":"{}","writable":true,"everyone":true,"groups":[]}}}}"#, folder.display())));
    let sid = view().sections.iter().find(|s| s.name == "Quota").unwrap().id.clone();
    let t = Instant::now();
    let r = room(member, &sid);
    assert!(t.elapsed() < Duration::from_secs(4), "a disk that is away holds nobody: {:?}", t.elapsed());
    assert_eq!((r.limit, r.disk), (None, None));
    works("its quota", admin_op(&format!(r#"{{"SetSectionQuota":{{"id":"{sid}","mb":1}}}}"#)));
    assert_eq!(view().sections.iter().find(|s| s.id == sid).unwrap().quota_mb, 1);
    let log = std::fs::read_dir(root.join("data/log")).unwrap().flatten().map(|e| std::fs::read_to_string(e.path()).unwrap_or_default()).collect::<String>();
    assert!(log.contains("Set a shared section's storage quota to 1.0 MB"), "the activity log says it");
    refused("an upload", upload(&riley, &sid, "big.bin", 1_200_000), "That doesn't fit. \"Quota\" may hold 1.0 MB, and");
    works("what fits", upload(&riley, &sid, "part.bin", 600_000));
    let r = room(member, &sid);
    // (Fileflop's own notes of the place count too: a little more than the file.)
    assert!(r.limit == Some(1_000_000) && r.used.is_some_and(|n| (600_000..620_000).contains(&n)) && r.whose == "Quota", "{r:?}");
    std::fs::create_dir_all(real.join("Inside")).unwrap();
    refused("a copy", op(&riley, &sid, r#"{"Copy":{"paths":["/part.bin"],"target":"/Inside"}}"#), "doesn't fit");
    refused("a duplicate", op(&riley, &sid, r#"{"Duplicate":{"paths":["/part.bin"]}}"#), "doesn't fit");
    refused("a zip", op(&riley, &sid, r#"{"Zip":{"paths":["/part.bin"],"name":"again"}}"#), "doesn't fit");
    // Sent from riley's own files into it.
    works("riley's file", upload(&riley, &riley_home, "send.bin", 500_000));
    refused("sent to it", op(&riley, &riley_home, &format!(r#"{{"SendTo":{{"paths":["/send.bin"],"to":"{sid}"}}}}"#)), "\"Quota\" may hold");
    // Unzipped: what comes out counts, not the zip.
    let zip = real.join("packed.zip");
    {
        let mut w = zip::ZipWriter::new(std::fs::File::create(&zip).unwrap());
        w.start_file("inside.txt", zip::write::SimpleFileOptions::default()).unwrap();
        std::io::Write::write_all(&mut w, &vec![b'z'; 900_000]).unwrap();
        w.finish().unwrap();
    }
    refused("unzipped", op(&riley, &sid, r#"{"Unzip":{"path":"/packed.zip"}}"#), "doesn't fit");
    assert!(!real.join("packed").exists());
    // The text editor and the editors.
    std::fs::write(real.join("note.txt"), b"short").unwrap();
    let (_, _, b) = ask(port, "GET", &format!("/api/text/open?root={sid}&path=/note.txt"), &[("Cookie", member)], b"");
    let stamp = serde_json::from_slice::<serde_json::Value>(&b).unwrap()["stamp"].as_str().unwrap_or_default().to_string();
    let save = TextSave { root: sid.clone(), path: "/note.txt".into(), text: "x".repeat(600_000), stamp, overwrite: false };
    let (status, _, b) = ask(port, "POST", "/api/text/save", &riley, serde_json::to_string(&save).unwrap().as_bytes());
    refused("the text editor", (status, text(&b)), "doesn't fit");
    let (status, _, b) = ask(port, "POST", &format!("/api/edit/save?editor=samplecraft&root={sid}&dir=/&name=Big.txt&how=new"), &riley, &vec![b'e'; 600_000]);
    assert!(status == 403 && text(&b).contains("doesn't fit"), "an editor: {status} {}", text(&b));
    // A pad saved as a file.
    let (_, _, b) = ask(port, "POST", "/api/pad/new", &riley, serde_json::json!({"title": "Long", "text": "w".repeat(600_000)}).to_string().as_bytes());
    let pad = serde_json::from_slice::<serde_json::Value>(&b).unwrap()["id"].as_str().unwrap_or_default().to_string();
    assert!(!pad.is_empty(), "{}", text(&b));
    let (status, _, b) = ask(port, "POST", "/api/pad/to-file", &riley, serde_json::json!({"pad": pad, "root": sid, "path": "/", "name": "Long.txt"}).to_string().as_bytes());
    refused("a pad as a file", (status, text(&b)), "doesn't fit");
    // A program with a key, and an agent at /mcp, are refused the same.
    let (status, _, b) = ask(port, "POST", "/api/keys", &riley, br#"{"Make":{"name":"Quota test","change":true,"last_day":""}}"#);
    assert_eq!(status, 200, "{}", text(&b));
    let key = format!("Bearer {}", serde_json::from_slice::<serde_json::Value>(&b).unwrap()["made"].as_str().unwrap());
    let by_key = [("Authorization", key.as_str()), (CHANGE_HEADER, "1")];
    refused("with a key", upload(&by_key, &sid, "key.bin", 600_000), "doesn't fit");
    let call = serde_json::json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "create_file", "arguments": {"path": "/agent.md", "text": "a".repeat(600_000), "place": sid}}});
    let (status, _, b) = ask(port, "POST", "/mcp", &[("Authorization", key.as_str()), ("Content-Type", "application/json"), ("MCP-Protocol-Version", "2025-11-25")], call.to_string().as_bytes());
    let v: serde_json::Value = serde_json::from_slice(&b).unwrap_or_default();
    assert!(status == 200 && v["result"]["isError"] == true && v.to_string().contains("doesn't fit"), "an agent: {status} {v}");
    assert!(!real.join("agent.md").exists() && !real.join("key.bin").exists());
    // The trash counts: what is in it stays counted, so putting it back is let through.
    works("to the trash", op(&riley, &sid, r#"{"Trash":{"paths":["/part.bin"]}}"#));
    refused("the trash counts", upload(&riley, &sid, "more.bin", 600_000), "doesn't fit");
    let meta: fileflop_shared::meta::Meta = serde_json::from_slice(&ask(port, "GET", &format!("/api/meta?root={sid}"), &[("Cookie", session)], b"").2).unwrap();
    works("put back", op(&admin, &sid, &format!(r#"{{"Restore":{{"id":"{}"}}}}"#, meta.trash[0].id)));
    // Deleted for good: room again.
    works("deleted", op(&admin, &sid, r#"{"Delete":{"paths":["/part.bin","/packed.zip"]}}"#));
    works("room again", upload(&riley, &sid, "again.bin", 600_000));

    // ── A place too big to count on a request ──
    // Not counted yet: nothing is refused for the quota, and the page is told so.
    // (A small place is counted on the request; held, it is one that is too big, and never counted before.)
    crate::room::tests::hold(&real);
    crate::room::tests::forget(&real);
    let r = room(member, &sid);
    assert_eq!((r.limit, r.used), (Some(1_000_000), None), "not counted yet");
    works("let through while not counted", upload(&riley, &sid, "while.bin", 600_000));
    crate::room::tests::release(&real);
    let mut counted = None;
    for _ in 0..200 {
        counted = room(member, &sid).used;
        if counted.is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    assert!(counted.is_some_and(|n| n >= 1_200_000), "counted in the background: {counted:?}");
    refused("counted, it holds", upload(&riley, &sid, "after.bin", 10), "doesn't fit");
    works("no quota", admin_op(&format!(r#"{{"SetSectionQuota":{{"id":"{sid}","mb":0}}}}"#)));
    works("anything again", upload(&riley, &sid, "after.bin", 10));
    // Somebody else's place, or none: refused as every place is.
    assert_eq!(ask(port, "GET", &format!("/api/room?root={home}"), &[("Cookie", member)], b"").0, 404);
    assert_eq!(ask(port, "GET", &format!("/api/room?root={sid}"), &[], b"").0, 401);
    assert_eq!(admin_op(&format!(r#"{{"RemovePlace":{{"id":"{sid}","section":true}}}}"#)).0, 200);
}

#[cfg(test)]
mod tests {
    use crate::accounts::{Accounts, Role, Section};
    use crate::env::{apply, Env};

    /// Accounts and sections kept before quotas still load, with none; the default quota's rule.
    #[test]
    fn kept_before_quotas_still_loads_and_the_default_quota_has_its_rule() {
        let s: Section = serde_json::from_str(r#"{"id":"s1","name":"Team","folder":"/srv/team","writable":true}"#).unwrap();
        assert_eq!(s.quota_mb, 0);
        let a: Accounts = serde_json::from_str(r#"{"users":[],"sections":[],"mounts":[]}"#).unwrap();
        assert_eq!(a.home_quota_mb, 0);

        let mut a = Accounts::default();
        let d = crate::tests::scratch("quota-rule");
        let boss = a.add_user("boss", "", None, Role::Admin, None, &d).unwrap();
        let sam = a.add_user("sam", "", None, Role::Member, None, &d).unwrap();
        let kim = a.add_user("kim", "", None, Role::Member, None, &d).unwrap();
        assert_eq!(a.space_of(&sam.id), 0, "no quota anywhere");
        a.home_quota_mb = 500;
        assert_eq!((a.space_of(&sam.id), a.space_of(&boss.id)), (500, 0), "everyone's, but not an admin's");
        // A group's quota comes first; a person's own too, the smallest of them.
        let g = a.add_group("Small").unwrap();
        a.groups[0].members = vec![kim.id.clone()];
        a.groups[0].rights.space_mb = 2000;
        assert_eq!(a.space_of(&kim.id), 2000);
        a.users.iter_mut().find(|u| u.id == kim.id).unwrap().rights.space_mb = 100;
        assert_eq!(a.space_of(&kim.id), 100);
        let _ = g;
    }

    /// `FILEFLOP_HOME_QUOTA_MB` and `FILEFLOP_SECTION_<n>_QUOTA_MB`: taken, locked on the page, and the file's own
    /// value kept on the disk; a wrong value is said and changes nothing.
    #[test]
    fn quotas_from_the_environment() {
        let mut a = Accounts { home_quota_mb: 7, ..Default::default() };
        let r = apply(&mut a, &Env::of(&[(fileflop_shared::env::HOME_QUOTA_MB, "50000"), ("FILEFLOP_SECTION_1_NAME", "Team"), ("FILEFLOP_SECTION_1_QUOTA_MB", "2000")]));
        assert_eq!(a.home_quota_mb, 50_000, "{:?}", r.lines);
        assert!(a.env.view().locked(fileflop_shared::env::HOME_QUOTA_MB));
        assert!(crate::env::not_set_by_it(&a, fileflop_shared::env::HOME_QUOTA_MB).is_err());
        assert_eq!(a.sections.iter().find(|s| s.name == "Team").map(|s| s.quota_mb), Some(2000));
        assert_eq!(crate::env::for_disk(&a).home_quota_mb, 7, "the file keeps its own");
        let mut b = Accounts { home_quota_mb: 7, ..Default::default() };
        let r = apply(&mut b, &Env::of(&[(fileflop_shared::env::HOME_QUOTA_MB, "lots"), ("FILEFLOP_SECTION_1_NAME", "Team"), ("FILEFLOP_SECTION_1_QUOTA_MB", "-1")]));
        let said = r.lines.join(" ");
        assert_eq!(b.home_quota_mb, 7);
        assert!(said.contains("FILEFLOP_HOME_QUOTA_MB is a whole number of MB") && said.contains("FILEFLOP_SECTION_1_QUOTA_MB is a whole number"), "{said}");
        assert!(b.sections.is_empty(), "a section with a wrong value isn't made");
    }
}
