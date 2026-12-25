//! Takes letters and lines out of a page. What stays is drawn exactly where it was.

use std::collections::{BTreeMap, HashMap, HashSet};

use hayro_interpret::kurbo::Rect;
use lopdf::content::Operation;
use lopdf::{Object, StringFormat};

use super::instructions::{paints_a_path, pieces_of_the_path, shows_text};
use super::page_content::{Letter, PageContent};

/// The numbers of what is taken out of a page.
#[derive(Debug, Default)]
pub(super) struct Taken {
    pub letters: HashSet<usize>,
    pub drawings: HashSet<usize>,
    /// Lines of words in the picture that the page is.
    pub covered: Vec<Rect>,
}

impl Taken {
    pub fn is_empty(&self) -> bool {
        self.letters.is_empty() && self.covered.is_empty()
    }
}

/// What decides how far apart letters are drawn.
#[derive(Debug, Clone, Copy, Default)]
struct Spacing {
    size: f64,
    between_letters: f64,
    between_words: f64,
}

/// The instructions of a page without what is taken.
pub(super) fn without(
    instructions: Vec<Operation>,
    page: &PageContent,
    taken: &Taken,
) -> Vec<Operation> {
    let mut letters: BTreeMap<usize, Vec<(&Letter, bool)>> = BTreeMap::new();
    for (number, letter) in page.letters.iter().enumerate() {
        let is_taken = taken.letters.contains(&number);
        letters
            .entry(letter.instruction)
            .or_default()
            .push((letter, is_taken));
    }
    let mut drawings: HashMap<usize, HashSet<usize>> = HashMap::new();
    for drawing in taken
        .drawings
        .iter()
        .filter_map(|&at| page.drawings.get(at))
    {
        let pieces = drawings.entry(drawing.instruction).or_default();
        pieces.extend(drawing.piece);
    }
    let ends = ends_of_marks(&instructions);
    let mut left = Vec::with_capacity(instructions.len());
    let mut spacing = Spacing::default();
    let mut saved = Vec::new();
    for (number, instruction) in instructions.into_iter().enumerate() {
        let name = instruction.operator.clone();
        let operand = |at: usize| instruction.operands.get(at).and_then(number_of);
        match name.as_str() {
            "q" => saved.push(spacing),
            "Q" => spacing = saved.pop().unwrap_or(spacing),
            "Tf" => spacing.size = operand(1).unwrap_or(0.0),
            "Tc" => spacing.between_letters = operand(0).unwrap_or(0.0),
            "Tw" => spacing.between_words = operand(0).unwrap_or(0.0),
            "\"" => {
                spacing.between_words = operand(0).unwrap_or(0.0);
                spacing.between_letters = operand(1).unwrap_or(0.0);
            }
            _ => {}
        }
        if let Some(pieces) = drawings.get(&number).filter(|_| paints_a_path(&name)) {
            if pieces.is_empty() {
                // It may still say where later things are cut off.
                left.push(Operation::new("n", Vec::new()));
            } else {
                take_pieces(&mut left, pieces);
                left.push(instruction);
            }
            continue;
        }
        if name == "BDC" && says_what_is_taken(number, &letters, &ends) {
            left.push(without_actual_text(instruction));
            continue;
        }
        let shown = letters
            .get(&number)
            .filter(|letters| letters.iter().any(|(_, is_taken)| *is_taken));
        let (true, Some(shown)) = (shows_text(&name), shown) else {
            left.push(instruction);
            continue;
        };
        if name == "\"" {
            left.push(Operation::new("Tw", vec![real(spacing.between_words)]));
            left.push(Operation::new("Tc", vec![real(spacing.between_letters)]));
        }
        if name == "'" || name == "\"" {
            left.push(Operation::new("T*", Vec::new()));
        }
        let pieces = with_gaps(pieces_of(&instruction), shown, spacing);
        left.push(Operation::new("TJ", vec![Object::Array(pieces)]));
    }
    left
}

/// Takes some parts out of the path at the end of these instructions.
fn take_pieces(instructions: &mut Vec<Operation>, taken: &HashSet<usize>) {
    let all: Vec<usize> = pieces_of_the_path(instructions, instructions.len()).collect();
    let Some(&first) = all.first() else {
        return;
    };
    let path = instructions.split_off(first);
    let mut piece = 0;
    for (at, instruction) in path.into_iter().enumerate() {
        if all.get(piece + 1) == Some(&(first + at)) {
            piece += 1;
        }
        // What cuts later things off is no part of the shape.
        if !taken.contains(&piece) || instruction.operator.starts_with('W') {
            instructions.push(instruction);
        }
    }
}

