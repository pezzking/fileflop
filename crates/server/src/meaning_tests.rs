//! Tests of search by meaning, with a made-up embedding server on this computer: it gives a text numbers by
//! the subjects in it, so texts about the same thing are close without sharing a word.

use super::*;
use crate::accounts::{Accounts, Role, Section};
use crate::store;
use crate::tests::{scratch, Scratch};
use fileflop_shared::api::AdminOp;
use serde_json::{json, Value};

const SECRET: &str = "embedding-key-Qx77";

/// Each subject, and words that are about it.
const SUBJECTS: [&[&str]; 4] = [&["boiler", "heating", "ketel", "warm"], &["soup", "lentils", "dinner"], &["cat", "pet", "poes"], &["invoice", "payment", "tax"]];

#[derive(Default)]
struct Heard {
    texts: Vec<String>,
    keys: Vec<String>,
    requests: usize,
    /// What it answers instead, when not 0.
    fails: u16,
    /// Texts longer than this are refused (0: none).
    longest: usize,
}

struct Embedder {
    url: String,
    heard: Arc<Mutex<Heard>>,
}

fn numbers(text: &str) -> Vec<f32> {
    let low = text.to_lowercase();
    let mut v: Vec<f32> = SUBJECTS.iter().map(|s| s.iter().filter(|w| low.contains(*w)).count() as f32).collect();
    v.push(0.3);
    v
}

fn embedder() -> Embedder {
    let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
    let url = format!("http://{}/v1", server.server_addr());
    let heard = Arc::new(Mutex::new(Heard::default()));
    let h = heard.clone();
    std::thread::spawn(move || {
        for mut req in server.incoming_requests() {
            let mut body = String::new();
            let _ = req.as_reader().read_to_string(&mut body);
            let v: Value = serde_json::from_str(&body).unwrap();
            let texts: Vec<String> = v["input"].as_array().unwrap().iter().map(|t| t.as_str().unwrap().to_string()).collect();
            let mut h = h.lock().unwrap();
            h.requests += 1;
            h.keys.push(req.headers().iter().find(|x| x.field.equiv("Authorization")).map(|x| x.value.to_string()).unwrap_or_default());
            let status = if req.url() != "/v1/embeddings" || v["model"] != "made-up" { 404 } else if h.fails != 0 { h.fails } else if h.longest > 0 && texts.iter().any(|t| t.len() > h.longest) { 413 } else { 200 };
            // (In an order of its own: the index says which is which. An error repeats the key and the text.)
            let answer = if status == 200 { json!({ "data": texts.iter().enumerate().rev().map(|(n, t)| json!({ "index": n, "embedding": numbers(t) })).collect::<Vec<_>>() }) } else { json!({ "error": format!("no: {SECRET} {body}") }) };
            if status == 200 {
                h.texts.extend(texts);
            }
            drop(h);
            let _ = req.respond(tiny_http::Response::from_string(answer.to_string()).with_status_code(status));
        }
    });
    Embedder { url, heard }
}

struct World {
    d: Scratch,
    app: App,
    alice: User,
    riley: User,
    e: Embedder,
}

impl Drop for World {
    fn drop(&mut self) {
        model::set_sealed_roots(crate::sealed::owner(), Vec::new());
        store::TEST_ROOT.with(|r| *r.borrow_mut() = None);
    }
}

