//! Tests of the secret references.

use super::*;

fn parsed(value: &str) -> AwsSecretRef {
    match SecretRef::parse(value).expect(value) {
        SecretRef::Aws(reference) => *reference,
        other => panic!("{value} parsed as {other:?}"),
    }
}

#[test]
fn secret_reference_schemes_name_their_store_and_anything_else_is_the_value() {
    assert_eq!(
        SecretRef::parse("op://Agent/GitHub/secret").unwrap(),
        SecretRef::OnePassword("op://Agent/GitHub/secret".into())
    );
    assert_eq!(
        SecretRef::parse("hunter2").unwrap(),
        SecretRef::Literal("hunter2".into())
    );
    assert_eq!(
        parsed("aws-secrets://dev/app/db").store,
        AwsSecretStore::SecretsManager
    );
    assert_eq!(
        parsed("aws-ssm://dev/app/db").store,
        AwsSecretStore::ParameterStore
    );
    assert!(SecretRef::parse("op://x/y/z").unwrap().is_reference());
    assert!(SecretRef::parse("aws-ssm://dev/p").unwrap().is_reference());
    assert!(!SecretRef::parse("plain").unwrap().is_reference());
}

/// The table `parse` dispatches through is what the unknown-scheme error
/// names and what `kurama inventory` lists, so a scheme added to it is in
/// all three.
#[test]
fn the_unknown_scheme_error_names_every_scheme_parse_reads() {
    let error = SecretRef::parse("bogus://x").unwrap_err();
    let schemes: Vec<&str> = SecretRef::schemes().collect();
    assert_eq!(schemes, ["op", "aws-secrets", "aws-ssm", "keychain"]);
    for scheme in schemes {
        assert!(error.contains(&format!(" {scheme}://")), "{error}");
        let reference = format!("{scheme}://profile/item");
        assert!(
            SecretRef::parse(&reference)
                .expect(&reference)
                .is_reference()
        );
    }
}

/// A misspelled scheme used to become a literal password: the value went
/// to the database as the password and nothing said why it failed.
#[test]
fn secret_reference_with_an_unknown_scheme_is_an_error_and_never_a_literal() {
    for unknown in [
        "aws-secret://dev/app/db",
        "aws-ssms://dev/app/db",
        "vault://secret/app",
        "OP://Agent/item/field",
    ] {
        let error = SecretRef::parse(unknown).expect_err(unknown);
        assert!(error.contains("unknown secret reference scheme"), "{error}");
    }
    // Only a value shaped like a scheme is held to that rule.
    for literal in ["hunter2", "a/b/c", "1://x", "-op://x", "://x", "op:/x"] {
        assert_eq!(
            SecretRef::parse(literal).unwrap(),
            SecretRef::Literal(literal.into()),
            "{literal}"
        );
    }
}

#[test]
fn an_aws_reference_carries_the_profile_the_id_the_region_and_the_json_key() {
    let plain = parsed("aws-secrets://dev/rds!db-1234");
    assert_eq!(plain.aws_profile, "dev");
    assert_eq!(plain.id, "rds!db-1234");
    assert_eq!(plain.region, None);
    assert_eq!(plain.json_key, None);
    // A name may contain slashes, and the first one still ends the profile.
    assert_eq!(parsed("aws-secrets://dev/app/prod/db").id, "app/prod/db");
    let keyed = parsed("aws-secrets://dev/app/db?region=us-west-2#password");
    assert_eq!(keyed.id, "app/db");
    assert_eq!(keyed.region.as_deref(), Some("us-west-2"));
    assert_eq!(keyed.json_key.as_deref(), Some("password"));
    // A parameter is named from the root whether the reference says so.
    assert_eq!(
        parsed("aws-ssm://dev/app/db-password").id,
        "/app/db-password"
    );
    assert_eq!(
        parsed("aws-ssm://dev//app/db-password").id,
        "/app/db-password"
    );
    // `write` strips every leading `/`, so parse puts back exactly one.
    assert_eq!(parsed("aws-ssm://dev///app/db").id, "/app/db");
    // An ARN is an ARN whether or not it names a region, and a `/` in
    // front of one names no parameter at all.
    for arn in [
        "arn:aws:ssm:us-east-1:123456789012:parameter/app/db",
        "arn:aws:ssm::123456789012:parameter/app/db",
    ] {
        assert_eq!(parsed(&format!("aws-ssm://dev/{arn}")).id, arn, "{arn}");
    }
}

