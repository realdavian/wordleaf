//! Where sentences end.

use unicode_segmentation::UnicodeSegmentation;

/// Ends with a full stop that ends no sentence, as Unicode's rules cannot know.
const SHORT_FORMS: &str = " mr mrs ms dr prof st fig figs no nos vs al e.g i.e cf approx inc ltd jan feb mar apr \
                           jun jul aug sep sept oct nov dec eq vol pp nr abs abb bzw ca vgl d.h z.b ";

/// The positions at which sentences end, in bytes and with the spaces after them; the last one is the end of the
/// text. A line that breaks does not end a sentence.
pub(crate) fn sentence_ends(text: &str) -> Vec<usize> {
    let one_line = text.replace(['\n', '\r'], " ");
    let mut ends = Vec::new();
    let mut at = 0;
    for sentence in one_line.split_sentence_bounds() {
        at += sentence.len();
        if at == text.len() || !ends_with_a_short_form(&one_line[..at]) {
            ends.push(at);
        }
    }
    ends
}

fn ends_with_a_short_form(text: &str) -> bool {
    let Some(before) = text.trim_end().strip_suffix('.') else {
        return false;
    };
    let word = before
        .rsplit(|c: char| c.is_whitespace() || "([{\"“„".contains(c))
        .next()
        .unwrap_or("");
    // "J. Smith"
    let is_initial = word.chars().count() == 1 && word.starts_with(char::is_alphabetic);
    is_initial || SHORT_FORMS.contains(&format!(" {} ", word.to_lowercase()))
}

/// How many sentences have a letter or a digit.
pub(crate) fn sentences(text: &str) -> usize {
    let mut start = 0;
    let mut count = 0;
    for end in sentence_ends(text) {
        count += usize::from(text[start..end].contains(char::is_alphanumeric));
        start = end;
    }
    count
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_is_divided_into_its_sentences() {
        for (text, count) in [
            ("It is saved. It goes on! Does it?", 3),
            ("任务已保存。它继续。真的吗？", 3),
            ("Dr. J. Smith came on Jan. 5, e.g. with No. 7.", 1),
            ("It breaks\nin the middle. It goes\non.", 2),
            ("Version 3.5 is out.", 1),
            ("Das ist z.B. so. Fertig.", 2),
            ("...", 0),
            ("", 0),
        ] {
            assert_eq!(sentences(text), count, "{text}");
        }
        assert_eq!(sentence_ends("One. Two."), [5, 9]);
    }
}
