//! The user's own words for terms: which of them a text has, and whether a translation uses them.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use flows::SettingValue;
use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

use crate::Language;
use crate::pattern::{Pattern, literally};

/// Terms, each with the translation the user wants for it. A name that is to stay as it is has itself.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Glossary(BTreeMap<String, String>);

/// What is wrong with a glossary, by the number of its line.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum GlossaryProblem {
    #[error("Line {0} of the glossary has no term before its translation.")]
    NoTerm(usize),
    #[error("Line {0} of the glossary gives a term another translation than a line before it.")]
    TwoTranslations(usize),
}

impl Glossary {
    /// Reads one term from each line: `term = translation`, or with a tab between the two, as tables are copied. A
    /// line with only a term keeps it as it is.
    pub fn read(text: &str) -> Result<Self, GlossaryProblem> {
        let mut terms = BTreeMap::new();
        for (line, number) in text.trim_start_matches('\u{feff}').lines().zip(1..) {
            if line.trim().is_empty() {
                continue;
            }
            let (term, translation) = line
                .split_once('\t')
                .or_else(|| line.split_once('='))
                .map_or((line, ""), |(term, translation)| (term, translation));
            let (term, translation) = (term.trim(), translation.trim());
            if term.is_empty() {
                return Err(GlossaryProblem::NoTerm(number));
            }
            let translation = if translation.is_empty() {
                term
            } else {
                translation
            };
            let earlier = terms.insert(term.to_string(), translation.to_string());
            if earlier.is_some_and(|earlier| earlier != translation) {
                return Err(GlossaryProblem::TwoTranslations(number));
            }
        }
        Ok(Self(terms))
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// As a setting of the step that translates.
    pub fn as_setting(&self) -> SettingValue {
        let terms = self.0.iter();
        SettingValue::Table(
            terms
                .map(|(term, translation)| (term.clone(), translation.as_str().into()))
                .collect(),
        )
    }

    /// `None` when the setting is not a table of texts.
    pub fn of_setting(setting: Option<&SettingValue>) -> Option<Self> {
        let Some(setting) = setting else {
            return Some(Self::default());
        };
        let SettingValue::Table(table) = setting else {
            return None;
        };
        let terms = table.iter().map(|(term, translation)| match translation {
            SettingValue::Text(translation) => Some((term.clone(), translation.clone())),
            _ => None,
        });
        terms.collect::<Option<_>>().map(Self)
    }
}

/// A term and its translation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Term {
    pub(crate) source: String,
    pub(crate) translation: String,
}

/// Finds the terms of a glossary in texts of one language.
pub(crate) struct TermSearch {
    language: &'static str,
    terms: Vec<SearchedTerm>,
}

struct SearchedTerm {
    term: Term,
    /// Is in every text that has the term, in small letters. A glossary has many terms and a text few of them, and
    /// looking for this is quick.
    always_there: String,
    /// Made when it is first needed.
    pattern: OnceLock<Pattern>,
}

impl TermSearch {
    pub(crate) fn new(glossary: &Glossary, language: Option<Language>) -> Self {
        let mut terms: Vec<SearchedTerm> = glossary
            .0
            .iter()
            .map(|(source, translation)| SearchedTerm {
                term: Term {
                    source: source.clone(),
                    translation: translation.clone(),
                },
                always_there: always_there(source),
                pattern: OnceLock::new(),
            })
            .collect();
        // So that a term inside a longer one is not taken for one by itself.
        terms.sort_by_key(|searched| std::cmp::Reverse(searched.term.source.chars().count()));
        Self {
            language: language.map_or("", |language| language.code),
            terms,
        }
    }

    /// The terms that the text has, in the order of their first use.
    pub(crate) fn terms_in(&self, text: &str) -> Vec<&Term> {
        let mut taken: Vec<std::ops::Range<usize>> = Vec::new();
        let mut found = Vec::new();
        let in_small_letters = text.to_lowercase();
        for searched in &self.terms {
            if !in_small_letters.contains(&searched.always_there) {
                continue;
            }
            let term = &searched.term;
            let pattern = searched
                .pattern
                .get_or_init(|| Pattern::new(&pattern_of(&term.source, self.language)));
            let mut uses = pattern.ranges(text).collect::<Vec<_>>();
            uses.retain(|one| {
                !taken
                    .iter()
                    .any(|other| one.start < other.end && other.start < one.end)
            });
            if let Some(first) = uses.first() {
                found.push((first.start, term));
                taken.extend(uses);
            }
        }
        found.sort_by_key(|(start, _)| *start);
        found.into_iter().map(|(_, term)| term).collect()
    }
}

/// The longest word of a term without a last "y", which may become "ies".
fn always_there(term: &str) -> String {
    let longest = term.split_whitespace().max_by_key(|word| word.len());
    let word = longest.unwrap_or(term).to_lowercase();
    word.strip_suffix('y').unwrap_or(&word).to_string()
}

