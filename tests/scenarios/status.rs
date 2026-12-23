//! Runtime verification scenario of what `kurama status` says of a profile and what a run with it does. The single states are cases under `tests/cases/status/`.

use crate::support::{Run, SSO_TOKEN, Sandbox, Scenario};
use serde_json::Value;
use sha1::{Digest, Sha1};

/// The settings of a profile, and why a run gets no credentials with them.
struct Setup {
    name: &'static str,
    settings: &'static str,
    lack: Lack,
}

#[derive(Clone, Copy, PartialEq)]
enum Lack {
    Nothing,
    /// The AWS files have no keys. An instance may still give its role, which
    /// only the SDK finds out.
    Keys,
    /// A login, of the profile named here.
    Login(&'static str),
    /// What a person has to change; a part of the reason.
    Setting(&'static str),
}

const SETUPS: &[Setup] = &[
    setup("user", KEYS, Lack::Nothing),
    setup("bare", "output = json", Lack::Keys),
    setup("half", "aws_access_key_id = AKIAHALF", Lack::Keys),
    setup(
        "role",
        "role_arn = {role}\nsource_profile = user",
        Lack::Nothing,
    ),
    setup(
        "to-bare",
        "role_arn = {role}\nsource_profile = bare",
        Lack::Keys,
    ),
    setup(
        "loop",
        "role_arn = {role}\nsource_profile = back",
        Lack::Setting("the role of"),
    ),
    setup(
        "back",
        "role_arn = {role}\nsource_profile = loop",
        Lack::Setting("the role of"),
    ),
    // A source of its own.
    setup(
        "token",
        "role_arn = {role}\nweb_identity_token_file = {home}/token",
        Lack::Nothing,
    ),
    setup(
        "no-token",
        "role_arn = {role}\nweb_identity_token_file = {home}/none",
        Lack::Setting("web_identity_token_file"),
    ),
    setup(
        "token-only",
        "web_identity_token_file = {home}/token",
        Lack::Setting("role_arn"),
    ),
    setup(
        "env",
        "role_arn = {role}\ncredential_source = Environment",
        Lack::Setting("the environment"),
    ),
    setup(
        "box",
        "role_arn = {role}\ncredential_source = EcsContainer",
        Lack::Setting("a container"),
    ),
    setup(
        "elsewhere",
        "role_arn = {role}\ncredential_source = Elsewhere",
        Lack::Setting("Elsewhere"),
    ),
    setup(
        "to-env",
        "role_arn = {role}\nsource_profile = env",
        Lack::Setting("the environment"),
    ),
    // Its source is in ~/.aws/credentials.
    setup(
        "split",
        "role_arn = {role}",
        Lack::Setting("the environment"),
    ),
    setup(
        "to-split",
        "role_arn = {role}\nsource_profile = split",
        Lack::Setting("the environment"),
    ),
    setup(
        "login",
        "login_session = arn",
        Lack::Setting("login_session"),
    ),
    // IAM Identity Center.
    setup("sso", "sso_session = valid\n{sso}", Lack::Nothing),
    setup(
        "legacy",
        "sso_start_url = https://valid\nsso_region = eu-west-1\n{sso}",
        Lack::Nothing,
    ),
    setup(
        "to-sso",
        "role_arn = {role}\nsource_profile = sso",
        Lack::Nothing,
    ),
    setup("renewed", "sso_session = renewed\n{sso}", Lack::Nothing),
    setup("never", "sso_session = never\n{sso}", Lack::Login("never")),
    setup("ended", "sso_session = ended\n{sso}", Lack::Login("ended")),
    setup(
        "legacy-ended",
        "sso_start_url = https://ended\nsso_region = eu-west-1\n{sso}",
        Lack::Login("legacy-ended"),
    ),
    setup(
        "to-ended",
        "role_arn = {role}\nsource_profile = legacy-ended",
        Lack::Login("legacy-ended"),
    ),
    setup(
        "no-access-token",
        "sso_session = no-access-token\n{sso}",
        Lack::Login("no-access-token"),
    ),
    setup(
        "offset",
        "sso_session = offset\n{sso}",
        Lack::Login("offset"),
    ),
    setup(
        "null-token",
        "sso_session = null-token\n{sso}",
        Lack::Login("null-token"),
    ),
    setup(
        "registered-offset",
        "sso_session = registered-offset\n{sso}",
        Lack::Login("registered-offset"),
    ),
    setup(
        "session-region",
        "sso_session = valid\nsso_region = eu-west-1\n{sso}",
        Lack::Setting("sso_region"),
    ),
    setup(
        "session-url",
        "sso_session = valid\nsso_start_url = https://valid\n{sso}",
        Lack::Setting("sso_start_url"),
    ),
    setup(
        "no-session",
        "sso_session = undefined\n{sso}",
        Lack::Setting("[sso-session undefined]"),
    ),
    setup(
        "session-half",
        "sso_session = half\n{sso}",
        Lack::Setting("sso_region"),
    ),
    setup(
        "no-region",
        "sso_start_url = https://valid\n{sso}",
        Lack::Setting("sso_region"),
    ),
    setup(
        "account",
        "sso_account_id = 111122223333",
        Lack::Setting("sso_role_name"),
    ),
    setup(
        "no-role",
        "sso_session = valid\naws_access_key_id = a\naws_secret_access_key = b",
        Lack::Setting("sso_account_id"),
    ),
];

const KEYS: &str = "aws_access_key_id = AKIAUSER\naws_secret_access_key = b";

const fn setup(name: &'static str, settings: &'static str, lack: Lack) -> Setup {
    Setup {
        name,
        settings,
        lack,
    }
}

/// For each profile `status`, `status --ready`, `login`, `api --dry-run` and
/// `exec` read the same decision: who is needed, why, and what they run.
#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn status_ready_login_and_the_run_agree_on_every_profile() {
    let mut apis = String::new();
    let mut config = "[sso-session half]\nsso_start_url = https://half\n".to_owned();
    for name in [
        "valid",
        "renewed",
        "never",
        "ended",
        "no-access-token",
        "offset",
        "null-token",
        "registered-offset",
    ] {
        config += &format!(
            "[sso-session {name}]\nsso_start_url = https://{name}\nsso_region = eu-west-1\n"
        );
    }
    for Setup { name, settings, .. } in SETUPS {
        let settings = settings
            .replace("{role}", "arn:aws:iam::123456789012:role/Dev")
            .replace(
                "{sso}",
                "sso_account_id = 111122223333\nsso_role_name = Reader",
            );
        config += &format!("[profile {name}]\nregion = us-east-1\n{settings}\n");
        apis += &format!(
            "[api.to-{name}]\nbase_url = \"https://example.com\"\naws_profile = \"{name}\"\n\
             service = \"execute-api\"\n"
        );
    }
    // Where `aws sso login` keeps the login to a session or a start URL.
    let login_path = |login: &str| -> &'static str {
        let digest: String = Sha1::digest(login)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        format!(".aws/sso/cache/{digest}.json").leak()
    };
    let until = |time: &str| format!(r#"{{"accessToken":"{SSO_TOKEN}","expiresAt":"{time}"}}"#);
    let ended = "2020-01-01T00:00:00Z";
    let scenario = Scenario::new(
        "status_ready_login_and_the_run_agree_on_every_profile",
        "status",
        &[],
    )
    .with_aws_config(config.leak())
    .with_extra_config(&apis)
    .with_home_file("token", "a-web-token")
    .with_home_file(
        ".aws/credentials",
        "[default]\naws_access_key_id = AKIADEFAULT\naws_secret_access_key = b\n\
         [split]\ncredential_source = Environment\n",
    );
    let scenario = [
        ("valid", until("2099-01-01T00:00:00Z")),
        ("https://valid", until("2099-01-01T00:00:00Z")),
        // The portal takes the token still: a run that sent it would work.
        ("ended", until(ended)),
        ("https://ended", until(ended)),
        ("offset", until("2099-01-01T00:00:00+00:00")),
        ("no-access-token", r#"{"expiresAt":"2099-01-01T00:00:00Z"}"#.into()),
        (
            "null-token",
            r#"{"accessToken":null,"expiresAt":"2099-01-01T00:00:00Z"}"#.into(),
        ),
        (
            "registered-offset",
            format!(
                r#"{{"accessToken":"{SSO_TOKEN}","expiresAt":"2099-01-01T00:00:00Z","registrationExpiresAt":"2099-01-01T00:00:00+00:00"}}"#
            ),
        ),
        (
            "renewed",
            format!(
                r#"{{"accessToken":"an-old-token","expiresAt":"{ended}","refreshToken":"r","clientId":"i","clientSecret":"s","registrationExpiresAt":"2099-01-01T00:00:00Z"}}"#
            ),
        ),
    ]
    .into_iter()
    .fold(scenario, |scenario, (login, content)| {
        scenario.with_home_file(login_path(login), content.leak())
    });

    let mut sandbox = Sandbox::create(&scenario);
    let status = sandbox.run_cli(&["status", "--json"]);
    let ready = sandbox.run_cli(&["status", "--ready", "--json"]);
    let rows = |text: &str, at: &str| -> Vec<Value> {
        let document: Value = serde_json::from_str(text).unwrap();
        document.pointer(at).unwrap().as_array().unwrap().clone()
    };
    let (status_rows, ready_rows) = (rows(&status.stdout, ""), rows(&ready.stdout, "/sources"));
    let mut runs = vec![status, ready];
    let mut wrong = vec![];
    for Setup { name, lack, .. } in SETUPS {
        let find = |rows: &[Value]| {
            rows.iter()
                .find(|row| row["name"] == *name)
                .unwrap()
                .clone()
        };
        let (status, ready) = (find(&status_rows), find(&ready_rows));
        // A login that is renewed is written back: `exec` comes last.
        let login = sandbox.run_cli(&["login", name]);
        let plan = ["api", &format!("to-{name}"), "/", "--dry-run", "--json"];
        let plan = sandbox.run_cli(&plan);
        let exec = sandbox.run_cli(&["exec", name, "--", "/usr/bin/true"]);

        let (state, exit) = match lack {
            Lack::Nothing => ("ready", 0),
            _ => ("needs_human", 3),
        };
        let reason = ready["reason"].as_str().unwrap();
        let command = ready["next_actions"][0].as_str();
        let mut check = |what: &str, holds: bool| {
            if !holds {
                wrong.push(format!(
                    "{name}: {what}\n  status {status}\n  ready {ready}\n  login {:?} {}\n  plan {:?} {}\n  exec {:?} {}",
                    login.exit_code, login.stderr, plan.exit_code, plan.stderr, exec.exit_code, exec.stderr
                ));
            }
        };
        check("status", status["needs_human"] == (exit == 3));
        check("--ready", ready["state"] == state);
        check("exec", exec.exit_code == Some(exit));
        // Neither knows whether an instance has keys.
        let known = Some(if *lack == Lack::Keys { 0 } else { exit });
        check("login", login.exit_code == known);
        check("api --dry-run", plan.exit_code == known);
        let told = |run: &Run, hint: &str| {
            run.stderr.contains(&format!(
                "error[AWS_CREDENTIALS_MISSING]: {reason}\nhint: {hint}"
            ))
        };
        let plan_told = |hint: &str| {
            let document: Value = serde_json::from_str(&plan.stderr).unwrap_or_default();
            let error = &document["error"];
            let begins = |text: &str| text.starts_with(hint);
            error["message"] == reason && error["hint"].as_str().is_some_and(begins)
        };
        match lack {
            Lack::Nothing => {}
            Lack::Keys => check(
                "command",
                command
                    == Some(&format!(
                        "aws configure --profile {}",
                        name.trim_start_matches("to-")
                    )),
            ),
            Lack::Login(profile) => {
                let login_command = format!("aws sso login --profile {profile}");
                check("command", command == Some(&login_command));
                let hint = format!("run `{login_command}`");
                check("the same reason", told(&login, &hint) && told(&exec, &hint));
                check("the plan's reason", plan_told(&hint));
            }
            Lack::Setting(part) => {
                check("no command", command.is_none() && reason.contains(part));
                let hint = "correct ";
                check("the same reason", told(&login, hint) && told(&exec, hint));
                check("the plan's reason", plan_told(hint));
            }
        }
        runs.extend([login, plan, exec]);
    }
    let mut v = sandbox.finish(scenario.id, scenario.feature, runs, Vec::new());
    v.check("the commands agree", wrong.is_empty(), wrong.join("\n"));
    v.finish();
}
