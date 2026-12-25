//! The step that reads the words of the pages that are pictures, before the document is read.

use std::path::PathBuf;
use std::sync::Arc;

use document_model::PageBox;
use document_steps::{FILE_TYPE, RECOGNISED_PAGES, page_of_unit, unit_of_page};
use file_formats::{
    FileProblem, FoundLine, IPagePictures, LineOnPage, PagePicture, RecognisedPage,
};
use flows::{
    DataKind, IStep, SettingDeclaration, SettingKind, StepError, StepFuture, StepInfo, StepInput,
    StepResults, StepSettingsError, StepType, Unit,
};

use crate::ITextRecogniser;
use crate::page_source::{PageSource, beside, write_pictures};

pub const RECOGNISE_PAGES: &str = "recognise pages";

/// The setting that names what reads the pictures, so that a job says it.
pub const RECOGNISER: &str = "recogniser";

/// Raised when what is found out about a page changes.
const VERSION: &str = "1";

/// The most places on a page that are looked at again, and how often what is left is.
const MOST_CLOSER_LOOKS: usize = 60;
const ROUNDS: usize = 3;

/// Reads with the one of them that a job names.
pub fn recognise_pages(recognisers: Vec<Arc<dyn ITextRecogniser>>) -> StepType {
    StepType::new(
        RECOGNISE_PAGES,
        "Read the pages that are pictures",
        "Finds the words on pages that come from a scanner.",
        move |settings| {
            let named = settings.text(RECOGNISER);
            let recogniser = recognisers
                .iter()
                .find(|recogniser| named == Some(recogniser.name().as_str()))
                .ok_or_else(|| {
                    StepSettingsError::new("what it names to read pictures with is not set up")
                })?;
            Ok(Box::new(RecognisePages {
                recogniser: recogniser.clone(),
                source: PageSource::of(settings)?,
            }) as Box<dyn IStep>)
        },
    )
    .takes([DataKind::SOURCE_FILE])
    .gives([RECOGNISED_PAGES])
    .settings([
        SettingDeclaration::new(FILE_TYPE, "File type", SettingKind::Text)
            .summary("The type of the file.")
            .required(),
        SettingDeclaration::new(RECOGNISER, "Text recognition", SettingKind::Text)
            .summary("What reads the text in the pictures.")
            .required(),
    ])
}

struct RecognisePages {
    recogniser: Arc<dyn ITextRecogniser>,
    source: PageSource,
}

impl IStep for RecognisePages {
    fn info(&self) -> StepInfo {
        StepInfo {
            version: VERSION.into(),
            made_by: self.recogniser.name(),
            requests_at_once: self.recogniser.pages_at_once(),
            sends_off_the_computer: self.recogniser.sends_off_the_computer(),
            ..StepInfo::default()
        }
    }

    fn units<'a>(&'a self, input: &'a StepInput) -> StepFuture<'a, Vec<Unit>> {
        Box::pin(async move {
            let Some(pictures) = self.source.pictures() else {
                return Ok(Vec::new());
            };
            let content = self.source.content(input)?;
            let pages = beside(move || pictures.pages_to_recognise(&content)).await?;
            Ok(pages
                .into_iter()
                .map(|page| Unit::new(unit_of_page(page)).section(page))
                .collect())
        })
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
            let pictures = self.source.pictures().ok_or(FileProblem::UnknownType)?;
            for unit in units {
                let page = page_of_unit(unit).ok_or(FileProblem::TranslationsDoNotFit)?;
                let recognised = self.recognised(page, pictures, input).await?;
                results.finish_value(unit, &recognised)?;
            }
            Ok(())
        })
    }
}

impl RecognisePages {
    /// The whole page first, then each place where words seem to be missing by itself and larger.
    async fn recognised(
        &self,
        page: u32,
        pictures: &'static dyn IPagePictures,
        input: &StepInput,
    ) -> Result<RecognisedPage, StepError> {
        let content = self.source.content(input)?;
        let picture = beside(move || pictures.picture(&content, page).map(Arc::new)).await?;
        let file = |part: usize| {
            let name = format!("page {page} part {part}.png");
            input.temporary_folder.join(name)
        };
        let found = self.found(vec![(picture.clone(), file(0))], input).await?;
        let on_page = |picture: &PagePicture, found: &[Vec<FoundLine>]| {
            found
                .iter()
                .flat_map(|lines| picture.on_page(lines))
                .collect()
        };
        let mut lines: Vec<LineOnPage> = on_page(&picture, &found);
        let measured = |lines, looked_at: Vec<PageBox>| {
            let picture = picture.clone();
            beside(move || Ok(RecognisedPage::of(&picture, lines, &looked_at)))
        };
        let mut looked_at: Vec<PageBox> = Vec::new();
        let mut recognised = measured(lines.clone(), looked_at.clone()).await?;
        // Once a line has been read, what stood too close to it to be told apart may be seen as another.
        for _ in 0..ROUNDS {
            let mut places = recognised.to_look_at(&looked_at);
            places.truncate(MOST_CLOSER_LOOKS.saturating_sub(looked_at.len()));
            if places.is_empty() {
                break;
            }
            let numbers = looked_at.len() + 1..;
            let parts: Vec<_> = places
                .iter()
                .zip(numbers)
                .map(|(place, number)| (Arc::new(picture.enlarged(place)), file(number)))
                .collect();
            looked_at.extend(places);
            let found = self.found(parts.clone(), input).await?;
            for ((part, _), found) in parts.iter().zip(found) {
                // Only level lines are looked at again.
                let found = part.on_page(&found);
                lines.extend(found.into_iter().filter(|line| line.is_level));
            }
            recognised = measured(lines.clone(), looked_at.clone()).await?;
        }
        Ok(recognised)
    }

    /// The lines in each of these pictures, which are of one page. Each is written to its file for this.
    async fn found(
        &self,
        parts: Vec<(Arc<PagePicture>, PathBuf)>,
        input: &StepInput,
    ) -> Result<Vec<Vec<FoundLine>>, StepError> {
        let files: Vec<PathBuf> = parts.iter().map(|(_, file)| file.clone()).collect();
        write_pictures(parts).await?;
        let found = self
            .recogniser
            .recognise(&files, &input.source_language)
            .await;
        for file in files {
            // The folder is emptied later at any rate.
            let _ = std::fs::remove_file(file);
        }
        found
    }
}
