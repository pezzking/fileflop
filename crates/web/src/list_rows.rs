//! A list typed one entry at a time: a small field with Add, and under it one row per entry with its own
//! remove button (plan 049). A pasted list of many lines becomes many rows; doubles and empty lines are left
//! out. Long lists scroll inside their card, get a filter, and can be emptied after a question. Used on the
//! Sign-in page for the groups and people who may sign in; how the entries are stored stays the server's.

use crate::icons::{self, Icon};
use crate::lang::{t, tn};
use crate::theme::{font, mono, Pal};
use crate::widgets::*;
use eframe::egui::{self, CornerRadius, Margin, Pos2, Rect, ScrollArea, Sense, Ui};

/// What the entries of a list are, which sets how a paste is cut into them and how they are stored.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// Usernames: one per line, comma or semicolon; kept as a list.
    Names,
    /// Groups of OpenID Connect: one per line, comma or semicolon; stored as "staff, design".
    Groups,
    /// Groups of LDAP, DNs with commas inside: one per line or semicolon, and a part without "=" (a plain
    /// name) also per comma; stored as "cn=a,dc=example,dc=com; staff", as `ldap::member_groups` reads them.
    Dns,
}

/// From this many rows on, a filter is shown above them.
const FILTER_FROM: usize = 21;
/// The rows show this many before they scroll (the half row says there are more).
const ROWS_SEEN: f32 = 8.5;
const ROW_HIGH: f32 = 30.0;
const ROW_GAP: f32 = 2.0;

/// Whether two entries are the same one (the server compares groups and names whatever the capitals).
pub fn same(a: &str, b: &str) -> bool {
    a.trim().to_lowercase() == b.trim().to_lowercase()
}

/// The entries in a typed or pasted text, trimmed, none empty, in their order (doubles still in).
pub fn split(text: &str, kind: Kind) -> Vec<String> {
    let parts: Vec<&str> = match kind {
        Kind::Names | Kind::Groups => text.split(['\n', '\r', ',', ';']).collect(),
        Kind::Dns => text.split(['\n', '\r', ';']).flat_map(|part| if part.contains('=') { vec![part] } else { part.split(',').collect() }).collect(),
    };
    parts.into_iter().map(str::trim).filter(|p| !p.is_empty()).map(str::to_string).collect()
}

/// The rows of a list as the server stores it, each once. (OIDC groups: commas only, as `accounts::group_names`.)
pub fn from_stored(text: &str, kind: Kind) -> Vec<String> {
    let parts = match kind {
        Kind::Groups => text.split(',').map(str::trim).filter(|p| !p.is_empty()).map(str::to_string).collect(),
        _ => split(text, kind),
    };
    let mut out = Vec::new();
    add_all(&mut out, parts);
    out
}

/// The rows as the server stores them.
pub fn to_stored(rows: &[String], kind: Kind) -> String {
    rows.join(if kind == Kind::Dns { "; " } else { ", " })
}

/// What is sent for the rows: the stored text itself while the rows are what it holds (so a value the
/// environment gives, or one written another way, is sent back unchanged), else the rows joined.
pub fn stored_or_joined(rows: &[String], stored: &str, kind: Kind) -> String {
    if from_stored(stored, kind) == rows {
        stored.to_string()
    } else {
        to_stored(rows, kind)
    }
}

/// Adds entries at the end, each that isn't there yet: (how many were added, how many were there already).
pub fn add_all(list: &mut Vec<String>, entries: Vec<String>) -> (usize, usize) {
    let (mut added, mut there) = (0, 0);
    for e in entries {
        if list.iter().any(|l| same(l, &e)) {
            there += 1;
        } else {
            list.push(e);
            added += 1;
        }
    }
    (added, there)
}

