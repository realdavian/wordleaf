//! Web and mail addresses written without any markup, found the way GitHub finds them. They stay as they are.

use std::ops::Range;

use super::scripts::is_wide_punctuation;

pub(super) fn addresses(text: &str) -> Vec<Range<usize>> {
    let mut found: Vec<Range<usize>> = Vec::new();
    for (at, character) in text.char_indices() {
        let after = found.last().map_or(0, |last| last.end);
        if at < after {
            continue;
        }
        let range = match character {
            'h' | 'H' | 'f' | 'F' | 'w' | 'W' => web_address(text, at),
            '@' => mail_address(text, at, after),
            _ => None,
        };
        found.extend(range);
    }
    found
}

const BEGINNINGS: [&str; 4] = ["http://", "https://", "ftp://", "www."];

fn web_address(text: &str, at: usize) -> Option<Range<usize>> {
    let rest = &text[at..];
    let beginning = BEGINNINGS
        .into_iter()
        .find(|beginning| begins_with(rest, beginning))?;
    // GitHub takes the letters before `://` for the scheme, so a letter there makes it another one; a
    // number does not. `www.` has to begin a word.
    let joins = |c: char| c.is_ascii_alphabetic() || c.is_ascii_digit() && beginning == "www.";
    if text[..at].ends_with(joins) {
        return None;
    }
    let length = rest
        .find(|c: char| c.is_whitespace() || "<>\"`\\".contains(c) || is_wide_punctuation(c))
        .unwrap_or(rest.len());
    let mut address = &rest[..length];
    // The punctuation of the sentence around it, and a bracket that was not opened inside it. The brackets
    // are counted once, however many of them are taken off.
    let unopened = |open, close| {
        let count = |sign| address.matches(sign).count();
        count(close).saturating_sub(count(open))
    };
    let (mut round, mut square) = (unopened('(', ')'), unopened('[', ']'));
    while let Some(last) = address.chars().next_back() {
        match last {
            ')' if round > 0 => round -= 1,
            ']' if square > 0 => square -= 1,
            last if "?!.,:;*_~'".contains(last) => {}
            _ => break,
        }
        address = &address[..address.len() - 1];
    }
    (address.len() > beginning.len()).then(|| at..at + address.len())
}

/// Whether GitHub makes a link of this bare address. Something like `tool@1.2.3` is kept as it is, but
/// is no link: a mail address ends in a letter.
pub(super) fn is_linked(address: &str) -> bool {
    !is_mail(address) || address.ends_with(|c: char| c.is_ascii_alphabetic())
}

/// Whether the address is a web address without its `http://`.
pub(super) fn is_www(address: &str) -> bool {
    begins_with(address, "www.")
}

/// GitHub makes a link of `www.…` only at the start of a line or after a space or one of these.
pub(super) fn may_come_before_www(c: char) -> bool {
    c.is_ascii_whitespace() || "*_~(".contains(c)
}

/// Whether the words after a `www.` address leave it as it is: a space, or the punctuation of a sentence
/// and then a space or the end. Anything else would be read as part of it, as it stands or with the `\`
/// it needs.
pub(super) fn ends_www(words: &str, more_follows: bool) -> bool {
    words
        .chars()
        .find(|&c| !"?!.,:;'\")".contains(c))
        .map_or(!more_follows, |c| c.is_ascii_whitespace())
}

fn is_mail(address: &str) -> bool {
    address.contains('@')
        && !BEGINNINGS
            .into_iter()
            .any(|start| begins_with(address, start))
}

fn begins_with(text: &str, beginning: &str) -> bool {
    text.get(..beginning.len())
        .is_some_and(|start| start.eq_ignore_ascii_case(beginning))
}

/// What of the words after a web address GitHub takes into it: all up to a space of ASCII or `<`, but for
/// the punctuation at the end.
pub(super) fn taken_in(following: &str) -> &str {
    let word = following.split(ends_an_address).next().unwrap_or_default();
    word.trim_end_matches(is_trailing)
}

fn ends_an_address(c: char) -> bool {
    c.is_ascii_whitespace() || c == '<'
}

/// Punctuation that GitHub leaves out of an address when it stands at its end.
fn is_trailing(c: char) -> bool {
    "?!.,:;*_~'\")".contains(c)
}

