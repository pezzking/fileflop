//! Search by meaning (plan 033): finds files and pads about the same thing as the question, whatever their
//! words, with the help of an embedding server of the admin's own choosing (Text Embeddings Inference,
//! Ollama, vLLM, or a service; anything that answers `POST <address>/embeddings` as OpenAI does). Off until
//! an admin gives its address and a model.
//!
//! What is sent there: the text the index of `search.rs` reads (in pieces of about `PIECE` letters), the
//! pads, and each question. What is kept encrypted is left out unless the admin says so. The server gives a
//! list of numbers for each piece, kept in `<data>/index/meaning` (sealed when the server has a key): a list
//! of texts by their hash, so a file that moves or is there twice isn't sent again, and one file of numbers a
//! text. No text is kept here, only where in it each piece starts and ends.
//!
//! A thread of its own does this, so a slow embedding server never holds up the index of words. A question is
//! asked with a short time limit, few at a time, and not for a while after one went unanswered.
//!
//! As in `search.rs`, this never decides who may see what: each file found is looked up again in the asking
//! person's place (`search::seen_text`), each pad through `pad_share`. Errors are plain sentences made here;
//! what the embedding server says is never shown (it may repeat the key or a text).

use crate::accounts::User;
use crate::http::{Answer, App};
use crate::model;
use crate::search::{make_private_dir, shown_line, write_private};
use fileflop_shared::search::{InsideAnswer, InsideHit, MeaningInfo, MeaningSettings, MeaningView, PadAnswer, PadHit};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet, VecDeque};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// A piece of text sent at once is about this long (letters): small enough for models that read 512 tokens.
const PIECE: usize = 1000;
/// At most this many pieces of one text.
const MOST_PIECES: usize = 200;
/// Pieces in one request (a server of Text Embeddings Inference takes 32 unless told otherwise).
const BATCH: usize = 16;
/// The most numbers kept (bytes, one a number), also in memory.
const MOST_BYTES: u64 = 256_000_000;
/// How long the embedding server may take over a batch, and over a question.
const BATCH_TIME: Duration = Duration::from_secs(90);
const QUESTION_TIME: Duration = Duration::from_secs(5);
/// Questions asked at the same time: they are asked in the threads that answer the page.
const ASKING_MOST: usize = 3;
/// After a question went unanswered, none is asked for this long.
const QUIET_AFTER: Duration = Duration::from_secs(20);
/// Questions whose numbers are remembered.
const REMEMBERED: usize = 100;
/// The longest question sent (letters).
const QUESTION_MOST: usize = 500;
/// A pad is sent once nobody typed in it for this long (seconds).
const PAD_QUIET: u64 = if cfg!(test) { 0 } else { 60 };
/// The thread looks for changed pads this often.
const ROUND: Duration = Duration::from_secs(60);
/// The waits after the embedding server failed, longer each time.
const WAITS: [u64; 5] = [15, 30, 60, 300, 600];
/// The list is written at least this often while texts are being sent.
const SAVE_EVERY: Duration = Duration::from_secs(20);
/// An answer holds at most this many, and looks at no more than `LOOK_MOST`.
const HITS_MOST: usize = 10;
const LOOK_MOST: usize = 60;
/// The embedding server's answer is read up to this many bytes.
const ANSWER_MOST: u64 = 64_000_000;

// ───────────────────────── settings ─────────────────────────

/// What an admin sets. Kept with the accounts (that file is readable by Fileflop only).
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub enabled: bool,
    pub url: String,
    pub model: String,
    pub key: String,
    pub query_prefix: String,
    pub text_prefix: String,
    pub encrypted: bool,
    /// A private CA's certificate, a file in the data folder, trusted besides the public CAs.
    pub ca_file: String,
    /// The CA files set for sign-in, used when `ca_file` is empty. Not kept: made when the settings are used.
    #[serde(skip)]
    pub inherited_ca: Vec<String>,
}

/// Without the key.
impl std::fmt::Debug for Settings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Settings").field("enabled", &self.enabled).field("model", &self.model).field("key", &if self.key.is_empty() { "not set" } else { "set" }).finish_non_exhaustive()
    }
}

/// The address asked: `http://host:80`, `…/v1` and `…/v1/embeddings` all mean the last.
fn endpoint(url: &str) -> Result<String, String> {
    const HOW: &str = "Write the embedding server's address, like http://embeddings:8080/v1 or https://api.example.com/v1.";
    let u = url.trim().trim_end_matches('/');
    let rest = u.strip_prefix("https://").or_else(|| u.strip_prefix("http://")).ok_or(HOW)?;
    if rest.chars().any(|c| c.is_whitespace() || c.is_control() || matches!(c, '?' | '#' | '@' | '"' | '<' | '>' | '\\')) {
        return Err(HOW.into());
    }
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    if host.is_empty() || host.starts_with(':') {
        return Err(HOW.into());
    }
    Ok(if path.is_empty() {
        format!("{u}/v1/embeddings")
    } else if path == "embeddings" || path.ends_with("/embeddings") {
        u.to_string()
    } else {
        format!("{u}/embeddings")
    })
}

