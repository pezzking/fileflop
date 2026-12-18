//! A donut chart with its legend (plan 047, the Overview's "What takes the room"): the slices' maths (folding small
//! ones into one, a sliver for a tiny one, percents that add up to 100) and the drawing. Colours only from the
//! theme (`series`), so every theme works; "Other" and "Free" in the faint colour.

use crate::theme::{font, mix, Pal};
use crate::widgets::elided;
use eframe::egui::{self, Color32, Pos2, Rect, Sense, Shape, Stroke, Ui};
use fileflop_shared::model::human_size;
use std::f32::consts::TAU;

/// One slice: its name in the legend, its size, and whether it is drawn quiet ("Other", "Free").
#[derive(Clone, Debug, PartialEq)]
pub struct Slice {
    pub name: String,
    pub bytes: u64,
    pub quiet: bool,
}

impl Slice {
    pub fn new(name: impl Into<String>, bytes: u64) -> Slice {
        Slice { name: name.into(), bytes, quiet: false }
    }
    pub fn quiet(name: impl Into<String>, bytes: u64) -> Slice {
        Slice { name: name.into(), bytes, quiet: true }
    }
}

/// At most `most` slices: the biggest kept in their order, the rest (and a quiet slice already called `other`)
/// folded into one quiet slice `other` at the end. Empty slices are left out.
pub fn fold(slices: Vec<Slice>, most: usize, other: &str) -> Vec<Slice> {
    let most = most.max(2);
    let (mut rest, mut kept): (u64, Vec<Slice>) = (0, Vec::new());
    let mut sorted: Vec<Slice> = slices.into_iter().filter(|s| s.bytes > 0).collect();
    sorted.sort_by(|a, b| b.bytes.cmp(&a.bytes));
    let room = if sorted.len() > most { most - 1 } else { most };
    for s in sorted {
        if s.quiet && s.name == other {
            rest += s.bytes;
        } else if kept.len() < room {
            kept.push(s);
        } else {
            rest += s.bytes;
        }
    }
    // (A slice called `other` counted once more may now leave room for none: fold the smallest kept.)
    while rest > 0 && kept.len() >= most {
        rest += kept.pop().map(|s| s.bytes).unwrap_or(0);
    }
    if rest > 0 {
        kept.push(Slice::quiet(other, rest));
    }
    kept
}

/// Each slice's part of the ring, from 0 to 1, adding up to 1: a slice that isn't empty gets at least `least`,
/// taken from the slices that are bigger than that. All empty: all 0.
pub fn sweeps(slices: &[Slice], least: f32) -> Vec<f32> {
    let total: u64 = slices.iter().map(|s| s.bytes).sum();
    if total == 0 {
        return vec![0.0; slices.len()];
    }
    let share: Vec<f32> = slices.iter().map(|s| s.bytes as f32 / total as f32).collect();
    let small: Vec<bool> = share.iter().map(|&x| x > 0.0 && x < least).collect();
    let n_small = small.iter().filter(|&&s| s).count() as f32;
    let given: f32 = share.iter().zip(&small).filter(|(_, &s)| s).map(|(x, _)| *x).sum();
    let big_sum: f32 = share.iter().zip(&small).filter(|(_, &s)| !s).map(|(x, _)| *x).sum();
    let need = least * n_small - given;
    if need <= 0.0 || big_sum <= need {
        return share;
    }
    share.iter().zip(&small).map(|(&x, &s)| if s { least } else { x * (big_sum - need) / big_sum }).collect()
}

/// Whole percents adding up to 100 (the biggest remainders get the rest); all empty: all 0.
pub fn percents(slices: &[Slice]) -> Vec<u32> {
    let total: u64 = slices.iter().map(|s| s.bytes).sum();
    if total == 0 {
        return vec![0; slices.len()];
    }
    let exact: Vec<f64> = slices.iter().map(|s| s.bytes as f64 * 100.0 / total as f64).collect();
    let mut out: Vec<u32> = exact.iter().map(|x| x.floor() as u32).collect();
    let mut left = 100 - out.iter().sum::<u32>();
    let mut order: Vec<usize> = (0..slices.len()).collect();
    order.sort_by(|&a, &b| (exact[b] - exact[b].floor()).partial_cmp(&(exact[a] - exact[a].floor())).unwrap_or(std::cmp::Ordering::Equal));
    for i in order {
        if left == 0 {
            break;
        }
        out[i] += 1;
        left -= 1;
    }
    out
}

/// A percent as shown: "31 %", and "< 1 %" for a slice that isn't empty and rounds to nothing.
pub fn percent_text(p: u32, bytes: u64) -> String {
    if p == 0 && bytes > 0 {
        "< 1 %".to_string()
    } else {
        format!("{p} %")
    }
}

