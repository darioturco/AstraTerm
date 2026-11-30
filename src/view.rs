use crate::transcript::{Document, Point};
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
    start: Point,
    end: Point,
}
impl Selection {
    fn bounds(self) -> (Point, Point) {
        if self.start <= self.end {
            (self.start, self.end)
        } else {
            (self.end, self.start)
        }
    }
    fn contains(self, row: usize, col: u16) -> bool {
        let (a, b) = self.bounds();
        (row, col) >= a && (row, col) <= b
    }
    fn text(self, screen: &vt100::Screen) -> String {
        let normalize = |point: Point| {
            let mut copy = screen.clone();
            let history = copy.history_rows();
            copy.set_scrollback(history.saturating_sub(point.0));
            let row = point.0.saturating_sub(history) as u16;
            (
                point.0,
                point.1.saturating_sub(u16::from(
                    copy.cell(row, point.1)
                        .is_some_and(|c| c.is_wide_continuation()),
                )),
            )
        };
        Document::capture(screen).selected(normalize(self.start), normalize(self.end))
    }
}
struct CellPaint {
    rect: Rect,
    background: Option<Color32>,
    blocks: Option<Vec<(Rect, Color32)>>,
    galley: Option<Arc<egui::Galley>>,
    underline: Option<Color32>,
    texture: Option<(egui::TextureHandle, Color32)>,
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
    search_revision: u64,
    font_revision: u64,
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
    search: Search,
    word_selection: bool,
    scroll_tick: Option<Instant>,
    shaper: crate::shaping::Shaper,
}
impl State {
    fn copy_text(&self, screen: &vt100::Screen) -> Option<String> {
        self.selection
            .map(|selection| selection.text(screen))
            .filter(|text| !text.is_empty())
    }
}
#[derive(Default)]
struct Search {
    open: bool,
    focus: bool,
    query: String,
    sensitive: bool,
    matches: Vec<Selection>,
    active: usize,
    generation: Option<u64>,
    refreshed: Option<Instant>,
    revision: u64,
}
impl State {
    pub fn open_search(&mut self) {
        self.search.open = true;
        self.search.focus = true;
    }
    pub fn toggle_search(&mut self) -> bool {
        self.search.open = !self.search.open;
        self.search.focus = self.search.open;
        self.search.revision += 1;
        self.search.open
    }
    fn select_all(&mut self, screen: &vt100::Screen) {
        self.selection = Some(Selection {
            start: (0, 0),
            end: (
                screen.history_rows() + usize::from(screen.size().0) - 1,
                screen.size().1 - 1,
            ),
        });
    }
    fn search_bar(&mut self, ui: &mut egui::Ui, terminal: &mut Terminal) -> bool {
        if !self.search.open {
            return false;
        }
        let mut changed = false;
        let mut navigate = None;
        let mut close = false;
        ui.horizontal_wrapped(|ui| {
            ui.label("Buscar en la terminal");
            let response = ui.add(
                egui::TextEdit::singleline(&mut self.search.query)
                    .id_salt("terminal_search")
                    .hint_text("Texto…")
                    .desired_width(180.0),
            );
            if std::mem::take(&mut self.search.focus) {
                response.request_focus();
            }
            changed |= response.changed();
            changed |= ui
                .toggle_value(&mut self.search.sensitive, "Aa")
                .on_hover_text("Distinguir mayúsculas")
                .changed();
            if ui
                .button("Anterior")
                .on_hover_text("Shift+Enter / Shift+F3")
                .clicked()
            {
                navigate = Some(false);
            }
            if ui.button("Siguiente").on_hover_text("Enter / F3").clicked() {
                navigate = Some(true);
            }
            ui.label(format!(
                "{} / {}{}",
                if self.search.matches.is_empty() {
                    0
                } else {
                    self.search.active + 1
                },
                self.search.matches.len(),
                if self.search.matches.len() == 10_000 {
                    "+"
                } else {
                    ""
                }
            ));
            close |= ui
                .small_button("×")
                .on_hover_text("Cerrar búsqueda (Escape)")
                .clicked();
            if response.has_focus() || response.lost_focus() {
                ui.input_mut(|i| {
                    if i.consume_key(egui::Modifiers::NONE, egui::Key::Enter) {
                        navigate = Some(true);
                    }
                    if i.consume_key(egui::Modifiers::SHIFT, egui::Key::Enter) {
                        navigate = Some(false);
                    }
                    close |= i.consume_key(egui::Modifiers::NONE, egui::Key::Escape);
                });
            }
        });
        ui.input_mut(|i| {
            if i.consume_key(egui::Modifiers::NONE, egui::Key::F3) {
                navigate = Some(true);
            }
            if i.consume_key(egui::Modifiers::SHIFT, egui::Key::F3) {
                navigate = Some(false);
            }
        });
        let new_output = self.search.generation != Some(terminal.generation)
            && self
                .search
                .refreshed
                .is_none_or(|t| t.elapsed() > Duration::from_millis(350));
        if changed || new_output {
            let previous = self.search.matches.get(self.search.active).copied();
            let document = Document::capture(terminal.parser.screen());
            self.search.matches = document
                .matches(&self.search.query, self.search.sensitive)
                .into_iter()
                .map(|(start, end)| Selection { start, end })
                .collect();
            self.search.active = previous
                .and_then(|m| self.search.matches.iter().position(|s| *s == m))
                .unwrap_or(0);
            self.search.generation = Some(terminal.generation);
            self.search.refreshed = Some(Instant::now());
            self.search.revision = self.search.revision.wrapping_add(1);
        }
        if changed || navigate.is_some() {
            let count = self.search.matches.len();
            if let Some(next) = navigate
                && count > 0
            {
                self.search.active = if next {
                    (self.search.active + 1) % count
                } else {
                    (self.search.active + count - 1) % count
                };
            }
            if let Some(found) = self.search.matches.get(self.search.active) {
                let history = terminal.parser.screen().history_rows();
                terminal
                    .parser
                    .screen_mut()
                    .set_scrollback(history.saturating_sub(found.start.0));
            }
            self.search.revision = self.search.revision.wrapping_add(1);
        }
        if close {
            self.search.open = false;
            self.search.revision = self.search.revision.wrapping_add(1);
        }
        close
    }
}

