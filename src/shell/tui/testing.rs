//! Test support for the TUI views: render a model into a buffer or text,
//! fixtures for every screen state, plain-text snapshot files and the
//! semantic checks of the UI contract.
//!
//! Snapshots live in `tests/tui_snapshots/<name>.txt`. A mismatch writes
//! `<name>.txt.new` next to the file and fails; run the test with
//! `KURAMA_UPDATE_SNAPSHOTS=1` to accept, after reading the diff.

use std::path::PathBuf;

use ratatui::Frame;
use ratatui::backend::TestBackend;
use ratatui::buffer::{Buffer, Cell};
use ratatui::style::{Color, Style};
use unicode_width::UnicodeWidthStr;

use super::tea::home_list::Tab;
use super::tea::update::{ErrorModel, MfaInputModel, Screen, SuccessModel, TuiModel};
use super::tea::view::{hints, render};
use super::theme::{self, Tone};
use crate::domain::types::asked_ai::{AskedAi, ModelPlace, OllamaModel};

/// A model in Ollama, for the box of a question to an AI.
pub fn ollama(name: &str, context: usize, place: ModelPlace) -> AskedAi {
    AskedAi::Ollama(OllamaModel {
        name: name.into(),
        address: "http://127.0.0.1:11434".into(),
        place,
        context,
    })
}

pub fn claude_code() -> AskedAi {
    AskedAi::ClaudeCode("/opt/bin/claude".into())
}

pub fn codex() -> AskedAi {
    AskedAi::Codex("/opt/bin/codex".into())
}

/// The terminal sizes every screen is verified at.
pub const SIZES: [(u16, u16); 4] = [(80, 24), (100, 30), (120, 40), (160, 50)];

/// Draw with `draw` on a `width` x `height` test terminal.
pub fn render_frame<R>(width: u16, height: u16, draw: impl FnOnce(&mut Frame) -> R) -> Buffer {
    let mut terminal = ratatui::Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal
        .draw(|frame| {
            draw(frame);
        })
        .unwrap();
    terminal.backend().buffer().clone()
}

/// The screen `draw` produces, as lines of text (see `buffer_lines`).
pub fn render_lines<R>(width: u16, height: u16, draw: impl FnOnce(&mut Frame) -> R) -> Vec<String> {
    buffer_lines(&render_frame(width, height, draw))
}

pub fn render_buffer(model: &TuiModel, width: u16, height: u16) -> Buffer {
    render_frame(width, height, |frame| render(frame, model))
}

/// The buffer as lines of text, trailing spaces removed. A full-width
/// character occupies two cells; the second cell is skipped so the text has
/// the same shape as the terminal.
pub fn buffer_lines(buffer: &Buffer) -> Vec<String> {
    let area = buffer.area;
    (0..area.height)
        .map(|y| {
            let mut line = String::new();
            let mut x = 0;
            while x < area.width {
                let symbol = buffer[(area.x + x, area.y + y)].symbol();
                line.push_str(symbol);
                x += symbol.width().max(1) as u16;
            }
            line.trim_end().to_string()
        })
        .collect()
}

pub fn buffer_text(buffer: &Buffer) -> String {
    buffer_lines(buffer).join("\n")
}

/// Display column of the first `needle` in a `buffer_lines` row: one
/// character per cell, so the width of the text before it is its column.
pub fn column_of(line: &str, needle: &str) -> Option<usize> {
    line.find(needle).map(|index| line[..index].width())
}

/// Whether the cell is drawn in `style`. A style leaves colors unset where
/// the buffer holds `Reset`.
pub fn has_style(cell: &Cell, style: Style) -> bool {
    cell.fg == style.fg.unwrap_or(Color::Reset)
        && cell.bg == style.bg.unwrap_or(Color::Reset)
        && cell.modifier == style.add_modifier
}

pub fn snapshot_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/tui_snapshots")
}

/// `None` when `actual` matches `tests/tui_snapshots/<name>.txt`, otherwise
/// a description of the difference; the new rendering is written to
/// `<name>.txt.new` (or to the snapshot itself with `KURAMA_UPDATE_SNAPSHOTS=1`).
pub fn snapshot_mismatch(name: &str, actual: &str) -> Option<String> {
    let dir = snapshot_dir();
    let path = dir.join(format!("{name}.txt"));
    let expected = std::fs::read_to_string(&path).ok();
    let actual_file = format!("{actual}\n");
    if expected.as_deref() == Some(actual_file.as_str()) {
        let _ = std::fs::remove_file(path.with_extension("txt.new"));
        return None;
    }
    std::fs::create_dir_all(&dir).unwrap();
    if std::env::var_os("KURAMA_UPDATE_SNAPSHOTS").is_some() {
        std::fs::write(&path, &actual_file).unwrap();
        let _ = std::fs::remove_file(path.with_extension("txt.new"));
        return None;
    }
    let new_path = path.with_extension("txt.new");
    std::fs::write(&new_path, &actual_file).unwrap();
    let mut message = match &expected {
        None => format!("new snapshot {name}: review {}", new_path.display()),
        Some(_) => format!(
            "snapshot {name} changed: compare {} with {}",
            path.display(),
            new_path.display()
        ),
    };
    if let Some(expected) = expected {
        for (number, (old, new)) in expected
            .lines()
            .zip(actual_file.lines())
            .enumerate()
            .filter(|(_, (old, new))| old != new)
            .take(3)
        {
            message.push_str(&format!("\n  line {}:\n  - {old}\n  + {new}", number + 1));
        }
    }
    Some(message)
}

