//! Free docking: every panel and view is a tab that can be dragged next to, above or below any other,
//! torn off into a floating window, closed, and brought back from the Window menu.

use super::{cloud_view, detail, list, sidebar, Theme};
use crate::{App, SortKey};
use eframe::egui::{self, Color32, CornerRadius, Frame, Margin, Pos2, RichText, Stroke, Ui, ViewportBuilder, ViewportId, WidgetText};
use egui_dock::{DockArea, DockState, NodeIndex, Style, Surface, TabViewer};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tab {
    Folders,
    Filters,
    Details,
    Cards,
    Cloud,
    List,
    Manager,
}

pub const ALL_TABS: [Tab; 7] = [Tab::Folders, Tab::Filters, Tab::Cards, Tab::Cloud, Tab::List, Tab::Details, Tab::Manager];

impl Tab {
    pub fn title(self) -> &'static str {
        match self {
            Tab::Folders => "Folders",
            Tab::Filters => "Search & filters",
            Tab::Details => "Details",
            Tab::Cards => "Cards",
            Tab::Cloud => "Cloud",
            Tab::List => "List",
            Tab::Manager => "Tags & categories",
        }
    }
}

/// Folders on the left, the three views in the middle, details on the right; search and filters above the views.
pub fn default_dock() -> DockState<Tab> {
    let mut views = vec![Tab::Cloud, Tab::Cards, Tab::List];
    #[cfg(debug_assertions)]
    if let Ok(v) = std::env::var("TXTDECK_FIRST_TAB") {
        views.sort_by_key(|t| if t.title() == v { 0 } else { 1 });
    }
    let mut dock = DockState::new(views);
    let s = dock.main_surface_mut();
    let [main, _] = s.split_right(NodeIndex::root(), 0.76, vec![Tab::Details]);
    let [main, _] = s.split_above(main, 0.2, vec![Tab::Filters]);
    let _ = main;
    let [_, _] = s.split_left(NodeIndex::root(), 0.2, vec![Tab::Folders]);
    #[cfg(debug_assertions)]
    if std::env::var("TXTDECK_SHOW_MANAGER").is_ok() {
        dock.main_surface_mut().push_to_focused_leaf(Tab::Manager);
    }
    dock
}

