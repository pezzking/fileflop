//! The control panel's start page: does anything need the admin, how each area stands in a line, and the
//! three things most often made. It holds no settings; each line comes from what the pages ask the server anyway.

use crate::lang::{look, t, tf, tl, tn, tnf};
use crate::app::FileflopApp;
use crate::icons::Icon;
use crate::theme::{font, Pal};
use crate::widgets::*;
use eframe::egui::{self, Color32, RichText, Ui};
use crate::charts::{self, Slice};
use fileflop_shared::api::{AdminView, Disk, LinkInfo, MailLogEntry, Usage, UsageKind};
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
    let asking = f.admin.users.iter().filter(|u| u.waiting).count();
    if asking > 0 {
        out.push(notice(tn(asking, "1 person waits for approval.", "{n} people wait for approval."), "people", t("Open users")));
    }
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
    // (Someone waiting for approval isn't a user yet.)
    let users: Vec<&fileflop_shared::api::UserView> = a.users.iter().filter(|u| !u.waiting).collect();
    let admins = users.iter().filter(|u| u.admin && !u.maintainer).count();
    let off = users.iter().filter(|u| u.disabled).count();
    let ended = users.iter().filter(|u| u.ended).count();
    let asking = a.users.len() - users.len();
    let mut small = vec![tn(admins, "1 admin", "{n} admins")];
    if asking > 0 {
        small.push(tf("{n} waiting", &[("n", &asking)]));
    }
    if off > 0 {
        small.push(tf("{n} disabled", &[("n", &off)]));
    }
    if ended > 0 {
        small.push(tf("{n} expired", &[("n", &ended)]));
    }
    out.push(Tile { page: "people", caption: t("Users"), big: tn(users.len(), "1 user", "{n} users"), small: small.join(" · "), dot: None });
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

#[derive(serde::Deserialize)]
struct Timing {
    count: u64,
    total_us: u64,
}

impl Timing {
    fn mean_ms(&self) -> f64 {
        self.total_us as f64 / self.count.max(1) as f64 / 1000.0
    }
}

#[derive(serde::Deserialize)]
struct Performance {
    workers: u64,
    active: u64,
    queued: u64,
    queue_capacity: u64,
    queue_wait: Timing,
    listing: Timing,
    index_scan: Timing,
}

/// The start page's own state.
#[derive(Default)]
pub struct StartState {
    pub users: Option<Result<UsersView, String>>,
    pub users_at: Option<f64>,
    /// What takes the room (`GET /api/admin/usage`), and when it was last asked.
    pub usage: Option<Result<Usage, String>>,
    pub usage_at: Option<f64>,
    performance: Option<Result<Performance, String>>,
    performance_at: Option<f64>,
    pending: bool,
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
        let features = super::features::SWITCH_NAMES.iter().zip([s.is_some_and(|s| s.sharing), s.is_some_and(|s| s.pads), s.is_some_and(|s| s.comments), s.is_some_and(|s| s.folder_uploads), s.is_some_and(|s| s.editing), s.is_some_and(|s| s.updates), s.is_some_and(|s| s.addresses), s.is_some_and(|s| s.agent_documents)]).map(|(n, on)| (*n, on)).collect();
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
        self.performance_card(ui);
        ui.add_space(gap);
        self.usage_card(ui);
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

impl FileflopApp {
    fn performance_card(&mut self, ui: &mut Ui) {
        let now = ui.input(|i| i.time);
        let state = &mut self.panel.start;
        ui.ctx().request_repaint_after(std::time::Duration::from_secs(5));
        if !state.pending && state.performance_at.is_none_or(|at| now - at >= 5.0) {
            state.pending = true;
            state.performance_at = Some(now);
            self.get("/api/performance".into(), |app, result| {
                app.panel.start.pending = false;
                app.panel.start.performance = Some(result);
            });
        }
        let pal = self.pal;
        card(ui, &pal, |ui| {
            ui.set_min_width(ui.available_width());
            caption(ui, t("Server performance"), &pal);
            let stats = match &self.panel.start.performance {
                Some(Ok(stats)) => stats,
                Some(Err(_)) => return small(ui, t("Not known: the server didn't answer."), &pal),
                None => return small(ui, t("Working…"), &pal),
            };
            let bar = |ui: &mut Ui, label: &str, value: &str, fraction: f64, color| {
                ui.add_space(5.0);
                small(ui, &format!("{label}  ·  {value}"), &pal);
                ui.add(egui::ProgressBar::new(fraction as f32).desired_height(6.0).fill(color));
            };
            for (label, used, capacity) in [(t("Active workers"), stats.active, stats.workers), (t("Queued requests"), stats.queued, stats.queue_capacity)] {
                bar(ui, label, &format!("{used} / {capacity}"), used as f64 / capacity.max(1) as f64, pal.accent);
            }
            ui.add_space(12.0);
            small(ui, t("Average time since startup"), &pal);
            let times = [(t("Queue wait"), &stats.queue_wait), (t("Folder listings"), &stats.listing), (t("Index scans"), &stats.index_scan)];
            let longest = times.iter().map(|(_, time)| time.mean_ms()).fold(f64::EPSILON, f64::max);
            for (label, time) in times {
                let value = if time.count == 0 { "—".into() } else { format!("{:.2} ms", time.mean_ms()) };
                bar(ui, label, &value, time.mean_ms() / longest, pal.good);
            }
        });
    }

