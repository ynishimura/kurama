//! An operation of the description plus `-P name=value` parameters and a
//! body, turned into the request `kurama api` sends.

use crate::domain::functions::api_request::join_base_path;
use crate::domain::functions::graphql_call::build_graphql_request;
use crate::domain::functions::parameter_value::{read_plain_value, write_query_pairs};
use crate::domain::types::api_spec::{Operation, ParameterLocation, Schema, scalar_text};
use crate::domain::types::http::{HttpRequest, is_own_header};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OperationRequestError {
    /// The operation needs inputs kurama cannot send.
    Unsupported {
        operation: String,
        inputs: Vec<String>,
    },
    UnknownParameter {
        name: String,
        known: Vec<String>,
    },
    InvalidValue {
        name: String,
        message: String,
    },
    /// A value the query has no form for. `target` is the call with the query
    /// written by hand.
    InvalidQueryValue {
        name: String,
        message: String,
        target: String,
    },
    /// The options of the required parameters, and of the body, that are not
    /// given.
    Missing {
        operation: String,
        missing: Vec<String>,
    },
    /// `-d` of a GraphQL operation is not a JSON object of variables.
    InvalidBody(String),
    /// A GraphQL operation's selection: none to make by default, or one
    /// given to a field that takes none.
    Selection(String),
}

impl std::fmt::Display for OperationRequestError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unsupported { operation, inputs } => write!(
                f,
                "operation {operation} needs {} which kurama does not send",
                inputs.join(", ")
            ),
            Self::UnknownParameter { name, .. } if is_own_header(name) => {
                write!(f, "{name:?} is no parameter for -P: ")?;
                match name.to_ascii_lowercase().as_str() {
                    "host" => write!(f, "it is the host of the URL"),
                    "authorization" => write!(
                        f,
                        "the credential of the [api.*] section fills it, where it has one, over -H '{name}: <value>'"
                    ),
                    _ => write!(f, "write -H '{name}: <value>'"),
                }
            }
            Self::UnknownParameter { name, known } => {
                if known.is_empty() {
                    write!(f, "unknown parameter {name:?}: the operation has none")
                } else {
                    write!(
                        f,
                        "unknown parameter {name:?}; the operation takes {}",
                        known.join(", ")
                    )
                }
            }
            Self::InvalidValue { name, message }
            | Self::InvalidQueryValue { name, message, .. } => {
                write!(f, "parameter {name}: {message}")
            }
            Self::Missing { operation, missing } => {
                write!(f, "operation {operation} needs {}", missing.join(", "))
            }
            Self::InvalidBody(message) => write!(f, "-d: {message}"),
            Self::Selection(message) => write!(f, "{message}"),
        }
    }
}

/// What a required body without a value is called in an error.
const BODY: &str = "a request body (-d)";

/// The values of `-P name=value` pairs, each with the place of its parameter
/// in `operation.parameters`.
pub fn place_values(
    operation: &Operation,
    params: &[(String, String)],
) -> Result<Vec<(usize, String)>, OperationRequestError> {
    let places = operation.place_names(params.iter().map(|(name, _)| name.as_str()));
    std::iter::zip(params, places)
        .map(|((name, value), place)| match place {
            Some(index) => Ok((index, value.clone())),
            None => Err(OperationRequestError::UnknownParameter {
                name: name.clone(),
                known: operation
                    .parameters
                    .iter()
                    .map(|parameter| parameter.name.clone())
                    .collect(),
            }),
        })
        .collect()
}

/// The `-P name=value` pairs that `place_values` reads as `values` again, or
/// the name that would go to another parameter: of two optional ones with one
/// name only the second has a value.
pub fn name_values(
    operation: &Operation,
    values: &[(usize, String)],
) -> Result<Vec<(String, String)>, String> {
    let name = |index: usize| operation.parameters[index].name.as_str();
    let places = operation.place_names(values.iter().map(|(index, _)| name(*index)));
    std::iter::zip(values, places)
        .map(|((index, value), place)| match place == Some(*index) {
            true => Ok((name(*index).to_owned(), value.clone())),
            false => Err(name(*index).to_owned()),
        })
        .collect()
}

