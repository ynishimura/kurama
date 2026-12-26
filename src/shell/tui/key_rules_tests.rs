//! What the last row says of a key is what the key does, on every recorded
//! screen state, also while a request runs.

use std::collections::HashMap;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use ratatui::buffer::Buffer;

use super::ask_box::AskEffect;
use super::{activity, database, explorer, s3, tea, testing};

type Hints = Vec<(&'static str, &'static str)>;

/// Where a key led, in the terms the last row promises.
#[derive(Clone)]
struct Pressed {
    hints: Hints,
    quits: bool,
    /// The running request is told to end.
    stops: bool,
    shows_help: bool,
}

trait Screen: Sized {
    fn states() -> Vec<(String, Self)>;
    fn hints(&self) -> Hints;
    fn draw(&self) -> Buffer;
    fn press(self, key: KeyEvent) -> Pressed;
    fn after(self, key: KeyEvent) -> Self;
    fn takes_text(&self) -> bool;
}

/// Each fixture, and each again with a request running.
fn with_a_request<M>(
    fixtures: fn() -> Vec<(&'static str, M)>,
    run: fn(&mut M),
) -> Vec<(String, M)> {
    let idle = fixtures()
        .into_iter()
        .map(|(state, model)| (state.to_owned(), model));
    let running = fixtures().into_iter().map(|(state, mut model)| {
        run(&mut model);
        (format!("{state}, running"), model)
    });
    idle.chain(running).collect()
}

impl Screen for tea::update::TuiModel {
    fn states() -> Vec<(String, Self)> {
        testing::fixtures::all()
            .into_iter()
            .map(|(state, model)| (state.to_owned(), model))
            .collect()
    }
    fn hints(&self) -> Hints {
        tea::view::hints(self)
    }
    fn draw(&self) -> Buffer {
        testing::render_buffer(self, 120, 40)
    }
    fn press(self, key: KeyEvent) -> Pressed {
        let after = tea::update::update_key(self, key);
        Pressed {
            hints: after.model.hints(),
            quits: after.model.should_exit,
            stops: matches!(
                after.effects.as_slice(),
                [tea::effects::TuiEffect::StopRequest]
            ),
            shows_help: after.model.screen == tea::update::Screen::Help,
        }
    }
    fn after(self, key: KeyEvent) -> Self {
        tea::update::update_key(self, key).model
    }
    fn takes_text(&self) -> bool {
        self.takes_text()
    }
}

impl Screen for explorer::model::ExplorerModel {
    fn states() -> Vec<(String, Self)> {
        explorer::testing::fixtures::all()
            .into_iter()
            .map(|(state, model)| (state.to_owned(), model))
            .collect()
    }
    fn hints(&self) -> Hints {
        explorer::view::hints(self).to_vec()
    }
    fn draw(&self) -> Buffer {
        explorer::testing::render_buffer(self, 120, 40)
    }
    fn press(self, key: KeyEvent) -> Pressed {
        let key = explorer::messages::ExplorerMessage::Key(key);
        let (after, effects) = explorer::testing::update(self, key);
        Pressed {
            hints: after.hints(),
            quits: after.should_exit,
            stops: matches!(
                effects.as_slice(),
                [explorer::effects::ExplorerEffect::StopRequest
                    | explorer::effects::ExplorerEffect::Ai(AskEffect::Stop)]
            ),
            shows_help: after.modal == Some(explorer::model::ExplorerModal::Help),
        }
    }
    fn after(self, key: KeyEvent) -> Self {
        explorer::testing::update(self, explorer::messages::ExplorerMessage::Key(key)).0
    }
    fn takes_text(&self) -> bool {
        self.takes_text()
    }
}

impl Screen for database::model::DbModel {
    fn states() -> Vec<(String, Self)> {
        with_a_request(database::testing::fixtures::all, |model| {
            model.running = Some(database::model::Running {
                ask: database::effects::DbAsk::Query { sql: String::new() },
                elapsed_secs: 0,
                stopping: false,
            });
        })
    }
    fn hints(&self) -> Hints {
        database::view::hints(self).to_vec()
    }
    fn draw(&self) -> Buffer {
        database::testing::render_buffer(self, 120, 40)
    }
    fn press(mut self, key: KeyEvent) -> Pressed {
        let key = database::messages::DbMessage::Key(key);
        let effects = database::update::update(&mut self, key);
        Pressed {
            hints: self.hints(),
            quits: self.should_exit,
            stops: matches!(
                effects.as_slice(),
                [database::effects::DbEffect::Stop
                    | database::effects::DbEffect::Ai(AskEffect::Stop)]
            ),
            shows_help: matches!(self.modal, Some(database::model::DbModal::Help)),
        }
    }
    fn after(mut self, key: KeyEvent) -> Self {
        database::update::update(&mut self, database::messages::DbMessage::Key(key));
        self
    }
    fn takes_text(&self) -> bool {
        self.key_reader().takes_text()
    }
}

impl Screen for s3::model::S3Model {
    fn states() -> Vec<(String, Self)> {
        with_a_request(s3::testing::fixtures::all, |model| {
            model.running = Some(s3::model::Running {
                ask: s3::effects::S3Ask::Buckets,
                elapsed_secs: 0,
                stopping: false,
                next: None,
            });
        })
    }
    fn hints(&self) -> Hints {
        s3::view::hints(self).to_vec()
    }
    fn draw(&self) -> Buffer {
        s3::testing::render_buffer(self, 120, 40)
    }
    fn press(mut self, key: KeyEvent) -> Pressed {
        let key = s3::messages::S3Message::Key(key);
        let effects = s3::update::update(&mut self, key);
        Pressed {
            hints: self.hints(),
            quits: self.should_exit,
            stops: matches!(effects.as_slice(), [s3::effects::S3Effect::Stop]),
            shows_help: matches!(self.modal, Some(s3::model::S3Modal::Help)),
        }
    }
    fn after(mut self, key: KeyEvent) -> Self {
        s3::update::update(&mut self, s3::messages::S3Message::Key(key));
        self
    }
    fn takes_text(&self) -> bool {
        self.key_reader().takes_text()
    }
}

impl Screen for activity::update::ActivityModel {
    fn states() -> Vec<(String, Self)> {
        let states = activity::testing::fixtures::all().into_iter();
        states
            .map(|(state, model)| (state.to_owned(), model))
            .collect()
    }
    fn hints(&self) -> Hints {
        activity::view::hints(self).to_vec()
    }
    fn draw(&self) -> Buffer {
        activity::testing::render_buffer(self, 120, 40)
    }
    fn press(self, key: KeyEvent) -> Pressed {
        let after = self.after(key);
        Pressed {
            hints: after.hints(),
            quits: after.should_exit,
            stops: false,
            shows_help: false,
        }
    }
    fn after(mut self, key: KeyEvent) -> Self {
        activity::update::update(&mut self, activity::update::ActivityMessage::Key(key));
        self
    }
    fn takes_text(&self) -> bool {
        self.searching
    }
}

/// The key a hint names; `None` for one that names several, or typing.
pub(super) fn named_key(name: &str) -> Option<KeyEvent> {
    let code = match name {
        "Esc" => KeyCode::Esc,
        "Enter" => KeyCode::Enter,
        "Tab" => KeyCode::Tab,
        "F1" => KeyCode::F(1),
        _ => {
            let (name, modifiers) = match name.strip_prefix('^') {
                Some(name) => (name.to_lowercase(), KeyModifiers::CONTROL),
                None => (name.to_owned(), KeyModifiers::NONE),
            };
            let mut chars = name.chars();
            return match (chars.next(), chars.next()) {
                (Some(ch), None) => Some(KeyEvent::new(KeyCode::Char(ch), modifiers)),
                _ => None,
            };
        }
    };
    Some(code.into())
}

/// Every state of a screen in which a key does not do what is said of it.
fn broken_promises<S: Screen>() -> Vec<String> {
    let mut broken = Vec::new();
    let mut pressed: HashMap<KeyEvent, Vec<Pressed>> = HashMap::new();
    for (at, (state, screen)) in S::states().iter().enumerate() {
        let mut press = |key: KeyEvent| {
            let states = || S::states().into_iter();
            let press_all = || states().map(|(_, screen)| screen.press(key)).collect();
            pressed.entry(key).or_insert_with(press_all)[at].clone()
        };
        let hints = screen.hints();
        for &(name, action) in &hints {
            let kept: fn(&Pressed, &Hints) -> bool = match (name, action) {
                (_, "quit") => |after, _| after.quits,
                (_, "stop") => |after, _| after.stops && !after.quits,
                (_, "help") => |after, _| after.shows_help,
                ("Esc", _) | (_, "back") => {
                    |after, hints| after.hints != *hints && !after.stops && !after.quits
                }
                // The outcome of any other key is its own.
                _ => continue,
            };
            let key = named_key(name).unwrap_or_else(|| panic!("{state}: {name} {action}"));
            if !kept(&press(key), &hints) {
                broken.push(format!("{state}: {name} {action}"));
            }
        }
        let names_help = hints.iter().any(|(_, action)| *action == "help");
        let is_help = press(KeyCode::Null.into()).shows_help;
        for key in [KeyCode::Char('?'), KeyCode::F(1)] {
            if !names_help && !is_help && press(key.into()).shows_help {
                broken.push(format!("{state}: {key} opens a help that is not named"));
            }
            if is_help && press(key.into()).shows_help {
                broken.push(format!("{state}: {key} does not close the help"));
            }
        }
        let stops = hints.contains(&("Esc", "stop"));
        if !stops && testing::buffer_text(&screen.draw()).contains("Esc stops") {
            broken.push(format!("{state}: the text says that Esc stops"));
        }
        // What was being typed under a box is not lost to q.
        let is_box = hints.contains(&("Esc", "close")) || hints.contains(&("Enter", "back"));
        if is_box && !hints.iter().any(|(name, _)| *name == "type") {
            let after = press(KeyCode::Char('q').into());
            if after.quits || after.hints == hints {
                broken.push(format!("{state}: q does not close the box"));
            }
        }
    }
    broken
}

/// Every state that takes a paste without an input to show it in, or has one
/// that takes none. An input shows each key of its text, and the second press
/// of a key that is none leads nowhere new. No letter of a paste quits.
fn misplaced_pastes<S: Screen>() -> Vec<String> {
    let twice = S::states().into_iter().zip(S::states()).zip(S::states());
    let misplaced = twice.filter_map(|(((state, once), (_, twice)), (_, of_q))| {
        let key = KeyCode::Char('7').into();
        let takes_text = once.takes_text();
        let shows_text = once.after(key).draw() != twice.after(key).after(key).draw();
        let quits = takes_text && of_q.press(KeyCode::Char('q').into()).quits;
        (takes_text != shows_text || quits)
            .then(|| format!("{state}: takes a paste: {takes_text}, and a q in it quits: {quits}"))
    });
    misplaced.collect()
}

#[test]
fn a_paste_goes_into_an_input_or_nowhere() {
    let misplaced = [
        misplaced_pastes::<tea::update::TuiModel>(),
        misplaced_pastes::<explorer::model::ExplorerModel>(),
        misplaced_pastes::<database::model::DbModel>(),
        misplaced_pastes::<s3::model::S3Model>(),
        misplaced_pastes::<activity::update::ActivityModel>(),
    ]
    .concat();
    assert!(misplaced.is_empty(), "{}", misplaced.join("\n"));
}

#[test]
fn a_key_does_what_the_last_row_says_of_it() {
    let broken = [
        broken_promises::<tea::update::TuiModel>(),
        broken_promises::<explorer::model::ExplorerModel>(),
        broken_promises::<database::model::DbModel>(),
        broken_promises::<s3::model::S3Model>(),
        broken_promises::<activity::update::ActivityModel>(),
    ]
    .concat();
    assert!(broken.is_empty(), "{}", broken.join("\n"));
}
