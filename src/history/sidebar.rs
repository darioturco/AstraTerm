use super::{Agent, Conversation, History};
use eframe::egui::{self, Color32, Key, Modifiers, RichText};

fn color(agent: Agent) -> Color32 {
    match agent {
        Agent::Codex => Color32::from_rgb(111, 194, 255),
        Agent::Claude => Color32::from_rgb(236, 167, 120),
        Agent::OpenCode => Color32::from_rgb(132, 217, 174),
    }
}
fn date(ms: i64) -> String {
    if ms <= 0 {
        return "Sin fecha".into();
    }
    time::OffsetDateTime::from_unix_timestamp_nanos(i128::from(ms) * 1_000_000)
        .map(|t| t.date().to_string())
        .unwrap_or_else(|_| "Sin fecha".into())
}

pub(super) fn show(history: &mut History, ctx: &egui::Context) -> Option<Conversation> {
    if !history.open {
        return None;
    }
    let mut selected = None;
    let panel = egui::SidePanel::left(egui::Id::new((ctx.viewport_id(), "conversation_history")))
        .resizable(true).default_width(history.width).width_range(230.0..=550.0)
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.heading("Conversaciones");
                if ui.small_button("<").on_hover_text("Plegar historial (Ctrl+Shift+H)").clicked() {
                    history.open = false;
                    history.return_to_terminal = true;
                }
            });
            ui.horizontal(|ui| {
                if ui.add_enabled(!history.loading, egui::Button::new("Actualizar")).clicked() { history.refresh(); }
                if history.loading { ui.spinner(); ui.label("Leyendo historial..."); }
            });
            let mut reset_selection = false;
            // Bound the search to one row before centering its contents;
            // otherwise the horizontal layout consumes the entire panel height.
            let search = ui.horizontal(|ui| ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let clear = ui.small_button("×").on_hover_text("Limpiar búsqueda").clicked();
                if clear {history.query.clear(); reset_selection = true;}
                let response = ui.add(egui::TextEdit::singleline(&mut history.query)
                    .id_salt("history_search").hint_text("Buscar (Ctrl+Shift+F)").char_limit(200)
                    .margin(egui::Margin::same(4))
                    .desired_width((ui.available_width() - 8.0).max(40.0)));
                if std::mem::take(&mut history.focus_search) || clear { response.request_focus(); }
                reset_selection |= response.changed();
                response
            }).inner).inner;
            ui.horizontal_wrapped(|ui| {
                reset_selection |= ui.selectable_value(&mut history.filter, None, "Todos").changed();
                for agent in [Agent::Codex, Agent::Claude, Agent::OpenCode] {
                    reset_selection |= ui.selectable_value(&mut history.filter, Some(agent), RichText::new(agent.label()).color(color(agent))).changed();
                }
            });
            reset_selection |= ui.checkbox(&mut history.show_archived, "Incluir archivadas").changed();
            if !history.snapshot.warnings.is_empty() {
                ui.collapsing(RichText::new("Fuentes con problemas").color(Color32::LIGHT_RED), |ui| {
                    for warning in &history.snapshot.warnings { ui.colored_label(Color32::LIGHT_RED, warning); }
                });
            }
            let query = history.query.to_lowercase();
            let matches: Vec<_> = history.snapshot.conversations.iter().filter(|c| {
                (history.filter.is_none() || history.filter == Some(c.agent))
                    && (history.show_archived || !c.archived)
                    && (query.is_empty() || c.title.to_lowercase().contains(&query)
                        || c.id.to_lowercase().contains(&query)
                        || c.models.iter().any(|m| m.to_lowercase().contains(&query))
                        || c.cwd.as_ref().is_some_and(|p| p.to_string_lossy().to_lowercase().contains(&query)))
            }).collect();
            if reset_selection { history.selected = 0; }
            history.selected = history.selected.min(matches.len().saturating_sub(1));
            let mut moved = reset_selection;
            // Consume navigation here so it cannot also become terminal input.
            if search.has_focus() || search.lost_focus() {
                ui.input_mut(|i| {
                    if i.consume_key(Modifiers::NONE, Key::Escape) { history.return_to_terminal = true; }
                    if i.consume_key(Modifiers::NONE, Key::ArrowDown) {
                        history.selected = (history.selected + 1).min(matches.len().saturating_sub(1)); moved = true;
                    }
                    if i.consume_key(Modifiers::NONE, Key::ArrowUp) {
                        history.selected = history.selected.saturating_sub(1); moved = true;
                    }
                    if i.consume_key(Modifiers::NONE, Key::Enter) { selected = matches.get(history.selected).map(|c| (*c).clone()); }
                });
            }
            ui.label(RichText::new(format!("{} conversaciones locales", matches.len())).small().weak());
            ui.separator();
            if matches.is_empty() && !history.loading { ui.label("No hay conversaciones que coincidan."); }
            let mut scroll = egui::ScrollArea::vertical().id_salt("conversation_list");
            if moved { scroll = scroll.vertical_scroll_offset(history.selected as f32 * (103.0 + ui.spacing().item_spacing.y)); }
            scroll.show_rows(ui, 103.0, matches.len(), |ui, range| {
                for index in range {
                    let c = matches[index];
                    ui.push_id((c.agent.label(), &c.id), |ui| {
                        let mut frame = egui::Frame::group(ui.style()).inner_margin(6.0);
                        if search.has_focus() && index == history.selected { frame = frame.stroke(egui::Stroke::new(1.0_f32, color(c.agent))); }
                        frame.show(ui, |ui| {
                            ui.set_width((ui.available_width() - 2.0).max(100.0));
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(c.agent.label()).color(color(c.agent)).strong());
                                ui.label(RichText::new(date(c.updated_ms)).small().weak()).on_hover_text("Ultima actividad (UTC)");
                                if ui.small_button("Reabrir").on_hover_text("Abrir directamente en una pestaña; si ya está abierta, enfocarla").clicked() { selected = Some(c.clone()); }
                            });
                            ui.add(egui::Label::new(RichText::new(&c.title).strong()).truncate())
                                .on_hover_text(format!("{}\n{}", c.title, c.cwd.as_ref().map_or("Carpeta no registrada".into(), |p| p.display().to_string())));
                            if c.cwd.as_ref().is_none_or(|path| !path.is_dir()) {
                                ui.label(RichText::new("Carpeta no disponible: se pedirá corregirla").small().color(Color32::LIGHT_RED));
                            }
                            let model = c.models.last().map_or("Modelo no registrado", String::as_str);
                            ui.add(egui::Label::new(RichText::new(model).small().color(color(c.agent))).truncate())
                                .on_hover_text(if c.models.is_empty() { "El historial no registra el modelo; no se infiere desde la configuracion actual.".into() }
                                    else { format!("Modelos registrados:\n{}", c.models.join("\n")) });
                        });
                    });
                }
            });
        });
    history.width = panel.response.rect.width().clamp(230.0, 550.0);
    selected
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_conversation_is_visible_below_search_and_filters() {
        let ctx = egui::Context::default();
        crate::app::configure_style(&ctx);
        let dir = tempfile::tempdir().unwrap();
        let roots = super::super::Roots {
            codex: dir.path().join("codex"),
            claude: dir.path().join("claude"),
            opencode: dir.path().join("opencode"),
        };
        let mut history = History::with_roots(&ctx, roots);
        history.open = true;
        history.snapshot.conversations.push(Conversation {
            agent: Agent::Claude,
            id: "visible-fixture".into(),
            title: "Visible fixture".into(),
            cwd: Some(dir.path().into()),
            models: vec!["test-model".into()],
            updated_ms: 0,
            archived: false,
        });
        let mut visible = false;
        for _ in 0..3 {
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1000.0, 650.0),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    show(&mut history, ctx);
                },
            );
            visible = output.shapes.iter().any(|shape| {
                if let egui::Shape::Text(text) = &shape.shape {
                    let bounds = egui::Rect::from_min_size(text.pos, text.galley.size());
                    text.galley.job.text == "Visible fixture"
                        && shape.clip_rect.contains_rect(bounds)
                        && bounds.bottom() < 650.0
                } else {
                    false
                }
            });
        }
        assert!(
            visible,
            "The search row must leave room for filters and conversations"
        );
    }
}
