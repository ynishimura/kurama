//! A Google Discovery Document (`discovery#restDescription`), already parsed
//! into a `serde_json::Value`, normalized into an `ApiSpec`: the document is
//! rewritten as the OpenAPI 3 document it describes and handed to
//! `functions::openapi`, so both formats reach `ApiSpec` through one reader.
//!
//! Every method under `resources.*.methods.*` (at any depth, and the
//! top-level `methods`) is one operation: its `id` is the operation id, its
//! `httpMethod` and `path` the method and path (`/` + the path, which is
//! relative to `rootUrl + servicePath`, the `base_url` to configure), its
//! `parameters` the path and query parameters in `parameterOrder` first,
//! `request.$ref` / `response.$ref` the JSON bodies and `scopes` the scopes.
//! The document-level `parameters` (`fields`, `alt`, ...) apply to every
//! method and are not copied into each. A `{+name}` path template is kept as
//! it is: the request builder expands it without escaping `/`.

use serde_json::{Map, Value, json};

use super::openapi::normalize_items;
use crate::domain::types::api_spec::ApiSpec;

const KIND: &str = "discovery#restDescription";

/// Whether a document says it is a Google Discovery Document.
pub fn is_discovery(document: &Value) -> bool {
    document.get("kind").and_then(Value::as_str) == Some(KIND)
}

/// The operations are in document order. Several can have one HTTP method and
/// one path template (`GET v2/{+name}`), so each is a path item of its own.
pub fn normalize_discovery(document: &Value) -> Result<ApiSpec, String> {
    let root = document
        .as_object()
        .ok_or_else(|| "the document is not a JSON object".to_string())?;
    if !is_discovery(document) {
        return Err(format!(
            "not a Google Discovery Document: `kind` is not {KIND:?}"
        ));
    }
    let mut methods = Vec::new();
    collect_methods(root, &mut methods);
    let items: Vec<(String, Value)> = methods.into_iter().filter_map(path_item).collect();
    normalize_items(&openapi_document(root), Some(&items))
}

/// The OpenAPI 3 document a Discovery Document describes, without its paths.
fn openapi_document(root: &Map<String, Value>) -> Value {
    let text = |key: &str| root.get(key).cloned().unwrap_or(Value::Null);
    let mut openapi = json!({
        "openapi": "3.0.3",
        "info": {"title": text("title"), "version": text("version")},
        "components": {"schemas": rewrite_refs(&text("schemas"))},
    });
    if let Some(description) = root.get("description") {
        openapi["info"]["description"] = description.clone();
    }
    if let Some(root_url) = root.get("rootUrl").and_then(Value::as_str) {
        let service_path = root
            .get("servicePath")
            .and_then(Value::as_str)
            .unwrap_or_default();
        openapi["servers"] = json!([{"url": format!("{root_url}{service_path}")}]);
    }
    openapi
}

/// A method as its path and the OpenAPI path item with it alone.
fn path_item(method: &Map<String, Value>) -> Option<(String, Value)> {
    let path = method.get("path")?.as_str()?;
    let http_method = method.get("httpMethod")?.as_str()?.to_ascii_lowercase();
    let item = Map::from_iter([(http_method, operation(method))]);
    let path = format!("/{}", path.trim_start_matches('/'));
    Some((path, Value::Object(item)))
}

/// The methods of `resource` and of every resource under it, in document
/// order.
fn collect_methods<'d>(resource: &'d Map<String, Value>, out: &mut Vec<&'d Map<String, Value>>) {
    if let Some(methods) = resource.get("methods").and_then(Value::as_object) {
        out.extend(methods.values().filter_map(Value::as_object));
    }
    if let Some(resources) = resource.get("resources").and_then(Value::as_object) {
        for child in resources.values().filter_map(Value::as_object) {
            collect_methods(child, out);
        }
    }
}

/// One Discovery method as an OpenAPI operation object.
fn operation(method: &Map<String, Value>) -> Value {
    let mut operation = Map::new();
    for (from, to) in [
        ("id", "operationId"),
        ("description", "description"),
        ("deprecated", "deprecated"),
    ] {
        if let Some(value) = method.get(from) {
            operation.insert(to.to_string(), value.clone());
        }
    }
    if let Some(summary) = method
        .get("description")
        .and_then(Value::as_str)
        .and_then(first_sentence)
    {
        operation.insert("summary".into(), Value::String(summary));
    }
    let scopes = method.get("scopes").cloned().unwrap_or_else(|| json!([]));
    operation.insert("security".into(), json!([{ "oauth2": scopes }]));
    operation.insert("parameters".into(), Value::Array(parameters(method)));
    if let Some(reference) = schema_ref(method, "request") {
        operation.insert(
            "requestBody".into(),
            json!({"required": true, "content": {"application/json": {"schema": reference}}}),
        );
    }
    let response = match schema_ref(method, "response") {
        Some(reference) => json!({"content": {"application/json": {"schema": reference}}}),
        None => json!({}),
    };
    operation.insert("responses".into(), json!({ "200": response }));
    Value::Object(operation)
}

