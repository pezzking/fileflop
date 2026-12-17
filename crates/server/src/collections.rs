//! Collections: each person's own named sets of files and folders, from their home, the shared sections and
//! mounts they have, and folders other people share with them. The files stay where they are. They are kept
//! in the person's own home, in `<home>/.fileflop/collections.json`: each thing as its place and its path
//! inside that place (things of the person's own home under the place `HOME`, so they can follow it).
//!
//! Following the file: what is in the person's home follows a rename or a move like a star does, is put
//! aside while it is in the trash (under `comments::parked`, a path no request reaches), comes back with it
//! and goes when it is deleted for good. Things in other places are looked at when the collection is opened:
//! what is gone, or no longer reachable by this person, is left out and taken out of the file.
//!
//! Every thing is found again through `api::place` and `Place::find` each time it is shown or read, as the
//! person asking, so a collection never shows what that person may not see (a share that ended, a section
//! taken away, a path made up by hand).

use crate::accounts::{self, RootKind, User};
use crate::api::{place, Place};
use crate::http::{self, json, problem, read_json, respond, Answer, App};
use crate::model::{self, Entry, OWN_DIR};
use fileflop_shared::collections::*;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use tiny_http::Request;

/// The place of things in the person's own home (no place id has this form).
const HOME: &str = "~home";

const NO_COLLECTION: &str = "That collection isn't there any more.";

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Book {
    collections: Vec<Collection>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Collection {
    id: String,
    name: String,
    made: u64,
    things: Vec<Kept>,
}

/// One thing as kept: its id in the collection, its place (`HOME` or a place id) and its path inside the
/// place's folder (no "/" at the start; never empty: a place's top isn't put in a collection).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    id: String,
    root: String,
    path: String,
}

impl Kept {
    /// In the trash: put aside, not shown, not counted, not cleaned.
    fn aside(&self) -> bool {
        self.root == HOME && within(&self.path, OWN_DIR)
    }
}

fn file(home: &Path) -> PathBuf {
    home.join(OWN_DIR).join("collections.json")
}

/// Only to show them: a file that can't be read gives none here (and is never written over, see `with`).
fn load(home: &Path) -> Book {
    crate::store::own_json(&file(home)).unwrap_or_default()
}

#[cfg(test)]
fn save(home: &Path, book: &Book) -> Result<(), String> {
    crate::store::write_own_json(&file(home), book)
}

/// Loads them, lets `change` change them, and keeps them when it says it changed something (see
/// `store::change_own_json`: refused when the file is there and can't be read).
fn with<R>(home: &Path, change: impl FnOnce(&mut Book) -> (bool, R)) -> Result<R, String> {
    crate::store::change_own_json(&file(home), "Your collections", |book: &mut Book| {
        let (changed, out) = change(book);
        (changed, out)
    })
}

use crate::store::within;

// ───────────────────────── following the file ─────────────────────────

/// A file or folder of the place at `base` got a new path (`from` and `to` inside `base`): what of it is in
/// collections kept there follows, and what is inside it. Only a home has such a file; in a section or a
/// mount this does nothing.
pub fn moved(base: &Path, from: &str, to: &str) {
    if from == to || from.is_empty() || !file(base).exists() {
        return;
    }
    let r = with(base, |book| {
        let mut changed = false;
        for c in &mut book.collections {
            for k in c.things.iter_mut().filter(|k| k.root == HOME && within(&k.path, from)) {
                k.path = format!("{to}{}", &k.path[from.len()..]);
                changed = true;
            }
            // Two things that are now the same (something moved onto a free name never is; a restore under
            // the old name after a new one was added can be): kept once.
            if changed {
                let mut seen = std::collections::HashSet::new();
                c.things.retain(|k| seen.insert((k.root.clone(), k.path.clone())));
            }
        }
        (changed, ())
    });
    if let Err(e) = r {
        eprintln!("fileflop: collections couldn't follow a move: {e}");
    }
}

/// A file or folder of the place at `base` is gone for good: it leaves the collections kept there, and so
/// does what was inside it.
pub fn removed(base: &Path, rel: &str) {
    if rel.is_empty() || !file(base).exists() {
        return;
    }
    let r = with(base, |book| {
        let mut changed = false;
        for c in &mut book.collections {
            let before = c.things.len();
            c.things.retain(|k| !(k.root == HOME && within(&k.path, rel)));
            changed |= c.things.len() != before;
        }
        (changed, ())
    });
    if let Err(e) = r {
        eprintln!("fileflop: collections couldn't let go of something deleted: {e}");
    }
}

/// Made-up collections of the sample files: names, and things of the home by their paths in it.
pub fn seed(home: &Path, lists: &[(&str, &[&str])]) {
    let collections = lists
        .iter()
        .map(|(name, paths)| Collection {
            id: accounts::new_id("k"),
            name: name.to_string(),
            made: model::now(),
            things: paths.iter().map(|p| Kept { id: accounts::new_id("t"), root: HOME.into(), path: p.to_string() }).collect(),
        })
        .collect();
    if let Err(e) = with(home, |book| {
        book.collections = collections;
        (true, ())
    }) {
        eprintln!("fileflop: the sample collections couldn't be kept: {e}");
    }
}

// ───────────────────────── finding things ─────────────────────────

/// The place id the page knows for a kept place.
fn page_root(user: &User, root: &str) -> String {
    if root == HOME {
        format!("home-{}", user.id)
    } else {
        root.to_string()
    }
}

/// What finding a kept thing gave.
enum Found {
    Here(PathBuf),
    /// Not there, or not this person's to see: it can be taken out.
    Gone,
    /// Its place can't be reached right now (a mount that is away): left out, but kept.
    Away,
}

/// The places looked at while finding things, each asked once.
type Places = HashMap<String, Result<Place, u16>>;

fn place_once<'a>(app: &App, user: &User, places: &'a mut Places, root: &str) -> &'a Result<Place, u16> {
    places.entry(root.to_string()).or_insert_with(|| place(app, user, &page_root(user, root)).map_err(|a| a.status_code().0))
}

