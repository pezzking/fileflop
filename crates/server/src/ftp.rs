//! Browsing and changing files on an FTP server (an "FTP mount").
//!
//! Every public function blocks and keeps nothing between calls: it connects, logs in, sets the
//! binary transfer type, does its one thing over a passive data connection, and quits. Call them
//! on a background thread.
//!
//! Nothing is logged or printed here. Errors are short plain sentences that never hold the
//! password. Everything the server sends (names most of all) is treated as untrusted.

use std::collections::HashSet;
use std::fs;
use std::io::{self, Read, Write};
use std::net::{IpAddr, SocketAddr, TcpStream, ToSocketAddrs};
use std::path::Path;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use chrono::Datelike;
use suppaftp::list::File as ListedFile;
use suppaftp::types::FileType;
use suppaftp::{FtpError, FtpStream, Mode, Status};

pub use crate::remote::{clean_name, RemoteEntry};
use crate::remote::{part_path, PartFile};

pub const DEFAULT_PORT: u16 = 21;

/// An FTP server's name as typed, without ftp:// in front (for a mount from the page or the environment).
pub fn check_host(host: &str) -> Result<(), String> {
    let host = host.trim();
    if !host.is_empty() && host.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':' | '[' | ']')) {
        Ok(())
    } else {
        Err("Write the server's name without ftp:// in front, for example files.example.org.".into())
    }
}

/// A port as typed; empty: the usual one.
pub fn port_of(text: &str) -> Result<u16, String> {
    if text.trim().is_empty() {
        Ok(DEFAULT_PORT)
    } else {
        text.trim().parse().map_err(|_| "The port is a number, usually 21.".to_string())
    }
}
/// Connecting, and every read and write on the control and data connections.
pub const TIMEOUT_SECONDS: u64 = 15;

/// Which server, which account, and which folder on it is the top of the mount.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Target {
    pub host: String,
    /// 0 means `DEFAULT_PORT`.
    pub port: u16,
    /// Empty means "anonymous".
    pub user: String,
    pub password: String,
    /// Folder on the server that is the top of the mount; "" or "/" means the login folder.
    pub dir: String,
    /// Storage a member added: the server connects only to addresses outside this network (remote.rs).
    /// Set where the mount is handed out (`Accounts::remote_mounts_for`), never kept.
    #[serde(skip)]
    pub outside_only: bool,
}


const REFUSED_LOGIN: &str = "The FTP server refused the name or password.";
const NOT_EMPTY: &str = "That folder isn't empty.";
const TOO_SLOW: &str = "The FTP server took too long to answer.";
const LOST: &str = "The connection to the FTP server was lost.";
const BUSY: &str = "The FTP server is busy or closed the connection. Try again later.";
const NOT_READY: &str = "The FTP server is not ready. Try again later.";
const NOT_ALLOWED: &str = "The FTP server says you are not allowed to do that.";
const NO_ROOM: &str = "The FTP server has no room left for that.";
const STRANGE: &str =
    "The answer from the server could not be understood. It may not be an FTP server.";
const REFUSED: &str = "The FTP server refused to do that.";
const BAD_NAME: &str = "That name can't be used on an FTP server.";
const NO_NAME: &str = "No file or folder was named.";
const BAD_FOLDER: &str = "The folder set for this FTP server can't be used.";
const NO_HOST: &str = "No FTP server address is filled in.";
const BAD_HOST: &str =
    "That FTP server address can't be used. Give only the name or number of the server.";
const BAD_LOGIN: &str = "The name or password has a character that can't be sent to an FTP server.";
const CANT_SAVE: &str = "Could not save the file on this computer.";
const CANT_READ: &str = "Could not read the file on this computer.";

// ---------------------------------------------------------------------------------------------
// Names and paths
// ---------------------------------------------------------------------------------------------

/// Joins a mount-relative path ("" is the top, parts separated by '/') onto `Target::dir` and
/// returns the path to send to the server. Refuses any ".." or "." part, backslashes and control
/// characters; empty parts (a leading, trailing or doubled '/') are dropped, so a path can never
/// become absolute by itself. The top of a mount in the login folder is ".".
pub fn server_path(target: &Target, path: &str) -> Result<String, String> {
    let parts = path_parts(path)?;
    let base = mount_top(target)?;
    Ok(match (base.is_empty(), parts.is_empty()) {
        (true, true) => ".".to_string(),
        (true, false) => parts.join("/"),
        (false, true) => base.to_string(),
        (false, false) => format!("{}/{}", base, parts.join("/")),
    })
}

/// The parts of a mount-relative path, or the reason it can't be used.
fn path_parts(path: &str) -> Result<Vec<&str>, String> {
    crate::remote::path_parts(path).ok_or_else(|| BAD_NAME.to_string())
}

/// `Target::dir` without the '/' at its end; "" for the login folder. It is the person's own
/// setting, so only what would break the conversation with the server (a line break) is refused.
fn mount_top(target: &Target) -> Result<&str, String> {
    let dir = target.dir.as_str();
    if dir.chars().any(char::is_control) {
        return Err(BAD_FOLDER.to_string());
    }
    if dir.chars().all(|c| c == '/') {
        return Ok("");
    }
    Ok(dir.trim_end_matches('/'))
}

/// Like `server_path`, for a file or folder inside the mount: the top itself is refused, so the
/// top of a mount can never be removed, renamed or written over.
fn item_path(target: &Target, path: &str) -> Result<String, String> {
    if path_parts(path)?.is_empty() {
        return Err(NO_NAME.to_string());
    }
    server_path(target, path)
}

// ---------------------------------------------------------------------------------------------
// The public operations
// ---------------------------------------------------------------------------------------------

/// The folders and files in a folder. ".", ".." and names that `clean_name` refuses are left out.
pub fn list(target: &Target, path: &str) -> Result<Vec<RemoteEntry>, String> {
    let folder = server_path(target, path)?;
    session(target, |ftp| {
        let mut seen = HashSet::new();
        let entries = read_folder(ftp, &folder)?
            .into_iter()
            .filter_map(|listed| {
                let name = clean_name(&listed.name)?;
                // Two names from the server can clean to the same one: keep the first.
                seen.insert(name.clone()).then_some(RemoteEntry {
                    name,
                    is_dir: listed.is_dir,
                    size: listed.size,
                    modified: listed.modified,
                })
            })
            .collect();
        Ok(entries)
    })
}

/// Fetches a file. It is written to a ".part" file beside `to`, which is renamed to `to` only
/// when the server says the transfer is complete. Returns the number of bytes.
pub fn download(target: &Target, path: &str, to: &Path) -> Result<u64, String> {
    let item = item_path(target, path)?;
    let part = part_path(to).ok_or_else(|| CANT_SAVE.to_string())?;
    session(target, |ftp| {
        let no = said_no("That file could not be fetched from the FTP server.");
        let cant_save = |_: io::Error| Fail::Said(CANT_SAVE.to_string());

        let mut data = ftp.retr_as_stream(item.as_str()).map_err(&no)?;
        // From here on the ".part" file is removed again unless it becomes `to`.
        let mut file = PartFile::create(part).map_err(cant_save)?;
        let mut buffer = vec![0u8; 64 * 1024];
        let mut bytes = 0u64;
        loop {
            let count = match data.read(&mut buffer) {
                Ok(0) => break,
                Ok(count) => count,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(no(FtpError::ConnectionError(error))),
            };
            file.write(&buffer[..count]).map_err(cant_save)?;
            bytes += count as u64;
        }
        ftp.finalize_retr_stream(data).map_err(&no)?;
        file.finish(to).map_err(cant_save)?;
        Ok(bytes)
    })
}

/// Sends a local file to the server, replacing a file of that name. Returns the number of bytes.
pub fn upload(target: &Target, from: &Path, path: &str) -> Result<u64, String> {
    let item = item_path(target, path)?;
    let mut file = fs::File::open(from)
        .ok()
        .filter(|file| file.metadata().map(|about| about.is_file()).unwrap_or(false))
        .ok_or_else(|| CANT_READ.to_string())?;
    session(target, |ftp| {
        let no = said_no(
            "The FTP server did not take the file. You may not be allowed to put files there.",
        );
        let mut data = ftp.put_with_stream(item.as_str()).map_err(&no)?;
        let mut buffer = vec![0u8; 64 * 1024];
        let mut bytes = 0u64;
        loop {
            let count = match file.read(&mut buffer) {
                Ok(0) => break,
                Ok(count) => count,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => return Err(Fail::Said(CANT_READ.to_string())),
            };
            data.write_all(&buffer[..count])
                .map_err(|error| no(FtpError::ConnectionError(error)))?;
            bytes += count as u64;
        }
        ftp.finalize_put_stream(data).map_err(&no)?;
        Ok(bytes)
    })
}

pub fn make_dir(target: &Target, path: &str) -> Result<(), String> {
    let item = item_path(target, path)?;
    session(target, |ftp| {
        ftp.mkdir(item.as_str()).map_err(said_no(
            "The FTP server could not make that folder. It may be there already, or you may not be allowed to.",
        ))
    })
}

