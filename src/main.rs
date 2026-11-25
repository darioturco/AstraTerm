#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod terminal;
use eframe::egui::{self, Color32, Event, FontId, Key, Pos2, Rect, Sense, Vec2};
use portable_pty::CommandBuilder;
use terminal::Terminal;

fn main() -> eframe::Result {
    let args: Vec<String> = std::env::args().skip(1).collect();
    eframe::run_native(
        "AgentTerm",
        eframe::NativeOptions {
            viewport: egui::ViewportBuilder::default().with_inner_size([1000.0, 650.0]),
            ..Default::default()
        },
        Box::new(move |cc| {
            cc.egui_ctx.set_theme(egui::Theme::Dark);
            let mut command = if args.is_empty() {
                #[cfg(windows)]
                let command = CommandBuilder::new(
                    std::env::var_os("COMSPEC").unwrap_or_else(|| "cmd.exe".into()),
                );
                #[cfg(not(windows))]
                let command = CommandBuilder::new(
                    std::env::var_os("SHELL").unwrap_or_else(|| "/bin/sh".into()),
                );
                command
            } else {
                let mut command = CommandBuilder::new(&args[0]);
                command.args(&args[1..]);
                command
            };
            if let Ok(cwd) = std::env::current_dir() {
                command.cwd(cwd);
            }
            let ctx = cc.egui_ctx.clone();
            let result = Terminal::spawn(command, move || ctx.request_repaint());
            let (terminal, error) = match result {
                Ok(terminal) => (Some(terminal), None),
                Err(error) => (None, Some(format!("Could not start shell: {error:#}"))),
            };
            Ok(Box::new(App { terminal, error }))
        }),
    )
}

