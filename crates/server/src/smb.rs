//! Browsing and changing files on a Windows or Samba share (an "SMB mount"), with the `smb` crate: SMB 2
//! and 3 only (it has no SMB 1 at all), NTLM, every signed-in session signed (or encrypted when the server
//! wants it), no guest access.
//!
//! Every public function blocks and keeps nothing between calls: it connects, signs in, opens the share,
//! does its one thing, and closes. Call them on a background thread.
//!
//! Nothing is logged or printed here. Errors are short plain sentences that never hold the password or
//! what the server said. Everything the server sends (names most of all) is treated as untrusted.

use std::fmt;
use std::fs;
use std::io::{self, Read};
use std::path::Path;
use std::time::Duration;

use fileflop_shared::api::SmbForm;
use smb::{Client, ClientConfig, ConnectionConfig, CreateOptions, Dialect, Directory, FileAccessMask, FileAttributes, FileCreateArgs, FileDispositionInformation, FileFullDirectoryInformation, FileRenameInformation, Resource, ResourceHandle, Status, UncPath};

use crate::remote::{clean_name, part_path, path_parts, PartFile, RemoteEntry};

pub const DEFAULT_PORT: u16 = 445;
/// Connecting, signing in, and every answer.
pub const TIMEOUT_SECONDS: u64 = 15;
/// What one read or write moves: the most every SMB 2 server takes.
const BLOCK: usize = 64 * 1024;
/// A folder lists at most this many names.
const MOST_ENTRIES: usize = 100_000;
/// Seconds from 1601 (where Windows counts from) to 1970.
const FROM_1601: u64 = 11_644_473_600;

/// Which server, which share and folder in it, and who signs in.
#[derive(Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Target {
    pub server: String,
    /// 0 means `DEFAULT_PORT`.
    pub port: u16,
    pub share: String,
    /// Folder in the share that is the top of the mount, parts separated by '/'; "" is the share itself.
    pub dir: String,
    pub domain: String,
    pub user: String,
    pub password: String,
    /// Storage a member added: the server connects only to addresses outside this network (remote.rs).
    /// Set where the mount is handed out (`Accounts::remote_mounts_for`), never kept.
    #[serde(skip)]
    pub outside_only: bool,
}

impl fmt::Debug for Target {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // (The password is never printed.)
        f.debug_struct("Target").field("server", &self.server).field("port", &self.port).field("share", &self.share).field("dir", &self.dir).field("domain", &self.domain).field("user", &self.user).finish_non_exhaustive()
    }
}

const NO_SERVER: &str = "Fill in the server's name, for example files.example.org.";
const BAD_SERVER: &str = "Write the server's name without smb:// or \\\\ in front, for example files.example.org.";
const BAD_PORT: &str = "The port is a number, usually 445.";
const NO_SHARE_NAME: &str = "Fill in the share's name.";
const BAD_SHARE: &str = "The share's name can't have \\ / : * ? \" < > | in it.";
const BAD_DIR: &str = "The folder in the share can't be used: no \"..\" or \".\" parts, and none of : * ? \" < > |.";
const NO_USER: &str = "Fill in the user name (guest access isn't used).";
const BAD_LOGIN: &str = "The domain, user name or password has a character that can't be sent.";

