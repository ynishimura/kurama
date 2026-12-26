//! Text editing at UTF-8 boundaries and a display-width-aware cursor window, of
//! one line or of the lines a paste brought.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::text::{Line, Span};
use unicode_width::UnicodeWidthStr;
use zeroize::Zeroize;

use crate::domain::functions::terminal_text::safe_text;
use crate::shell::tui::theme;

pub const CURSOR: &str = "▏";
/// Stands for one character of a secret.
const DOT: &str = "•";

/// What is typed may be a secret, so no memory it was in is given back with
/// it: not when this is dropped, and not when the text outgrows its place.
#[derive(Debug, Clone, Default, PartialEq, Eq, zeroize::ZeroizeOnDrop)]
pub struct LineInput {
    text: String,
    cursor: usize,
    /// The text that the last [`LineInput::replace`] took away, which Ctrl-Z
    /// puts back.
    replaced: Option<String>,
    /// See [`LineInput::is_edited`].
    is_edited: bool,
}

impl From<String> for LineInput {
    fn from(text: String) -> Self {
        Self {
            cursor: text.len(),
            text,
            replaced: None,
            is_edited: false,
        }
    }
}

impl From<&str> for LineInput {
    fn from(text: &str) -> Self {
        text.to_owned().into()
    }
}

impl LineInput {
    /// Set text and its cursor from a completion produced at a UTF-8 boundary.
    pub fn with_cursor(text: String, cursor: usize) -> Self {
        let mut input = Self::default();
        input.set(text, cursor);
        input
    }

    /// Edit the text into `text`; what a paste replaced can still come back.
    pub fn set(&mut self, text: String, cursor: usize) {
        assert!(text.is_char_boundary(cursor));
        (self.text, self.cursor) = (text, cursor);
    }

    /// Put `text` in the place of this one, which Ctrl-Z brings back.
    pub fn replace(&mut self, text: String, cursor: usize) {
        let before = std::mem::take(&mut self.text);
        if !before.is_empty() && before != text {
            self.replaced = Some(before);
        }
        self.set(text, cursor);
        self.is_edited = false;
    }

    /// Put a paste at the cursor, which Ctrl-Z takes out again.
    pub fn insert_paste(&mut self, text: &str) {
        let (before, after) = self.text.split_at(self.cursor);
        let cursor = self.cursor + text.len();
        self.replace(format!("{before}{text}{after}"), cursor);
        self.is_edited = true;
    }

    /// Whether a person is in the middle of a change to the text: they typed in
    /// it since it was replaced or [settled](LineInput::settle).
    pub fn is_edited(&self) -> bool {
        self.is_edited && !self.is_empty()
    }

    /// The text is a whole now: it was run, or asked about.
    pub fn settle(&mut self) {
        self.is_edited = false;
    }

    pub fn has_replaced(&self) -> bool {
        self.replaced.is_some()
    }

