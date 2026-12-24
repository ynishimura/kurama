//! Pure TUI rendering for the TEA model.
//!
//! The home screen is header, a row of tabs (AWS / Auth / API / DB / Data),
//! the tab's table, its detail pane (on terminals at least 100 columns wide)
//! and one row of key hints; every other screen is a modal drawn on top of
//! it. Regions come from `layout`, widgets from
//! `components`, colors from `theme`: this file only decides what to show.

use strum::VariantArray;

use ratatui::Frame;
use ratatui::text::{Line, Span};
use unicode_width::UnicodeWidthStr;

use super::add_provider_view;
use super::messages::CodeAsked;
use super::provider_offers::OFFER_VERB;
use super::sources::{Enter, SourceList, Tab};
use super::update::{MFA_CODE_LEN, Screen, TuiModel};
use crate::domain::functions::profile_status::describe_time_left;
use crate::domain::types::Timestamp;
use crate::shell::mfa_prompt::CODE_REJECTED;
use crate::shell::tui::clicks::{ClickMap, ClickTarget, ListRows};
use crate::shell::tui::components::{
    Badge, DetailPane, Header, KeyHints, KeyValues, MOUSE_HELP, Modal, PROFILE_COLUMNS,
    ProfileTable, TableRow, Tabs, fit,
};
use crate::shell::tui::failure;
use crate::shell::tui::layout::{HomeLayout, home_tabs_layout};
use crate::shell::tui::theme::{self, Tone};

pub const APP_TITLE: &str = "鞍馬 kurama";
pub const APP_SUBTITLE: &str = "AWS credential switcher";
const PROFILES_TITLE: &str = "Profiles";
const DETAILS_TITLE: &str = "Details";

const SOURCE_COLUMNS: [&str; 2] = ["NAME", "STATE"];
const OFFER_COLUMNS: [&str; 2] = ["PROVIDER", "CONNECTS"];
/// Width of the detail pane's labels on the source tabs (`AWS profile`).
const SOURCE_LABEL_WIDTH: usize = 12;

// Priority order: a narrow terminal drops the last hints first.
const HOME_HINTS: [(&str, &str); 11] = [
    ("↑↓", "move"),
    ("Enter", "assume"),
    ("o", "console"),
    ("s", "S3"),
    ("q", "quit"),
    ("/", "search"),
    ("^K", "go to"),
    ("?", "help"),
    ("r", "readonly"),
    ("c", "auto-open"),
    ("Tab", "next tab"),
];
// A search Enter kept: clearing and editing it come before the rest, so a
// compact terminal still shows them.
const FILTERED_HINTS: [(&str, &str); 12] = [
    ("↑↓", "move"),
    ("Enter", "assume"),
    ("Esc", "clear"),
    ("/", "edit"),
    ("o", "console"),
    ("s", "S3"),
    ("q", "quit"),
    ("^K", "go to"),
    ("?", "help"),
    ("r", "readonly"),
    ("c", "auto-open"),
    ("Tab", "next tab"),
];
const AUTH_HINTS: [(&str, &str); 6] = provider_hints(Tab::Auth.enter_verb());
const API_HINTS: [(&str, &str); 6] = provider_hints(Tab::Api.enter_verb());
// A row Enter has nothing to run for.
const NO_LOGIN_HINTS: [(&str, &str); 6] = provider_hints("why no login");
const NO_EXPLORER_HINTS: [(&str, &str); 6] = provider_hints("how to call it");
const OFFER_HINTS: [(&str, &str); 5] = source_hints(OFFER_VERB);
/// A database, a data file and a bucket open in an explorer.
const OPEN_HINTS: [(&str, &str); 5] = source_hints(Tab::Db.enter_verb());

