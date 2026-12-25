//! Numbers that a translation has lost or added.
//!
//! They are compared by value, so "5 million", "500万" and "5 Millionen" are the same. A number that the other side
//! writes as a word, a Chinese numeral or a month is not reported. In languages whose words for numbers are not known
//! here, small whole numbers and differences of scale are not reported either. The rules were found with some
//! thousands of real translations, and each has its example in the tests.

use std::sync::LazyLock;

use unicode_normalization::UnicodeNormalization;

use crate::number_words::{german_beginning, is_counted, magnitude, months, words};
use crate::pattern::Pattern;

#[derive(Debug, Default, PartialEq)]
pub(crate) struct NumberDifferences {
    /// Each in order of size.
    pub(crate) lost: Vec<f64>,
    pub(crate) added: Vec<f64>,
}

macro_rules! pattern {
    ($pattern:expr) => {{
        static PATTERN: LazyLock<Pattern> = LazyLock::new(|| Pattern::new($pattern));
        &*PATTERN
    }};
}

/// `from` and `into` are codes of languages; an unknown one is an empty text.
pub(crate) fn number_differences(
    source: &str,
    translation: &str,
    from: &str,
    into: &str,
) -> NumberDifferences {
    let source = prepared(source, from);
    let translation = prepared(translation, into);
    let in_source = in_digits(&source, from);
    let in_translation = in_digits(&translation, into);
    let mut lost = without(&in_source, &in_translation);
    let mut added = without(&in_translation, &in_source);
    forgive_afternoons(&source, &mut lost, &mut added);
    forgive_afternoons(&translation, &mut added, &mut lost);
    // A number that the other side holds inside a name ("FTSE250", "x6") is neither lost nor invented.
    lost = without(&lost, &glued(&translation));
    added = without(&added, &glued(&source));
    // Chinese and Japanese write "a year" and "a day" with a one.
    if is_east_asian(from) {
        lost = without(&lost, &counting_ones(&source));
    }
    if is_east_asian(into) {
        added = without(&added, &counting_ones(&translation));
    }
    // A year, or the base of a rate ("per 100,000"), that is said twice may be said once.
    lost.retain(|&number| !may_be_said_once(number) || !has(&in_translation, number));
    added.retain(|&number| !may_be_said_once(number) || !has(&in_source, number));
    // Where the words for numbers are not known, a small one may have been written out ("tres gatos"), and a large
    // one given with a unit of scale that is not read ("5 millones", "500만").
    let knows_words = |language| words(language).is_some() || is_east_asian(language);
    if !knows_words(from) || !knows_words(into) {
        forgive_scale(&mut lost, &mut added);
    }
    if !knows_words(into) {
        lost.retain(|&number| !is_small_whole(number));
    }
    if !knows_words(from) {
        added.retain(|&number| !is_small_whole(number));
    }
    let as_words = written_otherwise(&translation, into);
    lost.retain(|&number| !has(&as_words, number));
    let as_words = written_otherwise(&source, from);
    added.retain(|&number| !has(&as_words, number));
    lost.sort_by(f64::total_cmp);
    added.sort_by(f64::total_cmp);
    NumberDifferences { lost, added }
}

// Counting

fn same(one: f64, other: f64) -> bool {
    (one - other).abs() <= 1e-9 * one.abs().max(other.abs())
}

fn has(numbers: &[f64], number: f64) -> bool {
    numbers.iter().any(|&other| same(other, number))
}

/// The numbers that are left when each of the others has taken away one that is the same.
fn without(numbers: &[f64], others: &[f64]) -> Vec<f64> {
    let mut left = numbers.to_vec();
    for &other in others {
        take(&mut left, other);
    }
    left
}

fn take(numbers: &mut Vec<f64>, number: f64) -> bool {
    let place = numbers.iter().position(|&other| same(other, number));
    if let Some(place) = place {
        numbers.swap_remove(place);
    }
    place.is_some()
}

fn is_small_whole(number: f64) -> bool {
    number.fract() == 0.0 && number <= 100.0
}

fn may_be_said_once(number: f64) -> bool {
    number.fract() == 0.0
        && ((1900.0..=2099.0).contains(&number) || [1e3, 1e4, 1e5, 1e6].contains(&number))
}

