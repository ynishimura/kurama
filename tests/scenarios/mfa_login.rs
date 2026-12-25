//! Runtime verification scenarios of an MFA code a person types on the
//! terminal, driven on a pseudo terminal. `tests/scenarios/main.rs` holds the
//! naming rule and what each scenario writes. The cases without a terminal
//! are under `tests/cases/mfa-login/` and `tests/cases/onepassword-mfa/`.

use crate::support::tui::{self, Key};
use crate::support::{OnePassword, RESULT_ACCESS_KEY, SOURCE_ACCESS_KEY, Scenario, StsFake};

/// Wide enough for the hint, which names the configuration file.
const UNWRAPPED: tui::Size = tui::Size {
    cols: 400,
    rows: 40,
};
const QUESTION: &str = "MFA code for arn:aws:iam::123456789012:mfa/agent: ";
const REJECTED: &str = "AWS did not accept that code; each code works once.";

#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn mfa_code_is_asked_on_the_terminal() {
    // No [onepassword]: the person types the code. Five digits and a code AWS
    // rejects are asked for again; the accepted one arrives with spaces, in
    // one paste with the line that belongs to the command. The session it
    // caches serves the next run without a question.
    let mut t = tui::launch_command(
        Scenario::tui("mfa_code_is_asked_on_the_terminal")
            .for_feature("mfa-login")
            .with_session_cache()
            .with_env("RUST_LOG", "kurama=trace")
            .sts(StsFake::RejectsCode("604172")),
        tui::STANDARD,
        &[
            "exec",
            "ops-mfa",
            "--",
            "sh",
            "-c",
            "IFS= read -r line; echo \"read=[$line] key=$AWS_ACCESS_KEY_ID\"",
        ],
    );
    t.wait_for(QUESTION.trim_end())
        .type_text("12345")
        .key(Key::Enter)
        .wait_for(&format!("A code is six digits. {}", QUESTION.trim_end()))
        .type_text("604172")
        .key(Key::Enter)
        .wait_for(&format!("{REJECTED} {}", QUESTION.trim_end()))
        .wait_until("the question comes a third time", |screen| {
            screen.matches(QUESTION.trim_end()).count() == 3
        })
        .snapshot("asked-again")
        .type_text(" 839 205 \rfor the command\r")
        .wait_for(&format!("read=[for the command] key={RESULT_ACCESS_KEY}"))
        .expect_restored_terminal();
    let raw = String::from_utf8_lossy(&t.raw_output()).into_owned();
    let mut v = t.exit_then_run(&[&["env", "ops-mfa"]]);
    v.expect_run_sts_actions(0, &["GetSessionToken", "GetSessionToken", "AssumeRole"])
        .expect_run_sts_actions(1, &["AssumeRole"])
        .expect_op_calls(0)
        .expect_files_written(&["session-cache.json"]);
    let codes: Vec<_> = v.observed.runs[0]
        .sts_calls
        .iter()
        .map(|call| call.token_code.clone())
        .collect();
    v.check(
        "GetSessionToken carries each code, AssumeRole none",
        codes == [Some("604172".into()), Some("839205".into()), None],
        format!("{codes:?}"),
    );
    v.check(
        "no log line shows a code: the terminal's echo is the only place",
        raw.matches("604172").count() == 1 && !raw.contains("839205"),
        raw,
    );
    v.finish();
}

#[test]
fn mfa_code_is_asked_without_a_configuration() {
    // 1Password is on by default, and its CLI may be installed, but no item
    // holds the keys or the code. The source profile's own keys sign the
    // request the typed code goes with.
    let mut t = tui::launch_command(
        Scenario::tui("mfa_code_is_asked_without_a_configuration")
            .for_feature("mfa-login")
            .onepassword(OnePassword::NoItem),
        UNWRAPPED,
        &[
            "exec",
            "ops-mfa",
            "--",
            "sh",
            "-c",
            "echo key=$AWS_ACCESS_KEY_ID",
        ],
    );
    t.wait_for(QUESTION.trim_end())
        .type_text("839205")
        .key(Key::Enter)
        .wait_for(&format!("key={RESULT_ACCESS_KEY}"));
    let mut v = t.exit();
    v.expect_exit_code(0)
        .expect_sts_actions(&["AssumeRole"])
        .expect_op_calls(0);
    let call = &v.observed.runs[0].sts_calls[0];
    let sent = (call.signing_access_key.clone(), call.token_code.clone());
    v.check(
        "the source profile's keys sign the request with the code",
        sent == (Some(SOURCE_ACCESS_KEY.into()), Some("839205".into())),
        format!("{sent:?}"),
    );
    v.finish();
}

