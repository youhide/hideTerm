//! Reporting the mouse to programs that ask for it (modes 1000, 1002, 1003
//! and the SGR encoding, 1006).

use crate::modes::{MouseEncoding, MouseMode};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseButton {
    Left,
    Middle,
    Right,
    WheelUp,
    WheelDown,
    WheelLeft,
    WheelRight,
    /// No button: the mouse moved with nothing pressed.
    None,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseAction {
    Press,
    Release,
    Move,
}

/// A mouse event over a cell of the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MouseReport {
    pub button: MouseButton,
    pub action: MouseAction,
    pub col: usize,
    pub row: usize,
    pub shift: bool,
    pub alt: bool,
    pub ctrl: bool,
}

/// The bytes to send for `report`, or `None` when the program did not ask
/// for this kind of event (or, in the old encoding, the cell is too far to
/// describe).
pub(crate) fn encode(
    report: &MouseReport,
    mode: MouseMode,
    encoding: MouseEncoding,
) -> Option<Vec<u8>> {
    let wanted = match (mode, report.action) {
        (MouseMode::None, _) => false,
        (_, MouseAction::Press | MouseAction::Release) => true,
        (MouseMode::Click, MouseAction::Move) => false,
        (MouseMode::Drag, MouseAction::Move) => report.button != MouseButton::None,
        (MouseMode::Motion, MouseAction::Move) => true,
    };
    let is_wheel = matches!(
        report.button,
        MouseButton::WheelUp
            | MouseButton::WheelDown
            | MouseButton::WheelLeft
            | MouseButton::WheelRight
    );
    // Wheels only ever "press".
    if !wanted || (is_wheel && report.action == MouseAction::Release) {
        return None;
    }

    let mut code: u32 = match report.button {
        MouseButton::Left => 0,
        MouseButton::Middle => 1,
        MouseButton::Right => 2,
        MouseButton::None => 3,
        MouseButton::WheelUp => 64,
        MouseButton::WheelDown => 65,
        MouseButton::WheelLeft => 66,
        MouseButton::WheelRight => 67,
    };
    if report.action == MouseAction::Move {
        code += 32;
    }
    if report.shift {
        code += 4;
    }
    if report.alt {
        code += 8;
    }
    if report.ctrl {
        code += 16;
    }
    let (col, row) = (report.col + 1, report.row + 1);

    match encoding {
        MouseEncoding::Sgr => {
            let end = if report.action == MouseAction::Release {
                'm'
            } else {
                'M'
            };
            Some(format!("\x1b[<{code};{col};{row}{end}").into_bytes())
        }
        MouseEncoding::Default => {
            // The old encoding cannot tell which button was released.
            if report.action == MouseAction::Release {
                code = (code & !0b11) | 3;
            }
            let byte = |n: u32| u8::try_from(n + 32).ok();
            Some(vec![
                0x1b,
                b'[',
                b'M',
                byte(code)?,
                byte(u32::try_from(col).ok()?)?,
                byte(u32::try_from(row).ok()?)?,
            ])
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(button: MouseButton, action: MouseAction, col: usize, row: usize) -> MouseReport {
        MouseReport {
            button,
            action,
            col,
            row,
            shift: false,
            alt: false,
            ctrl: false,
        }
    }

    #[test]
    fn nothing_is_reported_unless_asked() {
        let press = report(MouseButton::Left, MouseAction::Press, 0, 0);
        assert_eq!(encode(&press, MouseMode::None, MouseEncoding::Sgr), None);
        let moved = report(MouseButton::None, MouseAction::Move, 0, 0);
        assert_eq!(encode(&moved, MouseMode::Click, MouseEncoding::Sgr), None);
        assert_eq!(encode(&moved, MouseMode::Drag, MouseEncoding::Sgr), None);
        assert!(encode(&moved, MouseMode::Motion, MouseEncoding::Sgr).is_some());
    }

    #[test]
    fn sgr_encoding() {
        let press = report(MouseButton::Left, MouseAction::Press, 4, 9);
        assert_eq!(
            encode(&press, MouseMode::Click, MouseEncoding::Sgr).unwrap(),
            b"\x1b[<0;5;10M"
        );
        let release = report(MouseButton::Right, MouseAction::Release, 0, 0);
        assert_eq!(
            encode(&release, MouseMode::Click, MouseEncoding::Sgr).unwrap(),
            b"\x1b[<2;1;1m"
        );
        let mut drag = report(MouseButton::Left, MouseAction::Move, 1, 1);
        drag.ctrl = true;
        assert_eq!(
            encode(&drag, MouseMode::Drag, MouseEncoding::Sgr).unwrap(),
            b"\x1b[<48;2;2M"
        );
        let wheel = report(MouseButton::WheelDown, MouseAction::Press, 0, 0);
        assert_eq!(
            encode(&wheel, MouseMode::Click, MouseEncoding::Sgr).unwrap(),
            b"\x1b[<65;1;1M"
        );
    }

    #[test]
    fn default_encoding() {
        let press = report(MouseButton::Middle, MouseAction::Press, 2, 3);
        assert_eq!(
            encode(&press, MouseMode::Click, MouseEncoding::Default).unwrap(),
            b"\x1b[M!#$"
        );
        let release = report(MouseButton::Middle, MouseAction::Release, 2, 3);
        assert_eq!(
            encode(&release, MouseMode::Click, MouseEncoding::Default).unwrap(),
            b"\x1b[M##$"
        );
        let far = report(MouseButton::Left, MouseAction::Press, 300, 0);
        assert_eq!(encode(&far, MouseMode::Click, MouseEncoding::Default), None);
    }
}
