//! External storage made in the control panel, changed with the form it was made with (`AdminOp::EditMount`),
//! and that form's "Try it" (`POST /api/mount-try`), which connects, signs in and lists the top folder,
//! changing nothing.
//!
//! - Adding, changing and trying check the form the same way (`connection`), with the same sentences.
//! - A change keeps the mount's id, who sees it and whether it is encrypted; the kind can't change.
//! - A kept password or secret key never goes to the page (`form_of`); an empty field keeps it (`keep_secrets`),
//!   also when the server's address changes. It is only used for someone who may change that storage.
//! - The environment's storage isn't changed here; an admin changes storage for everyone or for groups, and
//!   their own; a member their own while members may add storage. Someone's own storage (with their login)
//!   is only theirs to change.

use std::path::PathBuf;

use fileflop_shared::api::{MountKind, MountTried, MountTry, NewMount};

use crate::accounts::{Accounts, Mount, MountKind as AMount, User};
use crate::http::{problem, Answer, App};
use crate::{ftp, nfs, remote, s3, smb, store};

pub(crate) const KIND_FIXED: &str = "The kind can't be changed. Add new storage of the other kind and remove this one.";
pub(crate) const ENCRYPTION_FIXED: &str = "Encryption isn't switched here: files already there are stored one way. The Encryption page switches it.";
const SOMEONES_OWN: &str = "This storage is someone's own: only they can change it.";
const NFS_NOT_TRIED: &str = "An NFS share is tried once it is added: Fileflop connects it then.";
const NO_NAME: &str = "Give the mount a name.";

fn bad(text: impl AsRef<str>) -> Answer {
    problem(400, text.as_ref())
}

fn refused() -> Answer {
    problem(403, "You may not do that.")
}

use crate::api::shared_kind;

/// The kind kept, of a kind in the form.
fn stored_kind(k: MountKind) -> AMount {
    match k {
        MountKind::Folder => AMount::Folder,
        MountKind::Nfs => AMount::Nfs,
        MountKind::Ftp => AMount::Ftp,
        MountKind::S3 => AMount::S3,
        MountKind::Smb => AMount::Smb,
    }
}

/// Someone's own storage, seen only by them (as `SetMountAccess` has it): not for everyone, not for groups.
fn someones_own(m: &Mount) -> bool {
    !m.everyone && !m.owner.is_empty()
}

/// Whether this person may change this storage (and try it with what is kept for it).
pub(crate) fn may_edit(a: &Accounts, m: &Mount, user: &User) -> Result<(), Answer> {
    crate::env::not_a_place_of_it(a, &m.id).map_err(bad)?;
    if user.is_admin() {
        // (Someone's own storage holds their own login: it is theirs to change, or an admin's to remove.)
        if someones_own(m) && m.owner != user.id {
            return Err(problem(403, SOMEONES_OWN));
        }
        return Ok(());
    }
    if m.owner != user.id {
        return Err(refused());
    }
    if !a.members_add_storage {
        return Err(problem(403, crate::api::NO_ADD_STORAGE));
    }
    Ok(())
}

/// What is kept of a mount, to fill the form with: never a password or a secret key.
pub(crate) fn form_of(m: &Mount) -> NewMount {
    let port = |p: u16, usual: u16| if p == 0 || p == usual { String::new() } else { p.to_string() };
    NewMount {
        name: m.name.clone(),
        kind: shared_kind(m.kind),
        folder: if m.kind == AMount::Folder || (m.kind == AMount::Nfs && m.nfs_source.is_empty()) { m.folder.display().to_string() } else { String::new() },
        nfs_source: m.nfs_source.clone(),
        ftp_host: m.ftp.host.clone(),
        ftp_port: port(m.ftp.port, ftp::DEFAULT_PORT),
        ftp_user: m.ftp.user.clone(),
        ftp_password: String::new(),
        ftp_dir: m.ftp.dir.clone(),
        s3: fileflop_shared::api::S3Form {
            endpoint: m.s3.endpoint.clone(),
            region: m.s3.region.clone(),
            bucket: m.s3.bucket.clone(),
            prefix: m.s3.prefix.trim_end_matches('/').to_string(),
            access_key: m.s3.access_key.clone(),
            secret_key: String::new(),
            path_style: m.s3.path_style,
        },
        smb: fileflop_shared::api::SmbForm { server: m.smb.server.clone(), port: port(m.smb.port, smb::DEFAULT_PORT), share: m.smb.share.clone(), dir: m.smb.dir.clone(), domain: m.smb.domain.clone(), user: m.smb.user.clone(), password: String::new() },
        encrypt: m.encrypt,
        writable: m.writable,
        everyone: m.everyone,
        for_groups: m.for_groups(),
        groups: m.groups.clone(),
    }
}

