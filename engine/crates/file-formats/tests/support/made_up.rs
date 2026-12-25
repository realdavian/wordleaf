//! Documents put together by chance from everything Markdown has, nested in one another. A seed makes the
//! same document every time.

use stand_in_translators::SeededRandom;

const WORDS: &[&str] = &[
    "water",
    "The",
    "rose",
    "quickly",
    "a",
    "1",
    "2024",
    "snake_case",
    "don't",
    "e.g.",
    "(see)",
    "C#",
    "3*4",
    "50%",
    "~5",
    "$5",
    "A&B",
    "<3",
    "x|y",
    "水位",
    "上涨。",
    "请“立即”撤离",
    "、",
    "日本語の",
    "テキスト",
    "ไทย",
    "한글",
    "مرحبا",
    "بالعالم",
    "שלום",
    "😀",
    "🎉",
    "café",
    "—",
    "...",
    "?!",
    "#1",
    "+1",
    "-",
    "=",
    ">",
    "\\*",
    "\\_",
    "\\[x\\]",
    "&amp;",
    "&copy;",
    "\\`",
    "\\\\",
    "[sic]",
    "1)",
];

struct Maker {
    random: SeededRandom,
    footnotes: usize,
    definitions: Vec<String>,
}

impl Maker {
    fn chance(&mut self, out_of: usize) -> bool {
        self.random.below(out_of) == 0
    }

