//! Runtime verification scenarios of a question that goes to an AI from its box:
//! what Ollama, Claude Code, Codex and a command of the person are asked with,
//! where the answer goes, and what is left where there is none.
//! `tests/scenarios/main.rs` holds the naming rule and what each scenario
//! writes.

use std::path::Path;
use std::time::Duration;

use serde_json::json;

use super::api_explorer::PETSTORE_FILE_CONFIG;
use super::ask_ai::APP_CONFIG;
use crate::support::asked_ai::{AskedProgram, Ollama};
use crate::support::tui::{self, Key, Tui};
use crate::support::{Scenario, Verification};

/// What a shell has that no AI gets, and what it gets of a shell.
const VARIABLES: [(&str, &str); 8] = [
    ("AWS_SECRET_ACCESS_KEY", "of-the-shell"),
    ("AWS_SESSION_TOKEN", "of-the-shell"),
    ("ANTHROPIC_API_KEY", "of-the-shell"),
    ("OPENAI_API_KEY", "of-the-shell"),
    ("USER", "someone"),
    ("LANG", "C"),
    ("CODEX_HOME", "{home}/.codex"),
    ("HTTPS_PROXY", "http://127.0.0.1:1"),
];
const GIVEN: [&str; 8] = [
    "CODEX_HOME",
    "HOME",
    "HTTPS_PROXY",
    "LANG",
    "PATH",
    "TERM",
    "TMPDIR",
    "USER",
];

pub(super) fn scenario(id: &'static str) -> Scenario {
    let scenario = Scenario::tui(id).with_fake_tools();
    let variables = VARIABLES.into_iter();
    variables.fold(scenario, |scenario, (name, value)| {
        scenario.with_env(name, value)
    })
}

pub(super) fn open_app(scenario: Scenario) -> Tui {
    let scenario = scenario
        .for_feature("database")
        .with_extra_config(APP_CONFIG);
    let mut t = tui::launch_command(scenario, tui::SMALL, &["db", "app"]);
    t.wait_for("Tables (3)");
    t
}

/// The question has the parts, and nothing of `absent` or of this machine.
pub(super) fn expect_prompt(v: &mut Verification, prompt: &str, parts: &[&str], absent: &[&str]) {
    let missing: Vec<_> = parts
        .iter()
        .filter(|part| !prompt.contains(**part))
        .collect();
    let of_this_machine = [
        env!("CARGO_MANIFEST_DIR"),
        "app.sqlite3",
        "127.0.0.1",
        "someone",
        "of-the-shell",
    ];
    let told = absent.iter().chain(&of_this_machine);
    let told: Vec<_> = told.filter(|part| prompt.contains(**part)).collect();
    v.check(
        "the AI gets what it needs, and no value and no place",
        missing.is_empty() && told.is_empty(),
        format!("without {missing:?}, with {told:?}: {prompt}"),
    );
}

/// The program had `arguments` alone, few variables, and a directory of its own.
pub(super) fn expect_program(
    v: &mut Verification,
    asked: &AskedProgram,
    name: &str,
    arguments: &[&str],
) {
    v.check(
        "the program is asked with these arguments and no other",
        asked.program == name && asked.arguments == arguments,
        format!("{} {:?}", asked.program, asked.arguments),
    );
    let given: Vec<_> = asked.variables.keys().map(String::as_str).collect();
    v.check(
        "it gets the named variables and no other",
        given == GIVEN,
        format!("{given:?}"),
    );
    v.check(
        "its directory is empty, and gone afterwards",
        asked.files.is_empty() && !Path::new(&asked.directory).exists(),
        format!("{}: {:?}", asked.directory, asked.files),
    );
}

pub(super) fn expect_nothing_else(v: &mut Verification) {
    v.expect_exit_code(0)
        .expect_sts_actions(&[])
        .expect_op_calls(0)
        .expect_no_files_written();
}

