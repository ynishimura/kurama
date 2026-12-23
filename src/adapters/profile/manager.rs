//! Profile manager - Functional profile loading
//!
//! This module provides profile management functionality following functional programming principles:
//! - Pure functions for profile operations
//! - No mutable state
//! - Separation of I/O from pure logic
//!
//! ## Architecture
//!
//! ```text
//! ┌─────────────────────────────────────────────────────────────┐
//! │                    Pure Functions                            │
//! │                                                              │
//! │  named_profiles(listed) -> Vec<Profile>                      │
//! │  find_profile(listed, name) -> Option<Profile>               │
//! └─────────────────────────────────────────────────────────────┘
//!                           ▲
//!                           │
//! ┌─────────────────────────────────────────────────────────────┐
//! │                    I/O Functions                             │
//! │                                                              │
//! │  load_profiles() -> Result<Vec<Profile>>                     │
//! │  list_profiles(onepassword) -> Result<Vec<Profile>>          │
//! │  (Uses AwsConfigLoader internally)                           │
//! └─────────────────────────────────────────────────────────────┘
//! ```

use crate::adapters::config::OnePasswordConfig;
use crate::adapters::profile::loader::AwsConfigLoader;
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

// =============================================================================
// I/O Functions (Side Effects)
// =============================================================================

/// The sections of `~/.aws/config` and `~/.aws/credentials` together, as
/// `aws configure list-profiles` lists them: all that looking a name up
/// needs.
pub fn load_profiles() -> Result<Vec<Profile>> {
    // The loader reads the files the AWS variables name, wherever they are,
    // and finds nothing when there is no file: ~/.aws is not asked about.
    Ok(AwsConfigLoader::new()?
        .load_profiles()?
        .into_values()
        .collect())
}

/// The AWS profiles there are, for whatever shows them: `load_profiles`, or,
/// where the files name none, `default` if 1Password has keys for it.
/// 1Password is not asked: the settings say whether it has an item.
pub fn list_profiles(onepassword: &OnePasswordConfig) -> Result<Vec<Profile>> {
    let profiles = load_profiles()?;
    let in_onepassword =
        onepassword.enabled && onepassword.get_item_for_key(DEFAULT_PROFILE).is_some();
    if profiles.is_empty() && in_onepassword {
        return Ok(vec![Profile::new(DEFAULT_PROFILE)]);
    }
    Ok(profiles)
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
