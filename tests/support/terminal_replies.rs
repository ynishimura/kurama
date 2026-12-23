//! What the emulated terminal says when kurama asks it about itself: its
//! background color (OSC 11) and what it is (DA1), in the order asked, as a
//! real terminal answers. `Scenario::in_terminal` picks another terminal
//! than the default dark one.

use std::time::Duration;

use super::png::Defaults;

/// A terminal, by what it answers.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum TerminalKind {
    #[default]
    Dark,
    Light,
    /// Knows no color question, and answers the DA1 request behind it.
    WithoutColors,
    /// Answers nothing.
    Silent,
    /// Light, behind a link slower than kurama waits for.
    DistantLight,
    /// Light, with these keys typed right before and right after its answer.
    LightWhileTyping(&'static str, &'static str),
}

impl TerminalKind {
    /// What a screen looks like in it.
    pub fn defaults(self) -> Defaults {
        match self {
            Self::Dark | Self::WithoutColors | Self::Silent => Defaults {
                text: [0xD4; 3],
                ground: [0x1E; 3],
            },
            Self::Light | Self::DistantLight | Self::LightWhileTyping(..) => Defaults {
                text: [0x33; 3],
                ground: [0xFD, 0xF6, 0xE3],
            },
        }
    }

    fn color_answer(self) -> String {
        if matches!(self, Self::WithoutColors | Self::Silent) {
            return String::new();
        }
        let [red, green, blue] = self.defaults().ground;
        format!("\x1b]11;rgb:{red:02x}{red:02x}/{green:02x}{green:02x}/{blue:02x}{blue:02x}\x07")
    }
}

/// The answers the terminal owes since `take`.
pub struct TerminalReplies {
    kind: TerminalKind,
    owed: String,
}

impl TerminalReplies {
    pub fn new(kind: TerminalKind) -> Self {
        Self {
            kind,
            owed: String::new(),
        }
    }

    /// What to write to the program, and how long it travels.
    pub fn take(&mut self) -> Option<(String, Duration)> {
        if self.owed.is_empty() {
            return None;
        }
        let delay = match self.kind {
            TerminalKind::DistantLight => Duration::from_millis(400),
            _ => Duration::ZERO,
        };
        Some((std::mem::take(&mut self.owed), delay))
    }
}

impl vt100::Callbacks for TerminalReplies {
    fn unhandled_osc(&mut self, _: &mut vt100::Screen, params: &[&[u8]]) {
        if params == [b"11".as_slice(), b"?"] {
            if let TerminalKind::LightWhileTyping(before, _) = self.kind {
                self.owed.push_str(before);
            }
            self.owed.push_str(&self.kind.color_answer());
        }
    }

    fn unhandled_csi(
        &mut self,
        _: &mut vt100::Screen,
        first: Option<u8>,
        _: Option<u8>,
        _: &[&[u16]],
        last: char,
    ) {
        if first.is_none() && last == 'c' && self.kind != TerminalKind::Silent {
            self.owed.push_str("\x1b[?62;22c");
            if let TerminalKind::LightWhileTyping(_, after) = self.kind {
                self.owed.push_str(after);
            }
        }
    }
}
