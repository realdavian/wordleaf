//! The app: a window, and the engine behind it. Nothing is decided here; what the window asks goes to the translation
//! library, and the window is told when something has changed.

// Without it a console opens beside the window on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;
mod finder_action;
mod handed_over;
mod key_store;
mod listener;
mod local_model;
mod notifications;
mod places;
mod stay_awake;

use std::path::Path;
use std::sync::Arc;

use tauri::{App, AppHandle, Manager};
use translation_library::{Problem, Setup, TranslationLibrary};

use crate::commands::Engine;
use crate::handed_over::OpenedFiles;
use crate::key_store::SystemKeyStore;
use crate::listener::AppListener;
use crate::stay_awake::StayAwake;

fn main() {
    jobs::hide_panic_messages();
    let app = tauri::Builder::default()
        // First, so that a second start ends before it does anything.
        .plugin(tauri_plugin_single_instance::init(|app, words, folder| {
            begin(app, &words, Path::new(&folder));
        }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .manage(OpenedFiles::default())
        .manage(StayAwake::default())
        .setup(|app| {
            // The window opens even when this fails, and says why.
            app.manage(Engine(open_engine(app)));
            if let Ok(library) = app.state::<Engine>().library() {
                commands::show_as(app.handle(), library.settings().appearance);
            }
            notifications::begin(app.handle());
            let words: Vec<String> = std::env::args().collect();
            begin(
                app.handle(),
                &words,
                &std::env::current_dir().unwrap_or_default(),
            );
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::look_at,
            commands::first_sheet,
            commands::models,
            commands::languages_into,
            commands::languages_from,
            commands::estimate,
            commands::start,
            commands::translations,
            commands::progress,
            commands::report,
            commands::pause,
            commands::continuing,
            commands::resume,
            commands::remove,
            commands::document,
            commands::open,
            commands::show_in_folder,
            commands::name_for_a_copy,
            commands::save_copy,
            commands::local_model,
            commands::download_local_model,
            commands::pause_local_model_download,
            commands::discard_local_model_download,
            commands::known_services,
            commands::open_key_page,
            commands::open_licences,
            commands::own_services,
            commands::own_service_key,
            commands::models_at,
            commands::check_own_service,
            commands::save_own_service,
            commands::remove_own_service,
            commands::glossary,
            commands::save_glossary,
            commands::settings,
            commands::switch_warning,
            commands::save_appearance,
            commands::save_text_recogniser,
            commands::save_output_folder,
            commands::save_preset,
            commands::notifications_allowed,
            commands::switch_notifications,
            commands::show_notification_settings,
            commands::finder_action,
            commands::switch_finder_action,
            commands::take_opened_files,
        ])
        .on_window_event(|window, event| {
            // As in other apps on a Mac, closing the window does not end the app, so what is being translated goes on.
            if cfg!(target_os = "macos")
                && let tauri::WindowEvent::CloseRequested { api, .. } = event
                && window.hide().is_ok()
            {
                api.prevent_close();
            }
        })
        .build(tauri::generate_context!());
    match app {
        Ok(app) => app.run(|app, event| {
            #[cfg(target_os = "macos")]
            match event {
                tauri::RunEvent::Reopen { .. } => show_window(app),
                tauri::RunEvent::Opened { urls } => {
                    let files = urls.iter().filter_map(|url| url.to_file_path().ok());
                    let files = files.map(|file| file.to_string_lossy().into_owned());
                    handed_over::open(app, files.collect());
                }
                _ => {}
            }
            #[cfg(not(target_os = "macos"))]
            let _ = (app, event);
        }),
        Err(error) => {
            eprintln!("The app cannot start: {error}");
            std::process::exit(1);
        }
    }
}

/// What the app was started for, also when it was running already.
fn begin(app: &AppHandle, words: &[String], folder: &Path) {
    match handed_over::to_translate(words, folder) {
        Some(files) => handed_over::translate(app, files),
        None => show_window(app),
    }
}

fn show_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

fn open_engine(app: &App) -> Result<Arc<TranslationLibrary>, Problem> {
    let places = places::find(app)?;
    let setup = Setup {
        data: places.data,
        fonts: Some(places.fonts),
        text_recognisers: places.text_recognisers,
        layout_finder: places.layout_finder,
        local_model: places.local_model,
        keys: Arc::new(SystemKeyStore::default()),
        runtime: tauri::async_runtime::handle().inner().clone(),
    };
    TranslationLibrary::open(setup, Arc::new(AppListener(app.handle().clone())))
}
