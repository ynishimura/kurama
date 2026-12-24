//! The home screen's list: its title, its rows, the details of the selected
//! one and the keys that act on it. Pure.

use ratatui::Frame;
use ratatui::text::Span;
use unicode_width::UnicodeWidthStr;

use super::home_list::{HomeList, Tab};
use super::rows::{AwsProfile, HomeRow, Kind};
use crate::shell::tui::clicks::ListRows;
use crate::shell::tui::components::{HomeTable, KeyValues, fit};
use crate::shell::tui::layout::HomeLayout;
use crate::shell::tui::theme::{self, Tone};

const DETAILS_TITLE: &str = "Details";
/// Width of the detail pane's labels (`AWS profile`, `External ID`).
const LABEL_WIDTH: usize = 12;

/// Draw the list and the details; says where the rows are.
pub fn render(frame: &mut Frame, list: &HomeList, layout: &HomeLayout) -> ListRows {
    let rows = HomeTable {
        title: &title(list, layout.list.width as usize),
        rows: list.shown(),
        selected: list.selected_index(),
        first: list.first,
        loading: list.loading,
        empty_message: &empty_message(list),
    }
    .render(frame, layout.list);
    if let Some(area) = layout.detail {
        KeyValues {
            title: DETAILS_TITLE,
            label_width: LABEL_WIDTH,
            entries: list.selected_row().map(details).unwrap_or_default(),
        }
        .render(frame, area);
    }
    rows
}

fn details(row: &HomeRow) -> Vec<(String, Span<'_>)> {
    let entry = |(label, value): &'_ (&'static str, String)| {
        let style = match *label {
            _ if value == theme::NONE_TEXT => theme::absent(),
            "Session" | "Token" => theme::session_style(value),
            "Shell" if row.active => theme::selection(),
            "Shell" => theme::absent(),
            _ => theme::plain(),
        };
        (label.to_string(), Span::styled(value.clone(), style))
    };
    let next = if row.needs_person {
        Tone::Warning.style()
    } else {
        theme::hint()
    };
    let mut entries: Vec<_> = row.details.iter().map(entry).collect();
    entries.push((String::new(), Span::raw("")));
    entries.push(("Next".into(), Span::styled(row.next.as_str(), next)));
    entries
}

/// What is listed and how many, of what there is and of what can be connected.
fn title(list: &HomeList, width: usize) -> String {
    let what = match list.tab {
        Tab::All => "What you can use",
        Tab::Only(Kind::Aws) => "AWS profiles",
        Tab::Only(Kind::Auth) => "Auth sources",
        Tab::Only(Kind::Api) => "APIs",
        Tab::Only(Kind::Db) => "Databases",
        Tab::Only(Kind::Data) => "Data",
        Tab::Only(Kind::S3) => "S3 connections",
        Tab::Only(Kind::App) => "Apps",
    };
    if list.loading {
        return what.to_owned();
    }
    if list.searching || !list.search.is_empty() {
        let (shown, all) = (list.shown().len(), list.of_tab().count());
        let found = format!("Found {shown} of {all}  /");
        let available = width.saturating_sub(found.width() + 4);
        let query = if list.searching {
            let (before, after) = list.search.visible_parts(available);
            format!("{before}_{after}")
        } else {
            fit(list.search.as_str(), available)
        };
        return found + &query;
    }
    let to_connect = list.of_tab().filter(|row| row.connects()).count();
    let there = list.of_tab().count() - to_connect;
    if list.tab == Tab::All && there == 0 {
        return "Nothing is connected yet. Choose one, then Enter".to_owned();
    }
    let has_more = match list.tab {
        Tab::All => !list.more.is_empty(),
        Tab::Only(kind) => list.more.contains(&kind),
    };
    let more = if has_more { "+" } else { "" };
    let connect = match to_connect {
        0 => String::new(),
        count => format!("  + {count} to connect"),
    };
    format!("{what} ({there}{more}){connect}")
}

/// Says what to do about it, never only what is missing; a command has its
/// own line, so that it is never split.
fn empty_message(list: &HomeList) -> String {
    if !list.search.is_empty() {
        let query = list.search.as_str();
        return format!("Nothing here matches \"{query}\". Esc clears the search.");
    }
    match list.tab {
        // Each has a row for what is not connected yet, or for what is.
        Tab::All | Tab::Only(Kind::Aws | Kind::Api | Kind::App) => "",
        Tab::Only(Kind::Auth) => {
            "No sources yet. Each provider you connect brings one: a lists them."
        }
        Tab::Only(Kind::Db) => {
            "No databases yet. SQLite files are listed when kurama starts in their directory, \
             or open one:\n\n  kurama db ./app.sqlite"
        }
        Tab::Only(Kind::Data) => {
            "No data files here. CSV, JSONL and Parquet files are listed when kurama starts in \
             their directory, or open one:\n\n  kurama data ./orders.csv --explore"
        }
        Tab::Only(Kind::S3) => {
            "No S3 connections yet. s on an AWS profile opens S3 with its role, or:\n\n  \
             kurama s3 --aws-profile PROFILE s3://bucket"
        }
    }
    .to_owned()
}

/// The keys of the list as it is, most important first: a narrow terminal
/// drops the last ones.
pub fn hints(list: &HomeList) -> Vec<(&'static str, &'static str)> {
    let mut hints = Vec::new();
    let row = list.selected_row();
    let profile = row.and_then(HomeRow::aws_profile);
    if let Some(row) = row {
        hints.extend([("↑↓", "move"), ("Enter", row.verb)]);
    }
    let is_narrowed = !list.search.is_empty();
    if is_narrowed {
        hints.extend([("Esc", "clear"), ("/", "edit")]);
    }
    if let Some(profile) = profile {
        hints.extend(profile.opens_the_console().then_some(("o", "console")));
        hints.push(("s", "S3"));
    }
    hints.push(("q", "quit"));
    if !is_narrowed {
        hints.push(("/", "search"));
    }
    hints.extend([("^K", "go to"), ("?", "help")]);
    if profile.is_some_and(AwsProfile::opens_the_console) {
        hints.extend([("r", "readonly"), ("c", "auto-open")]);
    }
    hints.extend([("a", "connect more"), ("Tab", "next tab")]);
    hints
}
