//! What the Markdown reader takes to be translated, and what it leaves.

mod support;

use document_model::Piece;
use support::{elements, only_texts, part_and_heading, text_of, texts};

fn pair(kind: &str, text: &str) -> (String, String) {
    (kind.into(), text.into())
}

#[test]
fn every_sort_of_block_with_words_in_it_is_read() {
    let markdown = "\
# Title

A paragraph.

- an item
- another

> a quote

| Name | Use |
|------|-----|
| one  | two |

Text[^1].

[^1]: The note.

- [x] done
";

    assert_eq!(
        texts(markdown),
        [
            pair("title", "Title"),
            pair("text", "A paragraph."),
            pair("list item", "an item"),
            pair("list item", "another"),
            pair("text", "a quote"),
            pair("table cell", "Name"),
            pair("table cell", "Use"),
            pair("table cell", "one"),
            pair("table cell", "two"),
            pair("text", "Text{1 footnote sign}."),
            pair("footnote", "The note."),
            pair("list item", "done"),
        ]
    );
}

#[test]
fn formatting_becomes_pairs_and_what_stays_becomes_single_marks() {
    let markdown = "A **bold** and *slanted* and ~~gone~~ [word](x.md) with `code`, $a+b$, \
                    ![](p.png), <br> and <https://a.example> or www.b.example/x_y.\n";

    assert_eq!(
        only_texts(markdown),
        [
            "A {+1 bold}bold{-1} and {+2 italic}slanted{-2} and {+3 struck-out}gone{-3} \
          {+4 link}word{-4} with {5 code}, {6 formula}, {7 picture}, {8 tag} and {9 address} or \
          {10 address}."
        ]
    );
}

#[test]
fn a_piece_of_code_written_as_a_tag_is_one_mark_with_all_that_is_in_it() {
    assert_eq!(
        only_texts("Press <kbd>Ctrl</kbd> or <b>this</b>.\n"),
        ["Press {1 code} or {2 tag}this{3 tag}."]
    );
}

#[test]
fn bare_addresses_and_mail_addresses_are_kept() {
    assert_eq!(
        only_texts("See (https://en.wikipedia.org/wiki/A_(b)), or mail a.b@c-d.example.\n"),
        ["See ({1 address}), or mail {2 address}."]
    );
}

#[test]
fn a_forced_line_break_is_a_mark() {
    assert_eq!(
        only_texts("one  \ntwo\\\nthree\n"),
        ["one{1 line break}two{2 line break}three"]
    );
}

#[test]
fn hard_wrapped_lines_are_joined_with_a_space_only_where_the_script_uses_spaces() {
    assert_eq!(
        only_texts(
            "> The water\n> rose **very\n> fast**.\n\n水位\n上涨了。\n他说\nyes\n\n**中文**\n中文\n"
        ),
        [
            "The water rose {+1 bold}very fast{-1}.",
            "水位上涨了。他说 yes",
            "{+1 bold}中文{-1} 中文",
        ]
    );
}

#[test]
fn a_mark_beside_a_joined_line_end_keeps_a_space() {
    // Without it the bold would not close, and the footnote sign and the link would be one thing.
    assert_eq!(
        only_texts("**[详细](a)**\n参照\n\n见[^1]\n[后](b)。\n\n[^1]: x\n\n见[一](a)\n（二）\n"),
        [
            "{+1 bold}{+2 link}详细{-2}{-1} 参照",
            "见{1 footnote sign} {+2 link}后{-2}。",
            "x",
            "见{+1 link}一{-1} （二）",
        ]
    );
}

#[test]
fn escapes_and_entities_are_read_as_what_they_show() {
    assert_eq!(
        only_texts("\\# not a heading \\* &amp; &copy; a \\\\ b\n"),
        ["# not a heading * & © a \\ b"]
    );
}

#[test]
fn descriptions_of_pictures_and_link_titles_are_texts_of_their_own() {
    let markdown = "[![A **logo**](l.png \"Our mark\")](home.md 'Start')\n\nSee ![one](1.png).\n";

    assert_eq!(
        texts(markdown),
        [
            pair("picture description", "A {+1 bold}logo{-1}"),
            pair("link title", "Our mark"),
            pair("link title", "Start"),
            pair("text", "See {1 picture}."),
            pair("picture description", "one"),
        ]
    );
}

