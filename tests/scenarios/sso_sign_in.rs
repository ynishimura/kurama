//! Runtime verification scenarios of a sign-in to IAM Identity Center, where a
//! run lacks it and with `kurama login`, driven on a pseudo terminal. The
//! cases of a run nobody can sign in for are under `tests/cases/assume-role/`.

use std::collections::BTreeSet;

use crate::support::identity_center::{
    AWS_CONFIG, CORP_LOGIN, DEVICE_CODE, ENDED_LOGIN, LEGACY_LOGIN, SSO_TOKEN, SSO_USER_CODE,
    WAITING_LOGIN, expect_logins_written, in_home, paths, sso_scenario,
};
use crate::support::tui::{self, Key};
use crate::support::{AwsSecrets, RESULT_ACCESS_KEY, Scenario, pkce_challenge_of, query_of, run};

/// Wide enough for a hint.
const UNWRAPPED: tui::Size = tui::Size {
    cols: 240,
    rows: 40,
};
const REGISTER: &str = "/client/register";
const DEVICE: &str = "/device_authorization";
const TOKEN: &str = "/token";
const ECHO_KEY: [&str; 4] = ["--", "sh", "-c", "echo key=$AWS_ACCESS_KEY_ID"];

#[test]
fn assume_role_sso_signs_in_and_goes_on() {
    // The keys of `dev` come from `corp`, which has no login: the browser
    // opens once, and the command runs with the role. The runs after it have
    // no terminal, and the AWS SDK reads the login that was written.
    let mut t = tui::launch_command(
        sso_scenario("assume_role_sso_signs_in_and_goes_on"),
        UNWRAPPED,
        &[&["exec", "dev"][..], &ECHO_KEY].concat(),
    );
    t.wait_for("Opening the browser to sign in to IAM Identity Center for profile corp")
        .wait_for(&format!("key={RESULT_ACCESS_KEY}"))
        .expect_restored_terminal();
    let exec = [&["exec", "corp"][..], &ECHO_KEY].concat();
    let mut v = t.exit_then_run(&[&exec]);
    v.expect_exit_code(0)
        .expect_run_sts_actions(0, &["AssumeRole"])
        .expect_stdout_contains(&format!("key={RESULT_ACCESS_KEY}"))
        .expect_open_calls(&[])
        .expect_oauth_paths(&[]);
    let first = v.observed.runs[0].clone();
    v.check(
        "one sign-in is registered and its code redeemed",
        paths(&first) == [REGISTER, TOKEN],
        format!("{:?}", first.oauth_calls),
    );
    let asked = &first.oauth_calls[0].params;
    let expected = [
        ("client_type", "public"),
        ("grant_types", "authorization_code refresh_token"),
        ("issuer_url", "https://corp.awsapps.com/start"),
        ("redirect_uris", "http://127.0.0.1/oauth/callback"),
        ("scopes", "sso:account:access"),
    ];
    v.check(
        "the registration is one IAM Identity Center takes",
        expected
            .iter()
            .all(|(name, value)| asked.get(*name).map(String::as_str) == Some(*value)),
        format!("{asked:?}"),
    );
    let parts = [
        "https://oidc.eu-west-1.amazonaws.com/authorize?",
        "scopes=sso%3Aaccount%3Aaccess",
        "code_challenge_method=S256",
        "%2Foauth%2Fcallback",
    ];
    v.check(
        "the browser opens the page of the region once",
        first.open_calls.len() == 1 && parts.iter().all(|part| first.open_calls[0].contains(part)),
        format!("{:?}", first.open_calls),
    );
    // IAM Identity Center refuses a code that comes with anything else.
    let page = query_of(&first.open_calls[0]);
    let redeemed = &first.oauth_calls[1].params;
    let verifier = redeemed.get("code_verifier").map_or("", String::as_str);
    v.check(
        "the code is redeemed with the verifier, the client and the redirect of that page",
        page.get("code_challenge") == Some(&pkce_challenge_of(verifier))
            && ["client_id", "redirect_uri"]
                .iter()
                .all(|name| page.get(*name) == redeemed.get(*name)),
        format!("page {page:?} redeemed {redeemed:?}"),
    );
    expect_logins_written(&mut v, &[CORP_LOGIN]);
    v.finish();
}

