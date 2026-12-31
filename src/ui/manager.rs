//! The tags & categories manager: every tag and category in one place, to rename, recolor, merge and delete.

use super::CtxMenu;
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
                    if icon_button(ui, th, Icon::Cross).on_hover_text("Delete").clicked() {
                        app.dialog = Some(Dialog::TypeToDelete { kind: RenameKind::Tag, target: t.clone(), typed: String::new() });
                    }
                    if icon_button(ui, th, Icon::Pencil).on_hover_text("Rename, or type an existing tag's name to merge").clicked() {
                        app.dialog = Some(Dialog::Rename { kind: RenameKind::Tag, target: t.clone(), name: t.clone(), error: String::new() });
                    }
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        let (r, resp) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::click());
                        ui.painter().circle_filled(r.center(), 7.0, col);
                        if resp.on_hover_text("Change color").clicked() {
                            open_color(app, th, ColorTarget::Tag(t.clone()));
                        }
                        let name = ui.add(egui::Label::new(RichText::new(format!("#{t}")).strong().color(col)).truncate().sense(Sense::click()));
                        name.ctx_menu(|ui| super::item_menu::tag_menu(app, ui, th, t));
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
                    if icon_button(ui, th, Icon::Cross).on_hover_text("Delete").clicked() {
                        app.dialog = Some(Dialog::TypeToDelete { kind: RenameKind::Category, target: c.clone(), typed: String::new() });
                    }
                    if icon_button(ui, th, Icon::Pencil).on_hover_text("Rename, or type an existing category's name to merge").clicked() {
                        app.dialog = Some(Dialog::Rename { kind: RenameKind::Category, target: c.clone(), name: name.to_string(), error: String::new() });
                    }
                    if icon_button(ui, th, Icon::Plus).on_hover_text("New sub-category").clicked() {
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

#[derive(Clone, Copy)]
enum Icon {
    Pencil,
    Cross,
    Plus,
}

/// A small square button with a painted icon (the UI font has no glyphs for these).
fn icon_button(ui: &mut Ui, th: &Theme, icon: Icon) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(vec2(24.0, 22.0), Sense::click());
    let hot = resp.hovered();
    let p = ui.painter();
    p.rect_filled(r, 5.0, if hot { th.muted.gamma_multiply(0.28) } else { th.muted.gamma_multiply(0.12) });
    let col = match icon {
        Icon::Cross if hot => th.danger,
        _ => if hot { th.text } else { th.muted },
    };
    let st = egui::Stroke::new(1.6, col);
    let c = r.center();
    match icon {
        Icon::Cross => {
            p.line_segment([c + vec2(-4.0, -4.0), c + vec2(4.0, 4.0)], st);
            p.line_segment([c + vec2(-4.0, 4.0), c + vec2(4.0, -4.0)], st);
        }
        Icon::Plus => {
            p.line_segment([c + vec2(-5.0, 0.0), c + vec2(5.0, 0.0)], st);
            p.line_segment([c + vec2(0.0, -5.0), c + vec2(0.0, 5.0)], st);
        }
        Icon::Pencil => {
            p.line_segment([c + vec2(-4.5, 4.5), c + vec2(3.5, -3.5)], egui::Stroke::new(3.0, col));
            p.line_segment([c + vec2(-5.5, 5.5), c + vec2(-4.0, 4.0)], st);
            p.line_segment([c + vec2(-6.0, 6.0), c + vec2(2.0, 6.0)], egui::Stroke::new(1.0, col));
        }
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}
