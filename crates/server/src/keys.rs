//! Keys for other programs: a person makes a key so that a script can use Fileflop as them, without a
//! password and without a cookie. The key is sent as `Authorization: Bearer ffk_…` and nowhere else.
//!
//! A request with a key is that person, with their places and rights as they are at that moment, and
//! limited further by the key: a look-only key is refused every change, and every key reaches only the
//! routes in `LOOK` and `CHANGE` below (files, notes, comments, sharing). Everything else — making or
//! ending keys, the password, the control panel, signing in and out — is closed to keys, and so is every
//! route added later until it is listed here. The check is `check` and `may_reach`, called once for every
//! `/api` request in `http::handle`.
//!
//! A key with a limit (only the Scratchpad, only certain folders) works for agents at `/mcp` (mcp.rs) and
//! nowhere else: many routes of the API reach over places (the index, shares, the trash, news), so all of
//! them are closed to it, also those added later.
//!
//! The key is shown once when it is made. Only its SHA-256 is kept, with its first characters to tell keys
//! apart; it is never logged, never in an error text.

use crate::accounts::{self, Accounts, User};
use crate::http::{self, json, problem, read_json, respond, App};
use fileflop_shared::api::{KeyAnswer, KeyInfo, KeyLimit, KeyOp};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tiny_http::{Method, Request};

/// What every key starts with, so it is recognised (and found by secret scanners) as Fileflop's.
pub const PREFIX: &str = "ffk_";
/// Random bytes in a key, from the operating system's random source (written as hex after `PREFIX`).
const RANDOM_BYTES: usize = 32;
/// The characters of a key kept to tell keys apart: `ffk_` and four of its random ones.
const START: usize = 8;
/// Keys a person may have at the same time.
pub const MOST_KEYS: usize = 20;
/// A key's name is at most this long.
const MOST_NAME: usize = 60;
/// When a key was last used is written down at most this often, so reads don't rewrite the accounts.
const USED_EVERY: u64 = 60;

/// Said for a key that is wrong, unknown, ended, past its last day, or whose person can't come in:
/// the same words for all, so the answer doesn't tell which.
pub const REFUSED: &str = "That key doesn't work. It may be wrong or ended, or its account may be switched off.";
const SLOWED: &str = "Too many wrong keys from here. Please wait a minute, then try again.";
const LOOK_ONLY: &str = "This key may only look. Make a key that may change things for this.";
const NOT_FOR_KEYS: &str = "A key can't do that. Keys are for files, notes, comments and sharing; sign in on the page for the rest.";

const LIMITED: &str = "This key is limited to certain pads or folders, and works only for agents (MCP). Make a key without limits for this.";
/// Before the hash of a key with a limit. An earlier Fileflop doesn't know limits and would drop them: it
/// finds no key with such a hash, so a limited key never turns into one that sees everything.
const LIMITED_HASH: &str = "limited:";
/// The same for a key that may write some of what it sees and only read the rest: a Fileflop that knows limits
/// but not this would let it write everything it sees.
const EACH_HASH: &str = "limited-each:";
/// Places a limited key may name.
const MOST_PLACES: usize = 50;

/// Routes a key may read (GET or HEAD).
const LOOK: &[&str] = &[
    "state", "list", "index", "meta", "size", "thumb", "preview", "detail", "text", "head", "zip", "file", "remote/list", "remote/file", "people", "groups", "shares", "comments", "events", "pads",
    "pads/removed", "pad", "pad/since", "pad/versions", "pad/version", "search", "starred",
    "edit", "as-pdf",
];
/// Routes a key that may change things may send (POST).
const CHANGE: &[&str] = &[
    "op", "upload", "upload/start", "upload/piece", "upload/finish", "upload/drop", "remote/op", "remote/upload", "share", "comment", "pad/edit", "pad/new", "pad/rename", "pad/pin", "pad/remove", "pad/bring-back", "pad/restore", "pad/to-file", "pad/from-file", "pad/share", "pad/leave",
    "edit/save",
];