/// Whether the settings can be used; a plain sentence when not.
pub fn check(s: &Settings) -> Result<(), String> {
    endpoint(&s.url)?;
    if s.model.trim().is_empty() {
        return Err("Write the model's name as the embedding server knows it, like intfloat/multilingual-e5-base.".into());
    }
    if !s.key.is_empty() && !s.key.chars().all(|c| c.is_ascii_graphic()) {
        return Err("The key holds a letter that can't be sent. Type it again.".into());
    }
    crate::ca::tls_config_with_public(&ca_files(s)).map(|_| ())
}

/// The private CAs trusted for the embedding server besides the public ones: its own file, or when it has none
/// the ones set for sign-in.
fn ca_files(s: &Settings) -> Vec<String> {
    if s.ca_file.trim().is_empty() {
        s.inherited_ca.clone()
    } else {
        vec![s.ca_file.trim().to_string()]
    }
}

/// The settings with the sign-in CA files filled in, as they are used.
fn with_inherited(mut s: Settings, a: &crate::accounts::Accounts) -> Settings {
    for f in [&a.provider.config.ca_file, &a.ldap.ca_file] {
        let f = f.trim();
        if !f.is_empty() && !s.inherited_ca.iter().any(|x| x == f) {
            s.inherited_ca.push(f.to_string());
        }
    }
    s
}

/// Which certificates are trusted for the embedding server now, as a sentence.
fn trust_sentence(s: &Settings) -> String {
    let own = !s.ca_file.trim().is_empty();
    let files = ca_files(s);
    if files.is_empty() {
        return "Trusts the public CAs only.".into();
    }
    format!("Trusts the public CAs and the CA certificate in {}{}.", files.join(" and "), if own { "" } else { " (set for sign-in)" })
}

pub fn view(s: &Settings) -> MeaningView {
    MeaningView {
        settings: MeaningSettings { enabled: s.enabled, url: s.url.clone(), model: s.model.clone(), key: None, query_prefix: s.query_prefix.clone(), text_prefix: s.text_prefix.clone(), encrypted: s.encrypted, ca_file: s.ca_file.clone() },
        has_key: !s.key.is_empty(),
    }
}

/// The settings from the page over the ones there are. Without a new key the old one is kept, but only for
/// the same address: it never goes to another server.
pub fn merged(old: &Settings, n: MeaningSettings) -> Settings {
    let url = n.url.trim().to_string();
    let key = match n.key {
        Some(k) if !k.trim().is_empty() => k.trim().to_string(),
        _ if endpoint(&url).is_ok() && endpoint(&url) == endpoint(&old.url) => old.key.clone(),
        _ => String::new(),
    };
    Settings { enabled: n.enabled, url, model: n.model.trim().to_string(), key, query_prefix: n.query_prefix.trim().to_string(), text_prefix: n.text_prefix.trim().to_string(), encrypted: n.encrypted, ca_file: n.ca_file.trim().to_string(), inherited_ca: Vec::new() }
}

/// What the kept numbers depend on: with another model, or other words before a text, they are made anew.
fn print_of(s: &Settings) -> String {
    hash(&["fileflop pieces 1", &s.model, &s.text_prefix])
}

