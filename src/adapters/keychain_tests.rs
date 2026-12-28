//! Tests of the keychain adapter that need no keychain: what an answer of
//! Keychain Services is turned into. Built on macOS alone, as what they test is
//! (`target_os = "macos"`).

use super::*;

// The macOS status codes by their numbers, not by the adapter's constants: a
// wrong number there must fail here.
const ERR_SEC_AUTH_FAILED: i32 = -25293;
const ERR_SEC_DUPLICATE_ITEM: i32 = -25299;
const ERR_SEC_ITEM_NOT_FOUND: i32 = -25300;
const ERR_SEC_INTERACTION_NOT_ALLOWED: i32 = -25308;

#[derive(Debug, PartialEq, serde::Serialize, serde::Deserialize)]
struct Stored {
    secret: String,
}

#[test]
fn keyring_password_decodes_the_json_value() {
    let expected = Stored {
        secret: "test-secret".into(),
    };
    let actual: Stored = decode(&serde_json::to_string(&expected).unwrap()).unwrap();
    assert_eq!(actual, expected);
}

#[test]
fn keyring_missing_entry_is_a_miss() {
    assert_eq!(
        read_text(Err(platform_failure(ERR_SEC_ITEM_NOT_FOUND))),
        Ok(None)
    );
}

#[test]
fn keyring_corrupt_json_reports_error_without_secret_value() {
    let error = decode::<Stored>("corrupt-sensitive-value").unwrap_err();
    assert_eq!(error, StoreError::InvalidData);
    assert!(!format!("{error:?}").contains("corrupt-sensitive-value"));
}

#[test]
fn keyring_backend_errors_remain_errors() {
    // errSecNoSuchKeychain
    assert!(matches!(
        read_text(Err(platform_failure(-25294))),
        Err(StoreError::Backend(_))
    ));
}

/// A password that is not text is a backend error that does not echo
/// its bytes.
#[test]
fn keyring_password_that_is_not_utf8_is_a_backend_error() {
    let password = zeroize::Zeroizing::new(vec![0xff, 0xfe]);
    assert_eq!(
        read_text(Ok(password)),
        Err(StoreError::Backend("the password is not UTF-8 text".into()))
    );
}

fn platform_failure(code: i32) -> security_framework::base::Error {
    security_framework::base::Error::from_code(code)
}

/// macOS reports a missing access grant as a wrong password. Say what it
/// is instead, since the message reaches a `status` warning line where
/// there is no hint to carry it.
#[test]
fn keyring_access_denied_says_a_rebuild_needs_one_approval() {
    for code in [ERR_SEC_AUTH_FAILED, ERR_SEC_INTERACTION_NOT_ALLOWED] {
        let error = backend_error(platform_failure(code));
        assert_eq!(error, StoreError::Denied(KeychainDenied { code }));
        let StoreError::Denied(denied) = error else {
            unreachable!()
        };
        let message = denied.to_string();
        assert!(
            message.contains("macOS denied this build access"),
            "{message}"
        );
        assert!(message.contains("install-signed"), "{message}");
        assert!(message.contains(&code.to_string()), "{message}");
    }
}

/// A cache that can be neither read nor overwritten would stay poisoned
/// for every later run, which is what happened to `kurama-session` after a
/// rebuild: the read was denied and the write answered "already exists".
#[test]
fn keyring_an_entry_out_of_reach_is_replaced_instead_of_kept() {
    assert!(replaces_the_entry(&platform_failure(
        ERR_SEC_DUPLICATE_ITEM
    )));
    for code in [ERR_SEC_AUTH_FAILED, ERR_SEC_INTERACTION_NOT_ALLOWED] {
        assert!(replaces_the_entry(&platform_failure(code)), "{code}");
    }
}

