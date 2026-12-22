//! One-time tickets for an agent's upload of a bigger file (mcp.rs, `upload_file` and `PUT /mcp/upload`): the
//! file's bytes then go straight to the server with the ticket, and never pass through the agent's context.
//!
//! A ticket is `ffu_` and 32 random bytes as hex, sent as `Authorization: Bearer ffu_…`, never in an address.
//! Only its SHA-256 is kept, with where the file goes (the person, the key, the place, the folder as the
//! person names it, the name and the size). It works once, for 10 minutes; a key has at most 5 open (a sixth
//! ends the oldest). They are kept in memory only: a restart ends them all, which is fine for 10 minutes. The
//! ticket is never logged and never in an error text.

use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

/// What every ticket starts with.
pub const PREFIX: &str = "ffu_";
/// Random bytes in a ticket (written as hex after `PREFIX`).
const RANDOM_BYTES: usize = 32;
/// How long a ticket works, in seconds.
pub const GOOD_FOR: u64 = 10 * 60;
/// Tickets a key may have open at once.
pub const MOST_PER_KEY: usize = 5;

/// Where an upload with a ticket goes, as it was asked for.
#[derive(Clone, Debug, PartialEq)]
pub struct Ticket {
    pub user_id: String,
    pub key_id: String,
    pub root_id: String,
    /// The folder, as the person names it ("/Reports").
    pub dir: String,
    pub name: String,
    pub size: u64,
    /// Made at (to end the oldest of a key's first).
    pub made: u64,
    /// Works until then (seconds).
    pub until: u64,
}

/// The open tickets, by the hash of each.
#[derive(Default)]
pub struct Tickets(HashMap<String, Ticket>);

fn hash_of(ticket: &str) -> String {
    Sha256::digest(ticket.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

impl Tickets {
    /// Keeps `t` (its `made` and `until` set from `now`) under a new ticket, and gives the ticket.
    pub fn make(&mut self, mut t: Ticket, now: u64) -> Result<String, String> {
        self.0.retain(|_, x| x.until > now);
        let mut bytes = [0u8; RANDOM_BYTES];
        getrandom::fill(&mut bytes).map_err(|_| "This computer couldn't make a random number.".to_string())?;
        let secret = format!("{PREFIX}{}", bytes.iter().map(|b| format!("{b:02x}")).collect::<String>());
        // (The oldest of this key's go, so it has at most MOST_PER_KEY with the new one.)
        let mut mine: Vec<(u64, String)> = self.0.iter().filter(|(_, x)| x.key_id == t.key_id).map(|(h, x)| (x.made, h.clone())).collect();
        mine.sort();
        let over = (mine.len() + 1).saturating_sub(MOST_PER_KEY);
        for (_, h) in mine.into_iter().take(over) {
            self.0.remove(&h);
        }
        t.made = now;
        t.until = now + GOOD_FOR;
        self.0.insert(hash_of(&secret), t);
        Ok(secret)
    }

    /// The ticket's upload, taken out: it never works again, whatever comes of it. None when it is unknown,
    /// was used, or its time is over.
    pub fn take(&mut self, secret: &str, now: u64) -> Option<Ticket> {
        self.0.retain(|_, x| x.until > now);
        self.0.remove(&hash_of(secret))
    }

    /// How many tickets a key has open.
    #[cfg(test)]
    fn open_of(&self, key_id: &str) -> usize {
        self.0.values().filter(|x| x.key_id == key_id).count()
    }
}

static OPEN: LazyLock<Mutex<Tickets>> = LazyLock::new(|| Mutex::new(Tickets::default()));

/// A new ticket for this upload.
pub fn make(t: Ticket) -> Result<String, String> {
    OPEN.lock().unwrap_or_else(|p| p.into_inner()).make(t, crate::model::now())
}

/// The upload of a ticket, taken out (see `Tickets::take`).
pub fn take(secret: &str) -> Option<Ticket> {
    OPEN.lock().unwrap_or_else(|p| p.into_inner()).take(secret, crate::model::now())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ticket(key: &str, name: &str) -> Ticket {
        Ticket { user_id: "u1".into(), key_id: key.into(), root_id: "home".into(), dir: "/".into(), name: name.into(), size: 3, made: 0, until: 0 }
    }

    #[test]
    fn a_ticket_works_once_and_only_in_its_time() {
        let mut all = Tickets::default();
        let secret = all.make(ticket("k1", "a.pdf"), 1000).unwrap();
        assert!(secret.starts_with(PREFIX) && secret.len() == PREFIX.len() + 2 * RANDOM_BYTES);
        assert!(!all.0.keys().any(|h| h.contains(&secret[PREFIX.len()..])), "only its hash is kept");
        assert_eq!(all.take("ffu_wrong", 1001), None);
        let t = all.take(&secret, 1001).unwrap();
        assert_eq!((t.name.as_str(), t.until), ("a.pdf", 1000 + GOOD_FOR));
        assert_eq!(all.take(&secret, 1002), None, "used");
        let late = all.make(ticket("k1", "b.pdf"), 2000).unwrap();
        assert_eq!(all.take(&late, 2000 + GOOD_FOR), None, "its time is over");
        let other = all.make(ticket("k1", "c.pdf"), 3000).unwrap();
        assert!(all.take(&other, 3000 + GOOD_FOR - 1).is_some(), "the last second still works");
    }

    #[test]
    fn the_sixth_ticket_of_a_key_ends_the_first() {
        let mut all = Tickets::default();
        let first = all.make(ticket("k1", "0"), 100).unwrap();
        let rest: Vec<String> = (1..MOST_PER_KEY as u64).map(|i| all.make(ticket("k1", &i.to_string()), 100 + i).unwrap()).collect();
        let theirs = all.make(ticket("k2", "x"), 101).unwrap();
        assert_eq!(all.open_of("k1"), MOST_PER_KEY);
        let sixth = all.make(ticket("k1", "6"), 200).unwrap();
        assert_eq!(all.open_of("k1"), MOST_PER_KEY);
        assert_eq!(all.take(&first, 201), None, "the oldest went");
        for s in rest.iter().chain([&sixth, &theirs]) {
            assert!(all.take(s, 201).is_some(), "the others stay, also another key's");
        }
    }
}
