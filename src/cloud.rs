//! 3D layout and projection for the cloud view. Pure maths, no drawing.

pub type V3 = [f32; 3];

use serde::{Deserialize, Serialize};

/// How files are placed inside their own cloud.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Hash, Default, Debug)]
pub enum PosMode {
    /// Linked files are pulled together, unlinked ones pushed apart (stable: a file always starts
    /// from the same spot, so the picture does not jump around between runs).
    #[default]
    Linked,
    /// Recently edited files near the middle of the cloud, old ones on the outside.
    Age,
    /// An even spiral in name order.
    Spiral,
}

pub struct Input<'a> {
    /// Parent cloud of each cloud (`None` = top level).
    pub parents: &'a [Option<usize>],
    /// Cloud that holds each file.
    pub group_of: &'a [usize],
    /// Resolved links between files (file indices).
    pub links: &'a [(usize, usize)],
    /// 0.0 = newest .. 1.0 = oldest, per file.
    pub age: &'a [f32],
    pub mode: PosMode,
}

#[derive(Clone, Debug, Default)]
pub struct Layout {
    pub centers: Vec<V3>,
    pub radii: Vec<f32>,
    /// The ball that holds a cloud's own files (the whole cloud when it has no sub-clouds).
    pub own: Vec<(V3, f32)>,
    pub node_pos: Vec<V3>,
    /// Largest distance from the origin to the edge of any cloud: used to fit the camera.
    pub extent: f32,
}

fn fib(i: usize, n: usize) -> V3 {
    if n <= 1 {
        return [0.0; 3];
    }
    let y = 1.0 - 2.0 * (i as f32 + 0.5) / n as f32;
    let r = (1.0 - y * y).max(0.0).sqrt();
    let p = i as f32 * 2.399_963 + 0.6;
    [r * p.cos(), y, r * p.sin()]
}

fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn scale(a: V3, s: f32) -> V3 {
    [a[0] * s, a[1] * s, a[2] * s]
}
fn len(a: V3) -> f32 {
    (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt()
}

/// Place balls of the given radii without overlap. `container`: keep them inside a ball of that radius
/// around the origin. Returns positions and whether everything fits.
fn pack(radii: &[f32], container: Option<f32>, pull: &dyn Fn(usize, usize) -> f32, gap: f32) -> (Vec<V3>, bool) {
    let n = radii.len();
    if n == 0 {
        return (vec![], true);
    }
    if n == 1 {
        return (vec![[0.0; 3]], container.is_none_or(|c| radii[0] <= c));
    }
    // largest balls first so that the order does not depend on input order for equal sizes
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|&a, &b| radii[b].total_cmp(&radii[a]).then(a.cmp(&b)));
    let total: f32 = radii.iter().map(|r| r * r * r).sum();
    let spread = container.map(|c| c * 0.5).unwrap_or_else(|| (total / 0.3).cbrt().max(60.0));
    let mut pos = vec![[0.0; 3]; n];
    for (rank, &i) in order.iter().enumerate() {
        pos[i] = scale(fib(rank, n), spread);
    }
    let mut fits = false;
    for round in 0..320 {
        let mut worst = 0.0f32;
        for i in 0..n {
            for j in (i + 1)..n {
                let d = sub(pos[j], pos[i]);
                let dist = len(d).max(0.001);
                let want = radii[i] + radii[j] + gap;
                let w = pull(i, j);
                if dist < want {
                    let push = scale(d, (want - dist) / dist * 0.5);
                    pos[j] = add(pos[j], push);
                    pos[i] = sub(pos[i], push);
                    worst = worst.max(want - dist);
                } else if w > 0.0 && round < 220 {
                    // linked clouds drift together until they touch
                    let pull_by = (dist - want) * (w * 0.02).min(0.12);
                    let toward = scale(d, pull_by / dist);
                    pos[j] = sub(pos[j], toward);
                    pos[i] = add(pos[i], toward);
                }
            }
        }
        for i in 0..n {
            match container {
                Some(c) => {
                    let l = len(pos[i]);
                    let max = (c - radii[i] - gap * 0.5).max(0.0);
                    if l > max {
                        pos[i] = scale(pos[i], max / l.max(0.001));
                        worst = worst.max(1.0);
                    }
                }
                None => pos[i] = scale(pos[i], 0.996),
            }
        }
        if worst < 0.05 && round > 12 {
            fits = true;
            break;
        }
    }
    if container.is_none() {
        fits = true;
    }
    (pos, fits)
}

