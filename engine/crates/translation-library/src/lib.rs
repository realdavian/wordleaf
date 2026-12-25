//! Everything the app window asks of the engine: looking at files, translating them one after another, how far each is,
//! and what the user has set. The window only shows what it is told here.
//!
//! A translation is a saved job. What is running is saved as it goes, so the library is the same after the app was
//! closed or killed.

pub mod answers;
mod document_job;
mod listener;
mod local_model_download;
mod looking;
mod models;
pub mod news;
mod problem;
mod running;
mod services;
mod sheets;
mod text_recognisers;
mod texts;

use std::collections::HashMap;
use std::convert::Infallible;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime};

use document_steps::{FILE_TYPE, SOURCE_PATH, read_document, write_document};
use file_formats::{FileProblem, WritingSettings, load_file, recognise};
use flows::{Flow, FlowStep, StepCatalog, StopCause};
use jobs::{JobRunner, JobRunnerError, RunOptions, why_stopped};
use network_access::NetworkAccess;
use page_pictures::{ILayoutFinder, ITextRecogniser, LayoutProgram, find_layout, recognise_pages};
use storage::{JobId, JobRecord, JobState, JobStorage, StorageError, translated_name};
use tokio::runtime::Handle;
use translation::{
    GLOSSARY, Glossary, Language as KnownLanguage, LanguagesOfModel, MODEL, TRANSLATE, tokens_for,
    translate_step_with,
};
use user_settings::{IKeyStore, UserSettings};

use crate::answers::{
    Appearance, Continuing, Doing, Estimate, Language, LocalModelReadiness, LocalModelState,
    LookedAt, MadeBy, Model, PageReading, Progress, RefusedFile, ReportedText, Settings, Side,
    StartRequest, StartedWithPreset, Stop, Translation, TranslationState, UserAction, Warning,
};
pub use crate::document_job::{
    LAYOUT, READ, RECOGNISE, TRANSLATE_TEXTS, WRITE, document_flow, finished_file,
    pages_to_recognise, setting_of, text_setting_of,
};
pub use crate::listener::ITranslationListener;
use crate::looking::{Looked, look_at, name_of};
use crate::models::{KnownModel, LOCAL, Models};
pub use crate::models::{LocalModel, profile_of};
pub use crate::problem::Problem;
use crate::running::Running;
use crate::text_recognisers::TextRecognisers;
use crate::texts::Texts;
pub use model_download::{ModelFile, ModelFiles};

/// The window is told of changes at most this often.
const BETWEEN_HINTS: Duration = Duration::from_millis(250);

/// So many documents are remembered after they were looked at, to say what they would cost.
const DOCUMENTS_REMEMBERED: usize = 20;

/// Where everything is, and what this computer can do.
pub struct Setup {
    /// The folder for the jobs and the settings.
    pub data: PathBuf,
    /// The folder of the fonts that a PDF is written with.
    pub fonts: Option<PathBuf>,
    /// The programs that read text in pictures, the one that is used without a choice first.
    pub text_recognisers: Vec<PathBuf>,
    /// The program that finds the parts of pages. Without it all are read the fast way.
    pub layout_finder: Option<PathBuf>,
    /// `None` on a computer that cannot run it.
    pub local_model: Option<LocalModel>,
    pub keys: Arc<dyn IKeyStore>,
    /// Where translations are run.
    pub runtime: Handle,
}

/// What was seen in files, with the time and size of each then.
type Remembered = HashMap<PathBuf, (Option<SystemTime>, u64, Arc<Looked>)>;

pub struct TranslationLibrary {
    storage: Arc<JobStorage>,
    settings: Arc<UserSettings>,
    models: Arc<Models>,
    text_recognisers: TextRecognisers,
    layout_finder: Option<Arc<dyn ILayoutFinder>>,
    fonts: Option<PathBuf>,
    runner: JobRunner,
    running: Arc<Running>,
    texts: Texts,
    remembered: Mutex<Remembered>,
    /// What has ended since the listener was told that everything has.
    ended: Mutex<Vec<Translation>>,
    runtime: Handle,
    listener: Arc<dyn ITranslationListener>,
}