#[test]
fn mfa_question_stays_out_of_stdout() {
    // `$(...)` takes stdout, so what `eval` runs is the export script and
    // nothing of the question. An empty line then ends a run with the error
    // of a run that could not ask.
    let script = format!(
        "eval \"$(\"$KURAMA\" env ops-mfa)\" && \
         [ \"$AWS_ACCESS_KEY_ID\" = {RESULT_ACCESS_KEY} ] && echo \"the key is exported\"; \
         \"$KURAMA\" env ops-mfa"
    );
    let mut t = tui::launch_shell(
        Scenario::tui("mfa_question_stays_out_of_stdout").for_feature("mfa-login"),
        UNWRAPPED,
        &script,
    );
    t.wait_for(QUESTION.trim_end())
        .type_text("839205")
        .key(Key::Enter)
        .wait_for("the key is exported")
        .wait_until("the second run asks", |screen| {
            screen.matches(QUESTION.trim_end()).count() == 2
        })
        .key(Key::Enter)
        .wait_for("error[MFA_TOKEN_UNAVAILABLE]: ");
    let mut v = t.exit();
    v.expect_exit_code(3)
        .expect_sts_actions(&["AssumeRole"])
        .expect_op_calls(0)
        .expect_no_files_written();
    v.finish();
}

#[test]
fn mfa_nothing_is_asked_without_a_terminal_or_for_an_agent() {
    const AUDIT_LOG: &str = "home/.local/state/kurama/audit.jsonl";
    // Each run ends at once with the error of a run nobody can answer: stdin
    // is no terminal, stderr is none, or the run on the terminal is an
    // agent's (which leaves an audit entry).
    for (script, written) in [
        ("\"$KURAMA\" env ops-mfa < /dev/null", &[][..]),
        (
            "\"$KURAMA\" env ops-mfa 2> \"$TMPDIR/said\"; code=$?; cat \"$TMPDIR/said\"; \
             rm \"$TMPDIR/said\"; exit $code",
            &[],
        ),
        ("KURAMA_AGENT=1 \"$KURAMA\" env ops-mfa", &[AUDIT_LOG]),
        (
            "KURAMA_AGENT=1 \"$KURAMA\" exec ops-mfa -- true",
            &[AUDIT_LOG],
        ),
    ] {
        let mut t = tui::launch_shell(
            Scenario::tui("mfa_nothing_is_asked_without_a_terminal_or_for_an_agent")
                .for_feature("mfa-login"),
            UNWRAPPED,
            script,
        );
        t.wait_for("error[MFA_TOKEN_UNAVAILABLE]: ")
            .expect_no_text("MFA code for");
        let mut v = t.exit();
        v.expect_exit_code(3)
            .expect_sts_actions(&[])
            .expect_op_calls(0)
            .expect_files_written(written);
        v.finish();
    }
}

#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn mfa_ctrl_c_at_the_question_ends_the_run() {
    // `db` and `data` too, which report a Ctrl-C once a statement runs.
    for args in [
        &["exec", "ops-mfa", "--", "true"][..],
        &["db", "signed", "--query", "select 1"],
        &[
            "data",
            "--from",
            "s3://bucket/orders.csv",
            "--aws-profile",
            "ops-mfa",
            "--region",
            "us-east-1",
            "--query",
            "select 1",
        ],
    ] {
        let mut t = tui::launch_command(
            Scenario::tui("mfa_ctrl_c_at_the_question_ends_the_run")
                .for_feature("mfa-login")
                .with_extra_config(
                    "[db.signed]\nengine = \"postgresql\"\nhost = \"127.0.0.1\"\nport = 1\n\
                     database = \"app\"\nusername = \"app\"\n\n\
                     [db.signed.iam]\naws_profile = \"ops-mfa\"\n",
                ),
            UNWRAPPED,
            args,
        );
        t.wait_for(QUESTION.trim_end())
            .key(Key::Ctrl('c'))
            .wait_for_exit()
            .expect_no_text("error[")
            .expect_restored_terminal();
        let mut v = t.exit();
        v.expect_exit_code(130)
            .expect_sts_actions(&[])
            .expect_op_calls(0)
            .expect_no_files_written();
        v.finish();
    }
}