/// A key as it is kept in the accounts file.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Key {
    /// Made by Fileflop ("k" and letters and digits): how the page names it.
    pub id: String,
    /// The id of the person it belongs to.
    pub owner: String,
    pub name: String,
    /// May change things; false: may only look.
    pub change: bool,
    /// The last day it works, "2027-03-31", in the server's own time zone; empty: no end.
    #[serde(default)]
    pub last_day: String,
    pub made: u64,
    #[serde(default)]
    pub last_used: u64,
    /// The SHA-256 of the whole key, as hex. (Not argon2, as passwords are: a key is 32 random bytes, so
    /// nobody can guess it from its hash however fast they try, and a slow hash at every request would
    /// only make every script slow and the server easy to keep busy.)
    pub hash: String,
    /// Its first characters ("ffk_3fa9").
    pub start: String,
    /// What it sees; None: everything its person sees.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<KeyLimit>,
}

impl Key {
    /// Works on `today`: not past its last day.
    pub fn works_on(&self, today: chrono::NaiveDate) -> bool {
        chrono::NaiveDate::parse_from_str(&self.last_day, "%Y-%m-%d").map(|last| today <= last).unwrap_or(true)
    }
}

/// A request that came with a working key: whose, and which key.
#[derive(Clone, Debug)]
pub struct KeyUse {
    pub id: String,
    pub name: String,
    pub change: bool,
    pub limit: Option<KeyLimit>,
}

/// The SHA-256 of a key, as hex.
fn hash_of(key: &str) -> String {
    Sha256::digest(key.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

/// Equal, taking the same time whatever the first difference is.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |d, (x, y)| d | (x ^ y)) == 0
}

/// A new key: the prefix and 32 random bytes as hex. Refused when the computer can't make random numbers.
fn new_secret() -> Result<String, String> {
    let mut bytes = [0u8; RANDOM_BYTES];
    getrandom::fill(&mut bytes).map_err(|_| "This computer couldn't make a random number.".to_string())?;
    Ok(format!("{PREFIX}{}", bytes.iter().map(|b| format!("{b:02x}")).collect::<String>()))
}

/// A key's name as typed: 1 to 60 characters, no control characters.
fn valid_name(name: &str) -> Result<String, String> {
    let n = name.trim();
    if n.is_empty() {
        return Err("Give the key a name, so you know later which program has it.".into());
    }
    if n.chars().count() > MOST_NAME || n.chars().any(|c| c.is_control()) {
        return Err(format!("A key's name is at most {MOST_NAME} letters, on one line."));
    }
    Ok(n.to_string())
}

/// Makes a key for `owner`: the key as kept, and the key itself, to be shown once.
pub fn make(a: &mut Accounts, owner: &str, name: &str, change: bool, last_day: &str, now: u64, today: chrono::NaiveDate) -> Result<(Key, String), String> {
    let name = valid_name(name)?;
    let last_day = accounts::valid_day(last_day)?;
    if !last_day.is_empty() && chrono::NaiveDate::parse_from_str(&last_day, "%Y-%m-%d").map(|d| d < today).unwrap_or(false) {
        return Err("That day has passed. Choose a later last day, or none.".into());
    }
    if a.keys.iter().filter(|k| k.owner == owner).count() >= MOST_KEYS {
        return Err(format!("You have {MOST_KEYS} keys, the most there may be. End one you don't use first."));
    }
    let secret = new_secret()?;
    let key = Key { id: accounts::new_id("k"), owner: owner.to_string(), name, change, last_day, made: now, last_used: 0, hash: hash_of(&secret), start: secret.chars().take(START).collect(), limit: None };
    a.keys.push(key.clone());
    Ok((key, secret))
}

/// The working key `secret` and its person, as the accounts have them on `today`; None when it is
/// unknown, past its last day, or its person is switched off, ended or gone.
fn find<'a>(a: &'a Accounts, secret: &str, today: chrono::NaiveDate) -> (Option<&'a Key>, Option<&'a User>) {
    let hash = hash_of(secret);
    let key = a.keys.iter().find(|k| match k.hash.strip_prefix(LIMITED_HASH).or_else(|| k.hash.strip_prefix(EACH_HASH)) {
        Some(h) => k.limit.is_some() && same(h, &hash),
        None => k.limit.is_none() && same(&k.hash, &hash),
    });
    let user = key.filter(|k| k.works_on(today)).and_then(|k| a.user(&k.owner)).filter(|u| u.works());
    (key, user)
}

