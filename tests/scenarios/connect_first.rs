//! Runtime verification scenarios of a command that names a preset nothing is connected for: at a terminal it is connected first and the command goes on, and nobody else is asked anything.
//! `tests/scenarios/main.rs` holds the naming rule and what each scenario writes.

use crate::support::tui::{self, Key};
use crate::support::{ApiFake, LIMITED_KEY, PASTED_KEY, REFUSED_KEY, Scenario};

const QUESTION: &str = "Paste the token for 'github' (not shown) and press Enter:";

const NOTHING_CONFIGURED: &str = "[onepassword]\nenabled = false\n";

/// Wide enough that no line of the question breaks.
const WIDE: tui::Size = tui::Size {
    cols: 300,
    rows: 50,
};

#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn api_an_unknown_name_of_a_preset_connects_it() {
    let mut t = tui::launch_shell(
        Scenario::pasting_a_key("api_an_unknown_name_of_a_preset_connects_it")
            .for_feature("preset")
            .with_config(NOTHING_CONFIGURED),
        WIDE,
        "$KURAMA api github /user > \"$HOME/answer\"",
    );
    t.wait_for(QUESTION)
        .expect_text("# 'github' is not connected yet; connecting it first")
        .expect_text("https://github.com/settings/personal-access-tokens/new")
        .paste_key(PASTED_KEY)
        .wait_for("# added [auth.github], [api.github] to")
        .wait_for_exit()
        .expect_text("; the token is in the login keychain")
        .expect_restored_terminal();
    let answer = t.home_file("answer");
    t.check(
        "stdout holds the answer alone",
        answer == r#"{"login":"octocat"}"#,
        answer,
    );
    let mut v = t.exit_then_run(&[&["api", "github", "/user"]]);
    let bearer = format!("Bearer {PASTED_KEY}");
    let calls: Vec<_> = v.observed.runs[0]
        .api_calls
        .iter()
        .map(|call| (call.path.clone(), call.authorization.clone()))
        .collect();
    let sent = ("/api/api.github.com/user".to_owned(), Some(bearer.clone()));
    v.check(
        "the key is proved with one read, and the command sends its own",
        calls == [sent.clone(), sent],
        format!("{calls:?}"),
    )
    .keyed_run(0, "the first command", |v| v.expect_exit_code(0))
    .keyed_run(1, "a later one", |v| {
        v.expect_exit_code(0).expect_api_calls(1, Some(&bearer))
    })
    .expect_pasted_keys(&["github"])
    // No Agent Skill, unlike `preset setup`.
    .expect_files_written(&["home/answer", "kurama-config.toml", "pasted-keys.json"]);
    v.finish();
}

/// What `-d @<(...)` names is empty when it is read again.
#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn api_a_body_out_of_a_pipe_is_left_for_the_call() {
    let mut t = tui::launch_shell(
        Scenario::pasting_a_key("api_a_body_out_of_a_pipe_is_left_for_the_call")
            .for_feature("preset")
            .with_config(NOTHING_CONFIGURED),
        WIDE,
        "mkfifo \"$HOME/body\"; printf '{\"a\":1}' > \"$HOME/body\" & \
         $KURAMA api github -X POST /user -d \"@$HOME/body\"",
    );
    t.wait_for(QUESTION).paste_key(PASTED_KEY).wait_for_exit();
    let mut v = t.exit();
    let calls = &v.observed.runs[0].api_calls;
    let sent: Vec<_> = calls.iter().map(|call| call.body.clone()).collect();
    v.check(
        "the call has the body, after the read that tried the key",
        sent == ["", r#"{"a":1}"#],
        format!("{sent:?}"),
    )
    .expect_exit_code(0);
    v.finish();
}

/// The verbs of a source. The audit entry of `exec` says what was started, not
/// the read that proved the key.
#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn preset_every_verb_that_needs_the_credential_connects_first() {
    let length = format!("{}\n", PASTED_KEY.len());
    for (command, answer) in [
        ("exec github -- sh -c 'echo ${#GITHUB_TOKEN}'", &*length),
        ("login github", ""),
        ("token github --fingerprint | cut -c 1-7", "sha256:\n"),
        ("env github | grep -c GITHUB_TOKEN=", "1\n"),
    ] {
        let mut t = tui::launch_shell(
            Scenario::pasting_a_key("preset_every_verb_that_needs_the_credential_connects_first")
                .for_feature("preset")
                .with_config(&format!("{NOTHING_CONFIGURED}\n[audit]\nenabled = true\n")),
            WIDE,
            &format!("$KURAMA {command} > \"$HOME/answer\""),
        );
        t.wait_for(QUESTION)
            .paste_key(PASTED_KEY)
            .wait_for("# added [auth.github], [api.github] to")
            .wait_for_exit()
            .expect_restored_terminal();
        let printed = t.home_file("answer");
        t.check("stdout holds the answer alone", printed == answer, printed);
        let mut v = t.exit_then_run(&[&["audit", "--json"]]);
        v.keyed_run(0, command, |v| {
            v.expect_exit_code(0).expect_api_call_count(1)
        });
        if command.starts_with("exec") {
            v.expect_stdout_contains("\"program\":\"sh\"")
                .expect_stdout_excludes("\"method\":\"GET\"")
                .expect_stdout_excludes("\"status\":200");
        }
        v.expect_pasted_keys(&["github"]);
        v.finish();
    }
}

