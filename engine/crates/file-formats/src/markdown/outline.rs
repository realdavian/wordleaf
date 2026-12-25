//! What a Markdown file is made of: its blocks, which stay as they are, and the runs of text between
//! them, each with its marks and the place in the file that each came from. Nothing here recurses, so deep
//! nesting cannot run out of stack.

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use document_model::{Mark, MarkKind, MarkedText, Piece, first_characters};
use pulldown_cmark::{CowStr, Event, LinkType, Options, Parser, Tag, TagEnd};

use super::addresses::addresses;
use super::anchors::destination_in;
use super::html::{anchors, links_within, words_in_html, words_in_tag};
use super::prices::PricesEscaped;
use super::scripts::between_lines;
use super::words::emoji_names;
use crate::LARGEST_NUMBER_OF_PIECES;

/// CommonMark, and what GitHub adds to it. Front matter is taken off before.
const OPTIONS: Options = Options::ENABLE_TABLES
    .union(Options::ENABLE_FOOTNOTES)
    .union(Options::ENABLE_STRIKETHROUGH)
    .union(Options::ENABLE_TASKLISTS)
    .union(Options::ENABLE_GFM)
    .union(Options::ENABLE_MATH);

/// How many characters of a heading are told with each text under it.
const LONGEST_HEADING: usize = 200;

pub(super) struct Outline<'a> {
    pub(super) blocks: Vec<Block<'a>>,
    /// Where each of the blocks comes in the file: where it begins, or for an end, where it ends. Never
    /// less than the one before.
    pub(super) positions: Vec<usize>,
    /// The runs of text in order, one for each [`Block::Run`], as positions in `slots`.
    pub(super) runs: Vec<usize>,
    /// Every piece of text. The descriptions and titles inside a run come before it.
    pub(super) slots: Vec<Slot>,
    pub(super) definitions: Vec<Definition>,
    /// Where the addresses of HTML links to places in this file stand.
    pub(super) links_in_html: Vec<Range<usize>>,
    /// The names that HTML tags give places in this file.
    pub(super) anchors: HashSet<String>,
    /// What a reader sees that is in no slot, and so stays as it is, in the order in which it was found.
    pub(super) left: Vec<Left>,
    /// Whether reading stopped at [`LARGEST_NUMBER_OF_PIECES`], and the rest is not here.
    pub(super) too_many_pieces: bool,
}

impl<'a> Outline<'a> {
    fn push(&mut self, block: Block<'a>, position: usize) {
        // An item may end where a later line has already been looked at.
        let position = position.max(self.positions.last().copied().unwrap_or(0));
        self.blocks.push(block);
        self.positions.push(position);
    }
}