#[test]
fn a_region_comes_from_the_arn_then_the_option_then_the_aws_profile() {
    const ARN: &str = "arn:aws:secretsmanager:ap-northeast-1:123456789012:secret:app/db-AbCdEf";
    let from_arn = parsed(&format!("aws-secrets://dev/{ARN}"));
    assert_eq!(from_arn.region.as_deref(), Some("ap-northeast-1"));
    assert_eq!(
        from_arn.region_in(Some("eu-west-1")).as_deref(),
        Some("ap-northeast-1")
    );
    let from_option = parsed("aws-ssm://dev/app/db?region=us-east-1");
    assert_eq!(
        from_option.region_in(Some("eu-west-1")).as_deref(),
        Some("us-east-1")
    );
    let from_profile = parsed("aws-ssm://dev/app/db");
    assert_eq!(
        from_profile.region_in(Some("eu-west-1")).as_deref(),
        Some("eu-west-1")
    );
    assert_eq!(from_profile.region_in(None), None);
    // The same region twice is not a contradiction.
    assert_eq!(
        parsed(&format!("aws-secrets://dev/{ARN}?region=ap-northeast-1"))
            .region
            .as_deref(),
        Some("ap-northeast-1")
    );
}

#[test]
fn an_aws_reference_nobody_can_resolve_is_an_error() {
    for (invalid, says) in [
        // The ARN and the option cannot both decide.
        (
            "aws-secrets://dev/arn:aws:secretsmanager:ap-northeast-1:1:secret:a?region=us-east-1",
            "says otherwise",
        ),
        ("aws-secrets://dev/app/db?vault=x", "?region=<region>"),
        ("aws-secrets://dev/app/db?region=", "?region=<region>"),
        // `region=` first does not make the rest of the query disappear.
        // Versions and stages are not implemented, so this is what someone
        // reaching for `AWSCURRENT` writes.
        (
            "aws-secrets://dev/app/db?region=us-east-1&version=AWSCURRENT",
            "?region=<region>",
        ),
        (
            "aws-ssm://dev/app/db?region=eu-west-1&x=1",
            "?region=<region>",
        ),
        // A parameter named from the root and nothing else is no parameter.
        ("aws-ssm://dev//", "id after the AWS profile is empty"),
        ("aws-secrets://dev", "needs an AWS profile and an id"),
        ("aws-secrets:///app/db", "profile must not be empty"),
        ("aws-secrets://dev/", "id after the AWS profile is empty"),
        ("aws-secrets://dev/app/db#", "must not be empty"),
        // One parameter is one value: there is no JSON key to take.
        ("aws-ssm://dev/app/db#password", "has no #<json-key>"),
    ] {
        let error = SecretRef::parse(invalid).expect_err(invalid);
        assert!(error.contains(says), "{invalid}: {error}");
    }
}

/// The reference is what `Debug`, the configuration and an error line
/// carry, so writing it out has to produce the value it parsed from.
#[test]
fn every_reference_form_writes_back_to_itself() {
    for reference in [
        "aws-secrets://dev/app/db",
        "aws-secrets://dev/app/db#password",
        "aws-secrets://dev/app/db?region=us-west-2",
        "aws-secrets://dev/app/db?region=us-west-2#username",
        "aws-secrets://dev/arn:aws:secretsmanager:ap-northeast-1:1:secret:a-Xy#password",
        "aws-ssm://dev/app/db-password",
        "aws-ssm://work/app/db?region=eu-west-1",
        "aws-ssm://dev/arn:aws:ssm:us-east-1:123456789012:parameter/app/db",
    ] {
        let written = parsed(reference);
        assert_eq!(written.to_string(), reference, "{reference}");
    }
    // The forms `write` deliberately shortens. Writing them out produces a
    // different string, and that string still has to parse back to the
    // same value -- which is the half the identity forms above cannot
    // check, because for them the check is the line before it.
    for (reference, printed) in [
        (
            "aws-secrets://dev/arn:aws:secretsmanager:ap-northeast-1:1:secret:a-Xy?region=ap-northeast-1",
            "aws-secrets://dev/arn:aws:secretsmanager:ap-northeast-1:1:secret:a-Xy",
        ),
        ("aws-ssm://dev//app/db", "aws-ssm://dev/app/db"),
        ("aws-ssm://dev///app/db", "aws-ssm://dev/app/db"),
    ] {
        let written = parsed(reference);
        assert_eq!(written.to_string(), printed, "{reference}");
        assert_eq!(parsed(printed), written, "{reference}");
    }
}

