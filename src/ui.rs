//! All drawing: theme, sidebar, cards, 3D cloud, detail panel.

use crate::cloud::{self, Projected, Projector};
use crate::model::{Editor, FileRec};
use crate::{rgb, AfterOpen, App, GroupBy, SortKey, View};
use eframe::egui::{
    self, pos2, vec2, Align, Align2, Button, Color32, CornerRadius, FontId, Frame, Key, Layout, Margin, Pos2, Rect,
    RichText, Sense, Shape, Stroke, StrokeKind, Ui,
};
use std::sync::Arc;

// ---------------------------------------------------------------------------------------------
// Theme
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy)]
pub struct Theme {
    pub bg: Color32,
    pub panel: Color32,
    pub card: Color32,
    pub line: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub accent: Color32,
    pub on_accent: Color32,
    pub danger: Color32,
    pub dark: bool,
}

pub fn theme(dark: bool) -> Theme {
    if dark {
        Theme {
            bg: rgb(0x0d0f10),
            panel: rgb(0x121516),
            card: rgb(0x14181a),
            line: rgb(0x2a3235),
            text: rgb(0xece9e1),
            muted: rgb(0x9ba4a8),
            accent: rgb(0xffb454),
            on_accent: rgb(0x1a1305),
            danger: rgb(0xff8a7a),
            dark,
        }
    } else {
        Theme {
            bg: rgb(0xf4f2ec),
            panel: rgb(0xebe8e0),
            card: rgb(0xffffff),
            line: rgb(0xd2ccbf),
            text: rgb(0x1d1f20),
            muted: rgb(0x586266),
            accent: rgb(0xe39a1f),
            on_accent: rgb(0x1a1305),
            danger: rgb(0xb3321f),
            dark,
        }
    }
}

const CAT_COLORS: [u32; 8] = [0xffb454, 0x5fd1c0, 0x8db4ff, 0xf29cc0, 0xa3d977, 0xb89cff, 0xff9b73, 0x6fd3f5];

fn cat_color(th: &Theme, cat: Option<usize>) -> Color32 {
    match cat {
        Some(i) => rgb(CAT_COLORS[i % CAT_COLORS.len()]),
        None => th.muted,
    }
}

fn alpha(c: Color32, a: f32) -> Color32 {
    let [r, g, b, _] = c.to_array();
    Color32::from_rgba_unmultiplied(r, g, b, (a.clamp(0.0, 1.0) * 255.0) as u8)
}

pub fn setup_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let wanted = [
        ("segoe-ui", r"C:\Windows\Fonts\segoeui.ttf", egui::FontFamily::Proportional),
        ("consolas", r"C:\Windows\Fonts\consola.ttf", egui::FontFamily::Monospace),
    ];
    for (name, path, family) in wanted {
        if let Ok(bytes) = std::fs::read(path) {
            fonts.font_data.insert(name.to_owned(), Arc::new(egui::FontData::from_owned(bytes)));
            if let Some(list) = fonts.families.get_mut(&family) {
                list.insert(0, name.to_owned());
            }
        }
    }
    ctx.set_fonts(fonts);
}

pub fn apply_theme(ctx: &egui::Context, dark: bool) {
    let th = theme(dark);
    ctx.set_theme(if dark { egui::ThemePreference::Dark } else { egui::ThemePreference::Light });
    let mut v = if dark { egui::Visuals::dark() } else { egui::Visuals::light() };
    v.panel_fill = th.bg;
    v.window_fill = th.panel;
    v.extreme_bg_color = th.bg;
    v.faint_bg_color = th.panel;
    v.selection.bg_fill = th.accent;
    v.selection.stroke = Stroke::new(1.0, th.on_accent);
    v.hyperlink_color = th.accent;
    let r = CornerRadius::same(8);
    for w in [
        &mut v.widgets.noninteractive,
        &mut v.widgets.inactive,
        &mut v.widgets.hovered,
        &mut v.widgets.active,
        &mut v.widgets.open,
    ] {
        w.corner_radius = r;
    }
    v.widgets.noninteractive.fg_stroke.color = th.text;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, th.line);
    v.widgets.inactive.fg_stroke.color = th.text;
    v.widgets.inactive.weak_bg_fill = th.panel;
    v.widgets.inactive.bg_fill = th.panel;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0, th.line);
    v.widgets.hovered.weak_bg_fill = if dark { rgb(0x1f2629) } else { rgb(0xe0dccf) };
    v.widgets.hovered.bg_fill = v.widgets.hovered.weak_bg_fill;
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, th.muted);
    v.widgets.hovered.fg_stroke.color = th.text;
    v.widgets.active.fg_stroke.color = th.text;
    ctx.set_visuals(v);
    ctx.all_styles_mut(|s| {
        s.spacing.item_spacing = vec2(8.0, 8.0);
        s.spacing.button_padding = vec2(12.0, 6.0);
        s.spacing.interact_size.y = 32.0;
    });
}

// ---------------------------------------------------------------------------------------------
// Small widgets
// ---------------------------------------------------------------------------------------------

fn caption(ui: &mut Ui, th: &Theme, text: &str) {
    ui.label(RichText::new(text).size(11.0).color(th.muted).strong());
}

fn segmented<T: PartialEq + Copy>(ui: &mut Ui, th: &Theme, cur: &mut T, items: &[(T, &str)]) -> bool {
    let mut changed = false;
    Frame::new().stroke(Stroke::new(1.0, th.line)).corner_radius(8).show(ui, |ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.horizontal(|ui| {
            for (v, label) in items {
                let sel = *cur == *v;
                let btn = Button::new(RichText::new(*label).size(13.0).color(if sel { th.on_accent } else { th.text }))
                    .fill(if sel { th.accent } else { Color32::TRANSPARENT })
                    .stroke(Stroke::NONE)
                    .corner_radius(0)
                    .min_size(vec2(0.0, 34.0));
                if ui.add(btn).clicked() {
                    *cur = *v;
                    changed = true;
                }
            }
        });
    });
    changed
}

