//! The store that keeps MFA sessions, tokens and pasted keys between runs, chosen once per process, or why there is none.
//!
//! `decide_store` is the whole choice, from plain arguments. A new store is
//! a variant of `Store`, an adapter file, and its own reasons in `NotKept`.

#[cfg(feature = "test-fakes")]
mod file;

use std::ffi::OsString;
use std::sync::OnceLock;

use serde::{Serialize, de::DeserializeOwned};

#[cfg(target_os = "linux")]
use super::kernel_keyring;
#[cfg(target_os = "macos")]
use super::keychain;
use super::secret_service;
use crate::domain::types::{CachedSession, NotKept, OAuthToken, Timestamp};
use crate::ports::StoreError;

pub enum Store {
    /// The macOS login keychain.
    Keychain,
    /// The keyring of a Linux desktop, on its session bus.
    SecretService { bus: String },
    /// What the Linux kernel holds for this user, with or without a desktop.
    KernelKeyring,
    #[cfg(feature = "test-fakes")]
    File(file::FileStore),
}

/// What the choice depends on.
pub struct Run<'a> {
    /// As `std::env::consts::OS` names it.
    pub os: &'a str,
    pub stdin_is_a_terminal: bool,
    pub var: &'a dyn Fn(&str) -> Option<OsString>,
    pub has_file: &'a dyn Fn(&str) -> bool,
    pub open_kernel_keyring: &'a dyn Fn() -> Result<(), NotKept>,
}

impl Run<'_> {
    /// The variable as text; an empty one counts as unset.
    pub fn text(&self, name: &str) -> Option<String> {
        let value = (self.var)(name)?.into_string().ok()?;
        (!value.is_empty()).then_some(value)
    }
}

fn decide_store(run: &Run) -> Result<Store, NotKept> {
    if run.os == "macos" {
        return Ok(Store::Keychain);
    }
    let opted_in = match run.text("KURAMA_SESSION_STORE").as_deref() {
        Some("kernel") => {
            return match (run.open_kernel_keyring)() {
                Err(NotKept::KernelRefused) => Err(NotKept::KernelRefused),
                // A full one is there, and `logout` makes room in it.
                _ => Ok(Store::KernelKeyring),
            };
        }
        Some("secret-service") => true,
        Some(_) => return Err(NotKept::UnknownStore),
        // The older spelling of `secret-service`.
        None => run.text("KURAMA_SECRET_SERVICE").as_deref() == Some("1"),
    };
    let bus = secret_service::find_bus(run, opted_in)?;
    Ok(Store::SecretService { bus })
}

/// A person who names a store kurama does not have made a mistake, and no run
/// starts with it. With every other reason a run goes on and keeps nothing.
pub fn refuse_an_unknown_name() -> Result<(), NotKept> {
    match choose_store() {
        Err(reason @ NotKept::UnknownStore) => Err(reason),
        _ => Ok(()),
    }
}

/// The store of this process, or why it keeps nothing.
pub fn choose_store() -> Result<&'static Store, NotKept> {
    static CHOSEN: OnceLock<Result<Store, NotKept>> = OnceLock::new();
    let chosen = CHOSEN.get_or_init(|| {
        #[cfg(feature = "test-fakes")]
        if let Some(chosen) = file::choose_fake() {
            return chosen;
        }
        decide_store(&Run {
            // A unit test reads the words of the store that is always there.
            os: if cfg!(test) {
                "macos"
            } else {
                std::env::consts::OS
            },
            stdin_is_a_terminal: std::io::IsTerminal::is_terminal(&std::io::stdin()),
            var: &|name| std::env::var_os(name),
            has_file: &|path| std::path::Path::new(path).exists(),
            #[cfg(target_os = "linux")]
            open_kernel_keyring: &|| kernel_keyring::open_keyring().map(drop),
            #[cfg(not(target_os = "linux"))]
            open_kernel_keyring: &|| Err(NotKept::KernelRefused),
        })
    });
    chosen.as_ref().map_err(|reason| *reason)
}

