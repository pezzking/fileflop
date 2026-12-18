//! Two text files side by side, with the lines that differ marked: the whole window, like the text editor.

use crate::app::FileflopApp;
use crate::icons::Icon;
use crate::lang::{t, tf};
use crate::model::Entry;
use crate::net;
use crate::select;
use crate::theme::{self, display, font, mono};
use crate::widgets::*;
use eframe::egui::{self, Align, Align2, CornerRadius, Layout, Pos2, Rect, RichText, ScrollArea, Sense, Ui};
use fileflop_shared::api::{TextToEdit, TEXT_EDIT_MOST};

/// A character of a line as it is shown (a tab as four spaces) to that of the line itself.
fn unshown(line: &str, at: usize) -> usize {
    if at == select::END {
        return at;
    }
    let mut shown = 0;
    for (i, c) in line.chars().enumerate() {
        let w = if c == '\t' { 4 } else { 1 };
        if shown + w > at {
            return if at - shown >= 2 { i + 1 } else { i };
        }
        shown += w;
    }
    line.chars().count()
}

/// How far apart two texts may be for the line-by-line comparison (in lines that differ): beyond it
/// the middle is shown as all taken out and all put in.
const MOST_APART: i32 = 1500;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Op {
    Same,
    /// Only in the left text.
    Del,
    /// Only in the right text.
    Ins,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum RowKind {
    Same,
    Changed,
    OnlyLeft,
    OnlyRight,
}

/// One row of the view: the line at the left and the line at the right (their indexes), if there is one.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Row {
    left: Option<usize>,
    right: Option<usize>,
    kind: RowKind,
}

pub struct Compare {
    names: [String; 2],
    texts: [Option<Vec<String>>; 2],
    failed: Option<String>,
    rows: Vec<Row>,
    /// The first row of every run of rows that differ.
    blocks: Vec<usize>,
    at: usize,
    /// The row to scroll to.
    jump: Option<usize>,
    /// How far long lines are moved to the left.
    shift: f32,
    compared: bool,
}

fn mark_of(line: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    line.hash(&mut h);
    h.finish()
}

/// The shortest way from `a` to `b`, line by line (Myers); None when they are further apart than `MOST_APART`.
fn steps(a: &[u64], b: &[u64]) -> Option<Vec<Op>> {
    let (n, m) = (a.len() as i32, b.len() as i32);
    if n == 0 {
        return Some(vec![Op::Ins; m as usize]);
    }
    if m == 0 {
        return Some(vec![Op::Del; n as usize]);
    }
    let cap = MOST_APART.min(n + m);
    let off = cap + 1;
    let mut v = vec![0i32; (2 * cap + 3) as usize];
    let mut trace: Vec<Vec<i32>> = Vec::new();
    let mut found = None;
    'all: for d in 0..=cap {
        trace.push(v[(off - d) as usize..=(off + d) as usize].to_vec());
        let mut k = -d;
        while k <= d {
            let i = (off + k) as usize;
            let mut x = if k == -d || (k != d && v[i - 1] < v[i + 1]) { v[i + 1] } else { v[i - 1] + 1 };
            let mut y = x - k;
            while x < n && y < m && a[x as usize] == b[y as usize] {
                x += 1;
                y += 1;
            }
            v[i] = x;
            if x >= n && y >= m {
                found = Some(d);
                break 'all;
            }
            k += 2;
        }
    }
    let last = found?;
    let (mut x, mut y) = (n, m);
    let mut ops = Vec::with_capacity((n + m) as usize);
    for d in (1..=last).rev() {
        let t = &trace[d as usize];
        let get = |k: i32| t[(k + d) as usize];
        let k = x - y;
        let from = if k == -d || (k != d && get(k - 1) < get(k + 1)) { k + 1 } else { k - 1 };
        let (px, py) = (get(from), get(from) - from);
        while x > px && y > py {
            ops.push(Op::Same);
            x -= 1;
            y -= 1;
        }
        if x == px {
            ops.push(Op::Ins);
            y -= 1;
        } else {
            ops.push(Op::Del);
            x -= 1;
        }
    }
    while x > 0 && y > 0 {
        ops.push(Op::Same);
        x -= 1;
        y -= 1;
    }
    ops.reverse();
    Some(ops)
}