impl TranslationLibrary {
    pub fn open(
        setup: Setup,
        listener: Arc<dyn ITranslationListener>,
    ) -> Result<Arc<Self>, Problem> {
        let storage = Arc::new(JobStorage::open(&setup.data)?);
        // What waited for its turn when the app was closed stands still like the one that was running: nothing starts, and
        // nothing is sent, without the user.
        for job in storage.jobs()? {
            if job.state == JobState::Queued {
                storage.set_state(&job.id, JobState::Interrupted, None, None)?;
            }
        }
        let settings = Arc::new(UserSettings::open(&setup.data, setup.keys)?);
        let network = NetworkAccess::new()
            .ok_or_else(|| Problem::new("This computer allows no secure connections."))?;
        let models = Arc::new(Models::new(setup.local_model, settings.clone(), network));
        let text_recognisers = TextRecognisers::of_programs(setup.text_recognisers);

        let layout_finder = setup
            .layout_finder
            .map(|program| Arc::new(LayoutProgram::new(program)) as Arc<dyn ILayoutFinder>);

        let known = models.clone();
        let translate = translate_step_with(move |name| {
            let model = known.by_saved_name(name)?;
            Some((known.engine(&model), model.profile()))
        });
        let steps = [
            read_document(),
            translate,
            write_document(setup.fonts.clone()),
        ];
        let recognising = (!text_recognisers.is_empty())
            .then(|| recognise_pages(text_recognisers.all().to_vec()));
        let finding_layouts = layout_finder.clone().map(find_layout);
        let steps = steps.into_iter().chain(recognising).chain(finding_layouts);
        let catalog = StepCatalog::new(steps).map_err(|error| Problem(error.to_string()))?;
        Ok(Arc::new(Self {
            runner: JobRunner::new(storage.clone(), catalog),
            texts: Texts::new(storage.clone()),
            storage,
            settings,
            models,
            text_recognisers,
            layout_finder,
            fonts: setup.fonts,
            running: Arc::default(),
            remembered: Mutex::default(),
            ended: Mutex::default(),
            runtime: setup.runtime,
            listener,
        }))
    }

    /// Reads the files, which can take seconds for a long PDF.
    pub fn look_at(&self, files: &[String]) -> LookedAt {
        // Side by side: each keeps one core busy.
        let looked: Vec<(&String, Result<Looked, FileProblem>)> = std::thread::scope(|scope| {
            let mut all = Vec::with_capacity(files.len());
            for some in files.chunks(4) {
                let threads: Vec<_> = some
                    .iter()
                    .map(|file| {
                        (
                            file,
                            scope.spawn(move || self.look_at_file(Path::new(file))),
                        )
                    })
                    .collect();
                for (file, thread) in threads {
                    // A file that makes a reader panic is one that cannot be read.
                    let looked = thread.join().unwrap_or(Err(FileProblem::Unreadable));
                    all.push((file, looked));
                }
            }
            all
        });
        let mut answer = LookedAt::default();
        for (path, looked) in looked {
            match looked {
                Ok(looked) => {
                    answer.files.push(looked.file.clone());
                    self.remember(Path::new(path), looked);
                }
                Err(problem) => answer.refused.push(RefusedFile {
                    path: path.clone(),
                    name: name_of(Path::new(path)),
                    why: problem.to_string(),
                }),
            }
        }
        answer
    }

    /// What the window shows the first sheet of a file with: for a file with pages the first one as a picture (PNG), and
    /// otherwise the file itself, which the window draws.
    pub fn first_sheet(&self, file: &Path) -> Result<Vec<u8>, Problem> {
        let sheet = || {
            let content = load_file(file)?;
            match recognise(file, &content)?.pictures {
                Some(pictures) => pictures.small_picture(&content, 1, false)?.png(),
                None => Ok(content),
            }
        };
        sheet().map_err(|problem: FileProblem| Problem::new(problem.to_string()))
    }

    fn look_at_file(&self, path: &Path) -> Result<Looked, FileProblem> {
        let (reads_pictures, finds_layouts) = (
            !self.text_recognisers.is_empty(),
            self.layout_finder.is_some(),
        );
        look_at(path, reads_pictures, finds_layouts)
    }