/// The first of them is the one on this computer, and it is looked for when the
/// box opens. Nothing goes to it before Enter.
#[test]
fn tui_db_ollama_answers_and_its_statement_waits_for_enter() {
    let says = "```sql\nSELECT status, count(*) AS n\nFROM orders\nGROUP BY status\nORDER BY n DESC;\n\
                ```\nIt counts the orders of each status.";
    let id = "tui_db_ollama_answers_and_its_statement_waits_for_enter";
    let scenario = scenario(id)
        .with_ollama(Ollama::saying(says))
        // Nothing listens there: the question does not go by way of a proxy.
        .with_env("http_proxy", "http://127.0.0.1:1")
        .with_ai("claude", "echo it is not asked");
    let mut t = open_app(scenario);
    t.expect_no_request("/ollama/api/tags")
        .key(Key::Char('a'))
        .wait_for("Enter asks gemma4:12b in Ollama, on this computer,")
        .wait_for("with 3 tables, 12 columns, no rows.")
        .expect_text("Tab: Claude Code instead.")
        .type_text("how many orders of each status")
        .wait_for("each status▏")
        .expect_footer_contains("Enter ask  Tab next AI  ^Y copy  Esc cancel")
        .snapshot("question")
        .expect_no_request("/ollama/api/generate")
        .key(Key::Enter)
        .wait_for("answered; look at it, then Enter runs it")
        .expect_row_with(&["┃ ▏SELECT status, count(*) AS n"])
        .expect_no_text("```")
        .snapshot("answer")
        .key(Key::Enter)
        .wait_for("[Result]")
        .expect_row_with(&["open", "2"])
        .snapshot("result");
    let mut v = t.quit();
    let calls = v.observed.runs[0].ollama_calls.clone();
    let paths: Vec<_> = calls.iter().map(|call| call.path.as_str()).collect();
    v.check(
        "Ollama is asked for its models, for each of the two, and once for an answer",
        paths == ["/api/tags", "/api/show", "/api/show", "/api/generate"],
        format!("{paths:?}"),
    );
    let asked = &calls[3].body;
    let prompt = asked["prompt"].as_str().unwrap_or_default();
    v.check(
        "the request has these fields and no other",
        *asked
            == json!({
                "model": "gemma4:12b", "prompt": prompt, "stream": false, "think": false,
                "options": {"num_ctx": 4096, "temperature": 0},
            }),
        asked.to_string(),
    );
    expect_prompt(
        &mut v,
        prompt,
        &[
            "The question: how many orders of each status\n",
            "\ncustomers(id INTEGER primary key, name TEXT)\n",
        ],
        &["ACME", "日本語", "not a number"],
    );
    expect_nothing_else(&mut v);
    let run = &v.observed.runs[0];
    let others = (run.asked_programs.len(), run.clipboard_calls.len());
    v.check("and nobody else", others == (0, 0), format!("{others:?}"));
    v.finish();
}

