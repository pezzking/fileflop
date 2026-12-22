//! Agents work inside documents (plan 061): `document_tools`, `document_read` and `document_change` at `/mcp`,
//! done by the command-line programs of the four crafts (WordCraft, GridCraft, DeckCraft, PdfCraft), which the
//! image carries (`FILEFLOP_CRAFTS`). A child of `mcp.rs`, so everything goes through its `Reach` first.
//!
//! A craft runs as the same user as Fileflop, which can read everybody's files. So:
//! - The agent never names a file: Fileflop copies the document (readable, also of an encrypted place) into a
//!   scratch folder of its own (mcp_craft_run.rs), always under the same name, opens it, and saves it.
//! - Only the tools and arguments of mcp_craft_lists.rs are passed on; every call is checked before the craft is
//!   started, so a run with one bad call does nothing at all.
//! - What a craft made is looked at before it takes the file's place (`editors::put_made`: as a save in the
//!   page's editor, with the version of before in the trash).

use super::{more, words_of, Args, Reach, Said, NOT_SEEN};
use crate::editors::Editor;
use crate::{api, model};
use base64::Engine;
use lists::{Craft, Kind, Offered};
use run::{Scratch, Session, Trouble, Turn};
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::ffi::OsStr;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

#[path = "mcp_craft_lists.rs"]
mod lists;
#[path = "mcp_craft_run.rs"]
mod run;

/// The biggest document, in bytes.
const MOST_FILE: u64 = 100 * 1024 * 1024;
/// Calls in one run.
const MOST_CALLS: usize = 50;
/// What goes in one answer: text (bytes), pictures, and all pictures together (bytes, as they are sent).
const MOST_TEXT: usize = 400_000;
const MOST_PICTURES: usize = 3;
const MOST_PICTURE_BYTES: usize = 4 * 1024 * 1024;

const NONE_HERE: &str = "This Fileflop doesn't have the programs to work inside documents. read_document_text gives the text of one.";
const NO_CRAFT: &str = "That kind of file can't be opened from inside. read_file reads text files, read_document_text gives the text of documents.";
const OPEN_NOW: &str = "is open in an editor. Try again when it is closed.";

pub(super) fn has(tool: &str) -> bool {
    matches!(tool, "document_tools" | "document_read" | "document_change")
}

/// Whether documents can be worked in here: the switch on the Features page, and a craft that is there.
pub(super) fn here(r: &Reach) -> Said<()> {
    crate::control::gate(r.app, "mcp/documents", "").map_err(words_of)?;
    if all().any(|c| program(c).is_some()) {
        Ok(())
    } else {
        Err(NONE_HERE.into())
    }
}

fn all() -> impl Iterator<Item = &'static Craft> {
    lists::CRAFTS.iter().chain(lists::STAND_IN.iter())
}

fn program(c: &Craft) -> Option<PathBuf> {
    crate::store::crafts_dir().map(|d| d.join(format!("{}-cli", c.folder))).filter(|p| p.is_file())
}

/// The craft for a file, by its ending: the same one "Edit in …" opens it in.
fn craft_for(name: &str) -> Said<(&'static Craft, &'static Editor, PathBuf)> {
    let e = crate::editors::by_ending(&model::ext_of(name)).ok_or(NO_CRAFT)?;
    let c = all().find(|c| c.folder == e.folder).ok_or(NO_CRAFT)?;
    let p = program(c).ok_or(NONE_HERE)?;
    Ok((c, e, p))
}

/// The tools' answers, as MCP has them.
pub(super) fn call(r: &Reach, tool: &str, a: &Args) -> Said<Value> {
    here(r)?;
    match tool {
        "document_tools" => what_can_be_done(r, a),
        "document_read" => work(r, a, false),
        _ => work(r, a, true),
    }
}

// ───────────────────────── the document ─────────────────────────

struct Document {
    p: api::Place,
    real: PathBuf,
    name: String,
    ext: String,
    craft: &'static Craft,
    editor: &'static Editor,
    program: PathBuf,
}

