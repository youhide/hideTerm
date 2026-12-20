//! Translates key presses into the bytes a terminal program expects.

use gpui::Modifiers;

/// How keys are translated: the terminal's modes and the user's choices.
#[derive(Clone, Copy, Debug, Default)]
pub struct KeyOptions {
    /// Application cursor keys (DECCKM), set by the program.
    pub app_cursor: bool,
    /// On macOS, Option sends Meta (ESC + key) instead of typing special
    /// characters. Elsewhere Alt always sends Meta.
    pub option_as_meta: bool,
}

/// The bytes to send for a key press, or `None` when the key press is not
/// the terminal's to translate: Cmd shortcuts, which belong to the app, and
/// plain text, which arrives through the platform's text input (so dead
/// keys and input methods for Japanese, Chinese, Korean... can compose it).
///
/// `key` is GPUI's key name ("a", "enter", "up"...); `key_char` is the
/// character the key would type, with the current layout and modifiers.
// TODO(M5): the kitty keyboard protocol.
pub fn key_to_bytes(
    key: &str,
    key_char: Option<&str>,
    modifiers: Modifiers,
    options: KeyOptions,
) -> Option<Vec<u8>> {
    if modifiers.platform {
        return None;
    }
    // On Windows, AltGr arrives as Ctrl+Alt: it types a character.
    if cfg!(target_os = "windows")
        && modifiers.control
        && modifiers.alt
        && key_char.is_some_and(|text| is_text(text) && text != key)
    {
        return None;
    }

    let meta = modifiers.alt && (options.option_as_meta || !cfg!(target_os = "macos"));
    if let Some(bytes) = named_key(key, modifiers, meta, options.app_cursor) {
        return Some(bytes);
    }

    if modifiers.control
        && let Some(byte) = control_byte(key)
    {
        return Some(with_meta(vec![byte], meta));
    }

    if meta {
        // Meta + the key itself, not what Option would type with it.
        let base = if cfg!(target_os = "macos") {
            let mut chars = key.chars();
            match (chars.next(), chars.next()) {
                (Some(c), None) if modifiers.shift => c.to_uppercase().collect(),
                (Some(c), None) => c.to_string(),
                _ => return None,
            }
        } else {
            key_char.filter(|text| is_text(text))?.to_owned()
        };
        return Some(with_meta(base.into_bytes(), true));
    }
    None
}

/// Whether `text` is something a key types, rather than a control character.
fn is_text(text: &str) -> bool {
    !text.is_empty() && !text.chars().any(char::is_control)
}

/// Keys that send fixed sequences rather than the text they type.
fn named_key(key: &str, modifiers: Modifiers, meta: bool, app_cursor: bool) -> Option<Vec<u8>> {
    // xterm encodes modifiers on special keys as a parameter: 1 + Shift(1) +
    // Alt(2) + Ctrl(4).
    // Alt counts here even when Option is not Meta on macOS: Option+Left
    // is the usual way to move by word.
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
        "enter" => with_meta(b"\r".to_vec(), meta),
        "tab" if modifiers.shift => b"\x1b[Z".to_vec(),
        "tab" => with_meta(b"\t".to_vec(), meta),
        "backspace" if modifiers.control => with_meta(b"\x08".to_vec(), meta),
        "backspace" => with_meta(b"\x7f".to_vec(), meta),
        "escape" => with_meta(b"\x1b".to_vec(), meta),
        "space" if modifiers.control => b"\0".to_vec(),
        // A plain space is text: input methods use it to convert.
        "space" if meta => b"\x1b ".to_vec(),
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

/// Prefixes ESC for Meta, as terminals do.
fn with_meta(mut bytes: Vec<u8>, meta: bool) -> Vec<u8> {
    if meta {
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
        key_to_bytes(key, key_char, modifiers, KeyOptions::default())
    }

    fn alt() -> Modifiers {
        Modifiers {
            alt: true,
            ..Modifiers::default()
        }
    }

    #[test]
    fn text_goes_through_text_input() {
        assert_eq!(bytes("a", Some("a"), none()), None);
        assert_eq!(bytes("c", Some("ç"), none()), None);
        assert_eq!(bytes("space", Some(" "), none()), None);
        let shift = Modifiers {
            shift: true,
            ..none()
        };
        assert_eq!(bytes("a", Some("A"), shift), None);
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
        let options = KeyOptions {
            app_cursor: true,
            ..KeyOptions::default()
        };
        assert_eq!(
            key_to_bytes("up", None, none(), options),
            Some(b"\x1bOA".to_vec())
        );
        assert_eq!(
            key_to_bytes("home", None, none(), options),
            Some(b"\x1bOH".to_vec())
        );
        // With modifiers, the CSI form is used either way.
        assert_eq!(
            key_to_bytes("up", None, ctrl(), options),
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
    fn alt_is_meta() {
        assert_eq!(bytes("b", Some("b"), alt()), Some(b"\x1bb".to_vec()));
        assert_eq!(bytes("enter", None, alt()), Some(b"\x1b\r".to_vec()));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn option_types_characters_unless_it_is_meta() {
        assert_eq!(bytes("e", Some("´"), alt()), None);
        let meta = KeyOptions {
            option_as_meta: true,
            ..KeyOptions::default()
        };
        assert_eq!(
            key_to_bytes("b", Some("∫"), alt(), meta),
            Some(b"\x1bb".to_vec())
        );
        let shift_alt = Modifiers {
            shift: true,
            ..alt()
        };
        assert_eq!(
            key_to_bytes("b", Some("ı"), shift_alt, meta),
            Some(b"\x1bB".to_vec())
        );
    }
}