/// `a` and Enter on the error, without a word.
#[test]
fn tui_db_claude_code_corrects_a_failed_statement() {
    let answer = "printf '```sql\\nSELECT status, count(*) FROM orders GROUP BY status\\n```\\n'";
    let id = "tui_db_claude_code_corrects_a_failed_statement";
    let mut t = open_app(scenario(id).with_ai("claude", answer));
    t.paste_text("SELECT state, count(*) FROM orders WHERE note <> 'private' GROUP BY state")
        .wait_for("[SQL]")
        .key(Key::Enter)
        .wait_for("no such column: state")
        .key(Key::Char('a'))
        .wait_for("Enter asks Claude Code, which sends it to Anthropic,")
        .wait_for("with the failed statement, its error, 3 tables, 12")
        .expect_text("Enter alone asks for the correction")
        .snapshot("question")
        .key(Key::Enter)
        .wait_for("▏SELECT status, count(*)")
        .key(Key::Enter)
        .wait_for("[Result]")
        .expect_row_with(&["void", "1"]);
    let mut v = t.quit();
    let asked = v.observed.runs[0].asked_programs.clone();
    v.check("it is asked once", asked.len() == 1, format!("{asked:?}"));
    let system = "You write SQL and jq. Answer at once, with the code block that is asked for.";
    expect_program(
        &mut v,
        &asked[0],
        "claude",
        &[
            "-p",
            "--model",
            "sonnet",
            "--tools",
            "",
            "--restricted",
            "--safe-mode",
            "--strict-mcp-config",
            "--disable-slash-commands",
            "--no-session-persistence",
            "--no-chrome",
            "--system-prompt",
            system,
        ],
    );
    expect_prompt(
        &mut v,
        &asked[0].prompt,
        &[
            "This statement failed; correct it:\n\n```sql\nSELECT state, count(*) FROM orders",
            "no such column: state",
        ],
        &["The question", "ACME"],
    );
    expect_nothing_else(&mut v);
    v.finish();
}

/// The name in the configuration is the first, and Codex corrects the filter
/// that it wrote.
#[test]
fn tui_explorer_codex_writes_a_filter_and_corrects_it() {
    let answer = "case \"$(tail -n 1 \"${0%/*}/calls.log\")\" in\n\
                  *'The error'*) printf '```jq\\n[.login, .path] | join(\" at \")\\n```\\n' ;;\n\
                  *) echo '[.login, .path] | join(1)' ;;\nesac\necho 'tokens used' >&2";
    let id = "tui_explorer_codex_writes_a_filter_and_corrects_it";
    let scenario = scenario(id)
        .for_feature("api-explorer")
        .with_extra_config("[tui]\nask = \"codex\"\n")
        .with_extra_config(PETSTORE_FILE_CONFIG)
        .with_ai("claude", "echo it is not asked")
        .with_ai("codex", answer);
    let mut t = tui::launch_command(scenario, tui::SMALL, &["api", "pets"]);
    t.wait_for("Operations (5)")
        .key(Key::Down)
        .key(Key::Down)
        .key(Key::Enter)
        .wait_for("┏ pets/get  GET /pets/{petId} ")
        .type_text("p1")
        .key(Key::Enter)
        .wait_for("HTTP 200 OK")
        .key(Key::Char('a'))
        .wait_for("Enter asks Codex, which sends it to OpenAI, with ")
        .expect_text("Tab: Claude Code instead.")
        .type_text("who, and where?")
        .snapshot("question")
        .key(Key::Enter)
        .wait_for("answered; look at it, then Enter runs it")
        .expect_row_with(&["Filter  ▏[.login, .path] | join(1)"])
        .key(Key::Enter)
        .wait_for("jq: cannot calculate with a string and a number")
        .snapshot("failed")
        .key(Key::Char('a'))
        .wait_for("Enter alone asks for the correction.")
        .key(Key::Enter)
        .wait_for("▏[.login, .path] | join(\" at \")")
        .wait_for("octocat at /api/pets/p1")
        .key(Key::Enter)
        .wait_until("the filter is applied", |screen| {
            screen.contains("jq: [.login") && !screen.contains("jq: running")
        })
        .expect_row_with(&["┃ octocat at /api/pets/p1"]);
    let mut v = t.quit();
    let asked = v.observed.runs[0].asked_programs.clone();
    v.check("it is asked twice", asked.len() == 2, format!("{asked:?}"));
    for asked in &asked {
        expect_program(
            &mut v,
            asked,
            "codex",
            &[
                "exec",
                "--ephemeral",
                "--skip-git-repo-check",
                "--sandbox",
                "read-only",
                "--color",
                "never",
                "--ignore-user-config",
                "--ignore-rules",
                "--no-subagents",
                "--disable",
                "shell_tool",
                "--disable",
                "view_image",
                "--disable",
                "image_generation",
                "--disable",
                "apps",
                "--disable",
                "plugins",
                "--disable",
                "hooks",
                "--disable",
                "memories",
                "-c",
                "web_search=\"disabled\"",
                "-c",
                "cli_auth_credentials_store=\"auto\"",
                "-c",
                "model_reasoning_effort=\"low\"",
            ],
        );
        expect_prompt(
            &mut v,
            &asked.prompt,
            &["The question: who, and where?\n", "\n.login  string\n"],
            &["octocat", "/api/pets", "p1"],
        );
    }
    v.expect_exit_code(0)
        .expect_sts_actions(&[])
        .expect_op_calls(0);
    v.finish();
}