const REFUSED_LOGIN: &str = "The SMB server refused the user name or password.";
const LOCKED_OUT: &str = "The SMB server says this account is locked out after too many wrong passwords.";
const SWITCHED_OFF: &str = "The SMB server says this account is switched off.";
const EXPIRED: &str = "The SMB server says this account's password has expired or must be changed first.";
const RESTRICTED: &str = "The SMB server says this account may not sign in from here or at this time.";
const NO_NTLM: &str = "The SMB server doesn't take this kind of sign-in (NTLM is switched off there).";
const TWO_DOMAINS: &str = "Write the domain once: in its own field, or in front of the user name as DOMAIN\\user.";
const NO_SHARE: &str = "The SMB server has no share of that name.";
const NOT_ALLOWED: &str = "The SMB server says you are not allowed to do that.";
const GONE: &str = "That file or folder isn't there any more.";
const TAKEN: &str = "There is a file or folder of that name already.";
const NOT_EMPTY: &str = "That folder isn't empty.";
const INTO_ITSELF: &str = "A folder can't be moved into itself.";
const IN_USE: &str = "That file is open somewhere else. Try again later.";
const NO_ROOM: &str = "The SMB server has no room left for that.";
const NOT_FOUND_HOST: &str = "The SMB server's address can't be found.";
const CANT_REACH: &str = "The SMB server can't be reached.";
const TOO_SLOW: &str = "The SMB server took too long to answer.";
const LOST: &str = "The connection to the SMB server was lost.";
const NO_SMB2: &str = "The server doesn't speak SMB 2 or 3 (the old SMB 1 isn't used).";
const BAD_NAME: &str = "That name can't be used on an SMB share.";
const NO_NAME: &str = "No file or folder was named.";
const CANT_SAVE: &str = "Could not save the file on this computer.";
const CANT_READ: &str = "Could not read the file on this computer.";

/// Characters Windows never has in a name (and ':' would name a stream of a file).
fn bad_char(c: char) -> bool {
    matches!(c, ':' | '*' | '?' | '"' | '<' | '>' | '|' | '\\') || c.is_control()
}

impl Target {
    pub fn from_form(f: &SmbForm) -> Result<Target, String> {
        let server = f.server.trim().to_string();
        if server.is_empty() {
            return Err(NO_SERVER.into());
        }
        if !server.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':' | '[' | ']')) {
            return Err(BAD_SERVER.into());
        }
        let port = if f.port.trim().is_empty() { DEFAULT_PORT } else { f.port.trim().parse().ok().filter(|p| *p != 0).ok_or_else(|| BAD_PORT.to_string())? };
        let share = f.share.trim().trim_matches(|c| c == '/' || c == '\\').to_string();
        if share.is_empty() {
            return Err(NO_SHARE_NAME.into());
        }
        if share.chars().any(|c| bad_char(c) || c == '/') {
            return Err(BAD_SHARE.into());
        }
        // (Either slash between the parts of the folder.)
        let dir = f.dir.trim().replace('\\', "/");
        let parts = path_parts(&dir).filter(|p| p.iter().all(|part| !part.chars().any(bad_char))).ok_or_else(|| BAD_DIR.to_string())?;
        let dir = parts.join("/");
        let (mut domain, mut user) = (f.domain.trim().to_string(), f.user.trim().to_string());
        // (`DOMAIN\user`, as Windows writes it, is the domain and the user.)
        if let Some((d, u)) = user.split_once('\\').map(|(d, u)| (d.trim().to_string(), u.trim().to_string())) {
            if !domain.is_empty() && !domain.eq_ignore_ascii_case(&d) {
                return Err(TWO_DOMAINS.into());
            }
            (domain, user) = (d, u);
        }
        // (A pasted password often brings the end of its line along.)
        let password = f.password.trim_end_matches(['\r', '\n']).to_string();
        if user.is_empty() {
            return Err(NO_USER.into());
        }
        if domain.chars().chain(user.chars()).any(|c| c.is_control() || c == '\\') || password.chars().any(char::is_control) {
            return Err(BAD_LOGIN.into());
        }
        Ok(Target { server, port, share, dir, domain, user, password, outside_only: false })
    }

    fn port(&self) -> u16 {
        if self.port == 0 {
            DEFAULT_PORT
        } else {
            self.port
        }
    }
}

/// Where it is, as the control panel shows it: "smb://server/share/folder". Never the password.
pub fn place(t: &Target) -> String {
    let port = if t.port() == DEFAULT_PORT { String::new() } else { format!(":{}", t.port()) };
    let dir = if t.dir.is_empty() { String::new() } else { format!("/{}", t.dir) };
    format!("smb://{}{port}/{}{dir}", t.server, t.share)
}

