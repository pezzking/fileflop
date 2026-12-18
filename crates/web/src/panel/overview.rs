//! The control panel's start page: does anything need the admin, how each area stands in a line, and the
//! three things most often made. It holds no settings; each line comes from what the pages ask the server anyway.

use crate::lang::{look, t, tf, tl, tn, tnf};
use crate::app::FileflopApp;
use crate::icons::Icon;
use crate::theme::{font, Pal};
use crate::widgets::*;
use eframe::egui::{self, Color32, RichText, Ui};
use fileflop_shared::api::{AdminView, Disk, LinkInfo, MailLogEntry};
use fileflop_shared::model::human_size;
use fileflop_shared::encryption::{EncryptionInfo, KeyState};
use fileflop_shared::search::SearchInfo;
use fileflop_shared::users::UsersView;

pub const PAGE: super::Page = super::Page {
    id: "start",
    title: tl("Overview"),
    // (Its line says the version and more: drawn by the page.)
    line: "",
    icon: Icon::Sliders,
    draw: FileflopApp::start_page,
    kind: super::Kind::Report,
    words: &[],
    env: &[],
    tag: Some(FileflopApp::start_tag),
    unsaved: None,
};

/// What a page knows of something the server is asked.
#[derive(Clone, Debug, PartialEq)]
pub enum Known<T> {
    /// Not answered yet.
    Waiting,
    /// The server didn't answer.
    Failed,
    Got(T),
}

impl<T> Known<T> {
    pub fn got(&self) -> Option<&T> {
        match self {
            Known::Got(t) => Some(t),
            _ => None,
        }
    }
    fn as_ref(&self) -> Known<&T> {
        match self {
            Known::Waiting => Known::Waiting,
            Known::Failed => Known::Failed,
            Known::Got(t) => Known::Got(t),
        }
    }
}

/// Everything the start page reports on.
pub struct Facts<'a> {
    pub version: &'a str,
    /// None: not known.
    pub newest: Option<&'a str>,
    pub admin: &'a AdminView,
    /// Today, "YYYY-MM-DD", and a week from now.
    pub today: String,
    pub week: String,
    pub encryption: Known<&'a EncryptionInfo>,
    pub users: Known<&'a UsersView>,
    /// The mail log, newest first.
    pub mail_log: Known<&'a [MailLogEntry]>,
    pub search: Known<&'a SearchInfo>,
    pub links: Known<&'a [LinkInfo]>,
    pub sharing: bool,
    /// The six switches of Features: name and on.
    pub features: Vec<(&'static str, bool)>,
}

/// One line of "Needs you".
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    /// A problem (red), else a notice.
    pub problem: bool,
    pub text: String,
    /// The page that deals with it, and the button's words.
    pub page: &'static str,
    pub open: &'static str,
}