/// Only those: a full disk or a locked keychain is not fixed by deleting
/// the entry, and deleting one on that guess loses a cached session for
/// nothing.
#[test]
fn keyring_other_write_failures_are_not_answered_by_deleting() {
    // errSecNoSuchAttr, errSecInteractionRequired and errSecItemNotFound.
    for code in [-25303, -25315, ERR_SEC_ITEM_NOT_FOUND] {
        assert!(!replaces_the_entry(&platform_failure(code)), "{code}");
    }
}

/// What a scripted entry was asked to do, in order.
#[derive(Debug, PartialEq)]
enum Call {
    Set,
    Delete,
}

/// `write_replacing` against an entry whose writes answer `writes` in
/// turn and whose delete answers `delete`; the calls it made.
fn write_scripted(
    writes: Vec<Status<()>>,
    delete: Status<()>,
) -> (Result<(), StoreError>, Vec<Call>) {
    let calls = std::cell::RefCell::new(Vec::new());
    let writes = std::cell::RefCell::new(writes.into_iter());
    let result = write_replacing(
        || {
            calls.borrow_mut().push(Call::Set);
            writes.borrow_mut().next().expect("no more writes scripted")
        },
        || {
            calls.borrow_mut().push(Call::Delete);
            delete
        },
    );
    (result, calls.into_inner())
}

/// An entry out of reach is deleted and written once more, and the
/// retry's answer is the result: its failure, not the first one.
#[test]
fn keychain_store_replaces_an_inaccessible_entry_then_retries() {
    for code in [
        ERR_SEC_DUPLICATE_ITEM,
        ERR_SEC_AUTH_FAILED,
        ERR_SEC_INTERACTION_NOT_ALLOWED,
    ] {
        let (result, calls) = write_scripted(vec![Err(platform_failure(code)), Ok(())], Ok(()));
        assert_eq!(result, Ok(()), "{code}");
        assert_eq!(calls, [Call::Set, Call::Delete, Call::Set], "{code}");

        // errSecNoSuchAttr from the retry.
        let (result, calls) = write_scripted(
            vec![Err(platform_failure(code)), Err(platform_failure(-25303))],
            Ok(()),
        );
        assert_eq!(
            result,
            Err(backend_error(platform_failure(-25303))),
            "{code}"
        );
        assert_eq!(calls, [Call::Set, Call::Delete, Call::Set], "{code}");
    }
}

/// A delete that fails ends the write with that failure: there is no
/// point writing again over an entry that is still there.
#[test]
fn keychain_store_reports_a_failed_delete_without_retrying() {
    let (result, calls) = write_scripted(
        vec![Err(platform_failure(ERR_SEC_DUPLICATE_ITEM))],
        Err(platform_failure(ERR_SEC_AUTH_FAILED)),
    );
    assert_eq!(
        result,
        Err(StoreError::Denied(KeychainDenied {
            code: ERR_SEC_AUTH_FAILED
        }))
    );
    assert_eq!(calls, [Call::Set, Call::Delete]);
}

/// Any other write failure is reported as it is, and the entry is kept.
#[test]
fn keychain_store_keeps_the_entry_on_other_write_failures() {
    // errSecNoSuchAttr and errSecNoSuchKeychain.
    for error in [platform_failure(-25303), platform_failure(-25294)] {
        let (result, calls) = write_scripted(vec![Err(error)], Ok(()));
        assert!(matches!(result, Err(StoreError::Backend(_))), "{result:?}");
        assert_eq!(calls, [Call::Set]);
    }
    let (result, calls) = write_scripted(vec![Ok(())], Ok(()));
    assert_eq!(result, Ok(()));
    assert_eq!(calls, [Call::Set]);
}

#[test]
fn keyring_other_platform_failures_keep_their_own_message() {
    // errSecNoSuchAttr: nothing to do with an access grant.
    let StoreError::Backend(message) = backend_error(platform_failure(-25303)) else {
        panic!("expected a backend error");
    };
    assert!(!message.contains("install-signed"), "{message}");
}

fn found(password: &str) -> Status<zeroize::Zeroizing<Vec<u8>>> {
    Ok(zeroize::Zeroizing::new(password.as_bytes().to_vec()))
}

