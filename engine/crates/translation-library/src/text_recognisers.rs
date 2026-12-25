//! What reads text in pictures on this computer, and which of it reads a file.

use std::path::PathBuf;
use std::sync::Arc;

use page_pictures::{ITextRecogniser, RecognitionProgram};

use crate::answers::TextRecogniser;

/// All there are, the one that is used without a choice first.
pub(crate) struct TextRecognisers(Vec<Arc<dyn ITextRecogniser>>);

impl TextRecognisers {
    pub(crate) fn of_programs(programs: Vec<PathBuf>) -> Self {
        let recognisers = programs
            .into_iter()
            .map(|program| Arc::new(RecognitionProgram::new(program)) as Arc<dyn ITextRecogniser>);
        Self(recognisers.collect())
    }

    pub(crate) fn all(&self) -> &[Arc<dyn ITextRecogniser>] {
        &self.0
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(crate) fn describe(&self) -> Vec<TextRecogniser> {
        let described = self.0.iter().map(|recogniser| TextRecogniser {
            id: recogniser.name(),
            name: recogniser.title(),
        });
        described.collect()
    }

    /// The one the user has chosen, or the first.
    pub(crate) fn chosen(&self, choice: Option<&str>) -> Option<&dyn ITextRecogniser> {
        let chosen = self
            .0
            .iter()
            .find(|one| Some(one.name().as_str()) == choice);
        chosen.or(self.0.first()).map(AsRef::as_ref)
    }

    /// What reads a file in this language: the chosen one if it can, or else another that does. All are on this
    /// computer, so nothing goes where the user has not sent it.
    pub(crate) fn for_language(
        &self,
        choice: Option<&str>,
        language: &str,
    ) -> Option<&dyn ITextRecogniser> {
        let chosen = self.chosen(choice)?;
        if chosen.reads(language) {
            return Some(chosen);
        }
        let another = self.0.iter().find(|one| one.reads(language));
        Some(another.map_or(chosen, AsRef::as_ref))
    }
}

#[cfg(test)]
mod tests {
    use file_formats::FoundLine;
    use flows::StepFuture;

    use super::*;

    struct Reads(&'static str, &'static [&'static str]);

    impl ITextRecogniser for Reads {
        fn name(&self) -> String {
            self.0.into()
        }

        fn title(&self) -> String {
            self.0.to_uppercase()
        }

        fn reads(&self, language: &str) -> bool {
            self.1.contains(&language)
        }

        fn pages_at_once(&self) -> usize {
            1
        }

        fn sends_off_the_computer(&self) -> Option<String> {
            None
        }

        fn recognise<'a>(
            &'a self,
            _: &'a [PathBuf],
            _: &'a str,
        ) -> StepFuture<'a, Vec<Vec<FoundLine>>> {
            Box::pin(async { Ok(Vec::new()) })
        }
    }

    #[test]
    fn the_chosen_one_reads_what_it_can_and_another_the_rest() {
        let both = TextRecognisers(vec![
            Arc::new(Reads("one", &["en", "vi"])),
            Arc::new(Reads("two", &["en", "el"])),
        ]);
        let named = |choice, language| both.for_language(choice, language).unwrap().name();
        assert_eq!(named(None, "en"), "one");
        assert_eq!(named(Some("two"), "en"), "two");
        assert_eq!(named(None, "el"), "two");
        assert_eq!(named(Some("two"), "vi"), "one");
        // Neither reads it; the chosen one says so.
        assert_eq!(named(Some("two"), "tlh"), "two");
        // It is not there any more.
        assert_eq!(named(Some("three"), "en"), "one");
        assert!(
            TextRecognisers(Vec::new())
                .for_language(None, "en")
                .is_none()
        );
    }
}
