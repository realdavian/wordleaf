//! The services of the user's own: which there are, which models they have, and whether they work.

use std::time::Duration;

use flows::StepFailure;
use network_access::{ServiceAddress, ServiceKey};
use translation::{
    ITranslationEngine, KNOWN_SERVICES, ModelProfile, Refused, Service, small_translation,
};
use user_settings::{ServiceEntry, SettingsProblem};

use crate::answers::{KnownService, OwnService, OwnServiceEntry};
use crate::models::profile_of;
use crate::{Problem, TranslationLibrary};

/// Long enough for a program on this computer to load a model first.
const A_CHECK_TAKES_AT_MOST: Duration = Duration::from_secs(90);

impl TranslationLibrary {
    /// The services that the app knows, by name.
    pub fn known_services() -> Vec<KnownService> {
        KNOWN_SERVICES
            .iter()
            .map(|service| KnownService {
                name: service.name.into(),
                address: service.address.into(),
                places: service.places(),
                has_key_page: service.key_page.is_some(),
            })
            .collect()
    }

    /// The page where a service that the app knows gives out keys.
    pub fn key_page(service: &str) -> Option<&'static str> {
        let mut known = KNOWN_SERVICES.iter();
        known.find(|known| known.name == service)?.key_page
    }

    pub fn own_services(&self) -> Vec<OwnService> {
        let own = self.settings.own_services().into_iter();
        own.map(|service| OwnService {
            id: service.id,
            name: service.name,
            address: service.address,
            models: service.models,
            has_key: service.has_key,
            key_hint: service.key_hint,
        })
        .collect()
    }

    /// The saved key of a service as it is, for the user who asks to see it. It is empty when there is none.
    pub fn own_service_key(&self, id: &str) -> Result<String, Problem> {
        let known = self.settings.own_service(id);
        let known = known.ok_or(SettingsProblem::NoSuchService)?;
        let address = ServiceAddress::new(&known.address).map_err(SettingsProblem::from)?;
        let key = self.models.key_of(&known, &address)?;
        Ok(key.map_or_else(String::new, |key| key.secret().into()))
    }

    /// The models that a service has for texts, as it says itself. Without a `key` the saved one of the service with
    /// this `id` is used, if it is for this address.
    pub async fn models_at(
        &self,
        id: Option<&str>,
        address: &str,
        key: Option<&str>,
    ) -> Result<Vec<String>, Problem> {
        let address = ServiceAddress::new(address).map_err(SettingsProblem::from)?;
        let service = Service {
            key: self.key_for(id, &address, key)?,
            address,
            model: String::new(),
        };
        let listed = self.models.service_engine(service).listed_models().await;
        listed.map_err(|failure| Problem(failure.to_string()))
    }

    /// Whether a service works as it is set up, found out with one small translation by one of its models. An error
    /// means that it cannot be saved like this; an answer says why it could be saved but does not work at the moment.
    pub async fn check_own_service(
        &self,
        entry: OwnServiceEntry,
    ) -> Result<Option<String>, Problem> {
        let entry = entry_for_settings(entry);
        let wanted = self.settings.checked(&entry)?;
        let before = self.settings.own_service(&wanted.id);
        let is_as_before = |known: &user_settings::OwnService| {
            entry.key.is_none() && known.address == wanted.address
        };
        let known_models = match before.filter(is_as_before) {
            Some(known) => known.models,
            None => Vec::new(),
        };
        let mut models = wanted.models.iter();
        let Some(model) = models.find(|model| !known_models.contains(model)) else {
            // Another name, or fewer models.
            return Ok(None);
        };
        let address = ServiceAddress::new(&wanted.address).map_err(SettingsProblem::from)?;
        let service = Service {
            key: self.key_for(entry.id.as_deref(), &address, entry.key.as_deref())?,
            address,
            model: model.clone(),
        };
        let profile = profile_of(&service);
        let engine = self.models.service_engine(service);
        let trying = self.small_translation(&engine, &profile);
        let why = match tokio::time::timeout(A_CHECK_TAKES_AT_MOST, trying).await {
            Ok(Ok(())) => return Ok(None),
            Ok(Err(problem)) => problem.0,
            Err(_) => format!("{} takes very long to answer.", engine.name()),
        };
        Ok(Some(why))
    }

    /// The key to use while a service is being set up: the one that was typed, or the saved one if it is for the same
    /// address.
    fn key_for(
        &self,
        id: Option<&str>,
        address: &ServiceAddress,
        typed: Option<&str>,
    ) -> Result<Option<ServiceKey>, Problem> {
        if let Some(typed) = typed.filter(|key| !key.trim().is_empty()) {
            let key = ServiceKey::new(typed).ok_or(SettingsProblem::NoKey)?;
            return Ok(Some(key));
        }
        let Some(known) = id.and_then(|id| self.settings.own_service(id)) else {
            return Ok(None);
        };
        let place = ServiceAddress::new(&known.address).map(|known| known.place());
        if place != Ok(address.place()) {
            return Ok(None);
        }
        self.models.key_of(&known, address)
    }

    /// Has a model translate a few words, to find out whether it can be used for documents.
    async fn small_translation(
        &self,
        engine: &dyn ITranslationEngine,
        profile: &ModelProfile,
    ) -> Result<(), Problem> {
        // The language that the user translates into, if a small English text can be translated into it.
        let wished = self.settings.last_choice().0;
        let into = [wished.as_deref(), Some("de")]
            .into_iter()
            .flatten()
            .filter(|code| *code != "en")
            .find_map(|code| profile.languages.find(code))
            .ok_or_else(|| Problem::new("The model has no language to try."))?;
        match small_translation(engine, profile, into).await {
            Ok(Ok(Some(_))) => Ok(()),
            Ok(Ok(None)) => Err(Problem(format!(
                "{} answered, but not in the form it was asked for, so it is no use for documents. Choose another model.",
                engine.name()
            ))),
            Ok(Err(Refused(why))) => Err(Problem(why)),
            Err(error) => Err(match error.downcast_ref::<StepFailure>() {
                Some(StepFailure::SkipUnit { .. }) => Problem(format!(
                    "{} refuses what the app asks. Choose another model.",
                    engine.name()
                )),
                _ => error.into(),
            }),
        }
    }

    /// Saves a new service or a changed one, and answers with its id.
    pub fn save_own_service(&self, entry: OwnServiceEntry) -> Result<String, Problem> {
        let saved = self.settings.save_service(&entry_for_settings(entry))?;
        self.models.lock();
        Ok(saved)
    }

    pub fn remove_own_service(&self, id: &str) -> Result<(), Problem> {
        self.settings.remove_service(id)?;
        self.models.lock();
        Ok(())
    }
}

/// Without a name of the user's own it has the one that the service is known by.
fn entry_for_settings(entry: OwnServiceEntry) -> ServiceEntry {
    let known = || {
        let address = ServiceAddress::new(&entry.address).ok()?;
        translation::KnownService::at(&address)
    };
    let name = match entry.name.trim() {
        "" => known().map_or("", |service| service.name),
        name => name,
    };
    ServiceEntry {
        name: name.into(),
        id: entry.id,
        address: entry.address,
        models: entry.models,
        key: entry.key.filter(|key| !key.trim().is_empty()),
    }
}
