//! While another language is shown (as on the page), the shared words are translated, and what is kept,
//! sent or compared is not (plan 044). In a process of its own: the table and the language shown are global.

use fileflop_shared::api::{LogEvent, LogGroup, LogKind, MailKind, MountKind};
use fileflop_shared::model::{self, Kind};
use fileflop_shared::words::{self, Table};

fn de(pairs: &[(&str, &str)]) -> Table {
    pairs.iter().map(|(en, de)| (en.to_string(), [String::from("x"), de.to_string(), String::from("x"), String::from("x")])).collect()
}

#[test]
fn shown_words_follow_the_language_and_kept_ones_do_not() {
    words::install(de(&[
        ("{ending} picture", "{ending}-Bild"),
        ("Folder", "Ordner"),
        ("Sign-ins", "Anmeldungen"),
        ("Renamed", "Umbenannt"),
        ("to \"{name}\"", "in „{name}“"),
        ("Test mail", "Testmail"),
        ("Mounted folder", "Eingebundener Ordner"),
        ("{n} bytes", "{n} Bytes"),
        ("KB", "KB"),
        ("Photos", "Fotos"),
        ("Scratchpad", "Notizblock"),
        ("Only the owner of this pad can do that.", "Nur der Besitzer dieser Notiz kann das tun."),
        ("This collection is shared with you to look at only. Nothing in it can be changed here.", "Nur zum Ansehen."),
    ]));
    words::set_lang("de");

    // Shown: translated (so the table is in place).
    assert_eq!(Kind::Image.label("a.jpg"), "JPG-Bild");
    assert_eq!(Kind::Folder.label("x"), "Ordner");
    assert_eq!(model::human_size(12), "12 Bytes");
    assert_eq!((LogGroup::SignIns.label(), MailKind::Test.label(), MountKind::Folder.tag()), ("Anmeldungen", "Testmail", "Eingebundener Ordner"));
    let mut e = LogEvent::new(LogKind::Rename);
    e.paths = vec!["/a.txt".into()];
    e.to = "b.txt".into();
    assert_eq!((e.sentence(), e.object()), ("Umbenannt".to_string(), "/a.txt in „b.txt“".to_string()));
    assert_eq!(words::look(fileflop_shared::pad::OWNERS_ONLY), "Nur der Besitzer dieser Notiz kann das tun.");

    // Kept, sent or compared: as written.
    assert_eq!((LogGroup::SignIns.key(), LogGroup::from_key("sign-ins")), ("sign-ins", Some(LogGroup::SignIns)));
    let json = serde_json::to_string(&e).unwrap();
    assert!(json.contains("\"kind\":\"Rename\"") && json.contains("\"to\":\"b.txt\"") && !json.contains("Umbenannt"), "{json}");
    let rows: Vec<(&str, &str)> = fileflop_shared::start::SIDE_ROWS.to_vec();
    assert_eq!(rows[0], ("view:photos", "Photos"));
    assert_eq!(rows[8], ("row:scratchpad", "Scratchpad"));
    assert_eq!(fileflop_shared::pad::PAD_FOLDER, "Scratchpad");
    assert_eq!(fileflop_shared::pad::OWNERS_ONLY, "Only the owner of this pad can do that.");
    assert!(fileflop_shared::collections::LOOK_ONLY.starts_with("This collection"));
    assert_eq!((fileflop_shared::columns::KIND, fileflop_shared::columns::SIZE), ("kind", "size"));
    // A yes-or-no field keeps "yes" whatever is shown.
    let f = fileflop_shared::fields::Field { id: "f".into(), name: "Done".into(), kind: fileflop_shared::fields::FieldKind::YesNo, choices: Vec::new(), removed: false };
    assert_eq!(fileflop_shared::fields::check_value(&f, "yes").unwrap(), "yes");
}
