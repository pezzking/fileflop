//! Small drawn controls shared by Fileflop's screens.

use crate::icons::{self, Icon};
use crate::lang::{t, tf};
use crate::theme::{display, font, mono, Pal};
use eframe::egui::{self, Align2, Color32, CornerRadius, Margin, Pos2, Rect, Response, RichText, Sense, Stroke, StrokeKind, Ui};
use std::sync::Arc;

/// One line of text, cut with "…" when it's wider than `width`.
pub fn elided(p: &egui::Painter, text: &str, font: egui::FontId, color: Color32, width: f32) -> Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.wrap.max_width = width.max(8.0);
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    p.layout_job(job)
}

pub fn text_width(p: &egui::Painter, text: &str, font: egui::FontId) -> f32 {
    p.layout_no_wrap(text.to_owned(), font, Color32::WHITE).size().x
}

/// The colour run and text colour of the main button, set by the theme (None: Fileflop's own violet to cyan).
static MAIN_COLORS: std::sync::Mutex<(Option<[Color32; 2]>, Color32)> = std::sync::Mutex::new((None, Color32::WHITE));

pub fn set_main_colors(grad: Option<[Color32; 2]>, on: Color32) {
    if let Ok(mut m) = MAIN_COLORS.lock() {
        *m = (grad, on);
    }
}

fn main_colors() -> (Option<[Color32; 2]>, Color32) {
    MAIN_COLORS.lock().map(|m| *m).unwrap_or((None, Color32::WHITE))
}

/// A rounded rectangle filled with the theme's colour run (Fileflop's own: violet to cyan).
pub fn gradient_rect(p: &egui::Painter, rect: Rect, radius: f32, dim: f32) {
    let mut mesh = egui::Mesh::default();
    let (grad, _) = main_colors();
    let color = |pos: Pos2| {
        let t = (pos.x - rect.min.x) / rect.width().max(1.0) * 0.75 + (pos.y - rect.min.y) / rect.height().max(1.0) * 0.25;
        let c = match grad {
            Some([a, b]) => {
                let m = crate::theme::mix(a, b, t.clamp(0.0, 1.0));
                [m.r() as f32 / 255.0, m.g() as f32 / 255.0, m.b() as f32 / 255.0]
            }
            None => crate::logo::gradient(t * 0.9),
        };
        Color32::from_rgb((c[0] * 255.0 * dim) as u8, (c[1] * 255.0 * dim) as u8, (c[2] * 255.0 * dim) as u8)
    };
    mesh.colored_vertex(rect.center(), color(rect.center()));
    let r = radius.min(rect.width() / 2.0).min(rect.height() / 2.0);
    let corners = [(rect.max.x - r, rect.max.y - r, 0.0f32), (rect.min.x + r, rect.max.y - r, 90.0), (rect.min.x + r, rect.min.y + r, 180.0), (rect.max.x - r, rect.min.y + r, 270.0)];
    let steps = 8;
    for (cx, cy, start) in corners {
        for i in 0..=steps {
            let a = (start + 90.0 * i as f32 / steps as f32).to_radians();
            let pos = Pos2::new(cx + r * a.cos(), cy + r * a.sin());
            mesh.colored_vertex(pos, color(pos));
        }
    }
    let n = (4 * (steps + 1)) as u32;
    for i in 0..n {
        mesh.add_triangle(0, 1 + i, 1 + (i + 1) % n);
    }
    p.add(egui::Shape::mesh(mesh));
}

/// The main button: gradient, white text, an optional icon.
pub fn primary_button(ui: &mut Ui, label: &str, icon: Option<Icon>, width: Option<f32>) -> Response {
    let f = font(14.5);
    let tw = text_width(ui.painter(), label, f.clone());
    let w = width.unwrap_or(tw + if icon.is_some() { 54.0 } else { 32.0 });
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, 36.0), Sense::click());
    let dim = if resp.is_pointer_button_down_on() { 0.85 } else if resp.hovered() { 1.0 } else { 0.94 };
    gradient_rect(ui.painter(), rect, 10.0, dim);
    let ink = main_colors().1;
    let content = tw + if icon.is_some() { 24.0 } else { 0.0 };
    let mut x = rect.center().x - content / 2.0;
    if let Some(i) = icon {
        icons::draw(ui.painter(), Rect::from_min_size(Pos2::new(x, rect.center().y - 8.5), egui::vec2(17.0, 17.0)), i, ink);
        x += 24.0;
    }
    ui.painter().text(Pos2::new(x, rect.center().y), egui::Align2::LEFT_CENTER, label, f, ink);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A row of buttons laid out from the right, centred on one line as tall as the main button. (A
/// right-to-left layout centred with no height of its own takes all the height left below it: in a dialog,
/// that is all the room the dialog had the last time.)
pub fn button_row<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let size = egui::vec2(ui.available_width(), 36.0);
    ui.allocate_ui_with_layout(size, egui::Layout::right_to_left(egui::Align::Center), add).inner
}

/// Words that act as a button: in `ink`, underlined while the pointer is on them.
pub fn quiet_link(ui: &mut Ui, label: &str, ink: Color32) -> Response {
    let probe = ui.add(egui::Label::new(RichText::new(label).font(font(13.5)).color(ink)).sense(Sense::click()));
    if probe.hovered() {
        let y = probe.rect.bottom() - 1.0;
        ui.painter().hline(probe.rect.x_range(), y, Stroke::new(1.0, ink));
    }
    probe.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A quiet button with an optional icon; `danger` turns it red.
pub fn soft_button(ui: &mut Ui, label: &str, icon: Option<Icon>, pal: &Pal, danger: bool) -> Response {
    let f = font(13.5);
    let tw = text_width(ui.painter(), label, f.clone());
    let w = tw + if icon.is_some() { 46.0 } else { 26.0 };
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, 32.0), Sense::click());
    let ink = if danger { pal.danger } else { pal.text };
    let fill = if resp.hovered() { pal.hover } else { pal.raised };
    ui.painter().rect(rect, CornerRadius::same(9), fill, Stroke::new(1.0, if danger && resp.hovered() { pal.danger } else { pal.border }), StrokeKind::Inside);
    let mut x = rect.min.x + 13.0;
    if let Some(i) = icon {
        icons::draw(ui.painter(), Rect::from_min_size(Pos2::new(x - 2.0, rect.center().y - 8.0), egui::vec2(16.0, 16.0)), i, ink);
        x += 20.0;
    }
    ui.painter().text(Pos2::new(x, rect.center().y), egui::Align2::LEFT_CENTER, label, f, ink);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A square button that is only an icon.
pub fn icon_button(ui: &mut Ui, icon: Icon, tip: &str, pal: &Pal, active: bool, enabled: bool) -> Response {
    icon_button_sized(ui, icon, tip, pal, active, enabled, 32.0)
}

/// The same, a size larger: what can be done with the things selected, above the files.
pub fn action_button(ui: &mut Ui, icon: Icon, tip: &str, pal: &Pal) -> Response {
    icon_button_sized(ui, icon, tip, pal, false, true, 38.0)
}

/// The same, faint and not to be pressed when `enabled` is false (the tip then says why).
pub fn action_button_if(ui: &mut Ui, icon: Icon, tip: &str, pal: &Pal, enabled: bool) -> Response {
    icon_button_sized(ui, icon, tip, pal, false, enabled, 38.0)
}

pub fn icon_button_sized(ui: &mut Ui, icon: Icon, tip: &str, pal: &Pal, active: bool, enabled: bool, side: f32) -> Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(side, side), if enabled { Sense::click() } else { Sense::hover() });
    let ink = if !enabled {
        pal.faint.gamma_multiply(0.5)
    } else if active {
        pal.accent
    } else if resp.hovered() {
        pal.text
    } else {
        pal.subtle
    };
    if active {
        ui.painter().rect_filled(rect, CornerRadius::same(8), pal.accent_soft);
    } else if resp.hovered() && enabled {
        ui.painter().rect_filled(rect, CornerRadius::same(8), pal.hover);
    }
    icons::draw(ui.painter(), rect.shrink(if side > 32.0 { 8.0 } else { 7.0 }), icon, ink);
    let resp = if enabled { resp.on_hover_cursor(egui::CursorIcon::PointingHand) } else { resp };
    resp.on_hover_text(tip)
}

/// A row of the side list: icon, words, and a number at the end.
pub fn nav_row(ui: &mut Ui, icon: Icon, label: &str, count: Option<String>, active: bool, pal: &Pal) -> Response {
    nav_row_sensed(ui, Sense::click(), icon, label, count, active, pal)
}

/// The same, answering as `sense` says (a row that can also be dragged to another place in its list).
pub fn nav_row_sensed(ui: &mut Ui, sense: Sense, icon: Icon, label: &str, count: Option<String>, active: bool, pal: &Pal) -> Response {
    nav_row_lit(ui, sense, icon, label, count, active, false, pal)
}

