//! Sharing a pad of the Scratchpad with other people and groups (the pads themselves: pads.rs). Who may
//! reach a pad is worked out here at every request (`access`): its owner, someone it is given to by name,
//! or someone in a group it is given to now who didn't leave it. Everyone else is answered exactly as if
//! the pad weren't there. The `pad` right is checked before any of this (`api::route`). The shares are kept
//! in the accounts (`Accounts::pad_shares`), so a group's members and everyone's rights are read fresh.
//!
//! A shared pad keeps living in its owner's folder; everyone with it open joins the one session the
//! server holds for it, and hears every edit (`audience`).

use crate::accounts::{Accounts, PadShare, Receiver, User};
use crate::http::{problem, App};
use crate::pads::No;
use fileflop_shared::api::News;
use fileflop_shared::pad::{PadEdit, PadGrant, PadInfo, OWNERS_ONLY, READ_ONLY};

pub const NO_SHARING: &str = "You may not share with people. Ask an admin.";
/// People and groups one pad is shared with, at most.
const MOST_GRANTS: usize = 100;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Role {
    Owner,
    Edit,
    Read,
}

/// What a person may do with one pad, found at the request.
#[derive(Debug)]
pub struct Access {
    /// The user whose pad it is (where it is kept).
    pub owner: String,
    pub role: Role,
    /// Everyone who may have it open now, the owner too: who hears its edits.
    pub audience: Vec<String>,
}

impl Access {
    pub fn may_type(&self) -> Result<(), No> {
        if self.role == Role::Read {
            return Err(No::Forbidden(READ_ONLY));
        }
        Ok(())
    }

    pub fn owners_only(&self) -> Result<(), No> {
        if self.role != Role::Owner {
            return Err(No::Forbidden(OWNERS_ONLY));
        }
        Ok(())
    }
}

/// Whether a pad's share reaches this person now: given to them, or to a group they are in and didn't leave.
fn reaches(a: &Accounts, s: &PadShare, user: &str) -> bool {
    match &s.to {
        Receiver::Person { id } => id == user,
        Receiver::Group { id } => a.in_group(id, user) && !s.left.iter().any(|l| l == user),
    }
}

/// May this person have a pad open at all now: an account that works, with the Scratchpad.
fn may_use(a: &Accounts, user: &str) -> bool {
    a.user(user).map(|u| u.works()).unwrap_or(false) && a.rights_of(user).pad
}

/// Whether the pads of `owner` reach the people they are shared with now: the owner's account works, and they
/// may use the Scratchpad and share. (When that is so again, the shares are back.)
fn owner_shares(a: &Accounts, owner: &str) -> bool {
    may_use(a, owner) && a.rights_of(owner).share
}

/// Everyone who may have the pad open now: its owner and those its shares reach.
fn audience(a: &Accounts, owner: &str, pad: &str) -> Vec<String> {
    let mut v = vec![owner.to_string()];
    for s in a.pad_shares.iter().filter(|s| s.owner == owner && s.pad == pad) {
        let people = match &s.to {
            Receiver::Person { id } => vec![id.clone()],
            Receiver::Group { id } => a.group(id).map(|g| g.members.clone()).unwrap_or_default(),
        };
        for p in people {
            if reaches(a, s, &p) && !v.contains(&p) {
                v.push(p);
            }
        }
    }
    v.retain(|p| may_use(a, p));
    v
}

/// What this person may do with the pad `pad`: their own, or one shared with them. Anything else is
/// `Gone`, the same as a pad that isn't there.
pub fn access(app: &App, user: &User, pad: &str) -> Result<Access, No> {
    let a = app.accounts.lock().unwrap();
    let (owner, role) = if app.pads.exists(&user.id, pad) {
        (user.id.clone(), Role::Owner)
    } else {
        let given: Vec<&PadShare> = a.pad_shares.iter().filter(|s| s.pad == pad && s.owner != user.id && reaches(&a, s, &user.id)).collect();
        let owner = given.first().map(|s| s.owner.clone()).ok_or(No::Gone)?;
        let writable = given.iter().filter(|s| s.owner == owner).any(|s| s.writable);
        // (Shared only while its owner may use the Scratchpad and share: it is back when they may again.)
        if !owner_shares(&a, &owner) || !app.pads.exists(&owner, pad) {
            return Err(No::Gone);
        }
        (owner, if writable { Role::Edit } else { Role::Read })
    };
    let audience = audience(&a, &owner, pad);
    Ok(Access { owner, role, audience })
}