/// A password or a secret key is kept for this mount.
pub(crate) fn has_secret(m: &Mount) -> bool {
    match m.kind {
        AMount::Ftp => !m.ftp.password.is_empty(),
        AMount::S3 => !m.s3.secret_key.is_empty(),
        AMount::Smb => !m.smb.password.is_empty(),
        _ => false,
    }
}

/// An empty password or secret key in the form is the one kept for `old` (whatever else changed).
fn keep_secrets(n: &mut NewMount, old: &Mount) {
    if n.ftp_password.is_empty() {
        n.ftp_password = old.ftp.password.clone();
    }
    if n.s3.secret_key.trim().is_empty() {
        n.s3.secret_key = old.s3.secret_key.clone();
    }
    if n.smb.password.is_empty() {
        n.smb.password = old.smb.password.clone();
    }
}

/// Where the mount is and how it is reached, from the form, checked: its kind, folder, NFS source, FTP, S3 or
/// SMB. `a`: the accounts without this mount (a folder may not be shared or mounted twice). The rest of `m`
/// (name, who sees it, encryption) is left as it is.
pub(crate) fn connection(a: &Accounts, m: &mut Mount, n: &NewMount, admin: bool) -> Result<(), Answer> {
    (m.folder, m.nfs_source, m.ftp, m.s3, m.smb) = (PathBuf::new(), String::new(), Default::default(), Default::default(), Default::default());
    m.kind = stored_kind(n.kind);
    match n.kind {
        MountKind::Folder => {
            // A folder of the server: only an admin decides who sees which of those.
            if !admin {
                return Err(refused());
            }
            // (Homes put in this very storage may be inside it: they follow its folder, homes.rs.)
            m.folder = crate::api::free_folder_for(a, &n.folder, &m.id).map_err(bad)?;
        }
        MountKind::Nfs => {
            if !admin {
                return Err(refused());
            }
            if !n.folder.trim().is_empty() {
                m.folder = crate::api::free_folder_for(a, &n.folder, &m.id).map_err(bad)?;
            } else {
                nfs::valid_source(n.nfs_source.trim()).map_err(bad)?;
                m.nfs_source = n.nfs_source.trim().to_string();
                m.folder = store::data_dir().join("mounts").join(&m.id);
            }
        }
        MountKind::Ftp => {
            let host = n.ftp_host.trim();
            ftp::check_host(host).map_err(bad)?;
            let port = ftp::port_of(&n.ftp_port).map_err(bad)?;
            m.ftp = ftp::Target { host: host.to_string(), port, user: n.ftp_user.trim().to_string(), password: n.ftp_password.clone(), dir: n.ftp_dir.trim().to_string(), outside_only: false };
        }
        MountKind::S3 => m.s3 = s3::Target::from_form(&n.s3).map_err(bad)?,
        MountKind::Smb => m.smb = smb::Target::from_form(&n.smb).map_err(bad)?,
    }
    Ok(())
}

/// `AdminOp::EditMount`, with the accounts held. Changes the mount in place; the caller saves. A network folder
/// Fileflop had connected from another source is disconnected first.
pub(crate) fn edit(a: &mut Accounts, user: &User, id: &str, n: NewMount) -> Result<(), Answer> {
    let i = a.mounts.iter().position(|m| m.id == id).ok_or_else(|| problem(404, "That isn't there any more."))?;
    let old = a.mounts[i].clone();
    may_edit(a, &old, user)?;
    if n.kind != shared_kind(old.kind) {
        return Err(bad(KIND_FIXED));
    }
    if n.encrypt != old.encrypt {
        return Err(bad(ENCRYPTION_FIXED));
    }
    let name = n.name.trim().to_string();
    if name.is_empty() {
        return Err(bad(NO_NAME));
    }
    let mut n = n;
    keep_secrets(&mut n, &old);
    let mut others = a.clone();
    others.mounts.remove(i);
    let mut m = old.clone();
    connection(&others, &mut m, &n, user.is_admin())?;
    m.name = name;
    // Whether what's in it may be changed, for everyone or for its owner. (For groups, each group says, on its
    // page: `SetMountAccess`.)
    if !old.for_groups() {
        m.writable = n.writable;
    }
    let was_connected = old.kind == AMount::Nfs && !old.nfs_source.is_empty();
    if was_connected && (m.nfs_source != old.nfs_source || m.folder != old.folder) {
        let _ = nfs::disconnect(&old.folder);
    }
    let moved = m.folder != old.folder;
    a.mounts[i] = m;
    if moved {
        crate::homes::settle(a);
    }
    Ok(())
}

