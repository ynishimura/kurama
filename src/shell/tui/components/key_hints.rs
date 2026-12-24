//! One row of `key action` pairs. Hints are given in priority order and the
//! row shows as many as fit, so a narrow terminal drops the last ones instead
//! of wrapping the footer onto a second line. `help` stays: it lists the rest.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Paragraph, Widget};
use unicode_width::UnicodeWidthStr;

use crate::shell::tui::theme;

/// Columns between two hints.
const GAP: &str = "  ";

pub struct KeyHints<'a> {
    hints: &'a [(&'a str, &'a str)],
}

impl<'a> KeyHints<'a> {
    pub fn new(hints: &'a [(&'a str, &'a str)]) -> Self {
        Self { hints }
    }

    /// The hints that fit in `width` columns, in order.
    fn fitting(&self, width: usize) -> Vec<(&'a str, &'a str)> {
        let mut shown = self.hints.to_vec();
        while !shown.is_empty() && row_width(&shown) > width {
            let last_but_help = shown.iter().rposition(|(_, action)| *action != "help");
            shown.remove(last_but_help.unwrap_or(0));
        }
        shown
    }
}

fn row_width(hints: &[(&str, &str)]) -> usize {
    let hint = |(key, action): &(&str, &str)| GAP.len() + key.width() + 1 + action.width();
    // The row begins with one space, where a gap would be.
    hints.iter().map(hint).sum::<usize>() + 1 - GAP.len()
}

impl Widget for KeyHints<'_> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        let mut spans = vec![Span::raw(" ")];
        for (index, (key, action)) in self.fitting(area.width as usize).into_iter().enumerate() {
            if index > 0 {
                spans.push(Span::raw(GAP));
            }
            spans.push(Span::styled(key, theme::key()));
            spans.push(Span::raw(" "));
            spans.push(Span::styled(action, theme::hint()));
        }
        Paragraph::new(Line::from(spans)).render(area, buf);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::tui::testing::render_lines;

    const HINTS: [(&str, &str); 4] = [
        ("↑↓", "move"),
        ("Enter", "assume"),
        ("q", "quit"),
        ("?", "help"),
    ];

    fn text(width: u16) -> String {
        let area = Rect::new(0, 0, width, 1);
        render_lines(width, 1, |frame| {
            frame.render_widget(KeyHints::new(&HINTS), area)
        })
        .remove(0)
    }

    #[test]
    fn every_hint_fits_on_a_wide_row() {
        assert_eq!(text(80), " ↑↓ move  Enter assume  q quit  ? help");
    }

    #[test]
    fn narrow_rows_drop_the_last_hints_but_keep_help() {
        assert_eq!(text(38), " ↑↓ move  Enter assume  q quit  ? help");
        assert_eq!(text(37), " ↑↓ move  Enter assume  ? help");
        assert_eq!(text(29), " ↑↓ move  ? help");
        assert_eq!(text(12), " ? help");
        assert_eq!(text(5), "");
    }
}
