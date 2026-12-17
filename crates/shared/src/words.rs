//! The languages of the page (plan 043), and its words in the language shown.
//!
//! The English text is the key: `t("Sign out")` is "Uitloggen" while Dutch is shown, and "Sign out" when
//! there is no translation. The tables are the page's (`crates/web/lang/*.json`, put in by `install`); the
//! server never installs any, so everything it makes with these stays English. How to wrap and translate a
//! file: `crates/web/src/lang.rs`.

use std::collections::HashMap;
use std::fmt::Display;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::OnceLock;

/// The languages, English first (the fallback, always there): the code and the name in its own language.
pub const LANGS: [(&str, &str); 5] = [("en", "English"), ("nl", "Nederlands"), ("de", "Deutsch"), ("fr", "Français"), ("es", "Español")];
/// The languages a table has a translation for, in the order of `Words`.
pub const TRANSLATED: [&str; 4] = ["nl", "de", "fr", "es"];
pub const ENGLISH: &str = "en";

/// One English text's translations, in the order of `TRANSLATED`.
pub type Words = [String; 4];
/// Every English text with its translations.
pub type Table = HashMap<String, Words>;

static TABLE: OnceLock<Table> = OnceLock::new();
/// The language shown, as its place in `LANGS`.
static SHOWN: AtomicUsize = AtomicUsize::new(0);

/// Where a language is in `LANGS`; None: not one of them.
pub fn index_of(code: &str) -> Option<usize> {
    LANGS.iter().position(|(c, _)| *c == code)
}

pub fn is_known(code: &str) -> bool {
    index_of(code).is_some()
}

/// A language's name in its own language ("Deutsch"); the code itself when it isn't known.
pub fn own_name(code: &str) -> &str {
    LANGS.iter().find(|(c, _)| *c == code).map(|(_, n)| *n).unwrap_or(code)
}

/// The languages people can choose and the default, as they are used: `available` in the order of `LANGS`
/// (nothing, or nothing known: all of them), and a default that is one of them (else English when it is
/// there, else the first).
pub fn settle(available: &[String], default: &str) -> (Vec<String>, String) {
    let mut list: Vec<String> = LANGS.iter().map(|(c, _)| *c).filter(|c| available.iter().any(|a| a.trim() == *c)).map(String::from).collect();
    if list.is_empty() {
        list = LANGS.iter().map(|(c, _)| c.to_string()).collect();
    }
    let default = default.trim();
    let default = if list.iter().any(|c| c == default) {
        default.to_string()
    } else if list.iter().any(|c| c == ENGLISH) {
        ENGLISH.to_string()
    } else {
        list[0].clone()
    };
    (list, default)
}

/// An admin's choice, checked: at least one language, each one Fileflop has, and a default among them.
pub fn checked(available: &[String], default: &str) -> Result<(Vec<String>, String), String> {
    if available.iter().all(|a| a.trim().is_empty()) {
        return Err("Keep at least one language.".into());
    }
    if let Some(odd) = available.iter().map(|a| a.trim()).find(|a| !is_known(a)) {
        return Err(format!("\"{odd}\" isn't a language Fileflop has: use en, nl, de, fr or es."));
    }
    if !is_known(default.trim()) {
        return Err(format!("\"{}\" isn't a language Fileflop has: use en, nl, de, fr or es.", default.trim()));
    }
    if !available.iter().any(|a| a.trim() == default.trim()) {
        return Err("The default language must be one people can choose.".into());
    }
    Ok(settle(available, default))
}

/// The language a person sees: their own when it is still available, otherwise this Fileflop's default.
pub fn shown<'a>(own: &'a str, available: &'a [String], default: &'a str) -> &'a str {
    if !own.is_empty() && available.iter().any(|a| a == own) {
        own
    } else if available.iter().any(|a| a == default) {
        default
    } else {
        available.first().map(|s| s.as_str()).unwrap_or(ENGLISH)
    }
}

// ───────────────────────── the words ─────────────────────────

/// Puts the page's tables in place (once; a second call changes nothing).
pub fn install(table: Table) {
    let _ = TABLE.set(table);
}

/// Shows the page in this language from now on (an unknown one: English). True when it changed.
pub fn set_lang(code: &str) -> bool {
    let i = index_of(code).unwrap_or(0);
    SHOWN.swap(i, Ordering::Relaxed) != i
}

/// The language shown now.
pub fn lang() -> &'static str {
    LANGS[SHOWN.load(Ordering::Relaxed).min(LANGS.len() - 1)].0
}