/// Words that are seen and are not translated.
pub(super) struct Left {
    pub(super) kind: LeftKind,
    pub(super) words: String,
    /// Where it comes among the slots: the byte of the file at which it begins or ends.
    pub(super) position: usize,
    /// Which paragraph it is in, as a reader counts them.
    pub(super) paragraph: Option<u32>,
    pub(super) part: u32,
    pub(super) heading: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LeftKind {
    HtmlBlock,
    /// What the HTML tags of one text say.
    HtmlTags,
    /// A title that shows on hovering a link or a picture and is not written there, such as one in a
    /// `[label]: destination` line.
    LinkTitle,
}

/// Something of the document's layout. Two files are laid out alike when their lists are equal.
#[derive(PartialEq)]
pub(super) enum Block<'a> {
    FrontMatter(&'a str),
    Event(Event<'a>),
    Run,
}

/// A `[label]: destination` line.
pub(super) struct Definition {
    pub(super) label: String,
    pub(super) address: String,
    pub(super) title: Option<String>,
    pub(super) address_range: Option<Range<usize>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SlotKind {
    Text,
    Heading,
    ListItem,
    TableCell,
    Footnote,
    PictureDescription,
    LinkTitle,
}

/// What stands around a text, which decides what in it could be taken for markup.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Context {
    /// Whether `#`, `-` or `1.` at its start would begin a block.
    pub(super) starts_line: bool,
    pub(super) in_table: bool,
    /// After `#` signs, where further ones at the end would be dropped.
    pub(super) in_hash_heading: bool,
    /// In a picture's description, which a `]` would end.
    pub(super) in_brackets: bool,
    /// The sign that closes a link title.
    pub(super) title_end: Option<char>,
}

/// One piece of text with a translation of its own.
pub(super) struct Slot {
    pub(super) kind: SlotKind,
    /// Which paragraph it is in, as a reader counts them. A table cell is none.
    pub(super) paragraph: Option<u32>,
    /// The bytes that a translation takes the place of.
    pub(super) range: Range<usize>,
    /// Written after a translation: what keeps a reference to a definition working.
    pub(super) closing: String,
    pub(super) text: MarkedText,
    /// The mark with number n is at n - 1.
    pub(super) marks: Vec<SourceMark>,
    pub(super) context: Context,
    pub(super) part: u32,
    pub(super) heading: Option<String>,
}

pub(super) struct SourceMark {
    pub(super) kind: MarkKind,
    pub(super) shape: Shape,
}

impl SourceMark {
    fn is_without_markup(&self) -> bool {
        matches!(&self.shape, Shape::Single(Single { markup: None, .. }))
    }

    /// What a reader sees where a single mark stands, or for what is not seen, what tells it apart.
    fn shows(&self) -> &str {
        match &self.shape {
            Shape::Single(single) if [MarkKind::CODE, MarkKind::FORMULA].contains(&self.kind) => {
                &single.shows
            }
            Shape::Single(single) if self.kind != MarkKind::LINE_BREAK => &single.content,
            _ => "",
        }
    }
}

pub(super) enum Shape {
    /// The `**`, `_` or `~~` at its beginning, which is the same at its end.
    Formatting(Range<usize>),
    Link(Link),
    Single(Single),
}

pub(super) struct Link {
    /// From the `]` to the end of the link.
    pub(super) closing: Range<usize>,
    /// For `[text]` and `[text][]`: the label, which was the text and has to be kept beside a new one.
    pub(super) label: Option<String>,
    pub(super) address: String,
    /// Where the address stands, when it is in the link and not in a definition.
    pub(super) address_range: Option<Range<usize>>,
    pub(super) title: Option<usize>,
}

/// Something that stays as it is.
#[derive(Default)]
pub(super) struct Single {
    /// Where its markup stands. A bare address is written as it reads.
    pub(super) markup: Option<Range<usize>>,
    /// Whatever tells it apart from another mark of its kind.
    pub(super) content: String,
    /// The words it shows, which go into the address of a heading.
    pub(super) shows: String,
    /// The descriptions and titles inside it, as positions in the slots.
    pub(super) inner: Vec<usize>,
}

pub(super) fn outline(source: &str) -> Outline<'_> {
    outline_within(source, LARGEST_NUMBER_OF_PIECES)
}

/// The same with another limit: what is read back may have more pieces than the original, such as the
/// brackets a translation brings.
pub(super) fn outline_within(source: &str, most_pieces: usize) -> Outline<'_> {
    let front = front_matter_length(source);
    let parser = Parser::new_ext(&source[front..], OPTIONS);
    let mut walk = Walk {
        source,
        outline: Outline {
            blocks: Vec::new(),
            positions: Vec::new(),
            runs: Vec::new(),
            slots: Vec::new(),
            definitions: definitions(source, front, &parser),
            left: Vec::new(),
            links_in_html: Vec::new(),
            anchors: HashSet::new(),
            too_many_pieces: false,
        },
        run: None,
        claimed: 0,
        open_blocks: Vec::new(),
        part: 1,
        part_has_text: false,
        heading: None,
        html: String::new(),
        html_lines: Vec::new(),
        defined_titles: Vec::new(),
        paragraphs: 0,
    };
    if front > 0 {
        walk.outline.push(Block::FrontMatter(&source[..front]), 0);
    }
    let (mut pieces, mut slots_counted) = (0, 0);
    let mut too_many = |event: Option<&Event<'_>>, slots: &[Slot]| {
        pieces += usize::from(event.is_some_and(is_a_piece));
        // What has no markup, such as a bare address, is no event. It is a piece of the text it stands in.
        for slot in &slots[slots_counted..] {
            pieces += slot
                .marks
                .iter()
                .filter(|mark| mark.is_without_markup())
                .count();
        }
        slots_counted = slots.len();
        pieces > most_pieces
    };
    let escaped = PricesEscaped::new(&source[front..], &parser, OPTIONS);
    let events: Box<dyn Iterator<Item = (Event<'_>, Range<usize>)> + '_> = match &escaped {
        None => Box::new(parser.into_offset_iter()),
        Some(copy) => Box::new(copy.events(&parser, OPTIONS)),
    };
    for (event, range) in events {
        if too_many(Some(&event), &walk.outline.slots) {
            walk.outline.too_many_pieces = true;
            break;
        }
        walk.step(event, range.start + front..range.end + front);
    }
    walk.end_run();
    walk.outline.too_many_pieces |= too_many(None, &walk.outline.slots);
    walk.leave_defined_titles(front, source);
    walk.outline
}

/// Whether an event takes memory of its own, as the limit counts it.
fn is_a_piece(event: &Event<'_>) -> bool {
    match event {
        // Words are not counted: they cost little. A sign that could have been markup, such as a lone
        // bracket, `*` or `<`, comes as a text of its own, however many of them stand together.
        Event::Text(text) => {
            !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_punctuation())
        }
        Event::End(_) => false,
        _ => true,
    }
}

fn definitions(source: &str, front: usize, parser: &Parser<'_>) -> Vec<Definition> {
    let mut definitions: Vec<(usize, Definition)> = parser
        .reference_definitions()
        .iter()
        .map(|(label, definition)| {
            let span = definition.span.start + front..definition.span.end + front;
            let address_range = destination_in(&source[span.clone()], "]:")
                .map(|range| range.start + span.start..range.end + span.start);
            let definition = Definition {
                label: label.into(),
                address: definition.dest.to_string(),
                title: definition.title.as_ref().map(ToString::to_string),
                address_range,
            };
            (span.start, definition)
        })
        .collect();
    definitions.sort_by_key(|(start, _)| *start);
    definitions
        .into_iter()
        .map(|(_, definition)| definition)
        .collect()
}

