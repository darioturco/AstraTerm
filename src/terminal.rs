use anyhow::Result;
use portable_pty::{Child, CommandBuilder, MasterPty, PtySize, native_pty_system};
use std::io::{Read, Write};
use std::sync::mpsc::{self, Receiver, SyncSender};

pub enum Output {
    Bytes(Vec<u8>),
    Closed,
    Error(String),
}

pub struct Terminal {
    pub parser: vt100::Parser<Replies>,
    pub status: String,
    master: Option<Box<dyn MasterPty + Send>>,
    child: Option<Box<dyn Child + Send + Sync>>,
    input: Option<SyncSender<Vec<u8>>>,
    output: Receiver<Output>,
    size: (u16, u16),
}

impl Terminal {
    pub fn spawn(
        mut command: CommandBuilder,
        wake: impl Fn() + Send + Clone + 'static,
    ) -> Result<Self> {
        command.env("TERM", "xterm-256color");
        command.env("COLORTERM", "truecolor");
        let pair = native_pty_system().openpty(PtySize {
            rows: 24,
            cols: 80,
            pixel_width: 0,
            pixel_height: 0,
        })?;
        let mut reader = pair.master.try_clone_reader()?;
        let mut writer = pair.master.take_writer()?;
        let child = pair.slave.spawn_command(command)?;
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
            parser: vt100::Parser::new_with_callbacks(24, 80, 10_000, Replies::default()),
            status: "Running".into(),
            master: Some(pair.master),
            child: Some(child),
            input: Some(input),
            output,
            size: (24, 80),
        })
    }

    pub fn poll(&mut self) {
        // Limit work per frame so continuous output cannot freeze the window.
        for _ in 0..64 {
            match self.output.try_recv() {
                Ok(Output::Bytes(bytes)) => {
                    self.parser.process(&bytes);
                    for reply in std::mem::take(&mut self.parser.callbacks_mut().pending) {
                        self.send(reply);
                    }
                }
                Ok(Output::Closed) => {
                    self.status = "Shell closed".into();
                    self.input = None;
                }
                Ok(Output::Error(e)) => {
                    self.status = format!("PTY: {e}");
                    self.input = None;
                }
                Err(_) => break,
            }
        }
        if let Some(child) = &mut self.child
            && let Ok(Some(status)) = child.try_wait()
        {
            self.status = format!("Exited: {status}");
            self.input = None;
        }
    }

    pub fn send(&mut self, bytes: Vec<u8>) {
        if let Some(input) = &self.input {
            match input.try_send(bytes) {
                Ok(()) => {}
                Err(mpsc::TrySendError::Full(_)) => {
                    self.status = "Input queue full; input was not sent".into()
                }
                Err(mpsc::TrySendError::Disconnected(_)) => {
                    self.status = "Shell input closed".into()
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
            }
            Err(error) => self.status = format!("Resize: {error}"),
        }
    }
}

#[derive(Default)]
pub struct Replies {
    pending: Vec<Vec<u8>>,
}

impl vt100::Callbacks for Replies {
    fn unhandled_csi(
        &mut self,
        screen: &mut vt100::Screen,
        i1: Option<u8>,
        i2: Option<u8>,
        params: &[&[u16]],
        c: char,
    ) {
        if i1.is_some() || i2.is_some() {
            return;
        }
        let first = params.first().and_then(|p| p.first()).copied().unwrap_or(0);
        let reply = match (c, first) {
            ('n', 5) => b"\x1b[0n".to_vec(),
            ('n', 6) => {
                let (r, c) = screen.cursor_position();
                format!("\x1b[{};{}R", r + 1, c + 1).into_bytes()
            }
            ('c', 0) => b"\x1b[?1;2c".to_vec(),
            _ => return,
        };
        self.pending.push(reply);
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        self.input = None;
        // Signal the child before returning, so process exit cannot race the
        // cleanup thread. ClosePseudoConsole itself can block while draining.
        let master = self.master.take();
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
    use super::*;

    #[test]
    fn cursor_query_can_be_split_across_reads() {
        let mut parser = vt100::Parser::new_with_callbacks(24, 80, 0, Replies::default());
        parser.process(b"abc\x1b[6");
        parser.process(b"n");
        assert_eq!(parser.callbacks().pending, vec![b"\x1b[1;4R".to_vec()]);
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
}
