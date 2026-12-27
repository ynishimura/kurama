use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::super::messages::ExplorerMessage;
use super::super::testing::fixtures;
use super::super::update::update;
use super::*;
use crate::domain::types::asked_ai::AskedAi;
use crate::domain::types::limits::ASK;
use crate::shell::tui::ask_box::{AskStep, NO_FILTER, PASTED_PROMPT};
use crate::shell::tui::testing::{claude_code, codex};

const CTRL_G: KeyEvent = KeyEvent::new(KeyCode::Char('g'), KeyModifiers::CONTROL);
const CTRL_Z: KeyEvent = KeyEvent::new(KeyCode::Char('z'), KeyModifiers::CONTROL);

/// Where the box opens, there is no AI, until the test finds one.
fn key(model: &mut ExplorerModel, key: impl Into<KeyEvent>) -> Vec<ExplorerEffect> {
    let effects = update(model, ExplorerMessage::Key(key.into()));
    if effects == [ExplorerEffect::Ai(AskEffect::Find)] && model.ask.named().is_none() {
        found(model, &[]);
    }
    effects
}

/// The filter whose preview a paste asks for: it never applies one.
fn paste(model: &mut ExplorerModel, text: &str) -> Option<String> {
    match update(model, ExplorerMessage::Pasted(text.into())).as_slice() {
        [] => None,
        [ExplorerEffect::PreviewJq { filter, .. }] => Some(filter.clone()),
        effects => panic!("a paste only shows a preview: {effects:?}"),
    }
}

fn copied(effects: &[ExplorerEffect]) -> &str {
    match effects {
        [ExplorerEffect::CopyToClipboard { text }] => text,
        _ => panic!("nothing is copied"),
    }
}

fn filter(model: &ExplorerModel) -> &str {
    match &model.modal {
        Some(ExplorerModal::JqInput(input)) => input.as_str(),
        _ => panic!("the filter box is open"),
    }
}

fn cursor(model: &ExplorerModel) -> usize {
    match &model.modal {
        Some(ExplorerModal::JqInput(input)) => input.input.cursor(),
        _ => panic!("the filter box is open"),
    }
}

/// Neither a value of the response, nor its headers, nor where it came from.
#[test]
fn explorer_a_question_is_copied_with_the_paths_of_the_response() {
    for mut model in [fixtures::result(), fixtures::result_tree()] {
        key(&mut model, KeyCode::Char('a'));
        "names?".chars().for_each(|ch| {
            key(&mut model, KeyCode::Char(ch));
        });
        let effects = key(&mut model, KeyCode::Enter);
        let text = copied(&effects);
        for part in ["The question: names?\n", "\n.tags[]  string\n", "jq 1.7"] {
            assert!(text.contains(part), "{part:?} is not in {text}");
        }
        for absent in [
            "Pochi",
            "friendly",
            "petstore",
            "example.com",
            "application/json",
        ] {
            assert!(!text.contains(absent), "{absent:?} is in {text}");
        }
        update(&mut model, ExplorerMessage::Copied(Ok(())));
        assert_eq!(model.ask.step, AskStep::Sent);
        assert_eq!(paste(&mut model, ".tags[]").as_deref(), Some(".tags[]"));
    }
}

/// An applied filter and one in its box go back with what is wrong with them,
/// which is said without the filter once more.
#[test]
fn explorer_a_failed_filter_is_asked_again_by_two_keys() {
    let error = "invalid jq filter \"# a\\n.tags[\": expected a closing bracket";
    let mut applied = fixtures::result();
    paste(&mut applied, "# a\n.tags[");
    let mut typed = applied.clone();
    key(&mut applied, KeyCode::Enter);
    update(&mut applied, ExplorerMessage::JqApplied(Err(error.into())));
    update(&mut typed, ExplorerMessage::JqPreviewed(Err(error.into())));
    for (mut model, opens) in [(applied, KeyCode::Char('a').into()), (typed, CTRL_G)] {
        key(&mut model, opens);
        let effects = key(&mut model, KeyCode::Enter);
        let text = copied(&effects);
        let failed = "```jq\n# a\n.tags[\n```\n\nThe error: expected a closing bracket\n";
        assert!(text.contains(failed), "{text}");
    }
    // With nothing that failed it needs the words.
    let mut model = fixtures::result_jq();
    key(&mut model, KeyCode::Char('a'));
    assert!(key(&mut model, KeyCode::Enter).is_empty());
    assert_eq!(model.notice.as_deref(), Some(NO_QUESTION));
}

