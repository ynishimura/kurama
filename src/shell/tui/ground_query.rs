//! Asks the terminal for its background color, and takes the answer out of
//! the keys it arrives among.
//!
//! The question is OSC 11, followed by a primary device attributes request
//! (DA1): a terminal that does not know the first answers the second at
//! once, so only one that answers neither is waited for in full. The answer
//! comes through stdin, where the keys do. Keys typed meanwhile are kept
//! for the event reader; an answer later than the wait (a slow SSH link)
//! reaches that reader as the keys crossterm reads into it, and
//! [`AnswerFilter`] takes it from there.

use std::io;
use std::os::fd::AsFd;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use rustix::event::{PollFd, PollFlags, Timespec, poll};

use super::event::Event;
use super::theme::Rgb;

/// The question and its fence, for the caller to write to the terminal.
pub const QUESTION: &str = "\x1b]11;?\x07\x1b[c";

const LONGEST_WAIT: Duration = Duration::from_millis(100);

/// The background the terminal reported, once it has.
pub type Ground = Arc<OnceLock<Rgb>>;

/// What was typed while the terminal was asked, and what takes the answer
/// out of the keys still to come.
pub struct EarlyInput {
    pub events: Vec<Event>,
    pub filter: AnswerFilter,
}

impl EarlyInput {
    /// For a terminal that is not asked.
    pub fn none() -> Self {
        Self {
            events: Vec::new(),
            filter: AnswerFilter::new(Ground::default()),
        }
    }
}

/// Read the answer to `QUESTION` into `ground`.
pub fn read_answer(ground: Ground) -> EarlyInput {
    let mut filter = AnswerFilter::new(ground);
    let events = decode_keys(&read_up_to_the_fence(io::stdin(), LONGEST_WAIT))
        .into_iter()
        .flat_map(|key| filter.pass(key))
        .collect();
    EarlyInput { events, filter }
}

/// What `input` holds up to the answer to the DA1 request, or everything
/// that arrives in `limit`. Stdin is read below `std::io::Stdin`, whose
/// buffer would keep bytes from crossterm.
fn read_up_to_the_fence(input: impl AsFd, limit: Duration) -> Vec<u8> {
    let deadline = Instant::now() + limit;
    let mut bytes = Vec::new();
    let mut chunk = [0; 256];
    while !holds_the_fence(&bytes) {
        let left = deadline.saturating_duration_since(Instant::now());
        let timeout = Timespec::try_from(left).expect("the limit is short");
        let mut streams = [PollFd::new(&input, PollFlags::IN)];
        match poll(&mut streams, Some(&timeout)) {
            Ok(1) if streams[0].revents().contains(PollFlags::IN) => {}
            _ => break,
        }
        match rustix::io::read(&input, &mut chunk) {
            Ok(length) if length > 0 => bytes.extend_from_slice(&chunk[..length]),
            _ => break,
        }
    }
    bytes
}

/// Whether `bytes` holds a DA1 answer: `ESC [ ? 62 ; 22 c`.
fn holds_the_fence(bytes: &[u8]) -> bool {
    bytes
        .windows(3)
        .enumerate()
        .filter(|(_, start)| *start == b"\x1b[?")
        .any(|(at, _)| {
            bytes[at + 3..]
                .iter()
                .find(|byte| !matches!(byte, b'0'..=b'9' | b';'))
                == Some(&b'c')
        })
}

/// The keys `bytes` stand for, read as crossterm reads them, so that the
/// filter sees one form of an answer. A sequence that is no key, such as
/// the DA1 answer, stands for none.
fn decode_keys(mut bytes: &[u8]) -> Vec<KeyEvent> {
    let mut keys = Vec::new();
    while !bytes.is_empty() {
        let (key, length) = first_key(bytes);
        keys.extend(key);
        bytes = &bytes[length..];
    }
    keys
}