fn hash(parts: &[&str]) -> String {
    let mut h = Sha256::new();
    for p in parts {
        h.update((p.len() as u64).to_le_bytes());
        h.update(p.as_bytes());
    }
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

fn with_prefix(prefix: &str, text: &str) -> String {
    if prefix.is_empty() {
        text.to_string()
    } else {
        format!("{prefix} {text}")
    }
}

/// The settings when search by meaning is on (it needs the index of full-text search).
fn used(app: &App) -> Option<Settings> {
    if !crate::search::on(app) {
        return None;
    }
    let s = settings_in_use(app);
    (s.enabled && check(&s).is_ok()).then_some(s)
}

/// The saved settings with the sign-in CA files filled in.
fn settings_in_use(app: &App) -> Settings {
    let a = app.accounts.lock().unwrap();
    with_inherited(a.meaning.clone(), &a)
}

pub fn on(app: &App) -> bool {
    used(app).is_some()
}

// ───────────────────────── asking the embedding server ─────────────────────────

#[derive(Debug, PartialEq)]
enum Fail {
    /// Not reached, too slow, too busy, or broken: perhaps later.
    Away(String),
    /// It won't have it this way: an admin has to change something.
    Refused(String),
    /// It can't do these texts (too long, perhaps).
    Texts,
}

impl Fail {
    fn sentence(&self) -> String {
        match self {
            Fail::Away(t) | Fail::Refused(t) => t.clone(),
            Fail::Texts => "The embedding server refused the text. Check the model's name.".into(),
        }
    }
}

/// The numbers of each text, all of length one.
fn embed(s: &Settings, texts: &[String], limit: Duration) -> Result<Vec<Vec<f32>>, Fail> {
    #[derive(Deserialize)]
    struct One {
        #[serde(default)]
        index: Option<usize>,
        embedding: Vec<f32>,
    }
    #[derive(Deserialize)]
    struct All {
        data: Vec<One>,
    }
    let strange = || Fail::Refused("What answers at that address isn't an embedding server as OpenAI's: its answer couldn't be read.".into());
    let url = endpoint(&s.url).map_err(Fail::Refused)?;
    // (A redirect is never followed: the texts and the key go to the address that was set, nowhere else.)
    let mut agent = ureq::AgentBuilder::new().timeout_connect(limit.min(Duration::from_secs(10))).timeout(limit).redirects(0).user_agent("Fileflop");
    if let Some(tls) = crate::ca::tls_config_with_public(&ca_files(s)).map_err(Fail::Refused)? {
        agent = agent.tls_config(tls);
    }
    let agent = agent.build();
    let mut req = agent.post(&url);
    if !s.key.is_empty() {
        req = req.set("Authorization", &format!("Bearer {}", s.key));
    }
    let res = match req.send_json(serde_json::json!({ "model": s.model, "input": texts, "encoding_format": "float" })) {
        Ok(r) if r.status() == 200 => r,
        Ok(r) => return Err(Fail::Refused(format!("The embedding server sends Fileflop elsewhere (answer {}). Write the address it really has.", r.status()))),
        Err(ureq::Error::Status(code, _)) => {
            return Err(match code {
                401 | 403 => Fail::Refused(if s.key.is_empty() { "The embedding server wants a key.".into() } else { "The embedding server refused the key.".into() }),
                404 | 405 => Fail::Refused(format!("The embedding server has nothing at {url}, or doesn't know the model.")),
                400 | 413 | 422 => Fail::Texts,
                429 => Fail::Away("The embedding server is too busy (answer 429).".into()),
                _ => Fail::Away(format!("The embedding server failed (answer {code}).")),
            })
        }
        Err(ureq::Error::Transport(t)) => {
            if let Some(fault) = crate::ca::certificate_fault(&t) {
                return Err(Fail::Refused(crate::ca::refused("The embedding server's", &fault)));
            }
            return Err(Fail::Away(match t.kind() {
                ureq::ErrorKind::Dns => "The embedding server's name isn't known to this server.".into(),
                ureq::ErrorKind::ConnectionFailed => "The embedding server can't be reached.".into(),
                _ => "The embedding server didn't answer in time, or broke off.".into(),
            }))
        }
    };
    let mut bytes = Vec::new();
    res.into_reader().take(ANSWER_MOST).read_to_end(&mut bytes).map_err(|_| Fail::Away("The embedding server didn't answer in time, or broke off.".into()))?;
    let all: All = serde_json::from_slice(&bytes).map_err(|_| strange())?;
    if all.data.len() != texts.len() {
        return Err(strange());
    }
    let mut out: Vec<Option<Vec<f32>>> = vec![None; texts.len()];
    for (n, one) in all.data.into_iter().enumerate() {
        let spot = out.get_mut(one.index.unwrap_or(n)).ok_or_else(strange)?;
        *spot = Some(of_length_one(one.embedding).ok_or_else(strange)?);
    }
    let out: Vec<Vec<f32>> = out.into_iter().collect::<Option<_>>().ok_or_else(strange)?;
    if out.iter().any(|v| v.len() != out[0].len()) {
        return Err(strange());
    }
    Ok(out)
}

fn of_length_one(mut v: Vec<f32>) -> Option<Vec<f32>> {
    let l = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if !(2..=8192).contains(&v.len()) || !l.is_finite() || l <= 0.0 {
        return None;
    }
    v.iter_mut().for_each(|x| *x /= l);
    Some(v)
}

/// The same for the pieces of a text: where the server refuses some, they are tried apart, then by their first
/// half; None for what it won't have at all.
fn embed_pieces(s: &Settings, texts: &[String]) -> Result<Vec<Option<Vec<f32>>>, Fail> {
    match embed(s, texts, BATCH_TIME) {
        Ok(v) => Ok(v.into_iter().map(Some).collect()),
        Err(Fail::Texts) if texts.len() > 1 => {
            let (a, b) = texts.split_at(texts.len() / 2);
            let mut v = embed_pieces(s, a)?;
            v.extend(embed_pieces(s, b)?);
            Ok(v)
        }
        Err(Fail::Texts) => {
            // (Is it this text, or would it refuse any?)
            match embed(s, &["A short test.".to_string()], BATCH_TIME) {
                Ok(_) => {}
                Err(Fail::Texts) => return Err(Fail::Refused(Fail::Texts.sentence())),
                Err(e) => return Err(e),
            }
            let half: String = texts[0].chars().take(texts[0].chars().count() / 2).collect();
            match embed(s, &[half], BATCH_TIME) {
                Ok(mut v) => Ok(vec![v.pop()]),
                Err(Fail::Texts) => Ok(vec![None]),
                Err(e) => Err(e),
            }
        }
        Err(e) => Err(e),
    }
}

/// "Test": asks the embedding server with the settings as typed; a sentence.
pub fn try_it(app: &App, n: MeaningSettings) -> Result<String, String> {
    let s = {
        let a = app.accounts.lock().unwrap();
        with_inherited(merged(&a.meaning, n), &a)
    };
    check(&s)?;
    let start = Instant::now();
    let v = embed(&s, &["A short test.".to_string()], Duration::from_secs(20)).map_err(|e| e.sentence())?;
    Ok(format!("It works: {} answered in {} ms, with {} numbers for a text.", endpoint(&s.url)?, start.elapsed().as_millis(), v[0].len()))
}

// ───────────────────────── what is kept ─────────────────────────

/// A file by its real path, or a pad.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
enum What {
    File(PathBuf),
    Pad { owner: String, id: String },
}

/// Which text a file or pad held when it was looked at.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Doc {
    size: u64,
    /// A file's date (nanoseconds), a pad's last change (seconds).
    modified: u64,
    /// The hash of its text.
    text: String,
}

