//! Passes on what happens to the translations and to the model on this computer: to the window, to the system, and to a user who is not looking.

use tauri::{AppHandle, Emitter, Manager};
use translation_library::ITranslationListener;
use translation_library::answers::Translation;
use translation_library::news::{self, News};

use crate::commands::Engine;
use crate::notifications;
use crate::stay_awake::StayAwake;

/// Sent to the window with the id of the translation.
const CHANGED: &str = "translation-changed";
/// Sent to the window with what there is to say when the last translation has ended.
const ENDED: &str = "all-ended";
/// Sent to the window without anything more; it asks for what it needs.
const LOCAL_MODEL_CHANGED: &str = "local-model-changed";
/// Sent to the window with what there is to say when the download has ended.
const LOCAL_MODEL_ENDED: &str = "local-model-ended";

pub(crate) struct AppListener(pub(crate) AppHandle);

impl ITranslationListener for AppListener {
    fn changed(&self, id: &str) {
        let _ = self.0.emit(CHANGED, id);
        self.stay_awake_while_busy();
    }

    fn all_ended(&self, ended: &[Translation]) {
        if let Some(news) = news::of_ended(ended) {
            self.tell(ENDED, news);
        }
    }

    fn local_model_changed(&self) {
        let _ = self.0.emit(LOCAL_MODEL_CHANGED, ());
        self.stay_awake_while_busy();
    }

    fn local_model_ended(&self, news: &News) {
        self.tell(LOCAL_MODEL_ENDED, news.clone());
    }
}

impl AppListener {
    fn stay_awake_while_busy(&self) {
        if let Some(engine) = self.0.try_state::<Engine>()
            && let Ok(library) = engine.library()
        {
            self.0.state::<StayAwake>().follow(|| library.is_busy());
        }
    }

    /// In the window to a user who is looking at it, and by the system to everybody else.
    fn tell(&self, event: &str, news: News) {
        let window = self.0.get_webview_window("main");
        let is_looking = window.is_some_and(|window| {
            window.is_visible().unwrap_or(false) && window.is_focused().unwrap_or(false)
        });
        if is_looking {
            let _ = self.0.emit(event, news);
        } else {
            notifications::show(&self.0, news);
        }
    }
}
