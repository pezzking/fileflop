//! Fileflop's own look: colours for light and dark, text sizes, and the drawn folder and file cards.

use crate::model::Kind;
use crate::themes::{ThemeDef, THEMES};
use eframe::egui::{self, Color32, CornerRadius, FontFamily, FontId, Pos2, Rect, Stroke, TextStyle};

#[derive(Clone, Copy)]
pub struct Pal {
    pub dark: bool,
    pub bg: Color32,
    pub side: Color32,
    pub card: Color32,
    pub raised: Color32,
    pub hover: Color32,
    pub border: Color32,
    pub text: Color32,
    pub subtle: Color32,
    pub faint: Color32,
    pub accent: Color32,
    pub accent_soft: Color32,
    pub danger: Color32,
    pub good: Color32,
    pub star: Color32,
    /// The two ends of the main button's colour run; None is Fileflop's own violet-to-cyan.
    pub grad: Option<[Color32; 2]>,
    /// Text on the main button.
    pub on_accent: Color32,
}

/// Fileflop's own two looks, beside the fifteen themes of `themes.rs`.
pub const OWN_NIGHT: &str = "fileflop-night";
pub const OWN_DAY: &str = "fileflop-day";
/// What "Like the system" shows, and where the light/dark switch goes: Sand when light, Ember when dark.
pub const AUTO_LIGHT: &str = "sand";
pub const AUTO_DARK: &str = "ember";

fn rgb(c: [u8; 3]) -> Color32 {
    Color32::from_rgb(c[0], c[1], c[2])
}

/// `a` with `share` of `b` mixed in.
pub fn mix(a: Color32, b: Color32, share: f32) -> Color32 {
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * share).round() as u8;
    Color32::from_rgb(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()))
}

pub fn theme_def(id: &str) -> Option<&'static ThemeDef> {
    THEMES.iter().find(|t| t.id == id)
}

/// What the theme setting is called on screen.
pub fn theme_name(id: &str) -> &'static str {
    match id {
        OWN_NIGHT => "Fileflop Night",
        OWN_DAY => "Fileflop Day",
        "auto" => crate::lang::t("Match system"),
        _ => theme_def(id).map(|def| def.name).unwrap_or(crate::lang::t("Like the system")),
    }
}

impl Pal {
    pub fn dark() -> Pal {
        Pal {
            dark: true,
            bg: Color32::from_rgb(15, 17, 23),
            side: Color32::from_rgb(19, 22, 30),
            card: Color32::from_rgb(25, 28, 38),
            raised: Color32::from_rgb(32, 36, 48),
            hover: Color32::from_rgb(36, 40, 54),
            border: Color32::from_rgb(40, 44, 58),
            text: Color32::from_rgb(232, 234, 240),
            subtle: Color32::from_rgb(150, 158, 178),
            faint: Color32::from_rgb(100, 108, 128),
            accent: Color32::from_rgb(122, 134, 255),
            accent_soft: Color32::from_rgb(38, 42, 82),
            danger: Color32::from_rgb(255, 107, 122),
            good: Color32::from_rgb(52, 211, 170),
            star: Color32::from_rgb(255, 196, 72),
            grad: None,
            on_accent: Color32::WHITE,
        }
    }

    pub fn light() -> Pal {
        Pal {
            dark: false,
            bg: Color32::from_rgb(247, 248, 252),
            side: Color32::from_rgb(239, 241, 248),
            card: Color32::from_rgb(255, 255, 255),
            raised: Color32::from_rgb(255, 255, 255),
            hover: Color32::from_rgb(229, 232, 243),
            border: Color32::from_rgb(222, 226, 237),
            text: Color32::from_rgb(27, 31, 42),
            subtle: Color32::from_rgb(98, 106, 126),
            faint: Color32::from_rgb(150, 157, 175),
            accent: Color32::from_rgb(79, 70, 229),
            accent_soft: Color32::from_rgb(228, 230, 255),
            danger: Color32::from_rgb(220, 53, 80),
            good: Color32::from_rgb(14, 159, 120),
            star: Color32::from_rgb(240, 165, 20),
            grad: None,
            on_accent: Color32::WHITE,
        }
    }
}

