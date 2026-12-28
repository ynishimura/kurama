//! ARCH-024: the terminal screens are pure -- they draw a model and change
//! state -- but for the files named here, which do the I/O of a screen. Every
//! file under `src/shell/tui` is read, so one split off later is under the rule
//! without an edit.

use crate::support::*;

const SCREENS: &str = "src/shell/tui";

/// What a pure file of the screens may not touch: everything the domain may
/// not, except the terminal crates they draw with and their sibling modules.
const FORBIDDEN_IN_PURE_SCREENS: [&str; 17] = [
    "crate::adapters",
    // `progress!` and what else writes to the terminal beside the screen.
    "crate::console",
    "tokio::",
    "std::fs",
    "std::env",
    "std::process",
    "std::net",
    "std::io",
    "std::thread",
    "reqwest",
    "aws_config",
    "aws_sdk",
    "security_framework",
    "tracing::",
    "clock::now",
    "SystemTime::now",
    "Instant::now",
];

/// The plain data of adapters that a pure file may name all the same: an API of
/// the configuration and a file found here, as the rows show them.
pub(crate) const ADAPTER_DATA_ON_SCREENS: [&str; 3] = [
    "crate::adapters::config::ApiProfile",
    "crate::adapters::config::SpecSource",
    "crate::adapters::working_directory::FoundFile",
];

pub(crate) const SCREEN_FILES_WITH_IO: [Allowed; 21] = [
    (
        "src/shell/tui/mod.rs",
        "opens the home screen and runs the command it hands off to",
        "tui_home_api_tab_opens_the_explorer",
    ),
    (
        "src/shell/tui/ask_runtime.rs",
        "looks for the AIs and asks one of them beside the event loop",
        "tui_db_an_ai_that_is_stopped_ends_with_its_children",
    ),
    (
        "src/shell/tui/data.rs",
        "runs each request of the explorer over files",
        "tui_data_reads_an_s3_object_with_one_role",
    ),
    (
        "src/shell/tui/event.rs",
        "reads the keyboard and keeps the time of the tick",
        "nothing_reads_the_keyboard_once_the_handler_is_dropped",
    ),
    (
        "src/shell/tui/session.rs",
        "the event loop every screen runs in",
        "tui_a_failed_start_gives_the_mouse_back",
    ),
    (
        "src/shell/tui/terminal.rs",
        "takes the terminal, gives it back, and reads TERM and NO_COLOR",
        "tui_a_panic_gives_the_terminal_back",
    ),
    (
        "src/shell/tui/terminal_query.rs",
        "waits for the answer of the terminal",
        "a_terminal_without_an_answer_is_waited_for_until_the_deadline_or_its_end",
    ),
    (
        "src/shell/tui/request_thread.rs",
        "runs a request beside the event loop",
        "a_panic_of_the_request_reaches_the_loop",
    ),
    (
        "src/shell/tui/testing.rs",
        "test support: compares a screen with its snapshot file",
        "the_contract_catches_a_modal_border_in_the_wrong_tone",
    ),
    (
        "src/shell/tui/activity/mod.rs",
        "finds the audit log the monitor opens on",
        "tui_activity_shows_audit_entries_as_they_are_appended",
    ),
    (
        "src/shell/tui/activity/runtime.rs",
        "reads the audit log and writes the clipboard",
        "tui_activity_shows_audit_entries_as_they_are_appended",
    ),
    (
        "src/shell/tui/database/mod.rs",
        "connects before the screen opens and closes the connection after it",
        "tui_db_an_unreachable_database_exits_without_opening_the_screen",
    ),
    (
        "src/shell/tui/database/runtime.rs",
        "sends the statements, and runs the editor and the clipboard",
        "tui_db_esc_stops_a_running_statement_and_the_next_one_still_runs",
    ),
    (
        "src/shell/tui/explorer/runtime.rs",
        "loads the description, sends the requests, and runs jq, the editor, the browser and the clipboard",
        "tui_explorer_edits_the_body_in_the_editor_and_copies_the_command",
    ),
    (
        "src/shell/tui/s3/mod.rs",
        "starts the task that holds the clients of the role",
        "tui_s3_browses_buckets_prefixes_and_objects",
    ),
    (
        "src/shell/tui/s3/runtime.rs",
        "sends the requests and assumes the role again",
        "tui_s3_renews_the_role_before_it_expires",
    ),
    (
        "src/shell/tui/tea/runtime.rs",
        "runs the effects of the home screen",
        "tui_enter_assumes_the_role_and_hands_credentials_to_the_wrapper",
    ),
    (
        "src/shell/tui/tea/row_loader.rs",
        "reads what the rows of the home screen say",
        "a_file_a_section_reads_is_known_as_its_kind",
    ),
    (
        "src/shell/tui/tea/palette_loader.rs",
        "reads the descriptions, the history and the audit log for the palette",
        "an_audited_call_names_the_row_it_was_made_from",
    ),
    (
        "src/shell/tui/tea/provider_writer.rs",
        "reads and writes config.toml for the dialog that connects a provider",
        "tui_adds_a_provider_from_a_preset",
    ),
    (
        "src/shell/tui/tea/aws_connector.rs",
        "reads and writes ~/.aws/config, and asks IAM Identity Center",
        "tui_connects_aws_from_a_start_url",
    ),
];