    fn remember(&self, path: &Path, looked: Looked) -> Arc<Looked> {
        let mut remembered = self
            .remembered
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if remembered.len() >= DOCUMENTS_REMEMBERED {
            remembered.clear();
        }
        let (changed, size) = age_and_size(path);
        let looked = Arc::new(looked);
        remembered.insert(path.into(), (changed, size, looked.clone()));
        looked
    }

    /// What was seen in the file, unless it has changed since.
    fn remembered(&self, path: &Path) -> Option<Arc<Looked>> {
        let remembered = self
            .remembered
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let (changed, size, looked) = remembered.get(path)?;
        ((*changed, *size) == age_and_size(path)).then(|| looked.clone())
    }

    pub fn models(&self) -> Vec<Model> {
        let all = self.models.all();
        all.iter()
            .map(|model| self.models.describe(model))
            .collect()
    }

    pub fn languages_into(&self, model: &str) -> Result<Vec<Language>, Problem> {
        Ok(by_name(self.models.by_id(model)?.profile().languages))
    }

    pub fn languages_from(&self) -> Vec<Language> {
        by_name(LanguagesOfModel::AllKnown)
    }

    /// What the service asks for all the files at most. Nothing is said when the price is not known, or when a file has
    /// pages whose text is not known yet.
    pub fn estimate(&self, files: &[String], model: &str) -> Result<Estimate, Problem> {
        let model = self.models.by_id(model)?;
        let KnownModel::Own(_, service) = &model else {
            return Ok(Estimate { dollars: None });
        };
        let profile = model.profile();
        let mut dollars = Some(0.0);
        for file in files {
            let path = Path::new(file);
            let looked = match self.remembered(path) {
                Some(looked) => looked,
                None => self.remember(path, self.look_at_file(path)?),
            };
            let is_all_known = looked.file.picture_pages == 0;
            let cost = service.cost(tokens_for(&looked.document, &profile));
            let cost = cost.filter(|_| is_all_known);
            dollars = dollars.zip(cost).map(|(sum, cost)| sum + cost);
        }
        Ok(Estimate { dollars })
    }

    /// Starts a translation for each file, one after another, and answers with their ids. When one of them cannot be
    /// started, none is.
    pub fn start(self: &Arc<Self>, request: &StartRequest) -> Result<Vec<String>, Problem> {
        let model = self.models.by_id(&request.model)?;
        let into = language_into(&model, &request.into)?;
        let reading = request.page_reading;
        let made = self.start_with(&request.files, &request.from, into.code, &model, reading)?;
        // It is only a convenience, so a full disk does not keep the translation from starting.
        let _ = self.settings.save_last_choice(into.code, model.id());
        let _ = self
            .settings
            .save_last_reading(reading == PageReading::Fast);
        Ok(made)
    }

    /// Translates files that were handed over without the window, as the user has set it up. An error is a sentence about
    /// the preset: then nothing was started, and the user has to choose.
    pub fn start_with_preset(
        self: &Arc<Self>,
        files: &[String],
    ) -> Result<StartedWithPreset, Problem> {
        let (into, model) = self.settings.preset();
        let into = into.or_else(|| self.settings.last_choice().0);
        let into =
            into.ok_or_else(|| Problem::new("Choose the language to translate into in Settings."))?;
        // Never the model that was used last: it may send the text away, and nobody was asked.
        let model = self.models.by_id(model.as_deref().unwrap_or(LOCAL))?;
        if let Some(why) = self.models.describe(&model).unavailable {
            return Err(Problem(why));
        }
        let into = language_into(&model, &into)?;
        self.models.unlock(&model)?;

        let looked = self.look_at(files);
        let mut answer = StartedWithPreset {
            refused: looked.refused,
            ..StartedWithPreset::default()
        };
        for file in looked.files {
            let from = file.language.as_deref().unwrap_or("en");
            let started = if from == into.code {
                Err(Problem(format!("It is in {} already.", into.name)))
            } else {
                let files = std::slice::from_ref(&file.path);
                self.start_with(files, from, into.code, &model, self.last_page_reading())
            };
            match started {
                Ok(ids) => {
                    for id in ids {
                        let job = self.record(&id.as_str().into())?;
                        answer.started.push(self.translation(&job)?);
                    }
                }
                Err(Problem(why)) => answer.refused.push(RefusedFile {
                    path: file.path,
                    name: file.name,
                    why,
                }),
            }
        }
        Ok(answer)
    }

