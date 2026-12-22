//! More tools for agents (mcp.rs): organising files (a folder, a new name, moving, copying), looking closer
//! at one (its details, the text of a PDF or office file, its comments) and describing it (tags, comments,
//! fields of one's own). No tool here deletes, shares, or puts anything in the place of something else.
//!
//! As in mcp.rs, every path goes through `Reach` first, both ends of a move or a copy, and then through the
//! page's own code: `api::run_op`, `comments::read` and `write`, `fields::save_set`, `search::document_text`.
//! What the page's code can't know is checked here: what a limited key may only read, or doesn't see, inside a
//! folder that is moved or copied. And a taken name is refused (the page's move and copy would number it).

use super::*;
use fileflop_shared::api::AdminOp;
use fileflop_shared::comments::{CommentOp, CommentRequest, CommentView};
use fileflop_shared::fields::{key_of, Field, FieldKind, FieldSet};
use std::collections::BTreeMap;
use std::sync::Mutex;

const TOP: &str = "That is the top of a place. Name a file or a folder in it.";
const PART_INSIDE: &str = "That folder holds a part this key may only read, so it stays as it is.";
const LINK_INSIDE: &str = "That folder holds a link to a file this key may not see or may only read, so it isn't copied. Copy what is in it one by one.";
const ONLY_ADMIN: &str = "Only an admin's key can make fields (one without limits, that may write). The fields that are there: list_field_sets.";

/// Agents often call a tool many times at once. What these tools change is read, changed and written back as a
/// whole (the tags of a place, a set of fields): one at a time, so no call undoes another's.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

/// The text given for `name`; something else than a text is said, not passed over.
fn text<'a>(a: &'a Args, name: &str) -> Said<Option<&'a str>> {
    match a.0.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(t)) => Ok(Some(t)),
        Some(_) => Err(format!("\"{name}\" is a text.")),
    }
}

/// May make fields for everyone: an admin's key that sees everything and may write.
pub(super) fn makes_fields(r: &Reach) -> bool {
    r.user.is_admin() && r.key.limit.is_none() && r.key.change
}

/// Asked before anything else is: the words for a key that may not make fields say what it can do.
pub(super) fn may_call(r: &Reach, tool: &str) -> Said<()> {
    if tool == "create_field_set" && !makes_fields(r) {
        return Err(ONLY_ADMIN.into());
    }
    Ok(())
}

/// Used twice the same way, it changes nothing the second time. (A new name or a move isn't: by then something
/// else may be there.)
pub(super) fn same_twice(tool: &str) -> bool {
    matches!(tool, "set_tags" | "set_fields" | "create_field_set")
}

pub(super) fn call(r: &Reach, tool: &str, a: &Args) -> Said<Vec<String>> {
    let one = |v: Value| Ok(vec![shown(&v)]);
    match tool {
        "create_folder" => one(create_folder(r, a)?),
        "rename_file" => one(rename(r, a)?),
        "move_file" => one(carry(r, a, false)?),
        "copy_file" => one(carry(r, a, true)?),
        "file_details" => one(details(r, a)?),
        "read_document_text" => document_text(r, a),
        "list_comments" => one(comments(r, a)?),
        "list_field_sets" => {
            if r.roots().is_empty() {
                return Err("This key sees no files.".into());
            }
            one(json!({ "sets": sets(r).iter().map(about_set).collect::<Vec<_>>(), "may_make_fields": makes_fields(r) }))
        }
        "set_tags" => one(set_tags(r, a)?),
        "add_comment" => one(add_comment(r, a)?),
        "set_fields" => one(set_fields(r, a)?),
        "create_field_set" => one(create_field_set(r, a)?),
        _ => Err("There is no such tool.".into()),
    }
}

/// A file or folder the call names (never the top of a place): the place, what the key sees of it, its real path.
pub(super) fn item(r: &Reach, a: &Args) -> Said<(Place, Option<Vec<PathBuf>>, PathBuf)> {
    let (p, only) = r.place(a.may("place"))?;
    let real = r.find(&p, &only, a.must("path")?.trim())?;
    if real == p.folder {
        return Err(TOP.into());
    }
    Ok((p, only, real))
}

/// A path as people see it.
pub(super) fn named(p: &Place, real: &Path) -> String {
    p.virt(real).to_string_lossy().to_string()
}

