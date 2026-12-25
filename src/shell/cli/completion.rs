//! Connect clap's completion callbacks to silent adapters and reparse the completed argv prefix.

use std::ffi::{OsStr, OsString};

use clap::{Command, ValueHint};
use clap_complete::engine::{ArgValueCandidates, ArgValueCompleter, CompletionCandidate};

use super::args::build_command;
use crate::adapters::completion;
use crate::adapters::completion_protocol::{CONTINUE_WORD, DIRECTORIES, FILES};
use crate::domain::functions::completion_candidates::{self, Candidate, ProfileScope};
use crate::domain::functions::jq_completion;
use crate::domain::functions::operation_lookup::{
    OperationTarget, find_operation, parse_operation_target,
};
use crate::domain::types::api_spec::{ApiSpec, Operation};
use crate::domain::types::json_shape::JsonShape;

/// The command line as a shell completes it.
pub fn build_completed_command() -> Command {
    leave_paths_to_the_shell(build_command())
}

/// An argument that takes a path offers the names it has, or else has the
/// shell complete the word.
fn leave_paths_to_the_shell(command: Command) -> Command {
    command
        .mut_args(|arg| {
            let paths = match arg.get_value_hint() {
                ValueHint::AnyPath | ValueHint::FilePath => FILES,
                ValueHint::DirPath => DIRECTORIES,
                _ => return arg,
            };
            let names = arg.get::<ArgValueCandidates>().cloned();
            arg.add(ArgValueCompleter::new(move |word: &OsStr| {
                let word = word.as_encoded_bytes();
                let mut offered = names.as_ref().map_or_else(Vec::new, |n| n.candidates());
                offered.retain(|name| name.get_value().as_encoded_bytes().starts_with(word));
                // A dash begins an option, which clap offers.
                if offered.is_empty() && !word.starts_with(b"-") {
                    offered.push(CompletionCandidate::new(paths));
                }
                offered
            }))
        })
        .mut_subcommands(leave_paths_to_the_shell)
}

fn candidates(values: Vec<Candidate>) -> Vec<CompletionCandidate> {
    values
        .into_iter()
        .map(|candidate| {
            CompletionCandidate::new(candidate.value).help(Some(candidate.help.into()))
        })
        .collect()
}

pub fn profiles(scope: ProfileScope) -> Vec<CompletionCandidate> {
    candidates(completion::profiles(scope))
}

pub fn databases() -> Vec<CompletionCandidate> {
    candidates(completion::databases())
}

pub fn workspaces() -> Vec<CompletionCandidate> {
    candidates(completion::workspaces())
}

/// The first argument of `kurama s3`. It is TARGET, which nothing completes,
/// when `--aws-profile` names what signs.
pub fn s3_connections() -> Vec<CompletionCandidate> {
    if names_aws_profile(std::env::args_os()) {
        return Vec::new();
    }
    candidates(completion::s3_connections())
}

fn names_aws_profile(mut words: impl Iterator<Item = OsString>) -> bool {
    words.any(|word| {
        word.to_str()
            .is_some_and(|word| word.split('=').next() == Some("--aws-profile"))
    })
}

pub fn config_sections() -> Vec<CompletionCandidate> {
    candidates(completion::config_sections())
}

pub fn config_keys() -> Vec<CompletionCandidate> {
    candidates(completion::config_keys())
}

pub fn apis() -> Vec<CompletionCandidate> {
    candidates(completion::apis())
}

pub fn operations() -> Vec<CompletionCandidate> {
    let Some(context) = read_completion_context() else {
        return Vec::new();
    };
    completion::read_api_spec(&context.api)
        .map(|spec| candidates(completion_candidates::operation_candidates(&spec)))
        .unwrap_or_default()
}

pub fn http_methods() -> Vec<CompletionCandidate> {
    candidates(completion_candidates::http_method_candidates())
}

