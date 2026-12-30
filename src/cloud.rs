//! 3D layout and projection for the cloud view. Pure maths, no drawing.

pub type V3 = [f32; 3];

pub struct Layout {
    pub centers: Vec<V3>,
    pub radii: Vec<f32>,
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

/// `group_of[i]` is the cloud that file `i` belongs to (0..n_groups).
pub fn layout(group_of: &[usize], n_groups: usize) -> Layout {
    let mut counts = vec![0usize; n_groups];
    for &g in group_of {
        counts[g] += 1;
    }
    let radii: Vec<f32> = counts.iter().map(|&n| 40.0 + 24.0 * (n as f32).cbrt()).collect();

    // Start on a sphere just big enough to hold every cloud, then push overlapping clouds apart.
    let area: f32 = radii.iter().map(|r| std::f32::consts::PI * r * r).sum::<f32>() * 2.4;
    let big = (area / (4.0 * std::f32::consts::PI)).sqrt().max(90.0);
    let mut centers: Vec<V3> = (0..n_groups).map(|i| scale(fib(i, n_groups.max(2)), big)).collect();
    if n_groups == 1 {
        centers[0] = [0.0; 3];
    }
    for _ in 0..240 {
        let mut moved = false;
        for i in 0..n_groups {
            for j in (i + 1)..n_groups {
                let d = sub(centers[j], centers[i]);
                let dist = len(d).max(0.001);
                let want = radii[i] + radii[j] + 26.0;
                if dist < want {
                    let push = scale(d, (want - dist) / dist * 0.5);
                    centers[j] = add(centers[j], push);
                    centers[i] = sub(centers[i], push);
                    moved = true;
                }
            }
        }
        for c in centers.iter_mut() {
            *c = scale(*c, 0.995); // gentle pull to the middle
        }
        if !moved {
            break;
        }
    }

    // Spread the files of each cloud through its ball.
    let mut seen = vec![0usize; n_groups];
    let node_pos: Vec<V3> = group_of
        .iter()
        .map(|&g| {
            let i = seen[g];
            seen[g] += 1;
            let n = counts[g];
            let dist = radii[g] * 0.78 * ((i as f32 + 0.5) / n as f32).cbrt();
            add(centers[g], scale(fib(i, n), dist))
        })
        .collect();

    let extent = (0..n_groups).map(|g| len(centers[g]) + radii[g]).fold(60.0, f32::max);
    Layout { centers, radii, node_pos, extent }
}

pub struct Camera {
    pub yaw: f32,
    pub pitch: f32,
    pub zoom: f32,
}

impl Default for Camera {
    fn default() -> Self {
        Camera { yaw: -0.55, pitch: 0.3, zoom: 1.0 }
    }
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
    cy: f32,
    sy: f32,
    cp: f32,
    sp: f32,
    dist: f32,
    pub fit: f32,
    cx: f32,
    cyy: f32,
}

impl Projector {
    pub fn new(cam: &Camera, extent: f32, center: (f32, f32), size: (f32, f32)) -> Projector {
        let fit = size.0.min(size.1) * 0.5 * 0.86 / extent * cam.zoom;
        Projector {
            cy: cam.yaw.cos(),
            sy: cam.yaw.sin(),
            cp: cam.pitch.cos(),
            sp: cam.pitch.sin(),
            dist: extent * 3.4,
            fit,
            cx: center.0,
            cyy: center.1,
        }
    }

    pub fn project(&self, p: V3) -> Projected {
        let x1 = p[0] * self.cy + p[2] * self.sy;
        let z1 = -p[0] * self.sy + p[2] * self.cy;
        let y2 = p[1] * self.cp - z1 * self.sp;
        let z2 = p[1] * self.sp + z1 * self.cp;
        let s = self.dist / (self.dist - z2).max(1.0);
        Projected { x: self.cx + x1 * s * self.fit, y: self.cyy + y2 * s * self.fit, z: z2, s }
    }

    /// Pixels per layout unit at the depth of `p`.
    pub fn px(&self, p: &Projected) -> f32 {
        p.s * self.fit
    }
}

/// Fade with depth: 1.0 at the front, ~0.4 at the back.
pub fn depth_fade(z: f32, extent: f32) -> f32 {
    (0.72 + 0.28 * z / extent).clamp(0.38, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clouds_do_not_overlap() {
        // 7 clouds of very different sizes
        let sizes = [1usize, 2, 3, 40, 7, 120, 15];
        let mut group_of = Vec::new();
        for (g, &n) in sizes.iter().enumerate() {
            group_of.extend(std::iter::repeat(g).take(n));
        }
        let l = layout(&group_of, sizes.len());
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
    fn nodes_stay_inside_their_cloud() {
        let group_of: Vec<usize> = (0..200).map(|i| i % 3).collect();
        let l = layout(&group_of, 3);
        for (i, &g) in group_of.iter().enumerate() {
            assert!(len(sub(l.node_pos[i], l.centers[g])) <= l.radii[g]);
        }
    }

    #[test]
    fn handles_single_and_empty_groups() {
        let l = layout(&[0], 1);
        assert_eq!(l.node_pos[0], [0.0; 3]);
        let l = layout(&[], 0);
        assert!(l.node_pos.is_empty());
        // a group with no files at all must not break anything
        let l = layout(&[0, 0], 3);
        assert_eq!(l.centers.len(), 3);
    }

    #[test]
    fn projection_fits_the_view_and_nearer_is_bigger() {
        let cam = Camera::default();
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
}