/// An operation of the page. (Some of its steps can fail while the operation goes through: `problems`.)
fn run(r: &Reach, p: &Place, op: Op) -> Said<fileflop_shared::api::OpResult> {
    api::run_op(r.app, r.user, OpRequest { root: p.root.id.clone(), op }, "").map_err(words_of)
}

// ───────────────────────── organising ─────────────────────────

fn create_folder(r: &Reach, a: &Args) -> Said<Value> {
    let path = a.must("path")?.trim().trim_end_matches('/');
    let (dir, name) = path.rsplit_once('/').unwrap_or(("", path));
    let (p, only) = r.place(a.may("place"))?;
    let real = r.find(&p, &only, if dir.is_empty() { "/" } else { dir })?;
    if !real.is_dir() {
        return Err(format!("\"{dir}\" is a file, not a folder."));
    }
    r.writes_at(&p, &real)?;
    let done = run(r, &p, Op::NewFolder { dir: p.virt(&real), name: name.to_string() })?;
    let made = done.select.first().ok_or("The folder couldn't be made.")?;
    Ok(json!({ "made": made.to_string_lossy(), "place": p.root.name }))
}

/// A folder that is renamed, moved or copied takes along what is in it: refused when it holds a part the key
/// may only read. (One that isn't found any more is `writes_at`'s to refuse.)
fn whole(r: &Reach, p: &Place, real: &Path) -> Said<()> {
    let Some(l) = &r.key.limit else { return Ok(()) };
    let kept = l.places.iter().filter(|part| part.root == p.root.id && !part.change.unwrap_or(r.key.change));
    if kept.filter_map(|part| p.find(&part.path).ok()).any(|base| base.starts_with(real)) {
        return Err(PART_INSIDE.into());
    }
    Ok(())
}

/// A copy brings in the files that links in it lead to, from anywhere in the place. For a limited key these must
/// be files it could copy by themselves, or it would read through the copy what it doesn't see.
fn links_stay_in_reach(r: &Reach, p: &Place, only: &Option<Vec<PathBuf>>, real: &Path) -> Said<()> {
    if r.key.limit.is_none() {
        return Ok(());
    }
    let mut dirs = vec![real.to_path_buf()];
    while let Some(dir) = dirs.pop() {
        // (A file has nothing in it; a folder that can't be read can't be copied either.)
        let Ok(items) = std::fs::read_dir(&dir) else { continue };
        for e in items.flatten() {
            let Ok(kind) = e.file_type() else { continue };
            if kind.is_dir() {
                dirs.push(e.path());
            } else if kind.is_symlink() {
                let to = crate::share::inside(&p.folder, &e.path()).filter(|to| to.is_file());
                if to.is_some_and(|to| !sees(only, &to) || r.writes_at(p, &to).is_err()) {
                    return Err(LINK_INSIDE.into());
                }
            }
        }
    }
    Ok(())
}

fn rename(r: &Reach, a: &Args) -> Said<Value> {
    let (p, _, real) = item(r, a)?;
    r.writes_at(&p, &real)?;
    r.writes_at(&p, real.parent().ok_or(TOP)?)?;
    whole(r, &p, &real)?;
    let done = run(r, &p, Op::Rename { path: p.virt(&real), name: a.must("name")?.to_string() })?;
    let new = done.select.first().ok_or("It couldn't be renamed.")?;
    Ok(with_problems(json!({ "renamed": named(&p, &real), "now": new.to_string_lossy(), "place": p.root.name }), done.problems))
}

/// What went through all the same, with what didn't.
fn with_problems(mut v: Value, problems: Vec<String>) -> Value {
    if !problems.is_empty() {
        v["note"] = json!(problems.join(" "));
    }
    v
}

