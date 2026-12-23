//! Files encrypted by Fileflop itself, with one key for the whole server (`FILEFLOP_ENCRYPTION_KEY_FILE`).
//! The format is written down for other programs in `docs/ENCRYPTION.md`; this file is what it describes.
//!
//! An encrypted file, called sealed here, is on the storage under its name with `.ffenc` after it:
//!
//!   bytes 0..8     "FFENC1\n\0"
//!   bytes 8..16    the mark of the server's key that locked this file (made from the key, not the key)
//!   bytes 16..32   a random salt
//!   bytes 32..80   the file's own random key, locked: AES-256-GCM with the wrapping key
//!                  HMAC-SHA256(server's key, "fileflop wrap" + salt), a nonce of twelve zero bytes, and
//!                  bytes 0..32 as the data that is checked but not hidden
//!   then           the content in blocks of 64 KiB, each AES-256-GCM with the file's own key and the
//!                  nonce: three zero bytes, the block's number (eight bytes, big end first), then 1 for
//!                  the last block and 0 for the others. Each block is followed by its 16 check bytes.
//!
//! There is always a last block; an empty file is one empty block. So a file cut short, with blocks
//! swapped or left out, or with one changed byte is refused, never shown wrong.
//!
//! Nothing here ever prints, logs or returns a key.

use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::Aes256Gcm;
use base64::Engine;

/// What a sealed file's name ends in on the storage. Fileflop never shows it.
pub const ENDING: &str = crate::model::SEALED_ENDING;
const MAGIC: [u8; 8] = *b"FFENC1\n\0";
/// The content of one block.
pub const BLOCK: usize = crate::model::SEALED_BLOCK as usize;
const TAG: usize = crate::model::SEALED_TAG as usize;
/// Everything before the first block.
pub const HEADER: usize = crate::model::SEALED_HEADER as usize;

pub const KEY_FILE: &str = "FILEFLOP_ENCRYPTION_KEY_FILE";
pub const OLD_KEY_FILES: &str = "FILEFLOP_ENCRYPTION_OLD_KEY_FILES";

pub const NO_KEY: &str = "This server has no encryption key, so it can't encrypt files. An admin gives it one with FILEFLOP_ENCRYPTION_KEY_FILE.";
pub const WRONG_KEY: &str = "This server was started with another encryption key than the one its files were encrypted with, so it encrypts nothing. An admin has to give it the right key.";
pub const OTHER_KEY: &str = "This file is encrypted with a key this server doesn't have.";
pub const BROKEN: &str = "This encrypted file is damaged or was changed. It can't be opened.";
pub const OWN_ENDING: &str = "A name can't end in .ffenc here: Fileflop uses that ending for encrypted files.";

/// The server's key. It has no `Debug`, so it can't end up in an error or the output by accident.
#[derive(Clone)]
pub struct Key {
    bytes: [u8; 32],
    mark: [u8; 8],
}

impl Key {
    pub fn from_bytes(bytes: [u8; 32]) -> Key {
        let mut mark = [0u8; 8];
        mark.copy_from_slice(&crate::s3::hmac(&bytes, b"fileflop key mark")[..8]);
        Key { bytes, mark }
    }

    /// A key as its file holds it: 32 bytes written as base64. Anything else (a sentence, a password) is refused.
    pub fn from_text(text: &str) -> Option<Key> {
        let bytes = base64::engine::general_purpose::STANDARD.decode(text.trim()).ok()?;
        Some(Key::from_bytes(bytes.try_into().ok()?))
    }

    fn wrapper(&self, salt: &[u8]) -> Aes256Gcm {
        let mut data = b"fileflop wrap".to_vec();
        data.extend_from_slice(salt);
        cipher(&crate::s3::hmac(&self.bytes, &data))
    }
}

fn cipher(key: &[u8; 32]) -> Aes256Gcm {
    Aes256Gcm::new_from_slice(key).expect("a key of 32 bytes")
}

/// The nonce of block `n`.
fn nonce(n: u64, last: bool) -> [u8; 12] {
    let mut out = [0u8; 12];
    out[3..11].copy_from_slice(&n.to_be_bytes());
    out[11] = last as u8;
    out
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The keys a server runs with: the one it seals with, and earlier ones it still opens files of.
#[derive(Clone, Default)]
pub struct Keys {
    now: Option<Key>,
    old: Vec<Key>,
    /// The key given isn't the one files were sealed with before: nothing is sealed with it.
    wrong: bool,
}

impl Keys {
    #[cfg(test)]
    pub fn none() -> Keys {
        Keys::default()
    }

    pub fn of(key: Key) -> Keys {
        Keys { now: Some(key), old: Vec::new(), wrong: false }
    }

    /// A new key, with the key of before still given.
    #[cfg(test)]
    pub fn changed(now: Key, before: Key) -> Keys {
        Keys { now: Some(now), old: vec![before], wrong: false }
    }

    /// The key to seal with, or the sentence that says why there is none.
    pub fn for_sealing(&self) -> Result<&Key, &'static str> {
        match &self.now {
            Some(_) if self.wrong => Err(WRONG_KEY),
            Some(k) => Ok(k),
            None => Err(NO_KEY),
        }
    }

    /// (A key was given, it is the wrong one.)
    pub fn state(&self) -> (bool, bool) {
        (self.now.is_some(), self.wrong)
    }

    pub fn has_earlier(&self) -> bool {
        !self.old.is_empty()
    }

    /// Is the key with this mark (as `mark_text` writes it) among the ones given?
    pub fn has_mark(&self, mark: &str) -> bool {
        self.now.iter().chain(self.old.iter()).any(|k| hex(&k.mark) == mark)
    }

    fn find(&self, mark: &[u8]) -> Option<&Key> {
        self.now.iter().chain(self.old.iter()).find(|k| k.mark == mark)
    }

    /// The keys from the files the environment names, checked against the key noted in `config`. An error is
    /// a sentence the start stops with; the lines are for the server's output. Never a key or a file's place.
    pub fn from_files(key_file: Option<&str>, old_files: Option<&str>, config: &Path) -> Result<(Keys, Vec<String>), String> {
        let read = |name: &str, path: &str| -> Result<Key, String> {
            let text = std::fs::read_to_string(path.trim()).map_err(|_| format!("{name} names a file that isn't there or can't be read. Fileflop doesn't start without it."))?;
            Key::from_text(&text).ok_or_else(|| format!("{name} names a file that doesn't hold a key. A key is 32 random bytes written as base64 (made with: openssl rand -base64 32). Fileflop doesn't start."))
        };
        let mut lines = Vec::new();
        let now = match key_file.filter(|p| !p.trim().is_empty()) {
            Some(p) => Some(read(KEY_FILE, p)?),
            None => None,
        };
        let mut old = Vec::new();
        for p in old_files.iter().flat_map(|l| l.split(',')).filter(|p| !p.trim().is_empty()) {
            old.push(read(OLD_KEY_FILES, p)?);
        }
        let note = config.join("encryption.json");
        let noted: Option<String> = std::fs::read_to_string(&note).ok().and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok()).and_then(|v| v.get("key").and_then(|k| k.as_str()).map(str::to_string));
        let mut earlier = earlier_noted(config);
        let write = |key: &Key, earlier: &[String]| {
            let _ = std::fs::create_dir_all(config);
            let _ = std::fs::write(&note, serde_json::json!({ "key": hex(&key.mark), "earlier": earlier }).to_string());
        };
        let mut wrong = false;
        match (&now, noted) {
            (Some(k), None) => write(k, &earlier),
            (Some(k), Some(n)) if n == hex(&k.mark) => {}
            (Some(k), Some(n)) if old.iter().any(|o| hex(&o.mark) == n) => {
                // (Files of the key of before are still here until they are moved to the new one.)
                earlier.retain(|m| *m != n && *m != hex(&k.mark));
                earlier.push(n);
                write(k, &earlier);
                lines.push(format!("{KEY_FILE} holds a new key. New files are encrypted with it; files of the earlier key are still opened while {OLD_KEY_FILES} gives that key."));
            }
            (Some(_), Some(_)) => {
                wrong = true;
                lines.push(format!("{KEY_FILE} holds another key than the one files were encrypted with before. Nothing is encrypted with it, and the files of before can't be opened. Give the key of before; or, when the change is meant, give the key of before as {OLD_KEY_FILES} too."));
            }
            (None, Some(_)) => lines.push(format!("Files were encrypted here before, and no key is given now ({KEY_FILE}). Encrypted files can't be opened and nothing new is encrypted.")),
            (None, None) => {}
        }
        let given = |m: &String| now.iter().chain(old.iter()).any(|k| hex(&k.mark) == *m);
        if now.is_some() && !wrong && earlier.iter().any(|m| !given(m)) {
            lines.push(format!("The key was changed, and files encrypted with the key of before may still be here; that key isn't given now ({OLD_KEY_FILES}), so those files can't be opened. Give it until the control panel's Encryption page says no file needs it."));
        }
        if now.is_some() && !wrong {
            lines.push("Encryption: a key is given. Files are encrypted in the places where it is switched on.".to_string());
        }
        Ok((Keys { now, old, wrong }, lines))
    }
}