#[test]
fn assume_role_sso_a_sign_in_shares_no_random_value() {
    // The state is in the page and the browser's history: a verifier that can
    // be told from it, or from another sign-in, protects nothing.
    let mut t = tui::launch_shell(
        sso_scenario("assume_role_sso_a_sign_in_shares_no_random_value"),
        UNWRAPPED,
        "\"$KURAMA\" login corp && \"$KURAMA\" login corp --force && echo TWICE",
    );
    t.wait_for("TWICE");
    let mut v = t.exit();
    v.expect_exit_code(0)
        .expect_oauth_paths(&[REGISTER, TOKEN, REGISTER, TOKEN]);
    let run = v.observed.runs[0].clone();
    let states = run
        .open_calls
        .iter()
        .map(|page| query_of(page)["state"].clone());
    let tokens = run.oauth_calls.iter().filter(|call| call.path == TOKEN);
    let verifiers = tokens.map(|call| call.params["code_verifier"].clone());
    let values: BTreeSet<String> = states.chain(verifiers).collect();
    v.check(
        "two states and two verifiers are four values",
        values.len() == 4 && values.iter().all(|value| value.len() == 43),
        format!("{values:?}"),
    );
    expect_logins_written(&mut v, &[CORP_LOGIN]);
    v.finish();
}

#[test]
fn assume_role_sso_renews_a_login_that_it_wrote() {
    // The next morning: the login names the client that signed in, and only
    // that client gets another token.
    let mut t = tui::launch_command(
        sso_scenario("assume_role_sso_renews_a_login_that_it_wrote"),
        UNWRAPPED,
        &["login", "corp"],
    );
    t.wait_for("is valid until").wait_for_exit();
    let written = std::fs::read_to_string(t.home_path(in_home(CORP_LOGIN))).unwrap();
    let mut login: serde_json::Value = serde_json::from_str(&written).unwrap();
    login["expiresAt"] = "2020-01-01T00:00:00Z".into();
    t.write_home_file(in_home(CORP_LOGIN), login.to_string());
    let mut v = t.exit_then_run(&[&["exec", "corp", "--", "true"]]);
    v.expect_exit_code(0)
        .expect_oauth_paths(&[TOKEN])
        .expect_oauth_params(0, &[("grant_type", "refresh_token")])
        .expect_open_calls(&[]);
    expect_logins_written(&mut v, &[CORP_LOGIN]);
    v.finish();
}

#[test]
fn assume_role_sso_a_login_that_is_not_renewed_is_replaced() {
    // What every morning brings.
    let mut t = tui::launch_command(
        sso_scenario("assume_role_sso_a_login_that_is_not_renewed_is_replaced")
            .with_home_file(in_home(CORP_LOGIN), ENDED_LOGIN),
        UNWRAPPED,
        &[&["exec", "corp"][..], &ECHO_KEY].concat(),
    );
    t.wait_for(&format!("key={RESULT_ACCESS_KEY}"));
    let mut v = t.exit();
    v.expect_exit_code(0)
        .expect_oauth_paths(&[TOKEN, REGISTER, TOKEN])
        .expect_oauth_params(0, &[("grant_type", "refresh_token")]);
    expect_logins_written(&mut v, &[CORP_LOGIN]);
    v.finish();
}

