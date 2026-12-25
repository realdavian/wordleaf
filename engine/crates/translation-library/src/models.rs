//! The models that can translate: the one on this computer and the user's own.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use model_download::ModelFiles;
use network_access::{NetworkAccess, ServiceAddress, ServiceKey};
use translation::{
    HY_MT3, HelperEngine, ITranslationEngine, LARGE_MODEL, MODEL_ON_THIS_COMPUTER, ModelProfile,
    Service, ServiceEngine,
};
use user_settings::{OwnService, UserSettings};

use crate::Problem;
use crate::answers::{LocalModelReadiness, LocalModelState, Model};
use crate::local_model_download::LocalModelDownload;

/// What the model on this computer is called in what is asked and saved here.
pub(crate) const LOCAL: &str = "local";

/// A model on this computer, run by a helper program.
#[derive(Debug, Clone)]
pub struct LocalModel {
    /// Its name for people.
    pub name: String,
    pub program: PathBuf,
    pub folder: PathBuf,
    /// Which files it has and where they are fetched from. `None` when the app cannot fetch it.
    pub files: Option<ModelFiles>,
}

impl LocalModel {
    /// How a saved job names it.
    pub fn saved_name(&self) -> String {
        let name = self.folder.file_name().unwrap_or(self.folder.as_os_str());
        name.to_string_lossy().into_owned()
    }

    /// Whether all its files are there or, where they are not known, its description and its weights.
    fn is_complete(&self) -> bool {
        if let Some(files) = &self.files {
            return files.are_in(&self.folder);
        }
        let has_weights = || {
            let files = std::fs::read_dir(&self.folder).ok()?;
            let mut names = files.filter_map(|file| Some(file.ok()?.path()));
            Some(names.any(|name| name.extension().is_some_and(|end| end == "safetensors")))
        };
        self.folder.join("config.json").is_file() && has_weights().unwrap_or(false)
    }

    /// The model, started when it is first asked for something.
    pub fn engine(&self) -> HelperEngine {
        // A folder may be a link, such as to a disk with more room; the program wants the folder itself.
        let folder = std::fs::canonicalize(&self.folder);
        let folder = folder.unwrap_or_else(|_| self.folder.clone());
        let arguments = [
            "serve".into(),
            "--model".into(),
            folder.to_string_lossy().into(),
        ];
        HelperEngine::new(&self.program, arguments, self.saved_name())
    }
}

/// How a model of the user's own is asked.
pub fn profile_of(service: &Service) -> ModelProfile {
    if service.address.is_on_this_computer() {
        MODEL_ON_THIS_COMPUTER
    } else {
        LARGE_MODEL
    }
}

/// One of the models that are set up.
#[derive(Clone)]
pub(crate) enum KnownModel {
    Local(LocalModel),
    /// The service is without its key.
    Own(OwnModel, Service),
}

/// One of the models that the user has chosen at a service of their own.
#[derive(Clone)]
pub(crate) struct OwnModel {
    id: String,
    name: String,
    /// The same for all of its models.
    service: Arc<OwnService>,
}

impl OwnModel {
    fn new(service: &Arc<OwnService>, model: &str) -> Self {
        Self {
            id: format!("{}/{model}", service.id),
            name: format!("{} / {model}", service.name),
            service: service.clone(),
        }
    }
}

impl KnownModel {
    pub(crate) fn id(&self) -> &str {
        match self {
            Self::Local(_) => LOCAL,
            Self::Own(model, _) => &model.id,
        }
    }

    pub(crate) fn name(&self) -> &str {
        match self {
            Self::Local(model) => &model.name,
            Self::Own(model, _) => &model.name,
        }
    }

    /// How a saved job names it.
    pub(crate) fn saved_name(&self) -> String {
        match self {
            Self::Local(model) => model.saved_name(),
            Self::Own(_, service) => service.name(),
        }
    }

    pub(crate) fn profile(&self) -> ModelProfile {
        match self {
            Self::Local(_) => HY_MT3,
            Self::Own(_, service) => profile_of(service),
        }
    }

    pub(crate) fn sends_to(&self) -> Option<&str> {
        match self {
            Self::Own(_, service) if !service.address.is_on_this_computer() => {
                Some(service.address.host())
            }
            _ => None,
        }
    }
}

pub(crate) struct Models {
    local: Option<LocalModel>,
    pub(crate) download: Option<Arc<LocalModelDownload>>,
    settings: Arc<UserSettings>,
    network: NetworkAccess,
    /// The keys that were needed since the app was started, by the place they are for. The system may ask the user each
    /// time one is taken out of its store.
    keys: Mutex<HashMap<String, ServiceKey>>,
}

impl Models {
    pub(crate) fn new(
        local: Option<LocalModel>,
        settings: Arc<UserSettings>,
        network: NetworkAccess,
    ) -> Self {
        let download = local.as_ref();
        Self {
            download: download.and_then(|model| LocalModelDownload::of(model, network.clone())),
            local,
            settings,
            network,
            keys: Mutex::default(),
        }
    }

