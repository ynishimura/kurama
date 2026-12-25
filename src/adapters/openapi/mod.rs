//! OpenAPI documents on disk and on the wire: JSON or YAML bytes parsed
//! into a `serde_json::Value` (the domain normalizes it), and the cache of
//! documents fetched from a URL (`cache`).

pub mod cache;
mod loader;
mod yaml;

pub use cache::{CachedSpec, SpecCache};
pub use loader::{
    FileReadError, default_cache_dir, expand_home, parse_spec, read_file, read_offline,
    read_offline_spec,
};

/// The document as JSON: parsed as JSON first, as YAML when that fails.
/// When neither parses, the error of the format the text looks like is
/// reported.
pub fn parse_document(bytes: &[u8]) -> Result<serde_json::Value, String> {
    let json_error = match serde_json::from_slice::<serde_json::Value>(bytes) {
        Ok(document) => return Ok(document),
        Err(error) => error,
    };
    let yaml_error = match yaml::read_yaml(bytes) {
        Ok(document) => return Ok(document),
        Err(error) => error,
    };
    let looks_like_json = bytes
        .iter()
        .find(|byte| !byte.is_ascii_whitespace())
        .is_some_and(|byte| *byte == b'{' || *byte == b'[');
    if looks_like_json {
        Err(format!("JSON: {json_error}"))
    } else {
        Err(format!("YAML: {}", one_line(&yaml_error.to_string())))
    }
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_and_yaml_documents_parse_to_the_same_value() {
        let json = br#"{"openapi": "3.0.0", "paths": {"/x": {"get": {"responses": {"200": {"description": "ok"}}}}}}"#;
        let yaml = b"openapi: \"3.0.0\"\npaths:\n  /x:\n    get:\n      responses:\n        200:\n          description: ok\n";
        let from_json = parse_document(json).unwrap();
        let from_yaml = parse_document(yaml).unwrap();
        assert_eq!(
            from_json, from_yaml,
            "a YAML integer key becomes a string key"
        );
        assert_eq!(
            from_yaml["paths"]["/x"]["get"]["responses"]["200"]["description"],
            "ok"
        );
    }

    #[test]
    fn yaml_scalars_keep_their_types_where_json_has_them() {
        let document =
            parse_document(b"required: true\nlimit: 20\nratio: 0.5\nname: 'x'\n").unwrap();
        assert_eq!(document["required"], true);
        assert_eq!(document["limit"], 20);
        assert_eq!(document["ratio"], 0.5);
        assert_eq!(document["name"], "x");
    }

    /// The two files are one document: what is plain in the YAML is a text in the
    /// JSON wherever YAML 1.2 has a text.
    #[test]
    fn a_description_is_the_same_in_yaml_and_in_json() {
        let json = include_bytes!("../../../tests/fixtures/openapi/words.json");
        let yaml = include_bytes!("../../../tests/fixtures/openapi/words.yaml");
        assert_eq!(parse_document(yaml).unwrap(), parse_document(json).unwrap());
    }

    #[test]
    fn an_integer_of_yaml_outside_64_bits_is_read_as_json_reads_it() {
        for digits in [
            "18446744073709551615",
            "18446744073709551616",
            "-9223372036854775808",
            "-9223372036854775809",
            "-9223372036854776000",
            "12345678901234567890123456789",
        ] {
            assert_eq!(
                parse_document(format!("- {digits}\n").as_bytes()).unwrap(),
                parse_document(format!("[{digits}]").as_bytes()).unwrap(),
                "{digits}"
            );
        }
    }

    /// Any path may be opened as a description, a file of credentials too.
    #[test]
    fn an_error_quotes_nothing_of_the_file() {
        for text in [
            "# work\n[default]\naws_access_key_id = PRIVATE_ID\naws_secret_access_key = PRIVATE_KEY\n",
            "machine: x\n  login: PRIVATE_USER\n password: PRIVATE_WORD\n",
            "token: *PRIVATE_ALIAS\n",
            "token: 'PRIVATE_OPEN\n",
            "a: PRIVATE_ONE: PRIVATE_TWO\n",
            "{\"token\": \"PRIVATE_JSON\" oops}",
        ] {
            let error = parse_document(text.as_bytes()).unwrap_err();
            assert!(!error.contains("PRIVATE"), "{error}");
            assert!(error.contains("line"), "{error}");
        }
    }

    #[test]
    fn errors_name_the_format_the_text_looks_like() {
        let error = parse_document(b"{\"openapi\": ").unwrap_err();
        assert!(error.starts_with("JSON: "), "{error}");
        let error = parse_document(b"openapi: [unclosed\n  - x: {\n").unwrap_err();
        assert!(error.starts_with("YAML: "), "{error}");
        assert!(!error.contains('\n'));
    }
}
