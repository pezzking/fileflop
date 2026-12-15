//! Browsing and changing files in an S3 bucket (an "S3 mount"): AWS, or any other store that speaks the
//! S3 API.
//!
//! Every public function blocks and keeps nothing between calls but one HTTP agent for the call itself.
//! Requests are signed with AWS Signature Version 4 in the `Authorization` header (never in the address),
//! by the small signer below. Folders are key prefixes ending in '/'; a new empty folder is a zero-byte
//! object "name/".
//!
//! Nothing is logged or printed here. Errors are fixed plain sentences picked by the HTTP status and the
//! S3 error code: never the address, a key, or what the store answered. Every name from the store is
//! treated as untrusted. Redirects are never followed.

use std::fmt;
use std::fs;
use std::io::{self, Read};
use std::path::Path;
use std::time::Duration;

use chrono::{DateTime, Utc};
use fileflop_shared::api::S3Form;
use sha2::{Digest, Sha256};

use crate::remote::{clean_name, part_path, path_parts, PartFile, RemoteEntry};

pub const DEFAULT_REGION: &str = "us-east-1";
/// Connecting, and every read and write.
pub const TIMEOUT_SECONDS: u64 = 30;
/// Up to this size a file is sent in one request; above it in parts of this size (multipart upload).
pub const PART: usize = 16 * 1024 * 1024;
/// S3 copies at most this much in one request; larger files are not renamed here.
pub const MOST_COPY: u64 = 5 * 1024 * 1024 * 1024;
/// A folder with more files than this is not renamed or moved here (one copy and one delete each).
pub const MOST_FOLDER_KEYS: usize = 5000;
/// An upload has at most this many parts (S3's own limit).
const MOST_PARTS: u64 = 10_000;

/// Which store, which bucket, which keys, and the prefix inside the bucket that is the top of the mount.
#[derive(Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Target {
    /// "https://host[:port]" without a '/' at its end; empty: AWS.
    pub endpoint: String,
    pub region: String,
    pub bucket: String,
    /// "" (the whole bucket) or a prefix ending in '/'.
    pub prefix: String,
    pub access_key: String,
    pub secret_key: String,
    pub path_style: bool,
    /// Storage a member added: the server connects only to addresses outside this network (remote.rs).
    /// Set where the mount is handed out (`Accounts::remote_mounts_for`), never kept.
    #[serde(skip)]
    pub outside_only: bool,
}

impl fmt::Debug for Target {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // (The secret key is never printed.)
        f.debug_struct("Target").field("endpoint", &self.endpoint).field("region", &self.region).field("bucket", &self.bucket).field("prefix", &self.prefix).field("path_style", &self.path_style).finish_non_exhaustive()
    }
}

const NO_BUCKET_NAME: &str = "Fill in the bucket's name.";
const BAD_BUCKET: &str = "A bucket's name has only small letters, digits, dots and dashes.";
const BAD_ENDPOINT: &str = "Write the store's address as https://s3.example.org (with :port if it has one), or leave it empty for AWS.";
const BAD_REGION: &str = "The region is a name like eu-west-1, or empty.";
const NO_KEYS: &str = "Fill in the access key and the secret key.";
const BAD_KEYS: &str = "The access key or secret key has a character that can't be sent.";
const BAD_PREFIX: &str = "The folder in the bucket can't be used: no \"..\" or \".\" parts, no backslashes.";

const REFUSED_KEYS: &str = "The S3 store refused the access key or the secret key.";
const NOT_ALLOWED: &str = "The S3 store says this key is not allowed to do that.";
const NO_SUCH_BUCKET: &str = "The S3 store has no bucket of that name.";
const WRONG_REGION: &str = "The S3 store says the bucket is in another region, or the address is wrong. Check the region and the address.";
const GONE: &str = "That file or folder isn't there any more.";
const BUSY: &str = "The S3 store is busy. Try again later.";
const BROKEN: &str = "The S3 store had a problem with that. Try again later.";
const REFUSED: &str = "The S3 store refused to do that.";
const NOT_FOUND_HOST: &str = "The S3 store's address can't be found.";
const CANT_REACH: &str = "The S3 store can't be reached.";
const TOO_SLOW: &str = "The S3 store took too long to answer.";
const LOST: &str = "The connection to the S3 store was lost.";
const STRANGE: &str = "The S3 store gave an answer Fileflop doesn't understand.";
const BAD_NAME: &str = "That name can't be used in an S3 bucket.";
const NO_NAME: &str = "No file or folder was named.";
const NOT_EMPTY: &str = "That folder isn't empty.";
const TAKEN: &str = "There is a file or folder of that name already.";
const INTO_ITSELF: &str = "A folder can't be moved into itself.";
const TOO_BIG_TO_COPY: &str = "Files over 5 GB can't be renamed or moved in an S3 bucket here. Use another S3 tool for those.";
const TOO_MANY: &str = "That folder holds more than 5000 files. Rename or move it with another S3 tool.";
const TOO_BIG: &str = "That file is too big to send to an S3 store (at most 160 GB).";
const CANT_SAVE: &str = "Could not save the file on this computer.";
const CANT_READ: &str = "Could not read the file on this computer.";

