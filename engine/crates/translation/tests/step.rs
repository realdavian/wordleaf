//! The translating step in a whole job, with the real reader, writer and runner, and an engine that answers as
//! each test tells it to.
#![allow(clippy::unwrap_used, clippy::panic)]

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use document_steps::{
    DOCUMENT, FILE_TYPE, Outcome, READ_DOCUMENT, Report, WRITE_DOCUMENT, read_document,
    write_document,
};
use flows::{Flow, FlowStep, StepCatalog, StepError, StepFailure, StepFuture, StopCause};
use jobs::{JobRunner, RunOptions, why_stopped};
use network_access::{NetworkAccess, ServiceAddress};
use stand_in_translators::{Reaction, StandInService, in_capitals};
use storage::{JobId, JobState, JobStorage, StoredResult};
use translation::{
    Answer, Deliver, Ended, GLOSSARY, Glossary, HY_MT3, ITranslationEngine, LARGE_MODEL, MODEL,
    ModelProfile, Refused, Service, ServiceEngine, TRANSLATE, translate_step,
};

type Reply = Box<dyn FnMut(&str) -> Result<Result<Answer, Refused>, StepFailure> + Send>;

/// Asks `reply` for each prompt, the last one first, and notes them.
struct Scripted {
    reply: Mutex<Reply>,
    prompts: Arc<Mutex<Vec<String>>>,
}

impl ITranslationEngine for Scripted {
    fn name(&self) -> String {
        "scripted".into()
    }

    fn sends_off_the_computer(&self) -> Option<String> {
        None
    }

    fn answer<'a>(
        &'a self,
        prompts: &'a [String],
        deliver: &'a mut Deliver<'a>,
    ) -> StepFuture<'a, ()> {
        Box::pin(async move {
            for (number, prompt) in prompts.iter().enumerate().rev() {
                self.prompts.lock().unwrap().push(prompt.clone());
                let reply = (self.reply.lock().unwrap())(prompt).map_err(StepError::from)?;
                deliver(number, reply)?;
            }
            Ok(())
        })
    }
}

fn finished(text: impl Into<String>) -> Result<Result<Answer, Refused>, StepFailure> {
    Ok(Ok(Answer {
        text: text.into(),
        ended: Ended::Finished,
    }))
}

/// The text of a prompt, without its instruction.
fn text_of(prompt: &str) -> &str {
    prompt.split_once("\n\n").unwrap().1
}

fn is_second_try(prompt: &str) -> bool {
    prompt.contains("Note that you should only")
}

struct Work {
    _folder: tempfile::TempDir,
    storage: Arc<JobStorage>,
    prompts: Arc<Mutex<Vec<String>>>,
    runner: JobRunner,
    job: JobId,
}

impl Work {
    fn new(document: &str, into: &str, reply: Reply) -> Self {
        Self::with(HY_MT3, document, into, reply)
    }

    fn with(profile: ModelProfile, document: &str, into: &str, reply: Reply) -> Self {
        Self::with_glossary(profile, "", document, into, reply)
    }

    fn with_glossary(
        profile: ModelProfile,
        glossary: &str,
        document: &str,
        into: &str,
        reply: Reply,
    ) -> Self {
        let prompts = Arc::<Mutex<Vec<String>>>::default();
        let engine = Scripted {
            reply: Mutex::new(reply),
            prompts: prompts.clone(),
        };
        let work = Self::over(Arc::new(engine), profile, document, into, glossary);
        Self { prompts, ..work }
    }

