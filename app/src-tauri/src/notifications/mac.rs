//! Messages on a Mac, through Apple's current notification system. The one that Tauri's plugin uses there is the older
//! one, which Apple has given up.

use std::time::Duration;

use mac_usernotifications::{
    AuthorizationStatus, Error, Notification, get_notification_settings, request_auth,
};
use tauri::AppHandle;
use tauri::async_runtime::spawn;
use tauri_plugin_opener::OpenerExt;
use translation_library::news::News;

/// How long a click leads to the translation itself. While it is waited for, the system is asked twice a second whether
/// the message is still there. Afterwards a click only brings the app to the front.
const AWAITED: Duration = Duration::from_secs(15 * 60);

pub(super) fn begin(_: &AppHandle) {}

pub(super) async fn ask() -> bool {
    request_auth().await.unwrap_or(false)
}

pub(super) async fn are_allowed() -> Option<bool> {
    // It fails only for a program that is not an app, as while it is developed.
    let Ok(settings) = get_notification_settings().await else {
        return Some(false);
    };
    match settings.authorization_status {
        AuthorizationStatus::NotDetermined => None,
        AuthorizationStatus::Denied => Some(false),
        _ => Some(true),
    }
}

pub(super) fn show_settings(app: &AppHandle) {
    let page = format!(
        "x-apple.systempreferences:com.apple.Notifications-Settings.extension?id={}",
        app.config().identifier
    );
    let _ = app.opener().open_url(page, None::<&str>);
}

pub(super) fn show(app: &AppHandle, news: News) {
    let app = app.clone();
    spawn(async move {
        // The user may have said no, now or earlier. The library shows how everything ended.
        if let Ok(true) = tell(&news).await {
            super::clicked(&app, news.translation.as_deref());
        }
    });
}

/// Whether the message was clicked.
async fn tell(news: &News) -> Result<bool, Error> {
    if !request_auth().await? {
        return Ok(false);
    }
    let message = Notification::new().title(&news.title).message(&news.body);
    let shown = message.send().await?;
    match tokio::time::timeout(AWAITED, shown.response()).await {
        Ok(response) => Ok(response?.is_default_action()),
        Err(_) => Ok(false),
    }
}
