//! Notifications of the system, for a user who is not looking at the window.

#[cfg_attr(target_os = "macos", path = "mac.rs")]
#[cfg_attr(not(target_os = "macos"), path = "elsewhere.rs")]
mod system;

use tauri::{AppHandle, Emitter, Manager};
use translation_library::news::News;

use crate::commands::Engine;
use crate::show_window;

/// Tells the window to show a translation, by its id.
const SHOW: &str = "show-translation";

/// Must be called once, before anything is shown.
pub(crate) fn begin(app: &AppHandle) {
    system::begin(app);
}

/// Asks the user whether messages may be shown, where the system wants that. It asks only once, and this is for when the
/// user has just started something that will end with one.
pub(crate) fn ask() {
    tauri::async_runtime::spawn(system::ask());
}

/// Asks in the same way, waits for the answer, and says whether they may be shown.
pub(crate) async fn ask_now() -> bool {
    system::ask().await
}

/// Whether the system shows them. `None` when the user has not been asked yet.
pub(crate) async fn are_allowed() -> Option<bool> {
    system::are_allowed().await
}

/// Takes the user to where they can change their answer: after a no, the system does not ask again.
pub(crate) fn show_settings(app: &AppHandle) {
    system::show_settings(app);
}

/// Whether they are switched on in the app's own settings.
pub(crate) fn are_wanted(app: &AppHandle) -> bool {
    app.try_state::<Engine>().is_some_and(|engine| {
        let library = engine.library();
        library.is_ok_and(|library| library.settings().notifications)
    })
}

pub(crate) fn show(app: &AppHandle, news: News) {
    if are_wanted(app) {
        system::show(app, news);
    }
}

/// A click shows the window, with the translation that the message was about.
fn clicked(app: &AppHandle, translation: Option<&str>) {
    show_window(app);
    if let Some(id) = translation {
        let _ = app.emit(SHOW, id);
    }
}
