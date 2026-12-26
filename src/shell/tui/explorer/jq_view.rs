//! Bounded jq input, candidate/example choices and preview rendering.

use ratatui::Frame;
use ratatui::text::{Line, Span};
use unicode_width::UnicodeWidthStr;

use super::ask::reason;
use super::jq_input::{JqInputModel, JqPanel, Preview};
use super::model::one_line;
use crate::shell::tui::clicks::ListRows;
use crate::shell::tui::components::{Modal, fit};
use crate::shell::tui::layout::{below, first_shown, jq_choice_name_width, jq_modal_rows};
use crate::shell::tui::theme::{self, Tone};

/// Draw the filter over the result; says where the choices under it are.
pub fn render(input: &JqInputModel, frame: &mut Frame) -> ListRows {
    let area = frame.area();
    let width = Modal::content_width(area);
    let rows = jq_modal_rows(area.height);
    let label = format!("{:<8}", "Filter");
    // Without a list there are its rows for the lines of an answer.
    let lines = match input.panel.is_open() {
        true => 1,
        false => rows.choices + 1,
    };
    let filter = input
        .input
        .lines(width.saturating_sub(label.width()), lines, true);
    let mut body: Vec<Line> = filter;
    for (index, line) in body.iter_mut().enumerate() {
        let label = if index == 0 {
            label.clone()
        } else {
            " ".repeat(label.len())
        };
        line.spans.insert(0, Span::styled(label, theme::label()));
    }
    body.push(Line::default());
    let (title, selected, first, choices): (_, _, _, Vec<_>) = match &input.panel {
        JqPanel::Candidates {
            items,
            selected,
            first,
        } => (
            "Complete",
            *selected,
            *first,
            items
                .iter()
                .map(|candidate| (&candidate.label, &candidate.description))
                .collect(),
        ),
        JqPanel::Examples {
            items,
            selected,
            first,
        } => (
            "Examples",
            *selected,
            *first,
            items
                .iter()
                .map(|example| (&example.filter, &example.description))
                .collect(),
        ),
        JqPanel::None => ("", 0, 0, Vec::new()),
    };
    let mut shown = 0..0;
    let mut first_line = 0;
    if !choices.is_empty() && rows.choices > 0 {
        body.push(Line::from(Span::styled(
            format!("{title} ({}/{})", selected + 1, choices.len()),
            theme::label(),
        )));
        let start = first_shown(first, selected, choices.len(), rows.choices);
        shown = start..(start + rows.choices).min(choices.len());
        first_line = body.len() as u16;
        for (index, (value, description)) in
            choices.iter().enumerate().skip(start).take(rows.choices)
        {
            let marker = if index == selected {
                theme::SELECTION_MARKER
            } else {
                "  "
            };
            let value = if matches!(input.panel, JqPanel::Candidates { .. }) {
                fit(value, jq_choice_name_width(width))
            } else {
                (*value).clone()
            };
            body.push(Line::from(Span::styled(
                fit(&format!("{marker}{value}  {description}"), width),
                if index == selected {
                    theme::selection()
                } else {
                    theme::plain()
                },
            )));
        }
        body.push(Line::default());
    }
    match &input.preview {
        Preview::Output(Ok(lines)) => {
            let shown = lines.len().min(rows.preview);
            body.push(Line::from(Span::styled(
                format!("preview ({shown} shown)"),
                theme::label(),
            )));
            for line in lines.iter().take(rows.preview) {
                body.push(Line::from(fit(line, width)));
            }
            if lines.is_empty() {
                body.push(Line::from(Span::styled("No output", theme::hint())));
            }
        }
        Preview::Output(Err(error)) => body.push(Line::from(Span::styled(
            fit(
                &format!(
                    "preview: {}",
                    one_line(reason(input.as_str().trim(), error))
                ),
                width,
            ),
            theme::hint(),
        ))),
        Preview::Pending => body.push(calculating()),
        Preview::OfLastFilter(lines) => {
            body.push(calculating());
            for line in lines.iter().take(rows.preview) {
                body.push(Line::from(Span::styled(fit(line, width), theme::hint())));
            }
        }
        Preview::Unavailable(message) => {
            body.push(Line::from(Span::styled(fit(message, width), theme::hint())))
        }
    }
    body.push(Line::default());
    body.push(Line::from(Span::styled(
        fit("Empty filter restores the response body.", width),
        theme::hint(),
    )));
    let text = Modal {
        title: "jq filter",
        tone: Tone::Info,
        body,
    }
    .render(frame, area);
    ListRows {
        area: below(text, first_line),
        rows: shown,
    }
}

fn calculating() -> Line<'static> {
    Line::from(Span::styled("preview: calculating…", theme::hint()))
}