/// `text` cut in its middle ("cn=design…dc=com") to the most characters `fits` allows; whole when it fits.
pub fn cut_middle(text: &str, fits: impl Fn(&str) -> bool) -> String {
    if text.is_empty() || fits(text) {
        return text.to_string();
    }
    let chars: Vec<char> = text.chars().collect();
    let cut = |keep: usize| {
        let head = keep.div_ceil(2);
        let tail = keep - head;
        let mut s: String = chars[..head].iter().collect();
        s.push('…');
        s.extend(&chars[chars.len() - tail..]);
        s
    };
    // (The most characters kept that still fit, found by halving.)
    let (mut lo, mut hi) = (0, chars.len() - 1);
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        if fits(&cut(mid)) {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    cut(lo)
}

/// What is being typed into a list, and what the field last said.
#[derive(Default, Clone, Debug)]
pub struct RowsInput {
    /// Typed and not added yet (Save adds it too).
    pub typed: String,
    /// The last add: (added, there already).
    pub said: Option<(usize, usize)>,
    pub filter: String,
    /// "Remove all" was pressed once: the question is shown.
    pub clearing: bool,
}

impl RowsInput {
    /// What is typed goes on the list.
    pub fn take_typed(&mut self, list: &mut Vec<String>, kind: Kind) {
        let typed = std::mem::take(&mut self.typed);
        if !typed.trim().is_empty() {
            self.said = Some(add_all(list, split(&typed, kind)));
        }
    }

    pub fn clear(&mut self) {
        *self = RowsInput::default();
    }
}

/// How a list is drawn.
pub struct ListLook<'a> {
    /// Its own name on the page (kept apart from the others'); never shown.
    pub id: &'a str,
    pub label: &'a str,
    pub hint: &'a str,
    pub kind: Kind,
    /// Given by the environment: its variable (None when only held) and the words on hover. No field, no remove.
    pub lock: Option<(Option<&'a str>, String)>,
}

/// The list: its label with the count, the field with Add (and what the last add did), a filter for many
/// rows, and the rows, scrolled inside from `ROWS_SEEN` on.
pub fn list_rows(ui: &mut Ui, list: &mut Vec<String>, input: &mut RowsInput, look: &ListLook, pal: &Pal) {
    let locked = look.lock.is_some();
    // The head: what it is and how many, and at the right the lock or "Remove all".
    ui.horizontal(|ui| {
        ui.set_min_height(20.0);
        let label = if list.is_empty() { look.label.to_string() } else { format!("{} · {}", look.label, list.len()) };
        ui.label(egui::RichText::new(label).font(font(12.5)).color(pal.subtle));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if let Some((var, tip)) = &look.lock {
                ui.scope(|ui| lock_and_var(ui, *var, pal)).response.on_hover_text(tip.as_str());
            } else if list.len() >= 2 && !input.clearing {
                let r = ui.add(egui::Label::new(egui::RichText::new(t("Remove all")).font(font(12.5)).color(pal.subtle)).sense(Sense::click()));
                if r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    input.clearing = true;
                }
            }
        });
    });
    if input.clearing && !locked {
        let what = tn(list.len(), "Take the 1 entry off the list?", "Take all {n} entries off the list?");
        match revoke_step(ui, t("Remove all"), &what, pal) {
            Some(true) => {
                list.clear();
                input.clear();
            }
            Some(false) => input.clearing = false,
            None => {}
        }
    }
    if !locked {
        typing(ui, list, input, look, pal);
    }
    if list.is_empty() {
        if locked {
            small(ui, t("Empty"), pal);
        }
        return;
    }
    ui.add_space(4.0);
    if list.len() >= FILTER_FROM {
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(egui::vec2(16.0, 16.0), Sense::hover());
            icons::draw(ui.painter(), r, Icon::Search, pal.subtle);
            ui.add(egui::TextEdit::singleline(&mut input.filter).id_salt(("list filter", look.id)).hint_text(t("Filter")).desired_width(ui.available_width().min(260.0)).font(font(13.0)).margin(Margin::symmetric(8, 4)));
        });
        ui.add_space(4.0);
    } else {
        input.filter.clear();
    }
    let want = input.filter.trim().to_lowercase();
    let shown: Vec<usize> = (0..list.len()).filter(|&i| want.is_empty() || list[i].to_lowercase().contains(&want)).collect();
    if shown.is_empty() {
        small(ui, t("Nothing matches the filter."), pal);
        return;
    }
    let mut gone = None;
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = ROW_GAP;
        ScrollArea::vertical().id_salt(("list rows", look.id)).max_height(ROWS_SEEN * (ROW_HIGH + ROW_GAP)).min_scrolled_height(ROWS_SEEN * (ROW_HIGH + ROW_GAP)).auto_shrink([false, true]).show_rows(ui, ROW_HIGH, shown.len(), |ui, range| {
        for &i in &shown[range] {
            let entry = &list[i];
            let (row, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), ROW_HIGH), Sense::hover());
            let p = ui.painter();
            p.rect_filled(row, CornerRadius::same(7), if resp.contains_pointer() { pal.hover } else { pal.raised });
            let room = row.width() - if locked { 20.0 } else { 50.0 };
            let f = if look.kind == Kind::Dns { mono(12.5) } else { font(13.5) };
            let shown_text = cut_middle(entry, |s| text_width(p, s, f.clone()) <= room);
            let cut = shown_text != *entry;
            let g = p.layout_no_wrap(shown_text, f, pal.text);
            p.galley(Pos2::new(row.min.x + 10.0, row.center().y - g.size().y / 2.0), g, pal.text);
            if cut {
                resp.on_hover_text(entry.as_str());
            }
            if !locked {
                let x = Rect::from_center_size(Pos2::new(row.max.x - 17.0, row.center().y), egui::vec2(26.0, 26.0));
                let cross = ui.interact(x, ui.scope_id().with(("take off", look.id, i)), Sense::click());
                icons::draw(ui.painter(), x.shrink(8.0), Icon::Close, if cross.hovered() { pal.danger } else { pal.subtle });
                if cross.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(t("Take off the list")).clicked() {
                    gone = Some(i);
                }
            }
        }
        });
    });
    if let Some(i) = gone {
        list.remove(i);
        input.said = None;
        input.clearing = false;
    }
}

