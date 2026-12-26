//! One line of the audit log: what a call was and how it ended, never a secret, a query string, a header or a body.

use crate::domain::types::Timestamp;
use crate::domain::types::approval::Answer;
use serde::{Deserialize, Serialize};

/// What was decided about a call before its command had a result.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Decision {
    Allow,
    Deny,
    /// `kurama mcp` let the call through and its command did not end: the
    /// deadline came, the client or the server went away, or it could not be
    /// started.
    Interrupted,
}

impl Decision {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Allow => "allow",
            Self::Deny => "deny",
            Self::Interrupted => "interrupted",
        }
    }
}

/// What the log holds, oldest first.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AuditLog {
    pub entries: Vec<AuditEntry>,
    /// Lines that are no entry: cut by a crash, or written by a later kurama.
    pub unreadable: usize,
}

/// A call, as `kurama audit` lists it. Every field is something kurama
/// decided or was named on the command line and holds no value a person
/// would keep secret: an `exec` keeps its program and not its arguments,
/// `db` / `data` keep the SHA-256 of their SQL and not the SQL.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditEntry {
    pub time: Timestamp,
    /// An audited command, or `mcp` for what `kurama mcp` decided about a call.
    pub command: String,
    /// The named resource, or the known MCP tool (unknown tools use a fixed label).
    pub target: String,
    /// Whether `KURAMA_AGENT` marked the run as an agent's.
    pub agent: bool,
    /// The HTTP method of the request `api` built.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub method: Option<String>,
    /// The API description's route template.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub route: Option<String>,
    /// The HTTP status of the last response.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<u16>,
    /// `exec`: the program, argv[0].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub program: Option<String>,
    /// `db` / `data`: `sha256:<hex>` of the SQL written on the command line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sql_sha256: Option<String>,
    /// No exit code for an MCP decision or a handed-off exec.
    pub exit_code: Option<u8>,
    /// The `error[CODE]` a failed call ended with, such as
    /// `AGENT_POLICY_DENIED`: a name, never the message.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_code: Option<String>,
    pub duration_ms: u64,
    /// Local Step Functions requests only. No execution ARN or state name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decision: Option<Decision>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caller_uid: Option<u32>,
    /// The configured name selected by the HTTP bearer. Never a tool argument.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client: Option<String>,
    /// The id `kurama mcp` made for a call: on its decision and on the entry
    /// of the command it started. Never one a client sent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub call_id: Option<String>,
    /// What came of asking the person at this Mac about an agent's call.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approval: Option<Answer>,
}
