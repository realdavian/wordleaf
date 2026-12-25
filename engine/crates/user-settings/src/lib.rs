//! What the user has set: services of their own with their models, their words for terms, warnings they do not want
//! again, what they chose last, where finished files go, and what is used without asking. It is one file that people can
//! read. A key is never in it: it goes to the [`IKeyStore`], which is the password store of the system.

mod kept;
mod key_store;

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use network_access::{AddressProblem, ServiceAddress, ServiceKey};

use crate::kept::Kept;
pub use crate::kept::OwnService;
pub use crate::key_store::{IKeyStore, KeyStoreProblem, KeysInMemory};

const FILE: &str = "settings.json";
/// What a file that could not be read is called from then on.
const DAMAGED: &str = "settings-damaged.json";

#[derive(Debug, thiserror::Error)]
pub enum SettingsProblem {
    #[error("The settings could not be saved ({0}).")]
    NotSaved(#[from] io::Error),
    #[error("{0}")]
    Address(#[from] AddressProblem),
    #[error("Choose at least one model.")]
    NoModels,
    #[error("This address is set up already, as {0}.")]
    AlreadyThere(String),
    #[error("What was given as the key is not one.")]
    NoKey,
    #[error("This provider is no longer there.")]
    NoSuchService,
    #[error("This folder is not there.")]
    NoSuchFolder,
    #[error(transparent)]
    KeyStore(#[from] KeyStoreProblem),
}

/// A service as the user has set it up. It is never printed: it may hold a key.
#[derive(Clone, Default)]
pub struct ServiceEntry {
    /// `None` for a new one.
    pub id: Option<String>,
    pub name: String,
    pub address: String,
    pub models: Vec<String>,
    /// `None` leaves the saved key as it is.
    pub key: Option<String>,
}

pub struct UserSettings {
    file: PathBuf,
    keys: Arc<dyn IKeyStore>,
    kept: Mutex<Kept>,
}

impl UserSettings {
    /// Opens the settings in `folder`. A file that cannot be read is put aside, and everything is as at the start.
    pub fn open(folder: &Path, keys: Arc<dyn IKeyStore>) -> Result<Self, SettingsProblem> {
        let file = folder.join(FILE);
        let kept = match fs::read(&file) {
            Ok(content) => match serde_json::from_slice(&content) {
                Ok(kept) => kept,
                Err(_) => {
                    fs::rename(&file, folder.join(DAMAGED))?;
                    Kept::default()
                }
            },
            Err(error) if error.kind() == io::ErrorKind::NotFound => Kept::default(),
            Err(error) => return Err(error.into()),
        };
        Ok(Self {
            file,
            keys,
            kept: Mutex::new(kept),
        })
    }

    pub fn own_services(&self) -> Vec<OwnService> {
        self.kept().own_services.clone()
    }

    pub fn own_service(&self, id: &str) -> Option<OwnService> {
        let kept = self.kept();
        let mut services = kept.own_services.iter();
        services.find(|service| service.id == id).cloned()
    }

    /// Whether this can be saved, and what it would be then. Its id is empty when it is new. Nothing is changed.
    pub fn checked(&self, entry: &ServiceEntry) -> Result<OwnService, SettingsProblem> {
        let address = ServiceAddress::new(&entry.address)?;
        let known = self.own_services();
        // A key belongs to a place, so there cannot be two of them.
        let is_there = |service: &&OwnService| {
            entry.id.as_ref() != Some(&service.id) && place_of(service) == Some(address.place())
        };
        if let Some(service) = known.iter().find(is_there) {
            return Err(SettingsProblem::AlreadyThere(service.name.clone()));
        }
        if entry
            .key
            .as_deref()
            .is_some_and(|key| ServiceKey::new(key).is_none())
        {
            return Err(SettingsProblem::NoKey);
        }
        let mut models: Vec<String> = Vec::new();
        for model in entry.models.iter().map(|model| model.trim()) {
            if !model.is_empty() && !models.iter().any(|known| known == model) {
                models.push(model.into());
            }
        }
        if models.is_empty() {
            return Err(SettingsProblem::NoModels);
        }
        let before = known
            .iter()
            .find(|service| entry.id.as_ref() == Some(&service.id));
        // Never the key of the place before: it would be sent to another one.
        let keeps_key = before
            .is_some_and(|service| service.has_key && place_of(service) == Some(address.place()));
        Ok(OwnService {
            id: entry.id.clone().unwrap_or_default(),
            name: match entry.name.trim() {
                "" => address.place(),
                name => name.into(),
            },
            address: entry.address.trim().into(),
            models,
            has_key: entry.key.is_some() || keeps_key,
            key_hint: match entry.key.as_deref().and_then(ServiceKey::new) {
                Some(key) => Some(hint_of(&key)),
                None => before
                    .filter(|_| keeps_key)
                    .and_then(|service| service.key_hint.clone()),
            },
        })
    }

    /// Saves a new service or a changed one, and its key, and gives its id.
    pub fn save_service(&self, entry: &ServiceEntry) -> Result<String, SettingsProblem> {
        let mut service = self.checked(entry)?;
        let before = self.own_service(&service.id);
        if let Some(key) = entry.key.as_deref().and_then(ServiceKey::new) {
            let place = ServiceAddress::new(&service.address)?.place();
            self.keys.save(&place, &key)?;
        }
        let id = self.change(|kept| {
            if service.id.is_empty() {
                service.id = kept.next_id();
            }
            let id = service.id.clone();
            match kept.own_services.iter_mut().find(|known| known.id == id) {
                Some(known) => *known = service,
                None => kept.own_services.push(service),
            }
            id
        })?;
        if let Some(before) = before {
            self.remove_unused_key(&before)?;
        }
        Ok(id)
    }

    /// Removes a service and its key.
    pub fn remove_service(&self, id: &str) -> Result<(), SettingsProblem> {
        let service = self.own_service(id).ok_or(SettingsProblem::NoSuchService)?;
        self.change(|kept| kept.own_services.retain(|known| known.id != id))?;
        self.remove_unused_key(&service)
    }

    /// The key for a service. The system may ask the user whether the app may have it.
    pub fn key_of(&self, service: &OwnService) -> Result<Option<ServiceKey>, SettingsProblem> {
        if !service.has_key {
            return Ok(None);
        }
        let address = ServiceAddress::new(&service.address)?;
        let key = self.keys.key(&address.place())?;
        if let Some(key) = &key
            && service.key_hint.is_none()
        {
            // It was saved before there were hints. The key is of use also when this fails.
            let _ = self.change(|kept| {
                let mut services = kept.own_services.iter_mut();
                if let Some(known) = services.find(|known| known.id == service.id) {
                    known.key_hint = Some(hint_of(key));
                }
            });
        }
        Ok(key)
    }

    /// Removes the key of what was a service before, if none is at its place any more.
    fn remove_unused_key(&self, before: &OwnService) -> Result<(), SettingsProblem> {
        let Some(place) = place_of(before).filter(|_| before.has_key) else {
            return Ok(());
        };
        let is_there =
            |known: &OwnService| known.has_key && place_of(known).as_ref() == Some(&place);
        if !self.own_services().iter().any(is_there) {
            self.keys.remove(&place)?;
        }
        Ok(())
    }

    /// The user's words for translations into a language, one term in each line.
    pub fn glossary(&self, into: &str) -> String {
        self.kept()
            .glossaries
            .get(into)
            .cloned()
            .unwrap_or_default()
    }

    pub fn save_glossary(&self, into: &str, text: &str) -> Result<(), SettingsProblem> {
        self.change(|kept| {
            if text.trim().is_empty() {
                kept.glossaries.remove(into);
            } else {
                kept.glossaries.insert(into.into(), text.into());
            }
        })
    }

    pub fn hidden_warnings(&self) -> Vec<String> {
        self.kept().hidden_warnings.iter().cloned().collect()
    }

    /// Whether this warning is shown from now on.
    pub fn switch_warning(&self, warning: &str, on: bool) -> Result<(), SettingsProblem> {
        self.change(|kept| {
            if on {
                kept.hidden_warnings.remove(warning);
            } else {
                kept.hidden_warnings.insert(warning.into());
            }
        })
    }

    /// Whether the user wants to be told by the system when translations have ended.
    pub fn notifications(&self) -> bool {
        !self.kept().notifications_off
    }

    pub fn switch_notifications(&self, on: bool) -> Result<(), SettingsProblem> {
        self.change(|kept| kept.notifications_off = !on)
    }

    /// The language and the model that were chosen last.
    pub fn last_choice(&self) -> (Option<String>, Option<String>) {
        let kept = self.kept();
        (kept.last_into.clone(), kept.last_model.clone())
    }

    pub fn save_last_choice(&self, into: &str, model: &str) -> Result<(), SettingsProblem> {
        self.change(|kept| {
            kept.last_into = Some(into.into());
            kept.last_model = Some(model.into());
        })
    }

    /// Whether pages were read the fast way when this was chosen last.
    pub fn last_reading_was_fast(&self) -> bool {
        self.kept().last_reading_was_fast
    }

    pub fn save_last_reading(&self, fast: bool) -> Result<(), SettingsProblem> {
        self.change(|kept| kept.last_reading_was_fast = fast)
    }

    /// Where finished files go, if not beside their originals.
    pub fn output_folder(&self) -> Option<PathBuf> {
        self.kept().output_folder.as_ref().map(PathBuf::from)
    }

    /// `None` puts them beside their originals.
    pub fn save_output_folder(&self, folder: Option<&Path>) -> Result<(), SettingsProblem> {
        let folder = match folder {
            Some(folder) if !(folder.is_absolute() && folder.is_dir()) => {
                return Err(SettingsProblem::NoSuchFolder);
            }
            Some(folder) => Some(folder.to_str().ok_or(SettingsProblem::NoSuchFolder)?.into()),
            None => None,
        };
        self.change(|kept| kept.output_folder = folder)
    }

    /// Whether the app is light or dark, by a word of the caller's. `None` follows the system.
    pub fn appearance(&self) -> Option<String> {
        self.kept().appearance.clone()
    }

    pub fn save_appearance(&self, appearance: Option<&str>) -> Result<(), SettingsProblem> {
        self.change(|kept| kept.appearance = appearance.map(Into::into))
    }

    /// What the user wants text in pictures to be read with, by its name.
    pub fn text_recogniser(&self) -> Option<String> {
        self.kept().text_recogniser.clone()
    }

    pub fn save_text_recogniser(&self, name: &str) -> Result<(), SettingsProblem> {
        self.change(|kept| kept.text_recogniser = Some(name.into()))
    }

    /// The language and the model for files that are handed over without a window.
    pub fn preset(&self) -> (Option<String>, Option<String>) {
        let kept = self.kept();
        (kept.preset_into.clone(), kept.preset_model.clone())
    }

    pub fn save_preset(&self, into: &str, model: &str) -> Result<(), SettingsProblem> {
        self.change(|kept| {
            kept.preset_into = Some(into.into());
            kept.preset_model = Some(model.into());
        })
    }

    fn kept(&self) -> MutexGuard<'_, Kept> {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Changes the settings only when they could be saved too.
    fn change<Made>(
        &self,
        change: impl FnOnce(&mut Kept) -> Made,
    ) -> Result<Made, SettingsProblem> {
        let mut kept = self.kept();
        let mut changed = kept.clone();
        let made = change(&mut changed);
        let folder = self.file.parent().unwrap_or(Path::new("."));
        fs::create_dir_all(folder)?;
        let mut file = tempfile::NamedTempFile::new_in(folder)?;
        serde_json::to_writer_pretty(&mut file, &changed).map_err(io::Error::from)?;
        file.flush()?;
        file.as_file().sync_all()?;
        file.persist(&self.file).map_err(|error| error.error)?;
        *kept = changed;
        Ok(made)
    }
}

fn place_of(service: &OwnService) -> Option<String> {
    let address = ServiceAddress::new(&service.address).ok()?;
    Some(address.place())
}

/// How a key begins and ends. Of a short one it says nothing, since that would be too much of it.
fn hint_of(key: &ServiceKey) -> String {
    let signs: Vec<char> = key.secret().chars().collect();
    let (begins, ends) = match signs.len() {
        20.. => (&signs[..3], &signs[signs.len() - 4..]),
        _ => (&signs[..0], &signs[..0]),
    };
    let (begins, ends): (String, String) = (begins.iter().collect(), ends.iter().collect());
    format!("{begins}{}{ends}", "•".repeat(16))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn deepseek(key: Option<&str>) -> ServiceEntry {
        ServiceEntry {
            address: "https://api.deepseek.com".into(),
            models: vec!["deepseek-flash".into()],
            key: key.map(Into::into),
            ..ServiceEntry::default()
        }
    }

    fn opened(folder: &Path) -> (UserSettings, Arc<KeysInMemory>) {
        let keys = Arc::new(KeysInMemory::default());
        (UserSettings::open(folder, keys.clone()).unwrap(), keys)
    }

    #[test]
    fn of_a_key_only_the_beginning_and_the_end_are_kept_in_the_file() {
        let folder = tempfile::tempdir().unwrap();
        let (settings, keys) = opened(folder.path());
        let whole = "sk-0123456789abcdef9c1a";
        let id = settings.save_service(&deepseek(Some(whole))).unwrap();
        let hint = || settings.own_service(&id).unwrap().key_hint;
        assert_eq!(hint().unwrap(), "sk-••••••••••••••••9c1a");
        let file = fs::read_to_string(folder.path().join(FILE)).unwrap();
        assert!(!file.contains("0123"), "{file}");

        // Another name leaves the key and its hint as they are.
        let mut entry = deepseek(None);
        entry.id = Some(id.clone());
        settings.save_service(&entry).unwrap();
        assert_eq!(hint().unwrap(), "sk-••••••••••••••••9c1a");
        entry.key = Some("a-short-one".into());
        settings.save_service(&entry).unwrap();
        assert_eq!(hint().unwrap(), "•".repeat(16));

        // One that an earlier version has saved gets its hint when the key is needed.
        let mut service = settings.own_service(&id).unwrap();
        service.key_hint = None;
        settings
            .change(|kept| kept.own_services = vec![service.clone()])
            .unwrap();
        keys.save("api.deepseek.com", &ServiceKey::new(whole).unwrap())
            .unwrap();
        assert_eq!(hint(), None);
        settings.key_of(&service).unwrap();
        assert_eq!(hint().unwrap(), "sk-••••••••••••••••9c1a");
    }

    #[test]
    fn what_is_set_is_there_the_next_time_and_the_key_is_not_in_the_file() {
        let folder = tempfile::tempdir().unwrap();
        let (settings, keys) = opened(folder.path());
        let id = settings.save_service(&deepseek(Some("sk-secret"))).unwrap();
        settings.save_glossary("de", "hose = Schlauch").unwrap();
        settings.switch_warning("anotherModel", false).unwrap();
        settings.switch_warning("another", false).unwrap();
        settings.switch_warning("another", true).unwrap();
        settings.switch_notifications(false).unwrap();
        settings.save_last_choice("de", &id).unwrap();

        let file = fs::read_to_string(folder.path().join(FILE)).unwrap();
        assert!(!file.contains("sk-secret"), "{file}");

        let settings = UserSettings::open(folder.path(), keys).unwrap();
        let service = settings.own_service(&id).unwrap();
        assert_eq!(service.models, ["deepseek-flash"]);
        assert_eq!(
            (service.name.as_str(), service.has_key),
            ("api.deepseek.com", true)
        );
        assert_eq!(
            settings.key_of(&service).unwrap(),
            ServiceKey::new("sk-secret")
        );
        assert_eq!(settings.glossary("de"), "hose = Schlauch");
        assert_eq!(settings.glossary("fr"), "");
        assert_eq!(settings.hidden_warnings(), ["anotherModel"]);
        assert_eq!(settings.last_choice(), (Some("de".into()), Some(id)));
        assert!(!settings.notifications());
    }

    #[test]
    fn what_version_0_1_0_has_written_is_read_and_the_rest_is_not_set() {
        let folder = tempfile::tempdir().unwrap();
        let file = r#"{
          "ownModels": [],
          "glossaries": {"de": "hose = Schlauch"},
          "hiddenWarnings": ["anotherModel"],
          "lastInto": "zh",
          "lastModel": "local"
        }"#;
        fs::write(folder.path().join(FILE), file).unwrap();

        let (settings, _) = opened(folder.path());
        assert!(settings.own_services().is_empty());
        assert_eq!(settings.glossary("de"), "hose = Schlauch");
        assert_eq!(
            settings.last_choice(),
            (Some("zh".into()), Some("local".into()))
        );
        assert_eq!(settings.output_folder(), None);
        assert_eq!(settings.preset(), (None, None));
        assert_eq!(settings.appearance(), None);
        assert!(settings.notifications());
    }

    #[test]
    fn the_folder_for_finished_files_has_to_be_there() {
        let folder = tempfile::tempdir().unwrap();
        let (settings, keys) = opened(folder.path());
        assert_eq!(settings.output_folder(), None);
        for wrong in [Path::new("beside"), &folder.path().join("none")] {
            let refused = settings.save_output_folder(Some(wrong)).unwrap_err();
            assert_eq!(refused.to_string(), "This folder is not there.");
        }
        settings.save_output_folder(Some(folder.path())).unwrap();
        settings.save_preset("de", "local").unwrap();
        settings.save_text_recogniser("recognise-text").unwrap();

        let settings = UserSettings::open(folder.path(), keys).unwrap();
        assert_eq!(settings.output_folder().as_deref(), Some(folder.path()));
        assert_eq!(settings.preset(), (Some("de".into()), Some("local".into())));
        assert_eq!(
            settings.text_recogniser().as_deref(),
            Some("recognise-text")
        );
        settings.save_output_folder(None).unwrap();
        assert_eq!(settings.output_folder(), None);
    }

    #[test]
    fn a_key_goes_with_its_service_and_never_to_another_address() {
        let folder = tempfile::tempdir().unwrap();
        let (settings, keys) = opened(folder.path());
        let id = settings.save_service(&deepseek(Some("sk-one"))).unwrap();

        // More models and another name, without typing the key again.
        let same = settings
            .save_service(&ServiceEntry {
                id: Some(id.clone()),
                name: "Flash and more".into(),
                models: vec![
                    "deepseek-flash".into(),
                    " deepseek-v4-pro ".into(),
                    "deepseek-flash".into(),
                ],
                ..deepseek(None)
            })
            .unwrap();
        assert_eq!(same, id);
        let service = settings.own_service(&id).unwrap();
        assert_eq!(service.models, ["deepseek-flash", "deepseek-v4-pro"]);
        assert_eq!(
            (service.name.as_str(), service.has_key),
            ("Flash and more", true)
        );
        assert_eq!(settings.own_services().len(), 1);

        settings
            .save_service(&ServiceEntry {
                id: Some(id.clone()),
                address: "https://api.example.com".into(),
                ..deepseek(None)
            })
            .unwrap();
        let service = settings.own_service(&id).unwrap();
        assert!(!service.has_key);
        assert_eq!(settings.key_of(&service).unwrap(), None);
        assert_eq!(keys.key("api.deepseek.com").unwrap(), None);
    }

    #[test]
    fn a_service_goes_with_its_key_and_two_programs_here_are_two_services() {
        let folder = tempfile::tempdir().unwrap();
        let (settings, keys) = opened(folder.path());
        let near = |port: u16, key: Option<&str>| ServiceEntry {
            address: format!("http://localhost:{port}/v1"),
            ..deepseek(key)
        };
        let first = settings.save_service(&near(1234, Some("sk-one"))).unwrap();
        let second = settings.save_service(&near(11434, None)).unwrap();
        assert_ne!(first, second);
        assert!(!settings.own_service(&second).unwrap().has_key);

        settings.remove_service(&second).unwrap();
        assert!(keys.key("localhost:1234").unwrap().is_some());
        settings.remove_service(&first).unwrap();
        assert!(keys.key("localhost:1234").unwrap().is_none());
        assert!(settings.own_services().is_empty());
        assert!(settings.remove_service(&first).is_err());
    }

    #[test]
    fn what_cannot_be_a_service_is_refused_with_a_sentence_and_changes_nothing() {
        let folder = tempfile::tempdir().unwrap();
        let (settings, _) = opened(folder.path());
        let refused = [
            ServiceEntry {
                address: "deepseek".into(),
                ..deepseek(None)
            },
            ServiceEntry {
                models: vec![" ".into()],
                ..deepseek(None)
            },
            deepseek(Some(" ")),
        ];

        for entry in refused {
            let said = settings.save_service(&entry).unwrap_err().to_string();
            assert!(said.ends_with('.'), "{said}");
        }
        assert!(settings.own_services().is_empty());
        assert!(!folder.path().join(FILE).exists());

        settings.save_service(&deepseek(None)).unwrap();
        let again = ServiceEntry {
            address: "https://api.deepseek.com/v1/".into(),
            ..deepseek(None)
        };
        let said = settings.save_service(&again).unwrap_err().to_string();
        assert_eq!(said, "This address is set up already, as api.deepseek.com.");
    }

    #[test]
    fn a_damaged_file_is_put_aside_and_what_a_later_version_wrote_stays() {
        let folder = tempfile::tempdir().unwrap();
        fs::write(folder.path().join(FILE), "{ not settings").unwrap();
        let (settings, _) = opened(folder.path());
        assert!(settings.own_services().is_empty());
        let aside = fs::read_to_string(folder.path().join(DAMAGED)).unwrap();
        assert_eq!(aside, "{ not settings");

        fs::write(
            folder.path().join(FILE),
            r#"{"lastInto":"de","fromLater":[1]}"#,
        )
        .unwrap();
        let (settings, _) = opened(folder.path());
        settings.switch_warning("x", false).unwrap();
        let file = fs::read_to_string(folder.path().join(FILE)).unwrap();
        assert!(file.contains("fromLater"), "{file}");
    }
}
