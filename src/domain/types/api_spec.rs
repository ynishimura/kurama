//! The API description `kurama api` explores: one `ApiSpec` normalized from
//! an OpenAPI 3.0 / 3.1 or Swagger 2.0 document (`functions::openapi`) or a
//! Google Discovery Document (`functions::discovery`), a
//! list of `Operation`s with their parameters, request/response bodies and scopes, and
//! a `Schema` reduced to what the CLI and the explorer show: the type, the
//! enum, an example and the properties a request body skeleton needs.

use std::collections::BTreeMap;

use serde_json::{Map, Value};

/// The kind of document an API description is, named by the `[api.*]` key
/// that configures it; each is normalized into the same `ApiSpec`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpecFormat {
    /// `openapi`: OpenAPI 3.x or Swagger 2.0, JSON or YAML.
    OpenApi,
    /// `discovery`: a Google Discovery Document.
    Discovery,
    /// `graphql`: the schema of a GraphQL endpoint, from introspection or
    /// from a saved introspection result (`graphql_schema`).
    GraphQl(GraphQlEndpoint),
    /// A file opened by its path, which no key names: its content says
    /// whether it is OpenAPI, Swagger or a Discovery Document.
    ByContent,
}

/// Where a GraphQL API takes its operations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GraphQlEndpoint {
    /// The endpoint's path under `base_url` (`/graphql`).
    pub path: String,
}

/// A normalized API description.
#[derive(Debug, Clone, PartialEq)]
pub struct ApiSpec {
    pub title: String,
    pub version: String,
    pub description: Option<String>,
    /// The first server URL of the document as it writes it; informational,
    /// the profile's `base_url` is what requests go to.
    pub server: Option<String>,
    /// The first server a request can be sent to, for a description opened
    /// by its path: an absolute http(s) URL, its variables at their defaults.
    pub base_url: Option<String>,
    /// In document order: paths as written, methods in `METHODS` order.
    pub operations: Vec<Operation>,
    /// What the normalizer could not represent (external `$ref`, `formData`
    /// or `cookie` parameters), one line each.
    pub warnings: Vec<String>,
}

/// One HTTP operation of the description.
#[derive(Debug, Clone, PartialEq)]
pub struct Operation {
    /// `operationId`, or `METHOD /path` when the document has none.
    pub id: String,
    pub has_operation_id: bool,
    /// Upper case.
    pub method: String,
    /// The path template, `/repos/{owner}/{repo}/issues`.
    pub path: String,
    pub summary: Option<String>,
    pub description: Option<String>,
    pub tags: Vec<String>,
    /// OAuth scopes the operation's security requirements name; the
    /// document's top-level requirements when the operation has none.
    pub scopes: Vec<String>,
    /// Path, query and header parameters, path-level ones included; those of
    /// the path come first.
    pub parameters: Vec<Parameter>,
    pub request_body: Option<RequestBody>,
    /// The selected success response, when its body has a schema.
    pub response: Option<Response>,
    pub deprecated: bool,
    pub external_docs: Option<String>,
    /// Inputs kurama cannot send (`formData` and `cookie` parameters); the
    /// operation is listed but a call is refused.
    pub unsupported: Vec<String>,
    /// The root field a GraphQL operation calls; `None` for an HTTP
    /// operation.
    pub graphql: Option<GraphQlField>,
}

/// A root field of a GraphQL schema: what the query document of
/// `query.<name>` / `mutation.<name>` is written from.
#[derive(Debug, Clone, PartialEq)]
pub struct GraphQlField {
    /// `query` or `mutation`.
    pub root: String,
    pub name: String,
    /// Every argument, in schema order, with its type as GraphQL writes it
    /// (`first`, `Int`; `input`, `IssueCreateInput!`).
    pub arguments: Vec<(String, String)>,
    pub default_selection: DefaultSelection,
}

/// What is selected on the value of a root field when nothing is named.
#[derive(Debug, Clone, PartialEq)]
pub enum DefaultSelection {
    /// The value is a scalar or an enum, which takes no selection.
    Scalar,
    /// The scalar and enum fields that need no argument.
    Fields(Vec<String>),
    /// There is no such field. `fields` are the ones there are, as a selection
    /// has them, with the types of the arguments they need; `example` is one of them
    /// with places for the values.
    Missing {
        example: String,
        fields: Vec<String>,
    },
}

