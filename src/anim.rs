//! Smooth transitions: the easing curve (a cubic Bézier you can edit) and the state that moves
//! every point and cloud from where it was to where the new layout wants it.

use crate::cloud::{Layout, V3};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;

/// Cubic Bézier easing, same convention as CSS: control points (x1,y1) and (x2,y2), ends at (0,0) and (1,1).
/// y may leave 0..1 for overshoot.
pub type Curve = [f32; 4];

pub const PRESETS: [(&str, Curve); 7] = [
    ("Smooth", [0.65, 0.0, 0.35, 1.0]),
    ("Ease out", [0.0, 0.0, 0.2, 1.0]),
    ("Ease in", [0.8, 0.0, 1.0, 1.0]),
    ("Gentle", [0.25, 0.1, 0.25, 1.0]),
    ("Overshoot", [0.34, 1.56, 0.64, 1.0]),
    ("Snappy", [0.2, 0.9, 0.1, 1.0]),
    ("Linear", [0.0, 0.0, 1.0, 1.0]),
];

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct InterpCfg {
    pub curve: Curve,
    pub duration_ms: u32,
    /// Name of the preset the curve came from (empty once edited by hand).
    pub name: String,
    pub saved: Vec<(String, Curve)>,
}

impl Default for InterpCfg {
    fn default() -> Self {
        InterpCfg { curve: PRESETS[0].1, duration_ms: 800, name: PRESETS[0].0.to_string(), saved: Vec::new() }
    }
}