/// The rows of the view, and where each run of differing rows begins.
fn rows_of(a: &[String], b: &[String]) -> (Vec<Row>, Vec<usize>) {
    let (ha, hb): (Vec<u64>, Vec<u64>) = (a.iter().map(|l| mark_of(l)).collect(), b.iter().map(|l| mark_of(l)).collect());
    // What both begin and end with needs no comparing.
    let head = ha.iter().zip(&hb).take_while(|(x, y)| x == y).count();
    let tail = ha[head..].iter().rev().zip(hb[head..].iter().rev()).take_while(|(x, y)| x == y).count();
    let (ma, mb) = (&ha[head..ha.len() - tail], &hb[head..hb.len() - tail]);
    let middle = steps(ma, mb).unwrap_or_else(|| [vec![Op::Del; ma.len()], vec![Op::Ins; mb.len()]].concat());
    let ops = [vec![Op::Same; head], middle, vec![Op::Same; tail]].concat();
    let (mut rows, mut blocks) = (Vec::new(), Vec::new());
    let (mut i, mut j) = (0, 0);
    let mut at = 0;
    while at < ops.len() {
        if ops[at] == Op::Same {
            rows.push(Row { left: Some(i), right: Some(j), kind: RowKind::Same });
            i += 1;
            j += 1;
            at += 1;
            continue;
        }
        let run = ops[at..].iter().take_while(|o| **o != Op::Same).count();
        let dels = ops[at..at + run].iter().filter(|o| **o == Op::Del).count();
        let ins = run - dels;
        blocks.push(rows.len());
        for n in 0..dels.max(ins) {
            let (left, right) = ((n < dels).then_some(i + n), (n < ins).then_some(j + n));
            let kind = match (left, right) {
                (Some(_), Some(_)) => RowKind::Changed,
                (Some(_), None) => RowKind::OnlyLeft,
                _ => RowKind::OnlyRight,
            };
            rows.push(Row { left, right, kind });
        }
        i += dels;
        j += ins;
        at += run;
    }
    (rows, blocks)
}

/// Where two lines differ: the characters they begin with alike, and end with alike.
fn alike(a: &str, b: &str) -> (usize, usize) {
    let (ca, cb): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let head = ca.iter().zip(&cb).take_while(|(x, y)| x == y).count();
    let tail = ca[head..].iter().rev().zip(cb[head..].iter().rev()).take_while(|(x, y)| x == y).count();
    (head, tail)
}

impl FileflopApp {
    /// Opens the comparison of two text files of the folder shown.
    pub fn compare_open(&mut self, left: &Entry, right: &Entry) {
        for e in [left, right] {
            if e.size > TEXT_EDIT_MOST {
                return self.oops(tf("\"{name}\" is too big to compare here: at most {size}.", &[("name", &e.name), ("size", &crate::model::human_size(TEXT_EDIT_MOST))]));
            }
        }
        self.compare = Some(Compare { names: [left.name.clone(), right.name.clone()], texts: [None, None], failed: None, rows: Vec::new(), blocks: Vec::new(), at: 0, jump: None, shift: 0.0, compared: false });
        let root = self.root_id();
        for (side, e) in [left, right].into_iter().enumerate() {
            let (path, name) = (e.path.to_string_lossy().to_string(), e.name.clone());
            self.get(net::url("/api/text/open", &[("root", &root), ("path", &path)]), move |app, r: Result<TextToEdit, String>| {
                let Some(c) = app.compare.as_mut().filter(|c| c.names[side] == name) else { return };
                match r {
                    Ok(t) => c.texts[side] = Some(t.text.replace("\r\n", "\n").lines().map(str::to_string).collect()),
                    Err(e) => c.failed = Some(tf("\"{name}\" couldn't be opened: {error}", &[("name", &name), ("error", &e)])),
                }
            });
        }
    }

