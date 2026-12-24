//! What takes the room on the server's own disk (plan 047), for the control panel's Overview: by kind of file,
//! by person and by place. Counting walks folders, so it never runs when the page asks: one thread counts some
//! seconds after the start, again every six hours and when an admin presses "Count again", and keeps the answer
//! in memory with its time.
//!
//!   GET  /api/admin/usage          the last answer (`Usage`), admins and maintainers
//!   POST /api/admin/usage/count    wakes the thread; the answer as it stands (admins and maintainers, `X-Fileflop` as always)
//!
//! Neither is open to keys (not in `keys::may_reach`).
//!
//! What is walked: people's own files in Fileflop's own storage or in a mounted folder of this computer, with their
//! trash, and every shared section with its trash. External storage is not (FTP, S3, SMB, and network folders,
//! also a person's files kept in one). As `ops::folder_size`: links are never followed, a file with several hard
//! links counts once, Fileflop's own folder is left out (its trash is counted on its own). Each place stops after
//! `MOST_NAMES` names or `PLACE_TIME`; then the answer says `cut` and the page says "more than". Encrypted files
//! count as they are on the disk, their kind from the name. Only sums leave: never a file's name or path.

use crate::accounts::{Accounts, MountKind};
use crate::http::{json, problem, respond, App};
use fileflop_shared::api::{Usage, UsageKind, UsageKindPart, UsagePart};
use fileflop_shared::model::{is_own, OWN_DIR};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// How many names one place's walk looks at, and for how long, before it stops.
pub const MOST_NAMES: usize = 2_000_000;
pub const PLACE_TIME: Duration = Duration::from_secs(10 * 60);
/// The first count after the start, and the ones after it.
const FIRST_AFTER: Duration = Duration::from_secs(20);
const EVERY: Duration = Duration::from_secs(6 * 60 * 60);

/// The one counter of this server (one server runs in a process).
static COUNTER: Counter = Counter { kept: Mutex::new(Kept { last: None, counting: false, wanted: false }), wake: Condvar::new() };

struct Counter {
    kept: Mutex<Kept>,
    wake: Condvar,
}

struct Kept {
    /// The last answer and when it was made.
    last: Option<(Usage, Instant)>,
    counting: bool,
    /// An admin asked for a count.
    wanted: bool,
}

fn kept() -> std::sync::MutexGuard<'static, Kept> {
    COUNTER.kept.lock().unwrap_or_else(|e| e.into_inner())
}

/// The answer as it stands now.
pub fn now() -> Usage {
    let k = kept();
    let mut u = k.last.as_ref().map(|(u, at)| Usage { ago: Some(at.elapsed().as_secs()), ..u.clone() }).unwrap_or_default();
    u.counting = k.counting || k.wanted;
    u
}

/// The two routes (`admin/usage`, `admin/usage/count`).
pub fn route(req: tiny_http::Request, user: &crate::accounts::User, post: bool) {
    if !user.is_admin() {
        return respond(req, problem(403, "Only admins and maintainers can do that."));
    }
    if post {
        let mut k = kept();
        if !k.counting {
            k.wanted = true;
            COUNTER.wake.notify_all();
        }
    }
    respond(req, json(&now()))
}

/// Starts the counting thread. `data`: the data folder (worked out on the starting thread), whose disk is told.
pub fn start(app: Arc<App>, data: PathBuf) {
    std::thread::spawn(move || {
        let mut due = Instant::now() + FIRST_AFTER;
        loop {
            {
                let mut k = kept();
                loop {
                    let at = Instant::now();
                    if k.wanted || at >= due {
                        break;
                    }
                    k = COUNTER.wake.wait_timeout(k, due - at).unwrap_or_else(|e| e.into_inner()).0;
                }
                k.wanted = false;
                k.counting = true;
            }
            let places = {
                let a = app.accounts.lock().unwrap();
                places_of(&a)
            };
            let mut u = count(&places, MOST_NAMES, PLACE_TIME);
            u.disk = crate::store::disk_of(&data);
            {
                let mut k = kept();
                k.last = Some((u, Instant::now()));
                k.counting = false;
            }
            due = Instant::now() + EVERY;
        }
    });
}

