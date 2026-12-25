//! The model for this computer, fetched from a server that stands in for the real one.
#![allow(clippy::unwrap_used)]

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use network_access::ServiceAddress;
use stand_in_translators::{Asked, Reaction, StandInService};
use translation_library::answers::{LocalModelReadiness, ModelDownload, Translation};
use translation_library::news::News;
use translation_library::{
    ITranslationListener, LocalModel, ModelFile, ModelFiles, Setup, TranslationLibrary,
};
use user_settings::KeysInMemory;

const WEIGHTS: usize = 200_000;
/// Of as many zeros.
const FINGERPRINT: &str = "4cbbd9be0cba685835755f827758705db5a413c5494c34262cd25946a73e7582";

#[derive(Default)]
struct Told {
    changes: AtomicUsize,
    news: Mutex<Vec<News>>,
}

impl ITranslationListener for Told {
    fn changed(&self, _: &str) {}

    fn all_ended(&self, _: &[Translation]) {}

    fn local_model_changed(&self) {
        self.changes.fetch_add(1, Ordering::SeqCst);
    }

    fn local_model_ended(&self, news: &News) {
        self.news.lock().unwrap().push(news.clone());
    }
}

struct Computer {
    _folder: tempfile::TempDir,
    library: Arc<TranslationLibrary>,
    told: Arc<Told>,
}

impl Computer {
    fn with_model_from(service: &StandInService) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let program = folder.path().join("translate-text");
        std::fs::write(&program, "").unwrap();
        let told = Arc::<Told>::default();
        let setup = Setup {
            data: folder.path().join("data"),
            fonts: None,
            text_recognisers: Vec::new(),
            layout_finder: None,
            local_model: Some(LocalModel {
                name: "Small".into(),
                program,
                folder: folder.path().join("models").join("small"),
                files: Some(ModelFiles {
                    address: ServiceAddress::new(&service.address()).unwrap(),
                    files: vec![ModelFile {
                        name: "model.safetensors".into(),
                        size: WEIGHTS as u64,
                        fingerprint: FINGERPRINT.into(),
                    }],
                }),
            }),
            keys: Arc::new(KeysInMemory::default()),
            runtime: tokio::runtime::Handle::current(),
        };
        let library = TranslationLibrary::open(setup, told.clone()).unwrap();
        Self {
            _folder: folder,
            library,
            told,
        }
    }

    fn download(&self) -> ModelDownload {
        self.library.local_model().download.unwrap()
    }

    fn why_unavailable(&self) -> Option<String> {
        self.library.models()[0].unavailable.clone()
    }

    async fn until(&self, what: &str, is_so: impl Fn(&Self) -> bool) {
        for _ in 0..500 {
            if is_so(self) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("never {what}: {:?}", self.library.local_model());
    }

    async fn news(&self) -> News {
        self.until("told", |computer| {
            !computer.told.news.lock().unwrap().is_empty()
        })
        .await;
        self.told.news.lock().unwrap().remove(0)
    }
}

fn weights(at_most: Option<usize>) -> Reaction {
    Reaction::SendsFile(Arc::new(vec![0; WEIGHTS]), at_most)
}

#[tokio::test(flavor = "multi_thread")]
async fn once_it_is_fetched_the_model_can_be_chosen() {
    let service = StandInService::start(|_| weights(None)).unwrap();
    let computer = Computer::with_model_from(&service);
    let before = computer.download();
    assert_eq!((before.size, before.fetched), (WEIGHTS as u64, 0));
    assert!(!before.is_running && before.problem.is_none());
    assert!(computer.why_unavailable().unwrap().contains("Download it"));

    computer.library.download_local_model().unwrap();
    // A second click while it runs.
    computer.library.download_local_model().unwrap();

    let news = computer.news().await;
    assert!(news.is_good && news.title == "Small is ready", "{news:?}");
    let state = computer.library.local_model();
    assert_eq!(state.state, LocalModelReadiness::Ready);
    assert_eq!(state.download, None);
    assert_eq!(computer.why_unavailable(), None);
    assert!(!computer.library.is_busy());
    assert!(computer.told.changes.load(Ordering::SeqCst) >= 2);
    computer.library.download_local_model().unwrap();
    computer
        .library
        .discard_local_model_download()
        .await
        .unwrap();
    assert_eq!(computer.why_unavailable(), None, "a whole model stays");
    assert_eq!(service.asked().len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn it_can_be_paused_and_goes_on_where_it_was() {
    let is_slow = Arc::new(AtomicBool::new(true));
    let slow = is_slow.clone();
    let service = StandInService::start(move |asked: &Asked| {
        match (slow.load(Ordering::SeqCst), asked.from) {
            (false, _) => weights(None),
            (true, None) => weights(Some(50_000)),
            (true, Some(_)) => Reaction::IsSilent(Duration::from_secs(30)),
        }
    })
    .unwrap();
    let computer = Computer::with_model_from(&service);

    computer.library.download_local_model().unwrap();
    computer
        .until("silent", |_| service.asked().len() == 2)
        .await;
    assert!(computer.download().is_running && computer.library.is_busy());
    computer.library.pause_local_model_download().await;

    let paused = computer.download();
    assert!(!paused.is_running && paused.problem.is_none());
    assert!((1..=50_000).contains(&paused.fetched), "{paused:?}");
    assert!(!computer.library.is_busy());
    assert!(computer.told.news.lock().unwrap().is_empty());

    is_slow.store(false, Ordering::SeqCst);
    computer.library.download_local_model().unwrap();
    assert!(computer.news().await.is_good);
    let last = service.asked().pop().unwrap();
    assert_eq!(last.from, Some(paused.fetched as usize));
}

#[tokio::test(flavor = "multi_thread")]
async fn what_went_wrong_is_told_and_what_was_fetched_can_be_removed() {
    let service = StandInService::start(|asked| match asked.from {
        None => weights(Some(50_000)),
        Some(_) => Reaction::Sends(404, "", String::new()),
    })
    .unwrap();
    let computer = Computer::with_model_from(&service);

    computer.library.download_local_model().unwrap();
    let news = computer.news().await;

    assert!(!news.is_good && news.body.contains("404"), "{news:?}");
    let stopped = computer.download();
    assert_eq!(stopped.problem, Some(news.body));
    assert!(stopped.fetched > 0 && !stopped.is_running);

    computer
        .library
        .discard_local_model_download()
        .await
        .unwrap();
    let removed = computer.download();
    assert_eq!((removed.fetched, removed.problem), (0, None));
}
