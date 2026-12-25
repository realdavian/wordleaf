//! What of a piece of text is words that a reader of the page sees. Code, addresses, formulas and the names
//! of emoji are none.

use std::ops::Range;

use super::addresses::addresses;
use super::prices::is_formula;

/// Whether there is a letter that is no part of an address, a formula or an emoji's name.
pub(super) fn has_words(text: &str) -> bool {
    let text = without_formulas(text);
    without(&text, &emoji_names(&text), " ")
        .split_whitespace()
        .any(|token| {
            let token = without(token, &addresses(token), "");
            !token.contains("://") && token.chars().any(char::is_alphabetic)
        })
}

/// The text with something else in these places, which are in order.
fn without(text: &str, places: &[Range<usize>], instead: &str) -> String {
    let mut kept = String::with_capacity(text.len());
    let mut at = 0;
    for place in places {
        kept.push_str(&text[at..place.start]);
        kept.push_str(instead);
        at = place.end;
    }
    kept.push_str(&text[at..]);
    kept
}

/// Where the names of emoji stand, such as `:tada:` or `:+1:`.
pub(super) fn emoji_names(text: &str) -> Vec<Range<usize>> {
    let is_name = |name: &str| {
        !name.is_empty()
            && name
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"_+-".contains(&b))
            && (name.bytes().any(|b| b.is_ascii_lowercase()) || name == "+1" || name == "-1")
    };
    let colons: Vec<usize> = text.match_indices(':').map(|(at, _)| at).collect();
    let mut names: Vec<Range<usize>> = Vec::new();
    for pair in colons.windows(2) {
        let (from, to) = (pair[0], pair[1]);
        let after_the_last = names.last().is_none_or(|last| from >= last.end);
        // Inside a word, such as in `a:b:c` or `std::vector::new`, it is none. Scripts written without spaces
        // have it right beside their letters.
        let after_a_colon =
            text[..from].ends_with(':') && names.last().is_none_or(|last| last.end != from);
        let in_a_word = after_a_colon
            || text[..from].ends_with(|c: char| c.is_ascii_alphanumeric())
            || text[to + 1..].starts_with(|c: char| c.is_ascii_alphanumeric());
        if after_the_last && !in_a_word && is_name(&text[from + 1..to]) {
            names.push(from..to + 1);
        }
    }
    names
}

/// Without `$$…$$`, and without `$…$` on one line where neither sign has a space inside it.
fn without_formulas(text: &str) -> String {
    let parts: Vec<&str> = text.split("$$").collect();
    let mut kept = String::new();
    for (at, part) in parts.iter().enumerate() {
        let is_formula = at % 2 == 1 && at + 1 < parts.len();
        kept.push_str(if is_formula { " " } else { part });
    }
    let line = |line: &str| {
        let parts: Vec<&str> = line.split('$').collect();
        let mut kept = parts[0].to_string();
        let mut at = 1;
        while at < parts.len() {
            let inside = parts[at];
            let closes = at + 1 < parts.len()
                && !inside.is_empty()
                && inside.trim() == inside
                && is_formula(
                    kept.chars().next_back(),
                    inside,
                    parts[at + 1].chars().next(),
                );
            if closes {
                kept.push(' ');
                kept.push_str(parts[at + 1]);
                at += 2;
            } else {
                kept.push('$');
                kept.push_str(inside);
                at += 1;
            }
        }
        kept
    };
    kept.split('\n').map(line).collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_are_letters_outside_addresses_formulas_and_emoji_names() {
        for text in [
            "a",
            "Read :this now",
            "a:b:c",
            "costs $5 and $6 more",
            "水",
            "x$y",
            "$0.10 / $0.50 for 100 ($0.50)",
            "US$5 and US$10",
        ] {
            assert!(has_words(text), "{text:?}");
        }
        for text in [
            "",
            "10:30",
            "12 + 3",
            ":tada: :+1:",
            "https://a.example/b",
            "www.a.example",
            "me@a.example",
            "$x^2$",
            "$$\ny = x\n$$",
            "<>",
        ] {
            assert!(!has_words(text), "{text:?}");
        }
    }

    #[test]
    fn emoji_names_are_found() {
        let text = "Done :white_check_mark::+1: at 10:30: no, std::vector::new, 完成:tada:了";
        let names: Vec<&str> = emoji_names(text).into_iter().map(|at| &text[at]).collect();

        assert_eq!(names, [":white_check_mark:", ":+1:", ":tada:"]);
    }
}
