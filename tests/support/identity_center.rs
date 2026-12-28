//! A fake IAM Identity Center: the sign-in (`/client/register`, `/device_authorization`, `/token`), which issues `SSO_TOKEN`, and the portal, which lists the accounts and roles and gives the credentials of a role for it, and ends a session (`/logout`).

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::{Value, json};
use wiremock::matchers::{header, method, path, query_param};
use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

use super::{
    FAKE_AUTH_CODE, RESULT_ACCESS_KEY, RESULT_SECRET, RESULT_TOKEN, Run, Scenario, Verification,
};

/// The access token of every login the fake portal knows.
pub const SSO_TOKEN: &str = "fake-sso-token";
/// The other secrets a sign-in gives. Like the token they belong in the file
/// of the login, and nowhere else.
pub const SSO_REFRESH_TOKEN: &str = "fake-sso-refresh-token";
pub const SSO_CLIENT_SECRET: &str = "fake-sso-client-secret";
const SSO_CLIENT_ID: &str = "fake-sso-client";
/// The refresh token of a login that is not renewed any more.
const SSO_ENDED_REFRESH_TOKEN: &str = "ended-session";
/// What a poll asks with, and what the person who opened the page made of it:
/// approved from the second poll on, waiting for ever, or refused.
pub const DEVICE_CODE: &str = "fake-sso-device-code";
const WAITING_DEVICE_CODE: &str = "fake-sso-device-code-nobody-enters";
const REFUSED_DEVICE_CODE: &str = "fake-sso-device-code-of-a-refusal";
/// The start URLs whose sign-in with a code goes like that.
pub const WAITING_START_URL: &str = "https://waiting.awsapps.com/start";
pub const REFUSED_START_URL: &str = "https://refused.awsapps.com/start";
/// What a sign-in gives.
pub const SECRETS: [&str; 4] = [SSO_TOKEN, SSO_REFRESH_TOKEN, SSO_CLIENT_SECRET, DEVICE_CODE];
/// Where the AWS tools keep their logins, below the sandbox.
pub const LOGINS: &str = "home/.aws/sso/cache/";
pub const SSO_USER_CODE: &str = "WXYZ-1234";

/// Where a sign-in and the lists of the portal send their requests.
pub const PATHS: [&str; 6] = [
    "/client/register",
    "/device_authorization",
    "/token",
    "/assignment/accounts",
    "/assignment/roles",
    "/logout",
];
/// The token of a login whose session the portal fails to end.
const SSO_FAILING_TOKEN: &str = "fake-sso-token-of-a-failure";
/// Where the credentials of a role are asked for. A run has these on a list of
/// their own: they are the requests a plan must not make and a run makes once.
const ROLE_CREDENTIALS: &str = "/federation/credentials";
const BEARER: &str = "x-amz-sso_bearer_token";

