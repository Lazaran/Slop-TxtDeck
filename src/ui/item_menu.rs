//! The one right-click menu for a file, used by the Cloud, Cards and List views alike.

use super::{open_color, Theme};
use crate::{model, App, ColorTarget, Dialog};
use eframe::egui::{self, Key, RichText, Ui};

/// A small text box that remembers what was typed between frames while the menu is open.
fn menu_text(ui: &mut Ui, salt: &str, hint: &str) -> (String, bool) {
    let id = ui.id().with(("menu_text", salt));
    let mut txt: String = ui.data_mut(|d| d.get_temp(id)).unwrap_or_default();
    let r = ui.add(egui::TextEdit::singleline(&mut txt).desired_width(f32::INFINITY).hint_text(hint));
    let enter = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
    let out = txt.clone();
    ui.data_mut(|d| {
        if enter {
            d.remove::<String>(id);
        } else {
            d.insert_temp(id, txt);
        }
    });
    (out, enter)
}

pub fn item_menu(app: &mut App, ui: &mut Ui, th: &Theme, rel: &str) {
    let Some(i) = app.index_of(rel) else { return };
    let f = app.files[i].clone();
    let d = app.derived.clone();
    let graph = app.graph.clone();
    ui.set_min_width(190.0);
    ui.label(RichText::new(&f.name).strong());
    ui.separator();
    if ui.button("Open").clicked() {
        app.selected = Some(rel.to_string());
        let ctx = ui.ctx().clone();
        app.open_selected(&ctx);
        ui.close();
    }
    if ui.button("Copy path").clicked() {
        ui.ctx().copy_text(f.abs.to_string_lossy().to_string());
        ui.close();
    }
    if ui.button("Rename…").clicked() {
        app.dialog = Some(Dialog::Rename { kind: crate::RenameKind::File, target: rel.to_string(), name: f.stem.clone(), error: String::new() });
        ui.close();
    }
    ui.separator();

    // ---- category
    ui.menu_button("Category", |ui| {
        if ui.button("Open manager").clicked() {
            app.dock_cmds.push(super::dock::Cmd::Open(super::dock::Tab::Manager));
            ui.close();
        }
        ui.separator();
        // a fixed width, so that what is drawn and what counts as "inside the menu" are the same size
        ui.set_min_width(260.0);
        ui.set_max_width(260.0);
        let cur = app.store.meta(&f.key).and_then(|m| m.category.clone());
        let mut pick: Option<Option<String>> = None;
        egui::ScrollArea::vertical().max_height(280.0).show(ui, |ui| {
            if ui.selectable_label(cur.is_none(), "None").clicked() {
                pick = Some(None);
            }
            for c in &d.cats {
                let depth = c.matches('/').count();
                let name = c.rsplit('/').next().unwrap_or(c);
                if ui.selectable_label(cur.as_deref() == Some(c.as_str()), format!("{}{}", "      ".repeat(depth), name)).clicked() {
                    pick = Some(Some(c.clone()));
                }
            }
        });
        ui.separator();
        let (txt, enter) = menu_text(ui, "newcat", "New category… (use / for a sub-category)");
        if enter && !txt.trim().is_empty() {
            let c = txt.split('/').map(str::trim).filter(|p| !p.is_empty()).collect::<Vec<_>>().join("/");
            pick = Some(Some(c));
        }
        if let Some(c) = pick {
            app.checkpoint("change category", &[]);
            app.store.set_category(&f.key, c);
            app.mark_store_changed();
            ui.close();
        }
    });

    // ---- tags: tick or untick any existing tag, or add a new one
    ui.menu_button("Tags", |ui| {
        if ui.button("Open manager").clicked() {
            app.dock_cmds.push(super::dock::Cmd::Open(super::dock::Tab::Manager));
            ui.close();
        }
        ui.separator();
        // a fixed width, so that what is drawn and what counts as "inside the menu" are the same size
        ui.set_min_width(260.0);
        ui.set_max_width(260.0);
        let mine: Vec<String> = app.store.meta(&f.key).map(|m| m.tags.iter().cloned().collect()).unwrap_or_default();
        let mut toggle: Option<(String, bool)> = None;
        egui::ScrollArea::vertical().max_height(280.0).show(ui, |ui| {
            for (t, _) in d.tags.iter() {
                let mut on = mine.contains(t);
                if ui.checkbox(&mut on, format!("#{t}")).changed() {
                    toggle = Some((t.clone(), on));
                }
            }
            if d.tags.is_empty() {
                ui.label(RichText::new("No tags yet").weak());
            }
        });
        ui.separator();
        let (txt, enter) = menu_text(ui, "newtag", "New tag… (Enter)");
        if enter && !txt.trim().is_empty() {
            toggle = Some((txt.trim().to_string(), true));
        }
        if let Some((t, on)) = toggle {
            app.checkpoint(if on { "add tag" } else { "remove tag" }, &[]);
            if on {
                if app.store.add_tag(&f.key, &t) {
                    app.mark_store_changed();
                } else {
                    app.undo.pop();
                }
            } else {
                app.store.remove_tag(&f.key, &t);
                app.mark_store_changed();
            }
        }
    });

    // ---- links
    ui.menu_button("Links", |ui| {
        // a fixed width, so that what is drawn and what counts as "inside the menu" are the same size
        ui.set_min_width(260.0);
        ui.set_max_width(260.0);
        let block = app.block_links(i);
        let (q, _) = menu_text(ui, "linkq", "Link this file to…  (type a name)");
        let q = q.trim().to_lowercase();
        if !q.is_empty() {
            let hits: Vec<usize> = (0..app.files.len())
                .filter(|&j| j != i && !graph.out[i].contains(&j) && app.files[j].name.to_lowercase().contains(&q))
                .take(8)
                .collect();
            if hits.is_empty() {
                ui.label(RichText::new("No file matches").weak());
            }
            for j in hits {
                if ui.button(format!("[[{}]]", app.files[j].stem)).clicked() {
                    app.add_link(i, j);
                    ui.close();
                }
            }
            ui.separator();
        }
        if let Some(from) = app.sel_index().filter(|&s| s != i) {
            if ui.button(format!("Link “{}” to this file", app.files[from].stem)).clicked() {
                app.add_link(from, i);
                ui.close();
            }
            ui.separator();
        }
        if graph.out[i].is_empty() && graph.broken[i].is_empty() {
            ui.label(RichText::new("No outgoing links").weak());
        }
        for &j in &graph.out[i] {
            let target = model::link_text_for(&app.files[j], &app.files);
            let written = block.iter().find(|b| model::norm_link(b) == model::norm_link(&target)).cloned();
            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("→ [[{}]]", app.files[j].stem)).monospace());
                match written {
                    Some(w) => {
                        if ui.small_button("remove").on_hover_text("Remove this link from the top of the file").clicked() {
                            app.remove_link(i, &w);
                            ui.close();
                        }
                    }
                    None => {
                        ui.label(RichText::new("in text").small().weak());
                    }
                }
            });
        }
        for b in &graph.broken[i] {
            ui.label(RichText::new(format!("→ [[{b}]]  missing")).monospace().color(th.danger));
        }
        if !graph.inn[i].is_empty() {
            ui.separator();
            ui.label(RichText::new(format!("Linked from {} file(s)", graph.inn[i].len())).small().weak());
        }
    });

    // ---- colors
    ui.menu_button("Colors", |ui| {
        // a fixed width, so that what is drawn and what counts as "inside the menu" are the same size
        ui.set_min_width(260.0);
        ui.set_max_width(260.0);
        if ui.button("Point color…").clicked() {
            open_color(app, th, ColorTarget::Point(f.key.clone()));
            ui.close();
        }
        if app.store.color(&format!("file:{}", f.key)).is_some() && ui.button("Reset point color").clicked() {
            app.checkpoint("reset point color", &[]);
            app.store.set_color(&format!("file:{}", f.key), None);
            app.mark_store_changed();
            ui.close();
        }
        let tags: Vec<String> = app.store.meta(&f.key).map(|m| m.tags.iter().cloned().collect()).unwrap_or_default();
        for t in tags {
            if ui.button(format!("Tag #{t} color…")).clicked() {
                open_color(app, th, ColorTarget::Tag(t));
                ui.close();
            }
        }
        if let Some(c) = app.store.meta(&f.key).and_then(|m| m.category.clone()) {
            if ui.button(format!("Category {c} color…")).clicked() {
                open_color(app, th, ColorTarget::Category(c));
                ui.close();
            }
        }
    });
    ui.separator();
    if ui.button("Delete…").clicked() {
        app.dialog = Some(Dialog::ConfirmDelete { rel: rel.to_string() });
        ui.close();
    }
}

