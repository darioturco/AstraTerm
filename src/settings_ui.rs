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
        ui.heading("Configuración");
        ui.label(path.display().to_string());
        egui::ScrollArea::vertical()
            .max_height(500.0)
            .show(ui, |ui| {
                ui.add(
                    egui::Slider::new(&mut settings.font_size, 8.0..=40.0).text("Tamaño de letra"),
                );
                ui.add(
                    egui::Slider::new(&mut settings.scrollback, 0..=5000)
                        .text("Líneas de historial (pestañas nuevas)"),
                );
                ui.add(
                    egui::Slider::new(&mut settings.max_tabs, 1..=12).text("Límite de pestañas"),
                );
                ui.checkbox(
                    &mut settings.notifications,
                    "Avisar si otra pestaña termina o pide atención",
                );
                ui.checkbox(
                    &mut settings.compact_claude,
                    "Claude compacto (pestañas nuevas)",
                )
                .on_hover_text("Usa el modo clásico de Claude: el cuadro para escribir queda junto a la conversación. Desactivá esta opción para usar su pantalla completa.");
                ui.separator();
                ui.label("Consola y argumentos (un campo por argumento)");
                for arg in &mut settings.shell {
                    ui.text_edit_singleline(arg);
                }
                ui.horizontal(|ui| {
                    if ui.button("Agregar argumento").clicked() {
                        settings.shell.push(String::new());
                    }
                    if ui.button("Quitar último argumento").clicked() && settings.shell.len() > 1 {
                        settings.shell.pop();
                    }
                });
                ui.separator();
                for (label, color) in [
                    ("Texto", &mut settings.foreground),
                    ("Fondo", &mut settings.background),
                    ("Cursor", &mut settings.cursor),
                    ("Selección", &mut settings.selection),
                ] {
                    ui.horizontal(|ui| {
                        ui.color_edit_button_srgb(color);
                        ui.label(label);
                    });
                }
                ui.collapsing("Paleta ANSI", |ui| {
                    for (index, color) in settings.palette.iter_mut().enumerate() {
                        ui.horizontal(|ui| {
                            ui.color_edit_button_srgb(color);
                            ui.label(index.to_string());
                        });
                    }
                });
                ui.separator();
                ui.label("Archivos de fuentes (vacío: usar las del sistema)");
                edit_path(ui, "Normal", &mut settings.font_path);
                edit_path(ui, "Negrita", &mut settings.bold_font_path);
                edit_path(ui, "Cursiva", &mut settings.italic_font_path);
                ui.label("Podés agregar fuentes alternativas en config.toml.");
            });
        if !error.is_empty() {
            ui.colored_label(egui::Color32::LIGHT_RED, error);
        }
        ui.horizontal(|ui| {
            if ui.button("Guardar y aplicar").clicked() {
                action = Some(Action::Save);
            }
            if ui.button("Recargar archivo").clicked() {
                action = Some(Action::Reload);
            }
            if ui.button("Cancelar").clicked() {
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
