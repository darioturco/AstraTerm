use eframe::egui::{self, Key};

pub enum Scope<'a> {
    Tab(&'a str),
    Window { tabs: usize, active: usize },
}
#[derive(Debug, PartialEq)]
pub enum Action {
    Cancel,
    Confirm,
}

pub fn show(
    ctx: &egui::Context,
    scope: Scope<'_>,
    save_failed: bool,
    notice: &str,
) -> Option<Action> {
    let mut action = None;
    egui::Modal::new(egui::Id::new((ctx.viewport_id(), "close_confirmation"))).show(ctx, |ui| {
        ui.set_width(430.0);
        let window = matches!(scope, Scope::Window { .. });
        ui.heading(if save_failed { "¿Cerrar sin guardar la disposición?" } else if window { "¿Cerrar esta ventana?" } else { "¿Cerrar esta pestaña?" });
        ui.add_space(8.0);
        if save_failed {
            ui.label("No se pudo guardar la disposición. Si cerrás ahora, no se conservarán los últimos cambios de las pestañas.");
            ui.collapsing("Ver detalle", |ui| { ui.label(notice); });
        } else {
            match scope {
                Scope::Tab(title) => {
                    ui.label(egui::RichText::new(title).strong());
                    ui.label("Se detendrán la consola y los programas de esta pestaña. Las demás seguirán abiertas.");
                }
                Scope::Window { tabs, active } => {
                    ui.label(format!("Se cerrarán las {tabs} pestañas de esta ventana y sus programas. Hay {active} con actividad."));
                    ui.label("Las tareas en curso se interrumpirán. Las conversaciones guardadas por cada agente seguirán en el historial.");
                }
            }
        }
        ui.add_space(12.0);
        // Consume plain Enter before egui can activate a focused destructive button.
        let cancel_enter = ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Enter));
        ui.horizontal(|ui| {
            let cancel = ui.add_sized([120.0, 32.0], egui::Button::new("Cancelar"));
            if ui.memory(|memory| memory.focused().is_none()) { cancel.request_focus(); }
            if cancel.clicked() || cancel_enter || ui.input(|i| i.key_pressed(Key::Escape)) { action = Some(Action::Cancel); }
            let label = if save_failed { "Cerrar sin guardar" } else if window { "Cerrar esta ventana" } else { "Cerrar pestaña" };
            if ui.add_sized([175.0, 32.0], egui::Button::new(label).fill(egui::Color32::from_rgb(115, 43, 48)))
                .on_hover_text("Confirmar cierre (Ctrl+Enter)").clicked()
                || ui.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, Key::Enter)) {
                action = Some(Action::Confirm);
            }
        });
    });
    action
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn close_dialog_requires_explicit_confirmation_for_both_scopes() {
        for window in [false, true] {
            for failed in [false, true] {
                for (key, modifiers, expected) in [
                    (Key::Enter, egui::Modifiers::NONE, Action::Cancel),
                    (Key::Escape, egui::Modifiers::NONE, Action::Cancel),
                    (Key::Enter, egui::Modifiers::CTRL, Action::Confirm),
                ] {
                    let ctx = egui::Context::default();
                    let scope = || {
                        if window {
                            Scope::Window { tabs: 3, active: 2 }
                        } else {
                            Scope::Tab("Claude")
                        }
                    };
                    let _ = ctx.run(egui::RawInput::default(), |ctx| {
                        assert_eq!(show(ctx, scope(), failed, "Error"), None);
                    });
                    let mut input = egui::RawInput {
                        modifiers,
                        ..Default::default()
                    };
                    input.events.push(egui::Event::Key {
                        key,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers,
                    });
                    let mut actual = None;
                    let _ = ctx.run(input, |ctx| {
                        actual = show(ctx, scope(), failed, "Error");
                    });
                    assert_eq!(actual, Some(expected));
                }
            }
        }
    }
}
