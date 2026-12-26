//! Asks the owner of this Mac with the dialog of LocalAuthentication (`device_owner.m`); on another system nobody is asked.
//!
//! A `test-fakes` build never opens it: `person_stand_in` answers there.
#![cfg_attr(feature = "test-fakes", allow(dead_code))]

use crate::domain::types::approval::Answer;
use crate::ports::approval::Approver;

pub struct DeviceOwner;

impl Approver for DeviceOwner {
    #[cfg(target_os = "macos")]
    fn ask(&self, question: &str) -> Answer {
        use crate::domain::types::approval::ANSWER_SECONDS;

        unsafe extern "C" {
            fn kurama_ask_device_owner(
                question: *const std::ffi::c_char,
                seconds: std::ffi::c_uint,
            ) -> std::ffi::c_int;
        }
        let question = std::ffi::CString::new(question).expect("the question writes a NUL out");
        // SAFETY: the text outlives the call, which copies it.
        answer_of(unsafe { kurama_ask_device_owner(question.as_ptr(), ANSWER_SECONDS) })
    }

    #[cfg(not(target_os = "macos"))]
    fn ask(&self, _question: &str) -> Answer {
        Answer::NotAMac
    }
}

/// The enum of `device_owner.m`. A code it does not have is no yes.
#[cfg(target_os = "macos")]
fn answer_of(code: std::ffi::c_int) -> Answer {
    match code {
        0 => Answer::Yes,
        1 => Answer::No,
        2 => Answer::Timeout,
        3 => Answer::NoScreen,
        4 => Answer::Locked,
        5 => Answer::NoPassword,
        _ => Answer::NotShown,
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    /// The two lists are written in two languages, and only this reads both.
    #[test]
    fn each_code_is_the_answer_of_its_name() {
        let source = include_str!("device_owner.m");
        let (_, names) = source.split_once("enum { ").unwrap();
        let (names, _) = names.split_once(" }").unwrap();
        let answers: Vec<(&str, Answer)> = names.split(", ").zip((0..).map(answer_of)).collect();
        assert_eq!(
            answers,
            [
                ("AGREED", Answer::Yes),
                ("REFUSED", Answer::No),
                ("TIMED_OUT", Answer::Timeout),
                ("NO_SCREEN", Answer::NoScreen),
                ("LOCKED", Answer::Locked),
                ("NO_PASSWORD", Answer::NoPassword),
                ("NOT_SHOWN", Answer::NotShown),
            ]
        );
    }
}