    pub fn as_str(&self) -> &str {
        &self.text
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    pub fn cursor(&self) -> usize {
        self.cursor
    }

    pub fn clear(&mut self) {
        self.text.zeroize();
        self.cursor = 0;
    }

    /// The same line with a dot for each character, to draw a secret as.
    pub fn as_dots(&self) -> Self {
        let dots = |text: &str| DOT.repeat(text.chars().count());
        Self::with_cursor(dots(&self.text), dots(&self.text[..self.cursor]).len())
    }

    fn insert(&mut self, ch: char) {
        if self.text.len() + ch.len_utf8() > self.text.capacity() {
            let mut roomier = String::with_capacity(64.max(self.text.len() * 2));
            roomier.push_str(&self.text);
            std::mem::replace(&mut self.text, roomier).zeroize();
        }
        self.text.insert(self.cursor, ch);
        self.cursor += ch.len_utf8();
    }

    /// Apply an editing key; return whether the text changed. Cursor movement
    /// does not reset a search's selection or a form's validation message.
    pub fn handle_key(&mut self, key: KeyEvent) -> bool {
        let old_len = self.text.len();
        match (key.code, key.modifiers) {
            (KeyCode::Char('z'), KeyModifiers::CONTROL) => {
                // The one that was there comes back with the next Ctrl-Z.
                if let Some(replaced) = &mut self.replaced {
                    std::mem::swap(replaced, &mut self.text);
                    self.cursor = self.text.len();
                    self.settle();
                    return true;
                }
            }
            (KeyCode::Char('a'), KeyModifiers::CONTROL) => self.cursor = 0,
            (KeyCode::Char('e'), KeyModifiers::CONTROL) => self.cursor = self.text.len(),
            (KeyCode::Char('u'), KeyModifiers::CONTROL) => self.delete_before(0),
            (KeyCode::Char('w'), KeyModifiers::CONTROL) => {
                let trimmed = self.text[..self.cursor].trim_end_matches(char::is_whitespace);
                let start = trimmed.rfind(char::is_whitespace).map_or(0, |index| {
                    index + trimmed[index..].chars().next().unwrap().len_utf8()
                });
                self.delete_before(start);
            }
            (code, _) if typed(key) => match code {
                // Only a paste has a control character in it.
                KeyCode::Char(ch) => self.insert(ch),
                KeyCode::Backspace => self.delete_before(self.previous()),
                KeyCode::Delete => {
                    self.text.drain(self.cursor..self.next());
                }
                KeyCode::Left => self.cursor = self.previous(),
                KeyCode::Right => self.cursor = self.next(),
                KeyCode::Up | KeyCode::Down => self.move_line(code == KeyCode::Up),
                KeyCode::Home => self.cursor = 0,
                KeyCode::End => self.cursor = self.text.len(),
                _ => {}
            },
            _ => {}
        }
        let is_changed = self.text.len() != old_len;
        self.is_edited |= is_changed;
        is_changed
    }

    fn previous(&self) -> usize {
        self.text[..self.cursor]
            .char_indices()
            .next_back()
            .map_or(0, |(index, _)| index)
    }

    fn next(&self) -> usize {
        self.cursor
            + self.text[self.cursor..]
                .chars()
                .next()
                .map_or(0, char::len_utf8)
    }

    /// To the line above or below, where there is one, as far into it.
    fn move_line(&mut self, up: bool) {
        let start = self.text[..self.cursor].rfind('\n').map_or(0, |at| at + 1);
        let to = match up {
            true if start == 0 => return,
            true => self.text[..start - 1].rfind('\n').map_or(0, |at| at + 1),
            false => match self.text[self.cursor..].find('\n') {
                Some(at) => self.cursor + at + 1,
                None => return,
            },
        };
        let column = self.text[start..self.cursor].chars().count();
        let line = self.text[to..].split('\n').next().unwrap_or_default();
        self.cursor = to + line.chars().take(column).map(char::len_utf8).sum::<usize>();
    }

    fn delete_before(&mut self, start: usize) {
        self.text.drain(start..self.cursor);
        self.cursor = start;
    }

    /// Visible text on each side of the cursor, including ellipses when clipped,
    /// with a line end written out. `width` includes the cursor's one column.
    pub fn visible_parts(&self, width: usize) -> (String, String) {
        let (before, after) = self.as_str().split_at(self.cursor());
        let (before, after) = (safe_text(before), safe_text(after));
        let available = width.saturating_sub(1);
        if before.width() + after.width() <= available {
            return (before, after);
        }
        let right = super::fit(&after, available / 2);
        let left = clip_start(&before, available.saturating_sub(right.width()));
        let right = super::fit(&after, available.saturating_sub(left.width()));
        (left, right)
    }

    /// The title of a list this narrows, in a panel of `width`: `found`, such as
    /// `Tables 2/9  /`, then the text, with a cursor while it is typed.
    pub fn title(&self, found: &str, typing: bool, width: usize) -> String {
        let width = width.saturating_sub(4);
        let available = width.saturating_sub(found.width());
        let text = if typing {
            let (before, after) = self.visible_parts(available);
            format!("{before}_{after}")
        } else {
            safe_text(&self.text)
        };
        super::fit(&format!("{found}{text}"), width)
    }

    /// A text of several lines in `height` of them: its first ones, or the ones
    /// up to the cursor, and how many there are above and below where three fit.
    /// The cursor is drawn while the text is typed.
    pub fn lines(&self, width: usize, height: usize, typing: bool) -> Vec<Line<'static>> {
        let before = &self.text[..self.cursor];
        let row = before.matches('\n').count();
        let column = before.rsplit('\n').next().map_or(0, str::len);
        let count = self.text.split('\n').count();
        let marks = usize::from(count > height && height > 2);
        let (first, end) = if row < height - marks {
            (0, count.min(height - marks))
        } else if row + 1 == count {
            (count + marks - height, count)
        } else {
            (row + 1 + 2 * marks - height, row + 1)
        };
        let mark = |arrow: &str, count: usize, place: &str| {
            let lines = if count == 1 { "line" } else { "lines" };
            let text = format!("{arrow} {count} {lines} {place}");
            (count > 0 && marks > 0).then(|| Line::styled(super::fit(&text, width), theme::hint()))
        };
        let lines = self.text.split('\n').enumerate().take(end).skip(first);
        let lines = lines.map(|(index, line)| {
            if index == row && typing {
                Self::with_cursor(line.into(), column).line(width)
            } else {
                Line::from(super::fit(&safe_text(line.trim_end()), width))
            }
        });
        mark("↑", first, "above")
            .into_iter()
            .chain(lines)
            .chain(mark("↓", count - end, "below"))
            .collect()
    }

