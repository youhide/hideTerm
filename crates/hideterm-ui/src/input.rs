//! Translates key presses into the bytes a terminal program expects.

use gpui::Modifiers;

/// The bytes to send for a key press, or `None` if the key should not reach
/// the program (e.g. Cmd shortcuts, which belong to the app).
///
/// `key` is GPUI's key name ("a", "enter", "up"...); `key_char` is the
/// character the key would type, with the current layout and modifiers.
/// `app_cursor` is the terminal's application cursor keys mode (DECCKM).
// TODO(M2): Option as Meta on macOS. TODO(M5): the kitty keyboard protocol.
pub fn key_to_bytes(
    key: &str,
    key_char: Option<&str>,
    modifiers: Modifiers,
    app_cursor: bool,
) -> Option<Vec<u8>> {
    if modifiers.platform {
        return None;
    }

    if let Some(bytes) = named_key(key, modifiers, app_cursor) {
        return Some(bytes);
    }

    if modifiers.control
        && let Some(byte) = control_byte(key)
    {
        return Some(with_alt(vec![byte], modifiers));
    }

    let text = key_char?;
    if text.is_empty() {
        return None;
    }
    // On macOS, Option types special characters (ß, ∂...), which arrive in
    // `key_char` already; elsewhere Alt is Meta and prefixes ESC.
    if cfg!(target_os = "macos") {
        Some(text.as_bytes().to_vec())
    } else {
        Some(with_alt(text.as_bytes().to_vec(), modifiers))
    }
}

/// Keys that send fixed sequences rather than the text they type.
fn named_key(key: &str, modifiers: Modifiers, app_cursor: bool) -> Option<Vec<u8>> {
    // xterm encodes modifiers on special keys as a parameter: 1 + Shift(1) +
    // Alt(2) + Ctrl(4).
    let modifier_param = 1
        + u8::from(modifiers.shift)
        + 2 * u8::from(modifiers.alt)
        + 4 * u8::from(modifiers.control);

    // Cursor keys and Home/End: ESC [ X (ESC O X in application mode), or
    // ESC [ 1 ; m X with modifiers.
    let cursor = |letter: char| {
        if modifier_param == 1 {
            let intro = if app_cursor { 'O' } else { '[' };
            format!("\x1b{intro}{letter}").into_bytes()
        } else {
            format!("\x1b[1;{modifier_param}{letter}").into_bytes()
        }
    };
    // Editing keys and F5+: ESC [ n ~, or ESC [ n ; m ~ with modifiers.
    let tilde = |code: u8| {
        if modifier_param == 1 {
            format!("\x1b[{code}~").into_bytes()
        } else {
            format!("\x1b[{code};{modifier_param}~").into_bytes()
        }
    };
    // F1 to F4: ESC O X, or ESC [ 1 ; m X with modifiers.
    let ss3 = |letter: char| {
        if modifier_param == 1 {
            format!("\x1bO{letter}").into_bytes()
        } else {
            format!("\x1b[1;{modifier_param}{letter}").into_bytes()
        }
    };

    let bytes = match key {
        "enter" => with_alt(b"\r".to_vec(), modifiers),
        "tab" if modifiers.shift => b"\x1b[Z".to_vec(),
        "tab" => with_alt(b"\t".to_vec(), modifiers),
        "backspace" if modifiers.control => with_alt(b"\x08".to_vec(), modifiers),
        "backspace" => with_alt(b"\x7f".to_vec(), modifiers),
        "escape" => with_alt(b"\x1b".to_vec(), modifiers),
        "space" if modifiers.control => b"\0".to_vec(),
        "space" => with_alt(b" ".to_vec(), modifiers),
        "up" => cursor('A'),
        "down" => cursor('B'),
        "right" => cursor('C'),
        "left" => cursor('D'),
        "home" => cursor('H'),
        "end" => cursor('F'),
        "insert" => tilde(2),
        "delete" => tilde(3),
        "pageup" => tilde(5),
        "pagedown" => tilde(6),
        "f1" => ss3('P'),
        "f2" => ss3('Q'),
        "f3" => ss3('R'),
        "f4" => ss3('S'),
        "f5" => tilde(15),
        "f6" => tilde(17),
        "f7" => tilde(18),
        "f8" => tilde(19),
        "f9" => tilde(20),
        "f10" => tilde(21),
        "f11" => tilde(23),
        "f12" => tilde(24),
        _ => return None,
    };
    Some(bytes)
}

