//! External storage the server speaks to itself over the network: an FTP server (`ftp.rs`), an S3 bucket
//! (`s3.rs`) or an SMB share (`smb.rs`). One set of blocking operations for all three, used by the
//! `/api/remote/…` requests, and the rules they share for names and paths.
//!
//! Where an admin or the environment switched encryption on (`Mount::sealed`, sealed.rs), a file can be on
//! the storage under its name with `.ffenc` after it. The page never sees that ending: `list` drops it, and
//! every other operation finds what is really there by listing the folder first. What is sent to and
//! fetched from the storage here is always the stored bytes; sealing and opening is done by the caller.
//!
//! Paths here are mount-relative: "" is the top, parts separated by '/'. Each kind joins them onto its own
//! top (a folder on the FTP server, a prefix in the bucket, a folder in the share) and never lets one lead
//! above it. Errors are short plain sentences that never hold a password, a key or what a server answered.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use crate::accounts::{Mount, MountKind};
use crate::{ftp, s3, sealed, smb};

/// One item in a folder of external storage.
#[derive(Clone, Debug, PartialEq)]
pub struct RemoteEntry {
    pub name: String,
    pub is_dir: bool,
    /// Always 0 for a folder.
    pub size: u64,
    /// Seconds since 1970, when the server tells.
    pub modified: Option<u64>,
}

const NOT_REMOTE: &str = "That isn't external storage the server connects to.";

pub const INSIDE_ONLY: &str = "That server is inside this network. Storage you add yourself can only be outside it. Ask an admin to add it.";

/// `FILEFLOP_MEMBERS_STORAGE_PRIVATE=1`: storage members add may be inside this network too.
pub static MEMBERS_PRIVATE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether an address is out on the internet: not this machine, nor a private, link-local, unique-local,
/// shared (CGNAT), unspecified, broadcast or multicast one. An IPv4 address inside IPv6 counts as itself.
pub fn is_outside(ip: std::net::IpAddr) -> bool {
    use std::net::{IpAddr, Ipv4Addr};
    let v4 = |a: Ipv4Addr| {
        let [x, y, ..] = a.octets();
        !(a.is_loopback() || a.is_private() || a.is_link_local() || a.is_broadcast() || a.is_multicast() || a.is_documentation() || x == 0 || x >= 240 || (x == 100 && (64..128).contains(&y)) || (x == 192 && y == 0 && a.octets()[2] == 0) || (x == 198 && (18..20).contains(&y)))
    };
    match ip {
        IpAddr::V4(a) => v4(a),
        IpAddr::V6(a) => {
            if let Some(inner) = a.to_ipv4_mapped() {
                return v4(inner);
            }
            let s = a.segments();
            // (NAT64: an IPv4 address in its last part.)
            if s[0] == 0x64 && s[1] == 0xff9b && s[2..6] == [0, 0, 0, 0] {
                return v4(Ipv4Addr::new((s[6] >> 8) as u8, s[6] as u8, (s[7] >> 8) as u8, s[7] as u8));
            }
            let first = s[0];
            !(a.is_loopback() || a.is_unspecified() || a.is_multicast() || (first & 0xfe00) == 0xfc00 || (first & 0xffc0) == 0xfe80 || (first & 0xffc0) == 0xfec0 || s[..6] == [0, 0, 0, 0, 0, 0] || (first == 0x2001 && s[1] == 0x0db8))
        }
    }
}

/// The addresses to connect to: for storage a member added (`outside_only`), only those outside this network
/// (unless `FILEFLOP_MEMBERS_STORAGE_PRIVATE=1`); none left is refused.
pub fn reachable(addresses: Vec<std::net::SocketAddr>, outside_only: bool) -> Result<Vec<std::net::SocketAddr>, String> {
    if !outside_only || MEMBERS_PRIVATE.load(std::sync::atomic::Ordering::Relaxed) {
        return Ok(addresses);
    }
    let kept: Vec<_> = addresses.into_iter().filter(|a| is_outside(a.ip())).collect();
    if kept.is_empty() {
        return Err(INSIDE_ONLY.to_string());
    }
    Ok(kept)
}

/// The folders and files in a folder. Names that `clean_name` refuses are left out.
pub fn list(m: &Mount, path: &str) -> Result<Vec<RemoteEntry>, String> {
    let stored = list_stored(m, path)?;
    Ok(if m.sealed { shown(stored) } else { stored })
}

