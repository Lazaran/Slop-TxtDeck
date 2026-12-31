//! Soft, shaded drawing for the cloud view: fuzzy glassy spheres that turn with the scene, and a
//! skybox of far-away stars and faint galaxies that only rotates (it never moves when you zoom or pan).

use super::Theme;
use crate::cloud::Projector;
use eframe::egui::{epaint::Vertex, pos2, vec2, Color32, Mesh, Painter, Pos2, Rect, Shape, Stroke};

/// Where the light is in the world; it is rotated by the camera, so highlights slide across the spheres as you turn.
pub const LIGHT_WORLD: [f32; 3] = [-0.45, 0.62, 0.64];

fn norm(v: [f32; 3]) -> [f32; 3] {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt().max(1e-6);
    [v[0] / l, v[1] / l, v[2] / l]
}

fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn mix(a: Color32, b: Color32, k: f32) -> Color32 {
    crate::anim::lerp_color(a, b, k.clamp(0.0, 1.0))
}

fn premul(rgb: [f32; 3], a: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(
        (rgb[0].clamp(0.0, 1.0) * 255.0) as u8,
        (rgb[1].clamp(0.0, 1.0) * 255.0) as u8,
        (rgb[2].clamp(0.0, 1.0) * 255.0) as u8,
        (a.clamp(0.0, 1.0) * 255.0) as u8,
    )
}

/// A fuzzy, glass-like ball: denser toward the middle, a lit side that follows the world light,
/// a soft glow at the rim and no hard edge.
pub fn soft_sphere(painter: &Painter, c: Pos2, r: f32, tint: Color32, body: f32, light_view: [f32; 3], rim_boost: f32, dark: bool) {
    const RINGS: [f32; 9] = [0.0, 0.2, 0.4, 0.58, 0.74, 0.87, 0.96, 1.05, 1.16];
    const SEGS: usize = 40;
    let l = norm(light_view);
    let h = norm([l[0], l[1], l[2] + 1.0]);
    let base = [tint.r() as f32 / 255.0, tint.g() as f32 / 255.0, tint.b() as f32 / 255.0];
    let mut mesh = Mesh::default();
    let vertex = |rho: f32, phi: f32| -> Vertex {
        let (x, y) = (rho * phi.cos(), rho * phi.sin());
        let inside = rho <= 1.0;
        let z = if inside { (1.0 - rho * rho).max(0.0).sqrt() } else { 0.0 };
        let n = [x.min(1.0).max(-1.0), y, z];
        let diff = (n[0] * l[0] + n[1] * l[1] + n[2] * l[2]).max(0.0);
        let spec = (n[0] * h[0] + n[1] * h[1] + n[2] * h[2]).max(0.0).powf(28.0);
        let shade = if dark { 0.55 + 0.75 * diff } else { 0.7 + 0.45 * diff };
        let rim = (1.0 - z).powf(2.6);
        let mut rgb = [base[0] * shade, base[1] * shade, base[2] * shade];
        // the rim glows in the cloud's color, the lit patch gets a faint white sheen
        for k in 0..3 {
            rgb[k] = rgb[k] + base[k] * rim * 0.5 + spec * 0.22 * body.min(0.3) / 0.3 + (1.0 - base[k]) * 0.0;
        }
        let core = body * (0.35 + 0.65 * z.powf(0.6)) * (0.75 + 0.5 * diff);
        let edge = body.max(0.05) * 0.0 + (0.13 + 0.18 * rim_boost.min(1.5)) * rim;
        let mut a = core + edge;
        if !inside {
            // beyond the edge the glow fades out smoothly, which is what makes the cloud look fuzzy
            let f = 1.0 - smooth(1.0, 1.16, rho);
            a = (0.13 + 0.18 * rim_boost.min(1.5)) * f * f;
        }
        Vertex { pos: c + vec2(x, y) * r, uv: eframe::egui::epaint::WHITE_UV, color: premul(rgb, a) }
    };
    for (k, &rho) in RINGS.iter().enumerate() {
        for s in 0..SEGS {
            let phi = s as f32 / SEGS as f32 * std::f32::consts::TAU;
            mesh.vertices.push(vertex(rho, phi));
        }
        if k == 0 {
            continue;
        }
        let (a0, b0) = (((k - 1) * SEGS) as u32, (k * SEGS) as u32);
        for s in 0..SEGS as u32 {
            let s1 = (s + 1) % SEGS as u32;
            mesh.indices.extend_from_slice(&[a0 + s, b0 + s, b0 + s1, a0 + s, b0 + s1, a0 + s1]);
        }
    }
    painter.add(Shape::mesh(mesh));
}

