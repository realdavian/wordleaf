//! The order in which the letters of a line are read. Hebrew, Arabic and their like are read from right to left, and
//! the numbers and the words in other scripts among them from left to right, as the Unicode standard orders them.

use unicode_normalization::UnicodeNormalization;
use unicode_properties::{GeneralCategoryGroup, UnicodeGeneralCategory};

use super::lines::{is_read_from_right, is_word_gap};
use super::page_content::{Letter, PageContent};

/// A letter in its place among the others as they are read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct ReadLetter {
    /// Its number on the page.
    pub number: usize,
    /// Whether a space stands between it and the one read before it.
    pub begins_a_word: bool,
    /// Whether it is a bracket that is drawn the other way round than it is written.
    pub is_mirrored: bool,
}

/// A letter and the signs over and under it, or the gap between two words.
#[derive(Debug, Clone)]
struct Place {
    /// Empty for a gap.
    letters: Vec<usize>,
    kind: Kind,
    is_mirrored: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    FromRight,
    FromLeft,
    Digit,
    /// Joins two numbers, as in "3.5".
    Joint,
    /// Joins two numbers except in Arabic, as in "1990-1995".
    Dash,
    /// Belongs to the number beside it except in Arabic, as in "5%".
    Unit,
    Other,
    Gap,
}

/// The letters of a line, whose numbers are given from left to right, in the order in which they are read.
pub(super) fn as_read(letters: &[usize], page: &PageContent) -> Vec<ReadLetter> {
    let is_from_right = |&at: &usize| {
        let letter = &page.letters[at];
        // What was read in a picture stands in the order in which it is read already.
        !letter.is_recognised && letter.text.chars().any(is_read_from_right)
    };
    if !letters.iter().any(is_from_right) {
        return from_left(letters, page);
    }
    let mut places = places(letters, page);
    let is_told = |place: &&Place| matches!(place.kind, Kind::FromRight | Kind::FromLeft);
    let ends = [
        places.iter().find(is_told),
        places.iter().rev().find(is_told),
    ];
    let is_told_from_right = ends.iter().flatten().all(|end| end.kind == Kind::FromRight);
    if page.is_from_right || is_told_from_right {
        turn(&mut places);
    } else {
        // Words from right to left within a line from left to right.
        let mut from = 0;
        while let Some(first) = next(&places, from, Kind::FromRight) {
            let end = next(&places, first, Kind::FromLeft).unwrap_or(places.len());
            let last = places[first..end]
                .iter()
                .rposition(|place| place.kind == Kind::FromRight);
            let last = first + last.unwrap_or(0);
            turn(&mut places[first..=last]);
            from = end;
        }
    }
    let mut read = Vec::with_capacity(letters.len());
    let mut begins_a_word = false;
    for place in places {
        for &number in &place.letters {
            read.push(ReadLetter {
                number,
                begins_a_word,
                is_mirrored: place.is_mirrored,
            });
            begins_a_word = false;
        }
        begins_a_word = place.kind == Kind::Gap && !read.is_empty();
    }
    read
}

/// Whether most of these letters are read from the right.
pub(super) fn is_mostly_from_right<'a>(letters: impl Iterator<Item = &'a Letter>) -> bool {
    let all = letters.filter_map(|letter| {
        let letter = letter.text.chars().next()?;
        letter.is_alphabetic().then(|| is_read_from_right(letter))
    });
    let (from_right, all) = all.fold((0, 0), |(from_right, all), it| {
        (from_right + usize::from(it), all + 1)
    });
    2 * from_right > all
}

fn from_left(letters: &[usize], page: &PageContent) -> Vec<ReadLetter> {
    let mut before: Option<&Letter> = None;
    let read = letters.iter().map(|&number| {
        let letter = &page.letters[number];
        let begins_a_word = before.is_some_and(|before| is_word_gap(before, letter));
        before = Some(letter);
        ReadLetter {
            number,
            begins_a_word,
            is_mirrored: false,
        }
    });
    read.collect()
}