#[test]
fn mfa_dialog_of_the_home_screen_asks_again_for_a_rejected_code() {
    // The dialog comes back empty at once; nothing is asked on the terminal
    // under the screen, and nothing waits for the next 30-second window.
    let mut t = tui::launch(
        Scenario::tui("mfa_dialog_of_the_home_screen_asks_again_for_a_rejected_code")
            .for_feature("mfa-login")
            .with_env_script()
            .sts(StsFake::RejectsCode("604172")),
        tui::STANDARD,
    );
    t.wait_for("What you can use (3)")
        .key(Key::Char('1'))
        .key(Key::End)
        .expect_row_with(&["▸", "aws", "ops-mfa"])
        .key(Key::Enter)
        .wait_for("Code        ______")
        .type_text("604172")
        .expect_text("Code        ******")
        .key(Key::Enter)
        .wait_for(REJECTED)
        .expect_text("Code        ______")
        .expect_no_text("MFA code for")
        .snapshot("asked-again")
        .type_text("839205")
        .key(Key::Enter)
        .wait_for("┏ Success ")
        .key(Key::Enter);
    let mut v = t.exit();
    v.expect_exit_code(0)
        .expect_sts_actions(&["AssumeRole", "AssumeRole"])
        .expect_op_calls(0)
        .expect_env_script_exports(&["AWS_ACCESS_KEY_ID", "KURAMA_AWS"]);
    v.finish();
}

#[test]
fn mfa_nothing_is_asked_when_the_keys_cannot_be_had() {
    // An item holds the keys and 1Password's CLI is not installed: a code
    // would be typed for a request nothing can sign. The question does not
    // come, and neither does the dialog of the home screen.
    let mut t = tui::launch_command(
        Scenario::tui("mfa_nothing_is_asked_when_the_keys_cannot_be_had")
            .for_feature("mfa-login")
            .onepassword(OnePassword::CliMissing),
        UNWRAPPED,
        &["env", "ops-mfa"],
    );
    t.wait_for("error[SECRET_UNAVAILABLE]: ")
        .expect_text("the 1Password CLI (/nonexistent/op) is not installed")
        .expect_no_text("MFA code for");
    let mut v = t.exit();
    v.expect_exit_code(3)
        .expect_sts_actions(&[])
        .expect_no_files_written();
    v.finish();

    let mut t = tui::launch(
        Scenario::tui("mfa_nothing_is_asked_when_the_keys_cannot_be_had")
            .for_feature("mfa-login")
            .onepassword(OnePassword::CliMissing),
        tui::STANDARD,
    );
    t.wait_for("What you can use (3)")
        .key(Key::Char('1'))
        .key(Key::End)
        .expect_row_with(&["▸", "aws", "ops-mfa"])
        .key(Key::Enter)
        .wait_for("┏ Error ")
        .expect_text("SECRET_UNAVAILABLE")
        .key(Key::Esc);
    let mut v = t.quit();
    v.expect_exit_code(0).expect_sts_actions(&[]);
    v.finish();
}

#[test]
fn mfa_a_missing_1password_cli_is_said_once() {
    // An item holds the code and 1Password's CLI is not installed. A rejected
    // code asks every source again; the reason is on the screen already.
    let missing = "# no MFA code from 1Password: /nonexistent/op is not installed";
    let mut t = tui::launch_command(
        Scenario::tui("mfa_a_missing_1password_cli_is_said_once")
            .for_feature("mfa-login")
            .with_config(
                "[onepassword]\ncli_path = \"/nonexistent/op\"\n[onepassword.mappings]\n\
                 \"arn:aws:iam::123456789012:mfa/agent\" = \"aws-agent\"\n",
            )
            .sts(StsFake::RejectsCode("604172")),
        UNWRAPPED,
        &["env", "ops-mfa"],
    );
    t.wait_for(missing)
        .wait_for(QUESTION.trim_end())
        .type_text("604172")
        .key(Key::Enter)
        .wait_for(&format!("{REJECTED} {}", QUESTION.trim_end()));
    let said = t.screen_text().matches(missing).count();
    t.type_text("839205").key(Key::Enter);
    let mut v = t.exit();
    v.expect_exit_code(0);
    v.check(
        "the reason is on the screen once",
        said == 1,
        said.to_string(),
    );
    v.finish();
}

#[test]
fn mfa_keys_are_read_once_and_before_the_question() {
    // An item holds the keys of the source profile and none the code. The
    // keys are read before a person is asked, and that read is the one the
    // request is signed with.
    let mut t = tui::launch_command(
        Scenario::tui("mfa_keys_are_read_once_and_before_the_question")
            .for_feature("mfa-login")
            .onepassword(OnePassword::NoItem)
            .with_env("RUST_LOG", "kurama=info")
            .with_extra_config("[onepassword.mappings]\ndefault = \"default-keys\"\n"),
        UNWRAPPED,
        &["env", "ops-mfa"],
    );
    t.wait_for("item_name=default-keys access_key_id=")
        .wait_for(QUESTION.trim_end())
        .type_text("839205")
        .key(Key::Enter)
        .wait_for("# Profile 'ops-mfa' loaded successfully");
    let mut v = t.exit();
    v.expect_exit_code(0)
        .expect_sts_actions(&["AssumeRole"])
        .expect_op_calls_containing("item get default-keys", 1)
        .expect_op_calls(2);
    v.finish();
}