/// The path inside the share (parts separated by '\') of a mount path; "" is the top of the share.
fn share_path(t: &Target, path: &str) -> Result<String, String> {
    let parts = path_parts(path).filter(|p| p.iter().all(|part| !part.chars().any(bad_char))).ok_or_else(|| BAD_NAME.to_string())?;
    let mut all: Vec<&str> = t.dir.split('/').filter(|p| !p.is_empty()).collect();
    all.extend(parts);
    Ok(all.join("\\"))
}

/// Like `share_path`, for a file or folder inside the mount: the top itself is refused.
fn item_path(t: &Target, path: &str) -> Result<String, String> {
    if path_parts(path).is_none_or(|p| p.is_empty()) {
        return Err(if path_parts(path).is_none() { BAD_NAME } else { NO_NAME }.into());
    }
    share_path(t, path)
}

// ---------------------------------------------------------------------------------------------
// The public operations
// ---------------------------------------------------------------------------------------------

/// The folders and files in a folder. ".", ".." and names that `clean_name` changes are left out.
pub fn list(t: &Target, path: &str) -> Result<Vec<RemoteEntry>, String> {
    let folder = share_path(t, path)?;
    let c = Conn::open(t)?;
    let no = "The SMB server could not list that folder.";
    let dir = c.client.create_file(&c.at(&folder), &FileCreateArgs::make_list_dir()).map_err(|e| said(e, no))?;
    let Resource::Directory(dir) = dir else {
        return Err(GONE.into());
    };
    let mut out = Vec::new();
    let found = (|| {
        for e in Directory::query::<FileFullDirectoryInformation>(&dir, "*").map_err(|e| said(e, no))? {
            let e = e.map_err(|e| said(e, no))?;
            let name = e.file_name.to_string();
            let Some(clean) = clean_name(&name).filter(|n| *n == name) else { continue };
            let is_dir = e.file_attributes.directory();
            let modified = e.last_write_time.since_epoch().as_secs().checked_sub(FROM_1601);
            out.push(RemoteEntry { name: clean, is_dir, size: if is_dir { 0 } else { e.end_of_file }, modified });
            if out.len() >= MOST_ENTRIES {
                break;
            }
        }
        Ok::<(), String>(())
    })();
    let _ = dir.close();
    found.map(|()| out)
}

/// Fetches a file into `to`, through a ".part" file. Returns the number of bytes.
pub fn download(t: &Target, path: &str, to: &Path) -> Result<u64, String> {
    let item = item_path(t, path)?;
    let part = part_path(to).ok_or_else(|| CANT_SAVE.to_string())?;
    let c = Conn::open(t)?;
    let no = "That file could not be fetched from the SMB server.";
    let file = c.client.create_file(&c.at(&item), &FileCreateArgs::make_open_existing(FileAccessMask::new().with_generic_read(true))).map_err(|e| said(e, no))?;
    let Resource::File(file) = file else {
        let _ = handle(&file).close();
        return Err(no.into());
    };
    let fetched = (|| {
        let mut out = PartFile::create(part).map_err(|_| CANT_SAVE.to_string())?;
        let mut buffer = vec![0u8; BLOCK];
        let mut bytes = 0u64;
        loop {
            let count = file.read_block(&mut buffer, bytes, None, false).map_err(|e| io_said(&e, no))?;
            if count == 0 {
                break;
            }
            out.write(&buffer[..count]).map_err(|_| CANT_SAVE.to_string())?;
            bytes += count as u64;
        }
        out.finish(to).map_err(|_| CANT_SAVE.to_string())?;
        Ok(bytes)
    })();
    let _ = file.close();
    fetched
}