/// Takes out each lost number that was added at a power of ten times its size, or the other way round.
fn forgive_scale(lost: &mut Vec<f64>, added: &mut Vec<f64>) {
    lost.retain(|&number| {
        let at_another_scale = added.iter().position(|&other| {
            let power = (number / other).abs().log10();
            number > 0.0 && other > 0.0 && (power - power.round()).abs() < 1e-9
        });
        if let Some(place) = at_another_scale {
            added.swap_remove(place);
        }
        at_another_scale.is_none()
    });
}

/// Forgives "10 PM" written as 22 o'clock on the other side.
fn forgive_afternoons(text: &str, here: &mut Vec<f64>, there: &mut Vec<f64>) {
    // The first hour of a range such as "6-8 p.m.", then a single time, then the East Asian words.
    let times = pattern!(
        r"(\d{1,2})(?:[:.h]\d\d)?(?=\s*(?:[-–~～]|to)\s*\d{1,2}(?:[:.h]\d\d)?\s*[Pp]\.?\s?[Mm](?![A-Za-z]))|(\d{1,2})(?:[:.h]\d\d)?\s*[Pp]\.?\s?[Mm](?![A-Za-z])|(?:午後|下午|晚上)\s?(\d{1,2})(?:(?:時|点|點)?(?:から|至|到|[-–~～])(\d{1,2}))?"
    );
    for groups in times.groups(text) {
        for hour in groups.iter().skip(1).flatten() {
            let Ok(hour) = hour.as_str().parse::<f64>() else {
                continue;
            };
            if hour < 12.0 && has(here, hour) && has(there, hour + 12.0) {
                take(here, hour);
                take(there, hour + 12.0);
            }
        }
    }
}

// Digits

fn is_east_asian(language: &str) -> bool {
    ["zh", "zh-Hant", "yue", "ja"].contains(&language)
}

/// The mark before the fraction of a number. `None` where it is not known, or differs between the countries that
/// write a language.
fn decimal_mark(language: &str) -> Option<char> {
    match language {
        "en" | "zh" | "zh-Hant" | "yue" | "ja" | "ko" => Some('.'),
        "de" | "fr" | "it" | "pt" | "nl" | "pl" | "ru" | "uk" | "cs" | "tr" | "id" | "vi" => {
            Some(',')
        }
        _ => None,
    }
}

/// The numbers written in digits. Digits glued to a Latin letter belong to a name or a unit ("R2", "ResNet50") and
/// are not compared.
fn in_digits(text: &str, language: &str) -> Vec<f64> {
    // The minutes of "22h30" are a number of their own.
    let digits = pattern!(
        r"(?:(?<![A-Za-z\d])|(?<=\d[hH]))(?<![A-Za-z]\d[.,])(?<![A-Za-z]\d\d[.,])(?:\d{1,3}(?:[.,' ]\d{3})+(?!\d)(?:[.,]\d+)?|\d+(?:[.,]\d+)?)"
    );
    let mut numbers: Vec<f64> = Vec::new();
    let mut previous = (usize::MAX, 1.0);
    for range in digits.ranges(text) {
        let (factor, length) = multiplier(&text[range.end..], language);
        let number = value_of(&text[range.clone()], decimal_mark(language)) * factor;
        let (end, larger) = previous;
        match numbers.last_mut() {
            // "1億5000万" is one number: a smaller part right after a large unit belongs to it.
            Some(last) if range.start == end && larger >= 1e4 && factor < larger => *last += number,
            _ => numbers.push(number),
        }
        previous = (range.end + length, factor);
    }
    numbers
}

fn value_of(digits: &str, decimal: Option<char>) -> f64 {
    let is_mark = |c: char| !c.is_ascii_digit();
    let groups: Vec<&str> = digits.split(is_mark).filter(|g| !g.is_empty()).collect();
    let mut marks: Vec<char> = digits.chars().filter(|&c| is_mark(c)).collect();
    marks.sort_unstable();
    marks.dedup();
    let whole = |groups: &[&str]| groups.concat();
    let Some((last, before)) = groups.split_last().filter(|(_, before)| !before.is_empty()) else {
        return digits.parse().unwrap_or(0.0);
    };
    let as_fraction = || format!("{}.{last}", whole(before)).parse().unwrap_or(0.0);
    // One decimal mark makes a fraction, whatever follows it: "1.234" is not 1234 in English.
    if before.len() == 1 && decimal.is_some_and(|decimal| marks == [decimal]) {
        return as_fraction();
    }
    let are_thousands = groups[1..].iter().all(|group| group.len() == 3) && groups[0] != "0";
    if marks.len() == 1 && are_thousands {
        return whole(&groups).parse().unwrap_or(0.0);
    }
    as_fraction()
}

