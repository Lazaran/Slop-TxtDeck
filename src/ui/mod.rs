//! All drawing: theme, sidebar, cards, 3D cloud, detail panel.

use crate::cloud::{self, Projected, Projector};
use crate::model::{self, Editor, FileRec};
use crate::{rgb, App, Dialog, GroupBy, SortKey, View};
use eframe::egui::{
    self, pos2, vec2, Align, Align2, Button, Color32, CornerRadius, FontId, Frame, Key, Layout, Margin, Pos2, Rect,
    RichText, Sense, Shape, Stroke, StrokeKind, Ui,
};
use std::sync::Arc;

mod cloud_view;
mod dock;
pub use list::ListAnim;
mod item_menu;
mod manager;
mod orb;
pub use item_menu::{item_menu, tag_menu};
pub use dock::{default_dock, windows_from_cfg, Cmd as DockCmd, Tab, Win, WinCfg};
mod dialogs;
mod list;
mod menu;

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
    pub cloud_bg: Color32,
    pub dark: bool,
    pub glow: f32,
    pub shimmer: f32,
    pub shimmer_speed: f32,
    pub sphere: f32,
    pub dust: f32,
    pub neon: f32,
    pub scanlines: f32,
}

impl Theme {
    pub fn lerp(a: &Theme, b: &Theme, k: f32) -> Theme {
        let l = |x, y| crate::anim::lerp_color(x, y, k);
        let f = |x: f32, y: f32| x + (y - x) * k;
        Theme {
            bg: l(a.bg, b.bg),
            panel: l(a.panel, b.panel),
            card: l(a.card, b.card),
            line: l(a.line, b.line),
            text: l(a.text, b.text),
            muted: l(a.muted, b.muted),
            accent: l(a.accent, b.accent),
            on_accent: l(a.on_accent, b.on_accent),
            danger: l(a.danger, b.danger),
            cloud_bg: l(a.cloud_bg, b.cloud_bg),
            dark: b.dark,
            glow: f(a.glow, b.glow),
            shimmer: f(a.shimmer, b.shimmer),
            shimmer_speed: f(a.shimmer_speed, b.shimmer_speed),
            sphere: f(a.sphere, b.sphere),
            dust: f(a.dust, b.dust),
            neon: f(a.neon, b.neon),
            scanlines: f(a.scanlines, b.scanlines),
        }
    }
}

pub fn theme_of(t: &crate::theme::ThemeDef) -> Theme {
    Theme {
        bg: rgb(t.bg),
        panel: rgb(t.panel),
        card: rgb(t.card),
        line: rgb(t.line),
        text: rgb(t.text),
        muted: rgb(t.muted),
        accent: rgb(t.accent),
        on_accent: rgb(t.on_accent),
        danger: rgb(t.danger),
        cloud_bg: rgb(t.cloud_bg),
        dark: t.dark,
        glow: t.glow,
        shimmer: t.shimmer,
        shimmer_speed: t.shimmer_speed,
        sphere: t.sphere,
        dust: t.dust,
        neon: t.neon,
        scanlines: t.scanlines,
    }
}

fn cat_color(th: &Theme, d: &crate::Derived, cat: Option<usize>) -> Color32 {
    match cat {
        Some(i) => d.cat_rgb.get(i).map(|&v| rgb(v)).unwrap_or(th.muted),
        None => th.muted,
    }
}

const TAG_COLORS: [u32; 12] = [
    0xff6b6b, 0xffa94d, 0xffd43b, 0x94d82d, 0x38d9a9, 0x3bc9db, 0x4dabf7, 0x748ffc, 0xb197fc, 0xf783ac, 0xe599f7, 0xc0a98e,
];

/// A tag's color: the one the user picked, else one of a dozen distinct hues chosen from its name.
pub fn tag_color(store: &crate::model::Store, tag: &str) -> Color32 {
    if let Some(v) = store.color(&format!("tag:{tag}")) {
        return rgb(v);
    }
    let mut h: u32 = 0x811c_9dc5;
    for b in tag.bytes() {
        h = (h ^ b as u32).wrapping_mul(0x0100_0193);
    }
    rgb(TAG_COLORS[(h % 12) as usize])
}

/// The color a point has before tags add their sheen: its own, else its category's.
pub fn point_color(th: &Theme, d: &crate::Derived, store: &crate::model::Store, key: &str, cat: Option<usize>) -> Color32 {
    match store.color(&format!("file:{key}")) {
        Some(v) => rgb(v),
        None => cat_color(th, d, cat),
    }
}

