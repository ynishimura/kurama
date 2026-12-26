//! The `[agent]` policy: whose run it is, and which HTTP requests an agent's may send without a person.
//!
//! A request passes when its method is one of `allow_methods`, its path
//! matches no `deny_paths` pattern, and `allow_paths` is empty or one of its
//! patterns matches. A pattern is a URL path in which `*` stands for any run
//! of characters, `/` included; the query is never part of the path. A path is
//! held to the rules as it is sent and as a server may read it.

use std::ffi::OsString;

use percent_encoding::percent_decode_str;

use crate::domain::types::HttpRequest;

/// The variable that marks an agent's run, whatever its value.
pub const AGENT_ENV: &str = "KURAMA_AGENT";

/// What Claude Code and Codex set on each command they run. Not `CLAUDECODE`:
/// the terminal of an IDE has it too, and there a person types.
const SET_BY_AGENTS: [&str; 2] = ["CLAUDE_CODE_CHILD_SESSION", "CODEX_THREAD_ID"];

/// The variable that marks this run as an agent's. An empty one counts as
/// unset, and none says that the run is a person's: an agent could set it.
pub fn find_agent_mark(var: impl Fn(&str) -> Option<OsString>) -> Option<&'static str> {
    [AGENT_ENV]
        .into_iter()
        .chain(SET_BY_AGENTS)
        .find(|name| var(name).is_some_and(|value| !value.is_empty()))
}

/// The methods an agent run may send when the configuration names none.
pub const DEFAULT_ALLOW_METHODS: [&str; 2] = ["GET", "HEAD"];

/// The HTTP methods `allow_methods` may name.
pub const KNOWN_METHODS: [&str; 7] = ["GET", "HEAD", "OPTIONS", "POST", "PUT", "PATCH", "DELETE"];

/// The headers in which a request names the method a server takes it for. A
/// server behind CGI reads `_` in a name as `-`.
const METHOD_HEADERS: [&str; 3] = [
    "x-http-method-override",
    "x-http-method",
    "x-method-override",
];

/// The headers of `request` that name another method, in lower case, with it.
pub fn method_headers(request: &HttpRequest) -> impl Iterator<Item = (String, &str)> {
    request.headers.iter().filter_map(|(name, method)| {
        let name = name.to_ascii_lowercase().replace('_', "-");
        METHOD_HEADERS
            .contains(&name.as_str())
            .then_some((name, method.as_str()))
    })
}

/// The rules one request is held to, after `[api.<name>.agent]` has
/// replaced the `[agent]` keys it names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentPolicy {
    /// Upper case.
    pub allow_methods: Vec<String>,
    pub allow_paths: Vec<String>,
    pub deny_paths: Vec<String>,
}

/// Why a request is refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    Method,
    DeniedPath(String),
    PathNotAllowed,
    /// The path climbs with a `..` that only decoding shows.
    HiddenParent,
}

impl AgentPolicy {
    /// Whether a run under an agent may send `method` to `path`.
    pub fn check(&self, method: &str, path: &str) -> Result<(), Refusal> {
        if !self
            .allow_methods
            .iter()
            .any(|allowed| allowed.eq_ignore_ascii_case(method))
        {
            return Err(Refusal::Method);
        }
        let is_ruled = !self.allow_paths.is_empty() || !self.deny_paths.is_empty();
        if is_ruled && hides_parent(path) {
            return Err(Refusal::HiddenParent);
        }
        let served = served_path(path);
        if let Some(pattern) = self
            .deny_paths
            .iter()
            .find(|pattern| path_matches(pattern, path) || denies_served(pattern, &served))
        {
            return Err(Refusal::DeniedPath(pattern.clone()));
        }
        if !self.allow_paths.is_empty()
            && !self.allow_paths.iter().any(|pattern| {
                path_matches(pattern, path) && path_matches(&served_path(pattern), &served)
            })
        {
            return Err(Refusal::PathNotAllowed);
        }
        Ok(())
    }
}

/// Bound request metadata to known HTTP verbs, even for a custom -X.
pub fn diagnostic_method(method: &str) -> &'static str {
    KNOWN_METHODS
        .into_iter()
        .find(|known| known.eq_ignore_ascii_case(method))
        .unwrap_or("OTHER")
}

