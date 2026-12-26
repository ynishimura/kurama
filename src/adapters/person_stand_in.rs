//! The person at this Mac, as a scenario writes their part. Only in a `test-fakes` build.

use std::io::Write;

use crate::domain::functions::approval_question::QUESTION_UNITS;
use crate::domain::types::approval::Answer;

/// Answers with the next of `KURAMA_TEST_PERSON` (names of `Answer`, with a
/// comma between them) and appends the question as a JSON string to
/// `KURAMA_TEST_PERSON_LOG`, whose lines count the answers given. Without one
/// there is nobody.
#[cfg(feature = "test-fakes")]
pub fn ask(question: &str) -> Answer {
    let length = question.encode_utf16().count();
    assert!(length <= QUESTION_UNITS, "macOS would cut this question");
    let Ok(log) = std::env::var("KURAMA_TEST_PERSON_LOG") else {
        return Answer::NoScreen;
    };
    let answers = std::env::var("KURAMA_TEST_PERSON").unwrap_or_default();
    let given = std::fs::read_to_string(&log).map_or(0, |text| text.lines().count());
    let mut log = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log)
        .expect("the log of the stand-in opens");
    writeln!(log, "{}", serde_json::Value::from(question)).expect("the log takes a line");
    match answers
        .split(',')
        .nth(given)
        .filter(|name| !name.is_empty())
    {
        Some(name) => serde_json::from_value(name.into()).expect("the name of an answer"),
        None => Answer::NoScreen,
    }
}
