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
    egui::Modal::new(egui::Id::new("launch")).show(ctx,|ui| {
        ui.set_width(520.0);ui.heading("Launch in a tab");
        ui.horizontal(|ui| {
            if ui.button("Shell").clicked(){*spec=TabSpec::new(spec.cwd.clone(),settings.shell.clone());}
            for agent in [Agent::Claude,Agent::Codex,Agent::OpenCode] {
                if ui.button(agent.label()).clicked(){
                    *spec=TabSpec::new(spec.cwd.clone(),agent_command(agent.program(),vec![]));
                    spec.title=agent.label().into();
                    spec.custom_title=true;
                }
            }
        });
        ui.label("Title");if ui.text_edit_singleline(&mut spec.title).changed(){spec.custom_title=true;}
        let mut cwd=spec.cwd.to_string_lossy().into_owned();ui.label("Starting directory");
        if ui.text_edit_singleline(&mut cwd).changed(){spec.cwd=cwd.into();}
        ui.label("Program and arguments (one field per argument)");
        if spec.command.is_empty(){spec.command.push(String::new());}
        egui::ScrollArea::vertical().max_height(240.0).show(ui,|ui|{for arg in &mut spec.command{ui.text_edit_singleline(arg);}});
        ui.horizontal(|ui| {
            if ui.button("Add argument").clicked(){spec.command.push(String::new());}
            if ui.button("Remove argument").clicked() && spec.command.len()>1{spec.command.pop();}
        });
        ui.label("Agent tabs reopen with this command ready to start; conversation resume is handled by the agent itself.");
        if !error.is_empty(){ui.colored_label(egui::Color32::LIGHT_RED,error);}
        ui.horizontal(|ui| {
            if ui.button("Start").on_hover_text("Ctrl+Enter").clicked() || ui.input(|i|i.modifiers.ctrl && i.key_pressed(egui::Key::Enter)){action=Some(Action::Start);}
            if ui.button("Cancel").clicked() || ui.input(|i|i.key_pressed(egui::Key::Escape)){action=Some(Action::Cancel);}
        });
    });
    action
}