/// `move_file` and `copy_file`: the key must be allowed to write what is taken and where it goes; for a move
/// also the folder it leaves.
fn carry(r: &Reach, a: &Args, copy: bool) -> Said<Value> {
    let (p, only, real) = item(r, a)?;
    let to_folder = a.must("to_folder")?.trim();
    let to_folder = if to_folder.is_empty() { "/" } else { to_folder };
    // Another place only when one is named, and it isn't this one.
    let other = match text(a, "to_place")?.filter(|n| !n.trim().is_empty()) {
        Some(n) => Some(r.place(Some(n))?).filter(|(q, _)| q.root.id != p.root.id),
        None => None,
    };
    let (to, to_only) = other.as_ref().map(|(q, o)| (q, o)).unwrap_or((&p, &only));
    let target = r.find(to, to_only, to_folder)?;
    if other.is_some() && !copy {
        return Err("Things are moved inside one place only. copy_file copies to another place.".into());
    }
    if !target.is_dir() {
        return Err(format!("\"{to_folder}\" is a file, not a folder."));
    }
    if other.is_some() && target != to.folder {
        return Err("To another place a copy goes to its top folder only (to_folder \"/\"). move_file moves it on from there.".into());
    }
    r.writes_at(&p, &real)?;
    r.writes_at(to, &target)?;
    whole(r, &p, &real)?;
    if copy {
        links_stay_in_reach(r, &p, &only, &real)?;
    } else {
        r.writes_at(&p, real.parent().ok_or(TOP)?)?;
    }
    let new = target.join(model::shown_name(&real));
    if crate::ops::taken(&new) {
        return Err(format!("\"{}\" is already there. Nothing was {}.", named(to, &new), if copy { "copied" } else { "moved" }));
    }
    let paths = vec![p.virt(&real)];
    let op = match (copy, other.is_some()) {
        (false, _) => Op::Move { paths, target: p.virt(&target) },
        (true, false) => Op::Copy { paths, target: p.virt(&target) },
        (true, true) => Op::SendTo { paths, to: to.root.id.clone() },
    };
    let from = named(&p, &real);
    let done = run(r, &p, op)?;
    if copy {
        if !done.problems.is_empty() {
            return Err(done.problems.join(" "));
        }
        return Ok(json!({ "copied": from, "made": named(to, &new), "place": to.root.name }));
    }
    let Some(now) = done.select.first() else { return Err(done.problems.join(" ")) };
    Ok(with_problems(json!({ "moved": from, "now": now.to_string_lossy(), "place": p.root.name }), done.problems))
}

// ───────────────────────── looking ─────────────────────────

/// What the page's details panel says of a file or folder.
fn details(r: &Reach, a: &Args) -> Said<Value> {
    let (p, _, real) = item(r, a)?;
    let e = model::Entry::from_path(&real).ok_or(NOT_SEEN)?;
    let (name, is_dir) = (e.name.clone(), e.is_dir);
    let mut v = about_entry(&p, e);
    v["place"] = json!(p.root.name);
    v["kind"] = json!(model::kind_of(&name, is_dir).label(&name));
    v["may_write"] = json!(p.root.writable && r.writes(About::Files).is_ok() && r.writes_at(&p, &real).is_ok());
    let d = api::detail_of(r.app, &p, &real);
    if let Some(at) = d.made {
        v["made"] = json!(when(at));
    }
    for (key, who) in [("made_by", d.made_by), ("changed_by", d.changed_by)] {
        if let Some(who) = who {
            v[key] = json!(who);
        }
    }
    if let Some((w, h)) = d.size {
        v["pixels"] = json!(format!("{w} x {h}"));
    }
    if !d.photo.is_empty() {
        v["photo"] = Value::Object(d.photo.into_iter().map(|(k, t)| (k, json!(t))).collect());
    }
    if let Some((triangles, size)) = d.model {
        v["model"] = json!({ "triangles": triangles, "size": size });
    }

    let (meta, key) = (p.meta(), model::rel(&p.folder, &real));
    v["tags"] = json!(meta.tags.get(&key).cloned().unwrap_or_default());
    v["starred"] = json!(meta.stars.contains(&key));
    if meta.rating(&key) > 0 {
        v["rating"] = json!(meta.rating(&key));
    }
    if let Some(note) = meta.notes.get(&key).filter(|n| !n.trim().is_empty()) {
        v["note"] = json!(note);
    }
    if p.comments {
        v["comments"] = json!(meta.comments.get(&key).copied().unwrap_or(0));
    }
    let given = meta.fields.get(&key).cloned().unwrap_or_default();
    let given: Vec<Value> = sets(r).iter().filter_map(|s| given.get(&s.id).map(|values| about_values(s, values))).collect();
    if !given.is_empty() {
        v["fields"] = json!(given);
    }

    // Whether it is shared, not with whom, and never a link itself: the link is all one needs to get at the file.
    let link = meta.link_for(&key).is_some_and(|l| !l.expired(model::now())) && crate::control::links_on(r.app).is_ok();
    v["sharing_link"] = json!(link);
    if is_dir && p.root.kind == crate::accounts::RootKind::Home {
        let path = named(&p, &real);
        v["shared_with_people"] = json!(crate::sharing::mine(r.app, r.user).iter().any(|s| s.path == path));
    }
    if !is_dir {
        let open = crate::opens::seen(r.app, r.user, &p.root.id, &named(&p, &real)).map_err(words_of)?;
        let open: Vec<Value> = open.into_values().flatten().map(|o| json!({ "name": o.name, "editing": o.editing })).collect();
        if !open.is_empty() {
            v["open_by_others"] = json!(open);
        }
    }
    Ok(v)
}

