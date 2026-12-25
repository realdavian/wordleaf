//! What is wrong with a translation, as far as that can be told without understanding it.

use std::collections::HashSet;

use document_model::{MarkProblem, MarkedText, Piece, check_marks};

use crate::glossary::{Term, uses};
use crate::number_comparison::{number_differences, written};
use crate::sentences::sentences;
use crate::{Ended, Language};

/// What was found wrong with a translation. Of two translations, the one with the smaller value is kept.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Findings {
    /// Why the original is better than this, in a sentence for the user.
    pub(crate) unusable: Option<String>,
    /// What may be wrong with it, each in a sentence for the user. It can be used.
    pub(crate) doubts: Vec<String>,
    /// Bold, italic or struck-out is lost. The writer of the file leaves it out and says so.
    pub(crate) loses_formatting: bool,
}

impl Findings {
    pub(crate) fn unusable(why: impl Into<String>) -> Self {
        Self {
            unusable: Some(why.into()),
            ..Self::default()
        }
    }

    /// Nothing was found.
    pub(crate) fn is_good(&self) -> bool {
        *self == Self::default()
    }

    pub(crate) fn is_better_than(&self, other: &Self) -> bool {
        let badness = |findings: &Self| {
            (
                findings.unusable.is_some(),
                findings.doubts.len(),
                findings.loses_formatting,
            )
        };
        badness(self) < badness(other)
    }
}

/// The languages of a translation. The source may be one that is not known here.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Languages {
    pub(crate) from: Option<Language>,
    pub(crate) into: Language,
}

/// `terms` are those of the user's glossary that the original has.
pub(crate) fn findings(
    original: &MarkedText,
    translation: &MarkedText,
    ended: Ended,
    languages: Languages,
    terms: &[&Term],
) -> Findings {
    let unusable = |what: &str| Findings::unusable(format!("{what}, so the original is kept."));
    let (source, words) = (words_of(original), words_of(translation));
    if words.trim().is_empty() {
        return unusable("The model gave no translation");
    }
    match ended {
        Ended::AtLimit => return unusable("The translation did not come to an end"),
        Ended::Repeating => return unusable("The translation repeated itself"),
        Ended::Finished => {}
    }
    let marks = check_marks(original, translation);
    if let Err(problem) = &marks
        && !problem.loses_only_formatting()
    {
        return Findings::unusable(problem.to_string());
    }
    if is_far_too_long(&source, &words, languages) {
        return unusable("The translation is much longer than its original should give");
    }
    if is_far_too_short(&source, &words, languages) {
        return unusable("A part of the translation seems to be missing");
    }
    if is_not_translated(&source, &words, languages) {
        return unusable("The model did not translate it");
    }
    let mut doubts = Vec::new();
    if source.trim() == words.trim() && plain_words(&source) >= 4 {
        doubts.push("It is the same as the original.".into());
    }
    doubts.extend(other_numbers(&source, &words, languages));
    if is_shortened(&source, &words, languages) {
        doubts.push("It is shorter than usual, so a sentence may be missing.".into());
    }
    if empties_a_pair(original, translation) {
        doubts.push("A link or formatting has lost the words it stood around.".into());
    }
    doubts.extend(terms_not_used(&words, languages.into, terms));
    Findings {
        unusable: None,
        doubts,
        loses_formatting: matches!(marks, Err(MarkProblem::Broken(_))),
    }
}

/// What to say of numbers that only one side has.
fn other_numbers(source: &str, translation: &str, languages: Languages) -> Option<String> {
    let from = languages.from.map_or("", |language| language.code);
    let found = number_differences(source, translation, from, languages.into.code);
    let list = |numbers: &[f64]| {
        const MOST: usize = 5;
        let mut list: Vec<String> = numbers.iter().take(MOST).map(|n| written(*n)).collect();
        if numbers.len() > MOST {
            list.push("others".into());
        }
        match list.split_last() {
            Some((last, rest)) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
            _ => list.concat(),
        }
    };
    let word = |numbers: &[f64]| match numbers {
        [_] => "number",
        _ => "numbers",
    };
    match (found.lost.as_slice(), found.added.as_slice()) {
        ([], []) => None,
        (lost, []) => Some(format!("It leaves out the {} {}.", word(lost), list(lost))),
        ([], added) => Some(format!(
            "It has the {} {}, not found in the original.",
            word(added),
            list(added)
        )),
        (lost, added) => Some(format!(
            "It has {} where the original has {}.",
            list(added),
            list(lost)
        )),
    }
}