/// The first key of `bytes`, which are not empty, and how many bytes it is.
fn first_key(bytes: &[u8]) -> (Option<KeyEvent>, usize) {
    let plain = |code| Some(KeyEvent::new(code, KeyModifiers::NONE));
    match bytes {
        [0x1B] | [0x1B, 0x1B, ..] => (plain(KeyCode::Esc), 1),
        [0x1B, b'[' | b'O', rest @ ..] => {
            let end = rest.iter().position(|byte| matches!(byte, 0x40..=0x7E));
            let length = end.map_or(rest.len(), |end| end + 1);
            let code = match &rest[..length] {
                b"A" => Some(KeyCode::Up),
                b"B" => Some(KeyCode::Down),
                b"C" => Some(KeyCode::Right),
                b"D" => Some(KeyCode::Left),
                b"H" => Some(KeyCode::Home),
                b"F" => Some(KeyCode::End),
                b"3~" => Some(KeyCode::Delete),
                b"5~" => Some(KeyCode::PageUp),
                b"6~" => Some(KeyCode::PageDown),
                b"Z" => Some(KeyCode::BackTab),
                b"P" => Some(KeyCode::F(1)),
                _ => None,
            };
            (code.and_then(plain), length + 2)
        }
        [0x1B, rest @ ..] => {
            let (key, length) = first_key(rest);
            let key = key.map(|key| KeyEvent {
                modifiers: key.modifiers | KeyModifiers::ALT,
                ..key
            });
            (key, length + 1)
        }
        [b'\r', ..] => (plain(KeyCode::Enter), 1),
        [b'\t', ..] => (plain(KeyCode::Tab), 1),
        [0x7F, ..] => (plain(KeyCode::Backspace), 1),
        [control @ 0x01..=0x1A, ..] => (
            Some(KeyEvent::new(
                KeyCode::Char(char::from(control - 1 + b'a')),
                KeyModifiers::CONTROL,
            )),
            1,
        ),
        _ => match bytes.utf8_chunks().next().map(|chunk| chunk.valid()) {
            Some(text) if !text.is_empty() => {
                let typed = text.chars().next().expect("the text is not empty");
                let modifiers = if typed.is_uppercase() {
                    KeyModifiers::SHIFT
                } else {
                    KeyModifiers::NONE
                };
                (
                    Some(KeyEvent::new(KeyCode::Char(typed), modifiers)),
                    typed.len_utf8(),
                )
            }
            _ => (None, 1),
        },
    }
}

/// Takes an answer to `QUESTION` out of the keys: crossterm reads
/// `ESC ] 11;rgb:1c1c/1c1c/1c1c BEL` as Alt+`]`, the characters one by one,
/// and Ctrl+`g`.
pub struct AnswerFilter {
    ground: Ground,
    /// The keys of what may be an answer, from its Alt+`]` on.
    held: Vec<KeyEvent>,
}

/// What an answer starts with after its `ESC ]`; a terminal with a
/// translucent background may say `rgba`.
const ANSWER_START: &str = "11;rgb";

impl AnswerFilter {
    pub fn new(ground: Ground) -> Self {
        Self {
            ground,
            held: Vec::new(),
        }
    }

    /// The keys that are the person's: `key`, unless it belongs to an
    /// answer, after the held ones when it shows that they did not. The end
    /// of an answer is a redraw, on the ground it reported.
    pub fn pass(&mut self, key: KeyEvent) -> Vec<Event> {
        let alt = |c| KeyEvent::new(KeyCode::Char(c), KeyModifiers::ALT);
        let ctrl_g = KeyEvent::new(KeyCode::Char('g'), KeyModifiers::CONTROL);
        if self.held.is_empty() && key != alt(']') {
            return vec![Event::Key(key)];
        }
        self.held.push(key);
        let text: String = self.held[1..]
            .iter()
            .filter_map(|key| key.code.as_char())
            .collect();
        // An answer ends as the question did, or in the other terminator.
        if (key == ctrl_g || key == alt('\\'))
            && let Some(ground) = parse_color(&text[..text.len() - 1])
        {
            self.held.clear();
            // A second answer, to the question of a screen left meanwhile,
            // says the same.
            let _ = self.ground.set(ground);
            return vec![Event::Resize];
        }
        let may_become_one = ANSWER_START.starts_with(&text)
            || text.strip_prefix(ANSWER_START).is_some_and(|color| {
                color
                    .chars()
                    .all(|c| c.is_ascii_hexdigit() || matches!(c, ':' | '/'))
            });
        if may_become_one {
            return Vec::new();
        }
        self.held.drain(..).map(Event::Key).collect()
    }
}

