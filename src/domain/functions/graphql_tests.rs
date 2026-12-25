//! Tests of the operations a GraphQL schema has.

use super::*;

fn linear() -> ApiSpec {
    let document: Value = serde_json::from_str(include_str!(
        "../../../tests/fixtures/openapi/graphql-linear.json"
    ))
    .unwrap();
    normalize_graphql(&document, "/graphql").unwrap()
}

fn operation<'a>(spec: &'a ApiSpec, id: &str) -> &'a Operation {
    spec.operations.iter().find(|op| op.id == id).unwrap()
}

#[test]
fn root_fields_of_query_and_mutation_are_operations_on_the_endpoint() {
    let spec = linear();
    let ids: Vec<&str> = spec.operations.iter().map(|op| op.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "query.attachmentIssue",
            "query.issue",
            "query.viewer",
            "query.issues",
            "mutation.issueCreate"
        ]
    );
    for op in &spec.operations {
        assert_eq!((op.method.as_str(), op.path.as_str()), ("POST", "/graphql"));
        assert!(op.unsupported.is_empty(), "{}", op.id);
    }
    assert!(operation(&spec, "query.attachmentIssue").deprecated);
    assert!(!operation(&spec, "query.viewer").deprecated);
    assert_eq!(operation(&spec, "mutation.issueCreate").tags, ["mutation"]);
}

#[test]
fn each_operation_names_its_field_the_argument_types_and_the_default_selection() {
    let spec = linear();
    let field = |id: &str| operation(&spec, id).graphql.clone().unwrap();
    let issues = field("query.issues");
    assert_eq!(
        (issues.root.as_str(), issues.name.as_str()),
        ("query", "issues")
    );
    assert_eq!(
        issues.arguments,
        [
            ("first".to_string(), "Int".to_string()),
            ("includeArchived".to_string(), "Boolean".to_string())
        ]
    );
    let selected = |fields: &[&str]| {
        DefaultSelection::Fields(fields.iter().map(|name| name.to_string()).collect())
    };
    assert_eq!(
        field("query.viewer").default_selection,
        selected(&["id", "createdAt", "name", "email", "admin"])
    );
    let create = field("mutation.issueCreate");
    assert_eq!(create.root, "mutation");
    assert_eq!(
        create.arguments,
        [("input".to_string(), "IssueCreateInput!".to_string())]
    );
    assert_eq!(
        create.default_selection,
        selected(&["lastSyncId", "success"])
    );
    let scalar = json!({"__schema": {"queryType": {"name": "Q"}, "types": [
        {"kind": "OBJECT", "name": "Q", "fields": [{"name": "count", "args": [],
            "type": {"kind": "NON_NULL", "ofType": {"kind": "SCALAR", "name": "Int"}}}]},
        {"kind": "SCALAR", "name": "Int"}
    ]}});
    let spec = normalize_graphql(&scalar, "/g").unwrap();
    assert_eq!(
        spec.operations[0]
            .graphql
            .as_ref()
            .unwrap()
            .default_selection,
        DefaultSelection::Scalar
    );
}

/// Every form that is named can be sent, once a value or a selection is in
/// the place of the dots.
#[test]
fn a_type_without_a_default_selection_names_its_fields_as_a_selection_has_them() {
    let document: Value = serde_json::from_str(include_str!(
        "../../../tests/fixtures/openapi/graphql-shop.json"
    ))
    .unwrap();
    let shop = normalize_graphql(&document, "/graphql").unwrap();
    for (spec, id, form, forms) in [
        (
            &shop,
            "query.product",
            r#"price(currency: "...")"#,
            &[
                "parts { __typename }",
                "price(currency: String!)",
                "title(languages: [String!]!, form: Form!)",
                "supplier(id: ID!) { __typename }",
            ][..],
        ),
        (
            &shop,
            "query.found",
            "... on Part { __typename }",
            &[
                "... on Part { __typename }",
                "... on Supplier { __typename }",
            ],
        ),
        (
            &linear(),
            "query.issues",
            "nodes { __typename }",
            &["nodes { __typename }"],
        ),
    ] {
        assert_eq!(
            operation(spec, id)
                .graphql
                .clone()
                .unwrap()
                .default_selection,
            DefaultSelection::Missing {
                example: form.into(),
                fields: forms.iter().map(|form| form.to_string()).collect(),
            }
        );
    }
}

