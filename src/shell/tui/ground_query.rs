//! Asks the terminal for its background color, and reads the answer, which
//! comes through stdin, where the keys do.
//!
//! The question is OSC 11, followed by a primary device attributes request
//! (DA1): a terminal that does not know the first answers the second at
//! once, and its answer says that nothing more is to come. Until then stdin
//! is read here, as bytes: they may be cut anywhere, and the event reader
//! would take a piece of an answer for keys. Keys typed meanwhile become the
//! events it would make of them; the mouse waits.

use std::io;
use std::os::fd::AsFd;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use rustix::event::{PollFd, PollFlags, Timespec, poll};

use super::event::Event;
use super::key_sequence::sequence_key;
use super::theme::Rgb;

/// The question and its fence, for the caller to write to the terminal.
pub const QUESTION: &str = "\x1b]11;?\x07\x1b[c";

/// The first frame waits this long after the question for its answer.
const FIRST_FRAME_WAIT: Duration = Duration::from_millis(100);
/// A terminal that has not answered by then will not. Only one that does not
/// know DA1 comes to it; its mouse waits for that.
const LONGEST_DEBT: Duration = Duration::from_secs(2);
/// An `ESC` that nothing follows for this long is the key, not the first
/// byte of an answer that a slow link cut.
const ESC_WAIT: Duration = Duration::from_millis(100);

/// The background the terminal reported, once it has.
pub type Ground = Arc<OnceLock<Rgb>>;

/// What was typed while the first frame waited, and what is still to come.
#[derive(Default)]
pub struct EarlyInput {
    pub events: Vec<Event>,
    /// Reads stdin in place of the event reader until it is over.
    pub pending: Option<PendingAnswer>,
}

impl EarlyInput {
    /// Read the answer to `QUESTION` into `ground`.
    pub fn read(ground: Ground) -> Self {
        let mut pending = PendingAnswer::new(ground);
        let events = pending.read_until_over(io::stdin(), FIRST_FRAME_WAIT);
        Self {
            events,
            pending: Some(pending),
        }
    }
}

/// The answers the terminal owes since `QUESTION`.
pub struct PendingAnswer {
    ground: Ground,
    asked: Instant,
    /// Bytes that are the start of an answer or of a key.
    held: Vec<u8>,
    /// When the last of them arrived.
    arrived: Instant,
    over: bool,
}

impl PendingAnswer {
    fn new(ground: Ground) -> Self {
        Self {
            ground,
            asked: Instant::now(),
            held: Vec::new(),
            arrived: Instant::now(),
            over: false,
        }
    }

    /// Whether the terminal owes nothing more.
    pub fn is_over(&self) -> bool {
        self.over
    }

    /// The events of what arrives next, within `limit`. An answer is a
    /// redraw, on the ground it reported. Stdin is read below
    /// `std::io::Stdin`, whose buffer would keep bytes from the event reader.
    pub fn read(&mut self, input: impl AsFd, limit: Duration) -> Vec<Event> {
        let timeout = Timespec::try_from(limit).expect("the limit is short");
        let mut streams = [PollFd::new(&input, PollFlags::IN)];
        if poll(&mut streams, Some(&timeout)) == Ok(1) {
            let mut chunk = [0; 256];
            match rustix::io::read(&input, &mut chunk) {
                Ok(length) if length > 0 => {
                    self.held.extend_from_slice(&chunk[..length]);
                    self.arrived = Instant::now();
                }
                // The terminal is gone.
                _ => self.over = true,
            }
        }
        let mut events = Vec::new();
        while let Some((read, length)) = first_input(&self.held) {
            self.held.drain(..length);
            match read {
                Input::Key(key) => events.push(Event::Key(key)),
                Input::Ground(ground) => {
                    // A second answer, to the question of a screen left
                    // meanwhile, says the same.
                    let _ = self.ground.set(ground);
                    events.push(Event::Resize);
                }
                Input::Fence => self.over = true,
                Input::Nothing => {}
            }
        }
        self.over |= self.asked.elapsed() >= LONGEST_DEBT;
        if self.held == [ESC] && (self.over || self.arrived.elapsed() >= ESC_WAIT) {
            self.held.clear();
            events.push(Event::Key(KeyCode::Esc.into()));
        }
        events
    }

    /// The events of what arrives until the last answer, or until `limit`
    /// after the question.
    fn read_until_over(&mut self, input: impl AsFd, limit: Duration) -> Vec<Event> {
        let mut events = Vec::new();
        while !self.over
            && let Some(left) = limit.checked_sub(self.asked.elapsed())
        {
            events.extend(self.read(&input, left));
        }
        events
    }
}

