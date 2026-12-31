//! Small modal windows: new file, new folder, confirm delete.

use super::Theme;
use crate::{App, Dialog, RenameKind};
use eframe::egui::{self, Align2, Key, RichText};

pub fn draw(app: &mut App, ctx: &egui::Context, th: &Theme) {
    let Some(dialog) = app.dialog.take() else { return };
    let folders: Vec<String> = std::iter::once(String::new()).chain(app.derived.folders.iter().map(|(p, _)| p.clone())).collect();
    let cats = app.derived.cats.clone();
    let show = |p: &str| if p.is_empty() { "(root)".to_string() } else { p.to_string() };
    let mut keep: Option<Dialog> = None;
    match dialog {
        Dialog::NewFile { mut name, mut folder, mut category, mut error } => {
            let mut done = false;
            let mut open = true;
            egui::Window::new("New file").collapsible(false).resizable(false).anchor(Align2::CENTER_CENTER, [0.0, 0.0]).open(&mut open).show(ctx, |ui| {
                ui.set_width(380.0);
                ui.label("Name");
                let r = ui.add(egui::TextEdit::singleline(&mut name).desired_width(f32::INFINITY).hint_text("Meeting notes   (.txt is added if you leave it out)"));
                if !r.has_focus() && name.is_empty() {
                    r.request_focus();
                }
                ui.label("Folder");
                egui::ComboBox::from_id_salt("nf_folder").width(380.0).selected_text(show(&folder)).show_ui(ui, |ui| {
                    for f in &folders {
                        ui.selectable_value(&mut folder, f.clone(), show(f));
                    }
                });
                ui.label("Category (optional)");
                egui::ComboBox::from_id_salt("nf_cat").width(380.0).selected_text(category.clone().unwrap_or_else(|| "None".into())).show_ui(ui, |ui| {
                    ui.selectable_value(&mut category, None, "None");
                    for c in &cats {
                        ui.selectable_value(&mut category, Some(c.clone()), c);
                    }
                });
                if !error.is_empty() {
                    ui.label(RichText::new(&error).color(th.danger));
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let go = ui.add(egui::Button::new(RichText::new("Create").color(th.on_accent)).fill(th.accent)).clicked()
                        || (r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)));
                    if go {
                        match app.create_file(&folder, &name, category.as_deref()) {
                            Ok(_) => done = true,
                            Err(e) => error = e,
                        }
                    }
                    if ui.button("Cancel").clicked() {
                        done = true;
                    }
                });
            });
            if open && !done {
                keep = Some(Dialog::NewFile { name, folder, category, error });
            }
        }
        Dialog::NewFolder { mut name, mut parent, mut error } => {
            let mut done = false;
            let mut open = true;
            egui::Window::new("New folder").collapsible(false).resizable(false).anchor(Align2::CENTER_CENTER, [0.0, 0.0]).open(&mut open).show(ctx, |ui| {
                ui.set_width(380.0);
                ui.label("Name");
                let r = ui.add(egui::TextEdit::singleline(&mut name).desired_width(f32::INFINITY));
                if !r.has_focus() && name.is_empty() {
                    r.request_focus();
                }
                ui.label("Inside");
                egui::ComboBox::from_id_salt("nfo_parent").width(380.0).selected_text(show(&parent)).show_ui(ui, |ui| {
                    for f in &folders {
                        ui.selectable_value(&mut parent, f.clone(), show(f));
                    }
                });
                if !error.is_empty() {
                    ui.label(RichText::new(&error).color(th.danger));
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let go = ui.add(egui::Button::new(RichText::new("Create").color(th.on_accent)).fill(th.accent)).clicked()
                        || (r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)));
                    if go {
                        match app.create_folder(&parent, &name) {
                            Ok(()) => done = true,
                            Err(e) => error = e,
                        }
                    }
                    if ui.button("Cancel").clicked() {
                        done = true;
                    }
                });
            });
            if open && !done {
                keep = Some(Dialog::NewFolder { name, parent, error });
            }
        }
        Dialog::Rename { kind, target, mut name, mut error } => {
            let mut done = false;
            let mut open = true;
            let title = match kind {
                RenameKind::File => "Rename file",
                RenameKind::Folder => "Rename folder",
                RenameKind::Category => "Rename category",
                RenameKind::Tag => "Rename tag",
            };
            egui::Window::new(title).collapsible(false).resizable(false).anchor(Align2::CENTER_CENTER, [0.0, 0.0]).open(&mut open).show(ctx, |ui| {
                ui.set_width(380.0);
                ui.label("New name");
                let r = ui.add(egui::TextEdit::singleline(&mut name).desired_width(f32::INFINITY));
                if !r.has_focus() && !ui.memory(|m| m.data.get_temp::<bool>(egui::Id::new("rename_focused")).unwrap_or(false)) {
                    r.request_focus();
                    ui.memory_mut(|m| m.data.insert_temp(egui::Id::new("rename_focused"), true));
                }
                match kind {
                    RenameKind::File => ui.label(RichText::new("The extension is kept. Links to this file in other files are updated.").size(12.0).color(th.muted)),
                    RenameKind::Folder => ui.label(RichText::new("Links written with this folder's path are updated.").size(12.0).color(th.muted)),
                    RenameKind::Category => ui.label(RichText::new("Files and sub-categories follow. An existing name merges them.").size(12.0).color(th.muted)),
                    RenameKind::Tag => ui.label(RichText::new("Changes the tag on every file. An existing tag name merges them.").size(12.0).color(th.muted)),
                };
                if !error.is_empty() {
                    ui.label(RichText::new(&error).color(th.danger));
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let go = ui.add(egui::Button::new(RichText::new("Rename").color(th.on_accent)).fill(th.accent)).clicked()
                        || (r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)));
                    if go {
                        let res = match kind {
                            RenameKind::File => app.rename_file(&target, &name),
                            RenameKind::Folder => app.rename_folder(&target, &name),
                            RenameKind::Category => app.rename_category_to(&target, &name),
                            RenameKind::Tag => app.rename_tag(&target, &name),
                        };
                        match res {
                            Ok(()) => done = true,
                            Err(e) => error = e,
                        }
                    }
                    if ui.button("Cancel").clicked() {
                        done = true;
                    }
                });
            });
            if !open || done {
                ctx.memory_mut(|m| m.data.remove::<bool>(egui::Id::new("rename_focused")));
            }
            if open && !done {
                keep = Some(Dialog::Rename { kind, target, name, error });
            }
        }
        Dialog::Themes { mut msg, mut import_path } => {
            use crate::theme::ThemeDef;
            let mut open = true;
            let mut cur = app.cfg.active_theme();
            let before = cur.clone();
            let mut apply: Option<ThemeDef> = None;
            // a .json file dropped on the window is imported
            let dropped: Vec<std::path::PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect());
            for pth in dropped {
                import_path = pth.to_string_lossy().to_string();
                msg = import_theme(app, &import_path);
            }
            egui::Window::new("Theme manager").collapsible(false).resizable(true).default_width(520.0).default_height(640.0).anchor(Align2::CENTER_CENTER, [0.0, 0.0]).open(&mut open).show(ctx, |ui| {
                egui::ScrollArea::vertical().max_height(720.0).show(ui, |ui| {
                    ui.label(RichText::new("THEMES").size(11.0).strong().color(th.muted));
                    let mut all = ThemeDef::builtins();
                    all.extend(app.cfg.user_themes.iter().cloned());
                    let mut delete: Option<String> = None;
                    let mut dup: Option<ThemeDef> = None;
                    let mut export: Option<ThemeDef> = None;
                    for t in &all {
                        ui.horizontal(|ui| {
                            let (r, _) = ui.allocate_exact_size(egui::vec2(38.0, 18.0), egui::Sense::hover());
                            ui.painter().rect_filled(r, 5.0, crate::rgb(t.bg));
                            ui.painter().circle_filled(r.center() - egui::vec2(8.0, 0.0), 5.0, crate::rgb(t.accent));
                            ui.painter().circle_filled(r.center() + egui::vec2(8.0, 0.0), 5.0, crate::rgb(t.text));
                            ui.painter().rect_stroke(r, 5.0, egui::Stroke::new(1.0, th.line), egui::StrokeKind::Inside);
                            let is_def = app.cfg.default_theme.as_ref().is_some_and(|d| d.name == t.name);
                            ui.label(RichText::new(format!("{}{}{}", t.name, if cur.name == t.name { "  · active" } else { "" }, if is_def { "  · default" } else { "" })).strong());
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if !ThemeDef::is_builtin_name(&t.name) && ui.small_button("Delete").clicked() {
                                    delete = Some(t.name.clone());
                                }
                                if ui.small_button("Export").clicked() {
                                    export = Some(t.clone());
                                }
                                if ui.small_button("Duplicate").clicked() {
                                    dup = Some(t.clone());
                                }
                                if ui.small_button("Apply").clicked() {
                                    apply = Some(t.clone());
                                }
                            });
                        });
                    }
                    if let Some(n) = delete {
                        app.cfg.user_themes.retain(|t| t.name != n);
                        app.save_config();
                    }
                    if let Some(mut t) = dup {
                        let base = t.name.trim_end_matches(" copy").to_string();
                        let mut n = format!("{base} copy");
                        let mut k = 2;
                        while ThemeDef::builtins().iter().chain(app.cfg.user_themes.iter()).any(|x| x.name == n) {
                            n = format!("{base} copy {k}");
                            k += 1;
                        }
                        t.name = n.clone();
                        app.cfg.user_themes.push(t);
                        app.save_config();
                        msg = format!("Made “{n}”. Apply it to edit it.");
                    }
                    if let Some(t) = export {
                        let dir = crate::themes_dir();
                        let _ = std::fs::create_dir_all(&dir);
                        let file: String = t.name.chars().map(|c| if c.is_alphanumeric() || c == '-' || c == ' ' { c } else { '_' }).collect();
                        let path = dir.join(format!("{file}.json"));
                        msg = match std::fs::write(&path, serde_json::to_string_pretty(&t).unwrap_or_default()) {
                            Ok(()) => format!("Exported to {}", path.display()),
                            Err(e) => format!("Could not export: {e}"),
                        };
                    }
                    ui.horizontal(|ui| {
                        let r = ui.add(egui::TextEdit::singleline(&mut import_path).desired_width(300.0).hint_text("Path of a theme .json (or drop the file here)"));
                        if ui.button("Import").clicked() || (r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter))) {
                            msg = import_theme(app, &import_path);
                        }
                    });
                    if !msg.is_empty() {
                        ui.label(RichText::new(&msg).size(12.0).color(th.muted));
                    }

                    ui.add_space(10.0);
                    ui.label(RichText::new("EDIT THE CURRENT STYLE  (changes show at once)").size(11.0).strong().color(th.muted));
                    ui.horizontal(|ui| {
                        ui.label("Name");
                        ui.add(egui::TextEdit::singleline(&mut cur.name).desired_width(200.0));
                        ui.checkbox(&mut cur.dark, "Dark base");
                    });
                    let mut col = |ui: &mut egui::Ui, label: &str, v: &mut u32| {
                        let mut c = [(*v >> 16) as u8, (*v >> 8) as u8, *v as u8];
                        ui.horizontal(|ui| {
                            if ui.color_edit_button_srgb(&mut c).changed() {
                                *v = ((c[0] as u32) << 16) | ((c[1] as u32) << 8) | c[2] as u32;
                            }
                            ui.label(label);
                        });
                    };
                    egui::Grid::new("theme-colors").num_columns(3).spacing([24.0, 4.0]).show(ui, |ui| {
                        col(ui, "Background", &mut cur.bg);
                        col(ui, "Panels", &mut cur.panel);
                        col(ui, "Cards", &mut cur.card);
                        ui.end_row();
                        col(ui, "Lines", &mut cur.line);
                        col(ui, "Text", &mut cur.text);
                        col(ui, "Muted text", &mut cur.muted);
                        ui.end_row();
                        col(ui, "Accent", &mut cur.accent);
                        col(ui, "Text on accent", &mut cur.on_accent);
                        col(ui, "Warning", &mut cur.danger);
                        ui.end_row();
                        col(ui, "Cloud backdrop", &mut cur.cloud_bg);
                        ui.end_row();
                    });
                    ui.add_space(4.0);
                    let sl = |ui: &mut egui::Ui, label: &str, v: &mut f32, max: f32| {
                        ui.add(egui::Slider::new(v, 0.0..=max).text(label));
                    };
                    sl(ui, "Point glow (rim light + halo)", &mut cur.glow, 2.0);
                    sl(ui, "Tag shimmer strength", &mut cur.shimmer, 2.0);
                    sl(ui, "Tag shimmer speed", &mut cur.shimmer_speed, 3.0);
                    sl(ui, "Cloud sphere opacity", &mut cur.sphere, 2.5);
                    sl(ui, "Sky: stars & galaxies", &mut cur.dust, 3.0);
                    sl(ui, "Neon edges (panels, cloud)", &mut cur.neon, 1.0);
                    sl(ui, "Retro scan-lines", &mut cur.scanlines, 1.0);
                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        if ui.add(egui::Button::new(RichText::new("Save").color(th.on_accent)).fill(th.accent)).on_hover_text("Keep this style under its name").clicked() {
                            if ThemeDef::is_builtin_name(&cur.name) {
                                cur.name = format!("{} (custom)", cur.name);
                            }
                            app.cfg.user_themes.retain(|t| t.name != cur.name);
                            app.cfg.user_themes.push(cur.clone());
                            msg = format!("Saved “{}”.", cur.name);
                        }
                        if ui.button("Save current style as default theme").clicked() {
                            if ThemeDef::is_builtin_name(&cur.name) {
                                cur.name = format!("{} (custom)", cur.name);
                            }
                            app.cfg.user_themes.retain(|t| t.name != cur.name);
                            app.cfg.user_themes.push(cur.clone());
                            app.cfg.default_theme = Some(cur.clone());
                            msg = format!("“{}” is now the default theme.", cur.name);
                        }
                        if ui.button("Reset to default theme").clicked() {
                            apply = Some(app.cfg.default_theme.clone().unwrap_or_else(ThemeDef::classic));
                        }
                    });
                });
            });
            if let Some(t) = apply {
                app.set_theme(ctx, t);
            } else if cur != before {
                app.cfg.dark = cur.dark;
                app.cfg.theme = Some(cur);
                app.save_config();
            } else if msg.starts_with("Saved") || msg.contains("default theme") {
                app.save_config();
            }
            if open {
                keep = Some(Dialog::Themes { msg, import_path });
            }
        }
        Dialog::TypeToDelete { kind, target, mut typed } => {
            let mut done = false;
            let mut open = true;
            let (what, shown) = match kind {
                RenameKind::Tag => ("tag", target.clone()),
                _ => ("category", target.clone()),
            };
            egui::Window::new(format!("Delete {what}")).collapsible(false).resizable(false).anchor(Align2::CENTER_CENTER, [0.0, 0.0]).open(&mut open).show(ctx, |ui| {
                ui.set_width(400.0);
                let n = match kind {
                    RenameKind::Tag => app.store.files.values().filter(|m| m.tags.contains(&target)).count(),
                    _ => app.store.files.values().filter(|m| m.category.as_deref().is_some_and(|c| c == target || c.starts_with(&format!("{target}/")))).count(),
                };
                ui.label(format!("This removes the {what} “{shown}” from {n} file(s)."));
                if kind != RenameKind::Tag {
                    ui.label(RichText::new("Its files become Uncategorized and its sub-categories move up one level.").size(12.0).color(th.muted));
                }
                ui.label(RichText::new("Edit > Undo can bring it back while TxtDeck is open.").size(12.0).color(th.muted));
                ui.add_space(6.0);
                ui.label(RichText::new(format!("Type “{shown}” to confirm")).size(12.5));
                let r = ui.add(egui::TextEdit::singleline(&mut typed).desired_width(f32::INFINITY));
                if !r.has_focus() && !ui.memory(|m| m.data.get_temp::<bool>(egui::Id::new("typedel_focused")).unwrap_or(false)) {
                    r.request_focus();
                    ui.memory_mut(|m| m.data.insert_temp(egui::Id::new("typedel_focused"), true));
                }
                let ok = typed == shown;
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let go = ui.add_enabled(ok, egui::Button::new(RichText::new(format!("I understand, delete this {what}")).color(if ok { th.on_accent } else { th.muted })).fill(if ok { th.danger } else { th.panel }));
                    if go.clicked() || (ok && r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter))) {
                        match kind {
                            RenameKind::Tag => app.delete_tag(&target),
                            _ => app.delete_category(&target),
                        }
                        done = true;
                    }
                    if ui.button("Cancel").clicked() {
                        done = true;
                    }
                });
            });
            if !open || done {
                ctx.memory_mut(|m| m.data.remove::<bool>(egui::Id::new("typedel_focused")));
            }
            if open && !done {
                keep = Some(Dialog::TypeToDelete { kind, target, typed });
            }
        }
        Dialog::ConfirmDelete { rel } => {
            let name = app.index_of(&rel).map(|i| app.files[i].name.clone()).unwrap_or_else(|| rel.clone());
            let mut done = false;
            let mut open = true;
            egui::Window::new("Delete file").collapsible(false).resizable(false).anchor(Align2::CENTER_CENTER, [0.0, 0.0]).open(&mut open).show(ctx, |ui| {
                ui.set_width(360.0);
                ui.label(format!("Move “{name}” to the Recycle Bin?"));
                ui.label(RichText::new("Edit > Undo can bring it back while TxtDeck is open.").size(12.0).color(th.muted));
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.add(egui::Button::new(RichText::new("Delete").color(th.on_accent)).fill(th.danger)).clicked() {
                        app.delete_file(&rel);
                        done = true;
                    }
                    if ui.button("Cancel").clicked() {
                        done = true;
                    }
                });
            });
            if open && !done {
                keep = Some(Dialog::ConfirmDelete { rel });
            }
        }
        Dialog::ConfirmDeleteMany { rels } => {
            let mut done = false;
            let mut open = true;
            egui::Window::new("Delete files").collapsible(false).resizable(false).anchor(Align2::CENTER_CENTER, [0.0, 0.0]).open(&mut open).show(ctx, |ui| {
                ui.set_width(360.0);
                ui.label(format!("Move {} files to the Recycle Bin?", rels.len()));
                ui.label(RichText::new("One Ctrl+Z brings them all back while TxtDeck is open.").size(12.0).color(th.muted));
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.add(egui::Button::new(RichText::new("Delete").color(th.on_accent)).fill(th.danger)).clicked() {
                        app.delete_files(&rels);
                        done = true;
                    }
                    if ui.button("Cancel").clicked() {
                        done = true;
                    }
                });
            });
            if open && !done {
                keep = Some(Dialog::ConfirmDeleteMany { rels });
            }
        }
        Dialog::ConfirmMove { plans } => {
            let mut done = false;
            let mut open = true;
            let clashes: Vec<&crate::MovePlan> = plans.iter().filter(|p| p.old_name != p.new_name).collect();
            let target = plans.first().map(|p| p.target.clone()).unwrap_or_default();
            egui::Window::new("Name already in use").collapsible(false).resizable(false).anchor(Align2::CENTER_CENTER, [0.0, 0.0]).open(&mut open).show(ctx, |ui| {
                ui.set_width(420.0);
                ui.label(format!("{} of {} item(s) share a name with something already in {}. They keep both, with the next free number:", clashes.len(), plans.len(), if target.is_empty() { "the top folder" } else { &target }));
                ui.add_space(4.0);
                egui::ScrollArea::vertical().max_height(180.0).show(ui, |ui| {
                    for p in &clashes {
                        ui.label(RichText::new(format!("{}  →  {}", p.old_name, p.new_name)).monospace().size(12.5));
                    }
                });
                ui.label(RichText::new("Nothing is overwritten. Ctrl+Z undoes the whole move.").size(12.0).color(th.muted));
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.add(egui::Button::new(RichText::new("Move and rename").color(th.on_accent)).fill(th.accent)).clicked() {
                        app.execute_plans(&plans);
                        done = true;
                    }
                    if ui.button("Cancel").clicked() {
                        done = true;
                    }
                });
            });
            if open && !done {
                keep = Some(Dialog::ConfirmMove { plans });
            }
        }
        Dialog::DeleteFolder { path } => {
            let name = path.rsplit('/').next().unwrap_or(&path).to_string();
            let files = app.files.iter().filter(|f| f.rel.starts_with(&format!("{path}/"))).count();
            let subs = app.dirs.iter().filter(|d| d.starts_with(&format!("{path}/"))).count();
            let parent = path.rsplit_once('/').map(|x| x.0.to_string()).unwrap_or_else(|| "the top folder".into());
            let mut done = false;
            let mut open = true;
            egui::Window::new("Delete folder").collapsible(false).resizable(false).anchor(Align2::CENTER_CENTER, [0.0, 0.0]).open(&mut open).show(ctx, |ui| {
                ui.set_width(400.0);
                ui.label(format!("Delete the folder “{name}”?"));
                ui.label(format!("Its {files} file(s) and {subs} subfolder(s) move up into {parent}. Names that clash are numbered, nothing is overwritten."));
                ui.label(RichText::new("Ctrl+Z restores the folder and puts everything back.").size(12.0).color(th.muted));
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.add(egui::Button::new(RichText::new("Delete folder").color(th.on_accent)).fill(th.danger)).clicked() {
                        app.delete_folder(&path);
                        done = true;
                    }
                    if ui.button("Cancel").clicked() {
                        done = true;
                    }
                });
            });
            if open && !done {
                keep = Some(Dialog::DeleteFolder { path });
            }
        }
        Dialog::Color { target, mut color, mut started } => {
            let mut open = true;
            let mut done = false;
            egui::Window::new(target.title()).collapsible(false).resizable(false).anchor(Align2::CENTER_CENTER, [0.0, 0.0]).open(&mut open).show(ctx, |ui| {
                let before = color;
                egui::color_picker::color_picker_color32(ui, &mut color, egui::color_picker::Alpha::Opaque);
                if color != before {
                    if !started {
                        app.checkpoint("change color", &[]);
                        started = true;
                    }
                    let [r, g, b, _] = color.to_array();
                    app.store.set_color(&target.key(), Some(((r as u32) << 16) | ((g as u32) << 8) | b as u32));
                    app.mark_store_changed();
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.add(egui::Button::new(RichText::new("Done").color(th.on_accent)).fill(th.accent)).clicked() {
                        done = true;
                    }
                    if ui.button("Reset to default").clicked() {
                        if !started {
                            app.checkpoint("reset color", &[]);
                        }
                        app.store.set_color(&target.key(), None);
                        app.mark_store_changed();
                        done = true;
                    }
                });
            });
            if open && !done {
                keep = Some(Dialog::Color { target, color, started });
            }
        }
        Dialog::NewCategory { mut parent, mut name, mut error } => {
            let mut open = true;
            let mut done = false;
            egui::Window::new("New category").collapsible(false).resizable(false).anchor(Align2::CENTER_CENTER, [0.0, 0.0]).open(&mut open).show(ctx, |ui| {
                ui.set_width(360.0);
                if !parent.is_empty() {
                    ui.label(format!("Inside {parent}"));
                }
                let r = ui.add(egui::TextEdit::singleline(&mut name).desired_width(f32::INFINITY).hint_text("Name"));
                if !r.has_focus() && name.is_empty() {
                    r.request_focus();
                }
                if !error.is_empty() {
                    ui.label(RichText::new(&error).color(th.danger));
                }
                ui.horizontal(|ui| {
                    let go = ui.add(egui::Button::new(RichText::new("Create").color(th.on_accent)).fill(th.accent)).clicked()
                        || (r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)));
                    if go {
                        let n = name.trim().replace('/', "-");
                        if n.is_empty() {
                            error = "Type a name first.".into();
                        } else {
                            let path = if parent.is_empty() { n } else { format!("{parent}/{n}") };
                            app.checkpoint("new category", &[]);
                            app.store.add_category(&path);
                            app.mark_store_changed();
                            done = true;
                        }
                    }
                    if ui.button("Cancel").clicked() {
                        done = true;
                    }
                });
            });
            if open && !done {
                keep = Some(Dialog::NewCategory { parent, name, error });
            }
        }
        Dialog::Interp => {
            let mut open = true;
            egui::Window::new("Animation curve").collapsible(false).resizable(false).anchor(Align2::CENTER_CENTER, [0.0, 0.0]).open(&mut open).show(ctx, |ui| {
                interp_editor(app, ui, th);
            });
            if open {
                keep = Some(Dialog::Interp);
            }
        }
    }
    if app.dialog.is_none() {
        app.dialog = keep;
    }
}

