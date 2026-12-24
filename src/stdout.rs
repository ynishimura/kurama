//! stdout: the data a command answers with. A pipe or a file gets it as it is. On the terminal of a person, a name or the answer of a service in it is text: what the terminal would obey is written out.
//!
//! `print!` and `println!` are this module's in the whole crate, so nothing
//! that prints has to remember it.

use std::fmt;

use crate::domain::functions::terminal_text::safe_lines;
use crate::shell::tui::terminal::stdout_is_interactive;

macro_rules! print {
    ($($arg:tt)*) => { $crate::stdout::print_text(format_args!($($arg)*)) };
}
macro_rules! println {
    ($($arg:tt)*) => { $crate::stdout::print_text(format_args!("{}\n", format_args!($($arg)*))) };
}

pub fn print_text(text: fmt::Arguments<'_>) {
    if stdout_is_interactive() {
        std::print!("{}", safe_lines(&text.to_string()));
    } else {
        std::print!("{text}");
    }
}
