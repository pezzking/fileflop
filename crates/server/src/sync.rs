//! "Sync users now": the accounts of everyone the directory's groups let in, made before their first sign-in,
//! so that folders, groups and sections can be prepared for them.
//!
//! - Who is let in is decided by the same code as sign-in (`ldap::everyone`), and each new account is made by
//!   the same code as a first sign-in (`Accounts::new_ldap_account`): the same name, full name, e-mail, role,
//!   groups, and the directory's way in, so a later sign-in (through the directory, or through the provider
//!   while the join with the directory is on) lands on it.
//! - Accounts there already are not touched (no join, no change of role or groups: their next sign-in does
//!   that). Made even when "make accounts at the first sign-in" is off: the button is the admin asking.
//! - Nobody is removed or switched off. Accounts of the directory whose person is no longer let in are listed
//!   (only when everyone could be read), for the admin to decide person by person.
//! - One sync at a time; the directory is asked without holding the accounts. The service password is never
//!   in a report, a log or the server's output (`ldap::Failure` words only).
//! - `FILEFLOP_LDAP_SYNC_HOURS=<n>`: the same sync once soon after the start, then every n hours.

use crate::accounts::Linked;
use crate::http::App;
use fileflop_shared::api::{LogEvent, LogKind};
use fileflop_shared::users::{SyncAdded, SyncGone, SyncReport};
use std::path::Path;

/// Why the sync can't be used now; None: it can.
pub fn off(a: &crate::accounts::Accounts) -> Option<String> {
    if !a.ldap.enabled {
        return Some(if a.provider.enabled {
            "Sign-in through your organisation (OIDC) can't list people: it only tells Fileflop about someone when they sign in. To make everyone's account at once, also set up sign-in through a directory (LDAP) on the Sign-in page.".into()
        } else {
            "To make everyone's account at once, set up sign-in through a directory (LDAP) on the Sign-in page.".into()
        });
    }
    if let Err(e) = crate::ldap::check(&a.ldap) {
        return Some(format!("The directory's settings aren't complete: {e}"));
    }
    if let Err(crate::ldap::Failure::Broken(e)) = crate::ldap::sign_in_attribute(&a.ldap.filter) {
        return Some(e);
    }
    // (Without a group the directory lets everyone it holds in: a sync would then make an account for each
    // of them, which nobody means by pressing one button.)
    if !a.ldap.limited() {
        return Some("No groups or people are named that may sign in, so a sync would make an account for everyone the directory holds. Name them on the Sign-in page (\"Who may sign in\"), then sync.".into());
    }
    None
}

/// A warning for the page: people who sign in through the provider won't land on the synced accounts.
pub fn warning(a: &crate::accounts::Accounts) -> String {
    if a.ldap.enabled && a.provider.enabled && !a.join_on() {
        "Sign-in through your organisation (OIDC) is on, but joining it with the directory is off: someone who signs in there would get a second account. Switch on the join on the Sign-in page (LDAP).".into()
    } else {
        String::new()
    }
}

/// One sync; `by`: the admin who asked (None: the clock). The report is also kept for the page and written
/// to the activity log.
pub fn run(app: &App, by: Option<&crate::accounts::User>) -> SyncReport {
    let (settings, want_groups) = {
        let mut a = app.accounts.lock().unwrap();
        if a.syncing {
            return SyncReport { at: crate::http::now(), by: by.map(|u| u.name.clone()).unwrap_or_default(), error: "A sync is running already. Wait for it to end.".into(), ..Default::default() };
        }
        if let Some(why) = off(&a) {
            return SyncReport { at: crate::http::now(), by: by.map(|u| u.name.clone()).unwrap_or_default(), error: why, ..Default::default() };
        }
        a.syncing = true;
        (a.ldap.clone(), a.groups.iter().any(|g| g.directory))
    };
    let found = crate::ldap::everyone(&settings, want_groups);
    // (Pictures of the Users page: made-up people, without a directory. Debug builds only: picture.rs.)
    #[cfg(debug_assertions)]
    let found = if std::env::var("FILEFLOP_SHOT_USERS").as_deref() == Ok("synced") {
        // (Taylor came from the directory once and has left its groups since.)
        let mut a = app.accounts.lock().unwrap();
        if let Some(u) = a.users.iter_mut().find(|u| u.name == "taylor" && !u.has_ldap()) {
            u.links.push(Linked::ldap("taylor-left"));
        }
        drop(a);
        Ok(sample_people())
    } else {
        found
    };
    let report = take_in(app, by, found, &crate::store::homes_dir());
    let mut a = app.accounts.lock().unwrap();
    a.syncing = false;
    a.last_sync = Some(report.clone());
    drop(a);
    note(by, &report);
    if !report.added.is_empty() {
        app.search.jobs.everything();
    }
    report
}

