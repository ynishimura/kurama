//! The login of IAM Identity Center that `aws sso login` keeps in `~/.aws/sso/cache`: when it ends, never its token.

use serde::Deserialize;
use serde::de::IgnoredAny;
use sha1::{Digest, Sha1};

use crate::adapters::utils::path::get_aws_config_dir;
use crate::domain::functions::profile_status::SsoLogin;
use crate::domain::types::Timestamp;

/// How a profile names its login: the name of an `[sso-session]`, or the start
/// URL the legacy form writes in the profile itself.
#[derive(Clone, Copy)]
pub enum LoginName<'a> {
    Session(&'a str),
    StartUrl(&'a str),
}

/// What of the file tells its state. The token is not among it.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LoginFile {
    expires_at: String,
    refresh_token: Option<IgnoredAny>,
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

/// Only the login of a session is renewed, for as long as the AWS tools are
/// registered to ask for that.
fn judge(file: &LoginFile, name: LoginName, now: Timestamp) -> Option<SsoLogin> {
    let expires_at = Timestamp::parse_rfc3339(&file.expires_at)?;
    if expires_at > now {
        return Some(SsoLogin::Valid { expires_at });
    }
    let registered_until = file.registration_expires_at.as_deref();
    let renewable = matches!(name, LoginName::Session(_))
        && file.refresh_token.is_some()
        && registered_until
            .and_then(Timestamp::parse_rfc3339)
            .is_some_and(|until| until > now);
    Some(SsoLogin::Expired { renewable })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(name: LoginName, file: &str) -> SsoLogin {
        let now = Timestamp::parse_rfc3339("2026-01-01T00:00:00Z").unwrap();
        let file: LoginFile = serde_json::from_str(file).unwrap();
        judge(&file, name, now).unwrap_or(SsoLogin::Missing)
    }

    #[test]
    fn an_ended_login_is_renewed_only_for_a_registered_session() {
        const SESSION: LoginName = LoginName::Session("corp");
        const LEGACY: LoginName = LoginName::StartUrl("https://corp.awsapps.com/start");
        let ended = |rest: &str| format!(r#"{{"expiresAt":"2025-12-31T23:59:59Z"{rest}}}"#);
        let registered =
            ended(r#","refreshToken":"r","registrationExpiresAt":"2026-02-01T00:00:00Z""#);
        let lapsed = ended(r#","refreshToken":"r","registrationExpiresAt":"2025-12-31T00:00:00Z""#);
        let no_refresh = ended(r#","registrationExpiresAt":"2026-02-01T00:00:00Z""#);
        for (name, file, renewable) in [
            (SESSION, &registered, true),
            (LEGACY, &registered, false),
            (SESSION, &lapsed, false),
            (SESSION, &no_refresh, false),
        ] {
            assert_eq!(state(name, file), SsoLogin::Expired { renewable }, "{file}");
        }
        assert!(matches!(
            state(LEGACY, r#"{"expiresAt":"2026-01-01T00:00:01Z"}"#),
            SsoLogin::Valid { .. }
        ));
        assert_eq!(state(SESSION, r#"{"expiresAt":"soon"}"#), SsoLogin::Missing);
    }
}