/// What needs the admin: problems first, then notices. Nothing is claimed of what isn't known.
pub fn needs(f: &Facts) -> Vec<Line> {
    let mut out = Vec::new();
    let problem = |text: String, page, open| Line { problem: true, text, page, open };
    let notice = |text: String, page, open| Line { problem: false, text, page, open };
    let mut silent: Vec<&str> = Vec::new();
    if let Some(d) = f.admin.disk.filter(|d| d.almost_full()) {
        out.push(problem(tf("The disk of the data folder is almost full: {free} free of {total}.", &[("free", &human_size(d.free)), ("total", &human_size(d.total))]), "start", ""));
    }
    match &f.encryption {
        Known::Got(e) => {
            if e.key == KeyState::Wrong {
                out.push(problem(t("The encryption key given isn't the one files were encrypted with.").into(), "encryption", t("Open encryption")));
            }
            if e.earlier_missing {
                out.push(problem(t("Files of the earlier encryption key can't be opened: that key isn't given.").into(), "encryption", t("Open encryption")));
            }
            let stuck: u64 = e.places.iter().filter_map(|p| p.counts.as_ref()).map(|c| c.stuck).sum::<u64>() + e.own.as_ref().map(|c| c.stuck).unwrap_or(0);
            if stuck > 0 {
                out.push(problem(tn(stuck, "1 file can't be opened.", "{n} files can't be opened."), "encryption", t("Open encryption")));
            }
            for p in e.places.iter().filter(|p| p.away) {
                let page = if p.kind == "Section" { "sections" } else { "mounts" };
                out.push(problem(tf("\"{name}\" can't be reached now.", &[("name", &p.name)]), page, if page == "sections" { t("Open sections") } else { t("Open storage") }));
            }
        }
        Known::Failed => silent.push(t("Encryption")),
        Known::Waiting => {}
    }
    match &f.users {
        Known::Got(v) => {
            let away = v.homes.iter().filter(|h| !h.away.is_empty()).count();
            if away > 0 {
                out.push(problem(tn(away, "1 person's files can't be reached now.", "{n} people's files can't be reached now."), "people", t("Open users")));
            }
            if !v.sync_warning.is_empty() {
                out.push(problem(v.sync_warning.clone(), "people", t("Open users")));
            }
            if let Some(err) = v.last_sync.as_ref().map(|s| s.error.as_str()).filter(|e| !e.is_empty()) {
                out.push(problem(tf("The last sync failed: {err}", &[("err", &err)]), "people", t("Open users")));
            }
            let d = &v.default_home;
            if let Some(m) = v.mounts.iter().find(|m| m.id == d.mount && m.members_see) {
                out.push(problem(tf("Members see the whole of \"{name}\", so everyone's folders in it.", &[("name", &m.name)]), "people", t("Open users")));
            }
        }
        Known::Failed => silent.push(t("Users")),
        Known::Waiting => {}
    }
    match &f.mail_log {
        Known::Got(log) => {
            if let Some(e) = log.first().filter(|e| f.admin.mail.settings.enabled && !e.sent) {
                let why = if e.why.is_empty() { t("no reason given").to_string() } else { e.why.clone() };
                out.push(problem(tf("The last mail failed: {why}.", &[("why", &why)]), "mail", t("Open e-mail")));
            }
        }
        Known::Failed => silent.push(t("E-mail")),
        Known::Waiting => {}
    }
    match &f.search {
        Known::Got(s) => {
            if s.meaning.on && !s.meaning.trouble.is_empty() {
                out.push(problem(tf("Search by meaning: {trouble}", &[("trouble", &s.meaning.trouble)]), "search", t("Open search")));
            }
        }
        Known::Failed => silent.push(t("Search")),
        Known::Waiting => {}
    }
    if let Known::Failed = f.links {
        silent.push(t("Sharing links"));
    }
    // Notices.
    if let Some(n) = f.newest.filter(|n| *n != f.version) {
        out.push(notice(tf("Version {n} is out.", &[("n", &n)]), "settings", t("Open My settings")));
    }
    let ending = f.admin.users.iter().filter(|u| !u.ended && !u.ends_on.is_empty() && u.ends_on.as_str() >= f.today.as_str() && u.ends_on.as_str() <= f.week.as_str()).count();
    if ending > 0 {
        out.push(notice(tn(ending, "1 account ends within a week.", "{n} accounts end within a week."), "people", t("Open users")));
    }
    if let Known::Got(e) = &f.encryption {
        if e.earlier_needed && !e.earlier_missing {
            out.push(notice(t("Some files still use the earlier key.").into(), "encryption", t("Open encryption")));
        }
    }
    if let Known::Got(v) = &f.users {
        if !v.to_apply.is_empty() {
            out.push(notice(tn(v.to_apply.len(), "1 person has files the default place for new users would now put elsewhere.", "{n} people have files the default place for new users would now put elsewhere."), "people", t("Open users")));
        }
    }
    if !silent.is_empty() {
        out.push(notice(tf("Some states are not known: {list} didn't answer.", &[("list", &silent.join(", "))]), "start", ""));
    }
    out.sort_by_key(|l| !l.problem);
    out
}

/// One tile: its page, caption, the big line, the small line, and a dot (a problem, or how it stands).
pub struct Tile {
    pub page: &'static str,
    pub caption: &'static str,
    pub big: String,
    pub small: String,
    pub dot: Option<bool>,
}

