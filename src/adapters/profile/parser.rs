//! Parses the text of the AWS files into profiles; no I/O.

use crate::domain::Profile;
use crate::domain::types::{ProfileAuth, SessionDuration, SsoPortal, SsoRole};
use std::collections::{HashMap, HashSet};

// ============================================================================
// Types
// ============================================================================

/// The sections of a file in its order: (section_name, key -> value)
type IniSections = Vec<(String, HashMap<String, String>)>;

// ============================================================================
// Pure Parsing Functions
// ============================================================================

/// Parse INI content into sections
///
/// This is a pure function that converts raw INI text into structured data.
/// Handles AWS config file format with sections like `[default]` and `[profile name]`.
///
/// # Arguments
/// * `content` - Raw INI file content
///
/// # Returns
/// Each section name with its properties, in the order of the file
///
/// # Example
/// ```ignore
/// let content = "[default]\nregion = us-east-1";
/// let sections = parse_ini_content(content);
/// assert_eq!(sections[0].1["region"], "us-east-1");
/// ```
fn parse_ini_content(content: &str) -> IniSections {
    let mut sections = IniSections::new();
    let mut current_section = String::new();
    let mut current_properties = HashMap::new();

    for line in content.lines() {
        let line = line.trim();

        // Skip empty lines and comments
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }

        // Section header: [section_name]. One that cannot be read ends the
        // section above it too, or that one would take over its keys.
        if line.starts_with('[') {
            let properties = std::mem::take(&mut current_properties);
            if !current_section.is_empty() {
                sections.push((current_section, properties));
            }
            current_section = parse_section_header(line).unwrap_or_default();
            continue;
        }

        // Key-value pair: key = value
        if let Some((key, value)) = parse_key_value(line) {
            current_properties.insert(key, value);
        }
    }

    // Save last section
    if !current_section.is_empty() {
        sections.push((current_section, current_properties));
    }

    sections
}

/// Parse a section header line like `[section_name]`
///
/// # Returns
/// `Some(section_name)` if valid section header, `None` otherwise
fn parse_section_header(line: &str) -> Option<String> {
    let (name, rest) = line.strip_prefix('[')?.split_once(']')?;
    let name = name.trim();
    // A comment may follow the header. Inside it, `#` and `;` are part of the
    // name, as the AWS CLI reads them.
    let rest = rest.trim_start();
    let is_header = !name.is_empty() && (rest.is_empty() || rest.starts_with(['#', ';']));
    is_header.then(|| name.to_string())
}

/// Parse a key-value line like `key = value`; the AWS tools take a key in any
/// letter case
///
/// # Returns
/// `Some((key, value))` if valid, `None` otherwise
fn parse_key_value(line: &str) -> Option<(String, String)> {
    line.find('=').map(|pos| {
        let key = line[..pos].trim().to_ascii_lowercase();
        let value = line[pos + 1..].trim().to_string();
        (key, value)
    })
}

/// The profiles of `~/.aws/config`, and one for each name only
/// `~/.aws/credentials` has. Of two sections of one profile in a file the last
/// counts, and `[profile default]` before `[default]`. A profile without a
/// region takes that of `default`.
pub fn parse_aws_profiles(config: &str, credentials: &str) -> HashMap<String, Profile> {
    let mut profiles = HashMap::new();
    let credentials: HashMap<_, _> = parse_ini_content(credentials).into_iter().collect();
    let mut config = parse_ini_content(config);
    config.sort_by_key(|(section, _)| section == "profile default");
    for (section, settings) in config {
        if let Some(name) = config_profile_name(&section) {
            let profile = with_settings(Profile::new(name), settings, credentials.get(name));
            profiles.insert(name.to_owned(), profile);
        }
    }
    for (name, own) in &credentials {
        if is_sdk_name(name) && !profiles.contains_key(name) {
            let profile = Profile::of_credentials_file(name);
            profiles.insert(
                name.clone(),
                with_settings(profile, HashMap::new(), Some(own)),
            );
        }
    }

    let default_region = profiles.get("default").and_then(Profile::region_raw);
    if let Some(region) = default_region.map(str::to_owned) {
        for profile in profiles.values_mut().filter(|p| !p.has_region()) {
            profile.set_region(&region);
        }
    }
    profiles
}