impl Target {
    /// Checks the form and makes the target: the prefix gets its '/', the endpoint loses its own.
    pub fn from_form(f: &S3Form) -> Result<Target, String> {
        let endpoint = f.endpoint.trim().trim_end_matches('/').to_string();
        if !endpoint.is_empty() {
            check_endpoint(&endpoint)?;
        }
        let region = f.region.trim().to_string();
        if !region.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
            return Err(BAD_REGION.into());
        }
        let bucket = f.bucket.trim().to_string();
        if bucket.is_empty() {
            return Err(NO_BUCKET_NAME.into());
        }
        // (A little wider than AWS's own rule: other stores allow capitals and underscores.)
        if !bucket.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_')) || bucket.len() > 255 {
            return Err(BAD_BUCKET.into());
        }
        let access_key = f.access_key.trim().to_string();
        let secret_key = f.secret_key.trim().to_string();
        if access_key.is_empty() || secret_key.is_empty() {
            return Err(NO_KEYS.into());
        }
        if !access_key.chars().chain(secret_key.chars()).all(|c| c.is_ascii_graphic()) {
            return Err(BAD_KEYS.into());
        }
        let prefix = path_parts(f.prefix.trim()).ok_or_else(|| BAD_PREFIX.to_string())?;
        let prefix = if prefix.is_empty() { String::new() } else { format!("{}/", prefix.join("/")) };
        Ok(Target { endpoint, region, bucket, prefix, access_key, secret_key, path_style: f.path_style, outside_only: false })
    }

    fn region(&self) -> &str {
        if self.region.is_empty() {
            DEFAULT_REGION
        } else {
            &self.region
        }
    }
}

/// "https://host" or "http://host:port", nothing after it.
fn check_endpoint(endpoint: &str) -> Result<(), String> {
    let rest = endpoint.strip_prefix("https://").or_else(|| endpoint.strip_prefix("http://")).ok_or_else(|| BAD_ENDPOINT.to_string())?;
    let ok = !rest.is_empty() && rest.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':' | '[' | ']'));
    if ok {
        Ok(())
    } else {
        Err(BAD_ENDPOINT.into())
    }
}

/// Where it is, as the control panel shows it: "s3://bucket/prefix", with the store's address when it
/// isn't AWS. Never a key.
pub fn place(t: &Target) -> String {
    let at = if t.endpoint.is_empty() { String::new() } else { format!(" at {}", t.endpoint) };
    format!("s3://{}/{}{at}", t.bucket, t.prefix)
}

// ---------------------------------------------------------------------------------------------
// Keys
// ---------------------------------------------------------------------------------------------

/// The key of a folder (ending in '/', "" for the top of a bucket without prefix) for a mount path.
fn folder_key(t: &Target, path: &str) -> Result<String, String> {
    let parts = path_parts(path).ok_or_else(|| BAD_NAME.to_string())?;
    Ok(if parts.is_empty() { t.prefix.clone() } else { format!("{}{}/", t.prefix, parts.join("/")) })
}

/// The key of a file or folder inside the mount (without '/' at its end); the top itself is refused, so
/// it can never be removed, renamed or written over.
fn item_key(t: &Target, path: &str) -> Result<String, String> {
    let parts = path_parts(path).ok_or_else(|| BAD_NAME.to_string())?;
    if parts.is_empty() {
        return Err(NO_NAME.into());
    }
    Ok(format!("{}{}", t.prefix, parts.join("/")))
}

// ---------------------------------------------------------------------------------------------
// The public operations
// ---------------------------------------------------------------------------------------------

/// The folders and files in a folder (ListObjectsV2, '/' as the delimiter, page after page).
pub fn list(t: &Target, path: &str) -> Result<Vec<RemoteEntry>, String> {
    let folder = folder_key(t, path)?;
    let s = Session::new(t);
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    let mut token: Option<String> = None;
    for _ in 0..1000 {
        let page = s.list_page(&folder, Some("/"), token.as_deref(), 1000)?;
        for (key, size, modified) in page.files {
            let Some(rest) = key.strip_prefix(&folder) else { continue };
            // (The folder's own marker, and anything that isn't one plain name, are left out.)
            if rest.is_empty() || rest.contains('/') {
                continue;
            }
            if let Some(name) = clean_name(rest).filter(|n| n == rest) {
                if seen.insert((name.clone(), false)) {
                    out.push(RemoteEntry { name, is_dir: false, size, modified });
                }
            }
        }
        for p in page.folders {
            let Some(rest) = p.strip_prefix(&folder).and_then(|r| r.strip_suffix('/')) else { continue };
            if rest.contains('/') {
                continue;
            }
            if let Some(name) = clean_name(rest).filter(|n| n == rest) {
                if seen.insert((name.clone(), true)) {
                    out.push(RemoteEntry { name, is_dir: true, size: 0, modified: None });
                }
            }
        }
        match page.next {
            Some(next) => token = Some(next),
            None => return Ok(out),
        }
    }
    Ok(out)
}

