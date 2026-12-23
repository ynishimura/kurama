//! What `kurama status` reports for a profile: its MFA session state in the
//! local cache, whether the shell holds its credentials, and whether
//! `kurama env` would need a person to act.

use std::collections::BTreeMap;

use crate::domain::types::{TimeDelta, Timestamp};

use super::session_cache::SESSION_REUSE_MARGIN;
use crate::domain::types::{NotKept, Profile, ProfileAuth, SsoRole};

/// What the session cache returned for one MFA device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionLookup {
    /// A session is stored; it may already be expired.
    Cached { expires_at: Timestamp },
    /// The cache could not be read (for example a locked keychain).
    Unreadable,
    /// The cache keeps nothing in this run.
    NotKept(NotKept),
}

/// The login of IAM Identity Center that `aws sso login` keeps in a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SsoLogin {
    Valid {
        expires_at: Timestamp,
    },
    /// `renewable`: the AWS tools get a new one when they use it.
    Expired {
        renewable: bool,
    },
    /// No login, or none that can be read.
    Missing,
}

impl SsoLogin {
    /// Only `aws sso login` makes it one that gives credentials.
    fn needs_human(self) -> bool {
        matches!(self, Self::Expired { renewable: false } | Self::Missing)
    }

    /// Why it gives `profile` no credentials, when it is not valid.
    pub fn describe_lack(self, profile: &str) -> String {
        match self {
            Self::Missing => format!("profile {profile} is not logged in to IAM Identity Center"),
            _ => format!("the IAM Identity Center login of profile {profile} has ended"),
        }
    }
}

/// The session of one profile: of MFA, or of IAM Identity Center.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionState {
    /// The profile has no `mfa_serial`: there is nothing to log in to.
    NotRequired,
    /// `[aws.session_cache] enabled = false`.
    CacheDisabled,
    /// No session is kept between runs, so a login would not change it.
    NotKept(NotKept),
    /// The cache could not be read.
    Unreadable,
    /// No usable session is cached for the profile's MFA device.
    Missing,
    /// A usable session is cached.
    Valid { expires_at: Timestamp },
    /// The login of an SSO profile.
    Sso(SsoLogin),
}

impl SessionState {
    /// When a usable one ends.
    pub fn expires_at(&self) -> Option<Timestamp> {
        match self {
            Self::Valid { expires_at } | Self::Sso(SsoLogin::Valid { expires_at }) => {
                Some(*expires_at)
            }
            _ => None,
        }
    }

    /// Stable identifier for JSON output.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::NotRequired => "not_required",
            Self::CacheDisabled => "cache_disabled",
            Self::NotKept(_) => "not_kept",
            Self::Unreadable => "unreadable",
            Self::Missing | Self::Sso(SsoLogin::Missing) => "missing",
            Self::Valid { .. } | Self::Sso(SsoLogin::Valid { .. }) => "valid",
            Self::Sso(SsoLogin::Expired { .. }) => "expired",
        }
    }
}

/// Status of one profile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileStatus {
    pub name: String,
    pub role_arn: Option<String>,
    /// The role of an SSO profile.
    pub sso: Option<SsoRole>,
    pub region: Option<String>,
    pub mfa_serial: Option<String>,
    /// The shell holds this profile's credentials (`KURAMA_AWS`).
    pub active: bool,
    pub session: SessionState,
    /// `kurama env` would ask a person for the code, or stop with exit code 3
    /// without a terminal: MFA is required, no usable session is cached and
    /// 1Password has no item for the device, or an SSO profile needs a login.
    pub needs_human: bool,
}

/// Everything besides the profile that decides its status.
pub struct StatusInputs<'a> {
    /// Keyed by MFA serial; a device without an entry has no cached session.
    pub sessions: &'a BTreeMap<String, SessionLookup>,
    pub active_profile: Option<&'a str>,
    pub session_cache_enabled: bool,
    /// Whether 1Password has an item for the code of an MFA device.
    pub has_code_item: &'a dyn Fn(&str) -> bool,
    /// The login of an SSO profile, by the profile's name.
    pub find_sso_login: &'a dyn Fn(&str) -> SsoLogin,
    pub now: Timestamp,
}

impl ProfileStatus {
    /// How the profile turns into credentials.
    pub fn auth(&self) -> ProfileAuth {
        match (&self.role_arn, &self.sso) {
            (Some(_), _) => ProfileAuth::Role,
            (None, Some(_)) => ProfileAuth::Sso,
            (None, None) => ProfileAuth::IamUser,
        }
    }
}

