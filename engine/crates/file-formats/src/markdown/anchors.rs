//! Links to a heading of the same document. GitHub makes the address of a heading out of its words, so a
//! translated heading gets a new one, and the links to it have to follow.

use std::collections::HashMap;
use std::ops::Range;

use super::characters::stays_in_an_address;

/// The addresses of the headings, in order, by GitHub's rule. The names of emoji, such as `:rocket:`, are no
/// part of them and have to be left out before.
pub(super) fn heading_addresses(headings: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut taken: HashMap<String, u32> = HashMap::new();
    headings
        .into_iter()
        .map(|heading| {
            let words = address_of(&heading);
            let mut address = words.clone();
            while taken.contains_key(&address) {
                let number = taken.entry(words.clone()).or_default();
                *number += 1;
                address = format!("{words}-{number}");
            }
            taken.insert(address.clone(), 0);
            address
        })
        .collect()
}

/// Lower case; letters, digits, `-` and `_` stay, spaces become `-`, everything else goes.
fn address_of(heading: &str) -> String {
    heading
        .to_lowercase()
        .chars()
        .filter(|&c| c == ' ' || c == '-' || stays_in_an_address(c))
        .map(|c| if c == ' ' { '-' } else { c })
        .collect()
}

/// What a destination such as `#in%20short` points at, or `None` when it leads elsewhere.
pub(super) fn fragment(destination: &str) -> Option<String> {
    let mut rest = destination.strip_prefix('#')?.as_bytes();
    let mut bytes = Vec::with_capacity(rest.len());
    while let Some((&first, after)) = rest.split_first() {
        let coded = (first == b'%')
            .then(|| after.get(..2))
            .flatten()
            .and_then(|two| std::str::from_utf8(two).ok())
            .and_then(|two| u8::from_str_radix(two, 16).ok());
        bytes.push(coded.unwrap_or(first));
        rest = &after[if coded.is_some() { 2 } else { 0 }..];
    }
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// Where the destination stands in `markup`, after the `](` or `]:` that leads up to it.
pub(super) fn destination_in(markup: &str, leading: &str) -> Option<Range<usize>> {
    let mut start = markup.find(leading)? + leading.len();
    let spaces = markup[start..].len() - markup[start..].trim_ascii_start().len();
    start += spaces;
    let rest = &markup[start..];
    if let Some(inside) = rest.strip_prefix('<') {
        let length = inside.find('>')?;
        return Some(start + 1..start + 1 + length);
    }
    let mut open = 0u32;
    let length = rest
        .find(|c: char| {
            match c {
                '(' => open += 1,
                ')' if open == 0 => return true,
                ')' => open -= 1,
                _ => {}
            }
            c.is_ascii_whitespace()
        })
        .unwrap_or(rest.len());
    (length > 0).then(|| start..start + length)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(headings: &[&str]) -> Vec<String> {
        heading_addresses(headings.iter().map(|heading| (*heading).into()))
    }

    #[test]
    fn a_heading_is_addressed_by_its_words() {
        assert_eq!(
            of(&[
                "Why should I use `ripgrep`?",
                "C++ & Rust_2 - now",
                "安装 说明",
                "Ünd ẞ"
            ]),
            [
                "why-should-i-use-ripgrep",
                "c--rust_2---now",
                "安装-说明",
                "ünd-ß"
            ]
        );
    }

    #[test]
    fn emoji_and_colons_are_left_out() {
        assert_eq!(
            of(&["🚀 Start", "Start: now", "std::vector::push_back"]),
            ["-start", "start-now", "stdvectorpush_back"]
        );
    }

    #[test]
    fn headings_of_one_name_are_numbered() {
        assert_eq!(
            of(&["Use", "Use", "Use 1", "Use"]),
            ["use", "use-1", "use-1-1", "use-2"]
        );
    }

    #[test]
    fn only_a_destination_within_the_document_has_a_fragment() {
        assert_eq!(fragment("#installation").as_deref(), Some("installation"));
        assert_eq!(fragment("#%E5%AE%89%20a%2").as_deref(), Some("安 a%2"));
        assert_eq!(fragment("guide.md#installation"), None);
        assert_eq!(fragment("https://a.example/#x"), None);
    }

    #[test]
    fn the_destination_is_found_behind_what_leads_up_to_it() {
        let cases = [
            ("](#a)", "](", "#a"),
            ("](  #a(b) \"t\")", "](", "#a(b)"),
            ("](<#a b> 't')", "](", "#a b"),
            ("[x]: #a \"t\"", "]:", "#a"),
            ("[x]:\n  <#a>", "]:", "#a"),
        ];
        for (markup, leading, destination) in cases {
            let found = destination_in(markup, leading).map(|range| &markup[range]);
            assert_eq!(found, Some(destination), "{markup}");
        }
        assert_eq!(destination_in("]", "]("), None);
    }
}
