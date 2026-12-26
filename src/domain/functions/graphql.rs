//! A GraphQL schema, as the result of the standard introspection query
//! (`{"data": {"__schema": ...}}`, or the `__schema` object alone), already
//! parsed into a `serde_json::Value`, normalized into an `ApiSpec`.
//!
//! Every field of the query and mutation root types is one operation named
//! `query.<field>` / `mutation.<field>` (subscriptions are not listed), sent
//! as `POST <endpoint>`. Its arguments are the variables object, described as
//! a JSON request body (`input: IssueCreateInput!` is a required `input`
//! property whose required fields are its non-null input fields); its return
//! type is the response. Object types are expanded to `limits::GRAPHQL`, a
//! type already being expanded ends in a bare object, and every string the
//! schema says is made terminal-safe. Each operation carries its
//! `GraphQlField`, which `graphql_call` writes the query document from.

use serde_json::{Map, Value, json};

use super::openapi::sanitize_text;
use crate::domain::types::api_spec::{
    ApiSpec, DefaultSelection, GraphQlField, Operation, Property, RequestBody, Response, Schema,
    SchemaLimitation,
};
use crate::domain::types::limits::GRAPHQL;

/// The standard introspection query, with type references nested deep
/// enough for `[[String!]!]!`.
pub const INTROSPECTION_QUERY: &str = "query IntrospectionQuery { __schema { queryType { name } mutationType { name } subscriptionType { name } description types { ...FullType } } } \
fragment FullType on __Type { kind name description fields(includeDeprecated: true) { name description args { ...InputValue } type { ...TypeRef } isDeprecated deprecationReason } inputFields { ...InputValue } interfaces { ...TypeRef } enumValues(includeDeprecated: true) { name description isDeprecated deprecationReason } possibleTypes { ...TypeRef } } \
fragment InputValue on __InputValue { name description type { ...TypeRef } defaultValue } \
fragment TypeRef on __Type { kind name ofType { kind name ofType { kind name ofType { kind name ofType { kind name ofType { kind name ofType { kind name ofType { kind name } } } } } } } }";

/// The body of the introspection request.
pub fn introspection_request_body() -> Vec<u8> {
    json!({ "query": INTROSPECTION_QUERY })
        .to_string()
        .into_bytes()
}

/// The server's messages when an introspection answer is only `errors`
/// (introspection disabled or not allowed), one line; `None` for an answer
/// that carries a schema, or that is not a GraphQL answer at all.
pub fn introspection_refusal(document: &Value) -> Option<String> {
    if schema_of(document).is_some() {
        return None;
    }
    let messages: Vec<String> = document
        .get("errors")?
        .as_array()?
        .iter()
        .map(|error| {
            error
                .get("message")
                .and_then(Value::as_str)
                .map_or_else(|| error.to_string(), sanitize_text)
        })
        .collect();
    (!messages.is_empty()).then(|| messages.join("; "))
}

fn schema_of(document: &Value) -> Option<&Map<String, Value>> {
    document
        .get("data")
        .and_then(|data| data.get("__schema"))
        .or_else(|| document.get("__schema"))
        .and_then(Value::as_object)
}

/// The operations of the schema, each sent as `POST <endpoint>` (the
/// endpoint's path under `base_url`).
pub fn normalize_graphql(document: &Value, endpoint: &str) -> Result<ApiSpec, String> {
    let schema = schema_of(document)
        .ok_or_else(|| "not a GraphQL introspection result: there is no `__schema`".to_string())?;
    let types: Map<String, Value> = schema
        .get("types")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|kind| Some((kind.get("name")?.as_str()?.to_string(), kind.clone())))
        .collect();
    let reader = Types { types: &types };
    let mut operations = Vec::new();
    for (root, key) in [("query", "queryType"), ("mutation", "mutationType")] {
        let Some(root_type) = schema
            .get(key)
            .and_then(|root| root.get("name"))
            .and_then(Value::as_str)
            .and_then(|name| types.get(name))
        else {
            continue;
        };
        for field in fields(root_type, "fields") {
            operations.push(reader.operation(root, field, endpoint));
        }
    }
    Ok(ApiSpec {
        title: "GraphQL schema".to_string(),
        version: String::new(),
        description: schema
            .get("description")
            .and_then(Value::as_str)
            .map(paragraphs),
        server: None,
        base_url: None,
        operations,
        warnings: Vec::new(),
    })
}