/// The same, `lit` as if the pointer were on it (the one Enter opens, among the pages found).
#[allow(clippy::too_many_arguments)]
pub fn nav_row_lit(ui: &mut Ui, sense: Sense, icon: Icon, label: &str, count: Option<String>, active: bool, lit: bool, pal: &Pal) -> Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 34.0), sense);
    let p = ui.painter();
    if active {
        p.rect_filled(rect, CornerRadius::same(9), pal.accent_soft);
    } else if resp.hovered() || lit {
        p.rect_filled(rect, CornerRadius::same(9), pal.hover);
    }
    let ink = if active { pal.accent } else { pal.subtle };
    icons::draw(p, Rect::from_min_size(Pos2::new(rect.min.x + 10.0, rect.center().y - 9.0), egui::vec2(18.0, 18.0)), icon, ink);
    let mut right = rect.max.x - 10.0;
    if let Some(c) = count {
        let f = font(11.5);
        let w = text_width(p, &c, f.clone());
        p.text(Pos2::new(right, rect.center().y), egui::Align2::RIGHT_CENTER, c, f, pal.faint);
        right -= w + 8.0;
    }
    let g = elided(p, label, font(14.0), if active { pal.text } else { pal.text.gamma_multiply(0.92) }, right - rect.min.x - 38.0);
    p.galley(Pos2::new(rect.min.x + 38.0, rect.center().y - g.size().y / 2.0), g, pal.text);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A tile of the control panel's start page: the caption, a line of how it stands (with a dot before it when
/// there is one), and a quieter line under it. The whole tile opens its page: by the pointer, or by Enter once
/// Tab has come to it.
#[allow(clippy::too_many_arguments)]
pub fn status_tile(ui: &mut Ui, width: f32, caption_text: &str, big: &str, small_text: &str, dot: Option<Color32>, pal: &Pal) -> Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(width, 96.0), Sense::click());
    let hot = resp.hovered() || resp.has_focus();
    let p = ui.painter();
    p.rect(rect, CornerRadius::same(12), pal.card, Stroke::new(1.0, if hot { pal.accent } else { pal.border }), StrokeKind::Inside);
    let inner = rect.shrink(16.0);
    p.text(inner.min, egui::Align2::LEFT_TOP, caption_text.to_uppercase(), font(11.0), pal.faint);
    let mut x = inner.min.x;
    let y = inner.min.y + 30.0;
    if let Some(ink) = dot {
        p.circle_filled(Pos2::new(x + 4.0, y), 4.0, ink);
        x += 14.0;
    }
    let g = elided(p, big, font(15.5), pal.text, inner.max.x - x);
    p.galley(Pos2::new(x, y - g.size().y / 2.0), g, pal.text);
    if !small_text.is_empty() {
        let g = elided(p, small_text, font(12.5), pal.subtle, inner.width());
        p.galley(Pos2::new(inner.min.x, y + 14.0), g, pal.subtle);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// The bar at the foot of a page with something typed and not saved: a dot, what it is, Discard and Save.
/// What was pressed: Some(true) Save, Some(false) Discard.
pub fn save_bar(ui: &mut Ui, failed: bool, pal: &Pal) -> Option<bool> {
    let mut out = None;
    let narrow = ui.available_width() < 520.0;
    ui.horizontal(|ui| {
        ui.set_min_height(32.0);
        let (r, _) = ui.allocate_exact_size(egui::vec2(6.0, 20.0), Sense::hover());
        ui.painter().circle_filled(r.center(), 3.0, if failed { pal.danger } else { pal.accent });
        ui.add_space(2.0);
        let (words, ink) = if failed { (t("Not saved: see above"), pal.danger) } else if narrow { (t("Unsaved"), pal.text) } else { (t("Unsaved changes"), pal.text) };
        ui.label(RichText::new(words).font(font(13.5)).color(ink));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            if primary_button(ui, t("Save"), None, None).on_hover_text(t("Ctrl+S, or Cmd+S on a Mac")).clicked() {
                out = Some(true);
            }
            if soft_button(ui, t("Discard"), None, pal, false).clicked() {
                out = Some(false);
            }
        });
    });
    out
}

/// A line of a menu: icon and words. Closes the menu when chosen.
pub fn menu_row(ui: &mut Ui, icon: Icon, label: &str, pal: &Pal, danger: bool) -> bool {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width().max(210.0), 30.0), Sense::click());
    let p = ui.painter();
    if resp.hovered() {
        p.rect_filled(rect, CornerRadius::same(7), pal.hover);
    }
    let ink = if danger { pal.danger } else { pal.text };
    icons::draw(p, Rect::from_min_size(Pos2::new(rect.min.x + 8.0, rect.center().y - 8.0), egui::vec2(16.0, 16.0)), icon, if danger { pal.danger } else { pal.subtle });
    p.text(Pos2::new(rect.min.x + 34.0, rect.center().y), egui::Align2::LEFT_CENTER, label, font(13.5), ink);
    if resp.clicked() {
        ui.close();
        return true;
    }
    false
}

/// A row of a menu that can't be chosen here, faint, with the reason under the pointer.
pub fn menu_row_off(ui: &mut Ui, icon: Icon, label: &str, tip: &str, pal: &Pal) {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width().max(210.0), 30.0), Sense::hover());
    let p = ui.painter();
    icons::draw(p, Rect::from_min_size(Pos2::new(rect.min.x + 8.0, rect.center().y - 8.0), egui::vec2(16.0, 16.0)), icon, pal.faint);
    p.text(Pos2::new(rect.min.x + 34.0, rect.center().y), egui::Align2::LEFT_CENTER, label, font(13.5), pal.faint);
    resp.on_hover_text(tip);
}

/// One of a few choices in a menu: a tick before the one that holds now.
pub fn menu_choice(ui: &mut Ui, on: bool, label: &str, pal: &Pal) -> bool {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width().max(210.0), 30.0), Sense::click());
    let p = ui.painter();
    if resp.hovered() {
        p.rect_filled(rect, CornerRadius::same(7), pal.hover);
    }
    if on {
        icons::draw(p, Rect::from_min_size(Pos2::new(rect.min.x + 8.0, rect.center().y - 8.0), egui::vec2(16.0, 16.0)), Icon::Check, pal.accent);
    }
    p.text(Pos2::new(rect.min.x + 34.0, rect.center().y), egui::Align2::LEFT_CENTER, label, font(13.5), pal.text);
    if resp.clicked() {
        ui.close();
        return true;
    }
    false
}

pub fn menu_line(ui: &mut Ui, pal: &Pal) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width().max(210.0), 9.0), Sense::hover());
    ui.painter().hline(rect.x_range(), rect.center().y, Stroke::new(1.0, pal.border));
}

/// A small rounded label (a tag). Returns true when its × was pressed.
pub fn chip(ui: &mut Ui, text: &str, pal: &Pal, removable: bool) -> bool {
    let f = font(12.0);
    let tw = text_width(ui.painter(), text, f.clone()).min(180.0);
    let w = tw + if removable { 34.0 } else { 18.0 };
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, 24.0), if removable { Sense::click() } else { Sense::hover() });
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(12), pal.accent_soft);
    let g = elided(p, text, f, pal.accent, 180.0);
    p.galley(Pos2::new(rect.min.x + 9.0, rect.center().y - g.size().y / 2.0), g, pal.accent);
    if removable {
        let x = Rect::from_center_size(Pos2::new(rect.max.x - 13.0, rect.center().y), egui::vec2(9.0, 9.0));
        icons::draw(p, x, Icon::Close, if resp.hovered() { pal.text } else { pal.accent });
        return resp.on_hover_text(t("Remove this tag")).clicked();
    }
    false
}

/// Several choices in one rounded bar; returns the one pressed.
pub fn segmented(ui: &mut Ui, choices: &[(&str, &str)], current: &str, pal: &Pal) -> Option<String> {
    let mut picked = None;
    // (Wrapped: in a narrow window the choices go on to a second line instead of off the edge.)
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);
        for (key, label) in choices {
            let f = font(13.5);
            let w = text_width(ui.painter(), label, f.clone()) + 28.0;
            let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, 32.0), Sense::click());
            let on = *key == current;
            let fill = if on { pal.accent_soft } else if resp.hovered() { pal.hover } else { pal.raised };
            ui.painter().rect(rect, CornerRadius::same(9), fill, Stroke::new(1.0, if on { pal.accent } else { pal.border }), StrokeKind::Inside);
            ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, *label, f, if on { pal.accent } else { pal.text });
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                picked = Some(key.to_string());
            }
        }
    });
    picked
}

/// The same as `segmented`, as one piece that never wraps: it fits in a bar laid out from either side.
pub fn segmented_line(ui: &mut Ui, choices: &[(&str, &str)], current: &str, pal: &Pal) -> Option<String> {
    let f = font(13.5);
    let widths: Vec<f32> = choices.iter().map(|(_, label)| text_width(ui.painter(), label, f.clone()) + 26.0).collect();
    let total = widths.iter().sum::<f32>() + 4.0 * (choices.len().saturating_sub(1)) as f32;
    let (all, _) = ui.allocate_exact_size(egui::vec2(total, 32.0), Sense::hover());
    let mut picked = None;
    let mut x = all.min.x;
    for ((key, label), w) in choices.iter().zip(widths) {
        let rect = Rect::from_min_size(Pos2::new(x, all.min.y), egui::vec2(w, 32.0));
        x += w + 4.0;
        let resp = ui.interact(rect, ui.scope_id().with(("segment", *key)), Sense::click());
        let on = *key == current;
        let fill = if on { pal.accent_soft } else if resp.hovered() { pal.hover } else { pal.raised };
        ui.painter().rect(rect, CornerRadius::same(9), fill, Stroke::new(1.0, if on { pal.accent } else { pal.border }), StrokeKind::Inside);
        ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, *label, f.clone(), if on { pal.accent } else { pal.text });
        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            picked = Some(key.to_string());
        }
    }
    picked
}