/// The nine tiles, each a line or two of how an area stands.
pub fn tiles(f: &Facts) -> Vec<Tile> {
    let a = f.admin;
    let not_known = || t("not known").to_string();
    let mut out = Vec::new();
    // Users.
    let admins = a.users.iter().filter(|u| u.admin).count();
    let off = a.users.iter().filter(|u| u.disabled).count();
    let ended = a.users.iter().filter(|u| u.ended).count();
    let mut small = vec![tn(admins, "1 admin", "{n} admins")];
    if off > 0 {
        small.push(tf("{n} disabled", &[("n", &off)]));
    }
    if ended > 0 {
        small.push(tf("{n} expired", &[("n", &ended)]));
    }
    out.push(Tile { page: "people", caption: t("Users"), big: tn(a.users.len(), "1 user", "{n} users"), small: small.join(" · "), dot: None });
    // Sign-in.
    let ways: Vec<&str> = [(true, t("Password")), (a.provider.enabled, "OIDC"), (a.directory.settings.enabled, "LDAP")].iter().filter(|w| w.0).map(|w| w.1).collect();
    let big = match ways.as_slice() {
        [one] => tf("{way} only", &[("way", one)]),
        [a, b] => tf("{a} and {b}", &[("a", a), ("b", b)]),
        more => more.join(", "),
    };
    let mut small = Vec::new();
    if !a.provider.enabled {
        small.push(t("OIDC off").to_string());
    }
    if !a.directory.settings.enabled {
        small.push(t("LDAP off").to_string());
    }
    if (a.provider.enabled && a.provider.create_accounts) || (a.directory.settings.enabled && a.directory.settings.create_accounts) {
        small.push(t("accounts made at first sign-in").to_string());
    }
    out.push(Tile { page: "sign-in", caption: t("Sign-in"), big, small: small.join(" · "), dot: None });
    // Shared sections.
    let only = a.sections.iter().filter(|s| !s.everyone).count();
    let enc = a.sections.iter().filter(|s| s.encrypt).count();
    let mut small = Vec::new();
    if only > 0 {
        small.push(tf("{n} only for groups", &[("n", &only)]));
    }
    if enc > 0 {
        small.push(tf("{n} encrypted", &[("n", &enc)]));
    }
    out.push(Tile { page: "sections", caption: t("Shared sections"), big: tn(a.sections.len(), "1 section", "{n} sections"), small: small.join(" · "), dot: None });
    // External storage.
    let (small, dot) = match &f.encryption {
        Known::Got(e) => {
            let away = e.places.iter().filter(|p| p.away && p.kind != "Section").count();
            if away > 0 {
                (tf("{n} can't be reached", &[("n", &away)]), Some(true))
            } else {
                (t("All can be reached").to_string(), None)
            }
        }
        _ => (String::new(), None),
    };
    let small = if a.mounts.is_empty() { String::new() } else { small };
    out.push(Tile { page: "mounts", caption: t("External storage"), big: tn(a.mounts.len(), "1 connection", "{n} connections"), small, dot });
    // Sharing links.
    let (big, small) = match &f.links {
        Known::Got(l) => {
            let live = l.iter().filter(|l| !l.ended).count();
            let never = l.iter().filter(|l| !l.ended && l.ends.is_none()).count();
            let big = if f.sharing { tn(live, "On · 1 link", "On · {n} links") } else { t("Off").to_string() };
            (big, if never > 0 { tn(never, "1 never expires", "{n} never expire") } else { String::new() })
        }
        _ => (if f.sharing { t("On").to_string() } else { t("Off").to_string() }, String::new()),
    };
    out.push(Tile { page: "links", caption: t("Sharing links"), big, small, dot: None });
    // Encryption.
    let (big, small, dot) = match &f.encryption {
        Known::Got(e) => {
            let (big, dot) = match e.key {
                KeyState::Given => (t("Key given"), Some(false)),
                KeyState::None => (t("No key"), None),
                KeyState::Wrong => (t("Wrong key"), Some(true)),
            };
            let on = e.places.iter().filter(|p| p.encrypt).count();
            (big.to_string(), tnf(e.places.len(), "{on} of 1 place encrypted", "{on} of {n} places encrypted", &[("on", &on)]), dot)
        }
        Known::Failed => (not_known(), String::new(), None),
        Known::Waiting => ("…".to_string(), String::new(), None),
    };
    out.push(Tile { page: "encryption", caption: t("Encryption"), big, small, dot });
    // Search.
    let (big, small, dot) = match &f.search {
        Known::Got(s) => {
            let big = if !s.on { t("Full-text off") } else if s.ready { t("Full-text on") } else { t("Full-text on, indexing") };
            let trouble = s.meaning.on && !s.meaning.trouble.is_empty();
            let small = if trouble { t("By meaning failing") } else if s.meaning.on { t("By meaning on") } else { t("By meaning off") };
            (big.to_string(), small.to_string(), trouble.then_some(true))
        }
        Known::Failed => (not_known(), String::new(), None),
        Known::Waiting => ("…".to_string(), String::new(), None),
    };
    out.push(Tile { page: "search", caption: t("Search"), big, small, dot });
    // E-mail.
    let on = a.mail.settings.enabled;
    let failed = f.mail_log.got().is_some_and(|l| l.first().is_some_and(|e| !e.sent)) && on;
    let small = match &f.mail_log {
        Known::Got(l) => match l.first() {
            Some(e) if !e.sent => t("Last mail failed").to_string(),
            Some(_) => t("Last mail sent").to_string(),
            None => t("Nothing sent yet").to_string(),
        },
        _ => String::new(),
    };
    out.push(Tile { page: "mail", caption: t("E-mail"), big: if on { t("On").into() } else { t("Off").into() }, small: if on { small } else { String::new() }, dot: if failed { Some(true) } else { on.then_some(false) } });
    // Features.
    let n_on = f.features.iter().filter(|x| x.1).count();
    let offs: Vec<String> = f.features.iter().filter(|x| !x.1).map(|x| tf("{name} off", &[("name", &look(x.0))])).collect();
    let mut small = offs.join(" · ");
    if a.no_member_homes {
        small = if small.is_empty() { t("No own files for members").into() } else { tf("{list} · no own files for members", &[("list", &small)]) };
    }
    out.push(Tile { page: "features", caption: t("Features"), big: tf("{on} of {all} on", &[("on", &n_on), ("all", &f.features.len())]), small, dot: None });
    out
}