    fn over(
        engine: Arc<dyn ITranslationEngine>,
        profile: ModelProfile,
        document: &str,
        into: &str,
        glossary: &str,
    ) -> Self {
        let glossary = Glossary::read(glossary).unwrap();
        let folder = tempfile::tempdir().unwrap();
        let file: PathBuf = folder.path().join("a.md");
        std::fs::write(&file, document).unwrap();
        let storage = Arc::new(JobStorage::open(&folder.path().join("data")).unwrap());
        let model = engine.name();
        let steps = [
            read_document(),
            translate_step(engine, profile),
            write_document(None),
        ];
        let runner = JobRunner::new(storage.clone(), StepCatalog::new(steps).unwrap());
        let flow = Flow::straight(
            "translate",
            [
                FlowStep::new("read", READ_DOCUMENT).setting(FILE_TYPE, "Markdown"),
                FlowStep::new("translate", TRANSLATE)
                    .setting(MODEL, model.as_str())
                    .setting(GLOSSARY, glossary.as_setting()),
                FlowStep::new("write", WRITE_DOCUMENT),
            ],
        );
        let job = runner.create_job(&flow, &file, "en", into).unwrap();
        Self {
            _folder: folder,
            storage,
            prompts: Arc::default(),
            runner,
            job,
        }
    }

    async fn run(&self) -> JobState {
        self.runner
            .run(&self.job, RunOptions::default(), |_| {})
            .await
            .unwrap()
    }

    fn written(&self) -> (String, Report) {
        let list = self.storage.unit_list("write", &self.job).unwrap().unwrap();
        let Some(StoredResult::File { path, data, .. }) =
            self.storage.stored(DOCUMENT, &list).unwrap()
        else {
            panic!("no file was written");
        };
        (
            std::fs::read_to_string(path).unwrap(),
            serde_json::from_slice(&data).unwrap(),
        )
    }

    fn prompts(&self) -> Vec<String> {
        std::mem::take(&mut self.prompts.lock().unwrap())
    }
}

const DOCUMENT_WITH_MARKS: &str =
    "# Start\n\nRead [the docs](a.md) of `cargo` now.\n\nIt is **quick**.\n";

#[tokio::test(start_paused = true)]
async fn a_document_comes_back_translated_with_its_marks() {
    let work = Work::new(
        DOCUMENT_WITH_MARKS,
        "de",
        Box::new(|prompt| finished(text_of(prompt).to_uppercase())),
    );

    assert_eq!(work.run().await, JobState::Done);

    let (written, report) = work.written();
    assert_eq!(
        written,
        "# START\n\nREAD [THE DOCS](a.md) OF `cargo` NOW.\n\nIT IS **QUICK**.\n"
    );
    assert!(report.is_complete());
    let prompts = work.prompts();
    assert_eq!(prompts.len(), 3);
    assert!(
        prompts
            .iter()
            .all(|prompt| prompt.contains("into German") && !is_second_try(prompt))
    );
    assert!(
        prompts
            .iter()
            .any(|prompt| prompt.ends_with("\n\nRead <1>the docs</1> of <2/> now."))
    );
}

#[tokio::test(start_paused = true)]
async fn what_is_wrong_is_asked_once_more_in_other_words_and_the_better_answer_is_kept() {
    let work = Work::new(
        DOCUMENT_WITH_MARKS,
        "de",
        Box::new(|prompt| match (text_of(prompt), is_second_try(prompt)) {
            // The link is lost, then there.
            (text, false) if text.starts_with("Read") => finished("LIES DIE DOCS."),
            // The bold is lost, then everything.
            (text, false) if text.starts_with("It") => finished("ES IST SCHNELL."),
            (text, true) if text.starts_with("It") => finished(""),
            (text, _) => finished(text.to_uppercase()),
        }),
    );

    assert_eq!(work.run().await, JobState::Done);

    let (written, report) = work.written();
    assert_eq!(
        written,
        "# START\n\nREAD [THE DOCS](a.md) OF `cargo` NOW.\n\nES IST SCHNELL.\n"
    );
    assert_eq!(report.kept_original(), 0);
    assert_eq!(report.reported.len(), 1, "the lost bold is reported");
    assert_eq!(work.prompts().len(), 5);
}