fn world(tag: &str) -> World {
    let d = scratch(&format!("meaning-{tag}"));
    let root = d.canonicalize().unwrap();
    store::TEST_ROOT.with(|r| *r.borrow_mut() = Some(root.clone()));
    let e = embedder();
    let mut a = Accounts::default();
    let alice = a.add_user("alice", "Alice", None, Role::Admin, None, &store::homes_dir()).unwrap();
    let riley = a.add_user("riley", "Riley", None, Role::Member, None, &store::homes_dir()).unwrap();
    for (u, f, text) in [
        (&alice, "House/boiler.md", "# House\n\nThe boiler was looked at in March.\n"),
        (&alice, "House/ketel.txt", "De ketel maakt lawaai.\n"),
        (&alice, "Food/soup.txt", "Red lentils make a fine soup.\n"),
        (&alice, "Pets/cat.txt", "The cat sleeps.\n"),
        (&alice, "Money/tax.txt", "The tax is paid, the invoice too.\n"),
        (&alice, ".hidden/boiler.txt", "A boiler nobody should find.\n"),
        (&riley, "mine.txt", "riley's boiler\n"),
    ] {
        let p = u.home.join(f);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }
    std::fs::create_dir_all(root.join("vault")).unwrap();
    std::fs::write(root.join("vault/warm.txt"), "VAULTTEXT how warm the boiler is\n").unwrap();
    a.sections.push(Section { id: "vault".into(), name: "Vault".into(), folder: root.join("vault"), encrypt: false, sealed: false, writable: true, everyone: true, groups: Vec::new(), quota_mb: 0 });
    a.meaning = Settings { enabled: true, url: e.url.clone(), model: "made-up".into(), key: SECRET.into(), query_prefix: "query:".into(), text_prefix: "passage:".into(), encrypted: false, ..Default::default() };
    let app = App {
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
        search: crate::search::Search::new(&store::data_dir()),
        convert: Default::default(),
        keys: Default::default(),
    };
    let w = World { d, app, alice, riley, e };
    w.read();
    w
}

impl World {
    /// Reads all files for words, then sends what is new.
    fn read(&self) -> bool {
        self.app.search.jobs.everything();
        crate::search::catch_up(&self.app);
        catch_up(&self.app)
    }
    fn found(&self, u: &User, root: &str, q: &str) -> Vec<String> {
        files(&self.app, u, root, q, None).map_err(|a| a.status_code().0).unwrap().hits.into_iter().map(|h| h.entry.path.to_string_lossy().to_string()).collect()
    }
    fn requests(&self) -> usize {
        self.e.heard.lock().unwrap().requests
    }
    fn set(&self, f: impl FnOnce(&mut Settings)) {
        f(&mut self.app.accounts.lock().unwrap().meaning);
        self.app.search.meaning.changed();
    }
    fn settings(&self) -> MeaningSettings {
        view(&self.app.accounts.lock().unwrap().meaning).settings
    }
    fn dir(&self) -> PathBuf {
        store::index_dir().join("meaning")
    }
}

fn home(u: &User) -> String {
    format!("home-{}", u.id)
}

#[test]
fn addresses_are_taken_as_people_write_them() {
    for (u, want) in [
        ("http://embeddings:8080", "http://embeddings:8080/v1/embeddings"),
        ("http://embeddings:8080/", "http://embeddings:8080/v1/embeddings"),
        ("https://api.example.com/v1", "https://api.example.com/v1/embeddings"),
        (" https://api.example.com/v1/embeddings/ ", "https://api.example.com/v1/embeddings"),
        ("https://example.com/api/v1/", "https://example.com/api/v1/embeddings"),
    ] {
        assert_eq!(endpoint(u).as_deref(), Ok(want), "{u}");
    }
    for u in ["", "embeddings:8080", "ftp://example.com", "http://", "http://:80", "http://me:pw@example.com", "http://example.com/v1?key=1", "http://exa mple.com"] {
        assert!(endpoint(u).is_err(), "{u}");
    }
}

#[test]
fn a_kept_key_goes_only_to_the_address_it_was_given_for() {
    let old = Settings { url: "https://api.example.com/v1".into(), model: "m".into(), key: SECRET.into(), ..Default::default() };
    let typed = |url: &str, key: Option<&str>| merged(&old, MeaningSettings { url: url.into(), model: "m".into(), key: key.map(String::from), ..Default::default() }).key;
    assert_eq!(typed("https://api.example.com/v1/embeddings", None), SECRET, "the same address, written otherwise");
    assert_eq!(typed("https://other.example.com/v1", None), "");
    assert_eq!(typed("http://api.example.com/v1", None), "", "nor without TLS");
    assert_eq!(typed("nonsense", None), "");
    assert_eq!(typed("https://other.example.com/v1", Some("new")), "new");
    assert!(!format!("{old:?}").contains(SECRET));
    assert!(!serde_json::to_string(&view(&old)).unwrap().contains(SECRET) && view(&old).has_key);
}

