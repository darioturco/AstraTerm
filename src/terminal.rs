use anyhow::Result;
use portable_pty::{Child, CommandBuilder, MasterPty, PtySize, native_pty_system};
use std::collections::VecDeque;
use std::io::{Read, Write};
use std::sync::mpsc::{self, Receiver, SyncSender};

pub enum Output {
    Bytes(Vec<u8>),
    Closed,
    Error(String),
}

/// Use Claude's classic renderer without changing the host environment or an
/// explicitly inherited preference. Also covers Claude started inside a shell.
pub fn configure_claude(command: &mut CommandBuilder, compact: bool) {
    if compact
        && command
            .get_env("CLAUDE_CODE_DISABLE_ALTERNATE_SCREEN")
            .is_none()
        && command.get_env("CLAUDE_CODE_NO_FLICKER").is_none()
    {
        command.env("CLAUDE_CODE_DISABLE_ALTERNATE_SCREEN", "1");
    }
}

pub struct Terminal {
    pub parser: vt100::Parser<Replies>,
    pub status: String,
    master: Option<Box<dyn MasterPty + Send>>,
    child: Option<Box<dyn Child + Send + Sync>>,
    input: Option<SyncSender<Vec<u8>>>,
    output: Receiver<Output>,
    size: (u16, u16),
    pending_input: VecDeque<Vec<u8>>,
    pending_bytes: usize,
    pub generation: u64,
    pub running: bool,
    pub user_input: bool,
    pub last_output: Option<std::time::Instant>,
    tree: Option<crate::process_tree::ProcessTree>,
}

impl Terminal {
    #[cfg(test)]
    pub fn spawn(
        command: CommandBuilder,
        wake: impl Fn() + Send + Clone + 'static,
    ) -> Result<Self> {
        Self::spawn_sized(command, 2000, 24, 80, wake)
    }

