//! Every link to a heading that led somewhere leads to the same heading of the translation, whether it is
//! written in Markdown or as an HTML tag. The headings and their addresses are those that comrak, which
//! follows GitHub's renderer, gives the page.
#![allow(clippy::unwrap_used)]

mod support;

use comrak::{Options, markdown_to_html};
use stand_in_translators::StandInTranslator;
use support::judge;
use support::made_up::document;
use support::oracle::translate_with;

/// For each link on the page to a place on it, in order: the number of the heading it leads to, if it does.
fn links(markdown: &str) -> Vec<Option<usize>> {
    let mut options = Options::default();
    options.extension.autolink = true;
    options.extension.footnotes = true;
    options.extension.strikethrough = true;
    options.extension.table = true;
    options.extension.tasklist = true;
    options.extension.header_id_prefix = Some(String::new());
    options.render.r#unsafe = true;
    let page = markdown_to_html(markdown, &options);

    let mut headings = Vec::new();
    let mut links = Vec::new();
    // Places that the file names itself. A link to one of them is no link to a heading.
    let mut named = Vec::new();
    for tag in page.split('<') {
        let tag = &tag[..tag.find('>').unwrap_or(tag.len())];
        let value = |name: &str| {
            let after = tag.split(name).nth(1)?;
            match after.strip_prefix(['"', '\'']) {
                Some(quoted) => quoted.split(['"', '\'']).next(),
                None => after.split(' ').next(),
            }
        };
        let is_heading = tag
            .strip_prefix('h')
            .is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit()));
        if is_heading {
            headings.extend(value(" id=").map(String::from));
        } else if let Some(name) = value(" name=") {
            named.push(name.to_string());
        } else if tag.starts_with("a ") && !tag.contains("class=\"anchor\"") {
            let address = value(" href=").and_then(|href| href.strip_prefix('#'));
            links.extend(address.map(decoded));
        }
    }
    links
        .into_iter()
        .map(|link| {
            let heading = headings.iter().position(|heading| *heading == link);
            heading.filter(|_| !named.contains(&link))
        })
        .collect()
}

/// Without the `%xx` in which a renderer writes what is not ASCII.
fn decoded(address: &str) -> String {
    let mut bytes = Vec::new();
    let mut rest = address.as_bytes();
    while let Some((&first, after)) = rest.split_first() {
        let coded = (first == b'%' && after.len() >= 2)
            .then(|| std::str::from_utf8(&after[..2]).ok())
            .flatten()
            .and_then(|two| u8::from_str_radix(two, 16).ok());
        bytes.push(coded.unwrap_or(first));
        rest = &after[if coded.is_some() { 2 } else { 0 }..];
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

#[test]
fn what_led_to_a_heading_leads_to_it_after_a_translation() {
    let (mut followed, mut failures) = (0, Vec::new());
    for seed in 0..2500 {
        let original = document(seed);
        // Where GitHub reads the original's links otherwise than the parser under us, there is no judging.
        if judge::left_out(&original).is_none_or(|tags| tags.contains("a")) {
            continue;
        }
        let (output, _) = translate_with(&original, StandInTranslator::WellBehaved, seed);
        let (before, after) = (links(&original), links(&output));
        followed += before.iter().flatten().count();
        let lost = before.len() != after.len()
            || before
                .iter()
                .zip(&after)
                .any(|(before, after)| before.is_some() && before != after);
        if lost {
            failures.push((original, output, before, after));
        }
    }

    failures.sort_by_key(|(original, ..)| original.len());
    assert!(
        failures.is_empty(),
        "{} documents, such as {:#?}",
        failures.len(),
        failures.first()
    );
    assert!(followed > 500, "{followed} links to headings");
}

/// In code, `:vector:` is no emoji, so it is a part of the address.
#[test]
fn a_link_to_a_heading_with_code_leads_to_it_after_a_translation() {
    let original = "[Go](#use-stdvectorpush_back-now)\n\n# Use `std::vector::push_back` now\n";

    let (output, _) = translate_with(original, StandInTranslator::WellBehaved, 0);

    assert_eq!(links(original), [Some(0)]);
    assert_eq!(links(&output), [Some(0)], "{output}");
}