/// `en` in the language at `LANGS[lang]`, from `table`; None for English and for a text without one.
pub fn translate<'t>(table: &'t Table, lang: usize, en: &str) -> Option<&'t str> {
    let i = lang.checked_sub(1)?;
    table.get(en).and_then(|w| w.get(i)).map(|s| s.as_str()).filter(|s| !s.is_empty())
}

/// A whole English sentence (a literal) in the language shown.
pub fn t(en: &str) -> &str {
    look(en)
}

/// The same for a text that isn't a literal here, because it was marked with `tl` where it is written
/// (a page's title in a table, a month's name). Never for what someone typed or the server said.
pub fn look(en: &str) -> &str {
    match TABLE.get() {
        Some(table) => translate(table, SHOWN.load(Ordering::Relaxed), en).unwrap_or(en),
        None => en,
    }
}

/// A sentence with holes, `{name}`, each filled with its value after translating:
/// `tf("Uploaded {n} of {all}", &[("n", &done), ("all", &all)])`. A translation may put the holes in another order.
pub fn tf(en: &str, holes: &[(&str, &dyn Display)]) -> String {
    fill(look(en), holes)
}

/// One or many: `tn(n, "1 file", "{n} files")`; `{n}` is filled with the number. The first is used only for
/// exactly 1, in every language.
pub fn tn<N: Copy + Display + TryInto<i128>>(n: N, one: &str, many: &str) -> String {
    one_or_many(n, one, many, &[])
}

/// One or many with other holes too: `tnf(n, "1 file in {place}", "{n} files in {place}", &[("place", &name)])`.
pub fn tnf<N: Copy + Display + TryInto<i128>>(n: N, one: &str, many: &str, holes: &[(&str, &dyn Display)]) -> String {
    one_or_many(n, one, many, holes)
}

fn one_or_many<N: Copy + Display + TryInto<i128>>(n: N, one: &str, many: &str, holes: &[(&str, &dyn Display)]) -> String {
    let text = if n.try_into().ok() == Some(1) { look(one) } else { look(many) };
    let mut all: Vec<(&str, &dyn Display)> = vec![("n", &n)];
    all.extend_from_slice(holes);
    fill(text, &all)
}

