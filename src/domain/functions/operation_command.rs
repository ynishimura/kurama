//! Pure presentation helpers for repeating an OpenAPI operation from the CLI.

use serde_json::{Value, json};

use crate::domain::functions::api_request::is_multipart;
use crate::domain::functions::form_body::{is_form, write_form};
use crate::domain::functions::parameter_value::{read_plain_value, write_query_pairs};
use crate::domain::types::api_spec::{
    Operation, Parameter, ParameterLocation, RequestBody, Schema,
};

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

/// What to type for a parameter that is an object or a list: the skeleton of
/// its schema with a place to fill for each text. Where the example of the
/// document cannot be sent, it is that of the types. `None` where JSON is not
/// what the parameter takes, or has no form in the request.
pub fn example_value(parameter: &Parameter) -> Option<Value> {
    let schema = &parameter.schema;
    fill_places(parameter, schema.skeleton()).or_else(|| {
        // One that takes a text or a number as well has that for an example.
        if schema.is_one_of_several() {
            return None;
        }
        let types = Schema {
            example: None,
            default: None,
            ..schema.clone()
        };
        fill_places(parameter, types.skeleton())
    })
}

/// The skeleton as JSON that can be sent: a list has an item, and an object
/// that requires no property the first one the request has a form for.
fn fill_places(parameter: &Parameter, mut skeleton: Value) -> Option<Value> {
    let Parameter { name, schema, .. } = parameter;
    match &mut skeleton {
        Value::Array(items) => {
            if items.is_empty() {
                items.push(Value::Null);
            }
            for item in items {
                name_place(item, name);
            }
        }
        Value::Object(properties) if properties.is_empty() => {
            let map = schema.additional_properties.as_deref();
            let any = ("key", map.map_or(Value::Null, Schema::skeleton));
            let known = schema.properties.iter();
            return known
                .map(|property| (property.name.as_str(), property.schema.skeleton()))
                .chain(schema.properties.is_empty().then_some(any))
                .map(|(key, mut value)| {
                    name_place(&mut value, key);
                    json!({ key: value })
                })
                .find(|example| is_sent(parameter, example));
        }
        Value::Object(properties) => {
            for (key, value) in properties {
                name_place(value, key);
            }
        }
        _ => return None,
    }
    is_sent(parameter, &skeleton).then_some(skeleton)
}

/// Whether the request has a form for this JSON.
fn is_sent(parameter: &Parameter, json: &Value) -> bool {
    let text = json.to_string();
    match parameter.location {
        ParameterLocation::Query => write_query_pairs(parameter, &[&text]).is_ok(),
        ParameterLocation::Path | ParameterLocation::Header => {
            read_plain_value(parameter, &[&text]).is_ok()
        }
    }
}

/// `<name>` for a text to fill in.
fn name_place(value: &mut Value, name: &str) {
    if value.is_null() || value == "" {
        *value = json!(format!("<{name}>"));
    }
}

/// The command `--describe` prints: every required parameter as
/// `-P name=<name>`, an object or a list as JSON, and the body when the
/// operation takes one: that of `example_body`, or `@<file>`.
pub fn example_command<'a>(api: impl Into<ApiArgument<'a>>, operation: &Operation) -> String {
    let params: Vec<(String, String)> = operation
        .parameters
        .iter()
        .filter(|p| p.required)
        .map(|p| {
            let value =
                example_value(p).map_or_else(|| format!("<{}>", p.name), |json| json.to_string());
            (p.name.clone(), value)
        })
        .collect();
    let body = operation.request_body.as_ref().map(|body| {
        example_body(body).map_or_else(|| "@<file>".to_string(), |json| json.to_string())
    });
    cli_command(api, operation, &params, body.as_deref(), None)
}