fn document(r: &Reach, a: &Args) -> Said<Document> {
    let (p, _, real) = more::item(r, a)?;
    if real.is_dir() {
        return Err("That is a folder. list_folder lists what is in it.".into());
    }
    // (Never a pipe or a device: opening one could wait for ever.)
    if !real.is_file() {
        return Err("That isn't an ordinary file.".into());
    }
    let name = model::shown_name(&real);
    let (craft, editor, program) = craft_for(&name)?;
    let ext = model::ext_of(&name);
    if ext == "odp" {
        // (The page has LibreOffice make a .pptx of it first; agents get its text.)
        return Err("An .odp file can't be opened from inside. read_document_text gives its text.".into());
    }
    Ok(Document { ext, p, real, name, craft, editor, program })
}

/// Why this document can't be changed by this key now (without looking whether someone has it open).
fn unchangeable(r: &Reach, d: &Document) -> Said<()> {
    r.writes_at(&d.p, &d.real)?;
    d.p.writable().map_err(words_of)?;
    if !api::rights(r.app, r.user).upload {
        return Err(api::NO_UPLOAD.into());
    }
    if !d.craft.saves.contains(&d.ext.as_str()) {
        return Err(match d.ext.as_str() {
            "csv" | "tsv" => format!("A .{} file can't be changed this way: it would come back with other numbers and dates (007 as 7). edit_file changes its text.", d.ext),
            _ => format!("A .{} file can only be read: {} can't save that kind as it is.", d.ext, d.editor.name),
        });
    }
    Ok(())
}

/// What a file of each ending starts with. Asked before a craft gets the file (GridCraft would open anything as
/// a sheet of text) and again of what it made.
fn starts_right(ext: &str, start: &[u8]) -> bool {
    const ZIP: &[u8] = b"PK\x03\x04";
    const OLD: &[u8] = &[0xD0, 0xCF, 0x11, 0xE0];
    match ext {
        "docx" | "docm" | "dotx" | "dotm" | "odt" | "ott" | "xlsx" | "xlsm" | "xlsb" | "ods" | "pptx" | "potx" | "ppsx" | "pptm" | "deckcraft" => start.starts_with(ZIP),
        // (An old name on a newer file is common enough.)
        "doc" | "xls" | "ppt" | "pot" | "pps" => start.starts_with(OLD) || start.starts_with(ZIP),
        "rtf" => start.starts_with(b"{\\rtf"),
        "fodt" => String::from_utf8_lossy(start).trim_start_matches(['\u{feff}', ' ', '\r', '\n']).starts_with('<'),
        "pdf" => start.windows(5).any(|w| w == b"%PDF-"),
        _ => true,
    }
}

fn start_of(path: &Path) -> std::io::Result<Vec<u8>> {
    let mut start = Vec::new();
    std::fs::File::open(path)?.take(1024).read_to_end(&mut start)?;
    Ok(start)
}

/// The document's readable copy in the scratch folder. Always called the same, whatever the person calls it.
/// (DeckCraft opens a .pptm as the .pptx it is but for its macros, as "Edit in DeckCraft" does.)
fn copied(d: &Document, scratch: &Scratch) -> Said<PathBuf> {
    let to = scratch.dir().join(format!("document.{}", if d.ext == "pptm" { "pptx" } else { &d.ext }));
    let too_big = || format!("\"{}\" is too big to work in here: at most {}.", d.name, model::human_size(MOST_FILE));
    let (from, len) = crate::sealed::open_any(&d.real).map_err(|e| match e {
        crate::sealed::NotOpened::Unreadable | crate::sealed::NotOpened::Plain => NOT_SEEN.to_string(),
        e => e.sentence().to_string(),
    })?;
    if len > MOST_FILE {
        return Err(too_big());
    }
    let copied = std::fs::File::create(&to).and_then(|mut w| std::io::copy(&mut from.take(MOST_FILE + 1), &mut w));
    match copied {
        Ok(n) if n > MOST_FILE => return Err(too_big()),
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::InvalidData => return Err(crate::sealed::NotOpened::Broken.sentence().to_string()),
        Err(_) => return Err(format!("\"{}\" couldn't be read.", d.name)),
    }
    let start = start_of(&to).map_err(|_| format!("\"{}\" couldn't be read.", d.name))?;
    if !starts_right(&d.ext, &start) {
        return Err(format!("\"{}\" isn't what its name says (.{}), or it is protected with a password. It can't be opened here.", d.name, d.ext));
    }
    Ok(to)
}

// ───────────────────────── a craft opens and saves it ─────────────────────────