const ESC: u8 = 0x1B;
const BEL: u8 = 0x07;

/// What an answer starts with after its `ESC ]`; a terminal with a
/// translucent background may say `rgba`.
const COLOR_START: &[u8] = b"11;rgb";

enum Input {
    Key(KeyEvent),
    Ground(Rgb),
    /// The answer to the DA1 request: `ESC [ ? 62 ; 22 c`.
    Fence,
    /// A sequence that is neither a key nor an answer.
    Nothing,
}

/// What `bytes` begin with, read as the event reader reads it, and how many
/// bytes that is; `None` while the rest of it may be on its way.
fn first_input(bytes: &[u8]) -> Option<(Input, usize)> {
    let plain = |code: KeyCode| Input::Key(code.into());
    match bytes {
        [] | [ESC] => None,
        [ESC, ESC, ..] => Some((plain(KeyCode::Esc), 1)),
        [ESC, b']', rest @ ..] => {
            let length = rest.iter().position(u8::is_ascii_control);
            let (text, end) = rest.split_at(length.unwrap_or(rest.len()));
            let is_color = COLOR_START.starts_with(text)
                || text.strip_prefix(COLOR_START).is_some_and(|color| {
                    let mut color = color.iter();
                    color.all(|byte| byte.is_ascii_hexdigit() || b":/".contains(byte))
                });
            let color = || parse_color(text).map_or(Input::Nothing, Input::Ground);
            match end {
                [] | [ESC] if is_color => None,
                // An answer ends as the question did, or in `ESC \`.
                [BEL, ..] if is_color => Some((color(), text.len() + 3)),
                [ESC, b'\\', ..] if is_color => Some((color(), text.len() + 4)),
                _ => {
                    let key = KeyEvent::new(KeyCode::Char(']'), KeyModifiers::ALT);
                    Some((Input::Key(key), 2))
                }
            }
        }
        [ESC, b'[' | b'O', rest @ ..] => {
            // It ends in its first byte that is no parameter, or where
            // another begins. The Linux console puts a second `[` in front.
            let is_parameter =
                |(at, byte): (usize, &u8)| matches!(byte, b' '..=b'?') || (at, *byte) == (0, b'[');
            let end = rest
                .iter()
                .enumerate()
                .position(|byte| !is_parameter(byte))?;
            let read = match (&rest[..end], rest[end]) {
                (_, ESC) => return Some((Input::Nothing, end + 2)),
                ([b'?', ..], b'c') => Input::Fence,
                (parameters, last) => {
                    sequence_key(parameters, last).map_or(Input::Nothing, Input::Key)
                }
            };
            Some((read, end + 3))
        }
        [ESC, rest @ ..] => {
            let (mut read, length) = first_input(rest)?;
            if let Input::Key(key) = &mut read {
                key.modifiers |= KeyModifiers::ALT;
            }
            Some((read, length + 1))
        }
        [b'\r', ..] => Some((plain(KeyCode::Enter), 1)),
        [b'\t', ..] => Some((plain(KeyCode::Tab), 1)),
        [0x7F, ..] => Some((plain(KeyCode::Backspace), 1)),
        [control @ ..0x20, ..] => {
            let typed = match control {
                0 => b' ',
                0x01..=0x1A => control - 1 + b'a',
                _ => control - 0x1C + b'4',
            };
            let key = KeyEvent::new(KeyCode::Char(typed.into()), KeyModifiers::CONTROL);
            Some((Input::Key(key), 1))
        }
        _ => {
            let text = bytes.utf8_chunks().next()?.valid();
            let Some(typed) = text.chars().next() else {
                // No character is longer than four bytes.
                return (bytes.len() >= 4).then_some((Input::Nothing, 1));
            };
            let modifiers = if typed.is_uppercase() {
                KeyModifiers::SHIFT
            } else {
                KeyModifiers::NONE
            };
            let key = KeyEvent::new(KeyCode::Char(typed), modifiers);
            Some((Input::Key(key), typed.len_utf8()))
        }
    }
}

