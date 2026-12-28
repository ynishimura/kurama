//! The logins of IAM Identity Center in `~/.aws/sso/cache`, which the AWS CLI and SDKs read, renew and write as well: the one place where kurama writes a token to a file.

use aws_smithy_types::DateTime;
use aws_smithy_types::date_time::Format;
use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};
use std::path::PathBuf;
use std::time::SystemTime;
use zeroize::Zeroizing;

use crate::adapters::edited_file::create_private_directory;
use crate::adapters::output_file::OutputFile;
use crate::adapters::utils::path::get_aws_config_dir;
use crate::domain::types::{SsoLogin, SsoPortal, Timestamp};

/// A login as the AWS tools write it. No `Debug`: it holds secrets.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoginFile {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub region: Option<String>,
    pub access_token: Zeroizing<String>,
    pub expires_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refresh_token: Option<Zeroizing<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub client_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub client_secret: Option<Zeroizing<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub registration_expires_at: Option<String>,
}

/// The state of the login at `now`. A file that is not there or cannot be read
/// is no login: the AWS tools ask for a new one then too.
pub fn read_sso_login(portal: &SsoPortal, now: Timestamp) -> SsoLogin {
    read_login_file(portal)
        .and_then(|file| judge(&file, portal.session.is_some(), now))
        .unwrap_or(SsoLogin::Missing)
}

pub fn read_login_file(portal: &SsoPortal) -> Option<LoginFile> {
    serde_json::from_slice(&std::fs::read(path_of(portal).ok()?).ok()?).ok()
}

/// Mode 600, and whole or not there at all: another tool may be reading.
pub fn write_login_file(portal: &SsoPortal, file: &LoginFile) -> std::io::Result<()> {
    let path = path_of(portal)?;
    if let Some(directory) = path.parent() {
        create_private_directory(directory)?;
    }
    let mut output = OutputFile::create(path)?;
    output.write(&serde_json::to_vec(file)?)?;
    output.keep()
}

/// Whether there was one, readable or not.
pub fn remove_login_file(portal: &SsoPortal) -> std::io::Result<bool> {
    match std::fs::remove_file(path_of(portal)?) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        removed => removed.map(|()| true),
    }
}

/// The region that gave `file` and knows its token, where the settings name
/// another one by now.
pub fn portal_of(file: &LoginFile, portal: &SsoPortal) -> SsoPortal {
    SsoPortal {
        region: file.region.as_ref().unwrap_or(&portal.region).clone(),
        ..portal.clone()
    }
}

/// Whether the login the AWS tools have under the name of `portal` is one of it.
pub fn is_login_of(file: &LoginFile, portal: &SsoPortal) -> bool {
    file.start_url.as_ref() == Some(&portal.start_url)
        && file.region.as_ref() == Some(&portal.region)
}

/// Give the login of `from` to `to`, the same portal under another session name.
/// One that another tool put there since stays.
pub fn move_login_file(from: &SsoPortal, to: &SsoPortal) -> std::io::Result<()> {
    match read_login_file(from) {
        Some(file) if is_login_of(&file, from) => std::fs::rename(path_of(from)?, path_of(to)?),
        _ => Ok(()),
    }
}

/// The AWS tools name the file after the SHA-1 of what names the login.
fn path_of(portal: &SsoPortal) -> std::io::Result<PathBuf> {
    let digest: String = Sha1::digest(portal.login_name())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let aws = get_aws_config_dir().map_err(std::io::Error::other)?;
    Ok(aws.join("sso/cache").join(format!("{digest}.json")))
}

/// A time as the SDK reads it: in UTC, written with a `Z`.
fn parse_time(text: &str) -> Option<Timestamp> {
    let time = DateTime::from_str(text, Format::DateTime).ok()?;
    Some(Timestamp::from(SystemTime::try_from(time).ok()?))
}

