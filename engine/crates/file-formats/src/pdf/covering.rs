//! Takes words out of the picture of a page by laying the paper over them. What else is drawn there, such as a
//! line of a table that touches a letter, is drawn again on it.

use std::collections::HashSet;

use hayro_interpret::kurbo::{Affine, Rect};
use lopdf::content::Operation;
use lopdf::{Dictionary, Document, Object, ObjectId, Stream};

use super::ink::{Ink, Piece, difference};
use super::picture::PagePicture;

/// Something laid over a part of the page, in points.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Cover {
    pub area: Rect,
    pub what: Covering,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) enum Covering {
    /// Paper of one colour.
    Plain([u8; 3]),
    /// Red, green and blue of each pixel, row by row.
    Picture {
        width: usize,
        height: usize,
        pixels: Vec<u8>,
    },
}

/// Colours that differ by less look the same.
const SAME: i32 = 5;

/// The places of the picture, in whole pixels.
#[derive(Debug, Clone, Copy)]
struct Pixels {
    left: usize,
    top: usize,
    right: usize,
    bottom: usize,
}

/// `words` are the areas of the lines to take out.
pub(super) fn covers(picture: &PagePicture, words: &[Rect]) -> Vec<Cover> {
    let ink = Ink::of(picture);
    let words: Vec<Rect> = words
        .iter()
        .map(|area| area.scale_from_origin(picture.scale))
        .collect();
    #[expect(clippy::cast_precision_loss, reason = "places in the picture")]
    let area_of = |piece: &Piece| {
        Rect::new(
            piece.left as f64,
            piece.top as f64,
            piece.right as f64,
            piece.bottom as f64,
        )
    };
    let mut taken: HashSet<usize> = HashSet::new();
    let mut whole = words.clone();
    for (number, piece) in ink.pieces.iter().enumerate() {
        let area = area_of(piece);
        for (word, whole) in words.iter().zip(&mut whole) {
            let height = word.height();
            if word
                .inflate(0.3 * height, 0.15 * height)
                .contains(area.center())
                && area.height() < 1.8 * height
            {
                *whole = whole.union(area);
                taken.insert(number);
            }
        }
    }
    // Letters of two lines may touch; the part within the words goes all the same.
    let is_large = |piece: &Piece, height: f64| {
        let area = area_of(piece);
        area.width() > 4.0 * height || area.height() > 4.0 * height
    };
    let is_taken = |x: usize, y: usize, piece: usize| {
        #[expect(clippy::cast_precision_loss, reason = "places in the picture")]
        let (x, y) = (x as f64 + 0.5, y as f64 + 0.5);
        taken.contains(&piece)
            || words.iter().any(|word| {
                word.x0 <= x
                    && x < word.x1
                    && word.y0 <= y
                    && y < word.y1
                    && !is_large(&ink.pieces[piece], word.height())
            })
    };
    whole
        .iter()
        .filter_map(|area| {
            let place = |at: f64, most: usize| {
                #[expect(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    clippy::cast_precision_loss,
                    reason = "within the picture"
                )]
                let at = at.clamp(0.0, most as f64) as usize;
                at
            };
            // Around letters there is a rim that is neither ink nor paper.
            let pixels = Pixels {
                left: place(area.x0 - 2.0, picture.width),
                top: place(area.y0 - 2.0, picture.height),
                right: place(area.x1 + 3.0, picture.width),
                bottom: place(area.y1 + 3.0, picture.height),
            };
            let is_there = pixels.left < pixels.right && pixels.top < pixels.bottom;
            is_there.then(|| cover(picture, &ink, pixels, &is_taken))
        })
        .collect()
}

fn cover(
    picture: &PagePicture,
    ink: &Ink,
    place: Pixels,
    is_taken: &impl Fn(usize, usize, usize) -> bool,
) -> Cover {
    #[expect(clippy::cast_precision_loss, reason = "places in the picture")]
    let area = Rect::new(
        place.left as f64,
        place.top as f64,
        place.right as f64,
        place.bottom as f64,
    )
    .scale_from_origin(1.0 / picture.scale);
    let (width, height) = (place.right - place.left, place.bottom - place.top);
    let mut is_kept = vec![false; width * height];
    for run in ink.in_rows(place.top, place.bottom) {
        for x in run.from.max(place.left)..run.to.min(place.right) {
            if is_taken(x, run.y, run.piece) {
                continue;
            }
            // With its rim.
            for y in run.y.saturating_sub(1).max(place.top)..(run.y + 2).min(place.bottom) {
                for x in x.saturating_sub(1).max(place.left)..(x + 2).min(place.right) {
                    is_kept[(y - place.top) * width + x - place.left] = true;
                }
            }
        }
    }
    let middle = ink.paper.at(
        usize::midpoint(place.left, place.right),
        usize::midpoint(place.top, place.bottom),
    );
    let mut pixels = Vec::with_capacity(3 * width * height);
    let mut is_plain = true;
    for y in 0..height {
        for x in 0..width {
            let (on_x, on_y) = (place.left + x, place.top + y);
            let colour = if is_kept[y * width + x] {
                is_plain = false;
                picture.pixel(on_x, on_y)
            } else {
                ink.paper.at(on_x, on_y)
            };
            is_plain &= difference(colour, middle) <= SAME;
            pixels.extend(colour);
        }
    }
    let what = if is_plain {
        Covering::Plain(middle)
    } else {
        Covering::Picture {
            width,
            height,
            pixels,
        }
    };
    Cover { area, what }
}

