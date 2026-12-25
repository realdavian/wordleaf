//! A page drawn as pixels, for a program that reads text in pictures and to see what lies under that text.

use document_model::PageBox;
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::vello_cpu::{Pixmap, RasterizerSettings, RenderContext, Resources, TargetInit};
use hayro::{RenderCache, RenderSettings, render_into};
use hayro_interpret::hayro_syntax::page::Page;
use hayro_interpret::kurbo::{Affine, Point};
use hayro_interpret::{InterpreterSettings, TransformExt};

use crate::FileProblem;

/// How many pixels the longer side of a page gets.
#[derive(Debug, Clone, Copy)]
pub(super) struct LongSide {
    usual: f64,
    /// For pages larger than a sheet of A4 or letter paper, which hold more words.
    of_large: f64,
}

/// In points.
const LARGE: f64 = 1000.0;

/// A page, or a part of one, as it is seen.
#[derive(Debug, Clone, PartialEq)]
pub struct PagePicture {
    pub width: usize,
    pub height: usize,
    /// Red, green and blue of each pixel, row by row from the upper left.
    pub(super) pixels: Vec<u8>,
    /// Pixels for each point.
    pub(super) scale: f64,
    /// Where its upper left corner is on the page, in points.
    pub(super) left: f64,
    pub(super) top: f64,
    /// By how much the page was turned to make its lines level, in radians, clockwise.
    pub(super) turned: f64,
    /// Whether it is of a part that is looked at more closely.
    pub(super) is_closer: bool,
}

/// Turns a page around its middle.
pub(super) fn turned(width: f64, height: f64, by: f64) -> Affine {
    Affine::rotate_about(by, Point::new(width / 2.0, height / 2.0))
}

impl PagePicture {
    /// About 200 pixels for each inch of a letter page, by which small letters can be read.
    pub(super) const TO_READ: LongSide = LongSide {
        usual: 2300.0,
        of_large: 3400.0,
    };
    /// Layout models look at 800 by 800 pixels.
    pub(super) const SMALL: LongSide = LongSide {
        usual: 1200.0,
        of_large: 1200.0,
    };