    pub fn spawn_sized(
        mut command: CommandBuilder,
        scrollback: usize,
        rows: u16,
        cols: u16,
        wake: impl Fn() + Send + Clone + 'static,
    ) -> Result<Self> {
        anyhow::ensure!(rows > 0 && cols > 0, "Invalid initial terminal size");
        command.env("TERM", "xterm-256color");
        command.env("COLORTERM", "truecolor");
        // AstraTerm is an interactive color terminal, even when launched by a
        // noninteractive parent that exports NO_COLOR=1 / TERM=dumb.
        command.env_remove("NO_COLOR");
        command.env("CLICOLOR", "1");
        if command.get_env("FORCE_COLOR") == Some(std::ffi::OsStr::new("0")) {
            command.env_remove("FORCE_COLOR");
        }
        command.env("TERM_PROGRAM", "AstraTerm");
        let pair = native_pty_system().openpty(PtySize {
            rows,
            cols,
            pixel_width: 0,
            pixel_height: 0,
        })?;
        let mut reader = pair.master.try_clone_reader()?;
        let mut writer = pair.master.take_writer()?;
        let mut child = pair.slave.spawn_command(command)?;
        let tree = match crate::process_tree::ProcessTree::attach(child.as_ref()) {
            Ok(tree) => tree,
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(error);
            }
        };
        drop(pair.slave);
        // Bounded queues prevent a noisy child from consuming unlimited memory.
        let (tx, output) = mpsc::sync_channel(64);
        let errors = tx.clone();
        let input_wake = wake.clone();
        let (input, rx) = mpsc::sync_channel::<Vec<u8>>(64);
        std::thread::spawn(move || {
            while let Ok(bytes) = rx.recv() {
                if let Err(error) = writer.write_all(&bytes).and_then(|_| writer.flush()) {
                    let _ = errors.send(Output::Error(error.to_string()));
                    input_wake();
                    break;
                }
            }
        });
        std::thread::spawn(move || {
            let mut buffer = [0; 8192];
            loop {
                let message = match reader.read(&mut buffer) {
                    Ok(0) => Output::Closed,
                    Ok(n) => Output::Bytes(buffer[..n].to_vec()),
                    Err(e) => Output::Error(e.to_string()),
                };
                let done = !matches!(message, Output::Bytes(_));
                if tx.send(message).is_err() {
                    break;
                }
                wake();
                if done {
                    break;
                }
            }
        });
        Ok(Self {
            parser: vt100::Parser::new_with_callbacks(
                rows,
                cols,
                scrollback.min(5000),
                Replies::default(),
            ),
            status: "En ejecución".into(),
            master: Some(pair.master),
            child: Some(child),
            input: Some(input),
            output,
            size: (rows, cols),
            pending_input: VecDeque::new(),
            pending_bytes: 0,
            generation: 0,
            running: true,
            user_input: false,
            last_output: None,
            tree: Some(tree),
        })
    }

    pub fn poll(&mut self) {
        self.flush_input();
        let started = std::time::Instant::now();
        // Limit work per frame so continuous output cannot freeze the window.
        for _ in 0..16 {
            match self.output.try_recv() {
                Ok(Output::Bytes(bytes)) => {
                    self.last_output = Some(std::time::Instant::now());
                    self.parser.process(&bytes);
                    self.generation = self.generation.wrapping_add(1);
                    for reply in std::mem::take(&mut self.parser.callbacks_mut().pending) {
                        self.send(reply);
                    }
                }
                Ok(Output::Closed) => {
                    self.status = "Consola cerrada".into();
                    self.input = None;
                    self.running = false;
                }
                Ok(Output::Error(e)) => {
                    self.status = format!("PTY: {e}");
                    self.input = None;
                }
                Err(_) => break,
            }
            if started.elapsed() > std::time::Duration::from_millis(2) {
                break;
            }
        }
        if let Some(child) = &mut self.child
            && let Ok(Some(status)) = child.try_wait()
        {
            self.status = format!("Finalizó: {status}");
            self.input = None;
            self.running = false;
        }
        if self.input.is_none() {
            self.pending_input.clear();
            self.pending_bytes = 0;
        }
    }

    pub fn send_user(&mut self, bytes: Vec<u8>) {
        self.user_input |= !bytes.is_empty();
        self.send(bytes);
    }

    pub fn send(&mut self, bytes: Vec<u8>) {
        if self.input.is_none() {
            return;
        }
        if bytes.len() + self.pending_bytes > 4 * 1024 * 1024 {
            self.status = "El pegado supera 4 MiB; no se envió".into();
            return;
        }
        self.pending_bytes += bytes.len();
        self.pending_input
            .extend(bytes.chunks(8192).map(<[u8]>::to_vec));
        self.flush_input();
    }

    fn flush_input(&mut self) {
        let Some(input) = &self.input else {
            return;
        };
        while let Some(bytes) = self.pending_input.pop_front() {
            let length = bytes.len();
            match input.try_send(bytes) {
                Ok(()) => self.pending_bytes -= length,
                Err(mpsc::TrySendError::Full(bytes)) => {
                    self.pending_input.push_front(bytes);
                    break;
                }
                Err(mpsc::TrySendError::Disconnected(_)) => {
                    self.pending_bytes -= length;
                    self.status = "Entrada de la consola cerrada".into();
                    break;
                }
            }
        }
    }

    pub fn resize(&mut self, rows: u16, cols: u16) {
        if self.size == (rows, cols) {
            return;
        }
        match self
            .master
            .as_ref()
            .expect("PTY is alive until drop")
            .resize(PtySize {
                rows,
                cols,
                pixel_width: 0,
                pixel_height: 0,
            }) {
            Ok(()) => {
                self.parser.screen_mut().set_size(rows, cols);
                self.size = (rows, cols);
                self.generation = self.generation.wrapping_add(1);
            }
            Err(error) => self.status = format!("Cambio de tamaño: {error}"),
        }
    }
}

pub struct Replies {
    pending: Vec<Vec<u8>>,
    pub title: String,
    pub focus_reporting: bool,
    pub synchronized: bool,
    pub foreground: [u8; 3],
    pub background: [u8; 3],
    pub attention: u64,
    pub completed: u64,
    pub command_running: Option<bool>,
}

impl Default for Replies {
    fn default() -> Self {
        Self {
            pending: Vec::new(),
            title: String::new(),
            focus_reporting: false,
            synchronized: false,
            foreground: [220, 223, 230],
            background: [18, 20, 26],
            attention: 0,
            completed: 0,
            command_running: None,
        }
    }
}

