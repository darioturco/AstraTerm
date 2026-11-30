//! One coordinator owns every visible viewport and the session store.
//! Moving a Tab moves its PTY and view state; it never recreates a process.
use super::*;
use crate::instance::{Instance, Launch};

struct Window {
    id: u64,
    root: bool,
    app: App,
    builder: egui::ViewportBuilder,
    position: Option<[i32; 2]>,
    size: [u16; 2],
    maximized: bool,
    origin: Option<egui::Pos2>,
    outer: Option<egui::Rect>,
    scale: f32,
    minimized: bool,
}
impl Window {
    fn viewport(&self) -> egui::ViewportId {
        if self.root {
            egui::ViewportId::ROOT
        } else {
            egui::ViewportId::from_hash_of(("astraterm_window", self.id))
        }
    }
    fn new(id: u64, mut app: App, saved: Option<&session::SavedWindow>) -> Self {
        app.managed = true;
        app.next_id = (id << 32) + 1;
        let size = saved.map_or([1000, 650], |w| w.size);
        let position = saved.and_then(|w| w.position);
        let maximized = saved.is_some_and(|w| w.maximized);
        let mut builder = egui::ViewportBuilder::default()
            .with_title("AstraTerm")
            .with_inner_size([f32::from(size[0]), f32::from(size[1])])
            .with_min_inner_size([400.0, 250.0])
            .with_maximized(maximized)
            .with_visible(true)
            .with_taskbar(true)
            .with_active(true)
            .with_icon(
                eframe::icon_data::from_png_bytes(include_bytes!("../../assets/astraterm.png"))
                    .expect("embedded icon"),
            );
        if let Some([x, y]) = position {
            builder = builder.with_position(egui::pos2(x as f32, y as f32));
        }
        Self {
            id,
            root: false,
            app,
            builder,
            position,
            size,
            maximized,
            origin: None,
            outer: None,
            scale: 1.0,
            minimized: false,
        }
    }
    fn geometry(&mut self, ctx: &egui::Context) {
        self.scale = ctx.pixels_per_point();
        ctx.input(|i| {
            let info = i.viewport();
            self.minimized = info.minimized.unwrap_or(false);
            self.maximized = info.maximized.unwrap_or(false);
            self.origin = info.inner_rect.map(|r| r.min * self.scale);
            self.outer = info
                .outer_rect
                .map(|r| egui::Rect::from_min_max(r.min * self.scale, r.max * self.scale));
            if !self.maximized && !self.minimized {
                if let Some(rect) = info.inner_rect {
                    self.size = [
                        rect.width().round().clamp(200.0, 16384.0) as u16,
                        rect.height().round().clamp(200.0, 16384.0) as u16,
                    ];
                }
                if let Some(rect) = info.outer_rect {
                    self.position = Some([rect.min.x.round() as i32, rect.min.y.round() as i32]);
                }
            }
        });
    }
    fn local(&self, point: egui::Pos2) -> Option<egui::Pos2> {
        self.origin
            .map(|origin| (point - origin) / self.scale)
            .map(|v| egui::pos2(v.x, v.y))
    }
    fn insertion(&self, point: egui::Pos2) -> Option<usize> {
        if self.minimized {
            return None;
        }
        let local = self.local(point)?;
        if !self.app.bar_rect.contains(local) {
            return None;
        }
        Some(insertion_index(&self.app.tab_rects, local))
    }
}

fn insertion_index(rects: &[(u64, egui::Rect)], point: egui::Pos2) -> usize {
    rects
        .iter()
        .position(|(_, r)| point.y < r.top() || (point.y <= r.bottom() && point.x < r.center().x))
        .unwrap_or(rects.len())
}

#[derive(Clone, Copy)]
struct Drag {
    window: u64,
    tab: u64,
}
#[derive(Clone, Copy)]
struct Pointer {
    position: egui::Pos2,
    down: bool,
    cancel: bool,
}

pub(crate) struct Desktop {
    windows: Vec<Window>,
    next_window: u64,
    drag: Option<Drag>,
    store: Option<session::Store>,
    last_session: Option<session::Session>,
    last_save: std::time::Instant,
    instance: Instance,
    settings: Settings,
    config_path: PathBuf,
}