/// A folder as the page is shown it: a sealed file under its name without the ending, with the size of its
/// content. When a file of that name is there too, the sealed one keeps its whole stored name.
pub fn shown(stored: Vec<RemoteEntry>) -> Vec<RemoteEntry> {
    let names: std::collections::HashSet<String> = stored.iter().map(|e| e.name.clone()).collect();
    stored
        .into_iter()
        .map(|mut e| {
            if let Some(name) = sealed::shown_name(&e.name).filter(|n| !e.is_dir && !names.contains(*n)) {
                e.size = sealed::plain_size(e.size).unwrap_or(e.size);
                e.name = name.to_string();
            }
            e
        })
        .collect()
}

/// What a shown name is on the storage, and whether that is a sealed file's name. None: nothing of that name.
pub fn stored_name(stored: &[RemoteEntry], name: &str) -> Option<(String, bool)> {
    if let Some(e) = stored.iter().find(|e| e.name == name) {
        return Some((e.name.clone(), !e.is_dir && sealed::shown_name(name).is_some()));
    }
    let with = format!("{name}{}", sealed::ENDING);
    stored.iter().find(|e| !e.is_dir && e.name == with).map(|e| (e.name.clone(), true))
}

/// A path as its folder and its last part.
fn split(path: &str) -> (&str, &str) {
    let path = path.trim_end_matches('/');
    match path.rsplit_once('/') {
        Some((dir, name)) => (dir, name),
        None => ("", path),
    }
}

fn join(dir: &str, name: &str) -> String {
    if dir.trim_matches('/').is_empty() {
        name.to_string()
    } else {
        format!("{}/{name}", dir.trim_end_matches('/'))
    }
}

/// Where a shown path really is, and whether it is a sealed file's name. What isn't there keeps its path.
fn find(m: &Mount, path: &str) -> Result<(String, bool), String> {
    if !m.sealed {
        return Ok((path.to_string(), false));
    }
    let (dir, name) = split(path);
    Ok(match stored_name(&list_stored(m, dir)?, name) {
        Some((stored, is_sealed)) => (join(dir, &stored), is_sealed),
        None => (path.to_string(), false),
    })
}

fn list_stored(m: &Mount, path: &str) -> Result<Vec<RemoteEntry>, String> {
    match m.kind {
        MountKind::Ftp => ftp::list(&m.ftp, path),
        MountKind::S3 => s3::list(&m.s3, path),
        MountKind::Smb => smb::list(&m.smb, path),
        _ => Err(NOT_REMOTE.into()),
    }
}

/// Fetches a file's stored bytes into `to` (through a ".part" file that only becomes `to` when it is all
/// there). True: it is stored under a sealed file's name, so the caller opens it (sealed.rs) when it starts as
/// one.
pub fn download(m: &Mount, path: &str, to: &Path) -> Result<bool, String> {
    let (stored, is_sealed) = find(m, path)?;
    download_stored(m, &stored, to)?;
    Ok(is_sealed)
}

fn download_stored(m: &Mount, path: &str, to: &Path) -> Result<u64, String> {
    match m.kind {
        MountKind::Ftp => ftp::download(&m.ftp, path, to),
        MountKind::S3 => s3::download(&m.s3, path, to),
        MountKind::Smb => smb::download(&m.smb, path, to),
        _ => Err(NOT_REMOTE.into()),
    }
}

/// Sends a local file, replacing a file of that name. Where `m.encrypt` is on, `from` must hold sealed bytes
/// already: it is stored under the name with `.ffenc`. A file of the same shown name of the other kind (plain
/// where this one is sealed, or the other way round) is removed once the new one is there.
pub fn upload(m: &Mount, from: &Path, path: &str) -> Result<u64, String> {
    if !m.sealed {
        return upload_stored(m, from, path);
    }
    let (dir, name) = split(path);
    if sealed::shown_name(name).is_some() {
        return Err(sealed::OWN_ENDING.into());
    }
    let there = list_stored(m, dir)?;
    let with = format!("{name}{}", sealed::ENDING);
    let (target, other) = if m.encrypt { (&with, name) } else { (&name.to_string(), with.as_str()) };
    let n = upload_stored(m, from, &join(dir, target))?;
    if there.iter().any(|e| !e.is_dir && e.name == other) {
        // (Not fatal: the new file is there; the old one would only show beside it.)
        let _ = remove_stored(m, &join(dir, other), false);
    }
    Ok(n)
}

