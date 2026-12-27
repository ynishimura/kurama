use super::*;
use crate::domain::types::asked_ai::ModelPlace;
use crate::shell::tui::testing::{claude_code, codex, ollama};

const TAB: KeyCode = KeyCode::Tab;

fn with(contents: &str) -> AskedWith {
    AskedWith {
        contents: Ok(contents.into()),
        is_cut: false,
        notes: Vec::new(),
        code: "statement",
        has_failed: false,
    }
}

fn found(asked: &mut AskBox, ais: &[AskedAi]) {
    let code = asked.take_news(AskNews::Found(ais.to_vec()), AnswerLanguage::Sql);
    assert_eq!(code, None);
}

fn answered(asked: &mut AskBox, answer: Result<&str, &str>) -> Option<String> {
    asked.step = AskStep::Asking(3);
    let answer = answer.map(str::to_owned).map_err(str::to_owned);
    asked.take_news(AskNews::Answered(answer), AnswerLanguage::Sql)
}

/// The box as a person reads it.
fn text(asked: &AskBox, with: &AskedWith) -> String {
    let lines = asked.modal(with, 54).body.into_iter();
    lines
        .map(|line| line.to_string())
        .collect::<Vec<_>>()
        .join(" ")
}

/// The line that is typed stays, and what a paste has of a terminal is seen.
#[test]
fn ask_box_shows_the_end_of_a_long_question() {
    let question = format!("one\n{}\u{1b}[2J", "二".repeat(200));
    let asked = AskBox {
        question: question.into(),
        ..AskBox::default()
    };
    let lines = asked.question_lines(54, QUESTION_ROWS);
    assert_eq!(lines.len(), QUESTION_ROWS);
    let last = lines[QUESTION_ROWS - 1].to_string();
    assert!(last.ends_with(&format!("\\u001b[2J{CURSOR}")), "{last}");
    assert!(lines.iter().all(|line| line.width() <= 54));
}

/// `q` is a letter of the question, and closes the box after the copy.
#[test]
fn ask_box_closes_by_q_only_after_the_copy() {
    for (step, closes) in [(AskStep::Question, false), (AskStep::Sent, true)] {
        let mut asked = AskBox {
            step,
            ..AskBox::default()
        };
        let action = asked.handle_key(KeyCode::Char('q').into());
        assert_eq!(matches!(action, AskAction::Close), closes);
        assert_eq!(asked.question.as_str(), if closes { "" } else { "q" });
    }
}

/// Who gets the question is told before it goes, also where that is another
/// computer than this one.
#[test]
fn ask_box_names_who_is_asked_and_with_what() {
    let cloud = ollama("glm:cloud", 9000, ModelPlace::Cloud("ollama.com".into()));
    let other = ModelPlace::Address("http://gpu:11434".into());
    for (ai, line) in [
        (
            ollama("gemma4:12b", 9000, ModelPlace::ThisComputer),
            "Enter asks gemma4:12b in Ollama, on this computer, with 4 tables, no rows.",
        ),
        (
            ollama("m\u{1b}[2J", 9000, other),
            "Enter asks m\\u001b[2J in Ollama, at http://gpu:11434, with 4 tables, no rows.",
        ),
        (
            cloud,
            "Enter asks glm:cloud in Ollama, which sends it to ollama.com, with 4 tables, no rows.",
        ),
        (
            claude_code(),
            "Enter asks Claude Code, which sends it to Anthropic, with 4 tables, no rows.",
        ),
    ] {
        let mut asked = AskBox::default();
        found(&mut asked, &[ai]);
        let text = text(&asked, &with("4 tables, no rows"));
        assert!(text.contains(line), "{text}");
        assert_eq!(asked.hints(), ASK_ONE_HINTS);
    }
}

