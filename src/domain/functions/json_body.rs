//! The JSON of a response body in the words of the server: a parsed `Value`
//! rounds a number of many digits and drops the zero of `1.10`.

use std::fmt::Write;

/// The body as JSON when it is JSON.
pub fn body_as_json(body: &[u8]) -> Option<serde_json::Value> {
    serde_json::from_slice(body).ok()
}

/// The text of a body that is exactly one JSON document, UTF-8 included,
/// however deep it nests and whatever its numbers are: `body_as_json` has no
/// value for `1e999`.
pub fn json_text(body: &[u8]) -> Option<&str> {
    // `IgnoredAny` skips the string contents, so a body that is not UTF-8
    // gets past it.
    let text = std::str::from_utf8(body).ok()?;
    serde_json::from_str::<serde::de::IgnoredAny>(text).ok()?;
    Some(text)
}

/// A JSON body laid out for a person: the tokens the server sent, with the
/// whitespace outside strings replaced by `to_string_pretty`'s two spaces.
/// `None` when `json_text` has none.
///
/// Reserializing a `serde_json::Value` would print what the server never
/// sent: `10.00` as `10.0`, `1E5` as `100000.0`, a thirty-digit id in
/// exponent notation, one of two duplicate keys, `\/` unescaped. Nothing but
/// the space between tokens is touched here, so a number, a key order and an
/// escape reach the screen as they arrived.
pub fn indent_json(body: &[u8]) -> Option<String> {
    let text = json_text(body)?;
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len() * 2);
    let mut depth = 0usize;
    let mut pending = Pending::Nothing;
    let mut index = 0;
    while index < bytes.len() {
        let byte = bytes[index];
        match byte {
            _ if byte.is_ascii_whitespace() => index += 1,
            b':' => {
                out.push_str(": ");
                index += 1;
            }
            b',' => {
                out.push(',');
                pending = Pending::Break;
                index += 1;
            }
            b'}' | b']' => {
                depth -= 1;
                if !matches!(pending, Pending::BreakUnlessEmpty) {
                    break_line(&mut out, depth);
                }
                out.push(char::from(byte));
                pending = Pending::Nothing;
                index += 1;
            }
            _ => {
                if !matches!(pending, Pending::Nothing) {
                    break_line(&mut out, depth);
                }
                // A token starts and ends on an ASCII byte, so the slice is
                // never cut through a character.
                let end = token_end(bytes, index)?;
                out.push_str(&text[index..end]);
                index = end;
                pending = if byte == b'{' || byte == b'[' {
                    depth += 1;
                    Pending::BreakUnlessEmpty
                } else {
                    Pending::Nothing
                };
            }
        }
    }
    Some(out)
}

/// What the next token owes the line it lands on.
enum Pending {
    /// It continues the line it is on: the start of the document, or the
    /// value after a `:`.
    Nothing,
    /// It starts a new line: the token after a `,`.
    Break,
    /// It starts a new line unless it closes the container that just
    /// opened, which keeps `{}` and `[]` on one line.
    BreakUnlessEmpty,
}

fn break_line(out: &mut String, depth: usize) {
    out.push('\n');
    out.extend(std::iter::repeat_n(' ', depth * 2));
}

/// The end of the token at `start`: a structural character, a string with its
/// escapes, or a number or literal up to the next structural character.
fn token_end(body: &[u8], start: usize) -> Option<usize> {
    match body[start] {
        b'{' | b'[' | b'}' | b']' | b',' | b':' => Some(start + 1),
        b'"' => {
            let mut index = start + 1;
            loop {
                match *body.get(index)? {
                    b'\\' => index += 2,
                    b'"' => return Some(index + 1),
                    _ => index += 1,
                }
            }
        }
        _ => Some(
            body[start..]
                .iter()
                .position(|byte| {
                    byte.is_ascii_whitespace()
                        || matches!(byte, b'{' | b'}' | b'[' | b']' | b',' | b':' | b'"')
                })
                .map_or(body.len(), |offset| start + offset),
        ),
    }
}

