//! Finding words in a text file, where the page shows one itself (the viewer, `pages.rs`, and the editor,
//! `textedit.rs`): what is typed, as plain text, whatever the capitals unless "Match case" is on. The bar
//! at the top of the text, the marks on what was found (behind the text, on the rows that can be seen), and
//! going from one to the next. Places are counted in characters, as egui's cursors count them.
//! (Replacing would go here too: `Find::current` is what would be replaced, `find_all` the rest.)

use crate::icons::{self, Icon};
use crate::lang::{t, tf};
use crate::theme::{font, Pal};
use crate::widgets::{icon_button, text_width};
use eframe::egui::{self, Align2, CornerRadius, Galley, Margin, Pos2, Rect, RichText, Sense, Shape, Stroke, StrokeKind, Ui};

/// More than this many aren't looked for (the count then says "or more").
pub const MOST: usize = 10_000;

/// A character in small letters, one for one (so places stay the same).
fn small(c: char) -> char {
    if c.is_ascii() {
        c.to_ascii_lowercase()
    } else {
        c.to_lowercase().next().unwrap_or(c)
    }
}

/// Where `query` is in `text`, in characters, from the start; none inside another. At most `MOST`.
pub fn find_all(text: &str, query: &str, case: bool) -> Vec<usize> {
    if query.is_empty() {
        return Vec::new();
    }
    if case {
        return places(text, query);
    }
    let text: String = text.chars().map(small).collect();
    let query: String = query.chars().map(small).collect();
    places(&text, &query)
}

/// The standard search's byte places, counted over into characters on the way.
fn places(text: &str, query: &str) -> Vec<usize> {
    let mut hits = Vec::new();
    let (mut chars, mut bytes) = (0, 0);
    for (b, _) in text.match_indices(query).take(MOST) {
        chars += text[bytes..b].chars().count();
        bytes = b;
        hits.push(chars);
    }
    hits
}

/// The first of `hits` at `from` or after it; the first of all when there is none (it goes round).
pub fn after(hits: &[usize], from: usize) -> usize {
    let i = hits.partition_point(|h| *h < from);
    if i < hits.len() {
        i
    } else {
        0
    }
}

/// `step` on from `at` among `n`, going round at both ends.
pub fn stepped(at: usize, n: usize, step: i32) -> usize {
    if n == 0 {
        return 0;
    }
    (at as i64 + step as i64).rem_euclid(n as i64) as usize
}

/// What a key did to the bar.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum KeyDid {
    Nothing,
    /// Ctrl+F (Cmd+F on a Mac): the bar opened, or its field took the focus again.
    Opened,
    /// Enter, Shift+Enter, F3, Shift+F3: to the next or the one before.
    Stepped,
    /// Esc: the bar closed.
    Closed,
}

/// Looking for words in one text.
#[derive(Default)]
pub struct Find {
    pub open: bool,
    pub query: String,
    /// Capitals count.
    pub case: bool,
    /// Where each find starts, in characters; each `len` characters long.
    pub hits: Vec<usize>,
    pub len: usize,
    /// The find that is shown.
    pub at: usize,
    /// Where looking starts when the words change (the cursor, or the find shown last).
    pub from: usize,
    /// What `hits` was made from: a mark of the text, the words, the capitals.
    made_from: Option<(u64, String, bool)>,
    /// The field takes the focus at the next frame.
    focus: bool,
    /// The field gives the focus up at the next frame (finding was ended with Esc).
    leave: bool,
    /// The find shown is to be scrolled to (and, in the editor, chosen).
    pub go: bool,
}

/// The field's id; `salt` tells the viewer's from the editor's.
fn field_id(salt: &str) -> egui::Id {
    egui::Id::unique(("find-field", salt))
}

impl Find {
    /// Opens the bar (or gives its field the focus again), looking from `from`.
    pub fn open_at(&mut self, from: usize) {
        // (Open is: there are words to find. The field is always there, in the view's top line.)
        self.open = !self.query.is_empty();
        self.focus = true;
        self.from = from;
        // (Made again, so what is there is gone to.)
        self.made_from = None;
    }

    pub fn close(&mut self) {
        self.open = false;
        self.query.clear();
        self.leave = true;
        self.focus = false;
        self.go = false;
    }

    /// The find shown: its first character and the one after its last.
    pub fn current(&self) -> Option<(usize, usize)> {
        self.hits.get(self.at).map(|s| (*s, s + self.len))
    }