#[tokio::test(start_paused = true)]
async fn a_text_without_a_usable_translation_keeps_its_original_and_the_reason_is_told() {
    let work = Work::new(
        DOCUMENT_WITH_MARKS,
        "de",
        Box::new(|prompt| match text_of(prompt) {
            text if text.starts_with("Read") => {
                Ok(Err(Refused("It is too long for the model.".into())))
            }
            text => finished(text.to_uppercase()),
        }),
    );

    assert_eq!(work.run().await, JobState::Done);

    let (written, report) = work.written();
    assert_eq!(
        written,
        "# START\n\nRead [the docs](a.md) of `cargo` now.\n\nIT IS **QUICK**.\n"
    );
    assert_eq!(report.kept_original(), 1);
    assert_eq!(report.reported[0].reason, "It is too long for the model.");
}

#[tokio::test(start_paused = true)]
async fn a_model_that_cannot_run_pauses_the_job_and_what_was_done_is_not_asked_again() {
    let broken = Arc::new(Mutex::new(true));
    let is_broken = broken.clone();
    let mut answered = 0;
    let work = Work::new(
        DOCUMENT_WITH_MARKS,
        "de",
        Box::new(move |prompt| {
            answered += 1;
            if answered > 1 && *is_broken.lock().unwrap() {
                return Err(StepFailure::StopJob {
                    cause: StopCause::NeedsAttention,
                    why: "The model is gone.".into(),
                });
            }
            finished(text_of(prompt).to_uppercase())
        }),
    );

    assert_eq!(work.run().await, JobState::Paused);
    let record = work.storage.job(&work.job).unwrap().unwrap();
    assert_eq!(why_stopped(&record).unwrap().why, "The model is gone.");
    let first = work.prompts().remove(0);

    *broken.lock().unwrap() = false;
    assert_eq!(work.run().await, JobState::Done);
    assert!(work.written().1.is_complete());
    assert!(!work.prompts().contains(&first));
}

