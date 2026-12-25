//! Whether a text fits into its box, and how much smaller its letters have to be if it does not. PowerPoint itself
//! only finds that out when somebody edits the text. This is an estimate, and the original is measured in the same
//! way.

use super::letter_widths::{LetterWidths, is_wide};

/// A paragraph as the estimate needs it. Lengths are in points.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Paragraph {
    pub(super) text: String,
    pub(super) size: f64,
    pub(super) widths: LetterWidths,
    pub(super) spacing: Spacing,
    pub(super) before: Spacing,
    pub(super) after: Spacing,
    pub(super) indent: f64,
}

/// A distance between lines or paragraphs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Spacing {
    /// Compared with the height of a line.
    Lines(f64),
    /// It stays as it is, however small the letters are.
    Points(f64),
    /// In points too, but it is made smaller together with the letters.
    PointsAsLetters(f64),
}

/// The place that a text has.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Room {
    pub(super) width: f64,
    pub(super) height: f64,
    /// Whether a line that is too long goes on in the next one.
    pub(super) breaks_lines: bool,
}

/// How much smaller the letters are than they say, and by how much the lines are closer together.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Shrink {
    pub(super) letters: f64,
    pub(super) closer: f64,
}

/// The steps that PowerPoint takes itself.
const STEPS: [(f64, f64); 8] = [
    (0.925, 0.1),
    (0.85, 0.2),
    (0.775, 0.2),
    (0.70, 0.2),
    (0.625, 0.2),
    (0.55, 0.2),
    (0.475, 0.2),
    (0.40, 0.2),
];

/// The height of a line for letters of size 1.
const LINE: f64 = 1.2;

/// How far a text may go over the edge: less than the estimate is wrong by.
const TOLERANCE: f64 = 1.02;

/// How the translation has to be shrunk so that it takes no more room than the box has, or than the original took
/// if that was more. `None` when it can stay as the original is.
pub(super) fn shrink(
    original: &[Paragraph],
    translation: &[Paragraph],
    room: Room,
    now: Shrink,
) -> Option<Shrink> {
    // PowerPoint makes the letters in a diagram so large that the longest word just fits.
    let width = original
        .iter()
        .map(|paragraph| {
            paragraph.widest(room.breaks_lines) * paragraph.size * now.letters + paragraph.indent
        })
        .fold(room.width, f64::max);
    let room = Room { width, ..room };
    let height = room.height.max(measured(original, room, now).height) * TOLERANCE;
    let fits = |shrink| {
        let after = measured(translation, room, shrink);
        after.height <= height && !after.is_too_wide
    };
    if fits(now) {
        return None;
    }
    let mut steps = STEPS
        .into_iter()
        .map(|(letters, closer)| Shrink { letters, closer })
        .filter(|step| step.letters < now.letters);
    let smallest = steps.clone().next_back();
    steps.find(|step| fits(*step)).or(smallest)
}

impl Paragraph {
    /// The widest of what stays together in a line, in letters of size 1.
    fn widest(&self, breaks_lines: bool) -> f64 {
        let width = |text: &str| self.widths.width(text.trim_end());
        self.text
            .split('\n')
            .map(|line| {
                if breaks_lines {
                    words(line).map(width).fold(0.0, f64::max)
                } else {
                    width(line)
                }
            })
            .fold(0.0, f64::max)
    }
}

struct Measured {
    height: f64,
    /// Whether a word, or a line that is not broken, is wider than the box.
    is_too_wide: bool,
}

fn measured(paragraphs: &[Paragraph], room: Room, shrink: Shrink) -> Measured {
    let mut all = Measured {
        height: 0.0,
        is_too_wide: false,
    };
    for (number, paragraph) in paragraphs.iter().enumerate() {
        let size = paragraph.size * shrink.letters;
        let width = ((room.width - paragraph.indent) / size).max(1.0);
        let (lines, is_too_wide) = if room.breaks_lines {
            lines(&paragraph.text, paragraph.widths, width)
        } else {
            let is_too_wide = paragraph.widest(false) > width * TOLERANCE;
            (paragraph.text.split('\n').count(), is_too_wide)
        };
        let line = match paragraph.spacing {
            Spacing::Lines(lines) => size * LINE * (lines - shrink.closer).max(0.5),
            Spacing::Points(points) => points,
            Spacing::PointsAsLetters(points) => points * shrink.letters,
        };
        #[allow(clippy::cast_precision_loss)]
        let height = line * lines as f64;
        all.height += height;
        all.is_too_wide |= is_too_wide;
        let space = |space| match space {
            Spacing::Lines(lines) => size * LINE * lines,
            Spacing::Points(points) => points,
            Spacing::PointsAsLetters(points) => points * shrink.letters,
        };
        if number > 0 {
            all.height += space(paragraph.before);
        }
        if number + 1 < paragraphs.len() {
            all.height += space(paragraph.after);
        }
    }
    all
}

/// How many lines a text takes in `room`, measured in letters of size 1, and whether one of its words is wider.
fn lines(text: &str, widths: LetterWidths, room: f64) -> (usize, bool) {
    let mut lines = 0;
    let mut divides_words = false;
    for line in text.split('\n') {
        lines += 1;
        let mut at = 0.0;
        for word in words(line) {
            let end = word.trim_end();
            let width = widths.width(end);
            if at > 0.0 && at + width > room {
                lines += 1;
                at = 0.0;
            }
            if width > room * TOLERANCE {
                divides_words = true;
                let mut rest = width;
                while rest > room {
                    lines += 1;
                    rest -= room;
                }
                at = rest;
            } else {
                at += width;
            }
            at += widths.width(&word[end.len()..]);
        }
    }
    (lines, divides_words)
}