/// How a profile with the settings `get` answers for turns into credentials. A
/// source of its own is that of a role: without one the profile stays an IAM
/// user. Beside a role, SSO settings count for nothing.
pub fn read_auth<'a>(get: impl Fn(&str) -> Option<&'a str>) -> ProfileAuth {
    let own = |key: &str| get(key).map(str::to_owned);
    let sso = SsoRole {
        account_id: own("sso_account_id"),
        role_name: own("sso_role_name"),
    };
    let source = get("web_identity_token_file").or(get("credential_source"));
    match own("role_arn") {
        Some(role_arn) if source.is_some() => ProfileAuth::SdkRole(role_arn),
        Some(role_arn) => ProfileAuth::Role(role_arn),
        None if sso != SsoRole::default() => ProfileAuth::Sso(sso),
        None => ProfileAuth::IamUser,
    }
}

/// The profile a section of `~/.aws/config` is of, without the quotes the AWS
/// CLI takes off a name. `None` for `[sso-session name]` and the like.
fn config_profile_name(section: &str) -> Option<&str> {
    if section == "default" {
        return Some(section);
    }
    let (kind, name) = section.split_once(char::is_whitespace)?;
    (kind == "profile").then(|| name.trim().trim_matches(['"', '\'']))
}

/// The kind and the name in every section header of an AWS file,
/// `("profile", "dev")`, or `("", "dev")` where it has a name alone. A header
/// counts however it is written: the AWS CLI takes some that `parse_ini_content`
/// does not, and refuses the whole file when one is there twice.
pub fn section_names(content: &str) -> Vec<(String, String)> {
    let named = |line: &str| {
        let header = line.trim().strip_prefix('[')?.replace(['"', '\''], "");
        let header = header.split(']').next()?.trim();
        let (kind, name) = header
            .split_once(char::is_whitespace)
            .unwrap_or(("", header));
        Some((kind.to_owned(), name.trim().to_owned()))
    };
    content.lines().filter_map(named).collect()
}

/// Every name an `[sso-session]` has, and the ones profiles expect one to have.
pub fn sso_session_names(config: &str) -> HashSet<String> {
    let sections = section_names(config).into_iter();
    let sessions = sections.filter(|(kind, _)| kind == "sso-session");
    let settings = config.lines().filter_map(parse_key_value);
    let expected = settings.filter(|(key, _)| key == "sso_session");
    let first_word = |(_, name): (_, String)| name.split_whitespace().next().map(str::to_owned);
    sessions.chain(expected).filter_map(first_word).collect()
}

/// The `[sso-session]` sections of `~/.aws/config` that a login can come from.
pub fn parse_sso_sessions(config: &str) -> Vec<SsoPortal> {
    let sections = parse_ini_content(config).into_iter();
    let portal = |(section, settings): (String, HashMap<String, String>)| {
        let (kind, name) = section.split_once(char::is_whitespace)?;
        let name = name.trim();
        let setting = |key: &str| settings.get(key).cloned();
        let is_session = kind == "sso-session" && is_sdk_name(name);
        Some(SsoPortal {
            start_url: setting("sso_start_url").filter(|_| is_session)?,
            region: setting("sso_region")?,
            session: Some(name.to_owned()),
            scopes: split_scopes(&setting("sso_registration_scopes").unwrap_or_default()),
        })
    };
    sections.filter_map(portal).collect()
}

/// The scopes of an `sso_registration_scopes`.
pub fn split_scopes(scopes: &str) -> Vec<String> {
    let scopes = scopes.split(',').map(|scope| scope.trim().to_owned());
    scopes.filter(|scope| !scope.is_empty()).collect()
}

/// The profile that gets `role` with the login of `session`.
pub fn find_sso_profile(config: &str, session: &str, role: &SsoRole) -> Option<String> {
    let is_it = |settings: &HashMap<String, String>| {
        let get = |key: &str| settings.get(key).map(String::as_str);
        // The AWS SDK refuses either beside a session, whatever it says.
        let refused = ["sso_region", "sso_start_url"].map(get);
        get("sso_session") == Some(session)
            && refused == [None, None]
            && read_auth(get) == ProfileAuth::Sso(role.clone())
    };
    parse_ini_content(config)
        .iter()
        .filter(|(_, settings)| is_it(settings))
        .find_map(|(section, _)| config_profile_name(section).map(str::to_owned))
}

/// Whether the AWS SDK takes a profile of this name; it drops the section of
/// any other.
fn is_sdk_name(name: &str) -> bool {
    name.chars()
        .all(|c| c.is_ascii_alphanumeric() || "_-/.%@:+".contains(c))
}

