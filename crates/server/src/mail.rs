//! E-mail from Fileflop: the mail server's settings, a queue with one sending thread, the mails
//! themselves (a folder was shared with you, a comment on your files, your account ends soon), the
//! "Send a test mail" button, and the mail log.
//!
//! A request never waits on the mail server: it decides who gets a mail, puts the mails in the queue and
//! goes on. One thread sends them, tries again a few times after a wait, and writes "sent" or "failed"
//! in the mail log (`<data>/log/mail.jsonl`: the person's id, when, which kind, and why it failed; never
//! the address or the text). The mail server's password is kept with the accounts, like the directory's,
//! never sent to the page and never written anywhere else. Errors are plain sentences made here, never
//! the library's text.
//!
//! Links in mails lead to the place in Fileflop (`<address>/#open=<place>&path=<folder>`); there is never
//! a secret or a token in them.

use crate::accounts::User;
use crate::http::App;
use fileflop_shared::api::{MailInfo, MailKind, MailLogEntry, MailSecurity, MailSettings, MailView};
use lettre::message::{header::ContentType, Mailbox};
use lettre::transport::smtp::authentication::Credentials;
use lettre::transport::smtp::client::{Tls, TlsParameters};
use lettre::transport::smtp::extension::ClientId;
use lettre::{Address, Message, SmtpTransport, Transport};
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::PathBuf;
use std::sync::mpsc::{sync_channel, Receiver, SyncSender, TrySendError};
use std::sync::Mutex;
use std::time::Duration;

/// The time limit of one try: connecting, TLS, signing in and sending, all together.
pub const TIMEOUT: Duration = Duration::from_secs(60);
/// How long one answer of the mail server may take. Some wait a good ten seconds before their first word
/// (they look the caller up first), so this is generous.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(30);
/// Waits before the second, third and fourth try.
const WAITS: [Duration; 3] = [Duration::from_secs(30), Duration::from_secs(120), Duration::from_secs(600)];
/// Mails waiting at most; more are written as failed.
const QUEUE: usize = 500;
/// Lines of the mail log shown to admins.
pub const SHOWN: usize = fileflop_shared::api::MAIL_LOG_SHOWN;
/// When the mail log is bigger than this, it is cut to its last `KEPT` lines.
const MOST_LOG_BYTES: u64 = 256 * 1024;
const KEPT: usize = 1000;
/// Days before the last day of an account when its person is mailed.
pub const ENDING_DAYS: i64 = 7;

/// What an admin sets. Kept with the accounts (that file is readable by Fileflop only).
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub enabled: bool,
    pub host: String,
    /// 0: the usual one for `security`.
    pub port: u16,
    pub security: MailSecurity,
    pub user: String,
    pub password: String,
    pub from_address: String,
    pub from_name: String,
    /// What links start with; empty: FILEFLOP_PUBLIC_URL.
    pub public_url: String,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            enabled: false,
            host: String::new(),
            port: 0,
            security: MailSecurity::Tls,
            user: String::new(),
            password: String::new(),
            from_address: String::new(),
            from_name: "Fileflop".into(),
            public_url: String::new(),
        }
    }
}

/// Without the password.
impl std::fmt::Debug for Settings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Settings")
            .field("enabled", &self.enabled)
            .field("host", &self.host)
            .field("port", &self.port)
            .field("security", &self.security)
            .field("user", &self.user)
            .field("password", &if self.password.is_empty() { "not set" } else { "set" })
            .finish_non_exhaustive()
    }
}

/// The port used: the one set, or the usual one for the security chosen.
pub fn port_of(s: &Settings) -> u16 {
    if s.port != 0 {
        return s.port;
    }
    match s.security {
        MailSecurity::Tls => 465,
        MailSecurity::StartTls => 587,
        MailSecurity::None => 25,
    }
}

fn is_this_computer(host: &str) -> bool {
    matches!(host.trim().trim_start_matches('[').trim_end_matches(']').to_lowercase().as_str(), "localhost" | "127.0.0.1" | "::1")
}

fn host_ok(host: &str) -> bool {
    let h = host.trim();
    !h.is_empty() && h.len() <= 253 && h.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':' | '[' | ']'))
}

/// Whether the settings can be used; a plain sentence when not.
pub fn check(s: &Settings) -> Result<(), String> {
    if !host_ok(&s.host) {
        return Err("Write the mail server's name without anything in front or a port, like mail.example.com.".into());
    }
    if s.security == MailSecurity::None && !is_this_computer(&s.host) {
        return Err("Without TLS, the password and the mails would cross the network readable. No TLS is only allowed to a mail server on this computer (127.0.0.1 or localhost).".into());
    }
    if s.from_address.trim().parse::<Address>().is_err() {
        return Err("Write the address mails come from, like fileflop@example.com.".into());
    }
    if !s.user.trim().is_empty() && s.password.is_empty() {
        return Err("The name at the mail server needs its password.".into());
    }
    let u = s.public_url.trim();
    if !u.is_empty() && (!(u.starts_with("https://") || u.starts_with("http://")) || u.chars().any(|c| c.is_whitespace() || c.is_control() || matches!(c, '?' | '#' | '"' | '<' | '>'))) {
        return Err("The address for links starts with https:// (or http://), like https://files.example.com.".into());
    }
    Ok(())
}

/// The settings for the page: never the password, only whether there is one.
pub fn view(s: &Settings, default_url: &str) -> MailView {
    MailView {
        settings: MailSettings {
            enabled: s.enabled,
            host: s.host.clone(),
            port: s.port,
            security: s.security,
            user: s.user.clone(),
            password: None,
            from_address: s.from_address.clone(),
            from_name: s.from_name.clone(),
            public_url: s.public_url.clone(),
        },
        has_password: !s.password.is_empty(),
        default_url: default_url.to_string(),
    }
}

/// The settings from the page over the ones there are. An empty password keeps the old one, but only
/// for the same name at the same server and port: the kept password never goes to another server.
pub fn merged(old: &Settings, n: MailSettings) -> Settings {
    let host = n.host.trim().to_lowercase();
    let user = n.user.trim().to_string();
    let password = match n.password {
        Some(p) if !p.is_empty() => p,
        _ if user == old.user && host == old.host && n.port == old.port => old.password.clone(),
        _ => String::new(),
    };
    let from_name = clean_line(&n.from_name, 80);
    Settings {
        enabled: n.enabled,
        host,
        port: n.port,
        security: n.security,
        user,
        password,
        from_address: n.from_address.trim().to_string(),
        from_name: if from_name.is_empty() { "Fileflop".into() } else { from_name },
        public_url: n.public_url.trim().trim_end_matches('/').to_string(),
    }
}

