//! Runtime verification scenarios of `kurama login` for a source whose key a person pastes: which key it asks for, where it says that key goes, and which one is kept afterwards.
//! `tests/scenarios/main.rs` holds the naming rule and what each scenario writes.

use super::pasted_key::exit_99_when_typed_text_is_left;
use crate::support::tui::{self, Key};
use crate::support::{ApiFake, LIMITED_KEY, OAuthFake, PASTED_KEY, REFUSED_KEY, Scenario};

/// A token of `own`, which one `[api.*]` sends to the fake server.
const OWN: &str = "[onepassword]\nenabled = false\n\n[auth.own]\nkind = \"token\"\ntoken = \"keychain://own\"\n\n\
                   [api.own]\nbase_url = \"{server}/api\"\nauth = \"own\"\n";

const SVC: &str = "[onepassword]\nenabled = false\n\n[auth.svc]\nkind = \"oauth\"\n\
                   grant_type = \"client_credentials\"\ntoken_url = \"{server}/oauth/token\"\n\
                   client_id = \"svc\"\nclient_secret = \"keychain://svc\"\n";

/// Wide enough that no line of the question breaks.
const WIDE: tui::Size = tui::Size {
    cols: 300,
    rows: 50,
};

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
    t.wait_for("Paste the client secret for 'svc' (not shown) and press Enter:")
        .paste_key(PASTED_KEY)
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

/// `--force` renews the grant. The person has the client secret at hand when it
/// was changed, and only then.
#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn secrets_a_new_client_secret_is_kept_once_its_grant_worked() {
    let rejected = OAuthFake::Rejected {
        error: "invalid_client",
    };
    for (pasted, server, sent, kept, exit_code) in [
        ("", OAuthFake::Success, PASTED_KEY, PASTED_KEY, 0),
        (LIMITED_KEY, OAuthFake::Success, LIMITED_KEY, LIMITED_KEY, 0),
        (REFUSED_KEY, rejected, REFUSED_KEY, PASTED_KEY, 4),
    ] {
        let mut t = tui::launch_command(
            Scenario::pasting_a_key("secrets_a_new_client_secret_is_kept_once_its_grant_worked")
                .for_feature("secrets")
                .with_config(SVC)
                .oauth(server)
                .with_pasted_key("svc"),
            WIDE,
            &["login", "svc", "--force"],
        );
        t.wait_for(
            "Paste the client secret for 'svc' (not shown) and press Enter, or Enter alone to keep the current one:",
        )
        .expect_text("config.toml sends it to 127.0.0.1.")
        .paste_key(pasted)
        .wait_for_exit()
        .expect_restored_terminal()
        .expect_pasted_key_is("svc", kept);
        let mut v = t.exit();
        let calls = v.observed.runs[0].oauth_calls.clone();
        v.expect_exit_code(exit_code).check(
            "the grant is tried once, with the client secret that was given",
            calls.len() == 1
                && calls[0].params.get("client_secret").map(String::as_str) == Some(sent),
            format!("{calls:?}"),
        );
        if exit_code != 0 {
            v.expect_error("OAUTH_REJECTED", 4)
                .expect_stderr_contains("the client secret you pasted was not kept");
        }
        v.finish();
    }
}

/// A client secret is tried by its grant, and a person who sees nothing happen
/// pastes again.
#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn secrets_a_second_paste_during_the_grant_is_not_shown() {
    let setup = "preset setup zendesk --set client_id=kurama --set subdomain=acme";
    for (command, request) in [
        ("login svc", "/api/oauth/token"),
        (setup, "/api/acme.zendesk.com/oauth/tokens"),
    ] {
        let mut t = tui::launch_shell(
            Scenario::pasting_a_key("secrets_a_second_paste_during_the_grant_is_not_shown")
                .for_feature("secrets")
                .with_config(&SVC.replace("/oauth/token", "/api/oauth/token"))
                // Its answer is no token either.
                .api(ApiFake::Slow),
            WIDE,
            &exit_99_when_typed_text_is_left(command),
        );
        t.wait_for("(not shown) and press Enter:")
            .paste_key(LIMITED_KEY)
            .wait_for_request(request)
            .expect_text("Trying the client secret ...")
            .expect_no_echo()
            .type_text(&format!("{PASTED_KEY}\r"))
            .wait_for_exit()
            .expect_no_text(PASTED_KEY)
            .expect_restored_terminal();
        let mut v = t.exit();
        v.expect_error("OAUTH_FAILED", 1);
        v.finish();
    }
}