/// The length of the YAML or TOML at the top of a file, which is data and is kept. Every line of it that is
/// not indented is a key, an item of a list, a comment or empty, and there is a key. Otherwise it is text
/// between two lines, and is translated.
fn front_matter_length(source: &str) -> usize {
    let mut lines = source.split_inclusive('\n');
    let Some(first) = lines.next() else { return 0 };
    let (ends, is_toml) = match first.trim_end() {
        "---" => (["---", "..."], false),
        "+++" => (["+++", "+++"], true),
        _ => return 0,
    };
    let mut length = first.len();
    let mut has_key = false;
    // Inside a TOML string of several lines.
    let mut in_string = false;
    for line in lines {
        length += line.len();
        let line = line.trim_end();
        let was_in_string = in_string;
        in_string ^= is_toml && line.matches("\"\"\"").count() % 2 == 1;
        if was_in_string {
            continue;
        }
        if ends.contains(&line) {
            return if has_key { length } else { 0 };
        }
        let is_continuation = line.is_empty()
            || line.starts_with([' ', '\t', '#'])
            || line == "-"
            || line.starts_with("- ")
            || (is_toml
                && line
                    .trim_start_matches([']', '}'])
                    .trim_start_matches(',')
                    .is_empty());
        if is_continuation {
            continue;
        }
        let is_table = is_toml && line.starts_with('[') && line.ends_with(']');
        let key = if is_toml {
            line.split_once('=').map(|(key, _)| key.trim_end())
        } else {
            let value = line.find(": ");
            value
                .or_else(|| line.strip_suffix(':').map(str::len))
                .map(|end| &line[..end])
        };
        // A key is one word, or stands in quotes. YAML allows more words, such as `date created`; a sentence
        // with a colon in it mostly has more than three before it.
        let most_words = if is_toml { 1 } else { 3 };
        let is_key = key.is_some_and(|key| {
            let is_quoted = key.len() > 1
                && ['"', '\'']
                    .iter()
                    .any(|&quote| key.starts_with(quote) && key.ends_with(quote));
            !key.is_empty() && (is_quoted || key.split_whitespace().count() <= most_words)
        });
        if !is_key && !is_table {
            return 0;
        }
        has_key = true;
    }
    0
}

/// A block that is open, as far as the texts in it care.
#[derive(Clone, Copy, PartialEq)]
enum Open {
    Heading {
        after_hashes: bool,
    },
    TableCell,
    Item,
    Footnote,
    /// Code, HTML and the like, whose text is not for translation.
    Kept,
    Other,
}

struct Walk<'a> {
    source: &'a str,
    outline: Outline<'a>,
    run: Option<Run<'a>>,
    /// The end of the last piece of text or mark that was read.
    claimed: usize,
    open_blocks: Vec<Open>,
    part: u32,
    part_has_text: bool,
    heading: Option<String>,
    /// What has been read of the HTML block that is open.
    html: String,
    /// Where each of its lines begins there, and in the file.
    html_lines: Vec<(usize, usize)>,
    /// How many have been read.
    paragraphs: u32,
    /// The addresses and titles of links and pictures whose title is written elsewhere, with where each
    /// link stands.
    defined_titles: Vec<(String, String, usize)>,
}

impl<'a> Walk<'a> {
    /// Takes note of the links and the named places of some HTML. `in_file` says where a place of it
    /// stands in the file.
    fn note_links(&mut self, html: &str, in_file: impl Fn(usize) -> usize) {
        for link in links_within(html) {
            let start = in_file(link.start);
            let range = start..start + link.len();
            // A tag that goes over the lines of a quote is not the same there as in the file.
            if self.source.get(range.clone()) == Some(&html[link]) {
                self.outline.links_in_html.push(range);
            }
        }
        self.outline.anchors.extend(anchors(html).map(String::from));
    }

    fn leave(&mut self, kind: LeftKind, words: String, position: usize, paragraph: Option<u32>) {
        if !words.is_empty() {
            self.outline.left.push(Left {
                kind,
                words,
                position,
                paragraph,
                part: self.part,
                heading: self.heading.clone(),
            });
        }
    }

    /// Each definition whose title some link or picture shows, once. It stands under the heading of the
    /// text before it.
    fn leave_defined_titles(&mut self, front: usize, source: &str) {
        let shown = std::mem::take(&mut self.defined_titles);
        if shown.is_empty() {
            return;
        }
        let parser = Parser::new_ext(&source[front..], OPTIONS);
        // Where each address with its title is defined first.
        let mut defined: HashMap<(&str, &str), usize> = HashMap::new();
        for (_, definition) in parser.reference_definitions().iter() {
            if let Some(title) = &definition.title {
                let start = definition.span.start + front;
                let first = defined.entry((&definition.dest, title)).or_insert(start);
                *first = start.min(*first);
            }
        }
        let mut positions: Vec<(usize, &str)> = shown
            .iter()
            .map(|(address, title, link)| {
                let position = defined.get(&(address.as_str(), title.as_str()));
                (position.copied().unwrap_or(*link), title.as_str())
            })
            .collect();
        positions.sort_unstable();
        positions.dedup();
        let slots = &self.outline.slots;
        let mut starts: Vec<(usize, usize)> = (slots.iter().enumerate())
            .map(|(index, slot)| (slot.range.start, index))
            .collect();
        starts.sort_unstable();
        for (position, title) in positions {
            let words = words_in_html(&title.replace('<', "&lt;"));
            let before = starts.partition_point(|(start, _)| *start <= position);
            let (part, heading) = before.checked_sub(1).map_or((1, None), |last| {
                let slot = &self.outline.slots[starts[last].1];
                (slot.part, slot.heading.clone())
            });
            (self.part, self.heading) = (part, heading);
            self.leave(LeftKind::LinkTitle, words, position, None);
        }
    }