/// What a signed-in person is told: whether mail is on, and whether they have an address.
pub fn info(app: &App, user: &User) -> MailInfo {
    let a = app.accounts.lock().unwrap();
    let has_address = a.user(&user.id).map(|u| !u.email.trim().is_empty()).unwrap_or(false);
    MailInfo { on: a.mail.enabled, has_address }
}

// ───────────────────────── sending one mail ─────────────────────────

/// Why a mail didn't go.
#[derive(Clone, Debug, PartialEq)]
pub enum Failure {
    /// Nothing answers at that address and port.
    Refused,
    WrongPassword,
    TimedOut,
    /// A secure connection couldn't be made.
    Tls,
    /// The mail server answered with this code.
    Rejected(u16),
    /// An address that can't be mailed to.
    BadAddress,
    /// The settings or the mail server's answers are wrong; a plain sentence.
    Broken(String),
}

impl Failure {
    /// What the admin is told ("Send a test mail").
    pub fn text(&self) -> String {
        match self {
            Failure::Refused => "Nothing answers at that address and port: the connection was refused, or the name isn't known.".into(),
            Failure::WrongPassword => "The mail server refused the name or the password.".into(),
            Failure::TimedOut => format!("The mail server didn't answer in time (an answer may take {} seconds, the whole mail {}).", ANSWER_TIMEOUT.as_secs(), TIMEOUT.as_secs()),
            Failure::Tls => "A secure connection couldn't be made (TLS). Check the security choice and the port, and that the server's certificate is for that name.".into(),
            Failure::Rejected(code) if (400..500).contains(code) => format!("The mail server can't take the mail now (code {code}). Try again later."),
            Failure::Rejected(code) => format!("The mail server refused the mail (code {code})."),
            Failure::BadAddress => "That address can't be used for mail.".into(),
            Failure::Broken(s) => s.clone(),
        }
    }

    /// A few words for the mail log.
    pub fn short(&self) -> String {
        match self {
            Failure::Refused => "no connection".into(),
            Failure::WrongPassword => "wrong name or password".into(),
            Failure::TimedOut => "no answer in time".into(),
            Failure::Tls => "TLS failed".into(),
            Failure::Rejected(code) => format!("refused (code {code})"),
            Failure::BadAddress => "address can't be used".into(),
            Failure::Broken(_) => "settings not usable".into(),
        }
    }

    /// Whether trying again later may help.
    fn passing(&self) -> bool {
        match self {
            Failure::Refused | Failure::TimedOut => true,
            Failure::Rejected(code) => (400..500).contains(code),
            _ => false,
        }
    }
}

/// What went wrong, from lettre's error (never its text).
fn failure_of(e: &lettre::transport::smtp::Error) -> Failure {
    if let Some(code) = e.status() {
        let n: u16 = code.into();
        return if matches!(n, 535 | 534) { Failure::WrongPassword } else { Failure::Rejected(n) };
    }
    if e.is_timeout() {
        return Failure::TimedOut;
    }
    if e.is_tls() {
        return Failure::Tls;
    }
    let mut source = std::error::Error::source(e);
    while let Some(err) = source {
        if let Some(io) = err.downcast_ref::<std::io::Error>() {
            return match io.kind() {
                std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock => Failure::TimedOut,
                _ if io.get_ref().map(|i| i.is::<rustls::Error>()).unwrap_or(false) => Failure::Tls,
                _ => Failure::Refused,
            };
        }
        if err.is::<rustls::Error>() {
            return Failure::Tls;
        }
        source = err.source();
    }
    if e.is_client() {
        return Failure::Broken("The mail server didn't offer what Fileflop needs (a way to sign in that it knows, or STARTTLS).".into());
    }
    Failure::Broken("The mail server's answer wasn't what Fileflop expected.".into())
}

/// One mail: to whom (an address), what it is about, the text.
#[derive(Clone)]
pub struct Letter {
    pub to: String,
    pub subject: String,
    pub body: String,
}

/// A name or a line put into a mail: no control characters, no line breaks, not too long.
pub fn clean_line(text: &str, most: usize) -> String {
    text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ").chars().take(most).collect()
}

fn message(s: &Settings, l: &Letter) -> Result<Message, Failure> {
    let from: Address = s.from_address.trim().parse().map_err(|_| Failure::Broken("The address mails come from can't be used.".into()))?;
    let to: Address = l.to.trim().parse().map_err(|_| Failure::BadAddress)?;
    let name = clean_line(&s.from_name, 80);
    let id = format!("<{}@{}>", crate::accounts::new_id("m"), from.domain());
    Message::builder()
        .message_id(Some(id))
        .from(Mailbox::new(if name.is_empty() { None } else { Some(name) }, from))
        .to(Mailbox::new(None, to))
        .subject(clean_line(&l.subject, 200))
        .header(ContentType::TEXT_PLAIN)
        .body(l.body.clone())
        .map_err(|_| Failure::Broken("The mail couldn't be put together.".into()))
}

/// The name Fileflop gives itself when it greets the mail server: the host of its public address.
fn hello_name(public_url: &str) -> ClientId {
    let host = public_url.split("://").nth(1).unwrap_or("").split(['/', ':']).next().unwrap_or("");
    if !host.is_empty() && host.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-')) && host.contains(char::is_alphabetic) {
        ClientId::Domain(host.to_string())
    } else {
        ClientId::default()
    }
}

/// Sends one mail now, on this thread (each step with the time limit).
fn send_once(s: &Settings, l: &Letter) -> Result<(), Failure> {
    check(s).map_err(Failure::Broken)?;
    let host = s.host.trim().trim_start_matches('[').trim_end_matches(']').to_string();
    let tls = match s.security {
        MailSecurity::None => {
            // Checked again here: never a password or a mail in the open over the network.
            if !is_this_computer(&host) {
                return Err(Failure::Broken("No TLS is only allowed to a mail server on this computer.".into()));
            }
            Tls::None
        }
        MailSecurity::Tls => Tls::Wrapper(TlsParameters::new(host.clone()).map_err(|_| Failure::Tls)?),
        MailSecurity::StartTls => Tls::Required(TlsParameters::new(host.clone()).map_err(|_| Failure::Tls)?),
    };
    let msg = message(s, l)?;
    let mut b = SmtpTransport::builder_dangerous(host.as_str()).port(port_of(s)).tls(tls).timeout(Some(ANSWER_TIMEOUT)).hello_name(hello_name(&s.public_url));
    if !s.user.trim().is_empty() {
        b = b.credentials(Credentials::new(s.user.trim().to_string(), s.password.clone()));
    }
    b.build().send(&msg).map(|_| ()).map_err(|e| failure_of(&e))
}

