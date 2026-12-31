//! The File / Edit / Preferences / Window bar.

use super::{open_new_file, Theme};
use crate::cloud;
use crate::model::{self, Editor};
use crate::{AfterOpen, App, Dialog, Pivot};
use eframe::egui::{self, Ui};

pub fn menu_bar(app: &mut App, ui: &mut Ui, th: &Theme) {
    let _ = th;
    egui::MenuBar::new().ui(ui, |ui| {
        ui.menu_button("File", |ui| file_menu(app, ui));
        ui.menu_button("Edit", |ui| edit_menu(app, ui));
        ui.menu_button("Preferences", |ui| prefs_menu(app, ui));
        ui.menu_button("Window", |ui| window_menu(app, ui));
    });
}

fn file_menu(app: &mut App, ui: &mut Ui) {
    let has_sel = app.sel_index().is_some();
    if ui.add(egui::Button::new("New file…").shortcut_text("Ctrl+N")).clicked() {
        open_new_file(app, None);
        ui.close();
    }
    if ui.button("New folder…").clicked() {
        let parent = super::default_folder(app);
        app.dialog = Some(Dialog::NewFolder { name: String::new(), parent, error: String::new() });
        ui.close();
    }
    ui.separator();
    if ui.add_enabled(has_sel, egui::Button::new("Open selected file").shortcut_text("Enter")).clicked() {
        let ctx = ui.ctx().clone();
        app.open_selected(&ctx);
        ui.close();
    }
    if ui.add_enabled(has_sel, egui::Button::new("Show in folder")).clicked() {
        if let Some(i) = app.sel_index() {
            if let Err(e) = model::reveal(&app.files[i].abs) {
                app.status = format!("Could not open the folder: {e}");
            }
        }
        ui.close();
    }
    if ui.add_enabled(has_sel, egui::Button::new("Copy path")).clicked() {
        if let Some(i) = app.sel_index() {
            let p = app.files[i].abs.to_string_lossy().to_string();
            ui.ctx().copy_text(p);
        }
        ui.close();
    }
    if ui.add_enabled(has_sel, egui::Button::new("Delete file…")).clicked() {
        if let Some(rel) = app.selected.clone() {
            app.dialog = Some(Dialog::ConfirmDelete { rel });
        }
        ui.close();
    }
    ui.separator();
    #[cfg(windows)]
    {
        if ui.button("Add a folder…").clicked() {
            app.browse(true);
            ui.close();
        }
        if ui.button("Change main folder…").clicked() {
            app.browse(false);
            ui.close();
        }
    }
    #[cfg(not(windows))]
    ui.label("Drop a folder on the window to connect it");
    let extras = app.cfg.extra_roots.clone();
    if !extras.is_empty() {
        ui.menu_button("Disconnect a folder", |ui| {
            for e in extras {
                if ui.button(&e).clicked() {
                    app.remove_mount(&e);
                    ui.close();
                }
            }
        });
    }
    ui.separator();
    if ui.button("Rescan now").clicked() {
        app.rescan();
        ui.close();
    }
    ui.separator();
    if ui.button("Quit").clicked() {
        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
    }
}

fn edit_menu(app: &mut App, ui: &mut Ui) {
    let undo_label = match app.undo.last() {
        Some(s) => format!("Undo {}", s.label),
        None => "Undo".to_string(),
    };
    let redo_label = match app.redo.last() {
        Some(s) => format!("Redo {}", s.label),
        None => "Redo".to_string(),
    };
    if ui.add_enabled(!app.undo.is_empty(), egui::Button::new(undo_label).shortcut_text("Ctrl+Z")).clicked() {
        app.undo();
        ui.close();
    }
    if ui.add_enabled(!app.redo.is_empty(), egui::Button::new(redo_label).shortcut_text("Ctrl+Y")).clicked() {
        app.redo();
        ui.close();
    }
    ui.label(egui::RichText::new(format!("{} of 25 steps kept", app.undo.len())).small().weak());
    ui.separator();
    if ui.add(egui::Button::new("Find…").shortcut_text("Ctrl+K")).clicked() {
        app.focus_search = true;
        ui.close();
    }
    if ui.add(egui::Button::new("Clear search and filters").shortcut_text("Esc")).clicked() {
        app.filters = crate::Filters::default();
        app.dirty = true;
        ui.close();
    }
}