/// Sends a local file, replacing a file of that name. A send that breaks off leaves no half file.
pub fn upload(t: &Target, from: &Path, path: &str) -> Result<u64, String> {
    let item = item_path(t, path)?;
    let mut local = fs::File::open(from).ok().filter(|f| f.metadata().map(|m| m.is_file()).unwrap_or(false)).ok_or_else(|| CANT_READ.to_string())?;
    let c = Conn::open(t)?;
    let no = "The SMB server did not take the file. You may not be allowed to put files there.";
    let file = c.client.create_file(&c.at(&item), &FileCreateArgs::make_overwrite(FileAttributes::new(), CreateOptions::new().with_non_directory_file(true))).map_err(|e| said(e, no))?;
    let Resource::File(file) = file else {
        let _ = handle(&file).close();
        return Err(no.into());
    };
    let sent = (|| {
        let mut buffer = vec![0u8; BLOCK];
        let mut bytes = 0u64;
        loop {
            let count = match local.read(&mut buffer) {
                Ok(0) => break,
                Ok(n) => n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => return Err(CANT_READ.to_string()),
            };
            let mut done = 0;
            while done < count {
                let n = file.write_block(&buffer[done..count], bytes + done as u64, None).map_err(|e| io_said(&e, no))?;
                if n == 0 {
                    return Err(LOST.into());
                }
                done += n;
            }
            bytes += count as u64;
        }
        Ok(bytes)
    })();
    if sent.is_err() {
        let _ = file.set_info(FileDispositionInformation::default());
    }
    let _ = file.close();
    sent
}

pub fn make_dir(t: &Target, path: &str) -> Result<(), String> {
    let item = item_path(t, path)?;
    let c = Conn::open(t)?;
    let made = c.client.create_file(&c.at(&item), &FileCreateArgs::make_create_new(FileAttributes::new().with_directory(true), CreateOptions::new().with_directory_file(true)));
    let made = made.map_err(|e| said(e, "The SMB server could not make that folder."))?;
    let _ = handle(&made).close();
    Ok(())
}

/// Removes a file, or a folder that is empty.
pub fn remove(t: &Target, path: &str, is_dir: bool) -> Result<(), String> {
    let item = item_path(t, path)?;
    let c = Conn::open(t)?;
    let no = if is_dir { "The SMB server could not remove that folder." } else { "The SMB server could not remove that file." };
    let r = c.client.create_file(&c.at(&item), &FileCreateArgs::make_open_existing(FileAccessMask::new().with_delete(true).with_file_read_attributes(true))).map_err(|e| said(e, no))?;
    let h = handle(&r);
    let done = h.set_info(FileDispositionInformation::default()).map_err(|e| said(e, no));
    let closed = h.close().map_err(|e| said(e, no));
    done.and(closed)
}

/// Renames, or moves to another folder of the mount. Nothing that is there is replaced.
pub fn rename(t: &Target, from: &str, to: &str) -> Result<(), String> {
    let old = item_path(t, from)?;
    let new = item_path(t, to)?;
    if old == new {
        return Ok(());
    }
    if new.starts_with(&format!("{old}\\")) {
        return Err(INTO_ITSELF.into());
    }
    let c = Conn::open(t)?;
    let no = "The SMB server could not rename that.";
    let r = c.client.create_file(&c.at(&old), &FileCreateArgs::make_open_existing(FileAccessMask::new().with_delete(true).with_file_read_attributes(true))).map_err(|e| said(e, no))?;
    let h = handle(&r);
    let done = h.set_info(FileRenameInformation { replace_if_exists: false.into(), root_directory: 0, file_name: new.as_str().into() }).map_err(|e| said(e, no));
    let _ = h.close();
    done
}

// ---------------------------------------------------------------------------------------------
// One conversation with the server
// ---------------------------------------------------------------------------------------------

fn handle(r: &Resource) -> &ResourceHandle {
    match r {
        Resource::File(f) => f,
        Resource::Directory(d) => d,
        Resource::Pipe(p) => p,
    }
}

/// A signed-in connection to the share; closed (its threads ended) when dropped.
struct Conn {
    client: Client,
    share: UncPath,
}

