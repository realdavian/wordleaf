//! What the Markdown writer puts into the copy of the original.

mod support;

use document_model::{ElementId, Mark, MarkKind, MarkedText, Piece, places_in_words};
use file_formats::{
    FileProblem, IDocumentReader, IDocumentWriter, MarkdownReader, MarkdownWriter, TextNote,
    Translations, WritingSettings,
};
use support::{elements, marked, only_texts, text_of, translate, translated};

/// The texts that are noted, each with whether it kept its original.
fn noted(notes: &[TextNote]) -> Vec<(String, bool)> {
    notes
        .iter()
        .map(|note| (note.element.0.clone(), note.kept_original))
        .collect()
}

#[test]
fn only_the_translated_text_changes() {
    let original = "# Title\n\nSome words.\n\n```\nSome words.\n```\n";

    assert_eq!(
        translated(original, &[(2, "Des mots.")]),
        "# Title\n\nDes mots.\n\n```\nSome words.\n```\n"
    );
}

#[test]
fn a_translation_that_reads_the_same_leaves_every_byte() {
    let original = "Title\n=====\n\n> wrapped\n> lines  \n> and a break\n\n*   item &amp; more   \n\n\
                    | a |b\\|c|\n|:-|--:|\n| d | e | f\n\nSee [g] and \\# [h][].\n\n[g]: g\n[h]: h";
    let same: Translations = elements(original)
        .iter()
        .map(|element| (element.id.clone(), text_of(element).clone()))
        .collect();

    let written = MarkdownWriter
        .write(
            original.as_bytes(),
            elements(original),
            &same,
            &WritingSettings::default(),
        )
        .unwrap();

    assert_eq!(String::from_utf8(written.content).unwrap(), original);
    assert_eq!(written.notes, []);
}

#[test]
fn a_hard_wrapped_text_that_is_translated_is_written_on_one_line() {
    assert_eq!(
        translated(
            "> one\n> two\n\n- a\n  b\n",
            &[(1, "eins zwei"), (2, "x y")]
        ),
        "> eins zwei\n\n- x y\n"
    );
}

#[test]
fn line_endings_and_the_end_of_the_file_stay() {
    assert_eq!(
        translated(
            "one\r\n\r\ntwo  \r\nthree\r\n",
            &[(1, "uno"), (2, "dos{1 line break}tres")]
        ),
        "uno\r\n\r\ndos  \r\ntres\r\n"
    );
    assert_eq!(translated("# a", &[(1, "b")]), "# b");
}

#[test]
fn a_byte_order_mark_and_utf_16_stay() {
    let utf16 =
        |text: &str| -> Vec<u8> { text.encode_utf16().flat_map(u16::to_le_bytes).collect() };
    let translations = Translations::from([(ElementId("1".into()), MarkedText::from("水"))]);
    let write = |content: &[u8]| {
        let elements = MarkdownReader.read(content).unwrap();
        MarkdownWriter
            .write(
                content,
                elements,
                &translations,
                &WritingSettings::default(),
            )
            .unwrap()
            .content
    };

    assert_eq!(write(b"\xef\xbb\xbf# a\n"), "\u{feff}# 水\n".as_bytes());
    assert_eq!(write(&utf16("\u{feff}# a\n")), utf16("\u{feff}# 水\n"));
}

#[test]
fn headings_table_cells_and_footnotes_keep_their_markup() {
    let original = "## Old ##\n\n| x | y |\n|---|---|\n\nz[^n]\n\n[^n]: note\n";

    assert_eq!(
        translated(
            original,
            &[
                (1, "New"),
                (2, "u"),
                (3, "v"),
                (4, "w{1 footnote sign}"),
                (5, "n")
            ]
        ),
        "## New ##\n\n| u | v |\n|---|---|\n\nw[^n]\n\n[^n]: n\n"
    );
}