#[test]
fn texts_are_cut_where_people_would() {
    assert!(cut("").is_empty() && cut(" \n\n ").is_empty());
    let text = format!("  {}\n\n{}", "één zin. ".repeat(80), "word ".repeat(400));
    let c = cut(&text);
    assert!(c.len() >= 3, "{c:?}");
    assert!(text[c[0].0..c[0].1].starts_with("één") && text[c[0].0..c[0].1].ends_with("zin."), "ends at the empty line");
    assert!(text[c[1].0..c[1].1].starts_with("word"));
    assert!(c.iter().all(|(a, b)| text[*a..*b].chars().count() <= PIECE));
    let whole: String = c.iter().map(|(a, b)| text[*a..*b].split_whitespace().collect::<String>()).collect();
    assert_eq!(whole, text.split_whitespace().collect::<String>(), "nothing left out");
    assert_eq!(cut(&"ü".repeat(2500)).len(), 3, "one long word");
    assert_eq!(cut(&"word ".repeat(100_000)).len(), MOST_PIECES);
}

#[test]
fn numbers_are_kept_small_and_come_back() {
    let mut p = Pieces::default();
    let v = of_length_one(vec![0.2, -0.9, 0.1]).unwrap();
    p.add((0, 5), &of_length_one(vec![1.0, 0.0, 0.0]).unwrap());
    p.add((5, 9), &v);
    let (near, n) = p.closest(&v).unwrap();
    assert!(n == 1 && (near - 1.0).abs() < 0.01, "{near}");
    assert_eq!(Pieces::from_bytes(&p.to_bytes()), Some(p.clone()));
    assert!(Pieces::from_bytes(&p.to_bytes()[1..]).is_none() && Pieces::from_bytes(b"").is_none());
    assert!(p.closest(&[1.0, 0.0]).is_none(), "another model's");
    assert!(of_length_one(vec![0.0, 0.0]).is_none() && of_length_one(vec![f32::NAN, 1.0]).is_none());
}

#[test]
fn files_are_found_by_what_they_are_about() {
    let w = world("files");
    let me = home(&w.alice);
    let f = w.found(&w.alice, &me, "heating");
    assert_eq!(f.iter().collect::<HashSet<_>>(), ["/House/boiler.md".to_string(), "/House/ketel.txt".to_string()].iter().collect(), "{f:?}");
    assert!(crate::search::inside(&w.app, &w.alice, &me, "heating").ok().unwrap().hits.is_empty(), "no word of it");
    let a = files(&w.app, &w.alice, &me, "dinner rating:0", None).ok().unwrap();
    assert!(a.meaning && a.ready && !a.away && a.hits[0].by_meaning);
    assert_eq!((a.hits[0].line, a.hits[0].text.as_str()), (1, "Red lentils make a fine soup."));
    // What was sent: the words before texts and questions, the key; nothing hidden.
    {
        let h = w.e.heard.lock().unwrap();
        assert!(h.texts.contains(&"passage: The cat sleeps.".to_string()) && h.texts.contains(&"query: heating".to_string()), "{:?}", h.texts);
        assert!(h.keys.iter().all(|k| *k == format!("Bearer {SECRET}")));
        assert!(!h.texts.iter().any(|t| t.contains("nobody should find")));
    }
    // Only one's own places, and only the folders asked about.
    assert_eq!(w.found(&w.riley, &home(&w.riley), "heating"), ["/mine.txt"]);
    assert_eq!(files(&w.app, &w.riley, &me, "heating", None).err().unwrap().status_code().0, 404);
    let only = [w.alice.home.canonicalize().unwrap().join("Food")];
    assert!(files(&w.app, &w.alice, &me, "heating", Some(&only)).ok().unwrap().hits.iter().all(|h| h.entry.path.starts_with("/Food")));
    // The same question isn't asked twice; nor is anything sent again that stayed the same, moved, or is read
    // anew ("Rebuild index", another start).
    let n = w.requests();
    w.found(&w.alice, &me, "heating");
    std::fs::rename(w.alice.home.join("House/ketel.txt"), w.alice.home.join("Food/ketel.txt")).unwrap();
    crate::search::admin(&w.app, &AdminOp::RebuildSearch).ok().unwrap();
    assert!(w.read());
    assert_eq!(w.requests(), n);
    assert!(w.found(&w.alice, &me, "heating").contains(&"/Food/ketel.txt".to_string()));
    *w.app.search.meaning.kept.lock().unwrap() = Kept::default();
    assert!(w.read() && w.requests() == n, "kept on the disk");
    // Changed: not shown until it was sent again. Gone: gone.
    std::fs::write(w.alice.home.join("Food/ketel.txt"), "Now about a cat and another pet.\n").unwrap();
    assert!(!w.found(&w.alice, &me, "heating").contains(&"/Food/ketel.txt".to_string()));
    std::fs::remove_file(w.alice.home.join("Pets/cat.txt")).unwrap();
    assert!(w.read());
    assert_eq!(w.found(&w.alice, &me, "poes"), ["/Food/ketel.txt"]);
    let i = crate::search::info(&w.app).meaning;
    assert!(i.on && i.files == 6 && i.waiting == 0 && i.trouble.is_empty(), "{i:?}");
    assert_eq!(std::fs::read_dir(w.dir()).unwrap().count(), 7, "one file a text and the list: nothing is left of texts that are gone");
    // Another model: made anew. Off: nothing is kept.
    w.set(|s| s.text_prefix = "text:".into());
    assert!(w.read());
    assert!(w.e.heard.lock().unwrap().texts.iter().any(|t| t.starts_with("text: ")));
    w.set(|s| s.enabled = false);
    assert!(w.read() && !w.dir().exists());
    let a = files(&w.app, &w.alice, &me, "heating", None).ok().unwrap();
    assert!(!a.meaning && a.hits.is_empty());
    // Full-text search off: this too.
    w.set(|s| s.enabled = true);
    assert!(w.read() && w.dir().exists());
    w.app.settings.lock().unwrap().search = false;
    assert!(w.read() && !w.dir().exists() && !on(&w.app));
    assert!(w.d.exists());
}

