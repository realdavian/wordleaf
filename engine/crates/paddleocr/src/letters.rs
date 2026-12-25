//! Reads the letters of lines. The model goes along a line in small steps and says at each which letter it sees, or
//! none.

use file_formats::FoundWord;
use rten::Model;
use rten_tensor::NdTensor;
use rten_tensor::prelude::*;
use unicode_normalization::UnicodeNormalization;

use crate::Problem;
use crate::picture::{Part, Picture};

/// The model reads lines of this height.
const HEIGHT: usize = 48;
/// The narrowest and the widest line it is given. A longer one is squeezed.
const NARROWEST: usize = 320;
const WIDEST: usize = 3200;
/// Lines that are read together, and how wide they are together at most.
const MOST_AT_ONCE: usize = 8;
const WIDEST_AT_ONCE: usize = 6400;

pub(crate) struct LineReader {
    pub(crate) model: Model,
    /// In the order of the model. Before them it has a place for "no letter", and after them one for the space.
    pub(crate) letters: Vec<String>,
    pub(crate) is_right_to_left: bool,
}

/// What stands in a line.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct ReadLine {
    pub(crate) text: String,
    /// From 0 to 1.
    pub(crate) sureness: f32,
    /// Their sides are shares of the width of the line.
    pub(crate) words: Vec<FoundWord>,
}

/// A letter and where its middle is, as a share of the width of the line.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Letter<'a> {
    text: &'a str,
    middle: f32,
}

impl LineReader {
    /// What stands in each of the parts.
    pub(crate) fn read(&self, picture: &Picture, parts: &[Part]) -> Result<Vec<ReadLine>, Problem> {
        let width = |part: &Part| {
            let width = HEIGHT as f32 * part.width() / part.height().max(1.0);
            (width.ceil() as usize).clamp(1, WIDEST)
        };
        // Lines of about the same width are read together, because all are filled up to the widest.
        let mut order: Vec<usize> = (0..parts.len()).collect();
        order.sort_by_key(|&at| width(&parts[at]));
        let mut read = vec![ReadLine::default(); parts.len()];
        let mut rest = order.as_slice();
        while !rest.is_empty() {
            let count = (1..=rest.len().min(MOST_AT_ONCE))
                .rev()
                .find(|&count| count * width(&parts[rest[count - 1]]) <= WIDEST_AT_ONCE)
                .unwrap_or(1);
            let (together, others) = rest.split_at(count);
            rest = others;
            let widest = width(&parts[together[count - 1]]).max(NARROWEST);
            let mut colours = vec![0.0; count * 3 * HEIGHT * widest];
            for (line, &at) in colours.chunks_exact_mut(3 * HEIGHT * widest).zip(together) {
                let width = width(&parts[at]);
                let part =
                    picture.for_model(&parts[at], width, HEIGHT, |_, share| 2.0 * share - 1.0);
                for (row, colours) in line.chunks_exact_mut(widest).zip(part.chunks_exact(width)) {
                    row[..width].copy_from_slice(colours);
                }
            }
            let input = NdTensor::from_data([count, 3, HEIGHT, widest], colours);
            let output = self.model.run_one(input.view().into(), None)?;
            let likely: NdTensor<f32, 3> = output.try_into()?;
            let [_, steps, choices] = likely.shape();
            if choices != self.letters.len() + 2 {
                return Err(Problem::Models);
            }
            let likely = likely.to_vec();
            for (likely, &at) in likely.chunks_exact(steps * choices).zip(together) {
                let filled = widest as f32 / width(&parts[at]) as f32;
                let (letters, sureness) = self.letters_in(likely, choices, filled);
                read[at] = line_of(letters, sureness, self.is_right_to_left);
            }
        }
        Ok(read)
    }

    /// The letters from the left to the right, and how sure they are on the whole. `filled` is by how much what was
    /// read is wider than the line.
    fn letters_in(&self, likely: &[f32], choices: usize, filled: f32) -> (Vec<Letter<'_>>, f32) {
        let steps = likely.len() / choices;
        let mut letters: Vec<Letter> = Vec::new();
        let (mut sum, mut before) = (0.0, 0);
        for (step, likely) in likely.chunks_exact(choices).enumerate() {
            let (choice, likely) = likely
                .iter()
                .enumerate()
                .max_by(|(_, one), (_, other)| one.total_cmp(other))
                .unwrap_or((0, &0.0));
            // The same letter in two steps in a row is one; when it stands there twice, there is a step without one
            // between.
            if choice != 0 && choice != before {
                let text = self.letters.get(choice - 1).map_or(" ", String::as_str);
                let middle = (step as f32 + 0.5) / steps as f32 * filled;
                letters.push(Letter {
                    text: if text.trim().is_empty() { " " } else { text },
                    middle: middle.min(1.0),
                });
                sum += likely;
            }
            before = choice;
        }
        let count = letters.len().max(1) as f32;
        (letters, sum / count)
    }
}