    /// The comparison of two texts that are already here (the picture tool's made-up ones).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn compare_texts(&mut self, names: [&str; 2], texts: [&str; 2]) {
        let lines = |t: &str| Some(t.lines().map(str::to_string).collect::<Vec<_>>());
        self.compare = Some(Compare { names: names.map(str::to_string), texts: [lines(texts[0]), lines(texts[1])], failed: None, rows: Vec::new(), blocks: Vec::new(), at: 0, jump: None, shift: 0.0, compared: false });
    }

    /// Keys while two files are compared: Esc closes, Alt+Down and Alt+Up go to the next and the last difference.
    pub fn compare_keys(&mut self, ctx: &egui::Context) {
        let Some(c) = self.compare.as_mut() else { return };
        let (esc, step) = ctx.input_mut(|i| {
            let esc = i.consume_key(egui::Modifiers::NONE, egui::Key::Escape);
            let step = if i.consume_key(egui::Modifiers::ALT, egui::Key::ArrowDown) {
                1
            } else if i.consume_key(egui::Modifiers::ALT, egui::Key::ArrowUp) {
                -1
            } else {
                0
            };
            (esc, step)
        });
        if step != 0 {
            c.step(step);
        }
        if esc {
            self.compare = None;
        }
    }

    pub fn compare_ui(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let Some(mut c) = self.compare.take() else { return };
        if !c.compared {
            if let [Some(a), Some(b)] = &c.texts {
                (c.rows, c.blocks) = rows_of(a, b);
                c.compared = true;
                c.jump = c.blocks.first().copied();
            }
        }
        let width = ui.available_width();
        let narrow = width < 700.0;
        let mut close = false;
        let mut step = 0;
        // ── the bar at the top ──
        ui.allocate_ui_with_layout(egui::vec2(width, 56.0), Layout::left_to_right(Align::Center), |ui| {
            ui.add_space(12.0);
            ui.spacing_mut().item_spacing.x = 6.0;
            close = icon_button(ui, Icon::Left, t("Close (Esc)"), &pal, false, true).clicked();
            ui.add_space(2.0);
            ui.label(RichText::new(t("Compare")).font(display(18.0)).color(pal.text));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(12.0);
                let n = c.blocks.len();
                if c.compared && n > 0 {
                    if icon_button(ui, Icon::Down, t("The next difference (Alt+Down)"), &pal, false, true).clicked() {
                        step = 1;
                    }
                    if icon_button(ui, Icon::Up, t("The difference before (Alt+Up)"), &pal, false, true).clicked() {
                        step = -1;
                    }
                    ui.add_space(4.0);
                }
                let words = if c.failed.is_some() {
                    String::new()
                } else if !c.compared {
                    t("Opening…").to_string()
                } else if n == 0 {
                    t("The two are the same").to_string()
                } else if narrow {
                    tf("{at} of {n}", &[("at", &(c.at + 1)), ("n", &n)])
                } else {
                    tf("Difference {at} of {n}", &[("at", &(c.at + 1)), ("n", &n)])
                };
                ui.label(RichText::new(words).font(font(13.5)).color(pal.subtle));
            });
        });
        if step != 0 {
            c.step(step);
        }
        let full = ui.available_rect_before_wrap().shrink2(egui::vec2(14.0, 0.0));
        let card = Rect::from_min_max(full.min, Pos2::new(full.max.x, full.max.y - 14.0));
        ui.painter().rect(card, CornerRadius::same(14), pal.card, egui::Stroke::new(1.0, pal.border), egui::StrokeKind::Inside);
        if let Some(e) = &c.failed {
            let g = ui.painter().layout(e.clone(), font(14.0), pal.danger, card.width() - 40.0);
            select::one(ui, egui::Id::unique("compare-failed"), card.center() - g.size() / 2.0, g, pal.danger, e, pal);
        } else if c.compared {
            let inner = card.shrink(1.0);
            let half = (inner.width() / 2.0).floor();
            let size = if narrow { 12.0 } else { 13.0 };
            let (row_h, head_h) = (size + 7.0, 34.0);
            // The names, each over its half.
            for (side, name) in c.names.iter().enumerate() {
                let r = Rect::from_min_size(Pos2::new(inner.min.x + side as f32 * half, inner.min.y), egui::vec2(half, head_h));
                let g = elided(ui.painter(), name, font(13.5), pal.text, half - 28.0);
                ui.painter().galley(Pos2::new(r.min.x + 14.0, r.center().y - g.size().y / 2.0), g, pal.text);
            }
            let body = Rect::from_min_max(Pos2::new(inner.min.x, inner.min.y + head_h), inner.max);
            ui.painter().hline(body.x_range(), body.min.y, egui::Stroke::new(1.0, pal.border));
            ui.painter().vline(inner.min.x + half, Rect::from_min_max(inner.min, inner.max).y_range(), egui::Stroke::new(1.0, pal.border));
            let digits = c.texts.iter().flatten().map(|t| t.len()).max().unwrap_or(1).to_string().len() as f32;
            let gutter = digits * size * 0.62 + 22.0;
            let (texts, rows) = (&c.texts, &c.rows);
            let (red, green) = (theme::mix(pal.card, pal.danger, 0.16), theme::mix(pal.card, pal.good, 0.16));
            let (red_more, green_more) = (theme::mix(pal.card, pal.danger, 0.36), theme::mix(pal.card, pal.good, 0.36));
            let none = theme::mix(pal.card, pal.border, 0.35);
            let f = mono(size);
            let char_w = ui.fonts_mut(|fonts| fonts.glyph_width(&f, 'm'));
            let jump = c.jump.take();
            let mut longest = 0usize;
            let shift = c.shift;
            // Each side's lines can be selected and copied on their own (plan 053).
            let mut sheets = [0, 1].map(|side| select::Sheet::begin(ui, egui::Id::unique(("compare-selection", side)), pal));
            ui.scope_builder(egui::UiBuilder::new().max_rect(body), |ui| {
                ui.set_clip_rect(body);
                // (No gap between rows: the list reckons with exactly the height each row is drawn with.)
                ui.spacing_mut().item_spacing.y = 0.0;
                let mut area = ScrollArea::vertical().id_salt("compare").auto_shrink([false, false]);
                if let Some(row) = jump {
                    area = area.vertical_scroll_offset((row as f32 - 3.0).max(0.0) * row_h);
                }
                area.show_rows(ui, row_h, rows.len(), |ui, range| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    for n in range {
                        let row = rows[n];
                        let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), row_h), Sense::hover());
                        let lines = [row.left.and_then(|i| texts[0].as_ref().map(|t| t[i].as_str())), row.right.and_then(|i| texts[1].as_ref().map(|t| t[i].as_str()))];
                        let cut = match (row.kind, lines) {
                            (RowKind::Changed, [Some(a), Some(b)]) => Some(alike(a, b)),
                            _ => None,
                        };
                        for side in 0..2 {
                            let r = Rect::from_min_size(Pos2::new(body.min.x + side as f32 * half + side as f32, rect.min.y), egui::vec2(half - side as f32, row_h));
                            let fill = match (row.kind, side, lines[side]) {
                                (RowKind::Same, _, _) => None,
                                (_, _, None) => Some(none),
                                (_, 0, _) => Some(red),
                                _ => Some(green),
                            };
                            let p = ui.painter().with_clip_rect(r.intersect(body));
                            if let Some(fill) = fill {
                                p.rect_filled(r, CornerRadius::ZERO, fill);
                            }
                            let Some(line) = lines[side] else { continue };
                            let number = [row.left, row.right][side].map(|i| i + 1).unwrap_or(0);
                            p.text(Pos2::new(r.min.x + gutter - 10.0, r.center().y), Align2::RIGHT_CENTER, number, mono(size - 1.5), pal.faint);
                            let text_rect = Rect::from_min_max(Pos2::new(r.min.x + gutter, r.min.y), r.max);
                            let p = ui.painter().with_clip_rect(text_rect.intersect(body));
                            let x0 = text_rect.min.x - shift;
                            let count = line.chars().count();
                            longest = longest.max(count);
                            // Within a changed line: the part that differs, stronger.
                            if let Some((head, tail)) = cut {
                                if count > head + tail {
                                    let part = Rect::from_min_max(Pos2::new(x0 + head as f32 * char_w, r.min.y + 1.0), Pos2::new(x0 + (count - tail) as f32 * char_w, r.max.y - 1.0));
                                    p.rect_filled(part, CornerRadius::same(3), if side == 0 { red_more } else { green_more });
                                }
                            }
                            // (Tabs as four spaces, so the columns of the two sides agree.)
                            let shown: String = if line.contains('\t') { line.replace('\t', "    ") } else { line.to_string() };
                            let g = ui.painter().layout_no_wrap(shown, f.clone(), pal.text);
                            let at = Pos2::new(x0, r.center().y - g.size().y / 2.0);
                            if let Some(i) = [row.left, row.right][side] {
                                sheets[side].piece_in(ui, i, at, g, pal.text, text_rect.intersect(body));
                            }
                        }
                    }
                    for (side, sheet) in sheets.into_iter().enumerate() {
                        let Some(lines) = texts[side].as_ref() else { continue };
                        sheet.end(ui, lines.len().checked_sub(1), |a, b| {
                            let at = |s: select::Spot| select::Spot::new(s.piece, lines.get(s.piece).map(|l| unshown(l, s.ch)).unwrap_or(s.ch));
                            select::copy_text(at(a), at(b), |k| lines.get(k).map(|l| select::Bit { sep: "\n", lead: "", text: l }))
                        });
                    }
                });
            });
            // Long lines: the wheel sideways (or with Shift) moves both sides together.
            let room = (half - gutter - 12.0).max(40.0);
            let most = (longest as f32 * char_w - room + 24.0).max(0.0);
            let moved = ui.input(|i| if body.contains(i.pointer.hover_pos().unwrap_or_default()) { i.smooth_scroll_delta.x } else { 0.0 });
            c.shift = (c.shift - moved).clamp(0.0, most);
        }
        ui.allocate_rect(full, Sense::hover());
        if !close {
            self.compare = Some(c);
        }
    }
}