/// The numbers of one text: for each piece where it starts and ends in the text (bytes), and its numbers as
/// one byte each, to be multiplied by the piece's scale.
#[derive(Clone, Debug, Default, PartialEq)]
struct Pieces {
    width: usize,
    spots: Vec<(u32, u32)>,
    scales: Vec<f32>,
    numbers: Vec<i8>,
}

impl Pieces {
    fn add(&mut self, spot: (u32, u32), v: &[f32]) {
        let most = v.iter().fold(0f32, |m, x| m.max(x.abs())).max(f32::MIN_POSITIVE);
        self.width = v.len();
        self.spots.push(spot);
        self.scales.push(most / 127.0);
        self.numbers.extend(v.iter().map(|x| (x / most * 127.0).round() as i8));
    }

    /// How close the closest piece is to the question, and which it is.
    fn closest(&self, q: &[f32]) -> Option<(f32, usize)> {
        if self.width != q.len() {
            return None;
        }
        self.numbers.chunks_exact(self.width).zip(&self.scales).map(|(v, s)| v.iter().zip(q).map(|(a, b)| *a as f32 * b).sum::<f32>() * s).enumerate().map(|(n, x)| (x, n)).max_by(|a, b| a.0.total_cmp(&b.0))
    }

    fn bytes(&self) -> u64 {
        (self.numbers.len() + self.spots.len() * 12) as u64
    }

    fn to_bytes(&self) -> Vec<u8> {
        let mut b = Vec::with_capacity(8 + self.bytes() as usize);
        b.extend((self.spots.len() as u32).to_le_bytes());
        b.extend((self.width as u32).to_le_bytes());
        for ((from, to), s) in self.spots.iter().zip(&self.scales) {
            b.extend(from.to_le_bytes());
            b.extend(to.to_le_bytes());
            b.extend(s.to_le_bytes());
        }
        b.extend(self.numbers.iter().map(|n| *n as u8));
        b
    }

    fn from_bytes(b: &[u8]) -> Option<Pieces> {
        let four = |at: usize| b.get(at..at + 4).map(|x| [x[0], x[1], x[2], x[3]]);
        let (count, width) = (u32::from_le_bytes(four(0)?) as usize, u32::from_le_bytes(four(4)?) as usize);
        if count > MOST_PIECES || width > 8192 || b.len() != 8 + count * 12 + count * width {
            return None;
        }
        let mut p = Pieces { width, ..Pieces::default() };
        for n in 0..count {
            let at = 8 + n * 12;
            p.spots.push((u32::from_le_bytes(four(at)?), u32::from_le_bytes(four(at + 4)?)));
            p.scales.push(f32::from_le_bytes(four(at + 8)?));
        }
        p.numbers = b[8 + count * 12..].iter().map(|n| *n as i8).collect();
        Some(p)
    }
}

/// `list.json`
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct List {
    print: String,
    next: u64,
    /// The hash of a text, and the number of its file.
    texts: Vec<(String, u64)>,
    docs: Vec<(What, Doc)>,
}

#[derive(Default)]
struct Kept {
    loaded: bool,
    print: String,
    next: u64,
    docs: HashMap<What, Doc>,
    texts: HashMap<String, (u64, Arc<Pieces>)>,
    bytes: u64,
    waiting: u64,
    left_files: u64,
    left_pads: u64,
    full: bool,
    trouble: String,
}

/// Why the thread is woken.
#[derive(Default)]
struct Bell {
    /// The settings changed: at once, whatever went wrong before.
    changed: bool,
    /// The index of words read files.
    files: bool,
}

/// In `Search`.
#[derive(Default)]
pub struct Meaning {
    dir: Option<PathBuf>,
    kept: Mutex<Kept>,
    bell: Mutex<Bell>,
    rings: Condvar,
    /// The numbers of the last questions, by the settings' print and the question.
    asked: Mutex<VecDeque<(String, Arc<Vec<f32>>)>>,
    asking: AtomicUsize,
    quiet_until: Mutex<Option<Instant>>,
}