/// The control character for Ctrl + `key`, as in a classic terminal.
fn control_byte(key: &str) -> Option<u8> {
    let &[byte] = key.as_bytes() else {
        return None;
    };
    match byte {
        b'a'..=b'z' => Some(byte - b'a' + 1),
        b'@' | b'2' => Some(0),
        b'[' | b'3' => Some(0x1b),
        b'\\' | b'4' => Some(0x1c),
        b']' | b'5' => Some(0x1d),
        b'^' | b'6' => Some(0x1e),
        b'_' | b'-' | b'7' => Some(0x1f),
        b'/' => Some(0x1f),
        b'8' | b'?' => Some(0x7f),
        _ => None,
    }
}

/// Prefixes ESC when Alt is held: how terminals send Meta.
fn with_alt(mut bytes: Vec<u8>, modifiers: Modifiers) -> Vec<u8> {
    if modifiers.alt {
        bytes.insert(0, 0x1b);
    }
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    fn none() -> Modifiers {
        Modifiers::default()
    }

    fn ctrl() -> Modifiers {
        Modifiers {
            control: true,
            ..Modifiers::default()
        }
    }

    fn bytes(key: &str, key_char: Option<&str>, modifiers: Modifiers) -> Option<Vec<u8>> {
        key_to_bytes(key, key_char, modifiers, false)
    }

    #[test]
    fn text_is_sent_as_utf8() {
        assert_eq!(bytes("a", Some("a"), none()), Some(b"a".to_vec()));
        assert_eq!(bytes("c", Some("ç"), none()), Some("ç".as_bytes().to_vec()));
    }

    #[test]
    fn editing_keys() {
        assert_eq!(bytes("enter", None, none()), Some(b"\r".to_vec()));
        assert_eq!(bytes("backspace", None, none()), Some(b"\x7f".to_vec()));
        assert_eq!(bytes("tab", None, none()), Some(b"\t".to_vec()));
        let shift = Modifiers {
            shift: true,
            ..none()
        };
        assert_eq!(bytes("tab", None, shift), Some(b"\x1b[Z".to_vec()));
        assert_eq!(bytes("escape", None, none()), Some(b"\x1b".to_vec()));
        assert_eq!(bytes("delete", None, none()), Some(b"\x1b[3~".to_vec()));
    }

    #[test]
    fn control_letters() {
        assert_eq!(bytes("c", Some("c"), ctrl()), Some(vec![0x03]));
        assert_eq!(bytes("d", None, ctrl()), Some(vec![0x04]));
        assert_eq!(bytes("[", None, ctrl()), Some(vec![0x1b]));
        assert_eq!(bytes("space", None, ctrl()), Some(vec![0x00]));
    }

    #[test]
    fn arrows_with_and_without_modifiers() {
        assert_eq!(bytes("up", None, none()), Some(b"\x1b[A".to_vec()));
        assert_eq!(bytes("left", None, ctrl()), Some(b"\x1b[1;5D".to_vec()));
        assert_eq!(bytes("pageup", None, none()), Some(b"\x1b[5~".to_vec()));
        assert_eq!(bytes("f1", None, none()), Some(b"\x1bOP".to_vec()));
        assert_eq!(bytes("f5", None, ctrl()), Some(b"\x1b[15;5~".to_vec()));
    }

    #[test]
    fn application_cursor_keys() {
        assert_eq!(
            key_to_bytes("up", None, none(), true),
            Some(b"\x1bOA".to_vec())
        );
        assert_eq!(
            key_to_bytes("home", None, none(), true),
            Some(b"\x1bOH".to_vec())
        );
        // With modifiers, the CSI form is used either way.
        assert_eq!(
            key_to_bytes("up", None, ctrl(), true),
            Some(b"\x1b[1;5A".to_vec())
        );
    }

    #[test]
    fn platform_shortcuts_are_not_sent() {
        let cmd = Modifiers {
            platform: true,
            ..none()
        };
        assert_eq!(bytes("v", Some("v"), cmd), None);
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn alt_prefixes_escape() {
        let alt = Modifiers {
            alt: true,
            ..none()
        };
        assert_eq!(bytes("b", Some("b"), alt), Some(b"\x1bb".to_vec()));
    }
}
