//! Whether the keys that sign for a profile can be had, by the rules of the AWS SDK: from the 1Password settings, the two AWS files as the SDK reads them and the login `aws sso login` keeps. No process, 1Password, SSO or STS is asked for any.

use aws_config::profile::{Profile as SdkProfile, ProfileSet, load};

use super::sso_cache::{LoginName, read_sso_login};
use crate::adapters::config::OnePasswordConfig;
use crate::adapters::profile::loader::AwsConfigLoader;
use crate::adapters::profile::parser::{is_sdk_name, read_auth};
use crate::adapters::utils::error_chain::causes;
use crate::domain::Profile;
use crate::domain::types::SigningKeys;

/// By which the SDK gets the keys of a container's role.
const CONTAINER_KEYS_VARS: [&str; 3] = [
    "AWS_CONTAINER_CREDENTIALS_RELATIVE_URI",
    "AWS_CONTAINER_CREDENTIALS_FULL_URI",
    "AWS_WEB_IDENTITY_TOKEN_FILE",
];

/// Read the AWS files as a run does, and answer where the keys are that sign
/// for a profile.
pub async fn read_signing_keys(
    onepassword: &OnePasswordConfig,
) -> impl Fn(&Profile) -> SigningKeys + '_ {
    // The file system, the environment and the files the SDK defaults to.
    let (fs, env, files) = Default::default();
    let profiles = load(&fs, &env, &files, None).await;
    // The SDK takes one it cannot read for an empty one.
    let unreadable = AwsConfigLoader::new()
        .and_then(|loader| Ok(loader.read_credentials_file()?))
        .err();
    let in_container = CONTAINER_KEYS_VARS
        .iter()
        .any(|var| std::env::var_os(var).is_some());
    move |profile| {
        let first = onepassword.source_of(profile);
        let has_item = onepassword.keys_item(profile).is_some();
        let keys = match &profiles {
            Ok(profiles) => find_keys(profiles, first, has_item, in_container),
            // One bad line has the SDK refuse the whole file; the item needs none.
            Err(_) if has_item && !profile.auth().has_own_source() => SigningKeys::OnePassword,
            Err(error) => SigningKeys::Unusable(causes(error).replace("\n ", "")),
        };
        match (keys, &unreadable) {
            (SigningKeys::Missing(_), Some(error)) => SigningKeys::Unusable(error.to_string()),
            (keys, _) => keys,
        }
    }
}

/// Where the SDK gets keys from `first` on, by the rules of its profile
/// provider (`resolve_chain` in `aws-config`): it goes from one
/// `source_profile` to the next, as far as a profile with an access key or
/// without a role. Unless that one has a source of its own, the 1Password item
/// signs where there is one. A container's role signs where the files leave it
/// open.
fn find_keys(
    profiles: &ProfileSet,
    first: &str,
    has_item: bool,
    in_container: bool,
) -> SigningKeys {
    let mut last = first;
    let mut followed = vec![];
    let found = loop {
        let Some(profile) = profiles.get_profile(last) else {
            break None;
        };
        if last != first && has_access_key(profile) {
            break Some(SigningKeys::Sdk);
        }
        let has = |key: &str| profile.get(key).is_some();
        if has("role_arn") && !has("web_identity_token_file") {
            match (
                profile.get("source_profile"),
                profile.get("credential_source"),
            ) {
                // What it has itself signs for its role.
                (None, Some(_)) => {}
                (Some(source), None) if source == last => {}
                (Some(source), None) if !followed.contains(&source) => {
                    followed.push(last);
                    last = source;
                    continue;
                }
                _ => {
                    break Some(SigningKeys::Unusable(format!(
                        "the role of {last} needs either a source_profile that leads to keys or a credential_source"
                    )));
                }
            }
        }
        break find_own_keys(profiles, profile, in_container);
    };
    let end = profiles.get_profile(last);
    let is_own = end.is_some_and(|end| read_auth(|key| end.get(key)).has_own_source());
    match found {
        _ if has_item && !is_own => SigningKeys::OnePassword,
        Some(keys) => keys,
        None if in_container && (last == first || end.is_none()) => SigningKeys::Sdk,
        None if is_sdk_name(last) => SigningKeys::Missing(last.to_owned()),
        None => SigningKeys::Unusable(format!(
            "the AWS SDK drops `{last}` for its name: rename it"
        )),
    }
}

fn has_access_key(profile: &SdkProfile) -> bool {
    ["aws_access_key_id", "aws_secret_access_key"]
        .iter()
        .all(|key| profile.get(key).is_some())
}

/// The keys `profile` names itself, in the order the SDK looks for them
/// (`base_provider` in `aws-config`): the first that is there decides, even
/// where it gives none.
fn find_own_keys(
    profiles: &ProfileSet,
    profile: &SdkProfile,
    in_container: bool,
) -> Option<SigningKeys> {
    let name = profile.name();
    let unusable = |why: String| Some(SigningKeys::Unusable(why));
    if let Some(source) = profile.get("credential_source") {
        return match source.to_ascii_lowercase().as_str() {
            "ec2instancemetadata" => Some(SigningKeys::Sdk),
            "ecscontainer" if in_container => Some(SigningKeys::Sdk),
            "ecscontainer" => unusable(format!(
                "the credential_source of {name} is a container, and kurama runs in none"
            )),
            "environment" => unusable(format!(
                "the credential_source of {name} is the environment, whose AWS keys kurama clears"
            )),
            _ => unusable(format!(
                "the credential_source of {name} is {source}, which the AWS SDK does not know"
            )),
        };
    }
    if let Some(token) = profile.get("web_identity_token_file") {
        if profile.get("role_arn").is_none() {
            return unusable(format!(
                "the web_identity_token_file of {name} needs a role_arn"
            ));
        }
        return match std::fs::File::open(token) {
            Ok(_) => Some(SigningKeys::Sdk),
            Err(error) => unusable(format!(
                "the web_identity_token_file of {name} cannot be read: {error}"
            )),
        };
    }
    if let Some(keys) = find_sso_keys(profiles, profile, in_container) {
        return Some(keys);
    }
    // The sign-in of `aws login`: kurama's SDK is built without it.
    if profile.get("login_session").is_some() {
        return unusable(format!("kurama cannot use the login_session of {name}"));
    }
    let has_keys = has_access_key(profile) || profile.get("credential_process").is_some();
    has_keys.then_some(SigningKeys::Sdk)
}