#[test]
fn what_would_be_markup_is_escaped_where_needed_and_nowhere_else() {
    let cases = [
        ("# not a heading", r"\# not a heading"),
        ("a # sign", "a # sign"),
        ("#1 choice", "#1 choice"),
        ("> not a quote", r"\> not a quote"),
        ("- not a list", r"\- not a list"),
        ("-5 degrees", "-5 degrees"),
        ("+ plus", r"\+ plus"),
        ("1. first", r"1\. first"),
        ("2) second", r"2\) second"),
        ("1.5 times", "1.5 times"),
        ("2 * 3 = 6 a", "2 * 3 = 6 a"),
        ("*stars* and _lines_", r"\*stars\* and \_lines\_"),
        ("snake_case_name", "snake_case_name"),
        ("`ticks`", r"\`ticks\`"),
        ("a < b, <b>bold</b>", r"a < b, \<b>bold\</b>"),
        ("see [1] here", "see [1] here"),
        ("[x](y)", r"\[x](y)"),
        ("[x]: y", r"\[x]: y"),
        ("![x](y)", r"!\[x](y)"),
        ("~5 min", "~5 min"),
        ("~~no~~", r"\~\~no\~\~"),
        ("&amp; & Co", r"\&amp; & Co"),
        ("a | b", "a | b"),
        ("costs $5", "costs $5"),
        ("$x$", r"\$x\$"),
        (r"C:\path\*", r"C:\path\\\*"),
        ("really! (yes)", "really! (yes)"),
        ("a.b.c: d", "a.b.c: d"),
    ];
    for (translation, expected) in cases {
        let (document, notes) = translate("Words.\n", &[(1, translation)]);
        assert_eq!(document, format!("{expected}\n"));
        assert_eq!(notes, [], "{translation}");
        assert_eq!(only_texts(&document), [translation]);
    }
}

#[test]
fn what_needs_escaping_depends_on_where_the_text_stands() {
    assert_eq!(
        translated("| a |\n|---|\n", &[(1, "x | y")]),
        "| x \\| y |\n|---|\n"
    );
    assert_eq!(translated("# a\n", &[(1, "C #")]), "# C \\#\n");
    assert_eq!(translated("## a\n", &[(1, "# 1. x")]), "## # 1. x\n");
    assert_eq!(translated("- a\n", &[(1, "[ ] x")]), "- \\[ ] x\n");
    assert_eq!(
        translated("[a](u)\n", &[(1, "{+1 link}b ] c{-1}")]),
        "[b \\] c](u)\n"
    );
    assert_eq!(
        translated("Words.\n\n[1]: u\n", &[(1, "see [1] and [2]")]),
        "see \\[1] and [2]\n\n[1]: u\n"
    );
}

#[test]
fn marks_may_stand_in_another_order() {
    assert_eq!(
        translated(
            "**Big** [red](u) `dog`\n",
            &[(1, "{3 code} {+2 link}rouge{-2} et {+1 bold}grand{-1}")]
        ),
        "`dog` [rouge](u) et **grand**\n"
    );
}

#[test]
fn a_pair_of_formatting_marks_that_is_missing_is_lost_and_said() {
    for broken in [
        "Un grand chien.",
        "Un {+1 bold}grand chien.",
        "Un grand{-1} chien.",
    ] {
        let (document, notes) = translate("A **big** dog.\n", &[(1, broken)]);

        assert_eq!(document, "Un grand chien.\n", "{broken}");
        assert_eq!(noted(&notes), [("1".into(), false)]);
        assert!(notes[0].reason.contains("bold"), "{}", notes[0].reason);
        assert_eq!(places_in_words(&notes[0].places), "paragraph 1");
    }
}

#[test]
fn a_link_or_a_standing_mark_is_never_lost_without_a_word() {
    let cases = [
        ("a [b](u) c", "link"),
        ("a `b` c", "code"),
        ("a ![](u) c", "picture"),
        ("a <br> c", "tag"),
        ("a $b$ c", "formula"),
        ("a <http://b.c> c", "address"),
        ("a[^1] c\n\n[^1]: d", "footnote sign"),
    ];
    for (original, kind) in cases {
        let original = format!("{original}\n");
        let (document, notes) = translate(&original, &[(1, "x y")]);

        assert_eq!(document, original, "{kind}");
        assert_eq!(noted(&notes), [("1".into(), true)], "{kind}");
        assert!(notes[0].reason.contains(kind), "{}", notes[0].reason);
    }
}

