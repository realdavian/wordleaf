//! The little of HTML that a Markdown file needs read: the words that its tags show, and the links within
//! the page.

use std::ops::Range;

use super::words::has_words;

/// Elements of HTML whose content is code, or is not shown.
const NOT_WORDS: [&str; 8] = ["code", "kbd", "pre", "samp", "script", "style", "tt", "var"];

/// The attributes of a tag that a reader sees: a picture's description and what shows on hovering.
const SEEN_ATTRIBUTES: [&str; 2] = ["alt", "title"];

/// The words that a reader sees in a piece of HTML, with those of its attributes, on one line. Empty when it
/// holds none.
pub(super) fn words_in_html(html: &str) -> String {
    let mut seen = String::new();
    let mut rest = html;
    while let Some(at) = rest.find('<') {
        seen.push_str(&rest[..at]);
        rest = &rest[at..];
        if let Some(length) = unseen(rest) {
            rest = &rest[length..];
        } else if rest[1..].starts_with(|c: char| c.is_ascii_alphabetic() || c == '/') {
            let tag = &rest[..tag_length(rest)];
            rest = &rest[tag.len()..];
            for value in seen_attributes(tag) {
                seen.push_str(&format!(" {value} "));
            }
            let name: String = tag[1..]
                .chars()
                .take_while(char::is_ascii_alphanumeric)
                .collect::<String>()
                .to_ascii_lowercase();
            if NOT_WORDS.contains(&name.as_str()) && !tag.ends_with("/>") {
                let closes = |at: usize| {
                    let closing = rest.as_bytes().get(at + 2..at + 2 + name.len());
                    closing.is_some_and(|closing| closing.eq_ignore_ascii_case(name.as_bytes()))
                };
                let closing = rest.match_indices("</").find(|(at, _)| closes(*at));
                rest = closing.map_or("", |(at, _)| &rest[at..]);
            }
        } else {
            seen.push('<');
            rest = &rest[1..];
            continue;
        }
        seen.push(' ');
    }
    seen.push_str(rest);
    said(&seen)
}

/// The words that a tag shows: those of its attributes. Empty when it shows none.
pub(super) fn words_in_tag(tag: &str) -> String {
    said(&seen_attributes(tag).collect::<Vec<_>>().join(" "))
}

/// The text with its character references read and its spaces made single, if it has words.
fn said(seen: &str) -> String {
    let words = without_references(seen)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if has_words(&words) {
        words
    } else {
        String::new()
    }
}

/// The length of the comment, declaration or the like that begins here.
fn unseen(from: &str) -> Option<usize> {
    let (beginning, end) = [
        ("<!--", "-->"),
        ("<![CDATA[", "]]>"),
        ("<?", "?>"),
        ("<!", ">"),
    ]
    .into_iter()
    .find(|(beginning, _)| from.starts_with(beginning))?;
    let inside = &from[beginning.len()..];
    Some(
        inside
            .find(end)
            .map_or(from.len(), |at| beginning.len() + at + end.len()),
    )
}

/// Up to the `>` that ends the tag, which may also stand in a quoted value.
fn tag_length(from: &str) -> usize {
    let mut quote = None;
    let mut last = ' ';
    for (at, c) in from.char_indices() {
        match quote {
            Some(open) if c == open => quote = None,
            Some(_) => {}
            None if (c == '"' || c == '\'') && last == '=' => quote = Some(c),
            None if c == '>' => return at + 1,
            None => {}
        }
        if !c.is_whitespace() {
            last = c;
        }
    }
    from.len()
}

/// The attributes of a tag that have a value: the name, and where the value stands in the tag.
fn attributes(tag: &str) -> Vec<(&str, Range<usize>)> {
    let is_in_name = |c: char| !c.is_whitespace() && !"=/>\"'".contains(c);
    let mut found = Vec::new();
    // Past the name of the tag.
    let mut rest = tag
        .trim_start_matches('<')
        .trim_start_matches(|c| is_in_name(c) || c == '/');
    loop {
        rest = rest.trim_start_matches(|c| !is_in_name(c));
        let length = rest.find(|c| !is_in_name(c)).unwrap_or(rest.len());
        if length == 0 {
            return found;
        }
        let (name, after) = rest.split_at(length);
        rest = after.trim_start();
        let Some(value) = rest.strip_prefix('=') else {
            continue;
        };
        let value = value.trim_start();
        let (value, after) = match value.chars().next() {
            Some(quote @ ('"' | '\'')) => value[1..].split_once(quote).unwrap_or((&value[1..], "")),
            _ => {
                let end = value
                    .find(|c: char| c.is_whitespace() || c == '>')
                    .unwrap_or(value.len());
                value.split_at(end)
            }
        };
        rest = after;
        // Every part of the tag is a slice of it, so where it stands is how far it lies from the start.
        let start = value.as_ptr() as usize - tag.as_ptr() as usize;
        found.push((name, start..start + value.len()));
    }
}

/// The values of the attributes of a tag that are seen.
fn seen_attributes(tag: &str) -> impl Iterator<Item = &str> {
    attributes(tag)
        .into_iter()
        .filter(|(name, _)| {
            SEEN_ATTRIBUTES
                .iter()
                .any(|seen| name.eq_ignore_ascii_case(seen))
        })
        .map(|(_, value)| &tag[value])
}

