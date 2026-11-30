mod sidebar;
mod sources;

use crate::model::TabSpec;
use anyhow::{Result, ensure};
pub use sources::Roots;
use std::{
    path::PathBuf,
    sync::mpsc,
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Agent {
    Codex,
    Claude,
    OpenCode,
}
impl Agent {
    pub fn label(self) -> &'static str {
        match self {
            Self::Codex => "Codex",
            Self::Claude => "Claude",
            Self::OpenCode => "OpenCode",
        }
    }
    pub fn program(self) -> &'static str {
        match self {
            Self::Codex => "codex",
            Self::Claude => "claude",
            Self::OpenCode => "opencode",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Conversation {
    pub agent: Agent,
    pub id: String,
    pub title: String,
    pub cwd: Option<PathBuf>,
    /// Actual model identifiers found in local records; never inferred from a default.
    pub models: Vec<String>,
    pub updated_ms: i64,
    pub archived: bool,
}
impl Conversation {
    pub fn resume_spec(&self) -> Result<TabSpec> {
        // Windows npm launchers run through cmd. IDs must remain literal data,
        // never shell metacharacters or switches supplied by a history file.
        ensure!(valid_id(&self.id), "Invalid conversation ID");
        let cwd = self
            .cwd
            .clone()
            .ok_or_else(|| anyhow::anyhow!("This conversation has no recorded directory"))?;
        ensure!(cwd.is_absolute(), "The saved directory is not absolute");
        let args = match self.agent {
            Agent::Codex => vec!["resume".to_owned(), self.id.clone()],
            Agent::Claude => vec!["--resume".to_owned(), self.id.clone()],
            Agent::OpenCode => vec!["--session".to_owned(), self.id.clone()],
        };
        let command = crate::model::agent_command(self.agent.program(), args);
        let mut spec = TabSpec::new(cwd, command);
        spec.title = format!("{}: {}", self.agent.label(), clean(&self.title, 60));
        spec.custom_title = true;
        Ok(spec)
    }
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
}
fn clean(text: &str, limit: usize) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .filter(|c| !c.is_control())
        .take(limit)
        .collect()
}
fn add_model(models: &mut Vec<String>, model: &str) {
    if model.is_empty() || model.starts_with('<') || model.len() > 200 {
        return;
    }
    let model = clean(model, 200);
    models.retain(|m| m != &model);
    models.push(model);
    if models.len() > 16 {
        models.remove(0);
    }
}

#[derive(Default)]
pub struct Snapshot {
    pub conversations: Vec<Conversation>,
    pub warnings: Vec<String>,
}

/// One worker owns its source cache. A bounded request channel coalesces refresh
/// clicks; reading large histories never runs on the GUI thread.
pub struct History {
    pub open: bool,
    pub width: f32,
    pub focus_search: bool,
    pub return_to_terminal: bool,
    pub selected: usize,
    pub query: String,
    pub filter: Option<Agent>,
    pub show_archived: bool,
    pub snapshot: Snapshot,
    pub loading: bool,
    request: mpsc::SyncSender<()>,
    results: mpsc::Receiver<Snapshot>,
    last_refresh: Instant,
}
impl History {
    pub fn new(ctx: &eframe::egui::Context) -> Self {
        Self::with_roots(ctx, Roots::discover())
    }
    pub(crate) fn with_roots(ctx: &eframe::egui::Context, roots: Roots) -> Self {
        let (request, requests) = mpsc::sync_channel(1);
        let (send, results) = mpsc::sync_channel(1);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let mut loader = sources::Loader::default();
            while requests.recv().is_ok() {
                let snapshot = loader.load(&roots);
                if send.send(snapshot).is_err() {
                    break;
                }
                ctx.request_repaint();
            }
        });
        let mut history = Self {
            open: false,
            width: 300.0,
            focus_search: false,
            return_to_terminal: false,
            selected: 0,
            query: String::new(),
            filter: None,
            show_archived: false,
            snapshot: Snapshot::default(),
            loading: false,
            request,
            results,
            last_refresh: Instant::now(),
        };
        history.refresh();
        history
    }
    pub fn refresh(&mut self) {
        if !self.loading {
            match self.request.try_send(()) {
                Ok(()) => {
                    self.loading = true;
                    self.last_refresh = Instant::now();
                }
                Err(mpsc::TrySendError::Disconnected(_)) => self.worker_stopped(),
                Err(mpsc::TrySendError::Full(_)) => {}
            }
        }
    }
    pub fn poll(&mut self) {
        loop {
            match self.results.try_recv() {
                Ok(snapshot) => {
                    self.snapshot = snapshot;
                    self.loading = false;
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.worker_stopped();
                    return;
                }
                Err(mpsc::TryRecvError::Empty) => break,
            }
        }
        if self.open && !self.loading && self.last_refresh.elapsed() > Duration::from_secs(30) {
            self.refresh();
        }
    }
    fn worker_stopped(&mut self) {
        self.loading = false;
        let warning = "La lectura del historial se detuvo. Reabri la aplicacion para reintentar.";
        if !self.snapshot.warnings.iter().any(|w| w == warning) {
            self.snapshot.warnings.push(warning.into());
        }
    }
    pub fn show(&mut self, ctx: &eframe::egui::Context) -> Option<Conversation> {
        sidebar::show(self, ctx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sidebar_width_survives_profile_save_and_a_new_ui_context() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = eframe::egui::Context::default();
        crate::app::configure_style(&ctx);
        let roots = Roots {
            codex: dir.path().join("codex"),
            claude: dir.path().join("claude"),
            opencode: dir.path().join("opencode"),
        };
        let mut history = History::with_roots(&ctx, roots.clone());
        assert!(!history.open);
        history.open = true;
        history.width = 437.0;
        let frame = |ctx: &eframe::egui::Context, history: &mut History| {
            let _ = ctx.run(
                eframe::egui::RawInput {
                    screen_rect: Some(eframe::egui::Rect::from_min_size(
                        eframe::egui::Pos2::ZERO,
                        eframe::egui::vec2(1000.0, 650.0),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    history.show(ctx);
                },
            );
        };
        for _ in 0..30 {
            frame(&ctx, &mut history);
        }
        assert_eq!(history.width, 437.0);
        let mut store = crate::session::Store::acquire(&dir.path().join("profile")).unwrap();
        store
            .save(&crate::session::Session {
                version: 1,
                windows: Vec::new(),
                active: 0,
                tabs: Vec::new(),
                layout: crate::session::Layout {
                    history_open: true,
                    history_width: history.width as u16,
                },
            })
            .unwrap();
        let saved = store.load().unwrap().unwrap();
        let next_ctx = eframe::egui::Context::default();
        crate::app::configure_style(&next_ctx);
        let mut next = History::with_roots(&next_ctx, roots);
        assert!(!next.open);
        next.open = true;
        next.width = f32::from(saved.layout.history_width);
        for _ in 0..30 {
            frame(&next_ctx, &mut next);
        }
        assert_eq!(next.width, 437.0);
        next.open = false;
        frame(&next_ctx, &mut next);
        next.open = true;
        frame(&next_ctx, &mut next);
        assert_eq!(next.width, 437.0);
    }
    #[test]
    fn keyboard_search_selects_a_result_and_escape_returns_to_terminal() {
        use eframe::egui::{self, Event, Key, Modifiers};
        let ctx = egui::Context::default();
        crate::app::configure_style(&ctx);
        let dir = tempfile::tempdir().unwrap();
        let mut history = History::with_roots(
            &ctx,
            Roots {
                codex: dir.path().join("codex"),
                claude: dir.path().join("claude"),
                opencode: dir.path().join("opencode"),
            },
        );
        history.open = true;
        history.snapshot.conversations = [Agent::Codex, Agent::Claude]
            .into_iter()
            .map(|agent| Conversation {
                agent,
                id: agent.label().into(),
                title: "Needle chat".into(),
                cwd: Some(dir.path().into()),
                models: vec![],
                updated_ms: 0,
                archived: false,
            })
            .collect();
        history.focus_search = true;
        history.width = 410.0;
        let key = |key| Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        let frame = |history: &mut History, events| {
            let mut result = None;
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1000.0, 650.0),
                    )),
                    focused: true,
                    events,
                    ..Default::default()
                },
                |ctx| {
                    result = history.show(ctx);
                },
            );
            result
        };
        frame(&mut history, vec![]);
        for _ in 0..20 {
            frame(&mut history, vec![]);
        }
        assert_eq!(
            history.width, 410.0,
            "Search controls must not expand the panel on each frame"
        );
        frame(&mut history, vec![Event::Text("needle".into())]);
        assert_eq!(history.query, "needle");
        frame(&mut history, vec![key(Key::ArrowDown)]);
        assert_eq!(history.selected, 1);
        let chosen = frame(&mut history, vec![key(Key::Enter)]).unwrap();
        assert_eq!(chosen.agent, Agent::Claude);
        history.focus_search = true;
        frame(&mut history, vec![]);
        frame(&mut history, vec![key(Key::Escape)]);
        assert!(history.return_to_terminal);
    }

    #[test]
    fn resume_uses_saved_id_and_directory_without_sending_a_prompt() {
        let cwd = std::env::current_dir().unwrap();
        for agent in [Agent::Codex, Agent::Claude, Agent::OpenCode] {
            let conversation = Conversation {
                agent,
                id: "session_abc-123".into(),
                title: "A chat".into(),
                cwd: Some(cwd.clone()),
                models: vec!["observed-model".into()],
                updated_ms: 0,
                archived: false,
            };
            let spec = conversation.resume_spec().unwrap();
            assert_eq!(spec.cwd, cwd);
            assert_eq!(spec.command.last().unwrap(), "session_abc-123");
            assert!(
                !spec
                    .command
                    .iter()
                    .any(|a| a == "--model" || a == "--prompt")
            );
            let mut malicious = conversation;
            malicious.id = "abc & echo injected".into();
            assert!(malicious.resume_spec().is_err());
        }
    }
}
