//! Throws random and almost-valid input at the terminal. Programs send
//! garbage (binary files, truncated sequences, unknown escapes); none of it
//! may crash the terminal or leave it in an inconsistent state.

use hideterm_core::{SelectionKind, Side, Terminal};
use proptest::prelude::*;

/// Pieces that make escape sequences likely, mixed with arbitrary bytes.
fn token() -> impl Strategy<Value = Vec<u8>> {
    prop_oneof![
        4 => prop::collection::vec(any::<u8>(), 1..8),
        2 => Just(b"\x1b[".to_vec()),
        1 => Just(b"\x1b]".to_vec()),
        1 => Just(b"\x1bP".to_vec()),
        1 => Just(b"\x1b".to_vec()),
        2 => (0u16..1200).prop_map(|n| n.to_string().into_bytes()),
        2 => Just(b";".to_vec()),
        1 => Just(b":".to_vec()),
        1 => Just(b"?".to_vec()),
        2 => prop::sample::select(b"ABCDEFGHJKLMPSTXZ@`abcdefghlmnqrstu".to_vec()).prop_map(|b| vec![b]),
        1 => Just(b"\x07".to_vec()),
        1 => Just(b"\x1b\\".to_vec()),
        2 => Just(b"\r\n".to_vec()),
        1 => Just(b"\x08\t".to_vec()),
        1 => Just("日本 é👩\u{200D}💻🇧🇷👍🏽".as_bytes().to_vec()),
        1 => Just(b"\x1b(0lqk\x1b(B".to_vec()),
        1 => Just(b"\x1b[?1049h".to_vec()),
        1 => Just(b"\x1b[?1049l".to_vec()),
    ]
}

/// Something that happens to the terminal: output, or a user action.
#[derive(Clone, Debug)]
enum Step {
    Output(Vec<u8>),
    Resize(usize, usize),
    Scroll(isize),
    Select(usize, usize, usize, usize),
}

fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        12 => prop::collection::vec(token(), 1..40).prop_map(|t| Step::Output(t.concat())),
        1 => (1usize..120, 1usize..50).prop_map(|(c, r)| Step::Resize(c, r)),
        1 => (-30isize..30).prop_map(Step::Scroll),
        1 => (0usize..130, 0usize..60, 0usize..130, 0usize..60)
            .prop_map(|(a, b, c, d)| Step::Select(a, b, c, d)),
    ]
}

/// What must hold after anything.
fn check(term: &Terminal) {
    let (cols, rows) = (term.cols(), term.rows());
    assert!(cols >= 1 && rows >= 1);
    let cursor = term.cursor();
    assert!(cursor.x < cols, "cursor x {} >= {cols}", cursor.x);
    assert!(cursor.y < rows, "cursor y {} >= {rows}", cursor.y);
    assert!(term.display_offset() <= term.grid().scrollback_len());
    for y in 0..rows {
        assert_eq!(
            term.visible_row(y).len(),
            cols,
            "row {y} has the wrong width"
        );
    }
    // Reading the screen and the selection must not panic.
    let _ = term.visible_lines();
    let _ = term.selection_text();
    for y in 0..rows {
        let _ = term.selected_columns(y);
    }
}

// 256 cases by default; set PROPTEST_CASES for a longer run.
proptest! {
    #[test]
    fn never_panics_on_random_bytes(bytes in prop::collection::vec(any::<u8>(), 0..4096)) {
        let mut term = Terminal::new(80, 24);
        term.advance(&bytes);
        check(&term);
    }

    #[test]
    fn stays_consistent_through_anything(steps in prop::collection::vec(step(), 1..30)) {
        let mut term = Terminal::new(40, 12);
        for step in steps {
            match step {
                Step::Output(bytes) => term.advance(&bytes),
                Step::Resize(cols, rows) => term.resize(cols, rows),
                Step::Scroll(lines) => term.scroll_display(lines),
                Step::Select(x0, y0, x1, y1) => {
                    let (cols, rows) = (term.cols(), term.rows());
                    term.start_selection(SelectionKind::Word, x0 % cols, y0 % rows, Side::Left);
                    term.update_selection(x1 % cols, y1 % rows, Side::Right);
                }
            }
            let _ = term.take_responses();
            let _ = term.take_events();
            check(&term);
        }
    }

    #[test]
    fn a_dump_rebuilds_the_screen(steps in prop::collection::vec(step(), 1..20)) {
        let mut term = Terminal::new(40, 12);
        for step in steps {
            match step {
                Step::Output(bytes) => term.advance(&bytes),
                Step::Resize(cols, rows) => term.resize(cols, rows),
                Step::Scroll(_) | Step::Select(..) => {}
            }
        }
        let _ = term.take_responses();
        // Between sequences, as a server dumps.
        term.advance(b"\x1b\\\x18");
        let mut copy = Terminal::new(term.cols(), term.rows());
        copy.advance(&term.dump());
        check(&copy);
        prop_assert_eq!(term.screen_lines(), copy.screen_lines());
        prop_assert_eq!(term.cursor(), copy.cursor());
        prop_assert_eq!(term.is_alternate_screen(), copy.is_alternate_screen());
        prop_assert_eq!(term.modes(), copy.modes());
    }
}
