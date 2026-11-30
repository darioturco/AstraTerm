use crate::config::Settings;
use eframe::egui;
use std::path::{Path, PathBuf};
pub enum Action {
    Save,
    Reload,
    Cancel,
    ReplaceSession,
}
pub fn show(
    ctx: &egui::Context,
    settings: &mut Settings,
    path: &Path,
    error: &str,
    notice: &str,
    blocked: bool,
) -> Option<Action> {
    let mut action = None;
    egui::Modal::new(egui::Id::new((ctx.viewport_id(), "settings"))).show(ctx, |ui| {
        ui.set_width(520.0);
        ui.heading("Configuración");
        ui.label(path.display().to_string());
        egui::ScrollArea::vertical()
            .max_height(500.0)
            .show(ui, |ui| {
                ui.heading("Fuentes de la terminal");
                ui.label("Elegí una fuente instalada o cargá un archivo TTF, OTF o TTC.");
                edit_path(ui, "Normal", &mut settings.font_path);
                edit_path(ui, "Negrita", &mut settings.bold_font_path);
                edit_path(ui, "Cursiva", &mut settings.italic_font_path);
                ui.small("Automática usa Consolas (o la fuente predeterminada del sistema).");
                if ui.button("Restablecer fuentes").clicked() {
                    settings.font_path = None;
                    settings.bold_font_path = None;
                    settings.italic_font_path = None;
                }
                ui.separator();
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
                ui.collapsing("Diagnóstico", |ui| {
                    if notice.is_empty() { ui.label("Sin avisos."); } else { ui.label(notice); }
                    if blocked && ui.button("Reemplazar la sesión ilegible").clicked() {
                        action = Some(Action::ReplaceSession);
                    }
                });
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
    ui.push_id(label, |ui| {
        let fonts = crate::fonts::installed_monospace();
        let selected = path.as_ref().map_or_else(
            || "Automática".to_owned(),
            |path| {
                fonts.iter().find(|font| &font.path == path).map_or_else(
                    || {
                        path.file_name()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .into_owned()
                    },
                    |font| font.name.clone(),
                )
            },
        );
        ui.horizontal(|ui| {
            ui.add_sized([55.0, 24.0], egui::Label::new(label));
            egui::ComboBox::from_id_salt("installed_font")
                .selected_text(selected)
                .width(290.0)
                .height(240.0)
                .show_ui(ui, |ui| {
                    let id = ui.id().with("filter");
                    let mut filter = ui
                        .ctx()
                        .data_mut(|data| data.get_temp::<String>(id).unwrap_or_default());
                    ui.add(
                        egui::TextEdit::singleline(&mut filter)
                            .hint_text("Buscar fuente…")
                            .desired_width(270.0),
                    );
                    ui.ctx()
                        .data_mut(|data| data.insert_temp(id, filter.clone()));
                    ui.selectable_value(path, None, "Automática");
                    let filter = filter.to_lowercase();
                    for font in fonts
                        .iter()
                        .filter(|font| font.name.to_lowercase().contains(&filter))
                    {
                        ui.selectable_value(path, Some(font.path.clone()), &font.name)
                            .on_hover_text(font.path.display().to_string());
                    }
                });
            #[cfg(windows)]
            if ui.button("Archivo…").clicked()
                && let Some(file) = pick_font_file()
            {
                *path = Some(file);
            }
        });
        font_preview(ui, path.as_deref(), label);
        ui.collapsing("Ruta del archivo", |ui| {
            let mut text = path
                .as_ref()
                .map_or(String::new(), |p| p.to_string_lossy().into_owned());
            ui.horizontal(|ui| {
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut text)
                            .hint_text("Ruta a una fuente…")
                            .desired_width(450.0),
                    )
                    .changed()
                {
                    *path = if text.trim().is_empty() {
                        None
                    } else {
                        Some(text.trim().into())
                    };
                }
            });
            if let Some(path) = path
                && !path.is_file()
            {
                ui.colored_label(egui::Color32::LIGHT_RED, "No se encuentra el archivo.");
            }
        });
    });
}

#[cfg(windows)]
fn pick_font_file() -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::UI::Controls::Dialogs::{
        GetOpenFileNameW, OFN_EXPLORER, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OFN_PATHMUSTEXIST,
        OPENFILENAMEW,
    };
    let mut buffer = vec![0u16; 32768];
    let filter: Vec<u16> = "Fuentes (TTF, OTF, TTC)\0*.ttf;*.otf;*.ttc\0\0"
        .encode_utf16()
        .collect();
    let title: Vec<u16> = "Elegir fuente\0".encode_utf16().collect();
    // The buffers remain alive for the entire synchronous native dialog call.
    let mut dialog: OPENFILENAMEW = unsafe { std::mem::zeroed() };
    dialog.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
    // The picker is opened by a click in this app. Verify ownership in case
    // foreground focus changed while Windows was dispatching that click.
    unsafe {
        use windows_sys::Win32::{
            System::Threading::GetCurrentProcessId,
            UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId},
        };
        let window = GetForegroundWindow();
        let mut owner = 0;
        GetWindowThreadProcessId(window, &mut owner);
        if owner == GetCurrentProcessId() {
            dialog.hwndOwner = window;
        }
    }
    dialog.lpstrFilter = filter.as_ptr();
    dialog.lpstrTitle = title.as_ptr();
    dialog.lpstrFile = buffer.as_mut_ptr();
    dialog.nMaxFile = buffer.len() as u32;
    dialog.Flags = OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR | OFN_EXPLORER;
    if unsafe { GetOpenFileNameW(&mut dialog) } == 0 {
        return None;
    }
    let len = buffer.iter().position(|ch| *ch == 0)?;
    Some(std::ffi::OsString::from_wide(&buffer[..len]).into())
}