fn chip(ui: &mut Ui, th: &Theme, text: &str, active: bool, dot: Option<Color32>) -> egui::Response {
    let mut job = egui::text::LayoutJob::default();
    let fg = if active { th.on_accent } else { th.text };
    if let Some(d) = dot {
        job.append("• ", 0.0, egui::TextFormat { font_id: FontId::proportional(12.0), color: d, ..Default::default() });
    }
    job.append(text, 0.0, egui::TextFormat { font_id: FontId::proportional(13.0), color: fg, ..Default::default() });
    let btn = Button::new(job)
        .fill(if active { th.accent } else { Color32::TRANSPARENT })
        .stroke(Stroke::new(1.0, if active { th.accent } else { th.line }))
        .corner_radius(16)
        .min_size(vec2(0.0, 32.0));
    ui.add(btn)
}

fn side_row(ui: &mut Ui, th: &Theme, label: &str, count: usize, depth: usize, selected: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::click());
    let p = ui.painter();
    if selected {
        p.rect_filled(rect, 8.0, if th.dark { rgb(0x1f2629) } else { rgb(0xdcd7c9) });
    } else if resp.hovered() {
        p.rect_filled(rect, 8.0, alpha(th.muted, 0.12));
    }
    p.text(
        pos2(rect.left() + 10.0 + depth as f32 * 14.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(14.0),
        th.text,
    );
    p.text(pos2(rect.right() - 10.0, rect.center().y), Align2::RIGHT_CENTER, count.to_string(), FontId::monospace(12.0), th.muted);
    resp
}

fn human_size(b: u64) -> String {
    if b < 1000 {
        format!("{b} B")
    } else if b < 1_000_000 {
        format!("{:.1} KB", b as f64 / 1000.0)
    } else {
        format!("{:.1} MB", b as f64 / 1_000_000.0)
    }
}

fn human_ago(now: i64, then: i64) -> String {
    let m = ((now - then).max(0)) / 60;
    if m < 1 {
        "just now".into()
    } else if m < 60 {
        format!("{m} min ago")
    } else if m < 1440 {
        format!("{} h ago", m / 60)
    } else if m < 43_200 {
        format!("{} d ago", m / 1440)
    } else {
        format!("{} mo ago", m / 43_200)
    }
}

fn shorten(path: &str, max: usize) -> String {
    let n = path.chars().count();
    if n <= max {
        path.to_string()
    } else {
        format!("…{}", path.chars().skip(n - max + 1).collect::<String>())
    }
}

// ---------------------------------------------------------------------------------------------
// Top level
// ---------------------------------------------------------------------------------------------

pub fn draw(app: &mut App, ui: &mut Ui) {
    let ctx = ui.ctx().clone();
    let th = theme(app.cfg.dark);

    // keyboard
    let typing = ctx.egui_wants_keyboard_input();
    if ctx.input(|i| i.modifiers.command && i.key_pressed(Key::K)) {
        app.focus_search = true;
    }
    if !typing {
        if ctx.input(|i| i.key_pressed(Key::Enter)) {
            app.open_selected(&ctx);
        }
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            app.filters.tag = None;
            app.filters.search.clear();
            app.dirty = true;
        }
    }

    if app.root.is_none() {
        egui::CentralPanel::default().frame(Frame::new().fill(th.bg)).show(ui, |ui| welcome(app, ui, &th));
        return;
    }

    egui::Panel::left("side")
        .resizable(false)
        .exact_size(236.0)
        .frame(Frame::new().fill(th.panel).inner_margin(Margin::symmetric(14, 16)))
        .show(ui, |ui| sidebar(app, ui, &th));
    egui::Panel::right("detail")
        .resizable(true)
        .default_size(340.0)
        .min_size(280.0)
        .max_size(480.0)
        .frame(Frame::new().fill(th.panel).inner_margin(Margin::symmetric(18, 18)))
        .show(ui, |ui| detail(app, ui, &th));
    egui::Panel::bottom("status")
        .resizable(false)
        .exact_size(28.0)
        .frame(Frame::new().fill(th.bg).inner_margin(Margin::symmetric(24, 4)))
        .show(ui, |ui| status_bar(app, ui, &th));
    egui::CentralPanel::default()
        .frame(Frame::new().fill(th.bg).inner_margin(Margin::symmetric(24, 18)))
        .show(ui, |ui| central(app, ui, &th));
}

fn welcome(app: &mut App, ui: &mut Ui, th: &Theme) {
    ui.vertical_centered(|ui| {
        ui.add_space(ui.available_height() * 0.28);
        ui.label(RichText::new("TxtDeck").size(34.0).strong());
        ui.add_space(6.0);
        ui.label(RichText::new("Pick the folder that holds your notes.").size(16.0).color(th.muted));
        ui.add_space(18.0);
        #[cfg(windows)]
        if ui.add(Button::new(RichText::new("Choose folder…").size(15.0).color(th.on_accent)).fill(th.accent).min_size(vec2(200.0, 42.0))).clicked() {
            app.browse();
        }
        ui.add_space(10.0);
        ui.label(RichText::new("or drop a folder onto this window, or type its path:").size(13.0).color(th.muted));
        ui.add_space(6.0);
        let r = ui.add(egui::TextEdit::singleline(&mut app.root_input).desired_width(420.0).hint_text(r"C:\Users\you\Notes"));
        if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
            let p = std::path::PathBuf::from(app.root_input.trim());
            if p.is_dir() {
                app.set_root(p);
            } else {
                app.status = "That folder does not exist.".into();
            }
        }
        if !app.status.is_empty() {
            ui.add_space(8.0);
            ui.label(RichText::new(&app.status).color(th.danger));
        }
    });
}

fn status_bar(app: &mut App, ui: &mut Ui, th: &Theme) {
    ui.horizontal_centered(|ui| {
        let root = app.root.as_ref().map(|p| p.to_string_lossy().to_string()).unwrap_or_default();
        let mut s = format!(
            "watching {}   ·   {} files   ·   {} links   ·   {} broken",
            shorten(&root, 48),
            app.files.len(),
            app.graph.link_count(),
            app.graph.broken_count()
        );
        if app.scan_done {
            s.push_str(&format!("   ·   scan {} ms", app.scan_ms));
        } else {
            s.push_str("   ·   reading files…");
        }
        ui.label(RichText::new(s).monospace().size(11.5).color(th.muted));
        if !app.status.is_empty() {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(RichText::new(&app.status).size(12.0).color(th.muted));
            });
        }
    });
}

// ---------------------------------------------------------------------------------------------
// Sidebar
// ---------------------------------------------------------------------------------------------