impl Desktop {
    pub(crate) fn new(
        cc: &eframe::CreationContext<'_>,
        args: Args,
        profile: PathBuf,
        instance: Instance,
    ) -> Self {
        let mut first = App::new(cc, args, profile);
        let saved = first.last_session.clone();
        let store = first.store.take();
        let mut desktop = Self {
            windows: Vec::new(),
            next_window: 2,
            drag: None,
            store,
            last_session: saved.clone(),
            last_save: std::time::Instant::now(),
            instance,
            settings: first.settings.clone(),
            config_path: first.config_path.clone(),
        };
        if let Some(saved) = saved.filter(|s| !s.windows.is_empty()) {
            let mut tabs: Vec<_> = std::mem::take(&mut first.tabs)
                .into_iter()
                .map(Some)
                .collect();
            for (index, window) in saved.windows.iter().enumerate() {
                let mut app = desktop.empty_app(&cc.egui_ctx);
                app.tabs = window
                    .tabs
                    .iter()
                    .map(|&i| tabs[i].take().expect("validated window partition"))
                    .collect();
                app.active = window.active;
                app.history.width = f32::from(window.layout.history_width);
                if index == 0 {
                    app.notice = first.notice.clone();
                }
                desktop
                    .windows
                    .push(Window::new(index as u64 + 1, app, Some(window)));
            }
            desktop.next_window = desktop.windows.len() as u64 + 1;
        } else {
            desktop.windows.push(Window::new(1, first, None));
        }
        desktop.promote_root(&cc.egui_ctx);
        desktop
    }

    fn promote_root(&mut self, ctx: &egui::Context) {
        if let Some(window) = self.windows.first_mut()
            && !window.root
        {
            window.root = true;
            window.app.focus_terminal = true;
            let root = egui::ViewportId::ROOT;
            ctx.send_viewport_cmd_to(
                root,
                egui::ViewportCommand::InnerSize(egui::vec2(
                    f32::from(window.size[0]),
                    f32::from(window.size[1]),
                )),
            );
            ctx.send_viewport_cmd_to(root, egui::ViewportCommand::Maximized(window.maximized));
            ctx.send_viewport_cmd_to(root, egui::ViewportCommand::Minimized(false));
            if let Some([x, y]) = window.position {
                ctx.send_viewport_cmd_to(
                    root,
                    egui::ViewportCommand::OuterPosition(egui::pos2(x as f32, y as f32)),
                );
            }
            ctx.send_viewport_cmd_to(root, egui::ViewportCommand::Focus);
            ctx.request_repaint();
        }
    }

    fn empty_app(&self, ctx: &egui::Context) -> App {
        App {
            managed: true,
            session_blocked: self.store.as_ref().is_some_and(|s| s.blocked),
            replace_session_requested: false,
            new_window: false,
            detach_tab: None,
            bar_rect: egui::Rect::NOTHING,
            tab_rects: Vec::new(),
            drop_index: None,
            dragging: false,
            start_initial: false,
            tabs: Vec::new(),
            active: 0,
            next_id: 1,
            focus_terminal: true,
            closing: None,
            allow_close: false,
            save_failed: false,
            discard_session: false,
            rename: None,
            notice: String::new(),
            settings: self.settings.clone(),
            config_path: self.config_path.clone(),
            settings_draft: None,
            settings_error: String::new(),
            launcher: None,
            launch_error: String::new(),
            store: None,
            last_session: None,
            last_save: std::time::Instant::now(),
            history: history::History::new(ctx),
            drag_tab: None,
        }
    }

    fn open(&mut self, launch: Launch, ctx: &egui::Context) {
        if self.windows.len() >= 32 {
            if let Some(w) = self.windows.last_mut() {
                w.app.notice = "Se alcanzó el límite de 32 ventanas".into();
            }
            return;
        }
        let id = self.next_window;
        self.next_window += 1;
        let mut app = self.empty_app(ctx);
        let command = if launch.command.is_empty() {
            self.settings.shell.clone()
        } else {
            launch.command
        };
        app.tabs
            .push(Tab::dormant(id << 32, TabSpec::new(launch.cwd, command)));
        app.start_initial = true;
        self.windows.push(Window::new(id, app, None));
        ctx.request_repaint();
    }

