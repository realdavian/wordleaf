//! What a page shows: its letters, each with its place and look, and the lines, areas and pictures around
//! them.

use hayro_interpret::font::{Glyph, GlyphRun, PositionedGlyph};
use hayro_interpret::hayro_cmap::{BfString, WritingMode};
use hayro_interpret::hayro_syntax::content::TypedIter;
use hayro_interpret::hayro_syntax::object::Dict;
use hayro_interpret::hayro_syntax::page::Page;
use hayro_interpret::hayro_syntax::xref::XRef;
use hayro_interpret::kurbo::{Affine, BezPath, PathEl, Point, Rect, Shape as _};
use hayro_interpret::{
    BlendMode, ClipPath, Context, Device, DrawMode, DrawProps, Image, ImageDrawProps,
    InterpreterCache, InterpreterSettings, Paint, SoftMask, TransformExt, interpret,
};
use lopdf::content::Operation;

use super::actual_text::complete_letters;
use super::erasing::find_code_lengths;
use super::fonts::{Font, PageFonts};
use super::instructions::{number_in_mark, numbered, pieces_of_the_path};
use super::right_to_left::{is_mostly_from_right, take_shapes_for_letters};
use crate::FileProblem;

/// One letter, or what a font has as one, such as "fi". Lengths are in points; a page begins at its upper
/// left corner, as it is seen.
#[derive(Debug, Clone)]
#[cfg_attr(test, derive(Default))]
pub(super) struct Letter {
    /// Empty when the file does not say which letter it is.
    pub text: String,
    /// The number of the instruction that shows it.
    pub instruction: usize,
    pub left: f64,
    pub right: f64,
    /// How far the next letter is from this one, in thousandths of its size.
    pub advance: f64,
    pub baseline: f64,
    /// Where it reaches to. Most letters are taken to be as high as the others of their size; a sign of a
    /// formula, such as a root, may be much higher or hang from its baseline.
    pub top: f64,
    pub bottom: f64,
    pub size: f64,
    pub font: usize,
    pub colour: [u8; 3],
    /// Whether it stands upright and is read from left to right.
    pub is_upright: bool,
    /// Whether nothing of it is seen, though it is there to be copied.
    pub is_hidden: bool,
    /// Whether it was read in the picture of the page, and is no letter of the file.
    pub is_recognised: bool,
    /// From the letter's own units, a thousandth of its size, to the page.
    pub transform: Affine,
    /// The code that shows it in its font.
    pub code: u32,
    /// How many bytes the code has.
    pub code_length: usize,
}

impl Letter {
    pub fn middle(&self) -> f64 {
        (self.left + self.right) / 2.0
    }
}

