//! What the emulated terminal says when kurama asks it about itself: its
//! background color (OSC 11), what it is (DA1) and whether it is well (DSR),
//! in the order asked, as a real terminal answers. `Scenario::in_terminal` picks another terminal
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
    /// Light, behind a link slower than kurama waits for, which cuts the
    /// answers after every escape character.
    DistantLight,
    /// Light, behind such a link, with `q` typed before the answers arrive.
    DistantLightAfterQuit,
    /// Light, with these keys typed right before and right after its answer.
    LightWhileTyping(&'static str, &'static str),
    /// Dark, with a finger that glides on the trackpad while the mouse is
    /// released: the reports sent until then are still on their way.
    GlidingMouse,
}

/// The wheel turned down, as a terminal reports it.
const WHEEL_REPORT: &str = "\x1b[<65;40;12M";

impl TerminalKind {
    /// What a screen looks like in it.
    pub fn defaults(self) -> Defaults {
        match self {
            Self::Dark | Self::WithoutColors | Self::Silent | Self::GlidingMouse => Defaults {
                text: [0xD4; 3],
                ground: [0x1E; 3],
            },
            Self::Light
            | Self::DistantLight
            | Self::DistantLightAfterQuit
            | Self::LightWhileTyping(..) => Defaults {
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
        let end = match self {
            Self::DistantLight => "\x1b\\",
            _ => "\x07",
        };
        format!("\x1b]11;rgb:{red:02x}{red:02x}/{green:02x}{green:02x}/{blue:02x}{blue:02x}{end}")
    }
}

/// The answers the terminal owes since `take`.
pub struct TerminalReplies {
    kind: TerminalKind,
    owed: String,
    mouse_captured: bool,
}

impl TerminalReplies {
    pub fn new(kind: TerminalKind) -> Self {
        Self {
            kind,
            owed: String::new(),
            mouse_captured: false,
        }
    }

    /// What to write to the program, one piece after another, each after a
    /// wait. `mouse_captured` says whether it has the mouse now.
    pub fn take(&mut self, mouse_captured: bool) -> Vec<(Duration, String)> {
        let owed = std::mem::take(&mut self.owed);
        let released = std::mem::replace(&mut self.mouse_captured, mouse_captured);
        let wait = Duration::from_millis;
        match self.kind {
            TerminalKind::GlidingMouse if released && !mouse_captured => {
                let mut pieces = vec![(wait(8), WHEEL_REPORT.to_owned()); 10];
                pieces.push((Duration::ZERO, owed));
                pieces
            }
            _ if owed.is_empty() => Vec::new(),
            TerminalKind::DistantLight => std::iter::once(300)
                .chain(std::iter::repeat(10))
                .zip(owed.split_inclusive('\x1b'))
                .map(|(millis, piece)| (wait(millis), piece.to_owned()))
                .collect(),
            TerminalKind::DistantLightAfterQuit => {
                vec![(Duration::ZERO, "q".to_owned()), (wait(200), owed)]
            }
            _ => vec![(Duration::ZERO, owed)],
        }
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
        params: &[&[u16]],
        last: char,
    ) {
        if first.is_none()
            && last == 'n'
            && params == [[5].as_slice()]
            && self.kind != TerminalKind::Silent
        {
            self.owed.push_str("\x1b[0n");
        }
        if first.is_none() && last == 'c' && self.kind != TerminalKind::Silent {
            self.owed.push_str("\x1b[?62;22c");
            if let TerminalKind::LightWhileTyping(_, after) = self.kind {
                self.owed.push_str(after);
            }
        }
    }
}
