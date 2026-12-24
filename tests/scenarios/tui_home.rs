//! Runtime verification scenarios of the home screen's one list: what it
//! holds, how it is filtered and searched, and what Enter leads to.
//! `tests/scenarios/main.rs` holds the naming rule and what each scenario
//! writes.

use crate::support::tui::{self, Key};
use crate::support::{
    AWS_CONFIG, OAuthFake, PASTED_KEY, STORED_ACCESS_TOKEN, Scenario, StsCallExpect,
    stored_token_json,
};

/// Every provider the catalog can connect.
const PROVIDERS: [&str; 15] = [
    "github",
    "github-oauth",
    "google-sheets",
    "google-docs",
    "google-drive",
    "linear",
    "linear-oauth",
    "elevenlabs",
    "openai",
    "slack",
    "contentful",
    "fireworks",
    "jira",
    "zendesk",
    "backlog",
];

#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn tui_home_with_nothing_configured_lists_what_to_connect() {
    // The first screen of a person who configured nothing: what can be
    // connected, each once and all of it at 80x24, and one Enter starts it.
    let mut t = tui::launch(
        Scenario::tui("tui_home_with_nothing_configured_lists_what_to_connect")
            .without_aws_files()
            .with_config("[onepassword]\nenabled = false\n")
            .with_token_store(),
        tui::SMALL,
    );
    t.wait_for("Nothing is connected yet. Choose one, then Enter")
        .expect_row_with(&["▸", "+", "aws", "AWS roles"])
        .expect_footer_contains("Enter connect")
        .snapshot("home");
    let shown = t.home_rows();
    let offered = PROVIDERS.map(|provider| format!("api {provider}"));
    t.check(
        "AWS, then every provider once",
        shown[0] == "aws aws" && shown[1..] == offered,
        format!("{shown:?}"),
    )
    .key(Key::Enter)
    .wait_for("aws configure")
    .expect_text("role_arn = arn:aws:iam::")
    .snapshot("aws")
    .key(Key::Esc)
    .key(Key::Down)
    .expect_row_with(&["▸", "+", "api", "github", "GitHub REST API"])
    .expect_footer_contains("Enter connect")
    .key(Key::Enter)
    .wait_for("Paste the token")
    .expect_text("Connect github")
    .snapshot("github")
    .key(Key::Esc)
    .wait_for("Nothing is connected yet")
    .expect_row_with(&["▸", "+", "api", "github"])
    // A kind with nothing in it says what to do as well.
    .key(Key::Char('3'))
    .wait_for("APIs (0)  + 15 to connect")
    .expect_row_with(&["▸", "+", "api", "github"])
    .key(Key::Char('2'))
    .wait_for("Auth sources (0)")
    .expect_text("a lists them")
    .snapshot("auth");
    let mut v = t.quit();
    v.expect_exit_code(0)
        .expect_sts_actions(&[])
        .expect_op_calls(0)
        .expect_token_grants(&[])
        .expect_no_files_written();
    v.finish();
}

/// One of every kind: an API with its login, a source without an API, a
/// database, a data workspace and an S3 connection.
const EVERY_KIND_CONFIG: &str = concat!(
    "[auth.github]\nkind = \"oauth\"\ngrant_type = \"authorization_code\"\n",
    "auth_url = \"{server}/oauth/authorize\"\ntoken_url = \"{server}/oauth/token\"\n",
    "client_id = \"gh-client\"\n\n",
    "[api.github]\nbase_url = \"{server}/api\"\nauth = \"github\"\n",
    "openapi = \"{fixtures}/petstore.json\"\n\n",
    "[auth.deploy]\nkind = \"token\"\ntoken = \"op://Agent/deploy/credential\"\n\n",
    "[db.app]\nengine = \"sqlite\"\npath = \"",
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/db/app.sqlite3\"\n\n",
    "[data.events]\nroot_dir = \"",
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/data\"\n",
    "[[data.events.sources]]\nname = \"events\"\npath = \"events.jsonl\"\n\n",
    "[s3.assets]\naws_profile = \"dev\"\n",
);