/// Violations of the home screen contract in a rendered buffer: the title,
/// the badges (each in its on or off style) and the primary key hint are
/// visible, the selected row is in view and highlighted, a modal fits in
/// the viewport and is drawn in its tone, the footer stays one row.
pub fn check_contract(model: &TuiModel, buffer: &Buffer) -> Vec<String> {
    let lines = buffer_lines(buffer);
    let width = buffer.area.width as usize;
    let height = lines.len();
    let mut violations = Vec::new();

    if !lines[0].contains(super::tea::view::APP_TITLE) {
        violations.push(format!(
            "header row does not show the title: {:?}",
            lines[0]
        ));
    }
    if width >= 60 {
        let badges = [
            ("readonly", model.mode.readonly),
            ("auto-open", model.mode.console_launch),
        ];
        for (label, on) in badges {
            let expected = if on {
                theme::badge_on()
            } else {
                theme::badge_off()
            };
            match column_of(&lines[0], label) {
                None => violations.push(format!(
                    "header row does not show the {label} badge: {:?}",
                    lines[0]
                )),
                Some(x) if !has_style(cell(buffer, x, 0), expected) => violations.push(format!(
                    "the {label} badge is {} but not drawn in that style: {:?}",
                    if on { "on" } else { "off" },
                    cell(buffer, x, 0).style()
                )),
                Some(_) => {}
            }
        }
    }
    if width >= 60 && height >= 3 {
        violations.extend(tab_violations(model, buffer, &lines[1]));
    }
    let footer = &lines[height - 1];
    if let Some((key, action)) = hints(model).first()
        && !footer.contains(&format!("{key} {action}"))
    {
        violations.push(format!(
            "footer lacks the primary hint {key} {action}: {footer:?}"
        ));
    }
    if height >= 4 && !lines[height - 2].contains(theme::BORDER.bottom_left) {
        violations.push(format!(
            "row above the footer is not a panel bottom border: {:?}",
            lines[height - 2]
        ));
    }

    if let Some((title, tone)) = modal_title(model) {
        violations.extend(modal_violations(buffer, &lines, &title, tone));
    } else if let Some(row) = model.list.selected_row() {
        violations.extend(selection_violations(buffer, &lines, &row.id.name));
    }
    violations
}

/// The tab row names every tab and draws the one on screen selected.
fn tab_violations(model: &TuiModel, buffer: &Buffer, line: &str) -> Vec<String> {
    let mut violations = Vec::new();
    for (index, tab) in Tab::every().enumerate() {
        let label = format!("{index} {}", tab.label());
        let selected = tab == model.list.tab;
        match column_of(line, &label) {
            None => violations.push(format!("tab row does not show {label:?}: {line:?}")),
            Some(x) if selected != has_style(cell(buffer, x, 1), theme::selection()) => violations
                .push(format!(
                    "tab {label:?} is {} but drawn as {:?}",
                    if selected {
                        "on screen"
                    } else {
                        "not on screen"
                    },
                    cell(buffer, x, 1).style()
                )),
            Some(_) => {}
        }
    }
    violations
}

pub fn cell(buffer: &Buffer, x: usize, y: usize) -> &Cell {
    &buffer[(buffer.area.x + x as u16, buffer.area.y + y as u16)]
}

/// The selected row shows the marker and the name (or its cut
/// prefix), and the marker is drawn in the selection style.
pub fn selection_violations(buffer: &Buffer, lines: &[String], name: &str) -> Vec<String> {
    let marker = theme::SELECTION_MARKER.trim();
    let shows_name = |line: &str| {
        line.contains(name)
            || line
                .split_whitespace()
                .any(|word| word.ends_with('…') && name.starts_with(word.trim_end_matches('…')))
    };
    let Some(y) = lines
        .iter()
        .position(|line| line.contains(marker) && shows_name(line))
    else {
        return vec![format!(
            "selected row {name:?} is not marked with {marker} on any row"
        )];
    };
    let x = column_of(&lines[y], marker).unwrap();
    let marker_cell = cell(buffer, x, y);
    if !has_style(marker_cell, theme::selection()) {
        return vec![format!(
            "selection marker at ({x}, {y}) is not drawn in theme::selection(): {:?}",
            marker_cell.style()
        )];
    }
    Vec::new()
}

/// Title and tone of the modal the screen shows, if any.
fn modal_title(model: &TuiModel) -> Option<(String, Tone)> {
    use crate::shell::tui::tea::{
        add_provider, add_provider_view, connect_aws, connect_aws_view, palette_view,
    };
    if model.palette.is_some() {
        return Some((palette_view::TITLE.into(), Tone::Info));
    }
    let (title, tone) = match &model.screen {
        Screen::Home => return None,
        Screen::AddProvider(dialog) => {
            let failed = matches!(dialog.step, add_provider::Step::Failed(_));
            let tone = if failed { Tone::Danger } else { Tone::Info };
            return Some((add_provider_view::title(dialog), tone));
        }
        Screen::ConnectAws(dialog) => match dialog.step {
            connect_aws::Step::Failed(_) => (connect_aws_view::TITLE, Tone::Danger),
            _ => (connect_aws_view::TITLE, Tone::Info),
        },
        Screen::MfaInput => ("MFA code", Tone::Warning),
        Screen::Assuming(_) => ("Assuming role", Tone::Info),
        Screen::Success(_) => ("Success", Tone::Success),
        Screen::Error(_) => ("Error", Tone::Danger),
        Screen::Help => ("Help", Tone::Info),
        Screen::Explanation(_) => ("Next", Tone::Info),
    };
    Some((title.into(), tone))
}