/// The request for `operation` under `base_url`: path parameters filled
/// into the template (percent-encoded), query parameters appended, header
/// parameters set, the body with the operation's media type. `values` has
/// each value with the place of its parameter in `operation.parameters`.
/// A GraphQL operation has no parameters, and is its query document with the
/// default selection.
pub fn build_operation_request(
    base_url: &str,
    operation: &Operation,
    values: &[(usize, String)],
    body: Option<Vec<u8>>,
) -> Result<HttpRequest, OperationRequestError> {
    if let Some(field) = &operation.graphql {
        return build_graphql_request(base_url, operation, field, &[], body, None);
    }
    if !operation.unsupported.is_empty() {
        return Err(OperationRequestError::Unsupported {
            operation: operation.id.clone(),
            inputs: operation.unsupported.clone(),
        });
    }
    // What stands after `#` only tells templates apart (`/#Action=ListUsers`):
    // the operation has a parameter for it.
    let template = operation.path.split('#').next().unwrap_or_default();
    let mut path = template.to_string();
    let mut query: Vec<String> = Vec::new();
    let mut headers: Vec<(String, String)> = Vec::new();
    let mut missing: Vec<String> = Vec::new();
    for (index, parameter) in operation.parameters.iter().enumerate() {
        let given: Vec<&str> = values
            .iter()
            .filter(|(place, _)| *place == index)
            .map(|(_, value)| value.as_str())
            .collect();
        if given.is_empty() {
            if parameter.required {
                missing.push(value_option(operation, index));
            }
            continue;
        }
        let refuse = |message| OperationRequestError::InvalidValue {
            name: parameter.name.clone(),
            message,
        };
        for value in &given {
            validate_value(&parameter.schema, value).map_err(refuse)?;
        }
        match parameter.location {
            ParameterLocation::Path => {
                let value = read_plain_value(parameter, &given).map_err(refuse)?;
                path = fill_path_parameter(&path, &parameter.name, value);
            }
            ParameterLocation::Query => {
                query.extend(write_query_pairs(parameter, &given).map_err(|message| {
                    OperationRequestError::InvalidQueryValue {
                        name: parameter.name.clone(),
                        message,
                        target: query_target(operation, &parameter.name),
                    }
                })?)
            }
            ParameterLocation::Header => {
                let value = read_plain_value(parameter, &given).map_err(refuse)?;
                headers.push((parameter.name.clone(), value.to_string()));
            }
        }
    }
    if body.is_none() && operation.request_body.as_ref().is_some_and(|b| b.required) {
        missing.push(BODY.to_string());
    }
    if !missing.is_empty() {
        return Err(OperationRequestError::Missing {
            operation: operation.id.clone(),
            missing,
        });
    }
    let mut url = join_base_path(base_url, &drop_unfilled_pairs(&path));
    if !query.is_empty() {
        url.push(if url.contains('?') { '&' } else { '?' });
        url.push_str(&query.join("&"));
    }
    let mut request = HttpRequest::new(operation.method.clone(), url);
    for (name, value) in headers {
        request = request.with_header(name, value);
    }
    if let Some(body) = body {
        if let Some(request_body) = &operation.request_body {
            request = request.with_header("Content-Type", request_body.content_type.clone());
        }
        request = request.with_body(body);
    }
    Ok(request)
}

/// How a value for the parameter at `index` is given, with its location where
/// the name does not tell.
fn value_option(operation: &Operation, index: usize) -> String {
    let parameter = &operation.parameters[index];
    let option = format!("-P {}=<value>", parameter.name);
    match operation.parameters_named(&parameter.name).len() {
        1 => option,
        _ => format!("{option} ({})", parameter.location.as_str()),
    }
}

/// The TARGET that has a query parameter in its own words.
fn query_target(operation: &Operation, name: &str) -> String {
    let path = operation.path.split(['?', '#']).next().unwrap_or_default();
    format!("{} {path}?{name}=<value>", operation.method)
}

/// The path without the pairs of its query that still have a `{name}`: those
/// of query parameters, which are written with their values.
fn drop_unfilled_pairs(path: &str) -> String {
    let Some((path, query)) = path.split_once('?') else {
        return path.to_string();
    };
    let filled: Vec<&str> = query
        .split('&')
        .filter(|pair| !pair.is_empty() && !pair.contains('{'))
        .collect();
    match filled.is_empty() {
        true => path.to_string(),
        false => format!("{path}?{}", filled.join("&")),
    }
}

/// The template `path` with `value` in place of `{name}` and `{+name}`.
pub fn fill_path_parameter(path: &str, name: &str, value: &str) -> String {
    path.replace(&format!("{{{name}}}"), &encode_path_segment(value, false))
        .replace(&format!("{{+{name}}}"), &encode_path_segment(value, true))
}

/// Whether `value` (as typed on the command line) fits the parameter's
/// type and enum, as far as the reduced schema knows them.
pub fn validate_value(schema: &Schema, value: &str) -> Result<(), String> {
    let is_null = value == "null" && schema.own_types().iter().any(|name| name == "null");
    if schema.is_one_of_several() || is_null {
        return Ok(());
    }
    if !schema.enum_values.is_empty() {
        let allowed: Vec<String> = schema.enum_values.iter().map(scalar_text).collect();
        if !allowed.iter().any(|candidate| candidate == value) {
            return Err(format!("{value:?} is not one of {}", allowed.join(", ")));
        }
        return Ok(());
    }
    match schema.type_name.as_str() {
        "integer" if value.parse::<i64>().is_err() => Err(format!("{value:?} is not an integer")),
        "number" if value.parse::<f64>().is_err() => Err(format!("{value:?} is not a number")),
        "boolean" if value != "true" && value != "false" => {
            Err(format!("{value:?} is not true or false"))
        }
        _ => Ok(()),
    }
}

/// A path parameter value with everything but unreserved characters
/// percent-encoded; with `reserved` (`{+name}`) the reserved characters too
/// are kept as they are.
fn encode_path_segment(value: &str, reserved: bool) -> String {
    let mut encoded = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                encoded.push(byte as char)
            }
            // RFC 6570 reserved expansion (`{+name}`) keeps the reserved set.
            b':' | b'/' | b'?' | b'#' | b'[' | b']' | b'@' | b'!' | b'$' | b'&' | b'\'' | b'('
            | b')' | b'*' | b'+' | b',' | b';' | b'='
                if reserved =>
            {
                encoded.push(byte as char)
            }
            _ => encoded.push_str(&format!("%{byte:02X}")),
        }
    }
    encoded
}

#[cfg(test)]
#[path = "operation_request_tests.rs"]
mod tests;