    fn start_with(
        self: &Arc<Self>,
        files: &[String],
        from: &str,
        into: &str,
        model: &KnownModel,
        reading: PageReading,
    ) -> Result<Vec<String>, Problem> {
        self.models.unlock(model)?;
        let glossary = Glossary::read(&self.settings.glossary(into))?;
        let mut made = Vec::with_capacity(files.len());
        for file in files {
            match self.make_job(Path::new(file), from, into, model, reading, &glossary) {
                Ok(job) => made.push(job),
                Err(problem) => {
                    for job in &made {
                        let _ = self.storage.delete_job(job);
                    }
                    return Err(problem);
                }
            }
        }
        self.remembered
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
        for job in &made {
            self.run(job, self.options_for(model))?;
        }
        Ok(made.iter().map(|job| job.as_str().to_owned()).collect())
    }

    fn make_job(
        &self,
        file: &Path,
        from: &str,
        into: &str,
        model: &KnownModel,
        reading: PageReading,
        glossary: &Glossary,
    ) -> Result<JobId, Problem> {
        let content = load_file(file)?;
        let file_type = recognise(file, &content)?;
        let has_pictures = !pages_to_recognise(file_type, &content)?.is_empty();
        let chosen = self.settings.text_recogniser();
        let recogniser = has_pictures
            .then(|| self.text_recognisers.for_language(chosen.as_deref(), from))
            .flatten();
        if recogniser.is_none() && self.remembered(file).is_none() {
            file_type.reader.read(&content)?;
        }
        file_type.writer.check(&WritingSettings {
            target_language: into.into(),
            fonts: self.fonts.clone(),
            ..WritingSettings::default()
        })?;
        let mut translating =
            FlowStep::new(TRANSLATE_TEXTS, TRANSLATE).setting(MODEL, model.saved_name());
        if !glossary.is_empty() {
            translating = translating.setting(GLOSSARY, glossary.as_setting());
        }
        let source = std::path::absolute(file).map_err(|_| FileProblem::Missing)?;
        let layout_finder = self
            .layout_finder
            .as_deref()
            .filter(|_| reading == PageReading::Accurate && file_type.pictures.is_some());
        let flow = document_flow(file_type, &source, recogniser, layout_finder, translating);
        Ok(self.runner.create_job(&flow, file, from, into)?)
    }

    /// The user has chosen the model, and has seen where it sends the text.
    fn options_for(&self, model: &KnownModel) -> RunOptions {
        RunOptions {
            allows_sending_off_the_computer: model.sends_to().is_some(),
            ..RunOptions::default()
        }
    }

    /// Runs the job when its turn comes, and puts the finished file where it belongs.
    fn run(self: &Arc<Self>, job: &JobId, options: RunOptions) -> Result<(), Problem> {
        // On the list before this returns, so that the window never sees it standing still in between.
        let on_the_list = self.running.list(job);
        let mut on_the_list = on_the_list.ok_or_else(|| Problem::new("It is running already."))?;
        self.tell(job);
        let (library, job) = (self.clone(), job.clone());
        self.runtime.spawn(async move {
            on_the_list.until_the_others_are_in_line().await;
            let (noting, noted) = (library.running.clone(), job.clone());
            let run = library
                .runner
                .run(&job, options, move |event| noting.note(&noted, &event));
            let ended = tokio::select! {
                // The run is asked first and so takes its place in the line; then the next one may.
                biased;
                ended = run => ended,
                never = async {
                    on_the_list.is_in_line();
                    library.tell_news(&job).await
                } => match never {},
            };
            library.after_the_run(&job, ended).await;
            drop(on_the_list);
            library.tell(&job);
            library.note_the_end(&job);
        });
        Ok(())
    }