/// What the text after digits multiplies them by, and how long that text is.
fn multiplier(rest: &str, language: &str) -> (f64, usize) {
    // 千 before one of these is "kilo" (千克, 千米 and so on), 兆 is "mega" in the same way, and 百帕 is a
    // hectopascal. "百分" begins "percent". Chinese often puts a space between the digits and 万 or 亿.
    let units = pattern!(
        r"\A(?: ?(?:[万萬億亿]|兆(?!帕|瓦|赫|伏|焦|欧|歐|字节|位元))|十|百(?!分|帕)|千(?!克|米|瓦|卡|焦|帕|赫|伏|升|欧|歐|字节|位元))(?:十|百(?!分|帕)|[万萬億亿]|兆(?!帕|瓦|赫|伏|焦|欧|歐|字节|位元)|千(?!克|米|瓦|卡|焦|帕|赫|伏|升|欧|歐|字节|位元))*"
    );
    if let Some(units) = units.all(rest).next() {
        let factor = units
            .chars()
            .filter_map(|unit| small_unit(unit).or(large_unit(unit)));
        return (factor.product(), units.len());
    }
    if pattern!(r"\A[kK](?![A-Za-z])").is_in(rest) {
        return (1e3, 1);
    }
    let word = pattern!(r"\A[ \-]?[A-Za-z]+").all(rest).next();
    word.and_then(|word| {
        let name = word.trim_start_matches([' ', '-']).to_lowercase();
        Some((magnitude(&name, language)?, word.len()))
    })
    .unwrap_or((1.0, 0))
}

fn glued(text: &str) -> Vec<f64> {
    pattern!(r"(?<=[A-Za-z])\d+(?:\.\d+)?")
        .all(text)
        .filter_map(|digits| digits.parse().ok())
        .collect()
}

/// A one before a character of Chinese or Japanese, which counts something.
fn counting_ones(text: &str) -> Vec<f64> {
    pattern!(r"(?<![\d.,])1(?=[\x{3040}-\x{30FF}\x{3400}-\x{9FFF}])")
        .ranges(text)
        .map(|_| 1.0)
        .collect()
}

// Numbers written otherwise

fn small_unit(c: char) -> Option<f64> {
    match c {
        '十' => Some(10.0),
        '百' => Some(100.0),
        '千' => Some(1000.0),
        _ => None,
    }
}

fn large_unit(c: char) -> Option<f64> {
    match c {
        '万' | '萬' => Some(1e4),
        '億' | '亿' => Some(1e8),
        '兆' => Some(1e12),
        _ => None,
    }
}

fn chinese_digit(c: char) -> Option<f64> {
    let digit = match c {
        '零' | '〇' => 0,
        '一' => 1,
        '二' | '两' | '兩' => 2,
        '三' => 3,
        '四' => 4,
        '五' => 5,
        '六' => 6,
        '七' => 7,
        '八' => 8,
        '九' => 9,
        _ => return None,
    };
    Some(f64::from(digit))
}

fn chinese_value(numeral: &str) -> f64 {
    let digits: Vec<f64> = numeral.chars().filter_map(chinese_digit).collect();
    // "二〇二四"
    if digits.len() > 1 && digits.len() == numeral.chars().count() {
        return digits.iter().fold(0.0, |value, digit| 10.0 * value + digit);
    }
    let (mut total, mut section, mut digit) = (0.0, 0.0, 0.0);
    for c in numeral.chars() {
        if let Some(value) = chinese_digit(c) {
            digit = value;
        } else if let Some(unit) = small_unit(c) {
            section += if digit == 0.0 { unit } else { digit * unit };
            digit = 0.0;
        } else if let Some(unit) = large_unit(c) {
            let below = section + digit;
            if total < unit {
                let count: f64 = total + below;
                total = if count == 0.0 { unit } else { count * unit };
            } else {
                total += below * unit;
            }
            (section, digit) = (0.0, 0.0);
        }
    }
    total + section + digit
}