/// A real operating-system window holding its own dock of tabs.
pub struct Win {
    pub id: u64,
    pub dock: DockState<Tab>,
    /// Where and how big it opened (never changes after creation, so the window is not pushed around).
    pub spawn_pos: Option<[f32; 2]>,
    pub spawn_size: [f32; 2],
    /// Where it is now (saved for next time).
    pub pos: Option<[f32; 2]>,
    pub size: [f32; 2],
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct WinCfg {
    pub dock: DockState<Tab>,
    pub pos: Option<[f32; 2]>,
    pub size: [f32; 2],
}

pub enum Cmd {
    Close(Tab),
    Open(Tab),
    NewWindow(Tab, Option<Pos2>),
    ToMain(Tab),
    ToWindow(Tab, u64),
}

fn default_size(t: Tab) -> [f32; 2] {
    match t {
        Tab::Cloud | Tab::Cards | Tab::List => [960.0, 680.0],
        Tab::Details => [400.0, 720.0],
        Tab::Folders => [320.0, 720.0],
        Tab::Filters => [760.0, 300.0],
        Tab::Manager => [460.0, 680.0],
    }
}

pub fn windows_from_cfg(cfg: &[WinCfg], main: &DockState<Tab>) -> Vec<Win> {
    let mut seen: Vec<Tab> = main.iter_all_tabs().map(|(_, t)| *t).collect();
    let mut out = Vec::new();
    for (n, w) in cfg.iter().enumerate() {
        let mut dock = w.dock.clone();
        dock.retain_tabs(|t| !seen.contains(t));
        let tabs: Vec<Tab> = dock.iter_all_tabs().map(|(_, t)| *t).collect();
        if tabs.is_empty() {
            continue;
        }
        seen.extend(tabs);
        // a position that is far off any screen (a minimized window reports one) is forgotten
        let pos = w.pos.filter(|p| p[0] > -4000.0 && p[1] > -4000.0 && p[0] < 20000.0 && p[1] < 20000.0);
        let size = [w.size[0].clamp(300.0, 4000.0), w.size[1].clamp(220.0, 4000.0)];
        out.push(Win { id: n as u64 + 1, dock, spawn_pos: pos, spawn_size: size, pos, size });
    }
    out
}

fn find_in(app: &App, t: Tab) -> bool {
    app.dock.as_ref().is_some_and(|d| d.find_tab(&t).is_some()) || app.windows.iter().any(|w| w.dock.find_tab(&t).is_some())
}

/// Is this tab open in the main window or any other window?
pub fn tab_open(app: &App, t: Tab) -> bool {
    find_in(app, t)
}

fn take_tab(app: &mut App, t: Tab) -> bool {
    if let Some(d) = app.dock.as_mut() {
        if let Some(path) = d.find_tab(&t) {
            d.remove_tab(path);
            return true;
        }
    }
    for w in app.windows.iter_mut() {
        if let Some(path) = w.dock.find_tab(&t) {
            w.dock.remove_tab(path);
            return true;
        }
    }
    false
}

/// Window menu: close the tab wherever it is, or bring it back into the main window.
pub fn toggle_tab(app: &mut App, t: Tab) {
    if take_tab(app, t) {
        return;
    }
    app.dock.get_or_insert_with(default_dock).push_to_focused_leaf(t);
}

/// Where the main window is on the screen, and how big the screen is.
#[derive(Clone, Copy)]
struct Origin {
    min: Pos2,
    monitor: egui::Vec2,
}

/// `pos` is a screen position (None = near the main window); the window is kept inside the screen.
fn new_window(app: &mut App, tab: Tab, pos: Option<Pos2>, o: Origin) {
    app.next_win += 1;
    let size = default_size(tab);
    let n = app.windows.len() as f32;
    let abs = pos.map(|p| p - egui::vec2(60.0, 18.0)).unwrap_or(Pos2::new(o.min.x + 140.0 + 30.0 * n, o.min.y + 110.0 + 30.0 * n));
    let mut p = [abs.x, abs.y];
    if o.monitor.x > 400.0 && o.monitor.y > 300.0 {
        p[0] = p[0].clamp(0.0, (o.monitor.x - size[0]).max(0.0));
        p[1] = p[1].clamp(0.0, (o.monitor.y - size[1]).max(0.0));
    }
    let spawn_pos = Some(p);
    log::info!(target: "txtdeck", "new window {} for {:?} at {:?} size {:?} (main at {:?}, screen {:?})", app.next_win, tab, p, size, o.min, o.monitor);
    app.windows.push(Win { id: app.next_win, dock: DockState::new(vec![tab]), spawn_pos, spawn_size: size, pos: spawn_pos, size });
}

fn apply_cmds(app: &mut App, o: Origin) {
    for c in std::mem::take(&mut app.dock_cmds) {
        match c {
            Cmd::NewWindow(t, pos) => {
                if take_tab(app, t) {
                    new_window(app, t, pos, o);
                }
            }
            Cmd::Close(t) => {
                take_tab(app, t);
            }
            Cmd::Open(t) => {
                let main = app.dock.get_or_insert_with(default_dock);
                if let Some(p) = main.find_tab(&t) {
                    let _ = main.set_active_tab(p);
                } else if let Some(w) = app.windows.iter_mut().find(|w| w.dock.find_tab(&t).is_some()) {
                    if let Some(p) = w.dock.find_tab(&t) {
                        let _ = w.dock.set_active_tab(p);
                    }
                } else {
                    main.push_to_focused_leaf(t);
                }
            }
            Cmd::ToMain(t) => {
                if take_tab(app, t) {
                    app.dock.get_or_insert_with(default_dock).push_to_focused_leaf(t);
                }
            }
            Cmd::ToWindow(t, id) => {
                if app.windows.iter().any(|w| w.id == id) && take_tab(app, t) {
                    if let Some(w) = app.windows.iter_mut().find(|w| w.id == id) {
                        w.dock.push_to_focused_leaf(t);
                    }
                }
            }
        }
    }
}

/// Tabs that egui_dock tore into its own floating panels become real windows instead.
fn harvest(dock: &mut DockState<Tab>) -> Vec<(Vec<Tab>, Option<Pos2>)> {
    let idx: Vec<_> = dock.iter_surfaces_indexed().filter(|(i, s)| !i.is_main() && matches!(s, Surface::Window(..))).map(|(i, _)| i).collect();
    let mut out = Vec::new();
    for i in idx.into_iter().rev() {
        if let Some(Surface::Window(tree, state)) = dock.remove_surface(i) {
            let tabs: Vec<Tab> = tree.tabs().copied().collect();
            if !tabs.is_empty() {
                out.push((tabs, Some(state.rect().min)));
            }
        }
    }
    out
}

struct Viewer<'a> {
    app: &'a mut App,
    th: &'a Theme,
    /// 0 = the main window
    win_id: u64,
}