/// The colour of the `i`th slice that isn't quiet: the theme's accent and its other colours that aren't warnings
/// (each once: in some themes two of them are one colour), then lighter (on a dark theme) or deeper (on a light
/// one) tints of them, then tints toward the card.
pub fn series(pal: &Pal, i: usize) -> Color32 {
    let mut base: Vec<Color32> = Vec::new();
    for c in [Some(pal.accent), Some(pal.good), Some(pal.star), pal.grad.map(|g| g[0]), pal.grad.map(|g| g[1])].into_iter().flatten() {
        if base.len() < 3 && base.iter().all(|&b| apart(b, c) > 60.0) {
            base.push(c);
        }
    }
    let toward = if pal.dark { Color32::WHITE } else { Color32::BLACK };
    let tint = |c: Color32, tier: usize| match tier {
        0 => c,
        1 => mix(c, toward, if pal.dark { 0.42 } else { 0.32 }),
        2 => mix(c, pal.card, 0.5),
        _ => mix(c, toward, if pal.dark { 0.7 } else { 0.58 }),
    };
    // (A tint too like a colour already taken is left out.)
    let mut all: Vec<Color32> = Vec::new();
    for tier in 0..4 {
        for &b in &base {
            let c = tint(b, tier);
            if all.iter().all(|&a| apart(a, c) > 40.0) {
                all.push(c);
            }
        }
    }
    all[i % all.len()]
}

/// How far apart two colours are (in plain RGB, enough to tell one colour used twice).
fn apart(a: Color32, b: Color32) -> f32 {
    let d = |x: u8, y: u8| (x as f32 - y as f32).powi(2);
    (d(a.r(), b.r()) + d(a.g(), b.g()) + d(a.b(), b.b())).sqrt()
}

/// The colours of `slices`, in order: the quiet ones faint, a second quiet one ("Free" after "Everything else")
/// fainter still.
pub fn colours(slices: &[Slice], pal: &Pal) -> Vec<Color32> {
    let (mut n, mut quiet) = (0, 0);
    slices
        .iter()
        .map(|s| {
            if s.quiet {
                quiet += 1;
                if quiet == 1 {
                    pal.faint
                } else {
                    mix(pal.faint, pal.card, 0.55)
                }
            } else {
                n += 1;
                series(pal, n - 1)
            }
        })
        .collect()
}

