use eframe::egui::{Event, ImeEvent, Key, Modifiers};

/// Legacy xterm keyboard protocol. Text comes from the OS (including AltGr),
/// rather than being reconstructed from US physical key positions.
pub fn encode(
    event: Event,
    modifiers: Modifiers,
    application: bool,
    bracketed: bool,
) -> Option<Vec<u8>> {
    match event {
        Event::Copy => Some(vec![3]),
        Event::Cut => Some(vec![24]),
        Event::Text(text) => Some(meta(text.into_bytes(), modifiers.alt && !modifiers.ctrl)),
        Event::Ime(ImeEvent::Commit(text)) => Some(text.into_bytes()),
        Event::Paste(text) => {
            // Do not allow pasted escapes to end bracketed paste prematurely.
            let text = text
                .replace("\r\n", "\n")
                .replace('\r', "\n")
                .replace(['\x1b', '\0'], "");
            Some(if bracketed {
                format!("\x1b[200~{text}\x1b[201~").into_bytes()
            } else {
                text.replace('\n', "\r").into_bytes()
            })
        }
        Event::Key {
            key,
            pressed: true,
            modifiers,
            ..
        } => key_bytes(key, modifiers, application),
        _ => None,
    }
}

fn meta(mut bytes: Vec<u8>, alt: bool) -> Vec<u8> {
    if alt {
        bytes.insert(0, 0x1b);
    }
    bytes
}

fn key_bytes(key: Key, m: Modifiers, application: bool) -> Option<Vec<u8>> {
    if m.ctrl && !m.alt {
        let control = match key {
            Key::A => Some(1),
            Key::B => Some(2),
            Key::C => Some(3),
            Key::D => Some(4),
            Key::E => Some(5),
            Key::F => Some(6),
            Key::G => Some(7),
            Key::H => Some(8),
            Key::I => Some(9),
            Key::J => Some(10),
            Key::K => Some(11),
            Key::L => Some(12),
            Key::M => Some(13),
            Key::N => Some(14),
            Key::O => Some(15),
            Key::P => Some(16),
            Key::Q => Some(17),
            Key::R => Some(18),
            Key::S => Some(19),
            Key::T => Some(20),
            Key::U => Some(21),
            Key::V => Some(22),
            Key::W => Some(23),
            Key::X => Some(24),
            Key::Y => Some(25),
            Key::Z => Some(26),
            Key::Space => Some(0),
            Key::OpenBracket => Some(27),
            Key::Backslash => Some(28),
            Key::CloseBracket => Some(29),
            _ => None,
        };
        if let Some(c) = control {
            return Some(vec![c]);
        }
    }
    let modifier = 1 + u8::from(m.shift) + 2 * u8::from(m.alt) + 4 * u8::from(m.ctrl);
    let cursor = match key {
        Key::ArrowUp => Some('A'),
        Key::ArrowDown => Some('B'),
        Key::ArrowRight => Some('C'),
        Key::ArrowLeft => Some('D'),
        Key::Home => Some('H'),
        Key::End => Some('F'),
        Key::F1 => Some('P'),
        Key::F2 => Some('Q'),
        Key::F3 => Some('R'),
        Key::F4 => Some('S'),
        _ => None,
    };
    if let Some(c) = cursor {
        let seq = if modifier > 1 {
            format!("\x1b[1;{modifier}{c}")
        } else if application || matches!(key, Key::F1 | Key::F2 | Key::F3 | Key::F4) {
            format!("\x1bO{c}")
        } else {
            format!("\x1b[{c}")
        };
        return Some(seq.into_bytes());
    }
    let number = match key {
        Key::Insert => Some(2),
        Key::Delete => Some(3),
        Key::PageUp => Some(5),
        Key::PageDown => Some(6),
        Key::F5 => Some(15),
        Key::F6 => Some(17),
        Key::F7 => Some(18),
        Key::F8 => Some(19),
        Key::F9 => Some(20),
        Key::F10 => Some(21),
        Key::F11 => Some(23),
        Key::F12 => Some(24),
        _ => None,
    };
    if let Some(n) = number {
        return Some(
            if modifier > 1 {
                format!("\x1b[{n};{modifier}~")
            } else {
                format!("\x1b[{n}~")
            }
            .into_bytes(),
        );
    }
    let seq = match key {
        Key::Enter => "\r",
        Key::Backspace if m.ctrl => "\x08",
        Key::Backspace => "\x7f",
        Key::Escape => "\x1b",
        Key::Tab if m.shift => "\x1b[Z",
        Key::Tab => "\t",
        _ => return None,
    };
    Some(meta(seq.as_bytes().to_vec(), m.alt))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn key(key: Key, modifiers: Modifiers) -> Event {
        Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }
    }

    #[test]
    fn modified_cursor_and_application_cursor_are_distinct() {
        assert_eq!(
            encode(
                key(Key::ArrowLeft, Modifiers::CTRL),
                Modifiers::NONE,
                false,
                false
            )
            .unwrap(),
            b"\x1b[1;5D"
        );
        assert_eq!(
            encode(
                key(Key::ArrowUp, Modifiers::NONE),
                Modifiers::NONE,
                true,
                false
            )
            .unwrap(),
            b"\x1bOA"
        );
        assert_eq!(
            encode(
                key(Key::Delete, Modifiers::ALT),
                Modifiers::NONE,
                false,
                false
            )
            .unwrap(),
            b"\x1b[3;3~"
        );
    }
    #[test]
    fn altgr_and_ime_preserve_os_text() {
        assert_eq!(
            encode(
                Event::Text("@".into()),
                Modifiers {
                    ctrl: true,
                    alt: true,
                    ..Modifiers::NONE
                },
                false,
                false
            )
            .unwrap(),
            b"@"
        );
        assert_eq!(
            encode(Event::Text("b".into()), Modifiers::ALT, false, false).unwrap(),
            b"\x1bb"
        );
        assert_eq!(
            encode(
                Event::Ime(ImeEvent::Commit("日本語".into())),
                Modifiers::NONE,
                false,
                false
            )
            .unwrap(),
            "日本語".as_bytes()
        );
        assert!(
            encode(
                Event::Ime(ImeEvent::Preedit("未".into())),
                Modifiers::NONE,
                false,
                false
            )
            .is_none()
        );
    }
    #[test]
    fn paste_preserves_lines_and_cannot_inject_end_marker() {
        assert_eq!(
            encode(
                Event::Paste("a\r\nb\x1b[201~".into()),
                Modifiers::NONE,
                false,
                true
            )
            .unwrap(),
            b"\x1b[200~a\nb[201~\x1b[201~"
        );
        assert_eq!(
            encode(Event::Paste("a\nb".into()), Modifiers::NONE, false, false).unwrap(),
            b"a\rb"
        );
    }
    #[test]
    fn clipboard_events_and_control_keys_reach_shell() {
        assert_eq!(
            encode(Event::Copy, Modifiers::NONE, false, false),
            Some(vec![3])
        );
        assert_eq!(
            encode(key(Key::D, Modifiers::CTRL), Modifiers::NONE, false, false),
            Some(vec![4])
        );
        assert_eq!(
            encode(
                key(Key::Space, Modifiers::CTRL),
                Modifiers::NONE,
                false,
                false
            ),
            Some(vec![0])
        );
    }
}