/// Open the color picker for something.
pub fn open_color(app: &mut App, th: &Theme, target: crate::ColorTarget) {
    use crate::ColorTarget as T;
    let d = app.derived.clone();
    let cur = match &target {
        T::Category(c) => cat_color(th, &d, d.cats.iter().position(|x| x == c)),
        T::Tag(t) => tag_color(&app.store, t),
        T::Point(k) => {
            let i = app.files.iter().position(|f| f.key == *k);
            match i {
                Some(i) => point_color(th, &d, &app.store, k, d.cat_of[i]),
                None => th.muted,
            }
        }
        T::Link(a, b) => app.store.color(&target.key()).map(rgb).unwrap_or_else(|| {
            let _ = (a, b);
            th.muted
        }),
        T::Folder(_) => app.store.color(&target.key()).map(rgb).unwrap_or(th.muted),
    };
    app.dialog = Some(Dialog::Color { target, color: cur, started: false });
}

fn chip_text_color(th: &Theme) -> Color32 {
    th.text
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

pub fn apply_theme(ctx: &egui::Context, def: &crate::theme::ThemeDef) {
    ctx.set_theme(if def.dark { egui::ThemePreference::Dark } else { egui::ThemePreference::Light });
    apply_theme_with(ctx, &theme_of(def));
}

/// Applies a (possibly half-way blended) set of colors; used every frame while the theme fades.
pub fn apply_theme_with(ctx: &egui::Context, th: &Theme) {
    let dark = th.dark;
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
    v.widgets.hovered.weak_bg_fill = if dark { crate::anim::lerp_color(th.panel, th.text, 0.1) } else { rgb(0xe0dccf) };
    v.widgets.hovered.bg_fill = v.widgets.hovered.weak_bg_fill;
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, crate::anim::lerp_color(th.muted, th.accent, th.neon.clamp(0.0, 1.0)));
    if th.neon > 0.0 {
        // glowing edges: borders lean toward the accent, and the focused/active widgets and popups get a soft halo
        let k = th.neon.clamp(0.0, 1.0);
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, crate::anim::lerp_color(th.line, th.accent, 0.18 * k));
        v.widgets.inactive.bg_stroke = Stroke::new(1.0, crate::anim::lerp_color(th.line, th.accent, 0.22 * k));
        v.window_stroke = Stroke::new(1.0, crate::anim::lerp_color(th.line, th.accent, 0.55 * k));
        v.window_shadow = egui::epaint::Shadow { offset: [0, 0], blur: 24, spread: 2, color: alpha(th.accent, 0.22 * k) };
        v.popup_shadow = v.window_shadow;
    }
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
    // every option is its own round pill; the chosen one is filled
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        for (v, label) in items {
            if chip(ui, th, label, *cur == *v, None).clicked() && *cur != *v {
                *cur = *v;
                changed = true;
            }
        }
    });
    changed
}

/// Right-click menus that stay open while you use them. egui's default closes a menu on ANY click, which is what shut
/// the whole menu when you clicked a text box or something inside a submenu. Here only a click outside the menu (and its
/// submenus) closes it; items that act call `ui.close()` themselves.
pub trait CtxMenu {
    fn ctx_menu(&self, add_contents: impl FnOnce(&mut Ui));
}

impl CtxMenu for egui::Response {
    fn ctx_menu(&self, add_contents: impl FnOnce(&mut Ui)) {
        use egui::containers::menu::MenuConfig;
        use egui::{Popup, PopupCloseBehavior, UiKind, UiStackInfo};
        let cfg = MenuConfig::new().close_behavior(PopupCloseBehavior::CloseOnClickOutside);
        Popup::context_menu(self)
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .info(UiStackInfo::new(UiKind::Menu).with_tag_value(MenuConfig::MENU_CONFIG_TAG, cfg))
            .show(add_contents);
    }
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
    crate::anim::publish(&ctx, &app.cfg.interp);
    let target = theme_of(&app.cfg.active_theme());
    let th = match app.theme_anim {
        Some((from, start)) => {
            let t = ((ctx.input(|i| i.time) - start) / (app.cfg.interp.duration_ms as f64 / 1000.0 * 0.7).max(0.15)) as f32;
            if t >= 1.0 {
                app.theme_anim = None;
                apply_theme_with(&ctx, &target);
                target
            } else {
                let th = Theme::lerp(&from, &target, crate::anim::ease(app.cfg.interp.curve, t).clamp(0.0, 1.0));
                apply_theme_with(&ctx, &th);
                ctx.request_repaint();
                th
            }
        }
        None => {
            // live edits in the theme manager show at once
            let key = format!("{:?}", app.cfg.theme);
            let seen: Option<String> = ctx.data(|d| d.get_temp(egui::Id::new("theme-key")));
            if seen.as_deref() != Some(key.as_str()) {
                ctx.data_mut(|d| d.insert_temp(egui::Id::new("theme-key"), key));
                ctx.set_theme(if target.dark { egui::ThemePreference::Dark } else { egui::ThemePreference::Light });
                apply_theme_with(&ctx, &target);
            }
            target
        }
    };
    if app.root.is_none() {
        egui::CentralPanel::default().frame(Frame::new().fill(th.bg)).show(ui, |ui| welcome(app, ui, &th));
        return;
    }