// ───────────────────────── sealing ─────────────────────────

/// The first bytes of a sealed file: what it is, the mark of the key, the salt, and the file's own key locked
/// with the server's.
fn head_of(key: &Key, file_key: &[u8; 32], salt: &[u8; 16]) -> io::Result<Vec<u8>> {
    let mut head = Vec::with_capacity(HEADER);
    head.extend_from_slice(&MAGIC);
    head.extend_from_slice(&key.mark);
    head.extend_from_slice(salt);
    let locked = key.wrapper(salt).encrypt(&[0u8; 12].into(), Payload { msg: file_key.as_slice(), aad: &head }).map_err(|_| io::Error::other("couldn't encrypt"))?;
    head.extend_from_slice(&locked);
    Ok(head)
}

/// How a file on the disk stands with this server's keys.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Standing {
    /// It doesn't start as a sealed file does.
    Plain,
    /// Sealed with the key new files are sealed with.
    Now,
    /// Sealed with another key this server was given: opened, and a key change moves it to the new key.
    Earlier([u8; 8]),
    /// Sealed with a key this server doesn't have.
    NoKey([u8; 8]),
    Broken,
    Unreadable,
}

/// Reads the first bytes of `path` and says how it stands. (The rest of the file isn't checked.)
pub fn standing(path: &Path, keys: &Keys) -> Standing {
    let Ok(mut f) = std::fs::File::open(path) else { return Standing::Unreadable };
    let Ok(head) = read_most(&mut f, HEADER) else { return Standing::Unreadable };
    if head.len() < MAGIC.len() || head[..MAGIC.len()] != MAGIC {
        return Standing::Plain;
    }
    if head.len() < HEADER {
        return Standing::Broken;
    }
    let mark: [u8; 8] = head[8..16].try_into().expect("eight bytes");
    let Some(key) = keys.find(&mark) else { return Standing::NoKey(mark) };
    if key.wrapper(&head[16..32]).decrypt(&[0u8; 12].into(), Payload { msg: &head[32..], aad: &head[..32] }).is_err() {
        return Standing::Broken;
    }
    match keys.for_sealing() {
        Ok(now) if now.mark == mark => Standing::Now,
        _ => Standing::Earlier(mark),
    }
}

/// Moves a sealed file to the key new files are sealed with: only its first bytes are written again (the
/// file's own key, locked with the new key), in one write; the content and the file's date stay. Ok(false):
/// nothing to do (not sealed, or with the new key already).
pub fn rewrap(path: &Path, keys: &Keys) -> Result<bool, String> {
    let now = keys.for_sealing().map_err(str::to_string)?;
    let e = |e: io::Error| e.to_string();
    let mut f = std::fs::File::options().read(true).write(true).open(path).map_err(e)?;
    let head = read_most(&mut f, HEADER).map_err(e)?;
    if head.len() < MAGIC.len() || head[..MAGIC.len()] != MAGIC {
        return Ok(false);
    }
    if head.len() < HEADER {
        return Err(BROKEN.into());
    }
    if head[8..16] == now.mark {
        return Ok(false);
    }
    let key = keys.find(&head[8..16]).ok_or(OTHER_KEY)?;
    let file_key = key.wrapper(&head[16..32]).decrypt(&[0u8; 12].into(), Payload { msg: &head[32..], aad: &head[..32] }).map_err(|_| BROKEN)?;
    let file_key: [u8; 32] = file_key.try_into().map_err(|_| BROKEN)?;
    let mut salt = [0u8; 16];
    getrandom::fill(&mut salt).map_err(|_| "no random numbers")?;
    let new = head_of(now, &file_key, &salt).map_err(e)?;
    let modified = f.metadata().and_then(|m| m.modified()).ok();
    f.seek(SeekFrom::Start(0)).map_err(e)?;
    f.write_all(&new).map_err(e)?;
    f.sync_data().map_err(e)?;
    if let Some(at) = modified {
        let _ = f.set_modified(at);
    }
    Ok(true)
}

/// This server's keys (the ones its own files and its places are sealed with).
pub fn server_keys() -> std::sync::Arc<Keys> {
    own_keys()
}

/// The marks of earlier keys that files here may still be sealed with (noted when the key changed, until a
/// check of everything found none), as written in `config/encryption.json`.
pub fn earlier_noted(config: &Path) -> Vec<String> {
    let v: Option<serde_json::Value> = std::fs::read_to_string(config.join("encryption.json")).ok().and_then(|t| serde_json::from_str(&t).ok());
    v.and_then(|v| v.get("earlier").and_then(|e| e.as_array()).map(|a| a.iter().filter_map(|m| m.as_str().map(str::to_string)).collect())).unwrap_or_default()
}

/// Notes which earlier keys are still needed (see `earlier_noted`): only those of `still`.
pub fn note_earlier(config: &Path, still: &[String]) {
    let note = config.join("encryption.json");
    let Some(mut v) = std::fs::read_to_string(&note).ok().and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok()) else { return };
    v["earlier"] = serde_json::json!(still);
    let _ = std::fs::write(&note, v.to_string());
}

pub fn mark_text(mark: &[u8; 8]) -> String {
    hex(mark)
}

/// Seals what is written to it. `finish` must be called: without it the last block is missing and the file
/// is refused when opened.
pub struct SealWriter<W: Write> {
    out: W,
    cipher: Aes256Gcm,
    buf: Vec<u8>,
    n: u64,
}

