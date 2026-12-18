//! 3D models (STL files): reading them and drawing them without a graphics card,
//! for thumbnails and for the preview that can be turned with the mouse.
//!
//! The camera, the light, the colours and the shading formula are those of `stl-thumb` 0.4.0
//! (MIT licence, see THIRD-PARTY.md), so Fileflop's thumbnails look like the ones it makes.

#[cfg(not(target_arch = "wasm32"))]
use std::path::Path;

/// Bigger models are drawn from their first triangles only.
const MAX_TRIANGLES: usize = 1_500_000;

/// The model is made to fit a cube this wide around the middle (stl-thumb 0x567e0: `2.0 / longest side`).
pub const FIT_SIZE: f32 = 2.0;
/// The camera, 16 numbers exactly as stl-thumb stores them (0x2cc60, numbers at 0x245f40). Worked out
/// from them: it stands at about (2, -4, 2), looks at the middle, Z is up.
pub const VIEW: [f32; 16] = [
    0.894, -0.183, 0.408, 0.0, //
    0.447, 0.365, -0.816, 0.0, //
    0.0, 0.913, 0.408, 0.0, //
    0.0, 0.0, -4.899, 1.0,
];
/// Opening angle of the camera, top to bottom: 30 degrees (stl-thumb 0x2cc60: 0x3f060a92).
pub const FIELD_OF_VIEW: f32 = std::f32::consts::FRAC_PI_6;
/// Nearest and farthest distance drawn (stl-thumb 0x2cc60 → 0x60b00).
pub const NEAR: f32 = 0.1;
pub const FAR: f32 = 1024.0;
/// Where the light comes from, seen from the camera (stl-thumb 0x2cc60: `u_light`).
pub const LIGHT: [f32; 3] = [-1.1, 0.4, 1.0];
/// The default material, "blue" (stl-thumb 0x34120, numbers at 0x245f80..0x245fb0).
pub const AMBIENT: [f32; 3] = [0.0, 0.0, 0.4];
pub const DIFFUSE: [f32; 3] = [0.0, 0.5, 1.0];
pub const SPECULAR: [f32; 3] = [1.0, 1.0, 1.0];
/// How tight the shine is (the picture program inside stl-thumb: `pow(…, 16.0)`).
pub const SHININESS: f32 = 16.0;

pub struct Mesh {
    pub tris: Vec<[[f32; 3]; 3]>,
    /// One direction per triangle: the side that catches the light.
    normals: Vec<[f32; 3]>,
    lo: [f32; 3],
    hi: [f32; 3],
}

impl Mesh {
    /// `normals` are those written in the file; a missing one (all zero) is worked out from the triangle,
    /// the way stl-thumb does it (0x56410): the cross product of two sides, divided by the sum of its parts.
    pub fn new(tris: Vec<[[f32; 3]; 3]>, mut normals: Vec<[f32; 3]>) -> Mesh {
        normals.resize(tris.len(), [0.0; 3]);
        let mut lo = [f32::MAX; 3];
        let mut hi = [f32::MIN; 3];
        for (t, n) in tris.iter().zip(normals.iter_mut()) {
            for v in t {
                for k in 0..3 {
                    lo[k] = lo[k].min(v[k]);
                    hi[k] = hi[k].max(v[k]);
                }
            }
            if *n == [0.0; 3] || !n.iter().all(|c| c.is_finite()) {
                let c = cross(sub(t[1], t[0]), sub(t[2], t[0]));
                let sum = c[0].abs() + c[1].abs() + c[2].abs();
                *n = if sum > 0.0 { [c[0] / sum, c[1] / sum, c[2] / sum] } else { [0.0; 3] };
            }
        }
        if tris.is_empty() {
            lo = [0.0; 3];
            hi = [0.0; 3];
        }
        Mesh { tris, normals, lo, hi }
    }

    /// Width, depth and height of the model in its own units.
    pub fn bounds(&self) -> [f32; 3] {
        [self.hi[0] - self.lo[0], self.hi[1] - self.lo[1], self.hi[2] - self.lo[2]]
    }