    chrome(app, ui, &th, 0, &mut |app, ui| dock::show(app, ui, &th));
}

/// What every window has: the menu bar, the dock area and the status bar. `win` is 0 for the main window.
pub fn chrome(app: &mut App, ui: &mut Ui, th: &Theme, win: u64, body: &mut dyn FnMut(&mut App, &mut Ui)) {
    let ctx = ui.ctx().clone();
    let (rect, focused) = ctx.input(|i| (i.viewport().inner_rect, i.viewport().focused));
    if let Some(r) = rect {
        match app.win_rects.iter_mut().find(|(id, _)| *id == win) {
            Some(e) => e.1 = r,
            None => app.win_rects.push((win, r)),
        }
    }
    if focused.unwrap_or(win == 0) {
        app.focus_win = win;
    }
    shortcuts(app, &ctx);
    egui::Panel::top(egui::Id::new(("menubar", win)))
        .resizable(false)
        .exact_size(32.0)
        .frame(Frame::new().fill(th.panel).inner_margin(Margin::symmetric(8, 2)))
        .show(ui, |ui| menu::menu_bar(app, ui, th));
    if app.cfg.show_status {
        egui::Panel::bottom(egui::Id::new(("status", win)))
            .resizable(false)
            .exact_size(26.0)
            .frame(Frame::new().fill(th.bg).inner_margin(Margin::symmetric(14, 3)))
            .show(ui, |ui| status_bar(app, ui, th));
    }
    egui::CentralPanel::default().frame(Frame::new().fill(th.bg).inner_margin(Margin::same(2))).show(ui, |ui| body(app, ui));

    // a tab is being carried over this window from another one: show where it will land
    if let Some((_, src, sp)) = app.tab_drag {
        let mine = app.win_rects.iter().find(|(id, _)| *id == win).map(|r| r.1);
        if src != win && mine.is_some_and(|r| r.contains(sp)) {
            let p = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new(("drop-hint", win))));
            let r = ctx.content_rect().shrink(4.0);
            p.rect_filled(r, 12.0, alpha(th.accent, 0.10));
            p.rect_stroke(r, 12.0, Stroke::new(3.0, th.accent), StrokeKind::Inside);
            p.text(r.center(), Align2::CENTER_CENTER, "Drop the tab here", FontId::proportional(18.0), th.accent);
        }
        ctx.request_repaint();
    }
    if app.focus_win == win {
        dialogs::draw(app, &ctx, th);
    }
}

/// Folder that a new file should go to: the selected folder, else the folder of the selected file.
pub fn default_folder(app: &App) -> String {
    app.sel_folder
        .clone()
        .or_else(|| app.sel_index().map(|i| app.files[i].folder.clone()))
        .unwrap_or_default()
}

pub fn open_new_file(app: &mut App, folder: Option<String>) {
    let folder = folder.unwrap_or_else(|| default_folder(app));
    app.dialog = Some(Dialog::NewFile { name: String::new(), folder, category: None, error: String::new() });
}