#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn tui_home_lists_every_kind_in_one_list() {
    // What there is comes first and what can be connected after it. The
    // source of an API is its login, not a row. A kind and a search narrow
    // the same list, and the way back from an explorer keeps both.
    let mut t = tui::launch(
        Scenario::tui("tui_home_lists_every_kind_in_one_list")
            .with_files_here()
            .with_extra_config(EVERY_KIND_CONFIG)
            .with_stored_token(
                "github",
                &stored_token_json(STORED_ACCESS_TOKEN, 3600, false),
            ),
        tui::STANDARD,
    );
    t.wait_for("What you can use (11)  + 13 to connect")
        .expect_row_with(&["▸", "aws", "default"])
        .expect_row_with(&["api", "github", "ready ("])
        .expect_footer_contains("Enter use its keys")
        .snapshot("all");
    let shown = t.home_rows();
    let mine = [
        "aws default",
        "aws dev",
        "aws ops-mfa",
        "api github",
        "auth deploy",
        "db app",
        "data events",
        "s3 assets",
        "db ./app.sqlite3",
        "data ./orders.csv",
        "data ./q4",
    ];
    t.check(
        "one list in the order of the kinds, the files found here last",
        shown[..mine.len()] == mine && shown[mine.len()] == "api google-sheets",
        format!("{shown:?}"),
    )
    .key(Key::Char('2'))
    .wait_for("Auth sources (2)")
    .expect_row_with(&["▸", "auth", "deploy"])
    .expect_row_with(&["auth", "github", "ready ("])
    // What kurama does not know it does not say, but in the details.
    .expect_text("Token       not_checked")
    .key(Key::Char('4'))
    .wait_for("Databases (2)")
    .key(Key::Char('/'))
    .type_text("sqlite")
    .wait_for("Found 1 of 2  /sqlite_")
    .key(Key::Enter)
    .expect_row_with(&["▸", "db", "./app.sqlite3"])
    .expect_footer_contains("Enter open")
    .key(Key::Enter)
    .wait_for("Tables (")
    .key(Key::Char('q'))
    .wait_for("Found 1 of 2  /sqlite ")
    .expect_row_with(&["▸", "db", "./app.sqlite3"])
    // The row stays the selected one when the rest is back.
    .key(Key::Esc)
    .wait_for("Databases (2)")
    .expect_row_with(&["▸", "db", "./app.sqlite3"])
    .key(Key::Char('0'))
    .wait_for("What you can use (11)")
    .expect_row_with(&["▸", "db", "./app.sqlite3"])
    // A provider that is connected can be connected for a second account.
    .key(Key::Char('a'))
    .wait_for("Go to or run")
    .type_text("github")
    .wait_for("▸ kurama   connect github ")
    .key(Key::Esc);
    let mut v = t.quit();
    v.expect_exit_code(0)
        .expect_sts_actions(&[])
        .expect_op_calls(0)
        .expect_token_grants(&[]);
    let calls = v.observed.last().api_calls.len();
    v.check("no API call", calls == 0, format!("{calls} calls"));
    v.finish();
}

/// Two APIs whose source needs a login in the browser, one without a
/// description, and one whose login cannot work.
const SIGNED_OUT_CONFIG: &str = "\
[auth.github]
kind = \"oauth\"
grant_type = \"authorization_code\"
auth_url = \"{server}/oauth/authorize\"
token_url = \"{server}/oauth/token\"
client_id = \"gh-client\"

[api.github]
base_url = \"{server}/api\"
openapi = \"{fixtures}/petstore.json\"

[auth.notes]
kind = \"oauth\"
grant_type = \"authorization_code\"
auth_url = \"{server}/oauth/authorize\"
token_url = \"{server}/oauth/token\"
client_id = \"notes-client\"

[api.notes]
base_url = \"{server}/api\"

[auth.zeta]
kind = \"oauth\"
grant_type = \"authorization_code\"
auth_url = \"{server}/oauth/authorize\"
token_url = \"{server}/oauth/token\"
client_id = \"zeta-client\"
client_secret = \"aws-ssm://nobody/zeta/client-secret\"

[api.zeta]
base_url = \"{server}/api\"
openapi = \"{fixtures}/petstore.json\"
";