fn next(places: &[Place], from: usize, kind: Kind) -> Option<usize> {
    let found = places[from..].iter().position(|place| place.kind == kind);
    found.map(|at| from + at)
}

/// Each letter with the signs that stand over or under it, and the gaps between the words.
fn places(letters: &[usize], page: &PageContent) -> Vec<Place> {
    let (signs, bases): (Vec<usize>, Vec<usize>) = letters
        .iter()
        .partition(|&&at| is_only_signs(&page.letters[at].text));
    let mut holders: Vec<Vec<usize>> = bases.iter().map(|&at| vec![at]).collect();
    for sign in signs {
        let x = page.letters[sign].middle();
        let distance = |holder: &[usize]| {
            let base = &page.letters[holder[0]];
            let away = (base.left - x).max(x - base.right);
            if away < 0.05 * base.size { 0.0 } else { away }
        };
        // Between two it belongs to the one on its right, which is read first.
        let nearest = holders
            .iter_mut()
            .rev()
            .min_by(|a, b| distance(a).total_cmp(&distance(b)));
        match nearest {
            Some(holder) => holder.push(sign),
            None => holders.push(vec![sign]),
        }
    }
    let is_arabic = letters.iter().any(|&at| {
        let mut letters = page.letters[at].text.chars();
        letters.any(|one| {
            matches!(one, '\u{600}'..='\u{8ff}' | '\u{fb50}'..='\u{feff}') && one.is_alphabetic()
        })
    });
    let mut places: Vec<Place> = Vec::with_capacity(holders.len());
    for holder in holders {
        let letter = &page.letters[holder[0]];
        let before = places.last().map(|before| &page.letters[before.letters[0]]);
        if before.is_some_and(|before| is_word_gap(before, letter)) {
            places.push(Place {
                letters: Vec::new(),
                kind: Kind::Gap,
                is_mirrored: false,
            });
        }
        places.push(Place {
            kind: kind_of(&letter.text, is_arabic),
            letters: holder,
            is_mirrored: false,
        });
    }
    places
}

/// Whether these are only signs that stand over or under a letter, such as vowels in Arabic and Hebrew.
pub(super) fn is_only_signs(text: &str) -> bool {
    let is_sign = |letter: char| letter.general_category_group() == GeneralCategoryGroup::Mark;
    !text.is_empty() && text.chars().all(is_sign)
}

fn kind_of(text: &str, is_arabic: bool) -> Kind {
    let Some(letter) = text.chars().next() else {
        return Kind::Other;
    };
    match letter {
        '0'..='9' | '\u{660}'..='\u{669}' | '\u{6f0}'..='\u{6f9}' => Kind::Digit,
        '.' | ',' | ':' | '/' | '\u{66b}' | '\u{66c}' => Kind::Joint,
        '-' | '+' if !is_arabic => Kind::Dash,
        '%' | '°' | '$' | '€' | '£' | '¥' | '₪' | '#' | '‰' | '±' if !is_arabic => {
            Kind::Unit
        }
        _ if !letter.is_alphabetic() => Kind::Other,
        _ if is_read_from_right(letter) => Kind::FromRight,
        _ => Kind::FromLeft,
    }
}

/// Turns what stands from left to right into the order in which it is read from the right. What is read from the
/// left within it keeps its order.
fn turn(places: &mut [Place]) {
    let mut parts: Vec<Vec<Place>> = Vec::new();
    let mut from = 0;
    while from < places.len() {
        let end = end_of_what_is_read_from_left(places, from);
        if end > from {
            parts.push(places[from..end].to_vec());
            from = end;
        } else {
            parts.push(vec![Place {
                is_mirrored: true,
                ..places[from].clone()
            }]);
            from += 1;
        }
    }
    let turned = parts.into_iter().rev().flatten();
    for (place, turned) in places.iter_mut().zip(turned) {
        *place = turned;
    }
}