/// What the person who signs in finds.
#[derive(Clone, Copy)]
pub struct Company {
    /// The number, the name and the roles of each account.
    pub accounts: &'static [(&'static str, &'static str, &'static [&'static str])],
    /// The first sign-ins go to a region without this Identity Center.
    pub wrong_regions: u64,
    /// The first login ends once the roles of that many accounts are listed.
    pub first_login_lists: usize,
}

impl Default for Company {
    fn default() -> Self {
        Self {
            accounts: &[("111122223333", "Acme Prod", &["Reader"])],
            wrong_regions: 0,
            first_login_lists: usize::MAX,
        }
    }
}

/// Items of a list one answer has.
const PAGE: usize = 2;

pub async fn mount(server: &MockServer, company: Company) {
    let logins = Arc::new(AtomicUsize::default());
    if company.wrong_regions > 0 {
        let refusal = json!({
            "error": "invalid_request",
            "error_description": "no such instance\u{1b}[2J\nin this region",
        });
        Mock::given(method("POST"))
            .and(path(PATHS[0]))
            .respond_with(
                ResponseTemplate::new(400)
                    .insert_header("x-amzn-ErrorType", "InvalidRequestException")
                    .set_body_json(refusal),
            )
            .up_to_n_times(company.wrong_regions)
            .mount(server)
            .await;
    }
    let answers = |at: &str, answer: Value| {
        Mock::given(method("POST"))
            .and(path(at))
            .respond_with(ResponseTemplate::new(200).set_body_json(answer))
    };
    answers(
        PATHS[0],
        json!({
            "clientId": SSO_CLIENT_ID,
            "clientSecret": SSO_CLIENT_SECRET,
            "clientSecretExpiresAt": 4_070_908_800_i64,
        }),
    )
    .mount(server)
    .await;
    Mock::given(method("POST"))
        .and(path(PATHS[1]))
        .respond_with(|request: &Request| {
            let params = params_of(request);
            if !names_the_client(&params) {
                return refuse("invalid_client", "InvalidClientException");
            }
            let code = match params.get("start_url").map(String::as_str) {
                Some(WAITING_START_URL) => WAITING_DEVICE_CODE,
                Some(REFUSED_START_URL) => REFUSED_DEVICE_CODE,
                _ => DEVICE_CODE,
            };
            let page = "https://device.sso.example/";
            ResponseTemplate::new(200).set_body_json(json!({
                "deviceCode": code,
                "userCode": SSO_USER_CODE,
                "verificationUri": page,
                "verificationUriComplete": format!("{page}?user_code={SSO_USER_CODE}"),
                "expiresIn": 600,
                "interval": 1,
            }))
        })
        .mount(server)
        .await;
    Mock::given(method("POST"))
        .and(path(PATHS[2]))
        .respond_with(Tokens {
            polls: AtomicUsize::default(),
            logins: logins.clone(),
        })
        .mount(server)
        .await;
    mount_portal(server).await;
    mount_lists(server, company, logins).await;
}

/// The accounts and their roles, a page at a time, for `SSO_TOKEN`; without it
/// the answer is the one of `mount_portal`.
async fn mount_lists(server: &MockServer, company: Company, logins: Arc<AtomicUsize>) {
    let list = |at: &str, name: &'static str, items: fn(Company, &Request) -> Vec<Value>| {
        let logins = logins.clone();
        Mock::given(method("GET"))
            .and(path(at))
            .and(header(BEARER, SSO_TOKEN))
            .respond_with(move |request: &Request| {
                let asked = param_of(request, "account_id");
                let mut accounts = company.accounts.iter();
                let nth = accounts.position(|(id, ..)| Some(*id) == asked.as_deref());
                let is_over = nth.is_some_and(|nth| nth >= company.first_login_lists);
                if is_over && logins.load(Ordering::SeqCst) == 1 {
                    return refuse_token();
                }
                let from = param_of(request, "next_token");
                let from = from.and_then(|from| from.parse().ok()).unwrap_or(0);
                let items = items(company, request);
                let next = from + PAGE;
                let page = items[from.min(items.len())..next.min(items.len())].to_vec();
                let next = (next < items.len()).then(|| next.to_string());
                ResponseTemplate::new(200).set_body_json(json!({ name: page, "nextToken": next }))
            })
    };
    let accounts = list(PATHS[3], "accountList", |company, _| {
        let account = |(id, name, _): &(&str, &str, &[&str])| json!({ "accountId": id, "accountName": name, "emailAddress": "aws@corp.example" });
        company.accounts.iter().map(account).collect()
    });
    let roles = list(PATHS[4], "roleList", |company, request| {
        let asked = param_of(request, "account_id").unwrap_or_default();
        let of = (company.accounts.iter()).filter(|(id, ..)| *id == asked);
        of.flat_map(|(id, _, roles)| roles.iter().map(move |role| (id, role)))
            .map(|(id, role)| json!({ "accountId": id, "roleName": role }))
            .collect()
    });
    accounts.mount(server).await;
    roles.mount(server).await;
}

/// `<account id>/<role>`, of a request for the credentials of a role.
pub fn role_asked_for(request: &Request) -> Option<String> {
    let member = |name| param_of(request, name).unwrap_or_default();
    (request.url.path() == ROLE_CREDENTIALS)
        .then(|| format!("{}/{}", member("account_id"), member("role_name")))
}

fn param_of(request: &Request, name: &str) -> Option<String> {
    let mut pairs = request.url.query_pairs();
    pairs.find_map(|(key, value)| (key == name).then(|| value.into_owned()))
}