impl Meaning {
    pub fn new(dir: PathBuf) -> Meaning {
        Meaning { dir: Some(dir), ..Meaning::default() }
    }

    /// The settings were changed.
    pub fn changed(&self) {
        *self.quiet_until.lock().unwrap() = None;
        self.bell.lock().unwrap().changed = true;
        self.rings.notify_one();
    }

    /// The index of words is up to date again.
    pub fn files_read(&self) {
        self.bell.lock().unwrap().files = true;
        self.rings.notify_one();
    }

    fn file(&self, n: u64) -> Option<PathBuf> {
        Some(self.dir.as_ref()?.join(format!("{n}.bin")))
    }

    /// Forgets everything, on disk too.
    fn forget(&self) {
        let mut k = self.kept.lock().unwrap();
        *k = Kept { loaded: true, next: k.next, ..Kept::default() };
        if let Some(d) = &self.dir {
            let _ = std::fs::remove_dir_all(d);
        }
    }

    /// Reads what was kept, once; what can't be read is asked for again.
    fn load(&self) {
        let mut k = self.kept.lock().unwrap();
        if k.loaded {
            return;
        }
        k.loaded = true;
        let Some(d) = &self.dir else { return };
        let list: List = crate::sealed::own_read(&d.join("list.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        (k.print, k.next) = (list.print, list.next);
        let known: HashSet<u64> = list.texts.iter().map(|t| t.1).collect();
        for (text, n) in list.texts {
            if let Some(p) = crate::sealed::own_read(&d.join(format!("{n}.bin"))).ok().and_then(|b| Pieces::from_bytes(&b)) {
                k.bytes += p.bytes();
                k.texts.insert(text, (n, Arc::new(p)));
            }
        }
        k.docs = list.docs.into_iter().filter(|(_, d)| k.texts.contains_key(&d.text)).collect();
        // (Files written after the list was: the server stopped in between.)
        for item in std::fs::read_dir(d).into_iter().flatten().flatten() {
            let path = item.path();
            let n = path.file_stem().and_then(|s| s.to_str()).and_then(|s| s.parse::<u64>().ok());
            if path.extension().is_some_and(|e| e == "bin") && n.is_none_or(|n| !known.contains(&n)) {
                let _ = std::fs::remove_file(path);
            }
        }
    }

    /// Drops the numbers of texts no file or pad holds any more, and writes the list.
    fn save(&self) {
        let Some(d) = &self.dir else { return };
        let (list, gone) = {
            let mut k = self.kept.lock().unwrap();
            let held: HashSet<String> = k.docs.values().map(|d| d.text.clone()).collect();
            let gone: Vec<u64> = k.texts.iter().filter(|(t, _)| !held.contains(*t)).map(|(_, (n, _))| *n).collect();
            k.texts.retain(|t, _| held.contains(t));
            k.bytes = k.texts.values().map(|(_, p)| p.bytes()).sum();
            (List { print: k.print.clone(), next: k.next, texts: k.texts.iter().map(|(t, (n, _))| (t.clone(), *n)).collect(), docs: k.docs.iter().map(|(w, d)| (w.clone(), d.clone())).collect() }, gone)
        };
        if make_private_dir(d).is_ok() {
            let _ = write_private(&d.join("list.json"), &serde_json::to_vec(&list).unwrap_or_default());
        }
        for n in gone {
            if let Some(p) = self.file(n) {
                let _ = std::fs::remove_file(p);
            }
        }
    }

    fn take(&self, what: What, doc: Doc, pieces: Pieces) {
        let n = {
            let mut k = self.kept.lock().unwrap();
            k.next += 1;
            k.next
        };
        if let (Some(d), Some(p)) = (&self.dir, self.file(n)) {
            let _ = make_private_dir(d).and_then(|_| write_private(&p, &pieces.to_bytes()));
        }
        let mut k = self.kept.lock().unwrap();
        k.bytes += pieces.bytes();
        k.texts.insert(doc.text.clone(), (n, Arc::new(pieces)));
        k.docs.insert(what, doc);
    }

    pub fn info(&self, app: &App) -> MeaningInfo {
        let on = on(app);
        let in_use = settings_in_use(app);
        let trust = trust_sentence(&in_use);
        let k = self.kept.lock().unwrap();
        if !on {
            // Switched on but not usable: say why (a CA file that can't be read, for one).
            let trouble = if in_use.enabled && crate::search::on(app) { check(&in_use).err().unwrap_or_default() } else { String::new() };
            return MeaningInfo { trouble, trust, ..Default::default() };
        }
        let files = k.docs.keys().filter(|w| matches!(w, What::File(_))).count() as u64;
        let mut i = MeaningInfo { on, files, pads: k.docs.len() as u64 - files, waiting: k.waiting, left_files: k.left_files, left_pads: k.left_pads, bytes: k.bytes, trouble: k.trouble.clone(), notes: Vec::new(), trust };
        if k.full {
            i.notes.push(format!("Full: it keeps at most {} of numbers. The oldest files are left out.", model::human_size(MOST_BYTES)));
        }
        i
    }
}

// ───────────────────────── the thread ─────────────────────────

pub fn start(app: Arc<App>) {
    std::thread::spawn(move || {
        let m = &app.search.meaning;
        let mut failed = 0usize;
        loop {
            let wait = match round(&app) {
                Ok(()) => {
                    failed = 0;
                    None
                }
                Err(()) => {
                    failed += 1;
                    Some(Duration::from_secs(WAITS[(failed - 1).min(WAITS.len() - 1)]))
                }
            };
            let until = Instant::now() + wait.unwrap_or(ROUND);
            let mut b = m.bell.lock().unwrap();
            // (New files don't cut short the wait after a failure; new settings do.)
            while !b.changed && !(b.files && wait.is_none()) {
                let left = until.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    break;
                }
                b = m.rings.wait_timeout(b, left).unwrap().0;
            }
            *b = Bell::default();
        }
    });
}

struct Todo {
    what: What,
    size: u64,
    modified: u64,
}

/// Kept encrypted: the file itself, or whatever is put where it is.
fn file_encrypted(path: &Path) -> bool {
    model::is_sealed_name(path) || model::sealing_of(path) == Some(true)
}

/// Sends what is new or changed, and forgets what is gone. Err: the embedding server failed (said in `trouble`).
fn round(app: &App) -> Result<(), ()> {
    let m = &app.search.meaning;
    if m.dir.is_none() {
        return Ok(());
    }
    let Some(s) = used(app) else {
        let had = { let k = m.kept.lock().unwrap(); !k.loaded || !k.docs.is_empty() || !k.trouble.is_empty() };
        if had {
            m.forget();
        }
        return Ok(());
    };
    m.load();
    let print = print_of(&s);
    if m.kept.lock().unwrap().print != print {
        m.forget();
        m.kept.lock().unwrap().print = print.clone();
    }
    // What there is: the pads first, then the files changed last.
    let (files, ready) = crate::search::known(app);
    let people: Vec<String> = app.accounts.lock().unwrap().users.iter().map(|u| u.id.clone()).collect();
    let mut all: Vec<Todo> = people.iter().flat_map(|u| app.pads.list(u).into_iter().map(|p| Todo { what: What::Pad { owner: u.clone(), id: p.id }, size: p.size, modified: p.changed }).collect::<Vec<_>>()).collect();
    let pads = all.len();
    all.extend(files.into_iter().map(|f| Todo { what: What::File(f.path), size: f.size, modified: f.modified }));
    all[pads..].sort_by_key(|t| std::cmp::Reverse(t.modified));
    let (mut left_files, mut left_pads) = (0, 0);
    if !s.encrypted {
        let sealed_pads = crate::sealed::own_can_seal();
        all.retain(|t| match &t.what {
            What::File(p) if file_encrypted(p) => {
                left_files += 1;
                false
            }
            What::Pad { .. } if sealed_pads => {
                left_pads += 1;
                false
            }
            _ => true,
        });
    }
    let (dropped, todo) = {
        let mut k = m.kept.lock().unwrap();
        (k.left_files, k.left_pads) = (left_files, left_pads);
        let there: HashSet<&What> = all.iter().map(|t| &t.what).collect();
        let before = k.docs.len();
        // (Until the index has looked at every file once, one it doesn't know may still be there.)
        k.docs.retain(|w, _| there.contains(w) || (!ready && matches!(w, What::File(p) if s.encrypted || !file_encrypted(p))));
        let dropped = before != k.docs.len();
        let todo: Vec<Todo> = all.into_iter().filter(|t| k.docs.get(&t.what).is_none_or(|d| d.size != t.size || d.modified != t.modified)).collect();
        (k.waiting, k.full) = (todo.len() as u64, false);
        (dropped, todo)
    };
    let mut saved = Instant::now();
    // (What is gone is written with the rest at the end: a file that moved finds its numbers still there.)
    let mut changed = dropped;
    let mut result = Ok(());
    let now = crate::http::now();
    let mut still = todo.len() as u64;
    let mut later = 0;
    for t in todo {
        // Switched off, or set otherwise, in the meantime: the next round does it.
        if used(app).as_ref() != Some(&s) {
            break;
        }
        // (A pad being typed in is sent when the typing stops.)
        if matches!(t.what, What::Pad { .. }) && now < t.modified + PAD_QUIET {
            later += 1;
            continue;
        }
        still = still.saturating_sub(1);
        let (title, text) = match &t.what {
            What::File(p) => match crate::search::known_text(app, p) {
                Some(text) => (String::new(), text),
                None => continue,
            },
            What::Pad { owner, id } => match app.pads.text(owner, id) {
                Ok(x) => x,
                Err(_) => continue,
            },
        };
        let doc = Doc { size: t.size, modified: t.modified, text: hash(&[&title, &text]) };
        {
            // The same text was sent before: the file moved, or was saved without a change.
            let mut k = m.kept.lock().unwrap();
            if k.texts.contains_key(&doc.text) {
                k.docs.insert(t.what, doc);
                k.waiting = still + later;
                changed = true;
                continue;
            }
            if k.bytes >= MOST_BYTES {
                k.full = true;
                continue;
            }
        }
        match pieces_of(&s, &title, &text) {
            Ok(p) => {
                m.take(t.what, doc, p);
                changed = true;
                let mut k = m.kept.lock().unwrap();
                k.waiting = still + later;
                k.trouble.clear();
            }
            Err(e) => {
                let mut k = m.kept.lock().unwrap();
                k.trouble = e.sentence();
                k.waiting = still + later + 1;
                result = Err(());
                break;
            }
        }
        if saved.elapsed() > SAVE_EVERY {
            m.save();
            saved = Instant::now();
        }
    }
    if changed {
        m.save();
    }
    if result.is_ok() {
        m.kept.lock().unwrap().waiting = later;
    }
    // Switched off while the last text was away: nothing stays.
    if used(app).is_none() {
        m.forget();
    }
    result
}

/// A round now, in this thread (for tests: without the thread).
#[cfg(test)]
pub fn catch_up(app: &App) -> bool {
    round(app).is_ok()
}

fn pieces_of(s: &Settings, title: &str, text: &str) -> Result<Pieces, Fail> {
    let mut spots = cut(text);
    if spots.is_empty() && !title.trim().is_empty() {
        spots.push((0, 0));
    }
    let mut out = Pieces::default();
    for some in spots.chunks(BATCH) {
        // (A pad's title goes with each of its pieces: it says what they are about.)
        let texts: Vec<String> = some.iter().map(|(a, b)| with_prefix(&s.text_prefix, &if title.is_empty() { text[*a..*b].to_string() } else { format!("{title}\n{}", &text[*a..*b]) })).collect();
        for (spot, v) in some.iter().zip(embed_pieces(s, &texts)?) {
            let Some(v) = v else { continue };
            if out.width != 0 && out.width != v.len() {
                return Err(Fail::Away("The embedding server's answers aren't all equally long.".into()));
            }
            out.add((spot.0 as u32, spot.1 as u32), &v);
        }
    }
    Ok(out)
}

/// Where the pieces of a text start and end (bytes): about `PIECE` letters, cut at an empty line, else the end
/// of a line, a sentence or a word. No pieces of nothing.
fn cut(text: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut from = 0;
    while from < text.len() && out.len() < MOST_PIECES {
        let rest = &text[from..];
        let len = match rest.char_indices().nth(PIECE) {
            None => rest.len(),
            Some((most, _)) => {
                let least = rest.char_indices().nth(PIECE / 2).map(|c| c.0).unwrap_or(0);
                let window = &rest[least..most];
                ["\n\n", "\n", ". ", " "].iter().find_map(|end| window.rfind(end).map(|at| least + at + end.len())).unwrap_or(most)
            }
        };
        let piece = &rest[..len];
        let start = from + (piece.len() - piece.trim_start().len());
        if !piece.trim().is_empty() {
            out.push((start, start + piece.trim().len()));
        }
        from += len;
    }
    out
}

// ───────────────────────── answering ─────────────────────────

/// The numbers of a question. None: the embedding server isn't there (or wasn't a moment ago).
fn question(app: &App, s: &Settings, q: &str) -> Option<Arc<Vec<f32>>> {
    let m = &app.search.meaning;
    let key = hash(&[&s.url, &s.model, &s.query_prefix, q]);
    if let Some((_, v)) = m.asked.lock().unwrap().iter().find(|(k, _)| *k == key) {
        return Some(v.clone());
    }
    if m.quiet_until.lock().unwrap().is_some_and(|t| Instant::now() < t) {
        return None;
    }
    struct One<'a>(&'a AtomicUsize);
    impl Drop for One<'_> {
        fn drop(&mut self) {
            self.0.fetch_sub(1, Ordering::Relaxed);
        }
    }
    let before = m.asking.fetch_add(1, Ordering::Relaxed);
    let _one = One(&m.asking);
    if before >= ASKING_MOST {
        return None;
    }
    match embed(s, &[with_prefix(&s.query_prefix, q)], QUESTION_TIME) {
        Ok(mut v) => {
            let v = Arc::new(v.pop()?);
            let mut a = m.asked.lock().unwrap();
            a.push_front((key, v.clone()));
            a.truncate(REMEMBERED);
            Some(v)
        }
        Err(Fail::Texts) => None,
        Err(_) => {
            *m.quiet_until.lock().unwrap() = Some(Instant::now() + QUIET_AFTER);
            None
        }
    }
}

