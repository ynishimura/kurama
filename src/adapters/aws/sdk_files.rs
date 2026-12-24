//! Whether the keys that sign for a profile can be had, by the rules of the AWS SDK: from the 1Password settings, the two AWS files as the SDK reads them and the login of IAM Identity Center that `kurama login` and the AWS CLI keep. No process, 1Password, SSO or STS is asked for any.

use aws_config::profile::{Profile as SdkProfile, ProfileSet, load};
use aws_credential_types::Credentials;
use std::collections::HashMap;

use super::sso_cache::read_sso_login;
use crate::adapters::config::OnePasswordConfig;
use crate::adapters::profile::loader::AwsConfigLoader;
use crate::adapters::profile::parser::read_auth;
use crate::adapters::utils::error_chain::causes;
use crate::domain::Profile;
use crate::domain::types::{ProfileAuth, SigningKeys, SsoPortal};

/// By which the SDK gets the keys of a container's role.
const CONTAINER_KEYS_VARS: [&str; 3] = [
    "AWS_CONTAINER_CREDENTIALS_RELATIVE_URI",
    "AWS_CONTAINER_CREDENTIALS_FULL_URI",
    "AWS_WEB_IDENTITY_TOKEN_FILE",
];

/// Read the AWS files, and answer where the keys are that sign for a profile.
/// Who signs is what kurama reads in them: the 1Password item where there is
/// one and no source of a profile's own. For the rest it is what the SDK gets.
pub async fn read_signing_keys(
    onepassword: &OnePasswordConfig,
) -> impl Fn(&Profile) -> SigningKeys + '_ {
    // The SDK takes a credentials file it cannot read for an empty one.
    let (profiles, unreadable) = AwsConfigLoader::new()
        .and_then(|loader| loader.load_profiles())
        .unwrap_or_default();
    // The file system, the environment and the files the SDK defaults to.
    let (fs, env, files) = Default::default();
    let sdk_profiles = load(&fs, &env, &files, None).await;
    let in_container = CONTAINER_KEYS_VARS
        .iter()
        .any(|var| std::env::var_os(var).is_some());
    move |profile| {
        if onepassword.keys_item(profile).is_some() && !leads_to_own_source(&profiles, profile) {
            return SigningKeys::OnePassword;
        }
        let first = onepassword.source_of(profile);
        let keys = match &sdk_profiles {
            Ok(sdk_profiles) => find_keys(sdk_profiles, &profiles, profile, first, in_container),
            Err(error) => SigningKeys::Unusable(causes(error).replace("\n ", "")),
        };
        match (keys, &unreadable) {
            (SigningKeys::Missing(_), Some(error)) => SigningKeys::Unusable(error.to_string()),
            (keys, _) => keys,
        }
    }
}

/// The access key of the `source_profile` of `profile`, where that is a role
/// itself, or this very one: the key signs, as with the AWS CLI. Handed such a
/// source, the SDK would assume its role first.
pub async fn read_source_key(profile: &Profile) -> Option<Credentials> {
    let (fs, env, files) = Default::default();
    find_source_key(&load(&fs, &env, &files, None).await.ok()?, profile)
}

fn find_source_key(profiles: &ProfileSet, profile: &Profile) -> Option<Credentials> {
    let source = profiles.get_profile(profile.source_profile()?)?;
    let get = |key: &str| source.get(key);
    let ProfileAuth::Role(_) = read_auth(get) else {
        return None;
    };
    let token = get("aws_session_token").map(str::to_owned);
    let (id, secret) = (get("aws_access_key_id")?, get("aws_secret_access_key")?);
    Some(Credentials::new(id, secret, token, None, "source profile"))
}

/// Whether `first` or a profile its `source_profile` leads to has a source of
/// its own. Profiles that name each other end the search after one round.
fn leads_to_own_source(profiles: &HashMap<String, Profile>, first: &Profile) -> bool {
    std::iter::successors(Some(first), |last| profiles.get(last.source_profile()?))
        .take(profiles.len() + 1)
        .any(|profile| profile.auth().has_own_source())
}