    /// Finds again when the text (`mark` tells it), the words or "Match case" changed. When the words or
    /// "Match case" changed, the find at `from` or after it is gone to; when only the text did, it is
    /// shown without moving there (the person is typing in the text).
    pub fn refresh(&mut self, text: &str, mark: u64) {
        let asked = match &self.made_from {
            Some((m, q, c)) if *m == mark && *q == self.query && *c == self.case => return,
            Some((_, q, c)) => *q != self.query || *c != self.case,
            None => true,
        };
        self.hits = find_all(text, &self.query, self.case);
        self.len = self.query.chars().count();
        self.at = after(&self.hits, self.from);
        if asked {
            self.go = !self.hits.is_empty();
        }
        self.made_from = Some((mark, self.query.clone(), self.case));
    }

    /// To the next (1) or the one before (-1).
    pub fn step(&mut self, step: i32) {
        if self.hits.is_empty() {
            return;
        }
        self.at = stepped(self.at, self.hits.len(), step);
        self.from = self.hits[self.at];
        self.go = true;
    }

    /// The keys of finding, before anything else takes them: Ctrl+F opens, and while it is open, Esc
    /// closes, Enter and F3 go to the next (with Shift: the one before; Enter only in the field).
    pub fn keys(&mut self, ctx: &egui::Context, salt: &str) -> KeyDid {
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::F)) {
            let from = self.from;
            self.open_at(from);
            return KeyDid::Opened;
        }
        // (Esc in the empty field too: the cursor goes back to the text, and the view stays.)
        let in_field = ctx.memory(|m| m.has_focus(field_id(salt)));
        if !self.open && !in_field {
            return KeyDid::Nothing;
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            self.close();
            return KeyDid::Closed;
        }
        let shift = egui::Modifiers::SHIFT;
        let (back, next) = ctx.input_mut(|i| {
            let back = i.consume_key(shift, egui::Key::F3) || (in_field && i.consume_key(shift, egui::Key::Enter));
            let next = i.consume_key(egui::Modifiers::NONE, egui::Key::F3) || (in_field && i.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
            (back, next)
        });
        if back || next {
            self.step(if back { -1 } else { 1 });
            return KeyDid::Stepped;
        }
        KeyDid::Nothing
    }

    /// How wide `inline` is, so a top line can leave it room.
    pub fn inline_width(&self, tight: bool) -> f32 {
        let field = if tight { 96.0 } else { 220.0 } + 8.0;
        let found = if self.query.is_empty() { 0.0 } else { 3.0 * 44.0 + if tight { 0.0 } else { 92.0 } };
        field + found
    }

    /// Whether the person is finding or about to: words typed, or the cursor in the field (or on its way there).
    /// A very narrow top line shows a button until then, and the field in place of its other buttons after.
    pub fn wanted(&self, ctx: &egui::Context, salt: &str) -> bool {
        self.open || self.focus || ctx.memory(|m| m.has_focus(field_id(salt)))
    }

    /// The field in a view's top line, laid out from the right: always there, and once words are typed, how
    /// many were found, "Match case", the one before and the next. `hint` is what the empty field says;
    /// `tight`: little room (a narrow field, no count).
    pub fn inline(&mut self, ui: &mut Ui, salt: &str, hint: &str, pal: &Pal, tight: bool) {
        let mut pressed = false;
        let id = field_id(salt);
        let edit = egui::TextEdit::singleline(&mut self.query)
            .id(id)
            .hint_text(RichText::new(hint).color(pal.faint))
            .font(font(13.5))
            .desired_width(if tight { 96.0 } else { 220.0 })
            .margin(Margin { left: 32, right: 10, top: 8, bottom: 8 });
        let r = ui.add(edit);
        icons::draw(ui.painter(), Rect::from_min_size(Pos2::new(r.rect.min.x + 10.0, r.rect.center().y - 7.5), egui::vec2(15.0, 15.0)), Icon::Search, pal.faint);
        // (The field first, at the right: it stays where it is when the rest shows beside it.)
        let finding = !self.query.is_empty();
        if finding {
            let some = !self.hits.is_empty();
            if icon_button(ui, Icon::Down, t("The next one (Enter)"), pal, false, some).clicked() {
                self.step(1);
                pressed = true;
            }
            if icon_button(ui, Icon::Up, t("The one before (Shift+Enter)"), pal, false, some).clicked() {
                self.step(-1);
                pressed = true;
            }
            if case_button(ui, self.case, pal).clicked() {
                self.case = !self.case;
                pressed = true;
            }
            if !tight {
                // The count has room for the widest it says, so nothing beside it moves while going from one to the next.
                let count_font = font(12.5);
                let (words, ink) = if self.hits.is_empty() {
                    (t("No matches").to_string(), pal.danger)
                } else if self.hits.len() >= MOST {
                    (tf("{at} of {n}+", &[("at", &(self.at + 1)), ("n", &MOST)]), pal.subtle)
                } else {
                    (tf("{at} of {n}", &[("at", &(self.at + 1)), ("n", &self.hits.len())]), pal.subtle)
                };
                let count_width = [t("No matches"), tf("{at} of {n}", &[("at", &888), ("n", &888)]).as_str(), words.as_str()].iter().map(|w| text_width(ui.painter(), w, count_font.clone())).fold(0.0, f32::max) + 8.0;
                let (slot, _) = ui.allocate_exact_size(egui::vec2(count_width, 30.0), Sense::hover());
                ui.painter().text(Pos2::new(slot.min.x + 4.0, slot.center().y), Align2::LEFT_CENTER, words, count_font, ink);
            }
        }
        if std::mem::take(&mut self.leave) {
            r.surrender_focus();
        } else if std::mem::take(&mut self.focus) {
            r.request_focus();
            // The words that are there are chosen, so typing takes their place.
            let mut state = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
            let at = egui::text::CCursor::new;
            state.cursor.set_char_range(Some(egui::text::CCursorRange::two(at(0), at(self.query.chars().count()))));
            egui::TextEdit::store_state(ui.ctx(), id, state);
        } else if pressed {
            // (After a button, the field has the focus again, so Enter goes on to the next.)
            r.request_focus();
        }
        self.open = !self.query.is_empty();
        if !self.open {
            self.go = false;
        }
    }

    /// The marks on what was found, on the rows of `galley` (drawn at `at`) that are inside `clip`; the find
    /// shown stronger. Shapes to put behind the text.
    pub fn marks(&self, galley: &Galley, at: Pos2, clip: Rect, pal: &Pal) -> Vec<Shape> {
        let mut out = Vec::new();
        if !self.open || self.hits.is_empty() {
            return out;
        }
        let soft = pal.accent.gamma_multiply(if pal.dark { 0.28 } else { 0.22 });
        let strong = pal.accent.gamma_multiply(if pal.dark { 0.6 } else { 0.45 });
        let mut chars = 0usize;
        for row in &galley.rows {
            let top = at.y + row.pos.y;
            let height = row.row.size.y;
            if top > clip.bottom() {
                break;
            }
            let n = row.row.glyphs.len();
            if top + height >= clip.top() {
                let from = self.hits.partition_point(|h| h + self.len <= chars);
                for (i, start) in self.hits.iter().enumerate().skip(from).take_while(|(_, h)| **h < chars + n.max(1)) {
                    let a = start.saturating_sub(chars);
                    let b = (start + self.len).min(chars + n) - chars;
                    let x = |c: usize| at.x + row.pos.x + row.row.x_offset(egui::text::CharIndex(c));
                    let r = Rect::from_min_max(Pos2::new(x(a), top), Pos2::new(x(b).max(x(a) + 3.0), top + height)).expand2(egui::vec2(1.0, 0.0));
                    // (A long line: only the ones that can be seen.)
                    if r.max.x < clip.min.x || r.min.x > clip.max.x {
                        continue;
                    }
                    if i == self.at {
                        out.push(Shape::rect_filled(r, CornerRadius::same(3), strong));
                        out.push(Shape::rect_stroke(r, CornerRadius::same(3), Stroke::new(1.0, pal.accent), StrokeKind::Outside));
                    } else {
                        out.push(Shape::rect_filled(r, CornerRadius::same(3), soft));
                    }
                }
            }
            chars += n + row.ends_with_newline as usize;
        }
        out
    }

    /// Where the find shown is, in `galley` drawn at `at` (to scroll to).
    pub fn place(&self, galley: &Galley, at: Pos2) -> Option<Rect> {
        let (start, end) = self.current()?;
        let a = galley.pos_from_cursor(egui::text::CCursor::new(start));
        let b = galley.pos_from_cursor(egui::text::CCursor::new(end));
        Some(a.union(b).translate(at.to_vec2()))
    }
}