/// The login the SSO settings of `profile` name, or what is wrong with them
/// (`sso_from_profile` in `aws-config`); `None` where it has none.
fn find_sso_keys(
    profiles: &ProfileSet,
    profile: &SdkProfile,
    in_container: bool,
) -> Option<SigningKeys> {
    let name = profile.name();
    let unusable = |why: String| Some(SigningKeys::Unusable(why));
    let session = profile.get("sso_session");
    let (account, role) = (profile.get("sso_account_id"), profile.get("sso_role_name"));
    let (mut region, mut url) = (profile.get("sso_region"), profile.get("sso_start_url"));
    if [session, account, role, region, url]
        .iter()
        .all(Option::is_none)
    {
        return None;
    }
    if let Some(session) = session {
        for (key, value) in [("sso_region", region), ("sso_start_url", url)] {
            if value.is_some() {
                return unusable(format!(
                    "the AWS SDK takes the {key} of {name} from [sso-session {session}] alone: remove it from the profile"
                ));
            }
        }
        let Some(section) = profiles.sso_session(session) else {
            return unusable(format!(
                "the sso_session of {name} names [sso-session {session}], which is not there"
            ));
        };
        region = section.get("sso_region");
        url = section.get("sso_start_url");
    }
    let lacking: Vec<&str> = [
        ("sso_account_id", account),
        ("sso_role_name", role),
        ("sso_region", region),
        ("sso_start_url", url),
    ]
    .into_iter()
    .filter(|(_, value)| value.is_none())
    .map(|(key, _)| key)
    .collect();
    match (lacking.as_slice(), url) {
        ([], Some(url)) => Some(SigningKeys::Sso {
            profile: name.to_owned(),
            login: read_sso_login(
                session.map_or(LoginName::StartUrl(url), LoginName::Session),
                crate::adapters::clock::now(),
            ),
        }),
        // Without a role the SDK goes on to the container's.
        (["sso_account_id", "sso_role_name"], _) if in_container => Some(SigningKeys::Sdk),
        _ => unusable(format!(
            "the SSO settings of {name} have no {}",
            lacking.join(" and no ")
        )),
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
             [profile stray]\ncredential_source = Environment\naws_access_key_id = a\naws_secret_access_key = b\n\
             [profile to-stray]\nrole_arn = r\nsource_profile = stray\n\
             [profile instance]\nrole_arn = r\ncredential_source = Ec2InstanceMetadata\n\
             [profile box]\nrole_arn = r\ncredential_source = EcsContainer\n\
             [profile helper]\ncredential_process = /helper\n\
             [sso-session s]\nsso_region = r\nsso_start_url = u\n\
             [profile sso]\nsso_session = s\nsso_account_id = 1\nsso_role_name = r\n\
             [profile to-sso]\nrole_arn = r\nsource_profile = sso\n\
             [profile sso-gone]\nsso_session = no\nsso_account_id = 1\nsso_role_name = r\n\
             [profile sso-token]\nsso_session = s\naws_access_key_id = a\naws_secret_access_key = b\n\
             [profile env]\nrole_arn = r\ncredential_source = Environment\n\
             [profile to-gone]\nrole_arn = r\nsource_profile = gone\n\
             [profile login]\nlogin_session = l\naws_access_key_id = a\naws_secret_access_key = b\n\
             [profile to-login]\nrole_arn = r\nsource_profile = login\n\
             [profile both]\nrole_arn = r\nsource_profile = user\ncredential_source = Ec2InstanceMetadata\n\
             [profile sso-role]\nrole_arn = r\nsso_account_id = 1\nsso_role_name = r\n\
             [profile to-token]\nrole_arn = r\nsource_profile = token\n";
        let file = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(&file, CONFIG).unwrap();
        let env = HashMap::from([
            ("AWS_CONFIG_FILE".into(), file.path().display().to_string()),
            ("AWS_SHARED_CREDENTIALS_FILE".into(), "/nonexistent".into()),
        ]);
        let (fs, files) = Default::default();
        let profiles = load(&fs, &env.into(), &files, None).await.unwrap();
        let find = |first, in_container| match find_keys(&profiles, first, false, in_container) {
            SigningKeys::Missing(name) => name,
            SigningKeys::Unusable(why) => why,
            SigningKeys::Sso { profile, .. } => format!("the login of {profile}"),
            keys => format!("{keys:?}"),
        };

        for first in "user role chained token instance helper to-login to-stray".split(' ') {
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
            ("env", "the environment"),
            // First here, but after an access key further on.
            ("stray", "the environment"),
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

        // The item signs, but where the AWS files name a source.
        for (names, by_item) in [
            (
                "bare user role chained far itself there alone stray login gone to-gone sso-role",
                true,
            ),
            ("token no-token to-token instance box both env", false),
            ("sso to-sso sso-gone", false),
        ] {
            for first in names.split(' ') {
                let keys = find_keys(&profiles, first, true, false);
                assert_eq!(keys == SigningKeys::OnePassword, by_item, "{first}");
            }
        }
    }
}
