//! The checks of what a person gives for a preset's inputs, before anything is planned with it: a secret is given as a reference, what a URL is built from is a host name, so that the credential goes to no other host, and nothing in them is hidden from who reads them.

use std::collections::BTreeMap;

use super::openapi::is_hidden;
use super::preset_render::{PresetError, auth_templates, input_keys};
use crate::domain::types::SecretRef;
use crate::domain::types::preset::{Input, Preset, PresetSpec};

/// The inputs to plan with: `given`, a secret without the quotation marks it
/// was copied with.
pub fn check_inputs(
    preset: &Preset,
    given: &BTreeMap<String, String>,
) -> Result<BTreeMap<String, String>, PresetError> {
    let mut inputs = BTreeMap::new();
    for (key, value) in given {
        let input = preset.input(key).ok_or_else(|| PresetError::UnknownInput {
            id: preset.id.to_owned(),
            key: key.clone(),
            accepted: input_keys(preset).join(", "),
        })?;
        let hidden = value.chars().find(|c| is_hidden(*c)).map(|c| {
            let code = u32::from(c);
            format!(
                "it holds U+{code:04X}, a character that is not shown: type it again without it"
            )
        });
        let (value, problem) = if hidden.is_some() {
            (value.as_str(), hidden)
        } else if input.secret.is_some() {
            if is_literal_secret(value) {
                return Err(PresetError::LiteralSecret { key: key.clone() });
            }
            let value = without_quotes(value);
            (value, reference_problem(value))
        } else {
            (value.as_str(), host_problem(preset, input, value))
        };
        if let Some(why) = problem {
            return Err(PresetError::InputRefused {
                key: key.clone(),
                why,
            });
        }
        inputs.insert(key.clone(), value.to_owned());
    }
    Ok(inputs)
}

/// A secret itself, given where a reference to it belongs.
pub fn is_literal_secret(value: &str) -> bool {
    matches!(
        SecretRef::parse(without_quotes(value)),
        Ok(SecretRef::Literal(_))
    )
}

fn without_quotes(value: &str) -> &str {
    ['"', '\'']
        .iter()
        .find_map(|quote| value.strip_prefix(*quote)?.strip_suffix(*quote))
        .unwrap_or(value)
}

/// Why nothing can be read through the reference `value`.
fn reference_problem(value: &str) -> Option<String> {
    let parsed = match SecretRef::parse(value) {
        Ok(parsed) => parsed,
        Err(why) => return Some(why),
    };
    if value.contains('<') {
        return Some(
            "a name in <angle brackets> stands for one of your own: type that one".to_owned(),
        );
    }
    let SecretRef::OnePassword(reference) = parsed else {
        return None;
    };
    let parts: Vec<&str> = reference.split('/').skip(2).collect();
    (parts.len() < 3 || parts.contains(&"")).then(|| {
        "an op:// reference names a vault, an item and a field: op://<vault>/<item>/<field>"
            .to_owned()
    })
}