#[test]
fn assume_role_sso_login_signs_in_without_a_browser_here() {
    // `--no-browser` opens none and shows a code for the page of another
    // machine. A valid login is kept. `--force` replaces it. The legacy form
    // has no login that is renewed, so it gets the code of a device too, whose
    // page opens here.
    let mut t = tui::launch_shell(
        sso_scenario("assume_role_sso_login_signs_in_without_a_browser_here"),
        UNWRAPPED,
        "\"$KURAMA\" login dev --no-browser && echo FIRST && \"$KURAMA\" login corp && \
         echo SECOND && \"$KURAMA\" login corp --force && echo THIRD && \
         \"$KURAMA\" login legacy && echo FOURTH",
    );
    t.wait_for(&format!(
        "Open https://device.sso.example/ and enter the code {SSO_USER_CODE}"
    ))
    .wait_for("FIRST")
    .wait_for("SECOND")
    .wait_for("is valid until")
    .wait_for("THIRD")
    .wait_for(&format!("shows the code {SSO_USER_CODE}"))
    .wait_for("FOURTH");
    let mut v = t.exit();
    v.expect_exit_code(0)
        .expect_oauth_paths(&[
            REGISTER, DEVICE, TOKEN, TOKEN, // dev
            REGISTER, TOKEN, // corp --force
            REGISTER, DEVICE, TOKEN, // legacy
        ])
        .expect_open_calls_containing(&[
            &["https://oidc.eu-west-1.amazonaws.com/authorize?"],
            &["https://device.sso.example/?user_code="],
        ]);
    expect_logins_written(&mut v, &[LEGACY_LOGIN, CORP_LOGIN]);
    v.finish();
}

#[test]
// The person agrees to the role, whom only a `test-fakes` build plays.
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn assume_role_sso_an_agents_run_does_not_sign_in() {
    // Nobody can answer for the first two, and the last two are an agent's on
    // a terminal: each ends at once and names what a person runs. The terminal
    // may be a person's after all, which an agent's command opened: there the
    // hint names the variable to unset.
    for (script, mark) in [
        ("\"$KURAMA\" env corp < /dev/null", None),
        ("\"$KURAMA\" login corp < /dev/null", None),
        (
            "KURAMA_AGENT=1 \"$KURAMA\" env corp",
            Some("; KURAMA_AGENT is set, which makes this an agent's run"),
        ),
        (
            "CLAUDE_CODE_CHILD_SESSION=1 \"$KURAMA\" login corp",
            Some("; CLAUDE_CODE_CHILD_SESSION is set, which makes this an agent's run"),
        ),
    ] {
        let mut t = tui::launch_shell(
            sso_scenario("assume_role_sso_an_agents_run_does_not_sign_in").with_person("yes"),
            UNWRAPPED,
            script,
        );
        t.wait_for(
            "error[AWS_CREDENTIALS_MISSING]: profile corp is not logged in to IAM Identity Center",
        )
        .wait_for("hint: run `kurama login corp` in a terminal")
        .expect_no_text("Opening the browser");
        match mark {
            Some(mark) => t.wait_for(mark),
            None => t.expect_no_text("which makes this an agent's run"),
        };
        let mut v = t.exit();
        v.expect_exit_code(3)
            .expect_oauth_paths(&[])
            .expect_open_calls(&[]);
        expect_logins_written(&mut v, &[]);
        v.finish();
    }
    // After a no, the way around the question is not what an agent reads.
    let mut t = tui::launch_shell(
        sso_scenario("assume_role_sso_an_agents_run_does_not_sign_in").with_person("no"),
        UNWRAPPED,
        "KURAMA_AGENT=1 \"$KURAMA\" env corp",
    );
    t.wait_for("did not agree")
        .wait_for("hint: do not run it again")
        .wait_for("go on without it")
        .expect_no_text("which makes this an agent's run");
    let mut v = t.exit();
    v.expect_exit_code(3)
        .expect_oauth_paths(&[])
        .expect_open_calls(&[]);
    v.finish();
}

