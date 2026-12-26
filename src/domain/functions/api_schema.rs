//! What `kurama api <API> [OP] --schema` prints: one versioned JSON contract
//! of an `[api.*]` profile -- the description's identity, the options of
//! `kurama api`, and each operation with the full schemas of its parameters
//! and bodies and every reduction the normalizer made, as a limitation.

use serde_json::{Map, Value, json};

use crate::domain::functions::operation_command::{ApiArgument, example_command, example_value};
use crate::domain::types::api_spec::{
    ApiSpec, Operation, Parameter, RequestBody, Response, Schema, SchemaLimitation,
};

/// The version of the document's shape; raised when a key changes meaning
/// or goes away.
pub const SCHEMA_VERSION: u32 = 2;

/// What the contract is made of besides the operations.
pub struct SchemaContract<'a> {
    pub api: ApiArgument<'a>,
    /// `None` for a description file that names no server.
    pub base_url: Option<&'a str>,
    pub spec: &'a ApiSpec,
    /// Where the description was read from this time.
    pub source: Value,
    /// The options of `kurama api`, as the clap definition states them.
    pub options: Value,
}

/// The whole document, for `operations` (every operation, or the one asked
/// for).
pub fn schema_document(contract: &SchemaContract, operations: &[&Operation]) -> Value {
    let SchemaContract {
        api,
        base_url,
        spec,
        source,
        options,
    } = contract;
    json!({
        "schema_version": SCHEMA_VERSION,
        "api": {"name": api.name, "base_url": base_url},
        "description": {
            "title": spec.title,
            "version": spec.version,
            "description": spec.description,
            "server": spec.server,
            "source": source,
        },
        "options": options,
        "operations": operations
            .iter()
            .map(|operation| operation_contract(*api, operation))
            .collect::<Vec<_>>(),
        "warnings": spec.warnings,
    })
}

fn operation_contract(api: ApiArgument, operation: &Operation) -> Value {
    let Operation {
        id,
        has_operation_id: _,
        method,
        path,
        summary,
        description,
        tags,
        scopes,
        parameters,
        request_body,
        response,
        deprecated,
        external_docs,
        unsupported,
        graphql: _,
    } = operation;
    let mut limitations: Vec<Value> = unsupported
        .iter()
        .map(|detail| json!({"kind": "unsupported_parameter", "at": "/parameters", "detail": detail}))
        .collect();
    let parameters: Vec<Value> = parameters
        .iter()
        .enumerate()
        .map(|(index, parameter)| {
            let Parameter {
                name,
                location,
                required,
                schema,
                style: _,
                description,
            } = parameter;
            collect_limitations(
                schema,
                &format!("/parameters/{index}/schema"),
                &mut limitations,
            );
            json!({
                "name": name,
                "in": location.as_str(),
                "required": required,
                "description": description,
                "schema": schema_json(schema),
                "example_value": example_value(parameter),
            })
        })
        .collect();
    let request_body = request_body.as_ref().map(|body| {
        let RequestBody {
            content_type,
            other_content_types,
            encoding: _,
            required,
            schema,
            description,
        } = body;
        other_content_types_limitation("/request_body", other_content_types, &mut limitations);
        collect_limitations(schema, "/request_body/schema", &mut limitations);
        json!({
            "content_type": content_type,
            "required": required,
            "description": description,
            "schema": schema_json(schema),
        })
    });
    let response = response.as_ref().map(|response| {
        let Response {
            status,
            content_type,
            other_content_types,
            schema,
            description,
        } = response;
        other_content_types_limitation("/response", other_content_types, &mut limitations);
        collect_limitations(schema, "/response/schema", &mut limitations);
        json!({
            "status": status,
            "content_type": content_type,
            "description": description,
            "schema": schema_json(schema),
        })
    });
    json!({
        "id": id,
        "method": method,
        "path": path,
        "summary": summary,
        "description": description,
        "tags": tags,
        "scopes": scopes,
        "deprecated": deprecated,
        "external_docs": external_docs,
        "parameters": parameters,
        "request_body": request_body,
        "response": response,
        "example_command": example_command(api, operation),
        "limitations": limitations,
    })
}