/// A JSON body on one line, for the documents of kurama: the numbers and the
/// order of the names as the server wrote them, and the first `keep` elements of
/// each array, with a count of those left out. `None` where `body_as_json` has no
/// value: whoever reads such a document may have none either, and loses all of it
/// to a number like `1e999`, half a surrogate pair or a thousand levels.
pub fn join_json(body: &[u8], keep: usize) -> Option<String> {
    body_as_json(body)?;
    let text = std::str::from_utf8(body).ok()?;
    let bytes = text.as_bytes();
    let mut line = String::with_capacity(text.len());
    // For each array that is open its elements so far; an object has no count.
    let mut open: Vec<Option<usize>> = Vec::new();
    // The depth of the array whose other elements are being left out.
    let mut cut = None;
    let mut index = 0;
    while index < bytes.len() {
        let byte = bytes[index];
        if byte.is_ascii_whitespace() {
            index += 1;
            continue;
        }
        let end = token_end(bytes, index)?;
        let token = &text[index..end];
        index = end;
        let depth = open.len();
        if let Some(Some(count)) = open.last_mut() {
            *count += usize::from(!matches!(byte, b',' | b']'));
            // A comma promises one more.
            if *count + usize::from(byte == b',') > keep {
                cut.get_or_insert(depth);
            }
        }
        match byte {
            b'[' => open.push(Some(0)),
            b'{' => open.push(None),
            b']' | b'}' => {
                let count = open.pop().flatten();
                if let Some(count) = count.filter(|_| cut == Some(depth)) {
                    let comma = if keep > 0 { "," } else { "" };
                    let omitted = count - keep;
                    write!(line, r#"{comma}{{"…":{{"omitted":{omitted}}}}}"#).ok()?;
                    cut = None;
                }
            }
            _ => {}
        }
        match byte {
            _ if cut.is_some() => {}
            b'"' => {
                line += &serde_json::from_str::<serde_json::Value>(token)
                    .ok()?
                    .to_string()
            }
            _ => line += token,
        }
    }
    Some(line)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn indented(body: &str) -> Option<String> {
        indent_json(body.as_bytes())
    }

    #[test]
    fn indenting_opens_containers_and_leaves_scalars_and_empty_ones_on_one_line() {
        assert_eq!(
            indented(r#"{"login":"octocat","ids":[1,2]}"#).unwrap(),
            "{\n  \"login\": \"octocat\",\n  \"ids\": [\n    1,\n    2\n  ]\n}"
        );
        assert_eq!(
            indented(r#"[{"a":{}},[]]"#).unwrap(),
            "[\n  {\n    \"a\": {}\n  },\n  []\n]"
        );
        for scalar in [r#""ok""#, "1", "null", "{}", "[]"] {
            assert_eq!(indented(scalar).unwrap(), scalar);
        }
    }

    #[test]
    fn indenting_prints_the_numbers_keys_and_escapes_the_server_sent() {
        for (body, expected) in [
            (r#"{"amount":10.00}"#, "{\n  \"amount\": 10.00\n}"),
            (r#"{"n":1E5}"#, "{\n  \"n\": 1E5\n}"),
            (
                r#"{"id":123456789012345678901234567890}"#,
                "{\n  \"id\": 123456789012345678901234567890\n}",
            ),
            (r#"{"a":1,"a":2}"#, "{\n  \"a\": 1,\n  \"a\": 2\n}"),
            (r#"{"s":"é\/"}"#, "{\n  \"s\": \"é\\/\"\n}"),
        ] {
            assert_eq!(indented(body).unwrap(), expected, "body {body:?}");
        }
    }

    #[test]
    fn indenting_never_changes_the_inside_of_a_string() {
        assert_eq!(
            indented(r#"{"s":"a{b, c: d \"e\" \\ ","t":"  "}"#).unwrap(),
            "{\n  \"s\": \"a{b, c: d \\\"e\\\" \\\\ \",\n  \"t\": \"  \"\n}"
        );
    }

    #[test]
    fn indenting_an_already_indented_body_changes_nothing() {
        let once = indented(r#"{"a":[1,{"b":null}],"c":{}}"#).unwrap();
        assert_eq!(indented(&once).unwrap(), once);
    }

    #[test]
    fn only_one_whole_json_document_is_indented() {
        for body in [
            "",
            "   ",
            "not json",
            "{\"a\":1}\n{\"a\":2}",
            "{\"a\":1} trailing",
            "{\"a\":1",
            "{\"a\":\"unterminated}",
        ] {
            assert!(indent_json(body.as_bytes()).is_none(), "{body:?} passed");
        }
        assert!(indent_json(&[b'"', 0xff, b'"']).is_none(), "not UTF-8");
    }

    /// What `--json` prints as it came, and what it has to quote.
    #[test]
    fn a_json_text_is_any_document_a_value_or_not() {
        let deep = "[".repeat(5_000) + &"]".repeat(5_000);
        for document in ["{\"n\":1e999,\"m\":10.00}", " null\n", deep.as_str()] {
            assert_eq!(json_text(document.as_bytes()), Some(document));
        }
        for text in ["", "ok", "{\"a\":1}\n{\"a\":2}"] {
            assert_eq!(json_text(text.as_bytes()), None, "{text}");
        }
    }

    #[test]
    fn a_body_is_json_only_when_it_parses() {
        assert_eq!(
            body_as_json(br#"{"a":1}"#),
            Some(serde_json::json!({"a": 1}))
        );
        assert!(body_as_json(b"not json").is_none());
    }

    #[test]
    fn a_joined_body_has_the_numbers_and_the_order_of_the_server_on_one_line() {
        for (body, line) in [
            (
                "{\r\n \"id\" : 1234567890123456789012345,\n \"price\": [1.10, 1E5, -0]\n}\n",
                r#"{"id":1234567890123456789012345,"price":[1.10,1E5,-0]}"#,
            ),
            (
                r#" {"b": "x : y, \\\"}", "a": null, "a": true} "#,
                r#"{"b":"x : y, \\\"}","a":null,"a":true}"#,
            ),
            (r#""\u65e5\u672c\/\n""#, r#""日本/\n""#),
            ("[ ]", "[]"),
            ("7\n", "7"),
        ] {
            assert_eq!(join_json(body.as_bytes(), usize::MAX).unwrap(), line);
        }
        let deep = "[".repeat(5_000) + &"]".repeat(5_000);
        for body in ["[1e999]", r#"["\ud83d"]"#, "", "{1:2}", deep.as_str()] {
            assert_eq!(join_json(body.as_bytes(), usize::MAX), None, "{body:.9}");
        }
    }

    #[test]
    fn a_joined_body_counts_the_elements_it_leaves_out() {
        let body = r#"{"a":[1.10,[1,2,3],{"b":[4,5]}],"c":[[]],"d":[]}"#;
        for (keep, line) in [
            (
                0,
                r#"{"a":[{"…":{"omitted":3}}],"c":[{"…":{"omitted":1}}],"d":[]}"#,
            ),
            (1, r#"{"a":[1.10,{"…":{"omitted":2}}],"c":[[]],"d":[]}"#),
            (
                2,
                r#"{"a":[1.10,[1,2,{"…":{"omitted":1}}],{"…":{"omitted":1}}],"c":[[]],"d":[]}"#,
            ),
            (3, body),
        ] {
            assert_eq!(join_json(body.as_bytes(), keep).unwrap(), line);
        }
    }
}
