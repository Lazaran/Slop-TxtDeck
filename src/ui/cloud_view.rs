//! The 3D cloud view: drawing, hover details, right-click menus, picking things up and moving them.

use super::{alpha, cat_color, human_ago, human_size, open_color, open_new_file, point_color, tag_color, Theme};
use crate::cloud::{self, Projected, Projector};
use crate::model::{self, FileRec, Graph};
use crate::{rgb, App, CloudTarget, ColorTarget, Derived, Dialog, DragKind, GroupBy};
use eframe::egui::{
    self, pos2, vec2, Align, Align2, Button, Color32, FontId, Frame, Layout, Pos2, Rect, RichText, Sense, Shape, Stroke, StrokeKind, Ui,
};
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Hit {
    None,
    Node(usize),
    /// index into the link list
    Link(usize),
    Group(usize),
    /// file index, which broken link
    Ghost(usize, usize),
}

struct LinkLine {
    i: usize,
    j: usize,
    cross: bool,
    pts: Vec<Pos2>,
    z: f32,
    /// custom color, if the user chose one
    custom: Option<Color32>,
}

fn dist_to_segment(p: Pos2, a: Pos2, b: Pos2) -> f32 {
    let ab = b - a;
    let l2 = ab.length_sq();
    if l2 < 1e-6 {
        return p.distance(a);
    }
    let t = (((p - a).dot(ab)) / l2).clamp(0.0, 1.0);
    p.distance(a + ab * t)
}

trait Xy {
    fn xy(&self) -> Pos2;
}
impl Xy for Projected {
    fn xy(&self) -> Pos2 {
        pos2(self.x, self.y)
    }
}

/// Is `g` the cloud `anc` or somewhere inside it?
fn inside(d: &Derived, mut g: usize, anc: usize) -> bool {
    loop {
        if g == anc {
            return true;
        }
        match d.groups[g].parent {
            Some(p) => g = p,
            None => return false,
        }
    }
}

/// Can the thing being dragged be dropped into cloud `target` (`None` = empty space)? Err = why not.
fn can_drop(app: &App, d: &Derived, drag: &DragKind, target: Option<usize>) -> Result<(), String> {
    match drag {
        DragKind::Node(rel) => {
            let Some(t) = target else { return Err("Drop it into a cloud".into()) };
            let Some(i) = app.index_of(rel) else { return Err("File not found".into()) };
            if d.group_of[i] == t {
                return Err("Already in this cloud".into());
            }
            Ok(())
        }
        DragKind::Group(g) => {
            if let Some(t) = target {
                if inside(d, t, *g) {
                    return Err("A cloud cannot go inside itself".into());
                }
                if d.groups[*g].parent == Some(t) {
                    return Err("Already in this cloud".into());
                }
                // moving into the root / uncategorized cloud means "top level"
                if d.groups[t].fixed && d.groups[t].path.is_empty() && d.groups[*g].parent.is_none() {
                    return Err("Already at the top level".into());
                }
            } else if d.groups[*g].parent.is_none() {
                return Err("Already at the top level".into());
            }
            Ok(())
        }
    }
}