fn roman_value(numeral: &str) -> f64 {
    let (mut total, mut largest) = (0.0, 0.0);
    for c in numeral.chars().rev() {
        let value: f64 = match c {
            'I' => 1.0,
            'V' => 5.0,
            'X' => 10.0,
            _ => 50.0,
        };
        total += if value < largest { -value } else { value };
        largest = value.max(largest);
    }
    total
}

/// The numbers that the text writes as words, Chinese numerals, Roman numerals or months.
fn written_otherwise(text: &str, language: &str) -> Vec<f64> {
    // A numeral that follows digits is their unit ("50万"), not a number of its own.
    let chinese = pattern!(r"(?<![\d.])(?<!\d )[零〇一二两兩三四五六七八九十百千万萬億亿兆]+");
    let mut found: Vec<f64> = chinese.all(text).map(chinese_value).collect();
    // "World War II". Two or more letters, so that the English "I" is no number. French adds an ending: "XIIe".
    let roman = pattern!(r"(?<![\p{L}\p{N}])[IVXL]{2,7}(?=(?:e|ᵉ|ème)?(?![\p{L}\p{N}]))");
    found.extend(roman.all(text).map(roman_value));
    let (words, months) = (words(language), months(language));
    if words.is_none() && months.is_none() {
        return found;
    }
    let in_small_letters = text.to_lowercase();
    let phrases = [
        ("en", "around the clock", 24.0),
        ("en", "chi-square", 2.0),
        ("de", "rund um die uhr", 24.0),
    ];
    for (of_language, phrase, number) in phrases {
        if of_language == language && in_small_letters.contains(phrase) {
            found.push(number);
        }
    }
    let mut previous: Option<f64> = None;
    for word in pattern!(r"\p{L}+").all(text) {
        let name = word.to_lowercase();
        // English months need their capital, so that "may" is not taken for the month.
        if language != "en" || word.starts_with(char::is_uppercase) {
            found.extend(months.and_then(|months| months.get(&name)));
        }
        let number = words.and_then(|words| words.get(&name).copied());
        let number = number.or_else(|| match language {
            "de" => german_beginning(&name),
            _ => None,
        });
        if let Some(number) = number {
            found.push(number);
            if let Some(previous) = previous {
                // "five million", "two decades", but "twenty five"
                let multiplies = number >= 100.0 || is_counted(&name);
                found.push(if multiplies {
                    previous * number
                } else {
                    previous + number
                });
            }
        }
        previous = number;
    }
    found
}

// Spelling

/// The text in one spelling, with each number written once and apart from its neighbours.
fn prepared(text: &str, language: &str) -> String {
    // "[1,2]" refers to two things. It would be read as one number where the comma marks a fraction.
    let text = pattern!(r"[\[【［][\d\s,;、，–—~\-]+[\]】］]").replaced_by(text, |groups| {
        let inside = groups.get(0).map_or("", |whole| whole.as_str());
        pattern!(r"\D+").replaced(inside, "、")
    });
    // Part of a phrase: "a 50–50 split" is an equal one, "3rd party" is a third party.
    let text =
        pattern!(r"(?<![\d.,])50\s?[-–/:]\s?50(?![\d.,])|\b3rd(?=[- ]part)").replaced(&text, "");
    // The "e" of "8.57 e-04".
    let text = pattern!(r"(?<=\d)\s?[eE](?=[-+−]\d+(?![A-Za-z\d]))").replaced(&text, "×10");
    // 憶 for 億 is a common slip.
    let text = pattern!(r"(?<=[0-9０-９])憶").replaced(&text, "億");
    // "0,1,2" lists numbers in any language: neither thousands nor a fraction is written like that.
    let short_list = pattern!(r"(?<![\d.,])\d{1,2}(?:,\d{1,2}){2,}(?![\d.,])");
    let mut text = short_list.replaced_by(&text, |groups| {
        let list = groups.get(0).map_or("", |whole| whole.as_str());
        list.replace(',', "、")
    });
    if ["en", "ja", "zh", "zh-Hant", "ko"].contains(&language) {
        // Where a point marks the fraction, a comma that does not mark thousands lists two numbers ("２，３回").
        text = pattern!(r"(?<=\d)[,，](?!\d{3}(?!\d))(?=\d)").replaced(&text, "、");
    }
    let text = in_plain_characters(&text);
    // The minutes of a full hour are not written in every language.
    let text = pattern!(r"(?<=\d)(?::00|[hH]00)(?!\d)").replaced(&text, "");
    // "11.5.648" is a date: three numbers.
    let text = pattern!(r"(?<![\d.])(\d{1,2})\.(\d{1,2})\.(\d{2,4})(?!\d|\.\d)")
        .replaced(&text, "${1} / ${2} / ${3}");
    // "24 heures sur 24" says one number.
    let text = pattern!(r"(\d+)((?: \p{L}+)? (?:sur|out of) )\1(?!\d)").replaced(&text, "${1}${2}");
    with_whole_years(&with_whole_decades(&text))
}