impl Pal {
    /// The colours for a theme setting: "auto" (Sand or Ember, light or dark like the system),
    /// one of Fileflop's own two, or one of the fifteen themes by its id.
    pub fn named(id: &str, system_dark: bool) -> Pal {
        match id {
            OWN_NIGHT => Pal::dark(),
            OWN_DAY => Pal::light(),
            _ => match theme_def(id).or_else(|| theme_def(if system_dark { AUTO_DARK } else { AUTO_LIGHT })) {
                Some(t) => Pal::from_def(t),
                None if system_dark => Pal::dark(),
                None => Pal::light(),
            },
        }
    }

    /// A theme's colours put where Fileflop uses them. Hover and selected are mixed the way the admin
    /// project does it: the primary colour laid thinly over the surface (8 % and 14 %).
    pub fn from_def(t: &ThemeDef) -> Pal {
        let surface = rgb(t.surface);
        let primary = rgb(t.primary);
        // On dark themes the lighter shade of the primary colour reads better as text and outlines.
        let accent = if t.dark { rgb(t.primary_light) } else { primary };
        Pal {
            dark: t.dark,
            bg: rgb(t.bg),
            side: rgb(t.sidebar),
            card: surface,
            raised: if t.dark { rgb(t.raised) } else { rgb(t.sunken) },
            hover: mix(rgb(t.sunken), primary, 0.08),
            border: rgb(t.border),
            text: rgb(t.text),
            subtle: rgb(t.text_secondary),
            faint: rgb(t.text_muted),
            accent,
            accent_soft: mix(surface, primary, if t.dark { 0.22 } else { 0.14 }),
            danger: rgb(t.error),
            good: rgb(t.success),
            star: rgb(t.warning),
            grad: Some([primary, mix(primary, rgb(t.primary_light), 0.7)]),
            on_accent: rgb(t.on_primary),
        }
    }
}

/// The fonts the themes were designed with (the admin project's `FONT_DISPLAY`, `FONT_BODY`, `FONT_MONO`):
/// Sora for titles, Manrope for text, JetBrains Mono for paths and code. They are part of the program,
/// so nothing is fetched while it runs. All three are under the SIL Open Font License (assets/fonts).
/// egui's own fonts stay behind them for signs these three don't have.
pub fn install_fonts(ctx: &egui::Context) {
    use egui::epaint::text::{FontData, FontDefinitions, FontTweak, VariationCoords};
    use std::sync::Arc;
    let mut fonts = FontDefinitions::default();
    // Manrope comes as one file with every weight; text is drawn at "medium".
    let manrope = FontData::from_static(include_bytes!("../../../assets/fonts/Manrope-Variable.ttf")).tweak(FontTweak { coords: VariationCoords::new([(u32::from_be_bytes(*b"wght"), BODY_WEIGHT)]), ..Default::default() });
    fonts.font_data.insert("manrope".into(), Arc::new(manrope));
    fonts.font_data.insert("sora".into(), Arc::new(FontData::from_static(include_bytes!("../../../assets/fonts/Sora-SemiBold.ttf"))));
    fonts.font_data.insert("jetbrains-mono".into(), Arc::new(FontData::from_static(include_bytes!("../../../assets/fonts/JetBrainsMono-Regular.ttf"))));
    let rest = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let mut body = vec!["manrope".to_string()];
    body.extend(rest.iter().cloned());
    let mut display = vec!["sora".to_string()];
    display.extend(body.iter().cloned());
    fonts.families.insert(FontFamily::Proportional, body);
    fonts.families.insert(FontFamily::Name(DISPLAY.into()), display);
    fonts.families.entry(FontFamily::Monospace).or_default().insert(0, "jetbrains-mono".into());
    ctx.set_fonts(fonts);
}

/// Manrope's weight for ordinary text (its file goes from 200 to 800).
pub const BODY_WEIGHT: f32 = 500.0;
const DISPLAY: &str = "display";

pub fn font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}

/// The font for titles.
pub fn display(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(DISPLAY.into()))
}

pub fn mono(size: f32) -> FontId {
    FontId::new(size, FontFamily::Monospace)
}

