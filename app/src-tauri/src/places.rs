//! Where the app keeps its data and finds the programs that it comes with.

use std::env::consts::EXE_SUFFIX;
use std::path::PathBuf;

use tauri::{App, Manager};
use translation_library::{LocalModel, Problem};

use crate::local_model;

pub(crate) struct Places {
    pub(crate) data: PathBuf,
    pub(crate) fonts: PathBuf,
    /// The one that is used without a choice first.
    pub(crate) text_recognisers: Vec<PathBuf>,
    pub(crate) layout_finder: Option<PathBuf>,
    pub(crate) local_model: Option<LocalModel>,
}

pub(crate) fn find(app: &App) -> Result<Places, Problem> {
    let data = data_folder().map_or_else(|| app.path().app_data_dir(), Ok);
    let data =
        data.map_err(|_| said("This computer does not say where the app may keep its data."))?;
    let resources = app.path().resource_dir();
    let resources =
        resources.map_err(|_| said("Parts of the app are missing. Install it again."))?;
    let helpers = resources.join("helpers");
    // The Mac's own is faster, so it comes first; it is there only on a Mac.
    let recognisers = ["recognise-text", "recognise-text-paddleocr"];
    let helper = |name: &str| {
        let program = helpers.join(format!("{name}{EXE_SUFFIX}"));
        program.is_file().then_some(program)
    };
    // It needs the graphics unit of Apple's own chips.
    let runs_the_model = cfg!(all(target_os = "macos", target_arch = "aarch64"));
    Ok(Places {
        fonts: helpers.join("fonts"),
        text_recognisers: recognisers.into_iter().filter_map(helper).collect(),
        layout_finder: helper("find-layout-paddleocr"),
        local_model: runs_the_model
            .then(|| local_model::describe(helpers.join("translate-text"), &data.join("models"))),
        data,
    })
}

fn said(sentence: &str) -> Problem {
    Problem(sentence.into())
}

/// While the app is being worked on, it can be tried without touching the user's own translations.
fn data_folder() -> Option<PathBuf> {
    while_worked_on("WORDLEAF_DATA").map(Into::into)
}

/// What is set for the app from outside, which counts only while it is being worked on.
pub(crate) fn while_worked_on(name: &str) -> Option<String> {
    cfg!(debug_assertions)
        .then(|| std::env::var(name).ok())
        .flatten()
}