/// Finds a kept thing in its place as this person, checked like every path of a request. A path that
/// doesn't come back as itself (made up with "..", or leading to the place's top) is gone.
fn find(app: &App, user: &User, places: &mut Places, k: &Kept) -> Found {
    if k.aside() || k.path.is_empty() {
        return Found::Gone;
    }
    let p = match place_once(app, user, places, &k.root) {
        Ok(p) => p,
        // (A home that is switched off for now, the person's own or the one a share is in: kept for later.)
        Err(404) | Err(403) if app.accounts.lock().unwrap().home_put_aside(user, &page_root(user, &k.root)) => return Found::Away,
        Err(404) | Err(403) => return Found::Gone,
        Err(_) => return Found::Away,
    };
    match p.find(&k.path) {
        Ok(real) if real != p.folder && model::rel(&p.folder, &real) == k.path => Found::Here(real),
        _ => Found::Gone,
    }
}

/// How a thing the page names is kept: its place (`HOME` for the person's own home) and its path, found as
/// the person. A place's top can't be put in a collection.
fn kept_form(app: &App, user: &User, t: &Thing) -> Result<(String, String), Answer> {
    let (p, real) = crate::api::place_and_path(app, user, &t.root, &t.path)?;
    if p.lent() {
        return Err(problem(403, LOOK_ONLY));
    }
    if real == p.folder {
        return Err(problem(400, "A whole place can't go in a collection: choose files or folders inside it."));
    }
    let root = if p.root.kind == RootKind::Home && p.root.owner == user.id { HOME.to_string() } else { p.root.id.clone() };
    Ok((root, model::rel(&p.folder, &real)))
}

/// Where a thing is, in words: the place's name and the folders on the way.
fn where_words(p: &Place, real: &Path) -> String {
    let name = crate::log::shown_place(&p.root);
    let folder = real.parent().map(|d| model::rel(&p.folder, d)).unwrap_or_default();
    if folder.is_empty() {
        name
    } else {
        format!("{name} / {}", folder.replace('/', " / "))
    }
}

/// Whose collection `collection` is, for this person: their own, or one someone shares with them now
/// (`collection_share::lender`: never through a key). With the collection as its owner keeps it, and whether
/// it is someone else's.
fn whose(app: &App, user: &User, collection: &str) -> Option<(User, Collection, bool)> {
    if let Some(c) = load(&user.home).collections.into_iter().find(|c| c.id == collection) {
        return Some((user.clone(), c, false));
    }
    let owner = crate::collection_share::lender(app, user, collection)?;
    let c = load(&owner.home).collections.into_iter().find(|c| c.id == collection)?;
    Some((owner, c, true))
}

/// The name of one of the person's own collections.
pub(crate) fn name_of(home: &Path, id: &str) -> Option<String> {
    load(home).collections.into_iter().find(|c| c.id == id).map(|c| c.name)
}

/// A name the page doesn't show without asking (".config"): never reached through someone else's collection.
fn hidden(name: &str) -> bool {
    name.starts_with('.')
}

/// What a path through a collection names: the thing's id, and the path below it ("" for the thing itself).
/// Every part below must be a plain name: no "", ".", "..", nothing hidden.
fn parts(path: &str) -> Option<(&str, &str)> {
    let p = path.strip_prefix('/').unwrap_or(path);
    let (id, rest) = p.split_once('/').unwrap_or((p, ""));
    if id.is_empty() || id.contains('\\') {
        return None;
    }
    if !rest.is_empty() && rest.split('/').any(|c| c.is_empty() || c == "." || c == ".." || hidden(c) || c.contains('\\') || model::is_own(c)) {
        return None;
    }
    Some((id, rest))
}

/// A thing of a collection, found for a request.
pub(crate) struct Reached {
    /// The place the thing is in, as its owner has it.
    pub place: Place,
    /// The thing itself, with links followed.
    pub top: PathBuf,
    /// What the request names: the thing, or something inside it.
    pub real: PathBuf,
    /// Someone else's collection, shared with the person asking.
    pub lent: bool,
    pub owner: User,
}

/// Finds what a path through a collection names (`/<thing>` or `/<thing>/<below>`), checked like every path of
/// a request: the thing is found again in its own place as the collection's owner sees it now (for a collection
/// shared with the person asking: as its owner, who must still see it), and what is below it stays inside it
/// after links are followed. Through someone else's collection nothing hidden is reached. Any no is "it isn't
/// there", the same for all.
pub(crate) fn reach(app: &App, user: &User, collection: &str, path: &str) -> Result<Reached, Answer> {
    let gone = || problem(404, "That isn't there any more.");
    let (id, rest) = parts(path).ok_or_else(gone)?;
    let (owner, c, lent) = whose(app, user, collection).ok_or_else(gone)?;
    let k = c.things.iter().find(|k| k.id == id).cloned().ok_or_else(gone)?;
    if lent && k.path.split('/').any(hidden) {
        return Err(gone());
    }
    let mut places = Places::new();
    let Found::Here(top) = find(app, &owner, &mut places, &k) else { return Err(gone()) };
    let Some(Ok(place)) = places.remove(&k.root) else { return Err(gone()) };
    let real = if rest.is_empty() {
        top.clone()
    } else {
        if !top.is_dir() {
            return Err(gone());
        }
        let real = crate::share::inside(&top, &top.join(rest)).ok_or_else(gone)?;
        // (After links: still nothing hidden on the way.)
        if real.strip_prefix(&top).map(|r| r.components().any(|c| hidden(&c.as_os_str().to_string_lossy()))).unwrap_or(true) {
            return Err(gone());
        }
        real
    };
    Ok(Reached { place, top, real, lent, owner })
}

/// The place and real path of a thing of an open collection, as the page names it while it is shown (the
/// place `ROOT_MARK` + the collection's id, the path "/" + the thing's id, and what is below it). In the
/// person's own collections: the thing's own place. In a collection shared with them: a place of its own,
/// made for this request, whose top is the thing (nothing above it is named, nothing outside it reached), that
/// can't be written, and whose id is the collection's mark (`api::Place::lent`).
pub(crate) fn thing_at(app: &App, user: &User, collection: &str, path: &str) -> Result<(Place, PathBuf), Answer> {
    let r = reach(app, user, collection, path)?;
    if !r.lent {
        return Ok((r.place, r.real));
    }
    let root = accounts::Root {
        id: format!("{ROOT_MARK}{collection}"),
        name: model::shown_name(&r.top),
        kind: RootKind::Shared,
        folder: r.top.clone(),
        writable: false,
        owner: r.owner.id.clone(),
        owner_name: r.owner.shown_name().to_string(),
        owner_home: r.owner.home.clone(),
    };
    Ok((Place { root, folder: r.top, base: r.place.base, comments: false }, r.real))
}

