//! Visual tokens shared by every TUI screen.
//!
//! Screens and components never pick a color, a modifier or a border set
//! themselves; they name a token from this module. Changing the look of the
//! whole TUI is a change here, and every snapshot shows the effect.

use ratatui::style::{Color, Modifier, Style};
use ratatui::symbols::border;

use crate::domain::functions::audit::AuditOutcome;
use crate::domain::functions::profile_status::Expiry;

/// What the finished frame is painted with. Screens and components always
/// draw in the dark tokens below; `apply` rewrites them before the backend
/// diffs the frame, so no screen knows the ground it is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Palette {
    /// The tokens as they are: a dark ground, or one nobody could tell.
    Dark,
    /// Each token in its `light_counterpart`.
    Light,
    /// NO_COLOR: no color at all. Bold and the other attributes stay.
    Monochrome,
}

impl Palette {
    /// The palette that reads on `ground`: the light one where black text
    /// would contrast better than white.
    pub fn for_ground(ground: Rgb) -> Self {
        if contrast(ground, [0; 3]) > contrast(ground, [0xFF; 3]) {
            Self::Light
        } else {
            Self::Dark
        }
    }

    pub fn apply(self, buffer: &mut ratatui::buffer::Buffer) {
        let repaint: fn(Color) -> Color = match self {
            Self::Dark => return,
            Self::Light => light_counterpart,
            Self::Monochrome => |_| Color::Reset,
        };
        for cell in &mut buffer.content {
            cell.fg = repaint(cell.fg);
            cell.bg = repaint(cell.bg);
        }
    }
}

/// A 24-bit color, as the terminal reports its ground.
pub type Rgb = [u8; 3];

/// WCAG 2 contrast ratio of two colors, from 1 to 21.
fn contrast(one: Rgb, other: Rgb) -> f64 {
    let (one, other) = (luminance(one), luminance(other));
    (one.max(other) + 0.05) / (one.min(other) + 0.05)
}

/// WCAG 2 relative luminance: 0 for black, 1 for white.
fn luminance(color: Rgb) -> f64 {
    let [red, green, blue] = color.map(|channel| {
        let channel = f64::from(channel) / 255.0;
        if channel <= 0.04045 {
            channel / 12.92
        } else {
            ((channel + 0.055) / 1.055).powf(2.4)
        }
    });
    0.2126 * red + 0.7152 * green + 0.0722 * blue
}

// A cool Japanese palette on the terminal's own background: lapis (ruri)
// for the title seal and the selection, dayflower blue (tsuyukusa) frames,
// pale green-blue (asagi) keys and titles, moon white (geppaku) on blue, and
// the traditional colors below for states. Colors are 24-bit; NO_COLOR
// removes every one of them (`Palette::Monochrome`).

/// The color that says on a light ground what a token says on a dark one:
/// the same family, darker. The lapis ground and the moon white on it carry
/// their own contrast and stay.
fn light_counterpart(token: Color) -> Color {
    match token {
        // Indigo (ai-iro).
        ACCENT => Color::Rgb(0x16, 0x5E, 0x83),
        // Asagi deepened until it reads on white.
        HIGHLIGHT => Color::Rgb(0x00, 0x68, 0x7C),
        // Moon white: the ground under it is dark here.
        INK => ON_ACCENT,
        // Mouse gray (dobu-nezumi).
        MUTED => Color::Rgb(0x59, 0x54, 0x55),
        // Evergreen (tokiwa-iro).
        SUCCESS => Color::Rgb(0x00, 0x7B, 0x43),
        // Brown (kasshoku).
        WARNING => Color::Rgb(0x8A, 0x3B, 0x00),
        // Safflower red (kurenai).
        DANGER => Color::Rgb(0xD7, 0x00, 0x3A),
        kept => kept,
    }
}