/// Fetches a file into `to`, through a ".part" file. Returns the number of bytes.
pub fn download(t: &Target, path: &str, to: &Path) -> Result<u64, String> {
    let key = item_key(t, path)?;
    let part = part_path(to).ok_or_else(|| CANT_SAVE.to_string())?;
    let s = Session::new(t);
    let answer = s.send("GET", &key, &[], &[], None)?;
    let expected: Option<u64> = answer.header("content-length").and_then(|v| v.parse().ok());
    let mut body = answer.into_reader();
    let mut file = PartFile::create(part).map_err(|_| CANT_SAVE.to_string())?;
    let mut buffer = vec![0u8; 256 * 1024];
    let mut bytes = 0u64;
    loop {
        let count = match body.read(&mut buffer) {
            Ok(0) => break,
            Ok(count) => count,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(io_error(&e).into()),
        };
        file.write(&buffer[..count]).map_err(|_| CANT_SAVE.to_string())?;
        bytes += count as u64;
    }
    if expected.is_some_and(|n| n != bytes) {
        return Err(LOST.into());
    }
    file.finish(to).map_err(|_| CANT_SAVE.to_string())?;
    Ok(bytes)
}

/// Sends a local file, replacing a file of that name: in one request up to `PART`, else in parts.
pub fn upload(t: &Target, from: &Path, path: &str) -> Result<u64, String> {
    let key = item_key(t, path)?;
    let mut file = fs::File::open(from).ok().filter(|f| f.metadata().map(|m| m.is_file()).unwrap_or(false)).ok_or_else(|| CANT_READ.to_string())?;
    let size = file.metadata().map(|m| m.len()).map_err(|_| CANT_READ.to_string())?;
    let s = Session::new(t);
    if size <= PART as u64 {
        let mut body = Vec::with_capacity(size as usize);
        file.read_to_end(&mut body).map_err(|_| CANT_READ.to_string())?;
        s.send("PUT", &key, &[], &[], Some(&body))?;
        return Ok(body.len() as u64);
    }
    if size.div_ceil(PART as u64) > MOST_PARTS {
        return Err(TOO_BIG.into());
    }
    // Multipart: started, the parts, then completed; given up (and the parts thrown away) on any failure.
    let started = s.send("POST", &key, &[("uploads", "")], &[], Some(&[]))?;
    let text = read_text(started)?;
    let id = xml_field(&text, "UploadId").ok_or_else(|| STRANGE.to_string())?;
    let sent = (|| {
        let mut tags = Vec::new();
        let mut buffer = vec![0u8; PART];
        let mut number = 1u32;
        let mut bytes = 0u64;
        loop {
            let filled = fill(&mut file, &mut buffer).map_err(|_| CANT_READ.to_string())?;
            if filled == 0 {
                break;
            }
            let n = number.to_string();
            let answer = s.send("PUT", &key, &[("partNumber", &n), ("uploadId", &id)], &[], Some(&buffer[..filled]))?;
            let tag = answer.header("etag").map(str::to_string).ok_or_else(|| STRANGE.to_string())?;
            tags.push((number, tag));
            bytes += filled as u64;
            number += 1;
        }
        let mut xml = String::from("<CompleteMultipartUpload>");
        for (n, tag) in &tags {
            xml.push_str(&format!("<Part><PartNumber>{n}</PartNumber><ETag>{}</ETag></Part>", xml_escape(tag)));
        }
        xml.push_str("</CompleteMultipartUpload>");
        let done = s.send("POST", &key, &[("uploadId", &id)], &[], Some(xml.as_bytes()))?;
        // (An error can come with status 200, in the body.)
        let text = read_text(done)?;
        if let Some(code) = error_code(&text) {
            return Err(by_code(0, &code).to_string());
        }
        Ok(bytes)
    })();
    if sent.is_err() {
        let _ = s.send("DELETE", &key, &[("uploadId", &id)], &[], None);
    }
    sent
}

/// Makes an empty folder: the zero-byte object "name/".
pub fn make_dir(t: &Target, path: &str) -> Result<(), String> {
    let key = item_key(t, path)?;
    let s = Session::new(t);
    if s.exists(&key)?.is_some() {
        return Err(TAKEN.into());
    }
    s.send("PUT", &format!("{key}/"), &[], &[], Some(&[]))?;
    Ok(())
}

/// Removes a file, or a folder that is empty (its marker, if it has one).
pub fn remove(t: &Target, path: &str, is_dir: bool) -> Result<(), String> {
    let key = item_key(t, path)?;
    let s = Session::new(t);
    if is_dir {
        let folder = format!("{key}/");
        let page = s.list_page(&folder, None, None, 2)?;
        if page.files.iter().any(|(k, _, _)| *k != folder) {
            return Err(NOT_EMPTY.into());
        }
        s.send("DELETE", &folder, &[], &[], None)?;
    } else {
        s.head(&key)?.ok_or_else(|| GONE.to_string())?;
        s.send("DELETE", &key, &[], &[], None)?;
    }
    Ok(())
}

