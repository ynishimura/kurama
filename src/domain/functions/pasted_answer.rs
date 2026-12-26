//! What is taken of an AI's answer that a person pastes: the code block in it,
//! or all of it where it has none and reads as a statement or a filter.

/// What the answer is asked in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnswerLanguage {
    Sql,
    Jq,
}

#[derive(Debug, PartialEq, Eq)]
pub enum PastedAnswer {
    /// The statement or the filter of a code block, which is one whole.
    Block(String),
    /// The same without a code block around it.
    Code(String),
    /// Something else, which only a place where text is typed can take, with
    /// the blanks at its ends: they part it from what is there.
    Text(String),
    /// Nothing, or code blocks without a statement or filter.
    Nothing,
}

/// What a chat writes over a code block, which its copy button can take along.
const LABELS: [&str; 10] = [
    "sql",
    "sqlite",
    "postgresql",
    "postgres",
    "mysql",
    "duckdb",
    "jq",
    "bash",
    "copy",
    "copy code",
];

/// A statement that writes is one too: running it says that it is refused.
const FIRST_WORDS: [&str; 20] = [
    "select",
    "with",
    "values",
    "table",
    "from",
    "explain",
    "describe",
    "show",
    "pragma",
    "summarize",
    "pivot",
    "unpivot",
    "insert",
    "update",
    "delete",
    "create",
    "alter",
    "drop",
    "replace",
    "truncate",
];

/// A statement ends with none of them, but in a text or a comment.
const SENTENCE_ENDS: [char; 8] = ['.', ':', '?', '!', '。', '：', '？', '！'];

pub fn read_answer(pasted: &str, language: AnswerLanguage) -> PastedAnswer {
    // A copy can have marks that nobody sees.
    let text = pasted
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .replace(['\u{feff}', '\u{200b}'], "");
    let (before, mut blocks) = split_at_fences(&text);
    if blocks.is_empty() {
        let code = without_label(&text, language);
        return match is_code(&code, language) {
            true => PastedAnswer::Code(code),
            false if code.is_empty() => PastedAnswer::Nothing,
            false => PastedAnswer::Text(text.trim_matches('\n').to_owned()),
        };
    }
    // A sample of the data can be in a block before the one that is asked for.
    let name = match language {
        AnswerLanguage::Sql => "sql",
        AnswerLanguage::Jq => "jq",
    };
    blocks.sort_by_key(|block| !block.label.eq_ignore_ascii_case(name));
    // A selection that begins behind the first fence has the code before one.
    let codes = blocks.iter().map(|block| &block.code).chain([&before]);
    codes
        .map(|code| without_label(code, language))
        .find(|code| is_code(code, language))
        .map_or(PastedAnswer::Nothing, PastedAnswer::Block)
}

fn without_label(code: &str, language: AnswerLanguage) -> String {
    let mut code = code.trim();
    while let Some((label, rest)) = code.split_once('\n')
        && is_label(label)
    {
        code = rest.trim_start();
    }
    match language {
        AnswerLanguage::Sql => code.trim_end_matches([';', ' ', '\n']).to_owned(),
        AnswerLanguage::Jq => filter_of_command(code).unwrap_or_else(|| code.to_owned()),
    }
}

fn is_label(line: &str) -> bool {
    LABELS.contains(&line.trim().to_ascii_lowercase().as_str())
}

/// Whether the text reads as a statement or a filter, and not as a sentence. One
/// can begin with a word of SQL, but its end is none of a statement. jq writes
/// its own names in small letters, but for these.
fn is_code(text: &str, language: AnswerLanguage) -> bool {
    let code = after_comments(text);
    let word = code.split(|c: char| !c.is_alphabetic()).next();
    let word = word.unwrap_or_default();
    match language {
        AnswerLanguage::Sql => {
            let last = code.lines().last().unwrap_or_default();
            let last = last.split("--").next().unwrap_or_default();
            let last = last.split('#').next().unwrap_or_default().trim_end();
            FIRST_WORDS.contains(&word.to_ascii_lowercase().as_str())
                && !last.ends_with(SENTENCE_ENDS)
        }
        // What begins with a pipe goes on from a filter.
        AnswerLanguage::Jq if word.is_empty() => {
            !code.is_empty() && !code.starts_with(['`', '*', '|', ','])
        }
        AnswerLanguage::Jq => {
            word.starts_with(|c: char| c.is_ascii_lowercase()) || ["IN", "INDEX"].contains(&word)
        }
    }
}