    fn step(&mut self, event: Event<'a>, range: Range<usize>) {
        if is_inline(&event) && self.open_blocks.last() != Some(&Open::Kept) {
            // There is an empty piece of text at the end of some headings.
            if !(range.is_empty() && matches!(event, Event::Text(_))) {
                self.add_to_run(event, range);
            }
            return;
        }
        self.end_run();
        match &event {
            Event::Html(html) => {
                self.html_lines.push((self.html.len(), range.start));
                self.html.push_str(html);
            }
            Event::End(TagEnd::HtmlBlock) => {
                self.open_blocks.pop();
                let html = std::mem::take(&mut self.html);
                let lines = std::mem::take(&mut self.html_lines);
                self.note_links(&html, |at| {
                    let line = lines.partition_point(|&(start, _)| start <= at);
                    let (in_block, in_file) = lines[line.saturating_sub(1)];
                    in_file + at - in_block
                });
                let words = words_in_html(&html);
                let paragraph = self.next_paragraph(!words.is_empty());
                self.leave(LeftKind::HtmlBlock, words, range.start, paragraph);
            }
            Event::Start(tag) => {
                let open = match tag {
                    Tag::Heading { .. } => {
                        self.next_part();
                        self.heading = None;
                        let after_hashes = self.source[range.clone()].trim_start().starts_with('#');
                        Open::Heading { after_hashes }
                    }
                    Tag::TableCell => Open::TableCell,
                    Tag::Item => Open::Item,
                    Tag::FootnoteDefinition(_) => Open::Footnote,
                    Tag::CodeBlock(_) | Tag::HtmlBlock | Tag::MetadataBlock(_) => Open::Kept,
                    _ => Open::Other,
                };
                self.open_blocks.push(open);
            }
            Event::End(_) => {
                self.open_blocks.pop();
            }
            _ => {}
        }
        let position = match event {
            Event::End(_) => range.end,
            _ => range.start,
        };
        self.outline.push(Block::Event(event), position);
    }

    fn add_to_run(&mut self, event: Event<'a>, range: Range<usize>) {
        if matches!(event, Event::InlineHtml(_)) {
            let tag = &self.source[range.clone()];
            self.note_links(tag, |at| range.start + at);
        }
        let mut start = range.start;
        // A backslash before a sign belongs to no event, but it is part of the text.
        if matches!(event, Event::Text(_))
            && start > self.claimed
            && self.source.as_bytes()[start - 1] == b'\\'
        {
            start -= 1;
        }
        let context = self.context();
        let run = self.run.get_or_insert_with(|| Run::new(self.source));
        if !matches!(event, Event::Start(_) | Event::End(_)) {
            self.claimed = range.end;
        }
        run.add(event, start..range.end, context, &mut self.outline.slots);
    }

    fn context(&self) -> Context {
        let in_table = self.open_blocks.last() == Some(&Open::TableCell);
        let in_hash_heading =
            self.open_blocks.last() == Some(&Open::Heading { after_hashes: true });
        Context {
            starts_line: !in_table && !in_hash_heading,
            in_table,
            in_hash_heading,
            ..Context::default()
        }
    }

    fn kind(&self) -> SlotKind {
        match self.open_blocks.last() {
            Some(Open::Heading { .. }) => SlotKind::Heading,
            Some(Open::TableCell) => SlotKind::TableCell,
            _ => self
                .open_blocks
                .iter()
                .rev()
                .find_map(|open| match open {
                    Open::Item => Some(SlotKind::ListItem),
                    Open::Footnote => Some(SlotKind::Footnote),
                    _ => None,
                })
                .unwrap_or(SlotKind::Text),
        }
    }

    fn next_part(&mut self) {
        if self.part_has_text {
            self.part += 1;
            self.part_has_text = false;
        }
    }

    /// The number of the next paragraph, when what is read now is one.
    fn next_paragraph(&mut self, is_one: bool) -> Option<u32> {
        is_one.then(|| {
            self.paragraphs += 1;
            self.paragraphs
        })
    }

    fn end_run(&mut self) {
        let Some(run) = self.run.take() else { return };
        let context = self.context();
        let kind = self.kind();
        // The slots of this run are its descriptions and titles, which it has added already, and itself.
        let first_new = run.first_slot.unwrap_or(self.outline.slots.len());
        let tags = run.tag_words.join(" ");
        self.defined_titles.extend_from_slice(&run.defined_titles);
        let paragraph = self.next_paragraph(kind != SlotKind::TableCell);
        let slot = run.end(kind, context);
        let end = slot.range.end;
        self.part_has_text |= !slot.text.plain_text().is_empty();
        if kind == SlotKind::Heading {
            // Every text under the heading says which it stands under, so a very long one is cut.
            let words = shown_words(&slot, &slot.text);
            let words = first_characters(&words, LONGEST_HEADING);
            self.heading = Some(words.to_string()).filter(|words| !words.is_empty());
        }
        self.outline.runs.push(self.outline.slots.len());
        self.outline.push(Block::Run, slot.range.start);
        self.outline.slots.push(slot);
        for slot in &mut self.outline.slots[first_new..] {
            slot.paragraph = paragraph;
            slot.part = self.part;
            slot.heading.clone_from(&self.heading);
        }
        self.leave(LeftKind::HtmlTags, tags, end, paragraph);
    }
}

/// The words of a text as they are seen, with those of code. The text may be the slot's own or a
/// translation of it.
pub(super) fn shown_words(slot: &Slot, text: &MarkedText) -> String {
    let shown = |number: u32| match slot.marks.get(number as usize - 1) {
        Some(mark) if mark.kind == MarkKind::EMOJI_NAME => "",
        Some(SourceMark {
            shape: Shape::Single(single),
            ..
        }) => single.shows.as_str(),
        _ => "",
    };
    text.pieces()
        .iter()
        .map(|piece| match piece {
            Piece::Text(text) => text.as_str(),
            Piece::Single(mark) => shown(mark.number),
            Piece::Start(_) | Piece::End(_) => "",
        })
        .collect()
}

fn is_inline(event: &Event<'_>) -> bool {
    match event {
        Event::Text(_)
        | Event::Code(_)
        | Event::InlineMath(_)
        | Event::DisplayMath(_)
        | Event::InlineHtml(_)
        | Event::FootnoteReference(_)
        | Event::SoftBreak
        | Event::HardBreak => true,
        Event::Start(tag) => matches!(
            tag,
            Tag::Emphasis
                | Tag::Strong
                | Tag::Strikethrough
                | Tag::Superscript
                | Tag::Subscript
                | Tag::Link { .. }
                | Tag::Image { .. }
        ),
        Event::End(tag) => matches!(
            tag,
            TagEnd::Emphasis
                | TagEnd::Strong
                | TagEnd::Strikethrough
                | TagEnd::Superscript
                | TagEnd::Subscript
                | TagEnd::Link
                | TagEnd::Image
        ),
        Event::Html(_) | Event::Rule | Event::TaskListMarker(_) => false,
    }
}