/// Removes a file, or a folder that is empty.
pub fn remove(target: &Target, path: &str, is_dir: bool) -> Result<(), String> {
    let item = item_path(target, path)?;
    session(target, |ftp| {
        if !is_dir {
            return ftp
                .rm(item.as_str())
                .map_err(said_no("The FTP server could not remove that file."));
        }
        let no = said_no("The FTP server could not remove that folder.");
        match ftp.rmdir(item.as_str()) {
            Ok(()) => Ok(()),
            Err(FtpError::UnexpectedResponse(answer)) => {
                // Servers word this refusal each in their own way, and some give no reason at
                // all: when the answer doesn't say it, look in the folder.
                let told = String::from_utf8_lossy(&answer.body)
                    .to_lowercase()
                    .contains("not empty");
                let worth_a_look =
                    !matches!(answer.status, Status::NotAvailable | Status::NotLoggedIn);
                let full = told
                    || (worth_a_look
                        && matches!(read_folder(ftp, &item), Ok(inside) if !inside.is_empty()));
                if full {
                    Err(Fail::Said(NOT_EMPTY.to_string()))
                } else {
                    Err(no(FtpError::UnexpectedResponse(answer)))
                }
            }
            Err(error) => Err(no(error)),
        }
    })
}

/// Renames or moves a file or folder inside the mount. What the server does when `to` is there
/// already is up to the server (most replace a file without asking).
pub fn rename(target: &Target, from: &str, to: &str) -> Result<(), String> {
    let old = item_path(target, from)?;
    let new = item_path(target, to)?;
    session(target, |ftp| {
        ftp.rename(old.as_str(), new.as_str())
            .map_err(said_no("The FTP server could not rename that."))
    })
}

// ---------------------------------------------------------------------------------------------
// The ".part" file of a download
// ---------------------------------------------------------------------------------------------

// ---------------------------------------------------------------------------------------------
// One conversation with the server
// ---------------------------------------------------------------------------------------------

/// Why an operation stopped.
enum Fail {
    /// A plain sentence that is ready to show; nothing is wrong with the connection.
    Said(String),
    /// What suppaftp reported, with the sentence to show when the server simply said no.
    Ftp(FtpError, &'static str),
}

fn said_no(sentence: &'static str) -> impl Fn(FtpError) -> Fail {
    move |error| Fail::Ftp(error, sentence)
}

/// Connects and logs in, runs `work`, quits.
fn session<T>(
    target: &Target,
    work: impl FnOnce(&mut FtpStream) -> Result<T, Fail>,
) -> Result<T, String> {
    let mut ftp = open(target)?;
    let result = work(&mut ftp);
    // After a timeout or a broken connection nobody is listening: saying goodbye would only wait
    // once more. Dropping the stream closes it.
    let listening = !matches!(
        &result,
        Err(Fail::Ftp(FtpError::ConnectionError(_) | FtpError::BadResponse, _))
    );
    if listening {
        close(&mut ftp);
    }
    result.map_err(|fail| match fail {
        Fail::Said(sentence) => sentence,
        Fail::Ftp(error, sentence) => explain(&error, sentence),
    })
}

/// The control connection, logged in, in binary type, set up for passive data connections.
fn open(target: &Target) -> Result<FtpStream, String> {
    let host = host_name(target)?;
    let (user, password) = login_words(target)?;
    let port = if target.port == 0 { DEFAULT_PORT } else { target.port };
    let limit = timeout();
    let unreachable = || format!("Could not reach {host}.");

    let deadline = Instant::now() + limit;
    let addresses = resolve(&host, port, limit).ok_or_else(unreachable)?;
    // (Only the addresses checked here are connected to.)
    let addresses = crate::remote::reachable(addresses, target.outside_only)?;
    let mut control = None;
    for address in addresses {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        if let Ok(stream) = TcpStream::connect_timeout(&address, left) {
            control = Some(stream);
            break;
        }
    }
    let control = control.ok_or_else(unreachable)?;
    set_timeouts(&control, limit).map_err(|_| unreachable())?;
    let over_ipv6 = control.peer_addr().map(|peer| peer.is_ipv6()).unwrap_or(false);

    // This reads the server's greeting.
    let mut ftp = FtpStream::connect_with_stream(control)
        .map_err(|error| explain(&error, NOT_READY))?
        .passive_stream_builder(move |address: SocketAddr| {
            let data =
                TcpStream::connect_timeout(&address, limit).map_err(FtpError::ConnectionError)?;
            set_timeouts(&data, limit).map_err(FtpError::ConnectionError)?;
            Ok(data)
        });
    // Data connections always go to the machine the control connection is on, whatever address
    // the server names in its answer: a server must not be able to point this program at another
    // machine, and servers behind a router often name an address that can't be reached.
    ftp.set_passive_nat_workaround(true);
    // PASV only knows IPv4 addresses.
    ftp.set_mode(if over_ipv6 { Mode::ExtendedPassive } else { Mode::Passive });

    if let Err(error) = ftp.login(user.as_str(), password.as_str()) {
        return Err(match error {
            FtpError::UnexpectedResponse(answer) => {
                close(&mut ftp);
                if answer.status == Status::NotAvailable { BUSY } else { REFUSED_LOGIN }.to_string()
            }
            other => explain(&other, REFUSED_LOGIN),
        });
    }
    if let Err(error) = ftp.transfer_type(FileType::Binary) {
        if matches!(error, FtpError::UnexpectedResponse(_)) {
            close(&mut ftp);
        }
        return Err(explain(&error, REFUSED));
    }
    Ok(ftp)
}

/// Says goodbye, without waiting long for the answer: the work is done by now.
fn close(ftp: &mut FtpStream) {
    let wait = timeout().min(Duration::from_secs(2));
    let _ = set_timeouts(ftp.get_ref(), wait);
    let _ = ftp.quit();
}

fn set_timeouts(stream: &TcpStream, limit: Duration) -> io::Result<()> {
    stream.set_read_timeout(Some(limit))?;
    stream.set_write_timeout(Some(limit))
}

fn timeout() -> Duration {
    #[cfg(test)]
    if let Some(limit) = TEST_TIMEOUT.with(|cell| cell.get()) {
        return limit;
    }
    Duration::from_secs(TIMEOUT_SECONDS)
}

#[cfg(test)]
thread_local! {
    /// Lets a test use a shorter timeout on its own thread.
    static TEST_TIMEOUT: std::cell::Cell<Option<Duration>> = const { std::cell::Cell::new(None) };
}

/// The server's address as typed, without spaces around it or the brackets of an IPv6 address.
/// Anything that isn't a plain name or number is refused here, so that nothing typed into the
/// wrong box (a whole link with a password in it) can end up in an error text.
fn host_name(target: &Target) -> Result<String, String> {
    let host = target.host.trim();
    let host = host
        .strip_prefix('[')
        .and_then(|rest| rest.strip_suffix(']'))
        .unwrap_or(host);
    if host.is_empty() {
        return Err(NO_HOST.to_string());
    }
    let odd = |c: char| c.is_control() || c.is_whitespace() || matches!(c, '/' | '\\' | '@');
    if host.chars().any(odd) {
        return Err(BAD_HOST.to_string());
    }
    Ok(host.to_string())
}

/// The name and password to log in with. A line break in either would let it smuggle a command
/// of its own to the server, so control characters are refused.
fn login_words(target: &Target) -> Result<(String, String), String> {
    let anonymous = target.user.trim().is_empty();
    let user = if anonymous { "anonymous" } else { target.user.as_str() };
    let password = if anonymous && target.password.is_empty() {
        "anonymous@"
    } else {
        target.password.as_str()
    };
    if user.chars().chain(password.chars()).any(char::is_control) {
        return Err(BAD_LOGIN.to_string());
    }
    Ok((user.to_string(), password.to_string()))
}

/// The addresses of a host. Looking up a name can't be given a timeout, so it happens on a helper
/// thread that is left behind when it takes too long.
pub(crate) fn resolve(host: &str, port: u16, limit: Duration) -> Option<Vec<SocketAddr>> {
    if let Ok(ip) = host.parse::<IpAddr>() {
        return Some(vec![SocketAddr::new(ip, port)]);
    }
    let (sender, receiver) = mpsc::channel();
    let name = host.to_string();
    thread::Builder::new()
        .spawn(move || {
            let found = (name.as_str(), port)
                .to_socket_addrs()
                .map(|addresses| addresses.collect::<Vec<_>>())
                .unwrap_or_default();
            let _ = sender.send(found);
        })
        .ok()?;
    receiver.recv_timeout(limit).ok().filter(|found| !found.is_empty())
}

/// A plain sentence for what went wrong. `refused` is used when the server simply said no.
fn explain(error: &FtpError, refused: &str) -> String {
    let sentence = match error {
        FtpError::ConnectionError(cause) => match cause.kind() {
            io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut => TOO_SLOW,
            _ => LOST,
        },
        FtpError::UnexpectedResponse(answer) => match answer.status {
            Status::NotAvailable => BUSY,
            Status::NotLoggedIn | Status::LoginNeedAccount | Status::StoringNeedAccount => {
                NOT_ALLOWED
            }
            Status::RequestedActionNotTaken | Status::ExceededStorage => NO_ROOM,
            _ => refused,
        },
        _ => STRANGE,
    };
    sentence.to_string()
}

// ---------------------------------------------------------------------------------------------
// Reading a folder
// ---------------------------------------------------------------------------------------------

/// One line of a listing, with the name still exactly as the server wrote it.
struct Listed {
    name: String,
    is_dir: bool,
    size: u64,
    modified: Option<u64>,
}

/// Everything in a folder but "." and "..". Goes into the folder first and lists it without an
/// argument: that works for names with spaces or a leading '-' on every server, and a folder that
/// isn't there is an error instead of an empty list.
fn read_folder(ftp: &mut FtpStream, folder: &str) -> Result<Vec<Listed>, Fail> {
    let no = said_no("That folder could not be opened on the FTP server.");
    if folder != "." {
        ftp.cwd(folder).map_err(&no)?;
    }
    let mut found: Option<Vec<Listed>> = None;
    if knows_mlsd(ftp).map_err(&no)? {
        match ftp.mlsd(None) {
            Ok(lines) => found = Some(lines.iter().filter_map(|line| mlsd_entry(line)).collect()),
            // It said it could, and then it couldn't: ask the old way.
            Err(FtpError::UnexpectedResponse(_)) => {}
            Err(error) => return Err(no(error)),
        }
    }
    let mut found = match found {
        Some(found) => found,
        None => {
            let lines = ftp.list(None).map_err(&no)?;
            let now = seconds_since_1970(SystemTime::now()).unwrap_or(0);
            lines.iter().filter_map(|line| list_entry(line, now)).collect()
        }
    };
    found.retain(|listed| listed.name != "." && listed.name != "..");
    Ok(found)
}

/// Whether the server's FEAT answer names MLSD (or MLST, which servers advertise for both).
///
/// suppaftp's own `feat()` waits for a second line that a one-line "211" answer never has, until
/// the timeout. So FEAT is sent as a custom command that "expects" another code: suppaftp then
/// reads the whole answer, one line or many, and hands it back as the unexpected one.
fn knows_mlsd(ftp: &mut FtpStream) -> Result<bool, FtpError> {
    match ftp.custom_command("FEAT", &[Status::CommandOk]) {
        Err(FtpError::UnexpectedResponse(answer)) if answer.status == Status::System => {
            let text = String::from_utf8_lossy(&answer.body);
            Ok(text.lines().any(|line| {
                let feature = line.trim().split(' ').next().unwrap_or("");
                feature.eq_ignore_ascii_case("MLSD") || feature.eq_ignore_ascii_case("MLST")
            }))
        }
        // No FEAT at all: an old server.
        Ok(_) | Err(FtpError::UnexpectedResponse(_)) => Ok(false),
        Err(error) => Err(error),
    }
}

/// One line of an MLSD answer: "fact=value;fact=value; name".
///
/// suppaftp's parser reads the facts, but it is handed only the three needed here, and not the
/// name: as it is, it cuts a name at its last ';', and gives up on the whole line for a four-digit
/// "UNIX.mode" (which servers do send), a time with fractions, or a kind it doesn't know.
fn mlsd_entry(line: &str) -> Option<Listed> {
    // Facts have no space in them: the name is everything after the first one.
    let (facts, name) = line.split_once(' ')?;
    let mut wanted = String::new();
    let mut has_time = false;
    for fact in facts.split(';') {
        let Some((key, value)) = fact.split_once('=') else { continue };
        match key.to_ascii_lowercase().as_str() {
            "type" => {
                let kind = value.to_ascii_lowercase();
                let kind = match kind.as_str() {
                    // The folder itself and the one above it.
                    "cdir" | "pdir" => return None,
                    "dir" => "dir",
                    "file" => "file",
                    link if link.starts_with("os.unix=slink")
                        || link.starts_with("os.unix=symlink") =>
                    {
                        "link"
                    }
                    _ => return None,
                };
                wanted.push_str(&format!("type={kind};"));
            }
            "size" if is_digits(value) => wanted.push_str(&format!("size={value};")),
            "modify" => {
                let whole = value.split('.').next().unwrap_or("");
                if whole.len() == 14 && is_digits(whole) {
                    wanted.push_str(&format!("modify={whole};"));
                    has_time = true;
                }
            }
            _ => {}
        }
    }
    wanted.push_str(" -");
    let file = ListedFile::from_mlsx_line(&wanted).ok()?;
    let is_dir = file.is_directory();
    Some(Listed {
        name: name.to_string(),
        is_dir,
        size: if is_dir { 0 } else { file.size() as u64 },
        modified: if has_time { seconds_since_1970(file.modified()) } else { None },
    })
}

/// One line of a LIST answer, in the `ls -l` or the DOS form. Lines suppaftp can't read (like
/// "total 12") are left out.
fn list_entry(line: &str, now: u64) -> Option<Listed> {
    let file = ListedFile::try_from(line).ok()?;
    // `ls -l` writes "Nov  5 13:46" for a recent file and "Nov  5  2018" for an older one.
    let without_year = line.split_whitespace().nth(7).is_some_and(|word| word.contains(':'));
    let modified = seconds_since_1970(file.modified())
        .filter(|seconds| *seconds > 0)
        .map(|seconds| if without_year { last_year_if_ahead(seconds, now) } else { seconds });
    let is_dir = file.is_directory();
    Some(Listed {
        name: file.name().to_string(),
        is_dir,
        size: if is_dir { 0 } else { file.size() as u64 },
        modified,
    })
}

/// suppaftp fills in this year when `ls` left the year out, so a file from last December that is
/// listed in January lands in the future. `ls` only leaves the year out for the last six months:
/// a time more than two days ahead (servers are in other time zones) belongs to last year.
fn last_year_if_ahead(seconds: u64, now: u64) -> u64 {
    const DAY: u64 = 24 * 60 * 60;
    if seconds <= now + 2 * DAY {
        return seconds;
    }
    i64::try_from(seconds)
        .ok()
        .and_then(|seconds| chrono::DateTime::from_timestamp(seconds, 0))
        .and_then(|time| time.with_year(time.year() - 1))
        .and_then(|time| u64::try_from(time.timestamp()).ok())
        .unwrap_or(seconds.saturating_sub(365 * DAY))
}

fn is_digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit())
}

