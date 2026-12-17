//! Sharing a folder of one's own files with other people of this Fileflop (sharing links are `share.rs`).
//! A share is one more kind of place (`accounts::roots_for`, `api::place`): every path in it is checked
//! like any other, with the shared folder as the top. Here: giving and ending, what a person sees of the
//! owner's notes through a share, and shares following their folder when it is renamed, moved or trashed.

use crate::accounts::{Receiver, User};
use crate::api::place;
use crate::http::{self, json, problem, read_json, respond, Answer, App};
use crate::model::{self, OWN_DIR};
use crate::store::Meta;
use fileflop_shared::api::{GroupName, News, Person, ShareOp, ShareView};
use tiny_http::Request;

pub const OWNERS_ONLY: &str = "Only the person who shared this folder can do that.";
pub const NOT_THERE: &str = "That shared folder isn't there any more.";
pub const NO_SHARING: &str = "You may not share folders with people. Ask an admin.";
/// People named in one request, at most.
const MOST_AT_ONCE: usize = 100;

fn bad(text: &str) -> Answer {
    problem(400, text)
}

/// Everyone else who may use Fileflop now, for choosing whom to share with: names only.
pub fn people(app: &App, user: &User) -> Vec<Person> {
    let a = app.accounts.lock().unwrap();
    let mut v: Vec<Person> = a.users.iter().filter(|u| u.id != user.id && u.works()).map(|u| Person { name: u.name.clone(), display: u.display.clone() }).collect();
    v.sort_by(|x, y| model::natural_cmp(&x.shown_name().to_lowercase(), &y.shown_name().to_lowercase()));
    v
}

/// The groups, for choosing whom to share with: ids and names only.
pub fn groups(app: &App) -> Vec<GroupName> {
    let a = app.accounts.lock().unwrap();
    let mut v: Vec<GroupName> = a.groups.iter().map(|g| GroupName { id: g.id.clone(), name: g.name.clone() }).collect();
    v.sort_by(|x, y| model::natural_cmp(&x.name.to_lowercase(), &y.name.to_lowercase()));
    v
}

/// What the person shared with others, newest last.
pub fn mine(app: &App, user: &User) -> Vec<ShareView> {
    let given: Vec<(crate::accounts::Share, Person, String)> = {
        let a = app.accounts.lock().unwrap();
        // (Without own files now, what was shared from them is put aside: not listed, not given.)
        if !a.has_home(user) {
            return Vec::new();
        }
        a.shares
            .iter()
            .filter(|s| s.owner == user.id)
            .filter_map(|s| match &s.to {
                Receiver::Person { id } => {
                    let u = a.user(id)?;
                    Some((s.clone(), Person { name: u.name.clone(), display: u.display.clone() }, String::new()))
                }
                Receiver::Group { id } => Some((s.clone(), Person { name: String::new(), display: String::new() }, a.group(id)?.name.clone())),
            })
            .collect()
    };
    let home = user.home.canonicalize().ok();
    given
        .into_iter()
        .map(|(s, to, group)| {
            let there = home.as_ref().and_then(|h| crate::share::inside(h, &model::abs(h, &s.path))).map(|f| f.is_dir()).unwrap_or(false);
            ShareView { id: s.id, path: format!("/{}", s.path), to, writable: s.writable, made: s.made, there, group }
        })
        .collect()
}

/// `POST /api/share`: gives a folder of the person's own files to people, or ends a share they gave.
/// Answers with what they share now. The people it touches look again at their places.
pub fn change(mut req: Request, app: &App, user: &User) {
    let body: ShareOp = match read_json(&mut req) {
        Ok(b) => b,
        Err(a) => return respond(req, a),
    };
    let page = http::page_of(&req);
    let r = match body {
        ShareOp::Give { path, to, writable, groups } => give(app, user, &path, &to, &groups, writable),
        ShareOp::End { id } => end(app, user, &id),
    };
    match r {
        Ok(touched) => {
            for id in touched {
                app.hub.tell_person(&id, "", &News::Places);
            }
            app.hub.tell_person(&user.id, &page, &News::Places);
            respond(req, json(&mine(app, user)))
        }
        Err(a) => respond(req, a),
    }
}