    fn snapshot(&self, exclude_closed: bool) -> session::Session {
        let mut result = session::Session {
            version: 2,
            active: 0,
            tabs: Vec::new(),
            layout: session::Layout::default(),
            windows: Vec::new(),
        };
        let surviving = self
            .windows
            .iter()
            .any(|w| !w.app.allow_close && !w.app.tabs.is_empty());
        for window in &self.windows {
            if window.app.tabs.is_empty() || exclude_closed && surviving && window.app.allow_close {
                continue;
            }
            let start = result.tabs.len();
            result
                .tabs
                .extend(window.app.tabs.iter().map(|t| t.spec.for_session()));
            let layout = session::Layout {
                history_open: window.app.history.open,
                history_width: window.app.history.width.round().clamp(230.0, 550.0) as u16,
            };
            if result.windows.is_empty() {
                result.active = window.app.active;
                result.layout = layout.clone();
            }
            result.windows.push(session::SavedWindow {
                tabs: (start..result.tabs.len()).collect(),
                active: window.app.active,
                layout,
                position: window.position,
                size: window.size,
                maximized: window.maximized,
            });
        }
        result
    }

    fn save(&mut self, force: bool, replace: bool) -> anyhow::Result<()> {
        let snapshot = self.snapshot(true);
        if !replace
            && (self.last_session.as_ref() == Some(&snapshot)
                || !force && self.last_save.elapsed() < std::time::Duration::from_secs(1))
        {
            return Ok(());
        }
        self.last_save = std::time::Instant::now();
        let store = self.store.as_mut().ok_or_else(|| {
            anyhow::anyhow!(
                "Otra versión abierta usa el perfil; cerrala para poder guardar la disposición"
            )
        })?;
        if replace {
            store.replace_unreadable(&snapshot)?;
        } else {
            store.save(&snapshot)?;
        }
        self.last_session = Some(snapshot);
        Ok(())
    }

    /// Validate capacity before removing the owned Tab from its source.
    fn transfer(
        &mut self,
        drag: Drag,
        destination: Option<(u64, usize)>,
        position: Option<egui::Pos2>,
        ctx: &egui::Context,
    ) -> bool {
        let Some(source) = self
            .windows
            .iter()
            .position(|w| w.id == drag.window && !w.app.allow_close)
        else {
            return false;
        };
        let Some(tab_index) = self.windows[source]
            .app
            .tabs
            .iter()
            .position(|t| t.id == drag.tab)
        else {
            return false;
        };
        if self.windows[source].app.closing.is_some()
            || self.windows[source].app.launcher.is_some()
            || self.windows[source].app.settings_draft.is_some()
        {
            return false;
        }
        let destination_index = if let Some((id, _)) = destination {
            let Some(target) = self
                .windows
                .iter()
                .position(|w| w.id == id && !w.app.allow_close)
            else {
                return false;
            };
            if target != source
                && (self.windows[target].app.tabs.len() >= self.settings.max_tabs
                    || self.windows[target].app.closing.is_some()
                    || self.windows[target].app.settings_draft.is_some()
                    || self.windows[target].app.launcher.is_some())
            {
                return false;
            }
            Some(target)
        } else {
            if self.windows.len() >= 32 || self.windows[source].app.tabs.len() == 1 {
                // A single tab already is a separate window. Move that window.
                if self.windows[source].app.tabs.len() == 1
                    && let Some(p) = position
                {
                    ctx.send_viewport_cmd_to(
                        self.windows[source].viewport(),
                        egui::ViewportCommand::OuterPosition(p),
                    );
                }
                return false;
            }
            None
        };
        let mut tab = self.windows[source].app.tabs.remove(tab_index);
        tab.focused = false;
        tab.view.has_focus = false;
        let source_app = &mut self.windows[source].app;
        if tab_index < source_app.active {
            source_app.active -= 1;
        }
        source_app.active = source_app
            .active
            .min(source_app.tabs.len().saturating_sub(1));
        source_app.focus_terminal = true;
        source_app.rename = None;
        let target = if let Some(target) = destination_index {
            target
        } else {
            let id = self.next_window;
            self.next_window += 1;
            let app = self.empty_app(ctx);
            let mut window = Window::new(id, app, None);
            if let Some(p) = position {
                window.builder = window.builder.with_position(p);
                window.position = Some([p.x as i32, p.y as i32]);
            }
            self.windows.push(window);
            self.windows.len() - 1
        };
        let mut index = destination.map_or(0, |(_, i)| i);
        if target == source && index > tab_index {
            index -= 1;
        }
        let app = &mut self.windows[target].app;
        index = index.min(app.tabs.len());
        app.tabs.insert(index, tab);
        app.active = index;
        app.focus_terminal = true;
        if target != source {
            app.history.open = false;
        }
        ctx.send_viewport_cmd_to(
            self.windows[target].viewport(),
            egui::ViewportCommand::Focus,
        );
        if self.windows[source].app.tabs.is_empty() {
            self.windows.remove(source);
        }
        self.promote_root(ctx);
        ctx.request_repaint();
        true
    }

