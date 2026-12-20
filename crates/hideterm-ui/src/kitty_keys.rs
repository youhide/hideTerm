//! The kitty keyboard protocol: keys as `CSI … u` escape codes, so a
//! program can tell Esc from Alt, Ctrl+I from Tab, and see releases.
//! <https://sw.kovidgoyal.net/kitty/keyboard-protocol/>

use gpui::Modifiers;
use hideterm_core::KeyboardFlags;

use crate::input::{KeyOptions, key_to_bytes};

/// What happened to a key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyEventKind {
    Press,
    Repeat,
    Release,
}

/// How a key is named in an escape code: `CSI number ; modifiers final`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Code {
    number: u32,
    end: char,
}

/// The bytes for a key event under the kitty keyboard protocol `flags`
/// (not empty). `None` means the key types text, which arrives through the
/// platform's text input; `Some` of nothing means the event is not
/// reported.
pub fn kitty_key_bytes(
    key: &str,
    key_char: Option<&str>,
    modifiers: Modifiers,
    kind: KeyEventKind,
    flags: KeyboardFlags,
    options: KeyOptions,
) -> Option<Vec<u8>> {
    // Cmd shortcuts belong to the app on macOS.
    if cfg!(target_os = "macos") && modifiers.platform {
        return None;
    }
    // GPUI names the space bar; the protocol knows it by its character.
    let name = key;
    let key = if key == "space" { " " } else { key };
    let text = key_char.filter(|text| is_text(text));
    let all = flags.contains(KeyboardFlags::ALL_KEYS);
    let release = kind == KeyEventKind::Release;
    if release && !flags.contains(KeyboardFlags::EVENT_TYPES) {
        return Some(Vec::new());
    }

    // On macOS Option types characters unless it is Meta; on Windows AltGr
    // arrives as Ctrl+Alt. Either way the key types text.
    let typing_option = cfg!(target_os = "macos") && modifiers.alt && !options.option_as_meta;
    let altgr = cfg!(target_os = "windows")
        && modifiers.control
        && modifiers.alt
        && text.is_some_and(|text| text != key);
    let mut modifiers = modifiers;
    if (typing_option || altgr) && text.is_some() {
        modifiers.alt = false;
        modifiers.control = false;
    }
    let held = modifier_bits(modifiers);
    let functional = functional_code(key);

    if !all {
        let plain = held & !1 == 0;
        // Text, and Enter, Tab and Backspace alone, stay as they were, so a
        // shell left in this mode by a crashed program still works.
        if functional.is_none() && plain && text.is_some() {
            return if release { Some(Vec::new()) } else { None };
        }
        if matches!(key, "enter" | "tab" | "backspace") && held == 0 {
            return if release {
                Some(Vec::new())
            } else {
                key_to_bytes(name, key_char, modifiers, options)
            };
        }
        if !flags.contains(KeyboardFlags::DISAMBIGUATE) {
            return if release {
                Some(Vec::new())
            } else {
                key_to_bytes(name, key_char, modifiers, options)
            };
        }
    }

    let code = match functional {
        Some(code) => code,
        None => {
            let mut chars = key.chars();
            let (Some(c), None) = (chars.next(), chars.next()) else {
                return None;
            };
            Code {
                number: u32::from(c.to_lowercase().next().unwrap_or(c)),
                end: 'u',
            }
        }
    };

    let mut first = code.number.to_string();
    if flags.contains(KeyboardFlags::ALTERNATE_KEYS)
        && code.end == 'u'
        && modifiers.shift
        && let Some(shifted) = text.and_then(single_char)
        && u32::from(shifted) != code.number
    {
        first.push_str(&format!(":{}", u32::from(shifted)));
    }
    let event = match kind {
        KeyEventKind::Press => None,
        KeyEventKind::Repeat => Some(2),
        KeyEventKind::Release => Some(3),
    }
    .filter(|_| flags.contains(KeyboardFlags::EVENT_TYPES));
    let associated = (flags.contains(KeyboardFlags::ASSOCIATED_TEXT) && all && !release)
        .then_some(text)
        .flatten()
        .map(|text| {
            text.chars()
                .map(|c| u32::from(c).to_string())
                .collect::<Vec<_>>()
                .join(":")
        });

    let mut second = String::new();
    if held != 0 || event.is_some() || associated.is_some() {
        second = (held + 1).to_string();
        if let Some(event) = event {
            second.push_str(&format!(":{event}"));
        }
    }
    let mut out = String::from("\x1b[");
    let bare = second.is_empty() && code.number == 1 && code.end != 'u' && code.end != '~';
    if !bare {
        out.push_str(&first);
    }
    if !second.is_empty() {
        if bare {
            out.push('1');
        }
        out.push(';');
        out.push_str(&second);
    }
    if let Some(associated) = associated {
        out.push(';');
        out.push_str(&associated);
    }
    out.push(code.end);
    Some(out.into_bytes())
}

