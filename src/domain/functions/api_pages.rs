//! `kurama api --pages`: where the next page of a response is (an RFC 8288
//! `Link: rel="next"`, or a cursor at a body path the caller names), the
//! request URL that fetches it, why paging stops, and the one list the pages
//! come to.

use crate::domain::functions::api_request::{TargetLocation, resolve_url};
use crate::domain::functions::json_body::body_as_json;
use crate::domain::types::http::HttpResponse;

/// How the next page is found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PageStyle {
    /// The `Link` header's `rel="next"` URL.
    Link,
    /// A value at `path` in the JSON body, sent as the query parameter
    /// `param` of the first request.
    Cursor(CursorStyle),
}

/// `--cursor PATH=PARAM`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CursorStyle {
    /// The body path as given, for messages and the plan.
    pub path: String,
    /// The same path split into its keys (or array indexes).
    pub keys: Vec<String>,
    pub param: String,
}

impl CursorStyle {
    /// `PATH=PARAM`: PATH a dot-separated body path (`meta.next_cursor`,
    /// a leading `.` allowed), PARAM a query parameter name.
    pub fn parse(option: &str) -> Result<Self, String> {
        let invalid = || {
            format!(
                "--cursor {option:?} is not PATH=PARAM (a body path such as meta.next_cursor, then the query parameter it is sent as)"
            )
        };
        let (path, param) = option.rsplit_once('=').ok_or_else(invalid)?;
        let path = path.trim();
        let param = param.trim();
        let keys: Vec<String> = path
            .strip_prefix('.')
            .unwrap_or(path)
            .split('.')
            .map(str::to_string)
            .collect();
        if param.is_empty() || keys.iter().any(String::is_empty) {
            return Err(invalid());
        }
        Ok(Self {
            path: path.to_string(),
            keys,
            param: param.to_string(),
        })
    }
}

/// What a response says about the page after it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NextPage {
    /// The URL of the next page's request.
    Url(String),
    /// The response says there is no next page.
    Last,
    /// The first page carries nothing this style reads: it is the whole
    /// listing, or the API pages in another way. The text says both.
    Unnamed(String),
    /// The response names a next page kurama will not request; the reason
    /// says why.
    Refused(String),
}

/// Why paging stopped, as the stop report names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopReason {
    /// `--pages` requests were made and a next page was still named.
    Limit,
    /// A response said it was the last page.
    Last,
    /// The first page names no next one.
    NoNext,
    /// The next page is one already fetched, as of an API that names its last
    /// cursor again at the end.
    Repeated,
    /// A next page was named and not requested.
    Refused,
}

impl StopReason {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Limit => "limit",
            Self::Last => "last",
            Self::NoNext => "no_next",
            Self::Repeated => "repeated",
            Self::Refused => "refused",
        }
    }
}