/// One spelling for full-width and compatibility characters and for the digits of all scripts, without the powers
/// of units: "m²" would become "m2", a number that no one wrote.
fn in_plain_characters(text: &str) -> String {
    let text = pattern!(r"[\x{339F}-\x{33A8}]").replaced(text, "m");
    let text = pattern!(r"(?<=[A-Za-zµμ])[²³]").replaced(&text, "");
    text.nfkc()
        .map(|c| match c {
            '\u{066B}' => '.',
            '\u{066C}' => ',',
            c => ascii_digit(c).unwrap_or(c),
        })
        .collect()
}

/// The digits of the scripts that the languages we know are written in.
fn ascii_digit(c: char) -> Option<char> {
    const ZEROS: [u32; 17] = [
        0x0660, 0x06F0, 0x0966, 0x09E6, 0x0A66, 0x0AE6, 0x0B66, 0x0BE6, 0x0C66, 0x0CE6, 0x0D66,
        0x0E50, 0x0ED0, 0x0F20, 0x1040, 0x17E0, 0x1810,
    ];
    let zero = ZEROS
        .into_iter()
        .find(|&zero| (zero..zero + 10).contains(&u32::from(c)))?;
    char::from_digit(u32::from(c) - zero, 10)
}

/// "20世纪70年代", the 70s of the 20th century, are the 1970s.
fn with_whole_decades(text: &str) -> String {
    let decades = pattern!(r"(?<!\d)(1\d|2[01])\s*(?:世纪|世紀)\s*(\d0)\s*(?=年代)");
    decades.replaced_by(text, |groups| {
        let part = |number| groups.get(number).map_or("", |part| part.as_str());
        let century: u32 = part(1).parse().unwrap_or_default();
        format!("{}{}", century.saturating_sub(1), part(2))
    })
}

/// "1981-87" means 1981 to 1987.
fn with_whole_years(text: &str) -> String {
    let short = pattern!(r"(?<![\d.,])(1[89]|20)(\d\d)([-–—~])(\d\d)(?!\d|[.,:/-]\d)");
    short.replaced_by(text, |groups| {
        let part = |number| groups.get(number).map_or("", |part| part.as_str());
        let (century, first, line, last) = (part(1), part(2), part(3), part(4));
        let repeated = if last > first { century } else { "" };
        format!("{century}{first}{line}{repeated}{last}")
    })
}

