//! Choosing words to copy in what is shown to read (plan 053): a drag over the text selects it, across the pieces
//! of one viewer (the blocks of a Markdown file, the lines of one side of a comparison, the names in a zip); a
//! double click takes a word, a triple click a whole piece, Ctrl/Cmd+C copies, Ctrl/Cmd+A takes all, a right click
//! on what is chosen offers "Copy". egui's own label selection can't do this: it copies only what is drawn (no "- "
//! before a list item, no tab between cells) and forgets a selection whose end has scrolled out of view.
//!
//! A viewer numbers its pieces in reading order and draws each through `Sheet::piece`; what is copied comes from
//! the viewer's own text (`copy_text`), so a piece that isn't drawn now still counts.

use crate::icons::Icon;
use crate::lang::t;
use crate::theme::Pal;
use eframe::egui::{self, text::CCursor, text_selection::CCursorRange, Color32, Galley, Id, Pos2, Rect, Response, Sense, Ui};
use std::sync::Arc;

/// "To the end of the piece": a piece shown shortened ("…") is copied whole when chosen to its end.
pub const END: usize = usize::MAX;

/// A place in a viewer's text: the piece (in reading order) and the character in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Default)]
pub struct Spot {
    pub piece: usize,
    pub ch: usize,
}

impl Spot {
    pub fn new(piece: usize, ch: usize) -> Self {
        Self { piece, ch }
    }
}

/// A piece's words as they are copied: what comes between it and the piece before (a line break, a tab), what
/// goes in front of it when it is taken from its start ("- " for a list item), and its text.
#[derive(Clone, Copy, Debug)]
pub struct Bit<'a> {
    pub sep: &'a str,
    pub lead: &'a str,
    pub text: &'a str,
}

/// The plain text from `a` to `b` (in either order). `bit` gives each piece's words; a piece it doesn't know
/// (None) is left out.
pub fn copy_text<'a>(a: Spot, b: Spot, mut bit: impl FnMut(usize) -> Option<Bit<'a>>) -> String {
    let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
    let mut out = String::new();
    for k in lo.piece..=hi.piece {
        let Some(bit) = bit(k) else { continue };
        let from = if k == lo.piece { lo.ch } else { 0 };
        let to = if k == hi.piece { hi.ch } else { END };
        if k > lo.piece {
            if !out.is_empty() {
                out.push_str(bit.sep);
            }
            out.push_str(bit.lead);
        } else if from == 0 {
            out.push_str(bit.lead);
        }
        out.push_str(chars(bit.text, from, to));
    }
    out
}

/// The characters `from..to` of a text (cut to its length).
pub fn chars(text: &str, from: usize, to: usize) -> &str {
    let at = |n: usize| text.char_indices().nth(n).map(|(i, _)| i).unwrap_or(text.len());
    let (a, b) = (at(from), if to == END { text.len() } else { at(to) });
    if a >= b {
        ""
    } else {
        &text[a..b]
    }
}

/// The word around character `at` (letters, digits and "_"); a character that is none of these alone.
pub fn word_at(text: &str, at: usize) -> (usize, usize) {
    let cs: Vec<char> = text.chars().collect();
    if cs.is_empty() {
        return (0, 0);
    }
    let at = at.min(cs.len() - 1);
    let word = |c: char| c.is_alphanumeric() || c == '_';
    if !word(cs[at]) {
        return (at, at + 1);
    }
    let (mut a, mut b) = (at, at + 1);
    while a > 0 && word(cs[a - 1]) {
        a -= 1;
    }
    while b < cs.len() && word(cs[b]) {
        b += 1;
    }
    (a, b)
}

/// A piece drawn this frame and where (for finding the place under the pointer while dragging).
#[derive(Clone)]
struct Seen {
    piece: usize,
    at: Pos2,
    galley: Arc<Galley>,
    /// The part of it that can be seen.
    clip: Rect,
}

/// What a viewer's selection keeps from frame to frame.
#[derive(Clone, Default)]
struct Kept {
    /// Where the selection began (None: nothing is selected).
    anchor: Option<Spot>,
    /// Where it ends now: what moves with the pointer.
    head: Spot,
    dragging: bool,
}

/// The selection of one viewer while it is drawn: `begin`, then `piece` for each piece of text, then `end`.
pub struct Sheet {
    id: Id,
    pal: Pal,
    kept: Kept,
    seen: Vec<Seen>,
    /// A press landed on one of the pieces this frame.
    pressed_here: bool,
    hovered: bool,
    copy_asked: bool,
}

fn char_count(g: &Galley) -> usize {
    g.end().index.0
}

/// The spot under `pos` in a piece drawn at `at` (its end is END, so a shortened piece copies whole).
fn spot_in(piece: usize, galley: &Galley, at: Pos2, pos: Pos2) -> Spot {
    let c = galley.cursor_from_pos(pos - at).index.0;
    Spot::new(piece, if c >= char_count(galley) { END } else { c })
}

