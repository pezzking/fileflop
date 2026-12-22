//! Checks of "Edit in …": addresses of the editors' files, their policy, the framing page, and saving, on the
//! whole server (with the stand-in editor of `crates/server/tests/editor/`).

use super::*;
use std::io::Write;
use crate::store::Meta;
use crate::tests::{ask, scratch};
use fileflop_shared::api::CHANGE_HEADER;

/// The stand-in editor's folder in the sources.
fn stand_in_files() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/editor/samplecraft")
}

#[test]
fn addresses_name_only_plain_files_of_known_editors() {
    let (e, rel) = editor_file("/editors/samplecraft/").unwrap();
    assert_eq!((e.folder, rel), ("samplecraft", PathBuf::from("index.html")));
    let (_, rel) = editor_file("/editors/samplecraft/models/a-b_c.onnx").unwrap();
    assert_eq!(rel, PathBuf::from("models/a-b_c.onnx"));
    for bad in [
        "/editors/samplecraft",
        "/editors/samplecraft/../config/accounts.json",
        "/editors/samplecraft/%2e%2e/config/accounts.json",
        "/editors/samplecraft/..%2fconfig",
        "/editors/samplecraft/.htaccess",
        "/editors/samplecraft//etc/passwd",
        "/editors/samplecraft/a\\b",
        "/editors/samplecraft/a%20b.js",
        "/editors/samplecraft/./index.html",
        "/editors/unknown/index.html",
        "/editors/../config/accounts.json",
        "/editor/samplecraft/index.html",
    ] {
        assert!(editor_file(bad).is_none(), "{bad}");
    }
}

#[test]
fn hashed_names_are_kept_long_and_the_rest_asked_again() {
    assert!(hashed("samplecraft-5a3c9e1f0b7d2468_bg.wasm"));
    assert!(hashed("samplecraft-5a3c9e1f0b7d2468.js"));
    assert!(!hashed("index.html"));
    assert!(!hashed("text-detection.onnx"));
    assert!(!hashed("app-12345.js"));
}

#[test]
fn the_policy_allows_exactly_the_scripts_of_the_page() {
    use base64::Engine;
    use sha2::Digest;
    let html = "<html><head><script type=\"module\">\nimport x from './a.js';\n</script><script src=\"./b.js\"></script></head><body><SCRIPT>go()</SCRIPT></body></html>";
    let want = |s: &str| format!("'sha256-{}'", base64::engine::general_purpose::STANDARD.encode(sha2::Sha256::digest(s.as_bytes())));
    assert_eq!(inline_scripts(html), vec![want("\nimport x from './a.js';\n"), want("go()")]);
    assert!(inline_scripts("<p>no scripts</p>").is_empty());
}

#[test]
fn the_framing_page_writes_nothing_as_markup() {
    for bad in ["innerHTML", "outerHTML", "insertAdjacentHTML", "document.write", "eval(", "new Function", "setAttribute('on", "srcdoc"] {
        assert!(!EDIT_JS.contains(bad), "{bad} in edit.js");
    }
    // No script or handler in the page itself, so its policy needs no 'unsafe-inline'.
    let lower = EDIT_HTML.to_ascii_lowercase();
    assert!(!lower.contains(" on") || !lower.split(" on").skip(1).any(|rest| rest.chars().take_while(|c| c.is_ascii_alphabetic()).count() > 2 && rest.contains("=\"")), "an inline handler in edit.html");
    assert!(!lower.contains("<script>") && lower.contains("<script src=\"/edit/edit.js\""));
    assert!(!lower.contains("style=\""), "no inline styles");
    assert!(!EDIT_POLICY.contains("unsafe") && EDIT_POLICY.contains("frame-ancestors 'none'"));
    // Messages only from the editor's own frame, on Fileflop's own address; sent only there.
    assert!(EDIT_JS.contains("e.source !== frame().contentWindow || e.origin !== ORIGIN"));
    assert!(EDIT_JS.contains("w.postMessage(message, ORIGIN, transfer || [])"));
    assert!(!EDIT_JS.contains("'*'"), "never posted to any address");
}

/// Plan 026: an editor is looked for in `<data>/editors` first, then in the image's folder; all its files come
/// from the one place; a folder without `index.html`, or a link to elsewhere, doesn't count.
#[test]
fn an_own_build_wins_over_the_image() {
    let d = scratch("editors-places");
    let (own, image) = (d.join("data/editors"), d.join("image"));
    crate::store::TEST_ROOT.with(|r| *r.borrow_mut() = Some(d.to_path_buf()));
    crate::store::TEST_IMAGE_EDITORS.with(|r| *r.borrow_mut() = Some(image.clone()));
    let e = all().find(|e| e.folder == "samplecraft").unwrap();
    assert!(home_of(e).is_none(), "in neither");
    std::fs::create_dir_all(image.join("samplecraft")).unwrap();
    std::fs::write(image.join("samplecraft/index.html"), b"IMAGE").unwrap();
    assert_eq!(home_of(e).map(|(f, b)| (f, b.ends_with("image/samplecraft"))), Some((EditorFrom::Image, true)));
    std::fs::create_dir_all(own.join("samplecraft")).unwrap();
    std::fs::write(own.join("samplecraft/app.js"), b"OWN").unwrap();
    assert_eq!(home_of(e).unwrap().0, EditorFrom::Image, "an own folder without index.html doesn't count");
    std::fs::write(own.join("samplecraft/index.html"), b"OWN").unwrap();
    let (from, base) = home_of(e).unwrap();
    assert_eq!(from, EditorFrom::Own);
    assert!(inside(&base, Path::new("app.js")).is_some() && inside(&base, Path::new("../../../image/samplecraft/index.html")).is_none());
    std::fs::remove_dir_all(own.join("samplecraft")).unwrap();
    std::os::unix::fs::symlink(image.join("samplecraft"), own.join("samplecraft")).unwrap();
    assert_eq!(home_of(e).unwrap().0, EditorFrom::Image, "a link in the own folder isn't an own build");
    assert!(infos(true).iter().any(|i| i.folder == "samplecraft" && i.found && i.from == EditorFrom::Image));
    crate::store::TEST_IMAGE_EDITORS.with(|r| *r.borrow_mut() = None);
    assert_eq!(home_of(e).map(|(f, _)| f), None, "no image folder: only the own one");
    crate::store::TEST_ROOT.with(|r| *r.borrow_mut() = None);
}