    fn word(&mut self) -> &'static str {
        WORDS[self.random.below(WORDS.len())]
    }

    fn words(&mut self, most: usize) -> String {
        let count = 1 + self.random.below(most);
        let mut words = self.word().to_string();
        for _ in 1..count {
            // Now and then two words touch, as they do in Chinese.
            if !self.chance(8) {
                words.push(' ');
            }
            words.push_str(self.word());
        }
        words
    }

    /// One thing inside a line.
    fn piece(&mut self, depth: usize) -> String {
        let deeper = |maker: &mut Self| {
            if depth < 2 {
                maker.line(depth + 1)
            } else {
                maker.words(3)
            }
        };
        match self.random.below(28) {
            0 => format!("**{}**", deeper(self)),
            1 => format!("*{}*", deeper(self)),
            2 => format!("_{}_", self.words(2)),
            3 => format!("~~{}~~", deeper(self)),
            4 => format!("[{}](page.md)", deeper(self)),
            5 => format!(
                "[{}](<a page.md> \"{}\")",
                self.words(2),
                self.words(2).replace('"', "")
            ),
            6 => format!("![{}](picture.png)", self.words(3)),
            7 => format!("[![{}](badge.svg '{}')](home)", self.words(2), "A title"),
            8 => ["`code`", "`a|b`", "``a ` b``", "`<x>`", "`**`"][self.random.below(5)].into(),
            9 => [
                "<br>",
                "<sup>2</sup>",
                "<kbd>Ctrl</kbd>",
                "<!-- note -->",
                "<a href=\"#x\">y</a>",
            ][self.random.below(5)]
            .into(),
            10 => ["$x^2$", "$a|b$", "$$y$$"][self.random.below(3)].into(),
            11 => {
                self.footnotes += 1;
                format!("{}[^n{}]", self.word(), self.footnotes)
            }
            12 => [
                "<https://a.example/x_y>",
                "<a@b.example>",
                "https://b.example/(c)",
                "www.d.example",
            ][self.random.below(4)]
            .into(),
            13 => {
                let label = format!("ref {}", self.definitions.len());
                let text = self.words(2);
                self.definitions.push(label.clone());
                format!("[{text}][{label}]")
            }
            14 => {
                let label = format!("see {} {}", self.definitions.len(), self.word());
                let label = label.replace(['[', ']', '\\'], "");
                self.definitions.push(label.clone());
                let brackets = if self.chance(2) { "[]" } else { "" };
                format!("[{label}]{brackets}")
            }
            15 => ["[top](#top)", "[again](#top-1)", "[no](#nowhere)"][self.random.below(3)].into(),
            16 => [
                "<sub>small words</sub>",
                "<a href=\"there.md\">linked words</a>",
                "<img src=\"logo.png\" alt=\"The logo\">",
                "<span title=\"Said on hovering\">here</span>",
                "<code>not words</code>",
            ][self.random.below(5)]
            .into(),
            17 => [":tada:", ":white_check_mark:", ":+1:", "10:30"][self.random.below(4)].into(),
            // Links to the headings that [`Maker::named_heading`] makes, in Markdown and in HTML.
            18 => [
                "[go](#install-it)",
                "[more](#use)",
                "<a href=\"#install-it\">menu</a>",
                "<a href='#use-1'>again</a>",
                "<a href=#use>there</a>",
                "<code><a href=\"#install-it\">c</a></code>",
                "<a name=\"kept\"></a>[kept](#kept)",
            ][self.random.below(7)]
            .into(),
            _ => self.words(4),
        }
    }

    fn line(&mut self, depth: usize) -> String {
        let count = 1 + self.random.below(if depth == 0 { 5 } else { 2 });
        let mut line = self.piece(depth);
        for _ in 1..count {
            if !self.chance(10) {
                line.push(' ');
            }
            line.push_str(&self.piece(depth));
        }
        line
    }

    /// A paragraph of one or several lines.
    fn paragraph(&mut self) -> Vec<String> {
        let mut lines = vec![self.line(0)];
        while self.chance(3) {
            if self.chance(3) {
                let end = if self.chance(2) { "  " } else { "\\" };
                if let Some(last) = lines.last_mut() {
                    last.push_str(end);
                }
            }
            lines.push(self.line(0));
        }
        lines
    }

    fn table(&mut self) -> Vec<String> {
        let columns = 1 + self.random.below(3);
        let mut lines = Vec::new();
        for row in 0..2 + self.random.below(3) {
            let cells: Vec<String> = (0..columns)
                .map(|_| {
                    let cell = if self.chance(8) {
                        String::new()
                    } else {
                        self.piece(1)
                    };
                    // A pipe that is not escaped would end the cell.
                    cell.replace("\\|", "|").replace('|', "\\|")
                })
                .collect();
            lines.push(format!("| {} |", cells.join(" | ")));
            if row == 0 {
                lines.push(format!(
                    "|{}",
                    [":--|", "--:|", "---|"][self.random.below(3)].repeat(columns)
                ));
            }
        }
        lines
    }

    fn prefixed(lines: Vec<String>, first: &str, rest: &str) -> Vec<String> {
        lines
            .into_iter()
            .enumerate()
            .map(|(number, line)| {
                let prefix = if number == 0 { first } else { rest };
                if line.is_empty() {
                    prefix.trim_end().into()
                } else {
                    format!("{prefix}{line}")
                }
            })
            .collect()
    }

    fn block(&mut self, depth: usize) -> Vec<String> {
        let choices = if depth < 3 { 14 } else { 7 };
        match self.random.below(choices) {
            0 | 1 => self.paragraph(),
            2 => self.table(),
            3 => {
                let text = match self.random.below(6) {
                    0 | 1 => "Top".into(),
                    2 => "Install it".into(),
                    3 => "Use".into(),
                    _ => self.line(0),
                };
                match self.random.below(3) {
                    0 => vec![text, ["===", "---"][self.random.below(2)].into()],
                    closing => {
                        let signs = "#".repeat(1 + self.random.below(4));
                        let end = if closing == 1 { " ##" } else { "" };
                        vec![format!("{signs} {text}{end}")]
                    }
                }
            }
            4 => match self.random.below(3) {
                0 => vec!["```sh".into(), "echo **kept**".into(), "```".into()],
                1 => vec!["    let kept = 1;".into()],
                _ => vec!["~~~".into(), "[kept](x)".into(), "~~~".into()],
            },
            5 => match self.random.below(3) {
                0 => vec![
                    "<p align=\"center\">".into(),
                    "<b>Kept</b>".into(),
                    "</p>".into(),
                ],
                1 => vec!["<!-- a comment -->".into()],
                _ => vec!["***".into()],
            },
            6 => match self.random.below(9) {
                0 => ["<p align=\"center\">", "These words are for you.", "</p>"]
                    .map(String::from)
                    .into(),
                1 => [
                    "<details><summary>Click here</summary>",
                    "",
                    "More **words** inside.",
                    "",
                    "</details>",
                ]
                .map(String::from)
                .into(),
                2 => [
                    "<table>",
                    "<tr><td>A cell</td><td><code>not</code></td></tr>",
                    "</table>",
                ]
                .map(String::from)
                .into(),
                3 => [
                    "<div>",
                    "<img alt='Shown words' src=x.png title=\"Hover words\">",
                    "</div>",
                ]
                .map(String::from)
                .into(),
                4 => ["<div><!-- unseen words -->&nbsp;</div>"]
                    .map(String::from)
                    .into(),
                5 => ["<sup>", "raised words", "</sup>"].map(String::from).into(),
                6 => [
                    "<p align=\"center\">",
                    "  <a href=\"#install-it\">Install</a> · <a href='#use'>Use</a> · <a href=\"#top\">Top</a>",
                    "</p>",
                ]
                .map(String::from)
                .into(),
                _ => vec!["$$".into(), "x | y".into(), "$$".into()],
            },
            7 | 8 => {
                let mut lines = Vec::new();
                let ordered = self.chance(2);
                let loose = self.chance(3);
                for number in 0..1 + self.random.below(3) {
                    let marker = if ordered {
                        format!("{}. ", number + 1)
                    } else {
                        "- ".into()
                    };
                    let mut item = self.blocks(depth + 1, 2);
                    if self.chance(6) && item[0].starts_with(char::is_alphabetic) {
                        item[0].insert_str(0, "[ ] ");
                    }
                    let indent = " ".repeat(marker.len());
                    if loose && number > 0 {
                        lines.push(String::new());
                    }
                    lines.extend(Self::prefixed(item, &marker, &indent));
                }
                lines
            }
            9 | 10 => Self::prefixed(self.blocks(depth + 1, 3), "> ", "> "),
            11 => {
                let mut alert = vec!["[!NOTE]".into()];
                alert.extend(self.paragraph());
                Self::prefixed(alert, "> ", "> ")
            }
            _ => self.paragraph(),
        }
    }

    fn blocks(&mut self, depth: usize, most: usize) -> Vec<String> {
        let mut lines = self.block(depth);
        for _ in 1..1 + self.random.below(most) {
            lines.push(String::new());
            lines.extend(self.block(depth));
        }
        lines
    }
}

