//! The file whose pages a step takes pictures of.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use document_steps::{file_type_in, stop_with};
use file_formats::{FileProblem, FileType, IPagePictures, PagePicture, load_file};
use flows::{StepError, StepInput, StepSettings, StepSettingsError};

pub(crate) struct PageSource {
    file_type: &'static FileType,
    /// The file, which every page is taken from.
    content: Mutex<Option<Arc<Vec<u8>>>>,
}

impl PageSource {
    pub fn of(settings: &StepSettings) -> Result<Self, StepSettingsError> {
        let file_type = file_type_in(settings)?
            .ok_or_else(|| StepSettingsError::new("it needs the type of the file"))?;
        Ok(Self {
            file_type,
            content: Mutex::default(),
        })
    }

    /// `None` for a type of file that has no pages.
    pub fn pictures(&self) -> Option<&'static dyn IPagePictures> {
        self.file_type.pictures
    }

    pub fn content(&self, input: &StepInput) -> Result<Arc<Vec<u8>>, StepError> {
        let mut content = self.content.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(content) = &*content {
            return Ok(content.clone());
        }
        let loaded = Arc::new(load_file(&input.source_file).map_err(stop_with)?);
        *content = Some(loaded.clone());
        Ok(loaded)
    }
}

/// Writes each picture to its file.
pub(crate) async fn write_pictures(
    pictures: Vec<(Arc<PagePicture>, PathBuf)>,
) -> Result<(), StepError> {
    beside(move || {
        for (picture, file) in pictures {
            std::fs::write(file, picture.png()?).map_err(|_| FileProblem::Unreadable)?;
        }
        Ok(())
    })
    .await
}

/// Does work that blocks a thread beside the thread that the steps share.
pub(crate) async fn beside<Made: Send + 'static>(
    work: impl FnOnce() -> Result<Made, FileProblem> + Send + 'static,
) -> Result<Made, StepError> {
    tokio::task::spawn_blocking(work).await?.map_err(stop_with)
}