/// A card's caption to bring into view and light up for a moment: "Find a setting" opened its page.
struct Seek {
    caption: String,
    /// When the caption was first drawn (and brought into view).
    since: Option<f64>,
}

static SEEK: std::sync::Mutex<Option<Seek>> = std::sync::Mutex::new(None);

/// How long a sought caption stays lit, in seconds.
const SEEK_LIT: f64 = 1.5;

/// The card whose caption is this is brought into view where it is next drawn (None: none).
pub fn seek_caption(caption: Option<&str>) {
    if let Ok(mut s) = SEEK.lock() {
        *s = caption.map(|c| Seek { caption: c.to_string(), since: None });
    }
}

/// A small heading in capitals. The one sought (`seek_caption`) is brought into view and lit a moment.
pub fn caption(ui: &mut Ui, text: &str, pal: &Pal) {
    let now = ui.input(|i| i.time);
    let (lit, first) = SEEK
        .lock()
        .ok()
        .and_then(|mut s| {
            let s = s.as_mut().filter(|s| s.caption == text)?;
            let first = s.since.is_none();
            let since = *s.since.get_or_insert(now);
            Some((now - since < SEEK_LIT, first))
        })
        .unwrap_or((false, false));
    let r = ui.label(egui::RichText::new(text.to_uppercase()).font(font(11.0)).color(if lit { pal.accent } else { pal.faint }).extra_letter_spacing(0.8));
    if first {
        // (With the card's top edge in view too.)
        ui.scroll_to_rect(r.rect.expand2(egui::vec2(0.0, 24.0)), Some(egui::Align::Min));
    }
    if lit {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
    }
}

/// A small heading in capitals that is never sought: the groups of a side list.
pub fn list_caption(ui: &mut Ui, text: &str, pal: &Pal) {
    ui.label(egui::RichText::new(text.to_uppercase()).font(font(11.0)).color(pal.faint).extra_letter_spacing(0.8));
}

/// Two columns side by side, 14 apart, each laid out from the top with its text at the left (in a column's
/// own layout, text is stretched to both edges). `ctx` is handed to the left, then to the right.
pub fn two_columns<T: ?Sized>(ui: &mut Ui, ctx: &mut T, left: impl FnOnce(&mut T, &mut Ui), right: impl FnOnce(&mut T, &mut Ui)) {
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.x = 14.0;
        ui.columns(2, |cols| {
            cols[0].spacing_mut().item_spacing.x = 8.0;
            cols[0].with_layout(egui::Layout::top_down(egui::Align::Min), |ui| left(ctx, ui));
            cols[1].spacing_mut().item_spacing.x = 8.0;
            cols[1].with_layout(egui::Layout::top_down(egui::Align::Min), |ui| right(ctx, ui));
        });
    });
}

/// A step inside a card ("Server", "Finding people"): a small heading with room above it, under a thin line.
pub fn sub_caption(ui: &mut Ui, text: &str, pal: &Pal) {
    ui.add_space(10.0);
    let y = ui.cursor().top();
    ui.painter().hline(ui.max_rect().x_range(), y, Stroke::new(1.0, pal.border));
    ui.add_space(8.0);
    ui.label(egui::RichText::new(text.to_uppercase()).font(font(11.0)).color(pal.subtle).extra_letter_spacing(0.6));
    ui.add_space(2.0);
}

/// Two fields side by side, each half the width; one under the other in a narrow card.
pub fn field_pair(ui: &mut Ui, left: impl FnOnce(&mut Ui), right: impl FnOnce(&mut Ui)) {
    if ui.available_width() < 440.0 {
        left(ui);
        right(ui);
        return;
    }
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.x = 12.0;
        ui.columns(2, |cols| {
            cols[0].with_layout(egui::Layout::top_down(egui::Align::Min), left);
            cols[1].with_layout(egui::Layout::top_down(egui::Align::Min), right);
        });
    });
}

/// A fact in a detail view: what it is at the left (a fixed column), its value beside it, and the button that
/// changes it at the right (pressed: true).
pub fn fact_row(ui: &mut Ui, label: &str, value: &str, button: Option<&str>, pal: &Pal) -> bool {
    let mut pressed = false;
    ui.horizontal(|ui| {
        ui.set_min_height(34.0);
        let w = if ui.available_width() < 420.0 { 92.0 } else { 130.0 };
        let (cell, _) = ui.allocate_exact_size(egui::vec2(w, 20.0), Sense::hover());
        ui.painter().text(cell.left_center(), Align2::LEFT_CENTER, label, font(12.5), pal.subtle);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if let Some(b) = button {
                pressed = soft_button(ui, b, None, pal, false).clicked();
            }
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.add(egui::Label::new(RichText::new(value).font(font(13.5)).color(pal.text)).truncate());
            });
        });
    });
    pressed
}

/// A list with nothing in it yet: an icon, what is not there, one line why it helps, and the button that adds
/// one (pressed: true).
pub fn empty_state(ui: &mut Ui, icon: Icon, head: &str, line: &str, button: Option<&str>, pal: &Pal) -> bool {
    let mut pressed = false;
    ui.vertical_centered(|ui| {
        ui.add_space(18.0);
        let (cell, _) = ui.allocate_exact_size(egui::vec2(28.0, 28.0), Sense::hover());
        icons::draw(ui.painter(), cell, icon, pal.faint);
        ui.add_space(6.0);
        ui.label(RichText::new(head).font(font(14.5)).color(pal.text));
        ui.add(egui::Label::new(RichText::new(line).font(font(12.5)).color(pal.subtle)).wrap());
        if let Some(b) = button {
            ui.add_space(8.0);
            pressed = primary_button(ui, b, Some(Icon::Plus), None).clicked();
        }
        ui.add_space(14.0);
    });
    pressed
}

/// A card: a rounded panel with a border.
pub fn card<R>(ui: &mut Ui, pal: &Pal, add: impl FnOnce(&mut Ui) -> R) -> R {
    egui::Frame::new()
        .fill(pal.card)
        .stroke(Stroke::new(1.0, pal.border))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(egui::Margin::same(16))
        .show(ui, add)
        .inner
}

/// Draws `add` when it can be seen; when it can't (scrolled away), only takes the room it took the last time it
/// was drawn at this width. For long lists of things whose heights differ: only what is in sight is drawn.
pub fn when_seen(ui: &mut Ui, id: egui::Id, add: impl FnOnce(&mut Ui)) {
    let width = ui.available_width();
    let id = id.with(width.round() as i32);
    if let Some(height) = ui.data(|d| d.get_temp::<f32>(id)) {
        if !ui.is_rect_visible(Rect::from_min_size(ui.cursor().min, egui::vec2(width, height))) {
            ui.allocate_space(egui::vec2(width, height));
            return;
        }
    }
    let height = ui.scope(add).response.rect.height();
    ui.data_mut(|d| d.insert_temp(id, height));
}

/// A line to type in, with what it is for written above it.
pub fn field(ui: &mut Ui, label: &str, value: &mut String, secret: bool, hint: &str, pal: &Pal) -> Response {
    if !label.is_empty() {
        ui.label(RichText::new(label).font(font(12.5)).color(pal.subtle));
    }
    ui.add(egui::TextEdit::singleline(value).password(secret).hint_text(hint).desired_width(f32::INFINITY).font(font(14.0)).margin(Margin::symmetric(10, 7)))
}

/// One line of text that, too wide for `width`, loses its start instead of its end ("…_CLIENT_SECRET").
pub fn elided_left(p: &egui::Painter, text: &str, font: egui::FontId, color: Color32, width: f32) -> Arc<egui::Galley> {
    let whole = p.layout_no_wrap(text.to_owned(), font.clone(), color);
    if whole.size().x <= width {
        return whole;
    }
    let chars: Vec<char> = text.chars().collect();
    for start in 1..chars.len() {
        let rest: String = std::iter::once('…').chain(chars[start..].iter().copied()).collect();
        let g = p.layout_no_wrap(rest, font.clone(), color);
        if g.size().x <= width {
            return g;
        }
    }
    p.layout_no_wrap("…".into(), font, color)
}