    pub fn line(&self, width: usize) -> Line<'static> {
        if width == 0 {
            return Line::default();
        }
        let (before, after) = self.visible_parts(width);
        Line::from(vec![
            Span::raw(before),
            Span::styled(CURSOR, theme::cursor()),
            Span::raw(after),
        ])
    }
}

/// Plain or shifted text, shared by all unrestricted one-line inputs.
pub fn typed(key: KeyEvent) -> bool {
    key.modifiers.is_empty() || key.modifiers == KeyModifiers::SHIFT
}

fn clip_start(text: &str, width: usize) -> String {
    if text.width() <= width {
        return text.into();
    }
    if width == 0 {
        return String::new();
    }
    let mut start = text.len();
    for (index, _) in text.char_indices().rev() {
        if text[index..].width() >= width {
            break;
        }
        start = index;
    }
    format!("…{}", &text[start..])
}
#[cfg(test)]
mod tests {
    use super::*;

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    fn control(ch: char) -> KeyEvent {
        KeyEvent::new(KeyCode::Char(ch), KeyModifiers::CONTROL)
    }

    fn check(input: &LineInput, text: &str, cursor: usize) {
        assert_eq!(input.as_str(), text);
        assert_eq!(input.cursor(), cursor);
        assert!(text.is_char_boundary(cursor));
    }

    #[test]
    fn line_input_edits_unicode_at_character_boundaries() {
        let mut input = LineInput::default();
        for ch in "a界\u{1f600}e\u{301}".chars() {
            assert!(input.handle_key(key(KeyCode::Char(ch))));
            assert!(input.as_str().is_char_boundary(input.cursor()));
        }
        check(&input, "a界\u{1f600}e\u{301}", 11);
        assert!(!input.handle_key(key(KeyCode::Left)));
        check(&input, "a界\u{1f600}e\u{301}", 9);
        assert!(input.handle_key(key(KeyCode::Backspace)));
        check(&input, "a界\u{1f600}\u{301}", 8);
        assert!(input.handle_key(key(KeyCode::Delete)));
        check(&input, "a界\u{1f600}", 8);
        input.handle_key(key(KeyCode::Left));
        input.handle_key(key(KeyCode::Delete));
        check(&input, "a界", 4);
        input.handle_key(key(KeyCode::Left));
        input.handle_key(key(KeyCode::Char('語')));
        check(&input, "a語界", 4);
        input.handle_key(key(KeyCode::Home));
        input.handle_key(key(KeyCode::Delete));
        check(&input, "語界", 0);
        input.handle_key(key(KeyCode::End));
        input.handle_key(key(KeyCode::Backspace));
        check(&input, "語", 3);
        input.handle_key(control('u'));
        check(&input, "", 0);
        assert!(!input.handle_key(key(KeyCode::Backspace)));
        assert!(!input.handle_key(key(KeyCode::Delete)));
    }

