//! Who connects to a database server: a name in config.toml, or where it is kept.

use serde::de::IntoDeserializer;

use super::SecretRef;

/// The `username` of a `[db.*]`. It is no credential, so it may be written out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DbUser {
    Named(String),
    Kept(SecretRef),
}

impl<'de> serde::Deserialize<'de> for DbUser {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        if SecretRef::is_value(&text) {
            return Ok(Self::Named(text));
        }
        SecretRef::deserialize(text.into_deserializer()).map(Self::Kept)
    }
}

impl serde::Serialize for DbUser {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Named(name) => serializer.serialize_str(name),
            Self::Kept(reference) => reference.serialize(serializer),
        }
    }
}