/// Draws one chart in `width`: its heading, the ring with `total` in the middle (`more` above it: "more than"), and
/// the legend, right of the ring when there is room, else under it. A slice and its legend row light together
/// under the pointer, and the middle then says that slice. No slice at all: an empty ring and `empty`.
#[allow(clippy::too_many_arguments)]
pub fn donut(ui: &mut Ui, id: egui::Id, width: f32, title: &str, slices: &[Slice], more: Option<&str>, empty: &str, pal: &Pal) {
    let lit_before: Option<usize> = ui.ctx().data(|d| d.get_temp(id));
    let mut lit_now: Option<usize> = None;
    let colours = colours(slices, pal);
    let sweeps = sweeps(slices, 0.012);
    let pcts = percents(slices);
    let total: u64 = slices.iter().map(|s| s.bytes).sum();
    let side_by_side = width >= 380.0;
    let ring = 132.0;
    let row_h = 22.0;
    // (Not wider than a row reads well: the sizes stay near their names.)
    let legend_w = if side_by_side { (width - ring - 20.0).min(400.0) } else { width };
    let legend_h = (slices.len().max(1) as f32) * row_h;
    let height = 22.0 + if side_by_side { ring.max(legend_h) } else { ring + 12.0 + legend_h };
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, height), Sense::hover());
    let p = ui.painter_at(rect.expand(2.0));
    p.text(rect.min, egui::Align2::LEFT_TOP, title, font(13.0), pal.subtle);
    let top = rect.min.y + 22.0;
    let ring_rect = if side_by_side {
        Rect::from_min_size(Pos2::new(rect.min.x, top + ((legend_h - ring) / 2.0).max(0.0)), egui::vec2(ring, ring))
    } else {
        Rect::from_min_size(Pos2::new(rect.center().x - ring / 2.0, top), egui::vec2(ring, ring))
    };
    let legend_min = if side_by_side { Pos2::new(rect.min.x + ring + 20.0, top + ((ring - legend_h) / 2.0).max(0.0)) } else { Pos2::new(rect.min.x, top + ring + 12.0) };

    // The ring.
    let center = ring_rect.center();
    let thick = 18.0;
    let radius = ring / 2.0 - thick / 2.0 - 2.0;
    let pointer = ui.input(|i| i.pointer.hover_pos());
    if let Some(at) = pointer.filter(|_| ui.rect_contains_pointer(ring_rect)) {
        let d = at - center;
        if (d.length() - radius).abs() <= thick / 2.0 + 3.0 && total > 0 {
            // (From the top, clockwise, as the slices are drawn.)
            let a = (d.y.atan2(d.x) + std::f32::consts::FRAC_PI_2).rem_euclid(TAU) / TAU;
            let mut from = 0.0;
            for (i, s) in sweeps.iter().enumerate() {
                if a >= from && a < from + s {
                    lit_now = Some(i);
                }
                from += s;
            }
        }
    }
    if total == 0 {
        p.circle_stroke(center, radius, Stroke::new(thick, pal.hover));
    } else {
        let many = sweeps.iter().filter(|&&s| s > 0.0).count() > 1;
        // A gap of about 2.5 points between slices.
        let gap = if many { 2.5 / radius } else { 0.0 };
        let mut from = -std::f32::consts::FRAC_PI_2;
        for (i, s) in sweeps.iter().enumerate() {
            let sweep = s * TAU;
            if sweep <= 0.0 {
                continue;
            }
            let (a0, a1) = (from + gap / 2.0, from + sweep - gap / 2.0);
            from += sweep;
            let lit = lit_before == Some(i);
            let w = if lit { thick + 5.0 } else { thick };
            let ink = if lit_before.is_some() && !lit { mix(colours[i], pal.card, 0.35) } else { colours[i] };
            arc(&p, center, radius, a0, a1.max(a0 + 0.02), w, ink);
        }
    }
    // The middle: the total, or the lit slice.
    let (big, small) = match lit_before.and_then(|i| slices.get(i).map(|s| (i, s))) {
        Some((i, s)) => (human_size(s.bytes), percent_text(pcts[i], s.bytes)),
        None => (if total > 0 { human_size(total) } else { String::new() }, more.filter(|_| total > 0).unwrap_or("").to_string()),
    };
    let inner = (radius - thick / 2.0) * 2.0 - 8.0;
    if !small.is_empty() && lit_before.is_none() {
        let g = elided(&p, &small, font(11.0), pal.subtle, inner);
        p.galley(Pos2::new(center.x - g.size().x / 2.0, center.y - 18.0), g, pal.subtle);
        let g = elided(&p, &big, font(15.0), pal.text, inner);
        p.galley(Pos2::new(center.x - g.size().x / 2.0, center.y - 3.0), g, pal.text);
    } else {
        let g = elided(&p, &big, font(15.0), pal.text, inner);
        p.galley(Pos2::new(center.x - g.size().x / 2.0, center.y - g.size().y / 2.0 - if small.is_empty() { 0.0 } else { 7.0 }), g, pal.text);
        if !small.is_empty() {
            let g = elided(&p, &small, font(11.5), pal.subtle, inner);
            p.galley(Pos2::new(center.x - g.size().x / 2.0, center.y + 6.0), g, pal.subtle);
        }
    }

    // The legend.
    if slices.is_empty() {
        p.text(legend_min + egui::vec2(0.0, row_h / 2.0), egui::Align2::LEFT_CENTER, empty, font(13.0), pal.subtle);
    }
    let size_w = 72.0;
    let pct_w = 44.0;
    for (i, s) in slices.iter().enumerate() {
        let row = Rect::from_min_size(legend_min + egui::vec2(0.0, i as f32 * row_h), egui::vec2(legend_w, row_h));
        if pointer.is_some_and(|at| row.contains(at)) && ui.rect_contains_pointer(row) {
            lit_now = Some(i);
        }
        let lit = lit_before == Some(i);
        if lit {
            p.rect_filled(row.expand2(egui::vec2(4.0, 0.0)), egui::CornerRadius::same(5), pal.hover);
        }
        let mid = row.center().y;
        p.circle_filled(Pos2::new(row.min.x + 5.0, mid), 4.5, colours[i]);
        let pct = percent_text(pcts[i], s.bytes);
        p.text(Pos2::new(row.max.x, mid), egui::Align2::RIGHT_CENTER, &pct, font(12.5), pal.subtle);
        p.text(Pos2::new(row.max.x - pct_w, mid), egui::Align2::RIGHT_CENTER, human_size(s.bytes), font(12.5), pal.text);
        let name_w = (row.width() - 16.0 - size_w - pct_w).max(20.0);
        let g = elided(&p, &s.name, font(13.0), pal.text, name_w);
        p.galley(Pos2::new(row.min.x + 16.0, mid - g.size().y / 2.0), g, pal.text);
    }
    if lit_now != lit_before {
        ui.ctx().data_mut(|d| match lit_now {
            Some(i) => {
                d.insert_temp(id, i);
            }
            None => {
                d.remove::<usize>(id);
            }
        });
        ui.ctx().request_repaint();
    }
}

