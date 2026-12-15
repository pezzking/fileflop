//! The painted background of the sign-in screen and, under a veil, of the files (`FILEFLOP_SIGN_IN_BACKGROUND=scenic`): a sky at dusk or dawn over
//! rows of hills, drawn from the theme's own colours, so it fits every theme and no picture file is shipped.

use crate::theme::{mix, Pal};
use eframe::egui::{self, epaint::Mesh, Color32, Painter, Pos2, Rect, Shape, Stroke};

/// How much of the page's colour lies over the scene behind the files: (share of the height, cover). `low` is how
/// far down the files reach, as a share of the height: the hills are clear under a short list, and step back as
/// soon as names are written over them.
fn veil(dark: bool, low: f32) -> [(f32, f32); 4] {
    let over = ((low - 0.62) / 0.08).clamp(0.0, 1.0);
    let to = |clear: f32, covered: f32| clear + (covered - clear) * over;
    if dark {
        [(0.0, 0.60), (0.55, 0.66), (0.80, to(0.50, 0.78)), (1.0, to(0.25, 0.78))]
    } else {
        [(0.0, 0.62), (0.55, 0.72), (0.80, to(0.55, 0.87)), (1.0, to(0.30, 0.87))]
    }
}

/// How much of the sun is left when the files reach `low`: it is gone before a line is written over it.
fn sun_left(low: f32) -> f32 {
    1.0 - ((low - 0.50) / 0.06).clamp(0.0, 1.0)
}

/// Paints the scene behind the files, under the veil. `low`: see `veil`.
pub fn behind(painter: &Painter, rect: Rect, pal: &Pal, low: f32) {
    scene(painter, rect, pal, sun_left(low));
    let mut mesh = Mesh::default();
    let stops = veil(pal.dark, low);
    for (share, cover) in stops {
        let (y, colour) = (rect.min.y + rect.height() * share, pal.bg.gamma_multiply(cover));
        mesh.colored_vertex(Pos2::new(rect.min.x, y), colour);
        mesh.colored_vertex(Pos2::new(rect.max.x, y), colour);
    }
    for i in 0..stops.len() as u32 - 1 {
        let a = i * 2;
        mesh.add_triangle(a, a + 1, a + 2);
        mesh.add_triangle(a + 1, a + 3, a + 2);
    }
    painter.add(Shape::mesh(mesh));
}

/// Paints the scene over `rect`.
pub fn paint(painter: &Painter, rect: Rect, pal: &Pal) {
    scene(painter, rect, pal, 1.0);
}

/// The colour of the hills nearest by, the strongest of the scene.
fn nearest(pal: &Pal) -> Color32 {
    if pal.dark {
        mix(pal.bg, Color32::BLACK, 0.45)
    } else {
        mix(pal.accent, pal.text, 0.40)
    }
}

