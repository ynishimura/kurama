//! A JSON object as the body of an `application/x-www-form-urlencoded`
//! operation: the pairs a server of that media type reads, each member in the
//! style the `encoding` of the description names.

use serde_json::Value;
use serde_json::value::RawValue;

use crate::domain::functions::operation_request::OperationRequestError;
use crate::domain::functions::parameter_value::{
    Properties, joined, list_name, pair, read_items, scalar, write_object,
};
use crate::domain::types::api_spec::{Operation, RequestBody, ValueStyle};
use crate::domain::types::http::HttpRequest;

/// Whether a media type is that of a form.
pub fn is_form(content_type: &str) -> bool {
    let media_type = content_type.split(';').next().unwrap_or_default();
    media_type
        .trim()
        .eq_ignore_ascii_case("application/x-www-form-urlencoded")
}

/// The request with its JSON object written as a form, where its
/// `Content-Type` says that the body is one: for a request that has all its
/// headers. A body that does not begin as a JSON object goes out as it is.
pub fn write_form_body(
    mut request: HttpRequest,
    operation: &Operation,
) -> Result<HttpRequest, OperationRequestError> {
    if let Some(body) = &operation.request_body
        && request.header("content-type").is_some_and(is_form)
        && let Some(given) = &request.body
        && let Some(form) = write_form(body, given)
    {
        request.body = Some(form.map_err(OperationRequestError::InvalidBody)?);
    }
    Ok(request)
}

/// The pairs of a JSON object; `None` for a body that does not begin as one.
pub fn write_form(body: &RequestBody, given: &[u8]) -> Option<Result<Vec<u8>, String>> {
    given
        .trim_ascii_start()
        .starts_with(b"{")
        .then(|| write_object_as_form(body, given))
}

fn write_object_as_form(body: &RequestBody, given: &[u8]) -> Result<Vec<u8>, String> {
    // The values are read as text, which says nothing of a broken escape or of
    // one nested too deep.
    let read = serde_json::from_slice::<Value>(given).and_then(|_| serde_json::from_slice(given));
    let Properties(members) = read.map_err(|error| format!("not a JSON object: {error}"))?;
    let mut pairs = Vec::new();
    for (name, value) in &members {
        write_member(&mut pairs, name, value, body.encoding.get(name))?;
    }
    Ok(pairs.join("&").into_bytes())
}

/// A member in the style of its `encoding`; `Some(None)` is JSON text.
fn write_member(
    pairs: &mut Vec<String>,
    name: &str,
    value: &RawValue,
    encoding: Option<&Option<ValueStyle>>,
) -> Result<(), String> {
    let text = value.get();
    match encoding {
        Some(None) => pairs.push(pair(name, text)),
        Some(Some(ValueStyle::Brackets)) => {
            write_in_brackets(pairs, name, value, &list_name(name))?;
        }
        Some(Some(style)) if text.starts_with('{') => {
            let Properties(properties) = read_json(text)?;
            let written = write_object(name, *style, &properties);
            pairs.extend(written.map_err(|refused| format!("{name:?}: {}", refused.message))?);
        }
        Some(Some(ValueStyle::Joined(delimiter))) if text.starts_with('[') => {
            let items = read_items(&read_json::<Vec<_>>(text)?);
            let items = items.map_err(|message| format!("{name:?}: {message}"))?;
            pairs.push(joined(name, delimiter, items.iter()));
        }
        _ => write_in_brackets(pairs, name, value, name)?,
    }
    Ok(())
}

/// `name[key]=value` for an object and `name[0][key]=value` for a list of
/// objects, however deep; `null` is the empty value. Each item of any other
/// list has the name `list_name`.
fn write_in_brackets(
    pairs: &mut Vec<String>,
    name: &str,
    value: &RawValue,
    list_name: &str,
) -> Result<(), String> {
    let text = value.get();
    let parts: Vec<(String, Box<RawValue>)> = if text.starts_with('{') {
        let Properties(properties) = read_json(text)?;
        let named = |(key, value)| (format!("{name}[{key}]"), value);
        properties.into_iter().map(named).collect()
    } else if text.starts_with('[') {
        let items: Vec<Box<RawValue>> = read_json(text)?;
        let has_nested = items.iter().any(|item| item.get().starts_with(['[', '{']));
        let named = |(index, item)| match has_nested {
            true => (format!("{name}[{index}]"), item),
            false => (list_name.to_string(), item),
        };
        items.into_iter().enumerate().map(named).collect()
    } else {
        let value = if text == "null" {
            String::new()
        } else {
            scalar(value, name)?
        };
        pairs.push(pair(name, &value));
        return Ok(());
    };
    if parts.is_empty() {
        return Err(format!(
            "{name:?} is empty, which name=value pairs have no form for"
        ));
    }
    for (name, value) in &parts {
        write_in_brackets(pairs, name, value, &format!("{name}[]"))?;
    }
    Ok(())
}

fn read_json<'a, T: serde::Deserialize<'a>>(text: &'a str) -> Result<T, String> {
    serde_json::from_str(text).map_err(|error| error.to_string())
}

#[cfg(test)]
#[path = "form_body_tests.rs"]
mod tests;
