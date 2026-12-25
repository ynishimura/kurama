//! A GraphQL operation target (`query.viewer`, `mutation.issueCreate`)
//! turned into the request `kurama api` sends: the query document written
//! from the root field, `-d` and `-P` as its variables, POSTed to the
//! endpoint; and the one line that says what a GraphQL answer's `errors`
//! hold.

use std::collections::BTreeMap;

use serde::Serialize;
use serde_json::Value;
use serde_json::value::{RawValue, to_raw_value};

use super::api_request::body_as_json;
use super::api_request::join_base_path;
use super::operation_request::OperationRequestError;
use super::parameter_value::validate_value;
use crate::domain::types::api_spec::{GraphQlField, Operation, Schema};
use crate::domain::types::http::HttpRequest;

/// The variables by name. Each stays the text it is, so a number keeps its
/// digits.
type Variables = BTreeMap<String, Box<RawValue>>;

#[derive(Serialize)]
struct GraphQlBody<'a> {
    query: &'a str,
    variables: &'a Variables,
}

/// The request that calls `field`: `-d` is the variables object and each
/// `-P name=value` one variable over it, typed by the argument's schema
/// (`first=3` is the number 3, `input={...}` the JSON object); several lists
/// for one argument are one list. `select` is
/// the selection set without its braces; without it the return type's
/// scalar and enum fields are selected.
pub fn build_graphql_request(
    base_url: &str,
    operation: &Operation,
    field: &GraphQlField,
    params: &[(String, String)],
    body: Option<Vec<u8>>,
    select: Option<&str>,
) -> Result<HttpRequest, OperationRequestError> {
    let arguments: &[_] = operation
        .request_body
        .as_ref()
        .map_or(&[], |body| body.schema.properties.as_slice());
    let unknown = |name: &str| OperationRequestError::UnknownParameter {
        name: name.to_string(),
        known: arguments.iter().map(|a| a.name.clone()).collect(),
    };
    let mut variables = match body {
        Some(body) => serde_json::from_slice::<Variables>(&body).map_err(|error| {
            OperationRequestError::InvalidBody(if error.is_data() {
                "the variables of a GraphQL operation are one JSON object".into()
            } else {
                format!("the variables are not JSON: {error}")
            })
        })?,
        None => Variables::new(),
    };
    if let Some(name) = variables
        .keys()
        .find(|name| !arguments.iter().any(|a| &a.name == *name))
    {
        return Err(unknown(name));
    }
    for (index, (name, value)) in params.iter().enumerate() {
        let argument = arguments
            .iter()
            .find(|a| &a.name == name)
            .ok_or_else(|| unknown(name))?;
        let refuse = |message| OperationRequestError::InvalidValue {
            name: name.clone(),
            message,
        };
        let mut value = variable_value(&argument.schema, value).map_err(refuse)?;
        if params[..index].iter().any(|(given, _)| given == name) {
            value = joined_lists(&variables[name], &value).ok_or_else(|| {
                refuse("the argument takes one value, and -P gives it another".into())
            })?;
        }
        variables.insert(name.clone(), value);
    }
    let missing: Vec<String> = arguments
        .iter()
        .filter(|a| a.required && !variables.contains_key(&a.name))
        .map(|a| format!("-P {}=<value>", a.name))
        .collect();
    if !missing.is_empty() {
        return Err(OperationRequestError::Missing {
            operation: operation.id.clone(),
            missing,
        });
    }
    let selection = selection(operation, field, select)?;
    let document = query_document(field, &variables, selection.as_deref());
    let body = GraphQlBody {
        query: &document,
        variables: &variables,
    };
    let body = serde_json::to_vec(&body).expect("text and JSON values are JSON");
    Ok(HttpRequest::new(
        operation.method.clone(),
        join_base_path(base_url, &operation.path),
    )
    .with_header("Content-Type", "application/json")
    .with_body(body))
}

/// A `-P` value as the JSON the argument's type takes.
fn variable_value(schema: &Schema, value: &str) -> Result<Box<RawValue>, String> {
    validate_value(schema, value)?;
    match schema.type_name.as_str() {
        "integer" | "number" | "boolean" | "object" | "array" => serde_json::from_str(value)
            .map_err(|error| format!("{value:?} is not a JSON {}: {error}", schema.type_name)),
        _ => Ok(to_raw_value(value).expect("a text is JSON")),
    }
}