impl<W: Write> SealWriter<W> {
    pub fn new(out: W, key: &Key) -> io::Result<SealWriter<W>> {
        let (mut file_key, mut salt) = ([0u8; 32], [0u8; 16]);
        getrandom::fill(&mut file_key).map_err(|_| io::Error::other("no random numbers"))?;
        getrandom::fill(&mut salt).map_err(|_| io::Error::other("no random numbers"))?;
        SealWriter::with(out, key, file_key, salt)
    }

    /// With the file's own key and the salt given (tests: so the bytes can be compared).
    fn with(mut out: W, key: &Key, file_key: [u8; 32], salt: [u8; 16]) -> io::Result<SealWriter<W>> {
        out.write_all(&head_of(key, &file_key, &salt)?)?;
        Ok(SealWriter { out, cipher: cipher(&file_key), buf: Vec::with_capacity(BLOCK), n: 0 })
    }

    fn block(&mut self, last: bool) -> io::Result<()> {
        let sealed = self.cipher.encrypt(&nonce(self.n, last).into(), self.buf.as_slice()).map_err(|_| io::Error::other("couldn't encrypt"))?;
        self.out.write_all(&sealed)?;
        self.n += 1;
        self.buf.clear();
        Ok(())
    }

    /// Writes the last block and gives the file back.
    pub fn finish(mut self) -> io::Result<W> {
        self.block(true)?;
        self.out.flush()?;
        Ok(self.out)
    }
}

impl<W: Write> Write for SealWriter<W> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        if data.is_empty() {
            return Ok(0);
        }
        // A full block is only written once more comes: the last block may be a full one.
        if self.buf.len() == BLOCK {
            self.block(false)?;
        }
        let take = (BLOCK - self.buf.len()).min(data.len());
        self.buf.extend_from_slice(&data[..take]);
        Ok(take)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.out.flush()
    }
}

// ───────────────────────── opening ─────────────────────────

/// Why a file wasn't opened.
#[derive(Debug)]
pub enum NotOpened {
    /// It doesn't start as a sealed file does: it is an ordinary file.
    Plain,
    OtherKey,
    Broken,
    Unreadable,
}

impl NotOpened {
    pub fn sentence(&self) -> &'static str {
        match self {
            NotOpened::OtherKey => OTHER_KEY,
            _ => BROKEN,
        }
    }
}

fn read_most<R: Read>(r: &mut R, most: usize) -> io::Result<Vec<u8>> {
    let mut buf = Vec::with_capacity(most);
    r.take(most as u64).read_to_end(&mut buf)?;
    Ok(buf)
}

/// Gives the plain content of a sealed file, from any place in it: only the blocks that are asked for are
/// read, and each is checked before any of it is given.
pub struct OpenReader<R: Read + Seek> {
    inner: R,
    cipher: Aes256Gcm,
    /// How many blocks there are, and how long the stored blocks are together.
    blocks: u64,
    body: u64,
    /// How long the content is, and where in it the next read starts.
    len: u64,
    pos: u64,
    /// The block held in `plain`.
    held: Option<u64>,
    plain: Vec<u8>,
}

const STRIDE: u64 = (BLOCK + TAG) as u64;

impl<R: Read + Seek> OpenReader<R> {
    /// Reads the first bytes and the first block, so a wrong key or a damaged start is known at once.
    pub fn open(mut inner: R, keys: &Keys) -> Result<OpenReader<R>, NotOpened> {
        let stored = inner.seek(SeekFrom::End(0)).map_err(|_| NotOpened::Unreadable)?;
        inner.seek(SeekFrom::Start(0)).map_err(|_| NotOpened::Unreadable)?;
        let head = read_most(&mut inner, HEADER).map_err(|_| NotOpened::Unreadable)?;
        if head.len() < MAGIC.len() || head[..MAGIC.len()] != MAGIC {
            return Err(NotOpened::Plain);
        }
        if head.len() < HEADER {
            return Err(NotOpened::Broken);
        }
        let key = keys.find(&head[8..16]).ok_or(NotOpened::OtherKey)?;
        let file_key = key.wrapper(&head[16..32]).decrypt(&[0u8; 12].into(), Payload { msg: &head[32..], aad: &head[..32] }).map_err(|_| NotOpened::Broken)?;
        let file_key: [u8; 32] = file_key.try_into().map_err(|_| NotOpened::Broken)?;
        // The blocks must add up: full ones, then one that holds at least its check bytes.
        let body = stored - HEADER as u64;
        let len = plain_size(stored).ok_or(NotOpened::Broken)?;
        let rest = body % STRIDE;
        if rest != 0 && rest < TAG as u64 {
            return Err(NotOpened::Broken);
        }
        let mut r = OpenReader { inner, cipher: cipher(&file_key), blocks: body.div_ceil(STRIDE), body, len, pos: 0, held: None, plain: Vec::new() };
        r.hold(0).map_err(|e| if e.kind() == io::ErrorKind::InvalidData { NotOpened::Broken } else { NotOpened::Unreadable })?;
        Ok(r)
    }

    /// How long the content is.
    pub fn len(&self) -> u64 {
        self.len
    }

    /// Reads and checks block `n`.
    fn hold(&mut self, n: u64) -> io::Result<()> {
        let broken = || io::Error::new(io::ErrorKind::InvalidData, BROKEN);
        if n >= self.blocks {
            return Err(broken());
        }
        let last = n == self.blocks - 1;
        let want = if last { self.body - n * STRIDE } else { STRIDE };
        self.inner.seek(SeekFrom::Start(HEADER as u64 + n * STRIDE))?;
        let stored = read_most(&mut self.inner, want as usize)?;
        if stored.len() as u64 != want {
            return Err(broken());
        }
        self.plain = self.cipher.decrypt(&nonce(n, last).into(), stored.as_slice()).map_err(|_| broken())?;
        self.held = Some(n);
        Ok(())
    }
}

impl<R: Read + Seek> Read for OpenReader<R> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if self.pos >= self.len || out.is_empty() {
            return Ok(0);
        }
        let n = self.pos / BLOCK as u64;
        if self.held != Some(n) {
            self.hold(n)?;
        }
        let at = (self.pos % BLOCK as u64) as usize;
        if at >= self.plain.len() {
            return Err(io::Error::new(io::ErrorKind::InvalidData, BROKEN));
        }
        let take = (self.plain.len() - at).min(out.len());
        out[..take].copy_from_slice(&self.plain[at..at + take]);
        self.pos += take as u64;
        Ok(take)
    }
}

impl<R: Read + Seek> Seek for OpenReader<R> {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let pos = match to {
            SeekFrom::Start(n) => Some(n),
            SeekFrom::End(d) => self.len.checked_add_signed(d),
            SeekFrom::Current(d) => self.pos.checked_add_signed(d),
        };
        self.pos = pos.ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "before the start"))?;
        Ok(self.pos)
    }
}

/// A file of either kind, read as its content.
pub enum AnyFile {
    Plain(std::fs::File),
    Sealed(Box<OpenReader<io::BufReader<std::fs::File>>>),
}

impl Read for AnyFile {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        match self {
            AnyFile::Plain(f) => f.read(out),
            AnyFile::Sealed(r) => r.read(out),
        }
    }
}

impl Seek for AnyFile {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        match self {
            AnyFile::Plain(f) => f.seek(to),
            AnyFile::Sealed(r) => r.seek(to),
        }
    }
}

// ───────────────────────── files in folders on the disk ─────────────────────────
//
// In which folders sealed files are known is kept with the naming of files (`model::set_sealed_roots`, said
// by accounts.rs); the keys of the server that said so are kept here. So every spot that reads or writes a
// person's file asks by the path alone.

