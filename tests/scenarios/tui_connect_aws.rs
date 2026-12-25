//! Runtime verification scenarios of the dialog that connects AWS on the home
//! screen: from the start URL of an IAM Identity Center to roles in the list.
//! `tests/scenarios/main.rs` holds the naming rule and what each scenario
//! writes.

use std::os::unix::fs::PermissionsExt;

use crate::support::RESULT_ACCESS_KEY;
use crate::support::identity_center::{Company, SSO_USER_CODE, new_machine, paths};
use crate::support::tui::{self, Key};

const REGISTER: &str = "/client/register";
const DEVICE: &str = "/device_authorization";
const TOKEN: &str = "/token";
const ACCOUNTS: &str = "/assignment/accounts";
const ROLES: &str = "/assignment/roles";
const NEXT: Key = Key::Enter;
const SAVE: Key = Key::Ctrl('s');

#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn tui_connects_aws_from_a_start_url() {
    // From nothing to an exported role: the URL as it is copied, the browser,
    // and no question about the one role there is.
    let mut t = tui::launch(new_machine("tui_connects_aws_from_a_start_url"), tui::SMALL);
    t.wait_for("Nothing is connected yet.")
        .expect_row_with(&["▸", "+", "aws"])
        .expect_footer_contains("Enter connect")
        .key(Key::Enter)
        .wait_for("What is the start URL of your company's IAM Identity Center?")
        // The other way is on the same screen.
        .expect_text("With access keys instead")
        .expect_text("aws configure")
        .snapshot("question")
        // The line end that comes with a copied line answers nothing.
        .paste_text(" ssoins-7223abcdefgh.portal.eu-west-1.app.aws/#/ \n")
        .expect_text("> ssoins-7223abcdefgh.portal.eu-west-1.app.aws/#/")
        .key(NEXT)
        .wait_for("Ctrl-S writes this to")
        .expect_text("sso_start_url = https://ssoins-7223abcdefgh.portal.eu-west-1.app.aws")
        .expect_text("[profile acme-prod-reader]")
        .expect_text("sso_account_id = 111122223333")
        .expect_footer_contains("^S write it  Esc back")
        .snapshot("preview");
    let before = t.home_file(".aws/config");
    t.check("the preview wrote nothing", before.is_empty(), before)
        .key(SAVE)
        .wait_for("What you can use (1)")
        .expect_row_with(&["▸", "aws", "acme-prod-reader", "ready ("])
        .expect_text("Saved. Enter")
        .snapshot("added");
    let written = t.home_file(".aws/config");
    let expected = "\
[sso-session ssoins-7223abcdefgh]
sso_start_url = https://ssoins-7223abcdefgh.portal.eu-west-1.app.aws
sso_region = eu-west-1
sso_registration_scopes = sso:account:access

[profile acme-prod-reader]
sso_session = ssoins-7223abcdefgh
sso_account_id = 111122223333
sso_role_name = Reader
region = eu-west-1
";
    t.check(
        "the file is what `aws configure sso` writes",
        written == expected,
        written.clone(),
    )
    .key(Key::Enter)
    .wait_for("┏ Success ")
    .expect_text(&format!("Access key  {RESULT_ACCESS_KEY}"))
    .key(Key::Enter);
    let modes = [(".aws", 0o700), (".aws/config", 0o600)].map(|(path, expected)| {
        let mode = std::fs::metadata(t.home_path(path)).unwrap().permissions();
        (mode.mode() & 0o777, expected)
    });
    t.check(
        "the file and its directory are the person's alone",
        modes.iter().all(|(mode, expected)| mode == expected),
        format!("{modes:?}"),
    );
    let mut v = t.exit();
    v.expect_exit_code(0)
        .expect_oauth_paths(&[REGISTER, TOKEN, ACCOUNTS, ROLES])
        .expect_open_calls_containing(&[&["https://oidc.eu-west-1.amazonaws.com/authorize?"]])
        .expect_sts_actions(&[])
        .expect_op_calls(0)
        .expect_env_script_exports(&["AWS_ACCESS_KEY_ID", "AWS_SESSION_TOKEN", "KURAMA_AWS"]);
    v.finish();
}

