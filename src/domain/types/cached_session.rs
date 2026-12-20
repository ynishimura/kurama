//! `CachedSession`: the MFA-authenticated session from GetSessionToken, zeroized on drop and redacted in `Debug`.

use crate::domain::types::Timestamp;
use serde::{Deserialize, Serialize};
use zeroize::{Zeroize, ZeroizeOnDrop};

/// MFA-authenticated IAM-user session returned by GetSessionToken.
#[derive(Clone, Serialize, Deserialize, Zeroize, ZeroizeOnDrop)]
pub struct CachedSession {
    pub access_key_id: String,
    pub secret_access_key: String,
    pub session_token: String,
    #[zeroize(skip)]
    pub expiration: Timestamp,
}

impl std::fmt::Debug for CachedSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CachedSession")
            .field("access_key_id", &"****")
            .field("expiration", &self.expiration)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cached_session_reads_the_previous_releases_nanosecond_expiration() {
        let old = r#"{"access_key_id":"test","secret_access_key":"fixture","session_token":"sample","expiration":"2030-01-01T12:00:00.123456789Z"}"#;
        let session: CachedSession = serde_json::from_str(old).unwrap();
        assert_eq!(
            session.expiration,
            Timestamp::from_timestamp(1_893_499_200, 123_456_789).unwrap()
        );
        assert_eq!(serde_json::to_string(&session).unwrap(), old);
    }

    #[test]
    fn cached_session_debug_redacts_credentials() {
        let session = CachedSession {
            access_key_id: "ASIAEXAMPLE123456".into(),
            secret_access_key: "sensitive-secret".into(),
            session_token: "sensitive-token".into(),
            expiration: Timestamp::from_timestamp(1800000000, 0).unwrap(),
        };
        let debug = format!("{session:?}");
        assert!(!debug.contains(&session.access_key_id));
        assert!(!debug.contains(&session.secret_access_key));
        assert!(!debug.contains(&session.session_token));
        assert!(debug.contains("expiration"));
    }
}
