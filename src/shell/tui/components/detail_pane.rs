//! Label/value rows for the selected profile. A value longer than the pane
//! wraps onto indented continuation lines, so a full role ARN is always
//! readable and the labels stay aligned.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::text::Span;
use ratatui::widgets::Paragraph;

use super::key_values::entry_lines;
use super::panel;
use crate::domain::types::{KeysLack, ProfileAuth, Remedy};
use crate::shell::tui::tea::messages::ProfileRow;
use crate::shell::tui::theme::{self, Tone};

const LABEL_WIDTH: usize = 8;

pub struct DetailPane<'a> {
    pub title: &'a str,
    pub row: Option<&'a ProfileRow>,
}

impl DetailPane<'_> {
    pub fn render(self, frame: &mut Frame, area: Rect) {
        let block = panel(self.title);
        let inner = block.inner(area);
        frame.render_widget(block, area);
        let Some(row) = self.row else {
            frame.render_widget(
                Paragraph::new(Span::styled("No profile selected.", theme::hint())),
                inner,
            );
            return;
        };

        let value = |text: Option<&str>| match text {
            Some(text) => Span::raw(text.to_string()),
            None => Span::styled(theme::NONE_TEXT, theme::absent()),
        };
        let shell = if row.active {
            Span::styled("this shell holds its credentials", theme::selection())
        } else {
            Span::styled("not active", theme::absent())
        };
        let next = match (&row.lack, &row.auth) {
            (Some(KeysLack { reason, remedy }), _) => Span::styled(
                match remedy {
                    Some(Remedy::SignIn { .. }) => "Enter opens the browser to sign in".into(),
                    Some(configure) => format!("Run `{}`", configure.command()),
                    None => format!("Correct ~/.aws: {reason}"),
                },
                Tone::Warning.style(),
            ),
            (None, _) if row.needs_code => Span::styled(
                "Enter asks for the MFA code (not in 1Password)",
                Tone::Warning.style(),
            ),
            (None, ProfileAuth::Sso(_)) => {
                Span::styled("Enter gets its credentials", theme::hint())
            }
            (None, _) => Span::styled("Enter assumes the role", theme::hint()),
        };
        let region = ("Region".into(), value(row.region.as_deref()));
        let mut entries: Vec<(String, Span)> =
            vec![("Profile".into(), Span::raw(row.name.as_str()))];
        entries.extend(match row.auth.sso() {
            Some(sso) => [
                ("Kind".into(), Span::raw("aws sso")),
                ("Account".into(), value(sso.account_id.as_deref())),
                ("Role".into(), value(sso.role_name.as_deref())),
                region,
            ],
            None => [
                ("Kind".into(), Span::raw(row.kind)),
                ("Role".into(), value(row.auth.role_arn())),
                region,
                ("MFA".into(), value(row.mfa_serial.as_deref())),
            ],
        });
        // Few roles ask for one, so its line is there only when it is set.
        if let Some(external_id) = &row.external_id {
            entries.push(("Ext. ID".into(), Span::raw(external_id.as_str())));
        }
        entries.extend([
            (
                "Session".into(),
                Span::styled(row.session.as_str(), theme::session_style(&row.session)),
            ),
            ("Shell".into(), shell),
            (String::new(), Span::raw("")),
            ("Next".into(), next),
        ]);

        let lines = entry_lines(&entries, LABEL_WIDTH, inner.width as usize);
        frame.render_widget(Paragraph::new(lines), inner);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::types::SigningKeys;
    use crate::shell::tui::testing::render_lines;

    fn render(pane: DetailPane, width: u16, height: u16) -> Vec<String> {
        render_lines(width, height, |frame| pane.render(frame, frame.area()))
            .into_iter()
            .map(|line| line.trim_end_matches([' ', '┃']).to_string())
            .collect()
    }

    #[test]
    fn detail_lists_every_field_and_wraps_long_values_under_the_label() {
        let row = ProfileRow {
            name: "ops-mfa".into(),
            kind: "aws",
            session: "valid (1h 30m)".into(),
            session_expires_at: None,
            active: true,
            auth: ProfileAuth::Role(
                "arn:aws:iam::123456789012:role/OperationsAdministrator".into(),
            ),
            region: Some("ap-northeast-1".into()),
            mfa_serial: None,
            external_id: Some("partner-1".into()),
            lack: None,
            needs_code: false,
        };
        let lines = render(
            DetailPane {
                title: "Details",
                row: Some(&row),
            },
            40,
            14,
        );
        assert_eq!(lines[1], "┃ Profile ops-mfa");
        assert_eq!(lines[3], "┃ Role    arn:aws:iam::123456789012:ro");
        assert_eq!(lines[4], "┃         le/OperationsAdministrator");
        assert_eq!(lines[6], "┃ MFA     -");
        assert_eq!(lines[7], "┃ Ext. ID partner-1");
        assert_eq!(lines[9], "┃ Shell   this shell holds its");
        assert_eq!(lines[10], "┃         credentials");
        assert_eq!(lines[11], "");
        assert_eq!(lines[12], "┃ Next    Enter assumes the role");
    }

    #[test]
    fn the_next_step_is_the_command_that_helps_or_what_to_correct() {
        let next = |lack: Option<KeysLack>, needs_code| {
            let row = ProfileRow {
                auth: ProfileAuth::Sso(Default::default()),
                lack,
                needs_code,
                ..crate::shell::tui::testing::fixtures::row("corp", "none", false)
            };
            let pane = DetailPane {
                title: "Details",
                row: Some(&row),
            };
            let lines = render(pane, 90, 12);
            lines
                .iter()
                .find_map(|line| Some(line.split_once("Next    ")?.1.to_owned()))
                .unwrap()
        };
        let login = KeysLack::of_login("corp", None, "its login has ended".into());
        assert_eq!(
            next(Some(login), false),
            "Enter opens the browser to sign in"
        );
        let missing = SigningKeys::Missing("corp".into());
        assert_eq!(
            next(missing.lack(), false),
            "Run `aws configure --profile corp`"
        );
        let setting = KeysLack {
            reason: "the SSO settings of corp have no sso_region".into(),
            remedy: None,
        };
        assert_eq!(
            next(Some(setting), true),
            "Correct ~/.aws: the SSO settings of corp have no sso_region"
        );
        assert_eq!(
            next(None, true),
            "Enter asks for the MFA code (not in 1Password)"
        );
        assert_eq!(next(None, false), "Enter gets its credentials");
    }
}