#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn tui_enter_on_an_api_signs_in_first() {
    // Enter on an API nobody signed in to: the login opens the browser, and
    // the explorer opens after it. One without a description says how to
    // call it instead, and a login that fails opens nothing.
    let mut t = tui::launch(
        Scenario::tui("tui_enter_on_an_api_signs_in_first")
            .with_fake_browser()
            .with_token_store()
            .with_extra_config(SIGNED_OUT_CONFIG),
        tui::STANDARD,
    );
    t.wait_for("What you can use (6)")
        .key(Key::Char('3'))
        .wait_for("APIs (3)")
        .expect_row_with(&["▸", "api", "github", "needs login"])
        .expect_text("Next        Enter logs in, then explores it")
        .expect_footer_contains("Enter log in and explore")
        .snapshot("signed-out")
        .key(Key::Enter)
        .wait_for("鞍馬 kurama api")
        .wait_for("Operations (5)")
        .key(Key::Char('q'))
        .wait_for("APIs (3)")
        .expect_row_with(&["▸", "api", "github", "ready ("])
        .expect_footer_contains("Enter explore")
        .snapshot("signed-in")
        .key(Key::Down)
        .expect_row_with(&["▸", "api", "notes", "needs login"])
        .key(Key::Enter)
        .wait_for("Call it: kurama api notes /<path>")
        .expect_row_with(&["▸", "api", "notes", "ready ("])
        .snapshot("how-to-call")
        .key(Key::Esc)
        .key(Key::Down)
        .expect_row_with(&["▸", "api", "zeta", "needs login"])
        .key(Key::Enter)
        .wait_for("PROFILE_NOT_FOUND")
        .expect_no_text("鞍馬 kurama api")
        .snapshot("failed")
        .key(Key::Esc)
        .expect_row_with(&["▸", "api", "zeta", "needs login"]);
    let mut v = t.quit();
    v.expect_exit_code(0)
        .expect_sts_actions(&[])
        .expect_token_grants(&["authorization_code", "authorization_code"]);
    let opened = v.observed.last().open_calls.clone();
    v.check(
        "one page in the browser for each login that could start",
        opened.len() == 2
            && opened[0].contains("client_id=gh-client")
            && opened[1].contains("client_id=notes-client"),
        format!("{opened:?}"),
    );
    v.finish();
}

const DEVICE_CONFIG: &str = "\
[auth.github]
kind = \"oauth\"
grant_type = \"device_code\"
device_auth_url = \"{server}/oauth/device\"
token_url = \"{server}/oauth/token\"
client_id = \"device-client\"

[api.github]
base_url = \"{server}/api\"
openapi = \"{fixtures}/petstore.json\"
";

#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn tui_ctrl_c_gives_up_a_login_and_keeps_the_list() {
    // Nobody approves the login, which would wait for minutes. It names the
    // key that ends it, and the list is back with nothing opened.
    let mut t = tui::launch(
        Scenario::tui("tui_ctrl_c_gives_up_a_login_and_keeps_the_list")
            .with_fake_browser()
            .with_token_store()
            .with_extra_config(DEVICE_CONFIG)
            .oauth(OAuthFake::DevicePending {
                expires_in: 300,
                interval: 60,
            }),
        tui::STANDARD,
    );
    t.wait_for("What you can use (4)")
        .key(Key::Char('3'))
        .wait_for("APIs (1)");
    for _ in 0..2 {
        t.key(Key::Enter)
            .wait_for("Ctrl-C to give up")
            .expect_restored_terminal()
            .key(Key::Ctrl('c'))
            .wait_for("Stopped with Ctrl-C")
            .wait_for("APIs (1)")
            .expect_row_with(&["▸", "api", "github", "needs login"])
            .expect_footer_contains("Enter log in and explore");
    }
    let mut v = t.quit();
    v.expect_exit_code(0)
        .expect_sts_actions(&[])
        .expect_token_grants(&[]);
    v.finish();
}

/// A pasted key of a Mac this configuration was copied to.
const PASTED_CONFIG: &str = "\
[onepassword]
enabled = false

[auth.example]
kind = \"token\"
token = \"keychain://example\"

