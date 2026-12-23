//! Whether the AWS SDK gets the keys that sign for a profile, from the two AWS files as it reads them and the login `aws sso login` keeps; no process, SSO or STS is asked for any.

use anyhow::Result;
use aws_config::profile::{ProfileSet, load};

use super::sso_cache::{LoginName, read_sso_login};
use crate::adapters::profile::loader::AwsConfigLoader;
use crate::adapters::profile::parser::is_sdk_name;
use crate::adapters::utils::error_chain::causes;
use crate::domain::functions::source_readiness::SigningKeys;

/// By which the SDK gets the keys of a container's role.
const CONTAINER_KEYS_VARS: [&str; 3] = [
    "AWS_CONTAINER_CREDENTIALS_RELATIVE_URI",
    "AWS_CONTAINER_CREDENTIALS_FULL_URI",
    "AWS_WEB_IDENTITY_TOKEN_FILE",
];

/// Read the AWS files as a run does, and answer where the SDK gets keys when
/// it is handed a profile.
pub async fn read_sdk_files() -> Result<impl Fn(&str) -> SigningKeys> {
    // The file system, the environment and the files the SDK defaults to.
    let (fs, env, files) = Default::default();
    let profiles = load(&fs, &env, &files, None).await;
    // The SDK takes one it cannot read for an empty one.
    let unreadable = AwsConfigLoader::new()?.read_credentials_file().err();
    let in_container = CONTAINER_KEYS_VARS
        .iter()
        .any(|var| std::env::var_os(var).is_some());
    Ok(move |first: &str| {
        let keys = match &profiles {
            Ok(profiles) => find_keys(profiles, first, in_container),
            Err(error) => SigningKeys::Unusable(causes(error).replace("\n ", "")),
        };
        match (keys, &unreadable) {
            (SigningKeys::Missing(_), Some(error)) => SigningKeys::Unusable(error.to_string()),
            (keys, _) => keys,
        }
    })
}

