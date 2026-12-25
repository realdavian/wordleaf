//! The step that translates the texts of a document with a model.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use document_model::MarkedText;
use document_steps::{
    DOCUMENT_TEXT, Translated, document_text, texts_to_translate, units_to_translate,
};
use flows::{
    DataKind, IStep, SettingDeclaration, SettingKind, StepError, StepFailure, StepFuture, StepInfo,
    StepInput, StepResults, StepSettingsError, StepType, StopCause, Unit,
};

use crate::answer_check::{Findings, Languages, findings};
use crate::division::{divided, joined};
use crate::glossary::{Term, TermSearch};
use crate::profile::TextAsked;
use crate::trying::small_translation;
use crate::{
    Answer, Ended, Glossary, ITranslationEngine, Language, ModelProfile, Refused, Tagged,
    numbered_group, tagged,
};

pub const TRANSLATE: &str = "translate";

/// The setting that names the model, so that a job says what it is translated with.
pub const MODEL: &str = "model";

/// The setting with the user's own words for terms, as [`Glossary::as_setting`] writes it.
pub const GLOSSARY: &str = "glossary";

/// The step for jobs that all use the same model.
pub fn translate_step(engine: Arc<dyn ITranslationEngine>, profile: ModelProfile) -> StepType {
    translate_step_with(move |name| {
        (engine.name() == name).then(|| (engine.clone(), profile.clone()))
    })
}

/// A model, and how it is asked.
pub type Model = (Arc<dyn ITranslationEngine>, ModelProfile);

/// The step for jobs that each name a model of their own, which `find` finds.
pub fn translate_step_with(
    find: impl Fn(&str) -> Option<Model> + Send + Sync + 'static,
) -> StepType {
    StepType::new(
        TRANSLATE,
        "Translate",
        "Translates each text with a model and checks what comes back.",
        move |settings| {
            let model = settings.text(MODEL).and_then(&find);
            let (engine, profile) = model.ok_or_else(|| {
                StepSettingsError::new("the model it names is not the one that is set up")
            })?;
            let glossary = Glossary::of_setting(settings.get(GLOSSARY)).ok_or_else(|| {
                StepSettingsError::new("its glossary has something else than words")
            })?;
            Ok(Box::new(Translate {
                engine,
                profile,
                glossary,
                of_document: Mutex::default(),
            }) as Box<dyn IStep>)
        },
    )
    .takes([DOCUMENT_TEXT])
    .gives([DataKind::TRANSLATED_TEXT])
    .settings([
        SettingDeclaration::new(MODEL, "Model", SettingKind::Text)
            .required()
            .can_change_for_the_rest(),
        SettingDeclaration::new(GLOSSARY, "Glossary", SettingKind::Table),
    ])
}

/// What is found out once, however many requests there are.
struct OfDocument {
    /// The texts by their units.
    texts: HashMap<String, MarkedText>,
    terms: TermSearch,
}

struct Translate {
    engine: Arc<dyn ITranslationEngine>,
    profile: ModelProfile,
    glossary: Glossary,
    of_document: Mutex<Option<Arc<OfDocument>>>,
}

/// One text on its way, in parts if it is long.
struct Asked<'a> {
    unit: &'a str,
    parts: Vec<Part<'a>>,
}

struct Part<'a> {
    original: MarkedText,
    tagged: Tagged,
    terms: Vec<&'a Term>,
    best: Option<(Findings, MarkedText)>,
    /// Nothing more is asked for it.
    is_settled: bool,
}

impl Part<'_> {
    /// Keeps the better of this translation and an earlier one.
    fn consider(&mut self, translation: &str, ended: Ended, languages: Languages) {
        let translation = self.tagged.read(translation.trim());
        let findings = findings(&self.original, &translation, ended, languages, &self.terms);
        self.keep_if_better(findings, translation);
    }

    fn keep_if_better(&mut self, findings: Findings, translation: MarkedText) {
        let is_better = |(best, _): &(Findings, MarkedText)| findings.is_better_than(best);
        if self.best.as_ref().is_none_or(is_better) {
            self.best = Some((findings, translation));
        }
    }

    fn is_good(&self) -> bool {
        matches!(&self.best, Some((findings, _)) if findings.is_good())
    }
}

