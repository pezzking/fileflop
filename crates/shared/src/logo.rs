//! The Fileflop logo, drawn in code (an original design): a rounded tile with a violet-to-cyan
//! gradient and two white letters "FF" leaning forward, the second one a little see-through.
//! Every shape is a distance function, so the logo is sharp at any size.

fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    let t = t.clamp(0.0, 1.0);
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

const VIOLET: [f32; 3] = [0.43, 0.25, 0.98];
const BLUE: [f32; 3] = [0.20, 0.46, 1.0];
const CYAN: [f32; 3] = [0.10, 0.84, 0.80];

/// The brand gradient along the tile's diagonal (0 = top left, 1 = bottom right).
pub fn gradient(t: f32) -> [f32; 3] {
    if t < 0.5 {
        mix(VIOLET, BLUE, t * 2.0)
    } else {
        mix(BLUE, CYAN, (t - 0.5) * 2.0)
    }
}

/// Distance to a box with rounded corners (negative inside).
fn round_box(px: f32, py: f32, cx: f32, cy: f32, hx: f32, hy: f32, r: f32) -> f32 {
    let qx = (px - cx).abs() - (hx - r);
    let qy = (py - cy).abs() - (hy - r);
    let ox = qx.max(0.0);
    let oy = qy.max(0.0);
    (ox * ox + oy * oy).sqrt() + qx.max(qy).min(0.0) - r
}

struct Layer {
    rgb: [f32; 3],
    alpha: f32,
}

fn over(dst: &mut [f32; 4], src: Layer) {
    let a = src.alpha.clamp(0.0, 1.0);
    let out_a = a + dst[3] * (1.0 - a);
    if out_a <= 0.0 {
        return;
    }
    for i in 0..3 {
        dst[i] = (src.rgb[i] * a + dst[i] * dst[3] * (1.0 - a)) / out_a;
    }
    dst[3] = out_a;
}

/// The logo as RGBA pixels (not premultiplied), `size` × `size`.
pub fn rgba(size: u32) -> (u32, Vec<u8>) {
    let n = size.max(8);
    let px = 1.0 / n as f32;
    let cover = |d: f32| (0.5 - d / px).clamp(0.0, 1.0);
    let mut out = Vec::with_capacity((n * n * 4) as usize);
    for j in 0..n {
        for i in 0..n {
            let x = (i as f32 + 0.5) * px;
            let y = (j as f32 + 0.5) * px;
            let mut c = [0.0f32; 4];

            // The tile.
            let tile = round_box(x, y, 0.5, 0.5, 0.44, 0.44, 0.21);
            let mut bg = gradient((x + y) * 0.5);
            // A soft light from the top left.
            let glow =
                (1.0 - ((x - 0.25).powi(2) + (y - 0.18).powi(2)).sqrt() / 0.75).clamp(0.0, 1.0);
            bg = mix(bg, [1.0, 1.0, 1.0], glow * 0.16);
            let inside = cover(tile);
            over(
                &mut c,
                Layer {
                    rgb: bg,
                    alpha: inside,
                },
            );

            // Two letters F, leaning forward: the plane is slanted so that higher means further right.
            let lean = |x: f32, y: f32| x + (y - 0.5) * 0.2;
            let letters =
                |x: f32, y: f32| letter_f(lean(x, y), y, 0.325).min(letter_f(lean(x, y), y, 0.545));
            // Their shadow, then the letters: the first white, the second a little see-through.
            let shadow = letters(x, y - 0.02);
            let soft = (1.0 - shadow.max(0.0) / 0.045).clamp(0.0, 1.0);
            over(
                &mut c,
                Layer {
                    rgb: [0.05, 0.08, 0.35],
                    alpha: soft * soft * 0.28 * inside,
                },
            );
            let first = letter_f(lean(x, y), y, 0.325);
            let second = letter_f(lean(x, y), y, 0.545);
            over(
                &mut c,
                Layer {
                    rgb: [1.0, 1.0, 1.0],
                    alpha: cover(second) * 0.82 * inside,
                },
            );
            over(
                &mut c,
                Layer {
                    rgb: [1.0, 1.0, 1.0],
                    alpha: cover(first) * inside,
                },
            );

            out.extend_from_slice(&[
                (c[0].clamp(0.0, 1.0) * 255.0 + 0.5) as u8,
                (c[1].clamp(0.0, 1.0) * 255.0 + 0.5) as u8,
                (c[2].clamp(0.0, 1.0) * 255.0 + 0.5) as u8,
                (c[3].clamp(0.0, 1.0) * 255.0 + 0.5) as u8,
            ]);
        }
    }
    (n, out)
}

/// Distance to a bold "F" whose stem's left edge is at `left` (negative inside).
fn letter_f(x: f32, y: f32, left: f32) -> f32 {
    let (top, bottom, thick) = (0.285f32, 0.715f32, 0.085f32);
    let stem = round_box(
        x,
        y,
        left + thick / 2.0,
        (top + bottom) / 2.0,
        thick / 2.0,
        (bottom - top) / 2.0,
        0.022,
    );
    let arm = round_box(x, y, left + 0.1, top + thick / 2.0, 0.1, thick / 2.0, 0.022);
    let middle = round_box(x, y, left + 0.08, 0.5, 0.08, thick * 0.46, 0.022);
    stem.min(arm).min(middle)
}
