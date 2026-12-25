//! Whether a translation holds the marks of its original: each single mark once, and each pair whole and
//! properly nested. The translating step asks before it saves a text, so that another translation can be
//! asked for; the writer of a file asks again, and judges what only its file type knows.

use std::collections::{BTreeSet, HashMap};
use std::fmt;

use crate::{MarkKind, MarkedText, Piece};

/// Why a translation cannot be used as it is. Its words are a sentence for the user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MarkProblem {
    /// A mark that the original does not have.
    Unknown,
    Twice(MarkKind),
    /// A single mark that is not there.
    LeftOut(MarkKind),
    /// A pair that is not there, is there by half, or crosses another.
    Broken(MarkKind),
}

impl MarkProblem {
    /// Whether nothing but how some words look is lost: every other mark is where it belongs.
    pub fn loses_only_formatting(&self) -> bool {
        // A link is named before anything else, so naming formatting says that no link is broken.
        matches!(self, Self::Broken(kind) if kind.is_formatting())
    }
}

impl fmt::Display for MarkProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unknown => write!(
                f,
                "The translation has a mark that the original does not have"
            )?,
            Self::Twice(kind) => write!(
                f,
                "The translation has the {} mark more than once",
                kind.name()
            )?,
            Self::LeftOut(kind) => write!(f, "The translation left out the {} mark", kind.name())?,
            Self::Broken(kind) => {
                write!(
                    f,
                    "The translation left out the {} mark or broke it",
                    kind.name()
                )?;
            }
        }
        write!(f, ", so the original is kept.")
    }
}

/// A mark of the original: its kind, and whether it stands alone.
type OriginalMarks = HashMap<u32, (MarkKind, bool)>;

fn marks_of(original: &MarkedText) -> OriginalMarks {
    original
        .pieces()
        .iter()
        .filter_map(|piece| match piece {
            Piece::Start(mark) => Some((mark.number, (mark.kind.clone(), false))),
            Piece::Single(mark) => Some((mark.number, (mark.kind.clone(), true))),
            Piece::Text(_) | Piece::End(_) => None,
        })
        .collect()
}

/// The pairs of the original that the translation does not hold whole, and the line breaks that it left out, by
/// their numbers. Where a link and something else cross, it is the other that counts as broken. Anything else
/// that is wrong with the marks is a [`MarkProblem`]: a mark that was invented or doubled, or another single mark
/// that was left out.
pub fn broken_pairs(
    original: &MarkedText,
    translation: &MarkedText,
) -> Result<BTreeSet<u32>, MarkProblem> {
    let marks = marks_of(original);
    let mut begins: HashMap<u32, u32> = HashMap::new();
    let mut ends: HashMap<u32, u32> = HashMap::new();
    for piece in translation.pieces() {
        let (number, alone, seen) = match piece {
            Piece::Text(_) => continue,
            Piece::Start(mark) => (mark.number, false, &mut begins),
            Piece::End(number) => (*number, false, &mut ends),
            Piece::Single(mark) => (mark.number, true, &mut begins),
        };
        if marks
            .get(&number)
            .is_none_or(|(_, single)| *single != alone)
        {
            return Err(MarkProblem::Unknown);
        }
        *seen.entry(number).or_default() += 1;
    }

    let mut broken = BTreeSet::new();
    let mut numbers: Vec<u32> = marks.keys().copied().collect();
    numbers.sort_unstable();
    for number in numbers {
        let (kind, single) = &marks[&number];
        let begun = begins.get(&number).copied().unwrap_or(0);
        let ended = ends.get(&number).copied().unwrap_or(0);
        if begun > 1 || ended > 1 {
            return Err(MarkProblem::Twice(kind.clone()));
        }
        // Without a line break the words are still all there.
        if *single && begun == 0 && *kind == MarkKind::LINE_BREAK {
            broken.insert(number);
        } else if *single && begun == 0 {
            return Err(MarkProblem::LeftOut(kind.clone()));
        }
        if !single && (begun == 0 || ended == 0) {
            broken.insert(number);
        }
    }

    let is_link = |number: u32| marks[&number].0 == MarkKind::LINK;
    let mut open: Vec<u32> = Vec::new();
    for piece in translation.pieces() {
        match piece {
            Piece::Start(mark) if !broken.contains(&mark.number) => open.push(mark.number),
            Piece::End(number) if !broken.contains(number) => {
                let Some(at) = open.iter().rposition(|other| other == number) else {
                    // It ends before it begins.
                    broken.insert(*number);
                    continue;
                };
                // Whatever began after it and has not ended crosses it.
                if open[at + 1..].iter().any(|&other| is_link(other)) {
                    if !is_link(*number) {
                        broken.insert(*number);
                    }
                    open.remove(at);
                } else {
                    broken.extend(open.split_off(at).into_iter().skip(1));
                }
            }
            _ => {}
        }
    }
    Ok(broken)
}

