//! What each column of a result holds, one line per column, and under them
//! the type and the ends of the selected one in full, and its name when it is
//! cut: a number is never shown only cut.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::symbols::bar;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use unicode_width::UnicodeWidthStr;

use super::result_table::pad;
use super::{fit, fit_middle, take_width};
use crate::domain::functions::column_summary::{ColumnSummary, SPREAD_PARTS};
use crate::domain::functions::terminal_text::safe_text;
use crate::domain::types::database::DbColumn;
use crate::shell::tui::theme;

/// Space between two columns.
const GAP: usize = 2;
/// Below this width the type is only under the table.
const TYPE_MIN_WIDTH: usize = 72;
/// No end is drawn wider in the table.
const MAX_END_WIDTH: usize = 32;
/// A shorter area has the table alone.
const DETAIL_MIN_HEIGHT: u16 = 12;
const NULLS_TITLE: &str = "nulls";
const DISTINCT_TITLE: &str = "distinct";

pub struct SummaryTable<'a> {
    pub columns: &'a [DbColumn],
    /// One per column.
    pub summaries: &'a [ColumnSummary],
    pub selected: usize,
    /// Whether the selected line is drawn as selected: only while the pane
    /// has the keys.
    pub focused: bool,
}

impl SummaryTable<'_> {
    pub fn render(self, frame: &mut Frame, area: Rect) {
        let detail = if area.height < DETAIL_MIN_HEIGHT {
            Vec::new()
        } else {
            self.selected_in_full(area.width as usize)
        };
        let height = Constraint::Length(detail.len() as u16);
        let [table, below] = Layout::vertical([Constraint::Min(0), height]).areas(area);
        self.render_table(frame, table);
        frame.render_widget(Paragraph::new(detail), below);
    }

    fn render_table(&self, frame: &mut Frame, area: Rect) {
        let marker = theme::SELECTION_MARKER.width();
        let available = (area.width as usize).saturating_sub(marker);
        let names: Vec<String> = self.columns.iter().map(|c| safe_text(&c.name)).collect();
        let types: Vec<String> = self.columns.iter().map(short_type).collect();
        let widest = |texts: &[String], title: &str| {
            let widths = texts.iter().map(|text| text.width());
            widths.max().unwrap_or(0).max(title.width())
        };
        let name_width = self.name_width(available) + GAP;
        let type_width = if available + marker >= TYPE_MIN_WIDTH {
            widest(&types, "type").min(available / 10) + GAP
        } else {
            0
        };
        let counts_width = NULLS_TITLE.width() + GAP + DISTINCT_TITLE.width() + GAP;
        let ends: Vec<(String, String)> = self
            .summaries
            .iter()
            .map(|summary| (end_text(&summary.minimum), end_text(&summary.maximum)))
            .collect();
        let widest_end = ends
            .iter()
            .flat_map(|(low, high)| [low.width(), high.width()])
            .max()
            .unwrap_or(0)
            .clamp("minimum".width(), MAX_END_WIDTH);
        let taken = name_width + type_width + counts_width + SPREAD_PARTS;
        let end_width = (available.saturating_sub(taken) / 2).min(widest_end + GAP);
        let cell = |text: &str, width: usize| pad(&fit(text, width.saturating_sub(GAP)), width);
        let line = |name: &str, data_type: &str, nulls: &str, distinct: &str, low, high| {
            format!(
                "{}{}{nulls:>5}  {distinct:>8}  {}{}",
                pad(
                    &fit_middle(name, name_width.saturating_sub(GAP)),
                    name_width
                ),
                cell(data_type, type_width),
                cell(low, end_width),
                cell(high, end_width),
            )
        };

        let height = (area.height as usize).saturating_sub(1);
        let first = (self.selected + 1).saturating_sub(height.max(1));
        let title = line(
            "column",
            "type",
            NULLS_TITLE,
            DISTINCT_TITLE,
            "minimum",
            "maximum",
        );
        let mut lines = vec![Line::from(vec![
            Span::raw(" ".repeat(marker)),
            Span::styled(format!("{title}spread"), theme::table_header()),
        ])];
        for (index, summary) in self.summaries.iter().enumerate().skip(first).take(height) {
            let selected = index == self.selected;
            let text = line(
                &names[index],
                &types[index],
                &summary.nulls.to_string(),
                &summary.distinct.to_string(),
                &ends[index].0,
                &ends[index].1,
            );
            lines.push(Line::from(vec![
                if selected {
                    Span::styled(theme::SELECTION_MARKER, theme::selection())
                } else {
                    Span::raw(" ".repeat(marker))
                },
                if selected && self.focused {
                    Span::styled(text, theme::selection())
                } else {
                    Span::raw(text)
                },
                Span::styled(draw_spread(summary), theme::chart_mark()),
            ]));
        }
        frame.render_widget(Paragraph::new(lines), area);
    }

    /// The names have a fifth of the width, at most.
    fn name_width(&self, available: usize) -> usize {
        let names = self
            .columns
            .iter()
            .map(|column| safe_text(&column.name).width());
        names
            .max()
            .unwrap_or(0)
            .max("column".width())
            .min(available / 5)
    }

    /// A blank line, the name when the table cuts it, the type, and one or two
    /// lines for each end.
    fn selected_in_full(&self, width: usize) -> Vec<Line<'static>> {
        let summary = &self.summaries[self.selected];
        let column = &self.columns[self.selected];
        let data_type = column.data_type.as_deref().unwrap_or(theme::NONE_TEXT);
        let margin = theme::SELECTION_MARKER.width();
        let name = safe_text(&column.name);
        let is_cut = name.width() > self.name_width(width.saturating_sub(margin));
        let mut lines = vec![Line::from("")];
        for (label, text, height) in [
            is_cut.then_some(("column    ", name, 2)),
            Some(("type      ", safe_text(data_type), 1)),
            Some(("minimum   ", end_text(&summary.minimum), 2)),
            Some(("maximum   ", end_text(&summary.maximum), 2)),
        ]
        .into_iter()
        .flatten()
        {
            let width = width.saturating_sub(margin + label.width());
            for (index, line) in cut_lines(&text, width, height).into_iter().enumerate() {
                let label = if index == 0 { label } else { "" };
                lines.push(Line::from(vec![
                    Span::raw(" ".repeat(margin)),
                    Span::styled(format!("{label:<10}"), theme::label()),
                    Span::raw(line),
                ]));
            }
        }
        lines
    }
}