pub fn cloud_view(app: &mut App, ui: &mut Ui, th: &Theme) {
    let d = app.derived.clone();
    let files = app.files.clone();
    let graph = app.graph.clone();
    let n = files.len();
    let size = vec2(ui.available_width(), (ui.available_height() - 6.0).max(320.0));
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click_and_drag());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 14.0, th.cloud_bg);
    if th.scanlines > 0.01 {
        let mut y = rect.top() + 3.0;
        let col = alpha(if th.dark { Color32::WHITE } else { Color32::BLACK }, 0.035 * th.scanlines.min(1.5));
        while y < rect.bottom() {
            painter.line_segment([pos2(rect.left() + 6.0, y), pos2(rect.right() - 6.0, y)], Stroke::new(1.0, col));
            y += 3.0;
        }
    }
    if th.neon > 0.01 {
        let k = th.neon.min(1.0);
        painter.rect_stroke(rect, 14.0, Stroke::new(5.0, alpha(th.accent, 0.07 * k)), StrokeKind::Inside);
        painter.rect_stroke(rect, 14.0, Stroke::new(2.5, alpha(th.accent, 0.12 * k)), StrokeKind::Inside);
        painter.rect_stroke(rect, 14.0, Stroke::new(1.0, crate::anim::lerp_color(th.line, th.accent, 0.7 * k)), StrokeKind::Inside);
    } else {
        painter.rect_stroke(rect, 14.0, Stroke::new(1.0, th.line), StrokeKind::Inside);
    }
    if n == 0 || d.group_of.len() != n || graph.out.len() != n || d.layout.node_pos.len() != n || d.layout.centers.len() != d.groups.len() {
        painter.text(rect.center(), Align2::CENTER_CENTER, "No files to show yet.", FontId::proportional(15.0), th.muted);
        return;
    }
    let now = ui.input(|i| i.time);
    let fresh = !app.anim.is_target(&d.layout);
    let (node_ids, group_ids, aliases, hint) = if fresh {
        let mode = if app.cfg.group_by == GroupBy::Folder { 'f' } else { 'c' };
        (
            files.iter().map(|f| f.key.clone()).collect::<Vec<_>>(),
            d.groups.iter().map(|g| format!("{mode}:{}", g.path)).collect::<Vec<_>>(),
            std::mem::take(&mut app.key_alias),
            app.drop_from.take().filter(|h| now - h.2 < 4.0).map(|h| (h.0, h.1)),
        )
    } else {
        (Vec::new(), Vec::new(), Default::default(), None)
    };
    let lay = app.anim.frame(now, &d.layout, &node_ids, &group_ids, &d.group_of, &app.cfg.interp, &aliases, hint);
    if app.anim.running {
        ui.ctx().request_repaint();
    }
    let ctx = ui.ctx().clone();
    if let Some((from, to, start)) = app.cam_anim.clone() {
        let t = ((now - start) / (app.cfg.interp.duration_ms as f64 / 1000.0 * 0.9).max(0.2)) as f32;
        if t >= 1.0 {
            app.cam = to;
            app.cam_anim = None;
        } else {
            app.cam = from.lerp(&to, crate::anim::ease(app.cfg.interp.curve, t));
            ctx.request_repaint();
        }
        app.zoom_goal = app.cam.zoom;
    }

    if resp.hovered() {
        let s = ui.input(|i| i.smooth_scroll_delta.y);
        if s != 0.0 {
            app.cam_anim = None;
            app.zoom_goal = (app.zoom_goal * (1.0 + s * 0.0015)).clamp(0.2, 8.0);
        }
    }
    // zoom glides toward its goal instead of jumping
    let diff = app.zoom_goal - app.cam.zoom;
    if diff.abs() > 0.002 {
        let dt = ui.input(|i| i.stable_dt).min(0.05);
        app.cam.zoom += diff * (1.0 - (-dt * 14.0).exp());
        ui.ctx().request_repaint();
    } else {
        app.cam.zoom = app.zoom_goal;
    }

    let ext = lay.extent;
    let pr = Projector::new(&app.cam, ext, (rect.center().x, rect.center().y), (rect.width(), rect.height()));
    let pts: Vec<Projected> = lay.node_pos.iter().map(|&p| pr.project(p)).collect();
    let gpts: Vec<Projected> = lay.centers.iter().map(|&p| pr.project(p)).collect();
    // point size is fixed on screen: the same at every zoom and angle
    // points grow gently with zoom (square root): zoomed out stays uncrowded, zoomed in is easy to see
    let point_scale = app.cfg.point_scale.clamp(0.3, 6.0) * app.cam.zoom.clamp(0.2, 8.0).sqrt();
    let node_r = |i: usize| -> f32 {
        let norm = (files[i].size as f32 + 1.0).ln() / (d.max_size as f32 + 1.0).ln();
        // size follows zoom gently; viewing angle never changes it
        (3.4 + 6.4 * norm) * point_scale
    };
    let store_has = |prefix: &str| app.store.colors.keys().any(|k| k.starts_with(prefix));
    let has_link_colors = store_has("link:");
    let has_file_colors = store_has("file:");

    // ---- star dust: tiny specks scattered through the space; they shift against each other as you rotate and zoom
    if th.dust > 0.01 {
        let count = (150.0 * th.dust.min(3.0)) as usize;
        let tt = now as f32;
        let hash = |k: u32, salt: u32| -> f32 {
            let mut h = k.wrapping_mul(0x9e37_79b1) ^ salt.wrapping_mul(0x85eb_ca6b);
            h ^= h >> 15;
            h = h.wrapping_mul(0x2c1b_3c6d);
            h ^= h >> 12;
            h = h.wrapping_mul(0x297a_2d39);
            h ^= h >> 15;
            (h & 0xffff) as f32 / 65535.0
        };
        let span = ext * 1.7;
        for k in 0..count as u32 {
            let ph = hash(k, 7) * 6.283;
            let p = [
                (hash(k, 1) * 2.0 - 1.0) * span + (tt * 0.05 + ph).sin() * ext * 0.05,
                (hash(k, 2) * 2.0 - 1.0) * span + (tt * 0.04 + ph * 1.3).cos() * ext * 0.05,
                (hash(k, 3) * 2.0 - 1.0) * span + (tt * 0.03 + ph * 0.7).sin() * ext * 0.05,
            ];
            let q = pr.project(p);
            let pos = pos2(q.x, q.y);
            if !rect.contains(pos) {
                continue;
            }
            // nearer specks are bigger and brighter, so the depth reads
            let near = (q.s * 0.8).clamp(0.45, 1.6);
            let size = (0.6 + 1.3 * hash(k, 4)) * near * (0.8 + 0.2 * app.cam.zoom.clamp(0.2, 8.0).sqrt());
            let a = (0.12 + 0.4 * hash(k, 5)) * near * th.dust.min(1.6);
            let col = if hash(k, 6) > 0.8 { th.accent } else if th.dark { th.text } else { th.muted };
            painter.circle_filled(pos, size, alpha(col, a.clamp(0.0, 0.8)));
        }
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(60));
    }

    // ---- links as screen-space curves
    let mut lines: Vec<LinkLine> = Vec::new();
    for i in 0..n {
        for &j in &graph.out[i] {
            let (gi, gj) = (d.group_of[i], d.group_of[j]);
            let cross = gi != gj;
            let (a3, b3) = (lay.node_pos[i], lay.node_pos[j]);
            let mid = [(a3[0] + b3[0]) / 2.0, (a3[1] + b3[1]) / 2.0, (a3[2] + b3[2]) / 2.0];
            let dv = [b3[0] - a3[0], b3[1] - a3[1], b3[2] - a3[2]];
            let pv = [dv[1] * 0.3 - dv[2], -dv[0] * 0.3, dv[0]];
            let pl = (pv[0] * pv[0] + pv[1] * pv[1] + pv[2] * pv[2]).sqrt().max(0.001);
            let c3 = if cross {
                [mid[0] * 0.5, mid[1] * 0.5, mid[2] * 0.5]
            } else {
                let gc = lay.own[gi].0;
                [0, 1, 2].map(|k| mid[k] + (mid[k] - gc[k]) * 0.6 + pv[k] / pl * 14.0)
            };
            let c = pr.project(c3);
            let (a, b) = (pts[i].xy(), pts[j].xy());
            let ctrl = pos2(c.x, c.y);
            let u1 = (ctrl - a).normalized();
            let u2 = (b - ctrl).normalized();
            let start = a + u1 * (node_r(i) + 2.0);
            let end = b - u2 * (node_r(j) + 4.0);
            let steps = 12;
            let mut v = Vec::with_capacity(steps + 1);
            for s in 0..=steps {
                let t = s as f32 / steps as f32;
                let q = (1.0 - t) * (1.0 - t);
                let r = 2.0 * (1.0 - t) * t;
                let u = t * t;
                v.push(pos2(q * start.x + r * ctrl.x + u * end.x, q * start.y + r * ctrl.y + u * end.y));
            }
            let custom = if has_link_colors { app.store.color(&format!("link:{}>{}", files[i].key, files[j].key)).map(rgb) } else { None };
            lines.push(LinkLine { i, j, cross, pts: v, z: (pts[i].z + pts[j].z) / 2.0, custom });
        }
    }

    // ---- broken-link markers: a short dashed stub pointing away from the cloud
    let mut ghosts: Vec<(usize, usize, Pos2, Pos2)> = Vec::new();
    for i in 0..n {
        for (k, _) in graph.broken[i].iter().enumerate().take(3) {
            let g = d.group_of[i];
            let away = {
                let v = pts[i].xy() - pos2(gpts[g].x, gpts[g].y);
                if v.length() < 1.0 { vec2(1.0, -0.3).normalized() } else { v.normalized() }
            };
            let rot = k as f32 * 0.7;
            let dir = vec2(away.x * rot.cos() - away.y * rot.sin(), away.x * rot.sin() + away.y * rot.cos());
            let a = pts[i].xy() + dir * (node_r(i) + 3.0);
            let b = pts[i].xy() + dir * (node_r(i) + 30.0);
            ghosts.push((i, k, a, b));
        }
    }

    // ---- hit test (a closure: drag start and the context menu need it too)
    let screen_r = |g: usize| lay.radii[g] * pr.px(&gpts[g]);
    let group_at = |pt: Pos2, skip: &dyn Fn(usize) -> bool| -> Option<usize> {
        // the smallest cloud under the cursor = the innermost one
        let mut best: Option<(usize, f32)> = None;
        for g in 0..gpts.len() {
            if skip(g) {
                continue;
            }
            let r = screen_r(g);
            if pos2(gpts[g].x, gpts[g].y).distance(pt) <= r && best.is_none_or(|(_, br)| r < br) {
                best = Some((g, r));
            }
        }
        best.map(|b| b.0)
    };
    let hit_at = |pt: Pos2| -> Hit {
        let mut hit = Hit::None;
        let mut best_z = f32::NEG_INFINITY;
        for i in 0..n {
            if pts[i].xy().distance(pt) <= node_r(i) + 3.0 && pts[i].z > best_z {
                best_z = pts[i].z;
                hit = Hit::Node(i);
            }
        }
        if hit == Hit::None {
            for &(i, k, _, b) in ghosts.iter() {
                if b.distance(pt) < 10.0 {
                    hit = Hit::Ghost(i, k);
                }
            }
        }
        if hit == Hit::None {
            let mut best = 6.5;
            for (li, l) in lines.iter().enumerate() {
                for w in l.pts.windows(2) {
                    let dd = dist_to_segment(pt, w[0], w[1]);
                    if dd < best {
                        best = dd;
                        hit = Hit::Link(li);
                    }
                }
            }
        }
        if hit == Hit::None {
            if let Some(g) = group_at(pt, &|_| false) {
                hit = Hit::Group(g);
            }
        }
        hit
    };

    // ---- pick up: hold the left button on a file or cloud, then press the right button too
    let (p_down, s_down, p_pressed, s_pressed, ptr) =
        ui.input(|i| (i.pointer.primary_down(), i.pointer.secondary_down(), i.pointer.primary_pressed(), i.pointer.secondary_pressed(), i.pointer.latest_pos()));
    let ptr_in = ptr.filter(|p| rect.contains(*p));
    app.drag_ended = false;
    if p_pressed {
        app.press_hit = ptr_in.and_then(|pt| match hit_at(pt) {
            Hit::Node(i) => Some(DragKind::Node(files[i].rel.clone())),
            Hit::Group(g) if !d.groups[g].fixed => Some(DragKind::Group(g)),
            _ => None,
        });
    }
    if app.cloud_drag.is_none() && p_down && s_pressed && ptr_in.is_some() {
        app.cloud_drag = app.press_hit.clone();
    }
    let mut drop_target: Option<usize> = None;
    let mut drop_state: Option<Result<(), String>> = None;
    if let Some(drag) = app.cloud_drag.clone() {
        let moving_group = if let DragKind::Group(g) = &drag { Some(*g) } else { None };
        let skip = |g: usize| moving_group.is_some_and(|m| inside(&d, g, m));
        drop_target = ptr.and_then(|pt| group_at(pt, &skip));
        // a file may also be dropped on a cloud that holds it (no-op), shown as invalid
        drop_state = Some(can_drop(app, &d, &drag, drop_target));
        if !(p_down && s_down) {
            app.drag_ended = true;
            if let Some(Ok(())) = &drop_state {
                let target_path = drop_target.map(|t| d.groups[t].path.clone()).unwrap_or_default();
                match &drag {
                    DragKind::Node(rel) => {
                        if let (Some(i), Some(pt)) = (app.index_of(rel), ptr) {
                            app.drop_from = Some((files[i].key.clone(), pr.unproject_at_target(pt.x, pt.y), now));
                        }
                        app.move_file_to_cloud(rel, &target_path)
                    }
                    DragKind::Group(g) => {
                        let path = d.groups[*g].path.clone();
                        app.move_cloud(&path, &target_path);
                    }
                }
            } else if let Some(Err(why)) = &drop_state {
                app.status = why.clone();
            }
            app.cloud_drag = None;
            drop_target = None;
            drop_state = None;
        }
    }
    let dragging = app.cloud_drag.is_some();

    // ---- camera: left drag rotates freely (no pole, no limit), right drag pans
    let hit = match resp.hover_pos().filter(|_| !resp.dragged() && !dragging) {
        Some(pt) => hit_at(pt),
        None => Hit::None,
    };
    if !dragging {
        if resp.drag_started_by(egui::PointerButton::Primary) {
            app.rot_pivot = match app.cfg.pivot {
                crate::Pivot::Origin => None,
                crate::Pivot::PressPoint => {
                    let pt = ui.input(|i| i.pointer.press_origin()).unwrap_or(rect.center());
                    Some(match hit_at(pt) {
                        Hit::Node(i) => lay.node_pos[i],
                        Hit::Group(g) => lay.centers[g],
                        Hit::Link(li) => {
                            let (a, b) = (lay.node_pos[lines[li].i], lay.node_pos[lines[li].j]);
                            [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0, (a[2] + b[2]) / 2.0]
                        }
                        Hit::Ghost(i, _) => lay.node_pos[i],
                        Hit::None => pr.unproject_at_target(pt.x, pt.y),
                    })
                }
            };
        }
        if resp.dragged() {
            app.cam_anim = None;
        }
        if resp.dragged_by(egui::PointerButton::Primary) {
            let dl = resp.drag_delta();
            app.cam.rotate(dl.x, dl.y, app.rot_pivot);
        }
        if resp.dragged_by(egui::PointerButton::Secondary) {
            let dl = resp.drag_delta();
            app.cam.pan(dl.x, dl.y, pr.fit);
        }
    }

    // what a right click lands on (the menu is built from this)
    if resp.secondary_clicked() && !app.drag_ended {
        let pt = ui.input(|i| i.pointer.interact_pos()).unwrap_or(rect.center());
        app.cloud_menu = Some(match hit_at(pt) {
            Hit::Node(i) => CloudTarget::Node(files[i].rel.clone()),
            Hit::Link(li) => CloudTarget::Link(files[lines[li].i].rel.clone(), files[lines[li].j].rel.clone()),
            Hit::Group(g) => CloudTarget::Group(g),
            Hit::Ghost(i, _) => CloudTarget::Node(files[i].rel.clone()),
            Hit::None => CloudTarget::Space,
        });
    }

    // ---- what lights up while hovering
    let mut hot_node = vec![false; n];
    let mut hot_link = vec![false; lines.len()];
    let has_hover = hit != Hit::None;
    match hit {
        Hit::Node(h) => {
            hot_node[h] = true;
            for (li, l) in lines.iter().enumerate() {
                if l.i == h || l.j == h {
                    hot_link[li] = true;
                    hot_node[l.i] = true;
                    hot_node[l.j] = true;
                }
            }
        }
        Hit::Link(li) => {
            hot_link[li] = true;
            hot_node[lines[li].i] = true;
            hot_node[lines[li].j] = true;
        }
        Hit::Group(g) => {
            for i in 0..n {
                if inside(&d, d.group_of[i], g) {
                    hot_node[i] = true;
                }
            }
            for (li, l) in lines.iter().enumerate() {
                if hot_node[l.i] || hot_node[l.j] {
                    hot_link[li] = true;
                    hot_node[l.i] = true;
                    hot_node[l.j] = true;
                }
            }
        }
        Hit::Ghost(i, _) => hot_node[i] = true,
        Hit::None => {}
    }
    let tag_on = app.filters.tag.is_some();
    let dragged_rel = match &app.cloud_drag {
        Some(DragKind::Node(r)) => Some(r.clone()),
        _ => None,
    };
    let dragged_group = if let Some(DragKind::Group(g)) = &app.cloud_drag { Some(*g) } else { None };

    // ---- clouds, back to front
    let mut gorder: Vec<usize> = (0..gpts.len()).collect();
    gorder.sort_by(|&a, &b| gpts[a].z.total_cmp(&gpts[b].z));
    for &g in &gorder {
        let gp = &gpts[g];
        let c = pos2(gp.x, gp.y);
        let r = screen_r(g);
        let fade = cloud::depth_fade(gp.z, ext);
        let tint = match app.cfg.group_by {
            GroupBy::Category => {
                if d.groups[g].path.is_empty() {
                    th.muted
                } else {
                    cat_color(th, &d, d.cats.iter().position(|s| *s == d.groups[g].path))
                }
            }
            GroupBy::Folder => app.store.color(&format!("folder:{}", d.groups[g].path)).map(rgb).unwrap_or(th.muted),
        };
        let gid = egui::Id::new(("cg", d.groups[g].path.as_str(), app.cfg.group_by == GroupBy::Folder));
        let tint = crate::anim::tween_color(&ctx, gid.with("tint"), tint);
        let hov = hit == Hit::Group(g);
        let is_target = drop_target == Some(g);
        let moving = dragged_group.is_some_and(|m| inside(&d, g, m));
        let mut body = (if hov { 0.16 } else { 0.07 }) * th.sphere;
        if is_target {
            body = 0.26;
        }
        if moving {
            body *= 0.4;
        }
        let body = crate::anim::tween(&ctx, gid.with("body"), body);
        painter.circle_filled(c, r, alpha(tint, body * fade));
        painter.circle_filled(c - vec2(r * 0.28, r * 0.3), r * 0.55, alpha(Color32::WHITE, if th.dark { 0.025 } else { 0.18 } * fade));
        if is_target {
            let ok = matches!(drop_state, Some(Ok(())));
            let col = if ok { th.accent } else { th.danger };
            painter.circle_stroke(c, r + 3.0, Stroke::new(4.0, alpha(col, 0.35)));
            painter.circle_stroke(c, r, Stroke::new(2.6, col));
        } else {
            painter.circle_stroke(c, r, Stroke::new(if moving { 1.0 } else { 1.2 }, alpha(tint, 0.6 * fade * if moving { 0.4 } else { 1.0 })));
        }
        let count = d.group_of.iter().filter(|&&x| x == g).count();
        // tiny clouds only show their name when pointed at, so labels do not pile up
        if r < 22.0 && !hov && !is_target {
            continue;
        }
        painter.text(
            pos2(c.x, c.y - r - 9.0),
            Align2::CENTER_BOTTOM,
            format!("{} · {}", d.groups[g].label.to_uppercase(), count),
            FontId::proportional(if d.groups[g].parent.is_some() { 11.0 } else { 12.0 }),
            alpha(th.text, 0.9 * fade.max(0.55)),
        );
    }

    // ---- links
    let many = lines.len() > 2500;
    for (li, l) in lines.iter().enumerate() {
        let both_lit = d.lit[l.i] && d.lit[l.j];
        let vis = if d.visible[l.i] && d.visible[l.j] { 1.0 } else { 0.25 };
        let base = if has_hover {
            if hot_link[li] { 1.0 } else { 0.07 }
        } else if tag_on {
            if both_lit { 0.95 } else { 0.05 }
        } else if l.cross {
            0.85
        } else {
            0.55
        };
        let a = base * vis;
        let hot = (has_hover && hot_link[li]) || (tag_on && both_lit);
        let a = if many { a } else { crate::anim::tween(&ctx, egui::Id::new(("cl", files[l.i].key.as_str(), files[l.j].key.as_str())), a) };
        let a = a * cloud::depth_fade(l.z, ext);
        let color = alpha(l.custom.unwrap_or(if l.cross { th.accent } else { th.muted }), a);
        let w = if hot { 2.6 } else if l.cross { 1.7 } else { 1.3 };
        painter.add(Shape::line(l.pts.clone(), Stroke::new(w, color)));
        if !many || hot {
            let e = l.pts[l.pts.len() - 1];
            let dir = (e - l.pts[l.pts.len() - 2]).normalized();
            let nrm = vec2(-dir.y, dir.x);
            painter.add(Shape::convex_polygon(vec![e + dir, e - dir * 8.0 + nrm * 3.6, e - dir * 8.0 - nrm * 3.6], color, Stroke::NONE));
        }
    }
    for &(i, _, a, b) in &ghosts {
        let fade = if has_hover && !hot_node[i] { 0.15 } else { 1.0 } * if d.lit[i] || !tag_on { 1.0 } else { 0.1 };
        painter.extend(Shape::dashed_line(&[a, b], Stroke::new(1.5, alpha(th.danger, fade)), 4.0, 3.0));
        painter.circle_stroke(b, 5.0, Stroke::new(1.5, alpha(th.danger, fade)));
    }

    // ---- points back to front; the category is the base color, tags add a moving sheen on top
    let time = ui.input(|i| i.time) as f32;
    let spin = cam_phase(&app.cam);
    let mut any_sheen = false;
    let use_gpu = !app.gl_points.failed();
    let mut balls: Vec<crate::gl_points::Ball> = Vec::new();
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|&a, &b| pts[a].z.total_cmp(&pts[b].z));
    for &i in &order {
        let c = pts[i].xy();
        let r = node_r(i);
        let is_dragged = dragged_rel.as_deref() == Some(files[i].rel.as_str());
        let state = (if has_hover && !hot_node[i] { 0.2 } else { 1.0 })
            * if d.visible[i] { 1.0 } else { 0.22 }
            * if d.lit[i] { 1.0 } else { 0.14 }
            * if is_dragged { 0.3 } else { 1.0 };
        let base = if has_file_colors { point_color(th, &d, &app.store, &files[i].key, d.cat_of[i]) } else { cat_color(th, &d, d.cat_of[i]) };
        let nid = egui::Id::new(("cn", files[i].key.as_str()));
        // the state (dimmed, hidden, dragged) glides; the depth fade follows the rotation directly
        let a = crate::anim::tween(&ctx, nid.with("a"), state) * cloud::depth_fade(pts[i].z, ext);
        let base = crate::anim::tween_color(&ctx, nid.with("c"), base);
        let selected = app.selected.as_deref() == Some(files[i].rel.as_str());
        if th.glow > 0.01 {
            let g = th.glow.min(2.0);
            painter.circle_filled(c, r * 2.4, alpha(base, 0.05 * g * a));
            painter.circle_filled(c, r * 1.7, alpha(base, 0.09 * g * a));
        }
        if tag_on && d.lit[i] {
            painter.circle_filled(c, r + 8.0, alpha(th.accent, 0.28));
        }
        if selected || hit == Hit::Node(i) || (tag_on && d.lit[i]) {
            painter.circle_stroke(c, r + 4.0, Stroke::new(2.0, if hit == Hit::Node(i) { Color32::WHITE } else { th.accent }));
        }
        let tags: Vec<Color32> = app.store.meta(&files[i].key).map(|m| m.tags.iter().take(5).map(|t| tag_color(&app.store, t)).collect()).unwrap_or_default();
        any_sheen |= !tags.is_empty() && d.visible[i];
        if use_gpu {
            let f = |c: Color32| [c.r() as f32 / 255.0, c.g() as f32 / 255.0, c.b() as f32 / 255.0];
            balls.push(crate::gl_points::Ball {
                x: c.x - rect.left(),
                y: c.y - rect.top(),
                radius: r,
                rgb: f(base),
                alpha: a,
                phase: spin + i as f32 * 0.37,
                tags: tags.iter().map(|&t| f(t)).collect(),
            });
        } else {
            draw_point(&painter, c, r, base, &tags, a, time, spin + i as f32 * 0.37, th);
        }
    }
    if use_gpu && !balls.is_empty() {
        let verts = Arc::new(crate::gl_points::build_vertices(&balls));
        let shared = app.gl_points.clone();
        let size = [rect.width(), rect.height()];
        let outline = { let o = th.cloud_bg; [o.r() as f32 / 255.0, o.g() as f32 / 255.0, o.b() as f32 / 255.0] };
        let look = [th.glow, th.shimmer, th.shimmer_speed];
        painter.add(egui::PaintCallback {
            rect,
            callback: Arc::new(eframe::egui_glow::CallbackFn::new(move |_info, p| {
                crate::gl_points::draw(&shared, p.gl(), &verts, size, time, outline, look);
            })),
        });
    }
    if any_sheen {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(33));
    }

    // ---- dragging: the thing follows the cursor
    if let (Some(drag), Some(pt)) = (app.cloud_drag.clone(), ptr) {
        let (label, rad) = match &drag {
            DragKind::Node(rel) => (app.index_of(rel).map(|i| files[i].name.clone()).unwrap_or_default(), 9.0),
            DragKind::Group(g) => (d.groups[*g].label.clone(), screen_r(*g).min(90.0)),
        };
        let ok = matches!(drop_state, Some(Ok(())));
        let col = if ok { th.accent } else { th.danger };
        if let DragKind::Node(rel) = &drag {
            if let Some(i) = app.index_of(rel) {
                draw_point(&painter, pt, rad, cat_color(th, &d, d.cat_of[i]), &[], 1.0, time, 0.0, th);
            }
        } else {
            painter.circle_stroke(pt, rad, Stroke::new(2.0, alpha(col, 0.9)));
            painter.circle_filled(pt, rad, alpha(col, 0.08));
        }
        let msg = match (&drop_state, drop_target) {
            (Some(Ok(())), Some(t)) => {
                format!("Release to move “{label}” into {}", d.groups[t].label)
            }
            (Some(Ok(())), None) => format!("Release to move “{label}” to the top level"),
            (Some(Err(why)), _) => format!("{label}: {why}"),
            _ => String::new(),
        };
        let g = painter.layout_no_wrap(msg, FontId::proportional(13.0), th.text);
        let r = Rect::from_min_size(pos2(pt.x + 16.0, pt.y + 12.0), g.size() + vec2(16.0, 8.0));
        painter.rect_filled(r, 8.0, if th.dark { rgb(0x1a2023) } else { rgb(0xffffff) });
        painter.rect_stroke(r, 8.0, Stroke::new(1.0, col), StrokeKind::Inside);
        painter.galley(r.min + vec2(8.0, 4.0), g, th.text);
        ui.ctx().request_repaint();
    }

    // info only appears once the pointer has rested on the same thing for a while
    let hover_ready = {
        let key = match hit {
            Hit::Node(i) => format!("n{}", files[i].key),
            Hit::Link(l) => format!("l{l}"),
            Hit::Group(g) => format!("g{g}"),
            Hit::Ghost(a, b) => format!("x{a}-{b}"),
            Hit::None => String::new(),
        };
        let hid = egui::Id::new("cloud-hover-since");
        let (prev, t0): (String, f64) = ui.ctx().data(|d| d.get_temp(hid)).unwrap_or_default();
        let t0 = if prev == key { t0 } else { now };
        ui.ctx().data_mut(|d| d.insert_temp(hid, (key, t0)));
        let ready = hit != Hit::None && now - t0 >= app.cfg.hover_delay as f64;
        if hit != Hit::None && !ready {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(120));
        }
        ready
    };
    // hover: the name above the point, its category above that, its tags in a ring around it; all the same size
    if let (true, Hit::Node(i)) = (hover_ready, hit) {
        let c = pts[i].xy();
        let r0 = node_r(i);
        let bg = if th.dark { rgb(0x1a2023) } else { rgb(0xffffff) };
        let pill = |pos: Pos2, anchor: Align2, text: &str, col: Color32, line: Color32| -> Rect {
            let g = painter.layout_no_wrap(text.to_string(), FontId::proportional(12.5), col);
            let size = vec2(g.size().x + 16.0, 24.0);
            let r = anchor.anchor_size(pos, size);
            painter.rect_filled(r, 12.0, bg);
            painter.rect_stroke(r, 12.0, Stroke::new(1.0, line), StrokeKind::Inside);
            painter.galley(pos2(r.left() + 8.0, r.center().y - g.size().y / 2.0), g, col);
            r
        };
        let name_r = pill(pos2(c.x, c.y - r0 - 10.0), Align2::CENTER_BOTTOM, &files[i].stem, th.text, th.line);
        let meta = app.store.meta(&files[i].key);
        if let Some(cat) = meta.and_then(|m| m.category.clone()) {
            let cc = cat_color(th, &d, d.cat_of[i]);
            pill(pos2(c.x, name_r.top() - 4.0), Align2::CENTER_BOTTOM, cat.rsplit('/').next().unwrap_or(&cat), cc, cc);
        }
        if let Some(m) = meta {
            let tags: Vec<&String> = m.tags.iter().collect();
            let shown = tags.len().min(8);
            let extra = tags.len() - shown;
            let count = shown + usize::from(extra > 0);
            for k in 0..count {
                // a ring from just right of the name round the bottom to just left of it
                let th_a = (-35.0 + 250.0 * (k as f32 + 0.5) / count as f32).to_radians();
                let dir = vec2(th_a.cos(), th_a.sin());
                let pos = c + dir * (r0 + 14.0);
                let anchor = if dir.x > 0.35 {
                    Align2::LEFT_CENTER
                } else if dir.x < -0.35 {
                    Align2::RIGHT_CENTER
                } else if dir.y > 0.0 {
                    Align2::CENTER_TOP
                } else {
                    Align2::CENTER_BOTTOM
                };
                if k < shown {
                    let col = tag_color(&app.store, tags[k]);
                    pill(pos, anchor, &format!("#{}", tags[k]), col, col);
                } else {
                    pill(pos, anchor, &format!("+{extra}"), th.muted, th.line);
                }
            }
        }
    }
    painter.text(
        pos2(rect.left() + 14.0, rect.bottom() - 12.0),
        Align2::LEFT_BOTTOM,
        "Left-drag rotates · right-drag pans · scroll zooms · hold left, then press right to move a file or cloud · right-click for actions",
        FontId::proportional(12.0),
        th.muted,
    );

    // buttons: how clouds are grouped, and the view reset
    {
        // right-aligned: the bar's width is measured on one frame and used on the next
        let wid = egui::Id::new("cloud-bar-width");
        let bw: f32 = ui.ctx().data(|d| d.get_temp(wid)).unwrap_or(420.0);
        let bar = Rect::from_min_max(pos2((rect.right() - 12.0 - bw - 2.0).max(rect.left() + 12.0), rect.top() + 10.0), pos2(rect.right() - 12.0, rect.top() + 52.0));
        let mut reset = false;
        let mut g = app.cfg.group_by;
        let mut changed = false;
        ui.scope_builder(egui::UiBuilder::new().max_rect(bar).layout(egui::Layout::left_to_right(egui::Align::Min)), |ui| {
            let fr = egui::Frame::new().fill(th.panel.gamma_multiply(0.92)).corner_radius(20).inner_margin(egui::Margin::symmetric(8, 4)).stroke(Stroke::new(1.0, th.line)).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Clouds by").size(12.0).color(th.muted));
                    changed = super::segmented(ui, th, &mut g, &[(crate::GroupBy::Folder, "Folders"), (crate::GroupBy::Category, "Categories")]);
                    ui.add_space(4.0);
                    reset = super::chip(ui, th, "Reset view", false, None).clicked();
                });
            });
            let w = fr.response.rect.width();
            ui.ctx().data_mut(|d| d.insert_temp(wid, w));
            if (w - bw).abs() > 1.0 {
                ui.ctx().request_repaint();
            }
        });
        if changed {
            app.cfg.group_by = g;
            app.dirty = true;
            app.save_config();
        }
        if reset {
            app.cam_anim = Some((app.cam.clone(), cloud::Camera::default(), ui.input(|i| i.time)));
        }
    }

    // clicks
    if resp.clicked() {
        if let Hit::Node(i) = hit {
            app.selected = Some(files[i].rel.clone());
            app.new_tag.clear();
        }
    }
    if resp.double_clicked() {
        if let Hit::Node(i) = hit {
            app.selected = Some(files[i].rel.clone());
            let ctx = ui.ctx().clone();
            app.open_selected(&ctx);
        }
    }

    // tooltip
    if hover_ready && !matches!(hit, Hit::Node(_)) && !resp.dragged() && !dragging {
        if let Some(pt) = ui.input(|i| i.pointer.hover_pos()) {
            let mut pos = pt + vec2(18.0, 18.0);
            if pos.x + 280.0 > rect.right() {
                pos.x = pt.x - 280.0;
            }
            if pos.y + 240.0 > rect.bottom() {
                pos.y = (pt.y - 240.0).max(rect.top() + 4.0);
            }
            let ctx = ui.ctx().clone();
            egui::Area::new(egui::Id::unique("cloud_tip")).order(egui::Order::Tooltip).fixed_pos(pos).interactable(false).show(&ctx, |ui| {
                Frame::popup(ui.style()).fill(if th.dark { rgb(0x1a2023) } else { rgb(0xffffff) }).show(ui, |ui| {
                    ui.set_width(250.0);
                    tooltip(ui, th, app, &d, &files, &graph, hit, &lines);
                });
            });
        }
    }

    // right-click menu (not on the frame a drag was dropped)
    if !app.drag_ended && !dragging {
        resp.context_menu(|ui| cloud_menu(app, ui, th));
    }
}