[api.example]
base_url = \"{server}/api\"
auth = \"example\"
openapi = \"{fixtures}/petstore.json\"
";

#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn tui_ctrl_c_gives_up_a_key_and_keeps_the_list() {
    // What reads the key at the terminal is gone with the question: the next
    // key is the list's, and what was typed of the other one is nobody's.
    let mut t = tui::launch(
        Scenario::pasting_a_key("tui_ctrl_c_gives_up_a_key_and_keeps_the_list")
            .with_config(PASTED_CONFIG),
        tui::STANDARD,
    );
    t.wait_for("What you can use (1)");
    for _ in 0..2 {
        t.expect_row_with(&["▸", "api", "example", "needs a key"])
            .expect_footer_contains("Enter paste the key and explore")
            .key(Key::Enter)
            .wait_for("Paste the token for 'example' (not shown) and press Enter:")
            .expect_no_echo()
            .type_text("half-of-a-key")
            .key(Key::Ctrl('c'))
            .wait_for("Stopped with Ctrl-C")
            .key(Key::Char('/'))
            .type_text("exam")
            .wait_for("/exam_")
            .key(Key::Esc)
            .wait_for("What you can use (1)");
    }
    t.key(Key::Enter)
        .wait_for("Paste the token for 'example' (not shown) and press Enter:")
        .type_text(&format!("{PASTED_KEY}\r"))
        .wait_for("鞍馬 kurama api")
        .wait_for("Operations (5)")
        .key(Key::Char('q'))
        .wait_for("What you can use (1)")
        .expect_row_with(&["▸", "api", "example", "ready"])
        .expect_footer_contains("Enter explore")
        .key(Key::Char('q'))
        .wait_for_exit()
        .expect_restored_terminal();
    let mut v = t.exit();
    v.expect_exit_code(0)
        .expect_pasted_keys(&["example"])
        .expect_files_written(&["pasted-keys.json"]);
    v.finish();
}

#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn tui_home_finds_the_profile_added_beside_it() {
    // The box of the `aws` row says what to run in another terminal. The
    // profile that made is selected once the box is closed.
    let mut t = tui::launch(
        Scenario::tui("tui_home_finds_the_profile_added_beside_it")
            .without_aws_files()
            .with_config("[onepassword]\nenabled = false\n"),
        tui::SMALL,
    );
    t.wait_for("Nothing is connected yet.")
        .key(Key::Enter)
        .wait_for("aws configure")
        .expect_text("the list is read again")
        .snapshot("box")
        .write_home_file(
            ".aws/credentials",
            "[default]\naws_access_key_id = AKIAADDED\naws_secret_access_key = added\n",
        )
        .key(Key::Esc)
        .wait_for("What you can use (1)  + 15 to connect")
        .expect_row_with(&["▸", "aws", "default", "ready"])
        .expect_footer_contains("Enter use its keys")
        .expect_no_text("o console")
        .snapshot("found");
    let mut v = t.quit();
    v.expect_exit_code(0)
        .expect_sts_actions(&[])
        .expect_op_calls(0);
    v.finish();
}

#[test]
// The federation endpoint is the fake only in a `test-fakes` build.
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn tui_home_moves_the_selection_only_for_a_person() {
    // What a search found stays selected without it, a mode is switched where
    // the person is, and the rows that are read again after a console opened
    // move nothing, whatever tab is on screen meanwhile.
    let mut t = tui::launch(
        Scenario::tui("tui_home_moves_the_selection_only_for_a_person").with_fake_browser(),
        tui::STANDARD,
    );
    t.wait_for("What you can use (3)")
        .expect_row_with(&["▸", "aws", "default"])
        .key(Key::Char('/'))
        .type_text("aws dev")
        .key(Key::Enter)
        .wait_for("Found 1 of 18  /aws dev ")
        .key(Key::Ctrl('k'))
        .wait_for("Go to or run")
        .type_text("readonly mode")
        .key(Key::Enter)
        .wait_for("Found 1 of 18  /aws dev ")
        .expect_row_with(&["▸", "aws", "dev"])
        .key(Key::Esc)
        .wait_for("What you can use (3)")
        .expect_row_with(&["▸", "aws", "dev"])
        // Only those rows have it. The notice of the console is gone with the
        // next key, which may be the `3`.
        .write_home_file(
            ".aws/config",
            format!("{AWS_CONFIG}\n[profile added]\nregion = us-east-1\n"),
        )
        .key(Key::Char('o'))
        .key(Key::Char('3'))
        .wait_for("APIs (0)")
        .key(Key::Char('1'))
        .wait_for("AWS profiles (4)")
        .expect_row_with(&["▸", "aws", "dev"]);
    let mut v = t.quit();
    // The mode was on: the console is a read-only one.
    let assume = StsCallExpect {
        action: Some("AssumeRole".into()),
        role_arn: Some("arn:aws:iam::123456789012:role/Dev".into()),
        policy_arns: Some(vec!["arn:aws:iam::aws:policy/ReadOnlyAccess".into()]),
        ..Default::default()
    };
    v.expect_exit_code(0).expect_sts_calls(&[assume]);
    v.finish();
}