/// Sends one mail now, and gives up when it takes longer than the time limit altogether (looking up the
/// name too, which lettre's own time limit doesn't cover). The try left behind ends by its own limits.
pub fn send_now(s: &Settings, l: &Letter) -> Result<(), Failure> {
    let (tx, rx) = std::sync::mpsc::channel();
    let (s, l) = (s.clone(), l.clone());
    std::thread::spawn(move || {
        let _ = tx.send(send_once(&s, &l));
    });
    match rx.recv_timeout(TIMEOUT) {
        Ok(r) => r,
        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => Err(Failure::TimedOut),
        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => Err(Failure::Broken("Sending stopped with an error inside Fileflop.".into())),
    }
}

// ───────────────────────── the queue and the mail log ─────────────────────────

/// One line of the mail log, as it is kept.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Line {
    pub at: u64,
    /// The person's account id.
    pub who: String,
    pub kind: MailKind,
    pub sent: bool,
    #[serde(default)]
    pub why: String,
}

/// A mail in the queue: whose, which kind, the settings it goes with, the mail.
struct Job {
    who: String,
    kind: MailKind,
    settings: Settings,
    letter: Letter,
}

/// The queue and its one sending thread (started with the first mail).
pub struct Mailer {
    sender: Mutex<Option<SyncSender<Job>>>,
    /// The mail log's file; found from the data folder at the first use when not given.
    log: Mutex<Option<PathBuf>>,
    waits: Vec<Duration>,
    /// Sends nothing at all (the picture program's private server); its log shows made-up lines.
    silent: bool,
}

impl Default for Mailer {
    fn default() -> Mailer {
        Mailer { sender: Mutex::new(None), log: Mutex::new(None), waits: WAITS.to_vec(), silent: false }
    }
}

/// One writer of the mail log at a time.
static LOG_LOCK: Mutex<()> = Mutex::new(());

pub fn log_path_in(data: &std::path::Path) -> PathBuf {
    data.join("log").join("mail.jsonl")
}

/// Adds a line to the mail log; cuts it to its last lines when it grew big. A failure is said once.
fn write_line(path: &std::path::Path, line: &Line) {
    static SAID: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    let Ok(mut text) = serde_json::to_string(line) else { return };
    text.push('\n');
    let _guard = LOG_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    let r = (|| -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::OpenOptions::new().create(true).append(true).open(path)?.write_all(text.as_bytes())?;
        if std::fs::metadata(path)?.len() > MOST_LOG_BYTES {
            let all = std::fs::read_to_string(path)?;
            let lines: Vec<&str> = all.lines().collect();
            let keep = lines[lines.len().saturating_sub(KEPT)..].join("\n") + "\n";
            let tmp = path.with_extension("jsonl.new");
            std::fs::write(&tmp, keep)?;
            std::fs::rename(&tmp, path)?;
        }
        Ok(())
    })();
    if let Err(e) = r {
        if !SAID.swap(true, std::sync::atomic::Ordering::Relaxed) {
            eprintln!("fileflop: the mail log can't be written in {}: {e}", path.display());
        }
    }
}

/// The last `n` lines of the mail log, newest first.
pub fn read_lines(path: &std::path::Path, n: usize) -> Vec<Line> {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    text.lines().rev().filter_map(|l| serde_json::from_str::<Line>(l).ok()).take(n).collect()
}

impl Mailer {
    /// A mailer that keeps its log at `log` and waits `waits` between tries (for tests: short waits).
    #[cfg(test)]
    pub fn with(log: PathBuf, waits: Vec<Duration>) -> Mailer {
        Mailer { sender: Mutex::new(None), log: Mutex::new(Some(log)), waits, silent: false }
    }

    /// A mailer that never sends (for the picture program's private server).
    pub fn silent() -> Mailer {
        Mailer { silent: true, ..Mailer::default() }
    }

    pub fn log_path(&self) -> PathBuf {
        self.log.lock().unwrap().get_or_insert_with(|| log_path_in(&crate::store::data_dir())).clone()
    }

    /// Writes a line of the mail log now.
    pub fn note(&self, who: &str, kind: MailKind, result: &Result<(), Failure>) {
        let line = Line { at: crate::model::now(), who: who.to_string(), kind, sent: result.is_ok(), why: result.as_ref().err().map(|f| f.short()).unwrap_or_default() };
        write_line(&self.log_path(), &line);
    }

    /// Puts a mail in the queue; never waits. A full queue is written as failed.
    fn queue(&self, job: Job) {
        if self.silent {
            return;
        }
        let log = self.log_path();
        let mut sender = self.sender.lock().unwrap_or_else(|p| p.into_inner());
        let tx = sender.get_or_insert_with(|| {
            let (tx, rx) = sync_channel::<Job>(QUEUE);
            let (log, waits) = (log.clone(), self.waits.clone());
            std::thread::spawn(move || work(rx, log, waits));
            tx
        });
        match tx.try_send(job) {
            Ok(()) => {}
            Err(TrySendError::Full(job)) | Err(TrySendError::Disconnected(job)) => {
                write_line(&log, &Line { at: crate::model::now(), who: job.who, kind: job.kind, sent: false, why: "too many mails waiting".into() });
            }
        }
    }
}

/// The sending thread: one mail after the other, a few tries each.
fn work(rx: Receiver<Job>, log: PathBuf, waits: Vec<Duration>) {
    while let Ok(job) = rx.recv() {
        let mut tries = 0;
        let result = loop {
            let r = send_now(&job.settings, &job.letter);
            match r {
                Err(f) if f.passing() && tries < waits.len() => {
                    std::thread::sleep(waits[tries]);
                    tries += 1;
                }
                r => break r,
            }
        };
        let line = Line { at: crate::model::now(), who: job.who.clone(), kind: job.kind, sent: result.is_ok(), why: result.as_ref().err().map(|f| f.short()).unwrap_or_default() };
        write_line(&log, &line);
    }
}

/// The mail log for the admin's page: the last lines with people's sign-in names, newest first.
pub fn log_for_admin(app: &App) -> Vec<MailLogEntry> {
    let mut lines = read_lines(&app.mail.log_path(), SHOWN);
    if app.mail.silent && lines.is_empty() {
        samples(app);
        lines = read_lines(&app.mail.log_path(), SHOWN);
    }
    let a = app.accounts.lock().unwrap();
    lines.into_iter().map(|l| MailLogEntry { at: l.at, who: a.user(&l.who).map(|u| u.name.clone()).unwrap_or_default(), kind: l.kind, sent: l.sent, why: l.why }).collect()
}

