//! The tags & categories manager: every tag and category in one place, to rename, recolor, merge and delete.

use super::{caption, open_color, tag_color, Theme};
use crate::{App, ColorTarget, Dialog, RenameKind};
use eframe::egui::{self, vec2, Align, Button, Layout, RichText, Sense, Ui};

pub fn manager(app: &mut App, ui: &mut Ui, th: &Theme) {
    let d = app.derived.clone();
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 4.0;
        caption(ui, th, "TAGS");
        if d.tags.is_empty() {
            ui.label(RichText::new("No tags yet.").size(12.5).color(th.muted));
        }
        for (t, n) in d.tags.iter() {
            ui.horizontal(|ui| {
                let col = tag_color(&app.store, t);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.add(Button::new("✕").small()).on_hover_text("Delete").clicked() {
                        app.delete_tag(t);
                    }
                    if ui.add(Button::new("✎").small()).on_hover_text("Rename, or type an existing tag's name to merge").clicked() {
                        app.dialog = Some(Dialog::Rename { kind: RenameKind::Tag, target: t.clone(), name: t.clone(), error: String::new() });
                    }
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        let (r, resp) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::click());
                        ui.painter().circle_filled(r.center(), 7.0, col);
                        if resp.on_hover_text("Change color").clicked() {
                            open_color(app, th, ColorTarget::Tag(t.clone()));
                        }
                        let name = ui.add(egui::Label::new(RichText::new(format!("#{t}")).strong().color(col)).truncate().sense(Sense::click()));
                        name.context_menu(|ui| super::item_menu::tag_menu(app, ui, th, t));
                        ui.label(RichText::new(n.to_string()).size(12.0).color(th.muted)).on_hover_text("files");
                    });
                });
            });
        }
        ui.add_space(12.0);
        caption(ui, th, "CATEGORIES");
        if d.cats.is_empty() {
            ui.label(RichText::new("No categories yet.").size(12.5).color(th.muted));
        }
        for (i, c) in d.cats.iter().enumerate() {
            let depth = c.matches('/').count();
            let name = c.rsplit('/').next().unwrap_or(c);
            let count = app.store.files.values().filter(|m| m.category.as_deref() == Some(c.as_str())).count();
            ui.horizontal(|ui| {
                let col = super::cat_color(th, &d, Some(i));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.add(Button::new("✕").small()).on_hover_text("Delete").clicked() {
                        app.delete_category(c);
                    }
                    if ui.add(Button::new("✎").small()).on_hover_text("Rename, or type an existing category's name to merge").clicked() {
                        app.dialog = Some(Dialog::Rename { kind: RenameKind::Category, target: c.clone(), name: name.to_string(), error: String::new() });
                    }
                    if ui.add(Button::new("+").small()).on_hover_text("New sub-category").clicked() {
                        app.dialog = Some(Dialog::NewCategory { parent: c.clone(), name: String::new(), error: String::new() });
                    }
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        ui.add_space(depth as f32 * 14.0);
                        let (r, resp) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::click());
                        ui.painter().circle_filled(r.center(), 7.0, col);
                        if resp.on_hover_text("Change color").clicked() {
                            open_color(app, th, ColorTarget::Category(c.clone()));
                        }
                        ui.add(egui::Label::new(RichText::new(name).strong().color(col)).truncate());
                        ui.label(RichText::new(count.to_string()).size(12.0).color(th.muted)).on_hover_text("files");
                    });
                });
            });
        }
        ui.add_space(8.0);
        if ui.add(Button::new("+ New category").small()).clicked() {
            app.dialog = Some(Dialog::NewCategory { parent: String::new(), name: String::new(), error: String::new() });
        }
        ui.add_space(10.0);
        ui.label(RichText::new("Deleting a category makes its files uncategorized and moves its sub-categories up a level. Ctrl+Z undoes any of this.").size(12.0).color(th.muted));
    });
}