/// Renames, or moves to another folder of the mount. S3 can't rename: each object is copied to its new
/// key, and the old ones are deleted only after every copy worked. Nothing that is there is replaced.
pub fn rename(t: &Target, from: &str, to: &str) -> Result<(), String> {
    let old = item_key(t, from)?;
    let new = item_key(t, to)?;
    if old == new {
        return Ok(());
    }
    if new.starts_with(&format!("{old}/")) {
        return Err(INTO_ITSELF.into());
    }
    let s = Session::new(t);
    let what = s.exists(&old)?.ok_or_else(|| GONE.to_string())?;
    if s.exists(&new)?.is_some() {
        return Err(TAKEN.into());
    }
    match what {
        Found::File(size) => {
            if size > MOST_COPY {
                return Err(TOO_BIG_TO_COPY.into());
            }
            s.copy(&old, &new)?;
            s.send("DELETE", &old, &[], &[], None)?;
        }
        Found::Folder => {
            let folder = format!("{old}/");
            let mut keys: Vec<(String, u64)> = Vec::new();
            let mut token: Option<String> = None;
            loop {
                let page = s.list_page(&folder, None, token.as_deref(), 1000)?;
                keys.extend(page.files.into_iter().map(|(k, size, _)| (k, size)));
                if keys.len() > MOST_FOLDER_KEYS {
                    return Err(TOO_MANY.into());
                }
                match page.next {
                    Some(next) => token = Some(next),
                    None => break,
                }
            }
            if keys.iter().any(|(_, size)| *size > MOST_COPY) {
                return Err(TOO_BIG_TO_COPY.into());
            }
            // A folder known only by the files in it gets no marker of its own; the files carry it over.
            // On a failed copy the copies made so far are removed again: the old folder is still whole.
            let mut made: Vec<String> = Vec::new();
            for (key, _) in &keys {
                let to = format!("{new}/{}", &key[folder.len()..]);
                if let Err(e) = s.copy(key, &to) {
                    for m in &made {
                        let _ = s.send("DELETE", m, &[], &[], None);
                    }
                    return Err(e);
                }
                made.push(to);
            }
            for (key, _) in &keys {
                s.send("DELETE", key, &[], &[], None)?;
            }
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Talking to the store
// ---------------------------------------------------------------------------------------------

enum Found {
    File(u64),
    Folder,
}

struct Page {
    /// Key, size, seconds since 1970.
    files: Vec<(String, u64, Option<u64>)>,
    folders: Vec<String>,
    next: Option<String>,
}

/// One operation's requests, over one agent (its connections are kept for the operation only).
struct Session<'a> {
    t: &'a Target,
    agent: ureq::Agent,
}

impl<'a> Session<'a> {
    fn new(t: &'a Target) -> Session<'a> {
        let limit = Duration::from_secs(TIMEOUT_SECONDS);
        let mut agent = ureq::AgentBuilder::new().redirects(0).timeout_connect(limit).timeout_read(limit).timeout_write(limit);
        if t.outside_only {
            // The addresses are checked as the connection is made, so a name can't change in between.
            agent = agent.resolver(|netloc: &str| {
                let found: Vec<std::net::SocketAddr> = std::net::ToSocketAddrs::to_socket_addrs(netloc)?.collect();
                crate::remote::reachable(found, true).map_err(|e| std::io::Error::new(std::io::ErrorKind::PermissionDenied, e))
            });
        }
        let agent = agent.build();
        Session { t, agent }
    }

    /// The scheme and host to connect to, and the path of `key` (already encoded) on it.
    fn address(&self, key: &str) -> (String, String, String) {
        let t = self.t;
        let (scheme, host) = if t.endpoint.is_empty() {
            ("https".to_string(), format!("s3.{}.amazonaws.com", t.region()))
        } else {
            let (scheme, host) = t.endpoint.split_once("://").unwrap_or(("https", &t.endpoint));
            (scheme.to_string(), host.to_string())
        };
        let encoded = key.split('/').map(uri_encode).collect::<Vec<_>>().join("/");
        // (A bucket with a dot in its name can't be a host name under the store's certificate.)
        if t.path_style || t.bucket.contains('.') {
            (scheme, host, format!("/{}/{encoded}", uri_encode(&t.bucket)))
        } else {
            (scheme, format!("{}.{host}", t.bucket), format!("/{encoded}"))
        }
    }

    /// One signed request. A status that isn't 2xx becomes its plain sentence.
    fn send(&self, method: &str, key: &str, query: &[(&str, &str)], headers: &[(&str, &str)], body: Option<&[u8]>) -> Result<ureq::Response, String> {
        let (scheme, host, path) = self.address(key);
        let now = Utc::now();
        let payload = hex(&Sha256::digest(body.unwrap_or(&[])));
        let mut all: Vec<(String, String)> = vec![("host".into(), host.clone()), ("x-amz-content-sha256".into(), payload.clone()), ("x-amz-date".into(), now.format("%Y%m%dT%H%M%SZ").to_string())];
        all.extend(headers.iter().map(|(k, v)| (k.to_ascii_lowercase(), v.to_string())));
        let request = Request { method, path: &path, query, headers: &all, payload: &payload };
        let authorization = sign(&request, &self.t.access_key, &self.t.secret_key, self.t.region(), "s3", now);
        let query_text = canonical_query(query);
        let url = if query_text.is_empty() { format!("{scheme}://{host}{path}") } else { format!("{scheme}://{host}{path}?{query_text}") };
        let mut r = self.agent.request(method, &url).set("Authorization", &authorization);
        for (k, v) in &all {
            r = r.set(k, v);
        }
        let result = match body {
            Some(b) => r.send_bytes(b),
            None => r.call(),
        };
        match result {
            Ok(answer) => Ok(answer),
            Err(ureq::Error::Status(status, answer)) => {
                let code = if method == "HEAD" { None } else { read_text(answer).ok().and_then(|t| error_code(&t)) };
                Err(by_code(status, code.as_deref().unwrap_or("")).to_string())
            }
            Err(ureq::Error::Transport(e)) => Err(transport_error(&e).to_string()),
        }
    }

    /// A file's size, None when there is no object of that key.
    fn head(&self, key: &str) -> Result<Option<u64>, String> {
        match self.send("HEAD", key, &[], &[], None) {
            Ok(answer) => Ok(Some(answer.header("content-length").and_then(|v| v.parse().ok()).unwrap_or(0))),
            Err(e) if e == GONE => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// A file or folder of that key (a folder: anything under "key/").
    fn exists(&self, key: &str) -> Result<Option<Found>, String> {
        if let Some(size) = self.head(key)? {
            return Ok(Some(Found::File(size)));
        }
        let page = self.list_page(&format!("{key}/"), None, None, 1)?;
        Ok((!page.files.is_empty() || !page.folders.is_empty()).then_some(Found::Folder))
    }

    fn list_page(&self, prefix: &str, delimiter: Option<&str>, token: Option<&str>, most: u32) -> Result<Page, String> {
        let most = most.to_string();
        let mut query = vec![("list-type", "2"), ("max-keys", most.as_str()), ("prefix", prefix)];
        if let Some(d) = delimiter {
            query.push(("delimiter", d));
        }
        if let Some(t) = token {
            query.push(("continuation-token", t));
        }
        let answer = self.send("GET", "", &query, &[], None)?;
        parse_list(&read_text(answer)?)
    }

    /// Copies one object to another key of the same bucket (CopyObject).
    fn copy(&self, from: &str, to: &str) -> Result<(), String> {
        let source = format!("/{}/{}", self.t.bucket, from.split('/').map(uri_encode).collect::<Vec<_>>().join("/"));
        let answer = self.send("PUT", to, &[], &[("x-amz-copy-source", &source)], Some(&[]))?;
        // (An error can come with status 200, in the body.)
        let text = read_text(answer)?;
        match error_code(&text) {
            Some(code) => Err(by_code(0, &code).to_string()),
            None => Ok(()),
        }
    }
}

/// The answer's body as text, at most 16 MB of it.
fn read_text(answer: ureq::Response) -> Result<String, String> {
    let mut text = String::new();
    answer.into_reader().take(16 * 1024 * 1024).read_to_string(&mut text).map_err(|e| io_error(&e).to_string())?;
    Ok(text)
}

/// Reads until `buffer` is full or the file ends.
fn fill(file: &mut fs::File, buffer: &mut [u8]) -> io::Result<usize> {
    let mut filled = 0;
    while filled < buffer.len() {
        match file.read(&mut buffer[filled..]) {
            Ok(0) => break,
            Ok(n) => filled += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
    Ok(filled)
}

/// The sentence for an HTTP status and S3 error code (status 0: an error in a 200 answer's body).
fn by_code(status: u16, code: &str) -> &'static str {
    match code {
        "InvalidAccessKeyId" | "SignatureDoesNotMatch" | "InvalidToken" | "ExpiredToken" => return REFUSED_KEYS,
        "AccessDenied" | "AllAccessDisabled" | "AccountProblem" => return NOT_ALLOWED,
        "NoSuchBucket" => return NO_SUCH_BUCKET,
        "NoSuchKey" | "NoSuchUpload" => return GONE,
        "PermanentRedirect" | "AuthorizationHeaderMalformed" | "IllegalLocationConstraintException" | "TemporaryRedirect" => return WRONG_REGION,
        "SlowDown" | "ServiceUnavailable" | "RequestTimeout" => return BUSY,
        "InternalError" => return BROKEN,
        "EntityTooLarge" => return TOO_BIG,
        _ => {}
    }
    match status {
        301 | 307 | 308 => WRONG_REGION,
        400 => REFUSED,
        401 => REFUSED_KEYS,
        403 => NOT_ALLOWED,
        404 => GONE,
        409 => TAKEN,
        503 => BUSY,
        500..=599 => BROKEN,
        _ => REFUSED,
    }
}

fn transport_error(e: &ureq::Transport) -> &'static str {
    use std::error::Error;
    match e.kind() {
        ureq::ErrorKind::Dns => NOT_FOUND_HOST,
        ureq::ErrorKind::ConnectionFailed => CANT_REACH,
        ureq::ErrorKind::Io => match e.source().and_then(|s| s.downcast_ref::<io::Error>()) {
            Some(io) => io_error(io),
            None => LOST,
        },
        ureq::ErrorKind::InvalidUrl | ureq::ErrorKind::UnknownScheme => CANT_REACH,
        _ => STRANGE,
    }
}

fn io_error(e: &io::Error) -> &'static str {
    match e.kind() {
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => TOO_SLOW,
        _ => LOST,
    }
}

// ---------------------------------------------------------------------------------------------
// The answers (XML)
// ---------------------------------------------------------------------------------------------

/// A ListObjectsV2 answer: files, folders (common prefixes) and the token of the next page.
fn parse_list(text: &str) -> Result<Page, String> {
    let doc = roxmltree::Document::parse(text).map_err(|_| STRANGE.to_string())?;
    let root = doc.root_element();
    if !root.has_tag_name("ListBucketResult") {
        return Err(error_code(text).map(|c| by_code(0, &c)).unwrap_or(STRANGE).to_string());
    }
    let child = |n: roxmltree::Node, name: &str| n.children().find(|c| c.has_tag_name(name)).and_then(|c| c.text()).map(str::to_string);
    let mut page = Page { files: Vec::new(), folders: Vec::new(), next: None };
    for n in root.children().filter(|n| n.is_element()) {
        if n.has_tag_name("Contents") {
            let Some(key) = child(n, "Key") else { continue };
            let size = child(n, "Size").and_then(|s| s.parse().ok()).unwrap_or(0);
            let modified = child(n, "LastModified").and_then(|s| DateTime::parse_from_rfc3339(&s).ok()).and_then(|d| u64::try_from(d.timestamp()).ok());
            page.files.push((key, size, modified));
        } else if n.has_tag_name("CommonPrefixes") {
            if let Some(p) = child(n, "Prefix") {
                page.folders.push(p);
            }
        }
    }
    let truncated = child(root, "IsTruncated").is_some_and(|v| v == "true");
    page.next = child(root, "NextContinuationToken").filter(|t| truncated && !t.is_empty());
    Ok(page)
}

/// The `<Code>` of an `<Error>` answer.
fn error_code(text: &str) -> Option<String> {
    let doc = roxmltree::Document::parse(text).ok()?;
    let root = doc.root_element();
    if !root.has_tag_name("Error") {
        return None;
    }
    root.children().find(|c| c.has_tag_name("Code")).and_then(|c| c.text()).map(str::to_string)
}

/// The text of the first element of that name.
fn xml_field(text: &str, name: &str) -> Option<String> {
    let doc = roxmltree::Document::parse(text).ok()?;
    doc.descendants().find(|n| n.has_tag_name(name)).and_then(|n| n.text()).map(str::to_string)
}

fn xml_escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

// ---------------------------------------------------------------------------------------------
// Signature Version 4
// ---------------------------------------------------------------------------------------------

struct Request<'a> {
    method: &'a str,
    /// Already encoded, as sent.
    path: &'a str,
    query: &'a [(&'a str, &'a str)],
    /// Names in small letters; every one of them is signed.
    headers: &'a [(String, String)],
    /// The SHA-256 of the body, in hex.
    payload: &'a str,
}

/// Each byte but A–Z a–z 0–9 - . _ ~ as %XY (RFC 3986, as SigV4 wants it).
fn uri_encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn canonical_query(query: &[(&str, &str)]) -> String {
    let mut pairs: Vec<(String, String)> = query.iter().map(|(k, v)| (uri_encode(k), uri_encode(v))).collect();
    pairs.sort();
    pairs.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("&")
}

/// The `Authorization` header's value.
fn sign(r: &Request, access_key: &str, secret_key: &str, region: &str, service: &str, now: DateTime<Utc>) -> String {
    let stamp = now.format("%Y%m%dT%H%M%SZ").to_string();
    let day = now.format("%Y%m%d").to_string();
    let mut headers: Vec<(String, String)> = r.headers.iter().map(|(k, v)| (k.to_ascii_lowercase(), v.split_whitespace().collect::<Vec<_>>().join(" "))).collect();
    headers.sort();
    let canonical_headers: String = headers.iter().map(|(k, v)| format!("{k}:{v}\n")).collect();
    let signed: String = headers.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>().join(";");
    let canonical = format!("{}\n{}\n{}\n{canonical_headers}\n{signed}\n{}", r.method, r.path, canonical_query(r.query), r.payload);
    let scope = format!("{day}/{region}/{service}/aws4_request");
    let to_sign = format!("AWS4-HMAC-SHA256\n{stamp}\n{scope}\n{}", hex(&Sha256::digest(canonical.as_bytes())));
    let key = hmac(&hmac(&hmac(&hmac(format!("AWS4{secret_key}").as_bytes(), day.as_bytes()), region.as_bytes()), service.as_bytes()), b"aws4_request");
    let signature = hex(&hmac(&key, to_sign.as_bytes()));
    format!("AWS4-HMAC-SHA256 Credential={access_key}/{scope}, SignedHeaders={signed}, Signature={signature}")
}

/// HMAC-SHA256 (RFC 2104).
pub(crate) fn hmac(key: &[u8], data: &[u8]) -> [u8; 32] {
    let mut block = [0u8; 64];
    if key.len() > 64 {
        block[..32].copy_from_slice(&Sha256::digest(key));
    } else {
        block[..key.len()].copy_from_slice(key);
    }
    let mut inner = Sha256::new();
    inner.update(block.map(|b| b ^ 0x36));
    inner.update(data);
    let mut outer = Sha256::new();
    outer.update(block.map(|b| b ^ 0x5c));
    outer.update(inner.finalize());
    outer.finalize().into()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn at(stamp: &str) -> DateTime<Utc> {
        Utc.from_utc_datetime(&chrono::NaiveDateTime::parse_from_str(stamp, "%Y%m%dT%H%M%SZ").unwrap())
    }

    fn headers(list: &[(&str, &str)]) -> Vec<(String, String)> {
        list.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    const EMPTY: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

    #[test]
    fn hmac_matches_rfc_4231() {
        // Test case 2 of RFC 4231.
        assert_eq!(hex(&hmac(b"Jefe", b"what do ya want for nothing?")), "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843");
        // Test case 6: a key longer than a block.
        assert_eq!(hex(&hmac(&[0xaa; 131], b"Test Using Larger Than Block-Size Key - Hash Key First")), "60e431591ee0b67f0d8a26aacbf5b77f8e0bc6213728c5140546040f0ee37f54");
    }

    #[test]
    fn signature_matches_the_aws_test_suite() {
        // "get-vanilla" of AWS's Signature Version 4 test suite.
        let h = headers(&[("host", "example.amazonaws.com"), ("x-amz-date", "20150830T123600Z")]);
        let r = Request { method: "GET", path: "/", query: &[], headers: &h, payload: EMPTY };
        let auth = sign(&r, "AKIDEXAMPLE", "wJalrXUtnFEMI/K7MDENG+bPxRfiCYEXAMPLEKEY", "us-east-1", "service", at("20150830T123600Z"));
        assert_eq!(auth, "AWS4-HMAC-SHA256 Credential=AKIDEXAMPLE/20150830/us-east-1/service/aws4_request, SignedHeaders=host;x-amz-date, Signature=5fa00fa31553b73ebf1942676e86291e8372ff2a2260956d9b8aae1d763fbf31");
    }

    #[test]
    fn signature_matches_the_s3_examples() {
        // The examples in AWS's S3 documentation ("Signature calculations for the Authorization header").
        let key = ("AKIAIOSFODNN7EXAMPLE", "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY");
        let h = headers(&[("host", "examplebucket.s3.amazonaws.com"), ("range", "bytes=0-9"), ("x-amz-content-sha256", EMPTY), ("x-amz-date", "20130524T000000Z")]);
        let get = Request { method: "GET", path: "/test.txt", query: &[], headers: &h, payload: EMPTY };
        assert!(sign(&get, key.0, key.1, "us-east-1", "s3", at("20130524T000000Z")).ends_with("Signature=f0e8bdb87c964420e857bd35b5d6ed310bd44f0170aba48dd91039c6036bdb41"));
        let h = headers(&[("host", "examplebucket.s3.amazonaws.com"), ("x-amz-content-sha256", EMPTY), ("x-amz-date", "20130524T000000Z")]);
        let list = Request { method: "GET", path: "/", query: &[("max-keys", "2"), ("prefix", "J")], headers: &h, payload: EMPTY };
        assert!(sign(&list, key.0, key.1, "us-east-1", "s3", at("20130524T000000Z")).ends_with("Signature=34b48302e7b5fa45bde8084f4b7868a86f0a534bc59db6670ed5711ef69dc6f7"));
    }

    #[test]
    fn names_are_encoded_as_signed() {
        assert_eq!(uri_encode("a b+c&(1)é~"), "a%20b%2Bc%26%281%29%C3%A9~");
        assert_eq!(canonical_query(&[("prefix", "a/b"), ("list-type", "2"), ("uploads", "")]), "list-type=2&prefix=a%2Fb&uploads=");
    }

    fn target(prefix: &str) -> Target {
        Target::from_form(&S3Form { bucket: "files".into(), prefix: prefix.into(), access_key: "AKIAEXAMPLE".into(), secret_key: "made-up-secret".into(), ..Default::default() }).unwrap()
    }

    #[test]
    fn keys_stay_under_the_prefix() {
        let t = target("/team//docs/");
        assert_eq!(t.prefix, "team/docs/");
        assert_eq!(folder_key(&t, "").unwrap(), "team/docs/");
        assert_eq!(folder_key(&t, "/a/b/").unwrap(), "team/docs/a/b/");
        assert_eq!(item_key(&t, "a/x.txt").unwrap(), "team/docs/a/x.txt");
        assert_eq!(item_key(&t, "/").unwrap_err(), NO_NAME);
        for bad in ["..", "a/../../b", "a\\b", "./x"] {
            assert!(item_key(&t, bad).is_err() && folder_key(&t, bad).is_err(), "{bad}");
        }
        assert_eq!(target("").prefix, "");
        assert_eq!(folder_key(&target(""), "").unwrap(), "");
        assert!(Target::from_form(&S3Form { prefix: "a/../b".into(), ..t_form() }).is_err());
    }

    fn t_form() -> S3Form {
        S3Form { bucket: "files".into(), access_key: "AKIAEXAMPLE".into(), secret_key: "made-up-secret".into(), ..Default::default() }
    }

    #[test]
    fn the_form_is_checked() {
        assert_eq!(Target::from_form(&S3Form { bucket: String::new(), ..t_form() }).unwrap_err(), NO_BUCKET_NAME);
        assert_eq!(Target::from_form(&S3Form { secret_key: String::new(), ..t_form() }).unwrap_err(), NO_KEYS);
        assert_eq!(Target::from_form(&S3Form { endpoint: "s3.example.org".into(), ..t_form() }).unwrap_err(), BAD_ENDPOINT);
        assert_eq!(Target::from_form(&S3Form { endpoint: "https://s3.example.org/x?y".into(), ..t_form() }).unwrap_err(), BAD_ENDPOINT);
        assert_eq!(Target::from_form(&S3Form { endpoint: "https://s3.example.org:9000/".into(), ..t_form() }).unwrap().endpoint, "https://s3.example.org:9000");
        assert_eq!(Target::from_form(&S3Form { bucket: "a/b".into(), ..t_form() }).unwrap_err(), BAD_BUCKET);
        assert_eq!(Target::from_form(&S3Form { secret_key: "two words".into(), ..t_form() }).unwrap_err(), BAD_KEYS);
    }

    #[test]
    fn addresses_by_style() {
        let mut t = target("p");
        let s = Session::new(&t);
        assert_eq!(s.address("p/a b"), ("https".into(), "files.s3.us-east-1.amazonaws.com".into(), "/p/a%20b".into()));
        t.endpoint = "http://192.0.2.7:9000".into();
        t.path_style = true;
        let s = Session::new(&t);
        assert_eq!(s.address(""), ("http".into(), "192.0.2.7:9000".into(), "/files/".into()));
    }

    #[test]
    fn the_secret_is_never_shown() {
        let t = target("");
        assert!(!format!("{t:?}").contains("made-up-secret"));
        assert!(!place(&t).contains("made-up-secret") && !place(&t).contains("AKIAEXAMPLE"));
    }

    #[test]
    fn a_listing_is_read_with_its_escapes_and_next_page() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<ListBucketResult xmlns="http://s3.amazonaws.com/doc/2006-03-01/"><Name>files</Name><Prefix>p/</Prefix>
<IsTruncated>true</IsTruncated><NextContinuationToken>1/abc=</NextContinuationToken>
<Contents><Key>p/</Key><Size>0</Size></Contents>
<Contents><Key>p/Tom &amp; Jerry.txt</Key><LastModified>2026-12-01T10:00:00.000Z</LastModified><Size>12</Size></Contents>
<CommonPrefixes><Prefix>p/sub/</Prefix></CommonPrefixes></ListBucketResult>"#;
        let page = parse_list(xml).unwrap();
        assert_eq!(page.files[1], ("p/Tom & Jerry.txt".to_string(), 12, Some(1_796_119_200)));
        assert_eq!(page.folders, vec!["p/sub/".to_string()]);
        assert_eq!(page.next.as_deref(), Some("1/abc="));
        assert_eq!(parse_list("<Error><Code>AccessDenied</Code><Message>no</Message></Error>").err().as_deref(), Some(NOT_ALLOWED));
        assert_eq!(parse_list("not xml").err().as_deref(), Some(STRANGE));
    }

    #[test]
    fn errors_are_plain_and_fixed() {
        assert_eq!(by_code(403, "SignatureDoesNotMatch"), REFUSED_KEYS);
        assert_eq!(by_code(403, ""), NOT_ALLOWED);
        assert_eq!(by_code(404, "NoSuchBucket"), NO_SUCH_BUCKET);
        assert_eq!(by_code(301, ""), WRONG_REGION);
        assert_eq!(by_code(0, "InternalError"), BROKEN);
        assert_eq!(by_code(418, "SomethingNew"), REFUSED);
    }
}