#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn tui_connect_aws_asks_for_a_region_again_that_gave_no_login() {
    // A classic start URL does not say its region, and only asking there says
    // that it was the wrong one. No other region is tried unasked.
    let mut t = tui::launch(
        new_machine("tui_connect_aws_asks_for_a_region_again_that_gave_no_login").with_company(
            Company {
                wrong_regions: 1,
                ..Company::default()
            },
        ),
        tui::SMALL,
    );
    t.wait_for("Nothing is connected yet.")
        .key(Key::Enter)
        .wait_for("What is the start URL")
        .type_text("https://corp.example.com/start")
        .key(NEXT)
        .wait_for("This is not the start URL of an IAM Identity Center")
        .key(Key::Ctrl('u'))
        .type_text("https://corp.awsapps.com/start#/")
        .key(NEXT)
        .wait_for("Which region is this IAM Identity Center in?")
        .expect_text("SSO  ")
        .type_text("us-east-1")
        .key(NEXT)
        .wait_for("no login: ")
        .expect_text("Which region is this IAM Identity Center in?")
        .expect_text("> us-east-1")
        .snapshot("refused");
    let written = t.home_file(".aws/config");
    t.check("nothing was written", written.is_empty(), written)
        .key(Key::Ctrl('u'))
        .type_text("eu-west-1")
        .key(NEXT)
        .wait_for("Ctrl-S writes this to")
        .expect_text("[sso-session corp]")
        .expect_text("sso_region = eu-west-1")
        .key(SAVE)
        .expect_row_with(&["▸", "aws", "acme-prod-reader", "ready ("]);
    let mut v = t.quit();
    v.expect_exit_code(0)
        .expect_oauth_paths(&[REGISTER, REGISTER, TOKEN, ACCOUNTS, ROLES])
        .expect_open_calls_containing(&[&["https://oidc.eu-west-1.amazonaws.com/authorize?"]]);
    v.finish();
}

/// What a person with dotfiles has: comments, a region of their own, a session
/// of the same start URL under a name of its own, a profile one of the new names
/// would take, and no line break at the end.
const THERE: &str = "\
# mine
[default]
region = ap-northeast-1

[profile prod-admin]
region = us-west-2   # elsewhere

[sso-session work]
sso_start_url = https://corp.awsapps.com/start/
sso_region = eu-west-1
# the end";