/// `Enter` waits until the box says what it does: nobody is asked before being
/// named, and nothing is copied just before one is.
#[test]
fn ask_box_enter_does_nothing_while_it_looks_for_an_ai() {
    let mut asked = AskBox::default();
    let sends = |asked: &mut AskBox, key: KeyEvent| match asked.handle_key(key) {
        AskAction::Send(to) => Some(to),
        _ => None,
    };
    let enter = KeyEvent::from(KeyCode::Enter);
    let copy = KeyEvent::new(KeyCode::Char('y'), KeyModifiers::CONTROL);
    assert_eq!(asked.open(), AskEffect::Find);
    let shown = text(&asked, &with("1 path"));
    assert!(shown.ends_with(LOOKING), "{shown}");
    assert_eq!(asked.hints(), LOOKING_HINTS);
    assert_eq!(sends(&mut asked, enter), None);
    assert_eq!(sends(&mut asked, copy), Some(SendTo::Clipboard));
    found(&mut asked, &[]);
    let shown = text(&asked, &with("1 path"));
    assert!(shown.ends_with("Enter copies it with 1 path."), "{shown}");
    assert_eq!(asked.hints(), QUESTION_HINTS);
    assert_eq!(sends(&mut asked, enter), Some(SendTo::Clipboard));
    assert_eq!(sends(&mut asked, TAB.into()), None);
    found(&mut asked, &[codex()]);
    assert_eq!(sends(&mut asked, enter), Some(SendTo::Ai));
    assert_eq!(sends(&mut asked, copy), Some(SendTo::Clipboard));
    // The next time it is named at once.
    asked.open();
    assert_eq!(sends(&mut asked, enter), Some(SendTo::Ai));
}

/// The statement that failed can have a value, so it is told in every step, also
/// where another AI than the first one gets it.
#[test]
fn ask_box_tells_of_the_failed_statement_in_every_step() {
    let failed = "with the failed statement, its error, 1 path";
    let mut asked = AskBox::default();
    found(&mut asked, &[claude_code(), codex()]);
    let mut with = with("1 path");
    with.has_failed = true;
    let shown = text(&asked, &with);
    let alone = "Enter alone asks for the correction.";
    assert!(shown.contains(failed) && shown.ends_with(alone), "{shown}");
    answered(&mut asked, Ok("Which one?"));
    asked.handle_key(TAB.into());
    let shown = text(&asked, &with);
    let named = format!("Enter asks Codex, which sends it to OpenAI, {failed}.");
    assert!(shown.contains(&named), "{shown}");
    for step in [AskStep::Asking(1), AskStep::Sent] {
        asked.step = step;
        let shown = text(&asked, &with);
        assert!(shown.contains(failed), "{shown}");
    }
    with.contents = Err("reading".into());
    for to in [SendTo::Ai, SendTo::Clipboard] {
        asked.step = AskStep::Waiting(to);
        let shown = text(&asked, &with);
        let ends = "with the failed statement, its error, and after reading";
        assert!(shown.ends_with(ends), "{shown}");
    }
}

/// What is told is of the one that gets it: the clipboard has room for all.
#[test]
fn ask_box_fits_the_question_to_where_it_goes() {
    let write = |chars: usize| Prompt {
        text: "x".repeat(chars),
        contents: chars.to_string(),
    };
    let mut asked = AskBox::default();
    found(
        &mut asked,
        &[ollama("small", 3000, ModelPlace::ThisComputer)],
    );
    let mut is_cut = |step: AskStep| {
        asked.step = step;
        asked.fit(asked.goes_to(), write).is_cut
    };
    assert!(is_cut(AskStep::Question) && is_cut(AskStep::Waiting(SendTo::Ai)));
    assert!(is_cut(AskStep::Asking(1)));
    assert!(!is_cut(AskStep::Waiting(SendTo::Clipboard)) && !is_cut(AskStep::Sent));
}

/// `Tab` goes through all of them, and the one it named is named the next time.
#[test]
fn ask_box_keeps_the_ai_that_was_chosen() {
    let local = ollama("gemma4:12b", 9000, ModelPlace::ThisComputer);
    let all = [local.clone(), claude_code(), codex()];
    let mut asked = AskBox::default();
    asked.open();
    found(&mut asked, &all);
    assert_eq!(asked.hints(), ASK_ONE_OF_HINTS);
    let shown = text(&asked, &with("1 path"));
    assert!(shown.contains("Tab: Claude Code instead."), "{shown}");
    for next in [&all[1], &all[2], &all[0], &all[1]] {
        asked.handle_key(TAB.into());
        assert_eq!(asked.named(), Some(next));
    }
    asked.open();
    assert_eq!(asked.named(), Some(&all[1]));
    // Another one does not take its place while the box is open, but the next
    // time, where it is still gone.
    found(&mut asked, &[local.clone(), codex()]);
    assert_eq!(asked.named(), Some(&all[1]));
    asked.open();
    assert_eq!(asked.named(), Some(&local));
    // One that nobody chose is the first of the last list.
    found(&mut asked, &[codex()]);
    asked.open();
    assert_eq!(asked.named(), Some(&codex()));
    found(&mut asked, &all);
    asked.open();
    assert_eq!(asked.named(), Some(&local));
}

