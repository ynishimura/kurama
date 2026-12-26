//! What `kurama status` reports for a profile: its MFA session state in the
//! local cache, whether the shell holds its credentials, and whether
//! `kurama env` would need a person to act.

use std::collections::BTreeMap;

use crate::domain::types::{TimeDelta, Timestamp};

use super::session_cache::SESSION_REUSE_MARGIN;
use crate::domain::types::{KeysLack, NotKept, Profile, ProfileAuth, SigningKeys, SsoLogin};

/// What the session cache returned for one MFA device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionLookup {
    /// A session is stored; it may already be expired.
    Cached { expires_at: Timestamp },
    /// One is stored, and macOS lets this build read it only after it asked
    /// the person, which nothing does before the session is used.
    StoredUnreadable,
    /// Why the cache could not be read (for example a locked keychain).
    Unreadable(String),
    /// The cache keeps nothing in this run.
    NotKept(NotKept),
}

/// The session of one profile: of MFA, or of IAM Identity Center.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionState {
    /// The profile has no `mfa_serial`: there is nothing to log in to.
    NotRequired,
    /// `[aws.session_cache] enabled = false`.
    CacheDisabled,
    /// One is stored that this build may not read before macOS asked.
    StoredUnreadable,
    /// No session is kept between runs, so a login would not change it.
    NotKept(NotKept),
    /// Why the cache could not be read.
    Unreadable(String),
    /// No usable session is cached for the profile's MFA device.
    Missing,
    /// A usable session is cached.
    Valid { expires_at: Timestamp },
    /// The login of an SSO profile.
    Sso(SsoLogin),
    /// The settings of a profile that needs one lead to none.
    Unusable,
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
            Self::StoredUnreadable => "stored_unreadable",
            Self::Unreadable(_) => "unreadable",
            Self::Missing | Self::Sso(SsoLogin::Missing) => "missing",
            Self::Valid { .. } | Self::Sso(SsoLogin::Valid { .. }) => "valid",
            Self::Sso(SsoLogin::Expired { .. }) => "expired",
            Self::Unusable => "unusable",
        }
    }
}

/// Status of one profile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileStatus {
    pub name: String,
    /// How it turns into credentials.
    pub auth: ProfileAuth,
    pub region: Option<String>,
    pub mfa_serial: Option<String>,
    pub external_id: Option<String>,
    /// The shell holds this profile's credentials (`KURAMA_AWS`).
    pub active: bool,
    pub session: SessionState,
    /// Where the keys are that sign for it.
    pub keys: SigningKeys,
    /// MFA is required, no usable session is cached and 1Password has no item
    /// for the device: only a person has the code.
    pub needs_code: bool,
}

/// Everything besides the profile that decides its status.
pub struct StatusInputs<'a> {
    /// Keyed by MFA serial; a device without an entry has no cached session.
    pub sessions: &'a BTreeMap<String, SessionLookup>,
    pub active_profile: Option<&'a str>,
    pub session_cache_enabled: bool,
    /// Whether 1Password has an item for the code of an MFA device.
    pub has_code_item: &'a dyn Fn(&str) -> bool,
    pub find_keys: &'a dyn Fn(&Profile) -> SigningKeys,
    pub now: Timestamp,
}

impl ProfileStatus {
    /// Why no keys sign for the profile.
    pub fn lack(&self) -> Option<KeysLack> {
        self.keys.lack()
    }

    /// `kurama env` would ask a person for the code, or stop with exit code 3
    /// until one acts.
    pub fn needs_human(&self) -> bool {
        self.needs_code || self.lack().is_some()
    }
}

pub fn profile_status(profile: &Profile, inputs: &StatusInputs) -> ProfileStatus {
    let keys = (inputs.find_keys)(profile);
    let session = match profile.mfa_serial_raw() {
        None => match (profile.auth(), &keys) {
            (ProfileAuth::Sso(_), SigningKeys::Sso { login, .. }) => SessionState::Sso(*login),
            (ProfileAuth::Sso(_), SigningKeys::Unusable(_)) => SessionState::Unusable,
            _ => SessionState::NotRequired,
        },
        Some(_) if matches!(keys, SigningKeys::Unusable(_)) => SessionState::Unusable,
        Some(_) if !inputs.session_cache_enabled => SessionState::CacheDisabled,
        Some(serial) => match inputs.sessions.get(serial) {
            // Without keys of its own the session is one that others got.
            Some(SessionLookup::Cached { expires_at })
                if *expires_at - inputs.now > SESSION_REUSE_MARGIN && keys.lack().is_none() =>
            {
                SessionState::Valid {
                    expires_at: *expires_at,
                }
            }
            Some(SessionLookup::StoredUnreadable) => SessionState::StoredUnreadable,
            Some(SessionLookup::Unreadable(why)) => SessionState::Unreadable(why.clone()),
            Some(SessionLookup::NotKept(reason)) => SessionState::NotKept(*reason),
            _ => SessionState::Missing,
        },
    };
    let needs_code = session.expires_at().is_none()
        && profile
            .mfa_serial_raw()
            .is_some_and(|serial| !(inputs.has_code_item)(serial));
    ProfileStatus {
        name: profile.name().to_string(),
        auth: profile.auth().clone(),
        region: profile.region_raw().map(str::to_string),
        mfa_serial: profile.mfa_serial_raw().map(str::to_string),
        external_id: profile.external_id().map(str::to_string),
        active: inputs.active_profile == Some(profile.name()),
        session,
        keys,
        needs_code,
    }
}