/// Where the SDK gets the keys from `first` on that sign for `profile`. With an
/// `mfa_serial` they are those of an IAM user, as STS gives a role no MFA session.
fn find_keys(
    sdk_profiles: &ProfileSet,
    profiles: &HashMap<String, Profile>,
    profile: &Profile,
    first: &str,
    in_container: bool,
) -> SigningKeys {
    let keys = follow_sources(sdk_profiles, profiles, profile, first, in_container);
    let is_role = match &keys {
        SigningKeys::Sso { .. } => true,
        SigningKeys::Sdk => !may_be_user(sdk_profiles, profile, first),
        _ => false,
    };
    if is_role && profile.requires_mfa() {
        return SigningKeys::Unusable(format!(
            "the mfa_serial of {} is the device of an IAM user, but the keys of {first} are those of a role",
            profile.name()
        ));
    }
    keys
}

/// Whether what `first` has is an access key or what a `credential_process`
/// prints, and no role that is assumed with it.
fn may_be_user(profiles: &ProfileSet, profile: &Profile, first: &str) -> bool {
    find_source_key(profiles, profile).is_some()
        || profiles.get_profile(first).is_some_and(|signer| {
            signer.get("role_arn").is_none()
                && (has_access_key(signer) || signer.get("credential_process").is_some())
        })
}