fn sidebar(app: &mut App, ui: &mut Ui, th: &Theme) {
    ui.with_layout(Layout::bottom_up(Align::LEFT), |ui| {
        // --- settings, bottom up
        ui.horizontal(|ui| {
            if ui.add(Button::new("Rescan").min_size(vec2(0.0, 32.0))).clicked() {
                app.rescan();
            }
            #[cfg(windows)]
            if ui.add(Button::new("Change folder…").min_size(vec2(0.0, 32.0))).clicked() {
                app.browse();
            }
        });
        let mut dark = app.cfg.dark;
        if segmented(ui, th, &mut dark, &[(true, "Dark"), (false, "Light")]) {
            app.cfg.dark = dark;
            apply_theme(ui.ctx(), dark);
            app.save_config();
        }
        let mut editor = app.cfg.editor;
        egui::ComboBox::from_id_salt("editor")
            .width(ui.available_width())
            .selected_text(match editor {
                Editor::System => "Open with: default app",
                Editor::Notepad => "Open with: Notepad",
            })
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut editor, Editor::System, "Default app for the file type");
                ui.selectable_value(&mut editor, Editor::Notepad, "Notepad");
            });
        if editor != app.cfg.editor {
            app.cfg.editor = editor;
            app.save_config();
        }
        let mut after = app.cfg.after_open;
        if segmented(ui, th, &mut after, &[(AfterOpen::Stay, "Stay open"), (AfterOpen::Close, "Close"), (AfterOpen::Back, "To back")]) {
            app.cfg.after_open = after;
            app.save_config();
        }
        caption(ui, th, "AFTER OPENING A FILE");

        // --- everything above fills the remaining space
        ui.with_layout(Layout::top_down(Align::LEFT), |ui| {
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(26.0, 26.0), Sense::hover());
                let p = ui.painter();
                p.rect_stroke(r.shrink(1.5), 5.0, Stroke::new(2.0, th.accent), StrokeKind::Inside);
                for (k, w) in [(8.0, 12.0), (13.0, 12.0), (18.0, 7.0)] {
                    p.line_segment([pos2(r.left() + 7.0, r.top() + k), pos2(r.left() + 7.0 + w, r.top() + k)], Stroke::new(2.0, th.accent));
                }
                ui.label(RichText::new("TxtDeck").size(21.0).strong());
            });
            let root = app.root.as_ref().map(|p| p.to_string_lossy().to_string()).unwrap_or_default();
            Frame::new().fill(th.bg).stroke(Stroke::new(1.0, th.line)).corner_radius(8).inner_margin(8).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new(shorten(&root, 26)).monospace().size(12.0).color(th.muted)).on_hover_text(&root);
            });
            ui.add_space(4.0);
            caption(ui, th, "FOLDERS");
            egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                let d = app.derived.clone();
                let total = app.files.len();
                if side_row(ui, th, "All files", total, 0, app.filters.folder.is_none()).clicked() {
                    app.filters.folder = None;
                    app.dirty = true;
                }
                for (path, count) in &d.folders {
                    let depth = path.matches('/').count();
                    let name = path.rsplit('/').next().unwrap_or(path);
                    let sel = app.filters.folder.as_deref() == Some(path.as_str());
                    if side_row(ui, th, name, *count, depth, sel).clicked() {
                        app.filters.folder = if sel { None } else { Some(path.clone()) };
                        app.dirty = true;
                    }
                }
            });
        });
    });
}

// ---------------------------------------------------------------------------------------------
// Central area
// ---------------------------------------------------------------------------------------------

fn central(app: &mut App, ui: &mut Ui, th: &Theme) {
    // search + view switch + sort
    ui.horizontal_wrapped(|ui| {
        let id = egui::Id::unique("search_box");
        let w = (ui.available_width() - 360.0).clamp(220.0, 560.0);
        let r = ui.add(
            egui::TextEdit::singleline(&mut app.filters.search)
                .id(id)
                .desired_width(w)
                .margin(Margin::symmetric(12, 9))
                .hint_text("Search names, tags and inside every file…   (Ctrl+K)"),
        );
        if app.focus_search {
            r.request_focus();
            app.focus_search = false;
        }
        if r.changed() {
            app.dirty = true;
        }
        let mut view = app.cfg.view;
        if segmented(ui, th, &mut view, &[(View::Cards, "Cards"), (View::Cloud, "Cloud")]) {
            app.cfg.view = view;
            app.save_config();
        }
        if app.cfg.view == View::Cards {
            let mut changed = false;
            for (k, label) in [(SortKey::Modified, "Modified"), (SortKey::Name, "Name"), (SortKey::Size, "Size")] {
                let active = app.cfg.sort_key == k;
                let arrow = if active { if app.cfg.sort_desc { " desc" } else { " asc" } } else { "" };
                if chip(ui, th, &format!("{label}{arrow}"), active, None).clicked() {
                    if active {
                        app.cfg.sort_desc = !app.cfg.sort_desc;
                    } else {
                        app.cfg.sort_key = k;
                        app.cfg.sort_desc = k != SortKey::Name;
                    }
                    changed = true;
                }
            }
            if changed {
                app.dirty = true;
                app.save_config();
            }
        } else {
            let mut g = app.cfg.group_by;
            ui.label(RichText::new("Clouds by").size(12.0).color(th.muted));
            if segmented(ui, th, &mut g, &[(GroupBy::Folder, "Folders"), (GroupBy::Category, "Categories")]) {
                app.cfg.group_by = g;
                app.dirty = true;
                app.save_config();
            }
        }
    });
    ui.add_space(6.0);

    if app.cfg.view == View::Cards {
        activity_strip(app, ui, th);
    }
    filter_chips(app, ui, th);
    ui.add_space(4.0);
    match app.cfg.view {
        View::Cards => cards_view(app, ui, th),
        View::Cloud => cloud_view(app, ui, th),
    }
}