impl TabViewer for Viewer<'_> {
    type Tab = Tab;

    fn id(&mut self, tab: &mut Tab) -> egui::Id {
        egui::Id::new(("txtdeck-tab", *tab as u8))
    }

    fn title(&mut self, tab: &mut Tab) -> WidgetText {
        tab.title().into()
    }

    fn scroll_bars(&self, _tab: &Tab) -> [bool; 2] {
        [false, false]
    }

    fn context_menu(&mut self, ui: &mut Ui, tab: &mut Tab, _path: egui_dock::NodePath) {
        if ui.button("Close tab").clicked() {
            self.app.dock_cmds.push(Cmd::Close(*tab));
            ui.close();
        }
        ui.separator();
        if ui.button("Move to a new window").clicked() {
            self.app.dock_cmds.push(Cmd::NewWindow(*tab, None));
            ui.close();
        }
        if self.win_id != 0 && ui.button("Move to the main window").clicked() {
            self.app.dock_cmds.push(Cmd::ToMain(*tab));
            ui.close();
        }
        for (id, title) in self.app.win_list.clone() {
            if id != self.win_id && ui.button(format!("Move to {title}")).clicked() {
                self.app.dock_cmds.push(Cmd::ToWindow(*tab, id));
                ui.close();
            }
        }
    }

    /// Carry a tab over to another window: let go of it over that window and it docks there;
    /// let go of it over no window at all and it becomes a window of its own.
    fn on_tab_button(&mut self, tab: &mut Tab, response: &egui::Response) {
        let ctx = &response.ctx;
        let origin = ctx.input(|i| i.viewport().inner_rect).map(|r| r.min).unwrap_or(Pos2::ZERO);
        let here = |p: Pos2| origin + p.to_vec2();
        if response.dragged() {
            if let Some(p) = ctx.input(|i| i.pointer.latest_pos()) {
                self.app.tab_drag = Some((*tab, self.win_id, here(p)));
            }
            ctx.request_repaint();
        }
        if response.drag_stopped() {
            let screen = ctx.input(|i| i.pointer.latest_pos()).map(here).or(self.app.tab_drag.map(|d| d.2));
            self.app.tab_drag = None;
            let Some(sp) = screen else { return };
            let own = self.app.win_rects.iter().find(|(id, _)| *id == self.win_id).map(|r| r.1);
            if own.is_some_and(|r| r.contains(sp)) {
                return; // dropped inside its own window: the dock sorts that out
            }
            let target = self
                .app
                .win_rects
                .iter()
                .filter(|(id, r)| *id != self.win_id && *id != 0 && r.contains(sp))
                .map(|(id, _)| *id)
                .next()
                .or_else(|| (self.win_id != 0 && self.app.win_rects.iter().any(|(id, r)| *id == 0 && r.contains(sp))).then_some(0));
            self.app.dock_cmds.push(match target {
                Some(0) => Cmd::ToMain(*tab),
                Some(id) => Cmd::ToWindow(*tab, id),
                None => Cmd::NewWindow(*tab, Some(sp)),
            });
        }
    }

    fn ui(&mut self, ui: &mut Ui, tab: &mut Tab) {
        let (app, th) = (&mut *self.app, self.th);
        // a tab that has just opened or come to the front fades in
        let k = crate::anim::fade_in(ui.ctx(), egui::Id::new(("tab-fade", *tab as u8)));
        ui.set_opacity(0.25 + 0.75 * k);
        match tab {
            Tab::Folders => sidebar(app, ui, th),
            Tab::Filters => super::filters_tab(app, ui, th),
            Tab::Details => {
                // the panel's content fades in whenever a different file is selected
                let k = crate::anim::fade_in(ui.ctx(), egui::Id::new(("detail-fade", app.selected.clone())));
                ui.set_opacity((0.25 + 0.75 * k) * ui.opacity());
                detail(app, ui, th)
            }
            Tab::Cards => {
                cards_toolbar(app, ui, th);
                super::cards_view(app, ui, th);
            }
            Tab::Cloud => {
                cloud_view::cloud_view(app, ui, th);
            }
            Tab::List => {
                list_toolbar(app, ui, th);
                list::list_view(app, ui, th);
            }
            Tab::Manager => super::manager::manager(app, ui, th),
        }
    }
}