fn shortcuts(app: &mut App, ctx: &egui::Context) {
    let typing = ctx.egui_wants_keyboard_input();
    if ctx.input(|i| i.modifiers.command && i.key_pressed(Key::K)) {
        app.focus_search = true;
    }
    if typing || app.root.is_none() {
        return;
    }
    let (undo, redo, new) = ctx.input(|i| {
        let c = i.modifiers.command;
        (
            c && !i.modifiers.shift && i.key_pressed(Key::Z),
            c && (i.key_pressed(Key::Y) || (i.modifiers.shift && i.key_pressed(Key::Z))),
            c && i.key_pressed(Key::N),
        )
    });
    if undo {
        app.undo();
    }
    if redo {
        app.redo();
    }
    if new {
        open_new_file(app, None);
    }
    if ctx.input(|i| i.key_pressed(Key::Enter)) {
        app.open_selected(ctx);
    }
    if ctx.input(|i| i.key_pressed(Key::Escape)) {
        app.filters.tags.clear();
        app.filters.search.clear();
        app.dirty = true;
    }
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
            app.browse(false);
        }
        ui.add_space(10.0);
        ui.label(RichText::new("or drop a folder onto this window, or type its path:").size(13.0).color(th.muted));
        ui.add_space(6.0);
        let r = ui.add(egui::TextEdit::singleline(&mut app.root_input).desired_width(420.0).hint_text(r"C:\Users\you\Notes"));
        if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
            let p = std::path::PathBuf::from(app.root_input.trim());
            if p.is_dir() {
                app.set_root(p, false);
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
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(26.0, 26.0), Sense::hover());
        let p = ui.painter();
        p.rect_stroke(r.shrink(1.5), 5.0, Stroke::new(2.0, th.accent), StrokeKind::Inside);
        for (k, w) in [(8.0, 12.0), (13.0, 12.0), (18.0, 7.0)] {
            p.line_segment([pos2(r.left() + 7.0, r.top() + k), pos2(r.left() + 7.0 + w, r.top() + k)], Stroke::new(2.0, th.accent));
        }
        ui.label(RichText::new("TxtDeck").size(21.0).strong());
    });

    // connected folders
    caption(ui, th, "CONNECTED FOLDERS");
    let mounts = app.mounts.clone();
    let mut remove: Option<String> = None;
    for m in &mounts.0 {
        let path = m.path.to_string_lossy().to_string();
        Frame::new().fill(th.bg).stroke(Stroke::new(1.0, th.line)).corner_radius(8).inner_margin(Margin::symmetric(8, 5)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let tag = if m.primary { "main · " } else { "" };
                ui.label(RichText::new(format!("{tag}{}", shorten(&path, 24))).monospace().size(11.5).color(th.muted)).on_hover_text(&path);
                if !m.primary {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.add(Button::new(RichText::new("×").color(th.muted)).frame(false)).on_hover_text("Disconnect this folder").clicked() {
                            remove = Some(path.clone());
                        }
                    });
                }
            });
        });
    }
    if let Some(p) = remove {
        app.remove_mount(&p);
    }
    #[cfg(windows)]
    if ui.add(Button::new("+ Add a folder").min_size(vec2(ui.available_width(), 30.0))).clicked() {
        app.browse(true);
    }
    ui.add_space(4.0);
    caption(ui, th, "FOLDERS");
    egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        let d = app.derived.clone();
        let total = app.files.len();
        if side_row(ui, th, "All files", total, 0, app.filters.folder.is_none()).clicked() {
            app.filters.folder = None;
            app.sel_folder = Some(String::new());
            app.dirty = true;
        }
        for (path, count) in &d.folders {
            let depth = path.matches('/').count();
            let name = path.rsplit('/').next().unwrap_or(path);
            let sel = app.filters.folder.as_deref() == Some(path.as_str());
            let resp = side_row(ui, th, name, *count, depth, sel);
            if resp.clicked() {
                app.filters.folder = if sel { None } else { Some(path.clone()) };
                app.sel_folder = Some(path.clone());
                app.dirty = true;
            }
            resp.ctx_menu(|ui| folder_menu(app, ui, path));
        }
    });
}

/// Right-click menu of a folder (sidebar, list, cloud).
pub fn folder_menu(app: &mut App, ui: &mut Ui, path: &str) {
    if ui.button("New file here…").clicked() {
        open_new_file(app, Some(path.to_string()));
        ui.close();
    }
    if ui.button("New folder here…").clicked() {
        app.dialog = Some(Dialog::NewFolder { name: String::new(), parent: path.to_string(), error: String::new() });
        ui.close();
    }
    if !app.mounts.is_base(path) && ui.button("Rename…").clicked() {
        let name = path.rsplit('/').next().unwrap_or(path).to_string();
        app.dialog = Some(Dialog::Rename { kind: crate::RenameKind::Folder, target: path.to_string(), name, error: String::new() });
        ui.close();
    }
    if !app.mounts.is_base(path) {
        ui.separator();
        if ui.button(RichText::new("Delete folder…").color(th_danger(ui))).clicked() {
            app.dialog = Some(Dialog::DeleteFolder { path: path.to_string() });
            ui.close();
        }
    }
}