/// The lock of a setting from the environment, and, with room for it, its variable before it, at the right end
/// of `rect`, leaving `keep` for what is at the left. Where the drawing begins.
fn lock_chip(ui: &mut Ui, rect: Rect, var: Option<&str>, keep: f32, pal: &Pal) -> f32 {
    let lock = Rect::from_center_size(Pos2::new(rect.max.x - 16.0, rect.center().y), egui::vec2(14.0, 14.0));
    icons::draw(ui.painter(), lock, Icon::Lock, pal.subtle);
    let mut left = lock.min.x;
    if let Some(v) = var.filter(|_| rect.width() >= 360.0) {
        let room = (lock.min.x - 8.0) - (rect.min.x + keep);
        if room > 40.0 {
            let g = elided_left(ui.painter(), v, mono(11.0), pal.faint, room);
            left = lock.min.x - 8.0 - g.size().x;
            // (The variable can be selected and copied whole, to look it up in the configuration.)
            crate::select::one(ui, ui.scope_id().with(("locked-var", v)), Pos2::new(left, rect.center().y - g.size().y / 2.0), g, pal.faint, v, *pal);
        }
    }
    left
}

/// A setting the server's environment gives, where its field would be: the value as plain text, as high as
/// a field so rows of two stay level, with the lock at the end and, in a wide field, the variable (`var`, None
/// for a field only held) before it (`tip` on hover). A secret shows only that it is set.
pub fn locked_field(ui: &mut Ui, label: &str, value: &str, secret: bool, var: Option<&str>, tip: &str, pal: &Pal) -> Response {
    if !label.is_empty() {
        ui.label(RichText::new(label).font(font(12.5)).color(pal.subtle));
    }
    let h = ui.painter().layout_no_wrap("Ag".into(), font(14.0), pal.text).size().y + 14.0;
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), h), Sense::hover());
    ui.painter().rect(rect, CornerRadius::same(6), pal.raised, Stroke::NONE, StrokeKind::Inside);
    let (text, color) = if secret { (t("Set"), pal.subtle) } else if value.is_empty() { (t("Empty"), pal.faint) } else { (value, pal.text) };
    // (The value keeps at least half the field, and all of itself when it is short.)
    let need = text_width(ui.painter(), text, font(14.0)) + 20.0;
    let keep = need.min(rect.width() / 2.0).max(20.0);
    let left = lock_chip(ui, rect, var, keep, pal);
    let g = elided(ui.painter(), text, font(14.0), color, left - rect.min.x - 18.0);
    let at = Pos2::new(rect.min.x + 10.0, rect.center().y - g.size().y / 2.0);
    if secret || value.is_empty() {
        ui.painter().galley(at, g, color);
    } else {
        // (A value the environment gives can be selected and copied.)
        crate::select::one(ui, ui.scope_id().with(("locked-value", label, var)), at, g, color, value, *pal);
    }
    resp.on_hover_text(tip)
}

/// A checkbox the server's environment gives: a box without its edge (so it isn't taken for one to tick), the
/// words as readable as a locked field's text, then the lock and, on a wide card, the variable.
pub fn locked_check(ui: &mut Ui, on: bool, label: &str, var: Option<&str>, tip: &str, pal: &Pal) {
    let row_w = ui.available_width();
    let resp = ui
        .horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let (r, _) = ui.allocate_exact_size(egui::vec2(16.0, 20.0), Sense::hover());
            let tick = Rect::from_center_size(r.center(), egui::vec2(15.0, 15.0));
            ui.painter().rect(tick, CornerRadius::same(4), pal.raised, Stroke::NONE, StrokeKind::Inside);
            if on {
                icons::draw(ui.painter(), tick.shrink(2.5), Icon::Check, pal.subtle);
            }
            ui.add(egui::Label::new(RichText::new(label).color(pal.text)).wrap());
            lock_and_var(ui, var.filter(|_| row_w >= 360.0), pal);
        })
        .response;
    resp.on_hover_text(tip);
}

/// The lock and, when given, the variable before it, as one piece in a row (cut from the left to fit).
pub fn lock_and_var(ui: &mut Ui, var: Option<&str>, pal: &Pal) {
    let want = var.map(|v| text_width(ui.painter(), v, mono(11.0)) + 8.0).unwrap_or(0.0) + 16.0;
    let (r, _) = ui.allocate_exact_size(egui::vec2(want.min(ui.available_width()).max(16.0), 20.0), Sense::hover());
    let lock = Rect::from_center_size(Pos2::new(r.max.x - 7.0, r.center().y), egui::vec2(14.0, 14.0));
    icons::draw(ui.painter(), lock, Icon::Lock, pal.subtle);
    if let Some(v) = var {
        let g = elided_left(ui.painter(), v, mono(11.0), pal.faint, (lock.min.x - 8.0 - r.min.x).max(8.0));
        crate::select::one(ui, ui.scope_id().with(("locked-var", v)), Pos2::new(lock.min.x - 8.0 - g.size().x, r.center().y - g.size().y / 2.0), g, pal.faint, v, *pal);
    }
}

/// The variable a setting has when the environment sets it (not when it is only held beside a secret).
pub fn set_var<'a>(env: &fileflop_shared::env::EnvView, name: &'a str) -> Option<&'a str> {
    env.set.iter().any(|s| s == name).then_some(name)
}

/// A field, or, when the environment sets it (`name`, its variable), the value locked.
#[allow(clippy::too_many_arguments)]
pub fn env_field(ui: &mut Ui, env: &fileflop_shared::env::EnvView, name: &str, label: &str, value: &mut String, secret: bool, hint: &str, pal: &Pal) {
    match env.lock(name) {
        Some(tip) => {
            locked_field(ui, label, value, secret, set_var(env, name), &tip, pal);
        }
        None => {
            field(ui, label, value, secret, hint, pal);
        }
    }
}

/// A checkbox, or, when the environment sets it, the box locked.
pub fn env_check(ui: &mut Ui, env: &fileflop_shared::env::EnvView, name: &str, on: &mut bool, label: &str, pal: &Pal) {
    match env.lock(name) {
        Some(tip) => locked_check(ui, *on, label, set_var(env, name), &tip, pal),
        None => {
            ui.checkbox(on, label);
        }
    }
}

/// The first thing on a card some of whose settings come from the environment: a quiet band with the lock,
/// saying how many and where they are changed. Nothing when none do.
pub fn env_banner(ui: &mut Ui, env: &fileflop_shared::env::EnvView, names: &[&str], pal: &Pal) {
    let n = names.iter().filter(|n| set_var(env, n).is_some()).count();
    let head = match n {
        0 => return,
        1 if names.len() == 1 => crate::lang::t("This setting comes from the environment.").to_string(),
        n if n == names.len() => crate::lang::t("All of these settings come from the environment.").to_string(),
        n => crate::lang::tn(n, "1 of these settings comes from the environment.", "{n} of these settings come from the environment."),
    };
    env_band(ui, &head, n == 1, pal);
}

/// The band itself: the lock, `head` in the text's colour, then where such settings are changed (`one`: the
/// head names one thing, so "it", else "them").
pub fn env_band(ui: &mut Ui, head: &str, one: bool, pal: &Pal) {
    egui::Frame::new().fill(pal.raised).corner_radius(CornerRadius::same(8)).inner_margin(Margin::symmetric(10, 6)).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let (r, _) = ui.allocate_exact_size(egui::vec2(14.0, 17.0), Sense::hover());
            icons::draw(ui.painter(), Rect::from_center_size(r.center(), egui::vec2(14.0, 14.0)), Icon::Lock, pal.subtle);
            // (No bold face in the fonts: the first sentence stands out by its darker colour.)
            let mut job = egui::text::LayoutJob::default();
            job.append(head, 0.0, egui::TextFormat::simple(font(12.5), pal.text));
            let rest = if one { crate::lang::t("Change it in the server's configuration; Fileflop reads it at start.") } else { crate::lang::t("Change them in the server's configuration; Fileflop reads it at start.") };
            job.append(&format!(" {rest}"), 0.0, egui::TextFormat::simple(font(12.5), pal.subtle));
            ui.add(egui::Label::new(job).wrap());
        });
    });
    ui.add_space(6.0);
}

/// A short answer under a form: red when something is wrong, green when it went well.
pub fn note(ui: &mut Ui, text: &str, bad: bool, pal: &Pal) {
    ui.add(egui::Label::new(RichText::new(text).font(font(12.5)).color(if bad { pal.danger } else { pal.good })).wrap());
}

/// Small grey words that explain.
pub fn small(ui: &mut Ui, text: &str, pal: &Pal) {
    ui.add(egui::Label::new(RichText::new(text).font(font(12.5)).color(pal.subtle)).wrap());
}

/// A small label in a rounded outline ("Admin", "view only").
pub fn tag(ui: &mut Ui, text: &str, pal: &Pal) {
    tag_ink(ui, text, pal.subtle, pal);
}

/// A tag with words in a colour of its own ("Installed" in the good colour); the response, for a hover text.
pub fn tag_ink(ui: &mut Ui, text: &str, ink: Color32, pal: &Pal) -> Response {
    let w = text_width(ui.painter(), text, font(11.5)) + 16.0;
    let (r, resp) = ui.allocate_exact_size(egui::vec2(w, 22.0), Sense::hover());
    ui.painter().rect(r, CornerRadius::same(11), pal.raised, Stroke::new(1.0, pal.border), StrokeKind::Inside);
    ui.painter().text(r.center(), Align2::CENTER_CENTER, text, font(11.5), ink);
    resp
}