/// The code from its first word on.
fn after_comments(code: &str) -> &str {
    let code = code.trim_start_matches(|c: char| c.is_whitespace() || c == '(');
    let end = match code.strip_prefix("/*") {
        Some(comment) => comment.split_once("*/"),
        None if code.starts_with("--") || code.starts_with('#') => code.split_once('\n'),
        None => return code,
    };
    end.map_or("", |(_, code)| after_comments(code))
}

struct CodeBlock {
    /// The word behind the fence, which names the language.
    label: String,
    code: String,
}

/// What is before the first fence, and the code behind each one that opens a
/// block. Both ends of a block can have text before them on their line.
fn split_at_fences(text: &str) -> (String, Vec<CodeBlock>) {
    let (mut before, mut blocks) = (Vec::new(), Vec::new());
    let mut lines = text.lines();
    while let Some(line) = lines.next() {
        let Some((start, fence, after)) = split_at_fence(line) else {
            if blocks.is_empty() {
                before.push(line);
            }
            continue;
        };
        if blocks.is_empty() {
            before.push(start);
        }
        let label = after
            .split_whitespace()
            .next()
            .unwrap_or_default()
            .to_owned();
        if let Some((code, _)) = after.split_once(fence) {
            let code = after_language(code).to_owned();
            blocks.push(CodeBlock { label, code });
            continue;
        }
        let is_quoted = start.trim_start().starts_with('>');
        let body = |line| if is_quoted { after_quote(line) } else { line };
        // Of a list, the block is as far to the right as its fence.
        let indent = body(start).len() - after_list_mark(body(start)).len();
        // One word is the name of a language.
        let first = after_language(after.trim());
        let mut block = vec![if first.contains(' ') { first } else { "" }];
        for line in lines.by_ref().map(body) {
            let end = code_before_end(line, fence);
            let line = end.unwrap_or(line);
            let blanks = line.len() - line.trim_start_matches(' ').len();
            block.push(&line[blanks.min(indent)..]);
            if end.is_some() {
                break;
            }
        }
        let code = block.join("\n");
        blocks.push(CodeBlock { label, code });
    }
    (before.join("\n"), blocks)
}

/// A line with a fence: what is before it, the fence, and what is behind it. A
/// fence begins its line, or is of backticks with only a language or one line of
/// code behind it: others are in a text or a comment of a statement.
fn split_at_fence(line: &str) -> Option<(&str, &str, &str)> {
    let fences = ["```", "~~~"].into_iter();
    let at = fences.filter_map(|fence| line.find(fence)).min()?;
    let (start, rest) = line.split_at(at);
    let after = rest.trim_start_matches(&rest[..1]);
    let begins_line = after_list_mark(after_quote(start)).is_empty() && !start.contains("--");
    let first = after.split_whitespace().next();
    let is_behind_text =
        rest.starts_with('`') && (first.is_none_or(is_label) || after.trim_end().ends_with("```"));
    (begins_line || is_behind_text).then(|| (start, &rest[..rest.len() - after.len()], after))
}

fn after_list_mark(line: &str) -> &str {
    line.trim_start_matches(|c: char| {
        c.is_whitespace() || c.is_ascii_digit() || ".)-*+".contains(c)
    })
}

/// Of the line that ends a block, the code before the fence.
fn code_before_end<'a>(line: &'a str, fence: &str) -> Option<&'a str> {
    let line = line.trim_end();
    if line.trim_start().starts_with(fence) {
        return Some("");
    }
    line.ends_with(fence)
        .then(|| line.trim_end_matches(&fence[..1]))
}

fn after_quote(line: &str) -> &str {
    let line = line.trim_start();
    let line = line.strip_prefix('>').unwrap_or(line);
    line.strip_prefix(' ').unwrap_or(line)
}

fn after_language(code: &str) -> &str {
    match code.split_once(' ') {
        Some((word, code)) if is_label(word) => code,
        _ => code,
    }
}

/// The filter of `jq '…'`, alone or behind a pipe: what a shell reads between
/// the first quotes, where only options are before them.
fn filter_of_command(code: &str) -> Option<String> {
    let command = after_comments(code);
    let mut calls = command.match_indices("jq ").map(|(at, _)| at);
    let call = calls.find(|at| *at == 0 || command[..*at].trim_end().ends_with('|'))?;
    let arguments = &command[call + "jq ".len()..];
    let (options, quoted) = arguments.split_at(arguments.find(['\'', '"'])?);
    let are_options = options
        .split_whitespace()
        .all(|word| word.starts_with('-') || word == "\\");
    let filter = between_quotes(quoted).filter(|_| are_options)?;
    Some(filter.trim().to_owned())
}

