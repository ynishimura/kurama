//! The servers an OpenAPI or Swagger document names: the first as it is written, and the first one a request can be sent to.

use serde_json::{Map, Value};

use super::openapi::sanitize_text;
use crate::domain::types::api_spec::scalar_text;
use crate::domain::types::base_url::check_base_url;

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Servers {
    /// The first one, as the document writes it: possibly relative, or with
    /// `{variables}`.
    pub first: Option<String>,
    /// The first absolute http(s) URL, with each variable at its default.
    pub base_url: Option<String>,
}

/// `servers` of an OpenAPI 3 document. The ones of a path or an operation
/// are not looked at.
pub(super) fn openapi_servers(root: &Map<String, Value>) -> Servers {
    let servers = || {
        root.get("servers")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
    };
    Servers {
        first: servers()
            .next()
            .and_then(|server| server.get("url"))
            .and_then(Value::as_str)
            .map(sanitize_text),
        base_url: servers().filter_map(filled_url).find(|url| is_usable(url)),
    }
}

/// `scheme://host/basePath` of a Swagger 2 document: with the first of its
/// `schemes`, and for a request with https before http when it lists both.
pub(super) fn swagger_servers(root: &Map<String, Value>) -> Servers {
    let Some(host) = root.get("host").and_then(Value::as_str) else {
        return Servers::default();
    };
    let base_path = root.get("basePath").and_then(Value::as_str).unwrap_or("");
    let schemes: Vec<&str> = root
        .get("schemes")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    let first = schemes.first().copied().unwrap_or("https");
    let sent = ["https", "http"]
        .into_iter()
        .find(|scheme| schemes.contains(scheme))
        .unwrap_or(first);
    // `host` ends before a slash, whatever `basePath` starts with.
    let slash = if base_path.is_empty() || base_path.starts_with('/') {
        ""
    } else {
        "/"
    };
    let url = |scheme: &str| sanitize_text(&format!("{scheme}://{host}{slash}{base_path}"));
    Servers {
        first: Some(url(first)),
        base_url: Some(url(sent)).filter(|url| is_usable(url)),
    }
}

/// The URL of a server with the default of each variable in its place;
/// `None` when a `{name}` has no default.
fn filled_url(server: &Value) -> Option<String> {
    let mut url = server.get("url")?.as_str()?.to_owned();
    let variables = server.get("variables").and_then(Value::as_object);
    for (name, variable) in variables.into_iter().flatten() {
        if let Some(default) = variable.get("default") {
            url = url.replace(&format!("{{{name}}}"), &scalar_text(default));
        }
    }
    (!url.contains(['{', '}'])).then(|| sanitize_text(url.trim()))
}

fn is_usable(url: &str) -> bool {
    check_base_url("server", url).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn base_url(read: fn(&Map<String, Value>) -> Servers, document: Value) -> Option<String> {
        read(document.as_object().unwrap()).base_url
    }

    #[test]
    fn the_first_absolute_server_of_openapi_is_the_base_url() {
        for (servers, expected) in [
            (
                json!([{"url": "https://a.example/v1"}]),
                Some("https://a.example/v1"),
            ),
            (
                json!([{"url": "/api/v3"}, {"url": "http://b.example"}, {"url": "https://c.example"}]),
                Some("http://b.example"),
            ),
            (
                json!([{
                    "url": "https://{region}.d.example:{port}/{version}",
                    "variables": {
                        "region": {"default": "eu", "enum": ["eu", "us"]},
                        "port": {"default": 8443},
                        "version": {"default": "v2"},
                    },
                }]),
                Some("https://eu.d.example:8443/v2"),
            ),
            (
                json!([{"url": "https://{tenant}.e.example", "variables": {"tenant": {}}}]),
                None,
            ),
            (json!([{"url": "https://e.example/{version}"}]), None),
            (json!([{"url": "https://user:pw@f.example"}]), None),
            (json!([{"url": "ws://g.example"}]), None),
            (
                json!([{"url": " https://h.example/v1 "}]),
                Some("https://h.example/v1"),
            ),
            (json!([]), None),
        ] {
            let found = base_url(openapi_servers, json!({"servers": servers.clone()}));
            assert_eq!(found.as_deref(), expected, "{servers}");
        }
        assert_eq!(openapi_servers(&Map::new()), Servers::default());
        let written = json!({"servers": [{"url": "/api/v3"}, {"url": "https://a.example"}]});
        assert_eq!(
            openapi_servers(written.as_object().unwrap())
                .first
                .as_deref(),
            Some("/api/v3")
        );
    }

    #[test]
    fn swagger_prefers_https_and_needs_a_host() {
        for (document, expected) in [
            (
                json!({"host": "a.example", "basePath": "/v1"}),
                Some("https://a.example/v1"),
            ),
            // Without its slash it would continue the host.
            (
                json!({"host": "a.example.co", "basePath": "m/v1"}),
                Some("https://a.example.co/m/v1"),
            ),
            (
                json!({"host": "a.example:8080", "schemes": ["http"]}),
                Some("http://a.example:8080"),
            ),
            (
                json!({"host": "a.example", "schemes": ["http", "https"]}),
                Some("https://a.example"),
            ),
            (json!({"host": "a.example", "schemes": ["wss"]}), None),
            (json!({"basePath": "/v1", "schemes": ["https"]}), None),
        ] {
            assert_eq!(
                base_url(swagger_servers, document.clone()).as_deref(),
                expected,
                "{document}"
            );
        }
    }
}
