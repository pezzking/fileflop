//! Sharing a collection with other people and groups, to look at only (the collections themselves:
//! collections.rs). Who may reach someone else's collection is worked out here at every request (`lender`):
//! it is shared with them now (by name, or through a group they are in now and didn't leave), its owner's
//! account works and may still share, and the request didn't come with a key. Everything read through it is
//! then found again as its owner sees it now (`collections::reach`). Anyone else is answered exactly as if
//! the collection weren't there. The shares are kept in the accounts (`Accounts::collection_shares`), like
//! the shares of folders and pads, so a group's members and everyone's rights are read fresh.

use crate::accounts::{Accounts, CollectionShare, Receiver, User};
use crate::api::Place;
use crate::http::{problem, Answer, App};
use fileflop_shared::api::News;
use fileflop_shared::collections::{CollectionGrant, MOST_GRANTS};
use std::path::Path;

pub const NO_SHARING: &str = "You may not share with people. Ask an admin.";

/// Whether a share reaches this person now: given to them, or to a group they are in and didn't leave.
fn reaches(a: &Accounts, s: &CollectionShare, user: &str) -> bool {
    match &s.to {
        Receiver::Person { id } => id == user,
        Receiver::Group { id } => a.in_group(id, user) && !s.left.iter().any(|l| l == user),
    }
}

/// Whether the collections of `owner` reach the people they are shared with now: the owner's account works,
/// and they may share. (When that is so again, the shares are back.)
fn owner_shares(a: &Accounts, owner: &str) -> bool {
    a.user(owner).map(|u| u.works()).unwrap_or(false) && a.rights_of(owner).share
}

/// The owner of someone else's collection `id` that is shared with this person now; None when it isn't (or
/// the request came with a key: a shared collection is for the page only).
pub(crate) fn lender(app: &App, user: &User, id: &str) -> Option<User> {
    if crate::log::by_key() {
        return None;
    }
    let a = app.accounts.lock().unwrap();
    a.collection_shares.iter().filter(|s| s.collection == id && s.owner != user.id && reaches(&a, s, &user.id) && owner_shares(&a, &s.owner)).find_map(|s| a.user(&s.owner).cloned())
}

/// The collections shared with this person now: each owner and collection id once.
pub(crate) fn given(app: &App, user: &User) -> Vec<(User, String)> {
    if crate::log::by_key() {
        return Vec::new();
    }
    let a = app.accounts.lock().unwrap();
    let mut v: Vec<(User, String)> = Vec::new();
    for s in a.collection_shares.iter().filter(|s| s.owner != user.id && reaches(&a, s, &user.id) && owner_shares(&a, &s.owner)) {
        if v.iter().any(|(o, c)| o.id == s.owner && *c == s.collection) {
            continue;
        }
        if let Some(o) = a.user(&s.owner) {
            v.push((o.clone(), s.collection.clone()));
        }
    }
    v
}

/// Whom each of the person's own collections is shared with: (collection id, grant), groups first, then
/// people, each by name.
pub(crate) fn grants(app: &App, user: &User) -> Vec<(String, CollectionGrant)> {
    let a = app.accounts.lock().unwrap();
    let mut v: Vec<(String, CollectionGrant)> = a
        .collection_shares
        .iter()
        .filter(|s| s.owner == user.id)
        .filter_map(|s| match &s.to {
            Receiver::Person { id } => {
                let u = a.user(id)?;
                Some((s.collection.clone(), CollectionGrant { person: u.name.clone(), group: String::new(), name: u.shown_name().to_string() }))
            }
            Receiver::Group { id } => Some((s.collection.clone(), CollectionGrant { person: String::new(), group: id.clone(), name: a.group(id)?.name.clone() })),
        })
        .collect();
    v.sort_by(|x, y| x.1.group.is_empty().cmp(&y.1.group.is_empty()).then(crate::model::natural_cmp(&x.1.name.to_lowercase(), &y.1.name.to_lowercase())));
    v
}

/// Who a share was given to, in words for the log: a sign-in name, or the group's name.
fn receiver_name(a: &Accounts, s: &CollectionShare) -> String {
    match &s.to {
        Receiver::Person { id } => a.user(id).map(|u| u.name.clone()).unwrap_or_default(),
        Receiver::Group { id } => a.group(id).map(|g| format!("the group \"{}\"", g.name)).unwrap_or_default(),
    }
}

/// Everyone a share reaches now.
fn people_of(a: &Accounts, s: &CollectionShare) -> Vec<String> {
    let all = match &s.to {
        Receiver::Person { id } => vec![id.clone()],
        Receiver::Group { id } => a.group(id).map(|g| g.members.clone()).unwrap_or_default(),
    };
    all.into_iter().filter(|p| reaches(a, s, p)).collect()
}

/// How a collection is named in the log.
fn shown(name: &str) -> String {
    format!("/{}", name.replace('/', " "))
}

