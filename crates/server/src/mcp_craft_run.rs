//! One run of a craft's command-line program for an agent (plan 061): started on a scratch folder of its own,
//! spoken to in lines of JSON (the Model Context Protocol over its input and output), and always stopped.
//!
//! The craft is given as little as it needs: its own arguments and no shell, no environment of Fileflop's (that
//! holds its secrets), a working folder, a home and a temporary folder inside the scratch folder. It has one
//! time limit for the whole run and one limit for all it says. Whatever way a run ends, its program and whatever
//! that started are killed and waited for, and the scratch folder is removed.
//!
//! The scratch folder is in the system's temporary folder, where the readable copies LibreOffice and the other
//! helpers get of encrypted files are too (`sealed::plain_copy`): in the deployments that is memory.

use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// A whole run, from the start of the program to what it saved.
const LONGEST: Duration = Duration::from_secs(60);
/// All a craft may say in one run, in bytes.
const MOST_SAID: u64 = 16 * 1024 * 1024;
/// Runs at once: of one person, and of everybody together.
const MOST_PER_PERSON: usize = 2;
const MOST_RUNS: usize = 4;

/// Why a run ended before its end.
#[derive(Debug, PartialEq)]
pub enum Trouble {
    NotStarted,
    TooLong,
    TooMuch,
    /// The program stopped by itself.
    Ended,
    /// It answered that it can't: its own words.
    Refused(String),
}

impl Trouble {
    pub fn sentence(&self) -> String {
        match self {
            Trouble::NotStarted => "The program for this kind of file couldn't be started.".into(),
            Trouble::TooLong => format!("It took longer than {} seconds, so it was stopped. Ask for less at once.", longest().as_secs()),
            Trouble::TooMuch => format!("The answers were longer than {} MB, so it was stopped. Ask for less at once.", MOST_SAID / 1024 / 1024),
            Trouble::Ended => "The program for this kind of file stopped. The file may be damaged.".into(),
            Trouble::Refused(words) => words.clone(),
        }
    }
}

/// (Tests shorten it; the image's build can't.)
fn longest() -> Duration {
    #[cfg(debug_assertions)]
    if let Some(s) = std::env::var("FILEFLOP_TEST_CRAFT_SECONDS").ok().and_then(|s| s.parse().ok()) {
        return Duration::from_secs(s);
    }
    LONGEST
}

// ───────────────────────── how many at once ─────────────────────────

static RUNNING: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// A run's place among those going on, given back when it is dropped.
pub struct Turn(String);

impl Turn {
    pub fn take(user: &str) -> Result<Turn, String> {
        let mut all = RUNNING.lock().unwrap_or_else(|e| e.into_inner());
        if all.iter().filter(|u| *u == user).count() >= MOST_PER_PERSON {
            return Err(format!("{MOST_PER_PERSON} documents are being worked on for this person now. Try again when one is done."));
        }
        if all.len() >= MOST_RUNS {
            return Err("Too many documents are being worked on here now. Try again in a minute.".into());
        }
        all.push(user.to_string());
        Ok(Turn(user.to_string()))
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        let mut all = RUNNING.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(i) = all.iter().position(|u| *u == self.0) {
            all.remove(i);
        }
    }
}

// ───────────────────────── the scratch folder ─────────────────────────

/// A folder only Fileflop's own user can look into, removed when it is dropped.
pub struct Scratch(PathBuf);

impl Scratch {
    pub fn make() -> std::io::Result<Scratch> {
        let mut id = [0u8; 12];
        getrandom::fill(&mut id).map_err(|_| std::io::Error::other("no random name"))?;
        let name: String = id.iter().map(|b| format!("{b:02x}")).collect();
        // (Without links in it, so what a craft says of its place is what Fileflop calls it.)
        let dir = std::fs::canonicalize(std::env::temp_dir())?.join(format!("fileflop-craft-{name}"));
        let mut b = std::fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut b, 0o700);
        b.create(&dir)?;
        let s = Scratch(dir);
        for inner in ["home", "tmp"] {
            std::fs::create_dir(s.0.join(inner))?;
        }
        Ok(s)
    }
    pub fn dir(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        if let Err(e) = std::fs::remove_dir_all(&self.0) {
            eprintln!("fileflop: the scratch folder {} couldn't be removed: {e}", self.0.display());
        }
    }
}

// ───────────────────────── the program ─────────────────────────

/// A craft that runs. (Dropped before its `Scratch`: declared after it.)
pub struct Session {
    child: Child,
    said: Receiver<Result<Vec<u8>, Trouble>>,
    /// To the thread that writes: a program that doesn't read its input can't hold a request up.
    ask: Sender<Vec<u8>>,
    until: Instant,
    last: u64,
}