static KEYS: std::sync::RwLock<Vec<(u64, std::sync::Arc<Keys>)>> = std::sync::RwLock::new(Vec::new());

/// This server among the ones in this program (one, or one per test with its own data folder).
pub fn owner() -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    crate::store::data_dir().hash(&mut h);
    h.finish().max(1)
}

/// The keys this server opens and seals the files in its folders with.
pub fn set_keys(keys: Keys) {
    set_keys_of(owner(), keys)
}

/// The same for the server (or the test) known as `owner` in `model::set_sealed_roots`.
pub fn set_keys_of(owner: u64, keys: Keys) {
    let mut all = KEYS.write().unwrap_or_else(|e| e.into_inner());
    all.retain(|(o, _)| *o != owner);
    all.push((owner, std::sync::Arc::new(keys)));
}

/// The keys for a path: those of the server whose folder it is in; none anywhere else.
fn keys_at(path: &Path) -> std::sync::Arc<Keys> {
    let owner = crate::model::sealing_at(path).map(|(o, _)| o);
    let all = KEYS.read().unwrap_or_else(|e| e.into_inner());
    all.iter().find(|(o, _)| Some(*o) == owner).map(|(_, k)| k.clone()).unwrap_or_default()
}

impl AnyFile {
    pub fn mark(&self) -> Option<String> {
        let file = match self {
            Self::Plain(f) => f,
            Self::Sealed(reader) => reader.inner.get_ref(),
        };
        crate::parts::mark_of(&file.metadata().ok()?)
    }
}

/// Opens a file of a place as its content, and says how long that is. A file is opened as a sealed one only
/// when its name says so, in a folder where sealed files are known (`model::is_sealed_name`), and it starts
/// as one; any other file is given as it is.
pub fn open_any(path: &Path) -> Result<(AnyFile, u64), NotOpened> {
    if crate::model::is_sealed_name(path) {
        match open_path(path, &keys_at(path)) {
            Ok((r, len)) => return Ok((AnyFile::Sealed(Box::new(r)), len)),
            Err(NotOpened::Plain) => {}
            Err(e) => return Err(e),
        }
    }
    let file = std::fs::File::open(path).map_err(|_| NotOpened::Unreadable)?;
    let len = file.metadata().map_err(|_| NotOpened::Unreadable)?.len();
    Ok((AnyFile::Plain(file), len))
}

/// The whole content of a file of either kind, when it is at most `most` bytes long.
pub fn read_any(path: &Path, most: u64) -> Result<Vec<u8>, NotOpened> {
    let (mut f, len) = open_any(path)?;
    if len > most {
        return Err(NotOpened::Unreadable);
    }
    let mut out = Vec::with_capacity(len as usize);
    f.read_to_end(&mut out).map_err(|e| if e.kind() == io::ErrorKind::InvalidData { NotOpened::Broken } else { NotOpened::Unreadable })?;
    Ok(out)
}

/// Where a new file that people will see as `shown` is written: with the ending where new files are
/// sealed. Refused where the server has no key to seal with (never written readable instead), and for a
/// name that ends in `.ffenc` where sealed files are opened (a sealed file brought in from elsewhere would
/// be opened as if this server had made it).
pub fn target(shown: &Path) -> Result<PathBuf, String> {
    let Some(encrypt) = crate::model::sealing_of(shown) else { return Ok(shown.to_path_buf()) };
    let name = shown.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    if name.ends_with(ENDING) {
        return Err(OWN_ENDING.into());
    }
    if !encrypt {
        return Ok(shown.to_path_buf());
    }
    keys_at(shown).for_sealing().map_err(str::to_string)?;
    Ok(shown.with_file_name(format!("{name}{ENDING}")))
}

/// A file being written, sealed or as it is.
pub enum Writer {
    Plain(std::fs::File),
    Sealed(Box<SealWriter<io::BufWriter<std::fs::File>>>),
}

impl Write for Writer {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        match self {
            Writer::Plain(f) => f.write(data),
            Writer::Sealed(w) => w.write(data),
        }
    }
    fn flush(&mut self) -> io::Result<()> {
        match self {
            Writer::Plain(f) => f.flush(),
            Writer::Sealed(w) => w.flush(),
        }
    }
}

impl Writer {
    /// Must be called: a sealed file is only whole with its last block.
    pub fn finish(self) -> io::Result<()> {
        self.end(false)
    }

    /// The same, and the file is on the disk for sure before this answers.
    pub fn finish_kept(self) -> io::Result<()> {
        self.end(true)
    }

    fn end(self, kept: bool) -> io::Result<()> {
        let file = match self {
            Writer::Plain(mut f) => {
                f.flush()?;
                f
            }
            Writer::Sealed(w) => w.finish()?.into_inner().map_err(|e| e.into_error())?,
        };
        if kept {
            file.sync_all()?;
        }
        Ok(())
    }
}

/// Starts writing the file at `at`, which is or will become the file `stored` (the same path, or a file
/// written beside it or in scratch space and then moved there): sealed when `stored` is a sealed file's name.
pub fn create(at: &Path, stored: &Path) -> Result<Writer, String> {
    let room = |e: io::Error| e.to_string();
    if !crate::model::is_sealed_name(stored) {
        return Ok(Writer::Plain(std::fs::File::create(at).map_err(room)?));
    }
    let keys = keys_at(stored);
    let key = keys.for_sealing().map_err(str::to_string)?;
    let file = std::fs::File::create(at).map_err(room)?;
    Ok(Writer::Sealed(Box::new(SealWriter::new(io::BufWriter::new(file), key).map_err(room)?)))
}

/// After a file was written at `stored`: the other kind of the same name goes (see `model::sealed_twin`), so
/// a name is there once.
pub fn settle(stored: &Path) {
    if crate::model::sealing_of(stored).is_some() {
        if let Some(twin) = crate::model::sealed_twin(stored).filter(|t| t.symlink_metadata().map(|m| m.is_file()).unwrap_or(false)) {
            // (The small pictures kept of a readable file go with it.)
            crate::thumbs::forget(&twin, crate::store::cache_path().as_deref());
            let _ = std::fs::remove_file(twin);
        }
    }
}

/// Writes a whole new file that people will see as `shown`; gives where it is.
pub fn write(shown: &Path, content: &[u8]) -> Result<PathBuf, String> {
    let stored = target(shown)?;
    let done = (|| {
        let mut w = create(&stored, &stored)?;
        w.write_all(content).map_err(|e| e.to_string())?;
        w.finish().map_err(|e| e.to_string())
    })();
    if let Err(e) = done {
        let _ = std::fs::remove_file(&stored);
        return Err(e);
    }
    settle(&stored);
    Ok(stored)
}

/// Copies one file to `to`, which already has the name it must have there: as it is when both are the same
/// kind, opened or sealed on the way when not.
pub fn copy_one(from: &Path, to: &Path) -> Result<(), String> {
    let e = |e: io::Error| e.to_string();
    let done = match (crate::model::is_sealed_name(from), crate::model::is_sealed_name(to)) {
        (true, false) => (|| {
            let (mut r, _) = open_any(from).map_err(|e| e.sentence().to_string())?;
            let mut w = std::fs::File::create(to).map_err(e)?;
            io::copy(&mut r, &mut w).map_err(e)?;
            Ok(())
        })(),
        (false, true) => (|| {
            let mut r = std::fs::File::open(from).map_err(e)?;
            let mut w = create(to, to)?;
            io::copy(&mut r, &mut w).map_err(e)?;
            w.finish().map_err(e)
        })(),
        _ => std::fs::copy(from, to).map(|_| ()).map_err(e),
    };
    if done.is_err() {
        let _ = std::fs::remove_file(to);
    }
    done
}

