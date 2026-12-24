//! Every place of the page has an address of its own, after the `#` (plan 052): a folder, a file in it, Photos,
//! a collection, a mount, a pad, a page of the control panel. The browser's back and forward walk through them,
//! a reload stays where it was, and an address opened while signed out leads there after signing in.
//!
//! An address is no sharing link and gives no right: it names a place by ids and paths only, the server checks
//! every request as before, and someone who may not see the place is told only "That place isn't there, or you
//! may not see it.". What follows `#` never reaches the server (nor the sign-in provider: `start.js` keeps it in
//! the tab's `sessionStorage` through that round trip). An address from outside is read strictly
//! (`from_address`) and only ever leads to looking: nothing is changed because of one.
//!
//! The shapes (each part of a path percent-encoded on its own):
//! `#/files/<root>/<path>` (`?open=<name>`: that file in the preview; `?select=<name>`: selected), `#/photos`,
//! `#/recent`, `#/shared`, `#/trash` (each with `?root=<root>`), `#/starred`, `#/settings`,
//! `#/collection/<id>/<path>`, `#/storage/<mount>/<path>`, `#/pads`, `#/pad/<id>`, `#/admin`, `#/admin/<page>`.
//!
//! The page tells the browser where it is once per frame (`address_frame`): going somewhere else pushes an entry,
//! the preview opening or closing and another pad replace it (`step`).

use crate::app::{FileflopApp, Place};
use crate::lang::t;
use crate::net;
use fileflop_shared::opening::Opening;
use std::path::PathBuf;

/// The longest address read; a longer one goes to the top.
pub const MOST: usize = 2000;
/// The most parts a path of an address may have.
const MOST_PARTS: usize = 64;
/// What someone is told when an address leads nowhere they may go (never which of the two).
pub const NOT_THERE: &str = crate::lang::tl("That place isn't there, or you may not see it.");

/// Where the page is, as an address names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Where {
    /// A folder of one of the person's places (`root`), by the names along its path; a file in it shown in the
    /// preview (`open`) or selected (`select`).
    Files { root: String, path: Vec<String>, open: Option<String>, select: Option<String> },
    /// Photos, Recent, Shared by me and the Trash are of one place (None: the first one).
    Photos(Option<String>),
    Recent(Option<String>),
    Shared(Option<String>),
    Trash(Option<String>),
    Starred,
    Settings,
    /// A collection, and a folder inside it.
    Collection { id: String, path: Vec<String> },
    /// An FTP, S3 or SMB mount, and a folder inside it.
    Storage { mount: String, path: Vec<String> },
    /// The Scratchpad, with no pad open.
    Pads,
    Pad(String),
    /// A page of the control panel ("start": its first page).
    Admin(String),
}

/// What the browser is told when the place changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Same,
    /// A new entry: back comes here again.
    Push,
    /// The entry shown is changed: back doesn't walk through every file looked at.
    Replace,
}

/// The id of the control panel's first page (as `panel::overview`).
const ADMIN_START: &str = "start";

fn path_part(out: &mut String, parts: &[String]) {
    for p in parts {
        out.push('/');
        out.push_str(&net::encode(p));
    }
}

/// The address of a place: what follows `#`.
pub fn to_address(w: &Where) -> String {
    let mut out = String::from("/");
    let with_root = |out: &mut String, kind: &str, root: &Option<String>| {
        out.push_str(kind);
        if let Some(r) = root {
            out.push_str("?root=");
            out.push_str(&net::encode(r));
        }
    };
    match w {
        Where::Files { root, path, open, select } => {
            out.push_str("files/");
            out.push_str(&net::encode(root));
            path_part(&mut out, path);
            let mut asks = Vec::new();
            if let Some(o) = open {
                asks.push(format!("open={}", net::encode(o)));
            }
            if let Some(s) = select {
                asks.push(format!("select={}", net::encode(s)));
            }
            if !asks.is_empty() {
                out.push('?');
                out.push_str(&asks.join("&"));
            }
        }
        Where::Photos(r) => with_root(&mut out, "photos", r),
        Where::Recent(r) => with_root(&mut out, "recent", r),
        Where::Shared(r) => with_root(&mut out, "shared", r),
        Where::Trash(r) => with_root(&mut out, "trash", r),
        Where::Starred => out.push_str("starred"),
        Where::Settings => out.push_str("settings"),
        Where::Collection { id, path } => {
            out.push_str("collection/");
            out.push_str(&net::encode(id));
            path_part(&mut out, path);
        }
        Where::Storage { mount, path } => {
            out.push_str("storage/");
            out.push_str(&net::encode(mount));
            path_part(&mut out, path);
        }
        Where::Pads => out.push_str("pads"),
        Where::Pad(id) => {
            out.push_str("pad/");
            out.push_str(&net::encode(id));
        }
        Where::Admin(page) if page == ADMIN_START => out.push_str("admin"),
        Where::Admin(page) => {
            out.push_str("admin/");
            out.push_str(&net::encode(page));
        }
    }
    out
}