/// Marks a literal that can't be translated where it is written (in a `const` or a `static`), so the test
/// that keeps the tables whole finds it: `const NAME: &str = tl("My files for members");`. It is
/// translated where it is shown, with `look(NAME)`.
pub const fn tl(en: &'static str) -> &'static str {
    en
}

/// `text` with every `{name}` of `holes` replaced by its value; other braces stay as they are.
pub fn fill(text: &str, holes: &[(&str, &dyn Display)]) -> String {
    let mut out = String::with_capacity(text.len() + 16);
    let mut rest = text;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        let hole = after.find('}').map(|close| &after[..close]).and_then(|name| holes.iter().find(|(n, _)| *n == name).map(|(_, v)| (name, v)));
        match hole {
            Some((name, value)) => {
                out.push_str(&value.to_string());
                rest = &after[name.len() + 1..];
            }
            None => {
                out.push('{');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// The names of the holes in a text, sorted, once each: "{n} of {all}" has "all" and "n".
pub fn holes(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut rest = text;
    while let Some(open) = rest.find('{') {
        rest = &rest[open + 1..];
        if let Some(close) = rest.find('}') {
            let name = &rest[..close];
            if !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                out.push(name.to_string());
                rest = &rest[close + 1..];
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

// ───────────────────────── dates ─────────────────────────

/// Short names of the months, January first.
pub const MONTHS_SHORT: [&str; 12] = [tl("Jan"), tl("Feb"), tl("Mar"), tl("Apr"), tl("May"), tl("Jun"), tl("Jul"), tl("Aug"), tl("Sep"), tl("Oct"), tl("Nov"), tl("Dec")];
pub const MONTHS: [&str; 12] = [tl("January"), tl("February"), tl("March"), tl("April"), tl("May"), tl("June"), tl("July"), tl("August"), tl("September"), tl("October"), tl("November"), tl("December")];
/// Short names of the days of the week, Monday first.
pub const DAYS_SHORT: [&str; 7] = [tl("Mon"), tl("Tue"), tl("Wed"), tl("Thu"), tl("Fri"), tl("Sat"), tl("Sun")];
pub const DAYS: [&str; 7] = [tl("Monday"), tl("Tuesday"), tl("Wednesday"), tl("Thursday"), tl("Friday"), tl("Saturday"), tl("Sunday")];

/// A month's short name in the language shown (1 is January).
pub fn month_short(month: u32) -> &'static str {
    look(MONTHS_SHORT[(month.clamp(1, 12) - 1) as usize])
}
pub fn month(month: u32) -> &'static str {
    look(MONTHS[(month.clamp(1, 12) - 1) as usize])
}
/// A day's short name (0 is Monday).
pub fn day_short(from_monday: u32) -> &'static str {
    look(DAYS_SHORT[(from_monday % 7) as usize])
}
pub fn day(from_monday: u32) -> &'static str {
    look(DAYS[(from_monday % 7) as usize])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table() -> Table {
        let mut t = Table::new();
        t.insert("Sign out".into(), ["Uitloggen".into(), "Abmelden".into(), "Se déconnecter".into(), "Cerrar sesión".into()]);
        t.insert("{n} of {all}".into(), ["{n} van {all}".into(), "{n} von {all}".into(), "{n} sur {all}".into(), "".into()]);
        t
    }

    #[test]
    fn a_text_is_looked_up_by_its_english_and_falls_back_to_it() {
        let t = table();
        assert_eq!(translate(&t, 0, "Sign out"), None, "English is the key itself");
        assert_eq!(translate(&t, index_of("nl").unwrap(), "Sign out"), Some("Uitloggen"));
        assert_eq!(translate(&t, index_of("es").unwrap(), "Sign out"), Some("Cerrar sesión"));
        assert_eq!(translate(&t, index_of("de").unwrap(), "Not in the table"), None);
        // An empty translation is no translation.
        assert_eq!(translate(&t, index_of("es").unwrap(), "{n} of {all}"), None);
    }

    #[test]
    fn holes_are_filled_by_name_in_any_order() {
        assert_eq!(fill("{n} of {all}", &[("n", &3), ("all", &10)]), "3 of 10");
        assert_eq!(fill("{all} dont {n}", &[("n", &3), ("all", &10)]), "10 dont 3");
        // An unknown hole, a lone brace: left as they are.
        assert_eq!(fill("{x} {n} {", &[("n", &1)]), "{x} 1 {");
        assert_eq!(holes("{n} of {all}, {n}"), ["all", "n"]);
        assert!(holes("no holes { here").is_empty());
    }

    #[test]
    fn one_is_one_and_everything_else_is_many() {
        assert_eq!(tn(1usize, "1 file", "{n} files"), "1 file");
        assert_eq!(tn(0u64, "1 file", "{n} files"), "0 files");
        assert_eq!(tn(12i32, "1 file", "{n} files"), "12 files");
        assert_eq!(tnf(2u32, "1 file in {place}", "{n} files in {place}", &[("place", &"Photos")]), "2 files in Photos");
    }

    #[test]
    fn choices_kept_before_there_were_languages_still_load() {
        let p: crate::meta::Prefs = serde_json::from_str(r#"{"theme":"moss","zoom":1.25}"#).unwrap();
        assert_eq!((p.lang.as_str(), p.zoom), ("", 1.25));
        let l: crate::api::Looks = serde_json::from_str(r#"{"name":"Team files","picture":0,"theme":""}"#).unwrap();
        assert_eq!((l.languages.len(), l.language.as_str()), (5, "en"));
    }

    #[test]
    fn the_languages_people_can_choose_always_hold_the_default() {
        let all: Vec<String> = LANGS.iter().map(|(c, _)| c.to_string()).collect();
        assert_eq!(settle(&[], ""), (all.clone(), "en".to_string()), "nothing kept: all five, English");
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        assert_eq!(settle(&s(&["de", "nl"]), "de"), (s(&["nl", "de"]), "de".into()), "in Fileflop's order");
        assert_eq!(settle(&s(&["de", "nl"]), "fr"), (s(&["nl", "de"]), "nl".into()), "a default not there: the first");
        assert_eq!(settle(&s(&["xx"]), "xx"), (all, "en".into()));
        assert!(checked(&[], "en").unwrap_err().contains("at least one"));
        assert!(checked(&s(&["en", "it"]), "en").unwrap_err().contains("\"it\""));
        assert!(checked(&s(&["en", "nl"]), "de").unwrap_err().contains("default"));
        assert_eq!(checked(&s(&["nl", "en"]), "nl").unwrap(), (s(&["en", "nl"]), "nl".into()));
        // A person's own, while it is there; else the default.
        let (avail, def) = settle(&s(&["en", "de"]), "de");
        assert_eq!(shown("en", &avail, &def), "en");
        assert_eq!(shown("fr", &avail, &def), "de", "no longer available: the default");
        assert_eq!(shown("", &avail, &def), "de");
    }
}
