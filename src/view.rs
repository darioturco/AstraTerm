use crate::{config::Settings, input::encode, mouse, terminal::Terminal};
use eframe::egui::{
    self, Color32, Event, FontId, ImeEvent, PointerButton, Pos2, Rect, Sense, Vec2,
};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use unicode_normalization::UnicodeNormalization;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Selection {
    start: (u16, u16),
    end: (u16, u16),
}
impl Selection {
    fn bounds(self) -> ((u16, u16), (u16, u16)) {
        if self.start <= self.end {
            (self.start, self.end)
        } else {
            (self.end, self.start)
        }
    }
    fn contains(self, row: u16, col: u16) -> bool {
        let (a, b) = self.bounds();
        (row, col) >= a && (row, col) <= b
    }
    fn text(self, screen: &vt100::Screen) -> String {
        let (mut a, b) = self.bounds();
        if screen
            .cell(a.0, a.1)
            .is_some_and(|c| c.is_wide_continuation())
        {
            a.1 = a.1.saturating_sub(1);
        }
        let end = b.1
            + if screen.cell(b.0, b.1).is_some_and(|c| c.is_wide()) {
                2
            } else {
                1
            };
        screen.contents_between(a.0, a.1, b.0, end.min(screen.size().1))
    }
}
struct CellPaint {
    rect: Rect,
    background: Option<Color32>,
    galley: Option<Arc<egui::Galley>>,
    underline: Option<Color32>,
}
#[derive(PartialEq)]
struct CacheKey {
    generation: u64,
    scrollback: usize,
    rect: Rect,
    cell: Vec2,
    selection: Option<Selection>,
    settings: Settings,
    scale: f32,
}
#[derive(Default)]
pub struct State {
    pub has_focus: bool,
    selection: Option<Selection>,
    selecting: bool,
    mouse_down: Option<u8>,
    last_mouse: Option<(u16, u16)>,
    preedit: String,
    composing: bool,
    cache: Vec<CellPaint>,
    cache_key: Option<CacheKey>,
    sync_since: Option<Instant>,
    cursor: Option<Rect>,
}
impl State {
    pub fn copy_text(&self, screen: &vt100::Screen) -> String {
        self.selection
            .map_or_else(|| screen.contents(), |s| s.text(screen))
    }
}
fn rgb(c: [u8; 3]) -> Color32 {
    Color32::from_rgb(c[0], c[1], c[2])
}
fn position(pos: Pos2, rect: Rect, cell: Vec2, rows: u16, cols: u16) -> (u16, u16) {
    (
        ((pos.y - rect.top()) / cell.y)
            .floor()
            .clamp(0.0, f32::from(rows - 1)) as u16,
        ((pos.x - rect.left()) / cell.x)
            .floor()
            .clamp(0.0, f32::from(cols - 1)) as u16,
    )
}

