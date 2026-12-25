//! What a file says that a piece of its text reads as, beside the letters it draws. Some programs draw one
//! letter too few and say the whole word only there.

use lopdf::Object;
use lopdf::content::Operation;

use super::page_content::Letter;

/// Adds the last letter of each piece of text that lacks it.
pub(super) fn complete_letters(letters: &mut [Letter], instructions: &[Operation]) {
    let mut open: Vec<Option<(usize, String)>> = Vec::new();
    let mut pieces: Vec<(usize, usize, String)> = Vec::new();
    for (number, instruction) in instructions.iter().enumerate() {
        match instruction.operator.as_str() {
            "BMC" => open.push(None),
            "BDC" => open.push(actual_text(instruction).map(|text| (number, text))),
            "EMC" => {
                if let Some(Some((from, text))) = open.pop() {
                    pieces.push((from, number, text));
                }
            }
            _ => {}
        }
    }
    let mut from = 0;
    for (first, last, text) in pieces {
        // Both are in the order of the instructions; a piece within another comes before it.
        from += letters[from..]
            .iter()
            .take_while(|letter| letter.instruction < first)
            .count();
        let count = letters[from..]
            .iter()
            .take_while(|letter| letter.instruction < last)
            .count();
        let shown: Vec<char> = seen(
            letters[from..from + count]
                .iter()
                .map(|letter| letter.text.as_str()),
        );
        let said: Vec<char> = seen([text.as_str()].into_iter());
        let [begin @ .., missing] = said.as_slice() else {
            continue;
        };
        // What is drawn ends as the text does without its last letter.
        let end = begin.len().saturating_sub(3);
        if shown.is_empty()
            || !shown.ends_with(&begin[end..])
            || shown.len() + 3 < said.len()
            || shown.len() >= said.len()
        {
            continue;
        }
        let last = from + count - 1;
        let (right, baseline, size) = (
            letters[last].right,
            letters[last].baseline,
            letters[last].size,
        );
        // Some draw it apart from the others.
        let is_drawn = letters.iter().enumerate().any(|(number, letter)| {
            number != last
                && (letter.left - right).abs() < 0.4 * size
                && (letter.baseline - baseline).abs() < 0.1 * size
                && !letter.text.trim().is_empty()
        });
        if !is_drawn {
            let width = if ".,:;'’”\"!il".contains(*missing) {
                0.28
            } else {
                0.55
            };
            letters[last].text.push(*missing);
            letters[last].right += width * size;
        }
    }
}

fn seen<'a>(texts: impl Iterator<Item = &'a str>) -> Vec<char> {
    texts
        .flat_map(str::chars)
        .filter(|one| !one.is_whitespace())
        .collect()
}

fn actual_text(instruction: &Operation) -> Option<String> {
    let properties = instruction.operands.get(1)?.as_dict().ok()?;
    let Object::String(bytes, _) = properties.get(b"ActualText").ok()? else {
        return None;
    };
    if let Some(rest) = bytes.strip_prefix(&[0xfe, 0xff]) {
        let units: Vec<u16> = rest
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u16::from_be_bytes(*pair))
            .collect();
        return Some(String::from_utf16_lossy(&units));
    }
    // The same programs keep only the lower half of the code of a quotation mark or a dash.
    let letter = |byte: &u8| match byte {
        0x13 => '–',
        0x14 => '—',
        0x18 => '‘',
        0x19 => '’',
        0x1c => '“',
        0x1d => '”',
        other => char::from(*other),
    };
    Some(bytes.iter().map(letter).collect())
}

#[cfg(test)]
mod tests {
    use hayro_interpret::kurbo::Affine;
    use lopdf::{Dictionary, StringFormat};

    use super::*;

    fn letters(text: &str, instruction: usize) -> Vec<Letter> {
        let letter = |one: char| Letter {
            text: one.to_string(),
            instruction,
            left: 0.0,
            right: 50.0,
            advance: 500.0,
            baseline: 10.0,
            top: 3.0,
            bottom: 12.0,
            size: 10.0,
            font: 0,
            colour: [0; 3],
            is_upright: true,
            is_hidden: false,
            is_recognised: false,
            transform: Affine::IDENTITY,
            code: 0,
            code_length: 1,
        };
        text.chars().map(letter).collect()
    }

    fn piece(says: &[u8]) -> Vec<Operation> {
        let mut properties = Dictionary::new();
        properties.set(
            "ActualText",
            Object::String(says.to_vec(), StringFormat::Literal),
        );
        vec![
            Operation::new(
                "BDC",
                vec![
                    Object::Name(b"Span".to_vec()),
                    Object::Dictionary(properties),
                ],
            ),
            Operation::new("TJ", Vec::new()),
            Operation::new("EMC", Vec::new()),
        ]
    }

    fn completed(shown: &str, says: &[u8]) -> String {
        let mut letters = letters(shown, 1);
        complete_letters(&mut letters, &piece(says));
        letters.iter().map(|letter| letter.text.as_str()).collect()
    }

    #[test]
    fn a_letter_that_is_not_drawn_is_added() {
        assert_eq!(completed("Case Studie", b"Case Studies"), "Case Studies");
        // Where a line ends, some say a sign that nobody sees.
        assert_eq!(
            completed("US anditsalliesinAfric", b"US and (its allies in Africa"),
            "US anditsalliesinAfrica"
        );
        assert_eq!(completed("“Bell", b"\x1cBell\x1d"), "“Bell”");
        assert_eq!(completed("Hall", b"\xfe\xff\0H\0a\0l\0l\0\xe5"), "Hallå");
    }

    #[test]
    fn a_text_that_is_whole_or_quite_different_stays_as_it_is() {
        assert_eq!(completed("Case", b"Case"), "Case");
        assert_eq!(completed("fi", b"figure"), "fi");
        assert_eq!(completed("", b"x"), "");
    }
}