/// A craft with the document open; `doc`: how it names it, in the calls that say which document.
struct Opened {
    session: Session,
    doc: Option<Value>,
}

/// Starts a craft in `scratch`, with the document when there is one. Three of them get the scratch folder as the
/// only one they may read and write; GridCraft knows no such limit.
fn open(c: &Craft, program: &Path, scratch: &Scratch, document: Option<&Path>) -> Result<Opened, Trouble> {
    let dir = scratch.dir().as_os_str();
    let mcp = OsStr::new("mcp");
    let walls = [mcp, OsStr::new("--automation-read-root"), dir, OsStr::new("--automation-write-root"), dir];
    let args: Vec<&OsStr> = match (c.folder, document) {
        ("wordcraft" | "deckcraft" | "pdfcraft", _) => walls.to_vec(),
        ("gridcraft", Some(d)) => vec![mcp, OsStr::new("--in"), d.as_os_str()],
        _ => vec![mcp],
    };
    let mut session = Session::start(program, &args, scratch)?;
    let Some(document) = document else { return Ok(Opened { session, doc: None }) };
    let path = json!({ "path": document.to_string_lossy() });
    let (tool, named) = match c.folder {
        "wordcraft" => ("open_document", Some("id")),
        "deckcraft" => ("open_presentation", None),
        "pdfcraft" => ("doc_open", Some("doc")),
        "gridcraft" => return Ok(Opened { session, doc: None }),
        _ => ("open", None),
    };
    let said = session.own(tool, path)?;
    let doc = named.and_then(|n| serde_json::from_str::<Value>(&said).ok()?.get(n).filter(|v| v.is_u64()).cloned());
    if named.is_some() && doc.is_none() {
        return Err(Trouble::Refused("The program didn't say which document it opened.".into()));
    }
    Ok(Opened { session, doc })
}

/// Tells the craft to save the document where it is. (PdfCraft without a path: only then it adds to the file,
/// which keeps signatures in it whole.)
fn save(c: &Craft, o: &mut Opened, document: &Path) -> Result<(), Trouble> {
    let path = document.to_string_lossy();
    let (tool, args) = match c.folder {
        "wordcraft" => ("save_document", json!({ "doc": o.doc, "path": path })),
        "gridcraft" => ("save_workbook", json!({ "path": path })),
        "deckcraft" => ("save_presentation", json!({ "path": path })),
        "pdfcraft" => ("doc_save", json!({ "doc": o.doc })),
        _ => ("save", json!({ "path": path })),
    };
    o.session.own(tool, args).map(|_| ())
}

// ───────────────────────── what can be done ─────────────────────────

/// What each craft said of its tools and commands, asked once: the programs don't change while Fileflop runs.
static ASKED: Mutex<Option<HashMap<&'static str, (Vec<Value>, Vec<Value>)>>> = Mutex::new(None);

/// A craft's tools and, when it runs commands, its commands: as it describes them.
fn asked(r: &Reach, c: &'static Craft, program: &Path) -> Said<(Vec<Value>, Vec<Value>)> {
    if let Some(known) = ASKED.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|a| a.get(c.folder)) {
        return Ok(known.clone());
    }
    let _turn = Turn::take(&r.user.id)?;
    let scratch = Scratch::make().map_err(|_| NO_SCRATCH)?;
    let ask = || -> Result<_, Trouble> {
        let mut o = open(c, program, &scratch, None)?;
        let list = |v: Value| v.as_array().cloned().unwrap_or_default();
        let tools = list(o.session.request("tools/list", json!({}))?["tools"].take());
        let mut commands = Vec::new();
        if c.runs.is_some() {
            let said: Value = serde_json::from_str(&o.session.own("list_commands", json!({}))?).unwrap_or_default();
            commands = if said.is_array() { list(said) } else { list(said["commands"].clone()) };
        }
        // (Only what is offered is kept.)
        tools_kept(c, tools, commands)
    };
    let found = ask().map_err(|e| e.sentence())?;
    ASKED.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_default().insert(c.folder, found.clone());
    Ok(found)
}

const NO_SCRATCH: &str = "There is no room to work in here now. Try again later.";

