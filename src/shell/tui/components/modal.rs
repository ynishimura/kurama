//! A centered message box drawn over the screen: help, the MFA prompt,
//! progress, success and error. It sizes itself to its content and never
//! leaves the viewport.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Clear, Padding, Paragraph, Wrap};
use unicode_width::UnicodeWidthStr;

use crate::shell::tui::layout::modal_area;
use crate::shell::tui::theme::{self, Tone};

/// Default width; narrower terminals get a narrower box.
pub const DEFAULT_WIDTH: u16 = 60;
const HORIZONTAL_PADDING: u16 = 2;
const VERTICAL_PADDING: u16 = 1;
/// Columns the terminal keeps free on each side of the box.
const MARGIN: u16 = 2;

pub struct Modal<'a> {
    pub title: &'a str,
    pub tone: Tone,
    pub body: Vec<Line<'a>>,
}

impl Modal<'_> {
    /// Width available to body content at this terminal size.
    pub fn content_width(area: Rect) -> usize {
        Self::content_width_within(area, DEFAULT_WIDTH)
    }

    pub fn content_width_within(area: Rect, max_width: u16) -> usize {
        let width = max_width.min(area.width.saturating_sub(2 * MARGIN));
        width.saturating_sub(2 + 2 * HORIZONTAL_PADDING).max(1) as usize
    }

    /// Draw the box over `area`; says where its text is.
    pub fn render(self, frame: &mut Frame, area: Rect) -> Rect {
        let text = Paragraph::new(self.body).wrap(Wrap { trim: false });
        draw_box(self.title, self.tone, text, frame, area, DEFAULT_WIDTH).0
    }

    /// A box of a text that may have more lines than there is room for: its
    /// last row is then `when_cut`.
    pub fn render_text(self, frame: &mut Frame, area: Rect, when_cut: &str) {
        let text = Paragraph::new(self.body).wrap(Wrap { trim: false });
        let (inner, rows) = draw_box(self.title, self.tone, text, frame, area, DEFAULT_WIDTH);
        if rows > inner.height as usize {
            let last = inner.rows().next_back().unwrap_or_default();
            frame.render_widget(Clear, last);
            frame.render_widget(Line::styled(when_cut, Tone::Warning.style()), last);
        }
    }

    /// A box of up to `max_width` columns for a list: a line too long for it
    /// is cut, so that each keeps its row.
    pub fn render_list(self, frame: &mut Frame, area: Rect, max_width: u16) -> Rect {
        let text = Paragraph::new(self.body);
        draw_box(self.title, self.tone, text, frame, area, max_width).0
    }
}

/// Where the text is drawn, and how many rows all of it has.
fn draw_box(
    title: &str,
    tone: Tone,
    text: Paragraph,
    frame: &mut Frame,
    area: Rect,
    max_width: u16,
) -> (Rect, usize) {
    let width = max_width.min(area.width.saturating_sub(2 * MARGIN));
    let inner_width = Modal::content_width_within(area, max_width) as u16;
    // The box is exactly as tall as the text, wrapped or not.
    let content_rows = text.line_count(inner_width);
    let height = content_rows + 2 + 2 * VERTICAL_PADDING as usize;
    let rect = modal_area(area, width, height.min(area.height as usize) as u16);

    frame.render_widget(Clear, rect);
    // The right half of a wide glyph would cover the border.
    let beside = Rect {
        x: rect.x.saturating_sub(1),
        width: 1,
        ..rect
    }
    .intersection(area);
    for position in beside.positions() {
        let cell = &mut frame.buffer_mut()[position];
        if cell.symbol().width() > 1 {
            cell.set_symbol(" ");
        }
    }
    let block = Block::bordered()
        .border_set(theme::BORDER)
        .border_style(tone.style())
        .title(Line::from(Span::styled(format!(" {title} "), tone.title())))
        .padding(Padding::new(
            HORIZONTAL_PADDING,
            HORIZONTAL_PADDING,
            VERTICAL_PADDING,
            VERTICAL_PADDING,
        ));
    let inner = block.inner(rect);
    frame.render_widget(text.block(block), rect);
    (inner, content_rows)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::tui::testing::render_lines;

    fn render(modal: Modal, width: u16, height: u16) -> Vec<String> {
        render_lines(width, height, |frame| {
            // Something underneath, so the test sees the box clearing it.
            let fill: Vec<Line> = (0..height)
                .map(|_| Line::from("x".repeat(width as usize)))
                .collect();
            frame.render_widget(Paragraph::new(fill), frame.area());
            modal.render(frame, frame.area());
        })
    }

    #[test]
    fn modal_is_centered_sized_to_its_body_and_clears_what_is_under_it() {
        let lines = render(
            Modal {
                title: "Error",
                tone: Tone::Danger,
                body: vec![Line::from("Access denied"), Line::from("Enter back")],
            },
            80,
            12,
        );
        // 2 lines + 2 padding rows + 2 borders = 6 rows, centered in 12: rows 3..=8.
        assert!(lines[3].starts_with("xxxxxxxxxx┏ Error ━"), "{}", lines[3]);
        let text = lines[5].trim_matches('x');
        assert!(text.starts_with("┃  Access denied "), "{text}");
        assert!(text.ends_with("  ┃"), "{text}");
        assert_eq!(text.chars().count(), 60);
        assert!(lines[6].contains("┃  Enter back "), "{}", lines[6]);
        assert!(lines[8].starts_with("xxxxxxxxxx┗"), "{}", lines[8]);
        assert_eq!(lines[2].trim_matches('x'), "");
        assert_eq!(lines[9].trim_matches('x'), "");
    }

    #[test]
    fn a_wide_glyph_the_box_cuts_leaves_the_border_whole() {
        let lines = render_lines(40, 5, |frame| {
            let fill = vec![Line::from(format!(" {}", "日".repeat(19))); 5];
            frame.render_widget(Paragraph::new(fill), frame.area());
            Modal {
                title: "Help",
                tone: Tone::Info,
                body: vec![Line::from("quit")],
            }
            .render(frame, frame.area());
        });
        assert!(lines[0].starts_with("  ┏ Help ━"), "{lines:#?}");
        assert!(lines[2].starts_with("  ┃  quit"), "{lines:#?}");
    }

    #[test]
    fn a_narrow_terminal_gets_a_narrower_box_that_wraps_the_text() {
        let lines = render(
            Modal {
                title: "Help",
                tone: Tone::Info,
                body: vec![Line::from(
                    "A message that is longer than the box so it must wrap onto lines",
                )],
            },
            40,
            10,
        );
        // width 36, inner 30: 65 columns of text need 3 rows, 7 with padding
        // and borders, centered in 10: rows 1..=7.
        assert!(lines[1].starts_with("xx┏ Help "), "{}", lines[1]);
        assert!(lines[7].starts_with("xx┗"), "{:#?}", lines);
    }
}