/// A command of the person is alone on the list, whatever else is there.
#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn tui_data_a_command_of_ones_own_is_asked_about_a_csv() {
    let id = "tui_data_a_command_of_ones_own_is_asked_about_a_csv";
    let scenario = scenario(id)
        .for_feature("local-analytics")
        .with_extra_config("[tui]\nask = [\"my-ai\", \"--brief\", \"a b\"]\n")
        .with_ai("claude", "echo it is not asked")
        .with_ai("my-ai", "echo 'SELECT sum(amount) AS total FROM data'")
        .with_ollama(Ollama::saying("it is not asked"))
        .with_home_file("orders.csv", "id,customer,amount\n1,West,20\n2,West,22\n");
    let files = ["data", "orders.csv", "--explore"];
    let mut t = tui::launch_command(scenario, tui::SMALL, &files);
    t.wait_for("Tables (1)")
        .key(Key::Char('a'))
        .wait_for("Enter asks my-ai, your command in config.toml, with 1")
        .expect_no_text("Tab: ")
        .type_text("the total")
        .snapshot("question")
        .key(Key::Enter)
        .wait_for("▏SELECT sum(amount) AS total")
        .key(Key::Enter)
        .wait_for("[Result]")
        .expect_row_with(&["▸ 42"]);
    let mut v = t.quit();
    let run = &v.observed.runs[0];
    let (asked, ollama) = (run.asked_programs.clone(), run.ollama_calls.clone());
    v.check(
        "it alone is asked, and nobody else is looked for",
        asked.len() == 1 && ollama.is_empty(),
        format!("{asked:?} {ollama:?}"),
    );
    expect_program(&mut v, &asked[0], "my-ai", &["--brief", "a b"]);
    let parts = ["\ndata(id BIGINT, customer VARCHAR, amount BIGINT)\n"];
    expect_prompt(&mut v, &asked[0].prompt, &parts, &["West", "orders.csv"]);
    expect_nothing_else(&mut v);
    v.finish();
}

/// One that never answers, one that fails, one that asks back: each leaves the
/// question, and the next Enter asks again. The one that answers leaves a child
/// behind, which has its output open.
#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn tui_db_an_ai_that_does_not_help_leaves_the_question() {
    let answers = "case $(grep -c . \"${0%/*}/calls.log\") in\n\
                   1) sleep 60 & echo $! >> \"$PIDS\"; wait ;;\n\
                   2) echo 'Not logged \\033[2Jin'; exit 1 ;;\n\
                   3) echo 'Which orders do you mean?'; echo; echo 'All of them?' ;;\n\
                   *) sleep 60 & echo $! >> \"$PIDS\"; echo 'SELECT 42 AS answer' ;;\nesac";
    let id = "tui_db_an_ai_that_does_not_help_leaves_the_question";
    let scenario = scenario(id)
        .with_ai("claude", answers)
        .with_env("KURAMA_TEST_ASK_SECONDS", "3");
    let mut t = open_app(scenario);
    t.key(Key::Char('a'))
        .wait_for("Enter asks Claude Code")
        .type_text("the answer")
        .key(Key::Enter)
        .wait_for("Asking Claude Code, which sends it to Anthropic, with")
        .wait_for("no rows… 1 s")
        .expect_footer_contains("Esc stop")
        .snapshot("asking");
    let first = t.wait_for_process_ids(2);
    t.wait_for("Claude Code failed. Ctrl-Y copies the question.")
        .expect_text("no answer in 3 seconds")
        .expect_text("the answer▏")
        .wait_for_the_end_of(&first, Duration::from_secs(10))
        .key(Key::Enter)
        .wait_for("Not logged ")
        .expect_text("[2Jin")
        .expect_text("the answer▏")
        .snapshot("failed")
        .key(Key::Enter)
        .wait_for("Claude Code says:")
        .expect_text("Which orders do you mean?")
        .expect_text("All of them?")
        .snapshot("prose")
        .key(Key::Enter)
        .wait_for("▏SELECT 42 AS answer");
    let all = t.wait_for_process_ids(6);
    t.wait_for_the_end_of(&all, Duration::from_secs(10))
        .key(Key::Enter)
        .wait_for("[Result]")
        .expect_row_with(&["▸ 42"]);
    let mut v = t.quit();
    expect_nothing_else(&mut v);
    v.finish();
}

