//! A failure as every screen shows it: the code, the message and the hint the command line prints for the same error, as the body of an error modal.

use ratatui::text::{Line, Span};

use super::theme;
use crate::shell::cli::client::safe_text;
use crate::shell::cli::error_code::ErrorCode;

/// The longest message a modal shows. The hint is below it, and a modal
/// taller than the terminal loses its last lines.
const MAX_MESSAGE_CHARS: usize = 480;

const HINT: &str = "hint: ";

/// `CODE: message`, then the hint on its own line.
pub fn describe(error: &anyhow::Error) -> String {
    let code = ErrorCode::classify(error);
    let mut text = format!("{code}: {error:#}");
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
    let mut shown: String = message.chars().take(MAX_MESSAGE_CHARS).collect();
    if shown.len() < message.len() {
        shown.push('…');
    }
    let mut lines: Vec<Line> = shown
        .lines()
        .map(|line| Line::from(safe_text(line)))
        .collect();
    if let Some(hint) = hint {
        lines.push(Line::default());
        lines.push(Line::from(vec![
            Span::styled(HINT, theme::key()),
            Span::raw(safe_text(hint)),
        ]));
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::api_error::ApiError;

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
        let lines = rendered(&format!(
            "DB_REJECTED: {}\nhint: check it",
            "é".repeat(5_000)
        ));
        assert_eq!(lines[0].chars().count(), MAX_MESSAGE_CHARS + 1);
        assert!(lines[0].ends_with('…'));
        assert_eq!(lines[2], "hint: check it");
    }

    #[test]
    fn a_control_character_of_a_remote_message_is_escaped() {
        assert_eq!(
            rendered("DB_REJECTED: a\u{1b}[2Jb"),
            ["DB_REJECTED: a\\u{1b}[2Jb"]
        );
    }
}
