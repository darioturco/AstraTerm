use crate::{input::encode, terminal::Terminal};
use eframe::egui::{self, Color32, Event, FontId, Pos2, Rect, Sense, Vec2};

pub fn show(
    ui: &mut egui::Ui,
    terminal: &mut Terminal,
    force_focus: bool,
    settings: &crate::config::Settings,
    enabled: bool,
) {
    let ctx = ui.ctx().clone();
    let font = FontId::monospace(settings.font_size);
    let cell = Vec2::new(
        ui.fonts_mut(|f| f.glyph_width(&font, 'M')),
        (settings.font_size * 1.3).ceil(),
    );
    let (rect, response) = ui.allocate_exact_size(ui.available_size(), Sense::click());
    if enabled
        && (force_focus
            || response.clicked()
            || !ctx.memory(|m| m.has_focus(response.id)) && ctx.memory(|m| m.focused().is_none()))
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
    if enabled && response.has_focus() {
        for event in ui.input(|i| i.events.clone()) {
            if matches!(event, Event::Copy)
                && ui.input(|i| i.modifiers.shift || i.modifiers.mac_cmd)
            {
                ctx.copy_text(terminal.parser.screen().contents());
                continue;
            }
            let screen = terminal.parser.screen();
            if let Some(bytes) = encode(
                event,
                ui.input(|i| i.modifiers),
                screen.application_cursor(),
                screen.bracketed_paste(),
            ) {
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
            let mut fg = color(
                c.fgcolor(),
                Color32::from_rgb(
                    settings.foreground[0],
                    settings.foreground[1],
                    settings.foreground[2],
                ),
                &settings.palette,
            );
            let mut bg = color(
                c.bgcolor(),
                Color32::from_rgb(
                    settings.background[0],
                    settings.background[1],
                    settings.background[2],
                ),
                &settings.palette,
            );
            if c.inverse() {
                std::mem::swap(&mut fg, &mut bg);
            }
            painter.rect_filled(Rect::from_min_size(pos, Vec2::new(width, cell.y)), 0.0, bg);
            // Each glyph is anchored to its cell; proportional fallback must not shift later columns.
            let style = if c.bold() {
                egui::FontFamily::Name("bold".into())
            } else if c.italic() {
                egui::FontFamily::Name("italic".into())
            } else {
                egui::FontFamily::Monospace
            };
            if c.dim() {
                fg = fg.gamma_multiply(0.6);
            }
            painter
                .with_clip_rect(Rect::from_min_size(pos, Vec2::new(width, cell.y)).intersect(rect))
                .text(
                    pos,
                    egui::Align2::LEFT_TOP,
                    c.contents(),
                    FontId::new(settings.font_size, style),
                    fg,
                );
            if c.underline() {
                painter.line_segment(
                    [
                        pos + Vec2::new(0.0, cell.y - 2.0),
                        pos + Vec2::new(width, cell.y - 2.0),
                    ],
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
                Pos2::new(pos.x, pos.y + cell.y - 1.0),
                Pos2::new(pos.x + cell.x, pos.y + cell.y - 1.0),
            ],
            (
                2.0,
                Color32::from_rgb(settings.cursor[0], settings.cursor[1], settings.cursor[2]),
            ),
        );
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
