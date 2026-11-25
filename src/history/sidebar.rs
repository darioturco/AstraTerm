use super::{Agent, Conversation, History};
use eframe::egui::{self, Color32, RichText};

fn color(agent: Agent) -> Color32 {
    match agent {
        Agent::Codex => Color32::from_rgb(111, 194, 255),
        Agent::Claude => Color32::from_rgb(236, 167, 120),
        Agent::OpenCode => Color32::from_rgb(132, 217, 174),
    }
}
fn date(ms: i64) -> String {
    time::OffsetDateTime::from_unix_timestamp_nanos(i128::from(ms) * 1_000_000)
        .map(|t| t.date().to_string())
        .unwrap_or_default()
}
pub(super) fn show(history: &mut History, ctx: &egui::Context) -> Option<Conversation> {
    if !history.open {
        return None;
    }
    let mut selected = None;
    let panel = egui::SidePanel::left("conversation_history").resizable(true).default_width(history.width).width_range(230.0..=550.0).show(ctx,|ui| {
        ui.horizontal(|ui| {
            ui.heading("Conversaciones");
            if ui.small_button("<").on_hover_text("Plegar historial (Ctrl+Shift+H)").clicked(){history.open=false;}
        });
        ui.horizontal(|ui| {
            if ui.add_enabled(!history.loading,egui::Button::new("Actualizar")).clicked(){history.refresh();}
            if history.loading{ui.spinner();ui.label("Leyendo historial...");}
        });
        ui.add(egui::TextEdit::singleline(&mut history.query).hint_text("Buscar titulo, modelo o carpeta").desired_width(f32::INFINITY));
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut history.filter,None,"Todos");
            for agent in [Agent::Codex,Agent::Claude,Agent::OpenCode] {ui.selectable_value(&mut history.filter,Some(agent),RichText::new(agent.label()).color(color(agent)));}
        });
        ui.checkbox(&mut history.show_archived,"Incluir archivadas");
        if !history.snapshot.warnings.is_empty(){ui.collapsing("Fuentes con problemas",|ui|{for warning in &history.snapshot.warnings{ui.colored_label(Color32::LIGHT_RED,warning);}});}
        let query=history.query.to_lowercase();
        let matches:Vec<_>=history.snapshot.conversations.iter().filter(|c| {
            (history.filter.is_none() || history.filter==Some(c.agent)) && (history.show_archived || !c.archived) &&
            (query.is_empty() || c.title.to_lowercase().contains(&query) || c.id.to_lowercase().contains(&query) || c.models.iter().any(|m|m.to_lowercase().contains(&query)) || c.cwd.as_ref().is_some_and(|p|p.to_string_lossy().to_lowercase().contains(&query)))
        }).collect();
        ui.label(RichText::new(format!("{} conversaciones locales",matches.len())).small().weak());
        ui.separator();
        if matches.is_empty() && !history.loading {ui.label("No hay conversaciones que coincidan.");}
        egui::ScrollArea::vertical().id_salt("conversation_list").show_rows(ui,82.0,matches.len(),|ui,range| {
            for index in range {
                let c=matches[index];
                ui.push_id((c.agent.label(),&c.id),|ui| {
                    egui::Frame::group(ui.style()).inner_margin(6.0).show(ui,|ui| {
                        ui.set_width((ui.available_width()-2.0).max(100.0));
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(c.agent.label()).color(color(c.agent)).strong());
                            ui.label(RichText::new(date(c.updated_ms)).small().weak()).on_hover_text("Ultima actividad (UTC)");
                            if ui.small_button("Reabrir").on_hover_text("Preparar la reanudacion en una pestana").clicked(){selected=Some(c.clone());}
                        });
                        ui.add(egui::Label::new(RichText::new(&c.title).strong()).truncate()).on_hover_text(format!("{}\n{}",c.title,c.cwd.as_ref().map_or("Carpeta no registrada".into(),|p|p.display().to_string())));
                        let model=c.models.last().map_or("Modelo no registrado",String::as_str);
                        ui.add(egui::Label::new(RichText::new(model).small().color(color(c.agent))).truncate()).on_hover_text(if c.models.is_empty(){"El historial no registra el modelo; no se infiere desde la configuracion actual.".into()}else{format!("Modelos registrados:\n{}",c.models.join("\n"))});
                    });
                });
            }
        });
    });
    history.width = panel.response.rect.width().clamp(230.0, 550.0);
    selected
}
