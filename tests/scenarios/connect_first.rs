//! Runtime verification scenarios of a command that names a preset nothing is connected for: at a terminal it is connected first and the command goes on, and nobody else is asked anything.
//! `tests/scenarios/main.rs` holds the naming rule and what each scenario writes.

use crate::support::tui::{self, Key};
use crate::support::{ApiFake, PASTED_KEY, REFUSED_KEY, Scenario};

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
            3 => v.expect_error("SECRET_UNAVAILABLE", 3),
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
        ("", "api github --describe users/get"),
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
            .expect_text(&format!(
                "hint: run `kurama preset setup {name}` in a terminal"
            ))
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
    let mut t = tui::launch_command(
        Scenario::pasting_a_key("api_a_preset_that_needs_more_than_a_key_names_the_command")
            .for_feature("preset")
            .with_config(NOTHING_CONFIGURED),
        WIDE,
        &["api", "jira", "/rest/api/3/myself"],
    );
    t.wait_for("error[ARGUMENT_INVALID]: 'jira' is not connected yet: preset jira needs site, email")
        .expect_text(
            "hint: run `kurama preset setup jira --set 'site=<site>' --set 'email=<email>'` in a terminal",
        )
        .expect_text("https://id.atlassian.com/")
        .expect_no_text("Paste the token")
        .wait_for_exit();
    let mut v = t.exit();
    v.expect_exit_code(2)
        .expect_api_calls(0, None)
        .expect_pasted_keys(&[])
        .expect_no_files_written();
    v.finish();
}

/// A secret that a person gave to a section of their own goes to no host they
/// did not name.
#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn api_an_auth_a_person_wrote_is_sent_nowhere_unasked() {
    let config = format!(
        "{NOTHING_CONFIGURED}\n[auth.github]\nkind = \"token\"\ntoken = \"keychain://github\"\n"
    );
    let mut t = tui::launch_command(
        Scenario::pasting_a_key("api_an_auth_a_person_wrote_is_sent_nowhere_unasked")
            .for_feature("preset")
            .with_config(&config)
            .with_pasted_key("github"),
        WIDE,
        &["api", "github", "/user"],
    );
    t.wait_for("error[API_NOT_FOUND]: 'github' is not connected yet: ")
        .expect_text("hint: run `kurama preset setup github` in a terminal")
        .wait_for_exit();
    let mut v = t.exit();
    v.expect_exit_code(2)
        .expect_api_calls(0, None)
        .expect_no_files_written();
    v.finish();
}

/// The second API of a provider: nothing is missing, so nothing is asked.
#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn api_a_second_api_of_a_provider_signs_in_with_the_first() {
    let config = format!(
        "{NOTHING_CONFIGURED}\n\
         [auth.google]\nkind = \"oauth\"\ngrant_type = \"authorization_code\"\n\
         issuer = \"https://accounts.google.com\"\nclient_id = \"id-1\"\n\
         client_secret = \"op://Agent/kurama-google/client_secret\"\n\
         scopes = [\"https://www.googleapis.com/auth/documents.readonly\"]\nredirect_port = 8080\n"
    );
    let mut t = tui::launch_command(
        Scenario::pasting_a_key("api_a_second_api_of_a_provider_signs_in_with_the_first")
            .for_feature("preset")
            .with_config(&config)
            .api(ApiFake::Ok)
            .with_stored_token(
                "google",
                r#"{"access_token":"ya29.old","token_type":"Bearer","refresh_token":null,"expires_at":"2099-01-01T00:00:00Z","scope":null}"#,
            ),
        WIDE,
        &["api", "google-docs", "/v1/documents/d1"],
    );
    t.wait_for("# added [api.google-docs] (reuses [auth.google]) to")
        .expect_no_text("Paste the")
        .wait_for_exit();
    let mut v = t.exit();
    v.expect_api_calls(1, Some("Bearer ya29.old"))
        .expect_files_written(&["home/.cache/kurama/locks/google.lock", "kurama-config.toml"]);
    v.finish();
}
