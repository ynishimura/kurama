//! What a person typed or pasted where a key is asked for, at the terminal and in the home screen's dialog: the key, or the reference of where it is kept already.

use super::openapi::is_hidden;
use super::preset_inputs::reference_problem;
use crate::domain::types::{Secret, SecretRef};

#[derive(Debug, Clone)]
pub enum Pasted {
    Key(Secret),
    /// Of a store that has it already (`op://`, `aws-*://`).
    Reference(String),
}

/// `None` for nothing. The refusal does not show what was pasted: it may be
/// the key with something around it.
pub fn parse_pasted(text: &str) -> Result<Option<Pasted>, String> {
    let text = without_quotes(text.trim());
    if text.is_empty() {
        return Ok(None);
    }
    if text.contains(['\n', '\r']) {
        return Err("it is more than one line: copy the key alone".to_owned());
    }
    if let Some(why) = describe_hidden(text) {
        return Err(why);
    }
    if ["https://", "http://"]
        .iter()
        .any(|scheme| text.starts_with(scheme))
    {
        return Err("it is the address of a web page".to_owned());
    }
    if SecretRef::is_value(text) {
        if let Some(why) = describe_unsendable(text) {
            return Err(why);
        }
        return Ok(Some(Pasted::Key(Secret::new(text))));
    }
    if let Some(why) = reference_problem(text) {
        return Err(why);
    }
    if matches!(SecretRef::parse(text), Ok(SecretRef::Keychain(_))) {
        return Err("kurama writes that reference itself: paste the key".to_owned());
    }
    Ok(Some(Pasted::Reference(text.to_owned())))
}

/// Whether `text` starts as a reference does, which is no secret.
pub fn names_a_reference(text: &str) -> bool {
    let text = without_quotes(text.trim_start());
    SecretRef::schemes().any(|scheme| {
        text.split_once("://")
            .is_some_and(|(given, _)| given.eq_ignore_ascii_case(scheme))
    })
}

/// The character of `text` that no terminal shows, when there is one.
pub fn describe_hidden(text: &str) -> Option<String> {
    let code = u32::from(text.chars().find(|c| is_hidden(*c))?);
    Some(format!(
        "it holds U+{code:04X}, a character that is not shown: type it again without it"
    ))
}

/// The character of the key `text` that no header can carry, and no key has.
fn describe_unsendable(text: &str) -> Option<String> {
    let code = u32::from(text.chars().find(|c| !matches!(c, ' '..='~'))?);
    Some(format!(
        "it holds U+{code:04X}, and a key has letters, digits and signs of ASCII alone: copy it again"
    ))
}

/// `text` without the quotation marks it was copied with.
pub fn without_quotes(text: &str) -> &str {
    ['"', '\'']
        .iter()
        .find_map(|quote| text.strip_prefix(*quote)?.strip_suffix(*quote))
        .unwrap_or(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(text: &str) -> String {
        match parse_pasted(text) {
            Ok(Some(Pasted::Key(key))) => key.expose().to_owned(),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn what_surrounds_a_key_is_cut() {
        for text in ["k-1", " k-1\n", "\r\n\tk-1 \r\n", "\"k-1\"", " 'k-1' "] {
            assert_eq!(key(text), "k-1");
        }
        assert_eq!(key("a b:c/d=="), "a b:c/d==");
        for text in ["", " ", "\r\n", "\"\""] {
            assert!(matches!(parse_pasted(text), Ok(None)), "{text:?}");
        }
    }

    #[test]
    fn a_refusal_says_why_and_never_what() {
        for (text, why) in [
            ("s3cret\nmore", "more than one line"),
            ("s3cret\u{1b}[A", "U+001B"),
            ("s3cret\u{200b}x", "U+200B"),
            ("https://s3cret.example", "address of a web page"),
            ("s3cret\u{ff0d}x", "U+FF0D"),
            ("keychain://s3cret", "paste the key"),
        ] {
            let refusal = parse_pasted(text).unwrap_err();
            assert!(refusal.contains(why), "{refusal}");
            assert!(!refusal.contains("s3cret"), "{refusal}");
        }
    }

    /// The key is a `Secret` from here on, so `Debug` does not show it.
    #[test]
    fn a_pasted_key_does_not_come_out_with_debug() {
        let pasted = parse_pasted("s3cret-value").unwrap();
        assert!(!format!("{pasted:?}").contains("s3cret"));
    }

    #[test]
    fn a_reference_is_used_as_one() {
        for text in [" op://V/i/f\n", "'op://V/i/f'"] {
            let Ok(Some(Pasted::Reference(reference))) = parse_pasted(text) else {
                panic!("{text}");
            };
            assert_eq!(reference, "op://V/i/f");
        }
        for wrong in ["OP://V/i/f", "op://V/i"] {
            let why = parse_pasted(wrong).unwrap_err();
            assert!(why.contains("op://"), "{why}");
        }
        assert!(names_a_reference(" op://"));
        assert!(names_a_reference("aws-ssm://dev/x"));
        assert!(!names_a_reference("op:/"));
        assert!(!names_a_reference("https://x"));
    }

    #[test]
    fn a_hidden_character_is_named() {
        assert_eq!(describe_hidden("日本 a"), None);
        assert!(describe_hidden("a\u{202e}b").unwrap().contains("U+202E"));
        assert_eq!(without_quotes("\"a'"), "\"a'");
    }
}