fn tools_kept(c: &Craft, tools: Vec<Value>, commands: Vec<Value>) -> Result<(Vec<Value>, Vec<Value>), Trouble> {
    let name = |v: &Value, key: &str| v[key].as_str().unwrap_or_default().to_string();
    let tools = tools.iter().filter_map(|t| c.tool(&name(t, "name")).map(|o| offered(o, &name(t, "description"), &t["inputSchema"]))).collect();
    let commands = commands
        .iter()
        .filter_map(|t| {
            let o = c.command(&name(t, "id"))?;
            let takes: Vec<&str> = o.args.iter().map(|(a, _)| *a).collect();
            let mut v = json!({ "command": o.name, "what": t["label"], "changes": o.changes });
            if !takes.is_empty() {
                v["params"] = t["params"].clone();
                v["only"] = json!(takes);
            }
            Some(v)
        })
        .collect();
    Ok((tools, commands))
}

/// A tool as the agent sees it: the craft's own words, and of what it takes only what may be given.
fn offered(o: &Offered, about: &str, schema: &Value) -> Value {
    let mut schema = schema.clone();
    let given = |name: &str| o.args.iter().any(|(a, _)| *a == name);
    if let Some(p) = schema.get_mut("properties").and_then(Value::as_object_mut) {
        p.retain(|name, _| given(name));
    }
    if let Some(m) = schema.get_mut("required").and_then(Value::as_array_mut) {
        m.retain(|name| name.as_str().is_some_and(given));
    }
    json!({ "tool": o.name, "changes": o.changes, "about": about, "arguments": schema })
}

fn what_can_be_done(r: &Reach, a: &Args) -> Said<Value> {
    let d = document(r, a)?;
    let (mut tools, mut commands) = asked(r, d.craft, &d.program)?;
    let mut v = json!({ "path": more::named(&d.p, &d.real), "place": d.p.root.name, "program": d.editor.name });
    match unchangeable(r, &d) {
        Ok(()) => v["how"] = json!("Give these to document_read (those with changes: false) or document_change. Fileflop opens and saves the document; no tool takes a file."),
        Err(why) => {
            // (Then what changes it isn't listed at all.)
            for l in [&mut tools, &mut commands] {
                l.retain(|t| t["changes"] == false);
            }
            v["how"] = json!("Give these to document_read.");
            v["no_changes"] = json!(why);
        }
    }
    if let Some(run) = d.craft.runs.filter(|_| !commands.is_empty()) {
        tools.push(json!({
            "tool": run,
            "about": "Runs one of \"commands\" below, with its params. \"only\" names the params that may be given here.",
            "arguments": { "type": "object", "properties": { "command": { "type": "string" }, "params": { "type": "object" } }, "required": ["command"] },
        }));
        v["commands"] = json!(commands);
    }
    v["tools"] = json!(tools);
    // (On one line: it is long enough.)
    Ok(json!({ "content": [{ "type": "text", "text": v.to_string() }] }))
}

// ───────────────────────── checking the calls ─────────────────────────

/// A call that may be made, as the craft gets it (but for which document).
#[derive(Debug)]
struct Step {
    tool: &'static str,
    /// For the answer: the tool, or the command.
    shown: String,
    arguments: Map<String, Value>,
    changes: bool,
}

/// Whether a text could be the way to a file: from the top, from a home, up, or as an address of one.
fn like_a_path(s: &str) -> bool {
    let s = s.trim_start_matches(|c: char| c.is_whitespace() || c.is_control());
    s.starts_with(['/', '~', '\\']) || s.contains("..") || s.get(..5).is_some_and(|b| b.eq_ignore_ascii_case("file:"))
}

/// The first text in an argument, however deep, that is like a path. (Names inside it count too.)
fn path_in(v: &Value) -> Option<&str> {
    match v {
        Value::String(s) => Some(s.as_str()).filter(|s| like_a_path(s)),
        Value::Array(a) => a.iter().find_map(path_in),
        Value::Object(o) => o.iter().find_map(|(k, v)| Some(k.as_str()).filter(|k| like_a_path(k)).or_else(|| path_in(v))),
        _ => None,
    }
}