impl vt100::Callbacks for Replies {
    fn audible_bell(&mut self, _: &mut vt100::Screen) {
        self.attention = self.attention.wrapping_add(1);
    }
    fn visual_bell(&mut self, _: &mut vt100::Screen) {
        self.attention = self.attention.wrapping_add(1);
    }
    fn unhandled_csi(
        &mut self,
        screen: &mut vt100::Screen,
        i1: Option<u8>,
        i2: Option<u8>,
        params: &[&[u16]],
        c: char,
    ) {
        let first = params.first().and_then(|p| p.first()).copied().unwrap_or(0);
        if i1 == Some(b'?') && i2.is_none() && matches!(c, 'h' | 'l') {
            for p in params {
                match p.first() {
                    Some(1004) => self.focus_reporting = c == 'h',
                    Some(2026) => self.synchronized = c == 'h',
                    _ => {}
                }
            }
            return;
        }
        if i1 == Some(b'?') && i2 == Some(b'$') && c == 'p' {
            let enabled = match first {
                1004 => Some(self.focus_reporting),
                2026 => Some(self.synchronized),
                2004 => Some(screen.bracketed_paste()),
                1 => Some(screen.application_cursor()),
                25 => Some(!screen.hide_cursor()),
                1049 => Some(screen.alternate_screen()),
                _ => None,
            };
            let status = enabled.map_or(0, |enabled| if enabled { 1 } else { 2 });
            self.pending
                .push(format!("\x1b[?{first};{status}$y").into_bytes());
            return;
        }
        let reply = match (i1, i2, c, first) {
            (None, None, 'n', 5) => b"\x1b[0n".to_vec(),
            (None, None, 'n', 6) => {
                let (r, c) = screen.cursor_position();
                format!("\x1b[{};{}R", r + 1, c + 1).into_bytes()
            }
            (None, None, 'c', 0) => b"\x1b[?1;2c".to_vec(),
            (Some(b'>'), None, 'c', 0) => b"\x1b[>0;1;0c".to_vec(),
            (None, None, 't', 18) => {
                let (r, c) = screen.size();
                format!("\x1b[8;{r};{c}t").into_bytes()
            }
            _ => return,
        };
        self.pending.push(reply);
    }

    fn set_window_title(&mut self, _: &mut vt100::Screen, title: &[u8]) {
        self.title = String::from_utf8_lossy(title)
            .chars()
            .filter(|c| !c.is_control())
            .take(120)
            .collect();
    }

    fn unhandled_osc(&mut self, _: &mut vt100::Screen, params: &[&[u8]]) {
        if let [b"133", phase, ..] = params {
            match *phase {
                b"A" | b"B" => self.command_running = Some(false),
                b"C" => self.command_running = Some(true),
                b"D" => {
                    self.command_running = Some(false);
                    self.completed = self.completed.wrapping_add(1);
                }
                _ => {}
            }
        }
        if let [op @ (b"10" | b"11"), b"?"] = params {
            let [r, g, b] = if *op == b"10" {
                self.foreground
            } else {
                self.background
            };
            let op = String::from_utf8_lossy(op);
            self.pending.push(
                format!("\x1b]{op};rgb:{r:02x}{r:02x}/{g:02x}{g:02x}/{b:02x}{b:02x}\x1b\\")
                    .into_bytes(),
            );
        }
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        self.input = None;
        // Signal the child before returning, so process exit cannot race the
        // cleanup thread. ClosePseudoConsole itself can block while draining.
        let master = self.master.take();
        if let Some(tree) = self.tree.take() {
            #[cfg(windows)]
            tree.terminate();
            #[cfg(unix)]
            if let Some(master) = &master {
                tree.terminate(master.as_ref());
            }
        }
        let mut child = self.child.take();
        if let Some(child) = &mut child {
            let _ = child.kill();
        }
        std::thread::spawn(move || {
            if let Some(mut child) = child {
                drop(master);
                let _ = child.wait();
            }
        });
    }
}