fn upload_stored(m: &Mount, from: &Path, path: &str) -> Result<u64, String> {
    match m.kind {
        MountKind::Ftp => ftp::upload(&m.ftp, from, path),
        MountKind::S3 => s3::upload(&m.s3, from, path),
        MountKind::Smb => smb::upload(&m.smb, from, path),
        _ => Err(NOT_REMOTE.into()),
    }
}

pub fn make_dir(m: &Mount, path: &str) -> Result<(), String> {
    match m.kind {
        MountKind::Ftp => ftp::make_dir(&m.ftp, path),
        MountKind::S3 => s3::make_dir(&m.s3, path),
        MountKind::Smb => smb::make_dir(&m.smb, path),
        _ => Err(NOT_REMOTE.into()),
    }
}

/// Renames, or moves into another folder of the same mount. A sealed file stays one under its new name.
pub fn rename(m: &Mount, from: &str, to: &str) -> Result<(), String> {
    if !m.sealed {
        return rename_stored(m, from, to);
    }
    if sealed::shown_name(split(to).1).is_some() {
        return Err(sealed::OWN_ENDING.into());
    }
    let (stored, is_sealed) = find(m, from)?;
    // A sealed file keeps the ending under its new name, also one shown with it (a file of the same name
    // without it is there too): without the ending it would never be opened again.
    let to = if is_sealed { format!("{}{}", to.trim_end_matches('/'), sealed::ENDING) } else { to.to_string() };
    rename_stored(m, &stored, &to)
}

fn rename_stored(m: &Mount, from: &str, to: &str) -> Result<(), String> {
    match m.kind {
        MountKind::Ftp => ftp::rename(&m.ftp, from, to),
        MountKind::S3 => s3::rename(&m.s3, from, to),
        MountKind::Smb => smb::rename(&m.smb, from, to),
        _ => Err(NOT_REMOTE.into()),
    }
}

/// Removes a file, or a folder that is empty. There is no trash out there: the page asks first.
pub fn remove(m: &Mount, path: &str, is_dir: bool) -> Result<(), String> {
    if is_dir {
        return remove_stored(m, path, true);
    }
    remove_stored(m, &find(m, path)?.0, false)
}

fn remove_stored(m: &Mount, path: &str, is_dir: bool) -> Result<(), String> {
    match m.kind {
        MountKind::Ftp => ftp::remove(&m.ftp, path, is_dir),
        MountKind::S3 => s3::remove(&m.s3, path, is_dir),
        MountKind::Smb => smb::remove(&m.smb, path, is_dir),
        _ => Err(NOT_REMOTE.into()),
    }
}

/// Where it is, as the control panel shows it: never a password or a key.
pub fn place(m: &Mount) -> String {
    match m.kind {
        MountKind::Ftp => format!(
            "ftp://{}{}{}",
            m.ftp.host,
            if m.ftp.port != 0 && m.ftp.port != ftp::DEFAULT_PORT { format!(":{}", m.ftp.port) } else { String::new() },
            if m.ftp.dir.starts_with('/') { m.ftp.dir.clone() } else { format!("/{}", m.ftp.dir) }
        ),
        MountKind::S3 => s3::place(&m.s3),
        MountKind::Smb => smb::place(&m.smb),
        _ => m.folder.display().to_string(),
    }
}

// ---------------------------------------------------------------------------------------------
// Names and paths
// ---------------------------------------------------------------------------------------------

/// A name from the server made safe to use as a local file name: the last path part only
/// ("../x" gives "x", "dir/" gives "dir"). None for "", "." and "..", and for a name with a
/// backslash, a NUL or any other control character.
pub fn clean_name(name: &str) -> Option<String> {
    if name.chars().any(char::is_control) {
        return None;
    }
    let last = name.trim_end_matches('/').rsplit('/').next().unwrap_or("");
    if last.is_empty() || last == "." || last == ".." || last.contains('\\') {
        return None;
    }
    Some(last.to_string())
}

/// The parts of a mount-relative path; None for any "." or ".." part, a backslash or a control
/// character. Empty parts (a leading, trailing or doubled '/') are dropped, so a path can never
/// become absolute by itself.
pub fn path_parts(path: &str) -> Option<Vec<&str>> {
    if path.contains('\\') || path.chars().any(char::is_control) {
        return None;
    }
    let parts: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
    if parts.iter().any(|part| *part == "." || *part == "..") {
        return None;
    }
    Some(parts)
}

