use std::path::Path;

use file_formats::{FoundPart, LayoutKind};
use rten::{Model, ModelOptions};
use rten_tensor::NdTensor;
use rten_tensor::prelude::*;

use crate::{Picture, Problem};

/// The model looks at pictures of so many pixels each way, whatever the shape of the page.
const SIDE: usize = 800;

/// Below it the model itself does not count what it found.
const SURE_ENOUGH: f32 = 0.5;

/// What the model says about a part: the number of its kind, how sure it is, and four corners.
const COLUMNS: usize = 10;

/// The kinds of PP-DocLayoutV4 in its order.
const KINDS: [LayoutKind; 25] = [
    LayoutKind::Text,           // abstract
    LayoutKind::Texts,          // algorithm
    LayoutKind::Text,           // aside_text
    LayoutKind::Figure,         // chart
    LayoutKind::Texts,          // content
    LayoutKind::Formula,        // display_formula
    LayoutKind::Title,          // doc_title
    LayoutKind::Text,           // figure_title, which is a caption
    LayoutKind::Text,           // footer
    LayoutKind::Figure,         // footer_image
    LayoutKind::Text,           // footnote
    LayoutKind::Formula,        // formula_number
    LayoutKind::Text,           // header
    LayoutKind::Figure,         // header_image
    LayoutKind::Figure,         // image
    LayoutKind::FormulaInWords, // inline_formula
    LayoutKind::Text,           // number, which is that of the page
    LayoutKind::Title,          // paragraph_title
    LayoutKind::Texts,          // reference
    LayoutKind::Text,           // reference_content
    LayoutKind::Figure,         // seal
    LayoutKind::Table,          // table
    LayoutKind::Text,           // text
    LayoutKind::Text,           // vertical_text
    LayoutKind::Text,           // vision_footnote
];

/// Finds the parts of a page: its paragraphs, headings, figures, tables and formulas.
pub struct LayoutFinder(Model);

impl LayoutFinder {
    /// `models` is the folder that `make_text_models.py` has made.
    pub fn load(models: &Path) -> Result<Self, Problem> {
        let model = ModelOptions::with_all_ops().load_file(models.join("layout.onnx"));
        model.map(Self).map_err(|_| Problem::Models)
    }

    pub fn find(&self, picture: &Picture) -> Result<Vec<FoundPart>, Problem> {
        let mut colours = picture.for_model(&picture.whole(), SIDE, SIDE, |_, share| share);
        // Unlike the models that read text, this one has learned with red as the first colour.
        let (blue, others) = colours.split_at_mut(SIDE * SIDE);
        blue.swap_with_slice(&mut others[SIDE * SIDE..]);
        let page = NdTensor::from_data([1, 3, SIDE, SIDE], colours);
        let size = NdTensor::from_data([1, 2], vec![SIDE as f32; 2]);
        let scale = NdTensor::from_data([1, 2], vec![1.0_f32; 2]);
        let input = |name: &str| self.0.node_id(name).map_err(|_| Problem::Models);
        let inputs = vec![
            (input("image")?, page.view().into()),
            (input("im_shape")?, size.view().into()),
            (input("scale_factor")?, scale.view().into()),
        ];
        let output = *self.0.output_ids().first().ok_or(Problem::Models)?;
        let [said] = self.0.run_n(inputs, [output], None)?;
        let said: NdTensor<f32, 2> = said.try_into()?;
        if said.size(1) != COLUMNS {
            return Err(Problem::Models);
        }
        let parts = (0..said.size(0)).filter_map(|row| {
            let row: [f32; COLUMNS] = std::array::from_fn(|column| said[[row, column]]);
            found(row)
        });
        Ok(parts.collect())
    }
}

/// `None` for what the model is not sure of.
fn found([kind, sureness, corners @ ..]: [f32; COLUMNS]) -> Option<FoundPart> {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a small whole number"
    )]
    let kind = *KINDS.get(kind.max(0.0) as usize)?;
    let (corners, _) = corners.as_chunks::<2>();
    let least = |way: usize| {
        corners
            .iter()
            .map(|corner| corner[way])
            .fold(f32::MAX, f32::min)
    };
    let most = |way: usize| {
        corners
            .iter()
            .map(|corner| corner[way])
            .fold(f32::MIN, f32::max)
    };
    let share = |place: f32| f64::from(place / SIDE as f32).clamp(0.0, 1.0);
    (sureness >= SURE_ENOUGH).then(|| FoundPart {
        kind,
        sureness: f64::from(sureness),
        left: share(least(0)),
        top: share(least(1)),
        right: share(most(0)),
        bottom: share(most(1)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_model_says_becomes_shares_of_the_page() {
        let part = found([
            21.0, 0.75, 80.0, -4.0, 400.0, -3.0, 400.0, 804.0, 81.0, 803.0,
        ])
        .unwrap();
        let expected = FoundPart {
            kind: LayoutKind::Table,
            sureness: 0.75,
            left: 0.1_f32.into(),
            top: 0.0,
            right: 0.5,
            bottom: 1.0,
        };
        assert_eq!(part, expected);
    }

    #[test]
    fn what_it_is_not_sure_of_or_does_not_know_is_left_out() {
        let whole = |kind: f32, sureness: f32| {
            found([
                kind, sureness, 0.0, 0.0, 800.0, 0.0, 800.0, 800.0, 0.0, 800.0,
            ])
        };
        assert!(whole(22.0, 0.5).is_some());
        assert_eq!(whole(22.0, 0.49), None);
        assert_eq!(whole(25.0, 0.9), None);
    }
}