/// The members of a request, by the names OAuth gives them. A list is joined
/// with spaces, as OAuth writes one. A logout has the token of the login alone.
pub fn params_of(request: &Request) -> BTreeMap<String, String> {
    if request.url.path() == PATHS[5] {
        let token = request.headers.get(BEARER).and_then(|it| it.to_str().ok());
        return BTreeMap::from([("token".into(), token.unwrap_or_default().into())]);
    }
    if request.method == "GET" {
        return request.url.query_pairs().into_owned().collect();
    }
    let body: BTreeMap<String, Value> = serde_json::from_slice(&request.body).unwrap_or_default();
    body.into_iter()
        .map(|(name, value)| {
            let name = name.chars().fold(String::new(), |mut name, letter| {
                if letter.is_ascii_uppercase() {
                    name.push('_');
                }
                name.push(letter.to_ascii_lowercase());
                name
            });
            let text = match value {
                Value::String(text) => text,
                Value::Array(items) => items
                    .iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join(" "),
                other => other.to_string(),
            };
            (name, text)
        })
        .collect()
}

/// Whether a request is from the client `/client/register` answered.
fn names_the_client(params: &BTreeMap<String, String>) -> bool {
    let is = |name: &str, value: &str| params.get(name).is_some_and(|sent| sent == value);
    is("client_id", SSO_CLIENT_ID) && is("client_secret", SSO_CLIENT_SECRET)
}

fn refuse(error: &str, kind: &str) -> ResponseTemplate {
    ResponseTemplate::new(400)
        .insert_header("x-amzn-ErrorType", kind)
        .set_body_json(json!({ "error": error, "error_description": "the fake refuses" }))
}

/// `SSO_TOKEN`, from the registered client alone, for the code the fake browser
/// brings, for a refresh token and, from the second poll on, for the device
/// code. The page the code is from does not come here, so whether the verifier
/// and the redirect belong to it is for `assume_role_sso_signs_in_and_goes_on`.
struct Tokens {
    polls: AtomicUsize,
    /// How often a person signed in.
    logins: Arc<AtomicUsize>,
}

impl Respond for Tokens {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        let params = params_of(request);
        let param = |name: &str| params.get(name).map(String::as_str);
        if !names_the_client(&params) {
            return refuse("invalid_client", "InvalidClientException");
        }
        let known = match param("grant_type") {
            Some("authorization_code") => param("code") == Some(FAKE_AUTH_CODE),
            Some("refresh_token") => param("refresh_token") != Some(SSO_ENDED_REFRESH_TOKEN),
            Some("urn:ietf:params:oauth:grant-type:device_code") => match param("device_code") {
                Some(REFUSED_DEVICE_CODE) => {
                    return refuse("access_denied", "AccessDeniedException");
                }
                Some(DEVICE_CODE) if self.polls.fetch_add(1, Ordering::SeqCst) > 0 => true,
                Some(DEVICE_CODE | WAITING_DEVICE_CODE) => {
                    return refuse("authorization_pending", "AuthorizationPendingException");
                }
                _ => false,
            },
            _ => false,
        };
        if !known {
            return refuse("invalid_grant", "InvalidGrantException");
        }
        self.logins.fetch_add(1, Ordering::SeqCst);
        ResponseTemplate::new(200).set_body_json(json!({
            "accessToken": SSO_TOKEN,
            "refreshToken": SSO_REFRESH_TOKEN,
            "expiresIn": 3600,
            "tokenType": "Bearer",
        }))
    }
}

/// The IAM Identity Center portal: the credentials of `Reader` in one account
/// for `SSO_TOKEN`, a role that is not there or that waits for its turn, and
/// `UnauthorizedException` for all else.
async fn mount_portal(server: &MockServer) {
    let portal = || Mock::given(method("GET")).and(path(ROLE_CREDENTIALS));
    // What AWS answers for a role and for an account the person does not have.
    portal()
        .and(header(BEARER, SSO_TOKEN))
        .respond_with(
            ResponseTemplate::new(403)
                .insert_header("x-amzn-ErrorType", "ForbiddenException")
                .set_body_json(json!({ "message": "No access" })),
        )
        .with_priority(u8::MAX - 1)
        .mount(server)
        .await;
    for (role, status, code) in [
        ("Absent", 404, "ResourceNotFoundException"),
        ("Throttled", 429, "TooManyRequestsException"),
    ] {
        portal()
            .and(query_param("role_name", role))
            .respond_with(
                ResponseTemplate::new(status)
                    .insert_header("x-amzn-ErrorType", code)
                    .set_body_json(json!({ "message": format!("the answer {status}") })),
            )
            .mount(server)
            .await;
    }
    portal()
        .and(header(BEARER, SSO_TOKEN))
        .and(query_param("account_id", "111122223333"))
        .and(query_param("role_name", "Reader"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "roleCredentials": {
                "accessKeyId": RESULT_ACCESS_KEY,
                "secretAccessKey": RESULT_SECRET,
                "sessionToken": RESULT_TOKEN,
                "expiration": 1_893_499_200_000_i64,
            }
        })))
        .mount(server)
        .await;
    let failure = ResponseTemplate::new(400)
        .insert_header("x-amzn-ErrorType", "InvalidRequestException")
        .set_body_json(json!({ "message": "try again\u{1b}[2J" }));
    for (token, answer) in [
        (SSO_TOKEN, ResponseTemplate::new(200)),
        (SSO_FAILING_TOKEN, failure),
    ] {
        Mock::given(method("POST"))
            .and(path(PATHS[5]))
            .and(header(BEARER, token))
            .respond_with(answer)
            .mount(server)
            .await;
    }
    for at in [ROLE_CREDENTIALS, PATHS[3], PATHS[4], PATHS[5]] {
        Mock::given(path(at))
            .respond_with(refuse_token())
            .with_priority(u8::MAX)
            .mount(server)
            .await;
    }
}

