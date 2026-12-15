//! Who is signed in: one line per browser, kept in the data folder so a restart or an update signs nobody out.
//! Only the SHA-256 of a session's cookie is kept, never the cookie itself: the file signs nobody in.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::PathBuf;

/// Each use of a session makes it last this long again.
pub const SESSION_SECONDS: u64 = 30 * 24 * 3600;
/// Its new last day is written down at most this often, not at every request.
const WRITE_AGAIN: u64 = 24 * 3600;

#[derive(Clone, Serialize, Deserialize)]
struct Session {
    user: String,
    expires: u64,
    /// `expires` as it was last written to the file.
    #[serde(skip)]
    written: u64,
}

/// The sessions, by the SHA-256 of their cookie.
#[derive(Default)]
pub struct Sessions {
    /// The file they are kept in; None: only in memory.
    file: Option<PathBuf>,
    list: HashMap<String, Session>,
}

fn hash_of(token: &str) -> String {
    Sha256::digest(token.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

impl Sessions {
    /// Those of the last run that haven't ended. A file that can't be read: everyone signs in again.
    pub fn open(file: PathBuf, now: u64) -> Sessions {
        let mut list: HashMap<String, Session> = crate::sealed::own_text(&file).and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        list.retain(|_, s| s.expires > now);
        for s in list.values_mut() {
            s.written = s.expires;
        }
        Sessions { file: Some(file), list }
    }

    pub fn start(&mut self, token: &str, user: &str, now: u64) {
        self.list.retain(|_, s| s.expires > now);
        self.list.insert(hash_of(token), Session { user: user.to_string(), expires: now + SESSION_SECONDS, written: 0 });
        self.write();
    }

    pub fn end(&mut self, token: &str) {
        if self.list.remove(&hash_of(token)).is_some() {
            self.write();
        }
    }

    /// Ends every session of a person but the one given.
    pub fn end_others(&mut self, user: &str, keep: Option<&str>) {
        let keep = keep.map(hash_of);
        let before = self.list.len();
        self.list.retain(|h, s| s.user != user || Some(h) == keep.as_ref());
        if self.list.len() != before {
            self.write();
        }
    }

    /// Whose session this is; using it makes it last longer.
    pub fn user_of(&mut self, token: &str, now: u64) -> Option<String> {
        let hash = hash_of(token);
        let s = self.list.get_mut(&hash)?;
        if s.expires <= now {
            self.list.remove(&hash);
            self.write();
            return None;
        }
        s.expires = now + SESSION_SECONDS;
        let user = s.user.clone();
        if s.expires >= s.written + WRITE_AGAIN {
            self.write();
        }
        Some(user)
    }

    /// (Not being able to write is no reason to keep someone out: they sign in again after a restart.)
    fn write(&mut self) {
        let Some(file) = &self.file else { return };
        let Ok(text) = serde_json::to_string(&self.list) else { return };
        match crate::sealed::own_write_private(file, text.as_bytes()) {
            Ok(()) => self.list.values_mut().for_each(|s| s.written = s.expires),
            Err(e) => eprintln!("fileflop: who is signed in couldn't be written down, so a restart will ask people to sign in again: {e}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_restart_signs_nobody_out_and_the_file_signs_nobody_in() {
        let scratch = crate::tests::scratch("sessions");
        let file = scratch.join("sessions.json");
        let mut s = Sessions::open(file.clone(), 1000);
        s.start("cookie-of-alice", "alice", 1000);
        s.start("cookie-of-riley", "riley", 1000);
        s.start("other-of-riley", "riley", 1000);
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(!text.contains("cookie-of") && !text.contains("other-of"), "only hashes are kept");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
        }
        // What the file holds isn't a cookie.
        let hash = hash_of("cookie-of-alice");
        assert!(text.contains(&hash));

        let mut s = Sessions::open(file.clone(), 2000);
        assert_eq!(s.user_of("cookie-of-alice", 2000).as_deref(), Some("alice"));
        assert_eq!(s.user_of(&hash, 2000), None);
        // Signed out stays signed out, also after a restart.
        s.end("cookie-of-alice");
        let mut s = Sessions::open(file.clone(), 2000);
        assert_eq!(s.user_of("cookie-of-alice", 2000), None);
        // A new password: only the browser it was set in stays.
        s.end_others("riley", Some("cookie-of-riley"));
        let mut s = Sessions::open(file.clone(), 2000);
        assert_eq!(s.user_of("other-of-riley", 2000), None);
        assert_eq!(s.user_of("cookie-of-riley", 2000).as_deref(), Some("riley"));
    }

    #[test]
    fn a_session_lasts_while_it_is_used_and_ends_when_it_isnt() {
        let scratch = crate::tests::scratch("sessions-end");
        let file = scratch.join("sessions.json");
        let mut s = Sessions::open(file.clone(), 0);
        s.start("used", "alice", 0);
        s.start("not-used", "alice", 0);
        let later = SESSION_SECONDS - 10;
        assert!(s.user_of("used", later).is_some());
        // Its new end was written down, without signing in again.
        let mut s = Sessions::open(file.clone(), SESSION_SECONDS + 10);
        assert_eq!(s.user_of("used", SESSION_SECONDS + 10).as_deref(), Some("alice"));
        assert_eq!(s.user_of("not-used", SESSION_SECONDS + 10), None);
        // A file that isn't one: nobody is signed in, and it starts anew.
        std::fs::write(&file, "nonsense").unwrap();
        let mut s = Sessions::open(file, 0);
        assert_eq!(s.user_of("used", 0), None);
    }
}
