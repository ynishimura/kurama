//! Where the keys are that sign for an AWS profile and, where a run gets none, why and what a person does about it. `adapters::aws::sdk_files` decides it for each profile; `status`, `login`, the plan of `api --dry-run`, the home screen and the STS client read it.

use super::{Profile, Timestamp};
use crate::domain::functions::operation_command::shell_quote;

/// Where the keys are that sign for an AWS profile, from the settings alone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SigningKeys {
    /// Where the AWS SDK gets them without a person.
    Sdk,
    /// In a 1Password item.
    OnePassword,
    /// With IAM Identity Center, which gives them for the login of `profile`:
    /// the one that signs in, or the one its `source_profile` leads to.
    Sso { profile: String, login: SsoLogin },
    /// Neither an AWS file nor 1Password has keys for this profile. The role of
    /// an instance may sign yet: only the SDK sees one.
    Missing(String),
    /// Out of reach, for this reason, until a person changes an AWS file.
    Unusable(String),
}

/// The login of IAM Identity Center that `aws sso login` keeps in a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SsoLogin {
    Valid {
        expires_at: Timestamp,
    },
    /// `renewable`: the AWS SDK gets a new one when it uses it.
    Expired {
        renewable: bool,
    },
    /// No login, or none that can be read.
    Missing,
}

/// Why a run gets no keys, and the command that changes it, if one does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeysLack {
    pub reason: String,
    pub command: Option<String>,
}

impl SigningKeys {
    /// What only a person can change before these keys sign.
    pub fn lack(&self) -> Option<KeysLack> {
        match self {
            Self::Missing(profile) => Some(KeysLack {
                reason: format!("neither the AWS files nor 1Password has keys for {profile}"),
                command: Some(match profile.as_str() {
                    "default" => "aws configure".into(),
                    _ => format!("aws configure --profile {}", shell_quote(profile)),
                }),
            }),
            _ => self.certain_lack(),
        }
    }

    /// Why a run of `profile` stops before it asks anyone for anything. Of keys
    /// that are `Missing` only an instance knows, but its role is no IAM user,
    /// whom a profile with an `mfa_serial` takes.
    pub fn lack_for(&self, profile: &Profile) -> Option<KeysLack> {
        match self {
            Self::Missing(_) if !profile.requires_mfa() => None,
            _ => self.lack(),
        }
    }

    /// `lack`, without what `Missing` says.
    fn certain_lack(&self) -> Option<KeysLack> {
        match self {
            Self::Sso { profile, login } => {
                let reason = match login {
                    SsoLogin::Valid { .. } | SsoLogin::Expired { renewable: true } => return None,
                    SsoLogin::Expired { renewable: false } => {
                        format!("the IAM Identity Center login of profile {profile} has ended")
                    }
                    SsoLogin::Missing => {
                        format!("profile {profile} is not logged in to IAM Identity Center")
                    }
                };
                Some(KeysLack::of_login(profile, reason))
            }
            Self::Unusable(reason) => Some(KeysLack {
                reason: reason.clone(),
                command: None,
            }),
            Self::Sdk | Self::OnePassword | Self::Missing(_) => None,
        }
    }
}

impl KeysLack {
    /// `reason` says what is wrong with the login of the SSO profile `profile`.
    pub fn of_login(profile: &str, reason: String) -> Self {
        Self {
            reason,
            command: Some(format!("aws sso login --profile {}", shell_quote(profile))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lack_names_the_command_that_ends_it() {
        let without_mfa = Profile::new("p");
        let with_mfa = Profile::new("p").with_mfa_serial_raw("arn:mfa");
        let sso = |login| SigningKeys::Sso {
            profile: "corp a".into(),
            login,
        };
        let expires_at = Timestamp::from_timestamp(1_800_000_000, 0).unwrap();
        for keys in [
            SigningKeys::Sdk,
            SigningKeys::OnePassword,
            sso(SsoLogin::Valid { expires_at }),
            sso(SsoLogin::Expired { renewable: true }),
        ] {
            assert_eq!(keys.lack(), None, "{keys:?}");
        }
        for (keys, reason, command) in [
            (
                sso(SsoLogin::Missing),
                "profile corp a is not logged in to IAM Identity Center",
                Some("aws sso login --profile 'corp a'"),
            ),
            (
                sso(SsoLogin::Expired { renewable: false }),
                "the IAM Identity Center login of profile corp a has ended",
                Some("aws sso login --profile 'corp a'"),
            ),
            (SigningKeys::Unusable("why".into()), "why", None),
        ] {
            let lack = keys.lack().unwrap();
            assert_eq!(
                (lack.reason.as_str(), lack.command.as_deref()),
                (reason, command)
            );
            for profile in [&without_mfa, &with_mfa] {
                assert_eq!(keys.lack_for(profile), Some(lack.clone()));
            }
        }
        for (name, command) in [
            ("default", "aws configure"),
            ("dev team", "aws configure --profile 'dev team'"),
        ] {
            let keys = SigningKeys::Missing(name.into());
            assert_eq!(keys.lack().unwrap().command.as_deref(), Some(command));
            // The role of an instance signs, but it is no IAM user.
            assert_eq!(keys.lack_for(&without_mfa), None);
            assert_eq!(keys.lack_for(&with_mfa), keys.lack());
        }
    }
}
