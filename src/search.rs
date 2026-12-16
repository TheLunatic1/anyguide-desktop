//! Matches what a person asks for against the names of controls.

/// The lowest score that is safe to act on without asking.
pub const CONFIDENT: u32 = 60;

/// How well `name` answers `query`, from 0 (no match) to 100 (the same).
pub fn score(query: &str, name: &str) -> u32 {
    let (query, name) = (normalize(query), normalize(name));
    if query.is_empty() || name.is_empty() {
        return 0;
    }
    if query == name {
        return 100;
    }
    let wanted: Vec<&str> = query.split(' ').collect();
    let words: Vec<&str> = name.split(' ').collect();
    let hits = wanted.iter().filter(|w| words.contains(w)).count();
    if hits == wanted.len() {
        // Every word is there. Shorter names are closer to what was asked.
        return 90 - words.len().saturating_sub(hits).min(20) as u32;
    }
    if name.contains(&query) {
        return CONFIDENT;
    }
    (hits * 50 / wanted.len()) as u32
}

/// Lowercases and drops punctuation, so "Save &As..." equals "save as".
fn normalize(text: &str) -> String {
    // Combining marks carry meaning in scripts such as Bangla, so only ASCII
    // punctuation and the ellipsis are removed.
    let spaced: String = text
        .chars()
        .filter(|c| *c != '&')
        .map(|c| {
            if c == '…' || c.is_ascii_punctuation() {
                ' '
            } else {
                c
            }
        })
        .collect();
    let words: Vec<String> = spaced.split_whitespace().map(str::to_lowercase).collect();
    words.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ignores_case_and_punctuation() {
        assert_eq!(score("save as", "Save &As..."), 100);
        assert_eq!(score("Save as", "SAVE AS…"), 100);
    }

    #[test]
    fn prefers_the_closest_name() {
        assert!(score("save", "Save") > score("save", "Save as"));
        assert!(score("save", "Save as") > score("save", "Autosaved files"));
    }

    #[test]
    fn unrelated_or_empty_is_no_match() {
        assert_eq!(score("save", "Print"), 0);
        assert_eq!(score("", "Print"), 0);
        assert_eq!(score("...", "Print"), 0);
    }

    #[test]
    fn works_in_other_scripts() {
        assert_eq!(score("সংরক্ষণ করুন", "সংরক্ষণ করুন"), 100);
        assert_eq!(score("保存", "保存"), 100);
    }
}