fn info(a: &Accounts, k: &Key) -> KeyInfo {
    KeyInfo { id: k.id.clone(), name: k.name.clone(), change: k.change, made: k.made, last_used: k.last_used, last_day: k.last_day.clone(), start: k.start.clone(), owner: a.user(&k.owner).map(|u| u.name.clone()).unwrap_or_default(), limit: k.limit.clone() }
}

fn of(a: &Accounts, owner: &str) -> Vec<KeyInfo> {
    a.keys.iter().filter(|k| k.owner == owner).map(|k| info(a, k)).collect()
}

// ───────────────────────── a request with a key ─────────────────────────

/// What `Authorization: Bearer` holds, when the request has one. Other kinds of `Authorization` (a
/// proxy's own sign-in) are no key and are left alone. Two `Authorization` headers with a Bearer among
/// them: Some(""), a key that is refused.
pub(crate) fn presented(req: &Request) -> Option<String> {
    let all: Vec<&str> = req.headers().iter().filter(|h| h.field.equiv("Authorization")).map(|h| h.value.as_str()).collect();
    let bearer = |v: &str| v.trim_start().get(..7).map(|s| s.eq_ignore_ascii_case("bearer ")).unwrap_or(false);
    if !all.iter().any(|v| bearer(v)) {
        return None;
    }
    if all.len() != 1 {
        return Some(String::new());
    }
    Some(all[0].trim_start()[7..].trim().to_string())
}

/// The key a request carries: Ok(None) without one; the person and the key when it works; else the
/// refusal to send. A refused key is counted against the address, as a wrong password is, and logged
/// with the address only (and the person, when it was a key of theirs that ended).
pub fn check(app: &App, req: &Request) -> Result<Option<(User, KeyUse)>, http::Answer> {
    let Some(secret) = presented(req) else { return Ok(None) };
    let from = crate::log::address(req);
    // Waiting: the key isn't even looked at.
    if !crate::log::may_try(&from) {
        return Err(problem(429, SLOWED));
    }
    let now = http::now();
    let mut a = app.accounts.lock().unwrap();
    let (key, user) = find(&a, &secret, accounts::today());
    match (key.cloned(), user.cloned()) {
        (Some(k), Some(u)) => {
            if now.saturating_sub(k.last_used) >= USED_EVERY {
                if let Some(kept) = a.keys.iter_mut().find(|x| x.id == k.id) {
                    kept.last_used = now;
                }
                // (Not being able to write the time down is no reason to refuse the key.)
                let _ = a.save();
            }
            Ok(Some((u, KeyUse { id: k.id, name: k.name, change: k.change, limit: k.limit })))
        }
        (k, _) => {
            let owner = k.and_then(|k| a.user(&k.owner).cloned());
            drop(a);
            crate::log::key_refused(owner.as_ref(), &from);
            crate::log::count_refused(&from);
            Err(problem(401, REFUSED))
        }
    }
}

/// The key `key_id` of the person `user_id`, as it is now: None when it was ended, is past its last day, or its
/// person may not come in any more. For what was handed out with a key earlier (an agent's ticket for a
/// file, tickets.rs), checked again when it is used.
pub fn still_good(app: &App, user_id: &str, key_id: &str) -> Option<(User, KeyUse)> {
    let a = app.accounts.lock().unwrap();
    let k = a.keys.iter().find(|k| k.id == key_id && k.owner == user_id)?;
    if !k.works_on(accounts::today()) {
        return None;
    }
    let u = a.user(user_id).filter(|u| u.works())?;
    Some((u.clone(), KeyUse { id: k.id.clone(), name: k.name.clone(), change: k.change, limit: k.limit.clone() }))
}

/// Whether a request with this key may go to this route: look-only keys never change anything, and every
/// key reaches only the routes listed in `LOOK` and `CHANGE`.
pub fn may_reach(route: &str, method: &Method, key: &KeyUse) -> Result<(), http::Answer> {
    if key.limit.is_some() {
        return Err(problem(403, LIMITED));
    }
    let look = matches!(method, Method::Get | Method::Head);
    if !look && !key.change {
        return Err(problem(403, LOOK_ONLY));
    }
    let listed = if look { LOOK.contains(&route) } else { *method == Method::Post && CHANGE.contains(&route) };
    if listed {
        Ok(())
    } else {
        Err(problem(403, NOT_FOR_KEYS))
    }
}

