//! Block elements occupy the cell, independent of font ascent and line spacing.
use eframe::egui::{Color32, Rect, pos2};

pub fn blocks(text: &str, cell: Rect, foreground: Color32) -> Option<Vec<(Rect, Color32)>> {
    let mut chars = text.chars();
    let ch = chars.next()?;
    if chars.next().is_some() {
        return None;
    }
    let mut regions = Vec::with_capacity(4);
    let mut add = |left: f32, top: f32, right: f32, bottom: f32, color| {
        regions.push((
            Rect::from_min_max(
                pos2(
                    cell.left() + cell.width() * left,
                    cell.top() + cell.height() * top,
                ),
                pos2(
                    cell.left() + cell.width() * right,
                    cell.top() + cell.height() * bottom,
                ),
            ),
            color,
        ));
    };
    match ch {
        '\u{2580}' => add(0.0, 0.0, 1.0, 0.5, foreground),
        '\u{2581}'..='\u{2588}' => {
            let height = (ch as u32 - 0x2580) as f32 / 8.0;
            add(0.0, 1.0 - height, 1.0, 1.0, foreground);
        }
        '\u{2589}'..='\u{258f}' => {
            let width = (0x2590 - ch as u32) as f32 / 8.0;
            add(0.0, 0.0, width, 1.0, foreground);
        }
        '\u{2590}' => add(0.5, 0.0, 1.0, 1.0, foreground),
        '\u{2591}'..='\u{2593}' => {
            let coverage = (ch as u32 - 0x2590) as f32 / 4.0;
            add(0.0, 0.0, 1.0, 1.0, foreground.gamma_multiply(coverage));
        }
        '\u{2594}' => add(0.0, 0.0, 1.0, 0.125, foreground),
        '\u{2595}' => add(0.875, 0.0, 1.0, 1.0, foreground),
        '\u{2596}'..='\u{259f}' => {
            // Bits: upper left, upper right, lower left, lower right.
            let mask = [4, 8, 1, 13, 9, 7, 11, 2, 6, 14][ch as usize - 0x2596];
            for quadrant in 0..4 {
                if mask & (1 << quadrant) != 0 {
                    let left = (quadrant % 2) as f32 / 2.0;
                    let top = (quadrant / 2) as f32 / 2.0;
                    add(left, top, left + 0.5, top + 0.5, foreground);
                }
            }
        }
        _ => return None,
    }
    Some(regions)
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::vec2;

    #[test]
    fn mascot_blocks_join_at_cell_edges_and_preserve_cutouts() {
        let cell = Rect::from_min_size(pos2(7.5, 12.0), vec2(9.5, 21.0));
        let full = blocks("█", cell, Color32::RED).unwrap();
        assert_eq!(full, vec![(cell, Color32::RED)]);
        let next = cell.translate(vec2(0.0, cell.height()));
        assert_eq!(
            full[0].0.bottom(),
            blocks("█", next, Color32::RED).unwrap()[0].0.top()
        );
        let corner = blocks("▛", cell, Color32::RED).unwrap();
        assert_eq!(corner.len(), 3);
        assert!(
            !corner
                .iter()
                .any(|(r, _)| r.center().x > cell.center().x && r.center().y > cell.center().y)
        );
        for code in 0x2580..=0x259f {
            let glyph = char::from_u32(code).unwrap().to_string();
            for (r, _) in blocks(&glyph, cell, Color32::RED).unwrap() {
                assert!(cell.contains_rect(r));
                assert!(r.is_positive());
            }
        }
        assert!(blocks("A", cell, Color32::RED).is_none());
        assert!(blocks("█́", cell, Color32::RED).is_none());
    }
}