    /// Tells the window of what changes, as long as it is waited for.
    async fn tell_news(&self, job: &JobId) -> Infallible {
        loop {
            tokio::time::sleep(BETWEEN_HINTS).await;
            if self.running.is_news(job) {
                self.tell(job);
            }
        }
    }

    async fn after_the_run(self: &Arc<Self>, job: &JobId, ended: Result<JobState, JobRunnerError>) {
        match ended {
            Ok(JobState::Done) => {
                let (library, job) = (self.clone(), job.clone());
                let delivering = tokio::task::spawn_blocking(move || library.deliver(&job));
                if !matches!(delivering.await, Ok(Ok(()))) {
                    // The window then offers to save a copy.
                    tracing::warn!("a finished file could not be put beside its original");
                }
            }
            Ok(_) => {}
            Err(error) => {
                tracing::error!("a run ended with an error");
                let (cause, why) = (StopCause::Unexpected.name(), error.to_string());
                let _ = self
                    .storage
                    .set_state(job, JobState::Paused, Some(cause), Some(&why));
            }
        }
    }

    fn tell(&self, job: &JobId) {
        self.listener.changed(job.as_str());
    }

    /// Whether anything is translated or waits for its turn, or the model for this computer is on its way.
    pub fn is_busy(&self) -> bool {
        let download = self.models.download.as_ref();
        !self.running.is_empty() || download.is_some_and(|download| download.is_running())
    }

    fn note_the_end(&self, job: &JobId) {
        // One that was removed while it ran is no longer there, and there is nothing to tell of it.
        let ended = self.record(job).and_then(|job| self.translation(&job));
        let mut all = self.ended.lock().unwrap_or_else(PoisonError::into_inner);
        if let Ok(translation) = ended {
            let was_asked_for = |stop: &Stop| stop.was_asked_for;
            if !translation.stop.as_ref().is_some_and(was_asked_for) {
                all.push(translation);
            }
        }
        if !self.running.is_empty() || all.is_empty() {
            return;
        }
        let ended = std::mem::take(&mut *all);
        drop(all);
        self.listener.all_ended(&ended);
    }

    /// Puts the finished file into the folder that the user has chosen, or beside the original when there is none or it
    /// cannot be written to, as when its disk is not connected.
    fn deliver(&self, job: &JobId) -> Result<(), Problem> {
        let record = self.record(job)?;
        let original = original_of(&record);
        let (written, _) = finished_file(&self.storage, job)?.ok_or(StorageError::NoSuchJob)?;
        let name = translated_name(&original);
        let content = std::fs::read(written)?;
        let put = |wanted: &Path| self.storage.deliver(&content, wanted, false, job);
        let chosen = self.settings.output_folder();
        let chosen = chosen.filter(|folder| folder.is_dir());
        let file = match chosen.and_then(|folder| put(&folder.join(&name)).ok()) {
            Some(file) => file,
            None => put(&original.with_file_name(&name))?,
        };
        self.storage.set_output(job, Some(&file))?;
        Ok(())
    }

    /// Every translation, oldest first.
    pub fn translations(&self) -> Result<Vec<Translation>, Problem> {
        let jobs = self.storage.jobs()?;
        jobs.iter().map(|job| self.translation(job)).collect()
    }

    fn translation(&self, job: &JobRecord) -> Result<Translation, Problem> {
        let standing = self.running.standing(&job.id);
        let state = match &standing {
            Some(standing) if standing.doing == Doing::Waiting => TranslationState::Waiting,
            Some(_) => TranslationState::Running,
            None if job.state == JobState::Done => TranslationState::Done,
            None => TranslationState::Stopped,
        };
        let counts = self
            .texts
            .counts(&job.id, state == TranslationState::Done)?;
        let doing = standing.map(|standing| standing.doing);
        let of_pages = standing.filter(|_| doing == Some(Doing::ReadingPictures));
        let model = text_setting_of(job, MODEL).unwrap_or_default();
        Ok(Translation {
            id: job.id.as_str().into(),
            name: name_of(&original_of(job)),
            file_type: text_setting_of(job, FILE_TYPE).unwrap_or_default(),
            from: language(&job.source_language),
            into: language(&job.target_language),
            model: self.models.described(&model),
            state,
            doing,
            texts: of_pages.map_or(counts.texts, |standing| standing.units),
            settled: of_pages.map_or(counts.settled, |standing| standing.settled),
            kept_original: counts.kept_original,
            worth_checking: counts.worth_checking,
            started_at: job.made_at,
            seconds_left: standing
                .filter(|standing| standing.doing == Doing::Translating)
                .and_then(|standing| standing.seconds_left),
            stop: (state == TranslationState::Stopped).then(|| stop_of(job)),
            output: job
                .output
                .as_deref()
                .map(|file| file.to_string_lossy().into_owned()),
        })
    }