fn check_args(what: &str, o: &Offered, given: &Map<String, Value>) -> Said<()> {
    for (name, v) in given {
        let Some((_, kind)) = o.args.iter().find(|(a, _)| a == name) else {
            let short: String = name.chars().take(60).collect();
            let takes = o.args.iter().map(|(a, _)| *a).collect::<Vec<_>>().join(", ");
            return Err(format!("{what} doesn't take \"{short}\" here. It takes: {}.", if takes.is_empty() { "nothing" } else { &takes }));
        };
        if *kind == Kind::Plain {
            if let Some(path) = path_in(v) {
                let short: String = path.chars().take(60).collect();
                return Err(format!("\"{short}\" in \"{name}\" of {what} looks like a path. No call may name a file."));
            }
        }
    }
    Ok(())
}

/// The calls asked for, each checked against the craft's list. `change`: whether they may change the document.
fn steps(c: &'static Craft, calls: Option<&Value>, change: bool) -> Said<Vec<Step>> {
    const SHAPE: &str = "\"calls\" is a JSON list, like [{\"tool\": \"get_text\", \"arguments\": {}}].";
    let read: Value;
    let list = match calls {
        Some(Value::Array(l)) => l,
        Some(Value::String(text)) => {
            read = serde_json::from_str(text).map_err(|e| format!("{SHAPE} This isn't JSON: {e}."))?;
            read.as_array().ok_or(SHAPE)?
        }
        _ => return Err(SHAPE.into()),
    };
    if list.is_empty() || list.len() > MOST_CALLS {
        return Err(format!("Give at least one call and at most {MOST_CALLS}. These are {}.", list.len()));
    }
    let mut out = Vec::new();
    for (i, call) in list.iter().enumerate() {
        out.push(step(c, call, change).map_err(|e| format!("Call {}: {e} Nothing was done.", i + 1))?);
    }
    Ok(out)
}

fn step(c: &'static Craft, call: &Value, change: bool) -> Said<Step> {
    let none = Map::new();
    let object = |v: Option<&Value>, what: &str| match v {
        None | Some(Value::Null) => Ok(none.clone()),
        Some(Value::Object(o)) => Ok(o.clone()),
        _ => Err(format!("\"{what}\" is an object, like {{\"text\": \"Hello\"}}.")),
    };
    let name = call.get("tool").and_then(Value::as_str).ok_or("it has no \"tool\".")?;
    let given = object(call.get("arguments"), "arguments")?;
    let step = if let Some(runs) = c.runs.filter(|r| *r == name) {
        let id = given.get("command").and_then(Value::as_str).ok_or(format!("{runs} needs a \"command\"."))?;
        let short: String = id.chars().take(60).collect();
        let o = c.command(id).ok_or(format!("the command \"{short}\" isn't offered. document_tools lists those that are."))?;
        if let Some(other) = given.keys().find(|k| !matches!(k.as_str(), "command" | "params")) {
            return Err(format!("{runs} doesn't take \"{}\" here. It takes: command, params.", other.chars().take(60).collect::<String>()));
        }
        let params = object(given.get("params"), "params")?;
        check_args(o.name, o, &params)?;
        let arguments = [("command".to_string(), json!(o.name)), ("params".to_string(), Value::Object(params))].into_iter().collect();
        Step { tool: runs, shown: o.name.into(), arguments, changes: o.changes }
    } else {
        let short: String = name.chars().take(60).collect();
        let Some(o) = c.tool(name) else {
            return Err(match c.why_closed(name) {
                Some(why) => format!("{short} is closed to agents: {why}."),
                None => format!("there is no \"{short}\". document_tools lists what can be done."),
            });
        };
        check_args(o.name, o, &given)?;
        Step { tool: o.name, shown: o.name.into(), arguments: given, changes: o.changes }
    };
    if step.changes && !change {
        return Err(format!("{} changes the document: that is for document_change.", step.shown));
    }
    Ok(step)
}

// ───────────────────────── a run ─────────────────────────

/// What the calls answered, as far as it goes in one answer.
struct Answers {
    /// Where the scratch folder is, taken out of every text.
    scratch: String,
    parts: Vec<Value>,
    /// One for each call made.
    calls: Vec<Value>,
    text: usize,
    pictures: usize,
    picture_bytes: usize,
}

impl Answers {
    fn say(&mut self, text: &str) {
        self.parts.push(json!({ "type": "text", "text": text }));
    }