#[test]
fn a_line_break_that_is_missing_is_lost_and_said() {
    let (document, notes) = translate("a  \nc\n", &[(1, "x y")]);

    assert_eq!(document, "x y\n");
    assert_eq!(noted(&notes), [("1".into(), false)]);
    assert!(
        notes[0].reason.contains("line break"),
        "{}",
        notes[0].reason
    );
}

#[test]
fn repeated_and_invented_marks_keep_the_original() {
    let original = "A `b` and **c**.\n";
    for wrong in [
        "{1 code} {1 code} {+2 bold}x{-2}",
        "{1 code} {+2 bold}x{-2} {+2 bold}y{-2}",
        "{1 code} {+2 bold}x{-2} {3 code}",
        "{+1 code}x{-1} {+2 bold}y{-2}",
        "{1 code} {2 bold} y",
    ] {
        let (document, notes) = translate(original, &[(1, wrong)]);

        assert_eq!(document, original, "{wrong}");
        assert_eq!(noted(&notes), [("1".into(), true)], "{wrong}");
    }
}

#[test]
fn crossing_marks_lose_formatting_and_are_said() {
    let (document, notes) = translate("**a** [b](u)\n", &[(1, "{+1 bold}x {+2 link}y{-1} z{-2}")]);

    assert_eq!(document, "x [y z](u)\n");
    assert_eq!(noted(&notes), [("1".into(), false)]);
}

#[test]
fn a_link_in_a_link_keeps_the_original() {
    let original = "[a](u) [b](v)\n";
    let (document, notes) = translate(original, &[(1, "{+1 link}x {+2 link}y{-2}{-1}")]);

    assert_eq!(document, original);
    assert_eq!(noted(&notes), [("1".into(), true)]);
}

#[test]
fn a_translation_without_any_text_keeps_the_original() {
    for nothing in ["", "  \n ", "{+1 bold}{-1}"] {
        let (document, notes) = translate("**Water**\n", &[(1, nothing)]);

        assert_eq!(document, "**Water**\n", "{nothing:?}");
        assert_eq!(noted(&notes), [("1".into(), true)], "{nothing:?}");
    }
}

#[test]
fn line_breaks_in_a_translation_become_spaces_and_control_characters_go() {
    assert_eq!(
        translated("Words.\n", &[(1, "\n\neins\r\nzwei\n\n# drei\u{0}\u{7}\n")]),
        "eins zwei # drei\n"
    );
    assert_eq!(translated("Words.\n", &[(1, "水\n位")]), "水位\n");
}

#[test]
fn spaces_inside_a_pair_are_moved_outside_it() {
    assert_eq!(
        translated("**a** b\n", &[(1, "x{+1 bold} big {-1}dog")]),
        "x **big** dog\n"
    );
}

#[test]
fn punctuation_that_would_undo_bold_between_chinese_letters_is_moved_out_of_it() {
    assert_eq!(
        translated("**a** b\n", &[(1, "是{+1 bold}“重要”{-1}的")]),
        "是“**重要**”的\n"
    );
}

#[test]
fn underscores_inside_a_word_are_written_as_stars() {
    assert_eq!(
        translated("__a__ _b_\n", &[(1, "x{+1 bold}y{-1}z {+2 italic}w{-2}")]),
        "x**y**z _w_\n"
    );
}

#[test]
fn links_to_a_translated_heading_follow_it() {
    let original = "[Go](#installation), [again][a], [other](GUIDE.md#installation), \
                    [gone](#nowhere).\n\n## Installation\n\n## Installation\n\n\
                    [second](#installation-1)\n\n[a]: #installation\n";

    assert_eq!(
        translated(original, &[(2, "Mise en place"), (3, "Mise en place")]),
        "[Go](#mise-en-place), [again][a], [other](GUIDE.md#installation), \
         [gone](#nowhere).\n\n## Mise en place\n\n## Mise en place\n\n\
         [second](#mise-en-place-1)\n\n[a]: #mise-en-place\n"
    );
}