/// Where the SDK gets keys from `first` on, by the rules of its profile
/// provider (`resolve_chain` in `aws-config`): it goes from one
/// `source_profile` to the next, as far as a profile with an access key or
/// without a role. A container's role signs where the files leave it open.
fn find_keys(profiles: &ProfileSet, first: &str, in_container: bool) -> SigningKeys {
    let mut last = first;
    let mut followed = vec![];
    while let Some(profile) = profiles.get_profile(last) {
        let has = |key: &str| profile.get(key).is_some();
        let has_keys = has("aws_access_key_id") && has("aws_secret_access_key");
        if has_keys && last != first {
            return SigningKeys::Sdk;
        }
        if has("role_arn") {
            if let Some(token) = profile.get("web_identity_token_file") {
                return match std::fs::File::open(token) {
                    Ok(_) => SigningKeys::Sdk,
                    Err(error) => SigningKeys::Unusable(format!(
                        "the web_identity_token_file of {last} cannot be read: {error}"
                    )),
                };
            }
            match (
                profile.get("source_profile"),
                profile.get("credential_source"),
            ) {
                (None, Some(source)) => {
                    let why = match source.to_ascii_lowercase().as_str() {
                        "environment" => "the environment, whose AWS keys kurama clears",
                        "ecscontainer" if !in_container => "a container, and kurama runs in none",
                        _ => return SigningKeys::Sdk,
                    };
                    return SigningKeys::Unusable(format!(
                        "the credential_source of {last} is {why}"
                    ));
                }
                // Its own keys sign for its role.
                (Some(source), None) if source == last => {}
                (Some(source), None) if !followed.contains(&source) => {
                    followed.push(last);
                    last = source;
                    continue;
                }
                _ => {
                    return SigningKeys::Unusable(format!(
                        "the role of {last} needs either a source_profile that leads to keys or a credential_source"
                    ));
                }
            }
        }
        // Before any other keys, even where it gives none.
        if has("sso_session") || has("sso_start_url") {
            let login = match (profile.get("sso_session"), profile.get("sso_start_url")) {
                (Some(session), None) if profiles.sso_session(session).is_some() => {
                    Some(LoginName::Session(session))
                }
                (None, Some(url)) => Some(LoginName::StartUrl(url)),
                _ => None,
            };
            let has_role = has("sso_account_id") && has("sso_role_name");
            return match login {
                Some(login) if has_role => SigningKeys::Sso {
                    profile: last.to_owned(),
                    login: read_sso_login(login, crate::adapters::clock::now()),
                },
                // Without a role the SDK goes on to the container's.
                Some(_) if in_container => SigningKeys::Sdk,
                _ => SigningKeys::Unusable(format!(
                    "the SSO settings of {last} need an sso_account_id, an sso_role_name and either a defined sso_session or an sso_start_url"
                )),
            };
        }
        // The sign-in of `aws login`: kurama's SDK is built without it.
        if has("login_session") {
            return SigningKeys::Unusable(format!("kurama cannot use the login_session of {last}"));
        }
        if has_keys || has("credential_process") {
            return SigningKeys::Sdk;
        }
        break;
    }
    if in_container && (last == first || profiles.get_profile(last).is_none()) {
        SigningKeys::Sdk
    } else if is_sdk_name(last) {
        SigningKeys::Missing(last.to_owned())
    } else {
        SigningKeys::Unusable(format!(
            "the AWS SDK drops `{last}` for its name: rename it"
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[tokio::test]
    async fn the_keys_are_found_where_the_sdk_ends_up() {
        const CONFIG: &str = "[profile bare]\n\
             [profile user]\nAWS_Access_Key_Id = a\naws_secret_access_key = b\n\
             [profile role]\nrole_arn = r\nsource_profile = user\n\
             [profile chained]\nrole_arn = r\nsource_profile = role\n\
             [profile to-bare]\nrole_arn = r\nsource_profile = bare\n\
             [profile far]\nrole_arn = r\nsource_profile = to-bare\n\
             [profile itself]\nrole_arn = r\nsource_profile = itself\n\
             [profile there]\nrole_arn = r\nsource_profile = back\n\
             [profile back]\nrole_arn = r\nsource_profile = there\n\
             [profile alone]\nrole_arn = r\n\
             [profile to-alone]\nrole_arn = r\nsource_profile = alone\n\
             [profile token]\nrole_arn = r\nweb_identity_token_file = /dev/null\n\
             [profile no-token]\nrole_arn = r\nweb_identity_token_file = /nonexistent\n\
             [profile instance]\nrole_arn = r\ncredential_source = Ec2InstanceMetadata\n\
             [profile box]\nrole_arn = r\ncredential_source = EcsContainer\n\
             [profile helper]\ncredential_process = /helper\n\
             [sso-session s]\n\
             [profile sso]\nsso_session = s\nsso_account_id = 1\nsso_role_name = r\n\
             [profile to-sso]\nrole_arn = r\nsource_profile = sso\n\
             [profile sso-gone]\nsso_session = no\nsso_account_id = 1\nsso_role_name = r\n\
             [profile sso-token]\nsso_session = s\naws_access_key_id = a\naws_secret_access_key = b\n\
             [profile env]\nrole_arn = r\ncredential_source = Environment\n\
             [profile to-gone]\nrole_arn = r\nsource_profile = gone\n\
             [profile login]\nlogin_session = l\naws_access_key_id = a\naws_secret_access_key = b\n\
             [profile to-login]\nrole_arn = r\nsource_profile = login\n";
        let file = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(&file, CONFIG).unwrap();
        let env = HashMap::from([
            ("AWS_CONFIG_FILE".into(), file.path().display().to_string()),
            ("AWS_SHARED_CREDENTIALS_FILE".into(), "/nonexistent".into()),
        ]);
        let (fs, files) = Default::default();
        let profiles = load(&fs, &env.into(), &files, None).await.unwrap();
        let find = |first, in_container| match find_keys(&profiles, first, in_container) {
            SigningKeys::Missing(name) => name,
            SigningKeys::Unusable(why) => why,
            SigningKeys::Sso { profile, .. } => format!("the login of {profile}"),
            keys => format!("{keys:?}"),
        };

        for first in "user role chained token instance helper to-login".split(' ') {
            assert_eq!(find(first, false), "Sdk", "{first}");
        }
        for first in ["sso", "to-sso"] {
            assert_eq!(find(first, true), "the login of sso", "{first}");
        }
        assert!(find("box", false).contains("a container"));
        assert_eq!(find("box", true), "Sdk");
        for (first, why) in [
            ("alone", "role of alone"),
            ("to-alone", "role of alone"),
            ("there", "role of back"),
            ("login", "login_session"),
            ("sso-gone", "sso_session"),
            ("env", "credential_source"),
            ("no-token", "web_identity_token_file"),
        ] {
            assert!(find(first, true).contains(why), "{first}");
        }
        assert!(find("a b", false).contains("rename it"));
        assert!(find("sso-token", false).contains("sso_account_id"));
        assert_eq!(find("sso-token", true), "Sdk");
        // A container's role signs only where no profile says otherwise.
        for (first, without, within) in [
            ("bare", "bare", "Sdk"),
            ("default", "default", "Sdk"),
            ("itself", "itself", "Sdk"),
            ("gone", "gone", "Sdk"),
            ("to-gone", "gone", "Sdk"),
            ("far", "bare", "bare"),
        ] {
            assert_eq!(find(first, false), without, "{first}");
            assert_eq!(find(first, true), within, "{first}");
        }
    }
}
