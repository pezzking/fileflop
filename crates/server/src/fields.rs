//! Fields of one's own on files, on the server: admins define the sets (kept with the server's settings),
//! people give a file a set and type its values (kept with the file's other notes, `Meta::fields`, so they
//! follow renames, moves and the trash like a rating). Every value is checked here (`fields::check_value`).

use crate::accounts::{Accounts, User};
use crate::http::{problem, Answer, App};
use crate::model::OWN_DIR;
use crate::store;
use fileflop_shared::fields::{self, FieldSet};
use std::collections::BTreeMap;
use std::path::PathBuf;

fn bad(text: impl AsRef<str>) -> Answer {
    problem(400, text.as_ref())
}

/// A set new or changed, by an admin.
pub fn save_set(app: &App, user: &User, sent: FieldSet) -> Result<(), Answer> {
    if !user.is_admin() {
        return Err(problem(403, "You may not do that."));
    }
    let mut settings = app.settings.lock().unwrap();
    let mut s = settings.clone();
    let at = if sent.id.is_empty() {
        None
    } else {
        Some(s.field_sets.iter().position(|x| x.id == sent.id).ok_or_else(|| problem(404, "That set isn't there any more."))?)
    };
    let mut set = fields::clean_set(sent, at.map(|i| &s.field_sets[i]), || crate::accounts::new_id("f")).map_err(bad)?;
    if s.field_sets.iter().enumerate().any(|(i, x)| Some(i) != at && x.name.to_lowercase() == set.name.to_lowercase()) {
        return Err(bad(format!("There is a set called \"{}\" already.", set.name)));
    }
    match at {
        Some(i) => s.field_sets[i] = set,
        None => {
            if s.field_sets.len() >= fields::MAX_SETS {
                return Err(bad(format!("At most {} sets.", fields::MAX_SETS)));
            }
            set.id = crate::accounts::new_id("fs");
            s.field_sets.push(set);
        }
    }
    store::save_settings(&s).map_err(|e| problem(500, &e))?;
    *settings = s;
    Ok(())
}

/// Takes a set away. Gives back where notes about files are kept, for `forget` to take its values out of
/// (said after the accounts are let go of).
pub fn remove_set(app: &App, user: &User, id: &str, accounts: &Accounts) -> Result<Vec<PathBuf>, Answer> {
    if !user.is_admin() {
        return Err(problem(403, "You may not do that."));
    }
    let mut settings = app.settings.lock().unwrap();
    let mut s = settings.clone();
    let before = s.field_sets.len();
    s.field_sets.retain(|x| x.id != id);
    if s.field_sets.len() == before {
        return Err(problem(404, "That set isn't there any more."));
    }
    store::save_settings(&s).map_err(|e| problem(500, &e))?;
    *settings = s;
    Ok(noted_folders(accounts))
}

/// Every folder Fileflop keeps notes about files in now: the homes, the shared sections, the mounted
/// folders (only those that have notes already; nothing is made anywhere).
fn noted_folders(a: &Accounts) -> Vec<PathBuf> {
    let mut all: Vec<PathBuf> = a.users.iter().map(|u| u.home.clone()).collect();
    all.extend(a.sections.iter().map(|s| s.folder.clone()));
    all.extend(a.mounts.iter().filter(|m| !m.kind.is_remote()).map(|m| m.folder.clone()));
    let mut seen = Vec::new();
    for f in all {
        if !f.join(OWN_DIR).join("meta.json").is_file() {
            continue;
        }
        let f = f.canonicalize().unwrap_or(f);
        if !seen.contains(&f) {
            seen.push(f);
        }
    }
    seen
}

/// The values of a removed set leave the notes of every folder given.
pub fn forget(folders: &[PathBuf], set: &str) {
    for f in folders {
        let has = store::Meta::load(f).fields.values().any(|v| v.contains_key(set));
        if has {
            // (Notes that can't be read keep the values: the log says which.)
            let _ = crate::with_meta(f, |meta| {
                for v in meta.fields.values_mut() {
                    v.remove(set);
                }
                meta.fields.retain(|_, v| !v.is_empty());
            });
        }
    }
}

