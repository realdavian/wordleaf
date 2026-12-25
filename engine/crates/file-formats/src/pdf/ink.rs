//! What is drawn on the picture of a page: the paper, and the pieces of ink on it. A piece is what hangs
//! together, such as a letter or a line.

use super::picture::PagePicture;

/// How different from the paper a pixel of ink is at least, in any of its three colours.
const DIFFERENT: i32 = 45;
/// The side of the squares in which the colour of the paper is looked for.
const SQUARE: usize = 32;

/// Pixels of ink beside one another in one row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Run {
    pub y: usize,
    pub from: usize,
    /// The first pixel after it.
    pub to: usize,
    pub piece: usize,
}

/// Its ends are the first pixels after it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Piece {
    pub left: usize,
    pub top: usize,
    pub right: usize,
    pub bottom: usize,
    pub pixels: usize,
}

pub(super) struct Ink {
    pub pieces: Vec<Piece>,
    /// From top to bottom, and in a row from left to right.
    pub runs: Vec<Run>,
    /// For each row the number of its first run, and one more at the end.
    rows: Vec<usize>,
    pub paper: Paper,
}

/// The colour of the paper everywhere, also under the ink.
pub(super) struct Paper {
    columns: usize,
    rows: usize,
    squares: Vec<[u8; 3]>,
}

impl Paper {
    fn of(picture: &PagePicture) -> Self {
        let (columns, rows) = (
            picture.width.div_ceil(SQUARE),
            picture.height.div_ceil(SQUARE),
        );
        let mut found = Vec::with_capacity(columns * rows);
        for row in 0..rows {
            for column in 0..columns {
                found.push(usual_colour(picture, column * SQUARE, row * SQUARE));
            }
        }
        // Within a large letter or a line of bold ones a square may be mostly ink; its neighbours are not.
        let squares = (0..rows * columns)
            .map(|at| {
                let (row, column) = (at / columns, at % columns);
                let mut near: Vec<[u8; 3]> = Vec::with_capacity(9);
                for row in row.saturating_sub(1)..(row + 2).min(rows) {
                    let begin = row * columns;
                    let to = (column + 2).min(columns);
                    near.extend(&found[begin + column.saturating_sub(1)..begin + to]);
                }
                near.sort_by_key(|colour| brightness(*colour));
                near[near.len() / 2]
            })
            .collect();
        Self {
            columns,
            rows,
            squares,
        }
    }

    /// The colour at a pixel, between those of the squares around it.
    pub fn at(&self, x: usize, y: usize) -> [u8; 3] {
        let place = |at: usize, count: usize| {
            let from_middle = at.saturating_sub(SQUARE / 2);
            let first = (from_middle / SQUARE).min(count - 1);
            let part = if first + 1 < count {
                from_middle % SQUARE
            } else {
                0
            };
            (first, (first + 1).min(count - 1), part)
        };
        let ((left, right, across), (upper, lower, down)) =
            (place(x, self.columns), place(y, self.rows));
        let square = |column: usize, row: usize| self.squares[row * self.columns + column];
        let four = [
            (square(left, upper), (SQUARE - across) * (SQUARE - down)),
            (square(right, upper), across * (SQUARE - down)),
            (square(left, lower), (SQUARE - across) * down),
            (square(right, lower), across * down),
        ];
        [0, 1, 2].map(|part| {
            let sum: usize = four
                .iter()
                .map(|(colour, by)| usize::from(colour[part]) * by)
                .sum();
            u8::try_from((sum + SQUARE * SQUARE / 2) / (SQUARE * SQUARE)).unwrap_or(u8::MAX)
        })
    }
}

fn brightness([red, green, blue]: [u8; 3]) -> usize {
    (2 * usize::from(red) + 5 * usize::from(green) + usize::from(blue)) / 8
}

/// The colour of the pixels in the middle when those of a square are sorted by brightness.
fn usual_colour(picture: &PagePicture, left: usize, top: usize) -> [u8; 3] {
    let mut counts = [0_usize; 256];
    let mut sums = [[0_usize; 3]; 256];
    let mut all = 0;
    // Every second pixel of every second row is enough.
    for y in (top..(top + SQUARE).min(picture.height)).step_by(2) {
        for x in (left..(left + SQUARE).min(picture.width)).step_by(2) {
            let colour = picture.pixel(x, y);
            let at = brightness(colour).min(255);
            counts[at] += 1;
            all += 1;
            for part in 0..3 {
                sums[at][part] += usize::from(colour[part]);
            }
        }
    }
    let mut before = 0;
    let middle = (0..256).find(|&at| {
        before += counts[at];
        2 * before >= all
    });
    let middle = middle.unwrap_or(255);
    let near = middle.saturating_sub(4)..(middle + 5).min(256);
    let count = counts[near.clone()].iter().sum::<usize>().max(1);
    [0, 1, 2].map(|part| {
        let sum: usize = sums[near.clone()].iter().map(|sum| sum[part]).sum();
        u8::try_from(sum / count).unwrap_or(u8::MAX)
    })
}

/// How far two colours are apart.
pub(super) fn difference(one: [u8; 3], other: [u8; 3]) -> i32 {
    one.iter()
        .zip(other)
        .map(|(&one, other)| (i32::from(one) - i32::from(other)).abs())
        .max()
        .unwrap_or(0)
}

