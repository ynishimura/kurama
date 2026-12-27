//! Tests for what a row says and what Enter does to it.

use super::*;
use crate::adapters::config::Config;
use crate::domain::functions::auth_status::{PastedKey, auth_status};
use crate::domain::functions::profile_status::SessionState;
use crate::domain::types::{NotKept, SigningKeys, SsoLogin, TimeDelta};
use crate::shell::cli::commands::{data_contract, db_contract, s3_status};
use crate::shell::tui::testing::fixtures::{now, profile, sources};

fn run(commands: &[&str]) -> Enter {
    let words = |command: &&str| command.split(' ').map(str::to_owned).collect();
    Enter::Run(commands.iter().map(words).collect())
}

fn detail<'a>(row: &'a HomeRow, label: &str) -> Option<&'a str> {
    let detail = row.details.iter().find(|(name, _)| *name == label);
    detail.map(|(_, value)| value.as_str())
}

#[test]
fn a_profile_shows_what_status_reports_of_it() {
    let expires_at = now() + TimeDelta::minutes(90);
    let status = ProfileStatus {
        active: true,
        external_id: Some("partner-1".into()),
        ..profile("ops-mfa", SessionState::Valid { expires_at })
    };
    let row = HomeRow::from_profile(&status, now());
    let arn = "arn:aws:iam::123456789012:";
    assert_eq!(row.id, RowId::new(Kind::Aws, "ops-mfa"));
    assert_eq!((row.state.as_str(), row.active), ("ready (1h 30m)", true));
    assert_eq!(
        row.details,
        [
            ("Profile", "ops-mfa".to_owned()),
            ("Kind", "aws".into()),
            ("Role", format!("{arn}role/ops-mfa")),
            ("Region", "ap-northeast-1".into()),
            ("MFA", format!("{arn}mfa/agent")),
            ("External ID", "partner-1".into()),
            ("Session", "valid (1h 30m)".into()),
            ("Shell", "this shell holds its credentials".into()),
        ]
    );
    let profile = row.aws_profile().unwrap();
    assert_eq!(profile.auth, status.auth);
    assert_eq!(profile.session_expires_at, Some(expires_at));
}

/// Without a role Enter hands over the keys of the profile itself, and `o` has
/// nothing to open.
#[test]
fn a_profile_without_a_role_says_what_enter_does_with_its_keys() {
    let row = |auth| {
        let status = ProfileStatus {
            auth,
            ..profile("default", SessionState::NotRequired)
        };
        HomeRow::from_profile(&status, now())
    };
    let keys = row(ProfileAuth::IamUser);
    assert_eq!(
        (keys.verb, keys.next.as_str()),
        ("use its keys", "Enter gives this shell its access keys")
    );
    assert!(!keys.aws_profile().unwrap().opens_the_console());
    let arn = "arn:aws:iam::123456789012:role/Dev".to_owned();
    for auth in [ProfileAuth::Role(arn.clone()), ProfileAuth::SdkRole(arn)] {
        let role = row(auth);
        assert_eq!(
            (role.verb, role.next.as_str()),
            ("assume", "Enter assumes the role")
        );
        assert!(role.aws_profile().unwrap().opens_the_console());
    }
}

#[test]
fn the_next_step_is_the_command_that_helps_or_what_to_correct() {
    let next = |keys: SigningKeys, needs_code| {
        let status = ProfileStatus {
            auth: ProfileAuth::Sso(Default::default()),
            keys,
            needs_code,
            ..profile("corp", SessionState::NotRequired)
        };
        let row = HomeRow::from_profile(&status, now());
        assert_eq!(row.needs_person, needs_code || status.lack().is_some());
        let logs_in = row.next.starts_with("Enter logs in");
        assert_eq!(row.verb == "log in and assume", logs_in, "{}", row.verb);
        row.next
    };
    let login = |login| SigningKeys::Sso {
        profile: "corp".into(),
        account_id: String::new(),
        role_name: String::new(),
        portal: Default::default(),
        login,
    };
    assert_eq!(
        next(login(SsoLogin::Missing), false),
        "Enter logs in, then assumes the role"
    );
    assert_eq!(
        next(SigningKeys::Missing("corp".into()), false),
        "Run `aws configure --profile corp`"
    );
    let setting = "the SSO settings of corp have no sso_region";
    assert_eq!(
        next(SigningKeys::Unusable(setting.into()), true),
        format!("Correct ~/.aws: {setting}")
    );
    assert_eq!(
        next(SigningKeys::Sdk, true),
        "Enter asks for the MFA code (not in 1Password)"
    );
    let stored = ProfileStatus {
        needs_code: true,
        ..profile("ops-mfa", SessionState::StoredUnreadable)
    };
    assert_eq!(
        HomeRow::from_profile(&stored, now()).next,
        "Enter reads the stored MFA session (macOS asks first: choose Always Allow)"
    );
    let renewable = login(SsoLogin::Expired { renewable: true });
    assert_eq!(next(renewable, false), "Enter gets its credentials");
}

