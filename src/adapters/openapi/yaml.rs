//! A YAML description as the JSON value it stands for.

use std::fmt;

use serde::de::{Deserialize, Deserializer, Error, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Value};

pub(super) fn read_yaml(bytes: &[u8]) -> Result<Value, serde_saphyr::Error> {
    // Trusted API descriptions may be large: no node or event budget.
    let mut options = serde_saphyr::Options::default();
    options.budget = None;
    // The lines around the fault may hold a credential: any file can be named.
    options.with_snippet = false;
    // OpenAPI has the types of JSON in YAML 1.2. `NO`, `on`, `1_000`, `0123` and
    // `0X1F` are texts there, and a key is one whatever it is, `null` too.
    options.strict_booleans = true;
    options.allow_numeric_underscores = false;
    options.leading_zero_numbers_as_strings = true;
    options.lowercase_radix_prefixes_only = true;
    options.null_as_string = true;
    serde_saphyr::from_slice_with_options::<Node>(bytes, options).map(|Node(value)| value)
}

/// What [`Value`] reads by itself, but for an integer outside 64 bits: `Value`
/// takes one from the digits of a JSON text only.
struct Node(Value);

impl<'de> Deserialize<'de> for Node {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(ReadNode).map(Self)
    }
}

struct ReadNode;

impl<'de> Visitor<'de> for ReadNode {
    type Value = Value;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a YAML node")
    }

    fn visit_unit<E>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }

    fn visit_bool<E>(self, value: bool) -> Result<Value, E> {
        Ok(value.into())
    }

    fn visit_i64<E>(self, value: i64) -> Result<Value, E> {
        Ok(value.into())
    }

    fn visit_u64<E>(self, value: u64) -> Result<Value, E> {
        Ok(value.into())
    }

    fn visit_i128<E: Error>(self, value: i128) -> Result<Value, E> {
        serde_json::from_str(&value.to_string()).map_err(E::custom)
    }

    fn visit_u128<E: Error>(self, value: u128) -> Result<Value, E> {
        serde_json::from_str(&value.to_string()).map_err(E::custom)
    }

    fn visit_f64<E>(self, value: f64) -> Result<Value, E> {
        Ok(value.into())
    }

    fn visit_str<E>(self, value: &str) -> Result<Value, E> {
        Ok(value.into())
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut nodes: A) -> Result<Value, A::Error> {
        let mut items = Vec::new();
        while let Some(Node(item)) = nodes.next_element()? {
            items.push(item);
        }
        Ok(Value::Array(items))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut nodes: A) -> Result<Value, A::Error> {
        let mut members = Map::new();
        while let Some((name, Node(value))) = nodes.next_entry()? {
            members.insert(name, value);
        }
        Ok(Value::Object(members))
    }
}