/// Whether something is there, in a column at the right of its row: "Installed" in the good colour, or
/// "Not installed" quiet.
pub fn status_tag(ui: &mut Ui, text: &str, good: bool, pal: &Pal) -> Response {
    tag_ink(ui, text, if good { pal.good } else { pal.faint }, pal)
}

/// Where a row's buttons would be when the environment sets it: a "from environment" tag, its variable on hover.
pub fn env_tag(ui: &mut Ui, tip: &str, pal: &Pal) {
    tag_ink(ui, t("from environment"), pal.subtle, pal).on_hover_text(tip);
}

/// The first row of a list card: a few grey words (how many there are) and, at the right, the main button
/// that opens the form to add one (`button` None while that form is open). True when it was pressed.
pub fn list_head(ui: &mut Ui, words: &str, button: Option<&str>, pal: &Pal) -> bool {
    let mut pressed = false;
    ui.horizontal(|ui| {
        ui.set_min_height(36.0);
        ui.add(egui::Label::new(RichText::new(words).font(font(12.5)).color(pal.subtle)).truncate());
        if let Some(b) = button {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                pressed = primary_button(ui, b, Some(Icon::Plus), None).clicked();
            });
        }
    });
    pressed
}

/// The end of a form that adds something: its main button, and Cancel beside it. (ok pressed, cancel pressed)
/// Enter in one of the form's one-line fields counts as the main button (see `enter_submits`).
pub fn form_buttons(ui: &mut Ui, ok: &str, pal: &Pal) -> (bool, bool) {
    let mut out = (enter_submits(ui), false);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        out.0 |= primary_button(ui, ok, Some(Icon::Plus), None).clicked();
        out.1 = soft_button(ui, t("Cancel"), None, pal, false).clicked();
    });
    out
}

/// True when Enter was just pressed in a one-line field of the form drawn so far in `ui` (called where the
/// form's main button is, after its fields). A one-line field gives up the keys on Enter, so: the field of this
/// form that had the keys at the last pass hasn't any more, and Enter is down. Nothing else counts: a field
/// elsewhere (as "Find a setting", or one in a dialog over the form), a multi-line field (Enter stays in it, as a
/// new line), or a button with the keys (Enter presses that button itself).
pub fn enter_submits(ui: &Ui) -> bool {
    let ctx = ui.ctx();
    let key = ui.scope_id().with("enter-submits");
    let pass = ctx.cumulative_pass_nr();
    let before: Option<(u64, egui::Id)> = ctx.data(|d| d.get_temp(key)).flatten();
    let now = ctx.memory(|m| m.focused());
    // (What has the keys now, when it is a field of this form: in the same layer, inside what was drawn of it.)
    let area = ui.min_rect().expand(2.0);
    let here = now.filter(|id| egui::TextEdit::load_state(ctx, *id).is_some() && ctx.read_response(*id).is_some_and(|r| r.layer_id == ui.layer_id() && area.contains_rect(r.rect)));
    ctx.data_mut(|d| d.insert_temp(key, here.map(|id| (pass, id))));
    entered(ui.input(|i| i.key_pressed(egui::Key::Enter)), before, pass, now)
}

/// The rule of `enter_submits`: Enter is down, and the form's field that had the keys at the pass just before
/// (`before`: that pass and the field) has lost them.
pub fn entered(enter: bool, before: Option<(u64, egui::Id)>, pass: u64, now: Option<egui::Id>) -> bool {
    match before {
        Some((at, id)) => enter && at + 1 == pass && now != Some(id),
        None => false,
    }
}

/// The small arrow at the right end of a row that opens something.
pub fn row_chevron(p: &egui::Painter, row: Rect, pal: &Pal) {
    icons::draw(p, Rect::from_center_size(Pos2::new(row.max.x - 16.0, row.center().y), egui::vec2(14.0, 14.0)), Icon::Right, pal.faint);
}

/// A column of a table of `list_row`s: its name in the head, its width, and whether it takes a share of
/// what is left over (a path, which reads better the more of it is seen).
#[derive(Clone, Copy, Debug)]
pub struct TableCol {
    pub label: &'static str,
    pub width: f32,
    pub grow: bool,
}

/// Room between two columns.
const COL_GAP: f32 = 12.0;

/// How a table's rows are laid out at one width: what is before the name (its mark), what is after the last
/// column (the arrow, or a button), the name's own width, and where each column is (None: it didn't fit, and
/// its words go to the row's second line).
#[derive(Clone, Debug, PartialEq)]
pub struct TableFit {
    pub lead: f32,
    pub tail: f32,
    pub name: f32,
    pub cols: Vec<Option<(f32, f32)>>,
}

/// The columns that fit beside a name that keeps at least `name_min`: those of `drop` go first, in its order.
/// The name and the growing columns share what is left over.
pub fn fit_table(width: f32, lead: f32, tail: f32, name_min: f32, cols: &[TableCol], drop: &[usize]) -> TableFit {
    let room = (width - lead - tail).max(0.0);
    let mut shown = vec![true; cols.len()];
    let need = |shown: &[bool]| cols.iter().zip(shown).filter(|(_, s)| **s).map(|(c, _)| c.width + COL_GAP).sum::<f32>();
    for &d in drop {
        if room - need(&shown) >= name_min {
            break;
        }
        if d < shown.len() {
            shown[d] = false;
        }
    }
    let rest = (room - need(&shown)).max(0.0);
    let sharers = 1 + cols.iter().zip(&shown).filter(|(c, s)| **s && c.grow).count();
    let extra = (rest - name_min).max(0.0) / sharers as f32;
    let name = if rest > name_min { name_min + extra } else { rest };
    let mut x = lead + name + COL_GAP;
    let cols = cols
        .iter()
        .zip(&shown)
        .map(|(c, s)| {
            s.then(|| {
                let w = c.width + if c.grow { extra } else { 0.0 };
                let at = (x, w);
                x += w + COL_GAP;
                at
            })
        })
        .collect();
    TableFit { lead, tail, name, cols }
}

/// How many of a row's tags fit after its name in the name's cell (the rest go to the second line, as words).
/// The name is never cut for a tag.
pub fn tags_that_fit(cell: f32, name: f32, tags: &[f32]) -> usize {
    let mut used = name;
    for (i, t) in tags.iter().enumerate() {
        used += 6.0 + t;
        if used > cell {
            return i;
        }
    }
    tags.len()
}

/// What is drawn before a row's name.
#[derive(Clone, Copy)]
pub enum RowMark {
    Icon(Icon),
    /// A painted dot: how something stands (reached, not yet, can't be reached).
    Dot(Color32),
}

/// One row of a list or table: its mark, name and tags, a second line, and a cell for each column.
pub struct RowLook<'a> {
    pub mark: RowMark,
    pub name: &'a str,
    /// Off or ended: the name in the faint colour.
    pub off: bool,
    pub tags: &'a [(String, Color32)],
    pub second: &'a str,
    /// One for each column: its words, their colour, and whether a cut takes their start (a path).
    pub cells: &'a [(String, Color32, bool)],
}

/// A row is this high.
pub const ROW_HIGH: f32 = 46.0;

/// The names of a table's columns over its rows (nothing when only the name fits).
pub fn table_head(ui: &mut Ui, fit: &TableFit, name: &str, cols: &[TableCol], pal: &Pal) {
    if fit.cols.iter().all(|c| c.is_none()) {
        return;
    }
    let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 26.0), Sense::hover());
    let p = ui.painter();
    p.text(Pos2::new(r.min.x + fit.lead, r.center().y), Align2::LEFT_CENTER, name, font(12.0), pal.faint);
    for (c, at) in cols.iter().zip(&fit.cols) {
        if let Some((x, _)) = at {
            p.text(Pos2::new(r.min.x + x, r.center().y), Align2::LEFT_CENTER, crate::lang::look(c.label), font(12.0), pal.faint);
        }
    }
    p.hline(r.x_range(), r.max.y, Stroke::new(1.0, pal.border));
    ui.add_space(2.0);
}

