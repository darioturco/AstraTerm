use crate::config::Settings;
use eframe::egui;
use std::path::{Path, PathBuf};
pub enum Action {
    Save,
    Reload,
    Cancel,
}
pub fn show(
    ctx: &egui::Context,
    settings: &mut Settings,
    path: &Path,
    error: &str,
) -> Option<Action> {
    let mut action = None;
    egui::Modal::new(egui::Id::new("settings")).show(ctx, |ui| {
        ui.set_width(520.0);
        ui.heading("Settings");
        ui.label(path.display().to_string());
        egui::ScrollArea::vertical()
            .max_height(500.0)
            .show(ui, |ui| {
                ui.add(egui::Slider::new(&mut settings.font_size, 8.0..=40.0).text("Font size"));
                ui.add(
                    egui::Slider::new(&mut settings.scrollback, 0..=5000)
                        .text("History lines (new tabs)"),
                );
                ui.add(egui::Slider::new(&mut settings.max_tabs, 1..=12).text("Tab limit"));
                ui.separator();
                ui.label("Shell and arguments (one argument per field)");
                for arg in &mut settings.shell {
                    ui.text_edit_singleline(arg);
                }
                ui.horizontal(|ui| {
                    if ui.button("Add argument").clicked() {
                        settings.shell.push(String::new());
                    }
                    if ui.button("Remove last argument").clicked() && settings.shell.len() > 1 {
                        settings.shell.pop();
                    }
                });
                ui.separator();
                for (label, color) in [
                    ("Foreground", &mut settings.foreground),
                    ("Background", &mut settings.background),
                    ("Cursor", &mut settings.cursor),
                    ("Selection", &mut settings.selection),
                ] {
                    ui.horizontal(|ui| {
                        ui.color_edit_button_srgb(color);
                        ui.label(label);
                    });
                }
                ui.collapsing("ANSI palette", |ui| {
                    for (index, color) in settings.palette.iter_mut().enumerate() {
                        ui.horizontal(|ui| {
                            ui.color_edit_button_srgb(color);
                            ui.label(index.to_string());
                        });
                    }
                });
                ui.separator();
                ui.label("Font files (empty uses system defaults)");
                edit_path(ui, "Regular", &mut settings.font_path);
                edit_path(ui, "Bold", &mut settings.bold_font_path);
                edit_path(ui, "Italic", &mut settings.italic_font_path);
                ui.label("Additional fallback fonts can be set in config.toml.");
            });
        if !error.is_empty() {
            ui.colored_label(egui::Color32::LIGHT_RED, error);
        }
        ui.horizontal(|ui| {
            if ui.button("Save and apply").clicked() {
                action = Some(Action::Save);
            }
            if ui.button("Reload file").clicked() {
                action = Some(Action::Reload);
            }
            if ui.button("Cancel").clicked() {
                action = Some(Action::Cancel);
            }
        });
    });
    action
}
fn edit_path(ui: &mut egui::Ui, label: &str, path: &mut Option<PathBuf>) {
    let mut text = path
        .as_ref()
        .map_or(String::new(), |p| p.to_string_lossy().into_owned());
    ui.horizontal(|ui| {
        ui.label(label);
        if ui.text_edit_singleline(&mut text).changed() {
            *path = if text.trim().is_empty() {
                None
            } else {
                Some(text.into())
            };
        }
    });
}
