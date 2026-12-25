//! One small translation, to find out whether a model works.

use flows::StepError;

use crate::numbered_group;
use crate::profile::TextAsked;
use crate::{Answer, ITranslationEngine, Language, ModelProfile, Refused};

/// What is asked to find out whether a model is working.
const SMALL_TEXT: &str = "Good morning.";

/// Has the model translate a few words and gives what came back, or `None` when that is no translation.
pub async fn small_translation(
    engine: &dyn ITranslationEngine,
    profile: &ModelProfile,
    into: Language,
) -> Result<Result<Option<String>, Refused>, StepError> {
    let asked = TextAsked {
        text: SMALL_TEXT,
        terms: &[],
    };
    let prompts: Vec<String> = profile
        .prompts(&[asked], into, false)
        .into_iter()
        .map(|prompt| prompt.words)
        .collect();
    let mut said: Result<Option<String>, Refused> = Ok(None);
    let mut deliver = |_, answer: Result<Answer, Refused>| {
        said = answer.map(|answer| {
            let text = if profile.asks_together() {
                let texts = numbered_group::read(&answer.text, 1, answer.ended);
                texts.first().copied().flatten().map(str::to_owned)
            } else {
                Some(answer.text.trim().to_owned())
            };
            text.filter(|text| !text.is_empty())
        });
        Ok(())
    };
    engine.answer(&prompts, &mut deliver).await?;
    Ok(said)
}