    fn pointer(&self, ctx: &egui::Context) -> Option<Pointer> {
        #[cfg(windows)]
        {
            let _ = ctx;
            native_pointer()
        }
        #[cfg(not(windows))]
        {
            self.windows.iter().find_map(|w| {
                ctx.input_for(w.viewport(), |i| {
                    i.pointer
                        .latest_pos()
                        .filter(|_| {
                            i.pointer.primary_down()
                                || i.pointer.any_released()
                                || i.key_pressed(Key::Escape)
                        })
                        .and_then(|p| {
                            w.origin.map(|o| Pointer {
                                position: o + p.to_vec2() * w.scale,
                                down: i.pointer.primary_down(),
                                cancel: i.key_pressed(Key::Escape),
                            })
                        })
                })
            })
        }
    }

    fn handle_drag(&mut self, ctx: &egui::Context) {
        for window in &mut self.windows {
            if let Some(tab) = window.app.drag_tab.take() {
                self.drag = Some(Drag {
                    window: window.id,
                    tab,
                });
            }
            window.app.drop_index = None;
        }
        let Some(drag) = self.drag else {
            return;
        };
        let Some(pointer) = self.pointer(ctx) else {
            self.drag = None;
            return;
        };
        if pointer.cancel {
            self.drag = None;
            return;
        }
        let target = self
            .windows
            .iter()
            .rev()
            .filter(|w| topmost_at(w, pointer.position))
            .find_map(|w| w.insertion(pointer.position).map(|i| (w.id, i)));
        if pointer.down {
            if let Some((id, index)) = target
                && let Some(w) = self.windows.iter_mut().find(|w| w.id == id)
            {
                w.app.drop_index = Some(index);
            }
            ctx.request_repaint_after(std::time::Duration::from_millis(16));
        } else {
            self.drag = None;
            if let Some(target) = target {
                self.transfer(drag, Some(target), None, ctx);
            } else if !self
                .windows
                .iter()
                .any(|w| w.outer.is_some_and(|r| r.contains(pointer.position)))
            {
                let scale = self
                    .windows
                    .iter()
                    .find(|w| w.id == drag.window)
                    .map_or(1.0, |w| w.scale);
                let pos = egui::pos2(
                    pointer.position.x / scale - 120.0,
                    pointer.position.y / scale - 20.0,
                );
                self.transfer(drag, None, Some(pos), ctx);
            }
            ctx.request_repaint();
        }
    }
}