/// The line under the title: the version, the newest, and how many settings the environment gives.
pub fn head_line(f: &Facts) -> String {
    let newest = match f.newest {
        None => t("newest version not known").to_string(),
        Some(n) if n == f.version => tf("newest {version}", &[("version", &n)]),
        Some(n) => tf("{version} is out", &[("version", &n)]),
    };
    let mut s = tf("Fileflop {version} · {newest}", &[("version", &f.version), ("newest", &newest)]);
    let env = f.admin.env.set.len() + f.admin.env.places.len();
    if env > 0 {
        s.push_str(&format!(" · {}", tn(env, "1 setting comes from the environment", "{n} settings come from the environment")));
    }
    s
}

/// The start page's own state.
#[derive(Default)]
pub struct StartState {
    pub users: Option<Result<UsersView, String>>,
    pub users_at: Option<f64>,
}

/// Asked again after this long while the page is shown.
const AGAIN: f64 = 30.0;

impl FileflopApp {
    /// Gathers what the pages know and reads it; with `ask`, asks again what is due (only while the start
    /// page is shown: elsewhere the count in the list reads what was last heard).
    fn with_facts<R>(&mut self, ui: &Ui, ask: bool, read: impl FnOnce(&Facts) -> R) -> R {
        let now = ui.input(|i| i.time);
        let encryption = self.encryption_known(ui, ask);
        let search = self.search_known(ui, ask);
        let links = self.links_known(ui, ask);
        if ask {
            self.mail_log_due(now);
        }
        if ask && self.panel.start.users_at.map(|t| now - t > AGAIN).unwrap_or(true) {
            self.panel.start.users_at = Some(now);
            self.get("/api/users/view".into(), |app, r: Result<UsersView, String>| {
                if let Ok(v) = &r {
                    app.forms.people.users.view = Some(v.clone());
                }
                app.panel.start.users = Some(r);
            });
        }
        let users = match &self.panel.start.users {
            None => Known::Waiting,
            Some(Err(_)) => Known::Failed,
            Some(Ok(v)) => Known::Got(v),
        };
        let m = &self.forms.mail;
        let mail_log = if m.log_error.is_some() { Known::Failed } else if m.log_at.is_some() && m.log_seen { Known::Got(m.log.as_slice()) } else { Known::Waiting };
        let state = self.state.as_ref();
        let today = chrono::Local::now().date_naive();
        let s = state.map(|s| &s.server);
        let features = super::features::SWITCH_NAMES.iter().zip([s.is_some_and(|s| s.sharing), s.is_some_and(|s| s.pads), s.is_some_and(|s| s.comments), s.is_some_and(|s| s.folder_uploads), s.is_some_and(|s| s.editing), s.is_some_and(|s| s.updates)]).map(|(n, on)| (*n, on)).collect();
        let facts = Facts {
            version: state.map(|s| s.version.as_str()).unwrap_or(""),
            newest: state.and_then(|s| s.newest.as_deref()),
            admin: &self.admin,
            today: today.format("%Y-%m-%d").to_string(),
            week: (today + chrono::Days::new(7)).format("%Y-%m-%d").to_string(),
            encryption: encryption.as_ref(),
            users,
            mail_log,
            search: search.as_ref(),
            links: match &links {
                Known::Waiting => Known::Waiting,
                Known::Failed => Known::Failed,
                Known::Got(l) => Known::Got(l.as_slice()),
            },
            sharing: s.is_some_and(|s| s.sharing),
            features,
        };
        read(&facts)
    }