    /// Asks what takes the room when it is due: every `AGAIN`, and every few seconds while it is being counted.
    fn usage_due(&mut self, ui: &Ui) {
        let now = ui.input(|i| i.time);
        let counting = matches!(&self.panel.start.usage, Some(Ok(u)) if u.counting || u.ago.is_none());
        let every = if counting { 3.0 } else { AGAIN };
        if counting {
            ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(every));
        }
        if self.panel.start.usage_at.map(|t| now - t > every).unwrap_or(true) {
            self.panel.start.usage_at = Some(now);
            self.get("/api/admin/usage".into(), |app, r: Result<Usage, String>| app.panel.start.usage = Some(made_up_or(r)));
        }
    }

    /// "What takes the room": three donuts (by kind of file, by person, by place), when they were counted, "Count
    /// again", and the room on the data folder's disk in words.
    fn usage_card(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        self.usage_due(ui);
        let usage = self.panel.start.usage.clone();
        let mut again = false;
        card(ui, &pal, |ui| {
            ui.set_min_width(ui.available_width());
            let counting = matches!(&usage, Some(Ok(u)) if u.counting || u.ago.is_none());
            ui.horizontal(|ui| {
                caption(ui, t("What takes the room"), &pal);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if matches!(&usage, Some(Ok(_))) && !counting && soft_button(ui, t("Count again"), None, &pal, false).clicked() {
                        again = true;
                    }
                });
            });
            let line = match &usage {
                None => String::new(),
                Some(Err(_)) => t("Not known: the server didn't answer.").to_string(),
                Some(Ok(u)) if u.counting && u.ago.is_some() => t("Counting again…").to_string(),
                Some(Ok(u)) => u.ago.map(counted_words).unwrap_or_else(|| t("Counting…").to_string()),
            };
            if !line.is_empty() {
                small(ui, &line, &pal);
            }
            ui.add_space(12.0);
            if let Some(Ok(u)) = usage.as_ref().filter(|r| matches!(r, Ok(u) if u.ago.is_some())) {
                let disk = shown_disk(self.admin.disk, Some(u));
                let [kinds, people, places] = usage_slices(u, disk);
                let more = u.cut.then(|| t("more than"));
                let room = ui.available_width();
                let gap = 28.0;
                let three = room >= 3.0 * 300.0 + 2.0 * gap;
                let w = if three { ((room - 2.0 * gap) / 3.0).floor() } else { room };
                let charts = [(t("By kind of file"), kinds, "kinds"), (t("By person"), people, "people"), (t("By place"), places, "places")];
                let draw = |ui: &mut Ui, (title, slices, id): &(&str, Vec<Slice>, &str)| {
                    // (By place, the ring is the whole disk, whose size is known.)
                    let more = if *id == "places" && disk.is_some() { None } else { more };
                    charts::donut(ui, egui::Id::unique(("usage-chart", *id)), w, title, slices, more, t("Nothing here yet"), &pal);
                };
                if three {
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = gap;
                        for c in &charts {
                            draw(ui, c);
                        }
                    });
                } else {
                    for (n, c) in charts.iter().enumerate() {
                        if n > 0 {
                            ui.add_space(18.0);
                        }
                        draw(ui, c);
                    }
                }
                if u.cut {
                    ui.add_space(10.0);
                    small(ui, t("A place held more than one count looks at, so the sizes are at least these."), &pal);
                }
                ui.add_space(14.0);
            }
            if let Some(d) = shown_disk(self.admin.disk, usage.as_ref().and_then(|u| u.as_ref().ok())) {
                ui.label(RichText::new(tf("{free} free of {total}", &[("free", &human_size(d.free)), ("total", &human_size(d.total))])).font(font(15.5)).color(if d.almost_full() { pal.danger } else { pal.text }));
            }
        });
        if again {
            if let Some(Ok(u)) = &mut self.panel.start.usage {
                u.counting = true;
            }
            self.post("/api/admin/usage/count", &(), |app, r: Result<Usage, String>| {
                if let Ok(u) = r {
                    app.panel.start.usage = Some(Ok(u));
                }
                app.panel.start.usage_at = None;
            });
        }
    }
}