enum Token {
    Text(String),
    /// These three hold a position in the buffer's marks.
    Start(usize),
    End(usize),
    Single(usize),
    /// Where the next line of the same paragraph begins.
    LineEnd,
}

/// What has been read of one text.
struct Buffer {
    tokens: Vec<Token>,
    marks: Vec<SourceMark>,
    /// Where its first thing begins and its last one ends.
    first: usize,
    last: usize,
    /// The pairs that have begun and not ended.
    pairs: Vec<Pair>,
}

struct Pair {
    mark: usize,
    range: Range<usize>,
    title: String,
}

/// A picture whose description is being read.
struct Picture {
    range: Range<usize>,
    address: String,
    title: String,
    label: Option<String>,
}

struct Run<'a> {
    source: &'a str,
    /// The run itself, and on top of it the descriptions of the pictures that are open.
    buffers: Vec<Buffer>,
    pictures: Vec<Picture>,
    context: Context,
    /// The forced line break whose markup runs on to whatever comes next.
    line_break: Option<usize>,
    in_autolink: bool,
    /// The first slot that the run added for a description or a title.
    first_slot: Option<usize>,
    /// What the HTML tags of the run say.
    tag_words: Vec<String>,
    /// As in [`Walk::defined_titles`].
    defined_titles: Vec<(String, String, usize)>,
}

impl Buffer {
    fn new() -> Self {
        Self {
            tokens: Vec::new(),
            marks: Vec::new(),
            first: usize::MAX,
            last: 0,
            pairs: Vec::new(),
        }
    }

    fn cover(&mut self, range: &Range<usize>) {
        self.first = self.first.min(range.start);
        self.last = self.last.max(range.end);
    }

    fn mark(&mut self, kind: MarkKind, shape: Shape) -> usize {
        self.marks.push(SourceMark { kind, shape });
        self.marks.len() - 1
    }

    fn single(&mut self, kind: MarkKind, single: Single) -> usize {
        let mark = self.mark(kind, Shape::Single(single));
        self.tokens.push(Token::Single(mark));
        mark
    }
}

impl<'a> Run<'a> {
    fn new(source: &'a str) -> Self {
        Self {
            source,
            buffers: vec![Buffer::new()],
            pictures: Vec::new(),
            context: Context::default(),
            line_break: None,
            in_autolink: false,
            first_slot: None,
            tag_words: Vec::new(),
            defined_titles: Vec::new(),
        }
    }

    fn buffer(&mut self) -> &mut Buffer {
        let innermost = self.buffers.len() - 1;
        &mut self.buffers[innermost]
    }

    fn add(
        &mut self,
        event: Event<'a>,
        range: Range<usize>,
        context: Context,
        slots: &mut Vec<Slot>,
    ) {
        self.context = context;
        if self.in_autolink {
            self.in_autolink = !matches!(event, Event::End(TagEnd::Link));
            return;
        }
        if let Some(mark) = self.line_break.filter(|_| !matches!(event, Event::End(_))) {
            self.line_break = None;
            if let Shape::Single(Single {
                markup: Some(markup),
                ..
            }) = &mut self.buffer().marks[mark].shape
            {
                markup.end = range.start.max(markup.end);
            }
        }
        let single = |content: &str, shows: &str| Single {
            markup: Some(range.clone()),
            content: content.into(),
            shows: shows.into(),
            inner: Vec::new(),
        };
        match event {
            Event::Text(text) => {
                self.buffer().tokens.push(Token::Text(text.into_string()));
            }
            Event::Code(code) => {
                self.buffer().single(MarkKind::CODE, single(&code, &code));
            }
            Event::InlineMath(math) | Event::DisplayMath(math) => {
                self.buffer()
                    .single(MarkKind::FORMULA, single(&math, &math));
            }
            Event::InlineHtml(html) => {
                let words = words_in_tag(&html);
                if !words.is_empty() {
                    self.tag_words.push(words);
                }
                self.buffer().single(MarkKind::TAG, single(&html, ""));
            }
            Event::FootnoteReference(label) => {
                self.buffer()
                    .single(MarkKind::FOOTNOTE_SIGN, single(&label, ""));
            }
            Event::SoftBreak => self.buffer().tokens.push(Token::LineEnd),
            Event::HardBreak => {
                let mark = self.buffer().single(MarkKind::LINE_BREAK, single("", " "));
                self.line_break = Some(mark);
            }
            Event::Start(tag) => return self.start(tag, range),
            Event::End(tag) => return self.end_of(tag, &range, slots),
            Event::Html(_) | Event::Rule | Event::TaskListMarker(_) => {}
        }
        self.buffer().cover(&range);
    }

