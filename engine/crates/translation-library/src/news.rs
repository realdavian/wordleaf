//! What a user who is not looking at the window is told, in a few words.

use serde::Serialize;
use ts_rs::TS;

use crate::answers::{StartedWithPreset, Translation, TranslationState};

/// So many names are said before the others are only counted.
const NAMES_SAID: usize = 3;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "engine.ts")]
pub struct News {
    pub title: String,
    pub body: String,
    /// Whether nothing was refused and nothing has stopped before its end.
    pub is_good: bool,
    /// The translation it is about, when it is about a single one.
    pub translation: Option<String>,
}

/// What there is to say when the last of them has ended. `None` when there are none.
pub fn of_ended(ended: &[Translation]) -> Option<News> {
    if let [only] = ended {
        return Some(of_one(only));
    }
    let first = ended.first()?;
    let is_done = |translation: &&Translation| translation.state == TranslationState::Done;
    let done: Vec<&str> = ended
        .iter()
        .filter(is_done)
        .map(|translation| translation.name.as_str())
        .collect();
    let all = ended.len();
    let title = match done.len() {
        0 => format!("None of the {all} documents is finished"),
        some if some == all => format!("{all} documents are translated"),
        some => format!("{some} of {all} documents are translated"),
    };
    let body = match ended.iter().find(|translation| !is_done(translation)) {
        Some(stopped) => format!("{}: {}", stopped.name, why(stopped)),
        None => format!("Into {}: {}.", first.into.name, names(&done)),
    };
    Some(News {
        title,
        body,
        is_good: done.len() == all,
        translation: None,
    })
}

/// What there is to say when files were handed over without a window.
pub fn of_started(handed_over: &StartedWithPreset) -> Option<News> {
    let refused = handed_over
        .refused
        .first()
        .map(|file| (file, format!("{}: {}", file.name, file.why)));
    let started = &handed_over.started;
    let Some(first) = started.first() else {
        let (file, sentence) = refused?;
        return Some(match handed_over.refused.len() {
            1 => News {
                title: format!("{} is not translated", file.name),
                body: file.why.clone(),
                is_good: false,
                translation: None,
            },
            more => News {
                title: format!("{more} files are not translated"),
                body: sentence,
                is_good: false,
                translation: None,
            },
        });
    };
    let mut body = format!("Into {}, with {}.", first.into.name, first.model.name);
    if let Some(host) = &first.model.sends_to {
        body.push_str(&format!(" The text goes to {host}."));
    }
    if let Some((_, sentence)) = refused {
        body.push_str(&format!(" Not translated: {sentence}"));
    }
    Some(News {
        title: match started.len() {
            1 => format!("Translating {}", first.name),
            more => format!("Translating {more} documents"),
        },
        body,
        is_good: handed_over.refused.is_empty(),
        translation: (started.len() == 1).then(|| first.id.clone()),
    })
}

/// What there is to say when the model for this computer has been fetched, or why it has not.
pub(crate) fn of_local_model(name: &str, problem: Option<&str>) -> News {
    let (title, body) = match problem {
        None => (
            format!("{name} is ready"),
            "It translates on this computer. Nothing is sent anywhere.".into(),
        ),
        Some(why) => (format!("{name} is not here yet"), why.into()),
    };
    News {
        title,
        body,
        is_good: problem.is_none(),
        translation: None,
    }
}

fn of_one(translation: &Translation) -> News {
    let name = &translation.name;
    let (title, body) = if translation.state == TranslationState::Done {
        let mut body = format!("Into {}.", translation.into.name);
        for (count, one, many) in [
            (
                translation.kept_original,
                "text kept its original",
                "texts kept their original",
            ),
            (
                translation.worth_checking,
                "text is worth checking",
                "texts are worth checking",
            ),
        ] {
            match count {
                0 => {}
                1 => body.push_str(&format!(" 1 {one}.")),
                more => body.push_str(&format!(" {more} {many}.")),
            }
        }
        if translation.output.is_none() {
            body.push_str(" It could not be put in its folder. Save a copy of it in the app.");
        }
        (format!("{name} is translated"), body)
    } else {
        (format!("{name} is not finished"), why(translation))
    };
    News {
        title,
        body,
        is_good: translation.state == TranslationState::Done,
        translation: Some(translation.id.clone()),
    }
}

fn why(stopped: &Translation) -> String {
    match &stopped.stop {
        Some(stop) => format!("{} {}", stop.why, stop.what_to_do),
        None => "It is not complete.".into(),
    }
}