/// When it was counted, in words.
pub fn counted_words(ago: u64) -> String {
    match ago {
        0..=59 => t("Counted just now").to_string(),
        60..=3599 => tn(ago / 60, "Counted 1 minute ago", "Counted {n} minutes ago"),
        3600..=86_399 => tn(ago / 3600, "Counted 1 hour ago", "Counted {n} hours ago"),
        _ => tn(ago / 86_400, "Counted 1 day ago", "Counted {n} days ago"),
    }
}

/// A kind of file as the chart names it.
pub fn kind_words(k: UsageKind) -> &'static str {
    match k {
        UsageKind::Documents => t("Documents"),
        UsageKind::Spreadsheets => t("Spreadsheets"),
        UsageKind::Slides => t("Slides"),
        UsageKind::Pdfs => t("PDFs"),
        UsageKind::Pictures => t("Pictures"),
        UsageKind::Video => t("Video"),
        UsageKind::Audio => t("Audio"),
        UsageKind::Archives => t("Archives"),
        UsageKind::Text => t("Code and text"),
        UsageKind::Other => t("Other"),
    }
}

/// The three charts' slices: by kind (at most eight), by person (the six biggest and the others), by place
/// (everyone's own files, the sections, the trash, and with the disk known: everything else on it and what is free,
/// so that ring is the whole disk).
pub fn usage_slices(u: &Usage, disk: Option<Disk>) -> [Vec<Slice>; 3] {
    let other = t("Other");
    let kinds = u.kinds.iter().map(|k| if k.kind == UsageKind::Other { Slice::quiet(other, k.bytes) } else { Slice::new(kind_words(k.kind), k.bytes) }).collect();
    let kinds = charts::fold(kinds, 8, other);
    let people = charts::fold(u.people.iter().map(|p| Slice::new(p.name.clone(), p.bytes)).collect(), 7, t("Others"));
    let mut places = vec![Slice::new(t("Everyone's own files"), u.homes)];
    let mut sections = charts::fold(u.sections.iter().map(|s| Slice::new(s.name.clone(), s.bytes)).collect(), 4, t("Other sections"));
    for s in &mut sections {
        s.quiet = false;
    }
    places.extend(sections);
    places.push(Slice::new(t("Trash"), u.trash));
    if let Some(d) = disk {
        let counted: u64 = places.iter().map(|s| s.bytes).sum();
        places.push(Slice::quiet(t("Everything else"), d.total.saturating_sub(d.free).saturating_sub(counted)));
        places.push(Slice::quiet(t("Free"), d.free));
    }
    places.retain(|s| s.bytes > 0);
    [kinds, people, places]
}

/// The disk said under the charts: the one the server tells now, else the one of the count (made-up pictures:
/// the made-up one).
fn shown_disk(now: Option<Disk>, u: Option<&Usage>) -> Option<Disk> {
    if made_up() {
        return u.and_then(|u| u.disk);
    }
    now.or(u.and_then(|u| u.disk))
}

#[cfg(not(target_arch = "wasm32"))]
fn made_up() -> bool {
    std::env::var("FILEFLOP_SHOT_USAGE").is_ok()
}

#[cfg(target_arch = "wasm32")]
fn made_up() -> bool {
    false
}