    pub(crate) fn all(&self) -> Vec<KnownModel> {
        let mut all: Vec<_> = self
            .local
            .clone()
            .map(KnownModel::Local)
            .into_iter()
            .collect();
        for own in self.settings.own_services() {
            let Ok(address) = ServiceAddress::new(&own.address) else {
                continue;
            };
            let own = Arc::new(own);
            all.extend(own.models.iter().map(|model| {
                let service = Service {
                    address: address.clone(),
                    key: None,
                    model: model.clone(),
                };
                KnownModel::Own(OwnModel::new(&own, model), service)
            }));
        }
        all
    }

    pub(crate) fn by_id(&self, id: &str) -> Result<KnownModel, Problem> {
        let mut all = self.all().into_iter();
        all.find(|model| model.id() == id)
            .ok_or_else(|| Problem::new("This model is no longer there. Choose another one."))
    }

    /// The model that a saved job names.
    pub(crate) fn by_saved_name(&self, name: &str) -> Option<KnownModel> {
        self.all()
            .into_iter()
            .find(|model| model.saved_name() == name)
    }

    /// The same, for the window. A model that was removed since is still named.
    pub(crate) fn described(&self, saved_name: &str) -> Model {
        match self.by_saved_name(saved_name) {
            Some(model) => self.describe(&model),
            None => Model {
                id: saved_name.into(),
                name: saved_name.into(),
                sends_to: None,
                unavailable: Some("This model is no longer set up.".into()),
            },
        }
    }

    pub(crate) fn describe(&self, model: &KnownModel) -> Model {
        let state = self.local_state();
        let is_usable =
            !matches!(model, KnownModel::Local(_)) || state.state == LocalModelReadiness::Ready;
        Model {
            id: model.id().into(),
            name: model.name().into(),
            sends_to: model.sends_to().map(Into::into),
            unavailable: (!is_usable).then_some(state.what),
        }
    }

    pub(crate) fn local_state(&self) -> LocalModelState {
        let (state, what) = match &self.local {
            None => (
                LocalModelReadiness::NotForThisComputer,
                "The model on this computer needs a Mac with Apple silicon. Use a model of your own.".into(),
            ),
            Some(model) if !model.program.is_file() => (
                LocalModelReadiness::Missing,
                "The program that runs the model is missing. Install the app again.".into(),
            ),
            Some(model) if !model.is_complete() && self.download.is_some() => (
                LocalModelReadiness::Missing,
                "The model is not on this computer yet. Download it in Settings.".into(),
            ),
            Some(model) if !model.is_complete() => (
                LocalModelReadiness::Missing,
                format!("The model is not on this computer yet. It belongs in {}.", model.folder.display()),
            ),
            Some(_) => (LocalModelReadiness::Ready, "Ready to use.".into()),
        };
        let name = self.local.as_ref().map(|model| model.name.clone());
        LocalModelState {
            name: name.unwrap_or_else(|| "Model on this computer".into()),
            download: (state == LocalModelReadiness::Missing && self.has_its_program())
                .then(|| Some(self.download.as_ref()?.state()))
                .flatten(),
            state,
            what,
        }
    }

    fn has_its_program(&self) -> bool {
        let local = self.local.as_ref();
        local.is_some_and(|model| model.program.is_file())
    }

    /// Takes the key of a model out of the system's store, so that the model can be used.
    pub(crate) fn unlock(&self, model: &KnownModel) -> Result<(), Problem> {
        let KnownModel::Own(own, service) = model else {
            return Ok(());
        };
        self.key_of(&own.service, &service.address)?;
        Ok(())
    }

    /// The key of a service, from the system's store when it was not needed before.
    pub(crate) fn key_of(
        &self,
        own: &OwnService,
        address: &ServiceAddress,
    ) -> Result<Option<ServiceKey>, Problem> {
        if !own.has_key {
            return Ok(None);
        }
        let place = address.place();
        let known = self.keys().get(&place).cloned();
        if known.is_some() {
            return Ok(known);
        }
        let key = self.settings.key_of(own)?.ok_or_else(|| {
            Problem::new(format!(
                "The key for {place} is no longer there. Enter it again in Settings."
            ))
        })?;
        self.keys().insert(place, key.clone());
        Ok(Some(key))
    }

    /// A service as it is being set up, ready to be asked.
    pub(crate) fn service_engine(&self, service: Service) -> ServiceEngine {
        ServiceEngine::new(self.network.clone(), service)
    }

    /// Forgets the keys, after one has been changed or removed.
    pub(crate) fn lock(&self) {
        self.keys().clear();
    }

    /// The model ready to be asked. One on this computer is started for each document, so that it takes up memory only
    /// as long as it has work.
    pub(crate) fn engine(&self, model: &KnownModel) -> Arc<dyn ITranslationEngine> {
        match model {
            KnownModel::Local(model) => Arc::new(model.engine()),
            KnownModel::Own(own, service) => {
                let key = self.keys().get(&service.address.place()).cloned();
                let service = Service {
                    key: key.filter(|_| own.service.has_key),
                    ..service.clone()
                };
                Arc::new(self.service_engine(service))
            }
        }
    }

    fn keys(&self) -> std::sync::MutexGuard<'_, HashMap<String, ServiceKey>> {
        self.keys.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