/// For each instruction that begins a marked part, where that part ends.
fn ends_of_marks(instructions: &[Operation]) -> BTreeMap<usize, usize> {
    let mut open = Vec::new();
    let mut ends = BTreeMap::new();
    for (number, instruction) in instructions.iter().enumerate() {
        match instruction.operator.as_str() {
            "BMC" | "BDC" => open.push(number),
            "EMC" => {
                if let Some(begin) = open.pop() {
                    ends.insert(begin, number);
                }
            }
            _ => {}
        }
    }
    ends
}

fn says_what_is_taken(
    begin: usize,
    letters: &BTreeMap<usize, Vec<(&Letter, bool)>>,
    ends: &BTreeMap<usize, usize>,
) -> bool {
    let end = ends.get(&begin).copied().unwrap_or(begin);
    letters
        .range(begin..=end)
        .any(|(_, letters)| letters.iter().any(|(_, is_taken)| *is_taken))
}

/// A part that says how it reads would still be read out and copied as the original.
fn without_actual_text(mut instruction: Operation) -> Operation {
    if let Some(Object::Dictionary(properties)) = instruction.operands.get_mut(1) {
        properties.remove(b"ActualText");
    }
    instruction
}

fn number_of(object: &Object) -> Option<f64> {
    object.as_float().ok().map(f64::from)
}

fn real(value: f64) -> Object {
    Object::Real(value)
}

/// The strings and the numbers between them that an instruction shows.
fn pieces_of(instruction: &Operation) -> &[Object] {
    match instruction.operands.last() {
        Some(Object::Array(pieces)) => pieces,
        Some(piece) => std::slice::from_ref(piece),
        None => &[],
    }
}

/// Tells each letter how many bytes show it.
pub(super) fn find_code_lengths(letters: &mut [Letter], instructions: &[Operation]) {
    for shown in letters.chunk_by_mut(|a, b| a.instruction == b.instruction) {
        let Some(instruction) = shown
            .first()
            .and_then(|first| instructions.get(first.instruction))
        else {
            continue;
        };
        let numbers: Vec<u32> = shown.iter().map(|letter| letter.code).collect();
        let codes = codes(pieces_of(instruction), &numbers);
        for (letter, code) in shown.iter_mut().zip(codes.iter().flatten()) {
            letter.code_length = code.len();
        }
    }
}

/// Cuts strings into the codes of their letters: for each piece, the bytes of each code.
pub(super) fn codes<'a>(pieces: &'a [Object], letters: &[u32]) -> Vec<Vec<&'a [u8]>> {
    let strings: Vec<&[u8]> = pieces
        .iter()
        .map(|piece| match piece {
            Object::String(bytes, _) => bytes.as_slice(),
            _ => &[],
        })
        .collect();
    let all: usize = strings.iter().map(|bytes| bytes.len()).sum();
    // Nearly every font has codes of one length.
    let length = if letters.is_empty() {
        0
    } else {
        all / letters.len()
    };
    if (1..=4).contains(&length) && all == length * letters.len() {
        return strings
            .iter()
            .map(|bytes| bytes.chunks(length).collect())
            .collect();
    }
    let mut next = letters.iter();
    strings
        .into_iter()
        .map(|mut bytes| {
            let mut codes = Vec::new();
            while !bytes.is_empty() {
                let wanted = next.next().copied();
                let value = |length: usize| {
                    let code = bytes.get(..length)?;
                    Some(
                        code.iter()
                            .fold(0_u32, |value, byte| (value << 8) | u32::from(*byte)),
                    )
                };
                let length = (1..=4)
                    .find(|&length| wanted.is_some() && value(length) == wanted)
                    .unwrap_or(1);
                let (code, rest) = bytes.split_at(length);
                codes.push(code);
                bytes = rest;
            }
            codes
        })
        .collect()
}