/// A reduced schema as JSON Schema keywords; a keyword the document did not
/// give is left out.
fn schema_json(schema: &Schema) -> Value {
    if schema.is_never() {
        return Value::Bool(false);
    }
    let Schema {
        type_name: _,
        enum_values,
        default,
        example,
        items,
        properties,
        additional_properties,
        constraints,
        unresolved_ref,
        limitations: _,
    } = schema;
    let mut out = Map::new();
    if let Some(reference) = unresolved_ref {
        out.insert("$ref".into(), json!(reference));
    }
    // The type array the reduction cut to one type is whole again here, so
    // it is no limitation; the others go to the operation's `limitations`.
    match schema.own_types().as_slice() {
        [] => {}
        [one] => {
            out.insert("type".into(), json!(one));
        }
        types => {
            out.insert("type".into(), json!(types));
        }
    }
    if !enum_values.is_empty() {
        out.insert("enum".into(), json!(enum_values));
    }
    if let Some(default) = default {
        out.insert("default".into(), default.clone());
    }
    if let Some(example) = example {
        out.insert("example".into(), example.clone());
    }
    out.extend(constraints.clone());
    if let Some(items) = items {
        out.insert("items".into(), schema_json(items));
    }
    if let Some(values) = additional_properties {
        out.insert("additionalProperties".into(), schema_json(values));
    }
    if !properties.is_empty() {
        out.insert(
            "properties".into(),
            Value::Object(
                properties
                    .iter()
                    .map(|property| (property.name.clone(), schema_json(&property.schema)))
                    .collect(),
            ),
        );
        let required: Vec<&str> = properties
            .iter()
            .filter(|property| property.required)
            .map(|property| property.name.as_str())
            .collect();
        if !required.is_empty() {
            out.insert("required".into(), json!(required));
        }
    }
    Value::Object(out)
}

fn other_content_types_limitation(at: &str, types: &[String], out: &mut Vec<Value>) {
    if !types.is_empty() {
        out.push(json!({"kind": "other_content_types", "at": at, "content_types": types}));
    }
}

/// Every reduction under `schema`, located by a JSON pointer into the
/// operation's contract.
fn collect_limitations(schema: &Schema, at: &str, out: &mut Vec<Value>) {
    if let Some(reference) = &schema.unresolved_ref {
        out.push(json!({"kind": "unresolved_ref", "at": at, "ref": reference}));
    }
    for limitation in &schema.limitations {
        out.push(match limitation {
            SchemaLimitation::FirstAlternativeOnly {
                keyword,
                alternatives,
                types,
            } => json!({
                "kind": "first_alternative_only",
                "at": at,
                "keyword": keyword,
                "alternatives": alternatives,
                "types": types,
            }),
            SchemaLimitation::Cycle { reference } => {
                json!({"kind": "cycle", "at": at, "ref": reference})
            }
            SchemaLimitation::DepthBound => json!({"kind": "depth_bound", "at": at}),
            SchemaLimitation::UnresolvedPart { reference } => {
                json!({"kind": "unresolved_ref", "at": at, "ref": reference})
            }
            SchemaLimitation::KeywordNotRead { keyword } => {
                json!({"kind": "keyword_not_read", "at": at, "keyword": keyword})
            }
            // Written back into the schema's `type` by `schema_json`.
            SchemaLimitation::OtherTypes { .. } => continue,
        });
    }
    if let Some(items) = &schema.items {
        collect_limitations(items, &format!("{at}/items"), out);
    }
    if let Some(values) = &schema.additional_properties {
        collect_limitations(values, &format!("{at}/additionalProperties"), out);
    }
    for property in &schema.properties {
        collect_limitations(
            &property.schema,
            &format!("{at}/properties/{}", pointer_token(&property.name)),
            out,
        );
    }
}

/// A name as one JSON pointer token (RFC 6901).
fn pointer_token(name: &str) -> String {
    name.replace('~', "~0").replace('/', "~1")
}

#[cfg(test)]
#[path = "api_schema_tests.rs"]
mod tests;