fn between_quotes(quoted: &str) -> Option<String> {
    let mut chars = quoted.chars();
    let quote = chars.next()?;
    let mut text = String::new();
    while let Some(c) = chars.next() {
        match c {
            '\\' if quote == '"' => {
                let next = chars.next()?;
                if !"\"\\$`".contains(next) {
                    text.push('\\');
                }
                text.push(next);
            }
            _ if c != quote => text.push(c),
            // Out of the quotes for one, and in again.
            _ => match chars.as_str().strip_prefix(r"\''") {
                Some(rest) if quote == '\'' => {
                    text.push('\'');
                    chars = rest.chars();
                }
                _ => return Some(text),
            },
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pasted_answer_is_its_first_code_block() {
        for (what, pasted, statement) in [
            (
                "sentences around it",
                "Here it is:\n\n```sql\nSELECT 1\nFROM a\n```\n\nIt counts `a`.",
                "SELECT 1\nFROM a",
            ),
            ("no language", "```\nSELECT 1\n```", "SELECT 1"),
            ("tildes", "Sure.\n~~~sql\nSELECT 1\n~~~\n", "SELECT 1"),
            (
                "a longer fence around a shorter one",
                "````\nSELECT '\n```\n'\n````",
                "SELECT '\n```\n'",
            ),
            (
                "of two, the first",
                "```sql\nSELECT 1\n```\nor\n```sql\nSELECT 2\n```",
                "SELECT 1",
            ),
            (
                "in a list",
                "1. Run this:\n\n   ```sql\n   SELECT 1\n     FROM a\n   ```\n2. Done",
                "SELECT 1\n  FROM a",
            ),
            (
                "beside the mark of a list",
                "- ```sql\n  SELECT 1\n  ```",
                "SELECT 1",
            ),
            (
                "line ends of Windows",
                "```sql\r\nSELECT 1\r\nFROM a;\r\n```\r\n",
                "SELECT 1\nFROM a",
            ),
            (
                "line ends of a terminal",
                "```sql\rSELECT 1\rFROM a\r```",
                "SELECT 1\nFROM a",
            ),
            ("a fence that does not end", "```sql\nSELECT 1", "SELECT 1"),
            (
                "all on one line",
                "Run ```no```\n```sql SELECT 1```",
                "SELECT 1",
            ),
            (
                "at the end of a line",
                "Query: ```sql\nSELECT 1\n  FROM a\n```\nIt counts.",
                "SELECT 1\n  FROM a",
            ),
            (
                "its end behind the code",
                "```sql\nSELECT 1\nFROM a```\nIt counts.",
                "SELECT 1\nFROM a",
            ),
            (
                "the code behind the language",
                "```sql SELECT 1\nFROM a\n```",
                "SELECT 1\nFROM a",
            ),
            (
                "a selection without the first line",
                "SELECT 1\n```\nIt counts `a`.",
                "SELECT 1",
            ),
            ("and its end", "SELECT 1```\nIt counts.", "SELECT 1"),
            (
                "marks that nobody sees",
                "\u{feff}```sql\nSELECT 1\n\u{200b}```\nIt counts.",
                "SELECT 1",
            ),
            (
                "a quote",
                "> Here:\n> ```sql\n> SELECT 1\n>   WHERE 2\n> > 1\n> ```\n> It counts.",
                "SELECT 1\n  WHERE 2\n> 1",
            ),
            (
                "the first that is a statement",
                "```\n```\n```text\na(id)\n```\n```sql\nSELECT 1\n```",
                "SELECT 1",
            ),
            (
                "tildes in it",
                "```sql\nSELECT 1 -- ~~~ all ~~~\n```",
                "SELECT 1 -- ~~~ all ~~~",
            ),
            (
                "of its own language before a sample",
                "```json\nselect\n```\n```sql\nSELECT 1\n```",
                "SELECT 1",
            ),
            (
                "one that writes",
                "```sql\nDROP TABLE a\n```",
                "DROP TABLE a",
            ),
            (
                "comments keep their lines",
                "```sql\n-- all of them\nSELECT 1 -- one\nFROM a; \n\n```",
                "-- all of them\nSELECT 1 -- one\nFROM a",
            ),
        ] {
            let read = read_answer(pasted, AnswerLanguage::Sql);
            assert_eq!(read, PastedAnswer::Block(statement.into()), "{what}");
        }
    }

    #[test]
    fn pasted_answer_without_a_code_block_is_all_of_it() {
        for (what, pasted, statement) in [
            ("a statement", " SELECT 1;\n", "SELECT 1"),
            ("a mark that nobody sees", "\u{feff}SELECT 1", "SELECT 1"),
            ("its last word", "SELECT 1 -- all.", "SELECT 1 -- all."),
            ("the other comment", "SELECT 1 # all.", "SELECT 1 # all."),
            (
                "tildes in a comment",
                "SELECT 1\n-- ~~~ paid ones ~~~\nWHERE a = 2",
                "SELECT 1\n-- ~~~ paid ones ~~~\nWHERE a = 2",
            ),
            (
                "fences in a text",
                "SELECT 1 WHERE a LIKE '~~~%' OR a LIKE '```%'",
                "SELECT 1 WHERE a LIKE '~~~%' OR a LIKE '```%'",
            ),
            (
                "what it says first",
                "-- all\n/* of\nthem */ (select 1)",
                "-- all\n/* of\nthem */ (select 1)",
            ),
            ("the label over a block", "sql\nSELECT 1", "SELECT 1"),
            (
                "the label and the button",
                "SQL\nCopy code\nSELECT 1\n",
                "SELECT 1",
            ),
        ] {
            let read = read_answer(pasted, AnswerLanguage::Sql);
            assert_eq!(read, PastedAnswer::Code(statement.into()), "{what}");
        }
    }

    #[test]
    fn pasted_answer_is_no_sentence() {
        for sentence in [
            "I need the tables first.\nWhich ones?",
            "Use `SELECT 1`.",
            "`orders` has no such column",
            "With these tables:\nit cannot be told.",
            "先に表を見せてください",
            "SELECT 1;\n\nこれは件数を数えます。",
        ] {
            for language in [AnswerLanguage::Sql, AnswerLanguage::Jq] {
                let read = read_answer(sentence, language);
                assert_eq!(read, PastedAnswer::Text(sentence.into()));
                // Nor is it one in a code block.
                let in_a_block = format!("```\n{sentence}\n```");
                assert_eq!(read_answer(&in_a_block, language), PastedAnswer::Nothing);
            }
        }
        for nothing in [
            "",
            " \r\n",
            "```sql\n```",
            "SQL:\n```sql\n \n```\nThat is it.",
        ] {
            for language in [AnswerLanguage::Sql, AnswerLanguage::Jq] {
                assert_eq!(read_answer(nothing, language), PastedAnswer::Nothing);
            }
        }
    }

    #[test]
    fn pasted_answer_in_jq_is_the_filter_without_its_command() {
        for (what, pasted, filter) in [
            (
                "several lines with comments",
                "```jq\n# open ones\n.items[] # each\n| .id\n```",
                "# open ones\n.items[] # each\n| .id",
            ),
            (
                "the command",
                "```bash\njq '.items[].id'\n```",
                ".items[].id",
            ),
            (
                "its options and a file",
                "```sh\njq -r --compact-output '.[] | .id' orders.json\n```",
                ".[] | .id",
            ),
            (
                "behind a pipe, over lines",
                "```bash\ncurl -s 'https://api.example.com/x' \\\n  | jq -r \\\n  '\n    .a\n  '\n```",
                ".a",
            ),
            ("a quote in it", r#"jq '.a | "it'\''s"'"#, r#".a | "it's""#),
            ("more commands", "jq '.a' f.json | sed 's/b//'", ".a"),
            ("a file with a blank", "jq '.a' 'my file.json'", ".a"),
            (
                "the other quotes",
                r#"jq -r ".items[] | \"\(.id) \$x\"" f.json"#,
                r#".items[] | "\(.id) $x""#,
            ),
            (
                "a comment before it",
                "```bash\n# the ids\njq '.a # b\n| .c' f.json\n```",
                ".a # b\n| .c",
            ),
            // An option with a value of its own is nothing kurama has.
            (
                "a variable",
                "jq --arg id '7' '.a[$id]'",
                "jq --arg id '7' '.a[$id]'",
            ),
            ("a name in capitals", "INDEX(.[]; .id)", "INDEX(.[]; .id)"),
            (
                "behind a sample of the response",
                "It is like\n```json\n{\"a\": [1]}\n```\nso\n```jq\n.a[]\n```",
                ".a[]",
            ),
            ("a filter with quotes", r#".a | "x'y'z""#, r#".a | "x'y'z""#),
        ] {
            let (PastedAnswer::Block(read) | PastedAnswer::Code(read)) =
                read_answer(pasted, AnswerLanguage::Jq)
            else {
                panic!("{what} is no filter");
            };
            assert_eq!(read, filter, "{what}");
        }
    }
}