/// For the picture program: made-up figures instead of the server's (`FILEFLOP_SHOT_USAGE`): `full`, `counting`
/// (none yet), `again` (counting again), `empty`, `cut` (a place too big to count whole), `few` (one person).
#[cfg(not(target_arch = "wasm32"))]
fn made_up_or(r: Result<Usage, String>) -> Result<Usage, String> {
    use fileflop_shared::api::{UsageKindPart, UsagePart};
    let Ok(how) = std::env::var("FILEFLOP_SHOT_USAGE") else { return r };
    let gb = 1_000_000_000u64;
    let mb = 1_000_000u64;
    let part = |name: &str, bytes: u64| UsagePart { name: name.into(), bytes, files: bytes / (4 * mb) + 1 };
    let kind = |kind: UsageKind, bytes: u64| UsageKindPart { kind, bytes, files: bytes / (4 * mb) + 1 };
    let full = Usage {
        ago: Some(2 * 3600 + 300),
        counting: false,
        cut: false,
        kinds: vec![kind(UsageKind::Video, 182 * gb), kind(UsageKind::Pictures, 121 * gb), kind(UsageKind::Archives, 64 * gb), kind(UsageKind::Documents, 38 * gb), kind(UsageKind::Pdfs, 21 * gb), kind(UsageKind::Audio, 14 * gb), kind(UsageKind::Spreadsheets, 6 * gb), kind(UsageKind::Slides, 4 * gb), kind(UsageKind::Text, 900 * mb), kind(UsageKind::Other, 4_400 * mb)],
        people: vec![part("Alice Example", 141 * gb), part("bob", 98 * gb), part("Carol Example", 61 * gb), part("dave", 44 * gb), part("erin", 20 * gb), part("frank", 8 * gb), part("grace", 4 * gb), part("heidi", 2_180 * mb), part("ivan", 120 * mb)],
        homes: 372 * gb,
        sections: vec![part("Team", 54 * gb), part("Design", 21 * gb), part("Finance", 2 * gb)],
        trash: 6 * gb + 300 * mb,
        disk: Some(Disk { free: 52_500 * mb, total: 634 * gb }),
    };
    Ok(match how.as_str() {
        "counting" => Usage { counting: true, ..Default::default() },
        "again" => Usage { counting: true, ..full },
        "empty" => Usage { ago: Some(40), kinds: vec![], people: vec![], homes: 0, sections: vec![], trash: 0, ..full },
        "cut" => Usage { cut: true, ago: Some(26 * 3600), ..full },
        "few" => Usage { people: vec![part("alice", 12 * gb)], kinds: vec![kind(UsageKind::Pictures, 9 * gb), kind(UsageKind::Documents, 3 * gb - 2 * mb), kind(UsageKind::Text, 2 * mb)], homes: 12 * gb, sections: vec![], trash: 0, ..full },
        _ => full,
    })
}

#[cfg(target_arch = "wasm32")]
fn made_up_or(r: Result<Usage, String>) -> Result<Usage, String> {
    r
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
    fn what_takes_the_room_is_made_into_three_charts() {
        use fileflop_shared::api::{UsageKindPart, UsagePart};
        let part = |name: &str, bytes: u64| UsagePart { name: name.into(), bytes, files: 1 };
        let kinds = UsageKind::ALL.iter().enumerate().map(|(i, &kind)| UsageKindPart { kind, bytes: 1000 - i as u64 * 50, files: 1 }).collect();
        let people = (1..=9).map(|i| part(&format!("p{i}"), 100 * i)).collect();
        let sections = (1..=6).map(|i| part(&format!("s{i}"), 10 * i)).collect();
        let u = Usage { kinds, people, homes: 4500, sections, trash: 7, disk: Some(Disk { free: 900, total: 10_000 }), ..Default::default() };
        let [k, p, pl] = usage_slices(&u, u.disk);
        assert_eq!(k.len(), 8, "at most eight kinds");
        assert_eq!((k[0].name.as_str(), k[7].name.as_str(), k[7].quiet), ("Documents", "Other", true));
        assert_eq!(k.iter().map(|s| s.bytes).sum::<u64>(), u.kinds.iter().map(|k| k.bytes).sum::<u64>());
        assert_eq!(p.len(), 7, "six people and the others");
        assert_eq!((p[0].name.as_str(), p[6].name.as_str(), p[6].bytes), ("p9", "Others", 100 + 200 + 300));
        let names: Vec<&str> = pl.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["Everyone's own files", "s6", "s5", "s4", "Other sections", "Trash", "Everything else", "Free"]);
        assert!(pl[4].bytes == 10 + 20 + 30 && !pl[4].quiet && pl[6].quiet && pl[7].quiet);
        assert_eq!(pl.iter().map(|s| s.bytes).sum::<u64>(), 10_000, "the ring is the whole disk");
        // Nothing counted: no slices.
        let none = usage_slices(&Usage::default(), None);
        assert!(none.iter().all(|c| c.is_empty()));
        assert_eq!((counted_words(5), counted_words(150), counted_words(7300), counted_words(90_000)), ("Counted just now".to_string(), "Counted 2 minutes ago".to_string(), "Counted 2 hours ago".to_string(), "Counted 1 day ago".to_string()));
    }

    #[test]
    fn the_environment_is_counted_in_the_head_line() {
        let mut admin = AdminView::default();
        admin.env.set = vec!["FILEFLOP_MAIL_HOST".into(), "FILEFLOP_MAIL_PORT".into()];
        admin.env.places = vec!["s1".into()];
        assert_eq!(head_line(&facts(&admin)), "Fileflop 0.3.1 · newest 0.3.1 · 3 settings come from the environment");
    }
}
