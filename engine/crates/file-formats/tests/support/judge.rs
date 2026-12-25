//! A second judge, which shares no code with our reader or with the parser under it: comrak, a port of
//! cmark-gfm, which GitHub renders Markdown with. It compares the tags of the two pages.
//!
//! Some originals GitHub already reads otherwise than we do. A translation cannot be held to both readings,
//! so what differs is left out of the comparison, for that document alone. [`left_out`] says what and why.

use std::collections::{BTreeMap, BTreeSet};

use comrak::{Options, markdown_to_html};
use pulldown_cmark::{Event, TagEnd};

use super::oracle::{formatting, parse};

/// Tags that begin or end a block. What stands between two of them may move within its sentence.
const BLOCKS: [&str; 22] = [
    "blockquote",
    "details",
    "div",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "hr",
    "li",
    "ol",
    "p",
    "pre",
    "section",
    "summary",
    "table",
    "tbody",
    "td",
    "th",
    "tr",
    "ul",
];

fn options() -> Options<'static> {
    let mut options = Options::default();
    options.extension.autolink = true;
    options.extension.footnotes = true;
    options.extension.strikethrough = true;
    options.extension.table = true;
    options.extension.tasklist = true;
    // GitHub shows front matter apart. Alerts and formulas are left off: comrak takes words after `[!NOTE]`
    // as a title, which GitHub does not, and cmark-gfm knows no formulas. The oracle holds both itself.
    options.extension.front_matter_delimiter = Some("---".into());
    // Raw HTML has to be seen: a tag that a translation brought to life is what matters most.
    options.render.r#unsafe = true;
    options.render.gfm_quirks = true;
    options
}

/// The names of the tags of the page, in order, but for those inside one block, which are sorted.
pub fn tags(markdown: &str) -> Vec<String> {
    let page = markdown_to_html(markdown.trim_start_matches('\u{feff}'), &options());
    let mut tags = Vec::new();
    let mut inside = Vec::new();
    let mut rest = page.as_str();
    while let Some(at) = rest.find('<') {
        rest = &rest[at + 1..];
        if let Some(comment) = rest.strip_prefix("!--") {
            rest = comment.find("-->").map_or("", |end| &comment[end + 3..]);
            continue;
        }
        let closing = rest.starts_with('/');
        let name: String = rest[usize::from(closing)..]
            .chars()
            .take_while(|&c| c.is_ascii_alphanumeric() || c == '-')
            .map(|c| c.to_ascii_lowercase())
            .collect();
        if !name.starts_with(|c: char| c.is_ascii_alphabetic()) {
            continue;
        }
        rest = after_tag(rest);
        let is_block = BLOCKS.contains(&name.as_str());
        let tag = if closing { format!("/{name}") } else { name };
        if is_block {
            inside.sort();
            tags.append(&mut inside);
            tags.push(tag);
        } else {
            inside.push(tag);
        }
    }
    inside.sort();
    tags.append(&mut inside);
    tags
}

/// What follows the `>` that ends a tag, which may stand in a quoted value too.
fn after_tag(rest: &str) -> &str {
    let mut quote = None;
    let mut last = ' ';
    for (at, c) in rest.char_indices() {
        match quote {
            Some(open) if c == open => quote = None,
            Some(_) => {}
            // A quote that does not follow `=` is only a stray one.
            None if (c == '"' || c == '\'') && last == '=' => quote = Some(c),
            None if c == '>' => return &rest[at + 1..],
            None => {}
        }
        if !c.is_whitespace() {
            last = c;
        }
    }
    ""
}