const fn source_hints(enter: &'static str) -> [(&'static str, &'static str); 5] {
    [
        ("↑↓", "move"),
        ("Enter", enter),
        ("q", "quit"),
        ("Tab", "next tab"),
        ("?", "help"),
    ]
}
/// The tabs where `a` adds a provider next to the ones configured.
const fn provider_hints(enter: &'static str) -> [(&'static str, &'static str); 6] {
    let [move_row, enter, quit, next_tab, help] = source_hints(enter);
    [move_row, enter, ("a", "add provider"), quit, next_tab, help]
}
/// A tab without a row has nothing for Enter to act on.
const EMPTY_TAB_HINTS: [(&str, &str); 4] = [
    ("Tab", "next tab"),
    ("^K", "go to"),
    ("?", "help"),
    ("q", "quit"),
];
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
const EXPLANATION_HINTS: [(&str, &str); 2] = [("Enter", "close"), ("Esc", "close")];
const ERROR_HINTS: [(&str, &str); 1] = [("Enter", "back")];
const SUCCESS_HINTS: [(&str, &str); 2] = [("Enter", "exit"), ("Esc", "back")];
const ASSUMING_HINTS: [(&str, &str); 1] = [("Esc", "stop")];
/// While a console opens beside the list.
const OPENING_SOURCE_HINTS: [(&str, &str); 6] = [
    ("Esc", "stop"),
    ("↑↓", "move"),
    ("Tab", "next tab"),
    ("^K", "go to"),
    ("q", "quit"),
    ("?", "help"),
];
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
    let labels: Vec<&str> = Tab::VARIANTS.iter().map(|tab| tab.label()).collect();
    let selected = Tab::VARIANTS.iter().position(|tab| *tab == model.tab);
    let tab_row = Tabs::new(&labels, selected.unwrap_or(0));
    for (index, tab) in tab_row.areas(tabs).into_iter().enumerate() {
        clicks.add(tab, ClickTarget::Tab(index));
    }
    frame.render_widget(tab_row, tabs);
    let rows = match model.sources.list(model.tab) {
        None => render_profiles(frame, model, &layout),
        Some(list) => render_sources(frame, model, list, &layout),
    };
    clicks.add_list(layout.list, rows);
    frame.render_widget(KeyHints::new(hints(model)), layout.footer);
    if let Screen::AddProvider(dialog) = &model.screen {
        clicks = add_provider_view::render(frame, dialog);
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

fn render_profiles(frame: &mut Frame, model: &TuiModel, layout: &HomeLayout) -> ListRows {
    let title = profiles_title(model, layout.list.width as usize);
    let empty_message = empty_message(model);
    let rows = ProfileTable {
        title: &title,
        columns: PROFILE_COLUMNS,
        rows: model
            .profiles
            .filtered_profiles
            .iter()
            .map(TableRow::from)
            .collect(),
        selected: model.profiles.selected_index,
        first: model.profiles.first,
        loading: model.profiles.loading,
        empty_message: &empty_message,
    }
    .render(frame, layout.list);
    if let Some(area) = layout.detail {
        DetailPane {
            title: DETAILS_TITLE,
            row: model.selected_row(),
        }
        .render(frame, area);
    }
    rows
}

/// A source tab: its rows with the facts `kurama status` reports, and the
/// selected row's details with what Enter does.
fn render_sources(
    frame: &mut Frame,
    model: &TuiModel,
    list: &SourceList,
    layout: &HomeLayout,
) -> ListRows {
    // An empty tab says what to do about it, never only what is missing; a
    // command has its own line, so that it is never split.
    let (title, empty_message) = match model.tab {
        // Never empty: see `provider_offers`.
        Tab::Auth | Tab::Api if list.offers_providers() => ("Providers you can connect", ""),
        Tab::Auth => ("Auth sources", ""),
        Tab::Api => ("APIs", ""),
        Tab::Db => (
            "Databases",
            "No databases yet. SQLite files are listed when kurama starts in their \
             directory, or open one:\n\n  kurama db ./app.sqlite",
        ),
        Tab::S3 => (
            "S3 connections",
            "No S3 connections yet. On the AWS tab, s opens S3 with the selected profile, \
             or:\n\n  kurama s3 --aws-profile PROFILE s3://bucket",
        ),
        Tab::Aws | Tab::Data => (
            "Data",
            "No data files here. CSV, JSONL and Parquet files are listed when kurama \
             starts in their directory, or open one:\n\n  kurama data ./orders.csv --explore",
        ),
    };
    let more = if list.more { "+" } else { "" };
    let title = format!("{title} ({}{more})", list.rows.len());
    let rows = ProfileTable {
        title: &title,
        columns: if list.offers_providers() {
            OFFER_COLUMNS
        } else {
            SOURCE_COLUMNS
        },
        rows: list
            .rows
            .iter()
            .map(|row| TableRow {
                active: row.active,
                kind: row.kind,
                name: &row.name,
                state: &row.state,
            })
            .collect(),
        selected: list.selected,
        first: list.first,
        loading: model.profiles.loading,
        empty_message,
    }
    .render(frame, layout.list);
    let Some(area) = layout.detail else {
        return rows;
    };
    let entries = match list.rows.get(list.selected) {
        Some(row) => row
            .details
            .iter()
            .map(|(label, value)| (label.to_string(), Span::raw(value.as_str())))
            .chain([
                (String::new(), Span::raw("")),
                (
                    "Next".to_string(),
                    Span::styled(row.next.as_str(), theme::hint()),
                ),
            ])
            .collect(),
        None => Vec::new(),
    };
    KeyValues {
        title: DETAILS_TITLE,
        label_width: SOURCE_LABEL_WIDTH,
        entries,
    }
    .render(frame, area);
    rows
}

/// Key hints for the current screen, most important first.
pub fn hints(model: &TuiModel) -> &'static [(&'static str, &'static str)] {
    if model.palette.is_some() {
        return &PALETTE_HINTS;
    }
    match model.screen {
        Screen::ProfileList if model.searching => &SEARCH_HINTS,
        Screen::ProfileList if model.opening.is_some() && model.tab == Tab::Aws => &OPENING_HINTS,
        Screen::ProfileList if model.opening.is_some() => &OPENING_SOURCE_HINTS,
        Screen::ProfileList if model.tab == Tab::Aws && !model.search_query.is_empty() => {
            &FILTERED_HINTS
        }
        Screen::ProfileList if tab_is_empty(model) => &EMPTY_TAB_HINTS,
        Screen::ProfileList => match (model.tab, selected_enter(model)) {
            (Tab::Aws, _) => &HOME_HINTS,
            (_, Some(Enter::Add(_))) => &OFFER_HINTS,
            (Tab::Auth, Some(Enter::Explain(_))) => &NO_LOGIN_HINTS,
            (Tab::Auth, _) => &AUTH_HINTS,
            (Tab::Api, Some(Enter::Explain(_))) => &NO_EXPLORER_HINTS,
            (Tab::Api, _) => &API_HINTS,
            (Tab::Db | Tab::Data | Tab::S3, _) => &OPEN_HINTS,
        },
        Screen::MfaInput => &MFA_HINTS,
        Screen::Assuming(_) => &ASSUMING_HINTS,
        Screen::Success(_) => &SUCCESS_HINTS,
        Screen::Error(_) => &ERROR_HINTS,
        Screen::Help => &HELP_HINTS,
        Screen::Explanation(_) => &EXPLANATION_HINTS,
        Screen::AddProvider(ref dialog) => add_provider_view::hints(dialog),
    }
}