#[test]
fn what_is_encrypted_is_left_out_unless_an_admin_says_so() {
    let w = world("encrypted");
    assert_eq!(w.found(&w.alice, "vault", "heating"), ["/warm.txt"]);
    let said = || w.e.heard.lock().unwrap().texts.iter().filter(|t| t.contains("VAULTTEXT")).count();
    assert_eq!(said(), 1);
    // The section encrypts from now on: not found at once, and forgotten at the next round.
    let vault = w.app.accounts.lock().unwrap().sections[0].folder.clone();
    model::set_sealed_roots(crate::sealed::owner(), vec![(vault.clone(), true)]);
    assert!(w.found(&w.alice, "vault", "heating").is_empty());
    assert!(w.read());
    assert!(!w.app.search.meaning.kept.lock().unwrap().docs.keys().any(|k| matches!(k, What::File(p) if p.starts_with(&vault))));
    std::fs::write(vault.join("new.txt"), "VAULTTEXT more heating\n").unwrap();
    assert!(w.read());
    assert_eq!(said(), 1, "nothing of it is sent");
    assert_eq!(crate::search::info(&w.app).meaning.left_files, 2);
    w.set(|s| s.encrypted = true);
    assert!(w.read());
    assert_eq!((said(), w.found(&w.alice, "vault", "heating").len()), (3, 2));
}

#[test]
fn pads_are_found_in_their_words_and_by_meaning() {
    let w = world("pads");
    let pads = &w.app.pads;
    let plan = pads.create(&w.alice.id, "House", "first line\nthe boiler again\n").unwrap();
    pads.create(&w.alice.id, "Kitchen", "lentils").unwrap();
    pads.create(&w.alice.id, "Tax", "").unwrap();
    pads.create(&w.riley.id, "Riley's", "RILEYPAD boiler").unwrap();
    assert!(w.read());
    let a = super::pads(&w.app, &w.alice, "heating");
    assert!(a.meaning && a.hits.len() == 1 && a.hits[0].id == plan.id && a.hits[0].by_meaning, "{a:?}");
    assert!(w.e.heard.lock().unwrap().texts.contains(&"passage: House\nfirst line\nthe boiler again".to_string()), "with its title");
    assert_eq!(super::pads(&w.app, &w.riley, "heating").hits.len(), 1, "only riley's own");
    // With a server key pads are kept encrypted: left out, unless an admin says so.
    crate::sealed::set_keys_of(crate::sealed::owner(), crate::sealed::Keys::of(crate::sealed::Key::from_bytes([7; 32])));
    assert!(super::pads(&w.app, &w.alice, "heating").hits.is_empty());
    assert!(w.read());
    assert_eq!(crate::search::info(&w.app).meaning.left_pads, 4);
    w.set(|s| s.encrypted = true);
    assert!(w.read());
    assert_eq!(super::pads(&w.app, &w.alice, "heating").hits.len(), 1);
    assert!(std::fs::read_dir(w.dir()).unwrap().flatten().any(|f| crate::sealed::starts_sealed(&f.path())), "and the numbers are kept encrypted too");
}