#[test]
fn explorer_a_paste_replaces_the_filter_and_it_comes_back() {
    let answer = "Like this:\r\n```\r\n# each\r\n.tags[] # name\r\n| length\r\n```\r\n";
    let asked = |mut model: ExplorerModel| {
        key(&mut model, CTRL_G);
        model
    };
    let mut typed = fixtures::result_jq();
    key(&mut typed, KeyCode::Char('j'));
    for mut model in [
        fixtures::result_jq(),
        asked(fixtures::result_jq()),
        typed.clone(),
        asked(typed),
    ] {
        let before = match &model.screen {
            Screen::Result(result) => result.jq.clone().unwrap(),
            _ => unreachable!(),
        };
        let pasted = "# each\n.tags[] # name\n| length";
        assert_eq!(paste(&mut model, answer).as_deref(), Some(pasted));
        assert_eq!(filter(&model), pasted);
        assert_eq!(cursor(&model), 0, "it is read from its first line");
        key(&mut model, CTRL_Z);
        assert_eq!(filter(&model), before);
        key(&mut model, CTRL_Z);
        let effects = key(&mut model, KeyCode::Enter);
        assert!(matches!(
            effects.as_slice(),
            [ExplorerEffect::ApplyJq { filter, .. }] if filter == pasted
        ));
    }
}

#[test]
fn explorer_a_paste_into_a_filter_goes_where_the_cursor_is() {
    let mut model = fixtures::result();
    key(&mut model, KeyCode::Char('j'));
    ".tags".chars().for_each(|ch| {
        key(&mut model, KeyCode::Char(ch));
    });
    assert_eq!(paste(&mut model, "[]\n").as_deref(), Some(".tags[]"));
    // The box of the question goes back to it, and to its preview.
    key(&mut model, CTRL_G);
    let effects = key(&mut model, KeyCode::Esc);
    assert!(matches!(
        effects.as_slice(),
        [ExplorerEffect::PreviewJq { .. }]
    ));
    assert_eq!(filter(&model), ".tags[]");
    // Once it is applied, the next one takes its place, wherever the cursor is.
    key(&mut model, KeyCode::Enter);
    model.modal = None;
    key(&mut model, KeyCode::Char('j'));
    assert_eq!(cursor(&model), filter(&model).len());
    let next = ".tags\n| length";
    assert_eq!(paste(&mut model, next).as_deref(), Some(next));
    key(&mut model, KeyCode::Down);
    assert_eq!(paste(&mut model, ".id").as_deref(), Some(".id"));
    key(&mut model, CTRL_Z);
    assert_eq!(filter(&model), next);
    // What goes on from a filter is none by itself.
    let longer = ".tags\n| length| .id";
    assert_eq!(paste(&mut model, "| .id").as_deref(), Some(longer));
}

/// Where there is no response, or none that jq reads, nothing is replaced.
#[test]
fn explorer_a_paste_that_is_no_answer_changes_nothing() {
    for mut model in [fixtures::loaded(), fixtures::form(), fixtures::form_body()] {
        assert_eq!(paste(&mut model, ".tags[]"), None);
        assert!(model.modal.is_none() && model.notice.is_none());
    }
    let mut model = fixtures::ask_copied();
    let Some(ExplorerModal::Ask(asked)) = &model.modal else {
        panic!("the box is open");
    };
    let question = prompt(&model, asked, ASK.schema_chars).text;
    assert_eq!(paste(&mut model, &question), None);
    assert_eq!(model.notice.as_deref(), Some(PASTED_PROMPT));
    for sentence in [
        "Which tags do you mean?",
        "```jq\n```\nThere is none.",
        " \n",
    ] {
        assert_eq!(paste(&mut model, sentence), None);
        assert_eq!(model.notice.as_deref(), Some(NO_FILTER));
        assert!(matches!(model.modal, Some(ExplorerModal::Ask(_))));
    }
    let mut model = fixtures::result();
    if let Screen::Result(result) = &mut model.screen {
        result.parsed_body = None;
    }
    assert_eq!(paste(&mut model, ".tags[]"), None);
    assert_eq!(model.notice.as_deref(), Some(NO_JSON));
    model.notice = None;
    key(&mut model, KeyCode::Char('a'));
    assert_eq!(
        (&model.modal, model.notice.as_deref()),
        (&None, Some(NO_JSON))
    );
}

/// It is asked again until it is answered.
#[test]
fn explorer_the_question_is_kept_until_a_filter_works() {
    let mut model = fixtures::ask_copied();
    let asked = model.ask.question.clone();
    for outcome in [Err("undefined".into()), Ok(vec!["dog".into()])] {
        let is_answered = outcome.is_ok();
        paste(&mut model, "```jq\n.tags[]\n```");
        key(&mut model, KeyCode::Enter);
        update(&mut model, ExplorerMessage::JqApplied(outcome));
        assert_eq!(model.ask.is_empty(), is_answered);
        assert!(is_answered || model.ask.question == asked);
    }
    // One that is typed and not copied yet stays with every filter.
    key(&mut model, KeyCode::Char('a'));
    key(&mut model, KeyCode::Char('x'));
    key(&mut model, KeyCode::Esc);
    paste(&mut model, ".tags");
    key(&mut model, KeyCode::Enter);
    update(&mut model, ExplorerMessage::JqApplied(Ok(vec![])));
    assert_eq!(model.ask.question.as_str(), "x");
}