/// Where the SDK gets keys from `first` on, by the rules of its profile
/// provider (`resolve_chain` in `aws-config`): it goes from one
/// `source_profile` to the next, as far as a profile with an access key or
/// without a role. A container's role signs where the files leave it open.
/// Nothing does for one of the `profiles` kurama reads that the SDK dropped, but
/// its access key in `~/.aws/credentials` does for a role that names it.
fn follow_sources(
    sdk_profiles: &ProfileSet,
    profiles: &HashMap<String, Profile>,
    profile: &Profile,
    first: &str,
    in_container: bool,
) -> SigningKeys {
    if find_source_key(sdk_profiles, profile).is_some() {
        return SigningKeys::Sdk;
    }
    let needs_one_source = |name: &str| {
        SigningKeys::Unusable(format!(
            "the role of {name} needs exactly one of a source_profile that leads to keys and a credential_source"
        ))
    };
    let is_source = profile.source_profile().is_some();
    // `default` signs for a role that names nothing, but not for one whose SSO
    // settings say who should.
    if !is_source
        && first != profile.name()
        && let Some(own) = sdk_profiles.get_profile(profile.name())
        && find_sso_keys(sdk_profiles, own, in_container).is_some()
    {
        return needs_one_source(profile.name());
    }
    let mut last = first;
    let mut followed = vec![];
    loop {
        let found = sdk_profiles.get_profile(last);
        if let Some(read) = profiles.get(last)
            && found.is_none_or(|found| {
                read.auth() != &ProfileAuth::IamUser
                    && read_auth(|key| found.get(key)) == ProfileAuth::IamUser
                    && !(is_source && read.can_assume_role() && has_access_key(found))
            })
        {
            return SigningKeys::Unusable(format!(
                "the AWS SDK finds no [profile {last}]: a header takes no quotation marks and no space before it, and a name only letters, digits and _-/.%@:+"
            ));
        }
        let Some(profile) = found else { break };
        if last != first && has_access_key(profile) {
            return SigningKeys::Sdk;
        }
        let has = |key: &str| profile.get(key).is_some();
        if has("role_arn") && !has("web_identity_token_file") {
            match (
                profile.get("source_profile"),
                profile.get("credential_source"),
            ) {
                // What it has itself signs for its role.
                (None, Some(_)) => {}
                // Its access key does; the AWS CLI takes nothing else, and with
                // that the SDK would assume the role kurama is about to assume.
                (Some(source), None) if source == last => {
                    if !has_access_key(profile)
                        && (has("credential_process")
                            || find_sso_keys(sdk_profiles, profile, in_container).is_some())
                    {
                        return SigningKeys::Unusable(format!(
                            "the role of {last} is its own source_profile, which takes an access key"
                        ));
                    }
                }
                (Some(source), None) if !followed.contains(&source) => {
                    followed.push(last);
                    last = source;
                    continue;
                }
                _ => return needs_one_source(last),
            }
        }
        match find_own_keys(sdk_profiles, profile, in_container) {
            Some(keys) => return keys,
            None => break,
        }
    }
    if in_container && (last == first || sdk_profiles.get_profile(last).is_none()) {
        SigningKeys::Sdk
    } else {
        SigningKeys::Missing(last.to_owned())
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
        // Without a role to assume with them, the SDK takes these keys for the
        // profile's own, whatever else it names.
        const OTHERS: [&str; 5] = [
            "web_identity_token_file",
            "sso_account_id",
            "sso_role_name",
            "aws_access_key_id",
            "credential_process",
        ];
        let is_role = profile.get("role_arn").is_some();
        let is_other = |key: &&&str| {
            profile.get(key).is_some() && (!is_role || **key == "web_identity_token_file")
        };
        if let Some(other) = OTHERS.iter().find(is_other) {
            return unusable(format!(
                "{name} says twice who signs, with its credential_source and its {other}: remove one"
            ));
        }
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
    let mut scopes = None;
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
        scopes = section.get("sso_registration_scopes");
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
    match (lacking.as_slice(), region, url) {
        ([], Some(region), Some(url)) => {
            let portal = SsoPortal {
                start_url: url.to_owned(),
                region: region.to_owned(),
                session: session.map(str::to_owned),
                scopes: scopes
                    .into_iter()
                    .flat_map(|scopes| scopes.split(','))
                    .map(|scope| scope.trim().to_owned())
                    .filter(|scope| !scope.is_empty())
                    .collect(),
            };
            let login = read_sso_login(&portal, crate::adapters::clock::now());
            Some(SigningKeys::Sso {
                profile: name.to_owned(),
                portal,
                login,
            })
        }
        // Without a role the SDK goes on to the container's.
        (["sso_account_id", "sso_role_name"], ..) if in_container => Some(SigningKeys::Sdk),
        _ => unusable(format!(
            "the SSO settings of {name} have no {}",
            lacking.join(" and no ")
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::profile::parser::parse_aws_profiles;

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
             [profile token-box]\nrole_arn = r\nweb_identity_token_file = /dev/null\ncredential_source = EcsContainer\n\
             [profile sso-box]\nsso_session = s\nsso_account_id = 1\nsso_role_name = r\ncredential_source = EcsContainer\n\
             [profile only-box]\ncredential_source = EcsContainer\n\
             [profile itself-helper]\nrole_arn = r\nsource_profile = itself-helper\ncredential_process = /helper\n\
             [profile itself-sso]\nrole_arn = r\nsource_profile = itself-sso\nsso_session = s\nsso_account_id = 1\nsso_role_name = r\n\
             [profile sso-role]\nrole_arn = r\nsso_session = s\nsso_account_id = 1\nsso_role_name = r\n\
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
             [profile \"quoted\"]\n\
             [profile a b]\nrole_arn = r\ncredential_source = Ec2InstanceMetadata\n\
             [profile to-quoted]\nrole_arn = r\nsource_profile = quoted\n\
             [profile \"keys\"]\n\
             [profile \"role-keys\"]\nrole_arn = r\nsource_profile = user\n";
        const CREDENTIALS: &str = "[keys]\naws_access_key_id = a\naws_secret_access_key = b\n\
             [role-keys]\naws_access_key_id = a\naws_secret_access_key = b\n";
        let sdk = load_sdk(CONFIG, CREDENTIALS).await;
        let read = parse_aws_profiles(CONFIG, CREDENTIALS);
        let find_for = |profile: &Profile, first: &str, in_container| match find_keys(
            &sdk,
            &read,
            profile,
            first,
            in_container,
        ) {
            SigningKeys::Missing(name) => name,
            SigningKeys::Unusable(why) => why,
            SigningKeys::Sso { profile, .. } => format!("the login of {profile}"),
            keys => format!("{keys:?}"),
        };
        let find = |first, in_container| find_for(&Profile::new(first), first, in_container);

        for first in "user role chained token instance helper to-login to-stray keys".split(' ') {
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
            ("stray", "its credential_source and its aws_access_key_id"),
            (
                "token-box",
                "its credential_source and its web_identity_token_file",
            ),
            ("sso-box", "its credential_source and its sso_account_id"),
            ("itself-helper", "is its own source_profile"),
            ("itself-sso", "is its own source_profile"),
            ("no-token", "web_identity_token_file"),
            ("both", "exactly one"),
            ("quoted", "[profile quoted]"),
            ("a b", "[profile a b]"),
            ("to-quoted", "[profile quoted]"),
            ("role-keys", "[profile role-keys]"),
        ] {
            assert!(find(first, true).contains(why), "{first}");
        }
        assert_eq!(find("only-box", true), "Sdk");
        // An MFA device belongs to an IAM user, whom a role is not.
        let with_mfa = |first: &str, in_container| {
            let profile = Profile::new("dev").with_mfa_serial_raw("arn:mfa");
            find_for(&profile, first, in_container)
        };
        for first in ["user", "helper", "keys"] {
            assert_eq!(with_mfa(first, false), "Sdk", "{first}");
        }
        for first in "role chained token instance sso to-sso box bare".split(' ') {
            let why = with_mfa(first, true);
            assert!(
                why.ends_with(&format!("the keys of {first} are those of a role")),
                "{why}"
            );
        }
        assert_eq!(with_mfa("bare", false), "bare");
        let own_key = read["role"].clone().with_mfa_serial_raw("arn:mfa");
        assert_eq!(find_for(&own_key, "user", false), "Sdk");
        assert_eq!(find_for(&read["role"], "role-keys", false), "Sdk");
        // What signs for any other role without a source, 1Password being off.
        assert!(find_for(&read["sso-role"], "default", true).contains("role of sso-role"));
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

    #[tokio::test]
    async fn the_access_key_of_a_source_signs_where_the_sdk_would_assume_its_role() {
        const CONFIG: &str = "[profile itself]\nrole_arn = r\nsource_profile = itself\n\
             [profile half]\nrole_arn = r\nsource_profile = half\naws_access_key_id = a\n\
             [profile to-itself]\nrole_arn = r\nsource_profile = itself\naws_access_key_id = a\naws_secret_access_key = b\n\
             [profile user]\nsource_profile = user\naws_access_key_id = a\naws_secret_access_key = b\n\
             [profile to-user]\nrole_arn = r\nsource_profile = user\n";
        const CREDENTIALS: &str = "[itself]\naws_access_key_id = id\naws_secret_access_key = the-secret\naws_session_token = the-token\n";
        let sdk = load_sdk(CONFIG, CREDENTIALS).await;
        let read = parse_aws_profiles(CONFIG, CREDENTIALS);

        for name in ["itself", "to-itself"] {
            let key = find_source_key(&sdk, &read[name]).unwrap();
            assert_eq!(key.access_key_id(), "id");
            assert_eq!(key.secret_access_key(), "the-secret");
            assert_eq!(key.session_token(), Some("the-token"));
            assert!(!format!("{key:?}").contains("the-"));
        }
        for name in ["half", "user", "to-user"] {
            assert!(find_source_key(&sdk, &read[name]).is_none(), "{name}");
        }
    }

    /// The merge of the two files alone: `read_auth` says on both sides what the
    /// settings mean.
    #[tokio::test]
    async fn kurama_reads_a_profile_as_the_sdk_does() {
        const SETTINGS: [&[&str]; 6] = [
            &["role_arn"],
            &["source_profile"],
            &["credential_source"],
            &["web_identity_token_file"],
            &["sso_account_id", "sso_role_name"],
            &["aws_access_key_id", "aws_secret_access_key", "region"],
        ];
        // A profile for every number: two bits say which files have a setting.
        let written = |file: usize| {
            let mut text = String::new();
            for number in 0..1 << (2 * SETTINGS.len()) {
                let has = |at: usize| number >> (2 * at + file) & 1 == 1;
                let keys: Vec<_> = (0..SETTINGS.len())
                    .filter(|at| has(*at))
                    .flat_map(|at| SETTINGS[at])
                    .collect();
                if !keys.is_empty() {
                    text += [&format!("[profile p{number}]\n"), &format!("[p{number}]\n")][file];
                }
                for key in keys {
                    text += &format!("{key} = of-file-{file}\n");
                }
            }
            text
        };
        let (config, credentials) = (written(0), written(1));
        let sdk = load_sdk(&config, &credentials).await;
        let read = parse_aws_profiles(&config, &credentials);

        for number in 1..1 << (2 * SETTINGS.len()) {
            let name = format!("p{number}");
            let (read, found) = (&read[&name], sdk.get_profile(&name).unwrap());
            let auth = match read_auth(|key| found.get(key)) {
                // The first bit: ~/.aws/config names no role.
                ProfileAuth::Role(arn) if number & 1 == 0 => ProfileAuth::SdkRole(arn),
                auth => auth,
            };
            assert_eq!(read.auth(), &auth, "{found:?}");
            assert_eq!(read.region_raw(), found.get("region"), "{found:?}");
            if read.can_assume_role() {
                let source = found.get("source_profile");
                assert_eq!(read.source_profile(), source, "{found:?}");
            }
        }
    }

    async fn load_sdk(config: &str, credentials: &str) -> ProfileSet {
        let written = |text: &str| {
            let file = tempfile::NamedTempFile::new().unwrap();
            std::fs::write(&file, text).unwrap();
            file
        };
        let (config, credentials) = (written(config), written(credentials));
        let path = |file: &tempfile::NamedTempFile| file.path().display().to_string();
        let env = HashMap::from([
            ("AWS_CONFIG_FILE".into(), path(&config)),
            ("AWS_SHARED_CREDENTIALS_FILE".into(), path(&credentials)),
        ]);
        let (fs, files) = Default::default();
        load(&fs, &env.into(), &files, None).await.unwrap()
    }

    /// Whatever the AWS SDK makes of the files: no item signs for these.
    #[test]
    fn a_source_of_its_own_is_found_along_the_source_profiles() {
        const CONFIG: &str = "[profile \"token\"]\nrole_arn = r\nweb_identity_token_file = t\n\
             [profile box]\nrole_arn = r\n  credential_source = EcsContainer\n\
             [profile my sso]\nsso_account_id = 1\n\
             [profile to-sso]\nrole_arn = r\nsource_profile = my sso\n\
             [profile far]\nrole_arn = r\nsource_profile = to-sso\n\
             [profile both]\nrole_arn = r\nsource_profile = user\ncredential_source = c\n\
             [profile user]\nregion: x\nsource_profile = my sso\n\
             [profile stray]\ncredential_source = Environment\n\
             [profile sso-role]\nrole_arn = r\nsso_account_id = 1\n\
             [profile role]\nrole_arn = r\nsource_profile = user\n\
             [profile there]\nrole_arn = r\nsource_profile = back\n\
             [profile back]\nrole_arn = r\nsource_profile = there\n\
             [profile to-gone]\nrole_arn = r\nsource_profile = gone\n";
        let profiles = parse_aws_profiles(CONFIG, "");
        for (names, expected) in [
            ("token,box,my sso,to-sso,far,both", true),
            ("user,stray,sso-role,role,there,back,to-gone", false),
        ] {
            for name in names.split(',') {
                let found = leads_to_own_source(&profiles, &profiles[name]);
                assert_eq!(found, expected, "{name}");
            }
        }
    }
}