fn selected_enter(model: &TuiModel) -> Option<&Enter> {
    let list = model.sources.list(model.tab)?;
    Some(&list.rows.get(list.selected)?.enter)
}

/// How long a request has run, once that is a second or more.
fn waited(started: Timestamp, now: Timestamp) -> String {
    match (now - started).num_seconds() {
        seconds @ 1.. => format!(" {seconds} s"),
        _ => String::new(),
    }
}

fn tab_is_empty(model: &TuiModel) -> bool {
    // Nothing is known to be missing yet, and the footer must not blink.
    if model.profiles.loading {
        return false;
    }
    match model.sources.list(model.tab) {
        Some(list) => list.rows.is_empty(),
        None => model.profiles.all_profiles.is_empty(),
    }
}

fn header(model: &TuiModel) -> Header<'static> {
    let time_left = model
        .selected_row()
        .filter(|_| model.tab == Tab::Aws)
        .and_then(|row| row.session_expires_at)
        .map(|expires_at| describe_time_left("MFA", expires_at, model.now));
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

fn profiles_title(model: &TuiModel, width: usize) -> String {
    let total = model.profiles.all_profiles.len();
    if model.profiles.loading {
        PROFILES_TITLE.to_string()
    } else if model.searching || !model.search_query.is_empty() {
        let prefix = format!(
            "{PROFILES_TITLE} {}/{total}  /",
            model.profiles.filtered_profiles.len()
        );
        let available = width.saturating_sub(prefix.width() + 4);
        let query = if model.searching {
            let (before, after) = model.search_query.visible_parts(available);
            format!("{before}_{after}")
        } else {
            fit(model.search_query.as_str(), available)
        };
        format!("{prefix}{query}")
    } else {
        format!("{PROFILES_TITLE} ({total})")
    }
}