pub fn parameters(current: &OsStr) -> Vec<CompletionCandidate> {
    let (
        Some(current),
        Some(ApiContext {
            api,
            target: Some(target),
            given,
            method: _,
            has_body: _,
            include: _,
        }),
    ) = (current.to_str(), read_completion_context())
    else {
        return Vec::new();
    };
    let Some(spec) = completion::read_api_spec(&api) else {
        return Vec::new();
    };
    let Some(operation) = find_operation(&spec, &target) else {
        return Vec::new();
    };
    let values = if let Some((name, _)) = current.split_once('=') {
        let Some(parameter) = completion_candidates::named_parameter(operation, &given, name)
        else {
            return Vec::new();
        };
        completion_candidates::parameter_value_candidates(parameter)
            .into_iter()
            .map(|candidate| Candidate {
                value: format!("{name}={}", candidate.value),
                help: candidate.help,
            })
            .collect()
    } else {
        completion_candidates::parameter_candidates(operation, &given)
    };
    candidates(
        values
            .into_iter()
            .filter(|candidate| candidate.value.starts_with(current))
            .collect(),
    )
}

pub fn jq(current: &OsStr) -> Vec<CompletionCandidate> {
    let (Some(current), Some(context)) = (current.to_str(), read_completion_context()) else {
        return Vec::new();
    };
    let Some(spec) = completion::read_api_spec(&context.api) else {
        return Vec::new();
    };
    let Some(operation) = called_operation(&spec, &context) else {
        return Vec::new();
    };
    let Some(response) = &operation.response else {
        return Vec::new();
    };
    let shape = JsonShape::from_schema(&response.schema);
    if shape == JsonShape::Unknown {
        return Vec::new();
    }
    let shape = match &operation.graphql {
        Some(field) => JsonShape::graphql_answer(&field.name, shape),
        None => shape,
    };
    let shape = if context.include {
        JsonShape::response_envelope(shape)
    } else {
        shape
    };
    jq_completion::complete(&shape, current, current.len())
        .candidates
        .into_iter()
        .map(|candidate| {
            let (value, _) = jq_completion::apply(current, current.len(), &candidate);
            CompletionCandidate::new(value)
                .help(Some(candidate.description.into()))
                // A scalar can still be inside select(...), a comparison or a pipe.
                // Leave the jq word (and an open shell quote) ready for more input.
                .tag(Some(CONTINUE_WORD.into()))
        })
        .collect()
}

/// The operation the command line calls. An id names it, as another operation
/// can have its method and path; with another method in `-X`, and for a path,
/// the method and the path do.
fn called_operation<'a>(spec: &'a ApiSpec, context: &ApiContext) -> Option<&'a Operation> {
    let (method, path) = match parse_operation_target(context.target.as_deref()?) {
        OperationTarget::MethodPath { method, path } => (method, path),
        OperationTarget::Id(path) if path.starts_with('/') => {
            (if context.has_body { "POST" } else { "GET" }.into(), path)
        }
        OperationTarget::Id(id) => {
            let named = find_operation(spec, &id)?;
            let is_method = |method: &String| method.eq_ignore_ascii_case(&named.method);
            if context.method.as_ref().is_none_or(is_method) {
                return Some(named);
            }
            (named.method.clone(), named.path.clone())
        }
    };
    let method = context.method.as_ref().unwrap_or(&method);
    // Every GraphQL operation is at one path, which answers any document.
    find_operation(spec, &format!("{method} {path}")).filter(|found| found.graphql.is_none())
}

#[derive(Debug)]
struct ApiContext {
    api: String,
    /// The TARGET that is called: beside `--describe` or `--schema` the answer
    /// is another one, and there is nothing to fill in.
    target: Option<String>,
    given: Vec<String>,
    method: Option<String>,
    has_body: bool,
    include: bool,
}

fn read_completion_context() -> Option<ApiContext> {
    let index = std::env::var("_CLAP_COMPLETE_INDEX").ok()?.parse().ok()?;
    parse_completion_context(std::env::args_os().collect(), index)
}