/// "Match case": "Aa", lit while on.
fn case_button(ui: &mut Ui, on: bool, pal: &Pal) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(egui::vec2(32.0, 32.0), Sense::click());
    if on {
        ui.painter().rect_filled(r, CornerRadius::same(8), pal.accent_soft);
    } else if resp.hovered() {
        ui.painter().rect_filled(r, CornerRadius::same(8), pal.hover);
    }
    let ink = if on {
        pal.accent
    } else if resp.hovered() {
        pal.text
    } else {
        pal.subtle
    };
    ui.painter().text(r.center(), Align2::CENTER_CENTER, "Aa", font(13.0), ink);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(if on { t("Match case: on") } else { t("Match case") })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_whatever_the_capitals_unless_asked() {
        let text = "Beans, beans and BEANS.";
        assert_eq!(find_all(text, "beans", false), vec![0, 7, 17]);
        assert_eq!(find_all(text, "beans", true), vec![7]);
        assert_eq!(find_all(text, "BEANS", true), vec![17]);
        assert_eq!(find_all(text, "peas", false), Vec::<usize>::new());
    }

    #[test]
    fn nothing_for_empty_words() {
        assert!(find_all("anything", "", false).is_empty());
        assert!(find_all("anything", "", true).is_empty());
        assert!(find_all("", "a", false).is_empty());
    }

    #[test]
    fn places_are_characters_not_bytes() {
        // "é", "ü" and "日本" take more than one byte each.
        let text = "café über 日本 Café ÜBER";
        assert_eq!(find_all(text, "über", false), vec![5, 18]);
        assert_eq!(find_all(text, "über", true), vec![5]);
        assert_eq!(find_all(text, "café", false), vec![0, 13]);
        assert_eq!(find_all(text, "本", true), vec![11]);
        assert_eq!(find_all(text, "本", false), vec![11]);
        // A capital whose small letter is more than one character still counts as one.
        assert_eq!(find_all("xİy", "y", false), vec![2]);
        assert_eq!(find_all("xİy", "i", false), vec![1]);
        assert_eq!(find_all("Straße STRASSE", "straße", false), vec![0]);
    }

    #[test]
    fn finds_do_not_overlap() {
        assert_eq!(find_all("aaaa", "aa", false), vec![0, 2]);
        assert_eq!(find_all("aaaa", "aa", true), vec![0, 2]);
        assert_eq!(find_all("aaa", "aa", false), vec![0]);
        assert_eq!(find_all("abababa", "aba", false), vec![0, 4]);
    }

    #[test]
    fn counts_stop_at_the_most() {
        let text = "a".repeat(MOST + 50);
        assert_eq!(find_all(&text, "a", false).len(), MOST);
        assert_eq!(find_all(&text, "a", true).len(), MOST);
    }

    #[test]
    fn going_round_at_both_ends() {
        assert_eq!(stepped(0, 3, 1), 1);
        assert_eq!(stepped(2, 3, 1), 0);
        assert_eq!(stepped(0, 3, -1), 2);
        assert_eq!(stepped(1, 3, -1), 0);
        assert_eq!(stepped(0, 0, 1), 0);
        assert_eq!(stepped(0, 1, -1), 0);
    }

    #[test]
    fn looking_starts_at_the_cursor_and_goes_round() {
        let hits = [3, 10, 20];
        assert_eq!(after(&hits, 0), 0);
        assert_eq!(after(&hits, 3), 0);
        assert_eq!(after(&hits, 4), 1);
        assert_eq!(after(&hits, 20), 2);
        assert_eq!(after(&hits, 21), 0);
        assert_eq!(after(&[], 5), 0);
    }

    #[test]
    fn found_again_only_when_something_changed() {
        let mut f = Find::default();
        f.open_at(0);
        f.query = "bean".into();
        f.refresh("a bean, a Bean", 1);
        assert_eq!(f.hits, vec![2, 10]);
        assert!(f.go, "new words go to the first find");
        assert_eq!(f.current(), Some((2, 6)));
        f.go = false;
        f.step(1);
        assert_eq!(f.current(), Some((10, 14)));
        f.step(1);
        assert_eq!(f.current(), Some((2, 6)), "after the last comes the first");
        f.step(-1);
        assert_eq!(f.at, 1);
        f.go = false;
        // The same text and words: nothing is made again.
        f.refresh("a bean, a Bean", 1);
        assert!(!f.go);
        // The text changed (typed in): the finds follow, without going anywhere.
        f.refresh("bean a bean, a Bean", 2);
        assert_eq!(f.hits, vec![0, 7, 15]);
        assert!(!f.go);
        // Match case: made again, and gone to.
        f.case = true;
        f.refresh("bean a bean, a Bean", 2);
        assert_eq!(f.hits, vec![0, 7]);
        assert!(f.go);
    }
}
