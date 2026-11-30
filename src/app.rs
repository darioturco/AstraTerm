mod desktop;
pub(crate) use desktop::Desktop;

use crate::{
    Args, config::Settings, fonts, history, launch_ui, model::TabSpec, session, settings_ui,
    terminal::Terminal, view,
};
use eframe::egui::{self, Event, Key};
use std::path::PathBuf;

struct Tab {
    id: u64,
    spec: TabSpec,
    terminal: Option<Terminal>,
    error: Option<String>,
    view: view::State,
    focused: bool,
    unread: bool,
    attention: bool,
    seen_attention: u64,
    seen_completed: u64,
}
impl Tab {
    fn dormant(id: u64, spec: TabSpec) -> Self {
        Self {
            id,
            spec,
            terminal: None,
            error: None,
            view: view::State::default(),
            focused: false,
            unread: false,
            attention: false,
            seen_attention: 0,
            seen_completed: 0,
        }
    }

    fn start(id: u64, spec: TabSpec, settings: &Settings, ctx: &egui::Context) -> Self {
        Self::try_start(id, spec.clone(), settings, ctx).unwrap_or_else(|error| {
            let mut tab = Self::dormant(id, spec);
            tab.error = Some(format!("No se pudo iniciar el programa: {error:#}"));
            tab
        })
    }