/// Each way out of the question ends the command with nothing kept or written.
#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn api_a_question_that_is_given_up_ends_the_command() {
    for (tried, leave, exit_code) in [
        (None, Key::Enter, 3),
        (Some(REFUSED_KEY), Key::Enter, 3),
        (None, Key::Ctrl('c'), 130),
    ] {
        let mut t = tui::launch_command(
            Scenario::pasting_a_key("api_a_question_that_is_given_up_ends_the_command")
                .for_feature("preset")
                .with_config(NOTHING_CONFIGURED),
            WIDE,
            &["api", "github", "/user"],
        );
        let before = t.config_file();
        t.wait_for(QUESTION);
        if let Some(key) = tried {
            t.paste_key(key)
                .wait_for("api.github.com refused that token (HTTP 401); nothing was changed.")
                .wait_until("the question comes again", |screen| {
                    screen.matches(QUESTION).count() == 2
                });
        }
        t.key(leave).wait_for_exit().expect_restored_terminal();
        let after = t.config_file();
        t.check("config.toml is as it was", after == before, after);
        let mut v = t.exit();
        v.expect_api_call_count(usize::from(tried.is_some()))
            .expect_pasted_keys(&[])
            .expect_no_files_written();
        match exit_code {
            // The setup it names is not what the person ran.
            3 => v
                .expect_error("SECRET_UNAVAILABLE", 3)
                .expect_stderr_contains(
                    "hint: copy the key where it was made and run `kurama preset setup github`\n",
                ),
            code => v.expect_exit_code(code),
        };
        v.finish();
    }
}

/// On a terminal, where a person's call would ask. Each ends with the error of
/// the unknown name.
#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn api_a_run_that_calls_nothing_and_an_agents_run_ask_nothing() {
    const AGENT: &str = "KURAMA_AGENT=1";
    for (run, args) in [
        ("", "api github /user --dry-run"),
        ("", "api github --ops"),
        ("", "api github users/get --describe"),
        ("", "api github /user --schema"),
        ("", "api github --schema"),
        ("", "api github --skill"),
        ("", "api github --refresh-spec"),
        // The explorer needs stdout as well.
        ("", "api github > /dev/null"),
        // For a new key, and there is none to replace.
        ("", "login github --force"),
        ("", "status github"),
        // Its source is `google`.
        ("", "login google-docs"),
        (AGENT, "api github /user"),
        (AGENT, "api github /user --confirm"),
        (AGENT, "exec github -- true"),
        (AGENT, "login github"),
        (AGENT, "token github"),
        (AGENT, "env github"),
    ] {
        let mut t = tui::launch_shell(
            Scenario::pasting_a_key("api_a_run_that_calls_nothing_and_an_agents_run_ask_nothing")
                .for_feature("preset")
                // An agent's run would leave its entry.
                .with_config(&format!("{NOTHING_CONFIGURED}\n[audit]\nenabled = false\n")),
            WIDE,
            &format!("{run} $KURAMA {args}"),
        );
        let name = args.split(' ').nth(1).expect("the name follows the verb");
        t.wait_for(&format!("_NOT_FOUND]: '{name}' is not connected yet: "))
            .expect_text(&format!("hint: run `kurama preset setup {name}"))
            .expect_no_text("Paste the token")
            .wait_for_exit();
        let mut v = t.exit();
        v.expect_api_calls(0, None)
            .expect_pasted_keys(&[])
            .expect_no_files_written();
        v.finish();
    }
}

/// Nothing here is a questionnaire: what the preset needs beside the key is in
/// the command.
#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn api_a_preset_that_needs_more_than_a_key_names_the_command() {
    // The second one has a step of two lines, which stay two.
    for (args, needs, options, step) in [
        (
            &["api", "jira", "/rest/api/3/myself"],
            "'jira' is not connected yet: preset jira needs site, email",
            "jira --set 'site=<site>' --set 'email=<email>'",
            "https://id.atlassian.com/",
        ),
        (
            &["api", "zendesk", "/x"],
            "'zendesk' is not connected yet: preset zendesk needs ",
            "zendesk --set ",
            "\nIts secret is shown once, ",
        ),
    ] {
        let mut t = tui::launch_command(
            Scenario::pasting_a_key("api_a_preset_that_needs_more_than_a_key_names_the_command")
                .for_feature("preset")
                .with_config(NOTHING_CONFIGURED),
            WIDE,
            args,
        );
        t.wait_for(&format!("error[ARGUMENT_INVALID]: {needs}"))
            .expect_text(&format!("hint: run `kurama preset setup {options}"))
            .expect_text("in a terminal")
            .expect_text(step)
            .expect_no_text("Paste the token")
            .wait_for_exit();
        let mut v = t.exit();
        v.expect_exit_code(2)
            .expect_api_calls(0, None)
            .expect_pasted_keys(&[])
            .expect_no_files_written();
        v.finish();
    }
}