/// `%XX` decoded, strictly: two hex digits after every `%`, and UTF-8 in the end.
fn decode(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let hex = |c: u8| (c as char).to_digit(16);
            let (hi, lo) = (hex(*b.get(i + 1)?)?, hex(*b.get(i + 2)?)?);
            out.push((hi * 16 + lo) as u8);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// A name along a path, decoded: never empty, `.`, `..`, a slash, a backslash or a control character.
fn name(raw: &str) -> Option<String> {
    let n = decode(raw)?;
    let bad = n.is_empty() || n == "." || n == ".." || n.len() > 255 || n.chars().any(|c| c == '/' || c == '\\' || c.is_control());
    (!bad).then_some(n)
}

/// An id (a place, mount, collection, pad or page): letters, digits and `-_.:` only.
fn id(raw: &str) -> Option<String> {
    let n = decode(raw)?;
    let ok = !n.is_empty() && n.len() <= 128 && n != "." && n != ".." && n.chars().all(|c| c.is_ascii_alphanumeric() || "-_.:".contains(c));
    ok.then_some(n)
}

/// Reads an address (what follows `#`, with or without the `#`). None for anything that isn't one of the shapes
/// exactly: the page then goes to the top.
pub fn from_address(fragment: &str) -> Option<Where> {
    if fragment.len() > MOST {
        return None;
    }
    let f = fragment.strip_prefix('#').unwrap_or(fragment);
    let f = f.strip_prefix('/')?;
    let (way, asks) = match f.split_once('?') {
        Some((w, a)) => (w, Some(a)),
        None => (f, None),
    };
    // (A slash at the end is no part.)
    let way = way.strip_suffix('/').unwrap_or(way);
    let mut parts = way.split('/');
    let kind = parts.next()?;
    let rest: Vec<&str> = parts.collect();
    if rest.len() > MOST_PARTS {
        return None;
    }
    let names = |from: &[&str]| from.iter().map(|p| name(p)).collect::<Option<Vec<String>>>();
    // The `?…` part: only the keys a shape knows, each at most once.
    let mut given: Vec<(&str, &str)> = Vec::new();
    if let Some(a) = asks {
        for pair in a.split('&') {
            let (k, v) = pair.split_once('=')?;
            if given.iter().any(|(had, _)| *had == k) {
                return None;
            }
            given.push((k, v));
        }
    }
    let only = |keys: &[&str]| given.iter().all(|(k, _)| keys.contains(k));
    let value = |key: &str| given.iter().find(|(k, _)| *k == key).map(|(_, v)| *v);
    let root_of = || -> Option<Option<String>> {
        if !rest.is_empty() || !only(&["root"]) {
            return None;
        }
        match value("root") {
            Some(r) => Some(Some(id(r)?)),
            None => Some(None),
        }
    };
    let plain = |w: Where| (rest.is_empty() && given.is_empty()).then_some(w);
    match kind {
        "files" => {
            let (root, path) = rest.split_first()?;
            if !only(&["open", "select"]) {
                return None;
            }
            let open = match value("open") {
                Some(v) => Some(name(v)?),
                None => None,
            };
            let select = match value("select") {
                Some(v) => Some(name(v)?),
                None => None,
            };
            Some(Where::Files { root: id(root)?, path: names(path)?, open, select })
        }
        "photos" => Some(Where::Photos(root_of()?)),
        "recent" => Some(Where::Recent(root_of()?)),
        "shared" => Some(Where::Shared(root_of()?)),
        "trash" => Some(Where::Trash(root_of()?)),
        "starred" => plain(Where::Starred),
        "settings" => plain(Where::Settings),
        "pads" => plain(Where::Pads),
        "collection" | "storage" => {
            let (first, path) = rest.split_first()?;
            if !given.is_empty() {
                return None;
            }
            let (first, path) = (id(first)?, names(path)?);
            Some(if kind == "collection" { Where::Collection { id: first, path } } else { Where::Storage { mount: first, path } })
        }
        "pad" if rest.len() == 1 && given.is_empty() => Some(Where::Pad(id(rest[0])?)),
        "admin" if rest.is_empty() && given.is_empty() => Some(Where::Admin(ADMIN_START.into())),
        "admin" if rest.len() == 1 && given.is_empty() => Some(Where::Admin(id(rest[0])?)),
        _ => None,
    }
}

/// The same place, but for what is looked at or selected in it (a folder), or which pad is open.
fn same_spot(a: &Where, b: &Where) -> bool {
    match (a, b) {
        (Where::Files { root: r1, path: p1, .. }, Where::Files { root: r2, path: p2, .. }) => r1 == r2 && p1 == p2,
        (Where::Pads | Where::Pad(_), Where::Pads | Where::Pad(_)) => true,
        _ => a == b,
    }
}

/// What the browser is told when the page went from `told` (None: nothing told yet, or it was wrong) to `now`.
/// Going somewhere pushes; the preview opening or closing, and another pad, replace. What is selected never
/// counts: an address that selected something stays as it was until the place changes.
pub fn step(told: Option<&Where>, now: &Where) -> Step {
    let Some(old) = told else { return Step::Replace };
    let without_select = |w: &Where| match w {
        Where::Files { root, path, open, .. } => Where::Files { root: root.clone(), path: path.clone(), open: open.clone(), select: None },
        other => other.clone(),
    };
    if without_select(old) == without_select(now) {
        Step::Same
    } else if same_spot(old, now) {
        Step::Replace
    } else {
        Step::Push
    }
}

// ───────────────────────── the page ─────────────────────────

/// What the page told the browser, and what it waits for.
#[derive(Default)]
pub struct AddressState {
    /// The place the browser's address shows (None: nothing told yet, or it is to be put right).
    told: Option<Where>,
    /// A folder gone to from an address: what to open or select in it once it is listed.
    arriving: Option<Arrival>,
    /// The browser's back and forward are heard (once).
    heard: bool,
    /// The tab's title as last set.
    title: String,
    /// Addresses are switched off, and the browser was told to drop the one it showed.
    dropped: bool,
}

struct Arrival {
    dir: PathBuf,
    open: Option<String>,
    select: Option<String>,
}

impl FileflopApp {
    /// Where the page is now; None where it has no address (a search): the address stays as it was.
    pub fn where_now(&self) -> Option<Where> {
        let root = || self.roots.get(self.root).map(|r| r.id.clone());
        Some(match &self.place {
            Place::Files(dir) => {
                let path = dir.strip_prefix(&self.home).ok()?.iter().map(|p| p.to_string_lossy().to_string()).collect();
                let shown = self.viewer.as_ref().map(|v| &v.entry).or(self.text_editor.as_ref().map(|e| &e.entry));
                let open = shown.filter(|e| e.path.parent() == Some(dir.as_path())).map(|e| e.name.clone());
                Where::Files { root: root()?, path, open, select: None }
            }
            Place::Photos => Where::Photos(Some(root()?)),
            Place::Recent => Where::Recent(Some(root()?)),
            Place::Shared => Where::Shared(Some(root()?)),
            Place::Trash => Where::Trash(Some(root()?)),
            Place::Starred => Where::Starred,
            Place::Settings => Where::Settings,
            Place::Search => return None,
            Place::Remote => {
                let r = self.remote.as_ref()?;
                Where::Storage { mount: r.mount.id.clone(), path: r.path.split('/').filter(|p| !p.is_empty()).map(str::to_string).collect() }
            }
            Place::Pads => match &self.pads.open {
                Some(p) => Where::Pad(p.client.pad.clone()),
                None => Where::Pads,
            },
            Place::Panel => Where::Admin(self.panel.page.to_string()),
            Place::Collection(key) => {
                let (id, inside) = fileflop_shared::collections::split_key(key);
                Where::Collection { id: id.to_string(), path: inside.split('/').filter(|p| !p.is_empty()).map(str::to_string).collect() }
            }
        })
    }

    /// The address of a file or folder of the place shown, to send to someone: a folder's own, a file's folder
    /// with the file selected. None where things aren't of the place shown (a collection, the trash, a mount
    /// of FTP, S3 or SMB, things starred elsewhere).
    pub fn address_of(&self, e: &crate::model::Entry) -> Option<String> {
        if !self.addresses_on() || !matches!(self.place, Place::Files(_) | Place::Photos | Place::Recent | Place::Starred | Place::Search) || self.collection_item(&e.path).is_some() || self.elsewhere(&e.path).is_some() {
            return None;
        }
        let root = self.roots.get(self.root)?.id.clone();
        let parts = |p: &std::path::Path| -> Option<Vec<String>> { Some(p.strip_prefix(&self.home).ok()?.iter().map(|s| s.to_string_lossy().to_string()).collect()) };
        let w = if e.is_dir {
            Where::Files { root, path: parts(&e.path)?, open: None, select: None }
        } else {
            Where::Files { root, path: parts(e.path.parent()?)?, open: None, select: Some(e.name.clone()) }
        };
        let base = self.state.as_ref().map(|s| s.public_url.trim_end_matches('/').to_string()).unwrap_or_default();
        Some(format!("{base}/#{}", to_address(&w)))
    }

    /// "Copy address": on the clipboard, and said so.
    pub fn copy_address(&mut self, e: &crate::model::Entry) {
        if let Some(a) = self.address_of(e) {
            self.ctx.copy_text(a);
            self.toast(t("Address copied. It works for people who may see this."));
        }
    }

    /// Someone may not go there, or it is gone: the top of the first place, and the one line.
    fn not_there(&mut self) {
        self.address.arriving = None;
        self.address.told = None;
        self.viewer = None;
        self.show_start();
        self.oops(crate::lang::look(NOT_THERE));
    }

    /// Goes to the place an address names (from the browser, or for a picture). Only looking: nothing changes.
    pub fn go_address(&mut self, fragment: &str) {
        let f = fragment.trim_start_matches('#');
        if f.is_empty() || f == "/" {
            self.address.told = None;
            return self.show_start();
        }
        match from_address(f) {
            Some(w) => self.go_to_where(w),
            None => self.not_there(),
        }
    }

    fn root_index(&self, id: &Option<String>) -> Option<usize> {
        match id {
            Some(id) => self.roots.iter().position(|r| &r.id == id),
            None => (self.root < self.roots.len()).then_some(self.root),
        }
    }

    /// Shows one of the person's places (without going to its top when it is the one shown).
    fn address_root(&mut self, i: usize) {
        if i != self.root {
            self.show_root(i);
        }
        self.remote = None;
    }

    fn go_to_where(&mut self, w: Where) {
        self.address.arriving = None;
        // (A file looked at closes, unless the address opens it again.)
        self.viewer = None;
        let may = self.may();
        match &w {
            Where::Files { root, path, open, select } => {
                let Some(i) = self.root_index(&Some(root.clone())) else { return self.not_there() };
                self.address_root(i);
                let dir = self.home.join(path.join("/"));
                let listed = self.place == Place::Files(dir.clone()) && !self.listing;
                self.go(Place::Files(dir.clone()));
                self.address.arriving = Some(Arrival { dir: dir.clone(), open: open.clone(), select: select.clone() });
                if listed {
                    self.address_listed(&dir);
                }
            }
            Where::Photos(r) | Where::Recent(r) | Where::Shared(r) | Where::Trash(r) => {
                let Some(i) = self.root_index(r) else { return self.not_there() };
                self.address_root(i);
                let place = match &w {
                    Where::Photos(_) => Place::Photos,
                    Where::Recent(_) => Place::Recent,
                    Where::Shared(_) => Place::Shared,
                    _ => Place::Trash,
                };
                self.go(place);
            }
            Where::Starred => self.go(Place::Starred),
            Where::Settings => self.go(Place::Settings),
            Where::Collection { id, path } => {
                let key = std::iter::once(id.clone()).chain(path.iter().cloned()).collect::<Vec<_>>().join("/");
                self.go(Place::Collection(key));
            }
            Where::Storage { mount, path } => {
                if !self.remotes.iter().any(|m| &m.id == mount) {
                    return self.not_there();
                }
                self.open_remote(mount);
                if !path.is_empty() {
                    self.remote_go(path.join("/"));
                }
            }
            Where::Pads | Where::Pad(_) if !may.pad => return self.not_there(),
            Where::Pads => self.go(Place::Pads),
            Where::Pad(id) => {
                self.go(Place::Pads);
                self.pad_open(id);
            }
            Where::Admin(page) => {
                let start = crate::panel::PanelState::default().page;
                let found = if page == start { Some(start) } else { crate::panel::pages().map(|p| p.id).find(|p| p == page) };
                let Some(found) = found.filter(|id| self.may_open_panel_page(id)) else { return self.not_there() };
                self.panel_page(found, None);
                self.go(Place::Panel);
            }
        }
        self.address.told = Some(w);
    }

    /// The folder an address led to is listed: what it opens or selects (a file that is gone: the line).
    pub(crate) fn address_listed(&mut self, dir: &std::path::Path) {
        let Some(a) = self.address.arriving.take_if(|a| a.dir == dir) else { return };
        let Some(name) = a.open.clone().or(a.select.clone()) else { return };
        let Some(e) = self.items.iter().find(|e| e.name == name).cloned() else {
            self.address.told = None;
            return self.oops(crate::lang::look(NOT_THERE));
        };
        self.selection.clear();
        self.selection.insert(e.path.clone());
        // (Only the page's own preview: never an editor's tab or a download from an address.)
        if a.open.is_some() && self.opening_of(&e) == Opening::Look {
            self.open_viewer(e);
        }
    }

    /// The folder an address led to couldn't be listed: the one line, never the server's reason.
    pub(crate) fn address_list_failed(&mut self, dir: &std::path::Path, why: String) -> String {
        if self.address.arriving.take_if(|a| a.dir == dir).is_some() {
            self.address.told = None;
            return crate::lang::look(NOT_THERE).to_string();
        }
        why
    }

    /// A collection shown couldn't be read (the page goes back to the files): the one line, and the bad
    /// address is replaced, so back doesn't lead to it again.
    pub(crate) fn address_place_failed(&mut self, why: String) -> String {
        if matches!(self.address.told, Some(Where::Collection { .. })) {
            self.address.told = None;
            return crate::lang::look(NOT_THERE).to_string();
        }
        why
    }

    /// Addresses for files and folders are on (Features in the control panel, `FILEFLOP_ADDRESSES`). Until the
    /// server said, they count as on: nothing is told the browser before then anyway.
    pub fn addresses_on(&self) -> bool {
        self.state.is_none() || self.features().addresses
    }

    /// Before leaving for the provider's sign-in: the address is kept in this tab (never sent), when they are on.
    pub(crate) fn address_keep_for_sign_in(&self) {
        if self.addresses_on() {
            keep_for_sign_in();
        }
    }

    /// Signed in now: to the address the page was opened at, when it holds one.
    pub(crate) fn address_entered(&mut self) {
        self.address.told = None;
        if !self.addresses_on() {
            return;
        }
        // (What the start asked for first, a mount opened, comes before: the address is the last word.)
        self.apply_actions();
        let f = net::fragment();
        // (A link from a mail, "#open=…", was followed already.)
        if f.trim_start_matches('#').starts_with('/') {
            self.go_address(&f);
        }
    }

    /// The browser's back or forward (or an address typed into this tab).
    fn address_popped(&mut self, fragment: String) {
        if !self.addresses_on() {
            // (Typed into the tab while they are off: ignored, and the address is plain again.)
            forget();
            return;
        }
        if self.user.is_none() {
            return;
        }
        // Typing not saved in the text editor isn't lost: it asks first, and the address stays.
        if let Some(ed) = &self.text_editor {
            if ed.changed() {
                self.close_text_editor();
                if let Some(w) = &self.address.told {
                    tell(&to_address(w), true);
                }
                return;
            }
            self.text_editor = None;
        }
        // (A question asked about things of the place left goes with it; so do two files compared.)
        if !matches!(self.dialog, Some(crate::app::Dialog::Welcome { .. })) {
            self.dialog = None;
        }
        self.compare = None;
        if from_address(&fragment).is_some_and(|w| Some(&w) == self.address.told.as_ref()) {
            return;
        }
        self.go_address(&fragment);
    }

    /// Once a frame: the browser told where the page is now, and the tab's title.
    pub(crate) fn address_frame(&mut self) {
        if !self.address.heard {
            self.address.heard = true;
            let later = self.later();
            hear(move |fragment| later(Box::new(move |app: &mut FileflopApp| app.address_popped(fragment))));
        }
        let title = self.title_now();
        if title != self.address.title {
            set_title(&title);
            self.address.title = title;
        }
        if !self.addresses_on() {
            // Switched off: the browser drops the address it shows, once, and is told nothing more.
            if !self.address.dropped {
                self.address.dropped = true;
                forget();
            }
            self.address.told = None;
            self.address.arriving = None;
            return;
        }
        self.address.dropped = false;
        if self.user.is_none() {
            self.address.told = None;
            self.address.arriving = None;
            return;
        }
        // (While a folder an address led to is listed, nothing is told: it isn't there yet.)
        if let Some(a) = &self.address.arriving {
            if self.place == Place::Files(a.dir.clone()) {
                return;
            }
            self.address.arriving = None;
        }
        let Some(now) = self.where_now() else { return };
        match step(self.address.told.as_ref(), &now) {
            Step::Same => {}
            s => {
                tell(&to_address(&now), s == Step::Push);
                self.address.told = Some(now);
            }
        }
    }

    /// "Reports · Fileflop": the place, then this Fileflop's name.
    fn title_now(&self) -> String {
        let looks = self.site_looks();
        let site = if looks.name.trim().is_empty() { "Fileflop".to_string() } else { looks.name.trim().to_string() };
        if self.user.is_none() {
            return site;
        }
        let place: String = match &self.place {
            Place::Files(dir) => {
                if let Some(v) = self.viewer.as_ref().filter(|v| v.entry.path.parent() == Some(dir.as_path())) {
                    v.entry.name.clone()
                } else if *dir == self.home {
                    self.roots.get(self.root).map(|r| if r.kind == fileflop_shared::api::RootKind::Home && r.name == "My files" { t("My files").to_string() } else { r.name.clone() }).unwrap_or_default()
                } else {
                    dir.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()
                }
            }
            Place::Photos => t("Photos").into(),
            Place::Recent => t("Recent").into(),
            Place::Starred => t("Starred").into(),
            Place::Shared => t("Shared by me").into(),
            Place::Trash => t("Trash").into(),
            Place::Search => t("Search").into(),
            Place::Settings => t("My settings").into(),
            Place::Panel => crate::panel::pages().find(|p| p.id == self.panel.page).map(|p| crate::lang::look(p.title)).unwrap_or(t("Control panel")).into(),
            Place::Pads => t("Scratchpad").into(),
            Place::Remote => self.remote.as_ref().map(|r| r.path.rsplit('/').find(|p| !p.is_empty()).unwrap_or(&r.mount.name).to_string()).unwrap_or_default(),
            Place::Collection(key) => {
                let (id, inside) = fileflop_shared::collections::split_key(key);
                match inside.rsplit('/').find(|p| !p.is_empty()) {
                    Some(last) => last.to_string(),
                    None => self.collections.list.iter().find(|c| c.id == id).map(|c| c.name.clone()).unwrap_or_default(),
                }
            }
        };
        if place.is_empty() {
            site
        } else {
            format!("{place} · {site}")
        }
    }

    /// The tab's title as last set (for pictures).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn address_title(&self) -> String {
        self.address.title.clone()
    }

    /// Signing out on purpose: the next one to sign in here starts at the top.
    pub(crate) fn address_forget(&mut self) {
        self.address.told = None;
        self.address.arriving = None;
        forget();
    }
}