/// The field and its Add button; Enter adds too, and a paste of several lines adds a row per entry.
fn typing(ui: &mut Ui, list: &mut Vec<String>, input: &mut RowsInput, look: &ListLook, pal: &Pal) {
    let id = egui::Id::unique(("list field", look.id));
    // (The one-line field would make a pasted list one line: a paste with line ends is taken here first.)
    if ui.memory(|m| m.has_focus(id)) {
        let many = |e: &egui::Event| matches!(e, egui::Event::Paste(s) if s.contains(['\n', '\r']));
        let pasted: Vec<String> = ui.input(|i| i.events.iter().filter(|e| many(e)).filter_map(|e| if let egui::Event::Paste(s) = e { Some(s.clone()) } else { None }).collect());
        if !pasted.is_empty() {
            ui.input_mut(|i| i.events.retain(|e| !many(e)));
            let mut said = (0, 0);
            for text in pasted {
                let (a, b) = add_all(list, split(&text, look.kind));
                said = (said.0 + a, said.1 + b);
            }
            input.said = Some(said);
        }
    }
    let row = egui::vec2(ui.available_width(), 34.0);
    ui.allocate_ui_with_layout(row, egui::Layout::right_to_left(egui::Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let pressed = ui.add_enabled_ui(!input.typed.trim().is_empty(), |ui| soft_button(ui, t("Add"), Some(Icon::Plus), pal, false)).inner.clicked();
        let before = input.typed.len();
        let typed = ui.add(egui::TextEdit::singleline(&mut input.typed).id(id).hint_text(look.hint).desired_width(f32::INFINITY).font(font(14.0)).margin(Margin::symmetric(10, 7)));
        if input.typed.len() != before {
            input.said = None;
        }
        let entered = typed.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if pressed || entered {
            input.take_typed(list, look.kind);
            // (Ready for the next one.)
            typed.request_focus();
        }
    });
    if let Some((added, there)) = input.said {
        let mut words = tn(added, "1 added.", "{n} added.");
        if there > 0 {
            words.push(' ');
            words.push_str(&tn(there, "1 was there already.", "{n} were there already."));
        }
        small(ui, &words, pal);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn a_paste_is_cut_per_line_and_comma_and_semicolon() {
        let pasted = "staff\r\n design ,ops;\n\n  \nsales\n";
        assert_eq!(split(pasted, Kind::Groups), rows(&["staff", "design", "ops", "sales"]));
        assert_eq!(split("alice, bob@example.com ;casey\ndrew", Kind::Names), rows(&["alice", "bob@example.com", "casey", "drew"]));
        assert!(split(" \n ,; \r\n", Kind::Names).is_empty(), "nothing but separators and spaces: nothing");
    }

    #[test]
    fn dns_keep_their_commas() {
        let pasted = "cn=staff,ou=groups,dc=example,dc=com\ncn=design,ou=groups,dc=example,dc=com; cn=ops,ou=groups,dc=example,dc=com\r\nsales, support\n";
        assert_eq!(split(pasted, Kind::Dns), rows(&["cn=staff,ou=groups,dc=example,dc=com", "cn=design,ou=groups,dc=example,dc=com", "cn=ops,ou=groups,dc=example,dc=com", "sales", "support"]));
        // (As the server's `ldap::member_groups` reads the stored text, its own examples.)
        assert_eq!(from_stored("staff; cn=b,dc=example,dc=com ;design,ops", Kind::Dns), rows(&["staff", "cn=b,dc=example,dc=com", "design", "ops"]));
        assert_eq!(from_stored(" cn=a,dc=example,dc=com ;cn=b,dc=example,dc=com; ", Kind::Dns), rows(&["cn=a,dc=example,dc=com", "cn=b,dc=example,dc=com"]));
        assert_eq!(from_stored("cn=a,dc=example,dc=com", Kind::Dns), rows(&["cn=a,dc=example,dc=com"]), "one group, commas and all");
    }

    #[test]
    fn doubles_and_empties_are_left_out_in_the_order_of_adding() {
        let mut list = rows(&["staff"]);
        assert_eq!(add_all(&mut list, split("Design\nSTAFF\n\nops\ndesign\nsales", Kind::Groups)), (3, 2));
        assert_eq!(list, rows(&["staff", "Design", "ops", "sales"]));
        let mut input = RowsInput { typed: " ops ; legal ".into(), ..Default::default() };
        input.take_typed(&mut list, Kind::Groups);
        assert_eq!((list.last().map(String::as_str), input.said, input.typed.as_str()), (Some("legal"), Some((1, 1)), ""));
        let mut dns = Vec::new();
        assert_eq!(add_all(&mut dns, split("cn=A,dc=example,dc=com\ncn=a,DC=example,dc=com", Kind::Dns)), (1, 1), "a DN in other capitals is the same one");
    }

    #[test]
    fn rows_go_back_to_the_stored_text() {
        // OIDC: as the server writes them ("staff, design"), and read back the same.
        let stored = "staff, design, ops";
        let r = from_stored(stored, Kind::Groups);
        assert_eq!(r, rows(&["staff", "design", "ops"]));
        assert_eq!(to_stored(&r, Kind::Groups), stored);
        assert!(from_stored("", Kind::Groups).is_empty() && to_stored(&[], Kind::Dns).is_empty());
        // LDAP: every row comes back whole, the DNs with their commas, the plain names apart.
        let r = rows(&["cn=staff,ou=groups,dc=example,dc=com", "sales", "cn=design,ou=groups,dc=example,dc=com"]);
        let text = to_stored(&r, Kind::Dns);
        assert_eq!(text, "cn=staff,ou=groups,dc=example,dc=com; sales; cn=design,ou=groups,dc=example,dc=com");
        assert_eq!(from_stored(&text, Kind::Dns), r);
        // Unchanged rows send the stored text as it is (a value of the environment is refused when it differs).
        assert_eq!(stored_or_joined(&rows(&["staff", "design"]), "staff,design", Kind::Dns), "staff,design");
        assert_eq!(stored_or_joined(&rows(&["staff"]), "staff,design", Kind::Dns), "staff");
        assert_eq!(stored_or_joined(&rows(&["staff", "design", "ops"]), "staff, design", Kind::Groups), "staff, design, ops");
    }

    #[test]
    fn a_long_entry_is_cut_in_its_middle() {
        let fits = |s: &str| s.chars().count() <= 11;
        assert_eq!(cut_middle("cn=short", fits), "cn=short");
        let cut = cut_middle("cn=design,ou=groups,dc=example,dc=com", fits);
        assert_eq!(cut, "cn=de…c=com");
        assert_eq!(cut.chars().count(), 11);
        assert_eq!(cut_middle("abcdef", |_| false), "…", "no room at all: only the mark");
    }
}