impl Operation {
    /// `GET /repos/{owner}/{repo}/issues`.
    pub fn label(&self) -> String {
        format!("{} {}", self.method, self.path)
    }

    /// The parameter each `-P` is for, given their names in order, as its
    /// place in `parameters`: OpenAPI tells parameters apart by name and
    /// location, so a name goes to the next one that has it, a required one
    /// first. When all have a value it is the query one, which repeats.
    pub fn place_names<'n>(&self, names: impl IntoIterator<Item = &'n str>) -> Vec<Option<usize>> {
        let mut places: Vec<Option<usize>> = Vec::new();
        for name in names {
            let mut named = self.parameters_named(name);
            named.sort_by_key(|index| !self.parameters[*index].required);
            let is_query =
                |index: &&usize| self.parameters[**index].location == ParameterLocation::Query;
            let place = named
                .iter()
                .find(|index| !places.contains(&Some(**index)))
                .or_else(|| named.iter().find(is_query))
                .or(named.first())
                .copied();
            places.push(place);
        }
        places
    }

    /// The places in `parameters` of the ones of that name, else of the
    /// headers that differ from it in case only.
    pub fn parameters_named(&self, name: &str) -> Vec<usize> {
        let places = |is_named: &dyn Fn(&Parameter) -> bool| -> Vec<usize> {
            (0..self.parameters.len())
                .filter(|index| is_named(&self.parameters[*index]))
                .collect()
        };
        let exact = places(&|p| p.name == name);
        if !exact.is_empty() {
            return exact;
        }
        places(&|p| p.location == ParameterLocation::Header && p.name.eq_ignore_ascii_case(name))
    }
}

/// Where a parameter goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParameterLocation {
    Path,
    Query,
    Header,
}

impl ParameterLocation {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Path => "path",
            Self::Query => "query",
            Self::Header => "header",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Parameter {
    pub name: String,
    pub location: ParameterLocation,
    pub required: bool,
    pub schema: Schema,
    /// `None` for a value that is sent as it is typed: the description gives
    /// the text by `content`.
    pub style: Option<ValueStyle>,
    pub description: Option<String>,
}

/// How an object or a list is written: the `style` and `explode` of its
/// parameter. The examples are `created` with `{"gte": 1, "lt": 5}` and
/// `tags` with `["a", "b"]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValueStyle {
    /// `form`: `gte=1&lt=5`, `tags=a&tags=b`.
    Exploded,
    /// `deepObject`: `created[gte]=1&created[lt]=5`. OpenAPI has no form for
    /// a list, which is `tags[]=a&tags[]=b`, as the servers of this style
    /// read it.
    Brackets,
    /// `form` without `explode`: `created=gte,1,lt,5`, `tags=a,b`. The
    /// delimiter is the one of the style, as a query has it. A path and a
    /// header have it too (`simple`).
    Joined(&'static str),
}

#[derive(Debug, Clone, PartialEq)]
pub struct RequestBody {
    /// `application/json` when the operation accepts it, otherwise the
    /// first media type it lists.
    pub content_type: String,
    /// The other media types the operation accepts, whose schemas are not
    /// read.
    pub other_content_types: Vec<String>,
    /// How the members of a form are written where the description says it,
    /// as `Parameter::style` has it.
    pub encoding: BTreeMap<String, Option<ValueStyle>>,
    pub required: bool,
    pub schema: Schema,
    pub description: Option<String>,
}

/// The first known response shape: 200, 201, another 2xx, then default.
#[derive(Debug, Clone, PartialEq)]
pub struct Response {
    pub status: String,
    pub content_type: String,
    /// The other media types of the response, whose schemas are not read.
    pub other_content_types: Vec<String>,
    pub schema: Schema,
    pub description: Option<String>,
}

/// A JSON schema reduced to what is shown, validated and put into a body
/// skeleton. `$ref`s inside the document are resolved (to a bounded depth);
/// an external one stays in `unresolved_ref`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Schema {
    /// `string`, `integer`, `number`, `boolean`, `array`, `object`, or
    /// empty when the document does not say.
    pub type_name: String,
    pub enum_values: Vec<Value>,
    pub default: Option<Value>,
    pub example: Option<Value>,
    pub items: Option<Box<Schema>>,
    /// The properties the document names, also those it only requires.
    pub properties: Vec<Property>,
    /// The values of a map: `additionalProperties` that is a schema.
    pub additional_properties: Option<Box<Schema>>,
    /// The other keywords that limit a value (`pattern`, `maximum`), as the
    /// document writes them. Shown, never checked.
    pub constraints: Map<String, Value>,
    pub unresolved_ref: Option<String>,
    /// What the reduction of this schema object left out.
    pub limitations: Vec<SchemaLimitation>,
}