/// `profile` with its `settings` in `~/.aws/config` and its section of
/// `~/.aws/credentials`. The region and where the credentials come from are read
/// as the AWS tools do, the second file first. A role only that file names has
/// settings kurama does not read, so the AWS SDK assumes it.
fn with_settings(
    mut profile: Profile,
    settings: HashMap<String, String>,
    credentials: Option<&HashMap<String, String>>,
) -> Profile {
    let own = |key: &str| credentials.and_then(|own| own.get(key));
    let get = |key: &str| own(key).or(settings.get(key)).map(String::as_str);
    profile.set_auth(match read_auth(get) {
        ProfileAuth::Role(arn) if !settings.contains_key("role_arn") => ProfileAuth::SdkRole(arn),
        auth => auth,
    });
    if let Some(region) = get("region") {
        profile.set_region(region);
    }
    if let Some(source) = get("source_profile") {
        profile.set_source_profile(source);
    }
    for (key, value) in settings {
        match key.as_str() {
            "mfa_serial" => profile.set_mfa_serial(value),
            "external_id" => profile.set_external_id(value),
            "duration_seconds" => {
                if let Some(duration) = parse_duration_seconds(&value) {
                    profile.set_duration_seconds(duration);
                }
            }
            _ => {}
        }
    }
    profile
}

/// Parse and validate duration_seconds value
///
/// Returns `None` if parsing fails or value is outside AWS limits (900-43200).
fn parse_duration_seconds(value: &str) -> Option<u64> {
    value
        .parse::<u64>()
        .ok()
        .and_then(|secs| SessionDuration::new(secs).ok())
        .map(|d| d.as_secs())
}