#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn tui_connect_aws_adds_the_marked_roles_to_the_file_that_is_there() {
    // More accounts and roles than one answer holds, and names nobody of the
    // company vouches for: one has a line of the file and a sequence of the
    // terminal in it.
    let company = Company {
        accounts: &[
            ("111122223333", "Prod", &["Admin", "Billing", "Reader"]),
            (
                "444455556666",
                "Sand\u{1b}[31mbox\n[profile evil]\ncredential_process = evil",
                &["Reader", "Reader]\ncredential_process = evil"],
            ),
            ("777788889999", "Test", &["Reader"]),
        ],
        ..Company::default()
    };
    let mut t = tui::launch(
        new_machine("tui_connect_aws_adds_the_marked_roles_to_the_file_that_is_there")
            .with_home_file(".dotfiles/aws-config", THERE)
            .with_home_link(".aws/config", "../.dotfiles/aws-config")
            .with_company(company),
        tui::SMALL,
    );
    t.wait_for("What you can use (2)")
        .key(Key::Char('a'))
        .wait_for("connect aws")
        .key(Key::Enter)
        .wait_for("What is the start URL")
        // The session that is there knows the region.
        .type_text("corp.awsapps.com/start")
        .key(NEXT)
        .wait_for("5 of 5 roles")
        .expect_row_with(&["▸", "[ ]", "Prod / Admin", "111122223333"])
        .expect_row_with(&["[ ]", "Prod / Reader", "111122223333"])
        .expect_row_with(&["[ ]", "Test / Reader", "777788889999"])
        .expect_row_with(&["444455556666"])
        .key(Key::Tab)
        .expect_row_with(&["▸", "[x]", "Prod / Admin"])
        // A space is one of the search.
        .type_text("evil reader")
        .wait_for("1 of 5 roles")
        .key(Key::Tab)
        .expect_row_with(&["▸", "[x]", "444455556666"])
        .snapshot("marked")
        .key(NEXT)
        .wait_for("Ctrl-S writes this to")
        .expect_text("[profile prod-admin-2]")
        .expect_text("sso_session = work")
        .expect_no_text("[sso-session")
        .snapshot("preview")
        .key(SAVE)
        .wait_for("What you can use (4)")
        .expect_row_with(&["▸", "aws", "prod-admin-2", "ready ("]);
    let written = t.home_file(".dotfiles/aws-config");
    let evil = "sand-31mbox-profile-evil-credential-process-evil-reader";
    let section = |name: &str, account: &str, role: &str| {
        format!(
            "[profile {name}]\nsso_session = work\nsso_account_id = {account}\n\
             sso_role_name = {role}\nregion = ap-northeast-1\n"
        )
    };
    let expected = [
        THERE,
        "\n\n",
        &section("prod-admin-2", "111122223333", "Admin"),
        "\n",
        &section(evil, "444455556666", "Reader"),
    ];
    t.check(
        "a profile for each marked role follows what the file had",
        written == expected.concat(),
        written.clone(),
    );
    let link = std::fs::read_link(t.home_path(".aws/config"));
    t.check(
        "the link of the dotfiles is still one",
        link.is_ok(),
        format!("{link:?}"),
    );
    let mut v = t.quit();
    v.expect_exit_code(0).expect_oauth_paths(&[
        REGISTER, TOKEN, ACCOUNTS, ACCOUNTS, ROLES, ROLES, ROLES, ROLES,
    ]);
    v.finish();
}

#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn tui_connect_aws_does_not_write_over_a_change_beside_it() {
    let mut t = tui::launch(
        new_machine("tui_connect_aws_does_not_write_over_a_change_beside_it")
            .with_home_file(".aws/config", THERE),
        tui::SMALL,
    );
    let changed = "# written in another terminal\n";
    t.wait_for("What you can use (2)")
        .key(Key::Ctrl('k'))
        .type_text("connect aws")
        .key(Key::Enter)
        .wait_for("What is the start URL")
        .type_text("corp.awsapps.com/start")
        .key(NEXT)
        .wait_for("Ctrl-S writes this to")
        .write_home_file(".aws/config", changed)
        .key(SAVE)
        .wait_for("CONFIG_WRITE_FAILED")
        .expect_text("changed after kurama read it")
        .expect_text("nothing was written")
        .snapshot("refused");
    let kept = t.home_file(".aws/config");
    t.check("the change is still there", kept == changed, kept)
        // The roles are known: it is planned again on the file as it is now. The
        // session the login was made for is gone, and the login goes with the
        // new one.
        .key(Key::Enter)
        .wait_for("Ctrl-S writes this to")
        .expect_text("[sso-session corp]")
        .key(SAVE)
        .expect_row_with(&["▸", "aws", "acme-prod-reader", "ready ("]);
    let written = t.home_file(".aws/config");
    t.check(
        "the profile follows the change",
        written.starts_with(&format!("{changed}\n[sso-session corp]\n")),
        written.clone(),
    );
    let mut v = t.quit();
    v.expect_exit_code(0)
        .expect_oauth_paths(&[REGISTER, TOKEN, ACCOUNTS, ROLES]);
    v.finish();
}

#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn tui_connect_aws_takes_no_name_that_is_in_the_files() {
    // Two sections of one name, and no `aws` command reads the file. Here every
    // name is there in a form kurama itself cannot use: a session without a
    // region, one in quotes that a profile expects, and a profile in the
    // credentials file.
    let there = "\
[sso-session corp]
sso_start_url = https://corp.awsapps.com/start