// ───────────────────────── what Fileflop keeps itself ─────────────────────────
//
// The notes about files, comments, collections, pads, the small pictures and the words kept for searching, the
// accounts and settings: sealed under their own names (no ending) whenever this server has a key to seal with,
// and told apart by how a file starts. A file that is sealed and can't be opened is never written over: with
// the key back, it is all there again.

fn own_keys() -> std::sync::Arc<Keys> {
    let owner = owner();
    let all = KEYS.read().unwrap_or_else(|e| e.into_inner());
    all.iter().find(|(o, _)| *o == owner).map(|(_, k)| k.clone()).unwrap_or_default()
}

/// Does this server seal what it keeps itself? When not, nothing made from a sealed file (a small picture,
/// its words for searching) is kept: it would be readable.
pub fn own_can_seal() -> bool {
    own_keys().for_sealing().is_ok()
}

/// One of Fileflop's own files as its content, and how long that is. Never for a person's file: this opens
/// by how the file starts, not by where it is.
pub fn own_open(path: &Path) -> Result<(AnyFile, u64), NotOpened> {
    match open_path(path, &own_keys()) {
        Ok((r, len)) => Ok((AnyFile::Sealed(Box::new(r)), len)),
        Err(NotOpened::Plain) => {
            let file = std::fs::File::open(path).map_err(|_| NotOpened::Unreadable)?;
            let len = file.metadata().map_err(|_| NotOpened::Unreadable)?.len();
            Ok((AnyFile::Plain(file), len))
        }
        Err(e) => Err(e),
    }
}

/// The whole of one of Fileflop's own files. `Unreadable`: it isn't there.
pub fn own_read(path: &Path) -> Result<Vec<u8>, NotOpened> {
    let (mut f, len) = own_open(path)?;
    let mut out = Vec::with_capacity(len as usize);
    f.read_to_end(&mut out).map_err(|e| if e.kind() == io::ErrorKind::InvalidData { NotOpened::Broken } else { NotOpened::Unreadable })?;
    Ok(out)
}

pub fn own_text(path: &Path) -> Option<String> {
    String::from_utf8(own_read(path).ok()?).ok()
}

/// The text of one of Fileflop's own files. Ok(None): there is no file. An error (in words a person
/// understands) when there is one that can't be read now: it must then not be written over.
pub fn own_text_checked(path: &Path) -> Result<Option<String>, String> {
    if let Err(e) = std::fs::symlink_metadata(path) {
        return if e.kind() == io::ErrorKind::NotFound { Ok(None) } else { Err(format!("it can't be read ({e})")) };
    }
    let bytes = own_read(path).map_err(|e| match e {
        NotOpened::Unreadable | NotOpened::Plain => "it can't be read".to_string(),
        e => e.sentence().to_string(),
    })?;
    String::from_utf8(bytes).map(Some).map_err(|_| "it isn't text".to_string())
}

/// How long the content of one of Fileflop's own files is (0 when it isn't there).
pub fn own_len(path: &Path) -> u64 {
    let stored = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    if starts_sealed(path) {
        plain_size(stored).unwrap_or(0)
    } else {
        stored
    }
}

/// What to write so that `at` holds `content`: sealed when this server has a key to seal with, as it is when
/// it has none. Refused when the file that is at `at` now is sealed and can't be opened (see above).
pub fn own_bytes(at: &Path, content: &[u8]) -> Result<Vec<u8>, String> {
    let keys = own_keys();
    if starts_sealed(at) {
        if let Err(e) = open_path(at, &keys) {
            return Err(format!("{} What is kept there wasn't changed.", e.sentence()));
        }
    }
    let Ok(key) = keys.for_sealing() else { return Ok(content.to_vec()) };
    let mut w = SealWriter::new(Vec::with_capacity(content.len() + HEADER + TAG), key).map_err(|e| e.to_string())?;
    w.write_all(content).map_err(|e| e.to_string())?;
    w.finish().map_err(|e| e.to_string())
}

/// Puts a file Fileflop made itself (a playable copy, playable.rs) at `to`: sealed while it is copied when this
/// server has a key to seal with, else moved there as it is. `from` is gone afterwards either way.
pub fn own_keep_file(from: &Path, to: &Path) -> Result<(), String> {
    let keys = own_keys();
    let Ok(key) = keys.for_sealing() else {
        return std::fs::rename(from, to).map_err(|e| e.to_string());
    };
    let beside = to.with_extension("sealing");
    let made = (|| {
        let mut r = io::BufReader::new(std::fs::File::open(from)?);
        let mut w = SealWriter::new(io::BufWriter::new(std::fs::File::create(&beside)?), key)?;
        io::copy(&mut r, &mut w)?;
        w.finish()?.into_inner().map_err(|e| e.into_error())?.sync_all()?;
        std::fs::rename(&beside, to)
    })();
    let _ = std::fs::remove_file(from);
    if made.is_err() {
        let _ = std::fs::remove_file(&beside);
    }
    made.map_err(|e| e.to_string())
}

/// As `own_write`, a file only Fileflop's own user can read.
pub fn own_write_private(path: &Path, content: &[u8]) -> Result<(), String> {
    let bytes = own_bytes(path, content)?;
    fileflop_shared::meta::write_beside(path, &bytes, true)
}

/// Writes one of Fileflop's own files: beside it first, then in its place (a full disk or a crash never
/// leaves half of it).
pub fn own_write(path: &Path, content: &[u8]) -> Result<(), String> {
    let bytes = own_bytes(path, content)?;
    fileflop_shared::meta::write_beside(path, &bytes, false)
}

/// Is this one of Fileflop's own files that is sealed and can't be opened now? Then what it holds isn't
/// known, and nothing that would have to be noted in it is done.
pub fn own_blocked(path: &Path) -> bool {
    starts_sealed(path) && open_path(path, &own_keys()).is_err()
}

/// Seals one of Fileflop's own files in place when it is still readable. True: it was sealed now.
fn own_seal_file(path: &Path) -> bool {
    let is_file = std::fs::symlink_metadata(path).map(|m| m.is_file()).unwrap_or(false);
    if !is_file || starts_sealed(path) {
        return false;
    }
    std::fs::read(path).ok().is_some_and(|bytes| own_write(path, &bytes).is_ok())
}

/// At a start with a key to seal with: what Fileflop kept readable until now is sealed, so that all of it
/// needs the key from here on (and a later start without the key is noticed, see `Accounts::load_checked`).
/// `files`: single files; `folders`: everything below them. Gives how many were sealed. Nothing is done by a
/// server that can't seal.
pub fn seal_own(files: &[PathBuf], folders: &[PathBuf]) -> usize {
    if !own_can_seal() {
        return 0;
    }
    let mut n = files.iter().filter(|f| own_seal_file(f)).count();
    let mut stack: Vec<PathBuf> = folders.to_vec();
    while let Some(d) = stack.pop() {
        for item in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let path = item.path();
            match std::fs::symlink_metadata(&path) {
                Ok(md) if md.is_dir() => stack.push(path),
                Ok(md) if md.is_file() => n += own_seal_file(&path) as usize,
                _ => {}
            }
        }
    }
    n
}