/// Tells everyone who may have the pad open: the person who did it on their other pages only.
pub fn tell(app: &App, audience: &[String], user: &User, page: &str, news: &News) {
    for id in audience {
        app.hub.tell_person(id, if *id == user.id { page } else { "" }, news);
    }
}

/// An edit to everyone who may have the pad open. Only the person who made it hears which page did (so
/// that page knows its own edit was taken); the others hear it as anyone's.
pub fn tell_edit(app: &App, audience: &[String], by: &str, edit: &PadEdit) {
    for id in audience {
        if id == by {
            app.hub.tell_person(id, "", &News::Pad(edit.clone()));
        } else {
            let mut e = edit.clone();
            e.page.clear();
            e.counter = 0;
            app.hub.tell_person(id, "", &News::Pad(e));
        }
    }
}

fn shown(a: &Accounts, id: &str) -> String {
    a.user(id).map(|u| u.shown_name().to_string()).unwrap_or_default()
}

/// Who a share was given to, in words for the log: a sign-in name, or the group's name.
fn receiver_name(a: &Accounts, s: &PadShare) -> String {
    match &s.to {
        Receiver::Person { id } => a.user(id).map(|u| u.name.clone()).unwrap_or_default(),
        Receiver::Group { id } => a.group(id).map(|g| format!("the group \"{}\"", g.name)).unwrap_or_default(),
    }
}

/// The owner's view of whom a pad is shared with.
fn grants_of(a: &Accounts, owner: &str, pad: &str) -> Vec<PadGrant> {
    let mut v: Vec<PadGrant> = a
        .pad_shares
        .iter()
        .filter(|s| s.owner == owner && s.pad == pad)
        .filter_map(|s| match &s.to {
            Receiver::Person { id } => {
                let u = a.user(id)?;
                Some(PadGrant { person: u.name.clone(), group: String::new(), name: u.shown_name().to_string(), writable: s.writable })
            }
            Receiver::Group { id } => Some(PadGrant { person: String::new(), group: id.clone(), name: a.group(id)?.name.clone(), writable: s.writable }),
        })
        .collect();
    // Groups first, then people, each by name.
    v.sort_by(|x, y| x.group.is_empty().cmp(&y.group.is_empty()).then(crate::model::natural_cmp(&x.name.to_lowercase(), &y.name.to_lowercase())));
    v
}

/// The person's list: their own pads (with whom each is shared) and the pads shared with them, the one
/// changed last first.
pub fn list(app: &App, user: &User) -> Vec<PadInfo> {
    let mut pads = app.pads.list(&user.id);
    let (grants, given): (Vec<Vec<PadGrant>>, Vec<(String, String, bool, String)>) = {
        let a = app.accounts.lock().unwrap();
        let grants = pads.iter().map(|p| grants_of(&a, &user.id, &p.id)).collect();
        let mut given: Vec<(String, String, bool, String)> = Vec::new();
        for s in a.pad_shares.iter().filter(|s| s.owner != user.id && reaches(&a, s, &user.id)) {
            if !owner_shares(&a, &s.owner) {
                continue;
            }
            match given.iter_mut().find(|(o, p, ..)| *o == s.owner && *p == s.pad) {
                Some(g) => g.2 |= s.writable,
                None => given.push((s.owner.clone(), s.pad.clone(), s.writable, shown(&a, &s.owner))),
            }
        }
        (grants, given)
    };
    for (p, g) in pads.iter_mut().zip(grants) {
        p.shared_with = g;
    }
    for (owner, pad, writable, from) in given {
        // (An own pad with the same id stays the one meant.)
        if pads.iter().any(|p| p.id == pad) {
            continue;
        }
        if let Some(mut info) = app.pads.info_of(&owner, &pad) {
            info.from = from;
            info.read_only = !writable;
            pads.push(info);
        }
    }
    pads.sort_by(|a, b| b.changed.cmp(&a.changed).then(a.id.cmp(&b.id)));
    pads
}