/// The color in `11;rgb:RRRR/GGGG/BBBB`, from the first two of the hex
/// digits of each channel.
fn parse_color(answer: &[u8]) -> Option<Rgb> {
    let (_, channels) = std::str::from_utf8(answer).ok()?.split_once(':')?;
    let mut channels = channels
        .split('/')
        .map(|digits| u8::from_str_radix(digits.get(..2)?, 16).ok());
    Some([channels.next()??, channels.next()??, channels.next()??])
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    /// What `pieces`, arriving one after another, leave for the person, the
    /// ground they report, and whether they end what the terminal owes.
    fn read(pieces: &[&[u8]]) -> (Vec<KeyEvent>, Option<Rgb>, bool) {
        let (input, mut terminal) = io::pipe().unwrap();
        let ground = Ground::default();
        let mut pending = PendingAnswer::new(Arc::clone(&ground));
        let mut keys = Vec::new();
        let mut redraws = 0;
        for piece in pieces {
            terminal.write_all(piece).unwrap();
            for event in pending.read(&input, Duration::from_secs(20)) {
                match event {
                    Event::Key(key) => keys.push(key),
                    _ => redraws += 1,
                }
            }
        }
        let ground = ground.get().copied();
        assert_eq!(redraws, usize::from(ground.is_some()));
        (keys, ground, pending.is_over())
    }

    fn typed(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    fn alt(c: char) -> KeyEvent {
        KeyEvent::new(KeyCode::Char(c), KeyModifiers::ALT)
    }

    const LIGHT: Rgb = [0xFD, 0xF6, 0xE3];

    #[test]
    fn an_answer_is_read_in_every_form_and_leaves_no_key() {
        for answer in [
            "\x1b]11;rgb:fdfd/f6f6/e3e3\x07",
            "\x1b]11;rgb:fdfd/f6f6/e3e3\x1b\\",
            "\x1b]11;rgb:fd/f6/e3\x07",
            "\x1b]11;rgba:fdfd/f6f6/e3e3/8080\x07",
        ] {
            let read = read(&[answer.as_bytes(), b"\x1b[?62;22c"]);
            assert_eq!(read, (vec![], Some(LIGHT), true), "{answer:?}");
        }
        // A terminal that knows no color question.
        assert_eq!(read(&[b"\x1b[?62;22c"]), (vec![], None, true));
    }

    /// A slow link may cut the answers anywhere, and the keys around them.
    #[test]
    fn an_answer_in_two_pieces_is_read_wherever_it_is_cut() {
        let bytes = "j\x1b\x1b]11;rgb:fdfd/f6f6/e3e3\x1b\\\x1b[B\x1b[?62;22c".as_bytes();
        let keys = [KeyCode::Char('j'), KeyCode::Esc, KeyCode::Down].map(typed);
        for cut in 1..bytes.len() {
            let (first, second) = bytes.split_at(cut);
            assert_eq!(
                read(&[first, second]),
                (keys.to_vec(), Some(LIGHT), true),
                "cut at {cut}"
            );
        }
    }

    #[test]
    fn keys_typed_around_an_answer_stay_in_order() {
        let (keys, ground, over) = read(&[
            "j\x1b[B\x1bOA\x1b\x1b]11;rgb:1e1e/1e1e/1e1e\x07\x1b[?62;22c/Dé本\t\r\x7f\x03\x1b[Z\x1b[3~\x1bb"
                .as_bytes(),
        ]);
        assert_eq!((ground, over), (Some([0x1E; 3]), true));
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
                KeyEvent::new(KeyCode::BackTab, KeyModifiers::SHIFT),
                typed(KeyCode::Delete),
                alt('b'),
            ]
        );
    }

    /// Every sequence of a key that a screen uses, in each form terminals
    /// send it, and the modifiers.
    #[test]
    fn a_key_sent_as_a_sequence_is_read_as_the_event_reader_reads_it() {
        use KeyCode::{BackTab, Delete, Down, End, F, Home, Insert, Left, PageDown, PageUp};
        use KeyCode::{Right, Up};
        for (sequences, code) in [
            (["\x1b[A", "\x1bOA"].as_slice(), Up),
            (&["\x1b[B", "\x1bOB"], Down),
            (&["\x1b[C", "\x1bOC"], Right),
            (&["\x1b[D", "\x1bOD"], Left),
            (&["\x1b[H", "\x1bOH", "\x1b[1~", "\x1b[7~"], Home),
            (&["\x1b[F", "\x1bOF", "\x1b[4~", "\x1b[8~"], End),
            (&["\x1b[2~"], Insert),
            (&["\x1b[3~"], Delete),
            (&["\x1b[5~"], PageUp),
            (&["\x1b[6~"], PageDown),
            (&["\x1bOP", "\x1b[P", "\x1b[11~", "\x1b[[A"], F(1)),
            (&["\x1bOS", "\x1b[S", "\x1b[14~", "\x1b[[D"], F(4)),
            (&["\x1b[15~", "\x1b[[E"], F(5)),
            (&["\x1b[17~"], F(6)),
            (&["\x1b[21~"], F(10)),
            (&["\x1b[24~"], F(12)),
        ] {
            for sequence in sequences {
                let key = (vec![typed(code)], None, false);
                assert_eq!(read(&[sequence.as_bytes()]), key, "{sequence:?}");
            }
        }
        for (sequence, code, modifiers) in [
            ("\x1b[Z", BackTab, KeyModifiers::SHIFT),
            ("\x1b[1;2A", Up, KeyModifiers::SHIFT),
            ("\x1b[1;3B", Down, KeyModifiers::ALT),
            ("\x1b[1;5C", Right, KeyModifiers::CONTROL),
            (
                "\x1b[1;6H",
                Home,
                KeyModifiers::CONTROL | KeyModifiers::SHIFT,
            ),
            ("\x1b[3;5~", Delete, KeyModifiers::CONTROL),
            ("\0", KeyCode::Char(' '), KeyModifiers::CONTROL),
            ("\x1f", KeyCode::Char('7'), KeyModifiers::CONTROL),
        ] {
            let key = (vec![KeyEvent::new(code, modifiers)], None, false);
            assert_eq!(read(&[sequence.as_bytes()]), key, "{sequence:?}");
        }
    }

    /// Alt+`]` starts like an answer; what cannot go on like one shows that
    /// it is a key, whatever that is.
    #[test]
    fn a_key_that_only_begins_like_an_answer_waits_for_no_letter() {
        for (bytes, next) in [
            (b"\x1b]\r".as_slice(), vec![KeyCode::Enter]),
            (b"\x1b]\t", vec![KeyCode::Tab]),
            (b"\x1b]\x1b[A", vec![KeyCode::Up]),
            (b"\x1b]\x1b\x1b[A", vec![KeyCode::Esc, KeyCode::Up]),
            (b"\x1b]1\r", vec![KeyCode::Char('1'), KeyCode::Enter]),
            (b"\x1b]x", vec![KeyCode::Char('x')]),
        ] {
            let mut keys = vec![alt(']')];
            keys.extend(next.into_iter().map(typed));
            assert_eq!(read(&[bytes]), (keys, None, false), "{bytes:?}");
        }
    }

    /// Esc may be the start of an answer until none is to come, or until
    /// the rest of one would have followed; the key after it is not Alt's.
    #[test]
    fn a_held_esc_is_a_key_once_no_answer_goes_on() {
        let esc = vec![typed(KeyCode::Esc)];
        assert_eq!(read(&[b"\x1b"]), (vec![], None, false));
        assert_eq!(read(&[b"\x1b[?62;22c\x1b"]), (esc, None, true));

        let (input, mut terminal) = io::pipe().unwrap();
        let mut pending = PendingAnswer::new(Ground::default());
        terminal.write_all(b"\x1b").unwrap();
        assert!(pending.read(&input, Duration::from_secs(20)).is_empty());
        std::thread::sleep(ESC_WAIT);
        let mut events = pending.read(&input, Duration::ZERO);
        terminal.write_all(b"q").unwrap();
        events.extend(pending.read(&input, Duration::from_secs(20)));
        assert!(!pending.is_over());
        let q = typed(KeyCode::Char('q'));
        assert!(
            matches!(events[..], [Event::Key(first), Event::Key(second)]
                if first == typed(KeyCode::Esc) && second == q),
            "{events:?}"
        );
    }

    /// A terminal that knows no color question answers the fence, and nobody
    /// waits for more; one that answers neither is waited for no longer than
    /// the limit, with the keys typed meanwhile kept.
    #[test]
    fn reading_ends_at_the_last_answer_or_at_the_limit() {
        let started = Instant::now();
        let (input, mut terminal) = io::pipe().unwrap();
        terminal.write_all(b"j\x1b[?62;22c").unwrap();
        let mut pending = PendingAnswer::new(Ground::default());
        let events = pending.read_until_over(&input, Duration::from_secs(20));
        assert_eq!(events.len(), 1);
        assert!(started.elapsed() < Duration::from_secs(20));

        let limit = Duration::from_millis(30);
        terminal.write_all(b"j").unwrap();
        let mut pending = PendingAnswer::new(Ground::default());
        let asked = pending.asked;
        assert_eq!(pending.read_until_over(&input, limit).len(), 1);
        assert!(asked.elapsed() >= limit && !pending.is_over());
        assert!(pending.read_until_over(&input, limit).is_empty());
        assert!(started.elapsed() < Duration::from_secs(20));
    }
}
