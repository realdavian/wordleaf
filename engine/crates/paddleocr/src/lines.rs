//! Finds the lines of text in a picture. The model says for each pixel how likely it is that text is there.

use rten::Model;
use rten_imageproc::{
    BoundingRect, Point, PointF, RetrievalMode, RotatedRect, Vec2, convex_hull, find_contours,
};
use rten_tensor::prelude::*;
use rten_tensor::{NdTensor, NdTensorView};

use crate::Problem;
use crate::picture::{Part, Picture};

/// A larger picture is looked at in this size. The letters of a page are large enough in it to be found.
const LONGEST_SIDE: f32 = 1600.0;
/// The model takes sides that are multiples of this.
const STEP: f32 = 32.0;

/// The mean colours and their spread in the pictures that the model has learned from.
const MEANS: [f32; 3] = [0.485, 0.456, 0.406];
const SPREADS: [f32; 3] = [0.229, 0.224, 0.225];

/// What is as likely as this belongs to a line, and a line has to be as likely as that on the whole. These, and by how
/// much a line is larger than what the model marks, come with the model.
const LIKELY_PIXEL: f32 = 0.2;
const LIKELY_LINE: f32 = 0.45;
const LARGER: f32 = 1.4;
/// In pixels of what the model marks.
const SMALLEST: f32 = 3.0;

pub(crate) struct LineFinder(pub(crate) Model);

impl LineFinder {
    pub(crate) fn find(&self, picture: &Picture) -> Result<Vec<Part>, Problem> {
        let (width, height) = (picture.width as f32, picture.height as f32);
        let scale = (LONGEST_SIDE / width.max(height)).min(1.0);
        let side = |length: f32| ((length * scale / STEP).round().max(1.0) * STEP) as usize;
        let size = [side(height), side(width)];
        let colours = picture.for_model(&picture.whole(), size[1], size[0], |colour, share| {
            (share - MEANS[colour]) / SPREADS[colour]
        });
        let input = NdTensor::from_data([1, 3, size[0], size[1]], colours);
        let output = self.0.run_one(input.view().into(), None)?;
        let likely: NdTensor<f32, 4> = output.try_into()?;
        let likely = likely.slice((0, 0));
        let (across, down) = (width / size[1] as f32, height / size[0] as f32);
        let lines = lines_in(likely).into_iter().map(|line| {
            let line = line.orient_towards(Vec2::from_yx(1.0, 0.0));
            Part(line.corners().map(|corner| {
                [
                    (corner.x * across).clamp(0.0, width),
                    (corner.y * down).clamp(0.0, height),
                ]
            }))
        });
        Ok(lines.collect())
    }
}

fn lines_in(likely: NdTensorView<f32, 2>) -> Vec<RotatedRect> {
    let marked = likely.map(|&likely| likely > LIKELY_PIXEL);
    let found = find_contours(marked.view(), RetrievalMode::External);
    let lines = found.iter().filter_map(|edge| {
        let edge: Vec<PointF> = edge.iter().map(|point| point.to_f32()).collect();
        // The edge goes through the middle of its pixels.
        let line = smallest_around(&edge)?.expanded(1.0, 1.0);
        let is_line = line.width().min(line.height()) >= SMALLEST
            && mean_within(&line, likely) >= LIKELY_LINE;
        // The model marks lines smaller than they are, so that they stay apart.
        let beside = LARGER * line.area() / (2.0 * (line.width() + line.height()));
        is_line.then(|| line.expanded(2.0 * beside, 2.0 * beside))
    });
    lines.collect()
}

/// The smallest rectangle around the points, at any angle. The one of `rten-imageproc` takes all points to be on one
/// side of each edge of their hull. Rounding puts some on the other side in a long line, which is then found almost
/// without height.
fn smallest_around(points: &[PointF]) -> Option<RotatedRect> {
    let hull = convex_hull(points);
    let edges = hull.iter().zip(hull.iter().cycle().skip(1));
    let around = edges.filter_map(|(start, end)| {
        let along = start.vec_to(*end);
        if along.length() == 0.0 {
            return None;
        }
        let along = along.normalized();
        let up = along.perpendicular();
        let reach = |direction: Vec2| {
            hull.iter()
                .map(|point| direction.dot(start.vec_to(*point)))
                .fold((f32::MAX, f32::MIN), |(least, most), place| {
                    (least.min(place), most.max(place))
                })
        };
        let ((left, right), (lower, upper)) = (reach(along), reach(up));
        let middle = start.to_vec() + along * (0.5 * (left + right)) + up * (0.5 * (lower + upper));
        let centre = PointF::from_yx(middle.y, middle.x);
        Some(RotatedRect::new(centre, up, right - left, upper - lower))
    });
    around.min_by(|one, other| one.area().total_cmp(&other.area()))
}

fn mean_within(line: &RotatedRect, likely: NdTensorView<f32, 2>) -> f32 {
    let area = line.bounding_rect().integral_bounding_rect();
    let [height, width] = likely.shape();
    let within = |start: i32, end: i32, length: usize| {
        let place = |place: i32| usize::try_from(place).unwrap_or(0).min(length);
        place(start)..place(end + 1)
    };
    let (mut sum, mut count) = (0.0, 0.0);
    for y in within(area.top(), area.bottom(), height) {
        for x in within(area.left(), area.right(), width) {
            if line.contains(Point::from_yx(y as f32, x as f32)) {
                sum += likely[[y, x]];
                count += 1.0;
            }
        }
    }
    if count > 0.0 { sum / count } else { 0.0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_line_that_is_almost_level_keeps_its_height() {
        let mut likely = NdTensor::<f32, 2>::zeros([60, 1200]);
        for x in 20..1180 {
            // It rises by a pixel now and then, as the lines of a page that lay a little crooked do.
            let rise = x / 230;
            for y in 30..42 {
                likely[[y - rise, x]] = 0.9;
            }
        }
        let lines = lines_in(likely.view());
        assert_eq!(lines.len(), 1);
        assert!(
            lines[0].width() > 1160.0 && lines[0].height() > 20.0,
            "{lines:?}"
        );
    }

    /// Two marked lines, one of them faint, and a speck.
    #[test]
    fn a_line_is_found_larger_than_it_is_marked() {
        let mut likely = NdTensor::<f32, 2>::zeros([100, 200]);
        for x in 20..180 {
            for y in 20..30 {
                likely[[y, x]] = 0.9;
            }
            for y in 60..70 {
                likely[[y, x]] = 0.3;
            }
        }
        likely[[90, 90]] = 1.0;
        let lines = lines_in(likely.view());
        assert_eq!(lines.len(), 1);
        let line = lines[0].bounding_rect();
        assert!(line.left() < 15.0 && line.right() > 185.0, "{line:?}");
        assert!(line.top() < 16.0 && line.top() > 10.0, "{line:?}");
        assert!(line.bottom() > 34.0 && line.bottom() < 40.0, "{line:?}");
    }
}