/// The name the news of an open connection is kept under for a key (a session token is never like it).
pub fn stream_of(key_id: &str) -> String {
    format!("key:{key_id}")
}

// ───────────────────────── making and ending keys (on the page) ─────────────────────────

/// A limit as asked for, checked against what the person sees now: places that are theirs, folders or
/// files that are there. The places' names are filled in, and for each whether it may be written (`change`
/// where it isn't said).
fn checked(app: &App, user: &User, limit: KeyLimit, change: bool) -> Result<KeyLimit, http::Answer> {
    if !limit.pads && limit.places.is_empty() {
        return Err(problem(400, "Choose what the key may see: the Scratchpad, or at least one place."));
    }
    if limit.places.len() > MOST_PLACES {
        return Err(problem(400, &format!("A key names at most {MOST_PLACES} places.")));
    }
    let mut out = KeyLimit { pads: limit.pads, pads_change: limit.pads.then(|| limit.pads_change.unwrap_or(change)), places: Vec::new() };
    for w in limit.places {
        let p = crate::api::place(app, user, &w.root)?;
        let real = p.find(&w.path).map_err(|_| problem(400, &format!("\"{}\" isn't in {}.", w.path, p.root.name)))?;
        let path = p.virt(&real).to_string_lossy().to_string();
        let kept = fileflop_shared::api::KeyPlace { root: w.root, name: p.root.name.clone(), path, change: Some(w.change.unwrap_or(change)) };
        match out.places.iter_mut().find(|o| o.root == kept.root && o.path == kept.path) {
            // (Named twice: the stricter counts.)
            Some(o) if o.change != kept.change => o.change = Some(false),
            Some(_) => {}
            None => out.places.push(kept),
        }
    }
    Ok(out)
}

/// `GET /api/keys`: the person's own keys.
pub fn mine(req: Request, app: &App, user: &User) {
    let keys = of(&app.accounts.lock().unwrap(), &user.id);
    respond(req, json(&keys));
}

/// `GET /api/keys/all` (admins): everyone's keys.
pub fn all(req: Request, app: &App, user: &User) {
    if !user.is_admin() {
        return respond(req, problem(403, "You may not do that."));
    }
    let keys: Vec<KeyInfo> = {
        let a = app.accounts.lock().unwrap();
        let mut v: Vec<KeyInfo> = a.keys.iter().map(|k| info(&a, k)).collect();
        v.sort_by(|x, y| x.owner.cmp(&y.owner).then(y.made.cmp(&x.made)));
        v
    };
    respond(req, json(&keys));
}