fn refuse_token() -> ResponseTemplate {
    ResponseTemplate::new(401)
        .insert_header("x-amzn-ErrorType", "UnauthorizedException")
        .set_body_json(json!({ "message": "Session token not found or invalid" }))
}

/// `corp` signs in, `dev` is a role its keys assume, and `legacy` names its
/// start URL itself.
pub const AWS_CONFIG: &str = "\
[profile corp]
sso_session = corp
sso_account_id = 111122223333
sso_role_name = Reader
region = ap-northeast-1

[sso-session corp]
sso_start_url = https://corp.awsapps.com/start
sso_region = eu-west-1

[profile dev]
role_arn = arn:aws:iam::123456789012:role/dev
source_profile = corp
region = ap-northeast-1

[profile legacy]
sso_start_url = https://legacy.awsapps.com/start
sso_region = eu-west-1
sso_account_id = 111122223333
sso_role_name = Reader
region = ap-northeast-1

[profile waiting]
sso_session = waiting
sso_account_id = 111122223333
sso_role_name = Reader
region = ap-northeast-1

[sso-session waiting]
sso_start_url = https://waiting.awsapps.com/start
sso_region = eu-west-1

[profile refused]
sso_start_url = https://refused.awsapps.com/start
sso_region = eu-west-1
sso_account_id = 111122223333
sso_role_name = Reader
region = ap-northeast-1
";
/// The names the AWS tools give the logins of `corp` and `legacy`.
pub const CORP_LOGIN: &str = "home/.aws/sso/cache/ee0bfd2552fbd840c02cc48b6e823320543c450f.json";
pub const LEGACY_LOGIN: &str = "home/.aws/sso/cache/79e435d7a515078e81c9dffc35f38d5687ebd3a7.json";
pub const WAITING_LOGIN: &str = "home/.aws/sso/cache/12625ba3c14eddfc43fddb76cbc069528cec8b7f.json";
/// By its file a login the AWS tools renew, but the session behind it is over.
pub const ENDED_LOGIN: &str = r#"{"accessToken":"old","expiresAt":"2020-01-01T00:00:00Z","refreshToken":"ended-session","clientId":"fake-sso-client","clientSecret":"fake-sso-client-secret","registrationExpiresAt":"2099-01-01T00:00:00Z"}"#;

pub fn sso_scenario(id: &'static str) -> Scenario {
    Scenario::tui(id)
        .for_feature("assume-role")
        .with_aws_config(AWS_CONFIG)
        .with_fake_browser()
}

/// A machine without `~/.aws` and without a connection, where a browser opens.
pub fn new_machine(id: &'static str) -> Scenario {
    Scenario::tui(id)
        .without_aws_files()
        .with_config("[onepassword]\nenabled = false\n")
        .with_token_store()
        .with_fake_browser()
        .with_env_script()
}

pub fn in_home(login: &'static str) -> &'static str {
    login.trim_start_matches("home/")
}

pub fn paths(run: &Run) -> Vec<&str> {
    run.oauth_calls
        .iter()
        .map(|call| call.path.as_str())
        .collect()
}

pub fn expect_logins_written(v: &mut Verification, logins: &[&str]) {
    let written: Vec<_> = v.observed.files_written.clone();
    let written: Vec<_> = written
        .iter()
        .map(String::as_str)
        .filter(|path| !path.ends_with(".lock") && !path.ends_with("/audit.jsonl"))
        .collect();
    v.check(
        &format!("the logins written are exactly {logins:?}"),
        written == logins,
        format!("{written:?}"),
    );
}