fn document_text(r: &Reach, a: &Args) -> Said<Vec<String>> {
    let (p, _, real) = item(r, a)?;
    if real.is_dir() {
        return Err("That is a folder. list_folder lists what is in it.".into());
    }
    if crate::editors::is_text(&model::shown_name(&real)) {
        return Err("That is a text file: read_file gives its text.".into());
    }
    let (text, cut) = crate::search::document_text(r.app, &p, &real)?;
    if text.trim().is_empty() {
        return Err("There is no text in that file. It may hold only pictures, as a scanned PDF does.".into());
    }
    let (text, mut about) = part(&text, a.from_line());
    about["place"] = json!(p.root.name);
    about["path"] = json!(named(&p, &real));
    if cut {
        about["note"] = json!("The file is very long: only the start of its text can be read here.");
    }
    Ok(vec![shown(&about), text])
}

fn about_comment(c: &CommentView) -> Value {
    let mut v = json!({ "by": c.name, "at": when(c.at), "text": c.text });
    if let Some(at) = c.edited {
        v["changed"] = json!(when(at));
    }
    v
}

fn comments(r: &Reach, a: &Args) -> Said<Value> {
    let (p, _, real) = item(r, a)?;
    let all = crate::comments::read(r.app, r.user, &p.root.id, &named(&p, &real)).map_err(words_of)?;
    let from = a.0.get("from").and_then(Value::as_u64).unwrap_or(1).max(1) as usize;
    let mut given: Vec<Value> = Vec::new();
    let mut size = 0;
    for c in all.iter().skip(from - 1) {
        size += c.text.len();
        if size > MOST_READ && !given.is_empty() {
            break;
        }
        given.push(about_comment(c));
    }
    let next = from + given.len();
    let mut v = json!({ "path": named(&p, &real), "place": p.root.name, "count": all.len(), "comments": given });
    if next <= all.len() {
        v["more"] = json!(format!("These are not all of them. Go on with from {next}."));
    }
    Ok(v)
}

// ───────────────────────── fields ─────────────────────────

fn sets(r: &Reach) -> Vec<FieldSet> {
    r.app.settings.lock().unwrap().field_sets.clone()
}

/// The kinds of fields as agents name them.
const KINDS: [(&str, FieldKind); 5] = [("text", FieldKind::Text), ("number", FieldKind::Number), ("date", FieldKind::Date), ("yes/no", FieldKind::YesNo), ("choice", FieldKind::Choice)];

fn kind_word(kind: FieldKind) -> &'static str {
    KINDS.iter().find(|k| k.1 == kind).map(|k| k.0).unwrap_or_default()
}

fn about_set(s: &FieldSet) -> Value {
    let fields: Vec<Value> = s
        .shown()
        .map(|f| {
            let mut v = json!({ "name": f.name, "kind": kind_word(f.kind) });
            if f.kind == FieldKind::Choice {
                v["choices"] = json!(f.choices);
            }
            v
        })
        .collect();
    let mut v = json!({ "id": s.id, "name": s.name, "fields": fields });
    if !s.endings.is_empty() {
        v["offered_on"] = json!(s.endings);
    }
    v
}

/// A set on a file, with the values it has there.
fn about_values(s: &FieldSet, values: &BTreeMap<String, String>) -> Value {
    let values: Map<String, Value> = s.shown().filter_map(|f| values.get(&f.id).map(|v| (f.name.clone(), json!(v)))).collect();
    json!({ "set": s.name, "values": values })
}

