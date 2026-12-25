//! `--jq`: run a jq filter on a JSON value, in process, through jaq.

use std::sync::atomic::{AtomicBool, Ordering};

use jaq_core::load::{self, Arena, File, Loader};
use jaq_core::{Compiler, Ctx, Filter, Vars, compile, data};
use jaq_json::{Val, read};

/// A filter that compiled and did not work on the JSON it was given.
#[derive(Debug, thiserror::Error)]
#[error("jq: {0}")]
pub struct JqFailed(pub String);

/// A response body parsed once for repeated jq previews.
pub struct ParsedInput {
    value: Val,
}

/// Convert a JSON value to jaq's input representation once.
pub fn parse_input(input: &serde_json::Value) -> Result<ParsedInput, String> {
    parse_json(&serde_json::to_vec(input).map_err(|error| error.to_string())?)
}

/// Read JSON text as it stands, so a number keeps every digit it has.
fn parse_json(text: &[u8]) -> Result<ParsedInput, String> {
    let value = read::parse_single(text).map_err(|error| format!("input: {error}"))?;
    Ok(ParsedInput { value })
}

/// Whether `filter` is one, before anything is read, sent or run for it.
pub fn check_filter(filter: &str) -> Result<(), String> {
    compile_filter(filter).map(drop)
}

/// Every output of `filter` on JSON text, one line each, as `apply_filter`.
pub fn filter_json(filter: &str, text: &[u8]) -> Result<Vec<String>, JqFailed> {
    parse_json(text)
        .and_then(|input| apply_filter_parsed(filter, &input, None))
        .map_err(JqFailed)
}

/// Every output of `filter` on `input`, one line each: strings raw, other
/// values as compact JSON (like `jq -r` for strings and `jq -c` otherwise).
pub fn apply_filter(
    filter: &str,
    input: &serde_json::Value,
    max_outputs: Option<usize>,
) -> Result<Vec<String>, String> {
    let input = parse_input(input)?;
    apply_filter_parsed(filter, &input, max_outputs)
}

/// Run a filter against an already parsed input value.
pub fn apply_filter_parsed(
    filter: &str,
    input: &ParsedInput,
    max_outputs: Option<usize>,
) -> Result<Vec<String>, String> {
    run_filter(filter, input, max_outputs, &AtomicBool::new(false))
}

/// Every output of `filter` on `input`, ending early once `stop` is raised:
/// the flag is read between outputs, so an endless filter ends when it is
/// set, while one computing a single output runs to its end.
pub fn apply_filter_until(
    filter: &str,
    input: &serde_json::Value,
    stop: &AtomicBool,
) -> Result<Vec<String>, String> {
    run_filter(filter, &parse_input(input)?, None, stop)
}

fn compile_filter(filter: &str) -> Result<Filter<data::JustLut<Val>>, String> {
    let program = File {
        code: filter,
        path: (),
    };
    let defs = jaq_core::defs()
        .chain(jaq_std::defs())
        .chain(jaq_json::defs())
        .chain(row_formats());
    let funs = jaq_core::funs()
        .chain(jaq_std::funs())
        .chain(jaq_json::funs());
    let loader = Loader::new(defs);
    let arena = Arena::default();
    let modules = loader.load(&arena, program).map_err(|errors| {
        format!(
            "invalid jq filter {filter:?}: {}",
            describe_load_errors(errors)
        )
    })?;
    Compiler::default()
        .with_funs(funs)
        .compile(modules)
        .map_err(|errors| {
            format!(
                "invalid jq filter {filter:?}: {}",
                describe_compile_errors(errors)
            )
        })
}

/// `@csv` and `@tsv`.
fn row_formats() -> impl Iterator<Item = load::parse::Def<&'static str>> {
    load::parse(include_str!("jq_formats.jq"), |parser| parser.defs())
        .expect("the definitions parse")
        .into_iter()
}

fn run_filter(
    filter: &str,
    input: &ParsedInput,
    max_outputs: Option<usize>,
    stop: &AtomicBool,
) -> Result<Vec<String>, String> {
    let compiled = compile_filter(filter)?;
    let ctx = Ctx::<data::JustLut<Val>>::new(&compiled.lut, Vars::new([]));
    compiled
        .id
        .run((ctx, input.value.clone()))
        .take(max_outputs.unwrap_or(usize::MAX))
        .take_while(|_| !stop.load(Ordering::Relaxed))
        .map(|result| match result {
            Ok(Val::TStr(text)) => Ok(String::from_utf8_lossy(text.as_ref()).into_owned()),
            Ok(value) => Ok(value.to_string()),
            Err(exception) => Err(match exception.get_err() {
                Ok(error) => describe_failure(&error.to_string()),
                // The end of the filter, never of kurama: the command has a
                // last step to take, and a call to record.
                Err(_) => {
                    "halt and halt_error do not work here; end with empty or error".to_owned()
                }
            }),
        })
        .collect()
}

