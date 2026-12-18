//! The control panel's Users page beyond the table: making the accounts of everyone in the directory's groups
//! at once ("Sync users now"), and where each person's "My files" live (Fileflop's own storage, or a folder
//! of a mounted source), with a default for new accounts. Asked and changed at `/api/users/…` (admins only).

use serde::{Deserialize, Serialize};

/// The placeholders of the default place of new users' files: the part of the sign-in name before the "@"
/// (`alice@example.com` gives `alice`; a name without "@" whole), and the whole sign-in name.
pub const NAME_MARK: &str = "{name}";
pub const LOGIN_MARK: &str = "{login}";

/// What the Users page shows besides the table.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UsersView {
    /// Why "Sync users now" can't be used; empty: it can.
    pub sync_off: String,
    /// A sync is running now.
    pub syncing: bool,
    /// The last sync since the server started (by the button or by the clock).
    pub last_sync: Option<SyncReport>,
    /// Every how many hours the server syncs by itself (`FILEFLOP_LDAP_SYNC_HOURS`); 0: never.
    pub sync_hours: u32,
    /// A warning about the sign-in through the organisation, when it would not find the synced accounts.
    pub sync_warning: String,
    pub default_home: DefaultHome,
    /// The mounted sources, each with whether a home can be in it.
    pub mounts: Vec<HomeMount>,
    /// Where each person's files are.
    pub homes: Vec<UserHome>,
    /// People who still have a home by default and whom the default would now put somewhere else.
    pub to_apply: Vec<ApplyRow>,
}

/// Where new users' "My files" are made.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DefaultHome {
    /// The mounted source's id; empty: Fileflop's own storage.
    pub mount: String,
    pub mount_name: String,
    /// The path inside it, with `{name}` (or `{login}`): "users/{name}".
    pub pattern: String,
    /// Set by the environment: the hover text of the lock; empty: it can be changed here.
    pub locked: String,
    /// What the pattern gives for one real person here: their sign-in name and the place, or why not.
    pub example: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HomeMount {
    pub id: String,
    pub name: String,
    /// Empty: a home can be in it. Else why not, in a sentence.
    pub why_not: String,
    /// People who are not admins see the whole of it too (for everyone, or for groups): then they see
    /// everyone's folders in it.
    pub members_see: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UserHome {
    pub id: String,
    /// "Fileflop's own storage", or "Mounted source name / users/alice".
    pub place: String,
    /// The mounted source's id and the path inside it; empty: Fileflop's own storage.
    pub mount: String,
    pub path: String,
    /// Chosen on the person's own page (the default doesn't change it).
    pub by_hand: bool,
    /// Not by hand, and the default now gives another place: what it would give ("" when it is the same).
    pub default_now: String,
    /// Why the files can't be reached now; empty: they can (or nobody looked).
    pub away: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ApplyRow {
    pub id: String,
    pub name: String,
    /// Where the files are now, and where they would be.
    pub from: String,
    pub to: String,
    /// Why the default can't be used for them (they keep their place); empty: it can.
    pub problem: String,
}

/// What a sync did.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SyncReport {
    /// Seconds since 1970.
    pub at: u64,
    /// The admin who pressed the button; empty: the server's clock (`FILEFLOP_LDAP_SYNC_HOURS`).
    pub by: String,
    /// What went wrong, in a sentence; empty: it went through.
    pub error: String,
    pub added: Vec<SyncAdded>,
    /// People of the directory's groups who have an account already.
    pub already: usize,
    /// Accounts of the directory whose person is no longer in the groups that may sign in (or gone from it).
    /// Nobody is switched off or removed: the admin decides, person by person.
    pub gone: Vec<SyncGone>,
    /// Entries of the groups that sign-in wouldn't let in (not found by the sign-in filter, a group inside a
    /// group, in the admin group only).
    pub skipped: usize,
    /// New accounts whose files can't be reached now (their mounted source is away), or whose place by
    /// default couldn't be used: one line each.
    pub home_notes: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SyncAdded {
    pub id: String,
    pub name: String,
    pub display: String,
    pub admin: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SyncGone {
    pub id: String,
    pub name: String,
    pub shown: String,
}

impl SyncReport {
    /// The report in one or two sentences: "Added 12 users. 3 were already there. 2 are no longer in the
    /// directory's groups: Alex, Riley." (In the page's language; the server writes it to its output in
    /// English.) The error is the server's, as it said it.
    pub fn words(&self) -> String {
        if !self.error.is_empty() {
            return self.error.clone();
        }
        let mut out = Vec::new();
        use crate::words::{t, tn, tnf};
        out.push(match self.added.len() {
            0 => t("No new users.").to_string(),
            n => tn(n, "Added 1 user.", "Added {n} users."),
        });
        if self.already > 0 {
            out.push(tn(self.already, "1 was already there.", "{n} were already there."));
        }
        if !self.gone.is_empty() {
            let names: Vec<&str> = self.gone.iter().map(|g| g.shown.as_str()).collect();
            let names = names.join(", ");
            out.push(tnf(self.gone.len(), "1 is no longer in the directory's groups: {names}.", "{n} are no longer in the directory's groups: {names}.", &[("names", &names)]));
        }
        out.join(" ")
    }
}

/// Where a person's files go, as an admin chooses it on their page.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum HomeChoice {
    /// Whatever the default for new users gives (not by hand).
    Default,
    /// Fileflop's own storage, by hand.
    Own,
    /// A folder (that exists) inside a mounted source, by hand.
    Mount { mount: String, path: String },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SetHome {
    pub id: String,
    pub choice: HomeChoice,
}

/// The default for new users: `mount` empty is Fileflop's own storage (`pattern` is then not used).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SetDefaultHome {
    pub mount: String,
    pub pattern: String,
}

/// The default, given to these people (those of `UsersView::to_apply` the admin saw).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ApplyDefault {
    pub ids: Vec<String>,
}

/// The folders inside a folder of a mounted source, for choosing a person's home there.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MountFolders {
    pub mount: String,
    pub mount_name: String,
    /// Inside the mounted source: "" is its top, "users/alice".
    pub path: String,
    pub folders: Vec<String>,
    /// Fileflop may make folders here (it tried).
    pub writable: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NewMountFolder {
    pub mount: String,
    pub path: String,
    pub name: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_report_reads_plainly() {
        let mut r = SyncReport::default();
        assert_eq!(r.words(), "No new users.");
        r.added = vec![SyncAdded::default(); 12];
        r.already = 3;
        r.gone = vec![SyncGone { shown: "Alex".into(), ..Default::default() }, SyncGone { shown: "Riley".into(), ..Default::default() }];
        assert_eq!(r.words(), "Added 12 users. 3 were already there. 2 are no longer in the directory's groups: Alex, Riley.");
        r.error = "The directory can't be reached.".into();
        assert_eq!(r.words(), "The directory can't be reached.");
    }
}