/// What is asked: the words of the search box, without "rating:4".
fn asked(q: &str) -> Option<String> {
    let (words, _) = fileflop_shared::meta::search_words(q);
    let q: String = words.join(" ").chars().take(QUESTION_MOST).collect();
    (q.chars().filter(|c| c.is_alphanumeric()).count() >= 3).then_some(q)
}

/// The closest first, and only those that stand out: the models put everything rather close to everything, each
/// on a scale of its own, so one is measured by how far it is above the middle one. (Of one or two, all.)
fn standing_out<T>(mut found: Vec<(f32, T)>) -> Vec<(f32, T)> {
    found.sort_by(|a, b| b.0.total_cmp(&a.0));
    if found.len() < 3 {
        return found;
    }
    let best = found[0].0;
    let middle = found[found.len() / 2].0;
    let least = best - (best - middle) * 0.5;
    found.retain(|f| f.0 >= least);
    found
}

/// The line a piece starts with, as shown, and its number.
fn line_at(text: &str, spot: (u32, u32)) -> (u32, String) {
    let Some(piece) = text.get(spot.0 as usize..spot.1 as usize) else { return (0, String::new()) };
    let number = text[..spot.0 as usize].matches('\n').count() as u32 + 1;
    (number, shown_line(piece.lines().next().unwrap_or(""), &[]))
}

