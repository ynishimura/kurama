//! What the last row says of a key is what the key does, on every recorded
//! screen state, also while a request runs.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::{database, explorer, s3, tea, testing};

type Hints = &'static [(&'static str, &'static str)];

/// Where a key led, in the terms the last row promises.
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
    fn press(self, key: KeyEvent) -> Pressed;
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
}

impl Screen for explorer::model::ExplorerModel {
    fn states() -> Vec<(String, Self)> {
        explorer::testing::fixtures::all()
            .into_iter()
            .map(|(state, model)| (state.to_owned(), model))
            .collect()
    }
    fn hints(&self) -> Hints {
        explorer::view::hints(self)
    }
    fn press(self, key: KeyEvent) -> Pressed {
        // The runtime reads the keys itself while the API answers.
        let sending = matches!(
            self.modal,
            Some(explorer::model::ExplorerModal::Processing(_))
        );
        let quits = sending && super::event::is_quit_key(&key);
        let key = explorer::messages::ExplorerMessage::Key(key);
        let (after, _) = explorer::update::update(self, key);
        Pressed {
            hints: after.hints(),
            quits: quits || after.should_exit,
            stops: false,
            shows_help: after.modal == Some(explorer::model::ExplorerModal::Help),
        }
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
        database::view::hints(self)
    }
    fn press(mut self, key: KeyEvent) -> Pressed {
        let key = database::messages::DbMessage::Key(key);
        let effects = database::update::update(&mut self, key);
        Pressed {
            hints: self.hints(),
            quits: self.should_exit,
            stops: matches!(effects.as_slice(), [database::effects::DbEffect::Stop]),
            shows_help: matches!(self.modal, Some(database::model::DbModal::Help)),
        }
    }
}

impl Screen for s3::model::S3Model {
    fn states() -> Vec<(String, Self)> {
        with_a_request(s3::testing::fixtures::all, |model| {
            model.running = Some(s3::model::Running {
                ask: s3::effects::S3Ask::Buckets,
                elapsed_secs: 0,
                stopping: false,
            });
        })
    }
    fn hints(&self) -> Hints {
        s3::view::hints(self)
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
    let states = S::states();
    for (at, (state, screen)) in states.iter().enumerate() {
        let press = |key| S::states().swap_remove(at).1.press(key);
        let hints = screen.hints();
        for &(name, action) in hints {
            let kept: fn(&Pressed, Hints) -> bool = match action {
                "quit" => |after, _| after.quits,
                "stop" => |after, _| after.stops && !after.quits,
                "help" => |after, _| after.shows_help,
                "cancel" | "clear" | "close" => {
                    |after, hints| after.hints != hints && !after.stops && !after.quits
                }
                // The outcome of any other key is its own.
                _ => continue,
            };
            let key = named_key(name).unwrap_or_else(|| panic!("{state}: {name} {action}"));
            if !kept(&press(key), hints) {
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
        // What was being typed under a box is not lost to q.
        if matches!(hints, [("Esc", "close")] | [("Enter", "back")]) {
            let after = press(KeyCode::Char('q').into());
            if after.quits || after.hints == hints {
                broken.push(format!("{state}: q does not close the box"));
            }
        }
    }
    broken
}

#[test]
fn a_key_does_what_the_last_row_says_of_it() {
    let broken = [
        broken_promises::<tea::update::TuiModel>(),
        broken_promises::<explorer::model::ExplorerModel>(),
        broken_promises::<database::model::DbModel>(),
        broken_promises::<s3::model::S3Model>(),
    ]
    .concat();
    assert!(broken.is_empty(), "{}", broken.join("\n"));
}