/// Whether a long text has become shorter than usual and has a sentence fewer, or is much shorter. Either sign alone
/// is too often wrong: translators join sentences, and some write briefly.
fn is_shortened(source: &str, translation: &str, languages: Languages) -> bool {
    let (Some(from), Some(into)) = (
        usual_length(languages.from),
        usual_length(Some(languages.into)),
    ) else {
        return false;
    };
    let length = |text: &str| text.trim().chars().count() as f64;
    if length(source) < 150.0 * from {
        return false;
    }
    let share = length(translation) / (length(source) * into / from);
    // Japanese is written in more sentences than the translations of it.
    let is_japanese = languages.from.is_some_and(|language| language.code == "ja");
    let usual = if is_japanese { 0.92 } else { 1.0 };
    let has_a_sentence_fewer =
        || sentences(translation) as f64 <= sentences(source) as f64 * usual - 1.0;
    share < 0.6 || (share < 0.8 && has_a_sentence_fewer())
}

fn terms_not_used(translation: &str, into: Language, terms: &[&Term]) -> Vec<String> {
    terms
        .iter()
        .filter(|term| !uses(translation, &term.translation, into))
        .map(|term| {
            let Term {
                source,
                translation,
            } = term;
            if source == translation {
                format!("The glossary keeps \"{source}\" as it is, and it is not there.")
            } else {
                format!("The glossary has \"{translation}\" for \"{source}\", and it is not there.")
            }
        })
        .collect()
}

/// The words, with a space for each mark that stands alone.
fn words_of(text: &MarkedText) -> String {
    text.pieces()
        .iter()
        .map(|piece| match piece {
            Piece::Text(text) => text.as_str(),
            Piece::Single(_) => " ",
            Piece::Start(_) | Piece::End(_) => "",
        })
        .collect()
}

/// Whether formatting or a link that stood around words stands around none, such as around a full stop.
fn empties_a_pair(original: &MarkedText, translation: &MarkedText) -> bool {
    let around_words = pairs_around_words(original);
    let still = pairs_around_words(translation);
    around_words.iter().any(|number| !still.contains(number))
}

/// The numbers of the pairs with a letter, a digit or a single mark inside.
fn pairs_around_words(text: &MarkedText) -> HashSet<u32> {
    let mut open: Vec<u32> = Vec::new();
    let mut found = HashSet::new();
    for piece in text.pieces() {
        match piece {
            Piece::Start(mark) => open.push(mark.number),
            Piece::End(number) => open.retain(|other| other != number),
            Piece::Text(text) if !text.contains(char::is_alphanumeric) => {}
            Piece::Text(_) | Piece::Single(_) => found.extend(&open),
        }
    }
    found
}

/// Words that begin with a small Latin letter, which are neither names nor headings.
fn plain_words(text: &str) -> usize {
    text.split_whitespace()
        .filter(|word| word.starts_with(|c: char| c.is_ascii_lowercase()))
        .count()
}

/// Characters that a text takes for one character of English, measured on the references of a test set.
fn usual_length(language: Option<Language>) -> Option<f64> {
    match language?.code {
        "en" => Some(1.0),
        "zh" | "zh-Hant" | "yue" => Some(0.34),
        "ja" => Some(0.457),
        "de" | "fr" => Some(1.17),
        _ => None,
    }
}

/// The length of the translation against the usual one, and how much of the source there is, counted as English.
fn lengths(source: &str, translation: &str, languages: Languages) -> (f64, f64, bool) {
    let count = |text: &str| text.chars().filter(|c| !c.is_whitespace()).count() as f64;
    let (from, into) = (
        usual_length(languages.from),
        usual_length(Some(languages.into)),
    );
    let usual = into.unwrap_or(1.0) / from.unwrap_or(1.0);
    let source = count(source).max(1.0);
    let share = count(translation) / (source * usual);
    (
        share,
        source / from.unwrap_or(1.0),
        from.is_some() && into.is_some(),
    )
}

fn is_far_too_long(source: &str, translation: &str, languages: Languages) -> bool {
    let (share, length, is_known) = lengths(source, translation, languages);
    // Names and code stay as long as they are, so a short text may well be three times the usual.
    let most = if is_known { 3.0 } else { 5.0 };
    share > most && share * length > 90.0
}

fn is_far_too_short(source: &str, translation: &str, languages: Languages) -> bool {
    let (share, length, is_known) = lengths(source, translation, languages);
    let least = match (is_known, length >= 150.0) {
        (true, true) => 0.5,
        (true, false) => 0.35,
        (false, _) => 0.2,
    };
    length >= 60.0 && share < least
}

/// Whether the words are still those of another language: the language has a script of its own, and nothing of it
/// is there.
fn is_not_translated(source: &str, translation: &str, languages: Languages) -> bool {
    if languages.from == Some(languages.into) || plain_words(source) < 4 {
        return false;
    }
    let mut letters = translation.chars().filter(|c| c.is_alphabetic());
    languages.into.writes_with('a').is_some()
        && letters.all(|c| languages.into.writes_with(c) == Some(false))
}