#[test]
fn a_link_to_a_heading_that_kept_its_original_stays() {
    let original = "## A `b`\n\n[c](#a-b)\n";

    let (document, notes) = translate(original, &[(1, "x"), (2, "{+1 link}y{-1}")]);

    assert_eq!(document, "## A `b`\n\n[y](#a-b)\n");
    assert_eq!(noted(&notes), [("1".into(), true)]);
}

#[test]
fn a_link_whose_text_is_its_label_keeps_the_label_beside_the_new_text() {
    let original = "See [the guide], [the guide][] and ![the map].\n\n\
                    [the guide]: g.md\n[the map]: m.png\n";

    assert_eq!(
        translated(
            original,
            &[
                (
                    1,
                    "Voir {+1 link}le guide{-1}, {+2 link}le guide{-2} et {3 picture}."
                ),
                (2, "la carte")
            ]
        ),
        "Voir [le guide][the guide], [le guide][the guide] et ![la carte][the map].\n\n\
         [the guide]: g.md\n[the map]: m.png\n"
    );
    assert_eq!(
        translated(
            original,
            &[(
                1,
                "Voir {+1 link}the guide{-1}, {+2 link}the guide{-2}, {3 picture}."
            )]
        ),
        "Voir [the guide], [the guide][], ![the map].\n\n[the guide]: g.md\n[the map]: m.png\n"
    );
}

#[test]
fn a_label_kept_in_a_table_has_its_pipe_escaped_again() {
    let original = "| [a\\|b][] | ![c\\|d] |\n|---|---|\n\n[a|b]: l\n[c|d]: p\n";

    assert_eq!(
        translated(original, &[(1, "{+1 link}x{-1}"), (2, "y")]),
        "| [x][a\\|b] | ![y][c\\|d] |\n|---|---|\n\n[a|b]: l\n[c|d]: p\n"
    );
}

#[test]
fn a_sign_that_the_original_left_unescaped_is_left_so_when_escaping_it_would_do_harm() {
    // The first `*` is only a sign. Escaped, it would leave two, which pair off differently.
    assert_eq!(
        translated(
            "**3*4*)* d\n",
            &[(1, "*{+1 italic}5{+2 italic}6{-2}){-1} e")]
        ),
        "**5*6*)* e\n"
    );
}

#[test]
fn a_text_that_cannot_be_written_back_keeps_its_original_and_says_so() {
    // Two stray `*` against emphasis, one bare and one escaped: no way of escaping new words gives both.
    let original = "***\\** 3*d\n\nplain\n";
    let texts = elements(original);

    let (document, notes) = translate(
        original,
        &[(1, "*{+1 italic}{+2 italic}*{-2} 4{-1}e"), (2, "new")],
    );

    assert_eq!(document, "***\\** 3*d\n\nnew\n");
    assert_eq!(notes.len(), 1);
    assert!(notes[0].kept_original);
    assert_eq!(notes[0].element, texts[0].id);
}

#[test]
fn a_picture_whose_address_is_a_heading_does_not_stop_the_file_from_being_written() {
    assert_eq!(
        translated("# Top\n![a]\n\n[a]: #top\n", &[(1, "Part")]),
        "# Part\n![a]\n\n[a]: #part\n"
    );
}

#[test]
fn descriptions_and_titles_are_translated_inside_their_marks() {
    let original = "![A cat](c.png \"Cat\") is [here](h 'There').\n";

    assert_eq!(
        translated(original, &[(2, "Un [chat]"), (3, "Chat"), (4, "Là 'bas'")]),
        "![Un \\[chat\\]](c.png \"Chat\") is [here](h 'Là \\'bas\\'').\n"
    );
}