/// `Up` and `Down` go through the lines of a filter first, and from its ends to
/// the ones that were applied before.
#[test]
fn explorer_the_arrows_go_through_a_long_filter() {
    let mut model = fixtures::result_jq();
    paste(&mut model, "```\n.tags\n| length\n```");
    key(&mut model, KeyCode::Down);
    assert_eq!((filter(&model), cursor(&model)), (".tags\n| length", 6));
    key(&mut model, KeyCode::Up);
    assert_eq!((filter(&model), cursor(&model)), (".tags\n| length", 0));
    let last = model.jq_history.last().expect("one was applied").clone();
    key(&mut model, KeyCode::Up);
    assert_eq!(filter(&model), last);
    key(&mut model, KeyCode::Down);
    assert_eq!(filter(&model), ".tags\n| length");
}

fn found(model: &mut ExplorerModel, ais: &[AskedAi]) {
    update(model, ExplorerMessage::Ai(AskNews::Found(ais.to_vec())));
}

/// Its filter is in the box, with its preview, and a failed one goes back with
/// two keys.
#[test]
fn explorer_an_ai_writes_the_filter_and_corrects_it() {
    let mut model = fixtures::result();
    let effects = key(&mut model, KeyCode::Char('a'));
    assert_eq!(effects, [ExplorerEffect::Ai(AskEffect::Find)]);
    found(&mut model, &[claude_code(), codex()]);
    key(&mut model, KeyCode::Char('x'));
    let effects = key(&mut model, KeyCode::Enter);
    let [ExplorerEffect::Ai(AskEffect::Send { ai, prompt })] = effects.as_slice() else {
        panic!("an AI is asked: {effects:?}");
    };
    assert_eq!(ai, &claude_code());
    assert!(prompt.contains("\n.tags[]  string\n"), "{prompt}");
    let answer = AskNews::Answered(Ok("```jq\n.tag[]\n```".into()));
    let effects = update(&mut model, ExplorerMessage::Ai(answer));
    let previews = |effects: &[ExplorerEffect], wanted: &str| matches!(effects, [ExplorerEffect::PreviewJq { filter, .. }] if filter == wanted);
    assert!(previews(&effects, ".tag[]"));
    assert_eq!((filter(&model), cursor(&model)), (".tag[]", 0));
    assert_eq!(model.notice.as_deref(), Some(ANSWERED));
    key(&mut model, KeyCode::Enter);
    let error = "cannot iterate over null".to_owned();
    update(&mut model, ExplorerMessage::JqApplied(Err(error)));
    key(&mut model, KeyCode::Char('a'));
    let effects = key(&mut model, KeyCode::Enter);
    let [ExplorerEffect::Ai(AskEffect::Send { prompt, .. })] = effects.as_slice() else {
        panic!("an AI is asked: {effects:?}");
    };
    assert!(prompt.contains("```jq\n.tag[]\n```\n\nThe error: cannot iterate over null\n"));
    // A paste ends it, and `Esc` too.
    let effects = update(&mut model, ExplorerMessage::Pasted(".tags[]".into()));
    assert!(previews(&effects[..1], ".tags[]"));
    assert_eq!(effects[1..], [ExplorerEffect::Ai(AskEffect::Stop)]);
    key(&mut model, CTRL_G);
    key(&mut model, KeyCode::Enter);
    let effects = key(&mut model, KeyCode::Esc);
    assert_eq!(effects, [ExplorerEffect::Ai(AskEffect::Stop)]);
    assert!(matches!(model.modal, Some(ExplorerModal::Ask(_))));
}

/// The one that `Tab` named is for the screen, and the question for a response.
#[test]
fn explorer_the_next_response_is_asked_about_by_the_same_ai() {
    let mut model = fixtures::result();
    key(&mut model, KeyCode::Char('a'));
    found(&mut model, &[claude_code(), codex()]);
    key(&mut model, KeyCode::Tab);
    key(&mut model, KeyCode::Char('x'));
    for _ in 0..2 {
        key(&mut model, KeyCode::Esc);
    }
    let mut model = fixtures::response(model, 200, "{\"id\": 1}");
    assert!(model.ask.is_empty());
    key(&mut model, KeyCode::Char('a'));
    assert_eq!(model.ask.named(), Some(&codex()));
}

/// The title and the line that says it runs have one line for a filter.
#[test]
fn explorer_a_filter_is_told_without_the_comments_over_it() {
    let filter = "# state is \"open\"\n.[]\n  # all\n| select(.state == \"open\") # a guess";
    let told = super::super::model::one_line(filter);
    assert_eq!(told, ".[] | select(.state == \"open\") # a guess");
}