/// Sets whom the owner's collection `id` (named `name`) is shared with, to look at: those named have it,
/// everyone else who had it loses it. Says what was done. (The caller found the collection among the
/// person's own.)
pub(crate) fn set(app: &App, user: &User, id: &str, name: &str, wanted: &[CollectionGrant]) -> Result<String, Answer> {
    if !app.accounts.lock().unwrap().rights_of(&user.id).share {
        return Err(problem(403, NO_SHARING));
    }
    if wanted.len() > MOST_GRANTS {
        return Err(problem(400, &format!("A collection can be shared with at most {MOST_GRANTS} people and groups.")));
    }
    // (Given or ended: the receiver's name.)
    let mut noted: Vec<(String, bool)> = Vec::new();
    let (touched, mail, count) = {
        let mut a = app.accounts.lock().unwrap();
        let mut made: Vec<CollectionShare> = Vec::new();
        for g in wanted {
            let to = if !g.group.trim().is_empty() {
                a.group(g.group.trim()).ok_or_else(|| problem(400, "A group you chose can't be found."))?;
                Receiver::Group { id: g.group.trim().to_string() }
            } else {
                let person = g.person.trim().to_lowercase();
                let u = a.users.iter().find(|u| u.name == person).ok_or_else(|| problem(400, "Someone you chose can't be found."))?;
                if u.id == user.id {
                    return Err(problem(400, "That is you."));
                }
                if !u.works() {
                    return Err(problem(400, "That person can't use Fileflop now."));
                }
                Receiver::Person { id: u.id.clone() }
            };
            if made.iter().any(|m| m.to == to) {
                continue;
            }
            let before = a.collection_shares.iter().find(|s| s.owner == user.id && s.collection == id && s.to == to).cloned();
            let share = match before {
                Some(b) => b,
                None => {
                    let s = CollectionShare { owner: user.id.clone(), collection: id.to_string(), to, made: crate::model::now(), left: Vec::new() };
                    noted.push((receiver_name(&a, &s), false));
                    s
                }
            };
            made.push(share);
        }
        // Who could see it before, and who can now: everyone of both is told to look again; the new ones get a mail.
        let before: Vec<String> = a.collection_shares.iter().filter(|s| s.owner == user.id && s.collection == id).flat_map(|s| people_of(&a, s)).collect();
        for gone in a.collection_shares.iter().filter(|s| s.owner == user.id && s.collection == id && !made.iter().any(|m| m.to == s.to)) {
            noted.push((receiver_name(&a, gone), true));
        }
        a.collection_shares.retain(|s| !(s.owner == user.id && s.collection == id));
        a.collection_shares.extend(made);
        a.save().map_err(|e| problem(500, &format!("The accounts couldn't be saved: {e}")))?;
        let now: Vec<String> = a.collection_shares.iter().filter(|s| s.owner == user.id && s.collection == id).flat_map(|s| people_of(&a, s)).collect();
        let mail: Vec<String> = now.iter().filter(|p| !before.contains(p) && **p != user.id).cloned().collect();
        let mut touched = before;
        touched.extend(now);
        touched.sort();
        touched.dedup();
        let count = a.collection_shares.iter().filter(|s| s.owner == user.id && s.collection == id).count();
        (touched, mail, count)
    };
    for (to, ended) in noted {
        crate::log::shared(user, "Collections", &shown(name), &to, ended, if ended { "" } else { "can view" });
    }
    if !mail.is_empty() {
        crate::mail::collection_shared(app, user, id, name, &mail);
    }
    for p in touched.iter().filter(|p| **p != user.id) {
        app.hub.tell_person(p, "", &News::Places);
    }
    Ok(if count == 0 { format!("\"{name}\" isn't shared any more") } else { format!("Shared \"{name}\" to look at") })
}

/// Takes a collection someone shared out of this person's list. Given by name: that share ends; through a
/// group: the person is noted as having left it (the group keeps it). Says the collection's name.
pub(crate) fn leave(app: &App, user: &User, id: &str) -> Result<String, Answer> {
    let gone = || problem(404, "That collection isn't there any more.");
    let owner = lender(app, user, id).ok_or_else(gone)?;
    let name = crate::collections::name_of(&owner.home, id).unwrap_or_default();
    {
        let mut a = app.accounts.lock().unwrap();
        let groups: Vec<String> = a.groups.iter().filter(|g| g.members.iter().any(|m| *m == user.id)).map(|g| g.id.clone()).collect();
        a.collection_shares.retain(|s| !(s.owner == owner.id && s.collection == id && s.to == Receiver::Person { id: user.id.clone() }));
        for s in a.collection_shares.iter_mut().filter(|s| s.owner == owner.id && s.collection == id) {
            if matches!(&s.to, Receiver::Group { id } if groups.contains(id)) && !s.left.contains(&user.id) {
                s.left.push(user.id.clone());
            }
        }
        a.save().map_err(|e| problem(500, &format!("The accounts couldn't be saved: {e}")))?;
    }
    crate::log::shared(user, &format!("Collections ({}'s)", owner.name), &shown(&name), &user.name, true, "left it");
    app.hub.tell_person(&owner.id, "", &News::Places);
    Ok(name)
}