// ───────────────────────── who gets which mail ─────────────────────────

/// Whether the person wants this kind of mail (their choices in Settings).
fn wants(user: &str, kind: MailKind) -> bool {
    let p = crate::store::load_prefs(user);
    match kind {
        MailKind::Shared => p.mail_shared,
        MailKind::Comment => p.mail_comments,
        MailKind::Ending => p.mail_ending,
        MailKind::Test => true,
    }
}

/// Where links in mails start.
fn base_url(app: &App, s: &Settings) -> String {
    if s.public_url.is_empty() { app.public_url.clone() } else { s.public_url.clone() }
}

/// A link to a folder of one of the person's places (the page opens it after signing in).
pub fn link(base: &str, root: &str, path: &str) -> String {
    let mut out = format!("{base}/#open={}", encode(root));
    let path = path.trim_matches('/');
    if !path.is_empty() {
        out.push_str("&path=");
        out.push_str(&encode(&format!("/{path}")));
    }
    out
}

/// Percent-encoding of everything but letters, digits and `-._~/`.
fn encode(text: &str) -> String {
    let mut out = String::new();
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~' | b'/') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Puts a mail of `kind` in the queue for each of `people` (ids, each once) who may get it: mail is on,
/// they are not `actor`, their account works, they have an address and want this kind. `write` makes
/// the subject and text for one person (given the start of links). Returns who got one queued.
/// Holds the accounts only to read them; never waits on the mail server.
pub fn tell(app: &App, kind: MailKind, people: &[String], actor: &str, write: impl Fn(&User, &str) -> (String, String)) -> Vec<String> {
    let (settings, receivers) = {
        let a = app.accounts.lock().unwrap();
        if !a.mail.enabled {
            return Vec::new();
        }
        let mut seen: Vec<&str> = Vec::new();
        let mut v = Vec::new();
        for id in people {
            if id == actor || seen.contains(&id.as_str()) {
                continue;
            }
            seen.push(id);
            if let Some(u) = a.user(id).filter(|u| u.works() && !u.email.trim().is_empty()) {
                v.push(u.clone());
            }
        }
        (a.mail.clone(), v)
    };
    let base = base_url(app, &settings);
    let mut queued = Vec::new();
    for u in receivers {
        if !wants(&u.id, kind) {
            continue;
        }
        let (subject, body) = write(&u, &base);
        app.mail.queue(Job { who: u.id.clone(), kind, settings: settings.clone(), letter: Letter { to: u.email.trim().to_string(), subject, body } });
        queued.push(u.id.clone());
    }
    queued
}

const FOOT: &str = "You can switch these mails off in Fileflop: Settings, \"Mail me when\".";

/// A folder of `owner`'s was shared (share `share`, the folder `path` in their home) with `people`.
pub fn shared(app: &App, owner: &User, share: &str, path: &str, writable: bool, people: &[String]) {
    let folder = clean_line(path.rsplit('/').next().unwrap_or(path), 120);
    let who = clean_line(owner.shown_name(), 80);
    tell(app, MailKind::Shared, people, &owner.id, |u, base| {
        let how = if writable { "You may look at it and change what is in it." } else { "You may look at it." };
        (
            format!("{who} shared the folder \"{folder}\" with you"),
            format!("Hello {},\n\n{who} shared the folder \"{folder}\" with you in Fileflop.\n{how}\n\nOpen it: {}\n\n{FOOT}\n", clean_line(u.shown_name(), 80), link(base, share, "")),
        )
    });
}

/// A collection of `owner`'s (`id`, named `name`) was shared with `people`, to look at. The same choice in
/// their settings as a shared folder.
pub fn collection_shared(app: &App, owner: &User, id: &str, name: &str, people: &[String]) {
    let name = clean_line(name, 120);
    let who = clean_line(owner.shown_name(), 80);
    let root = format!("{}{id}", fileflop_shared::collections::ROOT_MARK);
    tell(app, MailKind::Shared, people, &owner.id, |u, base| {
        (
            format!("{who} shared the collection \"{name}\" with you"),
            format!(
                "Hello {},\n\n{who} shared the collection \"{name}\" with you in Fileflop.\nYou may look at what is in it. You find it under Collections in the sidebar.\n\nOpen it: {}\n\n{FOOT}\n",
                clean_line(u.shown_name(), 80),
                link(base, &root, "")
            ),
        )
    });
}

/// `writer` commented on `key` (a path in `owner`'s home; `is_dir`: a folder). Mailed to the owner only,
/// never to the writer.
pub fn commented(app: &App, writer: &User, owner: &str, key: &str, is_dir: bool) {
    let who = clean_line(writer.shown_name(), 80);
    let name = clean_line(key.rsplit('/').next().unwrap_or(key), 120);
    let folder = if is_dir { key.to_string() } else { key.rsplit_once('/').map(|(d, _)| d.to_string()).unwrap_or_default() };
    let root = format!("home-{owner}");
    tell(app, MailKind::Comment, &[owner.to_string()], &writer.id, |u, base| {
        (
            format!("{who} commented on \"{name}\""),
            format!("Hello {},\n\n{who} wrote a comment on \"{name}\" in your files.\n\nRead it in Fileflop: {}\n\n{FOOT}\n", clean_line(u.shown_name(), 80), link(base, &root, &folder)),
        )
    });
}

/// The day an account ends, as people read it ("31 March 2027").
fn shown_day(day: &str) -> String {
    chrono::NaiveDate::parse_from_str(day, "%Y-%m-%d").map(|d| d.format("%-d %B %Y").to_string()).unwrap_or_else(|_| day.to_string())
}

/// Mails everyone whose account ends within `ENDING_DAYS` days of `today` and who wasn't mailed about that
/// last day yet. Returns who got one queued.
pub fn ending_check(app: &App, today: chrono::NaiveDate) -> Vec<String> {
    let due: Vec<(String, String)> = {
        let a = app.accounts.lock().unwrap();
        if !a.mail.enabled {
            return Vec::new();
        }
        a.users
            .iter()
            .filter(|u| u.works() && !u.ends_on.is_empty() && u.ending_mailed != u.ends_on)
            .filter(|u| chrono::NaiveDate::parse_from_str(&u.ends_on, "%Y-%m-%d").map(|last| (0..=ENDING_DAYS).contains(&(last - today).num_days())).unwrap_or(false))
            .map(|u| (u.id.clone(), u.ends_on.clone()))
            .collect()
    };
    let mut told = Vec::new();
    for (id, last) in &due {
        let day = shown_day(last);
        let queued = tell(app, MailKind::Ending, std::slice::from_ref(id), "", |u, base| {
            (
                format!("Your Fileflop account ends on {day}"),
                format!("Hello {},\n\nYour Fileflop account ends on {day}.\nAfter that day you can't sign in any more.\nIf you still need it, ask an admin to make it longer.\n\nFileflop: {base}/\n\n{FOOT}\n", clean_line(u.shown_name(), 80)),
            )
        });
        told.extend(queued);
    }
    if !told.is_empty() {
        let mut a = app.accounts.lock().unwrap();
        for (id, last) in &due {
            if told.contains(id) {
                if let Some(u) = a.users.iter_mut().find(|u| u.id == *id && u.ends_on == *last) {
                    u.ending_mailed = last.clone();
                }
            }
        }
        if let Err(e) = a.save() {
            eprintln!("fileflop: the accounts couldn't be saved after mailing about accounts that end: {e}");
        }
    }
    told
}

/// Checks every hour for accounts that end soon (the real server only).
pub fn watch(app: std::sync::Arc<App>) {
    std::thread::spawn(move || loop {
        ending_check(&app, crate::accounts::today());
        std::thread::sleep(Duration::from_secs(3600));
    });
}

/// "Send a test mail": the settings as typed (not saved yet), to the admin's own address. Waits for the
/// answer (at most the time limit) and says it in a plain sentence.
pub fn try_it(app: &App, admin: &User, n: MailSettings) -> String {
    let (s, to) = {
        let a = app.accounts.lock().unwrap();
        (merged(&a.mail, n), a.user(&admin.id).map(|u| u.email.trim().to_string()).unwrap_or_default())
    };
    if let Err(e) = check(&s) {
        return e;
    }
    if to.is_empty() {
        return "You have no e-mail address in Fileflop. Add yours on the Users page first.".into();
    }
    if app.mail.silent {
        return "This server only draws pictures and sends no mail.".into();
    }
    let letter = Letter {
        to,
        subject: "A test mail from Fileflop".into(),
        body: format!("Hello {},\n\nThis is a test mail. If you can read it, Fileflop can send mail.\n\nFileflop: {}/\n", clean_line(admin.shown_name(), 80), base_url(app, &s)),
    };
    let r = send_now(&s, &letter);
    app.mail.note(&admin.id, MailKind::Test, &r);
    match r {
        Ok(()) => "Sent: the mail server took the test mail for your address. If it doesn't arrive, look in the spam folder.".into(),
        Err(f) => match port_hint(&s) {
            Some(hint) if matches!(f, Failure::TimedOut | Failure::Tls | Failure::Refused) => format!("{} {hint}", f.text()),
            _ => f.text(),
        },
    }
}

/// What to try when the port and the security choice are the usual ones of each other: the commonest
/// reason a mail server gives no answer.
fn port_hint(s: &Settings) -> Option<&'static str> {
    match (s.port, s.security) {
        (465, MailSecurity::StartTls) => Some("Port 465 usually wants SSL/TLS, not STARTTLS: choose SSL/TLS and try again."),
        (587, MailSecurity::Tls) | (25, MailSecurity::Tls) => Some("That port usually wants STARTTLS, not SSL/TLS: choose STARTTLS and try again."),
        _ => None,
    }
}