#[cfg(test)]
mod tests {
    use document_model::{Mark, MarkKind};

    use super::*;

    fn between(from: &str, into: &str) -> Languages {
        Languages {
            from: Language::of(from),
            into: Language::of(into).unwrap_or(Language { code: "", name: "" }),
        }
    }

    fn found(source: &str, translation: &str, ended: Ended, into: &str) -> Findings {
        let languages = between("en", into);
        findings(&source.into(), &translation.into(), ended, languages, &[])
    }

    fn doubts(source: &str, translation: &str, from: &str, into: &str) -> Vec<String> {
        let languages = between(from, into);
        let ended = Ended::Finished;
        let found = findings(&source.into(), &translation.into(), ended, languages, &[]);
        assert_eq!(found.unusable, None, "{translation}");
        found.doubts
    }

    const LONG: &str = "The job is saved after every paragraph, so that it goes on where it was when the \
                        computer went to sleep, the app was closed or the service could not be reached for a while.";

    #[test]
    fn a_translation_is_good() {
        for (source, translation, into) in [
            ("Install it with one command.", "用一条命令安装。", "zh"),
            (
                "Install it with one command.",
                "Installiere es mit einem Befehl.",
                "de",
            ),
            ("SQLite, Tauri, React", "SQLite, Tauri, React", "zh"),
            ("It takes 25 minutes.", "需要 25 分钟。", "zh"),
            ("Yes", "はい", "ja"),
        ] {
            assert_eq!(
                doubts(source, translation, "en", into),
                [""; 0],
                "{translation}"
            );
        }
    }

    #[test]
    fn what_is_worth_less_than_the_original_is_not_used() {
        for (translation, ended, why) in [
            ("", Ended::Finished, "no translation"),
            (" \n", Ended::Finished, "no translation"),
            ("任务在每段之后保存，", Ended::AtLimit, "come to an end"),
            ("保存保存保存保存", Ended::Repeating, "repeated"),
            ("任务已保存。", Ended::Finished, "missing"),
            (LONG, Ended::Finished, "did not translate"),
        ] {
            let found = found(LONG, translation, ended, "zh").unusable;

            assert!(
                found.as_ref().is_some_and(|reason| reason.contains(why)),
                "{translation}: {found:?}"
            );
        }
        let remarks = "这是翻译。".repeat(40);
        let found = found("Save the job.", &remarks, Ended::Finished, "zh").unusable;
        assert!(found.is_some_and(|reason| reason.contains("longer")));
    }

    #[test]
    fn what_may_be_wrong_is_told() {
        for (source, translation, into, told) in [
            (
                "it goes on where it was",
                "it goes on where it was",
                "de",
                "It is the same as the original.",
            ),
            (
                "It takes 25 minutes in 2026.",
                "需要几分钟。",
                "zh",
                "It leaves out the numbers 25 and 2026.",
            ),
            (
                "It takes some minutes.",
                "需要25分钟。",
                "zh",
                "It has the number 25, not found in the original.",
            ),
            (
                "It takes 25 minutes.",
                "Es dauert 52 Minuten.",
                "de",
                "It has 52 where the original has 25.",
            ),
        ] {
            assert_eq!(doubts(source, translation, "en", into), [told]);
        }
        let many = "11 12 13 14 15 16 17";
        assert_eq!(
            doubts(many, "-", "en", "de"),
            ["It leaves out the numbers 11, 12, 13, 14, 15 and others."]
        );
    }

    const MEETING: &str = "The committee met on Tuesday to discuss the budget for the coming year. Several members \
                           asked why the cost of new equipment had risen so sharply. The treasurer explained that \
                           prices for imported parts had gone up. Two suppliers had also withdrawn.";

    #[test]
    fn a_sentence_that_is_missing_from_a_long_text_is_told() {
        let shortened = ["It is shorter than usual, so a sentence may be missing."];
        let last_is_gone = "委员会周二开会讨论来年的预算。几位委员问为什么新设备的费用涨得这么快。司库解释说，\
                            进口零件的价格上涨了。";
        assert_eq!(doubts(MEETING, last_is_gone, "en", "zh"), shortened);
        let half = "Der Ausschuss beriet am Dienstag über den Haushalt für das kommende Jahr. Mehrere Mitglieder \
                    fragten, warum die Kosten für neue Geräte so stark gestiegen seien";
        assert_eq!(doubts(MEETING, half, "en", "de"), shortened);
    }

