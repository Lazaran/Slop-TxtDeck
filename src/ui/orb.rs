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

const SKY_N: usize = 332;
static SKY_FACES: std::sync::OnceLock<Vec<Vec<u8>>> = std::sync::OnceLock::new();

fn sky_faces() -> &'static Vec<Vec<u8>> {
    SKY_FACES.get_or_init(|| {
        let srcs: [&[u8]; 6] = [
            include_bytes!("../../assets/sky/posx.png"),
            include_bytes!("../../assets/sky/negx.png"),
            include_bytes!("../../assets/sky/posy.png"),
            include_bytes!("../../assets/sky/negy.png"),
            include_bytes!("../../assets/sky/posz.png"),
            include_bytes!("../../assets/sky/negz.png"),
        ];
        srcs.iter()
            .map(|b| {
                let blank = vec![0u8; SKY_N * SKY_N * 3];
                let mut dec = png::Decoder::new(std::io::Cursor::new(*b));
                dec.set_transformations(png::Transformations::EXPAND);
                let Ok(mut rd) = dec.read_info() else { return blank };
                let mut buf = vec![0u8; rd.output_buffer_size().unwrap_or(0)];
                let Ok(info) = rd.next_frame(&mut buf) else { return blank };
                if info.width as usize != SKY_N || info.height as usize != SKY_N {
                    return blank;
                }
                let ch = info.color_type.samples();
                let mut out = Vec::with_capacity(SKY_N * SKY_N * 3);
                for px in buf[..info.buffer_size()].chunks(ch) {
                    let (r, g, b) = if ch >= 3 { (px[0], px[1], px[2]) } else { (px[0], px[0], px[0]) };
                    out.extend_from_slice(&[r, g, b]);
                }
                out
            })
            .collect()
    })
}

/// Colour of the cube map in direction `d` (world space), bilinear inside the face. Standard GL face layout.
pub fn cube_sample(d: [f32; 3]) -> [f32; 3] {
    let faces = sky_faces();
    let (x, y, z) = (d[0], d[1], d[2]);
    let (ax, ay, az) = (x.abs(), y.abs(), z.abs());
    let (face, sc, tc, ma) = if ax >= ay && ax >= az {
        if x > 0.0 { (0, -z, -y, ax) } else { (1, z, -y, ax) }
    } else if ay >= az {
        if y > 0.0 { (2, x, z, ay) } else { (3, x, -z, ay) }
    } else if z > 0.0 {
        (4, x, -y, az)
    } else {
        (5, -x, -y, az)
    };
    let n = SKY_N as f32;
    let fx = ((sc / ma + 1.0) * 0.5 * n - 0.5).clamp(0.0, n - 1.001);
    let fy = ((tc / ma + 1.0) * 0.5 * n - 0.5).clamp(0.0, n - 1.001);
    let (x0, y0) = (fx as usize, fy as usize);
    let (tx, ty) = (fx - x0 as f32, fy - y0 as f32);
    let f = &faces[face];
    let at = |xx: usize, yy: usize, c: usize| f[(yy * SKY_N + xx) * 3 + c] as f32 / 255.0;
    let mut out = [0.0; 3];
    for (c, o) in out.iter_mut().enumerate() {
        let top = at(x0, y0, c) * (1.0 - tx) + at(x0 + 1, y0, c) * tx;
        let bot = at(x0, y0 + 1, c) * (1.0 - tx) + at(x0 + 1, y0 + 1, c) * tx;
        *o = top * (1.0 - ty) + bot * ty;
    }
    out
}

/// A cube-map sky, very far away: the camera's turning moves it only a little, so it reads as the distant backdrop
/// and nothing in it can hide a point or a cloud. Black is transparent, so it works on dark and light themes.
pub fn skybox(painter: &Painter, rect: Rect, pr: &Projector, th: &Theme) {
    let amount = th.dust.clamp(0.0, 3.0);
    if amount < 0.02 || rect.width() < 8.0 || rect.height() < 8.0 {
        return;
    }
    let painter = painter.with_clip_rect(rect);
    let rs = pr.sky_rot(0.3);
    let strength = amount.min(1.5) * if th.dark { 0.55 } else { 0.35 };
    let scale = 3.0f32;
    let (w, h) = (((rect.width() / scale) as usize).max(16), ((rect.height() / scale) as usize).max(16));
    let mut key = (w as u64) << 20 ^ (h as u64) ^ ((th.dark as u64) << 60) ^ ((strength * 1000.0) as u64) << 40;
    for r in rs.iter() {
        for v in r {
            key = key.wrapping_mul(0x100000001b3).wrapping_add((v * 4000.0).round() as i32 as u64);
        }
    }
    let ctx = painter.ctx().clone();
    let slot = eframe::egui::Id::new("txtdeck_sky_tex");
    let cached: Option<(u64, eframe::egui::TextureHandle)> = ctx.data(|d| d.get_temp(slot));
    let tex = match cached {
        Some((k, t)) if k == key => t,
        _ => {
            // pixel -> direction in view space -> world (the transpose of the slowed rotation)
            let f = (w.max(h) as f32) * 0.42;
            let (cx, cy) = (w as f32 * 0.5, h as f32 * 0.5);
            let mut px = Vec::with_capacity(w * h);
            for y in 0..h {
                for x in 0..w {
                    let (vx, vy, vz) = ((x as f32 + 0.5 - cx) / f, (y as f32 + 0.5 - cy) / f, -1.0f32);
                    let l = (vx * vx + vy * vy + 1.0).sqrt();
                    let v = [vx / l, vy / l, vz / l];
                    let d = [0, 1, 2].map(|j| rs[0][j] * v[0] + rs[1][j] * v[1] + rs[2][j] * v[2]);
                    let c = cube_sample(d);
                    let lum = c[0].max(c[1]).max(c[2]);
                    let a = (lum * 1.6).clamp(0.0, 1.0) * strength.min(1.0);
                    // premultiplied: colour keeps its hue, black fades out
                    let k = if lum > 1e-4 { a / lum } else { 0.0 };
                    let q = |v: f32| (v * k * 255.0).clamp(0.0, 255.0) as u8;
                    px.push(Color32::from_rgba_premultiplied(q(c[0]), q(c[1]), q(c[2]), (a * 255.0) as u8));
                }
            }
            let img = eframe::egui::ColorImage::new([w, h], px);
            let t = ctx.load_texture("txtdeck_sky", img, eframe::egui::TextureOptions::LINEAR);
            ctx.data_mut(|d| d.insert_temp(slot, (key, t.clone())));
            t
        }
    };
    painter.image(tex.id(), rect, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
}