/// What a filter failed at, with the kinds of the values and never a value: one
/// can be a token or a cell of a row, and stderr is what gets logged.
fn describe_failure(error: &str) -> String {
    if let Some(values) = error.strip_prefix("cannot index ") {
        format!(
            "{} cannot be indexed with {}",
            first_kind(values),
            last_kind(values)
        )
    } else if let Some((value, kind)) = error
        .strip_prefix("cannot use ")
        .and_then(|rest| rest.rsplit_once(" as "))
    {
        format!("{} is not {kind}", first_kind(value))
    } else if let Some(values) = error.strip_prefix("cannot calculate ") {
        format!(
            "cannot calculate with {} and {}",
            first_kind(values),
            last_kind(values)
        )
    } else if error.starts_with("invalid path expression") {
        "this is no path to assign to or to delete".to_owned()
    } else if error.starts_with("\"cannot parse ") {
        "a text does not parse as what the filter reads it as".to_owned()
    } else if error.starts_with("\"invalid regex") {
        "a regular expression or its flags do not parse".to_owned()
    } else if error.trim_matches('"') == NO_ROW {
        NO_ROW.to_owned()
    } else {
        "the filter raised an error".to_owned()
    }
}

/// The one error of `jq_formats.jq`.
const NO_ROW: &str = "@csv and @tsv take an array of strings, numbers, booleans and nulls";

fn first_kind(json: &str) -> &'static str {
    match json.as_bytes().first() {
        Some(b'{') => "an object",
        Some(b'[') => "an array",
        Some(b'"') => "a string",
        Some(b'n') => "null",
        Some(b't' | b'f') => "a boolean",
        _ => "a number",
    }
}

fn last_kind(json: &str) -> &'static str {
    match json.as_bytes().last() {
        Some(b'}') => "an object",
        Some(b']') => "an array",
        Some(b'"') => "a string",
        Some(b'l') => "null",
        Some(b'e') => "a boolean",
        _ => "a number",
    }
}

/// jaq's load errors only derive `Debug`; say what was expected and where.
fn describe_load_errors(errors: load::Errors<&str, ()>) -> String {
    let mut parts = Vec::new();
    for (_, error) in errors {
        match error {
            load::Error::Io(failures) => {
                parts.extend(failures.into_iter().map(|(path, e)| format!("{path}: {e}")))
            }
            load::Error::Lex(failures) => parts.extend(
                failures
                    .into_iter()
                    .map(|(expect, at)| format!("expected {} {}", expect.as_str(), location(at))),
            ),
            load::Error::Parse(failures) => parts.extend(
                failures
                    .into_iter()
                    .map(|(expect, at)| format!("expected {} {}", expect.as_str(), location(at))),
            ),
        }
    }
    parts.join("; ")
}

fn describe_compile_errors(errors: compile::Errors<&str, ()>) -> String {
    errors
        .into_iter()
        .flat_map(|(_, failures)| failures)
        .map(|(name, undefined)| format!("undefined {} {name}", undefined.as_str()))
        .collect::<Vec<_>>()
        .join("; ")
}