pub fn show(
    ui: &mut egui::Ui,
    terminal: &mut Terminal,
    force_focus: bool,
    settings: &Settings,
    enabled: bool,
    state: &mut State,
) {
    let ctx = ui.ctx().clone();
    let font = FontId::monospace(settings.font_size);
    let cell = Vec2::new(
        ui.fonts_mut(|f| f.glyph_width(&font, 'M')),
        (settings.font_size * 1.3).ceil(),
    );
    let (rect, response) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
    if enabled && (force_focus || response.clicked() || ctx.memory(|m| m.focused().is_none())) {
        response.request_focus();
    }
    state.has_focus = enabled && response.has_focus();
    if enabled && response.has_focus() {
        ctx.memory_mut(|m| {
            m.set_focus_lock_filter(
                response.id,
                egui::EventFilter {
                    tab: true,
                    horizontal_arrows: true,
                    vertical_arrows: true,
                    escape: true,
                },
            )
        });
    }
    let cols = (rect.width() / cell.x).floor().clamp(2.0, 400.0) as u16;
    let rows = (rect.height() / cell.y).floor().clamp(1.0, 200.0) as u16;
    if terminal.parser.screen().size() != (rows, cols) {
        state.selection = None;
    }
    terminal.resize(rows, cols);
    let modifiers = ui.input(|i| i.modifiers);
    let mouse_mode = terminal.parser.screen().mouse_protocol_mode();
    let mouse_encoding = terminal.parser.screen().mouse_protocol_encoding();
    for event in ui.input(|i| i.events.clone()) {
        if !enabled {
            continue;
        }
        match &event {
            Event::PointerButton {
                pos,
                button,
                pressed,
                modifiers: m,
            } if rect.contains(*pos) || !pressed && state.mouse_down.is_some() => {
                let point = position(*pos, rect, cell, rows, cols);
                let button = match button {
                    PointerButton::Primary => 0,
                    PointerButton::Middle => 1,
                    PointerButton::Secondary => 2,
                    _ => continue,
                };
                if mouse_mode != vt100::MouseProtocolMode::None && !m.shift {
                    state.selection = None;
                    state.mouse_down = if *pressed { Some(button) } else { None };
                    let action = if *pressed {
                        mouse::Action::Press(button)
                    } else {
                        mouse::Action::Release(button)
                    };
                    if let Some(bytes) =
                        mouse::encode(mouse_mode, mouse_encoding, action, point.0, point.1, *m)
                    {
                        terminal.send(bytes);
                    }
                } else if button == 0 {
                    if *pressed {
                        state.selection = Some(Selection {
                            start: point,
                            end: point,
                        });
                        state.selecting = true;
                    } else {
                        state.selecting = false;
                        if state.selection.is_some_and(|s| s.start == s.end) {
                            state.selection = None;
                        }
                    }
                }
            }
            Event::PointerMoved(pos)
                if rect.contains(*pos) || state.selecting || state.mouse_down.is_some() =>
            {
                let point = position(*pos, rect, cell, rows, cols);
                if state.selecting {
                    if let Some(selection) = &mut state.selection {
                        selection.end = point;
                    }
                } else if state.last_mouse != Some(point)
                    && let Some(bytes) = mouse::encode(
                        mouse_mode,
                        mouse_encoding,
                        mouse::Action::Motion(state.mouse_down),
                        point.0,
                        point.1,
                        modifiers,
                    )
                {
                    terminal.send(bytes);
                }
                state.last_mouse = Some(point);
            }
            Event::MouseWheel {
                unit,
                delta,
                modifiers: m,
                ..
            } if response.hovered() && delta.y != 0.0 => {
                let lines = match unit {
                    egui::MouseWheelUnit::Line => delta.y.abs(),
                    egui::MouseWheelUnit::Page => f32::from(rows),
                    egui::MouseWheelUnit::Point => delta.y.abs() / cell.y,
                };
                let steps = lines.ceil().clamp(1.0, 50.0) as usize;
                if mouse_mode != vt100::MouseProtocolMode::None && !m.shift {
                    let pos = ui.input(|i| i.pointer.hover_pos()).unwrap_or(rect.min);
                    let point = position(pos, rect, cell, rows, cols);
                    for _ in 0..steps {
                        if let Some(bytes) = mouse::encode(
                            mouse_mode,
                            mouse_encoding,
                            mouse::Action::Wheel(delta.y > 0.0),
                            point.0,
                            point.1,
                            *m,
                        ) {
                            terminal.send(bytes);
                        }
                    }
                } else if !terminal.parser.screen().alternate_screen() {
                    let old = terminal.parser.screen().scrollback();
                    terminal
                        .parser
                        .screen_mut()
                        .set_scrollback(if delta.y > 0.0 {
                            old.saturating_add(steps)
                        } else {
                            old.saturating_sub(steps)
                        });
                    state.selection = None;
                }
            }
            Event::WindowFocused(false) => {
                state.preedit.clear();
                state.composing = false;
                state.mouse_down = None;
                state.selecting = false;
            }
            _ if response.has_focus() => {
                if let Event::Ime(ime) = &event {
                    match ime {
                        ImeEvent::Preedit(text) => {
                            state.preedit = text.clone();
                            state.composing = true;
                            continue;
                        }
                        ImeEvent::Enabled => {
                            state.composing = true;
                            continue;
                        }
                        ImeEvent::Disabled => {
                            state.composing = false;
                            state.preedit.clear();
                            continue;
                        }
                        ImeEvent::Commit(_) => {
                            state.composing = false;
                            state.preedit.clear();
                        }
                    }
                }
                if state.composing && matches!(event, Event::Key { .. } | Event::Text(_)) {
                    continue;
                }
                if matches!(event, Event::Copy)
                    && (modifiers.shift || modifiers.mac_cmd || state.selection.is_some())
                {
                    ctx.copy_text(state.copy_text(terminal.parser.screen()));
                    state.selection = None;
                    continue;
                }
                if let Some(bytes) = encode(
                    event,
                    modifiers,
                    terminal.parser.screen().application_cursor(),
                    terminal.parser.screen().bracketed_paste(),
                ) {
                    terminal.parser.screen_mut().set_scrollback(0);
                    state.selection = None;
                    terminal.send(bytes);
                }
            }
            _ => {}
        }
    }
    if !ui.input(|i| i.pointer.primary_down()) {
        state.selecting = false;
    }
    let screen = terminal.parser.screen();
    let key = CacheKey {
        generation: terminal.generation,
        scrollback: screen.scrollback(),
        rect,
        cell,
        selection: state.selection,
        settings: settings.clone(),
        scale: ctx.pixels_per_point(),
    };
    let synchronized = terminal.parser.callbacks().synchronized;
    if synchronized && state.sync_since.is_none() {
        state.sync_since = Some(Instant::now());
    }
    if !synchronized {
        state.sync_since = None;
    }
    let hold = state
        .sync_since
        .is_some_and(|t| t.elapsed() < Duration::from_millis(200))
        && state.cache_key.is_some();
    if !hold && state.cache_key.as_ref() != Some(&key) {
        state.cache.clear();
        let painter = ui.painter();
        for row in 0..rows {
            for col in 0..cols {
                let Some(c) = screen.cell(row, col) else {
                    continue;
                };
                if c.is_wide_continuation() {
                    continue;
                }
                let pos = rect.min + Vec2::new(f32::from(col) * cell.x, f32::from(row) * cell.y);
                let width = cell.x * if c.is_wide() { 2.0 } else { 1.0 };
                let cell_rect = Rect::from_min_size(pos, Vec2::new(width, cell.y));
                let mut fg = color(c.fgcolor(), rgb(settings.foreground), &settings.palette);
                let mut bg = color(c.bgcolor(), rgb(settings.background), &settings.palette);
                if c.inverse() {
                    std::mem::swap(&mut fg, &mut bg);
                }
                if state.selection.is_some_and(|s| {
                    s.contains(row, col) || c.is_wide() && s.contains(row, col + 1)
                }) {
                    bg = rgb(settings.selection);
                }
                if c.dim() {
                    fg = fg.gamma_multiply(0.6);
                }
                let contents = c.contents();
                let galley = if contents.is_empty() {
                    None
                } else {
                    let style = if c.bold() {
                        egui::FontFamily::Name("bold".into())
                    } else if c.italic() {
                        egui::FontFamily::Name("italic".into())
                    } else {
                        egui::FontFamily::Monospace
                    };
                    Some(painter.layout_no_wrap(
                        contents.nfc().collect(),
                        FontId::new(settings.font_size, style),
                        fg,
                    ))
                };
                let background = if bg != rgb(settings.background) {
                    Some(bg)
                } else {
                    None
                };
                if background.is_some() || galley.is_some() || c.underline() {
                    state.cache.push(CellPaint {
                        rect: cell_rect,
                        background,
                        galley,
                        underline: if c.underline() { Some(fg) } else { None },
                    });
                }
            }
        }
        let (row, col) = screen.cursor_position();
        state.cursor =
            if !screen.hide_cursor() && screen.scrollback() == 0 && row < rows && col < cols {
                Some(Rect::from_min_size(
                    rect.min + Vec2::new(f32::from(col) * cell.x, f32::from(row) * cell.y),
                    cell,
                ))
            } else {
                None
            };
        state.cache_key = Some(key);
    }
    let painter = ui.painter().with_clip_rect(rect);
    for c in &state.cache {
        if let Some(bg) = c.background {
            painter.rect_filled(c.rect, 0.0, bg);
        }
        if let Some(galley) = &c.galley {
            painter.with_clip_rect(c.rect.intersect(rect)).galley(
                c.rect.min,
                galley.clone(),
                Color32::WHITE,
            );
        }
        if let Some(fg) = c.underline {
            painter.line_segment(
                [
                    c.rect.left_bottom() - Vec2::new(0.0, 2.0),
                    c.rect.right_bottom() - Vec2::new(0.0, 2.0),
                ],
                (1.0, fg),
            );
        }
    }
    if let Some(cursor) = state.cursor {
        painter.line_segment(
            [
                cursor.left_bottom() - Vec2::new(0.0, 1.0),
                cursor.right_bottom() - Vec2::new(0.0, 1.0),
            ],
            (2.0, rgb(settings.cursor)),
        );
        if enabled && response.has_focus() {
            ctx.output_mut(|o| {
                o.ime = Some(egui::output::IMEOutput {
                    rect,
                    cursor_rect: cursor,
                })
            });
        }
        if !state.preedit.is_empty() {
            let galley =
                painter.layout_no_wrap(state.preedit.clone(), font, rgb(settings.foreground));
            let area = Rect::from_min_size(cursor.min, galley.size());
            painter.rect_filled(area, 0.0, rgb(settings.selection));
            painter.galley(cursor.min, galley, Color32::WHITE);
        }
    }
}