/// The page after `response`, which answered the request to `request_url`.
///
/// A marker missing from the first page cannot be told apart from an API
/// that pages another way, so it is `Unnamed`; missing from a later
/// page, after earlier ones carried it, it is the last page (GitHub drops
/// `Link` on a single page, AWS drops `NextToken` on the last).
pub fn next_page(
    style: &PageStyle,
    first_url: &str,
    request_url: &str,
    response: &HttpResponse,
    first_page: bool,
) -> NextPage {
    let missing = |what: String| {
        if first_page {
            NextPage::Unnamed(what)
        } else {
            NextPage::Last
        }
    };
    let url = match style {
        PageStyle::Link => match link_next(&response.headers) {
            None => {
                return missing(
                    "the answer has no Link header: it is all there is, or the API pages in another way, which --cursor PATH=PARAM names"
                        .into(),
                );
            }
            Some(None) => return NextPage::Last,
            Some(Some(next)) => {
                match url::Url::parse(request_url).and_then(|url| url.join(&next)) {
                    Ok(url) => url.to_string(),
                    // Not repeated: it can hold a signed cursor.
                    Err(error) => {
                        return NextPage::Refused(format!(
                            "the Link rel=\"next\" is not a URL: {error}"
                        ));
                    }
                }
            }
        },
        PageStyle::Cursor(cursor) => {
            // Without a body, as of a 204, it has no cursor either.
            let body = body_as_json(&response.body).unwrap_or_default();
            let value = match value_at(&body, &cursor.keys) {
                None => {
                    return missing(format!(
                        "the answer has no {}: it is all there is, or another key of it names the next page",
                        cursor.path
                    ));
                }
                Some(serde_json::Value::Null) => return NextPage::Last,
                Some(serde_json::Value::String(text)) if text.is_empty() => return NextPage::Last,
                Some(serde_json::Value::String(text)) => text.clone(),
                Some(serde_json::Value::Number(number)) => number.to_string(),
                Some(_) => {
                    return NextPage::Refused(format!(
                        "{} is not a string or a number",
                        cursor.path
                    ));
                }
            };
            match with_query_param(first_url, &cursor.param, &value) {
                Ok(url) => url,
                Err(error) => return NextPage::Refused(error),
            }
        }
    };
    // The credential goes with the request, so the next page has to be on
    // the API's own origin, as a TARGET URL has to.
    match resolve_url(first_url, &TargetLocation::Url(url)) {
        Ok(url) => NextPage::Url(url),
        Err(error) => NextPage::Refused(format!("the next page is not requested: {error}")),
    }
}

/// What the one list of the pages has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListOf {
    /// The items of all pages, each of which is an array.
    Items,
    /// The pages, which are objects for most APIs.
    Pages,
}

impl ListOf {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Items => "items",
            Self::Pages => "pages",
        }
    }
}

/// A page has a place in the list when it is JSON or has no body. The reason
/// names a place in the body, and nothing of it.
pub fn check_page(page: &HttpResponse) -> Result<(), String> {
    let body = page.body.trim_ascii();
    match serde_json::from_slice::<serde_json::Value>(body) {
        Err(error) if !body.is_empty() => Err(error.to_string()),
        _ => Ok(()),
    }
}

/// The pages as one JSON array, each value in the text the server wrote. A
/// page without a body adds nothing, and neither does a `null`, which some
/// servers answer for no items. Every page passed `check_page`.
pub fn join_pages(pages: &[HttpResponse]) -> (Vec<u8>, ListOf) {
    let has_text = |text: &&[u8]| !text.is_empty();
    let pages = pages.iter().map(|page| page.body.trim_ascii());
    let pages: Vec<&[u8]> = pages
        .filter(|text| has_text(text) && *text != b"null")
        .collect();
    let arrays = pages
        .iter()
        .map(|text| text.strip_prefix(b"[")?.strip_suffix(b"]"));
    let (values, list_of) = match arrays.collect::<Option<Vec<&[u8]>>>() {
        Some(arrays) => (arrays, ListOf::Items),
        None => (pages, ListOf::Pages),
    };
    let values = values.into_iter().map(<[u8]>::trim_ascii);
    let values: Vec<_> = values.filter(has_text).collect();
    let list = [b"[", values.join(&b","[..]).as_slice(), b"]\n"].concat();
    (list, list_of)
}

/// The `rel="next"` target of the `Link` headers: `None` without any
/// `Link` header, `Some(None)` when none of its links is `next`. Commas and
/// semicolons inside `<...>` or a quoted parameter value do not split, so
/// `title="a; rel=next"` is a title and not a relation.
pub fn link_next(headers: &[(String, String)]) -> Option<Option<String>> {
    let values: Vec<&str> = headers
        .iter()
        .filter(|(name, _)| name.eq_ignore_ascii_case("link"))
        .map(|(_, value)| value.as_str())
        .collect();
    if values.is_empty() {
        return None;
    }
    let next = values
        .into_iter()
        .flat_map(|value| split_unquoted(value, ','))
        .find_map(|link| {
            let mut parts = split_unquoted(link, ';').into_iter();
            let target = parts.next()?.trim().strip_prefix('<')?.strip_suffix('>')?;
            parts.any(is_next).then(|| target.trim().to_string())
        });
    Some(next)
}