// ───────────────────────── the browser's part (static/start.js) ─────────────────────────

#[cfg(target_arch = "wasm32")]
mod browser {
    use wasm_bindgen::closure::Closure;
    use wasm_bindgen::{JsCast, JsValue};

    fn call(name: &str, args: &[JsValue]) {
        let Some(w) = web_sys::window() else { return };
        let found = js_sys::Reflect::get(&w, &JsValue::from_str(name)).ok().and_then(|f| f.dyn_into::<js_sys::Function>().ok());
        if let Some(f) = found {
            let _ = match args {
                [a] => f.call1(&JsValue::NULL, a),
                [a, b] => f.call2(&JsValue::NULL, a, b),
                _ => f.call0(&JsValue::NULL),
            };
        }
    }

    /// The browser's address follows: a new entry (`push`) or the one shown changed.
    pub fn tell(address: &str, push: bool) {
        call("fileflopAddress", &[JsValue::from_str(&format!("#{address}")), JsValue::from_bool(push)]);
    }

    pub fn forget() {
        call("fileflopForgetAddress", &[]);
    }

    pub fn set_title(title: &str) {
        if let Some(d) = web_sys::window().and_then(|w| w.document()) {
            d.set_title(title);
        }
    }

    /// `went` gets what follows `#` when the browser goes back or forward.
    pub fn hear(went: impl Fn(String) + 'static) {
        let Some(window) = web_sys::window() else { return };
        let heard = Closure::<dyn Fn(String)>::new(went);
        let _ = js_sys::Reflect::set(&window, &JsValue::from_str("fileflopWentTo"), heard.as_ref());
        // (It lives as long as the page.)
        heard.forget();
    }