fn activity_strip(app: &mut App, ui: &mut Ui, th: &Theme) {
    let d = app.derived.clone();
    Frame::new().fill(th.panel).stroke(Stroke::new(1.0, th.line)).corner_radius(12).inner_margin(Margin::symmetric(16, 12)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        let today = d.activity[29];
        ui.horizontal(|ui| {
            caption(ui, th, "EDITS · LAST 30 DAYS");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(RichText::new(format!("{today} files touched today")).monospace().size(12.0).color(th.muted));
            });
        });
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::hover());
        let max = d.activity.iter().copied().max().unwrap_or(1).max(1) as f32;
        let bw = rect.width() / 30.0;
        for (i, &v) in d.activity.iter().enumerate() {
            let h = if v == 0 { 3.0 } else { 3.0 + 37.0 * v as f32 / max };
            let x = rect.left() + i as f32 * bw;
            let col = if i == 29 && v > 0 { th.accent } else if v == 0 { alpha(th.muted, 0.18) } else { alpha(th.muted, 0.55) };
            ui.painter().rect_filled(Rect::from_min_max(pos2(x + 1.5, rect.bottom() - h), pos2(x + bw - 1.5, rect.bottom())), 2.0, col);
        }
    });
    ui.add_space(6.0);
}

fn filter_chips(app: &mut App, ui: &mut Ui, th: &Theme) {
    let d = app.derived.clone();
    let cats = app.store.categories.clone();
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
        if chip(ui, th, "All", app.filters.category.is_none(), None).clicked() {
            app.filters.category = None;
            app.dirty = true;
        }
        for (i, c) in cats.iter().enumerate() {
            let active = app.filters.category.as_deref() == Some(c.as_str());
            if chip(ui, th, c, active, Some(cat_color(th, Some(i)))).clicked() {
                app.filters.category = if active { None } else { Some(c.clone()) };
                app.dirty = true;
            }
        }
        if app.cfg.view == View::Cards {
            let shown = d.cards.len();
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(RichText::new(format!("{shown} of {} files", app.files.len())).size(13.0).color(th.muted));
            });
        }
    });
    if d.tags.is_empty() {
        return;
    }
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
        ui.label(RichText::new("Light up a tag").size(12.0).color(th.muted));
        let limit = if app.show_all_tags { usize::MAX } else { 16 };
        for (t, n) in d.tags.iter().take(limit) {
            let active = app.filters.tag.as_deref() == Some(t.as_str());
            if chip(ui, th, &format!("#{t}  {n}"), active, None).clicked() {
                app.filters.tag = if active { None } else { Some(t.clone()) };
                app.dirty = true;
            }
        }
        if d.tags.len() > 16 && ui.add(Button::new(if app.show_all_tags { "fewer" } else { "more…" }).frame(false)).clicked() {
            app.show_all_tags = !app.show_all_tags;
        }
        if app.filters.tag.is_some() && ui.add(Button::new(RichText::new("Clear").color(th.accent)).frame(false)).clicked() {
            app.filters.tag = None;
            app.dirty = true;
        }
    });
}

// ---------------------------------------------------------------------------------------------
// Cards
// ---------------------------------------------------------------------------------------------

fn cards_view(app: &mut App, ui: &mut Ui, th: &Theme) {
    let d = app.derived.clone();
    let files = app.files.clone();
    let graph = app.graph.clone();
    if files.is_empty() {
        ui.add_space(40.0);
        ui.vertical_centered(|ui| {
            ui.label(RichText::new(if app.scan_done { "No text files in this folder yet." } else { "Reading your folder…" }).color(th.muted).size(15.0));
        });
        return;
    }
    if d.cards.is_empty() {
        ui.add_space(40.0);
        ui.vertical_centered(|ui| {
            ui.label(RichText::new("Nothing matches. Try clearing the search or filters.").color(th.muted).size(15.0));
        });
        return;
    }
    let gap = 14.0;
    let avail = ui.available_width() - 14.0;
    let cols = (((avail + gap) / (250.0 + gap)).floor() as usize).max(1);
    let w = (avail - gap * (cols as f32 - 1.0)) / cols as f32;
    let h = 204.0;
    let rows = d.cards.len().div_ceil(cols);
    let mut clicked: Option<usize> = None;
    let mut opened = false;
    egui::ScrollArea::vertical().auto_shrink(false).show_rows(ui, h, rows, |ui, range| {
        ui.spacing_mut().item_spacing = vec2(gap, gap);
        for r in range {
            ui.horizontal(|ui| {
                for c in 0..cols {
                    let Some(&i) = d.cards.get(r * cols + c) else { break };
                    let f = &files[i];
                    let selected = app.selected.as_deref() == Some(f.rel.as_str());
                    let (rect, resp) = ui.allocate_exact_size(vec2(w, h - gap), Sense::click());
                    let meta = app.store.meta(&f.rel);
                    let tags: Vec<&str> = meta.map(|m| m.tags.iter().map(String::as_str).collect()).unwrap_or_default();
                    let cat = meta.and_then(|m| m.category.as_deref());
                    paint_card(
                        ui,
                        th,
                        rect,
                        &resp,
                        CardData {
                            f,
                            tags,
                            cat,
                            cat_color: cat_color(th, d.cat_of[i]),
                            selected,
                            lit: d.lit[i],
                            tag_active: app.filters.tag.is_some(),
                            out: graph.out[i].len(),
                            inn: graph.inn[i].len(),
                            broken: graph.broken[i].len(),
                            norm_size: (f.size as f32 + 1.0).ln() / (d.max_size as f32 + 1.0).ln(),
                            now: d.now,
                        },
                    );
                    if resp.clicked() {
                        clicked = Some(i);
                    }
                    if resp.double_clicked() {
                        opened = true;
                    }
                }
            });
        }
    });
    if let Some(i) = clicked {
        app.selected = Some(files[i].rel.clone());
        app.new_tag.clear();
    }
    if opened {
        let ctx = ui.ctx().clone();
        app.open_selected(&ctx);
    }
}

struct CardData<'a> {
    f: &'a FileRec,
    tags: Vec<&'a str>,
    cat: Option<&'a str>,
    cat_color: Color32,
    selected: bool,
    lit: bool,
    tag_active: bool,
    out: usize,
    inn: usize,
    broken: usize,
    norm_size: f32,
    now: i64,
}

fn text_job(text: &str, font: FontId, color: Color32, width: f32, rows: usize) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::simple(text.to_string(), font, color, width);
    job.wrap.max_rows = rows;
    job.wrap.break_anywhere = true;
    job.wrap.overflow_character = Some('…');
    job
}

