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
        let (program, args) = match self.agent {
            Agent::Codex => ("codex", vec!["resume".to_owned(), self.id.clone()]),
            Agent::Claude => ("claude", vec!["--resume".to_owned(), self.id.clone()]),
            Agent::OpenCode => ("opencode", vec!["--session".to_owned(), self.id.clone()]),
        };
        #[cfg(windows)]
        let command = if self.agent == Agent::Claude {
            std::iter::once(program.to_owned()).chain(args).collect()
        } else {
            [
                crate::model::default_shell(),
                "/D".into(),
                "/C".into(),
                program.into(),
            ]
            .into_iter()
            .chain(args)
            .collect()
        };
        #[cfg(not(windows))]
        let command = std::iter::once(program.to_owned()).chain(args).collect();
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
    fn with_roots(ctx: &eframe::egui::Context, roots: Roots) -> Self {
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
            open: true,
            width: 300.0,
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
