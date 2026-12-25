//! The translating step, with a translator that stands in for a model.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use document_model::{MarkProblem, MarkedText, check_marks};
use document_steps::{DOCUMENT_TEXT, document_text, texts_to_translate, units_to_translate};
use flows::{
    AllowedValues, DataKind, IStep, SettingDeclaration, SettingKind, SettingValue, StepError,
    StepFailure, StepFuture, StepInfo, StepInput, StepResults, StepSettingsError, StepType, Unit,
};
use stand_in_translators::StandInTranslator;

pub(crate) const STAND_IN_TRANSLATE: &str = "translate with a stand-in";

/// The setting that names the stand-in.
pub(crate) const STAND_IN: &str = "standIn";

/// The stand-ins by name. The first gives every text back; the second behaves well; the others do not.
pub const STAND_INS: [&str; 9] = [
    "unchanged",
    "well-behaved",
    "drops-marks",
    "doubles-marks",
    "swaps-marks",
    "invents-marks",
    "adds-special-characters",
    "adds-line-breaks",
    "says-nothing",
];

fn named(name: &str) -> Option<StandInTranslator> {
    let in_order = [StandInTranslator::Unchanged, StandInTranslator::WellBehaved]
        .into_iter()
        .chain(StandInTranslator::MISBEHAVING);
    STAND_INS
        .into_iter()
        .zip(in_order)
        .find(|(known, _)| *known == name)
        .map(|(_, translator)| translator)
}

/// How much is asked of the step at once. It changes nothing that is saved, so it is no setting.
#[derive(Clone, Copy)]
pub(crate) struct Load {
    pub(crate) requests_at_once: usize,
    pub(crate) units_per_request: usize,
}

pub(crate) fn stand_in_step(load: Load) -> StepType {
    StepType::new(
        STAND_IN_TRANSLATE,
        "Translate with a stand-in",
        "Puts a stand-in's text in place of each text, to try the rest without a model.",
        move |settings| {
            let name = settings.text(STAND_IN).unwrap_or_default();
            let translator =
                named(name).ok_or_else(|| StepSettingsError::new("there is no such stand-in"))?;
            Ok(Box::new(Translate {
                translator,
                made_by: format!("stand-in {name}"),
                load,
                texts: Mutex::default(),
            }) as Box<dyn IStep>)
        },
    )
    .takes([DOCUMENT_TEXT])
    .gives([DataKind::TRANSLATED_TEXT])
    .settings([
        SettingDeclaration::new(STAND_IN, "Stand-in", SettingKind::Text)
            .allowed(AllowedValues::OneOf(
                STAND_INS.into_iter().map(SettingValue::from).collect(),
            ))
            .required(),
    ])
}

/// Each text by its id, with its position, which varies what a misbehaving stand-in does.
type Texts = HashMap<String, (u64, MarkedText)>;

/// How many translations of a text are asked for before it is left as it was.
const ASKS: u64 = 3;

/// The first translation that holds all the marks of its original. Without one, the first that loses only
/// formatting, which a file can do without. Without that too, what was wrong with the last.
fn ask_until_whole(
    original: &MarkedText,
    mut ask: impl FnMut(u64) -> MarkedText,
) -> Result<MarkedText, MarkProblem> {
    let mut without_formatting = None;
    let mut wrong = MarkProblem::Unknown;
    for again in 0..ASKS {
        let translation = ask(again);
        match check_marks(original, &translation) {
            Ok(()) => return Ok(translation),
            Err(problem) if problem.loses_only_formatting() => {
                without_formatting.get_or_insert(translation);
            }
            Err(problem) => wrong = problem,
        }
    }
    without_formatting.ok_or(wrong)
}

struct Translate {
    translator: StandInTranslator,
    made_by: String,
    load: Load,
    /// Read from the document once, however many requests there are.
    texts: Mutex<Option<Arc<Texts>>>,
}

impl Translate {
    fn texts(&self, input: &StepInput) -> Result<Arc<Texts>, StepError> {
        let mut texts = self.texts.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(texts) = &*texts {
            return Ok(texts.clone());
        }
        let document = document_text(input)?;
        let read: Texts = texts_to_translate(&document)
            .zip(0..)
            .map(|((element, text), number)| (element.id.0.clone(), (number, text.clone())))
            .collect();
        Ok(texts.insert(Arc::new(read)).clone())
    }
}