    fn start(&mut self, tag: Tag<'a>, range: Range<usize>) {
        match tag {
            Tag::Emphasis => self.begin_formatting(MarkKind::ITALIC, range, 1),
            Tag::Strong => self.begin_formatting(MarkKind::BOLD, range, 2),
            Tag::Strikethrough => {
                let signs = self.source[range.clone()]
                    .bytes()
                    .take_while(|&byte| byte == b'~')
                    .count();
                self.begin_formatting(MarkKind::STRUCK_OUT, range, signs.clamp(1, 2));
            }
            Tag::Link {
                link_type: LinkType::Autolink | LinkType::Email,
                dest_url,
                ..
            } => {
                let single = Single {
                    markup: Some(range.clone()),
                    shows: dest_url.to_string(),
                    content: dest_url.into_string(),
                    inner: Vec::new(),
                };
                self.buffer().single(MarkKind::ADDRESS, single);
                self.buffer().cover(&range);
                self.in_autolink = true;
            }
            Tag::Link {
                link_type,
                dest_url,
                title,
                id,
            } => {
                let range = self.with_empty_brackets(link_type, range);
                self.note_title_elsewhere(link_type, &dest_url, &title, range.start);
                let link = Link {
                    closing: 0..0,
                    label: self.label_kept(link_type, id),
                    address: dest_url.into_string(),
                    address_range: None,
                    title: None,
                };
                let title = match link_type {
                    LinkType::Inline => title.into_string(),
                    _ => String::new(),
                };
                let buffer = self.buffer();
                let mark = buffer.mark(MarkKind::LINK, Shape::Link(link));
                buffer.tokens.push(Token::Start(mark));
                buffer.first = buffer.first.min(range.start);
                buffer.pairs.push(Pair { mark, range, title });
            }
            Tag::Image {
                link_type,
                dest_url,
                title,
                id,
            } => {
                let range = self.with_empty_brackets(link_type, range);
                self.note_title_elsewhere(link_type, &dest_url, &title, range.start);
                self.pictures.push(Picture {
                    range,
                    address: dest_url.into_string(),
                    title: match link_type {
                        LinkType::Inline => title.into_string(),
                        _ => String::new(),
                    },
                    label: self.label_kept(link_type, id),
                });
                self.buffers.push(Buffer::new());
            }
            _ => {}
        }
    }

    /// The title of a reference link is written in its definition.
    fn note_title_elsewhere(&mut self, link_type: LinkType, address: &str, title: &str, at: usize) {
        if link_type != LinkType::Inline && !title.is_empty() {
            self.defined_titles.push((address.into(), title.into(), at));
        }
    }

    /// pulldown-cmark ends `[text][]` before its empty brackets.
    fn with_empty_brackets(&self, link_type: LinkType, range: Range<usize>) -> Range<usize> {
        if link_type == LinkType::Collapsed && self.source[range.end..].starts_with("[]") {
            range.start..range.end + 2
        } else {
            range
        }
    }

    /// The label of `[text]` or `[text][]`, as it has to be written where it stands.
    fn label_kept(&self, link_type: LinkType, label: CowStr<'_>) -> Option<String> {
        let own = matches!(link_type, LinkType::Shortcut | LinkType::Collapsed);
        own.then(|| {
            if self.context.in_table {
                label.replace('|', "\\|")
            } else {
                label.into_string()
            }
        })
    }

    fn begin_formatting(&mut self, kind: MarkKind, range: Range<usize>, signs: usize) {
        let delimiter = range.start..range.start + signs;
        let buffer = self.buffer();
        let mark = buffer.mark(kind, Shape::Formatting(delimiter));
        buffer.tokens.push(Token::Start(mark));
        buffer.first = buffer.first.min(range.start);
        buffer.pairs.push(Pair {
            mark,
            range,
            title: String::new(),
        });
    }

    fn end_of(&mut self, tag: TagEnd, range: &Range<usize>, slots: &mut Vec<Slot>) {
        match tag {
            TagEnd::Image => self.end_picture(slots),
            TagEnd::Link => self.end_link(slots),
            _ => {
                let buffer = self.buffer();
                if let Some(pair) = buffer.pairs.pop() {
                    buffer.tokens.push(Token::End(pair.mark));
                    buffer.last = buffer.last.max(range.end);
                }
            }
        }
    }

    fn end_link(&mut self, slots: &mut Vec<Slot>) {
        let Some(pair) = self.buffer().pairs.pop() else {
            return;
        };
        let source = self.source;
        // A link without any text is something that stays as it is.
        if matches!(self.buffer().tokens.last(), Some(&Token::Start(mark)) if mark == pair.mark) {
            let buffer = self.buffer();
            buffer.tokens.pop();
            if let Shape::Link(link) = &buffer.marks[pair.mark].shape {
                let single = Single {
                    markup: Some(pair.range.clone()),
                    content: link.address.clone(),
                    ..Single::default()
                };
                buffer.marks[pair.mark].shape = Shape::Single(single);
                buffer.tokens.push(Token::Single(pair.mark));
                buffer.cover(&pair.range);
            }
            return;
        }
        let closing = self.buffer().last..pair.range.end;
        let address = destination_in(&source[closing.clone()], "](")
            .map(|found| found.start + closing.start..found.end + closing.start);
        let title = self.title_slot(&pair.title, &closing, slots);
        let buffer = self.buffer();
        if let Shape::Link(link) = &mut buffer.marks[pair.mark].shape {
            link.closing = closing;
            link.title = title;
            // Without a `](` the address is in a definition.
            link.address_range = address;
        }
        buffer.tokens.push(Token::End(pair.mark));
        buffer.last = pair.range.end;
    }