/// Where the number, or the words from left to right, that begin here end. Nothing begins where that is here.
fn end_of_what_is_read_from_left(places: &[Place], from: usize) -> usize {
    let kind = |at: usize| places.get(at).map(|place| place.kind);
    let after_units = |from: usize| {
        let mut units = from..places.len();
        units
            .find(|&at| kind(at) != Some(Kind::Unit))
            .unwrap_or(places.len())
    };
    let first = after_units(from);
    let mut has_words = match kind(first) {
        Some(Kind::Digit) => false,
        Some(Kind::FromLeft) => true,
        _ => return from,
    };
    let mut end = first + 1;
    loop {
        let is_told = |at: &usize| {
            matches!(
                kind(*at),
                Some(Kind::Digit | Kind::FromLeft | Kind::FromRight)
            )
        };
        let Some(next) = (end..places.len()).find(is_told) else {
            break;
        };
        let is_joined =
            next == end || (next == end + 1 && matches!(kind(end), Some(Kind::Joint | Kind::Dash)));
        match kind(next) {
            Some(Kind::FromLeft) => has_words = true,
            // A number goes on with the words from left to right that it is read after.
            Some(Kind::Digit) if has_words || is_joined => {}
            _ => break,
        }
        end = next + 1;
    }
    after_units(end)
}

/// The bracket that is written where this one is drawn, in what is read from the right.
pub(super) fn mirrored(text: &str) -> String {
    let other = |letter: char| match letter {
        '(' => ')',
        ')' => '(',
        '[' => ']',
        ']' => '[',
        '{' => '}',
        '}' => '{',
        '<' => '>',
        '>' => '<',
        '«' => '»',
        '»' => '«',
        '‹' => '›',
        '›' => '‹',
        _ => letter,
    };
    text.chars().map(other).collect()
}

/// Gives the letters of a page as they are written, for the shapes that Arabic letters have within a word.
pub(super) fn take_shapes_for_letters(letters: &mut [Letter]) {
    let mut from_shapes = Vec::new();
    for (at, letter) in letters.iter_mut().enumerate() {
        if let Some(text) = without_shapes(&letter.text) {
            letter.text = text;
            from_shapes.push(at);
        }
    }
    // Two letters of Persian and Urdu look like two of Arabic within a word, and many fonts have one shape for both.
    // Which is meant is told by the letters that Arabic does not have.
    let are_there = |those: &str| {
        let mut all = letters.iter().flat_map(|letter| letter.text.chars());
        all.any(|letter| those.contains(letter))
    };
    let is_urdu = are_there("\u{679}\u{688}\u{691}\u{6ba}\u{6d2}");
    // Uyghur and Kurdish have the letter that looks like the Arabic "h" too.
    let has_another_h =
        is_urdu || are_there("\u{695}\u{6b5}\u{6c6}\u{6c7}\u{6c8}\u{6cb}\u{6ce}\u{6d0}");
    let is_persian = are_there("\u{67e}\u{686}\u{698}\u{6af}\u{6a9}");
    if !has_another_h {
        for letter in letters.iter_mut() {
            if letter.text.contains('\u{6be}') {
                letter.text = letter.text.replace('\u{6be}', "\u{647}");
            }
        }
    }
    for at in from_shapes {
        let text = &mut letters[at].text;
        if !has_another_h && !is_persian {
            *text = text.replace('\u{6cc}', "\u{64a}");
        }
    }
}