/// The color in `11;rgb:RRRR/GGGG/BBBB`, from the first two of the hex
/// digits of each channel.
fn parse_color(answer: &str) -> Option<Rgb> {
    let (_, channels) = answer.strip_prefix(ANSWER_START)?.split_once(':')?;
    let mut channels = channels
        .split('/')
        .map(|digits| u8::from_str_radix(digits.get(..2)?, 16).ok());
    Some([channels.next()??, channels.next()??, channels.next()??])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The keys `bytes` leave for the person, and the ground they report,
    /// which is there exactly when a redraw was asked for.
    fn read(bytes: &[u8]) -> (Vec<KeyEvent>, Option<Rgb>) {
        let ground = Ground::default();
        let mut filter = AnswerFilter::new(Arc::clone(&ground));
        let mut keys = Vec::new();
        let mut redraws = 0;
        for event in decode_keys(bytes)
            .into_iter()
            .flat_map(|key| filter.pass(key))
        {
            match event {
                Event::Key(key) => keys.push(key),
                _ => redraws += 1,
            }
        }
        let ground = ground.get().copied();
        assert_eq!(redraws, usize::from(ground.is_some()));
        (keys, ground)
    }

    fn typed(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    #[test]
    fn an_answer_is_read_in_both_terminators_and_leaves_no_key() {
        for answer in [
            "\x1b]11;rgb:fdfd/f6f6/e3e3\x07",
            "\x1b]11;rgb:fdfd/f6f6/e3e3\x1b\\",
            "\x1b]11;rgb:fd/f6/e3\x07",
            "\x1b]11;rgba:fdfd/f6f6/e3e3/8080\x07",
        ] {
            assert_eq!(
                read(answer.as_bytes()),
                (vec![], Some([0xFD, 0xF6, 0xE3])),
                "{answer:?}"
            );
        }
    }

    #[test]
    fn keys_typed_around_an_answer_stay_in_order() {
        let (keys, ground) = read(
            "j\x1b[B\x1bOA\x1b\x1b]11;rgb:1e1e/1e1e/1e1e\x07\x1b[?62;22c/Dé本\t\r\x7f\x03\x1b[Z\x1b[3~\x1bb"
                .as_bytes(),
        );
        assert_eq!(ground, Some([0x1E; 3]));
        assert_eq!(
            keys,
            [
                typed(KeyCode::Char('j')),
                typed(KeyCode::Down),
                typed(KeyCode::Up),
                typed(KeyCode::Esc),
                typed(KeyCode::Char('/')),
                KeyEvent::new(KeyCode::Char('D'), KeyModifiers::SHIFT),
                typed(KeyCode::Char('é')),
                typed(KeyCode::Char('本')),
                typed(KeyCode::Tab),
                typed(KeyCode::Enter),
                typed(KeyCode::Backspace),
                KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL),
                typed(KeyCode::BackTab),
                typed(KeyCode::Delete),
                KeyEvent::new(KeyCode::Char('b'), KeyModifiers::ALT),
            ]
        );
    }

    #[test]
    fn keys_that_only_begin_like_an_answer_are_given_back() {
        let (keys, ground) = read(b"\x1b]11x");
        assert_eq!(ground, None);
        assert_eq!(
            keys,
            [
                KeyEvent::new(KeyCode::Char(']'), KeyModifiers::ALT),
                typed(KeyCode::Char('1')),
                typed(KeyCode::Char('1')),
                typed(KeyCode::Char('x')),
            ]
        );
        // No color in it.
        assert_eq!(read(b"\x1b]11;rgb:zz/zz/zz\x07").1, None);
        assert_eq!(read(b"\x1b]11;rgb:\x07").1, None);
    }

    /// A terminal that knows no color question answers the fence, and nobody
    /// waits for more; one that answers neither is waited for no longer than
    /// the limit, with the keys typed meanwhile kept.
    #[test]
    fn reading_ends_at_the_fence_or_at_the_limit() {
        use std::io::Write;

        let started = Instant::now();
        let (input, mut terminal) = io::pipe().unwrap();
        terminal.write_all(b"j\x1b[?62;22c").unwrap();
        let read = read_up_to_the_fence(&input, Duration::from_secs(20));
        assert_eq!(read, b"j\x1b[?62;22c");

        let limit = Duration::from_millis(30);
        let asked = Instant::now();
        terminal.write_all(b"j").unwrap();
        assert_eq!(read_up_to_the_fence(&input, limit), b"j");
        assert!(asked.elapsed() >= limit);
        assert!(started.elapsed() < Duration::from_secs(20));
    }

    #[test]
    fn the_fence_is_the_device_attributes_answer_and_nothing_shorter() {
        assert!(holds_the_fence(b"\x1b]11;rgb:1/2/3\x07\x1b[?62;22c"));
        assert!(holds_the_fence(b"j\x1b[?1;2cj"));
        assert!(!holds_the_fence(b"\x1b[?62;2"));
        assert!(!holds_the_fence(b"\x1b[?2026;2$y"));
        assert!(!holds_the_fence(b"\x1b[Ac"));
    }
}
