//! Runtime verification scenarios of a key a person pastes at the terminal: it is asked for without an echo, proved, kept in the credential store and never shown.
//! `tests/scenarios/main.rs` holds the naming rule and what each scenario writes.

use crate::support::tui::{self, Key, Tui};
use std::os::unix::fs::PermissionsExt;

use crate::support::{LIMITED_KEY, PASTED_KEY, REFUSED_KEY, Scenario, THROTTLED_KEY};

const QUESTION: &str = "Paste the token for 'github' (not shown):";

const FIRST_READ: &str = "/api/api.github.com/user";

const NOTHING_CONFIGURED: &str = "[onepassword]\nenabled = false\n";

/// Wide enough that no line of the question breaks.
const WIDE: tui::Size = tui::Size {
    cols: 300,
    rows: 50,
};

impl Tui {
    /// Paste `key` and Enter in one go, once the terminal echoes nothing.
    fn paste(&mut self, key: &str) -> &mut Self {
        self.expect_no_echo().type_text(&format!("{key}\r"))
    }
}

#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn secrets_a_pasted_key_is_kept_in_the_keychain() {
    let mut t = tui::launch_command(
        Scenario::pasting_a_key("secrets_a_pasted_key_is_kept_in_the_keychain")
            .for_feature("secrets")
            .with_config(NOTHING_CONFIGURED),
        WIDE,
        &["preset", "setup", "github"],
    );
    t.wait_for(QUESTION)
        .expect_text("https://github.com/settings/personal-access-tokens/new")
        .expect_text("login keychain")
        // As a page's copy button and a paste leave it.
        .paste(&format!("  {PASTED_KEY} "))
        .wait_for("# complete: configured, connected and registered")
        .expect_text("GET /user answered HTTP 200")
        .expect_restored_terminal();
    let config = t.config_file();
    t.check(
        "config.toml holds the reference",
        config.contains("[auth.github]\nkind = \"token\"\ntoken = \"keychain://github\"\n"),
        config,
    );
    let mut v = t.exit_then_run(&[
        &["api", "github", "/user"],
        &["status", "--ready", "--json"],
        &["login", "github"],
        &["logout", "--all"],
        &["exec", "github", "--", "sh", "-c", "echo ${#GITHUB_TOKEN}"],
        &["logout", "github"],
        &["api", "github", "/user"],
    ]);
    let bearer = format!("Bearer {PASTED_KEY}");
    let calls: Vec<_> = v.observed.runs[0].api_calls.clone();
    v.check(
        "the key is proved with one read, at the provider's host",
        calls.len() == 1
            && calls[0].path == FIRST_READ
            && calls[0].authorization.as_deref() == Some(bearer.as_str()),
        format!("{calls:?}"),
    );
    v.keyed_run(0, "setup", |v| v.expect_exit_code(0))
        .keyed_run(1, "a later call", |v| {
            v.expect_exit_code(0).expect_api_calls(1, Some(&bearer))
        })
        .keyed_run(2, "status --ready", |v| {
            v.expect_exit_code(0)
                .expect_stdout_contains("\"state\":\"ready\"")
        })
        .keyed_run(3, "login keeps it", |v| {
            v.expect_exit_code(0)
                .expect_stderr_contains("is in the login keychain")
                .expect_stderr_contains("--force")
        })
        .keyed_run(4, "logout --all", |v| {
            v.expect_exit_code(0)
                .expect_stderr_contains("kurama logout github")
        })
        .keyed_run(5, "still there", |v| {
            v.expect_exit_code(0)
                .expect_stdout_contains(&PASTED_KEY.len().to_string())
        })
        .keyed_run(6, "logout", |v| v.expect_exit_code(0))
        .keyed_run(7, "gone", |v| {
            v.expect_error("SECRET_UNAVAILABLE", 3)
                .expect_stderr_contains("kurama login github")
        });
    v.expect_op_calls(0)
        .expect_sts_actions(&[])
        .expect_pasted_keys(&[]);
    v.finish();
}