fn cam_phase(cam: &cloud::Camera) -> f32 {
    cam.rot[0][2].atan2(cam.rot[0][0]) + cam.rot[1][2] * 0.8
}

/// One file: category-colored ball; each tag adds a soft moving highlight and a sweeping arc of its
/// own color, drawn semi-transparent so the category color always shows through.
#[allow(clippy::too_many_arguments)]
fn draw_point(p: &egui::Painter, c: Pos2, r: f32, base: Color32, tags: &[Color32], a: f32, time: f32, phase: f32, th: &Theme) {
    p.circle_filled(c, r, alpha(base, a));
    p.circle_stroke(c, r, Stroke::new(1.6, alpha(th.cloud_bg, a)));
    let k = tags.len();
    for (t, &tc) in tags.iter().enumerate() {
        let ang = time * 0.9 + phase + t as f32 * std::f32::consts::TAU / k.max(1) as f32;
        // soft glint inside the ball
        let glint = c + vec2(ang.cos(), ang.sin()) * r * 0.42;
        p.circle_filled(glint, r * 0.36, alpha(tc, 0.34 * a));
        // sweeping arc on the rim
        let steps = 7;
        let arc: Vec<Pos2> = (0..=steps)
            .map(|s| {
                let u = ang - 0.6 + 1.2 * s as f32 / steps as f32;
                c + vec2(u.cos(), u.sin()) * (r * 0.8)
            })
            .collect();
        p.add(Shape::line(arc, Stroke::new((r * 0.26).max(1.2), alpha(tc, 0.6 * a))));
    }
    // fixed specular dot (keeps the ball looking round)
    p.circle_filled(c - vec2(r * 0.3, r * 0.3), r * 0.26, alpha(Color32::WHITE, 0.3 * a));
}