/// The owner removed the collection `id` (named `name`): every share of it ends.
pub(crate) fn ended(app: &App, user: &User, id: &str, name: &str) {
    let (ended, touched): (Vec<String>, Vec<String>) = {
        let mut a = app.accounts.lock().unwrap();
        let mine: Vec<&CollectionShare> = a.collection_shares.iter().filter(|s| s.owner == user.id && s.collection == id).collect();
        if mine.is_empty() {
            return;
        }
        let ended = mine.iter().map(|s| receiver_name(&a, s)).collect();
        let touched = mine.iter().flat_map(|s| people_of(&a, s)).collect();
        a.collection_shares.retain(|s| !(s.owner == user.id && s.collection == id));
        if let Err(e) = a.save() {
            eprintln!("fileflop: the accounts couldn't be saved: {e}");
        }
        (ended, touched)
    };
    for to in ended {
        crate::log::shared(user, "Collections", &shown(name), &to, true, "the collection was removed");
    }
    for p in touched {
        app.hub.tell_person(&p, "", &News::Places);
    }
}

/// Something read through a collection shared with this person (`p`: the place `collections::thing_at`
/// made for it): written in the log under their own name, with the collection and whose it is, and the path
/// from the thing on (never where the owner keeps it). `looked`: shown on the page, not downloaded.
pub(crate) fn noted(user: &User, p: &Place, path: &Path, looked: bool) {
    let id = p.root.id.strip_prefix(fileflop_shared::collections::ROOT_MARK).unwrap_or_default();
    let name = crate::collections::name_of(&p.root.owner_home, id).unwrap_or_default();
    let below = crate::model::rel(&p.folder, path);
    let shown_path = if below.is_empty() { format!("/{}", p.root.name) } else { format!("/{}/{below}", p.root.name) };
    let mut e = fileflop_shared::api::LogEvent::new(fileflop_shared::api::LogKind::Download);
    e.who = user.name.clone();
    e.who_id = user.id.clone();
    e.place = format!("the collection \"{name}\" ({}'s)", p.root.owner_name);
    e.paths.push(shown_path);
    e.detail = if looked { "looked at it, shared with them".into() } else { "shared with them".into() };
    crate::log::write(&e);
}

#[cfg(test)]
pub(crate) mod tests {
    use crate::tests::ask;
    use fileflop_shared::api::{AdminView, GroupName, KeyAnswer, State, CHANGE_HEADER};
    use fileflop_shared::collections::{CollectionDone, CollectionShown, CollectionView, LOOK_ONLY, ROOT_MARK};
    use std::path::Path;

    const SECRET: &str = "ANNS-SECRET-TEXT";

