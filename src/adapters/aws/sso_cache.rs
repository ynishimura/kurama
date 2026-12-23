//! The login of IAM Identity Center that `aws sso login` keeps in `~/.aws/sso/cache`: when it ends, never its token.

use aws_smithy_types::DateTime;
use aws_smithy_types::date_time::Format;
use serde::Deserialize;
use serde::de::IgnoredAny;
use sha1::{Digest, Sha1};
use std::time::SystemTime;

use crate::adapters::utils::path::get_aws_config_dir;
use crate::domain::types::{SsoLogin, Timestamp};

/// How a profile names its login: the name of an `[sso-session]`, or the start
/// URL the legacy form writes in the profile itself.
#[derive(Clone, Copy)]
pub enum LoginName<'a> {
    Session(&'a str),
    StartUrl(&'a str),
}

/// What of the file tells its state. Of the token only that it is there.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LoginFile {
    #[serde(rename = "accessToken")]
    _access_token: String,
    expires_at: String,
    refresh_token: Option<IgnoredAny>,
    client_id: Option<IgnoredAny>,
    client_secret: Option<IgnoredAny>,
    registration_expires_at: Option<String>,
}

/// The state of the login at `now`. A file that is not there or cannot be read
/// is no login: the AWS tools ask for a new one then too.
pub fn read_sso_login(name: LoginName, now: Timestamp) -> SsoLogin {
    read_file(name)
        .and_then(|file| judge(&file, name, now))
        .unwrap_or(SsoLogin::Missing)
}

/// The AWS tools name the file after the SHA-1 of what names the login.
fn read_file(name: LoginName) -> Option<LoginFile> {
    let (LoginName::Session(text) | LoginName::StartUrl(text)) = name;
    let digest: String = Sha1::digest(text)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let path = get_aws_config_dir()
        .ok()?
        .join("sso/cache")
        .join(format!("{digest}.json"));
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

/// A time as the SDK reads it: in UTC, written with a `Z`.
fn parse_time(text: &str) -> Option<Timestamp> {
    let time = DateTime::from_str(text, Format::DateTime).ok()?;
    Some(Timestamp::from(SystemTime::try_from(time).ok()?))
}

/// By the rules of the SDK (`sso::token` in `aws-config`). Only the login of a
/// session is renewed, for as long as the AWS tools are registered to ask for
/// that.
fn judge(file: &LoginFile, name: LoginName, now: Timestamp) -> Option<SsoLogin> {
    let expires_at = parse_time(&file.expires_at)?;
    // One the SDK cannot read has it refuse the file, whatever else it says.
    let registered_until = match &file.registration_expires_at {
        Some(text) => Some(parse_time(text)?),
        None => None,
    };
    if expires_at > now {
        return Some(SsoLogin::Valid { expires_at });
    }
    let renewable = matches!(name, LoginName::Session(_))
        && [&file.refresh_token, &file.client_id, &file.client_secret]
            .iter()
            .all(|value| value.is_some())
        && registered_until.is_some_and(|until| until > now);
    Some(SsoLogin::Expired { renewable })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(name: LoginName, file: &str) -> SsoLogin {
        let now = Timestamp::parse_rfc3339("2026-01-01T00:00:00Z").unwrap();
        serde_json::from_str(file)
            .ok()
            .and_then(|file| judge(&file, name, now))
            .unwrap_or(SsoLogin::Missing)
    }

    #[test]
    fn an_ended_login_is_renewed_only_for_a_registered_session() {
        const SESSION: LoginName = LoginName::Session("corp");
        const LEGACY: LoginName = LoginName::StartUrl("https://corp.awsapps.com/start");
        let ended = |until: &str| {
            format!(
                r#"{{"accessToken":"t","expiresAt":"2025-12-31T23:59:59Z","refreshToken":"r","clientId":"i","clientSecret":"s","registrationExpiresAt":"{until}"}}"#
            )
        };
        let registered = ended("2026-02-01T00:00:00Z");
        let lapsed = ended("2025-12-31T00:00:00Z");
        let no_refresh = registered.replace("refreshToken", "_");
        let no_client = registered.replace("clientId", "_");
        for (name, file, renewable) in [
            (SESSION, &registered, true),
            (LEGACY, &registered, false),
            (SESSION, &lapsed, false),
            (SESSION, &no_refresh, false),
            (SESSION, &no_client, false),
        ] {
            assert_eq!(state(name, file), SsoLogin::Expired { renewable }, "{file}");
        }
    }

    #[test]
    fn a_file_the_sdk_cannot_read_is_no_login() {
        const FILE: &str = r#"{"accessToken":"t","expiresAt":"2026-01-01T00:00:01Z","registrationExpiresAt":"2025-12-31T00:00:00Z"}"#;
        let state = |file: &str| state(LoginName::StartUrl("u"), file);
        assert!(matches!(state(FILE), SsoLogin::Valid { .. }));
        for (part, other) in [
            ("accessToken", "_"),
            (r#""t""#, "null"),
            ("00:00:01Z", "00:00:01+00:00"),
            ("2026-01-01T00:00:01Z", "soon"),
            ("00:00:00Z", "00:00:00+00:00"),
        ] {
            let file = FILE.replace(part, other);
            assert_eq!(state(&file), SsoLogin::Missing, "{file}");
        }
    }
}