fn th_danger(ui: &Ui) -> Color32 {
    if ui.visuals().dark_mode { rgb(0xff8a7a) } else { rgb(0xb3321f) }
}

/// Right-click menu of a file (list, cloud).
// ---------------------------------------------------------------------------------------------
// Central area
// ---------------------------------------------------------------------------------------------

fn filters_tab(app: &mut App, ui: &mut Ui, th: &Theme) {
    let id = egui::Id::new("search_box");
    let r = ui.add(
        egui::TextEdit::singleline(&mut app.filters.search)
            .id(id)
            .desired_width(ui.available_width().min(620.0))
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
    ui.add_space(6.0);
    egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| filter_chips(app, ui, th));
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
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
        if chip(ui, th, "All", app.filters.categories.is_empty(), None).clicked() {
            app.filters.categories.clear();
            app.dirty = true;
        }
        let active = app.filters.categories.clone();
        for (i, c) in d.cats.iter().enumerate() {
            // top-level categories always; sub-categories while their parent is chosen
            let show = match c.rsplit_once('/') {
                None => true,
                Some((parent, _)) => active.iter().any(|a| a == parent || a.starts_with(&format!("{parent}/"))),
            };
            if !show {
                continue;
            }
            let label = c.rsplit('/').next().unwrap_or(c);
            let on = active.iter().any(|a| a == c);
            if chip(ui, th, label, on, Some(cat_color(th, &d, Some(i)))).clicked() {
                app.filters.toggle_category(c);
                app.dirty = true;
            }
        }
    });
    if d.tags.is_empty() {
        return;
    }
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
        ui.label(RichText::new("Light up tags").size(12.0).color(th.muted));
        let limit = if app.show_all_tags { usize::MAX } else { 16 };
        for (t, n) in d.tags.iter().take(limit) {
            let active = app.filters.has_tag(t);
            let resp = chip(ui, th, &format!("#{t}  {n}"), active, Some(tag_color(&app.store, t)));
            if resp.clicked() {
                app.filters.toggle_tag(t);
                app.dirty = true;
            }
            resp.ctx_menu(|ui| tag_menu(app, ui, th, t));
        }
        if d.tags.len() > 16 && ui.add(Button::new(if app.show_all_tags { "fewer" } else { "more…" }).frame(false)).clicked() {
            app.show_all_tags = !app.show_all_tags;
        }
        if !app.filters.tags.is_empty() && ui.add(Button::new(RichText::new("Clear").color(th.accent)).frame(false)).clicked() {
            app.filters.tags.clear();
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
                    let meta = app.store.meta(&f.key);
                    let tags: Vec<&str> = meta.map(|m| m.tags.iter().map(String::as_str).collect()).unwrap_or_default();
                    let cat = meta.and_then(|m| m.category.as_deref());
                    let tag_rects = paint_card(
                        ui,
                        th,
                        rect,
                        &resp,
                        CardData {
                            f,
                            tag_cols: tags.iter().map(|t| tag_color(&app.store, t)).collect(),
                            tags,
                            cat,
                            cat_color: cat_color(th, &d, d.cat_of[i]),
                            selected,
                            lit: d.lit[i],
                            tag_active: !app.filters.tags.is_empty(),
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
                    let rel = files[i].rel.clone();
                    resp.ctx_menu(|ui| item_menu(app, ui, th, &rel));
                    for (tr, t) in tag_rects {
                        let tr_resp = ui.interact(tr, egui::Id::new(("card-tag", files[i].key.as_str(), t.as_str())), Sense::click());
                        if tr_resp.clicked() {
                            app.filters.toggle_tag(&t);
                            app.dirty = true;
                        }
                        tr_resp.ctx_menu(|ui| tag_menu(app, ui, th, &t));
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
    tag_cols: Vec<Color32>,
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

fn paint_card(ui: &mut Ui, th: &Theme, rect: Rect, resp: &egui::Response, c: CardData) -> Vec<(Rect, String)> {
    let mut tag_rects: Vec<(Rect, String)> = Vec::new();
    let ctx = ui.ctx().clone();
    let cid = egui::Id::new(("card", c.f.key.as_str()));
    let fade = crate::anim::tween(&ctx, cid.with("fade"), if c.tag_active && !c.lit { 0.28 } else { 1.0 });
    let col = |x: Color32| x.gamma_multiply(fade);
    let p = ui.painter_at(rect);
    let hv = crate::anim::tween(&ctx, cid.with("hover"), resp.hovered() as i32 as f32);
    let sv = crate::anim::tween(&ctx, cid.with("sel"), (c.selected || (c.tag_active && c.lit)) as i32 as f32);
    let border = crate::anim::lerp_color(crate::anim::lerp_color(th.line, th.muted, hv), th.accent, sv);
    let cat_c = crate::anim::tween_color(&ctx, cid.with("cat"), c.cat_color);
    let c = CardData { cat_color: cat_c, ..c };
    p.rect_filled(rect, 12.0, col(th.card));
    p.rect_stroke(rect, 12.0, Stroke::new(1.2 + 0.6 * sv, col(border)), StrokeKind::Inside);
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
    for (k, t) in c.tags.iter().enumerate().take(6) {
        let tc = c.tag_cols.get(k).copied().unwrap_or(th.text);
        let g = p.layout_no_wrap(format!("#{t}"), FontId::proportional(11.0), col(tc));
        let tw = g.size().x + 14.0;
        if tx + tw > x0 + w - if c.broken > 0 { 74.0 } else { 0.0 } {
            break;
        }
        let tr = Rect::from_min_size(pos2(tx, ty), vec2(tw, 20.0));
        p.rect_filled(tr, 5.0, col(alpha(tc, if th.dark { 0.16 } else { 0.14 })));
        p.galley(pos2(tx + 7.0, ty + 3.0), g, tc);
        tag_rects.push((tr, t.to_string()));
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
    tag_rects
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
    let key = f.key.clone();

    egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        caption(ui, th, "SELECTED");
        ui.label(RichText::new(&f.stem).size(21.0).strong());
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

        // category (and sub-category)
        caption(ui, th, "CATEGORY");
        let current = app.store.meta(&key).and_then(|m| m.category.clone());
        let mut new_choice: Option<Option<String>> = None;
        egui::ComboBox::from_id_salt("category")
            .width(ui.available_width())
            .selected_text(current.clone().unwrap_or_else(|| "None".into()))
            .show_ui(ui, |ui| {
                if ui.selectable_label(current.is_none(), "None").clicked() {
                    new_choice = Some(None);
                }
                for c in &d.cats {
                    let depth = c.matches('/').count();
                    let name = c.rsplit('/').next().unwrap_or(c);
                    let text = format!("{}{}", "      ".repeat(depth), name);
                    if ui.selectable_label(current.as_deref() == Some(c.as_str()), text).clicked() {
                        new_choice = Some(Some(c.clone()));
                    }
                }
            });
        let r = ui.add(egui::TextEdit::singleline(&mut app.new_cat).desired_width(f32::INFINITY).hint_text("New category… use / for a sub-category (Enter)"));
        if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) && !app.new_cat.trim().is_empty() {
            new_choice = Some(Some(app.new_cat.trim().to_string()));
            app.new_cat.clear();
        }
        if let Some(c) = new_choice {
            app.checkpoint("change category", &[]);
            let c = c.map(|c| c.split('/').map(str::trim).filter(|p| !p.is_empty()).collect::<Vec<_>>().join("/"));
            app.store.set_category(&key, c.filter(|c| !c.is_empty()));
            app.mark_store_changed();
        }

        // tags: a dropdown of every tag (checkboxes) with a new-tag box, then only this file's own tags as chips
        caption(ui, th, "TAGS");
        let mine: Vec<String> = app.store.meta(&key).map(|m| m.tags.iter().cloned().collect()).unwrap_or_default();
        let mut remove: Option<String> = None;
        let mut light: Option<String> = None;
        let mut add: Option<String> = None;
        egui::ComboBox::from_id_salt("tags_dd")
            .width(ui.available_width())
            .selected_text(if mine.is_empty() { "None".to_string() } else { format!("{} selected", mine.len()) })
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show_ui(ui, |ui| {
                ui.set_min_width(220.0);
                let r = ui.add(egui::TextEdit::singleline(&mut app.new_tag).desired_width(f32::INFINITY).hint_text("New tag… (Enter)"));
                if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) && !app.new_tag.trim().is_empty() {
                    add = Some(app.new_tag.clone());
                    app.new_tag.clear();
                    r.request_focus();
                }
                ui.separator();
                egui::ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
                    for (t, n) in d.tags.iter() {
                        let mut on = mine.contains(t);
                        let was = on;
                        ui.horizontal(|ui| {
                            let (rc, _) = ui.allocate_exact_size(vec2(10.0, 18.0), Sense::hover());
                            ui.painter().circle_filled(rc.center(), 4.0, tag_color(&app.store, t));
                            ui.checkbox(&mut on, format!("#{t}  ({n})"));
                        });
                        if on && !was {
                            add = Some(t.clone());
                        } else if !on && was {
                            remove = Some(t.clone());
                        }
                    }
                });
            });
        if mine.is_empty() {
            ui.label(RichText::new("No tags on this file.").size(12.5).color(th.muted));
        } else {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(4.0, 6.0);
                for t in &mine {
                    let active = app.filters.has_tag(t);
                    let cr = chip(ui, th, &format!("#{t}"), active, Some(tag_color(&app.store, t)));
                    if cr.clicked() {
                        light = Some(t.clone());
                    }
                    cr.ctx_menu(|ui| tag_menu(app, ui, th, t));
                }
            });
        }
        if let Some(t) = add {
            app.checkpoint("add tag", &[]);
            if app.store.add_tag(&key, &t) {
                app.mark_store_changed();
            } else {
                app.undo.pop();
            }
        }
        if let Some(t) = remove {
            app.checkpoint("remove tag", &[]);
            app.store.remove_tag(&key, &t);
            app.mark_store_changed();
        }
        if let Some(t) = light {
            app.filters.toggle_tag(&t);
            app.dirty = true;
        }

        // links: the ones the app wrote at the top of the file can be removed here
        let block = app.block_links(i);
        let mut go: Option<String> = None;
        let mut unlink: Option<String> = None;
        caption(ui, th, "LINKS TO");
        for &j in &graph.out[i] {
            let target = model::link_text_for(&files[j], &files);
            let in_block = block.iter().any(|b| b.eq_ignore_ascii_case(&target) || model::norm_link(b) == model::norm_link(&target));
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                if ui.add(Button::new(RichText::new(format!("[[{}]]", files[j].stem)).monospace().size(12.5)).frame(false)).clicked() {
                    go = Some(files[j].rel.clone());
                }
                if in_block && ui.add(Button::new(RichText::new("×").color(th.muted)).frame(false)).on_hover_text("Remove this link from the top of the file").clicked() {
                    let t = block.iter().find(|b| model::norm_link(b) == model::norm_link(&target)).cloned().unwrap_or(target.clone());
                    unlink = Some(t);
                }
            });
        }
        for b in &graph.broken[i] {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.label(RichText::new(format!("[[{b}]]")).monospace().size(12.5).color(th.danger));
                ui.label(RichText::new("missing").size(12.0).color(th.danger));
                if block.contains(b) && ui.add(Button::new(RichText::new("×").color(th.muted)).frame(false)).clicked() {
                    unlink = Some(b.clone());
                }
            });
        }
        if graph.out[i].is_empty() && graph.broken[i].is_empty() {
            ui.label(RichText::new("No outgoing links").size(12.5).color(th.muted));
        }
        // add a link from this file to another
        let r = ui.add(egui::TextEdit::singleline(&mut app.link_query).desired_width(f32::INFINITY).hint_text("Link to a file… start typing a name"));
        let _ = r;
        let q = app.link_query.trim().to_lowercase();
        if !q.is_empty() {
            let hits: Vec<usize> = (0..files.len())
                .filter(|&j| j != i && !graph.out[i].contains(&j) && files[j].name.to_lowercase().contains(&q))
                .take(6)
                .collect();
            for j in hits {
                if ui.add(Button::new(RichText::new(format!("+ {}", files[j].rel)).size(12.5)).frame(false)).clicked() {
                    app.add_link(i, j);
                    app.link_query.clear();
                }
            }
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
        if let Some(t) = unlink {
            app.remove_link(i, &t);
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
        ui.add_space(6.0);
        if ui.add(Button::new(RichText::new("Delete file…").color(th.danger)).min_size(vec2(ui.available_width(), 32.0))).clicked() {
            app.dialog = Some(Dialog::ConfirmDelete { rel: f.rel.clone() });
        }
    });
}