impl Conn {
    fn open(t: &Target) -> Result<Conn, String> {
        let limit = Duration::from_secs(TIMEOUT_SECONDS);
        // (Looked up here, with a time limit: the crate would wait as long as the system does. A name can
        // have several addresses, "localhost" both ::1 and 127.0.0.1: the next is tried when one can't be
        // reached at all.)
        let addresses = crate::ftp::resolve(&t.server, t.port(), limit).ok_or_else(|| NOT_FOUND_HOST.to_string())?;
        // (Only the addresses checked here are connected to.)
        let addresses = crate::remote::reachable(addresses, t.outside_only)?;
        let mut failed = NOT_FOUND_HOST.to_string();
        for address in addresses.into_iter().take(4) {
            match Conn::open_at(t, address.ip(), limit) {
                Err(e) if e == CANT_REACH => failed = e,
                done => return done,
            }
        }
        Err(failed)
    }

    fn open_at(t: &Target, ip: std::net::IpAddr, limit: Duration) -> Result<Conn, String> {
        let mut config = ConnectionConfig::default();
        config.port = Some(t.port());
        config.timeout = Some(limit);
        config.smb2_only_negotiate = true;
        config.min_dialect = Some(Dialect::Smb0202);
        config.allow_unsigned_guest_access = false;
        config.disable_notifications = true;
        config.auth_methods.kerberos = false;
        config.auth_methods.ntlm = true;
        let client = Client::new(ClientConfig { connection: config, ..Default::default() });
        let host = match ip {
            std::net::IpAddr::V4(ip) => ip.to_string(),
            std::net::IpAddr::V6(ip) => format!("[{ip}]"),
        };
        let share = UncPath::new(&host).and_then(|u| u.with_share(&t.share)).map_err(|_| BAD_SHARE.to_string())?;
        let user = if t.domain.is_empty() { t.user.clone() } else { format!("{}\\{}", t.domain, t.user) };
        let conn = Conn { client, share };
        conn.client.share_connect(&conn.share, &user, t.password.clone()).map_err(signing_in)?;
        Ok(conn)
    }

    /// The share's path of `path` inside it ("" is the share itself).
    fn at(&self, path: &str) -> UncPath {
        if path.is_empty() {
            self.share.clone()
        } else {
            self.share.clone().with_path(path)
        }
    }
}

impl Drop for Conn {
    fn drop(&mut self) {
        let _ = self.client.close();
    }
}

fn status_of(e: &smb::Error) -> Option<u32> {
    match e {
        smb::Error::UnexpectedMessageStatus(s) | smb::Error::ReceivedErrorMessage(s, _) => Some(*s),
        _ => None,
    }
}

/// What went wrong while connecting and signing in.
fn signing_in(e: smb::Error) -> String {
    match &e {
        // (A refused password can come back unsigned, which the crate refuses as such.)
        smb::Error::InvalidMessage(_) | smb::Error::SignatureVerificationFailed | smb::Error::SspiError(_) => REFUSED_LOGIN.into(),
        smb::Error::NegotiationError(_) | smb::Error::UnexpectedMessageCommand(_) => NO_SMB2.into(),
        _ => said(e, CANT_REACH),
    }
}

/// The sentence for an error; `what` when the server simply said no.
fn said(e: smb::Error, what: &str) -> String {
    use smb::transport::TransportError as T;
    if let Some(s) = status_of(&e) {
        return match s {
            x if x == Status::LogonFailure as u32 => REFUSED_LOGIN,
            x if x == Status::UserAccountLockedOut as u32 => LOCKED_OUT,
            // Account disabled; its time has run out.
            0xC000_0072 | 0xC000_0193 => SWITCHED_OFF,
            // Password expired; password must change.
            0xC000_0071 | 0xC000_0224 => EXPIRED,
            // Account restricted; not at these hours; not from this computer; this kind of sign-in not granted.
            0xC000_006E | 0xC000_006F | 0xC000_0070 | 0xC000_015B => RESTRICTED,
            // NTLM blocked.
            0xC000_0418 => NO_NTLM,
            x if x == Status::AccessDenied as u32 => NOT_ALLOWED,
            x if x == Status::BadNetworkName as u32 => NO_SHARE,
            x if x == Status::ObjectNameNotFound as u32 || x == Status::ObjectPathNotFound as u32 => GONE,
            x if x == Status::ObjectNameCollision as u32 => TAKEN,
            x if x == Status::DirectoryNotEmpty as u32 => NOT_EMPTY,
            x if x == Status::SharingViolation as u32 => IN_USE,
            x if x == Status::ObjectNameInvalid as u32 => BAD_NAME,
            // Disk full, quota exceeded.
            0xC000_007F | 0xC000_0044 => NO_ROOM,
            _ => what,
        }
        .into();
    }
    match e {
        smb::Error::TransportError(T::Timeout(_)) | smb::Error::OperationTimeout(..) => TOO_SLOW.into(),
        smb::Error::TransportError(T::IoError(io)) | smb::Error::IoError(io) => io_kind(&io).into(),
        smb::Error::TransportError(T::NotConnected) | smb::Error::ConnectionStopped => LOST.into(),
        _ => what.into(),
    }
}

