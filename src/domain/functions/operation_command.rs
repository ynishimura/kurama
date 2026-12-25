//! Pure presentation helpers for repeating an OpenAPI operation from the CLI.

use crate::domain::functions::api_request::is_multipart;
use crate::domain::types::api_spec::Operation;

/// How a command line names the API: an `[api.*]` section, or a description
/// file with the `--base-url` it was opened with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ApiArgument<'a> {
    pub name: &'a str,
    pub base_url: Option<&'a str>,
}

impl<'a> From<&'a str> for ApiArgument<'a> {
    fn from(section: &'a str) -> Self {
        Self {
            name: section,
            base_url: None,
        }
    }
}

/// `kurama api <API> <OP> -P k=v ... -d '<body>' [--jq '<filter>']`: the
/// command line that repeats a call. A `multipart/*` body has a boundary that
/// only its writer knows, so there it is a place to fill.
pub fn cli_command<'a>(
    api: impl Into<ApiArgument<'a>>,
    operation: &Operation,
    params: &[(String, String)],
    body: Option<&str>,
    jq: Option<&str>,
) -> String {
    let api = api.into();
    let mut words = vec![
        "kurama".to_string(),
        "api".to_string(),
        shell_quote(api.name),
        shell_quote(&operation.id),
    ];
    if let Some(url) = api.base_url {
        words.push("--base-url".to_string());
        words.push(shell_quote(url));
    }
    for (name, value) in params {
        words.push("-P".to_string());
        words.push(shell_quote(&format!("{name}={value}")));
    }
    if let Some(body) = body {
        if let Some(content_type) = operation
            .request_body
            .as_ref()
            .map(|body| &body.content_type)
            .filter(|content_type| is_multipart(content_type))
        {
            words.push("-H".to_string());
            words.push(shell_quote(&format!(
                "Content-Type: {content_type}; boundary=<boundary>"
            )));
        }
        let body = option_words("-d", body.to_string());
        words.extend(body.iter().map(|word| shell_quote(word)));
    }
    if let Some(filter) = jq {
        words.push("--jq".to_string());
        words.push(shell_quote(filter));
    }
    words.join(" ")
}

/// The command `--describe` prints: every required parameter as
/// `-P name=<name>`, and the body when the operation takes one: the JSON
/// skeleton, or `@<file>` for another media type.
pub fn example_command<'a>(api: impl Into<ApiArgument<'a>>, operation: &Operation) -> String {
    let params: Vec<(String, String)> = operation
        .parameters
        .iter()
        .filter(|p| p.required)
        .map(|p| (p.name.clone(), format!("<{}>", p.name)))
        .collect();
    let body = operation.request_body.as_ref().map(|body| {
        if is_json(&body.content_type) {
            body.schema.skeleton().to_string()
        } else {
            "@<file>".to_string()
        }
    });
    cli_command(api, operation, &params, body.as_deref(), None)
}

/// Whether a media type carries JSON (`application/json`,
/// `application/vnd.github+json`, ...).
pub fn is_json(content_type: &str) -> bool {
    content_type.contains("json")
}

/// `text` as one shell word: as is when it is safe, otherwise in single
/// quotes.
pub fn shell_quote(text: &str) -> String {
    let safe = !text.is_empty()
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_./:@%+=,".contains(c));
    if safe {
        text.to_string()
    } else {
        format!("'{}'", text.replace('\'', "'\\''"))
    }
}

