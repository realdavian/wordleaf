//! The instructions that draw a page. Each has a number, its place in the list, by which what the page shows
//! is traced back to it.

use lopdf::content::{Content, Operation};

use crate::FileProblem;

/// Begins the name of the mark that stands around an instruction while a page is read. No program writes
/// marks with this name.
const MARK: &str = "WordleafInstruction";

pub(super) fn instructions(content: &[u8]) -> Result<Vec<Operation>, FileProblem> {
    let content = Content::decode(content).map_err(|_| FileProblem::DamagedPdf)?;
    Ok(content.operations)
}

pub(super) fn written(instructions: Vec<Operation>) -> Result<Vec<u8>, FileProblem> {
    let content = Content {
        operations: instructions,
    };
    content.encode().map_err(|_| FileProblem::DamagedPdf)
}

/// The same content with a mark around everything that shows something, which says its number.
pub(super) fn numbered(instructions: &[Operation]) -> Result<Vec<u8>, FileProblem> {
    let mut marked = Vec::with_capacity(instructions.len() * 2);
    // A path is made by several instructions and shown by the last, which gives it its number. A mark may
    // not stand within one.
    let mut path_begins = None;
    for (number, instruction) in instructions.iter().enumerate() {
        let name = instruction.operator.as_str();
        if path_begins.is_none() && makes_a_path(name) {
            path_begins = Some(marked.len());
        }
        let shows = shows_text(name) || paints_a_path(name) || matches!(name, "Do" | "sh" | "BI");
        if !shows {
            marked.push(instruction.clone());
            continue;
        }
        let begins = path_begins.take().unwrap_or(marked.len());
        marked.insert(begins, begin_mark(number));
        marked.push(instruction.clone());
        marked.push(Operation::new("EMC", Vec::new()));
    }
    written(marked)
}

fn begin_mark(number: usize) -> Operation {
    let name = lopdf::Object::Name(format!("{MARK}{number}").into_bytes());
    Operation::new("BMC", vec![name])
}

/// The number in a mark that [`numbered`] has made.
pub(super) fn number_in_mark(name: &[u8]) -> Option<usize> {
    let name = std::str::from_utf8(name).ok()?;
    name.strip_prefix(MARK)?.parse().ok()
}

/// The places of the instructions that each begin a part of the path that this one paints.
pub(super) fn pieces_of_the_path(
    instructions: &[Operation],
    paints: usize,
) -> impl Iterator<Item = usize> {
    let before = &instructions[..paints.min(instructions.len())];
    let begin = before
        .iter()
        .rposition(|instruction| !makes_a_path(&instruction.operator))
        .map_or(0, |at| at + 1);
    let path = begin..before.len();
    path.filter(|&at| matches!(before[at].operator.as_str(), "m" | "re"))
}

pub(super) fn shows_text(name: &str) -> bool {
    matches!(name, "Tj" | "TJ" | "'" | "\"")
}

pub(super) fn makes_a_path(name: &str) -> bool {
    matches!(name, "m" | "l" | "c" | "v" | "y" | "h" | "re" | "W" | "W*")
}

pub(super) fn paints_a_path(name: &str) -> bool {
    matches!(
        name,
        "f" | "F" | "f*" | "S" | "s" | "B" | "B*" | "b" | "b*" | "n"
    )
}