/// The modal's top border carries its title and both corners, its bottom
/// border has both corners in the same columns (anything else means the box
/// was clipped by the viewport), and the border is drawn in the modal's tone.
pub fn modal_violations(buffer: &Buffer, lines: &[String], title: &str, tone: Tone) -> Vec<String> {
    let marker = format!("{} {title} ", theme::BORDER.top_left);
    let Some(top) = lines.iter().position(|line| line.contains(&marker)) else {
        return vec![format!("no row shows the modal title {marker:?}")];
    };
    let top_line = &lines[top];
    let left_index = top_line.find(&marker).unwrap();
    let left = top_line[..left_index].width();
    let after = &top_line[left_index + theme::BORDER.top_left.len()..];
    let Some(right_index) = after.find(theme::BORDER.top_right) else {
        return vec![format!("modal top border is clipped: {top_line:?}")];
    };
    let right = left + 1 + after[..right_index].width();
    let bottom = lines[top + 1..].iter().any(|line| {
        column_of(line, theme::BORDER.bottom_left) == Some(left)
            && column_of(line, theme::BORDER.bottom_right) == Some(right)
    });
    if !bottom {
        return vec![format!(
            "modal bottom border with corners at columns {left} and {right} not found"
        )];
    }
    let corner = cell(buffer, left, top);
    if !has_style(corner, tone.style()) {
        return vec![format!(
            "modal border is not drawn in {tone:?}: {:?}",
            corner.style()
        )];
    }
    Vec::new()
}