/// A thick arc from `a0` to `a1` (radians, clockwise from the right).
fn arc(p: &egui::Painter, center: Pos2, radius: f32, a0: f32, a1: f32, width: f32, ink: Color32) {
    let n = (((a1 - a0) / TAU) * 128.0).ceil().max(2.0) as usize;
    let pts: Vec<Pos2> = (0..=n).map(|k| a0 + (a1 - a0) * k as f32 / n as f32).map(|a| Pos2::new(center.x + radius * a.cos(), center.y + radius * a.sin())).collect();
    p.add(Shape::line(pts, Stroke::new(width, ink)));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(parts: &[(&str, u64)]) -> Vec<Slice> {
        parts.iter().map(|(n, b)| Slice::new(*n, *b)).collect()
    }

    #[test]
    fn small_slices_are_folded_into_other() {
        let ten: Vec<(String, u64)> = (1..=10).map(|i| (format!("k{i}"), i * 100)).collect();
        let slices: Vec<Slice> = ten.iter().map(|(n, b)| Slice::new(n.clone(), *b)).collect();
        let f = fold(slices, 8, "Other");
        assert_eq!(f.len(), 8);
        assert_eq!(f.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["k10", "k9", "k8", "k7", "k6", "k5", "k4", "Other"]);
        assert_eq!(f[7], Slice::quiet("Other", 100 + 200 + 300));
        assert_eq!(f.iter().map(|s| s.bytes).sum::<u64>(), 5500, "nothing lost");
        // An "Other" of its own goes in with the folded ones, at the end.
        let mut with_other = named(&[("a", 50), ("b", 40)]);
        with_other.push(Slice::quiet("Other", 900));
        assert_eq!(fold(with_other, 8, "Other"), vec![Slice::new("a", 50), Slice::new("b", 40), Slice::quiet("Other", 900)]);
        // Few: kept as they are, biggest first; empty ones left out.
        assert_eq!(fold(named(&[("a", 1), ("b", 0), ("c", 5)]), 8, "Other"), named(&[("c", 5), ("a", 1)]));
        // Exactly as many as fit: none folded.
        assert_eq!(fold(named(&[("a", 3), ("b", 2), ("c", 1)]), 3, "Other").len(), 3);
        // Full and an "Other" of its own: still at most `most`.
        let mut full = named(&[("a", 5), ("b", 4), ("c", 3)]);
        full.push(Slice::quiet("Other", 1));
        let f = fold(full, 3, "Other");
        assert_eq!(f, vec![Slice::new("a", 5), Slice::new("b", 4), Slice::quiet("Other", 4)]);
    }

    #[test]
    fn the_ring_adds_up_and_a_tiny_slice_still_shows() {
        let s = named(&[("big", 1_000_000), ("mid", 300_000), ("tiny", 10), ("none", 0)]);
        let w = sweeps(&s, 0.012);
        assert!((w.iter().sum::<f32>() - 1.0).abs() < 1e-4, "{w:?}");
        assert!((w[2] - 0.012).abs() < 1e-6, "a sliver: {w:?}");
        assert_eq!(w[3], 0.0);
        assert!(w[0] > w[1]);
        let p = percents(&s);
        assert_eq!(p.iter().sum::<u32>(), 100);
        assert_eq!(p, vec![77, 23, 0, 0]);
        assert_eq!(percent_text(p[2], 10), "< 1 %");
        assert_eq!(percent_text(p[3], 0), "0 %");
        // Thirds: the remainders go to some, the sum is 100.
        assert_eq!(percents(&named(&[("a", 1), ("b", 1), ("c", 1)])).iter().sum::<u32>(), 100);
        // Nothing at all.
        assert_eq!(sweeps(&named(&[("a", 0)]), 0.012), vec![0.0]);
        assert_eq!(percents(&[]), Vec::<u32>::new());
    }

    #[test]
    fn colours_come_from_the_theme_and_quiet_ones_are_faint() {
        let ids: Vec<&str> = crate::themes::THEMES.iter().map(|t| t.id).chain([crate::theme::OWN_NIGHT, crate::theme::OWN_DAY]).collect();
        assert_eq!(ids.len(), 17);
        for id in ids {
            let pal = crate::theme::Pal::named(id, false);
            let mut s = named(&[("a", 3), ("b", 2), ("c", 1), ("d", 1), ("e", 1), ("f", 1), ("g", 1)]);
            s.push(Slice::quiet("Other", 1));
            let c = colours(&s, &pal);
            assert_eq!((c[0], c[7]), (pal.accent, pal.faint));
            let distinct: std::collections::HashSet<Color32> = c[..7].iter().copied().collect();
            assert_eq!(distinct.len(), 7, "{id}");
            for (n, a) in c[..7].iter().enumerate() {
                for b in &c[n + 1..7] {
                    assert!(apart(*a, *b) > 12.0, "{id}: {a:?} and {b:?} too alike");
                }
            }
            assert!(!c.contains(&pal.danger), "never the colour of a problem");
        }
    }
}
