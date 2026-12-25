//! Messages on Windows and Linux.

use tauri::AppHandle;
use tauri_plugin_notification::NotificationExt;
use translation_library::news::News;

const TRANSLATION: &str = "translation";
/// What a click on the message itself is called.
const CLICK: &str = "tap";

pub(super) fn begin(app: &AppHandle) {
    let _ = app.plugin(tauri_plugin_notification::init());
    let clicked = app.clone();
    let _ = app.notification().on_action(move |action| {
        if action.action_id() != CLICK {
            return;
        }
        let about = action
            .notification()
            .and_then(|message| message.extra().get(TRANSLATION));
        super::clicked(&clicked, about.and_then(|id| id.as_str()));
    });
}

/// These systems show messages until the user switches them off.
pub(super) async fn ask() -> bool {
    true
}

pub(super) async fn are_allowed() -> Option<bool> {
    Some(true)
}

pub(super) fn show_settings(_: &AppHandle) {}

pub(super) fn show(app: &AppHandle, news: News) {
    let mut message = app
        .notification()
        .builder()
        .title(news.title)
        .body(news.body);
    if let Some(id) = news.translation {
        message = message.extra(TRANSLATION, id);
    }
    // The user may have switched messages off.
    let _ = message.show();
}
