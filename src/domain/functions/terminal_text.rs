//! Text that is not kurama's own -- a name, a cell, the answer of a service -- made safe for a terminal, which would obey a control character in it.

/// What a terminal obeys: a control character, or one that turns the
/// direction of the text after it.
fn steers_terminal(c: char) -> bool {
    c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// `text` with what a terminal would obey written out the way JSON does, such
/// as `\u001b`, so JSON stays the same document.
pub fn safe_text(text: &str) -> String {
    let mut safe = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\n' | '\r' | '\t' => safe.extend(c.escape_default()),
            _ if steers_terminal(c) => safe.push_str(&format!("\\u{:04x}", c as u32)),
            _ => safe.push(c),
        }
    }
    safe
}

/// `safe_text` for text of several lines: their ends and the tabs stay.
pub fn safe_lines(text: &str) -> String {
    let lines = text.split('\n').map(|line| {
        let line = line.strip_suffix('\r').unwrap_or(line);
        let cells: Vec<String> = line.split('\t').map(safe_text).collect();
        cells.join("\t")
    });
    lines.collect::<Vec<_>>().join("\n")
}

/// `text` with a space for what a terminal would obey: an error is one line.
pub fn one_line(text: &str) -> String {
    text.chars()
        .map(|c| if steers_terminal(c) { ' ' } else { c })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_steers_a_terminal_is_changed() {
        let kept = "Bob's notes\\2026\u{3000}\u{7248} \u{1f468}\u{200d}\u{1f469}.csv";
        assert_eq!(safe_text(kept), kept);
        assert_eq!(one_line(kept), kept);
        let steering = "\u{1b}[31mred\n\u{202e}txt\u{2069}";
        assert_eq!(safe_text(steering), "\\u001b[31mred\\n\\u202etxt\\u2069");
        assert_eq!(one_line(steering), " [31mred  txt ");
    }

    #[test]
    fn lines_keep_their_ends_and_tabs() {
        assert_eq!(safe_lines("a\tb\r\n\u{1b}c\rd\n"), "a\tb\n\\u001bc\\rd\n");
        assert_eq!(safe_lines(""), "");
    }
}
