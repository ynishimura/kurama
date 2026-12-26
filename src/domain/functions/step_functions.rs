//! Authorize one Standard execution and project its terminal event chain onto safe fields.

use super::error_mapping::StsErrorKind;
use super::openapi::is_hidden;
use crate::domain::types::Profile;
use serde::{Deserialize, Serialize};

/// One local principal, role and machine. No wildcards or caller-selected limits.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    pub uid: u32,
    pub profile: String,
    pub role_arn: String,
    pub state_machine_arn: String,
    #[serde(default)]
    pub states: Vec<String>,
}

/// Why nothing is read. None names the ARN that was asked for.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Denied {
    #[error("no execution may be diagnosed: config.toml has no [agent.step_functions]")]
    NotConfigured,
    /// The section does not fit this user or its profile, whatever the ARN.
    #[error("[agent.step_functions] {0}")]
    Section(String),
    #[error("[agent.step_functions] cannot be checked: the AWS files cannot be read")]
    Unchecked,
    #[error("the ARN names no execution of the state machine in [agent.step_functions]")]
    Execution,
}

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
    machine: StateMachine<'a>,
}

/// What the ARN of a state machine or of one execution names.
#[derive(Clone, Copy, PartialEq, Eq)]
struct StateMachine<'a> {
    region: &'a str,
    account: &'a str,
    name: &'a str,
}

fn identifier(name: &str) -> bool {
    (1..=80).contains(&name.len())
        && name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
}

impl<'a> StateMachine<'a> {
    fn of_execution(arn: &'a str) -> Option<Self> {
        let (machine, execution) = arn.rsplit_once(':')?;
        identifier(execution)
            .then(|| Self::parse(machine, "execution"))
            .flatten()
    }

    fn parse(arn: &'a str, resource: &str) -> Option<Self> {
        let mut parts = arn.strip_prefix("arn:aws:states:")?.split(':');
        let [Some(region), Some(account), Some(kind), Some(name), None] =
            std::array::from_fn(|_| parts.next())
        else {
            return None;
        };
        let known = kind == resource
            && !region.is_empty()
            && region
                .bytes()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
            && account.len() == 12
            && account.bytes().all(|c| c.is_ascii_digit())
            && identifier(name);
        known.then_some(Self {
            region,
            account,
            name,
        })
    }

    fn owns(&self, role_arn: &str) -> bool {
        role_arn.starts_with(&format!("arn:aws:iam::{}:role/", self.account))
    }
}

impl Policy {
    /// The section that allows `profile` to read the state machine of the
    /// execution `arn`; `None` where it does not fit, or where a person would
    /// not see all of what they agree to. No state may be named yet: which
    /// ones may is for the person to say.
    pub fn for_execution(arn: &str, uid: u32, profile: &Profile) -> Option<Self> {
        let machine = StateMachine::of_execution(arn)?;
        let seen = [profile.name(), profile.role_arn_raw()?].concat();
        if seen.chars().any(is_hidden) {
            return None;
        }
        let policy = Self {
            uid,
            profile: profile.name().to_owned(),
            role_arn: profile.role_arn_raw()?.to_owned(),
            state_machine_arn: format!(
                "arn:aws:states:{}:{}:stateMachine:{}",
                machine.region, machine.account, machine.name
            ),
            states: Vec::new(),
        };
        policy.check_section(uid, profile).is_ok().then_some(policy)
    }

    /// Whether the section fits the user and the profile it names. A read
    /// and `kurama config check` ask the same.
    pub fn check_section(&self, uid: u32, profile: &Profile) -> Result<(), Denied> {
        self.read_machine(uid, profile).map(drop)
    }