/// `Esc` ends it and what it started, a paste too, and so does the end of kurama.
#[test]
fn tui_db_an_ai_that_is_stopped_ends_with_its_children() {
    let answers = "sleep 60 & echo $! >> \"$PIDS\"; trap '' TERM HUP; wait";
    let id = "tui_db_an_ai_that_is_stopped_ends_with_its_children";
    let mut t = open_app(scenario(id).with_ai("claude", answers));
    let limit = Duration::from_secs(10);
    t.key(Key::Char('a'))
        .wait_for("Enter asks Claude Code")
        .type_text("the answer")
        .key(Key::Enter)
        .wait_for("Asking Claude Code");
    let stopped = t.wait_for_process_ids(2);
    t.key(Key::Esc)
        .wait_for("Enter asks Claude Code")
        .expect_text("the answer▏")
        .expect_no_text("failed")
        .wait_for_the_end_of(&stopped, limit)
        .key(Key::Enter);
    let pasted = t.wait_for_process_ids(4);
    t.paste_text("```sql\nSELECT 42 AS answer\n```")
        .wait_for("▏SELECT 42 AS answer")
        .wait_for_the_end_of(&pasted, limit)
        .key(Key::Ctrl('g'))
        .wait_for("Enter asks Claude Code")
        .key(Key::Enter)
        .wait_for_process_ids(6);
    // That none of them is left, every scenario checks.
    t.key(Key::Ctrl('c'));
    let mut v = t.exit();
    expect_nothing_else(&mut v);
    v.finish();
}

/// `Tab` names the next one, also the next time that the box opens.
#[test]
fn tui_db_tab_names_the_next_ai_for_the_session() {
    let id = "tui_db_tab_names_the_next_ai_for_the_session";
    let scenario = scenario(id)
        .with_ollama(Ollama::saying("SELECT 1 AS local"))
        .with_ai("claude", "echo 'SELECT 2 AS claude'")
        .with_ai("codex", "echo 'SELECT 3 AS codex'");
    let mut t = open_app(scenario);
    t.key(Key::Char('a'))
        .wait_for("Tab: Claude Code instead.")
        .key(Key::Char('\t'))
        .wait_for("Tab: Codex instead.")
        .key(Key::Char('\t'))
        .wait_for("Enter asks Codex, which sends it to OpenAI")
        .expect_text("Tab: gemma4:12b in Ollama instead.")
        .type_text("x")
        .key(Key::Enter)
        .wait_for("▏SELECT 3 AS codex")
        .key(Key::Ctrl('g'))
        .wait_for("Enter asks Codex")
        .key(Key::Esc)
        .wait_for("▏SELECT 3 AS codex")
        .key(Key::Ctrl('c'));
    let mut v = t.exit();
    let asked: Vec<_> = v.observed.runs[0].asked_programs.iter().collect();
    let asked: Vec<_> = asked.iter().map(|asked| asked.program.clone()).collect();
    v.check(
        "Codex alone is asked",
        asked == ["codex"],
        format!("{asked:?}"),
    );
    expect_nothing_else(&mut v);
    v.finish();
}