/// The instructions that lay a cover over the page, and the picture they show with the name it is to have.
/// `to_file` goes from the page as it is seen to the file's own coordinates.
pub(super) fn laid_over(
    cover: Cover,
    number: usize,
    to_file: Affine,
    document: &mut Document,
) -> (Vec<Operation>, Option<(String, ObjectId)>) {
    let numbers = |values: &[f64]| -> Vec<Object> {
        values.iter().map(|&value| Object::Real(value)).collect()
    };
    let area = cover.area;
    let begin = |to: Affine| {
        [
            Operation::new("q", Vec::new()),
            Operation::new("cm", numbers(&to.as_coeffs())),
        ]
    };
    let end = Operation::new("Q", Vec::new());
    match cover.what {
        Covering::Plain(colour) => {
            let mut content = begin(to_file).to_vec();
            let colour = colour.map(|part| f64::from(part) / 255.0);
            content.push(Operation::new("rg", numbers(&colour)));
            let place = [area.x0, area.y0, area.width(), area.height()];
            content.push(Operation::new("re", numbers(&place)));
            content.push(Operation::new("f", Vec::new()));
            content.push(end);
            (content, None)
        }
        Covering::Picture {
            width,
            height,
            pixels,
        } => {
            let mut about = Dictionary::new();
            let whole = |length: usize| Object::Integer(i64::try_from(length).unwrap_or(i64::MAX));
            about.set("Type", Object::Name(b"XObject".to_vec()));
            about.set("Subtype", Object::Name(b"Image".to_vec()));
            about.set("Width", whole(width));
            about.set("Height", whole(height));
            about.set("ColorSpace", Object::Name(b"DeviceRGB".to_vec()));
            about.set("BitsPerComponent", Object::Integer(8));
            let picture = document.add_object(Stream::new(about, pixels));
            let name = format!("TakenWords{number}");
            // A picture fills the square of one by one, with its first row at the top.
            let to_page = Affine::new([area.width(), 0.0, 0.0, -area.height(), area.x0, area.y1]);
            let mut content = begin(to_file * to_page).to_vec();
            content.push(Operation::new(
                "Do",
                vec![Object::Name(name.clone().into_bytes())],
            ));
            content.push(end);
            (content, Some((name, picture)))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::ink::tests::picture;
    use super::*;

    const PAPER: [u8; 3] = [250, 240, 220];

    #[test]
    fn words_go_and_the_paper_is_left() {
        let page = picture(
            PAPER,
            &[
                "................",
                "................",
                "...##...###.....",
                "...##...#.#.....",
                "...##...###.....",
                "................",
                "................",
                "................",
            ],
        );

        let covers = covers(&page, &[Rect::new(3.0, 1.0, 10.0, 5.0)]);

        let area = Rect::new(1.0, 0.0, 14.0, 8.0);
        assert_eq!(
            covers,
            [Cover {
                area,
                what: Covering::Plain(PAPER)
            }]
        );
    }

    #[test]
    fn a_line_that_passes_by_is_drawn_again() {
        let page = picture(
            PAPER,
            &[
                "................................",
                "................................",
                "...##...###.....................",
                "...##...#.#.....................",
                "...##...###.....................",
                "................................",
                "################################",
                "................................",
            ],
        );

        let covers = covers(&page, &[Rect::new(3.0, 2.0, 11.0, 5.0)]);

        let Covering::Picture {
            width,
            height,
            pixels,
        } = &covers[0].what
        else {
            panic!("the line is lost");
        };
        assert_eq!((*width, *height), (13, 8));
        let dark: Vec<usize> = pixels
            .chunks(3)
            .enumerate()
            .filter(|(_, colour)| colour[0] < 100)
            .map(|(at, _)| at / width)
            .collect();
        assert_eq!(dark, [6; 13]);
    }
}
