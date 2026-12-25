//! The library as the window uses it, with models that stand in at a service on this computer.
#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use stand_in_translators::{Asked, Reaction, StandInService, in_capitals};
use translation_library::answers::{
    Appearance, LocalModelReadiness, Outcome, OwnServiceEntry, PageReading, Side, StartRequest,
    TextState, Translation, TranslationState, UserAction, Warning,
};
use translation_library::{ITranslationListener, Problem, Setup, TranslationLibrary, news};
use user_settings::KeysInMemory;

struct Window {
    folder: tempfile::TempDir,
    library: Arc<TranslationLibrary>,
    told: Arc<Told>,
}

/// What the window was told.
#[derive(Default)]
struct Told {
    /// The ids of what has changed.
    changed: Mutex<Vec<String>>,
    ended: Mutex<Vec<Vec<Translation>>>,
    /// What was said about the model on this computer.
    news: Mutex<Vec<news::News>>,
}

impl ITranslationListener for Told {
    fn changed(&self, id: &str) {
        self.changed.lock().unwrap().push(id.into());
    }

    fn all_ended(&self, ended: &[Translation]) {
        self.ended.lock().unwrap().push(ended.to_vec());
    }

    fn local_model_changed(&self) {
        self.changed.lock().unwrap().push("local model".into());
    }

    fn local_model_ended(&self, news: &news::News) {
        self.news.lock().unwrap().push(news.clone());
    }
}

fn opened(folder: &Path, keys: Arc<KeysInMemory>, told: Arc<Told>) -> Arc<TranslationLibrary> {
    let setup = Setup {
        data: folder.join("data"),
        fonts: None,
        text_recognisers: Vec::new(),
        layout_finder: None,
        local_model: None,
        keys,
        runtime: tokio::runtime::Handle::current(),
    };
    TranslationLibrary::open(setup, told).unwrap()
}