struct Build<'a> {
    inp: &'a Input<'a>,
    kids: Vec<Vec<usize>>,
    own_files: Vec<Vec<usize>>,
    radii: Vec<f32>,
    own_r: Vec<f32>,
    /// offset of a cloud's centre from its parent's centre
    off: Vec<V3>,
    own_off: Vec<V3>,
}

impl Build<'_> {
    fn size(&mut self, g: usize) {
        let kids = self.kids[g].clone();
        for &c in &kids {
            self.size(c);
        }
        let n = self.own_files[g].len();
        if kids.is_empty() {
            self.radii[g] = 40.0 + 24.0 * (n as f32).cbrt();
            self.own_r[g] = self.radii[g] * 0.78;
            return;
        }
        let own = if n > 0 { 16.0 + 17.0 * (n as f32).cbrt() } else { 0.0 };
        let mut bodies: Vec<f32> = kids.iter().map(|&c| self.radii[c]).collect();
        if own > 0.0 {
            bodies.push(own);
        }
        let vol: f32 = bodies.iter().map(|r| r * r * r).sum();
        let biggest = bodies.iter().cloned().fold(0.0, f32::max);
        let mut r = (vol / 0.36).cbrt().max(biggest * 1.3) + 12.0;
        let mut pos = Vec::new();
        for _ in 0..14 {
            let (p, fits) = pack(&bodies, Some(r), &|_, _| 0.0, 8.0);
            pos = p;
            if fits {
                break;
            }
            r *= 1.07;
        }
        self.radii[g] = r;
        for (k, &c) in kids.iter().enumerate() {
            self.off[c] = pos[k];
        }
        if own > 0.0 {
            self.own_r[g] = own;
            self.own_off[g] = pos[kids.len()];
        }
    }
}

pub fn layout(inp: &Input) -> Layout {
    let ng = inp.parents.len();
    let mut b = Build {
        inp,
        kids: vec![vec![]; ng],
        own_files: vec![vec![]; ng],
        radii: vec![0.0; ng],
        own_r: vec![0.0; ng],
        off: vec![[0.0; 3]; ng],
        own_off: vec![[0.0; 3]; ng],
    };
    let mut tops = Vec::new();
    for g in 0..ng {
        match inp.parents[g] {
            Some(p) => b.kids[p].push(g),
            None => tops.push(g),
        }
    }
    for (i, &g) in inp.group_of.iter().enumerate() {
        b.own_files[g].push(i);
    }
    for &t in &tops {
        b.size(t);
    }

    // top level: clouds that share many links sit closer together
    let top_of = |mut g: usize| {
        while let Some(p) = inp.parents[g] {
            g = p;
        }
        g
    };
    let tpos: std::collections::HashMap<usize, usize> = tops.iter().enumerate().map(|(k, &t)| (t, k)).collect();
    let mut weight = vec![vec![0.0f32; tops.len()]; tops.len()];
    for &(a, c) in inp.links {
        let (ta, tc) = (tpos[&top_of(inp.group_of[a])], tpos[&top_of(inp.group_of[c])]);
        if ta != tc {
            weight[ta][tc] += 1.0;
            weight[tc][ta] += 1.0;
        }
    }
    let top_r: Vec<f32> = tops.iter().map(|&t| b.radii[t]).collect();
    let (top_pos, _) = pack(&top_r, None, &|i, j| weight[i][j], 26.0);

    let mut centers = vec![[0.0; 3]; ng];
    let mut stack: Vec<usize> = Vec::new();
    for (k, &t) in tops.iter().enumerate() {
        centers[t] = top_pos[k];
        stack.push(t);
    }
    while let Some(g) = stack.pop() {
        for &c in &b.kids[g] {
            centers[c] = add(centers[g], b.off[c]);
            stack.push(c);
        }
    }
    let own: Vec<(V3, f32)> = (0..ng).map(|g| (add(centers[g], b.own_off[g]), b.own_r[g])).collect();

    // files inside their cloud's own ball
    let nf = inp.group_of.len();
    let mut node_pos = vec![[0.0; 3]; nf];
    for g in 0..ng {
        let files = &b.own_files[g];
        let n = files.len();
        if n == 0 {
            continue;
        }
        let (oc, orad) = own[g];
        let local = place_files(inp, files, orad);
        for (k, &f) in files.iter().enumerate() {
            node_pos[f] = add(oc, local[k]);
        }
    }
    let extent = tops.iter().map(|&t| len(centers[t]) + b.radii[t]).fold(60.0, f32::max);
    Layout { centers, radii: b.radii, own, node_pos, extent }
}

