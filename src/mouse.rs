use eframe::egui::Modifiers;
use vt100::{MouseProtocolEncoding as Encoding, MouseProtocolMode as Mode};

#[derive(Clone, Copy)]
pub enum Action {
    Press(u8),
    Release(u8),
    Motion(Option<u8>),
    Wheel(bool),
}
pub fn encode(
    mode: Mode,
    encoding: Encoding,
    action: Action,
    row: u16,
    col: u16,
    m: Modifiers,
) -> Option<Vec<u8>> {
    if mode == Mode::None || m.shift {
        return None;
    }
    let (mut button, release) = match action {
        Action::Press(button) => (button, false),
        Action::Release(button) if mode != Mode::Press => (button, true),
        Action::Motion(button)
            if mode == Mode::AnyMotion || mode == Mode::ButtonMotion && button.is_some() =>
        {
            (32 + button.unwrap_or(3), false)
        }
        Action::Wheel(up) => (if up { 64 } else { 65 }, false),
        _ => return None,
    };
    button += 8 * u8::from(m.alt) + 16 * u8::from(m.ctrl);
    if encoding == Encoding::Sgr {
        return Some(
            format!(
                "\x1b[<{button};{};{}{}",
                col + 1,
                row + 1,
                if release { 'm' } else { 'M' }
            )
            .into_bytes(),
        );
    }
    if release {
        button = (button & !3) | 3;
    }
    let mut bytes = b"\x1b[M".to_vec();
    for value in [
        u32::from(button) + 32,
        u32::from(col) + 33,
        u32::from(row) + 33,
    ] {
        if encoding == Encoding::Default {
            if value > 255 {
                return None;
            }
            bytes.push(value as u8);
        } else {
            let ch = char::from_u32(value)?;
            let mut buf = [0; 4];
            bytes.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
        }
    }
    Some(bytes)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sgr_mouse_has_one_based_coordinates_and_distinct_release() {
        assert_eq!(
            encode(
                Mode::PressRelease,
                Encoding::Sgr,
                Action::Press(0),
                2,
                8,
                Modifiers::NONE
            )
            .unwrap(),
            b"\x1b[<0;9;3M"
        );
        assert_eq!(
            encode(
                Mode::PressRelease,
                Encoding::Sgr,
                Action::Release(0),
                2,
                8,
                Modifiers::NONE
            )
            .unwrap(),
            b"\x1b[<0;9;3m"
        );
        assert!(
            encode(
                Mode::ButtonMotion,
                Encoding::Sgr,
                Action::Motion(None),
                2,
                8,
                Modifiers::NONE
            )
            .is_none()
        );
        assert!(
            encode(
                Mode::AnyMotion,
                Encoding::Sgr,
                Action::Press(0),
                2,
                8,
                Modifiers::SHIFT
            )
            .is_none()
        );
    }
}
