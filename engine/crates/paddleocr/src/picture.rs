use std::io::{BufReader, Cursor};

use crate::Problem;

/// A picture in memory.
#[derive(Debug, Clone)]
pub struct Picture {
    pub(crate) width: usize,
    pub(crate) height: usize,
    /// Red, green and blue of each pixel, row by row.
    pixels: Vec<u8>,
}

/// A part of a picture that may stand at an angle: its upper left, upper right, lower right and lower left corner as
/// its words are read, in pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Part(pub(crate) [[f32; 2]; 4]);

impl Part {
    pub(crate) fn width(&self) -> f32 {
        distance(self.0[0], self.0[1])
    }

    pub(crate) fn height(&self) -> f32 {
        distance(self.0[0], self.0[3])
    }

    /// The same part for words that run up the page.
    pub(crate) fn read_upwards(&self) -> Self {
        let [upper_left, upper_right, lower_right, lower_left] = self.0;
        Self([lower_left, upper_left, upper_right, lower_right])
    }

    /// The same part for words that run down the page.
    pub(crate) fn read_downwards(&self) -> Self {
        let [upper_left, upper_right, lower_right, lower_left] = self.0;
        Self([upper_right, lower_right, lower_left, upper_left])
    }
}

fn distance([ax, ay]: [f32; 2], [bx, by]: [f32; 2]) -> f32 {
    (ax - bx).hypot(ay - by)
}

impl Picture {
    /// `file` is the content of a PNG file.
    pub fn read(file: &[u8]) -> Result<Self, Problem> {
        let mut decoder = png::Decoder::new(BufReader::new(Cursor::new(file)));
        decoder.set_transformations(png::Transformations::normalize_to_color8());
        let mut reader = decoder.read_info().map_err(|_| Problem::NotAPicture)?;
        let size = reader.output_buffer_size().ok_or(Problem::NotAPicture)?;
        let mut content = vec![0; size];
        let frame = reader
            .next_frame(&mut content)
            .map_err(|_| Problem::NotAPicture)?;
        let content = &content[..frame.buffer_size()];
        let pixels = match frame.color_type {
            png::ColorType::Rgb => content.to_vec(),
            png::ColorType::Rgba => each(content, 4, |pixel| [pixel[0], pixel[1], pixel[2]]),
            png::ColorType::Grayscale => each(content, 1, |pixel| [pixel[0]; 3]),
            png::ColorType::GrayscaleAlpha => each(content, 2, |pixel| [pixel[0]; 3]),
            png::ColorType::Indexed => return Err(Problem::NotAPicture),
        };
        Ok(Self {
            width: frame.width as usize,
            height: frame.height as usize,
            pixels,
        })
    }

    pub(crate) fn whole(&self) -> Part {
        let (width, height) = (self.width as f32, self.height as f32);
        Part([[0.0, 0.0], [width, 0.0], [width, height], [0.0, height]])
    }

    /// A part of it in another size, laid out for a model: first all of one colour, row by row, then the next. `scaled`
    /// makes of a colour's share, from 0 to 1, what the model expects; blue is colour 0, as the models have learned.
    pub(crate) fn for_model(
        &self,
        part: &Part,
        width: usize,
        height: usize,
        scaled: impl Fn(usize, f32) -> f32,
    ) -> Vec<f32> {
        let [start, right, _, below] = part.0;
        let towards = |[x, y]: [f32; 2]| [x - start[0], y - start[1]];
        let (across, down) = (towards(right), towards(below));
        // Where many pixels become one, several of them are looked at.
        let shrinks = |length: f32, into: usize| {
            let looks = (length / into as f32).ceil();
            looks.clamp(1.0, 4.0) as usize
        };
        let looks_across = shrinks(part.width(), width);
        let looks_down = shrinks(part.height(), height);
        let share = 1.0 / (255 * looks_across * looks_down) as f32;
        let size = width * height;
        let mut colours = vec![0.0; 3 * size];
        for row in 0..height {
            for column in 0..width {
                let mut sum = [0.0; 3];
                for look in 0..looks_across * looks_down {
                    let (x, y) = (look % looks_across, look / looks_across);
                    let along =
                        (column as f32 + (x as f32 + 0.5) / looks_across as f32) / width as f32;
                    let below = (row as f32 + (y as f32 + 0.5) / looks_down as f32) / height as f32;
                    let seen = self.at(
                        start[0] + along * across[0] + below * down[0],
                        start[1] + along * across[1] + below * down[1],
                    );
                    for (sum, seen) in sum.iter_mut().zip(seen) {
                        *sum += seen;
                    }
                }
                let [red, green, blue] = sum.map(|sum| sum * share);
                for (colour, value) in [blue, green, red].into_iter().enumerate() {
                    colours[colour * size + row * width + column] = scaled(colour, value);
                }
            }
        }
        colours
    }

    /// The colour at a place between pixels. Beyond an edge it is that of the edge.
    fn at(&self, x: f32, y: f32) -> [f32; 3] {
        let place = |place: f32, length: usize| {
            let place = (place - 0.5).clamp(0.0, (length - 1) as f32);
            let first = place as usize;
            (first, (first + 1).min(length - 1), place.fract())
        };
        let (left, right, across) = place(x, self.width);
        let (upper, lower, down) = place(y, self.height);
        let pixel = |x: usize, y: usize| {
            let start = 3 * (y * self.width + x);
            [0, 1, 2].map(|colour| f32::from(self.pixels[start + colour]))
        };
        let corners = [
            (pixel(left, upper), (1.0 - across) * (1.0 - down)),
            (pixel(right, upper), across * (1.0 - down)),
            (pixel(left, lower), (1.0 - across) * down),
            (pixel(right, lower), across * down),
        ];
        [0, 1, 2].map(|colour| {
            let shares = corners.iter().map(|(pixel, share)| pixel[colour] * share);
            shares.sum()
        })
    }
}

fn each(content: &[u8], length: usize, pixel: impl Fn(&[u8]) -> [u8; 3]) -> Vec<u8> {
    content.chunks_exact(length).flat_map(pixel).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Black, but for a white pixel in the upper right.
    fn four_pixels() -> Picture {
        let mut pixels = vec![0; 12];
        pixels[3..6].fill(255);
        Picture {
            width: 2,
            height: 2,
            pixels,
        }
    }

    #[test]
    fn a_part_is_laid_out_as_its_words_are_read() {
        let picture = four_pixels();
        let one_colour =
            |part: &Part| picture.for_model(part, 2, 2, |_, share| share)[..4].to_vec();
        let whole = picture.whole();
        assert_eq!(one_colour(&whole), [0.0, 1.0, 0.0, 0.0]);
        // Words that run up the page have the page's right side below them.
        assert_eq!(one_colour(&whole.read_upwards()), [0.0, 0.0, 0.0, 1.0]);
        assert_eq!(one_colour(&whole.read_downwards()), [1.0, 0.0, 0.0, 0.0]);
    }

    #[test]
    fn a_smaller_picture_has_the_mean_of_the_pixels() {
        let picture = four_pixels();
        let one = picture.for_model(&picture.whole(), 1, 1, |_, share| share);
        assert_eq!(one, [0.25; 3]);
    }

    #[test]
    fn what_is_no_picture_is_refused() {
        assert!(matches!(
            Picture::read(b"no picture"),
            Err(Problem::NotAPicture)
        ));
    }
}
