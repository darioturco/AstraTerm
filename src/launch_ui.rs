use crate::{
    config::Settings,
    history::Agent,
    model::{TabSpec, agent_command},
};
use eframe::egui;
pub enum Action {
    Start,
    Cancel,
}
pub fn show(
    ctx: &egui::Context,
    spec: &mut TabSpec,
    settings: &Settings,
    error: &str,
) -> Option<Action> {
    let mut action = None;
    egui::Modal::new(egui::Id::new((ctx.viewport_id(), "launch"))).show(ctx, |ui| {
        ui.set_width(520.0);
        ui.heading("Abrir en una pestaña");
        ui.horizontal(|ui| {
            if ui.button("Consola").clicked() {
                *spec = TabSpec::new(spec.cwd.clone(), settings.shell.clone());
            }
            for agent in [Agent::Claude, Agent::Codex, Agent::OpenCode] {
                if ui.button(agent.label()).clicked() {
                    *spec = TabSpec::new(spec.cwd.clone(), agent_command(agent.program(), vec![]));
                    spec.title = agent.label().into();
                    spec.custom_title = true;
                }
            }
        });
        ui.label("Título");
        if ui.text_edit_singleline(&mut spec.title).changed() {
            spec.custom_title = true;
        }
        let mut cwd = spec.cwd.to_string_lossy().into_owned();
        ui.label("Carpeta inicial");
        if ui.text_edit_singleline(&mut cwd).changed() {
            spec.cwd = cwd.into();
        }
        ui.label("Programa y argumentos (un campo por argumento)");
        if spec.command.is_empty() {
            spec.command.push(String::new());
        }
        egui::ScrollArea::vertical()
            .max_height(240.0)
            .show(ui, |ui| {
                for arg in &mut spec.command {
                    ui.text_edit_singleline(arg);
                }
            });
        ui.horizontal(|ui| {
            if ui.button("Agregar argumento").clicked() {
                spec.command.push(String::new());
            }
            if ui.button("Quitar argumento").clicked() && spec.command.len() > 1 {
                spec.command.pop();
            }
        });
        ui.label("Elegí un agente o un programa. La carpeta debe existir para poder iniciarlo.");
        if !error.is_empty() {
            ui.colored_label(egui::Color32::LIGHT_RED, error);
        }
        ui.horizontal(|ui| {
            if ui.button("Iniciar").on_hover_text("Ctrl+Enter").clicked()
                || ui.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::Enter))
            {
                action = Some(Action::Start);
            }
            if ui.button("Cancelar").clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                action = Some(Action::Cancel);
            }
        });
    });
    action
}