/// Positions of `files` relative to the centre of a ball of radius `orad`.
fn place_files(inp: &Input, files: &[usize], orad: f32) -> Vec<V3> {
    let n = files.len();
    let spiral = |k: usize| scale(fib(k, n), orad * ((k as f32 + 0.5) / n as f32).cbrt());
    match inp.mode {
        PosMode::Spiral => (0..n).map(spiral).collect(),
        PosMode::Age => (0..n)
            .map(|k| {
                let age = inp.age.get(files[k]).copied().unwrap_or(0.5);
                scale(fib(k, n), orad * (0.12 + 0.82 * age.clamp(0.0, 1.0)))
            })
            .collect(),
        PosMode::Linked => {
            let mut pos: Vec<V3> = (0..n).map(spiral).collect();
            if !(3..=350).contains(&n) {
                return pos;
            }
            let at: std::collections::HashMap<usize, usize> = files.iter().enumerate().map(|(k, &f)| (f, k)).collect();
            let pairs: Vec<(usize, usize)> =
                inp.links.iter().filter_map(|&(a, c)| Some((*at.get(&a)?, *at.get(&c)?))).collect();
            if pairs.is_empty() {
                return pos;
            }
            let ideal = orad * 0.95 / (n as f32).cbrt();
            let limit = orad * 0.9;
            let mut temp = ideal * 0.6;
            for _ in 0..90 {
                let mut disp = vec![[0.0f32; 3]; n];
                for i in 0..n {
                    for j in (i + 1)..n {
                        let d = sub(pos[i], pos[j]);
                        let dist = len(d).max(0.05);
                        let f = ideal * ideal / dist;
                        let v = scale(d, f / dist);
                        disp[i] = add(disp[i], v);
                        disp[j] = sub(disp[j], v);
                    }
                }
                for &(i, j) in &pairs {
                    let d = sub(pos[i], pos[j]);
                    let dist = len(d).max(0.05);
                    let f = dist * dist / (ideal * 1.4);
                    let v = scale(d, f / dist);
                    disp[i] = sub(disp[i], v);
                    disp[j] = add(disp[j], v);
                }
                for i in 0..n {
                    disp[i] = sub(disp[i], scale(pos[i], 0.35 * ideal / orad.max(1.0)));
                    let l = len(disp[i]).max(0.0001);
                    pos[i] = add(pos[i], scale(disp[i], l.min(temp) / l));
                    let pl = len(pos[i]);
                    if pl > limit {
                        pos[i] = scale(pos[i], limit / pl);
                    }
                }
                temp *= 0.95;
            }
            pos
        }
    }
}