impl Asked<'_> {
    /// Hands over what was found best, or why nothing is.
    fn hand_over(
        &mut self,
        results: &StepResults,
        languages: Languages,
        is_from_a_group: bool,
    ) -> Result<(), StepError> {
        let mut doubts: Vec<String> = Vec::new();
        let mut translations = Vec::with_capacity(self.parts.len());
        for part in &mut self.parts {
            let unusable = match part.best.take() {
                None => "The model gave no translation, so the original is kept.".into(),
                Some((findings, translation)) => match findings.unusable {
                    Some(reason) => reason,
                    None => {
                        for doubt in findings.doubts {
                            if !doubts.contains(&doubt) {
                                doubts.push(doubt);
                            }
                        }
                        translations.push(translation);
                        continue;
                    }
                },
            };
            // By itself a text may go better than in a group. A small model gives the same answer again.
            let failure = if is_from_a_group {
                StepFailure::UnusableAnswer { reason: unusable }
            } else {
                StepFailure::SkipUnit { reason: unusable }
            };
            return results.fail(self.unit, failure);
        }
        let text = joined(translations, languages.into.puts_spaces_between_sentences());
        results.finish_value(self.unit, &Translated::new(text, doubts))
    }
}

impl Translate {
    fn of_document(&self, input: &StepInput) -> Result<Arc<OfDocument>, StepError> {
        let mut known = self
            .of_document
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(known) = &*known {
            return Ok(known.clone());
        }
        let texts = texts_to_translate(&document_text(input)?)
            .map(|(element, text)| (element.id.0.clone(), text.clone()))
            .collect();
        let terms = TermSearch::new(&self.glossary, Language::of(&input.source_language));
        Ok(known.insert(Arc::new(OfDocument { texts, terms })).clone())
    }

    fn parts<'a>(&self, text: &MarkedText, terms: &'a TermSearch) -> Vec<Part<'a>> {
        divided(text, self.profile.longest_text, |text| {
            self.profile.size_of(text)
        })
        .into_iter()
        .map(|original| Part {
            tagged: tagged(&original),
            terms: terms.terms_in(&original.plain_text()),
            original,
            best: None,
            is_settled: false,
        })
        .collect()
    }

    /// Asks for each part that is not settled, once. A good translation is handed over at once; the rest is handed
    /// over at the second try.
    async fn ask(
        &self,
        asked: &mut [Asked<'_>],
        languages: Languages,
        results: &StepResults,
        is_second_try: bool,
    ) -> Result<(), StepError> {
        // Where each part stands: its text, and its place there.
        let mut places = Vec::new();
        let mut texts = Vec::new();
        for (text, asked) in asked.iter().enumerate() {
            for (place, part) in asked.parts.iter().enumerate() {
                if !part.is_settled {
                    places.push((text, place));
                    texts.push(TextAsked {
                        text: part.tagged.text.trim(),
                        terms: &part.terms,
                    });
                }
            }
        }
        let prompts = self.profile.prompts(&texts, languages.into, is_second_try);
        let (prompts, groups): (Vec<_>, Vec<_>) = prompts
            .into_iter()
            .map(|prompt| (prompt.words, prompt.texts))
            .unzip();
        let together = self.profile.asks_together();
        let mut settle = |(text, place): (usize, usize), take: &dyn Fn(&mut Part)| {
            let asked: &mut Asked = &mut asked[text];
            let part = &mut asked.parts[place];
            take(part);
            part.is_settled = is_second_try || part.is_good();
            if asked.parts.iter().all(|part| part.is_settled) {
                asked.hand_over(results, languages, together)?;
            }
            Ok(())
        };
        let mut deliver = |number: usize, answer: Result<Answer, Refused>| {
            let Some(group) = groups.get(number) else {
                return Ok(());
            };
            let places = &places[group.clone()];
            if together {
                let answer = answer.map_err(|Refused(reason)| StepFailure::SkipUnit { reason })?;
                let translations = numbered_group::read(&answer.text, places.len(), answer.ended);
                let mut result = Ok(());
                for (&place, translation) in places.iter().zip(translations) {
                    let settled = settle(place, &|part| {
                        if let Some(translation) = translation {
                            part.consider(translation, Ended::Finished, languages);
                        }
                    });
                    // While the job is being paused the rest is still saved: it is paid for.
                    result = result.and(settled);
                }
                return result;
            }
            places.iter().try_for_each(|&place| {
                settle(place, &|part| match &answer {
                    Ok(answer) => part.consider(&answer.text, answer.ended, languages),
                    Err(Refused(why)) => {
                        part.keep_if_better(Findings::unusable(why), MarkedText::default());
                    }
                })
            })
        };
        self.engine.answer(&prompts, &mut deliver).await
    }

    fn languages_of(&self, input: &StepInput) -> Result<Languages, StepError> {
        let into = self.profile.languages.find(&input.target_language);
        let into = into.ok_or_else(|| StepFailure::StopJob {
            cause: StopCause::NeedsAttention,
            why: format!(
                "The model cannot translate into \"{}\".",
                input.target_language
            ),
        })?;
        Ok(Languages {
            from: Language::of(&input.source_language),
            into,
        })
    }
}

