//! What the window can ask. Each hands on to the translation library; an error is a sentence for the user.

use std::path::Path;
use std::sync::Arc;

use tauri::ipc::Response;
use tauri::{AppHandle, Manager, State, Theme};
use tauri_plugin_opener::OpenerExt;
use translation_library::answers::{
    Appearance, Continuing, Estimate, KnownService, Language, LocalModelState, LookedAt, Model,
    OwnService, OwnServiceEntry, Progress, ReportedText, Settings, Side, StartRequest, Translation,
    Warning,
};
use translation_library::{Problem, TranslationLibrary};

use crate::finder_action;
use crate::handed_over::OpenedFiles;
use crate::notifications;

/// The engine, or why there is none.
pub(crate) struct Engine(pub(crate) Result<Arc<TranslationLibrary>, Problem>);

type Answer<T> = Result<T, String>;

impl Engine {
    pub(crate) fn library(&self) -> Answer<&Arc<TranslationLibrary>> {
        self.0.as_ref().map_err(ToString::to_string)
    }
}

fn said<T>(answer: Result<T, Problem>) -> Answer<T> {
    answer.map_err(|problem| problem.0)
}

// Those that are not `async` themselves are run beside the window, so that it never waits for a file or the database.

#[tauri::command(async)]
pub(crate) fn look_at(engine: State<'_, Engine>, files: Vec<String>) -> Answer<LookedAt> {
    Ok(engine.library()?.look_at(&files))
}

#[tauri::command(async)]
pub(crate) fn first_sheet(engine: State<'_, Engine>, file: String) -> Answer<Response> {
    let sheet = said(engine.library()?.first_sheet(Path::new(&file)))?;
    Ok(Response::new(sheet))
}

#[tauri::command(async)]
pub(crate) fn models(engine: State<'_, Engine>) -> Answer<Vec<Model>> {
    Ok(engine.library()?.models())
}

#[tauri::command(async)]
pub(crate) fn languages_into(engine: State<'_, Engine>, model: String) -> Answer<Vec<Language>> {
    said(engine.library()?.languages_into(&model))
}

#[tauri::command(async)]
pub(crate) fn languages_from(engine: State<'_, Engine>) -> Answer<Vec<Language>> {
    Ok(engine.library()?.languages_from())
}

#[tauri::command(async)]
pub(crate) fn estimate(
    engine: State<'_, Engine>,
    files: Vec<String>,
    model: String,
) -> Answer<Estimate> {
    said(engine.library()?.estimate(&files, &model))
}

#[tauri::command(async)]
pub(crate) fn start(engine: State<'_, Engine>, request: StartRequest) -> Answer<Vec<String>> {
    let library = engine.library()?;
    let started = said(library.start(&request))?;
    if library.settings().notifications {
        notifications::ask();
    }
    Ok(started)
}

#[tauri::command(async)]
pub(crate) fn translations(engine: State<'_, Engine>) -> Answer<Vec<Translation>> {
    said(engine.library()?.translations())
}

#[tauri::command(async)]
pub(crate) fn progress(engine: State<'_, Engine>, id: String) -> Answer<Progress> {
    said(engine.library()?.progress(&id))
}

#[tauri::command(async)]
pub(crate) fn report(engine: State<'_, Engine>, id: String) -> Answer<Vec<ReportedText>> {
    said(engine.library()?.report(&id))
}

#[tauri::command]
pub(crate) async fn pause(engine: State<'_, Engine>, id: String) -> Answer<()> {
    said(engine.library()?.pause(&id).await)
}

#[tauri::command(async)]
pub(crate) fn continuing(
    engine: State<'_, Engine>,
    id: String,
    model: String,
) -> Answer<Continuing> {
    said(engine.library()?.continuing(&id, &model))
}

#[tauri::command(async)]
pub(crate) fn resume(
    engine: State<'_, Engine>,
    id: String,
    model: String,
    redo: bool,
) -> Answer<()> {
    said(engine.library()?.resume(&id, &model, redo))
}

#[tauri::command]
pub(crate) async fn remove(engine: State<'_, Engine>, id: String) -> Answer<()> {
    said(engine.library()?.remove(&id).await)
}

/// What the window reads needs several times as much memory, and there can be two of them.
const LARGEST_SHOWN: u64 = 200 * 1024 * 1024;

