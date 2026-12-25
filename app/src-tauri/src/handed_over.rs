//! Files that come from outside the window: from Finder's menu, to be translated as the user has set it up, or opened
//! with the app, to be looked at in the window.

use std::path::Path;
use std::sync::{Mutex, PoisonError};

use tauri::{AppHandle, Emitter, Manager};
use translation_library::answers::StartedWithPreset;
use translation_library::news;

use crate::commands::Engine;
use crate::notifications;
use crate::show_window;

/// The word before the files that are to be translated without asking.
pub(crate) const TRANSLATE: &str = "--translate";
/// Tells the window that there are files to fetch.
const OPENED: &str = "files-opened";

/// Files that the window has not fetched yet. It may still be starting.
#[derive(Default)]
pub(crate) struct OpenedFiles(Mutex<Vec<String>>);

impl OpenedFiles {
    pub(crate) fn take(&self) -> Vec<String> {
        std::mem::take(&mut *self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }

    fn add(&self, files: Vec<String>) {
        let mut opened = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        opened.extend(files);
    }
}

/// The files to translate that are named in how the app was started, or `None` when it was started for its window.
pub(crate) fn to_translate(arguments: &[String], folder: &Path) -> Option<Vec<String>> {
    let at = arguments.iter().position(|word| word == TRANSLATE)?;
    let files = arguments[at + 1..].iter();
    Some(
        files
            .map(|file| folder.join(file).to_string_lossy().into_owned())
            .collect(),
    )
}

/// Translates them without the window. When there is something to choose first, the window opens with them.
pub(crate) fn translate(app: &AppHandle, files: Vec<String>) {
    let app = app.clone();
    // Reading the files can take seconds.
    tauri::async_runtime::spawn_blocking(move || {
        let library = app.state::<Engine>().library().cloned();
        let started = library.map(|library| library.start_with_preset(&files));
        match started {
            Ok(Ok(handed_over)) => tell(&app, &handed_over, files),
            // The window says what is wrong with the model or the app.
            Ok(Err(_)) | Err(_) => open(&app, files),
        }
    });
}

/// With a notification. When none is shown, the window says why nothing was started.
fn tell(app: &AppHandle, handed_over: &StartedWithPreset, files: Vec<String>) {
    let may_tell = notifications::are_wanted(app)
        && tauri::async_runtime::block_on(notifications::are_allowed()) != Some(false);
    if handed_over.started.is_empty() && !may_tell {
        open(app, files);
    } else if let Some(news) = news::of_started(handed_over) {
        notifications::show(app, news);
    }
}

/// Shows the window with these files, ready to be translated.
pub(crate) fn open(app: &AppHandle, files: Vec<String>) {
    app.state::<OpenedFiles>().add(files);
    show_window(app);
    let _ = app.emit(OPENED, ());
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn files_are_taken_from_the_words_the_app_is_started_with() {
        let words = |all: &[&str]| {
            all.iter()
                .map(|word| (*word).to_owned())
                .collect::<Vec<_>>()
        };
        let folder = Path::new("/here");
        assert_eq!(to_translate(&words(&["app"]), folder), None);
        assert_eq!(
            to_translate(&words(&["app", TRANSLATE, "/a b.pdf", "c.md"]), folder),
            Some(words(&["/a b.pdf", "/here/c.md"]))
        );
    }

    #[test]
    fn files_are_fetched_once() {
        let opened = OpenedFiles::default();
        opened.add(vec!["a".into()]);
        opened.add(vec!["b".into()]);
        assert_eq!(opened.take(), ["a", "b"]);
        assert!(opened.take().is_empty());
    }
}