/// `POST /api/keys`: make a key, or end one (one's own; an admin anyone's).
pub fn change(mut req: Request, app: &App, user: &User) {
    let op: KeyOp = match read_json(&mut req) {
        Ok(o) => o,
        Err(a) => return respond(req, a),
    };
    let saved = |a: &Accounts| a.save().map_err(|e| problem(500, &format!("The accounts couldn't be saved: {e}")));
    let r: Result<KeyAnswer, http::Answer> = (|| match op {
        KeyOp::Make { name, change, last_day, limit } => {
            let limit = limit.map(|l| checked(app, user, l, change)).transpose()?;
            // (A limited key says for each thing whether it may write; the key's own says whether it may anywhere.)
            let change = limit.as_ref().map(|l| l.writes(change).contains(&true)).unwrap_or(change);
            let each = limit.as_ref().is_some_and(|l| l.mixed(change));
            let mut a = app.accounts.lock().unwrap();
            let (key, secret) = make(&mut a, &user.id, &name, change, &last_day, http::now(), accounts::today()).map_err(|e| problem(400, &e))?;
            if let Some(kept) = a.keys.iter_mut().find(|k| k.id == key.id && limit.is_some()) {
                kept.hash = format!("{}{}", if each { EACH_HASH } else { LIMITED_HASH }, kept.hash);
                kept.limit = limit;
            }
            if let Err(e) = saved(&a) {
                a.keys.retain(|k| k.id != key.id);
                return Err(e);
            }
            crate::log::key_changed(user, None, &key.name, if each { "Made a key for other programs (read, and write in some places)" } else if key.change { "Made a key for other programs (read and write)" } else { "Made a key for other programs (read only)" });
            Ok(KeyAnswer { made: Some(secret), keys: of(&a, &user.id) })
        }
        KeyOp::End { id } => {
            let mut a = app.accounts.lock().unwrap();
            let key = a.keys.iter().find(|k| k.id == id).cloned().filter(|k| k.owner == user.id || user.is_admin()).ok_or_else(|| problem(404, "That key isn't there any more."))?;
            a.keys.retain(|k| k.id != key.id);
            saved(&a)?;
            let owner = (key.owner != user.id).then(|| a.user(&key.owner).map(|u| u.name.clone()).unwrap_or_default());
            let words = match &owner {
                Some(o) => format!("Revoked {o}'s key for other programs"),
                None => "Revoked a key for other programs".to_string(),
            };
            crate::log::key_changed(user, owner.as_deref(), &key.name, &words);
            let keys = of(&a, &user.id);
            drop(a);
            // News already streaming to that key stops too.
            app.hub.end_session(&stream_of(&key.id));
            Ok(KeyAnswer { made: None, keys })
        }
    })();
    match r {
        Ok(v) => respond(req, json(&v)),
        Err(e) => respond(req, e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::Role;

    fn day(s: &str) -> chrono::NaiveDate {
        chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
    }

    fn with_alice() -> (Accounts, String) {
        let mut a = Accounts::default();
        let homes = std::env::temp_dir().join("fileflop-test-keys-homes");
        a.add_user("sam", "", Some("a long password"), Role::Admin, Some(homes.join("sam")), &homes).unwrap();
        let u = a.add_user("alice", "", None, Role::Member, Some(homes.join("alice")), &homes).unwrap();
        (a, u.id)
    }

    #[test]
    fn a_key_is_long_random_kept_only_as_a_hash_and_found_by_it() {
        let (mut a, alice) = with_alice();
        let today = day("2027-01-10");
        let (k, secret) = make(&mut a, &alice, " Backup script ", true, "", 100, today).unwrap();
        assert!(secret.starts_with(PREFIX) && secret.len() == PREFIX.len() + 2 * RANDOM_BYTES);
        assert!(secret[PREFIX.len()..].chars().all(|c| c.is_ascii_hexdigit()));
        assert_eq!(k.name, "Backup script");
        assert_eq!(k.start, secret[..START]);
        assert_eq!(k.hash, hash_of(&secret));
        let text = serde_json::to_string(&a).unwrap();
        assert!(!text.contains(&secret) && !text.contains(&secret[START..]), "the key itself is never written");
        let (found, user) = find(&a, &secret, today);
        assert_eq!(found.unwrap().id, k.id);
        assert_eq!(user.unwrap().id, alice);
        let (_, second) = make(&mut a, &alice, "Other", false, "", 100, today).unwrap();
        assert_ne!(second, secret, "every key is new");
        // One character off, or the stored hash itself sent as a key: nobody.
        let mut wrong = secret.clone();
        wrong.pop();
        wrong.push(if secret.ends_with('0') { '1' } else { '0' });
        assert!(find(&a, &wrong, today).0.is_none());
        assert!(find(&a, &k.hash, today).0.is_none());
        assert!(find(&a, "", today).0.is_none());
        assert!(same("abc", "abc") && !same("abc", "abd") && !same("abc", "ab"));
    }

    #[test]
    fn a_key_ends_after_its_last_day_and_with_its_person() {
        let (mut a, alice) = with_alice();
        let today = day("2027-01-10");
        let (_, secret) = make(&mut a, &alice, "Until Friday", false, "2027-01-15", 1, today).unwrap();
        assert!(find(&a, &secret, day("2027-01-15")).1.is_some(), "the last day itself works");
        assert!(find(&a, &secret, day("2027-01-16")).1.is_none(), "the day after doesn't");
        assert!(find(&a, &secret, day("2027-01-16")).0.is_some(), "(it is still known, for the log)");
        assert!(make(&mut a, &alice, "Old", false, "2027-01-09", 1, today).is_err(), "a day that has passed");
        assert!(make(&mut a, &alice, "Odd", false, "next week", 1, today).is_err());
        assert!(make(&mut a, &alice, "  ", false, "", 1, today).is_err(), "a name is needed");
        assert!(make(&mut a, &alice, "a\nb", false, "", 1, today).is_err());
        a.set_disabled(&alice, true).unwrap();
        assert!(find(&a, &secret, today).1.is_none(), "a switched-off person's keys don't work");
        a.set_disabled(&alice, false).unwrap();
        assert!(find(&a, &secret, today).1.is_some());
        // (Waiting for approval: an account can't get a key then, and one it had doesn't work.)
        a.users.iter_mut().find(|u| u.id == alice).unwrap().waiting = true;
        assert!(find(&a, &secret, today).1.is_none(), "nor the keys of someone waiting for approval");
        a.users.iter_mut().find(|u| u.id == alice).unwrap().waiting = false;
        let mut d = accounts::Details { ends_on: "2020-01-01".into(), ..Default::default() };
        d.display = "Alice".into();
        a.set_details(&alice, d).unwrap();
        assert!(find(&a, &secret, today).1.is_none(), "nor an ended account's");
    }

    #[test]
    fn a_person_has_at_most_twenty_keys_and_they_go_with_the_person() {
        let (mut a, alice) = with_alice();
        let today = day("2027-01-10");
        for i in 0..MOST_KEYS {
            make(&mut a, &alice, &format!("key {i}"), false, "", 1, today).unwrap();
        }
        assert!(make(&mut a, &alice, "one more", false, "", 1, today).is_err());
        let admin = a.users.iter().find(|u| u.name == "sam").unwrap().id.clone();
        make(&mut a, &admin, "theirs", false, "", 1, today).unwrap();
        a.remove_user(&alice).unwrap();
        assert_eq!(a.keys.len(), 1, "alice's keys went with her");
    }

    #[test]
    fn accounts_written_before_keys_still_load() {
        let old = r#"{"users":[{"id":"u1","name":"alice","display":"","role":"Member","password":null,"home":"/data/homes/u1"}],"sections":[],"mounts":[]}"#;
        let a: Accounts = serde_json::from_str(old).unwrap();
        assert_eq!(a.users.len(), 1);
        assert!(a.keys.is_empty());
        // A key written without the fields that can be missing.
        let with = r#"{"users":[],"keys":[{"id":"k1","owner":"u1","name":"n","change":false,"made":1,"hash":"00","start":"ffk_0000"}]}"#;
        let a: Accounts = serde_json::from_str(with).unwrap();
        assert_eq!(a.keys[0].last_day, "");
        assert_eq!(a.keys[0].last_used, 0);
    }

    #[test]
    fn only_listed_routes_are_open_to_keys_and_look_only_keys_change_nothing() {
        let look = KeyUse { id: "k1".into(), name: "n".into(), change: false, limit: None };
        let change = KeyUse { change: true, ..look.clone() };
        for route in ["keys", "keys/all", "admin", "sign-in", "sign-out", "first", "log", "log/mine", "prefs", "prefs/zip-password", "download", "ticket/abc", "folders", "ldap-try", "list/about", "list/with-about", "list/page", "performance", "something-new"] {
            for m in [Method::Get, Method::Post] {
                assert!(may_reach(route, &m, &change).is_err(), "{route} {m:?}");
                assert!(may_reach(route, &m, &look).is_err(), "{route} {m:?}");
            }
        }
        for route in CHANGE {
            assert!(may_reach(route, &Method::Post, &change).is_ok(), "{route}");
            assert!(may_reach(route, &Method::Post, &look).is_err(), "{route}");
        }
        for route in LOOK {
            assert!(may_reach(route, &Method::Get, &look).is_ok(), "{route}");
            assert!(may_reach(route, &Method::Post, &change).is_err() || CHANGE.contains(route), "{route}: a read is no change");
        }
        // A method the page never uses: refused, also where reading is fine.
        assert!(may_reach("list", &Method::Delete, &change).is_err());
        assert!(may_reach("list", &Method::Put, &change).is_err());
    }
}
