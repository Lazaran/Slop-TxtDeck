//! Free docking: every panel and view is a tab that can be dragged next to, above or below any other,
//! torn off into a floating window, closed, and brought back from the Window menu.

use super::{cloud_view, detail, list, sidebar, Theme};
use crate::{App, SortKey};
use eframe::egui::{self, Color32, CornerRadius, Margin, RichText, Stroke, Ui, WidgetText};
use egui_dock::{DockArea, DockState, NodeIndex, Style, TabViewer};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tab {
    Folders,
    Filters,
    Details,
    Cards,
    Cloud,
    List,
}

pub const ALL_TABS: [Tab; 6] = [Tab::Folders, Tab::Filters, Tab::Cards, Tab::Cloud, Tab::List, Tab::Details];

impl Tab {
    pub fn title(self) -> &'static str {
        match self {
            Tab::Folders => "Folders",
            Tab::Filters => "Search & filters",
            Tab::Details => "Details",
            Tab::Cards => "Cards",
            Tab::Cloud => "Cloud",
            Tab::List => "List",
        }
    }
}

/// Folders on the left, the three views in the middle, details on the right; search and filters above the views.
pub fn default_dock() -> DockState<Tab> {
    let mut dock = DockState::new(vec![Tab::Cloud, Tab::Cards, Tab::List]);
    let s = dock.main_surface_mut();
    let [main, _] = s.split_right(NodeIndex::root(), 0.76, vec![Tab::Details]);
    let [main, _] = s.split_above(main, 0.2, vec![Tab::Filters]);
    let _ = main;
    let [_, _] = s.split_left(NodeIndex::root(), 0.2, vec![Tab::Folders]);
    dock
}

pub fn is_open(dock: &DockState<Tab>, t: Tab) -> bool {
    dock.find_tab(&t).is_some()
}

pub fn toggle(dock: &mut DockState<Tab>, t: Tab) {
    if let Some(path) = dock.find_tab(&t) {
        dock.remove_tab(path);
    } else {
        dock.push_to_focused_leaf(t);
    }
}

pub fn open(dock: &mut DockState<Tab>, t: Tab) {
    if !is_open(dock, t) {
        dock.push_to_focused_leaf(t);
    }
}

struct Viewer<'a> {
    app: &'a mut App,
    th: &'a Theme,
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

    fn ui(&mut self, ui: &mut Ui, tab: &mut Tab) {
        let (app, th) = (&mut *self.app, self.th);
        match tab {
            Tab::Folders => sidebar(app, ui, th),
            Tab::Filters => super::filters_tab(app, ui, th),
            Tab::Details => detail(app, ui, th),
            Tab::Cards => {
                cards_toolbar(app, ui, th);
                super::cards_view(app, ui, th);
            }
            Tab::Cloud => {
                cloud_toolbar(app, ui, th);
                cloud_view::cloud_view(app, ui, th);
            }
            Tab::List => {
                list_toolbar(app, ui, th);
                list::list_view(app, ui, th);
            }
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

fn cloud_toolbar(app: &mut App, ui: &mut Ui, th: &Theme) {
    ui.horizontal(|ui| {
        let mut g = app.cfg.group_by;
        ui.label(RichText::new("Clouds by").size(12.0).color(th.muted));
        if super::segmented(ui, th, &mut g, &[(crate::GroupBy::Folder, "Folders"), (crate::GroupBy::Category, "Categories")]) {
            app.cfg.group_by = g;
            app.dirty = true;
            app.save_config();
        }
        if super::chip(ui, th, "Animation…", false, None).clicked() {
            app.dialog = Some(crate::Dialog::Interp);
        }
    });
    ui.add_space(4.0);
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
    let round = CornerRadius::same(99);
    s.dock_area_padding = Some(Margin::same(6));
    s.main_surface_border_stroke = Stroke::NONE;
    s.tab_bar.bg_fill = th.bg;
    s.tab_bar.hline_color = Color32::TRANSPARENT;
    s.tab_bar.height = 34.0;
    s.tab_bar.corner_radius = CornerRadius::ZERO;
    s.tab_bar.inner_margin = Margin::symmetric(6, 3);
    s.tab.spacing = 4.0;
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
    s.tab.tab_body.corner_radius = CornerRadius::same(14);
    s.tab.tab_body.inner_margin = Margin::symmetric(12, 10);
    s.separator.color_idle = th.line;
    s.separator.color_hovered = th.accent;
    s.separator.color_dragged = th.accent;
    s.separator.width = 3.0;
    s.buttons.close_tab_color = th.muted;
    s.buttons.close_tab_active_color = th.on_accent;
    s.buttons.close_tab_bg_fill = Color32::TRANSPARENT;
    s.overlay.selection_color = Color32::from_rgba_unmultiplied(th.accent.r(), th.accent.g(), th.accent.b(), 70);
    s
}

pub fn show(app: &mut App, ui: &mut Ui, th: &Theme) {
    let mut dock = app.dock.take().unwrap_or_else(default_dock);
    if app.dock_reset {
        dock = default_dock();
        app.dock_reset = false;
    }
    if app.focus_search {
        open(&mut dock, Tab::Filters);
    }
    let style = dock_style(th, ui);
    {
        let mut viewer = Viewer { app, th };
        DockArea::new(&mut dock)
            .style(style)
            .show_close_buttons(true)
            .show_add_buttons(false)
            .show_window_close_buttons(true)
            .show_window_collapse_buttons(false)
            .draggable_tabs(true)
            .show_inside(ui, &mut viewer);
    }
    // save the arrangement when it changed (compared as text, which is cheap for a handful of tabs)
    if let Ok(now) = serde_json::to_string(&dock) {
        if app.dock_json != now {
            app.dock_json = now;
            app.cfg.dock = Some(dock.clone());
            app.save_config();
        }
    }
    app.dock = Some(dock);
}