fn location(at: &str) -> String {
    if at.is_empty() {
        "at the end of the filter".to_string()
    } else {
        format!("at {at:?}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strings_are_raw_and_other_values_are_json() {
        let input = serde_json::json!({"login": "octocat", "id": 1, "tags": ["a", "b"]});
        assert_eq!(apply_filter(".login", &input, None).unwrap(), ["octocat"]);
        assert_eq!(apply_filter(".id", &input, None).unwrap(), ["1"]);
        assert_eq!(
            apply_filter(".tags", &input, None).unwrap(),
            ["[\"a\",\"b\"]"]
        );
        assert_eq!(apply_filter(".tags[]", &input, None).unwrap(), ["a", "b"]);
        assert_eq!(
            apply_filter("{name: .login}", &input, None).unwrap(),
            ["{\"name\":\"octocat\"}"]
        );
        assert_eq!(apply_filter(".missing", &input, None).unwrap(), ["null"]);
    }

    #[test]
    fn standard_library_filters_are_available() {
        let input = serde_json::json!([3, 1, 2]);
        assert_eq!(
            apply_filter("sort | map(. * 2)", &input, None).unwrap(),
            ["[2,4,6]"]
        );
        assert_eq!(apply_filter("length", &input, None).unwrap(), ["3"]);
    }

    #[test]
    fn a_row_is_written_as_csv_or_tsv() {
        let input = serde_json::json!([1.5, "a\"b", null, true, "c\\d\te\nf"]);
        assert_eq!(
            apply_filter("@csv", &input, None).unwrap(),
            ["1.5,\"a\"\"b\",,true,\"c\\d\te\nf\""]
        );
        assert_eq!(
            apply_filter("@tsv", &input, None).unwrap(),
            ["1.5\ta\"b\t\ttrue\tc\\\\d\\te\\nf"]
        );
        for filter in ["@csv", "[[1]] | @tsv"] {
            let error = apply_filter(filter, &serde_json::json!("x"), None).unwrap_err();
            assert_eq!(error, NO_ROW);
        }
    }

    #[test]
    fn json_text_keeps_the_digits_of_a_number() {
        let text = br#"{"id": 12345678901234567890123, "sum": 0.10000000000000000000000000001}"#;
        assert_eq!(
            filter_json(".id, .sum", text).unwrap(),
            ["12345678901234567890123", "0.10000000000000000000000000001"]
        );
        assert!(filter_json(".", b"<html>").is_err());
    }

    #[test]
    fn a_failure_names_kinds_and_no_value() {
        let input = serde_json::json!({
            "token": "SECRET", "rows": [["SECRET", 5, null, true]], "at": {"SECRET": 1}
        });
        for (filter, says) in [
            (".token[]", "a string is not iterable"),
            (".token.x", "a string cannot be indexed with a string"),
            (".rows.name", "an array cannot be indexed with a string"),
            (
                ".rows[0][0] - 1",
                "cannot calculate with a string and a number",
            ),
            (".at * null", "cannot calculate with an object and null"),
            (
                ".rows[0][3] - .at",
                "cannot calculate with a boolean and an object",
            ),
            ("(.token | ascii_downcase) = 1", "this is no path"),
            ("error(.token)", "the filter raised an error"),
            (".token | fromjson", "a text does not parse"),
            (".token | tonumber", "a text does not parse"),
            (".token | test(\"[\" + .)", "a regular expression"),
        ] {
            let error = apply_filter(filter, &input, None).unwrap_err();
            assert!(error.contains(says), "{filter}: {error}");
            assert!(
                !error.to_lowercase().contains("secret"),
                "{filter}: {error}"
            );
        }
    }

    #[test]
    fn a_filter_that_halts_fails_and_ends_nothing() {
        for filter in ["halt", "1, halt", "halt(3)", "\"SECRET\" | halt_error"] {
            let error = apply_filter(filter, &serde_json::json!(1), None).unwrap_err();
            assert!(
                error.contains("halt_error do not work"),
                "{filter}: {error}"
            );
            assert!(!error.contains("SECRET"), "{filter}: {error}");
        }
    }

    #[test]
    fn a_filter_is_checked_without_an_input() {
        assert_eq!(
            check_filter(".rows[] | select(.[1] > 5) # a comment"),
            Ok(())
        );
        assert!(
            check_filter(".[")
                .unwrap_err()
                .contains("invalid jq filter")
        );
    }

    #[test]
    fn filter_and_runtime_errors_are_reported_in_words() {
        let input = serde_json::json!({"a": 1});
        let unterminated = apply_filter(".[", &input, None).unwrap_err();
        assert!(
            unterminated.starts_with("invalid jq filter \".[\": expected ")
                && unterminated.ends_with("at the end of the filter")
                && !unterminated.contains("File {"),
            "{unterminated}"
        );
        let undefined = apply_filter("nosuchfilter", &input, None).unwrap_err();
        assert_eq!(
            undefined,
            "invalid jq filter \"nosuchfilter\": undefined filter nosuchfilter"
        );
    }
}

#[cfg(test)]
mod preview_tests {
    use super::*;
    use crate::domain::functions::jq_completion::examples;
    use crate::domain::types::json_shape::JsonShape;

    #[test]
    fn a_raised_stop_flag_ends_an_endless_filter() {
        let stop = std::sync::atomic::AtomicBool::new(true);
        let input = serde_json::json!(1);
        assert!(
            apply_filter_until("repeat(.)", &input, &stop)
                .unwrap()
                .is_empty()
        );
        let running = std::sync::atomic::AtomicBool::new(false);
        assert_eq!(apply_filter_until(".", &input, &running).unwrap(), ["1"]);
    }

    #[test]
    fn jq_preview_limits_outputs_using_the_same_evaluator_as_apply() {
        let input = serde_json::json!({});
        assert_eq!(
            apply_filter("range(0; 6)", &input, Some(4)).unwrap(),
            ["0", "1", "2", "3"]
        );
        assert_eq!(apply_filter("range(0; 6)", &input, None).unwrap().len(), 6);
    }

    #[test]
    fn jq_examples_run_on_the_response_that_produced_them() {
        for input in [
            serde_json::json!({"content": [{"id": 7, "name": "日本語", "enabled": true}]}),
            serde_json::json!([{"weird.key": "a", "with space": false}]),
            serde_json::json!({"id": 1, "name": "Rex"}),
            serde_json::json!([]),
            serde_json::json!(null),
        ] {
            for example in examples(&JsonShape::from_value(&input)) {
                assert!(
                    apply_filter(&example.filter, &input, None).is_ok(),
                    "{} on {input}",
                    example.filter
                );
            }
        }
    }
}