[sso-session \"corp-2\"]
sso_start_url = https://other.awsapps.com/start
sso_region = eu-west-1

[profile acme-prod-reader]
sso_session = corp-3
sso_account_id = 111122223333
sso_role_name = Reader
";
    let mut t = tui::launch(
        new_machine("tui_connect_aws_takes_no_name_that_is_in_the_files")
            .with_home_file(".aws/config", there)
            .with_home_file(".aws/credentials", "[acme-prod-reader-2]\nregion = x\n"),
        tui::SMALL,
    );
    t.wait_for("What you can use (2)")
        .key(Key::Char('a'))
        .wait_for("connect aws")
        .key(Key::Enter)
        .wait_for("What is the start URL")
        .type_text("corp.awsapps.com/start")
        .key(NEXT)
        .wait_for("Which region")
        .type_text("eu-west-1")
        .key(NEXT)
        .wait_for("Ctrl-S writes this to")
        .expect_text("[sso-session corp-4]")
        .expect_text("[profile acme-prod-reader-3]")
        .key(SAVE)
        .wait_for("What you can use (3)")
        .expect_row_with(&["▸", "aws", "acme-prod-reader-3", "ready ("]);
    let written = t.home_file(".aws/config");
    t.check(
        "the sections follow what the file had",
        written.starts_with(&format!("{there}\n[sso-session corp-4]\n")),
        written.clone(),
    )
    // The AWS CLI refuses a file like this one whatever is added to it.
    .write_home_file(".aws/config", format!("{there}{there}"))
    .key(Key::Char('a'))
    .wait_for("connect aws")
    .key(Key::Enter)
    .wait_for("What is the start URL")
    .type_text("corp.awsapps.com/start")
    .key(NEXT)
    .wait_for("Which region")
    .type_text("eu-west-1")
    .key(NEXT)
    .wait_for("CONFIG_WRITE_FAILED")
    // One word: where the line breaks depends on the path of the home.
    .expect_text("twice")
    .expect_text("hint: correct that file, then try again")
    .snapshot("twice");
    let kept = t.home_file(".aws/config");
    t.check(
        "nothing is added to it",
        kept == format!("{there}{there}"),
        kept,
    )
    .key(Key::Esc)
    .wait_for("Which region")
    .key(Key::Esc)
    .wait_for("What is the start URL")
    .key(Key::Esc)
    // The palette it was chosen in, then the list.
    .key(Key::Esc);
    let mut v = t.quit();
    v.expect_exit_code(0);
    v.finish();
}

#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn tui_connect_aws_logs_in_again_for_the_accounts_it_could_not_read() {
    // The login ends while the roles are read: what is missing is said, not
    // left out, and one key makes a new login.
    const READER: &[&str] = &["Reader"];
    let company = Company {
        accounts: &[
            ("100000000001", "Acme A", READER),
            ("100000000002", "Acme B", READER),
            ("100000000003", "Acme C", READER),
            ("100000000004", "Acme D", READER),
            ("100000000005", "Acme E", READER),
            ("100000000006", "Acme F", READER),
            ("100000000007", "Acme G", READER),
        ],
        first_login_lists: 5,
        ..Company::default()
    };
    let mut t = tui::launch(
        new_machine("tui_connect_aws_logs_in_again_for_the_accounts_it_could_not_read")
            .with_company(company),
        tui::SMALL,
    );
    t.wait_for("Nothing is connected yet.")
        .key(Key::Enter)
        .wait_for("What is the start URL")
        .type_text("ssoins-7223abcdefgh.portal.eu-west-1.app.aws")
        .key(NEXT)
        .wait_for("2 accounts could not be read. Ctrl-R logs in again.")
        .expect_text("5 of 5 roles")
        .expect_text("not found or invalid")
        .expect_footer_contains("^R log in again")
        .snapshot("missing")
        .key(Key::Ctrl('r'))
        .wait_for("7 of 7 roles")
        .expect_no_text("could not be read")
        .type_text("acme g")
        .wait_for("1 of 7 roles")
        .key(NEXT)
        .wait_for("Ctrl-S writes this to")
        .expect_text("[profile acme-g-reader]")
        .key(SAVE)
        .expect_row_with(&["▸", "aws", "acme-g-reader", "ready ("]);
    let mut v = t.quit();
    let run = v.observed.last().clone();
    let called = paths(&run);
    let count = |path: &str| called.iter().filter(|called| **called == path).count();
    v.expect_exit_code(0).check(
        "two sign-ins, and every account is asked for its roles in each",
        (count(TOKEN), count(ROLES)) == (2, 14),
        format!("{called:?}"),
    );
    v.finish();
}

