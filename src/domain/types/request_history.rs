//! The explorer saves the operation, filtered parameters and optional favorite
//! name. No field holds a request body, so older lines still load and serde
//! ignores their body even when the entry is saved again as a favorite.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryEntry {
    /// The operation id (`Operation::id`).
    pub operation: String,
    #[serde(default)]
    pub params: Vec<(String, String)>,
    /// Set on a favorite.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}