    #[test]
    fn fewer_sentences_or_fewer_words_alone_are_no_sign_that_one_is_missing() {
        for translation in [
            "委员会周二开会讨论来年的预算时，有好几位委员问道，为什么新设备的费用会涨得这么厉害。司库解释说，这是因为\
             进口零件的价格一直在上涨。另外还有两家供应商也已经退出了。",
            "委员会周二开会讨论来年预算。几位委员问新设备费用为何涨得快。司库解释说进口零件涨价了。还有两家供应商\
             退出了。",
        ] {
            assert_eq!(doubts(MEETING, translation, "en", "zh"), [""; 0]);
        }
        // Japanese uses more sentences than the English made from it.
        let japanese = "委員会は火曜日に来年度の予算を話し合うために開かれました。何人かの委員は新しい機器の費用が\
                        なぜこれほど急に上がったのかと尋ねました。会計担当者は輸入部品の価格が上がったと説明しま\
                        した。また、二社の仕入れ先が撤退しました。";
        let english = "The committee met on Tuesday to discuss next year's budget. Some members asked why the cost \
                       of new equipment had risen so fast. The treasurer said imported parts cost more, and two \
                       suppliers quit.";
        assert_eq!(doubts(japanese, english, "ja", "en"), [""; 0]);
        // Where the usual length is not known, nothing is said.
        let spanish = "La comisión se reunió el martes para hablar del presupuesto. Varios miembros preguntaron por \
                       qué había subido tanto el equipo. El tesorero explicó que las piezas costaban más.";
        assert_eq!(doubts(MEETING, spanish, "en", "es"), [""; 0]);
    }

    #[test]
    fn a_term_of_the_glossary_that_is_not_used_is_told() {
        let term = |source: &str, translation: &str| Term {
            source: source.into(),
            translation: translation.into(),
        };
        let (hazard, name) = (term("hazard", "灾害"), term("Searcher", "Searcher"));
        let of = |translation: &str| {
            findings(
                &"The Searcher finds a hazard.".into(),
                &translation.into(),
                Ended::Finished,
                between("en", "zh"),
                &[&name, &hazard],
            )
        };

        assert!(of("Searcher 会发现灾害。").is_good());
        assert_eq!(
            of("搜寻者会发现危险。").doubts,
            [
                "The glossary keeps \"Searcher\" as it is, and it is not there.",
                "The glossary has \"灾害\" for \"hazard\", and it is not there."
            ]
        );
    }

    #[test]
    fn lost_formatting_is_better_than_no_translation_and_a_lost_link_is_not() {
        let with = |kind: MarkKind| {
            let pieces = vec![
                Piece::Start(Mark::new(1, kind)),
                Piece::Text("Now".into()),
                Piece::End(1),
            ];
            MarkedText::from(pieces)
        };
        let of = |original: &MarkedText, translation: &MarkedText| {
            findings(
                original,
                translation,
                Ended::Finished,
                between("", "de"),
                &[],
            )
        };
        let around_a_stop = MarkedText::from(vec![
            Piece::Text("Jetzt".into()),
            Piece::Start(Mark::new(1, MarkKind::LINK)),
            Piece::Text(".".into()),
            Piece::End(1),
        ]);
        let (link, bold) = (with(MarkKind::LINK), with(MarkKind::BOLD));
        assert_eq!(
            of(&link, &around_a_stop).doubts,
            ["A link or formatting has lost the words it stood around."]
        );
        assert!(of(&link, &link).is_good());

        let without_bold = of(&bold, &"Jetzt".into());
        let without_link = of(&link, &"Jetzt".into());
        assert_eq!(without_bold.unusable, None);
        assert!(without_bold.loses_formatting);
        assert!(without_link.unusable.is_some());
        assert!(without_bold.is_better_than(&without_link));
        assert!(of(&link, &link).is_better_than(&without_bold));
    }

    /// Prints what is found in saved translations, to look for false alarms. `TRANSLATIONS` names a file with a JSON
    /// object in each line: `pair`, such as "en-de", `source`, and the field that `FIELD` names.
    #[test]
    #[ignore = "reads a file that is not in the repository"]
    fn findings_in_real_translations() -> Result<(), Box<dyn std::error::Error>> {
        let file = std::fs::read_to_string(std::env::var("TRANSLATIONS")?)?;
        let field = std::env::var("FIELD")?;
        let mut lines = 0;
        for line in file.lines() {
            let line: serde_json::Value = serde_json::from_str(line)?;
            let text = |name: &str| line[name].as_str().unwrap_or_default();
            let (from, into) = text("pair").split_once('-').ok_or("no pair")?;
            let (source, translation) = (text("source"), text(&field));
            let languages = between(from, into);
            let ended = Ended::Finished;
            let found = findings(&source.into(), &translation.into(), ended, languages, &[]);
            lines += 1;
            for finding in found.unusable.iter().chain(&found.doubts) {
                println!("{from}-{into} | {finding} | {source} | {translation}");
            }
        }
        println!("{lines} translations");
        Ok(())
    }
}