/// Three faint great circles that turn with the scene: they make the cloud read as a ball, not a disc.
pub fn sphere_rings(painter: &Painter, pr: &Projector, c: Pos2, r: f32, tint: Color32, strength: f32) {
    if r < 16.0 {
        return;
    }
    const N: usize = 56;
    for axis in 0..3 {
        let mut prev: Option<(Pos2, f32)> = None;
        for k in 0..=N {
            let a = k as f32 / N as f32 * std::f32::consts::TAU;
            let w = match axis {
                0 => [a.cos(), a.sin(), 0.0],
                1 => [a.cos(), 0.0, a.sin()],
                _ => [0.0, a.cos(), a.sin()],
            };
            let v = pr.view_dir(w);
            let p = c + vec2(v[0], v[1]) * r;
            if let Some((q, qz)) = prev {
                let z = (v[2] + qz) * 0.5;
                // the far side of the ring is dimmer
                let f = 0.35 + 0.65 * smooth(-0.4, 0.5, z);
                painter.line_segment([q, p], Stroke::new(1.0, Color32::from_rgba_unmultiplied(tint.r(), tint.g(), tint.b(), (255.0 * 0.2 * strength * f) as u8)));
            }
            prev = Some((p, v[2]));
        }
    }
}

fn hash(k: u32, salt: u32) -> f32 {
    let mut h = k.wrapping_mul(0x9e37_79b1) ^ salt.wrapping_mul(0x85eb_ca6b);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2c1b_3c6d);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297a_2d39);
    h ^= h >> 15;
    (h & 0xffff) as f32 / 65535.0
}

fn dir_of(k: u32, salt: u32) -> [f32; 3] {
    let z = hash(k, salt) * 2.0 - 1.0;
    let phi = hash(k, salt + 1) * std::f32::consts::TAU;
    let s = (1.0 - z * z).max(0.0).sqrt();
    [s * phi.cos(), s * phi.sin(), z]
}

/// A soft elliptical glow (a galaxy, a nebula).
fn blob(painter: &Painter, c: Pos2, rx: f32, ry: f32, rot: f32, col: [f32; 3], alpha: f32) {
    const RINGS: [f32; 6] = [0.0, 0.25, 0.5, 0.72, 0.9, 1.0];
    const SEGS: usize = 18;
    let (sr, cr) = rot.sin_cos();
    let mut mesh = Mesh::default();
    for (k, &rho) in RINGS.iter().enumerate() {
        let f = (1.0 - rho).powf(1.7);
        for s in 0..SEGS {
            let phi = s as f32 / SEGS as f32 * std::f32::consts::TAU;
            let (x, y) = (rho * rx * phi.cos(), rho * ry * phi.sin());
            mesh.vertices.push(Vertex { pos: c + vec2(x * cr - y * sr, x * sr + y * cr), uv: eframe::egui::epaint::WHITE_UV, color: premul(col, alpha * f) });
        }
        if k > 0 {
            let (a0, b0) = (((k - 1) * SEGS) as u32, (k * SEGS) as u32);
            for s in 0..SEGS as u32 {
                let s1 = (s + 1) % SEGS as u32;
                mesh.indices.extend_from_slice(&[a0 + s, b0 + s, b0 + s1, a0 + s, b0 + s1, a0 + s1]);
            }
        }
    }
    painter.add(Shape::mesh(mesh));
}