/// The type without its parameters: `decimal(30,10)` is `decimal`.
fn short_type(column: &DbColumn) -> String {
    let declared = column.data_type.as_deref().unwrap_or(theme::NONE_TEXT);
    safe_text(declared.split('(').next().unwrap_or_default())
}

/// `text` over at most `height` lines, every character kept until the last
/// line, which ends in `…` when there is more.
fn cut_lines(text: &str, width: usize, height: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let mut rest = text;
    while lines.len() + 1 < height && rest.width() > width {
        let (line, after) = rest.split_at(take_width(rest, width).len());
        lines.push(line.to_owned());
        rest = after;
    }
    lines.push(fit(rest, width));
    lines
}

fn end_text(end: &Option<String>) -> String {
    match end.as_deref() {
        None => theme::NONE_TEXT.to_owned(),
        Some("") => "(empty)".to_owned(),
        Some(text) => safe_text(text),
    }
}

/// One glyph per part of the span, the fullest part the highest. A part with
/// one value in a thousand is still drawn: it is the outlier looked for.
fn draw_spread(summary: &ColumnSummary) -> String {
    let Some(parts) = &summary.spread else {
        return String::new();
    };
    let levels = [
        " ",
        bar::ONE_EIGHTH,
        bar::ONE_QUARTER,
        bar::THREE_EIGHTHS,
        bar::HALF,
        bar::FIVE_EIGHTHS,
        bar::THREE_QUARTERS,
        bar::SEVEN_EIGHTHS,
        bar::FULL,
    ];
    let fullest = parts.iter().max().copied().unwrap_or(0).max(1);
    parts
        .iter()
        .map(|count| levels[(count * 8).div_ceil(fullest)])
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::types::database::DbEncoding;
    use crate::shell::tui::testing::{buffer_lines, render_frame};

    fn column(name: &str, data_type: Option<&str>) -> DbColumn {
        DbColumn {
            name: name.into(),
            data_type: data_type.map(str::to_owned),
            encoding: DbEncoding::Text,
            storage: None,
        }
    }

    fn summary(ends: [Option<&str>; 2], spread: Option<[usize; SPREAD_PARTS]>) -> ColumnSummary {
        let [minimum, maximum] = ends.map(|end| end.map(str::to_owned));
        ColumnSummary {
            nulls: 2,
            distinct: 31,
            minimum,
            maximum,
            spread,
        }
    }

    fn render(selected: usize, width: u16, height: u16) -> Vec<String> {
        let columns = [
            column("amount", Some("decimal(30,10)")),
            column("名前\u{1b}[31m", None),
            column("payload", Some("blob")),
        ];
        let long = "12345678901234567890.1234567890";
        let summaries = [
            summary([Some("-0.5"), Some(long)], Some([900, 0, 0, 0, 0, 0, 0, 1])),
            summary([Some(""), Some("tab\there")], None),
            summary([None, None], None),
        ];
        buffer_lines(&render_frame(width, height, |frame| {
            SummaryTable {
                columns: &columns,
                summaries: &summaries,
                selected,
                focused: true,
            }
            .render(frame, frame.area());
        }))
    }

    #[test]
    fn a_line_per_column_and_the_ends_of_the_selected_one_in_full() {
        let lines = render(0, 78, 18);
        assert!(
            lines[1].contains("decimal ") && lines[1].contains('…'),
            "{lines:#?}"
        );
        assert!(lines[1].ends_with("█      ▁"), "{lines:#?}");
        assert!(
            lines[2].contains("(empty)") && lines[2].contains("tab\\there"),
            "{lines:#?}"
        );
        assert!(lines[2].contains("名前\\u{1b}[31m"), "{lines:#?}");
        assert_eq!(lines[15], "  type      decimal(30,10)");
        assert_eq!(lines[17], "  maximum   12345678901234567890.1234567890");
    }

    #[test]
    fn a_value_wider_than_the_screen_goes_on_in_a_second_line() {
        let lines = render(0, 30, 18);
        assert_eq!(lines[16], "  maximum   123456789012345678");
        assert_eq!(lines[17], "            90.1234567890");
    }

    /// Names that start alike are told apart by their ends, and the selected
    /// one is written out when it is cut.
    #[test]
    fn a_long_name_keeps_its_end_and_is_in_the_detail_in_full() {
        let names = ["customer_created_at_utc", "customer_created_by_user", "id"];
        let columns = names.map(|name| column(name, Some("text")));
        let summaries = [(); 3].map(|()| summary([Some("a"), Some("b")], None));
        let lines = |selected| {
            buffer_lines(&render_frame(78, 18, |frame| {
                SummaryTable {
                    columns: &columns,
                    summaries: &summaries,
                    selected,
                    focused: true,
                }
                .render(frame, frame.area());
            }))
        };
        let screen = lines(1);
        assert!(screen[1].starts_with("  custome…_at_utc  "), "{screen:#?}");
        assert!(screen[2].starts_with("▸ custome…by_user  "), "{screen:#?}");
        assert_eq!(screen[14], "  column    customer_created_by_user");
        let screen = lines(2);
        assert!(!screen.concat().contains("column    id"), "{screen:#?}");
    }

    /// A short screen keeps the table; the detail needs the room.
    #[test]
    fn the_selected_line_stays_in_view_without_the_detail() {
        let lines = render(2, 78, 3);
        assert!(lines[2].starts_with("▸ payload"), "{lines:#?}");
        assert!(!lines.concat().contains("type      blob"), "{lines:#?}");
    }
}