/// Something that is no letter.
#[derive(Debug, Clone)]
pub(super) struct Drawing {
    pub kind: DrawingKind,
    pub instruction: usize,
    /// Which part of the shape it is, where one instruction draws the shapes of many letters.
    pub piece: Option<usize>,
    pub area: Rect,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum DrawingKind {
    Lines,
    Filled,
    Picture,
}

#[derive(Debug, Default)]
pub(super) struct PageContent {
    pub width: f64,
    pub height: f64,
    /// From the file's own coordinates to those of the page as it is seen.
    pub to_page: Affine,
    pub letters: Vec<Letter>,
    pub fonts: Vec<Font>,
    pub drawings: Vec<Drawing>,
    /// The instructions of the page itself that show something drawn elsewhere in the file, with the area
    /// where that has letters: a figure, mostly.
    pub letters_in_figures: Vec<LettersInFigure>,
    /// The numbers of the drawings that can be a line under words or a "_". Where every letter is a shape
    /// there are thousands of drawings, too many to look at for each letter.
    pub level_lines: Vec<usize>,
    /// Whether the page is a picture whose words have been recognised and are among the letters.
    pub is_recognised: bool,
    /// Whether most of its letters are read from the right.
    pub is_from_right: bool,
}

/// A run of letters in a figure.
#[derive(Debug, Clone)]
pub(super) struct LettersInFigure {
    pub area: Rect,
    /// How many of them are letters of words, not digits or signs.
    pub letters: usize,
}

/// Everything a page shows. `instructions` are the page's own.
pub(super) fn page_content<'a>(
    page: &Page<'a>,
    instructions: &[Operation],
    fonts: PageFonts,
    xref: &'a XRef,
    cache: &InterpreterCache<'a>,
) -> Result<PageContent, FileProblem> {
    let content = numbered(instructions)?;
    let (width, height) = page.render_dimensions();
    let (width, height) = (f64::from(width), f64::from(height));
    let whole = Rect::new(0.0, 0.0, width, height);
    let to_page = page.initial_transform(true).to_kurbo();
    let mut context = Context::new(to_page, whole, cache, xref, InterpreterSettings::default());
    let is_figure = instructions.iter().map(|one| one.operator == "Do");
    let mut observer = Observer {
        page: PageContent {
            width,
            height,
            to_page,
            fonts: fonts.fonts,
            ..PageContent::default()
        },
        fonts_used: fonts.used,
        is_figure: is_figure.collect(),
        clips: vec![whole],
        ..Observer::default()
    };
    interpret(
        TypedIter::new(&content),
        page.resources(),
        &mut context,
        &mut observer,
    );
    complete_letters(&mut observer.page.letters, instructions);
    find_code_lengths(&mut observer.page.letters, instructions);
    take_shapes_for_letters(&mut observer.page.letters);
    if observer.page.letters.iter().any(|letter| letter.is_hidden) {
        observer.take_shapes_apart(instructions);
    }
    observer.page.is_from_right = is_mostly_from_right(observer.page.letters.iter());
    let drawings = observer.page.drawings.iter().enumerate();
    let is_level = |drawing: &Drawing| {
        drawing.kind != DrawingKind::Picture && drawing.area.width() > 1.5 * drawing.area.height()
    };
    observer.page.level_lines = drawings
        .filter(|(_, drawing)| is_level(drawing))
        .map(|(number, _)| number)
        .collect();
    Ok(observer.page)
}

/// Is told by the interpreter what it would draw.
#[derive(Default)]
struct Observer {
    page: PageContent,
    is_figure: Vec<bool>,
    /// For each instruction, the number of its font.
    fonts_used: Vec<usize>,
    /// The marks around what is drawn now, each with its number if it is one of ours.
    marks: Vec<Option<usize>>,
    /// Each lies within the one before it.
    clips: Vec<Rect>,
    /// The parts of the shapes that have several, by their instruction.
    pieces: Vec<(usize, Vec<Rect>)>,
    /// How many letters each instruction has shown so far, for the latest one.
    shown: (usize, usize),
}

impl Observer {
    fn instruction(&self) -> Option<usize> {
        self.marks.iter().find_map(|mark| *mark)
    }

    fn clip(&self) -> Rect {
        self.clips.last().copied().unwrap_or(Rect::ZERO)
    }

    fn add_drawing(&mut self, kind: DrawingKind, area: Rect) {
        let Some(instruction) = self.instruction() else {
            return;
        };
        let clip = self.clip();
        let area = area.intersect(clip);
        // A line has an area of no height.
        if area.width() <= 0.0 && area.height() <= 0.0 {
            return;
        }
        self.page.drawings.push(Drawing {
            kind,
            instruction,
            piece: None,
            area,
        });
    }

    /// Each part of a shape as a drawing of its own.
    fn take_shapes_apart(&mut self, instructions: &[Operation]) {
        for (instruction, areas) in std::mem::take(&mut self.pieces) {
            if areas.len() != pieces_of_the_path(instructions, instruction).count() {
                continue;
            }
            self.page
                .drawings
                .retain(|drawing| drawing.instruction != instruction);
            let pieces = areas.into_iter().enumerate().map(|(piece, area)| Drawing {
                kind: DrawingKind::Filled,
                instruction,
                piece: Some(piece),
                area,
            });
            self.page.drawings.extend(pieces);
        }
    }
}