/// Plan 054: a .pptm is handed to DeckCraft as a .pptx of the same name, an .odp too after LibreOffice made
/// it one; without LibreOffice no editor opens an .odp, and the page isn't told DeckCraft takes it.
#[test]
fn slides_of_other_kinds_are_handed_to_deckcraft_as_pptx() {
    let d = scratch("editors-handed");
    crate::store::TEST_ROOT.with(|r| *r.borrow_mut() = Some(d.to_path_buf()));
    let image = d.join("image");
    crate::store::TEST_IMAGE_EDITORS.with(|r| *r.borrow_mut() = Some(image.clone()));
    std::fs::create_dir_all(image.join("deckcraft")).unwrap();
    std::fs::write(image.join("deckcraft/index.html"), b"DECK").unwrap();
    assert_eq!(handed_name("Talk.pptm"), "Talk.pptx");
    assert_eq!(handed_name("Old talk.ODP"), "Old talk.pptx");
    assert_eq!(handed_name("Talk.pptx"), "Talk.pptx");
    assert_eq!(handed_name("a.b.pptm"), "a.b.pptx");
    assert!(handed_note("Talk.pptm").contains("Macros") && handed_note("Talk.pptx").is_empty());
    assert!(handed_note("Talk.odp").contains(".pptx beside"));
    for lo in [true, false] {
        assert_eq!(for_name("Talk.pptm", lo).map(|e| e.folder), Some("deckcraft"), "{lo}");
        assert_eq!(for_name("Talk.pptx", lo).map(|e| e.folder), Some("deckcraft"), "{lo}");
    }
    assert_eq!(for_name("Talk.odp", true).map(|e| e.folder), Some("deckcraft"));
    assert!(for_name("Talk.odp", false).is_none(), "no LibreOffice: no editor for .odp");
    let deck = |lo: bool| infos(lo).into_iter().find(|i| i.folder == "deckcraft").unwrap().endings;
    assert!(deck(true).contains(&"odp".to_string()) && deck(true).contains(&"pptm".to_string()));
    assert!(!deck(false).contains(&"odp".to_string()) && deck(false).contains(&"pptm".to_string()));
    crate::store::TEST_IMAGE_EDITORS.with(|r| *r.borrow_mut() = None);
    crate::store::TEST_ROOT.with(|r| *r.borrow_mut() = None);
}

#[test]
fn the_editors_folder_is_fileflops_own() {
    crate::store::TEST_ROOT.with(|r| *r.borrow_mut() = Some(PathBuf::from("/nowhere")));
    assert!(crate::store::own_folders().contains(&PathBuf::from("/nowhere/data/editors")));
    crate::store::TEST_ROOT.with(|r| *r.borrow_mut() = None);
    let s = crate::search::Search::new(Path::new("/nowhere/data"));
    assert!(s.skips(Path::new("/nowhere/data/editors/samplecraft/index.html")), "the index never reads it");
}

#[test]
fn files_on_their_way_in_are_never_seen() {
    let d = scratch("editors-incoming");
    std::fs::write(d.join("plan.txt"), b"PLAN").unwrap();
    let incoming = d.join(format!("{}abc", model::SAVING_PREFIX));
    std::fs::write(&incoming, b"HALF").unwrap();
    assert_eq!(model::list_dir(&d, true).len(), 1, "not listed, hidden files shown or not");
    assert!(model::walk(&d, true, 100).iter().all(|e| !e.name.starts_with(model::SAVING_PREFIX)));
    assert!(crate::share::inside(&d, &incoming).is_none(), "not read through a request");
    assert!(ops::valid_name(&format!("{}x", model::SAVING_PREFIX)).is_err(), "nobody can take the name");
    let zip = d.join("out.zip");
    ops::zip_paths(&[d.to_path_buf()], &zip, &d).unwrap();
    let names: Vec<String> = {
        let mut z = zip::ZipArchive::new(std::fs::File::open(&zip).unwrap()).unwrap();
        (0..z.len()).map(|i| z.by_index(i).unwrap().name().unwrap().to_string()).collect()
    };
    assert!(names.iter().any(|n| n.ends_with("plan.txt")) && !names.iter().any(|n| n.contains(model::SAVING_PREFIX)), "{names:?}");
    std::fs::create_dir_all(d.join("to")).unwrap();
    let copy = ops::copy_into(&d.join("plan.txt"), &d.join("to"), &d).unwrap();
    assert!(copy.is_file());
    let copied = ops::copy_into(&d.join("to"), &d.join("to"), &d);
    drop(copied);
    let size = ops::folder_size(&d, std::time::Duration::from_secs(2), 1000);
    assert!(size.complete);
}