/// Languages that set no spaces between words, or add endings to any word, so that a term is looked for anywhere.
fn joins_words(language: &str) -> bool {
    [
        "zh", "zh-Hant", "yue", "ja", "ko", "th", "lo", "km", "my", "bo",
    ]
    .contains(&language)
}

fn pattern_of(term: &str, language: &str) -> String {
    if joins_words(language) {
        let is_latin = |c: Option<char>| c.is_some_and(|c| c.is_ascii_alphanumeric());
        let start = if is_latin(term.chars().next()) {
            "(?<![A-Za-z0-9])"
        } else {
            ""
        };
        let end = if is_latin(term.chars().last()) {
            "(?![A-Za-z0-9])"
        } else {
            ""
        };
        return format!("{start}{}{end}", literally(term));
    }
    let words: Vec<&str> = term.split_whitespace().collect();
    let forms: Vec<String> = words
        .iter()
        .enumerate()
        .map(|(index, word)| with_endings(word, language, index + 1 == words.len()))
        .collect();
    // "Go" is a name, and "go" is not. In a term of several words a capital letter makes no such difference.
    let is_a_name = words.len() == 1 && term.contains(char::is_uppercase);
    let case = if is_a_name { "" } else { "(?i)" };
    format!(
        r"{case}(?<![\p{{L}}\p{{N}}_.\-]){}(?![\p{{L}}\p{{N}}_\-])",
        forms.join(r"\s+")
    )
}

/// The word with the endings that its language gives it most often.
fn with_endings(word: &str, language: &str, is_last: bool) -> String {
    match language {
        "en" if is_last => match word.strip_suffix('y') {
            Some(stem) => format!("{}(?:y|ies)", literally(stem)),
            None => format!("{}(?:e?s)?", literally(word)),
        },
        "de" => format!("{}(?:en|er|es|em|ns|e|n|s)?", literally(word)),
        "fr" => format!("{}(?:es|e|s|x)?", literally(word)),
        _ => literally(word),
    }
}

/// Whether a translation uses the translation of a term, allowing for the endings and compounds of its language.
/// Where words are not set apart and change, it is not looked for.
pub(crate) fn uses(translation: &str, term: &str, language: Language) -> bool {
    let (text, term) = (plain(translation, language), plain(term, language));
    match language.code {
        "th" | "lo" | "km" | "my" | "bo" => return true,
        code if joins_words(code) => {
            let without_spaces =
                |text: &str| -> String { text.chars().filter(|c| !c.is_whitespace()).collect() };
            return without_spaces(&text).contains(&without_spaces(&term));
        }
        _ => {}
    }
    let stems: Vec<String> = term
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(|word| {
            let length = word.chars().count();
            let kept = if length > 4 {
                (length - 2).max(4)
            } else {
                length
            };
            literally(&word.chars().take(kept).collect::<String>())
        })
        .collect();
    if stems.is_empty() {
        return text.contains(&term);
    }
    // German writes compounds as one word, in which the term may stand anywhere. Other languages may put up to two
    // words between the words of a term.
    let pattern = if language.code == "de" {
        stems.join(r"\p{L}*?(?:[\s\p{P}]+(?:\p{L}+[\s\p{P}]+){0,2}?)?")
    } else {
        let between = r"\p{L}*[^\p{L}\p{N}]+(?:\p{L}+[^\p{L}\p{N}]+){0,2}?";
        format!(r"(?<![\p{{L}}\p{{N}}]){}", stems.join(between))
    };
    Pattern::new(&pattern).is_in(&text)
}

