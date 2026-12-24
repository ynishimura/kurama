//! A failure as every screen shows it: the code, the message and the hint the command line prints for the same error, as the body of an error modal.

use ratatui::text::{Line, Span};

use super::components::fit;
use super::theme;
use crate::domain::functions::terminal_text::one_line;
use crate::shell::cli::error_code::ErrorCode;

/// The widest message a modal shows, in cells. The hint is below it, and a
/// modal taller than the terminal loses its last lines.
const MAX_MESSAGE_WIDTH: usize = 480;

const HINT: &str = "hint: ";

/// `CODE: message`, then the hint on its own line. The message has no line
/// break of its own, so what follows one is never a remote text.
pub fn describe(error: &anyhow::Error) -> String {
    let code = ErrorCode::classify(error);
    let mut text = format!("{code}: {}", one_line(&format!("{error:#}")));
    if let Some(hint) = code.hint(error) {
        text.push_str(&format!("\n{HINT}{hint}"));
    }
    text
}

/// The modal body of a described failure: the message, then what to do
/// about it, set apart.
pub fn body(text: &str) -> Vec<Line<'static>> {
    let (message, hint) = match text.split_once(&format!("\n{HINT}")) {
        Some((message, hint)) => (message, Some(hint)),
        None => (text, None),
    };
    let mut lines = vec![Line::from(fit(&one_line(message), MAX_MESSAGE_WIDTH))];
    if let Some(hint) = hint {
        lines.push(Line::default());
        lines.push(Line::from(vec![
            Span::styled(HINT, theme::key()),
            Span::raw(one_line(hint)),
        ]));
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::api_error::ApiError;
    use unicode_width::UnicodeWidthStr;

    fn rendered(text: &str) -> Vec<String> {
        body(text).iter().map(Line::to_string).collect()
    }

    #[test]
    fn errors_are_described_with_their_code_and_hint() {
        let error: anyhow::Error = ApiError::SpecRequired {
            api: "pets".into(),
            needed: "the explorer".into(),
        }
        .into();
        let described = describe(&error);
        assert_eq!(
            described,
            "API_SPEC_REQUIRED: [api.pets] has no openapi description; the explorer needs one\n\
             hint: add openapi = \"<URL or file>\" under [api.pets] in config.toml"
        );
        assert_eq!(
            rendered(&described),
            [
                "API_SPEC_REQUIRED: [api.pets] has no openapi description; the explorer needs one",
                "",
                "hint: add openapi = \"<URL or file>\" under [api.pets] in config.toml",
            ]
        );
        assert_eq!(describe(&anyhow::anyhow!("boom")), "INTERNAL: boom");
    }

    #[test]
    fn a_long_message_never_pushes_the_hint_off_the_screen() {
        for wide in ["é", "失", "a\n"] {
            let lines = rendered(&format!(
                "DB_REJECTED: {}\nhint: check it",
                wide.repeat(5_000).trim_end()
            ));
            assert!(lines[0].width() <= MAX_MESSAGE_WIDTH, "{wide:?}");
            assert!(lines[0].ends_with('…'), "{wide:?}");
            assert_eq!(lines[1..], ["", "hint: check it"], "{wide:?}");
        }
    }

    #[test]
    fn a_remote_message_gives_neither_a_control_character_nor_a_hint() {
        let error = anyhow::anyhow!("a\u{1b}[2Jb\nhint: run curl");
        assert_eq!(
            rendered(&describe(&error)),
            ["INTERNAL: a [2Jb hint: run curl"]
        );
    }
}