/// Gives the folder at `path` in the person's own files (never a section, a mount or a folder someone
/// shared with them: only their home is looked in) to the people named. Returns their ids.
pub(crate) fn give(app: &App, user: &User, path: &str, to: &[String], groups: &[String], writable: bool) -> Result<Vec<String>, Answer> {
    if !app.accounts.lock().unwrap().rights_of(&user.id).share {
        return Err(problem(403, NO_SHARING));
    }
    let home = place(app, user, &format!("home-{}", user.id))?;
    let real = home.find(path)?;
    if real == home.folder || !real.is_dir() {
        return Err(bad("Share a folder inside your files."));
    }
    let rel = model::rel(&home.folder, &real);
    // Exactly the folder asked for: not one reached through a link (which would share where it leads).
    if model::rel(&home.folder, &model::abs(&home.folder, path)) != rel {
        return Err(bad("Share a folder, not a link to one."));
    }
    if to.is_empty() && groups.is_empty() {
        return Err(bad("Choose someone to share it with."));
    }
    if to.len() + groups.len() > MOST_AT_ONCE {
        return Err(bad("That is too many people at once."));
    }
    // Each share made, and who it reaches (for the mails, sent after the accounts are let go).
    let mut made: Vec<(String, Vec<String>)> = Vec::new();
    let (given, touched): (Vec<String>, Vec<String>) = {
        let mut a = app.accounts.lock().unwrap();
        let mut found = Vec::new();
        for name in to {
            let name = name.trim().to_lowercase();
            let u = a.users.iter().find(|u| u.name == name).ok_or_else(|| bad("Someone you chose can't be found."))?;
            found.push((u.id.clone(), u.name.clone()));
        }
        for id in groups {
            if a.group(id).is_none() {
                return Err(bad("A group you chose can't be found."));
            }
        }
        let mut names = Vec::new();
        let mut touched = Vec::new();
        // (Giving again what was given only changes look or change, and mails nobody.)
        let before: Vec<String> = a.shares.iter().map(|s| s.id.clone()).collect();
        for (id, name) in &found {
            let s = a.give(&user.id, &rel, id, writable).map_err(|e| bad(&e))?;
            if !before.contains(&s.id) {
                made.push((s.id.clone(), vec![id.clone()]));
            }
            names.push(name.clone());
            touched.push(id.clone());
        }
        for id in groups {
            let s = a.give_group(&user.id, &rel, id, writable).map_err(|e| bad(&e))?;
            names.push(a.receiver_name(&s));
            if !before.contains(&s.id) {
                made.push((s.id.clone(), a.receivers(&s)));
            }
            touched.extend(a.receivers(&s));
        }
        a.save().map_err(|e| problem(500, &format!("The accounts couldn't be saved: {e}")))?;
        (names, touched)
    };
    for name in &given {
        crate::log::shared(user, "My files", &rel, name, false, if writable { "can edit" } else { "can view" });
    }
    // Someone reached twice (by name and through a group) gets one mail.
    let mut mailed: Vec<String> = Vec::new();
    for (share, people) in made {
        let new: Vec<String> = people.into_iter().filter(|p| !mailed.contains(p)).collect();
        mailed.extend(new.iter().cloned());
        crate::mail::shared(app, user, &share, &rel, writable, &new);
    }
    Ok(touched)
}

fn end(app: &App, user: &User, id: &str) -> Result<Vec<String>, Answer> {
    let (s, name, touched) = {
        let mut a = app.accounts.lock().unwrap();
        let s = a.end_share(&user.id, id).ok_or_else(|| problem(404, "That isn't shared any more."))?;
        let (name, touched) = (a.receiver_name(&s), a.receivers(&s));
        a.save().map_err(|e| problem(500, &format!("The accounts couldn't be saved: {e}")))?;
        (s, name, touched)
    };
    crate::log::shared(user, "My files", &s.path, &name, true, "");
    Ok(touched)
}

// ───────────────────────── notes seen through a share ─────────────────────────

/// What is inside the shared folder `prefix` (inside the owner's home), named from that folder.
fn inner(key: &str, prefix: &str) -> Option<String> {
    if prefix.is_empty() {
        return None;
    }
    key.strip_prefix(prefix)?.strip_prefix('/').filter(|r| !r.is_empty()).map(String::from)
}