/// Files of one place of this person about the same as the question: at most `HITS_MOST`, the closest first.
/// `only`: only what is in these folders (or is one of these files), named by their real paths.
pub(crate) fn files(app: &App, user: &User, root: &str, q: &str, only: Option<&[PathBuf]>) -> Result<InsideAnswer, Answer> {
    let p = crate::api::place(app, user, root)?;
    let Some(s) = used(app) else { return Ok(InsideAnswer { on: crate::search::on(app), ..Default::default() }) };
    let mut answer = InsideAnswer { on: true, ready: true, meaning: true, ..Default::default() };
    let Some(q) = asked(q) else { return Ok(answer) };
    let docs: Vec<(PathBuf, Arc<Pieces>)> = {
        let k = app.search.meaning.kept.lock().unwrap();
        answer.ready = k.waiting == 0;
        k.docs
            .iter()
            .filter_map(|(w, d)| match w {
                What::File(path) if path.starts_with(&p.folder) && only.is_none_or(|o| o.iter().any(|b| path.starts_with(b))) => Some((path.clone(), k.texts.get(&d.text)?.1.clone())),
                _ => None,
            })
            .collect()
    };
    if docs.is_empty() {
        return Ok(answer);
    }
    let Some(v) = question(app, &s, &q) else {
        answer.away = true;
        return Ok(answer);
    };
    let found = docs.into_iter().filter(|(path, _)| s.encrypted || !file_encrypted(path)).filter_map(|(path, x)| x.closest(&v).map(|(near, n)| (near, (path, x.spots[n])))).collect();
    for (_, (path, spot)) in standing_out(found).into_iter().take(LOOK_MOST) {
        if answer.hits.len() >= HITS_MOST {
            break;
        }
        let Some((text, made)) = crate::search::seen_text(app, &p, &path) else { continue };
        let Some(entry) = model::Entry::from_path(&path) else { continue };
        let (line, text) = line_at(&text, spot);
        answer.hits.push(InsideHit { entry: p.entry(entry), line: if made { 0 } else { line }, text, by_meaning: true });
    }
    Ok(answer)
}