/// The type of a schema that names none, where a list of types is written.
pub const ANY_TYPE: &str = "any";

/// Something the reduction of one schema object left out, so a contract
/// can say so instead of presenting the reduced schema as the whole.
#[derive(Debug, Clone, PartialEq)]
pub enum SchemaLimitation {
    /// `oneOf` / `anyOf`: only the first of `alternatives` is kept.
    FirstAlternativeOnly {
        keyword: &'static str,
        alternatives: usize,
        /// The types the ones left out name, [`ANY_TYPE`] where one names none.
        types: Vec<String>,
    },
    /// A `$ref` back to one already being followed ends in a bare object.
    Cycle { reference: String },
    /// Nesting past the depth bound is not read.
    DepthBound,
    /// A 3.1 `type` array: the entries other than the type kept.
    OtherTypes { types: Vec<String> },
    /// A `$ref` that does not resolve is one of the parts of this schema.
    UnresolvedPart { reference: String },
    /// A keyword whose rule is not in the schema: it points into the document
    /// by a `$ref`, or two parts have it with values no one value says.
    KeywordNotRead { keyword: String },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Property {
    pub name: String,
    pub required: bool,
    pub schema: Schema,
}

impl Schema {
    /// The schema `false`, which no value fits: `not` anything.
    pub fn never() -> Self {
        let mut schema = Self::default();
        schema
            .constraints
            .insert("not".into(), Value::Object(Map::new()));
        schema
    }

    pub fn is_never(&self) -> bool {
        *self == Self::never()
    }

    /// The types this schema names: the one kept, then the others of its type
    /// array. None is any.
    pub fn own_types(&self) -> Vec<String> {
        let kept = Some(&self.type_name).filter(|name| !name.is_empty());
        let others = self
            .limitations
            .iter()
            .find_map(|limitation| match limitation {
                SchemaLimitation::OtherTypes { types } => Some(types.as_slice()),
                _ => None,
            })
            .unwrap_or_default();
        kept.into_iter().chain(others).cloned().collect()
    }

    /// Name these types: the first that is not `null` is kept as the type,
    /// the others as a limitation.
    pub fn set_types(&mut self, mut types: Vec<String>) {
        self.limitations
            .retain(|limitation| !matches!(limitation, SchemaLimitation::OtherTypes { .. }));
        self.type_name.clear();
        if types.is_empty() {
            return;
        }
        let kept = types.iter().position(|name| name != "null").unwrap_or(0);
        self.type_name = types.remove(kept);
        if !types.is_empty() {
            self.limitations
                .insert(0, SchemaLimitation::OtherTypes { types });
        }
    }

    /// Whether the type and the enum are those of one alternative among
    /// several, so that a value which does not fit them may be right.
    pub fn is_one_of_several(&self) -> bool {
        self.limitations.iter().any(|limitation| match limitation {
            SchemaLimitation::FirstAlternativeOnly { .. } => true,
            SchemaLimitation::OtherTypes { types } => {
                self.enum_values.is_empty() && types.iter().any(|name| name != "null")
            }
            SchemaLimitation::Cycle { .. }
            | SchemaLimitation::DepthBound
            | SchemaLimitation::UnresolvedPart { .. }
            | SchemaLimitation::KeywordNotRead { .. } => false,
        })
    }

