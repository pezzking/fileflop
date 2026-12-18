//! Fields of one's own on files: sets of fields an admin defines ("Invoice": number, date, amount, paid),
//! the values a file has, and the checks both the server and the page make of them. Values are kept with
//! the file's other notes (`Meta::fields`); the sets with the server's settings (`ServerSettings::field_sets`).

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// What can be typed in a field.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FieldKind {
    Text,
    Number,
    /// `YYYY-MM-DD`.
    Date,
    /// "yes" or "no".
    YesNo,
    /// One of the field's `choices`.
    Choice,
}

impl FieldKind {
    pub const ALL: [FieldKind; 5] = [FieldKind::Text, FieldKind::Number, FieldKind::Date, FieldKind::YesNo, FieldKind::Choice];

    /// Its name as the page shows it (in the page's language); what is kept is the kind itself.
    pub fn label(self) -> &'static str {
        use crate::words::t;
        match self {
            FieldKind::Text => t("Text"),
            FieldKind::Number => t("Number"),
            FieldKind::Date => t("Date"),
            FieldKind::YesNo => t("Yes or no"),
            FieldKind::Choice => t("One of a list"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Field {
    /// Made by the server; empty in a new field the page sends.
    pub id: String,
    pub name: String,
    pub kind: FieldKind,
    /// For `Choice`.
    #[serde(default)]
    pub choices: Vec<String>,
    /// Taken out of the set: not shown or offered any more, but the values files have are kept until the
    /// set itself is removed (and it can be brought back).
    #[serde(default)]
    pub removed: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FieldSet {
    /// Made by the server; empty in a new set the page sends.
    pub id: String,
    pub name: String,
    /// File endings ("pdf", "jpg") the set is offered on by itself, without the dot, in small letters.
    #[serde(default)]
    pub endings: Vec<String>,
    #[serde(default)]
    pub fields: Vec<Field>,
}

impl FieldSet {
    /// The fields shown and offered (not taken out).
    pub fn shown(&self) -> impl Iterator<Item = &Field> {
        self.fields.iter().filter(|f| !f.removed)
    }

    pub fn field(&self, id: &str) -> Option<&Field> {
        self.fields.iter().find(|f| f.id == id)
    }

    /// Whether it is offered by itself on a file of this name.
    pub fn fits(&self, file_name: &str) -> bool {
        let ending = ending_of(file_name);
        !ending.is_empty() && self.endings.iter().any(|e| *e == ending)
    }
}

/// The values of one file or folder: set id → field id → value. A set with no values yet is still there
/// (it was given to the file, nothing typed yet).
pub type FileFields = BTreeMap<String, BTreeMap<String, String>>;

pub const MAX_SETS: usize = 100;
pub const MAX_FIELDS: usize = 30;
pub const MAX_NAME: usize = 60;
pub const MAX_CHOICES: usize = 50;
pub const MAX_ENDINGS: usize = 30;
pub const MAX_ENDING: usize = 16;
/// The longest value, in characters.
pub const MAX_VALUE: usize = 500;
/// How many fields the list may show as columns.
pub const MAX_COLUMNS: usize = 3;

fn ending_of(name: &str) -> String {
    match name.rsplit_once('.') {
        Some((stem, e)) if !stem.is_empty() => e.to_lowercase(),
        _ => String::new(),
    }
}

/// A real day written `YYYY-MM-DD`.
pub fn valid_day(s: &str) -> bool {
    s.len() == 10 && s.as_bytes()[4] == b'-' && s.as_bytes()[7] == b'-' && chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").is_ok()
}

/// A value as it is kept, or why it can't be. An empty value means "none" (it is then taken away).
pub fn check_value(field: &Field, value: &str) -> Result<String, String> {
    let v = value.trim();
    if v.is_empty() {
        return Ok(String::new());
    }
    if v.chars().count() > MAX_VALUE {
        return Err(format!("\"{}\" is too long: at most {MAX_VALUE} characters.", field.name));
    }
    if v.chars().any(|c| c.is_control()) {
        return Err(format!("\"{}\" takes one line of text.", field.name));
    }
    match field.kind {
        FieldKind::Text => Ok(v.to_string()),
        FieldKind::Number => match v.parse::<f64>() {
            Ok(n) if n.is_finite() && v.chars().all(|c| c.is_ascii_digit() || matches!(c, '-' | '+' | '.' | 'e' | 'E')) => Ok(v.to_string()),
            _ => Err(format!("\"{}\" takes a number, like 12 or 12.50.", field.name)),
        },
        FieldKind::Date => {
            if valid_day(v) {
                Ok(v.to_string())
            } else {
                Err(format!("\"{}\" takes a date written 2027-03-31.", field.name))
            }
        }
        FieldKind::YesNo => match v.to_lowercase().as_str() {
            "yes" => Ok("yes".into()),
            "no" => Ok("no".into()),
            _ => Err(format!("\"{}\" takes yes or no.", field.name)),
        },
        FieldKind::Choice => field.choices.iter().find(|c| c.to_lowercase() == v.to_lowercase()).cloned().ok_or_else(|| format!("\"{}\" takes one of its list.", field.name)),
    }
}

fn clean_name(name: &str, what: &str) -> Result<String, String> {
    let n = name.split_whitespace().collect::<Vec<_>>().join(" ");
    if n.is_empty() {
        return Err(format!("{what} needs a name."));
    }
    if n.chars().count() > MAX_NAME {
        return Err(format!("{what}'s name is too long: at most {MAX_NAME} characters."));
    }
    if n.chars().any(|c| c.is_control() || c == ':') {
        return Err(format!("\"{n}\": a name can't have a colon in it."));
    }
    Ok(n)
}

/// A set as the admin sent it, made ready to keep: names and lists checked, new fields given ids
/// (`new_id`), and the fields of `old` that are left out kept as taken out (their values stay on disk).
/// A field keeps its kind: a different kind is a new field.
pub fn clean_set(sent: FieldSet, old: Option<&FieldSet>, mut new_id: impl FnMut() -> String) -> Result<FieldSet, String> {
    let name = clean_name(&sent.name, "The set")?;
    let mut endings: Vec<String> = Vec::new();
    for e in &sent.endings {
        let e = e.trim().trim_start_matches('.').to_lowercase();
        if e.is_empty() {
            continue;
        }
        if e.len() > MAX_ENDING || !e.chars().all(|c| c.is_ascii_alphanumeric()) {
            return Err(format!("\"{e}\" isn't a file ending: letters and digits only, like pdf."));
        }
        if !endings.contains(&e) {
            endings.push(e);
        }
    }
    if endings.len() > MAX_ENDINGS {
        return Err(format!("At most {MAX_ENDINGS} file endings."));
    }
    let mut fields: Vec<Field> = Vec::new();
    for f in sent.fields {
        let fname = clean_name(&f.name, "A field")?;
        let id = match old.and_then(|o| o.field(&f.id)) {
            Some(was) if was.kind != f.kind => return Err(format!("\"{fname}\" can't change its kind. Take it out and add a new field.")),
            Some(was) => was.id.clone(),
            None => new_id(),
        };
        if fields.iter().any(|g| g.id == id) {
            return Err("A field is there twice.".into());
        }
        let mut choices: Vec<String> = Vec::new();
        if f.kind == FieldKind::Choice {
            for c in &f.choices {
                let c = c.split_whitespace().collect::<Vec<_>>().join(" ");
                if c.is_empty() || choices.iter().any(|x| x.to_lowercase() == c.to_lowercase()) {
                    continue;
                }
                if c.chars().count() > MAX_NAME {
                    return Err(format!("A choice of \"{fname}\" is too long: at most {MAX_NAME} characters."));
                }
                choices.push(c);
            }
            if choices.is_empty() {
                return Err(format!("\"{fname}\" needs a list to choose from."));
            }
            if choices.len() > MAX_CHOICES {
                return Err(format!("\"{fname}\": at most {MAX_CHOICES} choices."));
            }
        }
        fields.push(Field { id, name: fname, kind: f.kind, choices, removed: f.removed });
    }
    // What the admin left out stays, taken out, so the values files have aren't lost.
    if let Some(o) = old {
        for was in &o.fields {
            if !fields.iter().any(|f| f.id == was.id) {
                fields.push(Field { removed: true, ..was.clone() });
            }
        }
    }
    let shown: Vec<&Field> = fields.iter().filter(|f| !f.removed).collect();
    if shown.is_empty() {
        return Err("A set needs at least one field.".into());
    }
    if fields.len() > MAX_FIELDS {
        return Err(format!("At most {MAX_FIELDS} fields in a set, taken out ones too."));
    }
    for (i, a) in shown.iter().enumerate() {
        if shown[..i].iter().any(|b| key_of(&b.name) == key_of(&a.name)) {
            return Err(format!("Two fields are called \"{}\".", a.name));
        }
    }
    Ok(FieldSet { id: sent.id, name, endings, fields })
}

/// What a field is called in the search box: its name in small letters, without spaces ("Paid on" →
/// "paidon", searched as `paidon:2027-03-31`).
pub fn key_of(name: &str) -> String {
    name.split_whitespace().collect::<String>().to_lowercase()
}

/// A field asked for in the search box (`number:2026-014`): the field's key and the value looked for.
#[derive(Clone, Debug, PartialEq)]
pub struct FieldWord {
    pub key: String,
    pub value: String,
}

/// Takes the words asking for a field out of what is typed in the search box. Only a word whose part
/// before the colon is the key of a field shown in some set counts ("rating" never does); the rest is
/// given back as it was typed, for the other searches.
pub fn field_words(text: &str, sets: &[FieldSet]) -> (Vec<FieldWord>, String) {
    let mut found = Vec::new();
    let mut rest: Vec<&str> = Vec::new();
    for w in text.split_whitespace() {
        let hit = w.split_once(':').map(|(k, v)| (k.to_lowercase(), v)).filter(|(k, v)| !k.is_empty() && !v.is_empty() && k != "rating" && sets.iter().any(|s| s.shown().any(|f| key_of(&f.name) == *k)));
        match hit {
            Some((key, value)) => found.push(FieldWord { key, value: value.to_lowercase() }),
            None => rest.push(w),
        }
    }
    (found, rest.join(" "))
}

/// Whether a file's values answer a field word: a text field holding the words, any other kind being them.
pub fn matches(values: Option<&FileFields>, sets: &[FieldSet], word: &FieldWord) -> bool {
    let Some(values) = values else { return false };
    sets.iter().any(|s| {
        s.shown().filter(|f| key_of(&f.name) == word.key).any(|f| {
            let Some(v) = values.get(&s.id).and_then(|vals| vals.get(&f.id)) else { return false };
            let v = v.to_lowercase();
            if f.kind == FieldKind::Text {
                v.contains(&word.value)
            } else {
                v == word.value
            }
        })
    })
}

/// A column of the list showing a field: "set id/field id", as kept in `Prefs::col_fields`.
pub fn column_id(set: &str, field: &str) -> String {
    format!("{set}/{field}")
}

/// The set and field a column shows, while both are there and shown.
pub fn column<'a>(sets: &'a [FieldSet], id: &str) -> Option<(&'a FieldSet, &'a Field)> {
    let (s, f) = id.split_once('/')?;
    let set = sets.iter().find(|x| x.id == s)?;
    let field = set.field(f).filter(|f| !f.removed)?;
    Some((set, field))
}

/// A value as shown: "Yes" and "No" with a capital (in the page's language), the rest as kept. Only
/// for showing: what is kept and compared is "yes" or "no".
pub fn shown_value(field: &Field, value: &str) -> String {
    match (field.kind, value) {
        (FieldKind::YesNo, "yes") => crate::words::t("Yes").into(),
        (FieldKind::YesNo, "no") => crate::words::t("No").into(),
        _ => value.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn invoice() -> FieldSet {
        FieldSet {
            id: "s1".into(),
            name: "Invoice".into(),
            endings: vec!["pdf".into()],
            fields: vec![
                Field { id: "f1".into(), name: "Number".into(), kind: FieldKind::Text, choices: vec![], removed: false },
                Field { id: "f2".into(), name: "Date".into(), kind: FieldKind::Date, choices: vec![], removed: false },
                Field { id: "f3".into(), name: "Amount".into(), kind: FieldKind::Number, choices: vec![], removed: false },
                Field { id: "f4".into(), name: "Paid".into(), kind: FieldKind::YesNo, choices: vec![], removed: false },
                Field { id: "f5".into(), name: "State".into(), kind: FieldKind::Choice, choices: vec!["Open".into(), "Done".into()], removed: false },
            ],
        }
    }

    #[test]
    fn kinds_are_checked() {
        let s = invoice();
        let f = |id: &str| s.field(id).unwrap().clone();
        assert_eq!(check_value(&f("f1"), "  2026-014 "), Ok("2026-014".into()));
        assert!(check_value(&f("f1"), "a\nb").is_err());
        assert!(check_value(&f("f1"), &"x".repeat(MAX_VALUE + 1)).is_err());
        assert_eq!(check_value(&f("f3"), "12.50"), Ok("12.50".into()));
        assert_eq!(check_value(&f("f3"), "-3"), Ok("-3".into()));
        for bad in ["twelve", "nan", "inf", "1,5", "12 €"] {
            assert!(check_value(&f("f3"), bad).is_err(), "{bad}");
        }
        assert_eq!(check_value(&f("f2"), "2028-02-29"), Ok("2028-02-29".into()));
        for bad in ["2027-02-29", "2027-13-01", "31.03.2027", "2027-3-1", "2027-03-31x"] {
            assert!(check_value(&f("f2"), bad).is_err(), "{bad}");
        }
        assert_eq!(check_value(&f("f4"), "Yes"), Ok("yes".into()));
        assert!(check_value(&f("f4"), "maybe").is_err());
        assert_eq!(check_value(&f("f5"), "done"), Ok("Done".into()));
        assert!(check_value(&f("f5"), "Lost").is_err());
        assert_eq!(check_value(&f("f5"), " "), Ok(String::new()), "empty: no value");
    }

    #[test]
    fn a_set_keeps_what_was_left_out() {
        let old = invoice();
        let mut sent = old.clone();
        sent.fields.retain(|f| f.id != "f3");
        sent.fields.push(Field { id: String::new(), name: "Due on".into(), kind: FieldKind::Date, choices: vec![], removed: false });
        sent.endings = vec![".PDF".into(), "pdf".into(), "tiff".into()];
        let mut n = 0;
        let kept = clean_set(sent, Some(&old), || {
            n += 1;
            format!("new{n}")
        })
        .unwrap();
        assert_eq!(kept.endings, vec!["pdf".to_string(), "tiff".to_string()]);
        assert!(kept.field("f3").unwrap().removed, "taken out, kept");
        assert_eq!(kept.field("new1").unwrap().name, "Due on");
        assert_eq!(kept.shown().count(), 5);
        // A kind can't change; an empty list, two of a name, an ending with a dot inside are refused.
        let mut s = invoice();
        s.fields[0].kind = FieldKind::Number;
        assert!(clean_set(s, Some(&invoice()), String::new).is_err());
        let mut s = invoice();
        s.fields[4].choices.clear();
        assert!(clean_set(s, None, || "x".into()).is_err());
        let mut s = invoice();
        s.fields[1].name = "number".into();
        assert!(clean_set(s, Some(&invoice()), String::new).is_err());
        let mut s = invoice();
        s.endings = vec!["tar.gz".into()];
        assert!(clean_set(s, Some(&invoice()), String::new).is_err());
        let mut s = invoice();
        s.name = " ".into();
        assert!(clean_set(s, Some(&invoice()), String::new).is_err());
    }

    #[test]
    fn search_by_a_field() {
        let sets = vec![invoice()];
        let (words, rest) = field_words("beach Number:2026-014 rating:4 12:30 paid:yes", &sets);
        assert_eq!(words, vec![FieldWord { key: "number".into(), value: "2026-014".into() }, FieldWord { key: "paid".into(), value: "yes".into() }]);
        assert_eq!(rest, "beach rating:4 12:30");
        let mut values = FileFields::new();
        values.entry("s1".into()).or_default().insert("f1".into(), "INV 2026-014".into());
        values.entry("s1".into()).or_default().insert("f4".into(), "yes".into());
        assert!(matches(Some(&values), &sets, &words[0]), "text: the words inside");
        assert!(matches(Some(&values), &sets, &words[1]));
        assert!(!matches(Some(&values), &sets, &FieldWord { key: "paid".into(), value: "no".into() }));
        assert!(!matches(None, &sets, &words[0]));
        assert!(invoice().fits("Scan.PDF") && !invoice().fits("pdf") && !invoice().fits("a.txt"));
    }
}