#[test]
fn code_addresses_html_formulas_front_matter_definitions_and_wordless_texts_are_left() {
    let markdown = "\
---
title: Kept
---

```sh
echo kept
```

    kept too

<div>
<b>kept</b>
</div>

$$
x = y
$$

| `code` | 42 | — |
|--------|----|---|
| $z$    | 😀 | <https://a.example> |

[kept]: https://a.example \"Kept\"

One word.
";

    // The words in the block of HTML are seen, so they are given too, to be said to stay.
    assert_eq!(
        texts(markdown),
        [pair("HTML block", "kept"), pair("text", "One word.")]
    );
}

#[test]
fn a_block_between_lines_of_dashes_in_the_middle_is_not_front_matter() {
    assert_eq!(
        only_texts("Text.\n\n---\nNot data\n---\n"),
        ["Text.", "Not data"]
    );
}

#[test]
fn each_text_knows_its_number_its_part_and_its_heading() {
    let found: Vec<_> = elements("Before.\n\n# One `x`\n\nUnder one.\n\n## Two\n\n- under two\n")
        .iter()
        .map(part_and_heading)
        .collect();

    assert_eq!(
        found,
        [
            (Some(1), 1, None),
            (Some(2), 2, Some("One x".into())),
            (Some(3), 2, Some("One x".into())),
            (Some(4), 3, Some("Two".into())),
            (Some(5), 3, Some("Two".into())),
        ]
    );
}

#[test]
fn a_part_is_never_cut_however_long_it_is() {
    let paragraph = format!("{}\n\n", "word ".repeat(500));
    let parts: Vec<u32> = elements(&format!("# Long\n\n{}", paragraph.repeat(5)))
        .iter()
        .map(|element| part_and_heading(element).1)
        .collect();

    // How much goes to a model at once is for those who send it.
    assert_eq!(parts, [1; 6]);
}

#[test]
fn the_same_file_gives_the_same_texts_with_the_same_ids() {
    let markdown = "# A\n\n![b](c) d\n";
    let ids: Vec<String> = elements(markdown).iter().map(|e| e.id.0.clone()).collect();

    assert_eq!(ids, ["1", "2", "3"]);
    assert_eq!(elements(markdown), elements(markdown));
}

#[test]
fn a_single_mark_says_what_it_shows() {
    let long = "x".repeat(300);
    let source = format!(
        "`cargo build` $a+b$ [](e.md) <br> <kbd>Ctrl</kbd> ![pic](p.png) www.a.io[^n] <http://b.c> \
         `{long}`\\\nend\n\n[^n]: note\n"
    );
    let elements = elements(&source);
    let paragraph = elements
        .iter()
        .find(|element| text_of(element).plain_text().contains("end"))
        .unwrap();
    let shown: Vec<(&str, &str)> = text_of(paragraph)
        .pieces()
        .iter()
        .filter_map(|piece| match piece {
            Piece::Single(mark) => Some((mark.kind.name(), mark.shows())),
            _ => None,
        })
        .collect();

    assert_eq!(
        shown,
        [
            ("code", "cargo build"),
            ("formula", "a+b"),
            ("link", "e.md"),
            ("tag", "<br>"),
            ("code", "Ctrl"),
            ("picture", "p.png"),
            ("address", "www.a.io"),
            ("footnote sign", "n"),
            ("address", "http://b.c"),
            ("code", &long[..200]),
            ("line break", ""),
        ]
    );
}