/// An option and its value, in one word when the value would read as another
/// option: a statement may open with a `--` comment.
pub fn option_words(option: &str, value: String) -> Vec<String> {
    if value.starts_with('-') {
        vec![format!("{option}={value}")]
    } else {
        vec![option.to_owned(), value]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::types::api_spec::{
        Parameter, ParameterLocation, Property, RequestBody, Schema,
    };

    fn schema(type_name: &str) -> Schema {
        Schema {
            type_name: type_name.into(),
            ..Schema::default()
        }
    }

    fn path_parameter(name: &str) -> Parameter {
        Parameter {
            name: name.into(),
            location: ParameterLocation::Path,
            required: true,
            schema: schema("string"),
            query_style: None,
            description: None,
        }
    }

    /// `issues/create`: two required path parameters and a JSON body with a
    /// required `title`.
    fn create_issue() -> Operation {
        Operation {
            id: "issues/create".into(),
            has_operation_id: true,
            method: "POST".into(),
            path: "/repos/{owner}/{repo}/issues".into(),
            summary: None,
            description: None,
            tags: vec![],
            scopes: vec![],
            parameters: vec![path_parameter("owner"), path_parameter("repo")],
            response: None,
            request_body: Some(RequestBody {
                content_type: "application/json".into(),
                other_content_types: vec![],
                required: true,
                schema: Schema {
                    properties: vec![Property {
                        name: "title".into(),
                        required: true,
                        schema: schema("string"),
                    }],
                    ..schema("object")
                },
                description: None,
            }),
            deprecated: false,
            external_docs: None,
            unsupported: vec![],
            graphql: None,
        }
    }

    fn params(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs
            .iter()
            .map(|(name, value)| (name.to_string(), value.to_string()))
            .collect()
    }

    #[test]
    fn commands_are_shell_safe_and_the_example_names_required_inputs() {
        assert_eq!(
            example_command("github", &create_issue()),
            "kurama api github issues/create -P 'owner=<owner>' -P 'repo=<repo>' -d '{\"title\":\"\"}'"
        );
        assert_eq!(
            cli_command(
                "gh",
                &create_issue(),
                &params(&[("owner", "o"), ("state", "open")]),
                Some("{\"title\":\"it's\"}"),
                Some(".number")
            ),
            "kurama api gh issues/create -P owner=o -P state=open -d '{\"title\":\"it'\\''s\"}' --jq .number"
        );
        let mut no_id = create_issue();
        no_id.id = "GET /repos/{owner}".into();
        assert!(cli_command("gh", &no_id, &[], None, None).ends_with("'GET /repos/{owner}'"));
        assert_eq!(shell_quote(""), "''");
        let file = ApiArgument {
            name: "./my api.yaml",
            base_url: Some("https://x.example/v1?a=1"),
        };
        assert_eq!(
            cli_command(
                file,
                &create_issue(),
                &params(&[("owner", "o")]),
                None,
                None
            ),
            "kurama api './my api.yaml' issues/create --base-url 'https://x.example/v1?a=1' -P owner=o"
        );

        let mut markdown = create_issue();
        markdown.request_body.as_mut().unwrap().content_type = "text/plain".into();
        assert_eq!(
            example_command("github", &markdown),
            "kurama api github issues/create -P 'owner=<owner>' -P 'repo=<repo>' -d '@<file>'",
            "no JSON skeleton for a text body"
        );
        let mut upload = create_issue();
        upload.request_body.as_mut().unwrap().content_type = "multipart/form-data".into();
        assert_eq!(
            example_command("github", &upload),
            "kurama api github issues/create -P 'owner=<owner>' -P 'repo=<repo>' \
             -H 'Content-Type: multipart/form-data; boundary=<boundary>' -d '@<file>'"
        );
        assert!(
            cli_command("gh", &upload, &[], Some("--b\n"), None).ends_with("' '-d=--b\n'"),
            "the first boundary is no option"
        );
        assert!(is_json("application/vnd.github+json"));
        assert!(!is_json("application/octet-stream"));
    }

    #[test]
    fn option_words_join_a_value_that_reads_as_an_option() {
        assert_eq!(
            option_words("--query", "SELECT 1".into()),
            ["--query", "SELECT 1"]
        );
        assert_eq!(
            option_words("--query", "-- all\nSELECT 1".into()),
            ["--query=-- all\nSELECT 1"]
        );
    }
}
