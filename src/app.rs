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
        }
    }

    fn start(id: u64, spec: TabSpec, settings: &Settings, ctx: &egui::Context) -> Self {
        Self::try_start(id, spec.clone(), settings, ctx).unwrap_or_else(|error| {
            let mut tab = Self::dormant(id, spec);
            tab.error = Some(format!("Could not start program: {error:#}"));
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
        let mut terminal = spec.builder().and_then(|command| {
            Terminal::spawn_with_scrollback(command, settings.scrollback, move || {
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
        })
    }
    fn running(&self) -> bool {
        self.terminal.as_ref().is_some_and(|t| t.running)
    }
}
#[derive(Clone, Copy)]
enum Close {
    Tab(u64),
    Window,
}
pub(crate) struct App {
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
}
impl App {
    pub(crate) fn new(cc: &eframe::CreationContext<'_>, args: Args, profile: PathBuf) -> Self {
        cc.egui_ctx.set_theme(egui::Theme::Dark);
        let config_path = profile.join("config.toml");
        let (mut settings, mut notice) = match Settings::load(&config_path) {
            Ok(s) => (s, String::new()),
            Err(e) => (Settings::default(), format!("Config: {e:#}")),
        };
        match fonts::definitions(&settings) {
            Ok(fonts) => cc.egui_ctx.set_fonts(fonts),
            Err(e) => {
                cc.egui_ctx.set_fonts(fonts::basic_definitions());
                notice = format!("Fonts: {e:#}");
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
                        notice = format!("Saved session preserved: {e:#}");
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
        let (tabs, active) = if !explicit && restored.as_ref().is_some_and(|s| !s.tabs.is_empty()) {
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
            (
                vec![Tab::start(
                    1,
                    TabSpec::new(cwd, command),
                    &settings,
                    &cc.egui_ctx,
                )],
                0,
            )
        };
        let next_id = tabs.len() as u64 + 1;
        // An unreadable session is never replaced by automatic saving.
        let mut history = history::History::new(&cc.egui_ctx);
        if let Some(saved) = &restored {
            history.open = saved.layout.history_open;
            history.width = f32::from(saved.layout.history_width);
        }
        let last_session = if explicit { None } else { restored };
        Self {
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
        }
    }
    fn snapshot(&self) -> session::Session {
        session::Session {
            version: 1,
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
                    .ok_or_else(|| anyhow::anyhow!("The original tab no longer exists"))
            })
            .transpose()?;
        anyhow::ensure!(
            replace.is_some() || self.tabs.len() < self.settings.max_tabs,
            "Tab limit reached"
        );
        if let Some(index) = replace {
            anyhow::ensure!(!self.tabs[index].running(), "The tab is still running");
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
        }
        self.focus_terminal = true;
        Ok(())
    }
    fn save_session(&mut self, force: bool) -> bool {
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
                self.notice = format!("Session not saved: {e:#}");
                false
            }
        }
    }
    fn add_tab(&mut self, ctx: &egui::Context) {
        if self.tabs.len() >= self.settings.max_tabs {
            self.notice = format!("Limit: {} tabs", self.settings.max_tabs);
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
        self.focus_terminal = true;
    }
    fn close(&mut self, what: Close, ctx: &egui::Context) {
        match what {
            Close::Window => {
                if !self.discard_session && !self.save_session(true) {
                    self.save_failed = true;
                    self.closing = Some(Close::Window);
                    return;
                }
                self.allow_close = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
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
            Close::Window => self.tabs.iter().any(Tab::running),
            Close::Tab(id) => self
                .tabs
                .iter()
                .find(|t| t.id == id)
                .is_some_and(Tab::running),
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
                3 => {
                    self.active = (self.active + self.tabs.len() - 1) % self.tabs.len();
                    self.focus_terminal = true;
                }
                _ => {}
            }
        }
    }
}
impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        if ctx.input(|i| i.viewport().close_requested()) && !self.allow_close {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.request_close(Close::Window, ctx);
        }
        if self.tabs.is_empty() {
            return;
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(33));
        for tab in &mut self.tabs {
            if let Some(terminal) = &mut tab.terminal {
                terminal.poll();
                if !tab.spec.custom_title && !terminal.parser.callbacks().title.is_empty() {
                    tab.spec.title = terminal.parser.callbacks().title.clone();
                }
            }
        }
        self.history.poll();
        self.shortcuts(ctx);
        if self.tabs.is_empty() {
            return;
        }
        let mut close = None;
        let mut add = false;
        let mut restart = false;
        egui::TopBottomPanel::top("tabs").show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                if ui
                    .selectable_label(self.history.open, "Historial")
                    .on_hover_text("Mostrar/plegar conversaciones (Ctrl+Shift+H)")
                    .clicked()
                {
                    self.history.open = !self.history.open;
                    self.focus_terminal = true;
                }
                for (index, tab) in self.tabs.iter().enumerate() {
                    let short_title: String = tab.spec.title.chars().take(24).collect();
                    let response = ui.selectable_label(
                        self.active == index,
                        format!(
                            "{}{}",
                            short_title,
                            if tab.running() {
                                ""
                            } else if tab.terminal.is_none() && tab.error.is_none() {
                                " (saved)"
                            } else {
                                " (exited)"
                            }
                        ),
                    );
                    let response = response.on_hover_text(&tab.spec.title);
                    if response.clicked() {
                        self.active = index;
                        self.focus_terminal = true;
                    }
                    response.context_menu(|ui| {
                        if ui.button("Rename").clicked() {
                            self.rename = Some((tab.id, tab.spec.title.clone()));
                            ui.close();
                        }
                        if ui.button("Close").clicked() {
                            close = Some(tab.id);
                            ui.close();
                        }
                    });
                    if ui
                        .small_button("x")
                        .on_hover_text("Close tab (Ctrl+Shift+W)")
                        .clicked()
                    {
                        close = Some(tab.id);
                    }
                    ui.separator();
                }
                if ui
                    .button("Launch...")
                    .on_hover_text("Choose a shell or agent (Ctrl+Shift+P)")
                    .clicked()
                {
                    self.launcher = Some((
                        None,
                        TabSpec::new(
                            self.tabs[self.active].spec.cwd.clone(),
                            self.settings.shell.clone(),
                        ),
                    ));
                    self.launch_error.clear();
                }
                if ui.button("Settings").clicked() {
                    self.settings_draft = Some(self.settings.clone());
                    self.settings_error.clear();
                }
                add = ui
                    .button("+")
                    .on_hover_text("New shell (Ctrl+Shift+T)")
                    .clicked();
            });
        });
        egui::TopBottomPanel::bottom("status").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    self.tabs[self.active]
                        .terminal
                        .as_ref()
                        .map_or("Not running", |t| &t.status),
                );
                if !self.tabs[self.active].running() {
                    if ui.button("Edit command...").clicked() {
                        self.launcher = Some((
                            Some(self.tabs[self.active].id),
                            self.tabs[self.active].spec.clone(),
                        ));
                        self.launch_error.clear();
                    }
                    restart = ui
                        .button(if self.tabs[self.active].terminal.is_none() {
                            "Start"
                        } else {
                            "Restart"
                        })
                        .clicked();
                }
                ui.separator();
                ui.label(self.tabs[self.active].spec.cwd.display().to_string());
                if !self.notice.is_empty() {
                    ui.label(&self.notice);
                }
                if self.store.as_ref().is_some_and(|s| s.blocked)
                    && ui.button("Replace unreadable saved session").clicked()
                {
                    let snapshot = self.snapshot();
                    match self.store.as_mut().unwrap().replace_unreadable(&snapshot) {
                        Ok(()) => {
                            self.last_session = Some(snapshot);
                            self.notice = "Saved session replaced".into();
                        }
                        Err(e) => self.notice = format!("{e:#}"),
                    }
                }

                if ui.button("Copy screen").clicked()
                    && let Some(t) = &self.tabs[self.active].terminal
                {
                    ctx.copy_text(self.tabs[self.active].view.copy_text(t.parser.screen()));
                    self.focus_terminal = true;
                }
            });
        });
        if let Some(conversation) = self.history.show(ctx) {
            match conversation.resume_spec() {
                Ok(spec) => {
                    self.launcher = Some((None, spec));
                    self.launch_error.clear();
                }
                Err(error) => self.notice = format!("No se puede reabrir: {error:#}"),
            }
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
                let tab = &mut self.tabs[self.active];
                if tab.terminal.is_none() && tab.error.is_none() {
                ui.heading("Saved tab");ui.label(tab.spec.cwd.display().to_string());
                if tab.spec.command.is_empty(){ui.label("Command omitted from session because it contained credential flags. Start opens the configured shell.");}
                else {ui.monospace(format!("{:?}",tab.spec.command));}
                ui.label("This command has not been started.");restart |= ui.button("Start saved tab").clicked();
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
                                && self.settings_draft.is_none() && self.launcher.is_none(),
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
            egui::Modal::new(egui::Id::new("close_confirmation")).show(ctx, |ui| {
                ui.heading(if self.save_failed {
                    "Close without saving the layout?"
                } else {
                    "Close running processes?"
                });
                ui.label(if self.save_failed {
                    self.notice.as_str()
                } else {
                    "Closing terminates the shell and its attached programs."
                });
                ui.horizontal(|ui| {
                    if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
                        self.save_failed = false;
                        self.closing = None;
                        self.focus_terminal = true;
                    }
                    if ui.button("Close (Ctrl+Enter)").clicked()
                        || ui.input(|i| i.modifiers.ctrl && i.key_pressed(Key::Enter))
                    {
                        if self.save_failed {
                            self.discard_session = true;
                        }
                        self.close(what, ctx);
                    }
                });
            });
        }
        if let Some((id, mut title)) = self.rename.take() {
            let mut done = false;
            egui::Modal::new(egui::Id::new("rename")).show(ctx, |ui| {
                ui.heading("Rename tab");
                let response = ui.text_edit_singleline(&mut title);
                response.request_focus();
                if ui.button("Save").clicked() || ui.input(|i| i.key_pressed(Key::Enter)) {
                    if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == id) {
                        tab.spec.title = title.chars().take(80).collect();
                        tab.spec.custom_title = true;
                    }
                    done = true;
                    self.focus_terminal = true;
                }
                if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
                    done = true;
                    self.focus_terminal = true;
                }
            });
            if !done {
                self.rename = Some((id, title));
            }
        }
        if let Some(mut draft) = self.settings_draft.take() {
            let action =
                settings_ui::show(ctx, &mut draft, &self.config_path, &self.settings_error);
            match action {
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
        assert_eq!(error.to_string(), "Tab limit reached");
        assert_eq!(app.tabs[0].spec, original);
    }
}