#[tokio::test(start_paused = true)]
async fn a_language_the_model_does_not_know_stops_the_job_before_anything_is_asked() {
    let work = Work::new("Words.\n", "xx", Box::new(|_| finished("")));

    assert_eq!(work.run().await, JobState::Paused);

    assert!(work.prompts().is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_text_gets_the_terms_it_has_and_the_user_is_told_where_one_is_not_used() {
    let glossary = "hose = Schlauch\nThe Silver Searcher\npump = Pumpe";
    let document = "The hose leaks.\n\nUse The Silver Searcher.\n\nNothing here.\n";
    let work = Work::with_glossary(
        HY_MT3,
        glossary,
        document,
        "de",
        Box::new(|prompt| {
            finished(match prompt.rsplit("\n\n").next().unwrap() {
                "The hose leaks." => "Der Schlauch leckt.",
                "Use The Silver Searcher." => "Nimm den Silbersucher.",
                _ => "Hier ist nichts.",
            })
        }),
    );

    assert_eq!(work.run().await, JobState::Done);

    let (written, report) = work.written();
    assert_eq!(
        written,
        "Der Schlauch leckt.\n\nNimm den Silbersucher.\n\nHier ist nichts.\n"
    );
    assert!(report.is_complete());
    let told: Vec<(Outcome, &str)> = report
        .reported
        .iter()
        .map(|text| (text.outcome, text.reason.as_str()))
        .collect();
    assert_eq!(
        told,
        [(
            Outcome::WorthChecking,
            "The glossary keeps \"The Silver Searcher\" as it is, and it is not there."
        )]
    );
    let prompts = work.prompts();
    let with = |term: &str| prompts.iter().filter(|p| p.contains(term)).count();
    assert_eq!(with("hose translates to Schlauch"), 1);
    assert_eq!(with("The Silver Searcher translates to"), 2, "one more try");
    assert_eq!(with("Pumpe"), 0);
    assert_eq!(prompts.len(), 4);
}

/// A paragraph of this many sentences, each with a link.
fn long_paragraph(sentences: usize) -> String {
    (0..sentences)
        .map(|n| format!("This is sentence {n} with [a link](u{n}). "))
        .collect::<String>()
        .trim_end()
        .to_string()
}

#[tokio::test(start_paused = true)]
async fn a_long_paragraph_goes_in_parts_and_comes_back_whole() {
    let document = long_paragraph(100);
    let failed_once = Mutex::new(false);
    let work = Work::new(
        &document,
        "de",
        Box::new(move |prompt| {
            // One part loses a link at the first try. It alone is asked for again.
            let text = text_of(prompt).to_uppercase();
            let mut failed_once = failed_once.lock().unwrap();
            if text.contains("SENTENCE 40 ") && !*failed_once {
                *failed_once = true;
                return finished(text.replacen("</", "", 1));
            }
            finished(text)
        }),
    );

    assert_eq!(work.run().await, JobState::Done);

    let (written, report) = work.written();
    assert_eq!(report.reported, []);
    let expected = document.to_uppercase().replace("](U", "](u");
    assert_eq!(written.trim_end(), expected);
    let sizes: Vec<usize> = work
        .prompts()
        .iter()
        .map(|prompt| text_of(prompt).chars().count())
        .collect();
    assert_eq!(sizes.len(), 4, "{sizes:?}");
}

#[tokio::test(start_paused = true)]
async fn a_long_paragraph_with_a_part_that_cannot_be_translated_keeps_its_original() {
    let long = long_paragraph(100);
    let document = format!("One.\n\nTwo.\n\n{long}\n");
    let work = Work::new(
        &document,
        "de",
        Box::new(|prompt| match text_of(prompt) {
            text if text.contains("sentence 99 ") => Ok(Err(Refused("It is refused.".into()))),
            text => finished(text.to_uppercase()),
        }),
    );

    assert_eq!(work.run().await, JobState::Done);

    let (written, report) = work.written();
    assert_eq!(written, format!("ONE.\n\nTWO.\n\n{long}\n"));
    assert_eq!(report.reported[0].outcome, Outcome::KeptOriginal);
    assert_eq!(report.reported[0].reason, "It is refused.");
}

#[tokio::test(start_paused = true)]
async fn a_very_long_paragraph_goes_to_a_large_model_in_several_requests() {
    let document = long_paragraph(1_000);
    let work = Work::with(
        LARGE_MODEL,
        &document,
        "de",
        Box::new(|prompt| finished(in_capitals(prompt))),
    );

    assert_eq!(work.run().await, JobState::Done);

    let (written, report) = work.written();
    assert_eq!(report.reported, []);
    assert_eq!(written.matches("WITH [A LINK](u").count(), 1_000);
    let prompts = work.prompts();
    assert!(prompts.len() > 1, "{}", prompts.len());
    assert!(prompts.iter().all(|prompt| paragraphs(prompt) == 1));
}

/// How many paragraphs a prompt holds.
fn paragraphs(prompt: &str) -> usize {
    prompt.matches("<paragraph number=").count()
}

#[tokio::test(start_paused = true)]
async fn a_large_model_gets_the_paragraphs_together_and_each_translation_finds_its_place() {
    let work = Work::with(
        LARGE_MODEL,
        DOCUMENT_WITH_MARKS,
        "sv",
        Box::new(|prompt| finished(in_capitals(prompt))),
    );

    assert_eq!(work.run().await, JobState::Done);

    let (written, report) = work.written();
    assert_eq!(
        written,
        "# START\n\nREAD [THE DOCS](a.md) OF `cargo` NOW.\n\nIT IS **QUICK**.\n"
    );
    assert!(report.is_complete());
    let prompts = work.prompts();
    assert_eq!(prompts.len(), 1);
    assert_eq!(paragraphs(&prompts[0]), 3);
    assert!(prompts[0].contains("into Swedish"));
}

#[tokio::test(start_paused = true)]
async fn what_went_wrong_in_a_group_is_asked_again_without_the_rest() {
    let work = Work::with(
        LARGE_MODEL,
        DOCUMENT_WITH_MARKS,
        "de",
        Box::new(|prompt| {
            let answer = in_capitals(prompt);
            // The link is lost while there are others.
            let is_alone = paragraphs(prompt) == 1;
            finished(if is_alone {
                answer
            } else {
                answer.replace("<1>THE DOCS</1>", "THE DOCS")
            })
        }),
    );

    assert_eq!(work.run().await, JobState::Done);

    assert!(work.written().1.is_complete());
    let asked: Vec<usize> = work
        .prompts()
        .iter()
        .map(|prompt| paragraphs(prompt))
        .collect();
    assert_eq!(asked, [3, 1]);
}

#[tokio::test(start_paused = true)]
async fn a_model_that_joins_paragraphs_puts_none_in_the_wrong_place() {
    let work = Work::with(
        LARGE_MODEL,
        DOCUMENT_WITH_MARKS,
        "de",
        Box::new(|prompt| {
            let answer = in_capitals(prompt);
            // The first two become one, and the third gets the number of the second.
            finished(match paragraphs(prompt) {
                1 => answer,
                _ => answer
                    .replacen("\n</paragraph>\n<paragraph number=\"2\">\n", " ", 1)
                    .replace("number=\"3\"", "number=\"2\""),
            })
        }),
    );

    assert_eq!(work.run().await, JobState::Done);

    let (written, report) = work.written();
    assert_eq!(
        written,
        "# START\n\nREAD [THE DOCS](a.md) OF `cargo` NOW.\n\nIT IS **QUICK**.\n"
    );
    assert!(report.is_complete());
}

#[tokio::test(start_paused = true)]
async fn one_text_that_a_service_refuses_does_not_keep_the_others_back() {
    let work = Work::with(
        LARGE_MODEL,
        DOCUMENT_WITH_MARKS,
        "de",
        Box::new(|prompt| {
            if prompt.contains("quick") {
                let reason = "The service refuses to translate it.".into();
                return Err(StepFailure::SkipUnit { reason });
            }
            finished(in_capitals(prompt))
        }),
    );

    assert_eq!(work.run().await, JobState::Done);

    let (written, report) = work.written();
    assert_eq!(
        written,
        "# START\n\nREAD [THE DOCS](a.md) OF `cargo` NOW.\n\nIt is **quick**.\n"
    );
    assert_eq!(
        report.reported[0].reason,
        "The service refuses to translate it."
    );
}

#[tokio::test(start_paused = true)]
async fn a_long_document_goes_in_groups_of_a_limited_size() {
    let document: String = (0..100)
        .map(|n| format!("{}{n}.\n\n", "Some words again ".repeat(20)))
        .collect();
    let work = Work::with(
        LARGE_MODEL,
        &document,
        "de",
        Box::new(|prompt| finished(in_capitals(prompt))),
    );

    assert_eq!(work.run().await, JobState::Done);

    assert!(work.written().1.is_complete());
    let asked: Vec<usize> = work
        .prompts()
        .iter()
        .map(|prompt| paragraphs(prompt))
        .collect();
    // Each is about 103 tokens, and 1,500 go together.
    assert_eq!(asked, [14, 14, 14, 14, 14, 14, 14, 2]);
}

#[tokio::test]
async fn a_service_with_every_ordinary_trouble_still_gives_the_whole_document() {
    let document: String = (0..60)
        .map(|n| format!("{}{n} of [it](u).\n\n", "Some words again ".repeat(20)))
        .collect();
    let requests = AtomicUsize::new(0);
    let service =
        StandInService::start(move |asked| match requests.fetch_add(1, Ordering::SeqCst) {
            1 => Reaction::Sends(429, "Retry-After: 1", String::new()),
            2 => Reaction::Sends(500, "", String::new()),
            3 => Reaction::BreaksOff,
            _ => Reaction::Says(in_capitals(asked.prompt())),
        })
        .unwrap();
    let engine = ServiceEngine::new(
        NetworkAccess::new().unwrap(),
        Service {
            address: ServiceAddress::new(&service.address()).unwrap(),
            key: None,
            model: "m".into(),
        },
    );
    let work = Work::over(Arc::new(engine), LARGE_MODEL, &document, "de", "");

    assert_eq!(work.run().await, JobState::Done);

    let (written, report) = work.written();
    assert!(report.is_complete());
    assert_eq!(written.matches("OF [IT](u).").count(), 60);
    assert!((0..60).all(|n| written.contains(&format!("AGAIN {n} OF"))));
}