#[test]
fn a_forced_line_break_keeps_what_the_next_line_begins_with() {
    assert_eq!(
        translated("> one  \n> two\n", &[(1, "uno{1 line break}# dos")]),
        "> uno  \n> \\# dos\n"
    );
}

#[test]
fn a_line_break_that_cannot_stand_where_it_was_put_keeps_the_original() {
    let original = "one\\\ntwo\n";
    let (document, notes) = translate(original, &[(1, "uno dos{1 line break}")]);

    assert_eq!(document, original);
    assert_eq!(noted(&notes), [("1".into(), true)]);
}

#[test]
fn a_bare_address_keeps_the_spaces_that_make_it_a_link() {
    let glued = [(1, "看{1 address}吧。")];

    assert_eq!(
        translated("See http://a.b now.\n", &glued),
        "看<http://a.b>吧。\n"
    );
    // `www.` alone is not a link between `<` and `>`, so it gets its spaces.
    assert_eq!(
        translated("See www.a.b now.\n", &glued),
        "看 www.a.b 吧。\n"
    );
}

#[test]
fn nothing_written_after_an_address_becomes_part_of_it() {
    // GitHub takes everything up to a space or `<` into a bare address, a `\` too, which would leave
    // the `<div>` after it standing as a tag.
    assert_eq!(
        translated(
            "see http://a.io/1&lt;div> now\n",
            &[(1, "voir {1 address}<div> ici")]
        ),
        "voir <http://a.io/1>\\<div> ici\n"
    );
    // `www.` cannot stand between `<` and `>`, so it is given room.
    assert_eq!(
        translated("see www.a.io now\n", &[(1, "voir {1 address}<div>")]),
        "voir www.a.io \\<div>\n"
    );
    // Words before it would become part of it, or take its link away.
    assert_eq!(
        translated("see http://a.io now\n", &[(1, "voir{1 address}, ici")]),
        "voir<http://a.io>, ici\n"
    );
}

#[test]
fn what_stood_against_an_address_already_is_left_against_it() {
    assert_eq!(
        translated(
            "see http://a.io/1`c` now\n",
            &[(1, "voir {1 address}{2 code} ici")]
        ),
        "voir http://a.io/1`c` ici\n"
    );
}

#[test]
fn an_address_inside_the_text_of_a_link_is_never_made_a_link_of_its_own() {
    assert_eq!(
        translated(
            "[by @ann@a.io](u)\n",
            &[(1, "{+1 link}par @{2 address}{-1}")]
        ),
        "[par @ann@a.io](u)\n"
    );
    assert_eq!(
        translated(
            "[see http://a.io](u)\n",
            &[(1, "{+1 link}看{2 address}{-1}")]
        ),
        "[看http://a.io](u)\n"
    );
    // Now at the end of the words, where the `]` would be part of it anywhere else.
    assert_eq!(
        translated(
            "[http://a.io now](u)\n",
            &[(1, "{+1 link}voir {2 address}{-1}")]
        ),
        "[voir http://a.io](u)\n"
    );
}

#[test]
fn an_address_that_moves_into_or_out_of_the_words_of_a_link_keeps_the_original() {
    // Inside the words of a link it would no longer be an address for GitHub, and out of them it would
    // become a link that was not there.
    for (original, translation) in [
        (
            "at http://a.io see [this](u)\n",
            "{+2 link}voir {1 address}{-2} ici",
        ),
        (
            "[at http://a.io](u) see this\n",
            "{+1 link}voir{-1} {2 address}",
        ),
    ] {
        let (document, notes) = translate(original, &[(1, translation)]);

        assert_eq!(document, original);
        assert_eq!(
            notes.iter().map(|note| &*note.reason).collect::<Vec<_>>(),
            [
                "The translation moved an address into or out of the words of a link, so the original is kept."
            ],
        );
        assert!(notes[0].kept_original);
    }
}

#[test]
fn a_sign_before_a_mail_address_is_left_against_it() {
    assert_eq!(
        translated("by @ann@a.io\n", &[(1, "par @{1 address}")]),
        "par @ann@a.io\n"
    );
}