// ============================================================================
// Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sso_sessions_and_the_profile_of_a_role_are_found() {
        let config = "\
            [sso-session corp]\nsso_start_url = https://corp.awsapps.com/start\n\
            sso_region = eu-west-1\nsso_registration_scopes = sso:account:access, x:y\n\
            [sso-session half]\nsso_region = eu-west-1\n\
            [sso-session \"quoted\"]\nsso_start_url = u\nsso_region = r\n\
            [profile old]\nsso_start_url = u\nsso_region = r\n\
            sso_account_id = 1\nsso_role_name = Reader\n\
            [profile reader]\nsso_session = corp\nsso_account_id = 1\nsso_role_name = Reader\n";
        let corp = SsoPortal {
            start_url: "https://corp.awsapps.com/start".into(),
            region: "eu-west-1".into(),
            session: Some("corp".into()),
            scopes: vec!["sso:account:access".into(), "x:y".into()],
        };
        assert_eq!(parse_sso_sessions(config), [corp]);
        let find = |session: &str, role: &str| {
            let role = SsoRole {
                account_id: Some("1".into()),
                role_name: Some(role.into()),
            };
            find_sso_profile(config, session, &role)
        };
        assert_eq!(find("corp", "Reader").as_deref(), Some("reader"));
        assert_eq!(find("corp", "Admin"), None);
        assert_eq!(find("other", "Reader"), None);
    }

    #[test]
    fn a_header_names_its_section_however_it_is_written() {
        for (header, kind, name) in [
            ("[default]", "", "default"),
            ("[profile dev]", "profile", "dev"),
            ("  [ profile\t\"dev\" ] # daily", "profile", "dev"),
            ("[profile 'a b']", "profile", "a b"),
            ("[sso-session corp] live", "sso-session", "corp"),
            ("[sso-session corp", "sso-session", "corp"),
        ] {
            let named = section_names(&format!("# [x]\n{header}\nregion = [y]\n"));
            assert_eq!(named, [(kind.to_owned(), name.to_owned())], "{header}");
        }
        let config =
            "[sso-session a] x\n[profile dev]\nSSO_Session = b # main\n[sso-session \"c\"]\n";
        let names = ["a", "b", "c"].map(str::to_owned);
        assert_eq!(sso_session_names(config), HashSet::from(names));
    }

    /// A source without a role to get is none: the IAM user keeps its MFA
    /// device and its 1Password item.
    #[test]
    fn a_source_of_its_own_takes_a_role() {
        let auth = |keys: &[&str]| read_auth(|key| keys.contains(&key).then_some("r"));
        let role = |role: fn(String) -> ProfileAuth| role("r".into());
        for source in ["credential_source", "web_identity_token_file"] {
            assert_eq!(auth(&[source, "mfa_serial"]), ProfileAuth::IamUser);
            assert_eq!(auth(&[source, "role_arn"]), role(ProfileAuth::SdkRole));
        }
        assert_eq!(auth(&["role_arn"]), role(ProfileAuth::Role));
        assert_eq!(
            auth(&["role_arn", "sso_account_id"]),
            role(ProfileAuth::Role)
        );
        assert!(auth(&["sso_role_name"]).sso().is_some());
    }

    mod parse_ini_content_tests {
        use super::*;

        fn parse_ini_content(content: &str) -> HashMap<String, HashMap<String, String>> {
            super::parse_ini_content(content).into_iter().collect()
        }

        #[test]
        fn a_comment_after_a_section_header_is_not_part_of_it() {
            for header in [
                "[default] # personal",
                "[default];x",
                "[ default ]",
                "[default]",
            ] {
                let content = format!("# [default]\n[work]\na = b\n{header}\nregion = us-east-1\n");
                let sections = parse_ini_content(&content);
                assert_eq!(sections["default"]["region"], "us-east-1", "{header}");
            }
            assert!(!parse_ini_content("[work] # [default]\n#[default]\n").contains_key("default"));
            let sections = parse_ini_content("[profile dev] # daily\nregion = us-east-1\n");
            assert_eq!(sections["profile dev"]["region"], "us-east-1");
        }

        /// The role of another account must never end up in the profile above
        /// it: `kurama env dev` would assume it.
        #[test]
        fn a_header_never_leaves_its_keys_to_the_section_above() {
            for (header, name) in [
                ("[profile team#prod]", Some("profile team#prod")),
                ("[profile team;prod]", Some("profile team;prod")),
                ("[profile team#prod] # live", Some("profile team#prod")),
                ("[profile prod] # was [prod]", Some("profile prod")),
                // Not a header kurama can name: its keys belong to nobody.
                ("[profile prod", None),
                ("[profile prod] live", None),
                ("[]", None),
            ] {
                let content = format!("[profile dev]\nrole_arn = Dev\n{header}\nrole_arn = Prod\n");
                let sections = parse_ini_content(&content);
                assert_eq!(sections["profile dev"]["role_arn"], "Dev", "{header}");
                assert_eq!(sections.len(), 1 + usize::from(name.is_some()), "{header}");
                if let Some(name) = name {
                    assert_eq!(sections[name]["role_arn"], "Prod", "{header}");
                }
            }
        }

        #[test]
        fn empty_content() {
            let result = parse_ini_content("");
            assert!(result.is_empty());
        }

        #[test]
        fn single_section() {
            let content = "[default]\nregion = us-east-1";
            let result = parse_ini_content(content);

            assert_eq!(result.len(), 1);
            assert_eq!(result["default"]["region"], "us-east-1");
        }

        #[test]
        fn multiple_sections() {
            let content = r#"
[default]
region = us-east-1

[profile admin]
role_arn = arn:aws:iam::123456789012:role/Admin
source_profile = default
"#;
            let result = parse_ini_content(content);

            assert_eq!(result.len(), 2);
            assert!(result.contains_key("default"));
            assert!(result.contains_key("profile admin"));
        }

        #[test]
        fn ignores_comments() {
            let content = r#"
# Comment line
[default]
region = us-east-1
; Another comment
output = json
"#;
            let result = parse_ini_content(content);

            assert_eq!(result.len(), 1);
            assert_eq!(result["default"].len(), 2);
        }

        #[test]
        fn handles_whitespace() {
            let content = "  [default]  \n  region  =  us-west-2  ";
            let result = parse_ini_content(content);

            assert_eq!(result["default"]["region"], "us-west-2");
        }

        #[test]
        fn handles_equals_in_value() {
            let content = "[default]\nkey = value=with=equals";
            let result = parse_ini_content(content);

            assert_eq!(result["default"]["key"], "value=with=equals");
        }
    }

    mod parse_aws_profiles_tests {
        use super::*;

        #[test]
        fn parses_profile_with_role() {
            let content = r#"
[profile admin]
role_arn = arn:aws:iam::123456789012:role/Admin
source_profile = default
mfa_serial = arn:aws:iam::123456789012:mfa/user
duration_seconds = 3600
external_id = kurama:partner-1
"#;
            let admin = &parse_aws_profiles(content, "")["admin"];

            assert!(admin.can_assume_role());
            assert!(admin.requires_mfa());
            assert_eq!(admin.source_profile(), Some("default"));
            assert_eq!(admin.duration_seconds(), Some(3600));
            assert_eq!(admin.external_id(), Some("kurama:partner-1"));
        }

        /// The AWS SDK reads its own from both files, or sends none.
        #[test]
        fn the_external_id_is_that_of_a_role_kurama_assumes() {
            const CONFIG: &str = "[profile token]\nrole_arn = r\nweb_identity_token_file = t\nexternal_id = x\n\
                 [profile sso]\nsso_account_id = 1\nexternal_id = x\n[profile both]\nexternal_id = x\n";
            let profiles = parse_aws_profiles(CONFIG, "[both]\nrole_arn = r\n");
            for name in ["token", "sso", "both"] {
                assert_eq!(profiles[name].external_id(), None, "{name}");
            }
        }

        #[test]
        fn skips_unknown_sections() {
            let content = r#"
[default]
region = us-east-1

[sso-session my-sso]
sso_start_url = https://example.awsapps.com/start
"#;
            let profiles = parse_aws_profiles(content, "");

            assert_eq!(profiles.len(), 1);
            assert!(profiles.contains_key("default"));
        }

        #[test]
        fn ignores_invalid_duration() {
            let content = "[profile test]\nduration_seconds = 100"; // Below minimum
            let profiles = parse_aws_profiles(content, "");

            assert!(profiles["test"].duration_seconds().is_none());
        }

        #[test]
        fn a_profile_without_a_region_takes_that_of_default() {
            let content =
                "[default]\nregion = us-east-1\n[profile a]\n[profile b]\nregion = eu-west-1\n";
            let profiles = parse_aws_profiles(content, "[c]\n");

            assert_eq!(profiles["a"].region_raw(), Some("us-east-1"));
            assert_eq!(profiles["b"].region_raw(), Some("eu-west-1"));
            assert_eq!(profiles["c"].region_raw(), Some("us-east-1"));
            assert_eq!(
                parse_aws_profiles("[profile a]\n", "")["a"].region_raw(),
                None
            );
        }

        #[test]
        fn the_credentials_file_adds_names_and_counts_first() {
            let config = "[profile \"dev\"]\nRole_ARN = Dev\nsource_profile = a\nregion = a\n\
                 mfa_serial = Mfa\nduration_seconds = 900\n[profile\tops]\n[other]\n";
            let credentials = "[default]\nmfa_serial = Other\n[dev]\nrole_arn = Other\n\
                 source_profile = b\nregion = b\nmfa_serial = Other\nduration_seconds = 1800\n\
                 [ops]\nrole_arn = Other\nsource_profile = b\n\
                 [a b]\n[profile work]\n[client]\nregion = b\nsso_account_id = 1\n";
            let profiles = parse_aws_profiles(config, credentials);
            let mut names: Vec<&String> = profiles.keys().collect();
            names.sort();

            assert_eq!(names, ["client", "default", "dev", "ops"]);
            assert!(profiles["client"].is_credentials_only());
            assert_eq!(profiles["client"].region_raw(), Some("b"));
            assert!(profiles["client"].auth().sso().is_some());
            // A profile on every machine, whatever file names it.
            assert!(!profiles["default"].is_credentials_only());
            assert!(!profiles["default"].requires_mfa());
            let dev = &profiles["dev"];
            assert!(!dev.is_credentials_only());
            assert_eq!(dev.auth(), &ProfileAuth::Role("Other".into()));
            assert_eq!(dev.source_profile(), Some("b"));
            assert_eq!(dev.region_raw(), Some("b"));
            assert_eq!(dev.mfa_serial_raw(), Some("Mfa"));
            assert_eq!(dev.duration_seconds(), Some(900));
            assert_eq!(
                profiles["ops"].auth(),
                &ProfileAuth::SdkRole("Other".into())
            );
        }

        /// But for `[default]`, which never does beside `[profile default]`.
        #[test]
        fn the_last_of_two_sections_of_one_profile_counts() {
            for (first, last) in [
                ("[default]", "[profile default]"),
                ("[default]", "[default]"),
                ("[profile \"default\"]", "[profile default]"),
                ("[profile \"default\"]", "[default]"),
            ] {
                let content = format!("{first}\nrole_arn = First\n{last}\nrole_arn = Last\n");
                for _ in 0..20 {
                    let profiles = parse_aws_profiles(&content, "");
                    assert_eq!(
                        profiles["default"].role_arn_raw(),
                        Some("Last"),
                        "{content}"
                    );
                }
            }
            let content = "[profile default]\nrole_arn = A\n[default]\nrole_arn = B\nregion = r\n";
            let default = &parse_aws_profiles(content, "")["default"];
            assert_eq!(default.role_arn_raw(), Some("A"));
            assert_eq!(default.region_raw(), None);
        }
    }
}