fn font_preview(ui: &mut egui::Ui, path: Option<&Path>, label: &str) {
    let Some(path) = path else { return };
    let key = ui.id().with("preview_path");
    let cached = ui
        .ctx()
        .data(|data| data.get_temp::<(PathBuf, Option<String>)>(key));
    let family_name = format!("settings_preview_{label}");
    let family = egui::FontFamily::Name(family_name.clone().into());
    let ready = ui.fonts(|fonts| fonts.definitions().families.contains_key(&family));
    if cached.as_ref().is_none_or(|(previous, _)| previous != path)
        || (!ready && cached.as_ref().is_some_and(|(_, error)| error.is_none()))
    {
        let result = crate::config::read_limited(path, 64 * 1024 * 1024).and_then(|bytes| {
            ttf_parser::Face::parse(&bytes, 0)
                .map_err(|error| anyhow::anyhow!("Fuente inválida: {error:?}"))?;
            let mut definitions = ui.fonts(|fonts| fonts.definitions().clone());
            definitions.font_data.insert(
                family_name.clone(),
                egui::FontData::from_owned(bytes).into(),
            );
            let mut names = vec![family_name];
            names.extend(definitions.families[&egui::FontFamily::Monospace].clone());
            definitions.families.insert(family.clone(), names);
            ui.ctx().set_fonts(definitions);
            ui.ctx().data_mut(|data| {
                let key = egui::Id::new("font_revision");
                let revision = data.get_temp::<u64>(key).unwrap_or(0);
                data.insert_temp(key, revision.wrapping_add(1));
            });
            Ok(())
        });
        let error = result.err().map(|error| format!("{error:#}"));
        ui.ctx()
            .data_mut(|data| data.insert_temp(key, (path.to_owned(), error)));
        ui.ctx().request_repaint();
        return;
    }
    if let Some((_, Some(error))) = cached {
        ui.colored_label(egui::Color32::LIGHT_RED, error);
    } else {
        ui.label(
            egui::RichText::new("Aa Bb 0123456789  {} [] =>").font(egui::FontId::new(17.0, family)),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn installed_font_preview_does_not_replace_terminal_font_and_rejects_bad_files() {
        let ctx = egui::Context::default();
        ctx.set_fonts(crate::fonts::basic_definitions());
        let Some(font) = crate::fonts::installed_monospace().first() else {
            return;
        };
        let mut original = Vec::new();
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            original = ctx
                .fonts(|fonts| fonts.definitions().families[&egui::FontFamily::Monospace].clone());
            egui::CentralPanel::default().show(ctx, |ui| {
                font_preview(ui, Some(&font.path), "Normal");
            });
        });
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            assert_eq!(
                ctx.fonts(
                    |fonts| fonts.definitions().families[&egui::FontFamily::Monospace].clone()
                ),
                original
            );
            assert_eq!(
                ctx.data(|data| data.get_temp::<u64>(egui::Id::new("font_revision"))),
                Some(1)
            );
            egui::CentralPanel::default().show(ctx, |ui| {
                font_preview(ui, Some(&font.path), "Normal");
            });
        });
        let dir = tempfile::tempdir().unwrap();
        let bad = dir.path().join("invalid.ttf");
        std::fs::write(&bad, b"invalid font").unwrap();
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                font_preview(ui, Some(&bad), "Normal");
                let cached = ctx
                    .data(|data| {
                        data.get_temp::<(PathBuf, Option<String>)>(ui.id().with("preview_path"))
                    })
                    .unwrap();
                assert!(cached.1.unwrap().contains("inválida"));
            });
            assert_eq!(
                ctx.data(|data| data.get_temp::<u64>(egui::Id::new("font_revision"))),
                Some(1)
            );
        });
    }
}