pub fn apply(ctx: &egui::Context, pal: &Pal) {
    crate::widgets::set_main_colors(pal.grad, pal.on_accent);
    let mut v = if pal.dark { egui::Visuals::dark() } else { egui::Visuals::light() };
    v.panel_fill = pal.bg;
    v.window_fill = pal.raised;
    v.window_stroke = Stroke::new(1.0, pal.border);
    v.window_corner_radius = CornerRadius::same(14);
    v.menu_corner_radius = CornerRadius::same(10);
    v.extreme_bg_color = if pal.dark { mix(pal.bg, Color32::BLACK, 0.25) } else { Color32::WHITE };
    v.faint_bg_color = pal.card;
    v.override_text_color = Some(pal.text);
    v.hyperlink_color = pal.accent;
    v.selection.bg_fill = pal.accent.gamma_multiply(0.35);
    v.selection.stroke = Stroke::new(1.0, pal.accent);
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, pal.border);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, pal.text);
    v.widgets.inactive.bg_fill = pal.raised;
    v.widgets.inactive.weak_bg_fill = pal.raised;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0, pal.border);
    v.widgets.inactive.fg_stroke = Stroke::new(1.0, pal.text);
    v.widgets.hovered.bg_fill = pal.hover;
    v.widgets.hovered.weak_bg_fill = pal.hover;
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, pal.accent.gamma_multiply(0.6));
    v.widgets.hovered.fg_stroke = Stroke::new(1.0, pal.text);
    v.widgets.active.bg_fill = pal.accent_soft;
    v.widgets.active.weak_bg_fill = pal.accent_soft;
    v.widgets.active.bg_stroke = Stroke::new(1.0, pal.accent);
    v.widgets.active.fg_stroke = Stroke::new(1.0, pal.text);
    v.widgets.open.bg_fill = pal.hover;
    v.widgets.open.weak_bg_fill = pal.hover;
    v.widgets.open.bg_stroke = Stroke::new(1.0, pal.border);
    for w in [&mut v.widgets.noninteractive, &mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
        w.corner_radius = CornerRadius::same(8);
    }
    ctx.set_theme(if pal.dark { egui::Theme::Dark } else { egui::Theme::Light });
    ctx.set_visuals_of(egui::Theme::Dark, v.clone());
    ctx.set_visuals_of(egui::Theme::Light, v);
    ctx.all_styles_mut(|s| {
        s.text_styles = [
            (TextStyle::Heading, display(20.0)),
            (TextStyle::Body, font(14.0)),
            (TextStyle::Monospace, mono(13.0)),
            (TextStyle::Button, font(14.0)),
            (TextStyle::Small, font(11.5)),
        ]
        .into();
        s.spacing.item_spacing = egui::vec2(8.0, 6.0);
        s.spacing.button_padding = egui::vec2(12.0, 6.0);
        s.spacing.menu_margin = egui::Margin::same(6);
        s.spacing.interact_size.y = 28.0;
        s.interaction.selectable_labels = false;
    });
}

/// The colours a pad can be given, by their number (1 to 6) as kept in the person's choices.
pub const PAD_COLORS: [(&str, [u8; 3]); 6] = [(crate::lang::tl("Red"), [229, 83, 80]), (crate::lang::tl("Orange"), [240, 140, 50]), (crate::lang::tl("Yellow"), [222, 172, 44]), (crate::lang::tl("Green"), [46, 168, 100]), (crate::lang::tl("Blue"), [66, 133, 244]), (crate::lang::tl("Purple"), [160, 104, 240])];

pub fn pad_color(n: u8) -> Option<Color32> {
    PAD_COLORS.get((n as usize).wrapping_sub(1)).map(|(_, c)| Color32::from_rgb(c[0], c[1], c[2]))
}

/// The colour that stands for a kind of file.
pub fn kind_color(kind: Kind) -> Color32 {
    match kind {
        Kind::Folder => Color32::from_rgb(108, 128, 196),
        Kind::Image | Kind::ImageExtra => Color32::from_rgb(34, 197, 160),
        Kind::Video => Color32::from_rgb(236, 92, 150),
        Kind::Audio => Color32::from_rgb(168, 105, 255),
        Kind::Pdf => Color32::from_rgb(239, 83, 80),
        Kind::Doc => Color32::from_rgb(66, 133, 244),
        Kind::Sheet => Color32::from_rgb(38, 166, 91),
        Kind::Slides => Color32::from_rgb(245, 142, 46),
        Kind::Text => Color32::from_rgb(120, 134, 160),
        Kind::Code => Color32::from_rgb(20, 184, 212),
        Kind::Archive => Color32::from_rgb(226, 170, 40),
        Kind::Model3d => Color32::from_rgb(78, 124, 255),
        Kind::Program => Color32::from_rgb(92, 104, 140),
        Kind::Other => Color32::from_rgb(130, 138, 158),
    }
}