/// The objects of `kind[key]` (`fields`, `inputFields`, `args`).
fn fields<'a>(kind: &'a Value, key: &str) -> impl Iterator<Item = &'a Map<String, Value>> {
    kind.get(key)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_object)
}

fn text(object: &Map<String, Value>, key: &str) -> Option<String> {
    object.get(key).and_then(Value::as_str).map(sanitize_text)
}

/// A description with its line breaks kept and every other control removed.
fn paragraphs(text: &str) -> String {
    text.split('\n')
        .map(sanitize_text)
        .collect::<Vec<_>>()
        .join("\n")
}

/// `IssueCreateInput!`, `[String!]`: a type reference as GraphQL writes it.
fn type_text(reference: &Value) -> String {
    let inner = || reference.get("ofType").map(type_text).unwrap_or_default();
    match reference.get("kind").and_then(Value::as_str) {
        Some("NON_NULL") => format!("{}!", inner()),
        Some("LIST") => format!("[{}]", inner()),
        _ => sanitize_text(
            reference
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_default(),
        ),
    }
}

/// The named types of the schema.
struct Types<'t> {
    types: &'t Map<String, Value>,
}

impl Types<'_> {
    fn operation(&self, root: &str, field: &Map<String, Value>, endpoint: &str) -> Operation {
        let name = text(field, "name").unwrap_or_default();
        let description = field.get("description").and_then(Value::as_str);
        let arguments: Vec<&Map<String, Value>> = field
            .get("args")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_object)
            .collect();
        let request_body = (!arguments.is_empty()).then(|| {
            let properties: Vec<Property> = arguments
                .iter()
                .map(|argument| self.input_property(argument, 0, &mut Vec::new()))
                .collect();
            let signature: Vec<String> = arguments
                .iter()
                .map(|argument| {
                    format!(
                        "{}: {}",
                        text(argument, "name").unwrap_or_default(),
                        argument.get("type").map(type_text).unwrap_or_default()
                    )
                })
                .collect();
            RequestBody {
                content_type: "application/json".to_string(),
                encoding: Default::default(),
                other_content_types: Vec::new(),
                required: properties.iter().any(|property| property.required),
                schema: Schema {
                    type_name: "object".to_string(),
                    properties,
                    ..Schema::default()
                },
                description: Some(format!("GraphQL variables: {}", signature.join(", "))),
            }
        });
        let return_type = field.get("type").cloned().unwrap_or(Value::Null);
        Operation {
            id: format!("{root}.{name}"),
            has_operation_id: true,
            method: "POST".to_string(),
            path: sanitize_text(endpoint),
            summary: description
                .and_then(|text| text.lines().next())
                .map(sanitize_text)
                .filter(|line| !line.is_empty()),
            description: description.map(paragraphs),
            tags: vec![root.to_string()],
            scopes: Vec::new(),
            parameters: Vec::new(),
            request_body,
            response: Some(Response {
                status: "200".to_string(),
                content_type: "application/json".to_string(),
                other_content_types: Vec::new(),
                schema: self.output_schema(&return_type, 0, &mut Vec::new()),
                description: Some(type_text(&return_type)),
            }),
            deprecated: field
                .get("isDeprecated")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            external_docs: None,
            unsupported: Vec::new(),
            graphql: Some(GraphQlField {
                root: root.to_string(),
                name,
                arguments: arguments
                    .iter()
                    .map(|argument| {
                        (
                            text(argument, "name").unwrap_or_default(),
                            argument.get("type").map(type_text).unwrap_or_default(),
                        )
                    })
                    .collect(),
                default_selection: self.default_selection(&return_type),
            }),
        }
    }

    /// What is selected of the type `reference` names. One the schema does not
    /// have takes no selection that kurama knows of.
    fn default_selection(&self, reference: &Value) -> DefaultSelection {
        let kind = self.types.get(named_type(reference));
        let Some(kind) = kind.filter(|kind| !is_leaf(kind)) else {
            return DefaultSelection::Scalar;
        };
        let (leaves, others): (Vec<_>, Vec<_>) =
            fields(kind, "fields").partition(|field| self.has_leaf_type(field));
        let selected: Vec<String> = leaves
            .iter()
            .filter(|field| required_arguments(field).next().is_none())
            .filter_map(|field| text(field, "name"))
            .collect();
        if !selected.is_empty() {
            return DefaultSelection::Fields(selected);
        }
        // The type of a union has no fields, and those of its members have.
        let members = || {
            fields(kind, "possibleTypes")
                .filter_map(|member| text(member, "name"))
                .map(|name| format!("... on {name} {{ __typename }}"))
        };
        let example = leaves.iter().chain(&others).next();
        DefaultSelection::Missing {
            example: example
                .map(|field| self.selected_field(field, value_place))
                .or_else(|| members().next())
                .unwrap_or_default(),
            fields: fields(kind, "fields")
                .map(|field| self.selected_field(field, str::to_string))
                .chain(members())
                .collect(),
        }
    }

    fn has_leaf_type(&self, field: &Map<String, Value>) -> bool {
        field
            .get("type")
            .and_then(|reference| self.types.get(named_type(reference)))
            .is_some_and(is_leaf)
    }

    /// `price(currency: String!)`, `nodes { __typename }`: a field as a
    /// selection has it, with what `value` makes of the type of each argument
    /// it needs. Every type has the field `__typename`.
    fn selected_field(&self, field: &Map<String, Value>, value: fn(&str) -> String) -> String {
        let mut written = text(field, "name").unwrap_or_default();
        let arguments: Vec<String> = required_arguments(field)
            .map(|argument| {
                let name = text(argument, "name").unwrap_or_default();
                let kind = argument.get("type").map(type_text).unwrap_or_default();
                format!("{name}: {}", value(&kind))
            })
            .collect();
        if !arguments.is_empty() {
            written.push_str(&format!("({})", arguments.join(", ")));
        }
        if !self.has_leaf_type(field) {
            written.push_str(" { __typename }");
        }
        written
    }

    fn input_property(
        &self,
        value: &Map<String, Value>,
        depth: usize,
        stack: &mut Vec<String>,
    ) -> Property {
        let reference = value.get("type").cloned().unwrap_or(Value::Null);
        Property {
            name: text(value, "name").unwrap_or_default(),
            required: is_required(value),
            schema: self.schema(&reference, depth, stack, Direction::Input),
        }
    }

    fn output_schema(&self, reference: &Value, depth: usize, stack: &mut Vec<String>) -> Schema {
        self.schema(reference, depth, stack, Direction::Output)
    }

    /// The schema of a type reference: `NON_NULL` unwrapped, `LIST` an
    /// array, a named type by its kind.
    fn schema(
        &self,
        reference: &Value,
        depth: usize,
        stack: &mut Vec<String>,
        direction: Direction,
    ) -> Schema {
        match reference.get("kind").and_then(Value::as_str) {
            Some("NON_NULL") => self.schema(&reference["ofType"], depth, stack, direction),
            Some("LIST") => Schema {
                type_name: "array".to_string(),
                items: Some(Box::new(self.schema(
                    &reference["ofType"],
                    depth,
                    stack,
                    direction,
                ))),
                ..Schema::default()
            },
            _ => {
                let name = reference
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                self.named(name, depth, stack, direction)
            }
        }
    }

    fn named(
        &self,
        name: &str,
        depth: usize,
        stack: &mut Vec<String>,
        direction: Direction,
    ) -> Schema {
        let Some(kind) = self.types.get(name) else {
            return Schema::default();
        };
        match kind.get("kind").and_then(Value::as_str) {
            Some("SCALAR") => Schema {
                type_name: scalar_type(name).to_string(),
                ..Schema::default()
            },
            Some("ENUM") => Schema {
                type_name: "string".to_string(),
                enum_values: fields(kind, "enumValues")
                    .filter_map(|value| text(value, "name"))
                    .map(Value::String)
                    .collect(),
                ..Schema::default()
            },
            Some("OBJECT" | "INTERFACE" | "INPUT_OBJECT") => {
                let bound = match direction {
                    Direction::Input => GRAPHQL.input_depth,
                    Direction::Output => GRAPHQL.response_depth,
                };
                let bare = |limitation| Schema {
                    type_name: "object".to_string(),
                    limitations: vec![limitation],
                    ..Schema::default()
                };
                if stack.iter().any(|seen| seen == name) {
                    return bare(SchemaLimitation::Cycle {
                        reference: sanitize_text(name),
                    });
                }
                if depth >= bound {
                    return bare(SchemaLimitation::DepthBound);
                }
                stack.push(name.to_string());
                let properties = match direction {
                    Direction::Input => fields(kind, "inputFields")
                        .map(|field| self.input_property(field, depth + 1, stack))
                        .collect(),
                    Direction::Output => fields(kind, "fields")
                        .map(|field| {
                            let reference = field.get("type").cloned().unwrap_or(Value::Null);
                            Property {
                                name: text(field, "name").unwrap_or_default(),
                                required: is_non_null(&reference),
                                schema: self.output_schema(&reference, depth + 1, stack),
                            }
                        })
                        .collect(),
                };
                stack.pop();
                Schema {
                    type_name: "object".to_string(),
                    properties,
                    ..Schema::default()
                }
            }
            // A union's members have fields of their own; which one comes
            // back is the server's choice.
            _ => Schema {
                type_name: "object".to_string(),
                ..Schema::default()
            },
        }
    }
}

