//! Fileflop's own gradient (violet to cyan), for its two own themes. The logo itself is a picture for each
//! theme: assets/brand (the page: `brand.rs`; the server hands out Fileflop Night's).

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