    pub fn progress(&self, id: &str) -> Result<Progress, Problem> {
        let job = self.record(&id.into())?;
        Ok(self.texts.progress(&job.id, self.is_done(&job))?)
    }

    /// The texts of which there is something to tell.
    pub fn report(&self, id: &str) -> Result<Vec<ReportedText>, Problem> {
        let job = self.record(&id.into())?;
        Ok(self.texts.report(&job.id, self.is_done(&job))?)
    }

    fn is_done(&self, job: &JobRecord) -> bool {
        job.state == JobState::Done && self.running.standing(&job.id).is_none()
    }

    /// Answers when it stands still.
    pub async fn pause(&self, id: &str) -> Result<(), Problem> {
        let job = JobId::from(id);
        self.runner.pause(&job)?;
        self.running.until_ended(&job).await;
        Ok(())
    }

    /// What there is to know before it goes on with this model.
    pub fn continuing(&self, id: &str, model: &str) -> Result<Continuing, Problem> {
        let job = self.record(&id.into())?;
        let model = self.models.by_id(model)?.saved_name();
        let mut made_by: Vec<MadeBy> = Vec::new();
        let mut differs = false;
        for work in self.runner.finished_work(&job.id)? {
            for share in work.shares {
                let made_with = share.settings.text(MODEL).unwrap_or_default();
                differs |= made_with != model;
                let name = self.models.described(made_with).name;
                match made_by.iter_mut().find(|known| known.model == name) {
                    Some(known) => known.texts += share.units,
                    None => made_by.push(MadeBy {
                        model: name,
                        texts: share.units,
                    }),
                }
            }
        }
        let counts = self.texts.counts(&job.id, self.is_done(&job))?;
        let made: usize = made_by.iter().map(|made| made.texts).sum();
        Ok(Continuing {
            left: counts.texts.saturating_sub(made),
            made_by,
            differs,
        })
    }

    /// Goes on from where it stands, with the texts that kept their original as well. `redo` also does again what another
    /// model has translated.
    pub fn resume(self: &Arc<Self>, id: &str, model: &str, redo: bool) -> Result<(), Problem> {
        let job = self.record(&id.into())?;
        let model = self.models.by_id(model)?;
        language_into(&model, &job.target_language)?;
        self.models.unlock(&model)?;
        let mut flow = Flow::decode(&job.flow).map_err(|error| Problem(error.to_string()))?;
        for step in &mut flow.steps {
            if step.type_name == TRANSLATE {
                step.settings
                    .insert(MODEL.into(), model.saved_name().into());
            }
        }
        let flow = flow.encode().map_err(|error| Problem(error.to_string()))?;
        self.storage.set_flow(&job.id, &flow)?;
        // Whoever resumes after reading that finished work would be done again wants that.
        let was_told = why_stopped(&job)
            .is_some_and(|stop| stop.cause == StopCause::FinishedWorkWouldBeRedone);
        let options = RunOptions {
            redoing_with_new_settings: redo,
            redoing_costly_work: redo || was_told,
            trying_skipped_units_again: true,
            ..self.options_for(&model)
        };
        self.run(&job.id, options)
    }

    /// Removes it with everything that is saved of it. A finished file stays where it is.
    pub async fn remove(&self, id: &str) -> Result<(), Problem> {
        let job = JobId::from(id);
        self.runner.cancel(&job)?;
        self.running.until_ended(&job).await;
        self.runner.delete(&job)?;
        self.texts.forget(&job);
        self.tell(&job);
        Ok(())
    }