fn paint_card(ui: &mut Ui, th: &Theme, rect: Rect, resp: &egui::Response, c: CardData) {
    let fade = if c.tag_active && !c.lit { 0.28 } else { 1.0 };
    let col = |x: Color32| x.gamma_multiply(fade);
    let p = ui.painter_at(rect);
    let hovered = resp.hovered();
    let border = if c.selected || (c.tag_active && c.lit) { th.accent } else if hovered { th.muted } else { th.line };
    p.rect_filled(rect, 12.0, col(th.card));
    p.rect_stroke(rect, 12.0, Stroke::new(if c.selected { 1.8 } else { 1.2 }, col(border)), StrokeKind::Inside);
    let x0 = rect.left() + 14.0;
    let w = rect.width() - 28.0;
    let mut y = rect.top() + 14.0;

    // category + age
    p.circle_filled(pos2(x0 + 5.0, y + 8.0), 5.0, col(c.cat_color));
    p.text(pos2(x0 + 16.0, y + 8.0), Align2::LEFT_CENTER, c.cat.unwrap_or("No category"), FontId::proportional(12.0), col(c.cat_color));
    p.text(pos2(rect.right() - 14.0, y + 8.0), Align2::RIGHT_CENTER, human_ago(c.now, c.f.mtime), FontId::monospace(11.0), col(th.muted));
    y += 26.0;

    // title
    let mut title = egui::text::LayoutJob::default();
    title.wrap.max_width = w;
    title.wrap.max_rows = 1;
    title.wrap.break_anywhere = true;
    title.wrap.overflow_character = Some('…');
    title.append(&c.f.stem, 0.0, egui::TextFormat { font_id: FontId::proportional(16.0), color: col(th.text), ..Default::default() });
    title.append(&c.f.ext, 2.0, egui::TextFormat { font_id: FontId::monospace(11.0), color: col(th.muted), ..Default::default() });
    let g = p.layout_job(title);
    let gh = g.size().y;
    p.galley(pos2(x0, y), g, th.text);
    y += gh + 6.0;

    // preview
    let text = if c.f.loaded { c.f.preview.as_str() } else { "" };
    if !text.is_empty() {
        let g = p.layout_job(text_job(text, FontId::monospace(11.5), col(th.muted), w, 3));
        let gh = g.size().y;
        p.galley(pos2(x0, y), g, th.muted);
        let _ = gh;
    }

    // tags
    let ty = rect.bottom() - 58.0;
    let mut tx = x0;
    for t in c.tags.iter().take(6) {
        let g = p.layout_no_wrap(format!("#{t}"), FontId::proportional(11.0), col(th.text));
        let tw = g.size().x + 14.0;
        if tx + tw > x0 + w - if c.broken > 0 { 74.0 } else { 0.0 } {
            break;
        }
        let tr = Rect::from_min_size(pos2(tx, ty), vec2(tw, 20.0));
        p.rect_filled(tr, 5.0, col(if th.dark { rgb(0x1e2528) } else { rgb(0xe6e2d6) }));
        p.galley(pos2(tx + 7.0, ty + 3.0), g, th.text);
        tx += tw + 5.0;
    }
    if c.broken > 0 {
        let g = p.layout_no_wrap("broken link".into(), FontId::proportional(11.0), col(th.danger));
        let tr = Rect::from_min_size(pos2(tx, ty), vec2(g.size().x + 12.0, 20.0));
        p.rect_stroke(tr, 5.0, Stroke::new(1.0, col(th.danger)), StrokeKind::Inside);
        p.galley(pos2(tx + 6.0, ty + 3.0), g, th.danger);
    }

    // size bar + counts
    let by = rect.bottom() - 22.0;
    let bar_w = (w - 150.0).max(40.0);
    p.rect_filled(Rect::from_min_size(pos2(x0, by + 5.0), vec2(bar_w, 4.0)), 2.0, col(alpha(th.muted, 0.2)));
    p.rect_filled(Rect::from_min_size(pos2(x0, by + 5.0), vec2((bar_w * c.norm_size).max(4.0), 4.0)), 2.0, col(c.cat_color));
    p.text(pos2(x0 + bar_w + 10.0, by + 7.0), Align2::LEFT_CENTER, human_size(c.f.size), FontId::monospace(11.0), col(th.muted));
    p.text(pos2(rect.right() - 14.0, by + 7.0), Align2::RIGHT_CENTER, format!("→{} ←{}", c.out, c.inn), FontId::monospace(11.0), col(th.muted));
}

// ---------------------------------------------------------------------------------------------
// Detail panel
// ---------------------------------------------------------------------------------------------

