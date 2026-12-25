//! Where the tables of config.toml's document print and which comments belong to them: the positions of headers, the first header of a unit, and the text without the lines of a unit or a key.

use std::ops::Range;

use toml_edit::{Decor, Document, Item, Key, Table, Value};

/// `text`, which is TOML, without the headers and keys of what `keys` names.
/// The comment lines right above each go with it, and so do the ones right
/// after the last key of a header before the next blank line (none when no
/// blank line follows them: those sit right above the next header and are
/// its). Every other line stays, a file's opening comment included; of two
/// blank lines that meet, one goes. `None` for a key that has no lines of its
/// own in an inline table.
pub(super) fn without(text: &str, keys: &[Key]) -> Option<String> {
    let doc = Document::parse(text).expect("the text is TOML");
    let (last, parents) = keys.split_last().expect("a key");
    let parent = parents
        .iter()
        .try_fold(doc.as_item(), |item, key| item.get(key.get()))
        .expect("the text has the table");
    let (key, item) = parent
        .as_table_like()
        .and_then(|table| table.get_key_value(last.get()))
        .expect("the text has the key");
    if parent.is_inline_table() && !has_own_lines(text, key, item) {
        return None;
    }
    let mut cuts: Vec<Range<usize>> = match item {
        Item::Value(value) => vec![lines(text, key.leaf_decor(), place(value))],
        // `session_cache.enabled = true` prints no header.
        Item::Table(table) if table.is_dotted() => table
            .get_values()
            .into_iter()
            .map(|(path, value)| {
                let key = path.last().expect("a value has a key");
                lines(text, key.leaf_decor(), place(value))
            })
            .collect(),
        _ => Vec::new(),
    };
    cuts.extend(headers(item).map(|header| {
        let own = header.span().expect("a header of the text");
        let values = header.get_values().into_iter();
        let end = values.map(|(_, value)| place(value).end).max();
        let mut cut = lines(text, header.decor(), own.start..end.unwrap_or(own.end));
        let after = &text[cut.end..];
        let comments = leading(after, is_comment);
        if after[comments..].lines().next().is_none_or(is_blank) {
            cut.end += comments;
        }
        cut
    }));
    cuts.sort_by_key(|cut| cut.start);
    let mut left = text.to_owned();
    for mut cut in cuts.into_iter().rev() {
        let (above, below) = (&left[..cut.start], &left[cut.end..]);
        if above.is_empty() {
            cut.end += leading(below, is_blank);
        } else if below.lines().next().is_none_or(is_blank) {
            let line = above.split_inclusive('\n').next_back();
            cut.start -= line.filter(|line| is_blank(line)).map_or(0, str::len);
        }
        left.replace_range(cut, "");
    }
    Some(left)
}

/// Whether nothing but a comma and a comment is on the lines of an entry of an
/// inline table.
fn has_own_lines(text: &str, key: &Key, item: &Item) -> bool {
    let (Some(key), Some(value)) = (key.span(), item.span()) else {
        return false;
    };
    let before = text[..key.start].rsplit('\n').next().unwrap_or_default();
    let after = text[value.end..].lines().next().unwrap_or_default().trim();
    let after = after.strip_prefix(',').unwrap_or(after).trim_start();
    is_blank(before) && (after.is_empty() || is_comment(after))
}

fn place(value: &Value) -> Range<usize> {
    value.span().expect("a value of the text")
}

/// The whole lines of what is at `own`, with the comment lines right above:
/// those of `decor`, what is in front of it, after its last blank line. In an
/// inline table the first is the rest of the line of the entry before.
fn lines(text: &str, decor: &Decor, own: Range<usize>) -> Range<usize> {
    let start = text[..own.start].rfind('\n').map_or(0, |end| end + 1);
    let above = decor.prefix().and_then(|prefix| prefix.span());
    let from = above.map_or(start, |above| above.start.min(start));
    let shared = !text[..from].is_empty() && !text[..from].ends_with('\n');
    let comment: usize = text[from..start]
        .split_inclusive('\n')
        .skip(usize::from(shared))
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .take_while(|line| !is_blank(line))
        .map(str::len)
        .sum();
    let end = text[own.end..].find('\n');
    start - comment..end.map_or(text.len(), |end| own.end + end + 1)
}

/// The length of the first lines of `text` that are such as `line` says.
fn leading(text: &str, line: fn(&str) -> bool) -> usize {
    let lines = text.split_inclusive('\n');
    lines.take_while(|text| line(text)).map(str::len).sum()
}

fn is_blank(line: &str) -> bool {
    line.trim().is_empty()
}

fn is_comment(line: &str) -> bool {
    line.trim_start().starts_with('#')
}

/// The tables under `item` that print a header of their own.
fn headers(item: &Item) -> impl Iterator<Item = &Table> {
    tables(item)
        .into_iter()
        .filter(|table| !table.is_implicit() && !table.is_dotted())
}

/// The first table under `item` to print a header.
pub(super) fn first_header(item: &Item) -> Option<&Table> {
    headers(item).min_by_key(|table| table.position())
}

/// The table printing a header that the input puts first, where the
/// replacement's comments go.
pub(super) fn first_header_mut(item: &mut Item) -> Option<&mut Table> {
    let table = item.as_table_mut()?;
    if !table.is_implicit() {
        return Some(table);
    }
    table
        .iter_mut()
        .find_map(|(_, child)| first_header_mut(child))
}

/// Every table under `item`, itself included.
fn tables(item: &Item) -> Vec<&Table> {
    let mut found = Vec::new();
    match item {
        Item::Table(table) => {
            found.push(table);
            for (_, child) in table.iter() {
                found.extend(tables(child));
            }
        }
        Item::ArrayOfTables(array) => {
            for table in array.iter() {
                found.push(table);
                for (_, child) in table.iter() {
                    found.extend(tables(child));
                }
            }
        }
        _ => {}
    }
    found
}

/// Where the first header of `item` is in the file.
pub(super) fn first_position(item: &Item) -> Option<isize> {
    tables(item).into_iter().filter_map(Table::position).min()
}

/// A position after every header of the document.
pub(super) fn next_position(root: &Item) -> isize {
    tables(root)
        .into_iter()
        .filter_map(Table::position)
        .max()
        .map_or(0, |last| last + 1)
}

/// Forget where the input put its headers: the tables then follow the one
/// they are placed after.
pub(super) fn clear_positions(item: &mut Item) {
    match item {
        Item::Table(table) => {
            table.set_position(None);
            for (_, child) in table.iter_mut() {
                clear_positions(child);
            }
        }
        Item::ArrayOfTables(array) => {
            for table in array.iter_mut() {
                table.set_position(None);
                for (_, child) in table.iter_mut() {
                    clear_positions(child);
                }
            }
        }
        _ => {}
    }
}