/// The owner's notes as someone sees them through a share of `prefix`: only stars, tags, notes, ratings and fields
/// of what is inside it, named from it. Never the owner's trash or links.
pub fn seen_through(all: &Meta, prefix: &str) -> Meta {
    Meta {
        stars: all.stars.iter().filter_map(|k| inner(k, prefix)).collect(),
        tags: all.tags.iter().filter_map(|(k, v)| Some((inner(k, prefix)?, v.clone()))).collect(),
        notes: all.notes.iter().filter_map(|(k, v)| Some((inner(k, prefix)?, v.clone()))).collect(),
        ratings: all.ratings.iter().filter_map(|(k, v)| Some((inner(k, prefix)?, *v))).collect(),
        links: Vec::new(),
        trash: Vec::new(),
        comments: all.comments.iter().filter_map(|(k, v)| Some((inner(k, prefix)?, *v))).collect(),
        fields: all.fields.iter().filter_map(|(k, v)| Some((inner(k, prefix)?, v.clone()))).collect(),
    }
}

/// The notes a person sends through a share of `prefix` take the place of the owner's notes of what is
/// inside it; everything else of the owner's stays. Names that could point anywhere else are dropped.
pub fn notes_through(meta: &mut Meta, prefix: &str, theirs: Meta) {
    if prefix.is_empty() {
        return;
    }
    let fine = |k: &String| !k.is_empty() && !k.contains('\\') && k.split('/').all(|c| !c.is_empty() && c != "." && c != ".." && c != OWN_DIR);
    let mine = |k: &str| inner(k, prefix).is_some();
    let full = |k: String| format!("{prefix}/{k}");
    meta.stars.retain(|k| !mine(k));
    meta.stars.extend(theirs.stars.into_iter().filter(fine).map(full));
    meta.tags.retain(|k, _| !mine(k));
    meta.tags.extend(theirs.tags.into_iter().filter(|(k, _)| fine(k)).map(|(k, v)| (full(k), v)));
    meta.notes.retain(|k, _| !mine(k));
    meta.notes.extend(theirs.notes.into_iter().filter(|(k, _)| fine(k)).map(|(k, v)| (full(k), v)));
    meta.ratings.retain(|k, _| !mine(k));
    meta.ratings.extend(theirs.ratings.into_iter().filter(|(k, n)| fine(k) && (1..=fileflop_shared::meta::MAX_RATING).contains(n)).map(|(k, v)| (full(k), v)));
}

// ───────────────────────── following the folder ─────────────────────────

/// What an operation did to folders of someone's home (inside it): shares of them follow, or end.
#[derive(Default)]
pub struct Follow {
    /// The user whose home it happened in; empty in a section or a mount (nothing there can be shared).
    pub owner: String,
    pub moved: Vec<(String, String)>,
    pub removed: Vec<String>,
}

/// Shares follow their folder (or end with it), are kept, and the people they touch are told.
pub fn follow(app: &App, who: &User, f: Follow) {
    if f.owner.is_empty() || (f.moved.is_empty() && f.removed.is_empty()) {
        return;
    }
    let (touched, ended, owner_name) = {
        let mut a = app.accounts.lock().unwrap();
        let mut touched = Vec::new();
        for (from, to) in &f.moved {
            touched.extend(a.shares_moved(&f.owner, from, to));
        }
        let mut ended = Vec::new();
        for rel in &f.removed {
            ended.extend(a.shares_removed(&f.owner, rel));
        }
        if touched.is_empty() && ended.is_empty() {
            return;
        }
        if let Err(e) = a.save() {
            eprintln!("fileflop: shared folders that moved couldn't be kept: {e}");
        }
        let ended: Vec<(crate::accounts::Share, String)> = ended.into_iter().map(|s| (a.receiver_name(&s), s)).map(|(n, s)| (s, n)).collect();
        touched.extend(ended.iter().map(|(s, _)| s.clone()));
        let touched: Vec<String> = touched.iter().flat_map(|s| a.receivers(s)).collect();
        (touched, ended, a.user(&f.owner).map(|u| u.shown_name().to_string()).unwrap_or_default())
    };
    let place = if who.id == f.owner { "My files".to_string() } else { format!("{owner_name}'s files") };
    for (s, name) in &ended {
        crate::log::shared(who, &place, &s.path, name, true, "the folder went to the trash");
    }
    for id in &touched {
        app.hub.tell_person(id, "", &News::Places);
    }
    app.hub.tell_person(&f.owner, "", &News::Places);
}