fn detail(app: &mut App, ui: &mut Ui, th: &Theme) {
    let Some(i) = app.sel_index() else {
        ui.add_space(30.0);
        ui.label(RichText::new("Select a file to see its details.").color(th.muted));
        return;
    };
    let files = app.files.clone();
    let graph = app.graph.clone();
    let d = app.derived.clone();
    let f = files[i].clone();
    let rel = f.rel.clone();
    let root = app.root.clone().unwrap_or_default();

    egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        caption(ui, th, "SELECTED");
        ui.label(RichText::new(&f.name).size(21.0).strong());
        ui.label(RichText::new(root.join(&f.rel).to_string_lossy().replace('/', "\\")).monospace().size(11.5).color(th.muted));
        ui.add_space(4.0);
        let label = match app.cfg.editor {
            Editor::Notepad => "Open in Notepad",
            Editor::System => "Open file",
        };
        if ui
            .add(Button::new(RichText::new(label).size(15.0).strong().color(th.on_accent)).fill(th.accent).min_size(vec2(ui.available_width(), 44.0)).corner_radius(10))
            .clicked()
        {
            let ctx = ui.ctx().clone();
            app.open_selected(&ctx);
        }
        ui.label(RichText::new("Enter also opens the selected file").size(12.0).color(th.muted));

        // content
        Frame::new().fill(th.bg).stroke(Stroke::new(1.0, th.line)).corner_radius(10).inner_margin(12).show(ui, |ui| {
            ui.set_width(ui.available_width());
            let text: String = f.head.lines().take(14).collect::<Vec<_>>().join("\n");
            let text = if f.loaded { text } else { "Reading…".to_string() };
            ui.label(RichText::new(text).monospace().size(12.0).color(th.text));
        });

        // category
        caption(ui, th, "CATEGORY");
        let current = app.store.meta(&rel).and_then(|m| m.category.clone());
        let cats = app.store.categories.clone();
        let mut new_choice: Option<Option<String>> = None;
        egui::ComboBox::from_id_salt("category")
            .width(ui.available_width())
            .selected_text(current.clone().unwrap_or_else(|| "None".into()))
            .show_ui(ui, |ui| {
                if ui.selectable_label(current.is_none(), "None").clicked() {
                    new_choice = Some(None);
                }
                for c in &cats {
                    if ui.selectable_label(current.as_deref() == Some(c.as_str()), c).clicked() {
                        new_choice = Some(Some(c.clone()));
                    }
                }
            });
        let r = ui.add(egui::TextEdit::singleline(&mut app.new_cat).desired_width(f32::INFINITY).hint_text("New category… (Enter)"));
        if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) && !app.new_cat.trim().is_empty() {
            new_choice = Some(Some(app.new_cat.trim().to_string()));
            app.new_cat.clear();
        }
        if let Some(c) = new_choice {
            app.store.set_category(&rel, c);
            app.mark_store_changed();
        }

        // tags
        caption(ui, th, "TAGS");
        let mine: Vec<String> = app.store.meta(&rel).map(|m| m.tags.iter().cloned().collect()).unwrap_or_default();
        let mut remove: Option<String> = None;
        let mut light: Option<String> = None;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(4.0, 6.0);
            for t in &mine {
                let active = app.filters.tag.as_deref() == Some(t.as_str());
                if chip(ui, th, &format!("#{t}"), active, None).clicked() {
                    light = Some(t.clone());
                }
                if ui.add(Button::new(RichText::new("×").color(th.muted)).frame(false).min_size(vec2(18.0, 32.0))).on_hover_text("Remove tag").clicked() {
                    remove = Some(t.clone());
                }
                ui.add_space(6.0);
            }
        });
        if mine.is_empty() {
            ui.label(RichText::new("No tags yet.").size(12.5).color(th.muted));
        } else {
            ui.label(RichText::new("Click a tag to light up every file that has it.").size(12.0).color(th.muted));
        }
        let r = ui.add(egui::TextEdit::singleline(&mut app.new_tag).desired_width(f32::INFINITY).hint_text("Add tag… (Enter)"));
        let mut add: Option<String> = None;
        if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) && !app.new_tag.trim().is_empty() {
            add = Some(app.new_tag.clone());
            app.new_tag.clear();
            r.request_focus();
        }
        let suggestions: Vec<&String> = d.tags.iter().map(|(t, _)| t).filter(|t| !mine.contains(t)).take(8).collect();
        if !suggestions.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                ui.label(RichText::new("Add:").size(12.0).color(th.muted));
                for t in suggestions {
                    if ui.add(Button::new(RichText::new(format!("+ #{t}")).size(12.0)).corner_radius(14).min_size(vec2(0.0, 26.0))).clicked() {
                        add = Some(t.clone());
                    }
                }
            });
        }
        if let Some(t) = add {
            if app.store.add_tag(&rel, &t) {
                app.mark_store_changed();
            }
        }
        if let Some(t) = remove {
            app.store.remove_tag(&rel, &t);
            app.mark_store_changed();
        }
        if let Some(t) = light {
            app.filters.tag = if app.filters.tag.as_deref() == Some(t.as_str()) { None } else { Some(t) };
            app.dirty = true;
        }

        // links
        let mut go: Option<String> = None;
        caption(ui, th, "LINKS TO");
        for &j in &graph.out[i] {
            if ui.add(Button::new(RichText::new(format!("[[{}]]", files[j].stem)).monospace().size(12.5)).frame(false)).clicked() {
                go = Some(files[j].rel.clone());
            }
        }
        for b in &graph.broken[i] {
            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("[[{b}]]")).monospace().size(12.5).color(th.danger));
                ui.label(RichText::new("missing").size(12.0).color(th.danger));
            });
        }
        if graph.out[i].is_empty() && graph.broken[i].is_empty() {
            ui.label(RichText::new("No outgoing links").size(12.5).color(th.muted));
        }
        caption(ui, th, "LINKED FROM");
        for &j in &graph.inn[i] {
            if ui.add(Button::new(RichText::new(format!("[[{}]]", files[j].stem)).monospace().size(12.5)).frame(false)).clicked() {
                go = Some(files[j].rel.clone());
            }
        }
        if graph.inn[i].is_empty() {
            ui.label(RichText::new("Nothing links here yet").size(12.5).color(th.muted));
        }
        if let Some(r) = go {
            app.selected = Some(r);
        }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new(human_size(f.size)).monospace().size(11.5).color(th.muted));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(RichText::new(format!("edited {}", human_ago(d.now, f.mtime))).monospace().size(11.5).color(th.muted));
            });
        });
    });
}

// ---------------------------------------------------------------------------------------------
// 3D cloud
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq)]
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