/// Where the pointer is in the text, from the pieces drawn: in a piece; level with some (the nearest sideways);
/// below some (the end of the last above); or above them all (the start of the first).
fn spot_near(seen: &[Seen], p: Pos2) -> Option<Spot> {
    if let Some(s) = seen.iter().find(|s| s.clip.contains(p)) {
        return Some(spot_in(s.piece, &s.galley, s.at, p));
    }
    let level = seen.iter().filter(|s| s.clip.y_range().contains(p.y)).min_by(|a, b| a.clip.distance_to_pos(p).total_cmp(&b.clip.distance_to_pos(p)));
    if let Some(s) = level {
        return Some(spot_in(s.piece, &s.galley, s.at, p));
    }
    if let Some(s) = seen.iter().filter(|s| s.clip.max.y <= p.y).max_by_key(|s| s.piece) {
        return Some(Spot::new(s.piece, END));
    }
    seen.iter().min_by_key(|s| s.piece).map(|s| Spot::new(s.piece, 0))
}

impl Sheet {
    pub fn begin(ui: &Ui, id: Id, pal: Pal) -> Self {
        let kept = ui.ctx().data(|d| d.get_temp::<Kept>(id)).unwrap_or_default();
        Self { id, pal, kept, seen: Vec::new(), pressed_here: false, hovered: false, copy_asked: false }
    }

    /// What is selected, in reading order (None: nothing, or an empty selection).
    pub fn range(&self) -> Option<(Spot, Spot)> {
        let a = self.kept.anchor?;
        let b = self.kept.head;
        (a != b).then(|| if a <= b { (a, b) } else { (b, a) })
    }

    /// The characters of `piece` (of `n`) that are selected.
    fn part_of(&self, piece: usize, n: usize) -> Option<(usize, usize)> {
        let (lo, hi) = self.range()?;
        if piece < lo.piece || piece > hi.piece {
            return None;
        }
        let from = if piece == lo.piece { lo.ch.min(n) } else { 0 };
        let to = if piece == hi.piece { hi.ch.min(n) } else { n };
        (from < to).then_some((from, to))
    }

    /// Draws one piece of text at `at`, the selected part marked in the theme's selection colour, and answers the
    /// pointer on it. The answer (None when the piece can't be seen) can be asked about a click, for a link.
    pub fn piece(&mut self, ui: &mut Ui, piece: usize, at: Pos2, galley: Arc<Galley>, color: Color32) -> Option<Response> {
        let clip = ui.clip_rect();
        self.piece_in(ui, piece, at, galley, color, clip)
    }

    /// The same, drawn only inside `clip` (a column of its own).
    pub fn piece_in(&mut self, ui: &mut Ui, piece: usize, at: Pos2, galley: Arc<Galley>, color: Color32, clip: Rect) -> Option<Response> {
        let rect = Rect::from_min_size(at, galley.size());
        let shown = rect.intersect(clip);
        let mut painted = galley.clone();
        // (Marked only where it can be seen: marking copies the laid-out text.)
        if let Some((from, to)) = self.part_of(piece, char_count(&galley)).filter(|_| shown.is_positive()) {
            egui::text_selection::visuals::paint_text_selection(&mut painted, ui.visuals(), &CCursorRange::two(CCursor::new(from), CCursor::new(to)), None);
        }
        ui.painter().with_clip_rect(clip).galley(at, painted, color);
        if !shown.is_positive() {
            return None;
        }
        // (A finger scrolls; long-press selection is left to later.)
        let touch = ui.input(|i| i.has_touch_screen());
        let resp = ui.interact(shown, self.id.with(piece), if touch { Sense::click() } else { Sense::click_and_drag() });
        self.seen.push(Seen { piece, at, galley: galley.clone(), clip: shown });
        if resp.hovered() {
            self.hovered = true;
            ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
        }
        let pos = ui.input(|i| i.pointer.interact_pos());
        let (pressed, secondary) = ui.input(|i| (i.pointer.primary_pressed(), i.pointer.secondary_pressed()));
        if let Some(pos) = pos.filter(|_| resp.hovered() || resp.is_pointer_button_down_on()) {
            let spot = spot_in(piece, &galley, at, pos);
            if pressed && !touch {
                self.pressed_here = true;
                let shift = ui.input(|i| i.modifiers.shift);
                if !(shift && self.kept.anchor.is_some()) {
                    self.kept.anchor = Some(spot);
                }
                self.kept.head = spot;
                self.kept.dragging = true;
                // Only one selection answers Ctrl+C: egui's own labels let theirs go, a field its cursor.
                ui.ctx().plugin::<egui::text_selection::LabelSelectionState>().lock().clear_selection();
                if let Some(f) = ui.memory(|m| m.focused()) {
                    ui.memory_mut(|m| m.surrender_focus(f));
                }
            }
            if secondary {
                self.pressed_here = true;
            }
            if resp.triple_clicked() {
                self.kept.anchor = Some(Spot::new(piece, 0));
                self.kept.head = Spot::new(piece, END);
            } else if resp.double_clicked() {
                let c = if spot.ch == END { char_count(&galley).saturating_sub(1) } else { spot.ch };
                let (a, b) = word_at(galley.text(), c);
                self.kept.anchor = Some(Spot::new(piece, a));
                self.kept.head = Spot::new(piece, b);
            }
        }
        // A right click on what is selected: "Copy".
        if self.part_of(piece, char_count(&galley)).is_some() {
            let pal = self.pal;
            let mut asked = false;
            resp.context_menu(|ui| {
                asked = crate::widgets::menu_row(ui, Icon::Copy, t("Copy"), &pal, false);
            });
            self.copy_asked |= asked;
        }
        Some(resp)
    }