/// The items of two lists as one list; `None` where one is no list.
fn joined_lists(first: &RawValue, second: &RawValue) -> Option<Box<RawValue>> {
    let items = |list: &RawValue| serde_json::from_str::<Vec<Box<RawValue>>>(list.get()).ok();
    let mut joined = items(first)?;
    joined.extend(items(second)?);
    to_raw_value(&joined).ok()
}

/// What the document selects on the field: `select`, or the leaf fields of
/// the return type; nothing for a field that returns a scalar.
fn selection(
    operation: &Operation,
    field: &GraphQlField,
    select: Option<&str>,
) -> Result<Option<String>, OperationRequestError> {
    match (&field.leaf_fields, select) {
        (None, None) => Ok(None),
        (None, Some(_)) => Err(OperationRequestError::Selection(format!(
            "operation {} returns a scalar, which takes no --select",
            operation.id
        ))),
        (Some(_), Some(select)) => Ok(Some(select.trim().to_string())),
        (Some(leaves), None) if !leaves.is_empty() => Ok(Some(leaves.join(" "))),
        (Some(_), None) => {
            let fields: Vec<&str> = operation
                .response
                .iter()
                .flat_map(|response| &response.schema.properties)
                .map(|property| property.name.as_str())
                .collect();
            Err(OperationRequestError::Selection(format!(
                "operation {} returns no scalar field to select by default; name what to select with --select (its fields: {})",
                operation.id,
                fields.join(", ")
            )))
        }
    }
}

/// `query($first: Int) { issues(first: $first) { nodes { id } } }`: one
/// variable for each argument given, in the schema's order.
fn query_document(field: &GraphQlField, variables: &Variables, selection: Option<&str>) -> String {
    let given: Vec<&(String, String)> = field
        .arguments
        .iter()
        .filter(|(name, _)| variables.contains_key(name))
        .collect();
    let mut document = field.root.clone();
    if !given.is_empty() {
        let declared: Vec<String> = given
            .iter()
            .map(|(name, kind)| format!("${name}: {kind}"))
            .collect();
        document.push_str(&format!("({})", declared.join(", ")));
    }
    document.push_str(&format!(" {{ {}", field.name));
    if !given.is_empty() {
        let passed: Vec<String> = given
            .iter()
            .map(|(name, _)| format!("{name}: ${name}"))
            .collect();
        document.push_str(&format!("({})", passed.join(", ")));
    }
    if let Some(selection) = selection {
        document.push_str(&format!(" {{ {selection} }}"));
    }
    document.push_str(" }");
    document
}