/// "Try it": the form as typed (with the kept secret where a field is empty, for storage this person may
/// change) is connected to and its top folder listed. Nothing is kept or changed. Storage a member tries is
/// connected only outside this network, as their own storage is.
pub(crate) fn try_it(app: &App, user: &User, t: MountTry) -> Result<MountTried, Answer> {
    let admin = user.is_admin();
    let (m, same_nfs) = {
        let a = app.accounts.lock().unwrap();
        if !admin && !a.members_add_storage {
            return Err(problem(403, crate::api::NO_ADD_STORAGE));
        }
        let mut n = t.mount;
        let mut others = a.clone();
        let (mut m, same_nfs) = if t.id.is_empty() {
            (Mount { id: "trying".into(), name: String::new(), kind: stored_kind(n.kind), folder: PathBuf::new(), nfs_source: String::new(), ftp: Default::default(), s3: Default::default(), smb: Default::default(), encrypt: false, sealed: false, writable: false, everyone: false, owner: user.id.clone(), groups: Vec::new() }, None)
        } else {
            let old = a.mounts.iter().find(|m| m.id == t.id).cloned().ok_or_else(|| problem(404, "That isn't there any more."))?;
            // (Before any kept secret is used: only for someone who may change this storage.)
            may_edit(&a, &old, user)?;
            if n.kind != shared_kind(old.kind) {
                return Err(bad(KIND_FIXED));
            }
            keep_secrets(&mut n, &old);
            others.mounts.retain(|x| x.id != t.id);
            let same = (old.kind == AMount::Nfs && !old.nfs_source.is_empty()).then(|| old.nfs_source.clone());
            (old, same)
        };
        connection(&others, &mut m, &n, admin)?;
        let same_nfs = same_nfs.is_some_and(|s| s == m.nfs_source);
        (m, same_nfs)
    };
    let mut m = m;
    m.sealed = false;
    let outside_only = !admin;
    (m.ftp.outside_only, m.s3.outside_only, m.smb.outside_only) = (outside_only, outside_only, outside_only);
    let secrets = [m.ftp.password.clone(), m.s3.secret_key.clone(), m.smb.password.clone()];
    let found: Result<u64, String> = match m.kind {
        AMount::Ftp | AMount::S3 | AMount::Smb => remote::list(&m, "").map(|e| e.len() as u64),
        AMount::Nfs if !m.nfs_source.is_empty() && !(same_nfs && nfs::is_connected(&m.folder)) => Err(NFS_NOT_TRIED.into()),
        _ => count_folder(&m.folder),
    };
    Ok(match found {
        Ok(things) => MountTried { works: true, things, problem: String::new() },
        Err(e) => MountTried { works: false, things: 0, problem: without_secrets(&e, &secrets) },
    })
}

/// The things in a folder of the server, Fileflop's own folder left out.
fn count_folder(folder: &std::path::Path) -> Result<u64, String> {
    let rd = std::fs::read_dir(folder).map_err(|_| "That folder can't be opened.".to_string())?;
    Ok(rd.flatten().filter(|e| e.file_name() != crate::model::OWN_DIR).count() as u64)
}