/// Every fixture of every screen, at every one of `sizes`.
pub fn every_frame(sizes: &[(u16, u16)]) -> Vec<Buffer> {
    use crate::shell::tui::{activity, database, explorer, s3};

    fn draw<M>(
        fixtures: Vec<(&'static str, M)>,
        sizes: &[(u16, u16)],
        render: fn(&M, u16, u16) -> Buffer,
    ) -> Vec<Buffer> {
        let frames = fixtures.iter().flat_map(|(_, model)| {
            sizes
                .iter()
                .map(move |&(width, height)| render(model, width, height))
        });
        frames.collect()
    }
    [
        draw(fixtures::all(), sizes, render_buffer),
        draw(
            explorer::testing::fixtures::all(),
            sizes,
            explorer::testing::render_buffer,
        ),
        draw(
            database::testing::fixtures::all(),
            sizes,
            database::testing::render_buffer,
        ),
        draw(
            s3::testing::fixtures::all(),
            sizes,
            s3::testing::render_buffer,
        ),
        draw(
            activity::testing::fixtures::all(),
            sizes,
            activity::testing::render_buffer,
        ),
    ]
    .concat()
}

pub mod connect_aws;

/// Every home screen state the view is verified in.
pub mod fixtures {
    use super::*;
    use crate::adapters::config::Config;
    use crate::adapters::working_directory::{FoundFile, FoundFiles, WorkingDirectory};
    use crate::domain::functions::auth_status::{PastedKey, TokenLookup, TokenState, auth_status};
    use crate::domain::functions::found_file::found_kind;
    use crate::domain::functions::profile_status::{ProfileStatus, SessionState};
    use crate::domain::types::preset::find_preset;
    use crate::domain::types::request_history::HistoryEntry;
    use crate::domain::types::{
        AuthSource, ProfileAuth, SigningKeys, SsoLogin, SsoRole, TimeDelta, Timestamp,
    };
    use crate::shell::key_proof::Proof;
    use crate::shell::tui::tea::add_provider::{Asked, NOT_KEPT, PlannedProvider, start_adding};
    use crate::shell::tui::tea::messages::{CodeAsked, TuiMessage};
    use crate::shell::tui::tea::palette::{PaletteFiles, PaletteItem};
    use crate::shell::tui::tea::palette_items::PaletteTarget;
    use crate::shell::tui::tea::requests::{Assuming, Opening};
    use crate::shell::tui::tea::row_loader::{Facts, build_rows};
    use crate::shell::tui::tea::rows::{HomeRow, Kind, RowId};
    use crate::shell::tui::tea::update::tea_update;
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

    /// The clock every fixture is drawn at.
    pub fn now() -> Timestamp {
        Timestamp::from_timestamp(1_800_000_000, 0).unwrap()
    }

    /// A profile with a role, and with an MFA device where `session` is of one.
    pub fn profile(name: &str, session: SessionState) -> ProfileStatus {
        let needs_code = session == SessionState::Missing;
        let device = "arn:aws:iam::123456789012:mfa/agent";
        ProfileStatus {
            name: name.into(),
            auth: ProfileAuth::Role(format!("arn:aws:iam::123456789012:role/{name}")),
            region: Some("ap-northeast-1".into()),
            mfa_serial: (session != SessionState::NotRequired).then(|| device.into()),
            external_id: None,
            active: false,
            session,
            keys: SigningKeys::Sdk,
            needs_code,
        }
    }

    /// The row of a profile without an MFA device.
    pub fn profile_row(name: &str) -> HomeRow {
        HomeRow::from_profile(&profile(name, SessionState::NotRequired), now())
    }

    fn valid_for(minutes: i64) -> SessionState {
        SessionState::Valid {
            expires_at: now() + TimeDelta::minutes(minutes),
        }
    }

    /// The home screen with the rows that are read from `config` and `facts`.
    pub fn home(config: &str, facts: Facts) -> TuiModel {
        let mut model = TuiModel::new(false, false);
        model.now = now();
        let rows = build_rows(&Config::parse(config).unwrap(), &facts, now());
        tea_update(model, TuiMessage::RowsLoaded(rows)).model
    }

    /// The sources of `config` with a token of `signed_in` for 59 minutes, or
    /// the key a person pasted for it.
    pub fn sources(config: &str, signed_in: &str) -> Facts {
        let sources = Config::parse(config).unwrap().auth_sources();
        let status = |source: &AuthSource| {
            let lookup = match source {
                AuthSource::OAuth(client) if client.name == signed_in => {
                    Some(TokenLookup::Stored {
                        expires_at: Some(now() + TimeDelta::minutes(59)),
                        refreshable: false,
                        binding: Some(client.binding()),
                    })
                }
                _ => None,
            };
            let kept = if source.name() == signed_in {
                PastedKey::Kept
            } else {
                PastedKey::Missing
            };
            let pasted = source.pasted_noun().map(|_| kept);
            let status = auth_status(source, lookup.as_ref(), pasted, Some(signed_in), now());
            (source.name().to_owned(), status)
        };
        Facts {
            sources: sources.iter().map(status).collect(),
            ..Facts::default()
        }
    }

    fn of_profiles(profiles: Vec<ProfileStatus>) -> TuiModel {
        let facts = Facts {
            profiles,
            ..Facts::default()
        };
        home("", facts)
    }

    /// `model` with this row selected.
    pub fn at(mut model: TuiModel, kind: Kind, name: &str) -> TuiModel {
        assert!(model.list.show(&RowId::new(kind, name)), "{name}");
        model
    }

    fn press(model: TuiModel, key: impl Into<KeyEvent>) -> TuiModel {
        tea_update(model, TuiMessage::Key(key.into())).model
    }

    fn type_text(model: TuiModel, text: &str) -> TuiModel {
        text.chars()
            .fold(model, |model, c| press(model, KeyCode::Char(c)))
    }

    pub fn loading() -> TuiModel {
        TuiModel::new(false, false)
    }

    /// An API with its token and one without, one that needs no login and has
    /// no description, a source without an API, a database and two buckets.
    const EVERY_KIND: &str = "
[auth.github]
kind = 'oauth'
grant_type = 'authorization_code'
auth_url = 'https://github.com/login/oauth/authorize'
token_url = 'https://github.com/login/oauth/access_token'
client_id = 'kurama'
[api.github]
base_url = 'https://api.github.com'
openapi = 'https://raw.githubusercontent.com/github/rest-api-description/main/descriptions/api.github.com/api.github.com.json'

[auth.notes]
kind = 'oauth'
grant_type = 'authorization_code'
auth_url = 'https://notes.example.com/authorize'
token_url = 'https://notes.example.com/token'
client_id = 'kurama'
[api.notes]
base_url = 'https://notes.example.com/api'
openapi = 'https://notes.example.com/openapi.json'

[api.internal]
base_url = 'https://internal.example.com'

[auth.deploy]
kind = 'token'
token = 'op://Agent/deploy/credential'

[db.app]
engine = 'postgresql'
host = 'db.internal'
database = 'app'
username = 'app'
password = 'op://Agent/app/password'

[s3.assets]
aws_profile = 'dev'
bucket = 'example-assets'
prefix = 'reports/'
[s3.public]
aws_profile = 'ops-mfa'
region = 'us-east-1'
";

    /// Something of every kind.
    pub fn loaded() -> TuiModel {
        let facts = Facts {
            profiles: vec![
                profile("default", SessionState::NotRequired),
                profile("dev", SessionState::NotRequired),
                ProfileStatus {
                    active: true,
                    ..profile("ops-mfa", valid_for(719))
                },
                profile("sandbox-mfa", SessionState::Missing),
            ],
            found: WorkingDirectory {
                data: found_files(&[("orders.csv", 1_048_576)], false),
                descriptions: found_files(&[("openapi.yaml", 20_480)], false),
                ..WorkingDirectory::default()
            },
            ..sources(EVERY_KIND, "github")
        };
        home(EVERY_KIND, facts)
    }

    fn found_files(files: &[(&str, u64)], more: bool) -> FoundFiles {
        let found = |(name, size): &(&str, u64)| FoundFile {
            name: (*name).into(),
            path: format!("/Users/me/work/{name}").into(),
            size: *size,
            kind: found_kind(name).unwrap(),
        };
        FoundFiles {
            files: files.iter().map(found).collect(),
            more,
        }
    }

    /// `loaded` on the profile with an MFA session.
    fn on_session() -> TuiModel {
        at(loaded(), Kind::Aws, "ops-mfa")
    }

    /// The selected profile's MFA session has less than 15 minutes left.
    pub fn session_soon() -> TuiModel {
        let mut model = on_session();
        model.now = now() + TimeDelta::minutes(719 - 14);
        model
    }

    /// The selected profile's MFA session ended while the TUI was open.
    pub fn session_expired() -> TuiModel {
        let mut model = on_session();
        model.now = now() + TimeDelta::minutes(720);
        model
    }

    /// SSO profiles: the selected one's login has ended, `corp`'s lasts.
    pub fn sso() -> TuiModel {
        let of_login = |name: &str, login: SsoLogin| ProfileStatus {
            auth: ProfileAuth::Sso(SsoRole {
                account_id: Some("111122223333".into()),
                role_name: Some("Reader".into()),
            }),
            mfa_serial: None,
            keys: SigningKeys::Sso {
                profile: name.into(),
                account_id: String::new(),
                role_name: String::new(),
                portal: Default::default(),
                login,
            },
            ..profile(name, SessionState::Sso(login))
        };
        let expires_at = now() + TimeDelta::minutes(59);
        let model = of_profiles(vec![
            of_login("corp", SsoLogin::Valid { expires_at }),
            of_login("corp-legacy", SsoLogin::Expired { renewable: false }),
            profile("dev", SessionState::NotRequired),
        ]);
        at(model, Kind::Aws, "corp-legacy")
    }

    /// A profile without a role: no console opens for it.
    pub fn iam_user() -> TuiModel {
        of_profiles(vec![ProfileStatus {
            auth: ProfileAuth::IamUser,
            ..profile("default", SessionState::NotRequired)
        }])
    }

    /// A later row selected, readonly and console switched on.
    pub fn selected() -> TuiModel {
        let mut model = on_session();
        model.mode.readonly = true;
        model.mode.console_launch = true;
        model
    }

    /// Enough rows that the selected one is below the first page at 80x24.
    pub fn scrolled() -> TuiModel {
        let profiles = (1..=40).map(|index| ProfileStatus {
            active: index == 37,
            ..profile(&format!("account-{index:02}"), SessionState::NotRequired)
        });
        at(of_profiles(profiles.collect()), Kind::Aws, "account-37")
    }

    /// Of every kind: a profile and a file.
    pub fn searching() -> TuiModel {
        type_text(press(loaded(), KeyCode::Char('/')), "de")
    }

    pub fn empty() -> TuiModel {
        type_text(press(loaded(), KeyCode::Char('/')), "zzz")
    }

    /// `searching` after Enter: the filter stays, the input is closed.
    pub fn kept_filter() -> TuiModel {
        press(searching(), KeyCode::Enter)
    }

    /// `empty` after Enter: a kept filter nothing matches.
    pub fn kept_filter_empty() -> TuiModel {
        press(empty(), KeyCode::Enter)
    }

    /// What a new user sees.
    pub fn nothing_configured() -> TuiModel {
        home("", Facts::default())
    }

    pub fn error() -> TuiModel {
        let mut model = loaded();
        model.screen = Screen::Error(ErrorModel {
            message: "STS AssumeRole failed: User: arn:aws:iam::123456789012:user/agent is not authorized to perform: sts:AssumeRole on resource: arn:aws:iam::123456789012:role/Dev".into(),
            console_fallback: None,
        });
        model
    }

    /// The console was asked for and the URL opener failed.
    pub fn browser_failed() -> TuiModel {
        let mut model = at(loaded(), Kind::Aws, "dev");
        model.mode.console_launch = true;
        model.screen = Screen::Error(ErrorModel {
            message: "Failed to open the browser: `open` exited with exit status: 1".into(),
            console_fallback: Some(crate::shell::tui::tea::update::ConsoleFallback {
                readonly: false,
                exported: true,
            }),
        });
        model
    }

    pub fn mfa() -> TuiModel {
        let mut model = on_session();
        model.screen = Screen::MfaInput;
        model.mfa_input = MfaInputModel {
            console_only: false,
            readonly: false,
            why: CodeAsked::NoSession,
            value: "123".into(),
            serial: "arn:aws:iam::123456789012:mfa/agent".into(),
            profile: "ops-mfa".into(),
        };
        model
    }

    /// The dialog again, after AWS did not accept the code.
    pub fn mfa_rejected() -> TuiModel {
        let mut model = mfa();
        model.mfa_input.why = CodeAsked::CodeRejected;
        model.mfa_input.value.clear();
        model
    }

    /// The dialog after AWS denied the role to the cached session.
    pub fn mfa_role_denied() -> TuiModel {
        let mut model = mfa();
        model.mfa_input.why = CodeAsked::RoleDenied;
        model.mfa_input.value.clear();
        model
    }

    pub fn help() -> TuiModel {
        let mut model = loaded();
        model.screen = Screen::Help;
        model
    }

    /// STS has not answered for three seconds.
    pub fn assuming() -> TuiModel {
        let mut model = at(loaded(), Kind::Aws, "dev");
        model.screen = Screen::Assuming(Assuming {
            profile: "dev".into(),
            started: model.now - TimeDelta::seconds(3),
            readonly: false,
            granted: None,
        });
        model
    }

    /// The console of `dev` opens while another row is selected.
    pub fn opening_console() -> TuiModel {
        let mut model = on_session();
        model.opening = Some(Opening {
            profile: "dev".into(),
            started: model.now - TimeDelta::seconds(3),
            readonly: false,
        });
        model
    }

    pub fn success() -> TuiModel {
        let mut model = at(loaded(), Kind::Aws, "dev");
        model.screen = Screen::Success(SuccessModel {
            profile: "dev".into(),
            access_key_id: "ASIARESULTKEY000001".into(),
        });
        model
    }

    pub fn long_text() -> TuiModel {
        const LONG: &str =
            "platform-engineering-production-administrator-eu-central-1-very-long-profile-name";
        let model = of_profiles(vec![
            profile("dev", SessionState::NotRequired),
            ProfileStatus {
                active: true,
                external_id: Some("partner-1".into()),
                auth: ProfileAuth::Role(
                    "arn:aws:iam::123456789012:role/organization-wide-platform-engineering-administrator-with-a-very-long-name".into(),
                ),
                ..profile(LONG, valid_for(719))
            },
        ]);
        at(model, Kind::Aws, LONG)
    }

    pub fn unicode() -> TuiModel {
        let model = of_profiles(vec![
            ProfileStatus {
                active: true,
                ..profile("本番環境-管理者", valid_for(90))
            },
            profile("開発環境", SessionState::NotRequired),
            profile("ステージング-読み取り専用", SessionState::Missing),
            profile("naïve-café", SessionState::NotRequired),
        ]);
        at(model, Kind::Aws, "ステージング-読み取り専用")
    }

    /// A modal drawn over full-width names.
    pub fn unicode_help() -> TuiModel {
        let mut model = unicode();
        model.screen = Screen::Help;
        model
    }

    fn on_tab(model: TuiModel, digit: char) -> TuiModel {
        press(model, KeyCode::Char(digit))
    }

    pub fn aws_tab() -> TuiModel {
        on_tab(loaded(), '1')
    }

    /// Every source, also the login of an API.
    pub fn auth_tab() -> TuiModel {
        on_tab(loaded(), '2')
    }

    /// The API selected that has no description.
    pub fn api_tab() -> TuiModel {
        at(on_tab(loaded(), '3'), Kind::Api, "internal")
    }

    /// Enter on it.
    pub fn explanation() -> TuiModel {
        press(api_tab(), KeyCode::Enter)
    }

    /// An API whose login is missing.
    pub fn signed_out_api() -> TuiModel {
        at(loaded(), Kind::Api, "notes")
    }

    /// An API whose key is not kept on this Mac, as after a move to a new one.
    pub fn key_needed() -> TuiModel {
        const LINEAR: &str = "
[auth.linear]
kind = 'token'
token = 'keychain://linear'
[api.linear]
base_url = 'https://api.linear.app'
graphql = '/graphql'
auth = 'linear'
";
        at(home(LINEAR, sources(LINEAR, "")), Kind::Api, "linear")
    }

    /// After an upgrade of kurama: a session, a token and a key are there, and
    /// macOS asks before this build reads one.
    pub fn stored_unreadable() -> TuiModel {
        const CONFIG: &str = "
[auth.github]
kind = 'oauth'
grant_type = 'authorization_code'
auth_url = 'https://github.com/login/oauth/authorize'
token_url = 'https://github.com/login/oauth/access_token'
client_id = 'kurama'
[api.github]
base_url = 'https://api.github.com'
openapi = 'https://raw.githubusercontent.com/github/rest-api-description/main/descriptions/api.github.com/api.github.com.json'

[auth.linear]
kind = 'token'
token = 'keychain://linear'
";
        let mut facts = sources(CONFIG, "");
        for source in facts.sources.values_mut() {
            source.token = TokenState::StoredUnreadable;
            source.pasted = source.pasted.take().map(|_| PastedKey::StoredUnreadable);
        }
        facts.profiles = vec![
            profile("dev", SessionState::NotRequired),
            ProfileStatus {
                needs_code: true,
                ..profile("ops-mfa", SessionState::StoredUnreadable)
            },
            profile("sandbox-mfa", SessionState::Missing),
        ];
        at(home(CONFIG, facts), Kind::Api, "github")
    }

    pub fn db_tab() -> TuiModel {
        on_tab(loaded(), '4')
    }

    /// No `[data.*]` section and no file.
    pub fn data_tab() -> TuiModel {
        on_tab(nothing_configured(), '5')
    }

    /// Two connections, one that starts from the bucket list.
    pub fn s3_tab() -> TuiModel {
        on_tab(loaded(), '6')
    }

    /// Nothing configured, in a directory with more files than are listed: the
    /// second one selected, its name in need of quoting.
    pub fn found_here() -> TuiModel {
        let files = [("events.jsonl", 9_412), ("q4 orders.csv", 1_048_576)];
        let found = WorkingDirectory {
            data: found_files(&files, true),
            ..WorkingDirectory::default()
        };
        let facts = Facts {
            found,
            ..Facts::default()
        };
        at(home("", facts), Kind::Data, "./q4 orders.csv")
    }

    /// An API description next to the configured APIs, selected.
    pub fn found_description() -> TuiModel {
        at(on_tab(loaded(), '3'), Kind::Api, "./openapi.yaml")
    }

    /// What can be connected, below what there is.
    pub fn connect_row() -> TuiModel {
        at(loaded(), Kind::Api, "google-sheets")
    }

    /// Claude Code is on this machine and does not know kurama.
    pub fn claude_code_row() -> TuiModel {
        let facts = Facts {
            profiles: vec![profile("dev", SessionState::NotRequired)],
            claude_code_lacks_the_skill: true,
            ..Facts::default()
        };
        at(home("", facts), Kind::App, "claude-code")
    }

    /// `a`, from the row of an AWS profile.
    pub fn provider_palette() -> TuiModel {
        press(loaded(), KeyCode::Char('a'))
    }

    /// The dialog for GitHub, asking what `planned` says.
    fn adding_github(planned: Vec<PlannedProvider>) -> TuiModel {
        let github = find_preset("github").unwrap();
        let model = at(nothing_configured(), Kind::Api, "github");
        let model = start_adding(model, github).model;
        planned.into_iter().fold(model, |model, planned| {
            tea_update(model, TuiMessage::ProviderPlanned(planned)).model
        })
    }

    fn lines(text: &str) -> Vec<String> {
        text.lines().map(str::to_owned).collect()
    }

    /// The secret, on a machine that reads it from each store there is, and
    /// keeps a pasted one in `kept_in`.
    fn asks_for_the_secret(kept_in: Option<&'static str>) -> PlannedProvider {
        let references = match kept_in {
            Some(_) => "Or type the reference of one that is kept already, such as:",
            None => {
                "In 1Password, add an API Credential named kurama-github and paste the token \
                 into its credential field.\n\nReferences kurama can read here look like:"
            }
        };
        PlannedProvider::Asks {
            input: find_preset("github").unwrap().input("secret").unwrap(),
            help: lines(&format!(
                "Create a fine-grained personal access token with read access to what you will \
                 call: https://github.com/settings/personal-access-tokens/new\n\n{references}\n\
                 \u{20} op://<vault>/kurama-github/credential\n\
                 \u{20} aws-secrets://dev/kurama-github/credential\n\
                 \u{20} aws-ssm://dev/kurama-github/credential",
            )),
            kept_in,
        }
    }

    const KEYCHAIN: Option<&str> = Some("login keychain");

    pub fn add_provider_secret() -> TuiModel {
        type_text(
            adding_github(vec![asks_for_the_secret(KEYCHAIN)]),
            "op://Agent/kurama-gi",
        )
    }

    pub fn add_provider_key() -> TuiModel {
        type_text(
            adding_github(vec![asks_for_the_secret(KEYCHAIN)]),
            "github_pat_fixture",
        )
    }

    pub fn add_provider_no_store() -> TuiModel {
        adding_github(vec![asks_for_the_secret(None)])
    }

    /// A secret where only a reference helps.
    pub fn add_provider_not_kept() -> TuiModel {
        let secret = find_preset("github").unwrap().input("secret").unwrap();
        adding_github(vec![
            asks_for_the_secret(None),
            PlannedProvider::Refuses {
                asked: Asked::Input(secret),
                why: NOT_KEPT.into(),
            },
        ])
    }

    /// `Ctrl-S` on the preview, with the key on its way to the provider.
    pub fn add_provider_trying() -> TuiModel {
        let planned = TuiMessage::ProviderPlanned(preview_of_a_key());
        let model = tea_update(press(add_provider_key(), KeyCode::Enter), planned).model;
        press(
            model,
            KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL),
        )
    }

    pub fn add_provider_refused() -> TuiModel {
        let why = "api.github.com refused that token (HTTP 401); nothing was changed.";
        let refused = TuiMessage::KeyTried(Ok(Proof::Refused(why.into())));
        tea_update(add_provider_trying(), refused).model
    }

    pub fn add_provider_name_taken() -> TuiModel {
        adding_github(vec![PlannedProvider::Refuses {
            asked: Asked::ApiName,
            why: "[api.github] is already in /home/me/.config/kurama/config.toml".into(),
        }])
    }

    /// Longer than 80x24 shows at once, scrolled by a line.
    pub fn add_provider_preview() -> TuiModel {
        press(adding_github(vec![preview_of_a_key()]), KeyCode::Down)
    }

    fn preview_of_a_key() -> PlannedProvider {
        let sections = "Ctrl-S tries the token at api.github.com, keeps it in the login keychain \
             and writes this to /home/me/.config/kurama/config.toml:\n\n\
             # kurama preset: github (kurama 0.0.0, 2026-12-24)\n\
             # setup: https://github.com/settings/personal-access-tokens/new\n\
             [auth.github]\nkind = \"token\"\n\
             token = \"keychain://github\"\nenv_var = \"GITHUB_TOKEN\"\n\n\
             [api.github]\ndescription = \"GitHub REST API\"\n\
             base_url = \"https://api.github.com\"\nauth = \"github\"\n\
             openapi = \"https://raw.githubusercontent.com/github/rest-api-description/main/\
             descriptions/api.github.com/api.github.com.2026-03-10.json\"\n\
             headers = { \"Accept\" = \"application/vnd.github+json\", \
             \"X-GitHub-Api-Version\" = \"2026-03-10\" }";
        PlannedProvider::Previews {
            lines: lines(sections),
            tries_at: Some("api.github.com".into()),
        }
    }

    pub fn add_provider_failed() -> TuiModel {
        adding_github(vec![PlannedProvider::Failed(
            "CONFIG_WRITE_FAILED: cannot save /home/me/.config/kurama/config.toml: Permission \
             denied (os error 13)\nhint: check that /home/me/.config/kurama/config.toml and \
             its directory are writable; the file was not changed"
                .into(),
        )])
    }

    pub fn searching_middle() -> TuiModel {
        press(searching(), KeyCode::Left)
    }

    fn ctrl_k(model: TuiModel) -> TuiModel {
        press(
            model,
            KeyEvent::new(KeyCode::Char('k'), KeyModifiers::CONTROL),
        )
    }

    /// The palette with two descriptions' operations, nothing typed.
    fn open_palette(used: Vec<PaletteTarget>) -> TuiModel {
        let items = [
            ("github", "repos/get", "GET /repos/{owner}/{repo}"),
            (
                "github",
                "issues/list-for-repo",
                "GET /repos/{owner}/{repo}/issues",
            ),
            ("pets", "pets/get", "GET /pets/{petId}"),
        ]
        .map(|(api, id, request)| operation(api, id, request))
        .into();
        let files = PaletteFiles { items, used };
        tea_update(ctrl_k(loaded()), TuiMessage::PaletteFilesRead(files)).model
    }

    /// An operation as the palette lists it.
    pub fn operation(api: &str, id: &str, request: &str) -> PaletteItem {
        let form = PaletteTarget::Explore {
            api: api.into(),
            entry: HistoryEntry {
                operation: id.into(),
                params: Vec::new(),
                name: None,
            },
        };
        PaletteItem::new("op", "", id, &format!("{api}  {request}"), form)
    }

    /// Nothing typed yet: what was used last comes first.
    pub fn palette_recent() -> TuiModel {
        open_palette(vec![
            PaletteTarget::Show(RowId::new(Kind::Db, "app")),
            PaletteTarget::press(RowId::new(Kind::Aws, "dev"), KeyCode::Char('o')),
        ])
    }

    /// More matches than any size lists, the selection past the first ones.
    pub fn palette_scrolled() -> TuiModel {
        (0..15).fold(palette_recent(), |model, _| press(model, KeyCode::Down))
    }

    /// `get` typed.
    pub fn palette() -> TuiModel {
        press(type_text(open_palette(Vec::new()), "get"), KeyCode::Down)
    }

    /// Profiles whose names differ only in the middle, `console` typed.
    pub fn palette_long_names() -> TuiModel {
        let profiles = ["production", "staging"].map(|stage| {
            let name = format!("acme-corp-{stage}-administrator-ap-northeast-1");
            profile(&name, SessionState::NotRequired)
        });
        type_text(ctrl_k(of_profiles(profiles.into())), "console")
    }

    /// A query nothing matches.
    pub fn palette_no_match() -> TuiModel {
        type_text(palette(), "zzz")
    }

    pub fn all() -> Vec<(&'static str, TuiModel)> {
        vec![
            ("palette", palette()),
            ("palette_long_names", palette_long_names()),
            ("palette_no_match", palette_no_match()),
            ("palette_recent", palette_recent()),
            ("palette_scrolled", palette_scrolled()),
            ("loading", loading()),
            ("loaded", loaded()),
            ("selected", selected()),
            ("scrolled", scrolled()),
            ("searching", searching()),
            ("searching_middle", searching_middle()),
            ("empty", empty()),
            ("kept_filter", kept_filter()),
            ("kept_filter_empty", kept_filter_empty()),
            ("nothing_configured", nothing_configured()),
            ("error", error()),
            ("browser_failed", browser_failed()),
            ("mfa", mfa()),
            ("mfa_rejected", mfa_rejected()),
            ("mfa_role_denied", mfa_role_denied()),
            ("help", help()),
            ("assuming", assuming()),
            ("opening_console", opening_console()),
            ("success", success()),
            ("session_soon", session_soon()),
            ("session_expired", session_expired()),
            ("sso", sso()),
            ("iam_user", iam_user()),
            ("long_text", long_text()),
            ("unicode", unicode()),
            ("unicode_help", unicode_help()),
            ("aws_tab", aws_tab()),
            ("auth_tab", auth_tab()),
            ("api_tab", api_tab()),
            ("explanation", explanation()),
            ("signed_out_api", signed_out_api()),
            ("key_needed", key_needed()),
            ("stored_unreadable", stored_unreadable()),
            ("db_tab", db_tab()),
            ("data_tab", data_tab()),
            ("found_here", found_here()),
            ("found_description", found_description()),
            ("connect_row", connect_row()),
            ("claude_code_row", claude_code_row()),
            ("provider_palette", provider_palette()),
            ("add_provider_secret", add_provider_secret()),
            ("add_provider_key", add_provider_key()),
            ("add_provider_no_store", add_provider_no_store()),
            ("add_provider_not_kept", add_provider_not_kept()),
            ("add_provider_trying", add_provider_trying()),
            ("add_provider_refused", add_provider_refused()),
            ("add_provider_name_taken", add_provider_name_taken()),
            ("add_provider_preview", add_provider_preview()),
            ("add_provider_failed", add_provider_failed()),
            ("s3_tab", s3_tab()),
        ]
        .into_iter()
        .chain(super::connect_aws::all())
        .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::style::Modifier;

    /// Coordinates of the first `needle` on the screen.
    fn position_of(buffer: &Buffer, needle: &str) -> (u16, u16) {
        let lines = buffer_lines(buffer);
        let y = lines.iter().position(|line| line.contains(needle)).unwrap();
        let x = column_of(&lines[y], needle).unwrap();
        (x as u16, y as u16)
    }

    #[test]
    fn the_contract_catches_a_selection_marker_that_lost_its_style() {
        let model = fixtures::loaded();
        let mut buffer = render_buffer(&model, 120, 40);
        assert_eq!(check_contract(&model, &buffer), Vec::<String>::new());
        let (x, y) = position_of(&buffer, "▸");
        buffer[(x, y)].modifier = Modifier::empty();
        buffer[(x, y)].set_fg(Color::Reset);
        let violations = check_contract(&model, &buffer);
        assert!(
            violations.iter().any(|v| v.contains("selection marker")),
            "{violations:?}"
        );
    }

    #[test]
    fn the_contract_catches_a_modal_border_in_the_wrong_tone() {
        let model = fixtures::error();
        let mut buffer = render_buffer(&model, 120, 40);
        assert_eq!(check_contract(&model, &buffer), Vec::<String>::new());
        let (x, y) = position_of(&buffer, &format!("{} Error ", theme::BORDER.top_left));
        buffer[(x, y)].set_style(Tone::Info.style());
        let violations = check_contract(&model, &buffer);
        assert!(
            violations.iter().any(|v| v.contains("Danger")),
            "{violations:?}"
        );
    }

    #[test]
    fn the_contract_catches_a_tab_on_screen_that_is_not_highlighted() {
        let model = fixtures::auth_tab();
        let mut buffer = render_buffer(&model, 120, 40);
        assert_eq!(check_contract(&model, &buffer), Vec::<String>::new());
        let (x, y) = position_of(&buffer, "2 Auth");
        buffer[(x, y)].set_style(theme::hint());
        let violations = check_contract(&model, &buffer);
        assert!(
            violations
                .iter()
                .any(|v| v.contains("\"2 Auth\" is on screen")),
            "{violations:?}"
        );
    }

    #[test]
    fn the_contract_catches_a_badge_drawn_in_the_wrong_state() {
        let model = fixtures::selected();
        let mut buffer = render_buffer(&model, 120, 40);
        assert_eq!(check_contract(&model, &buffer), Vec::<String>::new());
        let (x, y) = position_of(&buffer, "readonly");
        buffer[(x, y)].set_style(theme::badge_off());
        let violations = check_contract(&model, &buffer);
        assert!(
            violations
                .iter()
                .any(|v| v.contains("readonly badge is on")),
            "{violations:?}"
        );
    }
}