/// Seals every readable file below `dir` where new files are sealed, in place: the sealed one is written
/// beside it, then the readable one goes. Fileflop's own folders, links and files that are sealed already are
/// left alone (the trash is not). Gives how many were sealed; stops at the first that can't be.
pub fn seal_tree(dir: &Path) -> Result<usize, String> {
    let mut n = 0;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for item in std::fs::read_dir(&d).map_err(|e| e.to_string())?.flatten() {
            let path = item.path();
            if crate::model::is_own(&item.file_name().to_string_lossy()) {
                // (Of Fileflop's own folder only the trash holds people's files.)
                let trash = path.join("trash");
                if d == dir && trash.is_dir() {
                    stack.push(trash);
                }
                continue;
            }
            let Ok(md) = std::fs::symlink_metadata(&path) else { continue };
            if md.is_dir() {
                stack.push(path);
            } else if md.is_file() && !crate::model::is_sealed_name(&path) && crate::model::sealing_of(&path) == Some(true) {
                let to = target(&path)?;
                copy_one(&path, &to)?;
                crate::thumbs::forget(&path, crate::store::cache_path().as_deref());
                std::fs::remove_file(&path).map_err(|e| e.to_string())?;
                n += 1;
            }
        }
    }
    Ok(n)
}

/// A readable copy of a file for a helper program, under the name people see, in the system's temporary
/// folder (memory in the image's deployments); it goes when this goes. A file that isn't sealed is given
/// as it is, with no copy.
pub struct PlainCopy {
    pub path: PathBuf,
    dir: Option<PathBuf>,
}

impl Drop for PlainCopy {
    fn drop(&mut self) {
        if let Some(dir) = &self.dir {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

/// The most a readable copy may hold: helper programs get no bigger sealed file.
pub const PLAIN_COPY_MOST: u64 = 300 * 1024 * 1024;

pub fn plain_copy(path: &Path) -> Result<PlainCopy, NotOpened> {
    if !crate::model::is_sealed_name(path) || !starts_sealed(path) {
        return Ok(PlainCopy { path: path.to_path_buf(), dir: None });
    }
    let (mut r, len) = open_any(path)?;
    if len > PLAIN_COPY_MOST {
        return Err(NotOpened::Unreadable);
    }
    let mut id = [0u8; 12];
    getrandom::fill(&mut id).map_err(|_| NotOpened::Unreadable)?;
    let dir = std::env::temp_dir().join(format!("fileflop-open-{}", id.iter().map(|b| format!("{b:02x}")).collect::<String>()));
    let made = (|| {
        let mut b = std::fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut b, 0o700);
        b.create(&dir)?;
        let to = dir.join(crate::model::shown_name(path));
        let mut w = std::fs::File::create(&to)?;
        io::copy(&mut r, &mut w)?;
        Ok::<_, io::Error>(to)
    })();
    match made {
        Ok(to) => Ok(PlainCopy { path: to, dir: Some(dir) }),
        Err(_) => {
            let _ = std::fs::remove_dir_all(&dir);
            Err(NotOpened::Unreadable)
        }
    }
}

// ───────────────────────── sizes, names and whole files ─────────────────────────

/// How long the content of a sealed file is, from its size on the storage. None: too short to be one.
pub fn plain_size(stored: u64) -> Option<u64> {
    crate::model::sealed_plain_size(stored)
}

/// The name shown for a stored name that ends in `.ffenc`; None for any other name.
pub fn shown_name(stored: &str) -> Option<&str> {
    stored.strip_suffix(ENDING).filter(|n| !n.is_empty())
}

/// Whether a file starts as a sealed file does.
pub fn starts_sealed(path: &Path) -> bool {
    let mut start = [0u8; 8];
    std::fs::File::open(path).and_then(|mut f| f.read_exact(&mut start)).is_ok() && start == MAGIC
}

/// A sealed file on this computer, as its plain content and how long that is.
pub fn open_path(path: &Path, keys: &Keys) -> Result<(OpenReader<io::BufReader<std::fs::File>>, u64), NotOpened> {
    let file = std::fs::File::open(path).map_err(|_| NotOpened::Unreadable)?;
    let reader = OpenReader::open(io::BufReader::new(file), keys)?;
    let len = reader.len();
    Ok((reader, len))
}

/// Writes the plain content of the sealed file `from` to the new file `to`. Nothing is left when it fails.
pub fn open_file(from: &Path, to: &Path, keys: &Keys) -> Result<u64, NotOpened> {
    let (mut reader, _) = open_path(from, keys)?;
    let mut out = std::fs::OpenOptions::new().write(true).create_new(true).open(to).map_err(|_| NotOpened::Unreadable)?;
    match io::copy(&mut reader, &mut out).and_then(|n| out.flush().map(|()| n)) {
        Ok(n) => Ok(n),
        Err(e) => {
            drop(out);
            let _ = std::fs::remove_file(to);
            Err(if e.kind() == io::ErrorKind::InvalidData { NotOpened::Broken } else { NotOpened::Unreadable })
        }
    }
}

// ───────────────────────── the way out without a server ─────────────────────────

const USAGE: &str = "fileflop --decrypt --key-file <key file> <from> <to>\n  <from>: an encrypted file, or a folder (everything in it, folders in folders too)\n  <to>:   where the readable copy is written; it must not be there yet";

/// `fileflop --decrypt`: writes readable copies of sealed files, with no server running. In a folder, files
/// that aren't sealed are copied as they are. The number the program ends with: 0 when everything was done.
pub fn tool(args: &[String]) -> i32 {
    let mut key_file = None;
    let mut rest: Vec<&String> = Vec::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--decrypt" => {}
            "--key-file" => key_file = it.next(),
            _ => rest.push(a),
        }
    }
    let (Some(key_file), [from, to]) = (key_file, rest.as_slice()) else {
        eprintln!("{USAGE}");
        return 2;
    };
    let Some(key) = std::fs::read_to_string(key_file).ok().and_then(|t| Key::from_text(&t)) else {
        eprintln!("fileflop: the key file can't be read or doesn't hold a key (32 random bytes written as base64).");
        return 2;
    };
    let keys = Keys { now: Some(key), old: Vec::new(), wrong: false };
    let (from, to) = (PathBuf::from(from), PathBuf::from(to));
    if to.symlink_metadata().is_ok() {
        eprintln!("fileflop: \"{}\" is there already. Nothing is written over.", to.display());
        return 2;
    }
    let mut done = (0u64, 0u64, 0u64);
    let ok = match from.symlink_metadata() {
        Ok(md) if md.is_dir() => out_folder(&from, &to, &keys, &mut done),
        Ok(md) if md.is_file() => out_file(&from, &to, &keys, &mut done, false),
        _ => {
            eprintln!("fileflop: \"{}\" isn't a file or a folder.", from.display());
            return 2;
        }
    };
    eprintln!("fileflop: {} decrypted, {} copied as they were, {} not done", done.0, done.1, done.2);
    if ok && done.2 == 0 {
        0
    } else {
        1
    }
}

