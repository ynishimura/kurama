//! Pure TUI rendering for the TEA model.
//!
//! The home screen is header, a row of tabs (All / AWS / Auth / API / DB / Data
//! / S3), the list and the details of its selected row (on terminals at least
//! 100 columns wide, `home_view`) and one row of key hints; every other screen
//! is a modal drawn on top of it. Regions come from `layout`, widgets from
//! `components`, colors from `theme`: this file only decides what to show.

use ratatui::Frame;
use ratatui::text::{Line, Span};

use super::home_list::Tab;
use super::messages::CodeAsked;
use super::rows::HomeRow;
use super::update::{MFA_CODE_LEN, Screen, TuiModel};
use super::{add_provider_view, connect_aws_view, home_view};
use crate::domain::functions::profile_status::describe_time_left;
use crate::shell::mfa_prompt::CODE_REJECTED;
use crate::shell::tui::clicks::{ClickMap, ClickTarget};
use crate::shell::tui::components::{Badge, Header, KeyHints, Modal, Tabs, help};
use crate::shell::tui::failure;
use crate::shell::tui::layout::home_tabs_layout;
use crate::shell::tui::request_thread::waited;
use crate::shell::tui::theme::{self, Tone};

pub const APP_TITLE: &str = "鞍馬 kurama";
pub const APP_SUBTITLE: &str = "AWS roles, APIs and data";

const PALETTE_HINTS: [(&str, &str); 4] = [
    ("type", "search"),
    ("Enter", "go or run"),
    ("Esc", "close"),
    ("↑↓", "select"),
];
const SEARCH_HINTS: [(&str, &str); 4] = [
    ("type", "filter"),
    ("Enter", "keep"),
    ("Esc", "clear"),
    ("↑↓", "move"),
];
const MFA_HINTS: [(&str, &str); 3] = [("digits", "code"), ("Enter", "submit"), ("Esc", "cancel")];
const HELP_HINTS: [(&str, &str); 1] = [("Esc", "close")];
const ERROR_HINTS: [(&str, &str); 1] = [("Enter", "back")];
const SUCCESS_HINTS: [(&str, &str); 2] = [("Enter", "exit"), ("Esc", "back")];
const ASSUMING_HINTS: [(&str, &str); 1] = [("Esc", "stop")];
/// While a console opens beside the list.
const OPENING_HINTS: [(&str, &str); 7] = [
    ("Esc", "stop"),
    ("↑↓", "move"),
    ("/", "search"),
    ("Tab", "next tab"),
    ("^K", "go to"),
    ("q", "quit"),
    ("?", "help"),
];

/// Render the current model without reading external state or changing it;
/// says what a click on the frame selects.
pub fn render(frame: &mut Frame, model: &TuiModel) -> ClickMap {
    let mut clicks = ClickMap::default();
    let (tabs, layout) = home_tabs_layout(frame.area());
    frame.render_widget(header(model), layout.header);
    let labels: Vec<&str> = Tab::every().map(Tab::label).collect();
    let selected = Tab::every().position(|tab| tab == model.list.tab);
    let tab_row = Tabs::new(&labels, selected.unwrap_or(0));
    for (index, tab) in tab_row.areas(tabs).into_iter().enumerate() {
        clicks.add(tab, ClickTarget::Tab(index));
    }
    frame.render_widget(tab_row, tabs);
    let rows = home_view::render(frame, &model.list, &layout);
    clicks.add_list(layout.list, rows);
    frame.render_widget(KeyHints::new(&hints(model)), layout.footer);
    if let Screen::AddProvider(dialog) = &model.screen {
        clicks = add_provider_view::render(frame, dialog);
    }
    if let Screen::ConnectAws(dialog) = &model.screen {
        clicks = connect_aws_view::render(frame, dialog);
    }
    if let Some(modal) = modal(model) {
        modal.render(frame, frame.area());
        clicks = ClickMap::default();
    }
    if let Some(palette) = &model.palette {
        clicks = ClickMap::default();
        let rows = super::palette_view::render(frame, palette);
        clicks.add_list(rows.area, rows);
    }
    clicks
}

/// Key hints for the current screen, most important first.
pub fn hints(model: &TuiModel) -> Vec<(&'static str, &'static str)> {
    if model.palette.is_some() {
        return PALETTE_HINTS.to_vec();
    }
    match model.screen {
        Screen::Home if model.list.searching => SEARCH_HINTS.to_vec(),
        Screen::Home if model.opening.is_some() => OPENING_HINTS.to_vec(),
        Screen::Home => home_view::hints(&model.list),
        Screen::MfaInput => MFA_HINTS.to_vec(),
        Screen::Assuming(_) => ASSUMING_HINTS.to_vec(),
        Screen::Success(_) => SUCCESS_HINTS.to_vec(),
        Screen::Error(_) => ERROR_HINTS.to_vec(),
        Screen::Help | Screen::Explanation(_) => HELP_HINTS.to_vec(),
        Screen::AddProvider(ref dialog) => add_provider_view::hints(dialog).to_vec(),
        Screen::ConnectAws(ref dialog) => connect_aws_view::hints(dialog).to_vec(),
    }
}