#[test]
fn assume_role_sso_a_sign_in_that_ends_early_says_what_to_do() {
    // No browser opens, and a person stops the wait for the code.
    let mut t = tui::launch_command(
        sso_scenario("assume_role_sso_a_sign_in_that_ends_early_says_what_to_do")
            .with_env("KURAMA_FAKE_OPEN_EXIT", "1"),
        UNWRAPPED,
        &["env", "corp"],
    );
    t.wait_for("error[AWS_CREDENTIALS_MISSING]: the browser did not open")
        .wait_for("hint: run `kurama login corp --no-browser` in a terminal");
    let mut v = t.exit();
    v.expect_exit_code(3).expect_oauth_paths(&[REGISTER]);
    expect_logins_written(&mut v, &[]);
    v.finish();

    // A page that kurama did not open sends a code.
    let mut t = tui::launch_command(
        sso_scenario("assume_role_sso_a_sign_in_that_ends_early_says_what_to_do")
            .with_env("KURAMA_FAKE_OPEN_STATE", "of-another-page"),
        UNWRAPPED,
        &["env", "corp"],
    );
    t.wait_for(
        "error[AWS_CREDENTIALS_MISSING]: the browser did not sign in to IAM Identity Center",
    );
    let mut v = t.exit();
    v.expect_exit_code(3).expect_oauth_paths(&[REGISTER]);
    expect_logins_written(&mut v, &[]);
    v.finish();

    // The person refuses it on the page. Not even the full log of the AWS SDK
    // shows the code kurama polls with.
    let mut t = tui::launch_command(
        sso_scenario("assume_role_sso_a_sign_in_that_ends_early_says_what_to_do")
            .with_env("RUST_LOG", "aws=trace"),
        UNWRAPPED,
        &["login", "refused", "--no-browser"],
    );
    t.wait_for("hint: run `kurama login refused --no-browser` in a terminal")
        .expect_text(
            "error[AWS_CREDENTIALS_MISSING]: the sign-in to IAM Identity Center was refused",
        );
    let log = String::from_utf8_lossy(&t.raw_output()).into_owned();
    let mut v = t.exit();
    v.expect_exit_code(3)
        .expect_oauth_paths(&[REGISTER, DEVICE, TOKEN]);
    v.check(
        "the AWS SDK logs its steps and not the code of the device",
        log.contains("DEBUG") && !log.contains(DEVICE_CODE),
        format!("{} bytes", log.len()),
    );
    expect_logins_written(&mut v, &[]);
    v.finish();

    let mut t = tui::launch_command(
        sso_scenario("assume_role_sso_a_sign_in_that_ends_early_says_what_to_do"),
        UNWRAPPED,
        &["login", "corp", "--no-browser"],
    );
    t.wait_for(SSO_USER_CODE)
        .key(Key::Ctrl('c'))
        .wait_for_exit()
        .expect_no_text("error[")
        .expect_restored_terminal();
    let mut v = t.exit();
    v.expect_exit_code(130);
    expect_logins_written(&mut v, &[]);
    v.finish();
}

#[test]
// The person agrees to the role, whom only a `test-fakes` build plays.
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn assume_role_sso_a_run_does_not_wait_for_anothers_sign_in() {
    // A person has a page open and leaves it. A run nobody can sign in for
    // ends at once, though the login is one it may try to renew.
    let mut t = tui::launch_shell(
        sso_scenario("assume_role_sso_a_run_does_not_wait_for_anothers_sign_in")
            .with_person("yes")
            .with_home_file(in_home(WAITING_LOGIN), ENDED_LOGIN),
        UNWRAPPED,
        "\"$KURAMA\" login waiting --no-browser < /dev/tty & read go; \
         KURAMA_AGENT=1 \"$KURAMA\" env waiting; code=$?; kill $!; exit $code",
    );
    t.wait_for(SSO_USER_CODE)
        .key(Key::Enter)
        .wait_for(
            "error[AWS_CREDENTIALS_MISSING]: the IAM Identity Center login of profile waiting",
        )
        .expect_no_text("Waiting for the run of kurama");
    let mut v = t.exit();
    v.expect_exit_code(3).expect_open_calls(&[]);
    expect_logins_written(&mut v, &[]);
    v.finish();
}