    fn try_start(
        id: u64,
        spec: TabSpec,
        settings: &Settings,
        ctx: &egui::Context,
    ) -> anyhow::Result<Self> {
        let wake = ctx.clone();
        let grid_id = egui::Id::new((ctx.viewport_id(), "terminal_grid_size"));
        let (rows, cols) = ctx
            .data(|data| data.get_temp::<(u16, u16)>(grid_id))
            .unwrap_or((24, 80));
        let mut terminal = spec
            .builder_with_shell(&settings.shell)
            .and_then(|mut command| {
                crate::terminal::configure_claude(&mut command, settings.compact_claude);
                Terminal::spawn_sized(command, settings.scrollback, rows, cols, move || {
                    wake.request_repaint()
                })
            })?;
        terminal.parser.callbacks_mut().foreground = settings.foreground;
        terminal.parser.callbacks_mut().background = settings.background;
        Ok(Self {
            id,
            spec,
            terminal: Some(terminal),
            error: None,
            view: view::State::default(),
            focused: false,
            unread: false,
            attention: false,
            seen_attention: 0,
            seen_completed: 0,
        })
    }
    fn running(&self) -> bool {
        self.terminal.as_ref().is_some_and(|t| t.running)
    }
    fn needs_close_confirmation(&self, shell: &[String]) -> bool {
        self.running() && self.has_activity(shell)
    }
    fn has_activity(&self, shell: &[String]) -> bool {
        self.terminal.as_ref().is_some_and(|terminal| {
            terminal.user_input
                || self.spec.command != shell
                || terminal.parser.callbacks().command_running == Some(true)
        })
    }
}
#[derive(Clone, Copy)]
enum Close {
    Tab(u64),
    Window,
}
pub(crate) struct App {
    managed: bool,
    session_blocked: bool,
    replace_session_requested: bool,
    new_window: bool,
    detach_tab: Option<u64>,
    bar_rect: egui::Rect,
    tab_rects: Vec<(u64, egui::Rect)>,
    drop_index: Option<usize>,
    dragging: bool,
    start_initial: bool,
    tabs: Vec<Tab>,
    active: usize,
    next_id: u64,
    focus_terminal: bool,
    closing: Option<Close>,
    allow_close: bool,
    save_failed: bool,
    discard_session: bool,
    rename: Option<(u64, String)>,
    notice: String,
    settings: Settings,
    config_path: PathBuf,
    settings_draft: Option<Settings>,
    settings_error: String,
    launcher: Option<(Option<u64>, TabSpec)>,
    launch_error: String,
    store: Option<session::Store>,
    last_session: Option<session::Session>,
    last_save: std::time::Instant,
    history: history::History,
    drag_tab: Option<u64>,
}
pub(crate) fn configure_style(ctx: &egui::Context) {
    ctx.set_theme(egui::Theme::Dark);
    ctx.style_mut(|style| {
        style.spacing.button_padding = egui::vec2(10.0, 6.0);
        style.spacing.item_spacing = egui::vec2(8.0, 7.0);
        style.visuals.selection.bg_fill = egui::Color32::from_rgb(35, 86, 110);
        style.visuals.panel_fill = egui::Color32::from_rgb(24, 28, 36);
    });
}
impl App {
    pub(crate) fn new(cc: &eframe::CreationContext<'_>, args: Args, profile: PathBuf) -> Self {
        configure_style(&cc.egui_ctx);
        let config_path = profile.join("config.toml");
        let (mut settings, mut notice) = match Settings::load(&config_path) {
            Ok(s) => (s, String::new()),
            Err(e) => (Settings::default(), format!("Configuración: {e:#}")),
        };
        match fonts::definitions(&settings) {
            Ok(fonts) => cc.egui_ctx.set_fonts(fonts),
            Err(e) => {
                cc.egui_ctx.set_fonts(fonts::basic_definitions());
                notice = format!("Fuentes: {e:#}");
                settings.font_path = None;
                settings.bold_font_path = None;
                settings.italic_font_path = None;
                settings.fallback_fonts.clear();
            }
        }
        let explicit = args.no_restore || !args.command.is_empty() || args.cwd.is_some();
        let (mut store, restored) = match session::Store::acquire(&profile) {
            Ok(mut store) => {
                let loaded = match store.load() {
                    Ok(session) => session,
                    Err(e) => {
                        notice = format!("Sesión guardada conservada: {e:#}");
                        None
                    }
                };
                (Some(store), loaded)
            }
            Err(e) => {
                notice = format!("{e:#}");
                (None, None)
            }
        };
        let initial_cwd = std::env::current_dir().unwrap_or_else(|_| ".".into());
        let cwd = args
            .cwd
            .map(|p| {
                if p.is_absolute() {
                    p
                } else {
                    initial_cwd.join(p)
                }
            })
            .unwrap_or(initial_cwd);
        let command = if args.command.is_empty() {
            settings.shell.clone()
        } else {
            args.command
        };
        let restoring = !explicit && restored.as_ref().is_some_and(|s| !s.tabs.is_empty());
        let (tabs, active) = if restoring {
            let saved = restored.as_ref().unwrap();
            (
                saved
                    .tabs
                    .iter()
                    .enumerate()
                    .map(|(i, spec)| Tab::dormant(i as u64 + 1, spec.clone()))
                    .collect(),
                saved.active,
            )
        } else {
            (vec![Tab::dormant(1, TabSpec::new(cwd, command))], 0)
        };
        let next_id = tabs.len() as u64 + 1;
        // An unreadable session is never replaced by automatic saving.
        let mut history = history::History::new(&cc.egui_ctx);
        if let Some(saved) = &restored {
            history.width = f32::from(saved.layout.history_width);
        }
        let last_session = if explicit { None } else { restored };
        Self {
            managed: false,
            session_blocked: false,
            replace_session_requested: false,
            new_window: false,
            detach_tab: None,
            bar_rect: egui::Rect::NOTHING,
            tab_rects: Vec::new(),
            drop_index: None,
            dragging: false,
            start_initial: !restoring,
            tabs,
            active,
            next_id,
            focus_terminal: true,
            closing: None,
            allow_close: false,
            save_failed: false,
            discard_session: false,
            rename: None,
            notice,
            settings,
            config_path,
            settings_draft: None,
            settings_error: String::new(),
            launcher: None,
            launch_error: String::new(),
            store: store.take(),
            last_session,
            last_save: std::time::Instant::now(),
            history,
            drag_tab: None,
        }
    }
    fn snapshot(&self) -> session::Session {
        session::Session {
            version: 1,
            windows: Vec::new(),
            active: self.active,
            tabs: self.tabs.iter().map(|t| t.spec.for_session()).collect(),
            layout: session::Layout {
                history_open: self.history.open,
                history_width: self.history.width.round().clamp(230.0, 550.0) as u16,
            },
        }
    }
    fn launch_tab(
        &mut self,
        target: Option<u64>,
        spec: TabSpec,
        ctx: &egui::Context,
    ) -> anyhow::Result<()> {
        let replace = target
            .map(|id| {
                self.tabs
                    .iter()
                    .position(|t| t.id == id)
                    .ok_or_else(|| anyhow::anyhow!("La pestaña original ya no existe"))
            })
            .transpose()?;
        anyhow::ensure!(
            replace.is_some() || self.tabs.len() < self.settings.max_tabs,
            "Se alcanzó el límite de pestañas"
        );
        if let Some(index) = replace {
            anyhow::ensure!(!self.tabs[index].running(), "La pestaña sigue en ejecución");
        }
        let id = replace.map_or(self.next_id, |index| self.tabs[index].id);
        // Spawn first: failure keeps the launcher draft and existing layout intact.
        let tab = Tab::try_start(id, spec, &self.settings, ctx)?;
        if let Some(index) = replace {
            self.tabs[index] = tab;
            self.active = index;
        } else {
            self.tabs.push(tab);
            self.next_id += 1;
            self.active = self.tabs.len() - 1;
            self.history.open = false;
        }
        self.focus_terminal = true;
        Ok(())
    }
    fn resume_conversation(&mut self, conversation: history::Conversation, ctx: &egui::Context) {
        match conversation.resume_spec() {
            Ok(spec) => {
                if let Some(index) = self.tabs.iter().position(|tab| {
                    tab.running() && tab.spec.cwd == spec.cwd && tab.spec.command == spec.command
                }) {
                    self.active = index;
                    self.focus_terminal = true;
                    return;
                }
                if let Err(error) = self.launch_tab(None, spec.clone(), ctx) {
                    self.launcher = Some((None, spec));
                    self.launch_error = format!("No se pudo reabrir la conversación: {error:#}");
                }
            }
            Err(error) => self.notice = format!("No se puede reabrir: {error:#}"),
        }
    }
    fn move_tab(&mut self, from: usize, to: usize) {
        if from == to || from >= self.tabs.len() || to >= self.tabs.len() {
            return;
        }
        let active = self.tabs[self.active].id;
        let tab = self.tabs.remove(from);
        self.tabs.insert(to, tab);
        self.active = self.tabs.iter().position(|tab| tab.id == active).unwrap();
        self.focus_terminal = true;
    }
    fn save_session(&mut self, force: bool) -> bool {
        if self.managed {
            return true;
        }
        let snapshot = self.snapshot();
        if self.last_session.as_ref() == Some(&snapshot)
            || !force && self.last_save.elapsed() < std::time::Duration::from_secs(1)
        {
            return true;
        }
        self.last_save = std::time::Instant::now();
        let Some(store) = &self.store else {
            return false;
        };
        match store.save(&snapshot) {
            Ok(()) => {
                self.last_session = Some(snapshot);
                true
            }
            Err(e) => {
                self.notice = format!("No se guardó la sesión: {e:#}");
                false
            }
        }
    }
    fn add_tab(&mut self, ctx: &egui::Context) {
        if self.tabs.len() >= self.settings.max_tabs {
            self.notice = format!("Límite: {} pestañas", self.settings.max_tabs);
            return;
        }
        let spec = TabSpec::new(
            self.tabs[self.active].spec.cwd.clone(),
            self.settings.shell.clone(),
        );
        self.tabs
            .push(Tab::start(self.next_id, spec, &self.settings, ctx));
        self.next_id += 1;
        self.active = self.tabs.len() - 1;
        self.history.open = false;
        self.focus_terminal = true;
    }
    fn close(&mut self, what: Close, ctx: &egui::Context) {
        match what {
            Close::Window => {
                if !self.discard_session
                    && !self.save_session(true)
                    && self
                        .tabs
                        .iter()
                        .any(|tab| tab.has_activity(&self.settings.shell))
                {
                    self.save_failed = true;
                    self.closing = Some(Close::Window);
                    return;
                }
                self.allow_close = true;
                if !self.managed {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
            Close::Tab(id) => {
                if self.tabs.len() == 1 {
                    self.close(Close::Window, ctx);
                    return;
                }
                if let Some(index) = self.tabs.iter().position(|t| t.id == id) {
                    self.tabs.remove(index);
                    if self.tabs.is_empty() {
                        self.close(Close::Window, ctx);
                    } else {
                        if index < self.active {
                            self.active -= 1;
                        }
                        self.active = self.active.min(self.tabs.len() - 1);
                    }
                    self.focus_terminal = true;
                }
            }
        }
        self.closing = None;
    }
    fn request_close(&mut self, what: Close, ctx: &egui::Context) {
        let running = match what {
            Close::Window => self
                .tabs
                .iter()
                .any(|tab| tab.needs_close_confirmation(&self.settings.shell)),
            Close::Tab(id) => self
                .tabs
                .iter()
                .find(|t| t.id == id)
                .is_some_and(|tab| tab.needs_close_confirmation(&self.settings.shell)),
        };
        if running {
            self.closing = Some(what);
        } else {
            self.close(what, ctx);
        }
    }
    fn shortcuts(&mut self, ctx: &egui::Context) {
        if self.closing.is_some()
            || self.rename.is_some()
            || self.settings_draft.is_some()
            || self.launcher.is_some()
        {
            return;
        }
        let mut actions = Vec::new();
        ctx.input_mut(|i| {
            i.events.retain(|event| {
                if let Event::Key {
                    key,
                    modifiers: m,
                    pressed: true,
                    repeat: false,
                    ..
                } = event
                {
                    let action = if (m.ctrl && m.shift || m.mac_cmd) && *key == Key::T {
                        Some(0)
                    } else if (m.ctrl && m.shift || m.mac_cmd) && *key == Key::W {
                        Some(1)
                    } else if m.ctrl && m.shift && *key == Key::P {
                        Some(4)
                    } else if m.ctrl && m.shift && *key == Key::H {
                        Some(5)
                    } else if m.ctrl && m.shift && *key == Key::F {
                        Some(6)
                    } else if (m.ctrl || m.mac_cmd) && !m.shift && *key == Key::F {
                        Some(7)
                    } else if m.alt && m.shift && *key == Key::ArrowLeft {
                        Some(8)
                    } else if m.alt && m.shift && *key == Key::ArrowRight {
                        Some(9)
                    } else if m.ctrl && *key == Key::Tab {
                        Some(if m.shift { 3 } else { 2 })
                    } else {
                        None
                    };
                    if let Some(action) = action {
                        actions.push(action);
                        return false;
                    }
                }
                true
            })
        });
        for action in actions {
            match action {
                0 => self.add_tab(ctx),
                1 => self.request_close(Close::Tab(self.tabs[self.active].id), ctx),
                2 => {
                    self.active = (self.active + 1) % self.tabs.len();
                    self.focus_terminal = true;
                }
                4 => {
                    self.launcher = Some((
                        None,
                        TabSpec::new(
                            self.tabs[self.active].spec.cwd.clone(),
                            self.settings.shell.clone(),
                        ),
                    ));
                    self.launch_error.clear();
                }
                5 => {
                    self.history.open = !self.history.open;
                    self.focus_terminal = true;
                }
                6 => {
                    self.history.open = true;
                    self.history.focus_search = true;
                    self.focus_terminal = false;
                }
                7 => {
                    self.focus_terminal = !self.tabs[self.active].view.toggle_search();
                }
                8 => self.move_tab(self.active, self.active.saturating_sub(1)),
                9 => self.move_tab(self.active, (self.active + 1).min(self.tabs.len() - 1)),
                3 => {
                    self.active = (self.active + self.tabs.len() - 1) % self.tabs.len();
                    self.focus_terminal = true;
                }
                _ => {}
            }
        }
    }
}
impl App {
    fn show(&mut self, ctx: &egui::Context) {
        if ctx.input(|i| i.viewport().close_requested()) && !self.allow_close {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.request_close(Close::Window, ctx);
        }
        if self.tabs.is_empty() {
            return;
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(33));
        for (index, tab) in self.tabs.iter_mut().enumerate() {
            if let Some(terminal) = &mut tab.terminal {
                let was_running = terminal.running;
                let generation = terminal.generation;
                terminal.poll();
                let callbacks = terminal.parser.callbacks();
                if index != self.active {
                    tab.unread |= generation != terminal.generation;
                    let alert = was_running && !terminal.running
                        || callbacks.attention != tab.seen_attention
                        || callbacks.completed != tab.seen_completed;
                    tab.attention |= alert;
                    if alert && self.settings.notifications {
                        ctx.send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(
                            egui::UserAttentionType::Informational,
                        ));
                    }
                } else {
                    tab.unread = false;
                    tab.attention = false;
                }
                tab.seen_attention = callbacks.attention;
                tab.seen_completed = callbacks.completed;
                if !tab.spec.custom_title && !terminal.parser.callbacks().title.is_empty() {
                    tab.spec.title = terminal.parser.callbacks().title.clone();
                }
            }
        }
        self.history.poll();
        if ctx.input(|i| i.focused) && !self.dragging {
            self.shortcuts(ctx);
        }
        if self.tabs.is_empty() {
            return;
        }
        let mut close = None;
        let mut add = false;
        let mut restart = false;
        let mut replace_session = false;
        let mut reorder = None;
        self.tab_rects.clear();
        let tab_panel = egui::TopBottomPanel::top(egui::Id::new((ctx.viewport_id(), "tabs"))).show(ctx, |ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                if ui.add_sized([30.0, 30.0], egui::Button::new(egui::RichText::new("⚙").size(26.0)).frame(false))
                    .on_hover_text("Configuración").clicked() {
                    self.settings_draft = Some(self.settings.clone());
                    self.settings_error.clear();
                }
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center).with_main_wrap(true), |ui| {
                if ui
                    .add_sized([92.0, 28.0], egui::Button::new("Historial").selected(self.history.open))
                    .on_hover_text("Mostrar/plegar conversaciones (Ctrl+Shift+H)")
                    .clicked()
                {
                    self.history.open = !self.history.open;
                    self.focus_terminal = true;
                }
                ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                for (index, tab) in self.tabs.iter().enumerate() {
                    let short_title: String = tab.spec.title.chars().take(24).collect();
                    let activity = if tab.attention {" !"} else if tab.unread {" •"} else if tab.terminal.as_ref().is_some_and(|t| t.parser.callbacks().command_running == Some(true)) {" ↻"} else if tab.terminal.as_ref().is_some_and(|t|t.last_output.is_some_and(|time|time.elapsed()<std::time::Duration::from_millis(700))) {" ·"} else if tab.running() {""} else if tab.terminal.is_none() && tab.error.is_none() {" (guardada)"} else {" (finalizada)"};
                    let mut label = egui::RichText::new(format!("{short_title}{activity}"));
                    if tab.attention {label=label.color(egui::Color32::from_rgb(255,190,100));}
                    else if tab.unread {label=label.color(egui::Color32::from_rgb(110,210,240));}
                    let response = ui.add(egui::Button::selectable(self.active == index, label)
                        .sense(egui::Sense::click_and_drag()));
                    self.tab_rects.push((tab.id, response.rect));
                    if response.drag_started() && response.dragged_by(egui::PointerButton::Primary) { self.drag_tab = Some(tab.id); }
                    let response = response.on_hover_text(format!("{}\n{}\nArrastrá para reordenar, juntar ventanas o separar pestañas. Alt+Shift+←/→\n• salida sin leer · salida reciente ! atención",tab.spec.title,tab.spec.cwd.display()));
                    if response.clicked() && !self.dragging {
                        self.active = index;
                        self.focus_terminal = true;
                    }
                    response.context_menu(|ui| {
                        if !tab.running() {
                            if let Some(terminal) = &tab.terminal { ui.label(&terminal.status); }
                            if ui.button(if tab.terminal.is_none() { "Iniciar" } else { "Reiniciar" }).clicked() {
                                self.active = index;
                                restart = true;
                                ui.close();
                            }
                            if ui.button("Editar comando…").clicked() {
                                self.launcher = Some((Some(tab.id), tab.spec.clone()));
                                self.launch_error.clear();
                                ui.close();
                            }
                            ui.separator();
                        }
                        if ui.button("Renombrar").clicked() {
                            self.rename = Some((tab.id, tab.spec.title.clone()));
                            ui.close();
                        }
                        if ui.button("Mover a la izquierda").clicked() { reorder=Some((index,index.saturating_sub(1)));ui.close(); }
                        if ui.button("Mover a la derecha").clicked() { reorder=Some((index,(index+1).min(self.tabs.len()-1)));ui.close(); }
                        if ui.button("Separar en otra ventana").clicked() { self.detach_tab = Some(tab.id); ui.close(); }
                        if ui.button("Cerrar").clicked() {
                            close = Some(tab.id);
                            ui.close();
                        }
                    });
                    if ui
                        .small_button("x")
                        .on_hover_text("Cerrar pestaña (Ctrl+Shift+W)")
                        .clicked()
                    {
                        close = Some(tab.id);
                    }
                    ui.separator();
                }
                add = ui
                    .button("+")
                    .on_hover_text("Nueva consola (Ctrl+Shift+T)")
                    .clicked();
                if ui.button("Ventana +").on_hover_text("Abrir otra ventana de AstraTerm").clicked() { self.new_window = true; }
                });
            });
        });
        self.bar_rect = tab_panel.response.rect;
        if let Some(index) = self.drop_index {
            let rect = self.tab_rects.get(index).map(|(_, r)| *r);
            let (x, top, bottom) = rect.map_or_else(
                || {
                    self.tab_rects.last().map_or(
                        (
                            110.0,
                            self.bar_rect.top() + 3.0,
                            self.bar_rect.bottom() - 3.0,
                        ),
                        |(_, r)| (r.right() + 3.0, r.top(), r.bottom()),
                    )
                },
                |r| (r.left() - 3.0, r.top(), r.bottom()),
            );
            ctx.layer_painter(egui::LayerId::new(
                egui::Order::Foreground,
                egui::Id::new((ctx.viewport_id(), "tab_drop")),
            ))
            .line_segment(
                [egui::pos2(x, top), egui::pos2(x, bottom)],
                egui::Stroke::new(3.0_f32, egui::Color32::LIGHT_BLUE),
            );
        }
        if let Some((from, to)) = reorder {
            self.move_tab(from, to);
        }
        if let Some(conversation) = self.history.show(ctx) {
            self.resume_conversation(conversation, ctx);
        }
        if std::mem::take(&mut self.history.return_to_terminal) {
            self.focus_terminal = true;
        }
        egui::CentralPanel::default()
            .frame(
                egui::Frame::NONE
                    .fill(egui::Color32::from_rgb(
                        self.settings.background[0],
                        self.settings.background[1],
                        self.settings.background[2],
                    ))
                    .inner_margin(8.0),
            )
            .show(ctx, |ui| {
                let size = view::dimensions(ui, &self.settings);
                let grid_id = egui::Id::new((ctx.viewport_id(), "terminal_grid_size"));
                ctx.data_mut(|data| data.insert_temp(grid_id, size));
                // Wait for the actual first layout before starting the child.
                // Otherwise a fast TUI can cache the provisional 80-column PTY.
                if std::mem::take(&mut self.start_initial) {
                    let tab = &self.tabs[self.active];
                    self.tabs[self.active] = Tab::start(tab.id, tab.spec.clone(), &self.settings, ctx);
                }
                let tab = &mut self.tabs[self.active];
                if tab.terminal.is_none() && tab.error.is_none() {
                ui.heading("Pestaña guardada");ui.label(tab.spec.cwd.display().to_string());
                if tab.spec.command.is_empty(){ui.label("El comando contenía credenciales y no se guardó. Iniciar abre la consola configurada.");}
                else {ui.monospace(format!("{:?}",tab.spec.command));}
                ui.label("Esta pestaña está lista para iniciar.");restart |= ui.button("Iniciar pestaña guardada").clicked();
            }
            if let Some(error) = &tab.error {
                    ui.colored_label(egui::Color32::LIGHT_RED, error);
                }
                if let Some(terminal) = &mut tab.terminal {
                    ui.push_id(tab.id, |ui| {
                        view::show(
                            ui,
                            terminal,
                            self.focus_terminal,
                            &self.settings,
                            self.closing.is_none()
                                && self.rename.is_none()
                                && self.settings_draft.is_none() && self.launcher.is_none() && !self.dragging,
                            &mut tab.view,
                        )
                    });
                    self.focus_terminal = false;
                }
            });
        if add {
            self.add_tab(ctx);
        }
        if let Some(id) = close {
            self.request_close(Close::Tab(id), ctx);
        }
        if restart {
            let tab = &self.tabs[self.active];
            let mut spec = tab.spec.clone();
            if spec.command.is_empty() {
                spec.command = self.settings.shell.clone();
            }
            self.tabs[self.active] = Tab::start(tab.id, spec, &self.settings, ctx);
            self.focus_terminal = true;
        }
        if let Some(what) = self.closing {
            let title = if let Close::Tab(id) = what {
                self.tabs
                    .iter()
                    .find(|tab| tab.id == id)
                    .map(|tab| tab.spec.title.as_str())
            } else {
                None
            };
            let scope = if matches!(what, Close::Window) || self.tabs.len() == 1 {
                crate::close_ui::Scope::Window {
                    tabs: self.tabs.len(),
                    active: self
                        .tabs
                        .iter()
                        .filter(|tab| tab.needs_close_confirmation(&self.settings.shell))
                        .count(),
                }
            } else {
                crate::close_ui::Scope::Tab(title.unwrap_or(""))
            };
            match crate::close_ui::show(ctx, scope, self.save_failed, &self.notice) {
                Some(crate::close_ui::Action::Cancel) => {
                    self.save_failed = false;
                    self.closing = None;
                    self.focus_terminal = true;
                }
                Some(crate::close_ui::Action::Confirm) => {
                    if self.save_failed {
                        self.discard_session = true;
                    }
                    self.close(what, ctx);
                }
                None => {}
            }
        }
        if let Some((id, mut title)) = self.rename.take() {
            let mut done = false;
            egui::Modal::new(egui::Id::new((ctx.viewport_id(), "rename"))).show(ctx, |ui| {
                ui.heading("Renombrar pestaña");
                let response = ui.text_edit_singleline(&mut title);
                response.request_focus();
                if ui.button("Guardar").clicked() || ui.input(|i| i.key_pressed(Key::Enter)) {
                    if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == id) {
                        tab.spec.title = title.chars().take(80).collect();
                        tab.spec.custom_title = true;
                    }
                    done = true;
                    self.focus_terminal = true;
                }
                if ui.button("Cancelar").clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
                    done = true;
                    self.focus_terminal = true;
                }
            });
            if !done {
                self.rename = Some((id, title));
            }
        }
        if let Some(mut draft) = self.settings_draft.take() {
            let action = settings_ui::show(
                ctx,
                &mut draft,
                &self.config_path,
                &self.settings_error,
                &self.notice,
                self.session_blocked || self.store.as_ref().is_some_and(|store| store.blocked),
            );
            match action {
                Some(settings_ui::Action::ReplaceSession) => {
                    replace_session = true;
                    self.settings_draft = Some(draft);
                }
                Some(settings_ui::Action::Cancel) => self.focus_terminal = true,
                Some(settings_ui::Action::Save) => {
                    let result = draft
                        .validate()
                        .and_then(|_| fonts::definitions(&draft))
                        .and_then(|fonts| {
                            draft.save(&self.config_path)?;
                            Ok(fonts)
                        });
                    match result {
                        Ok(fonts) => {
                            ctx.set_fonts(fonts);
                            self.settings = draft;
                            self.focus_terminal = true;
                            for tab in &mut self.tabs {
                                if let Some(t) = &mut tab.terminal {
                                    t.parser.callbacks_mut().foreground = self.settings.foreground;
                                    t.parser.callbacks_mut().background = self.settings.background;
                                }
                            }
                        }
                        Err(e) => {
                            self.settings_error = format!("{e:#}");
                            self.settings_draft = Some(draft);
                        }
                    }
                }
                Some(settings_ui::Action::Reload) => {
                    match Settings::load(&self.config_path) {
                        Ok(loaded) => {
                            draft = loaded;
                            self.settings_error.clear();
                        }
                        Err(e) => self.settings_error = format!("{e:#}"),
                    };
                    self.settings_draft = Some(draft);
                }
                None => self.settings_draft = Some(draft),
            }
        }
        if replace_session && self.managed {
            self.replace_session_requested = true;
        }
        if replace_session && !self.managed {
            let snapshot = self.snapshot();
            match self.store.as_mut().unwrap().replace_unreadable(&snapshot) {
                Ok(()) => {
                    self.last_session = Some(snapshot);
                    self.notice = "Sesión guardada reemplazada".into();
                }
                Err(error) => self.notice = format!("{error:#}"),
            }
        }
        if let Some((target, mut draft)) = self.launcher.take() {
            match launch_ui::show(ctx, &mut draft, &self.settings, &self.launch_error) {
                Some(launch_ui::Action::Cancel) => self.focus_terminal = true,
                Some(launch_ui::Action::Start) => {
                    if !draft.cwd.is_absolute()
                        && let Ok(cwd) = std::env::current_dir()
                    {
                        draft.cwd = cwd.join(&draft.cwd);
                    }
                    draft.title = draft
                        .title
                        .chars()
                        .filter(|c| !c.is_control())
                        .take(80)
                        .collect();
                    match self.launch_tab(target, draft.clone(), ctx) {
                        Ok(()) => {}
                        Err(e) => {
                            self.launch_error = format!("{e:#}");
                            self.launcher = Some((target, draft));
                        }
                    }
                }
                None => self.launcher = Some((target, draft)),
            }
        }
        let focused = ctx.input(|i| i.focused)
            && self.closing.is_none()
            && self.rename.is_none()
            && self.settings_draft.is_none()
            && self.launcher.is_none();
        for (index, tab) in self.tabs.iter_mut().enumerate() {
            let next = focused && index == self.active && tab.view.has_focus;
            if tab.focused != next {
                if let Some(t) = &mut tab.terminal
                    && t.parser.callbacks().focus_reporting
                {
                    t.send(if next {
                        b"\x1b[I".to_vec()
                    } else {
                        b"\x1b[O".to_vec()
                    });
                }
                tab.focused = next;
            }
        }
        if !self.allow_close {
            self.save_session(false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn untouched_shell_closes_without_confirmation_but_input_and_commands_are_protected() {
        let ctx = egui::Context::default();
        let dir = tempfile::tempdir().unwrap();
        #[cfg(windows)]
        let command = vec!["cmd.exe".to_owned()];
        #[cfg(not(windows))]
        let command = vec!["/bin/sh".to_owned()];
        let settings = Settings {
            shell: command.clone(),
            ..Default::default()
        };
        let mut tab = Tab::start(1, TabSpec::new(dir.path().into(), command), &settings, &ctx);
        assert!(tab.running());
        assert!(!tab.needs_close_confirmation(&settings.shell));
        tab.terminal
            .as_mut()
            .unwrap()
            .parser
            .process(b"Welcome\x1b]0;Shell title\x07");
        assert!(!tab.needs_close_confirmation(&settings.shell));
        tab.spec.command.push("custom-program".into());
        assert!(tab.needs_close_confirmation(&settings.shell));
        tab.spec.command.pop();
        tab.terminal.as_mut().unwrap().send_user(b"x".to_vec());
        assert!(tab.needs_close_confirmation(&settings.shell));
        tab.terminal.as_mut().unwrap().running = false;
        assert!(!tab.needs_close_confirmation(&settings.shell));
    }

    #[test]
    fn failed_launch_limits_and_stale_targets_preserve_existing_layout() {
        let ctx = egui::Context::default();
        let dir = tempfile::tempdir().unwrap();
        let missing = TabSpec::new(
            dir.path().into(),
            vec![
                dir.path()
                    .join("missing-program-123.exe")
                    .display()
                    .to_string(),
            ],
        );
        let original = TabSpec::new(dir.path().into(), vec!["original-saved-program".into()]);
        let mut app = App {
            managed: false,
            session_blocked: false,
            replace_session_requested: false,
            new_window: false,
            detach_tab: None,
            bar_rect: egui::Rect::NOTHING,
            tab_rects: Vec::new(),
            drop_index: None,
            dragging: false,
            start_initial: false,
            tabs: vec![Tab::dormant(1, original.clone())],
            active: 0,
            next_id: 2,
            focus_terminal: false,
            closing: None,
            allow_close: false,
            save_failed: false,
            discard_session: false,
            rename: None,
            notice: String::new(),
            settings: Settings::default(),
            config_path: dir.path().join("config.toml"),
            settings_draft: None,
            settings_error: String::new(),
            launcher: None,
            launch_error: String::new(),
            store: None,
            last_session: None,
            last_save: std::time::Instant::now(),
            drag_tab: None,
            history: history::History::with_roots(
                &ctx,
                history::Roots {
                    codex: dir.path().join("codex"),
                    claude: dir.path().join("claude"),
                    opencode: dir.path().join("opencode"),
                },
            ),
        };
        for target in [None, Some(1), Some(999)] {
            assert!(app.launch_tab(target, missing.clone(), &ctx).is_err());
            assert_eq!(app.tabs.len(), 1);
            assert_eq!(app.tabs[0].spec, original);
            assert_eq!(app.active, 0);
            assert_eq!(app.next_id, 2);
            assert!(!app.focus_terminal);
        }
        app.settings.max_tabs = 1;
        let error = app.launch_tab(None, missing, &ctx).unwrap_err();
        assert_eq!(error.to_string(), "Se alcanzó el límite de pestañas");
        assert_eq!(app.tabs[0].spec, original);
        app.settings.max_tabs = 12;
        app.tabs.push(Tab::dormant(3, original.clone()));
        app.tabs.push(Tab::dormant(4, original.clone()));
        app.active = 1;
        app.move_tab(0, 2);
        assert_eq!(app.tabs.iter().map(|t| t.id).collect::<Vec<_>>(), [3, 4, 1]);
        assert_eq!(app.tabs[app.active].id, 3);
        let conversation = history::Conversation {
            agent: history::Agent::Codex,
            id: "missing-folder-session".into(),
            title: "Carpeta movida".into(),
            cwd: Some(dir.path().join("missing-folder")),
            models: Vec::new(),
            updated_ms: 0,
            archived: false,
        };
        app.resume_conversation(conversation, &ctx);
        assert_eq!(app.tabs.len(), 3);
        assert_eq!(
            app.launcher.as_ref().unwrap().1.command.last().unwrap(),
            "missing-folder-session"
        );
        assert!(app.launch_error.contains("carpeta"));
        // Another window can own the profile lock. With no console activity,
        // even an unavailable session store must not introduce a close dialog.
        app.close(Close::Window, &ctx);
        assert!(app.allow_close);
        assert!(app.closing.is_none());
    }
}
