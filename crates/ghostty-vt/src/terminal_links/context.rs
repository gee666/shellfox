//! The text printed around a link, so its file can be found when the link alone
//! does not name the right folder ("Directory: out/" above "a.png").
use crate::{RowMetadata, Screen};

pub const LINK_CONTEXT_LINES: usize = 64;
pub const LINK_CONTEXT_BYTES: usize = 8 * 1024;

/// Visible lines, soft wraps joined, nearest to `row` first: the link's own line,
/// then one above, one below, and so on. Blank lines are skipped.
pub fn link_context(
    screen: &Screen,
    metadata: &[RowMetadata],
    row: u16,
    bytes: usize,
) -> Vec<String> {
    let lines = logical_lines(screen, metadata);
    let Some(own) = lines
        .iter()
        .position(|(rows, _)| rows.contains(&usize::from(row)))
    else {
        return Vec::new();
    };
    let mut order = vec![own];
    for distance in 1..lines.len() {
        order.extend(own.checked_sub(distance));
        order.extend(Some(own + distance).filter(|&i| i < lines.len()));
    }
    let mut context = Vec::new();
    let mut left = bytes.min(LINK_CONTEXT_BYTES);
    for index in order {
        let text = lines[index].1.as_str();
        if text.is_empty() {
            continue;
        }
        if context.len() == LINK_CONTEXT_LINES || left == 0 {
            break;
        }
        let mut end = text.len().min(left);
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        left -= end;
        context.push(text[..end].to_owned());
    }
    context
}

fn logical_lines(
    screen: &Screen,
    metadata: &[RowMetadata],
) -> Vec<(std::ops::Range<usize>, String)> {
    let cols = usize::from(screen.cols);
    let mut lines: Vec<(std::ops::Range<usize>, String)> = Vec::new();
    for row in 0..usize::from(screen.rows) {
        let Some(cells) = screen.cells.get(row * cols..(row + 1) * cols) else {
            break;
        };
        let text: String = cells
            .iter()
            .filter(|cell| cell.width > 0)
            .map(|cell| {
                if cell.text.is_empty() {
                    " "
                } else {
                    &cell.text
                }
            })
            .collect();
        let continued = metadata
            .get(row)
            .is_some_and(|flags| flags.wrap_continuation);
        match lines.last_mut() {
            Some((rows, line)) if continued => {
                rows.end = row + 1;
                line.push_str(&text);
            }
            _ => lines.push((row..row + 1, text)),
        }
    }
    for (_, line) in &mut lines {
        line.truncate(line.trim_end().len());
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Terminal;

    #[test]
    fn nearest_lines_come_first_and_wrapped_rows_stay_whole() {
        let mut term = Terminal::new(12, 6).unwrap();
        term.feed(b"Directory: out/x/\r\nfiles:\r\n\r\na.png\r\nbelow")
            .unwrap();
        let mut view = term.new_presentation_view().unwrap();
        let frame = term.view_render(&mut view).unwrap();
        let context = link_context(&frame.screen, &frame.row_metadata, 4, usize::MAX);
        assert_eq!(context, ["a.png", "below", "files:", "Directory: out/x/"]);
        let short = link_context(&frame.screen, &frame.row_metadata, 4, 8);
        assert_eq!(short, ["a.png", "bel"]);
    }
}