/// What stays together in a line: a word with the spaces behind it, or a single Chinese or Japanese sign.
fn words(line: &str) -> impl Iterator<Item = &str> {
    let mut rest = line;
    std::iter::from_fn(move || {
        let first = rest.chars().next()?;
        let mut end = first.len_utf8();
        let mut last = first;
        for (at, sign) in rest.char_indices().skip(1) {
            let is_behind_space = last.is_whitespace() && !sign.is_whitespace();
            let is_beside_wide = (is_wide(sign) || is_wide(last)) && !sign.is_whitespace();
            if is_behind_space || is_beside_wide {
                break;
            }
            end = at + sign.len_utf8();
            last = sign;
        }
        let (word, after) = rest.split_at(end);
        rest = after;
        Some(word)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paragraph(text: &str) -> Paragraph {
        Paragraph {
            text: text.into(),
            size: 10.0,
            widths: LetterWidths::of("Arial", false),
            spacing: Spacing::Lines(1.0),
            before: Spacing::Lines(0.0),
            after: Spacing::Lines(0.0),
            indent: 0.0,
        }
    }

    const FULL: Shrink = Shrink {
        letters: 1.0,
        closer: 0.0,
    };

    /// The size of the letters for a translation of a text that takes a single line of 12 points.
    fn size_for(text: &str, width: f64, height: f64) -> f64 {
        let room = Room {
            width,
            height,
            breaks_lines: true,
        };
        let found = shrink(&[paragraph("a")], &[paragraph(text)], room, FULL);
        found.map_or(1.0, |found| found.letters)
    }

    fn is_near(is: f64, wanted: f64) {
        assert!((is - wanted).abs() < 1e-9, "{is} instead of {wanted}");
    }

    #[test]
    fn letters_get_smaller_step_by_step_until_the_text_fits() {
        // "aaaa" is 22.24 points wide.
        is_near(size_for("aaaa", 23.0, 12.0), 1.0);
        is_near(size_for("aaaa aaaa", 23.0, 24.0), 1.0);
        is_near(size_for("aaaa aaaa", 23.0, 20.0), 0.925);
        is_near(size_for("aaaa aaaa", 23.0, 12.0), 0.625);
        // One long word is not divided while there is another way.
        is_near(size_for("aaaaa", 23.0, 100.0), 0.775);
        // Letters are never smaller than that.
        is_near(size_for(&"aaaa ".repeat(50), 23.0, 12.0), 0.40);
    }

    #[test]
    fn a_translation_may_take_as_much_room_as_the_original_did() {
        let room = Room {
            width: 23.0,
            height: 5.0,
            breaks_lines: true,
        };
        let (original, longer) = ([paragraph("aaaa aaaa")], [paragraph("aaaa aaaa aaaa")]);
        assert_eq!(shrink(&original, &original, room, FULL), None);
        assert!(shrink(&original, &longer, room, FULL).is_some());
        // Neither does it get larger letters than the original has.
        let now = Shrink {
            letters: 0.625,
            closer: 0.2,
        };
        let found = shrink(&original, &[paragraph(&"aaaa ".repeat(9))], room, now);
        assert!(found.unwrap_or(FULL).letters < 0.625);
    }

    #[test]
    fn distances_between_lines_and_paragraphs_count() {
        let room = Room {
            width: 100.0,
            height: 100.0,
            breaks_lines: true,
        };
        let height = |spacing, before, after, shrink| {
            let paragraph = Paragraph {
                spacing,
                before,
                after,
                ..paragraph("a\na")
            };
            measured(&[paragraph.clone(), paragraph], room, shrink).height
        };
        let none = Spacing::Lines(0.0);
        is_near(height(Spacing::Lines(1.0), none, none, FULL), 48.0);
        is_near(height(Spacing::Points(20.0), none, none, FULL), 80.0);
        let half = Shrink {
            letters: 0.5,
            closer: 0.2,
        };
        is_near(height(Spacing::Lines(1.0), none, none, half), 19.2);
        is_near(height(Spacing::Points(20.0), none, none, half), 80.0);
        is_near(
            height(Spacing::PointsAsLetters(20.0), none, none, half),
            40.0,
        );
        // Not above the first and not below the last.
        let between = (Spacing::Lines(0.5), Spacing::Points(3.0));
        is_near(
            height(Spacing::Lines(1.0), between.0, between.1, FULL),
            57.0,
        );
    }

    #[test]
    fn a_line_ends_between_words_and_beside_any_chinese_sign() {
        let widths = LetterWidths::of("Arial", false);
        for (text, room, is) in [
            ("", 5.0, (1, false)),
            ("one two", 100.0, (1, false)),
            ("one\ntwo", 100.0, (2, false)),
            ("one two", 2.0, (2, false)),
            ("\u{732b}\u{732b}\u{732b}\u{732b}", 2.0, (2, false)),
            ("one\u{732b}\u{732b}", 2.7, (2, false)),
            ("incomprehensible", 3.0, (3, true)),
        ] {
            assert_eq!(lines(text, widths, room), is, "{text}");
        }
    }

    #[test]
    fn a_text_that_is_not_broken_has_one_line_for_each_that_it_says() {
        let room = |width| Room {
            width,
            height: 24.0,
            breaks_lines: false,
        };
        let translation = [paragraph("aaaa aaaa\na")];
        let found = |width| shrink(&[paragraph("a\na")], &translation, room(width), FULL);
        // 47.26 points wide.
        assert_eq!(found(48.0), None);
        assert!(found(40.0).is_some_and(|found| (0.775..=0.85).contains(&found.letters)));
    }
}