impl Session {
    /// Starts `program` with these arguments in the scratch folder, and greets it.
    pub fn start(program: &Path, args: &[&std::ffi::OsStr], scratch: &Scratch) -> Result<Session, Trouble> {
        let (dir, home) = (scratch.dir(), scratch.dir().join("home"));
        let mut c = Command::new(program);
        c.args(args)
            .current_dir(dir)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", &home)
            .env("TMPDIR", dir.join("tmp"))
            .env("XDG_CONFIG_HOME", home.join("config"))
            .env("XDG_DATA_HOME", home.join("data"))
            .env("XDG_CACHE_HOME", home.join("cache"))
            .env("XDG_STATE_HOME", home.join("state"))
            .env("XDG_RUNTIME_DIR", home.join("run"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        // (A group of its own, so that what it may start is stopped with it.)
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut c, 0);
        let mut child = c.spawn().map_err(|_| Trouble::NotStarted)?;
        let (stdin, stdout) = (child.stdin.take(), child.stdout.take());
        let (say, said) = channel();
        let (ask, asked) = channel::<Vec<u8>>();
        // (From here on dropping it stops the program.)
        let mut s = Session { child, said, ask, until: Instant::now() + longest(), last: 0 };
        let (Some(mut stdin), Some(stdout)) = (stdin, stdout) else { return Err(Trouble::NotStarted) };
        // Both threads end by themselves once the program is gone: its input and output are closed then.
        std::thread::spawn(move || {
            while let Ok(line) = asked.recv() {
                if stdin.write_all(&line).and_then(|_| stdin.flush()).is_err() {
                    break;
                }
            }
        });
        std::thread::spawn(move || {
            let mut out = BufReader::new(stdout.take(MOST_SAID + 1));
            let mut all = 0u64;
            loop {
                let mut line = Vec::new();
                match out.read_until(b'\n', &mut line) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => all += n as u64,
                }
                if all > MOST_SAID {
                    let _ = say.send(Err(Trouble::TooMuch));
                    break;
                }
                if say.send(Ok(line)).is_err() {
                    break;
                }
            }
        });
        s.request("initialize", json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "fileflop", "version": env!("CARGO_PKG_VERSION") } }))?;
        s.send(json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
        Ok(s)
    }

    fn send(&self, v: Value) {
        let _ = self.ask.send(format!("{v}\n").into_bytes());
    }

    /// Asks one thing and waits for its answer, until the run's time is over.
    pub fn request(&mut self, method: &str, params: Value) -> Result<Value, Trouble> {
        self.last += 1;
        let id = self.last;
        self.send(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
        loop {
            let left = self.until.saturating_duration_since(Instant::now());
            let line = match self.said.recv_timeout(left) {
                Ok(line) => line?,
                Err(RecvTimeoutError::Timeout) => return Err(Trouble::TooLong),
                Err(RecvTimeoutError::Disconnected) => return Err(Trouble::Ended),
            };
            // (Anything else it says, such as news of how far it is, isn't looked at.)
            let Ok(mut v) = serde_json::from_slice::<Value>(&line) else { continue };
            if v.get("method").is_some() || v.get("id").and_then(Value::as_u64) != Some(id) {
                continue;
            }
            if let Some(e) = v.get("error") {
                return Err(Trouble::Refused(e.get("message").and_then(Value::as_str).unwrap_or("The program refused it.").to_string()));
            }
            return Ok(v.get_mut("result").map(Value::take).unwrap_or(Value::Null));
        }
    }

    /// Uses one of its tools: what it answered (its `content`), and whether it says that failed.
    pub fn tool(&mut self, name: &str, arguments: Value) -> Result<(Vec<Value>, bool), Trouble> {
        let mut v = self.request("tools/call", json!({ "name": name, "arguments": arguments }))?;
        let failed = v.get("isError").and_then(Value::as_bool).unwrap_or(false);
        let content = match v.get_mut("content").map(Value::take) {
            Some(Value::Array(parts)) => parts,
            _ => Vec::new(),
        };
        Ok((content, failed))
    }

    /// The same for what Fileflop itself asks: the text of the answer, or its words when it failed.
    pub fn own(&mut self, name: &str, arguments: Value) -> Result<String, Trouble> {
        let (content, failed) = self.tool(name, arguments)?;
        let text = content.iter().filter_map(|p| p.get("text").and_then(Value::as_str)).collect::<Vec<_>>().join("\n");
        if failed {
            Err(Trouble::Refused(text))
        } else {
            Ok(text)
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        // (Its whole group first: until it is waited for, its number can't be another program's.)
        #[cfg(unix)]
        if let Ok(pid) = i32::try_from(self.child.id()) {
            // SAFETY: kill takes two numbers and touches no memory; the group is the child's own.
            unsafe { libc::kill(-pid, libc::SIGKILL) };
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_runs_of_a_person_and_four_in_all() {
        let a = (Turn::take("a").unwrap(), Turn::take("a").unwrap());
        assert!(Turn::take("a").is_err());
        let b = (Turn::take("b").unwrap(), Turn::take("c").unwrap());
        assert!(Turn::take("d").is_err());
        drop(b);
        let _d = Turn::take("d").unwrap();
        assert!(Turn::take("a").is_err());
        drop(a);
        let _a = Turn::take("a").unwrap();
    }

    #[test]
    fn a_scratch_folder_is_for_its_user_only_and_goes() {
        let s = Scratch::make().unwrap();
        let dir = s.dir().to_path_buf();
        #[cfg(unix)]
        assert_eq!(std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(&dir).unwrap().permissions()) & 0o777, 0o700);
        std::fs::write(dir.join("home/x"), b"x").unwrap();
        drop(s);
        assert!(!dir.exists());
    }
}