    /// The count at the start page's row in the list, and whether one of them is a problem.
    pub(super) fn start_count(&mut self, ui: &Ui) -> Option<(usize, bool)> {
        let ask = self.panel.page == PAGE.id;
        let lines = self.with_facts(ui, ask, needs);
        (!lines.is_empty()).then(|| (lines.len(), lines.iter().any(|l| l.problem)))
    }

    fn start_tag(&mut self, ui: &Ui) -> Option<(&'static str, Color32)> {
        let pal = self.pal;
        let lines = self.with_facts(ui, true, needs);
        let problems = lines.iter().filter(|l| l.problem).count();
        Some(match lines.len() {
            0 => (t("All well"), pal.good),
            1 => (t("1 needs you"), if problems > 0 { pal.danger } else { pal.subtle }),
            n => (if n == 2 { t("2 need you") } else if n == 3 { t("3 need you") } else { t("Several need you") }, if problems > 0 { pal.danger } else { pal.subtle }),
        })
    }

    fn start_page(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(AGAIN));
        let (line, lines, tiles) = self.with_facts(ui, true, |f| (head_line(f), needs(f), tiles(f)));
        ui.add(egui::Label::new(RichText::new(line).font(font(13.5)).color(pal.subtle)).wrap());
        ui.add_space(10.0);
        // The three things most often made.
        let mut go: Option<(&'static str, Option<&'static str>)> = None;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
            for (words, page, adding) in [(t("New user"), "people", "people"), (t("New shared section"), "sections", "sections"), (t("New external storage"), "mounts", "mounts")] {
                if soft_button(ui, words, Some(Icon::Plus), &pal, false).clicked() {
                    go = Some((page, Some(adding)));
                }
            }
        });
        ui.add_space(14.0);
        if !lines.is_empty() {
            card(ui, &pal, |ui| {
                ui.set_min_width(ui.available_width());
                caption(ui, t("Needs you"), &pal);
                ui.add_space(6.0);
                let narrow = ui.available_width() < 520.0;
                for (n, l) in lines.iter().enumerate() {
                    if n > 0 {
                        ui.add_space(6.0);
                    }
                    if let Some(page) = need_line(ui, l, narrow, &pal) {
                        go = Some((page, None));
                    }
                }
            });
            ui.add_space(14.0);
        }
        let room = ui.available_width();
        let cols = if room >= super::PANEL_TWO { 3 } else if room >= 640.0 { 2 } else { 1 };
        let gap = 14.0;
        let w = ((room - gap * (cols as f32 - 1.0)) / cols as f32).floor();
        for row in tiles.chunks(cols) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for t in row {
                    if status_tile(ui, w, t.caption, &t.big, &t.small, t.dot.map(|bad| if bad { pal.danger } else { pal.good }), &pal).clicked() {
                        go = Some((t.page, None));
                    }
                }
            });
            ui.add_space(gap);
        }
        if let Some(d) = self.admin.disk {
            disk_card(ui, d, &pal);
        }
        if let Some((page, adding)) = go {
            self.start_go(page, adding);
        }
    }

    /// Opens a page from the start page, with its "New …" form open when `adding` says so.
    fn start_go(&mut self, page: &'static str, adding: Option<&'static str>) {
        if page == "settings" {
            self.go(crate::app::Place::Settings);
            return;
        }
        if page == "start" {
            return;
        }
        self.forms.place_open = None;
        if let Some(a) = adding {
            self.forms.adding = Some(a);
            self.forms.people.leave();
            self.forms.groups.open = None;
        }
        self.panel_page(page, None);
    }
}