impl Window {
    fn open() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let (keys, told) = (Arc::new(KeysInMemory::default()), Arc::<Told>::default());
        let library = opened(folder.path(), keys, told.clone());
        Self {
            folder,
            library,
            told,
        }
    }

    /// Writes a document of so many paragraphs.
    fn document(&self, name: &str, paragraphs: usize) -> PathBuf {
        let file = self.folder.path().join(name);
        let text: String = (1..=paragraphs)
            .map(|number| format!("This is paragraph number {number} of the document.\n\n"))
            .collect();
        std::fs::write(&file, text).unwrap();
        file
    }

    fn model(&self, name: &str, service: &StandInService, key: Option<&str>) -> String {
        let model = name.to_lowercase();
        let entry = OwnServiceEntry {
            id: None,
            name: name.into(),
            address: service.address(),
            models: vec![model.clone()],
            key: key.map(Into::into),
        };
        let id = self.library.save_own_service(entry).unwrap();
        format!("{id}/{model}")
    }

    fn start(&self, files: &[&Path], model: &str) -> Result<Vec<String>, Problem> {
        self.library.start(&StartRequest {
            files: files
                .iter()
                .map(|file| file.to_string_lossy().into_owned())
                .collect(),
            from: "en".into(),
            into: "sv".into(),
            model: model.into(),
            page_reading: PageReading::Accurate,
        })
    }

    fn translation(&self, id: &str) -> Translation {
        let all = self.library.translations().unwrap();
        all.into_iter()
            .find(|translation| translation.id == id)
            .unwrap()
    }

    async fn until(&self, id: &str, wanted: impl Fn(&Translation) -> bool) -> Translation {
        for _ in 0..1_000 {
            let translation = self.translation(id);
            if wanted(&translation) {
                return translation;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("it stayed at {:?}", self.translation(id));
    }

    /// Waits until the window was told so often that nothing runs any more, and gives what it was told last.
    async fn until_all_ended(&self, times: usize) -> Vec<Translation> {
        for _ in 0..1_000 {
            let ended = self.told.ended.lock().unwrap().clone();
            if ended.len() == times {
                return ended.into_iter().next_back().unwrap();
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("told {} times", self.told.ended.lock().unwrap().len());
    }

    async fn until_it_stands(&self, id: &str) -> Translation {
        let stands = [TranslationState::Stopped, TranslationState::Done];
        self.until(id, |translation| stands.contains(&translation.state))
            .await
    }
}

fn good(asked: &Asked) -> Reaction {
    Reaction::Says(in_capitals(asked.prompt()))
}

/// Answers the first request, and the others only when it is no longer slow. So a document stays half done for as long
/// as a test needs.
fn answering_once_while(is_slow: &Arc<AtomicBool>) -> StandInService {
    let (is_slow, has_answered) = (is_slow.clone(), AtomicBool::new(false));
    StandInService::start(move |asked| {
        if has_answered.swap(true, Ordering::SeqCst) {
            for _ in 0..1_000 {
                if !is_slow.load(Ordering::SeqCst) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        }
        good(asked)
    })
    .unwrap()
}

fn no_credit() -> Reaction {
    Reaction::Sends(
        402,
        "",
        r#"{"error":{"message":"Insufficient Balance"}}"#.into(),
    )
}

/// Gives this many good answers, and is out of credit from then on.
fn good_for(answers: usize) -> StandInService {
    let given = AtomicUsize::new(0);
    StandInService::start(move |asked| {
        if given.fetch_add(1, Ordering::SeqCst) < answers {
            good(asked)
        } else {
            no_credit()
        }
    })
    .unwrap()
}

#[tokio::test]
async fn the_first_sheet_is_a_picture_of_a_pdf_page_and_otherwise_the_file_itself() {
    let window = Window::open();
    let page = include_bytes!("../../file-formats/tests/fixtures/made-up-scan.pdf");
    let scan = window.folder.path().join("scan.pdf");
    std::fs::write(&scan, page).unwrap();
    let picture = window.library.first_sheet(&scan).unwrap();
    assert!(picture.starts_with(b"\x89PNG"), "not a picture");

    let text = window.document("text.md", 2);
    let content = std::fs::read(&text).unwrap();
    assert_eq!(window.library.first_sheet(&text), Ok(content));

    let gone = window.folder.path().join("gone.pdf");
    assert!(window.library.first_sheet(&gone).is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn documents_are_translated_one_after_another_and_put_beside_their_originals() {
    let window = Window::open();
    let service = StandInService::start(good).unwrap();
    let model = window.model("Capitals", &service, None);
    let (one, two) = (window.document("one.md", 3), window.document("two.md", 60));

    let looked = window.library.look_at(&[
        one.to_string_lossy().into_owned(),
        window
            .folder
            .path()
            .join("none.md")
            .to_string_lossy()
            .into_owned(),
    ]);
    assert_eq!((looked.files.len(), looked.refused.len()), (1, 1));
    assert_eq!(looked.files[0].language.as_deref(), Some("en"));
    assert!(looked.refused[0].why.contains("not there"));

    let ids = window.start(&[&one, &two], &model).unwrap();
    assert_eq!(ids.len(), 2);
    for (id, texts) in ids.iter().zip([3, 60]) {
        let done = window.until_it_stands(id).await;
        assert_eq!(done.state, TranslationState::Done, "{done:?}");
        assert_eq!(
            (done.texts, done.settled, done.kept_original),
            (texts, texts, 0)
        );
        assert_eq!(
            (done.from.name.as_str(), done.into.name.as_str()),
            ("English", "Swedish")
        );
        assert_eq!(done.model.name, "Capitals / capitals");
        assert!(done.started_at > 1_700_000_000);
        let progress = window.library.progress(id).unwrap();
        assert_eq!(progress.states, vec![TextState::Done; texts]);
        assert_eq!(
            progress
                .sheets
                .iter()
                .map(|sheet| sheet.texts.len())
                .sum::<usize>(),
            texts
        );
        assert!(window.told.changed.lock().unwrap().contains(id));
    }
    let output = window.library.output(&ids[0]).unwrap().unwrap();
    assert_eq!(
        output,
        std::path::absolute(one.with_file_name("one.translated.md")).unwrap()
    );
    let written = std::fs::read_to_string(output).unwrap();
    assert!(
        written.starts_with("THIS IS PARAGRAPH NUMBER 1"),
        "{written}"
    );

    // Both files are kept with it, also when the user's own are gone.
    std::fs::remove_file(&one).unwrap();
    let written = window.library.output(&ids[0]).unwrap().unwrap();
    std::fs::remove_file(&written).unwrap();
    // The window can say which file is missing.
    assert_eq!(window.library.output(&ids[0]).unwrap(), None);
    let listed = window.library.translations().unwrap();
    let one = listed.iter().find(|listed| listed.id == ids[0]).unwrap();
    assert_eq!(one.output.as_deref(), written.to_str());
    let kept = |side| std::fs::read_to_string(window.library.document(&ids[0], side).unwrap());
    assert!(kept(Side::Original).unwrap().starts_with("This is"));
    assert!(kept(Side::Translated).unwrap().starts_with("THIS IS"));

    let settings = window.library.settings();
    assert_eq!(settings.appearance, Appearance::System);
    for appearance in [Appearance::Dark, Appearance::Light, Appearance::System] {
        window.library.save_appearance(appearance).unwrap();
        assert_eq!(window.library.settings().appearance, appearance);
    }
    assert_eq!(settings.last_into.as_deref(), Some("sv"));
    assert_eq!(settings.last_model, Some(model));

    // Told once, when the last one had ended.
    let ended = window.until_all_ended(1).await;
    assert_eq!(ended.len(), 2);
    assert!(!window.library.is_busy());
    let news = news::of_ended(&ended).unwrap();
    assert_eq!(news.title, "2 documents are translated");
}

#[tokio::test(flavor = "multi_thread")]
async fn files_handed_over_without_the_window_are_translated_as_the_user_has_set_it_up() {
    let window = Window::open();
    let service = StandInService::start(good).unwrap();
    let model = window.model("Capitals", &service, None);
    let path = |file: &Path| file.to_string_lossy().into_owned();
    let document = path(&window.document("one.md", 3));
    let none = path(&window.folder.path().join("none.md"));

    // Without a preset nothing starts, and the reason says what to do.
    let refused = window
        .library
        .start_with_preset(std::slice::from_ref(&document));
    assert!(refused.unwrap_err().0.contains("Settings"));
    // A model that was only used last is not taken: nobody was asked whether the text may go there.
    let used = window.start(&[Path::new(&document)], &model).unwrap();
    window.until_it_stands(&used[0]).await;
    assert!(
        window
            .library
            .start_with_preset(std::slice::from_ref(&document))
            .is_err()
    );
    assert_eq!(window.library.translations().unwrap().len(), 1);

    assert!(window.library.save_preset("xx", &model).is_err());
    window.library.save_preset("sv", &model).unwrap();
    let answer = window
        .library
        .start_with_preset(&[none, document.clone()])
        .unwrap();
    assert_eq!((answer.started.len(), answer.refused.len()), (1, 1));
    assert_eq!(answer.refused[0].name, "none.md");
    assert_eq!(answer.started[0].into.name, "Swedish");
    assert_eq!(
        news::of_started(&answer).unwrap().title,
        "Translating one.md"
    );
    let done = window.until_it_stands(&answer.started[0].id).await;
    assert_eq!(done.state, TranslationState::Done);

    window.library.save_preset("en", &model).unwrap();
    let answer = window.library.start_with_preset(&[document]).unwrap();
    assert!(answer.started.is_empty());
    assert_eq!(answer.refused[0].why, "It is in English already.");
}

#[tokio::test(flavor = "multi_thread")]
async fn finished_files_go_to_the_folder_the_user_has_chosen_as_long_as_it_is_there() {
    let window = Window::open();
    let service = StandInService::start(good).unwrap();
    let model = window.model("Capitals", &service, None);
    let chosen = window.folder.path().join("translated");
    assert!(window.library.save_output_folder(Some(&chosen)).is_err());
    std::fs::create_dir(&chosen).unwrap();
    window.library.save_output_folder(Some(&chosen)).unwrap();
    assert_eq!(
        window.library.settings().output_folder.as_deref(),
        chosen.to_str()
    );

    let file = window.document("one.md", 3);
    let id = window.start(&[&file], &model).unwrap().remove(0);
    window.until_it_stands(&id).await;
    assert_eq!(
        window.library.output(&id).unwrap().unwrap(),
        chosen.join("one.translated.md")
    );

    std::fs::remove_dir_all(&chosen).unwrap();
    let id = window.start(&[&file], &model).unwrap().remove(0);
    window.until_it_stands(&id).await;
    let beside = std::path::absolute(file.with_file_name("one.translated.md")).unwrap();
    assert_eq!(window.library.output(&id).unwrap().unwrap(), beside);
}

#[tokio::test(flavor = "multi_thread")]
async fn what_the_user_has_stopped_is_no_news() {
    let window = Window::open();
    let is_slow = Arc::new(AtomicBool::new(true));
    let service = answering_once_while(&is_slow);
    let model = window.model("Slow", &service, None);
    let (one, two) = (window.document("one.md", 60), window.document("two.md", 3));
    let ids = window.start(&[&one, &two], &model).unwrap();
    window.until(&ids[0], |one| one.settled > 0).await;
    assert!(window.library.is_busy());

    let pausing = window.library.pause(&ids[0]);
    is_slow.store(false, Ordering::SeqCst);
    pausing.await.unwrap();
    let ended = window.until_all_ended(1).await;
    let names: Vec<_> = ended.iter().map(|ended| ended.name.as_str()).collect();
    assert_eq!(names, ["two.md"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refused_key_stops_it_and_it_goes_on_once_the_key_is_right() {
    let window = Window::open();
    let service = StandInService::start(|asked| match asked.key.as_deref() {
        Some("sk-right") => good(asked),
        _ => Reaction::Sends(401, "", r#"{"error":{"message":"no"}}"#.into()),
    })
    .unwrap();
    let model = window.model("Mine", &service, Some("sk-wrong"));
    let file = window.document("doc.md", 4);

    let id = window.start(&[&file], &model).unwrap().remove(0);
    let stopped = window.until_it_stands(&id).await;
    let stop = stopped.stop.unwrap();
    assert_eq!(stop.action, UserAction::CheckKey);
    assert!(
        !stop.was_asked_for && stop.why.contains("refused the key"),
        "{stop:?}"
    );

    let entry = OwnServiceEntry {
        id: Some(window.library.own_services()[0].id.clone()),
        name: "Mine".into(),
        address: service.address(),
        models: vec!["mine".into()],
        key: Some("sk-right".into()),
    };
    let why = window.library.check_own_service(entry.clone()).await;
    assert_eq!(why.unwrap(), None);
    window.library.save_own_service(entry).unwrap();
    assert!(!window.library.continuing(&id, &model).unwrap().differs);
    window.library.resume(&id, &model, false).unwrap();
    assert_eq!(
        window.until_it_stands(&id).await.state,
        TranslationState::Done
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn another_model_does_the_rest_or_everything_as_the_user_wants() {
    let window = Window::open();
    let (first, second) = (good_for(2), StandInService::start(good).unwrap());
    let one = window.model("One", &first, None);
    let two = window.model("Two", &second, None);
    let file = window.document("doc.md", 200);

    let id = window.start(&[&file], &one).unwrap().remove(0);
    let stopped = window.until_it_stands(&id).await;
    assert_eq!(stopped.stop.unwrap().action, UserAction::AddCredit);
    let so_far = stopped.settled;
    assert!(so_far > 0 && so_far < 200, "{so_far}");

    assert!(!window.library.continuing(&id, &one).unwrap().differs);
    let continuing = window.library.continuing(&id, &two).unwrap();
    assert!(continuing.differs);
    assert_eq!(continuing.made_by.len(), 1);
    assert_eq!(continuing.made_by[0].model, "One / one");
    assert_eq!(
        (continuing.made_by[0].texts, continuing.left),
        (so_far, 200 - so_far)
    );

    window.library.resume(&id, &two, false).unwrap();
    let done = window.until_it_stands(&id).await;
    assert_eq!((done.state, done.settled), (TranslationState::Done, 200));
    assert_eq!(done.model.name, "Two / two");
    let made_by = window.library.continuing(&id, &two).unwrap().made_by;
    let shares: Vec<_> = made_by
        .iter()
        .map(|made| (made.model.as_str(), made.texts))
        .collect();
    assert_eq!(shares, [("One / one", so_far), ("Two / two", 200 - so_far)]);

    window.library.resume(&id, &two, true).unwrap();
    window.until_it_stands(&id).await;
    let made_by = window.library.continuing(&id, &two).unwrap().made_by;
    let shares: Vec<_> = made_by
        .iter()
        .map(|made| (made.model.as_str(), made.texts))
        .collect();
    assert_eq!(shares, [("Two / two", 200)]);
}

#[tokio::test(flavor = "multi_thread")]
async fn what_runs_can_be_paused_and_removed_and_what_waits_too() {
    let window = Window::open();
    let is_slow = Arc::new(AtomicBool::new(true));
    let service = answering_once_while(&is_slow);
    let model = window.model("Slow", &service, None);
    let (one, two) = (window.document("one.md", 300), window.document("two.md", 2));

    let ids = window.start(&[&one, &two], &model).unwrap();
    let running = window
        .until(&ids[0], |translation| translation.settled > 0)
        .await;
    assert_eq!(running.state, TranslationState::Running);
    assert_eq!(window.translation(&ids[1]).state, TranslationState::Waiting);
    let states = window.library.progress(&ids[0]).unwrap().states;
    assert!(states.contains(&TextState::Working) && states.contains(&TextState::Done));
    assert!(
        window.library.resume(&ids[0], &model, false).is_err(),
        "it runs already"
    );

    window.library.pause(&ids[1]).await.unwrap();
    window.library.pause(&ids[0]).await.unwrap();
    for id in &ids {
        let paused = window.translation(id);
        assert_eq!(paused.state, TranslationState::Stopped);
        assert!(paused.stop.unwrap().was_asked_for);
    }

    window.library.resume(&ids[0], &model, false).unwrap();
    window
        .until(&ids[0], |translation| {
            translation.state == TranslationState::Running
        })
        .await;
    window.library.remove(&ids[0]).await.unwrap();
    assert_eq!(window.library.translations().unwrap().len(), 1);
    assert!(window.library.progress(&ids[0]).is_err());

    is_slow.store(false, Ordering::SeqCst);
    window.library.resume(&ids[1], &model, false).unwrap();
    assert_eq!(
        window.until_it_stands(&ids[1]).await.state,
        TranslationState::Done
    );
    let written = window.library.output(&ids[1]).unwrap().unwrap();
    window.library.remove(&ids[1]).await.unwrap();
    assert!(written.is_file(), "the finished file stays");
}

#[test]
fn after_the_app_was_closed_everything_stands_still_and_can_go_on() {
    let folder = tempfile::tempdir().unwrap();
    let (keys, told) = (Arc::new(KeysInMemory::default()), Arc::default());
    let is_slow = Arc::new(AtomicBool::new(true));
    let service = answering_once_while(&is_slow);
    let runtime = || tokio::runtime::Runtime::new().unwrap();

    let before = runtime();
    let (ids, model) = before.block_on(async {
        let library = opened(folder.path(), keys.clone(), Arc::clone(&told));
        let window = Window {
            folder: tempfile::tempdir().unwrap(),
            library,
            told: told.clone(),
        };
        let model = window.model("Slow", &service, None);
        let files = [("one.md", 300), ("two.md", 2)].map(|(name, paragraphs)| {
            let made = window.document(name, paragraphs);
            let file = folder.path().join(name);
            std::fs::copy(made, &file).unwrap();
            file
        });
        let ids = window.start(&[&files[0], &files[1]], &model).unwrap();
        window
            .until(&ids[0], |translation| translation.settled > 0)
            .await;
        (ids, model)
    });
    before.shutdown_timeout(Duration::from_secs(5));
    is_slow.store(false, Ordering::SeqCst);

    runtime().block_on(async {
        let library = opened(folder.path(), keys, Arc::clone(&told));
        let window = Window {
            folder: tempfile::tempdir().unwrap(),
            library,
            told,
        };
        for id in &ids {
            assert_eq!(window.translation(id).state, TranslationState::Stopped);
        }
        assert!(window.translation(&ids[0]).settled > 0);
        for id in &ids {
            window.library.resume(id, &model, false).unwrap();
            assert_eq!(
                window.until_it_stands(id).await.state,
                TranslationState::Done
            );
        }
    });
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_that_cannot_go_beside_its_original_is_kept_and_can_be_saved_elsewhere() {
    let window = Window::open();
    let service = StandInService::start(good).unwrap();
    let model = window.model("Capitals", &service, None);
    let gone = window.folder.path().join("gone");
    std::fs::create_dir(&gone).unwrap();
    let file = gone.join("doc.md");
    std::fs::rename(window.document("doc.md", 60), &file).unwrap();

    let id = window.start(&[&file], &model).unwrap().remove(0);
    std::fs::remove_dir_all(&gone).unwrap();
    let done = window.until_it_stands(&id).await;
    assert_eq!((done.state, done.output), (TranslationState::Done, None));
    assert_eq!(window.library.output(&id).unwrap(), None);

    let name = window.library.name_for_a_copy(&id).unwrap();
    assert_eq!(name, "doc.translated.md");
    let copy = window.folder.path().join(name);
    window.library.save_copy(&id, &copy).unwrap();
    assert!(copy.is_file());
    assert_eq!(window.library.output(&id).unwrap().unwrap(), copy);
}

#[tokio::test(flavor = "multi_thread")]
async fn texts_that_kept_their_original_are_told_with_their_place() {
    let window = Window::open();
    // It leaves out a number, and says nothing at all to the paragraph with "silence".
    let service = StandInService::start(|asked| {
        let prompt = asked.prompt();
        if prompt.contains("silence") {
            return Reaction::Says(String::new());
        }
        Reaction::Says(in_capitals(prompt).replace("2731", ""))
    })
    .unwrap();
    let model = window.model("Careless", &service, None);
    let file = window.folder.path().join("doc.md");
    let words = "that is long enough to be a real sentence";
    let text = format!(
        "# One\n\nA text {words}.\n\n# Two\n\nThe silence {words}.\n\n# Three\n\nThere are 2731 rows {words}.\n"
    );
    std::fs::write(&file, text).unwrap();

    let id = window.start(&[&file], &model).unwrap().remove(0);
    let done = window.until_it_stands(&id).await;
    let report = window.library.report(&id).unwrap();
    let kept: Vec<_> = report
        .iter()
        .filter(|text| text.outcome == Outcome::KeptOriginal)
        .collect();
    let doubtful: Vec<_> = report
        .iter()
        .filter(|text| text.outcome == Outcome::WorthChecking)
        .collect();
    let written = std::fs::read_to_string(window.library.output(&id).unwrap().unwrap()).unwrap();
    assert!(
        !kept.is_empty() && !doubtful.is_empty(),
        "{report:?} {written}"
    );
    assert_eq!(
        (done.kept_original, done.worth_checking),
        (kept.len(), doubtful.len())
    );
    assert!(
        kept.iter()
            .all(|text| !text.place.is_empty() && !text.reason.is_empty())
    );
    let states = window.library.progress(&id).unwrap().states;
    assert!(
        states.contains(&TextState::KeptOriginal) && states.contains(&TextState::WorthChecking)
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn what_cannot_be_done_is_said_and_changes_nothing() {
    let window = Window::open();
    let service = StandInService::start(good).unwrap();
    let model = window.model("Capitals", &service, None);
    let file = window.document("doc.md", 1);

    let missing = window.folder.path().join("missing.md");
    let refused = window.start(&[&file, &missing], &model).unwrap_err();
    assert!(refused.0.contains("not there"), "{refused}");
    assert!(window.library.translations().unwrap().is_empty());
    assert!(window.start(&[&file], "no such model").is_err());
    assert!(window.library.save_glossary("sv", " = nothing").is_err());
    assert!(window.library.progress("none").is_err());
    assert_eq!(
        window.library.local_model().state,
        LocalModelReadiness::NotForThisComputer
    );
    assert_eq!(service.asked().len(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn models_say_where_they_send_the_text_and_what_they_would_cost() {
    let window = Window::open();
    let library = &window.library;
    let save = |name: &str, address: &str, models: &[&str]| {
        let entry = OwnServiceEntry {
            id: None,
            name: name.into(),
            address: address.into(),
            models: models.iter().map(|model| (*model).into()).collect(),
            key: Some("sk-any".into()),
        };
        library.save_own_service(entry).unwrap()
    };
    let deepseek = save(
        "",
        "https://api.deepseek.com",
        &["deepseek-flash", "deepseek-v4-pro"],
    );
    let far = format!("{deepseek}/deepseek-flash");
    let near = save("Near", "http://localhost:11434/v1", &["qwen"]);
    let near = format!("{near}/qwen");
    let file = window.document("doc.md", 50).to_string_lossy().into_owned();

    let models = library.models();
    let models: Vec<_> = models
        .iter()
        .map(|model| (model.name.as_str(), model.sends_to.as_deref()))
        .collect();
    assert_eq!(
        models,
        [
            ("DeepSeek / deepseek-flash", Some("api.deepseek.com")),
            ("DeepSeek / deepseek-v4-pro", Some("api.deepseek.com")),
            ("Near / qwen", None)
        ]
    );
    let cost = library
        .estimate(std::slice::from_ref(&file), &far)
        .unwrap()
        .dollars
        .unwrap();
    assert!(cost > 0.0 && cost < 0.05, "{cost}");
    assert_eq!(library.estimate(&[file], &near).unwrap().dollars, None);

    let into = library.languages_into(&far).unwrap();
    assert!(into.windows(2).all(|pair| pair[0].name <= pair[1].name));

    library
        .switch_warning(Warning::AnotherModel, false)
        .unwrap();
    assert_eq!(library.settings().hidden_warnings, [Warning::AnotherModel]);
    library.switch_warning(Warning::AnotherModel, true).unwrap();
    assert!(library.settings().hidden_warnings.is_empty());
    assert!(library.settings().notifications);
    library.switch_notifications(false).unwrap();
    assert!(!library.settings().notifications);
    library.save_glossary("de", "hose = Schlauch").unwrap();
    assert_eq!(library.glossary("de"), "hose = Schlauch");

    library.remove_own_service(&deepseek).unwrap();
    assert_eq!(library.own_services().len(), 1);
    assert_eq!(library.models().len(), 1);
}

/// A service with two models that wants a key.
fn with_a_list() -> StandInService {
    StandInService::start(|asked| match (asked.key.as_deref(), asked.path.as_str()) {
        (Some("sk-right"), "/v1/models") => {
            let list = r#"{"data": [{"id": "one"}, {"id": "two"}, {"id": "embed"}]}"#;
            Reaction::Sends(200, "", list.into())
        }
        (Some("sk-right"), _) if asked.body["model"] == "gone" => {
            let no = r#"{"error": {"message": "The model gone does not exist"}}"#;
            Reaction::Sends(404, "", no.into())
        }
        (Some("sk-right"), _) => good(asked),
        _ => Reaction::Sends(401, "", "{}".into()),
    })
    .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_service_is_asked_for_its_models_and_the_saved_key_goes_nowhere_else() {
    let window = Window::open();
    let library = &window.library;
    let service = with_a_list();
    let address = service.address();

    let refused = library.models_at(None, &address, None).await.unwrap_err();
    assert!(refused.0.contains("needs a key"), "{refused}");
    let refused = library.models_at(None, &address, Some("sk-wrong")).await;
    assert!(refused.unwrap_err().0.contains("refused the key"));
    let models = library.models_at(None, &address, Some("sk-right")).await;
    assert_eq!(models.unwrap(), ["one", "two"]);
    assert!(library.models_at(None, "nowhere", None).await.is_err());

    let entry = OwnServiceEntry {
        id: None,
        name: String::new(),
        address: address.clone(),
        models: vec!["one".into()],
        key: Some("sk-right".into()),
    };
    let id = library.save_own_service(entry).unwrap();
    let models = library.models_at(Some(&id), &address, None).await;
    assert_eq!(models.unwrap(), ["one", "two"]);

    assert_eq!(library.own_service_key(&id).unwrap(), "sk-right");
    assert!(library.own_service_key("another").is_err());

    let other = with_a_list();
    let refused = library.models_at(Some(&id), &other.address(), None).await;
    assert!(refused.unwrap_err().0.contains("needs a key"));
    assert_eq!(other.asked()[0].key, None);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_service_is_checked_with_one_small_translation_and_only_when_it_has_changed() {
    let window = Window::open();
    let library = &window.library;
    let service = with_a_list();
    let entry = |id: Option<&String>, models: &[&str], key: Option<&str>| OwnServiceEntry {
        id: id.cloned(),
        name: "Mine".into(),
        address: service.address(),
        models: models.iter().map(|model| (*model).into()).collect(),
        key: key.map(Into::into),
    };

    let why = library
        .check_own_service(entry(None, &["one"], Some("sk-wrong")))
        .await;
    assert!(why.unwrap().unwrap().contains("refused the key"));
    let nothing_chosen = entry(None, &[], Some("sk-right"));
    assert!(library.check_own_service(nothing_chosen).await.is_err());
    let right = entry(None, &["one", "two"], Some("sk-right"));
    assert_eq!(library.check_own_service(right.clone()).await, Ok(None));
    assert_eq!(service.asked().len(), 2);
    assert_eq!(service.asked()[1].body["model"], "one");

    let id = library.save_own_service(right).unwrap();
    let fewer = entry(Some(&id), &["two"], None);
    assert_eq!(library.check_own_service(fewer).await, Ok(None));
    assert_eq!(service.asked().len(), 2, "nothing new to find out");
    let more = entry(Some(&id), &["one", "two", "gone"], None);
    let why = library.check_own_service(more).await.unwrap().unwrap();
    assert!(why.contains("no model called \"gone\""), "{why}");
    let twice = entry(None, &["one"], None);
    let refused = library.check_own_service(twice).await.unwrap_err();
    assert!(refused.0.contains("set up already, as Mine"), "{refused}");
}

#[test]
fn the_list_of_known_services_has_what_the_window_needs() {
    let known = TranslationLibrary::known_services();
    let named = |name: &str| known.iter().find(|service| service.name == name).unwrap();
    assert_eq!(named("DeepSeek").places, ["api.deepseek.com"]);
    assert!(named("DeepSeek").has_key_page && !named("Ollama").has_key_page);
    assert!(
        TranslationLibrary::key_page("DeepSeek")
            .unwrap()
            .starts_with("https://")
    );
    assert_eq!(TranslationLibrary::key_page("Ollama"), None);
    assert_eq!(TranslationLibrary::key_page("https://example.com"), None);
}

#[tokio::test(flavor = "multi_thread")]
async fn what_reads_scans_can_be_chosen_among_what_there_is() {
    let folder = tempfile::tempdir().unwrap();
    let with = |programs: &[&str]| {
        let setup = Setup {
            data: folder.path().join("data"),
            fonts: None,
            text_recognisers: programs.iter().map(PathBuf::from).collect(),
            layout_finder: None,
            local_model: None,
            keys: Arc::new(KeysInMemory::default()),
            runtime: tokio::runtime::Handle::current(),
        };
        TranslationLibrary::open(setup, Arc::<Told>::default()).unwrap()
    };
    let both = ["recognise-text", "recognise-text-paddleocr"];
    let library = with(&both);
    assert_eq!(library.settings().text_recognisers.len(), 2);
    let used = |library: &TranslationLibrary| library.settings().text_recogniser;
    assert_eq!(used(&library).as_deref(), Some(both[0]));
    assert!(library.save_text_recogniser("another").is_err());
    library.save_text_recogniser(both[1]).unwrap();
    drop(library);

    assert_eq!(used(&with(&both)).as_deref(), Some(both[1]));
    // On a computer without the chosen one, what there is reads them.
    assert_eq!(used(&with(&both[..1])).as_deref(), Some(both[0]));
    assert_eq!(used(&with(&[])), None);
}

#[tokio::test(flavor = "multi_thread")]
async fn pages_are_read_accurately_or_fast_as_was_chosen() {
    let folder = tempfile::tempdir().unwrap();
    let with = |layout_finder: Option<&str>| {
        let setup = Setup {
            data: folder.path().join("data"),
            fonts: Some(Path::new(env!("CARGO_MANIFEST_DIR")).join("../file-formats/tests/fonts")),
            text_recognisers: Vec::new(),
            layout_finder: layout_finder.map(PathBuf::from),
            local_model: None,
            keys: Arc::new(KeysInMemory::default()),
            runtime: tokio::runtime::Handle::current(),
        };
        let told = Arc::<Told>::default();
        let library = TranslationLibrary::open(setup, told.clone()).unwrap();
        Window {
            folder: tempfile::tempdir().unwrap(),
            library,
            told,
        }
    };
    // The program is not there, so a job shows whether it was to be used. Page 3 of the file has real text.
    let window = with(Some("no-such-program"));
    let service = StandInService::start(good).unwrap();
    let model = window.model("Capitals", &service, None);
    let (pdf, notes) = (
        folder.path().join("page.pdf"),
        folder.path().join("notes.md"),
    );
    std::fs::write(&notes, "The harbour is deep.\n").unwrap();
    let page = include_bytes!("../../file-formats/tests/fixtures/made-up-scan.pdf");
    std::fs::write(&pdf, page).unwrap();
    let files = [&pdf, &notes].map(|file| file.to_string_lossy().into_owned());
    let has_choice = |window: &Window| {
        let looked = window.library.look_at(&files).files;
        looked
            .iter()
            .map(|file| file.has_reading_choice)
            .collect::<Vec<_>>()
    };
    assert_eq!(has_choice(&window), [true, false]);
    let last = |window: &Window| window.library.settings().last_page_reading;
    assert_eq!(last(&window), PageReading::Accurate);

    let start = |window: &Window, reading: PageReading| {
        let request = StartRequest {
            files: files.to_vec(),
            from: "en".into(),
            into: "sv".into(),
            model: model.clone(),
            page_reading: reading,
        };
        window.library.start(&request).unwrap()
    };
    for (reading, of_pdf) in [
        (PageReading::Accurate, TranslationState::Stopped),
        (PageReading::Fast, TranslationState::Done),
    ] {
        let ids = start(&window, reading);
        let done = window.until_it_stands(&ids[0]).await;
        assert_eq!(done.state, of_pdf, "{reading:?}: {done:?}");
        let done = window.until_it_stands(&ids[1]).await;
        assert_eq!(done.state, TranslationState::Done, "{reading:?}: {done:?}");
        assert_eq!(last(&window), reading);
    }
    drop(window);

    // Without the program there is no choice, and nothing asks for it.
    let window = with(None);
    assert_eq!(has_choice(&window), [false, false]);
    let ids = start(&window, PageReading::Accurate);
    let done = window.until_it_stands(&ids[0]).await;
    assert_eq!(done.state, TranslationState::Done, "{done:?}");
}