    fn add(&mut self, step: &Step, content: Vec<Value>, failed: bool) {
        let before = self.parts.len();
        for part in content {
            let text = |key: &str| part.get(key).and_then(Value::as_str).unwrap_or_default();
            match text("type") {
                "text" => {
                    let all = text("text").replace(&format!("{}/", self.scratch), "").replace(&self.scratch, "");
                    let mut end = all.len().min(MOST_TEXT.saturating_sub(self.text));
                    while !all.is_char_boundary(end) {
                        end -= 1;
                    }
                    self.text += end;
                    self.say(&all[..end]);
                    if end < all.len() {
                        self.say(&format!("(Cut here: this answer is {} characters longer than fits. Ask for a part: a page, a range, a slide.)", all[end..].chars().count()));
                    }
                }
                "image" if ["image/png", "image/jpeg", "image/webp", "image/gif"].contains(&text("mimeType")) => {
                    let data = text("data");
                    if self.pictures == MOST_PICTURES || self.picture_bytes + data.len() > MOST_PICTURE_BYTES || base64::engine::general_purpose::STANDARD.decode(data).is_err() {
                        self.say(&format!("(A picture is left out: at most {MOST_PICTURES} and {} go in one answer. Ask for it by itself, or smaller.)", model::human_size(MOST_PICTURE_BYTES as u64)));
                    } else {
                        self.pictures += 1;
                        self.picture_bytes += data.len();
                        self.parts.push(json!({ "type": "image", "data": data, "mimeType": text("mimeType") }));
                    }
                }
                _ => self.say("(Something that is neither text nor a picture is left out.)"),
            }
        }
        self.calls.push(json!({ "call": self.calls.len() + 1, "tool": step.shown, "ok": !failed, "parts": self.parts.len() - before }));
    }

    /// The answer: first what was done, then what each call said.
    fn give(self, about: Value, failed: bool) -> Value {
        let mut about = about;
        about["calls"] = json!(self.calls);
        let mut content = vec![json!({ "type": "text", "text": about.to_string() })];
        content.extend(self.parts);
        let mut v = json!({ "content": content });
        if failed {
            v["isError"] = json!(true);
        }
        v
    }
}

fn work(r: &Reach, a: &Args, change: bool) -> Said<Value> {
    let d = document(r, a)?;
    let shown = more::named(&d.p, &d.real);
    let closed = || -> Said<()> {
        if change && r.app.hub.opens.editing(&d.real) {
            return Err(format!("\"{}\" {OPEN_NOW}", d.name));
        }
        Ok(())
    };
    if change {
        unchangeable(r, &d)?;
        closed()?;
    }
    let steps = steps(d.craft, a.0.get("calls"), change)?;

    let _turn = Turn::take(&r.user.id)?;
    // (As it is before it is read: a change made meanwhile is seen when it is saved.)
    let stamp = std::fs::metadata(&d.real).map(|m| crate::editors::stamp_of(&m)).map_err(|_| NOT_SEEN)?;
    let scratch = Scratch::make().map_err(|_| NO_SCRATCH)?;
    let copy = copied(&d, &scratch)?;
    let mut o = open(d.craft, &d.program, &scratch, Some(&copy)).map_err(|e| format!("\"{}\" couldn't be opened. {}", d.name, tidy(&e.sentence(), &scratch)))?;

    let mut answers = Answers { scratch: scratch.dir().to_string_lossy().into_owned(), parts: Vec::new(), calls: Vec::new(), text: 0, pictures: 0, picture_bytes: 0 };
    let mut about = json!({ "path": shown, "place": d.p.root.name });
    if change {
        about["saved"] = json!(false);
    }
    let mut changed = false;
    for (i, step) in steps.iter().enumerate() {
        let mut arguments = step.arguments.clone();
        if let Some(doc) = &o.doc {
            arguments.insert("doc".into(), doc.clone());
        }
        let (content, failed, over) = match o.session.tool(step.tool, Value::Object(arguments)) {
            Ok((content, failed)) => (content, failed, false),
            Err(e) => (vec![json!({ "type": "text", "text": e.sentence() })], true, true),
        };
        answers.add(step, content, failed);
        if failed {
            let after = if i + 1 < steps.len() { " The calls after it weren't made." } else { "" };
            let saved = if change { " Nothing was saved: the document is as it was." } else { "" };
            let why = if over { " and the document was closed" } else { "" };
            about["note"] = json!(format!("Call {} failed{why}.{after}{saved}", i + 1));
            return Ok(answers.give(about, true));
        }
        changed |= step.changes;
    }
    if !changed {
        if change {
            about["note"] = json!("No call changed the document, so there was nothing to save.");
        }
        return Ok(answers.give(about, false));
    }

    // Saved by the craft in the scratch folder, looked at, and put in the file's place.
    let not_saved = |why: String| format!("The calls went well, but nothing was saved: the document is as it was. {why}");
    let before = std::fs::symlink_metadata(&copy).map(|m| crate::editors::stamp_of(&m)).ok();
    save(d.craft, &mut o, &copy).map_err(|e| not_saved(tidy(&e.sentence(), &scratch)))?;
    drop(o);
    let bad = || not_saved("What the program made of it isn't right.".into());
    let md = std::fs::symlink_metadata(&copy).map_err(|_| bad())?;
    if !md.is_file() || md.len() == 0 || Some(crate::editors::stamp_of(&md)) == before || !starts_right(&d.ext, &start_of(&copy).map_err(|_| bad())?) {
        return Err(bad());
    }
    if md.len() > MOST_FILE {
        return Err(not_saved(format!("It became bigger than {}.", model::human_size(MOST_FILE))));
    }
    closed().map_err(not_saved)?;
    let mut made = std::fs::File::open(&copy).map_err(|_| bad())?;
    crate::editors::put_made(r.app, r.user, &d.p.root.id, &shown, &stamp, &mut made, md.len(), "by an agent").map_err(|e| not_saved(words_of(e)))?;
    about["saved"] = json!(true);
    about["note"] = json!("The version of before is in the trash.");
    Ok(answers.give(about, false))
}