/// The start of a key is no key, and it would replace a good one.
#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn secrets_only_enter_gives_a_key() {
    let mut t = tui::launch_command(
        Scenario::pasting_a_key("secrets_only_enter_gives_a_key")
            .for_feature("secrets")
            .with_config(OWN)
            .with_pasted_key("own"),
        WIDE,
        &["login", "own", "--force"],
    );
    let question = "Paste the token for 'own' (not shown) and press Enter, or Enter alone to keep the current one:";
    // A paste of several lines arrives in pieces.
    t.wait_for(question)
        .expect_no_echo()
        .type_text(&format!("\u{1b}[200~{REFUSED_KEY}\r"))
        .type_text(&format!("{LIMITED_KEY}\r\u{1b}[201~\r"))
        .wait_for("That is no token: it is more than one line")
        .wait_until("the question comes again", |screen| {
            screen.matches(question).count() == 2
        })
        .type_text(LIMITED_KEY)
        .key(Key::Ctrl('d'))
        .wait_for_exit()
        .expect_restored_terminal()
        .expect_pasted_key_is("own", PASTED_KEY)
        .expect_no_text(REFUSED_KEY)
        .expect_no_text(LIMITED_KEY);
    let mut v = t.exit();
    v.expect_error("SECRET_UNAVAILABLE", 3)
        .expect_stderr_contains("no key was pasted, and nothing was changed");
    v.finish();
    // Enter alone, where one is there.
    let mut t = tui::launch_command(
        Scenario::pasting_a_key("secrets_only_enter_gives_a_key")
            .for_feature("secrets")
            .with_config(OWN)
            .with_pasted_key("own"),
        WIDE,
        &["login", "own", "--force"],
    );
    t.wait_for(question)
        .key(Key::Enter)
        .wait_for("# The token of 'own' in the login keychain is the one it was")
        .wait_for_exit()
        .expect_restored_terminal()
        .expect_pasted_key_is("own", PASTED_KEY);
    let mut v = t.exit();
    v.expect_exit_code(0).expect_api_calls(0, None);
    v.finish();
}

/// macOS may only need a click for it, so nothing but the command that says so
/// removes or replaces it.
#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn secrets_a_key_that_cannot_be_read_is_not_replaced() {
    let scenario = |config| {
        Scenario::pasting_a_key("secrets_a_key_that_cannot_be_read_is_not_replaced")
            .for_feature("secrets")
            .with_config(config)
            .with_pasted_key("github")
            .with_env("KURAMA_TEST_KEYCHAIN_DENIED", "-25293")
    };
    let mut t = tui::launch_command(
        scenario("[onepassword]\nenabled = false\n"),
        WIDE,
        &["preset", "setup", "github"],
    );
    t.wait_for_exit()
        .expect_restored_terminal()
        .expect_no_text("Paste the token")
        .expect_pasted_key_is("github", PASTED_KEY);
    let config = t.config_file();
    t.check(
        "config.toml is as it was",
        !config.contains("[auth"),
        config,
    );
    let mut v = t.exit_then_run(&[&["logout", "github"]]);
    v.keyed_run(0, "setup", |v| {
        v.expect_error("SECRET_UNAVAILABLE", 3)
            .expect_stderr_contains(
                "the key of 'github' is in the login keychain and cannot be read",
            )
            .expect_stderr_contains("`kurama logout github`")
    })
    .keyed_run(1, "the way out of the hint", |v| v.expect_exit_code(0));
    v.expect_pasted_keys(&[]);
    v.finish();
    let mut t = tui::launch_command(
        scenario("[auth.github]\nkind = \"token\"\ntoken = \"keychain://github\"\n"),
        WIDE,
        &["login", "github", "--force"],
    );
    t.wait_for("Paste the token for 'github' (not shown) and press Enter:")
        .paste_key(LIMITED_KEY)
        .wait_for_exit()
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
    t.wait_for("Paste the token for 'own' (not shown) and press Enter:")
        .expect_text(
            "config.toml sends it to 127.0.0.1 ([api.own]) and second.example ([api.second]).",
        )
        .expect_no_text("other.example")
        .paste_key(REFUSED_KEY)
        .wait_for_exit()
        .expect_restored_terminal();
    let mut v = t.exit_then_run(&[&["api", "own", "/user"]]);
    v.keyed_run(0, "login", |v| v.expect_exit_code(0))
        .keyed_run(1, "a call", |v| {
            v.expect_error("API_HTTP_ERROR", 4).expect_stderr_contains(
                "hint: run `kurama login own --force` in a terminal and paste another key: this one was refused",
            )
        });
    v.finish();
}