    /// Whether this schema or one of the alternatives left out names the type,
    /// [`ANY_TYPE`] where it names none.
    pub fn takes(&self, type_name: &str) -> bool {
        let own = self.own_types();
        let is_named = |types: &[String]| types.iter().any(|name| name == type_name);
        (own.is_empty() && type_name == ANY_TYPE)
            || is_named(&own)
            || self.limitations.iter().any(|limitation| {
                matches!(limitation, SchemaLimitation::FirstAlternativeOnly { types, .. } if is_named(types))
            })
    }

    /// The enum, where it has all the values this schema takes: that of one
    /// alternative among several has not.
    pub fn known_values(&self) -> &[Value] {
        let is_first_only = self
            .limitations
            .iter()
            .any(|limitation| matches!(limitation, SchemaLimitation::FirstAlternativeOnly { .. }));
        match is_first_only {
            true => &[],
            false => &self.enum_values,
        }
    }

    /// The complete response shape, including optional properties. Scalar
    /// leaves name their type; example/default values are not response types.
    pub fn shape(&self) -> Value {
        // Destructured without `..` on purpose: a field added to `Schema`
        // has to be answered for by every projection below, or this stops
        // compiling. `shape` once forgot `unresolved_ref` and printed an
        // external `$ref` as `any` while the other two named it.
        let Schema {
            type_name,
            enum_values: _,
            default: _,
            example: _,
            items,
            properties,
            additional_properties: _,
            constraints: _,
            unresolved_ref,
            limitations: _,
        } = self;
        if let Some(reference) = unresolved_ref {
            return Value::String(format!("<$ref {reference}>"));
        }
        match type_name.as_str() {
            "array" => Value::Array(
                items
                    .as_ref()
                    .map(|items| vec![items.shape()])
                    .unwrap_or_default(),
            ),
            "object" => property_shapes(properties),
            _ if !properties.is_empty() => property_shapes(properties),
            "" => Value::String("any".into()),
            scalar => Value::String(scalar.to_string()),
        }
    }

    /// The type as the CLI and the explorer print it: `string`,
    /// `array<integer>`, `object`, `any`, or the enum values.
    pub fn display_type(&self) -> String {
        let Schema {
            type_name,
            enum_values: _,
            default: _,
            example: _,
            items,
            properties: _,
            additional_properties: _,
            constraints: _,
            unresolved_ref,
            limitations: _,
        } = self;
        let values = self.known_values();
        if !values.is_empty() {
            return values.iter().map(scalar_text).collect::<Vec<_>>().join("|");
        }
        if let Some(reference) = unresolved_ref {
            return format!("$ref {reference}");
        }
        match type_name.as_str() {
            "" => "any".to_string(),
            "array" => format!(
                "array<{}>",
                items
                    .as_ref()
                    .map(|items| items.display_type())
                    .unwrap_or_else(|| "any".to_string())
            ),
            other => other.to_string(),
        }
    }

    /// A value of this shape: the example, the default, the first enum
    /// value, or an empty value of the type, recursively for arrays and for
    /// the required properties of an object. Optional properties are left
    /// out: a document's examples would otherwise be sent as real values.
    pub fn skeleton(&self) -> Value {
        let Schema {
            type_name,
            enum_values,
            default,
            example,
            items,
            properties,
            additional_properties: _,
            constraints: _,
            unresolved_ref,
            limitations: _,
        } = self;
        if let Some(example) = example {
            return example.clone();
        }
        if let Some(default) = default {
            return default.clone();
        }
        if let Some(first) = enum_values.first() {
            return first.clone();
        }
        if let Some(reference) = unresolved_ref {
            return Value::String(format!("<$ref {reference}>"));
        }
        match type_name.as_str() {
            "string" => Value::String(String::new()),
            "integer" | "number" => Value::from(0),
            "boolean" => Value::Bool(false),
            "array" => Value::Array(
                items
                    .as_ref()
                    .map(|items| vec![items.skeleton()])
                    .unwrap_or_default(),
            ),
            "object" => required_properties(properties),
            _ if !properties.is_empty() => required_properties(properties),
            _ => Value::Null,
        }
    }

    /// The properties the skeleton leaves out, as paths (`labels`,
    /// `reviewer.email`, `assignees[].role`): the optional properties of
    /// every object the skeleton reaches.
    pub fn optional_properties(&self) -> Vec<String> {
        let mut paths = Vec::new();
        self.collect_optional("", &mut paths);
        paths
    }