/// A craft's own words without the scratch folder in them.
fn tidy(words: &str, scratch: &Scratch) -> String {
    words.replace(&format!("{}/", scratch.dir().display()), "")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn craft(folder: &str) -> &'static Craft {
        all().find(|c| c.folder == folder).unwrap()
    }

    #[test]
    fn what_looks_like_a_path_is_seen() {
        for s in ["/etc/passwd", " /data", "~", "~/x", "file:///x", "FILE:x", "..", "a/../b", "\\\\server\\x", "\t/x", "\u{0}/x"] {
            assert!(like_a_path(s), "{s:?}");
        }
        for s in ["", "A1:B2", "Sheet1!A1", "https://example.com/a", "dd/mm/yyyy", "#FF0000", "Heading 1", "fil", "é/x"] {
            assert!(!like_a_path(s), "{s:?}");
        }
    }

    #[test]
    fn only_listed_calls_with_listed_arguments_pass() {
        let ask = |folder: &str, calls: Value, change: bool| steps(craft(folder), Some(&calls), change);
        // What goes into the document may say anything; what names something may not look like a path.
        assert!(ask("wordcraft", json!([{ "tool": "type_text", "arguments": { "text": "/ or ../../etc/passwd or file:///x" } }]), true).is_ok());
        assert!(ask("gridcraft", json!([{ "tool": "write_range", "arguments": { "range": "A1", "values": [["/x", "=SUM(A1)"]] } }]), true).is_ok());
        for (folder, call, says) in [
            ("gridcraft", json!({ "tool": "read_range", "arguments": { "range": "/etc/passwd" } }), "looks like a path"),
            ("gridcraft", json!({ "tool": "sort_range", "arguments": { "keys": [{ "column": "../x" }] } }), "looks like a path"),
            ("gridcraft", json!({ "tool": "sort_range", "arguments": { "keys": [{ "/x": 1 }] } }), "looks like a path"),
            ("wordcraft", json!({ "tool": "execute", "arguments": { "command": "insert.link", "params": { "url": "file:///etc/passwd", "text": "x" } } }), "looks like a path"),
            ("wordcraft", json!({ "tool": "execute", "arguments": { "command": "insert.textFromFile", "params": { "path": "x" } } }), "isn't offered"),
            ("wordcraft", json!({ "tool": "execute", "arguments": { "command": "format.bold", "params": { "path": "x" } } }), "doesn't take \"path\""),
            ("wordcraft", json!({ "tool": "execute", "arguments": { "command": "format.bold", "doc": 1 } }), "doesn't take \"doc\""),
            ("wordcraft", json!({ "tool": "open_document", "arguments": { "path": "x" } }), "closed to agents"),
            ("wordcraft", json!({ "tool": "get_text", "arguments": { "doc": 1 } }), "doesn't take \"doc\""),
            ("gridcraft", json!({ "tool": "execute_command", "arguments": { "command": "file.open" } }), "closed to agents"),
            ("deckcraft", json!({ "tool": "insert_picture", "arguments": { "path": "x" } }), "closed to agents"),
            ("pdfcraft", json!({ "tool": "comment_add", "arguments": { "page": 1, "type": "attachment", "path": "x" } }), "doesn't take \"path\""),
            ("pdfcraft", json!({ "tool": "doc_watermark", "arguments": { "file": "x" } }), "doesn't take \"file\""),
            ("pdfcraft", json!({ "tool": "made_up_later", "arguments": {} }), "there is no"),
            ("pdfcraft", json!({ "arguments": {} }), "no \"tool\""),
            ("pdfcraft", json!({ "tool": "doc_info", "arguments": [] }), "is an object"),
        ] {
            let e = ask(folder, json!([call]), true).unwrap_err();
            assert!(e.contains(says) && e.starts_with("Call 1: ") && e.ends_with("Nothing was done."), "{call}: {e}");
        }
        // Reading only reads.
        assert!(ask("wordcraft", json!([{ "tool": "type_text", "arguments": { "text": "x" } }]), false).unwrap_err().contains("document_change"));
        assert!(ask("wordcraft", json!([{ "tool": "execute", "arguments": { "command": "caret.docEnd" } }]), false).is_ok());
        // The list itself: as text or as it is, not empty, not too long.
        assert!(steps(craft("pdfcraft"), Some(&json!("[{\"tool\": \"doc_info\"}]")), false).is_ok());
        for bad in [json!("no"), json!("{}"), json!([]), json!(vec![json!({ "tool": "doc_info" }); 51]), json!(3)] {
            assert!(steps(craft("pdfcraft"), Some(&bad), false).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_file_is_what_its_name_says() {
        assert!(starts_right("docx", b"PK\x03\x04rest") && starts_right("pdf", b"\n%PDF-1.7") && starts_right("rtf", b"{\\rtf1") && starts_right("fodt", b"\xEF\xBB\xBF<?xml"));
        for (ext, start) in [("xlsx", &b"plain text"[..]), ("xlsx", b""), ("docx", &[0xD0, 0xCF, 0x11, 0xE0]), ("pdf", b"PK\x03\x04"), ("rtf", b"x"), ("fodt", b"x")] {
            assert!(!starts_right(ext, start), "{ext}");
        }
        // Every ending a craft saves is one that is looked at.
        for (c, x) in lists::CRAFTS.iter().flat_map(|c| c.saves.iter().map(move |x| (c, x))) {
            assert!(!starts_right(x, b"??"), "{} .{x}", c.folder);
        }
    }

    #[test]
    fn answers_are_cut_and_say_so() {
        let mut a = Answers { scratch: "/tmp/scratch-1".into(), parts: vec![], calls: vec![], text: 0, pictures: 0, picture_bytes: 0 };
        let s = Step { tool: "x", shown: "x".into(), arguments: Map::new(), changes: false };
        let picture = json!({ "type": "image", "data": "aGk=", "mimeType": "image/png" });
        a.add(&s, vec![json!({ "type": "text", "text": "in /tmp/scratch-1/document.docx" }), picture.clone(), picture.clone(), picture.clone(), picture, json!({ "type": "resource" })], false);
        assert_eq!(a.parts[0]["text"], "in document.docx");
        assert_eq!(a.parts.iter().filter(|p| p["type"] == "image").count(), 3);
        assert!(a.parts[4]["text"].as_str().unwrap().contains("left out") && a.parts[5]["text"].as_str().unwrap().contains("left out"));
        a.add(&s, vec![json!({ "type": "text", "text": "é".repeat(MOST_TEXT) })], false);
        assert!(a.parts.last().unwrap()["text"].as_str().unwrap().starts_with("(Cut here"));
        assert!(a.text <= MOST_TEXT);
        assert_eq!(a.calls[1]["parts"], 2);
    }
}
