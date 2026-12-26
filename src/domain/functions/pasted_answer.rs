//! What is taken of an AI's answer that a person pastes: its first code
//! block, or all of it where it has none.

/// What the answer is asked in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnswerLanguage {
    Sql,
    Jq,
}

#[derive(Debug, PartialEq, Eq)]
pub struct PastedAnswer {
    /// The statement or the filter; empty when nothing was pasted.
    pub code: String,
    /// It was in a code block, so it is one whole.
    pub is_block: bool,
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

pub fn read_answer(pasted: &str, language: AnswerLanguage) -> PastedAnswer {
    let text = pasted.replace("\r\n", "\n").replace('\r', "\n");
    let block = first_block(&text);
    let is_block = block.is_some();
    let mut code = block.as_deref().unwrap_or(&text).trim();
    while let Some((label, rest)) = code.split_once('\n')
        && is_label(label)
    {
        code = rest.trim_start();
    }
    let code = match language {
        AnswerLanguage::Sql => code.trim_end_matches([';', ' ', '\n']).to_owned(),
        AnswerLanguage::Jq => filter_of_command(code).unwrap_or_else(|| code.to_owned()),
    };
    PastedAnswer { code, is_block }
}

fn is_label(line: &str) -> bool {
    LABELS.contains(&line.trim().to_ascii_lowercase().as_str())
}

/// What is between the first fence and the one that ends it, or the end.
fn first_block(text: &str) -> Option<String> {
    let mut lines = text.lines();
    let (indent, fence, rest) = lines.by_ref().find_map(opening_fence)?;
    if let Some((code, _)) = rest.split_once(fence) {
        // All on one line, the language too.
        let labelled = code.split_once(' ').filter(|(word, _)| is_label(word));
        return Some(labelled.map_or(code, |(_, code)| code).to_owned());
    }
    let ends = |line: &str| {
        let line = line.trim();
        line.starts_with(fence) && line.trim_start_matches(&fence[..1]).is_empty()
    };
    let block = lines.take_while(|line| !ends(line));
    // Of a list, the block is as far to the right as its fence.
    let dedented = block.map(|line| {
        let blanks = line.len() - line.trim_start_matches(' ').len();
        &line[blanks.min(indent)..]
    });
    Some(dedented.collect::<Vec<_>>().join("\n"))
}

/// How far to the right a fence is, the fence, and what follows it. The mark of
/// a list can be before it.
fn opening_fence(line: &str) -> Option<(usize, &str, &str)> {
    let is_before = |c: char| c.is_whitespace() || c.is_ascii_digit() || ".)-*+".contains(c);
    let start = line.trim_start_matches(is_before);
    let mark = ["`", "~"]
        .into_iter()
        .find(|mark| start.starts_with(&mark.repeat(3)))?;
    let rest = start.trim_start_matches(mark);
    let indent = line.len() - start.len();
    Some((indent, &start[..start.len() - rest.len()], rest))
}

/// The filter of `jq '…'`, alone or behind a pipe: what is between its quotes.
fn filter_of_command(code: &str) -> Option<String> {
    let is_first = |before: &str| before.is_empty() || before.trim_end().ends_with('|');
    let mut calls = code.match_indices("jq ").map(|(at, _)| code.split_at(at));
    let (_, call) = calls.find(|(before, _)| is_first(before))?;
    let (options, quoted) = call["jq ".len()..].split_once('\'')?;
    let are_options = options
        .split_whitespace()
        .all(|word| word.starts_with('-') || word == "\\");
    let (filter, _) = quoted.rsplit_once('\'')?;
    are_options.then(|| filter.replace(r"'\''", "'").trim().to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn taken(pasted: &str, language: AnswerLanguage) -> (String, bool) {
        let PastedAnswer { code, is_block } = read_answer(pasted, language);
        (code, is_block)
    }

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
                "comments keep their lines",
                "```sql\n-- all of them\nSELECT 1 -- one\nFROM a; \n\n```",
                "-- all of them\nSELECT 1 -- one\nFROM a",
            ),
        ] {
            let read = taken(pasted, AnswerLanguage::Sql);
            assert_eq!(read, (statement.to_owned(), true), "{what}");
        }
    }

    #[test]
    fn pasted_answer_without_a_code_block_is_all_of_it() {
        for (what, pasted, statement) in [
            ("a statement", " SELECT 1;\n", "SELECT 1"),
            ("the label over a block", "sql\nSELECT 1", "SELECT 1"),
            (
                "the label and the button",
                "SQL\nCopy code\nSELECT 1\n",
                "SELECT 1",
            ),
            (
                "only sentences, for the person to see",
                "I need the tables first.\nWhich ones?",
                "I need the tables first.\nWhich ones?",
            ),
            ("code in a sentence", "Use `SELECT 1`.", "Use `SELECT 1`."),
            ("nothing", " \r\n", ""),
        ] {
            let read = taken(pasted, AnswerLanguage::Sql);
            assert_eq!(read, (statement.to_owned(), false), "{what}");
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
            // An option with a value of its own is nothing kurama has.
            (
                "a variable",
                "jq --arg id '7' '.a[$id]'",
                "jq --arg id '7' '.a[$id]'",
            ),
            ("a filter with quotes", r#".a | "x'y'z""#, r#".a | "x'y'z""#),
        ] {
            assert_eq!(taken(pasted, AnswerLanguage::Jq).0, filter, "{what}");
        }
    }
}