/// The text in small letters, without what the same word may be written with or without.
fn plain(text: &str, language: Language) -> String {
    let text = text.nfkc().collect::<String>().to_lowercase();
    if language.code == "ja" {
        // "コンピュータ" and "コンピューター" are the same word.
        return Pattern::new(r"ー(?![\x{30a1}-\x{30fa}\x{30fc}])").replaced(&text, "");
    }
    if language.writes_with('a').is_some() {
        return text;
    }
    // "Bäume" holds "Baum".
    text.nfd().filter(|&c| !is_combining_mark(c)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> Glossary {
        Glossary::read(text).unwrap_or_default()
    }

    fn found(glossary: &str, language: &str, text: &str) -> Vec<String> {
        TermSearch::new(&read(glossary), Language::of(language))
            .terms_in(text)
            .into_iter()
            .map(|term| term.source.clone())
            .collect()
    }

    #[test]
    fn a_glossary_is_read_line_by_line() {
        let glossary =
            read("\u{feff}coal seam = 煤层\n\n  The Silver Searcher  \nhose\tSchlauch\nx=\n");

        let terms: Vec<(&str, &str)> = glossary
            .0
            .iter()
            .map(|(term, translation)| (term.as_str(), translation.as_str()))
            .collect();
        assert_eq!(
            terms,
            [
                ("The Silver Searcher", "The Silver Searcher"),
                ("coal seam", "煤层"),
                ("hose", "Schlauch"),
                ("x", "x")
            ]
        );
        assert_eq!(
            Glossary::of_setting(Some(&glossary.as_setting())),
            Some(glossary)
        );
        assert_eq!(Glossary::of_setting(None), Some(Glossary::default()));
        assert_eq!(Glossary::of_setting(Some(&"text".into())), None);
    }

    #[test]
    fn what_is_wrong_with_a_glossary_is_told_with_the_line() {
        assert_eq!(
            Glossary::read("a = b\n = c"),
            Err(GlossaryProblem::NoTerm(2))
        );
        assert_eq!(
            Glossary::read("a = b\na = b\na = c"),
            Err(GlossaryProblem::TwoTranslations(3))
        );
    }

    #[test]
    fn a_text_gets_only_its_own_terms_in_the_order_it_uses_them() {
        let glossary = "coal seam = a\ninjection rate = b\ndrainage = c";

        assert_eq!(
            found(glossary, "en", "The injection rates of the Coal Seam vary."),
            ["injection rate", "coal seam"]
        );
        let glossary = "fracture = a\nfracture network = b";
        assert_eq!(
            found(glossary, "en", "A fracture network grew."),
            ["fracture network"]
        );
        assert_eq!(
            found(glossary, "en", "A fracture network and one more fracture."),
            ["fracture network", "fracture"]
        );
    }

    #[test]
    fn a_term_is_found_as_its_language_writes_it() {
        for (term, language, text, is_there) in [
            ("body", "en", "Two bodies fell.", true),
            ("network", "en", "A networked world.", false),
            ("Go", "en", "Write it in Go.", true),
            ("Go", "en", "I go home.", false),
            ("hazard", "en", "Hazards are high.", true),
            ("SNP", "en", "These SNPs matter.", true),
            ("C++", "en", "Use C++ here.", true),
            ("Netz", "de", "Die Netze lernen.", true),
            ("réseau", "fr", "Les réseaux apprennent.", true),
            ("煤层", "zh", "软煤层很厚。", true),
            ("SQL", "zh", "使用SQL查询。", true),
            ("SQL", "zh", "使用MySQL查询。", false),
            ("네트워크", "ko", "네트워크는 빠르다.", true),
            ("сеть", "ru", "Это сеть.", true),
        ] {
            assert_eq!(
                !found(term, language, text).is_empty(),
                is_there,
                "{term} in {text}"
            );
        }
    }

    #[test]
    fn a_translation_uses_a_term_in_any_of_its_forms() {
        for (term, translation, into, is_used) in [
            ("灾害", "危害很高。", "zh", false),
            ("灾害", "灾 害很高。", "zh", true),
            (
                "The Silver Searcher",
                "它比 The Silver Searcher 快。",
                "zh",
                true,
            ),
            ("The Silver Searcher", "它比银色搜寻者快。", "zh", false),
            (
                "Aufmerksamkeit",
                "Selbstaufmerksamkeit funktioniert.",
                "de",
                true,
            ),
            ("Netz", "Die Netze lernen.", "de", true),
            ("Baum", "Die Bäume sind alt.", "de", true),
            (
                "réseau de neurones",
                "Les réseaux de neurones apprennent.",
                "fr",
                true,
            ),
            ("taux de décharge", "La fréquence a augmenté.", "fr", false),
            ("コンピューター", "コンピュータは新しいです。", "ja", true),
            ("네트워크", "네트워크가 빠르다.", "ko", true),
            ("น้ำ", "ระดับสูงขึ้นอย่างรวดเร็ว", "th", true),
            ("C++", "Man nimmt C++ dafür.", "de", true),
        ] {
            let Some(into) = Language::of(into) else {
                panic!("no such language");
            };
            assert_eq!(
                uses(translation, term, into),
                is_used,
                "{term} in {translation}"
            );
        }
    }

    /// Run it in a release build: `cargo test --release -p translation --lib large_glossary -- --ignored --nocapture`.
    #[test]
    #[ignore = "measures time"]
    fn a_large_glossary_takes_little_time() {
        let words: Vec<String> = (0..2_000).map(|n| format!("word{n} thing")).collect();
        let start = std::time::Instant::now();
        let search = TermSearch::new(&read(&words.join("\n")), Language::of("en"));
        println!("{:?} to make ready", start.elapsed());
        let text = "There is a word7 thing in this paragraph of a usual length. ".repeat(8);
        let start = std::time::Instant::now();
        for _ in 0..100 {
            assert_eq!(search.terms_in(&text).len(), 1);
        }
        println!("{:?} for a paragraph", start.elapsed() / 100);
    }
}