/// From `the_server_lets_in_only_who_signed_in`: the stand-in editor put in `<data>/editors`, its files
/// served and framed, the framing page, and saving: every way out refused, look-only places, the space limit,
/// two saves of one file, the activity log.
pub(crate) fn editing_holds(port: u16, root: &Path, home: &str, session: &str, member: &str) {
    let data = root.join("data");
    let editors = data.join("editors");
    let folder = editors.join("samplecraft");
    std::fs::create_dir_all(&folder).unwrap();
    for f in std::fs::read_dir(stand_in_files()).unwrap().flatten() {
        std::fs::copy(f.path(), folder.join(f.file_name())).unwrap();
    }
    let me = [("Cookie", session)];
    let text = |b: &[u8]| String::from_utf8_lossy(b).to_string();
    let header_of = |head: &str, name: &str| head.lines().find(|l| l.to_ascii_lowercase().starts_with(&format!("{}:", name.to_ascii_lowercase()))).map(|l| l.split_once(':').unwrap().1.trim().to_string()).unwrap_or_default();

    // The page hears which editors there are: the table's, and the stand-in now that it is there.
    let state: fileflop_shared::api::State = serde_json::from_slice(&ask(port, "GET", "/api/state", &me, b"").2).unwrap();
    // (The table's editors are named by where they stand in it: the tests name only the stand-in.)
    let (first, second) = (crate::editor_names::EDITORS[0].folder, crate::editor_names::EDITORS[1].folder);
    let found: Vec<(&str, bool)> = state.editors.iter().map(|e| (e.folder.as_str(), e.found)).collect();
    assert!(found.contains(&("samplecraft", true)) && found.contains(&(first, false)), "{found:?}");
    let before: fileflop_shared::api::State = serde_json::from_slice(&ask(port, "GET", "/api/state", &[], b"").2).unwrap();
    assert!(before.editors.is_empty(), "nothing before signing in");

    // Its files: only for someone signed in; framed only by Fileflop; WebAssembly as such; the page's script by
    // its hash; requests only to its own folder.
    assert_eq!(ask(port, "GET", "/editors/samplecraft/", &[], b"").0, 401);
    let (status, head, body) = ask(port, "GET", "/editors/samplecraft/", &me, b"");
    assert_eq!(status, 200, "{}", text(&body));
    assert!(text(&body).contains("samplecraft-5a3c9e1f0b7d2468.js"));
    let policy = header_of(&head, "Content-Security-Policy");
    let html = std::fs::read_to_string(folder.join("index.html")).unwrap();
    for want in ["frame-ancestors 'self'", "connect-src localhost/editors/samplecraft/", "'wasm-unsafe-eval'", "frame-src 'none'", "worker-src localhost/editors/samplecraft/", &inline_scripts(&html)[0]] {
        assert!(policy.contains(want), "{want} in {policy}");
    }
    assert!(!policy.contains("'unsafe-eval'") && !policy.contains("connect-src 'self'"), "{policy}");
    assert_eq!(header_of(&head, "X-Frame-Options"), "SAMEORIGIN");
    assert_eq!(header_of(&head, "X-Content-Type-Options"), "nosniff");
    assert_eq!(header_of(&head, "Cache-Control"), "no-cache");
    let (status, head, body) = ask(port, "GET", "/editors/samplecraft/samplecraft-5a3c9e1f0b7d2468_bg.wasm", &me, b"");
    assert_eq!((status, body.as_slice()), (200, &b"\0asm\x01\0\0\0"[..]));
    assert_eq!(header_of(&head, "Content-Type"), "application/wasm");
    assert!(header_of(&head, "Cache-Control").contains("immutable"));
    let tag = header_of(&head, "ETag");
    assert_eq!(ask(port, "GET", "/editors/samplecraft/samplecraft-5a3c9e1f0b7d2468_bg.wasm", &[("Cookie", session), ("If-None-Match", &tag)], b"").0, 304);
    let (_, head, _) = ask(port, "GET", "/editors/samplecraft/samplecraft-5a3c9e1f0b7d2468.js", &me, b"");
    assert!(header_of(&head, "Content-Type").starts_with("text/javascript"));
    // A packed copy beside a file, when the browser takes it.
    std::fs::write(folder.join("samplecraft-worker-9d1e7c3b5a2f4680.js.gz"), b"PACKED").unwrap();
    let (_, head, body) = ask(port, "GET", "/editors/samplecraft/samplecraft-worker-9d1e7c3b5a2f4680.js", &[("Cookie", session), ("Accept-Encoding", "gzip, deflate")], b"");
    assert_eq!((header_of(&head, "Content-Encoding").as_str(), body.as_slice()), ("gzip", &b"PACKED"[..]));
    let (_, head, _) = ask(port, "GET", "/editors/samplecraft/samplecraft-worker-9d1e7c3b5a2f4680.js", &me, b"");
    assert!(header_of(&head, "Content-Encoding").is_empty());

    // Nothing else, however asked: names outside its folder, escapes, hidden names, links leading out, an
    // editor that isn't there, a folder of an editor that is a link to elsewhere, a folder instead of a file.
    std::fs::write(data.join("outside.txt"), b"OUTSIDE").unwrap();
    std::fs::write(folder.join(".hidden"), b"HIDDEN").unwrap();
    std::os::unix::fs::symlink(data.join("outside.txt"), folder.join("out.txt")).unwrap();
    std::os::unix::fs::symlink(&folder, editors.join(first)).unwrap();
    std::fs::create_dir_all(folder.join("sub")).unwrap();
    let (linked, linked_index, missing) = (format!("/editors/{first}/"), format!("/editors/{first}/index.html"), format!("/editors/{second}/"));
    for bad in [
        "/editors/samplecraft/../../outside.txt",
        "/editors/samplecraft/%2e%2e/%2e%2e/outside.txt",
        "/editors/samplecraft/..%2F..%2Foutside.txt",
        "/editors/samplecraft/.hidden",
        "/editors/samplecraft/out.txt",
        "/editors/samplecraft/sub",
        "/editors/samplecraft/sub/",
        linked.as_str(),
        linked_index.as_str(),
        missing.as_str(),
        "/editors/nothing/index.html",
        "/editors/samplecraft/index.html/..",
    ] {
        let (status, _, body) = ask(port, "GET", bad, &me, b"");
        assert_eq!(status, 404, "{bad}: {}", text(&body));
        assert!(!text(&body).contains("OUTSIDE") && !text(&body).contains("HIDDEN"), "{bad}");
    }
    let state: fileflop_shared::api::State = serde_json::from_slice(&ask(port, "GET", "/api/state", &me, b"").2).unwrap();
    assert!(state.editors.iter().any(|e| e.folder == first && !e.found), "a link to another folder isn't an editor");
    std::fs::remove_file(editors.join(first)).unwrap();
    assert_eq!(ask(port, "POST", "/editors/samplecraft/index.html", &[("Cookie", session), (CHANGE_HEADER, "1")], b"").0, 405);

    // The main page still can't be framed by anyone; the framing page neither, and it runs only its own script.
    let (_, head, _) = ask(port, "GET", "/", &me, b"");
    assert_eq!(header_of(&head, "X-Frame-Options"), "DENY");
    let (status, head, body) = ask(port, "GET", "/edit?root=x&path=/a.txt", &[], b"");
    assert_eq!(status, 200);
    assert!(text(&body).contains("\"/edit/edit.js?v=") && text(&body).contains("\"/edit/edit.css?v="), "named with their version");
    assert_eq!(header_of(&head, "X-Frame-Options"), "DENY");
    assert_eq!(header_of(&head, "Content-Security-Policy"), EDIT_POLICY);
    let (status, head, body) = ask(port, "GET", "/edit/theme.css", &me, b"");
    assert_eq!(status, 200);
    assert!(header_of(&head, "Content-Type").starts_with("text/css") && text(&body).contains("--bg:#"));
    assert_eq!(header_of(&head, "Cache-Control"), "no-store");
    assert_eq!(ask(port, "GET", "/edit/edit.js", &[], b"").0, 200);

    // What to open.
    let with = [("Cookie", session), (CHANGE_HEADER, "edit-page")];
    let up = |name: &str, body: &[u8]| ask(port, "POST", &format!("/api/upload?root={home}&dir=/&name={name}"), &with, body).0;
    assert_eq!(up("Notes.txt", b"first words"), 200);
    assert_eq!(up("Other.txt", b"another file"), 200);
    assert_eq!(up("Report.docx", b"PK"), 200);
    let info = |cookie: &str, root: &str, path: &str| {
        let (status, _, body) = ask(port, "GET", &format!("/api/edit?root={root}&path={path}"), &[("Cookie", cookie)], b"");
        (status, serde_json::from_slice::<serde_json::Value>(&body).unwrap_or(serde_json::Value::String(text(&body))))
    };
    let (status, i) = info(session, home, "/Notes.txt");
    assert_eq!(status, 200, "{i}");
    assert_eq!((i["editor"].as_str(), i["prefix"].as_str(), i["may_save"].as_bool(), i["path"].as_str(), i["dir"].as_str()), (Some("samplecraft"), Some("samplecraft"), Some(true), Some("/Notes.txt"), Some("/")));
    let stamp = i["stamp"].as_str().unwrap().to_string();
    let (status, i) = info(session, home, "/Report.docx");
    assert!(status == 404 && i.as_str().unwrap().contains("No editor for .docx files"), "{i}");
    for bad in ["/../../outside.txt", "..%2F..%2Foutside.txt", "/.fileflop/meta.json", "/"] {
        assert_ne!(info(session, home, bad).0, 200, "{bad}");
    }
    assert_eq!(info(member, home, "/Notes.txt").0, 404, "not riley's place");
    assert_eq!(ask(port, "GET", &format!("/api/edit?root={home}&path=/Notes.txt"), &[], b"").0, 401);
    assert_eq!(info(session, "collection:x", "/Notes.txt").0, 400);

    // Saving over the file: written beside it and renamed, nothing left over.
    let save = |headers: &[(&str, &str)], query: &str, body: &[u8]| ask(port, "POST", &format!("/api/edit/save?editor=samplecraft&{query}"), headers, body);
    let notes = data.join("homes").join(home.trim_start_matches("home-")).join("Notes.txt");
    let notes = if notes.exists() { notes } else { find_file(&data.join("homes"), "Notes.txt") };
    let dir = notes.parent().unwrap().to_path_buf();
    assert_eq!(save(&me, &format!("root={home}&dir=/&name=Notes.txt&how=save&stamp={stamp}"), b"x").0, 403, "a change needs the header");
    let (status, _, body) = save(&with, &format!("root={home}&dir=/&name=Notes.txt&how=save&stamp={stamp}"), b"second words, a secret-ish word: zebra");
    assert_eq!(status, 200, "{}", text(&body));
    let saved: serde_json::Value = serde_json::from_slice(&body).unwrap();
    let stamp2 = saved["stamp"].as_str().unwrap().to_string();
    assert_ne!(stamp2, stamp);
    assert_eq!(std::fs::read(&notes).unwrap(), b"second words, a secret-ish word: zebra");
    let leftovers = |d: &Path| std::fs::read_dir(d).unwrap().flatten().filter(|f| f.file_name().to_string_lossy().starts_with(model::SAVING_PREFIX)).count();
    assert_eq!(leftovers(&dir), 0);
    // A second tab, with the old version: refused, and asked about.
    let (status, _, body) = save(&with, &format!("root={home}&dir=/&name=Notes.txt&how=save&stamp={stamp}"), b"from the other tab");
    assert_eq!(status, 409);
    assert!(text(&body).contains("\"conflict\":\"changed\""), "{}", text(&body));
    assert_eq!(std::fs::read(&notes).unwrap(), b"second words, a secret-ish word: zebra", "not changed");
    assert_eq!(leftovers(&dir), 0, "the refused save left nothing");
    // "Keep mine": what was there goes to the trash as a copy; the file stays with its notes.
    let trash_before = Meta::load(&dir).trash.len();
    assert_eq!(save(&with, &format!("root={home}&dir=/&name=Notes.txt&how=overwrite"), b"mine").0, 200);
    assert_eq!(std::fs::read(&notes).unwrap(), b"mine");
    let meta = Meta::load(&dir);
    assert_eq!(meta.trash.len(), trash_before + 1);
    assert_eq!(std::fs::read(ops::trash_path(&dir, meta.trash.last().unwrap())).unwrap(), b"second words, a secret-ish word: zebra");
    // "Save mine as a copy", Save As to a new name, to a name that exists, replacing it.
    let (status, _, body) = save(&with, &format!("root={home}&dir=/&name=Notes.txt&how=copy"), b"copy");
    assert_eq!(status, 200);
    assert!(text(&body).contains("Notes (2).txt") && dir.join("Notes (2).txt").is_file());
    assert_eq!(save(&with, &format!("root={home}&dir=/&name=Fresh.txt&how=new"), b"fresh").0, 200);
    assert_eq!(std::fs::read(dir.join("Fresh.txt")).unwrap(), b"fresh");
    let (status, _, body) = save(&with, &format!("root={home}&dir=/&name=Other.txt&how=new"), b"over");
    assert!(status == 409 && text(&body).contains("\"conflict\":\"exists\""));
    assert_eq!(std::fs::read(dir.join("Other.txt")).unwrap(), b"another file");
    assert_eq!(save(&with, &format!("root={home}&dir=/&name=Other.txt&how=replace"), b"over").0, 200);
    assert_eq!(std::fs::read(dir.join("Other.txt")).unwrap(), b"over");
    assert!(Meta::load(&dir).trash.iter().any(|t| t.name == "Other.txt"), "the old one is in the trash");
    // A file that went away meanwhile.
    let (status, _, body) = save(&with, &format!("root={home}&dir=/&name=Gone.txt&how=save&stamp=1-2-3"), b"x");
    assert!(status == 409 && text(&body).contains("\"conflict\":\"gone\""));
    assert!(!dir.join("Gone.txt").exists());
    assert_eq!(leftovers(&dir), 0);

    // Every way out of the place, refused; nothing written outside.
    std::os::unix::fs::symlink(data.join("outside.txt"), dir.join("link.txt")).unwrap();
    std::os::unix::fs::symlink(&data, dir.join("up")).unwrap();
    std::os::unix::fs::symlink(&editors, dir.join("tools")).unwrap();
    for (query, why) in [
        (format!("root={home}&dir=/&name=../outside.txt&how=overwrite"), "a name with a slash"),
        (format!("root={home}&dir=/&name=..&how=overwrite"), "a name of dots"),
        (format!("root={home}&dir=/&name=.fileflop&how=new"), "Fileflop's folder"),
        (format!("root={home}&dir=/&name={}x&how=new", model::SAVING_PREFIX), "a name on its way in"),
        (format!("root={home}&dir=/&name=link.txt&how=overwrite"), "a link leading out"),
        (format!("root={home}&dir=/up&name=outside.txt&how=overwrite"), "a folder link leading out"),
        (format!("root={home}&dir=/tools/samplecraft&name=index.html&how=overwrite"), "a link to the editors"),
        (format!("root={home}&dir=/.fileflop&name=meta.json&how=overwrite"), "Fileflop's own folder"),
        (format!("root={home}&dir=/../..&name=outside.txt&how=new"), "above the place"),
        (format!("root={home}&dir=/&name=Notes.txt&how=delete"), "a kind of save that isn't one"),
        ("root=someone-else&dir=/&name=x.txt&how=new".to_string(), "another place"),
    ] {
        let (status, _, body) = save(&with, &query, b"EVIL");
        // ("above the place" lands in the place itself: that one may be written, as a new file there.)
        if why == "above the place" {
            assert_eq!(status, 200, "{why}");
            assert!(dir.join("outside.txt").is_file());
            continue;
        }
        assert!(status == 400 || status == 403 || status == 404, "{why}: {status} {}", text(&body));
    }
    assert_eq!(std::fs::read(data.join("outside.txt")).unwrap(), b"OUTSIDE");
    assert_ne!(std::fs::read(folder.join("index.html")).unwrap(), b"EVIL");
    assert!(std::fs::read_dir(&editors).unwrap().flatten().all(|f| f.file_name() == "samplecraft"));
    assert_eq!(save(&[("Cookie", member), (CHANGE_HEADER, "riley-page")], &format!("root={home}&dir=/&name=x.txt&how=new"), b"x").0, 404, "riley, in someone else's place");
    assert_eq!(save(&[(CHANGE_HEADER, "1")], &format!("root={home}&dir=/&name=x.txt&how=new"), b"x").0, 401);
    // A body bigger than any save: refused before it is read.
    {
        use std::io::{Read, Write};
        let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        s.write_all(format!("POST /api/edit/save?editor=samplecraft&root={home}&dir=/&name=Big.txt&how=new HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\nCookie: {session}\r\n{CHANGE_HEADER}: edit-page\r\nContent-Length: 2000000000\r\n\r\n").as_bytes()).unwrap();
        let mut answer = Vec::new();
        let _ = s.read_to_end(&mut answer);
        assert!(text(&answer).starts_with("HTTP/1.1 413"), "{}", text(&answer));
        assert!(!dir.join("Big.txt").exists() && leftovers(&dir) == 0);
    }

    // A look-only place: opened, never written; a copy goes to the person's own "Edited copies".
    let admin = [("Cookie", session), (CHANGE_HEADER, "admin-page"), ("Content-Type", "application/json")];
    let shelf = root.join("editors-look-only");
    std::fs::create_dir_all(&shelf).unwrap();
    std::fs::write(shelf.join("Rules.txt"), b"the rules").unwrap();
    let add = format!(r#"{{"AddSection":{{"name":"Shelf","folder":"{}","writable":false,"everyone":true,"groups":[]}}}}"#, shelf.display());
    assert_eq!(ask(port, "POST", "/api/admin", &admin, add.as_bytes()).0, 200);
    let view: fileflop_shared::api::AdminView = serde_json::from_slice(&ask(port, "GET", "/api/admin", &me, b"").2).unwrap();
    let sid = view.sections.iter().find(|s| s.name == "Shelf").unwrap().id.clone();
    let riley_id = view.users.iter().find(|u| u.name == "riley").unwrap().id.clone();
    let riley = [("Cookie", member), (CHANGE_HEADER, "riley-page")];
    let (status, i) = info(member, &sid, "/Rules.txt");
    assert_eq!(status, 200, "{i}");
    assert_eq!(i["may_save"].as_bool(), Some(false));
    assert!(i["copies"].as_str().unwrap().contains("Edited copies"));
    let rules_stamp = i["stamp"].as_str().unwrap().to_string();
    let (status, _, body) = save(&riley, &format!("root={sid}&dir=/&name=Rules.txt&how=save&stamp={rules_stamp}"), b"changed rules");
    assert!(status == 403 && text(&body).contains("look here"), "{status} {}", text(&body));
    for how in ["overwrite", "new", "replace", "copy"] {
        assert_eq!(save(&riley, &format!("root={sid}&dir=/&name=Rules.txt&how={how}"), b"changed rules").0, 403, "{how}");
    }
    assert_eq!(std::fs::read(shelf.join("Rules.txt")).unwrap(), b"the rules");
    assert_eq!(std::fs::read_dir(&shelf).unwrap().count(), 1, "nothing beside it either");
    let (status, _, body) = save(&riley, &format!("root={sid}&dir=/&name=Rules.txt&how=keep"), b"my rules");
    assert_eq!(status, 200, "{}", text(&body));
    let kept: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!((kept["root"].as_str(), kept["path"].as_str()), (Some(format!("home-{riley_id}").as_str()), Some("/Edited copies/Rules.txt")));
    // Without the right to upload, nothing at all; with a space limit, only what fits.
    let set = |rights: &str| ask(port, "POST", "/api/admin", &admin, format!(r#"{{"SetRights":{{"id":"{riley_id}","group":false,"rights":{rights}}}}}"#).as_bytes()).0;
    assert_eq!(set(r#"{"upload":false}"#), 200);
    let (status, i) = info(member, &sid, "/Rules.txt");
    assert!(status == 200 && i["may_save"] == false && i["copies"].is_null() && i["why"].as_str().unwrap().contains("may not upload"), "{i}");
    let (status, _, body) = save(&riley, &format!("root={sid}&dir=/&name=Rules.txt&how=keep"), b"again");
    assert!(status == 403 && text(&body).contains("may not upload"));
    assert_eq!(set(r#"{"space_mb":1}"#), 200);
    let (status, _, body) = save(&riley, &format!("root={sid}&dir=/&name=Big.txt&how=keep"), &vec![b'x'; 1_500_000]);
    assert!(status == 403 && text(&body).contains("doesn't fit"), "{status} {}", text(&body));
    assert_eq!(save(&riley, &format!("root={sid}&dir=/&name=Small.txt&how=keep"), b"small").0, 200);
    assert_eq!(set("{}"), 200);
    assert_eq!(ask(port, "POST", "/api/admin", &admin, format!(r#"{{"RemovePlace":{{"id":"{sid}","section":true}}}}"#).as_bytes()).0, 200);

    // The editors' folder can't become a shared section or a mount, nor can the data folder holding it.
    for f in [editors.clone(), folder.clone(), data.clone()] {
        let add = format!(r#"{{"AddSection":{{"name":"Tools","folder":"{}","writable":true,"everyone":true,"groups":[]}}}}"#, f.display());
        assert_eq!(ask(port, "POST", "/api/admin", &admin, add.as_bytes()).0, 400, "{}", f.display());
        let n = fileflop_shared::api::NewMount { name: "Tools".into(), kind: fileflop_shared::api::MountKind::Folder, folder: f.display().to_string(), nfs_source: String::new(), ftp_host: String::new(), ftp_port: String::new(), ftp_user: String::new(), ftp_password: String::new(), ftp_dir: String::new(), s3: Default::default(), smb: Default::default(), encrypt: false, writable: true, everyone: true, for_groups: false, groups: Vec::new() };
        let op = serde_json::to_string(&fileflop_shared::api::AdminOp::AddMount(n)).unwrap();
        assert_eq!(ask(port, "POST", "/api/admin", &admin, op.as_bytes()).0, 400, "{}", f.display());
    }
    // A folder upload can't make its way there either (its folders are checked to stay in the place).
    std::os::unix::fs::symlink(&editors, dir.join("tools2")).unwrap();
    let (status, _, _) = ask(port, "POST", &format!("/api/upload?root={home}&dir=/&name=x.js&sub=tools2/samplecraft"), &with, b"EVIL");
    assert_ne!(status, 200);
    let (status, _, _) = ask(port, "POST", &format!("/api/upload?root={home}&dir=/tools2/samplecraft&name=x.js"), &with, b"EVIL");
    assert_ne!(status, 200);
    let op = |op: &str| ask(port, "POST", "/api/op", &[("Cookie", session), (CHANGE_HEADER, "edit-page"), ("Content-Type", "application/json")], format!(r#"{{"root":"{home}","op":{op}}}"#).as_bytes()).0;
    assert_ne!(op(r#"{"Copy":{"paths":["/Fresh.txt"],"target":"/tools2/samplecraft"}}"#), 200);
    assert_ne!(op(r#"{"Move":{"paths":["/Fresh.txt"],"target":"/tools2"}}"#), 200);
    assert!(!folder.join("x.js").exists() && !folder.join("Fresh.txt").exists() && !editors.join("Fresh.txt").exists());
    // Nor is anything there listed, read, zipped or put in a collection through that link.
    let get = |path: &str| ask(port, "GET", path, &me, b"");
    assert_ne!(get(&format!("/api/list?root={home}&path=/tools2/samplecraft")).0, 200);
    assert_ne!(get(&format!("/api/file?root={home}&path=/tools2/samplecraft/index.html&mode=raw")).0, 200);
    assert_ne!(get(&format!("/api/file?root={home}&path=/tools2&mode=download")).0, 200);
    let (status, _, body) = get(&format!("/api/list?root={home}&path=/"));
    assert!(status == 200 && !text(&body).contains("samplecraft"), "{}", text(&body));
    assert_ne!(op(r#"{"Zip":{"paths":["/tools2"],"name":"tools.zip"}}"#), 200);
    assert!(!dir.join("tools.zip").exists());
    let make = format!(r#"{{"Make":{{"name":"Tools","things":[{{"root":"{home}","path":"/tools2/samplecraft/index.html"}},{{"root":"{home}","path":"/tools2"}}]}}}}"#);
    let (status, _, body) = ask(port, "POST", "/api/collection", &[("Cookie", session), (CHANGE_HEADER, "edit-page"), ("Content-Type", "application/json")], make.as_bytes());
    if status == 200 {
        let id = serde_json::from_slice::<serde_json::Value>(&body).unwrap()["id"].as_str().unwrap().to_string();
        let (_, _, shown) = get(&format!("/api/collection?id={id}"));
        assert!(!text(&shown).contains("index.html") && !text(&shown).contains("samplecraft"), "{}", text(&shown));
        let (status, _, _) = get(&format!("/api/file?root=collection:{id}&path=/index.html&mode=raw"));
        assert_ne!(status, 200);
        let remove = format!(r#"{{"Remove":{{"id":"{id}"}}}}"#);
        ask(port, "POST", "/api/collection", &[("Cookie", session), (CHANGE_HEADER, "edit-page"), ("Content-Type", "application/json")], remove.as_bytes());
    }
    for f in ["link.txt", "up", "tools", "tools2"] {
        std::fs::remove_file(dir.join(f)).unwrap();
    }

    // The activity log: each save, by whom and where, in which editor; never what was in the file.
    let log: String = std::fs::read_dir(data.join("log")).unwrap().flatten().filter(|f| f.file_name().to_string_lossy().ends_with(".jsonl")).map(|f| std::fs::read_to_string(f.path()).unwrap()).collect();
    assert!(log.contains("saved in Samplecraft") && log.contains("/Notes.txt") && log.contains("/Edited copies/Rules.txt"), "{log}");
    assert!(!log.contains("zebra") && !log.contains("my rules"), "no contents in the log");

    the_image_editors_and_the_switch_hold(port, root, session);
}

/// Plan 026: the editors that come with the image (FILEFLOP_EDITORS, set by the whole-server test), an
/// admin's own build winning over them, a program there only packed, and the Features switch.
fn the_image_editors_and_the_switch_hold(port: u16, root: &Path, session: &str) {
    let me = [("Cookie", session)];
    let header_of = |head: &str, name: &str| head.lines().find(|l| l.to_ascii_lowercase().starts_with(&format!("{}:", name.to_ascii_lowercase()))).map(|l| l.split_once(':').unwrap().1.trim().to_string()).unwrap_or_default();
    let from = || -> fileflop_shared::api::EditorFrom {
        let state: fileflop_shared::api::State = serde_json::from_slice(&ask(port, "GET", "/api/state", &me, b"").2).unwrap();
        state.editors.iter().find(|e| e.folder == "samplecraft").map(|e| e.from).unwrap_or_default()
    };
    let own = root.join("data/editors/samplecraft");
    let image = store::image_editors_dir().expect("the whole-server test names an image folder").join("samplecraft");
    std::fs::create_dir_all(&image).unwrap();
    for f in std::fs::read_dir(stand_in_files()).unwrap().flatten() {
        std::fs::copy(f.path(), image.join(f.file_name())).unwrap();
    }
    let page = std::fs::read_to_string(image.join("index.html")).unwrap();
    std::fs::write(image.join("index.html"), page.replace("</body>", "<!-- the image's copy --></body>")).unwrap();
    // The program only packed, as the image's build leaves a hashed program: made-up and big enough to pack.
    let wasm = "samplecraft-5a3c9e1f0b7d2468_bg.wasm";
    let program: Vec<u8> = b"\0asm\x01\0\0\0".iter().copied().chain((0..200_000u32).flat_map(|i| (i % 251).to_le_bytes())).collect();
    {
        let mut w = brotli::CompressorWriter::new(std::fs::File::create(image.join(format!("{wasm}.br"))).unwrap(), 4096, 9, 22);
        w.write_all(&program).unwrap();
    }
    std::fs::remove_file(image.join(wasm)).unwrap();
    let packed = std::fs::read(image.join(format!("{wasm}.br"))).unwrap();

    // Both there: the admin's own build wins, all of its files.
    assert_eq!(from(), fileflop_shared::api::EditorFrom::Own);
    let (_, _, body) = ask(port, "GET", "/editors/samplecraft/", &me, b"");
    assert!(!String::from_utf8_lossy(&body).contains("the image's copy"));
    assert_eq!(ask(port, "GET", &format!("/editors/samplecraft/{wasm}"), &me, b"").2, b"\0asm\x01\0\0\0", "the own build's program, not the image's");

    // Only the image's: found there.
    let aside = root.join("data/editors-aside");
    std::fs::rename(&own, &aside).unwrap();
    assert_eq!(from(), fileflop_shared::api::EditorFrom::Image);
    let (status, _, body) = ask(port, "GET", "/editors/samplecraft/", &me, b"");
    assert!(status == 200 && String::from_utf8_lossy(&body).contains("the image's copy"));
    // The packed program: as it is to a browser that takes brotli, unpacked to one that doesn't; the same tag.
    let (status, head, body) = ask(port, "GET", &format!("/editors/samplecraft/{wasm}"), &[("Cookie", session), ("Accept-Encoding", "gzip, br")], b"");
    assert_eq!((status, header_of(&head, "Content-Encoding").as_str(), header_of(&head, "Content-Type").as_str()), (200, "br", "application/wasm"));
    assert!(body == packed, "the packed copy as it is");
    let tag = header_of(&head, "ETag");
    assert_eq!(tag, format!("\"{}\"", stamp_of(&std::fs::metadata(image.join(format!("{wasm}.br"))).unwrap())));
    let (status, head, body) = ask(port, "GET", &format!("/editors/samplecraft/{wasm}"), &me, b"");
    assert_eq!((status, header_of(&head, "Content-Encoding").as_str()), (200, ""));
    assert!(head.to_ascii_lowercase().contains("transfer-encoding: chunked") && body == program, "unpacked while sent (`ask` puts the pieces together)");
    assert_eq!(header_of(&head, "ETag"), tag);
    assert!(header_of(&head, "Cache-Control").contains("immutable"));
    assert_eq!(ask(port, "GET", &format!("/editors/samplecraft/{wasm}"), &[("Cookie", session), ("If-None-Match", &tag)], b"").0, 304);
    // The same checks as for an own build: hidden names, escapes, the packed name of a page.
    std::fs::write(image.join(".hidden"), b"HIDDEN").unwrap();
    std::fs::rename(image.join("index.html"), image.join("other.html")).unwrap();
    {
        let mut w = brotli::CompressorWriter::new(std::fs::File::create(image.join("other.html.br")).unwrap(), 4096, 9, 22);
        w.write_all(b"<p>packed page</p>").unwrap();
    }
    std::fs::rename(image.join("other.html"), image.join("index.html")).unwrap();
    std::fs::remove_file(image.join("index.html")).unwrap();
    for bad in ["/editors/samplecraft/.hidden", "/editors/samplecraft/../samplecraft/index.html", "/editors/samplecraft/other.html", "/editors/samplecraft/"] {
        assert_eq!(ask(port, "GET", bad, &me, b"").0, 404, "{bad}");
    }
    assert_eq!(from(), fileflop_shared::api::EditorFrom::Missing, "no index.html: not found");
    std::fs::rename(&aside, &own).unwrap();
    assert_eq!(from(), fileflop_shared::api::EditorFrom::Own);

    // Switched off: the framing page, the editors' files and the questions refused with a sentence; on again.
    let admin = [("Cookie", session), (CHANGE_HEADER, "admin-page"), ("Content-Type", "application/json")];
    let features = |editing: bool| format!(r#"{{"SetFeatures":{{"sharing":true,"pads":true,"comments":true,"folder_uploads":true,"editing":{editing}}}}}"#);
    assert_eq!(ask(port, "POST", "/api/admin", &admin, features(false).as_bytes()).0, 200);
    let state: fileflop_shared::api::State = serde_json::from_slice(&ask(port, "GET", "/api/state", &me, b"").2).unwrap();
    assert!(!state.server.editing, "the page hears it");
    for (method, path) in [("GET", "/edit?root=x&path=/a.txt"), ("GET", "/edit/edit.js"), ("GET", "/editors/samplecraft/"), ("GET", "/api/edit?root=x&path=/a.txt"), ("POST", "/api/edit/save?editor=samplecraft&root=x&dir=/&name=a.txt&how=new")] {
        let (status, _, body) = ask(port, method, path, &[("Cookie", session), (CHANGE_HEADER, "edit-page")], b"x");
        assert_eq!(status, 403, "{path}");
        assert!(String::from_utf8_lossy(&body).contains("Editing in the browser is switched off"), "{path}");
    }
    assert_eq!(ask(port, "POST", "/api/admin", &admin, features(true).as_bytes()).0, 200);
    assert_eq!(ask(port, "GET", "/editors/samplecraft/", &me, b"").0, 200);
}

/// The file of this name somewhere below `dir`.
fn find_file(dir: &Path, name: &str) -> PathBuf {
    model::walk(dir, true, 10_000).into_iter().find(|e| e.name == name).map(|e| e.path).expect(name)
}

/// The page's own text editor (`the_server_lets_in_only_who_signed_in`): a text file opens whole with its
/// stamp; saving needs the header, may be done twice in a row, is refused when the file changed meanwhile
/// (and then only overwrites when asked, with the old text in the trash); nothing outside, no other kinds,
/// nothing too big, and nothing saved in a place the person can only view.
pub(crate) fn text_editing_holds(port: u16, root: &Path, home: &str, session: &str, member: &str) {
    use fileflop_shared::api::{RootKind, SaveConflict, ShareView, State, TextSave, TextSaved, TextToEdit};
    let me = [("Cookie", session)];
    let with = [("Cookie", session), (CHANGE_HEADER, "admin-page"), ("Content-Type", "application/json")];
    let riley = [("Cookie", member), (CHANGE_HEADER, "riley-page"), ("Content-Type", "application/json")];
    let text = |b: &[u8]| String::from_utf8_lossy(b).to_string();
    let disk = root.join("data/homes").join(home.trim_start_matches("home-"));
    let disk = if disk.is_dir() { disk } else { find_file(&root.join("data/homes"), "big.log").parent().unwrap().to_path_buf() };
    std::fs::create_dir_all(disk.join("Writing")).unwrap();
    let file = disk.join("Writing/plan.md");
    std::fs::write(&file, "# Plan\n\n\tTabbed line\r\nand more\n").unwrap();
    std::fs::write(disk.join("Writing/data.json"), "{\"b\": 1, \"a\": 2}").unwrap();
    std::fs::write(disk.join("Writing/not-text.md"), [0xff, 0xfe, 0x00, 0x41]).unwrap();
    std::fs::write(disk.join("Writing/big.txt"), vec![b'a'; fileflop_shared::api::TEXT_EDIT_MOST as usize + 1]).unwrap();
    std::fs::write(disk.join("Writing/photo.png"), b"not a picture").unwrap();

    let open = |who: &[(&str, &str)], place: &str, path: &str| ask(port, "GET", &format!("/api/text/open?root={place}&path={path}"), who, b"");
    let save = |who: &[(&str, &str)], s: &TextSave| ask(port, "POST", "/api/text/save", who, serde_json::to_string(s).unwrap().as_bytes());

    // Opened whole and exactly as it is: tabs and line ends kept.
    let (status, _, body) = open(&me, home, "/Writing/plan.md");
    assert_eq!(status, 200, "{}", text(&body));
    let t: TextToEdit = serde_json::from_slice(&body).unwrap();
    assert_eq!(t.text, "# Plan\n\n\tTabbed line\r\nand more\n");
    assert!(t.may_save && t.why.is_empty() && !t.stamp.is_empty());
    assert_eq!(open(&me, home, "/Writing/data.json").0, 200, "code files too");
    assert_eq!(open(&me, home, "/Writing/not-text.md").0, 400, "not UTF-8");
    let (status, _, body) = open(&me, home, "/Writing/big.txt");
    assert!(status == 413 && text(&body).contains("too big to edit"), "{status} {}", text(&body));
    assert_eq!(open(&me, home, "/Writing/photo.png").0, 400, "only text kinds");
    assert_eq!(open(&me, home, "/Writing").0, 400, "not a folder");
    // (".." is dropped: this names "/outside.txt" in the home, never the file above it.)
    let (_, _, body) = open(&me, home, "/../../outside.txt");
    assert!(!text(&body).contains("OUTSIDE"), "nothing above the home");
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(root.join("data/outside.txt"), disk.join("Writing/sneaky.txt")).unwrap();
        let (status, _, body) = open(&me, home, "/Writing/sneaky.txt");
        assert!(status == 404 && !text(&body).contains("OUTSIDE"), "a link pointing outside is not followed");
        std::fs::remove_file(disk.join("Writing/sneaky.txt")).unwrap();
    }
    assert_eq!(open(&[("Cookie", member)], home, "/Writing/plan.md").0, 404, "not riley's place");
    assert_eq!(open(&[], home, "/Writing/plan.md").0, 401);
    assert_eq!(open(&me, "collection:x", "/Writing/plan.md").0, 400);

    // Saved: needs the header; written beside the file and renamed, nothing left over; twice in a row.
    let mut s = TextSave { root: home.into(), path: "/Writing/plan.md".into(), text: "# Plan\n\nFirst save\n".into(), stamp: t.stamp.clone(), overwrite: false };
    assert_eq!(save(&me, &s).0, 403, "a change needs the header");
    let (status, _, body) = save(&with, &s);
    assert_eq!(status, 200, "{}", text(&body));
    let saved: TextSaved = serde_json::from_slice(&body).unwrap();
    assert_ne!(saved.stamp, t.stamp);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "# Plan\n\nFirst save\n");
    s.text = "# Plan\n\nSecond save\n".into();
    s.stamp = saved.stamp.clone();
    let (status, _, body) = save(&with, &s);
    assert_eq!(status, 200, "a second save with the new stamp: {}", text(&body));
    let second: TextSaved = serde_json::from_slice(&body).unwrap();
    let leftovers = || std::fs::read_dir(disk.join("Writing")).unwrap().flatten().filter(|f| f.file_name().to_string_lossy().starts_with(model::SAVING_PREFIX)).count();
    assert_eq!(leftovers(), 0);

    // Changed meanwhile: refused with what happened, the file as it was; overwritten only when asked.
    std::fs::write(&file, "changed by someone else").unwrap();
    s.text = "mine".into();
    s.stamp = second.stamp.clone();
    let (status, _, body) = save(&with, &s);
    assert_eq!(status, 409);
    let c: SaveConflict = serde_json::from_slice(&body).unwrap();
    assert!(c.conflict == "changed" && c.text.contains("plan.md"), "{c:?}");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "changed by someone else");
    assert_eq!(leftovers(), 0, "the refused save left nothing");
    let trash_before = Meta::load(&disk).trash.len();
    s.overwrite = true;
    assert_eq!(save(&with, &s).0, 200);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "mine");
    let meta = Meta::load(&disk);
    assert_eq!(meta.trash.len(), trash_before + 1, "what was there is in the trash");
    assert_eq!(std::fs::read(ops::trash_path(&disk, meta.trash.last().unwrap())).unwrap(), b"changed by someone else");
    // Gone meanwhile; another kind; too big; not riley's.
    let gone = TextSave { path: "/Writing/nothing.md".into(), ..s.clone() };
    let (status, _, body) = save(&with, &gone);
    assert!(status == 409 && text(&body).contains("\"conflict\":\"gone\""), "{status} {}", text(&body));
    assert_eq!(save(&with, &TextSave { path: "/Writing/photo.png".into(), ..s.clone() }).0, 400);
    assert_eq!(std::fs::read(disk.join("Writing/photo.png")).unwrap(), b"not a picture");
    let huge = TextSave { text: "a".repeat(fileflop_shared::api::TEXT_EDIT_MOST as usize + 1), ..s.clone() };
    assert_eq!(save(&with, &huge).0, 413);
    assert_eq!(save(&riley, &s).0, 404, "not riley's place");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "mine");

    // A folder riley may only view: opened to look at, never saved.
    let (status, _, body) = ask(port, "POST", "/api/share", &with, br#"{"Give":{"path":"/Writing","to":["riley"],"writable":false}}"#);
    assert_eq!(status, 200, "{}", text(&body));
    let given: Vec<ShareView> = serde_json::from_slice(&body).unwrap();
    let id = given.iter().find(|g| g.path == "/Writing").unwrap().id.clone();
    let state: State = serde_json::from_slice(&ask(port, "GET", "/api/state", &[("Cookie", member)], b"").2).unwrap();
    let shared = state.roots.iter().find(|r| r.kind == RootKind::Shared && r.name == "Writing").expect("riley has it");
    assert!(!shared.writable);
    let (status, _, body) = open(&[("Cookie", member)], &shared.id, "/plan.md");
    assert_eq!(status, 200, "{}", text(&body));
    let t: TextToEdit = serde_json::from_slice(&body).unwrap();
    assert!(!t.may_save && !t.why.is_empty());
    let (status, _, body) = save(&riley, &TextSave { root: shared.id.clone(), path: "/plan.md".into(), text: "riley was here".into(), stamp: t.stamp, overwrite: true });
    assert_eq!(status, 403, "{}", text(&body));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "mine", "unchanged");
    assert_eq!(ask(port, "POST", "/api/share", &with, format!(r#"{{"End":{{"id":"{id}"}}}}"#).as_bytes()).0, 200);
}