/// What the directory answered, taken into the accounts.
fn take_in(app: &App, by: Option<&crate::accounts::User>, found: Result<crate::ldap::Everyone, crate::ldap::Failure>, homes: &Path) -> SyncReport {
    let mut r = SyncReport { at: crate::http::now(), by: by.map(|u| u.name.clone()).unwrap_or_default(), ..Default::default() };
    let everyone = match found {
        Ok(e) => e,
        Err(f) => {
            r.error = format!("Nothing was changed. {}", f.for_admin());
            if matches!(f, crate::ldap::Failure::Broken(_) | crate::ldap::Failure::Unreachable) {
                eprintln!("fileflop: syncing users with the directory: {}", f.for_admin());
            }
            return r;
        }
    };
    r.skipped = everyone.skipped;
    let mut made: Vec<crate::accounts::User> = Vec::new();
    {
        let mut a = app.accounts.lock().unwrap();
        if let Err(e) = crate::env::first_admin_made(&a) {
            r.error = e;
            return r;
        }
        for (name, person) in &everyone.people {
            if a.ldap_account_of(name, person).is_some() {
                r.already += 1;
                continue;
            }
            match a.new_ldap_account(name, person, homes) {
                Ok(u) => {
                    if let (false, None, Err(e)) = (a.home_template.mount.is_empty(), &u.home_in, crate::homes::by_default(&a, &u)) {
                        r.home_notes.push(format!("{}: their files are in Fileflop's own storage, as the default place can't be used. {e} Set a place on their page.", u.name));
                    }
                    r.added.push(SyncAdded { id: u.id.clone(), name: u.name.clone(), display: u.display.clone(), admin: u.is_admin() });
                    made.push(u);
                }
                Err(e) => r.home_notes.push(format!("{name}: no account was made ({e})")),
            }
        }
        // Accounts of the directory whose person isn't let in any more (and still could come in).
        let ids: Vec<&str> = everyone.people.iter().map(|(_, p)| p.id.as_str()).collect();
        // (Not someone an admin approved from the list of people who asked: they are let in outside the groups.)
        for u in a.users.iter().filter(|u| u.works() && !u.approved) {
            // (Someone with several entries is gone when none of them is let in.)
            let theirs: Vec<&str> = u.links.iter().filter_map(|l| if let Linked::Ldap { id, .. } = l { Some(id.as_str()) } else { None }).collect();
            if !theirs.is_empty() && !theirs.iter().any(|id| ids.contains(id)) {
                r.gone.push(SyncGone { id: u.id.clone(), name: u.name.clone(), shown: u.shown_name().to_string() });
            }
        }
        if !made.is_empty() {
            if let Err(e) = a.save() {
                r.error = format!("The new accounts couldn't be saved: {e}");
                return r;
            }
        }
    }
    // Their folders, now that the accounts are let go of: never under a mounted source that is away.
    let mut away = 0;
    for u in &made {
        if crate::homes::ready(&app.accounts, u).is_err() {
            away += 1;
        }
    }
    if away > 0 {
        r.home_notes.push(if away == 1 { "1 new user's files can't be reached now: their mounted source is away. Their folder is made when it is back.".into() } else { format!("{away} new users' files can't be reached now: their mounted source is away. Their folders are made when it is back.") });
    }
    r
}

/// Made-up people of a directory, for pictures (FILEFLOP_SHOT_USERS=synced).
#[cfg(debug_assertions)]
fn sample_people() -> crate::ldap::Everyone {
    let one = |name: &str, display: &str, admin: bool| {
        let id = name.replace('@', "-at-");
        (name.to_string(), crate::ldap::Person { id: id.clone(), dn: format!("uid={id},ou=people,dc=example,dc=com"), display: display.into(), email: name.into(), company: String::new(), admin: Some(admin), maintainer: None, auditlog_group: None, groups: None, username: String::new(), join_value: String::new() })
    };
    crate::ldap::Everyone { people: vec![one("robin@example.com", "Robin Example", true), one("quinn@example.com", "Quinn Example", false), one("quinn@example.org", "Quinn Other", false), one("drew@example.com", "Drew Example", false)], skipped: 1 }
}