    /// After the pieces: the drag follows the pointer (scrolling when it leaves the view), a press elsewhere lets
    /// the selection go, and the keys are answered. `last` is the last piece there is (for Ctrl/Cmd+A); `copy`
    /// makes the text between two spots. True when something was copied.
    pub fn end(mut self, ui: &Ui, last: Option<usize>, copy: impl FnOnce(Spot, Spot) -> String) -> bool {
        let ctx = ui.ctx().clone();
        let (pos, down, pressed) = ctx.input(|i| (i.pointer.interact_pos(), i.pointer.primary_down(), i.pointer.any_pressed()));
        if self.kept.dragging {
            if !down {
                self.kept.dragging = false;
            } else if let Some(p) = pos {
                if let Some(s) = spot_near(&self.seen, p) {
                    if s != self.kept.head {
                        self.kept.head = s;
                        ctx.request_repaint();
                    }
                }
                // Past the top or the bottom of the view: it scrolls that way, faster the further out.
                let view = ui.clip_rect();
                let out = if p.y < view.min.y { view.min.y - p.y } else if p.y > view.max.y { view.max.y - p.y } else { 0.0 };
                if out != 0.0 {
                    ui.scroll_with_delta(egui::vec2(0.0, out.clamp(-60.0, 60.0) * 0.5));
                    ctx.request_repaint();
                }
            }
        }
        // (A press in a menu or a dialog over it leaves the selection be: that may be its own "Copy".)
        let on_this_layer = pos.and_then(|p| ctx.layer_id_at(p)).is_none_or(|l| l == ui.layer_id());
        if pressed && !self.pressed_here && on_this_layer {
            self.kept = Kept::default();
        }
        let free = !ctx.text_edit_focused();
        let (copy_key, all_key, escape) = ctx.input(|i| (i.events.iter().any(|e| matches!(e, egui::Event::Copy | egui::Event::Cut)), i.events.iter().any(|e| matches!(e, egui::Event::Key { key: egui::Key::A, pressed: true, modifiers, .. } if modifiers.command)), i.key_pressed(egui::Key::Escape)));
        if escape {
            self.kept.anchor = None;
        }
        if all_key && free && (self.hovered || self.kept.anchor.is_some()) {
            if let Some(last) = last {
                self.kept.anchor = Some(Spot::new(0, 0));
                self.kept.head = Spot::new(last, END);
                ctx.request_repaint();
            }
        }
        let mut copied = false;
        if (self.copy_asked || (copy_key && free)) && self.range().is_some() {
            if let Some((a, b)) = self.range() {
                let text = copy(a, b);
                if !text.is_empty() {
                    ctx.copy_text(text);
                    copied = true;
                }
            }
        }
        let id = self.id;
        ctx.data_mut(|d| d.insert_temp(id, self.kept));
        copied
    }
}

/// One text on its own that can be selected and copied whole or in part (`whole`: what it says in full, when
/// the galley shows it shortened).
pub fn one(ui: &mut Ui, id: Id, at: Pos2, galley: Arc<Galley>, color: Color32, whole: &str, pal: Pal) -> Option<Response> {
    let mut sheet = Sheet::begin(ui, id, pal);
    let resp = sheet.piece(ui, 0, at, galley, color);
    sheet.end(ui, Some(0), |a, b| copy_text(a, b, |_| Some(Bit { sep: "", lead: "", text: whole })));
    resp
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_cut_by_characters() {
        assert_eq!(chars("héllo", 1, 3), "él");
        assert_eq!(chars("héllo", 3, END), "lo");
        assert_eq!(chars("héllo", 4, 2), "");
        assert_eq!(chars("hé", 0, 99), "hé");
    }

    #[test]
    fn a_word_is_found_around_a_character() {
        assert_eq!(word_at("one two_three, four", 6), (4, 13));
        assert_eq!(word_at("one two", 3), (3, 4));
        assert_eq!(word_at("", 0), (0, 0));
    }

    #[test]
    fn lines_are_copied_across_rows_in_either_order() {
        let lines = ["first line", "second", "third line"];
        let bit = |k: usize| lines.get(k).map(|l| Bit { sep: "\n", lead: "", text: l });
        assert_eq!(copy_text(Spot::new(0, 6), Spot::new(2, 5), bit), "line\nsecond\nthird");
        assert_eq!(copy_text(Spot::new(2, 5), Spot::new(0, 6), bit), "line\nsecond\nthird");
        assert_eq!(copy_text(Spot::new(1, 0), Spot::new(1, END), bit), "second");
        // From the end of a line: the next ones without an empty line in front.
        assert_eq!(copy_text(Spot::new(0, END), Spot::new(1, 3), bit), "sec");
    }
}
