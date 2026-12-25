//! Runtime verification scenario of what `kurama status` says of a profile and what a run with it does. The single states are cases under `tests/cases/status/`.

use crate::support::identity_center::SSO_TOKEN;
use crate::support::{OP_ACCESS_KEY, OnePassword, RESULT_ACCESS_KEY, Run, Sandbox, Scenario};
use serde_json::Value;
use sha1::{Digest, Sha1};

/// The settings of a profile, and why a run gets no credentials with them.
struct Setup {
    /// As its header in ~/.aws/config writes it.
    name: &'static str,
    settings: &'static str,
    /// What ~/.aws/credentials says of it.
    credentials: &'static str,
    lack: Lack,
}

#[derive(Clone, Copy, PartialEq)]
enum Lack {
    /// The access key id that signs each request to STS, with the external id
    /// it sends, `none` where a token stands in for it, and last the one the
    /// command gets.
    Nothing(&'static [&'static str]),
    /// The AWS files have no keys. An instance may still give its role, which
    /// only the SDK finds out.
    Keys,
    /// A login, of the profile named here.
    Login(&'static str),
    /// What a person has to change; a part of the reason.
    Setting(&'static str),
}

const SETUPS: &[Setup] = &[
    setup("user", KEYS, Lack::Nothing(&["AKIAUSER"])),
    setup("bare", "output = json", Lack::Keys),
    setup("half", "aws_access_key_id = AKIAHALF", Lack::Keys),
    setup(
        "role",
        "role_arn = {role}\nsource_profile = user",
        Lack::Nothing(&["AKIAUSER", RESULT_ACCESS_KEY]),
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
    // Its own keys sign for its role, which is assumed once.
    split(
        "itself",
        "role_arn = {role}\nsource_profile = itself",
        "aws_access_key_id = AKIAITSELF\naws_secret_access_key = b",
        Lack::Nothing(&["AKIAITSELF", RESULT_ACCESS_KEY]),
    ),
    setup(
        "itself-bare",
        "role_arn = {role}\nsource_profile = itself-bare",
        Lack::Keys,
    ),
    setup(
        "to-itself",
        "role_arn = {role}\nsource_profile = itself",
        Lack::Nothing(&["AKIAITSELF", RESULT_ACCESS_KEY]),
    ),
    setup(
        "itself-process",
        "role_arn = {role}\nsource_profile = itself-process\ncredential_process = /bin/echo",
        Lack::Setting("its own source_profile"),
    ),
    setup(
        "sso-role",
        "role_arn = {role}\nsso_session = valid\n{sso}",
        Lack::Setting("the role of sso-role"),
    ),
    // A source of its own.
    setup("token", TOKEN, Lack::Nothing(&["none", RESULT_ACCESS_KEY])),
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
    setup(
        "both",
        "role_arn = {role}\nsource_profile = user\ncredential_source = Ec2InstanceMetadata",
        Lack::Setting("exactly one"),
    ),
    // Its source is in ~/.aws/credentials.
    split(
        "split",
        "role_arn = {role}",
        "credential_source = Environment",
        Lack::Setting("the environment"),
    ),
    split(
        "split-source",
        "role_arn = {role}\nsource_profile = default",
        "source_profile = user",
        Lack::Nothing(&["AKIAUSER", RESULT_ACCESS_KEY]),
    ),
    // The AWS SDK drops the section: an instance would give its own keys.
    setup("\"web\"", TOKEN, Lack::Setting("[profile web]")),
    // Of this one the SDK has the keys, but not that it is a role.
    split(
        "\"web-user\"",
        TOKEN,
        KEYS,
        Lack::Setting("[profile web-user]"),
    ),
    split(
        "\"quoted-user\"",
        "output = json",
        KEYS,
        Lack::Nothing(&["AKIAUSER"]),
    ),
    // The AWS SDK assumes a role ~/.aws/credentials names, once and with all it
    // says.
    split(
        "x",
        "",
        "role_arn = {role}\nsource_profile = user\nexternal_id = /ours",
        Lack::Nothing(&["AKIAUSER/ours", RESULT_ACCESS_KEY]),
    ),
    split(
        "x-region",
        "output = json",
        "role_arn = {role}\nsource_profile = user\nexternal_id = /ours",
        Lack::Nothing(&["AKIAUSER/ours", RESULT_ACCESS_KEY]),
    ),
    split(
        "x-itself",
        "",
        "region = us-east-1\nrole_arn = {role}\nsource_profile = x-itself\naws_access_key_id = AKIAITSELF\naws_secret_access_key = b",
        Lack::Nothing(&["AKIAITSELF", RESULT_ACCESS_KEY]),
    ),
    split(
        "x-session",
        "",
        "aws_access_key_id = ASIASESSION\naws_secret_access_key = b\naws_session_token = t\nmfa_serial = m",
        Lack::Nothing(&["ASIASESSION"]),
    ),
    split(
        "x-alone",
        "",
        "role_arn = {role}\naws_access_key_id = AKIAALONE\naws_secret_access_key = b",
        Lack::Setting("the role of x-alone"),
    ),
    setup(
        "to-x",
        "role_arn = {role}\nsource_profile = x",
        Lack::Nothing(&["AKIAUSER/ours", RESULT_ACCESS_KEY, RESULT_ACCESS_KEY]),
    ),
    // Its keys are enough for a role that names it.
    split(
        "\"quoted-role\"",
        "role_arn = {role}\nsource_profile = user",
        "aws_access_key_id = AKIAQUOTED\naws_secret_access_key = b",
        Lack::Nothing(&["AKIAUSER", RESULT_ACCESS_KEY]),
    ),
    setup(
        "to-quoted-role",
        "role_arn = {role}\nsource_profile = quoted-role",
        Lack::Nothing(&["AKIAQUOTED", RESULT_ACCESS_KEY]),
    ),
    setup(
        "to-web-user",
        "role_arn = {role}\nsource_profile = web-user",
        Lack::Setting("[profile web-user]"),
    ),
    setup(
        "\"instance\"",
        "role_arn = {role}\ncredential_source = Ec2InstanceMetadata",
        Lack::Setting("[profile instance]"),
    ),
    setup(
        "my sso",
        "sso_session = valid\n{sso}",
        Lack::Setting("[profile my sso]"),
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
    setup(
        "sso",
        "sso_session = valid\n{sso}",
        Lack::Nothing(&[RESULT_ACCESS_KEY]),
    ),
    setup(
        "legacy",
        "sso_start_url = https://valid\nsso_region = eu-west-1\n{sso}",
        Lack::Nothing(&[RESULT_ACCESS_KEY]),
    ),
    setup(
        "to-sso",
        "role_arn = {role}\nsource_profile = sso",
        Lack::Nothing(&[RESULT_ACCESS_KEY, RESULT_ACCESS_KEY]),
    ),
    setup(
        "renewed",
        "sso_session = renewed\n{sso}",
        Lack::Nothing(&[RESULT_ACCESS_KEY]),
    ),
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

/// The same with a 1Password item, which signs for what names no other source.
const WITH_AN_ITEM: &[Setup] = &[
    setup("user", KEYS, Lack::Nothing(&[OP_ACCESS_KEY])),
    setup(
        "role",
        "role_arn = {role}\nsource_profile = user",
        Lack::Nothing(&[OP_ACCESS_KEY, RESULT_ACCESS_KEY]),
    ),
    split(
        "itself",
        "role_arn = {role}\nsource_profile = itself",
        KEYS,
        Lack::Nothing(&[OP_ACCESS_KEY, RESULT_ACCESS_KEY]),
    ),
    setup(
        "\"quoted\"",
        "role_arn = {role}",
        Lack::Nothing(&[OP_ACCESS_KEY, RESULT_ACCESS_KEY]),
    ),
    setup("token", TOKEN, Lack::Nothing(&["none", RESULT_ACCESS_KEY])),
    split(
        "split-source",
        "role_arn = {role}",
        "source_profile = token",
        Lack::Nothing(&["none", RESULT_ACCESS_KEY, RESULT_ACCESS_KEY]),
    ),
    split(
        "k-role",
        "",
        "role_arn = {role}\nsource_profile = user\nexternal_id = /ours",
        Lack::Nothing(&["AKIAUSER/ours", RESULT_ACCESS_KEY]),
    ),
    setup(
        "to-k-role",
        "role_arn = {role}\nsource_profile = k-role",
        Lack::Nothing(&["AKIAUSER/ours", RESULT_ACCESS_KEY, RESULT_ACCESS_KEY]),
    ),
    // What only ~/.aws/credentials says of a profile counts too.
    split("k", "", SSO, Lack::Nothing(&[RESULT_ACCESS_KEY])),
    setup(
        "to-k",
        "role_arn = {role}\nsource_profile = k",
        Lack::Nothing(&[RESULT_ACCESS_KEY, RESULT_ACCESS_KEY]),
    ),
    split(
        "k-token",
        "",
        TOKEN,
        Lack::Nothing(&["none", RESULT_ACCESS_KEY]),
    ),
    setup(
        "to-k-token",
        "role_arn = {role}\nsource_profile = k-token",
        Lack::Nothing(&["none", RESULT_ACCESS_KEY, RESULT_ACCESS_KEY]),
    ),
    split(
        "c",
        "output = json",
        SSO,
        Lack::Nothing(&[RESULT_ACCESS_KEY]),
    ),
    split(
        "c-token",
        "output = json",
        TOKEN,
        Lack::Nothing(&["none", RESULT_ACCESS_KEY]),
    ),
    split(
        "c-role",
        "output = json",
        "role_arn = {role}\nsource_profile = k",
        Lack::Nothing(&[RESULT_ACCESS_KEY, RESULT_ACCESS_KEY]),
    ),
    split(
        "c-user",
        "output = json",
        "role_arn = {role}\nsource_profile = user",
        Lack::Nothing(&["AKIAUSER", RESULT_ACCESS_KEY]),
    ),
    // To the AWS SDK an indented line goes on with the setting above it.
    setup(
        "indented",
        "role_arn = {role}\n  web_identity_token_file = {home}/token",
        Lack::Setting("the role of indented"),
    ),
    setup("\"web\"", TOKEN, Lack::Setting("[profile web]")),
    setup(
        "my sso",
        "sso_session = valid\n{sso}",
        Lack::Setting("[profile my sso]"),
    ),
    setup(
        "to-my-sso",
        "role_arn = {role}\nsource_profile = my sso",
        Lack::Setting("[profile my sso]"),
    ),
];

/// The same in a file the AWS SDK refuses for one line: only the item signs.
const REFUSED: &[Setup] = &[
    setup(
        "role",
        "role_arn = {role}\nsource_profile = default",
        Lack::Nothing(&[OP_ACCESS_KEY, RESULT_ACCESS_KEY]),
    ),
    setup("\"web\"", TOKEN, Lack::Setting("could not parse")),
    setup(
        "my sso",
        "sso_session = valid\n{sso}",
        Lack::Setting("could not parse"),
    ),
    setup(
        "to-my-sso",
        "role_arn = {role}\nsource_profile = my sso",
        Lack::Setting("could not parse"),
    ),
];

const KEYS: &str = "aws_access_key_id = AKIAUSER\naws_secret_access_key = b";
const SSO: &str = "sso_session = valid\n{sso}";
const TOKEN: &str = "role_arn = {role}\nweb_identity_token_file = {home}/token";

const fn setup(name: &'static str, settings: &'static str, lack: Lack) -> Setup {
    split(name, settings, "", lack)
}

const fn split(
    name: &'static str,
    settings: &'static str,
    credentials: &'static str,
    lack: Lack,
) -> Setup {
    Setup {
        name,
        settings,
        credentials,
        lack,
    }
}

/// The profiles of one pair of AWS files.
struct Table {
    id: &'static str,
    onepassword: OnePassword,
    /// The end of ~/.aws/config.
    odd_lines: &'static str,
    setups: &'static [Setup],
}

impl Table {
    /// For each profile `status`, `status --ready`, `login`, `api --dry-run` and
    /// `exec` read the same decision: who is needed, why, and what they run.
    fn check(&self) {
        let mut apis = String::new();
        let mut credentials =
            String::from("[default]\naws_access_key_id = AKIADEFAULT\naws_secret_access_key = b\n");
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
        for (index, setup) in self.setups.iter().enumerate() {
            let name = setup.name;
            let filled = |settings: &str| {
                settings
                    .replace("{role}", "arn:aws:iam::123456789012:role/Dev")
                    .replace(
                        "{sso}",
                        "sso_account_id = 111122223333\nsso_role_name = Reader",
                    )
            };
            // Without settings only ~/.aws/credentials has it.
            if !setup.settings.is_empty() {
                let settings = filled(setup.settings);
                config += &format!("[profile {name}]\nregion = us-east-1\n{settings}\n");
            }
            let name = name.trim_matches('"');
            if !setup.credentials.is_empty() {
                credentials += &format!("[{name}]\n{}\n", filled(setup.credentials));
            }
            apis += &format!(
                "[api.p{index}]\nbase_url = \"https://example.com\"\naws_profile = \"{name}\"\n\
             service = \"execute-api\"\nregion = \"us-east-1\"\n"
            );
        }
        config += self.odd_lines;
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
        let scenario = Scenario::new(self.id, "status", &[])
            .onepassword(self.onepassword)
            // No person approves what the item is read for.
            .with_env("OP_SERVICE_ACCOUNT_TOKEN", "ops_fake")
            .with_aws_config(config.leak())
            .with_extra_config(&apis)
            .with_home_file("token", "a-web-token")
            .with_home_file(".aws/credentials", credentials.leak());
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
                r#"{{"accessToken":"an-old-token","expiresAt":"{ended}","refreshToken":"r","clientId":"fake-sso-client","clientSecret":"fake-sso-client-secret","registrationExpiresAt":"2099-01-01T00:00:00Z"}}"#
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
        for (index, Setup { name, lack, .. }) in self.setups.iter().enumerate() {
            let name = name.trim_matches('"');
            let find =
                |rows: &[Value]| rows.iter().find(|row| row["name"] == name).unwrap().clone();
            let (status, ready) = (find(&status_rows), find(&ready_rows));
            // A login that is renewed is written back: `exec` comes last.
            let login = sandbox.run_cli(&["login", name]);
            let plan = ["api", &format!("p{index}"), "/", "--dry-run", "--json"];
            let plan = sandbox.run_cli(&plan);
            let exec = sandbox.run_cli(&[
                "exec",
                name,
                "--",
                "/bin/sh",
                "-c",
                "echo $AWS_ACCESS_KEY_ID",
            ]);

            let (state, exit) = match lack {
                Lack::Nothing(_) => ("ready", 0),
                _ => ("needs_human", 3),
            };
            let reason = ready["reason"].as_str().unwrap();
            let command = ready["next_actions"][0].as_str();
            let mut check = |what: &str, holds: bool| {
                if !holds {
                    wrong.push(format!(
                    "{name}: {what}\n  status {status}\n  ready {ready}\n  login {:?} {}\n  plan {:?} {}\n  exec {:?} {:?} {}",
                    login.exit_code, login.stderr, plan.exit_code, plan.stderr, exec.exit_code, exec.sts_calls, exec.stderr
                ));
                }
            };
            check("status", status["needs_human"] == (exit == 3));
            check("--ready", ready["state"] == state);
            check("exec", exec.exit_code == Some(exit));
            let signers = exec
                .sts_calls
                .iter()
                .map(|call| {
                    let key = call.signing_access_key.as_deref().unwrap_or("none");
                    key.to_owned() + call.external_id.as_deref().unwrap_or("")
                })
                .chain(exec.stdout.lines().map(str::to_owned));
            let expected = match lack {
                Lack::Nothing(signers) => signers,
                _ => &[][..],
            };
            check("who signs", signers.eq(expected.iter().copied()));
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
                Lack::Nothing(_) => {}
                Lack::Keys => check(
                    "command",
                    command
                        == Some(&format!(
                            "aws configure --profile {}",
                            name.trim_start_matches("to-")
                        )),
                ),
                Lack::Login(profile) => {
                    let login_command = format!("kurama login {profile}");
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
}

#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn status_ready_login_and_the_run_agree_on_every_profile() {
    Table {
        id: "status_ready_login_and_the_run_agree_on_every_profile",
        onepassword: OnePassword::Disabled,
        odd_lines: "",
        setups: SETUPS,
    }
    .check();
}

#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn status_ready_login_and_the_run_agree_with_a_1password_item() {
    Table {
        id: "status_ready_login_and_the_run_agree_with_a_1password_item",
        onepassword: OnePassword::Enabled,
        odd_lines: "",
        setups: WITH_AN_ITEM,
    }
    .check();
}

#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn status_ready_login_and_the_run_agree_beside_a_colon() {
    Table {
        id: "status_ready_login_and_the_run_agree_beside_a_colon",
        onepassword: OnePassword::Enabled,
        odd_lines: "[profile odd]\nregion: us-east-1\n",
        setups: REFUSED,
    }
    .check();
}

#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn status_ready_login_and_the_run_agree_beside_an_indented_setting() {
    Table {
        id: "status_ready_login_and_the_run_agree_beside_an_indented_setting",
        onepassword: OnePassword::Enabled,
        odd_lines: "[profile odd]\n  region = us-east-1\n",
        setups: REFUSED,
    }
    .check();
}