    /// Where one of the two files is kept with the translation. It is there also when the user has moved theirs.
    pub fn document(&self, id: &str, side: Side) -> Result<PathBuf, Problem> {
        let job = self.record(&id.into())?;
        match side {
            Side::Original => Ok(self.storage.source_file(&job)),
            Side::Translated => {
                let finished = finished_file(&self.storage, &job.id)?;
                finished
                    .map(|(file, _)| file)
                    .ok_or_else(|| Problem::new("It is not finished, so there is no file yet."))
            }
        }
    }

    /// Where the finished file is. `None` when it is no longer there.
    pub fn output(&self, id: &str) -> Result<Option<PathBuf>, Problem> {
        let job = self.record(&id.into())?;
        Ok(job.output.filter(|file| file.is_file()))
    }

    /// What a copy of the finished file is called, if the user does not say otherwise.
    pub fn name_for_a_copy(&self, id: &str) -> Result<String, Problem> {
        let job = self.record(&id.into())?;
        let name = translated_name(&original_of(&job));
        Ok(name.to_string_lossy().into_owned())
    }

    /// Writes the finished file to where the user has chosen, also over a file that is there.
    pub fn save_copy(&self, id: &str, to: &Path) -> Result<(), Problem> {
        let job = self.record(&id.into())?;
        let finished = finished_file(&self.storage, &job.id)?;
        let (written, _) =
            finished.ok_or_else(|| Problem::new("It is not finished, so there is no file yet."))?;
        let content = std::fs::read(written)?;
        let file = self.storage.deliver(&content, to, true, &job.id)?;
        if !job.output.is_some_and(|output| output.is_file()) {
            self.storage.set_output(&job.id, Some(&file))?;
            self.tell(&job.id);
        }
        Ok(())
    }

    pub fn local_model(&self) -> LocalModelState {
        self.models.local_state()
    }

    /// Fetches the model for this computer, or goes on with it where it was stopped.
    pub fn download_local_model(&self) -> Result<(), Problem> {
        if self.local_model().state == LocalModelReadiness::Ready {
            return Ok(());
        }
        let download = self.models.download.as_ref();
        let download = download
            .ok_or_else(|| Problem::new("The app does not know where to find the model."))?;
        download.start(&self.runtime, self.listener.clone());
        Ok(())
    }

    /// Stops fetching it. What is there stays for the next time.
    pub async fn pause_local_model_download(&self) {
        if let Some(download) = &self.models.download {
            download.stop().await;
        }
    }

    /// Stops fetching it and removes what is there.
    pub async fn discard_local_model_download(&self) -> Result<(), Problem> {
        match &self.models.download {
            Some(download) => download.discard().await,
            None => Ok(()),
        }
    }

    pub fn glossary(&self, into: &str) -> String {
        self.settings.glossary(into)
    }

    /// Saves the user's words for translations into a language. They are used from the next document on.
    pub fn save_glossary(&self, into: &str, text: &str) -> Result<(), Problem> {
        Glossary::read(text)?;
        Ok(self.settings.save_glossary(into, text)?)
    }

    fn last_page_reading(&self) -> PageReading {
        if self.settings.last_reading_was_fast() {
            PageReading::Fast
        } else {
            PageReading::Accurate
        }
    }

    pub fn settings(&self) -> Settings {
        let (last_into, last_model) = self.settings.last_choice();
        let hidden = self.settings.hidden_warnings();
        let (preset_into, preset_model) = self.settings.preset();
        let output_folder = self.settings.output_folder();
        let recogniser = self.settings.text_recogniser();
        let recogniser = self.text_recognisers.chosen(recogniser.as_deref());
        Settings {
            hidden_warnings: hidden
                .iter()
                .filter_map(|name| Warning::from_name(name))
                .collect(),
            last_into,
            last_model,
            last_page_reading: self.last_page_reading(),
            output_folder: output_folder.map(|folder| folder.to_string_lossy().into_owned()),
            preset_into,
            preset_model,
            appearance: Appearance::from_name(self.settings.appearance().as_deref()),
            notifications: self.settings.notifications(),
            text_recognisers: self.text_recognisers.describe(),
            text_recogniser: recogniser.map(ITextRecogniser::name),
        }
    }