/// One pad as this person sees it in the list (after a change, or when opened).
pub fn seen_as(app: &App, user: &User, access: &Access, mut info: PadInfo) -> PadInfo {
    let a = app.accounts.lock().unwrap();
    if access.role == Role::Owner {
        info.shared_with = grants_of(&a, &user.id, &info.id);
    } else {
        info.from = shown(&a, &access.owner);
        info.read_only = access.role == Role::Read;
    }
    info
}

/// Sets whom the owner's pad is shared with: those named have it (to read, or to type in too), everyone
/// else who had it loses it. Answers with the pad as the owner's list shows it.
pub fn set(app: &App, user: &User, page: &str, pad: &str, wanted: &[PadGrant]) -> Result<PadInfo, crate::http::Answer> {
    let refused = |e: No| crate::api::pad_no(e);
    let access = access(app, user, pad).map_err(refused)?;
    access.owners_only().map_err(refused)?;
    if !app.accounts.lock().unwrap().rights_of(&user.id).share {
        return Err(problem(403, NO_SHARING));
    }
    if wanted.len() > MOST_GRANTS {
        return Err(problem(400, "That is too many people at once."));
    }
    let title = app.pads.info_of(&user.id, pad).map(|i| i.title).unwrap_or_default();
    // (Ended, or given: receiver's name, how.)
    let mut noted: Vec<(String, bool, &'static str)> = Vec::new();
    let touched: Vec<String> = {
        let mut a = app.accounts.lock().unwrap();
        let mut made: Vec<PadShare> = Vec::new();
        for g in wanted {
            let to = if !g.group.trim().is_empty() {
                a.group(g.group.trim()).ok_or_else(|| problem(400, "A group you chose can't be found."))?;
                Receiver::Group { id: g.group.trim().to_string() }
            } else {
                let name = g.person.trim().to_lowercase();
                let u = a.users.iter().find(|u| u.name == name).ok_or_else(|| problem(400, "Someone you chose can't be found."))?;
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
            let before = a.pad_shares.iter().find(|s| s.owner == user.id && s.pad == pad && s.to == to);
            let share = match before {
                Some(b) => PadShare { writable: g.writable, ..b.clone() },
                None => PadShare { owner: user.id.clone(), pad: pad.to_string(), to, writable: g.writable, made: crate::model::now(), left: Vec::new() },
            };
            if before.map(|b| b.writable != g.writable).unwrap_or(true) {
                noted.push((receiver_name(&a, &share), false, if g.writable { "can edit" } else { "can only read" }));
            }
            made.push(share);
        }
        let before = audience(&a, &user.id, pad);
        for gone in a.pad_shares.iter().filter(|s| s.owner == user.id && s.pad == pad && !made.iter().any(|m| m.to == s.to)) {
            noted.push((receiver_name(&a, gone), true, ""));
        }
        a.pad_shares.retain(|s| !(s.owner == user.id && s.pad == pad));
        a.pad_shares.extend(made);
        a.save().map_err(|e| problem(500, &format!("The accounts couldn't be saved: {e}")))?;
        let mut touched = before;
        for p in audience(&a, &user.id, pad) {
            if !touched.contains(&p) {
                touched.push(p);
            }
        }
        touched
    };
    for (to, ended, how) in noted {
        crate::log::shared(user, "Scratchpad", &title, &to, ended, how);
    }
    tell(app, &touched, user, page, &News::Pads);
    let info = app.pads.info_of(&user.id, pad).ok_or_else(|| crate::api::pad_no(No::Gone))?;
    Ok(seen_as(app, user, &access, info))
}

/// Takes a pad shared with this person out of their own list. Given by name: that share ends; through a
/// group: the person is noted as having left it (the group keeps it).
pub fn leave(app: &App, user: &User, page: &str, pad: &str) -> Result<(), No> {
    let access = access(app, user, pad)?;
    if access.role == Role::Owner {
        return Err(No::Refused("This is your own pad. To take it away, remove it.".into()));
    }
    {
        let mut a = app.accounts.lock().unwrap();
        let groups: Vec<String> = a.groups.iter().filter(|g| g.members.iter().any(|m| *m == user.id)).map(|g| g.id.clone()).collect();
        a.pad_shares.retain(|s| !(s.owner == access.owner && s.pad == pad && s.to == Receiver::Person { id: user.id.clone() }));
        for s in a.pad_shares.iter_mut().filter(|s| s.owner == access.owner && s.pad == pad) {
            if matches!(&s.to, Receiver::Group { id } if groups.contains(id)) && !s.left.contains(&user.id) {
                s.left.push(user.id.clone());
            }
        }
        a.save().map_err(|e| No::Refused(format!("The accounts couldn't be saved: {e}")))?;
    }
    let title = app.pads.info_of(&access.owner, pad).map(|i| i.title).unwrap_or_default();
    crate::log::shared(user, "Scratchpad", &title, &user.name, true, "left it");
    tell(app, &access.audience, user, page, &News::Pads);
    Ok(())
}

/// The owner removed the pad: every share of it ends (bringing it back doesn't share it again).
pub fn removed(app: &App, user: &User, pad: &str, title: &str, audience: &[String]) {
    let ended: Vec<String> = {
        let mut a = app.accounts.lock().unwrap();
        let ended: Vec<String> = a.pad_shares.iter().filter(|s| s.owner == user.id && s.pad == pad).map(|s| receiver_name(&a, s)).collect();
        if ended.is_empty() {
            return;
        }
        a.pad_shares.retain(|s| !(s.owner == user.id && s.pad == pad));
        if let Err(e) = a.save() {
            eprintln!("fileflop: the accounts couldn't be saved: {e}");
        }
        ended
    };
    for to in ended {
        crate::log::shared(user, "Scratchpad", title, &to, true, "the pad was removed");
    }
    for id in audience.iter().filter(|id| **id != user.id) {
        app.hub.tell_person(id, "", &News::Pads);
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use crate::tests::ask;
    use fileflop_shared::api::{GroupName, CHANGE_HEADER};
    use fileflop_shared::pad::{PadInfo, PadOpen, PadVersion, GONE, OWNERS_ONLY, READ_ONLY};
    use std::io::{Read, Write};

    const SECRET: &str = "SECRET-PAD-TEXT";

    fn sign_in(port: u16, name: &str, password: &str) -> String {
        let (status, head, _) = ask(port, "POST", "/api/sign-in", &[("Content-Type", "application/json"), (CHANGE_HEADER, "1")], format!(r#"{{"name":"{name}","password":"{password}"}}"#).as_bytes());
        assert_eq!(status, 200, "{name} signs in");
        let line = head.lines().find(|l| l.to_ascii_lowercase().starts_with("set-cookie:") && l.contains("ff_session=")).unwrap();
        line.split_once(':').unwrap().1.trim().split(';').next().unwrap().to_string()
    }

    /// The news of one person's page, read as it comes.
    struct News {
        stream: std::net::TcpStream,
        heard: String,
    }

    impl News {
        fn open(port: u16, cookie: &str, page: &str) -> News {
            let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
            stream.set_read_timeout(Some(std::time::Duration::from_secs(5))).unwrap();
            stream.write_all(format!("GET /api/events?me={page} HTTP/1.1\r\nHost: localhost\r\nCookie: {cookie}\r\n\r\n").as_bytes()).unwrap();
            let mut n = News { stream, heard: String::new() };
            assert!(n.until("retry:", 1));
            n
        }

        fn until(&mut self, what: &str, times: usize) -> bool {
            let mut buf = [0u8; 4096];
            while self.heard.matches(what).count() < times {
                match self.stream.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => self.heard.push_str(&String::from_utf8_lossy(&buf[..n])),
                }
            }
            self.heard.matches(what).count() >= times
        }
    }

    /// A pad shared with people and groups reaches them and nobody else: a third person gets nothing of it
    /// (not the text, the title, the history or the news of its edits); a reader can't change it; only the
    /// owner renames, removes, restores or shares it; and it ends when the share, the group or the right ends.
    pub(crate) fn pads_are_shared_only_with_whom_they_are_given(port: u16, root: &std::path::Path, session: &str) {
        let admin = [("Cookie", session), (CHANGE_HEADER, "admin-pad-page"), ("Content-Type", "application/json")];
        let admin_op = |body: &str| assert_eq!(ask(port, "POST", "/api/admin", &admin, body.as_bytes()).0, 200, "{body}");
        let password = "a long pad test password";
        for name in ["pat", "kim", "lee", "sam"] {
            admin_op(&format!(r#"{{"AddPerson":{{"name":"{name}","display":"","password":"{password}","admin":false}}}}"#));
        }
        let (pat, kim, lee, sam) = (sign_in(port, "pat", password), sign_in(port, "kim", password), sign_in(port, "lee", password), sign_in(port, "sam", password));
        let as_page = |cookie: &str, page: &'static str| [("Cookie", cookie.to_string()), (CHANGE_HEADER, page.to_string()), ("Content-Type", "application/json".to_string())];
        let post = |h: &[(&str, String); 3], path: &str, body: &str| {
            let h: Vec<(&str, &str)> = h.iter().map(|(k, v)| (*k, v.as_str())).collect();
            let (status, _, b) = ask(port, "POST", path, &h, body.as_bytes());
            (status, String::from_utf8_lossy(&b).to_string())
        };
        let get = |cookie: &str, path: &str| {
            let (status, _, b) = ask(port, "GET", path, &[("Cookie", cookie)], b"");
            (status, String::from_utf8_lossy(&b).to_string())
        };
        let list = |cookie: &str| -> Vec<PadInfo> { serde_json::from_str(&get(cookie, "/api/pads").1).unwrap() };
        let admin_h = as_page(session, "admin-pad-page");
        let (pat_h, kim_h, lee_h, sam_h) = (as_page(&pat, "pat-page"), as_page(&kim, "kim-page"), as_page(&lee, "lee-page"), as_page(&sam, "sam-page"));

        // A group with lee and sam.
        admin_op(r#"{"AddGroup":{"name":"Pad people"}}"#);
        let groups: Vec<GroupName> = serde_json::from_str(&get(session, "/api/groups").1).unwrap();
        let group = groups.iter().find(|g| g.name == "Pad people").unwrap().id.clone();
        let view: fileflop_shared::api::AdminView = serde_json::from_str(&get(session, "/api/admin").1).unwrap();
        let id_of = |name: &str| view.users.iter().find(|u| u.name == name).unwrap().id.clone();
        admin_op(&format!(r#"{{"SetMembers":{{"id":"{group}","members":["{}","{}"]}}}}"#, id_of("lee"), id_of("sam")));

        // The admin's pad.
        let (status, body) = post(&admin_h, "/api/pad/new", &format!(r#"{{"title":"Plans","text":"{SECRET}"}}"#));
        assert_eq!(status, 200);
        let pad: PadInfo = serde_json::from_str(&body).unwrap();
        let open = |cookie: &str| -> PadOpen { serde_json::from_str(&get(cookie, &format!("/api/pad?pad={}", pad.id)).1).unwrap() };
        let edit = |h: &[(&str, String); 3], cookie: &str, counter: u64, add: &str| {
            let o = open(cookie);
            let n = o.text.chars().count();
            post(h, "/api/pad/edit", &format!(r#"{{"pad":"{}","epoch":"{}","revision":{},"counter":{counter},"op":[{n},"{add}"]}}"#, pad.id, o.epoch, o.revision))
        };
        assert_eq!(edit(&admin_h, session, 1, " v2").0, 200);

        // Sharing: pat may read; the group may read. Only someone with the right shares, only the owner.
        let share = |grants: &str| post(&admin_h, "/api/pad/share", &format!(r#"{{"pad":"{}","grants":{grants}}}"#, pad.id));
        let (status, body) = share(&format!(r#"[{{"person":"pat","writable":false}},{{"group":"{group}","writable":false}}]"#));
        assert_eq!(status, 200, "{body}");
        let shared: PadInfo = serde_json::from_str(&body).unwrap();
        assert_eq!(shared.shared_with.len(), 2);
        for bad in [r#"[{"person":"admin","writable":false}]"#, r#"[{"person":"nobody","writable":false}]"#, r#"[{"group":"gnothere","writable":false}]"#] {
            assert_eq!(share(bad).0, 400, "{bad}");
        }
        assert_eq!(list(session).iter().find(|p| p.id == pad.id).unwrap().shared_with.len(), 2, "a refused change changes nothing");

        // pat sees it, from the admin, to read only; the text, live news of the admin's typing.
        let mine = list(&pat);
        let seen = mine.iter().find(|p| p.id == pad.id).expect("pat has it");
        assert!(seen.read_only && seen.from == "admin" && seen.shared_with.is_empty(), "{seen:?}");
        assert!(open(&pat).text.contains(SECRET) && open(&pat).info.read_only);
        let mut pat_news = News::open(port, &pat, "pat-news");
        let mut kim_news = News::open(port, &kim, "kim-news");
        assert_eq!(edit(&admin_h, session, 2, " v3").0, 200);
        assert!(pat_news.until(&format!(r#""pad":"{}""#, pad.id), 1), "pat hears the edit: {}", pat_news.heard);
        assert!(pat_news.heard.contains(r#""page":"""#), "without the name of the admin's page");

        // A reader changes nothing, whatever the page sends.
        let before = open(session).text;
        assert_eq!(edit(&pat_h, &pat, 1, "x"), (403, READ_ONLY.to_string()));
        let pad_ref = format!(r#"{{"pad":"{}","version":"x"}}"#, pad.id);
        for (path, body, said) in [
            ("/api/pad/rename", format!(r#"{{"pad":"{}","title":"Mine now"}}"#, pad.id), OWNERS_ONLY),
            ("/api/pad/remove", pad_ref.clone(), OWNERS_ONLY),
            ("/api/pad/restore", pad_ref.clone(), OWNERS_ONLY),
            ("/api/pad/share", format!(r#"{{"pad":"{}","grants":[]}}"#, pad.id), OWNERS_ONLY),
        ] {
            assert_eq!(post(&pat_h, path, &body), (403, said.to_string()), "{path}");
        }
        assert_eq!(get(&pat, &format!("/api/pad/versions?pad={}", pad.id)).0, 403, "the history is the owner's");
        assert_eq!(open(session).text, before);
        assert!(list(session).iter().any(|p| p.id == pad.id && p.title == "Plans"));

        // A third person gets exactly what a pad that isn't there gets, and hears nothing.
        let nothing = "0123456789abcdef";
        let edit_body = |id: &str| format!(r#"{{"pad":"{id}","epoch":"e","revision":0,"counter":1,"op":[1,"x"]}}"#);
        for id in [pad.id.as_str(), nothing] {
            let q = |path: &str| format!("{path}?pad={id}&epoch=e&revision=0&version=x");
            for path in ["/api/pad", "/api/pad/since", "/api/pad/versions", "/api/pad/version"] {
                assert_eq!(get(&kim, &q(path)), (404, GONE.to_string()), "{path} {id}");
            }
            let r = format!(r#"{{"pad":"{id}","version":"x"}}"#);
            for (path, body) in [
                ("/api/pad/edit", edit_body(id)),
                ("/api/pad/rename", format!(r#"{{"pad":"{id}","title":"x"}}"#)),
                ("/api/pad/remove", r.clone()),
                ("/api/pad/restore", r.clone()),
                ("/api/pad/leave", r.clone()),
                ("/api/pad/share", format!(r#"{{"pad":"{id}","grants":[{{"person":"kim","writable":true}}]}}"#)),
                ("/api/pad/to-file", format!(r#"{{"pad":"{id}","root":"x","path":"/","name":"x.md"}}"#)),
            ] {
                let (status, said) = post(&kim_h, path, &body);
                assert!(status == 404 && !said.contains(SECRET) && !said.contains("Plans"), "{path} {id}: {status} {said}");
            }
        }
        assert!(!list(&kim).iter().any(|p| p.id == pad.id));
        assert!(!get(&kim, "/api/pads").1.contains("Plans"));
        // (kim's own change comes after the admin's edit on kim's news: had that been told, it came first.)
        assert_eq!(post(&as_page(&kim, "kim-other"), "/api/pad/new", r#"{"title":"Kim's","text":""}"#).0, 200);
        assert!(kim_news.until("\"Pads\"", 1));
        assert!(!kim_news.heard.contains(&pad.id) && !kim_news.heard.contains(SECRET), "{}", kim_news.heard);

        // pat may edit now: pat's typing is taken, and reaches the admin.
        assert_eq!(share(&format!(r#"[{{"person":"pat","writable":true}},{{"group":"{group}","writable":false}}]"#)).0, 200);
        assert!(!list(&pat).iter().find(|p| p.id == pad.id).unwrap().read_only);
        assert_eq!(edit(&pat_h, &pat, 2, " from pat").0, 200);
        assert!(open(session).text.ends_with(" from pat"));
        // Still only the owner's: the title, removing, the history.
        assert_eq!(post(&pat_h, "/api/pad/rename", &format!(r#"{{"pad":"{}","title":"x"}}"#, pad.id)).0, 403);
        assert_eq!(get(&pat, &format!("/api/pad/version?pad={}&version=1_1", pad.id)).0, 403);
        let (status, versions) = get(session, &format!("/api/pad/versions?pad={}", pad.id));
        assert!(status == 200 && serde_json::from_str::<Vec<PadVersion>>(&versions).is_ok(), "the owner has the history");

        // Through the group: lee and sam see it. lee leaves; the group keeps it. sam leaves the group.
        for (cookie, h) in [(&lee, &lee_h), (&sam, &sam_h)] {
            assert!(list(cookie).iter().any(|p| p.id == pad.id));
            assert_eq!(edit(h, cookie, 1, "x").0, 403, "the group may only read");
        }
        assert_eq!(post(&lee_h, "/api/pad/leave", &format!(r#"{{"pad":"{}"}}"#, pad.id)).0, 200);
        assert!(!list(&lee).iter().any(|p| p.id == pad.id));
        assert_eq!(get(&lee, &format!("/api/pad?pad={}", pad.id)).0, 404);
        assert!(list(session).iter().find(|p| p.id == pad.id).unwrap().shared_with.iter().any(|g| g.group == group), "the group keeps it");
        assert!(list(&sam).iter().any(|p| p.id == pad.id));
        admin_op(&format!(r#"{{"SetMembers":{{"id":"{group}","members":["{}"]}}}}"#, id_of("lee")));
        assert_eq!(get(&sam, &format!("/api/pad?pad={}", pad.id)).0, 404, "out of the group, out of the pad");
        assert!(!list(&sam).iter().any(|p| p.id == pad.id));

        // Without the Scratchpad right, nothing of it.
        let off = format!(r#"{{"SetRights":{{"id":"{}","group":false,"rights":{{"upload":true,"download":true,"links":true,"share":true,"pad":false,"empty_trash":true,"space_mb":0}}}}}}"#, id_of("pat"));
        admin_op(&off);
        assert_eq!(get(&pat, &format!("/api/pad?pad={}", pad.id)).0, 403);
        assert_eq!(edit_raw(port, &pat_h, &pad.id).0, 403);
        admin_op(&off.replace(r#""pad":false"#, r#""pad":true"#));
        assert_eq!(get(&pat, &format!("/api/pad?pad={}", pad.id)).0, 200);

        // The owner ends it: gone for pat at once, text and edits too.
        assert_eq!(share("[]").0, 200);
        assert_eq!(get(&pat, &format!("/api/pad?pad={}", pad.id)).0, 404);
        assert_eq!(edit_raw(port, &pat_h, &pad.id).0, 404);
        assert!(!list(&pat).iter().any(|p| p.id == pad.id));
        assert!(pat_news.until("\"Pads\"", 1), "pat's page is told to look again");

        // Removed by its owner: every share ends, and bringing it back doesn't share it again.
        assert_eq!(share(r#"[{"person":"pat","writable":true}]"#).0, 200);
        assert_eq!(post(&admin_h, "/api/pad/remove", &format!(r#"{{"pad":"{}"}}"#, pad.id)).0, 200);
        assert_eq!(get(&pat, &format!("/api/pad?pad={}", pad.id)).0, 404);
        let removed: Vec<PadInfo> = serde_json::from_str(&get(session, "/api/pads/removed").1).unwrap();
        let gone = removed.iter().find(|p| p.title == "Plans").unwrap();
        assert_eq!(post(&admin_h, "/api/pad/bring-back", &format!(r#"{{"pad":"{}"}}"#, gone.id)).0, 200);
        assert!(list(session).iter().find(|p| p.title == "Plans").unwrap().shared_with.is_empty());
        assert!(!list(&pat).iter().any(|p| p.title == "Plans"));

        // A member's own pad shared with kim: it stays shared only while pat may share and use the Scratchpad.
        let (status, body) = post(&pat_h, "/api/pad/new", r#"{"title":"Pat's","text":"pat's own"}"#);
        assert_eq!(status, 200);
        let pats: PadInfo = serde_json::from_str(&body).unwrap();
        assert_eq!(post(&pat_h, "/api/pad/share", &format!(r#"{{"pad":"{}","grants":[{{"person":"kim","writable":false}}]}}"#, pats.id)).0, 200);
        let kim_sees = || get(&kim, &format!("/api/pad?pad={}", pats.id)).0;
        assert_eq!(kim_sees(), 200);
        for taken in [r#""share":false"#, r#""pad":false"#] {
            admin_op(&off.replace(r#""pad":false"#, r#""pad":true"#).replace(&taken.replace("false", "true"), taken));
            assert_eq!(kim_sees(), 404, "{taken}");
            assert!(!list(&kim).iter().any(|p| p.id == pats.id), "{taken}");
            admin_op(&off.replace(r#""pad":false"#, r#""pad":true"#));
            assert_eq!(kim_sees(), 200, "back with {taken}");
        }

        // The log names whom, never the text.
        let day = std::fs::read_dir(root.join("data/log")).unwrap().flatten().map(|e| std::fs::read_to_string(e.path()).unwrap_or_default()).collect::<String>();
        let lines: Vec<&str> = day.lines().filter(|l| l.contains("\"Scratchpad\"")).collect();
        assert!(lines.iter().any(|l| l.contains("\"pat\"") && l.contains("can only read")), "{lines:?}");
        assert!(lines.iter().any(|l| l.contains("Pad people")), "{lines:?}");
        assert!(lines.iter().any(|l| l.contains("left it")));
        assert!(lines.iter().any(|l| l.contains("the pad was removed")));
        assert!(!day.contains(SECRET));
    }

    /// A picture pasted or a file dropped into a pad goes into "Scratchpad" of the person's own files, made
    /// when needed, never over a file there; only into their own files, also when uploading folders is
    /// switched off. (The upload right and the space left are the upload's own checks, tested there.)
    pub(crate) fn pasted_files_go_into_the_scratchpad_folder(port: u16, root: &std::path::Path, session: &str, home: &str) {
        let admin = [("Cookie", session), (CHANGE_HEADER, "admin-paste-page"), ("Content-Type", "application/json")];
        let up = |h: &[(&str, &str)], root_id: &str, extra: &str, bytes: &[u8]| ask(port, "POST", &format!("/api/upload?root={root_id}&dir=/&into=scratchpad&name=Pasted%20picture.png{extra}"), h, bytes);
        let features = |folders: bool| format!(r#"{{"SetFeatures":{{"sharing":true,"pads":true,"comments":true,"folder_uploads":{folders},"editing":true,"updates":true}}}}"#);
        assert_eq!(ask(port, "POST", "/api/admin", &admin, features(false).as_bytes()).0, 200);
        let (status, _, body) = up(&admin, home, "", b"PNG-ONE");
        assert_eq!(status, 200, "{}", String::from_utf8_lossy(&body));
        assert!(String::from_utf8_lossy(&body).contains("/Scratchpad/Pasted picture.png"));
        let (status, _, body) = up(&admin, home, "", b"PNG-TWO");
        assert_eq!(status, 200);
        assert!(String::from_utf8_lossy(&body).contains("/Scratchpad/Pasted picture (2).png"), "a name that is taken gets a number");
        let me: fileflop_shared::api::State = serde_json::from_slice(&ask(port, "GET", "/api/state", &[("Cookie", session)], b"").2).unwrap();
        let folder = root.join("data/homes").join(me.me.unwrap().id).join("Scratchpad");
        assert_eq!(std::fs::read(folder.join("Pasted picture.png")).unwrap(), b"PNG-ONE");
        // Never somewhere else: not with a folder of its own, not outside the person's own files.
        assert_ne!(up(&admin, home, "&sub=Elsewhere", b"x").0, 200);
        assert!(!folder.join("Elsewhere").exists() && !folder.parent().unwrap().join("Elsewhere").exists());
        assert_ne!(up(&admin, "someone-else", "", b"x").0, 200);
        assert_eq!(ask(port, "POST", "/api/admin", &admin, features(true).as_bytes()).0, 200);
    }

    fn edit_raw(port: u16, h: &[(&str, String); 3], pad: &str) -> (u16, String) {
        let h: Vec<(&str, &str)> = h.iter().map(|(k, v)| (*k, v.as_str())).collect();
        let body = format!(r#"{{"pad":"{pad}","epoch":"e","revision":0,"counter":9,"op":[1,"x"]}}"#);
        let (status, _, b) = ask(port, "POST", "/api/pad/edit", &h, body.as_bytes());
        (status, String::from_utf8_lossy(&b).to_string())
    }
}