fn names(all: &[&str]) -> String {
    match all.len().saturating_sub(NAMES_SAID) {
        0 => all.join(", "),
        more => format!("{} and {more} more", all[..NAMES_SAID].join(", ")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::answers::{Language, Model, RefusedFile, Stop, UserAction};

    fn translation(name: &str, state: TranslationState) -> Translation {
        let stop = Stop {
            why: "The service is out of credit.".into(),
            what_to_do: "Top it up, then resume.".into(),
            action: UserAction::Resume,
            was_asked_for: false,
        };
        let language = |code: &str, name: &str| Language {
            code: code.into(),
            name: name.into(),
        };
        Translation {
            id: format!("id of {name}"),
            name: name.into(),
            file_type: "PDF".into(),
            from: language("en", "English"),
            into: language("zh", "Chinese"),
            model: Model {
                id: "local".into(),
                name: "Hy-MT3 1.8B".into(),
                sends_to: None,
                unavailable: None,
            },
            state,
            doing: None,
            texts: 10,
            settled: 10,
            kept_original: 0,
            worth_checking: 0,
            started_at: 0,
            seconds_left: None,
            stop: (state == TranslationState::Stopped).then_some(stop),
            output: Some("/there".into()),
        }
    }

    fn done(name: &str) -> Translation {
        translation(name, TranslationState::Done)
    }

    fn said(news: Option<News>) -> (String, String) {
        let news = news.unwrap();
        (news.title, news.body)
    }

    #[test]
    fn a_single_document_is_told_with_what_is_worth_a_look() {
        let news = of_ended(&[done("a.pdf")]).unwrap();
        assert_eq!(
            (news.title.as_str(), news.body.as_str()),
            ("a.pdf is translated", "Into Chinese.")
        );
        assert_eq!(news.translation.as_deref(), Some("id of a.pdf"));
        assert!(news.is_good);

        let (_, body) = said(of_ended(&[Translation {
            kept_original: 1,
            worth_checking: 2,
            output: None,
            ..done("a.pdf")
        }]));
        assert_eq!(
            body,
            "Into Chinese. 1 text kept its original. 2 texts are worth checking. It could not be put in its folder. \
             Save a copy of it in the app."
        );
    }

    #[test]
    fn what_stopped_is_told_with_the_reason_and_what_to_do() {
        let stopped = translation("b.docx", TranslationState::Stopped);
        let reason = "The service is out of credit. Top it up, then resume.";
        assert_eq!(
            said(of_ended(std::slice::from_ref(&stopped))),
            ("b.docx is not finished".into(), reason.into())
        );
        assert_eq!(
            said(of_ended(&[done("a.pdf"), stopped.clone(), done("c.md")])),
            (
                "2 of 3 documents are translated".into(),
                format!("b.docx: {reason}")
            )
        );
        let (title, _) = said(of_ended(&[stopped.clone(), stopped]));
        assert_eq!(title, "None of the 2 documents is finished");
    }

    #[test]
    fn many_documents_are_told_once_and_not_all_by_name() {
        let ended = ["a", "b", "c", "d", "e"].map(done);
        assert_eq!(
            said(of_ended(&ended)),
            (
                "5 documents are translated".into(),
                "Into Chinese: a, b, c and 2 more.".into()
            )
        );
        assert_eq!(of_ended(&[]), None);
    }

    #[test]
    fn what_was_handed_over_is_told_with_where_the_text_goes() {
        let refused = RefusedFile {
            path: "/x.txt".into(),
            name: "x.txt".into(),
            why: "This type of file cannot be translated.".into(),
        };
        let one = StartedWithPreset {
            started: vec![done("a.pdf")],
            refused: vec![],
        };
        assert_eq!(
            said(of_started(&one)),
            (
                "Translating a.pdf".into(),
                "Into Chinese, with Hy-MT3 1.8B.".into()
            )
        );

        let mut sent = done("b.pdf");
        sent.model.sends_to = Some("api.example.com".into());
        let some = StartedWithPreset {
            started: vec![sent.clone(), sent],
            refused: vec![refused.clone()],
        };
        assert_eq!(
            said(of_started(&some)),
            (
                "Translating 2 documents".into(),
                "Into Chinese, with Hy-MT3 1.8B. The text goes to api.example.com. Not translated: x.txt: This type of \
                 file cannot be translated."
                    .into()
            )
        );

        let none = StartedWithPreset {
            started: vec![],
            refused: vec![refused],
        };
        assert_eq!(
            said(of_started(&none)),
            (
                "x.txt is not translated".into(),
                "This type of file cannot be translated.".into()
            )
        );
        assert_eq!(of_started(&StartedWithPreset::default()), None);
    }
}