impl eframe::App for Desktop {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        if self.windows.is_empty() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(33));
        let launches: Vec<_> = self.instance.requests().collect();
        // Older AstraTerm builds may still hold the old session lock until closed.
        if self.store.is_none()
            && self.last_save.elapsed() >= std::time::Duration::from_secs(1)
            && let Some(profile) = self.config_path.parent()
            && let Ok(mut store) = session::Store::acquire(profile)
        {
            let _ = store.load(); // Also detects unreadable data, which must be preserved.
            self.store = Some(store);
        }
        for launch in launches {
            self.open(launch, ctx);
        }
        for window in &mut self.windows {
            let viewport = window.viewport();
            let builder = window.builder.clone();
            window.app.dragging = self.drag.is_some();
            window.app.session_blocked = self.store.as_ref().is_some_and(|s| s.blocked);
            if window.root {
                window.geometry(ctx);
                window.app.show(ctx);
            } else {
                ctx.show_viewport_immediate(viewport, builder, |ctx, _| {
                    window.geometry(ctx);
                    window.app.show(ctx);
                });
            }
        }
        // Settings are shared across all the windows in a profile.
        if let Some(settings) = self
            .windows
            .iter()
            .find(|w| w.app.settings != self.settings)
            .map(|w| w.app.settings.clone())
        {
            self.settings = settings;
            for window in &mut self.windows {
                window.app.settings = self.settings.clone();
                for tab in &mut window.app.tabs {
                    if let Some(t) = &mut tab.terminal {
                        t.parser.callbacks_mut().foreground = self.settings.foreground;
                        t.parser.callbacks_mut().background = self.settings.background;
                    }
                }
            }
        }
        let mut launches = Vec::new();
        let mut separates = Vec::new();
        for w in &mut self.windows {
            if std::mem::take(&mut w.app.new_window) {
                launches.push(Launch {
                    cwd: w.app.tabs[w.app.active].spec.cwd.clone(),
                    command: Vec::new(),
                });
            }
            if let Some(tab) = w.app.detach_tab.take() {
                separates.push(Drag { window: w.id, tab });
            }
        }
        for launch in launches {
            self.open(launch, ctx);
        }
        for drag in separates {
            self.transfer(drag, None, None, ctx);
        }
        self.handle_drag(ctx);
        let closing = self.windows.iter().any(|w| w.app.allow_close);
        let replace = self
            .windows
            .iter_mut()
            .any(|w| std::mem::take(&mut w.app.replace_session_requested));
        if let Err(error) = self.save(closing || replace, replace) {
            for w in &mut self.windows {
                w.app.notice = format!("No se guardó la disposición: {error:#}");
                if w.app.allow_close
                    && !w.app.discard_session
                    && w.app
                        .tabs
                        .iter()
                        .any(|t| t.has_activity(&self.settings.shell))
                {
                    w.app.allow_close = false;
                    w.app.save_failed = true;
                    w.app.closing = Some(Close::Window);
                }
            }
        }
        self.windows.retain(|w| !w.app.allow_close);
        self.promote_root(ctx);
        if self.windows.is_empty() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
}

#[cfg(windows)]
fn native_pointer() -> Option<Pointer> {
    use windows_sys::Win32::{
        Foundation::POINT,
        UI::{Input::KeyboardAndMouse::GetAsyncKeyState, WindowsAndMessaging::GetCursorPos},
    };
    let mut point = POINT { x: 0, y: 0 };
    // SAFETY: valid writable POINT, virtual key codes have no pointer arguments.
    unsafe {
        if GetCursorPos(&mut point) == 0 {
            return None;
        }
        Some(Pointer {
            position: egui::pos2(point.x as f32, point.y as f32),
            down: GetAsyncKeyState(1) < 0,
            cancel: GetAsyncKeyState(27) < 0,
        })
    }
}