// ---------------------------------------------------------------------------------------------
// The ".part" file of a download
// ---------------------------------------------------------------------------------------------

/// `to` with ".part" after its whole name ("a.txt" gives "a.txt.part").
pub fn part_path(to: &Path) -> Option<PathBuf> {
    let mut name = to.file_name()?.to_os_string();
    name.push(".part");
    Some(to.with_file_name(name))
}

/// The file a download is written to. It is removed when dropped, unless `finish` gave it its
/// real name.
pub struct PartFile {
    file: Option<fs::File>,
    path: PathBuf,
    finished: bool,
}

impl PartFile {
    pub fn create(path: PathBuf) -> io::Result<PartFile> {
        let file = fs::File::create(&path)?;
        Ok(PartFile { file: Some(file), path, finished: false })
    }

    pub fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        match self.file.as_mut() {
            Some(file) => file.write_all(bytes),
            None => Err(io::ErrorKind::NotFound.into()),
        }
    }

    pub fn finish(mut self, to: &Path) -> io::Result<()> {
        if let Some(mut file) = self.file.take() {
            file.flush()?;
        }
        fs::rename(&self.path, to)?;
        self.finished = true;
        Ok(())
    }
}

impl Drop for PartFile {
    fn drop(&mut self) {
        // Closed first: an open file can't be removed everywhere.
        self.file = None;
        if !self.finished {
            let _ = fs::remove_file(&self.path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_parts_never_lead_out() {
        assert_eq!(path_parts("/a//b/"), Some(vec!["a", "b"]));
        assert_eq!(path_parts(""), Some(vec![]));
        for bad in ["..", "a/../b", "./a", "a\\b", "a\nb", "a\0"] {
            assert_eq!(path_parts(bad), None, "{bad:?}");
        }
    }

    fn entry(name: &str, is_dir: bool, size: u64) -> RemoteEntry {
        RemoteEntry { name: name.into(), is_dir, size, modified: None }
    }

    #[test]
    fn sealed_files_are_shown_by_their_name_and_found_again() {
        let one_block = (sealed::HEADER + 16 + 500) as u64;
        let stored = vec![
            entry("report.pdf.ffenc", false, one_block),
            entry("plain.txt", false, 20),
            // Both kinds of one name: the plain one has the name, the sealed one keeps its whole stored name.
            entry("both.txt", false, 5),
            entry("both.txt.ffenc", false, one_block),
            // A folder is never a sealed file, whatever its name; nor is a name that is only the ending.
            entry("folder.ffenc", true, 0),
            entry(".ffenc", false, 3),
            // Too short to be sealed: its size is shown as it is.
            entry("short.ffenc", false, 10),
        ];
        let seen: Vec<(String, u64)> = shown(stored.clone()).into_iter().map(|e| (e.name, e.size)).collect();
        assert_eq!(seen, vec![("report.pdf".into(), 500), ("plain.txt".into(), 20), ("both.txt".into(), 5), ("both.txt.ffenc".into(), one_block), ("folder.ffenc".into(), 0), (".ffenc".into(), 3), ("short".into(), 10)]);
        assert_eq!(stored_name(&stored, "report.pdf"), Some(("report.pdf.ffenc".into(), true)));
        assert_eq!(stored_name(&stored, "plain.txt"), Some(("plain.txt".into(), false)));
        assert_eq!(stored_name(&stored, "both.txt"), Some(("both.txt".into(), false)));
        assert_eq!(stored_name(&stored, "both.txt.ffenc"), Some(("both.txt.ffenc".into(), true)));
        assert_eq!(stored_name(&stored, "folder.ffenc"), Some(("folder.ffenc".into(), false)));
        assert_eq!(stored_name(&stored, "folder"), None, "a folder isn't found without its ending");
        assert_eq!(stored_name(&stored, "nothing"), None);
        assert_eq!((split("a/b/c.txt"), split("c.txt"), split("a/b/")), (("a/b", "c.txt"), ("", "c.txt"), ("a", "b")));
        assert_eq!((join("", "x"), join("a/b", "x"), join("/", "x")), ("x".to_string(), "a/b/x".to_string(), "x".to_string()));
    }

    #[test]
    fn a_remote_mount_is_never_a_folder_of_this_computer() {
        for kind in [MountKind::Ftp, MountKind::S3, MountKind::Smb] {
            assert!(kind.is_remote());
        }
        for kind in [MountKind::Folder, MountKind::Nfs] {
            assert!(!kind.is_remote());
        }
    }
}