/// Far-away stars, a faint band of galaxy light and a few galaxy clusters. Only the camera's rotation
/// moves them, so you can turn through the scene and feel its depth, and nothing here can hide a point or a cloud.
pub fn skybox(painter: &Painter, rect: Rect, pr: &Projector, th: &Theme) {
    let amount = th.dust.clamp(0.0, 3.0);
    if amount < 0.02 {
        return;
    }
    let painter = painter.with_clip_rect(rect.shrink(1.0));
    let center = rect.center();
    let k = rect.width().max(rect.height()) * 0.5 / 1.45;
    // direction (world) -> screen, or None if it is behind us
    let place = |w: [f32; 3]| -> Option<(Pos2, f32)> {
        let v = pr.view_dir(w);
        let theta = v[2].clamp(-1.0, 1.0).acos();
        if theta > 1.75 {
            return None;
        }
        let xy = (v[0] * v[0] + v[1] * v[1]).sqrt().max(1e-5);
        Some((center + vec2(v[0] / xy, v[1] / xy) * theta * k, theta))
    };
    let (ink, warm, cool, haze): (Color32, [f32; 3], [f32; 3], [f32; 3]) = if th.dark {
        (th.text, [1.0, 0.86, 0.7], [0.7, 0.82, 1.0], [0.55, 0.6, 0.95])
    } else {
        (th.muted, [0.55, 0.4, 0.25], [0.3, 0.4, 0.6], [0.35, 0.4, 0.6])
    };
    let gain = if th.dark { 1.0 } else { 0.55 };

    // the band of galaxy light: soft blobs strung along a great circle
    let tilt = [0.35f32, 0.8, 0.48];
    let n = norm(tilt);
    let u = norm([n[1], -n[0], 0.0]);
    let w = [n[1] * u[2] - n[2] * u[1], n[2] * u[0] - n[0] * u[2], n[0] * u[1] - n[1] * u[0]];
    for i in 0..48u32 {
        let a = i as f32 / 48.0 * std::f32::consts::TAU;
        let jitter = (hash(i, 90) - 0.5) * 0.22;
        let d = [
            u[0] * a.cos() + w[0] * a.sin() + n[0] * jitter,
            u[1] * a.cos() + w[1] * a.sin() + n[1] * jitter,
            u[2] * a.cos() + w[2] * a.sin() + n[2] * jitter,
        ];
        if let Some((p, _)) = place(norm(d)) {
            let rr = k * (0.14 + 0.1 * hash(i, 91));
            blob(&painter, p, rr, rr * 0.7, hash(i, 92) * 3.0, haze, 0.05 * amount.min(2.0) * gain);
        }
    }
    // galaxy clusters: a glow with a handful of specks inside
    for g in 0..9u32 {
        let Some((p, _)) = place(dir_of(g, 300)) else { continue };
        let rx = k * (0.07 + 0.09 * hash(g, 301));
        let ry = rx * (0.4 + 0.4 * hash(g, 302));
        let rot = hash(g, 303) * 3.14;
        let c = if hash(g, 304) > 0.5 { warm } else { cool };
        blob(&painter, p, rx, ry, rot, c, 0.17 * amount.min(2.0) * gain);
        blob(&painter, p, rx * 0.35, ry * 0.4, rot, [1.0, 1.0, 1.0], 0.07 * amount.min(2.0) * gain);
        for s in 0..9u32 {
            let (a, d) = (hash(g * 31 + s, 310) * std::f32::consts::TAU, hash(g * 31 + s, 311).sqrt());
            let (x, y) = (d * rx * a.cos(), d * ry * a.sin());
            let q = p + vec2(x * rot.cos() - y * rot.sin(), x * rot.sin() + y * rot.cos());
            painter.circle_filled(q, 0.5 + 0.5 * hash(g * 31 + s, 312), mix(Color32::TRANSPARENT, ink, 0.35 * amount.min(1.5) * gain));
        }
    }
    // the stars: tiny, dim and the same size at every zoom, unlike the points
    let count = (320.0 * amount.min(3.0)) as u32;
    for i in 0..count {
        let Some((p, _)) = place(dir_of(i, 1)) else { continue };
        if !rect.contains(p) {
            continue;
        }
        let bright = hash(i, 5);
        let size = 0.45 + 0.75 * bright * bright;
        let a = (0.2 + 0.6 * bright) * gain * amount.min(1.5);
        let col = match hash(i, 6) {
            x if x > 0.86 => mix(Color32::TRANSPARENT, Color32::from_rgb((warm[0] * 255.0) as u8, (warm[1] * 255.0) as u8, (warm[2] * 255.0) as u8), a),
            x if x > 0.72 => mix(Color32::TRANSPARENT, Color32::from_rgb((cool[0] * 255.0) as u8, (cool[1] * 255.0) as u8, (cool[2] * 255.0) as u8), a),
            _ => mix(Color32::TRANSPARENT, ink, a),
        };
        painter.circle_filled(p, size, col);
    }
}
