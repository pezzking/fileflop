//! The page's languages leave the server English (plan 044): the server calls the same shared functions as
//! the page, never installs the page's tables, and so writes English into its log, mails and answers; what
//! it keeps or compares (names in the settings file, answers the page compares) is English as written.

use fileflop_shared::api::{LogEvent, LogGroup, LogKind, MailKind, MountKind};
use fileflop_shared::env::EnvView;
use fileflop_shared::fields::{shown_value, Field, FieldKind};
use fileflop_shared::model::{self, Kind};
use fileflop_shared::users::{SyncAdded, SyncGone, SyncReport};
use fileflop_shared::words;
use std::path::Path;

#[test]
fn the_server_never_installs_the_page_tables() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    // (Spelled in two halves, so this file doesn't find itself.)
    let calls = [["words::", "install("], ["words::", "set_lang("], ["lang::", "install("]].map(|[a, b]| format!("{a}{b}"));
    let mut found = Vec::new();
    for e in std::fs::read_dir(&src).unwrap().flatten() {
        let text = std::fs::read_to_string(e.path()).unwrap_or_default();
        for call in &calls {
            if text.contains(call.as_str()) {
                found.push(format!("{}: {call}", e.path().display()));
            }
        }
    }
    assert!(found.is_empty(), "the server must never show another language:\n{}", found.join("\n"));
    assert_eq!(words::lang(), "en");
    assert_eq!(words::look("Sign out"), "Sign out");
}

#[test]
fn what_the_server_makes_with_the_shared_words_is_english() {
    // The list's words, sizes (the log and error texts hold them).
    assert_eq!(Kind::Image.label("a.jpg"), "JPG picture");
    assert_eq!(Kind::Archive.label("b.iso"), "ISO disk image");
    assert_eq!(Kind::Other.label("c.xyz"), "XYZ file");
    assert_eq!(Kind::Folder.label("d"), "Folder");
    assert_eq!(model::human_size(1), "1 byte");
    assert_eq!(model::human_size(999), "999 bytes");
    assert_eq!(model::human_size(1_500_000), "1.5 MB");
    // The log's sentences, which the server searches in.
    let mut e = LogEvent::new(LogKind::Rename);
    e.place = "My files".into();
    e.paths = vec!["/a.txt".into()];
    e.more = 2;
    e.to = "b.txt".into();
    assert_eq!((e.sentence(), e.object()), ("Renamed".to_string(), "My files: /a.txt and 2 more to \"b.txt\"".to_string()));
    e.kind = LogKind::Move;
    e.more = 1;
    assert_eq!(e.object(), "My files: /a.txt and 1 more to b.txt");
    e.kind = LogKind::Shared;
    e.detail = "can edit".into();
    assert_eq!((e.sentence(), e.object()), ("Shared a folder (can edit)".to_string(), "My files: /a.txt and 1 more with b.txt".to_string()));
    assert_eq!((LogGroup::SignIns.label(), LogGroup::SignIns.key()), ("Sign-ins", "sign-ins"));
    assert_eq!((MailKind::Test.label(), MountKind::Folder.tag()), ("Test mail", "Mounted folder"));
    // The directory's report, written to the server's output.
    let r = SyncReport { added: vec![SyncAdded::default()], already: 2, gone: vec![SyncGone { shown: "Alex".into(), ..Default::default() }], ..Default::default() };
    assert_eq!(r.words(), "Added 1 user. 2 were already there. 1 is no longer in the directory's groups: Alex.");
    // Answers the server gives from the shared checks.
    assert_eq!(fileflop_shared::comments::clean_text(" ").unwrap_err(), "Write something first.");
    assert_eq!(fileflop_shared::collections::clean_name("").unwrap_err(), "Give the collection a name.");
    assert!(fileflop_shared::meta::valid_name(&"x".repeat(500)).unwrap_err().starts_with("A name has at most "));
    assert_eq!(fileflop_shared::endings::listed(&["doc", "xls", "ppt"]), ".doc, .xls and .ppt");
    let env = EnvView { set: vec!["FILEFLOP_MAIL_HOST".into()], ..Default::default() };
    assert_eq!(env.lock("FILEFLOP_MAIL_HOST").unwrap(), "Set by the environment: FILEFLOP_MAIL_HOST");
    let yes_no = Field { id: "f1".into(), name: "Done".into(), kind: FieldKind::YesNo, choices: Vec::new(), removed: false };
    assert_eq!((shown_value(&yes_no, "yes"), FieldKind::YesNo.label()), ("Yes".to_string(), "Yes or no"));
}

/// What is kept or compared is never a translation: `tl` gives the English back as it is, and these are the
/// texts as the settings file and the page's comparisons know them.
#[test]
fn what_is_kept_or_compared_stays_as_written() {
    let names: Vec<&str> = fileflop_shared::start::SIDE_ROWS.iter().map(|(_, n)| *n).collect();
    assert_eq!(names, ["Photos", "Recent", "Starred", "Shared by me", "Trash", "Shared with me", "Collections", "Folders", "Scratchpad"]);
    assert_eq!(fileflop_shared::pad::PAD_FOLDER, "Scratchpad");
    assert_eq!(fileflop_shared::pad::GONE, "That pad isn't there any more.");
    assert_eq!(fileflop_shared::pad::BEHIND, "The pad changed meanwhile.");
    assert_eq!(fileflop_shared::pad::READ_ONLY, "You can only read this pad.");
    assert_eq!(fileflop_shared::pad::OWNERS_ONLY, "Only the owner of this pad can do that.");
    assert!(fileflop_shared::collections::LOOK_ONLY.starts_with("This collection is shared with you"));
}