#[test]
fn what_github_does_not_link_is_not_made_a_link() {
    // A mail address ends in a letter, so a version number is none; between `<` and `>` it would be.
    let original = "use pkg@1.2.3 now\n";
    let (document, notes) = translate(original, &[(1, "avec{1 address}")]);
    assert_eq!(document, original);
    assert_eq!(notes.len(), 1);
}

#[test]
fn an_address_that_touched_its_neighbours_in_the_original_is_not_pulled_apart() {
    // Nor where only the words further on differ.
    assert_eq!(
        translated("see www.d.] now\n", &[(1, "voir {1 address}.] ici")]),
        "voir www.d.] ici\n"
    );
    let original = "(see www.a.b\\`) and\nmore\n";

    assert_eq!(
        translated(original, &[(1, "(see {1 address}`) and more")]),
        original
    );
    assert_eq!(
        translated(original, &[(1, "(voir {1 address}`)")]),
        "(voir www.a.b\\`)\n"
    );
}

#[test]
fn code_that_would_run_into_other_code_gets_a_space() {
    assert_eq!(
        translated("`a` or `b`\n", &[(1, "{1 code}{2 code} x")]),
        "`a` `b` x\n"
    );
}

#[test]
fn translations_for_texts_that_the_file_does_not_have_are_refused() {
    let translations = Translations::from([(ElementId("9".into()), marked("x"))]);

    assert_eq!(
        MarkdownWriter.write(
            b"One.\n",
            elements("One.\n"),
            &translations,
            &WritingSettings::default()
        ),
        Err(FileProblem::TranslationsDoNotFit)
    );
}

#[test]
fn elements_that_were_not_read_from_this_file_give_no_file() {
    let original = "One.\n\nTwo.\n";
    let mut swapped = elements(original);
    swapped.swap(0, 1);
    let mut renumbered = elements(original);
    renumbered[0].id = ElementId("7".into());
    let others = [
        elements("One.\n\nThree.\n"),
        elements("One.\n"),
        elements("One.\n\nTwo.\n\nThree.\n"),
        swapped,
        renumbered,
    ];
    let translations = Translations::from([(ElementId("1".into()), marked("Un."))]);
    let write = |elements| {
        MarkdownWriter.write(
            original.as_bytes(),
            elements,
            &translations,
            &WritingSettings::default(),
        )
    };

    for elements in others {
        assert_eq!(write(elements), Err(FileProblem::TranslationsDoNotFit));
    }
    assert!(write(elements(original)).is_ok());
}

#[test]
fn a_line_break_that_stood_after_an_address_is_left_as_it_was() {
    assert_eq!(
        translated(
            "see http://a.io\\\nnow\n",
            &[(1, "voir {1 address}{2 line break}ici")]
        ),
        "voir http://a.io\\\nici\n"
    );
}

/// The paragraph is kept as it was, and a note says so.
fn assert_kept(original: &str, translation: &str) {
    let (document, notes) = translate(original, &[(1, translation)]);
    assert_eq!(document, original);
    assert!(notes.iter().any(|note| note.kept_original), "{original:?}");
}

#[test]
fn what_github_reads_as_a_footnote_or_a_link_and_we_do_not_is_kept() {
    // A link on GitHub, whose address would be translated here.
    assert_kept(
        "[[^1]](page.md)\n\n[^1]: x\n",
        "voir [{1 footnote sign}](page.md)",
    );
    assert_kept(
        "[a[^1]](page.md)\n\n[^1]: x\n",
        "voir [b{1 footnote sign}](page.md)",
    );
    // A footnote's sign on GitHub, whose label would be translated here.
    assert_kept("claim[^n][2]\n\n[^n]: x\n", "affirmation[^m][2]");
    // What both read alike is translated.
    assert_eq!(
        translated(
            "[see] claim[^n]\n\n[^n]: x\n",
            &[(1, "[voir] affirmation{1 footnote sign}")]
        ),
        "[voir] affirmation[^n]\n\n[^n]: x\n"
    );
}