    /// Accounts kept before collections could be shared still load, and a share kept without its newer
    /// fields too.
    #[test]
    fn accounts_kept_before_still_load() {
        let a: crate::accounts::Accounts = serde_json::from_str(r#"{"users":[],"pad_shares":[]}"#).unwrap();
        assert!(a.collection_shares.is_empty());
        let a: crate::accounts::Accounts = serde_json::from_str(r#"{"collection_shares":[{"owner":"u1","collection":"k1","to":{"kind":"Group","id":"g1"}}]}"#).unwrap();
        assert!(a.collection_shares[0].left.is_empty() && a.collection_shares[0].made == 0);
    }

    /// Removing a person ends what they shared and what they were given, and their name leaves the lists of
    /// those who left a group's share; removing a group ends what was shared with it.
    #[test]
    fn removing_a_person_or_group_ends_their_shares() {
        let user = |id: &str, role: &str| format!(r#"{{"id":"{id}","name":"{id}","display":"","role":"{role}","home":"/nowhere/{id}"}}"#);
        let share = |owner: &str, to: &str, kind: &str, left: &str| format!(r#"{{"owner":"{owner}","collection":"k1","to":{{"kind":"{kind}","id":"{to}"}},"left":[{left}]}}"#);
        let json = format!(
            r#"{{"users":[{},{},{},{}],"groups":[{{"id":"g1","name":"Readers","members":["u2","u3"]}}],"collection_shares":[{},{},{},{}]}}"#,
            user("u0", "Admin"),
            user("u1", "Member"),
            user("u2", "Member"),
            user("u3", "Member"),
            share("u1", "u2", "Person", ""),
            share("u2", "u3", "Person", ""),
            share("u3", "g1", "Group", r#""u2""#),
            share("u1", "u3", "Person", ""),
        );
        let mut a: crate::accounts::Accounts = serde_json::from_str(&json).unwrap();
        a.remove_user("u2").unwrap();
        let left: Vec<(String, Vec<String>)> = a.collection_shares.iter().map(|s| (s.owner.clone(), s.left.clone())).collect();
        assert_eq!(left, vec![("u3".to_string(), vec![]), ("u1".to_string(), vec![])]);
        a.remove_group("g1").unwrap();
        assert_eq!(a.collection_shares.len(), 1);
        assert!(matches!(&a.collection_shares[0].to, crate::accounts::Receiver::Person { id } if id == "u3"));
    }

    fn sign_in(port: u16, name: &str, password: &str) -> String {
        let (status, head, _) = ask(port, "POST", "/api/sign-in", &[("Content-Type", "application/json"), (CHANGE_HEADER, "1")], format!(r#"{{"name":"{name}","password":"{password}"}}"#).as_bytes());
        assert_eq!(status, 200, "{name} signs in");
        let line = head.lines().find(|l| l.to_ascii_lowercase().starts_with("set-cookie:") && l.contains("ff_session=")).unwrap();
        line.split_once(':').unwrap().1.trim().split(';').next().unwrap().to_string()
    }

    /// A collection shared with a person and a group reaches them and nobody else, to look at only, as far as
    /// its owner still sees each thing, never above or beside a thing (not through "..", not through a link,
    /// nothing hidden), never with a key; it ends when the share, the thing, the owner's sight of it, the
    /// owner's account or right, or the group ends; the person can leave it; the log says who looked.
    pub(crate) fn collections_are_shared_only_with_whom_they_are_given(port: u16, root: &Path, session: &str) {
        let admin = [("Cookie", session), (CHANGE_HEADER, "admin-collection-page"), ("Content-Type", "application/json")];
        let admin_op = |body: &str| assert_eq!(ask(port, "POST", "/api/admin", &admin, body.as_bytes()).0, 200, "{body}");
        let password = "a long collection test password";
        for name in ["ann", "ben", "cal", "dee"] {
            admin_op(&format!(r#"{{"AddPerson":{{"name":"{name}","display":"","password":"{password}","admin":false}}}}"#));
        }
        let (ann, ben, cal, dee) = (sign_in(port, "ann", password), sign_in(port, "ben", password), sign_in(port, "cal", password), sign_in(port, "dee", password));
        let get = |cookie: &str, path: &str| {
            let (status, _, b) = ask(port, "GET", path, &[("Cookie", cookie)], b"");
            (status, String::from_utf8_lossy(&b).to_string())
        };
        let get_bytes = |cookie: &str, path: &str| {
            let (status, _, b) = ask(port, "GET", path, &[("Cookie", cookie)], b"");
            (status, b)
        };
        let post = |cookie: &str, path: &str, body: &str| {
            let (status, _, b) = ask(port, "POST", path, &[("Cookie", cookie), (CHANGE_HEADER, "collection-page"), ("Content-Type", "application/json")], body.as_bytes());
            (status, String::from_utf8_lossy(&b).to_string())
        };
        let view: AdminView = serde_json::from_str(&get(session, "/api/admin").1).unwrap();
        let id_of = |name: &str| view.users.iter().find(|u| u.name == name).unwrap().id.clone();
        let (ann_id, ben_id, cal_id) = (id_of("ann"), id_of("ben"), id_of("cal"));
        let home = format!("home-{ann_id}");

        // Ann's files: a folder with something hidden in it and two links that lead out of it, a file of her
        // own uploaded through Fileflop, something hidden, something private, and a section only her group sees.
        let disk = root.join("data/homes").join(&ann_id);
        let state: State = serde_json::from_str(&get(&ann, "/api/state").1).unwrap();
        assert!(state.roots.iter().any(|r| r.id == home), "ann has her own files");
        for d in ["Trip/Inner", "Private"] {
            std::fs::create_dir_all(disk.join(d)).unwrap();
        }
        for (f, text) in [("Trip/photo.txt", "PHOTO"), ("Trip/Inner/deep.txt", "DEEP"), ("Trip/.hidden.txt", "HIDDEN-TEXT"), ("Private/secret.txt", SECRET), (".dot.txt", "DOT-TEXT")] {
            std::fs::write(disk.join(f), text).unwrap();
        }
        std::os::unix::fs::symlink(disk.join("Private"), disk.join("Trip/out")).unwrap();
        std::os::unix::fs::symlink(disk.join("Private/secret.txt"), disk.join("Trip/out.txt")).unwrap();
        let (status, _, _) = ask(port, "POST", &format!("/api/upload?root={home}&dir=/&name=top.txt"), &[("Cookie", ann.as_str()), (CHANGE_HEADER, "ann-page")], b"TOP");
        assert_eq!(status, 200);
        let team = root.join("ann-team");
        std::fs::create_dir_all(&team).unwrap();
        std::fs::write(team.join("notes.txt"), b"TEAM-NOTES").unwrap();
        admin_op(r#"{"AddGroup":{"name":"Ann's team"}}"#);
        admin_op(r#"{"AddGroup":{"name":"Readers"}}"#);
        let groups: Vec<GroupName> = serde_json::from_str(&get(session, "/api/groups").1).unwrap();
        let group = |name: &str| groups.iter().find(|g| g.name == name).unwrap().id.clone();
        let (team_group, readers) = (group("Ann's team"), group("Readers"));
        admin_op(&format!(r#"{{"SetMembers":{{"id":"{team_group}","members":["{ann_id}"]}}}}"#));
        admin_op(&format!(r#"{{"SetMembers":{{"id":"{readers}","members":["{cal_id}"]}}}}"#));
        admin_op(&format!(r#"{{"AddSection":{{"name":"Ann's section","folder":"{}","writable":true,"everyone":false,"groups":[{{"id":"{team_group}","writable":true}}]}}}}"#, team.display()));
        let state: State = serde_json::from_str(&get(&ann, "/api/state").1).unwrap();
        let section = state.roots.iter().find(|r| r.name == "Ann's section").expect("ann sees her section").id.clone();

        // Ann's collection: the folder, her file, her hidden file, the section's file.
        let (status, body) = post(&ann, "/api/collection", &format!(r#"{{"Make":{{"name":"Trip","things":[{{"root":"{home}","path":"/Trip"}},{{"root":"{home}","path":"/top.txt"}},{{"root":"{home}","path":"/.dot.txt"}},{{"root":"{section}","path":"/notes.txt"}}]}}}}"#));
        assert_eq!(status, 200, "{body}");
        let id = serde_json::from_str::<CollectionDone>(&body).unwrap().id;
        let mark = format!("{ROOT_MARK}{id}");
        let owners: CollectionShown = serde_json::from_str(&get(&ann, &format!("/api/collection?id={id}")).1).unwrap();
        let thing = |name: &str| owners.items.iter().find(|i| i.entry.name == name).unwrap().thing.clone();
        let (trip, top, dot, notes) = (thing("Trip"), thing("top.txt"), thing(".dot.txt"), thing("notes.txt"));
        let read = |cookie: &str, path: &str| get(cookie, &format!("/api/file?root={mark}&path={path}&mode=raw"));

        // Sharing: only the owner, only with people and groups there are, at most a hundred.
        let share = |cookie: &str, grants: &str| post(cookie, "/api/collection", &format!(r#"{{"Share":{{"id":"{id}","grants":{grants}}}}}"#));
        for bad in [r#"[{"person":"ann"}]"#, r#"[{"person":"nobody"}]"#, r#"[{"group":"gnothere"}]"#] {
            assert_eq!(share(&ann, bad).0, 400, "{bad}");
        }
        let many: Vec<String> = (0..=fileflop_shared::collections::MOST_GRANTS).map(|_| r#"{"person":"ben"}"#.to_string()).collect();
        assert_eq!(share(&ann, &format!("[{}]", many.join(","))).0, 400);
        assert_eq!(share(&ben, r#"[{"person":"ben"}]"#).0, 404, "a collection that isn't shared with ben isn't there for him");
        let (status, body) = share(&ann, &format!(r#"[{{"person":"ben"}},{{"group":"{readers}"}}]"#));
        assert_eq!(status, 200, "{body}");
        let mine = serde_json::from_str::<CollectionDone>(&body).unwrap().list.into_iter().find(|c| c.id == id).unwrap();
        assert_eq!(mine.shared_with.iter().map(|g| g.name.as_str()).collect::<Vec<_>>(), ["Readers", "ben"]);
        assert_eq!(share(&ben, "[]"), (403, LOOK_ONLY.to_string()), "only the owner shares it");

        // Ben sees it, marked with whose it is; never where it is kept.
        let list = |cookie: &str| -> Vec<CollectionView> { serde_json::from_str(&get(cookie, "/api/collections").1).unwrap() };
        let lent = list(&ben).into_iter().find(|c| c.id == id).expect("ben has it");
        assert!(lent.from == "ann" && lent.name == "Trip" && lent.shared_with.is_empty(), "{lent:?}");
        let (status, raw) = get(&ben, &format!("/api/collection?id={id}"));
        assert_eq!(status, 200);
        let shown: CollectionShown = serde_json::from_str(&raw).unwrap();
        let mut names: Vec<&str> = shown.items.iter().map(|i| i.entry.name.as_str()).collect();
        names.sort();
        assert_eq!(names, ["Trip", "notes.txt", "top.txt"], "nothing hidden");
        assert_eq!(shown.from, "ann");
        assert!(shown.items.iter().all(|i| i.root.is_empty() && i.path.is_empty() && i.place.is_empty()));
        for never in [home.as_str(), section.as_str(), "ann-team", "Ann's section", "My files", "data/homes"] {
            assert!(!raw.contains(never), "{never} in {raw}");
        }
        assert_eq!(read(&ben, &format!("/{top}")), (200, "TOP".to_string()));
        assert_eq!(read(&ben, &format!("/{notes}")), (200, "TEAM-NOTES".to_string()));
        assert_eq!(read(&cal, &format!("/{top}")), (200, "TOP".to_string()), "through the group");
        // Its details say nothing the file doesn't: not who made it.
        let (status, detail) = get(&ben, &format!("/api/detail?root={mark}&path=/{top}"));
        assert!(status == 200 && !detail.contains("ann"), "{detail}");
        assert!(get(&ann, &format!("/api/detail?root={mark}&path=/{top}")).1.contains("ann"), "the owner's own details stay");
        assert_eq!(get(&ben, &format!("/api/opens?root={mark}&path=/{top}")), (200, "{}".to_string()));

        // A folder of it is walked into, never out of: nothing hidden, no link leading out.
        let inside: CollectionShown = serde_json::from_str(&get(&ben, &format!("/api/collection?id={id}&path=/{trip}")).1).unwrap();
        let mut names: Vec<&str> = inside.items.iter().map(|i| i.entry.name.as_str()).collect();
        names.sort();
        assert_eq!(names, ["Inner", "photo.txt"]);
        assert_eq!(inside.trail, ["Trip"]);
        let deeper: CollectionShown = serde_json::from_str(&get(&ben, &format!("/api/collection?id={id}&path=/{trip}/Inner")).1).unwrap();
        assert_eq!((deeper.items[0].entry.path.to_string_lossy().to_string(), deeper.trail.clone()), (format!("/{trip}/Inner/deep.txt"), vec!["Trip".to_string(), "Inner".to_string()]));
        assert_eq!(read(&ben, &format!("/{trip}/Inner/deep.txt")), (200, "DEEP".to_string()));
        let not_there = read(&ben, "/t0000000000000000");
        assert_eq!(not_there.0, 404);
        for bad in [
            format!("/{trip}/.hidden.txt"),
            format!("/{trip}/out.txt"),
            format!("/{trip}/out/secret.txt"),
            format!("/{trip}/../Private/secret.txt"),
            format!("/{trip}/Inner/../../Private/secret.txt"),
            format!("/{trip}/%2E%2E/Private/secret.txt"),
            format!("/{trip}//Inner/deep.txt"),
            format!("/{dot}"),
            "/".to_string(),
            "/..".to_string(),
        ] {
            assert_eq!(read(&ben, &bad), not_there, "{bad}");
        }
        for bad in [format!("/{trip}/out"), format!("/{trip}/.."), "/../Private".to_string()] {
            assert_eq!(get(&ben, &format!("/api/collection?id={id}&path={bad}")).0, 404, "{bad}");
        }
        // A folder downloaded as a zip: without what is hidden, without what a link leads to outside.
        let (status, zip) = get_bytes(&ben, &format!("/api/file?root={mark}&path=/{trip}"));
        assert_eq!(status, 200);
        let zip = String::from_utf8_lossy(&zip).to_string();
        assert!(zip.contains("photo.txt") && !zip.contains(".hidden.txt") && !zip.contains("secret.txt") && !zip.contains(SECRET));

        // Someone it isn't shared with gets what a made-up collection gets, word for word.
        let nothing = "k0000000000000000";
        for c in [id.as_str(), nothing] {
            let m = format!("{ROOT_MARK}{c}");
            assert_eq!(get(&dee, &format!("/api/file?root={m}&path=/{top}&mode=raw")), not_there, "{c}");
            assert_eq!(get(&dee, &format!("/api/collection?id={c}")), get(&ben, &format!("/api/collection?id={nothing}")), "{c}");
            assert_eq!(post(&dee, "/api/collection", &format!(r#"{{"Leave":{{"id":"{c}"}}}}"#)).0, 404);
        }
        assert!(!list(&dee).iter().any(|c| c.id == id));
        assert!(!get(&dee, "/api/collections").1.contains("Trip"));

        // Nothing is changed through it, whatever the page sends.
        let before = std::fs::read_to_string(disk.join(".fileflop/collections.json")).unwrap();
        for (route, body) in [
            ("/api/op", format!(r#"{{"root":"{mark}","op":{{"Rename":{{"path":"/{top}","name":"x.txt"}}}}}}"#)),
            ("/api/op", format!(r#"{{"root":"{mark}","op":{{"Trash":{{"paths":["/{top}"]}}}}}}"#)),
            ("/api/op", format!(r#"{{"root":"{mark}","op":{{"Delete":{{"paths":["/{trip}/photo.txt"]}}}}}}"#)),
            ("/api/op", format!(r#"{{"root":"{mark}","op":{{"Link":{{"path":"/{top}","days":null}}}}}}"#)),
            ("/api/op", format!(r#"{{"root":"{mark}","op":{{"NewFolder":{{"dir":"/{trip}","name":"New"}}}}}}"#)),
            ("/api/op", format!(r#"{{"root":"{mark}","op":{{"Notes":{{"stars":[],"tags":{{}},"notes":{{}},"ratings":{{}}}}}}}}"#)),
            ("/api/upload?root=MARK&dir=/TRIP&name=new.txt", "NEW".to_string()),
            ("/api/comment", format!(r#"{{"root":"{mark}","path":"/{top}","op":{{"Add":{{"text":"hi"}}}}}}"#)),
            ("/api/text/save", format!(r#"{{"root":"{mark}","path":"/{top}","text":"X","stamp":"","overwrite":true}}"#)),
            ("/api/edit/save?root=MARK&dir=/TRIP&name=copy.docx&how=new&stamp=&editor=samplecraft", "DOC".to_string()),
            ("/api/edit/save?root=MARK&dir=/TRIP&name=photo.txt&how=overwrite&stamp=&editor=samplecraft", "DOC".to_string()),
            ("/api/edit/save?root=MARK&dir=/TRIP&name=kept.docx&how=keep&stamp=&editor=samplecraft", "DOC".to_string()),
            ("/api/collection", format!(r#"{{"Rename":{{"id":"{id}","name":"Mine"}}}}"#)),
            ("/api/collection", format!(r#"{{"Remove":{{"id":"{id}"}}}}"#)),
            ("/api/collection", format!(r#"{{"Add":{{"id":"{id}","things":[{{"root":"home-{ben_id}","path":"/"}}]}}}}"#)),
            ("/api/collection", format!(r#"{{"TakeOut":{{"id":"{id}","things":["{top}"]}}}}"#)),
            ("/api/collection", format!(r#"{{"Make":{{"name":"Ben's","things":[{{"root":"{mark}","path":"/{top}"}}]}}}}"#)),
            ("/api/share", format!(r#"{{"Give":{{"path":"/{trip}","to":["dee"],"writable":false}}}}"#)),
        ] {
            let route = route.replace("MARK", &mark).replace("TRIP", &trip);
            let (status, said) = post(&ben, &route, &body);
            assert!(status >= 400 && !said.contains(SECRET), "{route} {body}: {status} {said}");
        }
        assert_eq!(std::fs::read_to_string(disk.join(".fileflop/collections.json")).unwrap(), before);
        assert_eq!(std::fs::read_to_string(disk.join("top.txt")).unwrap(), "TOP");
        assert!(disk.join("Trip/photo.txt").exists() && !disk.join("Trip/new.txt").exists() && !disk.join("Trip/New").exists());
        assert!(!get(&ben, "/api/collections").1.contains("Ben's"));

        // Never with a key.
        let (status, _, body) = ask(port, "POST", "/api/keys", &[("Cookie", ben.as_str()), (CHANGE_HEADER, "ben-page"), ("Content-Type", "application/json")], br#"{"Make":{"name":"script","change":false,"last_day":""}}"#);
        assert_eq!(status, 200);
        let bearer = format!("Bearer {}", serde_json::from_slice::<KeyAnswer>(&body).unwrap().made.unwrap());
        let by_key = |path: &str| ask(port, "GET", path, &[("Authorization", bearer.as_str())], b"").0;
        assert_eq!(by_key(&format!("/api/file?root={mark}&path=/{top}&mode=raw")), 404);
        assert_eq!(by_key(&format!("/api/text?root={mark}&path=/{top}")), 404);
        assert_eq!(by_key(&format!("/api/collection?id={id}")), 403);
        assert_eq!(by_key("/api/collections"), 403);

        // Downloading needs ben's own right; looking stays.
        let rights = |download: bool| format!(r#"{{"SetRights":{{"id":"{ben_id}","group":false,"rights":{{"upload":true,"download":{download},"links":true,"share":true,"pad":true,"empty_trash":true,"space_mb":0}}}}}}"#);
        admin_op(&rights(false));
        assert_eq!(get(&ben, &format!("/api/file?root={mark}&path=/{top}")).0, 403);
        assert_eq!(get(&ben, &format!("/api/file?root={mark}&path=/{trip}")).0, 403);
        assert_eq!(post(&ben, "/api/download", &format!(r#"{{"root":"{mark}","paths":["/{top}"],"encrypt":false,"password":"Generate"}}"#)).0, 403);
        assert_eq!(read(&ben, &format!("/{top}")).0, 200);
        admin_op(&rights(true));
        assert_eq!(get(&ben, &format!("/api/file?root={mark}&path=/{top}")), (200, "TOP".to_string()));

        // The owner loses the section: its thing is gone for ben at once, and ben's looking changes nothing of ann's.
        admin_op(&format!(r#"{{"SetMembers":{{"id":"{team_group}","members":[]}}}}"#));
        assert_eq!(read(&ben, &format!("/{notes}")), not_there);
        let shown: CollectionShown = serde_json::from_str(&get(&ben, &format!("/api/collection?id={id}")).1).unwrap();
        assert!(!shown.items.iter().any(|i| i.thing == notes));
        assert!(std::fs::read_to_string(disk.join(".fileflop/collections.json")).unwrap().contains("notes.txt"), "kept as ann keeps it");
        admin_op(&format!(r#"{{"SetMembers":{{"id":"{team_group}","members":["{ann_id}"]}}}}"#));
        assert_eq!(read(&ben, &format!("/{notes}")), (200, "TEAM-NOTES".to_string()));

        // Ann switched off, or without the right to share: nothing of it; back when that is so again.
        for (off, on) in [
            (format!(r#"{{"SetDisabled":{{"id":"{ann_id}","disabled":true}}}}"#), format!(r#"{{"SetDisabled":{{"id":"{ann_id}","disabled":false}}}}"#)),
            (
                format!(r#"{{"SetRights":{{"id":"{ann_id}","group":false,"rights":{{"upload":true,"download":true,"links":true,"share":false,"pad":true,"empty_trash":true,"space_mb":0}}}}}}"#),
                format!(r#"{{"SetRights":{{"id":"{ann_id}","group":false,"rights":{{"upload":true,"download":true,"links":true,"share":true,"pad":true,"empty_trash":true,"space_mb":0}}}}}}"#),
            ),
        ] {
            admin_op(&off);
            assert_eq!(read(&ben, &format!("/{top}")), not_there, "{off}");
            assert!(!list(&ben).iter().any(|c| c.id == id), "{off}");
            admin_op(&on);
            assert_eq!(read(&ben, &format!("/{top}")).0, 200, "{on}");
        }
        let ann = sign_in(port, "ann", password);

        // Taken out: gone for ben at once.
        assert_eq!(post(&ann, "/api/collection", &format!(r#"{{"TakeOut":{{"id":"{id}","things":["{top}"]}}}}"#)).0, 200);
        assert_eq!(read(&ben, &format!("/{top}")), not_there);

        // Through the group: cal leaves the group, and has it no more; back in, cal leaves it, the group keeps it.
        admin_op(&format!(r#"{{"SetMembers":{{"id":"{readers}","members":[]}}}}"#));
        assert_eq!(read(&cal, &format!("/{trip}/photo.txt")), not_there);
        assert!(!list(&cal).iter().any(|c| c.id == id));
        admin_op(&format!(r#"{{"SetMembers":{{"id":"{readers}","members":["{cal_id}"]}}}}"#));
        assert_eq!(read(&cal, &format!("/{trip}/photo.txt")), (200, "PHOTO".to_string()));
        assert_eq!(post(&cal, "/api/collection", &format!(r#"{{"Leave":{{"id":"{id}"}}}}"#)).0, 200);
        assert!(!list(&cal).iter().any(|c| c.id == id));
        assert_eq!(read(&cal, &format!("/{trip}/photo.txt")), not_there);
        assert!(list(&ann).iter().find(|c| c.id == id).unwrap().shared_with.iter().any(|g| g.group == readers), "the group keeps it");

        // Ben leaves it: his share ends.
        assert_eq!(post(&ann, "/api/collection", &format!(r#"{{"Leave":{{"id":"{id}"}}}}"#)).0, 400, "ann's own");
        assert_eq!(post(&ben, "/api/collection", &format!(r#"{{"Leave":{{"id":"{id}"}}}}"#)).0, 200);
        assert!(!list(&ben).iter().any(|c| c.id == id));
        assert!(!list(&ann).iter().find(|c| c.id == id).unwrap().shared_with.iter().any(|g| g.person == "ben"));

        // The owner's own collection works as before: her hidden thing, where each is, taking out.
        let owners: CollectionShown = serde_json::from_str(&get(&ann, &format!("/api/collection?id={id}")).1).unwrap();
        assert!(owners.from.is_empty() && owners.items.iter().any(|i| i.thing == dot && i.root == home && i.place == "My files"));
        assert_eq!(read(&ann, &format!("/{dot}")), (200, "DOT-TEXT".to_string()));

        // Shared again, then removed by ann: every share of it ends.
        assert_eq!(share(&ann, r#"[{"person":"ben"}]"#).0, 200);
        assert_eq!(read(&ben, &format!("/{trip}/photo.txt")).0, 200);
        assert_eq!(post(&ann, "/api/collection", &format!(r#"{{"Remove":{{"id":"{id}"}}}}"#)).0, 200);
        assert_eq!(read(&ben, &format!("/{trip}/photo.txt")), not_there);
        let kept = std::fs::read_to_string(root.join("data/config/accounts.json")).unwrap();
        assert!(!kept.contains(&id), "no share names it any more");

        // The log: shared, ended, left, and what ben looked at and downloaded, under his own name; never the text.
        let day = std::fs::read_dir(root.join("data/log")).unwrap().flatten().map(|e| std::fs::read_to_string(e.path()).unwrap_or_default()).collect::<String>();
        let lines: Vec<&str> = day.lines().filter(|l| l.contains("Collections") || l.contains("the collection \\\"Trip\\\"")).collect();
        assert!(lines.iter().any(|l| l.contains("\"ben\"") && l.contains("can view")), "{lines:?}");
        assert!(lines.iter().any(|l| l.contains("Readers")), "{lines:?}");
        assert!(lines.iter().any(|l| l.contains("left it")), "{lines:?}");
        assert!(lines.iter().any(|l| l.contains("the collection was removed")), "{lines:?}");
        assert!(lines.iter().any(|l| l.contains("\"who\":\"ben\"") && l.contains("looked at it") && l.contains("/Trip/Inner/deep.txt")), "{lines:?}");
        assert!(lines.iter().any(|l| l.contains("\"who\":\"ben\"") && !l.contains("looked at it") && l.contains("/top.txt")), "{lines:?}");
        assert!(!day.contains(SECRET));
        let _ = ben_id;
    }
}