    /// Before leaving for the sign-in provider: the address is kept in this tab, never sent.
    pub fn keep_for_sign_in() {
        call("fileflopKeepAddress", &[]);
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod browser {
    #[cfg(test)]
    thread_local! {
        /// What the browser was told, for the tests.
        pub static TOLD: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
    }

    pub fn tell(_address: &str, _push: bool) {
        #[cfg(test)]
        TOLD.with(|t| t.borrow_mut().push(format!("{} {_address}", if _push { "push" } else { "replace" })));
    }
    pub fn forget() {
        #[cfg(test)]
        TOLD.with(|t| t.borrow_mut().push("forget".into()));
    }
    pub fn set_title(_title: &str) {}
    pub fn hear(_went: impl Fn(String) + 'static) {}
    pub fn keep_for_sign_in() {}
}

use browser::{forget, hear, keep_for_sign_in, set_title, tell};

#[cfg(test)]
mod tests {
    use super::*;

    fn files(root: &str, path: &[&str], open: Option<&str>, select: Option<&str>) -> Where {
        Where::Files { root: root.into(), path: path.iter().map(|p| p.to_string()).collect(), open: open.map(Into::into), select: select.map(Into::into) }
    }

    #[test]
    fn every_kind_of_place_comes_back_from_its_address() {
        let all = [
            files("home-u1", &[], None, None),
            files("home-u1", &["Projects", "Plan 2027", "Füße & #?%.txt"], None, None),
            files("s1a2b", &["Reports"], Some("q3 report.pdf"), None),
            files("home-u1", &["a"], None, Some("it's (1)!.txt")),
            files("home-u1", &["a"], Some("x.md"), Some("y.md")),
            Where::Photos(None),
            Where::Photos(Some("home-u1".into())),
            Where::Recent(Some("m3f".into())),
            Where::Shared(Some("home-u1".into())),
            Where::Trash(None),
            Where::Starred,
            Where::Settings,
            Where::Collection { id: "k1".into(), path: vec![] },
            Where::Collection { id: "k1".into(), path: vec!["t2".into(), "Photos".into()] },
            Where::Storage { mount: "m9".into(), path: vec![] },
            Where::Storage { mount: "m9".into(), path: vec!["in".into(), "out box".into()] },
            Where::Pads,
            Where::Pad("p0f3".into()),
            Where::Admin("start".into()),
            Where::Admin("sign-in".into()),
        ];
        for w in all {
            let a = to_address(&w);
            assert!(a.starts_with('/') && !a.contains(' ') && !a.contains('#'), "{a}");
            assert_eq!(from_address(&a), Some(w.clone()), "{a}");
            assert_eq!(from_address(&format!("#{a}")), Some(w), "with its #");
        }
        assert_eq!(to_address(&files("home-u1", &["Plan 2027"], None, Some("a b.txt"))), "/files/home-u1/Plan%202027?select=a%20b.txt");
        assert_eq!(to_address(&Where::Admin("start".into())), "/admin");
        assert_eq!(to_address(&Where::Photos(Some("home-u1".into()))), "/photos?root=home-u1");
    }

    #[test]
    fn odd_and_hostile_addresses_lead_to_the_top() {
        let long = format!("/files/home-u1/{}", "a/".repeat(1000));
        let bad = [
            "",
            "/",
            "files/home-u1",
            "/files",
            "/files/",
            "/files/home-u1/../etc",
            "/files/home-u1/a/..",
            "/files/home-u1/%2e%2e/x",
            "/files/home-u1/.",
            "/files/home-u1/a%2Fb",
            "/files/home-u1/a%5Cb",
            "/files/home-u1/a%00b",
            "/files/home-u1/a%0Ab",
            "/files/home-u1/a//b",
            "/files/home-u1/a%",
            "/files/home-u1/a%4",
            "/files/home-u1/a%zz",
            "/files/home-u1/a%+f",
            "/files/home-u1/%C3%28",
            "/files/..",
            "/files/home%2Fu1/a",
            "/files/home u1",
            "/files/home-u1?open=..",
            "/files/home-u1?open=a%2Fb",
            "/files/home-u1?delete=a.txt",
            "/files/home-u1?open=a&open=b",
            "/files/home-u1?open",
            "/photos/home-u1",
            "/photos?root=../x",
            "/photos?root=a&x=1",
            "/starred?root=a",
            "/settings/x",
            "/pad",
            "/pad/a/b",
            "/pad/..",
            "/admin/a/b",
            "/admin?x=1",
            "/collection",
            "/storage/m1?open=a",
            "/share/abc",
            "/s/token",
            "open=home-u1&path=/a",
            "javascript:alert(1)",
            "//example.com/x",
        ];
        for b in bad {
            assert_eq!(from_address(b), None, "{b}");
        }
        assert_eq!(from_address(&long), None, "over-long");
        let edge = format!("/files/home-u1/{}", "a".repeat(MOST - 15));
        assert!(edge.len() <= MOST && from_address(&edge).is_none(), "a name longer than 255");
        // (Odd but fine: a slash at the end, and capitals in the codes.)
        assert_eq!(from_address("/files/home-u1/a%2fb%41/"), None);
        assert_eq!(from_address("/files/home-u1/%41b/"), Some(files("home-u1", &["Ab"], None, None)));
    }

    /// A page signed in as alice, with her own files listed at the top.
    fn page() -> FileflopApp {
        use crate::model::{kind_of, Entry};
        use fileflop_shared::api::{Me, RootInfo, RootKind};
        let mut app = FileflopApp::new(&egui::Context::default());
        app.user = Some(Me { maintainer: false, audit_log: false, id: "u1".into(), name: "alice".into(), display: "Alice".into(), admin: false, has_password: true, linked: false, directory: false });
        app.roots = vec![RootInfo { id: "home-u1".into(), name: "My files".into(), kind: RootKind::Home, writable: true, owner: String::new(), away: String::new() }];
        app.root = 0;
        let entry = |name: &str, is_dir: bool| Entry { path: PathBuf::from("/").join(name), kind: kind_of(name, is_dir), name: name.into(), is_dir, size: 1, modified: 0 };
        let generation = app.generation;
        app.list_came(generation, 1, PathBuf::from("/"), Ok(vec![entry("Secret", true), entry("notes.txt", false), entry("setup.exe", false)]));
        app.toasts.clear();
        app
    }

    fn said(app: &FileflopApp) -> Vec<String> {
        app.toasts.iter().map(|t| t.text.clone()).collect()
    }

    #[test]
    fn a_place_one_may_not_see_leads_to_the_top_with_one_line() {
        let mut app = page();
        app.go_address("#/files/home-u2/Projects");
        assert_eq!(app.place, Place::Files(PathBuf::from("/")));
        assert_eq!(said(&app), [NOT_THERE]);
        assert!(app.address.told.is_none(), "the address is put right, not pushed");
        // A folder the server won't list: the same line, never the server's reason.
        let mut app = page();
        app.go_address("#/files/home-u1/Secret");
        assert_eq!(app.place, Place::Files(PathBuf::from("/Secret")));
        let generation = app.generation;
        app.list_came(generation, 9, PathBuf::from("/Secret"), Err("You may not read this folder.".into()));
        assert_eq!(said(&app), [NOT_THERE]);
        assert_eq!(app.place, Place::Files(PathBuf::from("/")));
        // The control panel for someone who isn't an admin, a mount that isn't theirs, a bad address.
        for a in ["/admin/people", "/storage/m1", "/files/home-u1/../x"] {
            let mut app = page();
            app.go_address(a);
            assert_eq!(said(&app), [NOT_THERE], "{a}");
            assert_eq!(app.place, Place::Files(PathBuf::from("/")), "{a}");
        }
    }

    #[test]
    fn an_address_only_looks() {
        // A file the page shows itself: in the preview, and selected.
        let mut app = page();
        app.go_address("#/files/home-u1?open=notes.txt");
        assert_eq!(app.viewer.as_ref().map(|v| v.entry.name.as_str()), Some("notes.txt"));
        assert!(app.selection.contains(&PathBuf::from("/notes.txt")));
        // One that would be downloaded (or opened in an editor's tab): only selected.
        let mut app = page();
        app.go_address("#/files/home-u1?open=setup.exe");
        assert!(app.viewer.is_none() && app.text_editor.is_none() && app.dialog.is_none());
        assert!(app.selection.contains(&PathBuf::from("/setup.exe")));
        assert!(app.toasts.is_empty());
        // A file that isn't there: the folder stays, with the line.
        let mut app = page();
        app.go_address("#/files/home-u1?select=gone.txt");
        assert_eq!(app.place, Place::Files(PathBuf::from("/")));
        assert_eq!(said(&app), [NOT_THERE]);
        assert!(app.selection.is_empty());
    }

    /// The server's word on the switch, as `/api/state` hands it.
    fn switched(app: &mut FileflopApp, on: bool) {
        let state = format!(r#"{{"version":"0","first_run":false,"me":null,"roots":[],"remotes":[],"prefs":{{}},"server":{{"addresses":{on}}},"helpers":[],"thumb_kinds":[],"provider":false,"public_url":"http://192.0.2.5:8080","sign_in_error":null}}"#);
        app.state = Some(serde_json::from_str(&state).unwrap());
    }

    fn told() -> Vec<String> {
        browser::TOLD.with(|t| std::mem::take(&mut *t.borrow_mut()))
    }

    #[test]
    fn addresses_are_on_by_default_and_off_tells_the_browser_nothing() {
        let mut app = page();
        assert!(app.addresses_on(), "before the server said, and by default");
        switched(&mut app, true);
        told();
        app.address_frame();
        assert_eq!(told(), ["replace /files/home-u1"]);
        let notes = app.items.iter().find(|e| e.name == "notes.txt").cloned().unwrap();
        assert!(app.address_of(&notes).is_some_and(|a| a == "http://192.0.2.5:8080/#/files/home-u1?select=notes.txt"));

        // Switched off (without a reload): the address the browser shows is dropped once, then nothing.
        switched(&mut app, false);
        app.address_frame();
        app.go(Place::Files(PathBuf::from("/Secret")));
        app.address_frame();
        app.address_frame();
        assert_eq!(told(), ["forget"]);
        assert!(app.address_of(&notes).is_none(), "no Copy address");
        // An address opened, or come back to: ignored, no line, the top.
        let mut app = page();
        switched(&mut app, false);
        app.address_frame();
        told();
        app.address_entered();
        app.address_popped("#/files/home-u1/Secret".into());
        assert_eq!(app.place, Place::Files(PathBuf::from("/")));
        assert!(app.toasts.is_empty());
        assert_eq!(told(), ["forget"], "an address typed into the tab is dropped again");
        // On again: the place is told at once.
        switched(&mut app, true);
        app.address_frame();
        assert_eq!(told(), ["replace /files/home-u1"]);
    }

    #[test]
    fn going_somewhere_pushes_and_the_preview_replaces() {
        let top = files("home-u1", &[], None, None);
        let reports = files("home-u1", &["Reports"], None, None);
        let looked = files("home-u1", &["Reports"], Some("a.pdf"), None);
        let other = files("home-u1", &["Reports"], Some("b.pdf"), None);
        assert_eq!(step(None, &top), Step::Replace, "the first is put in place");
        assert_eq!(step(Some(&top), &top), Step::Same);
        assert_eq!(step(Some(&top), &reports), Step::Push);
        assert_eq!(step(Some(&reports), &top), Step::Push);
        assert_eq!(step(Some(&reports), &looked), Step::Replace, "opening the preview");
        assert_eq!(step(Some(&looked), &other), Step::Replace, "the next file");
        assert_eq!(step(Some(&looked), &reports), Step::Replace, "closing it");
        assert_eq!(step(Some(&files("home-u1", &["Reports"], None, Some("a.pdf"))), &reports), Step::Same, "selecting never counts");
        assert_eq!(step(Some(&reports), &files("s1", &["Reports"], None, None)), Step::Push, "another place");
        assert_eq!(step(Some(&reports), &Where::Photos(Some("home-u1".into()))), Step::Push);
        assert_eq!(step(Some(&Where::Photos(Some("a".into()))), &Where::Photos(Some("b".into()))), Step::Push);
        assert_eq!(step(Some(&Where::Pads), &Where::Pad("p1".into())), Step::Replace, "a pad opens by itself");
        assert_eq!(step(Some(&Where::Pad("p1".into())), &Where::Pad("p2".into())), Step::Replace);
        assert_eq!(step(Some(&Where::Admin("start".into())), &Where::Admin("mail".into())), Step::Push);
        assert_eq!(step(Some(&Where::Settings), &Where::Admin("start".into())), Step::Push);
    }
}
