//! Glyphs of each distinct cell text, kept across frames. Shaping and painting
//! every cell as its own gpui line gives each glyph a layer, which takes tens of
//! milliseconds on a full window.
use anyhow::Result;
use gpui::{
    Font, FontId, FontStyle, FontWeight, GlyphId, Hsla, Pixels, TextRun, Window, point, px,
};
use std::collections::HashMap;

/// Far above what one screen shows; only bounds a long session's memory.
const MAX_TEXTS: usize = 8192;

struct Glyph {
    font: FontId,
    id: GlyphId,
    x: Pixels,
    emoji: bool,
}

struct Shaped {
    glyphs: Vec<Glyph>,
    ascent: Pixels,
    descent: Pixels,
}

#[derive(Default)]
pub(crate) struct GlyphCache {
    font: Option<(Font, f32)>,
    /// By style: bold is 1, italic is 2.
    texts: [HashMap<String, Shaped>; 4],
}

impl GlyphCache {
    /// Drops the glyphs of another font or size.
    pub fn use_font(&mut self, font: &Font, size: f32) {
        if self
            .font
            .as_ref()
            .is_none_or(|(old, old_size)| old != font || *old_size != size)
        {
            *self = Self {
                font: Some((font.clone(), size)),
                ..Self::default()
            };
        }
    }

    /// Paints a cell's text in the current layer. Call `use_font` first.
    pub fn paint(
        &mut self,
        cell: &shellfox_ghostty_vt::Cell,
        origin: gpui::Point<Pixels>,
        line_height: f32,
        color: Hsla,
        window: &mut Window,
    ) -> Result<()> {
        let Some((font, size)) = &self.font else {
            return Ok(());
        };
        let texts = &mut self.texts[usize::from(cell.bold) + 2 * usize::from(cell.italic)];
        if !texts.contains_key(&cell.text) {
            if texts.len() >= MAX_TEXTS {
                texts.clear();
            }
            let mut font = font.clone();
            if cell.bold {
                font.weight = FontWeight::BOLD;
            }
            if cell.italic {
                font.style = FontStyle::Italic;
            }
            texts.insert(cell.text.clone(), shape(&cell.text, font, *size, window));
        }
        let shaped = &texts[&cell.text];
        let baseline = (px(line_height) - shaped.ascent - shaped.descent) / 2. + shaped.ascent;
        for glyph in &shaped.glyphs {
            let origin = origin + point(glyph.x, baseline);
            if glyph.emoji {
                window.paint_emoji(origin, glyph.font, glyph.id, px(*size))?;
            } else {
                window.paint_glyph(origin, glyph.font, glyph.id, px(*size), color)?;
            }
        }
        Ok(())
    }
}

fn shape(text: &str, font: Font, size: f32, window: &Window) -> Shaped {
    let run = TextRun {
        len: text.len(),
        font,
        color: Hsla::default(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let line = window
        .text_system()
        .shape_line(text.to_owned().into(), px(size), &[run], None);
    Shaped {
        glyphs: line
            .runs
            .iter()
            .flat_map(|run| {
                run.glyphs.iter().map(|glyph| Glyph {
                    font: run.font_id,
                    id: glyph.id,
                    x: glyph.position.x,
                    emoji: glyph.is_emoji,
                })
            })
            .collect(),
        ascent: line.ascent,
        descent: line.descent,
    }
}