/// Name the rule without echoing the request or a configured path pattern.
pub fn describe_refusal(refusal: &Refusal, method: &str) -> String {
    let method = diagnostic_method(method);
    match refusal {
        Refusal::Method => format!("{method} is not in allow_methods"),
        Refusal::DeniedPath(_) => format!("{method} matches deny_paths"),
        Refusal::PathNotAllowed => format!("{method} matches no allow_paths pattern"),
        Refusal::HiddenParent => format!("{method} has an encoded `..` in its path"),
    }
}

/// Whether a server that minds neither case nor a final slash may route
/// `served` to what `pattern` names.
fn denies_served(pattern: &str, served: &str) -> bool {
    let pattern = served_path(pattern).to_lowercase();
    let served = served.to_lowercase();
    path_matches(&pattern, &served) || path_matches(&pattern, served.trim_end_matches('/'))
}

/// Whether a server that decodes `path` finds a segment it resolves, `.` or
/// `..`, with `;` parameters or without.
pub fn has_dot_segment(path: &str) -> bool {
    percent_decode_str(path)
        .decode_utf8_lossy()
        .split('/')
        .any(|segment| matches!(segment.split(';').next(), Some("." | "..")))
}

/// Whether decoding `path` gives a `..` segment, with `;` parameters or
/// without. A URL has none left (its own are resolved when it is parsed), and
/// where one leads depends on the order in which a server decodes and resolves.
fn hides_parent(path: &str) -> bool {
    percent_decode_str(path)
        .decode_utf8_lossy()
        .split('/')
        .any(|segment| segment.split(';').next() == Some(".."))
}

/// The path a server routes when it decodes the one it was sent, merges its
/// slashes and drops its `.` segments and the `;` parameters of the others.
/// Not every server does, so the rules look at both.
fn served_path(path: &str) -> String {
    let decoded = percent_decode_str(path).decode_utf8_lossy();
    let mut segments = Vec::new();
    let mut end = "";
    for segment in decoded.split('/') {
        // A path that ends in a slash or a dot segment names a directory.
        end = "/";
        match segment.split(';').next().unwrap_or_default() {
            "" | "." => {}
            name => {
                segments.push(name);
                end = "";
            }
        }
    }
    if segments.is_empty() {
        end = "";
    }
    format!("/{}{end}", segments.join("/"))
}

/// Whether `path` matches `pattern`, where `*` is any run of characters.
pub fn path_matches(pattern: &str, path: &str) -> bool {
    let mut parts = pattern.split('*');
    let first = parts.next().unwrap_or_default();
    let Some(mut rest) = path.strip_prefix(first) else {
        return false;
    };
    let parts: Vec<&str> = parts.collect();
    let Some((last, middle)) = parts.split_last() else {
        // No `*`: the whole path is the pattern.
        return rest.is_empty();
    };
    for part in middle {
        match rest.find(part) {
            Some(at) => rest = &rest[at + part.len()..],
            None => return false,
        }
    }
    rest.ends_with(last)
}

