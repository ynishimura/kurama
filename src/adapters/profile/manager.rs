//! Which AWS profiles there are, and one of them by name. The functions that
//! read the AWS files say so; the others are pure.

use crate::adapters::config::Config;
use crate::adapters::profile::loader::AwsConfigLoader;
use crate::console::progress_once;
use crate::domain::Profile;
use anyhow::Result;

/// The profile the AWS tools use when none is named.
const DEFAULT_PROFILE: &str = "default";

// =============================================================================
// Pure Functions (No I/O, No State)
// =============================================================================

/// The profiles a command takes by name: those `listed`, or `default` where
/// there is none at all. The AWS SDK can have keys for that name from where
/// kurama does not look (a container's role), so it is taken although no list
/// shows it.
pub fn named_profiles(listed: &[Profile]) -> Vec<Profile> {
    match listed {
        [] => vec![Profile::new(DEFAULT_PROFILE)],
        _ => listed.to_vec(),
    }
}

/// The profile a command is given by `name`.
pub fn find_profile(listed: &[Profile], name: &str) -> Option<Profile> {
    named_profiles(listed)
        .into_iter()
        .find(|profile| profile.name() == name)
}

/// The `profiles` of the AWS files to show, and to look a name up in that can
/// be one of `config` too: without those only the credentials file has under
/// the name of an `[auth.*]`. Where the files name none, `default` if
/// 1Password has keys for it, by the settings: it is not asked.
pub fn listed_profiles(profiles: &[Profile], config: &Config) -> Vec<Profile> {
    let default = Profile::new(DEFAULT_PROFILE);
    if profiles.is_empty() && config.onepassword.keys_item(&default).is_some() {
        return vec![default];
    }
    profiles
        .iter()
        .filter(|profile| {
            !profile.is_credentials_only() || !config.auth.contains_key(profile.name())
        })
        .cloned()
        .collect()
}

// =============================================================================
// I/O Functions (Side Effects)
// =============================================================================

/// The AWS profiles `~/.aws/config` and `~/.aws/credentials` name: all that
/// looking up an `aws_profile` needs.
pub fn load_profiles() -> Result<Vec<Profile>> {
    // The loader reads the files the AWS variables name, wherever they are,
    // and finds nothing when there is no file: ~/.aws is not asked about.
    let (profiles, unreadable) = AwsConfigLoader::new()?.load_profiles()?;
    if let Some(error) = unreadable {
        progress_once!("# {error}; the AWS profiles only it names are left out");
    }
    Ok(profiles.into_values().collect())
}

/// `listed_profiles` of the AWS files.
pub fn list_profiles(config: &Config) -> Result<Vec<Profile>> {
    Ok(listed_profiles(&load_profiles()?, config))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_profiles() -> Vec<Profile> {
        vec![
            Profile::new("default"),
            Profile::new("dev").with_role_arn_raw("arn:aws:iam::123:role/Dev"),
            Profile::new("prod").with_role_arn_raw("arn:aws:iam::456:role/Prod"),
        ]
    }

    #[test]
    fn test_find_profile() {
        let profiles = test_profiles();

        let found = find_profile(&profiles, "dev");
        assert!(found.is_some());
        assert_eq!(found.unwrap().name(), "dev");

        let not_found = find_profile(&profiles, "nonexistent");
        assert!(not_found.is_none());
    }

    #[test]
    fn default_is_found_by_name_only_where_there_is_no_profile_at_all() {
        let found = |profiles: &[Profile], name| find_profile(profiles, name).is_some();
        assert!(found(&[], "default"));
        assert!(!found(&[], "dev"));
        assert!(!found(&[Profile::new("dev")], "default"));
    }
}