/// Dayflower blue (tsuyukusa-iro): panel frames, the cursor, information.
pub const ACCENT: Color = Color::Rgb(0x38, 0xA1, 0xDB);
/// Lapis (ruri-iro): the ground of the title seal and the selection.
pub const SEAL: Color = Color::Rgb(0x1E, 0x50, 0xA2);
/// Pale green-blue (asagi-iro): key labels, panel titles, badges that are on.
pub const HIGHLIGHT: Color = Color::Rgb(0x00, 0xA3, 0xAF);
/// Moon white (geppaku): text on a lapis ground.
pub const ON_ACCENT: Color = Color::Rgb(0xEA, 0xF4, 0xFC);
/// Ink (sumi-iro): text on a pale green-blue ground.
pub const INK: Color = Color::Rgb(0x1C, 0x1C, 0x1C);
/// Secondary text (nibi-iro): hints, separators, values that are absent.
pub const MUTED: Color = Color::Rgb(0x8C, 0x8C, 0x8C);
/// Young bamboo (wakatake-iro).
pub const SUCCESS: Color = Color::Rgb(0x68, 0xBE, 0x8D);
/// Kerria yellow (yamabuki-iro).
pub const WARNING: Color = Color::Rgb(0xF8, 0xB5, 0x00);
/// Crimson (karakurenai): the only red on the screen.
pub const DANGER: Color = Color::Rgb(0xE9, 0x54, 0x64);

/// Border set used by every panel and modal: heavy lines, like a torii's
/// beams.
pub const BORDER: border::Set = border::THICK;

/// Marker in front of the selected row.
pub const SELECTION_MARKER: &str = "▸ ";
/// Markers in front of an open and a closed node of a tree.
pub const EXPANDED_MARKER: &str = "▾ ";
pub const COLLAPSED_MARKER: &str = "▸ ";
/// Marker on the profile whose credentials the shell holds.
pub const ACTIVE_MARKER: &str = "*";
/// Text for a value that is not set.
pub const NONE_TEXT: &str = "-";

/// Application title in the header: a lapis seal.
pub const fn title() -> Style {
    Style::new()
        .fg(ON_ACCENT)
        .bg(SEAL)
        .add_modifier(Modifier::BOLD)
}

/// Column headers of a table.
pub const fn table_header() -> Style {
    Style::new().add_modifier(Modifier::BOLD)
}

/// The selected row of a list or table: moon white on lapis.
pub const fn selection() -> Style {
    Style::new()
        .fg(ON_ACCENT)
        .bg(SEAL)
        .add_modifier(Modifier::BOLD)
}

/// Border of a panel: a dayflower-blue frame.
pub const fn panel() -> Style {
    Style::new().fg(ACCENT)
}

/// Title of a panel (drawn on the border).
pub const fn panel_title() -> Style {
    Style::new().fg(HIGHLIGHT).add_modifier(Modifier::BOLD)
}

/// The key part of a key hint (`Enter`, `q`).
pub const fn key() -> Style {
    Style::new().fg(HIGHLIGHT).add_modifier(Modifier::BOLD)
}

/// The action part of a key hint (`assume`, `quit`).
pub const fn hint() -> Style {
    Style::new().fg(MUTED)
}

/// Label column of a key/value pane.
pub const fn label() -> Style {
    Style::new().fg(MUTED)
}

/// A value that is not set.
pub const fn absent() -> Style {
    Style::new().fg(MUTED)
}

/// A mode badge that is switched on: ink on pale green-blue.
pub const fn badge_on() -> Style {
    Style::new()
        .fg(INK)
        .bg(HIGHLIGHT)
        .add_modifier(Modifier::BOLD)
}

/// A mode badge that is switched off.
pub const fn badge_off() -> Style {
    Style::new().fg(MUTED)
}

/// Ordinary text in a table cell.
pub const fn plain() -> Style {
    Style::new()
}

/// A row that the description marks deprecated.
pub const fn deprecated() -> Style {
    Style::new().fg(MUTED).add_modifier(Modifier::CROSSED_OUT)
}

/// The cursor after the text being typed.
pub const fn cursor() -> Style {
    Style::new().fg(ACCENT).add_modifier(Modifier::BOLD)
}

/// Title of a result pane: the tone of the HTTP status.
pub const fn status_style(status: u16) -> Style {
    let color = match status {
        200..=299 => SUCCESS,
        300..=399 => ACCENT,
        400..=499 => WARNING,
        _ => DANGER,
    };
    Style::new().fg(color).add_modifier(Modifier::BOLD)
}