/// What is wrong with a method or a pattern the configuration names.
pub fn check_rules(methods: &[String], patterns: &[String]) -> Result<(), String> {
    if let Some(method) = methods
        .iter()
        .find(|method| !KNOWN_METHODS.contains(&method.to_ascii_uppercase().as_str()))
    {
        return Err(format!(
            "allow_methods names {method:?}, which is not one of {}",
            KNOWN_METHODS.join(", ")
        ));
    }
    if let Some(pattern) = patterns.iter().find(|pattern| !pattern.starts_with('/')) {
        return Err(format!(
            "a path pattern starts with /, got {pattern:?}; the query is never matched"
        ));
    }
    if let Some(pattern) = patterns.iter().find(|pattern| pattern.contains('?')) {
        return Err(format!(
            "a path pattern holds no query, got {pattern:?}; the query is never matched"
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn policy(methods: &[&str], allow: &[&str], deny: &[&str]) -> AgentPolicy {
        let owned = |items: &[&str]| items.iter().map(|item| item.to_string()).collect();
        AgentPolicy {
            allow_methods: owned(methods),
            allow_paths: owned(allow),
            deny_paths: owned(deny),
        }
    }

    #[test]
    fn each_mark_holds_and_no_value_takes_it_away() {
        const CLAUDE: &str = "CLAUDE_CODE_CHILD_SESSION";
        const CODEX: &str = "CODEX_THREAD_ID";
        let none: &[(&str, &str)] = &[];
        for (set, expected) in [
            (none, None),
            (&[(AGENT_ENV, "")], None),
            (&[(AGENT_ENV, "0")], Some(AGENT_ENV)),
            (&[(AGENT_ENV, "1")], Some(AGENT_ENV)),
            (&[(CLAUDE, "1")], Some(CLAUDE)),
            (&[(CODEX, "0199")], Some(CODEX)),
            (&[(AGENT_ENV, ""), (CLAUDE, "1")], Some(CLAUDE)),
            (&[(AGENT_ENV, "0"), (CLAUDE, "1")], Some(AGENT_ENV)),
            (&[(CLAUDE, "")], None),
            // A person types in the terminal of an IDE that has this one.
            (&[("CLAUDECODE", "1")], None),
        ] {
            let var = |name: &str| {
                let found = set.iter().find(|(key, _)| *key == name);
                found.map(|(_, value)| value.into())
            };
            assert_eq!(find_agent_mark(var), expected, "{set:?}");
        }
    }

    #[test]
    fn a_header_that_names_a_method_is_known_in_any_spelling() {
        let request = HttpRequest::new("POST", "https://pets.example")
            .with_header("X_HTTP-Method_Override", "DELETE")
            .with_header("X-Trace", "PUT")
            .with_header("x-http-method", "merge");
        let found: Vec<_> = method_headers(&request).collect();
        assert_eq!(
            found,
            [
                ("x-http-method-override".to_owned(), "DELETE"),
                ("x-http-method".to_owned(), "merge")
            ]
        );
    }

    #[test]
    fn a_method_outside_allow_methods_is_refused_and_case_does_not_matter() {
        let policy = policy(&DEFAULT_ALLOW_METHODS, &[], &[]);
        assert_eq!(policy.check("GET", "/pets"), Ok(()));
        assert_eq!(policy.check("head", "/pets"), Ok(()));
        assert_eq!(policy.check("POST", "/pets"), Err(Refusal::Method));
        assert_eq!(policy.check("DELETE", "/pets/1"), Err(Refusal::Method));
    }

    #[test]
    fn deny_paths_win_over_allow_paths() {
        let policy = policy(&["GET"], &["/repos/*"], &["/repos/*/secrets*"]);
        assert_eq!(policy.check("GET", "/repos/a/b"), Ok(()));
        assert_eq!(
            policy.check("GET", "/repos/a/b/secrets/x"),
            Err(Refusal::DeniedPath("/repos/*/secrets*".into()))
        );
        assert_eq!(policy.check("GET", "/user"), Err(Refusal::PathNotAllowed));
    }

    #[test]
    fn an_empty_allow_paths_allows_every_path() {
        let policy = policy(&["GET"], &[], &["/admin*"]);
        assert_eq!(policy.check("GET", "/anything/at/all"), Ok(()));
        assert!(policy.check("GET", "/admin/users").is_err());
    }

    /// Servers decode a path, merge its slashes, drop its `;` parameters and
    /// resolve its dots before they route it, some without minding the case:
    /// another spelling reaches the same resource.
    #[rstest::rstest]
    #[case("/admin/*", "/%61dmin/users")]
    #[case("/admin/*", "//admin/users")]
    #[case("/admin/*", "/x%2F..%2Fadmin%2Fusers")]
    #[case("/admin/*", "/x/%2E%2E%2fadmin/")]
    #[case("/admin/*", "/admin%2F.")]
    #[case("/admin/*", "/admin%2Fusers%2F..")]
    #[case("/admin/*", "/x/..;%2F..%2Fadmin/users/")]
    #[case("/admin/*", "/admin;x/users")]
    #[case("/admin/*", "/Admin/users")]
    #[case("/admin", "/admin/")]
    fn another_spelling_does_not_escape_deny_paths(#[case] pattern: &str, #[case] path: &str) {
        let denied = policy(&["GET"], &[], &[pattern]);
        assert!(denied.check("GET", path).is_err(), "{pattern} ~ {path}");
    }

    #[test]
    fn an_allowed_path_fits_as_it_is_sent_and_as_it_is_served() {
        let allowed = policy(&["GET"], &["/v1/items*"], &[]);
        for path in [
            "/v1/items%2F..%2F..%2Fadmin",
            "/v1/items/..;/..;/admin",
            "/v1/items/..;%2Fitems/..;%2Fitems/admin",
            "/admin/..%2Fv1%2Fitems",
            "/v1/Items",
        ] {
            assert!(allowed.check("GET", path).is_err(), "{path}");
        }
        for path in ["/v1/items", "/v1/items/a%20b/", "/v1/items/7;v=2"] {
            assert_eq!(allowed.check("GET", path), Ok(()), "{path}");
        }
    }

    #[test]
    fn a_dot_segment_is_one_after_decoding() {
        for path in ["/a/..", "/a/.", "/a/..%2Fb", "/a/%2E%2e/b", "/a/..;v=1/b"] {
            assert!(has_dot_segment(path), "{path}");
        }
        for path in ["/", "/a/..b", "/a/%252e%252e", "/a.b/...", "/a;v=../b"] {
            assert!(!has_dot_segment(path), "{path}");
        }
    }

    /// GitLab names a project by its path, with the slash encoded.
    #[test]
    fn a_pattern_may_hold_an_encoded_slash() {
        let policy = policy(
            &["GET"],
            &["/projects/team%2Fapp/*"],
            &["/projects/*%2Fsecret/*"],
        );
        assert_eq!(policy.check("GET", "/projects/team%2Fapp/issues"), Ok(()));
        assert!(policy.check("GET", "/projects/team/app/issues").is_err());
        assert!(
            policy
                .check("GET", "/projects/team%2Fsecret/issues")
                .is_err()
        );
    }

    #[rstest::rstest]
    #[case("/pets", "/pets", true)]
    #[case("/pets", "/pets/1", false)]
    #[case("/pets*", "/pets/1", true)]
    #[case("/pets/*", "/pets", false)]
    #[case("/pets/*/photos", "/pets/1/photos", true)]
    #[case("/pets/*/photos", "/pets/1/photos/2", false)]
    #[case("*", "/", true)]
    #[case("/a*b*c", "/aXbYc", true)]
    #[case("/a*b*c", "/aXcYb", false)]
    #[case("/v1/*", "/v2/x", false)]
    fn star_is_any_run_of_characters(
        #[case] pattern: &str,
        #[case] path: &str,
        #[case] expected: bool,
    ) {
        assert_eq!(path_matches(pattern, path), expected, "{pattern} ~ {path}");
    }

    #[test]
    fn rules_name_known_methods_and_absolute_patterns_only() {
        let owned =
            |items: &[&str]| -> Vec<String> { items.iter().map(|s| s.to_string()).collect() };
        assert_eq!(
            check_rules(&owned(&["get", "POST"]), &owned(&["/x*"])),
            Ok(())
        );
        let error = check_rules(&owned(&["FETCH"]), &[]).unwrap_err();
        assert!(error.contains("\"FETCH\""), "{error}");
        let error = check_rules(&[], &owned(&["pets/*"])).unwrap_err();
        assert!(error.contains("starts with /"), "{error}");
        let error = check_rules(&[], &owned(&["/pets?x=1"])).unwrap_err();
        assert!(error.contains("no query"), "{error}");
    }

    #[test]
    fn the_refusal_names_the_rule_without_values() {
        assert_eq!(
            describe_refusal(&Refusal::Method, "POST"),
            "POST is not in allow_methods"
        );
        assert_eq!(
            describe_refusal(&Refusal::DeniedPath("/private".into()), "GET"),
            "GET matches deny_paths"
        );
        assert_eq!(diagnostic_method("custom-marker"), "OTHER");
    }
}
