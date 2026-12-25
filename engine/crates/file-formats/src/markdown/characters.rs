//! What a character is, as Markdown needs to know it. By Unicode's data: never by a list of our own.

use unicode_properties::{GeneralCategory, GeneralCategoryGroup, UnicodeGeneralCategory};

/// Punctuation and symbols.
pub(super) fn is_sign(c: char) -> bool {
    matches!(
        c.general_category_group(),
        GeneralCategoryGroup::Punctuation | GeneralCategoryGroup::Symbol
    )
}

/// Neither space nor sign: a letter, a digit, a mark on one, or whatever else stands inside a word.
pub(super) fn is_in_a_word(c: char) -> bool {
    !c.is_whitespace() && !is_sign(c)
}

/// A sign written on or beside a letter: an accent, a vowel sign, a virama.
pub(super) fn is_mark(c: char) -> bool {
    c.general_category_group() == GeneralCategoryGroup::Mark
}

pub(super) fn is_letter(c: char) -> bool {
    c.general_category_group() == GeneralCategoryGroup::Letter
}

/// Whether GitHub keeps this in the address of a heading, beside the spaces and `-` that it keeps too.
pub(super) fn stays_in_an_address(c: char) -> bool {
    matches!(
        c.general_category_group(),
        GeneralCategoryGroup::Letter | GeneralCategoryGroup::Mark | GeneralCategoryGroup::Number
    ) || c.general_category() == GeneralCategory::ConnectorPunctuation
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_signs_that_scripts_write_on_letters_belong_to_words() {
        // A virama, a vowel sign, a tone mark, a point and a joiner.
        for c in [
            '\u{bcd}', '\u{c4d}', '\u{103a}', '\u{e49}', '\u{5b7}', '\u{200d}',
        ] {
            assert!(is_in_a_word(c), "{c:?}");
        }
        for c in ['.', '。', '+', '€', '👨', '\u{1f3fd}'] {
            assert!(is_sign(c), "{c:?}");
        }
        assert!(!is_sign(' ') && !is_in_a_word('\u{3000}'));
    }

    #[test]
    fn an_address_keeps_letters_marks_numbers_and_what_joins_words() {
        for c in ['a', '水', '\u{bcd}', '7', 'Ⅻ', '_'] {
            assert!(stays_in_an_address(c), "{c:?}");
        }
        for c in ['.', '(', '👨', '\u{200d}'] {
            assert!(!stays_in_an_address(c), "{c:?}");
        }
    }
}