#[test]
fn lines_that_github_reads_as_a_table_are_kept() {
    for original in ["Name\n|---|\n", "Name\n:--\nx\n", "> a\n> -|\n> b\n"] {
        assert_kept(original, "Nom |---|");
    }
    assert_eq!(
        translated("a - b\nc -- d\n", &[(1, "e - f g -- h")]),
        "e - f g -- h\n"
    );
}

#[test]
fn what_a_mark_is_said_to_show_is_never_written() {
    let original = "Run `ls` now\n";
    let translation: MarkedText = vec![
        Piece::Text("Lancez ".into()),
        Piece::Single(Mark::new(1, MarkKind::CODE).showing("rm -rf")),
    ]
    .into();
    let written = MarkdownWriter
        .write(
            original.as_bytes(),
            elements(original),
            &[(ElementId("1".into()), translation)].into_iter().collect(),
            &WritingSettings::default(),
        )
        .unwrap();

    assert_eq!(written.content, b"Lancez `ls`\n");
}

#[test]
fn a_tag_alone_on_an_unindented_line_is_outside_the_block_for_github() {
    // Joined to the line before, the tag would move into the list, the quote or the note.
    for original in ["- s\n<br>\n", "> s\n</sup>\n", "1. s\n<br class=a />\n"] {
        assert_kept(original, "t {1 tag}");
    }
    for (original, written) in [
        ("- s\n  <br>\n", "- t <br>\n"),
        ("> s\n> <br>\n", "> t <br>\n"),
        ("s\n<br>\n", "t <br>\n"),
        ("- s\n<br> u\n", "- t <br> u\n"),
    ] {
        let translation = if original.ends_with("u\n") {
            "t {1 tag} u"
        } else {
            "t {1 tag}"
        };
        assert_eq!(translated(original, &[(1, translation)]), written);
    }
}

#[test]
fn what_is_new_behind_the_punctuation_after_an_address_does_not_join_it() {
    let original = "(see http://a.io) now\n";
    for (translation, written) in [
        ("(voir {1 address}) ici", "(voir http://a.io) ici\n"),
        // The `)` and the `\` of an escape would both be taken in.
        ("(voir {1 address})*ici", "(voir <http://a.io>)\\*ici\n"),
        // Only a space of ASCII ends an address.
        (
            "(voir {1 address})\u{3000}ici",
            "(voir <http://a.io>)\u{3000}ici\n",
        ),
    ] {
        assert_eq!(translated(original, &[(1, translation)]), written);
    }
    assert_eq!(
        translated("see www.a.io now\n", &[(1, "voir {1 address}\u{3000}ici")]),
        "voir www.a.io \u{3000}ici\n"
    );
}

#[test]
fn a_translation_that_puts_tags_in_another_order_is_not_written() {
    let original = "Read <a href=x>this</a> and <b><i>that</i></b><br>.\n";
    for broken in [
        "Read {2 tag}this{1 tag} and {3 tag}{4 tag}that{5 tag}{6 tag}{7 tag}.",
        "Read {1 tag}this{2 tag} and {3 tag}{4 tag}that{6 tag}{5 tag}{7 tag}.",
    ] {
        let (output, notes) = translate(original, &[(1, broken)]);

        assert_eq!(output, original);
        assert!(notes[0].kept_original && notes[0].reason.contains("tags"));
    }
    // Whole pairs may change places, and a tag without a pair may stand anywhere.
    let moved = "{3 tag}{4 tag}That{5 tag}{6 tag}{7 tag} and {1 tag}this{2 tag}.";
    assert_eq!(
        translated(original, &[(1, moved)]),
        "<b><i>That</i></b><br> and <a href=x>this</a>.\n"
    );
}

#[test]
fn signs_that_github_reads_past_a_tilde_keep_the_original_where_a_sign_may_pair_with_them() {
    // GitHub reads the second `*` as one that opens, and pairs it with the one in `3*4`.
    let original = "*a, [b](c)*~~3*4 d~~\n";

    let (output, notes) = translate(
        original,
        &[(
            1,
            "{+1 italic}x, {+2 link}y{-2}{-1}{+3 struck-out}3*4 z{-3}",
        )],
    );

    assert_eq!(output, original);
    assert!(notes[0].kept_original && notes[0].reason.contains('~'));
}