#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn tui_home_keeps_the_profiles_it_cannot_read_again() {
    // An editor leaves `~/.aws/config` unreadable while kurama is open: the
    // reload says so, and nothing goes away under the person.
    let mut t = tui::launch(
        Scenario::tui("tui_home_keeps_the_profiles_it_cannot_read_again")
            .with_extra_config("[api.internal]\nbase_url = \"{server}/api\"\n"),
        tui::STANDARD,
    );
    t.wait_for("What you can use (4)")
        .key(Key::Char('/'))
        .type_text("internal")
        .key(Key::Enter)
        .key(Key::Enter)
        .wait_for("Call it: kurama api internal")
        .write_home_file(".aws/config", b"[profile \xff]\n")
        .key(Key::Esc)
        .wait_for("Failed to load profiles")
        .key(Key::Enter)
        .wait_until("the box is closed", |screen| {
            !screen.contains("Failed to load")
        })
        .expect_row_with(&["▸", "api", "internal"])
        .key(Key::Esc)
        .wait_for("What you can use (4)")
        .expect_row_with(&["aws", "dev", "ready"]);
    let mut v = t.quit();
    v.expect_exit_code(0).expect_sts_actions(&[]);
    v.finish();
}

#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn tui_home_lets_claude_code_read_with_what_is_connected() {
    // Claude Code is on this machine and does not know kurama: one row says
    // what it gets and what it may do, Enter adds the Skill, and the row is gone.
    let mut t = tui::launch(
        Scenario::tui("tui_home_lets_claude_code_read_with_what_is_connected")
            .with_home_file(".claude/settings.json", "{}\n"),
        tui::STANDARD,
    );
    t.wait_for("app  claude-code")
        .key(Key::Char('/'))
        .type_text("claude")
        .key(Key::Enter)
        .expect_row_with(&["▸", "+", "app", "claude-code", "let it read with kurama"])
        .expect_text("~/.claude/skills/kurama/SKILL.md")
        .expect_text("--confirm")
        .expect_footer_contains("Enter let it read")
        .snapshot("row")
        .key(Key::Enter)
        .wait_for("from its next session on")
        .snapshot("added")
        .key(Key::Esc)
        .key(Key::Esc)
        .wait_until("the row is gone", |screen| {
            screen.contains("dev") && !screen.contains("claude-code")
        });
    let mut v = t.quit();
    v.expect_exit_code(0)
        .expect_op_calls(0)
        .expect_sts_actions(&[])
        .expect_files_written(&["home/.claude/skills/kurama/SKILL.md"]);
    v.finish();
}

#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn tui_home_adds_nothing_for_claude_code_without_enter() {
    let mut t = tui::launch(
        Scenario::tui("tui_home_adds_nothing_for_claude_code_without_enter")
            .with_home_file(".claude/settings.json", "{}\n"),
        tui::STANDARD,
    );
    t.wait_for("app  claude-code")
        .key(Key::Char('/'))
        .type_text("claude")
        .key(Key::Enter)
        .expect_row_with(&["▸", "+", "app", "claude-code"])
        .key(Key::Esc);
    let mut v = t.quit();
    v.expect_exit_code(0).expect_no_files_written();
    v.finish();
}