/// One file: opened when it is sealed; copied when it isn't and `copy_plain` says so.
fn out_file(from: &Path, to: &Path, keys: &Keys, done: &mut (u64, u64, u64), copy_plain: bool) -> bool {
    match open_file(from, to, keys) {
        Ok(_) => {
            done.0 += 1;
            true
        }
        Err(NotOpened::Plain) if copy_plain => {
            let copied = std::fs::copy(from, to).is_ok();
            if copied {
                done.1 += 1;
            } else {
                done.2 += 1;
                eprintln!("fileflop: couldn't copy \"{}\"", from.display());
            }
            copied
        }
        Err(e) => {
            let _ = std::fs::remove_file(to);
            done.2 += 1;
            let why = match e {
                NotOpened::Plain => "it isn't an encrypted file",
                NotOpened::OtherKey => "it was encrypted with another key",
                NotOpened::Broken => "it is damaged or was changed",
                NotOpened::Unreadable => "it can't be read, or its copy can't be written",
            };
            eprintln!("fileflop: \"{}\": {why}", from.display());
            false
        }
    }
}

fn out_folder(from: &Path, to: &Path, keys: &Keys, done: &mut (u64, u64, u64)) -> bool {
    if std::fs::create_dir(to).is_err() {
        eprintln!("fileflop: couldn't make the folder \"{}\"", to.display());
        done.2 += 1;
        return false;
    }
    let Ok(entries) = std::fs::read_dir(from) else {
        eprintln!("fileflop: couldn't read the folder \"{}\"", from.display());
        done.2 += 1;
        return false;
    };
    let mut ok = true;
    let mut entries: Vec<_> = entries.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let name = e.file_name().to_string_lossy().to_string();
        // (Links are left out: they could lead anywhere.)
        let Ok(md) = e.path().symlink_metadata() else { continue };
        if md.is_dir() {
            ok &= out_folder(&e.path(), &to.join(&name), keys, done);
        } else if md.is_file() {
            let sealed = shown_name(&name).filter(|_| starts_sealed(&e.path()));
            let target = to.join(sealed.unwrap_or(&name));
            if target.symlink_metadata().is_ok() {
                eprintln!("fileflop: \"{}\" and a file of the same name without .ffenc are both there: the encrypted one is left out", e.path().display());
                done.2 += 1;
                ok = false;
                continue;
            }
            ok &= out_file(&e.path(), &target, keys, done, true);
        }
    }
    ok
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(n: u8) -> Key {
        Key::from_bytes([n; 32])
    }

    fn seal(data: &[u8], k: &Key) -> Vec<u8> {
        let mut w = SealWriter::new(Vec::new(), k).unwrap();
        // (In uneven pieces, as a body arrives.)
        for piece in data.chunks(70_001) {
            w.write_all(piece).unwrap();
        }
        w.finish().unwrap()
    }

    fn open(stored: &[u8], keys: &Keys) -> Result<Vec<u8>, NotOpened> {
        let mut r = OpenReader::open(io::Cursor::new(stored), keys)?;
        let mut out = Vec::new();
        r.read_to_end(&mut out).map_err(|_| NotOpened::Broken)?;
        // From the end backwards in odd steps: the same content, whatever the order of reading.
        let mut again = vec![0u8; out.len()];
        let mut at = out.len();
        while at > 0 {
            let from = at.saturating_sub(50_021);
            r.seek(SeekFrom::Start(from as u64)).unwrap();
            r.read_exact(&mut again[from..at]).map_err(|_| NotOpened::Broken)?;
            at = from;
        }
        assert!(again == out, "read backwards");
        assert_eq!(r.seek(SeekFrom::End(0)).unwrap(), out.len() as u64);
        Ok(out)
    }

    fn content(len: usize) -> Vec<u8> {
        (0..len).map(|i| (i * 7 + i / 251) as u8).collect()
    }

    #[test]
    fn what_is_sealed_opens_again_at_every_size_around_a_block() {
        let keys = Keys::of(key(1));
        for len in [0, 1, 15, 16, BLOCK - 1, BLOCK, BLOCK + 1, 2 * BLOCK - 1, 2 * BLOCK, 2 * BLOCK + 1, 3 * BLOCK + 12345] {
            let plain = content(len);
            let stored = seal(&plain, &key(1));
            assert_eq!(open(&stored, &keys).unwrap(), plain, "{len} bytes");
            assert_eq!(plain_size(stored.len() as u64), Some(len as u64), "the size of {len} bytes from the stored size");
            if len > 64 {
                assert!(!stored.windows(32).any(|w| w == &plain[16..48]), "nothing of the content is readable");
            }
        }
        assert_eq!(seal(b"", &key(1)).len(), HEADER + TAG, "an empty file is one empty block");
        assert_eq!((plain_size(0), plain_size(HEADER as u64), plain_size(HEADER as u64 + 15)), (None, None, None));
    }

    #[test]
    fn the_same_content_never_gives_the_same_bytes() {
        let (a, b) = (seal(b"the same", &key(1)), seal(b"the same", &key(1)));
        assert_ne!(a[16..], b[16..]);
        assert_eq!(a[..16], b[..16], "the start and the key's mark");
    }

    #[test]
    fn a_changed_cut_or_shuffled_file_is_refused() {
        let keys = Keys::of(key(1));
        let plain = content(3 * BLOCK + 100);
        let stored = seal(&plain, &key(1));
        let stride = BLOCK + TAG;
        // One changed bit anywhere: the first bytes, the locked key, the first block, a later block, the end.
        for at in [9, 20, 40, HEADER + 5, HEADER + stride + 5, stored.len() - 1] {
            let mut s = stored.clone();
            s[at] ^= 1;
            assert!(open(&s, &keys).is_err(), "a changed byte at {at}");
        }
        // Cut: to the first bytes alone, in the middle of a block, at the edge of a block, one byte short.
        for len in [HEADER, HEADER + 100, HEADER + stride, HEADER + 2 * stride, stored.len() - 1] {
            assert!(open(&stored[..len], &keys).is_err(), "cut to {len} bytes");
        }
        assert!(matches!(open(&stored[..40], &keys), Err(NotOpened::Broken)));
        // Two blocks swapped, a block left out, a block twice, something after the end.
        let block = |n: usize| stored[HEADER + n * stride..HEADER + (n + 1) * stride].to_vec();
        let with = |blocks: Vec<Vec<u8>>| [stored[..HEADER].to_vec(), blocks.concat(), stored[HEADER + 3 * stride..].to_vec()].concat();
        assert!(open(&with(vec![block(1), block(0), block(2)]), &keys).is_err(), "swapped");
        assert!(open(&with(vec![block(0), block(2)]), &keys).is_err(), "one left out");
        assert!(open(&with(vec![block(0), block(1), block(1), block(2)]), &keys).is_err(), "one twice");
        assert!(open(&[stored.clone(), vec![0u8; 20]].concat(), &keys).is_err(), "more after the end");
        // The blocks of one file under the start of another.
        let other = seal(&plain, &key(1));
        assert!(open(&[other[..HEADER].to_vec(), stored[HEADER..].to_vec()].concat(), &keys).is_err());
    }

    #[test]
    fn another_key_no_key_and_an_ordinary_file() {
        let stored = seal(b"for one key only", &key(1));
        assert!(matches!(open(&stored, &Keys::of(key(2))), Err(NotOpened::OtherKey)));
        assert!(matches!(open(&stored, &Keys::none()), Err(NotOpened::OtherKey)));
        // An earlier key still opens; sealing is done with the one of now.
        let keys = Keys { now: Some(key(2)), old: vec![key(1)], wrong: false };
        assert_eq!(open(&stored, &keys).unwrap(), b"for one key only");
        assert!(keys.for_sealing().is_ok_and(|k| k.mark == key(2).mark));
        for plain in [&b""[..], b"short", b"FFENC1 but not quite the start", &content(500)] {
            assert!(matches!(open(plain, &Keys::of(key(1))), Err(NotOpened::Plain)));
        }
        assert_eq!(Keys::none().for_sealing().err(), Some(NO_KEY));
    }

    /// The format, byte for byte. These bytes were also made and opened by another program (Python's
    /// `cryptography`, following docs/ENCRYPTION.md): when this test has to change, the format changed.
    #[test]
    fn the_format_is_what_the_documentation_says() {
        let k = Key::from_bytes(std::array::from_fn(|i| i as u8));
        let mut w = SealWriter::with(Vec::new(), &k, [0x42; 32], [0x24; 16]).unwrap();
        w.write_all(b"Fileflop keeps this readable only with the key.\n").unwrap();
        let stored = w.finish().unwrap();
        assert_eq!(hex(&stored), KNOWN);
        assert_eq!(open(&stored, &Keys::of(k)).unwrap(), b"Fileflop keeps this readable only with the key.\n");
    }

    const KNOWN: &str = "4646454e43310a00f82def476ea0b0292424242424242424242424242424242405db610458e7f428194f78188459fffe2ef38b6f7db2be1a4d00c87397343c042871807bd7ffc0075eeab7044f097b5e0ee2b871b937fcd569aca1ea10874305af1bdace88bc8ee368bc85f89b5659325dbe2c4c30f088612ade151b36a6cb655f75876848df8b9c58a06e960793d452";

    #[test]
    fn a_key_is_32_bytes_as_base64_and_nothing_else() {
        let text = base64::engine::general_purpose::STANDARD.encode([7u8; 32]);
        assert!(Key::from_text(&format!("{text}\n")).is_some_and(|k| k.mark == key(7).mark));
        for bad in ["", "correct horse battery staple", "c2hvcnQ=", &base64::engine::general_purpose::STANDARD.encode([7u8; 33]), &hex(&[7u8; 32])] {
            assert!(Key::from_text(bad).is_none(), "{bad:?}");
        }
        assert_ne!(key(1).mark, key(2).mark);
    }

    #[test]
    fn the_key_of_before_is_remembered_and_another_one_seals_nothing() {
        let d = std::env::temp_dir().join(format!("fileflop-sealed-keys-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let file = |name: &str, n: u8| {
            let p = d.join(name);
            std::fs::write(&p, base64::engine::general_purpose::STANDARD.encode([n; 32])).unwrap();
            p.to_string_lossy().to_string()
        };
        let (one, two) = (file("one", 1), file("two", 2));
        let config = d.join("config");
        // No key, nothing before: nothing to say.
        let (k, lines) = Keys::from_files(None, None, &config).unwrap();
        assert!(k.for_sealing().is_err() && lines.is_empty());
        // The first key is noted (its mark, never the key).
        let (k, _) = Keys::from_files(Some(&one), None, &config).unwrap();
        assert!(k.for_sealing().is_ok());
        let noted = std::fs::read_to_string(config.join("encryption.json")).unwrap();
        assert!(noted.contains(&hex(&key(1).mark)) && !noted.contains(&base64::engine::general_purpose::STANDARD.encode([1u8; 32])));
        // Another key by mistake: nothing is sealed, and it is said.
        let (k, lines) = Keys::from_files(Some(&two), None, &config).unwrap();
        assert_eq!(k.for_sealing().err(), Some(WRONG_KEY));
        assert!(lines.iter().any(|l| l.contains("another key")), "{lines:?}");
        // No key any more: said too.
        let (_, lines) = Keys::from_files(None, None, &config).unwrap();
        assert!(lines.iter().any(|l| l.contains("no key is given")), "{lines:?}");
        // A change that is meant: the old key beside the new one.
        let (k, _) = Keys::from_files(Some(&two), Some(&one), &config).unwrap();
        assert!(k.for_sealing().is_ok_and(|x| x.mark == key(2).mark));
        assert!(open(&seal(b"old", &key(1)), &k).is_ok());
        let (k, _) = Keys::from_files(Some(&two), None, &config).unwrap();
        assert!(k.for_sealing().is_ok(), "the new key is the noted one now");
        // A file that isn't there, or holds no key: the start stops, without the file's place or content.
        let e = Keys::from_files(Some("/nowhere/key"), None, &config).err().unwrap();
        assert!(e.contains(KEY_FILE) && e.contains("doesn't start") && !e.contains("/nowhere"), "{e}");
        std::fs::write(d.join("bad"), "not a key").unwrap();
        let e = Keys::from_files(Some(&d.join("bad").to_string_lossy()), None, &config).err().unwrap();
        assert!(e.contains("doesn't hold a key") && !e.contains("not a key"), "{e}");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_tool_gets_a_folder_out_without_a_server() {
        let d = std::env::temp_dir().join(format!("fileflop-sealed-tool-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("in/sub")).unwrap();
        std::fs::write(d.join("key"), base64::engine::general_purpose::STANDARD.encode([1u8; 32])).unwrap();
        std::fs::write(d.join("other-key"), base64::engine::general_purpose::STANDARD.encode([2u8; 32])).unwrap();
        let big = content(BLOCK + 77);
        std::fs::write(d.join("in/report.txt.ffenc"), seal(b"the report", &key(1))).unwrap();
        std::fs::write(d.join("in/sub/big.bin.ffenc"), seal(&big, &key(1))).unwrap();
        std::fs::write(d.join("in/sub/plain.txt"), b"never sealed").unwrap();
        std::fs::write(d.join("in/sub/named.ffenc"), b"only the name").unwrap();
        let s = |p: &str| d.join(p).to_string_lossy().to_string();
        let run = |key: &str, from: &str, to: &str| tool(&["--decrypt".into(), "--key-file".into(), s(key), s(from), s(to)]);
        assert_eq!(run("key", "in", "out"), 0);
        assert_eq!(std::fs::read(d.join("out/report.txt")).unwrap(), b"the report");
        assert_eq!(std::fs::read(d.join("out/sub/big.bin")).unwrap(), big);
        assert_eq!(std::fs::read(d.join("out/sub/plain.txt")).unwrap(), b"never sealed");
        assert_eq!(std::fs::read(d.join("out/sub/named.ffenc")).unwrap(), b"only the name", "an ordinary file that only has the ending");
        // Never over something that is there; one file; the wrong key leaves nothing behind.
        assert_eq!(run("key", "in", "out"), 2);
        assert_eq!(run("key", "in/report.txt.ffenc", "one.txt"), 0);
        assert_eq!(std::fs::read(d.join("one.txt")).unwrap(), b"the report");
        assert_eq!(run("other-key", "in/report.txt.ffenc", "two.txt"), 1);
        assert!(!d.join("two.txt").exists());
        assert_eq!(run("other-key", "in", "out2"), 1);
        assert!(!d.join("out2/report.txt").exists() && d.join("out2/sub/plain.txt").exists());
        assert_eq!(tool(&["--decrypt".into(), s("in"), s("out3")]), 2, "no key file named");
        let _ = std::fs::remove_dir_all(&d);
    }
}