/// A row of a list: `opens` makes the whole of it a button with the arrow at its end (Tab reaches it, Enter
/// opens it); otherwise the caller puts its action in the row's end (`fit.tail` wide). Columns that didn't fit
/// and tags without room move into the second line, so nothing is hidden at any width.
pub fn list_row(ui: &mut Ui, fit: &TableFit, row: &RowLook, opens: bool, pal: &Pal) -> Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), ROW_HIGH), if opens { Sense::click() } else { Sense::hover() });
    if !ui.is_rect_visible(rect) {
        return resp;
    }
    let p = ui.painter().clone();
    if opens && (resp.hovered() || resp.has_focus()) {
        p.rect_filled(rect, CornerRadius::same(9), pal.hover);
    }
    if resp.has_focus() {
        p.rect_stroke(rect, CornerRadius::same(9), Stroke::new(1.5, pal.accent), StrokeKind::Inside);
    }
    let mid = Pos2::new(rect.min.x + 20.0, rect.center().y);
    match row.mark {
        RowMark::Icon(i) => icons::draw(&p, Rect::from_center_size(mid, egui::vec2(18.0, 18.0)), i, pal.accent),
        RowMark::Dot(c) => {
            p.circle_filled(mid, 3.5, c);
        }
    }
    if opens {
        row_chevron(&p, rect, pal);
    }
    // The second line: what was given, then tags and columns without room.
    let name_ink = if row.off { pal.faint } else { pal.text };
    let name_w = text_width(&p, row.name, font(14.0));
    let tag_ws: Vec<f32> = row.tags.iter().map(|(t, _)| text_width(&p, t, font(11.5)) + 16.0).collect();
    let fit_n = tags_that_fit(fit.name - 8.0, name_w, &tag_ws);
    let mut second: Vec<String> = Vec::new();
    if !row.second.is_empty() {
        second.push(row.second.to_string());
    }
    second.extend(row.tags[fit_n..].iter().map(|(t, _)| t.clone()));
    for (cell, at) in row.cells.iter().zip(&fit.cols) {
        if at.is_none() && !cell.0.is_empty() {
            second.push(cell.0.clone());
        }
    }
    let second = second.join(" · ");
    let x0 = rect.min.x + fit.lead;
    let top = if second.is_empty() { rect.center().y - 10.0 } else { rect.min.y + 6.0 };
    let g = elided(&p, row.name, font(14.0), name_ink, fit.name - 8.0);
    let mut x = x0 + g.size().x;
    p.galley(Pos2::new(x0, top), g, name_ink);
    for ((t, ink), w) in row.tags.iter().zip(&tag_ws).take(fit_n) {
        let r = Rect::from_min_size(Pos2::new(x + 6.0, top - 1.0), egui::vec2(*w, 22.0));
        p.rect(r, CornerRadius::same(11), pal.raised, Stroke::new(1.0, pal.border), StrokeKind::Inside);
        p.text(r.center(), Align2::CENTER_CENTER, t, font(11.5), *ink);
        x = r.max.x;
    }
    if !second.is_empty() {
        // (Under the name and any column it can use: it runs to the end of the row.)
        let room = rect.max.x - fit.tail - x0 - 8.0;
        let g = elided(&p, &second, font(11.5), pal.faint, room);
        p.galley(Pos2::new(x0, rect.min.y + 25.0), g, pal.faint);
    }
    let second_room = second.is_empty();
    for (cell, at) in row.cells.iter().zip(&fit.cols) {
        if let Some((cx, w)) = at {
            let g = if cell.2 { elided_left(&p, &cell.0, font(13.0), cell.1, *w) } else { elided(&p, &cell.0, font(13.0), cell.1, *w) };
            // (With a second line under the name, the cells keep to the first, so the two don't meet.)
            let y = if second_room { rect.center().y - g.size().y / 2.0 } else { top + 1.0 };
            p.galley(Pos2::new(rect.min.x + cx, y), g, cell.1);
        }
    }
    if opens {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    }
}

/// A button at the end of a row that doesn't open (`fit.tail` wide). True when pressed.
pub fn row_action(ui: &mut Ui, row: Rect, fit: &TableFit, label: &str, pal: &Pal) -> bool {
    let r = Rect::from_min_max(Pos2::new(row.max.x - fit.tail, row.min.y), Pos2::new(row.max.x - 4.0, row.max.y));
    ui.scope_builder(egui::UiBuilder::new().max_rect(r).layout(egui::Layout::right_to_left(egui::Align::Center)), |ui| soft_button(ui, label, None, pal, true).clicked()).inner
}

/// Under a row whose Revoke was pressed once: what it does, the red button that does it, and Cancel. Some(true)
/// revoke, Some(false) cancel.
pub fn revoke_step(ui: &mut Ui, button: &str, what: &str, pal: &Pal) -> Option<bool> {
    let mut out = None;
    egui::Frame::new().fill(pal.raised).corner_radius(CornerRadius::same(9)).inner_margin(Margin::symmetric(12, 8)).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        // (The words on a line of their own when they don't fit beside the buttons, so none wraps around them.)
        let words = text_width(ui.painter(), what, font(12.5));
        let buttons = text_width(ui.painter(), button, font(14.0)) + text_width(ui.painter(), t("Cancel"), font(14.0)) + 110.0;
        let fits = words + buttons <= ui.available_width();
        if !fits {
            ui.label(RichText::new(what).font(font(12.5)).color(pal.text));
            ui.add_space(2.0);
        }
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(8.0, 6.0);
            if fits {
                ui.label(RichText::new(what).font(font(12.5)).color(pal.text));
            }
            if soft_button(ui, button, Some(Icon::Trash), pal, true).clicked() {
                out = Some(true);
            }
            if soft_button(ui, t("Cancel"), None, pal, false).clicked() {
                out = Some(false);
            }
        });
    });
    ui.add_space(4.0);
    out
}

/// A field to narrow a list by what is typed (at the left of its head).
pub fn find_field(ui: &mut Ui, text: &mut String, hint: &str, room: f32) -> Response {
    ui.add(egui::TextEdit::singleline(text).hint_text(hint).desired_width(room.clamp(140.0, 320.0)).font(font(13.5)).margin(Margin::symmetric(10, 6)))
}

/// "More about this": a quiet button that unfolds a longer explanation under it (folded at first; kept per
/// `id` while the page is open).
pub fn more_about(ui: &mut Ui, id: &str, pal: &Pal, add: impl FnOnce(&mut Ui)) {
    let key = egui::Id::unique(("more-about", id));
    let open = ui.ctx().data(|d| d.get_temp::<bool>(key)).unwrap_or(false);
    ui.add_space(4.0);
    if soft_button(ui, t("More about this"), Some(if open { Icon::Up } else { Icon::Down }), pal, false).clicked() {
        ui.ctx().data_mut(|d| d.insert_temp(key, !open));
    }
    if open {
        add(ui);
    }
}

/// A quiet line that folds what follows it in or out: an arrow and its words (wrapped, never cut). `open_at_first`
/// is how it starts; then it is kept per `id` while the page is open. True while open.
pub fn fold_line(ui: &mut Ui, id: &str, words: &str, open_at_first: bool, pal: &Pal) -> bool {
    let key = egui::Id::unique(("fold-line", id));
    let open = ui.ctx().data(|d| d.get_temp::<bool>(key)).unwrap_or(open_at_first);
    let resp = ui
        .horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let (r, icon) = ui.allocate_exact_size(egui::vec2(14.0, 18.0), Sense::click());
            let label = ui.add(egui::Label::new(RichText::new(words).font(font(12.5)).color(pal.subtle)).sense(Sense::click()).wrap());
            let hot = icon.hovered() || label.hovered();
            icons::draw(ui.painter(), Rect::from_center_size(r.center(), egui::vec2(12.0, 12.0)), if open { Icon::Down } else { Icon::Right }, if hot { pal.text } else { pal.subtle });
            icon.union(label)
        })
        .inner;
    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
        ui.ctx().data_mut(|d| d.insert_temp(key, !open));
    }
    open
}

/// The head of a view of one thing (a section, a user, a "New …" form): a quiet way back above, the thing's
/// name as the title, with its tags (and a pencil to rename it), and a line of its facts. True when the way back
/// was taken (also by Esc, when `esc` and no field has the keys).
pub fn view_head(ui: &mut Ui, back: &str, title: &str, tags: &[(String, Color32)], line: &str, pencil: Option<&mut bool>, esc: bool, pal: &Pal) -> bool {
    let mut gone;
    {
        let w = text_width(ui.painter(), back, font(12.5));
        let (r, resp) = ui.allocate_exact_size(egui::vec2(w + 18.0, 20.0), Sense::click());
        let ink = if resp.hovered() { pal.text } else { pal.subtle };
        icons::draw(ui.painter(), Rect::from_center_size(Pos2::new(r.min.x + 6.0, r.center().y), egui::vec2(12.0, 12.0)), Icon::Left, ink);
        ui.painter().text(Pos2::new(r.min.x + 18.0, r.center().y), Align2::LEFT_CENTER, back, font(12.5), ink);
        if resp.hovered() {
            ui.painter().hline(egui::Rangef::new(r.min.x + 18.0, r.max.x), r.center().y + 8.0, Stroke::new(1.0, ink));
        }
        gone = resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked();
    }
    ui.add_space(2.0);
    if esc && !ui.ctx().text_edit_focused() && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        gone = true;
    }
    // (No title: the caller draws its own row there, such as the field to rename it.)
    if !title.is_empty() {
        title_row(ui, title, tags, pencil, pal);
    }
    if !line.is_empty() {
        ui.add(egui::Label::new(RichText::new(line).font(font(13.5)).color(pal.subtle)).wrap());
    }
    ui.add_space(12.0);
    gone
}

/// A view's title, its tags after it (on the next line when there is no room), and the pencil.
pub fn title_row(ui: &mut Ui, title: &str, tags: &[(String, Color32)], pencil: Option<&mut bool>, pal: &Pal) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(6.0, 4.0);
        ui.add(egui::Label::new(RichText::new(title).font(display(22.0)).color(pal.text)).wrap());
        if let Some(p) = pencil {
            if icon_button(ui, Icon::Pencil, t("Rename"), pal, false, true).clicked() {
                *p = true;
            }
        }
        for (t, ink) in tags {
            tag_ink(ui, t, *ink, pal);
        }
    });
}