fn word_at(screen: &vt100::Screen, point: (u16, u16)) -> Selection {
    let classify = |col| {
        let col = if screen
            .cell(point.0, col)
            .is_some_and(|c| c.is_wide_continuation())
        {
            col.saturating_sub(1)
        } else {
            col
        };
        screen
            .cell(point.0, col)
            .and_then(|c| c.contents().chars().next())
            .map_or(0, |ch| {
                if ch.is_whitespace() {
                    0
                } else if ch.is_alphanumeric() || ch == '_' {
                    1
                } else {
                    2
                }
            })
    };
    let mut col = point.1;
    if screen
        .cell(point.0, col)
        .is_some_and(|c| c.is_wide_continuation())
    {
        col = col.saturating_sub(1);
    }
    let class = classify(col);
    let mut start = col;
    let mut end = col;
    while start > 0 && classify(start - 1) == class {
        start -= 1;
    }
    while end + 1 < screen.size().1
        && (classify(end + 1) == class
            || screen
                .cell(point.0, end + 1)
                .is_some_and(|c| c.is_wide_continuation()))
    {
        end += 1;
    }
    let row = screen.history_rows() - screen.scrollback() + usize::from(point.0);
    Selection {
        start: (row, start),
        end: (row, end),
    }
}

fn link_at(screen: &vt100::Screen, point: (u16, u16)) -> Option<String> {
    let space = |col| {
        screen.cell(point.0, col).is_none_or(|cell| {
            !cell.is_wide_continuation() && cell.contents().chars().all(char::is_whitespace)
        })
    };
    if space(point.1) {
        return None;
    }
    let mut start = point.1;
    let mut end = point.1;
    while start > 0 && !space(start - 1) {
        start -= 1;
    }
    while end + 1 < screen.size().1 && !space(end + 1) {
        end += 1;
    }
    let mut token = String::new();
    for col in start..=end {
        if let Some(cell) = screen.cell(point.0, col) {
            token.push_str(cell.contents());
        }
    }
    let text = token.trim_matches(|c: char| {
        matches!(
            c,
            '(' | ')' | '[' | ']' | '<' | '>' | '"' | '\'' | ',' | '.' | ';'
        )
    });
    (text.starts_with("https://") || text.starts_with("http://")).then(|| text.to_owned())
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

pub fn dimensions(ui: &mut egui::Ui, settings: &Settings) -> (u16, u16) {
    let font = FontId::monospace(settings.font_size);
    let width = ui.fonts_mut(|fonts| fonts.glyph_width(&font, 'M'));
    let height = (settings.font_size * 1.3).ceil();
    (
        (ui.available_height() / height).floor().clamp(1.0, 200.0) as u16,
        (ui.available_width() / width).floor().clamp(2.0, 400.0) as u16,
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
    let search_closed = if enabled {
        state.search_bar(ui, terminal)
    } else {
        false
    };
    let font = FontId::monospace(settings.font_size);
    let cell = Vec2::new(
        ui.fonts_mut(|f| f.glyph_width(&font, 'M')),
        (settings.font_size * 1.3).ceil(),
    );
    let (_, rect) = ui.allocate_space(ui.available_size());
    let response = ui.interact(
        rect,
        ui.make_persistent_id("terminal_canvas"),
        Sense::click_and_drag(),
    );
    if enabled
        && (force_focus
            || search_closed
            || response.clicked()
            || !state.search.open && ctx.memory(|m| m.focused().is_none()))
    {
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
                // A popup owns its clicks: coordinates inside the canvas alone
                // would let clicking Copy replace the selection behind the menu.
            } if response.contains_pointer() && rect.contains(*pos)
                || !pressed && (state.selecting || state.mouse_down.is_some()) =>
            {
                let point = position(*pos, rect, cell, rows, cols);
                if m.ctrl && link_at(terminal.parser.screen(), point).is_some() {
                    continue;
                }
                let button = match button {
                    PointerButton::Primary => 0,
                    PointerButton::Middle => 1,
                    PointerButton::Secondary => 2,
                    _ => continue,
                };
                let copy_menu = button == 2 && state.selection.is_some();
                if mouse_mode != vt100::MouseProtocolMode::None && !m.shift && !copy_menu {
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
                        let absolute = (
                            terminal.parser.screen().history_rows()
                                - terminal.parser.screen().scrollback()
                                + usize::from(point.0),
                            point.1,
                        );
                        state.selection = Some(Selection {
                            start: absolute,
                            end: absolute,
                        });
                        state.word_selection = false;
                        state.selecting = true;
                    } else {
                        state.selecting = false;
                        if !state.word_selection
                            && state.selection.is_some_and(|s| s.start == s.end)
                        {
                            state.selection = None;
                        }
                    }
                }
            }
            Event::PointerMoved(pos)
                if response.contains_pointer() || state.selecting || state.mouse_down.is_some() =>
            {
                let point = position(*pos, rect, cell, rows, cols);
                if state.selecting {
                    if let Some(selection) = &mut state.selection {
                        selection.end = (
                            terminal.parser.screen().history_rows()
                                - terminal.parser.screen().scrollback()
                                + usize::from(point.0),
                            point.1,
                        );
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
                }
            }
            Event::WindowFocused(false) => {
                state.preedit.clear();
                state.composing = false;
                state.mouse_down = None;
                state.selecting = false;
            }
            _ if response.has_focus() => {
                if let Event::Key {
                    key: egui::Key::PageUp | egui::Key::PageDown,
                    pressed: true,
                    modifiers,
                    ..
                } = &event
                    && !modifiers.ctrl
                    && !modifiers.alt
                    && !modifiers.mac_cmd
                    && !state.composing
                {
                    page_scroll(
                        terminal.parser.screen_mut(),
                        matches!(
                            event,
                            Event::Key {
                                key: egui::Key::PageUp,
                                ..
                            }
                        ),
                    );
                    continue;
                }
                if let Event::Key {
                    key: egui::Key::A,
                    pressed: true,
                    modifiers,
                    ..
                } = &event
                    && modifiers.ctrl
                    && modifiers.shift
                {
                    state.select_all(terminal.parser.screen());
                    continue;
                }
                if let Event::Key {
                    key: egui::Key::Insert,
                    pressed: true,
                    modifiers,
                    ..
                } = &event
                    && modifiers.shift
                {
                    ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste);
                    continue;
                }
                if let Event::Ime(ime) = &event {
                    match ime {
                        ImeEvent::Preedit(text) => {
                            state.preedit = text.clone();
                            state.composing = !text.is_empty();
                            continue;
                        }
                        ImeEvent::Enabled => {
                            state.composing = false;
                            state.preedit.clear();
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
                    if let Some(text) = state.copy_text(terminal.parser.screen()) {
                        ctx.copy_text(text);
                    }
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
                    terminal.send_user(bytes);
                }
            }
            _ => {}
        }
    }
    if enabled
        && (mouse_mode == vt100::MouseProtocolMode::None
            || modifiers.shift
            || state.selection.is_some())
    {
        if response.double_clicked()
            && let Some(pos) = response.interact_pointer_pos()
        {
            let point = position(pos, rect, cell, rows, cols);
            state.selection = Some(word_at(terminal.parser.screen(), point));
            state.word_selection = true;
        }
        if response.triple_clicked()
            && let Some(pos) = response.interact_pointer_pos()
        {
            let point = position(pos, rect, cell, rows, cols);
            let row = terminal.parser.screen().history_rows()
                - terminal.parser.screen().scrollback()
                + usize::from(point.0);
            state.selection = Some(Selection {
                start: (row, 0),
                end: (row, cols - 1),
            });
            state.word_selection = true;
        }
        response.context_menu(|ui| {
            if ui
                .add_enabled(
                    state.selection.is_some(),
                    egui::Button::new("Copiar (Ctrl+Shift+C)"),
                )
                .clicked()
            {
                if let Some(text) = state.copy_text(terminal.parser.screen()) {
                    ctx.copy_text(text);
                }
                ui.close();
            }
            if ui.button("Pegar (Ctrl+Shift+V)").clicked() {
                response.request_focus();
                ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste);
                ui.close();
            }
            if ui.button("Seleccionar todo (Ctrl+Shift+A)").clicked() {
                state.select_all(terminal.parser.screen());
                ui.close();
            }
            if ui.button("Buscar (Ctrl+F)").clicked() {
                state.open_search();
                ui.close();
            }
        });
    }
    if enabled
        && modifiers.ctrl
        && let Some(pos) = ui.input(|i| i.pointer.hover_pos())
        && rect.contains(pos)
        && let Some(link) = link_at(
            terminal.parser.screen(),
            position(pos, rect, cell, rows, cols),
        )
    {
        ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
        if response.clicked() {
            ctx.open_url(egui::OpenUrl::new_tab(link));
        }
    }
    if state.selecting
        && state
            .scroll_tick
            .is_none_or(|t| t.elapsed() > Duration::from_millis(40))
        && let Some(pos) = ui.input(|i| i.pointer.hover_pos())
    {
        let old = terminal.parser.screen().scrollback();
        let offset = if pos.y < rect.top() {
            old.saturating_add(1)
        } else if pos.y > rect.bottom() {
            old.saturating_sub(1)
        } else {
            old
        };
        terminal.parser.screen_mut().set_scrollback(offset);
        let point = position(pos, rect, cell, rows, cols);
        if let Some(selection) = &mut state.selection {
            selection.end = (
                terminal.parser.screen().history_rows() - terminal.parser.screen().scrollback()
                    + usize::from(point.0),
                point.1,
            );
        }
        state.scroll_tick = Some(Instant::now());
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
        search_revision: state.search.revision,
        font_revision: ctx.data(|data| {
            data.get_temp::<u64>(egui::Id::new("font_revision"))
                .unwrap_or(0)
        }),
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
        && state
            .cache_key
            .as_ref()
            .is_some_and(|cached| cached.font_revision == key.font_revision);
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
                    let absolute = screen.history_rows() - screen.scrollback() + usize::from(row);
                    s.contains(absolute, col) || c.is_wide() && s.contains(absolute, col + 1)
                }) {
                    bg = rgb(settings.selection);
                }
                if state.search.open {
                    let absolute = screen.history_rows() - screen.scrollback() + usize::from(row);
                    let point = (absolute, col);
                    let index = state.search.matches.partition_point(|s| s.end < point);
                    if state
                        .search
                        .matches
                        .get(index)
                        .is_some_and(|s| s.contains(absolute, col))
                    {
                        bg = if index == state.search.active {
                            Color32::from_rgb(155, 95, 20)
                        } else {
                            Color32::from_rgb(65, 65, 105)
                        };
                    }
                }
                if c.dim() {
                    fg = fg.gamma_multiply(0.6);
                }
                let contents = c.contents();
                let blocks = crate::cell_graphics::blocks(contents, cell_rect, fg);
                let texture = state.shaper.texture(
                    &ctx,
                    contents,
                    [
                        (width * ctx.pixels_per_point()).ceil().max(2.0) as usize,
                        (cell.y * ctx.pixels_per_point()).ceil().max(2.0) as usize,
                    ],
                    settings,
                );
                let galley = if contents.is_empty() || texture.is_some() || blocks.is_some() {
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
                if background.is_some()
                    || galley.is_some()
                    || texture.is_some()
                    || blocks.is_some()
                    || c.underline()
                {
                    state.cache.push(CellPaint {
                        rect: cell_rect,
                        background,
                        blocks,
                        galley,
                        underline: if c.underline() { Some(fg) } else { None },
                        texture: texture.map(|(texture, colored)| {
                            (texture, if colored { Color32::WHITE } else { fg })
                        }),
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
        if let Some(blocks) = &c.blocks {
            for (region, color) in blocks {
                painter.rect_filled(*region, 0.0, *color);
            }
        }
        if let Some(galley) = &c.galley {
            painter.with_clip_rect(c.rect.intersect(rect)).galley(
                c.rect.min,
                galley.clone(),
                Color32::WHITE,
            );
        }
        if let Some((texture, tint)) = &c.texture {
            painter.image(
                texture.id(),
                c.rect,
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                *tint,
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

fn page_scroll(screen: &mut vt100::Screen, up: bool) {
    let step = ((usize::from(screen.size().0) * 7 + 5) / 10).max(1);
    let old = screen.scrollback();
    screen.set_scrollback(if up {
        old.saturating_add(step)
    } else {
        old.saturating_sub(step)
    });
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
    fn toggling_search_closes_it_and_preserves_query_for_next_open() {
        let mut state = State::default();
        assert!(state.toggle_search());
        state.search.query = "Claude".into();
        assert!(!state.toggle_search());
        assert!(!state.search.focus);
        assert!(state.toggle_search());
        assert!(state.search.focus);
        assert_eq!(state.search.query, "Claude");
    }

    struct CopyHarness {
        ctx: egui::Context,
        terminal: Terminal,
        state: State,
        time: f64,
    }
    impl CopyHarness {
        fn new() -> Self {
            #[cfg(windows)]
            let command = portable_pty::CommandBuilder::new("cmd.exe");
            #[cfg(not(windows))]
            let command = portable_pty::CommandBuilder::new("/bin/sh");
            let ctx = egui::Context::default();
            ctx.set_fonts(crate::fonts::basic_definitions());
            let mut harness = Self {
                ctx,
                terminal: Terminal::spawn(command, || {}).unwrap(),
                state: State::default(),
                time: 0.0,
            };
            harness.frame(vec![], egui::Modifiers::NONE);
            harness
                .terminal
                .parser
                .process(b"\x1b[2J\x1b[Hbefore SELECTED after\r\nSECOND LINE");
            harness.terminal.generation += 1;
            harness.frame(vec![], egui::Modifiers::NONE);
            harness
        }
        fn frame(&mut self, events: Vec<Event>, modifiers: egui::Modifiers) -> egui::FullOutput {
            self.time += 0.5;
            self.ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(640.0, 400.0))),
                    focused: true,
                    time: Some(self.time),
                    modifiers,
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        show(
                            ui,
                            &mut self.terminal,
                            false,
                            &Settings::default(),
                            true,
                            &mut self.state,
                        );
                    });
                },
            )
        }
        fn pointer(&mut self, pos: Pos2, button: PointerButton, pressed: bool) -> egui::FullOutput {
            self.frame(
                vec![
                    Event::PointerMoved(pos),
                    Event::PointerButton {
                        pos,
                        button,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                egui::Modifiers::NONE,
            )
        }
        fn select_word_by_drag(&mut self) {
            let key = self.state.cache_key.as_ref().unwrap();
            let start = key.rect.min + Vec2::new(7.2 * key.cell.x, 0.5 * key.cell.y);
            let end = key.rect.min + Vec2::new(14.8 * key.cell.x, 0.5 * key.cell.y);
            self.pointer(start, PointerButton::Primary, true);
            self.frame(vec![Event::PointerMoved(end)], egui::Modifiers::NONE);
            self.pointer(end, PointerButton::Primary, false);
            assert_eq!(
                self.state
                    .selection
                    .unwrap()
                    .text(self.terminal.parser.screen()),
                "SELECTED"
            );
        }
    }
    fn copied(output: &egui::FullOutput) -> Vec<&str> {
        output
            .platform_output
            .commands
            .iter()
            .filter_map(|command| {
                if let egui::OutputCommand::CopyText(text) = command {
                    Some(text.as_str())
                } else {
                    None
                }
            })
            .collect()
    }

    #[test]
    fn copy_menu_click_preserves_drag_selection_and_copies_only_that_text() {
        let mut harness = CopyHarness::new();
        harness.select_word_by_drag();
        let menu_pos = harness.state.cache_key.as_ref().unwrap().rect.min + Vec2::new(230.0, 80.0);
        harness.pointer(menu_pos, PointerButton::Secondary, true);
        harness.pointer(menu_pos, PointerButton::Secondary, false);
        let output = harness.frame(vec![], egui::Modifiers::NONE);
        let button = output
            .shapes
            .iter()
            .find_map(|shape| {
                if let egui::Shape::Text(text) = &shape.shape
                    && text.galley.job.text.starts_with("Copiar (")
                {
                    Some(text.pos + text.galley.size() * 0.5)
                } else {
                    None
                }
            })
            .expect("Copy context-menu button");
        harness.pointer(button, PointerButton::Primary, true);
        let output = harness.pointer(button, PointerButton::Primary, false);
        assert_eq!(copied(&output), ["SELECTED"]);
        assert_eq!(
            harness
                .state
                .selection
                .unwrap()
                .text(harness.terminal.parser.screen()),
            "SELECTED"
        );
    }

    #[test]
    fn copy_shortcut_without_selection_does_not_copy_the_screen() {
        let mut harness = CopyHarness::new();
        let modifiers = egui::Modifiers {
            ctrl: true,
            command: true,
            shift: true,
            ..Default::default()
        };
        assert!(copied(&harness.frame(vec![Event::Copy], modifiers)).is_empty());
        harness.select_word_by_drag();
        for _ in 0..2 {
            let output = harness.frame(vec![Event::Copy], modifiers);
            assert_eq!(copied(&output), ["SELECTED"]);
        }
    }
    #[test]
    fn word_selection_and_links_use_cells_after_wide_unicode() {
        let mut parser = vt100::Parser::new(3, 80, 10);
        parser.process("uno_dos 日本語 👨‍👩‍👧‍👦 https://example.com/x).".as_bytes());
        assert_eq!(
            word_at(parser.screen(), (0, 11)).text(parser.screen()),
            "日本語"
        );
        assert_eq!(
            link_at(parser.screen(), (0, 22)),
            Some("https://example.com/x".into())
        );
        assert_eq!(link_at(parser.screen(), (0, 3)), None);
    }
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
        state.open_search();
        frame(Vec::new(), &mut terminal, &mut state);
        frame(
            vec![Event::Text("EGUI_INPUT_OK".into())],
            &mut terminal,
            &mut state,
        );
        assert!(!state.search.matches.is_empty());
        frame(
            vec![Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
            &mut terminal,
            &mut state,
        );
        assert!(!state.search.open);
        frame(Vec::new(), &mut terminal, &mut state);
        assert!(
            state.has_focus,
            "Closing search must return focus to the terminal"
        );
        #[cfg(windows)]
        terminal.send(vec![27]);
        #[cfg(not(windows))]
        terminal.send(vec![21]);
        frame(
            vec![
                Event::Ime(ImeEvent::Enabled),
                Event::Ime(ImeEvent::Preedit("NO_PREEDIT".into())),
                Event::Text("NO_PREEDIT".into()),
                Event::Ime(ImeEvent::Commit("echo IME_COMMIT_OK".into())),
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
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            terminal.poll();
            let contents = terminal.parser.screen().contents();
            assert!(!contents.contains("NO_PREEDIT"));
            if contents.lines().any(|line| line.trim() == "IME_COMMIT_OK") {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "IME commit did not reach shell: {contents}"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        for _ in 0..80 {
            terminal.parser.process(b"history fixture\r\n");
        }
        terminal.generation += 1;
        let page = |key| Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        frame(vec![page(egui::Key::PageUp)], &mut terminal, &mut state);
        let expected = (usize::from(terminal.parser.screen().size().0) * 7 + 5) / 10;
        assert_eq!(terminal.parser.screen().scrollback(), expected);
        frame(vec![page(egui::Key::PageDown)], &mut terminal, &mut state);
        assert_eq!(terminal.parser.screen().scrollback(), 0);
    }

    #[test]
    fn page_scroll_moves_seventy_percent_and_clamps_at_history_edges() {
        let mut parser = vt100::Parser::new(20, 80, 100);
        for _ in 0..70 {
            parser.process(b"line\r\n");
        }
        page_scroll(parser.screen_mut(), true);
        assert_eq!(parser.screen().scrollback(), 14);
        page_scroll(parser.screen_mut(), true);
        assert_eq!(parser.screen().scrollback(), 28);
        page_scroll(parser.screen_mut(), false);
        assert_eq!(parser.screen().scrollback(), 14);
        for _ in 0..10 {
            page_scroll(parser.screen_mut(), true);
        }
        assert_eq!(parser.screen().scrollback(), parser.screen().history_rows());
        for _ in 0..10 {
            page_scroll(parser.screen_mut(), false);
        }
        assert_eq!(parser.screen().scrollback(), 0);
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
