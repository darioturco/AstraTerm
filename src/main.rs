#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod config;
mod fonts;
mod input;
mod settings_ui;
use clap::Parser;
use config::Settings;
use std::path::PathBuf;
mod model;
mod terminal;
mod view;
use eframe::egui::{self, Event, Key};
use model::TabSpec;
use terminal::Terminal;

#[derive(Parser)]
#[command(version, about = "Native tabbed terminal")]
struct Args {
    #[arg(long)]
    config_dir: Option<PathBuf>,
    #[arg(long)]
    cwd: Option<PathBuf>,
    #[arg(long)]
    no_restore: bool,
    #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
    command: Vec<String>,
}
struct Tab {
    id: u64,
    spec: TabSpec,
    terminal: Option<Terminal>,
    error: Option<String>,
}
impl Tab {
    fn start(id: u64, spec: TabSpec, settings: &Settings, ctx: &egui::Context) -> Self {
        let wake = ctx.clone();
        let result = spec.builder().and_then(|command| {
            Terminal::spawn_with_scrollback(command, settings.scrollback, move || {
                wake.request_repaint()
            })
        });
        let (terminal, error) = match result {
            Ok(mut terminal) => {
                terminal.parser.callbacks_mut().foreground = settings.foreground;
                terminal.parser.callbacks_mut().background = settings.background;
                (Some(terminal), None)
            }
            Err(error) => (None, Some(format!("Could not start shell: {error:#}"))),
        };
        Self {
            id,
            spec,
            terminal,
            error,
        }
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
struct App {
    tabs: Vec<Tab>,
    active: usize,
    next_id: u64,
    focus_terminal: bool,
    closing: Option<Close>,
    allow_close: bool,
    rename: Option<(u64, String)>,
    notice: String,
    settings: Settings,
    config_path: PathBuf,
    settings_draft: Option<Settings>,
    settings_error: String,
}
impl App {
    fn new(cc: &eframe::CreationContext<'_>, args: Args, profile: PathBuf) -> Self {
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
        let cwd = args
            .cwd
            .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| ".".into()));
        let command = if args.command.is_empty() {
            settings.shell.clone()
        } else {
            args.command
        };
        let spec = TabSpec::new(cwd, command);
        let tabs = vec![Tab::start(1, spec, &settings, &cc.egui_ctx)];
        Self {
            tabs,
            active: 0,
            next_id: 2,
            focus_terminal: true,
            closing: None,
            allow_close: false,
            rename: None,
            notice,
            settings,
            config_path,
            settings_draft: None,
            settings_error: String::new(),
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
                self.allow_close = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            Close::Tab(id) => {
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
        if self.closing.is_some() || self.rename.is_some() || self.settings_draft.is_some() {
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
            }
        }
        self.shortcuts(ctx);
        if self.tabs.is_empty() {
            return;
        }
        let mut close = None;
        let mut add = false;
        let mut restart = false;
        egui::TopBottomPanel::top("tabs").show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                for (index, tab) in self.tabs.iter().enumerate() {
                    let response = ui.selectable_label(
                        self.active == index,
                        format!(
                            "{}{}",
                            tab.spec.title,
                            if tab.running() { "" } else { " (exited)" }
                        ),
                    );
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
                    restart = ui.button("Restart").clicked();
                }
                ui.separator();
                ui.label(self.tabs[self.active].spec.cwd.display().to_string());
                if !self.notice.is_empty() {
                    ui.label(&self.notice);
                }
                if ui.button("Copy screen").clicked()
                    && let Some(t) = &self.tabs[self.active].terminal
                {
                    ctx.copy_text(t.parser.screen().contents());
                }
            });
        });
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
                                && self.settings_draft.is_none(),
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
            self.tabs[self.active] = Tab::start(tab.id, tab.spec.clone(), &self.settings, ctx);
            self.focus_terminal = true;
        }
        if let Some(what) = self.closing {
            egui::Modal::new(egui::Id::new("close_confirmation")).show(ctx, |ui| {
                ui.heading("Close running processes?");
                ui.label("Closing terminates the shell and its attached programs.");
                ui.horizontal(|ui| {
                    if ui.button("Cancel").clicked() {
                        self.closing = None;
                        self.focus_terminal = true;
                    }
                    if ui.button("Close").clicked() {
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
    }
}
fn main() -> eframe::Result {
    let args = Args::parse();
    let profile = match config::profile_dir(args.config_dir.clone()) {
        Ok(path) => path,
        Err(e) => {
            eprintln!("{e:#}");
            std::process::exit(1);
        }
    };
    eframe::run_native(
        "AgentTerm",
        eframe::NativeOptions {
            viewport: egui::ViewportBuilder::default().with_inner_size([1000.0, 650.0]),
            ..Default::default()
        },
        Box::new(move |cc| Ok(Box::new(App::new(cc, args, profile)))),
    )
}