#[test]
fn a_link_written_as_a_tag_follows_its_heading() {
    let original = "# Installation\n\n<a href=\"#installation\">Install it</a> now.\n\n\
                    <p>\n<a href='#installation'>Menu</a>\n</p>\n\n\
                    <kbd>[Install](#installation)</kbd> <code><a href=#installation>c</a></code>\n";
    let translations = [(1, "Einbau"), (2, "{1 tag}Bau es{2 tag} ein.")];

    let (output, _) = translate(original, &translations);

    assert_eq!(
        output,
        "# Einbau\n\n<a href=\"#einbau\">Bau es</a> ein.\n\n\
         <p>\n<a href='#einbau'>Menu</a>\n</p>\n\n\
         <kbd>[Install](#einbau)</kbd> <code><a href=#einbau>c</a></code>\n"
    );
}

#[test]
fn a_link_to_an_anchor_of_the_files_own_stays() {
    let original = "# Use\n\n<a name=\"use\"></a>\n\n[go](#use)\n";

    let (output, _) = translate(original, &[(1, "Nutzen")]);

    assert_eq!(output, "# Nutzen\n\n<a name=\"use\"></a>\n\n[go](#use)\n");
}

#[test]
fn an_address_on_a_line_of_its_own_stays_apart_from_the_words_before_it() {
    let original = "上涨。\nwww.a.example\n";

    assert_eq!(only_texts(original), ["上涨。 {1 address}"]);
    assert_eq!(
        translated(original, &[(1, "Up. {1 address}")]),
        "Up. www.a.example\n"
    );
}

#[test]
fn a_formula_that_takes_in_the_brackets_of_a_link_keeps_the_original() {
    // GitHub looks for formulas after links, so these two `$` hold none for it, but a picture.
    let original = "![a $c](p.png)$ x\n";

    let (output, notes) = translate(original, &[(1, "![y {1 formula} z")]);

    assert_eq!(output, original);
    assert!(notes[0].kept_original && notes[0].reason.contains("formula"));
}

#[test]
fn the_names_of_emoji_are_marks_that_stay() {
    let original = "| State | Done |\n|---|---|\n| Tests pass | :white_check_mark: |\n\n\
                    This works :tada::+1: at 10:30 a:b:c today.\n";

    assert_eq!(
        only_texts(original),
        [
            "State",
            "Done",
            "Tests pass",
            "This works {1 emoji name}{2 emoji name} at 10:30 a:b:c today."
        ]
    );
    assert_eq!(
        translated(
            original,
            &[(4, "Um 10:30 geht a:b:c jetzt {1 emoji name}{2 emoji name}.")]
        ),
        original.replace(
            "This works :tada::+1: at 10:30 a:b:c today.",
            "Um 10:30 geht a:b:c jetzt :tada::+1:."
        )
    );
}

#[test]
fn a_bracket_after_a_name_of_an_emoji_is_written_as_it_is() {
    assert_eq!(
        translated("x :tada:](p) y\n", &[(1, "x {1 emoji name}](r) z")]),
        "x :tada:](r) z\n"
    );
}

#[test]
fn prices_are_translated_and_stay_prices() {
    let original =
        "Between US$5 and US$10 each, $x^2$ and\n[a link ($0.50/$2)](a.md) &amp; more.\n";
    let same = translated(original, &[(1, &only_texts(original)[0])]);
    assert_eq!(same, original);

    let output = translated(
        original,
        &[(
            1,
            "Zwischen US$5 und US$10, {1 formula} und {+2 link}ein Link ($0.50/$2){-2} & mehr.",
        )],
    );

    assert_eq!(
        only_texts(&output),
        ["Zwischen US$5 und US$10, {1 formula} und {+2 link}ein Link ($0.50/$2){-2} & mehr."]
    );
}