/// A number as a person would write it.
pub(crate) fn written(number: f64) -> String {
    number.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn differences(source: &str, translation: &str, from: &str, into: &str) -> [Vec<f64>; 2] {
        let found = number_differences(source, translation, from, into);
        [found.lost, found.added]
    }

    const NONE: [Vec<f64>; 2] = [vec![], vec![]];

    #[test]
    fn the_same_numbers_written_differently_are_not_reported() {
        for (source, translation, from, into) in [
            (
                "It costs 1,000.5 dollars.",
                "Es kostet 1.000,5 Dollar.",
                "en",
                "de",
            ),
            ("1,000 people", "1 000 personnes", "en", "fr"),
            ("1,000 people", "1\u{202F}000 personnes", "en", "fr"),
            ("Version 3.5 of 2024", "２０２４年の第3.5版", "en", "ja"),
            ("5 million users", "500万用户", "en", "zh"),
            ("1.5 billion", "15亿", "en", "zh"),
            ("1.5 billion", "1,5 Milliarden", "en", "de"),
            ("150 million", "1億5000万", "en", "ja"),
            ("10k followers", "1万フォロワー", "en", "ja"),
            ("2 Billionen", "2 trillion", "de", "en"),
            ("five million years", "500万年", "en", "zh"),
            ("a million reasons", "100万个理由", "en", "zh"),
            ("two dogs and twenty cats", "2匹の犬と20匹の猫", "en", "ja"),
            ("2 dogs", "两只狗", "en", "zh"),
            ("12 items", "十二件", "en", "zh"),
            ("3 cats", "drei Katzen", "en", "de"),
            ("December 5", "12月5日", "en", "zh"),
            ("12月5日", "December 5", "ja", "en"),
            ("the 1920s and the '90s", "1920年代和90年代", "en", "zh"),
            ("since the 1970s", "自20世纪70年代以来", "en", "zh"),
            ("the 1980s", "20 世紀 80 年代", "en", "zh-Hant"),
            ("about $25,000", "约 2.5 万美元", "en", "zh"),
            ("more than 130,000 people", "超过 13 万人", "en", "zh"),
            ("from 1981-87", "1981年から1987年まで", "en", "ja"),
            (
                "JANUARY 14th, 10:26 PM",
                "14. Januar, 22:26 Uhr",
                "en",
                "de",
            ),
            ("à 22h30", "10:30 p.m.", "fr", "en"),
            ("over the last century", "過去100年間", "en", "ja"),
            ("a single screw", "1本のネジ", "en", "ja"),
            ("22h26", "午後10時26分", "fr", "ja"),
            ("5 kg of flour", "5千克面粉", "en", "zh"),
            ("12 km away", "12千米远", "en", "zh"),
            ("a 3 kW motor", "3千瓦的电机", "en", "zh"),
            ("a 3 kW motor", "3千瓦のモーター", "en", "ja"),
            ("250 kcal and 8 kHz", "250千卡，8千赫茲", "en", "zh"),
            ("10,000 km", "1万千米", "en", "zh"),
            ("5,000 yen", "5千円", "en", "ja"),
            ("3,000 metres", "3千メートル", "en", "ja"),
            ("80 square metres", "80 m²", "en", "de"),
            ("about 80 m² of floor", "约80平方米", "en", "zh"),
            ("80 square metres", "80㎡", "en", "ja"),
            ("a 2 cm³ sample", "2立方厘米", "en", "zh"),
            ("Opens Jan. 13", "1 月 13 日开幕", "en", "zh"),
            ("12月5日", "Dec. 5", "ja", "en"),
            ("on 3 Sept", "9月3日", "en", "ja"),
            ("le 4 févr.", "2月4日", "fr", "ja"),
            ("the 3rd regiment", "das dritte Regiment", "en", "de"),
            ("in his early 20s", "vers la vingtaine", "en", "fr"),
            (
                "一番目は100人",
                "le premier compte une centaine de personnes",
                "ja",
                "fr",
            ),
            ("au siècle dernier", "過去100年間", "fr", "ja"),
            ("la deuxième porte", "2番目のドア", "fr", "ja"),
            ("In World War II.", "Im 2. Weltkrieg.", "en", "de"),
            ("from 6-8 p.m.", "von 18 bis 20 Uhr", "en", "de"),
            ("6 to 8 pm", "18時から20時", "en", "ja"),
            ("on 5/11/648", "am 11.5.648", "en", "de"),
            ("２，３回引っ張る", "pull 2 or 3 times", "ja", "en"),
            ("8.5 MPa", "8.5兆帕", "en", "zh"),
            ("2 MW and 50 hPa", "2兆瓦和50百帕", "en", "zh"),
            ("the 95th percentile", "第95百分位数", "en", "zh"),
            (
                "R2 = 0.38 over 100 km2",
                "R²＝0.38，100平方公里",
                "en",
                "ja",
            ),
            ("a ResNet50 model", "模型", "en", "zh"),
            ("between 7:00 and 10:00 am", "上午7点至10点", "en", "zh"),
            ("à 14h00", "at 2 p.m.", "fr", "en"),
            ("where i = 1,2,3 here", "i = 1、2、3", "en", "zh"),
            ("1,5 Liter", "1.5 liters", "de", "en"),
            (
                "from the late-12th into the 13th century",
                "du début du XIIe siècle jusqu'au XIIIe siècle",
                "en",
                "fr",
            ),
            (
                "De la fin du XIIe au XIIIe siècle.",
                "12世紀末から13世紀まで",
                "fr",
                "ja",
            ),
            (
                "20代前半で移り住んだ",
                "He moved in his early twenties.",
                "ja",
                "en",
            ),
            (
                "in his early 20s",
                "in seinen frühen Zwanzigern",
                "en",
                "de",
            ),
            (
                "the rate nearly tripled",
                "死亡率はほぼ3倍に増加",
                "en",
                "ja",
            ),
            ("ほぼ3倍増で", "almost threefold", "ja", "en"),
            ("le taux a presque triplé", "死亡率はほぼ3倍", "fr", "ja"),
            (
                "guarded 24 hours a day",
                "rund um die Uhr bewacht",
                "en",
                "de",
            ),
            (
                "FTSE250企業の同社",
                "The company, a FTSE 250 firm",
                "ja",
                "en",
            ),
            ("6インチx6インチ", "6 inches x 6 inches", "ja", "en"),
            ("in the year ahead", "今後1年間で", "en", "ja"),
            (
                "guarded day and night, a fifth up",
                "1日中、5分の1増",
                "en",
                "ja",
            ),
            ("今後1年間で", "in the year ahead", "ja", "en"),
            (
                "2023年を好調に終えた。2023年は220店を出店した。",
                "In 2023 it ended well and opened 220 stores.",
                "ja",
                "en",
            ),
            (
                "the added R2 was 8.57 e-04",
                "增量R²为8.57×10⁻⁴",
                "en",
                "zh",
            ),
            ("as shown in Fig 2E-2H", "如图2E–2H所示", "en", "zh"),
            (
                "an equal 50–50 split of the rest",
                "将其余部分等比例划分",
                "en",
                "zh",
            ),
            (
                "a 3rd party application",
                "eine Anwendung eines Drittanbieters",
                "en",
                "de",
            ),
            (
                "from 0.28 per 100,000 population to 2.82 per 100,000",
                "人口10万人あたり0.28件から2.82件へ",
                "en",
                "ja",
            ),
            ("a strike of S97.69°E", "東経97.69°", "en", "ja"),
            (
                "the SNP notation (0,1,2)",
                "die Notation (0,1,2)",
                "en",
                "de",
            ),
            (
                "a binary mask on both sides",
                "2値マスクを2つの側に",
                "en",
                "ja",
            ),
            (
                "a 2-dimensional Gaussian",
                "eine zweidimensionale Gaußfunktion",
                "en",
                "de",
            ),
            ("the chi-square test", "χ2検定", "en", "ja"),
            ("over two decades of change", "20年間の変化", "en", "ja"),
            (
                "run with XSite 4.0.19.",
                "使用XSite 4.0.19的版本",
                "en",
                "zh",
            ),
            ("24 heures sur 24", "24時間", "fr", "ja"),
            ("1，000人が来た", "1,000 people came", "ja", "en"),
            // Signs that refer to other works.
            (
                "Seen in mice [1,2] and rats [3-5].",
                "Bei Mäusen [1,2] und Ratten [3–5].",
                "en",
                "de",
            ),
            (
                "Seen in mice [1,2].",
                "在小鼠［1、2］中观察到。",
                "en",
                "zh",
            ),
            // 憶 is a common slip for 億 after a figure.
            (
                "総売上げは5分の1増の18憶ポンドに達した。",
                "Total sales reached £1.8 billion, up by a fifth.",
                "ja",
                "en",
            ),
        ] {
            assert_eq!(
                differences(source, translation, from, into),
                NONE,
                "{source} | {translation}"
            );
        }
    }

    /// Where the words for numbers are not known, a small one may have been written out, and a large one given with
    /// another unit of scale.
    #[test]
    fn what_may_be_written_otherwise_in_an_unknown_language_is_not_reported() {
        for (source, translation, from, into) in [
            ("5 million people", "5 millones de personas", "en", "es"),
            ("3 cats and 20 dogs", "tres gatos", "en", "es"),
            (
                "Tres gatos y veinte perros.",
                "3 cats and 20 dogs.",
                "es",
                "en",
            ),
            ("500만 명", "5 million people", "ko", "en"),
            ("about 5,000,000 people", "약 500만 명", "en", "ko"),
            ("세 마리", "3 cats", "ko", "en"),
            ("15 millones de euros", "1500万欧元", "es", "zh"),
            ("3 cats in 1987", "۳ گربه در ۱۹۸۷", "en", "fa"),
            ("the 2500 m mark at 12.5", "٢٥٠٠ م عند ١٢٫٥", "en", "ar"),
        ] {
            assert_eq!(
                differences(source, translation, from, into),
                NONE,
                "{source} | {translation}"
            );
        }
        assert_eq!(
            differences(
                "In 1987, 2500 people paid 12.5 euros.",
                "Mucha gente pagó 40.",
                "en",
                "es"
            )[0],
            [12.5, 1987.0, 2500.0]
        );
    }

    #[test]
    fn what_is_lost_added_or_changed_is_reported() {
        for (source, translation, from, into, lost, added) in [
            (
                "In 2019 we saw 45 cases.",
                "我们看到了病例。",
                "en",
                "zh",
                vec![45.0, 2019.0],
                vec![],
            ),
            (
                "We saw cases.",
                "我们看到了37个病例。",
                "en",
                "zh",
                vec![],
                vec![37.0],
            ),
            (
                "30% off",
                "40 % de remise",
                "en",
                "fr",
                vec![30.0],
                vec![40.0],
            ),
            ("5 kg", "6千克", "en", "zh", vec![5.0], vec![6.0]),
            ("5 million", "50万", "en", "zh", vec![5e6], vec![5e5]),
            ("7 to 7", "7 Uhr", "en", "de", vec![7.0], vec![]),
            (
                "Founded in 2012 and sold in 2019.",
                "成立于2012年。",
                "en",
                "zh",
                vec![2019.0],
                vec![],
            ),
            (
                "Shown before [12, 14].",
                "此前已证明[12]。",
                "en",
                "zh",
                vec![14.0],
                vec![],
            ),
            // "1.234" is a fraction in English and a thousand and more in German: each side is read its own way.
            (
                "It costs 1.234 euros.",
                "Es kostet 1.234 Euro.",
                "en",
                "de",
                vec![1.234],
                vec![1234.0],
            ),
            (
                "Some 1,234 people came.",
                "Etwa 1,234 Menschen kamen.",
                "en",
                "de",
                vec![1234.0],
                vec![1.234],
            ),
        ] {
            assert_eq!(
                differences(source, translation, from, into),
                [lost, added],
                "{source} | {translation}"
            );
        }
    }

    #[test]
    fn each_language_has_its_own_marks_for_thousands_and_fractions() {
        for (source, translation, from, into) in [
            ("a ratio of 1.234", "ein Verhältnis von 1,234", "en", "de"),
            ("1,234 people", "1.234 Menschen", "en", "de"),
            ("1.234 Menschen", "1,234 people", "de", "en"),
            ("3,567 m", "3.567 m", "fr", "en"),
            ("1,234,567 cells", "1.234.567 Zellen", "en", "de"),
            ("1.234 mm", "1.234 mm", "en", "zh"),
            ("1,234 cas", "1.234例", "fr", "ja"),
            // Where the marks of a language are not known, either reading is allowed.
            ("1,234 people", "1.234 लोग", "en", "hi"),
        ] {
            assert_eq!(
                differences(source, translation, from, into),
                NONE,
                "{source} | {translation}"
            );
        }
    }

    /// A word may stand for any number that it could mean, so these are not seen.
    #[test]
    fn known_misses() {
        assert_eq!(differences("three cats", "两只猫", "en", "zh"), NONE);
        assert_eq!(
            differences("Gate 1 is open.", "一个门开着。", "en", "zh"),
            NONE
        );
    }

    #[test]
    fn a_number_is_written_plainly() {
        for (number, text) in [(5.0, "5"), (5e6, "5000000"), (2.5, "2.5"), (0.05, "0.05")] {
            assert_eq!(written(number), text);
        }
    }
}