/// Whether the translation can be used as it is, as far as its marks say.
pub fn check_marks(original: &MarkedText, translation: &MarkedText) -> Result<(), MarkProblem> {
    let broken = broken_pairs(original, translation)?;
    let marks = marks_of(original);
    // A link is named before anything else, as losing it loses the most.
    let kinds: Vec<&MarkKind> = broken.iter().map(|number| &marks[number].0).collect();
    let link = kinds.iter().find(|kind| ***kind == MarkKind::LINK);
    // Then what a text cannot do without.
    let needed = kinds.iter().find(|kind| !kind.is_formatting());
    match link.or(needed).or(kinds.first()) {
        Some(&kind) => Err(MarkProblem::Broken(kind.clone())),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Mark;

    /// `+1`, `-1` and `1` for the beginning, the end and a single mark. Mark 1 is a link, 2 bold and 3 code.
    fn text(pieces: &str) -> MarkedText {
        let kind = |number| match number {
            1 => MarkKind::LINK,
            3 => MarkKind::CODE,
            _ => MarkKind::BOLD,
        };
        let pieces: Vec<Piece> = pieces
            .split_whitespace()
            .map(|written| {
                let number: u32 = written.trim_start_matches(['+', '-']).parse().unwrap_or(0);
                match written.chars().next() {
                    Some('+') => Piece::Start(Mark::new(number, kind(number))),
                    Some('-') => Piece::End(number),
                    _ => Piece::Single(Mark::new(number, kind(number))),
                }
            })
            .collect();
        pieces.into()
    }

    #[test]
    fn each_single_mark_once_and_each_pair_whole_and_nested() {
        let original = text("+1 +2 -2 -1 3");
        for good in ["+1 +2 -2 -1 3", "3 +2 -2 +1 -1", "+2 +1 3 -1 -2"] {
            assert_eq!(check_marks(&original, &text(good)), Ok(()), "{good}");
        }
        for (translation, problem) in [
            ("+1 +2 -2 -1", MarkProblem::LeftOut(MarkKind::CODE)),
            ("+1 +2 -2 -1 3 3", MarkProblem::Twice(MarkKind::CODE)),
            ("+1 +1 +2 -2 -1 3", MarkProblem::Twice(MarkKind::LINK)),
            ("+1 +2 -2 -1 3 4", MarkProblem::Unknown),
            ("+3 +1 +2 -2 -1 -3", MarkProblem::Unknown),
            ("+2 -2 3", MarkProblem::Broken(MarkKind::LINK)),
            ("+1 -1 3", MarkProblem::Broken(MarkKind::BOLD)),
            ("-2 +2 +1 -1 3", MarkProblem::Broken(MarkKind::BOLD)),
            ("+1 +2 -1 -2 3", MarkProblem::Broken(MarkKind::BOLD)),
            ("+2 +1 -2 -1 3", MarkProblem::Broken(MarkKind::BOLD)),
        ] {
            assert_eq!(
                check_marks(&original, &text(translation)),
                Err(problem),
                "{translation}"
            );
        }
    }

    #[test]
    fn only_formatting_is_lost_when_no_other_pair_is_broken() {
        let original = text("+1 -1 +2 -2");

        let bold = check_marks(&original, &text("+1 -1"));
        let both = check_marks(&original, &text(""));

        assert_eq!(bold, Err(MarkProblem::Broken(MarkKind::BOLD)));
        assert!(bold.is_err_and(|problem| problem.loses_only_formatting()));
        assert!(both.is_err_and(|problem| !problem.loses_only_formatting()));
    }

    #[test]
    fn a_line_break_may_be_left_out() {
        let single = |number, kind| Piece::Single(Mark::new(number, kind));
        let original: MarkedText = vec![
            Piece::Text("Two".into()),
            single(1, MarkKind::LINE_BREAK),
            Piece::Text("lines".into()),
        ]
        .into();
        let translation: MarkedText = vec![Piece::Text("Deux lignes".into())].into();

        assert_eq!(
            broken_pairs(&original, &translation),
            Ok(BTreeSet::from([1]))
        );
        assert_eq!(
            check_marks(&original, &translation),
            Err(MarkProblem::Broken(MarkKind::LINE_BREAK))
        );
    }

    #[test]
    fn a_problem_reads_as_a_sentence() {
        assert_eq!(
            MarkProblem::LeftOut(MarkKind::CODE).to_string(),
            "The translation left out the code mark, so the original is kept."
        );
    }
}
