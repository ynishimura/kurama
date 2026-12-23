//! Parses the text of the AWS files into profiles; no I/O.

use crate::domain::Profile;
use crate::domain::types::{ProfileAuth, SessionDuration, SsoRole};
use std::collections::HashMap;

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

/// The settings that name what signs for the role of a profile, but for a
/// `source_profile`. As in the AWS CLI, `~/.aws/credentials` may have all three,
/// and counts first.
const ROLE_SOURCES: [&str; 2] = ["web_identity_token_file", "credential_source"];

/// The profiles of `~/.aws/config`, and one for each name only
/// `~/.aws/credentials` has. What a profile is comes from the config file, but
/// for the source of its role; of two sections of one profile from the last, as
/// in the AWS CLI. One without a region takes that of `default`.
pub fn parse_aws_profiles(config: &str, credentials: &str) -> HashMap<String, Profile> {
    let mut profiles = HashMap::new();
    let credentials: HashMap<_, _> = parse_ini_content(credentials).into_iter().collect();
    for (section, mut properties) in parse_ini_content(config) {
        if let Some(name) = config_profile_name(&section) {
            for key in ROLE_SOURCES.into_iter().chain(["source_profile"]) {
                if let Some(value) = credentials.get(name).and_then(|own| own.get(key)) {
                    properties.insert(key.to_owned(), value.clone());
                }
            }
            let mut profile = Profile::new(name);
            profile.set_auth(read_auth(|key| properties.get(key).map(String::as_str)));
            for (key, value) in properties {
                apply_profile_property(&mut profile, &key, &value);
            }
            profiles.insert(name.to_owned(), profile);
        }
    }
    for (name, mut properties) in credentials {
        if is_sdk_name(&name) && !profiles.contains_key(&name) {
            let profile = Profile::of_credentials_file(&name, properties.remove("region"));
            profiles.insert(name, profile);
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
    match own("role_arn") {
        Some(role_arn) if ROLE_SOURCES.iter().any(|key| get(key).is_some()) => {
            ProfileAuth::SdkRole(role_arn)
        }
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

/// Whether the AWS SDK takes a profile of this name; it drops the section of
/// any other.
fn is_sdk_name(name: &str) -> bool {
    name.chars()
        .all(|c| c.is_ascii_alphanumeric() || "_-/.%@:+".contains(c))
}

/// Apply a single property to a profile
///
/// Validates values where appropriate (e.g., duration_seconds).
fn apply_profile_property(profile: &mut Profile, key: &str, value: &str) {
    match key {
        "source_profile" => profile.set_source_profile(value),
        "mfa_serial" => profile.set_mfa_serial(value),
        "region" => profile.set_region(value),
        "role_session_name" => profile.set_role_session_name(value),
        "duration_seconds" => {
            if let Some(duration) = parse_duration_seconds(value) {
                profile.set_duration_seconds(duration);
            }
        }
        _ => {
            // Unknown properties are silently ignored
            // This allows forward compatibility with new AWS config options
        }
    }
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
"#;
            let admin = &parse_aws_profiles(content, "")["admin"];

            assert!(admin.can_assume_role());
            assert!(admin.requires_mfa());
            assert_eq!(admin.source_profile(), Some("default"));
            assert_eq!(admin.duration_seconds(), Some(3600));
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
        fn the_credentials_file_adds_names_keys_and_a_region() {
            let config = "[profile \"dev\"]\nRole_ARN = Dev\n[profile\tops]\n[other]\n";
            let credentials = "[default]\nmfa_serial = Mfa\n[dev]\nrole_arn = Other\n\
                 region = eu-west-1\n[ops]\nrole_arn = Other\ncredential_source = Environment\n\
                 [a b]\n[profile work]\n\
                 [client]\nregion = eu-west-2\nrole_arn = Other\n";
            let profiles = parse_aws_profiles(config, credentials);
            let mut names: Vec<&String> = profiles.keys().collect();
            names.sort();

            assert_eq!(names, ["client", "default", "dev", "ops"]);
            assert!(profiles["client"].is_credentials_only());
            assert_eq!(profiles["client"].region_raw(), Some("eu-west-2"));
            assert!(!profiles["client"].can_assume_role());
            // A profile on every machine, whatever file names it.
            assert!(!profiles["default"].is_credentials_only());
            assert!(!profiles["default"].requires_mfa());
            assert!(!profiles["dev"].is_credentials_only());
            assert_eq!(profiles["dev"].role_arn_raw(), Some("Dev"));
            assert_eq!(profiles["dev"].region_raw(), None);
            assert!(!profiles["ops"].is_credentials_only());
            assert_eq!(profiles["ops"].auth(), &ProfileAuth::IamUser);
        }

        /// Its keys are there, and what the AWS tools get them by may be too.
        #[test]
        fn the_credentials_file_may_name_the_source_of_a_role() {
            let config = "[profile dev]\nrole_arn = Dev\nsource_profile = config\n";
            let dev = |credentials: &str| {
                let credentials = format!("[dev]\n{credentials} = credentials\n");
                parse_aws_profiles(config, &credentials)["dev"].clone()
            };
            assert_eq!(dev("source_profile").source_profile(), Some("credentials"));
            for source in ["web_identity_token_file", "credential_source"] {
                assert_eq!(dev(source).auth(), &ProfileAuth::SdkRole("Dev".into()));
            }
        }

        /// As the AWS CLI does; in any order of a map it would be now one,
        /// now the other.
        #[test]
        fn the_last_of_two_sections_of_one_profile_counts() {
            for (first, last) in [
                ("[default]", "[profile default]"),
                ("[profile default]", "[default]"),
                ("[profile \"default\"]", "[profile default]"),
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
        }
    }
}
