//! A scrollable text in a panel: the response of the explorer. The title
//! ends with the visible range when the text is longer than the pane.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::Line;
use ratatui::widgets::Paragraph;

use super::{fit, panel_styled};
use crate::shell::tui::clicks::ListRows;
use crate::shell::tui::layout::first_shown;
use crate::shell::tui::theme;

pub struct TextView<'a> {
    pub title: &'a str,
    pub title_style: Style,
    /// A few lines over `lines`, which scroll with them.
    pub head: &'a [String],
    pub lines: &'a [String],
    /// First visible line; the model clamps it to the last line, the view
    /// only keeps it inside the text, or by the selected line.
    pub scroll: usize,
    /// A line drawn in the selection style, and kept on screen.
    pub selected: Option<usize>,
}

impl TextView<'_> {
    /// Draw the text; says where its lines are.
    pub fn render(self, frame: &mut Frame, area: Rect) -> ListRows {
        let height = panel_styled(self.title, self.title_style)
            .inner(area)
            .height as usize;
        let count = self.head.len() + self.lines.len();
        let scroll = match self.selected {
            Some(selected) => first_shown(self.scroll, selected, count, height),
            None => self.scroll,
        }
        .min(count.saturating_sub(1));
        let title = if count > height {
            format!(
                "{}  {}-{}/{count}",
                self.title,
                scroll + 1,
                (scroll + height).min(count),
            )
        } else {
            self.title.to_string()
        };
        let block = panel_styled(&title, self.title_style);
        let inner = block.inner(area);
        frame.render_widget(block, area);
        let lines = self.head.iter().chain(self.lines);
        let visible: Vec<Line> = lines
            .skip(scroll)
            .take(inner.height as usize)
            .enumerate()
            .map(|(index, line)| {
                let text = fit(line, inner.width as usize);
                if self.selected == Some(scroll + index) {
                    Line::styled(text, theme::selection())
                } else {
                    Line::from(text)
                }
            })
            .collect();
        frame.render_widget(Paragraph::new(visible), inner);
        ListRows {
            area: inner,
            rows: scroll..count,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::tui::testing::render_lines;

    #[test]
    fn the_title_shows_the_visible_range_and_the_last_line_can_reach_the_top() {
        let lines: Vec<String> = (1..=10).map(|i| format!("line {i}")).collect();
        let rendered = render_lines(30, 5, |frame| {
            TextView {
                title: "Result",
                title_style: Style::default(),
                head: &lines[..8],
                lines: &lines[8..],
                scroll: 7,
                selected: None,
            }
            .render(frame, frame.area())
        });
        assert_eq!(rendered[0], "┏ Result  8-10/10 ━━━━━━━━━━━┓");
        assert_eq!(rendered[1], "┃ line 8                     ┃");
        assert_eq!(rendered[3], "┃ line 10                    ┃");
        let end = render_lines(30, 5, |frame| {
            TextView {
                title: "Result",
                title_style: Style::default(),
                head: &[],
                lines: &lines,
                scroll: 100,
                selected: None,
            }
            .render(frame, frame.area())
        });
        assert_eq!(end[0], "┏ Result  10-10/10 ━━━━━━━━━━┓");
        assert_eq!(end[1], "┃ line 10                    ┃");
        assert_eq!(end[2], "┃                            ┃");
        let short = render_lines(30, 5, |frame| {
            TextView {
                title: "Result",
                title_style: Style::default(),
                head: &[],
                lines: &lines[..2],
                scroll: 0,
                selected: None,
            }
            .render(frame, frame.area())
        });
        assert_eq!(short[0], "┏ Result ━━━━━━━━━━━━━━━━━━━━┓");
    }

    #[test]
    fn a_selected_line_is_kept_on_screen_in_the_selection_style() {
        let lines: Vec<String> = (1..=10).map(|i| format!("line {i}")).collect();
        let buffer = crate::shell::tui::testing::render_frame(30, 5, |frame| {
            TextView {
                title: "Tree",
                title_style: Style::default(),
                head: &[],
                lines: &lines,
                scroll: 0,
                selected: Some(6),
            }
            .render(frame, frame.area())
        });
        let rendered = crate::shell::tui::testing::buffer_lines(&buffer);
        assert_eq!(rendered[0], "┏ Tree  5-7/10 ━━━━━━━━━━━━━━┓");
        assert_eq!(rendered[3], "┃ line 7                     ┃");
        assert_eq!(buffer[(2, 3)].style().bg, theme::selection().bg);
        assert_ne!(buffer[(2, 2)].style().bg, theme::selection().bg);
    }
}