fn empty_message(model: &TuiModel) -> String {
    if model.search_query.is_empty() {
        "No AWS profiles yet. The other tabs work without one: Auth and API list the \
         providers you can connect. To add a profile, store your access keys:\n\n  aws configure\n\nand name the role to assume in \
         ~/.aws/config:\n\n  [profile dev]\n  role_arn = arn:aws:iam::<account>:role/<role>\n  \
         source_profile = default"
            .to_string()
    } else {
        format!(
            "No profile matches \"{}\". Esc clears the search.",
            model.search_query.as_str()
        )
    }
}

fn modal(model: &TuiModel) -> Option<Modal<'static>> {
    let modal = match &model.screen {
        Screen::ProfileList | Screen::AddProvider(_) => return None,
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
        Screen::Help => Modal {
            title: "Help",
            tone: Tone::Info,
            body: [
                ("↑↓ or j/k", "move through profiles"),
                ("Enter", "assume the selected role"),
                ("/", "search profiles"),
                ("1-6 or Tab", "switch tabs: AWS Auth API DB Data S3"),
                ("Ctrl-K or :", "find and run anything: console dev"),
                ("r", "toggle readonly mode"),
                ("o", "open console and keep browsing"),
                ("s", "browse S3 as the selected profile"),
                ("c", "toggle console launch on Enter"),
                ("a", "add a provider, on the Auth and API tabs"),
                ("? or F1", "show this help"),
                ("q or Ctrl-C", "quit"),
            ]
            .into_iter()
            .chain(MOUSE_HELP)
            .map(|(key, action)| {
                Line::from(vec![
                    Span::styled(format!("{key:<13}"), theme::key()),
                    Span::raw(action),
                ])
            })
            .collect(),
        },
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
mod tests {
    use super::*;
    use crate::domain::types::TimeDelta;

    /// Not the difference of two clock readings cut to seconds: that says
    /// `1 s` a moment after a request that started just before the second.
    #[test]
    fn a_request_has_waited_a_second_once_a_whole_one_has_passed() {
        let started = Timestamp::from_timestamp(100, 900_000_000).unwrap();
        let after =
            |millis: i64| waited(started, started + TimeDelta::microseconds(millis * 1_000));
        assert_eq!(after(999), "");
        assert_eq!(after(1_000), " 1 s");
        assert_eq!(after(61_500), " 61 s");
    }
}

#[cfg(test)]
#[path = "view_snapshot_tests.rs"]
mod snapshot_tests;