/// The content of one of the two files, as it is.
#[tauri::command(async)]
pub(crate) fn document(engine: State<'_, Engine>, id: String, side: Side) -> Answer<Response> {
    let file = said(engine.library()?.document(&id, side))?;
    let size = std::fs::metadata(&file).map_or(0, |about| about.len());
    if size > LARGEST_SHOWN {
        return Err("This file is too large to be shown here.".into());
    }
    let content =
        std::fs::read(file).map_err(|error| format!("The file cannot be read ({error})."))?;
    Ok(Response::new(content))
}

/// Opens the finished file in its own app. Answers `false` when it is no longer where it was.
#[tauri::command(async)]
pub(crate) fn open(app: AppHandle, engine: State<'_, Engine>, id: String) -> Answer<bool> {
    let Some(file) = said(engine.library()?.output(&id))? else {
        return Ok(false);
    };
    let opened = app.opener().open_path(file.to_string_lossy(), None::<&str>);
    opened.map_err(|_| "No app on this computer opens this file.")?;
    Ok(true)
}

/// Answers `false` when the finished file is no longer where it was.
#[tauri::command(async)]
pub(crate) fn show_in_folder(
    app: AppHandle,
    engine: State<'_, Engine>,
    id: String,
) -> Answer<bool> {
    let Some(file) = said(engine.library()?.output(&id))? else {
        return Ok(false);
    };
    let shown = app.opener().reveal_item_in_dir(file);
    shown.map_err(|_| "The folder could not be shown.")?;
    Ok(true)
}

#[tauri::command(async)]
pub(crate) fn name_for_a_copy(engine: State<'_, Engine>, id: String) -> Answer<String> {
    said(engine.library()?.name_for_a_copy(&id))
}

#[tauri::command(async)]
pub(crate) fn save_copy(engine: State<'_, Engine>, id: String, to: String) -> Answer<()> {
    said(engine.library()?.save_copy(&id, Path::new(&to)))
}

#[tauri::command(async)]
pub(crate) fn local_model(engine: State<'_, Engine>) -> Answer<LocalModelState> {
    Ok(engine.library()?.local_model())
}

#[tauri::command(async)]
pub(crate) fn download_local_model(engine: State<'_, Engine>) -> Answer<()> {
    said(engine.library()?.download_local_model())
}

#[tauri::command]
pub(crate) async fn pause_local_model_download(engine: State<'_, Engine>) -> Answer<()> {
    engine.library()?.pause_local_model_download().await;
    Ok(())
}

#[tauri::command]
pub(crate) async fn discard_local_model_download(engine: State<'_, Engine>) -> Answer<()> {
    said(engine.library()?.discard_local_model_download().await)
}

#[tauri::command]
pub(crate) fn known_services() -> Vec<KnownService> {
    TranslationLibrary::known_services()
}

/// Opens the page where a service that the app knows gives out keys. The window says only which service, so it cannot
/// open any other page.
#[tauri::command(async)]
pub(crate) fn open_key_page(app: AppHandle, service: String) -> Answer<()> {
    let page = TranslationLibrary::key_page(&service).ok_or("There is no page for its keys.")?;
    let opened = app.opener().open_url(page, None::<&str>);
    opened.map_err(|_| format!("The page could not be opened. It is {page}."))
}

/// Opens the licences of the app, and of everything that it is made with.
#[tauri::command(async)]
pub(crate) fn open_licences(app: AppHandle) -> Answer<()> {
    let resources = app.path().resource_dir();
    let file = resources.map(|folder| folder.join("helpers").join("licences.txt"));
    let file = file.map_err(|_| "Parts of the app are missing. Install it again.")?;
    let opened = app
        .opener()
        .open_path(file.to_string_lossy(), None::<&str>);
    opened.map_err(|_| "No app on this computer opens this file.".into())
}

#[tauri::command(async)]
pub(crate) fn own_services(engine: State<'_, Engine>) -> Answer<Vec<OwnService>> {
    Ok(engine.library()?.own_services())
}

/// The whole key, for the user who asks to see it.
#[tauri::command(async)]
pub(crate) fn own_service_key(engine: State<'_, Engine>, id: String) -> Answer<String> {
    said(engine.library()?.own_service_key(&id))
}

