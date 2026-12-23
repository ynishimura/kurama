//! Authorize one Standard execution and project its terminal event chain onto safe fields.

use super::error_mapping::StsErrorKind;
use crate::domain::types::Profile;
use serde::{Deserialize, Serialize};

/// One local principal, role and machine. No wildcards or caller-selected limits.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    pub uid: u32,
    pub profile: String,
    pub role_arn: String,
    pub state_machine_arn: String,
    #[serde(default)]
    pub states: Vec<String>,
}

#[derive(Debug, thiserror::Error)]
#[error("the local user, role profile and execution must match [agent.step_functions]")]
pub struct Denied;

/// The role of the policy gave no session. The words of AWS or of a credential
/// helper stay out; the hint names a run that shows them.
#[derive(Debug, thiserror::Error)]
#[error("no session for the role of [agent.step_functions]")]
pub struct RoleUnavailable {
    pub kind: StsErrorKind,
    pub profile: String,
}

/// Why an authorized execution was not diagnosed: whether to wait, to run
/// again, or to stop. None holds what AWS wrote.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ReadFailed {
    #[error("AWS Step Functions is throttling the reads of this account")]
    Throttled,
    #[error("AWS no longer accepts the role session of this run")]
    Expired,
    #[error("the role of [agent.step_functions] may not read this execution")]
    Denied,
    #[error("could not verify a failed Standard execution within the diagnostic limits")]
    Unverified,
}

/// What a refused read means, by its status and the `__type` of its body
/// (`com.amazonaws.swf.service.v2.model#ThrottlingException`).
pub fn classify_refusal(status: u16, body: &[u8]) -> ReadFailed {
    #[derive(Deserialize)]
    struct Refusal {
        #[serde(rename = "__type")]
        kind: String,
    }
    let refusal = serde_json::from_slice::<Refusal>(body);
    let kind = refusal.as_ref().map_or("", |refusal| &refusal.kind);
    let kind = kind.rsplit('#').next().unwrap_or_default();
    // The key of an encrypted state machine refuses in its own name.
    match kind.strip_prefix("Kms").unwrap_or(kind) {
        "ThrottlingException" => ReadFailed::Throttled,
        "ExpiredTokenException" | "UnrecognizedClientException" => ReadFailed::Expired,
        "AccessDeniedException" => ReadFailed::Denied,
        _ if status == 429 => ReadFailed::Throttled,
        _ => ReadFailed::Unverified,
    }
}

/// The only input the reader accepts. No caller can swap in a new profile or ARN.
pub struct Authorized<'a> {
    policy: &'a Policy,
    profile: Profile,
    arn: &'a str,
    account: &'a str,
    region: &'a str,
    machine: &'a str,
}

fn identifier(name: &str) -> bool {
    (1..=80).contains(&name.len())
        && name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
}

impl Policy {
    pub fn authorize<'a>(
        &'a self,
        uid: u32,
        arn: &'a str,
        profile: Profile,
    ) -> Result<Authorized<'a>, Denied> {
        let mut parts = arn.split(':');
        let [
            Some("arn"),
            Some("aws"),
            Some("states"),
            Some(region),
            Some(account),
            Some("execution"),
            Some(machine),
            Some(execution),
            None,
        ] = std::array::from_fn(|_| parts.next())
        else {
            return Err(Denied);
        };
        if self.uid != uid
            || profile.name() != self.profile
            || profile.role_arn_raw() != Some(&self.role_arn)
            || !self
                .role_arn
                .starts_with(&format!("arn:aws:iam::{account}:role/"))
            || profile.account_id() != Some(account)
            || profile.region_raw() != Some(region)
            || region.is_empty()
            || !region
                .bytes()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
            || !identifier(machine)
            || !identifier(execution)
            || self.state_machine_arn
                != format!("arn:aws:states:{region}:{account}:stateMachine:{machine}")
        {
            return Err(Denied);
        }
        Ok(Authorized {
            policy: self,
            profile,
            arn,
            account,
            region,
            machine,
        })
    }
}

pub const EVENT_LIMIT: usize = 100;