    #[test]
    fn line_input_moves_and_kills_only_before_the_cursor() {
        let mut input = LineInput::from("one 二三  tail");
        for _ in 0..4 {
            input.handle_key(key(KeyCode::Left));
        }
        assert!(input.handle_key(control('w')));
        check(&input, "one tail", 4);
        assert!(input.handle_key(control('u')));
        check(&input, "tail", 0);
        input.handle_key(control('e'));
        check(&input, "tail", 4);
        input.handle_key(key(KeyCode::Right));
        check(&input, "tail", 4);
        input.handle_key(control('a'));
        input.handle_key(key(KeyCode::Left));
        check(&input, "tail", 0);
        input.handle_key(key(KeyCode::Right));
        check(&input, "tail", 1);
        input.handle_key(key(KeyCode::Char('X')));
        check(&input, "tXail", 2);
        input.clear();
        check(&input, "", 0);
    }

    #[test]
    fn line_input_accepts_shift_but_not_shortcuts() {
        let mut input = LineInput::default();
        assert!(input.handle_key(KeyEvent::new(KeyCode::Char('A'), KeyModifiers::SHIFT)));
        for event in [
            control('c'),
            KeyEvent::new(KeyCode::Char('x'), KeyModifiers::ALT),
            key(KeyCode::Enter),
            key(KeyCode::Tab),
        ] {
            assert!(!input.handle_key(event));
        }
        check(&input, "A", 1);
    }

    #[test]
    fn line_input_brings_back_what_was_replaced() {
        let mut input = LineInput::from("SELECT 1");
        assert!(!input.handle_key(control('z')) && !input.has_replaced());
        input.replace("SELECT 2\nFROM b".into(), 15);
        check(&input, "SELECT 2\nFROM b", 15);
        input.handle_key(key(KeyCode::Char('x')));
        // Both ways, and with what was typed since.
        assert!(input.has_replaced() && input.handle_key(control('z')));
        check(&input, "SELECT 1", 8);
        assert!(input.handle_key(control('z')));
        check(&input, "SELECT 2\nFROM bx", 16);
        // Neither the same text nor an empty one takes the place of it.
        input.replace("SELECT 2\nFROM bx".into(), 16);
        input.handle_key(control('u'));
        input.replace("SELECT 3".into(), 0);
        input.set("SELECT 30".into(), 7);
        assert!(input.handle_key(control('z')));
        check(&input, "SELECT 1", 8);
    }

    #[test]
    fn line_input_says_how_many_lines_are_not_shown() {
        let text = [
            "one",
            "two",
            "三つ目",
            "4",
            "five",
            "six",
            "seven",
            "eight",
            "nine",
        ];
        let mut input = LineInput::with_cursor(text.join("\n"), 0);
        let drawn = |input: &LineInput| -> Vec<String> {
            let lines = input.lines(20, 5, true);
            lines.iter().map(Line::to_string).collect()
        };
        let first = format!("{CURSOR}one");
        assert_eq!(
            drawn(&input),
            [&first, "two", "三つ目", "4", "↓ 5 lines below"]
        );
        input.handle_key(key(KeyCode::Right));
        input.handle_key(key(KeyCode::Right));
        for _ in 0..4 {
            assert!(!input.handle_key(key(KeyCode::Down)), "it edits nothing");
        }
        // On the way the column stops at the end of the shortest line.
        let fifth = format!("f{CURSOR}ive");
        assert_eq!(
            drawn(&input),
            ["↑ 2 lines above", "三つ目", "4", &fifth, "↓ 4 lines below"]
        );
        input.handle_key(key(KeyCode::Up));
        input.handle_key(key(KeyCode::Up));
        assert_eq!(&input.as_str()[input.cursor()..][.."つ".len()], "つ");
        input.handle_key(key(KeyCode::End));
        let last = format!("nine{CURSOR}");
        assert_eq!(
            drawn(&input),
            ["↑ 5 lines above", "six", "seven", "eight", &last]
        );
        // There is no line to go to, and one that is left out is named so.
        let at = input.cursor();
        input.handle_key(key(KeyCode::Down));
        assert_eq!(input.cursor(), at);
        let six = LineInput::with_cursor("1\n2\n3\n4\n5\n6".into(), 0);
        assert_eq!(six.lines(20, 5, false)[4].to_string(), "↓ 2 lines below");
    }

