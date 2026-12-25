//! Several texts in one prompt, each between tags with its number, and the same in the answer.

use crate::Ended;

/// The texts as they stand in a prompt, numbered from 1.
pub(crate) fn numbered(texts: &[&str]) -> String {
    texts
        .iter()
        .enumerate()
        .map(|(index, text)| {
            format!(
                "<paragraph number=\"{}\">\n{text}\n</paragraph>\n",
                index + 1
            )
        })
        .collect()
}

/// The texts of an answer, in order. A model that joins two paragraphs or divides one gives the wrong number to
/// those that follow, and no check could tell for sure. So the numbers have to run from 1 to `count` without a
/// fault, or none of the answer is used. Only an answer that was cut off may end earlier.
pub(crate) fn read(answer: &str, count: usize, ended: Ended) -> Vec<Option<&str>> {
    let mut texts = Vec::new();
    let mut starts = starts(answer).peekable();
    while let Some(start) = starts.next() {
        if start.number != texts.len() + 1 {
            return vec![None; count];
        }
        let end = starts.peek().map_or(answer.len(), |next| next.at);
        let text = &answer[start.text_at..end];
        match text.rfind("</paragraph") {
            Some(end) => texts.push(Some(text[..end].trim())),
            // The last one of an answer that was cut off is not whole.
            None if ended != Ended::Finished && starts.peek().is_none() => break,
            None => texts.push(Some(text.trim())),
        }
    }
    if texts.len() > count || (texts.len() < count && ended == Ended::Finished) {
        return vec![None; count];
    }
    texts.resize(count, None);
    texts
}

struct Start {
    /// Where the tag begins, and where the text after it does.
    at: usize,
    text_at: usize,
    number: usize,
}

/// The tags that begin a paragraph, also with the number in other quotation marks or in none.
fn starts(answer: &str) -> impl Iterator<Item = Start> {
    const BEGINNING: &str = "<paragraph number=";
    answer.match_indices(BEGINNING).filter_map(|(at, _)| {
        let rest = &answer[at + BEGINNING.len()..];
        let (number, after) = rest.split_once('>')?;
        let number = number.trim_matches(|c: char| c == '"' || c == '\'' || c == ' ');
        Some(Start {
            at,
            text_at: answer.len() - after.len(),
            number: number.parse().ok()?,
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_written_is_read_back() {
        let texts = ["One <1>two</1>.", "Three\nfour", "</paragraph> is a tag"];

        let written = numbered(&texts);

        assert_eq!(read(&written, 3, Ended::Finished), texts.map(Some));
    }

    #[test]
    fn what_a_model_adds_around_the_paragraphs_is_left_out() {
        let answer = "Here you are:\n<paragraph number='1'>A</paragraph>\n\n<paragraph number=2> B";

        assert_eq!(read(answer, 2, Ended::Finished), [Some("A"), Some("B")]);
    }

    #[test]
    fn nothing_is_used_of_an_answer_with_wrong_numbers() {
        let answer = |numbers: &[usize]| -> String {
            numbers
                .iter()
                .map(|number| format!("<paragraph number=\"{number}\">x</paragraph>"))
                .collect()
        };
        for wrong in [
            &[][..],
            &[1, 2],
            &[1, 3],
            &[1, 2, 2],
            &[2, 1, 3],
            &[1, 2, 3, 4],
            &[0, 1, 2],
        ] {
            assert_eq!(
                read(&answer(wrong), 3, Ended::Finished),
                [None; 3],
                "{wrong:?}"
            );
        }
        assert_eq!(read("", 1, Ended::Finished), [None]);
    }

    #[test]
    fn of_an_answer_that_was_cut_off_the_whole_paragraphs_are_used() {
        let answer = "<paragraph number=\"1\">A</paragraph><paragraph number=\"2\">B and th";

        assert_eq!(read(answer, 3, Ended::AtLimit), [Some("A"), None, None]);
    }
}