fn parse_completion_context(args: Vec<OsString>, index: usize) -> Option<ApiContext> {
    let words = args
        .into_iter()
        .skip_while(|word| word != "--")
        .skip(1)
        .take(index);
    let matches = super::args::build_command()
        .ignore_errors(true)
        .try_get_matches_from(words)
        .ok()?;
    let (command, args) = matches.subcommand()?;
    if command != "api" {
        return None;
    }
    let is_call = !args.get_flag("describe") && !args.get_flag("schema");
    Some(ApiContext {
        api: args.get_one::<String>("api")?.clone(),
        target: args
            .get_one::<String>("target")
            .filter(|_| is_call)
            .cloned(),
        method: args.get_one::<String>("method").cloned(),
        has_body: args.get_one::<String>("data").is_some(),
        include: args.get_flag("include"),
        given: args
            .get_many::<String>("param")
            .into_iter()
            .flatten()
            .cloned()
            .collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_named_aws_profile_is_seen_in_both_spellings() {
        for (words, named) in [
            (["s3", "--aws-profile", "dev"], true),
            (["s3", "--aws-profile=dev", ""], true),
            (["s3", "as", "--list"], false),
        ] {
            assert_eq!(names_aws_profile(words.iter().map(OsString::from)), named);
        }
    }

    #[test]
    fn completion_context_uses_clap_and_omits_the_current_word() {
        for (words, index, expected) in [
            (
                vec!["binary", "--", "kurama", "api", "pets", "pets/l"],
                3,
                Some("pets"),
            ),
            (
                vec![
                    "binary",
                    "--",
                    "kurama",
                    "api",
                    "pets",
                    "--describe",
                    "pets/l",
                ],
                4,
                Some("pets"),
            ),
            (vec!["binary", "--", "kurama", "api", "partial"], 2, None),
            (vec!["binary", "--", "kurama", "token", "partial"], 2, None),
        ] {
            assert_eq!(
                parse_completion_context(words.into_iter().map(OsString::from).collect(), index)
                    .map(|context| context.api)
                    .as_deref(),
                expected
            );
        }
    }
}

#[cfg(test)]
mod parameter_context_tests {
    use super::*;

    #[test]
    fn parameter_context_uses_clap_for_targets_options_and_assigned_values() {
        for (words, index, target, given) in [
            (vec!["kurama", "api", "pets", "-P", ""], 4, None, vec![]),
            (
                vec!["kurama", "api", "pets", "--ops", "pets", "-P", ""],
                6,
                None,
                vec![],
            ),
            (
                vec!["kurama", "api", "pets", "-X", "GET", "pets/get", "-P", ""],
                7,
                Some("pets/get"),
                vec![],
            ),
            (
                vec![
                    "kurama",
                    "api",
                    "pets",
                    "GET /pets/{petId}",
                    "-P",
                    "petId=42",
                    "-P",
                    "X-",
                ],
                7,
                Some("GET /pets/{petId}"),
                vec!["petId=42"],
            ),
            (
                vec![
                    "kurama",
                    "api",
                    "pets",
                    "pets/get",
                    "--param=petId=42",
                    "--param",
                    "",
                ],
                6,
                Some("pets/get"),
                vec!["petId=42"],
            ),
            (
                vec!["kurama", "api", "pets", "pets/get", "--describe", "-P", ""],
                6,
                None,
                vec![],
            ),
            (
                vec!["kurama", "api", "pets", "--schema", "pets/get", "-P", ""],
                6,
                None,
                vec![],
            ),
            (
                vec!["kurama", "api", "pets", "--", "GET /pets/{petId}", ""],
                5,
                Some("GET /pets/{petId}"),
                vec![],
            ),
        ] {
            let args = ["binary", "ignored", "--"]
                .into_iter()
                .chain(words)
                .map(OsString::from)
                .collect();
            let context = parse_completion_context(args, index).unwrap();
            assert_eq!(context.api, "pets");
            assert_eq!(context.target.as_deref(), target);
            assert_eq!(context.given, given);
        }
    }
}
