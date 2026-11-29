//! Plain text with terminal-cell coordinates, shared by search and selection.
use unicode_normalization::UnicodeNormalization as _;
pub type Point = (usize, u16);

pub struct Line {
    pub text: String,
    pub cells: Vec<Point>,
    first_row: usize,
    last_row: usize,
}
pub struct Document {
    pub lines: Vec<Line>,
}

impl Document {
    pub fn capture(screen: &vt100::Screen) -> Self {
        let mut screen = screen.clone();
        let history = screen.history_rows();
        let (rows, cols) = screen.size();
        let mut lines = Vec::new();
        let mut line = Line {
            text: String::new(),
            cells: Vec::new(),
            first_row: 0,
            last_row: 0,
        };
        for absolute in 0..history + usize::from(rows) {
            screen.set_scrollback(history.saturating_sub(absolute));
            let row = absolute.saturating_sub(history) as u16;
            line.last_row = absolute;
            let mut end = 0;
            for col in 0..cols {
                if screen
                    .cell(row, col)
                    .is_some_and(|c| c.has_contents() || c.is_wide_continuation())
                {
                    end = col + 1;
                }
            }
            if screen.row_wrapped(row) {
                end = cols;
            }
            for col in 0..end {
                let Some(cell) = screen.cell(row, col) else {
                    continue;
                };
                if cell.is_wide_continuation() {
                    continue;
                }
                let text = if cell.contents().is_empty() {
                    " "
                } else {
                    cell.contents()
                };
                line.text.push_str(text);
                line.cells
                    .extend(std::iter::repeat_n((absolute, col), text.len()));
            }
            if !screen.row_wrapped(row) {
                lines.push(line);
                line = Line {
                    text: String::new(),
                    cells: Vec::new(),
                    first_row: absolute + 1,
                    last_row: absolute + 1,
                };
            }
        }
        if !line.text.is_empty() {
            lines.push(line);
        }
        Self { lines }
    }

    pub fn selected(&self, start: Point, end: Point) -> String {
        let (start, end) = if start <= end {
            (start, end)
        } else {
            (end, start)
        };
        let mut result = Vec::new();
        for line in &self.lines {
            let mut text = String::new();
            for (byte, ch) in line.text.char_indices() {
                let point = line.cells[byte];
                if point >= start && point <= end {
                    text.push(ch);
                }
            }
            if line.last_row >= start.0 && line.first_row <= end.0 {
                result.push(text);
            }
        }
        result.join("\n")
    }

    pub fn matches(&self, query: &str, case_sensitive: bool) -> Vec<(Point, Point)> {
        if query.is_empty() {
            return Vec::new();
        }
        let normalized: String = query.nfc().collect();
        let query = if case_sensitive {
            normalized
        } else {
            normalized.to_lowercase()
        };
        let mut result = Vec::new();
        for line in &self.lines {
            let mut text = String::new();
            let mut cells = Vec::new();
            let mut byte = 0;
            while byte < line.text.len() {
                let point = line.cells[byte];
                let mut end = byte + 1;
                while end < line.text.len() && line.cells[end] == point {
                    end += 1;
                }
                let normalized: String = line.text[byte..end].nfc().collect();
                let part = if case_sensitive {
                    normalized
                } else {
                    normalized.to_lowercase()
                };
                cells.extend(std::iter::repeat_n(point, part.len()));
                text.push_str(&part);
                byte = end;
            }
            for (byte, matched) in text.match_indices(&query) {
                result.push((cells[byte], cells[byte + matched.len() - 1]));
                if result.len() >= 10_000 {
                    return result;
                }
            }
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn selection_preserves_empty_lines_and_trailing_selection_boundaries() {
        let mut parser = vt100::Parser::new(5, 10, 10);
        parser.process(b"uno\r\n\r\ndos");
        let doc = Document::capture(parser.screen());
        assert_eq!(doc.selected((0, 0), (2, 2)), "uno\n\ndos");
        assert_eq!(doc.selected((2, 2), (0, 0)), "uno\n\ndos");
    }
    #[test]
    fn search_normalizes_accents_but_copy_preserves_original_codepoints() {
        let mut parser = vt100::Parser::new(2, 20, 0);
        parser.process("Cafe\u{301}".as_bytes());
        let doc = Document::capture(parser.screen());
        let found = doc.matches("CAFÉ", false);
        assert_eq!(found.len(), 1);
        assert_eq!(doc.selected(found[0].0, found[0].1), "Cafe\u{301}");
    }
    #[test]
    fn search_and_copy_across_soft_wraps_and_scrollback_keep_unicode() {
        let mut parser = vt100::Parser::new(2, 8, 20);
        parser.process("ab界cdefgh\r\nuno\r\ndos\r\nfin".as_bytes());
        let doc = Document::capture(parser.screen());
        let matches = doc.matches("界cdefgh", true);
        assert_eq!(matches.len(), 1);
        assert_eq!(doc.selected(matches[0].0, matches[0].1), "界cdefgh");
        assert!(parser.screen().history_rows() > 0);
        assert_eq!(doc.matches("FIN", false).len(), 1);
        assert!(doc.matches("FIN", true).is_empty());
    }
}