#[test]
fn ask_box_counts_the_seconds_and_esc_stops() {
    let mut asked = AskBox::default();
    found(&mut asked, &[claude_code(), codex()]);
    asked.question = "x".into();
    asked.step = AskStep::Asking(0);
    asked.take_news(AskNews::Waited(12), AnswerLanguage::Sql);
    let shown = text(&asked, &with("1 path"));
    let waiting = "Asking Claude Code, which sends it to Anthropic, with 1 path… 12 s";
    assert!(shown.ends_with(waiting), "{shown}");
    assert_eq!(asked.hints(), ASKING_HINTS);
    for key in [KeyCode::Enter, TAB, KeyCode::Char('q')] {
        assert!(matches!(asked.handle_key(key.into()), AskAction::Stay));
    }
    assert!(matches!(
        asked.handle_key(KeyCode::Esc.into()),
        AskAction::Stop
    ));
    assert!(asked.takes_text() && asked.question.as_str() == "x");
}

#[test]
fn ask_box_takes_the_statement_of_an_answer() {
    let mut asked = AskBox::default();
    found(&mut asked, &[claude_code()]);
    for (said, sql) in [
        ("Sure:\n```sql\nSELECT 1;\n```\nIt is one.", "SELECT 1"),
        ("SELECT 2", "SELECT 2"),
    ] {
        assert_eq!(answered(&mut asked, Ok(said)).as_deref(), Some(sql));
        assert_eq!(asked.step, AskStep::Sent);
    }
}

/// The question stays, with the first lines of what came instead, which no
/// terminal obeys.
#[test]
fn ask_box_shows_an_answer_without_a_statement_and_a_failure() {
    let mut asked = AskBox::default();
    found(&mut asked, &[claude_code(), codex()]);
    asked.question = "x".into();
    let long = "Which table?\n\n\u{1b}[2J2\n3\n4\n5\n6";
    assert_eq!(answered(&mut asked, Ok(long)), None);
    assert!(asked.takes_text());
    let shown = text(&asked, &with("1 path"));
    let said = "Claude Code says: Which table?  [2J2 3 4 …";
    assert!(shown.ends_with(said), "{shown}");
    let short = "```sql\n```\nThere is none.";
    assert_eq!(answered(&mut asked, Ok(short)), None);
    assert!(!text(&asked, &with("1 path")).contains('…'));
    // It is of the one that was asked.
    let why = "Not logged in\u{7} · Please run /login";
    assert_eq!(answered(&mut asked, Err(why)), None);
    asked.handle_key(TAB.into());
    let shown = text(&asked, &with("1 path"));
    let failed = "Claude Code failed. Ctrl-Y copies the question. \
                  Not logged in  · Please run /login";
    assert!(shown.ends_with(failed), "{shown}");
    asked.open();
    assert!(!text(&asked, &with("1 path")).contains("failed"));
}

#[test]
fn ask_box_says_that_the_question_is_cut() {
    let mut asked = AskBox::default();
    found(&mut asked, &[claude_code()]);
    let mut with = with("1 path");
    assert!(!text(&asked, &with).contains("no room"));
    with.is_cut = true;
    let cut = "It has no room for more of them.";
    assert!(text(&asked, &with).ends_with(&format!("{cut} Ctrl-Y copies all.")));
    // `Enter` can come before what is cut is known.
    asked.step = AskStep::Asking(1);
    assert!(text(&asked, &with).ends_with(cut));
}

/// Nothing of the box is lost at 80 x 24, which has 18 lines for it.
#[test]
fn ask_box_fits_a_small_terminal() {
    let host = "http://a-computer-with-a-name.example.com:11434";
    let local = ollama("a-model:12b", 9000, ModelPlace::Address(host.into()));
    let mut asked = AskBox {
        question: "x".repeat(1000).into(),
        ..AskBox::default()
    };
    found(&mut asked, &[local, claude_code()]);
    let mut with = with("40 tables, 310 columns, 12 more by name, no rows");
    with.has_failed = true;
    with.notes = vec!["n".repeat(100), "m".repeat(50)];
    assert!(asked.modal(&with, 54).body.len() <= 18);
    with.is_cut = true;
    answered(&mut asked, Ok(&"word ".repeat(100)));
    let lines = asked.modal(&with, 54).body;
    assert!(lines.len() <= 18, "{lines:#?}");
    assert_eq!(lines[lines.len() - 1].to_string(), "…");
}