    fn end_picture(&mut self, slots: &mut Vec<Slot>) {
        let (Some(picture), Some(description)) = (self.pictures.pop(), self.buffers.pop()) else {
            return;
        };
        // A break at the end of the description is a mark of the description, and ends with it.
        self.line_break = None;
        let described = !description.tokens.is_empty();
        let (first, last) = (description.first, description.last);
        let mut inner = Vec::new();
        if described {
            let (text, marks) = description.end(self.source);
            let (end, closing) = match &picture.label {
                Some(label) => (picture.range.end, format!("][{label}]")),
                None => (last, String::new()),
            };
            let context = Context {
                in_brackets: true,
                starts_line: false,
                ..self.context
            };
            inner.push(self.add_slot(
                slots,
                Slot {
                    kind: SlotKind::PictureDescription,
                    paragraph: None,
                    range: first..end,
                    closing,
                    text,
                    marks,
                    context,
                    part: 0,
                    heading: None,
                },
            ));
        }
        let after_description = if described {
            last
        } else {
            picture.range.start + 2
        };
        inner.extend(self.title_slot(
            &picture.title,
            &(after_description..picture.range.end),
            slots,
        ));
        let single = Single {
            markup: Some(picture.range.clone()),
            content: picture.address,
            shows: String::new(),
            inner,
        };
        let buffer = self.buffer();
        buffer.single(MarkKind::PICTURE, single);
        buffer.cover(&picture.range);
    }

    /// The title of a link or a picture, which stands before the `)` at the end.
    fn title_slot(
        &mut self,
        title: &str,
        closing: &Range<usize>,
        slots: &mut Vec<Slot>,
    ) -> Option<usize> {
        if title.is_empty() {
            return None;
        }
        let Some(range) = title_in(&self.source[closing.clone()]) else {
            let shown = (String::new(), title.to_string(), closing.start);
            self.defined_titles.push(shown);
            return None;
        };
        let range = range.start + closing.start..range.end + closing.start;
        let title_end = self.source[range.end..].chars().next();
        let context = Context {
            starts_line: false,
            title_end,
            ..self.context
        };
        Some(self.add_slot(
            slots,
            Slot {
                kind: SlotKind::LinkTitle,
                paragraph: None,
                range,
                closing: String::new(),
                text: title.into(),
                marks: Vec::new(),
                context,
                part: 0,
                heading: None,
            },
        ))
    }

    fn add_slot(&mut self, slots: &mut Vec<Slot>, slot: Slot) -> usize {
        self.first_slot.get_or_insert(slots.len());
        slots.push(slot);
        slots.len() - 1
    }

    fn end(mut self, kind: SlotKind, context: Context) -> Slot {
        let buffer = self.buffers.remove(0);
        let range = buffer.first..buffer.last.max(buffer.first);
        let (text, marks) = buffer.end(self.source);
        Slot {
            kind,
            paragraph: None,
            range,
            closing: String::new(),
            text,
            marks,
            context,
            part: 0,
            heading: None,
        }
    }
}

/// Where the text of a title stands in the end of a link, such as `](address "title")`.
fn title_in(closing: &str) -> Option<Range<usize>> {
    let address = destination_in(closing, "](");
    let after_address = address.map_or_else(
        || closing.find("](").map(|at| at + 2),
        |address| Some(address.end),
    )?;
    let end = closing.strip_suffix(')')?.trim_end().len().checked_sub(1)?;
    let open = match closing.get(end..)?.chars().next()? {
        '"' => '"',
        '\'' => '\'',
        ')' => '(',
        _ => return None,
    };
    let start = closing.get(after_address..end)?.find(open)? + after_address + 1;
    Some(start..end)
}

impl Buffer {
    /// The text with its marks numbered in the order in which they appear.
    fn end(mut self, source: &str) -> (MarkedText, Vec<SourceMark>) {
        self.join_lines();
        self.join_texts();
        self.take_out_what_is_no_word();
        self.join_code_tags(source);
        self.numbered()
    }

    fn join_lines(&mut self) {
        for at in 0..self.tokens.len() {
            if !matches!(self.tokens[at], Token::LineEnd) {
                continue;
            }
            let joint = if self.mark_beside(at) {
                " "
            } else {
                let before = at
                    .checked_sub(1)
                    .map_or("", |before| self.tokens[before].text());
                let after = self.tokens.get(at + 1).map_or("", Token::text);
                between_lines(before.chars().next_back(), after)
            };
            self.tokens[at] = Token::Text(joint.into());
        }
    }

    /// Whether a mark stands on either side of the line end at `at`. Its markup may read otherwise with
    /// nothing between: signs of formatting and formulas count only next to the right characters, and
    /// `]` takes a following `[` or `(` to itself.
    fn mark_beside(&self, at: usize) -> bool {
        let before = at.checked_sub(1).map(|before| &self.tokens[before]);
        [before, self.tokens.get(at + 1)].into_iter().any(|token| {
            matches!(
                token,
                Some(Token::Start(_) | Token::End(_) | Token::Single(_))
            )
        })
    }

    fn join_texts(&mut self) {
        let mut joined: Vec<Token> = Vec::with_capacity(self.tokens.len());
        for token in self.tokens.drain(..) {
            match (joined.last_mut(), token) {
                (Some(Token::Text(last)), Token::Text(text)) => last.push_str(&text),
                (_, token) => joined.push(token),
            }
        }
        self.tokens = joined;
    }

    /// Web and mail addresses and the names of emoji stay as they are, so each is a mark of its own.
    fn take_out_what_is_no_word(&mut self) {
        let tokens = std::mem::take(&mut self.tokens);
        for token in tokens {
            let Token::Text(text) = token else {
                self.tokens.push(token);
                continue;
            };
            let mut found: Vec<(Range<usize>, MarkKind)> = addresses(&text)
                .into_iter()
                .map(|range| (range, MarkKind::ADDRESS))
                .chain(
                    emoji_names(&text)
                        .into_iter()
                        .map(|range| (range, MarkKind::EMOJI_NAME)),
                )
                .collect();
            found.sort_by_key(|(range, _)| range.start);
            let mut done = 0;
            // More than the limit is never needed to refuse the file.
            for (range, kind) in found.into_iter().take(LARGEST_NUMBER_OF_PIECES + 1) {
                // A name of an emoji inside an address is a part of it.
                if range.start < done {
                    continue;
                }
                let content = &text[range.clone()];
                self.tokens
                    .push(Token::Text(text[done..range.start].into()));
                let single = Single {
                    markup: None,
                    content: content.into(),
                    shows: content.into(),
                    inner: Vec::new(),
                };
                self.single(kind, single);
                done = range.end;
            }
            self.tokens.push(Token::Text(text[done..].into()));
        }
    }

