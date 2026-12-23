//! Shared paint only. Screen data is real Ghostty state, never a lease/authority DTO.
use super::{GlyphCache, TerminalTheme, color, paints_glyph, resolved_colors, sprites};
use crate::terminal::LocalSelection;
use anyhow::Result;
use gpui::{Bounds, Font, Hsla, Pixels, Window, fill, point, px, rgb, size};
use shellfox_ghostty_vt::{Cell, Rgb, Screen};
use std::ops::Range;

pub(crate) struct CellStyle<'a> {
    pub font: &'a Font,
    pub cell_width: f32,
    pub font_size: f32,
    pub line_height: f32,
    pub theme: TerminalTheme,
    /// Replaces the selection in the screen data.
    pub selection: Option<LocalSelection>,
}
pub(crate) struct CellOverlay<R, C> {
    pub row: R,
    pub color: C,
}

/// Paints the cells over a canvas already filled with the theme background.
///
/// Backgrounds, glyphs and lines each share one layer. A layer costs a lookup
/// among all others, and mixed layers split the frame into many draw calls.
pub(crate) fn paint_cells<R, C>(
    screen: &Screen,
    bounds: Bounds<Pixels>,
    style: CellStyle<'_>,
    mut overlay: CellOverlay<R, C>,
    glyphs: &mut GlyphCache,
    window: &mut Window,
) -> Result<()>
where
    R: FnMut(usize, &mut Window),
    C: FnMut(usize, usize) -> Option<Hsla>,
{
    let cols = usize::from(screen.cols);
    if cols == 0 {
        return Ok(());
    }
    let rows = || screen.cells.chunks_exact(cols).enumerate();
    let origin = |col: usize, row: usize| {
        bounds.origin
            + point(
                px(col as f32 * style.cell_width),
                px(row as f32 * style.line_height),
            )
    };
    // A frame from before a resize can be larger than the canvas.
    let layer = bounds.union(&Bounds::from_corners(
        bounds.origin,
        origin(cols, usize::from(screen.rows)),
    ));

    window.paint_layer(layer, |window| {
        for (row, cells) in rows() {
            let selected = |col: usize| {
                style.selection.map_or(cells[col].selected, |selection| {
                    selection.contains(col as u16, row as u16)
                })
            };
            for (span, background) in background_spans(cells, selected) {
                let background = match background {
                    Background::Selection => style.theme.selection(),
                    Background::Color(value) => {
                        let value = color(value);
                        if value == rgb(style.theme.background).into() {
                            continue;
                        }
                        value
                    }
                };
                let width = (span.end - span.start) as f32 * style.cell_width;
                window.paint_quad(fill(
                    Bounds::new(
                        origin(span.start, row),
                        size(px(width), px(style.line_height)),
                    ),
                    background,
                ));
            }
            (overlay.row)(row, window);
        }
    });

    let mut lines = Vec::new();
    let mut path_sprites = Vec::new();
    glyphs.use_font(style.font, style.font_size);
    window.paint_layer(layer, |window| {
        // Neighbouring cells mostly share a color.
        let mut last: Option<(Rgb, Hsla)> = None;
        for (row, cells) in rows() {
            for (col, cell) in cells.iter().enumerate() {
                if !paints_glyph(cell) {
                    continue;
                }
                let origin = origin(col, row);
                let foreground = (overlay.color)(col, row).unwrap_or_else(|| {
                    let value = resolved_colors(cell).0;
                    let mut foreground = match last {
                        Some((previous, converted)) if previous == value => converted,
                        _ => color(value),
                    };
                    last = Some((value, foreground));
                    if cell.faint {
                        foreground.a *= 0.5;
                    }
                    foreground
                });
                let width = style.cell_width * f32::from(cell.width);
                match sprite(cell) {
                    Some(ch) if sprites::uses_paths(ch) => {
                        path_sprites.push((ch, origin, width, foreground));
                    }
                    Some(ch) => {
                        sprites::paint(ch, origin, width, style.line_height, foreground, window);
                    }
                    None => glyphs.paint(cell, origin, style.line_height, foreground, window)?,
                }
                for offset in [
                    cell.strikethrough.then_some(style.line_height * 0.5),
                    cell.underline.then_some(style.line_height - 2.),
                ]
                .into_iter()
                .flatten()
                {
                    lines.push(fill(
                        Bounds::new(origin + point(px(0.), px(offset)), size(px(width), px(1.))),
                        foreground,
                    ));
                }
            }
        }
        anyhow::Ok(())
    })?;

    // gpui blends paths that overlap within one layer twice.
    for (ch, origin, width, foreground) in path_sprites {
        sprites::paint(ch, origin, width, style.line_height, foreground, window);
    }
    if !lines.is_empty() {
        window.paint_layer(layer, |window| {
            for line in lines {
                window.paint_quad(line);
            }
        });
    }
    Ok(())
}

/// The character of a cell drawn as geometry instead of font glyphs.
fn sprite(cell: &Cell) -> Option<char> {
    let mut chars = cell.text.chars();
    let ch = chars.next()?;
    (chars.next().is_none() && sprites::handles(ch)).then_some(ch)
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Background {
    Selection,
    Color(Rgb),
}

/// Runs of cells that share a background, left to right.
fn background_spans(
    cells: &[Cell],
    selected: impl Fn(usize) -> bool,
) -> impl Iterator<Item = (Range<usize>, Background)> {
    let background = move |col: usize| {
        if selected(col) {
            Background::Selection
        } else {
            Background::Color(resolved_colors(&cells[col]).1)
        }
    };
    let mut start = 0;
    std::iter::from_fn(move || {
        let first = (start < cells.len()).then(|| background(start))?;
        let end = (start + 1..cells.len())
            .find(|&col| background(col) != first)
            .unwrap_or(cells.len());
        let span = start..end;
        start = end;
        Some((span, first))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spans_cover_the_row_once_and_split_at_colors_and_selection() {
        let mut terminal = shellfox_ghostty_vt::Terminal::new(8, 1).unwrap();
        terminal.feed(b"ab\x1b[41mcd\x1b[0mef").unwrap();
        let cells = terminal.render().unwrap().cells;
        let plain = Background::Color(cells[0].background);
        let red = Background::Color(cells[2].background);
        assert_ne!(plain, red);
        assert_eq!(
            background_spans(&cells, |_| false).collect::<Vec<_>>(),
            [(0..2, plain), (2..4, red), (4..8, plain)]
        );
        assert_eq!(
            background_spans(&cells, |col| (1..=4).contains(&col)).collect::<Vec<_>>(),
            [(0..1, plain), (1..5, Background::Selection), (5..8, plain)]
        );
        assert_eq!(background_spans(&[], |_| true).count(), 0);
    }

    #[test]
    fn only_single_box_and_block_characters_are_sprites() {
        let mut terminal = shellfox_ghostty_vt::Terminal::new(4, 1).unwrap();
        terminal.feed("a─╭e\u{301}".as_bytes()).unwrap();
        let cells = terminal.render().unwrap().cells;
        let drawn: Vec<_> = cells.iter().map(sprite).collect();
        assert_eq!(drawn, [None, Some('─'), Some('╭'), None]);
    }
}