/// By the rules of the SDK (`sso::token` in `aws-config`). Only the login of a
/// session is renewed, for as long as the AWS tools are registered to ask for
/// that.
fn judge(file: &LoginFile, is_session: bool, now: Timestamp) -> Option<SsoLogin> {
    let expires_at = parse_time(&file.expires_at)?;
    // One the SDK cannot read has it refuse the file, whatever else it says.
    let registered_until = match &file.registration_expires_at {
        Some(text) => Some(parse_time(text)?),
        None => None,
    };
    if expires_at > now {
        return Some(SsoLogin::Valid { expires_at });
    }
    let renewable = is_session
        && file.refresh_token.is_some()
        && file.client_id.is_some()
        && file.client_secret.is_some()
        && registered_until.is_some_and(|until| until > now);
    Some(SsoLogin::Expired { renewable })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(is_session: bool, file: &str) -> SsoLogin {
        let now = Timestamp::parse_rfc3339("2026-01-01T00:00:00Z").unwrap();
        serde_json::from_str(file)
            .ok()
            .and_then(|file| judge(&file, is_session, now))
            .unwrap_or(SsoLogin::Missing)
    }

    #[test]
    fn an_ended_login_is_renewed_only_for_a_registered_session() {
        let ended = |until: &str| {
            format!(
                r#"{{"accessToken":"t","expiresAt":"2025-12-31T23:59:59Z","refreshToken":"r","clientId":"i","clientSecret":"s","registrationExpiresAt":"{until}"}}"#
            )
        };
        let registered = ended("2026-02-01T00:00:00Z");
        let lapsed = ended("2025-12-31T00:00:00Z");
        let no_refresh = registered.replace("refreshToken", "_");
        let no_client = registered.replace("clientId", "_");
        for (is_session, file, renewable) in [
            (true, &registered, true),
            (false, &registered, false),
            (true, &lapsed, false),
            (true, &no_refresh, false),
            (true, &no_client, false),
        ] {
            let state = state(is_session, file);
            assert_eq!(state, SsoLogin::Expired { renewable }, "{file}");
        }
    }

    #[test]
    fn a_file_the_sdk_cannot_read_is_no_login() {
        const FILE: &str = r#"{"accessToken":"t","expiresAt":"2026-01-01T00:00:01Z","registrationExpiresAt":"2025-12-31T00:00:00Z"}"#;
        let state = |file: &str| state(false, file);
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

    #[test]
    #[serial_test::serial]
    fn a_login_is_written_as_the_aws_tools_read_it() {
        use crate::adapters::utils::test_env;
        use std::os::unix::fs::PermissionsExt;
        let home = tempfile::tempdir().unwrap();
        let previous = std::env::var_os("HOME");
        test_env::set("HOME", home.path());
        let portal = SsoPortal {
            start_url: "https://corp.awsapps.com/start".into(),
            region: "eu-west-1".into(),
            session: Some("corp".into()),
            ..SsoPortal::default()
        };
        let other = SsoPortal {
            region: "us-east-1".into(),
            ..portal.clone()
        };
        let renamed = SsoPortal {
            session: Some("corp-2".into()),
            ..portal.clone()
        };
        let file = LoginFile {
            start_url: Some(portal.start_url.clone()),
            region: Some("eu-west-1".into()),
            access_token: Zeroizing::new("t".into()),
            expires_at: "2099-01-01T00:00:00Z".into(),
            refresh_token: None,
            client_id: Some("i".into()),
            client_secret: Some(Zeroizing::new("s".into())),
            registration_expires_at: Some("2099-02-01T00:00:00Z".into()),
        };
        let written = write_login_file(&portal, &file);
        let login = read_sso_login(&portal, crate::adapters::clock::now());
        let asked = portal_of(&read_login_file(&other).unwrap(), &other);
        // Not the login of the portal it is asked to move.
        let kept = move_login_file(&other, &renamed).map(|()| read_login_file(&renamed).is_none());
        let moved = move_login_file(&portal, &renamed).map(|()| {
            read_login_file(&portal).is_none()
                && read_login_file(&renamed).is_some_and(|file| is_login_of(&file, &portal))
        });
        let back = move_login_file(&renamed, &portal);
        test_env::set_or_remove("HOME", previous.as_ref());
        written.unwrap();
        assert_eq!((asked, &other.region[..]), (portal.clone(), "us-east-1"));
        assert!(kept.unwrap());
        assert!(moved.unwrap());
        back.unwrap();
        assert!(matches!(login, SsoLogin::Valid { .. }));
        let path = home
            .path()
            .join(".aws/sso/cache/ee0bfd2552fbd840c02cc48b6e823320543c450f.json");
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            r#"{"startUrl":"https://corp.awsapps.com/start","region":"eu-west-1","accessToken":"t","expiresAt":"2099-01-01T00:00:00Z","clientId":"i","clientSecret":"s","registrationExpiresAt":"2099-02-01T00:00:00Z"}"#
        );
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}