// ───────────────────────── the requests ─────────────────────────

fn views(app: &App, user: &User, book: &Book, has: Option<&(String, String)>) -> Vec<CollectionView> {
    let grants = crate::collection_share::grants(app, user);
    let mut v: Vec<CollectionView> = book
        .collections
        .iter()
        .map(|c| CollectionView {
            id: c.id.clone(),
            name: c.name.clone(),
            count: c.things.iter().filter(|k| !k.aside()).count(),
            has: has.is_some_and(|(r, p)| c.things.iter().any(|k| &k.root == r && &k.path == p)),
            from: String::new(),
            shared_with: grants.iter().filter(|(id, _)| *id == c.id).map(|(_, g)| g.clone()).collect(),
        })
        .collect();
    // Collections others share with the person, after their own (one of their own by the same id stays the
    // one meant).
    for (owner, id) in crate::collection_share::given(app, user) {
        if v.iter().any(|c| c.id == id) {
            continue;
        }
        if let Some(c) = load(&owner.home).collections.into_iter().find(|c| c.id == id) {
            let count = c.things.iter().filter(|k| !k.aside() && !k.path.split('/').any(hidden)).count();
            v.push(CollectionView { id, name: c.name, count, has: false, from: owner.shown_name().to_string(), shared_with: Vec::new() });
        }
    }
    v
}

/// The person's collections, and those shared with them; with a thing (`root`, `path`), which of their own
/// hold it.
pub(crate) fn list_of(app: &App, user: &User, thing: Option<Thing>) -> Vec<CollectionView> {
    let has = thing.and_then(|t| kept_form(app, user, &t).ok());
    views(app, user, &load(&user.home), has.as_ref())
}

fn things_word(n: usize) -> String {
    if n == 1 {
        "1 thing".into()
    } else {
        format!("{n} things")
    }
}

/// Adds things to a collection (each once); says how many were new.
fn add_to(c: &mut Collection, found: &[(String, String)]) -> Result<usize, Answer> {
    let mut new = 0;
    for (root, path) in found {
        if c.things.iter().any(|k| &k.root == root && &k.path == path) {
            continue;
        }
        if c.things.len() >= MOST_THINGS {
            return Err(problem(400, &format!("A collection holds at most {MOST_THINGS} things, and \"{}\" is full. Take some out first.", c.name)));
        }
        c.things.push(Kept { id: accounts::new_id("t"), root: root.clone(), path: path.clone() });
        new += 1;
    }
    Ok(new)
}

fn taken(book: &Book, name: &str, except: &str) -> bool {
    book.collections.iter().any(|c| c.id != except && c.name.to_lowercase() == name.to_lowercase())
}

/// Makes, renames, removes, adds to or takes out of one of the person's own collections.
pub(crate) fn change(app: &App, user: &User, op: CollectionOp) -> Result<CollectionDone, Answer> {
    let bad = |text: String| problem(400, &text);
    let own = |id: &str| load(&user.home).collections.into_iter().find(|c| c.id == id);
    // Someone else's collection shared with the person: nothing of it changes, but leaving it.
    let about = match &op {
        CollectionOp::Make { .. } => None,
        CollectionOp::Rename { id, .. } | CollectionOp::Remove { id } | CollectionOp::Add { id, .. } | CollectionOp::TakeOut { id, .. } | CollectionOp::Share { id, .. } | CollectionOp::Leave { id } => Some(id.clone()),
    };
    if let Some(id) = about.filter(|id| own(id).is_none()) {
        if crate::collection_share::lender(app, user, &id).is_none() {
            return Err(problem(404, NO_COLLECTION));
        }
        if !matches!(op, CollectionOp::Leave { .. }) {
            return Err(problem(403, LOOK_ONLY));
        }
        let name = crate::collection_share::leave(app, user, &id)?;
        return Ok(CollectionDone { text: format!("\"{name}\" left your list. Its owner keeps it."), id, list: views(app, user, &load(&user.home), None) });
    }
    match op {
        CollectionOp::Leave { .. } => return Err(bad("This is your own collection. To take it away, remove it.".into())),
        CollectionOp::Share { id, grants } => {
            let c = own(&id).ok_or_else(|| problem(404, NO_COLLECTION))?;
            let text = crate::collection_share::set(app, user, &id, &c.name, &grants)?;
            return Ok(CollectionDone { text, id, list: views(app, user, &load(&user.home), None) });
        }
        _ => {}
    }
    // (Kept in the person's own files: never written under a mounted source that is away, homes.rs.)
    crate::homes::ready(&app.accounts, user).map_err(|e| problem(503, &e))?;
    // The name of a collection removed (its shares end with it).
    let mut removed = None;
    // Things are found before the collections are locked (finding them can wait for the accounts).
    let found = |things: &[Thing]| -> Result<Vec<(String, String)>, Answer> {
        if things.len() > MOST_THINGS {
            return Err(problem(400, &format!("At most {MOST_THINGS} things can be added at once.")));
        }
        things.iter().map(|t| kept_form(app, user, t)).collect()
    };
    let r: Result<Result<(String, String), Answer>, String> = match op {
        CollectionOp::Make { name, things } => {
            let name = clean_name(&name).map_err(bad)?;
            let found = found(&things)?;
            with(&user.home, |book| {
                if book.collections.len() >= MOST_COLLECTIONS {
                    return (false, Err(bad(format!("You have {MOST_COLLECTIONS} collections, the most there can be. Remove one first."))));
                }
                if taken(book, &name, "") {
                    return (false, Err(bad(format!("You already have a collection called \"{name}\"."))));
                }
                let mut c = Collection { id: accounts::new_id("k"), name: name.clone(), made: model::now(), things: Vec::new() };
                if let Err(a) = add_to(&mut c, &found) {
                    return (false, Err(a));
                }
                let (id, n) = (c.id.clone(), c.things.len());
                book.collections.push(c);
                let text = if n == 0 { format!("Made \"{name}\"") } else { format!("Made \"{name}\" with {}", things_word(n)) };
                (true, Ok((id, text)))
            })
        }
        CollectionOp::Rename { id, name } => {
            let name = clean_name(&name).map_err(bad)?;
            with(&user.home, |book| {
                if taken(book, &name, &id) {
                    return (false, Err(bad(format!("You already have a collection called \"{name}\"."))));
                }
                match book.collections.iter_mut().find(|c| c.id == id) {
                    None => (false, Err(problem(404, NO_COLLECTION))),
                    Some(c) => {
                        c.name = name.clone();
                        (true, Ok((id.clone(), "Renamed".to_string())))
                    }
                }
            })
        }
        CollectionOp::Remove { id } => with(&user.home, |book| match book.collections.iter().position(|c| c.id == id) {
            None => (false, Err(problem(404, NO_COLLECTION))),
            Some(i) => {
                let c = book.collections.remove(i);
                removed = Some(c.name.clone());
                (true, Ok((id.clone(), format!("Removed \"{}\". The files stay where they are.", c.name))))
            }
        }),
        CollectionOp::Add { id, things } => {
            let found = found(&things)?;
            with(&user.home, |book| match book.collections.iter_mut().find(|c| c.id == id) {
                None => (false, Err(problem(404, NO_COLLECTION))),
                Some(c) => match add_to(c, &found) {
                    Err(a) => (false, Err(a)),
                    Ok(0) => (false, Ok((id.clone(), format!("Already in \"{}\"", c.name)))),
                    Ok(n) => (true, Ok((id.clone(), format!("Added {} to \"{}\"", things_word(n), c.name)))),
                },
            })
        }
        CollectionOp::TakeOut { id, things } => with(&user.home, |book| match book.collections.iter_mut().find(|c| c.id == id) {
            None => (false, Err(problem(404, NO_COLLECTION))),
            Some(c) => {
                let before = c.things.len();
                c.things.retain(|k| !things.contains(&k.id));
                let n = before - c.things.len();
                (n > 0, Ok((id.clone(), format!("Took {} out of \"{}\"", things_word(n), c.name))))
            }
        }),
        // (Answered above.)
        CollectionOp::Share { .. } | CollectionOp::Leave { .. } => Ok(Err(problem(400, "Not here."))),
    };
    let (id, text) = r.map_err(|e| problem(500, &format!("Your collections couldn't be kept: {e}")))??;
    if let Some(name) = removed {
        crate::collection_share::ended(app, user, &id, &name);
    }
    Ok(CollectionDone { text, id, list: views(app, user, &load(&user.home), None) })
}

