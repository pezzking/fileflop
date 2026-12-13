//! External storage the server speaks to itself over the network: an FTP server (`ftp.rs`), an S3 bucket
//! (`s3.rs`) or an SMB share (`smb.rs`). One set of blocking operations for all three, used by the
//! `/api/remote/…` requests, and the rules they share for names and paths.
//!
//! Paths here are mount-relative: "" is the top, parts separated by '/'. Each kind joins them onto its own
//! top (a folder on the FTP server, a prefix in the bucket, a folder in the share) and never lets one lead
//! above it. Errors are short plain sentences that never hold a password, a key or what a server answered.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use crate::accounts::{Mount, MountKind};
use crate::{ftp, s3, smb};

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

/// The folders and files in a folder. Names that `clean_name` refuses are left out.
pub fn list(m: &Mount, path: &str) -> Result<Vec<RemoteEntry>, String> {
    match m.kind {
        MountKind::Ftp => ftp::list(&m.ftp, path),
        MountKind::S3 => s3::list(&m.s3, path),
        MountKind::Smb => smb::list(&m.smb, path),
        _ => Err(NOT_REMOTE.into()),
    }
}

/// Fetches a file into `to` (through a ".part" file that only becomes `to` when it is all there).
pub fn download(m: &Mount, path: &str, to: &Path) -> Result<u64, String> {
    match m.kind {
        MountKind::Ftp => ftp::download(&m.ftp, path, to),
        MountKind::S3 => s3::download(&m.s3, path, to),
        MountKind::Smb => smb::download(&m.smb, path, to),
        _ => Err(NOT_REMOTE.into()),
    }
}

/// Sends a local file, replacing a file of that name.
pub fn upload(m: &Mount, from: &Path, path: &str) -> Result<u64, String> {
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

/// Renames, or moves into another folder of the same mount.
pub fn rename(m: &Mount, from: &str, to: &str) -> Result<(), String> {
    match m.kind {
        MountKind::Ftp => ftp::rename(&m.ftp, from, to),
        MountKind::S3 => s3::rename(&m.s3, from, to),
        MountKind::Smb => smb::rename(&m.smb, from, to),
        _ => Err(NOT_REMOTE.into()),
    }
}

/// Removes a file, or a folder that is empty. There is no trash out there: the page asks first.
pub fn remove(m: &Mount, path: &str, is_dir: bool) -> Result<(), String> {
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