/// `text` split at `separator` where it is outside `<...>` and outside a
/// quoted string (whose `\` escapes the next character).
fn split_unquoted(text: &str, separator: char) -> Vec<&str> {
    let mut parts = Vec::new();
    let (mut start, mut quoted, mut angle, mut escaped) = (0, false, false, false);
    for (index, c) in text.char_indices() {
        match c {
            _ if escaped => escaped = false,
            '\\' if quoted => escaped = true,
            '"' if !angle => quoted = !quoted,
            '<' if !quoted => angle = true,
            '>' if !quoted => angle = false,
            _ if c == separator && !quoted && !angle => {
                parts.push(&text[start..index]);
                start = index + c.len_utf8();
            }
            _ => {}
        }
    }
    parts.push(&text[start..]);
    parts
}

/// Whether one link parameter (`rel="next last"`) names `next`.
fn is_next(param: &str) -> bool {
    param.split_once('=').is_some_and(|(name, value)| {
        name.trim().eq_ignore_ascii_case("rel")
            && value
                .trim()
                .trim_matches('"')
                .split_whitespace()
                .any(|rel| rel.eq_ignore_ascii_case("next"))
    })
}

/// The value at `keys` in `body`: an object key, or an array index.
fn value_at<'a>(body: &'a serde_json::Value, keys: &[String]) -> Option<&'a serde_json::Value> {
    keys.iter().try_fold(body, |value, key| match value {
        serde_json::Value::Object(fields) => fields.get(key),
        serde_json::Value::Array(items) => items.get(key.parse::<usize>().ok()?),
        _ => None,
    })
}