/// The room on the data folder's disk, across the whole width: in words, and as a bar of what is used.
fn disk_card(ui: &mut Ui, d: Disk, pal: &Pal) {
    card(ui, pal, |ui| {
        ui.set_min_width(ui.available_width());
        caption(ui, t("Disk of the data folder"), pal);
        ui.add_space(4.0);
        ui.label(RichText::new(tf("{free} free of {total}", &[("free", &human_size(d.free)), ("total", &human_size(d.total))])).font(font(15.5)).color(pal.text));
        ui.add_space(6.0);
        let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 6.0), egui::Sense::hover());
        let used = (1.0 - d.free as f32 / d.total.max(1) as f32).clamp(0.0, 1.0);
        ui.painter().rect_filled(r, egui::CornerRadius::same(3), pal.hover);
        let full = egui::Rect::from_min_size(r.min, egui::vec2((r.width() * used).max(6.0), r.height()));
        ui.painter().rect_filled(full, egui::CornerRadius::same(3), if d.almost_full() { pal.danger } else { pal.accent });
    });
}

/// A line of "Needs you": a dot, the sentence, and the button to its page at the right (under it when narrow).
/// The page when the button was pressed.
fn need_line(ui: &mut Ui, l: &Line, narrow: bool, pal: &Pal) -> Option<&'static str> {
    let mut go = None;
    let ink = if l.problem { pal.danger } else { pal.subtle };
    let button = |ui: &mut Ui, go: &mut Option<&'static str>| {
        if !l.open.is_empty() && soft_button(ui, l.open, None, pal, false).clicked() {
            *go = Some(l.page);
        }
    };
    if narrow {
        ui.horizontal_top(|ui| {
            dot(ui, ink);
            ui.add(egui::Label::new(RichText::new(&l.text).font(font(13.5)).color(pal.text)).wrap());
        });
        if !l.open.is_empty() {
            ui.horizontal(|ui| {
                ui.add_space(18.0);
                button(ui, &mut go);
            });
        }
        return go;
    }
    ui.horizontal(|ui| {
        ui.set_min_height(32.0);
        dot(ui, ink);
        let bw = if l.open.is_empty() { 0.0 } else { text_width(ui.painter(), l.open, font(13.5)) + 40.0 };
        ui.scope(|ui| {
            ui.set_max_width((ui.available_width() - bw).max(80.0));
            ui.add(egui::Label::new(RichText::new(&l.text).font(font(13.5)).color(pal.text)).wrap());
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| button(ui, &mut go));
    });
    go
}

/// A painted dot, 8 across, before a line.
fn dot(ui: &mut Ui, ink: Color32) {
    let (r, _) = ui.allocate_exact_size(egui::vec2(10.0, 19.0), egui::Sense::hover());
    ui.painter().circle_filled(r.center(), 4.0, ink);
}