    /// `<kbd>Ctrl</kbd>` and the like are code written as tags, and what is in them is not to be translated.
    /// The two tags and what is between them become one mark where that can all stay as it is; elsewhere
    /// each is a tag of its own.
    fn join_code_tags(&mut self, source: &str) {
        let mut begun: Option<(usize, &'static str)> = None;
        let tokens = std::mem::take(&mut self.tokens);
        for token in tokens {
            self.tokens.push(token);
            let at = self.tokens.len() - 1;
            let Some((tag, markup)) = self.tag_at(at) else {
                continue;
            };
            match begun {
                None => begun = code_tag(&tag).map(|name| (at, name)),
                Some((start, name)) if closes(&tag, name) => {
                    begun = None;
                    let Some((_, first)) = self.tag_at(start) else {
                        continue;
                    };
                    if !self.can_stay_from(start) {
                        continue;
                    }
                    let range = first.start..markup.end;
                    let shows: String = self.tokens[start..]
                        .iter()
                        .map(|token| match token {
                            Token::Single(mark) => match &self.marks[*mark].shape {
                                Shape::Single(single) => &single.shows,
                                _ => "",
                            },
                            token => token.text(),
                        })
                        .collect();
                    self.tokens.truncate(start);
                    let single = Single {
                        content: source[range.clone()].into(),
                        markup: Some(range),
                        shows,
                        inner: Vec::new(),
                    };
                    self.single(MarkKind::CODE, single);
                }
                Some(_) => {}
            }
        }
    }

    /// Whether everything from the token at `start` on can be kept as it stands: no half of a pair, and
    /// nothing with a text of its own or an address that may have to change.
    fn can_stay_from(&self, start: usize) -> bool {
        let mut pairs: usize = 0;
        for token in &self.tokens[start..] {
            let mark = match token {
                Token::Start(mark) => {
                    pairs += 1;
                    mark
                }
                Token::Single(mark) => mark,
                Token::End(_) => match pairs.checked_sub(1) {
                    Some(fewer) => {
                        pairs = fewer;
                        continue;
                    }
                    None => return false,
                },
                _ => continue,
            };
            let changes = match &self.marks[*mark].shape {
                Shape::Formatting(_) => false,
                // A link to a heading follows the heading's words.
                Shape::Link(link) => link.title.is_some() || link.address.starts_with('#'),
                // So does a link written as a tag.
                Shape::Single(single) => {
                    let is_tag = self.marks[*mark].kind == MarkKind::TAG;
                    !single.inner.is_empty() || is_tag && !links_within(&single.content).is_empty()
                }
            };
            if changes {
                return false;
            }
        }
        pairs == 0
    }

    fn tag_at(&self, at: usize) -> Option<(String, Range<usize>)> {
        let Token::Single(mark) = self.tokens.get(at)? else {
            return None;
        };
        let mark = &self.marks[*mark];
        match &mark.shape {
            Shape::Single(Single {
                content,
                markup: Some(markup),
                ..
            }) if mark.kind == MarkKind::TAG => {
                Some((content.to_ascii_lowercase(), markup.clone()))
            }
            _ => None,
        }
    }

    fn numbered(mut self) -> (MarkedText, Vec<SourceMark>) {
        let mut marks: Vec<Option<SourceMark>> = self.marks.drain(..).map(Some).collect();
        let mut numbers = vec![0; marks.len()];
        let mut in_order = Vec::new();
        let mut number = |position: usize, marks: &mut Vec<Option<SourceMark>>| {
            let mark = marks[position].take()?;
            let new = Mark::new(in_order.len() as u32 + 1, mark.kind.clone()).showing(mark.shows());
            numbers[position] = new.number;
            in_order.push(mark);
            Some(new)
        };
        let mut pieces = Vec::with_capacity(self.tokens.len());
        for token in self.tokens {
            match token {
                Token::Text(text) => pieces.push(Piece::Text(text)),
                Token::Start(at) => pieces.extend(number(at, &mut marks).map(Piece::Start)),
                Token::Single(at) => pieces.extend(number(at, &mut marks).map(Piece::Single)),
                // Its number is that of its beginning, which has been seen.
                Token::End(at) => pieces.push(Piece::End(at as u32)),
                Token::LineEnd => {}
            }
        }
        for piece in &mut pieces {
            if let Piece::End(mark) = piece {
                *mark = numbers[*mark as usize];
            }
        }
        (pieces.into(), in_order)
    }
}

impl Token {
    /// The words of a piece of text; nothing for a mark.
    fn text(&self) -> &str {
        match self {
            Token::Text(text) => text,
            _ => "",
        }
    }
}

/// The name of the element that a tag opens, when what is in it is code.
fn code_tag(tag: &str) -> Option<&'static str> {
    ["code", "kbd", "samp", "var"].into_iter().find(|name| {
        tag.strip_prefix('<')
            .and_then(|rest| rest.strip_prefix(name))
            .is_some_and(|rest| {
                !rest.ends_with("/>") && rest.starts_with(|c: char| c == '>' || c.is_whitespace())
            })
    })
}

fn closes(tag: &str, name: &str) -> bool {
    tag.strip_prefix("</")
        .and_then(|rest| rest.strip_prefix(name))
        .is_some_and(|rest| rest.trim_start().starts_with('>'))
}