fn prefs_menu(app: &mut App, ui: &mut Ui) {
    let mut changed = false;
    ui.menu_button("After opening a file", |ui| {
        changed |= ui.radio_value(&mut app.cfg.after_open, AfterOpen::Stay, "Stay open").clicked();
        changed |= ui.radio_value(&mut app.cfg.after_open, AfterOpen::Close, "Close TxtDeck").clicked();
        changed |= ui.radio_value(&mut app.cfg.after_open, AfterOpen::Back, "Send to back").clicked();
    });
    ui.menu_button("Open files with", |ui| {
        changed |= ui.radio_value(&mut app.cfg.editor, Editor::System, "Default app for the file type").clicked();
        changed |= ui.radio_value(&mut app.cfg.editor, Editor::Notepad, "Notepad").clicked();
    });
    ui.menu_button("Theme", |ui| {
        let cur = app.cfg.active_theme();
        let mut all = crate::theme::ThemeDef::builtins();
        all.extend(app.cfg.user_themes.iter().cloned());
        for t in all {
            if ui.radio(cur.name == t.name, &t.name).clicked() && cur.name != t.name {
                let ctx = ui.ctx().clone();
                app.set_theme(&ctx, t);
                ui.close();
            }
        }
        ui.separator();
        if ui.button("Theme manager…").clicked() {
            app.dialog = Some(Dialog::Themes { msg: String::new(), import_path: String::new() });
            ui.close();
        }
    });
    ui.menu_button("Rescan folders", |ui| {
        for (m, label) in [(0u32, "Never (folder watcher only)"), (1, "Every 1 minute"), (5, "Every 5 minutes"), (10, "Every 10 minutes")] {
            changed |= ui.radio_value(&mut app.cfg.rescan_mins, m, label).clicked();
        }
        ui.separator();
        if ui.button("Rescan now").clicked() {
            app.rescan();
            ui.close();
        }
    });
    ui.menu_button("Cloud rotation", |ui| {
        changed |= ui.radio_value(&mut app.cfg.pivot, Pivot::PressPoint, "Around the point I press").clicked();
        changed |= ui.radio_value(&mut app.cfg.pivot, Pivot::Origin, "Around the middle of the scene").clicked();
    });
    ui.menu_button("Animation", |ui| {
        let cur = app.cfg.interp.curve;
        let mut pick: Option<(String, [f32; 4])> = None;
        for (n, c) in crate::anim::PRESETS.iter() {
            if ui.radio(app.cfg.interp.name == *n && cur == *c, *n).clicked() {
                pick = Some((n.to_string(), *c));
            }
        }
        for (n, c) in app.cfg.interp.saved.clone() {
            if ui.radio(app.cfg.interp.name == n && cur == c, &n).clicked() {
                pick = Some((n, c));
            }
        }
        if let Some((n, c)) = pick {
            app.cfg.interp.curve = c;
            app.cfg.interp.name = n;
            changed = true;
        }
        ui.separator();
        if ui.button("Edit curve…").clicked() {
            app.dialog = Some(crate::Dialog::Interp);
            ui.close();
        }
    });
    ui.menu_button("Cloud points & hover", |ui| {
        ui.set_min_width(260.0);
        ui.label("Point size");
        changed |= ui.add(egui::Slider::new(&mut app.cfg.point_scale, 0.5..=5.0).step_by(0.1).suffix("×")).changed();
        ui.add_space(4.0);
        ui.add_space(4.0);
        ui.label("Wait before a point's name shows");
        changed |= ui.add(egui::Slider::new(&mut app.cfg.name_delay, 0.0..=4.0).step_by(0.05).suffix(" s")).changed();
        ui.label("Wait before a point's tags show");
        changed |= ui.add(egui::Slider::new(&mut app.cfg.tag_delay, 0.0..=4.0).step_by(0.05).suffix(" s")).changed();
        ui.label("Wait before a cloud's info menu shows");
        changed |= ui.add(egui::Slider::new(&mut app.cfg.cloud_delay, 0.0..=8.0).step_by(0.1).suffix(" s")).changed();
        if ui.button("Reset all").clicked() {
            app.cfg.point_scale = 2.0;
            app.cfg.name_delay = 0.25;
            app.cfg.tag_delay = 0.25;
            app.cfg.cloud_delay = 2.0;
            changed = true;
        }
    });
    ui.menu_button("Cloud file placement", |ui| {
        let before = app.cfg.cloud_layout;
        ui.radio_value(&mut app.cfg.cloud_layout, cloud::PosMode::Linked, "Linked files cluster together");
        ui.radio_value(&mut app.cfg.cloud_layout, cloud::PosMode::Age, "By age (created + modified, newest in the middle)");
        ui.radio_value(&mut app.cfg.cloud_layout, cloud::PosMode::Spiral, "Even spiral in name order");
        if before != app.cfg.cloud_layout {
            changed = true;
            app.dirty = true;
        }
    });
    if changed {
        app.save_config();
    }
}

fn window_menu(app: &mut App, ui: &mut Ui) {
    let mut changed = false;
    ui.label(egui::RichText::new("Panels and views").small().weak());
    for t in super::dock::ALL_TABS {
        let mut on = super::dock::tab_open(app, t);
        if ui.checkbox(&mut on, t.title()).changed() {
            super::dock::toggle_tab(app, t);
            ui.close();
        }
    }
    ui.separator();
    changed |= ui.checkbox(&mut app.cfg.show_activity, "Activity strip (Cards)").changed();
    changed |= ui.checkbox(&mut app.cfg.show_status, "Status bar").changed();
    ui.separator();
    if ui.button("Reset layout").clicked() {
        app.dock_reset = true;
        ui.close();
    }
    if changed {
        app.save_config();
    }
}