/// The last thing of a view: its one dangerous act, alone at the right under a line (true: pressed); or,
/// with `why`, only those words where it would be.
pub fn view_end(ui: &mut Ui, label: &str, why: Option<&str>, pal: &Pal) -> bool {
    ui.add_space(18.0);
    ui.painter().hline(ui.max_rect().x_range(), ui.cursor().min.y, Stroke::new(1.0, pal.border));
    ui.add_space(12.0);
    let mut pressed = false;
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| match why {
        Some(w) => {
            ui.label(RichText::new(w).font(font(12.5)).color(pal.subtle));
        }
        None => pressed = soft_button(ui, label, Some(Icon::Trash), pal, true).clicked(),
    });
    pressed
}

/// A switch for a whole feature: its name, and Off | On at the right, always in that order. It saves at once;
/// a checkbox is part of a form and waits for Save. The new state when it was changed.
pub fn switch_row(ui: &mut Ui, label: &str, on: bool, pal: &Pal) -> Option<bool> {
    let mut out = None;
    ui.horizontal(|ui| {
        ui.set_min_height(32.0);
        let pair = text_width(ui.painter(), crate::lang::t("Off"), font(13.5)) + text_width(ui.painter(), crate::lang::t("On"), font(13.5)) + 56.0;
        ui.scope(|ui| {
            ui.set_max_width((ui.available_width() - pair - 8.0).max(40.0));
            ui.add(egui::Label::new(RichText::new(label).font(font(14.5)).color(pal.text)).truncate());
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            // (One piece laid out from its own left: a layout from the right doesn't turn it round.)
            // (Each pair an id of its own: several switches share a card.)
            if let Some(pick) = ui.push_id(("switch", label), |ui| segmented_line(ui, &[("off", crate::lang::t("Off")), ("on", crate::lang::t("On"))], if on { "on" } else { "off" }, pal)).inner {
                if (pick == "on") != on {
                    out = Some(pick == "on");
                }
            }
        });
    });
    out
}

/// A switch the server's environment sets: its name, and in place of the pair the word it stands at, with the
/// lock and, with room for it, the variable.
pub fn locked_switch_row(ui: &mut Ui, label: &str, on: bool, var: Option<&str>, tip: &str, pal: &Pal) {
    let wide = ui.available_width() >= 360.0;
    ui.horizontal(|ui| {
        ui.set_min_height(32.0);
        ui.add(egui::Label::new(RichText::new(label).font(font(14.5)).color(pal.text)).truncate());
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            ui.label(RichText::new(if on { crate::lang::t("On") } else { crate::lang::t("Off") }).font(font(13.5)).color(pal.text));
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| lock_and_var(ui, var.filter(|_| wide), pal));
            });
        });
    })
    .response
    .on_hover_text(tip);
}

/// What a feature switched off means: "Off:" in the text's colour, the rest quiet. (Red is kept for what is
/// risky.)
pub fn off_line(ui: &mut Ui, text: &str, pal: &Pal) {
    let (head, rest) = match text.split_once(':') {
        Some((h, r)) => (format!("{h}:"), r.to_string()),
        None => (String::new(), text.to_string()),
    };
    let mut job = egui::text::LayoutJob::default();
    job.append(&head, 0.0, egui::TextFormat::simple(font(12.5), pal.text));
    job.append(&rest, 0.0, egui::TextFormat::simple(font(12.5), pal.subtle));
    ui.add(egui::Label::new(job).wrap());
}

/// A card's caption with its state at the right ("On", "Off", "Failing"), in the colour given.
pub fn caption_tag(ui: &mut Ui, text: &str, state: Option<(&str, Color32)>, pal: &Pal) {
    // (The tag is painted beside the caption, not laid out: the caption keeps its height, so the captions of
    // two cards side by side stay on one line.)
    let top = ui.cursor().top();
    caption(ui, text, pal);
    if let Some((words, ink)) = state {
        let mid = (top + ui.min_rect().bottom()) / 2.0;
        let w = text_width(ui.painter(), words, font(11.5)) + 16.0;
        let r = egui::Rect::from_min_size(egui::pos2(ui.max_rect().right() - w, mid - 11.0), egui::vec2(w, 22.0));
        ui.painter().rect(r, CornerRadius::same(11), pal.raised, Stroke::new(1.0, pal.border), StrokeKind::Inside);
        ui.painter().text(r.center(), Align2::CENTER_CENTER, words, font(11.5), ink);
    }
}

/// A folder of the server that was chosen, or that none is yet.
pub fn folder_line(ui: &mut Ui, folder: &Option<String>, pal: &Pal) {
    let text = folder.clone().unwrap_or_else(|| t("No folder chosen yet").into());
    ui.add(egui::Label::new(RichText::new(text).font(mono(12.0)).color(if folder.is_some() { pal.text } else { pal.faint })).wrap());
}

/// A rating as five small circles, filled up to `current`. Returns the rating chosen with a click:
/// a click on the current one takes it away (0). `enabled` false: only shown.
pub fn rating_marks(ui: &mut Ui, current: u8, pal: &Pal, enabled: bool) -> Option<u8> {
    let (size, gap) = (14.0, 6.0);
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(5.0 * size + 4.0 * gap, 18.0), if enabled { Sense::click() } else { Sense::hover() });
    let mark_at = |x: f32| -> u8 { (((x - rect.min.x) / (size + gap)).floor() as i32 + 1).clamp(1, 5) as u8 };
    let hovered = resp.hover_pos().filter(|_| enabled).map(|p| mark_at(p.x));
    let p = ui.painter();
    for i in 1..=5u8 {
        let c = Pos2::new(rect.min.x + size / 2.0 + (i - 1) as f32 * (size + gap), rect.center().y);
        let lit = hovered.map(|h| i <= h).unwrap_or(i <= current);
        if lit {
            p.circle_filled(c, size / 2.0, if hovered.is_some() && i > current { pal.star.gamma_multiply(0.6) } else { pal.star });
        } else {
            p.circle_stroke(c, size / 2.0 - 0.75, Stroke::new(1.5, pal.faint));
        }
    }
    let words = match (enabled, current) {
        (true, 0) => t("Click to rate, one to five").to_string(),
        (true, n) => tf("Rated {n} of 5. Click it again to take it away", &[("n", &n)]),
        (false, 0) => t("No rating").to_string(),
        (false, n) => tf("Rated {n} of 5", &[("n", &n)]),
    };
    let resp = if enabled { resp.on_hover_cursor(egui::CursorIcon::PointingHand) } else { resp }.on_hover_text(words);
    if enabled && resp.clicked() {
        let n = resp.interact_pointer_pos().map(|p| mark_at(p.x))?;
        return Some(if n == current { 0 } else { n });
    }
    None
}

