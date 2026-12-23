//! The key an escape sequence stands for, as crossterm reads it, which has
//! no function to ask.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

/// The key of a sequence that `ESC [` or `ESC O` starts, from its
/// `parameters` and its `last` byte.
pub fn sequence_key(parameters: &[u8], last: u8) -> Option<KeyEvent> {
    let mut numbers = parameters
        .split(|byte| *byte == b';')
        .map(|digits| std::str::from_utf8(digits).ok()?.parse::<u8>().ok());
    let number = numbers.next().flatten();
    let code = match (last, number) {
        // The Linux console's F1 to F5.
        (b'A'..=b'E', _) if parameters == b"[" => KeyCode::F(last - b'A' + 1),
        (b'A', _) => KeyCode::Up,
        (b'B', _) => KeyCode::Down,
        (b'C', _) => KeyCode::Right,
        (b'D', _) => KeyCode::Left,
        (b'H', _) | (b'~', Some(1 | 7)) => KeyCode::Home,
        (b'F', _) | (b'~', Some(4 | 8)) => KeyCode::End,
        (b'Z', _) => return Some(KeyEvent::new(KeyCode::BackTab, KeyModifiers::SHIFT)),
        (b'P'..=b'S', _) => KeyCode::F(last - b'P' + 1),
        (b'~', Some(2)) => KeyCode::Insert,
        (b'~', Some(3)) => KeyCode::Delete,
        (b'~', Some(5)) => KeyCode::PageUp,
        (b'~', Some(6)) => KeyCode::PageDown,
        (b'~', Some(number @ 11..=15)) => KeyCode::F(number - 10),
        (b'~', Some(number @ 17..=21)) => KeyCode::F(number - 11),
        (b'~', Some(number @ 23..=26)) => KeyCode::F(number - 12),
        (b'~', Some(number @ 28..=29)) => KeyCode::F(number - 15),
        (b'~', Some(number @ 31..=34)) => KeyCode::F(number - 17),
        _ => return None,
    };
    let held = numbers.next().flatten().unwrap_or(1).saturating_sub(1);
    let modifiers = [
        (1, KeyModifiers::SHIFT),
        (2, KeyModifiers::ALT),
        (4, KeyModifiers::CONTROL),
        (8, KeyModifiers::SUPER),
    ];
    let modifiers = modifiers
        .into_iter()
        .filter_map(|(bit, modifier)| (held & bit != 0).then_some(modifier))
        .collect();
    Some(KeyEvent::new(code, modifiers))
}
