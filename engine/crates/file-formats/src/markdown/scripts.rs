//! What takes the place of the end of a line when two lines are joined.

use super::characters::is_sign;

/// A space, or nothing between two letters or marks of a script that is written without spaces. Before a
/// `www.` address it is a space whatever stands there, as GitHub makes a link of one only after a space.
pub(super) fn between_lines(before: Option<char>, after: &str) -> &'static str {
    if after
        .get(..4)
        .is_some_and(|start| start.eq_ignore_ascii_case("www."))
    {
        return " ";
    }
    let after = after.chars().next();
    let unspaced = |c: Option<char>| c.is_some_and(is_written_without_spaces);
    let punctuation = |c: Option<char>| c.is_some_and(is_wide_punctuation);
    if punctuation(before) || punctuation(after) || unspaced(before) && unspaced(after) {
        ""
    } else {
        " "
    }
}

/// Thai, Lao, Tibetan, Myanmar, Khmer, Chinese and Japanese. Korean uses spaces. This list is our own,
/// as Unicode has no property that says how words are set apart; what is missing from it costs a space.
fn is_written_without_spaces(c: char) -> bool {
    matches!(c,
        '\u{0e00}'..='\u{0fff}'
            | '\u{1000}'..='\u{109f}'
            | '\u{1780}'..='\u{17ff}'
            | '\u{2e80}'..='\u{312f}'
            | '\u{31a0}'..='\u{4dbf}'
            | '\u{4e00}'..='\u{9fff}'
            | '\u{f900}'..='\u{faff}'
            | '\u{ff00}'..='\u{ff9f}'
            | '\u{20000}'..='\u{3ffff}')
}

/// The full-width punctuation of Chinese and Japanese, which carries its own space: the signs among
/// Unicode's blocks of CJK symbols and of full-width forms.
pub(super) fn is_wide_punctuation(c: char) -> bool {
    is_sign(c) && matches!(c, '\u{3000}'..='\u{303f}' | '\u{ff00}'..='\u{ff65}')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_scripts_written_without_spaces_are_joined_without_one() {
        let without = [
            ('水', '位'),
            ('。', '他'),
            ('の', 'カ'),
            ('ท', 'ี'),
            ('，', 'a'),
        ];
        let with = [
            ('a', 'b'),
            ('水', 'a'),
            ('a', '水'),
            ('한', '글'),
            ('.', '水'),
        ];

        for (before, after) in without {
            assert_eq!(
                between_lines(Some(before), &after.to_string()),
                "",
                "{before}{after}"
            );
        }
        for (before, after) in with {
            assert_eq!(
                between_lines(Some(before), &after.to_string()),
                " ",
                "{before}{after}"
            );
        }
        assert_eq!(between_lines(None, "水"), " ");
        assert_eq!(between_lines(Some('。'), "WWW.a.example"), " ");
    }
}