/// The tags of a piece of HTML, with where each begins. Comments and the like hold none.
fn tags(html: &str) -> impl Iterator<Item = (usize, &str)> {
    let mut at = 0;
    std::iter::from_fn(move || {
        while let Some(found) = html[at..].find('<') {
            at += found;
            let rest = &html[at..];
            if let Some(length) = unseen(rest) {
                at += length;
            } else if rest[1..].starts_with(|c: char| c.is_ascii_alphabetic()) {
                let tag = (at, &rest[..tag_length(rest)]);
                at += tag.1.len();
                return Some(tag);
            } else {
                at += 1;
            }
        }
        None
    })
}

/// Where the addresses of the links to places on the same page stand, those of `href="#…"`.
pub(super) fn links_within(html: &str) -> Vec<Range<usize>> {
    tags(html)
        .flat_map(|(start, tag)| {
            attributes(tag)
                .into_iter()
                .filter(|(name, value)| {
                    name.eq_ignore_ascii_case("href") && tag[value.clone()].starts_with('#')
                })
                .map(move |(_, value)| start + value.start..start + value.end)
        })
        .collect()
}

/// The names that tags give places on the page, those of `name="…"` and `id="…"`.
pub(super) fn anchors(html: &str) -> impl Iterator<Item = &str> {
    tags(html).flat_map(|(_, tag)| {
        attributes(tag)
            .into_iter()
            .filter(|(name, _)| {
                name.eq_ignore_ascii_case("name") || name.eq_ignore_ascii_case("id")
            })
            .map(|(_, value)| &tag[value])
    })
}

/// The HTML with other addresses in those of its links to the same page for which `new` has one.
pub(super) fn with_links_moved(html: &str, new: impl Fn(&str) -> Option<String>) -> String {
    let mut moved = String::new();
    let mut at = 0;
    for range in links_within(html) {
        if let Some(address) = new(&html[range.clone()]) {
            moved.push_str(&html[at..range.start]);
            moved.push_str(&address);
            at = range.end;
        }
    }
    moved.push_str(&html[at..]);
    moved
}

/// References such as `&amp;` and `&#233;` as the characters that are shown. A name that is not one of the
/// common ones counts as a space: it stands for a sign, or for a letter between others.
fn without_references(text: &str) -> String {
    let mut read = String::new();
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        read.push_str(&rest[..at]);
        rest = &rest[at + 1..];
        let end = rest
            .find(|c: char| !c.is_ascii_alphanumeric() && c != '#')
            .unwrap_or(rest.len());
        if end == 0 || !rest[end..].starts_with(';') {
            read.push('&');
            continue;
        }
        let number = rest[..end].strip_prefix('#').and_then(|number| {
            match number.strip_prefix(['x', 'X']) {
                Some(hex) => u32::from_str_radix(hex, 16).ok(),
                None => number.parse().ok(),
            }
        });
        read.push(match &rest[..end] {
            "amp" => '&',
            "lt" => '<',
            "gt" => '>',
            "quot" => '"',
            _ => number.and_then(char::from_u32).unwrap_or(' '),
        });
        rest = &rest[end + 1..];
    }
    read.push_str(rest);
    read
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_words_of_html_are_those_that_are_shown() {
        for (html, words) in [
            ("<p align=\"center\">\nTwo words.\n</p>\n", "Two words."),
            (
                "<img src=x.png alt='A logo' title=\"On &amp; on\">",
                "A logo On & on",
            ),
            ("<a href=\"a>b\">go</a> <br/> on", "go on"),
            ("<div><!-- hidden words --><code>x = y</code></div>", ""),
            (
                "<KBD>Ctrl</KBD> <pre>\nls\n</pre> <script>run()</script>",
                "",
            ),
            ("<p>&nbsp;:tada: 2 < 3</p> <?php x ?> <!DOCTYPE html>", ""),
            ("<img alt=\"\" width=100>", ""),
            ("<p>caf&#233; unfinished <span", "café unfinished"),
        ] {
            assert_eq!(words_in_html(html), words, "{html:?}");
        }
        assert_eq!(
            words_in_tag("<span class=title title = 'Hi there'>"),
            "Hi there"
        );
        assert_eq!(words_in_tag("<a href=\"words.md\">"), "");
    }

    #[test]
    fn the_links_within_the_page_and_the_places_they_lead_to_are_found() {
        let html = "<!-- <a href=\"#no\"> --><a HREF='#one' title=\"#not\">x</a> \
                    <a href=#two id=here><a name=\"there\"></a><a href=\"page.md#three\">";
        let links: Vec<&str> = links_within(html).into_iter().map(|at| &html[at]).collect();

        assert_eq!(links, ["#one", "#two"]);
        assert_eq!(anchors(html).collect::<Vec<_>>(), ["here", "there"]);
        let moved = with_links_moved(html, |old| (old == "#two").then(|| "#zwei".into()));
        assert_eq!(moved, html.replace("#two", "#zwei"));
    }
}
