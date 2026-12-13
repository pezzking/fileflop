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
            "Sign-in through your organisation (OIDC) can't list people: it only tells Fileflop about someone when they sign in. To make everyone's account at once, also set up sign-in through a directory (LDAP) on the Authentication page.".into()
        } else {
            "To make everyone's account at once, set up sign-in through a directory (LDAP) on the Authentication page.".into()
        });
    }
    if let Err(e) = crate::ldap::check(&a.ldap) {
        return Some(format!("The directory's settings aren't complete: {e}"));
    }
    if let Err(crate::ldap::Failure::Broken(e)) = crate::ldap::sign_in_attribute(&a.ldap.filter) {
        return Some(e);
    }
    None
}

/// A warning for the page: people who sign in through the provider won't land on the synced accounts.
pub fn warning(a: &crate::accounts::Accounts) -> String {
    if a.ldap.enabled && a.provider.enabled && !a.join_on() {
        "Sign-in through your organisation (OIDC) is on, but joining it with the directory is off: someone who signs in there would get a second account. Switch on the join on the Authentication page (LDAP).".into()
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
                        r.home_notes.push(format!("{}: their files are in Fileflop's own storage, because the default place can't be used ({e}). Set a place on their page.", u.name));
                    }
                    r.added.push(SyncAdded { id: u.id.clone(), name: u.name.clone(), display: u.display.clone(), admin: u.is_admin() });
                    made.push(u);
                }
                Err(e) => r.home_notes.push(format!("{name}: no account was made ({e})")),
            }
        }
        // Accounts of the directory whose person isn't let in any more (and still could come in).
        let ids: Vec<&str> = everyone.people.iter().map(|(_, p)| p.id.as_str()).collect();
        for u in a.users.iter().filter(|u| u.works()) {
            let theirs = u.links.iter().find_map(|l| if let Linked::Ldap { id } = l { Some(id.as_str()) } else { None });
            if theirs.is_some_and(|id| !ids.contains(&id)) {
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