    pub(super) fn of_page<'a>(
        page: &'a Page<'a>,
        long_side: LongSide,
        by: f64,
    ) -> Result<Self, FileProblem> {
        let (width, height) = page.render_dimensions();
        let (width, height) = (f64::from(width), f64::from(height));
        let longer = width.max(height);
        if !(1.0..1e6).contains(&longer) || width.min(height) < 1.0 {
            return Err(FileProblem::DamagedPdf);
        }
        let scale = if longer > LARGE {
            long_side.of_large
        } else {
            long_side.usual
        } / longer;
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "at most the longer side"
        )]
        let pixels = |length: f64| (length * scale).ceil().max(1.0) as u16;
        let mut context = RenderContext::new(pixels(width), pixels(height));
        let to_pixels = Affine::scale(scale)
            * turned(width, height, by)
            * page.initial_transform(true).to_kurbo();
        let (cache, settings) = (RenderCache::new(), RenderSettings::default());
        render_into(
            page,
            &cache,
            &InterpreterSettings::default(),
            &settings,
            &mut context,
            to_pixels,
        );
        context.flush();
        let mut drawn = Pixmap::new(context.width(), context.height());
        context.render_with(
            &mut drawn,
            &mut Resources::default(),
            RasterizerSettings {
                target_init: TargetInit::Clear(WHITE),
                ..RasterizerSettings::default()
            },
        );
        let (pixels, _) = drawn.data_as_u8_slice().as_chunks::<4>();
        Ok(Self {
            width: drawn.width().into(),
            height: drawn.height().into(),
            pixels: pixels
                .iter()
                .flat_map(|&[red, green, blue, _]| [red, green, blue])
                .collect(),
            scale,
            left: 0.0,
            top: 0.0,
            turned: by,
            is_closer: false,
        })
    }

    pub(super) fn pixel(&self, x: usize, y: usize) -> [u8; 3] {
        let at = 3 * (y * self.width + x);
        [self.pixels[at], self.pixels[at + 1], self.pixels[at + 2]]
    }

    /// As a PNG file.
    pub fn png(&self) -> Result<Vec<u8>, FileProblem> {
        let mut file = Vec::new();
        let (width, height) = (u32::try_from(self.width), u32::try_from(self.height));
        let (Ok(width), Ok(height)) = (width, height) else {
            return Err(FileProblem::DamagedPdf);
        };
        let mut encoder = png::Encoder::new(&mut file, width, height);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(png::Compression::Fastest);
        let written = encoder
            .write_header()
            .and_then(|mut writer| writer.write_image_data(&self.pixels));
        written.map_err(|_| FileProblem::DamagedPdf)?;
        Ok(file)
    }

    /// A line of it, twice as large, on clean paper: what is cut off above and below it would confuse a program
    /// that reads it.
    pub fn enlarged(&self, line: &PageBox) -> Self {
        let place = |place: f64, most: usize| {
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                clippy::cast_precision_loss,
                reason = "places in the picture"
            )]
            let place = (place * self.scale).round().clamp(0.0, most as f64) as usize;
            place
        };
        let (beside, above) = (0.25 * line.height, 0.12 * line.height);
        let left = place(line.x - beside - self.left, self.width - 1);
        let top = place(line.y - above - self.top, self.height - 1);
        let right = place(line.x + line.width + beside - self.left, self.width).max(left + 1);
        let bottom = place(line.y + line.height + above - self.top, self.height).max(top + 1);
        let paper = self.usual_colour(left, top, right, bottom);
        let margin = bottom - top;
        let (width, height) = (
            2 * (right - left + 2 * margin),
            2 * (bottom - top + 2 * margin),
        );
        // Counted from the upper left corner of the margin, a pixel of the line or of the paper.
        let pixel = |x: usize, y: usize| {
            let (x, y) = (x + left, y + top);
            let is_within =
                |at: usize, from: usize, to: usize| (from + margin..to + margin).contains(&at);
            if is_within(x, left, right) && is_within(y, top, bottom) {
                self.pixel(x - margin, y - margin)
            } else {
                paper
            }
        };
        let mut pixels = Vec::with_capacity(3 * width * height);
        for y in 0..height {
            for x in 0..width {
                // Each new pixel lies between four old ones.
                let near = |at: usize| {
                    let near = at / 2;
                    let other = if at.is_multiple_of(2) {
                        near.saturating_sub(1)
                    } else {
                        near + 1
                    };
                    (near, other)
                };
                let ((x, x_beside), (y, y_beside)) = (near(x), near(y));
                let four = [
                    (pixel(x, y), 9_u32),
                    (pixel(x_beside, y), 3),
                    (pixel(x, y_beside), 3),
                    (pixel(x_beside, y_beside), 1),
                ];
                for part in 0..3 {
                    let sum: u32 = four
                        .iter()
                        .map(|(pixel, by)| u32::from(pixel[part]) * by)
                        .sum();
                    pixels.push(u8::try_from((sum + 8) / 16).unwrap_or(u8::MAX));
                }
            }
        }
        #[expect(clippy::cast_precision_loss, reason = "places in the picture")]
        let on_page = |at: usize| (at as f64 - margin as f64) / self.scale;
        Self {
            width,
            height,
            pixels,
            scale: 2.0 * self.scale,
            left: self.left + on_page(left),
            top: self.top + on_page(top),
            turned: self.turned,
            is_closer: true,
        }
    }

    /// The middle of the colours of a part, which is that of the paper where there are words.
    fn usual_colour(&self, left: usize, top: usize, right: usize, bottom: usize) -> [u8; 3] {
        [0, 1, 2].map(|part| {
            let mut values: Vec<u8> = (top..bottom)
                .flat_map(|y| (left..right).map(move |x| self.pixel(x, y)[part]))
                .collect();
            let middle = values.len() / 2;
            *values.select_nth_unstable(middle).1
        })
    }
}