/// One of the person's collections, or one shared with them, with what is there and may be seen now; with
/// `inside` (`/<thing>/...`), what is in that folder of it. In their own: what is gone, or no longer reachable
/// by them, is left out and taken out of the collection (what can't be reached only for now, like a mount that
/// is away, is left out but kept). In someone else's: what its owner can't see now is left out and nothing is
/// changed; where a thing is kept isn't told.
pub(crate) fn open(app: &App, user: &User, id: &str, inside: &str) -> Result<CollectionShown, Answer> {
    let (owner, c, lent) = whose(app, user, id).ok_or_else(|| problem(404, NO_COLLECTION))?;
    let from = if lent { owner.shown_name().to_string() } else { String::new() };
    if !inside.is_empty() {
        return open_folder(app, user, id, inside, c.name, from);
    }
    let mut places = Places::new();
    let mut items = Vec::new();
    let mut dead = Vec::new();
    for k in c.things.iter().filter(|k| !k.aside()) {
        if lent && k.path.split('/').any(hidden) {
            continue;
        }
        match find(app, &owner, &mut places, k) {
            Found::Here(real) => {
                let Some(Ok(p)) = places.get(&k.root) else { continue };
                let Some(mut entry) = Entry::from_path(&real) else {
                    dead.push(k.id.clone());
                    continue;
                };
                entry.path = PathBuf::from(format!("/{}", k.id));
                let item = if lent {
                    CollectionItem { thing: k.id.clone(), root: String::new(), path: String::new(), place: String::new(), entry }
                } else {
                    CollectionItem { thing: k.id.clone(), root: p.root.id.clone(), path: format!("/{}", k.path), place: where_words(p, &real), entry }
                };
                items.push(item);
            }
            Found::Gone => dead.push(k.id.clone()),
            Found::Away => {}
        }
    }
    if !dead.is_empty() && !lent {
        // From what is kept now (something may have been added meanwhile), only these go.
        let r = with(&user.home, |book| match book.collections.iter_mut().find(|c| c.id == id) {
            Some(c) => {
                c.things.retain(|k| !dead.contains(&k.id));
                (true, ())
            }
            None => (false, ()),
        });
        if let Err(e) = r {
            eprintln!("fileflop: a collection couldn't be tidied: {e}");
        }
    }
    Ok(CollectionShown { id: c.id, name: c.name, items, from, inside: String::new(), trail: Vec::new() })
}

/// What is in a folder of a collection (`inside`: `/<thing>/...`), found like everything read through it
/// (`reach`). Nothing hidden, no link that leads out of the thing.
fn open_folder(app: &App, user: &User, id: &str, inside: &str, name: String, from: String) -> Result<CollectionShown, Answer> {
    let r = reach(app, user, id, inside)?;
    if !r.real.is_dir() {
        return Err(problem(404, "That folder isn't there any more."));
    }
    let inside = inside.trim_end_matches('/').to_string();
    let mut items = Vec::new();
    for mut entry in model::list_dir(&r.real, false) {
        let Some(real) = crate::share::inside(&r.top, &entry.path) else { continue };
        let (root, path, place) = if r.lent { Default::default() } else { (r.place.root.id.clone(), r.place.virt(&real).to_string_lossy().to_string(), where_words(&r.place, &real)) };
        entry.path = PathBuf::from(format!("{inside}/{}", entry.name));
        items.push(CollectionItem { thing: String::new(), root, path, place, entry });
    }
    let mut trail = vec![model::shown_name(&r.top)];
    let below = parts(&inside).map(|(_, rest)| rest).unwrap_or_default();
    trail.extend(below.split('/').filter(|c| !c.is_empty()).map(String::from));
    Ok(CollectionShown { id: id.to_string(), name, items, from, inside, trail })
}

/// `GET /api/collections` (with `root` and `path`: which hold that thing)
pub fn list(req: Request, app: &App, user: &User) {
    let q = |n: &str| http::query(&req, n).unwrap_or_default();
    let thing = (!q("root").is_empty()).then(|| Thing { root: q("root"), path: q("path") });
    let v = list_of(app, user, thing);
    respond(req, json(&v));
}

