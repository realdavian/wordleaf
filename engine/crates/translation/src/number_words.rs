//! Numbers that are written as words: "three", "zwanzig", "siècle", "December".

use std::collections::HashMap;
use std::sync::LazyLock;

type Words = HashMap<String, f64>;

/// What a language calls its numbers. `None` where that is not known here.
pub(crate) fn words(language: &str) -> Option<&'static Words> {
    static ENGLISH: LazyLock<Words> = LazyLock::new(english);
    static GERMAN: LazyLock<Words> = LazyLock::new(german);
    static FRENCH: LazyLock<Words> = LazyLock::new(french);
    match language {
        "en" => Some(&ENGLISH),
        "de" => Some(&GERMAN),
        "fr" => Some(&FRENCH),
        _ => None,
    }
}

/// The months, by their full and short names in small letters.
pub(crate) fn months(language: &str) -> Option<&'static Words> {
    static ENGLISH: LazyLock<Words> =
        LazyLock::new(|| {
            counted_from(
            1,
            "january february march april may june july august september october november december",
        )
        .chain(pairs("jan 1 feb 2 mar 3 apr 4 jun 6 jul 7 aug 8 sep 9 sept 9 oct 10 nov 11 dec 12"))
        .collect()
        });
    static GERMAN: LazyLock<Words> = LazyLock::new(|| {
        counted_from(
            1,
            "januar februar märz april mai juni juli august september oktober november dezember",
        )
        .chain(pairs("jan 1 feb 2 apr 4 aug 8 sept 9 okt 10 nov 11 dez 12"))
        .collect()
    });
    static FRENCH: LazyLock<Words> =
        LazyLock::new(|| {
            counted_from(
            1,
            "janvier février mars avril mai juin juillet août septembre octobre novembre décembre",
        )
        .chain(pairs("janv 1 févr 2 avr 4 juil 7 sept 9 oct 10 nov 11 déc 12"))
        .collect()
        });
    match language {
        "en" => Some(&ENGLISH),
        "de" => Some(&GERMAN),
        "fr" => Some(&FRENCH),
        _ => None,
    }
}

/// What a word after digits multiplies them by, as in "5 million".
pub(crate) fn magnitude(word: &str, language: &str) -> Option<f64> {
    Some(match (language, word) {
        ("en", "thousand") | ("de", "tausend") | ("fr", "mille") => 1e3,
        ("en" | "de" | "fr", "million") | ("de", "millionen" | "mio") | ("fr", "millions") => 1e6,
        ("en", "billion" | "bn")
        | ("de", "milliarde" | "milliarden" | "mrd")
        | ("fr", "milliard" | "milliards") => 1e9,
        ("en", "trillion") | ("de", "billion" | "billionen") | ("fr", "billion" | "billions") => {
            1e12
        }
        _ => return None,
    })
}

/// German writes "two-dimensional" as one word.
pub(crate) fn german_beginning(word: &str) -> Option<f64> {
    let beginnings = "zwei drei vier fünf sechs sieben acht neun zehn elf zwölf";
    counted_from(2, beginnings).find_map(|(name, value)| word.starts_with(&name).then_some(value))
}

/// Whether a number before the word counts it, as in "two decades", and is not added to it.
pub(crate) fn is_counted(word: &str) -> bool {
    [
        "decade",
        "decades",
        "dozen",
        "jahrzehnt",
        "jahrzehnte",
        "jahrzehnten",
        "décennie",
        "décennies",
    ]
    .contains(&word)
}

fn english() -> Words {
    let tens = "twenty thirty forty fifty sixty seventy eighty ninety";
    counted_from(
        0,
        "zero one two three four five six seven eight nine ten eleven twelve thirteen fourteen fifteen sixteen \
         seventeen eighteen nineteen",
    )
    .chain(counted_from(
        1,
        "first second third fourth fifth sixth seventh eighth ninth tenth eleventh twelfth",
    ))
    .chain(counted_from(2, tens).map(|(word, value)| (word, 10.0 * value)))
    .chain(pairs(
        "twenties 20 thirties 30 forties 40 fifties 50 sixties 60 seventies 70 eighties 80 nineties 90 double 2 \
         doubled 2 twofold 2 triple 3 tripled 3 threefold 3 quadrupled 4 fourfold 4 fivefold 5 tenfold 10 single 1 \
         once 1 twice 2 both 2 binary 2 binarized 2 dozen 12 decade 10 decades 10 hundred 100 hundreds 100 \
         century 100 centuries 100 thousand 1000 thousands 1000 millennium 1000 million 1000000 millions 1000000 \
         billion 1000000000 billions 1000000000 bn 1000000000 trillion 1000000000000",
    ))
    .collect()
}

fn german() -> Words {
    let stems = "erst zweit dritt viert fünft sechst siebt acht neunt zehnt elft zwölft";
    let ordinals = counted_from(1, stems).flat_map(|(stem, value)| {
        ["e", "en", "er", "es", "em"].map(|ending| (format!("{stem}{ending}"), value))
    });
    counted_from(0, "null eins zwei drei vier fünf sechs sieben acht neun zehn elf zwölf")
        .chain(pairs(
            "ein 1 eine 1 einen 1 einem 1 einer 1 zwanzig 20 dreißig 30 vierzig 40 fünfzig 50 hundert 100 \
             zwanziger 20 zwanzigern 20 dreißiger 30 dreißigern 30 verdoppelt 2 verdreifacht 3 dutzend 12 \
             jahrzehnt 10 jahrzehnte 10 jahrzehnten 10 jahrhundert 100 jahrhunderts 100 jahrhunderte 100 \
             jahrtausend 1000 hunderte 100 tausend 1000 tausende 1000 million 1000000 millionen 1000000 \
             mio 1000000 milliarde 1000000000 milliarden 1000000000 mrd 1000000000 billion 1000000000000 \
             billionen 1000000000000",
        ))
        .chain(ordinals)
        .collect()
}

fn french() -> Words {
    let ordinals = "deux trois quatr cinqu six sept huit neuv dix onz douz";
    counted_from(0, "zéro un deux trois quatre cinq six sept huit neuf dix onze douze")
        .chain(pairs(
            "une 1 vingt 20 trente 30 quarante 40 cinquante 50 cent 100 cents 100 premier 1 première 1 second 2 \
             seconde 2 dizaine 10 douzaine 12 vingtaine 20 trentaine 30 quarantaine 40 cinquantaine 50 centaine 100 \
             centaines 100 mille 1000 millier 1000 milliers 1000 décennie 10 décennies 10 siècle 100 siècles 100 \
             millénaire 1000 doublé 2 triplé 3 quadruplé 4 million 1000000 millions 1000000 milliard 1000000000 \
             milliards 1000000000 billion 1000000000000 billions 1000000000000",
        ))
        .chain(counted_from(2, ordinals).map(|(stem, value)| (format!("{stem}ième"), value)))
        .collect()
}

/// The words of a list, each with the number after the one before it.
fn counted_from(first: u32, words: &str) -> impl Iterator<Item = (String, f64)> {
    words
        .split_whitespace()
        .zip(first..)
        .map(|(word, value)| (word.to_string(), f64::from(value)))
}

/// A list in which each word is followed by its number.
fn pairs(list: &str) -> impl Iterator<Item = (String, f64)> {
    let words: Vec<&str> = list.split_whitespace().collect();
    let (pairs, _) = words.as_chunks::<2>();
    let pairs: Vec<(String, f64)> = pairs
        .iter()
        .filter_map(|[word, number]| Some((word.to_string(), number.parse().ok()?)))
        .collect();
    pairs.into_iter()
}