impl IStep for Translate {
    fn info(&self) -> StepInfo {
        let sends_off_the_computer = self.engine.sends_off_the_computer();
        StepInfo {
            version: "1".into(),
            made_by: format!(
                "{}, {} wording {}",
                self.engine.name(),
                self.profile.name,
                self.profile.wording_version
            ),
            requests_at_once: self.profile.requests_at_once,
            units_per_request: self.profile.texts_at_once,
            size_per_request: self.profile.size_at_once,
            redoing_is_costly: sends_off_the_computer.is_some(),
            sends_off_the_computer,
            ..StepInfo::default()
        }
    }

    fn units<'a>(&'a self, input: &'a StepInput) -> StepFuture<'a, Vec<Unit>> {
        Box::pin(async move {
            let document = document_text(input)?;
            let units = units_to_translate(&document);
            let texts = texts_to_translate(&document);
            Ok(units
                .into_iter()
                .zip(texts)
                .map(|(unit, (_, text))| {
                    if self.profile.asks_together() {
                        return unit.size(self.profile.size_of(&text.plain_text()));
                    }
                    // Each text has a prompt of its own, so texts of different parts may well go together.
                    unit.section(0)
                })
                .collect())
        })
    }

    fn check_service<'a>(&'a self, input: &'a StepInput) -> Option<StepFuture<'a, ()>> {
        Some(Box::pin(async move {
            let into = self.languages_of(input)?.into;
            let said = small_translation(&*self.engine, &self.profile, into).await?;
            match said {
                Err(Refused(reason)) => Err(StepFailure::SkipUnit { reason }.into()),
                Ok(_) => Ok(()),
            }
        }))
    }

    fn perform<'a>(
        &'a self,
        units: &'a [String],
        input: &'a StepInput,
        results: &'a StepResults,
    ) -> StepFuture<'a, ()> {
        Box::pin(async move {
            let languages = self.languages_of(input)?;
            let document = self.of_document(input)?;
            let mut asked = Vec::with_capacity(units.len());
            for unit in units {
                match document.texts.get(unit) {
                    Some(text) => asked.push(Asked {
                        unit,
                        parts: self.parts(text, &document.terms),
                    }),
                    None => results.fail(
                        unit,
                        StepFailure::SkipUnit {
                            reason: "The text is not in the document.".into(),
                        },
                    )?,
                }
            }
            self.ask(&mut asked, languages, results, false).await?;
            asked.retain(|asked| asked.parts.iter().any(|part| !part.is_settled));
            if asked.is_empty() {
                return Ok(());
            }
            self.ask(&mut asked, languages, results, true).await
        })
    }
}