#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn secrets_a_refused_key_is_not_kept() {
    // The provider refuses the first key, so the person is asked again. An
    // empty line, and Ctrl-C, then end the run with nothing kept or written.
    for (leave, exit_code) in [(Key::Enter, 3), (Key::Ctrl('c'), 130)] {
        let mut t = tui::launch_command(
            Scenario::pasting_a_key("secrets_a_refused_key_is_not_kept")
                .for_feature("secrets")
                .with_config(NOTHING_CONFIGURED),
            WIDE,
            &["preset", "setup", "github"],
        );
        let before = t.config_file();
        t.wait_for(QUESTION)
            .paste(REFUSED_KEY)
            .wait_for("Trying it at api.github.com ...")
            .wait_for("api.github.com refused that token (HTTP 401); it was not kept.")
            // For a provider that answers 401 for a key that may do little.
            .expect_text("`kurama preset setup github --offline` keeps a token untried")
            .wait_until("the question comes again", |screen| {
                screen.matches(QUESTION).count() == 2
            })
            .key(leave)
            .wait_for_exit()
            .expect_restored_terminal();
        let after = t.config_file();
        t.check("config.toml is as it was", after == before, after);
        let mut v = t.exit();
        v.expect_exit_code(exit_code)
            .expect_api_calls(1, Some(&format!("Bearer {REFUSED_KEY}")))
            .expect_pasted_keys(&[])
            .expect_no_files_written();
        v.finish();
    }
    // The right one, given then, is kept.
    let mut t = tui::launch_command(
        Scenario::pasting_a_key("secrets_a_refused_key_is_not_kept")
            .for_feature("secrets")
            .with_config(NOTHING_CONFIGURED),
        WIDE,
        &["preset", "setup", "github", "--as", "gh", "--auth-as", "gh"],
    );
    let question = QUESTION.replace("github", "gh");
    t.wait_for(&question)
        .paste(REFUSED_KEY)
        .wait_until("the question comes again", |screen| {
            screen.matches(question.as_str()).count() == 2
        })
        .paste(PASTED_KEY)
        .wait_for("# complete")
        .expect_restored_terminal();
    let mut v = t.exit();
    v.expect_exit_code(0).expect_pasted_keys(&["gh"]);
    v.finish();
}

#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn secrets_an_agents_run_cannot_paste_a_key() {
    // On a terminal, where a person's run would ask. The section is the
    // agent's to write; the key is a person's to give.
    let scenario = Scenario::pasting_a_key("secrets_an_agents_run_cannot_paste_a_key")
        .for_feature("secrets")
        .with_env("KURAMA_AGENT", "1")
        .with_config(
            "[onepassword]\nenabled = false\n\n[auth.own]\nkind = \"token\"\ntoken = \"keychain://own\"\n\n\
             [api.own]\nbase_url = \"{server}/api\"\nauth = \"own\"\n",
        );
    let mut t = tui::launch_command(scenario, WIDE, &["login", "own"]);
    t.wait_for_exit().expect_restored_terminal();
    let mut v = t.exit_then_run(&[
        &["preset", "setup", "github", "--json"],
        &[
            "preset",
            "setup",
            "github",
            "--set",
            "secret=keychain://github",
            "--offline",
        ],
        &["api", "own", "/user", "--json"],
        &["status", "--ready", "--json"],
    ]);
    v.keyed_run(0, "login", |v| {
        v.expect_error("SECRET_UNAVAILABLE", 3)
            .expect_stderr_contains("hint: run `kurama login own` in a terminal")
    })
    .keyed_run(1, "preset setup without a key", |v| {
        v.expect_exit_code(3)
            .expect_stdout_contains("kurama preset setup github")
            .expect_stderr_contains("SECRET_UNAVAILABLE")
    })
    .keyed_run(2, "preset setup with the reference", |v| {
        v.expect_exit_code(0)
            .expect_stdout_contains("kurama login github")
    })
    .keyed_run(3, "a call", |v| {
        v.expect_exit_code(3)
            .expect_stderr_contains("SECRET_UNAVAILABLE")
            .expect_stderr_contains("kurama login own")
            .expect_api_calls(0, None)
    })
    .keyed_run(4, "status --ready", |v| {
        v.expect_exit_code(0)
            .expect_stdout_contains("\"next_actions\":[\"kurama login github\"]")
    });
    v.expect_pasted_keys(&[]).expect_op_calls(0);
    v.finish();
}

#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn secrets_a_key_that_could_not_be_tried_is_not_kept() {
    // Without a network the provider says nothing of the key, so nothing is
    // kept or written, and the error is the one of the network.
    let mut t = tui::launch_command(
        Scenario::pasting_a_key("secrets_a_key_that_could_not_be_tried_is_not_kept")
            .for_feature("secrets")
            .with_config(NOTHING_CONFIGURED)
            .with_env("KURAMA_TEST_PROVIDER_ENDPOINT", "http://127.0.0.1:1"),
        WIDE,
        &["preset", "setup", "github"],
    );
    t.wait_for(QUESTION)
        .paste(PASTED_KEY)
        .wait_for_exit()
        .expect_restored_terminal();
    let mut v = t.exit();
    v.expect_error("API_REQUEST_FAILED", 1)
        .expect_stderr_contains("the token could not be tried, and nothing was kept")
        .expect_api_calls(0, None)
        .expect_pasted_keys(&[])
        .expect_no_files_written();
    v.finish();
}