struct App {
    terminal: Option<Terminal>,
    error: Option<String>,
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        ctx.request_repaint_after(std::time::Duration::from_millis(100));
        egui::TopBottomPanel::top("bar").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.strong("AgentTerm · shell 1");
                ui.separator();
                ui.label("Prototype · Ctrl+Shift+V: paste · wheel: history");
                if ui.button("Copy screen").clicked()
                    && let Some(terminal) = &self.terminal
                {
                    ctx.copy_text(terminal.parser.screen().contents());
                }
            });
        });
        if let Some(terminal) = &mut self.terminal {
            terminal.poll();
            egui::TopBottomPanel::bottom("status").show(ctx, |ui| {
                ui.label(&terminal.status);
            });
        }
        egui::CentralPanel::default()
            .frame(
                egui::Frame::NONE
                    .fill(Color32::from_rgb(18, 20, 26))
                    .inner_margin(8.0),
            )
            .show(ctx, |ui| {
                if let Some(error) = &self.error {
                    ui.colored_label(Color32::LIGHT_RED, error);
                    return;
                }
                let Some(terminal) = &mut self.terminal else {
                    return;
                };
                let font = FontId::monospace(16.0);
                let cell = Vec2::new(ui.fonts_mut(|f| f.glyph_width(&font, 'M')), 20.0);
                let (rect, response) = ui.allocate_exact_size(ui.available_size(), Sense::click());
                if response.clicked()
                    || !ctx.memory(|m| m.has_focus(response.id))
                        && ctx.memory(|m| m.focused().is_none())
                {
                    response.request_focus();
                }
                let cols = (rect.width() / cell.x).floor().clamp(2.0, 500.0) as u16;
                let rows = (rect.height() / cell.y).floor().clamp(1.0, 300.0) as u16;
                terminal.resize(rows, cols);
                if response.hovered() {
                    let scroll = ui.input(|i| i.raw_scroll_delta.y);
                    if scroll != 0.0 && !terminal.parser.screen().alternate_screen() {
                        let old = terminal.parser.screen().scrollback();
                        let offset = if scroll > 0.0 {
                            old.saturating_add(3)
                        } else {
                            old.saturating_sub(3)
                        };
                        terminal.parser.screen_mut().set_scrollback(offset);
                    }
                }
                if response.has_focus() {
                    for event in ui.input(|i| i.events.clone()) {
                        if matches!(event, Event::Copy)
                            && ui.input(|i| i.modifiers.shift || i.modifiers.mac_cmd)
                        {
                            ctx.copy_text(terminal.parser.screen().contents());
                            continue;
                        }
                        let screen = terminal.parser.screen();
                        if let Some(bytes) =
                            encode(event, screen.application_cursor(), screen.bracketed_paste())
                        {
                            terminal.parser.screen_mut().set_scrollback(0);
                            terminal.send(bytes);
                        }
                    }
                }
                let screen = terminal.parser.screen();
                let painter = ui.painter().with_clip_rect(rect);
                for row in 0..rows {
                    for col in 0..cols {
                        let Some(c) = screen.cell(row, col) else {
                            continue;
                        };
                        if c.is_wide_continuation() {
                            continue;
                        }
                        let pos = rect.min + Vec2::new(col as f32 * cell.x, row as f32 * cell.y);
                        let width = if c.is_wide() { cell.x * 2.0 } else { cell.x };
                        let mut fg = color(c.fgcolor(), Color32::from_rgb(220, 223, 230));
                        let mut bg = color(c.bgcolor(), Color32::from_rgb(18, 20, 26));
                        if c.inverse() {
                            std::mem::swap(&mut fg, &mut bg);
                        }
                        painter.rect_filled(
                            Rect::from_min_size(pos, Vec2::new(width, cell.y)),
                            0.0,
                            bg,
                        );
                        // Each glyph is anchored to its cell; proportional fallback must not shift later columns.
                        painter.text(pos, egui::Align2::LEFT_TOP, c.contents(), font.clone(), fg);
                        if c.underline() {
                            painter.line_segment(
                                [pos + Vec2::new(0.0, 18.0), pos + Vec2::new(width, 18.0)],
                                (1.0, fg),
                            );
                        }
                    }
                }
                if !screen.hide_cursor() && screen.scrollback() == 0 {
                    let (row, col) = screen.cursor_position();
                    let pos = rect.min + Vec2::new(col as f32 * cell.x, row as f32 * cell.y);
                    painter.line_segment(
                        [
                            Pos2::new(pos.x, pos.y + 19.0),
                            Pos2::new(pos.x + cell.x, pos.y + 19.0),
                        ],
                        (2.0, Color32::WHITE),
                    );
                }
            });
    }
}