/// Whether GitHub would read what comes right after a bare address as part of it. Into a web address it
/// takes everything up to a space or `<`, and then lets go of the punctuation at the end.
pub(super) fn joins_after(address: &str, following: &str) -> bool {
    if is_mail(address) {
        let mut next = following.chars();
        match next.next() {
            Some('.') => next.next().is_some_and(|c| c.is_ascii_alphanumeric()),
            first => first.is_some_and(|c| c.is_ascii_alphanumeric() || "-_@".contains(c)),
        }
    } else {
        // Up to the first sign that stays: the rest of the text is not looked at.
        following
            .chars()
            .find(|&c| !is_trailing(c))
            .is_some_and(|c| !ends_an_address(c))
    }
}

/// Whether what comes right before would become part of the address, or take its link away.
pub(super) fn joins_before(address: &str, preceding: &str) -> bool {
    let mail = is_mail(address);
    preceding.chars().next_back().is_some_and(|c| {
        c.is_ascii_alphabetic() || mail && (c.is_ascii_digit() || ".+-_".contains(c))
    })
}

/// The address around the `@` at `at`, which does not begin before `after`.
fn mail_address(text: &str, at: usize, after: usize) -> Option<Range<usize>> {
    let part = |c: char| c.is_ascii_alphanumeric() || "._-".contains(c);
    let before = &text[after..at];
    let name = before.len() - before.trim_end_matches(|c| part(c) || c == '+').len();
    let rest = &text[at + 1..];
    let domain = &rest[..rest.find(|c| !part(c)).unwrap_or(rest.len())];
    let domain = domain.trim_end_matches(['.', '-', '_']);
    // At least two parts with a full stop between them, none empty.
    let dotted = domain.contains('.') && domain.split('.').all(|part| !part.is_empty());
    (name > 0 && dotted).then(|| at - name..at + 1 + domain.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(text: &str) -> Vec<&str> {
        addresses(text)
            .into_iter()
            .map(|range| &text[range])
            .collect()
    }

    #[test]
    fn web_addresses_end_before_the_punctuation_of_the_sentence() {
        assert_eq!(found("See http://a.com/x?y=1."), ["http://a.com/x?y=1"]);
        assert_eq!(
            found("(https://w.org/A_(b)), then"),
            ["https://w.org/A_(b)"]
        );
        assert_eq!(
            found("www.b.example: ftp://c!"),
            ["www.b.example", "ftp://c"]
        );
        assert_eq!(found("看https://x.com。好"), ["https://x.com"]);
        assert_eq!(
            found("**HTTPS://A.B** <http://c> "),
            ["HTTPS://A.B", "http://c"]
        );
    }

    #[test]
    fn a_number_before_the_scheme_does_not_hide_an_address() {
        assert_eq!(found("$5https://a.b/c"), ["https://a.b/c"]);
        assert_eq!(found("ahttps://a.b 5www.a.b"), [""; 0]);
    }

    #[test]
    fn what_would_become_part_of_an_address_is_told_by_the_kind_of_address() {
        let web = "http://a.b";
        for joined in ["x", "\\<", "`c`", ")x", ".x", "好", "\u{3000}"] {
            assert!(joins_after(web, joined), "{joined}");
        }
        for apart in ["", " x", "<br>", ".", "), then", "**", ";"] {
            assert!(!joins_after(web, apart), "{apart}");
        }
        for joined in ["x", "-x", ".b", "@b", "7"] {
            assert!(joins_after("a@b.cd", joined), "{joined}");
        }
        for apart in ["", ".", "好", "\\<", ")x"] {
            assert!(!joins_after("a@b.cd", apart), "{apart}");
        }
        assert!(joins_before(web, "see") && !joins_before(web, "5") && !joins_before(web, "看"));
        assert!(joins_before("a@b.cd", "5") && !joins_before("a@b.cd", "@"));
        assert!(is_linked(web) && is_linked("a@b.cd") && !is_linked("pkg@1.2.3"));
        assert_eq!(taken_in(")\\* x"), ")\\");
        assert_eq!(taken_in("), then"), "");
    }

    #[test]
    fn mail_addresses_are_found_too() {
        assert_eq!(found("Mail a.b+c@d-e.example."), ["a.b+c@d-e.example"]);
    }

    #[test]
    fn words_that_only_look_a_little_like_addresses_are_not() {
        for text in [
            "http:// alone",
            "awww.nice",
            "not.an.address",
            "a@b",
            "a@.p",
            "a@b..c",
            "@name",
            "www.\\+",
            "www.",
            "",
        ] {
            assert_eq!(found(text), [""; 0], "{text}");
        }
    }
}