    #[test]
    fn line_input_shows_the_lines_around_the_cursor() {
        let mut input = LineInput::from("one\n\ttwo\nthree");
        let drawn = |input: &LineInput, height, typing| -> Vec<String> {
            let lines = input.lines(9, height, typing);
            lines.iter().map(Line::to_string).collect()
        };
        assert_eq!(drawn(&input, 9, false), ["one", "\\ttwo", "three"]);
        let last = format!("three{CURSOR}");
        assert_eq!(drawn(&input, 2, true), ["\\ttwo", &last]);
        input.handle_key(key(KeyCode::Home));
        assert_eq!(drawn(&input, 2, true), [&format!("{CURSOR}one"), "\\ttwo"]);
    }

    /// What a paste brought along is seen, and the text has it as it was.
    #[test]
    fn line_input_writes_out_a_pasted_line_end() {
        let mut input = LineInput::default();
        for ch in "a\n\u{1b}b".chars() {
            assert!(input.handle_key(key(KeyCode::Char(ch))));
        }
        check(&input, "a\n\u{1b}b", 4);
        assert_eq!(input.line(20).to_string(), format!("a\\n\\u001bb{CURSOR}"));
        assert_eq!(input.line(4).to_string(), format!("…bb{CURSOR}"));
    }

    #[test]
    fn line_input_clips_emoji_sequences_by_their_combined_display_width() {
        let mut input = LineInput::from("#\u{fe0f}zz");
        input.handle_key(key(KeyCode::Home));
        let (before, after) = input.visible_parts(3);
        assert!(
            before.width() + 1 + after.width() <= 3,
            "{before:?}|{after:?}"
        );
        assert_eq!(input.line(3).width(), 3);
    }

    #[test]
    fn line_input_shows_text_on_both_sides_of_a_clipped_middle_cursor() {
        let mut input = LineInput::from("abcdefghijk");
        input.handle_key(key(KeyCode::Home));
        for _ in 0..5 {
            input.handle_key(key(KeyCode::Right));
        }
        assert_eq!(input.visible_parts(7), ("…de".into(), "fg…".into()));
    }

    #[test]
    fn line_input_keeps_the_cursor_visible_at_start_middle_and_end() {
        let mut input = LineInput::from("先頭ab\u{1f600}e\u{301}末尾");
        for code in [
            KeyCode::Home,
            KeyCode::Right,
            KeyCode::Right,
            KeyCode::Right,
            KeyCode::End,
        ] {
            input.handle_key(key(code));
            for width in 1..=20 {
                let (before, after) = input.visible_parts(width);
                assert!(before.width() < width, "{before:?} at {width}");
                assert!(
                    before.width() + 1 + after.width() <= width,
                    "{before:?}|{after:?} at {width}"
                );
                let rendered = input.line(width).to_string();
                assert_eq!(rendered.matches(CURSOR).count(), 1);
                assert_eq!(rendered, format!("{before}{CURSOR}{after}"));
            }
        }
        assert_eq!(input.line(0).to_string(), "");
        input = "abcdef".into();
        assert_eq!(input.visible_parts(4), ("…ef".into(), "".into()));
        input.handle_key(key(KeyCode::Home));
        assert_eq!(input.visible_parts(4), ("".into(), "ab…".into()));
        input.handle_key(key(KeyCode::Right));
        assert_eq!(input.visible_parts(10), ("a".into(), "bcdef".into()));
    }
}
