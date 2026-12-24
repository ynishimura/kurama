//! One row of tabs with their digit, the one on screen in the selection style.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::widgets::Widget;
use unicode_width::UnicodeWidthStr;

use crate::shell::tui::theme;

pub struct Tabs<'a> {
    labels: &'a [&'a str],
    selected: usize,
}

impl<'a> Tabs<'a> {
    pub fn new(labels: &'a [&'a str], selected: usize) -> Self {
        Self { labels, selected }
    }

    /// Where each tab is drawn in `area`: one column apart.
    pub fn areas(&self, area: Rect) -> Vec<Rect> {
        let mut x = area.x + 1;
        (0..self.labels.len())
            .map(|index| {
                let width = self.text(index).width() as u16;
                let tab = Rect::new(x, area.y, width, 1);
                x += width + 1;
                tab.intersection(area)
            })
            .collect()
    }

    fn text(&self, index: usize) -> String {
        format!(" {index} {} ", self.labels[index])
    }
}

impl Widget for Tabs<'_> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        for (index, tab) in self.areas(area).into_iter().enumerate() {
            // A terminal of one row has none for the tabs, and the buffer
            // panics on a write outside of it.
            if tab.is_empty() {
                continue;
            }
            let style = if index == self.selected {
                theme::selection()
            } else {
                theme::hint()
            };
            buf.set_stringn(tab.x, tab.y, self.text(index), tab.width.into(), style);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::tui::testing::render_frame;

    #[test]
    fn every_tab_is_numbered_and_the_selected_one_is_highlighted() {
        let area = Rect::new(0, 0, 40, 1);
        let buffer = render_frame(40, 1, |frame| {
            frame.render_widget(Tabs::new(&["All", "AWS", "Auth"], 1), area)
        });
        let line: String = (0..40).map(|x| buffer[(x, 0)].symbol()).collect();
        assert_eq!(line, "  0 All   1 AWS   2 Auth                ");
        let selected = |x: usize| {
            crate::shell::tui::testing::has_style(&buffer[(x as u16, 0)], theme::selection())
        };
        assert!(selected(line.find("1 AWS").unwrap()));
        assert!(!selected(line.find("0 All").unwrap()));
    }
}