fn encode(event: Event, application: bool, bracketed: bool) -> Option<Vec<u8>> {
    match event {
        // egui-winit turns Ctrl+C/X into clipboard events before the app sees keys.
        Event::Copy => Some(vec![3]),
        Event::Cut => Some(vec![24]),
        Event::Text(text) => Some(text.into_bytes()),
        Event::Paste(text) => {
            let text = text.replace("\r\n", "\n").replace('\n', "\r");
            Some(if bracketed {
                format!("\x1b[200~{text}\x1b[201~").into_bytes()
            } else {
                text.into_bytes()
            })
        }
        Event::Key {
            key,
            pressed: true,
            modifiers,
            ..
        } => {
            if modifiers.ctrl && !modifiers.alt && !modifiers.shift {
                let c = match key {
                    Key::A => 1,
                    Key::B => 2,
                    Key::C => 3,
                    Key::D => 4,
                    Key::E => 5,
                    Key::F => 6,
                    Key::G => 7,
                    Key::H => 8,
                    Key::I => 9,
                    Key::J => 10,
                    Key::K => 11,
                    Key::L => 12,
                    Key::M => 13,
                    Key::N => 14,
                    Key::O => 15,
                    Key::P => 16,
                    Key::Q => 17,
                    Key::R => 18,
                    Key::S => 19,
                    Key::T => 20,
                    Key::U => 21,
                    Key::V => 22,
                    Key::W => 23,
                    Key::X => 24,
                    Key::Y => 25,
                    Key::Z => 26,
                    _ => 0,
                };
                if c != 0 {
                    return Some(vec![c]);
                }
            }
            let seq = match key {
                Key::Enter => "\r",
                Key::Backspace => "\x7f",
                Key::Escape => "\x1b",
                Key::Tab if modifiers.shift => "\x1b[Z",
                Key::Tab => "\t",
                Key::ArrowUp if application => "\x1bOA",
                Key::ArrowDown if application => "\x1bOB",
                Key::ArrowRight if application => "\x1bOC",
                Key::ArrowLeft if application => "\x1bOD",
                Key::ArrowUp => "\x1b[A",
                Key::ArrowDown => "\x1b[B",
                Key::ArrowRight => "\x1b[C",
                Key::ArrowLeft => "\x1b[D",
                Key::Home => "\x1b[H",
                Key::End => "\x1b[F",
                Key::Delete => "\x1b[3~",
                Key::Insert => "\x1b[2~",
                Key::PageUp => "\x1b[5~",
                Key::PageDown => "\x1b[6~",
                Key::F1 => "\x1bOP",
                Key::F2 => "\x1bOQ",
                Key::F3 => "\x1bOR",
                Key::F4 => "\x1bOS",
                Key::F5 => "\x1b[15~",
                Key::F6 => "\x1b[17~",
                Key::F7 => "\x1b[18~",
                Key::F8 => "\x1b[19~",
                Key::F9 => "\x1b[20~",
                Key::F10 => "\x1b[21~",
                Key::F11 => "\x1b[23~",
                Key::F12 => "\x1b[24~",
                _ => return None,
            };
            Some(seq.as_bytes().to_vec())
        }
        _ => None,
    }
}

fn color(c: vt100::Color, default: Color32) -> Color32 {
    match c {
        vt100::Color::Default => default,
        vt100::Color::Rgb(r, g, b) => Color32::from_rgb(r, g, b),
        vt100::Color::Idx(i) => {
            const ANSI: [[u8; 3]; 16] = [
                [0, 0, 0],
                [205, 49, 49],
                [13, 188, 121],
                [229, 229, 16],
                [36, 114, 200],
                [188, 63, 188],
                [17, 168, 205],
                [229, 229, 229],
                [102, 102, 102],
                [241, 76, 76],
                [35, 209, 139],
                [245, 245, 67],
                [59, 142, 234],
                [214, 112, 214],
                [41, 184, 219],
                [255, 255, 255],
            ];
            let [r, g, b] = if i < 16 {
                ANSI[i as usize]
            } else if i < 232 {
                let n = i - 16;
                let level = |v: u8| if v == 0 { 0 } else { 55 + v * 40 };
                [level(n / 36), level(n / 6 % 6), level(n % 6)]
            } else {
                let v = 8 + (i - 232) * 10;
                [v, v, v]
            };
            Color32::from_rgb(r, g, b)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn paste_respects_terminal_mode() {
        assert_eq!(
            encode(Event::Paste("a\nb".into()), false, true).unwrap(),
            b"\x1b[200~a\rb\x1b[201~"
        );
    }

    #[test]
    fn clipboard_shortcuts_still_allow_shell_interrupt() {
        assert_eq!(encode(Event::Copy, false, false), Some(vec![3]));
        assert_eq!(encode(Event::Cut, false, false), Some(vec![24]));
    }
    #[test]
    fn vt_redraw_and_wide_characters_keep_columns() {
        let mut p = vt100::Parser::new(4, 20, 10);
        p.process("old\r\x1b[2K界X".as_bytes());
        assert_eq!(p.screen().cell(0, 0).unwrap().contents(), "界");
        assert!(p.screen().cell(0, 1).unwrap().is_wide_continuation());
        assert_eq!(p.screen().cell(0, 2).unwrap().contents(), "X");
        assert_eq!(p.screen().cursor_position(), (0, 3));
        p.process(b"\x1b[?1049hother\x1b[?1049l");
        assert_eq!(p.screen().cell(0, 2).unwrap().contents(), "X");
    }
}