/// The letters themselves for the shapes that Arabic letters have within a word, and for joined ones.
fn without_shapes(text: &str) -> Option<String> {
    let is_shape =
        |letter: char| matches!(letter, '\u{fb1d}'..='\u{fdff}' | '\u{fe70}'..='\u{fefc}');
    text.chars().any(is_shape).then(|| {
        let letters: String = text.nfkc().collect();
        // The shape of a sign by itself is one over a space.
        letters.trim().to_owned()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A page with these letters from left to right, each as wide as the others; a space is only a gap.
    fn page(shown: &str) -> (Vec<usize>, PageContent) {
        let mut page = PageContent::default();
        let mut left = 0.0;
        for letter in shown.chars() {
            let is_sign = is_only_signs(&letter.to_string());
            let width = if is_sign { 0.0 } else { 5.0 };
            // A sign stands over the middle of the letter that comes after it from the left.
            let at = if is_sign { left + 2.5 } else { left };
            if letter != ' ' {
                page.letters.push(Letter {
                    text: letter.to_string(),
                    left: at,
                    right: at + width,
                    size: 10.0,
                    ..Letter::default()
                });
            }
            left += width;
        }
        page.is_from_right = is_mostly_from_right(page.letters.iter());
        ((0..page.letters.len()).collect(), page)
    }

    #[track_caller]
    fn is_read_as(shown: &str, expected: &str) {
        let (letters, page) = page(shown);
        let mut text = String::new();
        for read in as_read(&letters, &page) {
            if read.begins_a_word {
                text.push(' ');
            }
            let letter = &page.letters[read.number].text;
            text += &if read.is_mirrored {
                mirrored(letter)
            } else {
                letter.clone()
            };
        }
        assert_eq!(text, expected);
    }

    #[test]
    fn a_line_from_left_to_right_stays_as_it_is() {
        is_read_as("Tea (hot) 5%", "Tea (hot) 5%");
    }

    #[test]
    fn hebrew_is_read_from_the_right_and_its_numbers_from_the_left() {
        is_read_as(".(סויזלצ 95° דע 80°) םח", "חם (80° עד 95° צלזיוס).");
        is_read_as("1990-1995 םינשב", "בשנים 1990-1995");
        is_read_as("3.5% לש", "של 3.5%");
        is_read_as("12 ,10 םידומע", "עמודים 10, 12");
    }

    #[test]
    fn words_from_left_to_right_within_hebrew_keep_their_order() {
        is_read_as("לש Windows 11 Pro תנקתה", "התקנת Windows 11 Pro של");
    }

    #[test]
    fn hebrew_words_within_a_line_from_left_to_right_are_turned() {
        is_read_as(
            "The word םולש בוט means peace",
            "The word טוב שלום means peace",
        );
    }

    #[test]
    fn arabic_numbers_with_a_dash_are_read_one_after_the_other() {
        is_read_as("1995-1990 يف", "في 1990-1995");
    }

    #[test]
    fn signs_over_letters_stay_with_their_letter() {
        // Both signs stand before their letter from the left, as they are drawn.
        is_read_as("ה\u{5b6}\u{5bc}ת", "ת\u{5b6}\u{5bc}ה");
    }

    #[test]
    fn a_letter_that_looks_the_same_in_persian_is_told_by_the_other_letters_of_the_page() {
        let taken = |shown: &str| {
            let (_, mut page) = page(shown);
            take_shapes_for_letters(&mut page.letters);
            let letters = page.letters.iter().map(|letter| letter.text.as_str());
            letters.collect::<String>()
        };
        assert_eq!(taken("\u{fbff}\u{fbab}"), "\u{64a}\u{647}");
        assert_eq!(taken("\u{fbff}\u{fbab}\u{67e}"), "\u{6cc}\u{647}\u{67e}");
        assert_eq!(taken("\u{fbff}\u{fbab}\u{679}"), "\u{6cc}\u{6be}\u{679}");
    }

    #[test]
    fn shapes_of_arabic_letters_become_the_letters() {
        assert_eq!(without_shapes("\u{fef2}").as_deref(), Some("ي"));
        assert_eq!(without_shapes("\u{fefb}").as_deref(), Some("لا"));
        assert_eq!(without_shapes("\u{fe7c}").as_deref(), Some("\u{651}"));
        assert_eq!(without_shapes("a"), None);
    }
}
