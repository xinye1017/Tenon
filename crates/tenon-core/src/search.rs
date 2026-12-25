use std::ops::Range;

/// 不区分大小写地查找互不重叠的匹配，返回 `text` 的字节范围。
pub fn find_matches(text: &str, query: &str, limit: usize) -> Vec<Range<usize>> {
    let needle: Vec<char> = query.chars().flat_map(char::to_lowercase).collect();
    if needle.is_empty() {
        return Vec::new();
    }
    let mut matches = Vec::new();
    let mut end = 0;
    for (start, first) in text.char_indices() {
        if matches.len() == limit {
            break;
        }
        if start < end || first.to_lowercase().next() != Some(needle[0]) {
            continue;
        }
        if let Some(length) = match_length(&text[start..], &needle) {
            end = start + length;
            matches.push(start..end);
        }
    }
    matches
}

fn match_length(text: &str, needle: &[char]) -> Option<usize> {
    let mut remaining = needle;
    for (index, character) in text.char_indices() {
        for folded in character.to_lowercase() {
            let (expected, rest) = remaining.split_first()?;
            if *expected != folded {
                return None;
            }
            remaining = rest;
        }
        if remaining.is_empty() {
            return Some(index + character.len_utf8());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::find_matches;

    #[test]
    fn finds_case_insensitive_matches_at_original_offsets() {
        let text = "Tenon 榫卯 tenon İtenon";
        let found: Vec<_> = find_matches(text, "TENON", 10)
            .into_iter()
            .map(|range| &text[range])
            .collect();
        assert_eq!(found, ["Tenon", "tenon", "tenon"]);
        assert_eq!(find_matches(text, "榫卯", 10), vec![6..12]);
    }

    #[test]
    fn matches_do_not_overlap_and_are_bounded() {
        assert_eq!(find_matches("aaaa", "aa", 10), vec![0..2, 2..4]);
        assert_eq!(find_matches("aaaa", "a", 3).len(), 3);
        assert!(find_matches("aaaa", "", 3).is_empty());
    }
}
