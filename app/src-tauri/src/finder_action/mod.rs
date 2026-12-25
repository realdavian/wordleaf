//! The action in Finder's menu for a file: "Translate with Wordleaf". It is one of the user's own Quick
//! Actions, in the folder where the system looks for them, and starts this app with the files. The user switches it on
//! and off in the settings.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use tauri::{AppHandle, Manager};

const FOLDER: &str = "Library/Services";
const NAME: &str = "Translate with Wordleaf.workflow";
const ABOUT: &str = include_str!("Info.plist");
const WHAT_IT_RUNS: &str = include_str!("document.wflow");

/// Whether it is in Finder's menu. `None` where there is no Finder.
pub(crate) fn is_on(app: &AppHandle) -> Option<bool> {
    services(app).map(|folder| is_in(&folder))
}

pub(crate) fn switch(app: &AppHandle, on: bool) -> Result<(), String> {
    let folder = services(app).ok_or("This computer has no Finder.")?;
    let done = if on {
        put_into(&folder)
    } else {
        take_out_of(&folder)
    };
    done.map_err(|error| format!("Finder’s menu could not be changed ({error})."))
}

fn services(app: &AppHandle) -> Option<PathBuf> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    Some(app.path().home_dir().ok()?.join(FOLDER))
}

fn is_in(folder: &Path) -> bool {
    folder.join(NAME).join("Contents/document.wflow").is_file()
}

/// Also brings one from an earlier version of the app up to date.
fn put_into(folder: &Path) -> io::Result<()> {
    let contents = folder.join(NAME).join("Contents");
    fs::create_dir_all(&contents)?;
    fs::write(contents.join("Info.plist"), ABOUT)?;
    fs::write(contents.join("document.wflow"), WHAT_IT_RUNS)
}

fn take_out_of(folder: &Path) -> io::Result<()> {
    match fs::remove_dir_all(folder.join(NAME)) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn it_is_put_into_the_folder_and_taken_out_and_nothing_else_is_touched() {
        let home = tempfile::tempdir().unwrap();
        let folder = home.path().join(FOLDER);
        let other = folder.join("Other.workflow");
        fs::create_dir_all(&other).unwrap();

        assert!(!is_in(&folder));
        take_out_of(&folder).unwrap();
        for _ in 0..2 {
            put_into(&folder).unwrap();
            assert!(is_in(&folder));
        }
        take_out_of(&folder).unwrap();
        assert!(!is_in(&folder) && other.is_dir());
    }

    #[test]
    fn it_starts_this_app_with_the_files() {
        let settings: serde_json::Value =
            serde_json::from_str(include_str!("../../tauri.conf.json")).unwrap();
        let identifier = settings["identifier"].as_str().unwrap();
        let command = format!(
            "-b {identifier} --args {} \"$@\"",
            crate::handed_over::TRANSLATE
        );
        assert!(WHAT_IT_RUNS.contains(&command));
    }
}
