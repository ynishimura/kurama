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
    Sso {
        profile: String,
        /// `sso_account_id` and `sso_role_name` of that profile.
        account_id: String,
        role_name: String,
        portal: Box<SsoPortal>,
        login: SsoLogin,
    },
    /// Neither an AWS file nor 1Password has keys for this profile. The role of
    /// an instance may sign yet: only the SDK sees one.
    Missing(String),
    /// Out of reach, for this reason, until a person changes an AWS file.
    Unusable(String),
}

/// Where the login of a profile comes from.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SsoPortal {
    pub start_url: String,
    pub region: String,
    /// The `[sso-session]`. The legacy form has none: its profile holds the
    /// start URL itself, and its login is never renewed.
    pub session: Option<String>,
    /// The `sso_registration_scopes` of the session.
    pub scopes: Vec<String>,
}

impl SsoPortal {
    /// The scope a login needs to list the accounts and to get the credentials
    /// of a role.
    pub const ACCOUNT_ACCESS: &str = "sso:account:access";

    /// What the AWS tools know its login by: every profile of it has the same.
    pub fn login_name(&self) -> &str {
        self.session.as_deref().unwrap_or(&self.start_url)
    }
}

/// The login of IAM Identity Center, which the AWS tools keep in a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SsoLogin {
    Valid {
        expires_at: Timestamp,
    },
    /// `renewable`: a run gets a new one without a person, unless IAM
    /// Identity Center has ended the session behind it.
    Expired {
        renewable: bool,
    },
    /// No login, or none that can be read.
    Missing,
}

/// Why a run gets no keys, and what changes it, if a command does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeysLack {
    pub reason: String,
    pub remedy: Option<Remedy>,
}

/// What a person runs to get the keys.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Remedy {
    /// `kurama login`, for the login of this SSO profile.
    SignIn {
        profile: String,
        option: Option<&'static str>,
    },
    /// `aws configure`, for the access key of this profile.
    Configure(String),
}

impl Remedy {
    pub fn command(&self) -> String {
        match self {
            Self::SignIn { profile, option } => {
                let option = option.map(|option| format!(" {option}"));
                let option = option.unwrap_or_default();
                format!("kurama login {}{option}", shell_quote(profile))
            }
            Self::Configure(profile) if profile == "default" => "aws configure".into(),
            Self::Configure(profile) => {
                format!("aws configure --profile {}", shell_quote(profile))
            }
        }
    }
}

impl SigningKeys {
    /// What only a person can change before these keys sign.
    pub fn lack(&self) -> Option<KeysLack> {
        match self {
            Self::Missing(profile) => Some(KeysLack {
                reason: format!("neither the AWS files nor 1Password has keys for {profile}"),
                remedy: Some(Remedy::Configure(profile.clone())),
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
            Self::Sso { profile, login, .. } => match login {
                SsoLogin::Valid { .. } | SsoLogin::Expired { renewable: true } => None,
                SsoLogin::Expired { renewable: false } | SsoLogin::Missing => {
                    Some(KeysLack::of_unusable_login(profile, *login))
                }
            },
            Self::Unusable(reason) => Some(KeysLack {
                reason: reason.clone(),
                remedy: None,
            }),
            Self::Sdk | Self::OnePassword | Self::Missing(_) => None,
        }
    }
}

impl KeysLack {
    /// `reason` says what is wrong with the login of the SSO profile `profile`.
    pub fn of_login(profile: &str, option: Option<&'static str>, reason: String) -> Self {
        Self {
            reason,
            remedy: Some(Remedy::SignIn {
                profile: profile.to_owned(),
                option,
            }),
        }
    }

    /// For a login that is not there or has ended.
    pub fn of_unusable_login(profile: &str, login: SsoLogin) -> Self {
        let reason = match login {
            SsoLogin::Missing => {
                format!("profile {profile} is not logged in to IAM Identity Center")
            }
            SsoLogin::Valid { .. } | SsoLogin::Expired { .. } => {
                format!("the IAM Identity Center login of profile {profile} has ended")
            }
        };
        Self::of_login(profile, None, reason)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lack_names_the_command_that_ends_it() {
        let command_of = |lack: &KeysLack| lack.remedy.as_ref().map(Remedy::command);
        let without_mfa = Profile::new("p");
        let with_mfa = Profile::new("p").with_mfa_serial_raw("arn:mfa");
        let sso = |login| SigningKeys::Sso {
            profile: "corp a".into(),
            account_id: String::new(),
            role_name: String::new(),
            portal: Default::default(),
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
                Some("kurama login 'corp a'"),
            ),
            (
                sso(SsoLogin::Expired { renewable: false }),
                "the IAM Identity Center login of profile corp a has ended",
                Some("kurama login 'corp a'"),
            ),
            (SigningKeys::Unusable("why".into()), "why", None),
        ] {
            let lack = keys.lack().unwrap();
            assert_eq!(
                (lack.reason.as_str(), command_of(&lack).as_deref()),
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
            assert_eq!(command_of(&keys.lack().unwrap()).as_deref(), Some(command));
            // The role of an instance signs, but it is no IAM user.
            assert_eq!(keys.lack_for(&without_mfa), None);
            assert_eq!(keys.lack_for(&with_mfa), keys.lack());
        }
    }
}