/// The area of each part of a shape.
fn areas_of_pieces(path: &BezPath) -> Vec<Rect> {
    let mut areas: Vec<Rect> = Vec::new();
    for element in path.elements() {
        let points = match *element {
            PathEl::MoveTo(point) => {
                areas.push(Rect::from_points(point, point));
                continue;
            }
            PathEl::LineTo(end) => [end; 3],
            PathEl::QuadTo(turn, end) => [turn, end, end],
            PathEl::CurveTo(first, second, end) => [first, second, end],
            PathEl::ClosePath => continue,
        };
        if let Some(area) = areas.last_mut() {
            *area = points
                .iter()
                .fold(*area, |area, point| area.union_pt(*point));
        }
    }
    areas
}

impl<'a> Device<'a> for Observer {
    fn draw_glyph_run(&mut self, run: &GlyphRun<'_, 'a>, props: DrawProps<'a>, mode: &DrawMode) {
        let Some(instruction) = self.instruction() else {
            return;
        };
        let place = |glyph: &PositionedGlyph<'a>| {
            let transform = props.transform * glyph.transform();
            let advance = advance_of(glyph);
            let origin = transform * Point::ORIGIN;
            (transform, origin, transform * Point::new(advance, 0.0))
        };
        if self.is_figure.get(instruction).copied().unwrap_or(false) {
            let mut area: Option<Rect> = None;
            for glyph in run.glyphs() {
                let (transform, origin, end) = place(glyph);
                let top = transform * Point::new(0.0, 700.0);
                let letter = Rect::from_points(origin, end).union_pt(top);
                area = Some(area.map_or(letter, |area| area.union(letter)));
            }
            let clip = self.clip();
            let area = area.map(|area| area.intersect(clip));
            let letters = run.glyphs().iter().map(|glyph| text_of(glyph));
            let letters = letters
                .filter(|text| text.chars().any(char::is_alphabetic))
                .count();
            self.page.letters_in_figures.extend(
                area.filter(|area| area.width() > 0.0 && area.height() > 0.0)
                    .map(|area| LettersInFigure { area, letters }),
            );
            return;
        }
        // Text that is filled and has an outline is told twice.
        if self.shown.0 == instruction && self.shown.1 > 0 && matches!(mode, DrawMode::Stroke(_)) {
            return;
        }
        let font = self.fonts_used.get(instruction).copied().unwrap_or(0);
        let colour = match &props.paint {
            Paint::Color(colour) => {
                let [red, green, blue, _] = colour.to_rgba().to_rgba8();
                [red, green, blue]
            }
            Paint::Pattern(_) => [0, 0, 0],
        };
        self.shown = (instruction, run.glyphs().len());
        for glyph in run.glyphs() {
            let (transform, origin, end) = place(glyph);
            let up = transform * Point::new(0.0, 1000.0) - origin;
            let size = up.hypot();
            let (top, bottom) = if self.page.fonts[font].is_for_formulas {
                ink_of(glyph, transform)
            } else {
                None
            }
            .unwrap_or((origin.y - ABOVE * size, origin.y + BELOW * size));
            let is_level = (end.y - origin.y).abs() <= 0.02 * size && up.x.abs() <= 0.5 * size;
            let is_blank = shows_nothing(glyph) && !self.page.fonts[font].is_empty;
            let text = match text_of(glyph) {
                // Some programs do not say that it is a space.
                text if text.is_empty() && is_blank => " ".into(),
                text => text,
            };
            self.page.letters.push(Letter {
                text,
                instruction,
                left: origin.x,
                right: end.x,
                advance: advance_of(glyph),
                baseline: origin.y,
                top,
                bottom,
                size,
                font,
                colour,
                is_upright: is_level
                    && up.y < 0.0
                    && end.x >= origin.x
                    && run.writing_mode() == WritingMode::Horizontal,
                is_hidden: matches!(mode, DrawMode::Invisible)
                    || self.page.fonts[font].is_empty
                    || shows_nothing(glyph),
                is_recognised: false,
                transform,
                code: glyph.char_code(),
                code_length: 1,
            });
        }
    }

    fn draw_path(&mut self, path: &BezPath, props: DrawProps<'a>, mode: &DrawMode) {
        let kind = match mode {
            DrawMode::Stroke(_) => DrawingKind::Lines,
            _ => DrawingKind::Filled,
        };
        let path = props.transform * path.clone();
        self.add_drawing(kind, path.bounding_box());
        if let (DrawingKind::Filled, Some(instruction)) = (kind, self.instruction()) {
            let areas = areas_of_pieces(&path);
            if areas.len() > 1 && !self.is_figure.get(instruction).copied().unwrap_or(false) {
                self.pieces.push((instruction, areas));
            }
        }
    }

    fn draw_image(&mut self, image: Image<'a, '_>, props: ImageDrawProps<'a>) {
        let (width, height) = (f64::from(image.width()), f64::from(image.height()));
        let area = props
            .transform
            .transform_rect_bbox(Rect::new(0.0, 0.0, width, height));
        self.add_drawing(DrawingKind::Picture, area);
    }

    fn push_clip_path(&mut self, path: &ClipPath) {
        let inner = self.clip().intersect(path.path.bounding_box());
        self.clips.push(inner);
    }

    fn pop_clip(&mut self) {
        if self.clips.len() > 1 {
            self.clips.pop();
        }
    }

    fn push_transparency_group(
        &mut self,
        _: f32,
        _: Option<SoftMask<'a>>,
        _: BlendMode,
        _: bool,
        _: bool,
    ) {
    }

    fn pop_transparency_group(&mut self) {}

    fn begin_marked_content(&mut self, name: &[u8], _: Option<&Dict<'_>>) {
        self.marks.push(number_in_mark(name));
    }

    fn end_marked_content(&mut self) {
        self.marks.pop();
    }
}