    /// What reads text in pictures from now on, where it can read the language.
    pub fn save_text_recogniser(&self, id: &str) -> Result<(), Problem> {
        if !self
            .text_recognisers
            .describe()
            .iter()
            .any(|one| one.id == id)
        {
            return Err(Problem::new("This is not on this computer."));
        }
        Ok(self.settings.save_text_recogniser(id)?)
    }

    /// Where finished files go from now on. `None` puts them beside their originals.
    pub fn save_output_folder(&self, folder: Option<&Path>) -> Result<(), Problem> {
        Ok(self.settings.save_output_folder(folder)?)
    }

    pub fn save_appearance(&self, appearance: Appearance) -> Result<(), Problem> {
        Ok(self.settings.save_appearance(appearance.name())?)
    }

    /// What files are translated into and with that are handed over without the window.
    pub fn save_preset(&self, into: &str, model: &str) -> Result<(), Problem> {
        let known = self.models.by_id(model)?;
        let into = language_into(&known, into)?;
        Ok(self.settings.save_preset(into.code, known.id())?)
    }

    /// Whether this warning is shown from now on.
    pub fn switch_warning(&self, warning: Warning, on: bool) -> Result<(), Problem> {
        Ok(self.settings.switch_warning(warning.name(), on)?)
    }

    /// Whether the user is told by the system when translations have ended.
    pub fn switch_notifications(&self, on: bool) -> Result<(), Problem> {
        Ok(self.settings.switch_notifications(on)?)
    }

    fn record(&self, job: &JobId) -> Result<JobRecord, Problem> {
        let record = self.storage.job(job)?;
        record.ok_or_else(|| Problem::new("This translation is no longer there."))
    }
}

/// Where the original was when the job was made.
fn original_of(job: &JobRecord) -> PathBuf {
    let path = text_setting_of(job, SOURCE_PATH).filter(|path| !path.is_empty());
    path.unwrap_or_else(|| job.source_name.clone()).into()
}

fn age_and_size(path: &Path) -> (Option<SystemTime>, u64) {
    let about = std::fs::metadata(path).ok();
    let changed = about.as_ref().and_then(|about| about.modified().ok());
    (changed, about.map_or(0, |about| about.len()))
}

/// In the order in which people look for them.
fn by_name(languages: LanguagesOfModel) -> Vec<Language> {
    let mut all: Vec<Language> = languages.all().map(described).collect();
    all.sort_by(|one, other| one.name.cmp(&other.name));
    all
}

fn described(language: KnownLanguage) -> Language {
    Language {
        code: language.code.into(),
        name: language.name.into(),
    }
}

fn language(code: &str) -> Language {
    KnownLanguage::of(code).map_or_else(
        || Language {
            code: code.into(),
            name: code.into(),
        },
        described,
    )
}

fn language_into(model: &KnownModel, code: &str) -> Result<KnownLanguage, Problem> {
    model.profile().languages.find(code).ok_or_else(|| {
        let (model, language) = (model.name(), language(code).name);
        Problem(format!(
            "{model} cannot translate into {language}. Choose another model."
        ))
    })
}

fn stop_of(job: &JobRecord) -> Stop {
    let Some(stop) = why_stopped(job) else {
        return Stop {
            why: "It is not complete.".into(),
            what_to_do: flows::UserAction::Resume.sentence().into(),
            action: UserAction::Resume,
            was_asked_for: false,
        };
    };
    let action = stop.action();
    Stop {
        what_to_do: match stop.cause {
            // The button that is there does what has to be allowed.
            StopCause::FinishedWorkWouldBeRedone => "Resume to have it done again.".into(),
            _ => action.sentence().into(),
        },
        action: action.into(),
        was_asked_for: matches!(
            stop.cause,
            StopCause::PausedByUser | StopCause::CancelledByUser
        ),
        why: stop.why,
    }
}
