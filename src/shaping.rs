//! Glyph shaping and bounded raster cache for emoji cells, including COLR v0.
use ab_glyph::{Font, FontArc, Glyph, GlyphId, point};
use eframe::egui::{self, ColorImage, TextureHandle};
use std::{collections::HashMap, path::PathBuf};
use ttf_parser::{RgbaColor, colr};

struct Face {
    bytes: Vec<u8>,
    outline: FontArc,
}
type Texture = (TextureHandle, bool);
#[derive(Default)]
pub struct Shaper {
    paths: Option<Vec<PathBuf>>,
    faces: Vec<Face>,
    cache: HashMap<(String, usize, usize), Option<Texture>>,
}
impl Shaper {
    pub fn texture(
        &mut self,
        ctx: &egui::Context,
        text: &str,
        size: [usize; 2],
        settings: &crate::config::Settings,
    ) -> Option<Texture> {
        if !text.chars().any(|ch| matches!(ch, '\u{200d}' | '\u{fe0f}' | '\u{20e3}' | '\u{2600}'..='\u{27bf}' | '\u{1f000}'..='\u{1faff}')) { return None; }
        let paths = crate::fonts::shaping_paths(settings);
        if self.paths.as_ref() != Some(&paths) {
            self.faces = paths
                .iter()
                .filter_map(|path| {
                    let bytes = crate::config::read_limited(path, 64 * 1024 * 1024).ok()?;
                    let outline = FontArc::try_from_vec(bytes.clone()).ok()?;
                    Some(Face { bytes, outline })
                })
                .collect();
            self.cache.clear();
            self.paths = Some(paths);
        }
        let key = (text.to_owned(), size[0], size[1]);
        if !self.cache.contains_key(&key) {
            if self.cache.len() >= 256 {
                self.cache.clear();
            }
            let image = self
                .faces
                .iter()
                .filter_map(|face| raster(face, text, size))
                .min_by_key(|(count, _, _)| *count);
            let texture = image.map(|(_, image, color)| {
                (
                    ctx.load_texture("terminal-grapheme", image, egui::TextureOptions::LINEAR),
                    color,
                )
            });
            self.cache.insert(key.clone(), texture);
        }
        self.cache.get(&key).cloned().flatten()
    }
}

#[derive(Default)]
struct Layers {
    current: Option<ttf_parser::GlyphId>,
    items: Vec<(ttf_parser::GlyphId, RgbaColor)>,
}
impl<'a> colr::Painter<'a> for Layers {
    fn outline_glyph(&mut self, id: ttf_parser::GlyphId) {
        self.current = Some(id);
    }
    fn paint(&mut self, paint: colr::Paint<'a>) {
        if let (Some(id), colr::Paint::Solid(color)) = (self.current, paint) {
            self.items.push((id, color));
        }
    }
    // Only COLR v0 is sent to this painter: no transforms, clips or composites.
    fn push_clip(&mut self) {}
    fn push_clip_box(&mut self, _: colr::ClipBox) {}
    fn pop_clip(&mut self) {}
    fn push_layer(&mut self, _: colr::CompositeMode) {}
    fn pop_layer(&mut self) {}
    fn push_transform(&mut self, _: ttf_parser::Transform) {}
    fn pop_transform(&mut self) {}
}