fn cloud_view(app: &mut App, ui: &mut Ui, th: &Theme) {
    let d = app.derived.clone();
    let files = app.files.clone();
    let graph = app.graph.clone();
    let n = files.len();
    let size = vec2(ui.available_width(), (ui.available_height() - 6.0).max(320.0));
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click_and_drag());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 14.0, if th.dark { rgb(0x0f1213) } else { rgb(0xfbfaf6) });
    painter.rect_stroke(rect, 14.0, Stroke::new(1.0, th.line), StrokeKind::Inside);
    if n == 0 || d.group_of.len() != n || graph.out.len() != n {
        painter.text(rect.center(), Align2::CENTER_CENTER, "No files to show yet.", FontId::proportional(15.0), th.muted);
        return;
    }

    if resp.dragged() {
        let dl = resp.drag_delta();
        app.cam.yaw += dl.x * 0.008;
        app.cam.pitch = (app.cam.pitch + dl.y * 0.008).clamp(-1.4, 1.4);
    }
    if resp.hovered() {
        let s = ui.input(|i| i.smooth_scroll_delta.y);
        if s != 0.0 {
            app.cam.zoom = (app.cam.zoom * (1.0 + s * 0.0015)).clamp(0.35, 5.0);
        }
    }

    let ext = d.layout.extent;
    let pr = Projector::new(&app.cam, ext, (rect.center().x, rect.center().y), (rect.width(), rect.height()));
    let pts: Vec<Projected> = d.layout.node_pos.iter().map(|&p| pr.project(p)).collect();
    let gpts: Vec<Projected> = d.layout.centers.iter().map(|&p| pr.project(p)).collect();
    let zoom_k = 0.75 + 0.25 * app.cam.zoom.min(2.0);
    let node_r = |i: usize| -> f32 {
        let norm = (files[i].size as f32 + 1.0).ln() / (d.max_size as f32 + 1.0).ln();
        (3.4 + 6.4 * norm) * pts[i].s * zoom_k
    };

    // links as screen-space curves
    let mut lines: Vec<LinkLine> = Vec::new();
    for i in 0..n {
        for &j in &graph.out[i] {
            let (gi, gj) = (d.group_of[i], d.group_of[j]);
            let cross = gi != gj;
            let (a3, b3) = (d.layout.node_pos[i], d.layout.node_pos[j]);
            let mid = [(a3[0] + b3[0]) / 2.0, (a3[1] + b3[1]) / 2.0, (a3[2] + b3[2]) / 2.0];
            let dv = [b3[0] - a3[0], b3[1] - a3[1], b3[2] - a3[2]];
            let pv = [dv[1] * 0.3 - dv[2], -dv[0] * 0.3, dv[0]];
            let pl = (pv[0] * pv[0] + pv[1] * pv[1] + pv[2] * pv[2]).sqrt().max(0.001);
            let c3 = if cross {
                [mid[0] * 0.5, mid[1] * 0.5, mid[2] * 0.5]
            } else {
                let gc = d.layout.centers[gi];
                [0, 1, 2].map(|k| mid[k] + (mid[k] - gc[k]) * 0.6 + pv[k] / pl * 14.0)
            };
            let c = pr.project(c3);
            let (a, b) = (pts[i].clone_xy(), pts[j].clone_xy());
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
            lines.push(LinkLine { i, j, cross, pts: v, z: (pts[i].z + pts[j].z) / 2.0 });
        }
    }

    // broken-link markers: a short dashed stub pointing away from the cloud
    let mut ghosts: Vec<(usize, usize, Pos2, Pos2)> = Vec::new();
    for i in 0..n {
        for (k, _) in graph.broken[i].iter().enumerate().take(3) {
            let g = d.group_of[i];
            let away = {
                let v = pts[i].clone_xy() - pos2(gpts[g].x, gpts[g].y);
                if v.length() < 1.0 { vec2(1.0, -0.3).normalized() } else { v.normalized() }
            };
            let rot = (k as f32 - 0.0) * 0.7;
            let dir = vec2(away.x * rot.cos() - away.y * rot.sin(), away.x * rot.sin() + away.y * rot.cos());
            let a = pts[i].clone_xy() + dir * (node_r(i) + 3.0);
            let b = pts[i].clone_xy() + dir * (node_r(i) + 30.0);
            ghosts.push((i, k, a, b));
        }
    }

    // ---- hit test
    let mut hit = Hit::None;
    if let Some(pt) = resp.hover_pos().filter(|_| !resp.dragged()) {
        let mut best_z = f32::NEG_INFINITY;
        for i in 0..n {
            let q = pts[i].clone_xy();
            if q.distance(pt) <= node_r(i) + 3.0 && pts[i].z > best_z {
                best_z = pts[i].z;
                hit = Hit::Node(i);
            }
        }
        if hit == Hit::None {
            for (gi, &(i, k, _, b)) in ghosts.iter().enumerate() {
                let _ = gi;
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
            let mut best_z = f32::NEG_INFINITY;
            for (g, gp) in gpts.iter().enumerate() {
                let r = d.layout.radii[g] * pr.px(gp);
                if pos2(gp.x, gp.y).distance(pt) <= r && gp.z > best_z {
                    best_z = gp.z;
                    hit = Hit::Group(g);
                }
            }
        }
    }

    // what lights up while hovering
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
                if d.group_of[i] == g {
                    hot_node[i] = true;
                }
            }
            for (li, l) in lines.iter().enumerate() {
                if d.group_of[l.i] == g || d.group_of[l.j] == g {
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

    // ---- draw: clouds back to front
    let mut gorder: Vec<usize> = (0..gpts.len()).collect();
    gorder.sort_by(|&a, &b| gpts[a].z.total_cmp(&gpts[b].z));
    for &g in &gorder {
        let gp = &gpts[g];
        let c = pos2(gp.x, gp.y);
        let r = d.layout.radii[g] * pr.px(gp);
        let fade = cloud::depth_fade(gp.z, ext);
        let tint = match app.cfg.group_by {
            GroupBy::Category => {
                let ci = app.store.categories.iter().position(|s| *s == d.group_names[g]);
                cat_color(th, ci)
            }
            GroupBy::Folder => th.muted,
        };
        let hov = hit == Hit::Group(g);
        painter.circle_filled(c, r, alpha(tint, (if hov { 0.16 } else { 0.07 }) * fade));
        painter.circle_filled(c - vec2(r * 0.28, r * 0.3), r * 0.55, alpha(Color32::WHITE, if th.dark { 0.025 } else { 0.18 } * fade));
        painter.circle_stroke(c, r, Stroke::new(1.2, alpha(tint, 0.6 * fade)));
        painter.text(
            pos2(c.x, c.y - r - 9.0),
            Align2::CENTER_BOTTOM,
            format!("{} · {}", d.group_names[g].to_uppercase(), d.group_of.iter().filter(|&&x| x == g).count()),
            FontId::proportional(12.0),
            alpha(th.text, 0.9 * fade.max(0.55)),
        );
    }

    // links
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
        let a = base * vis * cloud::depth_fade(l.z, ext);
        let hot = (has_hover && hot_link[li]) || (tag_on && both_lit);
        let color = alpha(if l.cross { th.accent } else { th.muted }, a);
        let w = if hot { 2.6 } else if l.cross { 1.7 } else { 1.3 };
        painter.add(Shape::line(l.pts.clone(), Stroke::new(w, color)));
        if !many || hot {
            let e = l.pts[l.pts.len() - 1];
            let dir = (e - l.pts[l.pts.len() - 2]).normalized();
            let nrm = vec2(-dir.y, dir.x);
            painter.add(Shape::convex_polygon(vec![e + dir * 1.0, e - dir * 8.0 + nrm * 3.6, e - dir * 8.0 - nrm * 3.6], color, Stroke::NONE));
        }
    }
    for &(i, _, a, b) in &ghosts {
        let fade = if has_hover && !hot_node[i] { 0.15 } else { 1.0 } * if d.lit[i] || !tag_on { 1.0 } else { 0.1 };
        painter.extend(Shape::dashed_line(&[a, b], Stroke::new(1.5, alpha(th.danger, fade)), 4.0, 3.0));
        painter.circle_stroke(b, 5.0, Stroke::new(1.5, alpha(th.danger, fade)));
    }

    // nodes back to front
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|&a, &b| pts[a].z.total_cmp(&pts[b].z));
    for &i in &order {
        let c = pts[i].clone_xy();
        let r = node_r(i);
        let a = cloud::depth_fade(pts[i].z, ext)
            * if has_hover && !hot_node[i] { 0.2 } else { 1.0 }
            * if d.visible[i] { 1.0 } else { 0.22 }
            * if d.lit[i] { 1.0 } else { 0.14 };
        let col = cat_color(th, d.cat_of[i]);
        let selected = app.selected.as_deref() == Some(files[i].rel.as_str());
        if tag_on && d.lit[i] {
            painter.circle_filled(c, r + 8.0, alpha(th.accent, 0.28));
        }
        if selected || hit == Hit::Node(i) || (tag_on && d.lit[i]) {
            painter.circle_stroke(c, r + 4.0, Stroke::new(2.0, if hit == Hit::Node(i) { Color32::WHITE } else { th.accent }));
        }
        painter.circle_filled(c, r, alpha(col, a));
        painter.circle_stroke(c, r, Stroke::new(1.6, alpha(if th.dark { rgb(0x0f1213) } else { rgb(0xfbfaf6) }, a)));
        painter.circle_filled(c - vec2(r * 0.3, r * 0.3), r * 0.3, alpha(Color32::WHITE, 0.35 * a));
    }

    // hover label (names are only ever shown on hover)
    if let Hit::Node(i) = hit {
        let c = pts[i].clone_xy();
        let g = painter.layout_no_wrap(files[i].name.clone(), FontId::proportional(13.0), th.text);
        let pad = vec2(8.0, 4.0);
        let r = Rect::from_center_size(pos2(c.x, c.y - node_r(i) - 20.0), g.size() + pad * 2.0);
        painter.rect_filled(r, 6.0, if th.dark { rgb(0x1a2023) } else { rgb(0xffffff) });
        painter.rect_stroke(r, 6.0, Stroke::new(1.0, th.line), StrokeKind::Inside);
        painter.galley(r.min + pad, g, th.text);
    }
    painter.text(pos2(rect.left() + 14.0, rect.bottom() - 12.0), Align2::LEFT_BOTTOM, "Drag to rotate · scroll to zoom · hover for details", FontId::proportional(12.0), th.muted);

    // reset button
    let br = Rect::from_min_size(pos2(rect.right() - 112.0, rect.top() + 12.0), vec2(100.0, 32.0));
    if ui.put(br, Button::new("Reset view")).clicked() {
        app.cam = cloud::Camera::default();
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
    if hit != Hit::None && !resp.dragged() {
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
}

trait CloneXy {
    fn clone_xy(&self) -> Pos2;
}
impl CloneXy for Projected {
    fn clone_xy(&self) -> Pos2 {
        pos2(self.x, self.y)
    }
}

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
fn tooltip(ui: &mut Ui, th: &Theme, app: &App, d: &crate::Derived, files: &[Arc<FileRec>], graph: &crate::model::Graph, hit: Hit, lines: &[LinkLine]) {
    ui.spacing_mut().item_spacing.y = 4.0;
    match hit {
        Hit::Node(i) => {
            let f = &files[i];
            let meta = app.store.meta(&f.rel);
            let cat = meta.and_then(|m| m.category.clone());
            title_row(ui, cat_color(th, d.cat_of[i]), &f.name, &format!("{} · {}", cat.as_deref().unwrap_or("No category"), if f.folder.is_empty() { "(root)" } else { &f.folder }), th);
            let tags = meta.map(|m| m.tags.iter().map(|t| format!("#{t}")).collect::<Vec<_>>().join(" ")).unwrap_or_default();
            kv(ui, th, "Tags", if tags.is_empty() { "none" } else { &tags });
            kv(ui, th, "Size", &human_size(f.size));
            kv(ui, th, "Edited", &human_ago(d.now, f.mtime));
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
                format!("Crosses clouds: {} → {}", d.group_names[d.group_of[l.i]], d.group_names[d.group_of[l.j]])
            } else {
                format!("Inside the {} cloud", d.group_names[d.group_of[l.i]])
            };
            title_row(ui, if l.cross { th.accent } else { th.muted }, &format!("{} → {}", a.stem, b.stem), &sub, th);
            kv(ui, th, "Written in", &a.name);
            kv(ui, th, "Written as", &format!("[[{}]]", b.stem));
            kv(ui, th, "Points to", &b.name);
            kv(ui, th, "Target edited", &human_ago(d.now, b.mtime));
        }
        Hit::Group(g) => {
            let mem: Vec<usize> = (0..files.len()).filter(|&i| d.group_of[i] == g).collect();
            let (mut inside, mut leaving, mut arriving, mut broken) = (0, 0, 0, 0);
            for &i in &mem {
                broken += graph.broken[i].len();
                for &j in &graph.out[i] {
                    if d.group_of[j] == g {
                        inside += 1;
                    } else {
                        leaving += 1;
                    }
                }
                for &j in &graph.inn[i] {
                    if d.group_of[j] != g {
                        arriving += 1;
                    }
                }
            }
            title_row(ui, th.muted, &d.group_names[g], if app.cfg.group_by == GroupBy::Folder { "Folder cloud" } else { "Category cloud" }, th);
            kv(ui, th, "Files", &mem.len().to_string());
            kv(ui, th, "Total size", &human_size(mem.iter().map(|&i| files[i].size).sum()));
            kv(ui, th, "Last edit", &human_ago(d.now, mem.iter().map(|&i| files[i].mtime).max().unwrap_or(0)));
            kv(ui, th, "Links inside", &inside.to_string());
            kv(ui, th, "Leaving", &leaving.to_string());
            kv(ui, th, "Arriving", &arriving.to_string());
            kv(ui, th, "Broken", &broken.to_string());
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