/// The first sentence of a description, for the `--ops` summary a
/// Discovery method does not have.
fn first_sentence(description: &str) -> Option<String> {
    let line = description.lines().next()?.trim();
    let sentence = match line.find(". ") {
        Some(end) => &line[..=end],
        None => line,
    };
    (!sentence.is_empty()).then(|| sentence.to_string())
}

/// `{"$ref": "#/components/schemas/<name>"}` for the method's `request` or
/// `response`.
fn schema_ref(method: &Map<String, Value>, key: &str) -> Option<Value> {
    let name = method.get(key)?.get("$ref")?.as_str()?;
    Some(json!({ "$ref": format!("#/components/schemas/{name}") }))
}

/// The method's parameters as OpenAPI parameter objects: those
/// `parameterOrder` names first, in its order, then the rest in document
/// order.
fn parameters(method: &Map<String, Value>) -> Vec<Value> {
    let Some(parameters) = method.get("parameters").and_then(Value::as_object) else {
        return Vec::new();
    };
    let order: Vec<&str> = method
        .get("parameterOrder")
        .and_then(Value::as_array)
        .map(|names| names.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let ordered = order
        .iter()
        .filter_map(|name| parameters.get_key_value(*name))
        .chain(
            parameters
                .iter()
                .filter(|(name, _)| !order.contains(&name.as_str())),
        );
    ordered
        .map(|(name, parameter)| {
            let mut schema = Map::new();
            for key in [
                "type", "format", "enum", "default", "pattern", "minimum", "maximum",
            ] {
                if let Some(value) = parameter.get(key) {
                    schema.insert(key.to_string(), value.clone());
                }
            }
            // The parameter is given once for each value.
            let schema = match parameter.get("repeated") {
                Some(Value::Bool(true)) => json!({"type": "array", "items": schema}),
                _ => Value::Object(schema),
            };
            let mut object = json!({
                "name": name,
                "in": parameter.get("location").cloned().unwrap_or(Value::Null),
                "required": parameter.get("required").and_then(Value::as_bool).unwrap_or(false),
                "schema": schema,
            });
            if let Some(description) = parameter.get("description") {
                object["description"] = description.clone();
            }
            object
        })
        .collect()
}

/// A Discovery schema with its bare `$ref: "Name"`s pointing into
/// `#/components/schemas/`.
fn rewrite_refs(value: &Value) -> Value {
    match value {
        Value::Object(object) => Value::Object(
            object
                .iter()
                .map(|(key, value)| match (key.as_str(), value) {
                    ("$ref", Value::String(name)) if !name.starts_with('#') => (
                        key.clone(),
                        Value::String(format!("#/components/schemas/{name}")),
                    ),
                    _ => (key.clone(), rewrite_refs(value)),
                })
                .collect(),
        ),
        Value::Array(items) => Value::Array(items.iter().map(rewrite_refs).collect()),
        other => other.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::types::api_spec::{ParameterLocation, ValueStyle};

    fn sheets() -> ApiSpec {
        let document: Value = serde_json::from_str(include_str!(
            "../../../tests/fixtures/openapi/discovery-sheets-v4.json"
        ))
        .unwrap();
        normalize_discovery(&document).unwrap()
    }

    #[test]
    fn every_method_at_any_depth_is_an_operation_named_by_its_id() {
        let spec = sheets();
        assert_eq!(spec.title, "Google Sheets API");
        assert_eq!(spec.version, "v4");
        assert_eq!(
            spec.server.as_deref(),
            Some("https://sheets.googleapis.com/")
        );
        assert_eq!(spec.base_url, spec.server);
        let listed: Vec<(&str, &str, &str)> = spec
            .operations
            .iter()
            .map(|op| (op.id.as_str(), op.method.as_str(), op.path.as_str()))
            .collect();
        assert_eq!(
            listed,
            [
                (
                    "sheets.spreadsheets.get",
                    "GET",
                    "/v4/spreadsheets/{spreadsheetId}"
                ),
                (
                    "sheets.spreadsheets.batchUpdate",
                    "POST",
                    "/v4/spreadsheets/{spreadsheetId}:batchUpdate"
                ),
                (
                    "sheets.spreadsheets.values.get",
                    "GET",
                    "/v4/spreadsheets/{spreadsheetId}/values/{range}"
                ),
            ]
        );
        assert!(spec.operations.iter().all(|op| op.has_operation_id));
        assert_eq!(
            spec.operations[0].summary.as_deref(),
            Some("Returns the spreadsheet at the given ID."),
            "the first sentence of the description"
        );
        assert!(spec.warnings.is_empty(), "{:?}", spec.warnings);
    }

    #[test]
    fn a_method_carries_its_parameters_scopes_and_bodies() {
        let spec = sheets();
        let get = &spec.operations[0];
        assert_eq!(
            get.parameters
                .iter()
                .map(|p| (p.name.as_str(), p.location, p.required))
                .collect::<Vec<_>>()[..2],
            [
                ("spreadsheetId", ParameterLocation::Path, true),
                ("ranges", ParameterLocation::Query, false),
            ],
            "parameterOrder first"
        );
        let ranges = &get.parameters[1];
        assert_eq!(
            ranges.schema.display_type(),
            "array<string>",
            "a `repeated` parameter is a list"
        );
        assert_eq!(ranges.style, Some(ValueStyle::Exploded));
        assert!(
            get.parameters.iter().all(|p| p.name != "fields"),
            "document-level parameters are not copied into each method"
        );
        assert!(
            get.scopes
                .contains(&"https://www.googleapis.com/auth/spreadsheets.readonly".to_string())
        );
        let response = get.response.as_ref().unwrap();
        assert_eq!(response.content_type, "application/json");
        assert_eq!(
            response.schema.shape(),
            json!({"spreadsheetId": "string", "spreadsheetUrl": "string",
                   "properties": {"title": "string", "locale": "string", "timeZone": "string"}})
        );
        assert!(get.request_body.is_none());
        let update = &spec.operations[1];
        let body = update.request_body.as_ref().unwrap();
        assert!(body.required);
        assert_eq!(
            body.schema.optional_properties(),
            ["includeSpreadsheetInResponse", "responseRanges"]
        );
    }

    #[test]
    fn a_reserved_expansion_stays_in_the_path_template() {
        let document: Value = serde_json::from_str(include_str!(
            "../../../tests/fixtures/openapi/discovery-people-v1.json"
        ))
        .unwrap();
        let spec = normalize_discovery(&document).unwrap();
        assert_eq!(spec.operations[0].id, "people.people.get");
        assert_eq!(spec.operations[0].path, "/v1/{+resourceName}");
        assert_eq!(spec.operations[0].parameters[0].name, "resourceName");
    }

    /// A Discovery Document writes a range as strings, and it is carried so.
    #[test]
    fn a_parameter_keeps_the_rules_of_its_value() {
        let rules = json!({"format": "int32", "pattern": "^1", "minimum": "1", "maximum": "500"});
        let mut parameter = json!({"type": "integer", "location": "query"});
        parameter
            .as_object_mut()
            .unwrap()
            .extend(rules.as_object().unwrap().clone());
        let document = json!({"kind": KIND, "methods": {"a": {
            "id": "x.a", "path": "v1/x", "httpMethod": "GET", "parameters": {"pageSize": parameter}
        }}});
        let spec = normalize_discovery(&document).unwrap();
        let schema = &spec.operations[0].parameters[0].schema;
        assert_eq!(Value::Object(schema.constraints.clone()), rules);
    }

    #[test]
    fn a_document_of_another_kind_is_refused() {
        let openapi = json!({"openapi": "3.0.0", "paths": {}});
        assert!(!is_discovery(&openapi) && is_discovery(&json!({"kind": KIND})));
        let error = normalize_discovery(&openapi).unwrap_err();
        assert!(error.contains("not a Google Discovery Document"), "{error}");
        assert!(normalize_discovery(&json!([])).is_err());
    }

    /// The newer Google APIs have `v2/{+name}` for the `get` of every resource.
    #[test]
    fn every_method_of_one_path_template_is_an_operation() {
        let document: Value = serde_json::from_str(include_str!(
            "../../../tests/fixtures/openapi/discovery-run-v2.json"
        ))
        .unwrap();
        let spec = normalize_discovery(&document).unwrap();
        let listed: Vec<(&str, String)> = spec
            .operations
            .iter()
            .map(|op| (op.id.as_str(), op.label()))
            .collect();
        assert_eq!(
            listed,
            [
                ("run.projects.locations.jobs.get", "GET /v2/{+name}"),
                ("run.projects.locations.jobs.list", "GET /v2/{+parent}/jobs"),
                (
                    "run.projects.locations.services.delete",
                    "DELETE /v2/{+name}"
                ),
                ("run.projects.locations.services.get", "GET /v2/{+name}"),
            ]
            .map(|(id, label)| (id, label.to_string()))
        );
        assert!(spec.warnings.is_empty(), "{:?}", spec.warnings);
        let service = spec.operations[3].response.as_ref().unwrap();
        assert_eq!(
            service.schema.shape(),
            json!({"name": "string", "uri": "string"})
        );
    }
}
