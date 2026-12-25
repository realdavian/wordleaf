//! What an Office file has to say about the language of its words, so that the program chooses fonts for them,
//! checks their spelling and writes them in the right direction.

/// Office chooses the font of a letter by the group its script is in, and each group has a language of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ScriptGroup {
    Western,
    EastAsian,
    /// Scripts whose letters join or change with their neighbours, such as Arabic, Thai and Hindi.
    Complex,
}

/// The language of a translation, as an Office file names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct OfficeLanguage {
    /// With its country, such as "fr-FR": Office does not know a language alone.
    pub(crate) name: String,
    pub(crate) group: ScriptGroup,
    pub(crate) is_right_to_left: bool,
}

const EAST_ASIAN: [&str; 4] = ["zh", "yue", "ja", "ko"];

const COMPLEX: [&str; 24] = [
    "ar", "bn", "bo", "fa", "gu", "he", "hi", "km", "kn", "lo", "ml", "mr", "my", "ne", "pa", "ps",
    "sd", "si", "ta", "te", "th", "ug", "ur", "yi",
];

const RIGHT_TO_LEFT: [&str; 8] = ["ar", "fa", "he", "ps", "sd", "ug", "ur", "yi"];

/// The country to name with a language that comes without one, where its code is not the language's own.
const COUNTRIES: [(&str, &str); 57] = [
    ("af", "ZA"),
    ("am", "ET"),
    ("ar", "SA"),
    ("be", "BY"),
    ("bn", "BD"),
    ("bo", "CN"),
    ("bs", "Latn-BA"),
    ("ca", "ES"),
    ("cs", "CZ"),
    ("cy", "GB"),
    ("da", "DK"),
    ("el", "GR"),
    ("en", "US"),
    ("et", "EE"),
    ("eu", "ES"),
    ("fa", "IR"),
    ("fil", "PH"),
    ("ga", "IE"),
    ("gl", "ES"),
    ("gu", "IN"),
    ("he", "IL"),
    ("hi", "IN"),
    ("hy", "AM"),
    ("ja", "JP"),
    ("ka", "GE"),
    ("kk", "KZ"),
    ("km", "KH"),
    ("kn", "IN"),
    ("ko", "KR"),
    ("lo", "LA"),
    ("ml", "IN"),
    ("mr", "IN"),
    ("ms", "MY"),
    ("my", "MM"),
    ("ne", "NP"),
    ("no", "NO"),
    ("pa", "IN"),
    ("ps", "AF"),
    ("pt", "PT"),
    ("sd", "Arab-PK"),
    ("si", "LK"),
    ("sl", "SI"),
    ("sq", "AL"),
    ("sr", "Cyrl-RS"),
    ("sv", "SE"),
    ("sw", "KE"),
    ("ta", "IN"),
    ("te", "IN"),
    ("ug", "CN"),
    ("uk", "UA"),
    ("ur", "PK"),
    ("uz", "Latn-UZ"),
    ("vi", "VN"),
    ("yi", "001"),
    ("yue", "HK"),
    ("zh", "CN"),
    ("mn", "MN"),
];

impl OfficeLanguage {
    /// From a code such as "zh", "zh-Hant" or "pt-BR".
    pub(crate) fn of(code: &str) -> Self {
        let mut parts = code.trim().split(['-', '_']);
        let language = parts.next().unwrap_or_default().to_ascii_lowercase();
        let rest: Vec<&str> = parts.collect();
        let is = |wanted: &str| rest.iter().any(|part| part.eq_ignore_ascii_case(wanted));
        let name = match language.as_str() {
            // Norwegian and Cantonese go by other names there.
            "no" => "nb-NO".to_owned(),
            "yue" => "zh-HK".to_owned(),
            "zh" if is("HK") || is("MO") => "zh-HK".to_owned(),
            "zh" if is("Hant") || is("TW") => "zh-TW".to_owned(),
            "zh" => "zh-CN".to_owned(),
            _ if !rest.is_empty() => format!("{language}-{}", rest.join("-")),
            _ => {
                let country = COUNTRIES
                    .iter()
                    .find(|(known, _)| *known == language)
                    .map_or_else(|| language.to_ascii_uppercase(), |(_, c)| (*c).to_owned());
                format!("{language}-{country}")
            }
        };
        let group = match language.as_str() {
            known if EAST_ASIAN.contains(&known) => ScriptGroup::EastAsian,
            known if COMPLEX.contains(&known) => ScriptGroup::Complex,
            _ => ScriptGroup::Western,
        };
        Self {
            name,
            group,
            is_right_to_left: RIGHT_TO_LEFT.contains(&language.as_str()),
        }
    }
}

/// The fonts that come with Office for the letters of a language, with serifs and without, and parts of the names
/// of all fonts that are known to have these letters.
struct EastAsianFonts {
    with_serifs: &'static str,
    without_serifs: &'static str,
    known: &'static [&'static str],
}

const SIMPLIFIED: EastAsianFonts = EastAsianFonts {
    with_serifs: "SimSun",
    without_serifs: "DengXian",
    known: &[
        "simsun",
        "simhei",
        "simkai",
        "kaiti",
        "fangsong",
        "yahei",
        "dengxian",
        "stsong",
        "stheiti",
        "stkaiti",
        "songti",
        "heiti sc",
        "pingfang sc",
        "cjk sc",
        "han sans",
        "han serif",
        "宋体",
        "黑体",
        "楷体",
        "仿宋",
        "等线",
        "雅黑",
    ],
};