fn cards_toolbar(app: &mut App, ui: &mut Ui, th: &Theme) {
    ui.horizontal_wrapped(|ui| {
        let mut changed = false;
        for (k, label) in [(SortKey::Modified, "Modified"), (SortKey::Name, "Name"), (SortKey::Size, "Size")] {
            let active = app.cfg.sort_key == k;
            let arrow = if active { if app.cfg.sort_desc { " desc" } else { " asc" } } else { "" };
            if super::chip(ui, th, &format!("{label}{arrow}"), active, None).clicked() {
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
        ui.label(RichText::new(format!("{} of {} files", app.derived.cards.len(), app.files.len())).size(13.0).color(th.muted));
    });
    if app.cfg.show_activity {
        super::activity_strip(app, ui, th);
    } else {
        ui.add_space(4.0);
    }
}

fn list_toolbar(app: &mut App, ui: &mut Ui, th: &Theme) {
    ui.horizontal(|ui| {
        if super::chip(ui, th, "Collapse all", false, None).clicked() {
            let d = app.derived.clone();
            app.list_collapsed = d.folders.iter().map(|(p, _)| p.clone()).collect();
            app.list_collapsed.insert(String::new());
        }
        if super::chip(ui, th, "Expand all", false, None).clicked() {
            app.list_collapsed.clear();
        }
    });
    ui.add_space(4.0);
}

fn dock_style(th: &Theme, ui: &Ui) -> Style {
    let mut s = Style::from_egui(ui.style());
    let round = CornerRadius::same(7);
    s.dock_area_padding = Some(Margin::same(1));
    s.main_surface_border_stroke = Stroke::NONE;
    s.tab_bar.bg_fill = th.bg;
    s.tab_bar.hline_color = Color32::TRANSPARENT;
    s.tab_bar.height = 28.0;
    s.tab_bar.corner_radius = CornerRadius::ZERO;
    s.tab_bar.inner_margin = Margin::symmetric(2, 2);
    s.tab.spacing = 2.0;
    s.tab.hline_below_active_tab_name = false;
    for (st, active) in [
        (&mut s.tab.active, true),
        (&mut s.tab.focused, true),
        (&mut s.tab.active_with_kb_focus, true),
        (&mut s.tab.focused_with_kb_focus, true),
        (&mut s.tab.inactive, false),
        (&mut s.tab.inactive_with_kb_focus, false),
        (&mut s.tab.hovered, false),
    ] {
        st.corner_radius = round;
        st.outline_color = if active { th.accent } else { th.line };
        st.bg_fill = if active { th.accent } else { th.panel };
        st.text_color = if active { th.on_accent } else { th.text };
    }
    s.tab.hovered.bg_fill = th.card;
    s.tab.tab_body.bg_fill = th.bg;
    s.tab.tab_body.stroke = Stroke::new(1.0, th.line);
    s.tab.tab_body.corner_radius = CornerRadius::same(10);
    s.tab.tab_body.inner_margin = Margin::symmetric(6, 5);
    s.separator.color_idle = th.line;
    s.separator.color_hovered = th.accent;
    s.separator.color_dragged = th.accent;
    s.separator.width = 2.0;
    s.buttons.close_tab_color = th.muted;
    s.buttons.close_tab_active_color = th.on_accent;
    s.buttons.close_tab_bg_fill = Color32::TRANSPARENT;
    s.overlay.selection_color = Color32::from_rgba_unmultiplied(th.accent.r(), th.accent.g(), th.accent.b(), 70);
    s
}

fn show_dock(app: &mut App, dock: &mut DockState<Tab>, ui: &mut Ui, th: &Theme, win_id: u64) {
    let style = dock_style(th, ui);
    let mut viewer = Viewer { app, th, win_id };
    DockArea::new(dock)
        .id(egui::Id::new(("txtdeck-dock", win_id)))
        .style(style)
        .show_close_buttons(false)
        .show_add_buttons(false)
        .show_leaf_close_all_buttons(false)
        .show_leaf_collapse_buttons(false)
        .show_window_close_buttons(true)
        .show_window_collapse_buttons(false)
        .draggable_tabs(true)
        .show_inside(ui, &mut viewer);
}

fn show_window(app: &mut App, w: &mut Win, ctx: &egui::Context, th: &Theme, closed: &mut Vec<u64>) {
    let names: Vec<&str> = w.dock.iter_all_tabs().map(|(_, t)| t.title()).collect();
    let mut b = ViewportBuilder::default()
        .with_title(format!("{} - TxtDeck", names.join(", ")))
        .with_inner_size(w.spawn_size)
        .with_min_inner_size([300.0, 220.0])
        .with_icon(egui::IconData { rgba: include_bytes!("../../assets/icon64.rgba").to_vec(), width: 64, height: 64 });
    if let Some(p) = w.spawn_pos {
        b = b.with_position(p);
    }
    let id = ViewportId::from_hash_of(("txtdeck-win", w.id));
    let wid = w.id;
    // A new OS window is not ready for its first frame (Windows finishes creating it afterwards), and
    // nothing else would ask for another one while the app sits idle: keep repainting for a moment.
    let warm = ctx.data_mut(|d| {
        let n: &mut u32 = d.get_temp_mut_or_insert_with(egui::Id::new(("win-warm", wid)), || 0);
        *n += 1;
        *n
    });
    if warm < 40 {
        ctx.request_repaint_of(id);
        ctx.request_repaint();
        if warm == 2 || warm == 10 {
            ctx.send_viewport_cmd_to(id, egui::ViewportCommand::Visible(true));
        }
        if warm == 3 {
            if let Some(p) = w.spawn_pos {
                ctx.send_viewport_cmd_to(id, egui::ViewportCommand::OuterPosition(egui::pos2(p[0], p[1])));
            }
            ctx.send_viewport_cmd_to(id, egui::ViewportCommand::Focus);
        }
    }
    ctx.request_repaint_after(std::time::Duration::from_millis(500));
    ctx.show_viewport_immediate(id, b, |ui, _class| {
        let (close, outer, inner) = ui.ctx().input(|i| {
            let v = i.viewport();
            (v.close_requested(), v.outer_rect, v.inner_rect)
        });
        if close {
            // we decide what closing means: the tabs go home, and we simply stop showing the window
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::CancelClose);
            closed.push(wid);
        }
        if warm == 1 || warm == 5 || warm == 30 {
            let ppp = ui.ctx().pixels_per_point();
            log::info!(target: "txtdeck", "window {wid} frame {warm}: outer {outer:?} inner {inner:?} scale {ppp} close_requested {close}");
        }
        if let Some(r) = outer {
            w.pos = Some([r.min.x, r.min.y]);
        }
        if let Some(r) = inner {
            w.size = [r.width(), r.height()];
        }
        super::chrome(app, ui, th, wid, &mut |app, ui| show_dock(app, &mut w.dock, ui, th, wid));
    });
}

pub fn show(app: &mut App, ui: &mut Ui, th: &Theme) {
    let ctx = ui.ctx().clone();
    if app.dock_reset {
        app.dock = Some(default_dock());
        app.windows.clear();
        app.dock_reset = false;
    }
    let origin = ctx.input(|i| {
        let v = i.viewport();
        Origin { min: v.outer_rect.map(|r| r.min).unwrap_or(Pos2::ZERO), monitor: v.monitor_size.unwrap_or(egui::Vec2::ZERO) }
    });
    let mut dock = app.dock.take().unwrap_or_else(default_dock);
    if app.focus_search && !tab_open(app, Tab::Filters) && dock.find_tab(&Tab::Filters).is_none() {
        dock.push_to_focused_leaf(Tab::Filters);
    }
    app.win_list = app.windows.iter().map(|w| (w.id, format!("window {}", w.id))).collect();
    show_dock(app, &mut dock, ui, th, 0);

    // the other windows
    let mut wins = std::mem::take(&mut app.windows);
    let mut closed: Vec<u64> = Vec::new();
    for w in wins.iter_mut() {
        show_window(app, w, &ctx, th, &mut closed);
    }
    // a window that was closed (or emptied) hands its tabs back to the main window
    for w in wins.iter_mut() {
        let empty = w.dock.iter_all_tabs().next().is_none();
        if closed.contains(&w.id) {
            let tabs: Vec<Tab> = w.dock.iter_all_tabs().map(|(_, t)| *t).collect();
            for t in tabs {
                dock.push_to_first_leaf(t);
            }
        }
        if empty || closed.contains(&w.id) {
            w.dock = DockState::new(Vec::new());
        }
    }
    wins.retain(|w| w.dock.iter_all_tabs().next().is_some());
    app.win_rects.retain(|(id, _)| *id == 0 || wins.iter().any(|w| w.id == *id));
    if app.focus_win != 0 && !wins.iter().any(|w| w.id == app.focus_win) {
        app.focus_win = 0;
    }
    // tabs egui_dock floated inside a window become real windows
    let mut torn = harvest(&mut dock);
    for w in wins.iter_mut() {
        torn.extend(harvest(&mut w.dock));
    }
    app.dock = Some(dock);
    app.windows = wins;
    for (tabs, pos) in torn {
        for (n, t) in tabs.into_iter().enumerate() {
            let off = n as f32 * 24.0;
            new_window(app, t, pos.map(|p| origin.min + p.to_vec2() + egui::vec2(off, off)), origin);
        }
    }
    apply_cmds(app, origin);
    app.windows.retain(|w| w.dock.iter_all_tabs().next().is_some());

    // save the arrangement when it changed
    let snapshot = (app.dock.clone(), app.windows.iter().map(|w| (w.dock.clone(), w.pos, w.size)).collect::<Vec<_>>());
    if let Ok(now) = serde_json::to_string(&snapshot) {
        if app.dock_json != now {
            app.dock_json = now;
            app.cfg.dock = app.dock.clone();
            app.cfg.windows = app.windows.iter().map(|w| WinCfg { dock: w.dock.clone(), pos: w.pos, size: w.size }).collect();
            app.save_config();
        }
    }
}