#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn tui_connect_aws_says_that_the_login_cannot_be_kept() {
    // Another region would not help, so none is asked for.
    let mut t = tui::launch(
        new_machine("tui_connect_aws_says_that_the_login_cannot_be_kept"),
        tui::SMALL,
    );
    let aws = t.home_path(".aws");
    let set_mode = |mode| {
        std::fs::set_permissions(&aws, std::fs::Permissions::from_mode(mode)).unwrap();
    };
    std::fs::create_dir(&aws).unwrap();
    set_mode(0o500);
    t.wait_for("Nothing is connected yet.")
        .key(Key::Enter)
        .wait_for("What is the start URL")
        .type_text("corp.awsapps.com/start")
        .key(NEXT)
        .wait_for("Which region")
        .type_text("eu-west-1")
        .key(NEXT)
        .wait_for("the login could not be written to")
        .expect_text("Permission denied")
        .expect_no_text("Which region")
        .expect_footer_contains("Enter try again")
        .snapshot("unwritable");
    set_mode(0o700);
    t.key(Key::Enter)
        .wait_for("Ctrl-S writes this to")
        .key(SAVE)
        .expect_row_with(&["▸", "aws", "acme-prod-reader", "ready ("]);
    let mut v = t.quit();
    v.expect_exit_code(0)
        .expect_oauth_paths(&[REGISTER, TOKEN, REGISTER, TOKEN, ACCOUNTS, ROLES]);
    v.finish();
}

#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn tui_connect_aws_without_a_browser_shows_a_code() {
    // No browser opens, as over SSH: a code for another machine is shown.
    // Nobody enters the first one, and Ctrl-C brings the question back.
    let mut t = tui::launch(
        new_machine("tui_connect_aws_without_a_browser_shows_a_code")
            .with_env("KURAMA_FAKE_OPEN_EXIT", "1"),
        tui::STANDARD,
    );
    t.wait_for("Nothing is connected yet.")
        .key(Key::Enter)
        .wait_for("What is the start URL")
        .type_text("waiting.awsapps.com/start")
        .key(NEXT)
        .wait_for("Which region")
        .type_text("eu-west-1")
        .key(NEXT)
        .wait_for(&format!("enter the code {SSO_USER_CODE}"))
        .key(Key::Ctrl('c'))
        .wait_for("Stopped with Ctrl-C.")
        .expect_text("> eu-west-1")
        .expect_text("the region may be another one")
        .key(Key::Esc)
        .wait_for("What is the start URL")
        .expect_text("> waiting.awsapps.com/start")
        .key(Key::Ctrl('u'))
        .type_text("corp.awsapps.com/start")
        .key(NEXT)
        .wait_for("Which region")
        .type_text("eu-west-1")
        .key(NEXT)
        .wait_for("Ctrl-S writes this to")
        .key(Key::Esc)
        .wait_for("Which region")
        .key(Key::Esc)
        .wait_for("What is the start URL")
        .key(Key::Esc)
        .wait_for("Nothing is connected yet.");
    let written = t.home_file(".aws/config");
    t.check("nothing was written", written.is_empty(), written);
    let mut v = t.quit();
    let run = v.observed.last().clone();
    let called = paths(&run);
    v.expect_exit_code(0).check(
        "two sign-ins, each with a code",
        called.iter().filter(|path| **path == DEVICE).count() == 2
            && called.ends_with(&[TOKEN, ACCOUNTS, ROLES]),
        format!("{called:?}"),
    );
    v.finish();
}
