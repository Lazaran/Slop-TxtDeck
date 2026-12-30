//! List view: connected folders as a collapsible tree, every file one line.

use super::{cat_color, chip_text_color, human_size, Theme};
use crate::App;
use eframe::egui::{self, pos2, vec2, Align2, FontId, Rect, RichText, Sense, Stroke, Ui};
use std::collections::{BTreeMap, HashMap};

enum Row {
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
    let filtering = !app.filters.search.trim().is_empty() || app.filters.category.is_some();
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
            for c in k {
                let nm = c.rsplit('/').next().unwrap_or(c).to_string();
                walk(c, nm, depth + 1, app, kids, per, counts, filtering, rows);
            }
        }
        if let Some(fs) = per.get(path) {
            let mut fs = fs.clone();
            fs.sort_by_key(|&i| app.files[i].name.to_lowercase());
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

pub fn list_view(app: &mut App, ui: &mut Ui, th: &Theme) {
    let rows = build_rows(app);
    let w = ui.available_width() - 14.0;
    let row_h = 30.0;
    // columns: name | category | tags | created
    let c_created = 100.0;
    let c_cat = (w * 0.17).clamp(110.0, 200.0);
    let c_tags = (w * 0.27).clamp(120.0, 340.0);
    let c_name = (w - c_created - c_cat - c_tags).max(160.0);

    // header
    let (hr, _) = ui.allocate_exact_size(vec2(w, 26.0), Sense::hover());
    let hp = ui.painter();
    let mut x = hr.left() + 12.0;
    for (label, cw) in [("NAME", c_name), ("CATEGORY", c_cat), ("TAGS", c_tags), ("CREATED", c_created)] {
        hp.text(pos2(x, hr.center().y), Align2::LEFT_CENTER, label, FontId::proportional(11.0), th.muted);
        x += cw;
    }
    hp.line_segment([pos2(hr.left(), hr.bottom()), pos2(hr.right(), hr.bottom())], Stroke::new(1.0, th.line));

    if rows.is_empty() {
        ui.add_space(30.0);
        ui.vertical_centered(|ui| ui.label(RichText::new("No files match.").color(th.muted)));
        return;
    }
    let d = app.derived.clone();
    let files = app.files.clone();
    let mut toggle: Option<String> = None;
    let mut select: Option<(String, bool)> = None;
    let mut open_it = false;
    egui::ScrollArea::vertical().auto_shrink(false).show_rows(ui, row_h, rows.len(), |ui, range| {
        ui.spacing_mut().item_spacing.y = 0.0;
        for r in range {
            let (rect, resp) = ui.allocate_exact_size(vec2(w, row_h), Sense::click());
            let p = ui.painter_at(rect);
            match &rows[r] {
                Row::Folder { path, name, depth, count, open } => {
                    let sel = app.sel_folder.as_deref() == Some(path.as_str());
                    if sel {
                        p.rect_filled(rect.shrink2(vec2(0.0, 1.0)), 6.0, egui::Color32::from_rgba_unmultiplied(255, 180, 84, 28));
                    } else if resp.hovered() {
                        p.rect_filled(rect.shrink2(vec2(0.0, 1.0)), 6.0, super::alpha(th.muted, 0.1));
                    }
                    let x0 = rect.left() + 12.0 + *depth as f32 * 20.0;
                    let c = pos2(x0 + 6.0, rect.center().y);
                    let tri = if *open {
                        vec![c + vec2(-5.0, -3.0), c + vec2(5.0, -3.0), c + vec2(0.0, 4.0)]
                    } else {
                        vec![c + vec2(-3.0, -5.0), c + vec2(-3.0, 5.0), c + vec2(4.0, 0.0)]
                    };
                    p.add(egui::Shape::convex_polygon(tri, th.muted, Stroke::NONE));
                    p.text(pos2(x0 + 20.0, rect.center().y), Align2::LEFT_CENTER, name, FontId::proportional(14.0), th.text);
                    p.text(pos2(x0 + 26.0 + p.layout_no_wrap(name.clone(), FontId::proportional(14.0), th.text).size().x, rect.center().y), Align2::LEFT_CENTER, format!("{count}"), FontId::monospace(11.0), th.muted);
                    if resp.clicked() {
                        toggle = Some(path.clone());
                    }
                    let path = path.clone();
                    resp.context_menu(|ui| super::folder_menu(app, ui, &path));
                }
                Row::File { idx, depth } => {
                    let f = &files[*idx];
                    let selected = app.selected.as_deref() == Some(f.rel.as_str());
                    if selected {
                        p.rect_filled(rect.shrink2(vec2(0.0, 1.0)), 6.0, egui::Color32::from_rgba_unmultiplied(255, 180, 84, 40));
                    } else if resp.hovered() {
                        p.rect_filled(rect.shrink2(vec2(0.0, 1.0)), 6.0, super::alpha(th.muted, 0.1));
                    }
                    let lit = d.lit[*idx];
                    let fade = if app.filters.tag.is_some() && !lit { 0.3 } else { 1.0 };
                    let meta = app.store.meta(&f.key);
                    let x0 = rect.left() + 12.0 + *depth as f32 * 20.0 + 14.0;
                    let g = p.layout_no_wrap(f.stem.clone(), FontId::proportional(14.0), th.text.gamma_multiply(fade));
                    let gw = g.size().x;
                    let max_name = (rect.left() + 12.0 + c_name - x0 - 8.0).max(40.0);
                    if gw <= max_name {
                        p.galley(pos2(x0, rect.center().y - g.size().y / 2.0), g, th.text);
                        p.text(pos2(x0 + gw + 2.0, rect.center().y + 1.0), Align2::LEFT_CENTER, &f.ext, FontId::monospace(11.0), th.muted.gamma_multiply(fade));
                    } else {
                        let mut job = egui::text::LayoutJob::simple(f.name.clone(), FontId::proportional(14.0), th.text.gamma_multiply(fade), max_name);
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
                        let txt = m.tags.iter().map(|t| format!("#{t}")).collect::<Vec<_>>().join("  ");
                        let mut job = egui::text::LayoutJob::simple(txt, FontId::proportional(12.5), chip_text_color(th).gamma_multiply(fade), c_tags - 12.0);
                        job.wrap.max_rows = 1;
                        job.wrap.break_anywhere = true;
                        job.wrap.overflow_character = Some('…');
                        let g = p.layout_job(job);
                        p.galley(pos2(x, rect.center().y - g.size().y / 2.0), g, th.text);
                    }
                    x += c_tags;
                    p.text(pos2(x, rect.center().y), Align2::LEFT_CENTER, date_str(f.created), FontId::monospace(12.0), th.muted.gamma_multiply(fade));
                    if resp.clicked() || resp.double_clicked() {
                        select = Some((f.rel.clone(), resp.double_clicked()));
                    }
                    let rel = f.rel.clone();
                    resp.context_menu(|ui| {
                        super::file_menu(app, ui, &rel);
                    });
                    resp.on_hover_text(format!("{}  ·  {}", f.rel, human_size(f.size)));
                }
            }
        }
        let _ = Rect::NOTHING;
    });
    if let Some(path) = toggle {
        if !app.list_collapsed.remove(&path) {
            app.list_collapsed.insert(path.clone());
        }
        app.sel_folder = Some(path);
    }
    if let Some((rel, dbl)) = select {
        app.selected = Some(rel);
        open_it = dbl;
    }
    if open_it {
        let ctx = ui.ctx().clone();
        app.open_selected(&ctx);
    }
}