/// The names of the tags that this original cannot be judged by, or `None` for all of them.
pub fn left_out(original: &str) -> Option<BTreeSet<&'static str>> {
    // cmark-gfm takes a space or `[` in a footnote's label and pulldown-cmark does not, so the two see
    // different blocks.
    let odd_label = original.split("[^").skip(1).any(|after| {
        let label = &after[..after.find(']').unwrap_or(after.len())];
        !label.contains('\n') && label.contains([' ', '['])
    });
    // cmark-gfm takes everything up to a space or `<` into an address, Markdown's own signs too.
    let taken_in: String = original
        .split(|c: char| c.is_whitespace() || c == '<')
        .filter_map(|word| {
            let at = word.find("://").or_else(|| word.find("www."))?;
            Some(word[at..].trim_end_matches(['*', '_', '~', '.']))
        })
        .collect();
    // A footnote's sign that an address took in is gone from the page, and its note with it.
    if odd_label || taken_in.contains("[^") {
        return None;
    }
    let tags = tags(original);
    let count = |name: &str| tags.iter().filter(|tag| *tag == name).count();
    let mut left_out = BTreeSet::new();
    if taken_in.contains(['[', '`', '$', '*', '\\']) {
        left_out.extend(["a", "br", "code", "em", "img", "strong"]);
    }

    // cmark-gfm has its own rules for `~`: one alone strikes through inside a word, and `*` and `_` look
    // past it. GitHub also reads formulas after Markdown, pulldown-cmark before it.
    let lone_tilde = original.replace("~~", "").contains('~');
    for (name, ours) in ["strong", "em", "del"]
        .into_iter()
        .zip(formatting(original))
    {
        if count(name) != ours {
            left_out.insert(name);
        }
    }
    // With one `~` alone, as many may still stand in other places.
    if lone_tilde && count("del") > 0 {
        left_out.insert("del");
    }
    let formula_holds_brackets = parse(original).any(|event| {
        matches!(event, Event::InlineMath(math) | Event::DisplayMath(math) if math.contains(['[', ']']))
    });
    // cmark-gfm loses track of backticks after a longer run of them that is never closed.
    let code = parse(original)
        .filter(|event| matches!(event, Event::Code(_) | Event::End(TagEnd::CodeBlock)))
        .count();
    if count("code") != code {
        left_out.insert("code");
    }
    // cmark-gfm links nothing after a `[` that is still open. Where that `[` could begin a link it is
    // written `\[`, and what follows gets its link.
    let bracket_before_an_address = blocks_of_words(original)
        .iter()
        .any(|words| address_in_open_bracket(words));
    // It takes `[^…]` after a link's brackets for its label, defined or not; pulldown-cmark does not.
    if formula_holds_brackets {
        left_out.extend(["a", "img"]);
    }
    if bracket_before_an_address || original.contains("][^") {
        left_out.insert("a");
    }
    // An address that touches what stands before it is no link. A translation may set it apart, which makes
    // it one, as happens to any that is translated from a script without spaces.
    let touched = original.match_indices("www.").any(|(at, _)| {
        let before = original[..at].chars().next_back();
        before.is_some_and(|c| !c.is_whitespace() && !"*_~(".contains(c))
    });
    if touched {
        left_out.insert("a");
    }
    // cmark-gfm may take the `\\` and the quote that end a title for a quoted quote, and go on to a later
    // one, so that what is a link to us is none to it.
    if original.contains(r#"\\""#) {
        left_out.insert("a");
    }
    // Right after the marker of a note, a line that is a tag begins a block of HTML for pulldown-cmark, and
    // for cmark-gfm, which knows no notes, goes on with the paragraph.
    let bare: Vec<&str> = original
        .lines()
        .map(|line| line.trim_start_matches(['>', ' ', '-']))
        .collect();
    if bare
        .windows(2)
        .any(|two| two[0].contains("[!") && two[0].ends_with(']') && two[1].starts_with('<'))
    {
        left_out.insert("a");
    }
    // It links some things that are no addresses, which we translate.
    if original.contains("www..") || original.contains("@.") {
        left_out.extend(["a", "code", "del", "em", "strong"]);
    }
    Some(left_out)
}

fn address_in_open_bracket(words: &str) -> bool {
    let mut open = 0_usize;
    words.char_indices().any(|(at, c)| {
        match c {
            '[' => open += 1,
            ']' => open = open.saturating_sub(1),
            _ => {}
        }
        let rest = &words[at..];
        open > 0
            && ["://", "www.", "@"]
                .iter()
                .any(|sign| rest.starts_with(sign))
    })
}

/// The words of each block, as pulldown-cmark reads them.
fn blocks_of_words(markdown: &str) -> Vec<String> {
    let mut blocks = Vec::new();
    let mut words = String::new();
    for event in parse(markdown) {
        match event {
            Event::Text(text) | Event::InlineHtml(text) => words.push_str(&text),
            Event::End(
                TagEnd::Paragraph | TagEnd::Item | TagEnd::TableCell | TagEnd::Heading(_),
            ) => blocks.push(std::mem::take(&mut words)),
            _ => {}
        }
    }
    blocks.push(words);
    blocks
}

/// The tags of both pages that this original can be judged by.
pub fn pages(original: &str, written: &str) -> (Vec<String>, Vec<String>) {
    let Some(left_out) = left_out(original) else {
        return (Vec::new(), Vec::new());
    };
    let judged = |markdown| {
        tags(markdown)
            .into_iter()
            .filter(|tag| !left_out.contains(tag.trim_start_matches('/')))
            .collect()
    };
    (judged(original), judged(written))
}

/// The tags that the second page has more of than the first.
pub fn new_tags(before: &[String], after: &[String]) -> BTreeMap<String, usize> {
    let mut more = BTreeMap::new();
    for tag in after {
        *more.entry(tag.clone()).or_insert(0) += 1;
    }
    for tag in before {
        if let Some(count) = more.get_mut(tag) {
            *count -= 1;
            if *count == 0 {
                more.remove(tag);
            }
        }
    }
    more
}