impl IStep for Translate {
    fn info(&self) -> StepInfo {
        StepInfo {
            version: "2".into(),
            made_by: self.made_by.clone(),
            requests_at_once: self.load.requests_at_once,
            units_per_request: self.load.units_per_request,
            size_per_request: 4_000,
            ..StepInfo::default()
        }
    }

    fn units<'a>(&'a self, input: &'a StepInput) -> StepFuture<'a, Vec<Unit>> {
        Box::pin(async move { Ok(units_to_translate(&document_text(input)?)) })
    }

    fn check_service<'a>(&'a self, _: &'a StepInput) -> Option<StepFuture<'a, ()>> {
        None
    }

    fn perform<'a>(
        &'a self,
        units: &'a [String],
        input: &'a StepInput,
        results: &'a StepResults,
    ) -> StepFuture<'a, ()> {
        Box::pin(async move {
            let texts = self.texts(input)?;
            for unit in units {
                // As a model's answer would, so that requests run side by side.
                tokio::task::yield_now().await;
                match texts.get(unit) {
                    Some((number, text)) => {
                        // A model asked again answers otherwise; a stand-in does with another number.
                        let ask = |again| {
                            let number = number.wrapping_add(again);
                            self.translator.translate(text, number)
                        };
                        match ask_until_whole(text, ask) {
                            Ok(translation) => results.finish_value(unit, &translation)?,
                            Err(problem) => results.fail(
                                unit,
                                StepFailure::SkipUnit {
                                    reason: problem.to_string(),
                                },
                            )?,
                        }
                    }
                    None => results.fail(
                        unit,
                        StepFailure::SkipUnit {
                            reason: "The text is not in the document.".into(),
                        },
                    )?,
                }
            }
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use document_model::{Mark, MarkKind, Piece};

    use super::*;

    /// A link and a bold word.
    fn linked_and_bold() -> MarkedText {
        let pieces = vec![
            Piece::Start(Mark::new(1, MarkKind::LINK)),
            Piece::Text("docs".into()),
            Piece::End(1),
            Piece::Start(Mark::new(2, MarkKind::BOLD)),
            Piece::Text("now".into()),
            Piece::End(2),
        ];
        pieces.into()
    }

    fn without(number: u32) -> MarkedText {
        let pieces: Vec<Piece> = linked_and_bold()
            .pieces()
            .iter()
            .filter(|piece| match piece {
                Piece::Start(mark) | Piece::Single(mark) => mark.number != number,
                Piece::End(end) => *end != number,
                Piece::Text(_) => true,
            })
            .cloned()
            .collect();
        pieces.into()
    }

    #[test]
    fn another_translation_is_asked_for_until_the_marks_are_whole() {
        let original = linked_and_bold();
        let answers = |answers: [MarkedText; 3]| {
            let mut asked = 0;
            let result = ask_until_whole(&original, |again| {
                asked += 1;
                answers[again as usize].clone()
            });
            (result, asked)
        };

        assert_eq!(
            answers([without(1), original.clone(), without(1)]),
            (Ok(original.clone()), 2)
        );
        assert_eq!(
            answers([without(2), without(1), original.clone()]),
            (Ok(original.clone()), 3)
        );
        // Bold may be lost at last, a link never.
        assert_eq!(
            answers([without(1), without(2), without(1)]),
            (Ok(without(2)), 3)
        );
        assert_eq!(
            answers([without(1), without(1), without(1)]),
            (Err(MarkProblem::Broken(MarkKind::LINK)), 3)
        );
    }

    #[test]
    fn every_name_is_a_stand_in_of_its_own() {
        let translators: Vec<_> = STAND_INS.into_iter().filter_map(named).collect();

        assert_eq!(translators.len(), STAND_INS.len());
        for (at, translator) in translators.iter().enumerate() {
            assert!(
                !translators[at + 1..].contains(translator),
                "{translator:?}"
            );
        }
        assert_eq!(named("drops-marks"), Some(StandInTranslator::DropsMarks));
        assert_eq!(named("says-nothing"), Some(StandInTranslator::SaysNothing));
        assert_eq!(named("quietly"), None);
    }
}
