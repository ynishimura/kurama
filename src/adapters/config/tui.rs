//! `[tui]`: how the screens use the terminal.
//!
//! ```toml
//! [tui]
//! mouse = false # leave the mouse to the terminal, to select text with it
//! ```

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TuiConfig {
    /// The wheel and the clicks reach the screens instead of the terminal.
    pub mouse: bool,
}

impl Default for TuiConfig {
    fn default() -> Self {
        Self { mouse: true }
    }
}

#[cfg(test)]
mod tests {
    use super::super::Config;

    #[test]
    fn the_mouse_is_captured_unless_the_section_says_otherwise() {
        for (text, mouse) in [
            ("", true),
            ("[tui]\n", true),
            ("[tui]\nmouse = true\n", true),
            ("[tui]\nmouse = false\n", false),
        ] {
            assert_eq!(Config::parse(text).unwrap().tui.mouse, mouse, "{text:?}");
        }
        assert!(Config::parse("[tui]\nmose = false\n").is_err());
    }
}