/// The activity log's line of a sync.
fn note(by: Option<&crate::accounts::User>, r: &SyncReport) {
    let mut e = LogEvent::new(LogKind::People);
    if let Some(u) = by {
        e.who = u.name.clone();
        e.who_id = u.id.clone();
    }
    e.detail = if r.error.is_empty() {
        format!("Synced users with the directory: added {}, {} already there, {} no longer in its groups{}", r.added.len(), r.already, r.gone.len(), if by.is_none() { " (by the clock)" } else { "" })
    } else {
        format!("Syncing users with the directory failed: {}", r.error)
    };
    // (Up to 20 names of the new accounts.)
    for a in r.added.iter().take(20) {
        e.paths.push(a.name.clone());
    }
    e.more = r.added.len().saturating_sub(20);
    crate::log::write(&e);
}

/// `FILEFLOP_LDAP_SYNC_HOURS`: how many hours between syncs; 0: none. A wrong value is said at the start.
pub fn hours(env: &crate::env::Env) -> u32 {
    use fileflop_shared::env::LDAP_SYNC_HOURS;
    match env.value(LDAP_SYNC_HOURS) {
        Ok(None) => 0,
        Ok(Some(v)) => match v.trim().parse::<u32>() {
            Ok(n) if n <= 24 * 365 => n,
            _ => {
                eprintln!("fileflop: {LDAP_SYNC_HOURS} is a number of hours, like 6 (0: only by the button); users are synced only by the button.");
                0
            }
        },
        Err(e) => {
            eprintln!("fileflop: {e}");
            0
        }
    }
}