impl Compare {
    fn step(&mut self, step: i32) {
        if self.blocks.is_empty() {
            return;
        }
        let n = self.blocks.len() as i32;
        self.at = (self.at as i32 + step).rem_euclid(n) as usize;
        self.jump = Some(self.blocks[self.at]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(s: &str) -> Vec<String> {
        s.lines().map(str::to_string).collect()
    }

    fn told(a: &str, b: &str) -> (Vec<(Option<usize>, Option<usize>, RowKind)>, Vec<usize>) {
        let (rows, blocks) = rows_of(&lines(a), &lines(b));
        (rows.iter().map(|r| (r.left, r.right, r.kind)).collect(), blocks)
    }

    #[test]
    fn the_same_text_has_no_difference() {
        let (rows, blocks) = told("a\nb\nc", "a\nb\nc");
        assert!(blocks.is_empty());
        assert!(rows.iter().all(|r| r.2 == RowKind::Same) && rows.len() == 3);
        assert_eq!(told("", ""), (vec![], vec![]));
    }

    #[test]
    fn a_changed_a_new_and_a_gone_line_are_told_apart() {
        // b became B; d is gone; f is new.
        let (rows, blocks) = told("a\nb\nc\nd\ne", "a\nB\nc\ne\nf");
        assert_eq!(rows, vec![
            (Some(0), Some(0), RowKind::Same),
            (Some(1), Some(1), RowKind::Changed),
            (Some(2), Some(2), RowKind::Same),
            (Some(3), None, RowKind::OnlyLeft),
            (Some(4), Some(3), RowKind::Same),
            (None, Some(4), RowKind::OnlyRight),
        ]);
        assert_eq!(blocks, vec![1, 3, 5]);
    }

    #[test]
    fn every_line_of_both_is_shown_once_and_in_order() {
        let a = "one\ntwo\nthree\nfour\nfive\nsix\nseven";
        let b = "zero\none\nthree\n4\nfive\nfive and a half\nseven\neight";
        let (rows, _) = told(a, b);
        assert_eq!(rows.iter().filter_map(|r| r.0).collect::<Vec<_>>(), (0..7).collect::<Vec<_>>());
        assert_eq!(rows.iter().filter_map(|r| r.1).collect::<Vec<_>>(), (0..8).collect::<Vec<_>>());
        // (A row said to be the same holds the same line.)
        let (la, lb) = (lines(a), lines(b));
        assert!(rows.iter().filter(|r| r.2 == RowKind::Same).all(|r| la[r.0.unwrap()] == lb[r.1.unwrap()]));
        // One side empty: all of the other.
        assert!(told("", "x\ny").0.iter().all(|r| r.2 == RowKind::OnlyRight));
        assert!(told("x\ny", "").0.iter().all(|r| r.2 == RowKind::OnlyLeft));
    }

    #[test]
    fn texts_too_far_apart_are_still_shown_whole() {
        let a: String = (0..2000).map(|i| format!("left {i}\n")).collect();
        let b: String = (0..2000).map(|i| format!("right {i}\n")).collect();
        let (rows, blocks) = told(&a, &b);
        assert_eq!(rows.len(), 2000);
        assert!(rows.iter().all(|r| r.2 == RowKind::Changed));
        assert_eq!(blocks, vec![0]);
    }

    #[test]
    fn within_a_line_the_part_that_differs_is_found() {
        assert_eq!(alike("let x = 1;", "let x = 22;"), (8, 1));
        assert_eq!(alike("same", "same"), (4, 0));
        assert_eq!(alike("abc", "xyz"), (0, 0));
    }
}