/// Tone of a message: modal border, title and message color.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Info,
    Success,
    Warning,
    Danger,
}

impl Tone {
    pub const fn color(self) -> Color {
        match self {
            Self::Info => ACCENT,
            Self::Success => SUCCESS,
            Self::Warning => WARNING,
            Self::Danger => DANGER,
        }
    }

    pub const fn style(self) -> Style {
        Style::new().fg(self.color())
    }

    /// Title of a modal in this tone.
    pub const fn title(self) -> Style {
        Style::new().fg(self.color()).add_modifier(Modifier::BOLD)
    }
}

/// Color of a session column value, as `kurama status` describes it.
pub fn session_style(session: &str) -> Style {
    if session.starts_with("valid") {
        Style::new().fg(SUCCESS)
    } else if session == "none" {
        Style::new().fg(WARNING)
    } else if session == "unreadable" {
        Style::new().fg(DANGER)
    } else {
        absent()
    }
}

/// Color of the time a credential has left: warned under 15 minutes,
/// danger once it is gone.
pub fn expiry_style(expiry: Expiry) -> Style {
    match expiry {
        Expiry::Later => Style::new().fg(SUCCESS),
        Expiry::Soon => Style::new().fg(WARNING),
        Expiry::Expired => Style::new().fg(DANGER).add_modifier(Modifier::BOLD),
    }
}