/// Only these fields are decoded. Input, output, error, cause, and new AWS fields are ignored.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Description {
    execution_arn: String,
    state_machine_arn: String,
    status: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct History {
    events: Vec<Event>,
    next_token: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Event {
    id: u64,
    previous_event_id: Option<u64>,
    #[serde(rename = "type")]
    kind: String,
    state_entered_event_details: Option<Entered>,
}

#[derive(Deserialize)]
struct Entered {
    name: String,
}

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
enum Evidence {
    Linked,
    Withheld,
    Missing,
    Incomplete,
}

/// The complete output allowlist. No AWS response value is ever serialized wholesale.
#[derive(Serialize)]
pub struct Diagnostic<'a> {
    account: &'a str,
    region: &'a str,
    machine: &'a str,
    operations: [&'static str; 2],
    status: &'static str,
    state: Option<&'a str>,
    event_ids: Vec<u64>,
    evidence: Evidence,
    truncated: bool,
    confidence: &'static str,
    next_check: &'static str,
}

impl<'a> Authorized<'a> {
    pub fn profile(&self) -> &Profile {
        &self.profile
    }
    pub fn arn(&self) -> &str {
        self.arn
    }
    pub fn region(&self) -> &str {
        self.region
    }

    pub fn check_description(&self, description: Description) -> Result<(), ReadFailed> {
        if description.execution_arn != self.arn
            || description.state_machine_arn != self.policy.state_machine_arn
            || description.status != "FAILED"
        {
            return Err(ReadFailed::Unverified);
        }
        Ok(())
    }

    pub fn diagnose(&self, history: History) -> Result<Diagnostic<'a>, ReadFailed> {
        let History { events, next_token } = history;
        if events.len() > EVENT_LIMIT {
            return Err(ReadFailed::Unverified);
        }
        let truncated = next_token.is_some();
        let mut answer = Diagnostic {
            account: self.account,
            region: self.region,
            machine: self.machine,
            operations: ["DescribeExecution", "GetExecutionHistory"],
            status: "FAILED",
            state: None,
            event_ids: Vec::new(),
            evidence: if truncated {
                Evidence::Incomplete
            } else {
                Evidence::Missing
            },
            truncated,
            confidence: "unknown",
            next_check: "Inspect the terminal event chain in the Step Functions console.",
        };
        // A nearby entry can belong to another branch or a caught retry. Follow
        // only the terminal failure's links and never cross a success or redrive.
        let Some(mut event) = events.first().filter(|e| e.kind == "ExecutionFailed") else {
            return Ok(answer);
        };
        let mut failed_task = false;
        loop {
            if event.id == 0 || events.iter().filter(|e| e.id == event.id).count() != 1 {
                break;
            }
            answer.event_ids.push(event.id);
            match event.kind.as_str() {
                "ExecutionFailed" if answer.event_ids.len() == 1 => {}
                "TaskFailed"
                | "TaskTimedOut"
                | "LambdaFunctionFailed"
                | "LambdaFunctionTimedOut" => failed_task = true,
                "TaskScheduled"
                | "TaskStarted"
                | "LambdaFunctionScheduled"
                | "LambdaFunctionStarted"
                    if failed_task => {}
                "FailStateEntered" | "TaskStateEntered"
                    if failed_task || event.kind == "FailStateEntered" =>
                {
                    let Some(details) = &event.state_entered_event_details else {
                        break;
                    };
                    answer.state = self
                        .policy
                        .states
                        .iter()
                        .find(|name| **name == details.name && identifier(name))
                        .map(String::as_str);
                    if answer.state.is_some() {
                        answer.evidence = Evidence::Linked;
                        answer.confidence = "state_only";
                        answer.next_check = "Review the linked failure in the Step Functions console before attributing a cause.";
                    } else {
                        answer.evidence = Evidence::Withheld;
                        answer.next_check = "Ask the workflow owner to review the linked state.";
                    }
                    break;
                }
                _ => break,
            }
            let Some(previous) = event.previous_event_id.filter(|id| *id < event.id) else {
                break;
            };
            let Some(link) = events.iter().find(|e| e.id == previous) else {
                break;
            };
            event = link;
        }
        Ok(answer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_refused_read_is_told_by_its_type_and_not_by_its_message() {
        let model = "com.amazonaws.swf.service.v2.model";
        for (status, kind, expected) in [
            (
                400,
                format!("{model}#ThrottlingException"),
                ReadFailed::Throttled,
            ),
            (400, "ExpiredTokenException".into(), ReadFailed::Expired),
            (
                400,
                "UnrecognizedClientException".into(),
                ReadFailed::Expired,
            ),
            (400, "AccessDeniedException".into(), ReadFailed::Denied),
            (400, "KmsAccessDeniedException".into(), ReadFailed::Denied),
            (400, "KmsThrottlingException".into(), ReadFailed::Throttled),
            (
                400,
                format!("{model}#ExecutionDoesNotExist"),
                ReadFailed::Unverified,
            ),
            (429, "Unknown".into(), ReadFailed::Throttled),
            (500, "InternalFailure".into(), ReadFailed::Unverified),
        ] {
            let body = json!({"__type": kind, "message": "AccessDeniedException expired"});
            let failed = classify_refusal(status, body.to_string().as_bytes());
            assert_eq!(failed, expected, "{status} {kind}");
        }
        assert_eq!(classify_refusal(403, b"<html>"), ReadFailed::Unverified);
    }

    const ARN: &str = "arn:aws:states:ap-northeast-1:123456789012:execution:Orders:failed";

    fn policy() -> Policy {
        Policy {
            uid: 501,
            profile: "dev".into(),
            role_arn: "arn:aws:iam::123456789012:role/Dev".into(),
            state_machine_arn: "arn:aws:states:ap-northeast-1:123456789012:stateMachine:Orders"
                .into(),
            states: vec!["Charge".into()],
        }
    }

    fn profile() -> Profile {
        Profile::new("dev")
            .with_role_arn_raw(policy().role_arn)
            .with_region_raw("ap-northeast-1")
    }

    #[test]
    fn a_different_caller_role_region_or_machine_cannot_request_a_read() {
        let p = policy();
        assert!(p.authorize(500, ARN, profile()).is_err());
        assert!(
            p.authorize(501, ARN, profile().with_region_raw("us-east-1"))
                .is_err()
        );
        assert!(
            p.authorize(
                501,
                ARN,
                profile().with_role_arn_raw("arn:aws:iam::123456789012:role/Other")
            )
            .is_err()
        );
        for altered in [
            ARN.replace("Orders", "Other"),
            ARN.replace("123456789012", "999999999999"),
            ARN.replace("ap-northeast-1", "us-east-1"),
            ARN.replace("execution", "stateMachine"),
            ARN.replace("failed", ""),
            format!("{ARN}:extra"),
            ARN.replace("Orders", "Orders/child"),
        ] {
            assert!(p.authorize(501, &altered, profile()).is_err());
        }
    }

    #[test]
    fn the_description_must_belong_to_the_exact_failed_execution() {
        let p = policy();
        let request = p.authorize(501, ARN, profile()).unwrap();
        for (arn, machine, status) in [
            ("another execution", p.state_machine_arn.as_str(), "FAILED"),
            (ARN, "another machine", "FAILED"),
            (ARN, p.state_machine_arn.as_str(), "SUCCEEDED"),
        ] {
            assert!(
                request
                    .check_description(Description {
                        execution_arn: arn.into(),
                        state_machine_arn: machine.into(),
                        status: status.into()
                    })
                    .is_err()
            );
        }
    }

    #[test]
    fn only_a_linked_and_approved_state_can_leave_the_history() {
        let p = policy();
        let request = p.authorize(501, ARN, profile()).unwrap();
        let mut page = json!({"events":[
            {"id":7,"type":"ExecutionFailed","previousEventId":5,"cause":"PRIVATE_CAUSE"},
            {"id":6,"type":"TaskStateEntered","stateEnteredEventDetails":{"name":"Unrelated"}},
            {"id":5,"type":"TaskFailed","previousEventId":2,"error":"PRIVATE_ERROR"},
            {"id":2,"type":"TaskStateEntered","stateEnteredEventDetails":{"name":"Charge","input":"PRIVATE_INPUT"}}
        ],"nested":{"token":"PRIVATE_TOKEN"}});
        let read = |page: &serde_json::Value| {
            let history = serde_json::from_value(page.clone()).unwrap();
            let answer = serde_json::to_value(request.diagnose(history).unwrap()).unwrap();
            assert!(!answer.to_string().contains("PRIVATE_"));
            answer
        };
        assert_eq!(read(&page)["state"], "Charge");
        assert_eq!(read(&page)["event_ids"], json!([7, 5, 2]));
        page["events"][3]["stateEnteredEventDetails"]["name"] = json!("PRIVATE_STATE");
        assert_eq!(read(&page)["evidence"], "withheld");
        page["events"][2]["previousEventId"] = json!(1);
        assert_eq!(read(&page)["evidence"], "missing");
        page["nextToken"] = json!("PRIVATE_PAGE");
        assert_eq!(read(&page)["evidence"], "incomplete");
        page["events"][0]["type"] = json!("ExecutionRedriven");
        assert!(read(&page)["state"].is_null());
    }
}