/// `(line, path)` for what a source names and a pure file of the screens may not.
fn impurities(source: &str) -> Vec<(usize, String)> {
    violations_in(source, &FORBIDDEN_IN_PURE_SCREENS)
        .into_iter()
        .map(|(line, named, _)| (line, named))
        .filter(|(_, named)| {
            !ADAPTER_DATA_ON_SCREENS
                .iter()
                .any(|data| contains_word(named, data))
        })
        .collect()
}

pub(crate) fn is_impure(source: &str) -> bool {
    !impurities(source).is_empty()
}

/// Every file of the screens but the named ones, with its source.
pub(crate) fn pure_screens() -> Vec<(String, String)> {
    rust_files(&root().join(SCREENS))
        .into_iter()
        .filter(|path| production_code(path).is_some())
        .map(|path| {
            let file = path.strip_prefix(root()).unwrap().display().to_string();
            (file, std::fs::read_to_string(&path).unwrap())
        })
        .filter(|(file, _)| !allows(&SCREEN_FILES_WITH_IO, file))
        .collect()
}

#[test]
fn every_file_of_the_screens_is_pure_but_the_named_ones() {
    let found: Vec<String> = pure_screens()
        .iter()
        .flat_map(|(file, source)| {
            impurities(source)
                .into_iter()
                .map(move |(line, named)| format!("{file}:{line}: `{named}`"))
        })
        .collect();
    assert!(
        found.is_empty(),
        "a file of the screens must not perform I/O, read the clock, log, or depend on \
         adapters; move that to a `runtime.rs`, or add the file to SCREEN_FILES_WITH_IO:\n{}",
        found.join("\n")
    );
}

#[test]
fn io_a_clock_or_an_adapter_in_a_screen_is_found() {
    for source in [
        "use crate::adapters::config::Config;",
        "fn f() { let _ = std::fs::read(\"x\"); }",
        "fn f() { let _ = std::time::Instant::now(); }",
        "fn f() { let _ = std::io::stdout(); }",
        "fn f() { std::thread::sleep(PAUSE); }",
        "use crate::console::progress;\nfn f() { progress!(\"# drawn\"); }",
        "use crate::adapters::working_directory::{FoundFile, find_files};",
    ] {
        assert_detected("ARCH-024", is_impure(source), source);
    }
}

#[test]
fn drawing_and_test_code_in_a_screen_are_not_io() {
    for source in [
        "use ratatui::buffer::Buffer;\nuse super::model::Model;",
        "use crate::adapters::working_directory::FoundFile;",
        "#[cfg(test)]\nmod tests {\n    use crate::adapters::config::Config;\n}",
    ] {
        assert_allowed("ARCH-024", !is_impure(source), source);
    }
}
