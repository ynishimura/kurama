//! Runtime verification scenarios of when macOS asks for a keychain entry
//! this build may not read yet, as after an upgrade: never for a list, and
//! once for the entry that is used.

use crate::support::tui::{self, Key, Size};
use crate::support::{OnePassword, STORED_ACCESS_TOKEN, Scenario, stored_token_json};

const SESSION: &str = "kurama-session/arn:aws:iam::123456789012:mfa/agent";
const TOKEN: &str = "kurama-token/github";
const KEY: &str = "kurama-secret/own";

const CONFIG: &str = "\
[auth.github]
kind = \"oauth\"
grant_type = \"authorization_code\"
auth_url = \"{server}/oauth/authorize\"
token_url = \"{server}/oauth/token\"
client_id = \"gh-client\"

[api.github]
base_url = \"{server}/api\"
openapi = \"{fixtures}/petstore.json\"

[auth.own]
kind = \"token\"
token = \"keychain://own\"
";

/// One entry of each kind, none of which this build may read yet: the MFA
/// session `login` stores first, a token and a pasted key.
pub fn upgraded(id: &'static str) -> Scenario {
    Scenario::tui(id)
        .onepassword(OnePassword::Enabled)
        .with_session_cache()
        .with_extra_config(CONFIG)
        .with_stored_token(
            "github",
            &stored_token_json(STORED_ACCESS_TOKEN, 7200, false),
        )
        .with_pasted_key("own")
        .with_keychain_that_asks()
        .then_run(&["login", "ops-mfa"])
}

#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn tui_home_asks_for_a_keychain_entry_only_when_it_is_used() {
    let asks = "stored, macOS asks";
    let mut t = tui::launch(
        upgraded("tui_home_asks_for_a_keychain_entry_only_when_it_is_used").with_env_script(),
        tui::STANDARD,
    );
    t.wait_for("What you can use (5)")
        .expect_row_with(&["aws", "ops-mfa", asks])
        .expect_row_with(&["api", "github", asks])
        .expect_row_with(&["auth", "own", asks])
        .expect_keychain_dialogs(&[])
        .snapshot("listed")
        .key(Key::Char('3'))
        .expect_row_with(&["▸", "api", "github", asks])
        .expect_text("Next        Enter reads the stored login (macOS")
        .expect_text("asks first: choose Always Allow), then")
        .key(Key::Enter)
        .wait_for("鞍馬 kurama api")
        .expect_keychain_dialogs(&[TOKEN])
        .key(Key::Char('q'))
        .wait_for("APIs (1)")
        .expect_row_with(&["▸", "api", "github", "ready ("])
        .key(Key::Char('1'))
        .key(Key::End)
        .expect_row_with(&["▸", "aws", "ops-mfa", asks])
        .key(Key::Enter)
        .wait_for("┏ Success ")
        .key(Key::Esc)
        .wait_until("the row has its end again", |screen| {
            let mut rows = screen.lines().filter(|line| line.contains("ops-mfa"));
            rows.any(|row| row.contains("ready ("))
        })
        .key(Key::Char('2'))
        .key(Key::End)
        .expect_row_with(&["▸", "auth", "own", asks])
        .key(Key::Enter)
        .wait_until("the key is there", |screen| {
            let mut rows = screen.lines().filter(|line| line.contains("own"));
            rows.any(|row| row.contains("ready") && !row.contains(asks))
        })
        .expect_keychain_dialogs(&[TOKEN, SESSION, KEY]);
    let mut v = t.quit();
    v.expect_exit_code(0)
        .expect_sts_actions(&["AssumeRole"])
        .expect_token_grants(&[])
        .expect_op_calls(0);
    v.finish();
}

#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn status_asks_for_no_keychain_entry_in_a_terminal() {
    // `kurama status` and `--ready` list the same entries; the JSON is the
    // case `status_tells_a_stored_entry_from_no_login`.
    for (args, says) in [
        (
            &["status"][..],
            "# stored, macOS asks: the keychain has the entry",
        ),
        (
            &["status", "--ready"],
            "macOS asks a person before this build of kurama reads the stored token",
        ),
    ] {
        let id = "status_asks_for_no_keychain_entry_in_a_terminal";
        let size = Size {
            cols: 240,
            rows: 40,
        };
        let mut t = tui::launch_command(upgraded(id).for_feature("status"), size, args);
        t.wait_for_exit()
            .expect_keychain_dialogs(&[])
            .expect_row_with(&["ops-mfa"])
            .expect_text(says)
            .expect_no_text("unreadable");
        let mut v = t.exit();
        v.expect_exit_code(0).expect_sts_actions(&[]);
        v.finish();
    }
}
