//! `fileflop --screenshot <file.png>`: a picture of the page, without a browser and without touching
//! anything of a Fileflop that runs on this computer. A second, private server is started for it:
//! its own scratch data folder, its own free port on this computer only, an admin with a password
//! that is made up for this one run, and the sample files. The page is drawn against it and saved.

use crate::{http, store};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// After this long the try is given up, whatever it is waiting for.
const TIME_LIMIT: Duration = Duration::from_secs(120);

pub fn take(file: &str) -> Result<(), String> {
    let scratch = std::env::temp_dir().join(format!("fileflop-picture-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&scratch);
    std::fs::create_dir_all(&scratch).map_err(|e| format!("a scratch folder can't be made: {e}"))?;
    // A relative name means the folder the program was started in, wherever the data is kept.
    let file = std::path::absolute(file).unwrap_or_else(|_| PathBuf::from(file));
    let result = picture_of_a_private_server(&scratch, &file);
    let _ = std::fs::remove_dir_all(&scratch);
    result
}

/// This program is the private server of a picture (not a server people use): only then do the made-up
/// people of pictures sign in without a directory (`ldap::sign_in_here`).
pub static PRIVATE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn picture_of_a_private_server(scratch: &Path, file: &Path) -> Result<(), String> {
    PRIVATE.store(true, std::sync::atomic::Ordering::Relaxed);
    store::keep_everything_in(scratch.join("data"));
    #[cfg(debug_assertions)]
    if std::env::var("FILEFLOP_SHOT_EDITORS").is_ok() {
        stand_in_editor(&scratch.join("data"))?;
    }
    // (Port 0: the system gives a free one. 127.0.0.1: nothing outside this computer reaches it.)
    let (port, _workers) = http::start("127.0.0.1:0", true, &sample_env(scratch)?)?;
    // Made-up events, so the activity log has something to show.
    crate::log::samples();
    if port == 0 {
        return Err("the private server's port isn't known".into());
    }
    let watched = scratch.to_path_buf();
    std::thread::spawn(move || {
        std::thread::sleep(TIME_LIMIT);
        let _ = std::fs::remove_dir_all(&watched);
        eprintln!("fileflop: the picture took too long and was given up");
        std::process::exit(3);
    });
    fileflop_web::picture::take(fileflop_web::picture::Picture { server: format!("http://127.0.0.1:{port}"), file: file.to_path_buf(), name: "sam".into(), password: one_time_password()?, sections: scratch.join("sections") })
}

/// FILEFLOP_SHOT_ENV=1: made-up settings from the environment, to see how the control panel shows them:
/// sign-in through an organisation wholly, a directory and e-mail partly (with their passwords, so the
/// fields beside them are held), a shared section, a mount and the languages. Otherwise none.
fn sample_env(scratch: &Path) -> Result<crate::env::Env, String> {
    if let Ok(how) = std::env::var("FILEFLOP_SHOT_USERS") {
        return users_env(scratch, &how);
    }
    // (FILEFLOP_SHOT_WAITING=1: the same made-up directory, for people who wait for approval.)
    if std::env::var("FILEFLOP_SHOT_WAITING").is_ok() {
        return users_env(scratch, "1");
    }
    if std::env::var("FILEFLOP_SHOT_ENV").is_err() {
        // (With FILEFLOP_SHOT_SEALED=1, the server has a made-up key for encrypting files: the sample
        // bucket of FILEFLOP_SHOT_GROUPS is then an encrypted one.)
        if std::env::var("FILEFLOP_SHOT_SEALED").is_ok() {
            use base64::Engine;
            let key = scratch.join("made-up.key");
            std::fs::write(&key, base64::engine::general_purpose::STANDARD.encode([7u8; 32])).map_err(|e| e.to_string())?;
            // (=own: Fileflop's own storage is encrypted too.)
            if std::env::var("FILEFLOP_SHOT_SEALED").as_deref() == Ok("own") {
                return Ok(crate::env::Env::of(&[(crate::sealed::KEY_FILE, &key.to_string_lossy()), ("FILEFLOP_ENCRYPT_FILES", "1")]));
            }
            return Ok(crate::env::Env::of(&[(crate::sealed::KEY_FILE, &key.to_string_lossy())]));
        }
        return Ok(crate::env::Env::default());
    }
    let (handbook, archive) = (scratch.join("env").join("Policies"), scratch.join("env").join("Archive"));
    for f in [&handbook, &archive] {
        std::fs::create_dir_all(f).map_err(|e| format!("a scratch folder can't be made: {e}"))?;
    }
    let (handbook, archive) = (handbook.to_string_lossy().to_string(), archive.to_string_lossy().to_string());
    // (With FILEFLOP_SHOT_HOMES=off, the environment switches "My files" off for members.)
    let homes = if std::env::var("FILEFLOP_SHOT_HOMES").as_deref() == Ok("off") { "0" } else { "" };
    // (With FILEFLOP_SHOT_STORAGE=on, the environment lets members add external storage.)
    let storage = if std::env::var("FILEFLOP_SHOT_STORAGE").as_deref() == Ok("on") { "1" } else { "" };
    // (With FILEFLOP_SHOT_SIGN_IN_ROWS, the environment gives the LDAP groups too.)
    let ldap_groups = if std::env::var("FILEFLOP_SHOT_SIGN_IN_ROWS").is_ok() { "cn=staff,ou=groups,dc=example,dc=com;cn=design,ou=groups,dc=example,dc=com" } else { "" };
    // (Three languages people can choose, and FILEFLOP_SHOT_LANG's one, the default; or English.)
    let lang = std::env::var("FILEFLOP_SHOT_LANG").unwrap_or_default();
    let languages = if lang.is_empty() || ["en", "de", "fr"].contains(&lang.as_str()) { "en,de,fr".to_string() } else { format!("en,de,fr,{lang}") };
    let language = if lang.is_empty() { "en" } else { lang.as_str() };
    Ok(crate::env::Env::of(&[
        ("FILEFLOP_LANGUAGES", &languages),
        ("FILEFLOP_LANGUAGE", language),
        ("FILEFLOP_MY_FILES_FOR_MEMBERS", homes),
        ("FILEFLOP_MEMBERS_ADD_STORAGE", storage),
        ("FILEFLOP_LINK_DAYS", "14"),
        ("FILEFLOP_TAB_ICON", "dark"),
        ("FILEFLOP_ADDRESSES", "1"),
        ("FILEFLOP_OIDC_ENABLED", "1"),
        ("FILEFLOP_OIDC_ISSUER", "https://login.example.com/realms/office"),
        ("FILEFLOP_OIDC_CLIENT_ID", "fileflop"),
        ("FILEFLOP_OIDC_CLIENT_SECRET", "made-up-secret"),
        ("FILEFLOP_OIDC_CREATE_ACCOUNTS", "1"),
        ("FILEFLOP_OIDC_GROUPS", "staff, design"),
        ("FILEFLOP_LDAP_MEMBER_GROUP", ldap_groups),
        ("FILEFLOP_LDAP_ADDRESS", "ldaps://ldap.example.com"),
        ("FILEFLOP_LDAP_BIND_PASSWORD", "made-up-password"),
        ("FILEFLOP_LDAP_BASE", "ou=people,dc=example,dc=com"),
        ("FILEFLOP_LDAP_JOIN_PROVIDER", "1"),
        ("FILEFLOP_LDAP_JOIN_ATTRIBUTE", "userPrincipalName"),
        ("FILEFLOP_MAIL_HOST", "mail.example.com"),
        ("FILEFLOP_MAIL_SECURITY", "starttls"),
        ("FILEFLOP_MAIL_FROM_ADDRESS", "fileflop@example.com"),
        ("FILEFLOP_SECTION_1_NAME", "Policies"),
        ("FILEFLOP_SECTION_1_FOLDER", &handbook),
        ("FILEFLOP_MOUNT_1_NAME", "Archive"),
        ("FILEFLOP_MOUNT_1_FOLDER", &archive),
    ]))
}

/// FILEFLOP_SHOT_USERS=1: for the Users page, a made-up directory (that nothing answers at) and a mounted source
/// "Home folders" holding the folders of an older file server ("users/Alice", "users/casey"), given as the
/// place of new users' files (`users/{name}`); =synced: "Sync users now" then takes in made-up people instead of
/// asking the directory (sync.rs, debug builds only); =away: the mounted source is an empty folder, as when its
/// volume isn't there; =open: it is for everyone, so members see all its folders; =template: only the default.
fn users_env(scratch: &Path, how: &str) -> Result<crate::env::Env, String> {
    let nas = scratch.join("nas");
    let made = |p: &Path| std::fs::create_dir_all(p).map_err(|e| format!("a scratch folder can't be made: {e}"));
    made(&nas)?;
    if how != "away" {
        for f in ["users/Alice/Projects", "users/casey", "archive"] {
            made(&nas.join(f))?;
        }
        std::fs::write(nas.join("users/Alice/Projects/plan.txt"), "The plan, from the old file server.\n").map_err(|e| e.to_string())?;
    }
    let nas = nas.to_string_lossy().to_string();
    Ok(crate::env::Env::of(&[
        ("FILEFLOP_LDAP_ADDRESS", "ldap://127.0.0.1:1"),
        ("FILEFLOP_LDAP_BIND_DN", "cn=fileflop,ou=services,dc=example,dc=com"),
        ("FILEFLOP_LDAP_BIND_PASSWORD", "made-up-password"),
        ("FILEFLOP_LDAP_BASE", "ou=people,dc=example,dc=com"),
        ("FILEFLOP_LDAP_FILTER", "(mail={name})"),
        ("FILEFLOP_LDAP_MEMBER_GROUP", "cn=fileflop-users,ou=groups,dc=example,dc=com"),
        ("FILEFLOP_MOUNT_1_NAME", "Home folders"),
        ("FILEFLOP_MOUNT_1_FOLDER", &nas),
        ("FILEFLOP_MOUNT_1_WRITABLE", "1"),
        ("FILEFLOP_MOUNT_1_EVERYONE", if how == "open" { "1" } else { "0" }),
        // (=1 leaves the default to be set on the page.)
        ("FILEFLOP_HOME_TEMPLATE", if how == "1" { "" } else { "Home folders/users/{name}" }),
    ]))
}

/// FILEFLOP_SHOT_EDITORS=1: the stand-in editor (`crates/server/tests/editor/`) is put in the scratch data
/// folder, so "Edit in Samplecraft" shows for text files and the control panel's Editors page has one found.
/// Only in debug builds, where the stand-in is known (`editors::STAND_IN`); a release never holds it.
#[cfg(debug_assertions)]
fn stand_in_editor(data: &Path) -> Result<(), String> {
    let dir = data.join("editors").join("samplecraft");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let files: [(&str, &[u8]); 4] = [
        ("index.html", include_bytes!("../tests/editor/samplecraft/index.html")),
        ("samplecraft-5a3c9e1f0b7d2468.js", include_bytes!("../tests/editor/samplecraft/samplecraft-5a3c9e1f0b7d2468.js")),
        ("samplecraft-5a3c9e1f0b7d2468_bg.wasm", include_bytes!("../tests/editor/samplecraft/samplecraft-5a3c9e1f0b7d2468_bg.wasm")),
        ("samplecraft-worker-9d1e7c3b5a2f4680.js", include_bytes!("../tests/editor/samplecraft/samplecraft-worker-9d1e7c3b5a2f4680.js")),
    ];
    for (name, bytes) in files {
        std::fs::write(dir.join(name), bytes).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// 32 random letters and digits, used for this run only and never shown.
fn one_time_password() -> Result<String, String> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(|_| "this computer couldn't make a random number".to_string())?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}