pub fn ease(c: Curve, t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t <= 0.0 || t >= 1.0 {
        return t;
    }
    let (x1, x2) = (c[0].clamp(0.0, 1.0), c[2].clamp(0.0, 1.0));
    let bez = |a: f32, b: f32, s: f32| {
        let u = 1.0 - s;
        3.0 * u * u * s * a + 3.0 * u * s * s * b + s * s * s
    };
    let (mut lo, mut hi) = (0.0f32, 1.0f32);
    for _ in 0..28 {
        let mid = (lo + hi) / 2.0;
        if bez(x1, x2, mid) < t {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    bez(c[1], c[3], (lo + hi) / 2.0)
}

fn lerp(a: V3, b: V3, k: f32) -> V3 {
    [a[0] + (b[0] - a[0]) * k, a[1] + (b[1] - a[1]) * k, a[2] + (b[2] - a[2]) * k]
}

/// Everything needed to know where things are drawn this frame.
#[derive(Default)]
pub struct Anim {
    /// The layout the scene is heading for.
    target: Option<Arc<Layout>>,
    /// Ids of that layout's files and clouds (file key; cloud mode + path).
    node_ids: Vec<String>,
    group_ids: Vec<String>,
    /// Where things were when the layout last changed.
    from_nodes: HashMap<String, V3>,
    from_groups: HashMap<String, (V3, f32, V3, f32)>,
    from_extent: f32,
    start: f64,
    dur: f64,
    /// What was drawn last frame (the starting point if the layout changes mid-flight).
    shown: Option<Arc<Layout>>,
    pub running: bool,
}

impl Anim {
    /// The layout to draw right now. `aliases` maps a file's new key to its old one (after a move),
    /// `hint` is an exact starting spot for one file (where the user dropped it).
    pub fn is_target(&self, t: &Arc<Layout>) -> bool {
        self.target.as_ref().is_some_and(|x| Arc::ptr_eq(x, t))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn frame(
        &mut self,
        now: f64,
        target: &Arc<Layout>,
        node_ids: &[String],
        group_ids: &[String],
        group_of: &[usize],
        cfg: &InterpCfg,
        aliases: &HashMap<String, String>,
        hint: Option<(String, V3)>,
    ) -> Arc<Layout> {
        let changed = !self.is_target(target);
        if changed {
            let had = self.shown.is_some();
            self.from_nodes.clear();
            self.from_groups.clear();
            if let Some(prev) = self.shown.clone() {
                for (i, id) in self.node_ids.iter().enumerate() {
                    if let Some(&p) = prev.node_pos.get(i) {
                        self.from_nodes.insert(id.clone(), p);
                    }
                }
                for (g, id) in self.group_ids.iter().enumerate() {
                    if g < prev.centers.len() && g < prev.own.len() {
                        self.from_groups.insert(id.clone(), (prev.centers[g], prev.radii[g], prev.own[g].0, prev.own[g].1));
                    }
                }
                self.from_extent = prev.extent;
            }
            if let Some((k, p)) = hint {
                self.from_nodes.insert(k, p);
            }
            self.target = Some(target.clone());
            self.node_ids = node_ids.to_vec();
            self.group_ids = group_ids.to_vec();
            self.start = now;
            self.dur = (cfg.duration_ms as f64 / 1000.0).max(0.01);
            if !had {
                // first layout ever: nothing to move from
                self.shown = Some(target.clone());
                self.running = false;
                return target.clone();
            }
        }
        let t = ((now - self.start) / self.dur) as f32;
        if t >= 1.0 || self.from_nodes.is_empty() && self.from_groups.is_empty() {
            self.running = false;
            self.shown = Some(target.clone());
            return target.clone();
        }
        let k = ease(cfg.curve, t);
        self.running = true;
        let mut members: Vec<Vec<usize>> = vec![Vec::new(); target.centers.len()];
        for (i, &g) in group_of.iter().enumerate() {
            if let Some(m) = members.get_mut(g) {
                m.push(i);
            }
        }
        let n = target.node_pos.len();
        // starting position of each file: its old spot, else the old spot of the key it had before a move,
        // else the middle of its cloud (new files grow out of their cloud)
        let mut node_pos = Vec::with_capacity(n);
        let mut node_from = Vec::with_capacity(n);
        for i in 0..n {
            let id = &self.node_ids[i];
            let from = self.from_nodes.get(id).or_else(|| aliases.get(id).and_then(|o| self.from_nodes.get(o))).copied();
            node_from.push(from);
        }
        let gcount = target.centers.len();
        let mut centers = Vec::with_capacity(gcount);
        let mut radii = Vec::with_capacity(gcount);
        let mut own = Vec::with_capacity(gcount);
        for g in 0..gcount {
            let (tc, tr, toc, tor) = (target.centers[g], target.radii[g], target.own[g].0, target.own[g].1);
            let from = self.from_groups.get(&self.group_ids[g]).copied().or_else(|| {
                // a cloud that did not exist: it grows out of the middle of the files it now holds
                let pts: Vec<V3> = members.get(g).map(|m| m.iter().filter_map(|&i| node_from[i]).collect()).unwrap_or_default();
                if pts.is_empty() {
                    return None;
                }
                let c = pts.iter().fold([0.0; 3], |a, p| [a[0] + p[0], a[1] + p[1], a[2] + p[2]]);
                let c = [c[0] / pts.len() as f32, c[1] / pts.len() as f32, c[2] / pts.len() as f32];
                Some((c, 0.0, c, 0.0))
            });
            let (fc, fr, foc, for_) = from.unwrap_or((tc, 0.0, toc, 0.0));
            centers.push(lerp(fc, tc, k));
            radii.push((fr + (tr - fr) * k).max(0.0));
            own.push((lerp(foc, toc, k), (for_ + (tor - for_) * k).max(0.0)));
        }
        for i in 0..n {
            let to = target.node_pos[i];
            let from = node_from[i].unwrap_or_else(|| {
                // nowhere to come from: start in the middle of its (current) cloud
                let g = group_of.get(i).copied().unwrap_or(0);
                own.get(g).map(|o| o.0).unwrap_or(to)
            });
            node_pos.push(lerp(from, to, k));
        }
        let extent = self.from_extent + (target.extent - self.from_extent) * k;
        let l = Arc::new(Layout { centers, radii, own, node_pos, extent: extent.max(1.0) });
        self.shown = Some(l.clone());
        l
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn easing_hits_both_ends_and_is_monotonic_for_ordinary_curves() {
        for (_, c) in PRESETS.iter().filter(|(n, _)| *n != "Overshoot") {
            assert!(ease(*c, 0.0).abs() < 1e-4);
            assert!((ease(*c, 1.0) - 1.0).abs() < 1e-4);
            let mut last = -1.0;
            for s in 0..=20 {
                let v = ease(*c, s as f32 / 20.0);
                assert!(v >= last - 1e-3, "{c:?} went backwards");
                last = v;
            }
        }
        assert!((ease([0.0, 0.0, 1.0, 1.0], 0.37) - 0.37).abs() < 1e-3, "linear stays linear");
        assert!(PRESETS.iter().find(|(n, _)| *n == "Overshoot").map(|(_, c)| (0..=20).any(|s| ease(*c, s as f32 / 20.0) > 1.0)).unwrap());
    }

    fn lay(x: f32) -> Arc<Layout> {
        Arc::new(Layout { centers: vec![[x, 0.0, 0.0]], radii: vec![10.0], own: vec![([x, 0.0, 0.0], 10.0)], node_pos: vec![[x, 0.0, 0.0]], extent: 20.0 })
    }

    #[test]
    fn a_changed_layout_is_blended_from_the_old_one() {
        let cfg = InterpCfg { curve: [0.0, 0.0, 1.0, 1.0], duration_ms: 1000, ..Default::default() };
        let mut a = Anim::default();
        let ids = vec!["f".to_string()];
        let gids = vec!["g".to_string()];
        let mem = vec![0usize];
        let al = HashMap::new();
        let l1 = lay(0.0);
        let r = a.frame(0.0, &l1, &ids, &gids, &mem, &cfg, &al, None);
        assert!(Arc::ptr_eq(&r, &l1));
        let l2 = lay(100.0);
        let r = a.frame(1.0, &l2, &ids, &gids, &mem, &cfg, &al, None);
        assert!(r.node_pos[0][0].abs() < 1e-3, "starts where it was");
        let r = a.frame(1.5, &l2, &ids, &gids, &mem, &cfg, &al, None);
        assert!((r.node_pos[0][0] - 50.0).abs() < 1.0 && a.running);
        assert!((r.centers[0][0] - 50.0).abs() < 1.0);
        let r = a.frame(2.5, &l2, &ids, &gids, &mem, &cfg, &al, None);
        assert!(Arc::ptr_eq(&r, &l2) && !a.running);
    }

    #[test]
    fn a_moved_file_starts_from_its_old_key_or_the_drop_spot() {
        let cfg = InterpCfg { curve: [0.0, 0.0, 1.0, 1.0], duration_ms: 1000, ..Default::default() };
        let mut a = Anim::default();
        let gids = vec!["g".to_string()];
        let mem = vec![0usize];
        a.frame(0.0, &lay(0.0), &["old".to_string()], &gids, &mem, &cfg, &HashMap::new(), None);
        let mut al = HashMap::new();
        al.insert("new".to_string(), "old".to_string());
        let r = a.frame(1.0, &lay(100.0), &["new".to_string()], &gids, &mem, &cfg, &al, None);
        assert!(r.node_pos[0][0].abs() < 1e-3);
        let r = a.frame(1.0, &lay(40.0), &["x".to_string()], &gids, &mem, &cfg, &HashMap::new(), Some(("x".into(), [-30.0, 0.0, 0.0])));
        assert!((r.node_pos[0][0] + 30.0).abs() < 1e-3);
    }
}