/// Graph editor for the easing curve: drag the two handles, pick or save presets, preview the motion.
fn interp_editor(app: &mut App, ui: &mut egui::Ui, th: &Theme) {
    use crate::anim::{ease, PRESETS};
    use egui::{pos2, vec2, Color32, Rect, Sense, Shape, Stroke, StrokeKind};
    ui.set_width(430.0);
    ui.horizontal_top(|ui| {
        // ---- the graph: time across, progress up; progress may leave 0..1 to overshoot
        let size = 250.0;
        let (rect, _) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
        let p = ui.painter_at(rect.expand(12.0));
        p.rect_filled(rect, 10.0, th.card);
        p.rect_stroke(rect, 10.0, Stroke::new(1.0, th.line), StrokeKind::Inside);
        let (ymin, ymax) = (-0.5f32, 1.5f32);
        let to_px = |x: f32, y: f32| pos2(rect.left() + x * rect.width(), rect.bottom() - (y - ymin) / (ymax - ymin) * rect.height());
        for v in [0.0f32, 1.0] {
            p.line_segment([to_px(0.0, v), to_px(1.0, v)], Stroke::new(1.0, th.line));
        }
        for v in [0.25f32, 0.5, 0.75] {
            p.line_segment([to_px(v, ymin), to_px(v, ymax)], Stroke::new(1.0, super::alpha(th.line, 0.5)));
        }
        let mut c = app.cfg.interp.curve;
        let mut moved = false;
        for h in 0..2 {
            let hp = to_px(c[h * 2], c[h * 2 + 1]);
            let id = ui.id().with(("interp_handle", h));
            let r = ui.interact(Rect::from_center_size(hp, vec2(22.0, 22.0)), id, Sense::drag());
            if r.dragged() {
                if let Some(pt) = r.interact_pointer_pos() {
                    c[h * 2] = ((pt.x - rect.left()) / rect.width()).clamp(0.0, 1.0);
                    c[h * 2 + 1] = (ymin + (rect.bottom() - pt.y) / rect.height() * (ymax - ymin)).clamp(ymin, ymax);
                    moved = true;
                }
            }
        }
        let a = to_px(0.0, 0.0);
        let b = to_px(1.0, 1.0);
        let (h1, h2) = (to_px(c[0], c[1]), to_px(c[2], c[3]));
        p.line_segment([a, h1], Stroke::new(1.5, super::alpha(th.accent, 0.6)));
        p.line_segment([b, h2], Stroke::new(1.5, super::alpha(th.accent, 0.6)));
        let pts: Vec<_> = (0..=60).map(|i| {
            let t = i as f32 / 60.0;
            to_px(t, ease(c, t))
        }).collect();
        p.add(Shape::line(pts, Stroke::new(3.0, th.text)));
        for hp in [h1, h2] {
            p.circle_filled(hp, 7.0, th.accent);
            p.circle_stroke(hp, 7.0, Stroke::new(2.0, th.bg));
        }
        if moved {
            app.cfg.interp.curve = c;
            app.cfg.interp.name.clear();
            app.save_config();
        }
        ui.add_space(10.0);
        ui.vertical(|ui| {
            ui.label(RichText::new("Presets").strong());
            let cur = app.cfg.interp.curve;
            let mut pick: Option<(String, [f32; 4])> = None;
            for (n, pc) in PRESETS.iter() {
                if ui.selectable_label(app.cfg.interp.name == *n && cur == *pc, *n).clicked() {
                    pick = Some((n.to_string(), *pc));
                }
            }
            let mut del: Option<usize> = None;
            for (i, (n, pc)) in app.cfg.interp.saved.iter().enumerate() {
                ui.horizontal(|ui| {
                    if ui.selectable_label(app.cfg.interp.name == *n && cur == *pc, n).clicked() {
                        pick = Some((n.clone(), *pc));
                    }
                    if ui.small_button("×").on_hover_text("Delete this preset").clicked() {
                        del = Some(i);
                    }
                });
            }
            if let Some((n, pc)) = pick {
                app.cfg.interp.curve = pc;
                app.cfg.interp.name = n;
                app.save_config();
            }
            if let Some(i) = del {
                app.cfg.interp.saved.remove(i);
                app.save_config();
            }
        });
    });
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        let mut ms = app.cfg.interp.duration_ms;
        ui.label("Duration");
        if ui.add(egui::DragValue::new(&mut ms).range(100..=3000).speed(10).suffix(" ms")).changed() {
            app.cfg.interp.duration_ms = ms;
            app.save_config();
        }
    });
    ui.horizontal(|ui| {
        ui.add(egui::TextEdit::singleline(&mut app.interp_name).desired_width(150.0).hint_text("Name this curve"));
        if ui.button("Save preset").clicked() {
            let n = app.interp_name.trim().to_string();
            if !n.is_empty() {
                let c = app.cfg.interp.curve;
                app.cfg.interp.saved.retain(|(x, _)| *x != n);
                app.cfg.interp.saved.push((n.clone(), c));
                app.cfg.interp.name = n;
                app.interp_name.clear();
                app.save_config();
            }
        }
    });
    ui.add_space(8.0);
    // preview: a dot slides along a track using the curve
    let now = ui.input(|i| i.time);
    if ui.button("Preview").clicked() {
        app.interp_preview = Some(now);
    }
    let (track, _) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::hover());
    let p = ui.painter();
    p.rect_filled(track, 13.0, th.card);
    let dur = app.cfg.interp.duration_ms as f64 / 1000.0;
    let t = match app.interp_preview {
        Some(s) => {
            let t = ((now - s) / dur) as f32;
            if t >= 1.4 {
                app.interp_preview = None;
            }
            ui.ctx().request_repaint();
            t.clamp(0.0, 1.0)
        }
        None => 1.0,
    };
    let k = ease(app.cfg.interp.curve, t);
    let x = track.left() + 13.0 + k * (track.width() - 26.0);
    p.circle_filled(pos2(x, track.center().y), 9.0, Color32::from(th.accent));
}

fn import_theme(app: &mut App, path: &str) -> String {
    use crate::theme::ThemeDef;
    let path = path.trim().trim_matches('"');
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) => return format!("Could not read that file: {e}"),
    };
    let mut t: ThemeDef = match serde_json::from_str(&text) {
        Ok(t) => t,
        Err(e) => return format!("That is not a theme file: {e}"),
    };
    if t.name.trim().is_empty() {
        t.name = "Imported".into();
    }
    if ThemeDef::is_builtin_name(&t.name) {
        t.name = format!("{} (imported)", t.name);
    }
    app.cfg.user_themes.retain(|x| x.name != t.name);
    let n = t.name.clone();
    app.cfg.user_themes.push(t);
    app.save_config();
    format!("Imported “{n}”. Apply it from the list.")
}