/// What a load answers for each thing a search can find.
#[test]
fn keychain_load_decodes_the_entry_found_and_misses_an_absent_one() {
    assert_eq!(
        decode_found::<Stored>(found(r#"{"secret":"s"}"#)),
        Ok(Some(Stored { secret: "s".into() }))
    );
    assert_eq!(
        decode_found::<Stored>(Err(platform_failure(ERR_SEC_ITEM_NOT_FOUND))),
        Ok(None)
    );
    assert_eq!(
        decode_found::<Stored>(found("not-json")),
        Err(StoreError::InvalidData)
    );
    assert_eq!(
        decode_found::<Stored>(Err(platform_failure(ERR_SEC_AUTH_FAILED))),
        Err(StoreError::Denied(KeychainDenied {
            code: ERR_SEC_AUTH_FAILED
        }))
    );
}

/// Removing an absent entry is not an error; any other failure is.
#[test]
fn keychain_remove_accepts_a_missing_entry_and_reports_other_failures() {
    assert_eq!(accept_missing(Ok(())), Ok(()));
    assert_eq!(
        accept_missing(Err(platform_failure(ERR_SEC_ITEM_NOT_FOUND))),
        Ok(())
    );
    assert_eq!(
        accept_missing(Err(platform_failure(ERR_SEC_INTERACTION_NOT_ALLOWED))),
        Err(StoreError::Denied(KeychainDenied {
            code: ERR_SEC_INTERACTION_NOT_ALLOWED
        }))
    );
    // errSecNoSuchKeychain
    assert!(matches!(
        accept_missing(Err(platform_failure(-25294))),
        Err(StoreError::Backend(_))
    ));
}

/// Keychain Services reads an empty service or account as "any", so the
/// first entry of some other device or source would answer. Neither gets an
/// entry to read, write or delete.
#[test]
fn keychain_an_empty_service_or_account_is_refused_without_an_entry() {
    for (service, key) in [("", "account"), ("kurama-session", ""), ("", "")] {
        let reached = std::cell::Cell::new(false);
        let result = with_entry(service, key, Dialogs::Allowed, |_| {
            reached.set(true);
            Ok(())
        });
        assert!(
            matches!(&result, Err(StoreError::Backend(message)) if message.contains("is empty")),
            "{service:?} {key:?}: {result:?}"
        );
        assert!(!reached.get(), "{service:?} {key:?}");
    }
}

/// The switch of the dialogs is the process's: a list that is read while a
/// command waits for its dialog must not refuse it, and neither must a quiet
/// read see the dialogs on again because another one ended.
#[test]
fn keychain_a_quiet_read_and_one_that_may_ask_never_run_at_once() {
    use security_framework::os::macos::keychain::SecKeychain;
    use std::sync::{Mutex, mpsc};
    use std::time::Duration;

    let dialogs_are_on = || SecKeychain::user_interaction_allowed().unwrap();
    for (first, second) in [
        (Dialogs::Off, Dialogs::Allowed),
        (Dialogs::Allowed, Dialogs::Off),
        (Dialogs::Off, Dialogs::Off),
    ] {
        let ended = Mutex::new(Vec::new());
        let (started, first_has_started) = mpsc::channel();
        std::thread::scope(|threads| {
            threads.spawn(|| {
                with_dialogs(first, || {
                    started.send(()).unwrap();
                    // What would let the second in does so by now.
                    std::thread::sleep(Duration::from_millis(100));
                    assert_eq!(dialogs_are_on(), first == Dialogs::Allowed);
                    ended.lock().unwrap().push("first");
                    Ok(())
                })
            });
            first_has_started.recv().unwrap();
            let read = with_dialogs(second, || {
                assert_eq!(dialogs_are_on(), second == Dialogs::Allowed);
                ended.lock().unwrap().push("second");
                Ok(())
            });
            assert_eq!(read, Ok(()));
        });
        assert_eq!(*ended.lock().unwrap(), ["first", "second"], "{first:?}");
    }
}