#[cfg(test)]
mod tests {
    use super::*;
    use fileflop_shared::api::{MailKind, UserView};
    use fileflop_shared::encryption::{EncCounts, EncPlace};
    use fileflop_shared::search::MeaningInfo;
    use fileflop_shared::users::{HomeMount, SyncReport, UserHome};

    fn facts<'a>(admin: &'a AdminView) -> Facts<'a> {
        Facts {
            version: "0.3.1",
            newest: Some("0.3.1"),
            admin,
            today: "2026-12-15".into(),
            week: "2026-12-22".into(),
            encryption: Known::Waiting,
            users: Known::Waiting,
            mail_log: Known::Waiting,
            search: Known::Waiting,
            links: Known::Waiting,
            sharing: true,
            features: vec![("Sharing links", true), ("Scratchpad", true)],
        }
    }

    fn texts(lines: &[Line]) -> Vec<String> {
        lines.iter().map(|l| l.text.clone()).collect()
    }

    #[test]
    fn nothing_to_report() {
        let admin = AdminView::default();
        let enc = EncryptionInfo { key: KeyState::None, ..Default::default() };
        let users = UsersView::default();
        let search = SearchInfo { on: true, ready: true, ..Default::default() };
        let mut f = facts(&admin);
        f.encryption = Known::Got(&enc);
        f.users = Known::Got(&users);
        f.mail_log = Known::Got(&[]);
        f.search = Known::Got(&search);
        f.links = Known::Got(&[]);
        assert!(needs(&f).is_empty(), "{:?}", texts(&needs(&f)));
        // Nothing answered yet: nothing claimed either.
        assert!(needs(&facts(&admin)).is_empty());
        assert_eq!(tiles(&f).len(), 9);
        assert_eq!(head_line(&f), "Fileflop 0.3.1 · newest 0.3.1");
    }

    #[test]
    fn each_problem_is_said_in_red_and_first() {
        let mut admin = AdminView::default();
        admin.mail.settings.enabled = true;
        let place = |name: &str, kind: &str, away: bool, stuck: u64| EncPlace { name: name.into(), kind: kind.into(), away, counts: Some(EncCounts { stuck, ..Default::default() }), ..Default::default() };
        let enc = EncryptionInfo { key: KeyState::Wrong, earlier_missing: true, places: vec![place("Archive", "Storage", true, 0), place("Design", "Section", false, 2)], ..Default::default() };
        let users = UsersView {
            homes: vec![UserHome { away: "gone".into(), ..Default::default() }],
            sync_warning: "Sign-in through OIDC won't find the synced accounts.".into(),
            last_sync: Some(SyncReport { error: "The directory refused the bind.".into(), ..Default::default() }),
            mounts: vec![HomeMount { id: "m1".into(), name: "Homes".into(), members_see: true, ..Default::default() }],
            default_home: fileflop_shared::users::DefaultHome { mount: "m1".into(), ..Default::default() },
            ..Default::default()
        };
        let log = [MailLogEntry { at: 1, who: "alice".into(), kind: MailKind::Test, sent: false, why: "refused (code 550)".into() }];
        let search = SearchInfo { on: true, meaning: MeaningInfo { on: true, trouble: "The embedding server didn't answer.".into(), ..Default::default() }, ..Default::default() };
        let mut f = facts(&admin);
        f.newest = Some("0.3.2");
        f.encryption = Known::Got(&enc);
        f.users = Known::Got(&users);
        f.mail_log = Known::Got(&log);
        f.search = Known::Got(&search);
        let lines = needs(&f);
        let t = texts(&lines);
        for want in [
            "The encryption key given isn't the one files were encrypted with.",
            "Files of the earlier encryption key can't be opened: that key isn't given.",
            "2 files can't be opened.",
            "\"Archive\" can't be reached now.",
            "1 person's files can't be reached now.",
            "Sign-in through OIDC won't find the synced accounts.",
            "The last sync failed: The directory refused the bind.",
            "Members see the whole of \"Homes\", so everyone's folders in it.",
            "The last mail failed: refused (code 550).",
            "Search by meaning: The embedding server didn't answer.",
        ] {
            let l = lines.iter().find(|l| l.text == want).unwrap_or_else(|| panic!("{want:?} not in {t:?}"));
            assert!(l.problem, "{want}");
        }
        let first_notice = lines.iter().position(|l| !l.problem).unwrap();
        assert!(lines[first_notice..].iter().all(|l| !l.problem), "problems come first");
        assert_eq!(lines[first_notice].text, "Version 0.3.2 is out.");
        // Each one opens the page that deals with it.
        assert_eq!(lines.iter().find(|l| l.text.contains("Archive")).unwrap().page, "mounts");
        assert_eq!(lines.iter().find(|l| l.text.contains("mail")).unwrap().page, "mail");
    }

    #[test]
    fn a_full_disk_is_a_problem_before_it_is_full() {
        let mut admin = AdminView { disk: Some(Disk { free: 60_000_000_000, total: 1_000_000_000_000 }), ..Default::default() };
        assert!(needs(&facts(&admin)).is_empty());
        admin.disk = Some(Disk { free: 40_000_000_000, total: 1_000_000_000_000 });
        let lines = needs(&facts(&admin));
        assert_eq!(texts(&lines), vec!["The disk of the data folder is almost full: 40.0 GB free of 1.0 TB."]);
        assert!(lines[0].problem && lines[0].open.is_empty());
        // Not told by the storage: nothing is said.
        admin.disk = None;
        assert!(needs(&facts(&admin)).is_empty());
    }

    #[test]
    fn notices_are_quiet() {
        let mut admin = AdminView::default();
        let user = |id: &str, ends: &str, ended: bool| -> UserView {
            serde_json::from_value(serde_json::json!({"id": id, "name": id, "display": "", "admin": false, "has_password": true, "linked": false, "disabled": false, "home": "", "ends_on": ends, "ended": ended})).unwrap()
        };
        admin.users = vec![user("a", "2026-12-18", false), user("b", "2026-12-22", false), user("c", "2027-02-01", false), user("d", "2026-12-16", true)];
        let enc = EncryptionInfo { key: KeyState::Given, earlier_needed: true, ..Default::default() };
        let users = UsersView { to_apply: vec![Default::default()], ..Default::default() };
        let mut f = facts(&admin);
        f.encryption = Known::Got(&enc);
        f.users = Known::Got(&users);
        let lines = needs(&f);
        assert!(lines.iter().all(|l| !l.problem));
        assert_eq!(texts(&lines), vec!["2 accounts end within a week.", "Some files still use the earlier key.", "1 person has files the default place for new users would now put elsewhere."]);
    }

    #[test]
    fn what_didnt_answer_is_said_once_and_not_claimed() {
        let mut admin = AdminView::default();
        admin.mail.settings.enabled = true;
        let mut f = facts(&admin);
        f.encryption = Known::Failed;
        f.mail_log = Known::Failed;
        let lines = needs(&f);
        assert_eq!(texts(&lines), vec!["Some states are not known: Encryption, E-mail didn't answer."]);
        let t = tiles(&f);
        let enc = t.iter().find(|t| t.page == "encryption").unwrap();
        assert_eq!(enc.big, "not known");
        assert_eq!(t.iter().find(|t| t.page == "mounts").unwrap().dot, None, "no dot without an answer");
        let mut f = facts(&admin);
        f.newest = None;
        assert_eq!(head_line(&f), "Fileflop 0.3.1 · newest version not known");
    }

    #[test]
    fn a_mail_failure_while_mail_is_off_isnt_a_problem() {
        let admin = AdminView::default();
        let log = [MailLogEntry { at: 1, who: String::new(), kind: MailKind::Test, sent: false, why: "no connection".into() }];
        let mut f = facts(&admin);
        f.mail_log = Known::Got(&log);
        assert!(needs(&f).is_empty());
    }

    #[test]
    fn the_environment_is_counted_in_the_head_line() {
        let mut admin = AdminView::default();
        admin.env.set = vec!["FILEFLOP_MAIL_HOST".into(), "FILEFLOP_MAIL_PORT".into()];
        admin.env.places = vec!["s1".into()];
        assert_eq!(head_line(&facts(&admin)), "Fileflop 0.3.1 · newest 0.3.1 · 3 settings come from the environment");
    }
}