/// `GET /api/collection?id=&path=`
pub fn show(req: Request, app: &App, user: &User) {
    let id = http::query(&req, "id").unwrap_or_default();
    let inside = http::query(&req, "path").unwrap_or_default();
    match open(app, user, &id, &inside) {
        Ok(v) => respond(req, json(&v)),
        Err(a) => respond(req, a),
    }
}

/// `POST /api/collection`
pub fn post(mut req: Request, app: &App, user: &User) {
    let body: CollectionOp = match read_json(&mut req) {
        Ok(b) => b,
        Err(a) => return respond(req, a),
    };
    match change(app, user, body) {
        Ok(v) => respond(req, json(&v)),
        Err(a) => respond(req, a),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::{Accounts, Role, Section};
    use fileflop_shared::api::{Op, OpRequest};

    struct Scratch(PathBuf);
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn app_with(a: Accounts) -> App {
        App {
            accounts: crate::http::Lock::new(a),
            settings: crate::http::Lock::new(Default::default()),
            sessions: crate::http::Lock::new(Default::default()),
            pending: crate::http::Lock::new(Default::default()),
            found: Default::default(),
            hub: Default::default(),
            pads: Default::default(),
            web_dir: PathBuf::new(),
            public_url: "http://localhost:8080".into(),
            mail: Default::default(),
            search: Default::default(),
            convert: Default::default(),
            keys: Default::default(),
        }
    }

    fn status(a: Answer) -> u16 {
        a.status_code().0
    }

    fn ch(app: &App, u: &User, op: CollectionOp) -> Result<CollectionDone, u16> {
        change(app, u, op).map_err(status)
    }

    fn thing(root: &str, path: &str) -> Thing {
        Thing { root: root.into(), path: path.into() }
    }

    fn make(app: &App, u: &User, name: &str, things: Vec<Thing>) -> String {
        ch(app, u, CollectionOp::Make { name: name.into(), things }).unwrap().id
    }

    /// The names of what an open collection shows, with where each one is.
    fn shown(app: &App, u: &User, id: &str) -> Vec<(String, String)> {
        let mut v: Vec<(String, String)> = open(app, u, id, "").map_err(status).unwrap().items.into_iter().map(|i| (i.path, i.place)).collect();
        v.sort();
        v
    }

    fn paths(app: &App, u: &User, id: &str) -> Vec<String> {
        shown(app, u, id).into_iter().map(|(p, _)| p).collect()
    }

    fn kept(u: &User, id: &str) -> Vec<(String, String)> {
        let book = load(&u.home);
        book.collections.iter().find(|c| c.id == id).map(|c| c.things.iter().map(|k| (k.root.clone(), k.path.clone())).collect()).unwrap_or_default()
    }

    fn file_op(app: &App, u: &User, root: &str, o: Op) {
        let r = crate::api::do_op(app, u, OpRequest { root: root.into(), op: o }, &mut Default::default());
        assert!(r.as_ref().map(|r| r.problems.is_empty()).unwrap_or(false), "{:?}", r.map(|r| r.problems).map_err(status));
    }

    fn trashed(app: &App, u: &User, home: &str) -> String {
        crate::api::place(app, u, home).ok().unwrap().meta().trash.last().unwrap().id.clone()
    }

    struct World {
        _keep: Scratch,
        d: PathBuf,
        app: App,
        alice: User,
        riley: User,
        home: String,
        riley_home: String,
        share: String,
    }

    fn world(tag: &str) -> World {
        let d = std::env::temp_dir().join(format!("fileflop-test-{}-collections-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let keep = Scratch(d.clone());
        let homes = d.join("homes");
        let mut a = Accounts::default();
        let alice = a.add_user("alice", "Alice", None, Role::Admin, None, &homes).unwrap();
        let riley = a.add_user("riley", "Riley", None, Role::Member, None, &homes).unwrap();
        for f in ["Projects/Inside", "Private", "Old", "Older"] {
            std::fs::create_dir_all(alice.home.join(f)).unwrap();
        }
        for (f, text) in [("Projects/plan.txt", "PLAN"), ("Projects/Inside/deep.txt", "DEEP"), ("Private/secret.txt", "SECRET"), ("Old/a.txt", "A"), ("Older/o.txt", "O")] {
            std::fs::write(alice.home.join(f), text).unwrap();
        }
        std::fs::create_dir_all(riley.home.join("Mine")).unwrap();
        std::fs::write(riley.home.join("Mine/r.txt"), "R").unwrap();
        std::fs::create_dir_all(d.join("team")).unwrap();
        std::fs::write(d.join("team/notes.txt"), "NOTES").unwrap();
        a.sections.push(Section { id: "s1".into(), name: "Team".into(), folder: d.join("team"), encrypt: false, sealed: false, writable: true, everyone: true, groups: Vec::new(), quota_mb: 0 });
        let share = a.give(&alice.id, "Projects", &riley.id, true).unwrap().id;
        let (home, riley_home) = (format!("home-{}", alice.id), format!("home-{}", riley.id));
        World { _keep: keep, d, app: app_with(a), alice, riley, home, riley_home, share }
    }

    #[test]
    fn make_rename_remove_add_and_take_out() {
        let w = world("basics");
        let (app, alice) = (&w.app, &w.alice);
        assert!(list_of(app, alice, None).is_empty());
        assert!(!file(&alice.home).exists(), "nothing is written before there is something to keep");
        let trip = make(app, alice, "  Trip ", vec![thing(&w.home, "/Old/a.txt"), thing("s1", "/notes.txt")]);
        let work = make(app, alice, "Work", Vec::new());
        let l = list_of(app, alice, None);
        assert_eq!(l.iter().map(|c| (c.name.as_str(), c.count)).collect::<Vec<_>>(), [("Trip", 2), ("Work", 0)]);
        assert_eq!(ch(app, alice, CollectionOp::Make { name: "trip".into(), things: Vec::new() }).unwrap_err(), 400, "a name once");
        assert_eq!(ch(app, alice, CollectionOp::Make { name: " ".into(), things: Vec::new() }).unwrap_err(), 400);
        assert_eq!(ch(app, alice, CollectionOp::Rename { id: work.clone(), name: "TRIP".into() }).unwrap_err(), 400);
        assert_eq!(ch(app, alice, CollectionOp::Rename { id: work.clone(), name: "Work things".into() }).unwrap().list[1].name, "Work things");
        assert_eq!(ch(app, alice, CollectionOp::Rename { id: trip.clone(), name: "trip".into() }).unwrap().list[0].name, "trip", "its own name in other letters");
        assert_eq!(ch(app, alice, CollectionOp::Rename { id: "k-none".into(), name: "x".into() }).unwrap_err(), 404);

        // Where each thing is, in words; things in a place's top say only the place.
        assert_eq!(shown(app, alice, &trip), [("/Old/a.txt".to_string(), "My files / Old".to_string()), ("/notes.txt".to_string(), "Team".to_string())]);
        let open_trip = open(app, alice, &trip, "").map_err(status).unwrap();
        let a = open_trip.items.iter().find(|i| i.path == "/Old/a.txt").unwrap();
        assert!(a.root == w.home && a.entry.name == "a.txt" && a.entry.size == 1 && !a.entry.is_dir && a.entry.path == PathBuf::from(format!("/{}", a.thing)));

        // Adding: each thing once; what isn't there, or a place's top, is refused.
        let d = ch(app, alice, CollectionOp::Add { id: trip.clone(), things: vec![thing(&w.home, "/Old/a.txt"), thing(&w.home, "/Projects"), thing(&w.home, "Projects/")] }).unwrap();
        assert_eq!((d.text.as_str(), d.list[0].count), ("Added 1 thing to \"trip\"", 3));
        assert_eq!(ch(app, alice, CollectionOp::Add { id: trip.clone(), things: vec![thing(&w.home, "/Old/a.txt")] }).unwrap().text, "Already in \"trip\"");
        assert_eq!(ch(app, alice, CollectionOp::Add { id: trip.clone(), things: vec![thing(&w.home, "/missing.txt")] }).unwrap_err(), 404);
        assert_eq!(ch(app, alice, CollectionOp::Add { id: trip.clone(), things: vec![thing(&w.home, "/")] }).unwrap_err(), 400);
        assert_eq!(ch(app, alice, CollectionOp::Add { id: trip.clone(), things: vec![thing("s1", "/../..")] }).unwrap_err(), 400, "\"..\" stays at the top");
        assert_eq!(ch(app, alice, CollectionOp::Add { id: trip.clone(), things: vec![thing(&w.home, "/.fileflop/collections.json")] }).unwrap_err(), 404);
        assert_eq!(ch(app, alice, CollectionOp::Add { id: "k-none".into(), things: vec![thing(&w.home, "/Old")] }).unwrap_err(), 404);
        assert_eq!(kept(alice, &trip).len(), 3, "a refused add changes nothing");
        // Things of the person's own home are kept under the home's mark; others under their place.
        assert!(kept(alice, &trip).contains(&(HOME.to_string(), "Projects".to_string())) && kept(alice, &trip).contains(&("s1".to_string(), "notes.txt".to_string())));

        // Which collections hold one thing (for the details panel).
        let has = |t: Thing| list_of(app, alice, Some(t)).into_iter().filter(|c| c.has).map(|c| c.name).collect::<Vec<_>>();
        assert_eq!(has(thing(&w.home, "/Projects")), ["trip"]);
        assert!(has(thing(&w.home, "/Private")).is_empty());
        assert!(has(thing(&w.home, "/nothing")).is_empty());

        // Taking out, by the ids the open collection gave.
        let ids: Vec<String> = open(app, alice, &trip, "").map_err(status).unwrap().items.iter().filter(|i| i.path != "/Projects").map(|i| i.thing.clone()).collect();
        let d = ch(app, alice, CollectionOp::TakeOut { id: trip.clone(), things: ids }).unwrap();
        assert_eq!((d.text.as_str(), d.list[0].count), ("Took 2 things out of \"trip\"", 1));
        assert_eq!(paths(app, alice, &trip), ["/Projects"]);
        assert!(alice.home.join("Old/a.txt").exists() && w.d.join("team/notes.txt").exists(), "the files stay where they are");

        // Removing: the collection goes, the files stay.
        assert_eq!(ch(app, alice, CollectionOp::Remove { id: trip.clone() }).unwrap().list.len(), 1);
        assert_eq!(open(app, alice, &trip, "").map_err(status).unwrap_err(), 404);
        assert_eq!(ch(app, alice, CollectionOp::Remove { id: trip.clone() }).unwrap_err(), 404);
        assert!(alice.home.join("Projects/plan.txt").exists());
    }

    #[test]
    fn things_of_the_home_follow_the_file() {
        let w = world("follow");
        let (app, alice) = (&w.app, &w.alice);
        let c = make(app, alice, "Follow", vec![thing(&w.home, "/Old/a.txt"), thing(&w.home, "/Old"), thing(&w.home, "/Older/o.txt")]);
        // Renamed; its folder renamed; moved.
        file_op(app, alice, &w.home, Op::Rename { path: "/Old/a.txt".into(), name: "b.txt".into() });
        assert_eq!(paths(app, alice, &c), ["/Old", "/Old/b.txt", "/Older/o.txt"]);
        file_op(app, alice, &w.home, Op::Rename { path: "/Old".into(), name: "New".into() });
        assert_eq!(paths(app, alice, &c), ["/New", "/New/b.txt", "/Older/o.txt"], "a name that only starts the same stays");
        file_op(app, alice, &w.home, Op::Move { paths: vec!["/New/b.txt".into()], target: "/Projects".into() });
        assert_eq!(paths(app, alice, &c), ["/New", "/Older/o.txt", "/Projects/b.txt"]);
        // Riley renames a folder inside the share: alice's things there follow too (they are in her home).
        file_op(app, &w.riley, &w.share, Op::Rename { path: "/b.txt".into(), name: "c.txt".into() });
        assert_eq!(paths(app, alice, &c), ["/New", "/Older/o.txt", "/Projects/c.txt"]);

        // The trash: not shown while there, nor counted, nor cleaned; back with a restore.
        file_op(app, alice, &w.home, Op::Trash { paths: vec!["/Projects/c.txt".into()] });
        assert_eq!(paths(app, alice, &c), ["/New", "/Older/o.txt"]);
        assert_eq!(list_of(app, alice, None)[0].count, 2);
        assert_eq!(kept(alice, &c).len(), 3, "put aside, not taken out");
        file_op(app, alice, &w.home, Op::Restore { id: trashed(app, alice, &w.home) });
        assert_eq!(paths(app, alice, &c), ["/New", "/Older/o.txt", "/Projects/c.txt"]);
        // In the trash again, and something new of the same name is made: the new one isn't in the
        // collection; the old one comes back under a free name, in it.
        file_op(app, alice, &w.home, Op::Trash { paths: vec!["/Projects/c.txt".into()] });
        std::fs::write(alice.home.join("Projects/c.txt"), "NEW").unwrap();
        assert_eq!(paths(app, alice, &c), ["/New", "/Older/o.txt"]);
        file_op(app, alice, &w.home, Op::Restore { id: trashed(app, alice, &w.home) });
        assert_eq!(paths(app, alice, &c), ["/New", "/Older/o.txt", "/Projects/c (2).txt"]);
        // Deleted for good: gone from the collection; a folder takes what was in it along.
        file_op(app, alice, &w.home, Op::Trash { paths: vec!["/Projects/c (2).txt".into(), "/New".into()] });
        let ids: Vec<String> = crate::api::place(app, alice, &w.home).ok().unwrap().meta().trash.iter().map(|t| t.id.clone()).collect();
        for id in ids {
            file_op(app, alice, &w.home, Op::Purge { id });
        }
        assert_eq!(kept(alice, &c), [(HOME.to_string(), "Older/o.txt".to_string())]);
        // Something gone by other means (another program) is left out and taken out when opened.
        std::fs::remove_file(alice.home.join("Older/o.txt")).unwrap();
        assert!(paths(app, alice, &c).is_empty());
        assert!(kept(alice, &c).is_empty());

        // Things in a section don't follow (they are looked at when opened), and no file is made there.
        let s = make(app, alice, "Team", vec![thing("s1", "/notes.txt")]);
        file_op(app, alice, "s1", Op::Rename { path: "/notes.txt".into(), name: "minutes.txt".into() });
        file_op(app, alice, "s1", Op::Trash { paths: vec!["/minutes.txt".into()] });
        let sid = crate::api::place(app, alice, "s1").ok().unwrap().meta().trash[0].id.clone();
        file_op(app, alice, "s1", Op::Restore { id: sid });
        assert!(!file(&w.d.join("team")).exists(), "no collections file in a section");
        assert!(paths(app, alice, &s).is_empty(), "renamed in a section: gone from the collection");
    }

    #[test]
    fn a_collection_shows_only_what_the_person_may_see() {
        let w = world("see");
        let (app, alice, riley) = (&w.app, &w.alice, &w.riley);
        let mine = make(app, alice, "Alice's", vec![thing(&w.home, "/Private/secret.txt")]);
        // Riley's own collection, with things of the share, riley's home and the section.
        let theirs = make(app, riley, "Riley's", vec![thing(&w.share, "/plan.txt"), thing(&w.share, "/Inside"), thing(&w.riley_home, "/Mine/r.txt"), thing("s1", "/notes.txt")]);
        assert_eq!(
            shown(app, riley, &theirs),
            [("/Inside".to_string(), "Projects (Alice's)".to_string()), ("/Mine/r.txt".to_string(), "My files / Mine".to_string()), ("/notes.txt".to_string(), "Team".to_string()), ("/plan.txt".to_string(), "Projects (Alice's)".to_string())]
        );
        // Another person can't open, change or read through alice's collection; theirs are their own.
        assert_eq!(open(app, riley, &mine, "").map_err(status).unwrap_err(), 404);
        for op in [
            CollectionOp::Rename { id: mine.clone(), name: "taken".into() },
            CollectionOp::Remove { id: mine.clone() },
            CollectionOp::Add { id: mine.clone(), things: vec![thing(&w.riley_home, "/Mine")] },
            CollectionOp::TakeOut { id: mine.clone(), things: kept_ids(alice, &mine) },
        ] {
            assert_eq!(ch(app, riley, op).unwrap_err(), 404);
        }
        assert_eq!(kept(alice, &mine).len(), 1);
        assert!(list_of(app, riley, None).iter().all(|c| c.id != mine));
        let secret = kept_ids(alice, &mine)[0].clone();
        let mark = |id: &str| format!("{ROOT_MARK}{id}");
        assert!(crate::api::place_and_path(app, alice, &mark(&mine), &format!("/{secret}")).is_ok(), "the owner reads it");
        assert_eq!(crate::api::place_and_path(app, riley, &mark(&mine), &format!("/{secret}")).map(|_| ()).map_err(status).unwrap_err(), 404);
        // Riley can't add alice's things they may not see.
        assert_eq!(ch(app, riley, CollectionOp::Add { id: theirs.clone(), things: vec![thing(&w.home, "/Private/secret.txt")] }).unwrap_err(), 404);
        assert_eq!(ch(app, riley, CollectionOp::Add { id: theirs.clone(), things: vec![thing(&w.share, "/../Private/secret.txt")] }).unwrap_err(), 404);

        // Reading a thing of an open collection: one id, nothing more, nothing else.
        let plan = open(app, riley, &theirs, "").map_err(status).unwrap().items.into_iter().find(|i| i.path == "/plan.txt").unwrap().thing;
        let (p, real) = crate::api::place_and_path(app, riley, &mark(&theirs), &format!("/{plan}")).map_err(status).unwrap();
        assert!(p.root.id == w.share && real.ends_with("Projects/plan.txt"));
        for bad in [format!("/{plan}/.."), format!("/{plan}/x"), format!("/{plan}/../.."), "/".to_string(), "/t-none".to_string(), "/../Private".to_string()] {
            assert_eq!(crate::api::place_and_path(app, riley, &mark(&theirs), &bad).map(|_| ()).map_err(status).unwrap_err(), 404, "{bad}");
        }
        assert_eq!(crate::api::place_and_path(app, riley, &mark("k-none"), &format!("/{plan}")).map(|_| ()).map_err(status).unwrap_err(), 404);
        // Changing and listing never go through a collection.
        for o in [Op::Rename { path: format!("/{plan}").into(), name: "x.txt".into() }, Op::Trash { paths: vec![format!("/{plan}").into()] }] {
            let r = crate::api::do_op(app, riley, OpRequest { root: mark(&theirs), op: o }, &mut Default::default());
            assert_eq!(r.map(|_| ()).map_err(status).unwrap_err(), 404);
        }
        assert!(crate::api::place(app, riley, &mark(&theirs)).is_err(), "no listing, no upload: not a place");

        // A trashed thing of the home: not readable through the collection while it is there.
        let alices = make(app, alice, "Old", vec![thing(&w.home, "/Old/a.txt")]);
        let a = kept_ids(alice, &alices)[0].clone();
        file_op(app, alice, &w.home, Op::Trash { paths: vec!["/Old/a.txt".into()] });
        assert_eq!(crate::api::place_and_path(app, alice, &mark(&alices), &format!("/{a}")).map(|_| ()).map_err(status).unwrap_err(), 404);

        // The share ends: its things disappear from riley's collection and are taken out of the file; the rest stays.
        app.accounts.lock().unwrap().end_share(&alice.id, &w.share).unwrap();
        assert_eq!(paths(app, riley, &theirs), ["/Mine/r.txt", "/notes.txt"]);
        assert_eq!(kept(riley, &theirs).len(), 2);
        assert_eq!(crate::api::place_and_path(app, riley, &mark(&theirs), &format!("/{plan}")).map(|_| ()).map_err(status).unwrap_err(), 404);
    }

    fn kept_ids(u: &User, id: &str) -> Vec<String> {
        load(&u.home).collections.iter().find(|c| c.id == id).map(|c| c.things.iter().map(|k| k.id.clone()).collect()).unwrap_or_default()
    }

    #[test]
    fn made_up_things_give_nothing_and_old_files_load() {
        let w = world("crafted");
        let (app, alice, riley) = (&w.app, &w.alice, &w.riley);
        // Riley's file, written by hand: things that lead out, into alice's home, into Fileflop's own
        // folder, or to a place's top. None is shown; each is taken out when opened, except what waits
        // in the trash. An older file without `made`, with a field Fileflop doesn't know, loads.
        let far = alice.home.join("Private/secret.txt").to_string_lossy().to_string();
        let alice_home = format!("home-{}", alice.id);
        let crafted = serde_json::json!({ "collections": [ { "id": "k1", "name": "Made up", "colour": "red", "things": [
            { "id": "t1", "root": HOME, "path": "../alice/Private/secret.txt" },
            { "id": "t2", "root": HOME, "path": "Mine/../../alice/Private/secret.txt" },
            { "id": "t3", "root": alice_home, "path": "Private/secret.txt" },
            { "id": "t4", "root": &w.share, "path": "../Private/secret.txt" },
            { "id": "t5", "root": &w.share, "path": far },
            { "id": "t6", "root": HOME, "path": "" },
            { "id": "t7", "root": &w.share, "path": "." },
            { "id": "t8", "root": "s-none", "path": "notes.txt" },
            { "id": "t9", "root": HOME, "path": ".fileflop/trash/abc/x" },
            { "id": "t10", "root": HOME, "path": "Mine/r.txt" },
            { "id": "t11", "root": &w.share, "path": "/plan.txt" },
            { "id": "t12", "root": HOME, "path": ".fileflop/collections.json" }
        ] } ] });
        std::fs::create_dir_all(riley.home.join(OWN_DIR)).unwrap();
        std::fs::write(file(&riley.home), crafted.to_string()).unwrap();
        let l = list_of(app, riley, None);
        assert_eq!((l[0].name.as_str(), l[0].count), ("Made up", 10), "what waits in the trash isn't counted (t9, t12)");
        let s = open(app, riley, "k1", "").map_err(status).unwrap();
        assert_eq!(s.items.iter().map(|i| i.path.as_str()).collect::<Vec<_>>(), ["/Mine/r.txt"]);
        for i in &s.items {
            assert!(!i.place.contains("Private"));
        }
        assert_eq!(kept_ids(riley, "k1"), ["t9", "t10", "t12"], "the made-up ones are taken out");
        for t in ["t1", "t3", "t4", "t5", "t9", "t12"] {
            assert!(crate::api::place_and_path(app, riley, &format!("{ROOT_MARK}k1"), &format!("/{t}")).is_err(), "{t}");
        }
        // A collections file that can't be read at all counts as none (and isn't overwritten by a read).
        std::fs::write(file(&riley.home), "not json").unwrap();
        assert!(list_of(app, riley, None).is_empty());
        assert_eq!(std::fs::read_to_string(file(&riley.home)).unwrap(), "not json");
    }

    #[test]
    fn limits() {
        let w = world("limits");
        let (app, alice) = (&w.app, &w.alice);
        let long = "x".repeat(MOST_NAME_CHARS + 1);
        assert_eq!(ch(app, alice, CollectionOp::Make { name: long, things: Vec::new() }).unwrap_err(), 400);
        assert!(ch(app, alice, CollectionOp::Make { name: "é".repeat(MOST_NAME_CHARS), things: Vec::new() }).is_ok());
        // Seeded close to the ends.
        let mut book = load(&alice.home);
        for i in book.collections.len()..MOST_COLLECTIONS - 1 {
            book.collections.push(Collection { id: format!("k{i}"), name: format!("C{i}"), made: 0, things: Vec::new() });
        }
        book.collections[1].things = (0..MOST_THINGS - 1).map(|i| Kept { id: format!("t{i}"), root: HOME.into(), path: format!("f{i}") }).collect();
        save(&alice.home, &book).unwrap();
        let last = make(app, alice, "Last", Vec::new());
        assert_eq!(list_of(app, alice, None).len(), MOST_COLLECTIONS);
        let e = change(app, alice, CollectionOp::Make { name: "One too many".into(), things: Vec::new() }).map(|_| ()).unwrap_err();
        assert_eq!(status(e), 400);
        let full = book.collections[1].id.clone();
        assert_eq!(ch(app, alice, CollectionOp::Add { id: full.clone(), things: vec![thing(&w.home, "/Old/a.txt")] }).unwrap().list[1].count, MOST_THINGS);
        assert_eq!(ch(app, alice, CollectionOp::Add { id: full.clone(), things: vec![thing(&w.home, "/Old")] }).unwrap_err(), 400);
        assert_eq!(ch(app, alice, CollectionOp::Add { id: full.clone(), things: vec![thing(&w.home, "/Old/a.txt")] }).unwrap().text, "Already in \"C1\"", "what is in already doesn't count");
        let many: Vec<Thing> = (0..=MOST_THINGS).map(|_| thing(&w.home, "/Old")).collect();
        assert_eq!(ch(app, alice, CollectionOp::Add { id: last, things: many }).unwrap_err(), 400);
    }
}