fn header(model: &TuiModel) -> Header<'static> {
    let profile = model.list.selected_row().and_then(HomeRow::aws_profile);
    let time_left = profile.and_then(|profile| {
        let label = if profile.auth.sso().is_some() {
            "SSO"
        } else {
            "MFA"
        };
        let expires_at = profile.session_expires_at?;
        Some(describe_time_left(label, expires_at, model.now))
    });
    let ended = model.next_screen.as_ref().map(|screen| match screen {
        Screen::MfaInput => "The console needs an MFA code".to_owned(),
        _ => "Failed: Esc shows why".to_owned(),
    });
    let subtitle = model.notice.clone().or(ended).unwrap_or_else(|| {
        model.opening.as_ref().map_or_else(
            || APP_SUBTITLE.to_string(),
            |opening| {
                format!(
                    "Opening console…{}  {}",
                    waited(opening.started, model.now),
                    opening.profile
                )
            },
        )
    });
    Header::new(APP_TITLE, subtitle)
        .time_left(time_left)
        .badges([
            Badge {
                label: "readonly",
                on: model.mode.readonly,
            },
            Badge {
                label: "auto-open",
                on: model.mode.console_launch,
            },
        ])
}

fn modal(model: &TuiModel) -> Option<Modal<'static>> {
    let modal = match &model.screen {
        Screen::Home | Screen::AddProvider(_) | Screen::ConnectAws(_) => return None,
        Screen::MfaInput => {
            let typed = model.mfa_input.value.len().min(MFA_CODE_LEN);
            let code = format!("{}{}", "*".repeat(typed), "_".repeat(MFA_CODE_LEN - typed));
            let mut body = vec![
                entry("Profile", model.mfa_input.profile.clone()),
                entry("Device", model.mfa_input.serial.clone()),
                Line::default(),
            ];
            match model.mfa_input.why {
                CodeAsked::NoSession => {}
                CodeAsked::CodeRejected => body.push(Line::from(CODE_REJECTED)),
                CodeAsked::RoleDenied => body.extend([
                    Line::from("AWS denied this role to the cached MFA session."),
                    Line::from("A new session helps if the role asks for a recent one."),
                ]),
            }
            body.push(entry("Code", code));
            Modal {
                title: "MFA code",
                tone: Tone::Warning,
                body,
            }
        }
        Screen::Assuming(assuming) => Modal {
            title: "Assuming role",
            tone: Tone::Info,
            body: vec![Line::from(format!(
                "{} {}{}…{}",
                if assuming.granted.is_some() {
                    "Opening the console for"
                } else {
                    "Assuming the role of"
                },
                assuming.profile,
                if assuming.readonly { ", read-only" } else { "" },
                waited(assuming.started, model.now)
            ))],
        },
        Screen::Success(success) => Modal {
            title: "Success",
            tone: Tone::Success,
            body: vec![
                entry("Profile", success.profile.clone()),
                entry("Access key", success.access_key_id.clone()),
                Line::default(),
                Line::from("Credentials are ready for the shell."),
            ],
        },
        Screen::Error(error) => {
            let mut body = failure::body(&error.message);
            if let Some(fallback) = error.console_fallback {
                body.extend([
                    Line::default(),
                    Line::from("For a URL to open yourself, run in a terminal:"),
                    Line::from(if fallback.readonly {
                        "kurama console <PROFILE> --readonly --no-browser"
                    } else {
                        "kurama console <PROFILE> --no-browser"
                    }),
                ]);
                if fallback.exported {
                    body.push(Line::from("Credentials are ready for the shell."));
                }
            }
            Modal {
                title: "Error",
                tone: Tone::Danger,
                body,
            }
        }
        Screen::Explanation(why) => Modal {
            title: "Next",
            tone: Tone::Info,
            body: why
                .lines()
                .map(|line| Line::from(line.to_owned()))
                .collect(),
        },
        Screen::Help => {
            let tabs: Vec<&str> = Tab::every().map(Tab::label).collect();
            help(&[
                ("↑↓ or j/k", "move through the list"),
                ("Enter", "use or connect the selected row"),
                ("/", "search the list"),
                (
                    &format!("0-{} or Tab", tabs.len() - 1),
                    &format!("switch tabs: {}", tabs.join(" ")),
                ),
                ("Ctrl-K or :", "find and run anything: console dev"),
                ("a", "connect AWS or an API, or more of one"),
                ("o", "AWS: open the console and keep browsing"),
                ("s", "AWS: browse S3 as the selected profile"),
                ("r", "AWS: toggle readonly mode"),
                ("c", "AWS: toggle opening the console on Enter"),
                ("* and +", "used by this shell; not connected yet"),
                ("? or F1", "show this help"),
            ])
        }
    };
    Some(modal)
}

fn entry(label: &'static str, value: String) -> Line<'static> {
    Line::from(vec![
        Span::styled(format!("{label:<12}"), theme::label()),
        Span::raw(value),
    ])
}

#[cfg(test)]
#[path = "view_snapshot_tests.rs"]
mod snapshot_tests;