// ───────────────────────── sample lines, for pictures ─────────────────────────

/// Made-up lines of the mail log, so a picture of the page shows something.
fn samples(app: &App) {
    let now = crate::model::now();
    let ids: Vec<String> = app.accounts.lock().unwrap().users.iter().map(|u| u.id.clone()).collect();
    let who = |i: usize| ids.get(i % ids.len().max(1)).cloned().unwrap_or_default();
    let lines = [
        (5 * 86400, 0, MailKind::Test, true, ""),
        (3 * 86400, 1, MailKind::Shared, true, ""),
        (2 * 86400, 0, MailKind::Comment, true, ""),
        (26 * 3600, 1, MailKind::Shared, false, "no connection"),
        (3 * 3600, 1, MailKind::Ending, true, ""),
        (40 * 60, 0, MailKind::Comment, false, "refused (code 550)"),
    ];
    for (ago, i, kind, sent, why) in lines {
        write_line(&app.mail.log_path(), &Line { at: now - ago, who: who(i), kind, sent, why: why.into() });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::{Accounts, Role};
    use crate::store::{save_prefs, Prefs, TEST_ROOT};
    use fileflop_shared::comments::{CommentOp, CommentRequest};
    use std::io::{BufRead, BufReader};
    use std::sync::Arc;

    const SECRET: &str = "mail-secret-7731";

    /// A mail as the catcher got it.
    #[derive(Clone, Debug)]
    struct Got {
        to: Vec<String>,
        data: String,
    }

    /// A scratch mail server on this computer that speaks just enough SMTP, and keeps what it gets.
    /// `login`: the name and password it takes (it then offers AUTH and answers 535 to anything else).
    fn catcher(login: Option<(&str, &str)>) -> (u16, Arc<Mutex<Vec<Got>>>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let got = Arc::new(Mutex::new(Vec::new()));
        let (kept, login) = (got.clone(), login.map(|(u, p)| format!("\0{u}\0{p}")));
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut out) = stream else { continue };
                let mut lines = BufReader::new(out.try_clone().unwrap());
                let say = |out: &mut std::net::TcpStream, s: &str| {
                    let _ = out.write_all(format!("{s}\r\n").as_bytes());
                };
                say(&mut out, "220 catcher.example.com ready");
                let mut to = Vec::new();
                loop {
                    let mut line = String::new();
                    if lines.read_line(&mut line).unwrap_or(0) == 0 {
                        break;
                    }
                    let cmd = line.trim_end().to_string();
                    let upper = cmd.to_uppercase();
                    if upper.starts_with("EHLO") || upper.starts_with("HELO") {
                        if login.is_some() {
                            say(&mut out, "250-catcher.example.com");
                            say(&mut out, "250 AUTH PLAIN LOGIN");
                        } else {
                            say(&mut out, "250 catcher.example.com");
                        }
                    } else if upper.starts_with("AUTH PLAIN ") {
                        use base64::Engine;
                        let given = base64::engine::general_purpose::STANDARD.decode(cmd[11..].trim()).unwrap_or_default();
                        if login.as_deref().map(|l| l.as_bytes() == given.as_slice()).unwrap_or(false) {
                            say(&mut out, "235 2.7.0 Accepted");
                        } else {
                            say(&mut out, "535 5.7.8 Authentication credentials invalid");
                        }
                    } else if upper.starts_with("MAIL FROM") {
                        to.clear();
                        say(&mut out, "250 OK");
                    } else if upper.starts_with("RCPT TO") {
                        to.push(cmd[8..].trim().trim_start_matches(':').trim().trim_matches(['<', '>']).to_string());
                        say(&mut out, "250 OK");
                    } else if upper == "DATA" {
                        say(&mut out, "354 go on");
                        let mut data = String::new();
                        loop {
                            let mut l = String::new();
                            if lines.read_line(&mut l).unwrap_or(0) == 0 || l == ".\r\n" {
                                break;
                            }
                            data.push_str(l.strip_prefix('.').filter(|_| l.starts_with("..")).unwrap_or(&l));
                        }
                        kept.lock().unwrap().push(Got { to: to.clone(), data: unquote(&data) });
                        say(&mut out, "250 OK kept");
                    } else if upper == "QUIT" {
                        say(&mut out, "221 bye");
                        break;
                    } else {
                        say(&mut out, "250 OK");
                    }
                }
            }
        });
        (port, got)
    }

    /// A mail's text as it reads: quoted-printable undone (soft line breaks and =XX).
    fn unquote(data: &str) -> String {
        let joined = data.replace("=\r\n", "");
        let b = joined.as_bytes();
        let mut out = Vec::new();
        let mut i = 0;
        while i < b.len() {
            if b[i] == b'=' && i + 2 < b.len() {
                if let Ok(v) = u8::from_str_radix(&joined[i + 1..i + 3], 16) {
                    out.push(v);
                    i += 3;
                    continue;
                }
            }
            out.push(b[i]);
            i += 1;
        }
        String::from_utf8_lossy(&out).to_string()
    }

    struct Scratch(PathBuf);
    impl Drop for Scratch {
        fn drop(&mut self) {
            TEST_ROOT.with(|r| *r.borrow_mut() = None);
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn scratch(name: &str) -> (Scratch, PathBuf) {
        let d = std::env::temp_dir().join(format!("fileflop-test-{}-mail-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        TEST_ROOT.with(|r| *r.borrow_mut() = Some(d.clone()));
        (Scratch(d.clone()), d)
    }

    fn app_with(a: Accounts, log: PathBuf) -> App {
        App {
            accounts: crate::http::Lock::new(a),
            settings: crate::http::Lock::new(Default::default()),
            sessions: crate::http::Lock::new(Default::default()),
            pending: crate::http::Lock::new(Default::default()),
            found: Default::default(),
            hub: Default::default(),
            pads: Default::default(),
            web_dir: PathBuf::new(),
            public_url: "http://192.0.2.5:8080".into(),
            mail: Mailer::with(log, vec![Duration::from_millis(20), Duration::from_millis(20)]),
            search: Default::default(),
            convert: Default::default(),
            keys: Default::default(),
        }
    }

    fn settings(port: u16, user: &str, password: &str) -> Settings {
        Settings { enabled: true, host: "127.0.0.1".into(), port, security: MailSecurity::None, user: user.into(), password: password.into(), from_address: "fileflop@example.com".into(), from_name: "Fileflop".into(), public_url: String::new() }
    }

    /// Waits (up to five seconds) until `ok` holds.
    fn soon(ok: impl Fn() -> bool) -> bool {
        (0..250).any(|_| {
            if ok() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(20));
            false
        })
    }

    #[test]
    fn old_files_load_with_mail_switched_off_and_every_mail_wanted() {
        let a: Accounts = serde_json::from_str(r#"{"users":[{"id":"u1","name":"alice","display":"","role":"Admin","home":"/tmp/x"}],"ldap":{"enabled":false}}"#).unwrap();
        assert!(!a.mail.enabled && a.mail.password.is_empty() && a.mail.security == MailSecurity::Tls);
        assert_eq!(a.users[0].ending_mailed, "");
        let p: Prefs = serde_json::from_str(r#"{"theme":"light","grid":false}"#).unwrap();
        assert!(p.mail_shared && p.mail_comments && p.mail_ending, "people who never chose get every kind");
        let s: Settings = serde_json::from_str(r#"{"enabled":true,"host":"mail.example.com"}"#).unwrap();
        assert_eq!((s.from_name.as_str(), port_of(&s)), ("Fileflop", 465));
        let v: fileflop_shared::api::AdminView = serde_json::from_str(r#"{"users":[],"sections":[],"mounts":[],"provider":{"enabled":false,"issuer":"","client_id":"","has_secret":false,"create_accounts":false,"redirect":""},"data_dir":""}"#).unwrap();
        assert!(!v.mail.has_password);
    }

    #[test]
    fn settings_are_checked_and_the_kept_password_only_goes_where_it_was_typed_for() {
        let ok = settings(2525, "", "");
        assert!(check(&ok).is_ok());
        assert!(check(&Settings { host: "localhost".into(), ..ok.clone() }).is_ok());
        let open = Settings { host: "mail.example.com".into(), ..ok.clone() };
        assert!(check(&open).unwrap_err().contains("this computer"), "no TLS over the network is refused");
        assert!(check(&Settings { security: MailSecurity::StartTls, ..open.clone() }).is_ok());
        assert!(check(&Settings { host: "smtp://mail.example.com".into(), ..ok.clone() }).is_err());
        assert!(check(&Settings { from_address: "not an address".into(), ..ok.clone() }).is_err());
        assert!(check(&Settings { user: "fileflop".into(), ..ok.clone() }).is_err(), "a name needs its password");
        assert!(check(&Settings { public_url: "files.example.com".into(), ..ok.clone() }).is_err());
        assert!(check(&Settings { public_url: "https://files.example.com".into(), ..ok.clone() }).is_ok());

        let old = Settings { host: "mail.example.com".into(), port: 587, security: MailSecurity::StartTls, user: "fileflop".into(), password: SECRET.into(), ..ok };
        let page = view(&old, "http://localhost:8080").settings;
        assert_eq!(page.password, None, "the page never gets it");
        assert!(!format!("{old:?}").contains(SECRET));
        assert_eq!(merged(&old, page.clone()).password, SECRET);
        assert_eq!(merged(&old, MailSettings { host: "192.0.2.9".into(), ..page.clone() }).password, "");
        assert_eq!(merged(&old, MailSettings { port: 465, ..page.clone() }).password, "");
        assert_eq!(merged(&old, MailSettings { user: "other".into(), ..page.clone() }).password, "");
        assert_eq!(merged(&old, MailSettings { password: Some("new-pw".into()), ..page }).password, "new-pw");
    }

    #[test]
    fn links_name_the_place_and_folder_and_nothing_else() {
        assert_eq!(link("https://files.example.com", "p1abc", ""), "https://files.example.com/#open=p1abc");
        assert_eq!(link("https://files.example.com", "home-u1", "Projects/Plan 2027"), "https://files.example.com/#open=home-u1&path=/Projects/Plan%202027");
        assert_eq!(link("http://x", "home-u1", "a&b#c"), "http://x/#open=home-u1&path=/a%26b%23c");
        assert_eq!(clean_line("riley\r\nBcc: x@example.com", 80), "riley Bcc: x@example.com", "no line breaks in a subject");
    }

    #[test]
    fn each_kind_of_mail_reaches_the_right_people_and_no_one_else() {
        let (_keep, d) = scratch("kinds");
        let (port, got) = catcher(Some(("fileflop", SECRET)));
        let homes = d.join("homes");
        let mut a = Accounts::default();
        let alice = a.add_user("alice", "Alice", None, Role::Admin, None, &homes).unwrap();
        let riley = a.add_user("riley", "Riley", None, Role::Member, None, &homes).unwrap();
        a.add_user("jo", "", None, Role::Member, None, &homes).unwrap();
        let sam = a.add_user("sam", "", None, Role::Member, None, &homes).unwrap();
        let kim = a.add_user("kim", "", None, Role::Member, None, &homes).unwrap();
        for (u, mail) in [(&alice, "alice@example.com"), (&riley, "riley@example.com"), (&sam, "sam@example.com"), (&kim, "kim@example.com")] {
            a.users.iter_mut().find(|x| x.id == u.id).unwrap().email = mail.into();
        }
        a.users.iter_mut().find(|x| x.id == kim.id).unwrap().disabled = true;
        let g = a.add_group("Team").unwrap();
        a.set_members(&g.id, &[alice.id.clone(), riley.id.clone(), sam.id.clone(), kim.id.clone()]).unwrap();
        a.mail = settings(port, "fileflop", SECRET);
        for f in ["Projects", "Photos", "Later"] {
            std::fs::create_dir_all(alice.home.join(f)).unwrap();
        }
        std::fs::write(alice.home.join("Projects/plan.txt"), "PLAN").unwrap();
        a.save().unwrap();
        let app = app_with(a, d.join("data/log/mail.jsonl"));
        let wait_for = |n: usize| soon(|| got.lock().unwrap().len() >= n);
        let to = |i: usize| got.lock().unwrap()[i].to.clone();

        // (a) Shared with riley by name, jo (no address) and the group: riley once, sam; not alice who
        // shared it, not jo, not kim (switched off).
        crate::sharing::give(&app, &alice, "/Projects", &["riley".into(), "jo".into()], &[g.id.clone()], false).map_err(|a| a.status_code().0).unwrap();
        assert!(wait_for(2));
        std::thread::sleep(Duration::from_millis(200));
        let all = got.lock().unwrap().clone();
        assert_eq!(all.len(), 2, "{all:?}");
        let mut receivers: Vec<String> = all.iter().flat_map(|g| g.to.clone()).collect();
        receivers.sort();
        assert_eq!(receivers, ["riley@example.com", "sam@example.com"]);
        let share = app.accounts.lock().unwrap().shares.iter().find(|s| s.given_to(&riley.id)).unwrap().id.clone();
        let to_riley = all.iter().find(|g| g.to == ["riley@example.com"]).unwrap();
        assert!(to_riley.data.contains("Subject: Alice shared the folder \"Projects\" with you"), "{}", to_riley.data);
        assert!(to_riley.data.contains(&format!("http://192.0.2.5:8080/#open={share}")), "{}", to_riley.data);
        assert!(to_riley.data.contains("From: Fileflop <fileflop@example.com>"));
        for m in &all {
            assert!(!m.data.contains(SECRET) && !m.data.contains("token"));
        }

        // (b) riley comments on alice's file through the share: alice hears of it, riley doesn't.
        let root = share.clone();
        crate::comments::write(&app, &riley, CommentRequest { root, path: "/plan.txt".into(), op: CommentOp::Add { text: "Looks good".into() } }, "").map_err(|a| a.status_code().0).unwrap();
        assert!(wait_for(3));
        assert_eq!(to(2), ["alice@example.com"]);
        let c = got.lock().unwrap()[2].data.clone();
        assert!(c.contains("Subject: Riley commented on \"plan.txt\"") && c.contains(&format!("#open=home-{}&path=/Projects", alice.id)), "{c}");
        assert!(!c.contains("Looks good"), "the comment itself stays in Fileflop");
        // Alice's own comment, in her own files: no mail to anyone.
        crate::comments::write(&app, &alice, CommentRequest { root: format!("home-{}", alice.id), path: "/Projects/plan.txt".into(), op: CommentOp::Add { text: "Thanks".into() } }, "").map_err(|a| a.status_code().0).unwrap();
        // Giving the same folder again (now to change) mails nobody.
        crate::sharing::give(&app, &alice, "/Projects", &["riley".into()], &[g.id.clone()], true).map_err(|a| a.status_code().0).unwrap();
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(got.lock().unwrap().len(), 3, "shared again: no new mail");
        // Switched off: sam wants no "shared with you" mails.
        save_prefs(&sam.id, &Prefs { mail_shared: false, ..Prefs::default() }).unwrap();
        crate::sharing::give(&app, &alice, "/Photos", &["sam".into()], &[], true).map_err(|a| a.status_code().0).unwrap();
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(got.lock().unwrap().len(), 3, "the writer and someone who switched it off get nothing");

        // (c) riley's account ends in five days: one mail, once for that day.
        let today = crate::accounts::today();
        let last = (today + chrono::Days::new(5)).format("%Y-%m-%d").to_string();
        app.accounts.lock().unwrap().users.iter_mut().find(|u| u.id == riley.id).unwrap().ends_on = last.clone();
        app.accounts.lock().unwrap().users.iter_mut().find(|u| u.id == sam.id).unwrap().ends_on = (today + chrono::Days::new(30)).format("%Y-%m-%d").to_string();
        assert_eq!(ending_check(&app, today), vec![riley.id.clone()]);
        assert!(wait_for(4));
        assert_eq!(to(3), ["riley@example.com"]);
        assert!(got.lock().unwrap()[3].data.contains("Subject: Your Fileflop account ends on"));
        assert!(ending_check(&app, today).is_empty(), "once per last day");
        assert_eq!(Accounts::load().user(&riley.id).unwrap().ending_mailed, last, "kept");
        // Mail switched off by the admin: nothing at all.
        app.accounts.lock().unwrap().mail.enabled = false;
        crate::sharing::give(&app, &alice, "/Later", &["riley".into()], &[], false).map_err(|a| a.status_code().0).unwrap();
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(got.lock().unwrap().len(), 4);

        // The mail log: who, which kind, sent; never an address or the password.
        let text = std::fs::read_to_string(app.mail.log_path()).unwrap();
        assert!(!text.contains("@") && !text.contains(SECRET), "{text}");
        let lines = read_lines(&app.mail.log_path(), SHOWN);
        assert_eq!(lines.len(), 4);
        assert!(lines.iter().all(|l| l.sent));
        assert_eq!(lines[0].kind, MailKind::Ending);
        let shown = log_for_admin(&app);
        assert_eq!(shown[0].who, "riley");
    }

    #[test]
    fn a_mail_server_that_is_down_fails_in_the_log_and_the_request_still_works() {
        let (_keep, d) = scratch("down");
        let closed = {
            let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            l.local_addr().unwrap().port()
        };
        let homes = d.join("homes");
        let mut a = Accounts::default();
        let alice = a.add_user("alice", "", None, Role::Admin, None, &homes).unwrap();
        let riley = a.add_user("riley", "", None, Role::Member, None, &homes).unwrap();
        a.users.iter_mut().find(|x| x.id == riley.id).unwrap().email = "riley@example.com".into();
        a.mail = settings(closed, "", "");
        std::fs::create_dir_all(alice.home.join("Projects")).unwrap();
        let app = app_with(a, d.join("data/log/mail.jsonl"));
        let t = std::time::Instant::now();
        let r = crate::sharing::give(&app, &alice, "/Projects", &["riley".into()], &[], false);
        assert!(r.is_ok() && t.elapsed() < Duration::from_secs(1), "the request doesn't wait on the mail server");
        assert!(soon(|| !read_lines(&app.mail.log_path(), 10).is_empty()), "after the tries, the log says so");
        let l = &read_lines(&app.mail.log_path(), 10)[0];
        assert_eq!((l.sent, l.why.as_str(), l.kind, l.who.as_str()), (false, "no connection", MailKind::Shared, riley.id.as_str()));
        // The test mail says it plainly.
        app.accounts.lock().unwrap().users.iter_mut().find(|x| x.id == alice.id).unwrap().email = "alice@example.com".into();
        let page = view(&app.accounts.lock().unwrap().mail, "").settings;
        assert!(try_it(&app, &alice, page).starts_with("Nothing answers at that address and port"));
    }

    #[test]
    fn tls_and_starttls_against_a_server_without_them_are_said_plainly() {
        let (_keep, d) = scratch("tls");
        assert!(TlsParameters::new("mail.example.com".into()).is_ok(), "rustls with ring and the bundled roots, no network needed");
        let (port, got) = catcher(None);
        let homes = d.join("homes");
        let mut a = Accounts::default();
        let alice = a.add_user("alice", "", None, Role::Admin, None, &homes).unwrap();
        a.users[0].email = "alice@example.com".into();
        let app = app_with(a, d.join("data/log/mail.jsonl"));
        let t = std::time::Instant::now();
        let tls = MailSettings { security: MailSecurity::Tls, ..view(&settings(port, "", ""), "").settings };
        assert!(try_it(&app, &alice, tls.clone()).starts_with("A secure connection couldn't be made (TLS)"));
        let starttls = MailSettings { security: MailSecurity::StartTls, ..tls };
        let answer = try_it(&app, &alice, starttls);
        assert!(answer.contains("STARTTLS"), "{answer}");
        assert!(t.elapsed() < Duration::from_secs(5));
        assert!(got.lock().unwrap().is_empty(), "nothing was sent in the open");
    }

    #[test]
    fn a_wrong_password_is_said_plainly_and_the_password_is_never_shown() {
        let (_keep, d) = scratch("password");
        let (port, got) = catcher(Some(("fileflop", "the-right-one")));
        let homes = d.join("homes");
        let mut a = Accounts::default();
        let alice = a.add_user("alice", "", Some("a long test password"), Role::Admin, None, &homes).unwrap();
        a.users[0].email = "alice@example.com".into();
        a.mail = settings(port, "fileflop", SECRET);
        let app = app_with(a, d.join("data/log/mail.jsonl"));
        let page = view(&app.accounts.lock().unwrap().mail, "").settings;
        let answer = try_it(&app, &alice, page.clone());
        assert_eq!(answer, "The mail server refused the name or the password.");
        assert!(got.lock().unwrap().is_empty());
        let l = &read_lines(&app.mail.log_path(), 1)[0];
        assert_eq!((l.sent, l.why.as_str(), l.kind), (false, "wrong name or password", MailKind::Test));
        // The right one: sent, and it arrives at the admin's own address.
        let answer = try_it(&app, &alice, MailSettings { password: Some("the-right-one".into()), ..page.clone() });
        assert!(answer.starts_with("Sent"), "{answer}");
        assert_eq!(got.lock().unwrap()[0].to, ["alice@example.com"]);
        assert!(got.lock().unwrap()[0].data.contains("Subject: A test mail from Fileflop"));

        // Saved, the password is in no answer to the page, no activity log line, no mail log line, no Debug.
        let admin_json = serde_json::to_string(&crate::api::admin_view(&app, &alice)).unwrap();
        assert!(!admin_json.contains(SECRET) && admin_json.contains("\"has_password\":true"));
        let op = fileflop_shared::api::AdminOp::SaveMail(MailSettings { password: Some(SECRET.into()), ..page });
        let noted = serde_json::to_string(&crate::log::of_admin(&app, &alice, &op)).unwrap();
        assert!(!noted.contains(SECRET) && noted.contains("Saved the mail settings"), "{noted}");
        assert!(!std::fs::read_to_string(app.mail.log_path()).unwrap().contains(SECRET));
        assert!(!format!("{:?}", app.accounts.lock().unwrap()).contains(SECRET));
        for f in [Failure::Refused, Failure::WrongPassword, Failure::TimedOut, Failure::Tls, Failure::Rejected(550), Failure::BadAddress] {
            assert!(!f.text().contains(SECRET) && !f.short().contains(SECRET));
        }
    }
}
