//! The names of tables and columns that a message can repeat, alone and as a
//! list of the ones there are.
use std::fmt;

/// A name a message can repeat: letters of any script, digits, `_`, `-`, `.`
/// and spaces. Any other one can be a signed URL, or change how the message reads. Shown as SQL has
/// it, each part in quotes of its own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlainName(String);

impl PlainName {
    /// `parts` are a table and its column, for example.
    pub fn of(parts: &[&str]) -> Option<Self> {
        let plain = |c: char| c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | ' ');
        let length: usize = parts.iter().map(|part| part.chars().count()).sum();
        let is_plain = length <= 64 && parts.iter().all(|part| part.chars().all(plain));
        is_plain.then(|| Self(format!("\"{}\"", parts.join("\".\""))))
    }
}

impl fmt::Display for PlainName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Names a message lists: the first ten it can repeat, and whether there are
/// more.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NameList {
    names: Vec<PlainName>,
    more: bool,
}

impl NameList {
    /// `None` when there is no name a message can repeat.
    pub fn of(names: impl IntoIterator<Item = Option<PlainName>>) -> Option<Self> {
        let all: Vec<_> = names.into_iter().collect();
        let names: Vec<_> = all.iter().flatten().take(10).cloned().collect();
        (!names.is_empty()).then_some(Self {
            more: names.len() < all.len(),
            names,
        })
    }
}

impl fmt::Display for NameList {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let names: Vec<_> = self.names.iter().map(PlainName::to_string).collect();
        let more = if self.more { " and more" } else { "" };
        write!(f, "{}{more}", names.join(", "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_name_is_one_a_message_can_repeat() {
        let shown = |parts: &[&str]| PlainName::of(parts).map(|name| name.to_string());
        for name in [
            "amount",
            "net-amount 2026",
            "order.2026-08",
            "売上_合計",
            "Größe",
            "العدد",
        ] {
            assert_eq!(shown(&[name]), Some(format!("\"{name}\"")));
        }
        assert_eq!(shown(&["o", "id"]).as_deref(), Some(r#""o"."id""#));
        assert!(shown(&["x".repeat(64).as_str()]).is_some());
        for name in [
            "https://user:PW@host/x",
            "s3://b/k?X-Amz-Signature=0a",
            "a\nb",
            "a\u{1b}[31mb",
            "a\u{202e}b",
            "a\"b",
            "a'b",
            "x".repeat(65).as_str(),
        ] {
            assert_eq!(shown(&["o", name]), None, "{name:?}");
        }
    }

    #[test]
    fn plain_name_list_has_at_most_ten_names() {
        let listed = |names: &[&str]| {
            NameList::of(names.iter().map(|name| PlainName::of(&[name])))
                .map(|names| names.to_string())
        };
        assert_eq!(listed(&["id", "note"]).unwrap(), r#""id", "note""#);
        assert_eq!(listed(&["id", "a\nb"]).unwrap(), r#""id" and more"#);
        assert_eq!(listed(&["a\nb"]), None);
        let names: Vec<_> = (1..=11).map(|n| format!("c{n}")).collect();
        let names: Vec<_> = names.iter().map(String::as_str).collect();
        let ten = listed(&names[..10]).unwrap();
        assert!(ten.ends_with(r#", "c10""#), "{ten}");
        assert_eq!(listed(&names).unwrap(), format!("{ten} and more"));
    }
}