/// Of an entry this build may not read by itself: whoever uses it is asked.
pub const MACOS_ASKS: &str = "stored, macOS asks";

/// Short text for a session column: `-`, `none`, `valid (11h 59m)`, ...
pub fn describe_session(session: &SessionState, now: Timestamp) -> String {
    match session {
        SessionState::NotRequired => "-".to_string(),
        SessionState::CacheDisabled => "cache disabled".to_string(),
        SessionState::NotKept(_) => "not kept".to_string(),
        SessionState::StoredUnreadable => MACOS_ASKS.to_string(),
        SessionState::Unreadable(_) => "unreadable".to_string(),
        SessionState::Unusable => "unusable".to_string(),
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
        assert_eq!(user.auth, ProfileAuth::IamUser);
        assert_eq!(user.session, SessionState::Missing);
        assert!(user.needs_human());
        let role = status_with(&mfa_profile(), None, true, true);
        assert!(matches!(role.auth, ProfileAuth::Role(_)));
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
                find_keys: &|_| SigningKeys::Sdk,
                now: now(),
            },
        )
    }

    #[test]
    fn profile_without_mfa_needs_no_login() {
        let status = status_with(&Profile::new("dev"), None, true, false);
        assert_eq!(status.session, SessionState::NotRequired);
        assert!(!status.needs_human());
        assert!(!status.active);
    }

    /// An SSO profile without a login to speak of is told apart from one that
    /// a login helps; a cached MFA session signs for no profile whose keys do not.
    #[test]
    fn the_keys_decide_with_the_session() {
        let status = |profile: &Profile, keys: SigningKeys, sessions: &BTreeMap<_, _>| {
            profile_status(
                profile,
                &StatusInputs {
                    sessions,
                    active_profile: None,
                    session_cache_enabled: true,
                    has_code_item: &|_| true,
                    find_keys: &|_| keys.clone(),
                    now: now(),
                },
            )
        };
        let mut corp = Profile::new("corp");
        corp.set_auth(ProfileAuth::Sso(Default::default()));
        let unusable = SigningKeys::Unusable("no sso_region".into());
        let ended = SigningKeys::Sso {
            profile: "corp".into(),
            account_id: String::new(),
            role_name: String::new(),
            portal: Default::default(),
            login: SsoLogin::Missing,
        };
        let none = BTreeMap::new();
        for (keys, session) in [
            (&unusable, SessionState::Unusable),
            (&ended, SessionState::Sso(SsoLogin::Missing)),
        ] {
            let status = status(&corp, keys.clone(), &none);
            assert_eq!(status.session, session);
            assert!(status.needs_human() && !status.needs_code);
        }
        let expires_at = now() + TimeDelta::hours(2);
        let cached = [(SERIAL.to_string(), SessionLookup::Cached { expires_at })].into();
        let missing = SigningKeys::Missing("default".into());
        for (keys, session) in [
            (unusable, SessionState::Unusable),
            (missing, SessionState::Missing),
        ] {
            for sessions in [&none, &cached] {
                let status = status(&mfa_profile(), keys.clone(), sessions);
                assert_eq!(status.session, session);
                assert!(status.needs_human());
            }
        }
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
        assert!(!status.needs_human());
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
    #[case(Some(SessionLookup::Unreadable("why".into())), true, SessionState::Unreadable("why".into()))]
    #[case(
        Some(SessionLookup::StoredUnreadable),
        true,
        SessionState::StoredUnreadable
    )]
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
        assert!(manual.needs_human());
        assert!(!onepassword.needs_human());
    }

    #[rstest::rstest]
    #[case(SessionState::NotRequired, "-")]
    #[case(SessionState::CacheDisabled, "cache disabled")]
    #[case(SessionState::NotKept(NotKept::NotOptedIn), "not kept")]
    #[case(SessionState::StoredUnreadable, "stored, macOS asks")]
    #[case(SessionState::Unreadable("why".into()), "unreadable")]
    #[case(SessionState::Missing, "none")]
    #[case(SessionState::Unusable, "unusable")]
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