impl Ink {
    pub fn of(picture: &PagePicture) -> Self {
        let paper = Paper::of(picture);
        let mut runs: Vec<Run> = Vec::new();
        let mut rows = vec![0];
        // Which run each hangs together with; the first of them stands for all.
        let mut belongs: Vec<usize> = Vec::new();
        for y in 0..picture.height {
            let before = rows[rows.len().saturating_sub(2)]..runs.len();
            let mut from = None;
            for x in 0..=picture.width {
                let is_ink = x < picture.width
                    && difference(picture.pixel(x, y), paper.at(x, y)) > DIFFERENT;
                match (is_ink, from) {
                    (true, None) => from = Some(x),
                    (false, Some(begin)) => {
                        let piece = runs.len();
                        runs.push(Run {
                            y,
                            from: begin,
                            to: x,
                            piece,
                        });
                        belongs.push(piece);
                        from = None;
                    }
                    _ => {}
                }
            }
            if y > 0 {
                join(&runs, before.clone(), before.end..runs.len(), &mut belongs);
            }
            rows.push(runs.len());
        }
        let mut pieces: Vec<Piece> = Vec::new();
        let mut numbers = vec![usize::MAX; runs.len()];
        for (at, run) in runs.iter_mut().enumerate() {
            let first = first_of(&mut belongs, at);
            if numbers[first] == usize::MAX {
                numbers[first] = pieces.len();
                pieces.push(Piece {
                    left: run.from,
                    top: run.y,
                    right: run.to,
                    bottom: run.y + 1,
                    pixels: 0,
                });
            }
            let piece = &mut pieces[numbers[first]];
            piece.left = piece.left.min(run.from);
            piece.right = piece.right.max(run.to);
            piece.bottom = run.y + 1;
            piece.pixels += run.to - run.from;
            run.piece = numbers[first];
        }
        Self {
            pieces,
            runs,
            rows,
            paper,
        }
    }

    /// The runs of some rows.
    pub fn in_rows(&self, from: usize, to: usize) -> &[Run] {
        let last = self.rows.len() - 1;
        &self.runs[self.rows[from.min(last)]..self.rows[to.clamp(from, last.max(from)).min(last)]]
    }
}

/// Joins what touches between two rows, also at a corner.
fn join(
    runs: &[Run],
    upper: std::ops::Range<usize>,
    lower: std::ops::Range<usize>,
    belongs: &mut [usize],
) {
    let (mut above, mut below) = (upper.start, lower.start);
    while above < upper.end && below < lower.end {
        let (one, other) = (runs[above], runs[below]);
        if one.from <= other.to && other.from <= one.to {
            let (a, b) = (first_of(belongs, above), first_of(belongs, below));
            belongs[a.max(b)] = a.min(b);
        }
        if one.to < other.to {
            above += 1;
        } else {
            below += 1;
        }
    }
}

fn first_of(belongs: &mut [usize], mut at: usize) -> usize {
    while belongs[at] != at {
        belongs[at] = belongs[belongs[at]];
        at = belongs[at];
    }
    at
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// A picture from rows of signs: "#" is ink, "." paper.
    pub(in super::super) fn picture(paper: [u8; 3], rows: &[&str]) -> PagePicture {
        let pixels = rows
            .iter()
            .flat_map(|row| row.bytes())
            .flat_map(|sign| if sign == b'#' { [20, 20, 20] } else { paper });
        PagePicture {
            width: rows[0].len(),
            height: rows.len(),
            pixels: pixels.collect(),
            scale: 1.0,
            left: 0.0,
            top: 0.0,
            turned: 0.0,
            is_closer: false,
        }
    }

    #[test]
    fn what_touches_is_one_piece() {
        let ink = Ink::of(&picture(
            [250, 240, 220],
            &[
                "..........",
                ".#...#....",
                ".#..#..##.",
                ".####..##.",
                "..........",
                "........#.",
            ],
        ));

        let mut pieces: Vec<_> = ink
            .pieces
            .iter()
            .map(|piece| {
                (
                    piece.left,
                    piece.top,
                    piece.right,
                    piece.bottom,
                    piece.pixels,
                )
            })
            .collect();
        pieces.sort_unstable();
        assert_eq!(pieces, [(1, 1, 6, 4, 8), (7, 2, 9, 4, 4), (8, 5, 9, 6, 1)]);
        assert_eq!(ink.in_rows(1, 3).len(), 5);
        assert_eq!(ink.in_rows(5, 90).len(), 1);
        assert_eq!(ink.paper.at(1, 1), [250, 240, 220]);
    }

    #[test]
    fn paper_that_darkens_to_one_side_is_no_ink() {
        let (width, height) = (200, 100);
        let shade = |x: usize| u8::try_from(240 - x / 2).unwrap();
        let mut paper = picture([0; 3], &["."]);
        (paper.width, paper.height) = (width, height);
        paper.pixels = (0..height)
            .flat_map(|_| (0..width).flat_map(|x| [shade(x); 3]))
            .collect();

        let ink = Ink::of(&paper);

        assert!(ink.pieces.is_empty());
        let colour = ink.paper.at(100, 50)[0];
        assert!(colour.abs_diff(shade(100)) < 5, "{colour}");
    }
}