#[test]
// The federation endpoint and the parameter store are fakes only there.
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn assume_role_sso_no_browser_holds_for_a_sign_in_on_the_way() {
    // The console, and an OAuth source whose client secret is in AWS, need the
    // login of `corp` first. The person said that no browser is here.
    let ended = in_home(CORP_LOGIN);
    for script in [
        "\"$KURAMA\" console corp --no-browser > /dev/null && echo DONE",
        "\"$KURAMA\" login svc --no-browser && echo DONE",
    ] {
        let scenario = sso_scenario("assume_role_sso_no_browser_holds_for_a_sign_in_on_the_way")
            .with_home_file(ended, ENDED_LOGIN)
            .with_token_store()
            .aws_secrets(AwsSecrets::FromId)
            .with_config(
                r#"
[auth.svc]
kind = "oauth"
grant_type = "client_credentials"
token_url = "{server}/oauth/token"
client_id = "svc-client"
client_secret = "aws-ssm://corp/kurama/client-secret"
scopes = ["read"]
"#,
            );
        let mut t = tui::launch_shell(scenario, UNWRAPPED, script);
        t.wait_for(&format!("enter the code {SSO_USER_CODE}"))
            .wait_for("DONE");
        let mut v = t.exit();
        v.expect_exit_code(0).expect_open_calls(&[]);
        v.finish();
    }
}

#[test]
fn assume_role_sso_parallel_runs_renew_a_login_once() {
    let ended = ENDED_LOGIN.replace("ended-session", "going-on");
    let id = "assume_role_sso_parallel_runs_renew_a_login_once";
    let mut v = run(Scenario::new(id, "assume-role", &["status", "corp"])
        .with_aws_config(AWS_CONFIG)
        .with_home_file(in_home(CORP_LOGIN), ended.leak())
        .with_parallel_runs(10, &["login", "corp"]));
    v.expect_exit_code(0).expect_oauth_paths(&[TOKEN]);
    expect_logins_written(&mut v, &[CORP_LOGIN]);
    v.finish();
}

#[test]
// The federation endpoint is the fake only in a `test-fakes` build.
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn tui_console_of_an_sso_profile_opens_in_its_region() {
    // The console opens in the region of the profile, not in the one of its
    // Identity Center. `other` names a permission set the person who signed in
    // does not have.
    let other = "\n[profile other]\nsso_session = corp\nsso_account_id = 111122223333\n\
                 sso_role_name = Admin\n";
    let login = format!(r#"{{"accessToken":"{SSO_TOKEN}","expiresAt":"2099-01-01T00:00:00Z"}}"#);
    let mut t = tui::launch(
        sso_scenario("tui_console_of_an_sso_profile_opens_in_its_region")
            .for_feature("console-federation")
            .with_aws_config(format!("{AWS_CONFIG}{other}").leak())
            .with_home_file(in_home(CORP_LOGIN), login.leak()),
        tui::SMALL,
    );
    t.wait_for("What you can use (7)")
        .expect_row_with(&["▸", "aws", "corp"])
        .key(Key::Char('o'))
        .wait_for("Opened console for corp")
        .key(Key::Char('/'))
        .type_text("aws other")
        .key(Key::Enter)
        .expect_row_with(&["▸", "aws", "other"])
        .key(Key::Char('o'))
        .wait_for("STS_ACCESS_DENIED")
        .expect_no_text("trust policy")
        .snapshot("refused")
        .key(Key::Enter)
        .wait_for("o console");
    let mut v = t.quit();
    v.expect_exit_code(0)
        .expect_sso_role_calls(&["111122223333/Reader", "111122223333/Admin"])
        .expect_federation_calls(&[("getSigninToken", RESULT_ACCESS_KEY)])
        .expect_open_calls_containing(&[&[
            "Action=login",
            "Destination=https%3A%2F%2Fap-northeast-1.console.aws.amazon.com%2Fconsole%2Fhome%3Fregion%3Dap-northeast-1&",
        ]]);
    v.finish();
}