/// Without a value for it the server refuses the whole query.
#[test]
fn a_field_with_a_required_argument_is_no_default_selection() {
    let mut document: Value = serde_json::from_str(include_str!(
        "../../../tests/fixtures/openapi/graphql-github.json"
    ))
    .unwrap();
    let selected = |document: &Value| {
        let spec = normalize_graphql(document, "/graphql").unwrap();
        let viewer = operation(&spec, "query.viewer").graphql.clone();
        match viewer.unwrap().default_selection {
            DefaultSelection::Fields(fields) => fields,
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(selected(&document), ["avatarUrl", "login", "name"]);
    let account = &mut document["data"]["__schema"]["types"][1]["fields"][1]["args"][0];
    assert_eq!(account["name"], "accountLogin");
    account["defaultValue"] = json!("\"github\"");
    assert_eq!(
        selected(&document),
        ["avatarUrl", "isSponsoredBy", "login", "name"],
        "an argument with a default is not required"
    );
}

#[test]
fn arguments_are_the_variables_and_an_input_object_names_its_required_fields() {
    let spec = linear();
    let create = operation(&spec, "mutation.issueCreate");
    let body = create.request_body.as_ref().unwrap();
    assert!(body.required);
    assert_eq!(
        body.description.as_deref(),
        Some("GraphQL variables: input: IssueCreateInput!")
    );
    assert_eq!(body.schema.skeleton(), json!({"input": {"teamId": ""}}));
    assert!(
        body.schema
            .optional_properties()
            .contains(&"input.title".to_string())
    );
    assert!(operation(&spec, "query.viewer").request_body.is_none());
    let issue = operation(&spec, "query.issue")
        .request_body
        .as_ref()
        .unwrap();
    assert_eq!(issue.schema.skeleton(), json!({"id": ""}));
}

#[test]
fn the_return_type_is_the_response_to_the_depth_bound() {
    let spec = linear();
    let viewer = operation(&spec, "query.viewer").response.as_ref().unwrap();
    assert_eq!(viewer.description.as_deref(), Some("User!"));
    assert_eq!(viewer.schema.shape()["name"], json!("string"));
    assert_eq!(viewer.schema.shape()["admin"], json!("boolean"));
    assert_eq!(viewer.schema.shape()["createdAt"], json!("any"));
    let issue = operation(&spec, "query.issue").response.as_ref().unwrap();
    // Issue (level 1) -> assignee: User (level 2) -> nothing deeper here;
    // IssuePayload (1) -> issue: Issue (2) -> assignee: User is bare.
    assert_eq!(issue.schema.shape()["assignee"]["name"], json!("string"));
    assert_eq!(issue.schema.shape()["labelIds"], json!(["string"]));
    let payload = operation(&spec, "mutation.issueCreate")
        .response
        .as_ref()
        .unwrap();
    let assignee = &payload.schema.properties[1].schema.properties[5];
    assert_eq!(assignee.name, "assignee");
    assert_eq!(assignee.schema.limitations, [SchemaLimitation::DepthBound]);
    assert!(assignee.schema.properties.is_empty());
}

#[test]
fn a_type_already_expanded_ends_in_a_cycle() {
    let types = json!({"__schema": {"queryType": {"name": "Query"}, "types": [
        {"kind": "OBJECT", "name": "Query", "fields": [
            {"name": "node", "args": [], "type": {"kind": "OBJECT", "name": "Node"}}]},
        {"kind": "OBJECT", "name": "Node", "fields": [
            {"name": "parent", "args": [], "type": {"kind": "OBJECT", "name": "Node"}}]}
    ]}});
    let spec = normalize_graphql(&types, "/gql").unwrap();
    let node = &spec.operations[0].response.as_ref().unwrap().schema;
    assert_eq!(
        node.properties[0].schema.limitations,
        [SchemaLimitation::Cycle {
            reference: "Node".into()
        }]
    );
}

#[test]
fn an_answer_with_errors_only_is_a_refusal() {
    let refused: Value = serde_json::from_str(include_str!(
        "../../../tests/fixtures/openapi/graphql-refused.json"
    ))
    .unwrap();
    assert_eq!(
        introspection_refusal(&refused).as_deref(),
        Some("GraphQL introspection is not allowed, but the query contained __schema or __type")
    );
    assert!(normalize_graphql(&refused, "/graphql").is_err());
    let linear: Value = serde_json::from_str(include_str!(
        "../../../tests/fixtures/openapi/graphql-linear.json"
    ))
    .unwrap();
    assert_eq!(introspection_refusal(&linear), None);
    assert_eq!(introspection_refusal(&json!({"openapi": "3.0.0"})), None);
    let error = normalize_graphql(&json!({"openapi": "3.0.0"}), "/graphql").unwrap_err();
    assert!(error.contains("no `__schema`"), "{error}");
}

#[test]
fn the_schema_object_alone_is_accepted_and_strings_are_terminal_safe() {
    let document = json!({"__schema": {"mutationType": {"name": "M"}, "types": [
        {"kind": "OBJECT", "name": "M", "fields": [{
            "name": "go\u{1b}[31m", "description": "Go\u{202e} on\nnow", "args": [],
            "type": {"kind": "SCALAR", "name": "Boolean"}}]},
        {"kind": "SCALAR", "name": "Boolean"}
    ]}});
    let spec = normalize_graphql(&document, "/g").unwrap();
    let op = &spec.operations[0];
    assert_eq!(op.id, "mutation.go[31m");
    assert_eq!(op.summary.as_deref(), Some("Go on"));
    assert_eq!(op.description.as_deref(), Some("Go on\nnow"));
}

#[test]
fn the_introspection_request_is_one_query() {
    let body: Value = serde_json::from_slice(&introspection_request_body()).unwrap();
    assert_eq!(body["query"], INTROSPECTION_QUERY);
    assert!(INTROSPECTION_QUERY.starts_with("query IntrospectionQuery { __schema"));
}