// ---------------------------------------------------------------------------------------------
// Right-click menu
// ---------------------------------------------------------------------------------------------

fn cloud_menu(app: &mut App, ui: &mut Ui, th: &Theme) {
    let Some(target) = app.cloud_menu.clone() else { return };
    let d = app.derived.clone();
    match target {
        CloudTarget::Node(rel) => {
            let Some(i) = app.index_of(&rel) else { return };
            let _ = i;
            super::item_menu(app, ui, th, &rel);
        }
        CloudTarget::Link(a, b) => {
            let (Some(i), Some(j)) = (app.index_of(&a), app.index_of(&b)) else { return };
            let (fa, fb) = (app.files[i].clone(), app.files[j].clone());
            ui.label(RichText::new(format!("{} → {}", fa.stem, fb.stem)).strong());
            ui.separator();
            let key = ColorTarget::Link(fa.key.clone(), fb.key.clone());
            if ui.button("Change link color…").clicked() {
                open_color(app, th, key.clone());
                ui.close();
            }
            if app.store.color(&key.key()).is_some() && ui.button("Reset link color").clicked() {
                app.checkpoint("reset link color", &[]);
                app.store.set_color(&key.key(), None);
                app.mark_store_changed();
                ui.close();
            }
            let target = model::link_text_for(&fb, &app.files);
            let block = app.block_links(i);
            if let Some(written) = block.iter().find(|l| model::norm_link(l) == model::norm_link(&target)).cloned() {
                if ui.button("Remove this link from the file").clicked() {
                    app.remove_link(i, &written);
                    ui.close();
                }
            } else {
                ui.label(RichText::new("This link is written in the text of the file, so it can only be removed there.").small().weak());
            }
        }
        CloudTarget::Group(g) => {
            let Some(grp) = d.groups.get(g).cloned() else { return };
            ui.label(RichText::new(&grp.label).strong());
            ui.separator();
            match app.cfg.group_by {
                GroupBy::Folder => {
                    if ui.button("New file here…").clicked() {
                        open_new_file(app, Some(grp.path.clone()));
                        ui.close();
                    }
                    if ui.button("New folder here…").clicked() {
                        app.dialog = Some(Dialog::NewFolder { name: String::new(), parent: grp.path.clone(), error: String::new() });
                        ui.close();
                    }
                    if !app.mounts.is_base(&grp.path) && ui.button("Rename…").clicked() {
                        let name = grp.path.rsplit('/').next().unwrap_or(&grp.path).to_string();
                        app.dialog = Some(Dialog::Rename { kind: crate::RenameKind::Folder, target: grp.path.clone(), name, error: String::new() });
                        ui.close();
                    }
                    if ui.button("Change cloud color…").clicked() {
                        open_color(app, th, ColorTarget::Folder(grp.path.clone()));
                        ui.close();
                    }
                    if app.store.color(&format!("folder:{}", grp.path)).is_some() && ui.button("Reset cloud color").clicked() {
                        app.checkpoint("reset cloud color", &[]);
                        app.store.set_color(&format!("folder:{}", grp.path), None);
                        app.mark_store_changed();
                        ui.close();
                    }
                }
                GroupBy::Category => {
                    let cat = if grp.path.is_empty() { None } else { Some(grp.path.clone()) };
                    if ui.button("New file here…").clicked() {
                        let folder = super::default_folder(app);
                        app.dialog = Some(Dialog::NewFile { name: String::new(), folder, category: cat.clone(), error: String::new() });
                        ui.close();
                    }
                    if let Some(c) = &cat {
                        if ui.button("New sub-category…").clicked() {
                            app.dialog = Some(Dialog::NewCategory { parent: c.clone(), name: String::new(), error: String::new() });
                            ui.close();
                        }
                        if ui.button("Rename…").clicked() {
                            let name = c.rsplit('/').next().unwrap_or(c).to_string();
                            app.dialog = Some(Dialog::Rename { kind: crate::RenameKind::Category, target: c.clone(), name, error: String::new() });
                            ui.close();
                        }
                        if ui.button("Change category color…").clicked() {
                            open_color(app, th, ColorTarget::Category(c.clone()));
                            ui.close();
                        }
                        if app.store.color(&format!("cat:{c}")).is_some() && ui.button("Reset category color").clicked() {
                            app.checkpoint("reset category color", &[]);
                            app.store.set_color(&format!("cat:{c}"), None);
                            app.mark_store_changed();
                            ui.close();
                        }
                    } else if ui.button("New category…").clicked() {
                        app.dialog = Some(Dialog::NewCategory { parent: String::new(), name: String::new(), error: String::new() });
                        ui.close();
                    }
                }
            }
        }
        CloudTarget::Space => {
            if ui.button("New file…").clicked() {
                open_new_file(app, None);
                ui.close();
            }
            if app.cfg.group_by == GroupBy::Category && ui.button("New category…").clicked() {
                app.dialog = Some(Dialog::NewCategory { parent: String::new(), name: String::new(), error: String::new() });
                ui.close();
            }
            if ui.button("Reset view").clicked() {
                app.cam_anim = Some((app.cam.clone(), cloud::Camera::default(), ui.input(|i| i.time)));
                ui.close();
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Hover details
// ---------------------------------------------------------------------------------------------

fn kv(ui: &mut Ui, th: &Theme, k: &str, v: &str) {
    ui.horizontal_top(|ui| {
        ui.label(RichText::new(k).monospace().size(11.5).color(th.muted));
        ui.with_layout(Layout::right_to_left(Align::TOP), |ui| {
            ui.label(RichText::new(v).monospace().size(11.5));
        });
    });
}

fn title_row(ui: &mut Ui, color: Color32, title: &str, sub: &str, th: &Theme) {
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(12.0, 12.0), Sense::hover());
        ui.painter().circle_filled(r.center(), 5.0, color);
        ui.label(RichText::new(title).size(14.5).strong());
    });
    ui.label(RichText::new(sub).size(12.0).color(th.muted));
}

#[allow(clippy::too_many_arguments)]
fn tooltip(ui: &mut Ui, th: &Theme, app: &App, d: &Derived, files: &[Arc<FileRec>], graph: &Graph, hit: Hit, lines: &[LinkLine]) {
    ui.spacing_mut().item_spacing.y = 4.0;
    let group_name = |g: usize| if d.groups[g].path.is_empty() { d.groups[g].label.clone() } else { d.groups[g].path.clone() };
    match hit {
        Hit::Node(i) => {
            let f = &files[i];
            let meta = app.store.meta(&f.key);
            let cat = meta.and_then(|m| m.category.clone());
            title_row(
                ui,
                point_color(th, d, &app.store, &f.key, d.cat_of[i]),
                &f.name,
                &format!("{} · {}", cat.as_deref().unwrap_or("No category"), if f.folder.is_empty() { "(root)" } else { &f.folder }),
                th,
            );
            let tags = meta.map(|m| m.tags.iter().map(|t| format!("#{t}")).collect::<Vec<_>>().join(" ")).unwrap_or_default();
            kv(ui, th, "Tags", if tags.is_empty() { "none" } else { &tags });
            kv(ui, th, "Size", &human_size(f.size));
            kv(ui, th, "Edited", &human_ago(d.now, f.mtime));
            kv(ui, th, "Created", &super::list::date_str(f.created));
            let mut to: Vec<String> = graph.out[i].iter().map(|&j| files[j].stem.clone()).collect();
            to.extend(graph.broken[i].iter().map(|b| format!("{b} (missing)")));
            kv(ui, th, "Links to", &if to.is_empty() { "none".to_string() } else { to.join(", ") });
            let from: Vec<String> = graph.inn[i].iter().map(|&j| files[j].stem.clone()).collect();
            kv(ui, th, "Linked from", &if from.is_empty() { "none".to_string() } else { from.join(", ") });
            let cross = graph.out[i].iter().filter(|&&j| d.group_of[j] != d.group_of[i]).count()
                + graph.inn[i].iter().filter(|&&j| d.group_of[j] != d.group_of[i]).count();
            kv(ui, th, "Across clouds", &cross.to_string());
        }
        Hit::Link(li) => {
            let l = &lines[li];
            let (a, b) = (&files[l.i], &files[l.j]);
            let sub = if l.cross {
                format!("Crosses clouds: {} → {}", d.groups[d.group_of[l.i]].label, d.groups[d.group_of[l.j]].label)
            } else {
                format!("Inside the {} cloud", d.groups[d.group_of[l.i]].label)
            };
            title_row(ui, l.custom.unwrap_or(if l.cross { th.accent } else { th.muted }), &format!("{} → {}", a.stem, b.stem), &sub, th);
            kv(ui, th, "Written in", &a.name);
            kv(ui, th, "Written as", &format!("[[{}]]", b.stem));
            kv(ui, th, "Points to", &b.name);
            kv(ui, th, "Target edited", &human_ago(d.now, b.mtime));
        }
        Hit::Group(g) => {
            let mem: Vec<usize> = (0..files.len()).filter(|&i| inside(d, d.group_of[i], g)).collect();
            let own = mem.iter().filter(|&&i| d.group_of[i] == g).count();
            let (mut inside_n, mut leaving, mut arriving, mut broken) = (0, 0, 0, 0);
            for &i in &mem {
                broken += graph.broken[i].len();
                for &j in &graph.out[i] {
                    if inside(d, d.group_of[j], g) {
                        inside_n += 1;
                    } else {
                        leaving += 1;
                    }
                }
                for &j in &graph.inn[i] {
                    if !inside(d, d.group_of[j], g) {
                        arriving += 1;
                    }
                }
            }
            let subs = d.groups.iter().filter(|x| x.parent == Some(g)).count();
            title_row(ui, th.muted, &group_name(g), if app.cfg.group_by == GroupBy::Folder { "Folder cloud" } else { "Category cloud" }, th);
            kv(ui, th, "Files", &if subs > 0 { format!("{} ({} directly)", mem.len(), own) } else { mem.len().to_string() });
            if subs > 0 {
                kv(ui, th, "Sub-clouds", &subs.to_string());
            }
            kv(ui, th, "Total size", &human_size(mem.iter().map(|&i| files[i].size).sum()));
            kv(ui, th, "Last edit", &human_ago(d.now, mem.iter().map(|&i| files[i].mtime).max().unwrap_or(0)));
            kv(ui, th, "Links inside", &inside_n.to_string());
            kv(ui, th, "Leaving", &leaving.to_string());
            kv(ui, th, "Arriving", &arriving.to_string());
            kv(ui, th, "Broken", &broken.to_string());
            if !d.groups[g].fixed {
                ui.label(RichText::new("Hold left, then press right to move it").small().weak());
            }
        }
        Hit::Ghost(i, k) => {
            let b = graph.broken[i].get(k).cloned().unwrap_or_default();
            title_row(ui, th.danger, &b, "File does not exist", th);
            kv(ui, th, "Linked from", &files[i].name);
            kv(ui, th, "Written as", &format!("[[{b}]]"));
            kv(ui, th, "Fix", "create the file or edit the link");
        }
        Hit::None => {}
    }
}