/// The JSON a person starts from: the skeleton, of a form too where it can be
/// written as one. `None` for a body of another media type.
pub fn example_body(body: &RequestBody) -> Option<Value> {
    let skeleton = body.schema.skeleton();
    let is_sent = is_json(&body.content_type)
        || (is_form(&body.content_type)
            && matches!(
                write_form(body, skeleton.to_string().as_bytes()),
                Some(Ok(_))
            ));
    is_sent.then_some(skeleton)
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
            style: None,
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
                encoding: Default::default(),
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
    fn the_body_to_start_from_is_one_that_can_be_sent() {
        let body = |content_type: &str, required: Schema| {
            let mut body = create_issue().request_body.unwrap();
            body.content_type = content_type.into();
            body.schema.properties[0].schema = required;
            example_body(&body).map(|json| json.to_string())
        };
        let form = "application/x-www-form-urlencoded";
        let (text, object) = (schema("string"), schema("object"));
        for (content_type, required, start) in [
            ("application/json", &text, Some(r#"{"title":""}"#)),
            (form, &text, Some(r#"{"title":""}"#)),
            ("application/json", &object, Some(r#"{"title":{}}"#)),
            // An empty object has no pair in a form.
            (form, &object, None),
            ("multipart/form-data", &text, None),
        ] {
            assert_eq!(body(content_type, required.clone()).as_deref(), start);
        }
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

    /// The parameter `p` in the query of a document.
    fn read_parameter(rest: Value) -> Parameter {
        let mut parameter = json!({"name": "p", "in": "query"});
        let fields = parameter.as_object_mut().unwrap();
        fields.extend(rest.as_object().unwrap().clone());
        let document = json!({"openapi": "3.1.0", "paths": {"/x": {"get": {
            "parameters": [parameter]
        }}}});
        let mut spec = crate::domain::functions::openapi::normalize_spec(&document).unwrap();
        spec.operations.remove(0).parameters.remove(0)
    }

    /// Each member is of its type, so that the call can be sent when the
    /// places are filled.
    #[test]
    fn an_object_or_a_list_is_shown_as_the_json_to_type() {
        let filter = json!({"type": "object", "properties": {
            "n": {"type": "integer"}, "on": {"type": "boolean"}, "by": {"type": "string"},
            "kind": {"enum": ["a", "b"]}, "map": {"type": "object"}
        }});
        let requiring = |names: &[&str]| {
            let mut schema = filter.clone();
            schema["required"] = json!(names);
            json!({"schema": schema})
        };
        let mut content = requiring(&["n", "map"]);
        content = json!({"content": {"application/json": content}});
        for (rest, shown) in [
            (json!({"schema": filter}), Some(json!({"n": 0}))),
            (
                requiring(&["n", "on", "by", "kind"]),
                Some(json!({"n": 0, "on": false, "by": "<by>", "kind": "a"})),
            ),
            (requiring(&["n", "map"]), None),
            (content, Some(json!({"n": 0, "map": {}}))),
            (
                json!({"schema": {"type": "object"}}),
                Some(json!({"key": "<key>"})),
            ),
            (
                json!({"schema": {"additionalProperties": {"type": "integer"}}}),
                Some(json!({"key": 0})),
            ),
            (json!({"schema": {"type": "array"}}), Some(json!(["<p>"]))),
            (
                json!({"schema": {"items": {"type": "integer"}}}),
                Some(json!([0])),
            ),
            (json!({"schema": {"items": {"type": "object"}}}), None),
            // The example of the document cannot be sent as it is.
            (
                json!({"schema": {"type": "array", "example": "x,y"}}),
                Some(json!(["<p>"])),
            ),
            (
                json!({"schema": {
                    "type": "object",
                    "example": {"page": 0, "sort": ["name,asc"]},
                    "properties": {"sort": {"type": "array"}, "page": {"type": "integer"}}
                }}),
                Some(json!({"page": 0})),
            ),
            (
                json!({"schema": {
                    "example": "5",
                    "anyOf": [{"type": "object", "properties": {"n": {}}}, {"type": "integer"}]
                }}),
                None,
            ),
            (json!({"schema": {"type": "string"}}), None),
            (json!({"schema": {}}), None),
            (json!({"in": "header", "schema": {"type": "object"}}), None),
        ] {
            assert_eq!(
                example_value(&read_parameter(rest.clone())),
                shown,
                "{rest}"
            );
        }
    }
}