const TRADITIONAL: EastAsianFonts = EastAsianFonts {
    with_serifs: "PMingLiU",
    without_serifs: "Microsoft JhengHei",
    known: &[
        "mingliu",
        "jhenghei",
        "dfkai",
        "biaukai",
        "heiti tc",
        "songti tc",
        "pingfang tc",
        "pingfang hk",
        "cjk tc",
        "cjk hk",
        "細明體",
        "標楷體",
        "正黑體",
    ],
};

const JAPANESE: EastAsianFonts = EastAsianFonts {
    with_serifs: "MS PMincho",
    without_serifs: "MS PGothic",
    known: &[
        "mincho",
        "ms gothic",
        "ms pgothic",
        "ms ui gothic",
        "yu gothic",
        "yugothic",
        "meiryo",
        "hiragino",
        "osaka",
        "cjk jp",
        "明朝",
        "ゴシック",
        "メイリオ",
        "教科書体",
    ],
};

const KOREAN: EastAsianFonts = EastAsianFonts {
    with_serifs: "Batang",
    without_serifs: "Malgun Gothic",
    known: &[
        "batang", "malgun", "gulim", "dotum", "gungsuh", "nanum", "apple sd", "cjk kr", "바탕",
        "맑은", "굴림", "돋움", "궁서",
    ],
};

impl OfficeLanguage {
    /// The font to name for the letters of this language in place of `named`, which hasn't got them; Office would
    /// look for each letter by itself and mix several fonts within a word. `None` where `named` has them, or where
    /// the language is not an East Asian one. `beside` is the font of the Western letters.
    pub(crate) fn font_in_place_of(&self, named: &str, beside: &str) -> Option<&'static str> {
        let fonts = self.east_asian_fonts()?;
        let named = named.to_lowercase();
        if fonts.known.iter().any(|known| named.contains(known)) {
            return None;
        }
        Some(if has_serifs(beside) {
            fonts.with_serifs
        } else {
            fonts.without_serifs
        })
    }

    /// The font for the entry that a theme has for a script, such as "Hans". PowerPoint goes by that entry before
    /// all others, and themes until 2012 name a Chinese font with serifs there, whatever the Western font is.
    /// `None` when the entry can stay.
    pub(crate) fn font_of_theme(
        &self,
        script: &str,
        named: &str,
        beside: &str,
    ) -> Option<&'static str> {
        let fonts = self.east_asian_fonts()?;
        let old = match script {
            "Hans" => ["宋体", "simsun"],
            "Hant" => ["新細明體", "pmingliu"],
            _ => return None,
        };
        // The entry for the other way of writing Chinese is not used.
        let is_own = fonts.known.iter().any(|known| old.contains(known));
        let is_old = old.contains(&named.to_lowercase().as_str());
        (is_own && is_old && !has_serifs(beside)).then_some(fonts.without_serifs)
    }

    fn east_asian_fonts(&self) -> Option<EastAsianFonts> {
        if self.group != ScriptGroup::EastAsian {
            return None;
        }
        Some(match self.name.as_str() {
            "ja-JP" => JAPANESE,
            "ko-KR" => KOREAN,
            "zh-TW" | "zh-HK" => TRADITIONAL,
            _ => SIMPLIFIED,
        })
    }
}

fn has_serifs(font: &str) -> bool {
    const NAMES: [&str; 9] = [
        "times",
        "roman",
        "cambria",
        "georgia",
        "garamond",
        "palatino",
        "book antiqua",
        "century",
        "serif",
    ];
    let font = font.to_lowercase();
    !font.contains("sans") && NAMES.iter().any(|name| font.contains(name))
}

/// Whether a text has letters that are written from right to left.
pub(crate) fn has_right_to_left_letters(text: &str) -> bool {
    text.chars().any(
        |c| matches!(c, '\u{590}'..='\u{8ff}' | '\u{fb1d}'..='\u{fdff}' | '\u{fe70}'..='\u{feff}'),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_font_without_the_letters_gives_way_to_one_that_has_them() {
        let for_language = |code: &str, named: &str, beside: &str| {
            OfficeLanguage::of(code).font_in_place_of(named, beside)
        };
        for (code, named, beside, font) in [
            ("zh", "Times New Roman", "Times", Some("SimSun")),
            ("zh", "Arial", "Arial", Some("DengXian")),
            ("zh", "MS Mincho", "Cambria", Some("SimSun")),
            ("zh", "微软雅黑", "Arial", None),
            ("zh-Hant", "SimSun", "Open Sans", Some("Microsoft JhengHei")),
            (
                "ja",
                "Times New Roman",
                "Times New Roman",
                Some("MS PMincho"),
            ),
            ("ja", "Yu Gothic", "Arial", None),
            ("ko", "", "Calibri", Some("Malgun Gothic")),
            ("fr", "Arial", "Arial", None),
        ] {
            assert_eq!(for_language(code, named, beside), font, "{code} {named}");
        }
    }

    #[test]
    fn a_language_is_named_with_a_country() {
        for (code, name) in [
            ("zh", "zh-CN"),
            ("zh-Hant", "zh-TW"),
            ("zh_HK", "zh-HK"),
            ("fr", "fr-FR"),
            ("pt-BR", "pt-BR"),
            ("ja", "ja-JP"),
            ("vi", "vi-VN"),
            ("no", "nb-NO"),
        ] {
            assert_eq!(OfficeLanguage::of(code).name, name);
        }
        let arabic = OfficeLanguage::of("ar");
        assert_eq!(arabic.group, ScriptGroup::Complex);
        assert!(arabic.is_right_to_left);
        assert_eq!(OfficeLanguage::of("ko").group, ScriptGroup::EastAsian);
    }
}