/// One place to walk, and whose it is.
#[derive(Clone, Debug)]
pub struct Place {
    pub whose: Whose,
    pub folder: PathBuf,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Whose {
    /// A person's own files: their id, and the name shown for them.
    Person(String, String),
    Section(String),
}

/// The places on this server's own disk: people's own files (not in a network folder or remote storage) and the
/// shared sections. Read under the accounts' lock, walked after it.
pub fn places_of(a: &Accounts) -> Vec<Place> {
    let mut out: Vec<Place> = Vec::new();
    // (Someone waiting for approval has no folder yet.)
    for u in a.users.iter().filter(|u| !u.waiting) {
        let mount = u.home_in.as_ref().map(|h| h.mount.as_str()).unwrap_or("");
        let here = mount.is_empty() || a.mounts.iter().any(|m| m.id == mount && m.kind == MountKind::Folder);
        if !here || u.home.as_os_str().is_empty() || out.iter().any(|p| p.folder == u.home) {
            continue;
        }
        let name = if u.display.trim().is_empty() { u.name.clone() } else { u.display.clone() };
        out.push(Place { whose: Whose::Person(u.id.clone(), name), folder: u.home.clone() });
    }
    for s in &a.sections {
        out.push(Place { whose: Whose::Section(s.name.clone()), folder: s.folder.clone() });
    }
    out
}

#[derive(Clone, Copy, Default)]
struct Sum {
    bytes: u64,
    files: u64,
}

impl Sum {
    fn add(&mut self, bytes: u64) {
        self.bytes += bytes;
        self.files += 1;
    }
}

/// What one walk may still look at.
struct Budget {
    names: usize,
    until: Instant,
}

/// Counts the files under `top` into `out` and `kinds`; false when the budget ran out first.
fn walk(top: &Path, budget: &mut Budget, seen: &mut HashSet<(u64, u64)>, kinds: &mut BTreeMap<UsageKind, Sum>, out: &mut Sum) -> bool {
    #[cfg(unix)]
    use std::os::unix::fs::MetadataExt;
    let mut stack = vec![top.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for item in rd.flatten() {
            if budget.names == 0 || Instant::now() >= budget.until {
                return false;
            }
            budget.names -= 1;
            let name = item.file_name();
            let name = name.to_string_lossy();
            if is_own(&name) {
                continue;
            }
            let Ok(md) = std::fs::symlink_metadata(item.path()) else { continue };
            if md.is_dir() {
                stack.push(item.path());
            } else if md.is_file() {
                #[cfg(unix)]
                if md.nlink() > 1 && !seen.insert((md.dev(), md.ino())) {
                    continue;
                }
                #[cfg(not(unix))]
                let _ = &seen;
                out.add(md.len());
                kinds.entry(UsageKind::of_name(&name)).or_default().add(md.len());
            }
            // Links, and what is neither a file nor a folder, are not counted.
        }
    }
    true
}

/// Counts `places`, each within `names` names and `time`. The disk and the times are filled in by the caller.
pub fn count(places: &[Place], names: usize, time: Duration) -> Usage {
    let mut seen = HashSet::new();
    let mut kinds: BTreeMap<UsageKind, Sum> = BTreeMap::new();
    // (By id: two people may be shown by one name.)
    let mut people: BTreeMap<String, (String, Sum)> = BTreeMap::new();
    let mut sections: Vec<UsagePart> = Vec::new();
    let (mut homes, mut trash, mut cut) = (0u64, 0u64, false);
    for p in places {
        let mut budget = Budget { names, until: Instant::now() + time };
        let (mut files, mut thrown) = (Sum::default(), Sum::default());
        let mut whole = walk(&p.folder, &mut budget, &mut seen, &mut kinds, &mut files);
        for bin in ["trash", "trash-going"] {
            whole = whole && walk(&p.folder.join(OWN_DIR).join(bin), &mut budget, &mut seen, &mut kinds, &mut thrown);
        }
        cut |= !whole;
        trash += thrown.bytes;
        match &p.whose {
            Whose::Person(id, name) => {
                homes += files.bytes;
                let (_, s) = people.entry(id.clone()).or_insert_with(|| (name.clone(), Sum::default()));
                s.bytes += files.bytes + thrown.bytes;
                s.files += files.files + thrown.files;
            }
            Whose::Section(name) => sections.push(UsagePart { name: name.clone(), bytes: files.bytes, files: files.files }),
        }
    }
    let mut people: Vec<UsagePart> = people.into_values().map(|(name, s)| UsagePart { name, bytes: s.bytes, files: s.files }).collect();
    people.sort_by(|a, b| b.bytes.cmp(&a.bytes).then(a.name.cmp(&b.name)));
    sections.sort_by(|a, b| b.bytes.cmp(&a.bytes).then(a.name.cmp(&b.name)));
    let mut kinds: Vec<UsageKindPart> = kinds.into_iter().filter(|(_, s)| s.files > 0).map(|(kind, s)| UsageKindPart { kind, bytes: s.bytes, files: s.files }).collect();
    kinds.sort_by(|a, b| b.bytes.cmp(&a.bytes).then(a.kind.cmp(&b.kind)));
    Usage { ago: None, counting: false, cut, kinds, people, homes, sections, trash, disk: None }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::tests::{ask, scratch};
    use fileflop_shared::api::CHANGE_HEADER;

    fn put(path: &Path, n: usize) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, vec![b'x'; n]).unwrap();
    }

    fn person(name: &str, folder: &Path) -> Place {
        Place { whose: Whose::Person(name.to_lowercase(), name.into()), folder: folder.to_path_buf() }
    }

    #[test]
    fn a_made_up_tree_is_counted_by_kind_person_and_place() {
        let d = scratch("usage-tree");
        let (alice, bob, team) = (d.join("homes/alice"), d.join("homes/bob"), d.join("team"));
        put(&alice.join("Report.docx"), 1000);
        put(&alice.join("Photos/2026/beach.jpg"), 5000);
        put(&alice.join("Photos/raw.heic"), 2000);
        put(&alice.join("notes.md"), 10);
        put(&alice.join("Budget.xlsx.ffenc"), 300); // Encrypted: as on the disk, its kind from the name.
        // The trash: counted for the person and as trash, not as their files. Fileflop's own other files are not.
        put(&alice.join(".fileflop/trash/t1/old.mp4"), 7000);
        put(&alice.join(".fileflop/trash-going/t2/gone.zip"), 400);
        put(&alice.join(".fileflop/notes.json"), 99_999);
        put(&alice.join("Sub/.fileflop/notes.json"), 99_999);
        put(&bob.join("song.mp3"), 3000);
        put(&team.join("Plan.pdf"), 800);
        put(&team.join("deck.pptx"), 600);
        put(&team.join("tool.exe"), 50);
        put(&team.join(".fileflop/trash/t3/x.txt"), 20);
        let places = [person("Alice Example", &alice), person("bob", &bob), Place { whose: Whose::Section("Team".into()), folder: team.clone() }];
        let u = count(&places, MOST_NAMES, PLACE_TIME);
        assert!(!u.cut);
        let kind = |k: UsageKind| u.kinds.iter().find(|p| p.kind == k).map(|p| (p.bytes, p.files));
        assert_eq!(kind(UsageKind::Pictures), Some((7000, 2)));
        assert_eq!(kind(UsageKind::Video), Some((7000, 1)), "the trash too");
        assert_eq!(kind(UsageKind::Documents), Some((1000, 1)));
        assert_eq!(kind(UsageKind::Spreadsheets), Some((300, 1)), "an encrypted file by its name");
        assert_eq!(kind(UsageKind::Text), Some((30, 2)));
        assert_eq!(kind(UsageKind::Other), Some((50, 1)));
        assert_eq!(kind(UsageKind::Archives), Some((400, 1)));
        assert_eq!(kind(UsageKind::Pdfs), Some((800, 1)));
        assert_eq!(kind(UsageKind::Slides), Some((600, 1)));
        assert_eq!(kind(UsageKind::Audio), Some((3000, 1)));
        assert_eq!(u.kinds[0].kind, UsageKind::Pictures, "biggest first (pictures before video by their name at a tie)");
        let all: u64 = u.kinds.iter().map(|k| k.bytes).sum();
        assert_eq!(all, 8310 + 7400 + 3000 + 1450 + 20);
        // By person: own files and trash; by place: files apart from the trash.
        assert_eq!(u.people.iter().map(|p| (p.name.as_str(), p.bytes)).collect::<Vec<_>>(), vec![("Alice Example", 8310 + 7400), ("bob", 3000)]);
        assert_eq!((u.homes, u.trash), (8310 + 3000, 7400 + 20));
        assert_eq!(u.sections.iter().map(|s| (s.name.as_str(), s.bytes, s.files)).collect::<Vec<_>>(), vec![("Team", 1450, 3)]);
        assert_eq!(u.homes + u.trash + u.sections[0].bytes, all, "the three charts hold the same");
        // Two people shown by one name stay two.
        let twins = [Place { whose: Whose::Person("a1".into(), "Sam".into()), folder: bob.clone() }, Place { whose: Whose::Person("a2".into(), "Sam".into()), folder: team.clone() }];
        assert_eq!(count(&twins, MOST_NAMES, PLACE_TIME).people.len(), 2);
        // Only sums: no name of a file or folder in the answer.
        let text = serde_json::to_string(&u).unwrap();
        for word in ["Report", "beach", "Photos", "alice", "/", "notes", "trash-going"] {
            assert!(!text.contains(word), "{word} in {text}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn links_are_not_followed_and_hard_links_count_once() {
        let d = scratch("usage-links");
        let (home, outside) = (d.join("home"), d.join("outside"));
        put(&outside.join("big.iso"), 9000);
        put(&home.join("a.txt"), 100);
        std::os::unix::fs::symlink(&outside, home.join("way-out")).unwrap();
        std::os::unix::fs::symlink(outside.join("big.iso"), home.join("big.iso")).unwrap();
        std::fs::hard_link(home.join("a.txt"), home.join("b.txt")).unwrap();
        let u = count(&[person("alice", &home)], MOST_NAMES, PLACE_TIME);
        assert_eq!((u.homes, u.people[0].files), (100, 1));
        assert!(u.kinds.iter().all(|k| k.kind != UsageKind::Archives));
    }

    #[test]
    fn a_place_too_big_is_cut_and_said() {
        let d = scratch("usage-limits");
        for i in 0..30 {
            put(&d.join(format!("big/f{i}.txt")), 10);
        }
        put(&d.join("small/one.txt"), 10);
        let places = [person("alice", &d.join("big")), person("bob", &d.join("small"))];
        let u = count(&places, 20, PLACE_TIME);
        assert!(u.cut, "more names than looked at");
        assert!(u.people.iter().find(|p| p.name == "alice").unwrap().files < 30);
        assert_eq!(u.people.iter().find(|p| p.name == "bob").unwrap().bytes, 10, "each place has its own limit");
        assert!(count(&places, 20, Duration::ZERO).cut, "and a time");
        assert!(!count(&places, 100, PLACE_TIME).cut);
        // Nothing at all: no parts, not cut.
        let empty = count(&[person("carol", &d.join("not-there"))], 10, PLACE_TIME);
        assert!(!empty.cut && empty.kinds.is_empty() && empty.homes == 0);
    }

    #[test]
    fn only_folders_of_this_computer_are_walked() {
        use crate::accounts::{Mount, Section};
        use crate::homes::HomeIn;
        let mut a = Accounts::default();
        let user = |name: &str, display: &str, mount: Option<&str>| {
            let mut u: crate::accounts::User = serde_json::from_value(serde_json::json!({"id": name, "name": name, "display": display, "role": "Member", "home": format!("/srv/homes/{name}")})).unwrap();
            u.home_in = mount.map(|m| HomeIn { mount: m.into(), path: name.into(), by_hand: true });
            u
        };
        a.users = vec![user("alice", "Alice Example", None), user("bob", "", Some("local")), user("carol", "", Some("nfs")), user("dave", "", Some(""))];
        let mount = |id: &str, kind: MountKind| -> Mount { serde_json::from_value(serde_json::json!({"id": id, "name": id, "kind": kind, "folder": "/mnt/x", "writable": true, "everyone": true})).unwrap() };
        a.mounts = vec![mount("local", MountKind::Folder), mount("nfs", MountKind::Nfs)];
        a.sections = vec![serde_json::from_value::<Section>(serde_json::json!({"id": "s1", "name": "Team", "folder": "/srv/team", "writable": true})).unwrap()];
        let p = places_of(&a);
        let whose: Vec<Whose> = p.iter().map(|p| p.whose.clone()).collect();
        let p = |id: &str, name: &str| Whose::Person(id.into(), name.into());
        assert_eq!(whose, vec![p("alice", "Alice Example"), p("bob", "bob"), p("dave", "dave"), Whose::Section("Team".into())]);
    }

    /// From the whole-server test: admins and maintainers see the same totals and can count again.
    pub(crate) fn usage_holds(port: u16, session: &str, member: &str) {
        let admin = [("Cookie", session), (CHANGE_HEADER, "admin-page"), ("Content-Type", "application/json")];
        let riley = [("Cookie", member), (CHANGE_HEADER, "riley-page"), ("Content-Type", "application/json")];
        assert_eq!(ask(port, "GET", "/api/admin/usage", &[("Cookie", member)], b"").0, 403);
        assert_eq!(ask(port, "POST", "/api/admin/usage/count", &riley, b"").0, 403);
        assert_eq!(ask(port, "GET", "/api/admin/usage", &[], b"").0, 401);
        assert_eq!(ask(port, "POST", "/api/admin/usage/count", &[("Cookie", session)], b"").0, 403, "without the header");
        // An admin's key is refused too.
        let (status, _, b) = ask(port, "POST", "/api/keys", &admin, br#"{"Make":{"name":"Usage test","change":true,"last_day":""}}"#);
        assert_eq!(status, 200, "{}", String::from_utf8_lossy(&b));
        let key = format!("Bearer {}", serde_json::from_slice::<serde_json::Value>(&b).unwrap()["made"].as_str().unwrap());
        assert_eq!(ask(port, "GET", "/api/admin/usage", &[("Authorization", key.as_str())], b"").0, 403);
        assert_eq!(ask(port, "POST", "/api/admin/usage/count", &[("Authorization", key.as_str()), (CHANGE_HEADER, "1")], b"").0, 403);
        // Include a section Riley cannot browse. Its totals must still appear in the overview.
        use fileflop_shared::api::{AdminOp, AdminView};
        let edit = |op: AdminOp| {
            let (status, _, body) = ask(port, "POST", "/api/admin", &admin, &serde_json::to_vec(&op).unwrap());
            assert_eq!(status, 200, "{}", String::from_utf8_lossy(&body));
            serde_json::from_slice::<AdminView>(&body).unwrap()
        };
        let view = edit(AdminOp::AddSection { name: "Private metrics".into(), folder: String::new(), writable: true, everyone: false, groups: vec![] });
        let section = view.sections.iter().find(|s| s.name == "Private metrics").unwrap();
        let id = view.users.iter().find(|u| u.name == "riley").unwrap().id.clone();
        let role = |maintainer| AdminOp::SetRole { id: id.clone(), admin: false, maintainer };
        let upload = format!("/api/upload?root={}&dir=/&name=private.txt", section.id);
        assert_eq!(ask(port, "POST", &upload, &admin, b"private").0, 200);

        // Count again: told at once that it counts, then the answer.
        let (status, _, b) = ask(port, "POST", "/api/admin/usage/count", &admin, b"");
        assert_eq!(status, 200);
        assert!(serde_json::from_slice::<Usage>(&b).unwrap().counting);
        let t = Instant::now();
        let u = loop {
            let u: Usage = serde_json::from_slice(&ask(port, "GET", "/api/admin/usage", &[("Cookie", session)], b"").2).unwrap();
            if u.ago.is_some() && !u.counting {
                break u;
            }
            assert!(t.elapsed() < Duration::from_secs(30), "counted in time");
            std::thread::sleep(Duration::from_millis(50));
        };
        assert!(u.homes > 0 && !u.people.is_empty() && !u.kinds.is_empty(), "{u:?}");
        assert!(u.ago.unwrap() < 30);
        assert!(u.sections.iter().any(|s| s.name == section.name && s.bytes == 7));

        edit(role(true));
        let (status, _, body) = ask(port, "GET", "/api/admin/usage", &riley, b"");
        assert_eq!(status, 200);
        let metrics: Usage = serde_json::from_slice(&body).unwrap();
        assert_eq!(metrics, Usage { ago: metrics.ago, ..u });
        assert_eq!(ask(port, "GET", "/api/performance", &riley, b"").0, 200);
        assert!(matches!(ask(port, "GET", &format!("/api/list?root={}&path=/", section.id), &riley, b"").0, 403 | 404));
        assert_eq!(ask(port, "POST", "/api/admin/usage/count", &riley, b"").0, 200);
        edit(role(false));
        assert_eq!(ask(port, "GET", "/api/admin/usage", &riley, b"").0, 403);
        edit(AdminOp::RemovePlace { id: section.id.clone(), section: true });
    }
}