/// Syncs a minute after the start, then every `hours` hours (when the directory is set up then).
pub fn schedule(app: std::sync::Arc<App>, hours: u32) {
    if hours == 0 {
        return;
    }
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_secs(60));
        loop {
            if off(&app.accounts.lock().unwrap()).is_none() {
                let r = run(&app, None);
                eprintln!("fileflop: synced users with the directory: {}", r.words());
            }
            std::thread::sleep(std::time::Duration::from_secs(hours as u64 * 3600));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::{Accounts, Mount, MountKind, Role};
    use crate::ldap::{Everyone, Failure, Person};
    use crate::store;
    use std::path::PathBuf;

    fn app_with(a: Accounts) -> App {
        App {
            accounts: crate::http::Lock::new(a),
            settings: crate::http::Lock::new(Default::default()),
            sessions: crate::http::Lock::new(Default::default()),
            pending: crate::http::Lock::new(Default::default()),
            found: Default::default(),
            hub: Default::default(),
            pads: Default::default(),
            web_dir: PathBuf::new(),
            public_url: "http://localhost:8080".into(),
            mail: Default::default(),
            search: Default::default(),
            convert: Default::default(),
            keys: Default::default(),
        }
    }

    fn person(id: &str, display: &str, admin: bool) -> Person {
        Person { id: id.into(), dn: format!("uid={id},ou=people,dc=example,dc=com"), display: display.into(), email: format!("{id}@example.com"), company: String::new(), admin: Some(admin), maintainer: None, auditlog_group: None, groups: Some(vec!["staff".into()]), username: String::new(), join_value: format!("{id}@example.com") }
    }

    /// A scratch data folder for the thread, a first admin, and a mounted source "NAS" with "users" in it.
    fn start(tag: &str) -> (crate::tests::Scratch, Accounts, PathBuf) {
        let d = crate::tests::scratch(tag);
        store::TEST_ROOT.with(|r| *r.borrow_mut() = Some(d.to_path_buf()));
        std::fs::create_dir_all(store::homes_dir()).unwrap();
        let nas = d.join("nas");
        std::fs::create_dir_all(nas.join("users/Alice")).unwrap();
        std::fs::write(nas.join("users/Alice/old.txt"), "FROM THE OLD SERVER").unwrap();
        let mut a = Accounts::default();
        a.add_user("root", "", Some("a long password"), Role::Admin, None, &store::homes_dir()).unwrap();
        a.mounts.push(Mount { id: "m1".into(), name: "NAS".into(), kind: MountKind::Folder, folder: nas.clone(), nfs_source: String::new(), ftp: Default::default(), s3: Default::default(), smb: Default::default(), encrypt: false, sealed: false, writable: true, everyone: false, owner: String::new(), groups: Vec::new() });
        (d, a, nas)
    }

    fn sync(app: &App, people: Vec<(&str, Person)>) -> SyncReport {
        let found = Ok(Everyone { people: people.into_iter().map(|(n, p)| (n.to_string(), p)).collect(), skipped: 2 });
        take_in(app, None, found, &store::homes_dir())
    }

    #[test]
    fn no_sync_without_a_group_of_the_directory() {
        let (_d, mut a, _) = start("sync-no-group");
        a.ldap.enabled = true;
        a.ldap.address = "ldaps://ldap.example.com".into();
        a.ldap.base = "dc=example,dc=com".into();
        a.ldap.filter = "(&(objectClass=person)(uid={name}))".into();
        let why = off(&a).unwrap_or_default();
        if crate::ldap::check(&a.ldap).is_ok() {
            assert!(why.contains("everyone the directory holds"), "{why}");
            a.ldap.member_group = "cn=staff,dc=example,dc=com".into();
            assert_eq!(off(&a), None);
        } else {
            assert!(!why.is_empty());
        }
    }

    #[test]
    fn a_sync_makes_the_accounts_a_first_sign_in_would_and_no_second_one() {
        let (_d, mut a, _) = start("sync-accounts");
        a.ldap.enabled = true;
        // Someone who signed in before, and someone of the directory who is no longer in its groups.
        let alex = a.new_ldap_account("alex", &person("alex", "Alex", false), &store::homes_dir()).unwrap();
        let sam = a.new_ldap_account("sam", &person("sam", "Sam", false), &store::homes_dir()).unwrap();
        // (Someone an admin approved from the list of people who asked is let in outside the groups: not gone.)
        let kim = a.new_ldap_account("kim", &person("kim", "Kim", false), &store::homes_dir()).unwrap();
        a.users.iter_mut().find(|u| u.id == kim.id).unwrap().approved = true;
        let app = app_with(a);
        let r = sync(&app, vec![("alice", person("alice", "Alice Example", true)), ("Riley", person("riley", "Riley Reader", false)), ("alex", person("alex", "Alex", false))]);
        assert!(r.error.is_empty(), "{}", r.error);
        assert_eq!(r.added.iter().map(|x| x.name.as_str()).collect::<Vec<_>>(), ["alice", "riley"]);
        assert_eq!((r.already, r.skipped), (1, 2));
        assert_eq!(r.gone.iter().map(|g| g.id.as_str()).collect::<Vec<_>>(), [sam.id.as_str()]);
        assert_eq!(r.words(), "Added 2 users. 1 was already there. 1 is no longer in the directory's groups: Sam.");
        {
            let a = app.accounts.lock().unwrap();
            let alice = a.users.iter().find(|u| u.name == "alice").unwrap();
            assert!(alice.is_admin() && alice.display == "Alice Example" && alice.email == "alice@example.com" && alice.has_ldap());
            let riley = a.users.iter().find(|u| u.name == "riley").unwrap();
            assert!(!riley.is_admin() && riley.home.is_dir(), "a member, with their folder made");
            assert!(a.users.iter().any(|u| u.id == sam.id && u.works()), "nobody is switched off or removed");
            assert!(a.users.iter().any(|u| u.id == alex.id));
        }
        // Again: nothing new.
        let again = sync(&app, vec![("alice", person("alice", "Alice Example", true)), ("riley", person("riley", "Riley Reader", false)), ("alex", person("alex", "Alex", false))]);
        assert!(again.added.is_empty() && again.already == 3);
        let count = app.accounts.lock().unwrap().users.len();
        // A later sign-in through the directory lands on the synced account.
        let riley_id = app.accounts.lock().unwrap().users.iter().find(|u| u.name == "riley").unwrap().id.clone();
        let (u, _) = app.accounts.lock().unwrap().user_for_ldap_joined("riley", &person("riley", "Riley Reader", false), &store::homes_dir()).unwrap();
        assert_eq!(u.id, riley_id);
        // And so does one through the provider, while the join with the directory is on.
        {
            let mut a = app.accounts.lock().unwrap();
            a.provider.enabled = true;
            a.provider.config.issuer = "https://login.example.com".into();
            a.provider.create_accounts = true;
            a.ldap.join_provider = true;
            let id = crate::oidc::Identity { issuer: "https://login.example.com".into(), subject: "sub-riley".into(), name: "riley@example.com".into(), email: "riley@example.com".into(), email_unchecked: false, groups: None, username: None, join_value: Some("riley@example.com".into()) };
            let (u, joined) = a.user_for_identity_joined(&id, Some(&person("riley", "Riley Reader", false)), &store::homes_dir()).unwrap();
            assert!(joined && u.id == riley_id);
            assert_eq!(a.users.len(), count, "no second account");
        }
        // The directory can't be asked: nothing changes, and the words say why (never a password).
        let r = take_in(&app, None, Err(Failure::Unreachable), &store::homes_dir());
        assert!(r.error.starts_with("Nothing was changed.") && r.added.is_empty());
        assert_eq!(app.accounts.lock().unwrap().users.len(), count);
        store::TEST_ROOT.with(|r| *r.borrow_mut() = None);
    }

    #[test]
    fn synced_users_get_their_files_where_the_default_says() {
        let (_d, mut a, nas) = start("sync-homes");
        a.ldap.enabled = true;
        a.home_template = crate::homes::template_of(&a, "m1", "users/{name}").unwrap();
        let app = app_with(a);
        let r = sync(&app, vec![("alice@example.com", person("alice", "Alice", false)), ("riley@example.com", person("riley", "Riley", false)), ("alice@example.org", person("alice2", "Another Alice", false)), (".hidden@example.com", person("hidden", "Hidden", false))]);
        assert!(r.error.is_empty(), "{}", r.error);
        assert_eq!(r.added.len(), 4, "every account is made, whatever happens to its folder");
        let a = app.accounts.lock().unwrap();
        let by = |n: &str| a.users.iter().find(|u| u.name == n).unwrap().clone();
        // The old server's folder, whatever its capitals; a new one made for riley.
        let alice = by("alice@example.com");
        assert_eq!(alice.home_in.as_ref().map(|h| h.path.as_str()), Some("users/Alice"));
        assert!(alice.home.join("old.txt").exists());
        assert!(nas.join("users/riley").is_dir() && by("riley@example.com").home.canonicalize().unwrap() == nas.join("users/riley").canonicalize().unwrap());
        // The same part before the "@": never one folder for two; the second stays in Fileflop's own storage.
        let other = by("alice@example.org");
        assert!(other.home_in.is_none() && other.home.starts_with(store::homes_dir()));
        assert!(r.home_notes.iter().any(|n| n.starts_with("alice@example.org") && n.contains("already holds")), "{:?}", r.home_notes);
        // A name that can't be a folder: the same.
        assert!(by(".hidden@example.com").home_in.is_none());
        assert!(r.home_notes.iter().any(|n| n.starts_with(".hidden@example.com")), "{:?}", r.home_notes);
        drop(a);
        store::TEST_ROOT.with(|r| *r.borrow_mut() = None);
    }

    #[test]
    fn a_mounted_source_that_is_away_gets_nothing_written_under_it() {
        let (d, mut a, nas) = start("sync-away");
        a.ldap.enabled = true;
        a.home_template = crate::homes::template_of(&a, "m1", "users/{name}").unwrap();
        // The volume isn't there: its mount point is an empty folder of the server's own disk.
        std::fs::remove_dir_all(&nas).unwrap();
        std::fs::create_dir_all(&nas).unwrap();
        let app = app_with(a);
        let r = sync(&app, vec![("riley", person("riley", "Riley", false))]);
        assert_eq!(r.added.len(), 1, "the account is kept");
        assert!(r.home_notes.iter().any(|n| n.contains("can't be reached now")), "{:?}", r.home_notes);
        assert_eq!(std::fs::read_dir(&nas).unwrap().count(), 0, "nothing made under the bare mount point");
        let riley = app.accounts.lock().unwrap().users.iter().find(|u| u.name == "riley").unwrap().clone();
        assert!(crate::homes::reach(&app.accounts.lock().unwrap(), &riley).away().unwrap().contains("aren't reachable"));
        // Its folder is made once the volume is back.
        std::fs::create_dir_all(nas.join("users")).unwrap();
        assert!(crate::homes::ready(&app.accounts, &riley).is_ok() && nas.join("users/riley").is_dir());
        drop(d);
        store::TEST_ROOT.with(|r| *r.borrow_mut() = None);
    }
}
