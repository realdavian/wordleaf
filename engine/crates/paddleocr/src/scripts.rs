//! Which model reads which language.

/// What the letters of one model are for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Script {
    /// The name of the model's files.
    pub(crate) name: &'static str,
    pub(crate) is_right_to_left: bool,
    languages: &'static [&'static str],
}

const fn from_the_left(name: &'static str, languages: &'static [&'static str]) -> Script {
    Script {
        name,
        is_right_to_left: false,
        languages,
    }
}

/// A language is here only when its model has all the letters it is written with. Vietnamese is not: half of its
/// letters are missing, and it would be read without its accents.
const SCRIPTS: [Script; 9] = [
    from_the_left(
        "latin-and-chinese",
        &[
            "af", "az", "bs", "ca", "cs", "cy", "da", "de", "en", "es", "et", "eu", "fi", "fil",
            "fr", "ga", "gl", "hr", "hu", "id", "is", "it", "ja", "lt", "lv", "ms", "nl", "no",
            "pl", "pt", "ro", "sk", "sl", "sq", "sv", "sw", "tr", "uz", "yue", "zh",
        ],
    ),
    from_the_left(
        "cyrillic",
        &["be", "bg", "kk", "mk", "mn", "ru", "sr", "uk"],
    ),
    Script {
        name: "arabic",
        is_right_to_left: true,
        languages: &["ar", "fa", "ug", "ur"],
    },
    from_the_left("devanagari", &["hi", "mr", "ne"]),
    from_the_left("greek", &["el"]),
    from_the_left("korean", &["ko"]),
    from_the_left("tamil", &["ta"]),
    from_the_left("telugu", &["te"]),
    from_the_left("thai", &["th"]),
];

/// The languages that can be read, by their codes.
pub fn languages() -> impl Iterator<Item = &'static str> {
    SCRIPTS.iter().flat_map(|script| script.languages).copied()
}

/// For a code such as "de", "de-AT" or `zh_Hant`.
pub(crate) fn script_of(language: &str) -> Option<Script> {
    let primary = language.split(['-', '_']).next()?.to_ascii_lowercase();
    SCRIPTS
        .into_iter()
        .find(|script| script.languages.contains(&primary.as_str()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_language_is_found_by_the_first_part_of_its_code() {
        let name = |language| script_of(language).map(|script| script.name);
        assert_eq!(name("de-AT"), Some("latin-and-chinese"));
        assert_eq!(name("zh_Hant"), Some("latin-and-chinese"));
        assert_eq!(name("RU"), Some("cyrillic"));
        assert_eq!(name("vi"), None);
        assert_eq!(name(""), None);
    }

    #[test]
    fn no_language_is_there_twice() {
        let all: std::collections::HashSet<_> = languages().collect();
        assert_eq!(all.len(), languages().count());
    }
}