#[test]
fn a_server_that_fails_is_said_without_its_words() {
    let w = world("fails");
    let me = home(&w.alice);
    let file = w.alice.home.join("Food/new.txt");
    for (n, (code, said)) in [(500, "failed (answer 500)"), (401, "refused the key"), (429, "too busy"), (404, "nothing at"), (400, "Check the model")].into_iter().enumerate() {
        w.e.heard.lock().unwrap().fails = code;
        std::fs::write(&file, format!("soup {n}")).unwrap();
        assert!(!w.read(), "{code}");
        let i = crate::search::info(&w.app).meaning;
        assert!(i.trouble.contains(said) && i.waiting == 1 && !i.trouble.contains(SECRET), "{code}: {}", i.trouble);
        let t = try_it(&w.app, w.settings()).unwrap_err();
        assert!(t.contains(said) && !t.contains(SECRET), "{t}");
    }
    // A question that goes unanswered: said, and not asked again at once. Words are found as before.
    w.e.heard.lock().unwrap().fails = 503;
    assert!(files(&w.app, &w.alice, &me, "dinner", None).ok().unwrap().away);
    let n = w.requests();
    assert!(files(&w.app, &w.alice, &me, "dinner", None).ok().unwrap().away && w.requests() == n);
    assert_eq!(crate::search::inside(&w.app, &w.alice, &me, "lentils").ok().unwrap().hits.len(), 1);
    // Back again.
    w.e.heard.lock().unwrap().fails = 0;
    w.app.search.meaning.changed();
    assert!(w.read() && crate::search::info(&w.app).meaning.trouble.is_empty());
    assert!(w.found(&w.alice, &me, "dinner").contains(&"/Food/new.txt".to_string()));
    let t = try_it(&w.app, w.settings()).unwrap();
    assert!(t.contains("/v1/embeddings") && t.contains("5 numbers"), "{t}");
    // Texts it finds too long: tried apart, then their first half; the others aren't held up.
    w.e.heard.lock().unwrap().longest = 600;
    std::fs::write(w.alice.home.join("Food/long.txt"), format!("soup {}", "and more ".repeat(105))).unwrap();
    std::fs::write(w.alice.home.join("Food/mixed.txt"), format!("{}\n\nshort soup", "x".repeat(990))).unwrap();
    assert!(w.read());
    let f = w.found(&w.alice, &me, "dinner");
    assert!(f.contains(&"/Food/long.txt".to_string()) && f.contains(&"/Food/mixed.txt".to_string()), "{f:?}");
}

// ───────────────────────── the CA certificate of the embedding server ─────────────────────────

/// A TLS embedding server of a private CA, on this computer; gives the CA's PEM and the address to put in the settings.
fn private_embedder() -> (String, String) {
    let (pem, server) = crate::ca::tests::made_up("localhost");
    let address = crate::ca::tests::serve_json(server, json!({ "data": [{ "index": 0, "embedding": [1.0, 0.0, 0.5] }] }).to_string());
    (pem, format!("{address}v1"))
}

fn typed(url: &str, ca_file: &str) -> MeaningSettings {
    MeaningSettings { enabled: true, url: url.into(), model: "made-up".into(), ca_file: ca_file.into(), ..Default::default() }
}