/// The same of the pads this person has, the ones shared with them too.
pub(crate) fn pads(app: &App, user: &User, q: &str) -> PadAnswer {
    let Some(s) = used(app) else { return PadAnswer::default() };
    let mut answer = PadAnswer { meaning: true, ..Default::default() };
    let Some(q) = asked(q) else { return answer };
    if !s.encrypted && crate::sealed::own_can_seal() {
        return answer;
    }
    let theirs: Vec<(String, String)> = crate::pad_share::list(app, user).into_iter().filter_map(|p| Some((crate::pad_share::access(app, user, &p.id).ok()?.owner, p.id))).collect();
    let docs: Vec<(String, String, Arc<Pieces>)> = {
        let k = app.search.meaning.kept.lock().unwrap();
        theirs.into_iter().filter_map(|(owner, id)| {
            let x = k.texts.get(&k.docs.get(&What::Pad { owner: owner.clone(), id: id.clone() })?.text)?.1.clone();
            Some((owner, id, x))
        }).collect()
    };
    if docs.is_empty() {
        return answer;
    }
    let Some(v) = question(app, &s, &q) else {
        answer.away = true;
        return answer;
    };
    let found = docs.into_iter().filter_map(|(owner, id, x)| x.closest(&v).map(|(near, n)| (near, (owner, id, x.spots[n])))).collect();
    for (_, (owner, id, spot)) in standing_out(found).into_iter().take(HITS_MOST) {
        let Ok((_, text)) = app.pads.text(&owner, &id) else { continue };
        let (line, text) = line_at(&text, spot);
        answer.hits.push(PadHit { id, line, text, by_meaning: true });
    }
    answer
}

#[cfg(test)]
#[path = "meaning_tests.rs"]
mod tests;