#[cfg(windows)]
fn topmost_at(window: &Window, point: egui::Pos2) -> bool {
    use windows_sys::Win32::{
        Foundation::{POINT, RECT},
        UI::WindowsAndMessaging::*,
    };
    let mut rect = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    let mut pid = 0;
    // SAFETY: handles are borrowed from Windows; local out buffers are valid.
    unsafe {
        let hwnd = GetAncestor(
            WindowFromPoint(POINT {
                x: point.x as i32,
                y: point.y as i32,
            }),
            GA_ROOT,
        );
        if hwnd.is_null() || GetWindowRect(hwnd, &mut rect) == 0 {
            return false;
        }
        GetWindowThreadProcessId(hwnd, &mut pid);
    }
    pid == std::process::id()
        && window.outer.is_some_and(|outer| {
            (outer.min - egui::pos2(rect.left as f32, rect.top as f32)).length() < 4.0
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn desktop(ctx: &egui::Context, dir: &std::path::Path) -> Desktop {
        let launch = Launch {
            cwd: dir.to_path_buf(),
            command: Vec::new(),
        };
        let crate::instance::Startup::Owner(instance) =
            crate::instance::start(dir, launch).unwrap()
        else {
            panic!("owner missing")
        };
        let mut desktop = Desktop {
            windows: Vec::new(),
            next_window: 1,
            drag: None,
            store: Some(session::Store::acquire(dir).unwrap()),
            last_session: None,
            last_save: std::time::Instant::now(),
            instance,
            settings: Settings::default(),
            config_path: dir.join("config.toml"),
        };
        #[cfg(windows)]
        {
            desktop.settings.shell = vec!["cmd.exe".into(), "/D".into(), "/Q".into()];
        }
        #[cfg(not(windows))]
        {
            desktop.settings.shell = vec!["/bin/sh".into()];
        }
        desktop.open(
            Launch {
                cwd: dir.to_path_buf(),
                command: Vec::new(),
            },
            ctx,
        );
        desktop.windows[0].app.start_initial = false;
        desktop
    }

    #[test]
    fn live_terminal_survives_detach_merge_and_source_window_close() {
        let ctx = egui::Context::default();
        let dir = tempfile::tempdir().unwrap();
        let mut desktop = desktop(&ctx, dir.path());
        desktop.windows[0].app.add_tab(&ctx);
        let tab = desktop.windows[0].app.tabs[1].id;
        let terminal = desktop.windows[0].app.tabs[1].terminal.as_mut().unwrap();
        terminal.parser.process(b"preserved-scrollback\r\n");
        #[cfg(windows)]
        terminal.send_user(b"set ASTRA_MOVE_TOKEN=still-alive\r\n".to_vec());
        #[cfg(not(windows))]
        terminal.send_user(b"ASTRA_MOVE_TOKEN=still-alive\n".to_vec());
        assert!(desktop.transfer(Drag { window: 1, tab }, None, None, &ctx));
        assert_eq!(desktop.windows.len(), 2);
        assert_eq!(desktop.windows[1].app.tabs[0].id, tab);
        assert!(
            desktop.windows[1].app.tabs[0]
                .terminal
                .as_ref()
                .unwrap()
                .parser
                .screen()
                .contents()
                .contains("preserved-scrollback")
        );
        // Close the original window, then merge the live terminal into a fresh window.
        desktop.windows.remove(0);
        desktop.open(
            Launch {
                cwd: dir.path().to_path_buf(),
                command: Vec::new(),
            },
            &ctx,
        );
        assert!(desktop.transfer(Drag { window: 2, tab }, Some((3, 0)), None, &ctx));
        assert_eq!(
            desktop.windows.len(),
            1,
            "Moving the last tab closes its empty window"
        );
        let terminal = desktop.windows[0].app.tabs[0].terminal.as_mut().unwrap();
        let marker = dir.path().join("survived.txt");
        #[cfg(windows)]
        let command = format!("echo %ASTRA_MOVE_TOKEN%>\"{}\"\r\n", marker.display());
        #[cfg(not(windows))]
        let command = format!(
            "printf '%s' \"$ASTRA_MOVE_TOKEN\" > '{}'\n",
            marker.display()
        );
        terminal.send_user(command.into_bytes());
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while std::time::Instant::now() < deadline {
            terminal.poll();
            if std::fs::read_to_string(&marker).is_ok_and(|s| s.trim() == "still-alive") {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("The exact shell process and environment must survive transfers");
    }

    #[test]
    fn transfers_reject_full_missing_and_closing_targets_without_losing_tabs() {
        let ctx = egui::Context::default();
        let dir = tempfile::tempdir().unwrap();
        let mut desktop = desktop(&ctx, dir.path());
        desktop.open(
            Launch {
                cwd: dir.path().into(),
                command: Vec::new(),
            },
            &ctx,
        );
        let tab = desktop.windows[0].app.tabs[0].id;
        desktop.settings.max_tabs = 1;
        assert!(!desktop.transfer(Drag { window: 1, tab }, Some((2, 0)), None, &ctx));
        assert!(!desktop.transfer(Drag { window: 1, tab }, Some((999, 0)), None, &ctx));
        desktop.settings.max_tabs = 12;
        desktop.windows[1].app.closing = Some(Close::Window);
        assert!(!desktop.transfer(Drag { window: 1, tab }, Some((2, 0)), None, &ctx));
        assert_eq!(desktop.windows[0].app.tabs[0].id, tab);
        assert_eq!(desktop.windows.len(), 2);
    }

    #[test]
    fn session_partitions_windows_and_close_only_removes_the_closed_window() {
        let ctx = egui::Context::default();
        let dir = tempfile::tempdir().unwrap();
        let mut desktop = desktop(&ctx, dir.path());
        desktop.open(
            Launch {
                cwd: dir.path().into(),
                command: Vec::new(),
            },
            &ctx,
        );
        desktop.windows[0].position = Some([-100, 50]);
        desktop.windows[1].app.history.width = 410.0;
        desktop.save(true, false).unwrap();
        let saved = desktop.store.as_mut().unwrap().load().unwrap().unwrap();
        assert_eq!(saved.windows.len(), 2);
        assert_eq!(saved.windows[0].tabs, [0]);
        assert_eq!(saved.windows[1].tabs, [1]);
        assert_eq!(saved.windows[0].position, Some([-100, 50]));
        assert_eq!(saved.windows[1].layout.history_width, 410);
        desktop.windows[0].app.allow_close = true;
        desktop.save(true, false).unwrap();
        assert_eq!(desktop.last_session.as_ref().unwrap().windows.len(), 1);
        // Last-window close retains its dormant launch specifications for next time.
        desktop.windows.remove(0);
        desktop.windows[0].app.allow_close = true;
        desktop.save(true, false).unwrap();
        assert_eq!(desktop.last_session.as_ref().unwrap().tabs.len(), 1);
    }

    #[test]
    fn insertion_handles_wrapped_rows_and_same_window_moves() {
        let rects: Vec<_> = [(1, [100.0, 0.0]), (2, [200.0, 0.0]), (3, [0.0, 40.0])]
            .into_iter()
            .map(|(id, p)| {
                (
                    id,
                    egui::Rect::from_min_size(p.into(), egui::vec2(80.0, 30.0)),
                )
            })
            .collect();
        assert_eq!(insertion_index(&rects, egui::pos2(150.0, 15.0)), 1);
        assert_eq!(insertion_index(&rects, egui::pos2(10.0, 55.0)), 2);
        assert_eq!(insertion_index(&rects, egui::pos2(100.0, 55.0)), 3);
        let ctx = egui::Context::default();
        let dir = tempfile::tempdir().unwrap();
        let mut desktop = desktop(&ctx, dir.path());
        desktop.windows[0].app.add_tab(&ctx);
        desktop.windows[0].app.history.open = true;
        let original: Vec<_> = desktop.windows[0].app.tabs.iter().map(|t| t.id).collect();
        assert!(desktop.transfer(
            Drag {
                window: 1,
                tab: original[0]
            },
            Some((1, 2)),
            None,
            &ctx
        ));
        assert_eq!(
            desktop.windows[0]
                .app
                .tabs
                .iter()
                .map(|t| t.id)
                .collect::<Vec<_>>(),
            [original[1], original[0]]
        );
        assert!(desktop.windows[0].app.history.open);
    }
}
#[cfg(not(windows))]
fn topmost_at(window: &Window, point: egui::Pos2) -> bool {
    !window.minimized && window.outer.is_some_and(|r| r.contains(point))
}
