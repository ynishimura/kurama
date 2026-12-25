//! The mouse of the emulated terminal: it reports clicks and the wheel to
//! the program, in the form it asked for, only while the program asks.

use vt100::{MouseProtocolEncoding, MouseProtocolMode};

use super::Tui;

/// What a terminal reports of the mouse, as the button number of its SGR
/// report.
#[derive(Debug, Clone, Copy)]
pub enum Mouse {
    Click = 0,
    WheelUp = 64,
    WheelDown = 65,
}

const CAPTURE: &str = "\x1b[?1000h";
const RELEASE: &str = "\x1b[?1000l";

impl Tui {
    /// Use the mouse over the first `text` on the screen and wait for the
    /// screen to react.
    pub fn mouse(&mut self, mouse: Mouse, text: &str) -> &mut Self {
        let Some(report) = self.mouse_report(mouse, text) else {
            return self.expect_text(text);
        };
        if self.reports_the_mouse() {
            self.write_keys(report.as_bytes());
        }
        self
    }

    /// What a terminal reports of the mouse over the first `text` on the
    /// screen.
    pub fn mouse_report(&self, mouse: Mouse, text: &str) -> Option<String> {
        let (row, column) = self.find_text(text)?;
        let at = format!("{};{};{}", mouse as u8, column + 1, row + 1);
        let release = match mouse {
            Mouse::Click => format!("\x1b[<{at}m"),
            Mouse::WheelUp | Mouse::WheelDown => String::new(),
        };
        Some(format!("\x1b[<{at}M{release}"))
    }

    /// Clicks and the wheel go to the program instead of selecting text.
    pub(super) fn reports_the_mouse(&self) -> bool {
        let parser = self.parser.lock().unwrap();
        let screen = parser.screen();
        screen.mouse_protocol_mode() != MouseProtocolMode::None
            && screen.mouse_protocol_encoding() == MouseProtocolEncoding::Sgr
    }

    /// The program took the mouse and gave it back in these steps so far.
    pub fn expect_mouse_captures(&mut self, steps: &[bool]) -> &mut Self {
        let output = String::from_utf8_lossy(&self.raw_output()).into_owned();
        let mut switches: Vec<(usize, bool)> = [(CAPTURE, true), (RELEASE, false)]
            .into_iter()
            .flat_map(|(sequence, captured)| {
                output
                    .match_indices(sequence)
                    .map(move |(at, _)| (at, captured))
            })
            .collect();
        switches.sort_unstable();
        let taken: Vec<bool> = switches.into_iter().map(|(_, captured)| captured).collect();
        self.check(
            &format!("the mouse is captured in the steps {steps:?}"),
            taken == steps,
            format!("{taken:?}"),
        )
    }
}