/// A sentence that might repeat what a server was sent, with every password and secret key taken out.
fn without_secrets(text: &str, secrets: &[String]) -> String {
    let mut t = text.to_string();
    for s in secrets.iter().filter(|s| s.len() >= 3) {
        t = t.replace(s.as_str(), "…");
    }
    t
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn storage_from_the_environment_is_not_changed_here() {
        let d = crate::tests::scratch("edit-env-mount");
        store::TEST_ROOT.with(|r| *r.borrow_mut() = Some(d.to_path_buf()));
        std::fs::create_dir_all(store::homes_dir()).unwrap();
        let mut a = Accounts::default();
        let alice = a.add_user("alice", "", Some("a long password"), crate::accounts::Role::Admin, None, &store::homes_dir()).unwrap();
        let env = crate::env::Env::of(&[("FILEFLOP_MOUNT_1_NAME", "Old server"), ("FILEFLOP_MOUNT_1_KIND", "ftp"), ("FILEFLOP_MOUNT_1_FTP_HOST", "files.example.com"), ("FILEFLOP_MOUNT_1_FTP_PASSWORD", "made-up-env")]);
        crate::env::apply(&mut a, &env);
        let m = a.mounts.iter().find(|m| m.name == "Old server").cloned().expect("made by the environment");
        assert_eq!(may_edit(&a, &m, &alice).map_err(|e| e.status_code().0), Err(400), "no form for the page");
        let n = NewMount { name: "Renamed".into(), ftp_host: "192.0.2.30".into(), ..form_of(&m) };
        assert!(edit(&mut a, &alice, &m.id, n).is_err());
        let kept = a.mounts.iter().find(|x| x.id == m.id).unwrap();
        assert!(kept.name == "Old server" && kept.ftp.host == "files.example.com" && kept.ftp.password == "made-up-env");
        store::TEST_ROOT.with(|r| *r.borrow_mut() = None);
    }

    #[test]
    fn who_may_change_which_storage() {
        let d = crate::tests::scratch("edit-who");
        let homes = d.join("homes");
        let mut a = Accounts::default();
        let role = |admin: bool| if admin { crate::accounts::Role::Admin } else { crate::accounts::Role::Member };
        let boss = a.add_user("boss", "", Some("a long password"), role(true), None, &homes).unwrap();
        let other = a.add_user("other", "", Some("a long password"), role(true), None, &homes).unwrap();
        let riley = a.add_user("riley", "", Some("a long password"), role(false), None, &homes).unwrap();
        let mount = |id: &str, owner: &str, everyone: bool| Mount { id: id.into(), name: id.into(), kind: AMount::Ftp, folder: PathBuf::new(), nfs_source: String::new(), ftp: Default::default(), s3: Default::default(), smb: Default::default(), encrypt: false, sealed: false, writable: true, everyone, owner: owner.into(), groups: Vec::new() };
        // (An everyone-storage an admin added keeps that admin as its owner until its access is set.)
        let (everyones, bosses, rileys, groups) = (mount("everyone", &boss.id, true), mount("boss's", &boss.id, false), mount("riley's", &riley.id, false), mount("groups", "", false));
        let may = |a: &Accounts, m: &Mount, u: &User| may_edit(a, m, u).map_err(|e| e.status_code().0);
        assert_eq!(may(&a, &everyones, &other), Ok(()), "any admin, whoever added it");
        assert_eq!(may(&a, &groups, &other), Ok(()));
        assert_eq!((may(&a, &bosses, &boss), may(&a, &bosses, &other)), (Ok(()), Err(403)), "an admin's own login is theirs");
        assert_eq!(may(&a, &rileys, &boss), Err(403), "a member's own login is theirs");
        assert_eq!((may(&a, &everyones, &riley), may(&a, &groups, &riley)), (Err(403), Err(403)));
        assert_eq!(may(&a, &rileys, &riley), Err(403), "not while members may not add storage");
        a.members_add_storage = true;
        assert_eq!(may(&a, &rileys, &riley), Ok(()));
        // The admin who added everyone's storage gone: still any admin's to change.
        a.remove_user(&boss.id).unwrap();
        assert_eq!(may(&a, &everyones, &other), Ok(()));
    }

    #[test]
    fn secrets_are_taken_out_of_a_sentence() {
        let said = without_secrets("530 Login with made-up-pw refused", &["made-up-pw".into(), String::new()]);
        assert_eq!(said, "530 Login with … refused");
    }

    #[test]
    fn the_form_of_a_mount_holds_no_secret() {
        let mut m = Mount { id: "m1".into(), name: "Old server".into(), kind: AMount::Ftp, folder: PathBuf::new(), nfs_source: String::new(), ftp: Default::default(), s3: Default::default(), smb: Default::default(), encrypt: false, sealed: false, writable: true, everyone: true, owner: String::new(), groups: Vec::new() };
        m.ftp = ftp::Target { host: "files.example.com".into(), port: 2121, user: "alice".into(), password: "made-up-ftp".into(), dir: "/pub".into(), outside_only: false };
        m.s3.secret_key = "made-up-s3".into();
        m.smb.password = "made-up-smb".into();
        let f = form_of(&m);
        let all = serde_json::to_string(&f).unwrap();
        assert!(!all.contains("made-up"), "{all}");
        assert_eq!((f.ftp_host.as_str(), f.ftp_port.as_str(), f.ftp_user.as_str(), f.ftp_dir.as_str()), ("files.example.com", "2121", "alice", "/pub"));
        assert!(has_secret(&m));
        m.ftp.port = ftp::DEFAULT_PORT;
        assert_eq!(form_of(&m).ftp_port, "", "the usual port: the field stays empty");
    }

    #[test]
    fn an_empty_secret_keeps_the_kept_one_and_a_typed_one_replaces_it() {
        let mut old = Mount { id: "m1".into(), name: "Share".into(), kind: AMount::Smb, folder: PathBuf::new(), nfs_source: String::new(), ftp: Default::default(), s3: Default::default(), smb: Default::default(), encrypt: false, sealed: false, writable: true, everyone: true, owner: String::new(), groups: Vec::new() };
        old.smb.password = "kept".into();
        let mut n = form_of(&old);
        n.smb.server = "192.0.2.20".into();
        keep_secrets(&mut n, &old);
        assert_eq!(n.smb.password, "kept");
        let mut n = form_of(&old);
        n.smb.password = "typed".into();
        keep_secrets(&mut n, &old);
        assert_eq!(n.smb.password, "typed");
    }
}