#[cfg(test)]
mod tests {
    #[test]
    #[cfg(windows)]
    #[ignore = "Starts a local Claude CLI, edits unsent text, and writes diagnostic screens under target"]
    fn claude_unsent_editing_smoke() {
        use super::*;
        use std::time::{Duration, Instant};
        let exe = std::env::var_os("ASTRATERM_CLAUDE_EXE").expect("Set ASTRATERM_CLAUDE_EXE");
        let spec = crate::model::TabSpec::new(
            std::env::var_os("USERPROFILE")
                .map(std::path::PathBuf::from)
                .unwrap()
                .join("Desktop"),
            vec![exe.to_string_lossy().into_owned()],
        );
        let mut command = spec
            .builder_with_shell(&crate::model::default_shell_command())
            .unwrap();
        configure_claude(&mut command, true);
        let mut terminal = Terminal::spawn_sized(command, 2000, 40, 140, || {}).unwrap();
        let pump = |terminal: &mut Terminal, trace: &mut Vec<u8>, ms| {
            let deadline = Instant::now() + Duration::from_millis(ms);
            while Instant::now() < deadline {
                while let Ok(output) = terminal.output.try_recv() {
                    if let Output::Bytes(bytes) = output {
                        trace.extend(&bytes);
                        terminal.parser.process(&bytes);
                        for reply in std::mem::take(&mut terminal.parser.callbacks_mut().pending) {
                            terminal.send(reply);
                        }
                    }
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        };
        let mut trace = Vec::new();
        pump(&mut terminal, &mut trace, 10000);
        let startup = terminal.parser.screen().contents();
        assert!(
            startup
                .lines()
                .any(|line| line.chars().count() == 140 && line.chars().all(|c| c == '─')),
            "Claude did not start at full width: {startup}"
        );
        for (stage, input, expected) in [
            ("initial", &b""[..], "❯"),
            ("q", b"q", "❯ q"),
            ("qz", b"z", "❯ qz"),
            ("qzx", b"x", "❯ qzx"),
            ("qz-delete", b"\x7f", "❯ qz"),
            ("q-delete", b"\x7f", "❯ q"),
            ("empty", b"\x7f", "❯"),
        ] {
            terminal.send(input.to_vec());
            pump(&mut terminal, &mut trace, 350);
            let screen = terminal.parser.screen();
            let snapshot = format!(
                "cursor={:?}\n{}",
                screen.cursor_position(),
                screen.contents()
            );
            std::fs::write(format!("target/claude-edit-{stage}.txt"), &snapshot).unwrap();
            std::fs::write(format!("target/claude-edit-{stage}.bin"), &trace).unwrap();
            trace.clear();
            let contents = screen.contents();
            let prompt = contents
                .lines()
                .find(|line| line.starts_with('❯'))
                .expect("Claude prompt")
                .replace('\u{a0}', " ");
            assert_eq!(prompt.trim_end(), expected, "Unexpected prompt at {stage}");
            println!("{stage}: editing and erase OK");
        }
    }

    #[test]
    #[cfg(windows)]
    fn child_observes_initial_size_before_any_resize() {
        use super::*;
        let mut command = CommandBuilder::new("powershell.exe");
        command.args([
            "-NoLogo",
            "-NoProfile",
            "-Command",
            "$s=$Host.UI.RawUI.WindowSize; Write-Output ('INITIAL_SIZE:'+$s.Width+':'+$s.Height)",
        ]);
        let mut terminal = Terminal::spawn_sized(command, 2000, 31, 137, || {}).unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            terminal.poll();
            if terminal
                .parser
                .screen()
                .contents()
                .contains("INITIAL_SIZE:137:31")
            {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "Wrong initial size: {}",
                terminal.parser.screen().contents()
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }
    #[test]
    fn compact_claude_respects_explicit_preferences() {
        use portable_pty::CommandBuilder;
        let fresh = || {
            let mut command = CommandBuilder::new("claude");
            command.env_remove("CLAUDE_CODE_DISABLE_ALTERNATE_SCREEN");
            command.env_remove("CLAUDE_CODE_NO_FLICKER");
            command
        };
        let mut command = fresh();
        super::configure_claude(&mut command, true);
        assert_eq!(
            command.get_env("CLAUDE_CODE_DISABLE_ALTERNATE_SCREEN"),
            Some(std::ffi::OsStr::new("1"))
        );
        let mut command = fresh();
        super::configure_claude(&mut command, false);
        assert!(
            command
                .get_env("CLAUDE_CODE_DISABLE_ALTERNATE_SCREEN")
                .is_none()
        );
        for name in [
            "CLAUDE_CODE_DISABLE_ALTERNATE_SCREEN",
            "CLAUDE_CODE_NO_FLICKER",
        ] {
            let mut command = fresh();
            command.env(name, "0");
            super::configure_claude(&mut command, true);
            assert_eq!(command.get_env(name), Some(std::ffi::OsStr::new("0")));
            if name == "CLAUDE_CODE_NO_FLICKER" {
                assert!(
                    command
                        .get_env("CLAUDE_CODE_DISABLE_ALTERNATE_SCREEN")
                        .is_none()
                );
            }
        }
    }
    use super::*;
    #[test]
    fn attention_and_command_completion_are_explicit_terminal_signals() {
        let mut parser = vt100::Parser::new_with_callbacks(4, 20, 0, Replies::default());
        parser.process(b"\x1b]133;C\x07");
        assert_eq!(parser.callbacks().command_running, Some(true));
        parser.process(b"\x1b]133;D;0\x07");
        assert_eq!(parser.callbacks().command_running, Some(false));
        assert_eq!(parser.callbacks().completed, 1);
        parser.process(b"\x07");
        assert_eq!(parser.callbacks().attention, 1);
        assert!(parser.screen().contents().is_empty());
    }

    #[test]
    fn inherited_no_color_does_not_disable_pty_colors() {
        #[cfg(windows)]
        let mut command = CommandBuilder::new("powershell.exe");
        #[cfg(windows)]
        command.args(["-NoLogo","-NoProfile","-Command","if(Test-Path Env:NO_COLOR){[Console]::Write('COLOR_DISABLED')}else{[Console]::Write([char]27+'[31mCOLOR_ENABLED'+[char]27+'[0m')}"]);
        #[cfg(not(windows))]
        let mut command = CommandBuilder::new("/bin/sh");
        #[cfg(not(windows))]
        command.args(["-c", "if [ -n \"${NO_COLOR+x}\" ]; then printf COLOR_DISABLED; else printf '\033[31mCOLOR_ENABLED\033[0m'; fi"]);
        command.env("NO_COLOR", "1");
        let mut terminal = Terminal::spawn(command, || {}).unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            terminal.poll();
            if terminal
                .parser
                .screen()
                .contents()
                .contains("COLOR_ENABLED")
            {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "Color disabled: {}",
                terminal.parser.screen().contents()
            );
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let screen = terminal.parser.screen();
        assert!((0..24).any(|r| (0..80).any(|c| {
            screen
                .cell(r, c)
                .is_some_and(|c| c.contents() == "C" && c.fgcolor() != vt100::Color::Default)
        })));
    }

    #[test]
    fn cursor_query_can_be_split_across_reads() {
        let mut parser = vt100::Parser::new_with_callbacks(24, 80, 0, Replies::default());
        parser.process(b"abc\x1b[6");
        parser.process(b"n");
        assert_eq!(parser.callbacks().pending, vec![b"\x1b[1;4R".to_vec()]);
    }

    #[test]
    fn agent_queries_modes_and_titles_are_handled_without_drawing_them() {
        let mut p = vt100::Parser::new_with_callbacks(30, 100, 0, Replies::default());
        p.process(
            b"\x1b[?1004h\x1b[?2026h\x1b[?2026$p\x1b[>c\x1b[18t\x1b]11;?\x07\x1b]2;agent\x07",
        );
        assert!(p.callbacks().focus_reporting);
        assert!(p.callbacks().synchronized);
        assert_eq!(p.callbacks().title, "agent");
        assert_eq!(
            p.callbacks().pending,
            vec![
                b"\x1b[?2026;1$y".to_vec(),
                b"\x1b[>0;1;0c".to_vec(),
                b"\x1b[8;30;100t".to_vec(),
                b"\x1b]11;rgb:1212/1414/1a1a\x1b\\".to_vec()
            ]
        );
        p.process(b"\x1b[?2026l\x1b[?9999$p");
        assert!(!p.callbacks().synchronized);
        assert_eq!(p.callbacks().pending.last().unwrap(), b"\x1b[?9999;0$y");
        assert_eq!(p.screen().contents(), "");
    }

    #[test]
    fn real_pty_accepts_input_and_resize() {
        #[cfg(windows)]
        let command = CommandBuilder::new("cmd.exe");
        #[cfg(not(windows))]
        let command = CommandBuilder::new("/bin/sh");
        let mut terminal = Terminal::spawn(command, || {}).unwrap();
        terminal.resize(30, 100);
        assert_eq!(terminal.parser.screen().size(), (30, 100));
        terminal.send(b"echo AGENTTERM_PTY_OK\r".to_vec());
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
        while std::time::Instant::now() < deadline {
            terminal.poll();
            // Require a standalone output line, not just the shell's input echo.
            if terminal
                .parser
                .screen()
                .contents()
                .lines()
                .any(|l| l.trim() == "AGENTTERM_PTY_OK")
            {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        panic!(
            "PTY output missing: {} / {}",
            terminal.status,
            terminal.parser.screen().contents()
        );
    }

    #[test]
    fn input_backpressure_keeps_every_byte_and_rejects_oversized_paste_atomically() {
        #[cfg(windows)]
        let command = CommandBuilder::new("cmd.exe");
        #[cfg(not(windows))]
        let command = CommandBuilder::new("/bin/sh");
        let mut terminal = Terminal::spawn(command, || {}).unwrap();
        let (tx, rx) = mpsc::sync_channel(1);
        terminal.input = Some(tx);
        let payload: Vec<_> = (0..25_000).map(|i| (i % 251) as u8).collect();
        terminal.send(payload.clone());
        let mut received = Vec::new();
        loop {
            if let Ok(chunk) = rx.try_recv() {
                received.extend(chunk);
            }
            terminal.flush_input();
            if terminal.pending_input.is_empty() {
                while let Ok(chunk) = rx.try_recv() {
                    received.extend(chunk);
                }
                break;
            }
        }
        assert_eq!(received, payload);
        terminal.send(vec![b'x'; 4 * 1024 * 1024 + 1]);
        assert!(rx.try_recv().is_err());
        assert_eq!(terminal.pending_bytes, 0);
        assert!(terminal.status.contains("no se envió"));
    }

    #[test]
    fn three_terminals_keep_output_isolated() {
        let mut terminals: Vec<_> = (0..3)
            .map(|i| {
                #[cfg(windows)]
                let mut command = CommandBuilder::new("cmd.exe");
                #[cfg(not(windows))]
                let mut command = CommandBuilder::new("/bin/sh");
                #[cfg(windows)]
                command.args(["/D", "/C", &format!("echo TAB_{i}")]);
                #[cfg(not(windows))]
                command.args(["-c", &format!("printf TAB_{i}")]);
                Terminal::spawn(command, || {}).unwrap()
            })
            .collect();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
        loop {
            for terminal in &mut terminals {
                terminal.poll();
            }
            if terminals
                .iter()
                .enumerate()
                .all(|(i, t)| t.parser.screen().contents().contains(&format!("TAB_{i}")))
            {
                break;
            }
            assert!(std::time::Instant::now() < deadline, "Missing tab output");
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        for (i, terminal) in terminals.iter().enumerate() {
            for other in 0..3 {
                if i != other {
                    assert!(
                        !terminal
                            .parser
                            .screen()
                            .contents()
                            .contains(&format!("TAB_{other}"))
                    );
                }
            }
        }
    }

    #[cfg(windows)]
    #[test]
    fn closing_terminal_terminates_descendant_process() {
        use windows_sys::Win32::{
            Foundation::{CloseHandle, WAIT_OBJECT_0},
            System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject},
        };
        let mut command = CommandBuilder::new("powershell.exe");
        command.args(["-NoLogo","-NoProfile","-Command","$p=Start-Process powershell.exe -ArgumentList '-NoProfile','-Command','Start-Sleep -Seconds 60' -WindowStyle Hidden -PassThru; Write-Output ('DESCENDANT:'+$p.Id); Start-Sleep -Seconds 60"]);
        let mut terminal = Terminal::spawn(command, || {}).unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
        let pid = loop {
            terminal.poll();
            if let Some(pid) = terminal
                .parser
                .screen()
                .contents()
                .lines()
                .find_map(|s| s.strip_prefix("DESCENDANT:")?.trim().parse::<u32>().ok())
            {
                break pid;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "Descendant did not start: {}",
                terminal.parser.screen().contents()
            );
            std::thread::sleep(std::time::Duration::from_millis(20));
        };
        // SAFETY: this handle is opened only for synchronization, then closed
        // after observing termination of the child created by this test.
        unsafe {
            let process = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
            assert!(!process.is_null());
            drop(terminal);
            let status = WaitForSingleObject(process, 5000);
            CloseHandle(process);
            assert_eq!(
                status, WAIT_OBJECT_0,
                "Descendant survived closing terminal"
            );
        }
    }
}