fn seconds_since_1970(time: SystemTime) -> Option<u64> {
    time.duration_since(UNIX_EPOCH).ok().map(|since| since.as_secs())
}

// ---------------------------------------------------------------------------------------------
// Tests, against a small FTP server on 127.0.0.1 that lives in this file
// ---------------------------------------------------------------------------------------------

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::path::PathBuf;
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::sync::{Arc, Mutex};
    use std::thread::JoinHandle;

    const USER: &str = "tester";
    const PASSWORD: &str = "s3cret-pass";

    /// The stand-in FTP server, for tests of the whole server (tests.rs): it takes `USER` with `PASSWORD`.
    pub(crate) struct StandIn(Server);

    impl StandIn {
        pub(crate) const USER: &'static str = USER;
        pub(crate) const PASSWORD: &'static str = PASSWORD;

        pub(crate) fn start() -> StandIn {
            StandIn(Server::start(Setup::new(Feat::Mlsd)))
        }
        pub(crate) fn port(&self) -> u16 {
            self.0.port
        }
        /// The folder it serves.
        pub(crate) fn dir(&self) -> &Path {
            self.0.dir()
        }
        /// Every command a client sent it.
        pub(crate) fn commands(&self) -> Vec<String> {
            self.0.commands.lock().unwrap().clone()
        }
    }

    // --- a folder in the temp dir that removes itself -------------------------------------

    static NEXT: AtomicU64 = AtomicU64::new(0);

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(label: &str) -> TempDir {
            let number = NEXT.fetch_add(1, Ordering::SeqCst);
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|since| since.subsec_nanos())
                .unwrap_or(0);
            let name = format!("fileflop-ftp-test-{}-{number}-{nanos}-{label}", std::process::id());
            let path = std::env::temp_dir().join(name);
            fs::create_dir(&path).expect("make a temp dir");
            TempDir(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    // --- the fake server ------------------------------------------------------------------

    /// What the server answers to FEAT, and whether MLSD works.
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Feat {
        /// A list of features with MLST and MLSD in it.
        Mlsd,
        /// A list of features without them; MLSD is an unknown command.
        NoMlsd,
        /// The one-line "211" answer of a server without extra features.
        OneLine,
        /// FEAT itself is an unknown command.
        Unknown,
        /// MLSD is advertised, and then refused.
        Lying,
    }

    #[derive(Clone)]
    struct Setup {
        feat: Feat,
        /// Names added to every listing exactly as written here.
        extra_names: Vec<String>,
        /// The address named in the answer to PASV.
        pasv_host: [u8; 4],
        /// RETR opens the data connection and then sends nothing, for at most this long.
        stall_retr: Option<Duration>,
    }

    impl Setup {
        fn new(feat: Feat) -> Setup {
            Setup { feat, extra_names: Vec::new(), pasv_host: [127, 0, 0, 1], stall_retr: None }
        }
    }

    struct Server {
        port: u16,
        commands: Arc<Mutex<Vec<String>>>,
        stop: Arc<AtomicBool>,
        accepting: Option<JoinHandle<()>>,
        sessions: Arc<Mutex<Vec<JoinHandle<()>>>>,
        // Last, so the folder is removed after every thread has ended.
        root: TempDir,
    }

    impl Server {
        fn start(setup: Setup) -> Server {
            let root = TempDir::new("server");
            let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind");
            let port = listener.local_addr().expect("address").port();
            let commands = Arc::new(Mutex::new(Vec::new()));
            let stop = Arc::new(AtomicBool::new(false));
            let sessions: Arc<Mutex<Vec<JoinHandle<()>>>> = Arc::new(Mutex::new(Vec::new()));

            let accepting = {
                let (root, commands, stop, sessions) =
                    (root.path().to_path_buf(), commands.clone(), stop.clone(), sessions.clone());
                thread::spawn(move || {
                    for control in listener.incoming() {
                        if stop.load(Ordering::SeqCst) {
                            break;
                        }
                        let Ok(control) = control else { continue };
                        let session = Session {
                            control,
                            root: root.clone(),
                            setup: setup.clone(),
                            commands: commands.clone(),
                            user: String::new(),
                            logged_in: false,
                            cwd: Vec::new(),
                            passive: None,
                            rename_from: None,
                        };
                        let handle = thread::spawn(move || session.run());
                        sessions.lock().unwrap().push(handle);
                    }
                })
            };
            Server { port, commands, stop, accepting: Some(accepting), sessions, root }
        }

        fn dir(&self) -> &Path {
            self.root.path()
        }

        fn target(&self) -> Target {
            Target {
                host: "127.0.0.1".to_string(),
                port: self.port,
                user: USER.to_string(),
                password: PASSWORD.to_string(),
                dir: String::new(),
                outside_only: false,
            }
        }

        /// Whether a client sent this command.
        fn saw(&self, verb: &str) -> bool {
            self.commands.lock().unwrap().iter().any(|seen| seen == verb)
        }
    }

    impl Drop for Server {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::SeqCst);
            // Wakes the accepting thread up, so it sees the flag.
            let _ = TcpStream::connect(("127.0.0.1", self.port));
            if let Some(accepting) = self.accepting.take() {
                let _ = accepting.join();
            }
            let sessions: Vec<_> = self.sessions.lock().unwrap().drain(..).collect();
            for session in sessions {
                let _ = session.join();
            }
        }
    }

    /// One client connection, on its own thread.
    struct Session {
        control: TcpStream,
        root: PathBuf,
        setup: Setup,
        commands: Arc<Mutex<Vec<String>>>,
        user: String,
        logged_in: bool,
        /// The current folder, as parts under `root`.
        cwd: Vec<String>,
        passive: Option<TcpListener>,
        rename_from: Option<PathBuf>,
    }

    impl Session {
        fn run(mut self) {
            let _ = set_timeouts(&self.control, Duration::from_secs(20));
            let Ok(reading) = self.control.try_clone() else { return };
            let mut reading = BufReader::new(reading);
            if !self.say("220 Fake FTP server ready") {
                return;
            }
            loop {
                let mut line = String::new();
                match reading.read_line(&mut line) {
                    Ok(0) | Err(_) => return,
                    Ok(_) => {}
                }
                let line = line.trim_end_matches(['\r', '\n']);
                let (verb, argument) = line.split_once(' ').unwrap_or((line, ""));
                let verb = verb.to_ascii_uppercase();
                self.commands.lock().unwrap().push(verb.clone());
                if !self.answer(&verb, argument) {
                    return;
                }
            }
        }

        /// Sends an answer (always whole, in one write). False when the client is gone.
        fn say(&mut self, text: &str) -> bool {
            self.control.write_all(format!("{text}\r\n").as_bytes()).is_ok()
        }

        /// False ends the session.
        fn answer(&mut self, verb: &str, argument: &str) -> bool {
            match verb {
                "QUIT" => {
                    self.say("221 Bye");
                    return false;
                }
                "USER" => {
                    self.user = argument.to_string();
                    self.logged_in = false;
                    return self.say("331 Password please");
                }
                "PASS" => {
                    self.logged_in = self.user == USER && argument == PASSWORD;
                    return match self.logged_in {
                        true => self.say("230 Logged in"),
                        false => self.say("530 Login incorrect."),
                    };
                }
                _ => {}
            }
            if !self.logged_in {
                return self.say("530 Please log in first.");
            }
            let feat = self.setup.feat;
            match verb {
                "SYST" => self.say("215 UNIX Type: L8"),
                "NOOP" => self.say("200 Fine"),
                "TYPE" => self.say("200 Type set"),
                "FEAT" => match feat {
                    Feat::Mlsd | Feat::Lying => self.say(
                        "211-Features:\r\n MDTM\r\n MLST type*;size*;modify*;\r\n MLSD\r\n SIZE\r\n211 End",
                    ),
                    Feat::NoMlsd => self.say("211-Features:\r\n MDTM\r\n SIZE\r\n211 End"),
                    Feat::OneLine => self.say("211 No features"),
                    Feat::Unknown => self.say("502 Not implemented"),
                },
                "PWD" => {
                    let text = format!("257 \"/{}\" is the current folder", self.cwd.join("/"));
                    self.say(&text)
                }
                "CWD" => match self.find(argument) {
                    Some((parts, real)) if real.is_dir() => {
                        self.cwd = parts;
                        self.say("250 Folder changed")
                    }
                    _ => self.say("550 No such folder"),
                },
                "CDUP" => {
                    self.cwd.pop();
                    self.say("250 Folder changed")
                }
                "PASV" | "EPSV" => match TcpListener::bind(("127.0.0.1", 0)) {
                    Ok(listener) => {
                        let port = listener.local_addr().map(|address| address.port()).unwrap_or(0);
                        self.passive = Some(listener);
                        let [a, b, c, d] = self.setup.pasv_host;
                        let text = match verb {
                            "PASV" => format!(
                                "227 Entering Passive Mode ({a},{b},{c},{d},{},{})",
                                port / 256,
                                port % 256
                            ),
                            _ => format!("229 Entering Extended Passive Mode (|||{port}|)"),
                        };
                        self.say(&text)
                    }
                    Err(_) => self.say("425 No data connection"),
                },
                "MLSD" if feat == Feat::Mlsd => self.send_listing(argument, true),
                "LIST" => self.send_listing(argument, false),
                "RETR" => self.retr(argument),
                "STOR" => self.stor(argument),
                "MKD" => match self.find(argument) {
                    Some((parts, real)) if fs::create_dir(&real).is_ok() => {
                        let text = format!("257 \"/{}\" created", parts.join("/"));
                        self.say(&text)
                    }
                    _ => self.say("550 Could not make the folder"),
                },
                "RMD" => match self.find(argument) {
                    Some((parts, real)) if !parts.is_empty() && fs::remove_dir(&real).is_ok() => {
                        self.say("250 Folder removed")
                    }
                    // A refusal that doesn't say why, as some servers give.
                    _ => self.say("550 Remove directory operation failed."),
                },
                "DELE" => match self.find(argument) {
                    Some((_, real)) if real.is_file() && fs::remove_file(&real).is_ok() => {
                        self.say("250 File removed")
                    }
                    _ => self.say("550 Could not remove the file"),
                },
                "RNFR" => match self.find(argument) {
                    Some((parts, real)) if !parts.is_empty() && real.exists() => {
                        self.rename_from = Some(real);
                        self.say("350 Ready for the new name")
                    }
                    _ => self.say("550 No such file or folder"),
                },
                "RNTO" => match (self.rename_from.take(), self.find(argument)) {
                    (None, _) => self.say("503 RNFR first"),
                    (Some(from), Some((parts, to)))
                        if !parts.is_empty() && fs::rename(&from, &to).is_ok() =>
                    {
                        self.say("250 Renamed")
                    }
                    _ => self.say("550 Could not rename"),
                },
                "SIZE" => match self.find(argument).and_then(|(_, real)| fs::metadata(real).ok()) {
                    Some(about) if about.is_file() => self.say(&format!("213 {}", about.len())),
                    _ => self.say("550 No such file"),
                },
                "MDTM" => match self
                    .find(argument)
                    .and_then(|(_, real)| fs::metadata(real).ok())
                    .and_then(|about| about.modified().ok())
                {
                    Some(time) => self.say(&format!("213 {}", stamp(time, "%Y%m%d%H%M%S"))),
                    None => self.say("550 No such file"),
                },
                _ => self.say("502 Not implemented"),
            }
        }

        /// A path from the client as parts under the root, with the real path. ".." never goes
        /// above the root, so nothing outside the temp dir can be named.
        fn find(&self, argument: &str) -> Option<(Vec<String>, PathBuf)> {
            let mut parts = if argument.starts_with('/') { Vec::new() } else { self.cwd.clone() };
            for part in argument.split('/') {
                match part {
                    "" | "." => {}
                    ".." => {
                        parts.pop();
                    }
                    name if name.contains(['\\', '\0']) => return None,
                    name => parts.push(name.to_string()),
                }
            }
            let mut real = self.root.clone();
            real.extend(parts.iter());
            Some((parts, real))
        }

        /// The data connection of the last PASV. The listener is only given up here, so a client
        /// that connects before it reads a refusal is not turned away.
        fn data(&mut self) -> Option<TcpStream> {
            let listener = self.passive.take()?;
            listener.set_nonblocking(true).ok()?;
            let until = Instant::now() + Duration::from_secs(5);
            loop {
                match listener.accept() {
                    Ok((data, _)) => {
                        data.set_nonblocking(false).ok()?;
                        set_timeouts(&data, Duration::from_secs(10)).ok()?;
                        return Some(data);
                    }
                    Err(error)
                        if error.kind() == io::ErrorKind::WouldBlock && Instant::now() < until =>
                    {
                        thread::sleep(Duration::from_millis(2));
                    }
                    Err(_) => return None,
                }
            }
        }

        fn send_listing(&mut self, argument: &str, machine: bool) -> bool {
            let argument = if argument.starts_with('-') { "" } else { argument };
            let folder = match self.find(argument) {
                Some((_, real)) if real.is_dir() => real,
                _ => return self.say("550 No such folder"),
            };
            let text = self.listing(&folder, machine);
            if !self.say("150 Here comes the listing") {
                return false;
            }
            let Some(mut data) = self.data() else { return self.say("425 No data connection") };
            match data.write_all(text.as_bytes()) {
                Ok(()) => {
                    drop(data);
                    self.say("226 Listing sent")
                }
                Err(_) => self.say("426 Transfer aborted"),
            }
        }

        /// MLSD lines with the extra facts servers add, and `ls -l` lines for LIST.
        fn listing(&self, folder: &Path, machine: bool) -> String {
            let mut rows: Vec<(String, bool, u64, SystemTime)> = fs::read_dir(folder)
                .map(|entries| {
                    entries
                        .filter_map(|entry| {
                            let entry = entry.ok()?;
                            let about = entry.metadata().ok()?;
                            Some((
                                entry.file_name().to_string_lossy().to_string(),
                                about.is_dir(),
                                about.len(),
                                about.modified().unwrap_or(UNIX_EPOCH),
                            ))
                        })
                        .collect()
                })
                .unwrap_or_default();
            rows.sort();
            for name in &self.setup.extra_names {
                rows.push((name.clone(), false, 5, UNIX_EPOCH + Duration::from_secs(86_400)));
            }

            let mut text = String::new();
            let top = UNIX_EPOCH + Duration::from_secs(1_600_000_000);
            if machine {
                let time = stamp(top, "%Y%m%d%H%M%S");
                text.push_str(&format!("type=cdir;sizd=4096;modify={time};UNIX.mode=0755; .\r\n"));
                text.push_str(&format!("type=pdir;sizd=4096;modify={time};UNIX.mode=0755; ..\r\n"));
            } else {
                let time = stamp(top, "%b %d %Y");
                text.push_str("total 8\r\n");
                text.push_str(&format!("drwxr-xr-x    2 ftp      ftp          4096 {time} .\r\n"));
                text.push_str(&format!("drwxr-xr-x    2 ftp      ftp          4096 {time} ..\r\n"));
            }
            for (name, is_dir, size, modified) in rows {
                let line = match (machine, is_dir) {
                    (true, true) => format!(
                        "type=dir;sizd=4096;modify={};UNIX.mode=0755;UNIX.uid=1000; {name}\r\n",
                        stamp(modified, "%Y%m%d%H%M%S")
                    ),
                    (true, false) => format!(
                        "type=file;size={size};modify={};UNIX.mode=0644;UNIX.uid=1000; {name}\r\n",
                        stamp(modified, "%Y%m%d%H%M%S")
                    ),
                    (false, true) => format!(
                        "drwxr-xr-x    2 ftp      ftp          4096 {} {name}\r\n",
                        stamp(modified, "%b %d %Y")
                    ),
                    (false, false) => format!(
                        "-rw-r--r--    1 ftp      ftp      {size:>8} {} {name}\r\n",
                        stamp(modified, "%b %d %Y")
                    ),
                };
                text.push_str(&line);
            }
            text
        }

        fn retr(&mut self, argument: &str) -> bool {
            let bytes = match self.find(argument) {
                Some((_, real)) if real.is_file() => fs::read(&real).ok(),
                _ => None,
            };
            let Some(bytes) = bytes else { return self.say("550 No such file") };
            if !self.say("150 Here comes the file") {
                return false;
            }
            let Some(mut data) = self.data() else { return self.say("425 No data connection") };
            if let Some(longest) = self.setup.stall_retr {
                // Sends nothing, until the client gives up and closes its end.
                let until = Instant::now() + longest;
                let _ = data.set_read_timeout(Some(Duration::from_millis(20)));
                while Instant::now() < until && !matches!(data.read(&mut [0u8; 1]), Ok(0)) {}
                drop(data);
                return self.say("426 Transfer aborted");
            }
            match data.write_all(&bytes) {
                Ok(()) => {
                    drop(data);
                    self.say("226 File sent")
                }
                Err(_) => self.say("426 Transfer aborted"),
            }
        }

        fn stor(&mut self, argument: &str) -> bool {
            let real = match self.find(argument) {
                Some((parts, real))
                    if !parts.is_empty()
                        && !real.is_dir()
                        && real.parent().is_some_and(|parent| parent.is_dir()) =>
                {
                    real
                }
                _ => return self.say("553 Can't put a file there"),
            };
            if !self.say("150 Send the file") {
                return false;
            }
            let Some(mut data) = self.data() else { return self.say("425 No data connection") };
            let mut bytes = Vec::new();
            if data.read_to_end(&mut bytes).is_err() || fs::write(&real, &bytes).is_err() {
                return self.say("451 Could not store the file");
            }
            drop(data);
            self.say("226 File stored")
        }
    }

    /// A time the way the server writes it.
    fn stamp(time: SystemTime, format: &str) -> String {
        chrono::DateTime::<chrono::Utc>::from(time).format(format).to_string()
    }

    // --- helpers ---------------------------------------------------------------------------

    fn with_timeout<T>(limit: Duration, work: impl FnOnce() -> T) -> T {
        TEST_TIMEOUT.with(|cell| cell.set(Some(limit)));
        let result = work();
        TEST_TIMEOUT.with(|cell| cell.set(None));
        result
    }

    fn some_bytes(count: usize) -> Vec<u8> {
        (0..count).map(|index| (index * 31 % 251) as u8).collect()
    }

    /// A few files and folders, some with awkward names.
    fn fill(dir: &Path) {
        fs::write(dir.join("a.txt"), b"hello").unwrap();
        fs::write(dir.join("big.bin"), some_bytes(200_000)).unwrap();
        fs::write(dir.join("empty"), b"").unwrap();
        fs::write(dir.join("two words.txt"), b"with a space").unwrap();
        fs::write(dir.join("semi;colon.txt"), b"with a semicolon").unwrap();
        fs::create_dir(dir.join("docs")).unwrap();
        fs::write(dir.join("docs").join("inner.txt"), b"inside").unwrap();
        fs::create_dir(dir.join("empty folder")).unwrap();
    }

    /// (name, is a folder, size) of every entry, sorted.
    fn summary(entries: &[RemoteEntry]) -> Vec<(String, bool, u64)> {
        let mut rows: Vec<_> =
            entries.iter().map(|entry| (entry.name.clone(), entry.is_dir, entry.size)).collect();
        rows.sort();
        rows
    }

    fn names(entries: &[RemoteEntry]) -> Vec<String> {
        summary(entries).into_iter().map(|(name, _, _)| name).collect()
    }

    fn row(name: &str, is_dir: bool, size: u64) -> (String, bool, u64) {
        (name.to_string(), is_dir, size)
    }

    // --- names and paths -------------------------------------------------------------------

    #[test]
    fn clean_name_keeps_only_a_safe_last_part() {
        assert_eq!(clean_name("a.txt"), Some("a.txt".to_string()));
        assert_eq!(clean_name("two words.txt"), Some("two words.txt".to_string()));
        assert_eq!(clean_name("../x"), Some("x".to_string()));
        assert_eq!(clean_name("dir/file"), Some("file".to_string()));
        assert_eq!(clean_name("../../etc/passwd"), Some("passwd".to_string()));
        assert_eq!(clean_name("dir/"), Some("dir".to_string()));
        assert_eq!(clean_name(".hidden"), Some(".hidden".to_string()));
        for refused in [
            "", ".", "..", "/", "a/..", "../", "x/.", "a\u{0}b", "a\nb", "a\rb", "a\u{7f}b",
            "a\\b", "x/a\\b", "\\",
        ] {
            assert_eq!(clean_name(refused), None, "{refused:?}");
        }
    }

    #[test]
    fn server_path_joins_onto_the_mount_folder() {
        let mut target = Target::default();
        for login_folder in ["", "/"] {
            target.dir = login_folder.to_string();
            assert_eq!(server_path(&target, "").unwrap(), ".");
            assert_eq!(server_path(&target, "a").unwrap(), "a");
            assert_eq!(server_path(&target, "a/b c/d.txt").unwrap(), "a/b c/d.txt");
            // Never absolute by itself.
            assert_eq!(server_path(&target, "/etc//passwd/").unwrap(), "etc/passwd");
        }
        for absolute in ["/pub", "/pub/"] {
            target.dir = absolute.to_string();
            assert_eq!(server_path(&target, "").unwrap(), "/pub");
            assert_eq!(server_path(&target, "a/b").unwrap(), "/pub/a/b");
            assert_eq!(server_path(&target, "/a").unwrap(), "/pub/a");
        }
        target.dir = "files/mine".to_string();
        assert_eq!(server_path(&target, "").unwrap(), "files/mine");
        assert_eq!(server_path(&target, "a").unwrap(), "files/mine/a");
    }

    #[test]
    fn server_path_refuses_ways_out_of_the_mount() {
        let mut target = Target { dir: "/pub".to_string(), ..Target::default() };
        for refused in [
            "..", "a/../b", "../a", "a/..", ".", "a/./b", "a\\b", "\\", "..\\..", "a\nb",
            "a\r\nDELE x", "a\u{0}",
        ] {
            assert_eq!(server_path(&target, refused), Err(BAD_NAME.to_string()), "{refused:?}");
        }
        target.dir = "/pub\r\nDELE x".to_string();
        assert_eq!(server_path(&target, "a"), Err(BAD_FOLDER.to_string()));
    }

    #[test]
    fn the_top_of_the_mount_is_never_an_item() {
        // No server is asked: the target has no address, and that isn't what is complained about.
        let target = Target::default();
        let here = Path::new("unused");
        for top in ["", "/", "//"] {
            assert_eq!(remove(&target, top, true), Err(NO_NAME.to_string()));
            assert_eq!(remove(&target, top, false), Err(NO_NAME.to_string()));
            assert_eq!(make_dir(&target, top), Err(NO_NAME.to_string()));
            assert_eq!(rename(&target, top, "a"), Err(NO_NAME.to_string()));
            assert_eq!(rename(&target, "a", top), Err(NO_NAME.to_string()));
            assert_eq!(download(&target, top, here), Err(NO_NAME.to_string()));
            assert_eq!(upload(&target, here, top), Err(NO_NAME.to_string()));
        }
        assert_eq!(list(&target, ""), Err(NO_HOST.to_string()));
    }

    // --- reading listing lines -------------------------------------------------------------

    #[test]
    fn mlsd_lines_are_read_whatever_extra_facts_they_have() {
        let entry = mlsd_entry(
            "type=file;size=12;modify=20200913122640;UNIX.mode=0644;unique=fd01g2; a; b.txt",
        )
        .unwrap();
        assert_eq!(entry.name, "a; b.txt");
        assert!(!entry.is_dir);
        assert_eq!(entry.size, 12);
        assert_eq!(entry.modified, Some(1_600_000_000));

        let entry = mlsd_entry("Type=dir;Modify=20200913122640.123;Size=4096; docs").unwrap();
        assert!(entry.is_dir);
        assert_eq!(entry.size, 0);
        assert_eq!(entry.modified, Some(1_600_000_000));

        let entry = mlsd_entry("type=OS.unix=slink:/somewhere;size=9; link").unwrap();
        assert!(!entry.is_dir);
        assert_eq!(entry.modified, None);

        assert!(mlsd_entry("type=cdir;modify=20200913122640; .").is_none());
        assert!(mlsd_entry("type=pdir;modify=20200913122640; ..").is_none());
        assert!(mlsd_entry("nonsense").is_none());
    }

    #[test]
    fn list_lines_without_a_year_never_land_far_in_the_future() {
        const DAY: u64 = 86_400;
        let now = 1_768_000_000; // 2026-01-09
        let december = 1_797_000_000; // 2026-12-11: what "Dec 11 10:40" is taken for that January
        assert_eq!(last_year_if_ahead(december, now), december - 365 * DAY);
        assert_eq!(last_year_if_ahead(now - 5 * DAY, now), now - 5 * DAY);
        assert_eq!(last_year_if_ahead(now + DAY, now), now + DAY);

        let entry = list_entry("-rw-r--r--   1 ftp ftp   42 Sep 13 2020 a b.txt", now).unwrap();
        assert_eq!((entry.name.as_str(), entry.is_dir, entry.size), ("a b.txt", false, 42));
        assert_eq!(entry.modified, Some(1_600_000_000 - 1_600_000_000 % DAY));
        // A year that is written is believed, also when it is ahead.
        let entry = list_entry("drwxr-xr-x   2 ftp ftp 4096 Jan 01 2031 later", now).unwrap();
        assert!(entry.is_dir && entry.size == 0);
        assert!(entry.modified.unwrap() > now + 365 * DAY);
        let entry = list_entry("09-13-20  12:46PM       <DIR>          dos folder", now).unwrap();
        assert_eq!((entry.name.as_str(), entry.is_dir), ("dos folder", true));
        assert!(list_entry("total 12", now).is_none());
    }

    // --- against the fake server -----------------------------------------------------------

    #[test]
    fn a_wrong_name_or_password_is_refused_plainly() {
        let server = Server::start(Setup::new(Feat::Mlsd));
        let refused = "The FTP server refused the name or password.";
        let mut target = server.target();
        target.password = "not-the-password".to_string();
        let error = list(&target, "").unwrap_err();
        assert_eq!(error, refused);
        assert!(!error.contains("not-the-password"));

        let mut target = server.target();
        target.user = "somebody".to_string();
        assert_eq!(list(&target, "").unwrap_err(), refused);
        // Nobody is let in without a name either.
        target.user = String::new();
        target.password = String::new();
        assert_eq!(make_dir(&target, "x").unwrap_err(), refused);
        assert!(!server.dir().join("x").exists());

        assert!(list(&server.target(), "").is_ok());
    }

    #[test]
    fn listing_is_the_same_through_mlsd_and_list() {
        let expected = vec![
            row("a.txt", false, 5),
            row("big.bin", false, 200_000),
            row("docs", true, 0),
            row("empty", false, 0),
            row("empty folder", true, 0),
            row("semi;colon.txt", false, 16),
            row("two words.txt", false, 12),
        ];
        for feat in [Feat::Mlsd, Feat::NoMlsd, Feat::OneLine, Feat::Unknown, Feat::Lying] {
            let server = Server::start(Setup::new(feat));
            fill(server.dir());
            let entries = list(&server.target(), "").unwrap();
            assert_eq!(summary(&entries), expected, "{feat:?}");

            let inside = list(&server.target(), "docs").unwrap();
            assert_eq!(summary(&inside), vec![row("inner.txt", false, 6)]);
            assert_eq!(list(&server.target(), "empty folder").unwrap(), Vec::new());
            assert!(list(&server.target(), "no such folder").is_err());
            assert!(list(&server.target(), "a.txt").is_err());

            // Which commands were used.
            assert!(server.saw("PASV") && !server.saw("EPSV"), "{feat:?}");
            assert!(server.saw("TYPE") && server.saw("QUIT"), "{feat:?}");
            assert_eq!(server.saw("MLSD"), matches!(feat, Feat::Mlsd | Feat::Lying), "{feat:?}");
            assert_eq!(server.saw("LIST"), feat != Feat::Mlsd, "{feat:?}");

            // MLSD tells the second, `ls -l` with a year only the day.
            let written = seconds_since_1970(
                fs::metadata(server.dir().join("a.txt")).unwrap().modified().unwrap(),
            )
            .unwrap();
            let told = entries.iter().find(|entry| entry.name == "a.txt").unwrap().modified;
            match feat {
                Feat::Mlsd => assert_eq!(told, Some(written)),
                _ => assert_eq!(told, Some(written - written % 86_400), "{feat:?}"),
            }
        }
    }

    #[test]
    fn download_gives_the_same_bytes_and_leaves_no_part_file() {
        let server = Server::start(Setup::new(Feat::Mlsd));
        fill(server.dir());
        let local = TempDir::new("local");

        let to = local.path().join("big copy.bin");
        assert_eq!(download(&server.target(), "big.bin", &to), Ok(200_000));
        assert_eq!(fs::read(&to).unwrap(), some_bytes(200_000));

        // Over a file that is there already, from a folder, and a file without bytes.
        assert_eq!(download(&server.target(), "docs/inner.txt", &to), Ok(6));
        assert_eq!(fs::read(&to).unwrap(), b"inside");
        let nothing = local.path().join("nothing");
        assert_eq!(download(&server.target(), "empty", &nothing), Ok(0));
        assert_eq!(fs::read(&nothing).unwrap(), b"");

        // A file that isn't there leaves nothing at all.
        let missing = local.path().join("missing.txt");
        let error = download(&server.target(), "no such file.txt", &missing).unwrap_err();
        assert_eq!(error, "That file could not be fetched from the FTP server.");

        // Nowhere to save it.
        let nowhere = local.path().join("no such folder").join("a.txt");
        assert_eq!(download(&server.target(), "a.txt", &nowhere), Err(CANT_SAVE.to_string()));

        let mut left: Vec<_> = fs::read_dir(local.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().to_string())
            .collect();
        left.sort();
        assert_eq!(left, ["big copy.bin", "nothing"]);
        assert!(server.saw("RETR") && server.saw("PASV") && !server.saw("EPSV"));
    }

    /// Encrypted storage, the whole way (remote.rs and sealed.rs) against the stand-in server: what is on
    /// the server is looked at as its bytes, not only fetched back.
    #[test]
    fn encrypted_storage_holds_sealed_files_under_their_shown_names() {
        use crate::accounts::{Mount, MountKind};
        use crate::{remote, sealed};
        use std::io::{Read, Write};
        let server = Server::start(Setup::new(Feat::Mlsd));
        let local = TempDir::new("sealed");
        let key = sealed::Key::from_bytes([9; 32]);
        let keys = sealed::Keys::of(key.clone());
        let mount = |encrypt: bool, is_sealed: bool| Mount { id: "m".into(), name: "Server".into(), kind: MountKind::Ftp, folder: Default::default(), nfs_source: String::new(), ftp: server.target(), s3: Default::default(), smb: Default::default(), encrypt, sealed: is_sealed, writable: true, everyone: true, owner: String::new(), groups: Vec::new() };
        let on = mount(true, true);
        let secret = b"The secret report: nobody but Fileflop reads this.".repeat(3000);
        let sealed_copy = |name: &str, content: &[u8]| {
            let p = local.path().join(name);
            let mut w = sealed::SealWriter::new(fs::File::create(&p).unwrap(), &key).unwrap();
            w.write_all(content).unwrap();
            w.finish().unwrap();
            p
        };
        let fetch = |m: &Mount, path: &str| {
            let to = local.path().join("fetched");
            let _ = fs::remove_file(&to);
            let is_sealed = remote::download(m, path, &to).unwrap();
            (is_sealed, fs::read(&to).unwrap())
        };
        let opened = |stored: &[u8]| {
            let mut out = Vec::new();
            sealed::OpenReader::open(std::io::Cursor::new(stored), &keys).unwrap().read_to_end(&mut out).unwrap();
            out
        };
        // A file another program put there stays readable and is shown as it is.
        fs::write(server.dir().join("plain.txt"), b"from another program").unwrap();
        fs::create_dir(server.dir().join("docs")).unwrap();

        remote::upload(&on, &sealed_copy("up", &secret), "report.txt").unwrap();
        let stored = fs::read(server.dir().join("report.txt.ffenc")).expect("stored with the ending");
        assert!(stored.starts_with(b"FFENC1") && !server.dir().join("report.txt").exists());
        assert!(!stored.windows(17).any(|w| w == b"The secret report"), "nothing readable on the server");
        assert_eq!(summary(&remote::list(&on, "").unwrap()), vec![row("docs", true, 0), row("plain.txt", false, 20), row("report.txt", false, secret.len() as u64)], "shown without the ending, with the content's size");
        let (is_sealed, bytes) = fetch(&on, "report.txt");
        assert!(is_sealed && opened(&bytes) == secret);
        assert_eq!(fetch(&on, "plain.txt"), (false, b"from another program".to_vec()));

        // In a folder; renamed and moved, it stays sealed; removed by its shown name.
        remote::upload(&on, &sealed_copy("up2", b"inside"), "docs/note.txt").unwrap();
        assert!(server.dir().join("docs/note.txt.ffenc").exists());
        remote::rename(&on, "docs/note.txt", "final note.txt").unwrap();
        assert!(server.dir().join("final note.txt.ffenc").exists() && !server.dir().join("docs/note.txt.ffenc").exists());
        assert_eq!(opened(&fetch(&on, "final note.txt").1), b"inside");
        remote::remove(&on, "final note.txt", false).unwrap();
        assert!(!server.dir().join("final note.txt.ffenc").exists());
        remote::rename(&on, "docs", "papers").unwrap();
        assert!(server.dir().join("papers").is_dir(), "a folder is renamed as before");

        // Sent again over a plain file of that name: the plain one goes, so the name is there once.
        remote::upload(&on, &sealed_copy("up3", b"now sealed"), "plain.txt").unwrap();
        assert!(!server.dir().join("plain.txt").exists() && server.dir().join("plain.txt.ffenc").exists());
        assert_eq!(names(&remote::list(&on, "").unwrap()).iter().filter(|n| *n == "plain.txt").count(), 1);

        // Both kinds of one name: the sealed one is shown with its ending, and renamed it stays a sealed file.
        fs::write(server.dir().join("twice.txt"), b"readable").unwrap();
        fs::write(server.dir().join("twice.txt.ffenc"), fs::read(server.dir().join("plain.txt.ffenc")).unwrap()).unwrap();
        assert!(names(&remote::list(&on, "").unwrap()).contains(&"twice.txt.ffenc".to_string()));
        remote::rename(&on, "twice.txt.ffenc", "once.txt").unwrap();
        assert!(server.dir().join("once.txt.ffenc").exists() && !server.dir().join("once.txt").exists());
        assert_eq!(opened(&fetch(&on, "once.txt").1), b"now sealed");
        assert_eq!(fs::read(server.dir().join("twice.txt")).unwrap(), b"readable");

        // The ending is Fileflop's own here.
        assert_eq!(remote::upload(&on, &sealed_copy("up4", b"x"), "mine.ffenc"), Err(sealed::OWN_ENDING.to_string()));
        assert_eq!(remote::rename(&on, "report.txt", "other.ffenc"), Err(sealed::OWN_ENDING.to_string()));

        // Storage where encryption was never switched on (a member's own): the stored names and bytes, as they
        // are. The server's key opens nothing there.
        let never = mount(false, false);
        assert!(names(&remote::list(&never, "").unwrap()).contains(&"report.txt.ffenc".to_string()));
        assert_eq!(fetch(&never, "report.txt.ffenc"), (false, stored.clone()));
        assert!(remote::download(&never, "report.txt", &local.path().join("no")).is_err());

        // Switched off again: what was sealed is still shown and opened, and what is sent now is plain.
        let read_only = mount(false, true);
        assert!(fetch(&read_only, "report.txt").0);
        let plain = local.path().join("plain copy");
        fs::write(&plain, b"readable again").unwrap();
        remote::upload(&read_only, &plain, "report.txt").unwrap();
        assert_eq!(fs::read(server.dir().join("report.txt")).unwrap(), b"readable again");
        assert!(!server.dir().join("report.txt.ffenc").exists(), "the sealed one of that name is gone");
    }

    #[test]
    fn upload_puts_the_same_bytes_on_the_server() {
        let server = Server::start(Setup::new(Feat::NoMlsd));
        fill(server.dir());
        let local = TempDir::new("local");
        let from = local.path().join("from here.bin");
        fs::write(&from, some_bytes(150_000)).unwrap();

        assert_eq!(upload(&server.target(), &from, "sent.bin"), Ok(150_000));
        assert_eq!(fs::read(server.dir().join("sent.bin")).unwrap(), some_bytes(150_000));
        assert_eq!(upload(&server.target(), &from, "docs/also sent.bin"), Ok(150_000));
        assert_eq!(
            fs::read(server.dir().join("docs").join("also sent.bin")).unwrap(),
            some_bytes(150_000)
        );

        // Over a file that is there, and a file without bytes.
        fs::write(&from, b"short now").unwrap();
        assert_eq!(upload(&server.target(), &from, "sent.bin"), Ok(9));
        assert_eq!(fs::read(server.dir().join("sent.bin")).unwrap(), b"short now");
        fs::write(&from, b"").unwrap();
        assert_eq!(upload(&server.target(), &from, "blank"), Ok(0));
        assert_eq!(fs::read(server.dir().join("blank")).unwrap(), b"");

        // Refused by the server, and nothing to read here.
        assert!(upload(&server.target(), &from, "no such folder/x.bin").is_err());
        let no_file = local.path().join("not here");
        assert_eq!(upload(&server.target(), &no_file, "x.bin"), Err(CANT_READ.to_string()));
        assert_eq!(upload(&server.target(), local.path(), "x.bin"), Err(CANT_READ.to_string()));
        assert!(!server.dir().join("x.bin").exists());
        assert!(server.saw("STOR"));
    }

    #[test]
    fn make_dir_rename_and_remove_change_the_server() {
        let server = Server::start(Setup::new(Feat::Mlsd));
        fill(server.dir());
        let target = server.target();
        let dir = server.dir();

        assert_eq!(make_dir(&target, "new folder"), Ok(()));
        assert!(dir.join("new folder").is_dir());
        assert_eq!(make_dir(&target, "docs/deeper"), Ok(()));
        assert!(dir.join("docs").join("deeper").is_dir());
        assert!(make_dir(&target, "new folder").is_err());

        assert_eq!(rename(&target, "a.txt", "b.txt"), Ok(()));
        assert!(!dir.join("a.txt").exists());
        assert_eq!(fs::read(dir.join("b.txt")).unwrap(), b"hello");
        assert_eq!(rename(&target, "b.txt", "new folder/c.txt"), Ok(()));
        assert_eq!(fs::read(dir.join("new folder").join("c.txt")).unwrap(), b"hello");
        assert_eq!(rename(&target, "new folder", "old folder"), Ok(()));
        assert!(dir.join("old folder").join("c.txt").is_file());
        assert_eq!(
            rename(&target, "no such file", "x").unwrap_err(),
            "The FTP server could not rename that."
        );

        assert_eq!(remove(&target, "old folder/c.txt", false), Ok(()));
        assert!(!dir.join("old folder").join("c.txt").exists());
        assert_eq!(
            remove(&target, "old folder/c.txt", false).unwrap_err(),
            "The FTP server could not remove that file."
        );
        assert_eq!(remove(&target, "old folder", true), Ok(()));
        assert!(!dir.join("old folder").exists());
        assert_eq!(remove(&target, "empty folder", true), Ok(()));
        assert!(!dir.join("empty folder").exists());
        assert_eq!(
            remove(&target, "no such folder", true).unwrap_err(),
            "The FTP server could not remove that folder."
        );
    }

    #[test]
    fn a_folder_that_is_not_empty_is_not_removed() {
        for feat in [Feat::Mlsd, Feat::NoMlsd] {
            let server = Server::start(Setup::new(feat));
            fill(server.dir());
            assert_eq!(
                remove(&server.target(), "docs", true).unwrap_err(),
                "That folder isn't empty."
            );
            assert!(server.dir().join("docs").join("inner.txt").is_file());
            // A folder is not removed as a file either.
            assert!(remove(&server.target(), "docs", false).is_err());
            assert!(server.dir().join("docs").is_dir());
        }
    }

    #[test]
    fn the_mount_folder_confines_everything() {
        let server = Server::start(Setup::new(Feat::Mlsd));
        fill(server.dir());
        fs::create_dir(server.dir().join("docs").join("deeper")).unwrap();
        fs::write(server.dir().join("docs").join("deeper").join("low.txt"), b"low").unwrap();
        let local = TempDir::new("local");

        for dir in ["docs", "/docs", "/docs/", "docs/"] {
            let mut target = server.target();
            target.dir = dir.to_string();
            assert_eq!(names(&list(&target, "").unwrap()), ["deeper", "inner.txt"], "{dir:?}");
            assert_eq!(names(&list(&target, "/").unwrap()), ["deeper", "inner.txt"]);
            assert_eq!(names(&list(&target, "deeper").unwrap()), ["low.txt"]);
            // What is beside the mount folder can't be named.
            assert_eq!(list(&target, ".."), Err(BAD_NAME.to_string()));
            assert_eq!(list(&target, "deeper/../.."), Err(BAD_NAME.to_string()));
            assert!(list(&target, "/empty folder").is_err());
            let to = local.path().join("got.txt");
            assert_eq!(download(&target, "../a.txt", &to), Err(BAD_NAME.to_string()));
            assert!(download(&target, "/a.txt", &to).is_err());
            assert!(!to.exists());

            assert_eq!(download(&target, "deeper/low.txt", &to), Ok(3));
            assert_eq!(upload(&target, &to, "up.txt"), Ok(3));
            assert_eq!(fs::read(server.dir().join("docs").join("up.txt")).unwrap(), b"low");
            assert_eq!(make_dir(&target, "made"), Ok(()));
            assert_eq!(rename(&target, "up.txt", "made/up.txt"), Ok(()));
            assert!(server.dir().join("docs").join("made").join("up.txt").is_file());
            assert_eq!(remove(&target, "made/up.txt", false), Ok(()));
            assert_eq!(remove(&target, "made", true), Ok(()));
            assert!(!server.dir().join("docs").join("made").exists());
            fs::remove_file(&to).unwrap();
        }
        // Nothing was touched outside the mount folder.
        assert_eq!(fs::read(server.dir().join("a.txt")).unwrap(), b"hello");
        assert!(!server.dir().join("up.txt").exists() && !server.dir().join("made").exists());

        let mut target = server.target();
        target.dir = "no such folder".to_string();
        assert!(list(&target, "").is_err());
    }

    #[test]
    fn hostile_names_in_a_listing_never_keep_a_separator() {
        for feat in [Feat::Mlsd, Feat::NoMlsd] {
            let mut setup = Setup::new(feat);
            setup.extra_names = [
                "..", ".", "../../etc/passwd", "a/b", "c\\d", "..\\e", "/", "/abs", "f\u{1}g",
                "../..",
            ]
            .map(String::from)
            .to_vec();
            let server = Server::start(setup);
            fs::write(server.dir().join("a.txt"), b"hello").unwrap();
            fs::write(server.dir().join("b"), b"the real b").unwrap();

            let entries = list(&server.target(), "").unwrap();
            for entry in &entries {
                assert!(!entry.name.contains(['/', '\\']), "{:?}", entry.name);
                assert!(!entry.name.chars().any(char::is_control), "{:?}", entry.name);
                assert!(!matches!(entry.name.as_str(), "" | "." | ".."), "{:?}", entry.name);
                assert_eq!(clean_name(&entry.name).as_deref(), Some(entry.name.as_str()));
            }
            // What is left are last parts only, each once: the real "b" came first.
            assert_eq!(names(&entries), ["a.txt", "abs", "b", "passwd"], "{feat:?}");
            let b = entries.iter().find(|entry| entry.name == "b").unwrap();
            assert_eq!(b.size, 10);
        }
    }

    #[test]
    fn the_address_in_the_pasv_answer_is_not_followed() {
        // The server names another machine for the data connection (still a loopback address,
        // where nothing listens). The data connection goes to the server itself all the same.
        let mut setup = Setup::new(Feat::NoMlsd);
        setup.pasv_host = [127, 0, 0, 2];
        let server = Server::start(setup);
        fill(server.dir());
        assert_eq!(names(&list(&server.target(), "docs").unwrap()), ["inner.txt"]);
        assert!(server.saw("PASV"));
    }

    // --- servers that can't be reached or don't answer -------------------------------------

    #[test]
    fn a_closed_port_can_not_be_reached() {
        let port = {
            let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
            listener.local_addr().unwrap().port()
        };
        let target = Target {
            host: "127.0.0.1".to_string(),
            port,
            password: "hush-hush".to_string(),
            ..Target::default()
        };
        let started = Instant::now();
        let error = list(&target, "").unwrap_err();
        assert_eq!(error, "Could not reach 127.0.0.1.");
        assert!(started.elapsed() < Duration::from_secs(TIMEOUT_SECONDS));
        assert_eq!(make_dir(&target, "x").unwrap_err(), "Could not reach 127.0.0.1.");
    }

    #[test]
    fn an_address_that_is_no_address_is_refused_without_repeating_it() {
        let mut target = Target::default();
        assert_eq!(list(&target, ""), Err(NO_HOST.to_string()));
        target.host = "ftp://me:hush-hush@127.0.0.1/".to_string();
        let error = list(&target, "").unwrap_err();
        assert_eq!(error, BAD_HOST);
        assert!(!error.contains("hush"));

        target.host = "127.0.0.1".to_string();
        target.user = "me\r\nDELE a.txt".to_string();
        assert_eq!(list(&target, ""), Err(BAD_LOGIN.to_string()));
    }

    #[test]
    fn a_server_that_never_answers_does_not_hang() {
        // Connections are taken by the system, and nothing is ever said on them.
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let target = Target {
            host: "127.0.0.1".to_string(),
            port: listener.local_addr().unwrap().port(),
            ..Target::default()
        };
        let started = Instant::now();
        let result = with_timeout(Duration::from_secs(1), || list(&target, ""));
        let took = started.elapsed();
        assert_eq!(result, Err("The FTP server took too long to answer.".to_string()));
        assert!(took >= Duration::from_millis(900), "{took:?}");
        assert!(took < Duration::from_secs(5), "{took:?}");
        drop(listener);
    }

    #[test]
    fn a_download_that_stalls_gives_up_after_one_timeout_and_leaves_nothing() {
        let mut setup = Setup::new(Feat::Mlsd);
        setup.stall_retr = Some(Duration::from_secs(10));
        let server = Server::start(setup);
        fill(server.dir());
        let local = TempDir::new("local");
        let to = local.path().join("a.txt");

        let started = Instant::now();
        let result =
            with_timeout(Duration::from_secs(1), || download(&server.target(), "a.txt", &to));
        let took = started.elapsed();
        assert_eq!(result, Err("The FTP server took too long to answer.".to_string()));
        // One timeout: no second wait to say goodbye to a server that isn't answering.
        assert!(took >= Duration::from_millis(900), "{took:?}");
        assert!(took < Duration::from_millis(1900), "{took:?}");
        assert_eq!(fs::read_dir(local.path()).unwrap().count(), 0);
    }
}