/// A row of a list to tick: a box, the words, and a few grey words at the end. Returns true when clicked.
pub fn tick_row(ui: &mut Ui, label: &str, right: &str, on: bool, pal: &Pal) -> bool {
    let (row, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 30.0), Sense::click());
    if on {
        ui.painter().rect_filled(row, CornerRadius::same(7), pal.accent_soft);
    } else if resp.hovered() {
        ui.painter().rect_filled(row, CornerRadius::same(7), pal.hover);
    }
    let tick = Rect::from_min_size(Pos2::new(row.min.x + 8.0, row.center().y - 8.0), egui::vec2(16.0, 16.0));
    ui.painter().rect(tick, CornerRadius::same(4), if on { pal.accent } else { pal.card }, Stroke::new(1.0, if on { pal.accent } else { pal.border }), StrokeKind::Inside);
    if on {
        icons::draw(ui.painter(), tick.shrink(2.0), Icon::Check, pal.on_accent);
    }
    let rw = if right.is_empty() { 0.0 } else { text_width(ui.painter(), right, font(12.0)) + 8.0 };
    let g = elided(ui.painter(), label, font(13.5), pal.text, row.width() - 40.0 - rw);
    ui.painter().galley(Pos2::new(row.min.x + 32.0, row.center().y - g.size().y / 2.0), g, pal.text);
    if !right.is_empty() {
        ui.painter().text(Pos2::new(row.max.x - 8.0, row.center().y), Align2::RIGHT_CENTER, right, font(12.0), pal.subtle);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// One of a few choices, of which exactly one is on: a round mark and the words. Returns true when clicked.
pub fn choice_row(ui: &mut Ui, label: &str, on: bool, pal: &Pal) -> bool {
    let (row, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 30.0), Sense::click());
    if on {
        ui.painter().rect_filled(row, CornerRadius::same(7), pal.accent_soft);
    } else if resp.hovered() {
        ui.painter().rect_filled(row, CornerRadius::same(7), pal.hover);
    }
    let centre = Pos2::new(row.min.x + 16.0, row.center().y);
    ui.painter().circle(centre, 8.0, pal.card, Stroke::new(1.0, if on { pal.accent } else { pal.border }));
    if on {
        ui.painter().circle_filled(centre, 4.5, pal.accent);
    }
    let g = elided(ui.painter(), label, font(13.5), pal.text, row.width() - 40.0);
    ui.painter().galley(Pos2::new(row.min.x + 32.0, row.center().y - g.size().y / 2.0), g, pal.text);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// A day to type ("2027-03-31") or to pick: the line to type in, and beside it a calendar that opens a month
/// to click a day in, with a few usual choices under it. Empty means no day. True when the day was changed.
pub fn date_field(ui: &mut Ui, label: &str, value: &mut String, hint: &str, pal: &Pal) -> bool {
    use chrono::{Datelike, Days, Months, NaiveDate};
    if !label.is_empty() {
        ui.label(RichText::new(label).font(font(12.5)).color(pal.subtle));
    }
    let before = value.clone();
    let today = chrono::DateTime::from_timestamp(fileflop_shared::model::now() as i64, 0).map(|t| t.date_naive()).unwrap_or_default();
    let chosen = NaiveDate::parse_from_str(value.trim(), "%Y-%m-%d").ok();
    let odd = !value.trim().is_empty() && chosen.is_none();
    let id = ui.next_auto_id();
    let button = ui
        .allocate_ui_with_layout(egui::vec2(ui.available_width(), 34.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let button = icon_button(ui, Icon::Calendar, t("Pick a day"), pal, false, true);
            ui.add(egui::TextEdit::singleline(value).hint_text(hint).desired_width(f32::INFINITY).font(font(14.0)).margin(Margin::symmetric(10, 7)).text_color_opt(odd.then_some(pal.danger)));
            button
        })
        .inner;
    if odd {
        ui.label(RichText::new(t("A day is written like 2027-03-31.")).font(font(12.0)).color(pal.danger));
    } else if let Some(d) = chosen {
        // What was typed, read back in words, so a slip shows.
        let words = crate::lang::tf("{weekday} {day} {month} {year}", &[("weekday", &fileflop_shared::words::day(d.weekday().num_days_from_monday())), ("day", &d.day()), ("month", &fileflop_shared::words::month(d.month())), ("year", &d.year())]);
        ui.label(RichText::new(if d < today { crate::lang::tf("{day}, which has passed", &[("day", &words)]) } else { words }).font(font(12.0)).color(if d < today { pal.danger } else { pal.subtle }));
    }
    egui::Popup::menu(&button).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        ui.set_width(7.0 * 34.0);
        ui.spacing_mut().item_spacing = egui::vec2(0.0, 2.0);
        // The month shown: kept while the calendar is open; first the chosen day's, or this month.
        let month_id = id.with("month");
        let start = chosen.filter(|d| *d >= today).unwrap_or(today).with_day(1).unwrap_or(today);
        let mut month: NaiveDate = ui.memory(|m| m.data.get_temp(month_id)).unwrap_or(start);
        ui.horizontal(|ui| {
            if icon_button(ui, Icon::Left, t("The month before"), pal, false, true).clicked() {
                month = month.checked_sub_months(Months::new(1)).unwrap_or(month);
            }
            let (r, _) = ui.allocate_exact_size(egui::vec2(7.0 * 34.0 - 64.0, 32.0), Sense::hover());
            ui.painter().text(r.center(), Align2::CENTER_CENTER, crate::lang::tf("{month} {year}", &[("month", &fileflop_shared::words::month(month.month())), ("year", &month.year())]), font(14.0), pal.text);
            if icon_button(ui, Icon::Right, t("The month after"), pal, false, true).clicked() {
                month = month.checked_add_months(Months::new(1)).unwrap_or(month);
            }
        });
        ui.horizontal(|ui| {
            for name in (0..7).map(fileflop_shared::words::day_short) {
                let (r, _) = ui.allocate_exact_size(egui::vec2(34.0, 22.0), Sense::hover());
                ui.painter().text(r.center(), Align2::CENTER_CENTER, name, font(11.5), pal.faint);
            }
        });
        let mut picked: Option<Option<NaiveDate>> = None;
        let mut day = month.checked_sub_days(Days::new(month.weekday().num_days_from_monday() as u64)).unwrap_or(month);
        for week in 0..6 {
            // (A sixth row that is wholly next month isn't drawn.)
            if week > 3 && day.month() != month.month() {
                break;
            }
            ui.horizontal(|ui| {
                for _ in 0..7 {
                    let inside = day.month() == month.month();
                    let (r, resp) = ui.allocate_exact_size(egui::vec2(34.0, 30.0), if inside { Sense::click() } else { Sense::hover() });
                    let cell = r.shrink(1.5);
                    let is_chosen = chosen == Some(day);
                    if is_chosen {
                        ui.painter().rect_filled(cell, CornerRadius::same(8), pal.accent);
                    } else if inside && resp.hovered() {
                        ui.painter().rect_filled(cell, CornerRadius::same(8), pal.hover);
                    }
                    if day == today && !is_chosen {
                        ui.painter().rect_stroke(cell, CornerRadius::same(8), Stroke::new(1.0, pal.accent), StrokeKind::Inside);
                    }
                    let ink = if is_chosen {
                        pal.on_accent
                    } else if !inside {
                        pal.faint.gamma_multiply(0.45)
                    } else if day < today {
                        pal.faint
                    } else {
                        pal.text
                    };
                    ui.painter().text(cell.center(), Align2::CENTER_CENTER, day.day().to_string(), font(13.0), ink);
                    if inside && resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        picked = Some(Some(day));
                    }
                    day = day.succ_opt().unwrap_or(day);
                }
            });
        }
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);
            for (words, months) in [(t("In a month"), 1), (t("In 3 months"), 3), (t("In a year"), 12)] {
                if soft_button(ui, words, None, pal, false).clicked() {
                    picked = Some(today.checked_add_months(Months::new(months)));
                }
            }
            if soft_button(ui, t("Never"), None, pal, false).clicked() {
                picked = Some(None);
            }
        });
        ui.memory_mut(|m| m.data.insert_temp(month_id, month));
        if let Some(day) = picked {
            *value = day.map(|d| d.format("%Y-%m-%d").to_string()).unwrap_or_default();
            ui.memory_mut(|m| m.data.remove::<NaiveDate>(month_id));
            ui.close();
        }
    });
    *value != before
}

#[cfg(test)]
mod table_tests {
    use super::*;

    const COLS: [TableCol; 3] = [TableCol { label: "Kind", width: 130.0, grow: false }, TableCol { label: "Who sees it", width: 280.0, grow: false }, TableCol { label: "Where", width: 200.0, grow: true }];

    #[test]
    fn a_wide_table_shows_every_column_and_shares_what_is_left() {
        let f = fit_table(1248.0, 40.0, 36.0, 200.0, &COLS, &[0, 2, 1]);
        assert!(f.cols.iter().all(|c| c.is_some()));
        let (where_x, where_w) = f.cols[2].unwrap();
        assert!(where_w > 200.0, "the path gets more room");
        assert!(f.name > 200.0);
        assert!((where_x + where_w - (1248.0 - 36.0)).abs() < 0.5, "the last column ends at the row's end");
        // Nothing overlaps: each column starts after the one before.
        let (k, _) = f.cols[0].unwrap();
        assert!(k >= 40.0 + f.name);
    }

    #[test]
    fn a_narrow_table_drops_columns_in_their_order_and_the_name_keeps_its_room() {
        let f = fit_table(900.0, 40.0, 36.0, 200.0, &COLS, &[0, 2, 1]);
        assert_eq!(f.cols.iter().map(|c| c.is_some()).collect::<Vec<_>>(), [false, true, true]);
        let f = fit_table(600.0, 40.0, 36.0, 200.0, &COLS, &[0, 2, 1]);
        assert_eq!(f.cols.iter().map(|c| c.is_some()).collect::<Vec<_>>(), [false, true, false]);
        // A phone: only the name, across the row.
        let f = fit_table(352.0, 40.0, 36.0, 200.0, &COLS, &[0, 2, 1]);
        assert!(f.cols.iter().all(|c| c.is_none()));
        assert_eq!(f.name, 352.0 - 76.0);
    }

    #[test]
    fn enter_counts_only_when_a_field_of_the_form_just_gave_up_the_keys() {
        let field = egui::Id::unique("name field");
        let other = egui::Id::unique("find a setting");
        // Enter in the form's one-line field: it had the keys at the pass before, and hasn't now.
        assert!(entered(true, Some((41, field)), 42, None));
        // No Enter: the field was left with the mouse, or Tab.
        assert!(!entered(false, Some((41, field)), 42, None));
        assert!(!entered(false, Some((41, field)), 42, Some(other)));
        // A multi-line field keeps the keys on Enter (a new line).
        assert!(!entered(true, Some((41, field)), 42, Some(field)));
        // Nothing of the form had the keys: Enter in "Find a setting", or on a button (which presses itself).
        assert!(!entered(true, None, 42, None));
        // What the form knew is old (it wasn't drawn in between): not this Enter's.
        assert!(!entered(true, Some((30, field)), 42, None));
    }

    #[test]
    fn tags_go_to_the_second_line_before_the_name_is_cut() {
        assert_eq!(tags_that_fit(300.0, 80.0, &[70.0, 70.0]), 2);
        assert_eq!(tags_that_fit(200.0, 80.0, &[70.0, 70.0]), 1);
        assert_eq!(tags_that_fit(100.0, 80.0, &[70.0]), 0);
        assert_eq!(tags_that_fit(50.0, 80.0, &[]), 0);
    }
}