/// A file's set and values, as sent (`Op::Fields`), checked and kept in the notes of `base` under `rel`.
/// The caller has checked the place may be changed and found the file in it.
pub fn give(app: &App, base: &std::path::Path, rel: &str, is_dir: bool, set: &str, values: BTreeMap<String, String>, remove: bool) -> Result<String, Answer> {
    if is_dir {
        return Err(bad("Details are for files."));
    }
    if remove {
        crate::with_meta(base, |meta| {
            if let Some(v) = meta.fields.get_mut(rel) {
                v.remove(set);
                if v.is_empty() {
                    meta.fields.remove(rel);
                }
            }
        })
        .map_err(|e| problem(500, &e))?;
        return Ok("Details taken away".into());
    }
    let sets = app.settings.lock().unwrap().field_sets.clone();
    let s = sets.iter().find(|x| x.id == set).ok_or_else(|| problem(404, "That set of fields isn't there any more."))?;
    let mut checked = Vec::new();
    for (id, value) in values {
        let f = s.field(&id).filter(|f| !f.removed).ok_or_else(|| bad("That field isn't in the set any more."))?;
        checked.push((id, fields::check_value(f, &value).map_err(bad)?));
    }
    crate::with_meta(base, |meta| {
        let kept = meta.fields.entry(rel.to_string()).or_default().entry(set.to_string()).or_default();
        for (id, v) in checked {
            if v.is_empty() {
                kept.remove(&id);
            } else {
                kept.insert(id, v);
            }
        }
    })
    .map_err(|e| problem(500, &e))?;
    Ok("Details saved".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::{Accounts, Role, Section};
    use crate::store::Meta;
    use fileflop_shared::api::{Op, OpRequest};
    use fileflop_shared::fields::{Field, FieldKind};

    struct Scratch(PathBuf);
    impl Drop for Scratch {
        fn drop(&mut self) {
            store::TEST_ROOT.with(|r| *r.borrow_mut() = None);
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

    fn op(app: &App, u: &User, root: &str, o: Op) -> Result<(), u16> {
        crate::api::do_op(app, u, OpRequest { root: root.into(), op: o }, &mut Default::default()).map(|_| ()).map_err(status)
    }

    fn fields_op(app: &App, u: &User, root: &str, path: &str, set: &str, values: &[(&str, &str)]) -> Result<(), u16> {
        let values = values.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        op(app, u, root, Op::Fields { path: path.into(), set: set.into(), values, remove: false })
    }

    fn invoice() -> FieldSet {
        let f = |name: &str, kind: FieldKind, choices: &[&str]| Field { id: String::new(), name: name.into(), kind, choices: choices.iter().map(|c| c.to_string()).collect(), removed: false };
        FieldSet {
            id: String::new(),
            name: "Invoice".into(),
            endings: vec!["pdf".into()],
            fields: vec![f("Number", FieldKind::Text, &[]), f("Date", FieldKind::Date, &[]), f("Amount", FieldKind::Number, &[]), f("Paid", FieldKind::YesNo, &[]), f("State", FieldKind::Choice, &["Open", "Done"])],
        }
    }

    struct World {
        _keep: Scratch,
        app: App,
        alice: User,
        riley: User,
        home: String,
        set: FieldSet,
        id: BTreeMap<String, String>,
    }

    fn world(tag: &str) -> World {
        let d = std::env::temp_dir().join(format!("fileflop-test-{}-fields-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        store::TEST_ROOT.with(|r| *r.borrow_mut() = Some(d.clone()));
        let keep = Scratch(d.clone());
        let homes = d.join("homes");
        let mut a = Accounts::default();
        let alice = a.add_user("alice", "Alice", None, Role::Admin, None, &homes).unwrap();
        let riley = a.add_user("riley", "Riley", None, Role::Member, None, &homes).unwrap();
        for f in ["Bills", "Old", "Shared/Ro", "Shared/Rw"] {
            std::fs::create_dir_all(alice.home.join(f)).unwrap();
        }
        for f in ["Bills/a.pdf", "Old/b.pdf", "Shared/Ro/c.pdf", "Shared/Rw/d.pdf"] {
            std::fs::write(alice.home.join(f), "PDF").unwrap();
        }
        std::fs::create_dir_all(d.join("look")).unwrap();
        std::fs::write(d.join("look/e.pdf"), "PDF").unwrap();
        // A section everyone may only look at (admins may change it).
        a.sections.push(Section { id: "look".into(), name: "Look".into(), folder: d.join("look"), encrypt: false, sealed: false, writable: false, everyone: true, groups: Vec::new(), quota_mb: 0 });
        a.give(&alice.id, "Shared/Ro", &riley.id, false).unwrap();
        a.give(&alice.id, "Shared/Rw", &riley.id, true).unwrap();
        let app = app_with(a);
        save_set(&app, &alice, invoice()).map_err(status).unwrap();
        let set = app.settings.lock().unwrap().field_sets[0].clone();
        let id = set.fields.iter().map(|f| (f.name.clone(), f.id.clone())).collect();
        let home = format!("home-{}", alice.id);
        World { _keep: keep, app, alice, riley, home, set, id }
    }

    fn kept(u: &User, rel: &str, set: &str, field: &str) -> Option<String> {
        Meta::load(&u.home).fields.get(rel)?.get(set)?.get(field).cloned()
    }

    #[test]
    fn values_are_checked_and_kept() {
        let w = world("checked");
        let (app, alice, s) = (&w.app, &w.alice, &w.set.id);
        let n = |name: &str| w.id[name].as_str();
        fields_op(app, alice, &w.home, "/Bills/a.pdf", s, &[(n("Number"), "2026-014"), (n("Date"), "2027-03-31"), (n("Amount"), "12.50"), (n("Paid"), "Yes"), (n("State"), "open")]).unwrap();
        assert_eq!(kept(alice, "Bills/a.pdf", s, n("Paid")).as_deref(), Some("yes"));
        assert_eq!(kept(alice, "Bills/a.pdf", s, n("State")).as_deref(), Some("Open"), "the list's own spelling");
        for (field, value) in [("Amount", "twelve"), ("Amount", "NaN"), ("Date", "2027-02-30"), ("Date", "31.03.2027"), ("Paid", "maybe"), ("State", "Lost")] {
            assert_eq!(fields_op(app, alice, &w.home, "/Bills/a.pdf", s, &[(n(field), value)]), Err(400), "{field}: {value}");
        }
        assert_eq!(fields_op(app, alice, &w.home, "/Bills/a.pdf", s, &[(n("Number"), &"x".repeat(501))]), Err(400), "too long");
        assert_eq!(fields_op(app, alice, &w.home, "/Bills/a.pdf", s, &[("nothing", "1")]), Err(400), "a field not in the set");
        assert_eq!(fields_op(app, alice, &w.home, "/Bills/a.pdf", "nothing", &[]), Err(404), "a set that isn't there");
        assert_eq!(fields_op(app, alice, &w.home, "/Bills", s, &[]), Err(400), "a folder");
        assert_eq!(fields_op(app, alice, &w.home, "/Bills/none.pdf", s, &[]), Err(404));
        assert_eq!(fields_op(app, alice, &w.home, "/../riley/x.pdf", s, &[]), Err(404), "nothing outside");
        assert_eq!(kept(alice, "Bills/a.pdf", s, n("Amount")).as_deref(), Some("12.50"), "a refused change changes nothing");
        // Only the values sent change; an empty one is taken away.
        fields_op(app, alice, &w.home, "/Bills/a.pdf", s, &[(n("Amount"), "")]).unwrap();
        assert_eq!(kept(alice, "Bills/a.pdf", s, n("Amount")), None);
        assert_eq!(kept(alice, "Bills/a.pdf", s, n("Number")).as_deref(), Some("2026-014"));
        // The page's notes can't write values: they are the server's own.
        let mut theirs = Meta::load(&alice.home);
        theirs.fields.entry("Bills/a.pdf".into()).or_default().entry(s.clone()).or_default().insert(n("Amount").into(), "NaN".into());
        theirs.fields.insert("Old/b.pdf".into(), Default::default());
        op(app, alice, &w.home, Op::Notes { meta: theirs }).unwrap();
        assert_eq!(kept(alice, "Bills/a.pdf", s, n("Amount")), None);
        assert!(!Meta::load(&alice.home).fields.contains_key("Old/b.pdf"));
        // Search by a field finds the file (the page searches with these).
        let sets = app.settings.lock().unwrap().field_sets.clone();
        let (words, rest) = fields::field_words("number:2026-014", &sets);
        assert!(rest.is_empty());
        let meta = Meta::load(&alice.home);
        let found: Vec<&String> = meta.fields.keys().filter(|k| fields::matches(meta.fields.get(*k), &sets, &words[0])).collect();
        assert_eq!(found, vec!["Bills/a.pdf"]);
        // Taking the set off the file.
        op(app, alice, &w.home, Op::Fields { path: "/Bills/a.pdf".into(), set: s.clone(), values: BTreeMap::new(), remove: true }).unwrap();
        assert!(Meta::load(&alice.home).fields.is_empty());
    }

    #[test]
    fn only_who_may_change_the_file() {
        let w = world("who");
        let (app, alice, riley, s) = (&w.app, &w.alice, &w.riley, &w.set.id);
        let n = w.id["Number"].as_str();
        // Another person's file: not one of riley's places.
        assert_eq!(fields_op(app, riley, &w.home, "/Bills/a.pdf", s, &[(n, "1")]), Err(404));
        // A section riley may only look at; the admin may change it.
        assert_eq!(fields_op(app, riley, "look", "/e.pdf", s, &[(n, "1")]), Err(403));
        fields_op(app, alice, "look", "/e.pdf", s, &[(n, "1")]).unwrap();
        // A folder shared for looking only, and one shared to change: kept in the owner's notes.
        let shares: Vec<String> = app.accounts.lock().unwrap().roots_for(riley).into_iter().filter(|r| r.kind == crate::accounts::RootKind::Shared).map(|r| r.id).collect();
        let (ro, rw) = (&shares[0], &shares[1]);
        assert_eq!(fields_op(app, riley, ro, "/c.pdf", s, &[(n, "1")]), Err(403));
        fields_op(app, riley, rw, "/d.pdf", s, &[(n, "7")]).unwrap();
        assert_eq!(kept(alice, "Shared/Rw/d.pdf", s, n).as_deref(), Some("7"));
        // Through the share riley sees only what is inside it.
        let seen = crate::api::place(app, riley, rw).ok().unwrap().meta();
        assert_eq!(seen.fields.keys().collect::<Vec<_>>(), vec!["d.pdf"]);
        // Only admins define sets.
        assert_eq!(save_set(app, riley, invoice()).map_err(status), Err(403));
        let a = app.accounts.lock().unwrap();
        assert_eq!(remove_set(app, riley, s, &a).map(|_| ()).map_err(status), Err(403));
    }

    #[test]
    fn values_follow_the_file() {
        let w = world("follow");
        let (app, alice, s) = (&w.app, &w.alice, &w.set.id);
        let n = w.id["Number"].as_str();
        fields_op(app, alice, &w.home, "/Bills/a.pdf", s, &[(n, "A")]).unwrap();
        op(app, alice, &w.home, Op::Rename { path: "/Bills/a.pdf".into(), name: "a2.pdf".into() }).unwrap();
        assert_eq!(kept(alice, "Bills/a2.pdf", s, n).as_deref(), Some("A"), "renamed");
        op(app, alice, &w.home, Op::Rename { path: "/Bills".into(), name: "Paid".into() }).unwrap();
        assert_eq!(kept(alice, "Paid/a2.pdf", s, n).as_deref(), Some("A"), "its folder renamed");
        op(app, alice, &w.home, Op::Move { paths: vec!["/Paid/a2.pdf".into()], target: "/Old".into() }).unwrap();
        assert_eq!(kept(alice, "Old/a2.pdf", s, n).as_deref(), Some("A"), "moved");
        op(app, alice, &w.home, Op::Trash { paths: vec!["/Old/a2.pdf".into()] }).unwrap();
        assert_eq!(kept(alice, "Old/a2.pdf", s, n).as_deref(), Some("A"), "waits in the trash");
        let trashed = || Meta::load(&alice.home).trash.last().unwrap().id.clone();
        op(app, alice, &w.home, Op::Restore { id: trashed() }).unwrap();
        assert_eq!(kept(alice, "Old/a2.pdf", s, n).as_deref(), Some("A"), "back from the trash");
        op(app, alice, &w.home, Op::Trash { paths: vec!["/Old/a2.pdf".into()] }).unwrap();
        op(app, alice, &w.home, Op::Purge { id: trashed() }).unwrap();
        assert!(Meta::load(&alice.home).fields.is_empty(), "deleted for good: the values go too");
    }

    #[test]
    fn a_field_taken_out_keeps_its_values_until_the_set_goes() {
        let w = world("removed");
        let (app, alice, s) = (&w.app, &w.alice, &w.set.id);
        let (n, amount) = (w.id["Number"].clone(), w.id["Amount"].clone());
        fields_op(app, alice, &w.home, "/Bills/a.pdf", s, &[(&n, "A"), (&amount, "3")]).unwrap();
        fields_op(app, alice, "look", "/e.pdf", s, &[(&n, "E")]).unwrap();
        let mut less = w.set.clone();
        less.fields.retain(|f| f.id != amount);
        save_set(app, alice, less).map_err(status).unwrap();
        let now = app.settings.lock().unwrap().field_sets[0].clone();
        assert!(now.field(&amount).unwrap().removed);
        assert_eq!(kept(alice, "Bills/a.pdf", s, &amount).as_deref(), Some("3"), "kept on disk");
        assert_eq!(fields_op(app, alice, &w.home, "/Bills/a.pdf", s, &[(&amount, "4")]), Err(400), "not changed any more");
        // Another set of the same name is refused; a set that isn't there can't be changed.
        let mut twin = invoice();
        twin.name = "invoice".into();
        assert_eq!(save_set(app, alice, twin).map_err(status), Err(400));
        let mut ghost = invoice();
        ghost.id = "nothing".into();
        assert_eq!(save_set(app, alice, ghost).map_err(status), Err(404));
        // The set removed: its values leave every place's notes.
        let folders = remove_set(app, alice, s, &app.accounts.lock().unwrap()).map_err(status).unwrap();
        forget(&folders, s);
        assert!(Meta::load(&alice.home).fields.is_empty());
        let look = app.accounts.lock().unwrap().sections[0].folder.clone();
        assert!(Meta::load(&look).fields.is_empty(), "in the section too");
        assert!(app.settings.lock().unwrap().field_sets.is_empty());
        assert!(store::load_settings().field_sets.is_empty(), "kept so");
    }
}