/// The small right-click menu of a tag, wherever a tag is shown.
pub fn tag_menu(app: &mut App, ui: &mut Ui, th: &Theme, tag: &str) {
    ui.label(RichText::new(format!("#{tag}")).strong());
    ui.separator();
    if ui.button("Rename…").clicked() {
        app.dialog = Some(Dialog::Rename { kind: crate::RenameKind::Tag, target: tag.to_string(), name: tag.to_string(), error: String::new() });
        ui.close();
    }
    if ui.button("Change color…").clicked() {
        open_color(app, th, ColorTarget::Tag(tag.to_string()));
        ui.close();
    }
    if app.store.color(&format!("tag:{tag}")).is_some() && ui.button("Reset color").clicked() {
        app.checkpoint("reset tag color", &[]);
        app.store.set_color(&format!("tag:{tag}"), None);
        app.mark_store_changed();
        ui.close();
    }
    if ui.button("Delete tag").clicked() {
        app.dialog = Some(Dialog::TypeToDelete { kind: crate::RenameKind::Tag, target: tag.to_string(), typed: String::new() });
        ui.close();
    }
    ui.separator();
    if ui.button("Open manager").clicked() {
        app.dock_cmds.push(super::dock::Cmd::Open(super::dock::Tab::Manager));
        ui.close();
    }
}

