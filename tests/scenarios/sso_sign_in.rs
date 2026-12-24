//! Runtime verification scenarios of a sign-in to IAM Identity Center, where a
//! run lacks it and with `kurama login`, driven on a pseudo terminal. The
//! cases of a run nobody can sign in for are under `tests/cases/assume-role/`.

use crate::support::identity_center::{SSO_ENDED_REFRESH_TOKEN, SSO_USER_CODE};
use crate::support::tui::{self, Key};
use crate::support::{RESULT_ACCESS_KEY, Run, Scenario, Verification};

/// Wide enough for a hint.
const UNWRAPPED: tui::Size = tui::Size {
    cols: 240,
    rows: 40,
};
/// `corp` signs in, `dev` is a role its keys assume, and `legacy` names its
/// start URL itself.
const AWS_CONFIG: &str = "\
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
";
/// The names the AWS tools give the logins of `corp` and `legacy`.
const CORP_LOGIN: &str = "home/.aws/sso/cache/ee0bfd2552fbd840c02cc48b6e823320543c450f.json";
const LEGACY_LOGIN: &str = "home/.aws/sso/cache/79e435d7a515078e81c9dffc35f38d5687ebd3a7.json";
const REGISTER: &str = "/client/register";
const DEVICE: &str = "/device_authorization";
const TOKEN: &str = "/token";
const ECHO_KEY: [&str; 4] = ["--", "sh", "-c", "echo key=$AWS_ACCESS_KEY_ID"];

fn scenario(id: &'static str) -> Scenario {
    Scenario::tui(id)
        .for_feature("assume-role")
        .with_aws_config(AWS_CONFIG)
        .with_fake_browser()
}

fn paths(run: &Run) -> Vec<&str> {
    run.oauth_calls
        .iter()
        .map(|call| call.path.as_str())
        .collect()
}

fn expect_logins_written(v: &mut Verification, logins: &[&str]) {
    let written: Vec<_> = v.observed.files_written.clone();
    let written: Vec<_> = written
        .iter()
        .map(String::as_str)
        .filter(|path| !path.ends_with(".lock"))
        .collect();
    v.check(
        &format!("the logins written are exactly {logins:?}"),
        written == logins,
        format!("{written:?}"),
    );
}

#[test]
fn assume_role_sso_signs_in_and_goes_on() {
    // The keys of `dev` come from `corp`, which has no login: the browser
    // opens once, and the command runs with the role. The runs after it have
    // no terminal, and the AWS SDK reads the login that was written.
    let mut t = tui::launch_command(
        scenario("assume_role_sso_signs_in_and_goes_on"),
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
    expect_logins_written(&mut v, &[CORP_LOGIN]);
    v.finish();
}

#[test]
fn assume_role_sso_a_login_that_is_not_renewed_is_replaced() {
    // By its file the login is one the AWS tools renew, but the session behind
    // it is over: what every morning brings.
    let ended = format!(
        r#"{{"accessToken":"old","expiresAt":"2020-01-01T00:00:00Z","refreshToken":"{SSO_ENDED_REFRESH_TOKEN}","clientId":"i","clientSecret":"s","registrationExpiresAt":"2099-01-01T00:00:00Z"}}"#
    );
    let mut t = tui::launch_command(
        scenario("assume_role_sso_a_login_that_is_not_renewed_is_replaced")
            .with_home_file(CORP_LOGIN.trim_start_matches("home/"), ended.leak()),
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
        scenario("assume_role_sso_login_signs_in_without_a_browser_here"),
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
fn assume_role_sso_an_agents_run_does_not_sign_in() {
    // Nobody can answer for the first two, and the last two are an agent's on
    // a terminal: each ends at once and names what a person runs.
    for script in [
        "\"$KURAMA\" env corp < /dev/null",
        "\"$KURAMA\" login corp < /dev/null",
        "KURAMA_AGENT=1 \"$KURAMA\" env corp",
        "KURAMA_AGENT=1 \"$KURAMA\" login corp",
    ] {
        let mut t = tui::launch_shell(
            scenario("assume_role_sso_an_agents_run_does_not_sign_in"),
            UNWRAPPED,
            script,
        );
        t.wait_for(
            "error[AWS_CREDENTIALS_MISSING]: profile corp is not logged in to IAM Identity Center",
        )
        .wait_for("hint: run `kurama login corp` in a terminal")
        .expect_no_text("Opening the browser");
        let mut v = t.exit();
        v.expect_exit_code(3)
            .expect_oauth_paths(&[])
            .expect_open_calls(&[]);
        expect_logins_written(&mut v, &[]);
        v.finish();
    }
}

#[test]
fn assume_role_sso_a_sign_in_that_ends_early_says_what_to_do() {
    // No browser opens, and a person stops the wait for the code.
    let mut t = tui::launch_command(
        scenario("assume_role_sso_a_sign_in_that_ends_early_says_what_to_do")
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

    let mut t = tui::launch_command(
        scenario("assume_role_sso_a_sign_in_that_ends_early_says_what_to_do"),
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