/// A login is offered where a run after it finds the token; elsewhere the row
/// says why there is none and what works instead.
#[test]
fn a_source_whose_token_is_not_kept_offers_no_login() {
    const CONFIG: &str = "[auth.github]\nkind = 'oauth'\ngrant_type = 'authorization_code'\n\
        auth_url = 'https://github.com/a'\ntoken_url = 'https://github.com/t'\nclient_id = 'k'\n\
        [api.github]\nbase_url = 'https://api.github.com'\nopenapi = '/github.json'\n";
    let api = Config::parse(CONFIG).unwrap().api_profiles().remove(0);
    let mut status = sources(CONFIG, "").sources.remove("github").unwrap();
    let source = |status: &AuthStatus| HomeRow::from_auth(status, true, now());

    assert_eq!(source(&status).enter, run(&["login github"]));
    let row = HomeRow::from_api(&api, Some(&status), now());
    assert_eq!(row.enter, run(&["login github", "api github"]));
    assert_eq!(
        (row.state.as_str(), row.verb),
        ("needs login", "log in and explore")
    );

    // The login reads it, and only one that ended starts a new one.
    status.token = TokenState::StoredUnreadable;
    let reads = "Enter reads the stored login (macOS asks first: choose Always Allow)";
    let stored = source(&status);
    assert_eq!(stored.enter, run(&["login github"]));
    assert_eq!(stored.next, reads);
    let row = HomeRow::from_api(&api, Some(&status), now());
    assert_eq!(row.enter, run(&["login github", "api github"]));
    assert_eq!(row.next, format!("{reads}, then explores it"));
    assert_eq!(row.verb, "explore");

    let reason = NotKept::OutOfReach("SSH_CONNECTION is set");
    status.token = TokenState::NotKept(reason);
    let unkept = source(&status);
    let Enter::Explain(why) = &unkept.enter else {
        panic!("{:?}", unkept.enter);
    };
    assert_eq!(&unkept.next, why);
    assert!(why.contains("SSH_CONNECTION is set"), "{why}");
    assert!(why.ends_with(&reason.next_step("github")), "{why}");
    let row = HomeRow::from_api(&api, Some(&status), now());
    assert_eq!(row.enter, run(&["api github"]));
}

/// Enter asks for a key that is not at hand, and never for one that is there or
/// that nothing would keep.
#[test]
fn enter_asks_for_a_pasted_key_that_is_not_kept() {
    const CONFIG: &str = "[auth.linear]\nkind = 'token'\ntoken = 'keychain://linear'\n\
        [api.linear]\nbase_url = 'https://api.linear.app'\ngraphql = '/graphql'\nauth = 'linear'\n";
    let api = Config::parse(CONFIG).unwrap().api_profiles().remove(0);
    let rows = |pasted| {
        let source = &Config::parse(CONFIG).unwrap().auth_sources()[0];
        let status = auth_status(source, None, Some(pasted), None, now());
        let row = HomeRow::from_auth(&status, true, now());
        (row, HomeRow::from_api(&api, Some(&status), now()))
    };
    let open = run(&["api linear"]);
    let login_then_open = run(&["login linear", "api linear"]);

    let (source, api_row) = rows(PastedKey::Missing);
    assert_eq!(source.enter, run(&["login linear"]));
    assert_eq!(source.next, "Enter asks for the key and keeps it");
    assert_eq!(api_row.enter, login_then_open);
    assert_eq!(
        (api_row.verb, api_row.next.as_str()),
        (
            "paste the key and explore",
            "Enter asks for the key, then explores it"
        )
    );

    let (source, api_row) = rows(PastedKey::StoredUnreadable);
    let reads = "Enter reads the stored key (macOS asks first: choose Always Allow)";
    assert_eq!(source.enter, run(&["login linear"]));
    assert_eq!(source.next, reads);
    assert_eq!(api_row.enter, login_then_open);
    assert_eq!(api_row.next, format!("{reads}, then explores it"));

    // The login says why it cannot be read, or finds that it can by now.
    let (source, api_row) = rows(PastedKey::Unreadable("the keychain is locked".into()));
    assert_eq!(source.enter, run(&["login linear"]));
    assert_eq!(source.next, "Enter tries to read the key again");
    assert_eq!(api_row.enter, login_then_open);
    assert_eq!(
        (api_row.verb, api_row.next.as_str()),
        (
            "log in and explore",
            "Enter tries to read the key again, then explores it"
        )
    );

    let (source, api_row) = rows(PastedKey::NoStore("nothing keeps it".into()));
    assert_eq!(source.enter, Enter::Explain("nothing keeps it".into()));
    assert_eq!(api_row.enter, open);

    let (source, api_row) = rows(PastedKey::Kept);
    let Enter::Explain(kept) = &source.enter else {
        panic!("a key that is there is not asked for");
    };
    assert!(kept.contains("kurama login linear --force"), "{kept}");
    assert_eq!(source.verb, "how to replace the key");
    assert_eq!((api_row.enter, api_row.verb), (open, "explore"));
}