fn raster(face: &Face, text: &str, size: [usize; 2]) -> Option<(usize, ColorImage, bool)> {
    let font = rustybuzz::Face::from_slice(&face.bytes, 0)?;
    let table = ttf_parser::Face::parse(&face.bytes, 0).ok()?;
    let colr_v0 = table
        .raw_face()
        .table(ttf_parser::Tag::from_bytes(b"COLR"))
        .is_some_and(|bytes| bytes.starts_with(&[0, 0]));
    let mut buffer = rustybuzz::UnicodeBuffer::new();
    buffer.push_str(text);
    buffer.guess_segment_properties();
    let shaped = rustybuzz::shape(&font, &[], buffer);
    if shaped.glyph_infos().iter().any(|info| info.glyph_id == 0) {
        return None;
    }
    let advance: f32 = shaped
        .glyph_positions()
        .iter()
        .map(|pos| pos.x_advance as f32)
        .sum();
    let factor = ((size[0] as f32 - 2.0) / advance.max(1.0))
        .min((size[1] as f32 - 2.0) / font.units_per_em() as f32);
    let scale = factor * face.outline.height_unscaled();
    let mut pen = 0.0;
    let mut outlines = Vec::new();
    let mut colored = false;
    for (info, pos) in shaped.glyph_infos().iter().zip(shaped.glyph_positions()) {
        let position = point(
            (pen + pos.x_offset as f32) * factor,
            -(pos.y_offset as f32) * factor,
        );
        pen += pos.x_advance as f32;
        let mut layers = Layers::default();
        if colr_v0 {
            table.paint_color_glyph(
                ttf_parser::GlyphId(info.glyph_id as u16),
                0,
                RgbaColor::new(255, 255, 255, 255),
                &mut layers,
            );
        }
        if layers.items.is_empty() {
            layers.items.push((
                ttf_parser::GlyphId(info.glyph_id as u16),
                RgbaColor::new(255, 255, 255, 255),
            ));
        } else {
            colored = true;
        }
        for (id, color) in layers.items {
            let glyph = Glyph {
                id: GlyphId(id.0),
                scale: scale.into(),
                position,
            };
            if let Some(outline) = face.outline.outline_glyph(glyph) {
                outlines.push((outline, color));
            }
        }
    }
    if outlines.is_empty() {
        return None;
    }
    let min_x = outlines
        .iter()
        .map(|(g, _)| g.px_bounds().min.x)
        .fold(f32::INFINITY, f32::min);
    let max_x = outlines
        .iter()
        .map(|(g, _)| g.px_bounds().max.x)
        .fold(f32::NEG_INFINITY, f32::max);
    let min_y = outlines
        .iter()
        .map(|(g, _)| g.px_bounds().min.y)
        .fold(f32::INFINITY, f32::min);
    let max_y = outlines
        .iter()
        .map(|(g, _)| g.px_bounds().max.y)
        .fold(f32::NEG_INFINITY, f32::max);
    let tx = ((size[0] as f32 - (max_x - min_x)) / 2.0 - min_x).round() as i32;
    let ty = ((size[1] as f32 - (max_y - min_y)) / 2.0 - min_y).round() as i32;
    let mut rgba = vec![0u8; size[0] * size[1] * 4];
    for (glyph, color) in outlines {
        let bounds = glyph.px_bounds();
        glyph.draw(|x, y, coverage| {
            let x = x as i32 + bounds.min.x as i32 + tx;
            let y = y as i32 + bounds.min.y as i32 + ty;
            if x >= 0 && y >= 0 && (x as usize) < size[0] && (y as usize) < size[1] {
                let index = (y as usize * size[0] + x as usize) * 4;
                let alpha = coverage * f32::from(color.alpha) / 255.0;
                let old = f32::from(rgba[index + 3]) / 255.0;
                let combined = alpha + old * (1.0 - alpha);
                if combined > 0.0 {
                    for (channel, value) in
                        [color.red, color.green, color.blue].into_iter().enumerate()
                    {
                        rgba[index + channel] = ((f32::from(value) * alpha
                            + f32::from(rgba[index + channel]) * old * (1.0 - alpha))
                            / combined)
                            .round() as u8;
                    }
                    rgba[index + 3] = (combined * 255.0).round() as u8;
                }
            }
        });
    }
    Some((
        shaped.glyph_infos().len(),
        ColorImage::from_rgba_unmultiplied(size, &rgba),
        colored,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn installed_emoji_font_shapes_a_compact_colored_family() {
        let path = std::path::Path::new("C:/Windows/Fonts/seguiemj.ttf");
        if !path.exists() {
            return;
        }
        let bytes = std::fs::read(path).unwrap();
        let face = Face {
            outline: FontArc::try_from_vec(bytes.clone()).unwrap(),
            bytes,
        };
        let (count, image, colored) = raster(&face, "👨‍👩‍👧‍👦", [48, 32]).expect("family glyph run");
        assert!(count <= 4);
        assert!(colored);
        assert!(image.pixels.iter().any(|p| p.a() > 0 && p.r() != p.b()));
        assert!(image.pixels.iter().any(|p| p.a() == 0));
        if let Ok(path) = std::env::var("ASTRATERM_SHAPING_PREVIEW") {
            use eframe::icon_data::IconDataExt as _;
            let icon = egui::IconData {
                rgba: image
                    .pixels
                    .iter()
                    .flat_map(|p| p.to_srgba_unmultiplied())
                    .collect(),
                width: 48,
                height: 32,
            };
            std::fs::write(path, icon.to_png_bytes().unwrap()).unwrap();
        }
    }
}
