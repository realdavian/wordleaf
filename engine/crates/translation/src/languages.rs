//! The languages a text can be translated into, by the names that a model is given.

/// The languages of the Hy-MT3 model card, by the names the card uses.
const NAMES: [(&str, &str); 38] = [
    ("ar", "Arabic"),
    ("bn", "Bengali"),
    ("bo", "Tibetan"),
    ("cs", "Czech"),
    ("de", "German"),
    ("en", "English"),
    ("es", "Spanish"),
    ("fa", "Persian"),
    ("fil", "Filipino"),
    ("fr", "French"),
    ("gu", "Gujarati"),
    ("he", "Hebrew"),
    ("hi", "Hindi"),
    ("id", "Indonesian"),
    ("it", "Italian"),
    ("ja", "Japanese"),
    ("kk", "Kazakh"),
    ("km", "Khmer"),
    ("ko", "Korean"),
    ("mn", "Mongolian"),
    ("mr", "Marathi"),
    ("ms", "Malay"),
    ("my", "Burmese"),
    ("nl", "Dutch"),
    ("pl", "Polish"),
    ("pt", "Portuguese"),
    ("ru", "Russian"),
    ("ta", "Tamil"),
    ("te", "Telugu"),
    ("th", "Thai"),
    ("tr", "Turkish"),
    ("ug", "Uyghur"),
    ("uk", "Ukrainian"),
    ("ur", "Urdu"),
    ("vi", "Vietnamese"),
    ("yue", "Cantonese"),
    ("zh", "Chinese"),
    ("zh-Hant", "Traditional Chinese"),
];

/// More languages that large models know. How well a model knows each of them is not tested here.
const MORE_NAMES: [(&str, &str); 38] = [
    ("af", "Afrikaans"),
    ("am", "Amharic"),
    ("az", "Azerbaijani"),
    ("be", "Belarusian"),
    ("bg", "Bulgarian"),
    ("bs", "Bosnian"),
    ("ca", "Catalan"),
    ("cy", "Welsh"),
    ("da", "Danish"),
    ("el", "Greek"),
    ("et", "Estonian"),
    ("eu", "Basque"),
    ("fi", "Finnish"),
    ("ga", "Irish"),
    ("gl", "Galician"),
    ("hr", "Croatian"),
    ("hu", "Hungarian"),
    ("hy", "Armenian"),
    ("is", "Icelandic"),
    ("ka", "Georgian"),
    ("kn", "Kannada"),
    ("lo", "Lao"),
    ("lt", "Lithuanian"),
    ("lv", "Latvian"),
    ("mk", "Macedonian"),
    ("ml", "Malayalam"),
    ("ne", "Nepali"),
    ("no", "Norwegian"),
    ("pa", "Punjabi"),
    ("ro", "Romanian"),
    ("si", "Sinhala"),
    ("sk", "Slovak"),
    ("sl", "Slovenian"),
    ("sq", "Albanian"),
    ("sr", "Serbian"),
    ("sv", "Swedish"),
    ("sw", "Swahili"),
    ("uz", "Uzbek"),
];

/// The languages a model can translate into.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LanguagesOfModel {
    /// Those of the Hy-MT3 model card.
    HyMt3,
    /// Every language known here: the user judges how well the model knows it.
    AllKnown,
}

impl LanguagesOfModel {
    pub fn all(self) -> impl Iterator<Item = Language> {
        let more: &[(&'static str, &'static str)] = match self {
            Self::HyMt3 => &[],
            Self::AllKnown => &MORE_NAMES,
        };
        NAMES
            .iter()
            .chain(more)
            .map(|&(code, name)| Language { code, name })
    }

    /// The language with this code, if it is one of them.
    pub fn find(self, code: &str) -> Option<Language> {
        let wanted = Language::of(code)?;
        self.all().find(|language| *language == wanted)
    }
}

/// A language by its code, such as `zh`, `zh-CN`, `zh_Hant` or `de-AT`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Language {
    pub code: &'static str,
    /// Its name in English.
    pub name: &'static str,
}

impl Language {
    /// `None` when it is not one of the languages known here.
    pub fn of(code: &str) -> Option<Self> {
        let code = code.trim().to_ascii_lowercase();
        let mut parts = code.split(['-', '_']);
        let mut primary = parts.next()?;
        if primary == "zh" && parts.any(|part| ["hant", "tw", "hk", "mo"].contains(&part)) {
            primary = "zh-Hant";
        }
        LanguagesOfModel::AllKnown
            .all()
            .find(|language| language.code == primary)
    }