/// `url` with the query parameter `name` set to `value`, in place of any
/// value it had. The other parameters keep the bytes they were written
/// with (`?a` stays `a`, `%20` stays `%20`).
fn with_query_param(url: &str, name: &str, value: &str) -> Result<String, String> {
    let mut url = url::Url::parse(url).map_err(|error| format!("{url:?} is invalid: {error}"))?;
    let encode =
        |text: &str| url::form_urlencoded::byte_serialize(text.as_bytes()).collect::<String>();
    let mut pieces: Vec<String> = url
        .query()
        .unwrap_or_default()
        .split('&')
        .filter(|piece| {
            !piece.is_empty()
                && url::form_urlencoded::parse(piece.as_bytes())
                    .next()
                    .is_none_or(|(key, _)| key != name)
        })
        .map(str::to_string)
        .collect();
    pieces.push(format!("{}={}", encode(name), encode(value)));
    url.set_query(Some(&pieces.join("&")));
    Ok(url.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: &str = "https://api.example.com/v1";

    fn response(headers: &[(&str, &str)], body: &str) -> HttpResponse {
        HttpResponse {
            status: 200,
            headers: headers
                .iter()
                .map(|(name, value)| (name.to_string(), value.to_string()))
                .collect(),
            body: body.as_bytes().to_vec(),
        }
    }

    fn cursor(option: &str) -> PageStyle {
        PageStyle::Cursor(CursorStyle::parse(option).unwrap())
    }

    #[test]
    fn a_link_header_names_its_next_target_whatever_else_it_holds() {
        let headers = |value: &str| vec![("Link".to_string(), value.to_string())];
        assert_eq!(
            link_next(&headers(
                r#"<https://x/items?page=1>; rel="prev", <https://x/items?page=3>; rel="next""#
            )),
            Some(Some("https://x/items?page=3".into()))
        );
        assert_eq!(
            link_next(&headers(
                "</items?page=2>; title=\"a, b\"; rel=\"last next\""
            )),
            Some(Some("/items?page=2".into()))
        );
        assert_eq!(
            link_next(&headers("<https://x/?page=2>; REL=Next")),
            Some(Some("https://x/?page=2".into()))
        );
        assert_eq!(
            link_next(&headers(r#"<https://x/?page=1>; rel="prev""#)),
            Some(None)
        );
        assert_eq!(
            link_next(&[
                ("link".into(), r#"<https://x/a>; rel="first""#.into()),
                ("LINK".into(), r#"<https://x/b>; rel="next""#.into()),
            ]),
            Some(Some("https://x/b".into()))
        );
        assert_eq!(link_next(&[("x-next".into(), "<a>".into())]), None);
        assert_eq!(
            link_next(&headers(
                r#"<https://x/?p=1>; title="a; rel=next, b"; rel="prev""#
            )),
            Some(None),
            "a quoted title is not split into a relation"
        );
        assert_eq!(
            link_next(&headers(r#"<https://x/?a=1,2;b>; rel="next""#)),
            Some(Some("https://x/?a=1,2;b".into()))
        );
    }

    #[test]
    fn the_link_next_resolves_against_the_request_and_stays_on_the_origin() {
        let next = |link: &str, first: bool| {
            next_page(
                &PageStyle::Link,
                "https://api.example.com/v1/items",
                "https://api.example.com/v1/items?page=1",
                &response(&[("Link", link)], "[]"),
                first,
            )
        };
        assert_eq!(
            next(r#"</v1/items?page=2>; rel="next""#, true),
            NextPage::Url("https://api.example.com/v1/items?page=2".into())
        );
        assert_eq!(
            next(r#"</v1/items?page=1>; rel="prev""#, true),
            NextPage::Last
        );
        assert!(matches!(
            next(r#"<https://evil.example/items>; rel="next""#, false),
            NextPage::Refused(reason) if reason.contains("not on the origin")
        ));
    }

    #[test]
    fn a_missing_marker_is_no_failure_on_the_first_page_and_the_end_after_it() {
        let next = |style: &PageStyle, body: &str, first: bool| {
            next_page(style, BASE, BASE, &response(&[], body), first)
        };
        assert!(matches!(
            next(&PageStyle::Link, "[]", true),
            NextPage::Unnamed(reason) if reason.contains("no Link header")
        ));
        assert_eq!(next(&PageStyle::Link, "[]", false), NextPage::Last);
        let style = cursor("meta.next=cursor");
        assert!(matches!(
            next(&style, "{}", true),
            NextPage::Unnamed(reason) if reason.contains("has no meta.next: it is all")
        ));
        assert!(matches!(next(&style, "", true), NextPage::Unnamed(_)));
        assert_eq!(next(&style, "{}", false), NextPage::Last);
        assert_eq!(next(&style, r#"{"meta":{}}"#, false), NextPage::Last);
        assert_eq!(next(&style, "", false), NextPage::Last);
    }

    #[test]
    fn a_cursor_goes_into_the_first_request_as_its_parameter() {
        let next = |body: &str| {
            next_page(
                &cursor(".meta.next=cursor"),
                "https://api.example.com/v1/items?limit=2&cursor=old",
                "https://api.example.com/v1/items?limit=2&cursor=c2",
                &response(&[], body),
                true,
            )
        };
        assert_eq!(
            next(r#"{"meta":{"next":"c 3"}}"#),
            NextPage::Url("https://api.example.com/v1/items?limit=2&cursor=c+3".into())
        );
        assert_eq!(
            next(r#"{"meta":{"next":40}}"#),
            NextPage::Url("https://api.example.com/v1/items?limit=2&cursor=40".into())
        );
        assert_eq!(next(r#"{"meta":{"next":null}}"#), NextPage::Last);
        assert_eq!(next(r#"{"meta":{"next":""}}"#), NextPage::Last);
        assert!(matches!(
            next(r#"{"meta":{"next":{"a":1}}}"#),
            NextPage::Refused(reason) if reason.contains("not a string or a number")
        ));
        assert_eq!(
            next_page(
                &cursor("pages.1.token=t"),
                BASE,
                BASE,
                &response(&[], r#"{"pages":[{"token":"a"},{"token":"b"}]}"#),
                true,
            ),
            NextPage::Url("https://api.example.com/v1?t=b".into())
        );
    }

    #[test]
    fn only_the_cursor_parameter_of_the_query_is_rewritten() {
        assert_eq!(
            with_query_param("https://x/items?a&b=%20c&cursor=old", "cursor", "n/1").unwrap(),
            "https://x/items?a&b=%20c&cursor=n%2F1"
        );
        assert_eq!(
            with_query_param("https://x/items", "after", "f 1").unwrap(),
            "https://x/items?after=f+1"
        );
    }

    #[test]
    fn a_cursor_option_is_a_body_path_and_a_parameter() {
        let parsed = CursorStyle::parse("meta.next_cursor=cursor").unwrap();
        assert_eq!(parsed.keys, ["meta", "next_cursor"]);
        assert_eq!(parsed.param, "cursor");
        assert_eq!(parsed.path, "meta.next_cursor");
        assert_eq!(CursorStyle::parse(".next=t").unwrap().keys, ["next"]);
        for bad in ["next", "next=", "=t", "a..b=t", ".=t"] {
            assert!(CursorStyle::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn stop_reasons_have_stable_names() {
        assert_eq!(StopReason::Limit.as_str(), "limit");
        assert_eq!(StopReason::Last.as_str(), "last");
        assert_eq!(StopReason::NoNext.as_str(), "no_next");
        assert_eq!(StopReason::Repeated.as_str(), "repeated");
        assert_eq!(StopReason::Refused.as_str(), "refused");
    }

    #[test]
    fn pages_are_joined_in_the_text_the_server_wrote() {
        let joined = |bodies: &[&str]| {
            let pages: Vec<_> = bodies.iter().map(|body| response(&[], body)).collect();
            assert!(pages.iter().all(|page| check_page(page).is_ok()));
            let (list, list_of) = join_pages(&pages);
            (String::from_utf8(list).unwrap(), list_of.as_str())
        };
        for (bodies, list, list_of) in [
            (
                &["[1.10, {\"a\": \"]\"}]\r\n", " [ ] ", "[3]"][..],
                "[1.10, {\"a\": \"]\"},3]\n",
                "items",
            ),
            (&["{\"b\":[1]}\n", "[2]"], "[{\"b\":[1]},[2]]\n", "pages"),
            // A 204 after the last item, and no items in Go.
            (&["[1]", "", "null"], "[1]\n", "items"),
            (&["null"], "[]\n", "items"),
        ] {
            assert_eq!(joined(bodies), (list.to_owned(), list_of), "{bodies:?}");
        }
    }

    #[test]
    fn a_page_that_is_not_json_has_no_place_in_the_list() {
        let reason = |body: &[u8]| {
            let page = HttpResponse {
                body: body.to_vec(),
                ..response(&[], "")
            };
            check_page(&page).unwrap_err()
        };
        for (body, expected) in [
            (&b"<html>"[..], "expected value at line 1 column 1"),
            (b"{}\n{}", "trailing characters at line 2 column 1"),
            (b"\xef\xbb\xbf[1]", "expected value at line 1 column 1"),
            (b"[1e400]", "number out of range at line 1 column 6"),
            (
                br#"["\ud83d"]"#,
                "unexpected end of hex escape at line 1 column 9",
            ),
            (
                b"[\"caf\xe9\"]",
                "invalid unicode code point at line 1 column 6",
            ),
        ] {
            assert_eq!(reason(body), expected);
        }
    }
}