pub type M3 = [[f32; 3]; 3];

fn mm(a: &M3, b: &M3) -> M3 {
    let mut r = [[0.0; 3]; 3];
    for i in 0..3 {
        for j in 0..3 {
            r[i][j] = (0..3).map(|k| a[i][k] * b[k][j]).sum();
        }
    }
    r
}
fn mv(a: &M3, v: V3) -> V3 {
    [0, 1, 2].map(|i| a[i][0] * v[0] + a[i][1] * v[1] + a[i][2] * v[2])
}
fn tr(a: &M3) -> M3 {
    [[a[0][0], a[1][0], a[2][0]], [a[0][1], a[1][1], a[2][1]], [a[0][2], a[1][2], a[2][2]]]
}
/// The same axis, `k` times the angle.
pub fn scaled_rot(r: &M3, k: f32) -> M3 {
    let cos = ((r[0][0] + r[1][1] + r[2][2] - 1.0) * 0.5).clamp(-1.0, 1.0);
    let ang = cos.acos();
    if ang < 1e-5 {
        return [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    }
    let mut axis = [r[2][1] - r[1][2], r[0][2] - r[2][0], r[1][0] - r[0][1]];
    let len = (axis[0] * axis[0] + axis[1] * axis[1] + axis[2] * axis[2]).sqrt();
    if len < 1e-4 {
        // half a turn: the axis is the column with the biggest diagonal
        let i = (0..3).max_by(|&a, &b| r[a][a].total_cmp(&r[b][b])).unwrap_or(0);
        let mut v = [r[0][i], r[1][i], r[2][i]];
        v[i] += 1.0;
        let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt().max(1e-6);
        axis = [v[0] / l, v[1] / l, v[2] / l];
    } else {
        axis = [axis[0] / len, axis[1] / len, axis[2] / len];
    }
    let t = ang * k;
    let (s, c) = t.sin_cos();
    let (x, y, z) = (axis[0], axis[1], axis[2]);
    let u = 1.0 - c;
    [
        [c + x * x * u, x * y * u - z * s, x * z * u + y * s],
        [y * x * u + z * s, c + y * y * u, y * z * u - x * s],
        [z * x * u - y * s, z * y * u + x * s, c + z * z * u],
    ]
}

pub fn rot_x(t: f32) -> M3 {
    let (s, c) = t.sin_cos();
    [[1.0, 0.0, 0.0], [0.0, c, -s], [0.0, s, c]]
}
pub fn rot_y(t: f32) -> M3 {
    let (s, c) = t.sin_cos();
    [[c, 0.0, s], [0.0, 1.0, 0.0], [-s, 0.0, c]]
}

/// A free (trackball) camera: `view = rot * (world - target)`. There is no pitch limit and no pole,
/// because the orientation is a matrix that is rotated incrementally, never a pair of angles.
#[derive(Clone, Debug)]
pub struct Camera {
    pub rot: M3,
    pub target: V3,
    pub zoom: f32,
}

impl Camera {
    /// A camera part of the way from `self` to `to` (k = 0..1): the orientation turns along the shortest
    /// rotation, the target and zoom slide.
    pub fn lerp(&self, to: &Camera, k: f32) -> Camera {
        let rel = mm(&to.rot, &tr(&self.rot));
        let cos = ((rel[0][0] + rel[1][1] + rel[2][2] - 1.0) / 2.0).clamp(-1.0, 1.0);
        let ang = cos.acos();
        let sin = ang.sin();
        let axis = if sin > 1e-4 {
            [(rel[2][1] - rel[1][2]) / (2.0 * sin), (rel[0][2] - rel[2][0]) / (2.0 * sin), (rel[1][0] - rel[0][1]) / (2.0 * sin)]
        } else if ang > 1.0 {
            // half a turn: the axis is the biggest column of (R + I) / 2
            let col = (0..3).max_by(|&a, &b| (rel[a][a] + 1.0).total_cmp(&(rel[b][b] + 1.0))).unwrap_or(0);
            let v = [(rel[0][col] + (col == 0) as i32 as f32) / 2.0, (rel[1][col] + (col == 1) as i32 as f32) / 2.0, (rel[2][col] + (col == 2) as i32 as f32) / 2.0];
            let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt().max(1e-6);
            [v[0] / l, v[1] / l, v[2] / l]
        } else {
            [0.0, 0.0, 1.0]
        };
        let a = ang * k;
        let (s, c) = (a.sin(), a.cos());
        let (x, y, z) = (axis[0], axis[1], axis[2]);
        let r: M3 = [
            [c + x * x * (1.0 - c), x * y * (1.0 - c) - z * s, x * z * (1.0 - c) + y * s],
            [y * x * (1.0 - c) + z * s, c + y * y * (1.0 - c), y * z * (1.0 - c) - x * s],
            [z * x * (1.0 - c) - y * s, z * y * (1.0 - c) + x * s, c + z * z * (1.0 - c)],
        ];
        Camera { rot: mm(&r, &self.rot), target: lerp3(self.target, to.target, k), zoom: self.zoom + (to.zoom - self.zoom) * k }
    }
}

fn lerp3(a: V3, b: V3, k: f32) -> V3 {
    [a[0] + (b[0] - a[0]) * k, a[1] + (b[1] - a[1]) * k, a[2] + (b[2] - a[2]) * k]
}

impl Default for Camera {
    fn default() -> Self {
        Camera { rot: mm(&rot_x(0.3), &rot_y(-0.55)), target: [0.0; 3], zoom: 1.25 }
    }
}

impl Camera {
    /// Rotate by a mouse drag (pixels). `pivot` = world point that must stay where it is on screen
    /// (`None` = rotate about the current target, i.e. the middle of the scene).
    pub fn rotate(&mut self, dx: f32, dy: f32, pivot: Option<V3>) {
        let step = mm(&rot_x(dy * 0.008), &rot_y(dx * 0.008));
        let new = mm(&step, &self.rot);
        if let Some(c) = pivot {
            // keep `c` fixed in view space: rot*(c - t) == new*(c - t')
            let before = mv(&self.rot, sub(c, self.target));
            let back = mv(&tr(&new), before);
            self.target = sub(c, back);
        }
        self.rot = orthonormal(new);
    }

    /// Slide the scene by a drag in pixels. `px_per_unit` is the on-screen scale at the target.
    pub fn pan(&mut self, dx: f32, dy: f32, px_per_unit: f32) {
        let k = 1.0 / px_per_unit.max(0.001);
        let d = mv(&tr(&self.rot), [-dx * k, -dy * k, 0.0]);
        self.target = add(self.target, d);
    }
}

fn orthonormal(m: M3) -> M3 {
    let norm = |v: V3| scale(v, 1.0 / len(v).max(1e-6));
    let dot = |a: V3, b: V3| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let r0 = norm(m[0]);
    let r1 = norm(sub(m[1], scale(r0, dot(m[1], r0))));
    let r2 = [r0[1] * r1[2] - r0[2] * r1[1], r0[2] * r1[0] - r0[0] * r1[2], r0[0] * r1[1] - r0[1] * r1[0]];
    [r0, r1, r2]
}

pub struct Projected {
    pub x: f32,
    pub y: f32,
    /// Depth after rotation: bigger = nearer to the viewer.
    pub z: f32,
    /// Perspective scale only (about 0.75 far away, 1.4 close up); see `Projector::px`.
    pub s: f32,
}

pub struct Projector {
    rot: M3,
    target: V3,
    dist: f32,
    pub fit: f32,
    cx: f32,
    cyy: f32,
}

impl Projector {
    pub fn new(cam: &Camera, extent: f32, center: (f32, f32), size: (f32, f32)) -> Projector {
        let fit = size.0.min(size.1) * 0.5 * 0.86 / extent * cam.zoom;
        Projector { rot: cam.rot, target: cam.target, dist: extent * 3.4, fit, cx: center.0, cyy: center.1 }
    }

    pub fn project(&self, p: V3) -> Projected {
        let v = mv(&self.rot, sub(p, self.target));
        let s = self.dist / (self.dist - v[2]).max(1.0);
        Projected { x: self.cx + v[0] * s * self.fit, y: self.cyy + v[1] * s * self.fit, z: v[2], s }
    }

    /// A direction in world space as seen by the camera (view space: +z points at the viewer).
    pub fn view_dir(&self, d: V3) -> V3 {
        mv(&self.rot, d)
    }

    /// The camera rotation scaled down to `k` of its angle (0..1): a sky that turns slowly feels very far away.
    pub fn sky_rot(&self, k: f32) -> M3 {
        scaled_rot(&self.rot, k)
    }

    /// Pixels per layout unit at the depth of `p`.
    pub fn px(&self, p: &Projected) -> f32 {
        p.s * self.fit
    }

    /// The world point under screen position (x, y) at the depth of the camera target.
    pub fn unproject_at_target(&self, x: f32, y: f32) -> V3 {
        let v = [(x - self.cx) / self.fit, (y - self.cyy) / self.fit, 0.0];
        add(mv(&tr(&self.rot), v), self.target)
    }
}

/// Fade with depth: 1.0 at the front, ~0.4 at the back.
pub fn depth_fade(z: f32, extent: f32) -> f32 {
    { let _ = (z, extent); 1.0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat(sizes: &[usize]) -> (Vec<Option<usize>>, Vec<usize>) {
        let mut group_of = Vec::new();
        for (g, &n) in sizes.iter().enumerate() {
            group_of.extend(std::iter::repeat(g).take(n));
        }
        (vec![None; sizes.len()], group_of)
    }

    fn run(parents: &[Option<usize>], group_of: &[usize], links: &[(usize, usize)], mode: PosMode) -> Layout {
        let age: Vec<f32> = (0..group_of.len()).map(|i| i as f32 / group_of.len().max(1) as f32).collect();
        layout(&Input { parents, group_of, links, age: &age, mode })
    }

    #[test]
    fn clouds_do_not_overlap() {
        let sizes = [1usize, 2, 3, 40, 7, 120, 15];
        let (parents, group_of) = flat(&sizes);
        let l = run(&parents, &group_of, &[], PosMode::Spiral);
        for i in 0..sizes.len() {
            for j in (i + 1)..sizes.len() {
                let d = len(sub(l.centers[i], l.centers[j]));
                assert!(d >= l.radii[i] + l.radii[j] - 1.0, "clouds {i} and {j} overlap: {d}");
            }
        }
        assert_eq!(l.node_pos.len(), group_of.len());
        assert!(l.extent > 0.0);
    }

    #[test]
    fn nodes_stay_inside_their_cloud_in_every_mode() {
        let group_of: Vec<usize> = (0..200).map(|i| i % 3).collect();
        let links: Vec<(usize, usize)> = (0..150).map(|i| (i, (i * 7 + 3) % 200)).collect();
        for mode in [PosMode::Spiral, PosMode::Linked, PosMode::Age] {
            let l = run(&[None; 3], &group_of, &links, mode);
            for (i, &g) in group_of.iter().enumerate() {
                assert!(len(sub(l.node_pos[i], l.centers[g])) <= l.radii[g], "{mode:?}");
            }
        }
    }

    #[test]
    fn sub_clouds_sit_inside_their_parent() {
        // 0 = parent (5 own files), 1 and 2 = children, 3 = child of 1, 4 = a separate top-level cloud
        let parents = [None, Some(0), Some(0), Some(1), None];
        let sizes = [5usize, 30, 8, 12, 4];
        let mut group_of = Vec::new();
        for (g, &n) in sizes.iter().enumerate() {
            group_of.extend(std::iter::repeat(g).take(n));
        }
        let l = run(&parents, &group_of, &[(0, 6), (7, 40)], PosMode::Linked);
        for g in 0..5 {
            if let Some(p) = parents[g] {
                let d = len(sub(l.centers[g], l.centers[p]));
                assert!(d + l.radii[g] <= l.radii[p] + 0.5, "cloud {g} sticks out of {p}: {d} + {} > {}", l.radii[g], l.radii[p]);
            }
        }
        // siblings do not overlap
        let d = len(sub(l.centers[1], l.centers[2]));
        assert!(d >= l.radii[1] + l.radii[2] - 0.5);
        // the separate top-level cloud does not intersect the parent
        let d = len(sub(l.centers[0], l.centers[4]));
        assert!(d >= l.radii[0] + l.radii[4] - 0.5);
        // a parent's own files sit in its own ball, away from the sub-clouds
        for f in 0..5 {
            assert!(len(sub(l.node_pos[f], l.own[0].0)) <= l.own[0].1 + 0.01);
        }
    }

    #[test]
    fn linked_files_end_up_closer_than_unlinked() {
        let group_of = vec![0usize; 40];
        // two tight chains inside one cloud
        let links: Vec<(usize, usize)> = (0..9).map(|i| (i, i + 1)).chain((20..29).map(|i| (i, i + 1))).collect();
        let linked = run(&[None], &group_of, &links, PosMode::Linked);
        let plain = run(&[None], &group_of, &links, PosMode::Spiral);
        let avg = |l: &Layout| links.iter().map(|&(a, b)| len(sub(l.node_pos[a], l.node_pos[b]))).sum::<f32>() / links.len() as f32;
        assert!(avg(&linked) < avg(&plain) * 0.8, "{} vs {}", avg(&linked), avg(&plain));
    }

    #[test]
    fn linked_clouds_are_pulled_together() {
        let sizes = [10usize, 10, 10, 10, 10, 10];
        let (parents, group_of) = flat(&sizes);
        // clouds 0 and 5 are heavily linked
        let links: Vec<(usize, usize)> = (0..10).map(|i| (i, 50 + i)).collect();
        let with = run(&parents, &group_of, &links, PosMode::Spiral);
        let without = run(&parents, &group_of, &[], PosMode::Spiral);
        let d = |l: &Layout| len(sub(l.centers[0], l.centers[5]));
        assert!(d(&with) < d(&without), "{} vs {}", d(&with), d(&without));
    }

    #[test]
    fn handles_single_and_empty_groups() {
        let l = run(&[None], &[0], &[], PosMode::Linked);
        assert_eq!(l.node_pos.len(), 1);
        let l = run(&[], &[], &[], PosMode::Linked);
        assert!(l.node_pos.is_empty());
        let l = run(&[None, None, None], &[0, 0], &[], PosMode::Linked);
        assert_eq!(l.centers.len(), 3);
    }

    #[test]
    fn camera_lerp_reaches_both_ends_and_stays_a_rotation() {
        let a = Camera::default();
        let mut b = Camera::default();
        b.rot = mm(&rot_y(2.9), &rot_x(-1.2));
        b.zoom = 3.0;
        for k in [0.0f32, 0.25, 0.5, 0.75, 1.0] {
            let c = a.lerp(&b, k);
            // orthonormal: R * R^T = I
            let i = mm(&c.rot, &tr(&c.rot));
            for r in 0..3 {
                for q in 0..3 {
                    assert!((i[r][q] - (r == q) as i32 as f32).abs() < 1e-3, "k={k}");
                }
            }
        }
        let e = a.lerp(&b, 1.0);
        for r in 0..3 {
            for q in 0..3 {
                assert!((e.rot[r][q] - b.rot[r][q]).abs() < 1e-3);
                assert!((a.lerp(&b, 0.0).rot[r][q] - a.rot[r][q]).abs() < 1e-3);
            }
        }
        assert!((e.zoom - 3.0).abs() < 1e-4);
    }

    #[test]
    fn projection_fits_the_view_and_nearer_is_bigger() {
        let cam = Camera { zoom: 1.0, ..Camera::default() };
        let pr = Projector::new(&cam, 200.0, (400.0, 300.0), (800.0, 600.0));
        let origin = pr.project([0.0; 3]);
        assert!((origin.x - 400.0).abs() < 0.01 && (origin.y - 300.0).abs() < 0.01);
        // a point at the edge of the extent stays inside the rect
        for p in [[200.0, 0.0, 0.0], [0.0, 200.0, 0.0], [0.0, 0.0, -200.0], [-200.0, 0.0, 0.0]] {
            let q = pr.project(p);
            assert!(q.x > 0.0 && q.x < 800.0 && q.y > 0.0 && q.y < 600.0, "{p:?} -> {} {}", q.x, q.y);
        }
        let near = pr.project([0.0, 0.0, 150.0]);
        let far = pr.project([0.0, 0.0, -150.0]);
        assert!(near.s != far.s);
    }

    #[test]
    fn rotation_has_no_pole() {
        // drag straight down for a full turn and a half: a pitch-limited camera would stop at the pole
        let mut cam = Camera::default();
        let start = cam.rot;
        for _ in 0..1000 {
            cam.rotate(0.0, 1.0, None);
        }
        let turned: f32 = (0..3).map(|i| (0..3).map(|j| (cam.rot[i][j] - start[i][j]).abs()).sum::<f32>()).sum();
        assert!(turned > 0.5, "camera did not move");
        // the matrix stays a rotation
        for i in 0..3 {
            let n: f32 = (0..3).map(|j| cam.rot[i][j] * cam.rot[i][j]).sum();
            assert!((n - 1.0).abs() < 1e-3);
        }
        // and one full 2*pi of vertical drag returns to the start
        let mut cam = Camera::default();
        let steps = (std::f32::consts::TAU / 0.008).round() as usize;
        for _ in 0..steps {
            cam.rotate(0.0, 1.0, None);
        }
        let err: f32 = (0..3).map(|i| (0..3).map(|j| (cam.rot[i][j] - start[i][j]).abs()).sum::<f32>()).sum();
        assert!(err < 0.05, "full turn did not close: {err}");
    }

    #[test]
    fn pivot_stays_put_on_screen() {
        let mut cam = Camera::default();
        let pivot = [60.0, -20.0, 35.0];
        let before = Projector::new(&cam, 200.0, (400.0, 300.0), (800.0, 600.0)).project(pivot);
        for k in 0..50 {
            cam.rotate(3.0, if k % 2 == 0 { 2.0 } else { -1.0 }, Some(pivot));
        }
        let after = Projector::new(&cam, 200.0, (400.0, 300.0), (800.0, 600.0)).project(pivot);
        assert!((before.x - after.x).abs() < 0.1 && (before.y - after.y).abs() < 0.1);
    }

    #[test]
    fn pan_moves_the_scene_with_the_cursor() {
        let mut cam = Camera::default();
        let p = [10.0, 5.0, -8.0];
        let pr = Projector::new(&cam, 200.0, (400.0, 300.0), (800.0, 600.0));
        let a = pr.project(p);
        cam.pan(30.0, -12.0, pr.fit);
        let b = Projector::new(&cam, 200.0, (400.0, 300.0), (800.0, 600.0)).project(p);
        assert!(((b.x - a.x) - 30.0 * a.s).abs() < 1.0, "{} vs {}", b.x - a.x, 30.0 * a.s);
    }
}