/// The login of an API is a step of Enter only while it is missing and needs a
/// person.
#[test]
fn enter_on_an_api_logs_in_only_where_that_helps() {
    let row = |source: &str, signed_in: &str, openapi: &str| {
        let config = format!(
            "[auth.main]\n{source}\n[api.pets]\nbase_url = 'https://pets.example'\n\
             auth = 'main'\n{openapi}"
        );
        let api = Config::parse(&config).unwrap().api_profiles().remove(0);
        let source = &sources(&config, signed_in).sources["main"];
        HomeRow::from_api(&api, Some(source), now())
    };
    let browser = "kind = 'oauth'\ngrant_type = 'authorization_code'\nclient_id = 'k'\n\
        auth_url = 'https://pets.example/a'\ntoken_url = 'https://pets.example/t'\n";
    let secret = "kind = 'oauth'\ngrant_type = 'client_credentials'\nclient_id = 'k'\n\
        token_url = 'https://pets.example/t'\nclient_secret = 'op://Agent/pets/secret'\n";
    let key = "kind = 'token'\ntoken = 'op://Agent/pets/credential'\n";
    let described = "openapi = '/pets.json'\n";
    let open = run(&["api pets"]);

    let missing = row(browser, "", described);
    assert_eq!(missing.enter, run(&["login main", "api pets"]));
    assert!(!missing.active);
    let kept = row(browser, "main", described);
    assert_eq!((&kept.enter, kept.active), (&open, true));
    assert_eq!(detail(&kept, "Shell"), Some("holds its token"));
    // The run gets these on its own.
    assert_eq!(row(secret, "", described).enter, open);
    assert_eq!(row(key, "", described).enter, open);

    // Without a description it says how to call it, after the login.
    let call = "Call it: kurama api pets /<path> (it has no description to explore)";
    let login = Enter::LogIn {
        source: "main".into(),
        then: call.into(),
    };
    assert_eq!(row(browser, "", "").enter, login);
    assert_eq!(row(browser, "main", "").enter, Enter::Explain(call.into()));
}

#[test]
fn enter_opens_each_kind_in_its_explorer() {
    let config = Config::parse(
        "[api.pets]\nbase_url = 'https://pets.example'\nopenapi = '/pets.json'\n\
         [db.app]\nengine = 'sqlite'\npath = '/tmp/app.db'\n\
         [data.logs]\nroot_dir = '/tmp'\n[[data.logs.sources]]\nname = 'a'\npath = 'a.csv'\n\
         [s3.assets]\naws_profile = 'dev'\n",
    )
    .unwrap();
    let api = HomeRow::from_api(&config.api_profiles()[0], None, now());
    assert_eq!((&api.enter, api.state.as_str()), (&run(&["api pets"]), ""));
    assert_eq!(detail(&api, "Shell"), None, "it has no token to hold");

    let db = HomeRow::from_db(&db_contract::status_rows(&config, None)[0]);
    assert_eq!((&db.enter, db.state.as_str()), (&run(&["db app"]), ""));
    let data = HomeRow::from_data(&data_contract::status_rows(&config, None)[0]);
    let expected = run(&["data logs"]);
    assert_eq!((&data.enter, data.state.as_str()), (&expected, ""));

    let connection = &s3_status::status_rows(&config, None)[0];
    let expires_at = now() + TimeDelta::minutes(719);
    let dev = profile("dev", SessionState::Valid { expires_at });
    let s3 = HomeRow::from_s3(connection, Some(&dev), now());
    assert_eq!(s3.enter, run(&["s3 assets"]));
    assert_eq!(s3.state, "ready (11h 59m)");
    assert_eq!(detail(&s3, "Session"), Some("valid (11h 59m)"));
    let nobody = HomeRow::from_s3(connection, None, now());
    assert_eq!(nobody.state, "unknown profile");
}