    /// Whether a space stands between two sentences.
    pub(crate) fn puts_spaces_between_sentences(self) -> bool {
        !["zh", "zh-Hant", "yue", "ja"].contains(&self.code)
    }

    /// Whether the character belongs to the script this language is written in. `None` for those in Latin
    /// letters, which many texts of other languages have too.
    pub(crate) fn writes_with(self, c: char) -> Option<bool> {
        let blocks: &[(char, char)] = match self.code {
            "zh" | "zh-Hant" | "yue" => &[('\u{3400}', '\u{9fff}'), ('\u{20000}', '\u{3ffff}')],
            "ja" => &[('\u{3040}', '\u{30ff}'), ('\u{3400}', '\u{9fff}')],
            "ko" => &[('\u{ac00}', '\u{d7af}'), ('\u{1100}', '\u{11ff}')],
            "ru" | "uk" | "kk" | "be" | "bg" | "mk" => &[('\u{0400}', '\u{052f}')],
            "mn" => &[('\u{0400}', '\u{052f}'), ('\u{1800}', '\u{18af}')],
            "ar" | "fa" | "ur" | "ug" => &[('\u{0600}', '\u{077f}'), ('\u{fb50}', '\u{feff}')],
            "he" => &[('\u{0590}', '\u{05ff}')],
            "hi" | "mr" | "ne" => &[('\u{0900}', '\u{097f}')],
            "bn" => &[('\u{0980}', '\u{09ff}')],
            "gu" => &[('\u{0a80}', '\u{0aff}')],
            "ta" => &[('\u{0b80}', '\u{0bff}')],
            "te" => &[('\u{0c00}', '\u{0c7f}')],
            "th" => &[('\u{0e00}', '\u{0e7f}')],
            "bo" => &[('\u{0f00}', '\u{0fff}')],
            "my" => &[('\u{1000}', '\u{109f}')],
            "am" => &[('\u{1200}', '\u{139f}')],
            "el" => &[('\u{0370}', '\u{03ff}'), ('\u{1f00}', '\u{1fff}')],
            "hy" => &[('\u{0530}', '\u{058f}')],
            "ka" => &[('\u{10a0}', '\u{10ff}'), ('\u{1c90}', '\u{1cbf}')],
            "kn" => &[('\u{0c80}', '\u{0cff}')],
            "lo" => &[('\u{0e80}', '\u{0eff}')],
            "ml" => &[('\u{0d00}', '\u{0d7f}')],
            "pa" => &[('\u{0a00}', '\u{0a7f}')],
            "si" => &[('\u{0d80}', '\u{0dff}')],
            "km" => &[('\u{1780}', '\u{17ff}')],
            _ => return None,
        };
        Some(
            blocks
                .iter()
                .any(|&(first, last)| (first..=last).contains(&c)),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_language_is_known_however_its_code_is_written() {
        for (code, name) in [
            ("zh", "Chinese"),
            ("zh-CN", "Chinese"),
            ("zh_Hant", "Traditional Chinese"),
            ("ZH-tw", "Traditional Chinese"),
            ("de-AT", "German"),
            (" ja ", "Japanese"),
        ] {
            assert_eq!(
                Language::of(code).map(|language| language.name),
                Some(name),
                "{code}"
            );
        }
        assert_eq!(Language::of("xx"), None);
        assert_eq!(Language::of(""), None);
    }

    #[test]
    fn the_small_model_knows_fewer_languages_than_large_ones() {
        let into = |languages: LanguagesOfModel, code| languages.find(code).map(|found| found.name);

        assert_eq!(into(LanguagesOfModel::HyMt3, "de-AT"), Some("German"));
        assert_eq!(into(LanguagesOfModel::HyMt3, "sv"), None);
        assert_eq!(into(LanguagesOfModel::AllKnown, "sv-SE"), Some("Swedish"));
        assert_eq!(into(LanguagesOfModel::AllKnown, "xx"), None);
        let codes: std::collections::HashSet<_> = LanguagesOfModel::AllKnown
            .all()
            .map(|language| language.code)
            .collect();
        assert_eq!(codes.len(), NAMES.len() + MORE_NAMES.len(), "no code twice");
    }
}