fn blend(a: Color32, b: Color32, t: f32) -> Color32 {
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()))
}

/// The colour of folders in this theme: the theme's own accent, calmed down, so folders belong to the
/// theme instead of standing out in one bright blue.
pub fn folder_color(pal: &Pal) -> Color32 {
    let a = pal.accent;
    // (Towards its own grey: less loud, the same hue.)
    let grey = ((a.r() as u32 * 30 + a.g() as u32 * 59 + a.b() as u32 * 11) / 100) as u8;
    let calm = blend(a, Color32::from_gray(grey), 0.22);
    if pal.dark {
        blend(calm, Color32::BLACK, 0.14)
    } else {
        blend(calm, Color32::WHITE, 0.10)
    }
}

/// A drawn folder, fitted into `rect`: a back with a slanted tab, and a front a little lower with a soft
/// light along its top and a shade along its foot.
pub fn folder_art(p: &egui::Painter, rect: Rect, pal: &Pal) {
    let s = rect.width().min(rect.height() * 1.22);
    let (w, h) = (s, s * 0.8);
    let r = Rect::from_center_size(rect.center(), egui::vec2(w, h));
    let base = folder_color(pal);
    let back = blend(base, Color32::BLACK, if pal.dark { 0.34 } else { 0.22 });
    let rad = (s * 0.11).max(1.0);
    let radius = rad.round() as u8;
    // The back: the tab with its slanted side, and the body under it.
    let tab_h = h * 0.2;
    let tab_w = w * 0.4;
    let tab = Rect::from_min_max(r.min, Pos2::new(r.min.x + tab_w, r.min.y + tab_h + rad));
    p.rect_filled(tab, CornerRadius { nw: radius, ne: (rad * 0.6) as u8, sw: 0, se: 0 }, back);
    p.add(egui::Shape::convex_polygon(
        vec![Pos2::new(r.min.x + tab_w - 0.5, r.min.y + rad * 0.5), Pos2::new(r.min.x + tab_w + tab_h * 0.9, r.min.y + tab_h + 0.5), Pos2::new(r.min.x + tab_w - 0.5, r.min.y + tab_h + 0.5)],
        back,
        Stroke::NONE,
    ));
    let body = Rect::from_min_max(Pos2::new(r.min.x, r.min.y + tab_h), r.max);
    p.rect_filled(body, CornerRadius { nw: 0, ne: radius, sw: radius, se: radius }, back);
    // The front: lighter at its top, deeper at its foot, in one smooth run.
    let front = Rect::from_min_max(Pos2::new(r.min.x, r.min.y + h * 0.34), r.max);
    let top = blend(base, Color32::WHITE, if pal.dark { 0.10 } else { 0.18 });
    let foot = blend(base, Color32::BLACK, if pal.dark { 0.16 } else { 0.10 });
    let cap = rad.min(front.height() / 2.0);
    p.rect_filled(Rect::from_min_max(front.min, Pos2::new(front.max.x, front.min.y + cap * 2.0)), CornerRadius::same(radius), top);
    p.rect_filled(Rect::from_min_max(Pos2::new(front.min.x, front.max.y - cap * 2.0), front.max), CornerRadius::same(radius), foot);
    let mid = Rect::from_min_max(Pos2::new(front.min.x, front.min.y + cap), Pos2::new(front.max.x, front.max.y - cap));
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(mid.left_top(), top);
    mesh.colored_vertex(mid.right_top(), top);
    mesh.colored_vertex(mid.right_bottom(), foot);
    mesh.colored_vertex(mid.left_bottom(), foot);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    p.add(egui::Shape::mesh(mesh));
}

