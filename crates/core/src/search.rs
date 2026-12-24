//! Finds entries of a list by part of their title.

/// How far apart a title has these letters, in this order. None if it does not have them.
fn spread(title: &str, letters: &str) -> Option<usize> {
    let (mut first, mut at) = (None, 0);
    for letter in letters.chars() {
        let found = at + title[at..].find(letter)?;
        first.get_or_insert(found);
        at = found + letter.len_utf8();
    }
    Some(at - first?)
}

/// The places of the titles that fit, best first. Every word has to appear, and better matches of
/// the first word come first. If nothing has them, the letters are enough, as in `rcpt` for a
/// receipt.
pub fn search<T: AsRef<str>>(titles: &[T], query: &str) -> Vec<usize> {
    let query = query.to_lowercase();
    let words: Vec<&str> = query.split_whitespace().collect();
    let Some(word) = words.first() else { return (0..titles.len()).collect() };
    let titles: Vec<String> = titles.iter().map(|title| title.as_ref().to_lowercase()).collect();
    let rank = |title: &str| match title.split(|c: char| !c.is_alphanumeric()).any(|part| part.starts_with(word)) {
        _ if title.starts_with(word) => 0,
        true => 1,
        false => 2,
    };
    let mut found: Vec<usize> = (0..titles.len()).filter(|at| words.iter().all(|word| titles[*at].contains(word))).collect();
    found.sort_by_key(|at| rank(&titles[*at])); // Equals keep their order.
    if found.is_empty() {
        let letters = words.concat();
        let mut near: Vec<(usize, usize)> = (0..titles.len()).filter_map(|at| Some((spread(&titles[at], &letters)?, at))).collect();
        near.sort();
        found = near.into_iter().map(|(_, at)| at).collect();
    }
    found
}

#[cfg(test)]
mod tests {
    use super::search;

    fn among<'a>(titles: &[&'a str], query: &str) -> Vec<&'a str> {
        search(titles, query).into_iter().map(|at| titles[at]).collect()
    }

    const ITEMS: &[&str] = &["Split right", "Split down", "New tab", "Close pane", "feat/tab-strip", "Rename tab"];

    #[test]
    fn an_empty_query_keeps_every_item_in_its_order() {
        assert_eq!(among(ITEMS, "  "), ITEMS);
    }

    #[test]
    fn a_match_at_the_start_comes_first_then_one_at_the_start_of_a_word() {
        assert_eq!(among(&["Rapid", "Pick a pi", "Pine"], "pi"), ["Pick a pi", "Pine", "Rapid"]);
        assert_eq!(among(ITEMS, "tab"), ["New tab", "feat/tab-strip", "Rename tab"]);
    }

    #[test]
    fn case_does_not_matter_and_every_word_has_to_match() {
        assert_eq!(among(ITEMS, "SPLIT d"), ["Split down"]);
        assert!(among(ITEMS, "split pane").is_empty());
    }

    #[test]
    fn letters_in_order_are_enough_when_nothing_contains_the_query() {
        assert_eq!(among(&["feat/receipt-ocr", "refactor/parser", "main"], "rcpt"), ["feat/receipt-ocr"]);
        assert_eq!(among(&["fix/old-csv-tools", "feat/csv-import"], "csvi"), ["feat/csv-import"]);
        assert_eq!(among(&["c--s--v", "cs-v"], "csv"), ["cs-v", "c--s--v"], "the closest together first");
        assert_eq!(among(&["c-s-v", "csv"], "csv"), ["csv"], "not when something does contain it");
        assert!(among(&["main"], "xyz").is_empty());
    }
}
