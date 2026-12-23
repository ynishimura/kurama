//! Which known names a misspelled one is close to, ignoring case.

/// How far `candidate` is from `wanted`, to sort by: a name holding `wanted`
/// first, then the ones a few edits away from a part of theirs, the shortest
/// first. `None` is too far to suggest.
pub fn name_distance(wanted: &str, candidate: &str) -> Option<(usize, usize)> {
    let (wanted, candidate) = (wanted.to_lowercase(), candidate.to_lowercase());
    // A few typos are tolerated; a short name only matches as a substring
    // and a long one does not widen the net.
    let tolerance = (wanted.chars().count() / 3).min(3);
    let distance = if candidate.contains(&wanted) {
        0
    } else {
        substring_distance(&wanted, &candidate)
    };
    (distance <= tolerance).then_some((distance, candidate.chars().count()))
}

/// The name closest to `wanted`, when one is close enough to suggest: one more
/// than twice as long only has `wanted` in it, as `note` has `n`.
pub fn closest_name<'a>(wanted: &str, names: impl IntoIterator<Item = &'a str>) -> Option<&'a str> {
    let longest = 2 * wanted.chars().count();
    names
        .into_iter()
        .filter_map(|name| Some((name_distance(wanted, name)?, name)))
        .filter(|((_, length), _)| *length <= longest)
        .min()
        .map(|(_, name)| name)
}

/// The smallest edit distance between `query` and any substring of
/// `candidate`.
fn substring_distance(query: &str, candidate: &str) -> usize {
    let query: Vec<char> = query.chars().collect();
    let candidate: Vec<char> = candidate.chars().collect();
    // row[j]: distance between query[..i] and candidate[..j]
    let mut row: Vec<usize> = (0..=candidate.len()).map(|_| 0).collect();
    for (i, q) in query.iter().enumerate() {
        let mut previous = row.clone();
        previous[0] = i;
        row[0] = i + 1;
        for j in 1..=candidate.len() {
            let substitution = previous[j - 1] + usize::from(candidate[j - 1] != *q);
            row[j] = (previous[j] + 1).min(row[j - 1] + 1).min(substitution);
        }
    }
    row.into_iter().min().unwrap_or(query.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_closest_name_is_the_nearest_then_the_shortest_in_any_case() {
        let columns = ["customer_id", "amount_usd", "amount", "Straße"];
        assert_eq!(closest_name("amout", columns), Some("amount"));
        assert_eq!(closest_name("AMOUT", columns), Some("amount"));
        assert_eq!(closest_name("strasse", columns), Some("Straße"));
        assert_eq!(closest_name("customer", columns), Some("customer_id"));
        assert_eq!(closest_name("region", columns), None);
        // In `amount` and `customer_id`, but close to neither.
        assert_eq!(closest_name("a", columns), None);
        assert_eq!(closest_name("tom", columns), None);
    }

    #[test]
    fn data_name_distance_grows_with_the_edits_up_to_a_third_of_the_name() {
        assert_eq!(name_distance("Amount", "net_amount"), Some((0, 10)));
        assert_eq!(name_distance("amout", "amount"), Some((1, 6)));
        assert_eq!(name_distance("amxyt", "amount"), None);
        // Three letters allow one edit, two allow none.
        assert_eq!(name_distance("idd", "id"), Some((1, 2)));
        assert_eq!(name_distance("ix", "id"), None);
    }

    #[test]
    fn substring_distance_matches_anywhere_in_the_candidate() {
        assert_eq!(substring_distance("issues/lst", "issues/list-for-repo"), 1);
        assert_eq!(substring_distance("lst", "issues/list-for-repo"), 1);
        assert_eq!(substring_distance("abc", "abc"), 0);
        assert_eq!(substring_distance("abc", "xyz"), 3);
        assert_eq!(substring_distance("abc", ""), 3);
        assert_eq!(substring_distance("", "abc"), 0);
    }
}