pub fn document(seed: u64) -> String {
    let mut maker = Maker {
        random: SeededRandom::new(seed),
        footnotes: 0,
        definitions: Vec::new(),
    };
    let mut lines = Vec::new();
    if maker.chance(10) {
        let front: &[&str] = match maker.random.below(5) {
            // Data, which is kept.
            0 => &["---", "title: Kept", "---", ""],
            1 => &[
                "---",
                "# a comment",
                "tags:",
                "- one",
                "  two: three",
                "",
                "---",
                "",
            ],
            2 => &["+++", "title = \"Kept\"", "[params]", "+++", ""],
            // Words between two rules, which are text.
            3 => &[
                "---",
                "Note: read this first.",
                "",
                "Many words here.",
                "",
                "---",
                "",
            ],
            _ => &["---", "Some words to read", "---", ""],
        };
        lines.extend(front.iter().map(|&line| String::from(line)));
    }
    lines.extend(maker.blocks(0, 6));
    for number in 1..=maker.footnotes {
        lines.push(String::new());
        lines.push(format!("[^n{number}]: {}", maker.words(5)));
    }
    lines.push(String::new());
    for (number, label) in maker.definitions.clone().into_iter().enumerate() {
        let address = match number % 6 {
            3 => "#top",
            4 => "#install-it",
            _ => "there.md",
        };
        let title = if number % 5 == 4 {
            " \"A title to see\""
        } else {
            ""
        };
        lines.push(format!("[{label}]: {address}{title}"));
    }
    let end = if maker.chance(5) { "\r\n" } else { "\n" };
    let mut document = lines.join(end);
    if maker.chance(2) {
        document.push_str(end);
    }
    document
}