/// A name without double spaces, in small letters: how names of sets are compared.
fn same_name(name: &str) -> String {
    name.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

fn set_fields(r: &Reach, a: &Args) -> Said<Value> {
    let (p, _, real) = item(r, a)?;
    r.writes_at(&p, &real)?;
    let (asked, sets) = (a.must("set")?, sets(r));
    let s = sets.iter().find(|s| s.id == asked).or_else(|| sets.iter().find(|s| same_name(&s.name) == same_name(asked)));
    let s = s.ok_or_else(|| format!("There is no set of fields \"{}\". list_field_sets says which there are.", asked.trim()))?;
    let mut values = BTreeMap::new();
    for line in text(a, "values")?.unwrap_or_default().lines().map(str::trim).filter(|l| !l.is_empty()) {
        // (A field's name may hold a "=" itself: the first one that ends a field's name counts.)
        let found = line.match_indices('=').find_map(|(i, _)| s.shown().find(|f| key_of(&f.name) == key_of(&line[..i])).map(|f| (f, line[i + 1..].trim())));
        let Some((f, value)) = found else {
            let names: Vec<&str> = s.shown().map(|f| f.name.as_str()).collect();
            return Err(format!("\"{}\" doesn't say a field of \"{}\" and its value (Name = value). Its fields: {}.", line.chars().take(80).collect::<String>(), s.name, names.join(", ")));
        };
        if value.is_empty() {
            return Err(format!("\"{}\" has no value. Leave a field out to keep it as it is; the person can empty it on the page.", f.name));
        }
        values.insert(f.id.clone(), value.to_string());
    }
    let done = run(r, &p, Op::Fields { path: p.virt(&real), set: s.id.clone(), values, remove: false })?;
    described(r, &p, &real, "fields");
    let now = done.meta.fields.get(&model::rel(&p.folder, &real)).and_then(|f| f.get(&s.id)).cloned().unwrap_or_default();
    let mut v = about_values(s, &now);
    v["path"] = json!(named(&p, &real));
    v["place"] = json!(p.root.name);
    Ok(v)
}

/// `Name | kind | choice, choice`, one a line.
fn fields_from(lines: &str) -> Said<Vec<Field>> {
    let mut out: Vec<Field> = Vec::new();
    for line in lines.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let mut parts = line.splitn(3, '|').map(str::trim);
        let (name, kind, choices) = (parts.next().unwrap_or_default(), parts.next().unwrap_or("text"), parts.next().unwrap_or_default());
        let kind = KINDS.iter().find(|k| k.0 == kind.to_lowercase()).map(|k| k.1).ok_or_else(|| format!("\"{kind}\" isn't a kind of field. The kinds: {}.", KINDS.map(|k| k.0).join(", ")))?;
        if kind != FieldKind::Choice && !choices.is_empty() {
            return Err(format!("\"{name}\": only a field of the kind choice has choices."));
        }
        if out.iter().any(|f| key_of(&f.name) == key_of(name)) {
            return Err(format!("\"{name}\" is there twice."));
        }
        out.push(Field { id: String::new(), name: name.to_string(), kind, choices: choices.split(',').map(str::trim).filter(|c| !c.is_empty()).map(str::to_string).collect(), removed: false });
    }
    if out.is_empty() {
        return Err("Say which fields: one a line, Name | kind | choices.".into());
    }
    Ok(out)
}

/// A new set, or new fields in one that is there. What is there stays: other people's values hang on it.
fn create_field_set(r: &Reach, a: &Args) -> Said<Value> {
    let (name, fields) = (a.must("name")?, fields_from(a.must("fields")?)?);
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|p| p.into_inner());
    let old = sets(r).into_iter().find(|s| same_name(&s.name) == same_name(name));
    // (All of the old set is sent: a field left out would be taken out of it.)
    let mut set = old.clone().unwrap_or(FieldSet { id: String::new(), name: name.trim().to_string(), endings: Vec::new(), fields: Vec::new() });
    let (mut added, mut there) = (Vec::new(), Vec::new());
    for f in fields {
        let was = |removed: bool| old.iter().flat_map(|s| &s.fields).find(|w| w.removed == removed && key_of(&w.name) == key_of(&f.name));
        match (was(false), was(true)) {
            (Some(w), _) if w.kind != f.kind => return Err(format!("\"{}\" is there already, as {}. A field's kind can't be changed. Nothing was added.", w.name, kind_word(w.kind))),
            (Some(w), _) => there.push(w.name.clone()),
            (None, Some(w)) => return Err(format!("\"{}\" was taken out of this set by an admin, who can bring it back in the control panel. Nothing was added.", w.name)),
            (None, None) => {
                added.push(f.name.clone());
                set.fields.push(f);
            }
        }
    }
    if !added.is_empty() {
        let noted = crate::log::of_admin(r.app, r.user, &AdminOp::SaveFieldSet(set.clone()));
        crate::fields::save_set(r.app, r.user, set.clone()).map_err(words_of)?;
        // (As after an admin's change on the page: written down, and open pages look again.)
        crate::log::done(noted);
        r.app.hub.places_changed("");
    }
    let now = sets(r).into_iter().find(|s| same_name(&s.name) == same_name(&set.name)).ok_or("The set couldn't be made.")?;
    let mut v = json!({ "set": about_set(&now), "new_set": old.is_none(), "added": added });
    if !there.is_empty() {
        v["already_there"] = json!(there);
        v["note"] = json!("Fields that were there already stay as they were.");
    }
    Ok(v)
}

