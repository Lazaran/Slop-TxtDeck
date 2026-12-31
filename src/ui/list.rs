//! List view: connected folders as a collapsible tree, every file one line.

use super::CtxMenu;
use super::{cat_color, chip_text_color, human_size, Theme};
use crate::anim::{ease, tween};
use crate::App;
use eframe::egui::{self, pos2, vec2, Align2, FontId, Rect, RichText, Sense, Stroke, Ui};
use std::collections::{BTreeMap, HashMap};

#[derive(Clone)]
pub enum Row {
    Folder { path: String, name: String, depth: usize, count: usize, open: bool },
    File { idx: usize, depth: usize },
}

/// Days since 1970-01-01 -> (year, month, day) (UTC).
pub fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

pub fn date_str(secs: i64) -> String {
    let (y, m, d) = civil(secs.div_euclid(86_400));
    format!("{y:04}-{m:02}-{d:02}")
}

fn build_rows(app: &App) -> Vec<Row> {
    let d = &app.derived;
    let files = &app.files;
    let filtering = !app.filters.search.trim().is_empty() || !app.filters.categories.is_empty();
    // visible files per folder
    let mut per_folder: HashMap<&str, Vec<usize>> = HashMap::new();
    for (i, f) in files.iter().enumerate() {
        if d.visible_no_folder[i] {
            per_folder.entry(f.folder.as_str()).or_default().push(i);
        }
    }
    // child folders of each folder
    let mut kids: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut counts: HashMap<&str, usize> = HashMap::new();
    for (p, n) in &d.folders {
        counts.insert(p.as_str(), *n);
        if app.mounts.is_base(p) {
            continue;
        }
        let parent = p.rsplit_once('/').map(|(a, _)| a.to_string()).unwrap_or_default();
        kids.entry(parent).or_default().push(p.clone());
    }
    for v in kids.values_mut() {
        v.sort_by_key(|p| p.to_lowercase());
    }
    // does this folder (or anything inside it) hold a visible file?
    fn has_visible(p: &str, kids: &BTreeMap<String, Vec<String>>, per: &HashMap<&str, Vec<usize>>) -> bool {
        per.contains_key(p) || kids.get(p).is_some_and(|k| k.iter().any(|c| has_visible(c, kids, per)))
    }
    let mut rows = Vec::new();
    fn walk(
        path: &str,
        name: String,
        depth: usize,
        app: &App,
        kids: &BTreeMap<String, Vec<String>>,
        per: &HashMap<&str, Vec<usize>>,
        counts: &HashMap<&str, usize>,
        filtering: bool,
        rows: &mut Vec<Row>,
    ) {
        if filtering && !has_visible(path, kids, per) {
            return;
        }
        let open = !app.list_collapsed.contains(path);
        let count = if path.is_empty() { app.files.len() } else { counts.get(path).copied().unwrap_or(0) };
        rows.push(Row::Folder { path: path.to_string(), name, depth, count, open });
        if !open {
            return;
        }
        if let Some(k) = kids.get(path) {
            let mut k = k.clone();
            if app.list_sort.0 == 0 && !app.list_sort.1 {
                k.reverse();
            }
            for c in &k {
                let nm = c.rsplit('/').next().unwrap_or(c).to_string();
                walk(c, nm, depth + 1, app, kids, per, counts, filtering, rows);
            }
        }
        if let Some(fs) = per.get(path) {
            let mut fs = fs.clone();
            let (col, asc) = app.list_sort;
            let cat = |i: usize| app.store.meta(&app.files[i].key).and_then(|m| m.category.clone()).unwrap_or_default().to_lowercase();
            let tags = |i: usize| app.store.meta(&app.files[i].key).map(|m| m.tags.iter().cloned().collect::<Vec<_>>().join(" ")).unwrap_or_default();
            let links = |i: usize| app.graph.out[i].len() + app.graph.inn[i].len();
            fs.sort_by(|&a, &b| {
                let (fa, fb) = (&app.files[a], &app.files[b]);
                let by_name = fa.name.to_lowercase().cmp(&fb.name.to_lowercase());
                let o = match col {
                    1 => cat(a).cmp(&cat(b)),
                    2 => tags(a).cmp(&tags(b)),
                    3 => links(a).cmp(&links(b)),
                    4 => fa.created.cmp(&fb.created),
                    _ => by_name,
                };
                let o = if asc { o } else { o.reverse() };
                o.then(by_name)
            });
            for i in fs {
                rows.push(Row::File { idx: i, depth: depth + 1 });
            }
        }
    }
    for m in &app.mounts.0 {
        let (path, name) = if m.primary {
            let n = m.path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| m.path.to_string_lossy().to_string());
            (String::new(), format!("{n}  (main)"))
        } else {
            (m.label.clone(), m.label.clone())
        };
        walk(&path, name, 0, app, &kids, &per_folder, &counts, filtering, &mut rows);
    }
    rows
}