/// The line that these letters make, given from the left to the right.
fn line_of(mut letters: Vec<Letter>, sureness: f32, is_right_to_left: bool) -> ReadLine {
    let mut distances: Vec<f32> = letters
        .windows(2)
        .map(|pair| pair[1].middle - pair[0].middle)
        .collect();
    distances.sort_by(f32::total_cmp);
    let usual = distances.get(distances.len() / 2).copied().unwrap_or(1.0);
    if is_right_to_left {
        put_in_order_from_the_right(&mut letters);
    }
    let mut text = String::new();
    let mut words = Vec::new();
    let mut length = 0;
    for word in letters.split(|letter| letter.text == " ") {
        let written: String = word.iter().map(|letter| as_typed(letter.text)).collect();
        if written.is_empty() {
            continue;
        }
        if !text.is_empty() {
            text.push(' ');
            length += 1;
        }
        // A letter reaches about as far as half of the way to the next.
        let middles = || word.iter().map(|letter| letter.middle);
        let count = written.chars().count();
        words.push(FoundWord {
            start: length,
            length: count,
            left: f64::from((middles().fold(1.0, f32::min) - 0.5 * usual).max(0.0)),
            right: f64::from((middles().fold(0.0, f32::max) + 0.5 * usual).min(1.0)),
        });
        length += count;
        text += &written;
    }
    reach_into_spaces(&mut words, f64::from(usual));
    ReadLine {
        text,
        sureness,
        words,
    }
}

/// Lets each word reach a little into the space beside it, as Apple's text recognition does: what looks for columns
/// takes a wide space for one, and typewriters put two after a full stop. A space between columns stays wide enough
/// to be seen.
fn reach_into_spaces(words: &mut [FoundWord], usual: f64) {
    let mut order: Vec<usize> = (0..words.len()).collect();
    order.sort_by(|&one, &other| words[one].left.total_cmp(&words[other].left));
    for pair in order.windows(2) {
        let space = words[pair[1]].left - words[pair[0]].right;
        let further = (space / 3.0).clamp(0.0, 0.5 * usual);
        words[pair[0]].right += further;
        words[pair[1]].left -= further;
    }
}

/// Some Arabic letters are seen in the form that they are drawn in, which nobody types. All else is left as it is
/// printed.
fn as_typed(letter: &str) -> String {
    let is_drawn_form = |sign| matches!(sign, '\u{FB50}'..='\u{FDFF}' | '\u{FE70}'..='\u{FEFE}');
    if letter.contains(is_drawn_form) {
        letter.nfkc().collect()
    } else {
        letter.into()
    }
}

/// The model says what it sees from the left to the right. Arabic is read the other way, but numbers and words in
/// Latin letters within it are not.
fn put_in_order_from_the_right(letters: &mut [Letter]) {
    letters.reverse();
    let runs_from_the_left = |letter: &Letter| {
        let mut signs = letter.text.chars();
        signs.any(|sign| sign.is_ascii_alphanumeric() || ('\u{660}'..='\u{669}').contains(&sign))
    };
    let mut start = 0;
    while start < letters.len() {
        if !runs_from_the_left(&letters[start]) {
            start += 1;
            continue;
        }
        // Signs between two such letters belong to them, as in "3.14" and "Hy-MT3 model".
        let end = (start..letters.len())
            .take_while(|&at| runs_from_the_left(&letters[at]) || letters[at].text.is_ascii())
            .filter(|&at| runs_from_the_left(&letters[at]))
            .last()
            .unwrap_or(start);
        letters[start..=end].reverse();
        start = end + 1;
    }
    for letter in letters {
        letter.text = match letter.text {
            "(" => ")",
            ")" => "(",
            "[" => "]",
            "]" => "[",
            "«" => "»",
            "»" => "«",
            other => other,
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn letters_of(text: &str) -> Vec<Letter<'_>> {
        let count = text.chars().count() as f32;
        text.char_indices()
            .enumerate()
            .map(|(at, (start, sign))| Letter {
                text: &text[start..start + sign.len_utf8()],
                middle: (at as f32 + 0.5) / count,
            })
            .collect()
    }

    fn from_the_right(seen: &str) -> String {
        let mut letters = letters_of(seen);
        put_in_order_from_the_right(&mut letters);
        letters.iter().map(|letter| letter.text).collect()
    }

    #[test]
    fn a_word_knows_its_letters_and_its_place() {
        let line = line_of(letters_of("one.  two      three"), 0.9, false);
        assert_eq!(line.text, "one. two three");
        let places: Vec<_> = line
            .words
            .iter()
            .map(|word| (word.start, word.length))
            .collect();
        assert_eq!(places, [(0, 4), (5, 3), (9, 5)]);
        let space = |at: usize| 20.0 * (line.words[at + 1].left - line.words[at].right);
        // In letters: two after a full stop come to less than one, and a column stays apart.
        assert!((0.1..=1.01).contains(&space(0)), "{}", space(0));
        assert!(space(1) > 4.0, "{}", space(1));
    }

    #[test]
    fn letters_stay_as_they_are_printed() {
        for printed in ["，", "²", "½", "①", "é"] {
            assert_eq!(as_typed(printed), printed);
        }
        assert_eq!(as_typed("\u{FE8D}"), "ا");
    }

    #[test]
    fn numbers_and_latin_words_within_arabic_keep_their_order() {
        assert_eq!(from_the_right("جبا"), "ابج");
        assert_eq!(from_the_right("ب 3.14 ا"), "ا 3.14 ب");
        assert_eq!(from_the_right("ب Hy-MT3 model ا"), "ا Hy-MT3 model ب");
        // Seen as "(ا)", because brackets are drawn the other way round.
        assert_eq!(from_the_right("(ا) ب"), "ب (ا)");
        assert_eq!(from_the_right("ب ا ."), ". ا ب");
        assert_eq!(from_the_right(""), "");
    }
}