/// Why `value` cannot be the part of a host that a URL of `preset` leaves to
/// `input`: one name of it where the provider's own domain follows.
fn host_problem(preset: &Preset, input: &Input, value: &str) -> Option<String> {
    let place = format!("{{{}}}", input.key);
    let mut urls: Vec<&str> = auth_templates(&preset.auth.kind).collect();
    urls.push(preset.api.base_url);
    urls.extend(preset.api.spec.map(PresetSpec::value));
    urls.retain(|url| url.contains("://") && url.contains(&place));
    let is_one_name = urls.iter().any(|url| url.contains(&format!("{place}.")));
    let fits = |c: char| c.is_ascii_alphanumeric() || c == '-' || (c == '.' && !is_one_name);
    if urls.is_empty() || (!value.is_empty() && value.chars().all(fits)) {
        return None;
    }
    Some(format!(
        "{} takes letters, digits{} only: {}",
        input.key,
        if is_one_name { " and -" } else { ", - and ." },
        input.help
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::types::preset::find_preset;

    fn check(id: &str, key: &str, value: &str) -> Result<String, PresetError> {
        let given = [(key.to_owned(), value.to_owned())].into();
        check_inputs(find_preset(id).unwrap(), &given).map(|inputs| inputs[key].clone())
    }

    fn refusal(id: &str, key: &str, value: &str) -> String {
        match check(id, key, value) {
            Err(PresetError::InputRefused { key: refused, why }) if refused == key => why,
            other => panic!("{value}: {other:?}"),
        }
    }

    #[test]
    fn what_a_url_is_built_from_is_a_host_name() {
        for (id, key) in [("jira", "site"), ("zendesk", "subdomain")] {
            assert_eq!(check(id, key, "acme-2").unwrap(), "acme-2");
            for wrong in ["https://acme.example/", "acme.example", "evil/", "a b", ""] {
                let why = refusal(id, key, wrong);
                assert!(why.contains("letters, digits and - only"), "{why}");
                assert!(why.contains("such as acme for https://acme."), "{why}");
            }
        }
        assert_eq!(
            check("backlog", "host", "acme.backlog.jp").unwrap(),
            "acme.backlog.jp"
        );
        for wrong in ["https://acme.backlog.jp", "acme.backlog.jp/x", "a@b", "a:1"] {
            let why = refusal("backlog", "host", wrong);
            assert!(why.contains("such as example.backlog.com"), "{why}");
        }
        // It goes into no URL.
        assert_eq!(check("jira", "email", "a b/c").unwrap(), "a b/c");
    }

    /// What no screen shows would be written unseen.
    #[test]
    fn a_character_that_is_not_shown_is_refused() {
        for hidden in [
            '\u{200b}', '\u{202e}', '\u{2066}', '\u{feff}', '\u{ad}', '\n', '\t',
        ] {
            let name = format!("U+{:04X}", u32::from(hidden));
            for value in [format!("op://a/b/c{hidden}"), format!("{hidden}op://a/b/c")] {
                let why = refusal("github", "secret", &value);
                assert!(why.contains(&name), "{why}");
            }
            let why = refusal("jira", "email", &format!("me{hidden}@example.com"));
            assert!(why.contains(&name), "{why}");
        }
        assert_eq!(
            check("jira", "email", "日本@example.com").unwrap(),
            "日本@example.com"
        );
    }

    #[test]
    fn a_secret_itself_is_told_from_a_reference() {
        for literal in ["ghp_literal", "\"ghp_literal\""] {
            assert!(is_literal_secret(literal), "{literal}");
            let refused = check("github", "secret", literal);
            assert!(matches!(refused, Err(PresetError::LiteralSecret { .. })));
        }
        for reference in ["op://V/i/f", "'aws-ssm://dev/x'", "OP://V/i/f"] {
            assert!(!is_literal_secret(reference), "{reference}");
        }
    }

    #[test]
    fn a_reference_is_complete_and_loses_its_quotation_marks() {
        for whole in ["op://V/i/f", "op://V/i/section/f", "aws-ssm://dev/x"] {
            for quoted in [
                whole.to_owned(),
                format!("\"{whole}\""),
                format!("'{whole}'"),
            ] {
                assert_eq!(check("github", "secret", &quoted).unwrap(), whole);
            }
        }
        for incomplete in ["op://V/i", "op://V/i/", "op:///i/f", "op://"] {
            let why = refusal("github", "secret", incomplete);
            assert!(why.contains("a vault, an item and a field"), "{why}");
        }
        for placeholder in ["op://<vault>/i/f", "aws-ssm://<aws-profile>/x"] {
            let why = refusal("github", "secret", placeholder);
            assert!(why.contains("stands for one of your own"), "{why}");
        }
        for (mistyped, reason) in [
            ("OP://V/i/f", "unknown secret reference scheme \"OP://\""),
            ("aws-ssm://dev/x#k", "has no #<json-key>"),
        ] {
            let why = refusal("github", "secret", mistyped);
            assert!(why.contains(reason), "{why}");
        }
    }
}