/// Shift 1, Alt 2, Ctrl 4, Super 8.
fn modifier_bits(modifiers: Modifiers) -> u32 {
    u32::from(modifiers.shift)
        | u32::from(modifiers.alt) << 1
        | u32::from(modifiers.control) << 2
        | u32::from(modifiers.platform) << 3
}

/// Keys that do not type text, and how the protocol names them.
fn functional_code(key: &str) -> Option<Code> {
    let u = |number| Code { number, end: 'u' };
    let tilde = |number| Code { number, end: '~' };
    let letter = |end| Code { number: 1, end };
    Some(match key {
        "escape" => u(27),
        "enter" => u(13),
        "tab" => u(9),
        "backspace" => u(127),
        "insert" => tilde(2),
        "delete" => tilde(3),
        "pageup" => tilde(5),
        "pagedown" => tilde(6),
        "up" => letter('A'),
        "down" => letter('B'),
        "right" => letter('C'),
        "left" => letter('D'),
        "home" => letter('H'),
        "end" => letter('F'),
        "f1" => letter('P'),
        "f2" => letter('Q'),
        "f3" => tilde(13),
        "f4" => letter('S'),
        "f5" => tilde(15),
        "f6" => tilde(17),
        "f7" => tilde(18),
        "f8" => tilde(19),
        "f9" => tilde(20),
        "f10" => tilde(21),
        "f11" => tilde(23),
        "f12" => tilde(24),
        _ => {
            let n: u32 = key.strip_prefix('f')?.parse().ok()?;
            // F13 to F35 live in the private use area.
            return (13..=35).contains(&n).then(|| u(57376 + n - 13));
        }
    })
}

fn is_text(text: &str) -> bool {
    !text.is_empty() && !text.chars().any(char::is_control)
}