/// A drawn sheet of paper with the file's ending on a coloured band, fitted into `rect`.
pub fn file_art(p: &egui::Painter, rect: Rect, kind: Kind, ext: &str, pal: &Pal) {
    let h = rect.height().min(rect.width() * 1.28);
    let w = h * 0.78;
    let r = Rect::from_center_size(rect.center(), egui::vec2(w, h));
    let color = kind_color(kind);
    let paper = if pal.dark { Color32::from_rgb(52, 57, 74) } else { Color32::from_rgb(255, 255, 255) };
    let edge = if pal.dark { Color32::from_rgb(70, 76, 96) } else { Color32::from_rgb(214, 219, 232) };
    let fold = w * 0.3;
    let rad = (w * 0.1) as u8;
    // The sheet with its corner cut away.
    let pts = vec![
        Pos2::new(r.min.x, r.min.y + rad as f32),
        Pos2::new(r.min.x + rad as f32, r.min.y),
        Pos2::new(r.max.x - fold, r.min.y),
        Pos2::new(r.max.x, r.min.y + fold),
        Pos2::new(r.max.x, r.max.y - rad as f32),
        Pos2::new(r.max.x - rad as f32, r.max.y),
        Pos2::new(r.min.x + rad as f32, r.max.y),
        Pos2::new(r.min.x, r.max.y - rad as f32),
    ];
    p.add(egui::Shape::convex_polygon(pts, paper, Stroke::new(1.0, edge)));
    // The folded corner.
    p.add(egui::Shape::convex_polygon(
        vec![Pos2::new(r.max.x - fold, r.min.y), Pos2::new(r.max.x, r.min.y + fold), Pos2::new(r.max.x - fold, r.min.y + fold)],
        blend(paper, color, 0.45),
        Stroke::NONE,
    ));
    // Lines of "text"; on a program, a small window with its title bar instead.
    let line = if pal.dark { Color32::from_rgb(84, 91, 114) } else { Color32::from_rgb(226, 230, 240) };
    if kind == Kind::Program {
        let win = Rect::from_min_max(Pos2::new(r.min.x + w * 0.16, r.min.y + h * 0.3), Pos2::new(r.max.x - w * 0.16, r.min.y + h * 0.6));
        let round = CornerRadius::same((h * 0.03).max(1.0) as u8);
        let stroke = Stroke::new((h * 0.025).max(1.0), blend(line, color, 0.5));
        p.rect(win, round, Color32::TRANSPARENT, stroke, egui::StrokeKind::Inside);
        let bar = Rect::from_min_max(win.min, Pos2::new(win.max.x, win.min.y + win.height() * 0.3));
        p.rect_filled(bar, round, blend(line, color, 0.6));
    }
    for i in (0..3).filter(|_| kind != Kind::Program) {
        let y = r.min.y + h * (0.42 + i as f32 * 0.085);
        let x1 = r.max.x - w * (0.16 + if i == 2 { 0.22 } else { 0.0 });
        p.line_segment([Pos2::new(r.min.x + w * 0.16, y), Pos2::new(x1, y)], Stroke::new((h * 0.03).max(1.0), line));
    }
    // The band with the ending.
    let band = Rect::from_min_max(Pos2::new(r.min.x - w * 0.08, r.max.y - h * 0.36), Pos2::new(r.min.x + w * 0.78, r.max.y - h * 0.12));
    p.rect_filled(band, CornerRadius::same((h * 0.05) as u8), color);
    let label: String = if ext.is_empty() { "FILE".into() } else { ext.to_uppercase().chars().take(4).collect() };
    let size = (band.height() * 0.62).clamp(6.0, 22.0);
    if band.height() >= 9.0 {
        p.text(band.center(), egui::Align2::CENTER_CENTER, label, font(size), Color32::WHITE);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn like_the_system_is_sand_or_ember() {
        let sand = Pal::from_def(theme_def("sand").unwrap());
        let ember = Pal::from_def(theme_def("ember").unwrap());
        assert!(!sand.dark && ember.dark);
        assert_eq!(Pal::named("auto", false).bg, sand.bg);
        assert_eq!(Pal::named("auto", true).bg, ember.bg);
        // A setting nobody knows (an old file, a theme that was removed) is treated the same way.
        assert_eq!(Pal::named("no-such-theme", true).bg, ember.bg);
    }

    #[test]
    fn a_chosen_theme_is_kept_whatever_the_system_says() {
        let stone = Pal::from_def(theme_def("stone").unwrap());
        assert_eq!(Pal::named("stone", true).bg, stone.bg);
        assert_eq!(Pal::named(OWN_NIGHT, false).bg, Pal::dark().bg);
        assert_eq!(Pal::named(OWN_DAY, true).bg, Pal::light().bg);
    }
}