/// A row of the activity monitor: a call the `[agent]` policy refused in
/// kerria yellow, one that failed in crimson, the rest in plain text.
pub fn outcome_style(outcome: AuditOutcome) -> Style {
    match outcome {
        AuditOutcome::Refused => Style::new().fg(WARNING),
        AuditOutcome::Failed => Style::new().fg(DANGER),
        AuditOutcome::Succeeded | AuditOutcome::HandedOff => plain(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::buffer::Buffer;

    #[test]
    fn a_refused_call_is_colored_apart_from_a_failed_one() {
        assert_eq!(outcome_style(AuditOutcome::Refused).fg, Some(WARNING));
        assert_eq!(outcome_style(AuditOutcome::Failed).fg, Some(DANGER));
        assert_eq!(outcome_style(AuditOutcome::Succeeded), plain());
        assert_eq!(outcome_style(AuditOutcome::HandedOff), plain());
    }

    #[test]
    fn time_left_colors_follow_the_expiry() {
        assert_eq!(expiry_style(Expiry::Later).fg, Some(SUCCESS));
        assert_eq!(expiry_style(Expiry::Soon).fg, Some(WARNING));
        assert_eq!(expiry_style(Expiry::Expired).fg, Some(DANGER));
    }

    /// Every fixture of every screen, at every size.
    fn every_frame() -> Vec<Buffer> {
        use crate::shell::tui::{activity, database, explorer, s3, testing as home};

        home::SIZES
            .into_iter()
            .flat_map(|(width, height)| {
                let mut frames = Vec::new();
                frames.extend(
                    home::fixtures::all()
                        .iter()
                        .map(|(_, model)| home::render_buffer(model, width, height)),
                );
                frames.extend(
                    explorer::testing::fixtures::all()
                        .iter()
                        .map(|(_, model)| explorer::testing::render_buffer(model, width, height)),
                );
                frames.extend(
                    database::testing::fixtures::all()
                        .iter()
                        .map(|(_, model)| database::testing::render_buffer(model, width, height)),
                );
                frames.extend(
                    s3::testing::fixtures::all()
                        .iter()
                        .map(|(_, model)| s3::testing::render_buffer(model, width, height)),
                );
                frames.extend(
                    activity::testing::fixtures::all()
                        .iter()
                        .map(|(_, model)| activity::testing::render_buffer(model, width, height)),
                );
                frames
            })
            .collect()
    }

    #[test]
    fn monochrome_frames_preserve_text_and_emphasis_at_every_size() {
        for original in every_frame() {
            let mut monochrome = original.clone();
            Palette::Monochrome.apply(&mut monochrome);
            for (before, after) in original.content.iter().zip(&monochrome.content) {
                assert_eq!(after.fg, Color::Reset);
                assert_eq!(after.bg, Color::Reset);
                assert_eq!(after.symbol(), before.symbol());
                assert_eq!(after.modifier, before.modifier);
            }
        }
    }

    /// The ground each palette is checked on, a hard case of its kind: the
    /// dark gray of common dark themes, on which the tokens read worse than
    /// on black, and a light gray, on which their counterparts read worse
    /// than on white.
    const DARK_GROUND: Rgb = [0x1E, 0x1E, 0x1E];
    const LIGHT_GROUND: Rgb = [0xEE, 0xEE, 0xEE];

    /// The text and ground pairs `palette` leaves on the frames. Text on
    /// the terminal's own ground in its own color is the terminal's choice.
    fn painted_pairs(palette: Palette, frames: &[Buffer]) -> Vec<(Color, Color)> {
        let mut pairs = Vec::new();
        for frame in frames {
            let mut frame = frame.clone();
            palette.apply(&mut frame);
            for cell in &frame.content {
                let pair = (cell.fg, cell.bg);
                if pair != (Color::Reset, Color::Reset) && !pairs.contains(&pair) {
                    pairs.push(pair);
                }
            }
        }
        pairs
    }

    #[test]
    fn every_text_and_ground_pair_reads_at_4_5_to_1_in_both_palettes() {
        let rgb = |color: Color| match color {
            Color::Rgb(red, green, blue) => [red, green, blue],
            other => panic!("{other:?} depends on the terminal"),
        };
        let frames = every_frame();
        for (palette, ground) in [(Palette::Dark, DARK_GROUND), (Palette::Light, LIGHT_GROUND)] {
            assert_eq!(Palette::for_ground(ground), palette);
            let pairs = painted_pairs(palette, &frames);
            for (text, on) in &pairs {
                let behind = if *on == Color::Reset {
                    ground
                } else {
                    rgb(*on)
                };
                let ratio = contrast(rgb(*text), behind);
                assert!(
                    ratio >= 4.5,
                    "{palette:?}: {text} on {behind:02X?} is {ratio:.2}:1"
                );
            }
            // No token escapes the check for want of a fixture.
            for token in [
                ACCENT, SEAL, HIGHLIGHT, ON_ACCENT, INK, MUTED, SUCCESS, WARNING, DANGER,
            ] {
                let painted = match palette {
                    Palette::Light => light_counterpart(token),
                    _ => token,
                };
                assert!(
                    pairs
                        .iter()
                        .any(|(text, on)| [*text, *on].contains(&painted)),
                    "{palette:?}: no fixture shows {painted}"
                );
            }
        }
    }

    #[test]
    fn a_ground_is_light_where_black_reads_better_than_white() {
        for (ground, palette) in [
            ([0x00; 3], Palette::Dark),
            ([0x28, 0x2C, 0x34], Palette::Dark),
            // Solarized, dark and light.
            ([0x00, 0x2B, 0x36], Palette::Dark),
            ([0xFD, 0xF6, 0xE3], Palette::Light),
            ([0xFF; 3], Palette::Light),
        ] {
            assert_eq!(Palette::for_ground(ground), palette, "{ground:02X?}");
        }
        assert!((contrast([0x00; 3], [0xFF; 3]) - 21.0).abs() < 1e-9);
    }

    #[test]
    fn status_colors_follow_the_class_of_the_status() {
        assert_eq!(status_style(200).fg, Some(SUCCESS));
        assert_eq!(status_style(304).fg, Some(ACCENT));
        assert_eq!(status_style(404).fg, Some(WARNING));
        assert_eq!(status_style(503).fg, Some(DANGER));
    }

    #[test]
    fn session_colors_follow_the_status_words() {
        assert_eq!(session_style("valid (1h 30m)").fg, Some(SUCCESS));
        assert_eq!(session_style("none").fg, Some(WARNING));
        assert_eq!(session_style("unreadable").fg, Some(DANGER));
        assert_eq!(session_style("-").fg, Some(MUTED));
        assert_eq!(session_style("cache disabled").fg, Some(MUTED));
    }
}