/// The same pieces with a gap as wide as each letter that is taken.
fn with_gaps(pieces: &[Object], shown: &[(&Letter, bool)], spacing: Spacing) -> Vec<Object> {
    let numbers: Vec<u32> = shown.iter().map(|(letter, _)| letter.code).collect();
    let codes = codes(pieces, &numbers);
    let mut left: Vec<Object> = Vec::new();
    let mut gap = 0.0;
    let mut at = 0;
    for (piece, codes) in pieces.iter().zip(codes) {
        if let Some(number) = number_of(piece) {
            gap += number;
            continue;
        }
        for code in codes {
            let letter = shown.get(at);
            at += 1;
            if let Some((letter, true)) = letter {
                let is_space = code == b" ";
                let more =
                    spacing.between_letters + if is_space { spacing.between_words } else { 0.0 };
                let more = if spacing.size == 0.0 {
                    0.0
                } else {
                    1000.0 * more / spacing.size
                };
                gap -= letter.advance + more;
                continue;
            }
            if gap != 0.0 {
                left.push(real(gap));
                gap = 0.0;
                left.push(Object::String(code.to_vec(), StringFormat::Hexadecimal));
                continue;
            }
            match left.last_mut() {
                Some(Object::String(bytes, _)) => bytes.extend_from_slice(code),
                _ => left.push(Object::String(code.to_vec(), StringFormat::Hexadecimal)),
            }
        }
    }
    if gap != 0.0 {
        left.push(real(gap));
    }
    left
}

#[cfg(test)]
mod tests {
    use hayro_interpret::kurbo::Affine;

    use super::*;

    fn letter(code: u32, instruction: usize) -> Letter {
        Letter {
            text: String::from_utf8(vec![u8::try_from(code).unwrap()]).unwrap(),
            instruction,
            left: 0.0,
            right: 5.0,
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
            code,
            code_length: 1,
        }
    }

    fn erased(instructions: Vec<Operation>, shown: &[(usize, &str)], taken: &[usize]) -> String {
        let letters = shown
            .iter()
            .flat_map(|(instruction, text)| {
                text.bytes()
                    .map(|code| letter(u32::from(code), *instruction))
            })
            .collect();
        let page = PageContent {
            letters,
            ..PageContent::default()
        };
        let taken = Taken {
            letters: taken.iter().copied().collect(),
            ..Taken::default()
        };
        without(instructions, &page, &taken)
            .iter()
            .map(|one| format!("{:?} {}", one.operands, one.operator))
            .collect::<Vec<_>>()
            .join("; ")
    }

    fn text(bytes: &str) -> Object {
        Object::string_literal(bytes)
    }

    #[test]
    fn a_letter_leaves_a_gap_as_wide_as_it_was() {
        let show = vec![Operation::new("Tj", vec![text("abcd")])];
        assert_eq!(
            erased(show.clone(), &[(0, "abcd")], &[1, 2]),
            "[[<61> -1000 <64>]] TJ"
        );
        assert_eq!(
            erased(show.clone(), &[(0, "abcd")], &[0, 1, 2, 3]),
            "[[-2000]] TJ"
        );
        assert_eq!(erased(show, &[(0, "abcd")], &[]), "[(abcd)] Tj");
    }

    #[test]
    fn spaces_between_letters_and_words_and_the_gaps_that_were_there_count() {
        let instructions = vec![
            Operation::new("Tf", vec![Object::Name(b"F1".to_vec()), 10.into()]),
            Operation::new("Tc", vec![1.into()]),
            Operation::new("Tw", vec![2.into()]),
            Operation::new(
                "TJ",
                vec![Object::Array(vec![text("a "), 30.into(), text("b")])],
            ),
        ];
        // Each letter is 500 wide with 100 after it, and the space has 200 more.
        let out = erased(instructions, &[(3, "a b")], &[0, 1]);
        assert!(out.ends_with("[[-1370 <62>]] TJ"), "{out}");
    }

    #[test]
    fn an_instruction_that_begins_a_new_line_still_does() {
        let next_line = vec![Operation::new("'", vec![text("ab")])];
        assert_eq!(
            erased(next_line, &[(0, "ab")], &[0]),
            "[] T*; [[-500 <62>]] TJ"
        );
    }

    #[test]
    fn codes_of_two_bytes_and_of_several_lengths_are_found() {
        let pieces = [Object::String(
            vec![0, 65, 0, 66],
            StringFormat::Hexadecimal,
        )];
        assert_eq!(codes(&pieces, &[65, 66])[0], [&[0, 65][..], &[0, 66]]);
        let mixed = [Object::String(
            vec![65, 0x81, 0x40, 66],
            StringFormat::Hexadecimal,
        )];
        assert_eq!(
            codes(&mixed, &[65, 0x8140, 66])[0],
            [&[65][..], &[0x81, 0x40], &[66]]
        );
    }
}