/// The right-click menu for several selected files at once.
pub fn batch_menu(app: &mut App, ui: &mut Ui, th: &Theme, rels: &[String]) {
    let _ = th;
    let d = app.derived.clone();
    let keys: Vec<String> = rels.iter().filter_map(|r| app.index_of(r).map(|i| app.files[i].key.clone())).collect();
    ui.set_min_width(200.0);
    ui.label(RichText::new(format!("{} files selected", rels.len())).strong());
    ui.separator();
    if ui.button("Copy links").on_hover_text("Copies [[name]] for each file").clicked() {
        let txt: Vec<String> = rels.iter().filter_map(|r| app.index_of(r).map(|i| format!("[[{}]]", app.files[i].stem))).collect();
        ui.ctx().copy_text(txt.join(" "));
        ui.close();
    }
    ui.separator();

    ui.menu_button("Category for all", |ui| {
        ui.set_min_width(260.0);
        ui.set_max_width(260.0);
        let mut pick: Option<Option<String>> = None;
        egui::ScrollArea::vertical().max_height(280.0).show(ui, |ui| {
            if ui.button("None").clicked() {
                pick = Some(None);
            }
            for c in &d.cats {
                let depth = c.matches('/').count();
                let name = c.rsplit('/').next().unwrap_or(c);
                if ui.button(format!("{}{}", "      ".repeat(depth), name)).clicked() {
                    pick = Some(Some(c.clone()));
                }
            }
        });
        ui.separator();
        let (txt, enter) = menu_text(ui, "bnewcat", "New category… (use / for a sub-category)");
        if enter && !txt.trim().is_empty() {
            pick = Some(Some(txt.split('/').map(str::trim).filter(|p| !p.is_empty()).collect::<Vec<_>>().join("/")));
        }
        if let Some(c) = pick {
            app.checkpoint(&format!("set category on {} files", keys.len()), &[]);
            for k in &keys {
                app.store.set_category(k, c.clone());
            }
            app.mark_store_changed();
            ui.close();
        }
    });

    ui.menu_button("Add tag to all", |ui| {
        ui.set_min_width(260.0);
        ui.set_max_width(260.0);
        let mut add: Option<String> = None;
        egui::ScrollArea::vertical().max_height(280.0).show(ui, |ui| {
            for (t, _) in d.tags.iter() {
                if ui.button(format!("#{t}")).clicked() {
                    add = Some(t.clone());
                }
            }
        });
        ui.separator();
        let (txt, enter) = menu_text(ui, "bnewtag", "New tag… (Enter)");
        if enter && !txt.trim().is_empty() {
            add = Some(txt.trim().to_string());
        }
        if let Some(t) = add {
            app.checkpoint(&format!("tag {} files", keys.len()), &[]);
            for k in &keys {
                app.store.add_tag(k, &t);
            }
            app.mark_store_changed();
            ui.close();
        }
    });

    ui.menu_button("Remove tag from all", |ui| {
        ui.set_min_width(220.0);
        let mut present: Vec<String> = Vec::new();
        for k in &keys {
            if let Some(m) = app.store.meta(k) {
                for t in &m.tags {
                    if !present.contains(t) {
                        present.push(t.clone());
                    }
                }
            }
        }
        present.sort();
        if present.is_empty() {
            ui.label(RichText::new("None of them have tags").weak());
        }
        let mut rm: Option<String> = None;
        for t in &present {
            if ui.button(format!("#{t}")).clicked() {
                rm = Some(t.clone());
            }
        }
        if let Some(t) = rm {
            app.checkpoint(&format!("untag {} files", keys.len()), &[]);
            for k in &keys {
                app.store.remove_tag(k, &t);
            }
            app.mark_store_changed();
            ui.close();
        }
    });

    ui.menu_button("Color for all", |ui| {
        let mut pick: Option<Option<u32>> = None;
        ui.horizontal_wrapped(|ui| {
            ui.set_max_width(190.0);
            for c in model::CAT_PALETTE {
                let (r, resp) = ui.allocate_exact_size(egui::vec2(22.0, 22.0), egui::Sense::click());
                ui.painter().circle_filled(r.center(), 9.0, super::rgb(c));
                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    pick = Some(Some(c));
                }
            }
        });
        if ui.button("Clear color").clicked() {
            pick = Some(None);
        }
        if let Some(c) = pick {
            app.checkpoint(&format!("color {} files", keys.len()), &[]);
            for k in &keys {
                app.store.set_color(&format!("file:{k}"), c);
            }
            app.mark_store_changed();
            ui.close();
        }
    });

    ui.menu_button("Move all to folder", |ui| {
        ui.set_min_width(260.0);
        ui.set_max_width(260.0);
        let mut to: Option<String> = None;
        egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
            if ui.button("(top folder)").clicked() {
                to = Some(String::new());
            }
            let mut dirs = app.dirs.clone();
            dirs.sort();
            for dir in &dirs {
                let depth = dir.matches('/').count();
                let name = dir.rsplit('/').next().unwrap_or(dir);
                if ui.button(format!("{}{}", "      ".repeat(depth), name)).clicked() {
                    to = Some(dir.clone());
                }
            }
        });
        if let Some(t) = to {
            app.move_files_as(rels, &t, crate::GroupBy::Folder);
            ui.close();
        }
    });

    ui.separator();
    if ui.button(RichText::new("Delete selected…").color(super::rgb(0xff8a7a))).clicked() {
        app.dialog = Some(Dialog::ConfirmDeleteMany { rels: rels.to_vec() });
        ui.close();
    }
}