#[derive(Clone, Copy)]
enum Direction {
    Input,
    Output,
}

/// Whether a named type is a scalar or an enum: a field that takes no
/// selection of its own.
fn is_leaf(kind: &Value) -> bool {
    matches!(
        kind.get("kind").and_then(Value::as_str),
        Some("SCALAR" | "ENUM")
    )
}

/// The type a reference names under its `NON_NULL` and `LIST` wrappers.
fn named_type(reference: &Value) -> &str {
    match reference.get("ofType") {
        Some(inner) if !inner.is_null() => named_type(inner),
        _ => reference
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or_default(),
    }
}

/// Whether an argument or an input field has to be given: it is non-null and
/// has no default.
fn is_required(value: &Map<String, Value>) -> bool {
    value.get("type").is_some_and(is_non_null)
        && value.get("defaultValue").is_none_or(Value::is_null)
}

fn required_arguments(field: &Map<String, Value>) -> impl Iterator<Item = &Map<String, Value>> {
    let arguments = field.get("args").and_then(Value::as_array);
    let arguments = arguments.into_iter().flatten().filter_map(Value::as_object);
    arguments.filter(|argument| is_required(argument))
}

/// Where the value of an argument of a type goes: a text has quotes.
fn value_place(kind: &str) -> String {
    match kind {
        "String!" | "ID!" => "\"...\"".into(),
        _ => "...".into(),
    }
}

fn is_non_null(reference: &Value) -> bool {
    reference.get("kind").and_then(Value::as_str) == Some("NON_NULL")
}

/// The JSON type of a scalar; a custom scalar (`DateTime`, `JSON`) says
/// nothing about its JSON form.
fn scalar_type(name: &str) -> &'static str {
    match name {
        "Int" => "integer",
        "Float" => "number",
        "Boolean" => "boolean",
        "String" | "ID" => "string",
        _ => "",
    }
}

#[cfg(test)]
#[path = "graphql_tests.rs"]
mod tests;