/// Every combination the grammar allows, rather than a list someone has to
/// remember to extend. The forms a hand-written corpus leaves out are
/// exactly the interesting ones -- a form `write` shortens, a form parse
/// normalizes -- and each has to come back as the same value, and print
/// the same way the second time.
#[test]
fn every_combination_of_the_grammar_survives_a_round_trip() {
    const PROFILES: [&str; 2] = ["dev", "work-2"];
    const SECRET_IDS: [&str; 4] = [
        "app/db",
        "rds!cluster-abc123",
        "arn:aws:secretsmanager:ap-northeast-1:1:secret:app/db-AbCdEf",
        // An ARN is an ARN even where the region field is empty.
        "arn:aws:secretsmanager::1:secret:app/db-AbCdEf",
    ];
    const PARAMETER_IDS: [&str; 4] = [
        "app/db",
        "/app/db",
        "//app/db",
        "arn:aws:ssm:us-east-1:1:parameter/app/db",
    ];
    const REGIONS: [&str; 3] = ["", "?region=eu-west-1", "?region=ap-northeast-1"];

    let mut accepted = 0;
    for profile in PROFILES {
        for (scheme, ids, keys) in [
            (
                "aws-secrets",
                SECRET_IDS.as_slice(),
                ["", "#password"].as_slice(),
            ),
            // One parameter is one value: there is no key to take.
            ("aws-ssm", PARAMETER_IDS.as_slice(), [""].as_slice()),
        ] {
            for id in ids {
                for region in REGIONS {
                    for key in keys {
                        let written = format!("{scheme}://{profile}/{id}{region}{key}");
                        // A rejected combination is the grammar refusing a
                        // contradiction, which other tests pin by name.
                        let Ok(SecretRef::Aws(value)) = SecretRef::parse(&written) else {
                            continue;
                        };
                        accepted += 1;
                        let printed = value.to_string();
                        let reparsed = match SecretRef::parse(&printed) {
                            Ok(SecretRef::Aws(again)) => again,
                            other => panic!("{written} wrote {printed}, which is {other:?}"),
                        };
                        assert_eq!(value, reparsed, "{written} wrote {printed}");
                        assert_eq!(reparsed.to_string(), printed, "{written}");
                    }
                }
            }
        }
    }
    // A generator that accepts nothing verifies nothing.
    assert!(accepted >= 50, "only {accepted} combinations were accepted");
}

/// `Debug` redacts a literal because it must not be printed. Writing it
/// out is printing it, so the one path that could undo that redaction
/// refuses instead of quietly carrying the password into whatever reads
/// the configuration back.
#[test]
fn a_reference_writes_itself_and_a_literal_is_never_written_out() {
    assert_eq!(
        serde_json::to_string(&SecretRef::OnePassword("op://Agent/item/field".into())).unwrap(),
        "\"op://Agent/item/field\""
    );
    assert_eq!(
        serde_json::to_string(&SecretRef::parse("aws-ssm://dev/app/db").unwrap()).unwrap(),
        "\"aws-ssm://dev/app/db\""
    );
    let refused = serde_json::to_string(&SecretRef::Literal("hunter2".into()))
        .expect_err("a literal is not written out");
    assert!(!refused.to_string().contains("hunter2"), "{refused}");
}

#[test]
fn secret_reference_debug_shows_the_reference_and_hides_a_literal() {
    assert_eq!(
        format!(
            "{:?}",
            SecretRef::parse("op://Agent/GitHub/secret").unwrap()
        ),
        "OnePassword(op://Agent/GitHub/secret)"
    );
    assert_eq!(
        format!(
            "{:?}",
            SecretRef::parse("aws-secrets://dev/app/db#password").unwrap()
        ),
        "Aws(aws-secrets://dev/app/db#password)"
    );
    assert_eq!(
        format!("{:?}", SecretRef::parse("plain-secret").unwrap()),
        "Literal([REDACTED])"
    );
}

#[test]
fn each_store_names_the_actions_a_refusal_needs() {
    assert!(
        AwsSecretStore::SecretsManager
            .iam_actions()
            .contains("secretsmanager:GetSecretValue")
    );
    assert!(
        AwsSecretStore::ParameterStore
            .iam_actions()
            .contains("ssm:GetParameter")
    );
    for store in [
        AwsSecretStore::SecretsManager,
        AwsSecretStore::ParameterStore,
    ] {
        assert!(store.iam_actions().contains("kms:Decrypt"), "{store:?}");
    }
}

#[test]
fn a_pasted_key_is_named_only_under_the_auth_it_is_for() {
    #[derive(serde::Deserialize)]
    struct Elsewhere {
        #[allow(dead_code)]
        password: SecretRef,
    }
    #[derive(serde::Deserialize)]
    struct Auth {
        #[serde(deserialize_with = "SecretRef::deserialize_or_pasted")]
        token: Option<SecretRef>,
    }
    let read: Auth = toml::from_str("token = \"keychain://github\"").unwrap();
    let token = read.token.unwrap();
    assert_eq!(token, SecretRef::Keychain("github".into()));
    assert!(token.is_reference());
    assert_eq!(format!("{token:?}"), "Keychain(github)");
    assert_eq!(
        serde_json::to_string(&token).unwrap(),
        "\"keychain://github\""
    );
    assert_eq!(token.check_owner("github"), Ok(()));
    let refused = token.check_owner("work").unwrap_err();
    assert!(refused.ends_with("is keychain://work"), "{refused}");
    assert_eq!(
        SecretRef::parse("op://v/i/f").unwrap().check_owner("work"),
        Ok(())
    );

    let refused = toml::from_str::<Elsewhere>("password = \"keychain://github\"")
        .err()
        .unwrap()
        .to_string();
    assert!(refused.contains("is read nowhere else"), "{refused}");
    let nameless = SecretRef::parse("keychain://").unwrap_err();
    assert!(nameless.contains("name"), "{nameless}");
}
