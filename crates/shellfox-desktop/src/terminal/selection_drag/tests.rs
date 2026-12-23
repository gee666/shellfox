use super::*;
use shellfox_ghostty_vt::Terminal;

fn at(x: u16, y: u16) -> ViewportPoint {
    ViewportPoint { x, y }
}

fn dragged(from: ViewportPoint, to: ViewportPoint, rectangle: bool) -> Option<Selection> {
    let mut drag = SelectionDrag::default();
    drag.begin(from, rectangle);
    assert!(drag.extend(to));
    drag.finish()
}

#[test]
fn a_drag_selects_once_it_leaves_its_first_cell() {
    let mut drag = SelectionDrag::default();
    assert!(!drag.extend(at(1, 1)), "no button is down");
    drag.begin(at(2, 1), false);
    assert!(!drag.extend(at(2, 1)));
    assert!(drag.selection().is_none());
    assert!(drag.extend(at(5, 3)));
    assert!(!drag.extend(at(5, 3)), "moves within a cell don't repaint");
    assert!(drag.extend(at(2, 1)), "dragging back keeps one cell");
    assert!(matches!(
        drag.finish(),
        Some(Selection::Range { start, end, rectangle: false }) if start == end
    ));
    assert!(!drag.active());
    assert!(drag.finish().is_none());
}

#[test]
fn drag_uses_native_unicode_and_soft_wrap_copy() {
    let mut terminal = Terminal::new(12, 3).unwrap();
    terminal.feed("A界e\u{301}🙂Z".as_bytes()).unwrap();
    terminal
        .set_selection(dragged(at(5, 0), at(1, 0), false))
        .unwrap();
    assert_eq!(
        terminal.copy_selection().unwrap().as_deref(),
        Some("界e\u{301}🙂")
    );
    let mut wrapped = Terminal::new(5, 3).unwrap();
    wrapped.feed(b"abcdefghij").unwrap();
    wrapped
        .set_selection(dragged(at(0, 0), at(4, 1), false))
        .unwrap();
    assert_eq!(
        wrapped.copy_selection().unwrap().as_deref(),
        Some("abcdefghij")
    );
}

#[test]
fn the_local_highlight_covers_the_cells_the_terminal_selects() {
    let mut terminal = Terminal::new(8, 4).unwrap();
    terminal
        .feed("ab界cd\r\n\r\n界界界界\r\nxyz".as_bytes())
        .unwrap();
    let mut view = terminal.new_presentation_view().unwrap();
    for (from, to) in [
        (at(1, 0), at(6, 0)),
        (at(3, 0), at(2, 2)),
        (at(6, 3), at(1, 1)),
        (at(5, 0), at(2, 3)),
        (at(2, 3), at(5, 0)),
    ] {
        for rectangle in [false, true] {
            let selection = dragged(from, to, rectangle);
            let local = LocalSelection::of(selection).unwrap();
            terminal.view_select(&mut view, selection).unwrap();
            let screen = terminal.view_render(&mut view).unwrap().screen;
            for (index, cell) in screen.cells.iter().enumerate() {
                let (x, y) = (index as u16 % screen.cols, index as u16 / screen.cols);
                assert_eq!(
                    local.contains(x, y),
                    cell.selected,
                    "{selection:?} at {x},{y}"
                );
            }
        }
    }
}

#[test]
fn a_sent_selection_stays_until_a_frame_has_it() {
    let mut terminal = Terminal::new(8, 3).unwrap();
    terminal.feed(b"one\r\ntwo\r\nthree").unwrap();
    let mut view = terminal.new_presentation_view().unwrap();
    let selection = dragged(at(2, 1), at(1, 0), false);
    let mut sent = SentSelection::default();
    sent.send(selection);
    sent.accept_frame(terminal.view_selection(&mut view).unwrap());
    assert!(sent.selection.is_some(), "a frame from before the drag");
    terminal.view_select(&mut view, selection).unwrap();
    terminal.feed(b"\r\nfour").unwrap();
    sent.accept_frame(terminal.view_selection(&mut view).unwrap());
    assert!(
        sent.selection.is_none(),
        "output scrolled the same selection"
    );
}

#[test]
fn the_terminal_wins_from_the_second_frame_after_its_reply() {
    let selection = dragged(at(0, 0), at(3, 0), false);
    let mut sent = SentSelection::default();
    sent.send(selection);
    sent.applied(None);
    sent.accept_frame(None);
    sent.accept_frame(None);
    assert!(
        sent.selection.is_some(),
        "the reply was for an older request"
    );
    sent.applied(selection);
    sent.accept_frame(None);
    assert!(sent.selection.is_some());
    sent.accept_frame(None);
    assert!(sent.selection.is_none());
}

#[test]
fn words_and_lines_wait_for_the_terminal() {
    let mut sent = SentSelection::default();
    sent.send(None);
    assert_eq!(sent.selection, Some(LocalSelection::Empty));
    sent.send(Some(Selection::Word(at(1, 1))));
    assert_eq!(sent.selection, None);
}