    fn read_machine(&self, uid: u32, profile: &Profile) -> Result<StateMachine<'_>, Denied> {
        let unfit = |why: String| Err(Denied::Section(why));
        let Some(machine) = StateMachine::parse(&self.state_machine_arn, "stateMachine") else {
            return unfit(
                "state_machine_arn is not arn:aws:states:REGION:ACCOUNT:stateMachine:NAME".into(),
            );
        };
        if !machine.owns(&self.role_arn) {
            return unfit("role_arn is not a role in the account of state_machine_arn".into());
        }
        if profile.name() != self.profile || profile.role_arn_raw() != Some(&self.role_arn) {
            return unfit(format!(
                "role_arn is not the role of the profile {}",
                self.profile
            ));
        }
        let Some(region) = profile.region_raw() else {
            return unfit(format!("the profile {} has no region", self.profile));
        };
        if region != machine.region {
            return unfit(format!(
                "the region of state_machine_arn is not that of the profile {}",
                self.profile
            ));
        }
        if self.uid != uid {
            return unfit(format!("uid is {}, and this user is {uid}", self.uid));
        }
        Ok(machine)
    }

    pub fn authorize<'a>(
        &'a self,
        uid: u32,
        arn: &'a str,
        profile: Profile,
    ) -> Result<Authorized<'a>, Denied> {
        let machine = self.read_machine(uid, &profile)?;
        if StateMachine::of_execution(arn) != Some(machine) {
            return Err(Denied::Execution);
        }
        Ok(Authorized {
            policy: self,
            profile,
            arn,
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
        self.machine.region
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
            account: self.machine.account,
            region: self.machine.region,
            machine: self.machine.name,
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
    fn a_section_is_made_only_for_a_profile_that_may_read_the_execution() {
        let made = Policy::for_execution(ARN, 501, &profile()).unwrap();
        assert_eq!(made.state_machine_arn, policy().state_machine_arn);
        assert_eq!(made.states, Vec::<String>::new());
        assert!(made.authorize(501, ARN, profile()).is_ok());

        for (arn, profile) in [
            (ARN, Profile::new("dev").with_region_raw("ap-northeast-1")),
            (ARN, profile().with_region_raw("us-east-1")),
            (
                ARN,
                profile().with_role_arn_raw("arn:aws:iam::999999999999:role/Dev"),
            ),
            (
                ARN,
                profile().with_role_arn_raw("arn:aws:iam::123456789012:role/\u{1b}[2KDev"),
            ),
            (&policy().state_machine_arn, profile()),
            ("Orders", profile()),
        ] {
            let made = Policy::for_execution(arn, 501, &profile);
            assert!(made.is_none(), "{arn} {profile:?}");
        }
    }

    #[test]
    fn a_section_that_does_not_fit_says_which_key() {
        let change = |change: fn(&mut Policy)| {
            let mut policy = policy();
            change(&mut policy);
            policy
        };
        let fits = profile();
        for (policy, profile, why) in [
            (
                change(|p| p.state_machine_arn.push_str(":1")),
                fits.clone(),
                "state_machine_arn is not arn:",
            ),
            (
                change(|p| p.role_arn = p.role_arn.replace("1234", "9999")),
                fits.clone(),
                "role_arn is not a role in the account",
            ),
            (
                policy(),
                fits.clone()
                    .with_role_arn_raw("arn:aws:iam::123456789012:role/Other"),
                "role_arn is not the role of the profile dev",
            ),
            (
                policy(),
                fits.clone().with_region_raw("us-east-1"),
                "the region of state_machine_arn is not",
            ),
            (
                policy(),
                Profile::new("dev").with_role_arn_raw(policy().role_arn),
                "the profile dev has no region",
            ),
            // Digits alone are no account: it has twelve.
            (
                change(|p| {
                    p.role_arn = p.role_arn.replace("123456789012", "12");
                    p.state_machine_arn = p.state_machine_arn.replace("123456789012", "12");
                }),
                fits.clone().with_role_arn_raw("arn:aws:iam::12:role/Dev"),
                "state_machine_arn is not arn:",
            ),
            (
                change(|p| p.uid = 7),
                fits.clone(),
                "uid is 7, and this user is 501",
            ),
        ] {
            match policy.authorize(501, ARN, profile) {
                Err(Denied::Section(said)) => assert!(said.starts_with(why), "{said}"),
                other => panic!("{why}: {:?}", other.err()),
            }
        }
        let other = ARN.replace("Orders", "Other");
        let denied = policy().authorize(501, &other, fits).err();
        assert_eq!(denied, Some(Denied::Execution));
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