    fn collect_optional(&self, prefix: &str, paths: &mut Vec<String>) {
        let Schema {
            type_name,
            enum_values,
            default,
            example,
            items,
            properties,
            additional_properties: _,
            constraints: _,
            unresolved_ref,
            limitations: _,
        } = self;
        // A seeded value (example, default, enum, `$ref`) is the skeleton
        // whole; the skeleton walks into arrays and properties only.
        if example.is_some()
            || default.is_some()
            || !enum_values.is_empty()
            || unresolved_ref.is_some()
        {
            return;
        }
        if type_name == "array" {
            if let Some(items) = items {
                items.collect_optional(&format!("{prefix}[]"), paths);
            }
            return;
        }
        for property in properties {
            let path = if prefix.is_empty() {
                property.name.clone()
            } else {
                format!("{prefix}.{}", property.name)
            };
            if property.required {
                property.schema.collect_optional(&path, paths);
            } else {
                paths.push(path);
            }
        }
    }
}

/// Every property, for `shape`.
fn property_shapes(properties: &[Property]) -> Value {
    Value::Object(
        properties
            .iter()
            .map(|property| (property.name.clone(), property.schema.shape()))
            .collect(),
    )
}

/// The required properties only, for `skeleton`.
fn required_properties(properties: &[Property]) -> Value {
    Value::Object(
        properties
            .iter()
            .filter(|property| property.required)
            .map(|property| (property.name.clone(), property.schema.skeleton()))
            .collect(),
    )
}

/// A scalar as text: strings without quotes, other values as JSON.
pub fn scalar_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn string() -> Schema {
        Schema {
            type_name: "string".into(),
            ..Schema::default()
        }
    }

    #[test]
    fn display_type_names_enums_arrays_and_unresolved_refs() {
        assert_eq!(string().display_type(), "string");
        assert_eq!(Schema::default().display_type(), "any");
        let state = Schema {
            enum_values: vec![json!("open"), json!("closed"), json!(1)],
            ..string()
        };
        assert_eq!(state.display_type(), "open|closed|1");
        let labels = Schema {
            type_name: "array".into(),
            items: Some(Box::new(string())),
            ..Schema::default()
        };
        assert_eq!(labels.display_type(), "array<string>");
        let external = Schema {
            unresolved_ref: Some("https://example.com/schema.json#/A".into()),
            ..Schema::default()
        };
        assert_eq!(
            external.display_type(),
            "$ref https://example.com/schema.json#/A"
        );
        assert_eq!(
            external.shape(),
            json!("<$ref https://example.com/schema.json#/A>")
        );
    }

