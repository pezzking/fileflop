//! Network folders (NFS). The dependable way is a folder the system has already connected;
//! Fileflop can also try to connect one itself, when the system lets an ordinary user do that.

use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// The system's connect command gets this long.
pub const CONNECT_SECONDS: u64 = 20;

/// "server:/exported/folder" — nothing that the connect command could take for an option.
pub fn valid_source(source: &str) -> Result<(), String> {
    let wrong = "Write the network folder as server:/folder, for example nas.local:/volume1/files.".to_string();
    let Some((host, path)) = source.split_once(":/") else { return Err(wrong) };
    let host_ok = !host.is_empty() && !host.starts_with('-') && host.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '[' | ']' | ':'));
    let path_ok = !path.split('/').any(|part| part == "..") && !path.chars().any(|c| c.is_control());
    if host_ok && path_ok {
        Ok(())
    } else {
        Err(wrong)
    }
}

/// Is something connected at this folder? (A connected folder lives on another device than the folder around it.)
pub fn is_connected(folder: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let (Ok(here), Some(Ok(above))) = (std::fs::metadata(folder), folder.parent().map(std::fs::metadata)) else { return false };
        here.dev() != above.dev()
    }
    #[cfg(not(unix))]
    {
        let _ = folder;
        false
    }
}

fn run(mut cmd: Command, seconds: u64) -> Result<(), String> {
    let mut child = cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped()).spawn().map_err(|e| format!("The system's connect command couldn't be started: {e}"))?;
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                if status.success() {
                    return Ok(());
                }
                let mut said = String::new();
                if let Some(mut err) = child.stderr.take() {
                    let _ = std::io::Read::read_to_string(&mut err, &mut said);
                }
                let said = said.lines().last().unwrap_or("").trim().to_string();
                return Err(if said.is_empty() { "The system refused.".to_string() } else { format!("The system said: {said}") });
            }
            Ok(None) => {
                if start.elapsed() > Duration::from_secs(seconds) {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err("The server didn't answer in time.".into());
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            Err(e) => return Err(e.to_string()),
        }
    }
}

/// Connects `source` at `folder` with the system's own command. Often only an administrator of the
/// computer may do this; then the answer says so and the folder has to be connected by the system.
pub fn connect(source: &str, folder: &Path) -> Result<(), String> {
    valid_source(source)?;
    if is_connected(folder) {
        return Ok(());
    }
    std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    if cfg!(windows) {
        return Err("On Windows, connect the network folder in Windows itself and add it here as a folder.".into());
    }
    let mut cmd = Command::new("mount");
    cmd.arg("-t").arg("nfs");
    if cfg!(target_os = "macos") {
        // Most servers only answer requests from a "reserved" port; macOS needs to be told.
        cmd.arg("-o").arg("resvport,soft");
    }
    cmd.arg(source).arg(folder);
    run(cmd, CONNECT_SECONDS)
}

pub fn disconnect(folder: &Path) -> Result<(), String> {
    if !is_connected(folder) {
        return Ok(());
    }
    let mut cmd = Command::new("umount");
    cmd.arg(folder);
    run(cmd, CONNECT_SECONDS)
}