impl Store {
    /// Stable identifier for JSON output.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Keychain => "keychain",
            Self::SecretService { .. } => "secret_service",
            Self::KernelKeyring => "kernel_keyring",
            #[cfg(feature = "test-fakes")]
            Self::File(file) => file.stands_for.as_str(),
        }
    }

    /// What a person calls it.
    pub fn name(&self) -> &'static str {
        match self {
            Self::Keychain => "login keychain",
            Self::SecretService { .. } => "Linux desktop keyring (Secret Service)",
            Self::KernelKeyring => "Linux kernel keyring",
            #[cfg(feature = "test-fakes")]
            Self::File(file) => file.stands_for.name(),
        }
    }

    /// Whether what it keeps is still there after a reboot.
    pub fn is_lasting(&self) -> bool {
        match self {
            Self::Keychain | Self::SecretService { .. } => true,
            Self::KernelKeyring => false,
            #[cfg(feature = "test-fakes")]
            Self::File(file) => file.stands_for.is_lasting(),
        }
    }

    /// What to do when a cache in it fails and `NotKept` does not say why.
    pub fn next_step(&self) -> String {
        match self {
            // Nobody locks it.
            Self::KernelKeyring => "run `kurama logout --all` and retry".into(),
            #[cfg(feature = "test-fakes")]
            Self::File(file) => file.stands_for.next_step(),
            Self::Keychain | Self::SecretService { .. } => format!(
                "unlock the {}, or run `kurama logout --all` and retry",
                self.name()
            ),
        }
    }
}

/// What an entry holds.
pub trait Kept: Serialize {
    /// When nothing of it is of use any more, for a store that can drop it
    /// then: the kernel's.
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    fn ends_at(&self) -> Option<Timestamp>;
}

impl Kept for CachedSession {
    fn ends_at(&self) -> Option<Timestamp> {
        Some(self.expiration)
    }
}

impl Kept for OAuthToken {
    /// A refresh token outlives `expires_at`, and its own end is not known.
    fn ends_at(&self) -> Option<Timestamp> {
        match self.refresh_token {
            Some(_) => None,
            None => self.expires_at,
        }
    }
}

/// The value of one entry; a missing entry is `None`.
pub fn load_json<T: DeserializeOwned>(service: &str, key: &str) -> Result<Option<T>, StoreError> {
    match choose_store()? {
        #[cfg(target_os = "macos")]
        Store::Keychain => keychain::load_json(service, key),
        #[cfg(not(target_os = "macos"))]
        Store::Keychain => unreachable!("chosen on macOS only"),
        Store::SecretService { bus } => secret_service::load_json(bus, service, key),
        #[cfg(target_os = "linux")]
        Store::KernelKeyring => kernel_keyring::load_json(service, key),
        #[cfg(not(target_os = "linux"))]
        Store::KernelKeyring => unreachable!("chosen on Linux only"),
        #[cfg(feature = "test-fakes")]
        Store::File(file) => file.load_json(service, key),
    }
}

pub fn store_json<T: Kept>(service: &str, key: &str, value: &T) -> Result<(), StoreError> {
    match choose_store()? {
        #[cfg(target_os = "macos")]
        Store::Keychain => keychain::store_json(service, key, value),
        #[cfg(not(target_os = "macos"))]
        Store::Keychain => unreachable!("chosen on macOS only"),
        Store::SecretService { bus } => secret_service::store_json(bus, service, key, value),
        #[cfg(target_os = "linux")]
        Store::KernelKeyring => kernel_keyring::store_json(service, key, value),
        #[cfg(not(target_os = "linux"))]
        Store::KernelKeyring => unreachable!("chosen on Linux only"),
        #[cfg(feature = "test-fakes")]
        Store::File(file) => file.store_json(service, key, value),
    }
}