#[tauri::command]
pub(crate) async fn models_at(
    engine: State<'_, Engine>,
    id: Option<String>,
    address: String,
    key: Option<String>,
) -> Answer<Vec<String>> {
    let library = engine.library()?;
    let models = library.models_at(id.as_deref(), &address, key.as_deref());
    said(models.await)
}

#[tauri::command]
pub(crate) async fn check_own_service(
    engine: State<'_, Engine>,
    entry: OwnServiceEntry,
) -> Answer<Option<String>> {
    said(engine.library()?.check_own_service(entry).await)
}

#[tauri::command(async)]
pub(crate) fn save_own_service(
    engine: State<'_, Engine>,
    entry: OwnServiceEntry,
) -> Answer<String> {
    said(engine.library()?.save_own_service(entry))
}

#[tauri::command(async)]
pub(crate) fn remove_own_service(engine: State<'_, Engine>, id: String) -> Answer<()> {
    said(engine.library()?.remove_own_service(&id))
}

#[tauri::command(async)]
pub(crate) fn glossary(engine: State<'_, Engine>, into: String) -> Answer<String> {
    Ok(engine.library()?.glossary(&into))
}

#[tauri::command(async)]
pub(crate) fn save_glossary(engine: State<'_, Engine>, into: String, text: String) -> Answer<()> {
    said(engine.library()?.save_glossary(&into, &text))
}

#[tauri::command(async)]
pub(crate) fn settings(engine: State<'_, Engine>) -> Answer<Settings> {
    Ok(engine.library()?.settings())
}

#[tauri::command(async)]
pub(crate) fn switch_warning(engine: State<'_, Engine>, warning: Warning, on: bool) -> Answer<()> {
    said(engine.library()?.switch_warning(warning, on))
}

#[tauri::command(async)]
pub(crate) fn save_output_folder(engine: State<'_, Engine>, folder: Option<String>) -> Answer<()> {
    said(
        engine
            .library()?
            .save_output_folder(folder.as_deref().map(Path::new)),
    )
}

#[tauri::command(async)]
pub(crate) fn save_preset(engine: State<'_, Engine>, into: String, model: String) -> Answer<()> {
    said(engine.library()?.save_preset(&into, &model))
}

#[tauri::command(async)]
pub(crate) fn save_appearance(
    app: AppHandle,
    engine: State<'_, Engine>,
    appearance: Appearance,
) -> Answer<()> {
    said(engine.library()?.save_appearance(appearance))?;
    show_as(&app, appearance);
    Ok(())
}

#[tauri::command(async)]
pub(crate) fn save_text_recogniser(engine: State<'_, Engine>, id: String) -> Answer<()> {
    said(engine.library()?.save_text_recogniser(&id))
}

/// Makes the whole app light or dark, with its title bar and its menus.
pub(crate) fn show_as(app: &AppHandle, appearance: Appearance) {
    app.set_theme(match appearance {
        Appearance::System => None,
        Appearance::Light => Some(Theme::Light),
        Appearance::Dark => Some(Theme::Dark),
    });
}

/// Whether the system shows the app's notifications; `null` when the user has not been asked yet.
#[tauri::command]
pub(crate) async fn notifications_allowed() -> Option<bool> {
    notifications::are_allowed().await
}

/// Switches them on or off, and answers whether they are on now. When they are switched on for the first time, the system
/// asks the user, and this waits for the answer.
#[tauri::command]
pub(crate) async fn switch_notifications(engine: State<'_, Engine>, on: bool) -> Answer<bool> {
    said(engine.library()?.switch_notifications(on))?;
    Ok(on && notifications::ask_now().await)
}

/// Shows the page of the system where the user can allow them after a no.
#[tauri::command(async)]
pub(crate) fn show_notification_settings(app: AppHandle) {
    notifications::show_settings(&app);
}

/// Whether the action is in Finder's menu; `null` where there is no Finder.
#[tauri::command(async)]
pub(crate) fn finder_action(app: AppHandle) -> Option<bool> {
    finder_action::is_on(&app)
}

#[tauri::command(async)]
pub(crate) fn switch_finder_action(app: AppHandle, on: bool) -> Answer<()> {
    finder_action::switch(&app, on)
}

/// The files that were opened with the app since this was last asked.
#[tauri::command]
pub(crate) fn take_opened_files(opened: State<'_, OpenedFiles>) -> Vec<String> {
    opened.take()
}