#[test]
fn a_private_ca_is_trusted_for_the_embedding_server_through_its_own_setting_or_the_sign_in_ones() {
    let w = world("ca");
    let (pem, url) = private_embedder();
    std::fs::write(store::data_dir().join("embeddings-ca.pem"), &pem).unwrap();
    std::fs::write(store::data_dir().join("other-ca.pem"), crate::ca::tests::made_up("localhost").0).unwrap();
    let sees = |ca: &str| try_it(&w.app, typed(&url, ca));
    // Refused without the CA, in plain words, and with another CA's certificate.
    assert!(sees("").unwrap_err().contains("isn't trusted"), "{:?}", sees(""));
    assert!(sees("other-ca.pem").unwrap_err().contains("isn't trusted"));
    // Its own setting.
    assert!(sees("embeddings-ca.pem").unwrap().starts_with("It works"), "{:?}", sees("embeddings-ca.pem"));
    // The sign-in settings, when it has none of its own: the provider's, and the directory's.
    w.app.accounts.lock().unwrap().provider.config.ca_file = "embeddings-ca.pem".into();
    assert!(sees("").unwrap().starts_with("It works"), "{:?}", sees(""));
    {
        let mut a = w.app.accounts.lock().unwrap();
        a.provider.config.ca_file = String::new();
        a.ldap.ca_file = "embeddings-ca.pem".into();
    }
    assert!(sees("").unwrap().starts_with("It works"));
    // Its own wins over the sign-in ones.
    assert!(sees("other-ca.pem").unwrap_err().contains("isn't trusted"));
    // A file that isn't there, isn't inside the data folder, or holds no certificate.
    assert!(sees("no-such-ca.pem").unwrap_err().contains("isn't there"));
    assert!(sees("/etc/hosts").unwrap_err().contains("inside Fileflop's data folder"));
    std::fs::write(store::data_dir().join("empty-ca.pem"), "nothing").unwrap();
    assert!(sees("empty-ca.pem").unwrap_err().contains("holds no certificate"));
    // Saved with an address and a CA that works: it is on; the page says which CAs it trusts.
    w.app.accounts.lock().unwrap().meaning = merged(&Settings::default(), typed(&url, "embeddings-ca.pem"));
    assert_eq!(view(&w.app.accounts.lock().unwrap().meaning).settings.ca_file, "embeddings-ca.pem");
    let info = w.app.search.meaning.info(&w.app);
    assert!(info.on && info.trust == "Trusts the public CAs and the CA certificate in embeddings-ca.pem.", "{info:?}");
    // From the sign-in settings: said so.
    w.app.accounts.lock().unwrap().meaning.ca_file = String::new();
    assert_eq!(w.app.search.meaning.info(&w.app).trust, "Trusts the public CAs and the CA certificate in embeddings-ca.pem (set for sign-in).");
}

#[test]
fn a_ca_file_that_cant_be_used_keeps_search_by_meaning_off_and_says_so() {
    let w = world("ca-off");
    assert!(w.app.search.meaning.info(&w.app).on);
    w.set(|s| s.ca_file = "no-such-ca.pem".into());
    let info = w.app.search.meaning.info(&w.app);
    assert!(!info.on && info.trouble.contains("isn't there"), "{info:?}");
    assert!(check(&w.app.accounts.lock().unwrap().meaning).unwrap_err().contains("isn't there"));
    // The same when it is the one set for sign-in that is wrong.
    w.set(|s| s.ca_file = String::new());
    assert!(w.app.search.meaning.info(&w.app).on);
    w.app.accounts.lock().unwrap().ldap.ca_file = "no-such-ca.pem".into();
    let info = w.app.search.meaning.info(&w.app);
    assert!(!info.on && info.trouble.contains("isn't there"), "{info:?}");
    assert!(info.trust.contains("no-such-ca.pem"));
}

#[test]
fn settings_kept_before_the_ca_certificate_still_load() {
    let old = r#"{"enabled":true,"url":"https://api.example.com/v1","model":"m","key":"","query_prefix":"","text_prefix":"","encrypted":false}"#;
    let s: Settings = serde_json::from_str(old).unwrap();
    assert!(s.enabled && s.ca_file.is_empty() && s.inherited_ca.is_empty());
    let back = serde_json::to_string(&s).unwrap();
    assert!(!back.contains("inherited_ca"), "what is taken from the sign-in settings is never kept");
}