/// Whether a GraphQL answer carries `errors`, which it does with a 200.
pub fn has_graphql_errors(body: &[u8]) -> bool {
    body_as_json(body).is_some_and(|document| {
        let errors = document.get("errors").and_then(Value::as_array);
        errors.is_some_and(|errors| !errors.is_empty())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::functions::graphql::normalize_graphql;
    use crate::domain::types::api_spec::ApiSpec;
    use serde_json::json;

    fn linear() -> ApiSpec {
        let document: Value = serde_json::from_str(include_str!(
            "../../../tests/fixtures/openapi/graphql-linear.json"
        ))
        .unwrap();
        normalize_graphql(&document, "/graphql").unwrap()
    }

    fn call(
        id: &str,
        params: &[(&str, &str)],
        body: Option<&str>,
        select: Option<&str>,
    ) -> Result<HttpRequest, OperationRequestError> {
        let spec = linear();
        let operation = spec.operations.iter().find(|op| op.id == id).unwrap();
        let params: Vec<(String, String)> = params
            .iter()
            .map(|(name, value)| (name.to_string(), value.to_string()))
            .collect();
        build_graphql_request(
            "https://api.linear.app/",
            operation,
            operation.graphql.as_ref().unwrap(),
            &params,
            body.map(|body| body.as_bytes().to_vec()),
            select,
        )
    }

    fn sent(request: &HttpRequest) -> Value {
        serde_json::from_slice(request.body.as_ref().unwrap()).unwrap()
    }

    #[test]
    fn a_field_without_arguments_selects_its_leaf_fields() {
        let request = call("query.viewer", &[], None, None).unwrap();
        assert_eq!(
            (request.method.as_str(), request.url.as_str()),
            ("POST", "https://api.linear.app/graphql")
        );
        assert_eq!(request.header("content-type"), Some("application/json"));
        assert_eq!(
            sent(&request),
            json!({"query": "query { viewer { id createdAt name email admin } }", "variables": {}})
        );
    }

    /// The explorer builds every request through `build_operation_request`:
    /// a GraphQL operation is its document there too, never the variables
    /// sent as they are.
    #[test]
    fn an_operation_request_of_a_graphql_operation_is_its_document() {
        let spec = linear();
        let issue = spec
            .operations
            .iter()
            .find(|op| op.id == "query.issue")
            .unwrap();
        let request = crate::domain::functions::operation_request::build_operation_request(
            "https://api.linear.app",
            issue,
            &[],
            Some(br#"{"id":"x"}"#.to_vec()),
        )
        .unwrap();
        assert_eq!(
            sent(&request)["query"],
            "query($id: String!) { issue(id: $id) { id createdAt title priority labelIds identifier } }"
        );
    }

    #[test]
    fn parameters_are_variables_typed_by_their_argument() {
        let request = call(
            "query.issues",
            &[("includeArchived", "true"), ("first", "3")],
            None,
            Some(" nodes { id title } "),
        )
        .unwrap();
        assert_eq!(
            sent(&request),
            json!({
                "query": "query($first: Int, $includeArchived: Boolean) { issues(first: $first, includeArchived: $includeArchived) { nodes { id title } } }",
                "variables": {"includeArchived": true, "first": 3}
            })
        );
        let error = call(
            "query.issues",
            &[("first", "three")],
            None,
            Some("nodes { id }"),
        )
        .unwrap_err();
        assert_eq!(
            error.to_string(),
            "parameter first: \"three\" is not an integer"
        );
    }

    #[test]
    fn the_body_is_the_variables_and_a_parameter_replaces_one_of_them() {
        let request = call(
            "mutation.issueCreate",
            &[("input", r#"{"teamId":"p","title":"from -P"}"#)],
            Some(r#"{"input":{"teamId":"d"}}"#),
            None,
        )
        .unwrap();
        assert_eq!(
            sent(&request),
            json!({
                "query": "mutation($input: IssueCreateInput!) { issueCreate(input: $input) { lastSyncId success } }",
                "variables": {"input": {"teamId": "p", "title": "from -P"}}
            })
        );
        let from_body = call(
            "mutation.issueCreate",
            &[],
            Some(r#"{"input":{"teamId":"d"}}"#),
            None,
        )
        .unwrap();
        assert_eq!(
            sent(&from_body)["variables"],
            json!({"input": {"teamId": "d"}})
        );
        assert_eq!(
            call("mutation.issueCreate", &[("input", "{")], None, None)
                .unwrap_err()
                .to_string()
                .split(':')
                .next(),
            Some("parameter input")
        );
    }

    /// A double has 17 digits, and an integer of 64 bits 19.
    #[test]
    fn a_number_is_sent_as_it_is_written() {
        let input = |number: &str| format!(r#"{{"teamId":"d","estimate":{number}}}"#);
        for number in [
            "1234567890.1234567890123",
            "123456789012345678901234567890",
            "10.00",
            "1e400",
        ] {
            let variables = format!(r#"{{"input":{}}}"#, input(number));
            let from_body = call("mutation.issueCreate", &[], Some(&variables), None);
            let parameter = input(number);
            let from_parameter = call(
                "mutation.issueCreate",
                &[("input", &parameter)],
                Some(r#"{"input":{}}"#),
                None,
            );
            for request in [from_body, from_parameter] {
                let body = String::from_utf8(request.unwrap().body.unwrap()).unwrap();
                assert!(
                    body.ends_with(&format!(r#","variables":{variables}}}"#)),
                    "{body}"
                );
            }
        }
    }

    #[test]
    fn a_second_value_of_an_argument_is_more_of_a_list_or_refused() {
        let mut spec = linear();
        let issue = spec.operations.iter_mut().find(|op| op.id == "query.issue");
        let issue = issue.unwrap();
        issue.graphql.as_mut().unwrap().arguments[0].1 = "[ID!]!".into();
        let argument = &mut issue.request_body.as_mut().unwrap().schema.properties[0];
        argument.schema.type_name = "array".into();
        let call_list = |values: &[&str]| {
            let params: Vec<(String, String)> = values
                .iter()
                .map(|value| ("id".to_string(), value.to_string()))
                .collect();
            let field = issue.graphql.as_ref().unwrap();
            let body = Some(br#"{"id": ["body"]}"#.to_vec());
            build_graphql_request("https://x", issue, field, &params, body, None)
        };
        assert_eq!(
            sent(&call_list(&[r#"["a"]"#, r#"["b", "c"]"#]).unwrap())["variables"],
            json!({"id": ["a", "b", "c"]})
        );
        let numbers = call_list(&["[1.10]", "[12345678901234567890123]"]).unwrap();
        let body = String::from_utf8(numbers.body.unwrap()).unwrap();
        assert!(
            body.contains(r#"{"id":[1.10,12345678901234567890123]}"#),
            "{body}"
        );

        let error = call(
            "query.issues",
            &[("first", "1"), ("first", "2")],
            None,
            Some("nodes { id }"),
        );
        assert_eq!(
            error.unwrap_err().to_string(),
            "parameter first: the argument takes one value, and -P gives it another"
        );
    }

    #[test]
    fn a_missing_required_argument_is_named_before_anything_is_built() {
        assert_eq!(
            call("query.issue", &[], None, None).unwrap_err(),
            OperationRequestError::Missing {
                operation: "query.issue".into(),
                missing: vec!["-P id=<value>".into()],
            }
        );
        assert_eq!(
            call("mutation.issueCreate", &[], Some("{}"), None).unwrap_err(),
            OperationRequestError::Missing {
                operation: "mutation.issueCreate".into(),
                missing: vec!["-P input=<value>".into()],
            }
        );
    }

    #[test]
    fn unknown_names_and_bodies_that_are_not_an_object_are_refused() {
        assert_eq!(
            call("query.issue", &[("id", "x"), ("nope", "1")], None, None).unwrap_err(),
            OperationRequestError::UnknownParameter {
                name: "nope".into(),
                known: vec!["id".into()],
            }
        );
        assert_eq!(
            call("query.issue", &[], Some(r#"{"id":"x","extra":1}"#), None).unwrap_err(),
            OperationRequestError::UnknownParameter {
                name: "extra".into(),
                known: vec!["id".into()],
            }
        );
        for body in ["[1]", "not json"] {
            assert!(
                matches!(
                    call("query.issue", &[], Some(body), None).unwrap_err(),
                    OperationRequestError::InvalidBody(_)
                ),
                "{body}"
            );
        }
    }

    #[test]
    fn a_type_without_leaf_fields_needs_a_selection_and_a_scalar_takes_none() {
        let error = call("query.issues", &[], None, None).unwrap_err();
        assert_eq!(
            error.to_string(),
            "operation query.issues returns no scalar field to select by default; name what to select with --select (its fields: nodes)"
        );
        let scalar = json!({"__schema": {"queryType": {"name": "Q"}, "types": [
            {"kind": "OBJECT", "name": "Q", "fields": [{"name": "count", "args": [],
                "type": {"kind": "SCALAR", "name": "Int"}}]},
            {"kind": "SCALAR", "name": "Int"}
        ]}});
        let spec = normalize_graphql(&scalar, "/g").unwrap();
        let operation = &spec.operations[0];
        let field = operation.graphql.as_ref().unwrap();
        let request =
            build_graphql_request("https://x", operation, field, &[], None, None).unwrap();
        assert_eq!(sent(&request)["query"], "query { count }");
        assert!(matches!(
            build_graphql_request("https://x", operation, field, &[], None, Some("id")),
            Err(OperationRequestError::Selection(_))
        ));
    }

    #[test]
    fn an_answer_with_errors_is_one_of_a_failed_operation() {
        assert!(has_graphql_errors(br#"{"data":null,"errors":[{}]}"#));
        for body in [
            &br#"{"data":{"viewer":{}}}"#[..],
            b"{\"errors\":[]}",
            b"not json",
        ] {
            assert!(!has_graphql_errors(body));
        }
    }
}