    #[test]
    fn skeleton_prefers_example_then_default_then_enum_then_the_empty_value() {
        assert_eq!(string().skeleton(), json!(""));
        assert_eq!(
            Schema {
                example: Some(json!("octocat")),
                default: Some(json!("x")),
                ..string()
            }
            .skeleton(),
            json!("octocat")
        );
        assert_eq!(
            Schema {
                default: Some(json!(30)),
                type_name: "integer".into(),
                ..Schema::default()
            }
            .skeleton(),
            json!(30)
        );
        assert_eq!(
            Schema {
                enum_values: vec![json!("open"), json!("closed")],
                ..string()
            }
            .skeleton(),
            json!("open")
        );
        let issue = Schema {
            type_name: "object".into(),
            properties: vec![
                Property {
                    name: "title".into(),
                    required: true,
                    schema: string(),
                },
                Property {
                    name: "labels".into(),
                    required: false,
                    schema: Schema {
                        type_name: "array".into(),
                        items: Some(Box::new(string())),
                        ..Schema::default()
                    },
                },
                Property {
                    name: "draft".into(),
                    required: false,
                    schema: Schema {
                        type_name: "boolean".into(),
                        ..Schema::default()
                    },
                },
                Property {
                    name: "milestone".into(),
                    required: true,
                    schema: Schema {
                        unresolved_ref: Some("other.yaml#/M".into()),
                        ..Schema::default()
                    },
                },
                Property {
                    name: "reviewer".into(),
                    required: true,
                    schema: Schema {
                        type_name: "object".into(),
                        properties: vec![
                            Property {
                                name: "login".into(),
                                required: true,
                                schema: string(),
                            },
                            Property {
                                name: "email".into(),
                                required: false,
                                schema: string(),
                            },
                        ],
                        ..Schema::default()
                    },
                },
                Property {
                    name: "assignees".into(),
                    required: true,
                    schema: Schema {
                        type_name: "array".into(),
                        items: Some(Box::new(Schema {
                            type_name: "object".into(),
                            properties: vec![
                                Property {
                                    name: "login".into(),
                                    required: true,
                                    schema: string(),
                                },
                                Property {
                                    name: "role".into(),
                                    required: false,
                                    schema: string(),
                                },
                            ],
                            ..Schema::default()
                        })),
                        ..Schema::default()
                    },
                },
                Property {
                    name: "extra".into(),
                    required: false,
                    schema: Schema::default(),
                },
            ],
            ..Schema::default()
        };
        assert_eq!(
            issue.skeleton(),
            json!({
                "title": "",
                "milestone": "<$ref other.yaml#/M>",
                "reviewer": {"login": ""},
                "assignees": [{"login": ""}]
            }),
            "optional properties (labels, draft, extra, email, role) are left out at every level"
        );
        assert_eq!(
            issue.optional_properties(),
            [
                "labels",
                "draft",
                "reviewer.email",
                "assignees[].role",
                "extra"
            ],
            "the paths the skeleton leaves out, at every level it reaches"
        );
        assert_eq!(
            Schema {
                type_name: "array".into(),
                items: Some(Box::new(Schema {
                    type_name: "boolean".into(),
                    ..Schema::default()
                })),
                ..Schema::default()
            }
            .skeleton(),
            json!([false])
        );
    }

    fn parameter(name: &str, location: ParameterLocation) -> Parameter {
        Parameter {
            name: name.into(),
            location,
            required: false,
            schema: Schema::default(),
            style: None,
            description: None,
        }
    }

    fn operation() -> Operation {
        Operation {
            id: "issues/list".into(),
            has_operation_id: true,
            method: "GET".into(),
            path: "/repos/{owner}/issues".into(),
            summary: None,
            description: None,
            tags: vec![],
            scopes: vec![],
            parameters: vec![
                parameter("owner", ParameterLocation::Path),
                parameter("owner", ParameterLocation::Query),
                parameter("Owner", ParameterLocation::Header),
                parameter("X-Trace", ParameterLocation::Header),
            ],
            response: None,
            request_body: None,
            deprecated: false,
            external_docs: None,
            unsupported: vec![],
            graphql: None,
        }
    }

    #[test]
    fn a_header_is_named_in_any_case_where_no_parameter_has_the_name() {
        let operation = operation();
        assert_eq!(operation.label(), "GET /repos/{owner}/issues");
        for (name, places) in [
            ("owner", &[0, 1][..]),
            ("Owner", &[2]),
            ("OWNER", &[2]),
            ("x-trace", &[3]),
            ("repo", &[]),
        ] {
            assert_eq!(operation.parameters_named(name), places, "{name}");
        }
    }

    #[test]
    fn a_name_goes_to_the_next_parameter_that_has_it() {
        let mut operation = Operation {
            parameters: vec![
                parameter("id", ParameterLocation::Path),
                parameter("id", ParameterLocation::Query),
                parameter("id", ParameterLocation::Header),
                parameter("q", ParameterLocation::Header),
            ],
            ..operation()
        };
        for (names, places) in [
            (&["id"][..], &[Some(0)][..]),
            (&["id", "q", "id"], &[Some(0), Some(3), Some(1)]),
            (
                &["id", "id", "id", "id"],
                &[Some(0), Some(1), Some(2), Some(1)],
            ),
            (&["q", "q"], &[Some(3), Some(3)]),
            (&["none", "id"], &[None, Some(0)]),
        ] {
            assert_eq!(operation.place_names(names.to_vec()), places, "{names:?}");
        }
        operation.parameters[2].required = true;
        assert_eq!(
            operation.place_names(["id"]),
            [Some(2)],
            "the one that has to have a value comes first"
        );
    }
}
