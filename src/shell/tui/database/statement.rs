//! The statement of the SQL tab and what is wrong with it, drawn into the
//! height there is: the line with the cursor and the message stay visible.

use ratatui::text::Line;

use super::model::DbModel;
use crate::shell::tui::components::wrap;
use crate::shell::tui::theme::{self, Tone};

/// The statement, then the message between blank lines, in `height` lines
/// when the message leaves one for the statement.
pub fn statement_lines(model: &DbModel, width: usize, height: usize) -> Vec<Line<'static>> {
    let mut below = vec![Line::default()];
    if let Some(fault) = &model.sql_fault {
        let pieces = wrap(&fault.to_string(), width).into_iter();
        below.extend(pieces.map(|piece| Line::styled(piece, Tone::Danger.style())));
        below.push(Line::default());
    }
    let mut lines = if model.sql.is_empty() && !model.types_sql() {
        vec![Line::styled("s, then type one statement", theme::hint())]
    } else {
        let height = height.saturating_sub(below.len()).max(1);
        model.sql.lines(width, height, model.types_sql())
    };
    lines.extend(below);
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::tui::components::LineInput;
    use crate::shell::tui::components::line_input::CURSOR;
    use crate::shell::tui::database::testing::fixtures;

    fn drawn(model: &DbModel, height: usize) -> Vec<String> {
        let lines = statement_lines(model, 60, height);
        lines.iter().map(Line::to_string).collect()
    }

    #[test]
    fn data_tui_a_long_statement_shows_the_wrong_line_and_the_message() {
        let mut model = fixtures::files_sql_failed();
        let wrong = drawn(&model, 20)[1].clone();
        assert_eq!(wrong, format!("  '日本語' AS label, {CURSOR}amout"));
        // The same statement forty lines further down.
        let padding = "SELECT 1 UNION ALL\n".repeat(40);
        let sql = format!("{padding}{}", model.sql.as_str());
        model.sql = LineInput::with_cursor(sql, padding.len() + model.sql.cursor());
        let lines = drawn(&model, 10);
        assert_eq!(lines.len(), 10, "{lines:#?}");
        assert_eq!(lines[0], "↑ 38 lines above");
        assert_eq!((&lines[4], lines[5].as_str()), (&wrong, "↓ 1 line below"));
        assert!(lines[7].starts_with("no column \"amout\""), "{lines:#?}");
        // A statement of one line, tabs written out.
        model.sql = LineInput::with_cursor("a\tb".into(), 2);
        assert_eq!(drawn(&model, 10)[0], format!("a\\t{CURSOR}b"));
    }
}