// ───────────────────────── tags and comments ─────────────────────────

/// In the log as the person's, with the key's name (log.rs adds it): what was described, never the words.
fn described(r: &Reach, p: &Place, real: &Path, what: &str) {
    crate::log::described(r.user, &crate::log::shown_place(&p.root), &named(p, real), what);
}

/// Tags as the page keeps them: in small letters, without the commas between them.
fn tags_of(given: Option<&str>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for t in given.unwrap_or_default().split([',', '\n']) {
        let t = t.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
        if !t.is_empty() && !out.contains(&t) {
            out.push(t);
        }
    }
    out
}

fn set_tags(r: &Reach, a: &Args) -> Said<Value> {
    let (add, remove) = (tags_of(text(a, "add")?), tags_of(text(a, "remove")?));
    if add.is_empty() && remove.is_empty() {
        return Err("Say which tags to add or to remove.".into());
    }
    if let Some(both) = add.iter().find(|t| remove.contains(t)) {
        return Err(format!("\"{both}\" is in both \"add\" and \"remove\"."));
    }
    let (p, _, real) = item(r, a)?;
    r.writes_at(&p, &real)?;
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    // (The page sends its notes whole. Here they are read just before, and only this file's tags differ.)
    let (mut meta, key) = (p.meta(), model::rel(&p.folder, &real));
    let before = meta.tags.get(&key).cloned().unwrap_or_default();
    let mut tags: Vec<String> = before.iter().filter(|t| !remove.contains(&t.to_lowercase())).cloned().collect();
    for t in add {
        if !tags.contains(&t) {
            tags.push(t);
        }
    }
    if tags != before {
        if tags.is_empty() {
            meta.tags.remove(&key);
        } else {
            meta.tags.insert(key, tags.clone());
        }
        run(r, &p, Op::Notes { meta })?;
        described(r, &p, &real, "tags");
    }
    Ok(json!({ "path": named(&p, &real), "place": p.root.name, "tags": tags }))
}

fn add_comment(r: &Reach, a: &Args) -> Said<Value> {
    let (p, _, real) = item(r, a)?;
    // (On the page a person who may only look at a file may comment on it. A key that may only read writes nothing.)
    r.writes_at(&p, &real)?;
    let op = CommentOp::Add { text: a.must("text")?.to_string() };
    let now = crate::comments::write(r.app, r.user, CommentRequest { root: p.root.id.clone(), path: named(&p, &real), op }, "").map_err(words_of)?;
    described(r, &p, &real, "a comment");
    Ok(json!({ "path": named(&p, &real), "place": p.root.name, "added": now.last().map(about_comment), "count": now.len() }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_are_kept_as_the_page_keeps_them() {
        assert_eq!(tags_of(Some(" Holiday, summer  2026,,holiday\nBeach ")), ["holiday", "summer 2026", "beach"]);
        assert!(tags_of(Some(" , ")).is_empty() && tags_of(None).is_empty());
    }

    #[test]
    fn fields_are_read_one_a_line() {
        let f = fields_from("Number\nDue on | Date\n\nState | choice | Open, Done,\n").unwrap();
        assert_eq!(f.iter().map(|f| (f.name.as_str(), f.kind)).collect::<Vec<_>>(), [("Number", FieldKind::Text), ("Due on", FieldKind::Date), ("State", FieldKind::Choice)]);
        assert_eq!(f[2].choices, ["Open", "Done"]);
        for (lines, words) in [("", "one a line"), ("A | colour", "kinds: text, number"), ("A | text | b", "only a field of the kind choice"), ("Paid on | date\npaid  on | date", "twice")] {
            assert!(fields_from(lines).unwrap_err().contains(words), "{lines}");
        }
    }
}