/// A read or write's error: the crate keeps its own error inside the `io::Error`.
fn io_said(e: &io::Error, what: &str) -> String {
    use std::error::Error;
    if let Some(inner) = e.get_ref().and_then(|i| i.downcast_ref::<smb::Error>()) {
        if let Some(s) = status_of(inner) {
            return said(smb::Error::UnexpectedMessageStatus(s), what);
        }
        if let Some(io) = inner.source().and_then(|s| s.downcast_ref::<io::Error>()) {
            return io_kind(io).into();
        }
    }
    io_kind(e).into()
}

fn io_kind(e: &io::Error) -> &'static str {
    match e.kind() {
        io::ErrorKind::ConnectionRefused | io::ErrorKind::HostUnreachable | io::ErrorKind::NetworkUnreachable | io::ErrorKind::AddrNotAvailable => CANT_REACH,
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => TOO_SLOW,
        _ => LOST,
    }
}

#[cfg(test)]
mod tests {
    /// Against a real share, by hand: `FILEFLOP_TRY_SMB_SERVER`, `_SHARE`, `_DOMAIN`, `_USER`, `_PASSWORD` (and
    /// `_DIR`), then `cargo test -p fileflop-server try_a_real_share -- --ignored --nocapture`. Says how many
    /// names the folder holds, or the sentence a person would see. Never part of the usual tests.
    #[test]
    #[ignore]
    fn try_a_real_share() {
        let v = |n: &str| std::env::var(format!("FILEFLOP_TRY_SMB_{n}")).unwrap_or_default();
        let t = super::Target { server: v("SERVER"), port: 0, share: v("SHARE"), dir: v("DIR"), domain: v("DOMAIN"), user: v("USER"), password: v("PASSWORD"), outside_only: false };
        match super::list(&t, "") {
            Ok(all) => println!("TRY: listed {} names", all.len()),
            Err(e) => println!("TRY: refused: {e}"),
        }
    }

    use super::*;

    fn form() -> SmbForm {
        SmbForm { server: "files.example.org".into(), share: "team".into(), user: "alice".into(), password: "made-up-password".into(), ..Default::default() }
    }