/// `sun`: how much of the sun or the moon is seen, 0 to 1.
fn scene(painter: &Painter, rect: Rect, pal: &Pal, sun: f32) {
    let (w, h) = (rect.width(), rect.height());
    let warm = pal.grad.map(|g| g[1]).unwrap_or(pal.star);
    let top = if pal.dark { mix(pal.bg, Color32::BLACK, 0.35) } else { mix(pal.bg, pal.accent, 0.10) };
    let middle = mix(pal.bg, pal.accent, if pal.dark { 0.22 } else { 0.24 });
    let low = mix(mix(pal.bg, pal.accent, 0.38), warm, if pal.dark { 0.38 } else { 0.30 });

    // The sky: three bands of colour running into each other.
    let mut sky = Mesh::default();
    for (share, colour) in [(0.0, top), (0.5, middle), (0.86, low), (1.0, low)] {
        let y = rect.min.y + h * share;
        sky.colored_vertex(Pos2::new(rect.min.x, y), colour);
        sky.colored_vertex(Pos2::new(rect.max.x, y), colour);
    }
    for i in 0..3u32 {
        let a = i * 2;
        sky.add_triangle(a, a + 1, a + 2);
        sky.add_triangle(a + 1, a + 3, a + 2);
    }
    painter.add(Shape::mesh(sky));

    // A few stars on a dark sky, always in the same places.
    if pal.dark {
        let mut seed = 0x2545_f491u32;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            (seed % 10_000) as f32 / 10_000.0
        };
        for _ in 0..70 {
            let (x, y, size) = (next(), next(), next());
            let at = Pos2::new(rect.min.x + w * x, rect.min.y + h * 0.6 * y);
            painter.circle_filled(at, 0.5 + size * 0.9, pal.text.gamma_multiply(0.12 + 0.35 * size * (1.0 - y)));
        }
    }

    // The sun or the moon, low over the hills, with its glow.
    let centre = Pos2::new(rect.min.x + w * 0.82, rect.min.y + h * 0.60);
    let reach = w.min(h) * 0.62;
    let glow = mix(warm, Color32::WHITE, 0.25);
    let mut halo = Mesh::default();
    halo.colored_vertex(centre, glow.gamma_multiply(if pal.dark { 0.42 } else { 0.55 }));
    const SPOKES: u32 = 48;
    for i in 0..=SPOKES {
        let angle = i as f32 / SPOKES as f32 * std::f32::consts::TAU;
        halo.colored_vertex(centre + egui::vec2(angle.cos(), angle.sin()) * reach, Color32::TRANSPARENT);
    }
    for i in 1..=SPOKES {
        halo.add_triangle(0, i, i + 1);
    }
    painter.add(Shape::mesh(halo));
    painter.circle_filled(centre, (h * 0.032).clamp(10.0, 30.0), mix(warm, Color32::WHITE, if pal.dark { 0.7 } else { 0.85 }).gamma_multiply(sun));

    // Hills, far to near: each row a little lower, larger and deeper in colour.
    let far = mix(low, pal.accent, 0.30);
    let near = nearest(pal);
    const ROWS: usize = 5;
    for row in 0..ROWS {
        let t = row as f32 / (ROWS - 1) as f32;
        let colour = mix(far, near, 0.15 + 0.85 * t);
        let base = rect.min.y + h * (0.72 + 0.20 * t);
        let height = h * (0.050 + 0.035 * t);
        let (f1, f2) = (2.1 + 1.3 * t, 5.3 - 1.7 * t);
        let (p1, p2) = (1.7 * row as f32 + 0.4, 2.9 * row as f32 + 1.1);
        let ridge = |x: f32| {
            let u = (x - rect.min.x) / w.max(1.0) * std::f32::consts::TAU;
            base - height * (0.62 * (u * f1 * 0.5 + p1).sin() + 0.38 * (u * f2 * 0.5 + p2).sin())
        };
        let steps = ((w / 6.0).ceil() as u32).clamp(8, 600);
        let mut hill = Mesh::default();
        let mut line = Vec::with_capacity(steps as usize + 1);
        for i in 0..=steps {
            let x = rect.min.x + w * i as f32 / steps as f32;
            let y = ridge(x);
            line.push(Pos2::new(x, y));
            hill.colored_vertex(Pos2::new(x, y), colour);
            hill.colored_vertex(Pos2::new(x, rect.max.y), colour);
        }
        for i in 0..steps {
            let a = i * 2;
            hill.add_triangle(a, a + 1, a + 2);
            hill.add_triangle(a + 1, a + 3, a + 2);
        }
        painter.add(Shape::mesh(hill));
        // (A line along the ridge: the mesh alone has a rough edge.)
        painter.add(Shape::line(line, Stroke::new(1.5, colour)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{theme_def, Pal};
    use crate::themes::THEMES;

    /// How well `a` is read on `b` (WCAG's contrast, 1 to 21).
    fn contrast(a: Color32, b: Color32) -> f32 {
        let light = |c: Color32| {
            let part = |v: u8| {
                let v = v as f32 / 255.0;
                if v <= 0.03928 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
            };
            0.2126 * part(c.r()) + 0.7152 * part(c.g()) + 0.0722 * part(c.b())
        };
        let (x, y) = (light(a), light(b));
        (x.max(y) + 0.05) / (x.min(y) + 0.05)
    }

    #[test]
    fn names_over_the_hills_are_read_in_every_theme() {
        let mut all: Vec<(&str, Pal)> = THEMES.iter().map(|t| (t.id, Pal::from_def(theme_def(t.id).unwrap()))).collect();
        all.push(("own dark", Pal::dark()));
        all.push(("own light", Pal::light()));
        for (id, pal) in all {
            // A long list: the cover over the hills at the foot of the window.
            let cover = veil(pal.dark, 1.0)[3].1;
            let behind = mix(nearest(&pal), pal.bg, cover);
            assert!(contrast(pal.text, behind) >= 7.0, "{id}: names {}", contrast(pal.text, behind));
            assert!(contrast(pal.subtle, behind) >= 4.0, "{id}: size and date {}", contrast(pal.subtle, behind));
        }
    }

    #[test]
    fn the_scene_steps_back_before_a_list_is_written_over_it() {
        // The sun stands at 0.60 and the farthest hills rise to about 0.67.
        assert_eq!(sun_left(0.4), 1.0);
        assert_eq!(sun_left(0.57), 0.0);
        assert_eq!(veil(false, 0.6), veil(false, 0.1));
        assert_eq!(veil(false, 0.71), veil(false, 1.0));
        assert!(veil(true, 1.0)[3].1 > veil(true, 0.1)[3].1);
    }
}