/// A section that is there is neither changed nor used for a host its writer
/// did not name: with a wider scope, the login that works now would not.
#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn api_a_section_that_is_there_is_not_used_unasked() {
    let google = |scope: &str| {
        format!(
            "[auth.google]\nkind = \"oauth\"\ngrant_type = \"authorization_code\"\n\
             issuer = \"https://accounts.google.com\"\nclient_id = \"id-1\"\n\
             client_secret = \"op://Agent/kurama-google/client_secret\"\n\
             scopes = [\"https://www.googleapis.com/auth/{scope}.readonly\"]\nredirect_port = 8080\n\n\
             [api.sheets]\nbase_url = \"https://sheets.googleapis.com\"\nauth = \"google\"\n"
        )
    };
    let own = "[auth.github]\nkind = \"token\"\ntoken = \"keychain://github\"\n".to_owned();
    for (section, name, path) in [
        (own, "github", "/user"),
        (google("spreadsheets"), "google-docs", "/v1/documents/d1"),
        (google("documents"), "google-docs", "/v1/documents/d1"),
    ] {
        let mut t = tui::launch_command(
            Scenario::pasting_a_key("api_a_section_that_is_there_is_not_used_unasked")
                .for_feature("preset")
                .with_config(&format!("{NOTHING_CONFIGURED}\n{section}"))
                .api(ApiFake::Ok)
                .with_pasted_key("github")
                .with_stored_token(
                    "google",
                    r#"{"access_token":"ya29.old","token_type":"Bearer","refresh_token":null,"expires_at":"2099-01-01T00:00:00Z","scope":null}"#,
                ),
            WIDE,
            &["api", name, path],
        );
        let before = t.config_file();
        t.wait_for(&format!(
            "error[API_NOT_FOUND]: '{name}' is not connected yet: "
        ))
        .expect_text(&format!(
            "hint: run `kurama preset setup {name}` in a terminal"
        ))
        .wait_for_exit();
        let after = t.config_file();
        t.check("config.toml is as it was", after == before, after);
        let mut v = t.exit();
        v.expect_exit_code(2)
            .expect_api_calls(0, None)
            .expect_no_files_written();
        v.finish();
    }
}

/// What the section will refuse, or the arguments say, is known before the key.
#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn api_what_is_refused_anyway_is_refused_before_the_question() {
    for (args, error) in [
        (
            "/user --base-url https://api.example.com",
            "--base-url applies to a description file; [api.github] has its own base_url",
        ),
        (
            "/user --insecure",
            "remove --insecure when sending credentials",
        ),
        (
            "/user --service s3",
            "--service and --region apply to an API with aws_profile; [api.github] has none",
        ),
        ("users/get -P login", "-P \"login\" is not `name=value`"),
        (
            "/user --include --output body.json",
            "--output PATH takes the response body",
        ),
        ("/user --output .", "is a directory"),
        ("/user -d @missing.json", "-d @missing.json: "),
        ("/user -H Accept", "header must be `Name: value`"),
        ("https://github.com/octocat", "https://github.com"),
        ("--insecure", "remove --insecure when sending credentials"),
    ] {
        let mut t = tui::launch_shell(
            Scenario::pasting_a_key("api_what_is_refused_anyway_is_refused_before_the_question")
                .for_feature("preset")
                .with_config(NOTHING_CONFIGURED),
            WIDE,
            &format!("$KURAMA api github {args}"),
        );
        t.wait_for(error)
            .expect_no_text("Paste the token")
            .expect_no_text("connecting it first")
            .wait_for_exit();
        let mut v = t.exit();
        v.expect_api_calls(0, None)
            .expect_pasted_keys(&[])
            .expect_no_files_written();
        v.finish();
    }
}

/// What the trial could not show is said, as in the report of the setup.
#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn preset_a_key_that_the_trial_left_open_says_so() {
    for (command, name, key, said) in [
        (
            "login github",
            "github",
            LIMITED_KEY,
            "# api.github.com knows the token, which may not do GET /user (HTTP 403)",
        ),
        (
            "login linear",
            "linear",
            PASTED_KEY,
            "; the token is in the login keychain and was not tried yet",
        ),
    ] {
        let mut t = tui::launch_shell(
            Scenario::pasting_a_key("preset_a_key_that_the_trial_left_open_says_so")
                .for_feature("preset")
                .with_config(NOTHING_CONFIGURED),
            WIDE,
            &format!("$KURAMA {command}"),
        );
        t.wait_for(&format!("Paste the token for '{name}' (not shown)"))
            .paste_key(key)
            .wait_for(said)
            .wait_for_exit();
        let mut v = t.exit();
        v.expect_exit_code(0).expect_pasted_keys(&[name]);
        v.finish();
    }
}