#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn secrets_a_pasted_reference_is_used_as_one() {
    const REFERENCE: &str = "op://Agent/kurama-github/credential";
    let mut t = tui::launch_command(
        Scenario::pasting_a_key("secrets_a_pasted_reference_is_used_as_one")
            .for_feature("secrets")
            .with_config(NOTHING_CONFIGURED),
        WIDE,
        &["preset", "setup", "github", "--offline"],
    );
    t.wait_for(QUESTION)
        // A key with a character nobody sees is no key, and is not shown.
        .paste(&format!("{PASTED_KEY}\u{200b}"))
        .wait_for("That is no token: it holds U+200B")
        .wait_until("the question comes again", |screen| {
            screen.matches(QUESTION).count() == 2
        })
        .paste(REFERENCE)
        .wait_for_exit()
        .expect_restored_terminal();
    let config = t.config_file();
    t.check(
        "config.toml holds the reference",
        config.contains(&format!("token = \"{REFERENCE}\"\n")),
        config,
    );
    let mut v = t.exit();
    v.expect_exit_code(0)
        .expect_pasted_keys(&[])
        .expect_op_calls(0)
        .expect_api_calls(0, None);
    v.finish();
}

#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn secrets_an_oauth_login_asks_for_the_client_secret_first() {
    // `--force` is a new grant with a new client secret, and `logout` removes
    // both the token and the secret.
    let mut t = tui::launch_command(
        Scenario::pasting_a_key("secrets_an_oauth_login_asks_for_the_client_secret_first")
            .for_feature("secrets")
            .with_config(
                "[onepassword]\nenabled = false\n\n[auth.svc]\nkind = \"oauth\"\n\
             grant_type = \"client_credentials\"\ntoken_url = \"{server}/oauth/token\"\n\
             client_id = \"svc\"\nclient_secret = \"keychain://svc\"\n",
            ),
        WIDE,
        &["login", "svc"],
    );
    t.wait_for("Paste the client secret for 'svc' (not shown):")
        .paste(PASTED_KEY)
        .wait_for("The client secret of 'svc' is in the login keychain now")
        .wait_for_exit()
        .expect_restored_terminal();
    let mut v = t.exit_then_run(&[&["login", "svc"], &["logout", "svc"]]);
    let sent = v.observed.runs[0].oauth_calls.clone();
    v.check(
        "the token endpoint got the client secret",
        sent.len() == 1
            && sent[0].params.get("client_secret").map(String::as_str) == Some(PASTED_KEY),
        format!("{sent:?}"),
    )
    .expect_run_token_grants(0, &["client_credentials"])
    .expect_run_token_grants(1, &[]);
    for run in [0, 1, 2] {
        v.keyed_run(run, "exits", |v| v.expect_exit_code(0));
    }
    v.expect_pasted_keys(&[]).expect_token_store(&[]);
    v.finish();
}

/// Nothing shows that the first paste arrived but the line that says it is
/// tried, so a person pastes again.
#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn secrets_a_second_paste_is_neither_shown_nor_used() {
    const CTRL_C: &str = "\u{3}";
    for (then, exit_code) in [("", 4), (CTRL_C, 130)] {
        let mut t = tui::launch_shell(
            Scenario::pasting_a_key("secrets_a_second_paste_is_neither_shown_nor_used")
                .for_feature("secrets")
                .with_config(NOTHING_CONFIGURED),
            WIDE,
            // What is still to be read after kurama is what a shell would run.
            "trap : INT; $KURAMA preset setup github; code=$?; stty -icanon min 0 time 5; \
             left=$(dd bs=100 count=1 2>/dev/null); stty icanon; \
             test -z \"$left\" || code=99; exit $code",
        );
        t.wait_for(QUESTION)
            .paste(THROTTLED_KEY)
            .wait_for("Trying it at api.github.com ...")
            .wait_for_request(FIRST_READ)
            .expect_no_echo()
            .type_text(&format!("{PASTED_KEY}\r{then}"))
            .wait_for_exit()
            .expect_no_text(PASTED_KEY)
            .expect_restored_terminal();
        let mut v = t.exit();
        v.expect_exit_code(exit_code)
            .expect_api_calls(1, Some(&format!("Bearer {THROTTLED_KEY}")))
            .expect_pasted_keys(&[])
            .expect_no_files_written();
        if then.is_empty() {
            v.expect_error("API_HTTP_ERROR", 4)
                .expect_stderr_contains("the token could not be tried, and nothing was kept")
                .expect_stderr_contains(
                    "hint: run `kurama preset setup github` again, or \
                     `kurama preset setup github --offline` to keep the token without trying it",
                );
        }
        v.finish();
    }
}