pub fn profile_status(profile: &Profile, inputs: &StatusInputs) -> ProfileStatus {
    let session = match profile.mfa_serial_raw() {
        None if profile.sso().is_some() => {
            SessionState::Sso((inputs.find_sso_login)(profile.name()))
        }
        None => SessionState::NotRequired,
        Some(_) if !inputs.session_cache_enabled => SessionState::CacheDisabled,
        Some(serial) => match inputs.sessions.get(serial) {
            Some(SessionLookup::Cached { expires_at })
                if *expires_at - inputs.now > SESSION_REUSE_MARGIN =>
            {
                SessionState::Valid {
                    expires_at: *expires_at,
                }
            }
            Some(SessionLookup::Unreadable) => SessionState::Unreadable,
            Some(SessionLookup::NotKept(reason)) => SessionState::NotKept(*reason),
            _ => SessionState::Missing,
        },
    };
    let needs_human = match session {
        SessionState::NotRequired | SessionState::Valid { .. } => false,
        SessionState::Sso(login) => login.needs_human(),
        _ => !profile
            .mfa_serial_raw()
            .is_some_and(|serial| (inputs.has_code_item)(serial)),
    };
    ProfileStatus {
        name: profile.name().to_string(),
        role_arn: profile.role_arn_raw().map(str::to_string),
        sso: profile.sso().cloned(),
        region: profile.region_raw().map(str::to_string),
        mfa_serial: profile.mfa_serial_raw().map(str::to_string),
        active: inputs.active_profile == Some(profile.name()),
        session,
        needs_human,
    }
}

/// Short text for a session column: `-`, `none`, `valid (11h 59m)`, ...
pub fn describe_session(session: &SessionState, now: Timestamp) -> String {
    match session {
        SessionState::NotRequired => "-".to_string(),
        SessionState::CacheDisabled => "cache disabled".to_string(),
        SessionState::NotKept(_) => "not kept".to_string(),
        SessionState::Unreadable => "unreadable".to_string(),
        SessionState::Missing | SessionState::Sso(SsoLogin::Missing) => "none".to_string(),
        SessionState::Sso(SsoLogin::Expired { renewable: true }) => {
            "expired (refreshable)".to_string()
        }
        SessionState::Sso(SsoLogin::Expired { renewable: false }) => "expired".to_string(),
        SessionState::Valid { expires_at } | SessionState::Sso(SsoLogin::Valid { expires_at }) => {
            format!("valid ({})", describe_remaining(*expires_at, now))
        }
    }
}

/// Time left until `expires_at`: `11h 59m`, `59m`, `0m` once expired.
pub fn describe_remaining(expires_at: Timestamp, now: Timestamp) -> String {
    let minutes = (expires_at - now).num_minutes().max(0);
    if minutes >= 60 {
        format!("{}h {}m", minutes / 60, minutes % 60)
    } else {
        format!("{minutes}m")
    }
}

/// How close a credential is to its end, for a screen that shows the time
/// left.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Expiry {
    Later,
    /// Less than `EXPIRY_WARNING` left.
    Soon,
    Expired,
}

/// Under this much time left a credential is about to expire.
pub const EXPIRY_WARNING: TimeDelta = TimeDelta::minutes(15);

/// Where `expires_at` stands at `now`.
fn expiry(expires_at: Timestamp, now: Timestamp) -> Expiry {
    let left = expires_at - now;
    if left <= TimeDelta::ZERO {
        Expiry::Expired
    } else if left < EXPIRY_WARNING {
        Expiry::Soon
    } else {
        Expiry::Later
    }
}