#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn mfa_a_denied_role_keeps_the_session_and_its_error() {
    // The role may ask for a newer session, so a code is asked for. Without
    // one, on the terminal or away from it, the answer is what AWS said of
    // the role, and the session stays for the roles it opens.
    let mut t = tui::launch_shell(
        Scenario::tui("mfa_a_denied_role_keeps_the_session_and_its_error")
            .for_feature("mfa-login")
            .with_session_cache()
            .sts(StsFake::DeniesRole),
        UNWRAPPED,
        "\"$KURAMA\" login ops-mfa && \"$KURAMA\" env ops-mfa",
    );
    t.wait_for(QUESTION.trim_end())
        .type_text("839205")
        .key(Key::Enter)
        .wait_for("AWS denied the role to the cached MFA session")
        .wait_until("a code is asked for again", |screen| {
            screen.matches(QUESTION.trim_end()).count() == 2
        })
        .key(Key::Enter)
        .wait_for("error[STS_ACCESS_DENIED]: ");
    let mut v = t.exit_then_run(&[&["env", "ops-mfa"]]);
    v.expect_run_sts_actions(0, &["GetSessionToken", "AssumeRole"])
        .expect_run_sts_actions(1, &["AssumeRole"])
        .expect_op_calls(0)
        .expect_files_written(&["session-cache.json"]);
    let away = &v.observed.runs[1];
    let (exit_code, stderr) = (away.exit_code, away.stderr.clone());
    v.check(
        "a run away from a terminal reports the denial too",
        exit_code == Some(4)
            && stderr.contains("error[STS_ACCESS_DENIED]: ")
            && stderr.contains("`kurama login --force <profile>`"),
        stderr,
    );
    v.finish();
}

#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn mfa_dialog_of_the_home_screen_offers_a_newer_session_for_a_denied_role() {
    // The session `login` cached is the one AWS denies. The dialog says so,
    // and a code that changes nothing ends in what AWS said.
    let mut t = tui::launch_shell(
        Scenario::tui("mfa_dialog_of_the_home_screen_offers_a_newer_session_for_a_denied_role")
            .for_feature("mfa-login")
            .with_session_cache()
            .sts(StsFake::DeniesRole),
        tui::STANDARD,
        "\"$KURAMA\" login ops-mfa && exec \"$KURAMA\"",
    );
    t.wait_for(QUESTION.trim_end())
        .type_text("839205")
        .key(Key::Enter)
        .wait_for("What you can use (3)")
        .key(Key::Char('1'))
        .key(Key::End)
        .expect_row_with(&["▸", "aws", "ops-mfa"])
        .key(Key::Enter)
        .wait_for("AWS denied this role to the cached MFA session.")
        .snapshot("denied")
        .type_text("604172")
        .key(Key::Enter)
        .wait_for("STS_ACCESS_DENIED")
        .key(Key::Esc)
        .key(Key::Char('q'));
    let mut v = t.exit();
    v.expect_sts_actions(&[
        "GetSessionToken",
        "AssumeRole",
        "GetSessionToken",
        "AssumeRole",
    ])
    .expect_op_calls(0)
    .expect_files_written(&["session-cache.json"]);
    v.finish();
}

/// The question names the device as `~/.aws/config` has it, as text.
#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn mfa_question_steers_nothing() {
    let mut t = tui::launch_command(
        Scenario::tui("mfa_question_steers_nothing")
            .for_feature("mfa-login")
            .with_aws_config(
                "[default]\nregion = us-east-1\n\n[profile ops-mfa]\n\
                 role_arn = arn:aws:iam::123456789012:role/Ops\nsource_profile = default\n\
                 mfa_serial = arn:aws:iam::123456789012:mfa/\u{1b}(0agent\n",
            ),
        tui::STANDARD,
        &["exec", "ops-mfa", "--", "echo", "called"],
    );
    t.wait_for("MFA code for arn:aws:iam::123456789012:mfa/\\u001b(0agent:")
        .type_text("839205\r")
        .wait_for("\ncalled")
        .expect_plain_output();
    let mut v = t.exit();
    v.expect_exit_code(0).expect_sts_actions(&["AssumeRole"]);
    v.finish();
}