#[test]
fn only_what_looks_like_data_between_lines_of_dashes_is_front_matter() {
    for data in [
        "---\ntitle: Kept\n---\n",
        "---\ndate created: 2024-01-01\ndate last modified: 2024-02-01\n---\n",
        "---\n# a comment\ntags:\n- one\n  two: three\n\n\"a key\": 1\n...\n",
        "+++\ntitle = \"x\"\n[params]\nlist = [\n  1,\n]\nlong = \"\"\"\nWords of it.\n\"\"\"\n+++\n",
    ] {
        let markdown = format!("{data}\nText.\n");

        assert_eq!(only_texts(&markdown), ["Text."], "{data:?}");
    }
    for (text, first) in [
        (
            "---\nNote: read this first.\n\nMany words here.\n\n---\n",
            "Note: read this first.",
        ),
        ("---\nSome words to read\n---\n", "Some words to read"),
        (
            "---\nHere is what counts: all of it.\n---\n",
            "Here is what counts: all of it.",
        ),
        ("---\n# A title\n---\n", "A title"),
        (
            "+++\nOne = two and three\nMore words.\n+++\n",
            "+++ One = two and three More words. +++",
        ),
    ] {
        assert_eq!(only_texts(text)[0], first, "{text:?}");
    }
}

#[test]
fn paragraphs_are_counted_as_a_reader_would() {
    let markdown = "# Title\n\nFirst ![a picture](p.png \"A hint\").\n\n| a | b |\n|---|---|\n\
                    | c | d |\n\n<br>\n\n<p>Words.</p>\n\n`code`\n\nLast.\n";

    let found: Vec<(String, Option<u32>)> = elements(markdown)
        .iter()
        .map(|element| (element.kind.name().into(), part_and_heading(element).0))
        .collect();

    // The cells of a table are no paragraphs, and what is in a paragraph goes by its number.
    let expected = [
        ("title", Some(1)),
        ("text", Some(2)),
        ("picture description", Some(2)),
        ("link title", Some(2)),
        ("table cell", None),
        ("table cell", None),
        ("table cell", None),
        ("table cell", None),
        ("HTML block", Some(3)),
        ("text", Some(5)),
    ];
    assert_eq!(
        found,
        expected.map(|(kind, paragraph)| (kind.to_string(), paragraph))
    );
}

#[test]
fn dollar_signs_of_prices_are_no_formulas() {
    // As GitHub shows them: a `$` with a digit right after it ends no formula, and one with a letter or a
    // digit right before it begins none.
    for prices in [
        "Pay $0.50 for prompts ($0.50 above).",
        "It costs 20$/month or 200$/year.",
        "One is 100$; the other costs 50$.",
        "Set $HOME to your folder ($XDG_HOME also works).",
        "Between US$5 and US$10 each.",
        "A range of $5-$10 per seat, or US$7-high$ ones.",
        "All cost US$5, $6, $7 (or $8), $9 and at most ~$10 or €9/$11.",
        "Of $1,000,000/$2 left ($3/$4/$5/$6/$7) all is gone.",
        "First $5/$6, then **bold ($7/$8)** and [a link ($9/$10)](a.md).",
        "Escaped \\$5/$6, &amp; `code $5/$6` ($7/$8).",
    ] {
        let shown = only_texts(&format!("{prices}\n"));

        assert_eq!(shown.len(), 1, "{prices:?}");
        assert!(!shown[0].contains("formula"), "{:?}", shown[0]);
    }
    for (text, shown) in [
        (
            "The area $x^2$ of $5 ($6).",
            "The area {1 formula} of $5 ($6).",
        ),
        (
            "From $5 ($6) on, $n$th and ($y$).",
            "From $5 ($6) on, {1 formula}th and ({2 formula}).",
        ),
        (
            "Both $5x$ and $2^n$ hold.",
            "Both {1 formula} and {2 formula} hold.",
        ),
        (
            "[For $5/$6][] or [more ($7/$8)][for $5/$6].\n\n[for $5/$6]: a.md",
            "{+1 link}For $5/$6{-1} or {+2 link}more ($7/$8){-2}.",
        ),
        ("![a $5](p.png) **$b** x", "{1 picture} {+2 bold}$b{-2} x"),
        (
            "Costs $$5 + 6$$ or US$7/$8.",
            "Costs {1 formula} or US$7/$8.",
        ),
    ] {
        let texts = only_texts(text);
        assert!(texts.iter().any(|text| text == shown), "{texts:?}");
    }
}