fn color(c: vt100::Color, default: Color32, palette: &[[u8; 3]; 16]) -> Color32 {
    match c {
        vt100::Color::Default => default,
        vt100::Color::Rgb(r, g, b) => Color32::from_rgb(r, g, b),
        vt100::Color::Idx(i) => {
            let [r, g, b] = if i < 16 {
                palette[i as usize]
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
    fn backwards_selection_includes_full_wide_character() {
        let mut parser = vt100::Parser::new(4, 20, 0);
        parser.process("a界e\u{301}X".as_bytes());
        let selection = Selection {
            start: (0, 3),
            end: (0, 2),
        };
        assert_eq!(selection.text(parser.screen()), "界e\u{301}");
    }

    #[test]
    fn egui_text_and_enter_reach_a_real_shell() {
        use portable_pty::CommandBuilder;
        #[cfg(windows)]
        let command = CommandBuilder::new("cmd.exe");
        #[cfg(not(windows))]
        let command = CommandBuilder::new("/bin/sh");
        let mut terminal = Terminal::spawn(command, || {}).unwrap();
        let ctx = egui::Context::default();
        ctx.set_fonts(crate::fonts::basic_definitions());
        let settings = Settings::default();
        let mut state = State::default();
        let frame = |events, terminal: &mut Terminal, state: &mut State| {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(640.0, 400.0))),
                focused: true,
                events,
                ..Default::default()
            };
            let _ = ctx.run(raw, |ctx| {
                egui::CentralPanel::default()
                    .show(ctx, |ui| show(ui, terminal, false, &settings, true, state));
            });
        };
        frame(Vec::new(), &mut terminal, &mut state);
        let focused = ctx.memory(|m| m.focused());
        assert!(focused.is_some());
        frame(
            vec![
                Event::Text("echo EGUI_INPUT_OK".into()),
                Event::Key {
                    key: egui::Key::Enter,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            &mut terminal,
            &mut state,
        );
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            terminal.poll();
            if terminal
                .parser
                .screen()
                .contents()
                .lines()
                .any(|s| s.trim() == "EGUI_INPUT_OK")
            {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "egui input did not execute: {}",
                terminal.parser.screen().contents()
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        frame(
            vec![Event::Key {
                key: egui::Key::Tab,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
            &mut terminal,
            &mut state,
        );
        assert_eq!(
            ctx.memory(|m| m.focused()),
            focused,
            "Tab must reach the shell instead of navigating UI focus"
        );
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