/// A folder opening or closing: its rows grow or shrink (and fade) along the animation curve.
pub struct ListAnim {
    pub path: String,
    pub opening: bool,
    pub start: f64,
    /// The rows that were inside the folder when it closed (they no longer exist in the tree).
    pub ghost: Vec<Row>,
}

fn row_depth(r: &Row) -> usize {
    match r {
        Row::Folder { depth, .. } | Row::File { depth, .. } => *depth,
    }
}

pub fn list_view(app: &mut App, ui: &mut Ui, th: &Theme) {
    let mut rows = build_rows(app);
    let ctx = ui.ctx().clone();
    let now = ctx.input(|i| i.time);
    let w = ui.available_width() - 14.0;
    let row_h = 30.0;
    // columns: name | category | tags | links | created
    let c_created = 100.0;
    let c_links = 74.0;
    let c_cat = (w * 0.17).clamp(110.0, 200.0);
    let c_tags = (w * 0.27).clamp(120.0, 340.0);
    let c_name = (w - c_created - c_links - c_cat - c_tags).max(160.0);

    // header
    let (hr, _) = ui.allocate_exact_size(vec2(w, 26.0), Sense::hover());
    let hp = ui.painter().clone();
    let mut x = hr.left() + 12.0;
    for (n, (label, cw)) in [("NAME", c_name), ("CATEGORY", c_cat), ("TAGS", c_tags), ("LINKS", c_links), ("CREATED", c_created)].into_iter().enumerate() {
        let cell = Rect::from_min_size(pos2(x - 6.0, hr.top()), vec2(cw, hr.height()));
        let r = ui.interact(cell, egui::Id::new(("list-head", n)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        let on = app.list_sort.0 as usize == n;
        let col = if on { th.text } else if r.hovered() { th.text.gamma_multiply(0.8) } else { th.muted };
        let g = hp.layout_no_wrap(label.to_string(), FontId::proportional(11.0), col);
        let gw = g.size().x;
        hp.galley(pos2(x, hr.center().y - g.size().y / 2.0), g, col);
        if on {
            // a small painted arrow: up = A→Z, down = Z→A
            let c = pos2(x + gw + 10.0, hr.center().y);
            let d = if app.list_sort.1 { -3.0 } else { 3.0 };
            hp.add(egui::Shape::convex_polygon(vec![pos2(c.x - 4.0, c.y - d), pos2(c.x + 4.0, c.y - d), pos2(c.x, c.y + d)], th.accent, Stroke::NONE));
        }
        if r.clicked() {
            app.list_sort = if on { (n as u8, !app.list_sort.1) } else { (n as u8, n != 4 && n != 3) };
        }
        x += cw;
    }
    let hp = &hp;
    hp.line_segment([pos2(hr.left(), hr.bottom()), pos2(hr.right(), hr.bottom())], Stroke::new(1.0, th.line));

    if rows.is_empty() {
        ui.add_space(30.0);
        ui.vertical_centered(|ui| ui.label(RichText::new("No files match.").color(th.muted)));
        return;
    }

    // ---- folder open/close animation: which rows are growing or shrinking, and by how much
    let mut scale: Vec<f32> = vec![1.0; rows.len()];
    if let Some(an) = &app.list_anim {
        let dur = (app.cfg.interp.duration_ms as f64 / 1000.0 * 0.7).max(0.15);
        let t = ((now - an.start) / dur) as f32;
        if t >= 1.0 {
            app.list_anim = None;
        } else if let Some(fi) = rows.iter().position(|r| matches!(r, Row::Folder { path, .. } if *path == an.path)) {
            let k = ease(app.cfg.interp.curve, t).clamp(0.0, 1.0);
            let k = if an.opening { k } else { 1.0 - k };
            let fd = row_depth(&rows[fi]);
            let mut end = fi + 1;
            if an.opening {
                while end < rows.len() && row_depth(&rows[end]) > fd {
                    end += 1;
                }
            } else {
                for (n, g) in an.ghost.iter().enumerate() {
                    rows.insert(fi + 1 + n, g.clone());
                    scale.insert(fi + 1 + n, 1.0);
                }
                end = fi + 1 + an.ghost.len();
            }
            for sc in scale.iter_mut().take(end).skip(fi + 1) {
                *sc = k;
            }
            ctx.request_repaint();
        } else {
            app.list_anim = None;
        }
    }
    let mut offsets: Vec<f32> = Vec::with_capacity(rows.len() + 1);
    let mut acc = 0.0;
    for sc in &scale {
        offsets.push(acc);
        acc += row_h * sc;
    }
    offsets.push(acc);
    let total = acc;

    let d = app.derived.clone();
    let files = app.files.clone();
    let graph = app.graph.clone();
    let mut toggle: Option<String> = None;
    let mut select: Option<(String, bool, bool, bool)> = None;
    let visible: Vec<String> = rows.iter().filter_map(|r| if let Row::File { idx, .. } = r { Some(files[*idx].rel.clone()) } else { None }).collect();
    let mut open_it = false;
    egui::ScrollArea::vertical().auto_shrink(false).show_viewport(ui, |ui, viewport| {
        let (full, _) = ui.allocate_exact_size(vec2(w, total.max(1.0)), Sense::hover());
        let origin = full.min;
        let first = offsets.partition_point(|&o| o + 0.001 < viewport.top()).saturating_sub(1).min(rows.len().saturating_sub(1));
        let mut tag_hits: Vec<(Rect, String, egui::Id)> = Vec::new();
        let mut row_rects: Vec<(Rect, bool, String)> = Vec::new();
        let carrying = app.list_drag.is_some();
        let mut r = first;
        while r < rows.len() && offsets[r] <= viewport.bottom() {
            let sc = scale[r];
            let h = row_h * sc;
            if h < 0.5 {
                r += 1;
                continue;
            }
            let vis = Rect::from_min_size(pos2(origin.x, origin.y + offsets[r]), vec2(w, h));
            // content is laid out at full height and wiped by the shrinking row
            let rect = Rect::from_min_size(pos2(vis.left(), vis.top() - (1.0 - sc) * row_h * 0.5), vec2(w, row_h));
            let key = match &rows[r] {
                Row::Folder { path, .. } => format!("F{path}"),
                Row::File { idx, .. } => format!("f{}", files[*idx].key),
            };
            let id = egui::Id::new(("list-row", key.as_str()));
            let resp = ui.interact(vis, id, if sc > 0.95 { Sense::click() } else { Sense::hover() });
            if sc > 0.95 {
                match &rows[r] {
                    Row::Folder { path, .. } => row_rects.push((vis, true, path.clone())),
                    Row::File { idx, .. } => row_rects.push((vis, false, files[*idx].rel.clone())),
                }
            }
            let mut p = ui.painter_at(vis.intersect(ui.clip_rect()));
            p.set_opacity(sc.clamp(0.0, 1.0));
            let hv = tween(&ctx, id.with("hover"), resp.hovered() as i32 as f32);
            match &rows[r] {
                Row::Folder { path, name, depth, count, open } => {
                    let sel = app.sel_folder.as_deref() == Some(path.as_str());
                    let sv = tween(&ctx, id.with("sel"), sel as i32 as f32);
                    let bg = rect.shrink2(vec2(0.0, 1.0));
                    p.rect_filled(bg, 6.0, super::alpha(th.muted, 0.1 * hv));
                    p.rect_filled(bg, 6.0, super::alpha(th.accent, 0.12 * sv));
                    let open_k = tween(&ctx, id.with("arrow"), *open as i32 as f32);
                    paint_folder(&p, rect, th, name, *depth, *count, open_k);
                    if resp.clicked() {
                        if on_arrow(rect, *depth, resp.interact_pointer_pos()) {
                            toggle = Some(path.clone());
                        } else {
                            app.sel_folder = Some(path.clone());
                        }
                    }
                    let path = path.clone();
                    if !carrying {
                        resp.ctx_menu(|ui| super::folder_menu(app, ui, &path));
                    }
                }
                Row::File { idx, depth } => {
                    let f = &files[*idx];
                    let selected = app.list_sel.contains(&f.rel) || (app.list_sel.is_empty() && app.selected.as_deref() == Some(f.rel.as_str()));
                    let sv = tween(&ctx, id.with("sel"), selected as i32 as f32);
                    let bg = rect.shrink2(vec2(0.0, 1.0));
                    p.rect_filled(bg, 6.0, super::alpha(th.muted, 0.1 * hv));
                    p.rect_filled(bg, 6.0, super::alpha(th.accent, 0.17 * sv));
                    let lit = d.lit[*idx];
                    let fade = tween(&ctx, id.with("fade"), if !app.filters.tags.is_empty() && !lit { 0.3 } else { 1.0 });
                    let meta = app.store.meta(&f.key);
                    let x0 = rect.left() + 12.0 + *depth as f32 * 20.0 + 14.0;
                    let g = p.layout_no_wrap(f.stem.clone(), FontId::proportional(14.0), th.text.gamma_multiply(fade));
                    let gw = g.size().x;
                    let max_name = (rect.left() + 12.0 + c_name - x0 - 8.0).max(40.0);
                    if gw <= max_name {
                        p.galley(pos2(x0, rect.center().y - g.size().y / 2.0), g, th.text);
                    } else {
                        let mut job = egui::text::LayoutJob::simple(f.stem.clone(), FontId::proportional(14.0), th.text.gamma_multiply(fade), max_name);
                        job.wrap.max_rows = 1;
                        job.wrap.break_anywhere = true;
                        job.wrap.overflow_character = Some('…');
                        let g = p.layout_job(job);
                        p.galley(pos2(x0, rect.center().y - g.size().y / 2.0), g, th.text);
                    }
                    let mut x = rect.left() + 12.0 + c_name;
                    if let Some(c) = meta.and_then(|m| m.category.as_ref()) {
                        let ci = d.cats.iter().position(|s| s == c);
                        let col = cat_color(th, &d, ci).gamma_multiply(fade);
                        p.circle_filled(pos2(x + 5.0, rect.center().y), 4.5, col);
                        let mut job = egui::text::LayoutJob::simple(c.clone(), FontId::proportional(13.0), col, c_cat - 24.0);
                        job.wrap.max_rows = 1;
                        job.wrap.break_anywhere = true;
                        job.wrap.overflow_character = Some('…');
                        let g = p.layout_job(job);
                        p.galley(pos2(x + 16.0, rect.center().y - g.size().y / 2.0), g, col);
                    }
                    x += c_cat;
                    if let Some(m) = meta {
                        let mut tx = x;
                        for t in &m.tags {
                            let tc = super::tag_color(&app.store, t);
                            let g = p.layout_no_wrap(format!("#{t}"), FontId::proportional(12.5), tc.gamma_multiply(fade));
                            if tx + g.size().x > x + c_tags - 12.0 {
                                p.text(pos2(tx, rect.center().y), Align2::LEFT_CENTER, "…", FontId::proportional(12.5), th.muted.gamma_multiply(fade));
                                break;
                            }
                            let w = g.size().x;
                            let gy = rect.center().y - g.size().y / 2.0;
                            let hit = Rect::from_min_size(pos2(tx - 2.0, gy), vec2(w + 4.0, g.size().y)).intersect(vis);
                            if hit.is_positive() && sc > 0.95 {
                                tag_hits.push((hit, t.clone(), id.with(("tag", t.as_str()))));
                            }
                            p.galley(pos2(tx, gy), g, tc);
                            tx += w + 9.0;
                        }
                    }
                    x += c_tags;
                    {
                        let (o, n_in, br) = (graph.out[*idx].len(), graph.inn[*idx].len(), graph.broken[*idx].len());
                        let txt = if o + n_in + br == 0 { "–".to_string() } else { format!("→{o}  ←{n_in}") };
                        let col = if br > 0 { th.danger } else { th.muted };
                        p.text(pos2(x, rect.center().y), Align2::LEFT_CENTER, txt, FontId::monospace(12.0), col.gamma_multiply(fade));
                    }
                    x += c_links;
                    p.text(pos2(x, rect.center().y), Align2::LEFT_CENTER, date_str(f.created), FontId::monospace(12.0), th.muted.gamma_multiply(fade));
                    if resp.clicked() || resp.double_clicked() {
                        let m = ctx.input(|i| i.modifiers);
                        select = Some((f.rel.clone(), resp.double_clicked(), m.command || m.ctrl, m.shift));
                    }
                    let rel = f.rel.clone();
                    if resp.secondary_clicked() && !app.list_sel.contains(&rel) {
                        app.list_sel.clear();
                        app.list_sel.insert(rel.clone());
                        app.list_anchor = Some(rel.clone());
                    }
                    if !carrying {
                        resp.clone().ctx_menu(|ui| {
                            if app.list_sel.len() > 1 && app.list_sel.contains(&rel) {
                                let mut rels: Vec<String> = visible.iter().filter(|v| app.list_sel.contains(*v)).cloned().collect();
                                rels.dedup();
                                super::item_menu::batch_menu(app, ui, th, &rels);
                            } else {
                                super::item_menu(app, ui, th, &rel);
                            }
                        });
                    }
                    let names = |v: &[usize]| if v.is_empty() { "none".to_string() } else { v.iter().take(8).map(|&j| files[j].stem.clone()).collect::<Vec<_>>().join(", ") };
                    resp.on_hover_text(format!("{}  ·  {}\nLinks to: {}\nLinked from: {}", f.rel, human_size(f.size), names(&graph.out[*idx]), names(&graph.inn[*idx])));
                }
            }
            r += 1;
        }

        for (hit, t, hid) in tag_hits {
            let tr = ui.interact(hit, hid, Sense::click());
            if tr.clicked() {
                app.filters.toggle_tag(&t);
                app.dirty = true;
            }
            tr.on_hover_cursor(egui::CursorIcon::PointingHand).ctx_menu(|ui| super::tag_menu(app, ui, th, &t));
        }

        // hold the left button on a file or folder, then press the right one too: carry it onto a folder row
        {
            let (p_down, s_down, p_pressed, s_pressed, ptr) =
                ui.input(|i| (i.pointer.primary_down(), i.pointer.secondary_down(), i.pointer.primary_pressed(), i.pointer.secondary_pressed(), i.pointer.latest_pos()));
            let under = ptr.and_then(|pt| row_rects.iter().find(|(r, _, _)| r.contains(pt)).cloned());
            if p_pressed {
                app.list_press = under.as_ref().map(|(_, folder, path)| (*folder, path.clone()));
            }
            if app.list_drag.is_none() && p_down && s_pressed && under.is_some() {
                app.list_drag = app.list_press.clone();
            }
            if let Some((is_folder, what)) = app.list_drag.clone() {
                let target = under.as_ref().filter(|(_, f, _)| *f).map(|(r, _, t)| (*r, t.clone()));
                let verdict: Result<(), String> = match &target {
                    None => Err("Drop it on a folder row".into()),
                    Some((_, t)) if is_folder && (t == &what || t.starts_with(&format!("{what}/"))) => Err("A folder cannot go inside itself".into()),
                    Some(_) => Ok(()),
                };
                let tint = if verdict.is_ok() { th.accent } else { th.danger };
                if let Some((r, _)) = &target {
                    ui.painter().rect_stroke(r.shrink2(vec2(0.0, 1.0)), 6.0, Stroke::new(2.0, tint), egui::StrokeKind::Inside);
                }
                if let Some(pt) = ptr {
                    let name = what.rsplit('/').next().unwrap_or(&what).trim_end_matches(".txt").to_string();
                    let many = !is_folder && app.list_sel.len() > 1 && app.list_sel.contains(&what);
                    let label = match &verdict {
                        Ok(()) if many => format!("Move {} files", app.list_sel.len()),
                        Ok(()) => format!("Move {name}"),
                        Err(why) => why.clone(),
                    };
                    let g = ui.painter().layout_no_wrap(label, FontId::proportional(13.0), tint);
                    let br = Rect::from_min_size(pt + vec2(14.0, 14.0), g.size() + vec2(16.0, 8.0));
                    ui.painter().rect_filled(br, 8.0, th.panel);
                    ui.painter().rect_stroke(br, 8.0, Stroke::new(1.0, tint), egui::StrokeKind::Inside);
                    ui.painter().galley(br.min + vec2(8.0, 4.0), g, tint);
                }
                ui.ctx().request_repaint();
                if !(p_down && s_down) {
                    if let (Ok(()), Some((_, t))) = (&verdict, &target) {
                        if is_folder {
                            app.move_cloud_as(&what, t, crate::GroupBy::Folder);
                        } else if app.list_sel.len() > 1 && app.list_sel.contains(&what) {
                            let rels: Vec<String> = visible.iter().filter(|v| app.list_sel.contains(*v)).cloned().collect();
                            app.move_files_as(&rels, t, crate::GroupBy::Folder);
                        } else {
                            app.move_file_as(&what, t, crate::GroupBy::Folder);
                        }
                    } else if let Err(why) = &verdict {
                        app.status = why.clone();
                    }
                    app.list_drag = None;
                }
            }
        }

        // folders whose contents are scrolling past stay pinned at the top, stacked like an outline
        let mut stack: Vec<usize> = Vec::new();
        for (k, row) in rows.iter().enumerate().take(first) {
            if let Row::Folder { depth, .. } = row {
                while stack.last().is_some_and(|&j| row_depth(&rows[j]) >= *depth) {
                    stack.pop();
                }
                stack.push(k);
            }
        }
        let fd = rows.get(first).map(row_depth).unwrap_or(0);
        stack.retain(|&j| row_depth(&rows[j]) < fd);
        let skip = stack.len().saturating_sub(4);
        let top = origin.y + viewport.top();
        for (n, &j) in stack.iter().skip(skip).enumerate() {
            if let Row::Folder { path, name, depth, count, open } = &rows[j] {
                let rect = Rect::from_min_size(pos2(origin.x, top + n as f32 * row_h), vec2(w, row_h));
                let resp = ui.interact(rect, egui::Id::new(("sticky", path.as_str())), Sense::click());
                let p = ui.painter_at(rect.intersect(ui.clip_rect()));
                p.rect_filled(rect, 0.0, th.bg);
                p.rect_filled(rect, 0.0, super::alpha(th.panel, 0.9));
                let hv = tween(&ctx, egui::Id::new(("sticky-h", path.as_str())), resp.hovered() as i32 as f32);
                p.rect_filled(rect.shrink2(vec2(0.0, 1.0)), 6.0, super::alpha(th.muted, 0.1 * hv));
                paint_folder(&p, rect, th, name, *depth, *count, *open as i32 as f32);
                p.line_segment([pos2(rect.left(), rect.bottom()), pos2(rect.right(), rect.bottom())], Stroke::new(1.0, th.line));
                if resp.clicked() {
                    if on_arrow(rect, *depth, resp.interact_pointer_pos()) {
                        toggle = Some(path.clone());
                    } else {
                        app.sel_folder = Some(path.clone());
                    }
                }
                let path = path.clone();
                resp.ctx_menu(|ui| super::folder_menu(app, ui, &path));
            }
        }
    });
    if let Some(path) = toggle {
        let was_open = !app.list_collapsed.contains(&path);
        if was_open {
            // remember the rows that are about to disappear so they can shrink away
            let ghost = rows
                .iter()
                .position(|r| matches!(r, Row::Folder { path: p, .. } if *p == path))
                .map(|fi| {
                    let fd = row_depth(&rows[fi]);
                    rows.iter().skip(fi + 1).take_while(|r| row_depth(r) > fd).cloned().collect::<Vec<_>>()
                })
                .unwrap_or_default();
            app.list_collapsed.insert(path.clone());
            app.list_anim = Some(ListAnim { path: path.clone(), opening: false, start: now, ghost });
        } else {
            app.list_collapsed.remove(&path);
            app.list_anim = Some(ListAnim { path: path.clone(), opening: true, start: now, ghost: Vec::new() });
        }
        app.sel_folder = Some(path);
    }
    if let Some((rel, dbl, ctrl, shift)) = select {
        if shift {
            let anchor = app.list_anchor.clone().or_else(|| app.selected.clone()).unwrap_or_else(|| rel.clone());
            let (a, b) = (visible.iter().position(|v| *v == anchor), visible.iter().position(|v| *v == rel));
            if let (Some(a), Some(b)) = (a, b) {
                if !ctrl {
                    app.list_sel.clear();
                }
                for v in &visible[a.min(b)..=a.max(b)] {
                    app.list_sel.insert(v.clone());
                }
            }
            app.selected = Some(rel);
        } else if ctrl {
            if app.list_sel.is_empty() {
                if let Some(s) = app.selected.clone() {
                    app.list_sel.insert(s);
                }
            }
            if !app.list_sel.remove(&rel) {
                app.list_sel.insert(rel.clone());
                app.selected = Some(rel.clone());
            }
            app.list_anchor = Some(rel);
        } else {
            app.list_sel.clear();
            app.list_sel.insert(rel.clone());
            app.list_anchor = Some(rel.clone());
            app.selected = Some(rel);
            open_it = dbl;
        }
    }
    // file-explorer keys, while the pointer is over the list
    if ui.rect_contains_pointer(ui.max_rect()) && !ctx.egui_wants_keyboard_input() && app.dialog.is_none() {
        let (all, del, esc) = ctx.input(|i| (i.modifiers.command && i.key_pressed(egui::Key::A), i.key_pressed(egui::Key::Delete), i.key_pressed(egui::Key::Escape)));
        if all {
            app.list_sel = visible.iter().cloned().collect();
        }
        if esc {
            app.list_sel.clear();
        }
        if del {
            let rels: Vec<String> = if app.list_sel.is_empty() { app.selected.iter().cloned().collect() } else { visible.iter().filter(|v| app.list_sel.contains(*v)).cloned().collect() };
            match rels.len() {
                0 => {}
                1 => app.dialog = Some(crate::Dialog::ConfirmDelete { rel: rels[0].clone() }),
                _ => app.dialog = Some(crate::Dialog::ConfirmDeleteMany { rels }),
            }
        }
    }
    if open_it {
        let ctx = ui.ctx().clone();
        app.open_selected(&ctx);
    }
}

/// Only the little triangle opens or closes a folder; the rest of the row just selects it.
fn on_arrow(rect: Rect, depth: usize, pos: Option<egui::Pos2>) -> bool {
    let Some(pos) = pos else { return false };
    let cx = rect.left() + 12.0 + depth as f32 * 20.0 + 6.0;
    (pos.x - cx).abs() <= 13.0
}

fn paint_folder(p: &egui::Painter, rect: Rect, th: &Theme, name: &str, depth: usize, count: usize, open_k: f32) {
    let x0 = rect.left() + 12.0 + depth as f32 * 20.0;
    let c = pos2(x0 + 6.0, rect.center().y);
    // a triangle that turns from pointing right (closed) to pointing down (open)
    let ang = open_k * std::f32::consts::FRAC_PI_2;
    let (sn, cs) = ang.sin_cos();
    let rot = |v: egui::Vec2| vec2(v.x * cs - v.y * sn, v.x * sn + v.y * cs);
    let tri = vec![c + rot(vec2(-3.0, -5.0)), c + rot(vec2(-3.0, 5.0)), c + rot(vec2(4.5, 0.0))];
    p.add(egui::Shape::convex_polygon(tri, th.muted, Stroke::NONE));
    p.text(pos2(x0 + 20.0, rect.center().y), Align2::LEFT_CENTER, name, FontId::proportional(14.0), th.text);
    let w = p.layout_no_wrap(name.to_string(), FontId::proportional(14.0), th.text).size().x;
    p.text(pos2(x0 + 26.0 + w, rect.center().y), Align2::LEFT_CENTER, format!("{count}"), FontId::monospace(11.0), th.muted);
}