fn advance_of(glyph: &Glyph<'_>) -> f64 {
    let advance = match glyph {
        Glyph::Outline(glyph) => glyph.advance_width(),
        Glyph::Type3(glyph) => glyph.advance_width(),
    };
    f64::from(advance.unwrap_or(500.0))
}

/// How high the letters of a font usually reach and how low, as a share of their size.
const ABOVE: f64 = 0.74;
const BELOW: f64 = 0.22;

/// The upper and the lower end of what is seen of it.
fn ink_of(glyph: &Glyph<'_>, transform: Affine) -> Option<(f64, f64)> {
    let Glyph::Outline(glyph) = glyph else {
        return None;
    };
    let ink = (transform * glyph.outline()).bounding_box();
    (ink.height() > 0.0).then_some((ink.y0, ink.y1))
}

/// Some programs draw the letters as shapes and lay text in a font without shapes over them.
fn shows_nothing(glyph: &Glyph<'_>) -> bool {
    match glyph {
        Glyph::Outline(glyph) => glyph.outline().elements().is_empty(),
        Glyph::Type3(_) => false,
    }
}

fn text_of(glyph: &Glyph<'_>) -> String {
    let text = match glyph.as_unicode() {
        Some(BfString::Char(letter)) => letter.to_string(),
        Some(BfString::String(letters)) => letters,
        None => String::new(),
    };
    // Letters for which a font has only a private number say nothing to anyone else.
    let is_known = |letter: &char| {
        !letter.is_control() && !matches!(*letter, '\u{e000}'..='\u{f8ff}' | '\u{fffd}')
    };
    text.chars().filter(is_known).collect()
}