/// `<label> 1h 30m`, or `<label> expired`, with where it stands.
pub fn describe_time_left(label: &str, expires_at: Timestamp, now: Timestamp) -> (String, Expiry) {
    let state = expiry(expires_at, now);
    let text = match state {
        Expiry::Expired => format!("{label} expired"),
        Expiry::Soon | Expiry::Later => {
            format!("{label} {}", describe_remaining(expires_at, now))
        }
    };
    (text, state)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn time_left_turns_soon_under_15_minutes_and_expired_at_0() {
        let at =
            |seconds: i64| describe_time_left("MFA", now() + TimeDelta::seconds(seconds), now());
        assert_eq!(at(90 * 60), ("MFA 1h 30m".to_string(), Expiry::Later));
        assert_eq!(at(15 * 60), ("MFA 15m".to_string(), Expiry::Later));
        assert_eq!(at(15 * 60 - 1), ("MFA 14m".to_string(), Expiry::Soon));
        assert_eq!(at(1), ("MFA 0m".to_string(), Expiry::Soon));
        assert_eq!(at(0), ("MFA expired".to_string(), Expiry::Expired));
        assert_eq!(at(-60), ("MFA expired".to_string(), Expiry::Expired));
    }

    const SERIAL: &str = "arn:aws:iam::123456789012:mfa/user";

    fn now() -> Timestamp {
        Timestamp::from_timestamp(1_800_000_000, 0).unwrap()
    }

    fn mfa_profile() -> Profile {
        Profile::new("ops")
            .with_role_arn_raw("arn:aws:iam::123456789012:role/Ops")
            .with_region_raw("ap-northeast-1")
            .with_mfa_serial_raw(SERIAL)
    }

    #[test]
    fn a_profile_without_role_arn_reports_itself_as_an_iam_user() {
        let user = status_with(
            &Profile::new("uploader").with_mfa_serial_raw(SERIAL),
            None,
            true,
            false,
        );
        assert_eq!(user.auth(), ProfileAuth::IamUser);
        assert!(user.role_arn.is_none());
        assert_eq!(user.session, SessionState::Missing);
        assert!(user.needs_human);
        let role = status_with(&mfa_profile(), None, true, true);
        assert_eq!(role.auth(), ProfileAuth::Role);
    }

    fn status_with(
        profile: &Profile,
        lookup: Option<SessionLookup>,
        cache_enabled: bool,
        has_code_item: bool,
    ) -> ProfileStatus {
        let sessions: BTreeMap<String, SessionLookup> = lookup
            .into_iter()
            .map(|lookup| (SERIAL.to_string(), lookup))
            .collect();
        profile_status(
            profile,
            &StatusInputs {
                sessions: &sessions,
                active_profile: Some("ops"),
                session_cache_enabled: cache_enabled,
                has_code_item: &|serial| has_code_item && serial == SERIAL,
                find_sso_login: &|_| SsoLogin::Missing,
                now: now(),
            },
        )
    }

    #[test]
    fn profile_without_mfa_needs_no_login() {
        let status = status_with(&Profile::new("dev"), None, true, false);
        assert_eq!(status.session, SessionState::NotRequired);
        assert!(!status.needs_human);
        assert!(!status.active);
    }

    #[test]
    fn cached_session_outside_the_reuse_margin_is_valid() {
        let expires_at = now() + TimeDelta::hours(2);
        let status = status_with(
            &mfa_profile(),
            Some(SessionLookup::Cached { expires_at }),
            true,
            false,
        );
        assert_eq!(status.session, SessionState::Valid { expires_at });
        assert!(!status.needs_human);
        assert!(status.active);
        assert_eq!(status.mfa_serial.as_deref(), Some(SERIAL));
        assert_eq!(status.region.as_deref(), Some("ap-northeast-1"));
    }

    #[rstest::rstest]
    #[case(60)]
    #[case(-3600)]
    fn session_inside_the_reuse_margin_is_missing(#[case] remaining_secs: i64) {
        let status = status_with(
            &mfa_profile(),
            Some(SessionLookup::Cached {
                expires_at: now() + TimeDelta::seconds(remaining_secs),
            }),
            true,
            true,
        );
        assert_eq!(status.session, SessionState::Missing);
    }

    #[rstest::rstest]
    #[case(None, true, SessionState::Missing)]
    #[case(Some(SessionLookup::Unreadable), true, SessionState::Unreadable)]
    #[case(None, false, SessionState::CacheDisabled)]
    #[case(
        Some(SessionLookup::NotKept(NotKept::NotOptedIn)),
        true,
        SessionState::NotKept(NotKept::NotOptedIn)
    )]
    fn without_a_usable_session_a_person_acts_only_when_no_item_has_the_code(
        #[case] lookup: Option<SessionLookup>,
        #[case] cache_enabled: bool,
        #[case] expected: SessionState,
    ) {
        let manual = status_with(&mfa_profile(), lookup.clone(), cache_enabled, false);
        let onepassword = status_with(&mfa_profile(), lookup, cache_enabled, true);
        assert_eq!(manual.session, expected);
        assert!(manual.needs_human);
        assert!(!onepassword.needs_human);
    }

    #[rstest::rstest]
    #[case(SessionState::NotRequired, "-")]
    #[case(SessionState::CacheDisabled, "cache disabled")]
    #[case(SessionState::NotKept(NotKept::NotOptedIn), "not kept")]
    #[case(SessionState::Unreadable, "unreadable")]
    #[case(SessionState::Missing, "none")]
    #[case(SessionState::Sso(SsoLogin::Missing), "none")]
    #[case(SessionState::Sso(SsoLogin::Expired { renewable: true }), "expired (refreshable)")]
    #[case(SessionState::Sso(SsoLogin::Expired { renewable: false }), "expired")]
    #[case(SessionState::Sso(SsoLogin::Valid { expires_at: now() + TimeDelta::minutes(59) }), "valid (59m)")]
    #[case(SessionState::Valid { expires_at: now() + TimeDelta::minutes(719) }, "valid (11h 59m)")]
    #[case(SessionState::Valid { expires_at: now() + TimeDelta::minutes(59) }, "valid (59m)")]
    fn session_descriptions(#[case] session: SessionState, #[case] expected: &str) {
        assert_eq!(describe_session(&session, now()), expected);
    }

    #[test]
    fn remaining_time_is_hours_and_minutes_and_never_negative() {
        assert_eq!(
            describe_remaining(now() + TimeDelta::minutes(719), now()),
            "11h 59m"
        );
        assert_eq!(
            describe_remaining(now() + TimeDelta::minutes(59), now()),
            "59m"
        );
        assert_eq!(
            describe_remaining(now() - TimeDelta::minutes(5), now()),
            "0m"
        );
    }
}