/// Keys that come before the box has named anyone: `Enter` neither asks nor copies.
#[test]
fn tui_db_enter_waits_until_an_ai_is_named() {
    let id = "tui_db_enter_waits_until_an_ai_is_named";
    let ollama = Ollama {
        lists_after: Duration::from_secs(1),
        ..Ollama::saying("SELECT 1 AS one")
    };
    let mut t = open_app(scenario(id).with_ollama(ollama));
    t.type_text("ax\r")
        .wait_for("Enter asks gemma4:12b in Ollama, on this computer,")
        .expect_text("x▏")
        .expect_no_request("/ollama/api/generate")
        .key(Key::Enter)
        .wait_for("▏SELECT 1 AS one")
        .key(Key::Ctrl('c'));
    let mut v = t.exit();
    let copies = v.observed.runs[0].clipboard_calls.len();
    v.check("nothing is copied", copies == 0, copies.to_string());
    expect_nothing_else(&mut v);
    v.finish();
}

/// Kurama leaves columns out and says so, and Ollama gets a question that it has
/// room for.
#[test]
fn tui_db_a_model_with_little_room_gets_fewer_columns() {
    let id = "tui_db_a_model_with_little_room_gets_fewer_columns";
    let ollama = Ollama {
        context: 2440,
        ..Ollama::saying("SELECT 1 AS one")
    };
    let mut t = open_app(scenario(id).with_ollama(ollama));
    t.key(Key::Char('a'))
        .wait_for("It has no room for more of them. Ctrl-Y copies all.")
        .type_text("x")
        .snapshot("question")
        .key(Key::Enter)
        .wait_for("▏SELECT 1 AS one")
        .key(Key::Ctrl('c'));
    let mut v = t.exit();
    let asked = v.observed.runs[0].ollama_calls.last().unwrap().body.clone();
    let prompt = asked["prompt"].as_str().unwrap_or_default();
    v.check(
        "all that the model has room for is asked for",
        asked["options"] == json!({"num_ctx": 2440, "temperature": 0}),
        asked["options"].to_string(),
    );
    // Two characters a token, and 2048 tokens for the answer.
    v.check(
        "the prompt is that short, and has the question",
        prompt.len() < 2 * (2440 - 2048) && prompt.contains("The question: x\n"),
        format!("{} characters: {prompt}", prompt.len()),
    );
    expect_nothing_else(&mut v);
    v.finish();
}

/// `ask = "copy"` is how it is turned off, with all of them there.
#[test]
fn tui_db_asking_from_the_box_can_be_turned_off() {
    let id = "tui_db_asking_from_the_box_can_be_turned_off";
    let scenario = scenario(id)
        .with_extra_config("[tui]\nask = \"copy\"\n")
        .with_ollama(Ollama::saying("it is not asked"))
        .with_ai("claude", "echo it is not asked");
    let mut t = open_app(scenario);
    t.key(Key::Char('a'))
        .wait_for("Enter copies it with 3 tables, 12 columns, no rows.")
        .type_text("x")
        .expect_footer_contains("Enter copy  Esc cancel")
        .key(Key::Enter)
        .wait_for("Copied with 3 tables, 12 columns, no rows.")
        .key(Key::Esc);
    let mut v = t.quit();
    let run = &v.observed.runs[0];
    let asked = (run.asked_programs.len(), run.ollama_calls.len());
    v.check(
        "nobody is asked or looked for",
        asked == (0, 0),
        format!("{asked:?}"),
    );
    expect_nothing_else(&mut v);
    v.finish();
}