/// Removing an absent entry is not an error.
pub fn remove(service: &str, key: &str) -> Result<(), StoreError> {
    match choose_store()? {
        #[cfg(target_os = "macos")]
        Store::Keychain => keychain::remove(service, key),
        #[cfg(not(target_os = "macos"))]
        Store::Keychain => unreachable!("chosen on macOS only"),
        Store::SecretService { bus } => secret_service::remove(bus, service, key),
        #[cfg(target_os = "linux")]
        Store::KernelKeyring => kernel_keyring::remove(service, key),
        #[cfg(not(target_os = "linux"))]
        Store::KernelKeyring => unreachable!("chosen on Linux only"),
        #[cfg(feature = "test-fakes")]
        Store::File(file) => file.remove(service, key),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DESKTOP: [(&str, &str); 3] = [
        ("KURAMA_SECRET_SERVICE", "1"),
        ("DISPLAY", ":0"),
        ("DBUS_SESSION_BUS_ADDRESS", "unix:path=/run/user/1000/bus"),
    ];

    /// The choice of a run on `os` whose environment is `DESKTOP` with
    /// `changes` on top, on a machine without `missing`: a file, "kernel" or
    /// "room" in the keyring of the kernel.
    fn decide(
        os: &str,
        stdin_is_a_terminal: bool,
        changes: &[(&str, &str)],
        missing: &str,
    ) -> Result<&'static str, NotKept> {
        let var = |name: &str| {
            let vars = changes.iter().chain(&DESKTOP);
            let value = vars.clone().find(|(key, _)| *key == name)?.1;
            Some(OsString::from(value))
        };
        decide_store(&Run {
            os,
            stdin_is_a_terminal,
            var: &var,
            has_file: &|path| path != missing,
            open_kernel_keyring: &|| match missing {
                "kernel" => Err(NotKept::KernelRefused),
                "room" => Err(NotKept::KernelKeyringFull),
                _ => Ok(()),
            },
        })
        .map(|store| store.as_str())
    }

    /// macOS asks nothing else, whatever the run looks like.
    #[test]
    fn macos_always_has_the_keychain() {
        for name in ["kernel", "secret-service", "no-such-store"] {
            let named = [("KURAMA_SESSION_STORE", name)];
            assert_eq!(decide("macos", true, &named, "kernel"), Ok("keychain"));
        }
        let over_ssh = [
            ("KURAMA_AGENT", "1"),
            ("SSH_CONNECTION", "x"),
            ("DISPLAY", ""),
        ];
        assert_eq!(decide("macos", false, &over_ssh, ""), Ok("keychain"));
    }

    #[test]
    fn an_opted_in_linux_desktop_has_its_keyring() {
        assert_eq!(decide("linux", true, &[], ""), Ok("secret_service"));
        let wayland = [("DISPLAY", ""), ("WAYLAND_DISPLAY", "wayland-0")];
        assert_eq!(decide("linux", true, &wayland, ""), Ok("secret_service"));
        let opted_out = [("KURAMA_SECRET_SERVICE", "0")];
        assert_eq!(
            decide("linux", true, &opted_out, ""),
            Err(NotKept::NotOptedIn)
        );
    }

    #[test]
    fn a_session_ends_and_a_refresh_token_has_no_known_end() {
        let expiration = Timestamp::from_timestamp(1_893_499_200, 0).unwrap();
        let session = CachedSession {
            access_key_id: "a".into(),
            secret_access_key: "s".into(),
            session_token: "t".into(),
            expiration,
        };
        assert_eq!(session.ends_at(), Some(expiration));

        let mut token = OAuthToken::bearer("a");
        assert_eq!(token.ends_at(), None);
        token.expires_at = Some(expiration);
        assert_eq!(token.ends_at(), Some(expiration));
        token.refresh_token = Some("r".into());
        assert_eq!(token.ends_at(), None);
    }

    /// Nothing about the run matters to the kernel, and nothing else is tried
    /// where it refuses. The new name wins over the older opt-in. A keyring
    /// with no room is the store all the same: `logout` empties it.
    #[test]
    fn the_kernel_keyring_serves_every_run_that_names_it() {
        let named = ("KURAMA_SESSION_STORE", "kernel");
        for run in [
            &[named][..],
            &[
                named,
                ("KURAMA_SECRET_SERVICE", ""),
                ("KURAMA_AGENT", "1"),
                ("SSH_CONNECTION", "x"),
                ("DISPLAY", ""),
                ("DBUS_SESSION_BUS_ADDRESS", ""),
            ],
        ] {
            for terminal in [true, false] {
                for missing in ["", "room"] {
                    let chosen = decide("linux", terminal, run, missing);
                    assert_eq!(chosen, Ok("kernel_keyring"));
                }
                assert_eq!(
                    decide("linux", terminal, run, "kernel"),
                    Err(NotKept::KernelRefused)
                );
            }
        }
    }

    #[test]
    fn secret_service_is_the_name_of_the_older_opt_in() {
        let named = [
            ("KURAMA_SESSION_STORE", "secret-service"),
            ("KURAMA_SECRET_SERVICE", ""),
        ];
        assert_eq!(decide("linux", true, &named, ""), Ok("secret_service"));
        let empty = [("KURAMA_SESSION_STORE", "")];
        assert_eq!(decide("linux", true, &empty, ""), Ok("secret_service"));
    }

    /// Whatever else would have been found, and under the older opt-in too.
    #[test]
    fn a_name_kurama_does_not_know_chooses_nothing() {
        for name in ["keychain", "Kernel", "secret_service"] {
            let named = [("KURAMA_SESSION_STORE", name), ("SSH_CONNECTION", "x")];
            assert_eq!(
                decide("linux", true, &named, ""),
                Err(NotKept::UnknownStore)
            );
        }
    }

    /// `KURAMA_AGENT=0` is a person's run, as everywhere else.
    #[test]
    fn an_agent_is_what_the_agent_rule_says() {
        assert_eq!(
            decide("linux", true, &[("KURAMA_AGENT", "0")], ""),
            Ok("secret_service")
        );
        assert!(decide("linux", true, &[("KURAMA_AGENT", "1")], "").is_err());
    }

    /// What was found is named as it was found, and before the opt-in, which
    /// would not help there.
    #[test]
    fn a_run_the_keyring_is_not_for_names_what_it_found() {
        for (stdin_is_a_terminal, change, expected) in [
            (
                true,
                ("CODEX_THREAD_ID", "0199"),
                "an agent runs this command",
            ),
            (true, ("SSH_CONNECTION", "x"), "SSH_CONNECTION is set"),
            (false, ("SSH_CONNECTION", ""), "stdin is not a terminal"),
            (
                true,
                ("DISPLAY", ""),
                "neither DISPLAY nor WAYLAND_DISPLAY is set",
            ),
            (
                true,
                ("DBUS_SESSION_BUS_ADDRESS", ""),
                "DBUS_SESSION_BUS_ADDRESS names no local bus",
            ),
            (
                true,
                ("DBUS_SESSION_BUS_ADDRESS", "tcp:host=remote"),
                "DBUS_SESSION_BUS_ADDRESS names no local bus",
            ),
            (
                true,
                ("DBUS_SESSION_BUS_ADDRESS", "unix:path=/a;tcp:host=remote"),
                "DBUS_SESSION_BUS_ADDRESS names no local bus",
            ),
        ] {
            for opt_in in ["1", ""] {
                let changes = [change, ("KURAMA_SECRET_SERVICE", opt_in)];
                assert_eq!(
                    decide("linux", stdin_is_a_terminal, &changes, ""),
                    Err(NotKept::OutOfReach(expected))
                );
            }
        }
    }

    #[test]
    fn a_missing_tool_is_named_before_it_is_started() {
        for tool in ["/usr/bin/secret-tool", "/usr/bin/timeout"] {
            assert_eq!(
                decide("linux", true, &[], tool),
                Err(NotKept::ToolMissing(tool))
            );
        }
    }
}