#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn secrets_a_key_that_may_not_do_the_first_read_is_kept() {
    // HTTP 403: the provider knows it, which is what a restricted key looks
    // like. Which reads it may do only the person knows.
    let mut t = tui::launch_command(
        Scenario::pasting_a_key("secrets_a_key_that_may_not_do_the_first_read_is_kept")
            .for_feature("secrets")
            .with_config(NOTHING_CONFIGURED),
        WIDE,
        &["preset", "setup", "github"],
    );
    t.wait_for(QUESTION)
        .paste(LIMITED_KEY)
        .wait_for("# complete")
        .expect_text("api.github.com knows the token, which may not do GET /user (HTTP 403)")
        .expect_restored_terminal()
        .expect_pasted_key_is("github", LIMITED_KEY);
    let mut v = t.exit();
    v.expect_exit_code(0)
        .expect_api_calls(1, Some(&format!("Bearer {LIMITED_KEY}")))
        .expect_pasted_keys(&["github"]);
    v.finish();
}

/// `config remove` leaves the key, so a setup finds one of an earlier day.
#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn secrets_a_setup_that_fails_leaves_the_key_that_was_there() {
    let scenario = || {
        Scenario::pasting_a_key("secrets_a_setup_that_fails_leaves_the_key_that_was_there")
            .for_feature("secrets")
            .with_config(NOTHING_CONFIGURED)
            .with_pasted_key("github")
    };
    let args = ["preset", "setup", "github"];
    let replaces = "A token is kept for 'github' already; the one you paste takes its place.";
    // The file cannot be written.
    let mut t = tui::launch_command(scenario(), WIDE, &args);
    t.wait_for(QUESTION).expect_text(replaces);
    let directory = t.config_path().parent().unwrap().to_path_buf();
    let set_mode =
        |mode| std::fs::set_permissions(&directory, std::fs::Permissions::from_mode(mode)).unwrap();
    set_mode(0o500);
    t.paste(LIMITED_KEY).wait_for_exit();
    set_mode(0o700);
    t.expect_pasted_key_is("github", PASTED_KEY);
    let mut v = t.exit();
    v.expect_error("CONFIG_WRITE_FAILED", 1);
    v.finish();
    // Another setup was faster.
    let mut t = tui::launch_command(scenario(), WIDE, &args);
    t.wait_for(QUESTION);
    std::fs::write(t.config_path(), "[onepassword]\nenabled = true\n").unwrap();
    t.paste(LIMITED_KEY)
        .wait_for_exit()
        .expect_pasted_key_is("github", PASTED_KEY);
    let mut v = t.exit();
    v.expect_error("CONFIG_WRITE_FAILED", 1)
        .expect_stderr_contains("was changed by something else");
    v.finish();
    // The new key is the one that is kept.
    let mut t = tui::launch_command(scenario(), WIDE, &args);
    t.wait_for(QUESTION)
        .paste(LIMITED_KEY)
        .wait_for("# complete")
        .expect_pasted_key_is("github", LIMITED_KEY);
    let mut v = t.exit();
    v.expect_exit_code(0);
    v.finish();
}

/// Nothing tried it, or the provider revoked it since: the way out is a login
/// that asks again.
#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn secrets_a_key_refused_in_a_call_is_pasted_again() {
    let config = "[onepassword]\nenabled = false\n\n[auth.own]\nkind = \"token\"\ntoken = \"keychain://own\"\n\n\
                  [api.own]\nbase_url = \"{server}/api\"\n\n\
                  [api.second]\nbase_url = \"https://second.example/v1\"\nauth = \"own\"\n\n\
                  [api.other]\nbase_url = \"https://other.example/v1\"\n";
    let mut t = tui::launch_command(
        Scenario::pasting_a_key("secrets_a_key_refused_in_a_call_is_pasted_again")
            .for_feature("secrets")
            .with_config(config),
        WIDE,
        &["login", "own"],
    );
    t.wait_for("Paste the token for 'own' (not shown):")
        .expect_text(
            "config.toml sends it to 127.0.0.1 ([api.own]) and second.example ([api.second]).",
        )
        .expect_no_text("other.example")
        .paste(REFUSED_KEY)
        .wait_for_exit()
        .expect_restored_terminal();
    let mut v = t.exit_then_run(&[&["api", "own", "/user"]]);
    v.keyed_run(0, "login", |v| v.expect_exit_code(0))
        .keyed_run(1, "a call", |v| {
            v.expect_error("API_HTTP_ERROR", 4).expect_stderr_contains(
                "hint: run `kurama login own --force` in a terminal and paste another key: the one that is kept was refused",
            )
        });
    v.finish();
}
