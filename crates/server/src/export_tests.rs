//! Tests of "Export settings" (export.rs): no secret in either file, the env file read back by env.rs gives
//! the same settings, and the route over HTTP (called from the whole-server test in tests.rs).

use super::*;
use crate::accounts::Linked;
use crate::env::Env;
use crate::store;
use crate::tests::scratch;
use fileflop_shared::api::SectionGroup;
use std::path::{Path, PathBuf};

/// Every line is empty, a comment, or one `FILEFLOP_…=value`.
fn lines_are_clean(text: &str) {
    for line in text.lines() {
        let var = line.split_once('=').is_some_and(|(n, _)| n.starts_with("FILEFLOP_") && n.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_'));
        assert!(line.is_empty() || line.starts_with('#') || var, "a line that is neither: {line:?}");
    }
}

/// The variables of an env file, as an operator's config would give them.
fn pairs(text: &str) -> Vec<(String, String)> {
    text.lines().filter(|l| !l.starts_with('#') && !l.is_empty()).map(|l| l.split_once('=').map(|(n, v)| (n.to_string(), v.to_string())).unwrap()).collect()
}

/// The secrets the file asks for as files: `# FILEFLOP_X_FILE=<…>` gives `FILEFLOP_X`.
fn asked_secrets(text: &str) -> Vec<String> {
    text.lines().filter_map(|l| l.strip_prefix("# ")?.split_once("_FILE=<").map(|(n, _)| n.to_string())).collect()
}

#[allow(clippy::too_many_arguments)]
fn section(id: &str, name: &str, folder: PathBuf, writable: bool, everyone: bool, groups: Vec<SectionGroup>, encrypt: bool, sealed: bool) -> Section {
    Section { id: id.into(), name: name.into(), folder, encrypt, sealed, writable, everyone, groups, quota_mb: 0 }
}

fn mount(id: &str, name: &str, kind: MountKind) -> Mount {
    Mount { id: id.into(), name: name.into(), kind, folder: PathBuf::new(), nfs_source: String::new(), ftp: Default::default(), s3: Default::default(), smb: Default::default(), encrypt: false, sealed: false, writable: false, everyone: true, owner: String::new(), groups: Vec::new() }
}

fn group(a: &mut Accounts, name: &str) -> String {
    a.add_group(name).unwrap().id
}

/// Accounts with everything set, the secrets from `secret` (each one its own marker), folders made in
/// `d`. Two sections (one with a folder, one in Fileflop's storage), a folder, an NFS, an FTP, an S3 and an
/// SMB mount, two groups.
fn everything(d: &Path, secret: impl Fn(&str) -> String) -> Accounts {
    let mut a = Accounts::default();
    let alice = a.add_user("alice", "Alice Example", Some("a long password"), Role::Admin, None, &store::homes_dir()).unwrap();
    let riley = a.add_user("riley", "Riley Example", Some("another long password"), Role::Member, None, &store::homes_dir()).unwrap();
    let staff = group(&mut a, "Staff");
    let design = group(&mut a, "Design");
    a.groups[0].members = vec![alice.id.clone(), riley.id.clone()];
    a.groups[1].rights.space_mb = 500;
    a.provider.enabled = true;
    a.provider.config.issuer = "https://login.example.com/realms/office".into();
    a.provider.config.client_id = "fileflop".into();
    a.provider.config.client_secret = secret("oidc");
    a.provider.create_accounts = true;
    a.provider.groups = "Staff, Design".into();
    a.provider.groups_scope = false;
    a.provider.users = vec!["sam@example.com".into()];
    a.approval = true;
    a.users[1].approved = true;
    let l = &mut a.ldap;
    l.enabled = true;
    l.address = "ldaps://ldap.example.com".into();
    l.starttls = false;
    l.bind_dn = "cn=fileflop,dc=example,dc=com".into();
    l.bind_password = secret("ldap");
    l.base = "ou=people,dc=example,dc=com".into();
    l.filter = "(&(objectClass=person)(uid={name}))".into();
    l.id_attribute = "entryUUID".into();
    l.name_attribute = "cn".into();
    l.member_group = "cn=files,ou=groups,dc=example,dc=com".into();
    l.maintainer_group = "cn=ops,ou=groups,dc=example,dc=com".into();
    l.admin_group = "cn=admins,ou=groups,dc=example,dc=com".into();
    l.join_by_name = true;
    l.create_accounts = true;
    l.join_claim = "preferred_username".into();
    l.join_attribute = "uid".into();
    let m = &mut a.mail;
    m.enabled = true;
    m.host = "mail.example.com".into();
    m.port = 587;
    m.security = MailSecurity::StartTls;
    m.user = "fileflop".into();
    m.password = secret("mail");
    m.from_address = "fileflop@example.com".into();
    m.from_name = "Files of Example".into();
    m.public_url = "https://files.example.com".into();
    let e = &mut a.meaning;
    e.enabled = true;
    e.url = "https://embeddings.example.com/v1".into();
    e.model = "intfloat/multilingual-e5-base".into();
    e.key = secret("embeddings");
    e.query_prefix = "query:".into();
    e.text_prefix = "passage:".into();
    e.encrypted = true;
    e.ca_file = "embeddings-ca.pem".into();
    std::fs::create_dir_all(store::data_dir()).unwrap();
    std::fs::write(store::data_dir().join("embeddings-ca.pem"), crate::ca::tests::made_up("localhost").0).unwrap();
    a.no_member_homes = true;
    a.members_add_storage = true;
    a.home_quota_mb = 20_000;
    a.languages = vec!["de".into(), "en".into()];
    a.language = "de".into();
    a.encrypt_own = true;
    a.sealed_own = true;
    // The places.
    std::fs::create_dir_all(d.join("team")).unwrap();
    std::fs::create_dir_all(d.join("media")).unwrap();
    std::fs::create_dir_all(store::sections_dir().join("Archive")).unwrap();
    let team = d.join("team").canonicalize().unwrap();
    let archive = store::sections_dir().join("Archive").canonicalize().unwrap();
    a.sections.push(section("s1", "Team", team, true, false, vec![SectionGroup { id: staff.clone(), writable: true }], true, true));
    a.sections[0].quota_mb = 50_000;
    a.sections.push(section("s2", "Archive", archive, false, true, Vec::new(), false, false));
    // Renamed since it was made: its folder keeps the old name.
    std::fs::create_dir_all(store::sections_dir().join("Old name")).unwrap();
    let renamed = store::sections_dir().join("Old name").canonicalize().unwrap();
    a.sections.push(section("s3", "New name", renamed, true, true, Vec::new(), false, false));
    let mut media = mount("m1", "Media", MountKind::Folder);
    media.folder = d.join("media").canonicalize().unwrap();
    media.writable = true;
    let mut nas = mount("m2", "NAS", MountKind::Nfs);
    nas.nfs_source = "nas.example.com:/volume1/files".into();
    nas.folder = store::data_dir().join("mounts/m2");
    let mut ftp = mount("m3", "Old FTP", MountKind::Ftp);
    ftp.ftp = crate::ftp::Target { host: "ftp.example.com".into(), port: 2121, user: "bob".into(), password: secret("ftp"), dir: "/pub".into(), outside_only: false };
    let mut s3 = mount("m4", "Docs bucket", MountKind::S3);
    s3.s3 = crate::s3::Target { endpoint: "https://s3.example.org".into(), region: "eu-1".into(), bucket: "docs".into(), prefix: "team/".into(), access_key: "AKEXAMPLE".into(), secret_key: secret("s3"), path_style: true, outside_only: false };
    s3.everyone = false;
    s3.groups = vec![SectionGroup { id: design.clone(), writable: false }];
    s3.encrypt = true;
    s3.sealed = true;
    let mut smb = mount("m5", "Office", MountKind::Smb);
    smb.smb = crate::smb::Target { server: "smb.example.com".into(), port: 445, share: "Office".into(), dir: "a/b".into(), domain: "WORK".into(), user: "carol".into(), password: secret("smb"), outside_only: false };
    smb.sealed = true;
    smb.writable = true;
    a.mounts.extend([media, nas, ftp, s3, smb]);
    a.home_template = crate::homes::Template { mount: "m1".into(), pattern: "users/{name}".into() };
    a
}

fn settings() -> ServerSettings {
    let mut s = ServerSettings { name: "Example files".into(), theme: "harbour".into(), picture: 1, sharing: false, link_days: 14, tab_icon: "white".into(), addresses: false, ..Default::default() };
    s.helpers.insert("ffmpeg".into(), false);
    s.start.grid = true;
    s.start.side_hidden = [fileflop_shared::order::TRASH.to_string(), fileflop_shared::start::PADS.to_string()].into();
    s.start.col_tags = true;
    s.start.sort_key = fileflop_shared::model::SortKey::Created;
    s
}

#[test]
fn a_name_and_password_in_an_address_are_left_out() {
    assert_eq!(no_login("https://u:pw@login.example.com/realms/x"), "https://login.example.com/realms/x");
    assert_eq!(no_login("ldaps://cn=a:pw@ldap.example.com"), "ldaps://ldap.example.com");
    assert_eq!(no_login("u:pw@nas.example.com:/volume1"), "nas.example.com:/volume1");
    assert_eq!(no_login("https://a@b:pw@host.example.com:8080?x=1"), "https://host.example.com:8080?x=1");
    assert_eq!(no_login("https://host.example.com/a@b"), "https://host.example.com/a@b", "an @ in the path is no login");
    assert_eq!(no_login("nas.example.com:/volume1"), "nas.example.com:/volume1");
    assert_eq!(no_login(""), "");
}

#[test]
fn no_secret_is_in_either_file() {
    let d = scratch("export-secrets");
    store::TEST_ROOT.with(|r| *r.borrow_mut() = Some(d.to_path_buf()));
    std::fs::create_dir_all(store::homes_dir()).unwrap();
    let mark = |what: &str| format!("MARK-{what}-Q7z");
    let mut a = everything(&d, mark);
    // Every other place a secret can be: hashes of passwords and keys, a member's own storage, a name and
    // password written into each address.
    a.users[0].password = Some(mark("hash"));
    a.users[0].links.push(Linked::Oidc { issuer: "https://login.example.com".into(), subject: mark("subject"), join: None, groups: None });
    a.users[0].email = mark("email");
    a.users[0].note = mark("note");
    a.keys.push(crate::keys::Key { id: "k1".into(), owner: a.users[0].id.clone(), name: "script".into(), change: false, last_day: String::new(), made: 0, last_used: 0, hash: mark("keyhash"), start: mark("keystart"), limit: None });
    let mut own = mount("m9", "Riley's FTP", MountKind::Ftp);
    own.owner = a.users[1].id.clone();
    own.everyone = false;
    own.ftp = crate::ftp::Target { host: mark("own-host"), port: 21, user: mark("own-user"), password: mark("own-ftp"), dir: String::new(), outside_only: true };
    a.mounts.push(own);
    a.provider.config.issuer = format!("https://u:{}@login.example.com/realms/office", mark("issuer"));
    a.ldap.address = format!("ldaps://cn=x:{}@ldap.example.com", mark("ldap-address"));
    a.meaning.url = format!("https://k:{}@embeddings.example.com/v1", mark("embeddings-url"));
    a.mail.public_url = format!("https://u:{}@files.example.com", mark("mail-url"));
    a.mounts[1].nfs_source = format!("u:{}@nas.example.com:/volume1/files", mark("nfs"));
    a.mounts[3].s3.endpoint = format!("https://u:{}@s3.example.org", mark("s3-endpoint"));
    a.shares.push(crate::accounts::Share { id: mark("share"), owner: a.users[0].id.clone(), path: mark("shared-path"), to: crate::accounts::Receiver::Person { id: a.users[1].id.clone() }, writable: true, made: 0 });
    // A value or a name with a line end never starts a line of its own.
    a.ldap.filter = "(uid={name})\nFILEFLOP_LDAP_BASE=injected".into();
    a.sections[1].name = "Archive\nFILEFLOP_ADMIN_PASSWORD=injected".into();
    a.groups[1].name = "Design\n# FILEFLOP_X=injected".into();
    let outside = Outside { plain: vec![("FILEFLOP_PUBLIC_URL", format!("https://u:{}@files.example.com", mark("public-url"))), ("FILEFLOP_LOG_DAYS", "30".into())], secrets: vec![ADMIN_PASSWORD] };
    let s = settings();
    let check = |a: &Accounts, marks: &[&str]| {
        let (text, json) = (env_file(a, &s, &outside), json_file(a, &s, &outside));
        lines_are_clean(&text);
        assert!(!text.contains("injected\n") && !text.lines().any(|l| l.starts_with("FILEFLOP_LDAP_BASE=injected") || l.starts_with("FILEFLOP_ADMIN_PASSWORD")), "{text}");
        serde_json::from_str::<serde_json::Value>(&json).unwrap();
        for m in marks {
            assert!(!text.contains(m), "{m} is in the env file:\n{text}");
            assert!(!json.contains(m), "{m} is in the JSON file:\n{json}");
        }
        (text, json)
    };
    let marks = ["oidc", "ldap", "mail", "embeddings", "ftp", "s3", "smb", "hash", "subject", "email", "note", "keyhash", "keystart", "own-host", "own-user", "own-ftp", "issuer", "ldap-address", "embeddings-url", "mail-url", "nfs", "s3-endpoint", "share", "shared-path", "public-url"].map(mark);
    let marks: Vec<&str> = marks.iter().map(String::as_str).collect();
    let (text, json) = check(&a, &marks);
    // Each secret that is set is named, by its variable, as a file to give.
    for name in [OIDC_CLIENT_SECRET, LDAP_BIND_PASSWORD, MAIL_PASSWORD, EMBEDDINGS_KEY, ADMIN_PASSWORD] {
        assert!(text.contains(&format!("# {name}_FILE=<")), "{name}");
        assert!(json.contains(&format!("\"{name}\"")), "{name}");
    }
    assert!(text.contains("# FILEFLOP_LDAP_FILTER is left out"), "{text}");
    assert!(json.contains("\"riley\"") && !json.contains("Riley's FTP"), "a member's own storage is left out");

    // The same with the secrets from the environment too: then the file's own are kept aside in memory.
    let envm = |what: &str| format!("ENVMARK-{what}-W3x");
    let env_marks: Vec<String> = ["oidc", "ldap", "mail", "embeddings", "ftp"].iter().map(|w| envm(w)).collect();
    let env = Env::of(&[
        (OIDC_CLIENT_SECRET, &env_marks[0]),
        (LDAP_BIND_PASSWORD, &env_marks[1]),
        (MAIL_PASSWORD, &env_marks[2]),
        (EMBEDDINGS_KEY, &env_marks[3]),
        // (The same name as a mount of the panel: that one is set aside in memory, its password too.)
        ("FILEFLOP_MOUNT_1_NAME", "Old FTP"),
        ("FILEFLOP_MOUNT_1_KIND", "ftp"),
        ("FILEFLOP_MOUNT_1_FTP_HOST", "ftp2.example.com"),
        ("FILEFLOP_MOUNT_1_FTP_USER", "dan"),
        ("FILEFLOP_MOUNT_1_FTP_PASSWORD", &env_marks[4]),
    ]);
    a.ldap.filter = "(uid={name})".into();
    let applied = crate::env::apply(&mut a, &env);
    assert!(a.env.set.iter().any(|n| n == MAIL_PASSWORD), "{:?}", applied.lines);
    assert!(a.mounts.iter().any(|m| m.name == "Old FTP" && m.ftp.host == "ftp2.example.com"), "{:?}", applied.lines);
    let mut all = marks.clone();
    all.extend(env_marks.iter().map(String::as_str));
    let (text, _) = check(&a, &all);
    assert!(text.contains("# FILEFLOP_MOUNT_1_FTP_PASSWORD_FILE=<"), "the environment's mount keeps its number:\n{text}");
    store::TEST_ROOT.with(|r| *r.borrow_mut() = None);
}

#[test]
fn the_env_file_read_back_gives_the_same_settings() {
    let d = scratch("export-round");
    store::TEST_ROOT.with(|r| *r.borrow_mut() = Some(d.to_path_buf()));
    std::fs::create_dir_all(store::homes_dir()).unwrap();
    let a = everything(&d, |w| format!("given-{w}"));
    let text = env_file(&a, &settings(), &Outside::default());
    lines_are_clean(&text);
    // The secrets, given by hand as an operator would.
    let mut vars = pairs(&text);
    let asked = asked_secrets(&text);
    assert_eq!(asked.len(), 7, "{asked:?}");
    for name in &asked {
        vars.push((name.clone(), format!("by-hand-{}", name.len())));
    }
    let refs: Vec<(&str, &str)> = vars.iter().map(|(n, v)| (n.as_str(), v.as_str())).collect();
    let env = Env::of(&refs);

    // A new Fileflop with an admin and the groups (variables name groups; they are made in the panel).
    let mut b = Accounts::default();
    b.add_user("admin", "", Some("a long password"), Role::Admin, None, &store::homes_dir()).unwrap();
    group(&mut b, "Staff");
    group(&mut b, "Design");
    let applied = crate::env::apply(&mut b, &env);
    assert!(applied.lines.iter().all(|l| l.starts_with("fileflop: From the environment:")), "{:#?}\n{text}", applied.lines);
    crate::env::encrypt_own(&mut b, &env).unwrap();

    let (o, p) = (&a.provider, &b.provider);
    assert_eq!((p.enabled, &p.config.issuer, &p.config.client_id, p.create_accounts, &p.groups, p.groups_scope), (o.enabled, &o.config.issuer, &o.config.client_id, o.create_accounts, &o.groups, o.groups_scope));
    assert!(!p.config.client_secret.is_empty());
    let (x, y) = (&a.ldap, &b.ldap);
    assert_eq!((y.enabled, &y.address, y.starttls, &y.bind_dn, &y.base, &y.filter, &y.id_attribute, &y.name_attribute), (x.enabled, &x.address, x.starttls, &x.bind_dn, &x.base, &x.filter, &x.id_attribute, &x.name_attribute));
    assert_eq!(y.maintainer_group, x.maintainer_group);
    assert_eq!((&y.member_group, &y.admin_group, y.join_by_name, y.create_accounts, y.join_provider, &y.join_claim, &y.join_attribute), (&x.member_group, &x.admin_group, x.join_by_name, x.create_accounts, x.join_provider, &x.join_claim, &x.join_attribute));
    let (x, y) = (&a.mail, &b.mail);
    assert_eq!((y.enabled, &y.host, y.port, y.security, &y.user, &y.from_address, &y.from_name, &y.public_url), (x.enabled, &x.host, x.port, x.security, &x.user, &x.from_address, &x.from_name, &x.public_url));
    let (x, y) = (&a.meaning, &b.meaning);
    assert_eq!((y.enabled, &y.url, &y.model, &y.query_prefix, &y.text_prefix, y.encrypted, &y.ca_file), (x.enabled, &x.url, &x.model, &x.query_prefix, &x.text_prefix, x.encrypted, &x.ca_file));
    assert!(text.contains("FILEFLOP_EMBEDDINGS_CA_CERT=embeddings-ca.pem"), "{text}");
    assert_eq!((b.no_member_homes, b.members_add_storage, b.encrypt_own, b.home_quota_mb), (true, true, true, 20_000));
    assert!(text.contains("FILEFLOP_SIGN_IN_APPROVAL=1\n") && b.approval, "others may ask for access:\n{text}");
    assert_eq!(b.env.link_days, Some(14), "the days new links work");
    // (The environment's days stand over the control panel's.)
    assert!(env_file(&b, &ServerSettings::default(), &Outside::default()).contains("FILEFLOP_LINK_DAYS=14"));
    // The tab icon (plan 050): written, read back, and then it stands over the control panel's.
    assert!(text.contains("FILEFLOP_TAB_ICON=white\n"), "{text}");
    assert_eq!(b.env.tab_icon.as_deref(), Some("white"));
    assert!(env_file(&b, &ServerSettings::default(), &Outside::default()).contains("FILEFLOP_TAB_ICON=white"));
    // Addresses for files and folders (plan 052): off is written, read back, and stands over the control panel's.
    assert!(text.contains("FILEFLOP_ADDRESSES=0\n"), "{text}");
    assert_eq!(b.env.addresses, Some(false));
    assert!(env_file(&b, &ServerSettings::default(), &Outside::default()).contains("FILEFLOP_ADDRESSES=0"));
    assert_eq!(b.languages_now(), (vec!["en".to_string(), "de".to_string()], "de".to_string()));
    assert!(text.contains("FILEFLOP_LANGUAGES=en,de\n") && text.contains("FILEFLOP_LANGUAGE=de\n"), "{text}");

    let names = |acc: &Accounts, gs: &[SectionGroup]| gs.iter().map(|g| (acc.group(&g.id).unwrap().name.clone(), g.writable)).collect::<Vec<_>>();
    assert_eq!(b.sections.len(), 3);
    for s in &a.sections {
        let t = b.sections.iter().find(|t| t.name == s.name).unwrap_or_else(|| panic!("{} is there", s.name));
        assert_eq!((&t.folder, t.writable, t.everyone, t.encrypt, t.sealed, t.quota_mb), (&s.folder, s.writable, s.everyone, s.encrypt, s.sealed, s.quota_mb), "{}", s.name);
        assert_eq!(names(&b, &t.groups), names(&a, &s.groups), "{}", s.name);
    }
    assert_eq!(b.mounts.len(), 5);
    for m in &a.mounts {
        let n = b.mounts.iter().find(|n| n.name == m.name).unwrap_or_else(|| panic!("{} is there", m.name));
        assert_eq!((n.kind, n.writable, n.everyone, n.encrypt, n.sealed), (m.kind, m.writable, m.everyone, m.encrypt, m.sealed), "{}", m.name);
        assert_eq!(names(&b, &n.groups), names(&a, &m.groups), "{}", m.name);
        match m.kind {
            MountKind::Folder => assert_eq!(n.folder, m.folder),
            MountKind::Nfs => assert_eq!(n.nfs_source, m.nfs_source),
            MountKind::Ftp => assert_eq!((&n.ftp.host, n.ftp.port, &n.ftp.user, &n.ftp.dir, n.ftp.password.is_empty()), (&m.ftp.host, m.ftp.port, &m.ftp.user, &m.ftp.dir, false)),
            MountKind::S3 => assert_eq!((&n.s3.endpoint, &n.s3.region, &n.s3.bucket, &n.s3.prefix, &n.s3.access_key, n.s3.path_style, n.s3.secret_key.is_empty()), (&m.s3.endpoint, &m.s3.region, &m.s3.bucket, &m.s3.prefix, &m.s3.access_key, m.s3.path_style, false)),
            MountKind::Smb => assert_eq!((&n.smb.server, n.smb.port, &n.smb.share, &n.smb.dir, &n.smb.domain, &n.smb.user, n.smb.password.is_empty()), (&m.smb.server, m.smb.port, &m.smb.share, &m.smb.dir, &m.smb.domain, &m.smb.user, false)),
        }
    }
    let media = b.mounts.iter().find(|m| m.name == "Media").unwrap();
    assert_eq!((b.home_template.mount.as_str(), b.home_template.pattern.as_str()), (media.id.as_str(), "users/{name}"));

    // Read back once more, the file is the same, but every line now says where it comes from.
    let again = env_file(&b, &settings(), &Outside::default());
    assert_eq!(pairs(&again), pairs(&text));
    assert!(again.contains("── Sign-in through a directory (LDAP) (set by the environment) ──"), "{again}");
    assert!(again.contains("── Shared section 1: Team (set by the environment) ──"), "{again}");
    store::TEST_ROOT.with(|r| *r.borrow_mut() = None);
}

#[test]
fn the_json_file_is_in_a_fixed_order_with_a_version() {
    let d = scratch("export-json");
    store::TEST_ROOT.with(|r| *r.borrow_mut() = Some(d.to_path_buf()));
    std::fs::create_dir_all(store::homes_dir()).unwrap();
    let a = everything(&d, |w| format!("given-{w}"));
    let json = json_file(&a, &settings(), &Outside::default());
    assert_eq!(json, json_file(&a, &settings(), &Outside::default()), "the same settings, the same file");
    let v: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(v["version"], 1);
    let at = |key: &str| json.find(&format!("\n  \"{key}\"")).unwrap_or_else(|| panic!("{key}"));
    let order = ["version", "server", "languages", "features", "previews", "view_defaults", "sign_in", "mail", "search", "fields_on_files", "people_files", "encryption", "sections", "mounts", "groups", "users", "from_the_environment", "secrets_not_included"];
    assert!(order.windows(2).all(|w| at(w[0]) < at(w[1])), "{json}");
    assert_eq!(v["server"]["name"], "Example files");
    assert_eq!(v["server"]["own_picture"], true);
    assert_eq!(v["server"]["tab_icon"], "white");
    assert_eq!(v["languages"], serde_json::json!({ "available": ["en", "de"], "default": "de" }));
    assert_eq!(v["view_defaults"]["show_files_as"], "tiles");
    assert_eq!(v["view_defaults"]["side_list_hidden"], serde_json::json!(["Trash", "Scratchpad"]));
    assert_eq!(v["features"]["new_links_work_days"], 14);
    assert_eq!(v["features"]["addresses_for_files_and_folders"], false);
    assert_eq!(v["features"]["agents_work_inside_documents"], true);
    assert_eq!((&v["view_defaults"]["column_tags"], &v["view_defaults"]["column_created"], &v["view_defaults"]["sort_by"]), (&serde_json::json!(true), &serde_json::json!(false), &serde_json::json!("created")), "the newer columns too");
    for c in ["column_made_by", "column_changed_by", "column_ending"] {
        assert_eq!(v["view_defaults"][c], false, "{c}");
    }
    assert_eq!(v["groups"][0]["members"], serde_json::json!(["alice", "riley"]));
    assert_eq!(v["users"][1]["name"], "riley");
    assert_eq!((&v["users"][1]["approved"], &v["users"][1]["waiting_for_approval"]), (&serde_json::json!(true), &serde_json::json!(false)));
    assert_eq!(v["sign_in"]["others_may_ask_for_access"], true);
    assert_eq!(v["mounts"][3]["s3"]["bucket"], "docs");
    assert_eq!(v["search"]["by_meaning"]["ca_cert"], "embeddings-ca.pem");
    assert_eq!(v["people_files"]["new_users_files_in"], "Media/users/{name}");
    assert_eq!((v["people_files"]["quota_mb"].as_u64(), v["sections"][0]["quota_mb"].as_u64()), (Some(20_000), Some(50_000)));
    assert_eq!(v["secrets_not_included"].as_array().unwrap().len(), 7);
    store::TEST_ROOT.with(|r| *r.borrow_mut() = None);
}

/// Over HTTP, in the whole server of `tests.rs` (it takes the mail password from a made-up environment:
/// `mail_secret`): an admin gets each file, as a download that isn't kept; a member and nobody are refused;
/// the activity log says who took which file, with no value.
pub(crate) fn export_holds(port: u16, root: &Path, session: &str, member: &str, mail_secret: &str) {
    use crate::tests::ask;
    let me = [("Cookie", session)];
    let (status, head, body) = ask(port, "GET", "/api/export/env", &me, b"");
    assert_eq!(status, 200);
    let text = String::from_utf8(body).unwrap();
    assert!(head.contains("Content-Disposition: attachment; filename=\"fileflop-settings.env\""), "{head}");
    assert!(head.contains("Cache-Control: no-store") && head.contains("X-Content-Type-Options: nosniff") && head.contains("Content-Type: text/plain"), "{head}");
    lines_are_clean(&text);
    assert!(text.contains("FILEFLOP_MAIL_HOST=mail.example.com") && text.contains("# FILEFLOP_MAIL_PASSWORD_FILE=<"), "{text}");
    assert!(text.contains("# (set by the environment)\nFILEFLOP_MAIL_HOST=mail.example.com") && !text.contains("FILEFLOP_MAIL_PORT=0"), "{text}");
    let token = session.split_once('=').map(|(_, t)| t).unwrap_or(session);
    for not in [mail_secret, token, "a long test password", "a long member password"] {
        assert!(!text.contains(not), "{not}");
    }
    let (status, head, body) = ask(port, "GET", "/api/export/json", &me, b"");
    assert_eq!(status, 200);
    assert!(head.contains("filename=\"fileflop-settings.json\"") && head.contains("Cache-Control: no-store") && head.contains("application/json"), "{head}");
    let json = String::from_utf8(body).unwrap();
    for not in [mail_secret, token, "$argon2"] {
        assert!(!json.contains(not), "{not}");
    }
    let v: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert!(v["secrets_not_included"].as_array().unwrap().iter().any(|s| s == MAIL_PASSWORD));
    assert!(v["users"].as_array().unwrap().iter().any(|u| u["name"] == "riley"));
    // Nobody else.
    assert_eq!(ask(port, "GET", "/api/export/env", &[("Cookie", member)], b"").0, 403);
    assert_eq!(ask(port, "GET", "/api/export/json", &[("Cookie", member)], b"").0, 403);
    assert_eq!(ask(port, "GET", "/api/export/env", &[], b"").0, 401);
    // The log: who took which file, nothing of what is in it.
    let mut log = String::new();
    for f in std::fs::read_dir(root.join("data/log")).unwrap().flatten() {
        log.push_str(&std::fs::read_to_string(f.path()).unwrap_or_default());
    }
    let lines: Vec<&str> = log.lines().filter(|l| l.contains("Exported the settings")).collect();
    assert!(lines.iter().any(|l| l.contains("\"who\":\"admin\"") && l.contains("fileflop-settings.env")), "{lines:?}");
    assert!(lines.iter().any(|l| l.contains("fileflop-settings.json")), "{lines:?}");
    assert!(lines.iter().all(|l| !l.contains("mail.example.com")), "{lines:?}");
}