    /// How much the model is shrunk or grown, and its middle (stl-thumb 0x567e0).
    pub fn fit(&self) -> (f32, [f32; 3]) {
        let b = self.bounds();
        let longest = b[0].max(b[1]).max(b[2]);
        let scale = if longest > 0.0 { FIT_SIZE / longest } else { 1.0 };
        (scale, [(self.lo[0] + self.hi[0]) * 0.5, (self.lo[1] + self.hi[1]) * 0.5, (self.lo[2] + self.hi[2]) * 0.5])
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub fn load(path: &Path) -> Result<Mesh, String> {
    let data = std::fs::read(path).map_err(|e| e.to_string())?;
    parse(&data)
}

pub fn parse(data: &[u8]) -> Result<Mesh, String> {
    // Binary: 80 bytes of title, the number of triangles, then 50 bytes for each
    // (the direction of the face, three corners, two spare bytes).
    if data.len() >= 84 {
        let n = u32::from_le_bytes([data[80], data[81], data[82], data[83]]) as usize;
        if n > 0 && data.len() >= 84 + n * 50 && !looks_like_text(data) || data.len() == 84 + n * 50 {
            let n = n.min(MAX_TRIANGLES);
            let mut tris = Vec::with_capacity(n);
            let mut normals = Vec::with_capacity(n);
            let f = |o: usize| f32::from_le_bytes([data[o], data[o + 1], data[o + 2], data[o + 3]]);
            for i in 0..n {
                let o = 84 + i * 50;
                let normal = [f(o), f(o + 4), f(o + 8)];
                let mut t = [[0.0f32; 3]; 3];
                for (v, vert) in t.iter_mut().enumerate() {
                    for (k, c) in vert.iter_mut().enumerate() {
                        *c = f(o + 12 + v * 12 + k * 4);
                    }
                }
                if t.iter().flatten().all(|c| c.is_finite()) {
                    tris.push(t);
                    normals.push(normal);
                }
            }
            return Ok(Mesh::new(tris, normals));
        }
    }
    // Text: "facet normal x y z", then lines of "vertex x y z", three to a triangle.
    let text = String::from_utf8_lossy(data);
    let mut tris: Vec<[[f32; 3]; 3]> = Vec::new();
    let mut normals: Vec<[f32; 3]> = Vec::new();
    let mut normal = [0.0f32; 3];
    let mut verts: Vec<[f32; 3]> = Vec::new();
    for line in text.lines() {
        let mut it = line.split_whitespace();
        match it.next() {
            Some("facet") => {
                let nums: Vec<f32> = it.skip(1).filter_map(|s| s.parse().ok()).collect();
                normal = if nums.len() == 3 { [nums[0], nums[1], nums[2]] } else { [0.0; 3] };
                verts.clear();
            }
            Some("vertex") => {
                let nums: Vec<f32> = it.filter_map(|s| s.parse().ok()).collect();
                if nums.len() == 3 && nums.iter().all(|c| c.is_finite()) {
                    verts.push([nums[0], nums[1], nums[2]]);
                }
                if verts.len() == 3 {
                    tris.push([verts[0], verts[1], verts[2]]);
                    normals.push(normal);
                    verts.clear();
                }
            }
            _ => {}
        }
        if tris.len() >= MAX_TRIANGLES {
            break;
        }
    }
    if tris.is_empty() {
        return Err(crate::words::t("This doesn't look like a 3D model.").into());
    }
    Ok(Mesh::new(tris, normals))
}

fn looks_like_text(data: &[u8]) -> bool {
    data.starts_with(b"solid") && data[..data.len().min(2000)].windows(5).any(|w| w == b"facet")
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn norm(a: [f32; 3]) -> [f32; 3] {
    let l = dot(a, a).sqrt();
    if l > 0.0 {
        [a[0] / l, a[1] / l, a[2] / l]
    } else {
        a
    }
}

/// A turn of the camera's 3 by 3 part applied to a direction (columns first, as in `VIEW`).
fn view_turn(v: [f32; 3]) -> [f32; 3] {
    [
        VIEW[0] * v[0] + VIEW[4] * v[1] + VIEW[8] * v[2],
        VIEW[1] * v[0] + VIEW[5] * v[1] + VIEW[9] * v[2],
        VIEW[2] * v[0] + VIEW[6] * v[1] + VIEW[10] * v[2],
    ]
}

/// The colour of one point of the model, each part 0..1 (the picture program inside stl-thumb):
/// `ambient + diffuse × max(n·l, 0) + specular × max(h·n, 0)^16`, with `h` halfway between
/// the light and the camera. `normal` and `position` are as seen from the camera.
pub fn shade(normal: [f32; 3], position: [f32; 3]) -> [f32; 3] {
    let n = norm(normal);
    let l = norm(LIGHT);
    let diffuse = dot(n, l).max(0.0);
    let camera_dir = norm([-position[0], -position[1], -position[2]]);
    let half = norm([l[0] + camera_dir[0], l[1] + camera_dir[1], l[2] + camera_dir[2]]);
    let specular = dot(half, n).max(0.0).powf(SHININESS);
    let mut out = [0.0; 3];
    for k in 0..3 {
        out[k] = (AMBIENT[k] + diffuse * DIFFUSE[k] + specular * SPECULAR[k]).clamp(0.0, 1.0);
    }
    out
}

/// Draws the model into a square of `size` pixels (RGBA, see-through background, as stl-thumb's `ffffff00`).
/// With `yaw` and `pitch` at 0 this is stl-thumb's own view. `yaw` turns the model around its Z axis and
/// `pitch` tips it towards the viewer (radians): that is Fileflop's addition for the preview.
pub fn render(mesh: &Mesh, size: usize, yaw: f32, pitch: f32) -> Vec<u8> {
    // Drawn at twice the size and averaged down, for smooth edges (Fileflop's addition).
    let ss = 2usize;
    let n = size * ss;
    let mut depth = vec![f32::MAX; n * n];
    let mut color = vec![[0.0f32; 3]; n * n];
    let (scale, center) = mesh.fit();
    let (sy, cy) = yaw.sin_cos();
    let (sp, cp) = pitch.sin_cos();
    let distance = VIEW[14];
    // A direction of the model, as seen from the camera.
    let turn = |v: [f32; 3]| -> [f32; 3] {
        let v = view_turn([v[0] * cy - v[1] * sy, v[0] * sy + v[1] * cy, v[2]]);
        [v[0], v[1] * cp - v[2] * sp, v[1] * sp + v[2] * cp]
    };
    // A corner of the model, as seen from the camera (which looks down its own -Z).
    let to_view = |v: [f32; 3]| -> [f32; 3] {
        let p = sub(v, center);
        let t = turn([p[0] * scale, p[1] * scale, p[2] * scale]);
        [t[0], t[1], t[2] + distance]
    };
    // Perspective, as in stl-thumb 0x60b00; the picture is square, so both sides use `f`.
    let f = 1.0 / (FIELD_OF_VIEW * 0.5).tan();
    let za = (FAR + NEAR) / (NEAR - FAR);
    let zb = 2.0 * FAR * NEAR / (NEAR - FAR);
    let half = n as f32 / 2.0;
    for (t, normal) in mesh.tris.iter().zip(&mesh.normals) {
        let v = [to_view(t[0]), to_view(t[1]), to_view(t[2])];
        if v.iter().any(|p| -p[2] < NEAR) {
            continue;
        }
        let nrm = turn(*normal);
        // On the picture: x to the right, y down, and how far away (smaller is nearer).
        let s: Vec<[f32; 4]> = v
            .iter()
            .map(|p| {
                let w = -p[2];
                [half + f * p[0] / w * half, half - f * p[1] / w * half, (za * p[2] + zb) / w, 1.0 / w]
            })
            .collect();
        let (a, b, c) = (s[0], s[1], s[2]);
        let min_x = a[0].min(b[0]).min(c[0]).floor().max(0.0) as usize;
        let max_x = (a[0].max(b[0]).max(c[0]).ceil() as isize).min(n as isize - 1);
        let min_y = a[1].min(b[1]).min(c[1]).floor().max(0.0) as usize;
        let max_y = (a[1].max(b[1]).max(c[1]).ceil() as isize).min(n as isize - 1);
        if max_x < 0 || max_y < 0 {
            continue;
        }
        let area = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
        if area.abs() < 1e-9 {
            continue;
        }
        for y in min_y..=(max_y as usize) {
            for x in min_x..=(max_x as usize) {
                let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                let w0 = ((b[0] - px) * (c[1] - py) - (b[1] - py) * (c[0] - px)) / area;
                let w1 = ((c[0] - px) * (a[1] - py) - (c[1] - py) * (a[0] - px)) / area;
                let w2 = 1.0 - w0 - w1;
                if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                    continue;
                }
                let z = w0 * a[2] + w1 * b[2] + w2 * c[2];
                let i = y * n + x;
                if z < depth[i] {
                    depth[i] = z;
                    // The point itself, for the shine (corners weighed by their distance).
                    let (q0, q1, q2) = (w0 * a[3], w1 * b[3], w2 * c[3]);
                    let q = q0 + q1 + q2;
                    let pos = [
                        (q0 * v[0][0] + q1 * v[1][0] + q2 * v[2][0]) / q,
                        (q0 * v[0][1] + q1 * v[1][1] + q2 * v[2][1]) / q,
                        (q0 * v[0][2] + q1 * v[1][2] + q2 * v[2][2]) / q,
                    ];
                    color[i] = shade(nrm, pos);
                }
            }
        }
    }
    let mut out = vec![0u8; size * size * 4];
    for y in 0..size {
        for x in 0..size {
            let (mut r, mut g, mut b, mut a) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
            for dy in 0..ss {
                for dx in 0..ss {
                    let i = (y * ss + dy) * n + x * ss + dx;
                    if depth[i] < f32::MAX {
                        r += color[i][0];
                        g += color[i][1];
                        b += color[i][2];
                        a += 1.0;
                    }
                }
            }
            if a > 0.0 {
                let o = (y * size + x) * 4;
                out[o] = (r / a * 255.0).round() as u8;
                out[o + 1] = (g / a * 255.0).round() as u8;
                out[o + 2] = (b / a * 255.0).round() as u8;
                out[o + 3] = (a / (ss * ss) as f32 * 255.0) as u8;
            }
        }
    }
    out
}

/// Writes triangles as a binary STL file (used for the sample models).
pub fn write_binary(tris: &[[[f32; 3]; 3]], title: &str) -> Vec<u8> {
    let mut out = vec![0u8; 80];
    for (i, b) in title.bytes().take(79).enumerate() {
        out[i] = b;
    }
    out.extend_from_slice(&(tris.len() as u32).to_le_bytes());
    for t in tris {
        let n = norm(cross(sub(t[1], t[0]), sub(t[2], t[0])));
        for c in n {
            out.extend_from_slice(&c.to_le_bytes());
        }
        for v in t {
            for c in v {
                out.extend_from_slice(&c.to_le_bytes());
            }
        }
        out.extend_from_slice(&[0, 0]);
    }
    out
}
