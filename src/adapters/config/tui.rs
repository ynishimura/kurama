//! `[tui]`: how the screens use the terminal, and who answers a question to an AI.
//!
//! ```toml
//! [tui]
//! mouse = false # leave the mouse to the terminal, to select text with it
//! ask = "claude" # ask this one first; "copy" asks none
//! ask = ["llm", "-m", "gpt-5"] # reads the prompt on stdin and prints the answer
//! ```

use std::fmt;

use serde::de::value::SeqAccessDeserializer;
use serde::de::{Error, IntoDeserializer, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TuiConfig {
    /// The wheel and the clicks reach the screens instead of the terminal.
    pub mouse: bool,
    pub ask: Option<AskConfig>,
}

impl Default for TuiConfig {
    fn default() -> Self {
        Self {
            mouse: true,
            ask: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum AskConfig {
    Named(AskName),
    /// A program of the person and its arguments, which is the only one asked.
    Command(Vec<String>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AskName {
    Ollama,
    Claude,
    Codex,
    /// No AI is looked for: the question goes to the clipboard.
    Copy,
}

impl<'de> Deserialize<'de> for AskConfig {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct NameOrCommand;

        impl<'de> Visitor<'de> for NameOrCommand {
            type Value = AskConfig;

            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("\"ollama\", \"claude\", \"codex\", \"copy\" or the words of a command")
            }

            fn visit_str<E: Error>(self, name: &str) -> Result<AskConfig, E> {
                AskName::deserialize(name.into_deserializer()).map(AskConfig::Named)
            }

            fn visit_seq<A: SeqAccess<'de>>(self, words: A) -> Result<AskConfig, A::Error> {
                let words = Vec::<String>::deserialize(SeqAccessDeserializer::new(words))?;
                match words.is_empty() {
                    true => Err(A::Error::invalid_length(0, &self)),
                    false => Ok(AskConfig::Command(words)),
                }
            }
        }

        deserializer.deserialize_any(NameOrCommand)
    }
}

#[cfg(test)]
mod tests {
    use super::super::Config;
    use super::*;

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

    #[test]
    fn ask_is_the_name_of_an_ai_or_a_command() {
        let read = |value: &str| Config::parse(&format!("[tui]\nask = {value}\n"));
        let command = |words: &[&str]| {
            AskConfig::Command(words.iter().map(|word| (*word).to_owned()).collect())
        };
        assert_eq!(Config::parse("[tui]\n").unwrap().tui.ask, None);
        for (value, ask) in [
            (r#""ollama""#, AskConfig::Named(AskName::Ollama)),
            (r#""claude""#, AskConfig::Named(AskName::Claude)),
            (r#""codex""#, AskConfig::Named(AskName::Codex)),
            (r#""copy""#, AskConfig::Named(AskName::Copy)),
            (r#"["llm"]"#, command(&["llm"])),
            (
                r#"["/opt/ask", "-m", "x y"]"#,
                command(&["/opt/ask", "-m", "x y"]),
            ),
        ] {
            let config = read(value).unwrap();
            assert_eq!(config.tui.ask, Some(ask));
            // As `kurama config show` prints it.
            let shown = serde_json::to_string(&config.tui.ask).unwrap();
            assert_eq!(shown.replace(',', ", "), value);
        }
        for (value, why) in [
            (r#""llm""#, "unknown variant, expected one of `ollama`"),
            ("[]", "the words of a command"),
            ("true", "the words of a command"),
            ("[1]", "expected a string"),
        ] {
            let error = format!("{:#}", read(value).unwrap_err());
            assert!(error.contains(why), "{value}: {error}");
        }
    }
}
