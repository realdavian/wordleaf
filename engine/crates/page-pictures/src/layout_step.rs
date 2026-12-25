//! The step that finds the parts of every page, before the document is read. Reading then puts the lines together by
//! them and by its own rules.

use std::collections::HashSet;
use std::sync::{Arc, Mutex, PoisonError};

use document_steps::{FILE_TYPE, PAGE_LAYOUTS, page_of_unit, unit_of_page};
use file_formats::{FileProblem, PageLayout};
use flows::{
    DataKind, IStep, SettingDeclaration, SettingKind, StepError, StepFuture, StepInfo, StepInput,
    StepResults, StepSettingsError, StepType, Unit,
};

use crate::ILayoutFinder;
use crate::page_source::{PageSource, beside, write_pictures};

pub const FIND_LAYOUT: &str = "find the layout";

/// The setting that names what looks at the pages, so that a job says it.
pub const LAYOUT_FINDER: &str = "layout finder";

/// Raised when what is found out about a page changes.
const VERSION: &str = "1";

/// Starting the program with its model takes about as long as half a page.
const PAGES_AT_A_TIME: usize = 4;

pub fn find_layout(finder: Arc<dyn ILayoutFinder>) -> StepType {
    StepType::new(
        FIND_LAYOUT,
        "Find the parts of the pages",
        "Finds the paragraphs, figures, tables and formulas on each page.",
        move |settings| {
            if settings.text(LAYOUT_FINDER) != Some(finder.name().as_str()) {
                let why = "what it names to look at pages with is not set up";
                return Err(StepSettingsError::new(why));
            }
            Ok(Box::new(FindLayout {
                finder: finder.clone(),
                source: PageSource::of(settings)?,
                are_pictures: Mutex::default(),
            }) as Box<dyn IStep>)
        },
    )
    .takes([DataKind::SOURCE_FILE])
    .gives([PAGE_LAYOUTS])
    .settings([
        SettingDeclaration::new(FILE_TYPE, "File type", SettingKind::Text)
            .summary("The type of the file.")
            .required(),
        SettingDeclaration::new(LAYOUT_FINDER, "Layout finder", SettingKind::Text)
            .summary("What finds the parts of a page.")
            .required(),
    ])
}

struct FindLayout {
    finder: Arc<dyn ILayoutFinder>,
    source: PageSource,
    /// The pages that are pictures, once this was looked up. They may lie a little crooked.
    are_pictures: Mutex<Option<Arc<HashSet<u32>>>>,
}

impl IStep for FindLayout {
    fn info(&self) -> StepInfo {
        StepInfo {
            version: VERSION.into(),
            made_by: self.finder.name(),
            units_per_request: PAGES_AT_A_TIME,
            ..StepInfo::default()
        }
    }

    fn units<'a>(&'a self, input: &'a StepInput) -> StepFuture<'a, Vec<Unit>> {
        Box::pin(async move {
            let Some(pictures) = self.source.pictures() else {
                return Ok(Vec::new());
            };
            let content = self.source.content(input)?;
            let pages = beside(move || pictures.number_of_pages(&content)).await?;
            Ok((1..=pages)
                .map(|page| Unit::new(unit_of_page(page)))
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
            let pages: Option<Vec<u32>> = units.iter().map(|unit| page_of_unit(unit)).collect();
            let pages = pages.ok_or(FileProblem::TranslationsDoNotFit)?;
            let layouts = self.layouts_of(&pages, input).await?;
            for (unit, layout) in units.iter().zip(layouts) {
                results.finish_value(unit, &layout)?;
            }
            Ok(())
        })
    }
}

impl FindLayout {
    /// The layouts of these pages, in their order.
    async fn layouts_of(
        &self,
        pages: &[u32],
        input: &StepInput,
    ) -> Result<Vec<PageLayout>, StepError> {
        let source = self.source.pictures().ok_or(FileProblem::UnknownType)?;
        let are_pictures = self.are_pictures(input).await?;
        let mut pictures = Vec::new();
        for &page in pages {
            let content = self.source.content(input)?;
            let is_a_picture = are_pictures.contains(&page);
            let picture = beside(move || source.small_picture(&content, page, is_a_picture));
            let file = input.temporary_folder.join(format!("page {page}.png"));
            pictures.push((Arc::new(picture.await?), file));
        }
        write_pictures(pictures.clone()).await?;
        let (pictures, files): (Vec<_>, Vec<_>) = pictures.into_iter().unzip();
        let found = self.finder.find(&files).await;
        for file in files {
            // The folder is emptied later at any rate.
            let _ = std::fs::remove_file(file);
        }
        let found = found?;
        let layouts = pictures.iter().zip(&found);
        Ok(layouts
            .map(|(picture, parts)| PageLayout::of(picture, parts))
            .collect())
    }

    async fn are_pictures(&self, input: &StepInput) -> Result<Arc<HashSet<u32>>, StepError> {
        let kept = || {
            self.are_pictures
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
        };
        if let Some(pages) = &*kept() {
            return Ok(pages.clone());
        }
        let pictures = self.source.pictures().ok_or(FileProblem::UnknownType)?;
        let content = self.source.content(input)?;
        let pages = beside(move || pictures.pages_to_recognise(&content)).await?;
        let pages: Arc<HashSet<u32>> = Arc::new(pages.into_iter().collect());
        *kept() = Some(pages.clone());
        Ok(pages)
    }
}