    #[test]
    fn the_form_is_checked() {
        let t = Target::from_form(&SmbForm { dir: "\\office\\2026\\".into(), port: "4450".into(), ..form() }).unwrap();
        assert_eq!((t.dir.as_str(), t.port), ("office/2026", 4450));
        assert_eq!(Target::from_form(&form()).unwrap().port(), DEFAULT_PORT);
        assert_eq!(Target::from_form(&SmbForm { server: String::new(), ..form() }).unwrap_err(), NO_SERVER);
        assert_eq!(Target::from_form(&SmbForm { server: "\\\\files".into(), ..form() }).unwrap_err(), BAD_SERVER);
        assert_eq!(Target::from_form(&SmbForm { port: "lots".into(), ..form() }).unwrap_err(), BAD_PORT);
        assert_eq!(Target::from_form(&SmbForm { share: "a:b".into(), ..form() }).unwrap_err(), BAD_SHARE);
        assert_eq!(Target::from_form(&SmbForm { dir: "a/../b".into(), ..form() }).unwrap_err(), BAD_DIR);
        assert_eq!(Target::from_form(&SmbForm { user: String::new(), ..form() }).unwrap_err(), NO_USER);
        // `DOMAIN\user` in the user's field is the domain and the user; two different domains are refused.
        let t = Target::from_form(&SmbForm { domain: String::new(), user: " EXAMPLE\\alice ".into(), password: "pw\r\n".into(), ..form() }).unwrap();
        assert_eq!((t.domain.as_str(), t.user.as_str(), t.password.as_str()), ("EXAMPLE", "alice", "pw"));
        assert!(Target::from_form(&SmbForm { domain: "example".into(), user: "EXAMPLE\\alice".into(), ..form() }).is_ok());
        assert_eq!(Target::from_form(&SmbForm { domain: "other".into(), user: "EXAMPLE\\alice".into(), ..form() }).unwrap_err(), TWO_DOMAINS);
        assert_eq!(Target::from_form(&SmbForm { user: "a\\b\\c".into(), domain: String::new(), ..form() }).unwrap_err(), BAD_LOGIN);
        assert_eq!(Target::from_form(&SmbForm { password: "a\nb".into(), ..form() }).unwrap_err(), BAD_LOGIN);
    }

    #[test]
    fn paths_stay_inside_the_folder_of_the_mount() {
        let t = Target::from_form(&SmbForm { dir: "office".into(), ..form() }).unwrap();
        assert_eq!(share_path(&t, "").unwrap(), "office");
        assert_eq!(share_path(&t, "/a//b.txt").unwrap(), "office\\a\\b.txt");
        assert_eq!(item_path(&t, "/").unwrap_err(), NO_NAME);
        assert_eq!(rename(&t, "a", "a/b").unwrap_err(), INTO_ITSELF);
        for bad in ["..", "a/../../b", "a\\b", "x:stream", "a*"] {
            assert_eq!(item_path(&t, bad).unwrap_err(), BAD_NAME, "{bad}");
        }
        let top = Target::from_form(&form()).unwrap();
        assert_eq!(share_path(&top, "").unwrap(), "");
    }

    #[test]
    fn the_password_is_never_shown() {
        let t = Target::from_form(&form()).unwrap();
        assert!(!format!("{t:?}").contains("made-up-password"));
        assert_eq!(place(&t), "smb://files.example.org/team");
        assert_eq!(place(&Target { port: 4450, dir: "a b".into(), ..t }), "smb://files.example.org:4450/team/a b");
    }

    #[test]
    fn statuses_become_plain_sentences() {
        let s = |code: u32| said(smb::Error::UnexpectedMessageStatus(code), "no");
        assert_eq!(s(Status::LogonFailure as u32), REFUSED_LOGIN);
        // Why an account can't sign in is said, each in its own words.
        assert_eq!(s(Status::UserAccountLockedOut as u32), LOCKED_OUT);
        assert_eq!((s(0xC000_0072), s(0xC000_0071), s(0xC000_006E), s(0xC000_0418)), (SWITCHED_OFF.to_string(), EXPIRED.to_string(), RESTRICTED.to_string(), NO_NTLM.to_string()));
        assert_eq!(s(Status::ObjectNameCollision as u32), TAKEN);
        assert_eq!(s(Status::DirectoryNotEmpty as u32), NOT_EMPTY);
        assert_eq!(s(Status::BadNetworkName as u32), NO_SHARE);
        assert_eq!(s(0xC000_007F), NO_ROOM);
        assert_eq!(s(0xC000_0001), "no");
    }

    #[test]
    fn a_closed_port_can_not_be_reached() {
        // A port on this computer that was free a moment ago.
        let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let t = Target::from_form(&SmbForm { server: "127.0.0.1".into(), port: port.to_string(), ..form() }).unwrap();
        let e = list(&t, "").unwrap_err();
        assert!(e == CANT_REACH || e == LOST, "{e}");
        assert!(!e.contains("made-up-password"));
    }
}