fn single_char(text: &str) -> Option<char> {
    let mut chars = text.chars();
    let c = chars.next()?;
    chars.next().is_none().then_some(c)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DISAMBIGUATE: KeyboardFlags = KeyboardFlags::DISAMBIGUATE;

    fn mods(spec: &str) -> Modifiers {
        Modifiers {
            shift: spec.contains('s'),
            alt: spec.contains('a'),
            control: spec.contains('c'),
            ..Modifiers::default()
        }
    }

    fn encode(
        key: &str,
        key_char: Option<&str>,
        spec: &str,
        kind: KeyEventKind,
        flags: KeyboardFlags,
    ) -> Option<String> {
        kitty_key_bytes(
            key,
            key_char,
            mods(spec),
            kind,
            flags,
            KeyOptions {
                option_as_meta: true,
                ..KeyOptions::default()
            },
        )
        .map(|bytes| String::from_utf8(bytes).unwrap())
    }

    fn press(
        key: &str,
        key_char: Option<&str>,
        spec: &str,
        flags: KeyboardFlags,
    ) -> Option<String> {
        encode(key, key_char, spec, KeyEventKind::Press, flags)
    }

    #[test]
    fn disambiguate_reports_esc_and_modified_keys() {
        assert_eq!(press("escape", None, "", DISAMBIGUATE).unwrap(), "\x1b[27u");
        assert_eq!(press("a", None, "c", DISAMBIGUATE).unwrap(), "\x1b[97;5u");
        assert_eq!(
            press("a", Some("å"), "a", DISAMBIGUATE).unwrap(),
            "\x1b[97;3u"
        );
        assert_eq!(press("i", None, "cs", DISAMBIGUATE).unwrap(), "\x1b[105;6u");
        assert_eq!(
            press("enter", None, "c", DISAMBIGUATE).unwrap(),
            "\x1b[13;5u"
        );
        assert_eq!(
            press("space", None, "c", DISAMBIGUATE).unwrap(),
            "\x1b[32;5u"
        );
        assert_eq!(press("space", Some(" "), "", DISAMBIGUATE), None);
    }

    #[test]
    fn text_and_plain_enter_tab_backspace_stay_legacy() {
        assert_eq!(press("a", Some("a"), "", DISAMBIGUATE), None);
        assert_eq!(press("a", Some("A"), "s", DISAMBIGUATE), None);
        assert_eq!(press("enter", None, "", DISAMBIGUATE).unwrap(), "\r");
        assert_eq!(press("tab", None, "", DISAMBIGUATE).unwrap(), "\t");
        assert_eq!(press("backspace", None, "", DISAMBIGUATE).unwrap(), "\x7f");
    }

    #[test]
    fn functional_keys() {
        assert_eq!(press("up", None, "", DISAMBIGUATE).unwrap(), "\x1b[A");
        assert_eq!(press("up", None, "s", DISAMBIGUATE).unwrap(), "\x1b[1;2A");
        assert_eq!(press("f1", None, "", DISAMBIGUATE).unwrap(), "\x1b[P");
        assert_eq!(press("f3", None, "", DISAMBIGUATE).unwrap(), "\x1b[13~");
        assert_eq!(
            press("delete", None, "c", DISAMBIGUATE).unwrap(),
            "\x1b[3;5~"
        );
        assert_eq!(press("f13", None, "", DISAMBIGUATE).unwrap(), "\x1b[57376u");
    }

    #[test]
    fn all_keys_as_escape_codes_with_their_text() {
        let all = KeyboardFlags::DISAMBIGUATE | KeyboardFlags::ALL_KEYS;
        assert_eq!(press("a", Some("a"), "", all).unwrap(), "\x1b[97u");
        assert_eq!(press("enter", None, "", all).unwrap(), "\x1b[13u");
        assert_eq!(press("a", Some("A"), "s", all).unwrap(), "\x1b[97;2u");
        let more = all | KeyboardFlags::ALTERNATE_KEYS | KeyboardFlags::ASSOCIATED_TEXT;
        assert_eq!(
            press("a", Some("A"), "s", more).unwrap(),
            "\x1b[97:65;2;65u"
        );
        assert_eq!(press("a", Some("a"), "", more).unwrap(), "\x1b[97;1;97u");
    }

    #[test]
    fn event_types() {
        let flags = KeyboardFlags::DISAMBIGUATE | KeyboardFlags::EVENT_TYPES;
        let release = |key, spec| encode(key, None, spec, KeyEventKind::Release, flags);
        assert_eq!(release("escape", "").unwrap(), "\x1b[27;1:3u");
        assert_eq!(release("up", "").unwrap(), "\x1b[1;1:3A");
        assert_eq!(release("a", "c").unwrap(), "\x1b[97;5:3u");
        assert_eq!(
            encode("left", None, "", KeyEventKind::Repeat, flags).unwrap(),
            "\x1b[1;1:2D"
        );
        // Text and plain Enter have no release without all keys.
        assert_eq!(
            encode("a", Some("a"), "", KeyEventKind::Release, flags).unwrap(),
            ""
        );
        assert_eq!(release("enter", "").unwrap(), "");
        // Without event types, releases are not reported at all.
        assert_eq!(
            encode("escape", None, "", KeyEventKind::Release, DISAMBIGUATE).unwrap(),
            ""
        );
    }
}
